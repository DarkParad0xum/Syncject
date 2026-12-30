//! Aktionen auf Remotes: Verbindungstest, Ordnerbrowser, SFTP-Host-Key, OAuth-Anmeldung.
//! Kurze, synchrone rclone-Aufrufe teilen sich den Prozessstart mit dem Runner.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::client;
use russh::keys::{HashAlg, PublicKey, PublicKeyOrCertificate};
use serde_json::Value;

use crate::command::{base_env, plan_command, remote_name, RunCtx, RunPlan};
use crate::error::{CoreError, Result};
use crate::meta::BackendDef;
use crate::model::Remote;
use crate::paths::AppPaths;
use crate::process::{run_capture, Captured};
use crate::runner::{new_run_dir, read_tokens, remove_run_dir, Runner};
use crate::vault::Vault;

const TEST_TIMEOUT: Duration = Duration::from_secs(20);
const LIST_TIMEOUT: Duration = Duration::from_secs(30);
const AUTHORIZE_TIMEOUT: Duration = Duration::from_secs(300);
const HOST_KEY_TIMEOUT: Duration = Duration::from_secs(10);

/// Marken aus der Ausgabe von `rclone authorize` (rclone 1.76.0, in der exe geprueft).
const TOKEN_START: &str = "Paste the following into your remote machine --->";
const TOKEN_END: &str = "<---End paste";

pub struct OpsCtx<'a> {
    pub paths: &'a AppPaths,
    pub backends: &'a [BackendDef],
    pub vault: &'a Vault,
    pub runner: &'a Runner,
    /// Verschleiert einen Klartext wie `rclone obscure -`.
    pub obscure: &'a dyn Fn(&str) -> Result<String>,
    /// Bekommt ein von rclone erneuertes OAuth-Token (Remote-Id, Token-JSON).
    pub on_token: &'a dyn Fn(u32, String),
}

/// Ein rclone-Aufruf mit eigenem Lauf-Ordner. Ein OAuth-Remote ist dabei gesperrt,
/// sein Token wird zurueckgelesen. Bleibt das Token unlesbar, bleibt der Lauf-Ordner
/// liegen (wie beim Runner), damit `recover_work` es retten kann.
fn call(
    remote: Option<&Remote>,
    args: Vec<String>,
    ctx: &OpsCtx,
    timeout: Duration,
) -> Result<Captured> {
    let oauth = remote.is_some_and(|r| ctx.backends.iter().any(|b| b.name == r.backend && b.oauth));
    let _guard = match remote {
        Some(r) if oauth => Some(ctx.runner.lock_remote(r.id)?),
        _ => None,
    };
    let run_dir = new_run_dir(ctx.paths);
    let rctx = RunCtx {
        paths: ctx.paths,
        run_dir: run_dir.clone(),
        dry_run: false,
        obscure: ctx.obscure,
    };
    let used: Vec<&Remote> = remote.into_iter().collect();
    let done = plan_command(args, &used, ctx.backends, ctx.vault, &rctx)
        .and_then(|plan| run_capture(&plan, Some(timeout), false).map(|cap| (plan, cap)));
    let (plan, cap) = match done {
        Ok(x) => x,
        Err(e) => {
            remove_run_dir(ctx.paths, &run_dir);
            return Err(e);
        }
    };
    if !plan.oauth_remotes.is_empty() {
        for (id, token) in read_tokens(&plan)? {
            (ctx.on_token)(id, token);
        }
    }
    remove_run_dir(ctx.paths, &run_dir);
    Ok(cap)
}

fn test_failed(detail: impl ToString) -> CoreError {
    CoreError::new("remote.test_failed").arg("detail", detail)
}

pub fn test_connection(remote: &Remote, ctx: &OpsCtx) -> Result<()> {
    test_connection_within(remote, ctx, TEST_TIMEOUT)
}

fn test_connection_within(remote: &Remote, ctx: &OpsCtx, timeout: Duration) -> Result<()> {
    let args = vec![
        "lsjson".to_string(),
        "--max-depth".into(),
        "1".into(),
        format!("{}:", remote_name(remote.id)),
    ];
    let cap = call(Some(remote), args, ctx, timeout)?;
    if cap.timed_out {
        return Err(test_failed("timeout"));
    }
    if !cap.success {
        return Err(test_failed(cap.last_error_line()));
    }
    Ok(())
}

fn list_failed(path: &str, detail: impl ToString) -> CoreError {
    CoreError::new("remote.list_failed")
        .arg("path", path)
        .arg("detail", detail)
}

fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort_by_key(|n| (n.to_lowercase(), n.clone()));
    names
}

/// Unterordner von `path`, nur Namen, sortiert. Ohne Remote liest der Kern selbst.
pub fn list_dirs(remote: Option<&Remote>, path: &str, ctx: &OpsCtx) -> Result<Vec<String>> {
    let Some(remote) = remote else {
        return list_local(Path::new(path), path);
    };
    let args = vec![
        "lsjson".to_string(),
        "--dirs-only".into(),
        "--max-depth".into(),
        "1".into(),
        format!("{}:{path}", remote_name(remote.id)),
    ];
    let cap = call(Some(remote), args, ctx, LIST_TIMEOUT)?;
    if cap.timed_out {
        return Err(list_failed(path, "timeout"));
    }
    if !cap.success {
        return Err(list_failed(path, cap.last_error_line()));
    }
    let entries: Vec<Value> =
        serde_json::from_str(&cap.stdout).map_err(|e| list_failed(path, e))?;
    let names = entries
        .iter()
        .filter(|e| e.get("IsDir").and_then(Value::as_bool) == Some(true))
        .filter_map(|e| e.get("Name").and_then(Value::as_str))
        .map(String::from)
        .collect();
    Ok(sorted(names))
}

fn list_local(dir: &Path, shown: &str) -> Result<Vec<String>> {
    let entries = std::fs::read_dir(dir).map_err(|e| list_failed(shown, e))?;
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| list_failed(shown, e))?;
        // Verknuepfungen auf Ordner zaehlen als Ordner, kaputte Eintraege werden uebergangen.
        if std::fs::metadata(entry.path()).is_ok_and(|m| m.is_dir()) {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    Ok(sorted(names))
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostKey {
    /// Zeile fuer die known_hosts-Datei: `host keytype base64`, bei Port != 22 `[host]:port ...`.
    pub known_hosts_line: String,
    /// `SHA256:` plus Base64 ohne Padding, wie `ssh-keygen -l`.
    pub fingerprint: String,
}

fn host_key_failed(host: &str, port: u16, detail: impl ToString) -> CoreError {
    CoreError::new("remote.host_key_failed")
        .arg("host", host)
        .arg("port", port)
        .arg("detail", detail)
}

fn host_key_of(host: &str, port: u16, key: &PublicKey) -> Result<HostKey> {
    use base64::Engine;
    let blob = key.to_bytes().map_err(|e| host_key_failed(host, port, e))?;
    let name = if port == 22 {
        host.to_string()
    } else {
        format!("[{host}]:{port}")
    };
    Ok(HostKey {
        known_hosts_line: format!(
            "{name} {} {}",
            key.algorithm().as_str(),
            base64::engine::general_purpose::STANDARD.encode(blob)
        ),
        fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
    })
}

/// Merkt sich den Server-Key und bricht den Handshake danach ab.
struct Capture(Arc<Mutex<Option<PublicKey>>>);

impl client::Handler for Capture {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = Some(server_public_key.public_key());
        Ok(false)
    }
}

/// Holt den Host-Key per SSH-Handshake, ohne sich anzumelden.
pub fn fetch_host_key(host: &str, port: u16) -> Result<HostKey> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| host_key_failed(host, port, e))?;
    let seen: Arc<Mutex<Option<PublicKey>>> = Arc::default();
    let attempt = rt.block_on(async {
        tokio::time::timeout(HOST_KEY_TIMEOUT, async {
            let config = Arc::new(client::Config::default());
            client::connect(config, (host, port), Capture(seen.clone()))
                .await
                .map(|_| ())
        })
        .await
    });
    let key = seen.lock().unwrap_or_else(|p| p.into_inner()).take();
    match (key, attempt) {
        // Der Abbruch durch uns ist der Normalfall: der Key ist schon da.
        (Some(key), _) => host_key_of(host, port, &key),
        (None, Err(_)) => Err(host_key_failed(host, port, "timeout")),
        (None, Ok(Err(e))) => Err(host_key_failed(host, port, e)),
        (None, Ok(Ok(()))) => Err(host_key_failed(host, port, "no key")),
    }
}

/// Token-JSON zwischen den Marken von `rclone authorize`.
fn token_between(stdout: &str) -> Option<String> {
    let rest = &stdout[stdout.find(TOKEN_START)? + TOKEN_START.len()..];
    let token = rest[..rest.find(TOKEN_END)?].trim();
    (!token.is_empty()).then(|| token.to_string())
}

fn authorize_failed(detail: impl ToString) -> CoreError {
    CoreError::new("remote.authorize_failed").arg("detail", detail)
}

/// `rclone authorize <backend>`: rclone oeffnet den Browser und wartet auf die Anmeldung.
/// Nach 5 Minuten wird rclone beendet (sonst bleibt Port 53682 belegt). Liefert das Token-JSON.
pub fn authorize(paths: &AppPaths, backend: &str) -> Result<String> {
    authorize_within(paths, backend, AUTHORIZE_TIMEOUT)
}

fn authorize_within(paths: &AppPaths, backend: &str, timeout: Duration) -> Result<String> {
    let run_dir = new_run_dir(paths);
    let cache = run_dir.join("cache").display().to_string();
    let plan = RunPlan {
        program: paths.rclone.clone(),
        args: vec![
            "authorize".into(),
            backend.into(),
            "--config".into(),
            String::new(),
            "--cache-dir".into(),
            cache,
        ],
        env: base_env(&run_dir),
        config_file: None,
        oauth_remotes: Vec::new(),
        display: format!("rclone authorize {backend}"),
        run_dir: run_dir.clone(),
        icon_root: None,
    };
    // Breakaway: ein von rclone kalt gestarteter Browser darf das Job-Objekt verlassen.
    let result = run_capture(&plan, Some(timeout), true);
    remove_run_dir(paths, &run_dir);
    let cap = result?;
    if cap.timed_out {
        return Err(authorize_failed("timeout"));
    }
    if !cap.success {
        return Err(authorize_failed(cap.last_error_line()));
    }
    token_between(&cap.stdout).ok_or_else(|| authorize_failed("no token"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::parse_providers;
    use crate::testutil::{fake_rclone, test_dir};
    use serde_json::json;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::time::Instant;

    const PROVIDERS: &str = include_str!("../tests/fixtures/providers.json");
    const KEY_LINE: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAICslAnYaqTtLKO4YjZzpT/uVtjsBIIBdWxchR9MrfHwz";
    // Ausgabe von `ssh-keygen -lf` (Windows OpenSSH) fuer genau diesen Key.
    const KEY_FINGERPRINT: &str = "SHA256:jWPTOyEGzuYTL5jo/c2EiA02Cysi5qvMUvzjxOBarBY";

    struct Env {
        _dir: tempfile::TempDir,
        root: PathBuf,
        paths: AppPaths,
        backends: Vec<BackendDef>,
        vault: Vault,
        runner: Runner,
    }

    /// Eigene Kopie des Fakes als `rclone.exe` mit `fake-rclone.json` daneben:
    /// die minimale Umgebung der Aufrufe kennt keine Skript-Variable.
    fn env(script: Value) -> Env {
        let dir = test_dir();
        let root = dir.path().to_path_buf();
        let paths = AppPaths::at(&root);
        std::fs::copy(fake_rclone(), &paths.rclone).unwrap();
        let mut script = script;
        script["record"] = json!(root.join("record.json").display().to_string());
        std::fs::write(root.join("fake-rclone.json"), script.to_string()).unwrap();
        Env {
            runner: Runner::new(paths.clone()),
            paths,
            root,
            backends: parse_providers(PROVIDERS).unwrap(),
            vault: Vault::create("pw").0,
            _dir: dir,
        }
    }

    impl Env {
        fn ops<'a>(&'a self, on_token: &'a dyn Fn(u32, String)) -> OpsCtx<'a> {
            OpsCtx {
                paths: &self.paths,
                backends: &self.backends,
                vault: &self.vault,
                runner: &self.runner,
                obscure: &|s| Ok(format!("OBS({s})")),
                on_token,
            }
        }

        fn record(&self) -> Value {
            let text = std::fs::read_to_string(self.root.join("record.json")).unwrap();
            serde_json::from_str(&text).unwrap()
        }

        fn work_entries(&self) -> usize {
            std::fs::read_dir(&self.paths.work)
                .map(|d| d.count())
                .unwrap_or(0)
        }

        fn sftp(&self) -> Remote {
            let mut r = remote("sftp", 3);
            r.fields.insert("host".into(), "srv.example".into());
            r.secrets.insert("pass".into(), self.vault.seal("geheim"));
            r
        }

        fn onedrive(&self) -> Remote {
            let mut r = remote("onedrive", 5);
            r.secrets
                .insert("token".into(), self.vault.seal(r#"{"access_token":"AT"}"#));
            r
        }
    }

    fn remote(backend: &str, id: u32) -> Remote {
        Remote {
            id,
            name: "Name".into(),
            backend: backend.into(),
            fields: Default::default(),
            secrets: Default::default(),
            host_key: None,
        }
    }

    fn no_token(_: u32, _: String) {}

    #[test]
    fn test_connection_ok_and_error_with_fake() {
        let ok = env(json!({"stdout": "[]"}));
        test_connection(&ok.sftp(), &ok.ops(&no_token)).unwrap();
        let rec = ok.record();
        let args: Vec<&str> = rec["args"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a.as_str().unwrap())
            .collect();
        assert_eq!(&args[..4], ["lsjson", "--max-depth", "1", "R3:"]);
        assert!(args.contains(&"--config"));
        // Das Passwort ging verschleiert ueber die Umgebung, nie als Argument.
        assert_eq!(rec["env"]["RCLONE_CONFIG_R3_PASS"], "OBS(geheim)");
        assert!(args.iter().all(|a| !a.contains("geheim")));
        assert_eq!(ok.work_entries(), 0, "Lauf-Ordner nicht geloescht");

        let bad = env(json!({
            "exit": 1,
            "stderr_lines": [
                "2026/11/20 10:00:00 NOTICE: irgendwas",
                "2026/11/20 10:00:01 Failed to lsjson: connection refused",
                ""
            ]
        }));
        let e = test_connection(&bad.sftp(), &bad.ops(&no_token)).unwrap_err();
        assert_eq!(e.key, "remote.test_failed");
        assert_eq!(
            e.args["detail"],
            "2026/11/20 10:00:01 Failed to lsjson: connection refused"
        );
        assert_eq!(bad.work_entries(), 0);
    }

    #[test]
    fn test_connection_times_out_and_kills() {
        let e = env(json!({"stderr_lines": ["a", "b"], "delay_ms": 5000}));
        let start = Instant::now();
        let err = test_connection_within(&e.sftp(), &e.ops(&no_token), Duration::from_millis(500))
            .unwrap_err();
        assert_eq!(err.key, "remote.test_failed");
        assert_eq!(err.args["detail"], "timeout");
        assert!(start.elapsed() < Duration::from_secs(4));
        assert_eq!(e.work_entries(), 0);
    }

    #[test]
    fn list_dirs_local_and_remote() {
        let dir = test_dir();
        std::fs::create_dir(dir.path().join("beta")).unwrap();
        std::fs::create_dir(dir.path().join("Alpha")).unwrap();
        std::fs::write(dir.path().join("datei.txt"), "x").unwrap();
        let e = env(json!({}));
        let got = list_dirs(None, &dir.path().display().to_string(), &e.ops(&no_token)).unwrap();
        assert_eq!(got, ["Alpha", "beta"]);
        let missing = dir.path().join("fehlt").display().to_string();
        let err = list_dirs(None, &missing, &e.ops(&no_token)).unwrap_err();
        assert_eq!(err.key, "remote.list_failed");

        let remote_out = json!([
            {"Name": "zeta", "IsDir": true},
            {"Name": "notiz.txt", "IsDir": false},
            {"Name": "Ärger", "IsDir": true},
            {"Name": "eins", "IsDir": true}
        ]);
        let e = env(json!({"stdout": remote_out.to_string()}));
        let got = list_dirs(Some(&e.sftp()), "/daten", &e.ops(&no_token)).unwrap();
        assert_eq!(got, ["eins", "zeta", "Ärger"]);
        let rec = e.record();
        let args = rec["args"].as_array().unwrap();
        assert_eq!(
            args[..5],
            ["lsjson", "--dirs-only", "--max-depth", "1", "R3:/daten"]
        );

        let e = env(json!({"stdout": "kein json"}));
        let err = list_dirs(Some(&e.sftp()), "/", &e.ops(&no_token)).unwrap_err();
        assert_eq!(err.key, "remote.list_failed");
    }

    #[test]
    fn fingerprint_format_matches_ssh_keygen() {
        let key = PublicKey::from_openssh(KEY_LINE).unwrap();
        let hk = host_key_of("srv.example", 22, &key).unwrap();
        assert_eq!(hk.fingerprint, KEY_FINGERPRINT);
        assert_eq!(hk.known_hosts_line, format!("srv.example {KEY_LINE}"));
        let hk = host_key_of("srv.example", 2222, &key).unwrap();
        assert_eq!(
            hk.known_hosts_line,
            format!("[srv.example]:2222 {KEY_LINE}")
        );
        assert_eq!(hk.fingerprint, KEY_FINGERPRINT);
    }

    #[test]
    fn fetch_host_key_reports_connection_refused() {
        // Port 1 auf localhost: nichts lauscht.
        let e = fetch_host_key("127.0.0.1", 1).unwrap_err();
        assert_eq!(e.key, "remote.host_key_failed");
        assert_eq!(e.args["port"], "1");
    }

    #[test]
    #[ignore = "braucht einen echten SSH-Server: SYNCJECT_TEST_SSH=host:port"]
    fn fetch_host_key_live() {
        let target = std::env::var("SYNCJECT_TEST_SSH").expect("SYNCJECT_TEST_SSH=host:port");
        let (host, port) = target.rsplit_once(':').expect("host:port");
        let hk = fetch_host_key(host, port.parse().unwrap()).unwrap();
        println!("{hk:?}");
        assert!(hk.fingerprint.starts_with("SHA256:"));
        assert!(hk.known_hosts_line.contains("ssh-"));
    }

    #[test]
    fn authorize_extracts_token() {
        let out = format!(
            "2026/11/20 NOTICE: Waiting for code\nSuccess!\n{TOKEN_START}\n{{\"access_token\":\"AT\",\"expiry\":\"x\"}}\n{TOKEN_END}\n"
        );
        let e = env(json!({"stdout": out}));
        let token = authorize(&e.paths, "onedrive").unwrap();
        assert_eq!(token, r#"{"access_token":"AT","expiry":"x"}"#);
        let rec = e.record();
        assert_eq!(rec["args"][0], "authorize");
        assert_eq!(rec["args"][1], "onedrive");
        assert_eq!(e.work_entries(), 0);

        let e = env(json!({"stdout": "nichts brauchbares"}));
        let err = authorize(&e.paths, "onedrive").unwrap_err();
        assert_eq!(err.key, "remote.authorize_failed");

        let e = env(json!({"exit": 1, "stderr_lines": ["Failed to authorize: abgebrochen"]}));
        let err = authorize(&e.paths, "onedrive").unwrap_err();
        assert_eq!(err.key, "remote.authorize_failed");
        assert_eq!(err.args["detail"], "Failed to authorize: abgebrochen");
    }

    #[test]
    fn authorize_times_out() {
        let e = env(json!({"stderr_lines": ["a", "b"], "delay_ms": 5000}));
        let start = Instant::now();
        let err = authorize_within(&e.paths, "onedrive", Duration::from_millis(500)).unwrap_err();
        assert_eq!(err.key, "remote.authorize_failed");
        assert_eq!(err.args["detail"], "timeout");
        assert!(start.elapsed() < Duration::from_secs(4));
        assert_eq!(e.work_entries(), 0);
    }

    #[test]
    fn oauth_remote_ops_respect_lock() {
        let e = env(json!({"stdout": "[]"}));
        let r = e.onedrive();
        let guard = e.runner.lock_remote(5).unwrap();
        let err = test_connection(&r, &e.ops(&no_token)).unwrap_err();
        assert_eq!(err.key, "run.remote_busy");
        let err = list_dirs(Some(&r), "/", &e.ops(&no_token)).unwrap_err();
        assert_eq!(err.key, "run.remote_busy");
        assert_eq!(e.work_entries(), 0, "gesperrt darf nichts anlegen");
        drop(guard);
        test_connection(&r, &e.ops(&no_token)).unwrap();
        // Der Aufruf hat die Sperre wieder freigegeben.
        drop(e.runner.lock_remote(5).unwrap());
        // Ein Nicht-OAuth-Remote braucht keine Sperre.
        let _held = e.runner.lock_remote(3).unwrap();
        test_connection(&e.sftp(), &e.ops(&no_token)).unwrap();
    }

    #[test]
    fn oauth_remote_token_is_read_back() {
        let e = env(json!({"stdout": "[]", "rewrite_config": {"token": "NEU"}}));
        let got = RefCell::new(Vec::new());
        let on_token = |id: u32, t: String| got.borrow_mut().push((id, t));
        test_connection(&e.onedrive(), &e.ops(&on_token)).unwrap();
        assert_eq!(got.into_inner(), vec![(5, "NEU".to_string())]);
        assert_eq!(e.work_entries(), 0);
    }

    #[test]
    fn unreadable_token_keeps_run_dir() {
        // Ein OAuth-Remote ohne token-Feld hat nichts zum Zuruecklesen.
        let e = env(json!({"stdout": "[]"}));
        let err = test_connection(&remote("onedrive", 5), &e.ops(&no_token)).unwrap_err();
        assert_eq!(err.key, "run.token_readback_failed");
        assert_eq!(e.work_entries(), 1, "Lauf-Ordner muss bleiben");
    }
}
