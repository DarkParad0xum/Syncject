//! Zustand der App: Konfiguration, Tresor, Runner und Tokens, die noch versiegelt werden muessen.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use syncject_core::command::{base_env, RunPlan};
use syncject_core::error::{CoreError, Result};
use syncject_core::model::Config;
use syncject_core::paths::AppPaths;
use syncject_core::process;
use syncject_core::runner::{new_run_dir, recover_work, Runner};
use syncject_core::store::{self, Loaded};
use syncject_core::vault::Vault;

const OBSCURE_TIMEOUT: Duration = Duration::from_secs(20);

/// Lock-Reihenfolge: `recovered`, `boot`, `config`, `vault`, dann die Token-Listen.
pub struct AppState {
    pub paths: AppPaths,
    pub config: Mutex<Config>,
    pub vault: Mutex<Option<Vault>>,
    pub runner: Runner,
    /// Tokens, die ankamen, waehrend der Tresor gesperrt war oder das Speichern scheiterte.
    /// Nur im Speicher.
    pub pending_tokens: Mutex<Vec<(u32, String)>>,
    /// Tokens aus `authorize`, bis `save_remote` sie unter ihrer `tokenRef` versiegelt.
    pub draft_tokens: Mutex<HashMap<String, String>>,
    /// SSH-Keys aus `read_key_file`, bis `save_remote` sie unter ihrer `keyRef` als
    /// `key_pem` versiegelt. Der Inhalt geht nie an die Oberflaeche.
    pub draft_keys: Mutex<HashMap<String, String>>,
    /// Zuletzt gefundenes Update, bis "Installieren" es einsetzt.
    pub update_found: Mutex<Option<syncject_core::update::Found>>,
    /// Ergebnis des einmaligen Starts: `Some(pfad)`, wenn die Sicherung geladen wurde.
    boot: Mutex<Option<Result<Option<PathBuf>>>>,
    /// `recover_work` lief schon (einmal je Prozess, nach dem ersten Entsperren).
    recovered: Mutex<bool>,
    /// Explorer: Steuerdienst und laufende Uebertragungen.
    pub explorer: Mutex<crate::explorer_cmd::ExplorerState>,
    /// Windows-Aufgabenplanung (in Tests ersetzt).
    pub tasks: std::sync::Arc<dyn crate::schedule_cmd::TaskApi>,
}

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl AppState {
    pub fn new(paths: AppPaths) -> AppState {
        AppState {
            runner: Runner::new(paths.clone()),
            paths,
            config: Mutex::new(Config::default()),
            vault: Mutex::new(None),
            pending_tokens: Mutex::default(),
            draft_tokens: Mutex::default(),
            draft_keys: Mutex::default(),
            update_found: Mutex::new(None),
            boot: Mutex::new(None),
            recovered: Mutex::new(false),
            explorer: Mutex::default(),
            tasks: std::sync::Arc::new(crate::schedule_cmd::RealTasks),
        }
    }

    /// Einmal je Prozess: Ordner pruefen, Konfiguration laden. Spaetere Aufrufe liefern das
    /// gemerkte Ergebnis. `work\` bleibt hier unangetastet, siehe `recover_after_unlock`.
    pub fn boot(&self) -> Result<Option<PathBuf>> {
        let mut boot = lock(&self.boot);
        if let Some(done) = &*boot {
            return done.clone();
        }
        let result = self.load();
        *boot = Some(result.clone());
        result
    }

    fn load(&self) -> Result<Option<PathBuf>> {
        self.paths.ensure_writable()?;
        let (cfg, broken) = match store::load(&self.paths)? {
            Loaded::Fresh(c) | Loaded::Ok(c) => (c, None),
            Loaded::FromBackup { config, broken } => (config, Some(broken)),
        };
        *lock(&self.config) = cfg;
        Ok(broken)
    }

    /// Nach dem ersten erfolgreichen Entsperren (oder Anlegen) des Tresors: Tokens aus
    /// liegengebliebenen Lauf-Configs retten, versiegeln und speichern. Erst jetzt, weil
    /// `recover_work` `work\` leert: wer am Passwort-Dialog schliesst, verliert so nichts.
    /// Vorher kann kein Lauf starten, `work\` gehoert bis dahin niemandem. Nur einmal je
    /// Prozess, spaeter liegen dort Lauf-Ordner laufender Jobs.
    pub fn recover_after_unlock(&self) -> Result<()> {
        let mut recovered = lock(&self.recovered);
        if !*recovered {
            *recovered = true;
            lock(&self.pending_tokens).extend(recover_work(&self.paths));
        }
        // Sperre bis nach dem Speichern halten: ein paralleles Entsperren meldet erst
        // Erfolg, wenn die geretteten Tokens auf der Platte sind.
        let saved = self.flush_pending();
        drop(recovered);
        saved
    }

    /// Ist der Start gescheitert (Ordner schreibgeschuetzt, Konfiguration kaputt ohne
    /// Sicherung), wird nichts gespeichert: die kaputte Datei bleibt unangetastet.
    pub fn booted(&self) -> Result<()> {
        self.boot().map(|_| ())
    }

    /// Kopie des entsperrten Tresors, sonst `vault.locked`.
    pub fn vault(&self) -> Result<Vault> {
        lock(&self.vault)
            .clone()
            .ok_or_else(|| CoreError::new("vault.locked"))
    }

    /// Aendert eine Kopie der Konfiguration und uebernimmt sie nur, wenn das Speichern klappt.
    /// Die `config`-Sperre gilt waehrend `f`: wer darin `vault()` holt, siegelt mit dem
    /// Tresor, der zur gespeicherten Konfiguration passt.
    pub fn update<T>(&self, f: impl FnOnce(&mut Config) -> Result<T>) -> Result<T> {
        self.booted()?;
        let mut cfg = lock(&self.config);
        let mut next = cfg.clone();
        let out = f(&mut next)?;
        store::save(&self.paths, &next)?;
        *cfg = next;
        Ok(out)
    }

    /// Versiegelt ein von rclone erneuertes Token und speichert sofort. Gesperrt oder
    /// beim Speicherfehler bleibt es in `pending_tokens`.
    pub fn store_token(&self, remote_id: u32, token: String) {
        let saved = self.update(|cfg| {
            let vault = self.vault()?;
            seal_token(cfg, &vault, remote_id, &token);
            Ok(())
        });
        if saved.is_err() {
            lock(&self.pending_tokens).push((remote_id, token));
        }
    }

    /// Nach dem Entsperren: gemerkte Tokens versiegeln und speichern.
    pub fn flush_pending(&self) -> Result<()> {
        let tokens = std::mem::take(&mut *lock(&self.pending_tokens));
        if tokens.is_empty() {
            return Ok(());
        }
        let saved = self.update(|cfg| {
            let vault = self.vault()?;
            for (id, token) in &tokens {
                seal_token(cfg, &vault, *id, token);
            }
            Ok(())
        });
        if saved.is_err() {
            lock(&self.pending_tokens).extend(tokens);
        }
        saved
    }
}

/// Tokens fuer Remotes, die es nicht mehr gibt, fallen weg.
fn seal_token(cfg: &mut Config, vault: &Vault, remote_id: u32, token: &str) {
    if let Some(r) = cfg.remotes.iter_mut().find(|r| r.id == remote_id) {
        r.secrets.insert("token".into(), vault.seal(token));
    }
}

/// Loescht einen Lauf-Ordner, aber nur innerhalb von `work\`.
pub fn remove_run_dir(paths: &AppPaths, dir: &Path) {
    if dir.starts_with(&paths.work) && dir != paths.work {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// `rclone obscure -`: der Klartext geht nur ueber stdin, nie als Argument, mit der
/// minimalen Umgebung in einem eigenen Lauf-Ordner.
pub fn obscure(paths: &AppPaths, plain: &str) -> Result<String> {
    let run_dir = new_run_dir(paths);
    let plan = RunPlan {
        program: paths.rclone.clone(),
        args: vec!["obscure".into(), "-".into()],
        env: base_env(&run_dir),
        config_file: None,
        oauth_remotes: Vec::new(),
        display: "rclone obscure -".into(),
        run_dir: run_dir.clone(),
        icon_root: None,
    };
    let result = process::run_with_stdin(&plan, &format!("{plain}\n"), Some(OBSCURE_TIMEOUT));
    remove_run_dir(paths, &run_dir);
    let cap = result?;
    let out = cap.stdout.trim();
    if !cap.success || out.is_empty() {
        let detail = if cap.timed_out {
            "timeout".to_string()
        } else {
            cap.last_error_line()
        };
        return Err(CoreError::new("rclone.obscure_failed").arg("detail", detail));
    }
    Ok(out.to_string())
}
