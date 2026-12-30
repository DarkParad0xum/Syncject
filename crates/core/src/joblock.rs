//! Sperren ueber Prozessgrenzen: die App und ein geplanter Lauf (`--run`) laufen nebeneinander.
//! Eine Datei, exklusiv offen (ohne Freigabe), haelt die Sperre, solange der Lauf lebt.
//!
//! - `locks\job-<id>.lock` im lokalen Ordner: derselbe Job laeuft nur einmal.
//! - `run.lock` in jedem Lauf-Ordner unter `work\`: `recover_work` laesst laufende Ordner stehen.

use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::paths::AppPaths;

/// Datei in jedem Lauf-Ordner, offen solange der Lauf lebt.
pub const RUN_LOCK: &str = "run.lock";

/// Windows: ein anderer Prozess hat die Datei ohne Freigabe offen.
const ERROR_SHARING_VIOLATION: i32 = 32;
const ERROR_LOCK_VIOLATION: i32 = 33;

/// Gehaltene Sperre; faellt mit dem Wert.
#[derive(Debug)]
pub struct FileLock {
    _file: File,
}

fn held(e: &std::io::Error) -> bool {
    matches!(
        e.raw_os_error(),
        Some(ERROR_SHARING_VIOLATION) | Some(ERROR_LOCK_VIOLATION)
    )
}

/// Oeffnet `path` exklusiv. `Ok(None)`, wenn ein anderer die Sperre haelt.
pub fn try_lock(path: &Path) -> std::io::Result<Option<FileLock>> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    match OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(path)
    {
        Ok(file) => Ok(Some(FileLock { _file: file })),
        Err(e) if held(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

pub fn job_lock_path(paths: &AppPaths, job_id: u32) -> PathBuf {
    paths.locks.join(format!("job-{job_id}.lock"))
}

/// Sperre fuer einen Job. `Ok(None)`: der Job laeuft schon (hier oder in einem anderen Prozess).
pub fn try_job(paths: &AppPaths, job_id: u32) -> std::io::Result<Option<FileLock>> {
    try_lock(&job_lock_path(paths, job_id))
}

/// `locks\job-<id>.run`: Log (relativ zum Datenordner) des laufenden Laufs.
pub fn run_info_path(paths: &AppPaths, job_id: u32) -> PathBuf {
    paths.locks.join(format!("job-{job_id}.run"))
}

/// Log des gerade laufenden Laufs dieses Jobs, nur solange jemand die Sperre haelt.
pub fn running_log(paths: &AppPaths, job_id: u32) -> Option<String> {
    if !is_held(paths, job_id) {
        return None;
    }
    let text = std::fs::read_to_string(run_info_path(paths, job_id)).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Haelt gerade jemand die Sperre dieses Jobs?
pub fn is_held(paths: &AppPaths, job_id: u32) -> bool {
    let path = job_lock_path(paths, job_id);
    if !path.exists() {
        return false;
    }
    matches!(try_lock(&path), Ok(None))
}

/// Haelt irgendein Prozess eine Job-Sperre?
pub fn any_held(paths: &AppPaths) -> bool {
    let Ok(entries) = std::fs::read_dir(&paths.locks) else {
        return false;
    };
    entries.flatten().any(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        name.starts_with("job-") && name.ends_with(".lock") && matches!(try_lock(&e.path()), Ok(None))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::test_dir;

    #[test]
    fn job_lock_second_acquire_is_none() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let first = try_job(&paths, 4).unwrap();
        assert!(first.is_some());
        assert!(try_job(&paths, 4).unwrap().is_none());
        assert!(is_held(&paths, 4));
        assert!(any_held(&paths));
        // anderer Job ist frei
        assert!(try_job(&paths, 5).unwrap().is_some());
    }

    #[test]
    fn job_lock_released_on_drop() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let first = try_job(&paths, 4).unwrap();
        drop(first);
        assert!(!is_held(&paths, 4));
        assert!(!any_held(&paths));
        assert!(try_job(&paths, 4).unwrap().is_some());
    }

    #[test]
    fn is_held_false_without_file() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        assert!(!is_held(&paths, 9));
        assert!(!any_held(&paths));
    }
}
