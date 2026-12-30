//! Stellt rclone fuer Tests nach. Gesteuert ueber eine JSON-Datei:
//! `FAKE_RCLONE_SCRIPT` oder `fake-rclone.json` neben der exe.
//! `FAKE_RCLONE_RECORD` bekommt argv, Umgebung und Prozess-IDs.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Default, Deserialize)]
#[serde(default)]
struct Script {
    version: String,
    stdout: String,
    stderr_lines: Vec<String>,
    delay_ms: u64,
    exit: i32,
    rewrite_config: Option<Rewrite>,
    /// Startet einen schlafenden Kindprozess (prueft den Abbruch des ganzen Baums).
    spawn_child: bool,
    /// Wie `FAKE_RCLONE_RECORD`, aber aus dem Skript (fuer Aufrufe mit minimaler Umgebung).
    record: Option<PathBuf>,
}

#[derive(Deserialize)]
struct Rewrite {
    token: String,
}

#[derive(Serialize)]
struct Record {
    args: Vec<String>,
    env: BTreeMap<String, String>,
    pid: u32,
    child_pid: Option<u32>,
}

fn script_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("FAKE_RCLONE_SCRIPT") {
        return Some(PathBuf::from(p));
    }
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.join("fake-rclone.json"))
}

fn load_script() -> Script {
    script_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Erstes Positionsargument, der Wert von `--config` zaehlt nicht.
fn command(args: &[String]) -> Option<&str> {
    let mut skip = false;
    for a in args {
        if skip {
            skip = false;
            continue;
        }
        if a == "--config" {
            skip = true;
            continue;
        }
        if !a.starts_with('-') {
            return Some(a);
        }
    }
    None
}

fn config_file(args: &[String]) -> Option<PathBuf> {
    let i = args.iter().position(|a| a == "--config")?;
    args.get(i + 1).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn rewrite_token(file: &PathBuf, token: &str) {
    let Ok(text) = std::fs::read_to_string(file) else {
        return;
    };
    let out: Vec<String> = text
        .lines()
        .map(|l| {
            if l.trim_start().starts_with("token =") {
                format!("token = {token}")
            } else {
                l.to_string()
            }
        })
        .collect();
    let _ = std::fs::write(file, out.join("\n") + "\n");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = command(&args).map(str::to_string);

    if cmd.as_deref() == Some("sleep") {
        std::thread::sleep(Duration::from_secs(30));
        return;
    }

    let script = load_script();

    let child_pid = if script.spawn_child {
        std::env::current_exe().ok().and_then(|exe| {
            Command::new(exe)
                .arg("sleep")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .ok()
                .map(|c| c.id())
        })
    } else {
        None
    };

    let record_path = std::env::var_os("FAKE_RCLONE_RECORD")
        .map(PathBuf::from)
        .or(script.record.clone());
    if let Some(rec) = record_path {
        let record = Record {
            args: args.clone(),
            env: std::env::vars().collect(),
            pid: std::process::id(),
            child_pid,
        };
        let _ = std::fs::write(rec, serde_json::to_string(&record).unwrap_or_default());
    }

    match cmd.as_deref() {
        Some("obscure") => {
            let mut input = String::new();
            let _ = std::io::stdin().read_to_string(&mut input);
            let plain = input.trim_end_matches(['\r', '\n']);
            println!("OBS({plain})");
            return;
        }
        Some("version") => {
            println!("rclone v{}", script.version);
            println!("- os/version: fake");
            return;
        }
        Some("rc") | Some("config") => {
            print!("{}", script.stdout);
            return;
        }
        _ => {}
    }

    print!("{}", script.stdout);
    let _ = std::io::stdout().flush();
    let mut err = std::io::stderr();
    for (i, line) in script.stderr_lines.iter().enumerate() {
        if i > 0 && script.delay_ms > 0 {
            std::thread::sleep(Duration::from_millis(script.delay_ms));
        }
        let _ = writeln!(err, "{line}");
        let _ = err.flush();
    }
    if let (Some(rw), Some(file)) = (&script.rewrite_config, config_file(&args)) {
        rewrite_token(&file, &rw.token);
    }
    std::process::exit(script.exit);
}
