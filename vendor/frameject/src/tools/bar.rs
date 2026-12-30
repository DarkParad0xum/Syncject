//! Zeichnet den Rahmen um die Werkzeuge: Knopfleiste, Menüeinträge, Inhalt und Statusleiste.

use super::Tools;
use crate::icon::Icon;
use crate::look::{self, Art, Tokens};
use crate::{menu, theme};
use egui::{pos2, vec2, Align, Align2, Color32, Layout, Margin, Panel, Rect, Response, Sense, Stroke, StrokeKind, Ui};

/// Höhe eines Knopfs und Breite, die er mindestens hat
const BUTTON: egui::Vec2 = vec2(83.0, 53.0);

impl<R> Tools<R> {
    /// Knopfleiste über die ganze Breite, zu viele Knöpfe brechen in die nächste Zeile um. `true`, wenn gewechselt wurde.
    pub fn bar(&mut self, ui: &mut Ui) -> bool {
        let mut picked = None;
        let fill = theme::current(ui.ctx()).toolbar;
        crate::ui::bar(ui, Panel::top("tools"), fill, Margin::symmetric(0, 2), |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            ui.horizontal_wrapped(|ui| {
                for (i, t) in self.list.iter().enumerate() {
                    if button(ui, t.icon(), t.title(), i == self.active).clicked() {
                        picked = Some(t.id());
                    }
                }
            });
        });
        picked.is_some_and(|id| self.activate(id))
    }

    /// Einträge für das Menü "Werkzeuge", das aktive mit Haken. `true`, wenn gewechselt wurde.
    pub fn menu(&mut self, ui: &mut Ui) -> bool {
        let mut picked = None;
        for (i, t) in self.list.iter().enumerate() {
            if menu::item(ui, (i == self.active).then_some(Art::Check), t.title()) {
                picked = Some(t.id());
            }
        }
        picked.is_some_and(|id| self.activate(id))
    }

    /// Statusleiste, vor [`Tools::ui`] aufrufen: links der Text des aktiven Werkzeugs, rechts, was `right` zeichnet (von
    /// rechts nach links). Vom Text steht nur die erste nicht leere Zeile da, notfalls gekürzt, alles zeigt der Tooltip.
    pub fn status_bar(&self, ui: &mut Ui, right: impl FnOnce(&mut Ui)) {
        let status = self.active().status();
        let line = status.lines().find(|l| !l.trim().is_empty()).unwrap_or_default();
        let fill = theme::current(ui.ctx()).status;
        crate::ui::bar(ui, Panel::bottom("tools_status"), fill, Margin::symmetric(8, 3), |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    right(ui);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let cut = line.len() < status.len();
                        let text = ui.add(egui::Label::new(line).truncate().show_tooltip_when_elided(!cut));
                        if cut {
                            text.on_hover_text(&status);
                        }
                    });
                });
            });
        });
    }

    /// Inhalt des aktiven Werkzeugs im Rest der Fläche. `hwnd`: das Hauptfenster, 0 ohne.
    pub fn ui(&mut self, ui: &mut Ui, hwnd: isize) {
        let frame = egui::Frame::new().fill(theme::current(ui.ctx()).bg);
        let tool = self.active_mut();
        tool.set_window(hwnd);
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            // Eigene Kennungen je Werkzeug, sonst teilen sich ihre Felder Fokus, Rückgängig und Rollstand
            ui.push_id(tool.id(), |ui| tool.ui(ui))
        });
    }
}

/// Großer Knopf, das Symbol über dem Titel. Das aktive Werkzeug bleibt gedrückt.
fn button(ui: &mut Ui, icon: &dyn Icon, title: &str, active: bool) -> Response {
    let mut font = egui::TextStyle::Button.resolve(ui.style());
    font.size *= 0.96;
    let text_w = ui.painter().layout_no_wrap(title.to_string(), font.clone(), Color32::BLACK).size().x;
    let (r, resp) = ui.allocate_exact_size(vec2(BUTTON.x.max((text_w + 16.0).ceil()), BUTTON.y), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, title));
    if ui.is_rect_visible(r) {
        let t = tokens(ui);
        let down = active || resp.is_pointer_button_down_on();
        let fill = if down { Some(t.control_pressed) } else { (resp.hovered() || resp.has_focus()).then_some(t.control_hover) };
        if let Some(fill) = fill {
            ui.painter().rect(r, 2.0, fill, Stroke::new(1.0, t.button_border), StrokeKind::Inside);
        }
        icon.paint(ui.painter(), Rect::from_center_size(pos2(r.center().x, r.top() + 18.0), vec2(26.0, 26.0)), t.dark, true);
        ui.painter().text(pos2(r.center().x, r.top() + 38.5), Align2::CENTER_CENTER, title, font, title_color(&t, fill));
    }
    resp
}

fn tokens(ui: &Ui) -> Tokens {
    let pal = theme::current(ui.ctx());
    pal.tokens().copied().unwrap_or_else(|| if pal.dark { theme::classic_tokens() } else { look::LIGHT })
}

/// Farbe des Titels: die des Themes, auf einem Kasten so weit angepasst, dass sie lesbar bleibt.
fn title_color(t: &Tokens, fill: Option<Color32>) -> Color32 {
    fill.map_or(t.text, |fill| look::readable(t.text, fill))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{fake, tools, Fake};
    use super::*;
    use egui::accesskit::Role;
    use egui::{pos2, Event, PointerButton, Pos2, Rect};

    /// Ein Bild; zurück kommt alles mit Namen darin: Rolle, Name, Lage
    fn frame(ctx: &egui::Context, width: f32, events: Vec<Event>, f: &mut dyn FnMut(&mut Ui)) -> Vec<(Role, String, Rect)> {
        ctx.enable_accesskit();
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 300.0))), events, ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| f(ui));
        out.textures_delta.clear();
        let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
        let rect = |r: egui::accesskit::Rect| Rect::from_min_max(pos2(r.x0 as f32, r.y0 as f32), pos2(r.x1 as f32, r.y1 as f32));
        nodes.iter().filter_map(|(_, n)| Some((n.role(), n.label().or(n.value())?.to_string(), rect(n.bounds()?)))).collect()
    }

    /// Lage aller Dinge mit dieser Rolle, von oben links nach unten rechts, nach zwei Bildern (Breiten stehen erst dann)
    fn all(ctx: &egui::Context, width: f32, role: Role, f: &mut dyn FnMut(&mut Ui)) -> Vec<(String, Rect)> {
        frame(ctx, width, vec![], f);
        let mut found: Vec<_> = frame(ctx, width, vec![], f).into_iter().filter(|(r, ..)| *r == role).map(|(_, l, r)| (l, r)).collect();
        found.sort_by(|(_, a), (_, b)| a.top().total_cmp(&b.top()).then(a.left().total_cmp(&b.left())));
        found
    }

    /// Mausklick wie von Hand: hinfahren, drücken, loslassen, je ein Bild
    fn click(ctx: &egui::Context, width: f32, pos: Pos2, f: &mut dyn FnMut(&mut Ui)) {
        let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        for e in [vec![Event::PointerMoved(pos)], vec![button(true)], vec![button(false)], vec![]] {
            frame(ctx, width, e, f);
        }
    }

    #[test]
    fn button_click_switches_tool() {
        let ctx = egui::Context::default();
        let mut t = tools(vec![fake("a"), fake("b")], &[]);
        let mut changes = 0;
        let mut draw = |ui: &mut Ui| changes += t.bar(ui) as u32;
        let rects = all(&ctx, 800.0, Role::Button, &mut draw);
        click(&ctx, 800.0, rects[1].1.center(), &mut draw);
        assert_eq!(changes, 1, "`bar` meldet den Wechsel genau einmal");
        assert_eq!(t.active().id(), "b");
    }

    #[test]
    fn long_titles_widen_the_button() {
        let ctx = egui::Context::default();
        let mut t = tools(vec![fake("a"), Fake { title: "Ein ziemlich langer Titel".into(), ..fake("b") }], &[]);
        let r = all(&ctx, 800.0, Role::Button, &mut |ui| _ = t.bar(ui));
        assert_eq!(r[0].1.width(), 83.0);
        assert!(r[1].1.width() > 83.0, "{r:?}");
        assert!(r[0].1.right() <= r[1].1.left(), "nichts überlappt: {r:?}");
    }

    #[test]
    fn narrow_window_wraps_and_stays_clickable() {
        let ctx = egui::Context::default();
        let mut t = tools(["a", "b", "c", "d"].map(fake).into(), &[]);
        let mut draw = |ui: &mut Ui| _ = t.bar(ui);
        let r = all(&ctx, 200.0, Role::Button, &mut draw);
        assert_eq!(r.len(), 4);
        assert!(r[2].1.top() >= r[0].1.bottom(), "zweite Zeile: {r:?}");
        assert!(r.iter().all(|(_, r)| r.right() <= 200.0), "{r:?}");
        click(&ctx, 200.0, r[3].1.center(), &mut draw);
        assert_eq!(t.active().id(), "d");
    }

    #[test]
    fn title_is_readable_in_every_theme() {
        let themes = look::themes(false).chain(look::themes(true)).map(|t| (t.id, t.tokens));
        for (id, t) in themes.chain([(theme::CLASSIC, theme::classic_tokens())]) {
            for fill in [t.control_pressed, t.control_hover] {
                assert!(look::contrast(title_color(&t, Some(fill)), fill) >= 4.5, "{id}");
            }
        }
    }

    #[test]
    fn menu_lists_all_tools_and_switches() {
        let ctx = egui::Context::default();
        let mut t = tools(vec![fake("a"), fake("b")], &[]);
        let mut changes = 0;
        let mut draw = |ui: &mut Ui| changes += t.menu(ui) as u32;
        let items = all(&ctx, 400.0, Role::MenuItem, &mut draw);
        assert_eq!(items.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        click(&ctx, 400.0, items[1].1.center(), &mut draw);
        assert_eq!((changes, t.active().id()), (1, "b"));
    }

    fn with_status(status: &str) -> Tools<u8> {
        tools(vec![Fake { status: status.into(), ..fake("a") }], &[])
    }

    #[test]
    fn status_never_covers_the_right_side() {
        let ctx = egui::Context::default();
        let t = with_status(&"Fehler ".repeat(60));
        let mut clicked = false;
        let mut draw = |ui: &mut Ui| t.status_bar(ui, |ui| clicked |= ui.button("Sync").clicked());
        let sync = all(&ctx, 400.0, Role::Button, &mut draw)[0].1;
        let text = all(&ctx, 400.0, Role::Label, &mut draw)[0].1;
        assert!(text.right() <= sync.left(), "{text:?} {sync:?}");
        assert!(text.left() >= 0.0 && sync.right() <= 400.0, "{text:?} {sync:?}");
        click(&ctx, 400.0, sync.center(), &mut draw);
        assert!(clicked);
    }

    /// Fehlermeldungen kommen, wie sie sind, auch mit Leerzeilen davor.
    #[test]
    fn status_skips_leading_blank_lines() {
        let ctx = egui::Context::default();
        let t = with_status("\n  \nZugriff verweigert");
        let text = all(&ctx, 400.0, Role::Label, &mut |ui| t.status_bar(ui, |_| {}));
        assert_eq!(text[0].0, "Zugriff verweigert");
    }

    /// Sonst holt Strg+Z in einem Werkzeug den Text aus dem Feld eines anderen.
    #[test]
    fn tools_do_not_share_their_text_fields() {
        let ctx = egui::Context::default();
        let (a, b) = (fake("a"), fake("b"));
        let texts = [a.text.clone(), b.text.clone()];
        let mut t = tools(vec![a, b], &[]);
        let ctrl = egui::Modifiers { ctrl: true, command: true, ..Default::default() };
        let undo = Event::Key { key: egui::Key::Z, physical_key: None, pressed: true, repeat: false, modifiers: ctrl };
        for (id, word) in [("a", "geheim"), ("b", "xy")] {
            t.activate(id);
            let field = all(&ctx, 400.0, Role::TextInput, &mut |ui| t.ui(ui, 0))[0].1;
            click(&ctx, 400.0, field.center(), &mut |ui| t.ui(ui, 0));
            frame(&ctx, 400.0, vec![Event::Text(word.into())], &mut |ui| t.ui(ui, 0));
            // Einen Stand zum Zurückholen merkt sich egui erst nach einer Tipppause
            for _ in 0..3 {
                let time = Some(ctx.input(|i| i.time) + 2.0);
                ctx.run_ui(egui::RawInput { time, ..Default::default() }, |ui| t.ui(ui, 0)).textures_delta.clear();
            }
        }
        assert_eq!(texts.each_ref().map(|t| t.borrow().clone()), ["geheim", "xy"]);
        for _ in 0..3 {
            frame(&ctx, 400.0, vec![undo.clone()], &mut |ui| t.ui(ui, 0));
            assert!(!texts[1].borrow().contains("geheim"), "{:?}", texts[1]);
        }
    }

    /// Sonst springt der Inhalt darüber, sobald sich der Text ändert.
    #[test]
    fn status_bar_keeps_its_height() {
        let top = |status: &str| {
            let (ctx, t, mut top) = (egui::Context::default(), with_status(status), 0.0);
            all(&ctx, 400.0, Role::Label, &mut |ui| {
                t.status_bar(ui, |_| {});
                top = ui.available_rect_before_wrap().bottom();
            });
            top
        };
        let short = top("Bereit");
        assert!(short < 290.0, "die Leiste nimmt Platz: {short}");
        for other in ["", "a\nb\nc", &"Fehler ".repeat(60)] {
            assert_eq!(top(other), short, "{other:?}");
        }
    }

    #[test]
    fn hover_shows_the_whole_status() {
        for status in ["erste Zeile\nzweite Zeile".to_string(), format!("{}Ende", "Fehler ".repeat(60))] {
            let ctx = egui::Context::default();
            ctx.all_styles_mut(|s| (s.interaction.tooltip_delay, s.interaction.show_tooltips_only_when_still) = (0.0, false));
            let t = with_status(&status);
            let mut draw = |ui: &mut Ui| t.status_bar(ui, |_| {});
            let text = all(&ctx, 400.0, Role::Label, &mut draw)[0].1;
            frame(&ctx, 400.0, vec![Event::PointerMoved(text.center())], &mut draw);
            let shown = all(&ctx, 400.0, Role::Label, &mut draw);
            assert!(shown.iter().any(|(l, _)| *l == status), "{shown:?}");
        }
    }

    #[test]
    fn only_the_active_tool_draws() {
        let ctx = egui::Context::default();
        let (a, b) = (fake("a"), fake("b"));
        let seen = [a.hwnd.clone(), b.hwnd.clone()];
        let mut t = tools(vec![a, b], &[Some("b")]);
        let labels = all(&ctx, 400.0, Role::Label, &mut |ui| t.ui(ui, 42));
        assert_eq!(labels.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(), ["b"]);
        assert_eq!(seen.map(|h| h.get()), [0, 42]);
    }
}
