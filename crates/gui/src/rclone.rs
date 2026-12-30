//! rclone fehlt oder ist älter als die getestete Fassung: vom Hersteller laden oder eine eigene Datei wählen. Ohne Klick
//! wird nichts geladen.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use egui::vec2;
use frameject::look::Art;
use frameject::{dialog, theme};
use syncject_app::i18n::{t, tf};
use syncject_app::update_cmd;
use syncject_core::error::CoreError;
use syncject_core::install::Kind;
use syncject_core::rclone_get::{outdated, HOMEPAGE, MEGABYTES, VERSION};

use crate::app::App;
use crate::dialogs::{self, Dialog};
use crate::{format, grid, texts};

const WIDTH: f32 = 440.0;

#[derive(Default)]
struct Progress {
    got: AtomicU64,
    total: AtomicU64,
    cancel: AtomicBool,
}

#[derive(Default)]
pub struct Get {
    busy: Option<Arc<Progress>>,
    error: Option<CoreError>,
}

impl App {
    /// Fehlt rclone oder ist es zu alt? Bei der System-MSI kommt es mit der Verteilung, der Ordner ist nicht beschreibbar.
    pub fn rclone_wish(&self) -> bool {
        self.bg.core.paths.kind != Kind::SystemMsi && self.rclone.as_ref().is_some_and(|r| r.as_ref().map_or(true, |v| outdated(v)))
    }

    /// Nach dem Entsperren von selbst fragen. "Später" gilt bei einer alten Fassung bis zur nächsten, fehlt rclone ganz, nur
    /// bis zum nächsten Start.
    pub fn offer_rclone(&mut self) {
        let later = self.settings.core.rclone_later.as_deref() == Some(VERSION) && matches!(self.rclone, Some(Ok(_)));
        if self.rclone_wish() && !later && self.dialog.is_none() {
            self.dialog = Some(Dialog::Rclone(Get::default()));
        }
    }
}

impl Get {
    /// Für Fotos: mitten im Download.
    pub fn example() -> Get {
        let p = Progress { got: AtomicU64::new(12 << 20), total: AtomicU64::new(30 << 20), ..Default::default() };
        Get { busy: Some(Arc::new(p)), error: None }
    }

    /// `false`: zu.
    pub fn show(&mut self, app: &mut App, ctx: &egui::Context) -> bool {
        let (mut open, mut load, mut own, mut later) = (true, false, false, false);
        let have = app.rclone.clone().and_then(Result::ok);
        let title = if have.is_some() { t("Neue Version von rclone", "New version of rclone") } else { t("rclone fehlt", "rclone is missing") };
        dialog::titled(ctx, dialogs::window(ctx, "rclone", WIDTH), Art::Download, title, self.busy.is_none().then_some(&mut open), |ui| {
            ui.set_width(WIDTH);
            match &have {
                Some(v) => ui.label(tf("Vorhanden ist rclone {}. Diese Version von Syncject ist mit {} getestet.", "You have rclone {}. This version of Syncject is tested with {}.", &[v, VERSION])),
                None => ui.label(t(
                    "Syncject überträgt Dateien mit rclone, einem eigenständigen freien Programm. Ohne rclone laufen keine Jobs.",
                    "Syncject transfers files with rclone, a separate free program. No jobs can run without it.",
                )),
            };
            ui.add_space(4.0);
            ui.label(tf(
                "Syncject kann Version {} jetzt von rclone.org laden (etwa {} MB). Danach prüft es, ob die Datei unverändert ist.",
                "Syncject can download version {} from rclone.org now (about {} MB). It then checks that the file is unchanged.",
                &[VERSION, &MEGABYTES.to_string()],
            ));
            if ui.link(HOMEPAGE).clicked() {
                app.act(|_| syncject_app::commands::shell_open(HOMEPAGE.as_ref()));
            }
            if let Some(p) = &self.busy {
                ui.add_space(6.0);
                let (got, total) = (p.got.load(Ordering::Relaxed), p.total.load(Ordering::Relaxed));
                let pal = theme::current(ui.ctx());
                let (r, _) = ui.allocate_exact_size(vec2(WIDTH, 6.0), egui::Sense::hover());
                grid::progress(ui, r, if total > 0 { got as f32 / total as f32 } else { 0.0 }, &pal);
                let text = if total > 0 && got < total { tf("{} von {}", "{} of {}", &[&format::size(got), &format::size(total)]) } else { t("Bitte warten ...", "Please wait ...").into() };
                ui.colored_label(pal.text_weak, text);
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
            if let Some(e) = &self.error {
                dialogs::error(ui, &texts::error(e));
            }
            ui.add_space(8.0);
            dialog::footer_row(ui, |ui| {
                if let Some(p) = &self.busy {
                    if dialog::button_group(ui, &[(&Art::Cancel, t("Abbrechen", "Cancel"), true)])[0].clicked() {
                        p.cancel.store(true, Ordering::Relaxed);
                    }
                    return;
                }
                let hits = dialog::button_group(ui, &[(&Art::Download, t("Herunterladen", "Download"), true), (&Art::Folder, t("Eigene Datei...", "Own file..."), true), (&Art::Cancel, t("Später", "Later"), true)]);
                (load, own, later) = (hits[0].clicked(), hits[1].clicked(), hits[2].clicked());
            });
        });
        if load {
            self.start(app, None);
        } else if own {
            if let Some(file) = crate::pick::file(t("rclone.exe wählen", "Choose rclone.exe")) {
                self.start(app, Some(file));
            }
        } else if later || !open {
            app.settings.core.rclone_later = Some(VERSION.into());
            return false;
        }
        true
    }

    fn start(&mut self, app: &mut App, own: Option<PathBuf>) {
        let p = Arc::new(Progress::default());
        (self.busy, self.error) = (Some(p.clone()), None);
        app.bg.run(
            move |s| {
                update_cmd::rclone_install_impl(s, own.as_deref(), &|got, total| {
                    p.got.store(got, Ordering::Relaxed);
                    p.total.store(total, Ordering::Relaxed);
                    !p.cancel.load(Ordering::Relaxed)
                })
            },
            |app, r| match r {
                Ok(version) => {
                    app.rclone = Some(Ok(version));
                    if matches!(app.dialog, Some(Dialog::Rclone(_))) {
                        app.dialog = None;
                    }
                    app.load_meta();
                }
                Err(e) => {
                    if let Some(Dialog::Rclone(g)) = &mut app.dialog {
                        (g.busy, g.error) = (None, (e.key != "download.cancelled").then_some(e));
                    }
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use egui::{Event, Id, Modifiers, PointerButton, Pos2, Rect};
    use syncject_app::state::{lock, AppState};

    /// Klickt wirklich auf "Herunterladen" und wartet, bis rclone neben der Exe liegt.
    #[test]
    #[ignore = "lädt rclone von rclone.org"]
    fn the_button_downloads_rclone() {
        let dir = tempfile::tempdir().unwrap();
        let core = Arc::new(AppState::new(syncject_core::paths::AppPaths::at(dir.path())));
        crate::demo::fill(&core);
        let target = core.paths.rclone.clone();
        let settings = Settings::from_core(&lock(&core.config).settings);
        let ctx = egui::Context::default();
        frameject::fonts::install(&ctx, &settings.font);
        settings.look.apply(&ctx);
        let shot = frameject::shot::Shot::new(dir.path().join("nie.png"));
        let mut app = App::new(&ctx, 0, egui::IconData { rgba: vec![0; 4], width: 1, height: 1 }, core, settings, Some(shot));
        crate::demo::dialog(&mut app, "rclone");
        let frame = |app: &mut App, events: Vec<Event>| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180.0, 740.0))), events, ..Default::default() };
            frameject::window::WindowApp::logic(app, &ctx);
            ctx.run_ui(input, |ui| dialogs::show(app, ui.ctx())).textures_delta.clear();
        };
        for _ in 0..4 {
            frame(&mut app, vec![]);
        }
        let r = ctx.memory(|m| m.area_rect(Id::unique(("dialog", "rclone")))).unwrap();
        let pos = r.max - vec2(282.0, 19.0);
        frame(&mut app, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(&mut app, vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::default() }]);
        }
        assert!(matches!(&app.dialog, Some(Dialog::Rclone(g)) if g.busy.is_some()), "der Klick kam nicht an");
        for _ in 0..600 {
            frame(&mut app, vec![]);
            match &app.dialog {
                Some(Dialog::Rclone(g)) if g.error.is_some() => panic!("{:?}", g.error),
                Some(_) => std::thread::sleep(std::time::Duration::from_millis(200)),
                None => break,
            }
        }
        assert!(app.dialog.is_none() && target.is_file());
        assert_eq!(app.rclone.as_ref().and_then(|r| r.as_ref().ok()).map(String::as_str), Some(VERSION));
        assert!(!app.rclone_wish());
    }
}
