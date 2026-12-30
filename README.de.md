# Syncject

[English](README.md)

Syncject ist eine Oberfläche für [rclone](https://rclone.org) unter Windows: Remotes einrichten, Sync- und Copy-Jobs mit allen
rclone-Optionen anlegen, mit einem Probelauf prüfen und von Windows nach Zeitplan ausführen lassen. Es ist eine einzelne Exe, die
ihre Daten neben sich ablegt, und lässt sich deshalb einfach mitnehmen.

![Die Jobliste mit einem laufenden sync](docs/screenshots/list-de.png)

- **Alle Backends von rclone:** SFTP, SMB, WebDAV, S3, OneDrive, Google Drive und was rclone sonst noch kann, jeweils mit Formular.
- **Probelauf vor jedem sync:** Er zeigt, was übertragen und gelöscht würde. Ein sync läuft erst nach der Freigabe, und die gilt nur,
  bis der Job geändert wird.
- **Zeitpläne** über die Windows-Aufgabenplanung, mit Verlauf und Log zu jedem Lauf. Syncject muss dafür nicht offen sein.
- **Explorer mit zwei Spalten:** dieser PC und ein Remote nebeneinander, mit Kopieren, Verschieben, Umbenennen und Bearbeiten.
- **Zugangsdaten immer verschlüsselt,** auf Wunsch mit eigenem Master-Passwort.
- **Sieben Sprachen:** Deutsch, Englisch, Französisch, Spanisch, Italienisch, Portugiesisch und Niederländisch.
- **Ohne Grafikkarte und Browser-Komponente.** Das läuft auch in virtuellen Maschinen und über Remotedesktop.

| | |
| --- | --- |
| ![Jobs als Kacheln](docs/screenshots/tiles-de.png) | ![Bericht eines Probelaufs](docs/screenshots/dryrun-de.png) |
| Jobs als Kacheln in Gruppen | Bericht eines Probelaufs, danach Freigabe oder nicht |
| ![Job-Formular](docs/screenshots/form-de.png) | ![Explorer](docs/screenshots/explorer-de.png) |
| Job mit allen rclone-Optionen | Explorer mit diesem PC und einem Remote |

Die Bilder zeigen Beispieldaten.

## Loslegen

Nötig ist Windows 10 oder 11 mit 64 Bit oder ein passender Windows Server. Die Pakete stehen unter
[Releases](https://github.com/DarkParad0xum/Syncject/releases):

| Paket | Für |
| --- | --- |
| `Syncject-<Version>-windows-x64-portable.zip` | in einen beliebigen beschreibbaren Ordner entpacken und `syncject.exe` starten |
| `Syncject-<Version>-windows-x64-user.msi` | Installation nur für den eigenen Benutzer mit Eintrag im Startmenü, ohne Adminrechte |

Die Pakete tragen kein Zertifikat zur Codesignatur, Windows zeigt beim ersten Start deshalb vielleicht eine Warnung. Die Prüfsummen
stehen bei jedem Release in `SHA256SUMS.txt`.

## rclone

Die eigentliche Arbeit macht rclone, ein eigenständiges Programm anderer Autoren. In den Paketen ist es nicht enthalten. Beim ersten
Start fragt Syncject deshalb:

![Frage nach rclone beim ersten Start](docs/screenshots/rclone-de.png)

- **Herunterladen** holt die Fassung, mit der Syncject getestet ist, von `downloads.rclone.org` (etwa 30 MB) und vergleicht sie mit
  einer fest eingebauten Prüfsumme. Passt die nicht, wird die Datei verworfen.
- **Eigene Datei** nimmt eine `rclone.exe`, die schon da ist.
- **Später** ändert nichts. Über die Statusleiste geht es jederzeit zurück zur Frage.

Von Hand geht es auch: rclone für Windows von <https://rclone.org/downloads/> laden und `rclone.exe` neben `syncject.exe` legen. Ist
eine spätere Version von Syncject mit einer neueren Fassung getestet, bietet es diese auf demselben Weg an. Eine rclone, die neuer
als die getestete ist, bleibt in Ruhe.

## Master-Passwort

Passwörter und Tokens der Remotes liegen immer verschlüsselt in `syncject.json`. Ein Master-Passwort ist freiwillig:

| | Ohne (Standard) | Mit |
| --- | --- | --- |
| Start | ohne Abfrage | fragt nach dem Passwort |
| Der Schlüssel | verwahrt Windows für dieses Konto auf diesem PC (DPAPI) | wird aus dem Passwort berechnet |
| Wer am entsperrten PC sitzt | kann Syncject benutzen | braucht das Passwort |
| Ordner auf einem anderen PC oder Konto | Jobs und Remotes gehen mit, die Zugangsdaten sind dort nicht lesbar | mit dem Passwort läuft alles weiter |

Einrichten, ändern und wieder entfernen geht im Menü *Datei*. Die Zugangsdaten bleiben dabei erhalten.

## Zeitpläne

Ein Job mit Zeitplan bekommt eine eigene Aufgabe in der Windows-Aufgabenplanung, die `syncject.exe --run <id>` ohne Fenster startet.

- Ein Zeitplan gehört zu einem Konto auf einem Rechner. In einer Kopie des Ordners auf einem anderen Rechner läuft er nicht.
- *Auch ohne Anmeldung ausführen* übergibt das Windows-Passwort an die Aufgabenplanung, Syncject speichert es nicht.
- Ein sync ohne gültige Freigabe wird übersprungen und im Verlauf vermerkt.
- Jobs mit einem Remote, das eine Anmeldung im Browser braucht (etwa OneDrive oder Google Drive), sind nicht planbar.

## Updates

Syncject fragt alle 7 Tage bei GitHub nach einer neuen Version, dazu von Hand über *Hilfe > Nach Updates suchen*. Zuerst stehen
die Änderungen da, dann entscheidet man selbst. Installiert wird nur, wenn Signatur und Prüfsumme stimmen. Die automatische Suche
lässt sich im selben Fenster abschalten. Sonst spricht Syncject nur mit den eingerichteten Remotes und auf Wunsch mit rclone.org.

## Deine Daten

Alles liegt neben der Exe, bei der MSI in `%LOCALAPPDATA%\Programs\Syncject`:

| Datei | Inhalt |
| --- | --- |
| `syncject.json`, `syncject.json.bak` | Konfiguration, Zugangsdaten verschlüsselt |
| `history.jsonl` | eine Zeile je Lauf |
| `logs\` | ein Log je Lauf |
| `cache\`, `work\`, `locks\`, `explorer\` | vorübergehende Dateien |

Beim Deinstallieren der MSI gehen das Programm und rclone weg, Konfiguration, Verlauf und Logs bleiben.

## Selbst bauen

Nötig sind Rust mit dem Ziel `x86_64-pc-windows-msvc` und die Visual Studio Build Tools.

```powershell
cargo build --release -p syncject-gui
```

Das Programm ist dann `target\release\syncject.exe`. `cargo test --workspace` startet die Tests. Die Tests mit dem echten rclone
bleiben dabei außen vor, sie laufen mit `scripts\fetch-rclone.ps1` und
`cargo test -p syncject-app -- --ignored acceptance --test-threads=1`. `make-release.ps1` baut die Pakete, für die MSI braucht es
[WiX 5](https://wixtoolset.org).

| Ordner | Inhalt |
| --- | --- |
| `crates\core\` | Logik ohne Fenster: Tresor, rclone, Läufe, Zeitpläne, Updater |
| `crates\app\` | Zustand und Befehle, geplante Läufe, Sprachen |
| `crates\gui\` | das Programm selbst |
| `crates\rclone-fake\` | Ersatz für rclone in den Tests |
| `Language\` | eine Datei je Sprache, `cargo test` meldet fehlende Texte |
| `vendor\frameject\` | der Zeichenkern, eine Kopie, die ein Test auf Änderungen prüft |
| `tools\` | `licenses.py`, nach Änderungen an den Rust-Paketen ausführen |

## Übersetzen

Ohne Auswahl unter *Ansicht > Sprache* richtet sich Syncject nach Windows. Französisch, Spanisch, Italienisch, Portugiesisch und
Niederländisch sind mit KI-Hilfe übersetzt und noch nicht von Muttersprachlern geprüft. Korrekturen gern als Issue. Die
Beschreibungen der rclone-Optionen kommen von rclone selbst und sind immer englisch.

Jede Zeile in `Language\` enthält den englischen Text, einen Tabulator und die Übersetzung. Eine neue Sprache braucht dazu einen
Eintrag in `crates\app\src\i18n.rs`.

## Lizenz

Syncject steht unter der [MIT-Lizenz](LICENSE), die Kopie von Frameject ebenso. Die Lizenzen der eingebauten Pakete stehen in
[crates/gui/assets/LICENSES.txt](crates/gui/assets/LICENSES.txt) und im Programm unter *Hilfe > Über*. rclone ist ein eigenes Projekt,
ebenfalls unter der [MIT-Lizenz](https://github.com/rclone/rclone/blob/master/COPYING). Syncject gehört nicht dazu. Die Listen der Optionen und
Backends in `crates\core\tests\fixtures` stammen von rclone.
