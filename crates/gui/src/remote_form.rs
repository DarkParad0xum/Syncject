//! Remote anlegen und bearbeiten: erst die Art wählen, dann die üblichen Felder, dahinter alles, was
//! rclone für diese Art kennt.

use std::collections::BTreeMap;

use egui::{vec2, RichText, TextEdit, Ui};
use syncject_app::i18n::{t, tf};
use frameject::look::Art;
use frameject::{dialog, theme, ui};
use syncject_app::commands::{self, RemoteInput, RemoteView};
use syncject_core::error::CoreError;
use syncject_core::meta::{BackendDef, OptionDef, OptionKind};
use syncject_core::remote_ops::HostKey;

use crate::app::App;
use crate::dialogs::{self, Dialog};
use crate::options::{self, Opts, Val};
use crate::{format, grid, texts};

const WIDTH: f32 = 600.0;
const HEIGHT: f32 = 330.0;
/// Arten, die auf ein anderes Remote zeigen. Das kann rclone hier nur bei lokalen Pfaden: die Remotes
/// eines Laufs heißen anders als hier.
const WRAPPERS: [&str; 8] = ["alias", "crypt", "union", "combine", "chunker", "hasher", "compress", "cache"];

/// Felder, die Syncject bei den häufigen Arten selbst abfragt.
fn handmade(backend: &str) -> &'static [&'static str] {
    match backend {
        "sftp" => &["host", "port", "user", "pass", "key_pem"],
        "smb" => &["host", "port", "user", "pass", "domain"],
        "webdav" => &["url", "vendor", "user", "pass"],
        _ => &[],
    }
}

/// Felder, die Syncject selbst setzt. Schlüssel liegen im Tresor, nie als Pfad oder im ssh-agent.
fn hidden(backend: &str) -> &'static [&'static str] {
    match backend {
        "sftp" => &["key_file_pass", "known_hosts_file", "host_key_algorithms", "key_file", "pubkey_file", "key_use_agent"],
        _ => &[],
    }
}

fn default_port(backend: &str) -> &'static str {
    match backend {
        "sftp" => "22",
        "smb" => "445",
        _ => "",
    }
}

/// Gehört ein Feld zum gewählten Anbieter? Leer passt immer, "!" am Anfang kehrt die Liste um.
fn provider_matches(expr: &str, provider: &str) -> bool {
    if expr.is_empty() {
        return true;
    }
    let (negate, list) = expr.strip_prefix('!').map_or((false, expr), |l| (true, l));
    list.split(',').any(|p| p.trim() == provider) != negate
}

/// Alle Felder einer Art ohne die von Hand gemachten, je Name nur das zum Anbieter passende.
fn shown<'a>(b: &'a BackendDef, provider: &str) -> Vec<&'a OptionDef> {
    let mut out: Vec<&OptionDef> = Vec::new();
    for o in &b.options {
        let skip = handmade(&b.name).contains(&o.name.as_str()) || hidden(&b.name).contains(&o.name.as_str()) || (b.oauth && o.name == "token");
        if !skip && !out.iter().any(|x| x.name == o.name) && (provider.is_empty() || provider_matches(&o.group, provider)) {
            out.push(o);
        }
    }
    out
}

enum Test {
    Running,
    Ok,
    Failed(CoreError),
}

pub struct RemoteForm {
    pub nr: u64,
    id: Option<u32>,
    pub backend: Option<String>,
    search: String,
    pub tab: usize,
    name: String,
    opts: Opts,
    table: options::Table,
    host_key: Option<String>,
    /// `host:port`, für den der Host-Key bestätigt wurde
    host_key_for: String,
    token: Option<String>,
    key: Option<(String, String)>,
    test: Option<Test>,
    /// Fingerprint zur Bestätigung; danach gleich testen?
    pending: Option<(HostKey, bool)>,
    signing_in: bool,
    pub busy: bool,
    pub error: Option<CoreError>,
    initial: String,
    discard: bool,
}

impl RemoteForm {
    fn new(nr: u64, r: Option<&RemoteView>) -> RemoteForm {
        let fields = r.map(|r| r.fields.clone()).unwrap_or_default();
        let mut f = RemoteForm {
            nr,
            id: r.map(|r| r.id),
            backend: r.map(|r| r.backend.clone()),
            search: String::new(),
            tab: 0,
            name: r.map(|r| r.name.clone()).unwrap_or_default(),
            opts: Opts::from_fields(&fields, r.map(|r| r.secret_keys.clone()).unwrap_or_default()),
            table: Default::default(),
            host_key: r.and_then(|r| r.host_key.clone()),
            host_key_for: String::new(),
            token: None,
            key: None,
            test: None,
            pending: None,
            signing_in: false,
            busy: false,
            error: None,
            initial: String::new(),
            discard: false,
        };
        if f.host_key.is_some() {
            f.host_key_for = f.endpoint();
        }
        f.initial = f.state(&[]);
        f
    }

    fn choose(&mut self, backend: &str) {
        self.backend = Some(backend.into());
        if backend == "webdav" {
            self.opts.set("vendor", Val::Text("other".into()));
        }
        self.initial = self.state(&[]);
    }

    fn kind(&self) -> &str {
        self.backend.as_deref().unwrap_or_default()
    }

    /// `host:port` mit Vorgabeport.
    fn endpoint(&self) -> String {
        let port = self.opts.text("port");
        format!("{}:{}", self.opts.text("host").trim(), if port.trim().is_empty() { default_port(self.kind()) } else { port.trim() })
    }

    fn needs_host_key(&self) -> bool {
        self.kind() == "sftp" && (self.host_key.is_none() || self.host_key_for != self.endpoint())
    }

    /// Zeigt der Server für denselben Host und Port einen anderen Schlüssel als gespeichert?
    fn key_changed(&self, line: &str) -> bool {
        let key = |l: &str| l.split_whitespace().skip(1).map(str::to_string).collect::<Vec<_>>();
        self.host_key.as_ref().is_some_and(|old| self.host_key_for == self.endpoint() && key(old) != key(line))
    }

    fn input(&self, defs: &[OptionDef]) -> RemoteInput {
        let mut secrets: BTreeMap<String, Option<String>> = self.opts.secrets.iter().filter(|(_, v)| v.is_some()).map(|(k, v)| (k.clone(), v.clone())).collect();
        if self.key.is_some() {
            secrets.remove("key_pem");
        }
        RemoteInput {
            id: self.id,
            name: self.name.trim().into(),
            backend: self.kind().into(),
            fields: self.opts.fields(defs),
            secrets,
            host_key: self.host_key.clone(),
            token_ref: self.token.clone(),
            key_ref: self.key.as_ref().map(|k| k.0.clone()),
        }
    }

    /// Stand zum Vergleichen, ohne Werte von Geheimnissen.
    fn state(&self, defs: &[OptionDef]) -> String {
        let i = self.input(defs);
        let secrets: Vec<_> = i.secrets.iter().map(|(k, v)| (k, v.as_ref().map(|v| v.len()))).collect();
        format!("{:?}", (i.name, i.backend, i.fields, secrets, i.host_key, i.token_ref, i.key_ref))
    }
}

/// Das offene Formular mit dieser Nummer, falls es noch da ist.
fn form(app: &mut App, nr: u64) -> Option<&mut RemoteForm> {
    match &mut app.dialog {
        Some(Dialog::Remote(f)) if f.nr == nr => Some(f),
        _ => None,
    }
}

impl App {
    pub fn new_remote(&mut self) {
        self.dialog = Some(Dialog::Remote(Box::new(RemoteForm::new(self.nr + 1, None))));
        self.next_nr();
    }

    pub fn edit_remote(&mut self, id: u32) {
        let nr = self.next_nr();
        self.dialog = self.state.remotes.iter().find(|r| r.id == id).map(|r| Dialog::Remote(Box::new(RemoteForm::new(nr, Some(r)))));
    }

    /// Verbindung eines gespeicherten Remotes testen, ohne das Formular.
    pub fn test_remote(&mut self, id: u32) {
        let Some(r) = self.state.remotes.iter().find(|r| r.id == id) else { return };
        let (name, input) = (r.name.clone(), RemoteForm::new(0, Some(r)).input(&[]));
        self.tested.insert(id, false);
        self.bg.run(
            move |s| commands::test_remote_impl(s, input),
            move |app, r| match r {
                Ok(()) => {
                    app.tested.insert(id, true);
                    app.info(&name, t("Die Verbindung klappt.", "The connection works."));
                }
                Err(e) => {
                    app.tested.remove(&id);
                    app.error(&e);
                }
            },
        );
    }

    fn test_form(&mut self, f: &mut RemoteForm, defs: &[OptionDef]) {
        f.test = Some(Test::Running);
        let (nr, input) = (f.nr, f.input(defs));
        self.bg.run(
            move |s| commands::test_remote_impl(s, input),
            move |app, r| {
                if let Some(f) = form(app, nr) {
                    f.test = Some(r.map_or_else(Test::Failed, |()| Test::Ok));
                }
            },
        );
    }

    fn fetch_key(&mut self, f: &mut RemoteForm, then_test: bool) {
        f.test = Some(Test::Running);
        let (nr, host) = (f.nr, f.opts.text("host").trim().to_string());
        let port = f.endpoint().rsplit(':').next().and_then(|p| p.parse().ok()).unwrap_or(22);
        self.bg.run(
            move |s| commands::fetch_host_key_impl(s, host, port),
            move |app, r| {
                let Some(f) = form(app, nr) else { return };
                match r {
                    Ok(key) => (f.test, f.pending) = (None, Some((key, then_test))),
                    Err(e) => f.test = Some(Test::Failed(e)),
                }
            },
        );
    }

    fn sign_in(&mut self, f: &mut RemoteForm) {
        (f.signing_in, f.error) = (true, None);
        let (nr, backend) = (f.nr, f.kind().to_string());
        self.bg.run(
            move |s| commands::authorize_impl(s, backend),
            move |app, r| {
                let Some(f) = form(app, nr) else { return };
                f.signing_in = false;
                match r {
                    Ok(token) => f.token = Some(token),
                    Err(e) => f.error = Some(e),
                }
            },
        );
    }

    fn save_remote(&mut self, f: &mut RemoteForm, defs: &[OptionDef]) {
        (f.busy, f.error) = (true, None);
        let (nr, input) = (f.nr, f.input(defs));
        self.bg.run(
            move |s| commands::save_remote_impl(s, input),
            move |app, r| {
                let ours = form(app, nr).is_some();
                match r {
                    Ok(id) => {
                        app.remote = Some(id);
                        app.tested.remove(&id);
                        if ours {
                            app.dialog = None;
                        }
                        app.refresh();
                    }
                    Err(e) => match form(app, nr) {
                        Some(f) => (f.busy, f.error) = (false, Some(e)),
                        None => app.error(&e),
                    },
                }
            },
        );
    }
}

pub fn show(f: &mut RemoteForm, app: &mut App, ctx: &egui::Context) -> bool {
    let backends = app.backends.clone();
    let title = if f.id.is_some() { tf("Remote bearbeiten: {}", "Edit remote: {}", &[f.name.trim()]) } else { t("Neues Remote", "New remote").into() };
    let mut open = true;
    let mut act = Act::None;
    let def = backends.as_ref().and_then(|b| b.iter().find(|b| Some(&b.name) == f.backend.as_ref()));
    let defs: &[OptionDef] = def.map_or(&[], |d| &d.options);
    dialog::titled(ctx, dialogs::window(ctx, "remote", WIDTH), Art::Host, &title, (!f.busy).then_some(&mut open), |ui| {
        ui.set_width(WIDTH);
        match (&backends, &app.meta_error, def) {
            (None, Some(e), _) => dialogs::error(ui, &texts::error(e)),
            (None, None, _) => {
                ui.label(t("Lädt ...", "Loading ..."));
            }
            (Some(_), _, Some(b)) => {
                act = editor(f, b, ui);
            }
            (Some(all), _, None) if f.backend.is_none() => picker(f, all, ui),
            _ => dialogs::error(ui, &tf("Unbekannte Art: {}", "Unknown type: {}", &[f.kind()])),
        }
    });
    if let Some((key, then_test)) = &f.pending {
        let (then_test, mut keep, mut trust) = (*then_test, true, false);
        dialog::titled(ctx, dialogs::window(ctx, "hostkey", 440.0), Art::Shield, t("Host-Key prüfen", "Check host key"), Some(&mut keep), |ui| {
            ui.set_width(440.0);
            let pal = theme::current(ui.ctx());
            if f.key_changed(&key.known_hosts_line) {
                ui.colored_label(pal.danger, tf(
                    "Achtung: Der Host-Key von {} hat sich geändert. Entweder wurde der Server neu aufgesetzt oder jemand gibt sich als er aus. Vertrau ihm nur, wenn du den Grund kennst.",
                    "Warning: the host key of {} has changed. Either the server was reinstalled or someone is impersonating it. Only trust it if you know why.",
                    &[&f.endpoint()],
                ));
                ui.add_space(6.0);
            }
            ui.label(tf("{} meldet diesen Fingerprint:", "{} reports this fingerprint:", &[&f.endpoint()]));
            ui.label(RichText::new(&key.fingerprint).monospace());
            ui.add_space(4.0);
            ui.label(RichText::new(t("Vergleich ihn mit dem Server (ssh-keygen -lf auf dem Host-Key), bevor du ihm vertraust.", "Compare it with the server (ssh-keygen -lf on the host key) before you trust it.")).weak());
            ui.add_space(8.0);
            dialog::footer_row(ui, |ui| {
                let (a, b) = dialog::main_and_cancel(ui, t("Vertrauen", "Trust"), true, t("Abbrechen", "Cancel"));
                trust = a.clicked();
                if b.clicked() {
                    act = Act::Distrust;
                }
            });
        });
        if trust {
            f.host_key = Some(key.known_hosts_line.clone());
            f.host_key_for = f.endpoint();
            f.pending = None;
            if then_test {
                act = Act::Test;
            }
        } else if !keep || matches!(act, Act::Distrust) {
            f.pending = None;
        }
    }
    match act {
        Act::Save => app.save_remote(f, defs),
        Act::Test if f.needs_host_key() => app.fetch_key(f, true),
        Act::Test => app.test_form(f, defs),
        Act::HostKey => app.fetch_key(f, false),
        Act::SignIn => app.sign_in(f),
        Act::KeyFile => {
            if let Some(p) = crate::pick::file(t("SSH-Key wählen", "Choose SSH key")) {
                let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                match commands::read_key_file_impl(&app.bg.core, p.display().to_string()) {
                    Ok(key) => (f.key, f.error) = (Some((key, name)), None),
                    Err(e) => f.error = Some(e),
                }
            }
        }
        Act::Close => open = false,
        Act::None | Act::Distrust => {}
    }
    if !open && !f.discard && f.backend.is_some() && f.state(defs) != f.initial {
        f.discard = true;
        let nr = f.nr;
        app.ask(t("Änderungen verwerfen?", "Discard changes?"), t("Du hast Änderungen, die noch nicht gespeichert sind.", "You have changes that are not saved yet."), Art::Warning, move |app| {
            if form(app, nr).is_some() {
                app.dialog = None;
            }
        });
        return true;
    }
    f.discard = false;
    open
}

enum Act {
    None,
    Save,
    Test,
    HostKey,
    KeyFile,
    SignIn,
    Distrust,
    Close,
}

/// Die Art wählen: die häufigen zuerst, dann alphabetisch.
fn picker(f: &mut RemoteForm, all: &[BackendDef], ui: &mut Ui) {
    ui.label(t("Welche Art von Remote?", "Which kind of remote?"));
    ui.add_space(4.0);
    let r = ui.add(TextEdit::singleline(&mut f.search).hint_text(t("Suchen", "Search")).desired_width(WIDTH - 8.0));
    if ui.memory(|m| m.focused().is_none()) {
        r.request_focus();
    }
    ui.add_space(4.0);
    let q = f.search.trim().to_lowercase();
    let rank = |b: &BackendDef| ["sftp", "smb", "webdav"].iter().position(|n| *n == b.name).unwrap_or(9);
    let mut list: Vec<&BackendDef> = all.iter().filter(|b| q.is_empty() || b.name.to_lowercase().contains(&q) || b.description.to_lowercase().contains(&q) || format::backend(&b.name).to_lowercase().contains(&q)).collect();
    list.sort_by(|a, b| (rank(a), &a.name).cmp(&(rank(b), &b.name)));
    let pal = theme::current(ui.ctx());
    let mut chosen = None;
    egui::Frame::new().fill(pal.grid_bg).stroke(egui::Stroke::new(1.0, pal.border)).inner_margin(1).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().auto_shrink(false).max_height(HEIGHT).show(ui, |ui| {
            for b in &list {
                let (r, resp, pal) = grid::row(ui, 24.0, false, &b.name);
                grid::text(ui, egui::Rect::from_min_size(r.min + vec2(8.0, 0.0), vec2(150.0, 24.0)), egui::Align2::LEFT_CENTER, format::backend(&b.name), theme::bold(grid::body(ui).size), pal.text);
                grid::text(ui, r.with_min_x(r.left() + 164.0), egui::Align2::LEFT_CENTER, &b.description, grid::body(ui), pal.text_weak);
                if resp.clicked() {
                    chosen = Some(b.name.clone());
                }
            }
            if list.is_empty() {
                ui.colored_label(pal.text_weak, t(" Keine Art passt.", " No type matches."));
            }
        });
    });
    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && list.len() == 1 {
        chosen = Some(list[0].name.clone());
    }
    if let Some(b) = chosen {
        f.choose(&b);
    }
}

fn edit(ui: &mut Ui, f: &mut RemoteForm, name: &str, label: &str, width: f32, hint: &str) {
    dialogs::label(ui, label);
    let before = f.opts.text(name);
    let mut v = before.clone();
    let r = ui.add(TextEdit::singleline(&mut v).desired_width(width).hint_text(hint));
    r.widget_info(|| egui::WidgetInfo::text_edit(true, "", v.as_str(), label));
    if v != before {
        f.opts.set(name, Val::Text(v));
        f.test = None;
    }
    ui.end_row();
}

fn editor(f: &mut RemoteForm, b: &BackendDef, ui: &mut Ui) -> Act {
    let pal = theme::current(ui.ctx());
    let mut act = Act::None;
    let own = !handmade(&b.name).is_empty();
    let all = shown(b, f.opts.text("provider").trim());
    let (extra, first): (Vec<&OptionDef>, Vec<&OptionDef>) = all.iter().copied().partition(|o| o.advanced || own);
    ui.add_enabled_ui(!f.busy, |ui| {
        dialogs::tabs(ui, &mut f.tab, &[t("Verbindung", "Connection"), t("Erweitert", "Advanced")]);
        ui.add_space(6.0);
        ui.allocate_ui(vec2(WIDTH, HEIGHT), |ui| {
            ui.set_min_size(vec2(WIDTH, HEIGHT));
            if f.tab == 1 {
                return f.table.show(ui, &extra, &mut f.opts, false, HEIGHT);
            }
            egui::Grid::new("remote").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                dialogs::label(ui, t("Art", "Type"));
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format::backend(&b.name)).font(theme::bold(grid::body(ui).size)));
                    let (r, resp) = ui.allocate_exact_size(vec2(300.0, 20.0), egui::Sense::hover());
                    let w = grid::text(ui, r, egui::Align2::LEFT_CENTER, &b.description, grid::body(ui), pal.text_weak);
                    if w > 290.0 {
                        resp.on_hover_text(&b.description);
                    }
                    if f.id.is_none() && ui.link(t("Andere Art", "Other type")).clicked() {
                        (f.backend, f.opts, f.table, f.test) = (None, Opts::default(), Default::default(), None);
                    }
                });
                ui.end_row();
                if WRAPPERS.contains(&b.name.as_str()) {
                    dialogs::label(ui, "");
                    ui.colored_label(pal.warn, t("Kann nicht auf andere Remotes von Syncject zeigen, nur auf lokale Pfade.", "Cannot point to other remotes of Syncject, only to local paths."));
                    ui.end_row();
                }
                dialogs::label(ui, t("Name", "Name"));
                ui.add(TextEdit::singleline(&mut f.name).desired_width(420.0));
                ui.end_row();
                match b.name.as_str() {
                    "sftp" | "smb" => {
                        edit(ui, f, "host", t("Host", "Host"), 420.0, "");
                        edit(ui, f, "port", t("Port", "Port"), 60.0, default_port(&b.name));
                    }
                    "webdav" => {
                        edit(ui, f, "url", "URL", 420.0, "https://cloud.example.com/remote.php/dav/files/name");
                        dialogs::label(ui, t("Anbieter", "Vendor"));
                        let mut v = f.opts.text("vendor");
                        let mut list: Vec<String> = ["nextcloud", "sharepoint", "other"].map(String::from).to_vec();
                        if !list.contains(&v) {
                            list.push(v.clone());
                        }
                        if ui::combo(ui, "anbieter", 200.0, &mut v, &list.into_iter().map(|l| (l.clone(), l)).collect::<Vec<_>>()) {
                            f.opts.set("vendor", Val::Text(v));
                        }
                        ui.end_row();
                    }
                    _ => {}
                }
                if own {
                    edit(ui, f, "user", t("Benutzer", "User"), 260.0, "");
                    dialogs::label(ui, t("Passwort", "Password"));
                    options::secret(ui, "pass", 260.0, &mut f.opts);
                    ui.end_row();
                }
                if b.name == "smb" {
                    edit(ui, f, "domain", t("Domäne", "Domain"), 260.0, "WORKGROUP");
                }
                if b.name == "sftp" {
                    act = ssh(ui, f);
                }
                if b.oauth {
                    dialogs::label(ui, t("Anmeldung", "Sign-in"));
                    ui.horizontal(|ui| {
                        let done = f.token.is_some() || f.opts.stored.iter().any(|s| s == "token");
                        if ui::icon_button(ui, Art::Globe, if done { t("Neu anmelden", "Sign in again") } else { t("Anmelden", "Sign in") }, !f.signing_in).clicked() {
                            act = Act::SignIn;
                        }
                        if f.signing_in {
                            ui.label(t("Melde dich im Browser beim Anbieter an ...", "Sign in with the provider in your browser ..."));
                        } else if done {
                            ui.colored_label(pal.ok, t("angemeldet", "signed in"));
                        }
                    });
                    ui.end_row();
                    if b.name == "onedrive" {
                        dialogs::label(ui, "");
                        ui.colored_label(pal.text_weak, t("Trag drive_id und drive_type unter Erweitert ein, rclone ermittelt sie hier nicht selbst.", "Enter drive_id and drive_type under Advanced, rclone does not detect them here."));
                        ui.end_row();
                    }
                }
            });
            if !own && !first.is_empty() {
                ui.add_space(6.0);
                let left = (HEIGHT - (ui.cursor().top() - ui.min_rect().top())).max(120.0);
                f.table.show(ui, &first, &mut f.opts, false, left);
            }
        });
    });
    ui.add_space(4.0);
    match &f.test {
        Some(Test::Ok) => {
            ui.colored_label(pal.ok, t("Die Verbindung klappt.", "The connection works."));
        }
        Some(Test::Failed(e)) => dialogs::error(ui, &texts::error(e)),
        Some(Test::Running) => {
            ui.label(t("Teste ...", "Testing ..."));
        }
        None => {}
    }
    if let Some(e) = &f.error {
        dialogs::error(ui, &texts::error(e));
    }
    let blank = |f: &RemoteForm, n: &str| handmade(&b.name).contains(&n) && f.opts.text(n).trim().is_empty();
    let missing = ui::missing(&[(f.name.trim().is_empty(), t("Name", "Name")), (blank(f, "host"), t("Host", "Host")), (blank(f, "url"), "URL")]);
    let port = options::check(OptionKind::Int, &f.opts.text("port")).filter(|_| own).map(|e| format!("Port: {e}"));
    let why = missing.or(port).or_else(|| all.iter().find_map(|d| f.opts.error(d).map(|e| format!("{}: {e}", d.name))));
    ui::missing_line(ui, why.as_deref());
    let testing = matches!(f.test, Some(Test::Running));
    ui.horizontal(|ui| {
        if ui::icon_button(ui, Art::Pulse, t("Verbindung testen", "Test connection"), why.is_none() && !testing && !f.busy).clicked() {
            act = Act::Test;
        }
        dialog::footer_right(ui, |ui| {
            let (a, c) = dialog::main_and_cancel(ui, t("Speichern", "Save"), why.is_none() && !f.busy, t("Abbrechen", "Cancel"));
            if a.clicked() {
                act = Act::Save;
            }
            if c.clicked() && !f.busy {
                act = Act::Close;
            }
        });
    });
    act
}

/// SSH-Schlüssel, Passphrase und Host-Key.
fn ssh(ui: &mut Ui, f: &mut RemoteForm) -> Act {
    let pal = theme::current(ui.ctx());
    let mut act = Act::None;
    dialogs::label(ui, t("SSH-Key", "SSH key"));
    ui.horizontal(|ui| {
        if ui::icon_button(ui, Art::SshKey, t("Key wählen...", "Choose key..."), true).clicked() {
            act = Act::KeyFile;
        }
        let stored = f.opts.stored.iter().any(|s| s == "key_pem");
        let cleared = f.opts.secrets.get("key_pem").cloned().flatten().as_deref() == Some("");
        if let Some((_, name)) = &f.key {
            ui.label(name);
            if ui.link(t("Verwerfen", "Discard")).clicked() {
                f.key = None;
            }
        } else if cleared {
            ui.label(t("Wird beim Speichern gelöscht.", "Will be deleted on save."));
            if ui.link(t("Doch behalten", "Keep it")).clicked() {
                f.opts.secrets.remove("key_pem");
            }
        } else if stored {
            ui.colored_label(pal.text_weak, t("Ein Key ist gespeichert.", "A key is stored."));
            if ui.link(t("Löschen", "Delete")).clicked() {
                f.opts.secrets.insert("key_pem".into(), Some(String::new()));
            }
        } else {
            ui.colored_label(pal.text_weak, t("Passwort oder Key, eins reicht.", "Password or key, one is enough."));
        }
    });
    ui.end_row();
    dialogs::label(ui, t("Passphrase des Keys", "Key passphrase"));
    options::secret(ui, "key_file_pass", 260.0, &mut f.opts);
    ui.end_row();
    dialogs::label(ui, t("Host-Key", "Host key"));
    ui.horizontal(|ui| {
        if f.needs_host_key() {
            ui.colored_label(pal.warn, t("Noch nicht bestätigt, beim Testen fragt Syncject nach.", "Not confirmed yet, the test will ask."));
        } else {
            ui.colored_label(pal.ok, t("Bestätigt für diesen Host und Port.", "Confirmed for this host and port."));
        }
        if !f.opts.text("host").trim().is_empty() && ui.link(t("Neu holen", "Fetch again")).clicked() {
            act = Act::HostKey;
        }
    });
    ui.end_row();
    act
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> RemoteView {
        RemoteView {
            id: 3,
            name: "vm01".into(),
            backend: "sftp".into(),
            fields: BTreeMap::from([("host".to_string(), "vm01.example".to_string()), ("shell_type".into(), "unix".into())]),
            host_key: Some("vm01.example ssh-ed25519 AAAA".into()),
            secret_keys: vec!["pass".into()],
        }
    }

    #[test]
    fn untouched_remote_stays_the_same() {
        let r = view();
        let f = RemoteForm::new(1, Some(&r));
        let i = f.input(&[]);
        assert_eq!((i.fields, i.host_key, i.secrets.len()), (r.fields, r.host_key, 0));
        assert!(!f.needs_host_key());
    }

    /// Anderer Port heißt anderer Server: der Host-Key muss neu bestätigt werden.
    #[test]
    fn host_key_belongs_to_host_and_port() {
        let mut f = RemoteForm::new(1, Some(&view()));
        assert!(!f.key_changed("vm01.example ssh-ed25519 AAAA") && f.key_changed("vm01.example ssh-ed25519 BBBB"));
        f.opts.set("port", Val::Text("2222".into()));
        assert!(f.needs_host_key() && !f.key_changed("vm01.example ssh-ed25519 BBBB"));
        assert!(f.state(&[]) != f.initial);
        f.opts.set("port", Val::Text("22".into()));
        assert!(!f.needs_host_key());
    }

    #[test]
    fn providers_filter_fields() {
        assert!(provider_matches("", "AWS") && provider_matches("AWS,Minio", "Minio") && !provider_matches("AWS", "Minio"));
        assert!(!provider_matches("!AWS,Minio", "AWS") && provider_matches("!AWS", "Minio"));
    }
}
