//! Texte zu den Schluesseln, die Kern und Programmschicht liefern (`CoreError`, Gruende eines Zeitplans).

use syncject_app::i18n::t;
use syncject_core::error::CoreError;

/// Schluessel, deutsch, englisch. `{name}` wird durch das Argument ersetzt.
const TEXTS: &[(&str, &str, &str)] = &[
    ("app.open_failed", "{path} lässt sich nicht öffnen: {detail}", "Cannot open {path}: {detail}"),
    ("backend.unknown", "Unbekannter Remote-Typ: {backend}", "Unknown remote type: {backend}"),
    ("command.multiline_value", "Das Feld {field} darf keinen Zeilenumbruch enthalten.", "The field {field} must not contain a line break."),
    ("command.write_failed", "{what} unter {path} lässt sich nicht schreiben: {detail}", "Cannot write {what} at {path}: {detail}"),
    ("config.broken", "Die Konfiguration {path} ist beschädigt und es gibt keine Sicherung: {detail}", "The configuration {path} is damaged and there is no backup: {detail}"),
    ("config.read_failed", "Die Konfiguration {path} lässt sich nicht lesen: {detail}", "Cannot read the configuration {path}: {detail}"),
    ("config.write_failed", "Die Konfiguration lässt sich nicht speichern: {detail}", "Cannot save the configuration: {detail}"),
    ("download.cancelled", "Der Download wurde abgebrochen.", "The download was cancelled."),
    ("download.incomplete", "Der Download ist abgerissen. Versuch es noch einmal.", "The download was cut off. Please try again."),
    ("dryrun.cancelled", "Der Probelauf wurde abgebrochen und kann nicht freigegeben werden.", "The dry run was cancelled and cannot be approved."),
    ("dryrun.has_errors", "Der Probelauf hatte {count} Fehler.", "The dry run had {count} errors."),
    ("dryrun.log_unreadable", "Das Log {path} lässt sich nicht lesen: {detail}", "Cannot read the log {path}: {detail}"),
    ("dryrun.not_dryrun", "Dieser Lauf war kein Probelauf.", "This run was not a dry run."),
    ("dryrun.stale", "Der Job wurde seit dem Probelauf geändert. Starte einen neuen Probelauf.", "The job has changed since the dry run. Start a new dry run."),
    ("explorer.bad_name", "Ungültiger Name: {name}", "Invalid name: {name}"),
    ("explorer.file_locked", "Die Datei ist gerade von einem anderen Programm gesperrt und lässt sich nicht öffnen (etwa von Windows selbst). rclone meldet: {detail}", "The file is locked by another program right now and cannot be opened (for example by Windows itself). rclone says: {detail}"),
    ("explorer.into_itself", "{name} kann nicht in sich selbst kopiert oder verschoben werden.", "{name} cannot be copied or moved into itself."),
    ("explorer.name_taken", "{name} gibt es hier schon.", "{name} already exists here."),
    ("explorer.not_a_file", "{name} ist ein Ordner.", "{name} is a folder."),
    ("explorer.not_found", "{name} gibt es nicht mehr.", "{name} no longer exists."),
    ("explorer.nothing_selected", "Nichts ausgewählt.", "Nothing selected."),
    ("explorer.open_state", "Die Liste der geöffneten Dateien lässt sich nicht speichern: {detail}", "The list of opened files cannot be saved: {detail}"),
    ("explorer.open_unknown", "Diese geöffnete Datei ist nicht mehr bekannt.", "This opened file is no longer known."),
    ("explorer.rc_auth", "Der rclone-Dienst des Explorers lehnt den Zugang ab.", "The explorer's rclone service refuses access."),
    ("explorer.rc_down", "Der rclone-Dienst des Explorers antwortet nicht.", "The explorer's rclone service does not respond."),
    ("explorer.rc_failed", "rclone meldet: {detail}", "rclone says: {detail}"),
    ("explorer.rcd_start_failed", "Der rclone-Dienst des Explorers startet nicht: {detail}", "The explorer's rclone service does not start: {detail}"),
    ("explorer.remote_changed", "{name} wurde auf dem Remote inzwischen geändert.", "{name} has been changed on the remote in the meantime."),
    ("explorer.remote_unusable", "Dieses Remote ist im Explorer nicht verfügbar (OAuth oder SFTP ohne Host-Key).", "This remote is not available in the explorer (OAuth or SFTP without host key)."),
    ("explorer.restart_pending", "Dieses Remote wurde geändert. Der Explorer übernimmt das, sobald die laufende Übertragung fertig ist.", "This remote was changed. The explorer picks it up as soon as the running transfer is done."),
    ("explorer.same_place", "Quelle und Ziel sind derselbe Ordner.", "Source and target are the same folder."),
    ("explorer.side_no_host_key", "Host-Key fehlt, im Remote speichern", "host key missing, save it in the remote"),
    ("explorer.side_oauth", "Online-Dienst, im Explorer nicht verfügbar", "online service, not available in the explorer"),
    ("explorer.side_unknown_backend", "Backend unbekannt", "unknown backend"),
    ("explorer.updating", "Ein Update wird installiert, der Explorer ist so lange aus.", "An update is being installed, the explorer is off until then."),
    ("group.missing", "Die Gruppe gibt es nicht mehr.", "The group no longer exists."),
    ("group.name_empty", "Die Gruppe braucht einen Namen.", "The group needs a name."),
    ("group.name_taken", "Eine Gruppe {name} gibt es schon.", "A group {name} already exists."),
    ("history.not_found", "Diesen Lauf gibt es im Verlauf nicht mehr.", "This run is no longer in the history."),
    ("history.read_failed", "Der Verlauf {path} lässt sich nicht lesen: {detail}", "Cannot read the history {path}: {detail}"),
    ("history.write_failed", "Der Verlauf {path} lässt sich nicht schreiben: {detail}", "Cannot write the history {path}: {detail}"),
    ("job.disabled", "Der Job {job} ist deaktiviert.", "The job {job} is disabled."),
    ("job.flag_blocked", "Die Option --{flag} setzt Syncject selbst, sie ist im Job nicht erlaubt.", "Syncject sets --{flag} itself, it is not allowed in a job."),
    ("job.flag_secret", "Die Option --{flag} ist ein Geheimnis. Trag sie im Passwortfeld ein, nicht als normalen Wert.", "The option --{flag} is a secret. Enter it in its password field, not as a plain value."),
    ("job.icons_local_only", "Ordnersymbole lassen sich nur auf einem lokalen Ziel reparieren.", "Folder icons can only be repaired on a local target."),
    ("job.missing", "Den Job gibt es nicht mehr.", "This job no longer exists."),
    ("meta.bad_json", "rclone hat unerwartete Daten geliefert ({what}): {detail}", "rclone returned unexpected data ({what}): {detail}"),
    ("path.outside_root", "{path} liegt außerhalb des App-Ordners.", "{path} is outside the app folder."),
    ("rclone.bad_version", "{path} meldet keine lesbare rclone-Version.", "{path} does not report a readable rclone version."),
    ("rclone.busy", "Solange rclone läuft, lässt es sich nicht ersetzen.", "rclone cannot be replaced while it is running."),
    ("rclone.checksum", "Die geladene Datei ist nicht die erwartete und wurde verworfen.", "The downloaded file is not the expected one and was discarded."),
    ("rclone.missing", "rclone fehlt. Erwartet unter {path}.", "rclone is missing. Expected at {path}."),
    ("rclone.obscure_failed", "rclone konnte ein Passwort nicht verschleiern: {detail}", "rclone could not obscure a password: {detail}"),
    ("rclone.read_failed", "Die Datei {path} lässt sich nicht lesen: {detail}", "Cannot read the file {path}: {detail}"),
    ("rclone.run_failed", "rclone ließ sich nicht ausführen: {detail}", "Cannot run rclone: {detail}"),
    ("rclone.write_failed", "rclone lässt sich nicht nach {path} schreiben: {detail}", "Cannot write rclone to {path}: {detail}"),
    ("remote.authorize_failed", "Die Anmeldung beim Anbieter ist fehlgeschlagen: {detail}", "Signing in with the provider failed: {detail}"),
    ("remote.field_secret", "Das Feld {field} ist ein Geheimnis. Trag es im Passwortfeld ein, nicht als normalen Wert.", "The field {field} is a secret. Enter it in its password field, not as a plain value."),
    ("remote.host_key_failed", "Der Host-Key von {host}:{port} ließ sich nicht holen: {detail}", "Cannot fetch the host key of {host}:{port}: {detail}"),
    ("remote.hostkey_required", "Für {remote} fehlt der Host-Key. Hol ihn im Remote-Formular und prüfe ihn.", "{remote} has no host key. Fetch it in the remote form and check it."),
    ("remote.in_use", "Das Remote wird noch von diesen Jobs benutzt: {jobs}", "The remote is still used by these jobs: {jobs}"),
    ("remote.key_file_failed", "Die Schlüsseldatei {path} lässt sich nicht lesen: {detail}", "Cannot read the key file {path}: {detail}"),
    ("remote.key_missing", "Der gewählte SSH-Key ist nicht mehr da. Wähl ihn noch einmal.", "The chosen SSH key is gone. Please choose it again."),
    ("remote.list_failed", "Der Ordner {path} lässt sich nicht auflisten: {detail}", "Cannot list the folder {path}: {detail}"),
    ("remote.missing", "Das Remote gibt es nicht mehr.", "This remote no longer exists."),
    ("remote.test_failed", "Verbindungstest fehlgeschlagen: {detail}", "Connection test failed: {detail}"),
    ("remote.token_missing", "Die Anmeldung ist abgelaufen. Melde dich noch einmal an.", "The sign-in has expired. Please sign in again."),
    ("run.already_running", "Der Job läuft schon.", "The job is already running."),
    ("run.lock_failed", "Die Sperrdatei des Jobs lässt sich nicht anlegen: {detail}", "The job's lock file cannot be created: {detail}"),
    ("run.needs_dryrun", "Ein sync braucht erst einen freigegebenen Probelauf.", "A sync needs an approved dry run first."),
    ("run.not_found", "Den Lauf gibt es nicht mehr.", "This run no longer exists."),
    ("run.remote_busy", "Ein Remote dieses Jobs ist gerade von einem anderen Lauf belegt.", "A remote of this job is in use by another run."),
    ("run.start_failed", "{what} ließ sich nicht starten: {detail}", "Cannot start {what}: {detail}"),
    ("run.token_readback_failed", "Das erneuerte Token unter {path} ließ sich nicht zurücklesen: {detail}", "Cannot read back the renewed token at {path}: {detail}"),
    ("schedule.access_denied", "Die Aufgabenplanung verweigert den Zugriff.", "Task Scheduler denies access."),
    ("schedule.account_failed", "Das Windows-Konto ließ sich nicht ermitteln: {detail}", "The Windows account could not be determined: {detail}"),
    ("schedule.bad_interval", "Intervall zwischen 5 Minuten und 7 Tagen.", "Interval between 5 minutes and 7 days."),
    ("schedule.bad_password", "Windows lehnt das Passwort ab.", "Windows rejects the password."),
    ("schedule.bad_time", "Uhrzeit als HH:MM angeben, etwa 02:30.", "Enter the time as HH:MM, e.g. 02:30."),
    ("schedule.boot_unsupported", "\"Beim Hochfahren\" braucht Adminrechte und wird nicht angeboten. Täglich mit Nachholen oder \"Beim Anmelden\" nehmen.", "\"At startup\" needs admin rights and is not offered. Use daily (missed runs catch up) or \"At logon\"."),
    ("schedule.key_missing", "Der Schlüssel für geplante Läufe fehlt.", "The key for scheduled runs is missing."),
    ("schedule.key_seal_failed", "Der Schlüssel für geplante Läufe ließ sich nicht sichern: {detail}", "The key for scheduled runs could not be saved: {detail}"),
    ("schedule.key_stale", "Der Schlüssel für geplante Läufe passt nicht mehr zum Tresor.", "The key for scheduled runs no longer matches the vault."),
    ("schedule.key_unreadable", "Der Schlüssel für geplante Läufe lässt sich hier nicht öffnen.", "The key for scheduled runs cannot be opened here."),
    ("schedule.no_batch_right", "Dieses Konto darf nicht als Batchauftrag laufen (Richtlinie). Ohne Anmeldung geht hier nicht.", "This account may not log on as a batch job (policy). Running without logon is not possible here."),
    ("schedule.no_weekdays", "Mindestens einen Wochentag wählen.", "Pick at least one weekday."),
    ("schedule.oauth", "Jobs mit einem Online-Dienst (OAuth) lassen sich nicht planen.", "Jobs using an online service (OAuth) cannot be scheduled."),
    ("schedule.p.approval", "Freigabe fehlt, geplanter Sync wird übersprungen", "Approval missing, scheduled sync will be skipped"),
    ("schedule.p.key", "Schlüssel für geplante Läufe fehlt, Job neu speichern", "Key for scheduled runs missing, save the job again"),
    ("schedule.p.other_host", "Geplant auf {host}", "Scheduled on {host}"),
    ("schedule.p.password", "Windows-Passwort neu eingeben (Job bearbeiten)", "Enter the Windows password again (edit job)"),
    ("schedule.p.task_missing", "Aufgabe fehlt in der Aufgabenplanung, Job neu speichern", "Task missing in Task Scheduler, save the job again"),
    ("schedule.p.task_path", "Aufgabe zeigt auf einen anderen Ordner, Job neu speichern", "Task points to another folder, save the job again"),
    ("schedule.password_needed", "Für \"Auch ohne Anmeldung ausführen\" das Windows-Passwort eingeben.", "Enter the Windows password for \"Run whether user is logged on or not\"."),
    ("schedule.register_failed", "Die Aufgabe ließ sich nicht anlegen ({code}).", "The task could not be created ({code})."),
    ("schedule.skip.approval", "Freigabe fehlt", "approval missing"),
    ("schedule.skip.disabled", "Job deaktiviert", "Job disabled"),
    ("schedule.skip.error", "Fehler vor dem Start", "error before start"),
    ("schedule.skip.key", "Schlüssel fehlt", "key missing"),
    ("schedule.skip.no_job", "Job gibt es nicht mehr", "job no longer exists"),
    ("schedule.skip.no_schedule", "kein Zeitplan", "no schedule"),
    ("schedule.skip.oauth", "Online-Dienst nicht planbar", "online service cannot be scheduled"),
    ("schedule.skip.other_host", "Zeitplan gehört zu einem anderen Rechner", "schedule belongs to another computer"),
    ("schedule.skip.running", "lief noch", "was still running"),
    ("schedule.task_failed", "Fehler der Aufgabenplanung ({code}).", "Task Scheduler error ({code})."),
    ("schedule.task_missing", "Die Aufgabe fehlt in der Aufgabenplanung.", "The task is missing in Task Scheduler."),
    ("startup.no_exe_path", "Der Ordner der App ist nicht ermittelbar: {detail}", "Cannot determine the app folder: {detail}"),
    ("startup.not_writable", "Der App-Ordner {path} ist nicht beschreibbar. Lege Syncject in einen Ordner, in dem du schreiben darfst.", "The app folder {path} is not writable. Put Syncject in a folder you can write to."),
    ("update.bad_answer", "Unerwartete Antwort vom Server: {detail}", "Unexpected answer from the server: {detail}"),
    ("update.bad_key", "Der Signaturschlüssel ist ungültig: {detail}", "The signing key is invalid: {detail}"),
    ("update.bad_url", "Ungültige Release-Adresse: {url}", "Invalid release address: {url}"),
    ("update.bad_zip", "Die geladene Datei ist kein gültiges ZIP-Archiv.", "The downloaded file is not a valid ZIP archive."),
    ("update.busy", "Solange ein Job läuft, kann Syncject nicht aktualisiert werden.", "Syncject cannot be updated while a job is running."),
    ("update.checksum", "Prüfsumme passt nicht: {name}", "Checksum does not match: {name}"),
    ("update.denied", "Anmeldung abgelehnt: kein Zugang zu den Releases.", "Sign-in refused: no access to the releases."),
    ("update.managed", "Diese Installation wird zentral verteilt. Das Update kommt über die IT und nicht über Syncject.", "This installation is distributed centrally. The update comes from IT and not through Syncject."),
    ("update.missing_file", "Fehlt im Release: {name}", "Missing in the release: {name}"),
    ("update.no_manifest", "Das Release {version} hat keine Update-Information.", "Release {version} has no update information."),
    ("update.not_in_zip", "Nicht im Archiv: {name}", "Not in the archive: {name}"),
    ("update.not_signed", "Die Update-Information ist nicht vom Herausgeber signiert.", "The update information is not signed by the publisher."),
    ("update.nothing_found", "Erst nach Updates suchen.", "Check for updates first."),
    ("update.rate_limit", "GitHub nimmt gerade keine weiteren Abfragen von hier an. Versuch es in einer Stunde noch einmal.", "GitHub does not accept further requests from here right now. Please try again in an hour."),
    ("update.release_io", "Release-Werkzeug: {path}: {detail}", "Release tool: {path}: {detail}"),
    ("update.release_missing", "Fehlt im Release-Ordner: {name}", "Missing in the release folder: {name}"),
    ("update.restart_failed", "Syncject ließ sich nicht neu starten: {detail}", "Could not restart Syncject: {detail}"),
    ("update.server", "Serverfehler {status}: {url}", "Server error {status}: {url}"),
    ("update.swap_failed", "Die Datei {path} ließ sich nicht ersetzen: {detail}", "Could not replace {path}: {detail}"),
    ("update.unreachable", "Server nicht erreichbar: {detail}", "Server not reachable: {detail}"),
    ("update.wrong_key", "{path} passt nicht zum eingebauten öffentlichen Schlüssel.", "{path} does not match the built-in public key."),
    ("vault.busy", "Solange ein Job oder eine Übertragung läuft, lässt sich Syncject nicht sperren.", "Syncject cannot be locked while a job or a transfer is running."),
    ("vault.corrupt", "Der Tresor ist beschädigt.", "The vault is damaged."),
    ("vault.exists", "Ein Master-Passwort ist schon festgelegt.", "A master password is already set."),
    ("vault.locked", "Syncject ist gesperrt. Entsperre es zuerst.", "Syncject is locked. Unlock it first."),
    ("vault.no_password", "Sperren geht nur mit einem Master-Passwort. Du richtest es im Menü Datei ein.", "Locking needs a master password. You can set one up in the File menu."),
    ("vault.not_set_up", "Es ist noch kein Master-Passwort festgelegt.", "No master password has been set yet."),
    ("vault.password_empty", "Das Passwort darf nicht leer sein.", "The password must not be empty."),
    ("vault.wrong_password", "Das Passwort stimmt nicht.", "Wrong password."),
];

fn find(key: &str) -> Option<&'static str> {
    TEXTS.iter().chain(crate::edition::TEXTS).find(|x| x.0 == key).map(|x| t(x.1, x.2))
}

/// Text zu einem Schluessel ohne Argumente, etwa `schedule.skip.approval`.
pub fn text(key: &str) -> String {
    find(key).map_or_else(|| key.to_string(), str::to_string)
}

pub fn error(e: &CoreError) -> String {
    let Some(text) = find(&e.key) else { return e.to_string() };
    let mut out = text.to_string();
    for (name, value) in &e.args {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Jeder Schluessel aus `CoreError::new("...")` in Kern und Programmschicht hat einen Text.
    #[test]
    fn every_error_has_a_text() {
        let mut missing = Vec::new();
        for dir in ["core", "app"] {
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(dir).join("src");
            for f in std::fs::read_dir(dir).unwrap().flatten() {
                // Texte dazu hat nur die Fassung, die etwas übernehmen kann
                if crate::edition::TEXTS.is_empty() && f.file_name() == "import.rs" {
                    continue;
                }
                let source = std::fs::read_to_string(f.path()).unwrap_or_default();
                let source = source.split("#[cfg(test)]").next().unwrap_or_default();
                for part in source.split("CoreError::new(").skip(1) {
                    let Some(key) = part.trim_start().strip_prefix('"').and_then(|p| p.split('"').next()) else { continue };
                    if find(key).is_none() {
                        missing.push(key.to_string());
                    }
                }
            }
        }
        assert!(missing.is_empty(), "ohne Text: {missing:?}");
    }

    #[test]
    fn arguments_are_filled_in() {
        syncject_app::i18n::set(Some(&syncject_core::model::Lang::De));
        let e = CoreError::new("remote.in_use").arg("jobs", "A, B");
        assert_eq!(error(&e), "Das Remote wird noch von diesen Jobs benutzt: A, B");
        assert_eq!(error(&CoreError::new("neu.unbekannt")), "neu.unbekannt");
    }
}
