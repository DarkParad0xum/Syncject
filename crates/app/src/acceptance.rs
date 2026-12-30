//! Abnahme mit dem echten `bin\rclone.exe`. Laeuft nur ausdruecklich:
//! `cargo test -p syncject-app -- --ignored acceptance --test-threads=1 --nocapture`.
//! Daten liegen unter `syncject-abnahme` in TEMP (mit Leerzeichen und Umlauten).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use syncject_core::model::{Endpoint, FlagValue, Mode};
use syncject_core::paths::AppPaths;
use syncject_core::runner::{Outcome, RunEvent, RunRecord};
use syncject_core::testutil::{real_rclone, test_dir};

use crate::commands::*;
use crate::state::{lock, AppState};

const MASTER: &str = "Abnahme-Master-4711";
const SFTP_PASS: &str = "SFTP-Klartext-5599";
const KEY_LINE: &str =
    "host1 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAICslAnYaqTtLKO4YjZzpT/uVtjsBIIBdWxchR9MrfHwz";

fn data() -> PathBuf {
    std::env::temp_dir().join("syncject-abnahme")
}

struct Env {
    _dir: tempfile::TempDir,
    s: Arc<AppState>,
}

fn app_with_vault() -> Env {
    let dir = test_dir();
    let paths = AppPaths::at(dir.path());
    std::fs::copy(real_rclone(), &paths.rclone).unwrap();
    let s = Arc::new(AppState::new(paths));
    let info = startup_impl(&s).unwrap();
    assert!(info.needs_setup);
    assert_eq!(info.rclone_version.as_deref(), Some(syncject_core::rclone_get::VERSION));
    setup_vault_impl(&s, MASTER.into()).unwrap();
    Env { _dir: dir, s }
}

/// Frischer Datenordner mit Leerzeichen und Umlauten im Namen.
fn data_dir(name: &str) -> PathBuf {
    let p = data().join(name);
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn ep(p: &Path) -> Endpoint {
    Endpoint {
        remote: None,
        path: p.display().to_string().replace('/', "\\"),
    }
}

fn job(name: &str, src: &Path, dst: &Path, mode: Mode) -> JobInput {
    JobInput {
        id: None,
        name: name.into(),
        source: ep(src),
        target: ep(dst),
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

fn events() -> (OnEvent, Receiver<RunEvent>) {
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let on: OnEvent = Arc::new(move |ev| {
        let _ = lock(&tx).send(ev);
    });
    (on, rx)
}

fn finished(rx: &Receiver<RunEvent>, secs: u64) -> RunRecord {
    loop {
        match rx
            .recv_timeout(Duration::from_secs(secs))
            .expect("kein Ende")
        {
            RunEvent::Finished { record } => return record,
            _ => continue,
        }
    }
}

/// Alle Dateien relativ unter `dir` mit Inhalt, sortiert.
fn listing(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                let rel = p.strip_prefix(base).unwrap().display().to_string();
                out.push((rel, std::fs::read(&p).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

fn write(dir: &Path, rel: &str, content: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, content).unwrap();
}

/// Anzahl laufender rclone.exe, deren Pfad unter `root` liegt.
fn rclone_processes(root: &Path) -> usize {
    let script = format!(
        "@(Get-Process rclone -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -like '{}*' }}).Count",
        root.display().to_string().replace('/', "\\")
    );
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
}

/// Bricht bei Panik laufende Laeufe ab und beendet rclone.exe unter dem Testordner.
struct CancelGuard(Arc<AppState>);

impl Drop for CancelGuard {
    fn drop(&mut self) {
        for (run_id, _) in self.0.runner.running() {
            self.0.runner.cancel(&run_id);
        }
        let script = format!(
            "Get-Process rclone -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -like '{}*' }} | Stop-Process -Force",
            self.0.paths.root.display().to_string().replace('/', "\\")
        );
        let _ = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &script])
            .output();
    }
}

/// Nimmt das Schreibverbot beim Verlassen zurueck, auch bei Panik, und prueft die ACL.
struct DenyGuard(String);

impl Drop for DenyGuard {
    fn drop(&mut self) {
        let out = std::process::Command::new("icacls")
            .args([&self.0, "/remove:d", "*S-1-1-0"])
            .output()
            .unwrap();
        let acl = std::process::Command::new("icacls")
            .arg(&self.0)
            .output()
            .unwrap();
        let acl = String::from_utf8_lossy(&acl.stdout).to_string();
        let ok = out.status.success() && !acl.contains("(DENY)");
        if !std::thread::panicking() {
            assert!(ok, "Deny nicht entfernt: {acl}");
        } else if !ok {
            eprintln!("WARNUNG: Deny auf {} nicht entfernt", self.0);
        }
    }
}

fn sync_flow(src: &Path, dst: &Path) {
    let e = app_with_vault();
    write(src, "Bericht Jänner.txt", "eins");
    write(src, "Übersicht/Größe äöü.txt", "zwei");
    write(src, "Übersicht/tief/Datei mit Leerzeichen.txt", "drei");
    write(dst, "Altlast Ärger.txt", "muss weg");
    let jid = save_job_impl(&e.s, job("Abnahme Sync", src, dst, Mode::Sync)).unwrap();

    // Ohne Freigabe kein echter Lauf.
    let (on, rx) = events();
    assert_eq!(
        start_run_impl(&e.s, jid, false, on.clone())
            .unwrap_err()
            .key,
        "run.needs_dryrun"
    );

    let run = start_run_impl(&e.s, jid, true, on.clone()).unwrap();
    let dry = finished(&rx, 60);
    assert_eq!(dry.outcome, Outcome::Ok, "{dry:?}");
    assert!(dry.dry_run);
    let report = dryrun_report_impl(&e.s, run.clone()).unwrap();
    println!("Probelauf-Bericht: {report:?}");
    assert_eq!(report.transfer_count, 3, "{report:?}");
    assert_eq!(report.delete_count, 1, "{report:?}");
    assert!(report
        .deletes
        .iter()
        .any(|d| d.contains("Altlast Ärger.txt")));
    assert_eq!(report.error_count, 0);
    // Probelauf hat nichts veraendert.
    assert!(dst.join("Altlast Ärger.txt").exists());
    assert!(!dst.join("Bericht Jänner.txt").exists());

    approve_impl(&e.s, jid, run, false).unwrap();
    start_run_impl(&e.s, jid, false, on).unwrap();
    let real = finished(&rx, 60);
    assert_eq!(real.outcome, Outcome::Ok, "{real:?}");
    assert!(!real.dry_run);
    assert_eq!(real.errors, 0);

    assert_eq!(
        listing(src),
        listing(dst),
        "Ziel entspricht nicht der Quelle"
    );
    let hist = history_impl(&e.s, jid, 10).unwrap();
    assert_eq!(hist.len(), 2);
    let log = e.s.paths.root.join(&real.log);
    assert!(log.is_file(), "Log fehlt: {}", log.display());
    assert!(std::fs::metadata(&log).unwrap().len() > 0);
    assert!(open_log_impl(&e.s, real.log.clone()).is_ok());
    println!(
        "Sync ok: {} Dateien, {} Bytes, {} geloescht, Log {}",
        real.files,
        real.bytes,
        real.deleted,
        log.display()
    );
    assert_eq!(real.files, 3, "{real:?}");
    assert_eq!(real.bytes, 12, "{real:?}");
    assert_eq!(real.deleted, 1, "{real:?}");
    // Wiederholung: Quelle geaendert macht die Freigabe nicht ungueltig, Job ohne Aenderung bleibt frei.
    assert!(get_state_impl(&e.s).unwrap().jobs[0].fingerprint_ok);

    // Die Konfiguration enthaelt kein Klartext-Passwort.
    let json = std::fs::read_to_string(&e.s.paths.config).unwrap();
    assert!(!json.contains(MASTER));
}

#[test]
#[ignore]
fn acceptance_local_to_local_sync_with_dryrun() {
    let src = data_dir("Quelle Müller");
    let dst = data_dir("Ziel Größe");
    sync_flow(&src, &dst);
}

#[test]
#[ignore]
fn acceptance_local_to_unc() {
    // Der Ordner als Freigabe des Laufwerks: C:\x wird \\localhost\C$\x
    let here = data_dir("Freigabe").display().to_string().replace('/', "\\");
    let unc_root = PathBuf::from(format!(r"\\localhost\{}", here.replacen(':', "$", 1)));
    if std::fs::metadata(&unc_root).is_err() {
        panic!("UNC-Freigabe nicht erreichbar: {}", unc_root.display());
    }
    let src = data_dir("Quelle UNC Müller");
    let dst = unc_root.join("unc-target");
    let _ = std::fs::remove_dir_all(&dst);
    std::fs::create_dir_all(&dst).unwrap();
    sync_flow(&src, &dst);
    println!("UNC ok: Ziel {}", dst.display());
}

#[test]
#[ignore]
fn acceptance_cancel_leaves_no_rclone() {
    let e = app_with_vault();
    let _guard = CancelGuard(e.s.clone());
    let src = data_dir("Quelle Abbruch");
    let dst = data_dir("Ziel Abbruch");
    std::fs::write(src.join("gross.bin"), vec![7u8; 400_000]).unwrap();
    let mut input = job("Abbruch", &src, &dst, Mode::Copy);
    input
        .flags
        .insert("bwlimit".into(), FlagValue::Text("1k".into()));
    let jid = save_job_impl(&e.s, input).unwrap();
    let (on, rx) = events();
    let run = start_run_impl(&e.s, jid, false, on).unwrap();
    // Warten, bis rclone wirklich laeuft.
    let mut tries = 0;
    while rclone_processes(&e.s.paths.root) == 0 {
        tries += 1;
        assert!(tries < 40, "rclone startete nicht");
        std::thread::sleep(Duration::from_millis(250));
    }
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(rclone_processes(&e.s.paths.root), 1);
    cancel_run_impl(&e.s, run).unwrap();
    let rec = finished(&rx, 30);
    assert_eq!(rec.outcome, Outcome::Cancelled, "{rec:?}");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        rclone_processes(&e.s.paths.root),
        0,
        "rclone.exe blieb uebrig"
    );
    assert!(e.s.runner.running().is_empty());
}

#[test]
#[ignore]
fn acceptance_remote_change_revokes_approval() {
    let e = app_with_vault();
    let mk = |host: &str| RemoteInput {
        id: None,
        name: "Testserver".into(),
        backend: "sftp".into(),
        fields: [("host", host), ("user", "anna")]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        secrets: [("pass".to_string(), Some(SFTP_PASS.to_string()))].into(),
        host_key: Some(KEY_LINE.into()),
        token_ref: None,
        key_ref: None,
    };
    let rid = save_remote_impl(&e.s, mk("host1.invalid")).unwrap();
    let src = data_dir("Quelle Remote");
    let mut input = job("Remote Job", &src, &src, Mode::Sync);
    input.target = Endpoint {
        remote: Some(rid),
        path: "/daten".into(),
    };
    save_job_impl(&e.s, input).unwrap();
    let fp_ok = |e: &Env| get_state_impl(&e.s).unwrap().jobs[0].fingerprint_ok;
    assert!(!fp_ok(&e));
    // Freigabe direkt setzen, der Job wird nie ausgefuehrt (Host existiert nicht).
    let (fp, vault) = {
        let cfg = lock(&e.s.config).clone();
        let v = e.s.vault().unwrap();
        (
            syncject_core::command::fingerprint(&cfg.jobs[0], &cfg.remotes, &v).unwrap(),
            v,
        )
    };
    let _ = vault;
    e.s.update(|cfg| {
        cfg.jobs[0].approved = Some(fp);
        Ok(())
    })
    .unwrap();
    assert!(fp_ok(&e));
    let mut changed = mk("host2.invalid");
    changed.id = Some(rid);
    changed.secrets = [("pass".to_string(), None)].into();
    save_remote_impl(&e.s, changed).unwrap();
    assert!(!fp_ok(&e), "Freigabe blieb nach Host-Wechsel bestehen");

    // Kein Klartext-Passwort in syncject.json.
    let json = std::fs::read_to_string(&e.s.paths.config).unwrap();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    let pass = &v["remotes"][0]["secrets"]["pass"];
    assert!(
        pass["nonce"].as_str().is_some_and(|s| !s.is_empty())
            && pass["data"].as_str().is_some_and(|s| !s.is_empty()),
        "pass nicht versiegelt gespeichert: {pass}"
    );
    assert!(!json.contains(SFTP_PASS), "SFTP-Passwort im Klartext");
    assert!(!json.contains(MASTER));
    let state = serde_json::to_string(&get_state_impl(&e.s).unwrap()).unwrap();
    assert!(!state.contains(SFTP_PASS));
    println!(
        "syncject.json ohne Klartext-Passwoerter, {} Bytes",
        json.len()
    );
}

#[test]
#[ignore]
fn acceptance_broken_config_falls_back_to_bak() {
    let e = app_with_vault();
    let src = data_dir("Quelle Bak");
    let dst = data_dir("Ziel Bak");
    save_job_impl(&e.s, job("Erster", &src, &dst, Mode::Copy)).unwrap();
    save_job_impl(&e.s, job("Zweiter", &src, &dst, Mode::Copy)).unwrap();
    let root = e.s.paths.root.clone();
    assert!(
        e.s.paths.config.with_extension("json.bak").exists()
            || root.join("syncject.json.bak").exists()
    );
    std::fs::write(&e.s.paths.config, "{kaputt").unwrap();
    // Neuer Prozess: frischer AppState auf demselben Ordner.
    let s2 = Arc::new(AppState::new(AppPaths::at(&root)));
    let info = startup_impl(&s2).unwrap();
    println!("from_backup: {:?}", info.from_backup);
    assert!(info.from_backup.is_some());
    unlock_impl(&s2, MASTER.into()).unwrap();
    let jobs = get_state_impl(&s2).unwrap().jobs;
    println!(
        "Jobs aus .bak: {:?}",
        jobs.iter().map(|j| j.name.clone()).collect::<Vec<_>>()
    );
    assert_eq!(jobs.len(), 1, "Stand der .bak erwartet");
    assert_eq!(jobs[0].name, "Erster");
    let broken: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("syncject.json.broken-")
        })
        .collect();
    assert_eq!(broken.len(), 1, "kaputte Datei nicht beiseitegelegt");
    assert_eq!(
        std::fs::read_to_string(broken[0].path()).unwrap(),
        "{kaputt"
    );
}

#[test]
#[ignore]
fn acceptance_not_writable_root_reports_startup_error() {
    let base = data_dir("Schreibschutz");
    let root = base.join("app");
    std::fs::create_dir_all(&root).unwrap();
    let win = root.display().to_string().replace('/', "\\");
    let deny = std::process::Command::new("icacls")
        .args([&win, "/deny", "*S-1-1-0:(OI)(CI)(WD,AD,W)"])
        .output()
        .unwrap();
    assert!(
        deny.status.success(),
        "icacls deny: {}",
        String::from_utf8_lossy(&deny.stdout)
    );
    let guard = DenyGuard(win.clone());
    let s = AppState::new(AppPaths::at(&root));
    let res = startup_impl(&s);
    drop(guard);
    let err = res.unwrap_err();
    println!("Schreibschutz: {} {:?}", err.key, err);
    assert_eq!(err.key, "startup.not_writable");
}

#[test]
#[ignore]
fn acceptance_fingerprint_flip_on_job_change_is_visible() {
    // Kontrolle, dass eine Aenderung am Job selbst die Freigabe ebenfalls entzieht.
    let e = app_with_vault();
    let src = data_dir("Quelle FP");
    let dst = data_dir("Ziel FP");
    write(&src, "a.txt", "a");
    let jid = save_job_impl(&e.s, job("FP", &src, &dst, Mode::Sync)).unwrap();
    let (on, rx) = events();
    let run = start_run_impl(&e.s, jid, true, on).unwrap();
    let _ = finished(&rx, 60);
    approve_impl(&e.s, jid, run, false).unwrap();
    assert!(get_state_impl(&e.s).unwrap().jobs[0].fingerprint_ok);
    let mut changed = job("FP", &src, &dst, Mode::Sync);
    changed.id = Some(jid);
    changed
        .flags
        .insert("max-delete".into(), FlagValue::Text("5".into()));
    save_job_impl(&e.s, changed).unwrap();
    assert!(!get_state_impl(&e.s).unwrap().jobs[0].fingerprint_ok);
}

/// Wartet bis `secs` auf einen Verlaufseintrag des Jobs.
fn wait_record(s: &AppState, job_id: u32, secs: u64) -> RunRecord {
    let until = std::time::Instant::now() + Duration::from_secs(secs);
    loop {
        if let Some(r) = syncject_core::history::for_job(&s.paths.history, job_id, 1)
            .unwrap()
            .into_iter()
            .next()
        {
            return r;
        }
        assert!(std::time::Instant::now() < until, "kein Verlaufseintrag fuer Job {job_id}");
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Echte Aufgabenplanung startet die gebaute `syncject.exe --run`: Copy laeuft, Sync ohne
/// Freigabe wird uebersprungen. Vorher `cargo build -p syncject-gui`.
#[test]
#[ignore]
fn acceptance_scheduled_run_via_task_scheduler() {
    use syncject_core::model::{Schedule, ScheduleKind};
    use syncject_core::runner::Trigger;
    use syncject_core::{machinekey, tasks};

    let test = std::env::current_exe().unwrap();
    let built = test.ancestors().map(|d| d.join("syncject.exe")).find(|p| p.exists()).expect("erst `cargo build -p syncject-gui`");
    let e = app_with_vault();
    let exe = e.s.paths.root.join("syncject.exe");
    std::fs::copy(&built, &exe).unwrap();

    let src = data_dir("Zeitplan Quelle Müller");
    let dst = data_dir("Zeitplan Ziel Größe");
    std::fs::write(src.join("geplant ä.txt"), "von der Aufgabenplanung").unwrap();
    let sched = Schedule {
        enabled: true,
        kind: ScheduleKind::Daily,
        time: "03:17".into(),
        weekdays: vec![],
        every_minutes: 60,
        unattended: false,
        host: String::new(),
        host_label: String::new(),
    };
    let mut copy = job("Geplant Copy", &src, &dst, Mode::Copy);
    copy.schedule = Some(sched.clone());
    let copy_id = save_job_impl(&e.s, copy).unwrap();
    let mut sync = job("Geplant Sync", &src, &data_dir("Zeitplan Sync Ziel"), Mode::Sync);
    sync.schedule = Some(sched.clone());
    let sync_id = save_job_impl(&e.s, sync).unwrap();

    // save_job meldet mit der Test-exe an; fuer die Abnahme auf die echte exe umbiegen.
    let acc = machinekey::account().unwrap();
    let sid = acc.id.split_once('\\').unwrap().1.to_string();
    let mut names = Vec::new();
    for id in [copy_id, sync_id] {
        let name = tasks::task_name(&e.s.paths, &acc.user, id);
        tasks::register(&name, &tasks::task_xml(&sched, &exe, id, &sid), &acc.logon, None).unwrap();
        names.push(name);
    }
    let started = std::time::Instant::now();
    for n in &names {
        tasks::run_now(n).unwrap();
    }
    let c = wait_record(&e.s, copy_id, 90);
    let s = wait_record(&e.s, sync_id, 90);
    println!("geplante Laeufe fertig nach {:?}", started.elapsed());
    for n in &names {
        tasks::delete(n).unwrap();
    }
    assert_eq!(c.trigger, Trigger::Scheduled);
    assert_eq!(c.outcome, Outcome::Ok, "{c:?}");
    assert_eq!(
        std::fs::read_to_string(dst.join("geplant ä.txt")).unwrap(),
        "von der Aufgabenplanung"
    );
    assert_eq!(s.outcome, Outcome::Skipped);
    assert_eq!(s.reason.as_deref(), Some("schedule.skip.approval"));
    // Die App sieht den geplanten Lauf im Zustand.
    let v = get_state_impl(&e.s).unwrap();
    assert_eq!(v.jobs.iter().find(|j| j.id == copy_id).unwrap().last_run.as_ref().unwrap().run_id, c.run_id);
}
