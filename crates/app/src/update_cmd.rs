//! Update-Befehle: Einstellungen, Pruefen, Installieren, automatische Pruefung nach dem
//! Entsperren. Der Kern (`syncject_core::update`) holt und prueft, hier haengt es an Tresor,
//! Konfiguration und Fenster.

use std::path::Path;

use syncject_core::edition::{UPDATE_EDITABLE, UPDATE_TOKEN};
use syncject_core::error::{CoreError, Result};
use syncject_core::install::Kind;
use syncject_core::rclone_get;
use syncject_core::update::{self, Creds};
use serde::{Deserialize, Serialize};

use crate::state::{lock, AppState};

/// Eigene Version (gemeinsam fuer alle Crates aus dem Workspace).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Einstellungen fuer die Oberflaeche: ohne Passwort, nur ob eines gesetzt ist; `auto` ist der
/// wirksame Wert (Werkseinstellung je Installationsart aufgeloest).
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateView {
    pub auto: bool,
    pub days: u32,
    pub beta: bool,
    pub url: String,
    pub user: String,
    pub pass_set: bool,
    pub last: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub kind: Kind,
    pub settings: UpdateView,
}

/// `pass`: None unveraendert, Some("") loeschen, sonst neu versiegeln.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInput {
    pub auto: bool,
    pub days: u32,
    pub beta: bool,
    pub url: String,
    pub user: String,
    pub pass: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateFound {
    pub version: String,
    pub published: String,
    pub body: String,
}

pub fn update_info_impl(s: &AppState) -> Result<UpdateInfo> {
    s.vault()?;
    let u = lock(&s.config).update.clone();
    Ok(UpdateInfo {
        version: VERSION.to_string(),
        kind: s.paths.kind,
        settings: UpdateView {
            auto: update::auto_on(u.auto, s.paths.kind),
            days: u.days,
            beta: u.beta,
            url: u.url,
            user: u.user,
            pass_set: u.pass.is_some(),
            last: u.last,
        },
    })
}

pub fn save_update_settings_impl(s: &AppState, input: UpdateInput) -> Result<()> {
    let vault = s.vault()?;
    s.update(|cfg| {
        let u = &mut cfg.update;
        u.auto = Some(input.auto);
        u.days = input.days.clamp(1, 365);
        u.beta = input.beta;
        let url = input.url.trim();
        u.url = if url.is_empty() {
            update::DEFAULT_URL.to_string()
        } else {
            url.to_string()
        };
        u.user = input.user.trim().to_string();
        match input.pass.as_deref() {
            None => {}
            Some("") => u.pass = None,
            Some(p) => u.pass = Some(vault.seal(p)),
        }
        Ok(())
    })
}

/// Prueft gegen `public_hex` (in der App immer `update::PUBLIC_KEY_HEX`), merkt das Ergebnis
/// fuer "Installieren" und setzt `update.last`.
pub fn update_check_impl(s: &AppState, public_hex: &str) -> Result<Option<UpdateFound>> {
    let (url, creds, beta) = access(s)?;
    let found = update::check(&url, &creds, beta, VERSION, public_hex)?;
    let now = update::unix_now();
    s.update(|cfg| {
        cfg.update.last = now;
        Ok(())
    })?;
    let view = found.as_ref().map(|f| UpdateFound {
        version: f.manifest.version.clone(),
        published: f.release.published_at.clone(),
        body: f.release.body.clone(),
    });
    *lock(&s.update_found) = found;
    Ok(view)
}

/// Laeuft gerade rclone, hier oder als geplanter Lauf in einem anderen Prozess?
pub fn rclone_busy(s: &AppState) -> bool {
    !s.runner.running().is_empty()
        || syncject_core::joblock::any_held(&s.paths)
        || crate::explorer_cmd::transfers_running(s)
}

/// rclone neben die exe legen: vom Hersteller geladen oder aus einer eigenen Datei. Gibt die Version zurueck.
pub fn rclone_install_impl(s: &AppState, own: Option<&Path>, progress: &dyn Fn(u64, u64) -> bool) -> Result<String> {
    if rclone_busy(s) {
        return Err(CoreError::new("rclone.busy"));
    }
    // Der Steuerdienst haelt rclone.exe offen, er startet beim naechsten Zugriff neu
    crate::explorer_cmd::shutdown(s);
    match own {
        Some(file) => rclone_get::adopt(file, &s.paths.rclone),
        None => rclone_get::fetch(&s.paths.rclone, progress),
    }
}

/// Setzt das zuletzt gefundene Update ein. Gesperrt, solange ein Lauf aktiv ist.
pub fn update_install_impl(s: &AppState) -> Result<()> {
    if s.paths.kind == Kind::SystemMsi {
        return Err(CoreError::new("update.managed"));
    }
    let found = lock(&s.update_found)
        .clone()
        .ok_or_else(|| CoreError::new("update.nothing_found"))?;
    if rclone_busy(s) {
        return Err(CoreError::new("update.busy"));
    }
    // Der Steuerdienst haelt rclone.exe offen: vor dem Tausch beenden.
    crate::explorer_cmd::shutdown_for_update(s);
    let (_, creds, _) = access(s)?;
    update::install(&found, &creds, s.paths.kind, &s.paths.program)
}

/// Zugang fuer Gitea: eigene Angaben aus Einstellungen und Tresor, sonst der eingebaute
/// Lese-Token. Zum Testen gehen SYNCJECT_UPDATE_URL und SYNCJECT_UPDATE_TOKEN vor.
fn access(s: &AppState) -> Result<(String, Creds, bool)> {
    let vault = s.vault()?;
    let u = lock(&s.config).update.clone();
    let pass = match &u.pass {
        Some(sealed) => vault.open(sealed)?,
        None => String::new(),
    };
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
    let own = if UPDATE_EDITABLE || cfg!(test) { u.url } else { update::DEFAULT_URL.into() };
    let url = env("SYNCJECT_UPDATE_URL").unwrap_or(own);
    let token = update::token_for(&url, env("SYNCJECT_UPDATE_TOKEN"), UPDATE_TOKEN);
    let own = if UPDATE_EDITABLE { Creds { user: u.user, pass } } else { Creds::default() };
    Ok((url, update::with_builtin(own, token.as_deref()), u.beta))
}

/// Automatische Pruefung nach dem Entsperren, wenn faellig. Laeuft im Hintergrund; ein Fund
/// geht an `found`, Fehler bleiben still (der Dialog zeigt beim naechsten Pruefen den Grund).
pub fn auto_check(s: std::sync::Arc<AppState>, found: impl Fn(UpdateFound) + Send + 'static) {
    let u = lock(&s.config).update.clone();
    let on = update::auto_on(u.auto, s.paths.kind);
    if !update::auto_due(on, u.days, u.last, update::unix_now()) {
        return;
    }
    std::thread::spawn(move || {
        if let Ok(Some(f)) = update_check_impl(&s, update::PUBLIC_KEY_HEX) {
            found(f);
        }
    });
}

/// Neue Instanz starten, die auf die Sperre der alten wartet (SYNCJECT_RESTART).
pub fn spawn_restarted(program: &Path) -> Result<()> {
    std::process::Command::new(program.join(update::EXE))
        .env("SYNCJECT_RESTART", "1")
        .spawn()
        .map(|_| ())
        .map_err(|e| CoreError::new("update.restart_failed").arg("detail", e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{setup_vault_impl, startup_impl};
    use syncject_core::command::RunPlan;
    use syncject_core::model::UpdateSettings;
    use syncject_core::paths::AppPaths;
    use syncject_core::runner::new_run_dir;
    use syncject_core::testutil::{fake_rclone, fake_release_version, test_dir, update_zip};
    use std::sync::Arc;

    struct Env {
        _dir: tempfile::TempDir,
        s: Arc<AppState>,
    }

    fn unlocked() -> Env {
        let dir = test_dir();
        let s = Arc::new(AppState::new(AppPaths::at(dir.path())));
        startup_impl(&s).unwrap();
        setup_vault_impl(&s, "pw-12345678".into()).unwrap();
        Env { _dir: dir, s }
    }

    fn input(url: &str, pass: Option<&str>) -> UpdateInput {
        UpdateInput {
            auto: true,
            days: 7,
            beta: false,
            url: url.into(),
            user: String::new(),
            pass: pass.map(str::to_string),
        }
    }

    #[test]
    fn update_info_never_contains_password() {
        let e = unlocked();
        save_update_settings_impl(&e.s, input(update::DEFAULT_URL, Some("geheim-token"))).unwrap();
        let info = update_info_impl(&e.s).unwrap();
        assert!(info.settings.pass_set);
        assert_eq!(info.version, VERSION);
        assert_eq!(info.kind, Kind::Portable);
        assert!(info.settings.auto);
        let json = serde_json::to_string(&info).unwrap();
        assert!(!json.contains("geheim-token"));
        let file = std::fs::read_to_string(&e.s.paths.config).unwrap();
        assert!(!file.contains("geheim-token"));
    }

    #[test]
    fn save_settings_none_keeps_some_empty_deletes_password() {
        let e = unlocked();
        save_update_settings_impl(&e.s, input(update::DEFAULT_URL, Some("abc"))).unwrap();
        save_update_settings_impl(&e.s, input(update::DEFAULT_URL, None)).unwrap();
        assert!(lock(&e.s.config).update.pass.is_some());
        save_update_settings_impl(&e.s, input(update::DEFAULT_URL, Some(""))).unwrap();
        assert!(lock(&e.s.config).update.pass.is_none());
    }

    #[test]
    fn settings_need_unlocked_vault() {
        let dir = test_dir();
        let s = AppState::new(AppPaths::at(dir.path()));
        startup_impl(&s).unwrap();
        assert_eq!(update_info_impl(&s).unwrap_err().key, "vault.locked");
    }

    #[test]
    fn check_sets_last_and_returns_found() {
        let e = unlocked();
        let (url, public) = fake_release_version(update_zip(), None, "99.0.0");
        save_update_settings_impl(&e.s, input(&url, None)).unwrap();
        let before = lock(&e.s.config).update.last;
        let found = update_check_impl(&e.s, &public).unwrap().unwrap();
        assert_eq!(found.version, "99.0.0");
        assert_eq!(found.body, "Neu");
        assert!(lock(&e.s.config).update.last > before);
        assert!(lock(&e.s.update_found).is_some());
    }

    #[test]
    fn check_uses_own_token() {
        let e = unlocked();
        let (url, public) = fake_release_version(update_zip(), Some("token mein".into()), "99.0.0");
        save_update_settings_impl(&e.s, input(&url, None)).unwrap();
        let denied = if UPDATE_EDITABLE { "update.denied" } else { "update.server" };
        assert_eq!(update_check_impl(&e.s, &public).unwrap_err().key, denied);
        if !UPDATE_EDITABLE {
            return;
        }
        save_update_settings_impl(&e.s, input(&url, Some("mein"))).unwrap();
        assert!(update_check_impl(&e.s, &public).unwrap().is_some());
    }

    #[test]
    fn install_without_check_or_while_running_is_refused() {
        let e = unlocked();
        assert_eq!(
            update_install_impl(&e.s).unwrap_err().key,
            "update.nothing_found"
        );
        let (url, public) = fake_release_version(update_zip(), None, "99.0.0");
        save_update_settings_impl(&e.s, input(&url, None)).unwrap();
        update_check_impl(&e.s, &public).unwrap().unwrap();
        // ein echter Lauf mit dem Fake-rclone, der sich Zeit laesst
        let script = e.s.paths.root.join("langsam.json");
        let lines: Vec<String> = (0..50)
            .map(|i| format!("{{\"level\":\"info\",\"msg\":\"{i}\"}}"))
            .collect();
        std::fs::write(
            &script,
            serde_json::json!({"stderr_lines": lines, "delay_ms": 100}).to_string(),
        )
        .unwrap();
        let plan = RunPlan {
            program: fake_rclone(),
            args: vec!["sync".into(), "a".into(), "b".into()],
            env: vec![("FAKE_RCLONE_SCRIPT".into(), script.display().to_string())],
            config_file: None,
            oauth_remotes: vec![],
            display: String::new(),
            run_dir: new_run_dir(&e.s.paths),
            icon_root: None,
        };
        let run =
            e.s.runner
                .start(
                    7,
                    true,
                    "fp".into(),
                    plan,
                    Arc::new(|_| {}),
                    Arc::new(|_, _| {}),
                )
                .unwrap();
        assert_eq!(update_install_impl(&e.s).unwrap_err().key, "update.busy");
        e.s.runner.cancel(&run);
    }

    #[test]
    fn install_blocked_while_scheduled_run_holds_job_lock() {
        let e = unlocked();
        let (url, public) = fake_release_version(update_zip(), None, "99.0.0");
        save_update_settings_impl(&e.s, input(&url, None)).unwrap();
        update_check_impl(&e.s, &public).unwrap().unwrap();
        let held = syncject_core::joblock::try_job(&e.s.paths, 4).unwrap().unwrap();
        assert_eq!(update_install_impl(&e.s).unwrap_err().key, "update.busy");
        drop(held);
    }

    #[test]
    fn days_and_url_are_kept_sane() {
        let e = unlocked();
        let mut i = input("  ", None);
        i.days = 0;
        save_update_settings_impl(&e.s, i).unwrap();
        let u: UpdateSettings = lock(&e.s.config).update.clone();
        assert_eq!(u.days, 1);
        assert_eq!(u.url, update::DEFAULT_URL);
    }
}
