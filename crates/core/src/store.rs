use std::path::PathBuf;

use chrono::Local;

use crate::error::{CoreError, Result};
use crate::model::Config;
use crate::paths::AppPaths;

#[derive(Debug, PartialEq)]
pub enum Loaded {
    /// Keine Konfiguration vorhanden: frischer Start.
    Fresh(Config),
    Ok(Config),
    /// `syncject.json` war kaputt, die Sicherung wurde geladen. Die kaputte
    /// Datei liegt unter `broken`; `syncject.json` entsteht erst beim naechsten `save` neu.
    FromBackup {
        config: Config,
        broken: PathBuf,
    },
}

fn io_err(key: &str, path: &std::path::Path, e: std::io::Error) -> CoreError {
    CoreError::new(key)
        .arg("path", path.display())
        .arg("detail", e)
}

pub fn read_config(path: &std::path::Path) -> Result<Config> {
    let bytes = std::fs::read(path).map_err(|e| io_err("config.read_failed", path, e))?;
    let mut cfg: Config = serde_json::from_slice(&bytes).map_err(|e| {
        CoreError::new("config.broken")
            .arg("path", path.display())
            .arg("detail", e)
    })?;
    cfg.normalize();
    Ok(cfg)
}

pub fn load(paths: &AppPaths) -> Result<Loaded> {
    if !paths.config.exists() {
        return Ok(Loaded::Fresh(Config::default()));
    }
    let err = match read_config(&paths.config) {
        Ok(cfg) => return Ok(Loaded::Ok(cfg)),
        Err(e) => e,
    };
    if err.key != "config.broken" || !paths.config_bak.exists() {
        return Err(err);
    }
    // Erst die Sicherung pruefen, damit die kaputte Datei nur dann beiseitegelegt wird,
    // wenn es wirklich einen Ausweg gibt.
    let config = match read_config(&paths.config_bak) {
        Ok(cfg) => cfg,
        Err(_) => return Err(err),
    };
    let stamp = Local::now().format("%Y%m%d-%H%M%S");
    let broken = paths.root.join(format!("syncject.json.broken-{stamp}"));
    std::fs::rename(&paths.config, &broken)
        .map_err(|e| io_err("config.write_failed", &broken, e))?;
    Ok(Loaded::FromBackup { config, broken })
}

pub fn save(paths: &AppPaths, cfg: &Config) -> Result<()> {
    let tmp = paths.root.join("syncject.json.tmp");
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| CoreError::new("config.write_failed").arg("detail", e))?;
    std::fs::write(&tmp, json).map_err(|e| io_err("config.write_failed", &tmp, e))?;
    if paths.config.exists() {
        std::fs::copy(&paths.config, &paths.config_bak)
            .map_err(|e| io_err("config.write_failed", &paths.config_bak, e))?;
    }
    std::fs::rename(&tmp, &paths.config)
        .map_err(|e| io_err("config.write_failed", &paths.config, e))?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;
    use crate::testutil::test_dir;
    use std::collections::BTreeMap;

    fn sample() -> Config {
        let mut c = Config::default();
        let rid = c.next_id();
        c.remotes.push(Remote {
            id: rid,
            name: "NAS".into(),
            backend: "sftp".into(),
            fields: BTreeMap::from([("host".to_string(), "nas".to_string())]),
            secrets: BTreeMap::from([(
                "pass".to_string(),
                Sealed {
                    nonce: "n".into(),
                    data: "d".into(),
                },
            )]),
            host_key: Some("ssh-ed25519 AAAA".into()),
        });
        let jid = c.next_id();
        c.jobs.push(Job {
            id: jid,
            name: "Daten".into(),
            source: Endpoint {
                remote: None,
                path: "D:\\Daten".into(),
            },
            target: Endpoint {
                remote: Some(rid),
                path: "/share".into(),
            },
            mode: Mode::Sync,
            flags: BTreeMap::from([
                (
                    "exclude".to_string(),
                    FlagValue::List(vec!["*.tmp".into(), "~*".into()]),
                ),
                ("no-traverse".to_string(), FlagValue::Bool(true)),
                ("transfers".to_string(), FlagValue::Text("8".into())),
            ]),
            secret_flags: BTreeMap::new(),
            approved: None,
            group: None,
            schedule: None,
            skip_system: false,
            enabled: true,
        });
        c
    }

    fn named(name: &str, jobs: usize) -> Config {
        let mut c = Config::default();
        c.settings.window = Some((jobs as u32, 1));
        c.remotes.clear();
        c.next_id = jobs as u32 + 1;
        let _ = name;
        c
    }

    #[test]
    fn save_then_load_roundtrips() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let original = sample();
        save(&paths, &original).unwrap();
        assert_eq!(load(&paths).unwrap(), Loaded::Ok(original));
    }

    #[test]
    fn save_keeps_previous_as_bak() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (a, b) = (named("a", 1), named("b", 2));
        save(&paths, &a).unwrap();
        save(&paths, &b).unwrap();
        let bak: Config =
            serde_json::from_str(&std::fs::read_to_string(&paths.config_bak).unwrap()).unwrap();
        let cur: Config =
            serde_json::from_str(&std::fs::read_to_string(&paths.config).unwrap()).unwrap();
        assert_eq!(bak, a);
        assert_eq!(cur, b);
        assert!(!dir.path().join("syncject.json.tmp").exists());
    }

    #[test]
    fn missing_file_is_fresh() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        assert_eq!(load(&paths).unwrap(), Loaded::Fresh(Config::default()));
    }

    #[test]
    fn broken_file_falls_back_to_bak_and_moves_it_aside() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (a, b) = (named("a", 1), named("b", 2));
        save(&paths, &a).unwrap();
        save(&paths, &b).unwrap();
        std::fs::write(&paths.config, "{kaputt").unwrap();
        match load(&paths).unwrap() {
            Loaded::FromBackup { config, broken } => {
                assert_eq!(config, a);
                assert!(broken.exists());
                let name = broken.file_name().unwrap().to_string_lossy().into_owned();
                assert!(name.starts_with("syncject.json.broken-"), "{name}");
                assert_eq!(std::fs::read_to_string(&broken).unwrap(), "{kaputt");
            }
            other => panic!("unerwartet: {other:?}"),
        }
        // Die kaputte Datei wurde nur beiseitegelegt, syncject.json wird erst beim naechsten save neu geschrieben.
        assert!(!paths.config.exists());
        save(&paths, &a).unwrap();
        assert_eq!(load(&paths).unwrap(), Loaded::Ok(a));
    }

    #[test]
    fn invalid_utf8_falls_back_to_bak() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (a, b) = (named("a", 1), named("b", 2));
        save(&paths, &a).unwrap();
        save(&paths, &b).unwrap();
        std::fs::write(&paths.config, [0xffu8, 0xfe]).unwrap();
        match load(&paths).unwrap() {
            Loaded::FromBackup { config, broken } => {
                assert_eq!(config, a);
                assert_eq!(std::fs::read(&broken).unwrap(), vec![0xff, 0xfe]);
            }
            other => panic!("unerwartet: {other:?}"),
        }
    }

    #[test]
    fn broken_without_bak_is_error() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        std::fs::write(&paths.config, "{kaputt").unwrap();
        let err = load(&paths).unwrap_err();
        assert_eq!(err.key, "config.broken");
        assert!(paths.config.exists(), "kaputte Datei bleibt unangetastet");
    }
}
