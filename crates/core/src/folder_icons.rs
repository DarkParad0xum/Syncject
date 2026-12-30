//! Ordnersymbole auf lokalen Windows-Zielen: rclone kopiert eine `desktop.ini`, aber nicht die
//! Attribute. Windows wertet sie nur aus, wenn der Ordner "Schreibgeschuetzt" ist; die Datei
//! selbst ist ueblicherweise versteckt und System. Das setzt `apply` fuer die kopierten Dateien.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{
    GetFileAttributesW, SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY,
    FILE_ATTRIBUTE_SYSTEM, FILE_FLAGS_AND_ATTRIBUTES, INVALID_FILE_ATTRIBUTES,
};

/// Ist das eine kopierte `desktop.ini`? (rclone-Logzeile "Copied (new)", "Copied (replaced ...)")
pub fn is_icon_copy(msg: &str, object: &str) -> bool {
    let name = object.rsplit(['/', '\\']).next().unwrap_or(object);
    msg.starts_with("Copied") && name.eq_ignore_ascii_case("desktop.ini")
}

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

/// Fuegt Attribute hinzu, ohne andere zu entfernen.
fn add_attrs(p: &Path, add: u32) -> std::result::Result<(), String> {
    let w = wide(p);
    unsafe {
        let cur = GetFileAttributesW(PCWSTR(w.as_ptr()));
        if cur == INVALID_FILE_ATTRIBUTES {
            return Err(format!("{}: nicht gefunden", p.display()));
        }
        SetFileAttributesW(PCWSTR(w.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(cur | add))
            .map_err(|e| format!("{}: {e}", p.display()))
    }
}

/// Setzt fuer jede kopierte `desktop.ini` (Pfad relativ zu `root`, `/` getrennt) die Datei auf
/// versteckt und System und ihren Ordner auf schreibgeschuetzt. Die Wurzel selbst bleibt.
/// Liefert Fehlermeldungen, bricht aber nicht ab.
pub fn apply(root: &Path, objects: &[String]) -> Vec<String> {
    let mut errors = Vec::new();
    for o in objects {
        let file = root.join(o.replace('/', "\\"));
        if let Err(e) = add_attrs(&file, FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) {
            errors.push(e);
            continue;
        }
        if let Some(dir) = file.parent() {
            if dir != root {
                if let Err(e) = add_attrs(dir, FILE_ATTRIBUTE_READONLY.0) {
                    errors.push(e);
                }
            }
        }
    }
    errors
}

/// Nachtraeglich: alle `desktop.ini` unter `root` suchen und wirksam machen. Verknuepfungen
/// (Junctions, Symlinks) und nicht lesbare Ordner (System Volume Information) werden
/// uebersprungen. Liefert die Anzahl und Fehlermeldungen.
pub fn repair(root: &Path) -> (usize, Vec<String>) {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let Ok(ft) = e.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let p = e.path();
            if ft.is_dir() {
                // Junctions melden sich unter Windows als Ordner mit Reparse-Punkt.
                use std::os::windows::fs::MetadataExt;
                let reparse = std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_attributes() & 0x400 != 0);
                if !reparse {
                    stack.push(p);
                }
            } else if e.file_name().to_string_lossy().eq_ignore_ascii_case("desktop.ini") {
                if let Ok(rel) = p.strip_prefix(root) {
                    found.push(rel.display().to_string());
                }
            }
        }
    }
    let errors = apply(root, &found);
    (found.len(), errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::test_dir;
    use std::os::windows::fs::MetadataExt;

    fn attrs(p: &Path) -> u32 {
        std::fs::metadata(p).unwrap().file_attributes()
    }

    #[test]
    fn repair_finds_all_desktop_ini_below_root() {
        let dir = test_dir();
        let root = dir.path();
        for f in ["A/desktop.ini", "A/B/Desktop.ini", "C/datei.txt", "desktop.ini"] {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "x").unwrap();
        }
        let (count, errors) = repair(root);
        assert_eq!(count, 3);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(attrs(&root.join("A")) & FILE_ATTRIBUTE_READONLY.0 != 0);
        assert!(attrs(&root.join("A/B")) & FILE_ATTRIBUTE_READONLY.0 != 0);
        assert!(attrs(&root.join("C")) & FILE_ATTRIBUTE_READONLY.0 == 0);
        for p in ["A/desktop.ini", "A/B/Desktop.ini", "desktop.ini"] {
            std::process::Command::new("attrib").args(["-h", "-s"]).arg(root.join(p)).status().unwrap();
        }
        for p in ["A", "A/B"] {
            std::process::Command::new("attrib").arg("-r").arg(root.join(p)).status().unwrap();
        }
    }

    #[test]
    fn recognizes_copied_desktop_ini_only() {
        assert!(is_icon_copy("Copied (new)", "Bilder/desktop.ini"));
        assert!(is_icon_copy("Copied (replaced existing)", "A/B/Desktop.INI"));
        assert!(is_icon_copy("Copied (new)", "desktop.ini"));
        assert!(!is_icon_copy("Deleted", "Bilder/desktop.ini"));
        assert!(!is_icon_copy("Copied (new)", "Bilder/desktop.ini.bak"));
        assert!(!is_icon_copy("Copied (new)", "Bilder/mydesktop.ini"));
    }

    #[test]
    fn sets_folder_readonly_and_file_hidden_system() {
        let dir = test_dir();
        let root = dir.path();
        std::fs::create_dir_all(root.join("Tools/Unter")).unwrap();
        std::fs::write(root.join("Tools/Unter/desktop.ini"), "[.ShellClassInfo]").unwrap();
        std::fs::write(root.join("desktop.ini"), "[.ShellClassInfo]").unwrap();
        let errors = apply(root, &["Tools/Unter/desktop.ini".into(), "desktop.ini".into(), "fehlt/desktop.ini".into()]);
        assert_eq!(errors.len(), 1, "{errors:?}");
        let f = attrs(&root.join("Tools/Unter/desktop.ini"));
        assert!(f & FILE_ATTRIBUTE_HIDDEN.0 != 0 && f & FILE_ATTRIBUTE_SYSTEM.0 != 0);
        assert!(attrs(&root.join("Tools/Unter")) & FILE_ATTRIBUTE_READONLY.0 != 0);
        assert!(attrs(&root.join("Tools")) & FILE_ATTRIBUTE_READONLY.0 == 0, "nur der eigene Ordner");
        assert!(attrs(root) & FILE_ATTRIBUTE_READONLY.0 == 0, "Wurzel bleibt");
        // Aufraeumen: Testordner muss loeschbar bleiben
        for p in [root.join("Tools/Unter/desktop.ini"), root.join("desktop.ini")] {
            std::process::Command::new("attrib").args(["-h", "-s"]).arg(&p).status().unwrap();
        }
        std::process::Command::new("attrib").arg("-r").arg(root.join("Tools/Unter")).status().unwrap();
    }
}
