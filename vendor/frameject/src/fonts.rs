//! Schrift des Programms (Jost aus der exe, Segoe UI oder Tahoma) und weitere von Windows, etwa für ein Terminal
//! oder einen Editor. Deren Daten kommen über GDI, so stimmen auch Schriften aus Sammeldateien
//! (`.ttc`) und nur für den Benutzer installierte.
//!
//! Im Browser gibt es keine Schriften von Windows, dort steht für Segoe UI ein, was [`browser_segoe`] bekommt.
//!
//! Eine weitere Schrift liegt in egui unter ihrem Platz, fett mit `_bold` (`apply`).

use egui::{FontData, FontFamily};
use skrifa::MetadataProvider;
use std::sync::Arc;

/// Schriften, die in Windows installiert sind.
#[cfg(windows)]
mod gdi {
    use crate::winutil::wide;
    use windows_sys::Win32::Graphics::Gdi::*;

    /// Ganze Sammeldatei statt einer Schrift daraus ("ttcf")
    const TAG_TTC: u32 = u32::from_le_bytes(*b"ttcf");

    fn from_wide(b: &[u16]) -> String {
        String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
    }

    /// Gerätekontext mit einer Schrift darin, räumt beides auf.
    pub struct FontDc {
        dc: HDC,
        font: HFONT,
        old: HGDIOBJ,
    }

    impl FontDc {
        /// `None`, wenn Windows die Familie nicht hat und eine andere nähme.
        pub fn new(family: &str, bold: bool) -> Option<FontDc> {
            let name = wide(family);
            if family.trim().is_empty() || name.len() > LF_FACESIZE as usize {
                return None;
            }
            let weight = if bold { FW_BOLD } else { FW_NORMAL };
            unsafe {
                let dc = CreateCompatibleDC(std::ptr::null_mut());
                if dc.is_null() {
                    return None;
                }
                let font = CreateFontW(-16, 0, 0, 0, weight as i32, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_TT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, DEFAULT_QUALITY as u32, (DEFAULT_PITCH | FF_DONTCARE) as u32, name.as_ptr());
                let old = SelectObject(dc, font);
                let me = FontDc { dc, font, old };
                let mut got = [0u16; 64];
                GetTextFaceW(dc, got.len() as i32, got.as_mut_ptr());
                let (got, want) = (from_wide(&got).to_lowercase(), family.to_lowercase());
                // Die Aufzählung kürzt Namen auf 31 Zeichen, hier kommt der ganze
                let cut = name.len() == LF_FACESIZE as usize && got.starts_with(&want);
                (got == want || cut).then_some(me)
            }
        }

        fn size(&self, tag: u32) -> Option<u32> {
            let n = unsafe { GetFontData(self.dc, tag, 0, std::ptr::null_mut(), 0) };
            (n != GDI_ERROR as u32 && n > 0).then_some(n)
        }

        fn read(&self, tag: u32) -> Option<Vec<u8>> {
            let n = self.size(tag)?;
            let mut v = vec![0u8; n as usize];
            (unsafe { GetFontData(self.dc, tag, 0, v.as_mut_ptr().cast(), n) } == n).then_some(v)
        }

        /// Datei und Nummer der Schrift darin. In einer Sammeldatei liefert GDI ohne `ttcf` die Daten
        /// ab dem Kopf der Schrift: der Unterschied der Größen ist ihr Platz in der Datei.
        pub fn file(&self) -> Option<(Vec<u8>, u32)> {
            let Some(all) = self.size(TAG_TTC) else { return Some((self.read(0)?, 0)) };
            let at = all.checked_sub(self.size(0)?)?;
            let data = self.read(TAG_TTC)?;
            let be = |o: usize| data.get(o..o + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
            let index = (0..be(8)?).find(|i| be(12 + 4 * *i as usize) == Some(at))?;
            Some((data, index))
        }
    }

    impl Drop for FontDc {
        fn drop(&mut self) {
            unsafe {
                SelectObject(self.dc, self.old);
                DeleteObject(self.font);
                DeleteDC(self.dc);
            }
        }
    }
}

/// Daten einer Schrift für egui, nur wenn sie sich lesen lässt: egui bricht sonst ab.
fn data(family: &str, bold: bool) -> Option<FontData> {
    // Jost immer aus der exe: überall da und mit lesbaren Bindestrichen
    let (bytes, index) = if family.eq_ignore_ascii_case(JOST) { (jost(bold), 0) } else { installed(family, bold)? };
    data_from(bytes, index, bold)
}

#[cfg(windows)]
fn installed(family: &str, bold: bool) -> Option<(Vec<u8>, u32)> {
    gdi::FontDc::new(family, bold)?.file()
}

#[cfg(not(windows))]
fn installed(family: &str, bold: bool) -> Option<(Vec<u8>, u32)> {
    (family == UI_FONTS[1]).then(|| BROWSER_SEGOE.get().map(|f| (f[bold as usize].to_vec(), 0))).flatten()
}

#[cfg(not(windows))]
static BROWSER_SEGOE: std::sync::OnceLock<[&'static [u8]; 2]> = std::sync::OnceLock::new();

/// Im Browser: normale und fette Schrift, die für Segoe UI einsteht, etwa Selawik. Vor allem anderen aufrufen.
#[cfg(not(windows))]
pub fn browser_segoe(normal: &'static [u8], bold: &'static [u8]) {
    let _ = BROWSER_SEGOE.set([normal, bold]);
}

fn data_from(bytes: Vec<u8>, index: u32, bold: bool) -> Option<FontData> {
    let font = skrifa::FontRef::from_index(&bytes, index).ok()?;
    font.charmap().map('a')?;
    let wght = bold && font.axes().iter().any(|a| a.tag() == skrifa::Tag::new(b"wght"));
    let m = font.metrics(skrifa::instance::Size::new(1.0), skrifa::instance::LocationRef::default());
    let shift = y_shift(m.ascent, m.descent, m.cap_height.filter(|c| *c > 0.0).unwrap_or(0.7));
    let mut d = FontData::from_owned(bytes);
    d.index = index;
    d.tweak.y_offset_factor = shift;
    if wght {
        d.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", 700.0)]);
    }
    Some(d)
}

/// Wie weit die Buchstaben nach unten müssen (Anteil der Schriftgröße, Maße ebenso), damit
/// Großbuchstaben in der Zeile so stehen wie bei Segoe UI, also neben dem Symbol.
fn y_shift(ascent: f32, descent: f32, cap: f32) -> f32 {
    let low = |a: f32, d: f32, c: f32| (c - a - d) / 2.0;
    low(ascent, descent, cap) - low(SEGOE_LINE.0, SEGOE_LINE.1, 0.7)
}

/// Wählbare Schriften des Programms, die erste ist Standard. Jost
/// liegt in der exe, Segoe UI und Tahoma bringt Windows mit.
pub const UI_FONTS: [&str; 3] = [JOST, "Segoe UI", TAHOMA];
pub const JOST: &str = "Jost";
pub const TAHOMA: &str = "Tahoma";
/// Jost hat kleinere Buchstaben als Segoe UI, damit wirkt sie gleich groß
const JOST_SCALE: f32 = 1.08;
const UI: &str = "ui";
const UI_BOLD: &str = "ui_bold";

/// Lädt die Schriften und stellt die des Programms ein (Name aus [`UI_FONTS`], Unbekanntes ist der
/// Standard). Beim Start und nach jedem Wechsel aufrufen, gilt ab dem nächsten Bild; weitere Schriften
/// aus [`apply`] bleiben.
pub fn install(ctx: &egui::Context, setting: &str) {
    let id = egui::Id::unique("frameject_fonts");
    let mut defs = if ctx.data(|d| d.get_temp::<bool>(id)).is_some() { ctx.fonts(|f| f.definitions().clone()) } else { font_definitions() };
    set_ui(&mut defs, setting);
    set(ctx, defs);
}

/// Eigene Zusammenstellung einstellen, aus [`font_definitions`], [`set_ui`] und [`put`]. Ein späteres
/// [`install`] tauscht darin nur die Schrift des Programms, weitere Familien bleiben.
pub fn set(ctx: &egui::Context, defs: egui::FontDefinitions) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("frameject_fonts"), true));
    ctx.set_fonts(defs);
}

/// Segoe UI, normal und fett; die gewählte Schrift des Programms kommt mit [`set_ui`] davor.
pub fn font_definitions() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    for (name, file) in [("segoe", "segoeui.ttf"), ("segoe_bold", "segoeuib.ttf")] {
        // Die fette fällt auf die normale zurück: ohne die normale bräche egui an ihr ab
        if name == "segoe_bold" && !fonts.font_data.contains_key("segoe") {
            break;
        }
        if let Some(data) = windows_font(file) {
            fonts.font_data.insert(name.to_string(), Arc::new(data));
            if name == "segoe" {
                fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, name.to_string());
            } else {
                fonts.families.insert(egui::FontFamily::Name("bold".into()), vec![name.to_string(), "segoe".to_string()]);
            }
        }
    }
    if !fonts.families.contains_key(&egui::FontFamily::Name("bold".into())) {
        let prop = fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
        fonts.families.insert(egui::FontFamily::Name("bold".into()), prop);
    }
    fonts
}

/// Im Browser kommt nur Segoe UI, als Ersatz aus [`browser_segoe`].
#[cfg(not(windows))]
fn windows_font(file: &str) -> Option<FontData> {
    let bold = ["segoeui.ttf", "segoeuib.ttf"].iter().position(|f| *f == file)?;
    BROWSER_SEGOE.get().map(|f| FontData::from_static(f[bold]))
}

/// Datei aus dem Schriftordner von Windows.
#[cfg(windows)]
fn windows_font(file: &str) -> Option<FontData> {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    std::fs::read(std::path::Path::new(&windir).join("Fonts").join(file)).ok().map(FontData::from_owned)
}

/// Normal und fett für [`set_ui`]; `None` heißt Segoe UI, auch wenn Windows kein Tahoma hat.
fn ui_font(setting: &str) -> Option<[FontData; 2]> {
    if setting == UI_FONTS[1] {
        return None;
    }
    if setting == TAHOMA {
        // Mit ihren eigenen Maßen, die Zeilen sind etwas niedriger als bei Segoe UI
        let normal = windows_font("tahoma.ttf")?;
        let bold = windows_font("tahomabd.ttf").unwrap_or_else(|| normal.clone());
        return Some([normal, bold]);
    }
    let jost = |bold| {
        let mut bytes = jost(bold);
        segoe_lines(&mut bytes);
        let mut d = data_from(bytes, 0, bold)?;
        d.tweak.scale = JOST_SCALE;
        Some(d)
    };
    Some([jost(false)?, jost(true)?])
}

/// Schrift des Programms: Jost oder Tahoma vor allem, was bisher galt, sonst nur das. Auch die Ketten
/// weiterer Schriften nehmen sie als Ersatz.
pub fn set_ui(defs: &mut egui::FontDefinitions, setting: &str) {
    defs.font_data.remove(UI);
    defs.font_data.remove(UI_BOLD);
    let font = ui_font(setting);
    let on = font.is_some();
    if let Some([normal, bold]) = font {
        defs.font_data.insert(UI.into(), Arc::new(normal));
        defs.font_data.insert(UI_BOLD.into(), Arc::new(bold));
    }
    let bold = FontFamily::Name("bold".into());
    for (family, chain) in defs.families.iter_mut() {
        chain.retain(|n| n != UI && n != UI_BOLD);
        if !on {
            continue;
        }
        if *family == bold {
            chain.insert(0, UI_BOLD.into());
        } else if *family == FontFamily::Proportional {
            chain.insert(0, UI.into());
        } else if let Some(at) = chain.iter().position(|n| n == "segoe") {
            chain.insert(at, UI.into());
        }
    }
}

/// Jost aus der exe.
fn jost(bold: bool) -> Vec<u8> {
    let mut v = if bold { &include_bytes!("../assets/jost/Jost-Bold.ttf")[..] } else { &include_bytes!("../assets/jost/Jost-Regular.ttf")[..] }.to_vec();
    widen_hyphen(&mut v);
    v
}

fn u16_at(font: &[u8], at: usize) -> Option<u16> {
    font.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]))
}

/// Anfang einer Tabelle in der Schriftdatei.
fn table(font: &[u8], tag: &[u8; 4]) -> Option<usize> {
    let at = (0..u16_at(font, 4)? as usize).map(|i| 12 + 16 * i).find(|o| font.get(*o..o + 4) == Some(tag))?;
    Some(u32::from_be_bytes(font.get(at + 8..at + 12)?.try_into().ok()?) as usize)
}

/// Ober- und Unterlänge von Segoe UI, Anteile der Schriftgröße
const SEGOE_LINE: (f32, f32) = (1.079, -0.251);

/// Zeilen so hoch wie bei Segoe UI: Jost bringt ein Sechstel mehr mit, damit wüchsen alle Dialoge und
/// ragten auf kleinen Bildschirmen hinaus. Gilt nur für die Schrift des Programms (`JOST_SCALE`).
fn segoe_lines(font: &mut [u8]) {
    let Some(upm) = table(font, b"head").and_then(|h| u16_at(font, h + 18)) else { return };
    // Beide Stellen, an denen die Maße stehen; welche gilt, sagt ein Schalter in OS/2
    for at in [table(font, b"hhea").map(|t| t + 4), table(font, b"OS/2").map(|t| t + 68)].into_iter().flatten() {
        for (i, part) in [SEGOE_LINE.0, SEGOE_LINE.1, 0.0].into_iter().enumerate() {
            if let Some(b) = font.get_mut(at + 2 * i..at + 2 * i + 2) {
                b.copy_from_slice(&((part / JOST_SCALE * upm as f32).round() as i16).to_be_bytes());
            }
        }
    }
}

/// Der Bindestrich von Jost füllt seinen Platz ganz aus: "--" sähe aus wie ein Strich ("-rw-r--r--",
/// "--option"). Er bekommt links und rechts Luft. Bei unerwartetem Aufbau bleibt alles, wie es ist.
fn widen_hyphen(font: &mut [u8]) {
    /// in Tausendstel der Schriftgröße
    const AIR: u32 = 45;
    let Some(glyph) = skrifa::FontRef::new(font).ok().and_then(|f| f.charmap().map('-')).map(|g| g.to_u32() as usize) else { return };
    let wide = |f: &[u8]| {
        let (metrics, head, hhea) = (table(f, b"hmtx")?, table(f, b"head")?, table(f, b"hhea")?);
        if glyph >= u16_at(f, hhea + 34)? as usize {
            return None;
        }
        let at = metrics + 4 * glyph;
        let air = (u16_at(f, head + 18)? as u32 * AIR / 1000) as u16;
        Some((at, u16_at(f, at)?.checked_add(2 * air)?, u16_at(f, at + 2)?.wrapping_add(air)))
    };
    if let Some((at, advance, left)) = wide(font) {
        font[at..at + 2].copy_from_slice(&advance.to_be_bytes());
        font[at + 2..at + 4].copy_from_slice(&left.to_be_bytes());
    }
}

/// Lädt `family` an den Platz `slot`. Gilt ab dem nächsten Bild. `false`, wenn es die Schrift hier
/// nicht gibt; dann ist der Platz leer.
pub fn apply(ctx: &egui::Context, slot: &str, family: &str) -> bool {
    let mut defs = ctx.fonts(|f| f.definitions().clone());
    let before = defs.families.len();
    let found = put(&mut defs, slot, family);
    if found || defs.families.len() != before {
        ctx.set_fonts(defs);
    }
    found
}

/// Wie [`apply`], in `defs`: `family` an den Platz `slot`, fett an `slot` mit `_bold`.
pub fn put(defs: &mut egui::FontDefinitions, slot: &str, family: &str) -> bool {
    for (name, bold) in [(slot.to_string(), false), (format!("{slot}_bold"), true)] {
        defs.font_data.remove(&name);
        defs.families.remove(&FontFamily::Name(name.clone().into()));
        let Some(d) = data(family, bold) else { continue };
        // Was der Schrift fehlt, kommt aus der des Programms
        let mut chain = vec![name.clone()];
        chain.extend(defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());
        defs.font_data.insert(name.clone(), Arc::new(d));
        defs.families.insert(FontFamily::Name(name.into()), chain);
    }
    defs.families.contains_key(&FontFamily::Name(slot.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::FontId;

    fn run(ctx: &egui::Context, add: impl FnMut(&mut egui::Ui)) {
        ctx.run_ui(egui::RawInput::default(), add).textures_delta.clear();
    }

    /// Schriften jeder Bauart lassen sich laden und zeichnen: einzeln (Arial), aus einer Sammeldatei
    /// (Cambria), variabel (Bahnschrift). Eine fehlende räumt den Platz.
    #[test]
    fn installed_fonts_draw() {
        let ctx = egui::Context::default();
        install(&ctx, UI_FONTS[1]);
        run(&ctx, |_| {});
        for n in ["arial", "Cambria", "Bahnschrift", "Consolas"] {
            assert!(apply(&ctx, "probe", n), "{n}");
            run(&ctx, |ui| {
                for slot in ["probe", "probe_bold"] {
                    let id = FontId::new(12.0, FontFamily::Name(slot.into()));
                    let w = ui.painter().layout_no_wrap("Server-01 äöüß".into(), id, egui::Color32::WHITE).size().x;
                    assert!(w > 10.0, "{n}: {w}");
                }
            });
        }
        assert!(!apply(&ctx, "probe", "Gibt es nicht 123"));
        run(&ctx, |ui| assert!(!ui.ctx().fonts(|f| f.definitions().families.contains_key(&FontFamily::Name("probe".into())))));
    }

    /// Segoe UI bleibt, wo sie ist; die Werte von Cambria Math (riesiger Zeilenabstand) auch mittig.
    #[test]
    fn letters_sit_like_segoe() {
        assert!(y_shift(1.079, -0.251, 0.7).abs() < 0.001);
        let d = data("Segoe UI", false).expect("Segoe UI");
        assert!(d.tweak.y_offset_factor.abs() < 0.01, "{}", d.tweak.y_offset_factor);
        assert!((y_shift(5.0, -5.0, 0.7) - 0.35 - 0.064).abs() < 0.001);
    }

    /// Zwei Bindestriche in Jost bleiben zwei: zwischen ihnen ist Luft, in der Datei wäre keine.
    #[test]
    fn jost_hyphens_stay_apart() {
        use skrifa::instance::{LocationRef, Size};
        for (bold, raw) in [(false, &include_bytes!("../assets/jost/Jost-Regular.ttf")[..]), (true, &include_bytes!("../assets/jost/Jost-Bold.ttf")[..])] {
            let gap = |bytes: &[u8]| {
                let f = skrifa::FontRef::new(bytes).unwrap();
                let (g, m) = (f.charmap().map('-').unwrap(), f.glyph_metrics(Size::new(1.0), LocationRef::default()));
                let b = m.bounds(g).unwrap();
                m.advance_width(g).unwrap() - (b.x_max - b.x_min)
            };
            let wide = jost(bold);
            assert!(gap(raw) < 0.05 && (gap(&wide) - gap(raw) - 0.09).abs() < 0.002, "{} -> {}", gap(raw), gap(&wide));
            assert!(wide.len() == raw.len() && wide.iter().zip(raw).filter(|(a, b)| a != b).count() <= 4, "nur der Bindestrich");
        }
        let mut junk = b"keine Schrift".to_vec();
        widen_hyphen(&mut junk);
        assert_eq!(junk, b"keine Schrift");
    }

    /// Alle Schriften hin und her, auch mit einer weiteren Schrift: jede Kette nennt nur Schriften,
    /// die es gibt (egui bräche sonst ab), und gezeichnet wird mit der gewählten.
    #[test]
    fn ui_font_switches_both_ways() {
        let ctx = egui::Context::default();
        let mut defs = font_definitions();
        put(&mut defs, "Arial", "Arial");
        let first = |d: &egui::FontDefinitions, f: FontFamily| d.families[&f][0].clone();
        let (mut widths, mut heights) = (Vec::new(), Vec::new());
        for (setting, normal, bold) in [("", UI, UI_BOLD), ("Segoe UI", "segoe", "segoe_bold"), ("Segoe UI", "segoe", "segoe_bold"), (JOST, UI, UI_BOLD), (TAHOMA, UI, UI_BOLD), (JOST, UI, UI_BOLD)] {
            set_ui(&mut defs, setting);
            assert_eq!((first(&defs, FontFamily::Proportional).as_str(), first(&defs, FontFamily::Name("bold".into())).as_str()), (normal, bold));
            assert_eq!(first(&defs, FontFamily::Name("Arial".into())), "Arial", "die weitere behält ihren Platz");
            for (f, chain) in &defs.families {
                assert!(chain.iter().all(|n| defs.font_data.contains_key(n)), "{f:?}: {chain:?}");
                assert!(chain.iter().filter(|n| *n == UI || *n == UI_BOLD).count() <= 1, "{f:?}: {chain:?}");
            }
            ctx.set_fonts(defs.clone());
            run(&ctx, |ui| {
                let size = |f: FontId| ui.painter().layout_no_wrap("Verbindungen".into(), f, egui::Color32::WHITE).size();
                widths.push(size(FontId::proportional(12.0)).x);
                heights.push([9.0, 12.0, 13.0, 16.0, 20.0].map(|s| [size(FontId::proportional(s)).y, size(crate::theme::bold(s)).y]));
            });
        }
        let tahoma = heights.remove(4);
        assert!(heights.windows(2).all(|h| h[0] == h[1]), "gleich hohe Zeilen, sonst wachsen die Dialoge: {heights:?}");
        assert!(tahoma.as_flattened().iter().zip(heights[0].as_flattened()).all(|(t, h)| t <= h), "Tahoma nie höher: {tahoma:?}");
        assert!(widths[0] != widths[1] && widths[1] == widths[2] && widths[0] == widths[3] && widths[0] == widths[5], "{widths:?}");
        assert!(widths[4] != widths[0] && widths[4] != widths[1], "{widths:?}");
    }
}
