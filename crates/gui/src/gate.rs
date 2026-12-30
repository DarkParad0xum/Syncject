//! Vor der Arbeit: das Master-Passwort, falls eins eingerichtet ist.

use syncject_app::i18n::{t, tf};
use frameject::look::Art;
use frameject::{dialog, ui};
use syncject_app::commands;
use syncject_core::error::CoreError;

use crate::app::App;
use crate::{dialogs, texts};

/// Ab dieser Länge gilt ein neues Master-Passwort.
pub const MIN_PASSWORD: usize = 8;
const WIDTH: f32 = 380.0;

#[derive(PartialEq)]
enum Step {
    Loading,
    /// Ohne lesbaren Datenordner geht nichts
    Fatal,
    Unlock,
    /// Ohne Master-Passwort eingerichtet, aber an einem anderen PC oder Windows-Konto
    Foreign,
}

pub struct Gate {
    step: Step,
    password: String,
    busy: bool,
    error: Option<CoreError>,
    /// Einmal in das Passwortfeld springen
    focus: bool,
}

impl Gate {
    fn new(step: Step) -> Gate {
        Gate { step, password: String::new(), busy: false, error: None, focus: true }
    }

    pub fn loading() -> Gate {
        Gate::new(Step::Loading)
    }

    pub fn unlock() -> Gate {
        Gate::new(Step::Unlock)
    }

    pub fn foreign() -> Gate {
        Gate::new(Step::Foreign)
    }

    pub fn fatal(e: CoreError) -> Gate {
        Gate { error: Some(e), ..Gate::new(Step::Fatal) }
    }
}

/// Was an einem neuen Master-Passwort und seiner Wiederholung nicht stimmt.
pub fn password_problem(new: &str, repeat: &str) -> Option<String> {
    if new.chars().count() < MIN_PASSWORD {
        Some(tf("Das Passwort braucht mindestens {} Zeichen.", "The password needs at least {} characters.", &[&MIN_PASSWORD.to_string()]))
    } else if new != repeat {
        Some(t("Die Wiederholung stimmt noch nicht.", "The repeated password does not match yet.").into())
    } else {
        None
    }
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(mut g) = app.gate.take() else { return };
    let (title, art) = match g.step {
        Step::Fatal => (t("Syncject kann nicht starten", "Syncject cannot start"), Art::Error),
        Step::Foreign => (t("Zugangsdaten nicht lesbar", "Credentials not readable"), Art::Lock),
        _ => (t("Syncject entsperren", "Unlock Syncject"), Art::Lock),
    };
    // Beim Start kurz nichts zeigen, meist geht es sofort weiter
    if g.step == Step::Loading {
        app.gate = Some(g);
        return;
    }
    let (mut go, mut reset) = (false, false);
    dialog::titled(ctx, dialogs::window(ctx, "anmelden", WIDTH), art, title, None, |ui| {
        ui.set_width(WIDTH);
        if g.step == Step::Foreign {
            ui.label(t(
                "Dieser Ordner wurde ohne Master-Passwort an einem anderen PC oder unter einem anderen Windows-Konto benutzt. Die Zugangsdaten darin lassen sich nur dort öffnen.",
                "This folder was used without a master password on another PC or under another Windows account. Its credentials can only be opened there.",
            ));
            ui.add_space(4.0);
            ui.label(t(
                "Richte dort ein Master-Passwort ein und kopiere den Ordner neu, oder fang hier ohne die gespeicherten Zugangsdaten an.",
                "Set up a master password there and copy the folder again, or start here without the stored credentials.",
            ));
        }
        if g.step == Step::Unlock {
            ui.label(t("Master-Passwort", "Master password"));
            let r = ui::password_edit(ui, &mut g.password, WIDTH - 8.0, !g.busy, None);
            if std::mem::take(&mut g.focus) {
                r.request_focus();
            }
            go = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        }
        if let Some(e) = &g.error {
            dialogs::error(ui, &texts::error(e));
        }
        ui.add_space(8.0);
        match g.step {
            Step::Unlock => {
                ui.horizontal(|ui| {
                    reset = ui.add_enabled(!g.busy, egui::Link::new(t("Passwort vergessen?", "Forgot password?"))).clicked();
                    dialog::footer_right(ui, |ui| {
                        let ready = !g.password.is_empty() && !g.busy;
                        let name = if g.busy { t("Bitte warten ...", "Please wait ...") } else { t("Entsperren", "Unlock") };
                        go = (go || ui::icon_button_w(ui, Art::Check, name, ready, 100.0).clicked()) && ready;
                    });
                });
            }
            Step::Foreign => dialog::footer_row(ui, |ui| reset = ui::icon_button(ui, Art::Trash, t("Ohne Zugangsdaten anfangen", "Start without credentials"), true).clicked()),
            _ => {}
        }
    });
    if go {
        (g.busy, g.error) = (true, None);
        let password = g.password.clone();
        app.bg.run(
            move |s| commands::unlock_impl(s, password),
            |app, r| match (r, &mut app.gate) {
                (Ok(()), _) => app.unlocked(),
                (Err(e), Some(g)) => {
                    (g.busy, g.focus, g.error) = (false, true, Some(e));
                    g.password.clear();
                }
                _ => {}
            },
        );
    }
    if reset {
        app.ask(
            t("Zugangsdaten löschen?", "Delete credentials?"),
            t(
                "Die gespeicherten Passwörter und Schlüssel werden gelöscht, Remotes und Jobs bleiben. Danach trägst du die Passwörter neu ein. Ein sync braucht vor dem nächsten Lauf wieder einen Probelauf. Wirklich löschen?",
                "The stored passwords and keys will be deleted, remotes and jobs are kept. You then enter the passwords again. A sync needs a dry run again before its next run. Really delete?",
            ),
            Art::Warning,
            |app| {
                app.bg.run(
                    |s| {
                        commands::reset_vault_impl(s)?;
                        commands::open_vault_impl(s)
                    },
                    |app, r| match r {
                        Ok(access) => app.accessed(access),
                        Err(e) => app.error(&e),
                    },
                );
            },
        );
    }
    app.gate = Some(g);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_passwords_need_length_and_repeat() {
        assert!(password_problem("kurz", "kurz").is_some());
        assert!(password_problem("lang genug", "anders").is_some());
        assert_eq!(password_problem("lang genug", "lang genug"), None);
        assert_eq!(password_problem("äöüßäöüß", "äöüßäöüß"), None);
    }
}
