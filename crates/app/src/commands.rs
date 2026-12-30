//! Logik hinter der Oberflaeche. Jede `..._impl` nimmt den `AppState` und kennt kein Fenster.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use syncject_core::command::{fingerprint, plan_transfer, preview_transfer, RunCtx};
use syncject_core::dryrun::{self, DryRunReport};
use syncject_core::error::{CoreError, Result};
use syncject_core::meta::{self, BackendDef, OptionDef};
use syncject_core::model::{
    Config, Endpoint, FlagValue, Group, Job, Mode, Remote, Sealed, Settings,
};
use syncject_core::paths::AppPaths;
use syncject_core::remote_ops::{self, HostKey, OpsCtx};
use syncject_core::runner::{new_run_dir, Outcome, RunEvent, RunRecord};
use syncject_core::vault::{self, Vault};
use syncject_core::{history, store};

use crate::state::{lock, obscure, remove_run_dir, AppState};

/// So lange wartet `confirm_close` auf abgebrochene Laeufe.
const CLOSE_WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupInfo {
    pub needs_setup: bool,
    pub locked: bool,
    pub from_backup: Option<String>,
    pub rclone_version: Option<String>,
    pub rclone_error: Option<CoreError>,
    pub settings: Settings,
}

/// Remote ohne Geheimnisse: nur die Namen gesetzter Geheimnisse.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteView {
    pub id: u32,
    pub name: String,
    pub backend: String,
    pub fields: BTreeMap<String, String>,
    pub host_key: Option<String>,
    pub secret_keys: Vec<String>,
}

/// Job ohne Werte der Geheim-Flags, dazu Freigabe-Status und letzter Lauf.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobView {
    pub id: u32,
    pub name: String,
    pub source: Endpoint,
    pub target: Endpoint,
    pub mode: Mode,
    pub flags: BTreeMap<String, FlagValue>,
    pub approved: Option<String>,
    pub secret_flag_keys: Vec<String>,
    pub fingerprint_ok: bool,
    pub last_run: Option<RunRecord>,
    pub group: Option<u32>,
    pub skip_system: bool,
    pub enabled: bool,
    pub schedule: Option<crate::schedule_cmd::ScheduleView>,
    /// Ein geplanter Lauf (anderer Prozess) haelt gerade die Sperre dieses Jobs.
    pub running_scheduled: bool,
    /// Log dieses geplanten Laufs (relativ zum Datenordner), zum Oeffnen.
    pub running_log: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiState {
    pub groups: Vec<Group>,
    pub remotes: Vec<RemoteView>,
    pub jobs: Vec<JobView>,
    pub running: Vec<(String, u32)>,
}

/// Geheimnisse: `None` = unveraendert, `Some("")` = loeschen, sonst neu versiegeln.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteInput {
    pub id: Option<u32>,
    pub name: String,
    pub backend: String,
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
    #[serde(default)]
    pub secrets: BTreeMap<String, Option<String>>,
    pub host_key: Option<String>,
    pub token_ref: Option<String>,
    /// Referenz aus `read_key_file`; wird als Geheimnis `key_pem` versiegelt.
    #[serde(default)]
    pub key_ref: Option<String>,
}

/// Debug ohne Geheimnisse: `secret_flags` nur mit Namen, das Windows-Passwort gar nicht.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobInput {
    pub id: Option<u32>,
    pub name: String,
    pub source: Endpoint,
    pub target: Endpoint,
    pub mode: Mode,
    #[serde(default)]
    pub flags: BTreeMap<String, FlagValue>,
    #[serde(default)]
    pub secret_flags: BTreeMap<String, Option<String>>,
    /// bestehende Gruppe; `new_group` (nicht leer) gewinnt
    #[serde(default)]
    pub group: Option<u32>,
    /// neue Gruppe anlegen bzw. gleichnamige (ohne Gross/klein) nehmen
    #[serde(default)]
    pub new_group: Option<String>,
    /// Zeitplan; `host`/`hostLabel` setzt das Backend.
    #[serde(default)]
    pub schedule: Option<syncject_core::model::Schedule>,
    /// Windows-Passwort fuer "Auch ohne Anmeldung ausfuehren"; geht nur an die
    /// Aufgabenplanung, wird nie gespeichert.
    #[serde(default)]
    pub windows_password: Option<String>,
    /// Zeitplan eines anderen Kontos hierher holen.
    #[serde(default)]
    pub take_schedule: bool,
    /// Windows-Systemordner in der Wurzel auslassen
    #[serde(default)]
    pub skip_system: bool,
    /// Job aktiv; fehlt die Angabe, ist er es.
    #[serde(default = "enabled_default")]
    pub enabled: bool,
}

fn enabled_default() -> bool {
    true
}

impl std::fmt::Debug for JobInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JobInput")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("source", &self.source)
            .field("target", &self.target)
            .field("mode", &self.mode)
            .field("flags", &self.flags)
            .field("secret_flags", &self.secret_flags.keys().collect::<Vec<_>>())
            .field("group", &self.group)
            .field("new_group", &self.new_group)
            .field("schedule", &self.schedule)
            .field("windows_password", &self.windows_password.as_ref().map(|_| "***"))
            .field("take_schedule", &self.take_schedule)
            .field("skip_system", &self.skip_system)
            .field("enabled", &self.enabled)
            .finish()
    }
}

pub type OnEvent = Arc<dyn Fn(RunEvent) + Send + Sync>;

pub fn startup_impl(s: &AppState) -> Result<StartupInfo> {
    let broken = s.boot()?;
    let (needs_setup, settings) = {
        let cfg = lock(&s.config);
        (cfg.vault.is_none(), cfg.settings.clone())
    };
    let locked = lock(&s.vault).is_none();
    let (rclone_version, rclone_error) = match meta::rclone_version(&s.paths.rclone) {
        Ok(v) => (Some(v), None),
        Err(e) => (None, Some(e)),
    };
    Ok(StartupInfo {
        needs_setup,
        locked,
        from_backup: broken.map(|p| p.display().to_string()),
        rclone_version,
        rclone_error,
        settings,
    })
}

fn check_password(password: &str) -> Result<()> {
    if password.is_empty() {
        return Err(CoreError::new("vault.password_empty"));
    }
    Ok(())
}

fn not_set_up() -> CoreError {
    CoreError::new("vault.not_set_up")
}

pub fn setup_vault_impl(s: &AppState, password: String) -> Result<()> {
    s.booted()?;
    check_password(&password)?;
    if lock(&s.config).vault.is_some() {
        return Err(CoreError::new("vault.exists"));
    }
    // Argon2 dauert: ohne Sperre rechnen.
    let (vault, header) = Vault::create(&password);
    s.update(|cfg| {
        if cfg.vault.is_some() {
            return Err(CoreError::new("vault.exists"));
        }
        cfg.vault = Some(header);
        Ok(())
    })?;
    *lock(&s.vault) = Some(vault);
    // Gerettete Tokens sind gespeichert, bevor Erfolg gemeldet wird.
    s.recover_after_unlock()
}

pub fn unlock_impl(s: &AppState, password: String) -> Result<()> {
    s.booted()?;
    let header = lock(&s.config).vault.clone().ok_or_else(not_set_up)?;
    // Argon2 dauert: ohne Sperre rechnen, danach pruefen, ob der Tresor noch derselbe ist.
    let vault = Vault::unlock(&header, &password)?;
    {
        let cfg = lock(&s.config);
        if cfg.vault.as_ref() != Some(&header) {
            return Err(CoreError::new("vault.wrong_password"));
        }
        *lock(&s.vault) = Some(vault.clone());
    }
    // Fehlt der DPAPI-Schluessel fuer geplante Jobs (Ordner zurueckkopiert, Passwort in einer
    // Kopie geaendert), wird er hier neu abgelegt. Scheitert das, zeigt der Job es an.
    let _ = s.update(|cfg| {
        if let Some(next) = crate::schedule_cmd::heal_key(cfg, &vault) {
            *cfg = next;
        }
        Ok(())
    });
    // Gerettete Tokens sind gespeichert, bevor Erfolg gemeldet wird. Klappt das Speichern
    // nicht, bleiben sie in `pending_tokens` und der Fehler geht an die Oberflaeche.
    s.recover_after_unlock()
}

/// Wie es nach dem Start weitergeht.
#[derive(Debug, Clone, PartialEq)]
pub enum Access {
    /// Entsperrt, kein Master-Passwort eingerichtet
    Open,
    /// Erst das Master-Passwort
    Password,
    /// Ohne Master-Passwort eingerichtet, aber von einem anderen Windows-Konto oder PC
    Foreign,
}

/// Oeffnet den Tresor, wenn das ohne Eingabe geht. Beim ersten Start entsteht einer ohne
/// Master-Passwort: sein Schluessel liegt per DPAPI beim Windows-Konto.
pub fn open_vault_impl(s: &AppState) -> Result<Access> {
    s.booted()?;
    let cfg = lock(&s.config).clone();
    if cfg.has_password() {
        return Ok(Access::Password);
    }
    let (vault, header) = match cfg.vault {
        None => {
            let (vault, header) = Vault::create_open();
            (vault, Some(header))
        }
        Some(_) => match syncject_core::machinekey::open_vault(&cfg) {
            Ok((vault, false)) => {
                *lock(&s.vault) = Some(vault);
                s.recover_after_unlock()?;
                return Ok(Access::Open);
            }
            Ok((vault, true)) => (vault, None),
            Err(_) => return Ok(Access::Foreign),
        },
    };
    s.update(|cfg| {
        if let Some(h) = header {
            cfg.vault = Some(h);
        }
        syncject_core::machinekey::store(cfg, &vault)
    })?;
    *lock(&s.vault) = Some(vault);
    s.recover_after_unlock()?;
    Ok(Access::Open)
}

/// Master-Passwort einrichten, aendern oder entfernen (`new` leer). `old` zaehlt nur, wenn es
/// schon eins gibt.
pub fn change_password_impl(s: &AppState, old: String, new: Option<String>) -> Result<()> {
    let current = s.vault()?;
    if let Some(new) = &new {
        check_password(new)?;
    }
    let header = {
        let cfg = lock(&s.config);
        let header = cfg.vault.clone().ok_or_else(not_set_up)?;
        cfg.has_password().then_some(header)
    };
    // Prueft das alte Passwort (vault.wrong_password).
    if let Some(header) = header {
        Vault::unlock(&header, &old)?;
    }
    s.booted()?;
    // Alles unter der config-Sperre: niemand siegelt dazwischen mit dem alten Schluessel.
    let mut cfg = lock(&s.config);
    let mut next = cfg.clone();
    let vault = vault::change_password(&mut next, &current, new.as_deref())?;
    // Ohne Passwort oder fuer geplante Laeufe liegt der neue Schluessel beim Windows-Konto (DPAPI).
    if new.is_none() || crate::schedule_cmd::plans_here(&next) {
        syncject_core::machinekey::store(&mut next, &vault)?;
    }
    // Zweimal: sonst stuende der alte Schluessel noch in der Sicherung und machte das neue
    // Passwort wertlos.
    store::save(&s.paths, &next)?;
    store::save(&s.paths, &next)?;
    *cfg = next;
    *lock(&s.vault) = Some(vault);
    Ok(())
}

pub fn reset_vault_impl(s: &AppState) -> Result<()> {
    s.booted()?;
    let mut cfg = lock(&s.config);
    let mut next = cfg.clone();
    vault::reset(&mut next);
    store::save(&s.paths, &next)?;
    crate::schedule_cmd::forget_all(&s.paths, &*s.tasks);
    *cfg = next;
    *lock(&s.vault) = None;
    Ok(())
}

/// Sperrt: der Schluessel faellt aus dem Speicher. Nicht, solange ein Lauf oder eine Uebertragung
/// ihn noch braucht.
pub fn lock_impl(s: &AppState) -> Result<()> {
    if !s.runner.running().is_empty() || crate::explorer_cmd::transfers_running(s) {
        return Err(CoreError::new("vault.busy"));
    }
    if !lock(&s.config).has_password() {
        return Err(CoreError::new("vault.no_password"));
    }
    crate::explorer_cmd::shutdown(s);
    lock(&s.draft_tokens).clear();
    lock(&s.draft_keys).clear();
    *lock(&s.vault) = None;
    Ok(())
}

pub fn save_settings_impl(s: &AppState, settings: Settings) -> Result<()> {
    s.update(|cfg| {
        cfg.settings = settings;
        Ok(())
    })
}

pub fn save_window_impl(s: &AppState, width: u32, height: u32) -> Result<()> {
    s.update(|cfg| {
        cfg.settings.window = Some((width, height));
        Ok(())
    })
}

fn remote_view(r: &Remote) -> RemoteView {
    RemoteView {
        id: r.id,
        name: r.name.clone(),
        backend: r.backend.clone(),
        fields: r.fields.clone(),
        host_key: r.host_key.clone(),
        secret_keys: r.secrets.keys().cloned().collect(),
    }
}

fn job_view(job: &Job, remotes: &[Remote], vault: &Vault, paths: &AppPaths) -> JobView {
    let fingerprint_ok = match (&job.approved, fingerprint(job, remotes, vault)) {
        (Some(approved), Ok(fp)) => *approved == fp,
        _ => false,
    };
    let last_run = history::for_job(&paths.history, job.id, 1)
        .ok()
        .and_then(|v| v.into_iter().next());
    JobView {
        id: job.id,
        name: job.name.clone(),
        source: job.source.clone(),
        target: job.target.clone(),
        mode: job.mode.clone(),
        flags: job.flags.clone(),
        approved: job.approved.clone(),
        secret_flag_keys: job.secret_flags.keys().cloned().collect(),
        fingerprint_ok,
        last_run,
        group: job.group,
        skip_system: job.skip_system,
        enabled: job.enabled,
        schedule: None,
        running_scheduled: false,
        running_log: None,
    }
}

pub fn get_state_impl(s: &AppState) -> Result<UiState> {
    let vault = s.vault()?;
    let cfg = lock(&s.config).clone();
    let running = s.runner.running();
    let ctx = crate::schedule_cmd::ViewCtx::new(&cfg, &s.paths, &*s.tasks);
    Ok(UiState {
        groups: cfg.groups.clone(),
        remotes: cfg.remotes.iter().map(remote_view).collect(),
        jobs: cfg
            .jobs
            .iter()
            .map(|j| {
                let mut v = job_view(j, &cfg.remotes, &vault, &s.paths);
                v.schedule = crate::schedule_cmd::view(j, v.fingerprint_ok, &ctx, &s.paths);
                v.running_scheduled = !running.iter().any(|(_, id)| *id == j.id)
                    && syncject_core::joblock::is_held(&s.paths, j.id);
                if v.running_scheduled {
                    v.running_log = syncject_core::joblock::running_log(&s.paths, j.id);
                }
                v
            })
            .collect(),
        running,
    })
}

pub fn global_options_impl(s: &AppState) -> Result<Vec<OptionDef>> {
    s.vault()?;
    meta::global_options(&s.paths)
}

pub fn backends_impl(s: &AppState) -> Result<Vec<BackendDef>> {
    s.vault()?;
    meta::backends(&s.paths)
}

fn remote_missing(id: u32) -> CoreError {
    CoreError::new("remote.missing").arg("id", id)
}

fn job_missing(id: u32) -> CoreError {
    CoreError::new("job.missing").arg("id", id)
}

/// `None` = unveraendert, `Some("")` = loeschen, sonst neu versiegeln.
fn apply_secrets(
    target: &mut BTreeMap<String, Sealed>,
    input: &BTreeMap<String, Option<String>>,
    vault: &Vault,
) {
    for (name, value) in input {
        match value.as_deref() {
            None => {}
            Some("") => {
                target.remove(name);
            }
            Some(v) => {
                target.insert(name.clone(), vault.seal(v));
            }
        }
    }
}

/// Remote aus der Eingabe, auf dem gespeicherten Stand (`input.id`) aufgebaut.
fn build_remote(
    cfg: &Config,
    input: &RemoteInput,
    id: u32,
    token: Option<&str>,
    key: Option<&str>,
    vault: &Vault,
) -> Result<Remote> {
    let mut secrets = match input.id {
        Some(old) => cfg
            .remotes
            .iter()
            .find(|r| r.id == old)
            .ok_or_else(|| remote_missing(old))?
            .secrets
            .clone(),
        None => BTreeMap::new(),
    };
    apply_secrets(&mut secrets, &input.secrets, vault);
    if let Some(t) = token {
        secrets.insert("token".into(), vault.seal(t));
    }
    if let Some(k) = key {
        secrets.insert("key_pem".into(), vault.seal(k));
    }
    Ok(Remote {
        id,
        name: input.name.clone(),
        backend: input.backend.clone(),
        fields: input.fields.clone(),
        secrets,
        host_key: input.host_key.clone().filter(|k| !k.trim().is_empty()),
    })
}

fn draft_token(s: &AppState, token_ref: &Option<String>) -> Result<Option<String>> {
    match token_ref {
        None => Ok(None),
        Some(r) => lock(&s.draft_tokens)
            .get(r)
            .cloned()
            .map(Some)
            .ok_or_else(|| CoreError::new("remote.token_missing")),
    }
}

fn draft_key(s: &AppState, key_ref: &Option<String>) -> Result<Option<String>> {
    match key_ref {
        None => Ok(None),
        Some(r) => lock(&s.draft_keys)
            .get(r)
            .cloned()
            .map(Some)
            .ok_or_else(|| CoreError::new("remote.key_missing")),
    }
}

/// Geheime Backend-Felder gehoeren in `secrets` (versiegelt), nie in `fields` (Klartext).
fn reject_secret_fields(s: &AppState, remote: &RemoteInput) -> Result<()> {
    let backends = meta::backends(&s.paths)?;
    let Some(def) = backends.iter().find(|b| b.name == remote.backend) else {
        return Ok(());
    };
    for field in remote.fields.keys() {
        if def.options.iter().any(|o| &o.name == field && o.secret) {
            return Err(CoreError::new("remote.field_secret").arg("field", field));
        }
    }
    Ok(())
}

/// Geheime globale Optionen gehoeren in `secret_flags` (versiegelt), nie in `flags`.
fn reject_secret_flags(s: &AppState, job: &JobInput) -> Result<()> {
    let defs = meta::global_options(&s.paths)?;
    for flag in job.flags.keys() {
        if defs.iter().any(|o| &o.name == flag && o.secret) {
            return Err(CoreError::new("job.flag_secret").arg("flag", flag));
        }
    }
    Ok(())
}

pub fn save_remote_impl(s: &AppState, remote: RemoteInput) -> Result<u32> {
    s.vault()?;
    reject_secret_fields(s, &remote)?;
    let id = s.update(|cfg| {
        // Unter der config-Sperre geholt: passt sicher zum Stand, der gespeichert wird.
        let vault = s.vault()?;
        let token = draft_token(s, &remote.token_ref)?;
        let key = draft_key(s, &remote.key_ref)?;
        let id = match remote.id {
            Some(id) => id,
            None => cfg.next_id(),
        };
        let built = build_remote(cfg, &remote, id, token.as_deref(), key.as_deref(), &vault)?;
        match cfg.remotes.iter_mut().find(|r| r.id == id) {
            Some(slot) => *slot = built,
            None => cfg.remotes.push(built),
        }
        Ok(id)
    })?;
    if let Some(r) = &remote.token_ref {
        lock(&s.draft_tokens).remove(r);
    }
    if let Some(r) = &remote.key_ref {
        lock(&s.draft_keys).remove(r);
    }
    Ok(id)
}

pub(crate) fn uses_remote(job: &Job, id: u32) -> bool {
    job.source.remote == Some(id) || job.target.remote == Some(id)
}

pub fn delete_remote_impl(s: &AppState, id: u32) -> Result<()> {
    s.vault()?;
    s.update(|cfg| {
        let users: Vec<&str> = cfg
            .jobs
            .iter()
            .filter(|j| uses_remote(j, id))
            .map(|j| j.name.as_str())
            .collect();
        if !users.is_empty() {
            return Err(CoreError::new("remote.in_use").arg("jobs", users.join(", ")));
        }
        cfg.remotes.retain(|r| r.id != id);
        Ok(())
    })
}

/// Job aus der Eingabe, auf dem gespeicherten Stand (`input.id`) aufgebaut. Die Freigabe
/// bleibt stehen: passt der Fingerabdruck nicht mehr, gilt sie ohnehin nicht.
fn build_job(cfg: &Config, input: &JobInput, id: u32, vault: &Vault) -> Result<Job> {
    for flag in input.flags.keys().chain(input.secret_flags.keys()) {
        if meta::is_blocked(flag) {
            return Err(CoreError::new("job.flag_blocked").arg("flag", flag));
        }
    }
    for rid in [input.source.remote, input.target.remote]
        .into_iter()
        .flatten()
    {
        if !cfg.remotes.iter().any(|r| r.id == rid) {
            return Err(remote_missing(rid));
        }
    }
    let old = match input.id {
        Some(old) => Some(
            cfg.jobs
                .iter()
                .find(|j| j.id == old)
                .ok_or_else(|| job_missing(old))?,
        ),
        None => None,
    };
    let mut secret_flags = old.map(|j| j.secret_flags.clone()).unwrap_or_default();
    apply_secrets(&mut secret_flags, &input.secret_flags, vault);
    Ok(Job {
        id,
        name: input.name.clone(),
        source: input.source.clone(),
        target: input.target.clone(),
        mode: input.mode.clone(),
        flags: input.flags.clone(),
        secret_flags,
        approved: old.and_then(|j| j.approved.clone()),
        group: None,
        schedule: old.and_then(|j| j.schedule.clone()),
        skip_system: input.skip_system,
        enabled: input.enabled,
    })
}

pub fn save_job_impl(s: &AppState, mut job: JobInput) -> Result<u32> {
    let out = save_job_inner(s, &job);
    // Das Windows-Passwort nicht laenger als noetig im Speicher.
    if let Some(p) = job.windows_password.as_mut() {
        zeroize::Zeroize::zeroize(p);
    }
    out
}

fn save_job_inner(s: &AppState, job: &JobInput) -> Result<u32> {
    s.vault()?;
    reject_secret_flags(s, job)?;
    // Neuer Job: Id vorab vergeben, die Aufgabe braucht ihren Namen schon vor dem Speichern.
    let id = match job.id {
        Some(id) => id,
        None => s.update(|cfg| Ok(cfg.next_id()))?,
    };
    // Aufgabenplanung ohne die config-Sperre: auf einem Stand pruefen und anmelden.
    let schedule = {
        let vault = s.vault()?;
        let snapshot = lock(&s.config).clone();
        let built = build_job(&snapshot, job, id, &vault)?;
        let old = snapshot.jobs.iter().find(|j| j.id == id);
        crate::schedule_cmd::prepare(
            &snapshot,
            old,
            &built,
            job.schedule.as_ref(),
            job.take_schedule,
            job.windows_password.as_deref(),
            &s.paths,
            &*s.tasks,
        )?
    };
    s.update(|cfg| {
        let vault = s.vault()?;
        let mut built = build_job(cfg, job, id, &vault)?;
        built.group = resolve_group(cfg, job)?;
        built.schedule = schedule.clone();
        if crate::schedule_cmd::is_mine(built.schedule.as_ref()) {
            syncject_core::machinekey::store(cfg, &vault)?;
        }
        match cfg.jobs.iter_mut().find(|j| j.id == id) {
            Some(slot) => *slot = built,
            None => cfg.jobs.push(built),
        }
        Ok(id)
    })
}

fn group_missing(id: u32) -> CoreError {
    CoreError::new("group.missing").arg("id", id)
}

/// Getrimmter, nicht leerer Name, den keine andere Gruppe (ohne Gross/klein) traegt.
fn group_name(cfg: &Config, name: &str, own: Option<u32>) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(CoreError::new("group.name_empty"));
    }
    let taken = cfg
        .groups
        .iter()
        .any(|g| Some(g.id) != own && g.name.to_lowercase() == name.to_lowercase());
    if taken {
        return Err(CoreError::new("group.name_taken").arg("name", name));
    }
    Ok(name.to_string())
}

/// Gruppe eines Jobs: neue (oder gleichnamige) aus `new_group`, sonst die gewaehlte.
fn resolve_group(cfg: &mut Config, job: &JobInput) -> Result<Option<u32>> {
    if let Some(name) = job
        .new_group
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
    {
        let lower = name.to_lowercase();
        if let Some(g) = cfg.groups.iter().find(|g| g.name.to_lowercase() == lower) {
            return Ok(Some(g.id));
        }
        let id = cfg.next_id();
        cfg.groups.push(Group {
            id,
            name: name.to_string(),
            collapsed: false,
        });
        return Ok(Some(id));
    }
    // Eine unbekannte Id (Gruppe geloescht, waehrend das Formular offen war, oder von Hand
    // editiert) heisst ohne Gruppe, wie in den Ansichten.
    Ok(job
        .group
        .filter(|id| cfg.groups.iter().any(|g| g.id == *id)))
}

/// Neue Gruppe (`id` None) oder umbenennen.
pub fn save_group_impl(s: &AppState, id: Option<u32>, name: String) -> Result<u32> {
    s.vault()?;
    s.update(|cfg| {
        let name = group_name(cfg, &name, id)?;
        match id {
            Some(id) => {
                let g = cfg
                    .groups
                    .iter_mut()
                    .find(|g| g.id == id)
                    .ok_or_else(|| group_missing(id))?;
                g.name = name;
                Ok(id)
            }
            None => {
                let id = cfg.next_id();
                cfg.groups.push(Group {
                    id,
                    name,
                    collapsed: false,
                });
                Ok(id)
            }
        }
    })
}

/// Loescht die Gruppe; ihre Jobs stehen danach ohne Gruppe da.
pub fn delete_group_impl(s: &AppState, id: u32) -> Result<()> {
    s.vault()?;
    s.update(|cfg| {
        cfg.groups.retain(|g| g.id != id);
        for job in cfg.jobs.iter_mut().filter(|j| j.group == Some(id)) {
            job.group = None;
        }
        Ok(())
    })
}

pub fn set_group_collapsed_impl(s: &AppState, id: u32, collapsed: bool) -> Result<()> {
    s.vault()?;
    s.update(|cfg| {
        let g = cfg
            .groups
            .iter_mut()
            .find(|g| g.id == id)
            .ok_or_else(|| group_missing(id))?;
        g.collapsed = collapsed;
        Ok(())
    })
}

pub fn delete_job_impl(s: &AppState, id: u32) -> Result<()> {
    s.vault()?;
    if s.runner.running().iter().any(|(_, j)| *j == id) {
        return Err(CoreError::new("run.already_running").arg("job", id));
    }
    // Ein geplanter Lauf (anderer Prozess) haelt den Job gerade.
    if syncject_core::joblock::is_held(&s.paths, id) {
        return Err(CoreError::new("run.already_running").arg("job", id));
    }
    let removed = s.update(|cfg| {
        let job = cfg.jobs.iter().find(|j| j.id == id).cloned();
        cfg.jobs.retain(|j| j.id != id);
        Ok(job)
    })?;
    // Erst nach dem Speichern abmelden: scheitert das Speichern, bleibt die Aufgabe.
    if let Some(job) = removed {
        crate::schedule_cmd::forget(&job, &s.paths, &*s.tasks);
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepairResult {
    pub count: usize,
    pub errors: Vec<String>,
}

/// Nachtraeglich: im lokalen Ziel des Jobs alle desktop.ini wirksam machen (Ordnersymbole).
pub fn repair_folder_icons_impl(s: &AppState, job_id: u32) -> Result<RepairResult> {
    s.vault()?;
    let job = lock(&s.config)
        .jobs
        .iter()
        .find(|j| j.id == job_id)
        .cloned()
        .ok_or_else(|| job_missing(job_id))?;
    if job.target.remote.is_some() {
        return Err(CoreError::new("job.icons_local_only"));
    }
    let (count, errors) = syncject_core::folder_icons::repair(std::path::Path::new(&job.target.path));
    Ok(RepairResult { count, errors })
}

/// SFTP nur mit gespeichertem Host-Key: ohne ihn wuerde rclone jedem Server trauen.
pub(crate) fn require_host_key(remote: &Remote) -> Result<()> {
    if remote.backend == "sftp" && remote.host_key.is_none() {
        return Err(CoreError::new("remote.hostkey_required").arg("remote", &remote.name));
    }
    Ok(())
}

pub fn preview_command_impl(s: &AppState, job: JobInput) -> Result<String> {
    let vault = s.vault()?;
    let cfg = lock(&s.config).clone();
    let built = build_job(&cfg, &job, job.id.unwrap_or(0), &vault)?;
    let backends = meta::backends(&s.paths)?;
    // Nur Anzeige: es entsteht kein Lauf-Ordner, keine Lauf-Config mit Tokens.
    let run_dir = s.paths.work.join(PREVIEW_RUN_DIR);
    preview_transfer(&built, &cfg.remotes, &backends, &run_dir, false)
}

/// Platzhalter fuer den Lauf-Ordner in der Befehlsvorschau; wird nie angelegt.
const PREVIEW_RUN_DIR: &str = "<run>";

pub fn start_run_impl(
    s: &Arc<AppState>,
    job_id: u32,
    dry_run: bool,
    on_event: OnEvent,
) -> Result<String> {
    let vault = s.vault()?;
    let cfg = lock(&s.config).clone();
    let job = cfg
        .jobs
        .iter()
        .find(|j| j.id == job_id)
        .ok_or_else(|| job_missing(job_id))?;
    if !job.enabled {
        return Err(CoreError::new("job.disabled").arg("job", &job.name));
    }
    let fp = fingerprint(job, &cfg.remotes, &vault)?;
    if !dryrun::can_start(job, &fp, dry_run) {
        return Err(CoreError::new("run.needs_dryrun").arg("job", job_id));
    }
    for r in cfg.remotes.iter().filter(|r| uses_remote(job, r.id)) {
        require_host_key(r)?;
    }
    let backends = meta::backends(&s.paths)?;
    let run_dir = new_run_dir(&s.paths);
    let obscure = |plain: &str| obscure(&s.paths, plain);
    let ctx = RunCtx {
        paths: &s.paths,
        run_dir: run_dir.clone(),
        dry_run,
        obscure: &obscure,
    };
    let plan = match plan_transfer(job, &cfg.remotes, &backends, &vault, &ctx) {
        Ok(p) => p,
        Err(e) => {
            remove_run_dir(&s.paths, &run_dir);
            return Err(e);
        }
    };
    let state = Arc::clone(s);
    let on_token = Arc::new(move |id: u32, token: String| state.store_token(id, token));
    s.runner
        .start(job_id, dry_run, fp, plan, on_event, on_token)
}

pub fn cancel_run_impl(s: &AppState, run_id: String) -> Result<()> {
    s.vault()?;
    s.runner.cancel(&run_id);
    Ok(())
}

/// Lauf aus dem Verlauf. Die Lauf-Id traegt die Job-Id: `<datum>-<zeit>-<job>-<hex>`.
fn find_record(s: &AppState, run_id: &str) -> Result<RunRecord> {
    let not_found = || CoreError::new("run.not_found").arg("run", run_id);
    let job_id: u32 = run_id
        .split('-')
        .nth(2)
        .and_then(|j| j.parse().ok())
        .ok_or_else(not_found)?;
    history::for_job(&s.paths.history, job_id, usize::MAX)?
        .into_iter()
        .find(|r| r.run_id == run_id)
        .ok_or_else(not_found)
}

pub fn dryrun_report_impl(s: &AppState, run_id: String) -> Result<DryRunReport> {
    s.vault()?;
    let record = find_record(s, &run_id)?;
    dryrun::analyze(&s.paths.root.join(&record.log))
}

/// Freigabe genau fuer den Fingerabdruck, den der Probelauf geprueft hat, und nur,
/// wenn der Job seitdem unveraendert ist. Ein abgebrochener Probelauf zaehlt nicht,
/// ein fehlgeschlagener zaehlt als Fehler.
pub fn approve_impl(s: &AppState, job_id: u32, run_id: String, accept_errors: bool) -> Result<()> {
    s.vault()?;
    let record = find_record(s, &run_id)?;
    if record.job_id != job_id {
        return Err(CoreError::new("run.not_found").arg("run", &run_id));
    }
    if !record.dry_run {
        return Err(CoreError::new("dryrun.not_dryrun").arg("run", &run_id));
    }
    if record.outcome == Outcome::Cancelled {
        return Err(CoreError::new("dryrun.cancelled").arg("run", &run_id));
    }
    let report = dryrun::analyze(&s.paths.root.join(&record.log))?;
    s.update(|cfg| {
        let vault = s.vault()?;
        let job = cfg
            .jobs
            .iter_mut()
            .find(|j| j.id == job_id)
            .ok_or_else(|| job_missing(job_id))?;
        if fingerprint(job, &cfg.remotes, &vault)? != record.fingerprint {
            return Err(CoreError::new("dryrun.stale").arg("run", &run_id));
        }
        if record.outcome == Outcome::Failed && !accept_errors {
            return Err(CoreError::new("dryrun.has_errors").arg("count", report.error_count.max(1)));
        }
        dryrun::approve(job, &record.fingerprint, &report, accept_errors)
    })
}

pub fn history_impl(s: &AppState, job_id: u32, limit: usize) -> Result<Vec<RunRecord>> {
    s.vault()?;
    history::for_job(&s.paths.history, job_id, limit)
}

/// Schaltet einen Job an oder aus; Freigabe und Zeitplan bleiben.
pub fn set_job_enabled_impl(s: &AppState, job_id: u32, enabled: bool) -> Result<()> {
    s.vault()?;
    s.update(|cfg| {
        let job = cfg.jobs.iter_mut().find(|j| j.id == job_id).ok_or_else(|| job_missing(job_id))?;
        job.enabled = enabled;
        Ok(())
    })
}

/// Nimmt einen Lauf des Jobs aus dem Verlauf, sein Log unter `logs\` geht mit.
pub fn delete_run_impl(s: &AppState, job_id: u32, run_id: String) -> Result<()> {
    s.vault()?;
    let not_found = || CoreError::new("history.not_found");
    let mine = history::for_job(&s.paths.history, job_id, usize::MAX)?
        .into_iter()
        .any(|r| r.run_id == run_id);
    if !mine {
        return Err(not_found());
    }
    let rec = history::remove(&s.paths.history, &run_id)?.ok_or_else(not_found)?;
    if let Ok(log) = open_log_impl(s, rec.log) {
        let _ = std::fs::remove_file(log);
    }
    Ok(())
}

/// Nur Dateien unter `logs\` (Pfad relativ zum App-Ordner oder absolut). Was nicht
/// existiert, gilt als ausserhalb: erst der aufgeloeste Pfad zeigt, wohin `..` und
/// Verknuepfungen fuehren.
pub fn open_log_impl(s: &AppState, path: String) -> Result<PathBuf> {
    s.vault()?;
    let outside = || CoreError::new("path.outside_root").arg("path", &path);
    let full = s.paths.root.join(&path);
    let real = full.canonicalize().map_err(|_| outside())?;
    let logs = s.paths.logs.canonicalize().map_err(|_| outside())?;
    if !real.starts_with(&logs) || !real.is_file() {
        return Err(outside());
    }
    Ok(full)
}

pub fn open_folder_impl(s: &AppState) -> Result<PathBuf> {
    s.vault()?;
    Ok(s.paths.root.clone())
}

/// Erneuerte Tokens aus einem Test oder einer Ordnerliste: zum Entwurf (`tokenRef`)
/// oder zum gespeicherten Remote; ein ungespeichertes Remote ohne Entwurf hat keins.
fn keep_tokens(s: &AppState, tokens: Vec<(u32, String)>, token_ref: Option<&String>, saved: bool) {
    for (id, token) in tokens {
        match token_ref {
            Some(r) => {
                lock(&s.draft_tokens).insert(r.clone(), token);
            }
            None if saved => s.store_token(id, token),
            None => {}
        }
    }
}

/// Fuehrt `f` mit einem OpsCtx aus und gibt die dabei erneuerten Tokens mit zurueck.
fn with_ops<T>(
    s: &AppState,
    vault: &Vault,
    f: impl FnOnce(&OpsCtx) -> Result<T>,
) -> Result<(Result<T>, Vec<(u32, String)>)> {
    let backends = meta::backends(&s.paths)?;
    let tokens = Mutex::new(Vec::new());
    let on_token = |id: u32, t: String| lock(&tokens).push((id, t));
    let obscure = |plain: &str| obscure(&s.paths, plain);
    let ctx = OpsCtx {
        paths: &s.paths,
        backends: &backends,
        vault,
        runner: &s.runner,
        obscure: &obscure,
        on_token: &on_token,
    };
    let result = f(&ctx);
    let tokens = tokens.into_inner().unwrap_or_else(|p| p.into_inner());
    Ok((result, tokens))
}

pub fn test_remote_impl(s: &AppState, remote: RemoteInput) -> Result<()> {
    let vault = s.vault()?;
    if remote.backend == "sftp"
        && remote
            .host_key
            .as_deref()
            .is_none_or(|k| k.trim().is_empty())
    {
        return Err(CoreError::new("remote.hostkey_required").arg("remote", &remote.name));
    }
    let cfg = lock(&s.config).clone();
    let token = draft_token(s, &remote.token_ref)?;
    // Der Test verbraucht den Key nicht: danach wird meist gespeichert.
    let key = draft_key(s, &remote.key_ref)?;
    // Ein ungespeichertes Remote laeuft als `R0`.
    let built = build_remote(
        &cfg,
        &remote,
        remote.id.unwrap_or(0),
        token.as_deref(),
        key.as_deref(),
        &vault,
    )?;
    let (result, tokens) = with_ops(s, &vault, |ctx| remote_ops::test_connection(&built, ctx))?;
    keep_tokens(s, tokens, remote.token_ref.as_ref(), remote.id.is_some());
    result
}

pub fn list_dirs_impl(s: &AppState, remote_id: Option<u32>, path: String) -> Result<Vec<String>> {
    let vault = s.vault()?;
    let cfg = lock(&s.config).clone();
    let remote = match remote_id {
        Some(id) => Some(
            cfg.remotes
                .iter()
                .find(|r| r.id == id)
                .ok_or_else(|| remote_missing(id))?,
        ),
        None => None,
    };
    if let Some(r) = remote {
        require_host_key(r)?;
    }
    let (result, tokens) = with_ops(s, &vault, |ctx| remote_ops::list_dirs(remote, &path, ctx))?;
    keep_tokens(s, tokens, None, true);
    result
}

pub fn fetch_host_key_impl(s: &AppState, host: String, port: u16) -> Result<HostKey> {
    s.vault()?;
    remote_ops::fetch_host_key(&host, port)
}

/// Groesser ist kein SSH-Schluessel; schuetzt vor versehentlich gewaehlten Riesendateien.
pub const KEY_FILE_MAX: usize = 64 * 1024;

/// Liest den SSH-Key, den der Nutzer im Dateidialog gewaehlt hat, und behaelt ihn im Kern.
/// Die Oberflaeche bekommt nur eine `keyRef` fuer `save_remote`/`test_remote`, nie den Inhalt;
/// es braucht dafuer auch kein Dateirecht.
pub fn read_key_file_impl(s: &AppState, path: String) -> Result<String> {
    use std::io::Read;
    s.vault()?;
    let failed = |detail: &str| {
        CoreError::new("remote.key_file_failed")
            .arg("path", &path)
            .arg("detail", detail)
    };
    // Einmal oeffnen und hoechstens eine Grenze plus ein Byte lesen: keine Luecke zwischen
    // Groessenpruefung und Lesen.
    let file = std::fs::File::open(&path).map_err(|e| failed(&e.to_string()))?;
    let mut bytes = Vec::new();
    file.take(KEY_FILE_MAX as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| failed(&e.to_string()))?;
    if bytes.len() > KEY_FILE_MAX {
        return Err(failed(&format!("> {} KiB", KEY_FILE_MAX / 1024)));
    }
    let text = String::from_utf8(bytes).map_err(|_| failed("no text file"))?;
    if !(text.contains("-----BEGIN ") && text.contains("PRIVATE KEY-----")) {
        return Err(failed("no private key"));
    }
    let key_ref = format!("k{:016x}", rand::random::<u64>());
    lock(&s.draft_keys).insert(key_ref.clone(), text);
    Ok(key_ref)
}

/// Das Token bleibt im Kern; die Oberflaeche bekommt nur eine Referenz fuer `save_remote`.
pub fn authorize_impl(s: &AppState, backend: String) -> Result<String> {
    s.vault()?;
    let token = remote_ops::authorize(&s.paths, &backend)?;
    let token_ref = format!("t{:016x}", rand::random::<u64>());
    lock(&s.draft_tokens).insert(token_ref.clone(), token);
    Ok(token_ref)
}

/// Bricht alle Laeufe ab und wartet kurz, bis sie Verlauf und Tokens geschrieben haben.
pub fn confirm_close_impl(s: &AppState) {
    crate::explorer_cmd::shutdown(s);
    crate::explorer_open::cleanup_on_close(&s.paths);
    for (run_id, _) in s.runner.running() {
        s.runner.cancel(&run_id);
    }
    let deadline = Instant::now() + CLOSE_WAIT;
    while !s.runner.running().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Oeffnet Datei oder Ordner wie ein Doppelklick im Explorer (Standard-Editor fuer Logs).
pub fn shell_open(path: &std::path::Path) -> Result<()> {
    std::process::Command::new("explorer.exe")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| {
            CoreError::new("app.open_failed")
                .arg("path", path.display())
                .arg("detail", e)
        })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use chrono::Local;
    use syncject_core::store::Loaded;
    use syncject_core::testutil::{fake_rclone, test_dir};
    use serde_json::{json, Value};
    use std::sync::mpsc::{channel, Receiver};

    const PROVIDERS: &str = include_str!("../../core/tests/fixtures/providers.json");
    const OPTIONS: &str = include_str!("../../core/tests/fixtures/options-info.json");
    const KEY_LINE: &str =
        "host1 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAICslAnYaqTtLKO4YjZzpT/uVtjsBIIBdWxchR9MrfHwz";

    pub(crate) struct Env {
        _dir: tempfile::TempDir,
        pub(crate) s: Arc<AppState>,
        pub(crate) tasks: Arc<crate::schedule_cmd::FakeTasks>,
    }

    impl Env {
        fn root(&self) -> PathBuf {
            self.s.paths.root.clone()
        }

        fn record(&self) -> Value {
            let text = std::fs::read_to_string(self.root().join("record.json")).unwrap();
            serde_json::from_str(&text).unwrap()
        }
    }

    /// App-Ordner mit dem Fake als `rclone.exe`, Skript daneben und Meta-Cache fuer 1.76.0.
    pub(crate) fn env_with(script: Value) -> Env {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        std::fs::copy(fake_rclone(), &paths.rclone).unwrap();
        let mut script = script;
        script["version"] = json!("1.76.0");
        script["record"] = json!(dir.path().join("record.json").display().to_string());
        std::fs::write(dir.path().join("fake-rclone.json"), script.to_string()).unwrap();
        std::fs::create_dir_all(&paths.cache).unwrap();
        std::fs::write(paths.cache.join("rclone-1.76.0-backends.json"), PROVIDERS).unwrap();
        std::fs::write(paths.cache.join("rclone-1.76.0-options.json"), OPTIONS).unwrap();
        let tasks = Arc::new(crate::schedule_cmd::FakeTasks::default());
        let mut state = AppState::new(paths);
        state.tasks = tasks.clone();
        Env {
            s: Arc::new(state),
            tasks,
            _dir: dir,
        }
    }

    pub(crate) fn env() -> Env {
        env_with(json!({}))
    }

    pub(crate) fn unlocked_with(script: Value) -> Env {
        let e = env_with(script);
        startup_impl(&e.s).unwrap();
        setup_vault_impl(&e.s, "pw".into()).unwrap();
        e
    }

    pub(crate) fn unlocked() -> Env {
        unlocked_with(json!({}))
    }

    pub(crate) fn remote_input(
        name: &str,
        backend: &str,
        fields: &[(&str, &str)],
        secrets: &[(&str, Option<&str>)],
    ) -> RemoteInput {
        RemoteInput {
            id: None,
            name: name.into(),
            backend: backend.into(),
            fields: fields
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            secrets: secrets
                .iter()
                .map(|(k, v)| (k.to_string(), v.map(str::to_string)))
                .collect(),
            host_key: None,
            token_ref: None,
            key_ref: None,
        }
    }

    fn sftp(host: &str) -> RemoteInput {
        let mut r = remote_input(
            "Server",
            "sftp",
            &[("host", host), ("user", "anna")],
            &[("pass", Some("geheim"))],
        );
        r.host_key = Some(KEY_LINE.into());
        r
    }

    pub(crate) fn local(path: &str) -> Endpoint {
        Endpoint {
            remote: None,
            path: path.into(),
        }
    }

    pub(crate) fn job_input(name: &str, source: Endpoint, mode: Mode) -> JobInput {
        JobInput {
            id: None,
            name: name.into(),
            source,
            target: local("D:\\ziel"),
            mode,
            flags: BTreeMap::new(),
            secret_flags: BTreeMap::new(),
            group: None,
            new_group: None,
            schedule: None,
            windows_password: None,
            take_schedule: false,
            skip_system: false,
            enabled: true,
        }
    }

    fn job_view(e: &Env, id: u32) -> JobView {
        get_state_impl(&e.s)
            .unwrap()
            .jobs
            .into_iter()
            .find(|j| j.id == id)
            .unwrap()
    }

    fn current_fp(e: &Env, job_id: u32) -> String {
        let cfg = lock(&e.s.config).clone();
        let job = cfg.jobs.iter().find(|j| j.id == job_id).unwrap();
        fingerprint(job, &cfg.remotes, &e.s.vault().unwrap()).unwrap()
    }

    pub(crate) fn copy_line(name: &str) -> String {
        format!(
            "{{\"level\":\"notice\",\"msg\":\"Skipped copy as --dry-run is set (size 5)\",\"object\":\"{name}\"}}"
        )
    }

    /// Schreibt einen Probelauf mit Log in den Verlauf, wie ihn der Runner hinterlaesst.
    fn dry_record(e: &Env, job_id: u32, outcome: Outcome, fp: &str, log: &str) -> String {
        let run_id = format!("20261120-080000-{job_id}-abcd");
        let log_rel = format!("logs\\{job_id}\\20261120-080000.log");
        let log_path = e.root().join(&log_rel);
        std::fs::create_dir_all(log_path.parent().unwrap()).unwrap();
        std::fs::write(&log_path, log).unwrap();
        let now = Local::now();
        let record = RunRecord {
            run_id: run_id.clone(),
            job_id,
            started: now,
            ended: now,
            dry_run: true,
            outcome,
            files: 0,
            bytes: 0,
            deleted: 0,
            errors: 0,
            last_error: None,
            log: log_rel,
            fingerprint: fp.into(),
            trigger: Default::default(),
            reason: None,
        };
        history::append(&e.s.paths.history, &record).unwrap();
        run_id
    }

    fn events() -> (OnEvent, Receiver<RunEvent>) {
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        let on: OnEvent = Arc::new(move |ev| {
            let _ = lock(&tx).send(ev);
        });
        (on, rx)
    }

    fn finished(rx: &Receiver<RunEvent>) -> RunRecord {
        loop {
            match rx.recv_timeout(Duration::from_secs(20)).expect("kein Ende") {
                RunEvent::Finished { record } => return record,
                _ => continue,
            }
        }
    }

    #[test]
    fn locked_state_rejects_get_state() {
        let e = env();
        let info = startup_impl(&e.s).unwrap();
        assert!(info.needs_setup);
        assert!(info.locked);
        assert_eq!(info.rclone_version.as_deref(), Some("1.76.0"));
        assert_eq!(get_state_impl(&e.s).unwrap_err().key, "vault.locked");
        assert_eq!(
            save_remote_impl(&e.s, sftp("h")).unwrap_err().key,
            "vault.locked"
        );
        assert_eq!(backends_impl(&e.s).unwrap_err().key, "vault.locked");
        // Einstellungen gehen auch gesperrt.
        let settings = Settings {
            log_open: true,
            ..Settings::default()
        };
        save_settings_impl(&e.s, settings.clone()).unwrap();
        assert_eq!(startup_impl(&e.s).unwrap().settings, settings);
    }

    #[test]
    fn state_never_contains_secret_values() {
        let e = unlocked();
        save_remote_impl(&e.s, sftp("host1")).unwrap();
        let st = get_state_impl(&e.s).unwrap();
        let json = serde_json::to_string(&st).unwrap();
        assert!(!json.contains("geheim"), "{json}");
        assert_eq!(st.remotes[0].secret_keys, ["pass"]);
        let disk = std::fs::read_to_string(&e.s.paths.config).unwrap();
        assert!(!disk.contains("geheim"));
    }

    #[test]
    fn save_remote_none_keeps_some_empty_deletes() {
        let e = unlocked();
        let mut input = sftp("host1");
        input
            .secrets
            .insert("key_file_pass".into(), Some("zwei".into()));
        let id = save_remote_impl(&e.s, input.clone()).unwrap();
        input.id = Some(id);
        input.secrets = BTreeMap::from([
            ("pass".to_string(), None),
            ("key_file_pass".to_string(), Some(String::new())),
        ]);
        assert_eq!(save_remote_impl(&e.s, input).unwrap(), id);
        let cfg = lock(&e.s.config).clone();
        assert_eq!(cfg.remotes.len(), 1);
        let r = &cfg.remotes[0];
        assert_eq!(r.secrets.keys().collect::<Vec<_>>(), ["pass"]);
        let vault = e.s.vault().unwrap();
        assert_eq!(vault.open(&r.secrets["pass"]).unwrap(), "geheim");
    }

    #[test]
    fn delete_remote_in_use_lists_jobs() {
        let e = unlocked();
        let rid = save_remote_impl(&e.s, sftp("host1")).unwrap();
        let src = Endpoint {
            remote: Some(rid),
            path: "/daten".into(),
        };
        save_job_impl(&e.s, job_input("Nacht", src.clone(), Mode::Copy)).unwrap();
        let mut tag = job_input("Tag", local("D:\\quelle"), Mode::Copy);
        tag.target = src;
        save_job_impl(&e.s, tag).unwrap();
        save_job_impl(&e.s, job_input("Lokal", local("D:\\a"), Mode::Copy)).unwrap();
        let err = delete_remote_impl(&e.s, rid).unwrap_err();
        assert_eq!(err.key, "remote.in_use");
        assert_eq!(err.args["jobs"], "Nacht, Tag");
        assert_eq!(lock(&e.s.config).remotes.len(), 1);
        let free = save_remote_impl(&e.s, sftp("host2")).unwrap();
        delete_remote_impl(&e.s, free).unwrap();
        assert_eq!(lock(&e.s.config).remotes.len(), 1);
    }

    #[test]
    fn changing_remote_revokes_job_approval() {
        let e = unlocked();
        let rid = save_remote_impl(&e.s, sftp("host1")).unwrap();
        let src = Endpoint {
            remote: Some(rid),
            path: "/daten".into(),
        };
        let jid = save_job_impl(&e.s, job_input("Nacht", src, Mode::Sync)).unwrap();
        assert!(!job_view(&e, jid).fingerprint_ok);
        let fp = current_fp(&e, jid);
        e.s.update(|cfg| {
            cfg.jobs[0].approved = Some(fp);
            Ok(())
        })
        .unwrap();
        assert!(job_view(&e, jid).fingerprint_ok);
        let mut input = sftp("host2");
        input.id = Some(rid);
        input.secrets.clear();
        save_remote_impl(&e.s, input).unwrap();
        assert!(!job_view(&e, jid).fingerprint_ok);
    }

    #[test]
    fn start_sync_without_approval_fails() {
        let e = unlocked();
        let jid = save_job_impl(&e.s, job_input("Nacht", local("D:\\a"), Mode::Sync)).unwrap();
        let (on, _rx) = events();
        let err = start_run_impl(&e.s, jid, false, on).unwrap_err();
        assert_eq!(err.key, "run.needs_dryrun");
        assert!(e.s.runner.running().is_empty());
    }

    #[test]
    fn token_ref_is_sealed_on_save_and_never_returned() {
        let e = unlocked();
        lock(&e.s.draft_tokens).insert("t1".into(), "TOK".into());
        let mut input = remote_input("Drive", "drive", &[], &[]);
        input.token_ref = Some("t1".into());
        let id = save_remote_impl(&e.s, input).unwrap();
        let cfg = lock(&e.s.config).clone();
        let r = cfg.remotes.iter().find(|r| r.id == id).unwrap();
        assert_eq!(
            e.s.vault().unwrap().open(&r.secrets["token"]).unwrap(),
            "TOK"
        );
        assert!(lock(&e.s.draft_tokens).is_empty());
        let st = get_state_impl(&e.s).unwrap();
        assert_eq!(st.remotes[0].secret_keys, ["token"]);
        assert!(!serde_json::to_string(&st).unwrap().contains("TOK"));
        // Eine unbekannte tokenRef ist ein Fehler, nichts wird gespeichert.
        let mut again = remote_input("Drive 2", "drive", &[], &[]);
        again.token_ref = Some("t1".into());
        assert_eq!(
            save_remote_impl(&e.s, again).unwrap_err().key,
            "remote.token_missing"
        );
        assert_eq!(lock(&e.s.config).remotes.len(), 1);
    }

    #[test]
    fn approve_rejects_cancelled_dryrun() {
        let e = unlocked();
        let jid = save_job_impl(&e.s, job_input("Nacht", local("D:\\a"), Mode::Sync)).unwrap();
        let fp = current_fp(&e, jid);
        let run = dry_record(&e, jid, Outcome::Cancelled, &fp, &copy_line("a.txt"));
        let err = approve_impl(&e.s, jid, run, true).unwrap_err();
        assert_eq!(err.key, "dryrun.cancelled");
        assert!(!job_view(&e, jid).fingerprint_ok);
    }

    #[test]
    fn approve_failed_dryrun_needs_accept_errors() {
        let e = unlocked();
        let jid = save_job_impl(&e.s, job_input("Nacht", local("D:\\a"), Mode::Sync)).unwrap();
        let fp = current_fp(&e, jid);
        // Sauberes Log (error_count 0), aber rclone endete mit Fehler.
        let run = dry_record(&e, jid, Outcome::Failed, &fp, &copy_line("a.txt"));
        let report = dryrun_report_impl(&e.s, run.clone()).unwrap();
        assert_eq!(report.error_count, 0);
        let err = approve_impl(&e.s, jid, run.clone(), false).unwrap_err();
        assert_eq!(err.key, "dryrun.has_errors");
        assert!(!job_view(&e, jid).fingerprint_ok);
        approve_impl(&e.s, jid, run, true).unwrap();
        assert!(job_view(&e, jid).fingerprint_ok);
        assert_eq!(
            lock(&e.s.config).jobs[0].approved.as_deref(),
            Some(fp.as_str())
        );
    }

    #[test]
    fn approve_rejects_stale_fingerprint() {
        let e = unlocked();
        let mut input = job_input("Nacht", local("D:\\a"), Mode::Sync);
        let jid = save_job_impl(&e.s, input.clone()).unwrap();
        let fp = current_fp(&e, jid);
        let run = dry_record(&e, jid, Outcome::Ok, &fp, &copy_line("a.txt"));
        input.id = Some(jid);
        input
            .flags
            .insert("max-delete".into(), FlagValue::Text("5".into()));
        save_job_impl(&e.s, input).unwrap();
        let err = approve_impl(&e.s, jid, run, false).unwrap_err();
        assert_eq!(err.key, "dryrun.stale");
        assert!(lock(&e.s.config).jobs[0].approved.is_none());
    }

    #[test]
    fn dry_run_approve_then_sync_starts() {
        let e = unlocked_with(json!({"stderr_lines": [copy_line("a.txt")]}));
        let jid = save_job_impl(&e.s, job_input("Nacht", local("D:\\a"), Mode::Sync)).unwrap();
        let (on, rx) = events();
        let run = start_run_impl(&e.s, jid, true, on.clone()).unwrap();
        let rec = finished(&rx);
        assert_eq!(rec.outcome, Outcome::Ok);
        assert!(e.record()["args"]
            .as_array()
            .unwrap()
            .contains(&json!("--dry-run")));
        let report = dryrun_report_impl(&e.s, run.clone()).unwrap();
        assert_eq!(report.transfers, ["a.txt"]);
        approve_impl(&e.s, jid, run, false).unwrap();
        let view = job_view(&e, jid);
        assert!(view.fingerprint_ok);
        assert_eq!(view.last_run.unwrap().run_id, rec.run_id);
        start_run_impl(&e.s, jid, false, on).unwrap();
        assert_eq!(finished(&rx).outcome, Outcome::Ok);
        assert_eq!(history_impl(&e.s, jid, 10).unwrap().len(), 2);
    }

    #[test]
    fn secret_flags_reach_rclone_obscured_via_stdin() {
        let e = unlocked();
        let mut input = job_input("Nacht", local("D:\\a"), Mode::Copy);
        input
            .secret_flags
            .insert("crypt-password".into(), Some("geh eim".into()));
        let jid = save_job_impl(&e.s, input.clone()).unwrap();
        let (on, rx) = events();
        start_run_impl(&e.s, jid, false, on).unwrap();
        finished(&rx);
        let rec = e.record();
        assert_eq!(rec["env"]["RCLONE_CRYPT_PASSWORD"], "OBS(geh eim)");
        assert!(!rec["args"].to_string().contains("geh eim"));
        let preview = preview_command_impl(&e.s, input).unwrap();
        assert!(preview.starts_with("copy D:\\a D:\\ziel"), "{preview}");
        assert!(!preview.contains("geh eim"));
        assert_eq!(std::fs::read_dir(&e.s.paths.work).unwrap().count(), 0);
    }

    #[test]
    fn preview_of_oauth_job_writes_nothing() {
        let e = unlocked();
        lock(&e.s.draft_tokens).insert("t1".into(), r#"{"access_token":"KLARTEXT"}"#.into());
        let mut od = remote_input("OD", "onedrive", &[], &[]);
        od.token_ref = Some("t1".into());
        let rid = save_remote_impl(&e.s, od).unwrap();
        let src = Endpoint {
            remote: Some(rid),
            path: "/Doku".into(),
        };
        let preview = preview_command_impl(&e.s, job_input("OD", src, Mode::Copy)).unwrap();
        assert!(preview.contains("--config rclone.conf"), "{preview}");
        assert!(!preview.contains("KLARTEXT"));
        // Nicht einmal kurzzeitig: work\ wird gar nicht erst angelegt.
        assert!(
            !e.s.paths.work.exists(),
            "Vorschau hat unter work\\ geschrieben"
        );
    }

    #[test]
    fn save_job_rejects_secret_option_as_plain_flag() {
        let e = unlocked();
        let mut input = job_input("Nacht", local("D:\\a"), Mode::Copy);
        input
            .flags
            .insert("client-pass".into(), FlagValue::Text("klar".into()));
        let err = save_job_impl(&e.s, input.clone()).unwrap_err();
        assert_eq!(err.key, "job.flag_secret");
        assert_eq!(err.args["flag"], "client-pass");
        assert!(lock(&e.s.config).jobs.is_empty());
        // Als Geheim-Flag ist es richtig.
        input.flags.clear();
        input
            .secret_flags
            .insert("client-pass".into(), Some("geheim".into()));
        save_job_impl(&e.s, input).unwrap();
    }

    #[test]
    fn save_remote_rejects_secret_backend_option_as_field() {
        let e = unlocked();
        let input = remote_input("Server", "sftp", &[("host", "h"), ("pass", "klar")], &[]);
        let err = save_remote_impl(&e.s, input).unwrap_err();
        assert_eq!(err.key, "remote.field_secret");
        assert_eq!(err.args["field"], "pass");
        let input = remote_input("S3", "s3", &[("secret_access_key", "klar")], &[]);
        assert_eq!(
            save_remote_impl(&e.s, input).unwrap_err().key,
            "remote.field_secret"
        );
        assert!(lock(&e.s.config).remotes.is_empty());
        // Sensibel, aber nicht geheim (Host, Benutzer, IDs): erlaubt.
        let ok = remote_input("S3", "s3", &[("access_key_id", "AKIA")], &[]);
        save_remote_impl(&e.s, ok).unwrap();
    }

    #[test]
    fn save_job_rejects_blocked_flags() {
        let e = unlocked();
        let mut input = job_input("Nacht", local("D:\\a"), Mode::Copy);
        input.flags.insert("dry-run".into(), FlagValue::Bool(true));
        let err = save_job_impl(&e.s, input.clone()).unwrap_err();
        assert_eq!(err.key, "job.flag_blocked");
        assert_eq!(err.args["flag"], "dry-run");
        for flag in ["dump", "combined", "missing-on-dst"] {
            let mut i = input.clone();
            i.flags.clear();
            i.flags.insert(flag.into(), FlagValue::Text("x".into()));
            let err = save_job_impl(&e.s, i).unwrap_err();
            assert_eq!(err.key, "job.flag_blocked", "{flag}");
        }
    }

    #[test]
    fn test_remote_sftp_requires_host_key() {
        let e = unlocked();
        let mut input = sftp("host1");
        input.host_key = None;
        let err = test_remote_impl(&e.s, input).unwrap_err();
        assert_eq!(err.key, "remote.hostkey_required");
        // Mit Host-Key laeuft der Test, das Passwort geht verschleiert ueber die Umgebung.
        test_remote_impl(&e.s, sftp("host1")).unwrap();
        let rec = e.record();
        assert_eq!(rec["env"]["RCLONE_CONFIG_R0_PASS"], "OBS(geheim)");
        assert!(!rec["args"].to_string().contains("geheim"));
    }

    #[test]
    fn recovered_tokens_are_sealed_after_unlock() {
        let e = unlocked();
        let id = save_remote_impl(&e.s, remote_input("Drive", "drive", &[], &[])).unwrap();
        // Absturz mitten im Lauf: die Lauf-Config mit dem rotierten Token liegt noch da.
        let run_dir = e.s.paths.work.join("20261120-080000-deadbeef");
        std::fs::create_dir_all(&run_dir).unwrap();
        syncject_core::testutil::age_dir(&run_dir);
        std::fs::write(
            run_dir.join("rclone.conf"),
            format!("[R{id}]\ntype = drive\ntoken = {{\"a\":1}}\n"),
        )
        .unwrap();
        let s2 = Arc::new(AppState::new(e.s.paths.clone()));
        let info = startup_impl(&s2).unwrap();
        assert!(info.locked && !info.needs_setup);
        startup_impl(&s2).unwrap();
        // (a) Vor dem Entsperren bleibt die Lauf-Config liegen: Schliessen verliert nichts.
        assert!(run_dir.join("rclone.conf").exists());
        assert_eq!(
            unlock_impl(&s2, "falsch".into()).unwrap_err().key,
            "vault.wrong_password"
        );
        assert!(run_dir.join("rclone.conf").exists());
        // (b) Nach dem Entsperren: versiegelt, gespeichert, work\ weg.
        unlock_impl(&s2, "pw".into()).unwrap();
        assert!(!e.s.paths.work.exists());
        let disk = std::fs::read_to_string(&s2.paths.config).unwrap();
        assert!(!disk.contains("\"a\":1"), "{disk}");
        let Loaded::Ok(cfg) = store::load(&s2.paths).unwrap() else {
            panic!("Konfiguration fehlt")
        };
        let sealed = &cfg.remotes[0].secrets["token"];
        assert_eq!(s2.vault().unwrap().open(sealed).unwrap(), "{\"a\":1}");
        // (c) Ein zweites Entsperren raeumt work\ nicht noch einmal (dort koennten Laeufe stecken).
        let later = s2.paths.work.join("20261120-090000-cafecafe");
        std::fs::create_dir_all(&later).unwrap();
        std::fs::write(
            later.join("rclone.conf"),
            format!("[R{id}]\ntype = drive\ntoken = {{\"b\":2}}\n"),
        )
        .unwrap();
        unlock_impl(&s2, "pw".into()).unwrap();
        assert!(later.join("rclone.conf").exists());
        let sealed = lock(&s2.config).remotes[0].secrets["token"].clone();
        assert_eq!(s2.vault().unwrap().open(&sealed).unwrap(), "{\"a\":1}");
    }

    #[test]
    fn disabled_job_cannot_start_and_keeps_approval() {
        let e = unlocked();
        let id = save_job_impl(&e.s, job_input("A", local("D:\\quelle"), Mode::Copy)).unwrap();
        e.s.update(|cfg| {
            cfg.jobs.iter_mut().find(|j| j.id == id).unwrap().approved = Some("frei".into());
            Ok(())
        })
        .unwrap();
        set_job_enabled_impl(&e.s, id, false).unwrap();
        for dry in [true, false] {
            let (on, _rx) = events();
            assert_eq!(start_run_impl(&e.s, id, dry, on).unwrap_err().key, "job.disabled");
        }
        let view = get_state_impl(&e.s).unwrap().jobs.into_iter().find(|j| j.id == id).unwrap();
        assert!(!view.enabled);
        assert_eq!(view.approved.as_deref(), Some("frei"));
        // Speichern aus dem Formular uebernimmt den Schalter.
        let mut input = job_input("A", local("D:\\quelle"), Mode::Copy);
        input.id = Some(id);
        input.enabled = true;
        save_job_impl(&e.s, input).unwrap();
        assert!(lock(&e.s.config).jobs.iter().find(|j| j.id == id).unwrap().enabled);
        assert_eq!(set_job_enabled_impl(&e.s, 999, false).unwrap_err().key, "job.missing");
        let parsed: JobInput = serde_json::from_value(serde_json::json!({
            "id": null, "name": "x", "source": {"remote": null, "path": "a"},
            "target": {"remote": null, "path": "b"}, "mode": "copy", "flags": {}
        }))
        .unwrap();
        assert!(parsed.enabled, "ohne Angabe aktiv");
    }

    #[test]
    fn delete_run_removes_record_and_log() {
        let e = unlocked();
        let id = save_job_impl(&e.s, job_input("A", local("D:\\quelle"), Mode::Copy)).unwrap();
        let run_id = dry_record(&e, id, Outcome::Failed, "fp", "x");
        let log = e.root().join(format!("logs\\{id}\\20261120-080000.log"));
        assert!(log.is_file());
        // Falscher Job: nichts passiert.
        assert_eq!(delete_run_impl(&e.s, id + 1, run_id.clone()).unwrap_err().key, "history.not_found");
        assert_eq!(history_impl(&e.s, id, 10).unwrap().len(), 1);
        delete_run_impl(&e.s, id, run_id.clone()).unwrap();
        assert!(history_impl(&e.s, id, 10).unwrap().is_empty());
        assert!(!log.exists());
        assert_eq!(delete_run_impl(&e.s, id, run_id).unwrap_err().key, "history.not_found");
    }

    #[test]
    fn repair_folder_icons_only_for_local_target() {
        let e = unlocked();
        let target = e.root().join("ziel");
        std::fs::create_dir_all(target.join("A")).unwrap();
        std::fs::write(target.join("A").join("desktop.ini"), "x").unwrap();
        let mut input = job_input("Lokal", local("D:\\quelle"), Mode::Copy);
        input.target = local(&target.display().to_string());
        let id = save_job_impl(&e.s, input).unwrap();
        let r = repair_folder_icons_impl(&e.s, id).unwrap();
        assert_eq!(r.count, 1);
        assert!(r.errors.is_empty());
        std::process::Command::new("attrib").args(["-h", "-s"]).arg(target.join("A").join("desktop.ini")).status().unwrap();
        std::process::Command::new("attrib").arg("-r").arg(target.join("A")).status().unwrap();
        let rid = save_remote_impl(&e.s, remote_input("NAS", "smb", &[("host", "nas")], &[])).unwrap();
        let mut remote = job_input("Remote", local("D:\\quelle"), Mode::Copy);
        remote.target = Endpoint { remote: Some(rid), path: "x".into() };
        let rjob = save_job_impl(&e.s, remote).unwrap();
        assert_eq!(repair_folder_icons_impl(&e.s, rjob).unwrap_err().key, "job.icons_local_only");
    }

    /// Ohne Master-Passwort: offen nach jedem Start, einrichten sperrt, entfernen oeffnet wieder.
    #[test]
    fn master_password_is_optional() {
        let e = env();
        assert_eq!(open_vault_impl(&e.s).unwrap(), Access::Open);
        assert_eq!(lock_impl(&e.s).unwrap_err().key, "vault.no_password");
        let rid = save_remote_impl(&e.s, remote_input("NAS", "smb", &[("host", "nas")], &[("pass", Some("geheim"))])).unwrap();
        let secret = |s: &AppState| {
            let sealed = lock(&s.config).remotes.iter().find(|r| r.id == rid).unwrap().secrets["pass"].clone();
            s.vault().unwrap().open(&sealed).unwrap()
        };
        let start = || {
            let s = AppState::new(e.s.paths.clone());
            let access = open_vault_impl(&s).unwrap();
            (s, access)
        };
        let (s, access) = start();
        assert_eq!((access, secret(&s).as_str()), (Access::Open, "geheim"));
        // Einrichten: der Schluessel steht auch in der Sicherung nicht mehr
        change_password_impl(&s, String::new(), Some("neu".into())).unwrap();
        for file in [&s.paths.config, &s.paths.config_bak] {
            let cfg = store::read_config(file).unwrap();
            assert!(cfg.has_password() && syncject_core::machinekey::open_vault(&cfg).is_err());
        }
        let (s, access) = start();
        assert_eq!(access, Access::Password);
        assert_eq!(s.vault().unwrap_err().key, "vault.locked");
        unlock_impl(&s, "neu".into()).unwrap();
        // Entfernen braucht das alte Passwort
        assert_eq!(change_password_impl(&s, "falsch".into(), None).unwrap_err().key, "vault.wrong_password");
        change_password_impl(&s, "neu".into(), None).unwrap();
        let (s, access) = start();
        assert_eq!((access, secret(&s).as_str()), (Access::Open, "geheim"));
        // Kopie auf einem fremden Rechner: der Schluessel fehlt, zuruecksetzen faengt neu an
        s.update(|c| Ok(c.schedule.keys.clear())).unwrap();
        let (s, access) = start();
        assert_eq!(access, Access::Foreign);
        reset_vault_impl(&s).unwrap();
        assert_eq!(open_vault_impl(&s).unwrap(), Access::Open);
        assert!(lock(&s.config).remotes[0].secrets.is_empty());
    }

    #[test]
    fn setup_vault_recovers_work_once() {
        let e = env();
        let run_dir = e.s.paths.work.join("20261120-080000-deadbeef");
        std::fs::create_dir_all(&run_dir).unwrap();
        syncject_core::testutil::age_dir(&run_dir);
        std::fs::write(run_dir.join("rclone.conf"), "[R1]\ntoken = x\n").unwrap();
        startup_impl(&e.s).unwrap();
        assert!(run_dir.exists());
        setup_vault_impl(&e.s, "pw".into()).unwrap();
        assert!(!e.s.paths.work.exists());
    }

    #[test]
    fn broken_config_without_backup_is_never_overwritten() {
        let e = env();
        std::fs::write(&e.s.paths.config, "{kaputt").unwrap();
        assert_eq!(startup_impl(&e.s).unwrap_err().key, "config.broken");
        let err = save_settings_impl(&e.s, Settings::default()).unwrap_err();
        assert_eq!(err.key, "config.broken");
        assert_eq!(
            setup_vault_impl(&e.s, "pw".into()).unwrap_err().key,
            "config.broken"
        );
        assert_eq!(
            std::fs::read_to_string(&e.s.paths.config).unwrap(),
            "{kaputt"
        );
    }

    #[test]
    fn change_password_and_reset() {
        let e = unlocked();
        save_remote_impl(&e.s, sftp("host1")).unwrap();
        assert_eq!(
            change_password_impl(&e.s, "falsch".into(), Some("neu".into()))
                .unwrap_err()
                .key,
            "vault.wrong_password"
        );
        change_password_impl(&e.s, "pw".into(), Some("neu".into())).unwrap();
        let s2 = AppState::new(e.s.paths.clone());
        startup_impl(&s2).unwrap();
        unlock_impl(&s2, "neu".into()).unwrap();
        let sealed = lock(&s2.config).remotes[0].secrets["pass"].clone();
        assert_eq!(s2.vault().unwrap().open(&sealed).unwrap(), "geheim");
        reset_vault_impl(&s2).unwrap();
        let info = startup_impl(&s2).unwrap();
        assert!(info.needs_setup && info.locked);
        assert!(lock(&s2.config).remotes[0].secrets.is_empty());
    }

    #[test]
    fn open_log_only_inside_root() {
        let e = unlocked();
        let log = e.root().join("logs").join("1").join("x.log");
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        std::fs::write(&log, "x").unwrap();
        assert_eq!(open_log_impl(&e.s, "logs\\1\\x.log".into()).unwrap(), log);
        assert_eq!(open_folder_impl(&e.s).unwrap(), e.root());
        // Im App-Ordner, aber nicht unter logs\: auch nicht erlaubt.
        std::fs::write(e.root().join("notiz.txt"), "x").unwrap();
        for bad in [
            "C:\\Windows\\win.ini",
            "..\\fremd.log",
            "logs\\fehlt.log",
            "syncject.json",
            "notiz.txt",
            "rclone.exe",
            "logs\\..\\notiz.txt",
            "logs",
            "logs\\1",
        ] {
            let err = open_log_impl(&e.s, bad.into()).unwrap_err();
            assert_eq!(err.key, "path.outside_root", "{bad}");
        }
    }

    #[test]
    fn obscure_goes_through_rclone_stdin() {
        let e = env();
        assert_eq!(obscure(&e.s.paths, "geh eim").unwrap(), "OBS(geh eim)");
        assert_eq!(e.record()["args"], json!(["obscure", "-"]));
        assert_eq!(std::fs::read_dir(&e.s.paths.work).unwrap().count(), 0);
    }

    #[test]
    fn confirm_close_cancels_running_jobs() {
        let lines: Vec<String> = (0..50).map(|i| copy_line(&format!("{i}.txt"))).collect();
        let e = unlocked_with(json!({"stderr_lines": lines, "delay_ms": 200}));
        let jid = save_job_impl(&e.s, job_input("Nacht", local("D:\\a"), Mode::Copy)).unwrap();
        let (on, rx) = events();
        start_run_impl(&e.s, jid, false, on).unwrap();
        assert_eq!(get_state_impl(&e.s).unwrap().running.len(), 1);
        confirm_close_impl(&e.s);
        assert!(e.s.runner.running().is_empty());
        assert_eq!(finished(&rx).outcome, Outcome::Cancelled);
    }

    #[test]
    fn window_size_is_saved() {
        let e = env();
        startup_impl(&e.s).unwrap();
        save_window_impl(&e.s, 1300, 900).unwrap();
        let Loaded::Ok(cfg) = store::load(&e.s.paths).unwrap() else {
            panic!("Konfiguration fehlt")
        };
        assert_eq!(cfg.settings.window, Some((1300, 900)));
    }
    const PEM: &str = "-----BEGIN OPENSSH PRIVATE KEY-----
abc
-----END OPENSSH PRIVATE KEY-----
";

    /// Schluesseldatei im Testordner.
    fn key_file(dir: &tempfile::TempDir, name: &str, content: &[u8]) -> String {
        let p = dir.path().join(name);
        std::fs::write(&p, content).unwrap();
        p.display().to_string()
    }

    #[test]
    fn read_key_file_keeps_content_in_core_and_returns_ref() {
        let dir = test_dir();
        let path = key_file(&dir, "id ed25519", PEM.as_bytes());
        let e = env();
        assert_eq!(
            read_key_file_impl(&e.s, path.clone()).unwrap_err().key,
            "vault.locked"
        );

        let e = unlocked();
        let key_ref = read_key_file_impl(&e.s, path).unwrap();
        assert!(!key_ref.contains("PRIVATE"));
        assert_eq!(lock(&e.s.draft_keys)[&key_ref], PEM);

        let big = key_file(&dir, "big", &vec![b'a'; KEY_FILE_MAX + 1]);
        assert_eq!(
            read_key_file_impl(&e.s, big).unwrap_err().key,
            "remote.key_file_failed"
        );
        let missing = dir.path().join("fehlt").display().to_string();
        assert_eq!(
            read_key_file_impl(&e.s, missing).unwrap_err().key,
            "remote.key_file_failed"
        );
        assert_eq!(lock(&e.s.draft_keys).len(), 1);
    }

    #[test]
    fn read_key_file_rejects_files_that_are_no_private_key() {
        let e = unlocked();
        let dir = test_dir();
        for (name, content) in [
            (
                "hosts",
                "127.0.0.1 localhost
",
            ),
            (
                "id_ed25519.pub",
                "ssh-ed25519 AAAA anna@pc
",
            ),
            (
                "cert.pem",
                "-----BEGIN CERTIFICATE-----
abc
",
            ),
        ] {
            let err =
                read_key_file_impl(&e.s, key_file(&dir, name, content.as_bytes())).unwrap_err();
            assert_eq!(err.key, "remote.key_file_failed", "{name}");
            assert!(!err.args["detail"].contains("abc"));
        }
        assert!(lock(&e.s.draft_keys).is_empty());
    }

    #[test]
    fn key_ref_is_sealed_as_key_pem_on_save_and_never_returned() {
        let e = unlocked();
        let dir = test_dir();
        let key_ref = read_key_file_impl(&e.s, key_file(&dir, "k", PEM.as_bytes())).unwrap();
        let mut input = sftp("host1");
        input.key_ref = Some(key_ref.clone());
        let id = save_remote_impl(&e.s, input).unwrap();
        let cfg = lock(&e.s.config).clone();
        let r = cfg.remotes.iter().find(|r| r.id == id).unwrap();
        assert_eq!(
            e.s.vault().unwrap().open(&r.secrets["key_pem"]).unwrap(),
            PEM
        );
        assert!(lock(&e.s.draft_keys).is_empty());
        let st = get_state_impl(&e.s).unwrap();
        assert!(st.remotes[0].secret_keys.contains(&"key_pem".to_string()));
        assert!(!serde_json::to_string(&st).unwrap().contains("PRIVATE KEY"));
        // Verbraucht: ein zweites Speichern mit derselben keyRef scheitert, nichts wird gespeichert.
        let mut again = sftp("host2");
        again.key_ref = Some(key_ref);
        assert_eq!(
            save_remote_impl(&e.s, again).unwrap_err().key,
            "remote.key_missing"
        );
        assert_eq!(lock(&e.s.config).remotes.len(), 1);
    }

    #[test]
    fn test_remote_uses_key_ref_without_consuming_it() {
        let e = unlocked();
        let dir = test_dir();
        let key_ref = read_key_file_impl(&e.s, key_file(&dir, "k", PEM.as_bytes())).unwrap();
        let mut input = sftp("host1");
        input.key_ref = Some(key_ref.clone());
        test_remote_impl(&e.s, input).unwrap();
        let rec = e.record();
        assert_eq!(
            rec["env"]["RCLONE_CONFIG_R0_KEY_PEM"],
            "-----BEGIN OPENSSH PRIVATE KEY-----\\nabc\\n-----END OPENSSH PRIVATE KEY-----\\n"
        );
        assert!(!rec["args"].to_string().contains("PRIVATE"));
        assert!(lock(&e.s.draft_keys).contains_key(&key_ref));
    }

    // ---- Gruppen ----

    #[test]
    fn save_group_rejects_empty_and_duplicate_names() {
        let e = unlocked();
        let id = save_group_impl(&e.s, None, " VMs ".into()).unwrap();
        assert_eq!(get_state_impl(&e.s).unwrap().groups[0].name, "VMs");
        assert_eq!(
            save_group_impl(&e.s, None, "  ".into()).unwrap_err().key,
            "group.name_empty"
        );
        assert_eq!(
            save_group_impl(&e.s, None, "vms".into()).unwrap_err().key,
            "group.name_taken"
        );
        // dieselbe Gruppe mit gleichem Namen speichern ist erlaubt
        assert_eq!(save_group_impl(&e.s, Some(id), "VMs".into()).unwrap(), id);
    }

    #[test]
    fn rename_to_existing_name_is_rejected() {
        let e = unlocked();
        save_group_impl(&e.s, None, "VMs".into()).unwrap();
        let b = save_group_impl(&e.s, None, "Server".into()).unwrap();
        assert_eq!(
            save_group_impl(&e.s, Some(b), "vms".into())
                .unwrap_err()
                .key,
            "group.name_taken"
        );
        save_group_impl(&e.s, Some(b), "Rechner".into()).unwrap();
        let names: Vec<String> = get_state_impl(&e.s)
            .unwrap()
            .groups
            .into_iter()
            .map(|g| g.name)
            .collect();
        assert!(names.contains(&"Rechner".to_string()));
        assert_eq!(
            save_group_impl(&e.s, Some(999), "X".into())
                .unwrap_err()
                .key,
            "group.missing"
        );
    }

    #[test]
    fn new_group_in_job_reuses_existing_name_case_insensitive() {
        let e = unlocked();
        let g = save_group_impl(&e.s, None, "VMs".into()).unwrap();
        let mut job = job_input("A", local(r"D:\a"), Mode::Copy);
        job.new_group = Some(" vms ".into());
        let a = save_job_impl(&e.s, job).unwrap();
        assert_eq!(job_view(&e, a).group, Some(g));
        assert_eq!(get_state_impl(&e.s).unwrap().groups.len(), 1);
        let mut job = job_input("B", local(r"D:\b"), Mode::Copy);
        job.new_group = Some("Neu".into());
        let b = save_job_impl(&e.s, job).unwrap();
        let groups = get_state_impl(&e.s).unwrap().groups;
        assert_eq!(groups.len(), 2);
        let neu = groups.iter().find(|x| x.name == "Neu").unwrap().id;
        assert_eq!(job_view(&e, b).group, Some(neu));
        // unbekannte Gruppe (geloescht, waehrend das Formular offen war): ohne Gruppe speichern
        let mut job = job_input("C", local(r"D:\c"), Mode::Copy);
        job.group = Some(4711);
        let c = save_job_impl(&e.s, job).unwrap();
        assert_eq!(job_view(&e, c).group, None);
    }

    #[test]
    fn delete_group_moves_jobs_to_none() {
        let e = unlocked();
        let g = save_group_impl(&e.s, None, "VMs".into()).unwrap();
        let mut job = job_input("A", local(r"D:\a"), Mode::Copy);
        job.group = Some(g);
        let a = save_job_impl(&e.s, job).unwrap();
        delete_group_impl(&e.s, g).unwrap();
        let st = get_state_impl(&e.s).unwrap();
        assert!(st.groups.is_empty());
        assert_eq!(st.jobs.len(), 1);
        assert_eq!(job_view(&e, a).group, None);
    }

    #[test]
    fn collapsed_is_saved() {
        let e = unlocked();
        let g = save_group_impl(&e.s, None, "VMs".into()).unwrap();
        set_group_collapsed_impl(&e.s, g, true).unwrap();
        let file = std::fs::read_to_string(&e.s.paths.config).unwrap();
        assert!(file.contains("\"collapsed\": true"));
        assert!(get_state_impl(&e.s).unwrap().groups[0].collapsed);
    }

    #[test]
    fn moving_job_between_groups_keeps_approval() {
        let e = unlocked();
        let g = save_group_impl(&e.s, None, "VMs".into()).unwrap();
        let a = save_job_impl(&e.s, job_input("A", local(r"D:\a"), Mode::Sync)).unwrap();
        let vault = e.s.vault().unwrap();
        e.s.update(|cfg| {
            let fp = syncject_core::command::fingerprint(
                cfg.jobs.iter().find(|j| j.id == a).unwrap(),
                &cfg.remotes,
                &vault,
            )?;
            cfg.jobs.iter_mut().find(|j| j.id == a).unwrap().approved = Some(fp);
            Ok(())
        })
        .unwrap();
        assert!(job_view(&e, a).fingerprint_ok);
        let mut job = job_input("A", local(r"D:\a"), Mode::Sync);
        job.id = Some(a);
        job.group = Some(g);
        save_job_impl(&e.s, job).unwrap();
        assert!(job_view(&e, a).fingerprint_ok);
    }
}
