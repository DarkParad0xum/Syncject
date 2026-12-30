//! Sprachen. Deutsch und Englisch stehen als Paar im Quelltext (`t("Verbinden", "Connect")`), die weiteren kommen aus
//! `Language/*.tsv` (englischer Text, Tabulator, Übersetzung) und wandern beim Bauen in die Exe.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use syncject_core::model::Lang;

pub struct Language {
    pub lang: Lang,
    /// Name in der Sprache selbst
    pub own: &'static str,
    /// Hauptsprache bei Windows, die unteren zehn Bit der LANGID
    windows: u16,
    /// Leer bei Deutsch und Englisch
    text: &'static str,
}

pub const ALL: [Language; 7] = [
    Language { lang: Lang::De, own: "Deutsch", windows: 0x07, text: "" },
    Language { lang: Lang::En, own: "English", windows: 0x09, text: "" },
    Language { lang: Lang::Es, own: "Español", windows: 0x0a, text: include_str!("../../../Language/Spanish.tsv") },
    Language { lang: Lang::Fr, own: "Français", windows: 0x0c, text: include_str!("../../../Language/French.tsv") },
    Language { lang: Lang::It, own: "Italiano", windows: 0x10, text: include_str!("../../../Language/Italian.tsv") },
    Language { lang: Lang::Nl, own: "Nederlands", windows: 0x13, text: include_str!("../../../Language/Dutch.tsv") },
    Language { lang: Lang::Pt, own: "Português", windows: 0x16, text: include_str!("../../../Language/Portuguese.tsv") },
];
const DE: usize = 0;
const EN: usize = 1;

type Table = HashMap<&'static str, &'static str>;

static CURRENT: AtomicUsize = AtomicUsize::new(DE);

/// Jede Sprache wird nur einmal zerlegt.
fn table(index: usize) -> &'static Table {
    static TABLES: [OnceLock<Table>; ALL.len()] = [const { OnceLock::new() }; ALL.len()];
    TABLES[index].get_or_init(|| ALL[index].text.lines().filter_map(|l| l.split_once('\t')).collect())
}

/// Sprache zu einer LANGID von Windows, sonst Englisch.
fn for_windows(langid: u16) -> usize {
    ALL.iter().position(|l| l.windows == langid & 0x3ff).unwrap_or(EN)
}

/// Sprache einstellen, `None` heißt Sprache von Windows. Gibt die geltende zurück.
pub fn set(lang: Option<&Lang>) -> Lang {
    // SAFETY: GetUserDefaultUILanguage hat keine Vorbedingungen.
    let windows = || for_windows(unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() });
    let index = lang.and_then(|l| ALL.iter().position(|x| x.lang == *l)).unwrap_or_else(windows);
    CURRENT.store(index, Ordering::Relaxed);
    ALL[index].lang.clone()
}

pub fn lang() -> Lang {
    ALL[CURRENT.load(Ordering::Relaxed)].lang.clone()
}

/// Übersetzung eines englischen Texts, ohne eine bleibt es beim Englischen.
pub fn translate(en: &'static str) -> &'static str {
    table(CURRENT.load(Ordering::Relaxed)).get(en).copied().unwrap_or(en)
}

pub fn t(de: &'static str, en: &'static str) -> &'static str {
    if CURRENT.load(Ordering::Relaxed) == DE { de } else { translate(en) }
}

/// Mit Werten für jedes `{}` der Reihe nach: `tf("{} Einträge", "{} entries", &[&n.to_string()])`.
pub fn tf(de: &'static str, en: &'static str, args: &[&str]) -> String {
    let text = t(de, en);
    // Weiter hinter dem Eingesetzten: ein "{}" in einem Namen ist keine Lücke
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    for a in args {
        let Some((before, after)) = rest.split_once("{}") else { break };
        out.push_str(before);
        out.push_str(a);
        rest = after;
    }
    out + rest
}

/// Schreibweise eines Datums für chrono.
pub fn date_format() -> &'static str {
    match lang() {
        Lang::De => "%d.%m.%Y",
        Lang::En => "%Y-%m-%d",
        Lang::Nl => "%d-%m-%Y",
        _ => "%d/%m/%Y",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().is_dir() {
                sources(&e.path(), out);
            } else if e.path().extension().is_some_and(|x| x == "rs") {
                out.push(e.path());
            }
        }
    }

    /// Liest eine Zeichenkette ab dem Anführungszeichen, gibt sie und den Rest dahinter zurück.
    fn literal(code: &str) -> Option<(String, &str)> {
        let inner = code.trim_start().strip_prefix('"')?;
        let (mut s, mut chars) = (String::new(), inner.char_indices());
        while let Some((i, c)) = chars.next() {
            match c {
                '"' => return Some((s, &inner[i + 1..])),
                '\\' => s.extend(chars.next().map(|x| if x.1 == 'n' { '\n' } else { x.1 })),
                _ => s.push(c),
            }
        }
        None
    }

    /// Zweites Stück aus `t("..", "..")` und `tf(`, dazu das dritte aus den Tabellen mit Schlüsseln (`("app.x", "..", "..")`).
    fn ui_texts() -> BTreeSet<String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut files = Vec::new();
        for dir in ["crates/app/src", "crates/gui/src", "vendor/frameject/src"] {
            sources(&root.join(dir), &mut files);
        }
        let mut set = BTreeSet::new();
        for f in files.iter().filter(|f| !["i18n.rs", "edition.rs"].iter().any(|own| f.ends_with(own))) {
            let source = std::fs::read_to_string(f).unwrap().replace("\r\n", "\n");
            let code = source.split("mod tests {").next().unwrap();
            for (i, _) in code.match_indices('(') {
                let word: String = code[..i].chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                let Some((first, rest)) = literal(&code[i + 1..]) else { continue };
                let second = rest.trim_start().strip_prefix(',').and_then(literal);
                let Some((second, rest)) = second else { continue };
                // rückwärts gelesen, also `t(` und `tf(`
                if word == "t" || word == "ft" {
                    set.insert(second);
                } else if word.is_empty() && first.contains('.') && !first.contains(' ') {
                    set.extend(rest.trim_start().strip_prefix(',').and_then(literal).map(|x| x.0));
                }
            }
        }
        set
    }

    #[test]
    fn every_text_is_translated_and_nothing_is_left_over() {
        let texts = ui_texts();
        assert!(texts.len() > 400 && texts.contains("Every {} min from {}"), "{}", texts.len());
        if let Some(out) = std::env::var_os("SYNCJECT_TEXTS") {
            std::fs::write(out, texts.iter().map(|t| format!("{t}\n")).collect::<String>()).unwrap();
        }
        assert!(texts.iter().all(|t| !t.contains(['\n', '\t'])), "Zeilen- oder Tabulatorzeichen im Text");
        for (i, l) in ALL.iter().enumerate().filter(|(_, l)| !l.text.is_empty()) {
            let have: BTreeSet<String> = table(i).keys().map(|k| k.to_string()).collect();
            assert_eq!(texts.difference(&have).collect::<Vec<_>>(), Vec::<&String>::new(), "{}: fehlt", l.own);
            assert_eq!(have.difference(&texts).collect::<Vec<_>>(), Vec::<&String>::new(), "{}: unbenutzt", l.own);
            assert_eq!(l.text.lines().count(), have.len(), "{}: doppelt oder ohne Tabulator", l.own);
        }
    }

    /// Fehlt ein `{}` oder `{name}`, kommt ein Wert nicht an.
    #[test]
    fn translations_keep_placeholders_and_dots() {
        let holes = |s: &str| {
            let mut v: Vec<String> = s.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|p| p.0.to_string()).collect();
            v.sort();
            v
        };
        for (i, l) in ALL.iter().enumerate() {
            for (en, text) in table(i) {
                assert_eq!(holes(text), holes(en), "{}: {en} = {text}", l.own);
                assert_eq!(text.ends_with("..."), en.ends_with("..."), "{}: {en} = {text}", l.own);
                assert!(!text.trim().is_empty() && !text.contains(['\u{2014}', '\u{2013}']), "{}: {en}", l.own);
                assert_eq!((text.starts_with(' '), text.ends_with(' ')), (en.starts_with(' '), en.ends_with(' ')), "{}: {en}", l.own);
            }
        }
    }

    #[test]
    fn windows_language_picks_the_builtin_one() {
        for (id, lang) in [(0x0407, Lang::De), (0x0c07, Lang::De), (0x040c, Lang::Fr), (0x0813, Lang::Nl), (0x0416, Lang::Pt), (0x080a, Lang::Es), (0x0410, Lang::It), (0x0809, Lang::En), (0x0415, Lang::En)] {
            assert_eq!(ALL[for_windows(id)].lang, lang, "{id:04x}");
        }
    }
}
