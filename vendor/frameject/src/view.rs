//! Die Punkte des Menüs "Ansicht", die in jedem Programm gleich sind: Themes, Schriftart, Schriftgröße.
//! Jeder ist ein Untermenü, wendet die Wahl gleich an und meldet mit `true`, dass das Programm sie
//! speichern soll.

use crate::i18n::t;
use crate::icon::Icon;
use crate::look::{self, Art, Tokens};
use crate::menu::{heading, menu, submenu_with, Item};
use crate::theme::{classic_tokens, Choice, ThemeMode, CLASSIC};
use egui::containers::menu::{is_in_menu, MenuConfig};
use egui::{Painter, Rect, Stroke, StrokeKind, Ui};

/// Wählbare Schriftgrößen in Prozent. Es wächst die ganze Oberfläche mit, sonst passte der Text nicht
/// mehr in Knöpfe, Zeilen und Dialoge.
pub const SIZES: [u32; 5] = [90, 100, 110, 125, 150];
pub const STANDARD_SIZE: u32 = 100;

/// Schriftgröße aus einer Einstellung, Unbekanntes ist der Standard.
pub fn known_size(percent: u32) -> u32 {
    if SIZES.contains(&percent) { percent } else { STANDARD_SIZE }
}

/// Name einer Schriftgröße im Menü.
pub fn size_name(percent: u32) -> &'static str {
    match percent {
        90 => t("Klein (90 %)", "Small (90 %)"),
        110 => t("Etwas größer (110 %)", "Slightly larger (110 %)"),
        125 => t("Groß (125 %)", "Large (125 %)"),
        150 => t("Sehr groß (150 %)", "Very large (150 %)"),
        _ => t("Normal", "Normal"),
    }
}

/// Die hellen oder die dunklen Themes (Kennung, Name): der Standard vorn, "Klassisch" direkt daneben.
pub fn themes(dark: bool) -> Vec<(&'static str, &'static str)> {
    let classic = t("Klassisch", "Classic");
    let mut list: Vec<_> = look::themes(dark).map(|l| (l.id, if l.id == look::CLASSIC_LIGHT { classic } else { l.name })).collect();
    if dark {
        list.insert(1, (CLASSIC, classic));
    }
    list
}

/// Überschrift der hellen oder der dunklen Themes.
pub fn themes_title(dark: bool) -> &'static str {
    if dark { t("Dunkle Themes", "Dark themes") } else { t("Helle Themes", "Light themes") }
}

/// Text des Schalters, mit dem je ein helles und ein dunkles Theme gilt.
pub fn system_label() -> &'static str {
    if cfg!(windows) {
        t("Hell und dunkel wie Windows", "Light and dark like Windows")
    } else {
        t("Hell und dunkel wie der Browser", "Light and dark like the browser")
    }
}

pub fn gloss_label() -> &'static str {
    t("Leisten mit Verlauf", "Shaded bars")
}

/// Kleine Vorschau eines Themes: Leiste, Liste und eine markierte Zeile.
pub struct Swatch(Tokens);

impl Swatch {
    pub fn new(id: &str) -> Swatch {
        Swatch(look::theme(id).map_or_else(classic_tokens, |l| l.tokens))
    }
}

impl Icon for Swatch {
    fn paint(&self, p: &Painter, r: Rect, _dark: bool, _enabled: bool) {
        let r = Rect::from_center_size(r.center(), egui::vec2(r.width(), r.height() - 4.0));
        let part = |from: f32, to: f32| Rect::from_min_max(egui::pos2(r.left(), r.top() + r.height() * from), egui::pos2(r.right(), r.top() + r.height() * to));
        p.rect_filled(r, 0.0, self.0.surface);
        p.rect_filled(part(0.0, 0.34), 0.0, self.0.chrome);
        p.rect_filled(part(0.34, 0.67), 0.0, self.0.accent);
        p.rect_stroke(r, 0.0, Stroke::new(1.0, p.ctx().global_style().visuals.weak_text_color()), StrokeKind::Outside);
    }
}

fn tick(on: bool) -> Option<Art> {
    on.then_some(Art::Check)
}

/// "Themes": die hellen, darunter die dunklen. Das Menü bleibt nach einem Klick offen, zum Durchprobieren.
/// Untermenü mit Symbol, in einer Menüzeile ein eigenes Menü.
pub fn themes_menu(ui: &mut Ui, choice: &mut Choice) -> bool {
    let before = *choice;
    let close = egui::PopupCloseBehavior::CloseOnClickOutside;
    let list = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        // In kleinen Fenstern rollt die Liste, ein Menü kann nicht über das Fenster hinaus
        let room = (ui.ctx().content_rect().height() - 24.0).max(120.0);
        egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| {
            for dark in [false, true] {
                heading(ui, themes_title(dark));
                for (id, name) in themes(dark) {
                    if Item::new(tick(choice.shows(id, dark)), name).right(&Swatch::new(id)).stay().show(ui) {
                        choice.pick(id, dark);
                    }
                }
            }
            ui.separator();
            if Item::new(tick(choice.mode == ThemeMode::System), system_label()).stay().show(ui) {
                choice.toggle_system();
            }
            if Item::new(tick(choice.gloss), gloss_label()).stay().show(ui) {
                choice.gloss ^= true;
            }
        });
    };
    if is_in_menu(ui) {
        submenu_with(ui, Art::Palette, "Themes", close, list);
    } else {
        menu(ui, "Themes", &MenuConfig::new().close_behavior(close), list);
    }
    if *choice != before {
        choice.apply(ui.ctx());
    }
    *choice != before
}

/// "Schriftart" mit den Schriften `fonts`, gewöhnlich [`crate::fonts::UI_FONTS`]. Ein Programm mit einer
/// weiteren Schrift lädt sie nach `true` selbst.
pub fn font_menu(ui: &mut Ui, font: &mut String, fonts: &[&str]) -> bool {
    let mut picked = None;
    crate::menu::submenu(ui, Art::Font, t("Schriftart", "Font"), true, |ui| {
        for name in fonts {
            if Item::new(tick(font == name), name).show(ui) {
                picked = Some(*name);
            }
        }
    });
    let Some(name) = picked.filter(|n| font != n) else { return false };
    *font = name.into();
    crate::fonts::install(ui.ctx(), name);
    true
}

/// "Schriftgröße": die Oberfläche wächst mit, das Fenster ebenso (`WindowOptions::text_size` beim Start).
pub fn size_menu(ui: &mut Ui, percent: &mut u32) -> bool {
    let mut picked = None;
    crate::menu::submenu(ui, Art::Rename, t("Schriftgröße", "Font size"), true, |ui| {
        for p in SIZES {
            if Item::new(tick(known_size(*percent) == p), size_name(p)).show(ui) {
                picked = Some(p);
            }
        }
    });
    let Some(p) = picked.filter(|p| percent != p) else { return false };
    *percent = p;
    #[cfg(windows)]
    crate::window::request_text_size(ui.ctx(), p);
    #[cfg(not(windows))]
    ui.ctx().set_zoom_factor(p as f32 / 100.0);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, Event, PointerButton, Pos2};

    /// Ein Fenster mit dem Menü "Ansicht" darin, bedient über die Namen der Einträge.
    struct Bench {
        ctx: egui::Context,
        choice: Choice,
        font: String,
        size: u32,
        saved: u32,
        nodes: Vec<(String, Pos2)>,
        height: f32,
        /// "Themes" steht selbst in der Zeile statt in "Ansicht"
        bar: bool,
    }

    impl Bench {
        fn new(height: f32) -> Bench {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let choice = Choice::default();
            choice.apply(&ctx);
            crate::fonts::install(&ctx, "");
            let mut b = Bench { ctx, choice, font: "Jost".into(), size: 100, saved: 0, nodes: vec![], height, bar: false };
            (0..3).for_each(|_| b.frame(vec![]));
            b
        }
        fn frame(&mut self, events: Vec<Event>) {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(700.0, self.height))), events, ..Default::default() };
            let ctx = self.ctx.clone();
            let mut out = ctx.run_ui(input, |ui| {
                if self.bar {
                    self.saved += themes_menu(ui, &mut self.choice) as u32;
                    return;
                }
                ui.menu_button("Ansicht", |ui| {
                    self.saved += themes_menu(ui, &mut self.choice) as u32;
                    self.saved += font_menu(ui, &mut self.font, &crate::fonts::UI_FONTS) as u32;
                    self.saved += size_menu(ui, &mut self.size) as u32;
                });
            });
            out.textures_delta.clear();
            let tree = out.platform_output.accesskit_update.unwrap();
            self.nodes = tree.nodes.iter().filter_map(|(_, n)| Some((n.label().or(n.value())?.to_string(), n.bounds()?))).map(|(l, b)| (l, pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32))).collect();
        }
        fn find(&self, name: &str) -> Option<Pos2> {
            self.nodes.iter().find(|n| n.0 == name).map(|n| n.1)
        }
        fn click(&mut self, name: &str) {
            let pos = self.find(name).unwrap_or_else(|| panic!("{name} fehlt"));
            let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
            self.frame(vec![Event::PointerMoved(pos), button(true)]);
            self.frame(vec![button(false)]);
            (0..3).for_each(|_| self.frame(vec![]));
        }
    }

    /// Themes gelten sofort und lassen sich ohne neues Öffnen durchprobieren.
    #[test]
    fn themes_stay_open() {
        let mut b = Bench::new(700.0);
        b.click("Ansicht");
        b.click("Themes");
        let y = |b: &Bench, n: &str| b.find(n).unwrap_or_else(|| panic!("{n} fehlt")).y;
        assert!(y(&b, "Helle Themes") < y(&b, "Kiesel") && y(&b, "Sandstein") < y(&b, "Dunkle Themes") && y(&b, "Dunkle Themes") < y(&b, "Schiefer"));
        b.click("Glut");
        assert_eq!((b.choice.id(), b.saved), ("glut", 1));
        assert_eq!(crate::theme::current(&b.ctx).look.map(|l| l.id), Some("glut"));
        b.click("Koralle");
        assert_eq!((b.choice.id(), b.choice.dark, b.saved), ("koralle", "glut", 2));
        b.click(system_label());
        assert_eq!(b.choice.mode, ThemeMode::System);
        b.click(gloss_label());
        assert!(!b.choice.gloss && b.saved == 4);
    }

    /// Als eigenes Menü in einer Zeile dieselbe Liste, sie bleibt auch dort offen.
    #[test]
    fn themes_in_a_bar() {
        let mut b = Bench::new(700.0);
        b.bar = true;
        b.frame(vec![]);
        b.click("Themes");
        b.click("Glut");
        b.click("Koralle");
        assert_eq!((b.choice.id(), b.choice.dark, b.saved), ("koralle", "glut", 2));
    }

    #[test]
    fn font_and_size_close_the_menu() {
        let mut b = Bench::new(700.0);
        b.click("Ansicht");
        b.click("Schriftart");
        b.click("Segoe UI");
        assert_eq!((b.font.as_str(), b.saved), ("Segoe UI", 1));
        assert!(b.find("Themes").is_none(), "Menü ist zu");
        b.click("Ansicht");
        b.click("Schriftgröße");
        b.click(size_name(125));
        assert_eq!((b.size, b.saved), (125, 2));
        assert_eq!(crate::window::take_text_size(&b.ctx), Some(125));
    }

    /// In einem niedrigen Fenster bleibt das Menü im Fenster.
    #[test]
    fn themes_fit_small_window() {
        let mut b = Bench::new(300.0);
        b.click("Ansicht");
        b.click("Themes");
        assert!(b.find("Kiesel").is_some_and(|p| p.y < 300.0));
        let area = b.ctx.memory(|m| m.areas().visible_layer_ids().iter().filter_map(|l| m.area_rect(l.id)).map(|r| r.height()).fold(0.0, f32::max));
        assert!(area <= 300.0, "{area}");
    }

    #[test]
    fn sizes() {
        assert_eq!([0, 90, 101, 150, 9999].map(known_size), [100, 90, 100, 150, 100]);
    }
}
