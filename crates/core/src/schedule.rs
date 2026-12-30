//! Zeitplan eines Jobs: Pruefen und naechste Ausfuehrung. Ausgefuehrt wird er von der
//! Windows-Aufgabenplanung (`tasks`), hier steht nur die reine Logik.

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};

use crate::error::{CoreError, Result};
use crate::model::{Schedule, ScheduleKind};
use crate::runner::{Outcome, RunRecord, Trigger};

/// Kleinstes und groesstes Intervall in Minuten (5 min bis 1 Woche).
pub const MIN_INTERVAL: u32 = 5;
pub const MAX_INTERVAL: u32 = 7 * 24 * 60;

/// Fester Anker fuer Intervalle: die Aufgabe startet dort und wiederholt sich von da an,
/// so stimmt die angezeigte naechste Ausfuehrung mit der Aufgabenplanung ueberein.
pub fn interval_anchor(time: NaiveTime) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 1, 1).unwrap().and_time(time)
}

/// "HH:MM" mit 00..23 und 00..59, genau zwei Stellen je Teil.
pub fn parse_time(t: &str) -> Option<NaiveTime> {
    let (h, m) = t.split_once(':')?;
    if h.len() != 2 || m.len() != 2 || !h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    NaiveTime::from_hms_opt(h.parse().ok()?, m.parse().ok()?, 0)
}

fn needs_time(kind: ScheduleKind) -> bool {
    matches!(kind, ScheduleKind::Daily | ScheduleKind::Weekly | ScheduleKind::Interval)
}

pub fn validate(s: &Schedule) -> Result<()> {
    // Ein Start-Trigger braucht Adminrechte, die App laeuft ohne.
    if s.kind == ScheduleKind::Boot {
        return Err(CoreError::new("schedule.boot_unsupported"));
    }
    if needs_time(s.kind) && parse_time(&s.time).is_none() {
        return Err(CoreError::new("schedule.bad_time").arg("time", &s.time));
    }
    if s.kind == ScheduleKind::Weekly
        && (s.weekdays.is_empty() || s.weekdays.iter().any(|d| !(1..=7).contains(d)))
    {
        return Err(CoreError::new("schedule.no_weekdays"));
    }
    if s.kind == ScheduleKind::Interval && !(MIN_INTERVAL..=MAX_INTERVAL).contains(&s.every_minutes) {
        return Err(CoreError::new("schedule.bad_interval").arg("minutes", s.every_minutes));
    }
    Ok(())
}

fn local(n: NaiveDateTime) -> Option<DateTime<Local>> {
    Local.from_local_datetime(&n).earliest()
}

/// Naechster Termin echt nach `now`; `None` bei aus, Hochfahren und Anmelden.
pub fn next_run(s: &Schedule, now: DateTime<Local>) -> Option<DateTime<Local>> {
    if !s.enabled || !needs_time(s.kind) {
        return None;
    }
    let time = parse_time(&s.time)?;
    let today = now.date_naive();
    match s.kind {
        ScheduleKind::Daily | ScheduleKind::Weekly => (0..=7)
            .map(|d| today + Duration::days(d))
            .filter(|day| {
                s.kind == ScheduleKind::Daily
                    || s.weekdays.contains(&(day.weekday().number_from_monday() as u8))
            })
            .filter_map(|day| local(day.and_time(time)))
            .find(|t| *t > now),
        ScheduleKind::Interval => {
            let step = i64::from(s.every_minutes.max(1));
            let anchor = interval_anchor(time);
            let since = (now.naive_local() - anchor).num_minutes();
            let k = since.div_euclid(step) + 1;
            local(anchor + Duration::minutes(k * step))
        }
        ScheduleKind::Boot | ScheduleKind::Logon => None,
    }
}

/// Verlaufseintrag fuer einen geplanten Lauf, der nicht gestartet wurde.
pub fn skipped_record(job_id: u32, reason: &str, now: DateTime<Local>) -> RunRecord {
    RunRecord {
        run_id: format!(
            "{}-{job_id}-{:04x}",
            now.format("%Y%m%d-%H%M%S"),
            rand::random::<u16>()
        ),
        job_id,
        started: now,
        ended: now,
        dry_run: false,
        outcome: Outcome::Skipped,
        files: 0,
        bytes: 0,
        deleted: 0,
        errors: 0,
        last_error: None,
        log: String::new(),
        fingerprint: String::new(),
        trigger: Trigger::Scheduled,
        reason: Some(reason.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Config, Job, Schedule, ScheduleKind};
    use crate::runner::{RunRecord, Trigger};
    use chrono::{Local, TimeZone};

    fn at(d: u32, h: u32, m: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 11, d, h, m, 0).unwrap()
    }

    fn sched(kind: ScheduleKind, time: &str) -> Schedule {
        Schedule {
            enabled: true,
            kind,
            time: time.into(),
            weekdays: vec![],
            every_minutes: 60,
            unattended: false,
            host: "PC\\S-1".into(),
            host_label: "PC\\anna".into(),
        }
    }

    #[test]
    fn next_daily_later_today() {
        let s = sched(ScheduleKind::Daily, "09:30");
        assert_eq!(next_run(&s, at(20, 8, 0)), Some(at(20, 9, 30)));
    }

    #[test]
    fn next_daily_tomorrow() {
        let s = sched(ScheduleKind::Daily, "09:30");
        assert_eq!(next_run(&s, at(20, 10, 0)), Some(at(21, 9, 30)));
        // genau zur Zeit: der naechste Termin, nicht der jetzige
        assert_eq!(next_run(&s, at(20, 9, 30)), Some(at(21, 9, 30)));
    }

    #[test]
    fn next_weekly_skips_to_monday() {
        // 20.11.2026 ist ein Freitag
        let mut s = sched(ScheduleKind::Weekly, "09:00");
        s.weekdays = vec![1];
        assert_eq!(next_run(&s, at(20, 10, 0)), Some(at(23, 9, 0)));
        s.weekdays = vec![5, 1];
        assert_eq!(next_run(&s, at(20, 8, 0)), Some(at(20, 9, 0)));
    }

    #[test]
    fn next_interval_from_anchor() {
        let mut s = sched(ScheduleKind::Interval, "06:00");
        s.every_minutes = 120;
        assert_eq!(next_run(&s, at(20, 9, 10)), Some(at(20, 10, 0)));
        // vor dem Anker des Tages: vom Anker gestern weitergezaehlt
        assert_eq!(next_run(&s, at(20, 5, 10)), Some(at(20, 6, 0)));
        // Teilt das Intervall den Tag nicht, zaehlt es wie die Aufgabenplanung vom festen
        // Anker 01.01.2026 weiter: 323 Tage + 190 min nach dem Anker, 420er Raster -> 10:00.
        s.every_minutes = 420;
        assert_eq!(next_run(&s, at(20, 9, 10)), Some(at(20, 10, 0)));
    }

    #[test]
    fn next_none_for_boot_and_disabled() {
        assert_eq!(next_run(&sched(ScheduleKind::Boot, "00:00"), at(20, 8, 0)), None);
        assert_eq!(next_run(&sched(ScheduleKind::Logon, "00:00"), at(20, 8, 0)), None);
        let mut s = sched(ScheduleKind::Daily, "09:30");
        s.enabled = false;
        assert_eq!(next_run(&s, at(20, 8, 0)), None);
    }

    #[test]
    fn validate_rejects_bad_time() {
        for t in ["24:00", "9:5x", "", "12:60", "1230"] {
            let e = validate(&sched(ScheduleKind::Daily, t)).unwrap_err();
            assert_eq!(e.key, "schedule.bad_time", "{t}");
        }
        assert!(validate(&sched(ScheduleKind::Daily, "00:00")).is_ok());
        assert!(validate(&sched(ScheduleKind::Daily, "23:59")).is_ok());
        // Anmelden braucht keine Uhrzeit
        assert!(validate(&sched(ScheduleKind::Logon, "")).is_ok());
    }

    #[test]
    fn validate_rejects_boot() {
        // Ein Start-Trigger braucht Adminrechte (gemessen: "Zugriff verweigert" ohne).
        assert_eq!(
            validate(&sched(ScheduleKind::Boot, "")).unwrap_err().key,
            "schedule.boot_unsupported"
        );
    }

    #[test]
    fn validate_rejects_weekly_without_days() {
        let e = validate(&sched(ScheduleKind::Weekly, "09:00")).unwrap_err();
        assert_eq!(e.key, "schedule.no_weekdays");
        let mut s = sched(ScheduleKind::Weekly, "09:00");
        s.weekdays = vec![8];
        assert_eq!(validate(&s).unwrap_err().key, "schedule.no_weekdays");
    }

    #[test]
    fn validate_rejects_interval_below_5() {
        let mut s = sched(ScheduleKind::Interval, "06:00");
        s.every_minutes = 4;
        assert_eq!(validate(&s).unwrap_err().key, "schedule.bad_interval");
        s.every_minutes = 10081;
        assert_eq!(validate(&s).unwrap_err().key, "schedule.bad_interval");
        s.every_minutes = 5;
        assert!(validate(&s).is_ok());
    }

    #[test]
    fn skipped_record_has_reason_and_trigger() {
        let r = skipped_record(7, "schedule.skip.approval", at(20, 9, 0));
        assert_eq!(r.job_id, 7);
        assert_eq!(r.outcome, crate::runner::Outcome::Skipped);
        assert_eq!(r.trigger, Trigger::Scheduled);
        assert_eq!(r.reason.as_deref(), Some("schedule.skip.approval"));
        assert_eq!(r.log, "");
        assert_eq!(r.run_id.split('-').nth(2), Some("7"));
    }

    #[test]
    fn old_config_without_schedule_loads() {
        let job: Job = serde_json::from_str(
            r#"{"id":1,"name":"a","source":{"remote":null,"path":"C:\\a"},"target":{"remote":null,"path":"D:\\b"},
            "mode":"sync","flags":{},"secretFlags":{},"approved":null}"#,
        )
        .unwrap();
        assert!(job.schedule.is_none());
        let cfg: Config = serde_json::from_str(
            r#"{"version":1,"settings":{"view":"list","lang":null,"theme":null,"logOpen":false,"window":null},"vault":null,"remotes":[],"jobs":[],"nextId":1}"#,
        )
        .unwrap();
        assert!(cfg.schedule.keys.is_empty());
        let r: RunRecord = serde_json::from_str(
            r#"{"runId":"x","jobId":1,"started":"2026-11-20T08:00:00+01:00","ended":"2026-11-20T08:00:00+01:00",
            "dryRun":false,"outcome":"ok","files":0,"bytes":0,"deleted":0,"errors":0,"lastError":null,"log":"l","fingerprint":"f"}"#,
        )
        .unwrap();
        assert_eq!(r.trigger, Trigger::Manual);
        assert!(r.reason.is_none());
    }
}
