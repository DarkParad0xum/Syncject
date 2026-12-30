//! Zeitplan in der App: Aufgaben anmelden, aendern, abmelden und den Zustand je Job fuer die
//! Ansichten. Die Aufgabenplanung steckt hinter `TaskApi`, damit Tests sie nie anfassen.

use std::collections::BTreeMap;
use std::path::PathBuf;

use chrono::Local;
use serde::Serialize;

use syncject_core::error::{CoreError, Result};
use syncject_core::machinekey::{self, Account};
use syncject_core::meta;
use syncject_core::model::{Config, Job, Mode, Schedule};
use syncject_core::paths::AppPaths;
use syncject_core::schedule;
use syncject_core::tasks::{self, task_name, task_xml, TaskStatus};
use syncject_core::vault::Vault;

use crate::commands::uses_remote;

/// Die Windows-Aufgabenplanung, in Tests ersetzt.
pub trait TaskApi: Send + Sync {
    fn register(&self, name: &str, xml: &str, logon: &str, password: Option<&str>) -> Result<()>;
    fn delete(&self, name: &str) -> Result<()>;
    fn status(&self, name: &str) -> Result<Option<TaskStatus>>;
    fn list_own(&self, paths: &AppPaths, user: &str) -> Result<Vec<(String, u32)>>;
    /// Zustand aller Aufgaben dieses Kontos und Ordners, mit einer Verbindung.
    fn statuses(&self, paths: &AppPaths, user: &str) -> Result<BTreeMap<String, TaskStatus>>;
}

pub struct RealTasks;

impl TaskApi for RealTasks {
    fn register(&self, name: &str, xml: &str, logon: &str, password: Option<&str>) -> Result<()> {
        tasks::register(name, xml, logon, password)
    }
    fn delete(&self, name: &str) -> Result<()> {
        tasks::delete(name)
    }
    fn status(&self, name: &str) -> Result<Option<TaskStatus>> {
        tasks::status(name)
    }
    fn list_own(&self, paths: &AppPaths, user: &str) -> Result<Vec<(String, u32)>> {
        tasks::list_own(paths, user)
    }
    fn statuses(&self, paths: &AppPaths, user: &str) -> Result<BTreeMap<String, TaskStatus>> {
        tasks::statuses(paths, user)
    }
}

/// Zeitplan eines Jobs fuer die Ansichten.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleView {
    pub schedule: Schedule,
    /// Gehoert zu diesem Konto auf diesem Rechner.
    pub here: bool,
    /// Naechste Ausfuehrung (RFC 3339), nur hier und bei Uhrzeit-Plaenen.
    pub next_run: Option<String>,
    /// `schedule.p.*`: other_host, task_missing, task_path, password, key, approval.
    pub problem: Option<String>,
}

fn exe() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}

fn sid_of(account: &Account) -> &str {
    account.id.split_once('\\').map_or("", |(_, sid)| sid)
}

fn uses_oauth(cfg: &Config, job: &Job, paths: &AppPaths) -> Result<bool> {
    let used: Vec<_> = cfg.remotes.iter().filter(|r| uses_remote(job, r.id)).collect();
    if used.is_empty() {
        return Ok(false);
    }
    let backends = meta::backends(paths)?;
    Ok(used
        .iter()
        .any(|r| backends.iter().any(|b| b.name == r.backend && b.oauth)))
}

/// Was beim Speichern eines Jobs mit dem Zeitplan passiert. `job` ist der neu gebaute Job
/// (ohne Zeitplan), `old` der gespeicherte, `cfg` ein Stand der Konfiguration (fuer OAuth).
/// Meldet die Aufgabe an, aendert oder loescht sie, bevor die Konfiguration gespeichert wird:
/// scheitert das, bleibt alles beim Alten. Laeuft ohne die config-Sperre (Windows prueft ein
/// Passwort mitunter sekundenlang). Ein Zeitplan eines anderen Kontos bleibt, ausser `take`.
#[allow(clippy::too_many_arguments)]
pub fn prepare(
    cfg: &Config,
    old: Option<&Job>,
    job: &Job,
    input: Option<&Schedule>,
    take: bool,
    password: Option<&str>,
    paths: &AppPaths,
    tasks: &dyn TaskApi,
) -> Result<Option<Schedule>> {
    let old_s = old.and_then(|j| j.schedule.clone());
    // Ohne Zeitplan vorher und nachher braucht es kein Windows-Konto.
    if old_s.is_none() && input.is_none() {
        return Ok(None);
    }
    let account = machinekey::account()?;
    if let Some(o) = &old_s {
        if o.host != account.id && !take {
            return Ok(old_s);
        }
    }
    let name = task_name(paths, &account.user, job.id);
    let Some(mut s) = input.cloned() else {
        if old_s.is_some() {
            tasks.delete(&name)?;
        }
        return Ok(None);
    };
    s.host = account.id.clone();
    s.host_label = account.label.clone();
    schedule::validate(&s)?;
    if uses_oauth(cfg, job, paths)? {
        return Err(CoreError::new("schedule.oauth"));
    }
    let exe = exe();
    let same_task = tasks
        .status(&name)
        .ok()
        .flatten()
        .is_some_and(|st| st.exe == exe.display().to_string());
    let password = password.filter(|p| !p.is_empty());
    // Neues Windows-Passwort (etwa nach einer Aenderung): auch bei gleichem Zeitplan neu anmelden.
    let new_password = s.unattended && password.is_some();
    if old_s.as_ref() != Some(&s) || !same_task || new_password {
        if s.unattended && password.is_none() {
            return Err(CoreError::new("schedule.password_needed"));
        }
        let xml = task_xml(&s, &exe, job.id, sid_of(&account));
        let password = if s.unattended { password } else { None };
        tasks.register(&name, &xml, &account.logon, password)?;
    }
    Ok(Some(s))
}

/// Gehoert der Zeitplan zu diesem Konto? Dann braucht die Konfiguration seinen Schluessel.
pub fn is_mine(s: Option<&Schedule>) -> bool {
    s.is_some_and(|s| machinekey::account().is_ok_and(|a| a.id == s.host))
}

/// Job wird geloescht: seine Aufgabe auf diesem Konto mit. Fehler sind egal, eine verwaiste
/// Aufgabe ueberspringt mit "kein Zeitplan".
pub fn forget(job: &Job, paths: &AppPaths, tasks: &dyn TaskApi) {
    let Ok(account) = machinekey::account() else {
        return;
    };
    if job.schedule.as_ref().is_some_and(|s| s.host == account.id) {
        let _ = tasks.delete(&task_name(paths, &account.user, job.id));
    }
}

/// Plant dieses Konto Jobs? Dann gehoert sein Schluessel in die Konfiguration.
pub fn plans_here(cfg: &Config) -> bool {
    let Ok(account) = machinekey::account() else {
        return false;
    };
    cfg.jobs
        .iter()
        .any(|j| j.schedule.as_ref().is_some_and(|s| s.host == account.id))
}

/// Nach dem Entsperren: fehlt der Schluessel dieses Kontos oder passt er nicht mehr, obwohl
/// hier Jobs geplant sind, wird er neu abgelegt. `Some(cfg)`, wenn sich etwas aendert.
pub fn heal_key(cfg: &Config, vault: &Vault) -> Option<Config> {
    if !plans_here(cfg) || machinekey::vault_for(cfg).is_ok() {
        return None;
    }
    let mut next = cfg.clone();
    machinekey::store(&mut next, vault).ok()?;
    Some(next)
}

/// Tresor zurueckgesetzt: alle Aufgaben dieses Kontos und Ordners abmelden.
pub fn forget_all(paths: &AppPaths, tasks: &dyn TaskApi) {
    let Ok(account) = machinekey::account() else {
        return;
    };
    for (name, _) in tasks.list_own(paths, &account.user).unwrap_or_default() {
        let _ = tasks.delete(&name);
    }
}

/// Einmal je `get_state` berechnet.
pub struct ViewCtx {
    account: Option<Account>,
    key_ok: bool,
    exe: String,
    /// Aufgaben dieses Kontos und Ordners, einmal je Ansicht abgefragt.
    tasks: BTreeMap<String, TaskStatus>,
}

impl ViewCtx {
    pub fn new(cfg: &Config, paths: &AppPaths, tasks: &dyn TaskApi) -> ViewCtx {
        let account = machinekey::account().ok();
        let any_here = account.as_ref().is_some_and(|a| {
            cfg.jobs
                .iter()
                .any(|j| j.schedule.as_ref().is_some_and(|s| s.host == a.id))
        });
        let found = match (&account, any_here) {
            (Some(a), true) => tasks.statuses(paths, &a.user).unwrap_or_default(),
            _ => BTreeMap::new(),
        };
        ViewCtx {
            account,
            key_ok: machinekey::vault_for(cfg).is_ok(),
            exe: exe().display().to_string(),
            tasks: found,
        }
    }
}

pub fn view(job: &Job, fingerprint_ok: bool, ctx: &ViewCtx, paths: &AppPaths) -> Option<ScheduleView> {
    let s = job.schedule.clone()?;
    let here = ctx.account.as_ref().is_some_and(|a| a.id == s.host);
    let problem = if !here {
        Some("schedule.p.other_host")
    } else if !s.enabled {
        None
    } else {
        let user = ctx.account.as_ref().map_or("", |a| a.user.as_str());
        match ctx.tasks.get(&task_name(paths, user, job.id)).cloned() {
            None => Some("schedule.p.task_missing"),
            Some(st) if st.exe != ctx.exe => Some("schedule.p.task_path"),
            Some(st) if tasks::is_logon_failure(st.last_result) => Some("schedule.p.password"),
            Some(_) if !ctx.key_ok => Some("schedule.p.key"),
            Some(_) if job.mode == Mode::Sync && !fingerprint_ok => Some("schedule.p.approval"),
            Some(_) => None,
        }
    };
    let next_run = if here {
        schedule::next_run(&s, Local::now()).map(|t| t.to_rfc3339())
    } else {
        None
    };
    Some(ScheduleView {
        schedule: s,
        here,
        next_run,
        problem: problem.map(str::to_string),
    })
}

/// Aufgabenplanung zum Testen: merkt sich Aufrufe und Aufgaben.
#[cfg(test)]
#[derive(Default)]
pub struct FakeTasks {
    calls: std::sync::Mutex<Vec<String>>,
    tasks: std::sync::Mutex<std::collections::BTreeMap<String, TaskStatus>>,
    fail: std::sync::Mutex<Option<String>>,
    on_register: std::sync::Mutex<Option<Hook>>,
    /// Aufrufe von `status` und `statuses`
    lookups: std::sync::Mutex<(usize, usize)>,
    on_delete: std::sync::Mutex<Option<Hook>>,
}

#[cfg(test)]
type Hook = Box<dyn Fn() + Send + Sync>;

#[cfg(test)]
impl FakeTasks {
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
    pub fn forget_all(&self) {
        self.tasks.lock().unwrap().clear();
    }
    pub fn fail_next(&self, key: &str) {
        *self.fail.lock().unwrap() = Some(key.into());
    }
    /// Laeuft bei jedem `register`, etwa um den Zustand der App waehrenddessen zu pruefen.
    pub fn hook_register(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.on_register.lock().unwrap() = Some(Box::new(f));
    }
    pub fn reset_lookups(&self) {
        *self.lookups.lock().unwrap() = (0, 0);
    }
    pub fn lookups(&self) -> (usize, usize) {
        *self.lookups.lock().unwrap()
    }
    pub fn hook_delete(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.on_delete.lock().unwrap() = Some(Box::new(f));
    }
    pub fn set_last_result(&self, name: &str, code: i32) {
        if let Some(t) = self.tasks.lock().unwrap().get_mut(name) {
            t.last_result = code;
        }
    }
}

#[cfg(test)]
impl TaskApi for FakeTasks {
    fn register(&self, name: &str, xml: &str, _logon: &str, password: Option<&str>) -> Result<()> {
        if let Some(key) = self.fail.lock().unwrap().take() {
            return Err(CoreError::new(&key));
        }
        if let Some(f) = &*self.on_register.lock().unwrap() {
            f();
        }
        let kind = if password.is_some() { "password" } else { "interactive" };
        self.calls.lock().unwrap().push(format!("register {name} {kind}"));
        let exe = xml
            .split_once("<Command>")
            .and_then(|(_, r)| r.split_once("</Command>"))
            .map_or(String::new(), |(c, _)| c.replace("&amp;", "&"));
        self.tasks.lock().unwrap().insert(
            name.into(),
            TaskStatus {
                enabled: xml.contains("<Hidden>false</Hidden><Enabled>true</Enabled>"),
                exe,
                last_result: 0x41303,
            },
        );
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<()> {
        if let Some(f) = &*self.on_delete.lock().unwrap() {
            f();
        }
        self.calls.lock().unwrap().push(format!("delete {name}"));
        self.tasks.lock().unwrap().remove(name);
        Ok(())
    }
    fn status(&self, name: &str) -> Result<Option<TaskStatus>> {
        self.lookups.lock().unwrap().0 += 1;
        Ok(self.tasks.lock().unwrap().get(name).cloned())
    }
    fn statuses(&self, _paths: &AppPaths, _user: &str) -> Result<std::collections::BTreeMap<String, TaskStatus>> {
        self.lookups.lock().unwrap().1 += 1;
        Ok(self.tasks.lock().unwrap().clone())
    }
    fn list_own(&self, _paths: &AppPaths, _user: &str) -> Result<Vec<(String, u32)>> {
        Ok(self
            .tasks
            .lock()
            .unwrap()
            .keys()
            .map(|k| (k.clone(), 0))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::tests::{job_input, local, unlocked, Env};
    use crate::commands::{
        change_password_impl, delete_job_impl, get_state_impl, reset_vault_impl, save_job_impl,
        save_remote_impl, unlock_impl, RemoteInput,
    };
    use crate::state::lock;
    use syncject_core::model::{Mode, Schedule, ScheduleKind};
    use std::collections::BTreeMap;

    fn daily() -> Schedule {
        Schedule {
            enabled: true,
            kind: ScheduleKind::Daily,
            time: "09:30".into(),
            weekdays: vec![],
            every_minutes: 60,
            unattended: false,
            host: String::new(),
            host_label: String::new(),
        }
    }

    fn me() -> machinekey::Account {
        machinekey::account().unwrap()
    }

    fn save(e: &Env, id: Option<u32>, mode: Mode, sched: Option<Schedule>, pw: Option<&str>) -> syncject_core::error::Result<u32> {
        let mut input = job_input("Nacht", local("D:\\quelle"), mode);
        input.id = id;
        input.schedule = sched;
        input.windows_password = pw.map(str::to_string);
        save_job_impl(&e.s, input)
    }

    fn view(e: &Env, id: u32) -> crate::commands::JobView {
        get_state_impl(&e.s).unwrap().jobs.into_iter().find(|j| j.id == id).unwrap()
    }

    #[test]
    fn save_job_with_schedule_registers_task() {
        let e = unlocked();
        let id = save(&e, None, Mode::Copy, Some(daily()), None).unwrap();
        let name = task_name(&e.s.paths, &me().user, id);
        assert_eq!(e.tasks.calls(), vec![format!("register {name} interactive")]);
        let cfg = lock(&e.s.config).clone();
        let s = cfg.jobs[0].schedule.clone().unwrap();
        assert_eq!(s.host, me().id);
        assert_eq!(s.host_label, me().label);
        assert!(cfg.schedule.keys.contains_key(&me().id));
        assert!(machinekey::vault_for(&cfg).is_ok());
    }

    #[test]
    fn save_job_unchanged_schedule_does_not_reregister() {
        let e = unlocked();
        let id = save(&e, None, Mode::Copy, Some(daily()), None).unwrap();
        save(&e, Some(id), Mode::Copy, Some(daily()), None).unwrap();
        assert_eq!(e.tasks.calls().len(), 1);
        // fehlt die Aufgabe (von Hand geloescht), wird sie neu angelegt
        e.tasks.forget_all();
        save(&e, Some(id), Mode::Copy, Some(daily()), None).unwrap();
        assert_eq!(e.tasks.calls().len(), 2);
    }

    #[test]
    fn save_job_schedule_off_deletes_task() {
        let e = unlocked();
        let id = save(&e, None, Mode::Copy, Some(daily()), None).unwrap();
        save(&e, Some(id), Mode::Copy, None, None).unwrap();
        let name = task_name(&e.s.paths, &me().user, id);
        assert_eq!(e.tasks.calls().last().unwrap(), &format!("delete {name}"));
        assert!(lock(&e.s.config).jobs[0].schedule.is_none());
    }

    #[test]
    fn save_job_bad_schedule_rejected() {
        let e = unlocked();
        let mut s = daily();
        s.time = "25:00".into();
        assert_eq!(save(&e, None, Mode::Copy, Some(s), None).unwrap_err().key, "schedule.bad_time");
        assert!(lock(&e.s.config).jobs.is_empty());
    }

    #[test]
    fn save_job_unattended_needs_password() {
        let e = unlocked();
        let mut s = daily();
        s.unattended = true;
        let err = save(&e, None, Mode::Copy, Some(s.clone()), None).unwrap_err();
        assert_eq!(err.key, "schedule.password_needed");
        assert!(lock(&e.s.config).jobs.is_empty(), "nichts gespeichert");
        let id = save(&e, None, Mode::Copy, Some(s), Some("Win-Geheim-123")).unwrap();
        let name = task_name(&e.s.paths, &me().user, id);
        assert_eq!(e.tasks.calls(), vec![format!("register {name} password")]);
        let disk = std::fs::read_to_string(&e.s.paths.config).unwrap();
        assert!(!disk.contains("Win-Geheim-123"));
    }

    #[test]
    fn new_password_reregisters_unchanged_schedule() {
        let e = unlocked();
        let mut s = daily();
        s.unattended = true;
        let id = save(&e, None, Mode::Copy, Some(s.clone()), Some("alt")).unwrap();
        let name = task_name(&e.s.paths, &me().user, id);
        e.tasks.set_last_result(&name, 0x8007_052Eu32 as i32);
        assert_eq!(view(&e, id).schedule.unwrap().problem.as_deref(), Some("schedule.p.password"));
        // Zeitplan gleich, nur das neue Windows-Passwort: Aufgabe wird neu angemeldet
        save(&e, Some(id), Mode::Copy, Some(s.clone()), Some("neu")).unwrap();
        assert_eq!(e.tasks.calls().len(), 2);
        assert_eq!(view(&e, id).schedule.unwrap().problem, None);
        // ohne Passwort und unveraendert: nichts
        save(&e, Some(id), Mode::Copy, Some(s), None).unwrap();
        assert_eq!(e.tasks.calls().len(), 2);
    }

    #[test]
    fn job_input_debug_hides_windows_password() {
        let mut input = job_input("Nacht", local("D:\\quelle"), Mode::Copy);
        input.windows_password = Some("Win-Geheim-123".into());
        input.secret_flags.insert("cache-pass".into(), Some("Flag-Geheim".into()));
        let text = format!("{input:?}");
        assert!(!text.contains("Win-Geheim-123"), "{text}");
        assert!(!text.contains("Flag-Geheim"), "{text}");
        assert!(text.contains("Nacht"));
    }

    #[test]
    fn task_is_registered_outside_the_config_lock() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let e = unlocked();
        let state = e.s.clone();
        let free = std::sync::Arc::new(AtomicBool::new(false));
        let seen = free.clone();
        e.tasks.hook_register(move || seen.store(state.config.try_lock().is_ok(), Ordering::SeqCst));
        save(&e, None, Mode::Copy, Some(daily()), None).unwrap();
        assert!(free.load(Ordering::SeqCst), "config-Sperre war beim Anmelden gehalten");
    }

    #[test]
    fn delete_job_unregisters_after_save() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let e = unlocked();
        let id = save(&e, None, Mode::Copy, Some(daily()), None).unwrap();
        let paths = e.s.paths.clone();
        let gone = std::sync::Arc::new(AtomicBool::new(false));
        let seen = gone.clone();
        e.tasks.hook_delete(move || {
            let cfg = syncject_core::store::read_config(&paths.config).unwrap();
            seen.store(cfg.jobs.iter().all(|j| j.id != id), Ordering::SeqCst);
        });
        delete_job_impl(&e.s, id).unwrap();
        assert!(gone.load(Ordering::SeqCst), "Aufgabe abgemeldet, bevor der Job gespeichert weg war");
    }

    #[test]
    fn delete_job_refused_while_scheduled_run_holds_it() {
        let e = unlocked();
        let id = save(&e, None, Mode::Copy, Some(daily()), None).unwrap();
        let held = syncject_core::joblock::try_job(&e.s.paths, id).unwrap().unwrap();
        assert_eq!(delete_job_impl(&e.s, id).unwrap_err().key, "run.already_running");
        assert_eq!(lock(&e.s.config).jobs.len(), 1);
        drop(held);
    }

    #[test]
    fn register_failure_saves_nothing() {
        let e = unlocked();
        e.tasks.fail_next("schedule.bad_password");
        let mut s = daily();
        s.unattended = true;
        let err = save(&e, None, Mode::Copy, Some(s), Some("falsch")).unwrap_err();
        assert_eq!(err.key, "schedule.bad_password");
        assert!(lock(&e.s.config).jobs.is_empty());
    }

    #[test]
    fn save_job_oauth_schedule_rejected() {
        let e = unlocked();
        let rid = save_remote_impl(
            &e.s,
            RemoteInput {
                id: None,
                name: "Box".into(),
                backend: "box".into(),
                fields: BTreeMap::new(),
                secrets: BTreeMap::new(),
                host_key: None,
                token_ref: None,
                key_ref: None,
            },
        )
        .unwrap();
        let mut input = job_input("Nacht", local("D:\\quelle"), Mode::Copy);
        input.target.remote = Some(rid);
        input.schedule = Some(daily());
        assert_eq!(save_job_impl(&e.s, input).unwrap_err().key, "schedule.oauth");
        assert!(e.tasks.calls().is_empty());
    }

    #[test]
    fn save_job_keeps_foreign_schedule_unless_taken() {
        let e = unlocked();
        let id = save(&e, None, Mode::Copy, Some(daily()), None).unwrap();
        e.s.update(|cfg| {
            let s = cfg.jobs[0].schedule.as_mut().unwrap();
            s.host = "ANDERER\\S-1-5-21-9".into();
            s.host_label = "ANDERER\\kollege".into();
            Ok(())
        })
        .unwrap();
        let before = e.tasks.calls().len();
        // Formular schickt den fremden Zeitplan unveraendert oder gar keinen: bleibt fremd
        save(&e, Some(id), Mode::Copy, None, None).unwrap();
        let s = lock(&e.s.config).jobs[0].schedule.clone().unwrap();
        assert_eq!(s.host, "ANDERER\\S-1-5-21-9");
        assert_eq!(e.tasks.calls().len(), before);
        // hierher holen
        let mut input = job_input("Nacht", local("D:\\quelle"), Mode::Copy);
        input.id = Some(id);
        input.schedule = Some(daily());
        input.take_schedule = true;
        save_job_impl(&e.s, input).unwrap();
        assert_eq!(lock(&e.s.config).jobs[0].schedule.as_ref().unwrap().host, me().id);
        assert_eq!(e.tasks.calls().len(), before + 1);
    }

    #[test]
    fn delete_job_deletes_task() {
        let e = unlocked();
        let id = save(&e, None, Mode::Copy, Some(daily()), None).unwrap();
        delete_job_impl(&e.s, id).unwrap();
        let name = task_name(&e.s.paths, &me().user, id);
        assert_eq!(e.tasks.calls().last().unwrap(), &format!("delete {name}"));
    }

    #[test]
    fn change_password_reseals_key() {
        let e = unlocked();
        save(&e, None, Mode::Copy, Some(daily()), None).unwrap();
        change_password_impl(&e.s, "pw".into(), Some("neues-pw".into())).unwrap();
        let cfg = syncject_core::store::read_config(&e.s.paths.config).unwrap();
        assert!(machinekey::vault_for(&cfg).is_ok());
    }

    #[test]
    fn unlock_restores_missing_key() {
        let e = unlocked();
        save(&e, None, Mode::Copy, Some(daily()), None).unwrap();
        e.s.update(|cfg| {
            cfg.schedule.keys.clear();
            Ok(())
        })
        .unwrap();
        unlock_impl(&e.s, "pw".into()).unwrap();
        let cfg = syncject_core::store::read_config(&e.s.paths.config).unwrap();
        assert!(machinekey::vault_for(&cfg).is_ok());
    }

    #[test]
    fn reset_vault_deletes_own_tasks() {
        let e = unlocked();
        let id = save(&e, None, Mode::Copy, Some(daily()), None).unwrap();
        reset_vault_impl(&e.s).unwrap();
        let name = task_name(&e.s.paths, &me().user, id);
        assert_eq!(e.tasks.calls().last().unwrap(), &format!("delete {name}"));
    }

    #[test]
    fn job_view_shows_next_run_and_problems() {
        let e = unlocked();
        let id = save(&e, None, Mode::Copy, Some(daily()), None).unwrap();
        let v = view(&e, id).schedule.unwrap();
        assert!(v.here);
        assert!(v.next_run.is_some());
        assert_eq!(v.problem, None);
        // sync ohne Freigabe
        let sid = save(&e, None, Mode::Sync, Some(daily()), None).unwrap();
        assert_eq!(view(&e, sid).schedule.unwrap().problem.as_deref(), Some("schedule.p.approval"));
        // Aufgabe fehlt
        e.tasks.forget_all();
        assert_eq!(view(&e, id).schedule.unwrap().problem.as_deref(), Some("schedule.p.task_missing"));
        // anderer Rechner
        e.s.update(|cfg| {
            cfg.jobs[0].schedule.as_mut().unwrap().host = "ANDERER\\S-1".into();
            Ok(())
        })
        .unwrap();
        let v = view(&e, id).schedule.unwrap();
        assert!(!v.here);
        assert_eq!(v.next_run, None);
        assert_eq!(v.problem.as_deref(), Some("schedule.p.other_host"));
    }

    #[test]
    fn get_state_asks_task_scheduler_once() {
        let e = unlocked();
        for _ in 0..3 {
            save(&e, None, Mode::Copy, Some(daily()), None).unwrap();
        }
        e.tasks.reset_lookups();
        let jobs = get_state_impl(&e.s).unwrap().jobs;
        assert!(jobs.iter().all(|j| j.schedule.as_ref().unwrap().problem.is_none()));
        assert_eq!(e.tasks.lookups(), (0, 1), "(status, statuses)");
    }

    #[test]
    fn job_view_reports_password_problem() {
        let e = unlocked();
        let id = save(&e, None, Mode::Copy, Some(daily()), None).unwrap();
        e.tasks.set_last_result(&task_name(&e.s.paths, &me().user, id), 0x8007_052Eu32 as i32);
        assert_eq!(view(&e, id).schedule.unwrap().problem.as_deref(), Some("schedule.p.password"));
    }

    #[test]
    fn job_view_running_scheduled() {
        let e = unlocked();
        let id = save(&e, None, Mode::Copy, Some(daily()), None).unwrap();
        assert!(!view(&e, id).running_scheduled);
        assert_eq!(view(&e, id).running_log, None);
        let held = syncject_core::joblock::try_job(&e.s.paths, id).unwrap().unwrap();
        std::fs::write(e.s.paths.locks.join(format!("job-{id}.run")), r"logs\1\x.log").unwrap();
        let v = view(&e, id);
        assert!(v.running_scheduled);
        assert_eq!(v.running_log.as_deref(), Some(r"logs\1\x.log"));
        drop(held);
        // Sperre weg, Datei uebrig (Absturz): kein laufendes Log
        assert_eq!(view(&e, id).running_log, None);
    }
}
