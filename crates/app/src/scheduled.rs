//! Der geplante Lauf ohne Fenster: `syncject.exe --run <id>`, gestartet von der
//! Windows-Aufgabenplanung. Er liest `syncject.json` nur, nimmt nicht `syncject.lock`,
//! sondern die Sperre des Jobs, und schreibt nur Verlauf und Log.

use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

use chrono::Local;
use syncject_core::command::{fingerprint, plan_transfer, RunCtx};
use syncject_core::dryrun;
use syncject_core::error::CoreError;
use syncject_core::history;
use syncject_core::machinekey;
use syncject_core::meta::{self, BackendDef};
use syncject_core::model::Config;
use syncject_core::paths::AppPaths;
use syncject_core::runner::{new_run_dir, Outcome, RunEvent, RunRecord, Runner};
use syncject_core::schedule::skipped_record;
use syncject_core::store;
use syncject_core::vault::Vault;

use crate::commands::{require_host_key, uses_remote};
use crate::schedule_cmd::TaskApi;
use crate::i18n::{t, tf};
use crate::state::obscure;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Run,
    /// Grund als i18n-Schluessel `schedule.skip.*`.
    Skip(&'static str),
}

/// `--run <id>` aus den Argumenten. `None`: kein geplanter Lauf; `Err`: Id fehlt oder falsch.
pub fn run_arg(args: &[String]) -> Option<Result<u32, ()>> {
    if args.first().map(String::as_str) != Some("--run") {
        return None;
    }
    Some(args.get(1).and_then(|a| a.parse().ok()).ok_or(()))
}

/// Darf der geplante Lauf starten? Reihenfolge: Job, Zeitplan, Konto, OAuth, Schluessel,
/// Freigabe. `vault` ist der per DPAPI geoeffnete Tresor, falls das klappte.
pub fn decide(
    cfg: &Config,
    job_id: u32,
    account_id: &str,
    vault: Option<&Vault>,
    backends: &[BackendDef],
) -> Decision {
    let Some(job) = cfg.jobs.iter().find(|j| j.id == job_id) else {
        return Decision::Skip("schedule.skip.no_job");
    };
    let Some(schedule) = job.schedule.as_ref().filter(|s| s.enabled) else {
        return Decision::Skip("schedule.skip.no_schedule");
    };
    if schedule.host != account_id {
        return Decision::Skip("schedule.skip.other_host");
    }
    if !job.enabled {
        return Decision::Skip("schedule.skip.disabled");
    }
    let oauth = cfg
        .remotes
        .iter()
        .filter(|r| uses_remote(job, r.id))
        .any(|r| backends.iter().any(|b| b.name == r.backend && b.oauth));
    if oauth {
        return Decision::Skip("schedule.skip.oauth");
    }
    let Some(vault) = vault else {
        return Decision::Skip("schedule.skip.key");
    };
    match fingerprint(job, &cfg.remotes, vault) {
        Ok(fp) if dryrun::can_start(job, &fp, false) => Decision::Run,
        _ => Decision::Skip("schedule.skip.approval"),
    }
}

/// Liest die Konfiguration ohne zu schreiben. Ersetzt die App sie gerade, klappt es beim
/// naechsten Versuch; ist sie kaputt, gilt die Sicherung.
fn read_cfg(paths: &AppPaths) -> Result<Config, CoreError> {
    let mut last = None;
    for i in 0..3 {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(200));
        }
        match store::read_config(&paths.config) {
            Ok(c) => return Ok(c),
            Err(e) => last = Some(e),
        }
    }
    let err = last.expect("drei Versuche");
    // Nur eine kaputte Datei faellt auf die Sicherung zurueck; fehlt sie oder ist sie gesperrt,
    // liefe sonst womoeglich ein alter Stand.
    if err.key != "config.broken" {
        return Err(err);
    }
    store::read_config(&paths.config_bak).map_err(|_| err)
}

fn skip(paths: &AppPaths, job_id: u32, reason: &str, detail: Option<String>) -> RunRecord {
    let mut r = skipped_record(job_id, reason, Local::now());
    r.last_error = detail;
    let _ = history::append(&paths.history, &r);
    r
}

/// Gruende, bei denen die Aufgabe hier nichts mehr zu tun hat: sie meldet sich selbst ab.
const ORPHAN: [&str; 2] = ["schedule.skip.no_job", "schedule.skip.other_host"];

/// Fuehrt Job `job_id` als geplanten Lauf aus. 0 bei Erfolg, sonst 1. Uebersprungenes und
/// Fehler stehen im Verlauf und gehen an `notify(titel, text)`, ein gleicher Grund wie beim
/// letzten Mal nur einmal. Eine verwaiste Aufgabe (Job weg, Zeitplan auf einem anderen
/// Konto oder ohne Zeitplan) meldet sich ohne Hinweis ab.
pub fn run_job(paths: &AppPaths, job_id: u32, notify: &dyn Fn(&str, &str), tasks: &dyn TaskApi) -> i32 {
    let name_of = |cfg: &Config| {
        cfg.jobs
            .iter()
            .find(|j| j.id == job_id)
            .map_or_else(|| format!("Job {job_id}"), |j| j.name.clone())
    };
    let skipped = |cfg: Option<&Config>, reason: &str, detail: Option<String>| {
        let before = history::for_job(&paths.history, job_id, 1).ok().and_then(|v| v.into_iter().next());
        skip(paths, job_id, reason, detail);
        let repeat = before.is_some_and(|r| r.outcome == Outcome::Skipped && r.reason.as_deref() == Some(reason));
        // Ein abgeschalteter Job ist Absicht, kein Hinweis.
        if !repeat && reason != "schedule.skip.disabled" {
            let name = cfg.map_or_else(|| format!("Job {job_id}"), name_of);
            notify(&name, &skip_text(reason));
        }
        1
    };
    let cfg = match read_cfg(paths) {
        Ok(c) => c,
        Err(e) => return skipped(None, "schedule.skip.error", Some(e.key)),
    };
    crate::i18n::set(cfg.settings.lang.as_ref());
    let account = match machinekey::account() {
        Ok(a) => a,
        Err(e) => return skipped(Some(&cfg), "schedule.skip.error", Some(e.key)),
    };
    let backends = match meta::backends(paths) {
        Ok(b) => b,
        Err(e) => return skipped(Some(&cfg), "schedule.skip.error", Some(e.key)),
    };
    let vault = machinekey::vault_for(&cfg).ok();
    if let Decision::Skip(reason) = decide(&cfg, job_id, &account.id, vault.as_ref(), &backends) {
        let no_schedule = cfg
            .jobs
            .iter()
            .find(|j| j.id == job_id)
            .is_some_and(|j| j.schedule.is_none());
        if ORPHAN.contains(&reason) || no_schedule {
            skip(paths, job_id, reason, None);
            let _ = tasks.delete(&syncject_core::tasks::task_name(paths, &account.user, job_id));
            return 1;
        }
        return skipped(Some(&cfg), reason, None);
    }
    let vault = vault.expect("decide prueft den Schluessel");
    let job = cfg.jobs.iter().find(|j| j.id == job_id).expect("decide prueft den Job");
    let prepared = (|| {
        for r in cfg.remotes.iter().filter(|r| uses_remote(job, r.id)) {
            require_host_key(r)?;
        }
        let fp = fingerprint(job, &cfg.remotes, &vault)?;
        let obscure = |plain: &str| obscure(paths, plain);
        let ctx = RunCtx {
            paths,
            run_dir: new_run_dir(paths),
            dry_run: false,
            obscure: &obscure,
        };
        let plan = plan_transfer(job, &cfg.remotes, &backends, &vault, &ctx);
        if plan.is_err() {
            let _ = std::fs::remove_dir_all(&ctx.run_dir);
        }
        Ok::<_, CoreError>((fp, plan?))
    })();
    let (fp, plan) = match prepared {
        Ok(x) => x,
        Err(e) => return skipped(Some(&cfg), "schedule.skip.error", Some(e.key)),
    };
    let (tx, rx) = mpsc::channel();
    let on_event = Arc::new(move |ev: RunEvent| {
        if let RunEvent::Finished { record } = ev {
            let _ = tx.send(record);
        }
    });
    // OAuth-Remotes sind nicht planbar, es kommen keine Tokens.
    let on_token = Arc::new(|_: u32, _: String| {});
    let runner = Runner::scheduled(paths.clone());
    if let Err(e) = runner.start(job_id, false, fp, plan, on_event, on_token) {
        let reason = if e.key == "run.already_running" {
            "schedule.skip.running"
        } else {
            "schedule.skip.error"
        };
        return skipped(Some(&cfg), reason, Some(e.key));
    }
    let Ok(record) = rx.recv() else {
        return 1;
    };
    if record.outcome == Outcome::Ok {
        return 0;
    }
    let text = record
        .last_error
        .clone()
        .unwrap_or_else(|| format!("{} Fehler", record.errors));
    notify(&name_of(&cfg), &format!("Geplanter Lauf fehlgeschlagen: {text}"));
    1
}

/// Kurzer Hinweistext je Grund.
fn skip_text(reason: &str) -> String {
    let why = match reason {
        "schedule.skip.approval" => t("Freigabe fehlt, Probelauf nötig", "approval missing, dry run needed"),
        "schedule.skip.running" => t("läuft noch", "still running"),
        "schedule.skip.key" => t("Schlüssel fehlt, Job in Syncject neu speichern", "key missing, save the job again in Syncject"),
        "schedule.skip.other_host" => t("Zeitplan gehört zu einem anderen Rechner", "schedule belongs to another computer"),
        "schedule.skip.no_schedule" | "schedule.skip.no_job" => t("kein Zeitplan", "no schedule"),
        "schedule.skip.oauth" => t("Online-Dienst nicht planbar", "online service cannot be scheduled"),
        _ => t("Fehler, siehe Verlauf", "error, see history"),
    };
    tf("Geplanter Lauf übersprungen: {}", "Scheduled run skipped: {}", &[why])
}

/// Windows-Hinweis. Ohne eigene AppUserModelID erscheint er unter PowerShell; scheitert er,
/// bleibt der Verlauf.
pub fn notify(title: &str, body: &str) {
    use tauri_winrt_notification::Toast;
    let _ = Toast::new(Toast::POWERSHELL_APP_ID)
        .title(&format!("Syncject: {title}"))
        .text1(body)
        .show();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::tests::{copy_line, job_input, local, unlocked, unlocked_with, Env};
    use crate::commands::{save_job_impl, save_remote_impl, RemoteInput};
    use syncject_core::history;
    use syncject_core::machinekey;
    use syncject_core::model::{Mode, Schedule, ScheduleKind};
    use syncject_core::runner::{Outcome, Trigger};
    use serde_json::json;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    fn sched(host: &str) -> Schedule {
        Schedule {
            enabled: true,
            kind: ScheduleKind::Daily,
            time: "09:00".into(),
            weekdays: vec![],
            every_minutes: 60,
            unattended: false,
            host: host.into(),
            host_label: "PC\\anna".into(),
        }
    }

    fn me() -> String {
        machinekey::account().unwrap().id
    }

    /// Job mit Zeitplan fuer dieses Konto, Schluessel per DPAPI abgelegt.
    fn planned(e: &Env, mode: Mode) -> u32 {
        let id = save_job_impl(&e.s, job_input("Nacht", local("D:\\quelle"), mode)).unwrap();
        e.s.update(|cfg| {
            cfg.jobs.iter_mut().find(|j| j.id == id).unwrap().schedule = Some(sched(&me()));
            machinekey::store(cfg, &e.s.vault()?)
        })
        .unwrap();
        id
    }

    fn cfg(e: &Env) -> Config {
        syncject_core::store::read_config(&e.s.paths.config).unwrap()
    }

    fn decide_now(e: &Env, id: u32) -> Decision {
        let c = cfg(e);
        let v = machinekey::vault_for(&c).ok();
        let b = syncject_core::meta::backends(&e.s.paths).unwrap();
        decide(&c, id, &me(), v.as_ref(), &b)
    }

    #[test]
    fn decide_runs_copy_without_approval() {
        let e = unlocked();
        let id = planned(&e, Mode::Copy);
        assert_eq!(decide_now(&e, id), Decision::Run);
    }

    #[test]
    fn decide_skips_sync_without_approval() {
        let e = unlocked();
        let id = planned(&e, Mode::Sync);
        assert_eq!(decide_now(&e, id), Decision::Skip("schedule.skip.approval"));
    }

    #[test]
    fn decide_skips_missing_job_and_disabled() {
        let e = unlocked();
        let id = planned(&e, Mode::Copy);
        assert_eq!(decide_now(&e, 999), Decision::Skip("schedule.skip.no_job"));
        e.s.update(|cfg| {
            cfg.jobs[0].schedule.as_mut().unwrap().enabled = false;
            Ok(())
        })
        .unwrap();
        assert_eq!(decide_now(&e, id), Decision::Skip("schedule.skip.no_schedule"));
        e.s.update(|cfg| {
            cfg.jobs[0].schedule = None;
            Ok(())
        })
        .unwrap();
        assert_eq!(decide_now(&e, id), Decision::Skip("schedule.skip.no_schedule"));
    }

    #[test]
    fn decide_skips_other_host() {
        let e = unlocked();
        let id = planned(&e, Mode::Copy);
        e.s.update(|cfg| {
            cfg.jobs[0].schedule.as_mut().unwrap().host = "ANDERER\\S-1-5-21-9".into();
            Ok(())
        })
        .unwrap();
        assert_eq!(decide_now(&e, id), Decision::Skip("schedule.skip.other_host"));
    }

    #[test]
    fn decide_skips_missing_key() {
        let e = unlocked();
        let id = planned(&e, Mode::Copy);
        e.s.update(|cfg| {
            cfg.schedule.keys.clear();
            Ok(())
        })
        .unwrap();
        assert_eq!(decide_now(&e, id), Decision::Skip("schedule.skip.key"));
    }

    #[test]
    fn decide_skips_oauth_job() {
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
        let id = planned(&e, Mode::Copy);
        e.s.update(|cfg| {
            cfg.jobs[0].target.remote = Some(rid);
            Ok(())
        })
        .unwrap();
        assert_eq!(decide_now(&e, id), Decision::Skip("schedule.skip.oauth"));
    }

    fn notes() -> (Mutex<Vec<String>>, impl Fn(&Mutex<Vec<String>>, &str, &str)) {
        (Mutex::new(Vec::new()), |m: &Mutex<Vec<String>>, t: &str, b: &str| {
            m.lock().unwrap().push(format!("{t}: {b}"))
        })
    }

    #[test]
    fn run_writes_scheduled_record() {
        let e = unlocked_with(json!({"stderr_lines": [copy_line("a.txt")]}));
        let id = planned(&e, Mode::Copy);
        let (got, push) = notes();
        let code = run_job(&e.s.paths, id, &|t, b| push(&got, t, b), &*e.tasks);
        assert_eq!(code, 0);
        let rec = &history::for_job(&e.s.paths.history, id, 1).unwrap()[0];
        assert_eq!(rec.trigger, Trigger::Scheduled);
        assert_eq!(rec.outcome, Outcome::Ok);
        assert!(!rec.dry_run);
        assert!(got.lock().unwrap().is_empty(), "kein Hinweis bei Erfolg");
    }

    #[test]
    fn run_failed_notifies() {
        let e = unlocked_with(json!({"stderr_lines": [r#"{"level":"error","msg":"kaputt"}"#], "exit": 1}));
        let id = planned(&e, Mode::Copy);
        let (got, push) = notes();
        assert_eq!(run_job(&e.s.paths, id, &|t, b| push(&got, t, b), &*e.tasks), 1);
        let rec = &history::for_job(&e.s.paths.history, id, 1).unwrap()[0];
        assert_eq!(rec.outcome, Outcome::Failed);
        assert_eq!(got.lock().unwrap().len(), 1);
    }

    #[test]
    fn run_skips_disabled_job_without_notice() {
        let e = unlocked();
        let id = planned(&e, Mode::Copy);
        crate::commands::set_job_enabled_impl(&e.s, id, false).unwrap();
        assert_eq!(decide_now(&e, id), Decision::Skip("schedule.skip.disabled"));
        let (got, push) = notes();
        assert_eq!(run_job(&e.s.paths, id, &|t, b| push(&got, t, b), &*e.tasks), 1);
        let rec = &history::for_job(&e.s.paths.history, id, 1).unwrap()[0];
        assert_eq!(rec.outcome, Outcome::Skipped);
        assert_eq!(rec.reason.as_deref(), Some("schedule.skip.disabled"));
        assert!(got.lock().unwrap().is_empty(), "bewusst abgeschaltet: kein Hinweis");
        // Der Zeitplan bleibt, nach dem Aktivieren laeuft es wieder.
        assert!(cfg(&e).jobs.iter().find(|j| j.id == id).unwrap().schedule.is_some());
        crate::commands::set_job_enabled_impl(&e.s, id, true).unwrap();
        assert_eq!(decide_now(&e, id), Decision::Run);
    }

    #[test]
    fn run_skips_when_job_lock_held() {
        let e = unlocked();
        let id = planned(&e, Mode::Copy);
        let held = syncject_core::joblock::try_job(&e.s.paths, id).unwrap().unwrap();
        let (got, push) = notes();
        assert_eq!(run_job(&e.s.paths, id, &|t, b| push(&got, t, b), &*e.tasks), 1);
        let rec = &history::for_job(&e.s.paths.history, id, 1).unwrap()[0];
        assert_eq!(rec.outcome, Outcome::Skipped);
        assert_eq!(rec.reason.as_deref(), Some("schedule.skip.running"));
        assert_eq!(got.lock().unwrap().len(), 1);
        drop(held);
    }

    #[test]
    fn run_skips_sync_without_approval_with_record() {
        let e = unlocked();
        let id = planned(&e, Mode::Sync);
        let (got, push) = notes();
        assert_eq!(run_job(&e.s.paths, id, &|t, b| push(&got, t, b), &*e.tasks), 1);
        let rec = &history::for_job(&e.s.paths.history, id, 1).unwrap()[0];
        assert_eq!(rec.reason.as_deref(), Some("schedule.skip.approval"));
        assert_eq!(rec.trigger, Trigger::Scheduled);
    }

    fn my_task(e: &Env, id: u32) -> String {
        syncject_core::tasks::task_name(&e.s.paths, &machinekey::account().unwrap().user, id)
    }

    #[test]
    fn run_other_host_deletes_own_task_without_toast() {
        let e = unlocked();
        let id = planned(&e, Mode::Copy);
        e.s.update(|cfg| {
            cfg.jobs[0].schedule.as_mut().unwrap().host = "ANDERER\\S-1-5-21-9".into();
            Ok(())
        })
        .unwrap();
        let (got, push) = notes();
        run_job(&e.s.paths, id, &|t, b| push(&got, t, b), &*e.tasks);
        assert_eq!(e.tasks.calls(), vec![format!("delete {}", my_task(&e, id))]);
        assert!(got.lock().unwrap().is_empty());
        let rec = &history::for_job(&e.s.paths.history, id, 1).unwrap()[0];
        assert_eq!(rec.reason.as_deref(), Some("schedule.skip.other_host"));
    }

    #[test]
    fn run_deleted_job_deletes_own_task() {
        let e = unlocked();
        let (got, push) = notes();
        run_job(&e.s.paths, 999, &|t, b| push(&got, t, b), &*e.tasks);
        assert_eq!(e.tasks.calls(), vec![format!("delete {}", my_task(&e, 999))]);
        assert!(got.lock().unwrap().is_empty());
    }

    #[test]
    fn run_disabled_keeps_task() {
        let e = unlocked();
        let id = planned(&e, Mode::Copy);
        e.s.update(|cfg| {
            cfg.jobs[0].schedule.as_mut().unwrap().enabled = false;
            Ok(())
        })
        .unwrap();
        run_job(&e.s.paths, id, &|_, _| {}, &*e.tasks);
        assert!(e.tasks.calls().is_empty());
    }

    #[test]
    fn same_skip_toasts_only_once() {
        let e = unlocked();
        let id = planned(&e, Mode::Sync);
        let (got, push) = notes();
        run_job(&e.s.paths, id, &|t, b| push(&got, t, b), &*e.tasks);
        run_job(&e.s.paths, id, &|t, b| push(&got, t, b), &*e.tasks);
        assert_eq!(history::for_job(&e.s.paths.history, id, 10).unwrap().len(), 2);
        assert_eq!(got.lock().unwrap().len(), 1);
    }

    #[test]
    fn backup_only_when_config_broken() {
        let e = unlocked_with(json!({"stderr_lines": [copy_line("a.txt")]}));
        let id = planned(&e, Mode::Copy);
        let good = std::fs::read(&e.s.paths.config).unwrap();
        // kaputt: Sicherung gilt, der Lauf geht
        std::fs::write(&e.s.paths.config_bak, &good).unwrap();
        std::fs::write(&e.s.paths.config, "{kaputt").unwrap();
        assert_eq!(run_job(&e.s.paths, id, &|_, _| {}, &*e.tasks), 0);
        // fehlt: keine Sicherung, Eintrag "Fehler"
        std::fs::remove_file(&e.s.paths.config).unwrap();
        assert_eq!(run_job(&e.s.paths, id, &|_, _| {}, &*e.tasks), 1);
        let rec = &history::for_job(&e.s.paths.history, id, 1).unwrap()[0];
        assert_eq!(rec.reason.as_deref(), Some("schedule.skip.error"));
    }

    #[test]
    fn run_never_writes_config() {
        let e = unlocked();
        let id = planned(&e, Mode::Copy);
        let before = std::fs::read(&e.s.paths.config).unwrap();
        let mtime = std::fs::metadata(&e.s.paths.config).unwrap().modified().unwrap();
        run_job(&e.s.paths, id, &|_, _| {}, &*e.tasks);
        assert_eq!(std::fs::read(&e.s.paths.config).unwrap(), before);
        assert_eq!(std::fs::metadata(&e.s.paths.config).unwrap().modified().unwrap(), mtime);
        assert!(!e.s.paths.root.join("syncject.lock").exists());
    }

    #[test]
    fn run_args_parse() {
        assert_eq!(run_arg(&["--run".into(), "12".into()]), Some(Ok(12)));
        assert_eq!(run_arg(&["--run".into(), "x".into()]), Some(Err(())));
        assert_eq!(run_arg(&["--run".into()]), Some(Err(())));
        assert_eq!(run_arg(&[]), None);
        assert_eq!(run_arg(&["--update-sign".into()]), None);
    }
}
