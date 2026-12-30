//! Kleine Pfeile in der Textfarbe.

use egui::{vec2, Color32, Painter, Pos2, Shape, Stroke};

fn shade(color: Color32, enabled: bool) -> Color32 {
    if enabled { color } else { color.gamma_multiply(0.4) }
}

/// Pfeil nach unten an Auswahlfeldern.
pub fn chevron(p: &Painter, center: Pos2, color: Color32, enabled: bool) {
    let pts = vec![center + vec2(-3.5, -1.5), center + vec2(0.0, 2.0), center + vec2(3.5, -1.5)];
    p.add(Shape::line(pts, Stroke::new(1.3, shade(color, enabled))));
}

pub fn sort_arrow(p: &Painter, center: Pos2, color: Color32, ascending: bool) {
    let d = if ascending { 1.0 } else { -1.0 };
    let pts = vec![center + vec2(-3.0, 1.5 * d), center + vec2(0.0, -1.5 * d), center + vec2(3.0, 1.5 * d)];
    p.add(Shape::line(pts, Stroke::new(1.2, color)));
}
