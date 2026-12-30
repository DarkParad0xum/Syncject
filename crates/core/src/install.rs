//! Wie diese exe installiert ist: portabel, per Benutzer-MSI oder per System-MSI. Die MSIs legen
//! eine Markerdatei neben die exe; daran haengen Datenorte und Update-Paket.

use std::path::Path;

use serde::{Deserialize, Serialize};

pub use crate::edition::{MANAGED_MARKER, USER_MARKER};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Portable,
    UserMsi,
    SystemMsi,
}

pub fn kind_of(exe_dir: &Path) -> Kind {
    if exe_dir.join(MANAGED_MARKER).is_file() {
        Kind::SystemMsi
    } else if exe_dir.join(USER_MARKER).is_file() {
        Kind::UserMsi
    } else {
        Kind::Portable
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::test_dir;

    #[test]
    fn marker_files_decide_kind() {
        let dir = test_dir();
        let d = dir.path();
        assert_eq!(kind_of(d), Kind::Portable);
        std::fs::write(d.join(USER_MARKER), "").unwrap();
        assert_eq!(kind_of(d), Kind::UserMsi);
        std::fs::write(d.join(MANAGED_MARKER), "").unwrap();
        assert_eq!(kind_of(d), Kind::SystemMsi);
        std::fs::remove_file(d.join(USER_MARKER)).unwrap();
        assert_eq!(kind_of(d), Kind::SystemMsi);
    }

    #[test]
    fn kind_serializes_lowercase() {
        assert_eq!(
            serde_json::to_string(&Kind::UserMsi).unwrap(),
            "\"usermsi\""
        );
        assert_eq!(
            serde_json::to_string(&Kind::SystemMsi).unwrap(),
            "\"systemmsi\""
        );
    }
}
