//! Größen, Zeiten und Adressen als Text.

use chrono::{DateTime, Local};
use syncject_app::i18n::{date_format, lang, t, tf};
use syncject_app::commands::RemoteView;
use syncject_core::model::{Endpoint, Lang, Schedule, ScheduleKind};
use syncject_core::runner::Stats;

pub fn size(bytes: u64) -> String {
    let (mut v, mut unit) = (bytes as f64, 0);
    while v >= 1024.0 && unit < 4 {
        v /= 1024.0;
        unit += 1;
    }
    let s = if unit == 0 || v >= 100.0 { format!("{v:.0}") } else { format!("{v:.1}") };
    let s = s.strip_suffix(".0").map(str::to_string).unwrap_or(s);
    format!("{} {}", if lang() == Lang::En { s } else { s.replace('.', ",") }, ["B", "KB", "MB", "GB", "TB"][unit])
}

pub fn eta(seconds: u64) -> String {
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, s) => format!("{m} min {s} s"),
        (h, m, _) => format!("{h} h {m} min"),
    }
}

/// "heute, 22:15", sonst mit Datum.
pub fn when(at: DateTime<Local>) -> String {
    let days = (at.date_naive() - Local::now().date_naive()).num_days();
    let time = at.format("%H:%M").to_string();
    match days {
        0 => tf("heute, {}", "today, {}", &[&time]),
        1 => tf("morgen, {}", "tomorrow, {}", &[&time]),
        -1 => tf("gestern, {}", "yesterday, {}", &[&time]),
        _ => day_time(at),
    }
}

fn day_time(at: DateTime<Local>) -> String {
    at.format(&format!("{}, %H:%M", date_format())).to_string()
}

/// Zeitstempel als RFC 3339, wie Kern und rclone ihn liefern.
pub fn when_text(at: &str) -> String {
    DateTime::parse_from_rfc3339(at).map(|d| when(d.with_timezone(&Local))).unwrap_or_default()
}

/// Änderungszeit einer Datei, immer mit Datum.
pub fn file_time(at: &str) -> String {
    DateTime::parse_from_rfc3339(at).map(|d| day_time(d.with_timezone(&Local))).unwrap_or_default()
}

/// Anteil nach Bytes, sonst nach Dateien; `None`: rclone zählt noch.
pub fn share(s: &Stats) -> Option<f32> {
    let part = |a: u64, b: u64| (b > 0).then(|| (a as f64 / b as f64).min(1.0) as f32);
    part(s.bytes, s.total_bytes).or_else(|| part(s.transfers, s.total_transfers))
}

pub fn endpoint(e: &Endpoint, remotes: &[RemoteView]) -> String {
    match e.remote {
        None => e.path.clone(),
        Some(id) => format!("{}:{}", remotes.iter().find(|r| r.id == id).map_or("?", |r| r.name.as_str()), e.path),
    }
}

pub fn backend(name: &str) -> &str {
    match name {
        "sftp" => "SFTP",
        "smb" => "SMB",
        "webdav" => "WebDAV",
        "ftp" => "FTP",
        "s3" => "S3",
        "onedrive" => "OneDrive",
        "drive" => "Google Drive",
        "dropbox" => "Dropbox",
        _ => name,
    }
}

pub fn day(n: usize) -> &'static str {
    [t("Mo", "Mon"), t("Di", "Tue"), t("Mi", "Wed"), t("Do", "Thu"), t("Fr", "Fri"), t("Sa", "Sat"), t("So", "Sun")][n.min(6)]
}

/// Ein Zeitplan in Worten.
pub fn schedule(s: &Schedule) -> String {
    match s.kind {
        ScheduleKind::Daily => tf("Täglich {}", "Daily {}", &[&s.time]),
        ScheduleKind::Weekly => {
            let mut days = s.weekdays.clone();
            days.sort();
            let days: Vec<&str> = days.iter().map(|d| day((*d as usize).saturating_sub(1))).collect();
            format!("{} {}", days.join(", "), s.time)
        }
        ScheduleKind::Interval if s.every_minutes.is_multiple_of(60) => tf("Alle {} Std. ab {}", "Every {} h from {}", &[&(s.every_minutes / 60).to_string(), &s.time]),
        ScheduleKind::Interval => tf("Alle {} Min. ab {}", "Every {} min from {}", &[&s.every_minutes.to_string(), &s.time]),
        ScheduleKind::Boot => t("Beim Hochfahren", "At startup").into(),
        ScheduleKind::Logon => t("Beim Anmelden", "At logon").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_times() {
        syncject_app::i18n::set(Some(&Lang::De));
        assert_eq!([size(0), size(1023), size(1536), size(2048), size(150 << 20), size(5 << 40)], ["0 B", "1023 B", "1,5 KB", "2 KB", "150 MB", "5 TB"]);
        assert_eq!([eta(42), eta(185), eta(3840)], ["42 s", "3 min 5 s", "1 h 4 min"]);
        assert!(when(Local::now()).starts_with("heute, "));
        assert_eq!(when_text("kaputt"), "");
        let s = Stats { bytes: 5, total_bytes: 10, ..Default::default() };
        assert_eq!((share(&s), share(&Stats::default())), (Some(0.5), None));
    }
}
