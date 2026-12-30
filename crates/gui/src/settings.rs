//! Aussehen und Ansicht. Gespeichert werden sie in `syncject.json` (`Settings` des Kerns).

use frameject::theme::{Choice, ThemeMode};
use syncject_app::i18n;
use syncject_core::model;

#[derive(Clone, PartialEq)]
pub struct Settings {
    pub look: Choice,
    pub font: String,
    pub size: u32,
    pub menu_in_title: bool,
    pub single_menu: bool,
    pub place: String,
    pub maximized: bool,
    /// Sprache, Ansicht, Log, Breiten und Explorer; das Aussehen trägt `to_core` ein
    pub core: model::Settings,
}

impl Settings {
    pub fn from_core(core: &model::Settings) -> Settings {
        let mut s = Settings {
            look: Choice::default(),
            font: frameject::fonts::UI_FONTS[0].into(),
            size: frameject::view::STANDARD_SIZE,
            menu_in_title: true,
            single_menu: false,
            place: String::new(),
            maximized: false,
            core: core.clone(),
        };
        match &core.look {
            Some(l) => {
                s.look = Choice::new(ThemeMode::from_setting(&l.mode), &l.themes, l.gloss);
                if !l.font.is_empty() {
                    s.font = l.font.clone();
                }
                s.size = frameject::view::known_size(l.size);
                (s.menu_in_title, s.single_menu, s.place, s.maximized) = (l.menu_in_title, l.single_menu, l.place.clone(), l.maximized);
            }
            None if core.theme == Some(model::Theme::Dark) => s.look.mode = ThemeMode::Dark,
            None => {}
        }
        s
    }

    /// Stellt die Sprache für das Programm und für die Texte des Gerüsts ein.
    pub fn apply_lang(&self) {
        use frameject::i18n::{set_lang, set_translator, Lang};
        let now = i18n::set(self.core.lang.as_ref());
        set_lang(if now == model::Lang::De { Lang::De } else { Lang::En });
        set_translator(Some(i18n::translate));
    }

    pub fn to_core(&self) -> model::Settings {
        model::Settings {
            look: Some(model::Look {
                mode: self.look.mode.setting().into(),
                themes: self.look.look_setting(),
                gloss: self.look.gloss,
                font: self.font.clone(),
                size: self.size,
                menu_in_title: self.menu_in_title,
                single_menu: self.single_menu,
                place: self.place.clone(),
                maximized: self.maximized,
            }),
            ..self.core.clone()
        }
    }

    /// Für Fotos: `--set "Design=Dark;Sprache=en"`.
    pub fn set(&mut self, name: &str, value: &str) {
        match name {
            "Design" => self.look.mode = ThemeMode::from_setting(value),
            "Theme" => self.look.set_look(value),
            "Schrift" => self.font = value.into(),
            "Schriftgroesse" => self.size = frameject::view::known_size(value.parse().unwrap_or_default()),
            "Sprache" => self.core.lang = serde_json::from_value(value.into()).ok(),
            "Menueknopf" => self.single_menu = value == "ja",
            "Log" => self.core.log_open = value == "ja",
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn look_survives_a_round_trip() {
        let mut s = Settings::from_core(&model::Settings::default());
        assert!(s.menu_in_title && !s.single_menu && s.look == Choice::default());
        s.look.mode = ThemeMode::Dark;
        s.look.gloss = false;
        s.size = 125;
        s.core.lang = Some(model::Lang::Fr);
        s.menu_in_title = false;
        s.single_menu = true;
        s.place = "1:2:900:600:96".into();
        s.core.log_open = true;
        let text = serde_json::to_string(&s.to_core()).unwrap();
        let back = Settings::from_core(&serde_json::from_str(&text).unwrap());
        assert!(back.look == s.look && back.to_core() == s.to_core());
        assert_eq!((back.size, back.menu_in_title, back.single_menu, back.core.log_open), (125, false, true, true));
    }

    /// Eine alte Konfiguration kennt `look` nicht: dunkel bleibt dunkel.
    #[test]
    fn an_old_theme_carries_over() {
        let old = r#"{"view":"tiles","lang":"en","theme":"dark","logOpen":true,"window":[900,600]}"#;
        let s = Settings::from_core(&serde_json::from_str(old).unwrap());
        assert!(s.look.mode == ThemeMode::Dark && s.core.lang == Some(model::Lang::En) && s.core.view == model::View::Tiles);
    }
}
