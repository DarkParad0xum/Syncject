//! Tabellen und Zeilen: Kopf, Auswahl, gekürzte Texte. Von Jobs, Verlauf und Explorer genutzt.

use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Response, Sense, Stroke, TextStyle, Ui};
use frameject::icon::Icon;
use frameject::look::Art;
use frameject::theme::{self, Palette};

pub const ROW: f32 = 24.0;

pub fn body(ui: &Ui) -> FontId {
    TextStyle::Body.resolve(ui.style())
}

pub fn small(ui: &Ui) -> FontId {
    TextStyle::Small.resolve(ui.style())
}

/// Text in ein Feld, zu langer endet mit "…". Gibt die Breite des Gezeichneten zurück.
pub fn text(ui: &Ui, r: Rect, align: Align2, s: &str, font: FontId, color: Color32) -> f32 {
    let mut job = egui::text::LayoutJob::simple_singleline(s.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width().max(1.0));
    let g = ui.painter().layout_job(job);
    let at = align.align_size_within_rect(g.size(), r);
    let w = g.size().x;
    ui.painter().galley(at.min, g, color);
    w
}

/// Eine Spalte: Titel, Breite (0 = der Rest), rechtsbündig.
pub struct Col(pub &'static str, pub f32, pub bool);

/// Felder der Spalten in einer Zeile.
pub fn cells(r: Rect, cols: &[Col]) -> Vec<Rect> {
    let fixed: f32 = cols.iter().map(|c| c.1).sum();
    let open = cols.iter().filter(|c| c.1 == 0.0).count().max(1) as f32;
    let rest = ((r.width() - fixed) / open).max(40.0);
    let mut x = r.left();
    cols.iter()
        .map(|c| {
            let w = if c.1 == 0.0 { rest } else { c.1 };
            let cell = Rect::from_min_max(pos2(x, r.top()), pos2(x + w, r.bottom()));
            x += w;
            cell
        })
        .collect()
}

pub fn header(ui: &mut Ui, cols: &[Col]) {
    let pal = theme::current(ui.ctx());
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, pal.grid_header);
    for (c, cell) in cols.iter().zip(cells(r, cols)) {
        let align = if c.2 { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
        text(ui, cell.shrink2(vec2(6.0, 0.0)), align, c.0, body(ui), pal.text);
        ui.painter().vline(cell.right() - 0.5, cell.y_range(), Stroke::new(1.0, pal.grid_line));
    }
    ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, pal.grid_line));
}

/// Eine Zeile über die ganze Breite mit Auswahl und Hover.
pub fn row(ui: &mut Ui, h: f32, selected: bool, name: &str) -> (Rect, Response, Palette) {
    let pal = theme::current(ui.ctx());
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    frameject::ui::name_option(&resp, true, selected, name);
    if selected || resp.hovered() {
        ui.painter().rect_filled(r, 0.0, if selected { pal.select } else { pal.select_weak });
    }
    (r, resp, pal)
}

pub fn icon(ui: &Ui, art: Art, left_center: egui::Pos2, enabled: bool) {
    let r = Rect::from_min_size(left_center - vec2(0.0, 8.0), vec2(16.0, 16.0));
    art.paint(ui.painter(), r, ui.visuals().dark_mode, enabled);
}

/// Schalter "Aktiv".
pub fn switch(ui: &Ui, r: Rect, on: bool, pal: &Palette) {
    let fill = if on { pal.accent } else { pal.border };
    ui.painter().rect_filled(r, r.height() / 2.0, fill);
    let x = if on { r.right() - r.height() / 2.0 } else { r.left() + r.height() / 2.0 };
    ui.painter().circle_filled(pos2(x, r.center().y), r.height() / 2.0 - 2.0, Color32::WHITE);
}

pub fn progress(ui: &Ui, r: Rect, share: f32, pal: &Palette) {
    ui.painter().rect_filled(r, 2.0, pal.grid_line);
    let mut done = r;
    done.set_width(r.width() * share);
    ui.painter().rect_filled(done, 2.0, pal.accent);
}

/// Leere Seite: Symbol, ein Satz und was man tun kann.
pub fn empty(ui: &mut Ui, art: Art, text: &str, add: impl FnOnce(&mut Ui)) {
    let pal = theme::current(ui.ctx());
    egui::CentralPanel::default().frame(egui::Frame::new().fill(pal.bg)).show(ui, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.35);
            let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
            art.paint(ui.painter(), r, ui.visuals().dark_mode, true);
            ui.add_space(6.0);
            ui.label(text);
            ui.add_space(6.0);
            add(ui);
        });
    });
}
