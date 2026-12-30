//! rclone-Aufruf, Umgebung und Fingerabdruck eines Jobs.
//! Geheimnisse gehen nie als Argument an rclone, sondern nur ueber die Umgebung
//! (oder bei OAuth-Remotes ueber eine Lauf-Config).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::{CoreError, Result};
use crate::meta::{BackendDef, OptionDef};
use crate::model::{Endpoint, FlagValue, Job, Mode, Remote};
use crate::paths::AppPaths;
use crate::vault::Vault;

/// Name des Remotes in rclone: immer `R<id>`, nie der Anzeigename.
pub fn remote_name(id: u32) -> String {
    format!("R{id}")
}

pub fn endpoint_arg(e: &Endpoint) -> String {
    match e.remote {
        Some(id) => format!("{}:{}", remote_name(id), e.path),
        None => e.path.clone(),
    }
}

/// Je Wert genau ein argv-Eintrag `--name=wert`: so nimmt pflag auch Bool- und
/// Tristate-Werte an, und ein Wert mit "-" vorn wird nicht zum eigenen Flag.
pub fn flag_args(flags: &BTreeMap<String, FlagValue>) -> Vec<String> {
    let mut out = Vec::new();
    for (name, value) in flags {
        match value {
            FlagValue::Bool(true) => out.push(format!("--{name}")),
            FlagValue::Bool(false) => out.push(format!("--{name}=false")),
            FlagValue::Text(t) => out.push(format!("--{name}={t}")),
            FlagValue::List(items) => {
                out.extend(items.iter().map(|item| format!("--{name}={item}")));
            }
        }
    }
    out
}

pub struct RunCtx<'a> {
    pub paths: &'a AppPaths,
    pub run_dir: PathBuf,
    pub dry_run: bool,
    /// Verschleiert einen Klartext wie `rclone obscure -`.
    pub obscure: &'a dyn Fn(&str) -> Result<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct RunPlan {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub config_file: Option<PathBuf>,
    pub oauth_remotes: Vec<u32>,
    /// Kommandozeile fuer die Anzeige, ohne Geheimnisse.
    pub display: String,
    /// Lauf-Ordner aus `RunCtx`; der Runner loescht ihn nach dem Lauf.
    pub run_dir: PathBuf,
    /// Lokales Ziel: nach dem Lauf Ordnersymbole (kopierte desktop.ini) wirksam machen.
    pub icon_root: Option<PathBuf>,
}

/// Umgebungswerte koennen Geheimnisse sein: Debug zeigt nur die Namen.
impl std::fmt::Debug for RunPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let env: Vec<String> = self.env.iter().map(|(k, _)| format!("{k}=***")).collect();
        f.debug_struct("RunPlan")
            .field("program", &self.program)
            .field("args", &self.args)
            .field("env", &env)
            .field("config_file", &self.config_file)
            .field("oauth_remotes", &self.oauth_remotes)
            .field("display", &self.display)
            .field("run_dir", &self.run_dir)
            .finish()
    }
}

/// Aus den beteiligten Remotes abgeleitet: Umgebung und gegebenenfalls Lauf-Config.
struct Prepared {
    env: Vec<(String, String)>,
    config_file: Option<PathBuf>,
    oauth_remotes: Vec<u32>,
}

impl Prepared {
    /// Wert fuer `--config`: leer oder Pfad der Lauf-Config.
    fn config_value(&self) -> String {
        self.config_file
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    }
}

fn io_err(what: &str, path: &std::path::Path, e: std::io::Error) -> CoreError {
    CoreError::new("command.write_failed")
        .arg("what", what)
        .arg("path", path.display())
        .arg("detail", e)
}

fn backend_of<'a>(remote: &Remote, backends: &'a [BackendDef]) -> Result<&'a BackendDef> {
    backends
        .iter()
        .find(|b| b.name == remote.backend)
        .ok_or_else(|| CoreError::new("backend.unknown").arg("backend", &remote.backend))
}

/// Nur Passwoerter (rclone `IsPassword`) gehen verschleiert, alles andere im Klartext.
fn secret_value(
    name: &str,
    plain: String,
    def: Option<&OptionDef>,
    ctx: &RunCtx,
) -> Result<String> {
    if def.is_some_and(|d| d.is_password) {
        return (ctx.obscure)(&plain);
    }
    if name == "key_pem" {
        // Umgebungsvariablen vertragen keine Zeilenumbrueche: rclone liest \n.
        return Ok(plain.replace('\r', "").replace('\n', "\\n"));
    }
    Ok(plain)
}

/// Alle Felder eines Remotes in rclone-Schreibweise (Schluessel wie in der Config).
fn remote_values(
    remote: &Remote,
    backend: &BackendDef,
    vault: &Vault,
    ctx: &RunCtx,
) -> Result<BTreeMap<String, String>> {
    let mut values = remote.fields.clone();
    for (name, sealed) in &remote.secrets {
        let plain = vault.open(sealed)?;
        let def = backend.options.iter().find(|o| &o.name == name);
        values.insert(name.clone(), secret_value(name, plain, def, ctx)?);
    }
    if let Some(line) = &remote.host_key {
        let file = ctx.run_dir.join(format!("known_hosts_{}", remote.id));
        let mut text = line.trim_end().to_string();
        text.push('\n');
        std::fs::write(&file, text).map_err(|e| io_err("known_hosts", &file, e))?;
        values.insert("known_hosts_file".into(), file.display().to_string());
        // Go-knownhosts prueft nur den Key-Typ, den der Server zuerst anbietet:
        // rclone muss den Typ der gespeicherten Zeile verlangen (Feld 2: `host keytype base64`).
        if let Some(kind) = line.split_whitespace().nth(1) {
            values.insert("host_key_algorithms".into(), host_key_algorithms(kind));
        }
    }
    Ok(values)
}

/// Ein RSA-Schluessel steht in known_hosts als `ssh-rsa`, signiert aber mit
/// rsa-sha2-512/256; allein `ssh-rsa` (SHA-1) lehnen aktuelle Server ab.
fn host_key_algorithms(kind: &str) -> String {
    match kind {
        "ssh-rsa" => "rsa-sha2-512 rsa-sha2-256 ssh-rsa".into(),
        other => other.into(),
    }
}

/// Einzeiliger Wert fuer die INI: mehrzeiliges JSON wird kompakt, anderes Mehrzeiliges abgelehnt.
fn conf_value(field: &str, v: &str) -> Result<String> {
    if !v.contains(['\r', '\n']) {
        return Ok(v.to_string());
    }
    match serde_json::from_str::<serde_json::Value>(v) {
        Ok(json) => Ok(json.to_string()),
        Err(_) => Err(CoreError::new("command.multiline_value").arg("field", field)),
    }
}

/// Minimale Umgebung fuer rclone: PATH, SYSTEMROOT, USERPROFILE, TEMP und TMP im Lauf-Ordner.
pub fn base_env(run_dir: &std::path::Path) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = Vec::new();
    for key in ["PATH", "SYSTEMROOT", "USERPROFILE"] {
        if let Some(v) = std::env::var_os(key) {
            env.push((key.to_string(), v.to_string_lossy().into_owned()));
        }
    }
    let tmp = run_dir.display().to_string();
    env.push(("TEMP".into(), tmp.clone()));
    env.push(("TMP".into(), tmp));
    env
}

fn prepare(
    used: &[&Remote],
    backends: &[BackendDef],
    vault: &Vault,
    ctx: &RunCtx,
) -> Result<Prepared> {
    std::fs::create_dir_all(&ctx.run_dir).map_err(|e| io_err("run_dir", &ctx.run_dir, e))?;

    let mut env = base_env(&ctx.run_dir);

    let mut conf = String::new();
    let mut oauth_remotes = Vec::new();
    for remote in used {
        let backend = backend_of(remote, backends)?;
        let name = remote_name(remote.id);
        let values = remote_values(remote, backend, vault, ctx)?;
        if backend.oauth {
            oauth_remotes.push(remote.id);
            conf.push_str(&format!("[{name}]\ntype = {}\n", remote.backend));
            for (k, v) in &values {
                conf.push_str(&format!("{k} = {}\n", conf_value(k, v)?));
            }
            conf.push('\n');
        } else {
            env.push((format!("RCLONE_CONFIG_{name}_TYPE"), remote.backend.clone()));
            for (k, v) in values {
                env.push((format!("RCLONE_CONFIG_{name}_{}", k.to_uppercase()), v));
            }
        }
    }

    let config_file = if conf.is_empty() {
        None
    } else {
        let file = ctx.run_dir.join("rclone.conf");
        std::fs::write(&file, conf).map_err(|e| io_err("rclone.conf", &file, e))?;
        Some(file)
    };
    Ok(Prepared {
        env,
        config_file,
        oauth_remotes,
    })
}

fn quote(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains(' ') {
        return arg.to_string();
    }
    // `--name=wert mit leerzeichen` liest sich besser mit Anfuehrungszeichen nur um den Wert.
    if let Some((flag, value)) = arg
        .split_once('=')
        .filter(|(f, _)| f.starts_with("--") && !f.contains(' '))
    {
        return format!("{flag}=\"{value}\"");
    }
    format!("\"{arg}\"")
}

/// Anzeige der Kommandozeile: `--config` zeigt nur `""` oder den Dateinamen.
fn display_of(args: &[String]) -> String {
    let mut parts = Vec::with_capacity(args.len());
    let mut after_config = false;
    for a in args {
        if after_config {
            let shown = std::path::Path::new(a)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            parts.push(quote(&shown));
        } else {
            parts.push(quote(a));
        }
        after_config = a == "--config";
    }
    parts.join(" ")
}

fn finish(args: Vec<String>, prep: Prepared, ctx: &RunCtx) -> RunPlan {
    let display = display_of(&args);
    RunPlan {
        program: ctx.paths.rclone.clone(),
        args,
        env: prep.env,
        config_file: prep.config_file,
        oauth_remotes: prep.oauth_remotes,
        display,
        run_dir: ctx.run_dir.clone(),
        icon_root: None,
    }
}

fn cache_dir(run_dir: &Path) -> String {
    run_dir.join("cache").display().to_string()
}

/// Beteiligte Remotes von Quelle und Ziel, ohne Dopplung, in Reihenfolge.
fn used_remotes<'a>(job: &Job, remotes: &'a [Remote]) -> Result<Vec<&'a Remote>> {
    let mut out: Vec<&Remote> = Vec::new();
    for id in [job.source.remote, job.target.remote].into_iter().flatten() {
        if out.iter().any(|r| r.id == id) {
            continue;
        }
        let r = remotes
            .iter()
            .find(|r| r.id == id)
            .ok_or_else(|| CoreError::new("remote.missing").arg("id", id))?;
        out.push(r);
    }
    Ok(out)
}

fn mode_arg(mode: &Mode) -> &'static str {
    match mode {
        Mode::Sync => "sync",
        Mode::Copy => "copy",
    }
}

/// Env-Name eines Job-Flags: `max-delete` wird `RCLONE_MAX_DELETE`.
fn flag_env_name(flag: &str) -> String {
    format!("RCLONE_{}", flag.to_uppercase().replace('-', "_"))
}

/// Windows-Systemordner in der Wurzel, die selbst ein Admin nicht lesen oder datieren darf.
pub const SYSTEM_FILTERS: [&str; 3] = [
    "- /System Volume Information/**",
    "- /$RECYCLE.BIN/**",
    "- /$Recycle.Bin/**",
];

fn list_of(flags: &BTreeMap<String, FlagValue>, name: &str) -> Vec<String> {
    match flags.get(name) {
        Some(FlagValue::List(v)) => v.clone(),
        Some(FlagValue::Text(t)) if !t.is_empty() => vec![t.clone()],
        _ => Vec::new(),
    }
}

/// Filterregeln in fester Reihenfolge: Systemordner, Ausschluesse, eigene `--filter`,
/// Einschluesse und bei Einschluessen am Ende "alles andere weg". rclone mischt `--include`
/// und `--exclude` in unbestimmter Reihenfolge und laesst `--filter` dahinter; nur eine Liste
/// aus `--filter` gilt verlaesslich in dieser Reihenfolge.
fn filter_args(job: &Job) -> Vec<String> {
    let mut rules: Vec<String> = Vec::new();
    if job.skip_system {
        rules.extend(SYSTEM_FILTERS.iter().map(|r| r.to_string()));
    }
    rules.extend(list_of(&job.flags, "exclude").into_iter().map(|p| format!("- {p}")));
    rules.extend(list_of(&job.flags, "filter"));
    let includes = list_of(&job.flags, "include");
    let any_include = !includes.is_empty();
    rules.extend(includes.into_iter().map(|p| format!("+ {p}")));
    if any_include {
        rules.push("- **".into());
    }
    rules.into_iter().map(|r| format!("--filter={r}")).collect()
}

/// argv eines Transfers; `config` ist der Wert fuer `--config` (leer oder Lauf-Config).
fn transfer_args(job: &Job, config: String, run_dir: &Path, dry_run: bool) -> Vec<String> {
    let mut args = vec![
        mode_arg(&job.mode).to_string(),
        endpoint_arg(&job.source),
        endpoint_arg(&job.target),
        "--config".into(),
        config,
    ];
    let mut rest = job.flags.clone();
    for name in ["exclude", "include", "filter"] {
        rest.remove(name);
    }
    args.extend(flag_args(&rest));
    args.extend(filter_args(job));
    args.extend(
        [
            "--use-json-log",
            "--stats",
            "1s",
            "--stats-log-level",
            "NOTICE",
            "-v",
            "--cache-dir",
        ]
        .map(String::from),
    );
    args.push(cache_dir(run_dir));
    if dry_run {
        args.push("--dry-run".into());
    }
    args
}

/// Lokales Ziel eines echten Laufs: dort macht der Runner kopierte Ordnersymbole wirksam.
pub fn icon_root_for(job: &Job, dry_run: bool) -> Option<PathBuf> {
    (job.target.remote.is_none() && !dry_run).then(|| PathBuf::from(&job.target.path))
}

pub fn plan_transfer(
    job: &Job,
    remotes: &[Remote],
    backends: &[BackendDef],
    vault: &Vault,
    ctx: &RunCtx,
) -> Result<RunPlan> {
    let used = used_remotes(job, remotes)?;
    let mut prep = prepare(&used, backends, vault, ctx)?;
    // Globale Geheim-Flags sind Passwoerter: immer verschleiert.
    for (name, sealed) in &job.secret_flags {
        let plain = vault.open(sealed)?;
        prep.env.push((flag_env_name(name), (ctx.obscure)(&plain)?));
    }
    let args = transfer_args(job, prep.config_value(), &ctx.run_dir, ctx.dry_run);
    let mut plan = finish(args, prep, ctx);
    plan.icon_root = icon_root_for(job, ctx.dry_run);
    Ok(plan)
}

/// Dieselbe Anzeige wie `plan_transfer(..).display`, aber ohne etwas zu schreiben: keine
/// Lauf-Config (sie enthielte OAuth-Tokens im Klartext), keine known_hosts, kein
/// Verschleiern. `run_dir` erscheint nur in der Anzeige und wird nicht angelegt.
pub fn preview_transfer(
    job: &Job,
    remotes: &[Remote],
    backends: &[BackendDef],
    run_dir: &Path,
    dry_run: bool,
) -> Result<String> {
    let mut config = String::new();
    for remote in used_remotes(job, remotes)? {
        if backend_of(remote, backends)?.oauth {
            config = run_dir.join("rclone.conf").display().to_string();
        }
    }
    Ok(display_of(&transfer_args(job, config, run_dir, dry_run)))
}

/// Beliebiger rclone-Aufruf (`lsjson` usw.): `args` plus `--config` und `--cache-dir`.
pub fn plan_command(
    args: Vec<String>,
    used: &[&Remote],
    backends: &[BackendDef],
    vault: &Vault,
    ctx: &RunCtx,
) -> Result<RunPlan> {
    let prep = prepare(used, backends, vault, ctx)?;
    let mut all = args;
    all.push("--config".into());
    all.push(prep.config_value());
    all.push("--cache-dir".into());
    all.push(cache_dir(&ctx.run_dir));
    Ok(finish(all, prep, ctx))
}

#[derive(Serialize)]
struct FpRemote<'a> {
    backend: &'a str,
    fields: &'a BTreeMap<String, String>,
    secrets: BTreeMap<&'a str, String>,
    host_key: &'a Option<String>,
}

#[derive(Serialize)]
struct Fp<'a> {
    source: &'a Endpoint,
    target: &'a Endpoint,
    mode: &'a Mode,
    flags: &'a BTreeMap<String, FlagValue>,
    secret_flags: BTreeMap<&'a str, String>,
    remotes: BTreeMap<u32, FpRemote<'a>>,
    /// Nur wenn an: alte Fingerabdruecke (ohne Feld) bleiben gleich.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    skip_system: bool,
}

/// Fingerabdruck dessen, was ein Probelauf geprueft hat: aendert sich etwas
/// Wirksames (auch ein Geheimnis), ist die Freigabe hin. Namen nicht.
pub fn fingerprint(job: &Job, remotes: &[Remote], vault: &Vault) -> Result<String> {
    let mut secret_flags = BTreeMap::new();
    for (name, sealed) in &job.secret_flags {
        secret_flags.insert(name.as_str(), vault.open(sealed)?);
    }
    let mut parts = BTreeMap::new();
    for r in used_remotes(job, remotes)? {
        let mut secrets = BTreeMap::new();
        for (name, sealed) in &r.secrets {
            // rclone rotiert das OAuth-Token laufend: es gehoert nicht zur Freigabe.
            if name == "token" {
                continue;
            }
            secrets.insert(name.as_str(), vault.open(sealed)?);
        }
        parts.insert(
            r.id,
            FpRemote {
                backend: &r.backend,
                fields: &r.fields,
                secrets,
                host_key: &r.host_key,
            },
        );
    }
    let fp = Fp {
        source: &job.source,
        target: &job.target,
        mode: &job.mode,
        flags: &job.flags,
        secret_flags,
        remotes: parts,
        skip_system: job.skip_system,
    };
    let bytes = serde_json::to_vec(&fp).expect("Fingerabdruck serialisiert");
    Ok(vault.fp_mac(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::parse_providers;
    use crate::model::Config;
    use crate::testutil::test_dir;
    use crate::vault::change_password;

    const PROVIDERS: &str = include_str!("../tests/fixtures/providers.json");

    fn backends() -> Vec<BackendDef> {
        parse_providers(PROVIDERS).unwrap()
    }

    fn ep(remote: Option<u32>, path: &str) -> Endpoint {
        Endpoint {
            remote,
            path: path.into(),
        }
    }

    fn job(source: Endpoint, target: Endpoint) -> Job {
        Job {
            id: 1,
            name: "Test".into(),
            source,
            target,
            mode: Mode::Sync,
            flags: BTreeMap::new(),
            secret_flags: BTreeMap::new(),
            approved: None,
            group: None,
            schedule: None,
            skip_system: false,
            enabled: true,
        }
    }

    fn sftp(vault: &Vault, id: u32, pass: &str) -> Remote {
        let mut fields = BTreeMap::new();
        fields.insert("host".into(), "srv.example".into());
        fields.insert("user".into(), "anna".into());
        let mut secrets = BTreeMap::new();
        secrets.insert("pass".into(), vault.seal(pass));
        Remote {
            id,
            name: "Server".into(),
            backend: "sftp".into(),
            fields,
            secrets,
            host_key: None,
        }
    }

    fn onedrive(vault: &Vault, id: u32) -> Remote {
        let mut secrets = BTreeMap::new();
        secrets.insert(
            "token".into(),
            vault.seal(r#"{"access_token":"AT","expiry":"2026-01-01"}"#),
        );
        Remote {
            id,
            name: "OD".into(),
            backend: "onedrive".into(),
            fields: BTreeMap::new(),
            secrets,
            host_key: None,
        }
    }

    fn obscure(s: &str) -> Result<String> {
        Ok(format!("OBS({s})"))
    }

    fn ctx(paths: &AppPaths, run_dir: PathBuf, dry: bool) -> RunCtx<'_> {
        RunCtx {
            paths,
            run_dir,
            dry_run: dry,
            obscure: &obscure,
        }
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn helpers_name_endpoint_and_flags() {
        assert_eq!(remote_name(3), "R3");
        assert_eq!(endpoint_arg(&ep(Some(3), "/srv")), "R3:/srv");
        assert_eq!(endpoint_arg(&ep(None, "D:\\Daten")), "D:\\Daten");
        let mut f = BTreeMap::new();
        f.insert("a".into(), FlagValue::Bool(false));
        f.insert("b".into(), FlagValue::Bool(true));
        assert_eq!(flag_args(&f), s(&["--a=false", "--b"]));
    }

    #[test]
    fn flag_values_stay_one_argv_entry() {
        let mut f = BTreeMap::new();
        f.insert("x".into(), FlagValue::Bool(false));
        assert_eq!(flag_args(&f), s(&["--x=false"]));
        // Tristate kommt als Text.
        f.insert("x".into(), FlagValue::Text("false".into()));
        assert_eq!(flag_args(&f), s(&["--x=false"]));
        // Ein Wert mit "-" vorn darf nicht als eigenes Flag gelesen werden.
        f.insert("x".into(), FlagValue::Text("-1".into()));
        assert_eq!(flag_args(&f), s(&["--x=-1"]));
        f.insert("x".into(), FlagValue::List(s(&["- *.tmp", "+ *.jpg"])));
        assert_eq!(flag_args(&f), s(&["--x=- *.tmp", "--x=+ *.jpg"]));
    }

    #[test]
    fn display_quotes_only_the_value() {
        let args = s(&[
            "sync",
            "--bwlimit=10M",
            "--exclude=My Files/**",
            "D:\\Mein Ordner",
        ]);
        assert_eq!(
            display_of(&args),
            r#"sync --bwlimit=10M --exclude="My Files/**" "D:\Mein Ordner""#
        );
    }

    #[test]
    fn sync_args_in_spec_order() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (vault, _) = Vault::create("pw");
        let mut j = job(ep(None, "D:\\Daten"), ep(Some(3), "/srv/daten"));
        j.flags.insert(
            "exclude".into(),
            FlagValue::List(s(&["*.tmp", "Thumbs.db"])),
        );
        j.flags
            .insert("max-delete".into(), FlagValue::Text("100".into()));
        j.flags.insert("no-traverse".into(), FlagValue::Bool(true));
        let run = dir.path().join("run");
        let plan = plan_transfer(
            &j,
            &[sftp(&vault, 3, "x")],
            &backends(),
            &vault,
            &ctx(&paths, run.clone(), false),
        )
        .unwrap();
        let cache = run.join("cache").display().to_string();
        let mut expect = s(&[
            "sync",
            "D:\\Daten",
            "R3:/srv/daten",
            "--config",
            "",
            "--max-delete=100",
            "--no-traverse",
            "--filter=- *.tmp",
            "--filter=- Thumbs.db",
            "--use-json-log",
            "--stats",
            "1s",
            "--stats-log-level",
            "NOTICE",
            "-v",
            "--cache-dir",
        ]);
        expect.push(cache);
        assert_eq!(plan.args, expect);
        assert_eq!(plan.program, paths.rclone);
        assert!(plan.config_file.is_none());
        assert!(plan.oauth_remotes.is_empty());
        assert_eq!(plan.run_dir, run);
    }

    #[test]
    fn debug_of_plan_masks_env_values() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (vault, _) = Vault::create("pw");
        let j = job(ep(None, "D:\\Daten"), ep(Some(3), "/srv"));
        let plan = plan_transfer(
            &j,
            &[sftp(&vault, 3, "geheim-123")],
            &backends(),
            &vault,
            &ctx(&paths, dir.path().join("run"), false),
        )
        .unwrap();
        let text = format!("{plan:?}");
        assert!(!text.contains("geheim-123"), "{text}");
        assert!(text.contains("RCLONE_CONFIG_R3_PASS=***"), "{text}");
        assert!(text.contains("R3:/srv"));
    }

    #[test]
    fn dry_run_appends_flag_last() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (vault, _) = Vault::create("pw");
        let mut j = job(ep(None, "D:\\a"), ep(None, "D:\\b"));
        j.mode = Mode::Copy;
        let run = dir.path().join("run");
        let real = plan_transfer(&j, &[], &[], &vault, &ctx(&paths, run.clone(), false)).unwrap();
        let dry = plan_transfer(&j, &[], &[], &vault, &ctx(&paths, run, true)).unwrap();
        assert_eq!(dry.args.last().unwrap(), "--dry-run");
        assert_eq!(dry.args[0], "copy");
        assert_eq!(dry.args[..dry.args.len() - 1], real.args[..]);
        assert!(!real.args.contains(&"--dry-run".to_string()));
    }

    #[test]
    fn paths_with_spaces_unc_and_root_pass_unchanged() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (vault, _) = Vault::create("pw");
        for p in [
            "D:\\",
            "\\\\vm01\\d$\\Daten \u{c4}",
            "C:\\Users\\max muster",
        ] {
            let j = job(ep(None, p), ep(None, "E:\\Ziel mit Leer"));
            let plan = plan_transfer(
                &j,
                &[],
                &[],
                &vault,
                &ctx(&paths, dir.path().join("run"), false),
            )
            .unwrap();
            assert_eq!(plan.args[1], p);
            assert_eq!(plan.args[2], "E:\\Ziel mit Leer");
            assert_eq!(plan.args.iter().filter(|a| a.as_str() == p).count(), 1);
        }
    }

    #[test]
    fn password_only_in_env_and_obscured() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (vault, _) = Vault::create("pw");
        let j = job(ep(None, "D:\\a"), ep(Some(3), "/x"));
        let plan = plan_transfer(
            &j,
            &[sftp(&vault, 3, "geheim")],
            &backends(),
            &vault,
            &ctx(&paths, dir.path().join("run"), false),
        )
        .unwrap();
        assert!(plan
            .env
            .contains(&("RCLONE_CONFIG_R3_PASS".into(), "OBS(geheim)".into())));
        assert!(plan
            .env
            .contains(&("RCLONE_CONFIG_R3_TYPE".into(), "sftp".into())));
        assert!(plan
            .env
            .contains(&("RCLONE_CONFIG_R3_HOST".into(), "srv.example".into())));
        assert!(plan.args.iter().all(|a| !a.contains("geheim")));
        assert!(!plan.display.contains("geheim"));
    }

    #[test]
    fn secret_job_flag_goes_to_env_obscured() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (vault, _) = Vault::create("pw");
        let mut j = job(ep(None, "D:\\a"), ep(None, "D:\\b"));
        j.secret_flags
            .insert("crypt-password".into(), vault.seal("topsecret"));
        let plan = plan_transfer(
            &j,
            &[],
            &[],
            &vault,
            &ctx(&paths, dir.path().join("run"), false),
        )
        .unwrap();
        assert!(plan
            .env
            .contains(&("RCLONE_CRYPT_PASSWORD".into(), "OBS(topsecret)".into())));
        assert!(!plan.display.contains("topsecret"));
        assert!(plan.args.iter().all(|a| !a.contains("topsecret")));
    }

    #[test]
    fn key_pem_is_clear_with_escaped_newlines() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (vault, _) = Vault::create("pw");
        let mut r = sftp(&vault, 3, "x");
        r.secrets.remove("pass");
        r.secrets.insert(
            "key_pem".into(),
            vault.seal("-----BEGIN-----\r\nabc\n-----END-----\n"),
        );
        let j = job(ep(None, "D:\\a"), ep(Some(3), "/x"));
        let plan = plan_transfer(
            &j,
            &[r],
            &backends(),
            &vault,
            &ctx(&paths, dir.path().join("run"), false),
        )
        .unwrap();
        let v = plan
            .env
            .iter()
            .find(|(k, _)| k == "RCLONE_CONFIG_R3_KEY_PEM")
            .map(|(_, v)| v.clone())
            .unwrap();
        assert_eq!(v, "-----BEGIN-----\\nabc\\n-----END-----\\n");
    }

    #[test]
    fn env_has_only_allowed_vars() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (vault, _) = Vault::create("pw");
        let run = dir.path().join("run");
        let j = job(ep(Some(5), "/"), ep(Some(3), "/x"));
        let plan = plan_transfer(
            &j,
            &[sftp(&vault, 3, "p"), onedrive(&vault, 5)],
            &backends(),
            &vault,
            &ctx(&paths, run.clone(), false),
        )
        .unwrap();
        let allowed = ["PATH", "SYSTEMROOT", "USERPROFILE", "TEMP", "TMP"];
        for (k, _) in &plan.env {
            assert!(
                allowed.contains(&k.as_str()) || k.starts_with("RCLONE_"),
                "unerwartet: {k}"
            );
        }
        let get = |n: &str| {
            plan.env
                .iter()
                .find(|(k, _)| k == n)
                .map(|(_, v)| v.clone())
        };
        assert_eq!(get("TEMP"), Some(run.display().to_string()));
        assert_eq!(get("TMP"), Some(run.display().to_string()));
    }

    #[test]
    fn sftp_host_key_written_and_referenced() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (vault, _) = Vault::create("pw");
        let run = dir.path().join("run");
        let mut r = sftp(&vault, 3, "p");
        r.host_key = Some("srv.example ssh-ed25519 AAAAC3Nza".into());
        let j = job(ep(None, "D:\\a"), ep(Some(3), "/x"));
        let plan = plan_transfer(
            &j,
            &[r],
            &backends(),
            &vault,
            &ctx(&paths, run.clone(), false),
        )
        .unwrap();
        assert!(plan.env.contains(&(
            "RCLONE_CONFIG_R3_HOST_KEY_ALGORITHMS".into(),
            "ssh-ed25519".into()
        )));
        let file = run.join("known_hosts_3");
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "srv.example ssh-ed25519 AAAAC3Nza\n"
        );
        assert!(plan.env.contains(&(
            "RCLONE_CONFIG_R3_KNOWN_HOSTS_FILE".into(),
            file.display().to_string()
        )));
    }

    #[test]
    fn ssh_rsa_host_key_allows_sha2_signatures() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (vault, _) = Vault::create("pw");
        let mut r = sftp(&vault, 3, "p");
        r.host_key = Some("srv.example ssh-rsa AAAAB3NzaC1yc2E".into());
        let j = job(ep(None, "D:\\a"), ep(Some(3), "/x"));
        let plan = plan_transfer(
            &j,
            &[r],
            &backends(),
            &vault,
            &ctx(&paths, dir.path().join("run"), false),
        )
        .unwrap();
        // Ein Schluessel vom Typ ssh-rsa signiert heute mit rsa-sha2-512/256.
        assert!(plan.env.contains(&(
            "RCLONE_CONFIG_R3_HOST_KEY_ALGORITHMS".into(),
            "rsa-sha2-512 rsa-sha2-256 ssh-rsa".into()
        )));
    }

    #[test]
    fn oauth_remote_uses_config_file() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (vault, _) = Vault::create("pw");
        let run = dir.path().join("run");
        let j = job(ep(Some(5), "/Doku"), ep(None, "D:\\b"));
        let plan = plan_transfer(
            &j,
            &[onedrive(&vault, 5)],
            &backends(),
            &vault,
            &ctx(&paths, run.clone(), false),
        )
        .unwrap();
        let file = plan.config_file.clone().expect("config_file");
        assert_eq!(file, run.join("rclone.conf"));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("[R5]"));
        assert!(text.contains("type = onedrive"));
        assert!(text.contains(r#"token = {"access_token":"AT","expiry":"2026-01-01"}"#));
        assert_eq!(plan.oauth_remotes, vec![5]);
        let i = plan.args.iter().position(|a| a == "--config").unwrap();
        assert_eq!(plan.args[i + 1], file.display().to_string());
        assert!(plan
            .env
            .iter()
            .all(|(k, _)| !k.starts_with("RCLONE_CONFIG_R5")));
        // Anzeige nennt nur den Dateinamen, nie Inhalt oder Token.
        assert!(plan.display.contains("--config rclone.conf"));
        assert!(!plan.display.contains("access_token"));
    }

    #[test]
    fn preview_matches_plan_display_without_writing() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (vault, _) = Vault::create("pw");
        let mut sftp3 = sftp(&vault, 3, "geheim");
        sftp3.host_key = Some("srv.example ssh-ed25519 AAAAC3Nza".into());
        let remotes = [sftp3, onedrive(&vault, 5)];
        let mut j = job(ep(Some(5), "/Doku"), ep(Some(3), "/x"));
        j.flags
            .insert("exclude".into(), FlagValue::List(s(&["My Files/**"])));
        j.secret_flags
            .insert("crypt-password".into(), vault.seal("topsecret"));
        for (job, dry) in [(j.clone(), false), (j.clone(), true), (fp_job(), false)] {
            let preview_dir = dir.path().join("vorschau");
            let preview = preview_transfer(&job, &remotes, &backends(), &preview_dir, dry).unwrap();
            assert!(!preview_dir.exists(), "Vorschau hat geschrieben");
            let plan = plan_transfer(
                &job,
                &remotes,
                &backends(),
                &vault,
                &ctx(&paths, preview_dir.clone(), dry),
            )
            .unwrap();
            assert_eq!(preview, plan.display);
            std::fs::remove_dir_all(&preview_dir).unwrap();
        }
        let e = preview_transfer(&fp_job(), &[], &backends(), dir.path(), false).unwrap_err();
        assert_eq!(e.key, "remote.missing");
    }

    #[test]
    fn display_quotes_values_with_spaces() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (vault, _) = Vault::create("pw");
        let j = job(ep(None, "C:\\Users\\max muster"), ep(None, "D:\\b"));
        let plan = plan_transfer(
            &j,
            &[],
            &[],
            &vault,
            &ctx(&paths, dir.path().join("run"), false),
        )
        .unwrap();
        assert!(plan
            .display
            .starts_with("sync \"C:\\Users\\max muster\" D:\\b --config \"\" "));
    }

    #[test]
    fn plan_command_reuses_env_and_config() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (vault, _) = Vault::create("pw");
        let r = sftp(&vault, 3, "geheim");
        let plan = plan_command(
            s(&["lsjson", "--max-depth", "1", "R3:"]),
            &[&r],
            &backends(),
            &vault,
            &ctx(&paths, dir.path().join("run"), false),
        )
        .unwrap();
        assert_eq!(
            plan.args[..4],
            s(&["lsjson", "--max-depth", "1", "R3:"])[..]
        );
        assert_eq!(plan.args[4], "--config");
        assert_eq!(plan.args[5], "");
        assert!(plan
            .env
            .contains(&("RCLONE_CONFIG_R3_PASS".into(), "OBS(geheim)".into())));
    }

    #[test]
    fn unknown_remote_and_backend_are_errors() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (vault, _) = Vault::create("pw");
        let c = ctx(&paths, dir.path().join("run"), false);
        let j = job(ep(None, "D:\\a"), ep(Some(9), "/x"));
        let e = plan_transfer(&j, &[], &backends(), &vault, &c).unwrap_err();
        assert_eq!(e.key, "remote.missing");
        let mut r = sftp(&vault, 9, "p");
        r.backend = "gibtsnicht".into();
        let e = plan_transfer(&j, &[r], &backends(), &vault, &c).unwrap_err();
        assert_eq!(e.key, "backend.unknown");
    }

    fn fp_job() -> Job {
        job(ep(None, "D:\\a"), ep(Some(3), "/x"))
    }

    #[test]
    fn fingerprint_changes_with_remote_host() {
        let (vault, _) = Vault::create("pw");
        let a = sftp(&vault, 3, "p");
        let mut b = a.clone();
        b.fields.insert("host".into(), "anderer.example".into());
        let j = fp_job();
        assert_ne!(
            fingerprint(&j, &[a], &vault).unwrap(),
            fingerprint(&j, &[b], &vault).unwrap()
        );
    }

    #[test]
    fn fingerprint_changes_with_secret_but_not_with_name() {
        let (vault, _) = Vault::create("pw");
        let r = sftp(&vault, 3, "p");
        let j = fp_job();
        let base = fingerprint(&j, &[r.clone()], &vault).unwrap();

        let mut renamed = j.clone();
        renamed.name = "Anders".into();
        let mut r2 = r.clone();
        r2.name = "Auch anders".into();
        assert_eq!(fingerprint(&renamed, &[r2], &vault).unwrap(), base);

        // Neues Siegel desselben Klartexts (andere Nonce) aendert nichts.
        let mut r3 = r.clone();
        r3.secrets.insert("pass".into(), vault.seal("p"));
        assert_eq!(fingerprint(&j, &[r3], &vault).unwrap(), base);

        let changed = sftp(&vault, 3, "anderes");
        assert_ne!(fingerprint(&j, &[changed], &vault).unwrap(), base);

        let mut flagged = j.clone();
        flagged.secret_flags.insert("x".into(), vault.seal("1"));
        assert_ne!(fingerprint(&flagged, &[r], &vault).unwrap(), base);
    }

    #[test]
    fn fingerprint_ignores_oauth_token_but_not_other_secrets() {
        let (vault, _) = Vault::create("pw");
        let j = job(ep(Some(5), "/"), ep(None, "D:\\b"));
        let a = onedrive(&vault, 5);
        let base = fingerprint(&j, &[a.clone()], &vault).unwrap();
        let mut b = a.clone();
        b.secrets
            .insert("token".into(), vault.seal("{\"access_token\":\"NEU\"}"));
        assert_eq!(fingerprint(&j, &[b], &vault).unwrap(), base);
        let mut c = a;
        c.secrets.insert("client_secret".into(), vault.seal("x"));
        assert_ne!(fingerprint(&j, &[c], &vault).unwrap(), base);
    }

    #[test]
    fn multiline_json_value_is_written_on_one_line() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (vault, _) = Vault::create("pw");
        let run = dir.path().join("run");
        let mut r = onedrive(&vault, 5);
        let json = "{\n  \"a\": 1,\r\n  \"b\": [2, 3]\n}";
        r.fields
            .insert("service_account_credentials".into(), json.into());
        let j = job(ep(Some(5), "/"), ep(None, "D:\\b"));
        let plan = plan_transfer(&j, &[r], &backends(), &vault, &ctx(&paths, run, false)).unwrap();
        let text = std::fs::read_to_string(plan.config_file.unwrap()).unwrap();
        let line = text
            .lines()
            .find_map(|l| l.strip_prefix("service_account_credentials = "))
            .expect("Zeile");
        let back: serde_json::Value = serde_json::from_str(line).unwrap();
        let want: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(back, want);
    }

    #[test]
    fn multiline_non_json_value_is_an_error() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (vault, _) = Vault::create("pw");
        let mut r = onedrive(&vault, 5);
        r.fields.insert("drive_id".into(), "a\nb".into());
        let j = job(ep(Some(5), "/"), ep(None, "D:\\b"));
        let e = plan_transfer(
            &j,
            &[r],
            &backends(),
            &vault,
            &ctx(&paths, dir.path().join("run"), false),
        )
        .unwrap_err();
        assert_eq!(e.key, "command.multiline_value");
        assert_eq!(e.args.get("field").unwrap(), "drive_id");
    }

    fn filters(args: &[String]) -> Vec<String> {
        args.iter().filter(|a| a.starts_with("--filter=")).cloned().collect()
    }

    #[test]
    fn excludes_and_includes_become_ordered_filters() {
        let mut j = job(ep(None, "D:\\a"), ep(None, "E:\\b"));
        j.flags.insert("exclude".into(), FlagValue::List(vec!["*.tmp".into(), "Cache/**".into()]));
        j.flags.insert("include".into(), FlagValue::List(vec!["*.txt".into()]));
        let args = transfer_args(&j, String::new(), Path::new("C:\\run"), false);
        assert_eq!(
            filters(&args),
            ["--filter=- *.tmp", "--filter=- Cache/**", "--filter=+ *.txt", "--filter=- **"],
            "Ausschluss vor Einschluss, am Ende alles andere weg"
        );
        assert!(!args.iter().any(|a| a.starts_with("--exclude=") || a.starts_with("--include=")));
    }

    #[test]
    fn excludes_only_need_no_catch_all() {
        let mut j = job(ep(None, "D:\\a"), ep(None, "E:\\b"));
        j.flags.insert("exclude".into(), FlagValue::List(vec!["*.tmp".into()]));
        let args = transfer_args(&j, String::new(), Path::new("C:\\run"), false);
        assert_eq!(filters(&args), ["--filter=- *.tmp"]);
    }

    #[test]
    fn skip_system_filters_come_first() {
        let mut j = job(ep(None, "Z:\\"), ep(None, "T:\\"));
        j.skip_system = true;
        j.flags.insert("include".into(), FlagValue::List(vec!["*.txt".into()]));
        let args = transfer_args(&j, String::new(), Path::new("C:\\run"), false);
        assert_eq!(
            filters(&args),
            [
                "--filter=- /System Volume Information/**",
                "--filter=- /$RECYCLE.BIN/**",
                "--filter=- /$Recycle.Bin/**",
                "--filter=+ *.txt",
                "--filter=- **",
            ]
        );
    }

    #[test]
    fn skip_system_changes_fingerprint_only_when_on() {
        let (vault, _) = Vault::create("pw");
        let mut j = job(ep(None, "Z:\\"), ep(None, "T:\\"));
        let off = fingerprint(&j, &[], &vault).unwrap();
        // altes JSON ohne Feld: gleicher Fingerabdruck wie aus
        let old: Job = serde_json::from_value(serde_json::json!({
            "id": 1, "name": "Test", "source": {"remote": null, "path": "Z:\\"},
            "target": {"remote": null, "path": "T:\\"}, "mode": "sync", "flags": {},
            "secretFlags": {}, "approved": null
        }))
        .unwrap();
        assert!(!old.skip_system);
        assert_eq!(fingerprint(&old, &[], &vault).unwrap(), off);
        j.skip_system = true;
        assert_ne!(fingerprint(&j, &[], &vault).unwrap(), off);
    }

    /// Echtes rclone: Systemordner, Ausschluesse und Einschluesse zugleich, Reihenfolge stimmt.
    #[test]
    #[ignore]
    fn acceptance_filters_with_real_rclone() {
        let dir = crate::testutil::test_dir();
        let src = dir.path().join("quelle");
        let dst = dir.path().join("ziel");
        for f in [
            "System Volume Information/a.txt",
            "$Recycle.Bin/S-1/b.txt",
            "daten/System Volume Information/c.txt",
            "daten/d.txt",
            "daten/e.log",
            "daten/f.tmp.txt",
            "g.txt",
        ] {
            let p = src.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "x").unwrap();
        }
        let mut j = job(ep(None, &src.display().to_string()), ep(None, &dst.display().to_string()));
        j.mode = Mode::Copy;
        j.skip_system = true;
        j.flags.insert("exclude".into(), FlagValue::List(vec!["*.tmp.txt".into()]));
        j.flags.insert("include".into(), FlagValue::List(vec!["*.txt".into()]));
        let mut args = transfer_args(&j, String::new(), &dir.path().join("run"), false);
        args.retain(|a| a != "--use-json-log");
        let out = std::process::Command::new(crate::testutil::real_rclone()).args(&args).output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert!(!err.contains("indeterminate"), "rclone warnt: {err}");
        let mut got: Vec<String> = walk(&dst);
        got.sort();
        assert_eq!(got, ["daten/System Volume Information/c.txt", "daten/d.txt", "g.txt"]);
    }

    fn walk(root: &Path) -> Vec<String> {
        let mut out = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    out.push(p.strip_prefix(root).unwrap().display().to_string().replace(chr_bs(), "/"));
                }
            }
        }
        out
    }

    fn chr_bs() -> char {
        '\\'
    }

    #[test]
    fn icon_root_only_for_local_target_and_real_run() {
        let local = job(ep(Some(3), "/srv"), ep(None, "T:\\"));
        assert_eq!(icon_root_for(&local, false), Some(PathBuf::from("T:\\")));
        assert_eq!(icon_root_for(&local, true), None, "Probelauf schreibt nichts");
        let remote = job(ep(None, "D:\\a"), ep(Some(3), "/srv"));
        assert_eq!(icon_root_for(&remote, false), None);
    }

    #[test]
    fn fingerprint_stable_across_password_change() {
        let (vault, header) = Vault::create("pw");
        let mut cfg = Config {
            vault: Some(header),
            ..Config::default()
        };
        cfg.remotes.push(sftp(&vault, 3, "p"));
        let mut j = fp_job();
        j.secret_flags.insert("x".into(), vault.seal("1"));
        cfg.jobs.push(j);
        let before = fingerprint(&cfg.jobs[0], &cfg.remotes, &vault).unwrap();
        let new = change_password(&mut cfg, &vault, Some("neu")).unwrap();
        let after = fingerprint(&cfg.jobs[0], &cfg.remotes, &new).unwrap();
        assert_eq!(before, after);
    }
}
