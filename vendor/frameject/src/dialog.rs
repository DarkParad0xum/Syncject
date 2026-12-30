//! Dialoge: Rahmen mit Kopfleiste, Knopfzeilen, Meldung und Rückfrage. Das oberste Dialogfenster bekommt
//! Esc und Strg+S, [`block_behind`] sperrt das Hauptfenster dahinter.

use crate::i18n::t;
use crate::icon::Icon;
use crate::look::Art;
use crate::theme::Palette;
use crate::ui::{icon_button, icon_button_width, why};
use egui::{vec2, Align, Color32, Layout, Rect, Response, RichText, Sense, Stroke, Ui};

/// Fenster für einen Dialog, in der Mitte und in der Größe veränderbar. `open` wird bei X false.
pub fn dialog_window(ctx: &egui::Context, id: &str, icon: impl Icon, title: &str, size: egui::Vec2, open: &mut bool, add: impl FnOnce(&mut Ui)) {
    let screen = ctx.content_rect();
    let pos = screen.center() - size / 2.0;
    let win = egui::Window::new(title)
        .id(egui::Id::unique(id))
        .collapsible(false)
        .resizable(true)
        .default_size(size)
        .default_pos(pos)
        .min_width(size.x.min(320.0));
    titled(ctx, win, icon, title, Some(open), |ui| {
        ui.set_min_size(size - vec2(16.0, 40.0));
        add(ui);
    });
}

/// Das oberste Dialogfenster: zuletzt gezeichnet, im laufenden und im vorigen Bild.
#[derive(Clone, Copy, Default)]
struct TopDialog {
    frame: u64,
    now: Option<egui::LayerId>,
    before: Option<egui::LayerId>,
    /// Gezeichnete Dialoge insgesamt, damit ein innen gezeichneter vor dem äußeren bleibt
    count: u64,
}

fn top_state(ctx: &egui::Context) -> TopDialog {
    let frame = ctx.cumulative_frame_nr();
    let st: TopDialog = ctx.data(|d| d.get_temp(egui::Id::unique("top_dialog"))).unwrap_or_default();
    if st.frame == frame {
        return st;
    }
    TopDialog { frame, now: None, before: st.now.filter(|_| st.frame + 1 == frame), count: st.count }
}

/// Für ein Programm mit einem eigenen Dialogfenster statt [`titled`]: Fenster `layer` ist gezeichnet, `count`
/// ist der Stand von [`dialog_count`] vor seinem Inhalt. Damit gelten Esc und Strg+S dem obersten.
pub fn note_dialog(ctx: &egui::Context, layer: egui::LayerId, count: u64) {
    let mut st = top_state(ctx);
    if st.count == count || st.now.is_none() {
        st.now = Some(layer);
    }
    st.count += 1;
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("top_dialog"), st));
}

/// Gezeichnete Dialoge insgesamt, siehe [`note_dialog`].
pub fn dialog_count(ctx: &egui::Context) -> u64 {
    top_state(ctx).count
}

/// Liegt über diesem Dialogfenster kein anderes? Nur dann gelten Esc und Strg+S ihm.
pub(crate) fn on_top(ctx: &egui::Context, layer: egui::LayerId) -> bool {
    top_state(ctx).before == Some(layer)
}

/// Esc für das oberste Dialogfenster. `popup`: vor seinem Inhalt war eine Liste oder ein Menü offen,
/// dann schließt Esc nur das.
pub fn escape_closes(ctx: &egui::Context, layer: egui::LayerId, popup: bool) -> bool {
    !popup && on_top(ctx, layer) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
}

/// Hauptfenster hinter dem obersten Dialog sperren: Tasten und Fokus über die modale Ebene von egui,
/// Mausklicks über eine Fläche. Die liegt auf der Ebene des Hauptfensters, auf der von Dialogen
/// schnitte sie eingebettete Fenster aus.
pub fn block_behind(ctx: &egui::Context) {
    let Some(layer) = top_state(ctx).now else { return };
    ctx.memory_mut(|m| m.set_modal_layer(layer));
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::unique("dialog_block")).order(egui::Order::Background).fixed_pos(screen.min).show(ctx, |ui| {
        ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
    });
}

/// Höhe der Kopfleiste von Dialogen, wie die Windows-Titelleiste.
pub const CAPTION_H: f32 = 30.0;

/// Farben der Windows-Titelleiste: Akzentfarbe, wenn "Akzentfarbe auf Titelleisten" an ist
/// (HKCU\Software\Microsoft\Windows\DWM ColorPrevalence/AccentColor), sonst hell oder dunkel.
/// Mit einem Theme kommt der Kopf aus ihm.
pub fn caption_colors(pal: &Palette) -> (Color32, Color32) {
    if pal.look.is_some() {
        return (pal.strip, pal.text);
    }
    let dark = pal.dark;
    #[cfg(not(windows))]
    let accent = None;
    #[cfg(windows)]
    static ACCENT: std::sync::OnceLock<Option<Color32>> = std::sync::OnceLock::new();
    #[cfg(windows)]
    let accent = *ACCENT.get_or_init(|| {
        let key = "Software\\Microsoft\\Windows\\DWM";
        if crate::winutil::reg_read_dword(key, "ColorPrevalence") != Some(1) {
            return None;
        }
        // AccentColor ist ABGR
        crate::winutil::reg_read_dword(key, "AccentColor").map(|v| Color32::from_rgb((v & 0xff) as u8, ((v >> 8) & 0xff) as u8, ((v >> 16) & 0xff) as u8))
    });
    let bg = accent.unwrap_or(if dark { Color32::from_rgb(0x20, 0x20, 0x20) } else { Color32::WHITE });
    let lum = 0.299 * bg.r() as f32 + 0.587 * bg.g() as f32 + 0.114 * bg.b() as f32;
    (bg, if lum < 140.0 { Color32::WHITE } else { Color32::BLACK })
}

/// Helle Schrift, also dunkler Grund: dann die Symbole für dunkle Flächen.
pub fn bright(fg: Color32) -> bool {
    fg.r() as u32 + fg.g() as u32 + fg.b() as u32 > 384
}

/// Was an der Kopfleiste passiert ist.
pub struct Caption {
    pub close: bool,
    /// So weit wurde gezogen
    pub moved: egui::Vec2,
}

/// Kopfleiste eines Dialogs in `head`, je nach Aussehen mit Verlauf: Symbol und Titel links, mit `closable` das
/// Kreuz rechts. `round`: Rundung oben wie beim Fenster darunter. Für Programme mit eigenen Dialogfenstern, sonst
/// [`titled`].
pub fn caption(ui: &mut Ui, id: egui::Id, head: Rect, round: u8, icon: Option<&dyn Icon>, title: &str, closable: bool) -> Caption {
    let pal = crate::theme::current(ui.ctx());
    let (bg, fg) = caption_colors(&pal);
    let p = ui.painter().clone();
    p.add(crate::theme::bar_rounded(head, round, bg, &pal));
    let mut left = 8.0;
    if let Some(icon) = icon {
        icon.paint(&p, Rect::from_min_size(egui::pos2(head.left() + 9.0, head.center().y - 8.0), vec2(16.0, 16.0)), bright(fg), true);
        left = 34.0;
    }
    let font = egui::FontId::proportional(12.0);
    let text_w = (head.width() - left - if closable { 50.0 } else { 8.0 }).max(10.0);
    let galley = ui.fonts_mut(|f| {
        let mut job = egui::text::LayoutJob::simple_singleline(title.to_string(), font.clone(), fg);
        job.wrap = egui::text::TextWrapping::truncate_at_width(text_w);
        f.layout_job(job)
    });
    p.galley(egui::pos2(head.left() + left, head.center().y - galley.size().y / 2.0), galley, fg);
    // Ziehen an der Kopfleiste (ohne den Schließen-Knopf) verschiebt das Fenster
    let grip = Rect::from_min_max(head.min, egui::pos2(head.right() - if closable { 46.0 } else { 0.0 }, head.bottom()));
    let drag = ui.interact(grip, id.with("caption_drag"), Sense::drag());
    let moved = if drag.dragged() { drag.drag_delta() } else { egui::Vec2::ZERO };
    let mut close = false;
    if closable {
        let r = Rect::from_min_max(egui::pos2(head.right() - 46.0, head.top()), head.max);
        let resp = ui.interact(r, id.with("caption_close"), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Schließen", "Close")));
        let x_col = if resp.hovered() {
            p.rect_filled(r, egui::CornerRadius { ne: round, ..Default::default() }, Color32::from_rgb(0xc4, 0x2b, 0x1c));
            Color32::WHITE
        } else {
            fg
        };
        let c = r.center();
        let st = Stroke::new(1.0, x_col);
        p.line_segment([c + vec2(-5.0, -5.0), c + vec2(5.0, 5.0)], st);
        p.line_segment([c + vec2(-5.0, 5.0), c + vec2(5.0, -5.0)], st);
        close = resp.clicked();
    }
    Caption { close, moved }
}

/// Dialogfenster mit Kopfleiste wie die Windows-Titelleiste: Symbol (`icon`, dasselbe wie im Menü
/// oder Knopf, der den Dialog öffnet) und Titel links, Schließen rechts, volle Fensterbreite. `win` bringt Größe und Lage mit; `open` steuert Sichtbarkeit und
/// den Schließen-Knopf (ohne `open` kein Knopf). Verschieben nur über die Kopfleiste wie bei
/// Windows: ein Ziehen im Fenster selbst (etwa ein Klick mit leichter Mausbewegung) bewegt es nicht.
/// Esc wirkt im obersten Dialog wie der Schließen-Knopf, ohne ihn gar nicht.
pub fn titled<R>(ctx: &egui::Context, win: egui::Window<'_>, icon: impl Icon, title: &str, mut open: Option<&mut bool>, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    if open.as_deref() == Some(&false) {
        return None;
    }
    let style = ctx.global_style();
    let spacing = style.spacing.item_spacing;
    let margin = style.spacing.window_margin;
    let frame = egui::Frame::window(&style).inner_margin(egui::Margin::ZERO);
    let mut close = false;
    let mut moved = egui::Vec2::ZERO;
    let popup = egui::Popup::is_any_open(ctx);
    let count = dialog_count(ctx);
    let out = win.title_bar(false).collapsible(false).movable(false).frame(frame).show(ctx, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let top = ui.cursor().min;
        ui.add_space(CAPTION_H);
        let inner = egui::Frame::new()
            .inner_margin(margin)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = spacing;
                add(ui)
            })
            .inner;
        // Kopfleiste erst jetzt: das Fenster richtet sich nach dem Inhalt, auch ein veränderbares, und
        // dessen Breite steht erst hier fest. Der verfügbare Platz ist größer, damit ragte sie über
        // den Rahmen
        let w = ui.min_rect().width();
        let head = Rect::from_min_size(top, vec2(w, CAPTION_H));
        let id = ui.scope_id();
        let hit = caption(ui, id, head, style.visuals.window_corner_radius.nw, Some(&icon), title, open.is_some());
        (moved, close) = (hit.moved, hit.close);
        inner
    });
    if let Some(r) = &out {
        let layer = r.response.layer_id;
        close |= open.is_some() && escape_closes(ctx, layer, popup);
        note_dialog(ctx, layer, count);
    }
    // Erst nach dem Zeichnen: das Fenster legt seinen Zustand am Ende von `show` selbst ab
    if moved != egui::Vec2::ZERO {
        if let Some(r) = &out {
            let layer = r.response.layer_id;
            if let Some(mut st) = egui::AreaState::load(ctx, layer.id) {
                st.set_left_top_pos(st.left_top_pos() + moved);
                ctx.memory_mut(|m| m.areas_mut().set_state(layer, st));
                ctx.request_repaint();
            }
        }
    }
    if close {
        if let Some(o) = open.as_deref_mut() {
            *o = false;
        }
    }
    out.and_then(|r| r.inner)
}

/// Unterer Bereich eines Dialogs: Inhalte rechtsbündig.
pub fn footer_right(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.with_layout(Layout::right_to_left(Align::Center), add);
}

/// Wie `footer_right`, aber genau eine Knopfzeile hoch. Nötig in Fenstern mit Auto-Größe und in
/// Spalten, sonst nimmt die Zeile die ganze freie Höhe und die Knöpfe rutschen in deren Mitte.
pub fn footer_row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 24.0), Layout::right_to_left(Align::Center), add).inner
}

/// Abschlussknöpfe eines Dialogs als Gruppe, von links nach rechts in der Reihenfolge der Liste:
/// Hauptaktion zuerst, Abbrechen (Schließen, Später, Nein) zuletzt, also ganz rechts. Gedacht für
/// eine Zeile von rechts nach links (`footer_right`): die Gruppe belegt den rechten Rand, was danach
/// kommt, steht links davon. Innen läuft sie von links nach rechts, so bleibt auch die
/// Tab-Reihenfolge Hauptaktion vor Abbrechen. Antworten in der Reihenfolge der Liste.
pub fn button_group(ui: &mut Ui, buttons: &[(&dyn Icon, &str, bool)]) -> Vec<Response> {
    let gap = ui.spacing().item_spacing.x;
    let w = buttons.iter().map(|b| icon_button_width(ui, b.1, 84.0).0).sum::<f32>() + gap * buttons.len().saturating_sub(1) as f32;
    ui.allocate_ui_with_layout(vec2(w, 22.0), Layout::left_to_right(Align::Center), |ui| {
        buttons.iter().map(|&(icon, text, enabled)| icon_button(ui, icon, text, enabled)).collect()
    })
    .inner
}

/// Wie `main_and_cancel`, ausgegraut mit Grund: `reason` `None` heißt, die Hauptaktion geht.
pub fn main_or_why(ui: &mut Ui, text: &str, reason: Option<&str>, cancel: &str) -> (Response, Response) {
    let (main, c) = main_and_cancel(ui, text, reason.is_none(), cancel);
    (why(main, reason), c)
}

/// Häufigster Fall von `button_group`: Hauptaktion mit Haken, rechts daneben Abbrechen mit rotem X.
/// Rückgabe (Hauptaktion, Abbrechen).
pub fn main_and_cancel(ui: &mut Ui, text: &str, enabled: bool, cancel: &str) -> (Response, Response) {
    let mut r = button_group(ui, &[(&Art::Check, text, enabled), (&Art::Cancel, cancel, true)]).into_iter();
    let main = r.next().expect("zwei Knöpfe");
    (main, r.next().expect("zwei Knöpfe"))
}

/// Antwort auf eine [`Message`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Answer {
    /// "OK" oder "Ja"
    Yes,
    /// "Nein", Schließen-Knopf oder Esc
    No,
}

/// Meldung mit "OK" oder Rückfrage mit "Ja" und "Nein".
pub struct Message {
    title: String,
    text: String,
    icon: Box<dyn Icon>,
    ask: bool,
}

impl Message {
    pub fn info(title: impl Into<String>, text: impl Into<String>) -> Message {
        Message { title: title.into(), text: text.into(), icon: Box::new(Art::Info), ask: false }
    }

    pub fn error(title: impl Into<String>, text: impl Into<String>) -> Message {
        Message { icon: Box::new(Art::Error), ..Message::info(title, text) }
    }

    /// Rückfrage: "Ja" und "Nein".
    pub fn ask(title: impl Into<String>, text: impl Into<String>) -> Message {
        Message { icon: Box::new(Art::Help), ask: true, ..Message::info(title, text) }
    }

    pub fn icon(self, icon: impl Icon + 'static) -> Message {
        Message { icon: Box::new(icon), ..self }
    }

    /// Je Bild einmal, solange sie offen ist. `Some`: beantwortet, dann nicht mehr zeigen.
    pub fn show(&self, ctx: &egui::Context) -> Option<Answer> {
        let mut answer = None;
        let mut open = true;
        let pal = crate::theme::current(ctx);
        let win = egui::Window::new(self.title.as_str())
            .id(egui::Id::unique(("frameject_message", self.title.as_str(), self.text.as_str())))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .min_width(340.0);
        titled(ctx, win, &*self.icon, &self.title, Some(&mut open), |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                self.icon.paint(ui.painter(), r, pal.dark, true);
                ui.vertical(|ui| {
                    ui.label(RichText::new(self.title.as_str()).size(15.0).color(pal.label_blue));
                    ui.add_space(4.0);
                    ui.label(self.text.as_str());
                });
            });
            ui.add_space(10.0);
            ui.separator();
            footer_row(ui, |ui| {
                if self.ask {
                    let (yes, no) = main_and_cancel(ui, t("Ja", "Yes"), true, t("Nein", "No"));
                    if no.clicked() {
                        answer = Some(Answer::No);
                    }
                    if yes.clicked() {
                        answer = Some(Answer::Yes);
                    }
                } else if icon_button(ui, Art::Check, "OK", true).clicked() {
                    answer = Some(Answer::Yes);
                }
            });
        });
        answer.or((!open).then_some(Answer::No))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Die Kopfleiste ist genau so breit wie das Fenster, auch wenn der Inhalt schmaler ist als der
    /// verfügbare Platz (Anmeldedialog: sie ragte rechts über den Rahmen hinaus).
    #[test]
    fn caption_as_wide_as_window() {
        caption_fits(false);
        caption_fits(true);
    }

    fn caption_fits(resizable: bool) {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("dlg_test");
        let mut out = None;
        for _ in 0..5 {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(340.0, 300.0))), ..Default::default() };
            let mut o = ctx.run_ui(input, |ui| {
                let win = egui::Window::new("Test").id(id).resizable(resizable).default_width(300.0).min_width(240.0);
                titled(ui.ctx(), win, Art::Info, "Test", None, |ui| {
                    ui.set_width(250.0);
                    ui.label("Inhalt");
                });
            });
            o.textures_delta.clear();
            out = Some(o);
        }
        let window = ctx.memory(|m| m.area_rect(id)).expect("Fenster");
        let out = out.unwrap();
        let head = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                // nicht über die Farbe: das Fenster blendet noch ein
                egui::Shape::Rect(r) if r.rect.height() == CAPTION_H => Some(r.rect),
                _ => None,
            })
            .expect("Kopfleiste");
        assert!(head.right() <= window.right() + 0.5 && head.right() >= window.right() - 2.0, "veränderbar {resizable}: Kopfleiste {head:?}, Fenster {window:?}");
    }

    /// Esc beantwortet nur die oberste Meldung, und zwar mit Nein.
    #[test]
    fn escape_answers_the_top_message() {
        let ctx = egui::Context::default();
        let (below, top) = (Message::ask("Unten", "?"), Message::ask("Oben", "?"));
        let frame = |esc: bool| {
            let mut input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0))), ..Default::default() };
            if esc {
                input.events.push(egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() });
            }
            let mut got = (None, None);
            ctx.run_ui(input, |ui| got = (below.show(ui.ctx()), top.show(ui.ctx()))).textures_delta.clear();
            got
        };
        for _ in 0..3 {
            assert_eq!(frame(false), (None, None));
        }
        assert_eq!(frame(true), (None, Some(Answer::No)));
    }
}
