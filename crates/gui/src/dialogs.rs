//! Die übrigen Dialoge und gemeinsame Bausteine: Bericht des Probelaufs, Gruppe, Ordner auf einem
//! Remote, Master-Passwort ändern, Update und ausgeblendete Dateien.

use egui::{pos2, vec2, Align2, CornerRadius, Rect, RichText, Sense, Stroke, TextEdit, Ui};
use syncject_app::i18n::{t, tf};
use frameject::look::Art;
use frameject::{dialog, theme, ui};
use syncject_app::commands;
use syncject_app::update_cmd::{self, UpdateInfo, UpdateInput};
use syncject_core::dryrun::DryRunReport;
use syncject_core::edition::UPDATE_EDITABLE;
use syncject_core::error::CoreError;
use syncject_core::install::Kind;
use syncject_core::model::{default_hidden, ExplorerSettings, Group, Mode, ReportView};
use syncject_core::runner::{Outcome, RunRecord};
use syncject_core::update::PUBLIC_KEY_HEX;

use crate::app::App;
use crate::gate;
use crate::{grid, texts};

pub enum Dialog {
    Job(Box<crate::job_form::JobForm>),
    Remote(Box<crate::remote_form::RemoteForm>),
    Report(Box<Report>),
    Group { id: Option<u32>, name: String, error: Option<CoreError>, fresh: bool },
    Password { step: PasswordStep, fields: [String; 3], busy: bool, error: Option<CoreError> },
    Update(Box<Update>),
    Rclone(crate::rclone::Get),
    /// Zeichnet sich selbst, `false` heißt zu
    #[allow(dead_code)]
    Other(Box<dyn FnMut(&mut App, &egui::Context) -> bool>),
    Hidden { system: bool, dot: bool, names: String },
    /// Rückfragen des Explorers
    Files(crate::explorer::Question),
}

#[derive(Clone, Copy, PartialEq)]
pub enum PasswordStep {
    Set,
    Change,
    Remove,
}

pub struct Report {
    record: RunRecord,
    report: Option<DryRunReport>,
    accept: bool,
    busy: bool,
    /// Höhe unter den Listen im letzten Bild, den Rest füllen die Listen
    below: f32,
}

impl Report {
    fn new(record: RunRecord, report: Option<DryRunReport>) -> Report {
        Report { record, report, accept: false, busy: false, below: BELOW }
    }

    fn loaded(&mut self, report: DryRunReport) {
        // Mit Fehlern kommt unten ein Häkchen dazu
        (self.report, self.below) = (Some(report), BELOW);
    }
}

pub struct Update {
    info: Option<UpdateInfo>,
    input: UpdateInput,
    pass: String,
    checked: bool,
    busy: Option<&'static str>,
    error: Option<CoreError>,
}

impl Dialog {
    pub fn group(g: Option<&Group>) -> Dialog {
        Dialog::Group { id: g.map(|g| g.id), name: g.map(|g| g.name.clone()).unwrap_or_default(), error: None, fresh: true }
    }

    pub fn password(step: PasswordStep) -> Dialog {
        Dialog::Password { step, fields: Default::default(), busy: false, error: None }
    }

    pub fn hidden(e: &ExplorerSettings) -> Dialog {
        Dialog::Hidden { system: e.hide_system, dot: e.hide_dot, names: e.hidden.join("\n") }
    }
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(mut d) = app.dialog.take() else { return };
    let keep = match &mut d {
        Dialog::Job(f) => crate::job_form::show(f, app, ctx),
        Dialog::Remote(f) => crate::remote_form::show(f, app, ctx),
        Dialog::Report(r) => report(r, app, ctx),
        Dialog::Group { id, name, error, fresh } => group(*id, name, error, fresh, app, ctx),
        Dialog::Password { step, fields, busy, error } => password(*step, fields, busy, error, app, ctx),
        Dialog::Update(u) => update(u, app, ctx),
        Dialog::Rclone(g) => g.show(app, ctx),
        Dialog::Other(f) => f(app, ctx),
        Dialog::Hidden { system, dot, names } => hidden(system, dot, names, app, ctx),
        Dialog::Files(q) => q.show(app, ctx),
    };
    // Eine Aktion darf inzwischen einen anderen Dialog geöffnet haben
    if keep && app.dialog.is_none() {
        app.dialog = Some(d);
    }
}

// ---- Bausteine ----

/// Mittig, an der Kopfleiste verschiebbar.
pub fn window(ctx: &egui::Context, id: &str, width: f32) -> egui::Window<'static> {
    egui::Window::new(id.to_string()).id(egui::Id::unique(("dialog", id))).resizable(false).default_width(width).pivot(Align2::CENTER_CENTER).default_pos(ctx.content_rect().center())
}

pub fn tabs(ui: &mut Ui, tab: &mut usize, names: &[&str]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (i, n) in names.iter().enumerate() {
            let w = ui.painter().layout_no_wrap(n.to_string(), grid::body(ui), egui::Color32::BLACK).size().x + 24.0;
            let (r, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
            ui::tab_face(ui, r, CornerRadius::ZERO, *tab == i, resp.hovered());
            let pal = theme::current(ui.ctx());
            grid::text(ui, r, Align2::CENTER_CENTER, n, grid::body(ui), pal.text);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, *tab == i, *n));
            if resp.clicked() {
                *tab = i;
            }
        }
    });
}

pub fn label(ui: &mut Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(130.0, 22.0), Sense::hover());
    let pal = theme::current(ui.ctx());
    grid::text(ui, r, Align2::LEFT_CENTER, text, grid::body(ui), pal.text);
}

pub fn error(ui: &mut Ui, text: &str) {
    let pal = theme::current(ui.ctx());
    ui.colored_label(pal.danger, text);
}

// ---- Probelauf ----

impl App {
    pub fn open_report(&mut self, record: RunRecord) {
        self.dialog = Some(Dialog::Report(Box::new(Report::new(record.clone(), None))));
        if record.outcome == Outcome::Cancelled || self.shot.is_some() {
            return;
        }
        let id = record.run_id;
        self.bg.run(
            {
                let id = id.clone();
                move |s| commands::dryrun_report_impl(s, id)
            },
            move |app, r| {
                let Some(Dialog::Report(open)) = &mut app.dialog else { return };
                if open.record.run_id != id {
                    return;
                }
                match r {
                    Ok(r) => open.loaded(r),
                    Err(e) => {
                        app.dialog = None;
                        app.error(&e);
                    }
                }
            },
        );
    }

    /// Freigeben und auf Wunsch gleich ausführen.
    fn approve(&mut self, r: &mut Report, approve: bool, run: bool) {
        r.busy = true;
        let (job, id, accept) = (r.record.job_id, r.record.run_id.clone(), r.accept);
        self.bg.run(
            move |s| if approve { commands::approve_impl(s, job, id, accept) } else { Ok(()) },
            move |app, r| {
                match r {
                    Ok(()) => {
                        if matches!(app.dialog, Some(Dialog::Report(_))) {
                            app.dialog = None;
                        }
                        if run {
                            app.start_run(job, false);
                        }
                    }
                    Err(e) => {
                        if let Some(Dialog::Report(r)) = &mut app.dialog {
                            r.busy = false;
                        }
                        app.error(&e);
                    }
                }
                app.refresh();
            },
        );
    }

    pub fn show_report(&mut self, record: RunRecord, report: DryRunReport) {
        self.dialog = Some(Dialog::Report(Box::new(Report::new(record, Some(report)))));
    }
}

/// Erste Schätzung für [`Report::below`], bewusst zu groß: zu klein ließe das Fenster wachsen.
const BELOW: f32 = 100.0;
/// Listen im Bericht und jede Spalte darin sind mindestens so groß.
const LIST_MIN: f32 = 120.0;
const GAP: f32 = 8.0;

/// In der Größe ziehbar, nie größer als das Hauptfenster.
fn report_window(ctx: &egui::Context, view: &ReportView) -> egui::Window<'static> {
    let screen = ctx.content_rect();
    let max = (screen.size() - vec2(16.0, 16.0)).max(vec2(420.0, 260.0));
    let size = vec2(view.width as f32, view.height as f32).clamp(vec2(420.0, 260.0), max);
    egui::Window::new("bericht").id(egui::Id::unique(("dialog", "bericht"))).resizable(true).default_size(size).min_size(vec2(420.0, 260.0)).max_size(max).default_pos(screen.center() - size / 2.0)
}

/// Teilt `area` nach `shares` in Spalten. Die Lücken dazwischen lassen sich ziehen, ein Doppelklick macht
/// alle gleich breit.
fn split(ui: &mut Ui, area: Rect, shares: &mut [u32]) -> Vec<Rect> {
    let n = shares.len();
    let width = (area.width() - GAP * (n as f32 - 1.0)).max(1.0);
    let least = LIST_MIN.min(width / n as f32);
    let sum = |s: &[u32]| s.iter().map(|s| (*s).max(1) as f32).sum::<f32>();
    let cells = |s: &[u32]| {
        let free = width - least * n as f32;
        let mut x = area.left();
        // Erst die Mindestbreite, damit keine Spalte verschwindet
        let raw: Vec<f32> = s.iter().map(|v| ((*v).max(1) as f32 / sum(s) * width - least).max(0.0)).collect();
        let total = raw.iter().sum::<f32>().max(1.0);
        raw.iter()
            .map(|v| {
                let w = least + v / total * free;
                let r = Rect::from_min_max(pos2(x, area.top()), pos2(x + w, area.bottom()));
                x += w + GAP;
                r
            })
            .collect::<Vec<_>>()
    };
    let mut out = cells(shares);
    for i in 0..n - 1 {
        let gap = Rect::from_min_max(pos2(out[i].right(), area.top()), pos2(out[i + 1].left(), area.bottom()));
        let resp = ui.interact(gap, ui.scope_id().with(("teiler", i)), Sense::click_and_drag()).on_hover_and_drag_cursor(egui::CursorIcon::ResizeHorizontal);
        if resp.double_clicked() {
            shares.fill(1000);
            out = cells(shares);
        } else if let Some(at) = resp.interact_pointer_pos().filter(|_| resp.dragged()) {
            let (left, right) = (out[i].left(), out[i + 1].right());
            let x = (at.x - GAP / 2.0).clamp(left + least, (right - GAP - least).max(left + least));
            let mut w: Vec<f32> = out.iter().map(|c| c.width()).collect();
            (w[i], w[i + 1]) = (x - left, right - GAP - x);
            for (s, w) in shares.iter_mut().zip(&w) {
                *s = (w / width * 10_000.0).round() as u32;
            }
            out = cells(shares);
        }
        if resp.hovered() || resp.dragged() {
            let x = (out[i].right() + out[i + 1].left()) / 2.0;
            let pal = theme::current(ui.ctx());
            ui.painter().line_segment([pos2(x, area.top() + 24.0), pos2(x, area.bottom())], Stroke::new(2.0, pal.accent));
        }
    }
    out
}

fn report(r: &mut Report, app: &mut App, ctx: &egui::Context) -> bool {
    let (mut open, mut act) = (true, None);
    let pal = theme::current(ctx);
    let job = app.state.jobs.iter().find(|j| j.id == r.record.job_id);
    let sync = job.is_some_and(|j| j.mode == Mode::Sync);
    let name = job.map(|j| j.name.clone()).unwrap_or_default();
    let approved = job.is_some_and(|j| j.fingerprint_ok);
    let cancelled = r.record.outcome == Outcome::Cancelled;
    let mut view = app.settings.core.report.unwrap_or_default();
    let win = if cancelled { window(ctx, "bericht_abbruch", 420.0) } else { report_window(ctx, &view) };
    dialog::titled(ctx, win, Art::View, &tf("Probelauf: {}", "Dry run: {}", &[&name]), (!r.busy).then_some(&mut open), |ui| {
        ui.set_min_width(ui.available_width());
        let failed = r.record.outcome == Outcome::Failed || r.record.errors > 0 || r.report.as_ref().is_some_and(|r| r.error_count > 0);
        if cancelled {
            ui.label(t("Der Probelauf wurde abgebrochen und kann nicht freigegeben werden.", "The dry run was cancelled and cannot be approved."));
        } else if let Some(rep) = &r.report {
            ui.label(t("So viel würde der Lauf ändern. Bis jetzt ist nichts passiert.", "This is what the run would change. Nothing has happened yet."));
            if r.record.outcome == Outcome::Failed {
                error(ui, t("Der Probelauf ist fehlgeschlagen. Das Log nennt den Grund.", "The dry run failed. The log tells you why."));
            }
            if rep.deletes_suppressed {
                ui.colored_label(pal.warn, t("rclone hat die Löschungen nicht aufgelistet, weil Fehler aufgetreten sind. Der echte sync würde solange auch nichts löschen.", "rclone did not list the deletions because of errors. The real sync would not delete anything either."));
            }
            ui.add_space(4.0);
            let mut lists = vec![(Art::Transfer, t("Übertragen", "Transfer"), rep.transfer_count, &rep.transfers, pal.text), (Art::Trash, t("Löschen auf dem Ziel", "Delete on the target"), rep.delete_count, &rep.deletes, pal.danger)];
            if rep.error_count > 0 {
                lists.push((Art::Error, t("Fehler", "Errors"), rep.error_count, &rep.errors, pal.danger));
            }
            let height = (ui.available_height() - r.below).max(LIST_MIN);
            let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            let cells = split(ui, area, &mut view.shares[..lists.len()]);
            {
                for (n, (cell, (art, title, count, list, col))) in cells.into_iter().zip(lists).enumerate() {
                    let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt(("liste", n)).max_rect(cell));
                    ui.set_clip_rect(cell.intersect(ui.clip_rect()));
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(18.0, 20.0), Sense::hover());
                        grid::icon(ui, art, r.left_center(), true);
                        ui.label(RichText::new(format!("{title}: {count}")).font(theme::bold(grid::body(ui).size)).color(if count > 0 { col } else { pal.text }));
                    });
                    egui::Frame::new().fill(pal.grid_bg).stroke(Stroke::new(1.0, pal.border)).inner_margin(4).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let more = (count as usize).saturating_sub(list.len());
                        let rows = list.len() + usize::from(more > 0);
                        let h = ui.available_height();
                        egui::ScrollArea::vertical().id_salt(title).auto_shrink(false).max_height(h).min_scrolled_height(h).show_rows(ui, 19.0, rows, |ui, range| {
                            for i in range {
                                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 19.0), Sense::hover());
                                let r = r.with_min_x(r.left() + 4.0);
                                match list.get(i) {
                                    Some(f) => {
                                        grid::text(ui, r, Align2::LEFT_CENTER, f, grid::body(ui), col);
                                        resp.on_hover_text(f);
                                    }
                                    None => {
                                        grid::text(ui, r, Align2::LEFT_CENTER, &tf("und {} weitere, siehe Log", "and {} more, see the log", &[&more.to_string()]), grid::body(ui), pal.text_weak);
                                    }
                                }
                            }
                        });
                    });
                }
            }
        } else {
            let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), (ui.available_height() - r.below).max(LIST_MIN)), Sense::hover());
            grid::text(ui, area, Align2::CENTER_CENTER, t("Lade den Bericht ...", "Loading the report ..."), grid::body(ui), pal.text_weak);
        }
        let bottom = ui.min_rect().bottom();
        ui.add_space(4.0);
        if failed && sync && r.report.is_some() {
            ui.checkbox(&mut r.accept, t("Trotz der Fehler freigeben", "Approve despite the errors"));
        }
        let ready = r.report.is_some() && !r.busy;
        dialog::footer_row(ui, |ui| {
            let close = t("Schließen", "Close");
            if cancelled || r.report.is_none() {
                if ui::icon_button(ui, Art::Cancel, close, true).clicked() {
                    act = Some((false, false));
                }
                return;
            }
            let free = ready && (!failed || r.accept);
            let hits: Vec<bool> = if sync && !approved {
                dialog::button_group(ui, &[(&Art::Play, t("Freigeben und ausführen", "Approve and run"), free), (&Art::Check, t("Nur freigeben", "Approve only"), free), (&Art::Cancel, close, !r.busy)]).iter().map(|b| b.clicked()).collect()
            } else {
                let b = dialog::button_group(ui, &[(&Art::Play, t("Jetzt ausführen", "Run now"), ready), (&Art::Cancel, close, !r.busy)]);
                vec![b[0].clicked(), false, b[1].clicked()]
            };
            act = match hits[..] {
                [true, ..] => Some((sync && !approved, true)),
                [_, true, _] => Some((true, false)),
                [.., true] => Some((false, false)),
                _ => None,
            };
        });
        // Das erste, unsichtbare Bild misst die Knöpfe einen Pixel zu niedrig
        if !ui.is_sizing_pass() {
            r.below = ui.min_rect().bottom() - bottom;
        }
    });
    if !cancelled {
        if let Some(rect) = ctx.memory(|m| m.area_rect(egui::Id::unique(("dialog", "bericht")))) {
            (view.width, view.height) = (rect.width().round() as u32, rect.height().round() as u32);
        }
        app.settings.core.report = Some(view);
    }
    match act {
        Some((false, false)) => return false,
        Some((approve, run)) => app.approve(r, approve, run),
        None => {}
    }
    open
}

// ---- Gruppe ----

fn group(id: Option<u32>, name: &mut String, err: &mut Option<CoreError>, fresh: &mut bool, app: &mut App, ctx: &egui::Context) -> bool {
    let (mut open, mut save) = (true, false);
    let title = if id.is_some() { t("Gruppe umbenennen", "Rename group") } else { t("Neue Gruppe", "New group") };
    let mut cancel = false;
    dialog::titled(ctx, window(ctx, "gruppe", 340.0), Art::FolderAdd, title, Some(&mut open), |ui| {
        ui.set_width(340.0);
        ui.label(t("Name der Gruppe", "Group name"));
        let r = ui.add(TextEdit::singleline(name).desired_width(332.0));
        if std::mem::take(fresh) {
            r.request_focus();
        }
        save |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !name.trim().is_empty();
        if let Some(e) = err {
            error(ui, &texts::error(e));
        }
        ui.add_space(8.0);
        dialog::footer_row(ui, |ui| {
            let (a, b) = dialog::main_and_cancel(ui, t("Speichern", "Save"), !name.trim().is_empty(), t("Abbrechen", "Cancel"));
            save |= a.clicked();
            cancel |= b.clicked();
        });
    });
    open &= !cancel;
    if save {
        let name = name.clone();
        app.bg.run(
            move |s| commands::save_group_impl(s, id, name),
            |app, r| {
                match (r, &mut app.dialog) {
                    (Ok(_), Some(Dialog::Group { .. })) => app.dialog = None,
                    (Err(e), Some(Dialog::Group { error, .. })) => *error = Some(e),
                    (Err(e), _) => app.error(&e),
                    _ => {}
                }
                app.refresh();
            },
        );
    }
    open
}

// ---- Ordner auf einem Remote ----

pub enum Picked {
    Open,
    Path(String),
    Closed,
}

/// Ordner eines Remotes durchblättern.
pub struct Folders {
    remote: u32,
    name: String,
    path: String,
    dirs: Option<Result<Vec<String>, CoreError>>,
}

impl Folders {
    pub fn new(app: &App, remote: u32, path: &str) -> Folders {
        let name = app.state.remotes.iter().find(|r| r.id == remote).map(|r| r.name.clone()).unwrap_or_default();
        let mut f = Folders { remote, name, path: path.into(), dirs: None };
        f.load(app, path.into());
        f
    }

    fn load(&mut self, app: &App, path: String) {
        (self.path, self.dirs) = (path.clone(), None);
        let (remote, asked) = (self.remote, path.clone());
        app.bg.run(
            move |s| commands::list_dirs_impl(s, Some(remote), path),
            move |app, r| {
                if let Some(f) = match &mut app.dialog {
                    Some(Dialog::Job(f)) => f.folders(),
                    _ => None,
                } {
                    if f.path == asked && f.remote == remote {
                        f.dirs = Some(r);
                    }
                }
            },
        );
    }

    pub fn show(&mut self, app: &mut App, ctx: &egui::Context) -> Picked {
        let (mut open, mut go, mut take) = (true, None, false);
        let mut cancel = false;
        dialog::titled(ctx, window(ctx, "ordner", 420.0), Art::Folder, &tf("Ordner auf {}", "Folder on {}", &[&self.name]), Some(&mut open), |ui| {
            ui.set_width(420.0);
            let pal = theme::current(ui.ctx());
            let side = syncject_core::explorer::Side { remote: Some(self.remote) };
            ui.horizontal(|ui| {
                let up = syncject_core::explorer::parent(&side, &self.path);
                ui.add_enabled_ui(up.is_some(), |ui| {
                    if ui::tool_button(ui, Art::FolderUp, "", false).on_hover_text(t("Eine Ebene höher", "Up one level")).clicked() {
                        go = up;
                    }
                });
                let r = ui.add(TextEdit::singleline(&mut self.path).desired_width(376.0));
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    go = Some(self.path.clone());
                }
            });
            ui.add_space(4.0);
            egui::Frame::new().fill(pal.grid_bg).stroke(Stroke::new(1.0, pal.border)).inner_margin(1).show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink(false).max_height(260.0).min_scrolled_height(260.0).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    match &self.dirs {
                        None => {
                            ui.colored_label(pal.text_weak, t(" Lädt ...", " Loading ..."));
                        }
                        Some(Err(e)) => error(ui, &texts::error(e)),
                        Some(Ok(l)) if l.is_empty() => {
                            ui.colored_label(pal.text_weak, t(" Keine Unterordner.", " No subfolders."));
                        }
                        Some(Ok(l)) => {
                            for d in l {
                                let (r, resp, pal) = grid::row(ui, 22.0, false, d);
                                grid::icon(ui, Art::Folder, r.left_center() + vec2(6.0, 0.0), true);
                                grid::text(ui, r.with_min_x(r.left() + 28.0), Align2::LEFT_CENTER, d, grid::body(ui), pal.text);
                                if resp.clicked() {
                                    go = Some(syncject_core::explorer::join(&side, &self.path, d));
                                }
                            }
                        }
                    }
                });
            });
            ui.add_space(8.0);
            dialog::footer_row(ui, |ui| {
                let (a, b) = dialog::main_and_cancel(ui, t("Diesen Ordner nehmen", "Use this folder"), true, t("Abbrechen", "Cancel"));
                take = a.clicked();
                cancel |= b.clicked();
            });
        });
        open &= !cancel;
        if take {
            return Picked::Path(self.path.clone());
        }
        if let Some(p) = go {
            self.load(app, p);
        }
        if open { Picked::Open } else { Picked::Closed }
    }
}

// ---- Master-Passwort ----

fn password(step: PasswordStep, fields: &mut [String; 3], busy: &mut bool, err: &mut Option<CoreError>, app: &mut App, ctx: &egui::Context) -> bool {
    let (mut open, mut save) = (true, false);
    let title = match step {
        PasswordStep::Set => t("Master-Passwort einrichten", "Set up master password"),
        PasswordStep::Change => t("Master-Passwort ändern", "Change master password"),
        PasswordStep::Remove => t("Master-Passwort entfernen", "Remove master password"),
    };
    let mut cancel = false;
    dialog::titled(ctx, window(ctx, "passwort", 400.0), Art::Key, title, (!*busy).then_some(&mut open), |ui| {
        ui.set_width(400.0);
        let text = match step {
            PasswordStep::Set => t(
                "Ab dann fragt Syncject bei jedem Start nach dem Passwort. Ohne es kommt niemand an die gespeicherten Zugangsdaten, auch du nicht. Geplante Läufe gehen weiter ohne Eingabe.",
                "Syncject then asks for it at every start. Without it nobody gets at the stored credentials, not even you. Scheduled runs keep working without input.",
            ),
            PasswordStep::Change => "",
            PasswordStep::Remove => t(
                "Syncject startet danach ohne Passwort. Die Zugangsdaten bleiben verschlüsselt, den Schlüssel dazu verwahrt dein Windows-Konto auf diesem PC. Wer an deinem angemeldeten PC sitzt, kann Syncject dann benutzen.",
                "Syncject then starts without a password. The credentials stay encrypted, your Windows account on this PC keeps the key. Anyone at your signed-in PC can then use Syncject.",
            ),
        };
        if !text.is_empty() {
            ui.label(text);
            ui.add_space(6.0);
        }
        let names = [t("Aktuelles Passwort", "Current password"), t("Neues Passwort", "New password"), t("Neues Passwort wiederholen", "Repeat new password")];
        for (i, (f, name)) in fields.iter_mut().zip(names).enumerate() {
            if (i == 0 && step == PasswordStep::Set) || (i > 0 && step == PasswordStep::Remove) {
                continue;
            }
            ui.label(name);
            ui.push_id(name, |ui| ui::password_edit(ui, f, 392.0, !*busy, None));
        }
        if let Some(e) = err {
            error(ui, &texts::error(e));
        }
        let why = if step == PasswordStep::Remove { None } else { gate::password_problem(&fields[1], &fields[2]) };
        ui::missing_line(ui, why.as_deref().filter(|_| !fields[1].is_empty()));
        dialog::footer_row(ui, |ui| {
            let name = match step {
                _ if *busy => t("Bitte warten ...", "Please wait ..."),
                PasswordStep::Set => t("Einrichten", "Set up"),
                PasswordStep::Change => t("Ändern", "Change"),
                PasswordStep::Remove => t("Entfernen", "Remove"),
            };
            let old_ok = step == PasswordStep::Set || !fields[0].is_empty();
            let (a, b) = dialog::main_and_cancel(ui, name, why.is_none() && old_ok && !*busy, t("Abbrechen", "Cancel"));
            save = a.clicked();
            cancel |= b.clicked() && !*busy;
        });
    });
    open &= !cancel;
    if save {
        (*busy, *err) = (true, None);
        let (old, new) = (fields[0].clone(), (step != PasswordStep::Remove).then(|| fields[1].clone()));
        app.bg.run(
            move |s| commands::change_password_impl(s, old, new),
            move |app, r| match r {
                Ok(()) => {
                    app.dialog = None;
                    let text = match step {
                        PasswordStep::Set => t("Das Master-Passwort ist eingerichtet.", "The master password is set up."),
                        PasswordStep::Change => t("Das Master-Passwort ist geändert.", "The master password has been changed."),
                        PasswordStep::Remove => t("Das Master-Passwort ist entfernt, Syncject startet ab jetzt ohne.", "The master password is removed, Syncject starts without it from now on."),
                    };
                    app.info(t("Master-Passwort", "Master password"), text);
                }
                Err(e) => match &mut app.dialog {
                    Some(Dialog::Password { busy, error, .. }) => (*busy, *error) = (false, Some(e)),
                    _ => app.error(&e),
                },
            },
        );
    }
    open
}

// ---- Ausgeblendete Dateien ----

fn hidden(system: &mut bool, dot: &mut bool, names: &mut String, app: &mut App, ctx: &egui::Context) -> bool {
    let (mut open, mut save) = (true, false);
    let mut cancel = false;
    dialog::titled(ctx, window(ctx, "ausgeblendet", 440.0), Art::Filter, t("Ausgeblendete Dateien", "Hidden files"), Some(&mut open), |ui| {
        ui.set_width(440.0);
        ui.checkbox(system, t("Geschützte Systemdateien und die Namen unten ausblenden", "Hide protected system files and the names below"));
        ui.checkbox(dot, t("Namen mit Punkt am Anfang ausblenden (.git, .ssh)", "Hide names starting with a dot (.git, .ssh)"));
        ui.add_space(6.0);
        egui::ScrollArea::vertical().max_height(190.0).show(ui, |ui| ui.add_enabled(*system, TextEdit::multiline(names).desired_width(424.0).desired_rows(10)));
        ui.label(RichText::new(t("Ein Name je Zeile, * und ? sind erlaubt, etwa ~$* für Sperrdateien von Office.", "One name per line, * and ? are allowed, e.g. ~$* for Office lock files.")).weak());
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui::icon_button(ui, Art::Undo, t("Standard", "Defaults"), true).clicked() {
                *names = default_hidden().join("\n");
            }
            dialog::footer_right(ui, |ui| {
                let (a, b) = dialog::main_and_cancel(ui, t("Speichern", "Save"), true, t("Abbrechen", "Cancel"));
                save = a.clicked();
                cancel |= b.clicked();
            });
        });
    });
    open &= !cancel;
    if save {
        let e = &mut app.settings.core.explorer;
        (e.hide_system, e.hide_dot, e.hidden) = (*system, *dot, crate::options::lines(names));
        return false;
    }
    open
}

// ---- Update ----

impl App {
    pub fn open_update(&mut self) {
        let empty = UpdateInput { auto: true, days: 7, beta: false, url: String::new(), user: String::new(), pass: None };
        self.dialog = Some(Dialog::Update(Box::new(Update { info: None, input: empty, pass: String::new(), checked: false, busy: None, error: None })));
        self.bg.run(
            |s| update_cmd::update_info_impl(s),
            |app, r| {
                let Some(Dialog::Update(u)) = &mut app.dialog else { return };
                match r {
                    Ok(i) => {
                        let s = &i.settings;
                        u.input = UpdateInput { auto: s.auto, days: s.days, beta: s.beta, url: s.url.clone(), user: s.user.clone(), pass: None };
                        u.info = Some(i);
                    }
                    Err(e) => u.error = Some(e),
                }
            },
        );
    }
}

fn update(u: &mut Update, app: &mut App, ctx: &egui::Context) -> bool {
    let (mut open, mut check, mut install, mut close) = (true, false, false, false);
    let pal = theme::current(ctx);
    let found = app.update.clone();
    let running = !app.state.running.is_empty();
    // Zentral verteilt: das Update kommt ueber die IT, hier nur der Hinweis
    let managed = u.info.as_ref().is_some_and(|i| i.kind == Kind::SystemMsi);
    dialog::titled(ctx, window(ctx, "update", 480.0), Art::Refresh, t("Update", "Update"), (u.busy != Some("install")).then_some(&mut open), |ui| {
        ui.set_width(480.0);
        let Some(info) = &u.info else {
            match &u.error {
                Some(e) => error(ui, &texts::error(e)),
                None => {
                    ui.label(t("Lädt ...", "Loading ..."));
                }
            }
            return;
        };
        ui.add_enabled_ui(u.busy.is_none(), |ui| {
            ui.horizontal(|ui| {
                ui.checkbox(&mut u.input.auto, t("Automatisch prüfen, alle", "Check automatically, every"));
                ui.add_enabled(u.input.auto, egui::DragValue::new(&mut u.input.days).range(1..=365));
                ui.label(t("Tage", "days"));
            });
            ui.checkbox(&mut u.input.beta, t("Auch Beta-Versionen", "Include beta versions"));
            ui.add_space(4.0);
            if !UPDATE_EDITABLE {
                return;
            }
            ui.collapsing(t("Zugang zum Update-Server", "Access to the update server"), |ui| {
                egui::Grid::new("update").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                    label(ui, t("Adresse", "Address"));
                    ui.add(TextEdit::singleline(&mut u.input.url).desired_width(300.0));
                    ui.end_row();
                    label(ui, t("Benutzer", "User"));
                    ui.add(TextEdit::singleline(&mut u.input.user).desired_width(300.0));
                    ui.end_row();
                    label(ui, t("Passwort oder Token", "Password or token"));
                    ui.horizontal(|ui| {
                        let hint = info.settings.pass_set.then(|| t("gespeichert", "stored"));
                        if ui::password_edit(ui, &mut u.pass, 270.0, true, hint).changed() {
                            u.input.pass = Some(u.pass.clone());
                        }
                        if info.settings.pass_set && ui::tool_button(ui, Art::Trash, "", false).on_hover_text(t("Gespeicherten Wert löschen", "Delete the stored value")).clicked() {
                            (u.input.pass, u.pass) = (Some(String::new()), String::new());
                        }
                    });
                    ui.end_row();
                });
                ui.colored_label(pal.text_weak, t("Ohne Angaben gilt der eingebaute Lesezugang.", "Without details the built-in read access applies."));
            });
        });
        ui.add_space(4.0);
        let kind = match info.kind {
            Kind::Portable => t("portabel", "portable"),
            Kind::UserMsi => t("für diesen Benutzer installiert", "installed for this user"),
            Kind::SystemMsi => t("für alle Benutzer installiert", "installed for all users"),
        };
        ui.colored_label(pal.text_weak, tf("Installiert: {} ({})", "Installed: {} ({})", &[&info.version, kind]));
        if let Some(f) = &found {
            ui.label(RichText::new(tf("Version {} ist verfügbar.", "Version {} is available.", &[&f.version])).font(theme::bold(grid::body(ui).size)));
            egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| ui.label(&f.body));
            if managed {
                ui.colored_label(pal.text_weak, texts::error(&CoreError::new("update.managed")));
            } else if running {
                ui.colored_label(pal.warn, t("Solange ein Job läuft, kann Syncject nicht aktualisiert werden.", "Syncject cannot be updated while a job is running."));
            }
        } else if u.checked {
            ui.colored_label(pal.ok, t("Syncject ist aktuell.", "Syncject is up to date."));
        }
        if let Some(e) = &u.error {
            error(ui, &texts::error(e));
        }
        ui.add_space(8.0);
        dialog::footer_row(ui, |ui| {
            let free = u.busy.is_none();
            let mut list: Vec<(&dyn frameject::icon::Icon, &str, bool)> = vec![];
            if found.is_some() && !managed {
                list.push((&Art::Download, if u.busy == Some("install") { t("Wird geladen ...", "Downloading ...") } else { t("Installieren", "Install") }, free && !running));
            }
            list.push((&Art::Refresh, if u.busy == Some("check") { t("Prüfe ...", "Checking ...") } else { t("Jetzt prüfen", "Check now") }, free));
            list.push((&Art::Cancel, t("Schließen", "Close"), free));
            let hits = dialog::button_group(ui, &list);
            let n = hits.len();
            (install, check, close) = (n == 3 && hits[0].clicked(), hits[n - 2].clicked(), hits[n - 1].clicked());
        });
    });
    let input = u.input.clone();
    if check || install {
        (u.busy, u.error) = (Some(if check { "check" } else { "install" }), None);
    }
    if check {
        app.bg.run(
            move |s| {
                update_cmd::save_update_settings_impl(s, input)?;
                update_cmd::update_check_impl(s, PUBLIC_KEY_HEX)
            },
            |app, r| {
                let e = match r {
                    Ok(f) => {
                        app.update = f;
                        None
                    }
                    Err(e) => Some(e),
                };
                if let Some(Dialog::Update(u)) = &mut app.dialog {
                    (u.busy, u.checked, u.error) = (None, e.is_none(), e);
                }
            },
        );
    } else if install {
        app.bg.run(
            |s| {
                update_cmd::update_install_impl(s)?;
                update_cmd::spawn_restarted(&s.paths.program)
            },
            |app, r| match r {
                Ok(()) => app.exit(),
                Err(e) => match &mut app.dialog {
                    Some(Dialog::Update(u)) => (u.busy, u.error) = (None, Some(e)),
                    _ => app.error(&e),
                },
            },
        );
    } else if (close || !open) && u.info.is_some() {
        app.act(move |s| update_cmd::save_update_settings_impl(s, input));
        return false;
    }
    open && !close
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use egui::{Event, Id, Modifiers, PointerButton, Pos2};
    use std::sync::Arc;
    use syncject_app::state::{lock, AppState};

    struct Stage {
        ctx: egui::Context,
        app: App,
        _dir: tempfile::TempDir,
    }

    impl Stage {
        /// Programm mit Beispieldaten und offenem Bericht.
        fn new(view: Option<ReportView>) -> Stage {
            let dir = tempfile::tempdir().unwrap();
            let core = Arc::new(AppState::new(syncject_core::paths::AppPaths::at(dir.path())));
            crate::demo::fill(&core);
            let mut settings = Settings::from_core(&lock(&core.config).settings);
            settings.core.report = view;
            let ctx = egui::Context::default();
            frameject::fonts::install(&ctx, &settings.font);
            settings.look.apply(&ctx);
            let shot = frameject::shot::Shot::new(dir.path().join("nie.png"));
            let mut app = App::new(&ctx, 0, egui::IconData { rgba: vec![0; 4], width: 1, height: 1 }, core, settings, Some(shot));
            crate::demo::dialog(&mut app, "bericht");
            let mut s = Stage { ctx, app, _dir: dir };
            for _ in 0..4 {
                s.frame(vec![]);
            }
            s
        }

        fn frame(&mut self, events: Vec<Event>) {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180.0, 740.0))), events, ..Default::default() };
            let app = &mut self.app;
            self.ctx.run_ui(input, |ui| show(app, ui.ctx())).textures_delta.clear();
        }

        fn button(&mut self, pos: Pos2, pressed: bool) {
            self.frame(vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::default() }]);
        }

        fn drag(&mut self, from: Pos2, by: egui::Vec2) {
            self.frame(vec![Event::PointerMoved(from)]);
            self.button(from, true);
            for n in 1..=5 {
                self.frame(vec![Event::PointerMoved(from + by * (n as f32 / 5.0))]);
            }
            self.button(from + by, false);
            self.frame(vec![]);
            self.frame(vec![]);
        }

        fn rect(&self) -> Rect {
            self.ctx.memory(|m| m.area_rect(Id::unique(("dialog", "bericht")))).unwrap()
        }

        fn view(&self) -> ReportView {
            self.app.settings.core.report.unwrap()
        }
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() <= 2.0
    }

    #[test]
    fn the_report_can_be_resized_and_keeps_its_size() {
        let mut s = Stage::new(None);
        let old = s.rect();
        s.drag(old.max - vec2(2.0, 2.0), vec2(160.0, 90.0));
        let new = s.rect();
        assert!(near(new.width(), old.width() + 160.0) && near(new.height(), old.height() + 90.0), "{old:?} {new:?}");
        assert!(near(new.left(), old.left()) && near(new.top(), old.top()), "{old:?} {new:?}");
        for _ in 0..20 {
            s.frame(vec![]);
        }
        assert_eq!(s.rect(), new);
        // Kleiner geht auch, bis zur Mindestgröße
        s.drag(new.max - vec2(2.0, 2.0), vec2(-700.0, -500.0));
        let small = s.rect();
        assert!(small.width() < 440.0 && small.height() < 300.0, "{small:?}");
    }

    #[test]
    fn the_report_opens_as_it_was_left() {
        let mut view = ReportView { width: 900, height: 500, shares: [7000, 3000, 1000] };
        for _ in 0..3 {
            view = Stage::new(Some(view)).view();
        }
        assert_eq!(view, ReportView { width: 900, height: 500, shares: [7000, 3000, 1000] });
        // Auch wenn der Bericht erst nachkommt und Fehler hat
        let mut s = Stage::new(Some(view));
        let Some(Dialog::Report(mut r)) = s.app.dialog.take() else { panic!() };
        let mut report = r.report.take().unwrap();
        (report.error_count, report.errors) = (1, vec!["a: gesperrt".into()]);
        r = Box::new(Report::new(r.record, None));
        for late in [false, true] {
            if late {
                r.loaded(report.clone());
            }
            s.app.dialog = Some(Dialog::Report(r));
            for _ in 0..4 {
                s.frame(vec![]);
            }
            let Some(Dialog::Report(back)) = s.app.dialog.take() else { panic!() };
            r = back;
            assert_eq!(s.view(), view, "nachgeladen: {late}");
        }
        // Auf einem kleineren Hauptfenster bleibt er im Bild
        let r = Stage::new(Some(ReportView { width: 3000, height: 3000, ..view })).rect();
        assert!(r.width() <= 1180.0 && r.height() <= 740.0, "{r:?}");
    }

    #[test]
    fn the_columns_follow_the_divider() {
        let mut s = Stage::new(None);
        let r = s.rect();
        let mid = pos2(r.center().x, r.center().y);
        s.drag(mid, vec2(150.0, 0.0));
        let [a, b, _] = s.view().shares;
        let part = a as f32 / (a + b) as f32;
        assert!((part - 0.735).abs() < 0.01, "{part}");
        assert_eq!(s.rect(), r, "das Fenster bleibt");
        // Weit hinaus: die rechte Spalte behält ihre Mindestbreite
        s.drag(mid + vec2(150.0, 0.0), vec2(600.0, 0.0));
        let [a, b, _] = s.view().shares;
        assert!((b as f32 / (a + b) as f32 * (r.width() - 26.0) - LIST_MIN).abs() < 4.0, "{a} {b}");
    }

    #[test]
    fn dialogs_move_by_their_caption() {
        let mut s = Stage::new(None);
        let old = s.rect();
        s.drag(old.left_top() + vec2(200.0, 12.0), vec2(-90.0, 60.0));
        assert!(near(s.rect().left(), old.left() - 90.0) && near(s.rect().top(), old.top() + 60.0), "{old:?} {:?}", s.rect());
    }

    #[test]
    fn columns_never_vanish() {
        let ctx = egui::Context::default();
        for (width, shares) in [(600.0, vec![1, 9999]), (600.0, vec![0, 0]), (400.0, vec![1, 1, 5000]), (200.0, vec![1, 1, 1])] {
            let mut got = vec![];
            let area = Rect::from_min_size(Pos2::ZERO, vec2(width, 200.0));
            ctx.run_ui(Default::default(), |ui| got = split(ui, area, &mut shares.clone())).textures_delta.clear();
            assert!(got.iter().all(|c| c.width() >= 50.0) && near(got.last().unwrap().right(), width), "{got:?}");
        }
    }
}
