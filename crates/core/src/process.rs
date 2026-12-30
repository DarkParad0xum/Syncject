//! Prozessstart fuer rclone: genau die Umgebung des Plans, Job-Objekt mit
//! kill-on-close, kein Konsolenfenster. Gemeinsam fuer Laeufe und kurze Aufrufe.

use std::io::{Read, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use win32job::{ExtendedLimitInfo, Job};

use crate::command::RunPlan;
use crate::error::{CoreError, Result};

/// Kein Konsolenfenster fuer rclone (Windows `CREATE_NO_WINDOW`).
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn fail(what: &str, e: &dyn std::fmt::Display) -> CoreError {
    CoreError::new("run.start_failed")
        .arg("what", what)
        .arg("detail", e)
}

/// Startet `plan.program` mit genau `plan.env` in einem Job-Objekt mit kill-on-close.
/// stdout und stderr sind Pipes, stdin ist leer. Mit `breakaway` verlassen Kindprozesse
/// des Prozesses das Job-Objekt (ein von rclone gestarteter Browser soll bleiben).
pub(crate) fn spawn(plan: &RunPlan, breakaway: bool) -> Result<(Child, Job)> {
    spawn_with(plan, breakaway, Stdio::null())
}

fn spawn_with(plan: &RunPlan, breakaway: bool, stdin: Stdio) -> Result<(Child, Job)> {
    let mut info = ExtendedLimitInfo::new();
    info.limit_kill_on_job_close();
    if breakaway {
        info.limit_silent_breakaway_ok();
    }
    let job = Job::create_with_limit_info(&info).map_err(|e| fail("job", &e))?;
    let mut child = Command::new(&plan.program)
        .args(&plan.args)
        .env_clear()
        .envs(plan.env.iter().map(|(k, v)| (k, v)))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| fail("spawn", &e))?;
    if let Err(e) = job.assign_process(child.as_raw_handle() as isize) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(fail("job", &e));
    }
    Ok((child, job))
}

/// Ergebnis eines abgeschlossenen oder abgebrochenen Aufrufs.
pub struct Captured {
    pub success: bool,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
}

impl Captured {
    /// Letzte nicht leere Zeile von stderr (rclone nennt den Fehler zuletzt).
    pub fn last_error_line(&self) -> String {
        self.stderr
            .lines()
            .rev()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or_default()
            .to_string()
    }
}

/// Sammelt die Ausgabe in einem geteilten Puffer. Ein Kindprozess, der das Pipe-Ende
/// geerbt hat (etwa ein Browser), haelt die Pipe offen: deshalb wird nicht auf EOF gewartet.
struct Drain {
    buf: Arc<Mutex<Vec<u8>>>,
    done: Receiver<()>,
}

fn drain<R: Read + Send + 'static>(r: Option<R>) -> Drain {
    let buf: Arc<Mutex<Vec<u8>>> = Arc::default();
    let (tx, done) = channel();
    let shared = buf.clone();
    std::thread::spawn(move || {
        if let Some(mut r) = r {
            let mut chunk = [0u8; 4096];
            while let Ok(n) = r.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                shared
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .extend_from_slice(&chunk[..n]);
            }
        }
        let _ = tx.send(());
    });
    Drain { buf, done }
}

impl Drain {
    /// Wartet kurz auf das Ende der Pipe und liefert, was bis dahin da ist.
    fn collect(self) -> String {
        let _ = self.done.recv_timeout(Duration::from_secs(2));
        let buf = self.buf.lock().unwrap_or_else(|p| p.into_inner());
        String::from_utf8_lossy(&buf).into_owned()
    }
}

/// Fuehrt den Plan aus und sammelt die Ausgabe. Nach `timeout` wird der ganze
/// Prozessbaum ueber das Job-Objekt beendet; `None` wartet unbegrenzt.
pub(crate) fn run_capture(
    plan: &RunPlan,
    timeout: Option<Duration>,
    breakaway: bool,
) -> Result<Captured> {
    let (child, job) = spawn(plan, breakaway)?;
    capture(child, job, timeout)
}

/// Wie `run_capture`, aber `input` geht ueber stdin an den Prozess (etwa fuer
/// `rclone obscure -`, damit ein Klartext nie als Argument erscheint).
pub fn run_with_stdin(plan: &RunPlan, input: &str, timeout: Option<Duration>) -> Result<Captured> {
    let (mut child, job) = spawn_with(plan, false, Stdio::piped())?;
    if let Some(mut stdin) = child.stdin.take() {
        // Endet der Prozess vorher, scheitert das Schreiben: das Ergebnis zeigt es.
        let _ = stdin.write_all(input.as_bytes());
    }
    capture(child, job, timeout)
}

fn capture(mut child: Child, job: Job, timeout: Option<Duration>) -> Result<Captured> {
    let mut job = Some(job);
    let out = drain(child.stdout.take());
    let err = drain(child.stderr.take());
    let start = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) => {}
            Err(e) => {
                drop(job.take());
                let _ = child.wait();
                return Err(fail("wait", &e));
            }
        }
        if timeout.is_some_and(|t| start.elapsed() >= t) {
            timed_out = true;
            // Schliessen des Job-Objekts beendet den ganzen Baum.
            drop(job.take());
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    // Uebrig gebliebene Kinder im Job enden hier; Breakaway-Kinder sind nicht mehr darin.
    drop(job.take());
    Ok(Captured {
        success: status.is_some_and(|s| s.success()),
        timed_out,
        stdout: out.collect(),
        stderr: err.collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::base_env;
    use crate::testutil::{fake_rclone, test_dir};

    fn alive(pid: u32) -> bool {
        std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
            .unwrap_or(false)
    }

    /// Der Fake startet einen schlafenden Kindprozess und endet sofort.
    fn child_pid_after_run(breakaway: bool) -> u32 {
        let dir = test_dir();
        let record = dir.path().join("record.json");
        let script = dir.path().join("script.json");
        std::fs::write(&script, r#"{"spawn_child": true}"#).unwrap();
        let mut env = base_env(dir.path());
        env.push(("FAKE_RCLONE_SCRIPT".into(), script.display().to_string()));
        env.push(("FAKE_RCLONE_RECORD".into(), record.display().to_string()));
        let plan = RunPlan {
            program: fake_rclone(),
            args: vec!["sync".into()],
            env,
            config_file: None,
            oauth_remotes: vec![],
            display: String::new(),
            run_dir: dir.path().to_path_buf(),
            icon_root: None,
        };
        let cap = run_capture(&plan, Some(Duration::from_secs(10)), breakaway).unwrap();
        assert!(cap.success);
        let rec: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&record).unwrap()).unwrap();
        let pid = rec["child_pid"].as_u64().unwrap() as u32;
        std::thread::sleep(Duration::from_millis(500));
        pid
    }

    #[test]
    fn stdin_reaches_the_process_and_not_the_args() {
        let dir = test_dir();
        let record = dir.path().join("record.json");
        let mut env = base_env(dir.path());
        env.push(("FAKE_RCLONE_RECORD".into(), record.display().to_string()));
        let plan = RunPlan {
            program: fake_rclone(),
            args: vec!["obscure".into(), "-".into()],
            env,
            config_file: None,
            oauth_remotes: vec![],
            display: String::new(),
            run_dir: dir.path().to_path_buf(),
            icon_root: None,
        };
        let cap = run_with_stdin(&plan, "geh eim\n", Some(Duration::from_secs(10))).unwrap();
        assert!(cap.success);
        assert_eq!(cap.stdout.trim(), "OBS(geh eim)");
        let rec = std::fs::read_to_string(&record).unwrap();
        assert!(!rec.contains("geh eim"), "{rec}");
    }

    #[test]
    fn children_die_with_the_job_unless_breakaway() {
        let pid = child_pid_after_run(false);
        assert!(!alive(pid), "Kind haette mit dem Job sterben muessen");
        let pid = child_pid_after_run(true);
        let still = alive(pid);
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        assert!(still, "Kind sollte den Job verlassen haben");
    }
}
