//! Einstellungen, in jedem Programm gleich aufgebaut: links die Seiten als Baum, auf Wunsch mit Suchfeld darüber,
//! rechts die gewählte Seite mit Titel und Abschnitten, unten OK, Abbrechen und Anwenden. Das Fenster darum und
//! was auf den Seiten steht, gehört dem Programm. In schmalen Fenstern (Handy) steht statt des Baums ein Auswahlfeld.
//!
//! Fenster mit eigenem Baum, etwa Gruppen links und ihre Felder rechts, setzen sich aus denselben Teilen zusammen:
//! `split`, `area`, `search_field`, `tree`, `tree_row`, `page_frame` und `buttons`.

use crate::i18n::{t, tf};
use crate::icon::Icon;
use crate::look::Art;
use crate::ui::{icon_button_sized, icon_button_width};
use egui::{pos2, vec2, CornerRadius, FontFamily, FontId, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextStyle, Ui, UiBuilder};

/// Eine Seite im Baum.
pub struct Page<'a> {
    pub title: &'a str,
    pub icon: &'a dyn Icon,
    /// Steht eingerückt unter der letzten Seite, die keine Unterseite ist
    pub child: bool,
}

/// Was rechts zu zeichnen ist.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shown<'a> {
    Page(usize),
    /// Treffer aller Seiten für diesen Text (ohne Leerraum außen, klein geschrieben)
    Search(&'a str),
}

/// Der gedrückte Knopf.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button {
    /// Übernehmen und schließen
    Ok,
    Cancel,
    /// Übernehmen und offen bleiben
    Apply,
}

/// Darunter ist für den Baum kein Platz.
const NARROW: f32 = 560.0;
/// Höhe der Knopfzeile unten
pub const BUTTON_H: f32 = 26.0;
/// Abstand zwischen Baum, Seite und Knopfzeile
pub const GAP: f32 = 8.0;
/// Höhe von `search_field`
pub const FIELD_H: f32 = 24.0;
const HEAD_H: f32 = 30.0;
/// Platz für den Griff in der Fensterecke, rechts neben den Knöpfen
const GRIP: f32 = 12.0;

/// So schmal darf der Baum werden
const TREE_MIN: f32 = 110.0;
/// So viel bleibt der Seite daneben mindestens, sonst schnitte der Rand ihre Felder ab
const PAGE_MIN: f32 = 420.0;

/// Breite des Baums. Das Programm merkt sich `own` und speichert, wenn `changed` gesetzt ist.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct TreeWidth {
    /// So weit gezogen, `None` ab Werk
    pub own: Option<f32>,
    /// In diesem Bild losgelassen oder zurückgestellt
    pub changed: bool,
}

impl TreeWidth {
    /// Aus einem gespeicherten Wert, Unsinn zählt als ab Werk.
    pub fn saved(own: Option<f32>) -> TreeWidth {
        TreeWidth { own: own.filter(|w| w.is_finite() && *w > 0.0), changed: false }
    }
}

/// Teilt `body` in Baum und Seite (in dieser Reihenfolge), dazwischen `GAP`. Dort lässt sich die Grenze ziehen, ein
/// Doppelklick stellt sie auf `standard` zurück. In einem schmalen Fenster ist der Baum nie breiter als `standard`, `own`
/// bleibt dabei, wie es ist.
pub fn split(ui: &mut Ui, body: Rect, standard: f32, width: &mut TreeWidth) -> (Rect, Rect) {
    let fit = |w: f32| w.min((body.width() - GAP - PAGE_MIN).max(standard)).max(TREE_MIN);
    let bar = |w: f32| Rect::from_min_size(pos2(body.left() + w, body.top()), vec2(GAP, body.height()));
    let mut w = fit(width.own.unwrap_or(standard));
    let resp = ui.interact(bar(w), ui.scope_id().with("settings_split"), Sense::click_and_drag()).on_hover_and_drag_cursor(egui::CursorIcon::ResizeHorizontal);
    if resp.drag_started() {
        // Wo die Linie angefasst wurde, sonst spränge sie beim ersten Ziehen unter die Maus
        let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(bar(w).center());
        ui.data_mut(|d| d.insert_temp(resp.id, origin.x - body.left() - w));
    }
    if resp.double_clicked() {
        (width.own, w) = (None, fit(standard));
    } else if let Some(at) = resp.interact_pointer_pos().filter(|_| resp.dragged() || resp.drag_stopped()) {
        let grabbed = ui.data(|d| d.get_temp(resp.id)).unwrap_or(GAP / 2.0);
        w = fit((at.x - body.left() - grabbed).round());
        width.own = Some(w);
    }
    width.changed = resp.double_clicked() || resp.drag_stopped();
    if resp.hovered() || resp.dragged() {
        ui.painter().rect_filled(bar(w).shrink2(vec2(2.0, 0.0)), 0.0, crate::theme::current(ui.ctx()).select_weak);
    }
    (Rect::from_min_size(body.min, vec2(w, body.height())), Rect::from_min_max(pos2(body.left() + w + GAP, body.top()), body.max))
}

/// Titel einer Seite mit dem ihrer Oberseite: "Sicherheit > Sperren".
pub fn path(pages: &[Page], i: usize) -> String {
    let Some(page) = pages.get(i) else { return String::new() };
    match pages[..i].iter().rev().find(|p| !p.child).filter(|_| page.child) {
        Some(parent) => format!("{} > {}", parent.title, page.title),
        None => page.title.to_string(),
    }
}

/// Zeichnet alles in eine Fläche der Größe `size`. `left`: Inhalt links in der Knopfzeile, etwa Hilfe.
/// `add` bekommt die Seite, die zu zeichnen ist. Ein Klick im Baum beendet die Suche. `width`: siehe `split`.
#[allow(clippy::too_many_arguments)]
pub fn show(ui: &mut Ui, size: egui::Vec2, width: &mut TreeWidth, pages: &[Page], current: &mut usize, mut search: Option<&mut String>, left: impl FnOnce(&mut Ui), add: impl FnOnce(&mut Ui, Shown)) -> Option<Button> {
    *current = (*current).min(pages.len().saturating_sub(1));
    let (all, _) = ui.allocate_exact_size(size, Sense::hover());
    let row = Rect::from_min_max(pos2(all.left(), all.bottom() - BUTTON_H), all.max);
    let mut body = Rect::from_min_max(all.min, pos2(all.right(), row.top() - GAP));
    if all.width() < NARROW {
        let top = body.top();
        let mut line = Rect::from_min_size(body.min, vec2(body.width(), FIELD_H));
        body.min.y += FIELD_H + GAP;
        if let Some(s) = search.as_deref_mut() {
            line.max.x = body.center().x - GAP / 2.0;
            search_field(&mut area(ui, Rect::from_min_max(pos2(body.center().x + GAP / 2.0, top), pos2(body.right(), line.bottom()))), s);
        }
        if page_combo(&mut area(ui, line), pages, current) {
            search.iter_mut().for_each(|s| s.clear());
        }
    } else {
        let standard = tree_width(ui, pages);
        let (mut tree, page) = split(ui, body, standard, width);
        body = page;
        if let Some(s) = search.as_deref_mut() {
            search_field(&mut area(ui, Rect::from_min_size(tree.min, vec2(tree.width(), FIELD_H))), s);
            tree.min.y += FIELD_H + GAP;
        }
        let searching = search.as_ref().is_some_and(|s| !s.trim().is_empty());
        if let Some(i) = page_tree(ui, tree, pages, (!searching).then_some(*current)) {
            *current = i;
            search.iter_mut().for_each(|s| s.clear());
        }
    }
    let query = search.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let (title, lower) = match &query {
        Some(q) => (tf("Suche: {}", "Search: {}", &[q]), q.to_lowercase()),
        None => (path(pages, *current), String::new()),
    };
    let shown = if query.is_some() { Shown::Search(&lower) } else { Shown::Page(*current) };
    page_frame(ui, body, &title, *current, |ui| add(ui, shown));
    let known: [(Button, Art, &str); 3] = [(Button::Ok, Art::Check, "OK"), (Button::Cancel, Art::Cancel, t("Abbrechen", "Cancel")), (Button::Apply, Art::Check, t("Anwenden", "Apply"))];
    let hit = buttons(ui, row, &known.map(|(_, icon, text)| (icon, text, true)), left).iter().position(|r| r.clicked());
    hit.map(|i| known[i].0)
}

/// Kind mit fester Fläche, zeichnet nicht darüber hinaus.
pub fn area(ui: &mut Ui, r: Rect) -> Ui {
    let mut c = ui.new_child(UiBuilder::new().max_rect(r).layout(egui::Layout::top_down(egui::Align::Min)));
    c.shrink_clip_rect(r.expand(2.0));
    c
}

fn body_font(ui: &Ui) -> FontId {
    TextStyle::Body.resolve(ui.style())
}

/// Fette Schrift, `by` größer als die gewöhnliche.
fn bold(ui: &Ui, by: f32) -> FontId {
    FontId::new(body_font(ui).size + by, FontFamily::Name("bold".into()))
}

const ICON: f32 = 16.0;
const INDENT: f32 = 14.0;

fn tree_width(ui: &Ui, pages: &[Page]) -> f32 {
    let font = body_font(ui);
    let widest = pages.iter().map(|p| ui.painter().layout_no_wrap(p.title.to_string(), font.clone(), egui::Color32::BLACK).size().x + if p.child { INDENT } else { 0.0 }).fold(0.0, f32::max);
    // Symbol, Ränder und etwas Luft für den Rollbalken
    (widest + ICON + 34.0).ceil().clamp(170.0, 260.0)
}

fn page_tree(ui: &mut Ui, r: Rect, pages: &[Page], current: Option<usize>) -> Option<usize> {
    let mut clicked = None;
    tree(ui, r, |ui| {
        for (i, page) in pages.iter().enumerate() {
            let row = TreeRow { title: page.title, icon: page.icon, indent: if page.child { INDENT } else { 0.0 }, selected: current == Some(i), open: None };
            if tree_row(ui, &row).0.clicked() {
                clicked = Some(i);
            }
        }
    });
    clicked
}

/// Kasten für einen Baum mit Rollbalken, darin `tree_row`.
pub fn tree(ui: &mut Ui, r: Rect, add: impl FnOnce(&mut Ui)) {
    let pal = crate::theme::current(ui.ctx());
    ui.painter().rect(r, 0.0, pal.tree_bg, Stroke::new(1.0, pal.border), StrokeKind::Inside);
    let mut ui = area(ui, r.shrink(2.0));
    egui::ScrollArea::vertical().id_salt("settings_tree").auto_shrink([false, false]).show(&mut ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(2.0);
        add(ui);
    });
}

/// Eine Zeile in `tree`.
pub struct TreeRow<'a> {
    pub title: &'a str,
    pub icon: &'a dyn Icon,
    /// Abstand des Symbols vom Rand; mit `open` mindestens `ARROW`
    pub indent: f32,
    pub selected: bool,
    /// Pfeil vor dem Symbol: auf- oder zugeklappt, `None` ohne Pfeil
    pub open: Option<bool>,
}

/// Platz für den Pfeil vor dem Symbol.
pub const ARROW: f32 = 14.0;

/// Zeichnet eine Zeile. Das zweite ist `true`, wenn sie auf- oder zugeklappt werden soll: Klick auf den Pfeil
/// oder Doppelklick. Ein Klick auf den Pfeil zählt nicht als Klick auf die Zeile, den prüft der Aufrufer zuerst.
pub fn tree_row(ui: &mut Ui, r: &TreeRow) -> (Response, bool) {
    tree_row_note(ui, r, "", egui::Color32::TRANSPARENT)
}

/// Wie `tree_row`, mit einem Zusatz in der Farbe `color` hinter dem Titel, etwa einem Status.
pub fn tree_row_note(ui: &mut Ui, r: &TreeRow, note: &str, color: egui::Color32) -> (Response, bool) {
    let pal = crate::theme::current(ui.ctx());
    let font = body_font(ui);
    let row_h = (font.size + 7.0).round().max(ICON + 2.0);
    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::TreeItem, ui.is_enabled(), r.selected, if note.is_empty() { r.title.to_string() } else { format!("{}, {note}", r.title) }));
    let x = row.left() + 3.0 + r.indent;
    let on = ui.is_enabled();
    r.icon.paint(ui.painter(), Rect::from_min_size(pos2(x, row.center().y - ICON / 2.0), vec2(ICON, ICON)), pal.dark, on);
    let line = |ui: &mut Ui, text: &str, color, width: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font.clone(), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let room = row.right() - x - ICON - 12.0;
    // Der Zusatz bekommt höchstens die Hälfte, was der Titel nicht braucht, dazu
    let wanted = if note.is_empty() { 0.0 } else { line(ui, note, color, f32::INFINITY).size().x + 6.0 };
    let galley = line(ui, r.title, if r.selected { pal.select_text } else { pal.text }, room - wanted.min(room / 2.0));
    let mark = Rect::from_min_size(pos2(x + ICON + 4.0, row.top() + 1.0), vec2(galley.size().x + 8.0, row_h - 2.0));
    if r.selected || resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(mark, 0.0, if r.selected { pal.select } else { pal.select_weak });
    }
    ui.painter().galley(pos2(mark.left() + 4.0, row.center().y - galley.size().y / 2.0), galley, pal.text);
    if !note.is_empty() {
        let note = line(ui, note, color, row.right() - mark.right() - 4.0);
        ui.painter().galley(pos2(mark.right() + 2.0, row.center().y - note.size().y / 2.0), note, color);
    }
    let Some(open) = r.open else { return (resp, false) };
    let c = pos2(x - ARROW / 2.0, row.center().y);
    let points = if open { [vec2(-4.0, -2.0), vec2(4.0, -2.0), vec2(0.0, 3.0)] } else { [vec2(-2.0, -4.0), vec2(3.0, 0.0), vec2(-2.0, 4.0)] };
    ui.painter().add(egui::Shape::convex_polygon(points.map(|p| c + p).to_vec(), pal.text.gamma_multiply(0.7), Stroke::NONE));
    let on_arrow = resp.clicked() && resp.interact_pointer_pos().is_some_and(|p| p.x < x - 1.0);
    let toggle = on_arrow || resp.double_clicked();
    (resp, toggle)
}

/// Auswahl der Seite in schmalen Fenstern. `true`: es wurde eine gewählt.
fn page_combo(ui: &mut Ui, pages: &[Page], current: &mut usize) -> bool {
    let mut picked = false;
    egui::ComboBox::from_id_salt("settings_page").width(ui.available_width()).truncate().height(480.0).selected_text(pages.get(*current).map_or("", |p| p.title)).show_ui(ui, |ui| {
        for (i, page) in pages.iter().enumerate() {
            let name = if page.child { format!("     {}", page.title) } else { page.title.to_string() };
            if ui.selectable_label(i == *current, name).clicked() {
                (*current, picked) = (i, true);
            }
        }
    });
    picked
}

/// Suchfeld in voller Breite mit Kreuz zum Leeren.
pub fn search_field(ui: &mut Ui, text: &mut String) {
    let w = ui.available_width();
    let edit = egui::TextEdit::singleline(text).hint_text(t("Suchen...", "Find...")).desired_width(w).margin(egui::Margin { left: 4, right: 20, top: 3, bottom: 3 });
    let r = ui.add(edit).rect;
    if text.is_empty() {
        return;
    }
    let cross = Rect::from_center_size(pos2(r.right() - 11.0, r.center().y), vec2(16.0, 16.0));
    let label = t("Suche leeren", "Clear search");
    let resp = ui.interact(cross, ui.scope_id().with("settings_clear"), Sense::click()).on_hover_text(label).on_hover_cursor(egui::CursorIcon::PointingHand);
    crate::ui::name_button(&resp, label);
    let line = Stroke::new(1.2, if resp.hovered() { ui.visuals().strong_text_color() } else { ui.visuals().weak_text_color() });
    let c = cross.center();
    ui.painter().line_segment([c - vec2(3.5, 3.5), c + vec2(3.5, 3.5)], line);
    ui.painter().line_segment([c + vec2(-3.5, 3.5), c + vec2(3.5, -3.5)], line);
    if resp.clicked() {
        text.clear();
    }
}

/// Rahmen einer Seite mit Titelzeile und Rollbalken. `page`: Kennung für die Stelle, an der gerollt ist.
pub fn page_frame(ui: &mut Ui, r: Rect, title: &str, page: impl std::hash::Hash + std::fmt::Debug, add: impl FnOnce(&mut Ui)) {
    let pal = crate::theme::current(ui.ctx());
    ui.painter().rect_stroke(r, CornerRadius::ZERO, Stroke::new(1.0, pal.border), StrokeKind::Inside);
    let head = Rect::from_min_size(r.min, vec2(r.width(), HEAD_H));
    let mut job = egui::text::LayoutJob::simple_singleline(title.to_string(), bold(ui, 2.0), pal.text);
    job.wrap = egui::text::TextWrapping::truncate_at_width(head.width() - 16.0);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(pos2(head.left() + 8.0, head.center().y - galley.size().y / 2.0), galley, pal.text);
    ui.painter().hline(head.x_range().shrink(1.0), head.bottom(), Stroke::new(1.0, pal.border));
    let inner = Rect::from_min_max(pos2(r.left() + 12.0, head.bottom() + 4.0), r.max - vec2(4.0, 4.0));
    let mut ui = area(ui, inner);
    egui::ScrollArea::vertical().id_salt(("settings_body", page, title.is_empty())).auto_shrink([false, false]).show(&mut ui, |ui| {
        ui.set_max_width(ui.available_width() - 8.0);
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.add_space(4.0);
        add(ui);
        ui.add_space(6.0);
    });
}

/// Überschrift eines Abschnitts auf einer Seite, darunter eine Linie.
pub fn section(ui: &mut Ui, title: &str) {
    let pal = crate::theme::current(ui.ctx());
    // Ganz oben auf der Seite ohne Abstand davor
    if ui.min_rect().height() > 8.0 {
        ui.add_space(8.0);
    }
    ui.label(RichText::new(title).font(bold(ui, 0.0)).color(pal.text));
    let y = ui.cursor().top() - 3.0;
    ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, pal.border.gamma_multiply(0.6)));
    ui.add_space(3.0);
}

/// Knopfzeile: rechts `all` (Symbol, Text, bedienbar), links davon der Inhalt von `left`. Rechts bleibt Platz für den
/// Griff in der Fensterecke. Die Antworten stehen in der Reihenfolge der Knöpfe.
pub fn buttons<I: Icon>(ui: &mut Ui, r: Rect, all: &[(I, &str, bool)], left: impl FnOnce(&mut Ui)) -> Vec<Response> {
    let w: f32 = all.iter().map(|b| icon_button_width(ui, b.1, 84.0).0).sum::<f32>() + GAP * all.len().saturating_sub(1) as f32;
    let start = (r.right() - GRIP - w).max(r.left());
    let mut line = |from: f32, to: f32| {
        let mut c = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(pos2(from, r.top()), pos2(to.max(from), r.bottom()))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        c.spacing_mut().item_spacing.x = GAP;
        c
    };
    left(&mut line(r.left(), start - GAP));
    let mut row = line(start, r.right());
    all.iter().map(|(icon, text, on)| icon_button_sized(&mut row, icon, text, *on, vec2(84.0, BUTTON_H))).collect()
}

/// Griff in der unteren rechten Ecke von `window`, für Dialoge, die egui nicht selbst ziehbar macht. In der
/// Antwort steht, wie weit gezogen wurde (`drag_delta`) und wann losgelassen (`drag_stopped`).
pub fn grip(ui: &mut Ui, window: Rect) -> Response {
    let r = Rect::from_min_max(window.max - vec2(16.0, 16.0), window.max);
    let resp = ui.interact(r, ui.scope_id().with("settings_grip"), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeNwSe);
    let col = if resp.hovered() || resp.dragged() { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
    for d in [4.0, 8.0, 12.0] {
        ui.painter().line_segment([window.max - vec2(d, 2.0), window.max - vec2(2.0, d)], Stroke::new(1.0, col.gamma_multiply(0.7)));
    }
    resp
}

/// Kein Treffer auf keiner Seite.
pub fn nothing_found(ui: &mut Ui) {
    ui.label(RichText::new(t("Nichts gefunden.", "Nothing found.")).weak());
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICONS: Art = Art::Gear;

    fn pages() -> [Page<'static>; 4] {
        [("Allgemein", false), ("Start", true), ("Sicherheit", false), ("Sperren", true)].map(|(title, child)| Page { title, icon: &ICONS, child })
    }

    struct Test {
        ctx: egui::Context,
        size: egui::Vec2,
        width: TreeWidth,
        current: usize,
        search: String,
        seen: String,
        button: Option<Button>,
    }

    impl Test {
        fn new(size: egui::Vec2) -> Test {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            ctx.set_fonts(crate::fonts::font_definitions());
            Test { ctx, size, width: TreeWidth::default(), current: 0, search: String::new(), seen: String::new(), button: None }
        }

        /// Ein Bild. Rückgabe: Mitte des Elements mit dieser Beschriftung.
        fn frame(&mut self, events: Vec<egui::Event>, label: &str) -> Option<egui::Pos2> {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 800.0))), events, ..Default::default() };
            let mut used = Rect::NOTHING;
            let ctx = self.ctx.clone();
            let mut out = ctx.run_ui(input, |ui| {
                let (seen, size) = (&mut self.seen, self.size);
                let r = ui.scope(|ui| {
                    show(ui, size, &mut self.width, &pages(), &mut self.current, Some(&mut self.search), |_| {}, |ui, shown| {
                        *seen = format!("{shown:?}");
                        section(ui, "Abschnitt");
                        for i in 0..80 {
                            ui.label(format!("Zeile {i}, lang genug, um in einem schmalen Fenster umzubrechen"));
                        }
                    })
                });
                (self.button, used) = (r.inner, r.response.rect);
            });
            out.textures_delta.clear();
            assert_eq!(used.size(), self.size, "nimmt genau die verlangte Fläche");
            let nodes = out.platform_output.accesskit_update?.nodes;
            nodes.iter().filter(|(_, n)| n.label() == Some(label) || n.value() == Some(label)).filter_map(|(_, n)| n.bounds()).next().map(|b| pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32))
        }

        fn click(&mut self, label: &str) {
            self.frame(vec![], "");
            let pos = self.frame(vec![], label).unwrap_or_else(|| panic!("{label} fehlt"));
            let press = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            self.frame(vec![egui::Event::PointerMoved(pos)], "");
            self.frame(vec![press(true)], "");
            self.frame(vec![press(false)], "");
        }
    }

    /// Die Grenze folgt der Maus in ihren Grenzen, ein Doppelklick stellt sie zurück. Gemeldet wird erst das Loslassen.
    #[test]
    fn border_can_be_dragged() {
        let ctx = egui::Context::default();
        let body = Rect::from_min_size(pos2(20.0, 10.0), vec2(780.0, 300.0));
        let mut time = 0.0;
        let mut frame = |width: &mut TreeWidth, body: Rect, events: Vec<egui::Event>| {
            time += 0.05;
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 400.0))), time: Some(time), events, ..Default::default() };
            let mut r = (Rect::NOTHING, Rect::NOTHING);
            ctx.run_ui(input, |ui| r = split(ui, body, 200.0, width)).textures_delta.clear();
            assert_eq!((r.0.min, r.1.max, r.1.left() - r.0.right()), (body.min, body.max, GAP));
            r.0.width()
        };
        let to = |x: f32| egui::Event::PointerMoved(pos2(x, 100.0));
        let press = |x: f32, pressed| egui::Event::PointerButton { pos: pos2(x, 100.0), button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let mut w = TreeWidth::default();
        assert_eq!(frame(&mut w, body, vec![to(224.0)]), 200.0);
        frame(&mut w, body, vec![press(224.0, true)]);
        assert_eq!((frame(&mut w, body, vec![to(324.0)]), w), (300.0, TreeWidth { own: Some(300.0), changed: false }));
        assert_eq!(frame(&mut w, body, vec![to(790.0)]), 780.0 - GAP - PAGE_MIN, "rechts bleibt Platz für die Seite");
        assert_eq!(frame(&mut w, body, vec![to(5.0)]), TREE_MIN);
        frame(&mut w, body, vec![to(274.0)]);
        // Auch wer die Breite erst nach dem Loslassen speichert und sonst neu liest, bekommt die letzte
        w = TreeWidth::default();
        frame(&mut w, body, vec![press(274.0, false)]);
        assert_eq!(w, TreeWidth { own: Some(250.0), changed: true });
        frame(&mut w, body, vec![]);
        assert!(!w.changed, "nur einmal gemeldet");
        // Am Rand angefasst folgt die Linie genauso, ohne zu springen
        frame(&mut w, body, vec![to(277.0)]);
        frame(&mut w, body, vec![press(277.0, true)]);
        assert_eq!(frame(&mut w, body, vec![to(297.0)]), 270.0);
        assert_eq!(frame(&mut w, body, vec![to(277.0)]), 250.0);
        frame(&mut w, body, vec![press(277.0, false)]);
        let narrow = Rect::from_min_size(body.min, vec2(500.0, 300.0));
        assert_eq!((frame(&mut w, narrow, vec![]), w.own), (200.0, Some(250.0)), "schmales Fenster, die Wahl bleibt");
        (0..20).for_each(|_| { frame(&mut w, body, vec![]); });
        for pressed in [true, false, true, false] {
            frame(&mut w, body, vec![press(274.0, pressed)]);
        }
        assert_eq!(w, TreeWidth { own: None, changed: true }, "Doppelklick");
        assert_eq!(TreeWidth::saved(Some(f32::NAN)), TreeWidth::default());
    }

    #[test]
    fn path_names_the_parent() {
        let p = pages();
        assert_eq!([0, 1, 2, 3].map(|i| path(&p, i)), ["Allgemein", "Allgemein > Start", "Sicherheit", "Sicherheit > Sperren"]);
        assert_eq!(path(&p, 9), "");
    }

    /// Klick im Baum wechselt die Seite und beendet die Suche, die Knöpfe melden sich.
    #[test]
    fn tree_search_and_buttons() {
        let mut t = Test::new(vec2(760.0, 500.0));
        t.click("Sperren");
        assert_eq!((t.current, t.seen.as_str()), (3, "Page(3)"));
        t.search = " Tray ".into();
        t.frame(vec![], "");
        assert_eq!(t.seen, "Search(\"tray\")");
        t.click("Start");
        assert_eq!((t.current, t.search.as_str(), t.seen.as_str()), (1, "", "Page(1)"));
        t.search = "x".into();
        t.click("Suche leeren");
        assert_eq!(t.search, "");
        for (label, want) in [("OK", Button::Ok), ("Abbrechen", Button::Cancel), ("Anwenden", Button::Apply)] {
            t.click(label);
            assert_eq!(t.button, Some(want), "{label}");
        }
    }

    /// Eigener Baum aus den Teilen: der Pfeil und ein Doppelklick klappen um, ein Klick auf den Namen nicht.
    #[test]
    fn own_tree_opens_and_closes() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::font_definitions());
        let mut time = 0.0;
        let mut frame = |events: Vec<egui::Event>| {
            time += 0.05;
            let r = Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 300.0));
            let input = egui::RawInput { screen_rect: Some(r), time: Some(time), events, ..Default::default() };
            let mut hit = (false, false);
            ctx.run_ui(input, |ui| {
                tree(ui, Rect::from_min_size(egui::Pos2::ZERO, vec2(200.0, 200.0)), |ui| {
                    let (resp, toggle) = tree_row(ui, &TreeRow { title: "Gruppe", icon: &ICONS, indent: ARROW, selected: false, open: Some(true) });
                    hit = (resp.clicked(), toggle);
                });
            })
            .textures_delta
            .clear();
            hit
        };
        let mut click = |x: f32, pause: usize| {
            // Sonst zählte egui drei Klicks kurz nacheinander als Dreifachklick
            (0..pause).for_each(|_| { frame(vec![]); });
            let pos = pos2(x, 13.0);
            let press = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            frame(vec![egui::Event::PointerMoved(pos)]);
            frame(vec![press(true)]);
            frame(vec![press(false)])
        };
        assert_eq!(click(10.0, 0), (true, true), "Pfeil");
        assert_eq!(click(60.0, 10), (true, false), "Name");
        assert_eq!(click(60.0, 0), (true, true), "Doppelklick");
    }

    /// Schmal: kein Baum, die Knöpfe bleiben erreichbar.
    #[test]
    fn narrow_has_no_tree() {
        let mut t = Test::new(vec2(340.0, 500.0));
        t.frame(vec![], "");
        assert!(t.frame(vec![], "Sperren").is_none(), "kein Baum");
        for label in ["OK", "Abbrechen", "Anwenden"] {
            let p = t.frame(vec![], label).expect(label);
            assert!(p.x < 350.0 && p.y < 520.0, "{label}: {p:?}");
        }
    }

    /// Eine Seite, die es nicht mehr gibt, wird zur letzten.
    #[test]
    fn unknown_page_is_the_last() {
        let mut t = Test::new(vec2(760.0, 500.0));
        t.current = 99;
        t.frame(vec![], "");
        assert_eq!(t.current, 3);
    }

    /// Der Zusatz steht hinter dem Titel und in der Beschriftung, ein langer Titel lässt ihm Platz.
    #[test]
    fn tree_row_with_note() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.set_fonts(crate::fonts::font_definitions());
        let red = egui::Color32::from_rgb(200, 0, 0);
        for (title, cut) in [("leser", false), ("ein sehr langer Benutzername, der nie in die Zeile passt", true)] {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(236.0, 200.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                tree_row_note(ui, &TreeRow { title, icon: &ICONS, indent: ARROW, selected: false, open: None }, "gesperrt", red);
            });
            out.textures_delta.clear();
            let texts: Vec<_> = out.shapes.iter().filter_map(|c| if let egui::Shape::Text(t) = &c.shape { Some((t.galley.text().to_string(), t.galley.elided, t.visual_bounding_rect())) } else { None }).collect();
            assert_eq!(texts.len(), 2, "{texts:?}");
            assert_eq!((texts[0].1, texts[1].1), (cut, false), "{texts:?}");
            assert!(texts[1].0 == "gesperrt" && texts[1].2.left() > texts[0].2.right() && texts[1].2.right() <= 236.0, "{texts:?}");
            let nodes = out.platform_output.accesskit_update.unwrap().nodes;
            assert!(nodes.iter().any(|(_, n)| n.label() == Some(format!("{title}, gesperrt").as_str())));
        }
    }
}
