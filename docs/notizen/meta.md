# rclone-Metadaten (core/meta.rs)

Quellen, immer mit `--config ""` (rclone 1.76.0 unter Windows akzeptiert das, es liest oder schreibt keine Config):

- Globale Optionen: `rclone --config "" rc --loopback options/info` -> Objekt `{ Abschnitt: [Option] }`
- Backends: `rclone --config "" config providers` -> Liste `[{ Name, Description, Options[] }]`

Cache: `cache\rclone-<version>-options.json` und `-backends.json` (Rohausgabe), Version aus `rclone version`. Die Version fragt `rclone_version` einmal je Prozess und exe (Schluessel: Pfad, Groesse, Aenderungszeit), danach kommt sie aus dem Speicher. Alle Aufrufe laufen mit `env_clear` und `base_env`, TEMP im Ordner `cache`.

Namen: options/info liefert `Name` mit Unterstrich (`max_delete`). Globale Optionen werden zu Flag-Namen mit Bindestrich (`max-delete`). Backend-Optionen behalten den Config-Schluessel (`key_file_pass`).

Abschnitte: nur `main`, `filter`, `log` (serve, mount, vfs, rc, ... sind fuer Jobs ohne Belang und kollidieren in den Namen). `group` ist der erste Eintrag aus `Groups` (z.B. "Performance"), sonst der Abschnittsname. Bei Backend-Optionen ist `group` das Feld `Provider`.

| rclone `Type` | OptionKind |
|---|---|
| `bool` | Bool |
| `Tristate` | Tristate |
| `Exclusive` und `Examples` nicht leer (LogLevel, CacheMode, `A\|B\|C`, ...) | Choice |
| `int`, `int64`, `uint32` ... | Int |
| `float64` | Float |
| `SizeSuffix` | Size |
| `Duration` | Duration |
| `stringArray`, `CommaSepList`, `SpaceSepList` | List |
| alles andere (`string`, `BwTimetable`, `Bits`, `Time`, `FileMode`, `Encoding`, `DumpFlags`) | Text |

Weitere Felder: `default` = `DefaultStr`, `advanced` = `Advanced`, `sensitive` = rohes `Sensitive`, `secret` = `IsPassword` oder (`Sensitive` und Name enthaelt secret, token, pass, key, sas, credential, private oder cookie, und endet nicht auf `_id`; Hosts, Benutzer, IDs sind sensibel aber nicht geheim), `choices` = `Examples` (`Value`, `Help`). `oauth` = Backend hat `token` und `client_id`.

Gesperrte Flags (`is_blocked`): `config`, `dry-run`, `interactive`, `progress`, `progress-terminal-title`, `cache-dir`, `verbose`, `quiet`, `use-json-log`, `stats`, `stats-*`, `log-*`, `rc`, `rc-*`, `dump` (schreibt Inhalte samt Zugangsdaten ins Log) und die Report-Flags von sync/copy `combined`, `differ`, `missing-on-src`, `missing-on-dst`, `match`, `error` (schreiben Dateien ausserhalb des App-Ordners).

Befehls-Flags: options/info kennt nur globale Optionen. `command_options()` ergaenzt fest `create-empty-src-dirs` (Bool, Gruppe "Sync"), sonst nichts.
