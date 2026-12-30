//! Job anlegen und bearbeiten: sechs Reiter, darin auch jede Option von rclone und der fertige Befehl.

use std::collections::BTreeMap;

use egui::{vec2, Color32, RichText, TextEdit, Ui};
use syncject_app::i18n::{t, tf};
use frameject::look::Art;
use frameject::{dialog, theme, ui};
use syncject_app::commands::{self, JobInput, JobView};
use syncject_core::error::CoreError;
use syncject_core::meta::{OptionDef, OptionKind};
use syncject_core::model::{Endpoint, FlagValue, Mode, Schedule, ScheduleKind};

use crate::app::App;
use crate::dialogs::{self, Dialog, Folders};
use crate::format;
use crate::options::{self, lines, Opts};
use crate::texts;

/// Optionen, die eigene Felder haben und deshalb nicht unter "Alle Optionen" stehen.
pub const HANDMADE: [&str; 11] = ["max-delete", "exclude", "include", "max-depth", "transfers", "checkers", "timeout", "contimeout", "bwlimit", "no-traverse", "fast-list"];

const WIDTH: f32 = 640.0;
const HEIGHT: f32 = 330.0;

/// Die Felder, die Syncject selbst abfragt, als Text wie im Formular.
#[derive(Clone, Default)]
struct Hand {
    max_delete: String,
    exclude: String,
    include: String,
    subfolders: bool,
    /// Eine andere Tiefe als 1 (von Hand eingetragen) bleibt erhalten
    max_depth: String,
    transfers: String,
    checkers: String,
    timeout: String,
    contimeout: String,
    bwlimit: String,
    no_traverse: bool,
    fast_list: bool,
}

fn text(f: &BTreeMap<String, FlagValue>, name: &str) -> String {
    match f.get(name) {
        Some(FlagValue::Text(s)) => s.clone(),
        Some(FlagValue::List(l)) => l.join("\n"),
        _ => String::new(),
    }
}

/// "30s" wird "30"; was keine reine Sekundenzahl ist, bleibt wie es ist.
fn seconds(s: String) -> String {
    match s.strip_suffix('s') {
        Some(n) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => n.into(),
        _ => s,
    }
}

impl Hand {
    fn new(f: &BTreeMap<String, FlagValue>) -> Hand {
        let depth = text(f, "max-depth");
        Hand {
            max_delete: text(f, "max-delete"),
            exclude: text(f, "exclude"),
            include: text(f, "include"),
            subfolders: depth != "1",
            max_depth: if depth == "1" { String::new() } else { depth },
            transfers: text(f, "transfers"),
            checkers: text(f, "checkers"),
            timeout: seconds(text(f, "timeout")),
            contimeout: seconds(text(f, "contimeout")),
            bwlimit: text(f, "bwlimit"),
            no_traverse: f.get("no-traverse") == Some(&FlagValue::Bool(true)),
            fast_list: f.get("fast-list") == Some(&FlagValue::Bool(true)),
        }
    }

    fn flags(&self) -> BTreeMap<String, FlagValue> {
        let mut out = BTreeMap::new();
        let mut put = |name: &str, v: &str| {
            if !v.trim().is_empty() {
                out.insert(name.to_string(), FlagValue::Text(v.trim().into()));
            }
        };
        let secs = |v: &str| if options::check(OptionKind::Int, v).is_none() && !v.trim().is_empty() { format!("{}s", v.trim()) } else { v.into() };
        put("max-delete", &self.max_delete);
        put("max-depth", if self.subfolders { &self.max_depth } else { "1" });
        put("transfers", &self.transfers);
        put("checkers", &self.checkers);
        put("timeout", &secs(&self.timeout));
        put("contimeout", &secs(&self.contimeout));
        put("bwlimit", &self.bwlimit);
        for (name, v) in [("exclude", &self.exclude), ("include", &self.include)] {
            let l = lines(v);
            if !l.is_empty() {
                out.insert(name.into(), FlagValue::List(l));
            }
        }
        for (name, on) in [("no-traverse", self.no_traverse), ("fast-list", self.fast_list)] {
            if on {
                out.insert(name.into(), FlagValue::Bool(true));
            }
        }
        out
    }

    /// Erstes Feld mit einem falschen Wert: Reiter und Text.
    fn error(&self) -> Option<(usize, String)> {
        let secs = |v: &str| if options::check(OptionKind::Int, v).is_none() { None } else { options::check(OptionKind::Duration, v) };
        [
            (0, t("Höchstens löschen", "Delete at most"), options::check(OptionKind::Int, &self.max_delete)),
            (3, t("Übertragungen", "Transfers"), options::check(OptionKind::Int, &self.transfers)),
            (3, t("Prüfungen", "Checks"), options::check(OptionKind::Int, &self.checkers)),
            (3, t("Zeitlimit", "Timeout"), secs(&self.timeout)),
            (3, t("Zeitlimit beim Verbinden", "Connect timeout"), secs(&self.contimeout)),
        ]
        .into_iter()
        .find_map(|(tab, name, e)| e.map(|e| (tab, format!("{name}: {e}"))))
    }
}

/// Zeitplan als Text wie in den Feldern.
#[derive(Clone, PartialEq)]
struct Plan {
    on: bool,
    enabled: bool,
    kind: ScheduleKind,
    time: String,
    days: [bool; 7],
    every: String,
    hours: bool,
    unattended: bool,
}

impl Plan {
    fn new(s: Option<&Schedule>) -> Plan {
        let work = [true, true, true, true, true, false, false];
        let Some(s) = s else {
            return Plan { on: false, enabled: true, kind: ScheduleKind::Daily, time: "22:00".into(), days: work, every: "1".into(), hours: true, unattended: false };
        };
        let hours = s.every_minutes > 0 && s.every_minutes.is_multiple_of(60);
        Plan {
            on: true,
            enabled: s.enabled,
            kind: s.kind,
            time: if s.time.is_empty() { "22:00".into() } else { s.time.clone() },
            days: if s.kind == ScheduleKind::Weekly { std::array::from_fn(|i| s.weekdays.contains(&(i as u8 + 1))) } else { work },
            every: if hours { s.every_minutes / 60 } else if s.every_minutes == 0 { 60 } else { s.every_minutes }.to_string(),
            hours,
            unattended: s.unattended,
        }
    }

    /// `None`: kein Zeitplan. Konto und Rechner trägt die Programmschicht ein.
    fn schedule(&self) -> Option<Schedule> {
        let n: u32 = self.every.trim().parse().unwrap_or(0);
        self.on.then(|| Schedule {
            enabled: self.enabled,
            kind: self.kind,
            time: self.time.trim().into(),
            weekdays: if self.kind == ScheduleKind::Weekly { (1..=7).filter(|d| self.days[*d as usize - 1]).collect() } else { vec![] },
            every_minutes: if self.hours { n.saturating_mul(60) } else { n },
            unattended: self.unattended,
            host: String::new(),
            host_label: String::new(),
        })
    }

    fn error(&self) -> Option<String> {
        syncject_core::schedule::validate(&self.schedule()?).err().map(|e| texts::error(&e))
    }
}

pub struct JobForm {
    pub nr: u64,
    id: Option<u32>,
    pub tab: usize,
    name: String,
    group: Option<u32>,
    new_group: String,
    ends: [Endpoint; 2],
    sync: bool,
    hand: Hand,
    opts: Opts,
    table: options::Table,
    plan: Plan,
    /// Zeitplan eines anderen Kontos hierher holen
    take: bool,
    skip_system: bool,
    enabled: bool,
    password: String,
    pub busy: bool,
    pub error: Option<CoreError>,
    initial: String,
    approved_as: String,
    browser: Option<(usize, Folders)>,
    preview_key: String,
    preview: Option<Result<String, CoreError>>,
    discard: bool,
}

impl JobForm {
    fn new(nr: u64, job: Option<&JobView>) -> JobForm {
        let flags = job.map(|j| j.flags.clone()).unwrap_or_default();
        let none = Endpoint { remote: None, path: String::new() };
        let rest = flags.iter().filter(|(k, _)| !HANDMADE.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
        let mut f = JobForm {
            nr,
            id: job.map(|j| j.id),
            tab: 0,
            name: job.map(|j| j.name.clone()).unwrap_or_default(),
            group: job.and_then(|j| j.group),
            new_group: String::new(),
            ends: job.map_or_else(|| [none.clone(), none.clone()], |j| [j.source.clone(), j.target.clone()]),
            sync: job.is_some_and(|j| j.mode == Mode::Sync),
            hand: Hand::new(&flags),
            opts: Opts::new(rest, job.map(|j| j.secret_flag_keys.clone()).unwrap_or_default()),
            table: Default::default(),
            plan: Plan::new(job.and_then(|j| j.schedule.as_ref()).map(|s| &s.schedule)),
            take: false,
            skip_system: job.is_none_or(|j| j.skip_system),
            enabled: job.is_none_or(|j| j.enabled),
            password: String::new(),
            busy: false,
            error: None,
            initial: String::new(),
            approved_as: String::new(),
            browser: None,
            preview_key: String::new(),
            preview: None,
            discard: false,
        };
        f.initial = f.key(&[]);
        f.approved_as = f.approval_key(&[]);
        f
    }

    fn input(&self, defs: &[OptionDef], job: Option<&JobView>) -> JobInput {
        let mut flags = self.opts.flags(defs);
        flags.extend(self.hand.flags());
        // Zeitplan eines anderen Kontos, solange er nicht hierher geholt wird: unverändert zurück
        let foreign = job.and_then(|j| j.schedule.as_ref()).filter(|s| !s.here && !self.take);
        JobInput {
            id: self.id,
            name: self.name.trim().into(),
            source: self.ends[0].clone(),
            target: self.ends[1].clone(),
            mode: if self.sync { Mode::Sync } else { Mode::Copy },
            flags,
            secret_flags: self.opts.secrets.iter().filter(|(_, v)| v.is_some()).map(|(k, v)| (k.clone(), v.clone())).collect(),
            group: self.group,
            new_group: Some(self.new_group.trim().to_string()).filter(|n| !n.is_empty()),
            schedule: match foreign {
                Some(s) => Some(s.schedule.clone()),
                None => self.plan.schedule(),
            },
            windows_password: None,
            take_schedule: self.take,
            skip_system: self.skip_system,
            enabled: self.enabled,
        }
    }

    /// Die offene Ordnerauswahl auf einem Remote.
    pub fn folders(&mut self) -> Option<&mut Folders> {
        self.browser.as_mut().map(|b| &mut b.1)
    }

    /// Alles, was gespeichert würde, als Text zum Vergleichen (Geheimnisse nur mit Namen).
    fn key(&self, defs: &[OptionDef]) -> String {
        format!("{:?}", self.input(defs, None))
    }

    /// Nur, was zur Freigabe zählt.
    fn approval_key(&self, defs: &[OptionDef]) -> String {
        let i = self.input(defs, None);
        format!("{:?}", (i.source, i.target, i.mode, i.flags, i.secret_flags.keys().collect::<Vec<_>>(), i.skip_system))
    }
}

impl App {
    pub fn new_job(&mut self, group: Option<u32>) {
        let mut f = JobForm::new(self.next_nr(), None);
        f.group = group;
        f.initial = f.key(&[]);
        self.dialog = Some(Dialog::Job(Box::new(f)));
    }

    /// Neuer Job aus dem Explorer, Quelle und Ziel vorbelegt.
    pub fn new_job_from(&mut self, name: String, source: Endpoint, target: Endpoint) {
        let mut f = JobForm::new(self.next_nr(), None);
        (f.name, f.ends) = (name, [source, target]);
        self.dialog = Some(Dialog::Job(Box::new(f)));
    }

    pub fn edit_job(&mut self, id: u32) {
        let nr = self.next_nr();
        self.dialog = self.state.jobs.iter().find(|j| j.id == id).map(|j| Dialog::Job(Box::new(JobForm::new(nr, Some(j)))));
    }

    /// Kopie ohne Zeitplan und ohne geheime Optionen: die kennt nur der Tresor.
    pub fn duplicate_job(&mut self, id: u32) {
        let nr = self.next_nr();
        let Some(j) = self.state.jobs.iter().find(|j| j.id == id) else { return };
        let mut f = JobForm::new(nr, Some(j));
        (f.id, f.opts.stored, f.plan.on) = (None, vec![], false);
        f.name = tf("{} Kopie", "{} copy", &[&f.name]);
        self.dialog = Some(Dialog::Job(Box::new(f)));
    }

    fn save_job(&mut self, f: &mut JobForm) {
        let defs = self.options.clone();
        let job = f.id.and_then(|id| self.state.jobs.iter().find(|j| j.id == id));
        let mut input = f.input(defs.as_deref().map_or(&[], |d| d), job);
        input.windows_password = Some(std::mem::take(&mut f.password)).filter(|p| !p.is_empty());
        (f.busy, f.error) = (true, None);
        let nr = f.nr;
        self.bg.run(
            move |s| commands::save_job_impl(s, input),
            move |app, r| {
                let ours = matches!(&app.dialog, Some(Dialog::Job(f)) if f.nr == nr);
                match r {
                    Ok(id) => {
                        app.selected = Some(id);
                        if ours {
                            app.dialog = None;
                        }
                        app.refresh();
                    }
                    Err(e) => match &mut app.dialog {
                        Some(Dialog::Job(f)) if ours => (f.busy, f.error) = (false, Some(e)),
                        _ => app.error(&e),
                    },
                }
            },
        );
    }

    fn preview(&mut self, f: &mut JobForm, defs: &[OptionDef]) {
        let input = f.input(defs, None);
        let key = format!("{input:?}");
        if f.preview_key == key {
            return;
        }
        f.preview_key = key;
        let nr = f.nr;
        self.bg.run(
            move |s| commands::preview_command_impl(s, input),
            move |app, r| {
                if let Some(Dialog::Job(f)) = &mut app.dialog {
                    if f.nr == nr {
                        f.preview = Some(r);
                    }
                }
            },
        );
    }
}

fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).weak());
}

fn short(ui: &mut Ui, name: &str, value: &mut String, note: &str) {
    dialogs::label(ui, name);
    ui.horizontal(|ui| {
        ui.add(TextEdit::singleline(value).desired_width(70.0));
        hint(ui, note);
    });
    ui.end_row();
}

/// Zeichnet das Formular; `false`: es ist zu.
pub fn show(f: &mut JobForm, app: &mut App, ctx: &egui::Context) -> bool {
    let defs = app.options.clone().unwrap_or_default();
    let job = f.id.and_then(|id| app.state.jobs.iter().find(|j| j.id == id)).cloned();
    let title = match (f.id, f.name.trim()) {
        (None, "") => t("Neuer Job", "New job").to_string(),
        (None, n) => tf("Neuer Job: {}", "New job: {}", &[n]),
        (Some(_), n) => tf("Job bearbeiten: {}", "Edit job: {}", &[n]),
    };
    let (mut open, mut save) = (true, false);
    let mut cancel = false;
    dialog::titled(ctx, dialogs::window(ctx, "job", WIDTH), Art::Edit, &title, (!f.busy).then_some(&mut open), |ui| {
        ui.set_width(WIDTH);
        ui.add_enabled_ui(!f.busy, |ui| {
            dialogs::tabs(ui, &mut f.tab, &[t("Allgemein", "General"), t("Zeitplan", "Schedule"), t("Filter", "Filters"), t("Übertragung", "Transfer"), t("Alle Optionen", "All options"), t("Befehl", "Command")]);
            ui.add_space(6.0);
            ui.allocate_ui(vec2(WIDTH, HEIGHT), |ui| {
                ui.set_min_size(vec2(WIDTH, HEIGHT));
                match f.tab {
                    0 => general(f, app, ui),
                    1 => plan(f, app, job.as_ref(), ui),
                    2 => filters(f, ui),
                    3 => transfer(f, ui),
                    4 => match (&app.options, &app.meta_error) {
                        (Some(_), _) => {
                            let list: Vec<&OptionDef> = defs.iter().filter(|d| !HANDMADE.contains(&d.name.as_str())).collect();
                            f.table.show(ui, &list, &mut f.opts, true, HEIGHT);
                        }
                        (None, Some(e)) => dialogs::error(ui, &texts::error(e)),
                        _ => hint(ui, t("Lädt ...", "Loading ...")),
                    },
                    _ => command(f, app, &defs, ui),
                }
            });
        });
        ui.add_space(4.0);
        if job.as_ref().is_some_and(|j| j.mode == Mode::Sync && j.fingerprint_ok) && f.sync && f.approval_key(&defs) != f.approved_as {
            let pal = theme::current(ui.ctx());
            ui.colored_label(pal.warn, t("Mit dieser Änderung verfällt die Freigabe, vor dem nächsten Lauf brauchst du einen neuen Probelauf.", "This change voids the approval, the next run needs a new dry run."));
        }
        if let Some(e) = &f.error {
            dialogs::error(ui, &texts::error(e));
        }
        let empty = |e: &Endpoint| e.remote.is_none() && e.path.trim().is_empty();
        let missing = ui::missing(&[(f.name.trim().is_empty(), t("Name", "Name")), (empty(&f.ends[0]), t("Quelle", "Source")), (empty(&f.ends[1]), t("Ziel", "Target"))]);
        let wrong = f.hand.error().map(|e| e.1).or_else(|| f.plan.error()).or_else(|| defs.iter().find_map(|d| f.opts.error(d).map(|e| format!("{}: {e}", d.name))));
        let why = missing.or(wrong);
        ui::missing_line(ui, why.as_deref());
        dialog::footer_row(ui, |ui| {
            let (a, b) = dialog::main_and_cancel(ui, if f.busy { t("Speichert ...", "Saving ...") } else { t("Speichern", "Save") }, why.is_none() && !f.busy, t("Abbrechen", "Cancel"));
            save = a.clicked();
            cancel |= b.clicked() && !f.busy;
        });
    });
    open &= !cancel;
    if let Some((i, b)) = &mut f.browser {
        match b.show(app, ctx) {
            dialogs::Picked::Open => {}
            dialogs::Picked::Path(p) => {
                f.ends[*i].path = p;
                f.browser = None;
            }
            dialogs::Picked::Closed => f.browser = None,
        }
    }
    if save {
        app.save_job(f);
    }
    if !open && !f.discard && f.key(&defs) != f.initial {
        f.discard = true;
        let nr = f.nr;
        app.ask(t("Änderungen verwerfen?", "Discard changes?"), t("Du hast Änderungen, die noch nicht gespeichert sind.", "You have changes that are not saved yet."), Art::Warning, move |app| {
            if matches!(&app.dialog, Some(Dialog::Job(f)) if f.nr == nr) {
                app.dialog = None;
            }
        });
        return true;
    }
    f.discard = false;
    open
}

fn general(f: &mut JobForm, app: &mut App, ui: &mut Ui) {
    let pal = theme::current(ui.ctx());
    egui::Grid::new("allgemein").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
        dialogs::label(ui, t("Name", "Name"));
        ui.add(TextEdit::singleline(&mut f.name).desired_width(480.0));
        ui.end_row();
        dialogs::label(ui, t("Gruppe", "Group"));
        ui.horizontal(|ui| {
            let mut groups = app.state.groups.clone();
            groups.sort_by_key(|g| g.name.to_lowercase());
            let mut all = vec![(None, t("Ohne Gruppe", "No group").to_string())];
            all.extend(groups.into_iter().map(|g| (Some(g.id), g.name)));
            ui.add_enabled_ui(f.new_group.trim().is_empty(), |ui| ui::combo(ui, "gruppe", 200.0, &mut f.group, &all));
            ui.add(TextEdit::singleline(&mut f.new_group).hint_text(t("oder neue Gruppe", "or new group")).desired_width(262.0));
        });
        ui.end_row();
        for i in 0..2 {
            if i == 1 {
                dialogs::label(ui, "");
                if ui::icon_button(ui, Art::Swap, t("Quelle und Ziel tauschen", "Swap source and target"), true).clicked() {
                    f.ends.swap(0, 1);
                }
                ui.end_row();
            }
            dialogs::label(ui, if i == 0 { t("Quelle", "Source") } else { t("Ziel", "Target") });
            if place(ui, i, &mut f.ends[i], app) {
                match f.ends[i].remote {
                    None => {
                        if let Some(p) = crate::pick::folder(t("Ordner wählen", "Choose folder"), &f.ends[i].path) {
                            f.ends[i].path = p.display().to_string();
                        }
                    }
                    Some(id) => f.browser = Some((i, Folders::new(app, id, &f.ends[i].path))),
                }
            }
            ui.end_row();
        }
        dialogs::label(ui, t("Modus", "Mode"));
        ui.vertical(|ui| {
            ui.radio_value(&mut f.sync, false, t("copy: Ziel ergänzen, nichts löschen", "copy: add to the target, delete nothing"));
            ui.radio_value(&mut f.sync, true, t("sync: Ziel gleich Quelle", "sync: make the target equal the source"));
            if f.sync {
                ui.horizontal(|ui| {
                    ui.colored_label(pal.danger, t("Löscht auf dem Ziel, was in der Quelle fehlt. Höchstens", "Deletes on the target what the source lacks. At most"));
                    ui.add(TextEdit::singleline(&mut f.hand.max_delete).desired_width(44.0));
                    ui.colored_label(pal.danger, t("Dateien, leer: alle", "files, empty: all"));
                });
            }
        });
        ui.end_row();
        dialogs::label(ui, "");
        ui.checkbox(&mut f.enabled, t("Aktiv (aus: kein Start, geplante Läufe werden übersprungen)", "Active (off: no start, scheduled runs are skipped)"));
        ui.end_row();
    });
}

/// Ort eines Endes: dieser PC oder ein Remote, dazu der Pfad. `true`: Ordner wählen.
fn place(ui: &mut Ui, i: usize, e: &mut Endpoint, app: &App) -> bool {
    ui.horizontal(|ui| {
        let mut all = vec![(None, t("Dieser PC", "This PC").to_string())];
        all.extend(app.state.remotes.iter().map(|r| (Some(r.id), format!("{} ({})", r.name, format::backend(&r.backend)))));
        ui::combo(ui, ("ort", i), 170.0, &mut e.remote, &all);
        let r = ui.add(TextEdit::singleline(&mut e.path).desired_width(270.0));
        r.widget_info(|| egui::WidgetInfo::text_edit(true, "", e.path.as_str(), if i == 0 { t("Pfad der Quelle", "Source path") } else { t("Pfad des Ziels", "Target path") }));
        let name = t("Ordner wählen", "Choose folder");
        let b = ui::tool_button(ui, Art::Folder, "", false).on_hover_text(name);
        ui::name_button(&b, name);
        b.clicked()
    })
    .inner
}

fn plan(f: &mut JobForm, app: &App, job: Option<&JobView>, ui: &mut Ui) {
    let pal = theme::current(ui.ctx());
    let stored = job.and_then(|j| j.schedule.as_ref());
    let foreign = stored.filter(|s| !s.here && !f.take);
    if let Some(s) = foreign {
        ui.horizontal(|ui| {
            ui.colored_label(pal.warn, tf("Geplant auf {}. Dort läuft er, hier nicht.", "Scheduled on {}. It runs there, not here.", &[&s.schedule.host_label]));
            if ui::icon_button(ui, Art::Download, t("Zeitplan hierher holen", "Move schedule here"), true).clicked() {
                f.take = true;
            }
        });
        ui.add_space(6.0);
    }
    let online = f.ends.iter().any(|e| {
        let remote = app.state.remotes.iter().find(|r| Some(r.id) == e.remote);
        remote.is_some_and(|r| app.backends.iter().flat_map(|b| b.iter()).any(|b| b.name == r.backend && b.oauth))
    });
    if online {
        ui.colored_label(pal.warn, t("Jobs mit einem Online-Dienst, bei dem man sich im Browser anmeldet, lassen sich nicht planen.", "Jobs using an online service with browser sign-in cannot be scheduled."));
    }
    ui.add_enabled_ui(foreign.is_none() && !(online && !f.plan.on), |ui| {
        ui.checkbox(&mut f.plan.on, t("Nach Zeitplan ausführen, über die Windows-Aufgabenplanung, auch wenn Syncject zu ist", "Run on a schedule via Windows Task Scheduler, even when Syncject is closed"));
        if !f.plan.on {
            return;
        }
        ui.add_space(6.0);
        egui::Grid::new("plan").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
            let p = &mut f.plan;
            dialogs::label(ui, t("Wann", "When"));
            // "Beim Hochfahren" bräuchte Adminrechte und fehlt deshalb
            let kinds = [
                (ScheduleKind::Daily, t("Täglich", "Daily")),
                (ScheduleKind::Weekly, t("An Wochentagen", "On weekdays")),
                (ScheduleKind::Interval, t("Alle paar Minuten oder Stunden", "Every few minutes or hours")),
                (ScheduleKind::Logon, t("Beim Anmelden", "At logon")),
            ];
            ui::combo(ui, "wann", 220.0, &mut p.kind, &kinds.map(|(k, n)| (k, n.to_string())));
            ui.end_row();
            if p.kind == ScheduleKind::Interval {
                dialogs::label(ui, t("Alle", "Every"));
                ui.horizontal(|ui| {
                    ui.add(TextEdit::singleline(&mut p.every).desired_width(50.0));
                    ui::combo(ui, "einheit", 90.0, &mut p.hours, &[(false, t("Minuten", "minutes").into()), (true, t("Stunden", "hours").into())]);
                });
                ui.end_row();
            }
            if p.kind != ScheduleKind::Logon {
                dialogs::label(ui, if p.kind == ScheduleKind::Interval { t("Ab", "From") } else { t("Uhrzeit", "Time") });
                ui.add(TextEdit::singleline(&mut p.time).desired_width(60.0));
                ui.end_row();
            }
            if p.kind == ScheduleKind::Weekly {
                dialogs::label(ui, t("Wochentage", "Weekdays"));
                ui.horizontal(|ui| {
                    for (i, d) in p.days.iter_mut().enumerate() {
                        ui.checkbox(d, format::day(i));
                    }
                });
                ui.end_row();
            }
            dialogs::label(ui, "");
            ui.vertical(|ui| {
                ui.checkbox(&mut p.enabled, t("Zeitplan aktiv", "Schedule active"));
                ui.checkbox(&mut p.unattended, t("Auch ohne Anmeldung ausführen", "Run whether user is logged on or not"));
            });
            ui.end_row();
            // Wird die Aufgabe neu angemeldet, braucht "ohne Anmeldung" das Windows-Passwort
            let plain = |s: &Schedule| Schedule { host: String::new(), host_label: String::new(), ..s.clone() };
            let same = stored.is_some_and(|s| s.here && Some(plain(&s.schedule)) == p.schedule() && !matches!(s.problem.as_deref(), Some("schedule.p.task_missing" | "schedule.p.task_path" | "schedule.p.password")));
            let refused = matches!(f.error.as_ref().map(|e| e.key.as_str()), Some("schedule.password_needed" | "schedule.bad_password"));
            if p.unattended && (!same || refused) {
                dialogs::label(ui, t("Windows-Passwort", "Windows password"));
                ui.vertical(|ui| {
                    ui::password_edit(ui, &mut f.password, 220.0, true, None);
                    hint(ui, t("Geht nur an die Aufgabenplanung, Syncject speichert es nicht.", "Goes only to Task Scheduler, Syncject does not store it."));
                });
                ui.end_row();
            }
            let next = p.schedule().filter(|s| s.enabled && p.error().is_none()).and_then(|s| syncject_core::schedule::next_run(&s, chrono::Local::now()));
            if let Some(n) = next {
                dialogs::label(ui, t("Nächster Lauf", "Next run"));
                ui.colored_label(pal.text_weak, format::when(n));
                ui.end_row();
            }
        });
        if f.sync {
            ui.add_space(4.0);
            hint(ui, t("Ein geplanter sync läuft nur mit gültiger Freigabe, sonst wird der Termin übersprungen.", "A scheduled sync only runs with a valid approval, otherwise the run is skipped."));
        }
    });
}

fn filters(f: &mut JobForm, ui: &mut Ui) {
    egui::Grid::new("filter").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
        dialogs::label(ui, t("Ausschließen", "Exclude"));
        ui.vertical(|ui| {
            egui::ScrollArea::vertical().id_salt("aus").max_height(92.0).show(ui, |ui| ui.add(TextEdit::multiline(&mut f.hand.exclude).desired_width(480.0).desired_rows(5)));
            hint(ui, t("Ein Muster je Zeile. Browser/** trifft jede Ebene, /Browser/** nur die Wurzel.", "One pattern per line. Browser/** matches every level, /Browser/** only the root."));
        });
        ui.end_row();
        dialogs::label(ui, t("Nur diese", "Only these"));
        ui.vertical(|ui| {
            egui::ScrollArea::vertical().id_salt("nur").max_height(60.0).show(ui, |ui| ui.add(TextEdit::multiline(&mut f.hand.include).desired_width(480.0).desired_rows(3)));
            if f.sync {
                hint(ui, t("sync löscht auf dem Ziel dann nur, was zu diesen Mustern passt.", "sync then deletes on the target only what matches these patterns."));
            }
        });
        ui.end_row();
        dialogs::label(ui, "");
        ui.vertical(|ui| {
            ui.checkbox(&mut f.hand.subfolders, t("Unterordner mitnehmen", "Include subfolders"));
            ui.checkbox(&mut f.skip_system, t("Windows-Systemordner auslassen (System Volume Information, Papierkorb)", "Skip Windows system folders (System Volume Information, recycle bin)"));
        });
        ui.end_row();
    });
}

fn transfer(f: &mut JobForm, ui: &mut Ui) {
    let h = &mut f.hand;
    egui::Grid::new("uebertragung").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
        let default = t("gleichzeitig, leer heißt Standard von rclone", "in parallel, empty means rclone default");
        short(ui, t("Übertragungen", "Transfers"), &mut h.transfers, default);
        short(ui, t("Prüfungen", "Checks"), &mut h.checkers, default);
        short(ui, t("Bandbreite", "Bandwidth"), &mut h.bwlimit, t("zum Beispiel 10M, leer heißt unbegrenzt", "for example 10M, empty means unlimited"));
        short(ui, t("Zeitlimit", "Timeout"), &mut h.timeout, t("Sekunden ohne Daten", "seconds without data"));
        short(ui, t("Beim Verbinden", "Connecting"), &mut h.contimeout, t("Sekunden bis zur Verbindung", "seconds until connected"));
        dialogs::label(ui, "");
        ui.vertical(|ui| {
            ui.checkbox(&mut h.no_traverse, t("Ziel nicht vorab auflisten (gut für wenige Dateien in ein großes Ziel)", "Don't list the target first (good for few files into a large target)"));
            ui.checkbox(&mut h.fast_list, t("Schnelles Auflisten (weniger Anfragen, mehr Speicher)", "Fast listing (fewer requests, more memory)"));
        });
        ui.end_row();
    });
}

fn command(f: &mut JobForm, app: &mut App, defs: &[OptionDef], ui: &mut Ui) {
    app.preview(f, defs);
    hint(ui, t("Das ruft Syncject für diesen Job auf. Geheimnisse stehen nicht darin.", "This is what Syncject runs for this job. Secrets are not shown."));
    ui.add_space(4.0);
    match &f.preview {
        None => hint(ui, t("Lädt ...", "Loading ...")),
        Some(Err(e)) => dialogs::error(ui, &texts::error(e)),
        Some(Ok(cmd)) => {
            egui::ScrollArea::vertical().max_height(HEIGHT - 60.0).show(ui, |ui| {
                ui.add(TextEdit::multiline(&mut cmd.as_str()).font(egui::TextStyle::Monospace).desired_width(WIDTH - 12.0).text_color(ui.visuals().text_color()).background_color(Color32::TRANSPARENT));
            });
            if ui::icon_button(ui, Art::Copy, t("Kopieren", "Copy"), true).clicked() {
                ui.ctx().copy_text(cmd.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(flags: serde_json::Value, mode: Mode) -> JobView {
        JobView {
            id: 2,
            name: "Doku".into(),
            source: Endpoint { remote: None, path: r"C:\a".into() },
            target: Endpoint { remote: Some(1), path: "/b".into() },
            mode,
            flags: serde_json::from_value(flags).unwrap(),
            approved: None,
            secret_flag_keys: vec![],
            fingerprint_ok: true,
            last_run: None,
            group: None,
            skip_system: false,
            enabled: true,
            schedule: None,
            running_scheduled: false,
            running_log: None,
        }
    }

    /// Öffnen und speichern ändert nichts: sonst verfiele die Freigabe eines sync-Jobs.
    #[test]
    fn saving_untouched_keeps_every_flag() {
        let j = view(serde_json::json!({"max-delete": "5", "exclude": ["a", "b/**"], "max-depth": "3", "timeout": "30s", "contimeout": "1m", "fast-list": true, "checksum": true, "unbekannt": "x"}), Mode::Sync);
        let i = JobForm::new(1, Some(&j)).input(&[], Some(&j));
        assert_eq!(i.flags, j.flags);
        assert_eq!((i.id, i.mode, i.skip_system, i.schedule), (Some(2), Mode::Sync, false, None));
    }

    #[test]
    fn hand_fields_become_flags() {
        let mut f = JobForm::new(1, None);
        assert!(f.skip_system && f.enabled && f.input(&[], None).flags.is_empty());
        f.hand.subfolders = false;
        f.hand.timeout = "45".into();
        f.hand.contimeout = "2m".into();
        f.hand.include = "*.pdf\n\n".into();
        let flags = f.input(&[], None).flags;
        assert_eq!(serde_json::to_value(flags).unwrap(), serde_json::json!({"max-depth": "1", "timeout": "45s", "contimeout": "2m", "include": ["*.pdf"]}));
        f.hand.transfers = "acht".into();
        assert_eq!(f.hand.error().unwrap().0, 3);
    }

    #[test]
    fn plans_round_trip() {
        let mut p = Plan::new(None);
        assert_eq!(p.schedule(), None);
        (p.on, p.kind, p.every) = (true, ScheduleKind::Interval, "90".into());
        p.hours = false;
        let s = p.schedule().unwrap();
        assert_eq!(s.every_minutes, 90);
        assert!(Plan::new(Some(&s)).schedule() == Some(s));
        (p.kind, p.days) = (ScheduleKind::Weekly, [false; 7]);
        assert!(p.error().is_some());
        p.days[6] = true;
        assert_eq!(p.schedule().unwrap().weekdays, [7]);
        p.time = "25:00".into();
        assert!(p.error().is_some());
    }
}
