//! Hauptfenster: Zustand, Ereignisse aus dem Hintergrund, Menüs, Symbolleiste, Log und Statuszeile.

use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{vec2, Align2, FontFamily, FontId, Key, Modifiers, Rect, Ui};
use frameject::about::{About, Facts};
use frameject::dialog::{Answer, Message};
use syncject_app::i18n::{self, t, tf};
use frameject::look::Art;
use frameject::menu::{item, submenu, Item};
use frameject::shot::Shot;
use frameject::titlebar::TitleBar;
use frameject::{dialog, fonts, theme, ui, view, window};
use syncject_app::commands::{self, Access, JobView, UiState};
use syncject_app::state::{lock, AppState};
use syncject_app::{explorer_cmd, explorer_open, update_cmd};
use syncject_core::error::CoreError;
use syncject_core::meta::{BackendDef, OptionDef};
use syncject_core::model::{Mode, View};
use syncject_core::runner::{LogLine, RunEvent, RunRecord, Stats};

use crate::bg::{Bg, Msg};
use crate::dialogs::{self, Dialog, PasswordStep};
use crate::gate::Gate;
use crate::logline::{self, Tone};
use crate::settings::Settings;
use crate::{format, grid, texts};

pub const NAME: &str = "Syncject";
/// So oft lädt Syncject den Stand neu: geplante Läufe laufen in einem anderen Prozess.
const REFRESH: Duration = Duration::from_secs(30);
/// So viele Logzeilen bleiben im Speicher, die Datei hat alle.
const LIVE_LINES: usize = 2000;

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Jobs,
    Remotes,
    Explorer,
}

/// Was der letzte Lauf eines Jobs in dieser Sitzung gemeldet hat.
#[derive(Default)]
pub struct Live {
    pub run_id: String,
    pub stats: Option<Stats>,
    pub lines: VecDeque<LogLine>,
    pub total: usize,
    pub done: bool,
}

/// Rückfrage mit "Ja" und "Nein".
pub struct Ask {
    message: Message,
    yes: Box<dyn FnOnce(&mut App)>,
}

pub struct App {
    pub bg: Bg,
    rx: Receiver<Msg>,
    pub ctx: egui::Context,
    pub state: UiState,
    pub live: BTreeMap<u32, Live>,
    pub history: Vec<RunRecord>,
    history_key: Option<(u32, Option<String>, u32)>,
    history_gen: u32,
    pub page: Page,
    pub selected: Option<u32>,
    pub remote: Option<u32>,
    pub dialog: Option<Dialog>,
    /// Fertige Probeläufe, deren Bericht noch zu zeigen ist
    pub reports: VecDeque<RunRecord>,
    /// Gesperrt oder noch ohne Master-Passwort
    pub gate: Option<Gate>,
    ask: Option<Ask>,
    messages: VecDeque<Message>,
    pub explorer: crate::explorer::Explorer,
    pub edited: Vec<explorer_open::EditedView>,
    pub upload_conflict: Option<String>,
    pub settings: Settings,
    pub saved: syncject_core::model::Settings,
    save_at: Option<Instant>,
    saving: bool,
    pub backends: Option<Arc<Vec<BackendDef>>>,
    pub options: Option<Arc<Vec<OptionDef>>>,
    pub meta_error: Option<CoreError>,
    pub rclone: Option<Result<String, CoreError>>,
    pub update: Option<update_cmd::UpdateFound>,
    pub ungrouped_closed: bool,
    pub tested: BTreeMap<u32, bool>,
    refreshing: bool,
    refresh_again: bool,
    refreshed: Instant,
    closing: Option<bool>,
    pub nr: u64,
    title_bar: TitleBar,
    about: bool,
    about_dialog: About,
    open_menu: bool,
    pub shot: Option<Shot>,
    quit: bool,
    hwnd: isize,
}

impl App {
    pub fn new(ctx: &egui::Context, hwnd: isize, icon: egui::IconData, core: Arc<AppState>, settings: Settings, shot: Option<Shot>) -> App {
        let (tx, rx) = channel();
        let bg = Bg::new(core, tx, ctx);
        let mut app = App {
            rx,
            ctx: ctx.clone(),
            state: UiState { groups: vec![], remotes: vec![], jobs: vec![], running: vec![] },
            live: BTreeMap::new(),
            history: vec![],
            history_key: None,
            history_gen: 0,
            page: Page::Jobs,
            selected: None,
            remote: None,
            dialog: None,
            reports: VecDeque::new(),
            gate: None,
            ask: None,
            messages: VecDeque::new(),
            explorer: Default::default(),
            edited: vec![],
            upload_conflict: None,
            saved: settings.core.clone(),
            settings,
            save_at: None,
            saving: false,
            backends: None,
            options: None,
            meta_error: None,
            rclone: None,
            update: None,
            ungrouped_closed: false,
            tested: BTreeMap::new(),
            refreshing: false,
            refresh_again: false,
            refreshed: Instant::now(),
            closing: None,
            nr: 0,
            title_bar: TitleBar::new(hwnd, icon.clone()),
            about: false,
            about_dialog: About::new(icon),
            open_menu: false,
            shot,
            quit: false,
            hwnd,
            bg,
        };
        if app.shot.is_some() {
            app.for_photo();
        } else {
            app.start();
        }
        app
    }

    fn start(&mut self) {
        let dir = self.bg.core.paths.local.join("crashes");
        if let Some(found) = frameject::crash::take(&dir).first() {
            let _ = found;
            self.messages.push_back(Message::info(t("Syncject ist beim letzten Mal abgestürzt", "Syncject crashed last time"), tf("Der Bericht liegt in {}.", "The report is in {}.", &[&dir.display().to_string()])));
        }
        self.gate = Some(Gate::loading());
        self.bg.run(
            |s| Ok((commands::startup_impl(s)?, commands::open_vault_impl(s)?)),
            |app, r| match r {
                Ok((info, access)) => {
                    app.rclone = Some(match (info.rclone_version, info.rclone_error) {
                        (Some(v), _) => Ok(v),
                        (None, e) => Err(e.unwrap_or_else(|| CoreError::new("rclone.missing"))),
                    });
                    if let Some(path) = info.from_backup {
                        app.messages.push_back(Message::info(
                            t("Sicherung geladen", "Backup loaded"),
                            tf("Die Konfiguration war beschädigt, geladen wurde die Sicherung. Die kaputte Datei liegt unter {}.", "The configuration was damaged, the backup was loaded instead. The broken file was moved to {}.", &[&path]),
                        ));
                    }
                    app.accessed(access);
                }
                Err(e) => app.gate = Some(Gate::fatal(e)),
            },
        );
        // Explorer: Dienst nach Leerlauf beenden, auf gespeicherte Kopien achten
        let bg = self.bg.clone();
        std::thread::spawn(move || {
            for n in 1u64.. {
                std::thread::sleep(Duration::from_secs(2));
                let edited = explorer_open::poll(&bg.core.paths);
                if !edited.is_empty() {
                    bg.send(move |app| {
                        app.edited.retain(|e| edited.iter().all(|n| n.id != e.id));
                        app.explorer.snoozed.retain(|id| edited.iter().all(|n| &n.id != id));
                        app.edited.extend(edited);
                    });
                }
                if n.is_multiple_of(30) {
                    explorer_cmd::idle_check(&bg.core);
                }
            }
        });
    }

    /// Weiter nach dem Start oder nach dem Zurücksetzen.
    pub fn accessed(&mut self, access: Access) {
        match access {
            Access::Open => self.unlocked(),
            Access::Password => self.gate = Some(Gate::unlock()),
            Access::Foreign => self.gate = Some(Gate::foreign()),
        }
    }

    /// Ist ein Master-Passwort eingerichtet?
    pub fn has_password(&self) -> bool {
        lock(&self.bg.core.config).has_password()
    }

    fn for_photo(&mut self) {
        crate::demo::show(self);
        self.rclone = Some(Ok(syncject_core::rclone_get::VERSION.into()));
        match crate::arg("--seite").as_deref() {
            Some("remotes") => self.page = Page::Remotes,
            Some("explorer") => self.page = Page::Explorer,
            _ => {}
        }
        match crate::arg("--ansicht").as_deref() {
            Some("kacheln") => self.settings.core.view = View::Tiles,
            Some("tabelle") => self.settings.core.view = View::Table,
            _ => {}
        }
        // Ein Foto wartet nicht auf den Hintergrund
        self.backends = commands::backends_impl(&self.bg.core).ok().map(Arc::new);
        self.options = commands::global_options_impl(&self.bg.core).ok().map(Arc::new);
        match crate::arg("--dialog").as_deref() {
            Some("themes") => {
                self.open_menu = true;
                frameject::menu::hold_open(&self.ctx, "Themes");
            }
            Some("about") => self.about = true,
            Some(name) => crate::demo::dialog(self, name),
            None => {}
        }
    }

    /// Der Tresor ist offen.
    pub fn unlocked(&mut self) {
        self.gate = None;
        self.refresh();
        self.load_meta();
        self.explorer = Default::default();
        self.offer_rclone();
        self.bg.run(
            |s| explorer_open::explorer_edited_impl(s),
            |app, r| {
                if let Ok(list) = r {
                    app.edited = list;
                }
            },
        );
        let bg = self.bg.clone();
        update_cmd::auto_check(self.bg.core.clone(), move |found| bg.send(move |app| app.update = Some(found)));
    }

    /// Verbindungsarten und Optionen, die rclone kennt.
    pub fn load_meta(&mut self) {
        self.bg.run(
            |s| Ok((commands::backends_impl(s)?, commands::global_options_impl(s)?)),
            |app, r| match r {
                Ok((b, o)) => (app.backends, app.options, app.meta_error) = (Some(Arc::new(b)), Some(Arc::new(o)), None),
                Err(e) => app.meta_error = Some(e),
            },
        );
    }

    pub fn refresh(&mut self) {
        if self.shot.is_some() || self.gate.is_some() {
            return;
        }
        self.refreshed = Instant::now();
        if std::mem::replace(&mut self.refreshing, true) {
            self.refresh_again = true;
            return;
        }
        self.bg.run(
            |s| commands::get_state_impl(s),
            |app, r| {
                app.refreshing = false;
                match r {
                    Ok(state) => {
                        app.state = state;
                        if app.job().is_none() {
                            app.selected = app.sorted_jobs().first().copied();
                        }
                        if !app.state.remotes.iter().any(|r| Some(r.id) == app.remote) {
                            app.remote = app.state.remotes.first().map(|r| r.id);
                        }
                    }
                    Err(e) if e.key == "vault.locked" => {}
                    Err(e) => app.error(&e),
                }
                if std::mem::take(&mut app.refresh_again) {
                    app.refresh();
                }
            },
        );
    }

    pub fn error(&mut self, e: &CoreError) {
        self.messages.push_back(Message::error(t("Das hat nicht geklappt", "That did not work"), texts::error(e)));
    }

    pub fn info(&mut self, title: &str, text: impl Into<String>) {
        self.messages.push_back(Message::info(title, text));
    }

    pub fn ask(&mut self, title: impl Into<String>, text: impl Into<String>, icon: Art, yes: impl FnOnce(&mut App) + 'static) {
        self.ask = Some(Ask { message: Message::ask(title, text).icon(icon), yes: Box::new(yes) });
    }

    pub fn next_nr(&mut self) -> u64 {
        self.nr += 1;
        self.nr
    }

    /// Im Hintergrund arbeiten, danach neu laden; ein Fehler wird gemeldet.
    pub fn act(&mut self, work: impl FnOnce(&Arc<AppState>) -> syncject_core::error::Result<()> + Send + 'static) {
        self.bg.run(work, |app, r| {
            if let Err(e) = r {
                app.error(&e);
            }
            app.refresh();
        });
    }

    // ---- Jobs ----

    pub fn job(&self) -> Option<&JobView> {
        self.state.jobs.iter().find(|j| Some(j.id) == self.selected)
    }

    pub fn run_of(&self, id: u32) -> Option<&str> {
        self.state.running.iter().find(|r| r.1 == id).map(|r| r.0.as_str())
    }

    /// Läuft der Job, hier oder als geplanter Lauf in einem anderen Prozess?
    pub fn is_running(&self, j: &JobView) -> bool {
        self.run_of(j.id).is_some() || j.running_scheduled
    }

    /// Warum sich der Job gerade nicht starten lässt.
    pub fn blocked(&self, j: &JobView, dry: bool) -> Option<&'static str> {
        if self.is_running(j) {
            Some(t("Der Job läuft gerade.", "The job is running."))
        } else if !j.enabled {
            Some(t("Der Job ist deaktiviert.", "The job is disabled."))
        } else if !dry && j.mode == Mode::Sync && !j.fingerprint_ok {
            Some(t("Ein sync braucht erst einen freigegebenen Probelauf.", "A sync needs an approved dry run first."))
        } else {
            None
        }
    }

    pub fn start_run(&mut self, id: u32, dry: bool) {
        let bg = self.bg.clone();
        self.act(move |s| commands::start_run_impl(s, id, dry, Arc::new(move |ev| bg.send(move |app| app.run_event(ev)))).map(|_| ()));
    }

    pub fn cancel_run(&mut self, id: u32) {
        if let Some(run) = self.run_of(id).map(str::to_string) {
            self.act(move |s| commands::cancel_run_impl(s, run));
        }
    }

    pub fn set_enabled(&mut self, id: u32, on: bool) {
        if let Some(j) = self.state.jobs.iter_mut().find(|j| j.id == id) {
            j.enabled = on;
        }
        self.act(move |s| commands::set_job_enabled_impl(s, id, on));
    }

    pub fn delete_job(&mut self, id: u32) {
        let Some(j) = self.state.jobs.iter().find(|j| j.id == id) else { return };
        let text = tf(
            "{} wird gelöscht. Verlauf und Logs bleiben auf der Platte, ein Zeitplan wird mit abgemeldet.",
            "{} will be deleted. History and logs stay on disk, a schedule is removed as well.",
            &[&j.name],
        );
        self.ask(t("Job löschen?", "Delete job?"), text, Art::Trash, move |app| app.act(move |s| commands::delete_job_impl(s, id)));
    }

    pub fn open_log(&mut self, log: String) {
        self.act(move |s| commands::shell_open(&commands::open_log_impl(s, log)?));
    }

    pub fn repair_icons(&mut self, id: u32) {
        self.bg.run(
            move |s| commands::repair_folder_icons_impl(s, id),
            |app, r| match r {
                Ok(r) => {
                    let mut text = tf("{} Ordnersymbole gesetzt.", "{} folder icons set.", &[&r.count.to_string()]);
                    if !r.errors.is_empty() {
                        text += &tf(" {} ließen sich nicht setzen.", " {} could not be set.", &[&r.errors.len().to_string()]);
                    }
                    app.info(t("Ordnersymbole", "Folder icons"), text);
                }
                Err(e) => app.error(&e),
            },
        );
    }

    pub fn reload_history(&mut self) {
        self.history_gen += 1;
    }

    fn load_history(&mut self) {
        let key = self.job().map(|j| (j.id, j.last_run.as_ref().map(|r| r.run_id.clone()), self.history_gen));
        if key == self.history_key || self.shot.is_some() {
            return;
        }
        if key.as_ref().map(|k| k.0) != self.history_key.as_ref().map(|k| k.0) {
            self.history.clear();
        }
        self.history_key = key.clone();
        let Some((id, ..)) = key else { return };
        self.bg.run(
            move |s| commands::history_impl(s, id, 50),
            move |app, r| {
                if app.selected == Some(id) {
                    app.history = r.unwrap_or_default();
                }
            },
        );
    }

    fn run_event(&mut self, ev: RunEvent) {
        match ev {
            RunEvent::Started { run_id, job_id } => {
                self.live.insert(job_id, Live { run_id, ..Default::default() });
                self.refresh();
            }
            RunEvent::Lines { run_id, lines } => {
                if let Some(l) = self.live.values_mut().find(|l| l.run_id == run_id && !l.done) {
                    for line in lines.into_iter().filter(|l| !logline::is_noise(l)) {
                        l.total += 1;
                        l.lines.push_back(line);
                    }
                    let over = l.lines.len().saturating_sub(LIVE_LINES);
                    l.lines.drain(..over);
                }
            }
            RunEvent::Stats { run_id, stats } => {
                if let Some(l) = self.live.values_mut().find(|l| l.run_id == run_id && !l.done) {
                    l.stats = Some(stats);
                }
            }
            RunEvent::Finished { record } => {
                if let Some(l) = self.live.values_mut().find(|l| l.run_id == record.run_id) {
                    l.done = true;
                }
                if record.dry_run && self.closing.is_none() {
                    self.reports.push_back(record);
                }
                self.refresh();
            }
        }
    }

    // ---- Menüs ----

    fn lock_now(&mut self) {
        self.bg.run(
            |s| commands::lock_impl(s),
            |app, r| match r {
                Ok(()) => {
                    (app.dialog, app.live) = (None, BTreeMap::new());
                    app.state = UiState { groups: vec![], remotes: vec![], jobs: vec![], running: vec![] };
                    app.gate = Some(Gate::unlock());
                }
                Err(e) => app.error(&e),
            },
        );
    }

    fn menus(&mut self, ui: &mut Ui) {
        let (single, open) = (self.settings.single_menu, self.open_menu);
        let button = frameject::menu::menus(ui, single, |ui| self.all_menus(ui));
        if let (true, Some(button)) = (open, button) {
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&button));
        }
    }

    fn all_menus(&mut self, ui: &mut Ui) {
        let open = self.gate.is_none();
        ui.menu_button(t("Datei", "File"), |ui| {
            if Item::new(Art::New, t("Neuer Job...", "New job...")).key(t("Strg+N", "Ctrl+N")).enabled(open).show(ui) {
                self.new_job(None);
            }
            if Item::new(Art::Host, t("Neues Remote...", "New remote...")).enabled(open).show(ui) {
                self.new_remote();
            }
            if Item::new(Art::FolderAdd, t("Neue Gruppe...", "New group...")).enabled(open).show(ui) {
                self.dialog = Some(Dialog::group(None));
            }
            ui.separator();
            crate::edition::file_menu(self, ui, open);
            if Item::new(Art::Folder, t("Datenordner öffnen", "Open data folder")).enabled(open).show(ui) {
                self.act(|s| commands::shell_open(&commands::open_folder_impl(s)?));
            }
            ui.separator();
            let busy = (!self.state.running.is_empty() || self.explorer.busy()).then_some(t("Solange ein Job oder eine Übertragung läuft, geht das nicht.", "Not while a job or a transfer is running."));
            let set = self.has_password();
            let none = (!set).then_some(t("Dafür muss erst ein Master-Passwort eingerichtet sein.", "This needs a master password first."));
            if Item::new(Art::Lock, t("Sperren", "Lock")).key(t("Strg+L", "Ctrl+L")).enabled(open).why(none.or(busy)).show(ui) {
                self.lock_now();
            }
            let name = if set { t("Master-Passwort ändern...", "Change master password...") } else { t("Master-Passwort einrichten...", "Set up master password...") };
            if Item::new(Art::Key, name).enabled(open).show(ui) {
                self.dialog = Some(Dialog::password(if set { PasswordStep::Change } else { PasswordStep::Set }));
            }
            if set && Item::new(Art::Delete, t("Master-Passwort entfernen...", "Remove master password...")).enabled(open).show(ui) {
                self.dialog = Some(Dialog::password(PasswordStep::Remove));
            }
            ui.separator();
            if item(ui, Art::Exit, t("Beenden", "Exit")) {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
        ui.menu_button(t("Job", "Job"), |ui| match self.job().cloned().filter(|_| open) {
            Some(j) => self.job_menu(ui, &j),
            None => {
                Item::new(Art::Play, t("Starten", "Start")).key("F9").enabled(false).show(ui);
                Item::new(Art::View, t("Probelauf", "Dry run")).key("F8").enabled(false).show(ui);
            }
        });
        let view = ui.menu_button(t("Ansicht", "View"), |ui| {
            let before = self.settings.clone();
            let tick = |on: bool| on.then_some(Art::Check);
            for (v, name) in [(View::List, t("Liste mit Details", "List with details")), (View::Tiles, t("Kacheln", "Tiles")), (View::Table, t("Tabelle", "Table"))] {
                if item(ui, tick(self.settings.core.view == v), name) {
                    self.settings.core.view = v;
                }
            }
            ui.separator();
            if item(ui, tick(self.settings.core.log_open), t("Log anzeigen", "Show log")) {
                self.settings.core.log_open ^= true;
            }
            if item(ui, tick(self.explorer.show_all), t("Ausgeblendete Dateien zeigen", "Show hidden files")) {
                self.explorer.show_all ^= true;
            }
            if Item::new(Art::Filter, t("Ausgeblendete Dateien festlegen...", "Choose hidden files...")).enabled(open).show(ui) {
                self.dialog = Some(Dialog::hidden(&self.settings.core.explorer));
            }
            if item(ui, tick(self.settings.menu_in_title), t("Menü in der Titelleiste", "Menu in the title bar")) {
                self.settings.menu_in_title ^= true;
            }
            if item(ui, tick(self.settings.single_menu), frameject::menu::single_label()) {
                self.settings.single_menu ^= true;
            }
            ui.separator();
            view::themes_menu(ui, &mut self.settings.look);
            view::font_menu(ui, &mut self.settings.font, &fonts::UI_FONTS);
            view::size_menu(ui, &mut self.settings.size);
            submenu(ui, Art::Language, t("Sprache", "Language"), true, |ui| {
                if item(ui, tick(self.settings.core.lang.is_none()), t("Automatisch (Sprache von Windows)", "Automatic (language of Windows)")) {
                    self.settings.core.lang = None;
                }
                ui.separator();
                for l in &i18n::ALL {
                    if item(ui, tick(self.settings.core.lang.as_ref() == Some(&l.lang)), l.own) {
                        self.settings.core.lang = Some(l.lang.clone());
                    }
                }
            });
            if self.settings.core.lang != before.core.lang {
                self.settings.apply_lang();
            }
        });
        if self.open_menu && !self.settings.single_menu {
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&view.response));
        }
        ui.menu_button(t("Hilfe", "Help"), |ui| {
            if Item::new(Art::Refresh, t("Nach Updates suchen...", "Check for updates...")).enabled(open).show(ui) {
                self.open_update();
            }
            if item(ui, Art::Help, t("Über Syncject", "About Syncject")) {
                self.about = true;
            }
        });
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if self.gate.is_some() || self.dialog.is_some() || self.ask.is_some() || !self.messages.is_empty() || ctx.text_edit_focused() || egui::Popup::is_any_open(ctx) {
            return;
        }
        let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        // Hat ein Knopf den Fokus, gehört ihm die Eingabetaste
        let free = ctx.memory(|m| m.focused().is_none());
        if hit(Modifiers::CTRL, Key::N) {
            self.new_job(None);
        }
        if hit(Modifiers::CTRL, Key::L) {
            self.lock_now();
        }
        for (k, p) in [(Key::Num1, Page::Jobs), (Key::Num2, Page::Remotes), (Key::Num3, Page::Explorer)] {
            if hit(Modifiers::CTRL, k) {
                self.page = p;
            }
        }
        match self.page {
            Page::Jobs => {
                if let Some(j) = self.job().cloned() {
                    if hit(Modifiers::NONE, Key::F8) && self.blocked(&j, true).is_none() {
                        self.start_run(j.id, true);
                    }
                    if hit(Modifiers::NONE, Key::F9) && self.blocked(&j, false).is_none() {
                        self.start_run(j.id, false);
                    }
                    if hit(Modifiers::NONE, Key::F4) || (free && hit(Modifiers::NONE, Key::Enter)) {
                        self.edit_job(j.id);
                    }
                    if hit(Modifiers::NONE, Key::Delete) {
                        self.delete_job(j.id);
                    }
                }
                let step = hit(Modifiers::NONE, Key::ArrowDown) as i32 - hit(Modifiers::NONE, Key::ArrowUp) as i32;
                if step != 0 {
                    let all = self.sorted_jobs();
                    let at = all.iter().position(|id| Some(*id) == self.selected).map_or(0, |i| i as i32 + step);
                    self.selected = all.get(at.clamp(0, all.len().saturating_sub(1) as i32) as usize).copied().or(self.selected);
                }
            }
            Page::Remotes => {
                if let Some(id) = self.remote {
                    if hit(Modifiers::NONE, Key::F4) || (free && hit(Modifiers::NONE, Key::Enter)) {
                        self.edit_remote(id);
                    }
                    if hit(Modifiers::NONE, Key::Delete) {
                        self.delete_remote(id);
                    }
                }
            }
            Page::Explorer => crate::explorer::keys(self, ctx),
        }
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        let pal = theme::current(ui.ctx());
        ui::bar(ui, egui::Panel::top("toolbar"), pal.toolbar, egui::Margin { left: 6, right: 6, top: 4, bottom: 4 }, |ui| {
            ui.horizontal(|ui| {
                for (p, art, name) in [(Page::Jobs, Art::Sync, t("Jobs", "Jobs")), (Page::Remotes, Art::Hosts, t("Remotes", "Remotes")), (Page::Explorer, Art::Panes, t("Explorer", "Explorer"))] {
                    if ui::tool_button(ui, art, name, self.page == p).clicked() {
                        self.page = p;
                    }
                }
                ui.separator();
                match self.page {
                    Page::Jobs => self.job_tools(ui),
                    Page::Remotes => self.remote_tools(ui),
                    Page::Explorer => crate::explorer::tools(self, ui),
                }
            });
        });
    }

    fn job_tools(&mut self, ui: &mut Ui) {
        let job = self.job().cloned();
        if ui::tool_button(ui, Art::Add, t("Neuer Job", "New job"), false).clicked() {
            self.new_job(None);
        }
        ui.add_enabled_ui(job.is_some(), |ui| {
            if ui::tool_button(ui, Art::Edit, t("Bearbeiten", "Edit"), false).clicked() {
                self.edit_job(self.selected.unwrap_or_default());
            }
        });
        ui.separator();
        for (art, name, dry) in [(Art::View, t("Probelauf", "Dry run"), true), (Art::Play, t("Starten", "Start"), false)] {
            let why = job.as_ref().and_then(|j| self.blocked(j, dry));
            ui.add_enabled_ui(job.is_some() && why.is_none(), |ui| {
                if ui::why(ui::tool_button(ui, art, name, false), why).clicked() {
                    self.start_run(self.selected.unwrap_or_default(), dry);
                }
            });
        }
        let mine = job.as_ref().is_some_and(|j| self.run_of(j.id).is_some());
        ui.add_enabled_ui(mine, |ui| {
            if ui::tool_button(ui, Art::Stop, t("Abbrechen", "Cancel"), false).clicked() {
                self.cancel_run(self.selected.unwrap_or_default());
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            for (v, art, name) in [(View::Table, Art::Logbook, t("Tabelle", "Table")), (View::Tiles, Art::Overview, t("Kacheln", "Tiles")), (View::List, Art::Tree, t("Liste mit Details", "List with details"))] {
                let r = ui::tool_button(ui, art, "", self.settings.core.view == v).on_hover_text(name);
                ui::name_button(&r, name);
                if r.clicked() {
                    self.settings.core.view = v;
                }
            }
        });
    }

    // ---- Log und Statuszeile ----

    fn log(&mut self, ui: &mut Ui) {
        let pal = theme::current(ui.ctx());
        let Some(job) = self.job().cloned() else { return };
        let mut open_log = None;
        let height = self.settings.core.log_height.map_or(150.0, |h| h as f32);
        let panel = egui::Panel::bottom("log").resizable(true).default_size(height).min_size(60.0).frame(egui::Frame::new().fill(pal.grid_bg));
        let out = panel.show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let live = self.live.get(&job.id);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), egui::Sense::hover());
            ui.painter().add(theme::bar(r, pal.dock_header, &pal));
            grid::icon(ui, Art::Logbook, r.left_center() + vec2(8.0, 0.0), true);
            let inner = Rect::from_min_max(r.min + vec2(30.0, 0.0), r.max - vec2(8.0, 0.0));
            grid::text(ui, inner, Align2::LEFT_CENTER, &tf("Log: {}", "Log: {}", &[&job.name]), grid::body(ui), pal.text);
            let count = live.map_or(String::new(), |l| {
                let shown = l.lines.len();
                let n = if l.total > shown { tf("letzte {} von {} Zeilen", "last {} of {} lines", &[&shown.to_string(), &l.total.to_string()]) } else { tf("{} Zeilen", "{} lines", &[&shown.to_string()]) };
                if l.done { format!("{n}, {}", t("beendet", "finished")) } else { n }
            });
            grid::text(ui, inner, Align2::RIGHT_CENTER, &count, grid::small(ui), pal.text_weak);
            let Some(live) = live else {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    if job.running_scheduled {
                        ui.label(t("Der Job läuft gerade nach Zeitplan, sein Log schreibt er in eine Datei.", "The job is running on its schedule and writes its log to a file."));
                    } else {
                        ui.colored_label(pal.text_weak, t("In dieser Sitzung noch keine Ausgabe.", "No output in this session yet."));
                    }
                    let last = job.running_log.clone().or_else(|| job.last_run.as_ref().map(|r| r.log.clone())).filter(|l| !l.is_empty());
                    if let Some(l) = last {
                        if ui.link(t("Letztes Log öffnen", "Open last log")).clicked() {
                            open_log = Some(l);
                        }
                    }
                });
                ui.allocate_space(ui.available_size());
                return;
            };
            let cols = [grid::Col("", 84.0, false), grid::Col("", 180.0, false), grid::Col("", 80.0, true), grid::Col("", 0.0, false)];
            egui::ScrollArea::vertical().id_salt(("log", job.id)).auto_shrink(false).stick_to_bottom(true).show_rows(ui, 19.0, live.lines.len(), |ui, range| {
                for l in live.lines.range(range) {
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 19.0), egui::Sense::hover());
                    let c = grid::cells(r, &cols);
                    let row = logline::row(l);
                    let col = match row.tone {
                        Tone::Plain => pal.text,
                        Tone::Deleted => pal.warn,
                        Tone::Warn => pal.warn,
                        Tone::Error => pal.danger,
                    };
                    let mono = FontId::new(grid::body(ui).size - 1.0, FontFamily::Monospace);
                    let pad = vec2(8.0, 0.0);
                    grid::text(ui, c[0].shrink2(pad), Align2::LEFT_CENTER, &row.time, mono, pal.text_weak);
                    grid::text(ui, c[1].shrink2(pad), Align2::LEFT_CENTER, &row.action, grid::body(ui), col);
                    grid::text(ui, c[2].shrink2(pad), Align2::RIGHT_CENTER, &row.size, grid::body(ui), pal.text_weak);
                    grid::text(ui, c[3].shrink2(pad), Align2::LEFT_CENTER, &row.text, grid::body(ui), if row.tone == Tone::Error { pal.danger } else { pal.text });
                    if row.tone == Tone::Error {
                        resp.on_hover_text(&row.text);
                    }
                }
            });
        });
        self.settings.core.log_height = Some(out.response.rect.height().round() as u32);
        if let Some(l) = open_log {
            self.open_log(l);
        }
    }

    fn status(&mut self, ui: &mut Ui) {
        let pal = theme::current(ui.ctx());
        let n = self.state.jobs.iter().filter(|j| self.is_running(j)).count();
        let next = self.state.jobs.iter().filter(|j| j.enabled).filter_map(|j| Some((j.schedule.as_ref()?.next_run.clone().filter(|_| j.schedule.as_ref().is_some_and(|s| s.schedule.enabled))?, j))).min_by(|a, b| a.0.cmp(&b.0));
        let next = next.map(|(at, j)| tf("Nächster Lauf: {}, {}", "Next run: {}, {}", &[&j.name, &format::when_text(&at)]));
        let (mut update, mut get, wish) = (false, false, self.rclone_wish());
        ui::bar(ui, egui::Panel::bottom("status"), pal.status, egui::Margin::symmetric(8, 3), |ui| {
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(vec2(10.0, 14.0), egui::Sense::hover());
                let (mark, col) = if n > 0 { (ui::Mark::Half, pal.accent) } else { (ui::Mark::Off, pal.text_weak) };
                ui::paint_mark(ui.painter(), dot.center(), 4.0, mark, col);
                ui.label(match n {
                    0 => t("Kein Job läuft", "No job running").to_string(),
                    1 => t("1 Job läuft", "1 job running").to_string(),
                    n => tf("{} Jobs laufen", "{} jobs running", &[&n.to_string()]),
                });
                if let Some(next) = &next {
                    ui.separator();
                    ui.label(next);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    match &self.rclone {
                        Some(Ok(v)) if !wish => {
                            ui.colored_label(pal.text_weak, format!("rclone {v}"));
                        }
                        Some(Ok(v)) => get = ui.link(format!("rclone {v}")).on_hover_text(t("Es gibt eine neuere Version.", "There is a newer version.")).clicked(),
                        Some(Err(e)) if wish => get = ui.link(egui::RichText::new(t("rclone fehlt, herunterladen...", "rclone is missing, download...")).color(pal.danger)).on_hover_text(texts::error(e)).clicked(),
                        Some(Err(e)) => {
                            ui.colored_label(pal.danger, t("rclone nicht gefunden", "rclone not found")).on_hover_text(texts::error(e));
                        }
                        None => {}
                    }
                    if let Some(u) = &self.update {
                        ui.separator();
                        update = ui.link(tf("Version {} ist da", "Version {} is available", &[&u.version])).clicked();
                    }
                });
            });
        });
        if update {
            self.open_update();
        }
        if get {
            self.dialog = Some(Dialog::Rclone(Default::default()));
        }
    }

    // ---- Schließen ----

    fn close_wish(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.quit || window::session_ending() {
            return;
        }
        if explorer_cmd::close_needs_prompt(&self.bg.core) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.closing.get_or_insert(false);
        } else {
            self.quit = true;
        }
    }

    /// Jobs, Übertragungen oder geänderte Kopien sind noch offen: erst fragen.
    fn closing(&mut self, ctx: &egui::Context) {
        let Some(waiting) = self.closing else { return };
        let (mut open, mut go) = (true, false);
        let (jobs, moves, edited) = (self.state.running.len(), self.explorer.running(), self.edited.len());
        let mut cancel = false;
        dialog::titled(ctx, dialogs::window(ctx, "schliessen", 400.0), Art::Exit, t("Syncject beenden?", "Exit Syncject?"), if waiting { None } else { Some(&mut open) }, |ui| {
            ui.set_width(400.0);
            if jobs > 0 {
                ui.label(if jobs == 1 { t("1 Job läuft noch, er wird abgebrochen.", "1 job is still running, it will be cancelled.").into() } else { tf("{} Jobs laufen noch, sie werden abgebrochen.", "{} jobs are still running, they will be cancelled.", &[&jobs.to_string()]) });
            }
            if moves > 0 {
                ui.label(tf("Im Explorer laufen noch {} Übertragungen, sie werden abgebrochen.", "{} transfers are still running in the explorer, they will be cancelled.", &[&moves.to_string()]));
            }
            if edited > 0 {
                ui.label(tf("{} geöffnete Dateien sind geändert und nicht hochgeladen. Sie bleiben erhalten, Syncject fragt beim nächsten Start wieder.", "{} opened files are changed and not uploaded. They are kept, Syncject asks again at the next start.", &[&edited.to_string()]));
            }
            ui.add_space(8.0);
            dialog::footer_row(ui, |ui| {
                let (a, b) = dialog::main_and_cancel(ui, if waiting { t("Warte auf rclone ...", "Waiting for rclone ...") } else { t("Beenden", "Exit") }, !waiting, t("Abbrechen", "Cancel"));
                go = a.clicked();
                cancel |= b.clicked() && !waiting;
            });
        });
        open &= !cancel;
        if go {
            self.closing = Some(true);
            self.bg.run(
                |s| {
                    commands::confirm_close_impl(s);
                    Ok(())
                },
                |app, _| app.exit(),
            );
        } else if !open {
            self.closing = None;
        }
    }

    pub fn exit(&mut self) {
        self.quit = true;
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    // ---- Einstellungen ----

    /// Kurz nach der letzten Änderung speichern, immer nur ein Mal gleichzeitig.
    fn save_settings(&mut self) {
        if self.shot.is_some() {
            return;
        }
        let now = self.settings.to_core();
        if now == self.saved {
            self.save_at = None;
            return;
        }
        let due = *self.save_at.get_or_insert_with(|| Instant::now() + Duration::from_millis(700));
        if self.saving || Instant::now() < due {
            self.ctx.request_repaint_after(Duration::from_millis(200));
            return;
        }
        (self.saving, self.save_at) = (true, None);
        self.saved = now.clone();
        self.bg.run(
            move |s| commands::save_settings_impl(s, now),
            |app, r| {
                app.saving = false;
                if let Err(e) = r {
                    app.error(&e);
                }
            },
        );
    }
}

impl window::WindowApp for App {
    fn logic(&mut self, ctx: &egui::Context) {
        self.settings.look.follow_system(ctx);
        while let Ok(msg) = self.rx.try_recv() {
            msg(self);
        }
        if self.gate.is_none() {
            self.load_history();
            if self.refreshed.elapsed() >= REFRESH {
                self.refresh();
            }
            ctx.request_repaint_after(REFRESH);
            crate::explorer::tick(self);
            if self.dialog.is_none() {
                if let Some(record) = self.reports.pop_front() {
                    self.open_report(record);
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.close_wish(&ctx);
        self.keys(&ctx);
        let mut bar = std::mem::take(&mut self.title_bar);
        bar.show(ui, self.settings.menu_in_title, NAME, |ui| self.menus(ui), |_| None);
        self.title_bar = bar;
        if self.gate.is_some() {
            let pal = theme::current(&ctx);
            egui::CentralPanel::default().frame(egui::Frame::new().fill(pal.bg)).show(ui, |_| {});
            crate::gate::show(self, &ctx);
        } else {
            self.toolbar(ui);
            self.status(ui);
            crate::explorer::edited_bar(self, ui);
            if self.settings.core.log_open && self.page == Page::Jobs {
                self.log(ui);
            }
            match self.page {
                Page::Jobs => self.jobs(ui),
                Page::Remotes => self.remotes(ui),
                Page::Explorer => crate::explorer::show(self, ui),
            }
            dialogs::show(self, &ctx);
        }
        if let Some(a) = self.ask.take() {
            match a.message.show(&ctx) {
                None => self.ask = Some(a),
                Some(Answer::Yes) => (a.yes)(self),
                Some(Answer::No) => {}
            }
        } else if let Some(m) = self.messages.front() {
            if m.show(&ctx).is_some() {
                self.messages.pop_front();
            }
        }
        self.closing(&ctx);
        let facts = Facts {
            name: NAME.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            lines: vec![t("Dateien abgleichen und sichern mit rclone", "Sync and back up files with rclone").into()],
            details: vec![format!("rclone {}", self.rclone.as_ref().and_then(|r| r.as_ref().ok()).map_or("?", |v| v.as_str())), tf("Daten: {}", "Data: {}", &[&self.bg.core.paths.root.display().to_string()])],
            licenses: format!("{}{}", crate::edition::LICENSE, include_str!("../assets/LICENSES.txt")),
            ..Default::default()
        };
        self.about_dialog.show(&ctx, &mut self.about, &facts, |_| {});
        dialog::block_behind(&ctx);
        self.title_bar.publish(&ctx);
        self.save_settings();
        if let Some(s) = &mut self.shot {
            self.quit |= s.tick(&ctx);
        }
    }

    fn raw_input_hook(&mut self, _: &egui::Context, raw: &mut egui::RawInput) {
        // Im Explorer wechselt Tab die Spalte, egui würde damit den Fokus weiterreichen
        if self.page == Page::Explorer && self.gate.is_none() && self.dialog.is_none() && self.ask.is_none() && self.messages.is_empty() && !self.explorer.typing {
            let tab = |e: &egui::Event| matches!(e, egui::Event::Key { key: Key::Tab, .. });
            self.explorer.switch |= raw.events.iter().any(|e| tab(e) && matches!(e, egui::Event::Key { pressed: true, .. }));
            raw.events.retain(|e| !tab(e));
        }
    }

    fn on_exit(&mut self) {
        frameject::crash::exiting();
        if self.shot.is_some() {
            return;
        }
        if let Some((place, maximized)) = frameject::placement::read(self.hwnd) {
            (self.settings.place, self.settings.maximized) = (place.to_string(), maximized);
        }
        commands::confirm_close_impl(&self.bg.core);
        let _ = commands::save_settings_impl(&self.bg.core, self.settings.to_core());
        // Der Schlüssel des Tresors soll nicht länger als nötig im Speicher stehen
        *lock(&self.bg.core.vault) = None;
    }
}
