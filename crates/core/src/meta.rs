//! rclone-Optionen und Backend-Definitionen, direkt aus rclone gelesen.
//! Die Abbildung der rclone-Typen steht in docs/notizen/meta.md.

use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::command::base_env;
use crate::error::{CoreError, Result};
use crate::paths::AppPaths;
use crate::process::CREATE_NO_WINDOW;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OptionKind {
    Bool,
    Int,
    Float,
    Size,
    Duration,
    Text,
    List,
    Choice,
    Tristate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub value: String,
    pub help: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionDef {
    /// Flag-Name ohne "--", z.B. "max-delete". Bei Backend-Optionen der
    /// Config-Schluessel von rclone (mit Unterstrich, z.B. "key_file_pass").
    pub name: String,
    pub group: String,
    pub help: String,
    pub kind: OptionKind,
    pub default: String,
    pub advanced: bool,
    pub secret: bool,
    /// Rohwert von rclone (`IsPassword`): rclone erwartet den Wert verschleiert.
    pub is_password: bool,
    /// Rohwert von rclone (`Sensitive`), nicht gleichbedeutend mit `secret`.
    pub sensitive: bool,
    pub choices: Vec<Choice>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendDef {
    pub name: String,
    pub description: String,
    pub oauth: bool,
    pub options: Vec<OptionDef>,
}

/// Abschnitte von options/info, die fuer Kopier- und Sync-Jobs gelten.
/// Alles andere (serve, mount, vfs, rc, ...) ist fuer Jobs ohne Belang.
const JOB_SECTIONS: [&str; 3] = ["main", "filter", "log"];

/// Von der App selbst verwaltete Flags, die Nutzer nicht setzen duerfen.
pub fn is_blocked(flag: &str) -> bool {
    let flag = flag.trim_start_matches('-');
    const EXACT: &[&str] = &[
        "config",
        "dry-run",
        "interactive",
        "progress",
        "progress-terminal-title",
        "cache-dir",
        "verbose",
        "quiet",
        "use-json-log",
        "stats",
        // Schreibt Inhalte (auch Header mit Zugangsdaten) ins Log.
        "dump",
        // Report-Flags von sync/copy: schreiben Dateien ausserhalb des App-Ordners.
        "combined",
        "differ",
        "missing-on-src",
        "missing-on-dst",
        "match",
        "error",
    ];
    EXACT.contains(&flag)
        || flag.starts_with("log-")
        || flag.starts_with("stats-")
        || flag == "rc"
        || flag.starts_with("rc-")
}

/// Liest die Version aus der Ausgabe von `rclone version`.
pub fn parse_version(output: &str) -> Option<String> {
    let first = output.lines().next()?.trim();
    let v = first.strip_prefix("rclone v")?.trim();
    if v.is_empty() {
        None
    } else {
        Some(v.to_string())
    }
}

/// rclone mit derselben minimalen Umgebung wie jeder Lauf (`base_env`); TEMP zeigt
/// in den Cache-Ordner neben der exe, nichts geht nach %TEMP%.
fn run_rclone(rclone: &Path, args: &[&str]) -> Result<String> {
    if !rclone.is_file() {
        return Err(CoreError::new("rclone.missing").arg("path", rclone.display()));
    }
    let temp = rclone.parent().unwrap_or(Path::new(".")).join("cache");
    let out = Command::new(rclone)
        .args(args)
        .env_clear()
        .envs(base_env(&temp))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| CoreError::new("rclone.run_failed").arg("detail", e))?;
    if !out.status.success() {
        return Err(CoreError::new("rclone.run_failed")
            .arg("detail", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Groesse und Aenderungszeit der exe: wird rclone.exe ersetzt, gilt die gemerkte Version nicht mehr.
type Stamp = (u64, Option<SystemTime>);

/// Je rclone-Pfad die zuletzt erfragte Version, einmal je Prozess.
fn versions() -> &'static Mutex<HashMap<PathBuf, (Stamp, String)>> {
    static VERSIONS: OnceLock<Mutex<HashMap<PathBuf, (Stamp, String)>>> = OnceLock::new();
    VERSIONS.get_or_init(Mutex::default)
}

fn stamp(rclone: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(rclone).ok()?;
    Some((meta.len(), meta.modified().ok()))
}

/// Version von rclone. Gefragt wird einmal je Prozess und exe, danach aus dem Speicher.
pub fn rclone_version(rclone: &Path) -> Result<String> {
    let stamp = stamp(rclone);
    if let Some(st) = stamp {
        let known = versions().lock().unwrap_or_else(|p| p.into_inner());
        if let Some((s, v)) = known.get(rclone) {
            if *s == st {
                return Ok(v.clone());
            }
        }
    }
    let out = run_rclone(rclone, &["version"])?;
    let version = parse_version(&out)
        .ok_or_else(|| CoreError::new("rclone.bad_version").arg("path", rclone.display()))?;
    if let Some(st) = stamp {
        versions()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(rclone.to_path_buf(), (st, version.clone()));
    }
    Ok(version)
}

fn bad_json(what: &str, e: impl ToString) -> CoreError {
    CoreError::new("meta.bad_json")
        .arg("what", what)
        .arg("detail", e)
}

fn text(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn flag(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn choices_of(v: &Value) -> Vec<Choice> {
    v.get("Examples")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|e| Choice {
                    value: text(e, "Value"),
                    help: text(e, "Help"),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn kind_of(v: &Value, has_choices: bool) -> OptionKind {
    let ty = text(v, "Type");
    match ty.as_str() {
        "bool" => return OptionKind::Bool,
        "Tristate" => return OptionKind::Tristate,
        _ => {}
    }
    if has_choices && flag(v, "Exclusive") {
        return OptionKind::Choice;
    }
    match ty.as_str() {
        "int" | "int8" | "int16" | "int32" | "int64" | "uint" | "uint8" | "uint16" | "uint32"
        | "uint64" => OptionKind::Int,
        "float32" | "float64" => OptionKind::Float,
        "SizeSuffix" => OptionKind::Size,
        "Duration" => OptionKind::Duration,
        "stringArray" | "CommaSepList" | "SpaceSepList" => OptionKind::List,
        _ => OptionKind::Text,
    }
}

/// Geheim ist ein Passwort oder ein als sensibel markiertes Feld, dessen Name
/// nach Geheimnis klingt. Hosts, Benutzer und IDs sind sensibel, aber nicht geheim.
fn is_secret(v: &Value, name: &str) -> bool {
    if flag(v, "IsPassword") {
        return true;
    }
    let n = name.to_lowercase();
    const HINTS: [&str; 8] = [
        "secret",
        "token",
        "pass",
        "key",
        "sas",
        "credential",
        "private",
        "cookie",
    ];
    flag(v, "Sensitive") && HINTS.iter().any(|h| n.contains(h)) && !n.ends_with("_id")
}

fn option_def(v: &Value, name: String, group: String) -> OptionDef {
    let choices = choices_of(v);
    let secret = is_secret(v, &name);
    OptionDef {
        name,
        group,
        help: text(v, "Help"),
        kind: kind_of(v, !choices.is_empty()),
        default: text(v, "DefaultStr"),
        advanced: flag(v, "Advanced"),
        secret,
        is_password: flag(v, "IsPassword"),
        sensitive: flag(v, "Sensitive"),
        choices,
    }
}

/// Parst die Ausgabe von `rclone rc --loopback options/info`.
/// Gesperrte Flags sind noch enthalten, `global_options` filtert sie.
pub fn parse_options_info(json: &str) -> Result<Vec<OptionDef>> {
    let root: Value = serde_json::from_str(json).map_err(|e| bad_json("options", e))?;
    let sections = root
        .as_object()
        .ok_or_else(|| bad_json("options", "kein Objekt"))?;
    let mut out = Vec::new();
    for section in JOB_SECTIONS {
        let Some(list) = sections.get(section).and_then(Value::as_array) else {
            continue;
        };
        for v in list {
            let raw = text(v, "Name");
            if raw.is_empty() {
                continue;
            }
            let groups = text(v, "Groups");
            let group = groups
                .split(',')
                .next()
                .map(str::trim)
                .filter(|g| !g.is_empty())
                .unwrap_or(section)
                .to_string();
            out.push(option_def(v, raw.replace('_', "-"), group));
        }
    }
    Ok(out)
}

/// Parst die Ausgabe von `rclone config providers`.
pub fn parse_providers(json: &str) -> Result<Vec<BackendDef>> {
    let root: Value = serde_json::from_str(json).map_err(|e| bad_json("providers", e))?;
    let list = root
        .as_array()
        .ok_or_else(|| bad_json("providers", "keine Liste"))?;
    let mut out = Vec::new();
    for b in list {
        let options: Vec<OptionDef> = b
            .get("Options")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|o| option_def(o, text(o, "Name"), text(o, "Provider")))
                    .collect()
            })
            .unwrap_or_default();
        let has = |n: &str| options.iter().any(|o| o.name == n);
        let oauth = has("token") && has("client_id");
        out.push(BackendDef {
            name: text(b, "Name"),
            description: text(b, "Description"),
            oauth,
            options,
        });
    }
    Ok(out)
}

/// Liest die Cache-Datei der aktuellen rclone-Version. Sie gilt nur, wenn der
/// Parser sie annimmt und etwas herauskommt; sonst wird neu geholt und gecached.
fn cached_or_run<T>(
    paths: &AppPaths,
    suffix: &str,
    args: &[&str],
    parse: fn(&str) -> Result<Vec<T>>,
) -> Result<Vec<T>> {
    let version = rclone_version(&paths.rclone)?;
    let file = paths.cache.join(format!("rclone-{version}-{suffix}.json"));
    if let Ok(s) = std::fs::read_to_string(&file) {
        if let Ok(v) = parse(&s) {
            if !v.is_empty() {
                return Ok(v);
            }
        }
    }
    let raw = run_rclone(&paths.rclone, args)?;
    let parsed = parse(&raw)?;
    // Der Cache ist nur Beschleunigung: Schreibfehler sind nicht fatal.
    if std::fs::create_dir_all(&paths.cache).is_ok() {
        let _ = std::fs::write(&file, &raw);
    }
    Ok(parsed)
}

/// Flags der Befehle sync und copy, die `options/info` nicht kennt (dort stehen nur
/// globale Optionen). Bewusst nur diese: die Report-Flags sperrt `is_blocked`.
pub fn command_options() -> Vec<OptionDef> {
    vec![OptionDef {
        name: "create-empty-src-dirs".into(),
        group: "Sync".into(),
        help: "Create empty source dirs on destination after sync".into(),
        kind: OptionKind::Bool,
        default: "false".into(),
        advanced: false,
        secret: false,
        is_password: false,
        sensitive: false,
        choices: Vec::new(),
    }]
}

pub fn global_options(paths: &AppPaths) -> Result<Vec<OptionDef>> {
    let mut all = cached_or_run(
        paths,
        "options",
        &["--config", "", "rc", "--loopback", "options/info"],
        parse_options_info,
    )?;
    for extra in command_options() {
        if !all.iter().any(|o| o.name == extra.name) {
            all.push(extra);
        }
    }
    Ok(all.into_iter().filter(|o| !is_blocked(&o.name)).collect())
}

pub fn backends(paths: &AppPaths) -> Result<Vec<BackendDef>> {
    cached_or_run(
        paths,
        "backends",
        &["--config", "", "config", "providers"],
        parse_providers,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::test_dir;

    const OPTIONS: &str = include_str!("../tests/fixtures/options-info.json");
    const PROVIDERS: &str = include_str!("../tests/fixtures/providers.json");
    const VERSION: &str = include_str!("../tests/fixtures/version.txt");

    fn opts() -> Vec<OptionDef> {
        parse_options_info(OPTIONS).unwrap()
    }

    fn find<'a>(o: &'a [OptionDef], n: &str) -> &'a OptionDef {
        o.iter()
            .find(|x| x.name == n)
            .unwrap_or_else(|| panic!("{n} fehlt"))
    }

    #[test]
    fn parses_transfers_as_int_in_group() {
        let o = opts();
        let t = find(&o, "transfers");
        assert_eq!(t.kind, OptionKind::Int);
        assert_eq!(t.default, "4");
        assert!(!t.group.is_empty());
    }

    #[test]
    fn parses_bwlimit_and_max_delete() {
        let o = opts();
        find(&o, "bwlimit");
        assert_eq!(find(&o, "max-delete").kind, OptionKind::Int);
    }

    #[test]
    fn exclude_is_list() {
        assert_eq!(find(&opts(), "exclude").kind, OptionKind::List);
    }

    #[test]
    fn blocked_flags_are_filtered() {
        // Der Filter von global_options ist dasselbe Praedikat wie is_blocked.
        let filtered: Vec<OptionDef> = opts()
            .into_iter()
            .filter(|o| !is_blocked(&o.name))
            .collect();
        for f in [
            "config",
            "dry-run",
            "log-file",
            "log-level",
            "stats",
            "stats-one-line",
            "use-json-log",
            "rc",
            "rc-addr",
            "cache-dir",
            "progress",
            "verbose",
            "quiet",
            "interactive",
        ] {
            assert!(is_blocked(f), "{f} muss gesperrt sein");
            assert!(!filtered.iter().any(|o| o.name == f), "{f} noch in Liste");
        }
        assert!(!is_blocked("transfers"));
        assert!(!is_blocked("rclone-like"));
        assert!(filtered.iter().any(|o| o.name == "transfers"));
        // Gegenprobe: ungefiltert sind sie vorhanden.
        assert!(opts().iter().any(|o| o.name == "log-level"));
    }

    #[test]
    fn dump_and_report_flags_are_blocked() {
        for f in [
            "dump",
            "--dump",
            "combined",
            "differ",
            "missing-on-src",
            "missing-on-dst",
            "match",
            "error",
        ] {
            assert!(is_blocked(f), "{f} muss gesperrt sein");
        }
        assert!(!is_blocked("max-delete"));
        assert!(!is_blocked("create-empty-src-dirs"));
        assert!(!is_blocked("ignore-errors"));
    }

    #[test]
    fn global_options_add_sync_flags_and_drop_dump() {
        let (_dir, paths) = fake_root("kein json");
        std::fs::write(paths.cache.join("rclone-1.76.0-options.json"), OPTIONS).unwrap();
        let o = global_options(&paths).unwrap();
        let ce = find(&o, "create-empty-src-dirs");
        assert_eq!(ce.kind, OptionKind::Bool);
        assert_eq!(ce.group, "Sync");
        assert_eq!(ce.default, "false");
        assert!(!ce.secret);
        assert_eq!(o.iter().filter(|x| x.name == ce.name).count(), 1);
        assert!(opts().iter().any(|x| x.name == "dump"));
        assert!(!o.iter().any(|x| x.name == "dump"));
    }

    #[test]
    fn choice_options_carry_their_values() {
        let o = opts();
        let c = find(&o, "cutoff-mode");
        assert_eq!(c.kind, OptionKind::Choice);
        assert_eq!(c.choices.len(), 3);
    }

    #[test]
    fn providers_contain_sftp_smb_webdav_onedrive() {
        let p = parse_providers(PROVIDERS).unwrap();
        let get = |n: &str| {
            p.iter()
                .find(|b| b.name == n)
                .unwrap_or_else(|| panic!("{n}"))
        };
        let sftp = get("sftp");
        let host = sftp.options.iter().find(|o| o.name == "host").unwrap();
        assert!(!host.advanced);
        let pass = sftp.options.iter().find(|o| o.name == "pass").unwrap();
        assert!(pass.secret);
        assert!(!sftp.oauth);
        assert!(get("onedrive").oauth);
        get("smb");
        get("webdav");
    }

    #[test]
    fn secret_follows_name_rule_not_raw_sensitive() {
        let p = parse_providers(PROVIDERS).unwrap();
        let opt = |b: &str, o: &str| {
            p.iter()
                .find(|x| x.name == b)
                .and_then(|x| x.options.iter().find(|y| y.name == o))
                .unwrap_or_else(|| panic!("{b}.{o}"))
                .clone()
        };
        for (b, o, secret, sensitive) in [
            ("sftp", "host", false, true),
            ("sftp", "user", false, true),
            ("sftp", "pass", true, false),
            ("sftp", "key_pem", true, true),
            ("onedrive", "client_id", false, true),
            ("onedrive", "token", true, true),
            ("s3", "secret_access_key", true, true),
            ("s3", "access_key_id", false, true),
        ] {
            let d = opt(b, o);
            assert_eq!(d.secret, secret, "{b}.{o} secret");
            if sensitive {
                assert!(d.sensitive, "{b}.{o} sensitive");
            }
        }
    }

    #[test]
    fn is_password_is_raw_rclone_flag() {
        let p = parse_providers(PROVIDERS).unwrap();
        let sftp = p.iter().find(|b| b.name == "sftp").unwrap();
        let get = |n: &str| sftp.options.iter().find(|o| o.name == n).unwrap();
        assert!(get("pass").is_password);
        assert!(!get("key_pem").is_password);
        assert!(get("key_pem").secret);
    }

    #[test]
    fn rclone_version_from_fake_output() {
        assert_eq!(parse_version(VERSION).as_deref(), Some("1.76.0"));
        assert_eq!(parse_version("garbage"), None);
    }

    #[test]
    fn missing_rclone_reports_path() {
        let dir = test_dir();
        let p = dir.path().join("nicht-da.exe");
        let e = rclone_version(&p).unwrap_err();
        assert_eq!(e.key, "rclone.missing");
        assert_eq!(e.args.get("path").unwrap(), &p.display().to_string());
    }

    /// App-Ordner mit dem Fake als `rclone.exe` und dessen Skript daneben.
    fn fake_root(stdout: &str) -> (tempfile::TempDir, AppPaths) {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        std::fs::copy(crate::testutil::fake_rclone(), &paths.rclone).unwrap();
        let script = serde_json::json!({"version": "1.76.0", "stdout": stdout});
        std::fs::write(dir.path().join("fake-rclone.json"), script.to_string()).unwrap();
        std::fs::create_dir_all(&paths.cache).unwrap();
        (dir, paths)
    }

    #[test]
    fn cache_is_keyed_by_version() {
        let (_dir, paths) = fake_root(OPTIONS);
        assert_eq!(rclone_version(&paths.rclone).unwrap(), "1.76.0");
        // Gueltiger Cache einer fremden Version darf nicht benutzt werden.
        let old = r#"{"main":[{"Name":"nur_alt","Type":"bool"}]}"#;
        std::fs::write(paths.cache.join("rclone-0.0.1-options.json"), old).unwrap();
        let o = global_options(&paths).unwrap();
        assert!(o.iter().any(|x| x.name == "transfers"));
        assert!(!o.iter().any(|x| x.name == "nur-alt"));
        let cached =
            std::fs::read_to_string(paths.cache.join("rclone-1.76.0-options.json")).unwrap();
        assert_eq!(cached, OPTIONS);
    }

    #[test]
    fn unusable_cache_is_fetched_again() {
        let (_dir, paths) = fake_root(OPTIONS);
        let file = paths.cache.join("rclone-1.76.0-options.json");
        std::fs::write(&file, "{}").unwrap();
        assert!(find(&global_options(&paths).unwrap(), "transfers").kind == OptionKind::Int);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), OPTIONS);

        let (_dir, paths) = fake_root(PROVIDERS);
        let file = paths.cache.join("rclone-1.76.0-backends.json");
        std::fs::write(&file, "{}").unwrap();
        assert!(backends(&paths).unwrap().iter().any(|b| b.name == "sftp"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), PROVIDERS);
    }

    #[test]
    fn version_is_asked_once_and_with_minimal_env() {
        let (dir, paths) = fake_root("kein json");
        let record = dir.path().join("record.json");
        let script = serde_json::json!({
            "version": "1.76.0",
            "stdout": "kein json",
            "record": record.display().to_string(),
        });
        std::fs::write(dir.path().join("fake-rclone.json"), script.to_string()).unwrap();
        std::fs::write(paths.cache.join("rclone-1.76.0-backends.json"), PROVIDERS).unwrap();
        std::fs::write(paths.cache.join("rclone-1.76.0-options.json"), OPTIONS).unwrap();

        assert!(!backends(&paths).unwrap().is_empty());
        let rec: Value = serde_json::from_str(&std::fs::read_to_string(&record).unwrap()).unwrap();
        assert_eq!(rec["args"], serde_json::json!(["version"]));
        let allowed = ["PATH", "SYSTEMROOT", "USERPROFILE", "TEMP", "TMP"];
        for k in rec["env"].as_object().unwrap().keys() {
            assert!(
                allowed.contains(&k.to_uppercase().as_str()),
                "unerwartet: {k}"
            );
        }

        // Zweiter Aufruf: kein rclone-Start mehr, weder fuer version noch fuer Daten.
        std::fs::remove_file(&record).unwrap();
        assert!(!backends(&paths).unwrap().is_empty());
        assert!(!global_options(&paths).unwrap().is_empty());
        assert_eq!(rclone_version(&paths.rclone).unwrap(), "1.76.0");
        assert!(!record.exists(), "rclone wurde noch einmal gestartet");
    }

    #[test]
    fn valid_cache_is_used_without_running_rclone_for_data() {
        // Der Fake liefert Unsinn als Daten: kommt das Ergebnis trotzdem, stammt es aus dem Cache.
        let (_dir, paths) = fake_root("kein json");
        std::fs::write(paths.cache.join("rclone-1.76.0-options.json"), OPTIONS).unwrap();
        assert!(global_options(&paths)
            .unwrap()
            .iter()
            .any(|x| x.name == "transfers"));
    }
}
