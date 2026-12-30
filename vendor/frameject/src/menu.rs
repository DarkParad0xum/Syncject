//! Einträge für Menüs: Symbol links, Tastenkürzel rechts, ausgegraut mit Grund.

use crate::i18n::t;
use crate::icon::Icon;
use egui::containers::menu::{is_in_menu, MenuButton, MenuConfig, SubMenuButton};
use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

/// Ein einziges Menü hinter drei Strichen, neben dem Programmsymbol. Für kleine Fenster, in die keine
/// Menüzeile passt.
pub fn hamburger(ui: &mut Ui, add: impl FnOnce(&mut Ui)) -> egui::Response {
    hamburger_with(ui, &MenuConfig::find(ui), add)
}

fn hamburger_with(ui: &mut Ui, config: &MenuConfig, add: impl FnOnce(&mut Ui)) -> egui::Response {
    let button = egui::Button::new("").min_size(vec2(28.0, 22.0));
    let (resp, _) = MenuButton::from_button(button).config(config.clone()).ui(ui, add);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, true, t("Menü", "Menu")));
    let ppp = ui.ctx().pixels_per_point();
    let line = (1.2 * ppp).round().max(1.0) / ppp;
    for dy in [-4.0, 0.0, 4.0] {
        // Auf ganze Pixel, sonst werden die Striche verschieden dick
        let min = resp.rect.center() + vec2(-7.0, dy);
        let min = pos2((min.x * ppp).round() / ppp, (min.y * ppp).round() / ppp);
        ui.painter().rect_filled(Rect::from_min_size(min, vec2(14.0, line)), 0.0, ui.visuals().text_color());
    }
    resp
}

/// Die Menüs eines Programms: nebeneinander in der Zeile, mit `single` alle als Untermenüs hinter dem
/// [`hamburger`]. `add` zeichnet sie in beiden Fällen gleich, mit `ui.menu_button` oder [`menu`].
/// Liefert den Menüknopf, wenn es einer ist.
pub fn menus(ui: &mut Ui, single: bool, add: impl FnOnce(&mut Ui)) -> Option<egui::Response> {
    menus_with(ui, single, &MenuConfig::find(ui), add)
}

/// Wie [`menus`], mit eigenem Stil für das Menü hinter dem Knopf.
pub fn menus_with(ui: &mut Ui, single: bool, config: &MenuConfig, add: impl FnOnce(&mut Ui)) -> Option<egui::Response> {
    if !single {
        add(ui);
        return None;
    }
    Some(hamburger_with(ui, config, |ui| {
        ui.set_min_width(150.0);
        add(ui)
    }))
}

/// Ein Menü mit eigenem Stil, in der Zeile oder als Untermenü hinter dem Menüknopf. Ohne eigenen Stil
/// reicht `ui.menu_button`.
pub fn menu(ui: &mut Ui, title: impl Into<egui::WidgetText>, config: &MenuConfig, add: impl FnOnce(&mut Ui)) -> egui::Response {
    let title = title.into();
    if is_in_menu(ui) { SubMenuButton::new(title).config(config.clone()).ui(ui, add).0 } else { MenuButton::new(title).config(config.clone()).ui(ui, add).0 }
}

/// Ansicht > "Nur ein Menüknopf", Schalter für [`menus`].
pub fn single_label() -> &'static str {
    t("Nur ein Menüknopf", "Single menu button")
}

/// Das Untermenü mit diesem Text aufgeklappt halten, für Bildschirmfotos.
pub fn hold_open(ctx: &egui::Context, text: &str) {
    ctx.data_mut(|d| d.insert_temp(held_id(), text.to_string()));
}

fn held_id() -> egui::Id {
    egui::Id::unique("frameject_menu_held")
}

/// Überschrift über einer Gruppe von Einträgen.
pub fn heading(ui: &mut Ui, text: &str) {
    let font = crate::theme::bold(egui::TextStyle::Button.resolve(ui.style()).size);
    let w = menu_row_width(ui, ui.painter().layout_no_wrap(text.to_string(), font.clone(), Color32::BLACK).size().x + 30.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    ui.painter().text(pos2(rect.left() + 8.0, rect.center().y), Align2::LEFT_CENTER, text, font, ui.visuals().text_color());
}

/// Gewöhnlicher Eintrag; `true`: angeklickt, das Menü geht zu.
pub fn item(ui: &mut Ui, icon: impl Icon, text: &str) -> bool {
    Item::new(icon, text).show(ui)
}

/// Eintrag mit Tastenkürzel oder ausgegraut.
pub struct Item<'a, I> {
    icon: I,
    text: &'a str,
    key: &'a str,
    enabled: bool,
    why: Option<&'a str>,
    right: Option<&'a dyn Icon>,
    stay: bool,
}

impl<'a, I: Icon> Item<'a, I> {
    pub fn new(icon: I, text: &'a str) -> Item<'a, I> {
        Item { icon, text, key: "", enabled: true, why: None, right: None, stay: false }
    }

    /// Tastenkürzel, nur zum Ansehen; drücken muss es das Programm selbst.
    pub fn key(self, key: &'a str) -> Self {
        Item { key, ..self }
    }

    pub fn enabled(self, enabled: bool) -> Self {
        Item { enabled, ..self }
    }

    /// Mit Grund ausgegraut, er steht beim Überfahren da. `None`: bedienbar.
    pub fn why(self, why: Option<&'a str>) -> Self {
        Item { why, ..self }
    }

    /// Zweites Symbol am rechten Rand, statt eines Tastenkürzels.
    pub fn right(self, icon: &'a dyn Icon) -> Self {
        Item { right: Some(icon), ..self }
    }

    /// Das Menü bleibt nach dem Klick offen; sein Untermenü muss dazu mit [`submenu_with`] entstehen.
    pub fn stay(self) -> Self {
        Item { stay: true, ..self }
    }

    pub fn show(self, ui: &mut Ui) -> bool {
        let (clicked, resp) = self.row(ui);
        if clicked && !self.stay {
            ui.close();
        }
        if let Some(w) = self.why {
            resp.on_hover_text(w);
        }
        clicked
    }

    fn row(&self, ui: &mut Ui) -> (bool, egui::Response) {
        let (text, shortcut) = (self.text, self.key);
        // Auch ausgegraut, wenn der ganze Bereich gesperrt ist (`add_enabled_ui`)
        let enabled = self.enabled && self.why.is_none() && ui.is_enabled();
        let font = egui::TextStyle::Button.resolve(ui.style());
        let key_w = if shortcut.is_empty() { 0.0 } else { ui.painter().layout_no_wrap(shortcut.to_string(), font.clone(), Color32::BLACK).size().x + 30.0 };
        let w = menu_row_width(ui, ui.painter().layout_no_wrap(text.to_string(), font.clone(), Color32::BLACK).size().x + 50.0 + key_w + if self.right.is_some() { 24.0 } else { 0.0 });
        let (rect, resp) = ui.allocate_exact_size(vec2(w, 22.0), if enabled { Sense::click() } else { Sense::hover() });
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, enabled, text));
        let hovered = resp.hovered() && enabled;
        if hovered {
            ui.painter().rect(rect, 0.0, ui.visuals().widgets.hovered.weak_bg_fill, Stroke::new(1.0, ui.visuals().selection.bg_fill.gamma_multiply(0.6)), StrokeKind::Inside);
        }
        self.icon.paint(ui.painter(), Rect::from_min_size(rect.min + vec2(4.0, 3.0), vec2(16.0, 16.0)), ui.visuals().dark_mode, enabled);
        let col = if enabled { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
        if !shortcut.is_empty() {
            ui.painter().text(pos2(rect.right() - 12.0, rect.center().y), Align2::RIGHT_CENTER, shortcut, font.clone(), col);
        }
        ui.painter().text(pos2(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, text, font, col);
        if let Some(icon) = self.right {
            icon.paint(ui.painter(), Rect::from_min_size(pos2(rect.right() - 24.0, rect.top() + 3.0), vec2(16.0, 16.0)), ui.visuals().dark_mode, enabled);
        }
        (resp.clicked() && enabled, resp)
    }
}

/// Breite einer Menüzeile: im Messdurchgang beim ersten Öffnen nur die eigene Breite (dort bietet
/// egui 600 Pixel an, sonst würde jedes Menü so breit), danach die ganze Breite des Menüs.
fn menu_row_width(ui: &Ui, natural: f32) -> f32 {
    let natural = natural.max(150.0);
    if ui.is_sizing_pass() {
        natural
    } else {
        natural.max(ui.available_width())
    }
}

/// Menüeintrag mit Untermenü: Symbol links, Pfeil rechts, aufgeklappt beim Überfahren.
/// Ausgegraut (`enabled == false` oder gesperrter Bereich) öffnet er nichts.
pub fn submenu(ui: &mut Ui, icon: impl Icon, text: &str, enabled: bool, content: impl FnOnce(&mut Ui)) {
    submenu_config(ui, icon, text, enabled, egui::PopupCloseBehavior::CloseOnClick, content);
}

/// Wie [`submenu`], mit eigener Regel, welcher Klick es schließt.
pub fn submenu_with(ui: &mut Ui, icon: impl Icon, text: &str, close: egui::PopupCloseBehavior, content: impl FnOnce(&mut Ui)) {
    submenu_config(ui, icon, text, true, close, content);
}

fn submenu_config(ui: &mut Ui, icon: impl Icon, text: &str, enabled: bool, close: egui::PopupCloseBehavior, content: impl FnOnce(&mut Ui)) {
    let enabled = enabled && ui.is_enabled();
    let font = egui::TextStyle::Button.resolve(ui.style());
    let w = menu_row_width(ui, ui.painter().layout_no_wrap(text.to_string(), font.clone(), Color32::BLACK).size().x + 70.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 22.0), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, enabled, text));
    if ui.data(|d| d.get_temp::<String>(held_id())).is_some_and(|h| h == text) {
        let id = egui::containers::menu::SubMenu::id_from_widget_id(resp.id);
        egui::containers::menu::MenuState::from_ui(ui, |state, _| state.open_item = Some(id));
    }
    let open = enabled
        && egui::containers::menu::SubMenu::new()
            .config(egui::containers::menu::MenuConfig::new().close_behavior(close))
            .show(ui, &resp, |ui| {
                ui.set_min_width(180.0);
                content(ui)
            })
            .is_some();
    if enabled && (resp.hovered() || open) {
        ui.painter().rect(rect, 0.0, ui.visuals().widgets.hovered.weak_bg_fill, Stroke::new(1.0, ui.visuals().selection.bg_fill.gamma_multiply(0.6)), StrokeKind::Inside);
    }
    icon.paint(ui.painter(), Rect::from_min_size(rect.min + vec2(4.0, 3.0), vec2(16.0, 16.0)), ui.visuals().dark_mode, enabled);
    let col = if enabled { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
    ui.painter().text(pos2(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, text, font, col);
    let arrow = Rect::from_center_size(pos2(rect.right() - 12.0, rect.center().y), vec2(12.0, 12.0));
    ui.painter().add(egui::containers::menu::SubMenuButton::arrow_shape(arrow, col));
}

/// Einträge eines geschlossenen Menüs für Screenreader melden , ohne sie zu zeichnen.
pub fn collapsed_items<R>(ui: &mut Ui, menu: &egui::InnerResponse<Option<R>>, labels: &[&str]) {
    let tree: Vec<(String, Vec<&str>)> = labels.iter().map(|l| (l.to_string(), Vec::new())).collect();
    collapsed_tree(ui, menu, &tree);
}

/// Wie `collapsed_items`, mit Untermenüs.
pub fn collapsed_tree<R>(ui: &mut Ui, menu: &egui::InnerResponse<Option<R>>, tree: &[(String, Vec<&str>)]) {
    let at = Rect::from_min_size(menu.response.rect.left_bottom(), Vec2::ZERO);
    // Den Kind-Ui immer anlegen, auch bei offenem Menü: er zählt die automatischen Kennungen der
    // Leiste weiter. Fehlte er nur bei offenem Menü, bekämen die Menüknöpfe rechts davon eine
    // andere Kennung, und ein beim Überfahren geöffnetes Menü ginge im nächsten Bild wieder zu.
    let item = |ui: &mut Ui, parent: egui::Id, i: usize, label: &str| -> egui::Id {
        let id = parent.with(("collapsed", i));
        let r = ui.interact(at, id, Sense::hover());
        let label = label.to_string();
        r.widget_info(move || egui::WidgetInfo::labeled(egui::Role::MenuItem, true, &label));
        id
    };
    let mut level1 = ui.new_child(egui::UiBuilder::new().max_rect(at).accessibility_parent(menu.response.id));
    if menu.inner.is_some() {
        return;
    }
    for (i, (label, subs)) in tree.iter().enumerate() {
        let id = item(&mut level1, menu.response.id, i, label);
        if !subs.is_empty() {
            let mut level2 = level1.new_child(egui::UiBuilder::new().max_rect(at).accessibility_parent(id));
            for (k, sub) in subs.iter().enumerate() {
                item(&mut level2, id, k, sub);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, Pos2};

    /// Klick auf einen Eintrag, liefert, ob er ihn gemeldet hat.
    fn clicked(why: Option<&str>) -> bool {
        let ctx = egui::Context::default();
        let frame = |events: Vec<Event>| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), events, ..Default::default() };
            let mut hit = false;
            ctx.run_ui(input, |ui| hit = Item::new((), "Speichern").key("Strg+S").why(why).show(ui)).textures_delta.clear();
            hit
        };
        frame(vec![]);
        let pos = pos2(60.0, 12.0);
        let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(vec![Event::PointerMoved(pos), button(true)]) | frame(vec![button(false)])
    }

    /// Klick auf die drei Striche klappt das Menü auf.
    #[test]
    fn hamburger_opens() {
        let ctx = egui::Context::default();
        let frame = |events: Vec<Event>| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(340.0, 300.0))), events, ..Default::default() };
            let (mut open, mut pos) = (false, Pos2::ZERO);
            ctx.run_ui(input, |ui| pos = hamburger(ui, |_| open = true).rect.center()).textures_delta.clear();
            (open, pos)
        };
        frame(vec![]);
        let (open, pos) = frame(vec![]);
        assert!(!open);
        let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(vec![Event::PointerMoved(pos), button(true)]);
        frame(vec![button(false)]);
        assert!(frame(vec![]).0);
    }

    /// Dieselben Menüs nebeneinander oder hinter dem Knopf, dort geht jedes beim Überfahren auf.
    #[test]
    fn menus_side_by_side_or_behind_one_button() {
        let config = MenuConfig::new();
        for single in [false, true] {
            let ctx = egui::Context::default();
            let frame = |events: Vec<Event>| {
                let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0))), events, ..Default::default() };
                let (mut at, mut open, mut button) = ([None; 2], [false; 2], None);
                let run = |ui: &mut Ui| {
                    egui::MenuBar::new().ui(ui, |ui| {
                        button = super::menus(ui, single, |ui| {
                            at[0] = Some(ui.menu_button("Datei", |_| open[0] = true).response.rect.center());
                            at[1] = Some(menu(ui, "Ansicht", &config, |_| open[1] = true).rect.center());
                        });
                    });
                };
                ctx.run_ui(input, run).textures_delta.clear();
                (at, open, button.map(|r| r.rect.center()))
            };
            let click = |pos| {
                let press = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
                for events in [vec![Event::PointerMoved(pos)], vec![press(true)], vec![press(false)], vec![]] {
                    frame(events);
                }
                frame(vec![])
            };
            frame(vec![]);
            let (at, _, button) = frame(vec![]);
            if !single {
                let [Some(file), Some(view)] = at else { panic!("beide Menüs in der Zeile: {at:?}") };
                assert!(button.is_none() && file.x < view.x && (file.y - view.y).abs() < 1.0);
                assert_eq!(click(view).1, [false, true]);
                continue;
            }
            assert_eq!(at, [None; 2], "nur der Knopf");
            let (at, open, _) = click(button.expect("Menüknopf"));
            let [Some(file), Some(view)] = at else { panic!("beide Menüs hinter dem Knopf: {at:?}") };
            assert!(open == [false; 2] && file.y < view.y, "untereinander, noch zu");
            for (pos, want) in [(file, [true, false]), (view, [false, true])] {
                for _ in 0..6 {
                    frame(vec![Event::PointerMoved(pos)]);
                }
                assert_eq!(frame(vec![]).1, want);
            }
        }
    }

    #[test]
    fn item_with_reason_takes_no_click() {
        assert!(clicked(None));
        assert!(!clicked(Some("Es ist nichts geändert.")));
    }
}
