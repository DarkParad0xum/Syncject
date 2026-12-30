//! Lauf eines rclone-Prozesses: JSON-Log lesen, Events senden, Abbruch,
//! Sperren je Job und OAuth-Remote, Verlauf.

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use win32job::Job;

use crate::command::RunPlan;
use crate::joblock::FileLock;
use crate::error::{CoreError, Result};
use crate::paths::AppPaths;
use crate::process;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub bytes: u64,
    pub total_bytes: u64,
    pub transfers: u64,
    pub total_transfers: u64,
    pub checks: u64,
    pub deletes: u64,
    pub errors: u64,
    pub speed: f64,
    pub eta: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Parsed {
    Stats(Stats),
    Log {
        level: String,
        msg: String,
        object: Option<String>,
        size: Option<u64>,
        time: Option<String>,
    },
    Raw(String),
}

fn num(v: &Value, key: &str) -> u64 {
    match v.get(key) {
        Some(n) => n
            .as_u64()
            .or_else(|| n.as_f64().map(|f| f.max(0.0).round() as u64))
            .unwrap_or(0),
        None => 0,
    }
}

/// Eine Zeile von `--use-json-log`. Alles, was kein Objekt mit `msg` ist, bleibt roh.
pub fn parse_line(line: &str) -> Parsed {
    let raw = || Parsed::Raw(line.to_string());
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return raw();
    };
    if let Some(s) = v.get("stats").filter(|s| s.is_object()) {
        return Parsed::Stats(Stats {
            bytes: num(s, "bytes"),
            total_bytes: num(s, "totalBytes"),
            transfers: num(s, "transfers"),
            total_transfers: num(s, "totalTransfers"),
            checks: num(s, "checks"),
            deletes: num(s, "deletes"),
            errors: num(s, "errors"),
            speed: s.get("speed").and_then(Value::as_f64).unwrap_or(0.0),
            eta: s.get("eta").filter(|e| !e.is_null()).map(|_| num(s, "eta")),
        });
    }
    let Some(msg) = v.get("msg").and_then(Value::as_str) else {
        return raw();
    };
    Parsed::Log {
        level: v
            .get("level")
            .and_then(Value::as_str)
            .unwrap_or("info")
            .to_string(),
        msg: msg.to_string(),
        object: v.get("object").and_then(Value::as_str).map(str::to_string),
        size: v.get("size").and_then(Value::as_u64),
        time: v.get("time").and_then(Value::as_str).map(str::to_string),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Ok,
    Failed,
    Cancelled,
    /// Geplanter Lauf, der nicht gestartet wurde; Grund in `RunRecord.reason`.
    Skipped,
}

/// Wer den Lauf ausgeloest hat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Trigger {
    #[default]
    Manual,
    Scheduled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRecord {
    pub run_id: String,
    pub job_id: u32,
    pub started: DateTime<Local>,
    pub ended: DateTime<Local>,
    pub dry_run: bool,
    pub outcome: Outcome,
    pub files: u64,
    pub bytes: u64,
    pub deleted: u64,
    pub errors: u64,
    pub last_error: Option<String>,
    /// Pfad der Log-Datei relativ zum App-Ordner.
    pub log: String,
    pub fingerprint: String,
    #[serde(default)]
    pub trigger: Trigger,
    /// Grund (i18n-Schluessel) bei `Skipped`.
    #[serde(default)]
    pub reason: Option<String>,
}

/// Eine Logzeile fuer die Live-Anzeige. `level` ist das rclone-Level oder `raw`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogLine {
    pub level: String,
    pub msg: String,
    /// Datei oder Ordner, um den es geht.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// Zeitstempel von rclone (RFC 3339, Ortszeit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<String>,
}

impl LogLine {
    pub fn new(level: impl Into<String>, msg: impl Into<String>) -> LogLine {
        LogLine {
            level: level.into(),
            msg: msg.into(),
            object: None,
            size: None,
            time: None,
        }
    }
}

/// So oft gehen Logzeilen hoechstens an die Oberflaeche; die Logdatei bekommt jede sofort.
pub const LINES_EVERY: Duration = Duration::from_millis(200);

/// Sammelt Logzeilen und sendet sie hoechstens alle `LINES_EVERY` als ein `Lines`-Event.
struct Batch<'a> {
    run_id: &'a str,
    on_event: &'a OnEvent,
    pending: Vec<LogLine>,
    last: Option<Instant>,
}

impl Batch<'_> {
    fn push(&mut self, line: LogLine) {
        self.pending.push(line);
        if self.wait() == Some(Duration::ZERO) {
            self.flush();
        }
    }

    /// Wie lange die gepufferten Zeilen noch warten duerfen; `None` ohne Puffer.
    fn wait(&self) -> Option<Duration> {
        if self.pending.is_empty() {
            return None;
        }
        Some(match self.last {
            Some(t) => LINES_EVERY.saturating_sub(t.elapsed()),
            None => Duration::ZERO,
        })
    }

    fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        (self.on_event)(RunEvent::Lines {
            run_id: self.run_id.to_string(),
            lines: std::mem::take(&mut self.pending),
        });
        self.last = Some(Instant::now());
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RunEvent {
    Started {
        run_id: String,
        job_id: u32,
    },
    /// Gebuendelte Logzeilen, hoechstens ein Event je `LINES_EVERY`.
    Lines {
        run_id: String,
        lines: Vec<LogLine>,
    },
    Stats {
        run_id: String,
        stats: Stats,
    },
    Finished {
        record: RunRecord,
    },
}

/// Ein laufender Prozess. `job` haelt das Job-Objekt: Schliessen beendet den ganzen Baum.
struct Active {
    run_id: String,
    job_id: u32,
    remotes: Vec<u32>,
    job: Option<Job>,
    cancelled: Arc<AtomicBool>,
    /// Job-Sperre und `run.lock` im Lauf-Ordner; fallen mit dem Eintrag.
    _locks: (FileLock, Option<FileLock>),
}

#[derive(Default)]
struct State {
    runs: Vec<Active>,
    /// Belegte OAuth-Remotes: rclone rotiert deren Token, zwei Laeufe wuerden sich ueberschreiben.
    remotes: HashSet<u32>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|p| p.into_inner())
}

fn busy(id: u32) -> CoreError {
    CoreError::new("run.remote_busy").arg("remote", id)
}

#[derive(Clone)]
pub struct Runner {
    paths: AppPaths,
    state: Arc<Mutex<State>>,
    /// Reiht Anhaenge an history.jsonl hintereinander.
    history: Arc<Mutex<()>>,
    /// Steht in jedem `RunRecord` dieses Runners.
    trigger: Trigger,
}

/// Gibt den Lauf beim Verlassen von `watch` frei, auch bei einem Panic.
/// Den Lauf-Ordner loescht er nur, wenn die Tokens sicher zurueckgelesen sind.
struct Cleanup<'a> {
    runner: &'a Runner,
    run_id: String,
    run_dir: PathBuf,
    remove_dir: bool,
}

impl Drop for Cleanup<'_> {
    fn drop(&mut self) {
        // Erst freigeben: `run.lock` ist offen und haelt sonst den Ordner fest.
        self.runner.release(&self.run_id);
        if self.remove_dir {
            remove_run_dir(&self.runner.paths, &self.run_dir);
        }
    }
}

/// Tokens der OAuth-Remotes aus der Lauf-Config. Fehler, wenn die Datei nicht
/// lesbar ist oder einem OAuth-Remote das Token fehlt.
pub(crate) fn read_tokens(plan: &RunPlan) -> Result<Vec<(u32, String)>> {
    let Some(conf) = &plan.config_file else {
        return Ok(Vec::new());
    };
    let fail = |detail: &dyn std::fmt::Display| {
        CoreError::new("run.token_readback_failed")
            .arg("path", conf.display())
            .arg("detail", detail)
    };
    let text = std::fs::read_to_string(conf).map_err(|e| fail(&e))?;
    let all = conf_tokens(&text);
    let mut out = Vec::new();
    for id in &plan.oauth_remotes {
        let token = all
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, t)| t.clone())
            .ok_or_else(|| fail(&format!("R{id}: no token")))?;
        out.push((*id, token));
    }
    Ok(out)
}

/// Haelt ein Remote belegt, bis der Guard faellt.
pub struct RemoteGuard {
    state: Arc<Mutex<State>>,
    id: u32,
}

impl Drop for RemoteGuard {
    fn drop(&mut self) {
        lock(&self.state).remotes.remove(&self.id);
    }
}

type OnEvent = Arc<dyn Fn(RunEvent) + Send + Sync>;
type OnToken = Arc<dyn Fn(u32, String) + Send + Sync>;

/// Alles, was der Hintergrund-Thread eines Laufs braucht.
struct Watch {
    run_id: String,
    job_id: u32,
    dry_run: bool,
    fingerprint: String,
    plan: RunPlan,
    child: Child,
    log: std::fs::File,
    log_rel: String,
    started: DateTime<Local>,
    cancelled: Arc<AtomicBool>,
    on_event: OnEvent,
    on_token: OnToken,
}

impl Runner {
    pub fn new(paths: AppPaths) -> Runner {
        Runner {
            paths,
            state: Arc::default(),
            history: Arc::default(),
            trigger: Trigger::Manual,
        }
    }

    /// Runner des geplanten Laufs: seine Laeufe stehen als `scheduled` im Verlauf.
    pub fn scheduled(paths: AppPaths) -> Runner {
        Runner {
            trigger: Trigger::Scheduled,
            ..Runner::new(paths)
        }
    }

    pub fn start(
        &self,
        job_id: u32,
        dry_run: bool,
        fingerprint: String,
        plan: RunPlan,
        on_event: Arc<dyn Fn(RunEvent) + Send + Sync>,
        on_token: Arc<dyn Fn(u32, String) + Send + Sync>,
    ) -> Result<String> {
        let started = Local::now();
        let run_id = format!(
            "{}-{job_id}-{:04x}",
            started.format("%Y%m%d-%H%M%S"),
            rand::random::<u16>()
        );
        let cancelled = Arc::new(AtomicBool::new(false));
        // Derselbe Job in einem anderen Prozess (geplanter Lauf oder App). Vor der internen
        // Sperre und mit kurzem Warten: die App haelt die Datei beim Pruefen einen Augenblick.
        let job_lock = job_lock_with_retry(&self.paths, job_id);
        {
            let mut st = lock(&self.state);
            // Abgelehnt: die Lauf-Config mit dem alten Token darf nicht liegen bleiben,
            // recover_work wuerde sonst ein frischeres Token ueberschreiben.
            let rejected = if st.runs.iter().any(|r| r.job_id == job_id) {
                Some(CoreError::new("run.already_running").arg("job", job_id))
            } else {
                plan.oauth_remotes
                    .iter()
                    .find(|id| st.remotes.contains(id))
                    .map(|id| busy(*id))
            };
            let job_lock = match (rejected, job_lock) {
                (None, Ok(l)) => l,
                (Some(e), _) | (None, Err(e)) => {
                    drop(st);
                    remove_run_dir(&self.paths, &plan.run_dir);
                    return Err(e);
                }
            };
            // Haelt recover_work vom Lauf-Ordner fern. Ohne Ordner (Tests) gibt es keine.
            let run_lock = crate::joblock::try_lock(&plan.run_dir.join(crate::joblock::RUN_LOCK))
                .ok()
                .flatten();
            st.remotes.extend(plan.oauth_remotes.iter().copied());
            st.runs.push(Active {
                run_id: run_id.clone(),
                job_id,
                remotes: plan.oauth_remotes.clone(),
                job: None,
                cancelled: cancelled.clone(),
                _locks: (job_lock, run_lock),
            });
        }

        let log_path = self.paths.job_log(job_id, started);
        let (child, job, log) = match launch(&plan, &log_path) {
            Ok(x) => x,
            Err(e) => {
                self.release(&run_id);
                remove_run_dir(&self.paths, &plan.run_dir);
                return Err(e);
            }
        };
        {
            let mut st = lock(&self.state);
            if let Some(a) = st.runs.iter_mut().find(|a| a.run_id == run_id) {
                if a.cancelled.load(Ordering::SeqCst) {
                    // Abbruch kam vor dem Einhaengen: Schliessen beendet den Prozess.
                    drop(job);
                } else {
                    a.job = Some(job);
                }
            }
        }

        let log_rel = log_path
            .strip_prefix(&self.paths.root)
            .unwrap_or(&log_path)
            .display()
            .to_string();
        // Fuer die App: welches Log gehoert zum laufenden Lauf (geplant, anderer Prozess)?
        let _ = std::fs::write(crate::joblock::run_info_path(&self.paths, job_id), &log_rel);
        let watch = Watch {
            run_id: run_id.clone(),
            job_id,
            dry_run,
            fingerprint,
            plan,
            child,
            log,
            log_rel,
            started,
            cancelled,
            on_event,
            on_token,
        };
        let runner = self.clone();
        std::thread::spawn(move || runner.watch(watch));
        Ok(run_id)
    }

    fn watch(&self, w: Watch) {
        let Watch {
            run_id,
            job_id,
            dry_run,
            fingerprint,
            plan,
            mut child,
            mut log,
            log_rel,
            started,
            cancelled,
            on_event,
            on_token,
        } = w;
        // Laeuft auch bei einem Panic in den Callbacks: Sperren frei, Prozessbaum beendet.
        let mut cleanup = Cleanup {
            runner: self,
            run_id: run_id.clone(),
            run_dir: plan.run_dir.clone(),
            remove_dir: false,
        };
        on_event(RunEvent::Started {
            run_id: run_id.clone(),
            job_id,
        });
        if let Some(mut out) = child.stdout.take() {
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut out, &mut std::io::sink());
            });
        }

        // Ein eigener Thread liest stderr, damit gepufferte Zeilen auch dann rausgehen,
        // wenn rclone eine Weile schweigt.
        let (tx, rx) = mpsc::channel::<String>();
        match child.stderr.take() {
            Some(err) => {
                std::thread::spawn(move || read_lines(err, tx));
            }
            None => drop(tx),
        }

        let mut stats = Stats::default();
        let mut last_error = None;
        // Kopierte desktop.ini: nach dem Lauf Ordnersymbole wirksam machen (lokales Ziel).
        let mut icons: Vec<String> = Vec::new();
        let mut batch = Batch {
            run_id: &run_id,
            on_event: &on_event,
            pending: Vec::new(),
            last: None,
        };
        loop {
            let next = match batch.wait() {
                None => rx.recv().ok(),
                Some(d) => match rx.recv_timeout(d) {
                    Ok(line) => Some(line),
                    Err(RecvTimeoutError::Timeout) => {
                        batch.flush();
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => None,
                },
            };
            let Some(line) = next else {
                break;
            };
            let _ = writeln!(log, "{line}");
            match parse_line(&line) {
                Parsed::Stats(s) => {
                    stats = s.clone();
                    on_event(RunEvent::Stats {
                        run_id: run_id.clone(),
                        stats: s,
                    });
                }
                Parsed::Log { level, msg, object, size, time } => {
                    if level == "error" {
                        last_error = Some(msg.clone());
                    }
                    if let Some(o) = object.as_ref().filter(|o| crate::folder_icons::is_icon_copy(&msg, o)) {
                        icons.push(o.clone());
                    }
                    batch.push(LogLine { level, msg, object, size, time });
                }
                Parsed::Raw(r) if r.trim().is_empty() => {}
                Parsed::Raw(msg) => batch.push(LogLine::new("raw", msg)),
            }
        }
        let status = child.wait();
        if let Some(root) = plan.icon_root.as_ref().filter(|_| !icons.is_empty()) {
            for e in crate::folder_icons::apply(root, &icons) {
                let msg = format!("Ordnersymbol nicht gesetzt: {e}");
                let _ = writeln!(log, "{msg}");
                batch.push(LogLine::new("warning", msg));
            }
        }
        // Alles Gepufferte vor `Finished`.
        batch.flush();
        drop(log);

        let outcome = if cancelled.load(Ordering::SeqCst) {
            Outcome::Cancelled
        } else if status.is_ok_and(|s| s.success()) {
            Outcome::Ok
        } else {
            Outcome::Failed
        };
        let record = RunRecord {
            run_id: run_id.clone(),
            job_id,
            started,
            ended: Local::now(),
            dry_run,
            outcome,
            files: stats.transfers,
            bytes: stats.bytes,
            deleted: stats.deletes,
            errors: stats.errors,
            last_error,
            log: log_rel,
            fingerprint,
            trigger: self.trigger,
            reason: None,
        };
        let appended = {
            let _serial = self.history.lock().unwrap_or_else(|p| p.into_inner());
            crate::history::append(&self.paths.history, &record)
        };
        if let Err(e) = appended {
            on_event(error_line(&run_id, &e));
        }
        // Token zurueckholen, solange das Remote noch gesperrt ist. Klappt das nicht,
        // bleibt der Lauf-Ordner fuer recover_work liegen, sonst ginge ein rotiertes Token verloren.
        match read_tokens(&plan) {
            Ok(tokens) => {
                for (id, token) in tokens {
                    on_token(id, token);
                }
                cleanup.remove_dir = true;
            }
            Err(e) => on_event(error_line(&run_id, &e)),
        }
        drop(cleanup);
        on_event(RunEvent::Finished { record });
    }

    /// Entfernt den Lauf und gibt seine Remotes frei. Ein noch offenes Job-Objekt
    /// faellt dabei und beendet uebrig gebliebene Kindprozesse.
    fn release(&self, run_id: &str) {
        let active = {
            let mut st = lock(&self.state);
            let Some(i) = st.runs.iter().position(|a| a.run_id == run_id) else {
                return;
            };
            let a = st.runs.remove(i);
            for id in &a.remotes {
                st.remotes.remove(id);
            }
            a
        };
        // Erst die Info weg, dann die Sperre: wer die Sperre frei sieht, findet kein altes Log.
        let _ = std::fs::remove_file(crate::joblock::run_info_path(&self.paths, active.job_id));
        drop(active);
    }

    pub fn lock_remote(&self, id: u32) -> Result<RemoteGuard> {
        let mut st = lock(&self.state);
        if !st.remotes.insert(id) {
            return Err(busy(id));
        }
        Ok(RemoteGuard {
            state: self.state.clone(),
            id,
        })
    }

    /// Bricht den Lauf ab: das Job-Objekt wird geschlossen, Windows beendet den ganzen Baum.
    pub fn cancel(&self, run_id: &str) {
        let job = {
            let mut st = lock(&self.state);
            st.runs
                .iter_mut()
                .find(|a| a.run_id == run_id)
                .and_then(|a| {
                    a.cancelled.store(true, Ordering::SeqCst);
                    a.job.take()
                })
        };
        drop(job);
    }

    pub fn running(&self) -> Vec<(String, u32)> {
        lock(&self.state)
            .runs
            .iter()
            .map(|a| (a.run_id.clone(), a.job_id))
            .collect()
    }
}

/// Liest stderr zeilenweise in den Kanal, bis der Prozess die Pipe schliesst.
fn read_lines(err: impl std::io::Read, tx: mpsc::Sender<String>) {
    let mut reader = BufReader::new(err);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&buf);
        if tx
            .send(text.trim_end_matches(['\r', '\n']).to_string())
            .is_err()
        {
            break;
        }
    }
}

fn error_line(run_id: &str, e: &CoreError) -> RunEvent {
    RunEvent::Lines {
        run_id: run_id.to_string(),
        lines: vec![LogLine::new("error", e.to_string())],
    }
}

/// Oeffnet das Log und startet den Prozess (siehe `process::spawn`).
fn launch(plan: &RunPlan, log_path: &Path) -> Result<(Child, Job, std::fs::File)> {
    let fail = |e: &dyn std::fmt::Display| {
        CoreError::new("run.start_failed")
            .arg("what", "log")
            .arg("detail", e)
    };
    if let Some(dir) = log_path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| fail(&e))?;
    }
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .map_err(|e| fail(&e))?;
    let (child, job) = process::spawn(plan, false)?;
    Ok((child, job, log))
}

/// Loescht den Lauf-Ordner, aber nur innerhalb von `work\`.
pub(crate) fn remove_run_dir(paths: &AppPaths, dir: &Path) {
    if dir.starts_with(&paths.work) && dir != paths.work {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// `(remote_id, token)` je Abschnitt `[R<id>]` einer rclone.conf.
fn conf_tokens(text: &str) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    let mut current = None;
    for line in text.lines() {
        let l = line.trim();
        if let Some(section) = l.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            current = section
                .strip_prefix('R')
                .and_then(|n| n.parse::<u32>().ok());
            continue;
        }
        if let (Some(id), Some((k, v))) = (current, l.split_once('=')) {
            let v = v.trim();
            if k.trim() == "token" && !v.is_empty() {
                out.push((id, v.to_string()));
            }
        }
    }
    out
}

/// Neuer Lauf-Ordner `work\<yyyyMMdd-HHmmss>-<8 hex>`.
pub fn new_run_dir(paths: &AppPaths) -> PathBuf {
    let name = format!(
        "{}-{:08x}",
        Local::now().format("%Y%m%d-%H%M%S"),
        rand::random::<u32>()
    );
    let dir = paths.work.join(name);
    // Fehler zeigt sich spaetestens beim Schreiben der Lauf-Config.
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Job-Sperre, bei "belegt" bis zu `LOCK_TRIES` Versuche im Abstand `LOCK_PAUSE`.
fn job_lock_with_retry(paths: &AppPaths, job_id: u32) -> Result<FileLock> {
    for i in 0..LOCK_TRIES {
        if i > 0 {
            std::thread::sleep(LOCK_PAUSE);
        }
        match crate::joblock::try_job(paths, job_id) {
            Ok(Some(l)) => return Ok(l),
            Ok(None) => {}
            Err(e) => return Err(CoreError::new("run.lock_failed").arg("detail", e)),
        }
    }
    Err(CoreError::new("run.already_running").arg("job", job_id))
}

const LOCK_TRIES: u32 = 5;
const LOCK_PAUSE: Duration = Duration::from_millis(30);

/// Juengere Lauf-Ordner fasst `recover_work` nicht an.
pub const RECOVER_MIN_AGE: Duration = Duration::from_secs(10 * 60);

/// Nach einem Absturz: Tokens aus liegengebliebenen Lauf-Configs retten, dann `work\` leeren.
pub fn recover_work(paths: &AppPaths) -> Vec<(u32, String)> {
    let Ok(entries) = std::fs::read_dir(&paths.work) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in entries.flatten() {
        let dir = e.path();
        // Junger Ordner ohne run.lock: ein geplanter Lauf in einem anderen Prozess bereitet
        // gerade vor (Lauf-Config, obscure). Bleibt bis zum naechsten Start der App.
        let fresh = e
            .metadata()
            .and_then(|m| m.created())
            .ok()
            .and_then(|c| c.elapsed().ok())
            .is_some_and(|age| age < RECOVER_MIN_AGE);
        if fresh {
            continue;
        }
        // Laeuft noch (geplanter Lauf in einem anderen Prozess): nicht anfassen.
        let lock = dir.join(crate::joblock::RUN_LOCK);
        if lock.exists() && matches!(crate::joblock::try_lock(&lock), Ok(None)) {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(dir.join("rclone.conf")) {
            out.extend(conf_tokens(&text));
        }
        if dir.is_dir() {
            let _ = std::fs::remove_dir_all(&dir);
        } else {
            let _ = std::fs::remove_file(&dir);
        }
    }
    // Nur wenn leer: laufende Ordner bleiben darin.
    let _ = std::fs::remove_dir(&paths.work);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history;
    use crate::testutil::{fake_rclone, test_dir};
    use serde_json::{json, Value};
    use std::sync::mpsc::{channel, Receiver};
    use std::time::{Duration, Instant};

    const LOG: &str = include_str!("../tests/fixtures/json-log.txt");

    fn real(i: usize) -> &'static str {
        LOG.lines().nth(i).unwrap()
    }

    #[test]
    fn parse_stats_line() {
        // Echte Zeile von rclone 1.76.0 (sync, 2 kopiert, 1 geloescht), eta null.
        let Parsed::Stats(s) = parse_line(real(3)) else {
            panic!("keine Stats")
        };
        assert_eq!(
            s,
            Stats {
                bytes: 13,
                total_bytes: 13,
                transfers: 2,
                total_transfers: 2,
                checks: 1,
                deletes: 1,
                errors: 0,
                speed: 0.0,
                eta: None,
            }
        );
        let line = r#"{"level":"notice","msg":"x","stats":{"bytes":100,"totalBytes":200,"transfers":1,"totalTransfers":2,"checks":3,"deletes":0,"errors":0,"speed":12.5,"eta":4}}"#;
        let Parsed::Stats(s) = parse_line(line) else {
            panic!("keine Stats")
        };
        assert_eq!(s.eta, Some(4));
        assert_eq!(s.speed, 12.5);
        assert_eq!(s.total_bytes, 200);
    }

    #[test]
    fn parse_log_line_with_object() {
        assert_eq!(
            parse_line(real(0)),
            Parsed::Log {
                level: "info".into(),
                msg: "Copied (new)".into(),
                object: Some("b.txt".into()),
                size: Some(6),
                time: Some("2026-11-20T01:28:22.0679337+01:00".into()),
            }
        );
        let Parsed::Log { level, msg, object, .. } = parse_line(real(4)) else {
            panic!("kein Log")
        };
        assert_eq!(level, "error");
        assert_eq!(
            msg,
            "error reading source root directory: directory not found"
        );
        assert!(object.unwrap().starts_with("Local file system at"));
        let Parsed::Log { object, .. } = parse_line(r#"{"level":"notice","msg":"ohne Objekt"}"#)
        else {
            panic!("kein Log")
        };
        assert_eq!(object, None);
    }

    #[test]
    fn parse_garbage_is_raw() {
        for g in [
            "panic: runtime error",
            "{kaputt",
            r#"{"foo":1}"#,
            "[1,2]",
            "",
        ] {
            assert_eq!(parse_line(g), Parsed::Raw(g.to_string()), "{g}");
        }
    }

    // ---- Laeufe mit dem Fake ----

    struct Env {
        _dir: tempfile::TempDir,
        root: PathBuf,
        paths: AppPaths,
    }

    fn env() -> Env {
        let dir = test_dir();
        let root = dir.path().to_path_buf();
        Env {
            paths: AppPaths::at(&root),
            root,
            _dir: dir,
        }
    }

    impl Env {
        /// Lauf-Ordner mit Skript (und optional Lauf-Config) und passender Plan.
        fn plan(&self, script: Value, conf: Option<&str>, oauth: Vec<u32>) -> RunPlan {
            let run_dir = new_run_dir(&self.paths);
            let file = run_dir.join("script.json");
            std::fs::write(&file, script.to_string()).unwrap();
            let config_file = conf.map(|c| {
                let f = run_dir.join("rclone.conf");
                std::fs::write(&f, c).unwrap();
                f
            });
            let mut env = vec![
                ("FAKE_RCLONE_SCRIPT".to_string(), file.display().to_string()),
                (
                    "FAKE_RCLONE_RECORD".to_string(),
                    self.root.join("record.json").display().to_string(),
                ),
            ];
            if let Some(v) = std::env::var_os("SYSTEMROOT") {
                env.push(("SYSTEMROOT".into(), v.to_string_lossy().into_owned()));
            }
            let mut args = vec!["sync".to_string(), "a".into(), "R5:b".into()];
            args.push("--config".into());
            args.push(
                config_file
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            );
            RunPlan {
                program: fake_rclone(),
                args,
                env,
                config_file,
                oauth_remotes: oauth,
                display: "rclone sync".into(),
                run_dir,
                icon_root: None,
            }
        }

        fn record(&self) -> Value {
            let text = std::fs::read_to_string(self.root.join("record.json")).unwrap();
            serde_json::from_str(&text).unwrap()
        }
    }

    type Sink = Arc<dyn Fn(RunEvent) + Send + Sync>;

    fn events() -> (Sink, Receiver<RunEvent>) {
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        (
            Arc::new(move |e| {
                let _ = tx.lock().unwrap().send(e);
            }),
            rx,
        )
    }

    fn no_token() -> Arc<dyn Fn(u32, String) + Send + Sync> {
        Arc::new(|_, _| {})
    }

    /// Sammelt Events bis `Finished`.
    fn until_finished(rx: &Receiver<RunEvent>, within: Duration) -> (Vec<RunEvent>, RunRecord) {
        let end = Instant::now() + within;
        let mut all = Vec::new();
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let e = rx
                .recv_timeout(left)
                .expect("Finished kam nicht rechtzeitig");
            if let RunEvent::Finished { record } = &e {
                let r = record.clone();
                all.push(e);
                return (all, r);
            }
            all.push(e);
        }
    }

    /// Alle Zeilen aus den `Lines`-Events, in Reihenfolge.
    fn lines_of(evs: &[RunEvent]) -> Vec<LogLine> {
        evs.iter()
            .flat_map(|e| match e {
                RunEvent::Lines { lines, .. } => lines.clone(),
                _ => Vec::new(),
            })
            .collect()
    }

    fn lines3() -> Vec<String> {
        vec![
            real(0).to_string(),
            real(2).to_string(),
            real(3).to_string(),
        ]
    }

    #[test]
    fn run_ok_writes_log_and_history() {
        let env = env();
        let runner = Runner::new(env.paths.clone());
        let plan = env.plan(json!({"stderr_lines": lines3(), "exit": 0}), None, vec![]);
        let (sink, rx) = events();
        let run_id = runner
            .start(7, true, "fp-1".into(), plan, sink, no_token())
            .unwrap();

        let id_parts: Vec<&str> = run_id.split('-').collect();
        assert_eq!(id_parts.len(), 4, "{run_id}");
        assert_eq!(id_parts[0].len(), 8);
        assert_eq!(id_parts[1].len(), 6);
        assert_eq!(id_parts[2], "7");
        assert_eq!(id_parts[3].len(), 4);
        assert!(id_parts[3].chars().all(|c| c.is_ascii_hexdigit()));

        let (evs, rec) = until_finished(&rx, Duration::from_secs(10));
        assert_eq!(
            evs[0],
            RunEvent::Started {
                run_id: run_id.clone(),
                job_id: 7
            }
        );
        assert_eq!(
            lines_of(&evs)
                .iter()
                .map(|l| (l.msg.as_str(), l.object.is_some(), l.time.is_some()))
                .collect::<Vec<_>>(),
            vec![("Copied (new)", true, true), ("Deleted", true, true)]
        );
        assert_eq!(lines_of(&evs)[0].object.as_deref(), Some("b.txt"));
        assert_eq!(lines_of(&evs)[0].size, Some(6));
        assert!(evs.iter().all(|e| match e {
            RunEvent::Lines { run_id: r, .. } | RunEvent::Stats { run_id: r, .. } => *r == run_id,
            _ => true,
        }));
        let stats: Vec<&Stats> = evs
            .iter()
            .filter_map(|e| match e {
                RunEvent::Stats { stats, .. } => Some(stats),
                _ => None,
            })
            .collect();
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].transfers, 2);
        assert!(matches!(evs.last(), Some(RunEvent::Finished { .. })));

        assert_eq!(rec.outcome, Outcome::Ok);
        assert_eq!(rec.run_id, run_id);
        assert_eq!(rec.job_id, 7);
        assert!(rec.dry_run);
        assert_eq!(rec.fingerprint, "fp-1");
        assert_eq!(
            (rec.files, rec.bytes, rec.deleted, rec.errors),
            (2, 13, 1, 0)
        );
        assert_eq!(rec.last_error, None);
        assert!(rec.log.starts_with("logs\\7\\"), "{}", rec.log);

        let log = std::fs::read_to_string(env.root.join(&rec.log)).unwrap();
        assert_eq!(log.lines().collect::<Vec<_>>(), lines3());

        let hist = history::for_job(&env.paths.history, 7, 10).unwrap();
        assert_eq!(hist, vec![rec]);
        assert!(runner.running().is_empty());
    }

    #[test]
    fn child_gets_only_plan_env() {
        let env = env();
        let runner = Runner::new(env.paths.clone());
        let plan = env.plan(json!({"exit": 0}), None, vec![]);
        let (sink, rx) = events();
        runner
            .start(1, false, String::new(), plan, sink, no_token())
            .unwrap();
        until_finished(&rx, Duration::from_secs(10));
        let rec = env.record();
        let keys: Vec<String> = rec["env"]
            .as_object()
            .unwrap()
            .keys()
            .map(|k| k.to_uppercase())
            .collect();
        assert!(keys.contains(&"FAKE_RCLONE_SCRIPT".to_string()));
        assert!(!keys.contains(&"PATH".to_string()), "{keys:?}");
        assert!(!keys.contains(&"USERPROFILE".to_string()), "{keys:?}");
        assert_eq!(rec["args"][0], "sync");
    }

    #[test]
    fn recover_work_keeps_dir_with_held_run_lock() {
        let env = env();
        let busy = env.paths.work.join("busy");
        std::fs::create_dir_all(&busy).unwrap();
        std::fs::write(busy.join("rclone.conf"), "[R7]
type = drive
token = {\"a\":1}
").unwrap();
        let held = crate::joblock::try_lock(&busy.join(crate::joblock::RUN_LOCK))
            .unwrap()
            .unwrap();
        let tokens = recover_work(&env.paths);
        assert!(tokens.is_empty(), "Token eines laufenden Laufs: {tokens:?}");
        assert!(busy.join("rclone.conf").exists());
        drop(held);
    }

    #[test]
    fn recover_work_keeps_fresh_dir_without_lock() {
        // Ein geplanter Lauf in einem anderen Prozess bereitet gerade vor: Ordner und
        // Lauf-Config sind da, run.lock noch nicht.
        let env = env();
        let fresh = new_run_dir(&env.paths);
        std::fs::write(fresh.join("rclone.conf"), "[R7]
type = drive
token = {\"a\":1}
").unwrap();
        let tokens = recover_work(&env.paths);
        assert!(tokens.is_empty());
        assert!(fresh.join("rclone.conf").exists());
    }

    #[test]
    fn recover_work_removes_orphans() {
        let env = env();
        let old = env.paths.work.join("old");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("rclone.conf"), "[R7]
type = drive
token = {\"a\":1}
").unwrap();
        // run.lock eines beendeten Laufs: Datei da, aber niemand haelt sie
        std::fs::write(old.join(crate::joblock::RUN_LOCK), "").unwrap();
        crate::testutil::age_dir(&old);
        let tokens = recover_work(&env.paths);
        assert_eq!(tokens.len(), 1);
        assert!(!old.exists());
    }

    #[test]
    fn runner_rejects_job_held_by_other_lock() {
        let env = env();
        let runner = Runner::new(env.paths.clone());
        let held = crate::joblock::try_job(&env.paths, 3).unwrap().unwrap();
        let plan = env.plan(json!({}), None, vec![]);
        let run_dir = plan.run_dir.clone();
        let (sink, _rx) = events();
        let e = runner
            .start(3, false, String::new(), plan, sink, no_token())
            .unwrap_err();
        assert_eq!(e.key, "run.already_running");
        assert!(!run_dir.exists());
        drop(held);
    }

    #[test]
    fn runner_waits_briefly_for_a_lock_that_is_released() {
        // Jemand haelt die Sperre nur einen Augenblick (die App prueft "laeuft geplant?").
        let env = env();
        let runner = Runner::new(env.paths.clone());
        let plan = env.plan(json!({}), None, vec![]);
        let (sink, rx) = events();
        let held = crate::joblock::try_job(&env.paths, 3).unwrap().unwrap();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            drop(held);
        });
        runner
            .start(3, false, String::new(), plan, sink, no_token())
            .expect("Sperre war nur kurz belegt");
        until_finished(&rx, Duration::from_secs(10));
        t.join().unwrap();
    }

    #[test]
    fn runner_holds_job_and_run_lock_while_running() {
        let env = env();
        let runner = Runner::new(env.paths.clone());
        let plan = env.plan(json!({"stderr_lines": ["a", "b", "c"], "delay_ms": 600}), None, vec![]);
        let run_dir = plan.run_dir.clone();
        let (sink, rx) = events();
        runner
            .start(3, false, String::new(), plan, sink, no_token())
            .unwrap();
        assert!(crate::joblock::is_held(&env.paths, 3));
        let log = crate::joblock::running_log(&env.paths, 3).expect("Log des laufenden Laufs");
        assert!(log.starts_with("logs\\3\\") && log.ends_with(".log"), "{log}");
        assert!(matches!(
            crate::joblock::try_lock(&run_dir.join(crate::joblock::RUN_LOCK)),
            Ok(None)
        ));
        until_finished(&rx, Duration::from_secs(10));
        assert!(!crate::joblock::is_held(&env.paths, 3));
        assert_eq!(crate::joblock::running_log(&env.paths, 3), None);
        assert!(!env.paths.locks.join("job-3.run").exists());
        assert!(!run_dir.exists());
    }

    #[test]
    fn copied_desktop_ini_gets_folder_icon_attributes() {
        use std::os::windows::fs::MetadataExt;
        let env = env();
        let runner = Runner::new(env.paths.clone());
        let target = env.root.join("ziel");
        std::fs::create_dir_all(target.join("Tools")).unwrap();
        std::fs::write(target.join("Tools").join("desktop.ini"), "[.ShellClassInfo]").unwrap();
        let line = r#"{"level":"info","msg":"Copied (new)","object":"Tools/desktop.ini"}"#;
        let mut plan = env.plan(json!({"stderr_lines": [line]}), None, vec![]);
        plan.icon_root = Some(target.clone());
        let (sink, rx) = events();
        runner.start(3, false, String::new(), plan, sink, no_token()).unwrap();
        until_finished(&rx, Duration::from_secs(10));
        let a = std::fs::metadata(target.join("Tools")).unwrap().file_attributes();
        assert!(a & 0x1 != 0, "Ordner schreibgeschuetzt");
        let f = std::fs::metadata(target.join("Tools").join("desktop.ini")).unwrap().file_attributes();
        assert!(f & 0x2 != 0 && f & 0x4 != 0, "desktop.ini versteckt und System");
        std::process::Command::new("attrib").args(["-h", "-s"]).arg(target.join("Tools").join("desktop.ini")).status().unwrap();
        std::process::Command::new("attrib").arg("-r").arg(target.join("Tools")).status().unwrap();
    }

    #[test]
    fn run_failed_keeps_last_error() {
        let env = env();
        let runner = Runner::new(env.paths.clone());
        let err1 = r#"{"level":"error","msg":"erster Fehler"}"#;
        let err2 = r#"{"level":"error","msg":"permission denied","object":"a.txt"}"#;
        let plan = env.plan(
            json!({"stderr_lines": [err1, err2, real(0), "kein json"], "exit": 1}),
            None,
            vec![],
        );
        let (sink, rx) = events();
        runner
            .start(3, false, String::new(), plan, sink, no_token())
            .unwrap();
        let (evs, rec) = until_finished(&rx, Duration::from_secs(10));
        assert_eq!(rec.outcome, Outcome::Failed);
        assert_eq!(rec.last_error.as_deref(), Some("permission denied"));
        assert!(lines_of(&evs).contains(&LogLine::new("raw", "kein json")));
    }

    #[test]
    fn many_lines_are_batched_but_all_logged() {
        let env = env();
        let runner = Runner::new(env.paths.clone());
        const N: usize = 100_000;
        let lines: Vec<&str> = (0..N).map(|_| real(0)).collect();
        let plan = env.plan(json!({"stderr_lines": lines, "exit": 0}), None, vec![]);
        let (sink, rx) = events();
        runner
            .start(8, false, String::new(), plan, sink, no_token())
            .unwrap();
        let (evs, rec) = until_finished(&rx, Duration::from_secs(120));
        let batches = evs
            .iter()
            .filter(|e| matches!(e, RunEvent::Lines { .. }))
            .count();
        assert!(batches < 1000, "{batches} Lines-Events");
        assert_eq!(lines_of(&evs).len(), N);
        let log = std::fs::read_to_string(env.root.join(&rec.log)).unwrap();
        assert_eq!(log.lines().count(), N);
    }

    #[test]
    fn buffered_lines_go_out_while_rclone_is_quiet() {
        let env = env();
        let runner = Runner::new(env.paths.clone());
        // Zwei Zeilen auf einmal, dann 3 s Ruhe: die zweite wartet im Puffer.
        let two = format!("{}\n{}", real(0), real(0));
        let plan = env.plan(
            json!({"stderr_lines": [two, real(0)], "delay_ms": 3000}),
            None,
            vec![],
        );
        let (sink, rx) = events();
        let run_id = runner
            .start(6, false, String::new(), plan, sink, no_token())
            .unwrap();
        let mut got = 0;
        let mut end = None;
        while got < 2 {
            let left = end.map_or(Duration::from_secs(10), |e: Instant| {
                e.saturating_duration_since(Instant::now())
            });
            if let RunEvent::Lines { lines, .. } =
                rx.recv_timeout(left).expect("Zeile kam nicht rechtzeitig")
            {
                got += lines.len();
                // Ab der ersten Zeile: die gepufferte kommt nach LINES_EVERY, nicht erst mit der dritten.
                end.get_or_insert(Instant::now() + Duration::from_millis(1500));
            }
        }
        runner.cancel(&run_id);
        until_finished(&rx, Duration::from_secs(10));
    }

    fn process_alive(pid: u64) -> bool {
        let out = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
    }

    #[test]
    fn cancel_kills_process() {
        let env = env();
        let runner = Runner::new(env.paths.clone());
        let lines: Vec<String> = (0..20).map(|_| real(0).to_string()).collect();
        let plan = env.plan(
            json!({"stderr_lines": lines, "delay_ms": 500, "exit": 0, "spawn_child": true}),
            None,
            vec![],
        );
        let (sink, rx) = events();
        let run_id = runner
            .start(4, false, String::new(), plan, sink, no_token())
            .unwrap();
        // Warten auf die erste Zeile: dann laeuft der Fake sicher samt Kind.
        loop {
            let e = rx.recv_timeout(Duration::from_secs(10)).unwrap();
            if matches!(e, RunEvent::Lines { .. }) {
                break;
            }
        }
        let rec = env.record();
        let pid = rec["pid"].as_u64().unwrap();
        let child = rec["child_pid"].as_u64().unwrap();
        assert!(process_alive(child));
        assert_eq!(runner.running(), vec![(run_id.clone(), 4)]);

        let t = Instant::now();
        runner.cancel(&run_id);
        let (_, rec) = until_finished(&rx, Duration::from_secs(3));
        assert!(t.elapsed() < Duration::from_secs(3));
        assert_eq!(rec.outcome, Outcome::Cancelled);
        assert!(!process_alive(pid), "rclone-fake laeuft noch");
        assert!(!process_alive(child), "Kindprozess laeuft noch");
        assert!(runner.running().is_empty());
    }

    #[test]
    fn same_job_twice_is_rejected() {
        let env = env();
        let runner = Runner::new(env.paths.clone());
        let slow = json!({"stderr_lines": [real(0), real(0)], "delay_ms": 1500});
        let (sink, rx) = events();
        let run_id = runner
            .start(
                9,
                false,
                String::new(),
                env.plan(slow.clone(), None, vec![]),
                sink.clone(),
                no_token(),
            )
            .unwrap();
        let rejected = env.plan(slow, Some("[R5]\ntoken = {\"alt\":1}\n"), vec![]);
        let rejected_dir = rejected.run_dir.clone();
        let e = runner
            .start(9, false, String::new(), rejected, sink, no_token())
            .unwrap_err();
        assert_eq!(e.key, "run.already_running");
        assert!(!rejected_dir.exists(), "abgelehnter Lauf-Ordner liegt noch");
        runner.cancel(&run_id);
        until_finished(&rx, Duration::from_secs(5));
    }

    #[test]
    fn second_run_on_oauth_remote_is_rejected() {
        let env = env();
        let runner = Runner::new(env.paths.clone());
        let slow = json!({"stderr_lines": [real(0), real(0)], "delay_ms": 1500});
        let conf = "[R5]\ntype = onedrive\ntoken = {\"a\":1}\n";
        let (sink, rx) = events();
        let run_id = runner
            .start(
                1,
                false,
                String::new(),
                env.plan(slow.clone(), Some(conf), vec![5]),
                sink.clone(),
                no_token(),
            )
            .unwrap();
        let rejected = env.plan(slow.clone(), Some(conf), vec![5]);
        let rejected_dir = rejected.run_dir.clone();
        let e = runner
            .start(2, false, String::new(), rejected, sink.clone(), no_token())
            .unwrap_err();
        assert_eq!(e.key, "run.remote_busy");
        assert_eq!(e.args.get("remote").map(String::as_str), Some("5"));
        assert!(!rejected_dir.exists(), "alte Lauf-Config liegt noch");
        let e = runner.lock_remote(5).err().expect("Remote 5 ist belegt");
        assert_eq!(e.key, "run.remote_busy");
        // Ein anderer Job ohne OAuth-Remote darf parallel laufen.
        let other = runner
            .start(
                3,
                false,
                String::new(),
                env.plan(json!({}), None, vec![]),
                sink,
                no_token(),
            )
            .unwrap();
        runner.cancel(&run_id);
        runner.cancel(&other);
        until_finished(&rx, Duration::from_secs(5));
        until_finished(&rx, Duration::from_secs(5));
        // Nach dem Lauf ist das Remote wieder frei.
        let guard = runner.lock_remote(5).unwrap();
        let (sink, _rx) = events();
        let e = runner
            .start(
                1,
                false,
                String::new(),
                env.plan(slow, Some(conf), vec![5]),
                sink,
                no_token(),
            )
            .unwrap_err();
        assert_eq!(e.key, "run.remote_busy");
        drop(guard);
        runner.lock_remote(5).unwrap();
    }

    #[test]
    fn panic_in_callback_releases_run_and_kills_process() {
        let env = env();
        let runner = Runner::new(env.paths.clone());
        let lines: Vec<String> = (0..20).map(|_| real(0).to_string()).collect();
        let conf = "[R5]\ntype = onedrive\ntoken = {\"a\":1}\n";
        let plan = env.plan(
            json!({"stderr_lines": lines, "delay_ms": 500, "spawn_child": true}),
            Some(conf),
            vec![5],
        );
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        let sink: Sink = Arc::new(move |e| {
            if matches!(e, RunEvent::Lines { .. }) {
                let _ = tx.lock().unwrap().send(());
                panic!("Callback faellt um");
            }
        });
        runner
            .start(2, false, String::new(), plan, sink, no_token())
            .unwrap();
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let rec = env.record();
        let pids = [
            rec["pid"].as_u64().unwrap(),
            rec["child_pid"].as_u64().unwrap(),
        ];
        let end = Instant::now() + Duration::from_secs(3);
        while !runner.running().is_empty() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(runner.running().is_empty());
        for pid in pids {
            let end = Instant::now() + Duration::from_secs(3);
            while process_alive(pid) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(!process_alive(pid), "Prozess {pid} laeuft noch");
        }
        drop(runner.lock_remote(5).expect("Remote 5 wieder frei"));
        let (sink, rx) = events();
        runner
            .start(
                2,
                false,
                String::new(),
                env.plan(json!({}), None, vec![]),
                sink,
                no_token(),
            )
            .expect("gleicher Job darf wieder starten");
        until_finished(&rx, Duration::from_secs(10));
    }

    #[test]
    fn failed_token_readback_keeps_run_dir() {
        let env = env();
        let runner = Runner::new(env.paths.clone());
        let mut plan = env.plan(json!({}), None, vec![]);
        // Ein Ordner statt der Datei: das Zuruecklesen schlaegt fehl.
        let conf = plan.run_dir.join("rclone.conf");
        std::fs::create_dir_all(&conf).unwrap();
        plan.config_file = Some(conf);
        plan.oauth_remotes = vec![5];
        let run_dir = plan.run_dir.clone();
        let (sink, rx) = events();
        let tokens = Arc::new(Mutex::new(Vec::<(u32, String)>::new()));
        let t2 = tokens.clone();
        let on_token: Arc<dyn Fn(u32, String) + Send + Sync> =
            Arc::new(move |id, tok| t2.lock().unwrap().push((id, tok)));
        runner
            .start(1, false, String::new(), plan, sink, on_token)
            .unwrap();
        let (evs, _) = until_finished(&rx, Duration::from_secs(10));
        assert!(
            run_dir.exists(),
            "Lauf-Ordner muss fuer recover_work bleiben"
        );
        assert!(tokens.lock().unwrap().is_empty());
        assert!(lines_of(&evs)
            .iter()
            .any(|l| l.level == "error" && l.msg.starts_with("run.token_readback_failed")));
        assert!(runner.running().is_empty());
        drop(runner.lock_remote(5).unwrap());
    }

    #[test]
    fn oauth_token_is_read_back_and_run_dir_removed() {
        let env = env();
        let runner = Runner::new(env.paths.clone());
        let conf = "[R5]\ntype = onedrive\ntoken = {\"alt\":1}\n\n[R6]\ntype = onedrive\ntoken = {\"r6\":1}\n";
        let plan = env.plan(
            json!({"rewrite_config": {"token": "NEU"}}),
            Some(conf),
            vec![5],
        );
        let run_dir = plan.run_dir.clone();
        assert!(run_dir.starts_with(&env.paths.work));
        let (sink, rx) = events();
        let tokens = Arc::new(Mutex::new(Vec::new()));
        let t2 = tokens.clone();
        let on_token: Arc<dyn Fn(u32, String) + Send + Sync> =
            Arc::new(move |id, tok| t2.lock().unwrap().push((id, tok)));
        runner
            .start(1, false, String::new(), plan, sink, on_token)
            .unwrap();
        let (_, rec) = until_finished(&rx, Duration::from_secs(10));
        assert_eq!(rec.outcome, Outcome::Ok);
        // Nur die OAuth-Remotes des Plans, nicht jeder Abschnitt der Datei.
        assert_eq!(*tokens.lock().unwrap(), vec![(5, "NEU".to_string())]);
        assert!(!run_dir.exists());
    }

    #[test]
    fn missing_token_detail_is_technical() {
        let env = env();
        let plan = env.plan(json!({}), Some("[R5]\ntype = onedrive\n"), vec![5]);
        let e = read_tokens(&plan).unwrap_err();
        assert_eq!(e.key, "run.token_readback_failed");
        assert_eq!(e.args["detail"], "R5: no token");
    }

    #[test]
    fn new_run_dir_is_unique_under_work() {
        let env = env();
        let a = new_run_dir(&env.paths);
        let b = new_run_dir(&env.paths);
        assert!(a.is_dir() && b.is_dir());
        assert_ne!(a, b);
        assert_eq!(a.parent().unwrap(), env.paths.work);
    }

    #[test]
    fn recover_work_returns_tokens_and_wipes() {
        let env = env();
        assert!(recover_work(&env.paths).is_empty());
        let a = new_run_dir(&env.paths);
        let b = new_run_dir(&env.paths);
        std::fs::write(
            a.join("rclone.conf"),
            "[R5]\ntype = onedrive\ntoken = {\"access_token\":\"A\"}\n\n[R7]\ntype = drive\nclient_id = x\ntoken = {\"t\":7}\n",
        )
        .unwrap();
        std::fs::write(b.join("known_hosts_3"), "x").unwrap();
        crate::testutil::age_dir(&a);
        crate::testutil::age_dir(&b);
        let mut got = recover_work(&env.paths);
        got.sort();
        assert_eq!(
            got,
            vec![
                (5, r#"{"access_token":"A"}"#.to_string()),
                (7, r#"{"t":7}"#.to_string())
            ]
        );
        assert!(!env.paths.work.exists());
    }

    #[test]
    fn events_serialize_with_type_tag() {
        let v = serde_json::to_value(RunEvent::Started {
            run_id: "r".into(),
            job_id: 2,
        })
        .unwrap();
        assert_eq!(v, json!({"type": "started", "runId": "r", "jobId": 2}));
    }
}
