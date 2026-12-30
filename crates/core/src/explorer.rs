//! Explorer-Operationen ueber den Steuerdienst (`rc`): auflisten, anlegen, loeschen, umbenennen,
//! kopieren und verschieben (als Hintergrundauftrag mit Fortschritt). Eine Seite ist ein Remote
//! oder "Dieser PC" (lokale Pfade mit `\`).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{CoreError, Result};
use crate::rc::Rc;

/// Eine Seite des Explorers: ein Remote der App oder `None` fuer diesen Rechner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Side {
    pub remote: Option<u32>,
}

impl Side {
    fn local(&self) -> bool {
        self.remote.is_none()
    }
    fn sep(&self) -> char {
        if self.local() {
            '\\'
        } else {
            '/'
        }
    }
}

/// Eintrag einer Ordnerliste.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    /// -1 bei Ordnern
    pub size: i64,
    pub mod_time: String,
    /// Dieser PC: versteckt und System zugleich (geschuetzte Systemdatei)
    #[serde(default)]
    pub system: bool,
}

/// Was beim Kopieren mit vorhandenen Dateien im Ziel passiert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    /// gleichnamige Dateien ersetzen, alles andere im Ziel bleibt (rclone-Standard)
    Overwrite,
    /// vorhandene Dateien nicht anfassen (`--ignore-existing`)
    OnlyNew,
}

/// Ein laufender Kopier- oder Verschiebe-Auftrag: eine rc-Gruppe mit einem Job je Eintrag.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transfer {
    pub id: String,
    pub jobs: Vec<i64>,
    /// schon fertige Jobs: werden nicht mehr abgefragt (rclone vergisst sie irgendwann)
    #[serde(default)]
    pub finished: Vec<i64>,
    /// Fehler fertiger Jobs
    #[serde(default)]
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub done: bool,
    pub bytes: i64,
    pub total_bytes: i64,
    pub speed: f64,
    pub errors: Vec<String>,
}

/// rclone-Pfad einer Seite: `R<id>:<pfad>` oder der lokale Pfad.
pub fn fs_of(side: &Side, path: &str) -> String {
    match side.remote {
        Some(id) => format!("{}:{path}", crate::command::remote_name(id)),
        None => path.to_string(),
    }
}

pub fn join(side: &Side, path: &str, name: &str) -> String {
    let sep = side.sep();
    if path.is_empty() {
        name.to_string()
    } else if path.ends_with(sep) {
        format!("{path}{name}")
    } else {
        format!("{path}{sep}{name}")
    }
}

/// Eine Ebene hoeher; `None` an der Wurzel. Lokal fuehrt die Laufwerkswurzel zu "" (Laufwerke).
pub fn parent(side: &Side, path: &str) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    if side.local() {
        // UNC: \serverreigabe ist die Wurzel, hoch geht zur Laufwerksliste.
        if let Some(rest) = path.strip_prefix("\\\\") {
            let parts: Vec<&str> = rest.split('\\').filter(|x| !x.is_empty()).collect();
            if parts.len() <= 2 {
                return Some(String::new());
            }
            return Some(format!("\\\\{}", parts[..parts.len() - 1].join("\\")));
        }
        let p = path.trim_end_matches('\\');
        if p.len() <= 2 {
            return Some(String::new());
        }
        let i = p.rfind('\\')?;
        return Some(if i <= 2 { format!("{}\\", &p[..i]) } else { p[..i].to_string() });
    }
    if path == "/" {
        return None;
    }
    let p = path.trim_end_matches('/');
    Some(match p.rfind('/') {
        None => String::new(),
        Some(0) => "/".to_string(),
        Some(i) => p[..i].to_string(),
    })
}

/// Vergleichbare Form eines Pfads: ohne Trenner am Ende, lokal ohne Gross/klein.
fn norm(side: &Side, path: &str) -> String {
    // "/" ist die Wurzel, "" das Startverzeichnis des Remotes: nicht dasselbe.
    if !side.local() && path == "/" {
        return "/".to_string();
    }
    let p = path.trim_end_matches(side.sep());
    if side.local() {
        p.to_lowercase()
    } else {
        p.to_string()
    }
}

/// Darf `items` aus `from` nach `to`? Nichts gewaehlt, Ziel = Quelle, Ordner in sich selbst: nein.
pub fn check_transfer(from: (&Side, &str), to: (&Side, &str), items: &[(String, bool)]) -> Result<()> {
    if items.is_empty() {
        return Err(CoreError::new("explorer.nothing_selected"));
    }
    if from.0 != to.0 {
        return Ok(());
    }
    let side = from.0;
    let dst = norm(side, to.1);
    if norm(side, from.1) == dst {
        return Err(CoreError::new("explorer.same_place"));
    }
    for (name, is_dir) in items {
        if !is_dir {
            continue;
        }
        let src = norm(side, &join(side, from.1, name));
        if dst == src || dst.starts_with(&format!("{src}{}", side.sep())) {
            return Err(CoreError::new("explorer.into_itself").arg("name", name));
        }
    }
    Ok(())
}

/// Name fuer neu anlegen oder umbenennen: nicht leer, keine Trenner oder Sonderzeichen, nichts,
/// was Windows ablehnt (Punkt oder Leerzeichen am Ende, CON, NUL, COM1 ...).
pub fn check_name(name: &str) -> Result<()> {
    let bad_char = |c: char| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control();
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit()
            && stem.as_bytes()[3] != b'0');
    let bad = name.trim().is_empty()
        || name == "."
        || name == ".."
        || name.ends_with('.')
        || name.ends_with(' ')
        || reserved
        || name.chars().any(bad_char);
    if bad {
        return Err(CoreError::new("explorer.bad_name").arg("name", name));
    }
    Ok(())
}

/// Gleiche Aenderungszeit mit 1 s Toleranz (Backends runden unterschiedlich); nicht lesbare
/// Zeiten zaehlen nur bei gleichem Text als gleich.
pub fn same_mod_time(a: &str, b: &str) -> bool {
    use chrono::DateTime;
    match (DateTime::parse_from_rfc3339(a), DateTime::parse_from_rfc3339(b)) {
        (Ok(x), Ok(y)) => (x - y).num_milliseconds().abs() < 1000,
        _ => a == b,
    }
}

/// Eintraege einer `operations/list`-Antwort, Ordner zuerst, dann nach Name ohne Gross/klein.
pub fn entries_of(v: &Value) -> Vec<Entry> {
    let mut out: Vec<Entry> = v["list"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|e| Entry {
                    name: e["Name"].as_str().unwrap_or_default().to_string(),
                    is_dir: e["IsDir"].as_bool().unwrap_or(false),
                    size: e["Size"].as_i64().unwrap_or(-1),
                    mod_time: e["ModTime"].as_str().unwrap_or_default().to_string(),
                    system: false,
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

/// Markiert lokale Eintraege, die Windows als geschuetzte Systemdatei fuehrt (versteckt und
/// System zugleich). rclone liefert die Attribute nicht mit.
pub fn mark_system(dir: &std::path::Path, entries: &mut [Entry]) {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    for e in entries.iter_mut() {
        if let Ok(m) = std::fs::symlink_metadata(dir.join(&e.name)) {
            let a = m.file_attributes();
            e.system = a & HIDDEN != 0 && a & SYSTEM != 0;
        }
    }
}

/// Laufwerke dieses Rechners ("C:\", "D:\", ...).
pub fn drives() -> Vec<String> {
    let mask = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
    (0..26)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| format!("{}:\\", (b'A' + i as u8) as char))
        .collect()
}

pub fn list(rc: &Rc, side: &Side, path: &str) -> Result<Vec<Entry>> {
    let v = rc.call("operations/list", json!({"fs": fs_of(side, path), "remote": ""}))?;
    Ok(entries_of(&v))
}

pub fn mkdir(rc: &Rc, side: &Side, path: &str, name: &str) -> Result<()> {
    rc.call("operations/mkdir", json!({"fs": fs_of(side, path), "remote": name}))?;
    Ok(())
}

/// Loescht Dateien (`deletefile`) und Ordner samt Inhalt (`purge`) in `path`.
pub fn delete(rc: &Rc, side: &Side, path: &str, items: &[(String, bool)]) -> Result<()> {
    let fs = fs_of(side, path);
    for (name, is_dir) in items {
        let method = if *is_dir { "operations/purge" } else { "operations/deletefile" };
        // Ein grosser Ordner auf einem langsamen Remote braucht: ohne Zeitlimit.
        rc.call_long(method, json!({"fs": fs, "remote": name}))?;
    }
    Ok(())
}

pub fn rename(rc: &Rc, side: &Side, path: &str, old: &str, is_dir: bool, new: &str) -> Result<()> {
    if is_dir {
        rc.call_long(
            "sync/move",
            json!({
                "srcFs": fs_of(side, &join(side, path, old)),
                "dstFs": fs_of(side, &join(side, path, new)),
                "deleteEmptySrcDirs": true,
                "createEmptySrcDirs": true,
            }),
        )?;
    } else {
        let fs = fs_of(side, path);
        rc.call_long(
            "operations/movefile",
            json!({"srcFs": fs, "srcRemote": old, "dstFs": fs, "dstRemote": new}),
        )?;
    }
    Ok(())
}

/// Datei- oder Ordnerangaben eines Eintrags, `None` wenn es ihn nicht gibt.
pub fn stat(rc: &Rc, side: &Side, path: &str, name: &str) -> Result<Option<Entry>> {
    let v = rc.call("operations/stat", json!({"fs": fs_of(side, path), "remote": name}))?;
    let item = &v["item"];
    if item.is_null() {
        return Ok(None);
    }
    Ok(Some(Entry {
        name: item["Name"].as_str().unwrap_or(name).to_string(),
        is_dir: item["IsDir"].as_bool().unwrap_or(false),
        size: item["Size"].as_i64().unwrap_or(-1),
        mod_time: item["ModTime"].as_str().unwrap_or_default().to_string(),
        system: false,
    }))
}

/// Startet Kopieren (`mv` = verschieben) als Hintergrundauftrag: je Eintrag ein rc-Job in einer
/// gemeinsamen Gruppe. Ordner werden mit dem gleichnamigen Zielordner zusammengefuehrt.
pub fn start_transfer(
    rc: &Rc,
    from: (&Side, &str),
    to: (&Side, &str),
    items: &[(String, bool)],
    mv: bool,
    mode: Mode,
) -> Result<Transfer> {
    check_transfer(from, to, items)?;
    let group = format!("explorer-{}", hex::encode(rand::random::<[u8; 6]>()));
    let mut jobs = Vec::new();
    for (name, is_dir) in items {
        let mut params = if *is_dir {
            json!({
                "srcFs": fs_of(from.0, &join(from.0, from.1, name)),
                "dstFs": fs_of(to.0, &join(to.0, to.1, name)),
                "createEmptySrcDirs": true,
            })
        } else {
            json!({
                "srcFs": fs_of(from.0, from.1),
                "srcRemote": name,
                "dstFs": fs_of(to.0, to.1),
                "dstRemote": name,
            })
        };
        if mv && *is_dir {
            params["deleteEmptySrcDirs"] = json!(true);
        }
        params["_async"] = json!(true);
        params["_group"] = json!(group);
        if mode == Mode::OnlyNew {
            params["_config"] = json!({"IgnoreExisting": true});
        }
        let method = match (is_dir, mv) {
            (true, false) => "sync/copy",
            (true, true) => "sync/move",
            (false, false) => "operations/copyfile",
            (false, true) => "operations/movefile",
        };
        let v = rc.call(method, params)?;
        let id = v["jobid"]
            .as_i64()
            .ok_or_else(|| CoreError::new("explorer.rc_failed").arg("detail", "keine jobid"))?;
        jobs.push(id);
    }
    Ok(Transfer { id: group, jobs, finished: Vec::new(), errors: Vec::new() })
}

/// Stand eines Auftrags. Fragt nur noch nicht fertige Jobs ab und merkt sich fertige in `t`;
/// ein Fehler beim Abfragen ist ein Fehler des Aufrufs, nicht des Auftrags.
pub fn progress(rc: &Rc, t: &mut Transfer) -> Result<Progress> {
    let open: Vec<i64> = t.jobs.iter().copied().filter(|j| !t.finished.contains(j)).collect();
    for id in open {
        let s = rc.call("job/status", json!({"jobid": id}))?;
        if s["finished"].as_bool().unwrap_or(false) {
            t.finished.push(id);
            if let Some(e) = s["error"].as_str().filter(|e| !e.is_empty()) {
                t.errors.push(e.to_string());
            }
        }
    }
    let mut p = Progress {
        done: t.jobs.iter().all(|j| t.finished.contains(j)),
        errors: t.errors.clone(),
        ..Progress::default()
    };
    let st = rc.call("core/stats", json!({"group": t.id}))?;
    p.bytes = st["bytes"].as_i64().unwrap_or(0);
    p.total_bytes = st["totalBytes"].as_i64().unwrap_or(0);
    p.speed = st["speed"].as_f64().unwrap_or(0.0);
    Ok(p)
}

/// Bricht alle noch laufenden Jobs des Auftrags ab. Schon fertige sind kein Fehler.
pub fn cancel(rc: &Rc, t: &Transfer) -> Result<()> {
    for id in t.jobs.iter().filter(|j| !t.finished.contains(j)) {
        let _ = rc.call("job/stop", json!({"jobid": id}));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pc() -> Side {
        Side { remote: None }
    }
    fn r(id: u32) -> Side {
        Side { remote: Some(id) }
    }
    fn items(v: &[(&str, bool)]) -> Vec<(String, bool)> {
        v.iter().map(|(n, d)| (n.to_string(), *d)).collect()
    }

    #[test]
    fn fs_of_remote_and_local() {
        assert_eq!(fs_of(&r(5), "/srv/daten"), "R5:/srv/daten");
        assert_eq!(fs_of(&r(5), ""), "R5:");
        assert_eq!(fs_of(&pc(), r"D:\Daten"), r"D:\Daten");
    }

    #[test]
    fn join_and_parent_remote_and_local() {
        assert_eq!(join(&r(1), "/srv", "a"), "/srv/a");
        assert_eq!(join(&r(1), "", "a"), "a");
        assert_eq!(join(&r(1), "/", "a"), "/a");
        assert_eq!(join(&pc(), r"D:\", "a"), r"D:\a");
        assert_eq!(join(&pc(), r"D:\x", "a"), r"D:\x\a");
        assert_eq!(parent(&r(1), "/srv/a"), Some("/srv".to_string()));
        assert_eq!(parent(&r(1), "/srv"), Some("/".to_string()));
        assert_eq!(parent(&r(1), "a/b"), Some("a".to_string()));
        assert_eq!(parent(&r(1), "a"), Some(String::new()));
        assert_eq!(parent(&r(1), ""), None);
        assert_eq!(parent(&pc(), r"D:\x\a"), Some(r"D:\x".to_string()));
        assert_eq!(parent(&pc(), r"D:\x"), Some(r"D:\".to_string()));
        // Laufwerkswurzel: hoch geht zur Laufwerksliste
        assert_eq!(parent(&pc(), r"D:\"), Some(String::new()));
        assert_eq!(parent(&pc(), ""), None);
    }

    #[test]
    fn check_rejects_move_into_itself() {
        let e = check_transfer((&r(1), "/srv"), (&r(1), "/srv/projekte/neu"), &items(&[("projekte", true)])).unwrap_err();
        assert_eq!(e.key, "explorer.into_itself");
        let e = check_transfer((&r(1), "/srv"), (&r(1), "/srv/projekte"), &items(&[("projekte", true)])).unwrap_err();
        assert_eq!(e.key, "explorer.into_itself");
        let e = check_transfer((&pc(), r"D:\a"), (&pc(), r"d:\A\X"), &items(&[("x", true)])).unwrap_err();
        assert_eq!(e.key, "explorer.into_itself");
    }

    #[test]
    fn check_rejects_same_place_and_empty() {
        let e = check_transfer((&r(1), "/srv/"), (&r(1), "/srv"), &items(&[("a.txt", false)])).unwrap_err();
        assert_eq!(e.key, "explorer.same_place");
        let e = check_transfer((&r(1), "/srv"), (&r(2), "/srv"), &[]).unwrap_err();
        assert_eq!(e.key, "explorer.nothing_selected");
    }

    #[test]
    fn check_allows_sibling_and_other_remote() {
        assert!(check_transfer((&r(1), "/srv"), (&r(1), "/srv/projekte2"), &items(&[("projekte", true)])).is_ok());
        assert!(check_transfer((&r(1), "/srv"), (&r(2), "/srv/projekte"), &items(&[("projekte", true)])).is_ok());
        assert!(check_transfer((&r(1), "/srv"), (&r(1), "/srv/x"), &items(&[("projekte.txt", false)])).is_ok());
    }

    #[test]
    fn entries_sorted_dirs_first() {
        let v = serde_json::json!({"list": [
            {"Name": "b.txt", "IsDir": false, "Size": 3, "ModTime": "2026-11-20T09:00:00Z"},
            {"Name": "Zeta", "IsDir": true, "Size": -1, "ModTime": "2026-11-20T09:00:00Z"},
            {"Name": "a.txt", "IsDir": false, "Size": 1, "ModTime": "2026-11-20T09:00:00Z"},
            {"Name": "alpha", "IsDir": true, "Size": -1, "ModTime": "2026-11-20T09:00:00Z"}
        ]});
        let names: Vec<String> = entries_of(&v).into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["alpha", "Zeta", "a.txt", "b.txt"]);
    }

    #[test]
    fn progress_skips_finished_jobs() {
        use crate::testutil::{fake_http, Route};
        // Kein job/status: ein fertiger Job darf nicht mehr gefragt werden (rclone vergisst ihn).
        let base = fake_http(
            vec![Route {
                path: "/core/stats".into(),
                status: 200,
                content_type: "application/json",
                body: br#"{"bytes": 10, "totalBytes": 10, "speed": 1.5}"#.to_vec(),
            }],
            None,
        );
        let rc = Rc::new(base.trim_start_matches("http://").parse().unwrap(), "u", "p");
        let mut t = Transfer { id: "g".into(), jobs: vec![1], finished: vec![1], errors: vec![] };
        let p = progress(&rc, &mut t).unwrap();
        assert!(p.done);
        assert_eq!(p.bytes, 10);
    }

    #[test]
    fn parent_of_unc_paths() {
        assert_eq!(parent(&pc(), r"\\srv\share\a"), Some(r"\\srv\share".to_string()));
        assert_eq!(parent(&pc(), r"\\srv\share"), Some(String::new()));
        assert_eq!(parent(&pc(), r"\\srv\share\"), Some(String::new()));
    }

    #[test]
    fn remote_home_and_root_differ() {
        assert!(check_transfer((&r(1), ""), (&r(1), "/"), &items(&[("a.txt", false)])).is_ok());
    }

    #[test]
    fn check_name_rejects_windows_traps() {
        for bad in ["", " ", ".", "..", "a/b", r"a\b", "a:b", "x?", "CON", "nul", "Com1.txt", "lpt9", "datei.", "datei "] {
            assert_eq!(check_name(bad).unwrap_err().key, "explorer.bad_name", "{bad:?}");
        }
        for ok in ["a.txt", "CONFIG", "com10", "Bericht Müller", ".gitignore"] {
            assert!(check_name(ok).is_ok(), "{ok:?}");
        }
    }

    #[test]
    fn mod_times_equal_within_a_second() {
        assert!(same_mod_time("2026-11-20T09:00:00.4Z", "2026-11-20T09:00:00Z"));
        assert!(same_mod_time("2026-11-20T10:00:00+01:00", "2026-11-20T09:00:00Z"));
        assert!(!same_mod_time("2026-11-20T09:00:02Z", "2026-11-20T09:00:00Z"));
        assert!(same_mod_time("kaputt", "kaputt"));
        assert!(!same_mod_time("kaputt", "anders"));
    }

    #[test]
    fn local_system_files_are_marked() {
        let dir = crate::testutil::test_dir();
        let sys = dir.path().join("sys.bin");
        let hid = dir.path().join("nur-versteckt.txt");
        let norm = dir.path().join("normal.txt");
        for f in [&sys, &hid, &norm] {
            std::fs::write(f, "x").unwrap();
        }
        let attrib = |args: &[&str], f: &std::path::Path| {
            let ok = std::process::Command::new("attrib").args(args).arg(f).status().unwrap();
            assert!(ok.success());
        };
        attrib(&["+h", "+s"], &sys);
        attrib(&["+h"], &hid);
        let entry = |n: &str| Entry { name: n.into(), is_dir: false, size: 1, mod_time: String::new(), system: false };
        let mut e = vec![entry("sys.bin"), entry("nur-versteckt.txt"), entry("normal.txt"), entry("weg.txt")];
        mark_system(dir.path(), &mut e);
        let flags: Vec<bool> = e.iter().map(|x| x.system).collect();
        assert_eq!(flags, [true, false, false, false], "nur versteckt UND System, wie Windows");
        attrib(&["-h", "-s"], &sys);
    }

    #[test]
    fn drives_has_system_drive() {
        let d = drives();
        let sys = std::env::var("SystemDrive").unwrap_or("C:".into());
        assert!(d.contains(&format!("{sys}\\")), "{d:?}");
    }

    // ---- echtes rclone gegen lokale Ordner ----

    struct Live {
        _dir: tempfile::TempDir,
        svc: crate::rcd::Service,
        root: std::path::PathBuf,
    }

    fn live() -> Live {
        let dir = crate::testutil::test_dir();
        let paths = crate::paths::AppPaths::at(dir.path());
        std::fs::copy(crate::testutil::real_rclone(), &paths.rclone).unwrap();
        let (v, _) = crate::vault::Vault::create("pw");
        let obscure = |s: &str| Ok(s.to_string());
        let svc = crate::rcd::Service::start(&paths, &[], &[], &v, &obscure).unwrap();
        let root = dir.path().join("Daten Müller");
        std::fs::create_dir_all(&root).unwrap();
        Live { _dir: dir, svc, root }
    }

    fn wait(rc: &Rc, t: &Transfer) -> Progress {
        let mut t = t.clone();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            let p = progress(rc, &mut t).unwrap();
            if p.done {
                return p;
            }
            assert!(std::time::Instant::now() < until, "Auftrag wird nicht fertig");
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }

    #[test]
    #[ignore]
    fn acceptance_explorer_ops() {
        let l = live();
        let rc = l.svc.rc();
        let side = pc();
        let a = l.root.join("links");
        let b = l.root.join("rechts");
        std::fs::create_dir_all(a.join("projekte/unter")).unwrap();
        std::fs::write(a.join("projekte/unter/x.txt"), "neu").unwrap();
        std::fs::write(a.join("projekte/y.txt"), "y").unwrap();
        std::fs::write(a.join("bericht ä.txt"), "bericht").unwrap();
        std::fs::create_dir_all(b.join("projekte")).unwrap();
        std::fs::write(b.join("projekte/y.txt"), "alt").unwrap();
        std::fs::write(b.join("projekte/nur-rechts.txt"), "bleibt").unwrap();
        let (ap, bp) = (a.display().to_string(), b.display().to_string());

        // list
        let names: Vec<String> = list(rc, &side, &ap).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["projekte", "bericht ä.txt"]);

        // mkdir, rename Datei und Ordner
        mkdir(rc, &side, &bp, "neu").unwrap();
        assert!(b.join("neu").is_dir());
        rename(rc, &side, &bp, "neu", true, "neu2").unwrap();
        assert!(b.join("neu2").is_dir() && !b.join("neu").exists());
        std::fs::write(b.join("neu2/f.txt"), "f").unwrap();
        rename(rc, &side, &bp, "neu2", true, "neu3").unwrap();
        assert!(b.join("neu3/f.txt").is_file() && !b.join("neu2").exists());
        rename(rc, &side, &format!("{bp}\\neu3"), "f.txt", false, "g.txt").unwrap();
        assert!(b.join("neu3/g.txt").is_file());

        // Nur neue: vorhandene y.txt bleibt, x.txt kommt dazu, nur-rechts bleibt
        let t = start_transfer(rc, (&side, &ap), (&side, &bp), &items(&[("projekte", true)]), false, Mode::OnlyNew).unwrap();
        let p = wait(rc, &t);
        assert!(p.errors.is_empty(), "{:?}", p.errors);
        assert_eq!(std::fs::read_to_string(b.join("projekte/y.txt")).unwrap(), "alt");
        assert_eq!(std::fs::read_to_string(b.join("projekte/unter/x.txt")).unwrap(), "neu");
        assert!(b.join("projekte/nur-rechts.txt").exists());

        // Ueberschreiben: zusammenfuehren, y.txt ersetzt, nur-rechts bleibt
        let t = start_transfer(rc, (&side, &ap), (&side, &bp), &items(&[("projekte", true), ("bericht ä.txt", false)]), false, Mode::Overwrite).unwrap();
        let p = wait(rc, &t);
        assert!(p.errors.is_empty(), "{:?}", p.errors);
        assert!(p.bytes > 0);
        assert_eq!(std::fs::read_to_string(b.join("projekte/y.txt")).unwrap(), "y");
        assert!(b.join("projekte/nur-rechts.txt").exists());
        assert_eq!(std::fs::read_to_string(b.join("bericht ä.txt")).unwrap(), "bericht");
        assert!(a.join("bericht ä.txt").exists(), "Kopieren laesst die Quelle");

        // stat
        let st = stat(rc, &side, &bp, "bericht ä.txt").unwrap().unwrap();
        assert_eq!(st.size, 7);
        assert_eq!(stat(rc, &side, &bp, "gibts-nicht.txt").unwrap(), None);

        // verschieben: Datei und Ordner, Quelle weg
        let t = start_transfer(rc, (&side, &ap), (&side, &bp), &items(&[("bericht ä.txt", false)]), true, Mode::Overwrite).unwrap();
        wait(rc, &t);
        assert!(!a.join("bericht ä.txt").exists());
        let t = start_transfer(rc, (&side, &bp), (&side, &ap), &items(&[("neu3", true)]), true, Mode::Overwrite).unwrap();
        wait(rc, &t);
        assert!(a.join("neu3/g.txt").is_file() && !b.join("neu3").exists());

        // loeschen: Datei und Ordner
        delete(rc, &side, &bp, &items(&[("bericht ä.txt", false), ("projekte", true)])).unwrap();
        assert!(!b.join("bericht ä.txt").exists() && !b.join("projekte").exists());

        // abbrechen eines grossen Auftrags (bandbreitenbegrenzt)
        let big = l.root.join("gross");
        std::fs::create_dir_all(&big).unwrap();
        std::fs::write(big.join("g.bin"), vec![7u8; 8 * 1024 * 1024]).unwrap();
        rc.call("core/bwlimit", serde_json::json!({"rate": "256k"})).unwrap();
        let t = start_transfer(rc, (&side, &l.root.display().to_string()), (&side, &bp), &items(&[("gross", true)]), false, Mode::Overwrite).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        cancel(rc, &t).unwrap();
        let p = wait(rc, &t);
        assert!(p.done);
        rc.call("core/bwlimit", serde_json::json!({"rate": "off"})).unwrap();
    }
}
