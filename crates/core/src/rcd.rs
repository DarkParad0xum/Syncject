//! Der Steuerdienst des Explorers: `rclone rcd` auf 127.0.0.1, solange der Explorer ihn braucht.
//! Remotes wie bei Jobs ueber `RCLONE_CONFIG_R<id>_*`, Zugang ueber Zufallsbenutzer und -passwort
//! in `RCLONE_RC_USER`/`RCLONE_RC_PASS` (nie auf der Kommandozeile). Laeuft im Job-Objekt.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use sha2::{Digest, Sha256};
use win32job::Job;

use crate::command::{plan_command, RunCtx, RunPlan};
use crate::error::{CoreError, Result};
use crate::meta::BackendDef;
use crate::model::Remote;
use crate::paths::AppPaths;
use crate::rc::Rc;
use crate::runner::{new_run_dir, remove_run_dir};

use crate::vault::Vault;

/// So lange darf der Dienst zum Hochfahren brauchen.
pub const START_TIMEOUT: Duration = Duration::from_secs(10);
/// Letzte stderr-Zeilen fuer Fehlermeldungen.
const KEEP_LINES: usize = 20;

/// Darf dieses Remote in den Explorer? Nicht OAuth (Tokens kaemen nicht zurueck), SFTP nur mit
/// gespeichertem Host-Key (wie bei Jobs), Backend muss rclone kennen.
pub fn usable(remote: &Remote, backends: &[BackendDef]) -> bool {
    let Some(b) = backends.iter().find(|b| b.name == remote.backend) else {
        return false;
    };
    !b.oauth && (remote.backend != "sftp" || remote.host_key.is_some())
}

/// Kennung eines einzelnen Remotes (wie `remotes_key`, nur fuer eines).
pub fn remote_key(remote: &Remote) -> String {
    remotes_key(&[remote])
}

/// Kennung des Remote-Stands: aendert sich mit jedem Feld, Geheimnis oder Host-Key.
pub fn remotes_key(remotes: &[&Remote]) -> String {
    let text = serde_json::to_string(remotes).unwrap_or_default();
    hex::encode(Sha256::digest(text.as_bytes()))
}

fn random_hex() -> String {
    let b: [u8; 16] = rand::random();
    hex::encode(b)
}

fn free_port() -> Result<u16> {
    let l = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| CoreError::new("explorer.rcd_start_failed").arg("detail", e))?;
    Ok(l.local_addr().map_err(|e| CoreError::new("explorer.rcd_start_failed").arg("detail", e))?.port())
}

/// Aufruf und Umgebung fuer `rclone rcd`.
#[allow(clippy::too_many_arguments)]
pub fn plan(
    paths: &AppPaths,
    remotes: &[&Remote],
    backends: &[BackendDef],
    vault: &Vault,
    obscure: &dyn Fn(&str) -> Result<String>,
    run_dir: PathBuf,
    port: u16,
    user: &str,
    pass: &str,
) -> Result<RunPlan> {
    let ctx = RunCtx {
        paths,
        run_dir,
        dry_run: false,
        obscure,
    };
    let args = vec![
        "rcd".to_string(),
        "--rc-addr".to_string(),
        format!("127.0.0.1:{port}"),
        // Fertige Auftraege nicht nach einer Minute vergessen.
        "--rc-job-expire-duration=24h".to_string(),
    ];
    let mut plan = plan_command(args, remotes, backends, vault, &ctx)?;
    plan.env.push(("RCLONE_RC_USER".into(), user.into()));
    plan.env.push(("RCLONE_RC_PASS".into(), pass.into()));
    Ok(plan)
}

/// Laufender Steuerdienst. Faellt er, endet der Prozess (Job-Objekt) und sein Lauf-Ordner geht weg.
pub struct Service {
    rc: Rc,
    key: String,
    /// Kennung je Remote, mit dem der Dienst gestartet wurde
    remote_keys: std::collections::BTreeMap<u32, String>,
    child: Child,
    _job: Job,
    run_dir: PathBuf,
    stderr: Arc<Mutex<VecDeque<String>>>,
}

impl std::fmt::Debug for Service {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Service({:?})", self.rc)
    }
}

fn drain(r: impl std::io::Read + Send + 'static, keep: Option<Arc<Mutex<VecDeque<String>>>>) {
    std::thread::spawn(move || {
        for line in BufReader::new(r).lines().map_while(std::result::Result::ok) {
            if let Some(k) = &keep {
                let mut k = k.lock().unwrap_or_else(|p| p.into_inner());
                if k.len() == KEEP_LINES {
                    k.pop_front();
                }
                k.push_back(line);
            }
        }
    });
}

impl Service {
    pub fn start(
        paths: &AppPaths,
        remotes: &[&Remote],
        backends: &[BackendDef],
        vault: &Vault,
        obscure: &dyn Fn(&str) -> Result<String>,
    ) -> Result<Service> {
        let run_dir = new_run_dir(paths);
        let port = free_port()?;
        let (user, pass) = (random_hex(), random_hex());
        let plan = match plan(paths, remotes, backends, vault, obscure, run_dir.clone(), port, &user, &pass) {
            Ok(p) => p,
            Err(e) => {
                remove_run_dir(paths, &run_dir);
                return Err(e);
            }
        };
        let (mut child, job) = match crate::process::spawn(&plan, false) {
            Ok(x) => x,
            Err(e) => {
                remove_run_dir(paths, &run_dir);
                return Err(e);
            }
        };
        let stderr = Arc::new(Mutex::new(VecDeque::new()));
        if let Some(out) = child.stdout.take() {
            drain(out, None);
        }
        if let Some(err) = child.stderr.take() {
            drain(err, Some(stderr.clone()));
        }
        let addr: SocketAddr = format!("127.0.0.1:{port}").parse().expect("feste Adresse");
        let mut svc = Service {
            rc: Rc::new(addr, &user, &pass),
            key: remotes_key(remotes),
            remote_keys: remotes.iter().map(|r| (r.id, remote_key(r))).collect(),
            child,
            _job: job,
            run_dir,
            stderr,
        };
        svc.wait_ready()?;
        Ok(svc)
    }

    fn wait_ready(&mut self) -> Result<()> {
        let until = Instant::now() + START_TIMEOUT;
        loop {
            if self.rc.call("rc/noop", json!({})).is_ok() {
                return Ok(());
            }
            let gone = matches!(self.child.try_wait(), Ok(Some(_)));
            if gone || Instant::now() > until {
                let lines: Vec<String> = self
                    .stderr
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .iter()
                    .cloned()
                    .collect();
                return Err(CoreError::new("explorer.rcd_start_failed").arg("detail", lines.join(" | ")));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    pub fn rc(&self) -> &Rc {
        &self.rc
    }

    pub fn remotes_key(&self) -> &str {
        &self.key
    }

    pub fn remote_keys(&self) -> &std::collections::BTreeMap<u32, String> {
        &self.remote_keys
    }

    pub fn run_dir(&self) -> &Path {
        &self.run_dir
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.run_dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::BackendDef;
    use crate::testutil::test_dir;
    use std::collections::BTreeMap;

    fn backend(name: &str, oauth: bool) -> BackendDef {
        BackendDef {
            name: name.into(),
            description: String::new(),
            oauth,
            options: vec![],
        }
    }

    fn remote(id: u32, backend: &str, host_key: Option<&str>) -> Remote {
        Remote {
            id,
            name: format!("R{id}"),
            backend: backend.into(),
            fields: BTreeMap::new(),
            secrets: BTreeMap::new(),
            host_key: host_key.map(str::to_string),
        }
    }

    #[test]
    fn usable_excludes_oauth_and_sftp_without_host_key() {
        let b = vec![backend("sftp", false), backend("smb", false), backend("drive", true)];
        assert!(usable(&remote(1, "smb", None), &b));
        assert!(usable(&remote(2, "sftp", Some("h ssh-ed25519 AAA")), &b));
        assert!(!usable(&remote(3, "sftp", None), &b));
        assert!(!usable(&remote(4, "drive", None), &b));
        assert!(!usable(&remote(5, "gibtsnicht", None), &b));
    }

    #[test]
    fn remotes_key_changes_with_secret_and_host_key() {
        let a = remote(1, "sftp", Some("k1"));
        let mut b = a.clone();
        let k = remotes_key(&[&a]);
        assert_eq!(k, remotes_key(&[&a.clone()]));
        b.host_key = Some("k2".into());
        assert_ne!(k, remotes_key(&[&b]));
        let mut c = a.clone();
        c.fields.insert("host".into(), "vm02".into());
        assert_ne!(k, remotes_key(&[&c]));
    }

    #[test]
    fn start_args_never_contain_password() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        let (v, _) = Vault::create("pw");
        let obscure = |s: &str| Ok(format!("OBS({s})"));
        let p = plan(&paths, &[], &[], &v, &obscure, paths.work.join("x"), 51234, "benutzer", "Geheim-99").unwrap();
        assert_eq!(&p.args[..3], ["rcd", "--rc-addr", "127.0.0.1:51234"]);
        // fertige Auftraege lange behalten: der Explorer fragt ihren Stand ab
        assert!(p.args.contains(&"--rc-job-expire-duration=24h".to_string()), "{:?}", p.args);
        assert!(!p.args.iter().any(|a| a.contains("Geheim-99") || a.contains("rc-pass")));
        assert!(p.env.contains(&("RCLONE_RC_PASS".to_string(), "Geheim-99".to_string())));
        assert!(p.env.contains(&("RCLONE_RC_USER".to_string(), "benutzer".to_string())));
        assert!(!p.display.contains("Geheim-99"));
    }

    /// Echtes rclone: Start, noop, Liste eines lokalen Ordners, Ende ohne Reste.
    #[test]
    #[ignore]
    fn acceptance_explorer_rcd_starts_and_stops() {
        let dir = test_dir();
        let paths = AppPaths::at(dir.path());
        std::fs::copy(crate::testutil::real_rclone(), &paths.rclone).unwrap();
        let data = dir.path().join("daten ä");
        std::fs::create_dir_all(data.join("unter")).unwrap();
        std::fs::write(data.join("a.txt"), "x").unwrap();
        let (v, _) = Vault::create("pw");
        let obscure = |s: &str| Ok(s.to_string());
        let started = Instant::now();
        let svc = Service::start(&paths, &[], &[], &v, &obscure).unwrap();
        println!("rcd bereit nach {:?}", started.elapsed());
        let list = svc
            .rc()
            .call("operations/list", json!({"fs": data.display().to_string(), "remote": ""}))
            .unwrap();
        let names: Vec<String> = list["list"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["Name"].as_str().unwrap().to_string())
            .collect();
        assert!(names.contains(&"a.txt".to_string()) && names.contains(&"unter".to_string()), "{names:?}");
        let addr = svc.rc().addr();
        let run_dir = svc.run_dir().to_path_buf();
        drop(svc);
        assert!(std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(500)).is_err());
        assert!(!run_dir.exists());
    }
}
