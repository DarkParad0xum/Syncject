//! Werkzeugleiste: Knöpfe mit Symbol und Beschriftung in drei Größen, Umbruch in weitere Zeilen, Reihenfolge und
//! Sichtbarkeit nach Wahl des Benutzers samt der Liste zum Anpassen. Das Programm gibt jedem Eintrag einen Namen,
//! zeichnet ihn über [`rows`] und speichert [`Style`] und Liste selbst.

use crate::i18n::t;
use crate::icon::Icon;
use crate::look::Art;
use crate::menu::{submenu, Item};
use crate::ui::icon_button_w;
use egui::{pos2, vec2, Align2, Color32, Rect, Response, Sense, Stroke, StrokeKind, Ui};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    #[default]
    Small,
    Medium,
    Large,
}

impl Size {
    pub const ALL: [Size; 3] = [Size::Small, Size::Medium, Size::Large];

    /// Wert für die Einstellungen des Programms
    pub fn setting(self) -> &'static str {
        match self {
            Size::Small => "Small",
            Size::Medium => "Medium",
            Size::Large => "Large",
        }
    }

    /// Unbekanntes ist der Standard.
    pub fn from_setting(s: &str) -> Size {
        Size::ALL.into_iter().find(|v| v.setting() == s).unwrap_or_default()
    }

    pub fn name(self) -> &'static str {
        match self {
            Size::Small => t("Klein", "Small"),
            Size::Medium => t("Mittel", "Medium"),
            Size::Large => t("Groß", "Large"),
        }
    }

    /// Höhe einer Zeile
    pub fn height(self) -> f32 {
        match self {
            Size::Small => 18.0,
            Size::Medium => 22.0,
            Size::Large => 30.0,
        }
    }

    fn icon(self) -> f32 {
        match self {
            Size::Small => 14.0,
            Size::Medium => 16.0,
            Size::Large => 22.0,
        }
    }

    /// Luft zwischen Symbol und Text, zusätzlich zum Rand des Symbols
    fn gap(self) -> f32 {
        if self == Size::Small { 2.0 } else { 0.0 }
    }

    fn font(self) -> f32 {
        match self {
            Size::Small => 0.92,
            Size::Medium => 1.0,
            Size::Large => 1.12,
        }
    }
}

/// Aussehen der Leiste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub size: Size,
    /// Text neben den Symbolen, sonst steht er im Tooltip
    pub labels: bool,
}

impl Default for Style {
    fn default() -> Self {
        Style { size: Size::default(), labels: true }
    }
}

impl Style {
    /// Rand der Leiste für [`crate::ui::bar`].
    pub fn margin(self) -> egui::Margin {
        let (top, bottom) = match self.size {
            Size::Small => (2, 3),
            _ => (4, 5),
        };
        egui::Margin { left: 4, right: 4, top, bottom }
    }

    /// Innenrand eines Eingabefelds, damit es in die Zeile passt.
    pub fn field_margin(self) -> egui::Vec2 {
        vec2(4.0, if self.size == Size::Small { 0.0 } else { 2.0 })
    }
}

/// Flacher Knopf der Leiste, Rahmen erst beim Überfahren. `text` ist ohne Beschriftung der Tooltip.
pub fn button(ui: &mut Ui, icon: impl Icon, text: &str, checked: bool, style: Style) -> Response {
    let (h, side) = (style.size.height(), style.size.icon());
    let font = egui::TextStyle::Button.resolve(ui.style());
    let shown = style.labels && !text.is_empty();
    let text_w = if shown { ui.painter().layout_no_wrap(text.to_string(), font.clone(), Color32::BLACK).size().x + 4.0 + style.size.gap() } else { 0.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(h + text_w, h), Sense::click());
    let enabled = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, checked, text));
    if ui.is_rect_visible(rect) {
        if resp.hovered() || checked {
            frame(ui, rect);
        }
        icon.paint(ui.painter(), Rect::from_center_size(rect.left_center() + vec2(h / 2.0, 0.0), vec2(side, side)), ui.visuals().dark_mode, enabled);
        if shown {
            let col = if enabled { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
            ui.painter().text(pos2(rect.left() + h + style.size.gap(), rect.center().y), Align2::LEFT_CENTER, text, font, col);
        }
    }
    if style.labels || text.is_empty() {
        resp
    } else {
        resp.on_hover_text(text).on_disabled_hover_text(text)
    }
}

/// Schmaler Pfeil rechts an einem [`button`], der weitere Möglichkeiten aufklappt. `name` für Bildschirmleser.
pub fn arrow(ui: &mut Ui, name: &str, style: Style) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(14.0, style.size.height()), Sense::click());
    let enabled = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
    if resp.hovered() {
        frame(ui, rect);
    }
    crate::look::chevron(ui.painter(), rect.center(), ui.visuals().text_color(), enabled);
    resp
}

fn frame(ui: &Ui, rect: Rect) {
    let v = ui.visuals();
    ui.painter().rect(rect, 1.0, v.widgets.hovered.weak_bg_fill, Stroke::new(1.0, v.selection.bg_fill.gamma_multiply(0.7)), StrokeKind::Inside);
}

/// Zeichnet die Einträge `keys` nacheinander mit `add`, was nicht mehr passt, kommt in die nächste Zeile. Zurück kommt
/// die Fläche dahinter, für das Kontextmenü.
pub fn rows(ui: &mut Ui, style: Style, keys: &[&'static str], mut add: impl FnMut(&mut Ui, &'static str)) -> Response {
    const GAP: f32 = 4.0;
    let h = style.size.height();
    for s in [egui::TextStyle::Body, egui::TextStyle::Button] {
        if let Some(f) = ui.style_mut().text_styles.get_mut(&s) {
            f.size *= style.size.font();
        }
    }
    ui.spacing_mut().interact_size.y = h;
    // Breite je Eintrag aus dem letzten Bild
    let id = egui::Id::unique("toolbar").with((style.size.setting(), style.labels));
    let mut widths: HashMap<&'static str, f32> = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let lines = wrap(ui.available_width(), GAP, keys, &widths);
    // Zuerst anlegen: was danach kommt, liegt oben und bekommt die Klicks
    let gap = ui.spacing().item_spacing.y;
    let area = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), lines.len() as f32 * (h + gap) - gap));
    let back = ui.interact(area, egui::Id::unique("toolbar_back"), Sense::click());
    for line in lines {
        ui.horizontal(|ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                n.set_role(egui::accesskit::Role::Toolbar);
                n.set_label("Toolbar");
            });
            ui.spacing_mut().item_spacing.x = GAP;
            for key in line {
                let from = ui.cursor().min.x;
                add(ui, key);
                widths.insert(key, (ui.cursor().min.x - from - GAP).max(0.0));
            }
            ui.allocate_space(vec2(ui.available_width(), h));
        });
    }
    ui.data_mut(|d| d.insert_temp(id, widths));
    back
}

fn wrap(room: f32, gap: f32, keys: &[&'static str], widths: &HashMap<&'static str, f32>) -> Vec<Vec<&'static str>> {
    let mut lines = vec![Vec::new()];
    let mut x = 0.0;
    for key in keys {
        // Was gerade nichts zeichnet, braucht auch keinen Platz
        let w = widths.get(key).copied().unwrap_or(0.0);
        if x > 0.0 && x + w > room {
            lines.push(Vec::new());
            x = 0.0;
        }
        if w > 0.0 {
            x += w + gap;
        }
        if let Some(line) = lines.last_mut() {
            line.push(*key);
        }
    }
    lines
}

/// Reihenfolge aus einer Einstellung (Namen mit Komma dazwischen): Unbekanntes und Doppeltes fällt weg. Was fehlt, etwa
/// ein neuer Knopf, kommt hinter seinen Vorgänger aus `all`, wenn der in der Liste steht, sonst ans Ende. Leer heißt wie `all`.
pub fn order(setting: &str, all: &[&'static str]) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = Vec::with_capacity(all.len());
    for part in setting.split(',') {
        if let Some(k) = all.iter().find(|k| **k == part.trim()) {
            if !v.contains(k) {
                v.push(k);
            }
        }
    }
    for (i, k) in all.iter().enumerate() {
        if v.contains(k) {
            continue;
        }
        match i.checked_sub(1).and_then(|p| v.iter().position(|x| *x == all[p])) {
            Some(at) => v.insert(at + 1, k),
            None => v.push(k),
        }
    }
    v
}

/// Einträge mit Haken (sichtbar) in ihrer Reihenfolge.
pub type Items = Vec<(&'static str, bool)>;

/// Liest Reihenfolge und Sichtbarkeit aus einer Einstellung, wie [`write`] sie schreibt. Was fehlt, ist wie ab Werk (`all`).
pub fn read(setting: &str, all: &[(&'static str, bool)]) -> Items {
    let names: Vec<&'static str> = all.iter().map(|(k, _)| *k).collect();
    let parts: Vec<(&str, bool)> = setting.split(',').map(str::trim).map(|p| p.strip_prefix('-').map_or((p, true), |k| (k, false))).collect();
    let plain = parts.iter().map(|(k, _)| *k).collect::<Vec<_>>().join(",");
    let on = |k: &str| parts.iter().find(|(p, _)| *p == k).map(|(_, on)| *on).unwrap_or_else(|| all.iter().any(|(a, on)| *a == k && *on));
    order(&plain, &names).into_iter().map(|k| (k, on(k))).collect()
}

/// "suche,neu,-sperren": mit Strich davor ausgeblendet. Leer, wenn alles wie ab Werk steht.
pub fn write(items: &Items, all: &[(&'static str, bool)]) -> String {
    if items == all {
        return String::new();
    }
    items.iter().map(|(k, on)| if *on { (*k).to_string() } else { format!("-{k}") }).collect::<Vec<_>>().join(",")
}

/// Was jemand unter [`options`] geändert oder gewählt hat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Picked {
    /// `shown` oder `style` speichern
    pub changed: bool,
    /// Das Fenster zum Anpassen öffnen
    pub customize: bool,
}

pub fn show_label() -> &'static str {
    t("Toolbar anzeigen", "Show toolbar")
}

pub fn labels_label() -> &'static str {
    t("Beschriftung anzeigen", "Show labels")
}

pub fn customize_label() -> &'static str {
    t("Toolbar anpassen ...", "Customize toolbar ...")
}

/// Menüpunkte zur Leiste: anzeigen, Beschriftung, Größe, anpassen. Für das Kontextmenü der Leiste und [`view_menu`].
pub fn options(ui: &mut Ui, shown: &mut bool, style: &mut Style) -> Picked {
    let before = (*shown, *style);
    let tick = |on: bool| on.then_some(Art::Check);
    if Item::new(tick(*shown), show_label()).show(ui) {
        *shown ^= true;
    }
    if Item::new(tick(style.labels), labels_label()).show(ui) {
        style.labels ^= true;
    }
    ui.separator();
    for size in Size::ALL {
        if Item::new(tick(style.size == size), size.name()).show(ui) {
            style.size = size;
        }
    }
    ui.separator();
    let customize = Item::new(Art::Gear, customize_label()).show(ui);
    Picked { changed: before != (*shown, *style), customize }
}

/// Untermenü "Toolbar" für das Menü Ansicht.
pub fn view_menu(ui: &mut Ui, shown: &mut bool, style: &mut Style) -> Picked {
    let mut picked = Picked::default();
    submenu(ui, Art::Gear, "Toolbar", true, |ui| picked = options(ui, shown, style));
    picked
}

/// Die Einträge von [`view_menu`] für Bildschirmleser.
pub fn view_menu_labels() -> [&'static str; 6] {
    [show_label(), labels_label(), Size::Small.name(), Size::Medium.name(), Size::Large.name(), customize_label()]
}

/// Ein Eintrag in der Liste zum Anpassen.
pub struct Entry<'a> {
    pub icon: Box<dyn Icon + 'a>,
    pub label: &'a str,
    /// Tooltip, leer ohne
    pub hint: &'a str,
}

/// Inhalt des Fensters zum Anpassen: Einträge mit Haken, Reihenfolge, Beschriftung und Größe. Rahmen, OK und Abbrechen
/// kommen vom Programm.
pub struct Editor {
    pub items: Items,
    /// Ausgewählte Zeile
    pub sel: usize,
    pub style: Style,
    all: Items,
}

impl Editor {
    /// Breite, die der Inhalt braucht
    pub const WIDTH: f32 = 400.0;

    /// `all`: Reihenfolge und Haken ab Werk
    pub fn new(items: Items, all: Items, style: Style) -> Editor {
        Editor { items, sel: 0, style, all }
    }

    /// Ausgewählte Zeile eins nach oben
    pub fn up(&mut self) {
        if self.sel > 0 && self.sel < self.items.len() {
            self.items.swap(self.sel, self.sel - 1);
            self.sel -= 1;
        }
    }

    /// Ausgewählte Zeile eins nach unten
    pub fn down(&mut self) {
        if self.sel + 1 < self.items.len() {
            self.items.swap(self.sel, self.sel + 1);
            self.sel += 1;
        }
    }

    /// Alles wie ab Werk, die Auswahl bleibt beim selben Eintrag.
    pub fn standard(&mut self) {
        let key = self.items.get(self.sel).map(|(k, _)| *k);
        self.items = self.all.clone();
        self.style = Style::default();
        self.sel = key.and_then(|key| self.items.iter().position(|(k, _)| *k == key)).unwrap_or(0);
    }

    /// `entry` gibt einem Eintrag Symbol und Namen, `None` lässt ihn in der Liste weg.
    pub fn show<'a>(&mut self, ui: &mut Ui, entry: impl Fn(&'static str) -> Option<Entry<'a>>) {
        let pal = crate::theme::current(ui.ctx());
        ui.label(t("Einträge der Toolbar (Haken = sichtbar)", "Toolbar entries (check = visible)"));
        ui.horizontal_top(|ui| {
            // Zeilen untereinander (der Rahmen erbt sonst die waagerechte Anordnung)
            egui::Frame::new().fill(pal.grid_bg).stroke(Stroke::new(1.0, pal.border)).inner_margin(1.0).show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(270.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for i in 0..self.items.len() {
                        if let Some(e) = entry(self.items[i].0) {
                            self.row(ui, &pal, i, &e);
                        }
                    }
                });
            });
            ui.vertical(|ui| {
                let hidden = |k: &'static str| entry(k).is_none();
                if icon_button_w(ui, Art::ArrowUp, t("Nach oben", "Move up"), self.sel > 0, 110.0).clicked() {
                    self.up();
                    // Über ausgelassene Einträge hinweg, sonst wirkte der Klick nicht
                    while self.sel > 0 && self.items.get(self.sel + 1).is_some_and(|(k, _)| hidden(k)) {
                        self.up();
                    }
                }
                if icon_button_w(ui, Art::ArrowDown, t("Nach unten", "Move down"), self.sel + 1 < self.items.len(), 110.0).clicked() {
                    self.down();
                    while self.sel + 1 < self.items.len() && self.sel > 0 && hidden(self.items[self.sel - 1].0) {
                        self.down();
                    }
                }
                ui.add_space(8.0);
                if icon_button_w(ui, Art::Refresh, "Standard", true, 110.0).clicked() {
                    self.standard();
                }
            });
        });
        ui.add_space(6.0);
        ui.checkbox(&mut self.style.labels, labels_label());
        ui.horizontal(|ui| {
            ui.label(t("Größe:", "Size:"));
            for size in Size::ALL {
                ui.radio_value(&mut self.style.size, size, size.name());
            }
        });
    }

    /// Ein Klick wählt die Zeile aus, ein Klick auf den Haken schaltet ihn dazu um.
    fn row(&mut self, ui: &mut Ui, pal: &crate::theme::Palette, i: usize, e: &Entry) {
        let on = self.items[i].1;
        let (rect, mut resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
        if !e.hint.is_empty() {
            resp = resp.on_hover_text(e.hint);
        }
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, e.label));
        let p = ui.painter();
        p.rect_filled(rect, 0.0, if i == self.sel { pal.select_weak } else { pal.grid_bg });
        let check = Rect::from_center_size(rect.left_center() + vec2(12.0, 0.0), vec2(12.0, 12.0));
        p.rect(check, 2.0, if on { pal.accent } else { pal.input_bg }, Stroke::new(1.0, if on { pal.accent } else { pal.border }), StrokeKind::Inside);
        if on {
            p.line_segment([check.left_center() + vec2(2.5, 0.0), check.center_bottom() + vec2(0.0, -3.0)], Stroke::new(1.5, Color32::WHITE));
            p.line_segment([check.center_bottom() + vec2(0.0, -3.0), check.right_top() + vec2(-2.5, 3.0)], Stroke::new(1.5, Color32::WHITE));
        }
        e.icon.paint(p, Rect::from_min_size(rect.min + vec2(26.0, 3.0), vec2(16.0, 16.0)), ui.visuals().dark_mode, true);
        p.text(rect.left_center() + vec2(48.0, 0.0), Align2::LEFT_CENTER, e.label, egui::TextStyle::Body.resolve(ui.style()), pal.text);
        if resp.clicked() {
            self.sel = i;
            if resp.interact_pointer_pos().is_some_and(|pos| check.expand(4.0).contains(pos)) {
                self.items[i].1 = !on;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [(&str, bool); 4] = [("a", true), ("b", false), ("c", true), ("d", true)];

    #[test]
    fn setting_keeps_order_and_checks() {
        assert_eq!(read("", &ALL), ALL.to_vec());
        assert_eq!(read("Unsinn, ,", &ALL), ALL.to_vec());
        let v = read(" d , -c,b,d,", &ALL);
        assert_eq!(v, [("d", true), ("c", false), ("b", true), ("a", true)]);
        assert_eq!(read(&write(&v, &ALL), &ALL), v);
        assert_eq!(write(&ALL.to_vec(), &ALL), "", "ab Werk bleibt leer, ein späterer neuer Standard kommt dann an");
        // Ein neuer Knopf kommt hinter seinen Vorgänger, sichtbar wie ab Werk
        assert_eq!(read("c,a", &ALL), [("c", true), ("d", true), ("a", true), ("b", false)].to_vec());
    }

    #[test]
    fn sizes_and_unknown_settings() {
        for s in Size::ALL {
            assert_eq!(Size::from_setting(s.setting()), s);
        }
        assert_eq!(Size::from_setting("Riesig"), Size::Small, "ab Werk");
        assert!(Size::Small.height() < Size::Medium.height() && Size::Medium.height() < Size::Large.height());
    }

    #[test]
    fn editor_moves_and_resets() {
        let mut e = Editor::new(ALL.to_vec(), ALL.to_vec(), Style::default());
        e.up();
        assert_eq!((e.items[0].0, e.sel), ("a", 0));
        e.down();
        assert_eq!((e.items[1].0, e.sel), ("a", 1));
        e.sel = 3;
        e.down();
        assert_eq!((e.items[3].0, e.sel), ("d", 3));
        e.style = Style { size: Size::Large, labels: false };
        e.sel = 1;
        e.standard();
        assert_eq!((e.items.clone(), e.sel, e.style), (ALL.to_vec(), 0, Style::default()));
    }

    #[test]
    fn wraps_only_what_draws() {
        let widths = HashMap::from([("a", 40.0), ("b", 0.0), ("c", 50.0), ("d", 20.0)]);
        let keys = ["a", "b", "c", "d"];
        assert_eq!(wrap(1000.0, 4.0, &keys, &widths), vec![keys.to_vec()]);
        assert_eq!(wrap(94.0, 4.0, &keys, &widths), vec![vec!["a", "b", "c"], vec!["d"]]);
        assert_eq!(wrap(10.0, 4.0, &keys, &widths).concat(), keys, "nichts geht verloren");
    }

    /// Ein Bild der Leiste: Namen und Lage der Knöpfe
    fn frame(style: Style, width: f32) -> Vec<(String, egui::accesskit::Rect)> {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 300.0))), ..Default::default() };
        let mut nodes = vec![];
        for _ in 0..3 {
            let mut out = ctx.run_ui(raw.clone(), |ui| {
                rows(ui, style, &["a", "b", "c"], |ui, k| {
                    button(ui, Art::New, k, false, style);
                });
            });
            out.textures_delta.clear();
            nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
        }
        nodes.iter().filter_map(|(_, n)| Some((n.label()?.to_string(), n.bounds()?))).filter(|(l, _)| l.len() == 1).collect()
    }

    #[test]
    fn size_and_labels_change_the_bar() {
        let height = |s: Size| frame(Style { size: s, labels: true }, 800.0).iter().map(|(_, r)| r.y1 - r.y0).fold(0.0, f64::max);
        assert_eq!(Size::ALL.map(height), Size::ALL.map(|s| s.height() as f64));
        let plain = frame(Style { labels: false, ..Style::default() }, 800.0);
        assert_eq!(plain.len(), 3, "der Name bleibt für Bildschirmleser");
        assert!(plain.iter().all(|(_, r)| r.x1 - r.x0 == 18.0), "nur Symbole: {plain:?}");
        let narrow = frame(Style::default(), 60.0);
        let mut tops: Vec<i64> = narrow.iter().map(|(_, r)| r.y0 as i64).collect();
        tops.sort();
        tops.dedup();
        assert!(tops.len() > 1, "schmal bricht um: {narrow:?}");
    }
}
