//! Bausteine, die egui nicht mitbringt.

use super::{paint_art, Art, Tokens, RADIUS_CONTROL};
use egui::{pos2, vec2, Color32, FontId, Painter, Rect, Response, Sense, Stroke, Ui};

/// Leiste, auf der die Reiter sitzen.
pub fn tab_strip(p: &Painter, bar: Rect, t: &Tokens) {
    p.rect_filled(bar, 0.0, t.strip);
}

/// Reiter mit Symbol am linken Rand von `bar`, `detail` steht blasser hinter dem Titel. `marked` setzt den
/// Strich in der Akzentfarbe. Gibt die Fläche des Reiters zurück, der nächste beginnt rechts davon.
pub fn tab(p: &Painter, bar: Rect, art: Art, title: &str, detail: &str, font: FontId, marked: bool, t: &Tokens) -> Rect {
    let small = FontId::new(font.size - 1.0, egui::FontFamily::Proportional);
    let name = p.layout_no_wrap(title.to_string(), font, t.text);
    let more = p.layout_no_wrap(detail.to_string(), small, t.weak);
    let gap = if detail.is_empty() { 0.0 } else { 9.0 };
    let w = (name.size().x + gap + more.size().x + 46.0).min(bar.width());
    let tab = Rect::from_min_size(bar.min, vec2(w, bar.height()));
    p.rect_filled(tab, 0.0, t.chrome);
    p.line_segment([pos2(tab.right() + 0.5, tab.top()), pos2(tab.right() + 0.5, tab.bottom())], Stroke::new(1.0, t.split));
    if marked {
        mark(p, tab, t);
    }
    let clip = p.with_clip_rect(tab.intersect(p.clip_rect()));
    paint_art(&clip, Rect::from_center_size(pos2(tab.left() + 17.0, tab.center().y), vec2(16.0, 16.0)), art, t.dark, true);
    let x = tab.left() + 32.0;
    let after = x + name.size().x + gap;
    clip.galley(pos2(x, tab.center().y - name.size().y / 2.0), name, t.text);
    clip.galley(pos2(after, tab.center().y - more.size().y / 2.0), more, t.weak);
    tab
}

/// Strich in der Akzentfarbe am oberen Rand des gewählten Reiters.
pub fn mark(p: &Painter, tab: Rect, t: &Tokens) {
    p.rect_filled(Rect::from_min_size(tab.min, vec2(tab.width(), 2.0)), 0.0, t.accent);
}

/// Quadratischer Knopf mit Symbol für Werkzeugleisten, 28 Pixel sind der Normalfall.
pub fn tool_button(ui: &Ui, r: Rect, id: egui::Id, art: Art, enabled: bool, toggled: bool, t: &Tokens) -> Response {
    let resp = ui.interact(r, id, if enabled { Sense::click() } else { Sense::hover() });
    let fill = if toggled || (enabled && resp.is_pointer_button_down_on()) {
        t.control_pressed
    } else if enabled && resp.hovered() {
        t.control_hover
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(r, RADIUS_CONTROL, fill);
    }
    let edge = (r.height() * 0.15).round();
    paint_art(ui.painter(), r.shrink(edge), art, t.dark, enabled);
    resp
}

/// Trennstrich zwischen Knopfgruppen, 11 Pixel breit ab `x`.
pub fn tool_sep(p: &Painter, x: &mut f32, bar: Rect, t: &Tokens) {
    p.line_segment([pos2(*x + 3.5, bar.top() + 8.0), pos2(*x + 3.5, bar.bottom() - 8.0)], Stroke::new(1.0, t.border));
    *x += 11.0;
}
