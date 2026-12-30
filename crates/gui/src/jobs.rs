//! Seite "Jobs" in drei Ansichten und Seite "Remotes".

use egui::{pos2, vec2, Align2, CentralPanel, Color32, Frame, Rect, Sense, Stroke, StrokeKind, Ui};
use syncject_app::i18n::{t, tf};
use frameject::look::Art;
use frameject::menu::{item, Item};
use frameject::theme::{self, Palette};
use frameject::ui::{self, Mark};
use syncject_app::commands::{self, JobView};
use syncject_core::model::{Mode, View};
use syncject_core::runner::{Outcome, RunRecord, Trigger};

use crate::app::App;
use crate::dialogs::Dialog;
use crate::format::{self, size};
use crate::grid::{self, Col};
use crate::texts;

/// Farbe und Zeichen für den Stand eines Jobs.
struct State {
    mark: Mark,
    color: Color32,
    text: String,
}

/// Was eine Zeile, Kachel oder ein Baumeintrag auslöst.
#[derive(Default)]
struct Hits {
    select: Option<u32>,
    edit: Option<u32>,
    toggle: Option<(u32, bool)>,
}

impl App {
    fn state(&self, j: &JobView, pal: &Palette) -> State {
        let s = |mark, color, text: String| State { mark, color, text };
        if self.run_of(j.id).is_some() {
            let pct = self.live.get(&j.id).and_then(|l| l.stats.as_ref()).and_then(format::share);
            let text = pct.map_or(t("läuft", "running").into(), |p| tf("läuft, {} %", "running, {} %", &[&((p * 100.0) as u32).to_string()]));
            return s(Mark::Half, pal.label_blue, text);
        }
        if j.running_scheduled {
            return s(Mark::Half, pal.label_blue, t("läuft (geplant)", "running (scheduled)").into());
        }
        if !j.enabled {
            return s(Mark::Off, pal.text_weak, t("deaktiviert", "disabled").into());
        }
        let Some(r) = &j.last_run else { return s(Mark::Off, pal.text_weak, t("noch nie gelaufen", "never run").into()) };
        let when = format::when(r.ended);
        let (mark, color, text) = match r.outcome {
            Outcome::Ok => (Mark::On, pal.ok, format!("ok, {when}")),
            Outcome::Failed => (Mark::Bad, pal.danger, tf("Fehler, {}", "error, {}", &[&when])),
            Outcome::Cancelled => (Mark::Off, pal.warn, tf("abgebrochen, {}", "cancelled, {}", &[&when])),
            Outcome::Skipped => (Mark::Off, pal.warn, tf("übersprungen, {}", "skipped, {}", &[&when])),
        };
        s(mark, color, if r.dry_run { format!("{text} ({})", t("Probelauf", "dry run")) } else { text })
    }

    /// Zeile zum Zeitplan: ein Problem, sonst der nächste Lauf. `true`: Warnung.
    fn schedule_line(j: &JobView) -> Option<(String, bool)> {
        let v = j.schedule.as_ref()?;
        if let Some(p) = &v.problem {
            return Some((texts::text(p).replace("{host}", &v.schedule.host_label), p != "schedule.p.other_host"));
        }
        if !v.schedule.enabled {
            return Some((t("Zeitplan pausiert", "Schedule paused").into(), false));
        }
        Some((v.next_run.as_ref().map_or_else(|| format::schedule(&v.schedule), |n| tf("Nächster Lauf {}", "Next run {}", &[&format::when_text(n)])), false))
    }

    fn badge(ui: &Ui, right_center: egui::Pos2, j: &JobView, pal: &Palette) {
        let (name, col) = if j.mode == Mode::Sync { ("sync", pal.danger) } else { ("copy", pal.label_blue) };
        let r = Rect::from_min_size(right_center - vec2(40.0, 8.0), vec2(40.0, 16.0));
        ui.painter().rect_stroke(r, 2.0, Stroke::new(1.0, col), StrokeKind::Inside);
        grid::text(ui, r, Align2::CENTER_CENTER, name, grid::small(ui), col);
    }

    /// Gruppen nach Namen, zuletzt die Jobs ohne Gruppe: Gruppe, Name, zugeklappt, Jobs.
    fn sections(&self) -> Vec<(Option<u32>, String, bool, Vec<u32>)> {
        let known = |j: &JobView| j.group.filter(|g| self.state.groups.iter().any(|x| x.id == *g));
        let of = |g: Option<u32>| self.state.jobs.iter().filter(|j| known(j) == g).map(|j| j.id).collect::<Vec<_>>();
        let mut groups = self.state.groups.clone();
        groups.sort_by_key(|g| g.name.to_lowercase());
        let mut out: Vec<_> = groups.into_iter().map(|g| (Some(g.id), g.name, g.collapsed, of(Some(g.id)))).collect();
        let rest = of(None);
        if !rest.is_empty() {
            out.push((None, t("Ohne Gruppe", "No group").into(), self.ungrouped_closed && !out.is_empty(), rest));
        }
        out
    }

    /// Sichtbare Jobs in der Reihenfolge der Ansichten.
    pub fn sorted_jobs(&self) -> Vec<u32> {
        self.sections().into_iter().filter(|s| !s.2).flat_map(|s| s.3).collect()
    }

    fn toggle_group(&mut self, id: Option<u32>) {
        match self.state.groups.iter_mut().find(|g| Some(g.id) == id) {
            Some(g) => {
                g.collapsed ^= true;
                let (id, closed) = (g.id, g.collapsed);
                self.bg.run(
                    move |s| commands::set_group_collapsed_impl(s, id, closed),
                    |app, r| {
                        if let Err(e) = r {
                            app.error(&e);
                        }
                    },
                );
            }
            None => self.ungrouped_closed ^= true,
        }
    }

    pub fn job_menu(&mut self, ui: &mut Ui, j: &JobView) {
        if Item::new(Art::Play, t("Starten", "Start")).key("F9").why(self.blocked(j, false)).show(ui) {
            self.start_run(j.id, false);
        }
        if Item::new(Art::View, t("Probelauf", "Dry run")).key("F8").why(self.blocked(j, true)).show(ui) {
            self.start_run(j.id, true);
        }
        if Item::new(Art::Stop, t("Abbrechen", "Cancel")).enabled(self.run_of(j.id).is_some()).show(ui) {
            self.cancel_run(j.id);
        }
        ui.separator();
        if Item::new(Art::Edit, t("Bearbeiten...", "Edit...")).key("F4").show(ui) {
            self.edit_job(j.id);
        }
        if item(ui, Art::Copy, t("Duplizieren...", "Duplicate...")) {
            self.duplicate_job(j.id);
        }
        if Item::new(Art::Trash, t("Löschen", "Delete")).key(t("Entf", "Del")).enabled(!self.is_running(j)).show(ui) {
            self.delete_job(j.id);
        }
        ui.separator();
        if self.settings.core.view != View::List && item(ui, Art::History, t("Details und Verlauf", "Details and history")) {
            (self.selected, self.settings.core.view) = (Some(j.id), View::List);
        }
        let log = j.last_run.as_ref().map(|r| r.log.clone()).filter(|l| !l.is_empty());
        if Item::new(Art::Logbook, t("Letztes Log öffnen", "Open last log")).enabled(log.is_some()).show(ui) {
            self.open_log(log.unwrap_or_default());
        }
        let local = j.target.remote.is_none();
        if Item::new(Art::Image, t("Ordnersymbole im Ziel reparieren", "Repair folder icons on the target")).enabled(local).show(ui) {
            self.repair_icons(j.id);
        }
        ui.separator();
        if item(ui, j.enabled.then_some(Art::Check), t("Aktiv", "Active")) {
            self.set_enabled(j.id, !j.enabled);
        }
    }

    pub fn jobs(&mut self, ui: &mut Ui) {
        let pal = theme::current(ui.ctx());
        if self.state.jobs.is_empty() && self.state.groups.is_empty() {
            let mut new = false;
            grid::empty(ui, Art::Sync, t("Noch keine Jobs angelegt.", "No jobs yet."), |ui| {
                new = ui::icon_button(ui, Art::Add, t("Neuer Job", "New job"), true).clicked();
                crate::edition::no_jobs(self, ui);
            });
            if new {
                self.new_job(None);
            }
            return;
        }
        let mut hits = Hits::default();
        match self.settings.core.view {
            View::List => {
                self.tree(ui, &pal, &mut hits);
                CentralPanel::default().frame(Frame::new().fill(pal.bg).inner_margin(14)).show(ui, |ui| self.detail(ui, &pal));
            }
            View::Tiles => {
                CentralPanel::default().frame(Frame::new().fill(pal.bg).inner_margin(12)).show(ui, |ui| self.tiles(ui, &pal, &mut hits));
            }
            View::Table => {
                CentralPanel::default().frame(Frame::new().fill(pal.grid_bg)).show(ui, |ui| self.table(ui, &pal, &mut hits));
            }
        }
        if let Some((id, on)) = hits.toggle {
            self.set_enabled(id, on);
        } else if let Some(id) = hits.edit {
            self.selected = Some(id);
            self.edit_job(id);
        } else if hits.select.is_some() {
            self.selected = hits.select;
        }
    }

    /// Kopf einer Gruppe; ein Klick klappt sie zu, rechts gibt es Umbenennen und Löschen.
    fn group_row(&mut self, ui: &mut Ui, id: Option<u32>, name: &str, closed: bool, count: usize) {
        let (r, resp, pal) = grid::row(ui, 26.0, false, name);
        let c = r.left_center() + vec2(11.0, 0.0);
        let tri = if closed { vec![c + vec2(-2.0, -4.0), c + vec2(3.0, 0.0), c + vec2(-2.0, 4.0)] } else { vec![c + vec2(-4.0, -2.0), c + vec2(4.0, -2.0), c + vec2(0.0, 3.0)] };
        ui.painter().add(egui::Shape::convex_polygon(tri, pal.text_weak, Stroke::NONE));
        grid::icon(ui, Art::Folder, r.left_center() + vec2(20.0, 0.0), true);
        let inner = Rect::from_min_max(r.min + vec2(41.0, 0.0), r.max - vec2(12.0, 0.0));
        grid::text(ui, inner, Align2::LEFT_CENTER, name, theme::bold(grid::body(ui).size), pal.text);
        grid::text(ui, inner, Align2::RIGHT_CENTER, &count.to_string(), grid::small(ui), pal.text_weak);
        if resp.clicked() {
            self.toggle_group(id);
        }
        let Some(group) = id.and_then(|id| self.state.groups.iter().find(|g| g.id == id).cloned()) else { return };
        resp.context_menu(|ui| {
            if item(ui, Art::New, t("Neuer Job in dieser Gruppe...", "New job in this group...")) {
                self.new_job(Some(group.id));
            }
            if item(ui, Art::Rename, t("Umbenennen...", "Rename...")) {
                self.dialog = Some(Dialog::group(Some(&group)));
            }
            if item(ui, Art::Trash, t("Gruppe löschen", "Delete group")) {
                let text = tf("Gruppe {} löschen? Die Jobs bleiben erhalten und stehen danach ohne Gruppe da.", "Delete group {}? The jobs are kept and end up without a group.", &[&group.name]);
                let id = group.id;
                self.ask(t("Gruppe löschen", "Delete group"), text, Art::Trash, move |app| app.act(move |s| commands::delete_group_impl(s, id)));
            }
        });
    }

    /// Zeichnet alle Abschnitte: Kopf je Gruppe (außer es gibt keine), darunter `row` je Job.
    fn each(&mut self, ui: &mut Ui, mut row: impl FnMut(&mut App, &mut Ui, &JobView)) {
        let grouped = !self.state.groups.is_empty();
        for (id, name, closed, jobs) in self.sections() {
            if grouped {
                self.group_row(ui, id, &name, closed, jobs.len());
            }
            for j in jobs.iter().filter(|_| !closed) {
                if let Some(j) = self.state.jobs.iter().find(|x| x.id == *j).cloned() {
                    row(self, ui, &j);
                }
            }
        }
    }

    fn tree(&mut self, ui: &mut Ui, pal: &Palette, hits: &mut Hits) {
        let width = self.settings.core.side_width.map_or(268.0, |w| w as f32);
        let out = egui::Panel::left("jobs").resizable(true).default_size(width).min_size(200.0).frame(Frame::new().fill(pal.tree_bg)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.each(ui, |app, ui, j| app.tree_job(ui, j, hits)));
        });
        self.settings.core.side_width = Some(out.response.rect.width().round() as u32);
    }

    fn tree_job(&mut self, ui: &mut Ui, j: &JobView, hits: &mut Hits) {
        let on = Some(j.id) == self.selected;
        let next = Self::schedule_line(j).filter(|_| j.enabled);
        let (r, resp, pal) = grid::row(ui, if next.is_some() { 56.0 } else { 41.0 }, on, &j.name);
        let st = self.state(j, &pal);
        let pick = |c| if on { pal.select_text } else { c };
        let line = |n: f32, right: f32| Rect::from_min_max(pos2(r.left() + 41.0, r.top() + 4.0 + n), pos2(r.right() - right, r.top() + 21.0 + n));
        ui::paint_mark(ui.painter(), pos2(r.left() + 28.0, r.top() + 13.0), 4.5, st.mark, pick(st.color));
        grid::text(ui, line(0.0, 46.0), Align2::LEFT_CENTER, &j.name, grid::body(ui), pick(if j.enabled { pal.text } else { pal.text_weak }));
        grid::text(ui, line(16.0, 8.0), Align2::LEFT_CENTER, &st.text, grid::small(ui), pick(st.color));
        if let Some((n, warn)) = &next {
            grid::text(ui, line(31.0, 8.0), Align2::LEFT_CENTER, n, grid::small(ui), pick(if *warn { pal.warn } else { pal.text_weak }));
        }
        let sw = Rect::from_min_size(pos2(r.right() - 38.0, r.top() + 6.0), vec2(26.0, 14.0));
        self.row_hits(ui, j, &resp, sw, &pal, hits);
        if let Some((n, true)) = next {
            resp.on_hover_text(n);
        }
    }

    /// Schalter, Klick, Doppelklick und Kontextmenü einer Zeile oder Kachel.
    fn row_hits(&mut self, ui: &mut Ui, j: &JobView, resp: &egui::Response, sw: Rect, pal: &Palette, hits: &mut Hits) {
        grid::switch(ui, sw, j.enabled, pal);
        let s = ui.interact(sw.expand(3.0), resp.id.with("aktiv"), Sense::click()).on_hover_text(t("Aktiv", "Active"));
        s.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, j.enabled, tf("{} aktiv", "{} active", &[&j.name])));
        if s.clicked() {
            hits.toggle = Some((j.id, !j.enabled));
        } else if resp.double_clicked() {
            hits.edit = Some(j.id);
        } else if resp.clicked() || resp.secondary_clicked() {
            hits.select = Some(j.id);
        }
        resp.context_menu(|ui| self.job_menu(ui, j));
    }

    fn detail(&mut self, ui: &mut Ui, pal: &Palette) {
        let Some(j) = self.job().cloned() else {
            ui.colored_label(pal.text_weak, t("Wähle links einen Job.", "Pick a job on the left."));
            return;
        };
        let st = self.state(&j, pal);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
        let w = grid::text(ui, r.with_max_x(r.right() - 56.0), Align2::LEFT_CENTER, &j.name, theme::bold(19.0), pal.text);
        Self::badge(ui, pos2(r.left() + w + 50.0, r.center().y), &j, pal);
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(pal.text_weak, t("Quelle", "Source"));
            ui.label(format::endpoint(&j.source, &self.state.remotes));
            ui.colored_label(pal.text_weak, t("nach", "to"));
            ui.label(format::endpoint(&j.target, &self.state.remotes));
        });
        if j.mode == Mode::Sync {
            ui.colored_label(pal.danger, t("Löscht auf dem Ziel, was in der Quelle fehlt.", "Deletes files on the target that are missing in the source."));
            if !j.fingerprint_ok {
                ui.colored_label(pal.warn, t("Vor dem nächsten Lauf braucht der Job einen freigegebenen Probelauf.", "The job needs an approved dry run before the next run."));
            }
        }
        if let Some((n, warn)) = Self::schedule_line(&j) {
            ui.colored_label(if warn { pal.warn } else { pal.text_weak }, n);
        }
        let mismatch = |e: &str| e.contains("knownhosts: key mismatch") || e.to_lowercase().contains("host key mismatch");
        if j.last_run.as_ref().and_then(|r| r.last_error.as_deref()).is_some_and(mismatch) && !self.is_running(&j) {
            ui.colored_label(pal.danger, t("Der Server zeigt einen anderen Host-Key als gespeichert. Prüfe das Remote, bevor du ihm wieder vertraust.", "The server shows a different host key than stored. Check the remote before you trust it again."));
        }
        ui.add_space(4.0);
        if self.is_running(&j) {
            ui::group_box(ui, t("Laufender Job", "Running job"), |ui| {
                let s = self.live.get(&j.id).filter(|l| !l.done).and_then(|l| l.stats.clone());
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 12.0), Sense::hover());
                grid::progress(ui, r, s.as_ref().and_then(format::share).unwrap_or(0.0), pal);
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(st.color, &st.text);
                    let Some(s) = s else { return };
                    ui.separator();
                    ui.label(tf("{} von {}", "{} of {}", &[&size(s.bytes), &size(s.total_bytes)]));
                    ui.separator();
                    ui.label(tf("{} von {} Dateien", "{} of {} files", &[&s.transfers.to_string(), &s.total_transfers.to_string()]));
                    ui.separator();
                    ui.label(format!("{}/s", size(s.speed.max(0.0) as u64)));
                    if let Some(e) = s.eta {
                        ui.separator();
                        ui.label(tf("noch {}", "{} left", &[&format::eta(e)]));
                    }
                });
            });
            ui.add_space(4.0);
        }
        ui.label(egui::RichText::new(t("Letzte Läufe", "Recent runs")).font(theme::bold(grid::body(ui).size)));
        if self.history.is_empty() {
            ui.colored_label(pal.text_weak, t("Noch keine Läufe.", "No runs yet."));
            return;
        }
        let rows = self.history.clone();
        Frame::new().fill(pal.grid_bg).stroke(Stroke::new(1.0, pal.border)).inner_margin(1).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let cols = [
                Col(t("Beginn", "Started"), 0.0, false),
                Col(t("Ergebnis", "Result"), 130.0, false),
                Col(t("Art", "Kind"), 100.0, false),
                Col(t("Dateien", "Files"), 80.0, true),
                Col(t("Größe", "Size"), 90.0, true),
                Col(t("Gelöscht", "Deleted"), 80.0, true),
                Col(t("Fehler", "Errors"), 70.0, true),
            ];
            grid::header(ui, &cols);
            egui::ScrollArea::vertical().id_salt(j.id).auto_shrink([false, true]).max_height(ui.available_height() - 2.0).show(ui, |ui| {
                for run in &rows {
                    self.run_row(ui, run, &cols);
                }
            });
        });
    }

    fn run_row(&mut self, ui: &mut Ui, run: &RunRecord, cols: &[Col]) {
        let (r, resp, pal) = grid::row(ui, grid::ROW, false, &format::when(run.started));
        let c: Vec<Rect> = grid::cells(r, cols).iter().map(|c| c.shrink2(vec2(6.0, 0.0))).collect();
        let (mark, col, name) = match run.outcome {
            Outcome::Ok => (Mark::On, pal.ok, "ok"),
            Outcome::Failed => (Mark::Bad, pal.danger, t("Fehler", "error")),
            Outcome::Cancelled => (Mark::Off, pal.warn, t("abgebrochen", "cancelled")),
            Outcome::Skipped => (Mark::Off, pal.text_weak, t("übersprungen", "skipped")),
        };
        grid::text(ui, c[0], Align2::LEFT_CENTER, &format::when(run.started), grid::body(ui), pal.text);
        ui::paint_mark(ui.painter(), c[1].left_center() + vec2(5.0, 0.0), 4.0, mark, col);
        grid::text(ui, c[1].with_min_x(c[1].left() + 16.0), Align2::LEFT_CENTER, name, grid::body(ui), col);
        let kind = if run.dry_run {
            t("Probelauf", "dry run")
        } else if run.trigger == Trigger::Scheduled {
            t("geplant", "scheduled")
        } else {
            t("von Hand", "manual")
        };
        grid::text(ui, c[2], Align2::LEFT_CENTER, kind, grid::body(ui), pal.text_weak);
        if run.outcome != Outcome::Skipped {
            for (cell, v) in c[3..].iter().zip([run.files.to_string(), size(run.bytes), run.deleted.to_string(), run.errors.to_string()]) {
                grid::text(ui, *cell, Align2::RIGHT_CENTER, &v, grid::body(ui), pal.text);
            }
        }
        let why = run.reason.as_deref().map(texts::text).or_else(|| run.last_error.clone());
        let has_log = !run.log.is_empty();
        if resp.double_clicked() && has_log {
            self.open_log(run.log.clone());
        }
        let resp = match why {
            Some(w) => resp.on_hover_text(w),
            None => resp,
        };
        resp.context_menu(|ui| {
            if run.dry_run && run.outcome != Outcome::Cancelled && item(ui, Art::View, t("Bericht zeigen...", "Show report...")) {
                self.open_report(run.clone());
            }
            if Item::new(Art::Logbook, t("Log öffnen", "Open log")).enabled(has_log).show(ui) {
                self.open_log(run.log.clone());
            }
            if item(ui, Art::Trash, t("Aus dem Verlauf löschen", "Delete from history")) {
                let (job, id) = (run.job_id, run.run_id.clone());
                self.ask(t("Lauf löschen?", "Delete run?"), t("Der Eintrag im Verlauf und seine Logdatei werden gelöscht.", "The history entry and its log file will be deleted."), Art::Trash, move |app| {
                    app.act(move |s| commands::delete_run_impl(s, job, id));
                    app.reload_history();
                });
            }
        });
    }

    fn tiles(&mut self, ui: &mut Ui, pal: &Palette, hits: &mut Hits) {
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for (id, name, closed, jobs) in self.sections() {
                if !self.state.groups.is_empty() {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    self.group_row(ui, id, &name, closed, jobs.len());
                    ui.add_space(6.0);
                }
                if closed {
                    continue;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
                    for j in self.state.jobs.iter().filter(|j| jobs.contains(&j.id)).cloned().collect::<Vec<_>>() {
                        self.tile(ui, &j, pal, hits);
                    }
                });
                ui.add_space(8.0);
            }
        });
    }

    fn tile(&mut self, ui: &mut Ui, j: &JobView, pal: &Palette, hits: &mut Hits) {
        let (r, resp) = ui.allocate_exact_size(vec2(278.0, 118.0), Sense::click());
        let on = Some(j.id) == self.selected;
        ui::name_option(&resp, true, on, &j.name);
        ui.painter().rect(r, 3.0, pal.grid_bg, Stroke::new(if on { 2.0 } else { 1.0 }, if on { pal.accent } else { pal.border }), StrokeKind::Inside);
        let line = |y: f32| Rect::from_min_size(r.min + vec2(12.0, y), vec2(r.width() - 24.0, 18.0));
        let st = self.state(j, pal);
        grid::text(ui, line(9.0).with_max_x(r.right() - 95.0), Align2::LEFT_CENTER, &j.name, theme::bold(14.0), if j.enabled { pal.text } else { pal.text_weak });
        Self::badge(ui, pos2(r.right() - 46.0, r.top() + 18.0), j, pal);
        grid::text(ui, line(31.0), Align2::LEFT_CENTER, &format::endpoint(&j.source, &self.state.remotes), grid::small(ui), pal.text_weak);
        grid::text(ui, line(47.0), Align2::LEFT_CENTER, &tf("nach {}", "to {}", &[&format::endpoint(&j.target, &self.state.remotes)]), grid::small(ui), pal.text_weak);
        let running = self.is_running(j);
        if running {
            let share = self.live.get(&j.id).and_then(|l| l.stats.as_ref()).and_then(format::share);
            grid::progress(ui, Rect::from_min_size(r.min + vec2(12.0, 71.0), vec2(r.width() - 24.0, 6.0)), share.unwrap_or(0.0), pal);
        } else if let Some((n, warn)) = Self::schedule_line(j) {
            grid::text(ui, line(65.0), Align2::LEFT_CENTER, &n, grid::small(ui), if warn { pal.warn } else { pal.text_weak });
        }
        ui::paint_mark(ui.painter(), pos2(r.left() + 17.0, r.bottom() - 20.0), 4.0, st.mark, st.color);
        self.row_hits(ui, j, &resp, Rect::from_min_size(pos2(r.right() - 38.0, r.top() + 11.0), vec2(26.0, 14.0)), pal, hits);
        let button = Rect::from_min_max(pos2(r.right() - 102.0, r.bottom() - 31.0), r.right_bottom() - vec2(10.0, 9.0));
        let mut b = ui.new_child(egui::UiBuilder::new().id_salt(j.id).max_rect(button).layout(egui::Layout::right_to_left(egui::Align::Center)));
        // Ein sync ohne Freigabe bietet gleich den Probelauf an
        let dry = j.mode == Mode::Sync && !j.fingerprint_ok;
        if running {
            if ui::icon_button_w(&mut b, Art::Stop, t("Abbrechen", "Cancel"), self.run_of(j.id).is_some(), 80.0).clicked() {
                self.cancel_run(j.id);
            }
        } else {
            let why = self.blocked(j, dry);
            let (art, name) = if dry { (Art::View, t("Probelauf", "Dry run")) } else { (Art::Play, t("Starten", "Start")) };
            if ui::why(ui::icon_button_w(&mut b, art, name, why.is_none(), 80.0), why).clicked() {
                self.start_run(j.id, dry);
                hits.select = Some(j.id);
            }
        }
        // Erst nach dem Knopf: der ist je nach Sprache verschieden breit
        let left = b.min_rect().left().min(button.left());
        grid::text(ui, Rect::from_min_max(pos2(r.left() + 28.0, r.bottom() - 30.0), pos2(left - 4.0, r.bottom() - 10.0)), Align2::LEFT_CENTER, &st.text, grid::small(ui), st.color);
    }

    fn table(&mut self, ui: &mut Ui, pal: &Palette, hits: &mut Hits) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let cols = [
            Col(t("Job", "Job"), 190.0, false),
            Col(t("Modus", "Mode"), 64.0, false),
            Col(t("Quelle", "Source"), 0.0, false),
            Col(t("Ziel", "Target"), 0.0, false),
            Col(t("Stand", "State"), 185.0, false),
            Col(t("Zeitplan", "Schedule"), 190.0, false),
            Col(t("Aktiv", "Active"), 60.0, false),
        ];
        grid::header(ui, &cols);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            self.each(ui, |app, ui, j| {
                let on = Some(j.id) == app.selected;
                let (r, resp, _) = grid::row(ui, 26.0, on, &j.name);
                let c: Vec<Rect> = grid::cells(r, &cols).iter().map(|c| c.shrink2(vec2(6.0, 0.0))).collect();
                let st = app.state(j, pal);
                let pick = |c| if on { pal.select_text } else { c };
                let col = pick(if j.enabled { pal.text } else { pal.text_weak });
                grid::text(ui, c[0].with_min_x(c[0].left() + if app.state.groups.is_empty() { 0.0 } else { 35.0 }), Align2::LEFT_CENTER, &j.name, grid::body(ui), col);
                Self::badge(ui, pos2(c[1].left() + 40.0, r.center().y), j, pal);
                grid::text(ui, c[2], Align2::LEFT_CENTER, &format::endpoint(&j.source, &app.state.remotes), grid::body(ui), col);
                grid::text(ui, c[3], Align2::LEFT_CENTER, &format::endpoint(&j.target, &app.state.remotes), grid::body(ui), col);
                ui::paint_mark(ui.painter(), c[4].left_center() + vec2(5.0, 0.0), 4.0, st.mark, pick(st.color));
                grid::text(ui, c[4].with_min_x(c[4].left() + 16.0), Align2::LEFT_CENTER, &st.text, grid::body(ui), pick(st.color));
                if let Some((n, warn)) = Self::schedule_line(j) {
                    grid::text(ui, c[5], Align2::LEFT_CENTER, &n, grid::body(ui), if warn { pick(pal.warn) } else { col });
                }
                app.row_hits(ui, j, &resp, Rect::from_center_size(c[6].center(), vec2(26.0, 14.0)), pal, hits);
            });
        });
    }

    // ---- Remotes ----

    pub fn delete_remote(&mut self, id: u32) {
        let Some(r) = self.state.remotes.iter().find(|r| r.id == id) else { return };
        let text = tf("{} wird gelöscht. Jobs, die es noch benutzen, verhindern das.", "{} will be deleted. Jobs still using it prevent this.", &[&r.name]);
        self.ask(t("Remote löschen?", "Delete remote?"), text, Art::Trash, move |app| app.act(move |s| commands::delete_remote_impl(s, id)));
    }

    pub fn remote_tools(&mut self, ui: &mut Ui) {
        if ui::tool_button(ui, Art::Add, t("Neues Remote", "New remote"), false).clicked() {
            self.new_remote();
        }
        let Some(id) = self.remote else { return };
        if ui::tool_button(ui, Art::Edit, t("Bearbeiten", "Edit"), false).clicked() {
            self.edit_remote(id);
        }
        if ui::tool_button(ui, Art::Pulse, t("Verbindung testen", "Test connection"), false).clicked() {
            self.test_remote(id);
        }
        if ui::tool_button(ui, Art::Trash, t("Löschen", "Delete"), false).clicked() {
            self.delete_remote(id);
        }
    }

    pub fn remotes(&mut self, ui: &mut Ui) {
        let pal = theme::current(ui.ctx());
        if self.state.remotes.is_empty() {
            let mut new = false;
            grid::empty(ui, Art::Hosts, t("Noch keine Remotes. Ein Remote ist ein Server oder Online-Speicher, mit dem Jobs abgleichen.", "No remotes yet. A remote is a server or online storage that jobs sync with."), |ui| {
                new = ui::icon_button(ui, Art::Add, t("Neues Remote", "New remote"), true).clicked();
            });
            if new {
                self.new_remote();
            }
            return;
        }
        CentralPanel::default().frame(Frame::new().fill(pal.grid_bg)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let cols = [Col(t("Name", "Name"), 200.0, false), Col(t("Art", "Type"), 120.0, false), Col(t("Adresse", "Address"), 0.0, false), Col(t("Benutzer", "User"), 160.0, false), Col(t("Genutzt von", "Used by"), 220.0, false)];
            grid::header(ui, &cols);
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let mut all = self.state.remotes.clone();
                all.sort_by_key(|r| r.name.to_lowercase());
                for m in all {
                    let on = Some(m.id) == self.remote;
                    let (r, resp, pal) = grid::row(ui, 26.0, on, &m.name);
                    let c: Vec<Rect> = grid::cells(r, &cols).iter().map(|c| c.shrink2(vec2(6.0, 0.0))).collect();
                    let col = if on { pal.select_text } else { pal.text };
                    let art = match m.backend.as_str() {
                        "sftp" => Art::Terminal,
                        "webdav" => Art::Globe,
                        _ => Art::Host,
                    };
                    grid::icon(ui, art, c[0].left_center(), true);
                    grid::text(ui, c[0].with_min_x(c[0].left() + 23.0), Align2::LEFT_CENTER, &m.name, grid::body(ui), col);
                    let mut address = ["host", "url", "endpoint", "provider"].iter().find_map(|k| m.fields.get(*k)).cloned().unwrap_or_default();
                    if let Some(p) = m.fields.get("port") {
                        address = format!("{address}:{p}");
                    }
                    let used: Vec<&str> = self.state.jobs.iter().filter(|j| j.source.remote == Some(m.id) || j.target.remote == Some(m.id)).map(|j| j.name.as_str()).collect();
                    for (cell, v) in c[1..].iter().zip([format::backend(&m.backend), &address, m.fields.get("user").map_or("", |s| s), &used.join(", ")]) {
                        grid::text(ui, *cell, Align2::LEFT_CENTER, v, grid::body(ui), col);
                    }
                    match self.tested.get(&m.id) {
                        Some(false) => ui::paint_mark(ui.painter(), pos2(c[0].right() - 8.0, r.center().y), 4.0, Mark::Half, pal.accent),
                        Some(true) => ui::paint_mark(ui.painter(), pos2(c[0].right() - 8.0, r.center().y), 4.0, Mark::On, pal.ok),
                        None => {}
                    }
                    if resp.clicked() || resp.secondary_clicked() {
                        self.remote = Some(m.id);
                    }
                    if resp.double_clicked() {
                        self.edit_remote(m.id);
                    }
                    resp.context_menu(|ui| {
                        if Item::new(Art::Edit, t("Bearbeiten...", "Edit...")).key("F4").show(ui) {
                            self.edit_remote(m.id);
                        }
                        if item(ui, Art::Pulse, t("Verbindung testen", "Test connection")) {
                            self.test_remote(m.id);
                        }
                        if Item::new(Art::Trash, t("Löschen", "Delete")).key(t("Entf", "Del")).show(ui) {
                            self.delete_remote(m.id);
                        }
                    });
                }
            });
        });
    }
}
