//! Symbole: der gemeinsame Satz ist [`crate::look::Art`]. Ein Programm mit eigenen setzt für sie [`Icon`]
//! um und gibt sie an dieselben Bausteine.

use crate::look::{paint_art, Art};
use egui::{Painter, Rect};

pub trait Icon {
    /// Zeichnet in `r`. `dark`: auf dunklem Grund, `enabled`: sonst ausgegraut.
    fn paint(&self, p: &Painter, r: Rect, dark: bool, enabled: bool);
}

impl Icon for Art {
    fn paint(&self, p: &Painter, r: Rect, dark: bool, enabled: bool) {
        paint_art(p, r, *self, dark, enabled);
    }
}

/// Kein Symbol, der Platz bleibt frei.
impl Icon for () {
    fn paint(&self, _: &Painter, _: Rect, _: bool, _: bool) {}
}

/// Mit oder ohne, etwa der Haken vor einem Menüeintrag.
impl<T: Icon> Icon for Option<T> {
    fn paint(&self, p: &Painter, r: Rect, dark: bool, enabled: bool) {
        if let Some(i) = self {
            i.paint(p, r, dark, enabled);
        }
    }
}

impl<T: Icon + ?Sized> Icon for &T {
    fn paint(&self, p: &Painter, r: Rect, dark: bool, enabled: bool) {
        (**self).paint(p, r, dark, enabled);
    }
}
