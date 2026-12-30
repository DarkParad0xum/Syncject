//! Themes und das Aussehen dazu: flache Leisten, feine Linien, kleine Rundungen, bunte Symbole.

mod art;
mod icons;
mod parts;
mod themes;

pub use art::{paint_art, Art, ALL as ALL_ART};
pub use icons::{chevron, sort_arrow};
pub use parts::{mark, tab, tab_strip, tool_button, tool_sep};
pub use themes::THEMES;

use egui::{Color32, CornerRadius, Stroke};

pub const RADIUS_CONTROL: u8 = 3;
pub const RADIUS_WINDOW: u8 = 3;

/// Farben je Rolle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tokens {
    pub dark: bool,
    /// Leisten, Dialoge, Spaltenköpfe
    pub chrome: Color32,
    /// Leiste hinter den Reitern, Dialogkopf
    pub strip: Color32,
    /// Listen und Eingabefelder
    pub surface: Color32,
    /// Menüs
    pub raised: Color32,
    /// Text
    pub text: Color32,
    /// Nebentext
    pub weak: Color32,
    /// Symbole, Spaltentitel
    pub icon: Color32,
    /// Rahmen um Listen und Felder
    pub border: Color32,
    /// Rahmen um Knöpfe
    pub button_border: Color32,
    /// Trennlinien zwischen Bereichen
    pub split: Color32,
    /// feine Linien in Leisten
    pub line: Color32,
    /// Linien in Listen
    pub grid: Color32,
    /// Auswahl in der aktiven Liste
    pub select: Color32,
    /// Auswahl ohne Fokus
    pub select_off: Color32,
    /// Zeile unter der Maus
    pub hover: Color32,
    /// Knopf unter der Maus
    pub control_hover: Color32,
    /// Knopf gedrückt
    pub control_pressed: Color32,
    /// Knopf
    pub button: Color32,
    /// Akzent
    pub accent: Color32,
    /// farbiger Text
    pub link: Color32,
    /// Fehler
    pub danger: Color32,
    /// Hintergrund von Fehlern
    pub error_bg: Color32,
    /// Fortschritt
    pub progress: Color32,
    /// Rollbalken
    pub scroll_thumb: Color32,
    /// Bahn des Rollbalkens
    pub scroll_track: Color32,
    /// Rahmen um Menüs und Fenster
    pub menu_border: Color32,
}

/// Das helle und das dunkle Theme ab Werk.
pub const LIGHT: Tokens = themes::KIESEL;
pub const DARK: Tokens = themes::SCHIEFER;

/// Das helle "Klassisch". Das dunkle ist kein Theme, sondern `theme::CLASSIC`.
pub const CLASSIC_LIGHT: &str = "klassisch";

/// Ein Theme, hell oder dunkel ([`Tokens::dark`]).
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    /// Bleibt gleich, zum Speichern in den Einstellungen.
    pub id: &'static str,
    /// Eigenname für die Auswahl, wird nicht übersetzt.
    pub name: &'static str,
    pub tokens: Tokens,
}

/// Die hellen oder die dunklen Themes, der Standard vorn.
pub fn themes(dark: bool) -> impl Iterator<Item = &'static Theme> {
    THEMES.iter().filter(move |t| t.tokens.dark == dark)
}

pub fn theme(id: &str) -> Option<&'static Theme> {
    THEMES.iter().find(|t| t.id == id)
}

/// Kontrast nach WCAG, 1 bis 21.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let lum = |c: Color32| {
        let f = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// `c`, nur so weit aufgehellt oder abgedunkelt, dass es auf `bg` lesbar ist (4,5:1).
pub fn readable(c: Color32, bg: Color32) -> Color32 {
    let end = if contrast(Color32::WHITE, bg) > contrast(Color32::BLACK, bg) { 255.0 } else { 0.0 };
    let toward = |v: u8, k: f32| (v as f32 + (end - v as f32) * k).round() as u8;
    (0..=20)
        .map(|i| i as f32 / 20.0)
        .map(|k| Color32::from_rgb(toward(c.r(), k), toward(c.g(), k), toward(c.b(), k)))
        .find(|x| contrast(*x, bg) >= 4.5)
        .unwrap_or(Color32::from_gray(end as u8))
}

/// Stellt die Bedienelemente von egui um. Schriftgrößen und Abstände bleiben, wie sie sind.
pub fn apply(style: &mut egui::Style, t: &Tokens) {
    style.visuals = if t.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    let v = &mut style.visuals;
    v.panel_fill = t.chrome;
    v.window_fill = t.chrome;
    v.extreme_bg_color = t.surface;
    v.text_edit_bg_color = Some(t.surface);
    v.faint_bg_color = t.grid;
    v.hyperlink_color = t.link;
    v.selection.bg_fill = t.select;
    // Rand im Feld mit Fokus, aber auch die Schrift auf der Auswahl
    v.selection.stroke = Stroke::new(1.0, readable(t.accent, t.select));
    let w = &mut v.widgets;
    for (s, fill, edge) in [
        (&mut w.noninteractive, t.chrome, t.split),
        (&mut w.inactive, t.button, t.button_border),
        (&mut w.hovered, t.control_hover, t.button_border),
        (&mut w.active, t.control_pressed, t.button_border),
        (&mut w.open, t.control_pressed, t.button_border),
    ] {
        s.bg_fill = fill;
        s.weak_bg_fill = fill;
        s.bg_stroke = Stroke::new(1.0, edge);
        s.fg_stroke = Stroke::new(1.0, t.text);
        s.corner_radius = CornerRadius::same(RADIUS_CONTROL);
        s.expansion = 0.0;
    }
    // Kästchen und Schieber liegen auf der Leiste und heben sich wie Felder ab
    w.inactive.bg_fill = t.surface;
    v.window_corner_radius = CornerRadius::same(RADIUS_WINDOW);
    v.menu_corner_radius = CornerRadius::same(RADIUS_CONTROL + 1);
    v.window_stroke = Stroke::new(1.0, t.menu_border);
    let shade = |a: u8| Color32::from_black_alpha(a);
    v.window_shadow = egui::epaint::Shadow { offset: [0, 6], blur: 20, spread: 0, color: shade(if t.dark { 110 } else { 45 }) };
    v.popup_shadow = egui::epaint::Shadow { offset: [0, 3], blur: 10, spread: 0, color: shade(if t.dark { 100 } else { 38 }) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_names_are_unique() {
        for (i, t) in THEMES.iter().enumerate() {
            assert!(!THEMES[..i].iter().any(|o| o.id == t.id || o.name == t.name), "{} doppelt", t.id);
            assert!(t.id.chars().all(|c| c.is_ascii_lowercase()), "{}: steht so in den Einstellungen", t.id);
        }
        assert!(theme("gibt-es-nicht").is_none());
        assert_eq!((themes(false).count(), themes(true).count()), (8, 7));
        assert_eq!((themes(false).next().unwrap().tokens, themes(true).next().unwrap().tokens), (LIGHT, DARK));
    }

    /// Keine zwei Themes einer Reihe sehen sich zum Verwechseln ähnlich.
    #[test]
    fn themes_differ() {
        for dark in [false, true] {
            let all: Vec<_> = themes(dark).collect();
            for (i, a) in all.iter().enumerate() {
                for b in &all[..i] {
                    let far = [(a.tokens.chrome, b.tokens.chrome), (a.tokens.surface, b.tokens.surface), (a.tokens.select, b.tokens.select)]
                        .iter()
                        .map(|(x, y)| (0..3).map(|k| x[k].abs_diff(y[k]) as u32).max().unwrap())
                        .max()
                        .unwrap();
                    assert!(far >= 14, "{} und {}: {far}", a.id, b.id);
                }
            }
        }
    }

    #[test]
    fn readable_keeps_good_colors_and_fixes_bad_ones() {
        let green = Color32::from_rgb(0, 0x80, 0);
        assert_eq!(readable(green, Color32::WHITE), green);
        for bg in [Color32::BLACK, Color32::from_gray(0x45), Color32::from_gray(0x77), Color32::from_gray(0xb0), Color32::WHITE] {
            for c in [Color32::BLACK, Color32::BLUE, Color32::RED, Color32::YELLOW, Color32::WHITE, bg] {
                assert!(contrast(readable(c, bg), bg) >= 4.5, "{c:?} auf {bg:?}");
            }
        }
    }

    #[test]
    fn selected_text_is_readable() {
        for t in THEMES {
            let mut s = egui::Style::default();
            apply(&mut s, &t.tokens);
            let c = contrast(s.visuals.selection.stroke.color, s.visuals.selection.bg_fill);
            assert!(c >= 4.5, "{}: {c:.2}", t.name);
        }
    }

    #[test]
    fn text_is_readable_on_every_background() {
        for (name, t) in THEMES.iter().map(|t| (t.name, &t.tokens)) {
            for (what, fg, bg) in [
                ("Leiste", t.text, t.chrome),
                ("Liste", t.text, t.surface),
                ("Menü", t.text, t.raised),
                ("Auswahl", t.text, t.select),
                ("Auswahl ohne Fokus", t.text, t.select_off),
                ("Fortschritt", t.text, t.progress),
                ("Nebentext", t.weak, t.chrome),
                ("Nebentext im Reiter", t.weak, t.strip),
                ("Fehler", t.danger, t.surface),
                ("Fehlerzeile", t.danger, t.error_bg),
                ("farbiger Text", t.link, t.surface),
            ] {
                let c = contrast(fg, bg);
                assert!(c >= 4.5, "{name}, {what}: {c:.2}");
            }
        }
    }
}
