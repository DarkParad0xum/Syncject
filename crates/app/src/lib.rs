//! Programmlogik zwischen Kern und Oberflaeche: Tresor, Jobs, Laeufe, Zeitplan, Explorer, Update.
//! Kennt kein Fenster, die Oberflaeche liegt in `crates/gui`.

#[cfg(test)]
mod acceptance;
pub mod commands;
pub mod explorer_cmd;
pub mod explorer_open;
pub mod i18n;
pub mod schedule_cmd;
pub mod scheduled;
pub mod startup;
pub mod state;
pub mod update_cmd;
