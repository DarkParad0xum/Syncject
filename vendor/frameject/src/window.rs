//! Eigene Fensterschleife statt eframe: winit und egui-winit für Fenster und Eingaben, der
//! CPU-Renderer aus `crate::render` zeichnet, GDI bringt das Bild ins Fenster.
//!
//! Angelehnt an den winit-Runner von `egui_software_backend` 0.0.3 (MIT oder Apache-2.0, Herkunft und
//! Lizenztexte in `src/render`): `logic()` vor jedem Bild, Schließen über den Schließwunsch von egui
//! (`CancelClose` hält das Fenster offen), Viewport-Befehle über egui-winit. Die Zwischenablage für
//! Textfelder liefert egui-winit, Kopieren geht erst an `WindowApp::copy_text`.
//!
//! Neu gezeichnet wird nur bei Bedarf: nach Eingaben, wenn egui oder ein Hintergrund-Thread
//! `request_repaint` ruft, und sofort bei jeder Größenänderung. Zwei Bilder liegen mindestens
//! `FRAME_INTERVAL` auseinander, minimiert `MINIMIZED_INTERVAL`. Im Leerlauf schläft die Schleife.
//! Minimiert laufen `logic()` und `ui()` weiter, gezeichnet wird nichts.
//!
//! Ausgabe: Der Renderer zeichnet in einen `render::Frame`, das geänderte Rechteck wandert in eine
//! DIB-Section in Fenstergröße und von dort per `BitBlt` ins Fenster. Bei `WM_PAINT` (winit meldet
//! es als `RedrawRequested`) wird die DIB-Section ohne neues Bild erneut übertragen.

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{ViewportCommand, ViewportId};
use egui_winit::accesskit_winit;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

use crate::i18n::t;
use crate::render::{self, Frame, Renderer};

/// Kürzester Abstand zweier Bilder, etwa 60 je Sekunde wie bisher mit VSync.
const FRAME_INTERVAL: Duration = Duration::from_micros(16_667);
/// Minimiert höchstens zehn Durchläufe je Sekunde.
const MINIMIZED_INTERVAL: Duration = Duration::from_millis(100);

/// Wie das Fenster beim Start aussieht. Größen in Punkten.
pub struct WindowOptions {
    pub title: String,
    pub size: [f32; 2],
    pub min_size: [f32; 2],
    /// Gemerkter Platz, gilt vor `size`; ohne ihn steht das Fenster mittig
    pub place: Option<crate::placement::Place>,
    pub maximized: bool,
    /// Gewählte Schriftgröße in Prozent (`view::size_menu`), Fenster und Mindestgröße wachsen mit
    pub text_size: u32,
    pub icon: Option<egui::IconData>,
    /// Fenster ohne Fokus und ganz unten (`--screenshot`)
    pub screenshot_mode: bool,
    /// `false`: unsichtbar starten, `logic()` läuft trotzdem; zeigen geht später über
    /// `ViewportCommand::Visible(true)`
    pub visible: bool,
    /// Titelleiste von Anfang an dunkel, damit beim Start nichts hell aufblitzt; `None`: wie Windows
    pub dark: Option<bool>,
    /// Zeigt Windows beim Abmelden, falls das Schließen länger dauert, etwa "Die Datenbank wird
    /// gesichert und geschlossen."
    pub closing_text: String,
}

impl Default for WindowOptions {
    fn default() -> WindowOptions {
        WindowOptions {
            title: String::new(),
            size: [1100.0, 700.0],
            min_size: [480.0, 320.0],
            place: None,
            maximized: false,
            text_size: crate::view::STANDARD_SIZE,
            icon: None,
            screenshot_mode: false,
            visible: true,
            dark: None,
            closing_text: t("Das Programm wird geschlossen.", "The program is being closed.").into(),
        }
    }
}

/// Was im Fenster läuft.
pub trait WindowApp {
    /// Vor jedem Bild, auch minimiert.
    fn logic(&mut self, ctx: &egui::Context);
    /// Ein Bild der Oberfläche.
    fn ui(&mut self, ui: &mut egui::Ui);
    /// Genau einmal vor dem Ende, gleich auf welchem Weg.
    fn on_exit(&mut self);
    /// Die Eingabe eines Durchlaufs, bevor egui sie sieht (wie `eframe::App::raw_input_hook`).
    fn raw_input_hook(&mut self, _ctx: &egui::Context, _raw: &mut egui::RawInput) {}
    /// Text, den egui kopieren will (Strg+C in Textfeldern, `ctx.copy_text`). `true`, wenn die App
    /// ihn selbst in die Zwischenablage gelegt hat, sonst übernimmt das egui-winit.
    fn copy_text(&mut self, _text: &str) -> bool {
        false
    }
}

/// Gibt jeden Kopierwunsch erst an `copy`; was dort erledigt ist, sieht egui-winit nicht mehr.
fn route_copies(commands: &mut Vec<egui::OutputCommand>, copy: &mut dyn FnMut(&str) -> bool) {
    commands.retain(|c| match c {
        egui::OutputCommand::CopyText(text) => !copy(text),
        _ => true,
    });
}

/// Öffnet das Fenster und kehrt erst zurück, wenn es zu ist. `make` bekommt das HWND (0 ohne).
/// Fehler, wenn Ereignisschleife oder Fenster nicht entstehen.
pub fn run(options: WindowOptions, make: impl FnOnce(&egui::Context, isize) -> Box<dyn WindowApp>) -> Result<(), String> {
    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .build()
        .map_err(|e| format!("{}{e}", t("Die Ereignisschleife ließ sich nicht starten: ", "The event loop could not be started: ")))?;
    let ctx = egui::Context::default();
    let proxy = event_loop.create_proxy();
    let repaint_proxy = proxy.clone();
    // Kommt auch aus Hintergrund-Threads, die Schleife wacht über den Proxy auf
    ctx.set_request_repaint_callback(move |info| {
        if info.viewport_id != ViewportId::ROOT {
            return;
        }
        if let Some(at) = next_wakeup(Instant::now(), None, info.delay) {
            let _ = repaint_proxy.send_event(UserEvent::Repaint { at, pass_nr: info.current_cumulative_pass_nr });
        }
    });
    let mut runner = Runner { options: Some(options), make: Some(make), ctx, proxy, running: None, error: None };
    let result = event_loop.run_app(&mut runner);
    // Bricht die Schleife ab, ohne `exiting` zu melden, bekommt die App ihr `on_exit` hier
    if let Some(mut r) = runner.running.take() {
        r.exit.run_once(r.app.as_mut());
    }
    if let Some(e) = runner.error {
        return Err(e);
    }
    result.map_err(|e| format!("{}{e}", t("Die Ereignisschleife brach ab: ", "The event loop was aborted: ")))
}

fn text_size_id() -> egui::Id {
    egui::Id::unique("frameject_text_size")
}

/// Andere Schriftgröße in Prozent: gilt ab dem nächsten Bild, das Fenster wächst mit.
pub fn request_text_size(ctx: &egui::Context, percent: u32) {
    ctx.data_mut(|d| d.insert_temp(text_size_id(), percent));
    ctx.request_repaint();
}

pub(crate) fn take_text_size(ctx: &egui::Context) -> Option<u32> {
    ctx.data_mut(|d| d.remove_temp(text_size_id()))
}

/// Ein Durchlauf von egui: erst `logic`, dann `ui`, wie bei eframe.
fn pass(ctx: &egui::Context, app: &mut dyn WindowApp, mut input: egui::RawInput) -> egui::FullOutput {
    crate::textmenu::feed(ctx, &mut input);
    ctx.run_ui(input, |ui| {
        app.logic(ui.ctx());
        // Grund in der Farbe des Themes: bei 125 % enden Leisten auf halben Pixeln, dazwischen bliebe es schwarz
        ui.painter().rect_filled(ui.ctx().content_rect().expand(2.0), 0.0, crate::theme::current(ui.ctx()).panel);
        app.ui(ui);
        crate::textmenu::everywhere(ui.ctx());
    })
}

/// Windows meldet ab oder fährt herunter (`WM_ENDSESSION`): der nächste Schließwunsch beendet ohne
/// Bild und ohne Rückfrage.
static SESSION_END: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// `WindowOptions::closing_text`, für `watch_session_end`.
static CLOSING_TEXT: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Meldet sich Windows gerade ab? Dann bleiben nur Sekunden.
pub fn session_ending() -> bool {
    SESSION_END.load(std::sync::atomic::Ordering::Relaxed)
}

/// Abmelden und Herunterfahren: winit kennt `WM_ENDSESSION` nicht, Windows beendete den Prozess
/// danach ohne `on_exit`. Die Unterklasse macht daraus einen Schließwunsch und kehrt erst zurück,
/// wenn er abgearbeitet ist, so lange wartet Windows. Den Grund zeigt Windows, falls es länger
/// dauert. Läuft gerade ein Dateidialog von Windows, steckt die Schleife darin fest: dann kommt der
/// Schließwunsch erst danach an.
fn watch_session_end(hwnd: isize) {
    use std::sync::atomic::Ordering;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_CLOSE, WM_ENDSESSION, WM_NCDESTROY};
    unsafe extern "system" fn cb(h: HWND, msg: u32, wp: usize, lp: isize, id: usize, _data: usize) -> isize {
        match msg {
            // `wp` 0: ein anderes Programm hat das Abmelden verhindert, es geht normal weiter
            WM_ENDSESSION if wp != 0 => {
                let reason = crate::winutil::wide(&CLOSING_TEXT.lock().unwrap_or_else(|e| e.into_inner()));
                ShutdownBlockReasonCreate(h, reason.as_ptr());
                SESSION_END.store(true, Ordering::Relaxed);
                SendMessageW(h, WM_CLOSE, 0, 0);
                ShutdownBlockReasonDestroy(h);
                return 0;
            }
            WM_NCDESTROY => {
                RemoveWindowSubclass(h, Some(cb), id);
            }
            _ => {}
        }
        DefSubclassProc(h, msg, wp, lp)
    }
    // SAFETY: `hwnd` ist das lebende Hauptfenster dieses Threads, die Unterklasse löst sich mit ihm.
    unsafe {
        SetWindowSubclass(hwnd as HWND, Some(cb), 2, 0);
    }
}

/// Drückt die Taste ein V? Wie egui-winit nach dem Zeichen der Belegung (Neo und Dvorak haben es
/// woanders), nur ohne lateinisches Zeichen (etwa Kyrillisch) nach der Lage.
fn is_v(logical: &winit::keyboard::Key, physical: winit::keyboard::PhysicalKey) -> bool {
    let named = match logical {
        winit::keyboard::Key::Character(c) => egui::Key::from_name(c),
        _ => None,
    };
    named.map_or(physical == winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::KeyV), |k| k == egui::Key::V)
}

/// Schließen, wenn ein Schließwunsch in der Eingabe war und die App ihn nicht mit `CancelClose`
/// abgelehnt hat.
fn close_now(close_requested: bool, commands: &[ViewportCommand]) -> bool {
    close_requested && !commands.contains(&ViewportCommand::CancelClose)
}

enum UserEvent {
    /// `request_repaint`: spätestens zu `at` ein Bild, `pass_nr` ist der Stand von egui beim Wunsch
    Repaint { at: Instant, pass_nr: u64 },
    AccessKit(accesskit_winit::Event),
}

impl From<accesskit_winit::Event> for UserEvent {
    fn from(event: accesskit_winit::Event) -> UserEvent {
        UserEvent::AccessKit(event)
    }
}

struct Runner<M> {
    options: Option<WindowOptions>,
    make: Option<M>,
    ctx: egui::Context,
    proxy: EventLoopProxy<UserEvent>,
    running: Option<Running>,
    error: Option<String>,
}

impl<M: FnOnce(&egui::Context, isize) -> Box<dyn WindowApp>> Runner<M> {
    /// Sofort ein Bild, ohne auf den Abstand zu achten (erstes Bild, Größenänderung, Schließwunsch).
    fn frame_now(&mut self, el: &ActiveEventLoop) {
        let Some(r) = &mut self.running else { return };
        if r.run_frame() {
            self.finish(el);
        }
    }

    /// Fenster schließen: `on_exit`, Fenster weg, solange die Schleife noch läuft, dann Ende.
    fn finish(&mut self, el: &ActiveEventLoop) {
        if let Some(mut r) = self.running.take() {
            r.exit.run_once(r.app.as_mut());
            r.window.set_visible(false);
        }
        el.exit();
    }
}

impl<M: FnOnce(&egui::Context, isize) -> Box<dyn WindowApp>> ApplicationHandler<UserEvent> for Runner<M> {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        let (Some(options), Some(make)) = (self.options.take(), self.make.take()) else { return };
        let visible = options.visible;
        match Running::start(el, options, &self.ctx, self.proxy.clone(), make) {
            Ok(running) => self.running = Some(running),
            Err(e) => {
                self.error = Some(e);
                el.exit();
                return;
            }
        }
        // Erstes Bild noch unsichtbar, damit das Fenster nicht leer aufgeht
        self.frame_now(el);
        // Das erste Bild kann die Titelleiste ins Bild holen (`titlebar`), dann ist die Fläche höher
        if self.running.as_ref().is_some_and(|r| !r.buffer_fits_window()) {
            self.frame_now(el);
        }
        if let Some(r) = self.running.as_ref().filter(|_| visible) {
            r.window.set_visible(true);
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(r) = &mut self.running else { return };
        match event {
            WindowEvent::CloseRequested if SESSION_END.load(std::sync::atomic::Ordering::Relaxed) => self.finish(el),
            // Nur ein Wunsch: die App sieht ihn als `close_requested()` und darf ablehnen
            WindowEvent::CloseRequested => {
                r.info.events.push(egui::ViewportEvent::Close);
                self.frame_now(el);
            }
            // WM_PAINT: das letzte Bild erneut übertragen, nur bei veralteter Größe neu zeichnen
            WindowEvent::RedrawRequested => {
                if r.buffer_fits_window() {
                    r.present_all();
                } else {
                    self.frame_now(el);
                }
            }
            // Sofort zeichnen, sonst zeigt Windows beim Ziehen am Rand alte oder leere Flächen
            WindowEvent::Resized(_) => {
                r.on_input(&event);
                self.frame_now(el);
            }
            // Ein Klick, der hier ankommt, traf die egui-Fläche. Hatte ein eingebettetes Fenster
            // (WebView2, RDP-Steuerelement) den Tastaturfokus, bliebe er dort: Windows gibt ihn beim
            // Klick auf das Elternfenster nicht von selbst zurück, Eingabefelder bekämen keine Tasten.
            WindowEvent::MouseInput { state: winit::event::ElementState::Pressed, .. } => {
                take_focus(r.hwnd);
                r.on_input(&event);
            }
            _ => r.on_input(&event),
        }
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, event: UserEvent) {
        let Some(r) = &mut self.running else { return };
        match event {
            UserEvent::Repaint { at, pass_nr } => {
                // Liegen schon zwei Bilder dazwischen, hat egui den Wunsch bereits gesehen
                let current = self.ctx.cumulative_pass_nr_for(ViewportId::ROOT);
                if current == pass_nr || current == pass_nr + 1 {
                    r.schedule_at(at);
                }
            }
            UserEvent::AccessKit(event) => r.on_accesskit(event.window_event),
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let Some(r) = &self.running else { return };
        if r.due().is_some_and(|t| t <= Instant::now()) {
            self.frame_now(el);
        }
        let due = self.running.as_ref().and_then(Running::due);
        el.set_control_flow(match due {
            Some(t) => ControlFlow::WaitUntil(t),
            None => ControlFlow::Wait,
        });
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        if let Some(mut r) = self.running.take() {
            r.exit.run_once(r.app.as_mut());
        }
    }
}

/// Das offene Fenster mit allem, was zum Zeichnen gehört. Felder fallen in dieser Reihenfolge
/// weg: Puffer und App vor egui-winit (accesskit-Adapter) und dem Fenster.
struct Running {
    dib: Option<Dib>,
    app: Box<dyn WindowApp>,
    renderer: Renderer,
    frame: Frame,
    ctx: egui::Context,
    info: egui::ViewportInfo,
    /// Nächstes gewünschtes Bild, ohne den Mindestabstand
    next_frame: Option<Instant>,
    last_frame: Option<Instant>,
    /// Angeforderte Fotos, beantwortet mit dem nächsten Bild
    screenshots: Vec<egui::ScreenshotCallback>,
    exit: ExitGuard,
    hwnd: isize,
    /// In Punkten
    min_size: [f32; 2],
    /// Umschalter laut winit, für Strg+V ohne Zwischenablage (`on_input`)
    mods: winit::keyboard::ModifiersState,
    egui: egui_winit::State,
    window: Window,
}

impl Running {
    fn start(
        el: &ActiveEventLoop,
        options: WindowOptions,
        ctx: &egui::Context,
        proxy: EventLoopProxy<UserEvent>,
        make: impl FnOnce(&egui::Context, isize) -> Box<dyn WindowApp>,
    ) -> Result<Running, String> {
        let WindowOptions { title, size, min_size, place, maximized, icon, text_size, screenshot_mode, visible: _, dark, closing_text } = options;
        // Vor dem ersten Bild, dann rechnet auch egui-winit die Größen damit. Strg+Plus von egui kennt die Einstellung nicht
        ctx.options_mut(|o| {
            o.zoom_factor = crate::view::known_size(text_size) as f32 / 100.0;
            o.zoom_with_keyboard = false;
        });
        *CLOSING_TEXT.lock().unwrap_or_else(|e| e.into_inner()) = closing_text;
        // Unsichtbar anlegen: der accesskit-Adapter muss vor dem ersten Zeigen entstehen
        let mut builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size(clamp_to_monitor(size, largest_monitor(el).map(|m| m / ctx.zoom_factor())))
            .with_min_inner_size(min_size)
            .with_visible(false);
        // winit setzt über den Builder nur das kleine Symbol (Titelleiste); das große für Alt+Tab und
        // Taskleiste kommt unten dazu
        let big_icon = taskbar_icon(icon.as_ref());
        if let Some(icon) = icon {
            builder = builder.with_icon(Arc::new(icon));
        }
        if screenshot_mode {
            builder = builder.with_active(false).with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
        // Wie `egui_winit::create_window`, dazu das Theme der Titelleiste
        let theme = dark.map(|d| if d { winit::window::Theme::Dark } else { winit::window::Theme::Light });
        let attributes = egui_winit::apply_monitor_to_window_attributes(egui_winit::create_winit_window_attributes(ctx, builder.clone()), &builder, el).with_theme(theme);
        let window = el.create_window(attributes).map_err(|e| format!("{}{e}", t("Das Fenster ließ sich nicht öffnen: ", "The window could not be opened: ")))?;
        egui_winit::apply_viewport_builder_to_window(ctx, &window, &builder);
        // Erst der Platz, dann maximieren: so führt "Wiederherstellen" dorthin zurück
        if !screenshot_mode {
            crate::placement::apply(window_hwnd(&window), place);
        }
        if maximized {
            window.set_maximized(true);
        }
        if big_icon.is_some() {
            use winit::platform::windows::WindowExtWindows;
            window.set_taskbar_icon(big_icon);
        }
        // `max_texture_side` (letztes Argument, None) bleibt beim egui-Standard 2048: epaint 0.38
        // macht den Schriftatlas so breit wie diese Grenze, größer hieße größere Atlas-Übertragungen.
        let mut egui =
            egui_winit::State::new(ctx.clone(), ViewportId::ROOT, el, Some(window.scale_factor() as f32), el.system_theme(), None);
        egui.init_accesskit(el, &window, proxy);
        let mut info = egui::ViewportInfo::default();
        egui_winit::update_viewport_info(&mut info, ctx, &window, true);
        let hwnd = window_hwnd(&window);
        crate::winutil::serve_children(hwnd);
        watch_session_end(hwnd);
        let app = make(ctx, hwnd);
        Ok(Running {
            dib: None,
            app,
            renderer: Renderer::new(),
            frame: Frame::new(0, 0),
            ctx: ctx.clone(),
            info,
            next_frame: None,
            last_frame: None,
            screenshots: Vec::new(),
            exit: ExitGuard::default(),
            hwnd,
            min_size,
            mods: winit::keyboard::ModifiersState::empty(),
            egui,
            window,
        })
    }

    /// Eingabe an egui, bei Bedarf ein neues Bild.
    fn on_input(&mut self, event: &WindowEvent) {
        let response = self.egui.on_window_event(&self.window, event);
        // Strg+V bei leerer Zwischenablage: egui-winit meldet dann gar nichts. Wer aus einer
        // eigenen Ablage einfügt, braucht die Taste trotzdem.
        match event {
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::KeyboardInput { event: k, .. } => {
                use winit::keyboard::{KeyCode, PhysicalKey};
                let ctrl_only = self.mods.control_key() && !self.mods.alt_key() && !self.mods.shift_key();
                if ctrl_only && k.state.is_pressed() && is_v(&k.logical_key, k.physical_key) {
                    let input = self.egui.egui_input_mut();
                    if !input.events.iter().any(|e| matches!(e, egui::Event::Paste(_) | egui::Event::PasteImage(_))) {
                        let modifiers = egui::Modifiers { ctrl: true, command: true, ..Default::default() };
                        input.events.push(egui::Event::Key { key: egui::Key::V, physical_key: Some(egui::Key::V), pressed: true, repeat: k.repeat, modifiers });
                    }
                }
                // Strg+Einfg macht egui-winit zu Event::Copy wie Strg+C, ohne die Taste. Ein Terminal
                // schickt bei Strg+C ohne Markierung ^C, bei Strg+Einfg nicht: die Taste kommt dazu
                let insert = k.physical_key == PhysicalKey::Code(KeyCode::Insert) || k.logical_key == winit::keyboard::Key::Named(winit::keyboard::NamedKey::Insert);
                if self.mods.control_key() && k.state.is_pressed() && insert {
                    let input = self.egui.egui_input_mut();
                    if matches!(input.events.last(), Some(egui::Event::Copy)) {
                        let modifiers = egui::Modifiers { ctrl: true, command: true, shift: self.mods.shift_key(), alt: self.mods.alt_key(), ..Default::default() };
                        input.events.push(egui::Event::Key { key: egui::Key::Insert, physical_key: Some(egui::Key::Insert), pressed: true, repeat: k.repeat, modifiers });
                    }
                }
            }
            _ => {}
        }
        if response.repaint {
            self.schedule(Duration::ZERO);
        }
    }

    fn on_accesskit(&mut self, event: accesskit_winit::WindowEvent) {
        match event {
            accesskit_winit::WindowEvent::InitialTreeRequested => {
                self.ctx.enable_accesskit();
                self.schedule(Duration::ZERO);
            }
            accesskit_winit::WindowEvent::ActionRequested(request) => {
                self.egui.on_accesskit_action_request(request);
                self.schedule(Duration::ZERO);
            }
            accesskit_winit::WindowEvent::AccessibilityDeactivated => self.ctx.disable_accesskit(),
        }
    }

    fn schedule(&mut self, after: Duration) {
        self.next_frame = next_wakeup(Instant::now(), self.next_frame, after);
    }

    fn schedule_at(&mut self, at: Instant) {
        let now = Instant::now();
        self.next_frame = next_wakeup(now, self.next_frame, at.saturating_duration_since(now));
    }

    /// Wann das nächste Bild fällig ist, mit Mindestabstand zum letzten.
    fn due(&self) -> Option<Instant> {
        let interval = if self.frame.width == 0 { MINIMIZED_INTERVAL } else { FRAME_INTERVAL };
        self.next_frame.map(|t| paced(t, self.last_frame, interval))
    }

    /// Ein Bild: egui laufen lassen, zeichnen, Geändertes übertragen, Befehle bearbeiten.
    /// `true`, wenn das Fenster zugehen soll.
    fn run_frame(&mut self) -> bool {
        self.next_frame = None;
        self.last_frame = Some(Instant::now());
        // Minimiert: Größe 0, egui und die Texturen laufen weiter, gezeichnet wird nichts
        let (width, height) = physical_buffer_size(self.window.inner_size()).unwrap_or((0, 0));
        self.frame.resize(width, height);
        egui_winit::update_viewport_info(&mut self.info, &self.ctx, &self.window, false);
        let mut input = self.egui.take_egui_input(&self.window);
        input.viewports.insert(ViewportId::ROOT, self.info.clone());
        self.app.raw_input_hook(&self.ctx, &mut input);
        // Die Ereignisse (Schließwunsch) gehören zu genau diesem Durchlauf
        self.info.events.clear();
        let close_requested = input.viewport().close_requested();
        let egui::FullOutput { mut platform_output, mut textures_delta, shapes, pixels_per_point, mut viewport_output } =
            pass(&self.ctx, self.app.as_mut(), input);
        let app = self.app.as_mut();
        route_copies(&mut platform_output.commands, &mut |t| app.copy_text(t));
        self.egui.handle_platform_output(&self.window, platform_output);
        let prims = self.ctx.tessellate(shapes, pixels_per_point);
        let changed = self.renderer.render(&mut self.frame, &prims, &textures_delta, pixels_per_point);
        textures_delta.clear();
        self.present(changed);
        // Fotos, die das vorige Bild angefordert hat, zeigen dieses Bild, wie bei eframe
        if !self.screenshots.is_empty() {
            let image = Arc::new(render::to_color_image(&self.frame));
            for callback in self.screenshots.drain(..) {
                callback.complete(Arc::clone(&image));
            }
        }
        let Some(output) = viewport_output.remove(&ViewportId::ROOT) else { return close_requested };
        let close = close_now(close_requested, &output.commands);
        let mut actions = Vec::new();
        egui_winit::process_viewport_commands(&self.ctx, &mut self.info, output.commands, &self.window, &mut actions);
        for action in actions {
            match action {
                // Beantwortet im nächsten Bild, das sofort folgt
                egui_winit::ActionRequested::Screenshot(callback) => {
                    self.screenshots.push(callback);
                    self.schedule(Duration::ZERO);
                }
                egui_winit::ActionRequested::Cut => self.egui.egui_input_mut().events.push(egui::Event::Cut),
                egui_winit::ActionRequested::Copy => self.egui.egui_input_mut().events.push(egui::Event::Copy),
                egui_winit::ActionRequested::Paste => {
                    if let Some(text) = self.egui.clipboard_text().map(|t| t.replace("\r\n", "\n")).filter(|t| !t.is_empty()) {
                        self.egui.egui_input_mut().events.push(egui::Event::Paste(text));
                    }
                }
                egui_winit::ActionRequested::PaintWhileHidden => {}
            }
        }
        if let Some(percent) = take_text_size(&self.ctx) {
            self.set_text_size(percent as f32 / 100.0);
        }
        // `ViewportCommand::Close` wird zum Schließwunsch für den nächsten Durchlauf
        if !self.info.events.is_empty() {
            self.schedule(Duration::ZERO);
        }
        self.schedule(output.repaint_delay);
        close
    }

    fn set_text_size(&mut self, zoom: f32) {
        let old = self.ctx.zoom_factor();
        if zoom == old {
            return;
        }
        self.ctx.set_zoom_factor(zoom);
        let px = |points: f32| (points * zoom * self.window.scale_factor() as f32).round() as u32;
        // Vorher lesen: winit setzt mit der Mindestgröße auch die Größe und rechnet dabei die Titelleiste
        // von Windows dazu
        let place = crate::placement::read(self.hwnd);
        // Ein maximiertes nähme die neue Größe an und gälte trotzdem weiter als maximiert
        if place.is_some_and(|(_, maximized)| maximized) {
            self.window.set_maximized(false);
        }
        self.window.set_min_inner_size(Some(PhysicalSize::new(px(self.min_size[0]), px(self.min_size[1]))));
        // Es zeigt gleich viel wie vorher, höchstens so groß wie der Monitor
        if let Some((mut place, maximized)) = place {
            let grow = |n: i32| (n as f32 * zoom / old).round() as i32;
            (place.rect.w, place.rect.h) = (grow(place.rect.w), grow(place.rect.h));
            crate::placement::apply(self.hwnd, Some(place));
            if maximized {
                self.window.set_maximized(true);
            }
        }
        self.schedule(Duration::ZERO);
    }

    /// Geändertes Rechteck ins Fenster, nach Größenwechsel alles. Minimiert wird der Puffer frei.
    fn present(&mut self, changed: Option<egui::Rect>) {
        let (width, height) = (self.frame.width, self.frame.height);
        if width == 0 || height == 0 {
            self.dib = None;
            return;
        }
        let fresh = !self.dib.as_ref().is_some_and(|d| d.width == width && d.height == height);
        if fresh {
            // Den alten Puffer zuerst freigeben, nicht beide zugleich halten
            self.dib = None;
            self.dib = Dib::new(width, height);
            if self.dib.is_none() {
                eprintln!("Fenster: Bildpuffer ({width} x {height}) ließ sich nicht anlegen");
            }
        }
        let Some(dib) = &mut self.dib else { return };
        let rect = if fresh { Some(PixelRect::full(width, height)) } else { changed.and_then(|r| pixel_rect(r, width, height)) };
        if let Some(rect) = rect {
            dib.copy_from(&self.frame, rect);
            dib.blit(self.hwnd, rect);
        }
    }

    /// Den ganzen Puffer erneut ins Fenster (`WM_PAINT`).
    fn present_all(&self) {
        if let Some(dib) = &self.dib {
            dib.blit(self.hwnd, PixelRect::full(dib.width, dib.height));
        }
    }

    /// Passt der Puffer zur Fenstergröße? Minimiert gibt es nichts zu zeigen, das passt immer.
    fn buffer_fits_window(&self) -> bool {
        match physical_buffer_size(self.window.inner_size()) {
            Some((w, h)) => self.dib.as_ref().is_some_and(|d| d.width == w && d.height == h),
            None => true,
        }
    }
}

/// Tastaturfokus auf das Hauptfenster holen, wenn ihn ein Kindfenster oder niemand hat.
fn take_focus(hwnd: isize) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
    // SAFETY: `hwnd` ist das lebende Hauptfenster dieses Threads.
    unsafe {
        if GetFocus() != hwnd as HWND {
            SetFocus(hwnd as HWND);
        }
    }
}

/// Großes Symbol für Taskleiste und Alt+Tab. Aus der Ressource der exe (Nummer 1, so legt sie
/// `winresource` ab) wählt Windows die Größe, die zur Anzeige passt; ohne sie das Bild aus den Optionen.
fn taskbar_icon(fallback: Option<&egui::IconData>) -> Option<winit::window::Icon> {
    use winit::platform::windows::IconExtWindows;
    winit::window::Icon::from_resource(1, None).ok().or_else(|| fallback.and_then(|i| winit::window::Icon::from_rgba(i.rgba.clone(), i.width, i.height).ok()))
}

/// HWND des Fensters, 0 wenn es keins gibt.
fn window_hwnd(window: &Window) -> isize {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

/// Puffergröße in Pixeln, `None` bei 0 in einer Richtung (minimiert).
fn physical_buffer_size(inner: PhysicalSize<u32>) -> Option<(usize, usize)> {
    (inner.width > 0 && inner.height > 0).then_some((inner.width as usize, inner.height as usize))
}

/// Startgröße höchstens so groß wie der größte Monitor (in Punkten), wie eframe es tat; ohne
/// bekannten Monitor bleibt sie.
fn clamp_to_monitor(size: [f32; 2], largest: Option<egui::Vec2>) -> [f32; 2] {
    match largest {
        Some(m) => [size[0].min(m.x), size[1].min(m.y)],
        None => size,
    }
}

/// Größter angeschlossener Monitor in Punkten, `None` ohne Monitor.
fn largest_monitor(el: &ActiveEventLoop) -> Option<egui::Vec2> {
    el.available_monitors()
        .map(|m| {
            let s = m.size().to_logical::<f32>(m.scale_factor());
            egui::vec2(s.width, s.height)
        })
        .reduce(|a, b| a.max(b))
}

/// Weckzeit nach einem Wunsch `requested` ab `now`: die früheste gewinnt, es bleibt eine einzige.
/// Ein Wunsch, der nicht mehr in `Instant` passt (egui nimmt `Duration::MAX` für "nie"), ändert nichts.
fn next_wakeup(now: Instant, current: Option<Instant>, requested: Duration) -> Option<Instant> {
    match now.checked_add(requested) {
        Some(at) => Some(current.map_or(at, |c| c.min(at))),
        None => current,
    }
}

/// Fälliges Bild frühestens `interval` nach dem letzten.
fn paced(due: Instant, last: Option<Instant>, interval: Duration) -> Instant {
    last.map_or(due, |l| due.max(l + interval))
}

/// Sorgt dafür, dass `on_exit` genau einmal läuft, auch wenn mehrere Wege zum Ende führen.
#[derive(Default)]
struct ExitGuard {
    done: bool,
}

impl ExitGuard {
    fn run_once(&mut self, app: &mut dyn WindowApp) {
        if !self.done {
            self.done = true;
            app.on_exit();
        }
    }
}

/// Rechteck in Pixeln, halboffen: `x0..x1`, `y0..y1`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PixelRect {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

impl PixelRect {
    fn full(width: usize, height: usize) -> PixelRect {
        PixelRect { x0: 0, y0: 0, x1: width, y1: height }
    }
}

/// Geändertes Rechteck des Renderers auf ganze Pixel im Bild, `None` wenn nichts übrig bleibt.
fn pixel_rect(rect: egui::Rect, width: usize, height: usize) -> Option<PixelRect> {
    let clamp = |v: f32, max: usize| (v.max(0.0) as usize).min(max);
    let r = PixelRect {
        x0: clamp(rect.min.x.floor(), width),
        y0: clamp(rect.min.y.floor(), height),
        x1: clamp(rect.max.x.ceil(), width),
        y1: clamp(rect.max.y.ceil(), height),
    };
    (r.x0 < r.x1 && r.y0 < r.y1).then_some(r)
}

/// DIB-Section in Fenstergröße, 32 Bit BGRX von oben nach unten, in einem eigenen Speicher-DC.
struct Dib {
    dc: windows_sys::Win32::Graphics::Gdi::HDC,
    bitmap: windows_sys::Win32::Graphics::Gdi::HBITMAP,
    previous: windows_sys::Win32::Graphics::Gdi::HGDIOBJ,
    bits: *mut [u8; 4],
    width: usize,
    height: usize,
}

impl Dib {
    fn new(width: usize, height: usize) -> Option<Dib> {
        use windows_sys::Win32::Graphics::Gdi::{
            CreateCompatibleDC, CreateDIBSection, DeleteDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        };
        let (w, h) = (i32::try_from(width).ok()?, i32::try_from(height).ok()?);
        let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            // Negativ: Zeile 0 oben, wie im `Frame`
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..info.bmiHeader
        };
        // SAFETY: `info` ist vollständig belegt, `bits` bekommt den Zeiger auf den Speicher der
        // DIB-Section, der bis `DeleteObject` gültig bleibt. Fehler werden aufgeräumt.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            if dc.is_null() {
                return None;
            }
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            let previous = SelectObject(dc, bitmap);
            Some(Dib { dc, bitmap, previous, bits: bits.cast(), width, height })
        }
    }

    fn pixels_mut(&mut self) -> &mut [[u8; 4]] {
        // SAFETY: die DIB-Section hat `width * height` Pixel zu 4 Byte, Zeilen ohne Lücke (32 Bit)
        unsafe { std::slice::from_raw_parts_mut(self.bits, self.width * self.height) }
    }

    /// `rect` aus `frame` in die DIB-Section kopieren. `frame` hat dieselbe Größe.
    fn copy_from(&mut self, frame: &Frame, rect: PixelRect) {
        debug_assert!(frame.width == self.width && frame.height == self.height);
        // SAFETY: ohne Argumente. GDI muss fertig sein, bevor wir in den Speicher schreiben.
        unsafe { windows_sys::Win32::Graphics::Gdi::GdiFlush() };
        let width = self.width;
        let pixels = self.pixels_mut();
        for y in rect.y0..rect.y1 {
            let row = y * width;
            pixels[row + rect.x0..row + rect.x1].copy_from_slice(&frame.pixels[row + rect.x0..row + rect.x1]);
        }
    }

    /// `rect` der DIB-Section an dieselbe Stelle im Fenster übertragen.
    fn blit(&self, hwnd: isize, rect: PixelRect) {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::Graphics::Gdi::{BitBlt, GetDC, ReleaseDC, SRCCOPY};
        let hwnd = hwnd as HWND;
        let (x, y) = (rect.x0 as i32, rect.y0 as i32);
        let (w, h) = ((rect.x1 - rect.x0) as i32, (rect.y1 - rect.y0) as i32);
        // SAFETY: `hwnd` ist das lebende Fenster, der DC wird gleich wieder freigegeben.
        unsafe {
            let target = GetDC(hwnd);
            if target.is_null() {
                return;
            }
            BitBlt(target, x, y, w, h, self.dc, x, y, SRCCOPY);
            ReleaseDC(hwnd, target);
        }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        use windows_sys::Win32::Graphics::Gdi::{DeleteDC, DeleteObject, SelectObject};
        // SAFETY: die Handles stammen aus `Dib::new` und werden nur hier freigegeben
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use winit::dpi::PhysicalSize;

    #[test]
    fn copies_go_to_the_app_first() {
        use egui::OutputCommand::{CopyText, OpenUrl};
        let url = || OpenUrl(egui::OpenUrl::same_tab("https://example.com"));
        let mut seen = vec![];
        let mut commands = vec![CopyText("geheim".into()), url()];
        route_copies(&mut commands, &mut |t| {
            seen.push(t.to_string());
            true
        });
        assert_eq!(seen, ["geheim"]);
        assert!(matches!(commands.as_slice(), [OpenUrl(_)]), "erledigte Kopie geht nicht mehr an egui-winit");
        // Klappt es in der App nicht, kopiert egui-winit wie bisher
        let mut commands = vec![CopyText("geheim".into()), url()];
        route_copies(&mut commands, &mut |_| false);
        assert!(matches!(commands.as_slice(), [CopyText(t), OpenUrl(_)] if t == "geheim"));
    }

    #[test]
    fn buffer_size_follows_physical_size() {
        assert_eq!(physical_buffer_size(PhysicalSize::new(2200, 1440)), Some((2200, 1440)));
    }

    #[test]
    fn zero_size_skips_render() {
        assert_eq!(physical_buffer_size(PhysicalSize::new(0, 720)), None);
        assert_eq!(physical_buffer_size(PhysicalSize::new(1100, 0)), None);
    }

    #[test]
    fn start_size_fits_largest_monitor() {
        // Notebook 1920x1080 bei 125 %: 1536 x 864 Punkte
        let laptop = Some(egui::vec2(1536.0, 864.0));
        assert_eq!(clamp_to_monitor([1325.0, 1033.0], laptop), [1325.0, 864.0]);
        assert_eq!(clamp_to_monitor([2000.0, 1300.0], laptop), [1536.0, 864.0]);
        assert_eq!(clamp_to_monitor([800.0, 600.0], laptop), [800.0, 600.0]);
        assert_eq!(clamp_to_monitor([1325.0, 1033.0], None), [1325.0, 1033.0]);
    }

    #[test]
    fn repaint_after_schedules_single_wakeup() {
        let now = Instant::now();
        let ms = Duration::from_millis;
        assert_eq!(next_wakeup(now, None, ms(100)), Some(now + ms(100)));
        assert_eq!(next_wakeup(now, Some(now + ms(20)), ms(100)), Some(now + ms(20)));
        assert_eq!(next_wakeup(now, Some(now + ms(100)), ms(20)), Some(now + ms(20)));
        assert_eq!(next_wakeup(now, None, Duration::ZERO), Some(now));
    }

    /// Schreibt mit, was die Schleife aufruft. `cancel`: bei Schließwunsch `CancelClose` senden.
    #[derive(Default)]
    struct FakeApp {
        calls: Vec<&'static str>,
        exits: u32,
        cancel: bool,
        saw_close: bool,
    }

    impl WindowApp for FakeApp {
        fn logic(&mut self, _ctx: &egui::Context) {
            self.calls.push("logic");
        }
        fn ui(&mut self, ui: &mut egui::Ui) {
            self.calls.push("ui");
            if ui.input(|i| i.viewport().close_requested()) {
                self.saw_close = true;
                if self.cancel {
                    ui.ctx().send_viewport_cmd(ViewportCommand::CancelClose);
                }
            }
        }
        fn on_exit(&mut self) {
            self.exits += 1;
        }
    }

    fn minimized_input(events: Vec<egui::ViewportEvent>) -> egui::RawInput {
        let mut input = egui::RawInput::default();
        let info = input.viewports.entry(ViewportId::ROOT).or_default();
        info.minimized = Some(true);
        info.events = events;
        input
    }

    #[test]
    fn close_runs_on_exit_once() {
        let mut app = FakeApp::default();
        let mut guard = ExitGuard::default();
        guard.run_once(&mut app);
        guard.run_once(&mut app);
        assert_eq!(app.exits, 1);
    }

    /// `WM_ENDSESSION` wird sofort zum Schließwunsch, ein abgebrochenes Abmelden nicht.
    #[test]
    fn session_end_closes_the_window() {
        use std::sync::atomic::{AtomicU32, Ordering};
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
        use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, SendMessageW, WM_CLOSE, WM_ENDSESSION, WM_QUERYENDSESSION};
        static CLOSED: AtomicU32 = AtomicU32::new(0);
        unsafe extern "system" fn cb(h: HWND, msg: u32, wp: usize, lp: isize, _id: usize, _data: usize) -> isize {
            if msg == WM_CLOSE {
                CLOSED.fetch_add(1, Ordering::Relaxed);
                return 0;
            }
            DefSubclassProc(h, msg, wp, lp)
        }
        let class = crate::winutil::wide("STATIC");
        // SAFETY: eigenes, nie gezeigtes Fenster dieses Threads
        unsafe {
            let h = CreateWindowExW(0, class.as_ptr(), std::ptr::null(), 0, 0, 0, 10, 10, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            assert!(!h.is_null());
            SetWindowSubclass(h, Some(cb), 1, 0);
            watch_session_end(h as isize);
            assert_eq!(SendMessageW(h, WM_QUERYENDSESSION, 0, 0), 1, "hält das Abmelden nicht auf");
            SendMessageW(h, WM_ENDSESSION, 0, 0);
            assert_eq!(CLOSED.load(Ordering::Relaxed), 0, "abgebrochen");
            assert!(!SESSION_END.load(Ordering::Relaxed));
            SendMessageW(h, WM_ENDSESSION, 1, 0);
            assert_eq!(CLOSED.load(Ordering::Relaxed), 1);
            assert!(SESSION_END.load(Ordering::Relaxed));
            DestroyWindow(h);
        }
    }

    #[test]
    fn paste_key_follows_the_layout() {
        use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};
        let v = PhysicalKey::Code(KeyCode::KeyV);
        assert!(is_v(&Key::Character("v".into()), v));
        assert!(is_v(&Key::Character("V".into()), PhysicalKey::Code(KeyCode::KeyW)), "V an anderer Stelle");
        assert!(!is_v(&Key::Character("p".into()), v), "Neo: dort liegt ein P");
        assert!(is_v(&Key::Character("м".into()), v), "Kyrillisch: nach der Lage");
        assert!(!is_v(&Key::Named(NamedKey::Enter), PhysicalKey::Code(KeyCode::Enter)));
    }

    #[test]
    fn close_now_respects_cancel_close() {
        assert!(close_now(true, &[]));
        assert!(close_now(true, &[ViewportCommand::Title("x".into())]));
        assert!(!close_now(true, &[ViewportCommand::CancelClose]));
        assert!(!close_now(false, &[]));
    }

    #[test]
    fn pass_runs_logic_before_ui() {
        let ctx = egui::Context::default();
        let mut app = FakeApp::default();
        pass(&ctx, &mut app, egui::RawInput::default()).textures_delta.clear();
        assert_eq!(app.calls, ["logic", "ui"]);
    }

    /// Krumme Skalierung: zwischen den Leisten scheint kein schwarzer Grund durch.
    #[test]
    fn no_black_seams_between_bars() {
        struct Bars(crate::titlebar::TitleBar);
        impl WindowApp for Bars {
            fn logic(&mut self, _: &egui::Context) {}
            fn on_exit(&mut self) {}
            fn ui(&mut self, ui: &mut egui::Ui) {
                let pal = crate::theme::current(ui.ctx());
                self.0.show(ui, true, "Titel", |_| {}, |_| None);
                for i in 0..3 {
                    crate::ui::bar(ui, egui::Panel::top(("bar", i)), pal.toolbar, egui::Margin::same(2), |ui| ui.allocate_space(egui::vec2(20.0, 22.0)));
                }
                egui::CentralPanel::default().frame(egui::Frame::new().fill(pal.panel)).show(ui, |_| {});
            }
        }
        for zoom in [1.0, 1.1, 1.25, 1.5, 1.75] {
            let ctx = egui::Context::default();
            crate::theme::Choice::default().apply(&ctx);
            ctx.set_zoom_factor(zoom);
            let (mut app, mut renderer, mut frame) = (Bars(Default::default()), render::Renderer::new(), render::Frame::new(800, 400));
            for _ in 0..3 {
                let size = egui::vec2(800.0, 400.0) / zoom;
                let mut out = pass(&ctx, &mut app, egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() });
                let prims = ctx.tessellate(std::mem::take(&mut out.shapes), out.pixels_per_point);
                renderer.render(&mut frame, &prims, &out.textures_delta, out.pixels_per_point);
                out.textures_delta.clear();
            }
            let image = render::to_color_image(&frame);
            for y in 0..400 {
                assert!(image[(500, y)].r() > 150, "{zoom}: Zeile {y} ist {:?}", image[(500, y)]);
            }
        }
    }

    #[test]
    fn pass_runs_ui_while_minimized() {
        let ctx = egui::Context::default();
        let mut app = FakeApp::default();
        pass(&ctx, &mut app, minimized_input(Vec::new())).textures_delta.clear();
        assert_eq!(app.calls, ["logic", "ui"]);
    }

    #[test]
    fn close_request_reaches_ui_and_can_be_canceled() {
        let ctx = egui::Context::default();
        let mut app = FakeApp { cancel: true, ..FakeApp::default() };
        let input = minimized_input(vec![egui::ViewportEvent::Close]);
        let requested = input.viewport().close_requested();
        let mut out = pass(&ctx, &mut app, input);
        out.textures_delta.clear();
        assert!(requested, "Schließwunsch steht in der Eingabe");
        assert!(app.saw_close, "ui sieht den Schließwunsch auch minimiert");
        let commands = out.viewport_output.remove(&ViewportId::ROOT).map(|o| o.commands).unwrap_or_default();
        assert!(commands.contains(&ViewportCommand::CancelClose));
        assert!(!close_now(requested, &commands), "abgelehnt: Fenster bleibt offen");
    }

    #[test]
    fn changed_rect_clamps_to_frame() {
        let r = egui::Rect::from_min_max(egui::pos2(-3.5, 10.2), egui::pos2(70.1, 2000.0));
        assert_eq!(pixel_rect(r, 64, 64), Some(PixelRect { x0: 0, y0: 10, x1: 64, y1: 64 }));
        let outside = egui::Rect::from_min_max(egui::pos2(80.0, 0.0), egui::pos2(90.0, 10.0));
        assert_eq!(pixel_rect(outside, 64, 64), None);
    }

    #[test]
    fn frames_keep_min_interval() {
        let now = Instant::now();
        let ms = Duration::from_millis;
        assert_eq!(paced(now, None, ms(16)), now);
        assert_eq!(paced(now, Some(now), ms(16)), now + ms(16));
        assert_eq!(paced(now + ms(50), Some(now), ms(16)), now + ms(50));
    }

    /// Nur Speicher-DC und DIB-Section, kein Fenster.
    #[test]
    fn dib_takes_only_changed_rect() {
        let mut frame = Frame::new(3, 2);
        for (i, p) in frame.pixels.iter_mut().enumerate() {
            *p = [i as u8, 0, 0, 255];
        }
        let mut dib = Dib::new(3, 2).expect("DIB-Section");
        dib.copy_from(&frame, PixelRect { x0: 1, y0: 0, x1: 3, y1: 1 });
        let blue: Vec<u8> = dib.pixels_mut().iter().map(|p| p[0]).collect();
        assert_eq!(blue, [0, 1, 2, 0, 0, 0]);
        dib.copy_from(&frame, PixelRect::full(3, 2));
        let blue: Vec<u8> = dib.pixels_mut().iter().map(|p| p[0]).collect();
        assert_eq!(blue, [0, 1, 2, 3, 4, 5]);
    }
}
