//! Bildschirmfoto für `--screenshot <png>`: das Programm zeichnet sich, speichert das Bild und geht zu.
//! Das Fenster bleibt dabei ohne Fokus ganz unten (`WindowOptions::screenshot_mode`).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// So viele Bilder darf es dauern, dann gilt das Foto als gescheitert.
const GIVE_UP: u64 = 2000;

pub struct Shot {
    path: PathBuf,
    /// Erst ab diesem Bild, damit Einblendungen durch sind
    after: u64,
    frame: u64,
    requested: bool,
    done: bool,
    image: Arc<Mutex<Option<Arc<egui::ColorImage>>>>,
}

impl Shot {
    pub fn new(path: impl Into<PathBuf>) -> Shot {
        Shot { path: path.into(), after: 60, frame: 0, requested: false, done: false, image: Default::default() }
    }

    /// Aus den Startargumenten: `--screenshot <png>`.
    pub fn from_args() -> Option<Shot> {
        let mut args = std::env::args_os().skip_while(|a| a != "--screenshot");
        args.next()?;
        args.next().map(Shot::new)
    }

    /// Einmal je Bild am Ende von `WindowApp::ui`. Ist das Foto gespeichert, geht das Fenster zu; das
    /// Programm soll den Schließwunsch dann ohne Rückfrage annehmen (`true`).
    pub fn tick(&mut self, ctx: &egui::Context) -> bool {
        ctx.request_repaint();
        self.frame += 1;
        // Kommt manchmal nicht an: nach 60 Bildern ohne Ergebnis erneut anfordern
        if self.requested && self.frame % 60 == 0 {
            self.requested = false;
        }
        if !self.done && !self.requested && self.frame >= self.after {
            self.requested = true;
            let (slot, wake) = (self.image.clone(), ctx.clone());
            ctx.request_screenshot(move |img| {
                *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(img);
                wake.request_repaint();
            });
        }
        let img = self.image.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(img) = img.filter(|_| !self.done) {
            match save(&self.path, &img) {
                Ok(()) => eprintln!("Bildschirmfoto: {}", self.path.display()),
                Err(e) => eprintln!("Bildschirmfoto fehlgeschlagen: {e}"),
            }
            self.done = true;
        }
        if self.frame > GIVE_UP && !self.done {
            eprintln!("Bildschirmfoto kam nicht an.");
            self.done = true;
        }
        if self.done {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.done
    }
}

fn save(path: &std::path::Path, img: &egui::ColorImage) -> Result<(), String> {
    let (w, h) = (img.width() as u32, img.height() as u32);
    let buf: Vec<u8> = img.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    image::save_buffer(path, &buf, w, h, image::ColorType::Rgba8).map_err(|e| e.to_string())
}
