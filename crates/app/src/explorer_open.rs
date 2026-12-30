//! Doppelklick im Explorer: Datei in `<local>\explorer\<zufall>\` laden, mit dem verknuepften
//! Programm oeffnen, Aenderungen erkennen und auf Wunsch zurueckschreiben. Was beobachtet
//! wird, steht in `<local>\explorer\open.json`, damit ein Neustart nichts vergisst.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::json;

use syncject_core::error::{CoreError, Result};
use syncject_core::explorer::{self, Entry, Side};
use syncject_core::paths::AppPaths;

use crate::state::AppState;

/// Eine geoeffnete Kopie.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    pub id: String,
    pub remote: Option<u32>,
    pub path: String,
    pub name: String,
    pub local: String,
    /// Stand auf dem Remote beim Laden bzw. nach dem letzten Hochladen
    pub remote_size: i64,
    pub remote_mod: String,
    /// Aenderungszeit der Kopie beim Laden bzw. nach dem letzten Hochladen (ms)
    pub local_mod_at_sync: u64,
    /// Aenderungszeit, zu der zuletzt ein Hinweis kam (0 = noch keiner)
    #[serde(default)]
    pub notified_mod: u64,
    pub watching: bool,
}

/// Fuer die Rueckfrage in der UI.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditedView {
    pub id: String,
    pub remote: Option<u32>,
    pub path: String,
    pub name: String,
}

impl From<&Opened> for EditedView {
    fn from(o: &Opened) -> Self {
        EditedView {
            id: o.id.clone(),
            remote: o.remote,
            path: o.path.clone(),
            name: o.name.clone(),
        }
    }
}

/// `open.json` lesen und schreiben geschieht aus Beobachter und Befehlen: hintereinander.
static FILE: Mutex<()> = Mutex::new(());

fn dir(paths: &AppPaths) -> PathBuf {
    paths.local.join("explorer")
}

fn file(paths: &AppPaths) -> PathBuf {
    dir(paths).join("open.json")
}

pub fn mod_ms(path: &Path) -> Option<u64> {
    let m = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(m.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64)
}

/// Fehlt die Datei: leer. Jeder andere Fehler bleibt ein Fehler: wer dann leer annimmt und
/// speichert, verliert die Liste und raeumt geaenderte Kopien weg.
pub fn try_load(paths: &AppPaths) -> Result<Vec<Opened>> {
    let fail = |e: &dyn std::fmt::Display| CoreError::new("explorer.open_state").arg("detail", e);
    match std::fs::read(file(paths)) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| fail(&e)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(fail(&e)),
    }
}

/// Fuer Anzeigen: bei einem Lesefehler leer.
pub fn load(paths: &AppPaths) -> Vec<Opened> {
    try_load(paths).unwrap_or_default()
}

pub fn save(paths: &AppPaths, all: &[Opened]) -> Result<()> {
    let fail = |e: &dyn std::fmt::Display| CoreError::new("explorer.open_state").arg("detail", e);
    std::fs::create_dir_all(dir(paths)).map_err(|e| fail(&e))?;
    let tmp = dir(paths).join("open.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(all).map_err(|e| fail(&e))?).map_err(|e| fail(&e))?;
    std::fs::rename(&tmp, file(paths)).map_err(|e| fail(&e))
}

/// Liest, aendert und speichert unter der Sperre; nur wenn sich etwas geaendert hat. Laesst sich
/// die Datei nicht lesen, passiert nichts.
fn with_all<T>(paths: &AppPaths, f: impl FnOnce(&mut Vec<Opened>) -> Result<T>) -> Result<T> {
    let _g = FILE.lock().unwrap_or_else(|p| p.into_inner());
    let mut all = try_load(paths)?;
    let before = all.clone();
    let out = f(&mut all)?;
    if all != before {
        save(paths, &all)?;
    }
    Ok(out)
}

fn changed(o: &Opened) -> Option<u64> {
    mod_ms(Path::new(&o.local)).filter(|m| *m > o.local_mod_at_sync)
}

/// Neu geaenderte, beobachtete Kopien; jede Aenderung wird nur einmal gemeldet.
pub fn poll(paths: &AppPaths) -> Vec<EditedView> {
    with_all(paths, |all| {
        let mut out = Vec::new();
        for o in all.iter_mut().filter(|o| o.watching) {
            if let Some(m) = changed(o) {
                if m != o.notified_mod {
                    o.notified_mod = m;
                    out.push(EditedView::from(&*o));
                }
            }
        }
        Ok(out)
    })
    .unwrap_or_default()
}

/// Alle geaenderten, nicht hochgeladenen und noch beobachteten Kopien.
pub fn edited(paths: &AppPaths) -> Vec<EditedView> {
    let _g = FILE.lock().unwrap_or_else(|p| p.into_inner());
    load(paths)
        .iter()
        .filter(|o| o.watching && changed(o).is_some())
        .map(EditedView::from)
        .collect()
}

/// Hat sich die Datei auf dem Remote seit dem Laden geaendert (oder ist sie weg)?
pub fn remote_conflict(o: &Opened, now: Option<&Entry>) -> bool {
    match now {
        None => true,
        Some(e) => e.size != o.remote_size || !explorer::same_mod_time(&e.mod_time, &o.remote_mod),
    }
}

fn side(remote: Option<u32>) -> Side {
    Side { remote }
}

/// Laedt die Datei in einen eigenen Ordner und merkt sie sich. Liefert den lokalen Pfad.
pub fn download_impl(s: &AppState, remote: Option<u32>, path: String, name: String) -> Result<PathBuf> {
    s.vault()?;
    let rc = crate::explorer_cmd::rc_for(s, remote)?;
    let sd = side(remote);
    let st = explorer::stat(&rc, &sd, &path, &name)?
        .ok_or_else(|| CoreError::new("explorer.not_found").arg("name", &name))?;
    if st.is_dir {
        return Err(CoreError::new("explorer.not_a_file").arg("name", &name));
    }
    let id = format!("{:08x}", rand::random::<u32>());
    let target = dir(&s.paths).join(&id);
    std::fs::create_dir_all(&target).map_err(|e| CoreError::new("explorer.open_state").arg("detail", e))?;
    rc.call_long(
        "operations/copyfile",
        json!({
            "srcFs": explorer::fs_of(&sd, &path),
            "srcRemote": name,
            "dstFs": target.display().to_string(),
            "dstRemote": name,
        }),
    )?;
    let local = target.join(&name);
    let o = Opened {
        id,
        remote,
        path,
        name,
        local: local.display().to_string(),
        remote_size: st.size,
        remote_mod: st.mod_time,
        local_mod_at_sync: mod_ms(&local).unwrap_or(0),
        notified_mod: 0,
        watching: true,
    };
    with_all(&s.paths, |all| {
        all.push(o);
        Ok(())
    })?;
    Ok(local)
}

pub fn explorer_open_impl(s: &AppState, remote: Option<u32>, path: String, name: String) -> Result<()> {
    let local = download_impl(s, remote, path, name)?;
    crate::commands::shell_open(&local)
}

/// Kopie zurueck auf das Remote. Hat sich die Datei dort inzwischen geaendert und ist `force`
/// nicht gesetzt: `explorer.remote_changed`.
pub fn explorer_upload_back_impl(s: &AppState, id: String, force: bool) -> Result<()> {
    s.vault()?;
    let o = {
        let _g = FILE.lock().unwrap_or_else(|p| p.into_inner());
        try_load(&s.paths)?.into_iter().find(|o| o.id == id)
    }
    .ok_or_else(|| CoreError::new("explorer.open_unknown"))?;
    let rc = crate::explorer_cmd::rc_for(s, o.remote)?;
    let sd = side(o.remote);
    let now = explorer::stat(&rc, &sd, &o.path, &o.name)?;
    if !force && remote_conflict(&o, now.as_ref()) {
        return Err(CoreError::new("explorer.remote_changed").arg("name", &o.name));
    }
    let local = PathBuf::from(&o.local);
    let local_mod = mod_ms(&local).unwrap_or(0);
    let parent = local.parent().map(|p| p.display().to_string()).unwrap_or_default();
    rc.call_long(
        "operations/copyfile",
        json!({
            "srcFs": parent,
            "srcRemote": o.name,
            "dstFs": explorer::fs_of(&sd, &o.path),
            "dstRemote": o.name,
        }),
    )?;
    let after = explorer::stat(&rc, &sd, &o.path, &o.name)?;
    with_all(&s.paths, |all| {
        if let Some(x) = all.iter_mut().find(|x| x.id == id) {
            x.local_mod_at_sync = local_mod;
            x.notified_mod = 0;
            if let Some(a) = &after {
                x.remote_size = a.size;
                x.remote_mod = a.mod_time.clone();
            }
        }
        Ok(())
    })
}

pub fn explorer_stop_watching_impl(s: &AppState, id: String) -> Result<()> {
    with_all(&s.paths, |all| {
        if let Some(x) = all.iter_mut().find(|x| x.id == id) {
            x.watching = false;
        }
        Ok(())
    })
}

pub fn explorer_edited_impl(s: &AppState) -> Result<Vec<EditedView>> {
    s.vault()?;
    Ok(edited(&s.paths))
}

fn remove_copy(o: &Opened) {
    if let Some(d) = Path::new(&o.local).parent() {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// Beim Schliessen: unveraenderte Kopien weg, geaenderte bleiben fuer das naechste Mal.
/// "Nicht mehr beobachten" und unveraendert gilt als erledigt.
pub fn cleanup_on_close(paths: &AppPaths) {
    let _ = with_all(paths, |all| {
        all.retain(|o| {
            let keep = o.watching && changed(o).is_some();
            if !keep {
                remove_copy(o);
            }
            keep
        });
        Ok(())
    });
}

/// Beim Start: Ordner ohne Eintrag und Eintraege ohne Datei wegraeumen (Reste eines Absturzes).
pub fn cleanup_on_start(paths: &AppPaths) {
    let _ = with_all(paths, |all| {
        all.retain(|o| Path::new(&o.local).exists());
        let known: Vec<PathBuf> = all
            .iter()
            .filter_map(|o| Path::new(&o.local).parent().map(Path::to_path_buf))
            .collect();
        if let Ok(entries) = std::fs::read_dir(dir(paths)) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() && !known.contains(&p) {
                    let _ = std::fs::remove_dir_all(&p);
                }
            }
        }
        Ok(())
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::tests::unlocked;
    use syncject_core::explorer::Entry;
    use syncject_core::paths::AppPaths;

    fn opened(paths: &AppPaths, name: &str) -> Opened {
        let dir = paths.local.join("explorer").join("abcd1234");
        std::fs::create_dir_all(&dir).unwrap();
        let local = dir.join(name);
        std::fs::write(&local, "inhalt").unwrap();
        Opened {
            id: "abcd1234".into(),
            remote: Some(3),
            path: "/srv".into(),
            name: name.into(),
            local: local.display().to_string(),
            remote_size: 6,
            remote_mod: "2026-11-20T09:00:00Z".into(),
            local_mod_at_sync: mod_ms(&local).unwrap(),
            notified_mod: 0,
            watching: true,
        }
    }

    fn touch(path: &str) {
        let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        f.set_modified(later).unwrap();
    }

    #[test]
    fn open_json_survives_restart() {
        let e = unlocked();
        let o = opened(&e.s.paths, "a.txt");
        save(&e.s.paths, std::slice::from_ref(&o)).unwrap();
        assert_eq!(load(&e.s.paths), vec![o]);
    }

    #[test]
    fn changed_copy_is_reported_once() {
        let e = unlocked();
        let o = opened(&e.s.paths, "a.txt");
        save(&e.s.paths, std::slice::from_ref(&o)).unwrap();
        assert!(poll(&e.s.paths).is_empty());
        touch(&o.local);
        let got = poll(&e.s.paths);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, "a.txt");
        assert!(poll(&e.s.paths).is_empty(), "nur einmal je Aenderung");
        assert_eq!(edited(&e.s.paths).len(), 1, "bleibt offen bis hochgeladen");
    }

    #[test]
    fn stop_watching_never_reports() {
        let e = unlocked();
        let o = opened(&e.s.paths, "a.txt");
        save(&e.s.paths, std::slice::from_ref(&o)).unwrap();
        explorer_stop_watching_impl(&e.s, o.id.clone()).unwrap();
        touch(&o.local);
        assert!(poll(&e.s.paths).is_empty());
        assert!(edited(&e.s.paths).is_empty());
    }

    #[test]
    fn remote_conflict_on_size_time_or_gone() {
        let e = unlocked();
        let o = opened(&e.s.paths, "a.txt");
        let same = Entry { name: "a.txt".into(), is_dir: false, size: 6, mod_time: "2026-11-20T09:00:00Z".into(), system: false };
        assert!(!remote_conflict(&o, Some(&same)));
        // Rundung des Backends: weniger als 1 s Abstand zaehlt nicht
        assert!(!remote_conflict(&o, Some(&Entry { mod_time: "2026-11-20T09:00:00.6Z".into(), ..same.clone() })));
        assert!(remote_conflict(&o, Some(&Entry { size: 7, ..same.clone() })));
        assert!(remote_conflict(&o, Some(&Entry { mod_time: "2026-11-20T10:00:00Z".into(), ..same.clone() })));
        assert!(remote_conflict(&o, None));
    }

    #[test]
    fn close_keeps_changed_copies_and_removes_unchanged() {
        let e = unlocked();
        let a = opened(&e.s.paths, "a.txt");
        let mut b = opened(&e.s.paths, "b.txt");
        b.id = "ffff0000".into();
        let bdir = e.s.paths.local.join("explorer").join("ffff0000");
        std::fs::create_dir_all(&bdir).unwrap();
        std::fs::rename(&b.local, bdir.join("b.txt")).unwrap();
        b.local = bdir.join("b.txt").display().to_string();
        save(&e.s.paths, &[a.clone(), b.clone()]).unwrap();
        touch(&b.local);
        cleanup_on_close(&e.s.paths);
        let left = load(&e.s.paths);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].name, "b.txt");
        assert!(std::path::Path::new(&b.local).exists());
        assert!(!std::path::Path::new(&a.local).exists());
    }

    #[test]
    fn broken_open_json_is_never_overwritten_and_keeps_copies() {
        let e = unlocked();
        let o = opened(&e.s.paths, "a.txt");
        save(&e.s.paths, std::slice::from_ref(&o)).unwrap();
        let f = e.s.paths.local.join("explorer").join("open.json");
        std::fs::write(&f, "{kaputt").unwrap();
        touch(&o.local);
        assert!(poll(&e.s.paths).is_empty());
        cleanup_on_start(&e.s.paths);
        cleanup_on_close(&e.s.paths);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "{kaputt", "nie ueberschrieben");
        assert!(std::path::Path::new(&o.local).exists(), "Kopie bleibt");
    }

    #[test]
    fn poll_does_not_rewrite_unchanged_state() {
        let e = unlocked();
        let o = opened(&e.s.paths, "a.txt");
        save(&e.s.paths, std::slice::from_ref(&o)).unwrap();
        let f = e.s.paths.local.join("explorer").join("open.json");
        let before = std::fs::metadata(&f).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        poll(&e.s.paths);
        assert_eq!(std::fs::metadata(&f).unwrap().modified().unwrap(), before);
    }

    #[test]
    fn start_removes_unreferenced_dirs() {
        let e = unlocked();
        let o = opened(&e.s.paths, "a.txt");
        save(&e.s.paths, std::slice::from_ref(&o)).unwrap();
        let stray = e.s.paths.local.join("explorer").join("deadbeef");
        std::fs::create_dir_all(&stray).unwrap();
        std::fs::write(stray.join("x.txt"), "x").unwrap();
        cleanup_on_start(&e.s.paths);
        assert!(!stray.exists());
        assert!(std::path::Path::new(&o.local).exists());
    }

    /// Echtes rclone: "Remote" ist ein lokaler Ordner. Oeffnen, aendern, zurueckschreiben;
    /// danach Quelle aendern: Rueckfrage, mit force ueberschreiben.
    #[test]
    #[ignore]
    fn acceptance_explorer_open_and_write_back() {
        let e = unlocked();
        std::fs::copy(syncject_core::testutil::real_rclone(), &e.s.paths.rclone).unwrap();
        let src = e.s.paths.root.join("Quelle Öffnen");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("konfig.txt"), "alt").unwrap();
        let sp = src.display().to_string();
        let local = download_impl(&e.s, None, sp.clone(), "konfig.txt".into()).unwrap();
        assert_eq!(std::fs::read_to_string(&local).unwrap(), "alt");
        let id = load(&e.s.paths)[0].id.clone();
        std::fs::write(&local, "neu").unwrap();
        touch(&local.display().to_string());
        assert_eq!(poll(&e.s.paths).len(), 1);
        explorer_upload_back_impl(&e.s, id.clone(), false).unwrap();
        assert_eq!(std::fs::read_to_string(src.join("konfig.txt")).unwrap(), "neu");
        assert!(edited(&e.s.paths).is_empty());
        // Jemand aendert die Datei auf dem "Remote", wir speichern erneut
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::write(src.join("konfig.txt"), "fremd!").unwrap();
        std::fs::write(&local, "meins").unwrap();
        touch(&local.display().to_string());
        assert_eq!(
            explorer_upload_back_impl(&e.s, id.clone(), false).unwrap_err().key,
            "explorer.remote_changed"
        );
        assert_eq!(std::fs::read_to_string(src.join("konfig.txt")).unwrap(), "fremd!");
        explorer_upload_back_impl(&e.s, id, true).unwrap();
        assert_eq!(std::fs::read_to_string(src.join("konfig.txt")).unwrap(), "meins");
        crate::commands::confirm_close_impl(&e.s);
    }
}
