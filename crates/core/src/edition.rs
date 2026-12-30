//! The few things that depend on where this copy of the program is published.

/// Where the updater looks for new releases.
pub const UPDATE_URL: &str = "https://github.com/DarkParad0xum/Syncject/releases";

/// Public releases need no login.
pub const UPDATE_TOKEN: Option<&str> = None;

/// Public half of the Ed25519 key that signs `update.json`.
pub const UPDATE_KEY: &str = "159b82fb30c2b404696e57752e720dc2c03eac9ebaf73514b1d09ed418d332d4";

/// Address and login are fixed and not shown in the update window.
pub const UPDATE_EDITABLE: bool = false;

/// Next to the exe of an installation that is managed centrally: updates are only shown, never installed.
pub const MANAGED_MARKER: &str = "centrally-managed.txt";

/// Next to the exe of the MSI for a single user. Only names the kind of installation.
pub const USER_MARKER: &str = "user-installed.txt";

/// The zip of a release that holds the new exe, and the name of the exe inside it.
pub fn zip_name(version: &str) -> String {
    format!("Syncject-{version}-windows-x64-portable.zip")
}
pub const EXE_IN_ZIP: &str = "Syncject/syncject.exe";

/// rclone is not part of the packages, the program downloads it from rclone.org when asked to.
pub const RCLONE_IN_ZIP: Option<&str> = None;

/// What a release must contain besides the zip.
pub fn packages(version: &str) -> Vec<String> {
    vec![format!("Syncject-{version}-windows-x64-user.msi")]
}

/// Known text in the header of the vault, never change it.
pub const VAULT_CHECK: &str = "syncject-vault-v1";
