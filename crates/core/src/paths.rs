use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};

use crate::error::{CoreError, Result};
use crate::install::kind_of;
pub use crate::install::Kind;

/// Wo was liegt. `root` ist der Datenordner (Konfiguration, Verlauf, Logs, Sperre), `local` der
/// Ordner fuer Cache und Lauf-Ordner, `program` der Ordner der exe (samt rclone.exe).
/// Portabel und Benutzer-MSI: alles neben der exe. System-MSI: `%APPDATA%\Syncject` und
/// `%LOCALAPPDATA%\Syncject`, weil `Programme\` nicht beschreibbar ist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub kind: Kind,
    pub program: PathBuf,
    pub local: PathBuf,
    pub root: PathBuf,
    pub config: PathBuf,
    pub config_bak: PathBuf,
    pub history: PathBuf,
    pub logs: PathBuf,
    pub cache: PathBuf,
    pub work: PathBuf,
    /// Sperren je Job (`locks\job-<id>.lock`), siehe `joblock`.
    pub locks: PathBuf,
    pub rclone: PathBuf,
}

impl AppPaths {
    /// Alles unter einem Ordner (portabel); fuer Tests und den Normalfall.
    pub fn at(root: &Path) -> AppPaths {
        AppPaths::build(Kind::Portable, root, root, root)
    }

    fn build(kind: Kind, program: &Path, root: &Path, local: &Path) -> AppPaths {
        AppPaths {
            kind,
            program: program.to_path_buf(),
            local: local.to_path_buf(),
            root: root.to_path_buf(),
            config: root.join("syncject.json"),
            config_bak: root.join("syncject.json.bak"),
            history: root.join("history.jsonl"),
            logs: root.join("logs"),
            cache: local.join("cache"),
            work: local.join("work"),
            locks: local.join("locks"),
            rclone: program.join("rclone.exe"),
        }
    }

    /// Datenorte je Installationsart. Fehlt bei der System-MSI `APPDATA` oder `LOCALAPPDATA`,
    /// bleibt der jeweilige Ordner neben der exe.
    pub fn resolve(
        exe_dir: &Path,
        kind: Kind,
        appdata: Option<&Path>,
        localappdata: Option<&Path>,
    ) -> AppPaths {
        match kind {
            Kind::SystemMsi => {
                let root = appdata.map_or_else(|| exe_dir.to_path_buf(), |a| a.join("Syncject"));
                let local =
                    localappdata.map_or_else(|| exe_dir.to_path_buf(), |l| l.join("Syncject"));
                AppPaths::build(kind, exe_dir, &root, &local)
            }
            _ => AppPaths::build(kind, exe_dir, exe_dir, exe_dir),
        }
    }

    pub fn from_exe() -> Result<AppPaths> {
        let exe = std::env::current_exe()
            .map_err(|e| CoreError::new("startup.no_exe_path").arg("detail", e))?;
        let dir = exe
            .parent()
            .ok_or_else(|| CoreError::new("startup.no_exe_path").arg("detail", exe.display()))?;
        let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        Ok(AppPaths::resolve(
            dir,
            kind_of(dir),
            appdata.as_deref(),
            local.as_deref(),
        ))
    }

    /// Daten- und lokaler Ordner muessen beschreibbar sein, der Programmordner nicht.
    pub fn ensure_writable(&self) -> Result<()> {
        for dir in [&self.root, &self.local] {
            let fail = |_e: std::io::Error| {
                CoreError::new("startup.not_writable").arg("path", dir.display())
            };
            std::fs::create_dir_all(dir).map_err(fail)?;
            let probe = dir.join(".write-test");
            std::fs::write(&probe, b"x").map_err(fail)?;
            std::fs::remove_file(&probe).map_err(fail)?;
        }
        Ok(())
    }

    pub fn job_log(&self, job_id: u32, started: DateTime<Local>) -> PathBuf {
        self.logs
            .join(job_id.to_string())
            .join(format!("{}.log", started.format("%Y%m%d-%H%M%S")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::test_dir;
    use chrono::TimeZone;

    #[test]
    fn readonly_root_reports_not_writable() {
        let dir = test_dir();
        let file = dir.path().join("eine-datei");
        std::fs::write(&file, b"x").unwrap();
        let paths = AppPaths::at(&file.join("unter"));
        let err = paths.ensure_writable().unwrap_err();
        assert_eq!(err.key, "startup.not_writable");
        assert!(err.args.contains_key("path"));
    }

    #[test]
    fn writable_root_is_ok_and_leaves_no_probe() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        paths.ensure_writable().unwrap();
        assert!(!dir.path().join(".write-test").exists());
    }

    #[test]
    fn portable_and_user_keep_everything_next_to_exe() {
        let exe = Path::new("C:\\apps\\Syncject");
        for kind in [Kind::Portable, Kind::UserMsi] {
            let p = AppPaths::resolve(
                exe,
                kind,
                Some(Path::new("C:\\A")),
                Some(Path::new("C:\\L")),
            );
            assert_eq!(p.kind, kind);
            assert_eq!(p.root, exe);
            assert_eq!(p.local, exe);
            assert_eq!(p.program, exe);
            assert_eq!(p.cache, exe.join("cache"));
            assert_eq!(p.rclone, exe.join("rclone.exe"));
            assert_eq!(p.config, exe.join("syncject.json"));
        }
    }

    #[test]
    fn system_msi_splits_roaming_and_local() {
        let prog = Path::new("C:\\Program Files\\Syncject");
        let p = AppPaths::resolve(
            prog,
            Kind::SystemMsi,
            Some(Path::new("C:\\A")),
            Some(Path::new("C:\\L")),
        );
        let data = Path::new("C:\\A").join("Syncject");
        let local = Path::new("C:\\L").join("Syncject");
        assert_eq!(p.root, data);
        assert_eq!(p.config, data.join("syncject.json"));
        assert_eq!(p.config_bak, data.join("syncject.json.bak"));
        assert_eq!(p.history, data.join("history.jsonl"));
        assert_eq!(p.logs, data.join("logs"));
        assert_eq!(p.local, local);
        assert_eq!(p.work, local.join("work"));
        assert_eq!(p.cache, local.join("cache"));
        assert_eq!(p.program, prog);
        assert_eq!(p.rclone, prog.join("rclone.exe"));
    }

    #[test]
    fn ensure_writable_creates_missing_data_dirs() {
        let dir = test_dir();
        let prog = dir.path().join("prog");
        std::fs::create_dir_all(&prog).unwrap();
        let a = dir.path().join("roaming");
        let l = dir.path().join("lokal");
        let p = AppPaths::resolve(&prog, Kind::SystemMsi, Some(&a), Some(&l));
        p.ensure_writable().unwrap();
        assert!(a.join("Syncject").is_dir());
        assert!(l.join("Syncject").is_dir());
        assert_eq!(std::fs::read_dir(&prog).unwrap().count(), 0);
    }

    #[test]
    fn job_log_path_format() {
        let paths = AppPaths::at(Path::new("C:\\app"));
        let t = Local.with_ymd_and_hms(2026, 11, 20, 8, 5, 9).unwrap();
        assert_eq!(
            paths.job_log(7, t),
            Path::new("C:\\app")
                .join("logs")
                .join("7")
                .join("20261120-080509.log")
        );
    }
}
