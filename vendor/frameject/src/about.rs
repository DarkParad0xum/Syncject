//! Der Dialog "Über ...", in allen Programmen gleich: Symbol, Name und Version, ein Kasten für das Programm,
//! dazu die Reiter "Details" zum Kopieren und "Lizenzen".

#[cfg(feature = "brand")]
mod brand;

use crate::i18n::t;
use crate::icon::Icon;
use egui::{pos2, vec2, Align2, Color32, FontFamily, FontId, Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui};

/// Inhaltsfläche unter der Kopfleiste, ohne den Rand des Dialogs.
const BODY: egui::Vec2 = vec2(376.0, 341.0);
const ORANGE: Color32 = Color32::from_rgb(0xf5, 0xa6, 0x23);

/// Was im Dialog steht.
#[derive(Clone, Default)]
pub struct Facts {
    pub name: String,
    pub version: String,
    /// Datum des Baus, etwa "23.12.2026"; leer: keine Zeile
    pub built: String,
    /// Höchstens zwei Zeilen unter der Version
    pub lines: Vec<String>,
    /// Weitere Zeilen im Reiter "Details", etwa der Datenordner
    pub details: Vec<String>,
    /// Lizenzen des Programms selbst, vor denen des Gerüsts
    pub licenses: String,
}

impl Facts {
    /// Text des Reiters "Details", auch für die Zwischenablage.
    pub fn details_text(&self) -> String {
        let built = (!self.built.is_empty()).then(|| format!("{} {}", t("Kompiliert am", "Compiled on"), self.built));
        [format!("{} {}", self.name, self.version)]
            .into_iter()
            .chain(built)
            .chain(self.details.iter().cloned())
            .chain([if cfg!(windows) { t("Zeichnen: CPU, ohne Grafikkarte", "Drawing: CPU, no graphics card") } else { t("Zeichnen: WebGL im Browser", "Drawing: WebGL in the browser") }.into(), format!("Frameject {}, egui 0.38", env!("CARGO_PKG_VERSION"))])
            .collect::<Vec<_>>()
            .join("\r\n")
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Tab {
    #[default]
    About,
    Details,
    Licenses,
}

/// Zustand zwischen den Bildern: gewählter Reiter und das Programmsymbol in zwei Größen.
#[derive(Default)]
pub struct About {
    icon: egui::IconData,
    tab: Tab,
    logo: Option<TextureHandle>,
    small: Option<TextureHandle>,
    #[cfg(feature = "brand")]
    brand: brand::Brand,
}

struct Picture(Option<TextureHandle>);

impl Icon for Picture {
    fn paint(&self, p: &egui::Painter, r: Rect, _dark: bool, _enabled: bool) {
        if let Some(tex) = &self.0 {
            p.image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
    }
}

impl About {
    /// `icon`: Programmsymbol, am besten 256 Pixel.
    pub fn new(icon: egui::IconData) -> About {
        About { icon, ..Default::default() }
    }

    fn texture(&self, ctx: &egui::Context, points: f32) -> Option<TextureHandle> {
        Some(scaled(ctx, &image::RgbaImage::from_raw(self.icon.width, self.icon.height, self.icon.rgba.clone())?, points))
    }

    /// Zeichnet den Dialog, solange `open` gesetzt ist; X, OK, Esc und Enter schließen ihn. `add` füllt den
    /// Kasten unter der Version, mittig.
    pub fn show(&mut self, ctx: &egui::Context, open: &mut bool, facts: &Facts, add: impl FnOnce(&mut Ui)) {
        if !*open {
            return;
        }
        if self.logo.is_none() {
            (self.logo, self.small) = (self.texture(ctx, 64.0), self.texture(ctx, 16.0));
        }
        let title = format!("{} {}", t("Über", "About"), facts.name);
        let enter = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut ok = false;
        let win = egui::Window::new(&title)
            .id(egui::Id::unique("frameject_about"))
            .resizable(false)
            .order(egui::Order::Foreground)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center());
        crate::dialog::titled(ctx, win, Picture(self.small.clone()), &title, Some(open), |ui| {
            let (body, _) = ui.allocate_exact_size(BODY, Sense::hover());
            ok = self.content(ui, body.min, facts, add);
        });
        crate::dialog::block_behind(ctx);
        if ok || enter {
            *open = false;
        }
    }

    /// Reiter, Inhalt und OK. Gibt true bei OK zurück.
    fn content(&mut self, ui: &mut Ui, o: egui::Pos2, facts: &Facts, add: impl FnOnce(&mut Ui)) -> bool {
        let pal = crate::theme::current(ui.ctx());
        let at = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(o + vec2(x, y), vec2(w, h));
        let font = FontId::proportional(12.5);
        let edge = Stroke::new(1.0, pal.border);

        // Reiterkarte: der Kopf des gewählten Reiters verbindet sich mit der Fläche
        let card = at(0.0, 21.0, BODY.x, 282.0);
        ui.painter().rect(card, 0.0, pal.tree_bg, edge, StrokeKind::Inside);
        let mut x = 2.0;
        for (tab, label) in [(Tab::About, t("Über", "About")), (Tab::Details, t("Details", "Details")), (Tab::Licenses, t("Lizenzen", "Licenses"))] {
            let selected = self.tab == tab;
            let w = ui.painter().layout_no_wrap(label.into(), font.clone(), pal.text).size().x + 18.0;
            let r = if selected { at(x, 0.0, w, 22.0) } else { at(x, 2.0, w, 20.0) };
            x += w;
            let resp = ui.interact(r, ui.scope_id().with(("about_tab", label)), Sense::click());
            if resp.clicked() {
                self.tab = tab;
            }
            let fill = if selected || resp.hovered() { pal.tree_bg } else { pal.tab_inactive };
            ui.painter().rect(r, 0.0, fill, edge, StrokeKind::Inside);
            if selected {
                ui.painter().hline(r.left() + 1.0..=r.right() - 1.0, r.bottom() - 0.5, Stroke::new(1.0, pal.tree_bg));
            }
            ui.painter().text(r.center(), Align2::CENTER_CENTER, label, font.clone(), pal.text);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, label));
        }

        match self.tab {
            Tab::About => {
                Picture(self.logo.clone()).paint(ui.painter(), at(10.0, 31.0, 64.0, 64.0), pal.dark, true);
                let text = |x: f32, y: f32, s: &str, f: FontId| {
                    ui.painter().text(o + vec2(x, y), Align2::LEFT_TOP, s, f, pal.text);
                };
                text(82.0, 30.0, &facts.name, FontId::new(26.0, FontFamily::Name("bold".into())));
                // auslaufende orange Linie unter dem Namen
                let r = at(82.0, 67.0, 280.0, 2.0);
                let mut mesh = egui::Mesh::default();
                for (p, c) in [(r.left_top(), ORANGE), (r.right_top(), Color32::TRANSPARENT), (r.left_bottom(), ORANGE), (r.right_bottom(), Color32::TRANSPARENT)] {
                    mesh.colored_vertex(p, c);
                }
                mesh.add_triangle(0, 1, 2);
                mesh.add_triangle(1, 3, 2);
                ui.painter().add(egui::Shape::mesh(mesh));
                let built = (!facts.built.is_empty()).then(|| format!("{} {}", t("Kompiliert am", "Compiled on"), facts.built));
                let lines = [format!("{} {}", t("Version", "Version"), facts.version)].into_iter().chain(built).chain(facts.lines.iter().cloned());
                for (k, line) in lines.enumerate() {
                    text(82.0, 75.0 + 18.0 * k as f32, &line, font.clone());
                }
                let inner = at(10.0, 156.0, BODY.x - 20.0, 137.0);
                ui.painter().rect(inner, 0.0, pal.tree_bg, edge, StrokeKind::Inside);
                ui.scope_builder(egui::UiBuilder::new().id_salt("about_box").max_rect(inner.shrink(8.0)).layout(egui::Layout::top_down(egui::Align::Center)), |ui| {
                    ui.shrink_clip_rect(inner);
                    add(ui);
                });
            }
            Tab::Details => {
                let details = facts.details_text();
                memo(ui, at(10.0, 31.0, BODY.x - 20.0, 231.0), "about_details", &details);
                if ui.put(at(88.0, 268.0, 200.0, 25.0), egui::Button::new(t("In die Zwischenablage kopieren", "Copy to clipboard"))).clicked() {
                    ui.ctx().copy_text(details);
                }
            }
            Tab::Licenses => memo(ui, at(10.0, 31.0, BODY.x - 20.0, 262.0), "about_licenses", format!("{}{}", facts.licenses, crate::licenses()).trim_start()),
        }
        #[cfg(feature = "brand")]
        self.brand.show(ui, o);
        ui.put(at((BODY.x - 78.0) / 2.0, 312.0, 78.0, 25.0), egui::Button::new("OK")).clicked()
    }
}

/// Bild in `points` Größe, passend zur Skalierung des Bildschirms.
fn scaled(ctx: &egui::Context, img: &image::RgbaImage, points: f32) -> TextureHandle {
    let n = (points * ctx.pixels_per_point()).round() as u32;
    let img = image::imageops::resize(img, n, n, image::imageops::FilterType::Lanczos3);
    ctx.load_texture("about", egui::ColorImage::from_rgba_unmultiplied([n as usize, n as usize], img.as_raw()), egui::TextureOptions::LINEAR)
}

/// Text zum Lesen und Markieren in `r`, rollt bei Bedarf.
fn memo(ui: &mut Ui, r: Rect, id: &str, mut text: &str) {
    let pal = crate::theme::current(ui.ctx());
    ui.painter().rect(r, 0.0, pal.tree_bg, Stroke::new(1.0, pal.border), StrokeKind::Inside);
    ui.scope_builder(egui::UiBuilder::new().id_salt(id).max_rect(r.shrink(3.0)), |ui| {
        egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(ui, |ui| {
            ui.add(egui::TextEdit::multiline(&mut text).font(FontId::monospace(11.5)).frame(egui::Frame::NONE).desired_width(f32::INFINITY));
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts { name: "Probe".into(), version: "1.2.3".into(), built: "23.12.2026".into(), details: vec!["Datenordner: D:\\x".into()], ..Default::default() }
    }

    #[test]
    fn details_start_with_name_and_version() {
        let text = facts().details_text();
        assert!(text.starts_with("Probe 1.2.3\r\nKompiliert am 23.12.2026\r\nDatenordner: D:\\x\r\n"), "{text}");
        assert!(text.contains("Frameject "), "{text}");
    }

    /// Die Zeile der Programmfamilie steht genau dann da, wenn das Merkmal an ist.
    #[test]
    fn brand_follows_the_feature() {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "");
        crate::theme::Choice::default().apply(&ctx);
        let mut about = About::new(egui::IconData { rgba: vec![255; 16], width: 2, height: 2 });
        let shown = (0..3).any(|_| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| about.show(ui.ctx(), &mut true, &facts(), |_| {}));
            out.textures_delta.clear();
            out.shapes.iter().any(|c| matches!(&c.shape, egui::Shape::Text(t) if t.galley.text() == "Ein Programm von"))
        });
        assert_eq!(shown, cfg!(feature = "brand"));
    }

    /// Reiter wechseln, der Kasten gehört nur zum ersten, Esc schließt.
    #[test]
    fn tabs_switch_and_escape_closes() {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "");
        crate::theme::Choice::default().apply(&ctx);
        let mut about = About::new(egui::IconData { rgba: vec![255; 16], width: 2, height: 2 });
        let mut open = true;
        let mut frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0))), events, ..Default::default() };
            let mut boxed = false;
            let mut out = ctx.run_ui(input, |ui| {
                about.show(ui.ctx(), &mut open, &facts(), |ui| {
                    boxed = true;
                    ui.label("Kasten");
                })
            });
            out.textures_delta.clear();
            let tab = out.shapes.iter().find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == "Lizenzen" => Some(t.visual_bounding_rect().center()),
                _ => None,
            });
            (boxed, tab, open)
        };
        frame(vec![]);
        frame(vec![]);
        let (boxed, tab, _) = frame(vec![]);
        assert!(boxed);
        let pos = tab.expect("Reiter Lizenzen");
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(vec![egui::Event::PointerMoved(pos), button(true)]);
        frame(vec![button(false)]);
        assert!(!frame(vec![]).0, "anderer Reiter, kein Kasten");
        let esc = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        assert!(!frame(vec![esc]).2, "zu");
    }
}
