//! Gemeinsames Grundgerüst für egui-Programme unter Windows: Fenster, Titelleiste, Themes, Schrift,
//! Symbole, Menüs, Dialoge, Absturzbericht und Bildschirmfotos. Alles Fachliche, auch das Speichern von
//! Einstellungen, bleibt im Programm. Einstieg: das Programm in `vorlage`.
//!
//! Themes, Schrift, Menüs und Dialoge laufen auch im Browser (wasm, dort mit eframe), damit ein Webinterface
//! genauso aussieht. Fenster, Zeichenkern und alles um Windows gibt es dort nicht.

pub mod about;
#[cfg(windows)]
pub mod copy;
#[cfg(windows)]
pub mod crash;
pub mod dialog;
pub mod fonts;
pub mod i18n;
pub mod icon;
pub mod look;
pub mod menu;
#[cfg(windows)]
pub mod placement;
#[cfg(windows)]
pub mod render;
pub mod settings;
#[cfg(windows)]
pub mod shot;
#[cfg(windows)]
pub mod textmenu;
pub mod theme;
#[cfg(windows)]
pub mod titlebar;
pub mod toolbar;
pub mod tools;
pub mod ui;
pub mod view;
#[cfg(windows)]
pub mod window;
#[cfg(windows)]
pub mod winutil;

/// Lizenztexte von allem, was das Gerüst mitbringt: Rasterung und Schrift. Zeigt der Dialog
/// [`about`], sonst gehören sie als Datei neben das Programm.
pub fn licenses() -> &'static str {
    concat!(
        "# Zeichenkern\n\nAus egui_software_backend von DGriffin91, https://github.com/DGriffin91/egui_software_backend, MIT oder Apache-2.0.\n\n",
        include_str!("render/LICENSE-MIT"),
        "\n\n# Schrift Jost\n\n",
        include_str!("../assets/jost/OFL.txt"),
    )
}
