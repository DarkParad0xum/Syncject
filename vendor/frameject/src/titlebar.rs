//! Menü in der Titelleiste: Programmsymbol, Menüs, Fenstertitel und Fensterknöpfe in einer Zeile. Das Fenster bleibt ein gewöhnliches Windows-Fenster mit Rahmen, nur die Fläche der Titelleiste
//! kommt mit ins Bild (`WM_NCCALCSIZE`). Windows fragt dann bei jedem Punkt, was dort liegt
//! (`WM_NCHITTEST`): so macht es Ziehen, Andocken, Doppelklick, Systemmenü und die Anordnungen am
//! Maximieren-Knopf weiter selbst. Der Preis: über Titel und Knöpfen bekommt egui keine Maus, was dort
//! passiert, merkt sich `native`.
//!
//! Je Bild einmal [`TitleBar::show`] ganz oben und [`TitleBar::publish`] nach den Dialogen.

use crate::i18n::t;
use crate::winutil::Hwnd;
use egui::{pos2, vec2, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui};

/// Höhe der Zeile in Punkten, samt Trennlinie darunter
pub const HEIGHT: f32 = 30.0;
/// Breite eines Fensterknopfs, wie bei Windows 11
const BUTTON: f32 = 46.0;
/// Kantenlänge der Zeichen darin
const GLYPH: f32 = 10.0;
/// Platz für das Programmsymbol am linken Rand
const ICON: f32 = 32.0;
/// So viel bleibt neben den Menüs immer frei, um das Fenster daran zu ziehen
const GRIP: f32 = 48.0;
/// Schmaler wird der Titel nicht gekürzt, er fällt weg
const MIN_TITLE: f32 = 70.0;
/// Rot des Schließen-Knopfs von Windows 11
const CLOSE_HOVER: Color32 = Color32::from_rgb(0xC4, 0x2B, 0x1C);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Minimize,
    Maximize,
    Close,
}

/// Was in der Zeile liegt, in Punkten.
#[derive(Clone, PartialEq, Debug)]
struct Zones {
    bar: Rect,
    /// Bedienbares von egui: die Menüs und was rechts steht
    widgets: Vec<Rect>,
    /// Rechter Rand der Menüs, auch wenn sie nicht ganz in die Zeile passen
    menus_end: f32,
}

/// Die Zeile ganz oben im Hauptfenster. Die Vorgabe ist leer, damit ein Programm seine für die Dauer von
/// [`TitleBar::show`] mit `std::mem::take` herausnehmen kann, wenn die Menüs es selbst brauchen.
#[derive(Default)]
pub struct TitleBar {
    hwnd: Hwnd,
    icon: egui::IconData,
    zones: Option<Zones>,
    size_locked: bool,
}

impl TitleBar {
    /// `icon`: Programmsymbol, am besten 64 Pixel oder mehr.
    pub fn new(hwnd: Hwnd, icon: egui::IconData) -> TitleBar {
        TitleBar { hwnd, icon, zones: None, size_locked: false }
    }

    /// Zeichnet die Menüzeile und liefert ihre Fläche. `merged`: zusammen mit der Titelleiste, sonst als
    /// gewöhnliche Menüzeile unter der Titelleiste von Windows. `menus` zeichnet die Menüs, `right` was
    /// rechts daneben stehen soll und liefert dessen Fläche; ohne: `|_| None`.
    pub fn show(&mut self, ui: &mut Ui, merged: bool, title: &str, menus: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui) -> Option<Rect>) -> Rect {
        let pal = crate::theme::current(ui.ctx());
        let row = |ui: &mut Ui| {
            egui::MenuBar::new()
                .ui(ui, |ui| {
                    ui.ctx().accesskit_node_builder(ui.unique_id(), |n| n.set_label(t("Menüleiste", "Menu bar")));
                    ui.spacing_mut().button_padding = vec2(7.0, 2.0);
                    ui.spacing_mut().item_spacing.x = 4.0;
                    menus(ui);
                    (ui.cursor().left(), right(ui))
                })
                .inner
        };
        if !merged {
            self.zones = None;
            let margin = egui::Margin { left: 6, right: 4, top: 2, bottom: 2 };
            return crate::ui::bar(ui, egui::Panel::top("menu"), pal.menubar, margin, row).response.rect;
        }
        egui::Panel::top("menu_title")
            .exact_size(HEIGHT)
            .frame(egui::Frame::new().fill(pal.menubar))
            .show(ui, |ui| {
                let bar = ui.max_rect();
                let room = content(bar);
                let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(room).layout(egui::Layout::left_to_right(egui::Align::Center)));
                inner.shrink_clip_rect(room);
                let (menus_end, right) = row(&mut inner);
                let menus = Rect::from_min_max(pos2(room.left(), bar.top()), pos2(menus_end.min(room.right()), bar.bottom()));
                self.paint(ui, &pal, title, bar, menus.right(), right.map_or(room.right(), |r| r.left()));
                self.zones = Some(Zones { bar, widgets: std::iter::once(menus).chain(right).collect(), menus_end });
                bar
            })
            .inner
    }

    /// Statt [`show`](Self::show), wenn das Programm eine eigene Menüzeile unter der Titelleiste von Windows zeichnet.
    pub fn off(&mut self) {
        self.zones = None;
    }

    /// Größe des Fensters sperren, je Bild vor [`show`](Self::show): kein Ziehen am Rand, kein Maximieren
    /// oder Verkleinern, kein Andocken. Verschieben, Minimieren und Schließen gehen weiter, ebenso was das
    /// Programm selbst tut (Schriftgröße, Monitor mit anderer Skalierung). Gilt auch mit der gewöhnlichen
    /// Titelleiste von Windows. Knopf dazu: [`size_lock`].
    pub fn set_size_locked(&mut self, on: bool) {
        self.size_locked = on;
    }

    /// Einmal je Bild, nach den Dialogen: dem Fenster sagen, was wo liegt. Ein Dialog oder Menü über der
    /// Zeile geht vor, dort gibt es nichts zu ziehen.
    pub fn publish(&self, ctx: &egui::Context) {
        if self.hwnd == 0 {
            return;
        }
        // Skalierung des Bildes, aus dem die Zeile stammt; beim Monitorwechsel ist das Fenster schon weiter
        let dpi = (ctx.native_pixels_per_point().unwrap_or(1.0) * 96.0).round() as u32;
        let layout = self.zones.as_ref().map(|z| {
            let mut client = z.widgets.clone();
            client.extend(overlays(ctx).into_iter().filter(|r| r.intersects(z.bar)));
            native::Layout::new(z.bar, min_width(z.menus_end), &client, ctx.pixels_per_point(), dpi)
        });
        native::set(self.hwnd, ctx, layout);
        native::lock_size(self.hwnd, ctx, self.size_locked);
    }

    /// Symbol, Titel und Fensterknöpfe zeichnen. `left`/`right`: freie Fläche neben den Menüs.
    fn paint(&self, ui: &mut Ui, pal: &crate::theme::Palette, title: &str, bar: Rect, left: f32, right: f32) {
        let (active, hover, pressed, maximized) = native::look();
        let color = if active { pal.text } else { pal.text_weak };
        let ppp = ui.ctx().pixels_per_point();
        if let Some(tex) = self.icon(ui.ctx(), (16.0 * ppp).round() as u32) {
            let min = pos2(((bar.left() + 9.0) * ppp).round() / ppp, ((bar.center().y - 8.0) * ppp).round() / ppp);
            ui.painter().image(tex.id(), Rect::from_min_size(min, tex.resolution_vec2() / ppp), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        }

        let text = title.to_string();
        let font = egui::FontId::proportional(12.0);
        let natural = ui.painter().layout_no_wrap(text.clone(), font.clone(), color).size().x;
        if let Some((a, b)) = title_span(bar, left, right, natural.ceil()) {
            let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(b - a + 0.5);
            let galley = ui.painter().layout_job(job);
            ui.painter().galley(pos2(a, bar.center().y - galley.size().y / 2.0), galley, color);
        }

        for (part, r) in buttons(bar) {
            let name = match part {
                Part::Minimize => t("Minimieren", "Minimize"),
                Part::Maximize if maximized => t("Verkleinern", "Restore"),
                Part::Maximize => t("Maximieren", "Maximize"),
                // Nicht nur "Schließen": so heißt schon das Kreuz der Dialoge
                Part::Close => t("Fenster schließen", "Close window"),
            };
            // Die Maus fängt Windows ab (`WM_NCHITTEST`), hier kommt nur der Klick des Bildschirmlesers an.
            // Ohne Fokus: Tab soll nicht bei den Fensterknöpfen beginnen
            let resp = ui.interact(r, egui::Id::unique(("titlebar", name)), Sense::CLICK);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            let locked = self.size_locked && part == Part::Maximize;
            if resp.clicked() && !locked {
                ui.ctx().send_viewport_cmd(match part {
                    Part::Minimize => egui::ViewportCommand::Minimized(true),
                    Part::Maximize => egui::ViewportCommand::Maximized(!maximized),
                    Part::Close => egui::ViewportCommand::Close,
                });
            }
            let (over, down) = (hover == Some(part) && !locked, pressed == Some(part));
            let color = if locked { color.gamma_multiply(0.35) } else { color };
            let fg = match (part, over) {
                (Part::Close, true) => {
                    ui.painter().rect_filled(r, 0.0, if down { CLOSE_HOVER.gamma_multiply(0.9) } else { CLOSE_HOVER });
                    Color32::WHITE
                }
                (_, true) => {
                    ui.painter().rect_filled(r, 0.0, pal.text.gamma_multiply(if down { 0.18 } else { 0.10 }));
                    pal.text
                }
                _ => color,
            };
            glyph(ui, r, part, maximized, fg);
        }
    }

    /// Programmsymbol in genau `n` Bildpunkten.
    fn icon(&self, ctx: &egui::Context, n: u32) -> Option<egui::TextureHandle> {
        let id = egui::Id::unique(("titlebar-icon", n));
        if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
            return Some(tex);
        }
        let img = image::RgbaImage::from_raw(self.icon.width, self.icon.height, self.icon.rgba.clone())?;
        let img = image::imageops::resize(&img, n, n, image::imageops::FilterType::Lanczos3);
        let img = egui::ColorImage::from_rgba_unmultiplied([n as usize, n as usize], img.as_raw());
        let tex = ctx.load_texture("titlebar-icon", img, egui::TextureOptions::NEAREST);
        ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
        Some(tex)
    }
}

/// Schloss neben den Fensterknöpfen, zu [`TitleBar::set_size_locked`]. Ein Klick schaltet `locked` um.
pub fn size_lock(ui: &mut Ui, locked: &mut bool) -> egui::Response {
    let (r, mut resp) = ui.allocate_exact_size(vec2(24.0, 22.0), Sense::click());
    if resp.clicked() {
        *locked ^= true;
        resp.mark_changed();
    }
    let on = *locked;
    let text = if on { t("Fenstergröße ist gesperrt, Klick entsperrt sie", "Window size is locked, click to unlock") } else { t("Fenstergröße sperren", "Lock window size") };
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), on, t("Fenstergröße sperren", "Lock window size")));
    let pal = crate::theme::current(ui.ctx());
    if resp.hovered() {
        ui.painter().rect_filled(r, 2.0, pal.text.gamma_multiply(0.10));
    }
    let color = if on { pal.text } else { pal.text_weak };
    let ppp = ui.ctx().pixels_per_point();
    let snap = |v: f32| (v * ppp).round() / ppp;
    let (x, y) = (snap(r.center().x), snap(r.center().y));
    ui.painter().rect_filled(Rect::from_min_max(pos2(x - 5.0, y - 1.0), pos2(x + 5.0, y + 6.0)), 1.0, color);
    // Bügel: zu steckt er mittig im Kasten, offen steht er rechts daneben hoch
    let (mid, top) = if on { (x, y - 3.5) } else { (x + 5.0, y - 4.5) };
    let mut arc = vec![pos2(mid - 3.0, y)];
    arc.extend((0..=12).map(|i| std::f32::consts::PI * (1.0 + i as f32 / 12.0)).map(|a| pos2(mid + 3.0 * a.cos(), top + 3.0 * a.sin())));
    arc.push(pos2(mid + 3.0, if on { y } else { top + 2.0 }));
    ui.painter().add(egui::Shape::line(arc, Stroke::new(1.5, color)));
    resp.on_hover_text(text)
}

/// Flächen von Dialogen, Menüs und Hinweisen.
fn overlays(ctx: &egui::Context) -> Vec<Rect> {
    use egui::Order::{Foreground, Middle, Tooltip};
    ctx.memory(|m| {
        let ids = m.areas().visible_layer_ids();
        ids.into_iter().filter(|l| [Middle, Foreground, Tooltip].contains(&l.order)).filter_map(|l| m.area_rect(l.id)).filter(|r| r.is_positive()).map(|r| r.expand(2.0)).collect()
    })
}

/// Fläche der drei Knöpfe: links nach rechts Minimieren, Maximieren, Schließen.
fn buttons(bar: Rect) -> [(Part, Rect); 3] {
    let at = |i: f32| Rect::from_min_max(pos2(bar.right() - BUTTON * i, bar.top()), pos2(bar.right() - BUTTON * (i - 1.0), bar.bottom()));
    [(Part::Minimize, at(3.0)), (Part::Maximize, at(2.0)), (Part::Close, at(1.0))]
}

/// Schmaler darf das Fenster nicht werden, sonst verdecken die Knöpfe das letzte Menü.
fn min_width(menus_end: f32) -> f32 {
    menus_end + GRIP + 3.0 * BUTTON
}

/// Bleibt für die Menüs: alles zwischen Symbol und Knöpfen.
fn content(bar: Rect) -> Rect {
    Rect::from_min_max(pos2(bar.left() + ICON, bar.top()), pos2((bar.right() - 3.0 * BUTTON).max(bar.left() + ICON), bar.bottom()))
}

/// Wo der Titel steht: mittig im Fenster, wenn er zwischen `left` und `right` passt, sonst so nah wie
/// möglich daran; `None`, wenn auch gekürzt kein Platz ist.
fn title_span(bar: Rect, left: f32, right: f32, width: f32) -> Option<(f32, f32)> {
    let (left, right) = (left + 12.0, right - 12.0);
    let free = right - left;
    if width <= 0.0 || free < width.min(MIN_TITLE) {
        return None;
    }
    let width = width.min(free);
    let x = (bar.center().x - width / 2.0).clamp(left, right - width);
    Some((x, x + width))
}

/// Striche des Zeichens, auf ganze Bildpunkte gesetzt.
fn glyph(ui: &Ui, r: Rect, part: Part, maximized: bool, color: Color32) {
    let ppp = ui.ctx().pixels_per_point();
    let px = 1.0 / ppp;
    let snap = |v: f32| (v * ppp).round() / ppp;
    let size = snap(GLYPH);
    let b = Rect::from_min_size(pos2(snap(r.center().x - size / 2.0), snap(r.center().y - size / 2.0)), vec2(size, size));
    let p = ui.painter();
    let line = Stroke::new(px, color);
    match part {
        Part::Minimize => {
            let y = snap(b.center().y);
            p.rect_filled(Rect::from_min_max(pos2(b.left(), y), pos2(b.right(), y + px)), 0.0, color);
        }
        Part::Maximize if maximized => {
            let off = snap(2.0);
            let front = Rect::from_min_max(pos2(b.left(), b.top() + off), pos2(b.right() - off, b.bottom()));
            p.rect_stroke(front, 0.0, line, StrokeKind::Inside);
            // Vom hinteren Quadrat schaut nur die Ecke rechts oben heraus
            let fill = |x0: f32, y0: f32, x1: f32, y1: f32| p.rect_filled(Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)), 0.0, color);
            fill(b.left() + off, b.top(), b.right(), b.top() + px);
            fill(b.right() - px, b.top(), b.right(), b.bottom() - off);
            fill(b.left() + off, b.top(), b.left() + off + px, b.top() + off);
            fill(b.right() - off, b.bottom() - off - px, b.right(), b.bottom() - off);
        }
        Part::Maximize => {
            p.rect_stroke(b, 0.0, line, StrokeKind::Inside);
        }
        Part::Close => {
            let line = Stroke::new(px * 1.2, color);
            p.line_segment([b.left_top(), b.right_bottom()], line);
            p.line_segment([b.right_top(), b.left_bottom()], line);
        }
    }
}

mod native {
    use super::{buttons, Part, Rect, ICON};
    use crate::winutil::Hwnd;
    use std::cell::RefCell;
    use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromRect, ScreenToClient, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT};
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SHAppBarMessage, SetWindowSubclass, ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETAUTOHIDEBAREX, APPBARDATA};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const WM_NCMOUSELEAVE: u32 = 0x02A2;

    /// Die Zeile in Bildpunkten des Fensters.
    #[derive(Clone, Default, PartialEq, Debug)]
    pub struct Layout {
        bar: RectI,
        icon: RectI,
        buttons: [RectI; 3],
        client: Vec<RectI>,
        /// Mindestbreite des Inhalts, gerechnet für `dpi`
        min_width: i32,
        dpi: u32,
    }

    /// links, oben, rechts, unten
    type RectI = (i32, i32, i32, i32);

    fn inside(r: RectI, x: i32, y: i32) -> bool {
        x >= r.0 && x < r.2 && y >= r.1 && y < r.3
    }

    impl Layout {
        pub fn new(bar: Rect, min_width: f32, client: &[Rect], ppp: f32, dpi: u32) -> Layout {
            let px = |r: Rect| ((r.left() * ppp).round() as i32, (r.top() * ppp).round() as i32, (r.right() * ppp).round() as i32, (r.bottom() * ppp).round() as i32);
            let icon = Rect::from_min_size(bar.min, egui::vec2(ICON, bar.height()));
            Layout { bar: px(bar), icon: px(icon), buttons: buttons(bar).map(|(_, r)| px(r)), client: client.iter().map(|r| px(*r)).collect(), min_width: (min_width * ppp).ceil() as i32, dpi }
        }

        /// Was liegt bei (x, y)? `edge`: so hoch ist oben der Streifen zum Ziehen der Größe, 0 wenn
        /// maximiert.
        pub fn hit(&self, x: i32, y: i32, edge: i32) -> u32 {
            if !inside(self.bar, x, y) || self.client.iter().any(|r| inside(*r, x, y) && y >= edge) {
                return HTCLIENT;
            }
            if y < self.bar.1 + edge {
                return if x < self.bar.0 + 2 * edge {
                    HTTOPLEFT
                } else if x >= self.bar.2 - 2 * edge {
                    HTTOPRIGHT
                } else {
                    HTTOP
                };
            }
            match self.buttons.iter().position(|r| inside(*r, x, y)) {
                Some(0) => HTMINBUTTON,
                Some(1) => HTMAXBUTTON,
                Some(_) => HTCLOSE,
                None if inside(self.icon, x, y) => HTSYSMENU,
                None => HTCAPTION,
            }
        }
    }

    pub fn part(code: u32) -> Option<Part> {
        match code {
            HTMINBUTTON => Some(Part::Minimize),
            HTMAXBUTTON => Some(Part::Maximize),
            HTCLOSE => Some(Part::Close),
            _ => None,
        }
    }

    #[derive(Default)]
    struct State {
        layout: Option<Layout>,
        ctx: Option<egui::Context>,
        inactive: bool,
        maximized: bool,
        hover: Option<Part>,
        pressed: Option<Part>,
        installed: bool,
        size_locked: bool,
        /// War das Fenster beim Sperren schon angedockt? Dann bleibt es das.
        docked: bool,
        /// Gesperrt und maximiert
        was_max: bool,
        /// Das Schloss war schon einmal zu, seitdem gehört der Maximieren-Knopf uns.
        lock_used: bool,
    }

    thread_local! {
        /// Es gibt ein Hauptfenster, und seine Nachrichten kommen im selben Thread an
        static STATE: RefCell<State> = RefCell::new(State::default());
    }

    /// Kurz an den Stand. Schickt Windows aus einem Aufruf heraus gleich die nächste Nachricht, ist er
    /// nie ausgeliehen: außerhalb von `f` hält ihn niemand.
    fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
        STATE.with(|s| f(&mut s.borrow_mut()))
    }

    /// Fenster aktiv, Maus über, Taste gedrückt auf, maximiert.
    pub fn look() -> (bool, Option<Part>, Option<Part>, bool) {
        with(|s| (!s.inactive, s.hover, s.pressed, s.maximized))
    }

    fn repaint() {
        if let Some(ctx) = with(|s| s.ctx.clone()) {
            ctx.request_repaint();
        }
    }

    fn set_mouse(hover: Option<Part>, pressed: Option<Part>) {
        let changed = with(|s| {
            let changed = (s.hover, s.pressed) != (hover, pressed);
            (s.hover, s.pressed) = (hover, pressed);
            changed
        });
        if changed {
            repaint();
        }
    }

    /// Neue Aufteilung; `None`: gewöhnliche Titelleiste. Beim Umschalten rechnet Windows den Rahmen neu,
    /// Platz und Größe des Fensters bleiben.
    pub fn set(h: Hwnd, ctx: &egui::Context, layout: Option<Layout>) {
        let (switch, install, wider) = with(|s| {
            let switch = s.layout.is_some() != layout.is_some();
            let min = |l: &Option<Layout>| l.as_ref().map_or(0, |l| l.min_width);
            let wider = min(&layout) > min(&s.layout);
            s.layout = layout;
            s.ctx.get_or_insert_with(|| ctx.clone());
            let install = switch && !s.installed;
            s.installed |= install;
            (switch, install, wider)
        });
        let h = h as HWND;
        if !switch {
            if wider {
                // Sprache oder Schrift gewechselt: die Menüs brauchen mehr Platz
                unsafe { widen(h) };
            }
            return;
        }
        // SAFETY: `h` ist das lebende Hauptfenster dieses Threads, die Unterklasse löst sich mit ihm.
        unsafe {
            with(|s| s.maximized = IsZoomed(h) != 0);
            if install {
                SetWindowSubclass(h, Some(proc), 3, 0);
            }
            SetWindowPos(h, std::ptr::null_mut(), 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
            widen(h);
        }
        ctx.request_repaint();
    }

    /// Die Größe sperren oder freigeben. Der Rahmen bleibt, wie er ist, sonst änderte schon das Sperren
    /// die Größe des Bildes.
    pub fn lock_size(h: Hwnd, ctx: &egui::Context, on: bool) {
        let (changed, install) = with(|s| {
            let changed = std::mem::replace(&mut s.size_locked, on) != on;
            let install = changed && !s.installed;
            s.installed |= install;
            (changed, install)
        });
        if install {
            // SAFETY: wie in `set`
            unsafe { SetWindowSubclass(h as HWND, Some(proc), 3, 0) };
        }
        let h = h as HWND;
        // SAFETY: Abfragen und Stil des lebenden Hauptfensters
        unsafe {
            if changed {
                let state = (on && arranged(h), on && IsZoomed(h) != 0);
                with(|s| (s.docked, s.was_max, s.lock_used) = (state.0, state.1, true));
                ctx.request_repaint();
            }
            if with(|s| s.lock_used) && IsIconic(h) == 0 {
                maximize_box(h, !on || IsZoomed(h) != 0);
            }
        }
    }

    /// Ohne Maximieren-Knopf dockt Windows das Fenster nicht am Bildschirmrand an und maximiert es nicht mit
    /// der Windows-Taste. Links und rechts dockt die trotzdem an: siehe WM_WINDOWPOSCHANGING. Ein maximiertes
    /// Fenster behält ihn, sonst läge es beim Zurückholen über der Taskleiste.
    /// Nicht über winit: das hält ein Fenster, das ein anderes Programm zurückholt, weiter für minimiert und
    /// lässt den Stil dann, wie er ist. Deshalb auch in jedem Bild, winit schreibt ihn sonst wieder um.
    unsafe fn maximize_box(h: HWND, on: bool) {
        let old = GetWindowLongW(h, GWL_STYLE) as u32;
        let new = if on { old | WS_MAXIMIZEBOX } else { old & !WS_MAXIMIZEBOX };
        if new != old {
            SetWindowLongW(h, GWL_STYLE, new as i32);
            SetWindowPos(h, std::ptr::null_mut(), 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
        }
    }

    /// Eigene Nachricht: ein verhindertes Andocken auch in Windows zurücknehmen.
    const UNDOCK: u32 = WM_APP + 0x3A5;

    /// Ist das Fenster angedockt? Die Funktion gibt es erst ab Windows 10 1903 und in keiner Importbibliothek.
    unsafe fn arranged(h: HWND) -> bool {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        static ASK: std::sync::OnceLock<Option<unsafe extern "system" fn(HWND) -> i32>> = std::sync::OnceLock::new();
        let ask = ASK.get_or_init(|| {
            let user32: Vec<u16> = "user32.dll\0".encode_utf16().collect();
            // SAFETY: BOOL IsWindowArranged(HWND), user32 ist in jedem Programm mit Fenster geladen
            unsafe { GetProcAddress(GetModuleHandleW(user32.as_ptr()), c"IsWindowArranged".as_ptr().cast()).map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(HWND) -> i32>(f)) }
        });
        ask.is_some_and(|f| f(h) != 0)
    }

    /// Gesperrte Größe: diesen Systembefehl nicht ausführen? Aus der Taskleiste zurückholen geht immer, ein
    /// maximiertes oder angedocktes Fenster verkleinert sich auch beim Verschieben.
    pub fn blocked(cmd: u32, iconic: bool, zoomed: bool) -> bool {
        match cmd & 0xFFF0 {
            SC_SIZE | SC_MAXIMIZE => true,
            SC_RESTORE => !iconic,
            SC_MOVE => zoomed,
            _ => false,
        }
    }

    /// Maximiert oder angedockt: beim Verschieben spränge das Fenster in seine alte Größe.
    unsafe fn fixed(h: HWND) -> bool {
        IsZoomed(h) != 0 || with(|s| s.docked)
    }

    /// Dasselbe für die Maus: am Rand und auf dem Maximieren-Knopf liegt nichts zum Anfassen.
    pub fn locked_hit(code: u32) -> u32 {
        match code {
            HTLEFT..=HTBOTTOMRIGHT | HTGROWBOX | HTMAXBUTTON => HTBORDER,
            c => c,
        }
    }

    /// Dicke des Rahmens zum Ziehen der Größe, waagerecht und senkrecht.
    unsafe fn border(dpi: u32) -> (i32, i32) {
        let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        (GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + pad, GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + pad)
    }

    /// So viel höher ist das Bild als mit gewöhnlicher Titelleiste. Maximiert fehlt oben der Rahmen,
    /// der über den Monitor ragt.
    unsafe fn merged_height(h: HWND) -> i32 {
        let dpi = GetDpiForWindow(h).max(96);
        let mut r: RECT = std::mem::zeroed();
        AdjustWindowRectExForDpi(&mut r, GetWindowLongW(h, GWL_STYLE) as u32, 0, GetWindowLongW(h, GWL_EXSTYLE) as u32, dpi);
        -r.top - if IsZoomed(h) != 0 { border(dpi).1 } else { 0 }
    }

    /// Mindestbreite des Fensters samt Rahmen; 0 ohne die gemeinsame Zeile.
    unsafe fn min_outer(h: HWND) -> i32 {
        let (min, of) = with(|s| s.layout.as_ref().map_or((0, 0), |l| (l.min_width, l.dpi)));
        let dpi = GetDpiForWindow(h).max(96);
        if min == 0 {
            return 0;
        }
        // Beim Wechsel auf einen Monitor anderer Skalierung stammt die Zeile noch aus dem Bild davor
        let min = if of == 0 { min } else { ((min as i64 * dpi as i64 + of as i64 - 1) / of as i64) as i32 };
        // Nie breiter als der Bildschirm (stark vergrößerte Oberfläche): die Knöpfe lägen daneben
        let screen = crate::placement::monitor_of(h as Hwnd).map_or(i32::MAX, |m| m.work.w);
        (min + 2 * border(dpi).0).min(screen)
    }

    /// Ist das Fenster schmaler als erlaubt, auf die Mindestbreite bringen. Es wächst nach rechts, am
    /// rechten Bildschirmrand (dort angedockt) nach links: sonst lägen die Fensterknöpfe daneben.
    unsafe fn widen(h: HWND) {
        let mut r: RECT = std::mem::zeroed();
        let min = min_outer(h);
        if IsZoomed(h) == 0 && IsIconic(h) == 0 && GetWindowRect(h, &mut r) != 0 && r.right - r.left < min {
            // Der unsichtbare Rahmen zum Ziehen darf überstehen, wie bei jedem angedockten Fenster
            let edge = border(GetDpiForWindow(h).max(96)).0;
            let left = crate::placement::monitor_of(h as Hwnd).map_or(r.left, |m| r.left.min((r.right.max(m.work.x + m.work.w + edge) - min).max(m.work.x - edge)));
            SetWindowPos(h, std::ptr::null_mut(), left, r.top, min, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
        }
    }

    unsafe extern "system" fn proc(h: HWND, msg: u32, wp: usize, lp: isize, id: usize, _data: usize) -> isize {
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(h, Some(proc), id);
            return DefSubclassProc(h, msg, wp, lp);
        }
        let (merged, locked) = with(|s| (s.layout.is_some(), s.size_locked));
        if locked {
            match msg {
                WM_SYSCOMMAND if blocked(wp as u32, IsIconic(h) != 0, fixed(h)) => return 0,
                WM_WINDOWPOSCHANGING => {
                    let p = &mut *(lp as *mut WINDOWPOS);
                    let style = GetWindowLongW(h, GWL_STYLE) as u32;
                    if IsZoomed(h) != 0 && style & WS_MAXIMIZEBOX == 0 {
                        // Maximiert wird nur noch vom Programm selbst, etwa beim Start: Windows lässt die
                        // Taskleiste dabei nur mit diesem Stil frei
                        SetWindowLongW(h, GWL_STYLE, (style | WS_MAXIMIZEBOX) as i32);
                    }
                    if p.flags & SWP_NOSIZE == 0 && IsIconic(h) == 0 && arranged(h) {
                        // Windows-Taste und Pfeil: angedockt wird, ohne vorher zu fragen
                        p.flags |= SWP_NOSIZE | SWP_NOMOVE;
                        if !with(|s| s.docked) {
                            PostMessageW(h, UNDOCK, with(|s| s.was_max) as usize, 0);
                        }
                    }
                }
                WM_SIZE if wp == SIZE_MAXIMIZED as usize || wp == SIZE_RESTORED as usize => with(|s| s.was_max = wp == SIZE_MAXIMIZED as usize),
                UNDOCK => {
                    // Der Platz stimmt noch, Windows hält das Fenster aber für angedockt (eckige Kanten)
                    if arranged(h) {
                        if wp != 0 {
                            maximize_box(h, true);
                        }
                        ShowWindow(h, if wp != 0 { SW_MAXIMIZE } else { SW_SHOWNORMAL });
                    }
                    return 0;
                }
                WM_INITMENUPOPUP if lp as u32 >> 16 != 0 => {
                    // Systemmenü: was nicht geht, ist ausgegraut
                    let res = DefSubclassProc(h, msg, wp, lp);
                    for cmd in [SC_SIZE, SC_MAXIMIZE, SC_RESTORE, SC_MOVE] {
                        if blocked(cmd, IsIconic(h) != 0, fixed(h)) {
                            EnableMenuItem(wp as HMENU, cmd, MF_BYCOMMAND | MF_GRAYED);
                        }
                    }
                    return res;
                }
                WM_NCHITTEST if !merged => return locked_hit(DefSubclassProc(h, msg, wp, lp) as u32) as isize,
                _ => {}
            }
        }
        if !merged {
            return DefSubclassProc(h, msg, wp, lp);
        }
        match msg {
            WM_NCCALCSIZE => {
                // Mit `wp` 0 steht dort ein RECT, sonst NCCALCSIZE_PARAMS, dessen erstes Feld eins ist
                let r = lp as *mut RECT;
                let outer = *r;
                let res = DefSubclassProc(h, msg, wp, lp);
                (*r).top = outer.top;
                if IsZoomed(h) != 0 {
                    maximized_frame(h, &outer, &mut *r);
                }
                return res;
            }
            WM_GETMINMAXINFO => {
                let res = DefSubclassProc(h, msg, wp, lp);
                let m = &mut *(lp as *mut MINMAXINFO);
                m.ptMinTrackSize.x = m.ptMinTrackSize.x.max(min_outer(h));
                return res;
            }
            WM_DPICHANGED => {
                // winit rechnet die neue Größe aus dem Bild und schlägt den gewöhnlichen Rahmen drauf,
                // samt Titelleiste, die hier schon im Bild steckt: ohne Ausgleich wüchse das Fenster mit
                // jedem Wechsel auf einen Monitor anderer Skalierung
                let size = || {
                    let mut r: RECT = std::mem::zeroed();
                    GetWindowRect(h, &mut r);
                    (r.right - r.left, r.bottom - r.top)
                };
                let before = size();
                let res = DefSubclassProc(h, msg, wp, lp);
                let after = size();
                // Bei gleicher Skalierung ändert winit nichts
                if after != before {
                    SetWindowPos(h, std::ptr::null_mut(), 0, 0, after.0, after.1 - merged_height(h), SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
                }
                return res;
            }
            WM_NCHITTEST => {
                // Ränder und Ecken links, rechts und unten kennt Windows selbst
                let res = DefSubclassProc(h, msg, wp, lp);
                if res != HTCLIENT as isize {
                    return if locked { locked_hit(res as u32) as isize } else { res };
                }
                let mut p = point(lp);
                ScreenToClient(h, &mut p);
                let edge = if IsZoomed(h) != 0 || locked { 0 } else { GetDpiForWindow(h).max(96) as i32 * 5 / 96 };
                let code = with(|s| s.layout.as_ref().map_or(HTCLIENT, |l| l.hit(p.x, p.y, edge)));
                return if locked { locked_hit(code) } else { code } as isize;
            }
            WM_NCMOUSEMOVE => {
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | TME_NONCLIENT, hwndTrack: h, dwHoverTime: 0 };
                TrackMouseEvent(&mut t);
                let over = part(wp as u32);
                // Neben den Knopf gezogen und zurück: er bleibt gedrückt wie unter Windows
                set_mouse(over, with(|s| s.pressed));
                if over.is_some() {
                    return 0;
                }
            }
            WM_NCMOUSELEAVE => set_mouse(None, None),
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK | WM_NCRBUTTONDOWN => {
                // Ein offenes Menü geht zu, wie beim Klick auf jede andere Titelleiste
                if let Some(ctx) = with(|s| s.ctx.clone()) {
                    egui::Popup::close_all(&ctx);
                    ctx.request_repaint();
                }
                if let (Some(p), true) = (part(wp as u32), msg != WM_NCRBUTTONDOWN) {
                    // Windows zeichnete hier seine eigenen alten Knöpfe
                    set_mouse(Some(p), Some(p));
                    return 0;
                }
            }
            WM_NCLBUTTONUP => {
                if let Some(p) = part(wp as u32) {
                    let hit = with(|s| s.pressed) == Some(p);
                    set_mouse(Some(p), None);
                    if hit {
                        let cmd = match p {
                            Part::Minimize => SC_MINIMIZE,
                            Part::Maximize if IsZoomed(h) != 0 => SC_RESTORE,
                            Part::Maximize => SC_MAXIMIZE,
                            Part::Close => SC_CLOSE,
                        };
                        PostMessageW(h, WM_SYSCOMMAND, cmd as usize, lp);
                    }
                    return 0;
                }
            }
            WM_NCACTIVATE => {
                with(|s| s.inactive = wp == 0);
                repaint();
            }
            WM_SIZE => {
                with(|s| (s.maximized, s.hover, s.pressed) = (wp == SIZE_MAXIMIZED as usize, None, None));
                let res = DefSubclassProc(h, msg, wp, lp);
                if wp == SIZE_RESTORED as usize {
                    // Windows prüft die Mindestgröße nur beim Ziehen selbst: winit beantwortet
                    // WM_WINDOWPOSCHANGING, ohne es an Windows weiterzugeben
                    widen(h);
                }
                return res;
            }
            _ => {}
        }
        DefSubclassProc(h, msg, wp, lp)
    }

    fn point(lp: isize) -> POINT {
        POINT { x: (lp & 0xFFFF) as i16 as i32, y: ((lp >> 16) & 0xFFFF) as i16 as i32 }
    }

    /// Maximiert ragt der Rahmen über den Monitor, oben muss er deshalb wieder weg. Eine Taskleiste, die
    /// sich automatisch ausblendet, käme sonst nicht mehr hervor: an ihrer Kante bleiben zwei Pixel frei.
    unsafe fn maximized_frame(h: HWND, outer: &RECT, r: &mut RECT) {
        let dpi = GetDpiForWindow(h).max(96);
        r.top = outer.top + border(dpi).1;
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(MonitorFromRect(outer, MONITOR_DEFAULTTONEAREST), &mut mi) == 0 {
            return;
        }
        let hidden = |edge: u32| {
            let mut d: APPBARDATA = std::mem::zeroed();
            d.cbSize = std::mem::size_of::<APPBARDATA>() as u32;
            d.uEdge = edge;
            d.rc = mi.rcMonitor;
            SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &mut d) != 0
        };
        if hidden(ABE_BOTTOM) {
            r.bottom = r.bottom.min(mi.rcMonitor.bottom - 2);
        } else if hidden(ABE_TOP) {
            r.top = r.top.max(mi.rcMonitor.top + 2);
        } else if hidden(ABE_LEFT) {
            r.left = r.left.max(mi.rcMonitor.left + 2);
        } else if hidden(ABE_RIGHT) {
            r.right = r.right.min(mi.rcMonitor.right - 2);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use egui::{pos2, vec2};

        #[test]
        fn hits() {
            // 125 %, Menüs von 40 bis 240, ein Dialog hängt rechts in die Zeile
            let bar = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 30.0));
            let menus = Rect::from_min_max(pos2(40.0, 0.0), pos2(240.0, 30.0));
            let dialog = Rect::from_min_max(pos2(400.0, 20.0), pos2(500.0, 300.0));
            let l = Layout::new(bar, 0.0, &[menus, dialog], 1.25, 120);
            let at = |x: f32, y: f32, edge| l.hit((x * 1.25) as i32, (y * 1.25) as i32, edge);
            assert_eq!(at(100.0, 15.0, 6), HTCLIENT, "Menü");
            assert_eq!(at(300.0, 15.0, 6), HTCAPTION, "frei: ziehen");
            assert_eq!(at(450.0, 25.0, 6), HTCLIENT, "Dialog über der Zeile");
            assert_eq!(at(450.0, 15.0, 6), HTCAPTION, "über dem Dialog");
            assert_eq!(at(10.0, 15.0, 6), HTSYSMENU);
            assert_eq!(at(670.0, 15.0, 6), HTMINBUTTON);
            assert_eq!(at(720.0, 15.0, 6), HTMAXBUTTON);
            assert_eq!(at(790.0, 15.0, 6), HTCLOSE);
            assert_eq!(at(300.0, 31.0, 6), HTCLIENT, "darunter");
            // Oberer Rand zieht die Größe, auch über Menüs und Knöpfen; maximiert gibt es ihn nicht
            assert_eq!([at(1.0, 0.0, 6), at(100.0, 1.0, 6), at(300.0, 1.0, 6), at(798.0, 0.0, 6)], [HTTOPLEFT, HTTOP, HTTOP, HTTOPRIGHT]);
            assert_eq!([at(1.0, 0.0, 0), at(100.0, 0.0, 0), at(300.0, 0.0, 0), at(799.0, 0.0, 0)], [HTSYSMENU, HTCLIENT, HTCAPTION, HTCLOSE], "bis in die Ecke");
        }

        /// Rechnet beim Wechsel der Skalierung wie winit 0.30: Bild mal Faktor (maximiert ohne), dazu der
        /// gewöhnliche Rahmen samt Titelleiste. `wp` 0: Skalierung unverändert, dann tut es nichts.
        /// WM_WINDOWPOSCHANGING beantwortet es selbst, Windows setzt so keine Mindestgröße durch.
        unsafe extern "system" fn like_winit(h: HWND, msg: u32, wp: usize, lp: isize) -> isize {
            if msg == WM_WINDOWPOSCHANGING {
                return 0;
            }
            if msg != WM_DPICHANGED {
                return DefWindowProcW(h, msg, wp, lp);
            }
            if wp != 0 {
                let mut r: RECT = std::mem::zeroed();
                GetClientRect(h, &mut r);
                if IsZoomed(h) == 0 {
                    (r.right, r.bottom) = (r.right * 5 / 4, r.bottom * 5 / 4);
                }
                AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, 0, 0, GetDpiForWindow(h));
                SetWindowPos(h, std::ptr::null_mut(), 0, 0, r.right - r.left, r.bottom - r.top, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
            0
        }

        /// Monitor mit anderer Skalierung: das Fenster wächst nicht noch um eine Titelleiste.
        #[test]
        fn monitor_change_keeps_height() {
            let class: Vec<u16> = "FramejectTitlebarDpiTest\0".encode_utf16().collect();
            unsafe {
                let mut wc: WNDCLASSW = std::mem::zeroed();
                wc.lpfnWndProc = Some(like_winit);
                wc.lpszClassName = class.as_ptr();
                RegisterClassW(&wc);
                let h = CreateWindowExW(0, class.as_ptr(), std::ptr::null(), WS_OVERLAPPEDWINDOW, 100, 100, 700, 400, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
                assert!(!h.is_null());
                let sizes = || {
                    let (mut o, mut c): (RECT, RECT) = (std::mem::zeroed(), std::mem::zeroed());
                    GetWindowRect(h, &mut o);
                    GetClientRect(h, &mut c);
                    ((o.right - o.left, o.bottom - o.top), (c.right, c.bottom))
                };
                let ctx = egui::Context::default();
                set(h as Hwnd, &ctx, Some(Layout::new(Rect::from_min_size(pos2(0.0, 0.0), vec2(680.0, 30.0)), 300.0, &[], 1.0, 96)));
                let merged = sizes();
                SendMessageW(h, WM_DPICHANGED, 0, 0);
                assert_eq!(sizes(), merged, "gleiche Skalierung");
                SendMessageW(h, WM_DPICHANGED, 1, 0);
                assert_eq!(sizes().1, (merged.1 .0 * 5 / 4, merged.1 .1 * 5 / 4));
                // Maximiert (nur der Stil, das Fenster bleibt unsichtbar) bleibt es genau so groß
                SetWindowLongW(h, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_MAXIMIZE) as i32);
                SetWindowPos(h, std::ptr::null_mut(), 0, 0, 900, 600, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
                let max = sizes();
                SendMessageW(h, WM_DPICHANGED, 1, 0);
                assert_eq!(sizes(), max, "maximiert");
                DestroyWindow(h);
            }
        }

        /// Unsichtbares Fenster, das sich wie eines von winit verhält.
        unsafe fn winit_window(class: &str) -> HWND {
            let class: Vec<u16> = class.encode_utf16().chain([0]).collect();
            let mut wc: WNDCLASSW = std::mem::zeroed();
            wc.lpfnWndProc = Some(like_winit);
            wc.lpszClassName = class.as_ptr();
            RegisterClassW(&wc);
            let h = CreateWindowExW(0, class.as_ptr(), std::ptr::null(), WS_OVERLAPPEDWINDOW, 100, 100, 900, 600, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            assert!(!h.is_null());
            h
        }

        unsafe fn outer(h: HWND) -> (i32, i32) {
            let mut r: RECT = std::mem::zeroed();
            GetWindowRect(h, &mut r);
            (r.left, r.right)
        }

        fn menus_700(ppp: f32, dpi: u32) -> Option<Layout> {
            Some(Layout::new(Rect::from_min_size(pos2(0.0, 0.0), vec2(880.0, 30.0)), 700.0, &[], ppp, dpi))
        }

        /// Rechts angedockt, aber schmaler als erlaubt: es wächst nach links, die Knöpfe bleiben im Bild.
        #[test]
        fn docked_right_stays_on_screen() {
            unsafe {
                let h = winit_window("FramejectTitlebarDockTest");
                set(h as Hwnd, &egui::Context::default(), menus_700(1.0, GetDpiForWindow(h)));
                let edge = border(GetDpiForWindow(h)).0;
                let work = crate::placement::monitor_of(h as Hwnd).unwrap().work;
                let (left, right) = (work.x, work.x + work.w);
                SetWindowPos(h, std::ptr::null_mut(), right - 400 - edge, 100, 400 + 2 * edge, 600, SWP_NOZORDER | SWP_NOACTIVATE);
                assert_eq!(outer(h), (right - 700 - edge, right + edge), "rechts angedockt");
                SetWindowPos(h, std::ptr::null_mut(), left - edge, 100, 400 + 2 * edge, 600, SWP_NOZORDER | SWP_NOACTIVATE);
                assert_eq!(outer(h), (left - edge, left + 700 + edge), "links angedockt");
                DestroyWindow(h);
            }
        }

        /// Die Zeile stammt noch vom Monitor mit 150 %, das Fenster ist schon auf 100 %: es zählt die neue.
        #[test]
        fn min_width_follows_window_scaling() {
            unsafe {
                let h = winit_window("FramejectTitlebarScaleTest");
                let dpi = GetDpiForWindow(h);
                SetWindowPos(h, std::ptr::null_mut(), 100, 100, 500, 600, SWP_NOZORDER | SWP_NOACTIVATE);
                set(h as Hwnd, &egui::Context::default(), menus_700(1.5, dpi * 3 / 2));
                let (left, right) = outer(h);
                assert_eq!(right - left, 700 + 2 * border(dpi).0);
                DestroyWindow(h);
            }
        }

        /// Gesperrt: Rand, Maximieren und das Systemmenü tun nichts, das Fenster behält Rahmen und Größe.
        /// Mit der gemeinsamen Zeile und mit der gewöhnlichen Titelleiste.
        #[test]
        fn locked_size() {
            assert_eq!([SC_SIZE | 2, SC_MAXIMIZE | 2, SC_RESTORE, SC_MOVE | 2, SC_MINIMIZE, SC_CLOSE].map(|c| blocked(c, false, true)), [true, true, true, true, false, false], "maximiert");
            assert_eq!([SC_SIZE | 2, SC_MAXIMIZE | 2, SC_MOVE | 2].map(|c| blocked(c, false, false)), [true, true, false], "gewöhnlich: Verschieben geht");
            assert!(!blocked(SC_RESTORE, true, false), "aus der Taskleiste zurück");
            unsafe {
                let h = winit_window("FramejectSizeLockTest");
                let ctx = egui::Context::default();
                let ask = |x: i32, y: i32| SendMessageW(h, WM_NCHITTEST, 0, ((y as u16 as isize) << 16) | x as u16 as isize) as u32;
                let sizes = || {
                    let (mut o, mut c): (RECT, RECT) = (std::mem::zeroed(), std::mem::zeroed());
                    GetWindowRect(h, &mut o);
                    GetClientRect(h, &mut c);
                    ((o.left, o.top, o.right, o.bottom), (c.right, c.bottom))
                };
                for merged in [false, true] {
                    set(h as Hwnd, &ctx, menus_700(1.0, GetDpiForWindow(h)).filter(|_| merged));
                    let before = sizes();
                    let (_, _, right, bottom) = before.0;
                    let edges = || (ask(right - 2, 300), ask(500, bottom - 2));
                    assert_eq!(edges(), (HTRIGHT, HTBOTTOM), "offen, eine Zeile: {merged}");
                    lock_size(h as Hwnd, &ctx, true);
                    assert_eq!(edges(), (HTBORDER, HTBORDER), "gesperrt, eine Zeile: {merged}");
                    assert_eq!(ask(500, 115), HTCAPTION, "Verschieben geht");
                    SendMessageW(h, WM_SYSCOMMAND, SC_MAXIMIZE as usize, 0);
                    assert_eq!((IsZoomed(h), sizes()), (0, before));
                    let has_box = || GetWindowLongW(h, GWL_STYLE) as u32 & WS_MAXIMIZEBOX != 0;
                    assert!(!has_box(), "sonst dockt Windows am Rand an");
                    // Maximiert (nur der Stil, das Fenster bleibt unsichtbar) braucht es ihn für die Taskleiste
                    let style = GetWindowLongW(h, GWL_STYLE);
                    SetWindowLongW(h, GWL_STYLE, style | WS_MAXIMIZE as i32);
                    lock_size(h as Hwnd, &ctx, true);
                    assert!(has_box(), "maximiert");
                    SetWindowLongW(h, GWL_STYLE, style);
                    lock_size(h as Hwnd, &ctx, true);
                    lock_size(h as Hwnd, &ctx, false);
                    assert_eq!((edges(), has_box()), ((HTRIGHT, HTBOTTOM), true), "wieder offen");
                }
                DestroyWindow(h);
            }
        }

        #[test]
        fn window_switches_without_moving() {
            use windows_sys::Win32::UI::WindowsAndMessaging::*;
            // Eigene Klasse: STATIC und Co. beantworten die Frage nach der Maus selbst
            let class: Vec<u16> = "FramejectTitlebarTest\0".encode_utf16().collect();
            unsafe {
                let mut wc: WNDCLASSW = std::mem::zeroed();
                wc.lpfnWndProc = Some(DefWindowProcW);
                wc.lpszClassName = class.as_ptr();
                RegisterClassW(&wc);
                let h = CreateWindowExW(0, class.as_ptr(), std::ptr::null(), WS_OVERLAPPEDWINDOW, 100, 100, 900, 600, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
                assert!(!h.is_null());
                let measure = || {
                    let (mut o, mut c): (RECT, RECT) = (std::mem::zeroed(), std::mem::zeroed());
                    GetWindowRect(h, &mut o);
                    GetClientRect(h, &mut c);
                    ((o.left, o.top, o.right, o.bottom), (c.right, c.bottom))
                };
                let ctx = egui::Context::default();
                let layout = || Layout::new(Rect::from_min_size(pos2(0.0, 0.0), vec2(880.0, 30.0)), 700.0, &[], 1.0, 96);
                let before = measure();
                set(h as Hwnd, &ctx, Some(layout()));
                let merged = measure();
                assert_eq!(merged.0, before.0, "Platz und Größe bleiben");
                assert_eq!(merged.1 .0, before.1 .0, "Breite bleibt");
                assert!(merged.1 .1 > before.1 .1 + 20, "Titelleiste gehört zum Bild: {merged:?} {before:?}");
                // Bildschirmpunkt in der freien Fläche und auf Schließen
                let ask = |x: i32, y: i32| {
                    let mut p = POINT { x, y };
                    windows_sys::Win32::Graphics::Gdi::ClientToScreen(h, &mut p);
                    SendMessageW(h, WM_NCHITTEST, 0, ((p.y as u16 as isize) << 16) | p.x as u16 as isize) as u32
                };
                assert_eq!((ask(400, 15), ask(870, 15), ask(800, 15)), (HTCAPTION, HTCLOSE, HTMAXBUTTON));
                // Drücken und auf demselben Knopf loslassen
                SendMessageW(h, WM_NCLBUTTONDOWN, HTMAXBUTTON as usize, 0);
                assert_eq!(look().2, Some(Part::Maximize));
                SendMessageW(h, WM_NCLBUTTONUP, HTCLOSE as usize, 0);
                assert_eq!(look().2, None);
                let mut m: MSG = std::mem::zeroed();
                assert_eq!(PeekMessageW(&mut m, h, WM_SYSCOMMAND, WM_SYSCOMMAND, PM_REMOVE), 0, "woanders losgelassen: nichts");
                SendMessageW(h, WM_NCLBUTTONDOWN, HTMAXBUTTON as usize, 0);
                SendMessageW(h, WM_NCLBUTTONUP, HTMAXBUTTON as usize, 0);
                assert!(PeekMessageW(&mut m, h, WM_SYSCOMMAND, WM_SYSCOMMAND, PM_REMOVE) != 0 && m.wParam == SC_MAXIMIZE as usize);
                set(h as Hwnd, &ctx, None);
                assert_eq!(measure(), before, "zurück wie vorher");
                // Schmaler als die Menüs: das Fenster wächst mit und lässt sich nicht kleiner ziehen
                let narrow = |w: i32| SetWindowPos(h, std::ptr::null_mut(), 0, 0, w, 600, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
                narrow(500);
                set(h as Hwnd, &ctx, Some(layout()));
                assert_eq!(measure().1 .0, 700);
                narrow(500);
                assert_eq!(measure().1 .0, 700);
                set(h as Hwnd, &ctx, None);
                narrow(500);
                assert!(measure().1 .0 < 500);
                // Stark vergrößerte Oberfläche: nie breiter als der Bildschirm
                set(h as Hwnd, &ctx, Some(Layout::new(Rect::from_min_size(pos2(0.0, 0.0), vec2(880.0, 30.0)), 90000.0, &[], 1.0, 96)));
                let r = measure().0;
                assert_eq!(r.2 - r.0, crate::placement::monitor_of(h as Hwnd).unwrap().work.w);
                set(h as Hwnd, &ctx, None);
                DestroyWindow(h);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Menüs und rechter Rand landen in den Zonen, sonst zöge ein Klick darauf das Fenster.
    #[test]
    fn menus_and_right_side_are_operable() {
        let ctx = egui::Context::default();
        let mut bar = TitleBar::new(0, egui::IconData::default());
        let mut frame = |merged: bool| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 600.0))), ..Default::default() };
            let mut right = None;
            ctx.run_ui(input, |ui| {
                bar.show(ui, merged, "Titel", |ui| { ui.menu_button("Datei", |_| {}); ui.menu_button("Hilfe", |_| {}); }, |ui| {
                    right = Some(ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label("rechts")).inner.rect);
                    right
                });
            })
            .textures_delta
            .clear();
            (bar.zones.clone(), right)
        };
        frame(true);
        let (z, right) = frame(true);
        let z = z.expect("Zonen");
        assert_eq!((z.bar.min, z.bar.width()), (Pos2::ZERO, 1000.0));
        assert!((HEIGHT - 1.0..=HEIGHT).contains(&z.bar.height()), "{z:?}");
        assert!(z.widgets[0].left() == ICON && z.widgets[0].right() == z.menus_end && z.menus_end > 80.0 && z.menus_end < 300.0, "{z:?}");
        assert_eq!(z.widgets.get(1), right.as_ref());
        assert!(right.unwrap().right() <= 1000.0 - 3.0 * BUTTON, "neben den Knöpfen: {right:?}");
        assert!(frame(false).0.is_none(), "gewöhnliche Titelleiste");
    }

    #[test]
    fn title_place() {
        let bar = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 30.0));
        assert_eq!(title_span(bar, 300.0, 860.0, 100.0), Some((450.0, 550.0)), "mittig im Fenster");
        assert_eq!(title_span(bar, 500.0, 860.0, 100.0), Some((512.0, 612.0)), "neben die Menüs geschoben");
        assert_eq!(title_span(bar, 700.0, 860.0, 300.0), Some((712.0, 848.0)), "gekürzt");
        assert_eq!(title_span(bar, 800.0, 860.0, 300.0), None, "kein Platz");
        assert_eq!(title_span(bar, 900.0, 860.0, 50.0), None);
    }
}
