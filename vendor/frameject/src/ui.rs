//! Bausteine, die in jedem Programm gleich aussehen sollen: Schaltflächen mit Symbol, Gruppenrahmen,
//! Reiter, Kennwortfeld, Auswahlfeld.

use crate::i18n::{t, tf};
use crate::icon::Icon;
use egui::{vec2, Color32, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui};

/// Schaltfläche mit gezeichnetem Symbol links, mindestens 84 breit.
pub fn icon_button(ui: &mut Ui, icon: impl Icon, text: &str, enabled: bool) -> Response {
    icon_button_w(ui, icon, text, enabled, 84.0)
}

/// Breite, die `icon_button_w` für diesen Text belegt.
pub(crate) fn icon_button_width(ui: &Ui, text: &str, min_w: f32) -> (f32, f32) {
    let galley_w = ui.painter().layout_no_wrap(text.to_string(), egui::TextStyle::Button.resolve(ui.style()), Color32::BLACK).size().x;
    ((galley_w + 34.0).max(min_w), galley_w)
}

pub fn icon_button_w(ui: &mut Ui, icon: impl Icon, text: &str, enabled: bool, min_w: f32) -> Response {
    icon_button_sized(ui, icon, text, enabled, vec2(min_w, 22.0))
}

/// Wie `icon_button_w`, mit eigener Höhe.
pub fn icon_button_sized(ui: &mut Ui, icon: impl Icon, text: &str, enabled: bool, min: egui::Vec2) -> Response {
    // Auch ausgegraut, wenn der ganze Bereich gesperrt ist (`add_enabled_ui`)
    let enabled = enabled && ui.is_enabled();
    let (w, galley_w) = icon_button_width(ui, text, min.x);
    let (rect, mut resp) = ui.allocate_exact_size(vec2(w, min.y), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    // Strg+S im obersten Dialog drückt "Speichern"
    if enabled && text == t("Speichern", "Save") && crate::dialog::on_top(ui.ctx(), ui.layer_id()) && ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::S)) {
        resp.flags.insert(egui::response::Flags::FAKE_PRIMARY_CLICKED);
    }
    if ui.is_rect_visible(rect) {
        let vis = if enabled { ui.style().interact(&resp) } else { &ui.visuals().widgets.noninteractive };
        let fill = if enabled { vis.weak_bg_fill } else { ui.visuals().widgets.inactive.weak_bg_fill };
        ui.painter().rect(rect, 2.0, fill, if enabled { vis.bg_stroke } else { Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color) }, StrokeKind::Inside);
        let ir = Rect::from_min_size(rect.min + vec2(5.0, (min.y - 16.0) / 2.0), vec2(16.0, 16.0));
        icon.paint(ui.painter(), ir, ui.visuals().dark_mode, enabled);
        let col = if enabled { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
        ui.painter().text(egui::pos2(rect.left() + 26.0 + (w - 26.0 - galley_w) / 2.0 - 2.0, rect.center().y), egui::Align2::LEFT_CENTER, text, egui::TextStyle::Button.resolve(ui.style()), col);
    }
    if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp }
}

/// Leiste über die ganze Breite (`Panel::top` oder `bottom`) in der Farbe `fill`, je nach Aussehen mit
/// Verlauf ([`crate::theme::bar`]).
pub fn bar<R>(ui: &mut Ui, panel: egui::Panel, fill: Color32, margin: egui::Margin, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    let pal = crate::theme::current(ui.ctx());
    // Die Höhe steht erst nach dem Inhalt fest: Platz für den Grund freihalten
    let back = ui.painter().add(egui::Shape::Noop);
    let out = panel.show_separator_line(!pal.gloss).frame(egui::Frame::new().inner_margin(margin)).show(ui, add);
    ui.painter().set(back, crate::theme::bar(out.response.rect, fill, &pal));
    out
}

/// Kleine flache Werkzeugleisten-Schaltfläche (Symbol + Text, ohne Rahmen bis Hover).
pub fn tool_button(ui: &mut Ui, icon: impl Icon, text: &str, checked: bool) -> Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley_w = if text.is_empty() { 0.0 } else { ui.painter().layout_no_wrap(text.to_string(), font.clone(), Color32::BLACK).size().x };
    let w = 22.0 + galley_w + if text.is_empty() { 0.0 } else { 4.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 22.0), Sense::click());
    let enabled = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, checked, text));
    if ui.is_rect_visible(rect) {
        if resp.hovered() || checked {
            let p = ui.visuals();
            ui.painter().rect(rect, 1.0, p.widgets.hovered.weak_bg_fill, Stroke::new(1.0, p.selection.bg_fill.gamma_multiply(0.7)), StrokeKind::Inside);
        }
        icon.paint(ui.painter(), Rect::from_min_size(rect.min + vec2(3.0, 3.0), vec2(16.0, 16.0)), ui.visuals().dark_mode, enabled);
        if !text.is_empty() {
            let col = if enabled { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
            ui.painter().text(egui::pos2(rect.left() + 22.0, rect.center().y), egui::Align2::LEFT_CENTER, text, font, col);
        }
    }
    resp
}

/// Schmaler Pfeil rechts an einem `tool_button`, der weitere Möglichkeiten aufklappt. `name` für
/// Bildschirmleser.
pub fn tool_arrow(ui: &mut Ui, name: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(14.0, 22.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    if resp.hovered() {
        let v = ui.visuals();
        ui.painter().rect(rect, 1.0, v.widgets.hovered.weak_bg_fill, Stroke::new(1.0, v.selection.bg_fill.gamma_multiply(0.7)), StrokeKind::Inside);
    }
    crate::look::chevron(ui.painter(), rect.center(), ui.visuals().text_color(), ui.is_enabled());
    resp
}

/// Gruppenrahmen: dünne Linie, Titel oben links in der Linie.
pub fn group_box<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let stroke_col = ui.visuals().widgets.noninteractive.bg_stroke.color;
    let top = ui.cursor().top();
    ui.add_space(8.0);
    // Unter der Überschrift Luft: sie ist höher als die Linie, in der sie sitzt, und stieß sonst an
    // die erste Zeile. Einzelne Kästen brauchen dafür keinen eigenen Abstand
    let head = if title.is_empty() { 6 } else { 11 };
    let inner = egui::Frame::new().inner_margin(egui::Margin { left: 6, right: 6, top: head, bottom: 6 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    });
    let r = inner.response.rect;
    let r = Rect::from_min_max(egui::pos2(r.left(), top + 7.0), r.max);
    let painter = ui.painter();
    painter.rect_stroke(r, 2.0, Stroke::new(1.0, stroke_col), StrokeKind::Inside);
    if !title.is_empty() {
        let font = egui::TextStyle::Body.resolve(ui.style());
        let galley = painter.layout_no_wrap(title.to_string(), font, ui.visuals().text_color());
        let tr = Rect::from_min_size(egui::pos2(r.left() + 7.0, top), galley.size() + vec2(4.0, 0.0));
        painter.rect_filled(tr, 0.0, ui.visuals().panel_fill);
        painter.galley(egui::pos2(tr.left() + 2.0, top), galley, ui.visuals().text_color());
    }
    ui.add_space(2.0);
    inner.inner
}

/// Fläche eines Reiters in Dialogen. Mit einem Theme trägt der gewählte den Strich in der Akzentfarbe.
pub fn tab_face(ui: &Ui, r: Rect, radius: egui::CornerRadius, active: bool, hovered: bool) {
    let v = ui.visuals();
    let look = crate::theme::current(ui.ctx());
    let fill = match look.tokens() {
        _ if active => v.panel_fill,
        _ if hovered => v.widgets.hovered.weak_bg_fill,
        Some(t) => t.strip,
        None => v.faint_bg_color,
    };
    ui.painter().rect(r, radius, fill, Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color), StrokeKind::Inside);
    if let (true, Some(t)) = (active, look.tokens()) {
        crate::look::mark(ui.painter(), r, t);
    }
}

/// Kennwortfeld mit Auge rechts im Feld: ein Klick zeigt den Inhalt, noch einer verbirgt ihn.
/// War es ein Bild lang nicht zu sehen oder gesperrt (Dialog zu, anderer Reiter, anderer Eintrag),
/// ist es wieder verborgen. Gesperrt bleibt es verborgen und ohne Auge. Gibt die Antwort des Textfelds zurück (Fokus, Enter).
pub fn password_edit(ui: &mut Ui, value: &mut String, width: f32, enabled: bool, hint: Option<&str>) -> Response {
    let enabled = enabled && ui.is_enabled();
    let id = ui.next_auto_id();
    let eye_id = id.with("eye");
    let frame = ui.ctx().cumulative_frame_nr();
    let shown = enabled && ui.data(|d| d.get_temp::<u64>(eye_id)).is_some_and(|last| last + 1 >= frame);
    if shown {
        ui.data_mut(|d| d.insert_temp(eye_id, frame));
    }
    let mut edit = egui::TextEdit::singleline(value).id(id).password(!shown).desired_width(width).margin(egui::Margin { left: 4, right: 22, top: 2, bottom: 2 });
    if let Some(h) = hint {
        edit = edit.hint_text(h);
    }
    let r = ui.add_enabled(enabled, edit);
    if enabled {
        let er = Rect::from_center_size(egui::pos2(r.rect.right() - 11.0, r.rect.center().y), vec2(16.0, 14.0));
        let label = if shown { t("Kennwort verbergen", "Hide password") } else { t("Kennwort anzeigen", "Show password") };
        let resp = ui.interact(er, eye_id.with("btn"), Sense::click()).on_hover_text(label).on_hover_cursor(egui::CursorIcon::PointingHand);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        let col = if resp.hovered() { ui.visuals().strong_text_color() } else { ui.visuals().weak_text_color() };
        paint_eye(ui.painter(), er, col, shown);
        if resp.clicked() {
            if shown {
                ui.data_mut(|d| d.remove::<u64>(eye_id));
            } else {
                ui.data_mut(|d| d.insert_temp(eye_id, frame));
            }
        }
    }
    r
}

/// Eine selbst gezeichnete Listenzeile für Bildschirmleser benennen, samt Auswahl.
pub fn name_option(resp: &Response, enabled: bool, selected: bool, label: &str) {
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, enabled, selected, label));
}

/// Dasselbe für eine Schaltfläche, die nur aus einem Zeichen besteht.
pub fn name_button(resp: &Response, label: &str) {
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
}

/// Zustand als Form, nicht nur als Farbe: Rot und Grün sind für viele nicht zu unterscheiden.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mark {
    /// gefüllter Kreis: läuft, verbunden, erreichbar
    On,
    /// Ring mit Punkt: im Übergang (Aufbau, angehalten)
    Half,
    /// leerer Ring: aus, getrennt, nicht geprüft
    Off,
    /// Kreuz: Fehler, nicht erreichbar
    Bad,
}

pub fn paint_mark(p: &egui::Painter, c: egui::Pos2, r: f32, mark: Mark, col: Color32) {
    let line = Stroke::new((r * 0.4).clamp(1.2, 1.8), col);
    let ring = |p: &egui::Painter| p.circle_stroke(c, r - line.width / 2.0, line);
    match mark {
        Mark::On => {
            p.circle_filled(c, r, col);
        }
        Mark::Half => {
            ring(p);
            p.circle_filled(c, r * 0.4, col);
        }
        Mark::Off => {
            ring(p);
        }
        Mark::Bad => {
            let d = r * 0.85;
            p.line_segment([c - vec2(d, d), c + vec2(d, d)], line);
            p.line_segment([c + vec2(-d, d), c + vec2(d, -d)], line);
        }
    }
}

/// Auge als Linienzeichnung; `crossed` = Inhalt sichtbar (Klick verbirgt), dann durchgestrichen.
fn paint_eye(p: &egui::Painter, r: Rect, col: Color32, crossed: bool) {
    let c = r.center();
    let (w, h) = (r.width() * 0.45, r.height() * 0.32);
    let st = Stroke::new(1.2, col);
    let upper: Vec<egui::Pos2> = (0..=12).map(|i| { let a = std::f32::consts::PI * i as f32 / 12.0; egui::pos2(c.x - w * a.cos(), c.y - h * a.sin()) }).collect();
    let lower: Vec<egui::Pos2> = (0..=12).map(|i| { let a = std::f32::consts::PI * i as f32 / 12.0; egui::pos2(c.x - w * a.cos(), c.y + h * a.sin()) }).collect();
    p.add(egui::Shape::line(upper, st));
    p.add(egui::Shape::line(lower, st));
    p.circle_filled(c, h * 0.75, col);
    if crossed {
        p.line_segment([egui::pos2(c.x - w, c.y + h * 1.4), egui::pos2(c.x + w, c.y - h * 1.4)], Stroke::new(1.4, col));
    }
}

/// ComboBox über eine feste Liste; gibt true zurück, wenn sich die Auswahl geändert hat.
pub fn combo<T: PartialEq + Clone>(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, width: f32, value: &mut T, options: &[(T, String)]) -> bool {
    let current = options.iter().find(|(v, _)| v == value).map(|(_, l)| l.clone()).unwrap_or_default();
    let mut changed = false;
    // Einzeilig: ein langer Eintrag wird mit "…" gekürzt statt umgebrochen (sonst wächst das Feld)
    egui::ComboBox::from_id_salt(id).width(width).truncate().selected_text(current).show_ui(ui, |ui| {
        for (v, l) in options {
            if ui.selectable_label(v == value, l.as_str()).clicked() && v != value {
                *value = v.clone();
                changed = true;
            }
        }
    });
    changed
}

/// Grund an einer ausgegrauten Schaltfläche, beim Zeigen darauf. `None`: sie ist frei. Gilt für
/// `icon_button` (nimmt ausgegraut nur keine Klicks an) und für `add_enabled`.
pub fn why(resp: Response, reason: Option<&str>) -> Response {
    match reason {
        Some(r) => resp.on_hover_text(r).on_disabled_hover_text(r),
        None => resp,
    }
}

/// "Es fehlt: Name, Kennwort." aus den Angaben, die noch leer sind (`true`); sonst `None`.
pub fn missing(fields: &[(bool, &str)]) -> Option<String> {
    let open: Vec<&str> = fields.iter().filter(|f| f.0).map(|f| f.1).collect();
    (!open.is_empty()).then(|| tf("Es fehlt: {}", "Missing: {}", &[&open.join(", ")]))
}

/// Zeile über den Knöpfen eines Dialogs: was noch fehlt. Leer bleibt sie stehen, sonst spränge der
/// Dialog mit dem letzten Buchstaben.
pub fn missing_line(ui: &mut Ui, missing: Option<&str>) {
    ui.label(RichText::new(missing.unwrap_or(" ")).weak());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_lists_open_fields() {
        assert_eq!(missing(&[(true, "Name"), (false, "Konto"), (true, "Kennwort")]).as_deref(), Some("Es fehlt: Name, Kennwort"));
        assert_eq!(missing(&[(false, "Name")]), None);
    }

    /// Aufgedecktes Kennwort: war das Feld ein Bild lang weg, ist es wieder verdeckt.
    #[test]
    fn eye_closes_when_field_was_gone() {
        let ctx = egui::Context::default();
        let mut pw = String::from("geheim");
        let mut frame = |draw: bool, click: Option<egui::Pos2>| {
            let mut input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(300.0, 100.0))), ..Default::default() };
            if let Some(pos) = click {
                input.events.push(egui::Event::PointerMoved(pos));
                for pressed in [true, false] {
                    input.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
                }
            }
            let mut rect = Rect::NOTHING;
            let mut out = ctx.run_ui(input, |ui| {
                if draw {
                    rect = password_edit(ui, &mut pw, 200.0, true, None).rect;
                }
            });
            out.textures_delta.clear();
            let open = format!("{:?}", out.shapes).contains("geheim");
            (rect, open)
        };
        let (r, open) = frame(true, None);
        assert!(!open);
        let eye = egui::pos2(r.right() - 11.0, r.center().y);
        frame(true, None);
        frame(true, Some(eye));
        assert!(frame(true, None).1 && frame(true, None).1, "aufgedeckt");
        frame(false, None);
        assert!(!frame(true, None).1, "nach der Pause verdeckt");
    }
}
