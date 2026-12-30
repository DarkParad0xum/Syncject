// Kern von Syncject: reine Logik ohne Oberflaeche.
pub mod command;
pub mod dryrun;
pub mod edition;
pub mod error;
pub mod folder_icons;
pub mod explorer;
pub mod history;
pub mod install;
pub mod joblock;
pub mod machinekey;
pub mod meta;
pub mod model;
pub mod paths;
pub mod process;
pub mod rc;
pub mod rcd;
pub mod rclone_get;
pub mod remote_ops;
pub mod runner;
pub mod schedule;
pub mod store;
pub mod tasks;
#[cfg(any(test, feature = "testutil"))]
pub mod testutil;
pub mod update;
pub mod vault;
