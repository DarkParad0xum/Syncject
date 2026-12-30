//! Vor dem Fenster: der App-Ordner muss beschreibbar sein, und aus einem Ordner laeuft nur
//! eine Instanz. Scheitert das, meldet eine native MessageBox den Grund: ohne beschreibbaren
//! Ordner laesst sich nichts speichern, und zwei Instanzen wuerden sich `work\` und
//! `syncject.json` gegenseitig wegnehmen.

use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::i18n::{t, tf};
use crate::state::AppState;

/// Sperrdatei im App-Ordner, exklusiv offen, solange der Prozess lebt.
pub const LOCK_FILE: &str = "syncject.lock";

/// Windows: die Datei hat ein anderer Prozess ohne Freigabe offen.
const ERROR_SHARING_VIOLATION: i32 = 32;
const ERROR_LOCK_VIOLATION: i32 = 33;

/// Haelt die Sperrdatei ohne Freigabe offen. Faellt sie, darf die naechste Instanz starten.
pub struct InstanceLock {
    _file: File,
}

impl InstanceLock {
    pub fn acquire(root: &Path) -> std::io::Result<InstanceLock> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(root.join(LOCK_FILE))?;
        Ok(InstanceLock { _file: file })
    }
}

/// Warum die App nicht startet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Blocked {
    NotWritable { path: String },
    AlreadyRunning,
}

/// Ordner pruefen, Sperre nehmen, Konfiguration laden. Andere Fehler beim Laden (etwa eine
/// kaputte Konfiguration ohne Sicherung) meldet die Oberflaeche ueber `startup`.
/// Normaler Start ohne Warten (in Tests).
#[cfg(test)]
pub fn prepare(state: &AppState) -> Result<InstanceLock, Blocked> {
    prepare_waiting(state, Duration::ZERO)
}

/// Wie `prepare`, wartet aber bis zu `wait` auf die Sperre einer Instanz, die sich gerade
/// beendet (Neustart nach einem Update, `SYNCJECT_RESTART`).
pub fn prepare_waiting(state: &AppState, wait: Duration) -> Result<InstanceLock, Blocked> {
    let root = || Blocked::NotWritable {
        path: state.paths.root.display().to_string(),
    };
    state.paths.ensure_writable().map_err(|_| root())?;
    let until = Instant::now() + wait;
    let lock = loop {
        match InstanceLock::acquire(&state.paths.root) {
            Ok(lock) => break lock,
            Err(e) => match e.raw_os_error() {
                Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION) => {
                    if Instant::now() >= until {
                        return Err(Blocked::AlreadyRunning);
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
                _ => return Err(root()),
            },
        }
    };
    match state.boot() {
        Err(e) if e.key == "startup.not_writable" => Err(root()),
        _ => Ok(lock),
    }
}

/// Text der MessageBox.
pub fn message(blocked: &Blocked) -> String {
    match blocked {
        Blocked::AlreadyRunning => t("Syncject läuft aus diesem Ordner schon.", "Syncject is already running from this folder.").into(),
        Blocked::NotWritable { path } => tf(
            "Der App-Ordner {} ist nicht beschreibbar. Lege Syncject in einen Ordner, in dem du schreiben darfst.",
            "The app folder {} is not writable. Put Syncject in a folder you can write to.",
            &[path],
        ),
    }
}

/// Native Fehlermeldung, ohne Fenster der App.
pub fn show(blocked: &Blocked) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let text = wide(&message(blocked));
    let title = wide("Syncject");
    // SAFETY: beide Zeiger zeigen auf nullterminierte UTF-16-Puffer, die den Aufruf ueberleben.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n;
    use syncject_core::model::Lang;
    use syncject_core::paths::AppPaths;
    use syncject_core::testutil::test_dir;

    #[test]
    fn second_lock_fails_until_first_is_dropped() {
        let dir = test_dir();
        let first = InstanceLock::acquire(dir.path()).unwrap();
        let err = InstanceLock::acquire(dir.path())
            .err()
            .expect("zweite Sperre");
        assert_eq!(err.raw_os_error(), Some(ERROR_SHARING_VIOLATION));
        drop(first);
        InstanceLock::acquire(dir.path()).unwrap();
    }

    #[test]
    fn prepare_blocks_second_instance_of_same_folder() {
        let dir = test_dir();
        let a = AppState::new(AppPaths::at(dir.path()));
        let lock = prepare(&a).unwrap();
        let b = AppState::new(AppPaths::at(dir.path()));
        assert_eq!(prepare(&b).err(), Some(Blocked::AlreadyRunning));
        drop(lock);
        prepare(&b).unwrap();
    }

    #[test]
    fn restart_waits_for_lock() {
        let dir = test_dir();
        let a = AppState::new(AppPaths::at(dir.path()));
        let old = prepare(&a).unwrap();
        let released = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(500));
            drop(old);
        });
        let b = AppState::new(AppPaths::at(dir.path()));
        let _held = prepare_waiting(&b, std::time::Duration::from_secs(10))
            .expect("Sperre nach dem Warten");
        released.join().unwrap();
        // ohne Warten (normaler Start) sofort "laeuft schon"
        let c = AppState::new(AppPaths::at(dir.path()));
        assert_eq!(
            prepare_waiting(&c, std::time::Duration::ZERO).err(),
            Some(Blocked::AlreadyRunning)
        );
    }

    #[test]
    fn prepare_reports_not_writable_root_with_path() {
        let dir = test_dir();
        let file = dir.path().join("eine-datei");
        std::fs::write(&file, b"x").unwrap();
        let root = file.join("unter");
        let s = AppState::new(AppPaths::at(&root));
        let blocked = prepare(&s).err().expect("nicht beschreibbar");
        assert_eq!(
            blocked,
            Blocked::NotWritable {
                path: root.display().to_string()
            }
        );
        i18n::set(Some(&Lang::De));
        let de = message(&blocked);
        assert!(de.contains(&root.display().to_string()), "{de}");
        assert!(de.contains("nicht beschreibbar"));
        i18n::set(Some(&Lang::En));
        assert!(message(&blocked).contains("not writable"));
        i18n::set(Some(&Lang::De));
        assert!(message(&Blocked::AlreadyRunning).contains("läuft aus diesem Ordner schon"));
    }
}
