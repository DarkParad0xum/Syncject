//! Prüft in einem Programm, ob die Kopie dieses Pakets (`vendor/frameject`, geholt mit `hole.ps1`) noch so ist
//! wie geholt. Änderungen gehören ins Repo Frameject, sonst laufen die Programme wieder auseinander.
//!
//! ```ignore
//! #[test]
//! fn frameject_is_untouched() {
//!     frameject::copy::check(concat!(env!("CARGO_MANIFEST_DIR"), "/vendor/frameject")).unwrap();
//! }
//! ```

use std::collections::BTreeMap;
use std::path::Path;

/// SHA-256 je Datei, wie `sha256sum` sie schreibt; legt `hole.ps1` an.
pub const SUMS: &str = "PRUEFSUMMEN.txt";

/// Fehler: was geändert, dazugekommen oder verschwunden ist.
pub fn check(dir: impl AsRef<Path>) -> Result<(), String> {
    let dir = dir.as_ref();
    let list = std::fs::read_to_string(dir.join(SUMS)).map_err(|e| format!("{SUMS}: {e}"))?;
    let mut want: BTreeMap<&str, &str> = list.lines().filter_map(|l| l.split_once("  ")).map(|(sum, name)| (name, sum)).collect();
    if want.is_empty() {
        return Err(format!("{SUMS} ist leer"));
    }
    let mut bad = Vec::new();
    for name in files(dir, "").map_err(|e| e.to_string())? {
        let data = std::fs::read(dir.join(&name)).map_err(|e| format!("{name}: {e}"))?;
        match want.remove(name.as_str()) {
            Some(sum) if sum == sha256(&data) => {}
            Some(_) => bad.push(format!("geändert: {name}")),
            None => bad.push(format!("dazugekommen: {name}")),
        }
    }
    bad.extend(want.keys().map(|n| format!("fehlt: {n}")));
    if bad.is_empty() {
        return Ok(());
    }
    Err(format!("vendor/frameject ist nicht mehr wie geholt. Änderungen gehören ins Repo Frameject, danach neu holen.\n{}", bad.join("\n")))
}

/// Alle Dateien unter `dir`, Namen mit Schrägstrich, ohne die Prüfsummen selbst.
fn files(dir: &Path, below: &str) -> std::io::Result<Vec<String>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir.join(below))? {
        let e = e?;
        let name = e.file_name().to_string_lossy().into_owned();
        let name = if below.is_empty() { name } else { format!("{below}/{name}") };
        if e.file_type()?.is_dir() {
            out.extend(files(dir, &name)?);
        } else if name != SUMS {
            out.push(name);
        }
    }
    Ok(out)
}

fn sha256(data: &[u8]) -> String {
    use windows_sys::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
    let mut out = [0u8; 32];
    // SAFETY: beide Puffer mit ihrer Länge, kein Schlüssel
    let r = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0, data.as_ptr(), data.len() as u32, out.as_mut_ptr(), 32) };
    assert_eq!(r, 0, "SHA-256");
    out.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_hash() {
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn changes_are_found() {
        let dir = std::env::temp_dir().join(format!("frameject-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/a.rs"), "a").unwrap();
        std::fs::write(dir.join("src/b.rs"), "b").unwrap();
        assert!(check(&dir).is_err(), "ohne Prüfsummen");
        std::fs::write(dir.join(SUMS), format!("{}  src/a.rs\r\n{}  src/b.rs\r\n", sha256(b"a"), sha256(b"b"))).unwrap();
        assert_eq!(check(&dir), Ok(()));
        std::fs::write(dir.join("src/a.rs"), "anders").unwrap();
        std::fs::write(dir.join("neu.rs"), "").unwrap();
        std::fs::remove_file(dir.join("src/b.rs")).unwrap();
        let e = check(&dir).unwrap_err();
        assert!(["geändert: src/a.rs", "dazugekommen: neu.rs", "fehlt: src/b.rs"].iter().all(|w| e.contains(w)), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
