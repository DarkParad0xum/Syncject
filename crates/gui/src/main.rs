//! Syncject. `syncject.exe` öffnet das Fenster, `--run <id>` führt einen geplanten Job ohne Fenster aus.
//! Für Fotos mit Beispieldaten: `--screenshot <png> [--seite jobs|remotes|explorer]
//! [--ansicht liste|kacheln|tabelle] [--dialog <Name>] [--set "Design=Dark;Theme=..."]`
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod bg;
mod demo;
mod dialogs;
mod edition;
mod explorer;
mod format;
mod gate;
mod grid;
mod job_form;
mod jobs;
mod logline;
mod options;
mod pick;
mod rclone;
mod remote_form;
mod settings;
mod texts;

use std::sync::Arc;
use std::time::Duration;

use frameject::shot::Shot;
use frameject::window::{self, WindowOptions};
use syncject_app::state::{lock, AppState};
use syncject_app::{schedule_cmd, scheduled, startup};
use syncject_core::paths::AppPaths;

pub fn arg(name: &str) -> Option<String> {
    std::env::args().skip_while(|a| a != name).nth(1)
}

fn icon() -> egui::IconData {
    let img = image::load_from_memory(include_bytes!("../assets/syncject.png")).expect("Programmsymbol").into_rgba8();
    egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Release-Werkzeuge: `--update-sign <ordner> <schluessel> <version>`, `--update-keygen <schluessel>`
    if let Some(code) = syncject_core::update::release_tool(&args) {
        std::process::exit(code);
    }
    // Ohne Ordner der exe gibt es keinen Verlauf: der geplante Lauf endet still mit Code 3
    let Some(paths) = AppPaths::from_exe().ok() else {
        if scheduled::run_arg(&args).is_some() {
            std::process::exit(3);
        }
        panic!("Ordner der exe nicht ermittelbar");
    };
    // Geplanter Lauf aus der Aufgabenplanung, ohne Fenster und ohne `syncject.lock`: das Programm
    // darf daneben offen sein
    match scheduled::run_arg(&args) {
        Some(Ok(id)) => {
            syncject_app::i18n::set(None);
            std::process::exit(scheduled::run_job(&paths, id, &scheduled::notify, &schedule_cmd::RealTasks))
        }
        Some(Err(())) => std::process::exit(2),
        None => {}
    }
    // Meldungen vor dem Laden der Einstellungen
    syncject_app::i18n::set(None);
    let shot = Shot::from_args();
    let core = Arc::new(AppState::new(paths));
    let set = arg("--set").unwrap_or_default();
    let set: Vec<(&str, &str)> = set.split(';').filter_map(|p| p.split_once('=')).collect();
    let instance = if shot.is_some() {
        let mut first = settings::Settings::from_core(&Default::default());
        set.iter().for_each(|(name, value)| first.set(name, value));
        first.apply_lang();
        demo::fill(&core);
        None
    } else {
        syncject_core::update::clean_old(&core.paths.program, &[syncject_core::update::EXE, syncject_core::update::RCLONE]);
        // Nach einem Update startet die neue Instanz, während die alte sich noch beendet
        let wait = if std::env::var_os("SYNCJECT_RESTART").is_some() { Duration::from_secs(10) } else { Duration::ZERO };
        match startup::prepare_waiting(&core, wait) {
            Ok(lock) => Some(lock),
            Err(blocked) => {
                startup::show(&blocked);
                std::process::exit(1);
            }
        }
    };
    if instance.is_some() {
        frameject::crash::install(concat!("Syncject ", env!("CARGO_PKG_VERSION")), &core.paths.local.join("crashes"));
        syncject_app::explorer_open::cleanup_on_start(&core.paths);
    }
    let mut settings = settings::Settings::from_core(&lock(&core.config).settings);
    if shot.is_some() {
        set.iter().for_each(|(name, value)| settings.set(name, value));
    }
    settings.apply_lang();
    let options = WindowOptions {
        title: app::NAME.into(),
        size: [1180.0, 740.0],
        min_size: [860.0, 520.0],
        place: frameject::placement::Place::parse(&settings.place),
        maximized: settings.maximized,
        text_size: settings.size,
        icon: Some(icon()),
        screenshot_mode: shot.is_some(),
        dark: Some(settings.look.palette().dark),
        closing_text: syncject_app::i18n::t("Laufende Jobs werden abgebrochen und gesichert.", "Running jobs are being cancelled and saved.").into(),
        ..Default::default()
    };
    let result = window::run(options, move |ctx, hwnd| {
        frameject::fonts::install(ctx, &settings.font);
        settings.look.apply(ctx);
        pick::set_owner(hwnd);
        Box::new(app::App::new(ctx, hwnd, icon(), core, settings, shot))
    });
    drop(instance);
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    /// Neue Pakete brauchen ihren Lizenztext: `python tools/licenses.py`.
    #[test]
    fn licenses_match_the_packages() {
        let lock = include_str!("../../../Cargo.lock").replace("\r\n", "\n");
        let own = ["syncject-core", "syncject-app", "syncject-gui", "rclone-fake", "frameject"];
        let mut list = String::new();
        for p in lock.split("[[package]]").skip(1) {
            let field = |k: &str| p.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix(" = \"")?.strip_suffix('"')).unwrap_or_default();
            if !own.contains(&field("name")) {
                list += &format!("{} {}\n", field("name"), field("version"));
            }
        }
        assert_eq!(include_str!("../../../tools/licenses.stamp").trim(), syncject_core::update::sha256_hex(list.as_bytes()), "tools/licenses.py aufrufen");
    }
}
