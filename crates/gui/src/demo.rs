//! Beispieldaten für Fotos (`--screenshot`), in den Datentypen des Programms. Nur im Speicher.

use serde_json::json;
use syncject_app::commands::{self, JobView};
use syncject_app::explorer_cmd::{SideView, TransferInfo, TransferView};
use syncject_app::explorer_open::EditedView;
use syncject_app::schedule_cmd::ScheduleView;
use syncject_app::state::{lock, AppState};
use syncject_core::dryrun::DryRunReport;
use syncject_core::error::CoreError;
use syncject_core::explorer::Entry;
use syncject_core::model::{Config, Lang};
use syncject_core::runner::{LogLine, RunRecord, Stats};
use syncject_core::vault::Vault;

use crate::app::{App, Live};
use crate::dialogs::{Dialog, PasswordStep};
use crate::explorer::{Explorer, Question, Work};
use crate::gate::Gate;

/// Beispieltext in Deutsch oder Englisch, keine Oberfläche und deshalb nicht in `Language\`.
fn ex(de: &'static str, en: &'static str) -> &'static str {
    if syncject_app::i18n::lang() == Lang::De { de } else { en }
}

fn job(id: u32, name: &str, mode: &str, group: u32, src: (Option<u32>, &str), dst: (Option<u32>, &str), enabled: bool) -> serde_json::Value {
    json!({
        "id": id, "name": name, "mode": mode, "group": group, "enabled": enabled,
        "source": {"remote": src.0, "path": src.1}, "target": {"remote": dst.0, "path": dst.1},
        "flags": {"exclude": ["Thumbs.db", "~$*"], "transfers": "8", "max-delete": "50", "checksum": true}, "secretFlags": {}, "approved": null, "skipSystem": true
    })
}

/// Konfiguration und Tresor des Beispiels.
pub fn fill(core: &AppState) {
    let mut cfg: Config = serde_json::from_value(json!({
        "version": 1, "vault": null, "nextId": 20,
        "settings": {"view": "list", "logOpen": true, "window": null},
        "groups": [{"id": 1, "name": ex("Arbeitsplatz", "Workstation")}, {"id": 2, "name": "Server"}],
        "remotes": [
            {"id": 1, "name": "NAS", "backend": "smb", "fields": {"host": "nas.example", "user": "backup"}, "secrets": {}, "hostKey": null},
            {"id": 2, "name": "Webspace", "backend": "webdav", "fields": {"url": "https://cloud.example/dav", "user": "web", "vendor": "nextcloud"}, "secrets": {}, "hostKey": null},
            {"id": 3, "name": "vm01", "backend": "sftp", "fields": {"host": "vm01.example", "user": "root"}, "secrets": {}, "hostKey": "vm01.example ssh-ed25519 AAAA"}
        ],
        "jobs": [
            job(1, ex("Dokumente", "Documents"), "copy", 1, (None, r"C:\Users\admin\Documents"), (Some(1), ex("/backup/Dokumente", "/backup/documents")), true),
            job(2, ex("Projekte", "Projects"), "sync", 1, (None, ex(r"D:\Projekte", r"D:\Projects")), (Some(1), ex("/backup/Projekte", "/backup/projects")), true),
            job(3, ex("Fotos", "Photos"), "copy", 1, (None, ex(r"E:\Fotos", r"E:\Photos")), (Some(2), ex("/fotos", "/photos")), true),
            job(4, "vm01 /srv", "sync", 2, (Some(3), "/srv"), (None, r"D:\Backup\vm01"), true),
            job(6, ex("Webseite", "Website"), "sync", 2, (Some(2), "/htdocs"), (Some(1), "/backup/www"), true),
            job(5, ex("Altes Archiv", "Old archive"), "copy", 2, (None, ex(r"F:\Archiv", r"F:\Archive")), (Some(1), ex("/archiv", "/archive")), false)
        ]
    }))
    .expect("Beispielkonfiguration");
    let (vault, header) = Vault::create("beispiel");
    cfg.remotes.iter_mut().for_each(|r| {
        r.secrets.insert("pass".into(), vault.seal("beispiel"));
    });
    cfg.vault = Some(header);
    *lock(&core.config) = cfg;
    *lock(&core.vault) = Some(vault);
}

fn run(id: u32, day: &str, dry: bool, outcome: &str, files: u64, mb: u64, errors: u64) -> RunRecord {
    serde_json::from_value(json!({
        "runId": format!("{id}-{day}"), "jobId": id, "started": format!("2026-12-{day}:00+01:00"), "ended": format!("2026-12-{day}:48+01:00"),
        "dryRun": dry, "outcome": outcome, "files": files, "bytes": mb << 20, "deleted": files / 40, "errors": errors,
        "lastError": null, "log": "history/beispiel.log", "fingerprint": "", "trigger": if dry { "manual" } else { "scheduled" }
    }))
    .expect("Beispiellauf")
}

fn plan(kind: &str, time: &str, days: &[u8], next: &str, problem: Option<&str>) -> ScheduleView {
    let schedule = serde_json::from_value(json!({"enabled": true, "kind": kind, "time": time, "weekdays": days, "host": "PC", "hostLabel": "PC"})).expect("Beispielplan");
    ScheduleView { schedule, here: true, next_run: (!next.is_empty()).then(|| next.to_string()), problem: problem.map(str::to_string) }
}

fn entries(list: &[(&str, bool, i64, &str)]) -> Vec<Entry> {
    list.iter().map(|(n, d, s, m)| Entry { name: n.to_string(), is_dir: *d, size: *s, mod_time: format!("2026-12-{m}:00+01:00"), system: false }).collect()
}

/// Alles, was sonst aus Läufen und vom Server käme.
pub fn show(app: &mut App) {
    app.state = commands::get_state_impl(&app.bg.core).expect("Beispiel");
    let set = |app: &mut App, id: u32, f: &dyn Fn(&mut JobView)| {
        if let Some(j) = app.state.jobs.iter_mut().find(|j| j.id == id) {
            f(j);
        }
    };
    set(app, 1, &|j| (j.last_run, j.schedule) = (Some(run(1, "22T22:00", false, "ok", 64, 38, 0)), Some(plan("daily", "22:00", &[], "2026-12-23T22:00:00+01:00", None))));
    set(app, 2, &|j| (j.last_run, j.schedule, j.fingerprint_ok) = (Some(run(2, "22T22:15", false, "ok", 412, 700, 0)), Some(plan("weekly", "22:15", &[1, 2, 3, 4, 5], "2026-12-23T22:15:00+01:00", None)), true));
    set(app, 3, &|j| j.last_run = Some(run(3, "21T19:00", false, "ok", 230, 1840, 0)));
    set(app, 4, &|j| (j.last_run, j.schedule, j.fingerprint_ok) = (Some(run(4, "20T03:00", false, "ok", 1290, 5200, 0)), Some(plan("weekly", "03:00", &[7], "2026-12-27T03:00:00+01:00", None)), true));
    set(app, 6, &|j| (j.last_run, j.schedule) = (Some(run(6, "22T23:30", false, "failed", 0, 0, 1)), Some(plan("daily", "23:30", &[], "", Some("schedule.p.approval")))));
    app.history = vec![
        run(2, "22T22:15", false, "ok", 412, 700, 0),
        run(2, "22T12:40", true, "ok", 37, 12, 0),
        run(2, "21T22:15", false, "ok", 128, 202, 0),
        run(2, "20T22:15", false, "failed", 3, 1, 2),
        run(2, "19T22:15", false, "ok", 96, 94, 0),
        run(2, "18T22:15", false, "cancelled", 41, 30, 0),
    ];
    (app.selected, app.remote) = (Some(2), Some(1));
    app.state.running = vec![("lauf".into(), 2)];
    let line = |level: &str, time: &str, msg: &str, object: &str, size: u64| -> LogLine { serde_json::from_value(json!({"level": level, "msg": msg, "object": object, "size": size, "time": format!("2026-12-23T{time}+01:00")})).expect("Beispielzeile") };
    let lines = [
        line("info", "21:52:03", "Copied (new)", ex("Kunde-Nord/Angebot-2612.docx", "Client-North/Offer-2612.docx"), 184_320),
        line("info", "21:52:03", "Copied (replaced existing)", ex("Kunde-Nord/Kalkulation.xlsx", "Client-North/Calculation.xlsx"), 96_256),
        line("info", "21:52:04", "Copied (replaced existing)", "Budget 2027.xlsx", 180_224),
        line("info", "21:52:06", "Copied (new)", ex("Praesentation/Messe-Film.mp4", "Presentation/Fair-film.mp4"), 218_103_808),
        line("error", "21:52:07", "Failed to copy: file is locked", ex("Kunde-Sued/~$Entwurf.docx", "Client-South/~$Draft.docx"), 0),
        line("info", "21:52:09", "Copied (new)", ex("Vorlagen/Brief.dotx", "Templates/Letter.dotx"), 48_128),
        line("info", "21:52:10", "Deleted", ex("Vorlagen/Brief-alt.dotx", "Templates/Letter-old.dotx"), 0),
    ];
    let stats = Stats { bytes: 475 << 20, total_bytes: 754 << 20, transfers: 238, total_transfers: 377, checks: 5120, deletes: 0, errors: 0, speed: 52_428_800.0, eta: Some(6) };
    app.live.insert(2, Live { run_id: "lauf".into(), stats: Some(stats), total: lines.len(), lines: lines.into(), done: false });
    let side = |remote: Option<u32>, name: &str| SideView { remote, name: name.into(), reason: None };
    let left = entries(&[
        (ex("Kunde-Nord", "Client-North"), true, -1, "23T16:40"),
        (ex("Kunde-Sued", "Client-South"), true, -1, "19T09:03"),
        (ex("Praesentation", "Presentation"), true, -1, "22T11:20"),
        (ex("Vorlagen", "Templates"), true, -1, "12T08:30"),
        ("Budget 2027.xlsx", false, 184_320, "23T17:02"),
        (ex("Notizen.txt", "Notes.txt"), false, 2_150, "23T08:45"),
        (ex("Praesentation.pptx", "Presentation.pptx"), false, 9_437_184, "20T14:20"),
        (ex("Vertrag.pdf", "Contract.pdf"), false, 412_672, "14T11:11"),
    ]);
    let right = entries(&[
        (ex("Kunde-Nord", "Client-North"), true, -1, "22T22:15"),
        (ex("Kunde-Sued", "Client-South"), true, -1, "19T22:15"),
        (ex("Vorlagen", "Templates"), true, -1, "12T22:15"),
        ("Budget 2027.xlsx", false, 180_224, "22T22:15"),
        (ex("Praesentation.pptx", "Presentation.pptx"), false, 9_437_184, "20T22:15"),
        (ex("Vertrag.pdf", "Contract.pdf"), false, 412_672, "14T22:15"),
    ]);
    let info = TransferInfo { kind: "copy".into(), count: 3, first: ex("Praesentation", "Presentation").into(), to_remote: Some(1), to_path: ex("/backup/Projekte", "/backup/projects").into() };
    let moving = TransferView { id: "1".into(), info, done: false, bytes: 61 << 20, total_bytes: 210 << 20, speed: 31e6, errors: vec![] };
    let sides = vec![side(None, ""), side(Some(1), "NAS"), side(Some(2), "Webspace"), side(Some(3), "vm01")];
    app.explorer = Explorer::example(sides, [((None, ex(r"D:\Projekte", r"D:\Projects").into()), left), ((Some(1), ex("/backup/Projekte", "/backup/projects").into()), right)], &["Budget 2027.xlsx", ex("Notizen.txt", "Notes.txt")], vec![moving]);
}

fn report() -> DryRunReport {
    let list = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    DryRunReport {
        transfer_count: 37,
        delete_count: 4,
        error_count: 0,
        transfers: list(&[ex("Kunde-Nord/Angebot-2612.docx", "Client-North/Offer-2612.docx"), ex("Kunde-Nord/Kalkulation.xlsx", "Client-North/Calculation.xlsx"), "Budget 2027.xlsx", ex("Notizen.txt", "Notes.txt"), ex("Vorlagen/Brief.dotx", "Templates/Letter.dotx"), ex("Kunde-Sued/Protokoll-2612.pdf", "Client-South/Minutes-2612.pdf"), ex("Praesentation/Messe-Film.mp4", "Presentation/Fair-film.mp4"), ex("Praesentation/Texte.docx", "Presentation/Texts.docx"), ex("Vorlagen/Rechnung.xltx", "Templates/Invoice.xltx")]),
        deletes: list(&[ex("Kunde-Sued/Entwurf-alt.docx", "Client-South/Draft-old.docx"), ex("Kunde-Sued/~$Entwurf.docx", "Client-South/~$Draft.docx"), ex("Vorlagen/Brief-alt.dotx", "Templates/Letter-old.dotx"), "temp/export.csv"]),
        errors: vec![],
        deletes_suppressed: false,
    }
}

/// `--dialog <name>`
pub fn dialog(app: &mut App, name: &str) {
    // "job:4" öffnet gleich den vierten Reiter
    let (name, tab) = name.split_once(':').map_or((name, 0), |(n, t)| (n, t.parse().unwrap_or(0)));
    match name {
        "job" => app.edit_job(2),
        "jobneu" => app.new_job(None),
        "remote" => app.edit_remote(3),
        "remoteneu" => app.new_remote(),
        "bericht" => {
            if let Some(j) = app.state.jobs.iter_mut().find(|j| j.id == 2) {
                j.fingerprint_ok = false;
            }
            app.show_report(run(2, "23T21:50", true, "ok", 37, 12, 0), report());
        }
        "gruppe" => app.dialog = Some(Dialog::group(None)),
        "einrichten" => app.dialog = Some(Dialog::password(PasswordStep::Set)),
        "aendern" => app.dialog = Some(Dialog::password(PasswordStep::Change)),
        "entfernen" => app.dialog = Some(Dialog::password(PasswordStep::Remove)),
        "rclone" => {
            app.rclone = Some(Err(CoreError::new("rclone.missing").arg("path", r"D:\Syncject\rclone.exe")));
            app.dialog = Some(Dialog::Rclone(if tab == 1 { crate::rclone::Get::example() } else { Default::default() }));
        }
        "ausgeblendet" => app.dialog = Some(Dialog::hidden(&app.settings.core.explorer.clone())),
        "update" => app.open_update(),
        "konflikt" => {
            let items = vec![("Budget 2027.xlsx".to_string(), false)];
            let work = Work::Transfer { from: (None, ex(r"D:\Projekte", r"D:\Projects").into()), to: (Some(1), ex("/backup/Projekte", "/backup/projects").into()), items, mv: false };
            app.dialog = Some(Dialog::Files(Question::Conflict { work, names: vec!["Budget 2027.xlsx".into()] }));
        }
        "loeschen" => app.delete_job(3),
        "geaendert" => app.edited = vec![EditedView { id: "1".into(), remote: Some(1), path: ex("/backup/Projekte", "/backup/projects").into(), name: "Budget 2027.xlsx".into() }],
        "fremd" => app.gate = Some(Gate::foreign()),
        "entsperren" => app.gate = Some(Gate::unlock()),
        "fehler" => app.error(&CoreError::new("vault.wrong_password")),
        _ => {}
    }
    match &mut app.dialog {
        Some(Dialog::Job(f)) => f.tab = tab,
        Some(Dialog::Remote(f)) => {
            f.tab = tab;
            if tab == 9 {
                (f.tab, f.backend) = (0, Some("s3".into()));
            }
        }
        _ => {}
    }
}
