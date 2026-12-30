//! Verlauf aller Laeufe in `history.jsonl`, ein `RunRecord` je Zeile.

use std::io::Write;
use std::path::Path;

use crate::error::{CoreError, Result};
use crate::runner::RunRecord;

pub fn append(path: &Path, r: &RunRecord) -> Result<()> {
    let fail = |e: &dyn std::fmt::Display| {
        CoreError::new("history.write_failed")
            .arg("path", path.display())
            .arg("detail", e)
    };
    let mut line = serde_json::to_string(r).map_err(|e| fail(&e))?;
    // Ein einziger Schreibaufruf: parallele Anhaenge verschraenken sich nicht.
    line.push('\n');
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| fail(&e))?;
    f.write_all(line.as_bytes()).map_err(|e| fail(&e))
}

/// Laeufe eines Jobs, neueste zuerst. Kaputte Zeilen werden uebersprungen.
pub fn for_job(path: &Path, job_id: u32, limit: usize) -> Result<Vec<RunRecord>> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => {
            return Err(CoreError::new("history.read_failed")
                .arg("path", path.display())
                .arg("detail", e))
        }
    };
    let text = String::from_utf8_lossy(&bytes);
    let mut out: Vec<RunRecord> = text
        .lines()
        .filter_map(|l| serde_json::from_str::<RunRecord>(l).ok())
        .filter(|r| r.job_id == job_id)
        .collect();
    out.reverse();
    out.truncate(limit);
    Ok(out)
}

/// Nimmt einen Lauf aus dem Verlauf und gibt ihn zurueck (`None`: gab es nicht). Andere
/// Zeilen bleiben byte-gleich, auch kaputte. Geschrieben wird ueber eine Zwischendatei;
/// waechst die Datei derweil (geplanter Lauf haengt an), beginnt es von vorn.
pub fn remove(path: &Path, run_id: &str) -> Result<Option<RunRecord>> {
    let fail = |key: &'static str, e: &dyn std::fmt::Display| {
        CoreError::new(key).arg("path", path.display()).arg("detail", e)
    };
    for _ in 0..5 {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(fail("history.read_failed", &e)),
        };
        let mut found = None;
        let mut kept = Vec::with_capacity(bytes.len());
        for line in bytes.split_inclusive(|b| *b == b'\n') {
            let hit = found.is_none()
                && serde_json::from_slice::<RunRecord>(line.trim_ascii_end())
                    .is_ok_and(|r| r.run_id == run_id);
            if hit {
                found = serde_json::from_slice::<RunRecord>(line.trim_ascii_end()).ok();
            } else {
                kept.extend_from_slice(line);
            }
        }
        if found.is_none() {
            return Ok(None);
        }
        let tmp = path.with_extension("jsonl.tmp");
        std::fs::write(&tmp, &kept).map_err(|e| fail("history.write_failed", &e))?;
        let now = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        if now != bytes.len() as u64 {
            let _ = std::fs::remove_file(&tmp);
            std::thread::sleep(std::time::Duration::from_millis(20));
            continue;
        }
        std::fs::rename(&tmp, path).map_err(|e| fail("history.write_failed", &e))?;
        return Ok(found);
    }
    Err(CoreError::new("history.write_failed")
        .arg("path", path.display())
        .arg("detail", "busy"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::Outcome;
    use crate::testutil::test_dir;
    use chrono::{Local, TimeZone};
    use std::sync::Arc;

    fn rec(run_id: &str, job_id: u32, minute: u32) -> RunRecord {
        let t = Local.with_ymd_and_hms(2026, 11, 20, 8, minute, 0).unwrap();
        RunRecord {
            run_id: run_id.into(),
            job_id,
            started: t,
            ended: t,
            dry_run: false,
            outcome: Outcome::Ok,
            files: 1,
            bytes: 2,
            deleted: 0,
            errors: 0,
            last_error: None,
            log: "logs\\1\\x.log".into(),
            fingerprint: "fp".into(),
            trigger: Default::default(),
            reason: None,
        }
    }

    #[test]
    fn concurrent_appends_stay_whole() {
        let dir = test_dir();
        let file = Arc::new(dir.path().join("history.jsonl"));
        let threads: Vec<_> = (0..16)
            .map(|t| {
                let file = file.clone();
                std::thread::spawn(move || {
                    for i in 0..200 {
                        append(&file, &rec(&format!("{t}-{i}"), 1, 1)).unwrap();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(for_job(&file, 1, 10_000).unwrap().len(), 3200);
    }

    #[test]
    fn remove_drops_only_that_run_and_keeps_broken_lines() {
        let dir = test_dir();
        let file = dir.path().join("history.jsonl");
        append(&file, &rec("a", 1, 1)).unwrap();
        std::fs::OpenOptions::new().append(true).open(&file).unwrap().write_all(b"{kaputt\n").unwrap();
        append(&file, &rec("b", 1, 2)).unwrap();
        append(&file, &rec("c", 2, 3)).unwrap();

        let gone = remove(&file, "b").unwrap().unwrap();
        assert_eq!(gone.run_id, "b");
        let ids: Vec<String> = for_job(&file, 1, 10).unwrap().into_iter().map(|r| r.run_id).collect();
        assert_eq!(ids, ["a"]);
        assert_eq!(for_job(&file, 2, 10).unwrap().len(), 1);
        assert!(std::fs::read_to_string(&file).unwrap().contains("{kaputt\n"));
        assert!(remove(&file, "fehlt").unwrap().is_none());
        assert!(remove(&dir.path().join("nichts.jsonl"), "a").unwrap().is_none());
    }

    #[test]
    fn history_skips_broken_lines_newest_first() {
        let dir = test_dir();
        let file = dir.path().join("history.jsonl");
        append(&file, &rec("a", 1, 1)).unwrap();
        append(&file, &rec("x", 2, 2)).unwrap();
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .unwrap();
        f.write_all(b"{kaputt\n\xff\xfe\n").unwrap();
        drop(f);
        append(&file, &rec("b", 1, 3)).unwrap();
        append(&file, &rec("c", 1, 4)).unwrap();

        let all = for_job(&file, 1, 10).unwrap();
        let ids: Vec<&str> = all.iter().map(|r| r.run_id.as_str()).collect();
        assert_eq!(ids, ["c", "b", "a"]);
        assert_eq!(all[0], rec("c", 1, 4));

        let two = for_job(&file, 1, 2).unwrap();
        assert_eq!(two.len(), 2);
        assert_eq!(two[0].run_id, "c");
        assert!(for_job(&dir.path().join("fehlt.jsonl"), 1, 5)
            .unwrap()
            .is_empty());
    }
}
