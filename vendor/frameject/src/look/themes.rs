//! Die Themes. Jedes hat wenige Grundtöne, alle weiteren Farben rechnen [`light`] und [`dark`] daraus.
//! Ein neues Theme braucht deshalb nur eine Zeile; ob sein Text überall lesbar ist, sagen die Tests.

use super::{Theme, Tokens};
use egui::Color32;

const WHITE: u32 = 0xffffff;
const BLACK: u32 = 0x000000;

/// `a`, zu `percent` Hundertsteln mit `b` gemischt.
const fn mix(a: u32, b: u32, percent: u32) -> u32 {
    const fn channel(a: u32, b: u32, percent: u32, shift: u32) -> u32 {
        let (a, b) = ((a >> shift) & 0xff, (b >> shift) & 0xff);
        ((a * (100 - percent) + b * percent + 50) / 100) << shift
    }
    channel(a, b, percent, 16) | channel(a, b, percent, 8) | channel(a, b, percent, 0)
}

const fn c(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Grundtöne eines Themes.
struct Tones {
    /// Leisten und Dialoge
    chrome: u32,
    /// Listen und Felder
    surface: u32,
    text: u32,
    accent: u32,
    /// Anteil des Akzents in der Auswahl, in Prozent
    select: u32,
    link: u32,
    danger: u32,
}

const fn light(t: Tones) -> Tokens {
    let Tones { chrome, surface, text, accent, select, link, danger } = t;
    Tokens {
        dark: false,
        chrome: c(chrome),
        strip: c(mix(chrome, text, 7)),
        surface: c(surface),
        raised: c(mix(chrome, WHITE, 50)),
        text: c(text),
        weak: c(mix(text, chrome, 28)),
        icon: c(mix(text, chrome, 18)),
        border: c(mix(chrome, text, 24)),
        button_border: c(mix(chrome, text, 27)),
        split: c(mix(chrome, text, 19)),
        line: c(mix(chrome, text, 12)),
        grid: c(mix(surface, text, 4)),
        select: c(mix(surface, accent, select)),
        select_off: c(mix(surface, text, 14)),
        hover: c(mix(surface, text, 6)),
        control_hover: c(mix(chrome, text, 8)),
        control_pressed: c(mix(chrome, text, 16)),
        button: c(mix(chrome, WHITE, 50)),
        accent: c(accent),
        link: c(link),
        danger: c(danger),
        error_bg: c(mix(surface, danger, 9)),
        progress: c(mix(surface, accent, select + 12)),
        scroll_thumb: c(mix(chrome, text, 22)),
        scroll_track: c(mix(chrome, WHITE, 15)),
        menu_border: c(mix(chrome, text, 20)),
    }
}

const fn dark(t: Tones) -> Tokens {
    let Tones { chrome, surface, text, accent, select, link, danger } = t;
    Tokens {
        dark: true,
        chrome: c(chrome),
        strip: c(mix(chrome, BLACK, 22)),
        surface: c(surface),
        raised: c(mix(chrome, WHITE, 5)),
        text: c(text),
        weak: c(mix(text, chrome, 25)),
        icon: c(mix(text, chrome, 9)),
        border: c(mix(chrome, WHITE, 14)),
        button_border: c(mix(chrome, WHITE, 21)),
        split: c(mix(chrome, BLACK, 27)),
        line: c(mix(chrome, BLACK, 15)),
        grid: c(mix(surface, WHITE, 3)),
        select: c(mix(surface, accent, select)),
        select_off: c(mix(surface, WHITE, 14)),
        hover: c(mix(surface, WHITE, 6)),
        control_hover: c(mix(chrome, WHITE, 9)),
        control_pressed: c(mix(chrome, WHITE, 17)),
        button: c(mix(chrome, WHITE, 2)),
        accent: c(accent),
        link: c(link),
        danger: c(danger),
        error_bg: c(mix(surface, danger, 9)),
        progress: c(mix(surface, accent, select)),
        scroll_thumb: c(mix(chrome, WHITE, 20)),
        scroll_track: c(mix(surface, WHITE, 3)),
        menu_border: c(mix(chrome, BLACK, 24)),
    }
}

/// Alle Themes, erst die hellen, dann die dunklen; das erste jeder Reihe ist ihr Standard.
#[rustfmt::skip]
pub static THEMES: &[Theme] = &[
    Theme { id: "kiesel", name: "Kiesel", tokens: super::LIGHT },
    Theme { id: super::CLASSIC_LIGHT, name: "Klassisch", tokens: light(Tones { chrome: 0xdae1ea, surface: 0xffffff, text: 0x18212c, accent: 0xf09a2c, select: 38, link: 0x1b4f92, danger: 0xa82622 }) },
    Theme { id: "stahlblau", name: "Stahlblau", tokens: light(Tones { chrome: 0xc9d5e4, surface: 0xffffff, text: 0x14212f, accent: 0x2f74c4, select: 30, link: 0x174a8c, danger: 0xa02622 }) },
    Theme { id: "papier", name: "Papier", tokens: light(Tones { chrome: 0xf4eedf, surface: 0xfffdf5, text: 0x2b2a22, accent: 0x4d8a57, select: 28, link: 0x2c6238, danger: 0xa8322a }) },
    Theme { id: "beton", name: "Beton", tokens: light(Tones { chrome: 0xb9bbbc, surface: 0xd8dadb, text: 0x101214, accent: 0x2d74c6, select: 30, link: 0x0b4390, danger: 0x8a2a2c }) },
    Theme { id: "gletscher", name: "Gletscher", tokens: light(Tones { chrome: 0xe1ebf2, surface: 0xf4fafd, text: 0x1d262c, accent: 0x2b9fd4, select: 26, link: 0x17608a, danger: 0x9c3f48 }) },
    Theme { id: "koralle", name: "Koralle", tokens: light(Tones { chrome: 0xd1d7e0, surface: 0xe8ecf2, text: 0x1a1f28, accent: 0xd44b35, select: 28, link: 0x9f3522, danger: 0x9e2e3a }) },
    Theme { id: "sandstein", name: "Sandstein", tokens: light(Tones { chrome: 0xd7d2c7, surface: 0xffffff, text: 0x0e0d0b, accent: 0x274583, select: 28, link: 0x1c3a78, danger: 0x9c1c1c }) },
    Theme { id: "schiefer", name: "Schiefer", tokens: super::DARK },
    Theme { id: "anthrazit", name: "Anthrazit", tokens: dark(Tones { chrome: 0x313234, surface: 0x242527, text: 0xe0e1e2, accent: 0x3b8dea, select: 44, link: 0x6aaef5, danger: 0xf08085 }) },
    Theme { id: "lavendel", name: "Lavendel", tokens: dark(Tones { chrome: 0x373640, surface: 0x413f4c, text: 0xf0eff8, accent: 0x8c97e8, select: 42, link: 0xbfc6fb, danger: 0xf9b4be }) },
    Theme { id: "fjord", name: "Fjord", tokens: dark(Tones { chrome: 0x3a4455, surface: 0x2d3543, text: 0xf5f7fa, accent: 0x7dbfd0, select: 42, link: 0x92cbda, danger: 0xf0a9ae }) },
    Theme { id: "tiefsee", name: "Tiefsee", tokens: dark(Tones { chrome: 0x1b2228, surface: 0x242c33, text: 0xf4f8fa, accent: 0x36a4de, select: 46, link: 0x5cbcec, danger: 0xee9098 }) },
    Theme { id: "glut", name: "Glut", tokens: dark(Tones { chrome: 0x171a21, surface: 0x0f1218, text: 0xe1e5ec, accent: 0xee6b4f, select: 49, link: 0xf37c62, danger: 0xf07070 }) },
    Theme { id: "abendrot", name: "Abendrot", tokens: dark(Tones { chrome: 0x272d38, surface: 0x1a1f28, text: 0xe6eaf1, accent: 0xee6b4f, select: 49, link: 0xf4846b, danger: 0xf27d82 }) },
];

pub(super) const KIESEL: Tokens = light(Tones { chrome: 0xeff0f1, surface: 0xffffff, text: 0x15171a, accent: 0x3187e8, select: 25, link: 0x175fb8, danger: 0xb12b27 });
pub(super) const SCHIEFER: Tokens = dark(Tones { chrome: 0x525355, surface: 0x444547, text: 0xeff0f1, accent: 0x2f80e0, select: 57, link: 0x9fc9fd, danger: 0xffb1ae });
