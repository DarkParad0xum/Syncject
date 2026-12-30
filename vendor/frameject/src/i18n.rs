//! Zwei Sprachen: Deutsch (Standard) und Englisch. Texte stehen als Paar direkt im Code:
//! `t("Verbinden", "Connect")`. Das Programm stellt die Sprache mit [`set_lang`] ein, sie gilt dann auch für die
//! Texte des Gerüsts. Programme mit weiteren Sprachen geben mit [`set_translator`] eine Übersetzung der englischen Texte an.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::RwLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    De,
    En,
}

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn set_lang(l: Lang) {
    LANG.store(if l == Lang::En { 1 } else { 0 }, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    if LANG.load(Ordering::Relaxed) == 1 { Lang::En } else { Lang::De }
}

/// Sprache aus einer Einstellung ("de-DE", "en-US", "en"), Unbekanntes ist Deutsch.
pub fn lang_from_setting(s: &str) -> Lang {
    if s.to_ascii_lowercase().starts_with("en") { Lang::En } else { Lang::De }
}

pub fn lang_setting(l: Lang) -> &'static str {
    match l {
        Lang::De => "de-DE",
        Lang::En => "en-US",
    }
}

/// Übersetzt einen englischen Text in eine weitere Sprache, unbekannte gibt sie unverändert zurück.
pub type Translator = fn(&'static str) -> &'static str;

static TRANSLATOR: RwLock<Option<Translator>> = RwLock::new(None);

/// Weitere Sprachen: gilt, solange [`Lang::En`] eingestellt ist. `None` zeigt wieder Englisch.
pub fn set_translator(f: Option<Translator>) {
    *TRANSLATOR.write().unwrap() = f;
}

pub fn t(de: &'static str, en: &'static str) -> &'static str {
    translate(lang(), *TRANSLATOR.read().unwrap(), de, en)
}

fn translate(lang: Lang, f: Option<Translator>, de: &'static str, en: &'static str) -> &'static str {
    match (lang, f) {
        (Lang::De, _) => de,
        (Lang::En, Some(f)) => f(en),
        (Lang::En, None) => en,
    }
}

/// Formatierte Variante: `tf("{} Einträge", "{} entries", &[&n.to_string()])`.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_translator_replaces_the_english_text() {
        assert_eq!(super::translate(Lang::En, Some(|en| if en == "Close" { "Fermer" } else { en }), "Schließen", "Close"), "Fermer");
        assert_eq!(super::translate(Lang::En, Some(|en| en), "Neu", "New"), "New");
        assert_eq!(super::translate(Lang::De, Some(|_| "falsch"), "Neu", "New"), "Neu");
        assert_eq!(super::translate(Lang::En, None, "Neu", "New"), "New");
    }

    /// Ein "{}" in einem eingesetzten Wert bleibt stehen, der nächste Wert kommt an seine Stelle.
    #[test]
    fn tf_leaves_braces_in_values() {
        assert_eq!(tf("{} -> {}", "{} -> {}", &["a {} b", "c"]), "a {} b -> c");
        assert_eq!(tf("{}, {}", "{}, {}", &["a"]), "a, {}");
        assert_eq!(tf("ohne", "ohne", &["a"]), "ohne");
    }
}
