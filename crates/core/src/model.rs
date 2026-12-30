use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Verschluesselter Wert (base64).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Sealed {
    pub nonce: String,
    pub data: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum View {
    List,
    Tiles,
    Table,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    De,
    En,
    Es,
    Fr,
    It,
    Nl,
    Pt,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Sync,
    Copy,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Light,
    Dark,
}

/// `None` bei lang und theme heisst: nach Windows richten.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub view: View,
    pub lang: Option<Lang>,
    pub theme: Option<Theme>,
    pub log_open: bool,
    pub window: Option<(u32, u32)>,
    /// Breite der Job-Navigation und Hoehe des Logs in Pixeln; `None` = Vorgabe der Oberflaeche.
    #[serde(default)]
    pub side_width: Option<u32>,
    #[serde(default)]
    pub log_height: Option<u32>,
    /// Wo die Spalten des Explorers zuletzt standen.
    #[serde(default)]
    pub explorer: ExplorerSettings,
    /// Aussehen und Fensterlage. `None`: Vorgabe, hell oder dunkel nach `theme`.
    #[serde(default)]
    pub look: Option<Look>,
    /// Fenster des Probelauf-Berichts, `None` = Vorgabe.
    #[serde(default)]
    pub report: Option<ReportView>,
    /// Diese Version von rclone soll Syncject nicht mehr von selbst anbieten.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rclone_later: Option<String>,
}

/// Groesse des Berichts und Anteile seiner Spalten (Uebertragen, Loeschen, Fehler).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ReportView {
    pub width: u32,
    pub height: u32,
    pub shares: [u32; 3],
}

impl Default for ReportView {
    fn default() -> Self {
        ReportView {
            width: 656,
            height: 356,
            shares: [1000; 3],
        }
    }
}

/// Aussehen der Oberflaeche, in den Texten von Frameject.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Look {
    pub mode: String,
    pub themes: String,
    pub gloss: bool,
    pub font: String,
    /// Schriftgroesse in Prozent
    pub size: u32,
    pub menu_in_title: bool,
    /// Alle Menues hinter einem Knopf
    pub single_menu: bool,
    /// Fensterlage, leer heisst mittig
    pub place: String,
    pub maximized: bool,
}

/// Eine Spalte des Explorers: Remote (`None` = dieser Rechner) und Ordner.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct SideState {
    pub remote: Option<u32>,
    pub path: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ExplorerSettings {
    #[serde(default)]
    pub left: SideState,
    #[serde(default)]
    pub right: SideState,
    /// Geschuetzte Systemdateien ausblenden (Windows-Attribute auf Dieser PC plus `hidden`)
    #[serde(default = "yes")]
    pub hide_system: bool,
    /// Namen, die mit Punkt beginnen, ausblenden
    #[serde(default)]
    pub hide_dot: bool,
    /// Ausgeblendete Namen, `*` und `?` erlaubt, ohne Gross/klein
    #[serde(default = "default_hidden")]
    pub hidden: Vec<String>,
}

fn yes() -> bool {
    true
}

/// Bekannte Windows-Systemeintraege, die auch ueber SMB auftauchen.
pub fn default_hidden() -> Vec<String> {
    [
        "$Recycle.Bin",
        "System Volume Information",
        "pagefile.sys",
        "swapfile.sys",
        "hiberfil.sys",
        "DumpStack.log.tmp",
        "Config.Msi",
        "Recovery",
        "desktop.ini",
        "Thumbs.db",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

impl Default for ExplorerSettings {
    fn default() -> Self {
        ExplorerSettings {
            left: SideState::default(),
            right: SideState::default(),
            hide_system: true,
            hide_dot: false,
            hidden: default_hidden(),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            view: View::List,
            lang: None,
            theme: None,
            log_open: false,
            window: None,
            side_width: None,
            log_height: None,
            explorer: ExplorerSettings::default(),
            look: None,
            report: None,
            rclone_later: None,
        }
    }
}

/// `remote: None` heisst lokal oder UNC.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Endpoint {
    pub remote: Option<u32>,
    pub path: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum FlagValue {
    Bool(bool),
    Text(String),
    List(Vec<String>),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Remote {
    pub id: u32,
    pub name: String,
    pub backend: String,
    pub fields: BTreeMap<String, String>,
    pub secrets: BTreeMap<String, Sealed>,
    pub host_key: Option<String>,
}

/// Die handgemachten Formularfelder (max-delete, exclude, include, max-depth,
/// transfers, checkers, timeout, contimeout, bwlimit, no-traverse, fast-list)
/// sind ganz normale Eintraege in `flags`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: u32,
    pub name: String,
    pub source: Endpoint,
    pub target: Endpoint,
    pub mode: Mode,
    pub flags: BTreeMap<String, FlagValue>,
    pub secret_flags: BTreeMap<String, Sealed>,
    pub approved: Option<String>,
    /// Gruppe (Id aus `Config.groups`); `None` heisst ohne Gruppe.
    #[serde(default)]
    pub group: Option<u32>,
    /// Zeitplan; gehoert nicht zum Fingerabdruck.
    #[serde(default)]
    pub schedule: Option<Schedule>,
    /// Windows-Systemordner in der Wurzel auslassen (System Volume Information, Papierkorb).
    /// Fehlt in alten Konfigurationen: aus, damit sich nichts aendert.
    #[serde(default)]
    pub skip_system: bool,
    /// Aus: kein Start, kein Probelauf, geplante Laeufe werden uebersprungen. Gehoert nicht
    /// zum Fingerabdruck, die Freigabe bleibt.
    #[serde(default = "yes")]
    pub enabled: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ScheduleKind {
    Daily,
    Weekly,
    Interval,
    Boot,
    Logon,
}

/// Zeitplan eines Jobs. `host` ist `<COMPUTERNAME>\<SID>` des Kontos, das ihn gespeichert hat;
/// nur dort gibt es eine Aufgabe. `weekdays`: 1 = Montag .. 7 = Sonntag.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    pub enabled: bool,
    pub kind: ScheduleKind,
    #[serde(default)]
    pub time: String,
    #[serde(default)]
    pub weekdays: Vec<u8>,
    #[serde(default)]
    pub every_minutes: u32,
    #[serde(default)]
    pub unattended: bool,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub host_label: String,
}

/// Tresor-Schluessel eines Windows-Kontos, per DPAPI versiegelt (base64).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MachineKey {
    pub blob: String,
}

/// Schluessel je Konto, Schluessel der Map wie `Schedule.host`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleState {
    #[serde(default)]
    pub keys: BTreeMap<String, MachineKey>,
}

/// Job-Gruppe. `collapsed` merkt sich, ob sie in der Liste zugeklappt ist.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: u32,
    pub name: String,
    #[serde(default)]
    pub collapsed: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VaultHeader {
    pub salt: String,
    pub m_cost: u32,
    pub t_cost: u32,
    pub p_cost: u32,
    pub check: Sealed,
    pub fp_key: Sealed,
}

pub use crate::edition::UPDATE_URL as DEFAULT_UPDATE_URL;

/// Update-Einstellungen. `auto: None` heisst Werkseinstellung (an, bei der System-MSI aus);
/// leerer `user` heisst: `pass` ist ein Token. `pass` liegt im Tresor versiegelt.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct UpdateSettings {
    pub auto: Option<bool>,
    pub days: u32,
    pub beta: bool,
    pub url: String,
    pub user: String,
    pub pass: Option<Sealed>,
    /// letzte Pruefung, Unix-Sekunden
    pub last: i64,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        UpdateSettings {
            auto: None,
            days: 7,
            beta: false,
            url: DEFAULT_UPDATE_URL.to_string(),
            user: String::new(),
            pass: None,
            last: 0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub version: u32,
    pub settings: Settings,
    pub vault: Option<VaultHeader>,
    pub remotes: Vec<Remote>,
    pub jobs: Vec<Job>,
    pub next_id: u32,
    /// fehlt in Konfigurationen von 0.1.1
    #[serde(default)]
    pub update: UpdateSettings,
    #[serde(default)]
    pub groups: Vec<Group>,
    #[serde(default)]
    pub schedule: ScheduleState,
}

impl Config {
    /// Haengt der Tresor an einem Master-Passwort? Ohne liegt sein Schluessel beim Windows-Konto.
    pub fn has_password(&self) -> bool {
        self.vault.as_ref().is_some_and(|v| !v.salt.is_empty())
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            version: 1,
            settings: Settings::default(),
            vault: None,
            remotes: Vec::new(),
            jobs: Vec::new(),
            next_id: 1,
            update: UpdateSettings::default(),
            groups: Vec::new(),
            schedule: ScheduleState::default(),
        }
    }
}

impl Config {
    /// Werte in erlaubte Grenzen bringen (von Hand editierte Datei).
    pub fn normalize(&mut self) {
        self.update.days = self.update.days.clamp(1, 365);
    }

    /// Vergibt die naechste freie Id (gemeinsam fuer Remotes und Jobs).
    pub fn next_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_config_without_update_loads_with_defaults() {
        let json = r#"{"version":1,"settings":{"view":"list","lang":null,"theme":null,"logOpen":false,"window":null},"vault":null,"remotes":[],"jobs":[],"nextId":1}"#;
        let cfg: Config = serde_json::from_str(json).unwrap();
        assert_eq!(cfg.update, UpdateSettings::default());
        assert_eq!(cfg.update.days, 7);
        assert_eq!(cfg.update.url, DEFAULT_UPDATE_URL);
        assert_eq!(cfg.update.auto, None);
        assert!(!cfg.update.beta);
        assert_eq!(cfg.update.pass, None);
    }

    #[test]
    fn old_config_without_groups_loads() {
        let json = r#"{"version":1,"settings":{"view":"list","lang":null,"theme":null,"logOpen":false,"window":null},"vault":null,"remotes":[],"jobs":[{"id":2,"name":"J","source":{"remote":null,"path":"a"},"target":{"remote":null,"path":"b"},"mode":"sync","flags":{},"secretFlags":{},"approved":null}],"nextId":3}"#;
        let cfg: Config = serde_json::from_str(json).unwrap();
        assert!(cfg.groups.is_empty());
        assert_eq!(cfg.jobs[0].group, None);
        assert!(cfg.jobs[0].enabled, "alte Jobs bleiben aktiv");
    }

    #[test]
    fn days_are_clamped_on_normalize() {
        let mut cfg = Config::default();
        cfg.update.days = 0;
        cfg.normalize();
        assert_eq!(cfg.update.days, 1);
        cfg.update.days = 9999;
        cfg.normalize();
        assert_eq!(cfg.update.days, 365);
    }

    #[test]
    fn flag_value_is_untagged() {
        assert_eq!(
            serde_json::to_string(&FlagValue::Bool(true)).unwrap(),
            "true"
        );
        assert_eq!(
            serde_json::to_string(&FlagValue::Text("5".into())).unwrap(),
            "\"5\""
        );
        assert_eq!(
            serde_json::from_str::<FlagValue>("[\"a\",\"b\"]").unwrap(),
            FlagValue::List(vec!["a".into(), "b".into()])
        );
    }

    #[test]
    fn next_id_counts_up() {
        let mut c = Config::default();
        assert_eq!(c.next_id(), 1);
        assert_eq!(c.next_id(), 2);
        assert_eq!(c.next_id, 3);
    }

    #[test]
    fn camel_case_and_lowercase_enums() {
        let s = Settings {
            log_open: true,
            theme: Some(Theme::Dark),
            side_width: Some(380),
            ..Settings::default()
        };
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["logOpen"], true);
        assert_eq!(v["sideWidth"], 380);
        assert!(v["logHeight"].is_null());
        assert_eq!(v["theme"], "dark");
        assert_eq!(v["view"], "list");
    }
}
