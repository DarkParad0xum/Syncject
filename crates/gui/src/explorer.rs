//! Seite "Explorer": zwei Spalten, jede zeigt diesen PC oder ein Remote. Auswählen, ziehen, kopieren,
//! umbenennen, löschen, dazu die Übertragungen und die Frage nach geänderten Dateien.

use std::collections::{BTreeSet, VecDeque};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align2, CentralPanel, Frame, Id, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, TextEdit, Ui};
use syncject_app::i18n::{t, tf};
use frameject::look::Art;
use frameject::menu::{item, Item as MenuItem};
use frameject::{dialog, theme, ui};
use syncject_app::explorer_cmd::{self, SideView, TransferView};
use syncject_app::explorer_open::{self, EditedView};
use syncject_app::state::AppState;
use syncject_core::error::{CoreError, Result};
use syncject_core::explorer::{check_transfer, join, parent, Entry, Side};
use syncject_core::model::{Endpoint, ExplorerSettings, SideState};

use crate::app::{App, Page};
use crate::dialogs::{self, Dialog};
use crate::grid::{self, Col};
use crate::{format, texts};

const ROW: f32 = 22.0;
/// Name und Ordner ja oder nein, wie der Kern es erwartet.
type Item = (String, bool);
/// Seite und Ordner.
type Place = (Option<u32>, String);

fn side(remote: Option<u32>) -> Side {
    Side { remote }
}

/// `*` und `?` als Muster auf den ganzen Namen, ohne Groß und klein.
fn name_matches(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.to_lowercase().chars().collect(), name.to_lowercase().chars().collect());
    let (mut i, mut j, mut star) = (0, 0, None);
    while j < n.len() {
        if i < p.len() && p[i] == '*' {
            star = Some((i, j));
            i += 1;
        } else if i < p.len() && (p[i] == '?' || p[i] == n[j]) {
            (i, j) = (i + 1, j + 1);
        } else if let Some((s, at)) = star {
            (i, j, star) = (s + 1, at + 1, Some((s, at + 1)));
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

fn is_hidden(e: &Entry, o: &ExplorerSettings) -> bool {
    (o.hide_system && (e.system || o.hidden.iter().any(|p| name_matches(p, &e.name)))) || (o.hide_dot && e.name.starts_with('.'))
}

// ---- Eine Spalte ----

#[derive(Default)]
pub struct Pane {
    remote: Option<u32>,
    path: String,
    /// Was gerade in die Adresse getippt wird
    typed: Option<String>,
    /// Sichtbare Einträge, bei Laufwerken als Ordner
    shown: Vec<Entry>,
    entries: Vec<Entry>,
    /// "Dieser PC" ohne Pfad zeigt die Laufwerke
    drives: bool,
    /// Einstellung, zu der `shown` passt
    filter: Option<(bool, ExplorerSettings)>,
    loading: bool,
    nr: u64,
    error: Option<CoreError>,
    selected: BTreeSet<String>,
    anchor: Option<String>,
    lead: Option<String>,
    scroll: bool,
    renaming: Option<Rename>,
    /// Fläche und Ordnerzeilen aus dem letzten Bild, als Ziele beim Ziehen
    area: Option<Rect>,
    folders: Vec<(Rect, String)>,
    page: usize,
}

struct Rename {
    old: String,
    new: String,
    fresh: bool,
}

impl Pane {
    fn apply_filter(&mut self, show_all: bool, o: &ExplorerSettings) {
        if self.filter.as_ref().is_some_and(|f| f.0 == show_all && f.1.hidden == o.hidden && f.1.hide_system == o.hide_system && f.1.hide_dot == o.hide_dot) {
            return;
        }
        self.filter = Some((show_all, o.clone()));
        self.shown = self.entries.iter().filter(|e| self.drives || show_all || !is_hidden(e, o)).cloned().collect();
        let names: BTreeSet<&str> = self.shown.iter().map(|e| e.name.as_str()).collect();
        self.selected.retain(|n| names.contains(n.as_str()));
    }

    fn at(&self, name: &str) -> Option<usize> {
        self.shown.iter().position(|e| e.name == name)
    }

    fn range(&self, a: usize, b: usize) -> BTreeSet<String> {
        self.shown[a.min(b)..=a.max(b)].iter().map(|e| e.name.clone()).collect()
    }

    /// Klick auf eine Zeile: allein, mit Strg dazu oder weg, mit Umschalt bis hier.
    fn select(&mut self, name: &str, ctrl: bool, shift: bool) {
        let Some(i) = self.at(name) else { return };
        match self.anchor.as_deref().and_then(|a| self.at(a)).filter(|_| shift) {
            Some(a) => self.selected = self.range(a, i),
            None => {
                if !ctrl {
                    self.selected = BTreeSet::from([name.to_string()]);
                } else if !self.selected.remove(name) {
                    self.selected.insert(name.into());
                }
                self.anchor = Some(name.into());
            }
        }
        self.lead = Some(name.into());
    }

    /// Pfeile, Bild auf und ab, Pos1 und Ende.
    fn step(&mut self, by: isize, shift: bool) {
        let Some(last) = self.shown.len().checked_sub(1) else { return };
        let from = self.lead.as_deref().and_then(|l| self.at(l));
        let to = match from {
            None if by == isize::MAX => last,
            None => 0,
            Some(i) => i.saturating_add_signed(by).min(last),
        };
        let anchor = self.anchor.as_deref().and_then(|a| self.at(a)).or(from).unwrap_or(to);
        let name = self.shown[to].name.clone();
        if shift {
            self.selected = self.range(anchor, to);
            self.anchor = Some(self.shown[anchor].name.clone());
        } else {
            self.selected = BTreeSet::from([name.clone()]);
            self.anchor = Some(name.clone());
        }
        (self.lead, self.scroll) = (Some(name), true);
    }

    /// Ausgewählte Einträge in der Reihenfolge der Liste.
    fn items(&self) -> Vec<Item> {
        self.shown.iter().filter(|e| self.selected.contains(&e.name)).map(|e| (e.name.clone(), e.is_dir)).collect()
    }

    fn place(&self) -> Place {
        (self.remote, self.path.clone())
    }

    fn inside(&self, name: &str) -> String {
        if self.drives { name.into() } else { join(&side(self.remote), &self.path, name) }
    }

    fn up(&self) -> Option<String> {
        parent(&side(self.remote), &self.path)
    }

    /// Lässt sich mit den Einträgen gerade etwas anfangen?
    fn ready(&self) -> bool {
        !self.drives && !self.loading && self.error.is_none()
    }
}

// ---- Aufträge ----

/// Ein Kopier- oder Verschiebeauftrag, bevor er startet.
#[derive(Clone)]
pub enum Work {
    Transfer { from: Place, to: Place, items: Vec<Item>, mv: bool },
    Upload { paths: Vec<String>, to: Place },
    Download { from: Place, items: Vec<Item>, dir: String },
}

impl Work {
    fn target(&self) -> Place {
        match self {
            Work::Transfer { to, .. } | Work::Upload { to, .. } => to.clone(),
            Work::Download { dir, .. } => (None, dir.clone()),
        }
    }

    fn names(&self) -> Vec<String> {
        match self {
            Work::Transfer { items, .. } | Work::Download { items, .. } => items.iter().map(|i| i.0.clone()).collect(),
            Work::Upload { paths, .. } => paths.iter().filter_map(|p| Some(std::path::Path::new(p).file_name()?.to_string_lossy().into_owned())).collect(),
        }
    }

    /// Namen, die es im Ziel schon gibt, auch ausgeblendete: sonst würde Unsichtbares überschrieben.
    fn clashes(&self, s: &AppState) -> Result<Vec<String>> {
        if let Work::Transfer { from, to, items, .. } = self {
            check_transfer((&side(from.0), &from.1), (&side(to.0), &to.1), items)?;
        }
        let (remote, path) = self.target();
        let there: BTreeSet<String> = explorer_cmd::explorer_list_impl(s, remote, path)?.entries.iter().map(|e| e.name.to_lowercase()).collect();
        Ok(self.names().into_iter().filter(|n| there.contains(&n.to_lowercase())).collect())
    }

    fn start(self, s: &AppState, only_new: bool) -> Result<()> {
        match self {
            Work::Transfer { from, to, items, mv } => explorer_cmd::explorer_transfer_impl(s, from.0, from.1, to.0, to.1, items, mv, only_new).map(|_| ()),
            Work::Upload { paths, to } => explorer_cmd::explorer_upload_impl(s, paths, to.0, to.1, only_new).map(|_| ()),
            Work::Download { from, items, dir } => explorer_cmd::explorer_download_impl(s, from.0, from.1, items, dir, only_new).map(|_| ()),
        }
    }
}

/// Fragen des Explorers mit eigenem Dialog.
pub enum Question {
    /// Im Ziel gibt es schon gleichnamige Einträge
    Conflict { work: Work, names: Vec<String> },
    /// Neuer Ordner. Der Ort steht fest, auch wenn die Spalte inzwischen woanders ist
    Mkdir { at: Place, name: String, fresh: bool },
    /// "Verschieben nach": Ziel auf derselben Seite, eingetippt
    MoveTo { from: Place, items: Vec<Item>, target: String, fresh: bool },
}

impl Question {
    pub fn show(&mut self, app: &mut App, ctx: &egui::Context) -> bool {
        let mut open = true;
        let enter = |ui: &Ui, r: &egui::Response| r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        match self {
            Question::Conflict { work, names } => {
                let mut act = None;
                dialog::titled(ctx, dialogs::window(ctx, "konflikt", 460.0), Art::Warning, t("Gibt es schon", "Already exists"), Some(&mut open), |ui| {
                    ui.set_width(460.0);
                    let mut list = names.iter().take(8).cloned().collect::<Vec<_>>().join(", ");
                    if names.len() > 8 {
                        list += &tf(" und {} weitere", " and {} more", &[&(names.len() - 8).to_string()]);
                    }
                    ui.label(tf("Im Ziel gibt es schon: {}", "The target already has: {}", &[&list]));
                    ui.label(egui::RichText::new(t("Bei Ordnern gilt die Wahl für jede Datei darin. Was nur im Ziel liegt, bleibt in jedem Fall.", "For folders the choice applies to every file inside. What only exists on the target is always kept.")).weak());
                    ui.add_space(8.0);
                    dialog::footer_row(ui, |ui| {
                        let b = dialog::button_group(ui, &[(&Art::Replace, t("Überschreiben", "Overwrite"), true), (&Art::Add, t("Nur neue", "Only new"), true), (&Art::Cancel, t("Abbrechen", "Cancel"), true)]);
                        act = b.iter().position(|b| b.clicked());
                    });
                });
                match act {
                    Some(2) => return false,
                    Some(n) => {
                        app.run_work(work.clone(), Some(n == 1));
                        return false;
                    }
                    None => {}
                }
            }
            Question::Mkdir { at, name, fresh } => {
                let mut go = false;
                let mut cancel = false;
                dialog::titled(ctx, dialogs::window(ctx, "ordner_neu", 340.0), Art::FolderAdd, t("Neuer Ordner", "New folder"), Some(&mut open), |ui| {
                    ui.set_width(340.0);
                    ui.label(t("Name", "Name"));
                    let r = ui.add(TextEdit::singleline(name).desired_width(332.0));
                    if std::mem::take(fresh) {
                        r.request_focus();
                    }
                    go = enter(ui, &r);
                    ui.add_space(8.0);
                    dialog::footer_row(ui, |ui| {
                        let (a, b) = dialog::main_and_cancel(ui, t("Anlegen", "Create"), !name.trim().is_empty(), t("Abbrechen", "Cancel"));
                        go = (go || a.clicked()) && !name.trim().is_empty();
                        cancel |= b.clicked();
                    });
                });
                open &= !cancel;
                if go {
                    let (at, name) = (at.clone(), name.trim().to_string());
                    app.change(at.clone(), move |s| explorer_cmd::explorer_mkdir_impl(s, at.0, at.1, name));
                    return false;
                }
            }
            Question::MoveTo { from, items, target, fresh } => {
                let mut go = false;
                let mut cancel = false;
                dialog::titled(ctx, dialogs::window(ctx, "verschieben", 460.0), Art::Move, t("Verschieben nach", "Move to"), Some(&mut open), |ui| {
                    ui.set_width(460.0);
                    let n = items.len();
                    ui.label(if n == 1 { tf("{} verschieben, Ordner auf derselben Seite:", "Move {}, folder on the same side:", &[&items[0].0]) } else { tf("{} Einträge verschieben, Ordner auf derselben Seite:", "Move {} entries, folder on the same side:", &[&n.to_string()]) });
                    let r = ui.add(TextEdit::singleline(target).desired_width(452.0));
                    if std::mem::take(fresh) {
                        r.request_focus();
                    }
                    go = enter(ui, &r);
                    ui.add_space(8.0);
                    dialog::footer_row(ui, |ui| {
                        let (a, b) = dialog::main_and_cancel(ui, t("Verschieben", "Move"), !target.trim().is_empty(), t("Abbrechen", "Cancel"));
                        go = (go || a.clicked()) && !target.trim().is_empty();
                        cancel |= b.clicked();
                    });
                });
                open &= !cancel;
                if go {
                    let to = (from.0, target.trim().to_string());
                    app.run_work(Work::Transfer { from: from.clone(), to, items: items.clone(), mv: true }, None);
                    return false;
                }
            }
        }
        open
    }
}

// ---- Zustand ----

/// Ziel unter dem Zeiger: Spalte und, auf einer Ordnerzeile, deren Name.
type Target = (usize, Option<String>);

struct Lasso {
    pane: usize,
    /// Start im Inhalt der Liste, damit der Rahmen beim Scrollen mitwandert
    start: Pos2,
    base: BTreeSet<String>,
}

pub struct Explorer {
    /// Ausgeblendetes trotzdem zeigen, nur für diese Sitzung
    pub show_all: bool,
    /// Ein Eingabefeld hat die Tasten
    pub typing: bool,
    /// Tab: zur anderen Spalte
    pub switch: bool,
    started: bool,
    sides: Vec<SideView>,
    /// Remotes, zu denen `sides` passt
    known: String,
    panes: [Pane; 2],
    active: usize,
    transfers: Vec<TransferView>,
    polling: bool,
    polled: Instant,
    /// Dateien, die gerade zum Öffnen geladen werden
    opening: usize,
    questions: VecDeque<Question>,
    /// Aus dieser Spalte wird gezogen
    drag: Option<usize>,
    lasso: Option<Lasso>,
    /// "Später" bei geänderten Dateien
    pub snoozed: BTreeSet<String>,
    uploading: bool,
}

impl Default for Explorer {
    fn default() -> Self {
        Explorer {
            show_all: false,
            typing: false,
            switch: false,
            started: false,
            sides: vec![],
            known: String::new(),
            panes: Default::default(),
            active: 0,
            transfers: vec![],
            polling: false,
            polled: Instant::now(),
            opening: 0,
            questions: VecDeque::new(),
            drag: None,
            lasso: None,
            snoozed: BTreeSet::new(),
            uploading: false,
        }
    }
}

impl Explorer {
    pub fn running(&self) -> usize {
        self.transfers.iter().filter(|t| !t.done).count()
    }

    pub fn busy(&self) -> bool {
        self.running() > 0
    }

    /// Für Fotos: beide Spalten mit festen Einträgen.
    pub fn example(sides: Vec<SideView>, panes: [(Place, Vec<Entry>); 2], marked: &[&str], transfers: Vec<TransferView>) -> Explorer {
        let panes = panes.map(|((remote, path), entries)| Pane { remote, path, entries, ..Default::default() });
        let mut x = Explorer { started: true, sides, panes, transfers, ..Default::default() };
        x.panes[0].selected = marked.iter().map(|m| m.to_string()).collect();
        x
    }

    fn target(&self, at: Pos2) -> Option<Target> {
        let i = self.panes.iter().position(|p| p.area.is_some_and(|a| a.contains(at)))?;
        Some((i, self.panes[i].folders.iter().find(|(r, _)| r.contains(at)).map(|f| f.1.clone())))
    }

    /// Was Loslassen über `target` täte: Ort und verschieben ja oder nein.
    fn drop_at(&self, from: usize, target: &Target, ctrl: bool, shift: bool) -> Option<(Place, bool)> {
        let (i, folder) = (target.0, target.1.as_deref());
        let p = &self.panes[i];
        match folder {
            Some(n) if i == from && p.selected.contains(n) => None,
            Some(n) => Some(((p.remote, p.inside(n)), if i == from { !ctrl } else { shift })),
            None if i == from || !p.ready() => None,
            None => Some((p.place(), shift)),
        }
    }
}

impl App {
    fn load(&mut self, i: usize, remote: Option<u32>, path: String) {
        if self.shot.is_some() {
            return;
        }
        let nr = self.next_nr();
        let p = &mut self.explorer.panes[i];
        // Anderer Ordner: Einträge und Auswahl sofort weg, damit keine Aktion sie mit dem neuen Pfad verbindet
        if p.remote != remote || p.path != path {
            *p = Pane { area: p.area, ..Default::default() };
        }
        (p.remote, p.path, p.loading, p.error, p.nr) = (remote, path.clone(), true, None, nr);
        self.bg.run(
            move |s| explorer_cmd::explorer_list_impl(s, remote, path),
            move |app, r| {
                let p = &mut app.explorer.panes[i];
                if p.nr != nr {
                    return;
                }
                (p.loading, p.filter) = (false, None);
                match r {
                    Ok(v) => {
                        p.drives = v.drives.is_some();
                        p.entries = match v.drives {
                            Some(d) => d.into_iter().map(|name| Entry { name, is_dir: true, size: -1, mod_time: String::new(), system: false }).collect(),
                            None => v.entries,
                        };
                        let state = SideState { remote: p.remote, path: p.path.clone() };
                        let e = &mut app.settings.core.explorer;
                        *(if i == 0 { &mut e.left } else { &mut e.right }) = state;
                    }
                    Err(e) => (p.entries, p.drives, p.error) = (vec![], false, Some(e)),
                }
            },
        );
    }

    fn reload(&mut self, i: usize) {
        let (remote, path) = self.explorer.panes[i].place();
        self.load(i, remote, path);
    }

    /// Spalten neu laden, die diesen Ordner zeigen.
    fn reload_showing(&mut self, at: &Place) {
        for i in 0..2 {
            if self.explorer.panes[i].place() == *at {
                self.reload(i);
            }
        }
    }

    /// Etwas in `at` ändern, danach neu laden, auch nach einem Fehler.
    fn change(&mut self, at: Place, work: impl FnOnce(&AppState) -> Result<()> + Send + 'static) {
        self.bg.run(
            move |s| work(s),
            move |app, r| {
                if let Err(e) = r {
                    app.error(&e);
                }
                app.reload_showing(&at);
            },
        );
    }

    /// Startet einen Auftrag. `only_new` leer: erst nachsehen, ob im Ziel etwas im Weg liegt.
    pub fn run_work(&mut self, work: Work, only_new: Option<bool>) {
        // Was fertig ist und geklappt hat, macht dem neuen Auftrag Platz
        let old: Vec<String> = self.explorer.transfers.iter().filter(|t| t.done && t.errors.is_empty()).map(|t| t.id.clone()).collect();
        self.bg.run(
            move |s| {
                if only_new.is_none() {
                    let names = work.clashes(s)?;
                    if !names.is_empty() {
                        return Ok(Some(Question::Conflict { work, names }));
                    }
                }
                work.start(s, only_new.unwrap_or(false))?;
                old.into_iter().try_for_each(|id| explorer_cmd::explorer_dismiss_impl(s, id))?;
                Ok(None)
            },
            |app, r| {
                match r {
                    Ok(q) => app.explorer.questions.extend(q),
                    Err(e) => app.error(&e),
                }
                app.poll_transfers();
            },
        );
    }

    /// Auswahl der Spalte `from` in den Ordner der anderen.
    fn transfer(&mut self, from: usize, mv: bool) {
        let [a, b] = [&self.explorer.panes[from], &self.explorer.panes[1 - from]];
        if b.drives {
            return self.info(t("Kein Ziel", "No target"), t("Öffne in der anderen Spalte erst einen Ordner.", "Open a folder in the other column first."));
        }
        if !b.ready() || a.loading {
            return;
        }
        let work = Work::Transfer { from: a.place(), to: b.place(), items: a.items(), mv };
        if a.ready() && !a.selected.is_empty() {
            self.run_work(work, None);
        }
    }

    fn delete_files(&mut self, i: usize) {
        let p = &self.explorer.panes[i];
        let (items, at) = (p.items(), p.place());
        if items.is_empty() || !p.ready() {
            return;
        }
        let mut names = items.iter().take(10).map(|n| n.0.clone()).collect::<Vec<_>>().join("\n");
        if items.len() > 10 {
            names.push('\n');
            names += &tf("und {} weitere", "and {} more", &[&(items.len() - 10).to_string()]);
        }
        let head = if items.len() == 1 { t("Dieser Eintrag wird endgültig gelöscht, ohne Papierkorb:", "This entry will be deleted for good, no recycle bin:").to_string() } else { tf("Diese {} Einträge werden endgültig gelöscht, ohne Papierkorb:", "These {} entries will be deleted for good, no recycle bin:", &[&items.len().to_string()]) };
        self.ask(t("Endgültig löschen?", "Delete for good?"), format!("{head}\n\n{names}"), Art::Trash, move |app| {
            app.change(at.clone(), move |s| explorer_cmd::explorer_delete_impl(s, at.0, at.1, items));
        });
    }

    fn new_folder(&mut self, i: usize) {
        let p = &self.explorer.panes[i];
        if p.ready() {
            self.dialog = Some(Dialog::Files(Question::Mkdir { at: p.place(), name: String::new(), fresh: true }));
        }
    }

    fn move_to(&mut self, i: usize) {
        let p = &self.explorer.panes[i];
        if p.ready() && !p.selected.is_empty() {
            self.dialog = Some(Dialog::Files(Question::MoveTo { from: p.place(), items: p.items(), target: p.path.clone(), fresh: true }));
        }
    }

    fn start_rename(&mut self, i: usize) {
        let p = &mut self.explorer.panes[i];
        if p.ready() && p.selected.len() == 1 {
            let old = p.selected.first().cloned().unwrap_or_default();
            (p.lead, p.scroll) = (Some(old.clone()), true);
            p.renaming = Some(Rename { new: old.clone(), old, fresh: true });
        }
    }

    /// Ordner betreten oder Datei mit ihrem Programm öffnen.
    fn open_entry(&mut self, i: usize, name: &str) {
        let p = &self.explorer.panes[i];
        let Some(e) = p.at(name).map(|n| &p.shown[n]) else { return };
        let (remote, path) = p.place();
        if e.is_dir {
            let inside = p.inside(name);
            return self.load(i, remote, inside);
        }
        let name = name.to_string();
        self.explorer.opening += 1;
        self.bg.run(
            move |s| explorer_open::explorer_open_impl(s, remote, path, name),
            |app, r| {
                app.explorer.opening = app.explorer.opening.saturating_sub(1);
                if let Err(e) = r {
                    app.error(&e);
                }
            },
        );
    }

    fn download_to(&mut self, i: usize) {
        let p = &self.explorer.panes[i];
        let (from, items) = (p.place(), p.items());
        if let Some(dir) = crate::pick::folder(t("Herunterladen nach", "Download to"), "") {
            self.run_work(Work::Download { from, items, dir: dir.display().to_string() }, None);
        }
    }

    fn poll_transfers(&mut self) {
        if std::mem::replace(&mut self.explorer.polling, true) {
            return;
        }
        self.bg.run(
            |s| explorer_cmd::explorer_transfers_impl(s),
            |app, r| {
                let x = &mut app.explorer;
                (x.polling, x.polled) = (false, Instant::now());
                let Ok(list) = r else { return };
                let was_done = |id: &str| x.transfers.iter().any(|b| b.id == id && b.done);
                let finished = list.iter().any(|t| t.done && !was_done(&t.id));
                x.transfers = list;
                if finished {
                    app.reload(0);
                    app.reload(1);
                }
            },
        );
    }

    fn load_sides(&mut self, then_open: bool) {
        self.bg.run(
            |s| explorer_cmd::explorer_sides_impl(s),
            move |app, r| match r {
                Ok(sides) => {
                    let ok = |r: Option<u32>| r.is_none() || sides.iter().any(|s| s.remote == r && s.reason.is_none());
                    let e = &app.settings.core.explorer;
                    for (i, last) in [e.left.clone(), e.right.clone()].into_iter().enumerate() {
                        if then_open {
                            let last = if ok(last.remote) { last } else { SideState::default() };
                            app.load(i, last.remote, last.path);
                        } else if !ok(app.explorer.panes[i].remote) {
                            app.load(i, None, String::new());
                        }
                    }
                    app.explorer.sides = sides;
                }
                Err(e) => {
                    app.explorer.started = false;
                    app.explorer.known.clear();
                    app.page = Page::Jobs;
                    app.error(&e);
                }
            },
        );
    }

    fn job_from_panes(&mut self) {
        let x = &self.explorer;
        let [a, b] = [&x.panes[x.active], &x.panes[1 - x.active]];
        let label = |p: &Pane| {
            let last = p.path.split(['\\', '/']).rfind(|s| !s.is_empty()).map(|s| s.trim_end_matches(':').to_string());
            last.or_else(|| x.sides.iter().find(|s| s.remote == p.remote).map(|s| s.name.clone())).unwrap_or_default()
        };
        let name = tf("{} nach {}", "{} to {}", &[&label(a), &label(b)]);
        let end = |p: &Pane| Endpoint { remote: p.remote, path: p.path.clone() };
        let (from, to) = (end(a), end(b));
        self.new_job_from(name, from, to);
    }

    fn upload_back(&mut self, e: EditedView, force: bool) {
        self.explorer.uploading = true;
        self.upload_conflict = None;
        let id = e.id.clone();
        self.bg.run(
            move |s| explorer_open::explorer_upload_back_impl(s, id, force),
            move |app, r| {
                app.explorer.uploading = false;
                match r {
                    Ok(()) => {
                        app.edited.retain(|x| x.id != e.id);
                        app.reload_showing(&(e.remote, e.path));
                    }
                    Err(err) if err.key == "explorer.remote_changed" => app.upload_conflict = Some(e.id),
                    Err(err) => app.error(&err),
                }
            },
        );
    }
}

/// Einmal je Bild, auch wenn eine andere Seite offen ist.
pub fn tick(app: &mut App) {
    if app.shot.is_some() {
        return;
    }
    if app.dialog.is_none() {
        app.dialog = app.explorer.questions.pop_front().map(Dialog::Files);
    }
    if app.explorer.busy() {
        if app.explorer.polled.elapsed() >= Duration::from_millis(500) {
            app.poll_transfers();
        }
        app.ctx.request_repaint_after(Duration::from_millis(500));
    }
    let start = app.page == Page::Explorer && !app.explorer.started;
    let known = app.state.remotes.iter().map(|r| format!("{} {} {:?} {:?}\n", r.id, r.name, r.fields, r.host_key)).collect::<String>();
    if start || (app.explorer.started && app.explorer.known != known) {
        (app.explorer.started, app.explorer.known) = (true, known);
        app.load_sides(start);
    }
}

pub fn keys(app: &mut App, ctx: &egui::Context) {
    let i = app.explorer.active;
    let hit = |m: Modifiers, k: Key| ctx.input_mut(|x| x.consume_key(m, k));
    for (key, by) in [(Key::ArrowDown, 1), (Key::ArrowUp, -1), (Key::Home, isize::MIN), (Key::End, isize::MAX), (Key::PageDown, app.explorer.panes[i].page as isize), (Key::PageUp, -(app.explorer.panes[i].page as isize))] {
        let shift = hit(Modifiers::SHIFT, key);
        if shift || hit(Modifiers::NONE, key) {
            app.explorer.panes[i].step(by, shift);
        }
    }
    if hit(Modifiers::CTRL, Key::A) {
        let p = &mut app.explorer.panes[i];
        p.selected = p.shown.iter().map(|e| e.name.clone()).collect();
    }
    let none = Modifiers::NONE;
    if hit(none, Key::F5) {
        app.transfer(i, false);
    } else if hit(none, Key::F6) {
        app.transfer(i, true);
    } else if hit(none, Key::F2) {
        app.start_rename(i);
    } else if hit(none, Key::F7) {
        app.new_folder(i);
    } else if hit(none, Key::Delete) {
        app.delete_files(i);
    } else if hit(none, Key::Backspace) {
        if let Some(up) = app.explorer.panes[i].up() {
            let remote = app.explorer.panes[i].remote;
            app.load(i, remote, up);
        }
    } else if hit(none, Key::Enter) && app.explorer.panes[i].selected.len() == 1 {
        let name = app.explorer.panes[i].selected.first().cloned().unwrap_or_default();
        app.open_entry(i, &name);
    }
}

pub fn tools(app: &mut App, ui: &mut Ui) {
    let i = app.explorer.active;
    let some = app.explorer.panes[i].ready() && !app.explorer.panes[i].selected.is_empty();
    let to = if i == 0 { t("in die rechte Spalte", "to the right column") } else { t("in die linke Spalte", "to the left column") };
    ui.add_enabled_ui(some, |ui| {
        if ui::tool_button(ui, Art::Copy, t("Kopieren", "Copy"), false).on_hover_text(format!("{to} (F5)")).clicked() {
            app.transfer(i, false);
        }
        if ui::tool_button(ui, Art::Move, t("Verschieben", "Move"), false).on_hover_text(format!("{to} (F6)")).clicked() {
            app.transfer(i, true);
        }
        if ui::tool_button(ui, Art::Trash, t("Löschen", "Delete"), false).clicked() {
            app.delete_files(i);
        }
    });
    ui.add_enabled_ui(app.explorer.panes[i].ready(), |ui| {
        if ui::tool_button(ui, Art::FolderAdd, t("Neuer Ordner", "New folder"), false).on_hover_text("F7").clicked() {
            app.new_folder(i);
        }
    });
    ui.separator();
    let both = app.explorer.panes.iter().all(|p| !p.drives && (p.remote.is_some() || !p.path.is_empty()));
    let hint = if i == 0 { t("Quelle ist die linke Spalte, Ziel die rechte", "Source is the left column, target the right") } else { t("Quelle ist die rechte Spalte, Ziel die linke", "Source is the right column, target the left") };
    ui.add_enabled_ui(both, |ui| {
        if ui::tool_button(ui, Art::Sync, t("Als Job anlegen", "Create job"), false).on_hover_text(hint).clicked() {
            app.job_from_panes();
        }
    });
}

/// Was in einer Spalte geklickt wurde; ausgeführt wird es nach dem Zeichnen.
enum Act {
    Load(Option<u32>, String),
    Reload,
    Open(String),
    Transfer(bool),
    Rename,
    Renamed(String, String),
    Delete,
    MoveTo,
    Download,
    Mkdir,
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let pal = theme::current(ui.ctx());
    transfers(app, ui);
    let x = &mut app.explorer;
    x.typing = ui.ctx().text_edit_focused();
    if std::mem::take(&mut x.switch) {
        x.active = 1 - x.active;
    }
    let mut places = vec![(None, t("Dieser PC", "This PC").to_string())];
    places.extend(x.sides.iter().filter(|s| s.remote.is_some()).map(|s| (s.remote, s.reason.as_ref().map_or_else(|| s.name.clone(), |r| format!("{} ({})", s.name, texts::text(r))))));
    let mut acts = Vec::new();
    CentralPanel::default().frame(Frame::new().fill(pal.bg).inner_margin(6)).show(ui, |ui| {
        let all = ui.max_rect();
        let half = (all.width() - 6.0) / 2.0;
        for i in 0..2 {
            let r = Rect::from_min_size(all.min + vec2(i as f32 * (half + 6.0), 0.0), vec2(half, all.height()));
            let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("spalte", i)).max_rect(r));
            let mut p = std::mem::take(&mut app.explorer.panes[i]);
            p.apply_filter(app.explorer.show_all, &app.settings.core.explorer);
            p.area = Some(r);
            pane(&mut app.explorer, &mut p, &mut child, i, &places, &mut acts);
            app.explorer.panes[i] = p;
        }
    });
    dragging(app, ui);
    for (i, act) in acts {
        let remote = app.explorer.panes[i].remote;
        match act {
            Act::Load(remote, path) => {
                if app.explorer.sides.iter().any(|s| s.remote == remote && s.reason.is_some()) {
                    app.error(&CoreError::new("explorer.remote_unusable"));
                } else {
                    app.load(i, remote, path);
                }
            }
            Act::Reload => app.reload(i),
            Act::Open(name) => app.open_entry(i, &name),
            Act::Transfer(mv) => app.transfer(i, mv),
            Act::Rename => app.start_rename(i),
            Act::Renamed(old, new) => {
                let p = &app.explorer.panes[i];
                let is_dir = p.at(&old).is_some_and(|n| p.shown[n].is_dir);
                let at = p.place();
                app.change(at.clone(), move |s| explorer_cmd::explorer_rename_impl(s, remote, at.1, old, is_dir, new));
            }
            Act::Delete => app.delete_files(i),
            Act::MoveTo => app.move_to(i),
            Act::Download => app.download_to(i),
            Act::Mkdir => app.new_folder(i),
        }
    }
}

/// Ziehen zwischen den Spalten und Ablegen aus Windows.
fn dragging(app: &mut App, ui: &Ui) {
    drop_from_windows(app, ui);
    if let Some(work) = drag(&mut app.explorer, ui) {
        app.run_work(work, None);
    }
}

fn drop_from_windows(app: &mut App, ui: &Ui) {
    let ctx = ui.ctx();
    let dropped: Vec<String> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().display().to_string()).collect());
    if !dropped.is_empty() && app.dialog.is_none() {
        // Windows meldet beim Ziehen keine Mausbewegung, deshalb den Zeiger selbst fragen
        let target = crate::pick::cursor(ctx.pixels_per_point()).and_then(|at| app.explorer.target(at));
        if let Some((i, folder)) = target {
            let p = &app.explorer.panes[i];
            let to = folder.map_or_else(|| p.ready().then(|| p.place()), |n| Some((p.remote, p.inside(&n))));
            if let Some(to) = to {
                app.run_work(Work::Upload { paths: dropped, to }, None);
            }
        }
    }
}

/// Schild am Zeiger, solange gezogen wird. Beim Loslassen kommt heraus, was zu tun ist.
fn drag(x: &mut Explorer, ui: &Ui) -> Option<Work> {
    let ctx = ui.ctx();
    let from = x.drag?;
    let (at, down, m) = ctx.input(|i| (i.pointer.interact_pos(), i.pointer.primary_down(), i.modifiers));
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        x.drag = None;
        return None;
    }
    let at = at?;
    let target = x.target(at);
    let what = target.as_ref().and_then(|t| x.drop_at(from, t, m.ctrl, m.shift));
    if !down {
        x.drag = None;
        let p = &x.panes[from];
        return what.map(|(to, mv)| Work::Transfer { from: p.place(), to, items: p.items(), mv });
    }
    let pal = theme::current(ctx);
    let paint = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("ziehen")));
    if let (Some((i, folder)), Some(_)) = (&target, &what) {
        let p = &x.panes[*i];
        let r = folder.as_ref().and_then(|n| p.folders.iter().find(|f| f.1 == *n)).map(|f| f.0).or(p.area);
        if let Some(r) = r {
            paint.rect_stroke(r, 2.0, Stroke::new(2.0, pal.accent), StrokeKind::Inside);
        }
    }
    let items = &x.panes[from].selected;
    let name = if items.len() == 1 { items.first().cloned().unwrap_or_default() } else { tf("{} Einträge", "{} entries", &[&items.len().to_string()]) };
    let text = match what {
        Some((_, true)) => tf("{} verschieben", "move {}", &[&name]),
        Some((_, false)) => tf("{} kopieren", "copy {}", &[&name]),
        None => name,
    };
    let g = paint.layout_no_wrap(text, grid::body(ui), pal.text);
    let r = Rect::from_min_size(at + vec2(14.0, 14.0), g.size() + vec2(12.0, 6.0));
    paint.rect(r, 2.0, pal.grid_bg, Stroke::new(1.0, pal.border), StrokeKind::Inside);
    paint.galley(r.min + vec2(6.0, 3.0), g, pal.text);
    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    None
}

fn pane(x: &mut Explorer, p: &mut Pane, ui: &mut Ui, i: usize, places: &[(Option<u32>, String)], acts: &mut Vec<(usize, Act)>) {
    let pal = theme::current(ui.ctx());
    let on = x.active == i;
    let r = ui.max_rect();
    ui.painter().rect(r, 2.0, pal.grid_bg, Stroke::new(1.0, if on { pal.accent } else { pal.border }), StrokeKind::Inside);
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink(1.0)));
    let ui = &mut ui;
    ui.spacing_mut().item_spacing.y = 0.0;
    let head = if on { pal.dock_header_active } else { pal.dock_header };
    ui.painter().add(theme::bar(Rect::from_min_size(ui.max_rect().min, vec2(ui.available_width(), 32.0)), head, &pal));
    ui.add_space(5.0);
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        let mut remote = p.remote;
        if ui::combo(ui, ("ort", i), 130.0, &mut remote, places) {
            x.active = i;
            acts.push((i, Act::Load(remote, String::new())));
        }
        let up = p.up();
        for (art, name, enabled, act) in [(Art::FolderUp, t("Eine Ebene höher", "Up one level"), up.is_some(), up.map(|u| Act::Load(p.remote, u))), (Art::Refresh, t("Neu laden", "Reload"), true, Some(Act::Reload))] {
            ui.add_enabled_ui(enabled, |ui| {
                let b = ui::tool_button(ui, art, "", false).on_hover_text(name);
                ui::name_button(&b, name);
                if let (true, Some(act)) = (b.clicked(), act) {
                    x.active = i;
                    acts.push((i, act));
                }
            });
        }
        let mut path = p.typed.clone().unwrap_or_else(|| p.path.clone());
        let r = ui.add(TextEdit::singleline(&mut path).desired_width(ui.available_width() - 6.0));
        r.widget_info(|| egui::WidgetInfo::text_edit(true, "", path.as_str(), if i == 0 { t("Pfad links", "Path left") } else { t("Pfad rechts", "Path right") }));
        if r.changed() {
            p.typed = Some(path.clone());
        }
        if r.lost_focus() {
            p.typed = None;
            if ui.input(|i| i.key_pressed(Key::Enter)) {
                x.active = i;
                acts.push((i, Act::Load(p.remote, path.trim().into())));
            }
        }
    });
    ui.add_space(5.0);
    let cols = [Col(t("Name", "Name"), 0.0, false), Col(t("Größe", "Size"), 80.0, true), Col(t("Geändert", "Modified"), 130.0, false)];
    grid::header(ui, &cols);
    let foot = 22.0;
    let height = (ui.available_height() - foot).max(ROW);
    let list = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), height));
    // Freie Fläche unter den Zeilen: Klick hebt die Auswahl auf, Ziehen spannt einen Rahmen
    let back = ui.interact(list, Id::unique(("flaeche", i)), Sense::click_and_drag());
    let ctrl = ui.input(|i| i.modifiers.ctrl);
    let shift = ui.input(|i| i.modifiers.shift);
    if back.clicked() || back.secondary_clicked() {
        x.active = i;
        if !ctrl && !shift {
            p.selected.clear();
        }
    }
    let press = ui.input(|i| i.pointer.press_origin());
    let mut lasso = back.drag_started_by(egui::PointerButton::Primary);
    let mut folders = Vec::new();
    p.page = ((height / ROW) as usize).saturating_sub(1).max(1);
    let first = usize::from(p.up().is_some());
    let mut area = egui::ScrollArea::vertical().id_salt(("liste", i, p.remote, &p.path)).auto_shrink(false).max_height(height).scroll_source(egui::scroll_area::ScrollSource { drag: egui::scroll_area::DragScroll::Never, ..Default::default() });
    if std::mem::take(&mut p.scroll) {
        if let Some(n) = p.lead.as_deref().and_then(|l| p.at(l)) {
            // Die per Taste erreichte Zeile bleibt sichtbar
            let (top, old) = ((n + first) as f32 * ROW, ui.data(|d| d.get_temp::<f32>(Id::unique(("lage", i)))).unwrap_or(0.0));
            let want = if top < old { top } else if top + ROW > old + height { top + ROW - height } else { old };
            area = area.vertical_scroll_offset(want);
        }
    }
    let out = area.show_rows(ui, ROW, p.shown.len() + first, |ui, range| {
        let origin = ui.max_rect().top() - range.start as f32 * ROW;
        for n in range {
            if n < first {
                let (r, resp, pal) = grid::row(ui, ROW, false, t("Eine Ebene höher", "Up one level"));
                grid::icon(ui, Art::FolderUp, r.left_center() + vec2(6.0, 0.0), true);
                grid::text(ui, r.with_min_x(r.left() + 28.0), Align2::LEFT_CENTER, "..", grid::body(ui), pal.text);
                if let (true, Some(up)) = (resp.double_clicked(), p.up()) {
                    acts.push((i, Act::Load(p.remote, up)));
                }
                continue;
            }
            let e = p.shown[n - first].clone();
            let marked = p.selected.contains(&e.name);
            let (r, resp, pal) = grid::row(ui, ROW, marked, &e.name);
            let resp = resp.interact(Sense::click_and_drag());
            let c: Vec<Rect> = grid::cells(r, &cols).iter().map(|c| c.shrink2(vec2(6.0, 0.0))).collect();
            let (col, weak) = if marked { (pal.select_text, pal.select_text) } else { (pal.text, pal.text_weak) };
            let art = if p.drives { Art::Drive } else if e.is_dir { Art::Folder } else { Art::Page };
            grid::icon(ui, art, c[0].left_center(), !p.shown[n - first].system);
            let name = c[0].with_min_x(c[0].left() + 22.0);
            if p.renaming.as_ref().is_some_and(|x| x.old == e.name) {
                rename(ui, p, name, i, acts);
                continue;
            }
            let w = grid::text(ui, name, Align2::LEFT_CENTER, &e.name, grid::body(ui), col);
            if !e.is_dir {
                grid::text(ui, c[1], Align2::RIGHT_CENTER, &format::size(e.size.max(0) as u64), grid::body(ui), weak);
            }
            grid::text(ui, c[2], Align2::LEFT_CENTER, &format::file_time(&e.mod_time), grid::body(ui), weak);
            if e.is_dir {
                folders.push((r, e.name.clone()));
            }
            if resp.drag_started_by(egui::PointerButton::Primary) {
                x.active = i;
                // Auf Symbol und Name wird gezogen, daneben beginnt ein Rahmen
                if press.is_some_and(|at| at.x <= name.left() + w + 4.0) && !p.drives {
                    if !marked {
                        p.select(&e.name, false, false);
                    }
                    x.drag = Some(i);
                } else {
                    lasso = true;
                }
            }
            if resp.double_clicked() {
                acts.push((i, Act::Open(e.name.clone())));
            } else if resp.clicked() || (resp.secondary_clicked() && !marked) {
                x.active = i;
                p.select(&e.name, ctrl && resp.clicked(), shift && resp.clicked());
            }
            if resp.secondary_clicked() {
                x.active = i;
            }
            resp.context_menu(|ui| menu(ui, p, &e, i, acts));
        }
        if let Some(l) = x.lasso.as_ref().filter(|l| l.pane == i) {
            frame(ui, p, l, origin, first, list);
        }
        origin
    });
    ui.data_mut(|d| d.insert_temp(Id::unique(("lage", i)), out.state.clamped_offset().y));
    back.context_menu(|ui| {
        if MenuItem::new(Art::FolderAdd, t("Neuer Ordner...", "New folder...")).key("F7").enabled(p.ready()).show(ui) {
            acts.push((i, Act::Mkdir));
        }
        if item(ui, Art::Refresh, t("Neu laden", "Reload")) {
            acts.push((i, Act::Reload));
        }
    });
    p.folders = folders;
    if let (true, Some(at)) = (lasso, press) {
        x.active = i;
        let base = if ctrl { std::mem::take(&mut p.selected) } else { BTreeSet::new() };
        x.lasso = Some(Lasso { pane: i, start: pos2(at.x, at.y - out.inner), base });
    }
    if x.lasso.is_some() && !ui.input(|i| i.pointer.primary_down()) {
        x.lasso = None;
    }
    let note = if let Some(e) = &p.error { Some((texts::error(e), pal.danger)) } else if p.loading && p.shown.is_empty() { Some((t("Lädt ...", "Loading ...").into(), pal.text_weak)) } else if p.shown.is_empty() { Some((t("Der Ordner ist leer.", "This folder is empty.").into(), pal.text_weak)) } else { None };
    if let Some((text, col)) = note {
        let at = list.shrink(8.0).with_min_y(list.top() + first as f32 * ROW + 6.0);
        let g = ui.painter().layout(text, grid::body(ui), col, at.width());
        ui.painter().galley(at.min, g, col);
    }
    let foot = Rect::from_min_max(ui.max_rect().left_bottom() - vec2(0.0, foot), ui.max_rect().max);
    ui.painter().add(theme::bar(foot, pal.status, &pal));
    let n = p.shown.len().to_string();
    let mut text = if p.selected.is_empty() {
        if p.shown.len() == 1 { t("1 Eintrag", "1 entry").into() } else { tf("{} Einträge", "{} entries", &[&n]) }
    } else {
        let sum: i64 = p.shown.iter().filter(|e| p.selected.contains(&e.name)).map(|e| e.size.max(0)).sum();
        tf("{} von {} markiert, {}", "{} of {} selected, {}", &[&p.selected.len().to_string(), &n, &format::size(sum as u64)])
    };
    let hidden = p.entries.len() - p.shown.len().min(p.entries.len());
    if hidden > 0 {
        text += &tf(", {} ausgeblendet", ", {} hidden", &[&hidden.to_string()]);
    }
    grid::text(ui, foot.shrink2(vec2(8.0, 0.0)), Align2::LEFT_CENTER, &text, grid::small(ui), pal.text);
    if p.loading {
        grid::text(ui, foot.shrink2(vec2(8.0, 0.0)), Align2::RIGHT_CENTER, t("Lädt ...", "Loading ..."), grid::small(ui), pal.text_weak);
    }
}

/// Rahmen um mehrere Zeilen: was er berührt, ist ausgewählt.
fn frame(ui: &mut Ui, p: &mut Pane, l: &Lasso, origin: f32, first: usize, list: Rect) {
    let Some(at) = ui.input(|i| i.pointer.interact_pos()) else { return };
    let from = pos2(l.start.x, l.start.y + origin);
    let r = Rect::from_two_pos(from, at);
    if r.size().length() < 5.0 {
        return;
    }
    let rows = |y: f32| ((y - origin) / ROW).floor() as isize - first as isize;
    let (a, b) = (rows(r.top()).max(0), rows(r.bottom()).min(p.shown.len() as isize - 1));
    p.selected = l.base.clone();
    if a <= b {
        p.selected.extend(p.range(a as usize, b as usize));
    }
    let pal = theme::current(ui.ctx());
    let r = r.intersect(list);
    ui.painter().rect(r, 0.0, pal.accent.gamma_multiply(0.15), Stroke::new(1.0, pal.accent), StrokeKind::Inside);
    // Über den Rand hinaus gezogen: weiterscrollen
    let over = if at.y > list.bottom() { list.bottom() - at.y } else if at.y < list.top() { list.top() - at.y } else { 0.0 };
    if over != 0.0 {
        ui.scroll_with_delta(vec2(0.0, over.clamp(-ROW, ROW)));
        ui.ctx().request_repaint();
    }
}

fn rename(ui: &mut Ui, p: &mut Pane, r: Rect, i: usize, acts: &mut Vec<(usize, Act)>) {
    let Some(x) = &mut p.renaming else { return };
    let resp = ui.put(r.shrink2(vec2(0.0, 1.0)), TextEdit::singleline(&mut x.new).margin(vec2(2.0, 1.0)));
    if std::mem::take(&mut x.fresh) {
        resp.request_focus();
    } else if resp.lost_focus() {
        let (old, new) = (x.old.clone(), x.new.trim().to_string());
        if ui.input(|i| i.key_pressed(Key::Enter)) && !new.is_empty() && new != old {
            acts.push((i, Act::Renamed(old, new)));
        }
        p.renaming = None;
    }
}

fn menu(ui: &mut Ui, p: &Pane, e: &Entry, i: usize, acts: &mut Vec<(usize, Act)>) {
    let (one, ready) = (p.selected.len() == 1, p.ready());
    let mut add = |act: Act| acts.push((i, act));
    if MenuItem::new(Art::Open, t("Öffnen", "Open")).key(t("Eingabe", "Enter")).enabled(one).show(ui) {
        add(Act::Open(e.name.clone()));
    }
    ui.separator();
    if MenuItem::new(Art::Copy, t("In die andere Spalte kopieren", "Copy to the other column")).key("F5").enabled(ready).show(ui) {
        add(Act::Transfer(false));
    }
    if MenuItem::new(Art::Move, t("In die andere Spalte verschieben", "Move to the other column")).key("F6").enabled(ready).show(ui) {
        add(Act::Transfer(true));
    }
    if MenuItem::new(Art::Move, t("Verschieben nach...", "Move to...")).enabled(ready).show(ui) {
        add(Act::MoveTo);
    }
    if p.remote.is_some() && MenuItem::new(Art::Download, t("Herunterladen nach...", "Download to...")).enabled(ready).show(ui) {
        add(Act::Download);
    }
    ui.separator();
    if MenuItem::new(Art::Rename, t("Umbenennen", "Rename")).key("F2").enabled(ready && one).show(ui) {
        add(Act::Rename);
    }
    if MenuItem::new(Art::Trash, t("Löschen", "Delete")).key(t("Entf", "Del")).enabled(ready).show(ui) {
        add(Act::Delete);
    }
    if MenuItem::new(Art::FolderAdd, t("Neuer Ordner...", "New folder...")).key("F7").enabled(ready).show(ui) {
        add(Act::Mkdir);
    }
    ui.separator();
    if item(ui, Art::Paste, t("Pfad kopieren", "Copy path")) {
        ui.ctx().copy_text(p.inside(&e.name));
    }
}

/// Laufende und gerade fertige Übertragungen.
fn transfers(app: &mut App, ui: &mut Ui) {
    if app.explorer.transfers.is_empty() && app.explorer.opening == 0 {
        return;
    }
    let pal = theme::current(ui.ctx());
    let mut act = None;
    egui::Panel::bottom("uebertragungen").frame(Frame::new().fill(pal.status).inner_margin(egui::Margin::symmetric(8, 4))).show(ui, |ui| {
        if app.explorer.opening > 0 {
            ui.label(t("Eine Datei wird zum Öffnen geladen ...", "Loading a file to open it ..."));
        }
        egui::ScrollArea::vertical().max_height(120.0).auto_shrink([false, true]).show(ui, |ui| {
            for tr in &app.explorer.transfers {
                ui.horizontal(|ui| {
                    let to = format::endpoint(&Endpoint { remote: tr.info.to_remote, path: tr.info.to_path.clone() }, &app.state.remotes);
                    let what = if tr.info.count == 1 { tr.info.first.clone() } else { tf("{} und {} weitere", "{} and {} more", &[&tr.info.first, &(tr.info.count - 1).to_string()]) };
                    let text = if tr.info.kind == "move" { tf("{} verschieben nach {}", "Move {} to {}", &[&what, &to]) } else { tf("{} kopieren nach {}", "Copy {} to {}", &[&what, &to]) };
                    let (r, _) = ui.allocate_exact_size(vec2((ui.available_width() - 420.0).max(200.0), 20.0), Sense::hover());
                    grid::text(ui, r, Align2::LEFT_CENTER, &text, grid::body(ui), pal.text);
                    if tr.done {
                        if tr.errors.is_empty() {
                            ui.colored_label(pal.ok, t("fertig", "done"));
                        } else {
                            let all = tr.errors.iter().map(|e| if e.starts_with("explorer.") { texts::text(e) } else { e.clone() }).collect::<Vec<_>>().join("\n");
                            ui.colored_label(pal.danger, t("mit Fehlern", "with errors")).on_hover_text(&all);
                            let (r, resp) = ui.allocate_exact_size(vec2(220.0, 20.0), Sense::hover());
                            grid::text(ui, r, Align2::LEFT_CENTER, all.lines().next().unwrap_or_default(), grid::small(ui), pal.danger);
                            resp.on_hover_text(all);
                        }
                    } else {
                        let (r, _) = ui.allocate_exact_size(vec2(160.0, 8.0), Sense::hover());
                        grid::progress(ui, r, if tr.total_bytes > 0 { (tr.bytes as f32 / tr.total_bytes as f32).min(1.0) } else { 0.0 }, &pal);
                        ui.label(format!("{}/s", format::size(tr.speed.max(0.0) as u64)));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.link(if tr.done { t("Ausblenden", "Hide") } else { t("Abbrechen", "Cancel") }).clicked() {
                            act = Some((tr.id.clone(), tr.done));
                        }
                    });
                });
            }
        });
    });
    if let Some((id, done)) = act {
        app.bg.run(
            move |s| if done { explorer_cmd::explorer_dismiss_impl(s, id) } else { explorer_cmd::explorer_cancel_impl(s, id) },
            |app, r| {
                if let Err(e) = r {
                    app.error(&e);
                }
                app.poll_transfers();
            },
        );
    }
}

/// Eine geöffnete Datei wurde geändert: zurück hochladen? Steht auf jeder Seite, bearbeitet wird in
/// einem anderen Programm.
pub fn edited_bar(app: &mut App, ui: &mut Ui) {
    let Some(e) = app.edited.iter().find(|e| !app.explorer.snoozed.contains(&e.id)).cloned() else { return };
    let pal = theme::current(ui.ctx());
    let conflict = app.upload_conflict.as_ref() == Some(&e.id);
    let mut act = None;
    egui::Panel::bottom("geaendert").frame(Frame::new().fill(pal.toolbar).inner_margin(egui::Margin::symmetric(8, 5))).show(ui, |ui| {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
            grid::icon(ui, if conflict { Art::Warning } else { Art::Upload }, r.left_center(), true);
            if conflict {
                ui.colored_label(pal.danger, tf("{} wurde auf dem Server inzwischen auch geändert. Überschreiben?", "{} has been changed on the server in the meantime. Overwrite?", &[&e.name]));
            } else {
                let to = format::endpoint(&Endpoint { remote: e.remote, path: e.path.clone() }, &app.state.remotes);
                ui.label(tf("{} ist geändert. Zurück nach {} hochladen?", "{} has changed. Upload it back to {}?", &[&e.name, &to]));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let free = !app.explorer.uploading;
                let all: &[(Art, &str)] = if conflict { &[(Art::Cancel, t("Abbrechen", "Cancel")), (Art::Replace, t("Überschreiben", "Overwrite"))] } else { &[(Art::Delete, t("Nicht mehr fragen", "Stop asking")), (Art::Clock, t("Später", "Later")), (Art::Upload, t("Hochladen", "Upload"))] };
                for (n, (art, name)) in all.iter().enumerate() {
                    if ui::icon_button(ui, *art, name, free).clicked() {
                        act = Some(n);
                    }
                }
            });
        });
    });
    match (conflict, act) {
        (true, Some(0)) => app.upload_conflict = None,
        (true, Some(_)) => app.upload_back(e, true),
        (false, Some(0)) => {
            let id = e.id.clone();
            app.bg.run(
                move |s| explorer_open::explorer_stop_watching_impl(s, id),
                move |app, r| match r {
                    Ok(()) => app.edited.retain(|x| x.id != e.id),
                    Err(err) => app.error(&err),
                },
            );
        }
        (false, Some(1)) => {
            app.explorer.snoozed.insert(e.id);
        }
        (false, Some(_)) => app.upload_back(e, false),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, is_dir: bool) -> Entry {
        Entry { name: name.into(), is_dir, size: 1, mod_time: String::new(), system: false }
    }

    fn pane(remote: Option<u32>, path: &str) -> Pane {
        let mut p = Pane { remote, path: path.into(), entries: vec![entry("a", true), entry("b", true), entry(".c", false), entry("Thumbs.db", false), entry("e", false)], ..Default::default() };
        p.apply_filter(false, &ExplorerSettings::default());
        p
    }

    fn marked(p: &Pane) -> Vec<&str> {
        p.selected.iter().map(|s| s.as_str()).collect()
    }

    #[test]
    fn patterns_match_whole_names() {
        for (p, n, ok) in [("~$*", "~$Brief.docx", true), ("desktop.ini", "Desktop.INI", true), ("*.tmp", "a.tmp.bak", false), ("a?c", "abc", true), ("a?c", "ac", false), ("*a*b", "xayyb", true), ("*", "", true)] {
            assert_eq!(name_matches(p, n), ok, "{p} {n}");
        }
    }

    #[test]
    fn hidden_entries_leave_the_list_and_the_selection() {
        let mut p = pane(None, r"C:\x");
        assert_eq!(p.shown.len(), 4);
        p.selected.insert(".c".into());
        p.apply_filter(false, &ExplorerSettings { hide_dot: true, ..Default::default() });
        assert!(p.shown.len() == 3 && p.selected.is_empty());
        p.apply_filter(true, &ExplorerSettings { hide_dot: true, ..Default::default() });
        assert_eq!(p.shown.len(), 5);
    }

    #[test]
    fn clicks_and_keys_select() {
        let mut p = pane(None, r"C:\x");
        p.select("b", false, false);
        p.select("e", false, true);
        assert_eq!(marked(&p), [".c", "b", "e"]);
        p.select("b", true, false);
        assert_eq!(marked(&p), [".c", "e"]);
        p.step(isize::MIN, false);
        assert_eq!(marked(&p), ["a"]);
        p.step(1, true);
        assert_eq!(marked(&p), ["a", "b"]);
        p.step(isize::MAX, false);
        p.step(1, false);
        assert_eq!(marked(&p), ["e"]);
        assert_eq!(p.items(), [("e".to_string(), false)]);
    }

    /// Ein Bild mit einer Spalte und diesen Mausereignissen.
    fn draw(ctx: &egui::Context, x: &mut Explorer, p: &mut Pane, events: Vec<egui::Event>) {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0));
        let input = egui::RawInput { screen_rect: Some(area), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            let mut child = ui.new_child(egui::UiBuilder::new().id_salt("spalte").max_rect(area));
            super::pane(x, p, &mut child, 0, &[(None, "PC".into())], &mut vec![]);
        });
        out.textures_delta.clear();
    }

    /// Drückt bei `from`, bewegt nach `to` und hält dort.
    fn press_and_move(from: Pos2, to: Pos2) -> (Explorer, Pane) {
        let (ctx, mut x, mut p) = (egui::Context::default(), Explorer::default(), pane(None, r"C:\x"));
        let button = egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() };
        let half = from + (to - from) * 0.5;
        for events in [vec![], vec![], vec![egui::Event::PointerMoved(from)], vec![button], vec![egui::Event::PointerMoved(half)], vec![egui::Event::PointerMoved(to)], vec![egui::Event::PointerMoved(to)]] {
            draw(&ctx, &mut x, &mut p, events);
        }
        (x, p)
    }

    /// Kopf 32, Spaltentitel 22, dann ".." und die Einträge zu je 22 Punkten.
    fn row(n: usize) -> f32 {
        32.0 + 22.0 + ROW * (n as f32 + 1.5)
    }

    #[test]
    fn dragging_a_name_takes_the_entry_along() {
        let (x, p) = press_and_move(pos2(30.0, row(1)), pos2(300.0, row(3)));
        assert_eq!((x.drag, marked(&p)), (Some(0), vec!["b"]));
        assert!(x.lasso.is_none());
    }

    #[test]
    fn dragging_beside_the_names_draws_a_frame() {
        let (x, p) = press_and_move(pos2(560.0, row(1)), pos2(500.0, row(2)));
        assert!(x.drag.is_none() && x.lasso.is_some());
        assert_eq!(marked(&p), [".c", "b"]);
        // aus der freien Fläche nach oben
        let (x, p) = press_and_move(pos2(300.0, row(8)), pos2(300.0, row(3)));
        assert!(x.drag.is_none() && x.lasso.is_some());
        assert_eq!(marked(&p), ["e"]);
    }

    /// Zieht "b" aus der linken Spalte (PC) nach `to`, rechts steht Remote 2 in `daten`.
    fn drop_b_at(to: Pos2, modifiers: egui::Modifiers) -> Option<(Place, Place, Vec<String>, bool)> {
        let (ctx, mut x) = (egui::Context::default(), Explorer::default());
        x.panes = [pane(None, r"C:\x"), pane(Some(2), "daten")];
        let from = pos2(30.0, row(1));
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers };
        let mut got = None;
        for events in [vec![], vec![egui::Event::ModifiersChanged(modifiers)], vec![egui::Event::PointerMoved(from)], vec![button(from, true)], vec![egui::Event::PointerMoved(from + (to - from) * 0.5)], vec![egui::Event::PointerMoved(to)], vec![button(to, false)], vec![]] {
            let area = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 400.0));
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(area), events, ..Default::default() }, |ui| {
                for i in 0..2 {
                    let r = Rect::from_min_size(pos2(i as f32 * 600.0, 0.0), vec2(600.0, 400.0));
                    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(i).max_rect(r));
                    let mut p = std::mem::take(&mut x.panes[i]);
                    p.area = Some(r);
                    super::pane(&mut x, &mut p, &mut child, i, &[(None, "PC".into()), (Some(2), "NAS".into())], &mut vec![]);
                    x.panes[i] = p;
                }
                got = drag(&mut x, ui).or(got.take());
            });
            out.textures_delta.clear();
        }
        assert!(x.drag.is_none());
        got.map(|w| match w {
            Work::Transfer { from, to, items, mv } => (from, to, items.into_iter().map(|i| i.0).collect(), mv),
            _ => panic!("kein Transfer"),
        })
    }

    #[test]
    fn dropping_on_the_other_pane_starts_a_transfer() {
        let (here, there) = ((None, r"C:\x".to_string()), (Some(2), "daten".to_string()));
        let free = pos2(900.0, row(8));
        assert_eq!(drop_b_at(free, Default::default()), Some((here.clone(), there.clone(), vec!["b".into()], false)));
        assert_eq!(drop_b_at(free, egui::Modifiers::SHIFT), Some((here, there, vec!["b".into()], true)));
        // in der eigenen Spalte auf freier Fläche losgelassen: nichts
        assert_eq!(drop_b_at(pos2(300.0, row(8)), Default::default()), None);
    }

    /// Gleiche Spalte verschiebt (Strg kopiert), andere Spalte kopiert (Umschalt verschiebt).
    #[test]
    fn drops_copy_or_move() {
        let mut x = Explorer { panes: [pane(None, r"C:\x"), pane(Some(1), "/srv")], ..Default::default() };
        x.panes[0].select("a", false, false);
        let at = |i, n: Option<&str>| (i, n.map(str::to_string));
        assert_eq!(x.drop_at(0, &at(0, Some("a")), false, false), None);
        assert_eq!(x.drop_at(0, &at(0, None), false, false), None);
        assert_eq!(x.drop_at(0, &at(0, Some("b")), false, false), Some(((None, r"C:\x\b".into()), true)));
        assert_eq!(x.drop_at(0, &at(0, Some("b")), true, false), Some(((None, r"C:\x\b".into()), false)));
        assert_eq!(x.drop_at(0, &at(1, Some("a")), false, false), Some(((Some(1), "/srv/a".into()), false)));
        assert_eq!(x.drop_at(0, &at(1, None), false, true), Some(((Some(1), "/srv".into()), true)));
        x.panes[1].loading = true;
        assert_eq!(x.drop_at(0, &at(1, None), false, true), None);
    }
}
