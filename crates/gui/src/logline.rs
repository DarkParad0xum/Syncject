//! Logzeilen von rclone (1.76, an echten Logs gezählt) in lesbarer Form.

use syncject_app::i18n::t;
use syncject_core::runner::LogLine;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tone {
    Plain,
    Deleted,
    Warn,
    Error,
}

pub struct Row {
    pub time: String,
    pub action: String,
    pub size: String,
    pub text: String,
    pub tone: Tone,
}

/// Das Datum der Ordner kommt je Ordner und würde die Dateien verdrängen. Im Logfile bleibt es.
pub fn is_noise(l: &LogLine) -> bool {
    l.level != "error" && (l.msg.starts_with("Set directory modification time") || l.msg.starts_with("Skipped set directory modification time"))
}

fn action(msg: &str) -> Option<(&'static str, Tone)> {
    use Tone::*;
    let known = [
        ("Copied (new)", t("Neu kopiert", "Copied new"), Plain),
        ("Copied (replaced existing)", t("Ersetzt", "Replaced"), Plain),
        ("Copied", t("Kopiert", "Copied"), Plain),
        ("Moved", t("Verschoben", "Moved"), Plain),
        ("Renamed", t("Verschoben", "Moved"), Plain),
        ("Deleted", t("Gelöscht", "Deleted"), Deleted),
        ("Removing directory", t("Ordner gelöscht", "Folder deleted"), Deleted),
        ("Made directory", t("Ordner angelegt", "Folder created"), Plain),
        ("Updated modification time", t("Datum angepasst", "Date updated"), Plain),
        ("Skipped copy as --dry-run", t("Würde kopieren", "Would copy"), Plain),
        ("Skipped move as --dry-run", t("Würde verschieben", "Would move"), Plain),
        ("Skipped delete as --dry-run", t("Würde löschen", "Would delete"), Deleted),
        ("Skipped remove directory as --dry-run", t("Würde Ordner löschen", "Would delete folder"), Deleted),
        ("Skipped make directory as --dry-run", t("Würde Ordner anlegen", "Would create folder"), Plain),
        ("Skipped update modification time as --dry-run", t("Würde Datum anpassen", "Would update date"), Plain),
        ("Can't follow symlink", t("Link übersprungen", "Link skipped"), Warn),
    ];
    known.into_iter().find(|k| msg.starts_with(k.0)).map(|k| (k.1, k.2))
}

pub fn row(l: &LogLine) -> Row {
    let time = l.time.as_deref().and_then(|s| s.get(11..19)).unwrap_or_default().to_string();
    let size = l.size.filter(|s| *s > 0).map(crate::format::size).unwrap_or_default();
    if let (false, Some(object), Some((name, tone))) = (l.level == "error", &l.object, action(&l.msg)) {
        return Row { time, action: name.into(), size, text: object.clone(), tone };
    }
    let msg = if l.msg == "There was nothing to transfer" { t("Nichts zu übertragen", "Nothing to transfer") } else { &l.msg };
    let text = l.object.as_ref().map_or_else(|| msg.to_string(), |o| format!("{o}: {msg}"));
    let (name, tone) = match l.level.as_str() {
        "error" | "critical" => (t("Fehler", "Error"), Tone::Error),
        "warning" => (t("Warnung", "Warning"), Tone::Warn),
        "raw" => ("", Tone::Plain),
        _ => (t("Hinweis", "Notice"), Tone::Plain),
    };
    Row { time, action: name.into(), size, text, tone }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rclone_lines() {
        syncject_app::i18n::set(Some(&syncject_core::model::Lang::De));
        let line = |level: &str, msg: &str, object: Option<&str>| LogLine { object: object.map(Into::into), time: Some("2026-12-23T21:52:03.123+01:00".into()), ..LogLine::new(level, msg) };
        let r = row(&line("info", "Copied (replaced existing)", Some("a.txt")));
        assert_eq!((r.time.as_str(), r.action.as_str(), r.text.as_str(), r.tone), ("21:52:03", "Ersetzt", "a.txt", Tone::Plain));
        assert_eq!(row(&line("notice", "Skipped delete as --dry-run is set (size 3)", Some("b"))).tone, Tone::Deleted);
        let r = row(&line("error", "Deleted: kaputt", Some("c")));
        assert_eq!((r.text.as_str(), r.tone), ("c: Deleted: kaputt", Tone::Error));
        assert!(is_noise(&line("info", "Set directory modification time (using SetModTime)", Some("d"))));
    }
}
