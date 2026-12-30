//! Explorer in der App: der Steuerdienst (lazy, Neustart bei geaenderten Remotes, Ende nach
//! Leerlauf), die Befehle fuer beide Spalten und die laufenden Uebertragungen.

use std::path::Path;
use std::time::{Duration, Instant};

use serde::Serialize;

use syncject_core::error::{CoreError, Result};
use syncject_core::explorer::{self, Entry, Mode, Progress, Side, Transfer};
use syncject_core::meta;
use syncject_core::model::Remote;
use syncject_core::rc::Rc;
use syncject_core::rcd::{self, Service};

use crate::state::{lock, obscure, AppState};

/// Nach so langer Zeit ohne Explorer-Aufruf und ohne Uebertragung endet der Dienst.
pub const IDLE: Duration = Duration::from_secs(15 * 60);

/// Was eine Uebertragung tut, fuer die Anzeige.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferInfo {
    /// copy, move, upload, download
    pub kind: String,
    pub count: usize,
    pub first: String,
    /// Zielordner, wie die Seite ihn zeigt
    pub to_remote: Option<u32>,
    pub to_path: String,
}

#[derive(Debug, Clone)]
pub struct Running {
    pub transfer: Transfer,
    pub info: TransferInfo,
    /// letzter bekannter Stand; `done` heisst fertig (auch abgebrochen oder mit Fehlern)
    pub last: Progress,
    /// Abfragefehler in Folge; erst nach `MAX_POLL_FAILURES` gilt der Auftrag als verloren
    pub failures: u32,
}

/// So viele Abfragefehler in Folge (je 500 ms) heissen: der Dienst ist weg.
pub const MAX_POLL_FAILURES: u32 = 20;

#[derive(Default)]
pub struct ExplorerState {
    pub service: Option<Service>,
    pub transfers: Vec<Running>,
    pub last_use: Option<Instant>,
    /// Ein Update wird installiert: kein neuer Dienst (er hielte rclone.exe offen).
    pub updating: bool,
}

/// Ergebnis einer Abfrage auf einen Auftrag anwenden. Ein einzelner Fehler laesst ihn laufen.
pub fn apply_poll(r: &mut Running, result: Result<(Transfer, Progress)>) {
    match result {
        Ok((t, p)) => {
            r.transfer = t;
            r.last = p;
            r.failures = 0;
        }
        Err(e) => {
            r.failures += 1;
            if r.failures >= MAX_POLL_FAILURES {
                r.last.done = true;
                r.last.errors = vec![e.key];
            }
        }
    }
}

/// Kennt der laufende Dienst dieses Remote nicht oder in einem anderen Stand?
pub fn stale_remote(service_keys: &std::collections::BTreeMap<u32, String>, id: u32, current: &str) -> bool {
    service_keys.get(&id).map(String::as_str) != Some(current)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SideView {
    pub remote: Option<u32>,
    /// leer fuer "Dieser PC"
    pub name: String,
    /// Warum das Remote im Explorer nicht geht (i18n-Schluessel), sonst `None`
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListView {
    pub entries: Vec<Entry>,
    /// nur fuer "Dieser PC" ohne Pfad: die Laufwerke
    pub drives: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferView {
    pub id: String,
    #[serde(flatten)]
    pub info: TransferInfo,
    pub done: bool,
    pub bytes: i64,
    pub total_bytes: i64,
    pub speed: f64,
    pub errors: Vec<String>,
}

/// Neu starten, wenn sich die Remotes geaendert haben, aber nie mitten in einer Uebertragung.
pub fn needs_restart(running_key: &str, wanted_key: &str, transferring: bool) -> bool {
    running_key != wanted_key && !transferring
}

fn usable_remotes(s: &AppState) -> Result<Vec<Remote>> {
    let backends = meta::backends(&s.paths)?;
    let cfg = lock(&s.config).clone();
    Ok(cfg
        .remotes
        .into_iter()
        .filter(|r| rcd::usable(r, &backends))
        .collect())
}

pub fn transfers_running(s: &AppState) -> bool {
    lock(&s.explorer).transfers.iter().any(|t| !t.last.done)
}

/// Zugang zum Dienst fuer die Seiten `sides`; startet ihn bei Bedarf oder neu, wenn sich
/// Remotes geaendert haben. Laeuft gerade eine Uebertragung, bleibt der alte Dienst; braucht
/// der Aufruf ein Remote, das er nicht (so) kennt: `explorer.restart_pending`.
/// Der Start (bis 10 s) laeuft ohne die Sperre des Explorer-Zustands: Schliessen und Abfragen
/// warten nicht darauf. Das `Rc` ist eine Kopie.
fn rc_sides(s: &AppState, sides: &[Option<u32>]) -> Result<Rc> {
    let vault = s.vault()?;
    let remotes = usable_remotes(s)?;
    let refs: Vec<&Remote> = remotes.iter().collect();
    let key = rcd::remotes_key(&refs);
    let old = {
        let mut st = lock(&s.explorer);
        if st.updating {
            return Err(CoreError::new("explorer.updating"));
        }
        st.last_use = Some(Instant::now());
        let transferring = st.transfers.iter().any(|t| !t.last.done);
        if let Some(svc) = st.service.as_ref() {
            if !needs_restart(svc.remotes_key(), &key, transferring) {
                if svc.remotes_key() != key {
                    for id in sides.iter().flatten() {
                        let current = remotes.iter().find(|r| r.id == *id).map(rcd::remote_key).unwrap_or_default();
                        if stale_remote(svc.remote_keys(), *id, &current) {
                            return Err(CoreError::new("explorer.restart_pending"));
                        }
                    }
                }
                return Ok(svc.rc().clone());
            }
        }
        st.service.take()
    };
    drop(old);
    let backends = meta::backends(&s.paths)?;
    let ob = |plain: &str| obscure(&s.paths, plain);
    let fresh = Service::start(&s.paths, &refs, &backends, &vault, &ob)?;
    let mut st = lock(&s.explorer);
    if st.updating {
        return Err(CoreError::new("explorer.updating"));
    }
    // Hat ein anderer Aufruf inzwischen gestartet, gilt dessen Dienst; unserer endet.
    if let Some(svc) = st.service.as_ref() {
        return Ok(svc.rc().clone());
    }
    let rc = fresh.rc().clone();
    st.service = Some(fresh);
    Ok(rc)
}

/// Zugang zum Dienst fuer eine erlaubte Seite.
pub(crate) fn rc_for(s: &AppState, remote: Option<u32>) -> Result<Rc> {
    check_side(s, remote)?;
    rc_sides(s, &[remote])
}

fn side(remote: Option<u32>) -> Side {
    Side { remote }
}

/// Gibt es das Remote (noch) und ist es im Explorer erlaubt?
fn check_side(s: &AppState, remote: Option<u32>) -> Result<()> {
    let Some(id) = remote else {
        return Ok(());
    };
    if usable_remotes(s)?.iter().any(|r| r.id == id) {
        Ok(())
    } else {
        Err(CoreError::new("explorer.remote_unusable").arg("remote", id))
    }
}

pub fn explorer_sides_impl(s: &AppState) -> Result<Vec<SideView>> {
    s.vault()?;
    let backends = meta::backends(&s.paths)?;
    let cfg = lock(&s.config).clone();
    let mut out = vec![SideView {
        remote: None,
        name: String::new(),
        reason: None,
    }];
    // Alle Remotes, gesperrte mit Grund: sonst sucht man ein fehlendes vergeblich.
    out.extend(cfg.remotes.into_iter().map(|r| {
        let oauth = backends.iter().any(|b| b.name == r.backend && b.oauth);
        let reason = if rcd::usable(&r, &backends) {
            None
        } else if oauth {
            Some("explorer.side_oauth".to_string())
        } else if r.backend == "sftp" && r.host_key.is_none() {
            Some("explorer.side_no_host_key".to_string())
        } else {
            Some("explorer.side_unknown_backend".to_string())
        };
        SideView {
            remote: Some(r.id),
            name: r.name,
            reason,
        }
    }));
    Ok(out)
}

pub fn explorer_list_impl(s: &AppState, remote: Option<u32>, path: String) -> Result<ListView> {
    s.vault()?;
    if remote.is_none() && path.is_empty() {
        return Ok(ListView {
            entries: Vec::new(),
            drives: Some(explorer::drives()),
        });
    }
    let rc = rc_for(s, remote)?;
    let mut entries = explorer::list(&rc, &side(remote), &path)?;
    if remote.is_none() {
        explorer::mark_system(Path::new(&path), &mut entries);
    }
    Ok(ListView { entries, drives: None })
}

pub fn explorer_mkdir_impl(s: &AppState, remote: Option<u32>, path: String, name: String) -> Result<()> {
    s.vault()?;
    explorer::check_name(&name)?;
    let rc = rc_for(s, remote)?;
    if explorer::stat(&rc, &side(remote), &path, &name)?.is_some() {
        return Err(CoreError::new("explorer.name_taken").arg("name", &name));
    }
    explorer::mkdir(&rc, &side(remote), &path, &name)
}

pub fn explorer_delete_impl(s: &AppState, remote: Option<u32>, path: String, items: Vec<(String, bool)>) -> Result<()> {
    s.vault()?;
    if items.is_empty() {
        return Err(CoreError::new("explorer.nothing_selected"));
    }
    let rc = rc_for(s, remote)?;
    explorer::delete(&rc, &side(remote), &path, &items)
}

pub fn explorer_rename_impl(
    s: &AppState,
    remote: Option<u32>,
    path: String,
    old: String,
    is_dir: bool,
    new: String,
) -> Result<()> {
    s.vault()?;
    explorer::check_name(&new)?;
    let rc = rc_for(s, remote)?;
    // Nur Gross/klein geaendert: stat faende auf Windows-Laufwerken die Datei selbst. Dann zaehlt,
    // ob es genau diesen Namen als eigenen Eintrag gibt (Remotes mit Gross/klein-Unterschied).
    let taken = if new.to_lowercase() == old.to_lowercase() {
        explorer::list(&rc, &side(remote), &path)?.iter().any(|e| e.name == new)
    } else {
        explorer::stat(&rc, &side(remote), &path, &new)?.is_some()
    };
    if taken {
        return Err(CoreError::new("explorer.name_taken").arg("name", &new));
    }
    explorer::rename(&rc, &side(remote), &path, &old, is_dir, &new)
}

fn start(s: &AppState, from: (Option<u32>, &str), to: (Option<u32>, &str), items: Vec<(String, bool)>, mv: bool, only_new: bool, kind: &str) -> Result<String> {
    let (fs, ts) = (side(from.0), side(to.0));
    explorer::check_transfer((&fs, from.1), (&ts, to.1), &items)?;
    check_side(s, from.0)?;
    check_side(s, to.0)?;
    let rc = rc_sides(s, &[from.0, to.0])?;
    let mode = if only_new { Mode::OnlyNew } else { Mode::Overwrite };
    let transfer = explorer::start_transfer(&rc, (&fs, from.1), (&ts, to.1), &items, mv, mode)?;
    let id = transfer.id.clone();
    lock(&s.explorer).transfers.push(Running {
        transfer,
        info: TransferInfo {
            kind: kind.to_string(),
            count: items.len(),
            first: items.first().map(|(n, _)| n.clone()).unwrap_or_default(),
            to_remote: to.0,
            to_path: to.1.to_string(),
        },
        last: Progress::default(),
        failures: 0,
    });
    Ok(id)
}

#[allow(clippy::too_many_arguments)]
pub fn explorer_transfer_impl(
    s: &AppState,
    from_remote: Option<u32>,
    from_path: String,
    to_remote: Option<u32>,
    to_path: String,
    items: Vec<(String, bool)>,
    mv: bool,
    only_new: bool,
) -> Result<String> {
    s.vault()?;
    let kind = if mv { "move" } else { "copy" };
    start(s, (from_remote, &from_path), (to_remote, &to_path), items, mv, only_new, kind)
}

/// Dateien und Ordner aus dem Windows-Explorer hochladen. Je Quellordner ein Auftrag.
pub fn explorer_upload_impl(
    s: &AppState,
    local_paths: Vec<String>,
    to_remote: Option<u32>,
    to_path: String,
    only_new: bool,
) -> Result<Vec<String>> {
    s.vault()?;
    let mut by_dir: Vec<(String, Vec<(String, bool)>)> = Vec::new();
    for p in &local_paths {
        let path = Path::new(p);
        let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
            continue;
        };
        let dir = dir.display().to_string();
        let item = (name.to_string_lossy().into_owned(), path.is_dir());
        match by_dir.iter_mut().find(|(d, _)| *d == dir) {
            Some((_, v)) => v.push(item),
            None => by_dir.push((dir, vec![item])),
        }
    }
    by_dir
        .into_iter()
        .map(|(dir, items)| start(s, (None, &dir), (to_remote, &to_path), items, false, only_new, "upload"))
        .collect()
}

pub fn explorer_download_impl(
    s: &AppState,
    remote: Option<u32>,
    path: String,
    items: Vec<(String, bool)>,
    local_dir: String,
    only_new: bool,
) -> Result<String> {
    s.vault()?;
    start(s, (remote, &path), (None, &local_dir), items, false, only_new, "download")
}

/// Alle Uebertragungen mit aktuellem Stand. Fertige bleiben, bis `explorer_dismiss` sie entfernt.
pub fn explorer_transfers_impl(s: &AppState) -> Result<Vec<TransferView>> {
    s.vault()?;
    let open: Vec<Transfer> = lock(&s.explorer)
        .transfers
        .iter()
        .filter(|t| !t.last.done)
        .map(|t| t.transfer.clone())
        .collect();
    if !open.is_empty() {
        let rc = lock(&s.explorer).service.as_ref().map(|svc| svc.rc().clone());
        for mut t in open {
            let id = t.id.clone();
            let result = match &rc {
                Some(rc) => explorer::progress(rc, &mut t).map(|p| (t, p)),
                // Dienst weg: die Auftraege sind mit ihm geendet.
                None => Err(CoreError::new("explorer.rc_down")),
            };
            let mut st = lock(&s.explorer);
            if let Some(r) = st.transfers.iter_mut().find(|r| r.transfer.id == id) {
                if rc.is_none() {
                    r.failures = MAX_POLL_FAILURES;
                }
                apply_poll(r, result);
            }
        }
    }
    lock(&s.explorer).last_use = Some(Instant::now());
    Ok(lock(&s.explorer)
        .transfers
        .iter()
        .map(|r| TransferView {
            id: r.transfer.id.clone(),
            info: r.info.clone(),
            done: r.last.done,
            bytes: r.last.bytes,
            total_bytes: r.last.total_bytes,
            speed: r.last.speed,
            errors: r.last.errors.clone(),
        })
        .collect())
}

pub fn explorer_cancel_impl(s: &AppState, id: String) -> Result<()> {
    s.vault()?;
    let st = lock(&s.explorer);
    if let (Some(svc), Some(r)) = (st.service.as_ref(), st.transfers.iter().find(|r| r.transfer.id == id)) {
        let rc = svc.rc().clone();
        let t = r.transfer.clone();
        drop(st);
        explorer::cancel(&rc, &t)?;
    }
    Ok(())
}

pub fn explorer_dismiss_impl(s: &AppState, id: String) -> Result<()> {
    lock(&s.explorer).transfers.retain(|r| r.transfer.id != id || !r.last.done);
    Ok(())
}

/// Muss die App vor dem Schliessen nachfragen? Laufende Jobs, laufende Uebertragungen oder
/// geaenderte, nicht hochgeladene Kopien.
pub fn close_needs_prompt(s: &AppState) -> bool {
    !s.runner.running().is_empty()
        || transfers_running(s)
        || !crate::explorer_open::edited(&s.paths).is_empty()
}

/// Beim Schliessen und vor einem Update: Uebertragungen abbrechen, Dienst beenden. Die
/// rc-Aufrufe laufen ohne die Sperre des Explorer-Zustands.
pub fn shutdown(s: &AppState) {
    let (svc, transfers) = {
        let mut st = lock(&s.explorer);
        (st.service.take(), std::mem::take(&mut st.transfers))
    };
    if let Some(svc) = svc.as_ref() {
        for r in transfers.iter().filter(|r| !r.last.done) {
            let _ = explorer::cancel(svc.rc(), &r.transfer);
        }
    }
    drop(svc);
}

/// Vor dem Installieren eines Updates: beenden und keinen neuen Dienst mehr starten.
pub fn shutdown_for_update(s: &AppState) {
    lock(&s.explorer).updating = true;
    shutdown(s);
}

/// Leerlauf: ohne Aufruf seit `IDLE` und ohne laufende Uebertragung endet der Dienst.
pub fn idle_check(s: &AppState) {
    let svc = {
        let mut st = lock(&s.explorer);
        let idle = st.last_use.is_none_or(|t| t.elapsed() >= IDLE);
        let busy = st.transfers.iter().any(|t| !t.last.done);
        if st.service.is_some() && idle && !busy {
            st.service.take()
        } else {
            None
        }
    };
    drop(svc);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::tests::{remote_input, unlocked};
    use crate::commands::save_remote_impl;
    use crate::state::lock;
    use syncject_core::explorer::Progress;

    #[test]
    fn sides_exclude_oauth_and_sftp_without_key() {
        let e = unlocked();
        save_remote_impl(&e.s, remote_input("NAS", "smb", &[("host", "nas")], &[])).unwrap();
        save_remote_impl(&e.s, remote_input("Box", "box", &[], &[])).unwrap();
        // SFTP ohne Host-Key: Formular ohne Host-Key-Pruefung direkt in die Konfiguration
        e.s.update(|cfg| {
            let id = cfg.next_id();
            cfg.remotes.push(syncject_core::model::Remote {
                id,
                name: "VM ohne Key".into(),
                backend: "sftp".into(),
                fields: Default::default(),
                secrets: Default::default(),
                host_key: None,
            });
            Ok(())
        })
        .unwrap();
        let sides = explorer_sides_impl(&e.s).unwrap();
        let names: Vec<&str> = sides.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["", "NAS", "Box", "VM ohne Key"], "Dieser PC zuerst, dann alle Remotes");
        assert_eq!(sides[0].remote, None);
        let reason = |n: &str| sides.iter().find(|s| s.name == n).unwrap().reason.clone();
        assert_eq!(reason("NAS"), None);
        assert_eq!(reason("Box").as_deref(), Some("explorer.side_oauth"));
        assert_eq!(reason("VM ohne Key").as_deref(), Some("explorer.side_no_host_key"));
        // gesperrte Seiten bleiben fuer Befehle gesperrt
        let id = sides.iter().find(|s| s.name == "VM ohne Key").unwrap().remote;
        assert_eq!(explorer_list_impl(&e.s, id, "/".into()).unwrap_err().key, "explorer.remote_unusable");
    }

    #[test]
    fn list_local_root_returns_drives_without_service() {
        let e = unlocked();
        let v = explorer_list_impl(&e.s, None, String::new()).unwrap();
        assert!(v.entries.is_empty());
        assert!(!v.drives.unwrap().is_empty());
        assert!(lock(&e.s.explorer).service.is_none(), "kein rclone fuer die Laufwerksliste");
    }

    #[test]
    fn transfer_rejected_into_itself_without_service() {
        let e = unlocked();
        let err = explorer_transfer_impl(
            &e.s,
            None,
            r"D:\a".into(),
            None,
            r"D:\a\x\y".into(),
            vec![("x".into(), true)],
            false,
            false,
        )
        .unwrap_err();
        assert_eq!(err.key, "explorer.into_itself");
        assert!(lock(&e.s.explorer).service.is_none());
    }

    #[test]
    fn restart_only_when_key_changed_and_idle() {
        assert!(!needs_restart("a", "a", false));
        assert!(needs_restart("a", "b", false));
        assert!(!needs_restart("a", "b", true), "laufende Uebertragung nicht abschiessen");
    }

    #[test]
    fn locked_vault_refuses() {
        let e = crate::commands::tests::env();
        crate::commands::startup_impl(&e.s).unwrap();
        assert_eq!(explorer_sides_impl(&e.s).unwrap_err().key, "vault.locked");
    }

    #[test]
    fn running_transfer_makes_update_busy_and_close_counts_it() {
        let e = unlocked();
        lock(&e.s.explorer).transfers.push(Running {
            transfer: syncject_core::explorer::Transfer { id: "g1".into(), jobs: vec![], finished: vec![], errors: vec![] },
            info: TransferInfo::default(),
            last: Progress::default(),
            failures: 0,
        });
        assert!(transfers_running(&e.s));
        lock(&e.s.explorer).transfers[0].last.done = true;
        assert!(!transfers_running(&e.s));
    }

    #[test]
    fn close_prompts_for_transfers_and_edited_copies() {
        let e = unlocked();
        assert!(!close_needs_prompt(&e.s));
        lock(&e.s.explorer).transfers.push(Running {
            transfer: syncject_core::explorer::Transfer { id: "g1".into(), jobs: vec![], finished: vec![], errors: vec![] },
            info: TransferInfo::default(),
            last: Progress::default(),
            failures: 0,
        });
        assert!(close_needs_prompt(&e.s));
        lock(&e.s.explorer).transfers.clear();
        // geaenderte Kopie
        let dir = e.s.paths.local.join("explorer").join("11112222");
        std::fs::create_dir_all(&dir).unwrap();
        let local = dir.join("a.txt");
        std::fs::write(&local, "x").unwrap();
        let o = crate::explorer_open::Opened {
            id: "11112222".into(),
            remote: None,
            path: r"D:\a".into(),
            name: "a.txt".into(),
            local: local.display().to_string(),
            remote_size: 1,
            remote_mod: String::new(),
            local_mod_at_sync: 1,
            notified_mod: 0,
            watching: true,
        };
        crate::explorer_open::save(&e.s.paths, &[o]).unwrap();
        assert!(close_needs_prompt(&e.s));
    }

    fn running() -> Running {
        Running {
            transfer: syncject_core::explorer::Transfer { id: "g1".into(), jobs: vec![1], finished: vec![], errors: vec![] },
            info: TransferInfo::default(),
            last: Progress::default(),
            failures: 0,
        }
    }

    #[test]
    fn transient_poll_error_keeps_transfer_running() {
        let mut r = running();
        let err = || Err(syncject_core::error::CoreError::new("explorer.rc_down"));
        apply_poll(&mut r, err());
        assert!(!r.last.done, "ein Aussetzer ist kein Ende");
        for _ in 1..MAX_POLL_FAILURES {
            apply_poll(&mut r, err());
        }
        assert!(r.last.done, "Dienst dauerhaft weg");
        assert_eq!(r.last.errors, vec!["explorer.rc_down".to_string()]);
        let mut r = running();
        apply_poll(&mut r, err());
        let mut t = r.transfer.clone();
        t.finished.push(1);
        apply_poll(&mut r, Ok((t, Progress { done: true, ..Progress::default() })));
        assert!(r.last.done);
        assert_eq!(r.failures, 0);
        assert_eq!(r.transfer.finished, vec![1]);
    }

    #[test]
    fn updating_blocks_the_service() {
        let e = unlocked();
        lock(&e.s.explorer).updating = true;
        let err = explorer_list_impl(&e.s, None, r"C:\".into()).unwrap_err();
        assert_eq!(err.key, "explorer.updating");
        assert!(lock(&e.s.explorer).service.is_none());
    }

    #[test]
    fn stale_remote_detected_per_remote() {
        let mut keys = std::collections::BTreeMap::new();
        keys.insert(3u32, "k3".to_string());
        assert!(!stale_remote(&keys, 3, "k3"));
        assert!(stale_remote(&keys, 3, "k3-neu"));
        assert!(stale_remote(&keys, 4, "k4"), "neues Remote kennt der laufende Dienst nicht");
    }

    #[test]
    fn explorer_settings_default_and_old_config() {
        let d = syncject_core::model::ExplorerSettings::default();
        assert!(d.hide_system && !d.hide_dot);
        assert!(d.hidden.contains(&"pagefile.sys".to_string()));
        // Konfiguration von 0.1.6: nur left/right
        let old: syncject_core::model::ExplorerSettings =
            serde_json::from_str(r#"{"left":{"remote":null,"path":""},"right":{"remote":3,"path":"/"}}"#).unwrap();
        assert!(old.hide_system);
        assert_eq!(old.hidden, syncject_core::model::default_hidden());
        assert_eq!(old.right.remote, Some(3));
    }

    #[test]
    fn settings_explorer_roundtrip() {
        let e = unlocked();
        let mut st = lock(&e.s.config).settings.clone();
        st.explorer.left = syncject_core::model::SideState { remote: Some(3), path: "/srv".into() };
        crate::commands::save_settings_impl(&e.s, st).unwrap();
        let cfg = syncject_core::store::read_config(&e.s.paths.config).unwrap();
        assert_eq!(cfg.settings.explorer.left.remote, Some(3));
        assert_eq!(cfg.settings.explorer.left.path, "/srv");
    }

    /// Echtes rclone: Seiten, Liste, Uebertragung bis fertig, Loeschen, Schliessen ohne Reste.
    #[test]
    #[ignore]
    fn acceptance_explorer_app_flow() {
        let e = unlocked();
        std::fs::copy(syncject_core::testutil::real_rclone(), &e.s.paths.rclone).unwrap();
        let root = e.s.paths.root.join("Abnahme Explorer");
        let (a, b) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(a.join("ordner")).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("ordner/x.txt"), "x").unwrap();
        std::fs::write(a.join("f.txt"), "f").unwrap();
        let (ap, bp) = (a.display().to_string(), b.display().to_string());

        let names: Vec<String> = explorer_list_impl(&e.s, None, ap.clone()).unwrap().entries.into_iter().map(|x| x.name).collect();
        assert_eq!(names, ["ordner", "f.txt"]);
        // Umbenennen auf vorhandenen Namen: abgelehnt
        assert_eq!(
            explorer_rename_impl(&e.s, None, ap.clone(), "f.txt".into(), false, "ordner".into()).unwrap_err().key,
            "explorer.name_taken"
        );
        let id = explorer_transfer_impl(
            &e.s, None, ap.clone(), None, bp.clone(),
            vec![("ordner".into(), true), ("f.txt".into(), false)], false, false,
        )
        .unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            let t = explorer_transfers_impl(&e.s).unwrap();
            let v = t.iter().find(|t| t.id == id).unwrap();
            if v.done {
                assert!(v.errors.is_empty(), "{:?}", v.errors);
                assert_eq!(v.info.count, 2);
                break;
            }
            assert!(std::time::Instant::now() < until);
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(b.join("ordner/x.txt").is_file() && b.join("f.txt").is_file());
        // nur Gross/klein: auf einem Windows-Laufwerk erlaubt
        explorer_rename_impl(&e.s, None, bp.clone(), "f.txt".into(), false, "F.txt".into()).unwrap();
        let names: Vec<String> = std::fs::read_dir(&b).unwrap().flatten().map(|d| d.file_name().to_string_lossy().into_owned()).collect();
        assert!(names.contains(&"F.txt".to_string()), "{names:?}");
        explorer_dismiss_impl(&e.s, id).unwrap();
        assert!(explorer_transfers_impl(&e.s).unwrap().is_empty());
        explorer_delete_impl(&e.s, None, bp.clone(), vec![("ordner".into(), true)]).unwrap();
        assert!(!b.join("ordner").exists());
        let addr = lock(&e.s.explorer).service.as_ref().unwrap().rc().addr();
        crate::commands::confirm_close_impl(&e.s);
        assert!(lock(&e.s.explorer).service.is_none());
        assert!(std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(300)).is_err());
    }
}
