// Probelauf-Bericht aus dem rclone-JSON-Log und die Freigabe fuer `sync`.
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use serde::Serialize;

use crate::error::{CoreError, Result};
use crate::model::{Job, Mode};
use crate::runner::{parse_line, Parsed};

/// Hoechstzahl der Eintraege je Liste im Bericht; die Zaehler zaehlen trotzdem alles.
pub const REPORT_LIMIT: usize = 1000;

/// rclone meldet im Probelauf "Skipped copy as --dry-run is set (size N)" (Level notice).
const MSG_WOULD_COPY: &str = "Skipped copy as --dry-run is set";
/// ... und "Skipped delete as --dry-run is set (size N)". Andere "Skipped ..."-Zeilen
/// (Zeitstempel von Ordnern, Ordner anlegen/entfernen) zaehlen weder als Kopie noch als Loeschung.
const MSG_WOULD_DELETE: &str = "Skipped delete as --dry-run is set";
/// Am Ende eines fehlgeschlagenen Versuchs: "Attempt 1/3 failed with ...".
const MSG_ATTEMPT_FAILED_PREFIX: &str = "Attempt ";
/// Bei IO-Fehlern loescht rclone nichts: "not deleting files as there were IO errors"
/// (ebenso "not deleting directories ...").
const MSG_NOT_DELETING: &str = "not deleting";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DryRunReport {
    pub transfer_count: u64,
    pub delete_count: u64,
    pub error_count: u64,
    pub transfers: Vec<String>,
    pub deletes: Vec<String>,
    pub errors: Vec<String>,
    /// rclone hat das Loeschen wegen IO-Fehlern ausgelassen: die Loeschliste ist unvollstaendig.
    pub deletes_suppressed: bool,
}

fn push_capped(list: &mut Vec<String>, entry: String) {
    if list.len() < REPORT_LIMIT {
        list.push(entry);
    }
}

/// Passt auf "Attempt <n>/<m> failed ...".
fn is_attempt_failed(msg: &str) -> bool {
    let Some(rest) = msg.strip_prefix(MSG_ATTEMPT_FAILED_PREFIX) else {
        return false;
    };
    let Some((n, rest)) = rest.split_once('/') else {
        return false;
    };
    let m_len = rest.bytes().take_while(u8::is_ascii_digit).count();
    !n.is_empty()
        && n.bytes().all(|b| b.is_ascii_digit())
        && m_len > 0
        && rest[m_len..].starts_with(" failed")
}

/// rclone-Level, die einen Fehler bedeuten (critical z. B. bei "Failed to create file system").
fn is_error_level(level: &str) -> bool {
    matches!(level, "error" | "critical" | "alert" | "emergency")
}

/// Liest das Log zeilenweise (nie ganz im Speicher). Zeilen, die kein JSON sind, werden
/// ignoriert. Wiederholt rclone einen Versuch, zaehlt nur der letzte: nach einer
/// "Attempt n/m failed"-Zeile beginnt der Bericht beim naechsten Eintrag von vorn.
pub fn analyze(log: &Path) -> Result<DryRunReport> {
    let io_err = |e: std::io::Error| {
        CoreError::new("dryrun.log_unreadable")
            .arg("path", log.display())
            .arg("detail", e)
    };
    let file = File::open(log).map_err(io_err)?;
    let mut report = DryRunReport::default();
    let mut pending_marker: Option<String> = None;
    for line in BufReader::new(file).lines() {
        let line = line.map_err(io_err)?;
        let Parsed::Log { level, msg, object, .. } = parse_line(&line) else {
            continue;
        };
        let is_error = is_error_level(&level);
        if is_error && is_attempt_failed(&msg) {
            pending_marker = Some(msg);
            continue;
        }
        let is_copy = msg.starts_with(MSG_WOULD_COPY);
        let is_delete = msg.starts_with(MSG_WOULD_DELETE);
        let is_suppressed = msg.starts_with(MSG_NOT_DELETING);
        if !(is_copy || is_delete || is_error || is_suppressed) {
            continue;
        }
        if pending_marker.take().is_some() {
            report = DryRunReport::default();
        }
        if is_suppressed {
            report.deletes_suppressed = true;
        }
        if is_error {
            report.error_count += 1;
            push_capped(&mut report.errors, msg);
        } else if is_copy {
            report.transfer_count += 1;
            push_capped(&mut report.transfers, object.unwrap_or(msg));
        } else if is_delete {
            report.delete_count += 1;
            push_capped(&mut report.deletes, object.unwrap_or(msg));
        }
    }
    if let Some(marker) = pending_marker {
        report.error_count += 1;
        push_capped(&mut report.errors, marker);
    }
    Ok(report)
}

/// Probelauf und `copy` duerfen immer; `sync` nur mit Freigabe fuer genau diesen Fingerabdruck.
pub fn can_start(job: &Job, current_fp: &str, dry_run: bool) -> bool {
    dry_run || job.mode == Mode::Copy || job.approved.as_deref() == Some(current_fp)
}

/// Gibt den Job fuer den Fingerabdruck frei. Fehler im Probelauf blockieren das, solange
/// der Nutzer sie nicht ausdruecklich akzeptiert.
pub fn approve(
    job: &mut Job,
    fingerprint: &str,
    report: &DryRunReport,
    accept_errors: bool,
) -> Result<()> {
    if report.error_count > 0 && !accept_errors {
        return Err(CoreError::new("dryrun.has_errors").arg("count", report.error_count));
    }
    job.approved = Some(fingerprint.to_string());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Endpoint;
    use crate::testutil::test_dir;
    use std::collections::BTreeMap;
    use std::io::Write;
    use std::time::Instant;

    fn job(mode: Mode, approved: Option<&str>) -> Job {
        Job {
            id: 1,
            name: "Test".into(),
            source: Endpoint {
                remote: None,
                path: "D:\\a".into(),
            },
            target: Endpoint {
                remote: None,
                path: "D:\\b".into(),
            },
            mode,
            flags: BTreeMap::new(),
            secret_flags: BTreeMap::new(),
            approved: approved.map(str::to_string),
            group: None,
            schedule: None,
            skip_system: false,
            enabled: true,
        }
    }

    fn copy_line(name: &str) -> String {
        format!(
            "{{\"level\":\"notice\",\"msg\":\"Skipped copy as --dry-run is set (size 5)\",\"skipped\":\"copy\",\"size\":5,\"object\":\"{name}\"}}"
        )
    }

    #[test]
    fn report_from_real_dryrun_log() {
        let log = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/dryrun.log");
        let r = analyze(&log).unwrap();
        assert_eq!(r.transfer_count, 4);
        let mut t = r.transfers.clone();
        t.sort();
        assert_eq!(t, ["changed.txt", "locked.txt", "new1.txt", "sub/new2.txt"]);
        assert_eq!(r.delete_count, 2);
        let mut d = r.deletes.clone();
        d.sort();
        assert_eq!(d, ["extra.txt", "sub/extra2.txt"]);
        assert_eq!(r.error_count, 2);
        assert!(r.errors[0].contains("noaccess"), "{:?}", r.errors);
        assert!(!r.deletes_suppressed);
    }

    #[test]
    fn suppressed_deletes_from_real_retry_log() {
        // Echte Ausgabe von rclone 1.76.0: IO-Fehler beim Lesen, rclone loescht nichts.
        let log = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/dryrun-retry.log");
        let r = analyze(&log).unwrap();
        assert!(r.deletes_suppressed);
        assert_eq!(r.delete_count, 0);
        assert_eq!(r.transfer_count, 4);
    }

    #[test]
    fn report_serializes_camel_case() {
        let r = DryRunReport {
            deletes_suppressed: true,
            ..Default::default()
        };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["deletesSuppressed"], true);
        assert_eq!(v["transferCount"], 0);
    }

    #[test]
    fn report_caps_lists_but_counts_all() {
        let dir = test_dir();
        let log = dir.path().join("big.log");
        let mut f = std::io::BufWriter::new(File::create(&log).unwrap());
        for i in 0..100_000 {
            writeln!(f, "{}", copy_line(&format!("datei{i}.txt"))).unwrap();
        }
        f.flush().unwrap();
        drop(f);
        let start = Instant::now();
        let r = analyze(&log).unwrap();
        assert!(start.elapsed().as_secs_f64() < 2.0, "{:?}", start.elapsed());
        assert_eq!(r.transfer_count, 100_000);
        assert_eq!(r.transfers.len(), REPORT_LIMIT);
        assert_eq!(r.transfers[0], "datei0.txt");
    }

    #[test]
    fn non_json_lines_are_ignored_and_retries_count_once() {
        let dir = test_dir();
        let log = dir.path().join("retry.log");
        let text = format!(
            "kein json\n{}\n{{\"level\":\"error\",\"msg\":\"boom\"}}\n{{\"level\":\"error\",\"msg\":\"Attempt 1/3 failed with 1 errors and: boom\"}}\n\n{}\n{}\n",
            copy_line("a.txt"),
            copy_line("a.txt"),
            copy_line("b.txt"),
        );
        std::fs::write(&log, text).unwrap();
        let r = analyze(&log).unwrap();
        assert_eq!(r.transfer_count, 2);
        assert_eq!(r.transfers, ["a.txt", "b.txt"]);
        assert_eq!(r.error_count, 0);
    }

    #[test]
    fn critical_counts_as_error_and_blocks_approval() {
        let dir = test_dir();
        let log = dir.path().join("crit.log");
        std::fs::write(
            &log,
            "{\"level\":\"critical\",\"msg\":\"Failed to create file system for nope:x\"}
",
        )
        .unwrap();
        let r = analyze(&log).unwrap();
        assert_eq!(r.error_count, 1);
        let mut j = job(Mode::Sync, None);
        let e = approve(&mut j, "fp", &r, false).unwrap_err();
        assert_eq!(e.key, "dryrun.has_errors");
    }

    #[test]
    fn final_attempt_marker_counts_as_error() {
        let dir = test_dir();
        let log = dir.path().join("final.log");
        let text = format!(
            "{}
{{\"level\":\"error\",\"msg\":\"Attempt 1/3 failed with 1 errors and: boom\"}}
{}
{{\"level\":\"error\",\"msg\":\"Attempt 3/3 failed with 1 errors and: X\"}}
",
            copy_line("a.txt"),
            copy_line("a.txt"),
        );
        std::fs::write(&log, text).unwrap();
        let r = analyze(&log).unwrap();
        assert_eq!(r.transfer_count, 1);
        assert_eq!(r.error_count, 1);
        assert!(r.errors[0].contains("and: X"), "{:?}", r.errors);
    }

    #[test]
    fn attempt_marker_pattern_is_strict() {
        assert!(is_attempt_failed("Attempt 1/3 failed with 2 errors"));
        assert!(!is_attempt_failed("Attempt failed"));
        assert!(!is_attempt_failed("Attempt x/3 failed"));
        assert!(!is_attempt_failed("Attempt 1/ failed"));
    }

    #[test]
    fn missing_log_is_an_error() {
        let dir = test_dir();
        let e = analyze(&dir.path().join("fehlt.log")).unwrap_err();
        assert_eq!(e.key, "dryrun.log_unreadable");
    }

    #[test]
    fn sync_needs_matching_approval() {
        assert!(!can_start(&job(Mode::Sync, None), "b", false));
        assert!(!can_start(&job(Mode::Sync, Some("a")), "b", false));
        assert!(can_start(&job(Mode::Sync, Some("b")), "b", false));
        assert!(can_start(&job(Mode::Sync, None), "b", true));
    }

    #[test]
    fn copy_needs_no_approval() {
        assert!(can_start(&job(Mode::Copy, None), "b", false));
        assert!(can_start(&job(Mode::Copy, Some("a")), "b", false));
    }

    #[test]
    fn approve_with_errors_requires_accept() {
        let mut j = job(Mode::Sync, None);
        let bad = DryRunReport {
            error_count: 2,
            ..Default::default()
        };
        let e = approve(&mut j, "fp1", &bad, false).unwrap_err();
        assert_eq!(e.key, "dryrun.has_errors");
        assert_eq!(j.approved, None);
        approve(&mut j, "fp1", &bad, true).unwrap();
        assert_eq!(j.approved.as_deref(), Some("fp1"));
        let mut j2 = job(Mode::Sync, None);
        approve(&mut j2, "fp2", &DryRunReport::default(), false).unwrap();
        assert_eq!(j2.approved.as_deref(), Some("fp2"));
    }
}
