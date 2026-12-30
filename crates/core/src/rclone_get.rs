//! rclone vom Hersteller holen: genau die Fassung, mit der Syncject getestet ist, geprüft gegen eine fest eingebaute
//! Prüfsumme. Oder eine eigene `rclone.exe` an ihren Platz neben der Exe legen.

use std::path::Path;
use std::time::Duration;

use crate::error::{CoreError, Result};
use crate::meta;
use crate::update::{download, sha256_hex, swap_file, unzip_one, Creds};

/// Die getestete Fassung. Beim Anheben auch die Prüfsumme (SHA256SUMS bei rclone.org) und `scripts\fetch-rclone.ps1`.
pub const VERSION: &str = "1.76.1";
pub const SHA256: &str = "dd427474e0cdb8bf1461c742340c893f153ec7bede92e5c1c80659248ec1dfa8";
/// Größe des Downloads, für den Text im Fenster
pub const MEGABYTES: u32 = 30;
pub const HOMEPAGE: &str = "https://rclone.org";

fn folder() -> String {
    format!("rclone-v{VERSION}-windows-amd64")
}

pub fn url() -> String {
    format!("https://downloads.rclone.org/v{VERSION}/{}.zip", folder())
}

/// "1.76.1" oder "v1.77.0-beta.8123.abc" als vergleichbare Zahlen.
fn number(version: &str) -> Option<(u32, u32, u32)> {
    let plain = version.trim().trim_start_matches('v').split(['-', '+', ' ']).next()?;
    let mut it = plain.split('.').map(|p| p.parse::<u32>().ok());
    Some((it.next()??, it.next()??, it.next().flatten().unwrap_or(0)))
}

/// Ist die vorhandene Fassung älter als die getestete? Eine neuere eigene bleibt in Ruhe.
pub fn outdated(have: &str) -> bool {
    matches!((number(have), number(VERSION)), (Some(a), Some(b)) if a < b)
}

/// Lädt, prüft und legt `target` hin. `progress` bekommt geladene und erwartete Bytes, `false` bricht ab.
pub fn fetch(target: &Path, progress: &dyn Fn(u64, u64) -> bool) -> Result<String> {
    fetch_from(&url(), SHA256, target, progress)
}

fn fetch_from(url: &str, sha: &str, target: &Path, progress: &dyn Fn(u64, u64) -> bool) -> Result<String> {
    let zip = download(url, &Creds::default(), 60, progress)?;
    if !sha256_hex(&zip).eq_ignore_ascii_case(sha) {
        return Err(CoreError::new("rclone.checksum"));
    }
    place(target, &unzip_one(&zip, &format!("{}/rclone.exe", folder()))?)
}

/// Übernimmt eine eigene Datei, wenn sie sich am neuen Platz als rclone meldet.
pub fn adopt(source: &Path, target: &Path) -> Result<String> {
    let data = std::fs::read(source).map_err(|e| CoreError::new("rclone.read_failed").arg("path", source.display()).arg("detail", e))?;
    place(target, &data)
}

/// Schreibt die Datei an ihren Platz und fragt sie nach ihrer Version. Läuft sie nicht, kommt die alte zurück.
fn place(target: &Path, data: &[u8]) -> Result<String> {
    let old = if target.exists() {
        Some(swap_file(target, data)?)
    } else {
        let part = target.with_extension("exe.new");
        let put = std::fs::write(&part, data).and_then(|()| std::fs::rename(&part, target));
        put.map_err(|e| {
            let _ = std::fs::remove_file(&part);
            CoreError::new("rclone.write_failed").arg("path", target.display()).arg("detail", e)
        })?;
        None
    };
    // Ein Virenscanner hält die frische Datei gern noch einen Moment fest
    let mut version = meta::rclone_version(target);
    for _ in 0..5 {
        if version.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
        version = meta::rclone_version(target);
    }
    if version.is_err() {
        let _ = std::fs::remove_file(target);
        if let Some(old) = old {
            let _ = std::fs::rename(old, target);
        }
    }
    version
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{fake_http, fake_rclone, stored_zip, test_dir, Route};

    fn server(body: Vec<u8>) -> String {
        fake_http(vec![Route { path: "/r.zip".into(), status: 200, content_type: "application/zip", body }], None) + "/r.zip"
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(outdated("1.75.9") && outdated("1.9.0") && outdated("v1.76.0-beta.1.abc"));
        assert!(!outdated(VERSION) && !outdated("1.77.0-beta.8123.abc") && !outdated("1.100.0") && !outdated("DEV"));
        assert!(url().starts_with("https://downloads.rclone.org/v1.") && SHA256.len() == 64);
    }

    #[test]
    fn a_download_is_checked_and_put_in_place() {
        let dir = test_dir();
        let target = dir.path().join("rclone.exe");
        let zip = stored_zip(&[(&format!("{}/rclone.exe", folder()), &std::fs::read(fake_rclone()).unwrap())]);
        let sha = sha256_hex(&zip);
        let url = server(zip.clone());
        // Falsche Prüfsumme: nichts bleibt liegen
        assert_eq!(fetch_from(&url, SHA256, &target, &|_, _| true).unwrap_err().key, "rclone.checksum");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        std::fs::write(dir.path().join("fake-rclone.json"), r#"{"version":"1.76.0"}"#).unwrap();
        // Abgebrochen
        assert_eq!(fetch_from(&url, &sha, &target, &|_, _| false).unwrap_err().key, "download.cancelled");
        assert!(!target.exists());
        let seen = std::cell::Cell::new((0, 0));
        let version = fetch_from(&url, &sha, &target, &|a, b| {
            seen.set((a, b));
            true
        });
        assert_eq!(version.unwrap(), "1.76.0", "so meldet sich der Ersatz");
        assert_eq!(seen.get(), (zip.len() as u64, zip.len() as u64));
    }

    #[test]
    fn a_file_that_does_not_run_changes_nothing() {
        let dir = test_dir();
        let target = dir.path().join("rclone.exe");
        let own = dir.path().join("eigene.exe");
        std::fs::write(dir.path().join("fake-rclone.json"), r#"{"version":"1.76.0"}"#).unwrap();
        std::fs::write(&own, b"kein Programm").unwrap();
        assert!(adopt(&own, &target).is_err());
        assert!(!target.exists());
        std::fs::copy(fake_rclone(), &target).unwrap();
        let zip = stored_zip(&[(&format!("{}/rclone.exe", folder()), b"kaputt")]);
        let sha = sha256_hex(&zip);
        assert!(fetch_from(&server(zip), &sha, &target, &|_, _| true).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), std::fs::read(fake_rclone()).unwrap(), "die alte bleibt");
        std::fs::copy(fake_rclone(), &own).unwrap();
        assert_eq!(adopt(&own, &target).unwrap(), "1.76.0");
    }

    #[test]
    #[ignore = "lädt rclone von rclone.org"]
    fn the_real_download_matches() {
        let dir = test_dir();
        let target = dir.path().join("rclone.exe");
        assert_eq!(fetch(&target, &|_, _| true).unwrap(), VERSION);
        if let Some(keep) = std::env::var_os("SYNCJECT_KEEP_RCLONE") {
            std::fs::copy(&target, keep).unwrap();
        }
    }
}
