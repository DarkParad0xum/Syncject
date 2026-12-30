# Syncject

[Deutsch](README.de.md)

Syncject is a front end for [rclone](https://rclone.org) on Windows: set up remotes, build sync and copy jobs with every rclone
option, check them with a dry run and let Windows run them on a schedule. It is a single exe that keeps its data next to itself,
so you can take it with you.

![The job list with a running sync](docs/screenshots/list.png)

- **All rclone backends:** SFTP, SMB, WebDAV, S3, OneDrive, Google Drive and everything else rclone can do, with a form for each.
- **Dry run before every sync:** you see what would be transferred and deleted. A sync only runs after you have approved it, and
  the approval ends as soon as you change the job.
- **Schedules** through the Windows Task Scheduler, with history and a log for every run. Syncject itself need not be open.
- **Explorer with two panes:** your PC and a remote side by side, with copying, moving, renaming and editing of remote files.
- **Credentials always encrypted,** if you like with a master password of your own.
- **Seven languages:** English, German, French, Spanish, Italian, Portuguese and Dutch.
- **No graphics card and no browser component needed.** This also works in virtual machines and over Remote Desktop.

| | |
| --- | --- |
| ![Jobs as tiles](docs/screenshots/tiles.png) | ![Report of a dry run](docs/screenshots/dryrun.png) |
| Jobs as tiles in groups | Report of a dry run, then approve or not |
| ![Job form](docs/screenshots/form.png) | ![Explorer](docs/screenshots/explorer.png) |
| Job with all rclone options | Explorer with this PC and a remote |

The pictures show sample data.

## Getting started

You need 64-bit Windows 10 or 11 or a matching Windows Server. Download one of the packages from the
[Releases](https://github.com/DarkParad0xum/Syncject/releases) page:

| Package | For |
| --- | --- |
| `Syncject-<version>-windows-x64-portable.zip` | unpack it to any folder you can write to and start `syncject.exe` |
| `Syncject-<version>-windows-x64-user.msi` | installs for your own user with an entry in the start menu, no admin rights needed |

The packages are not signed with a code signing certificate, so Windows may show a warning on the first start. The checksums
are listed in `SHA256SUMS.txt` with every release.

## rclone

Syncject does the work with rclone, a separate program by other authors that is not included in the packages. On the first start
Syncject asks what to do:

![Question for rclone on the first start](docs/screenshots/rclone.png)

- **Download** gets the version Syncject was tested with from `downloads.rclone.org` (about 30 MB) and compares it with a checksum
  built into Syncject. If it does not match, the file is thrown away.
- **Own file** uses an `rclone.exe` you already have.
- **Later** changes nothing. You can come back to the question through the status bar.

Without Syncject's help: download rclone for Windows from <https://rclone.org/downloads/> and put `rclone.exe` next to
`syncject.exe`. If a later version of Syncject was tested with a newer rclone, it offers that one in the same way. It leaves an
rclone that is newer than the tested one alone.

## Master password

Passwords and tokens of the remotes are always encrypted in `syncject.json`. A master password is optional:

| | Without (default) | With |
| --- | --- | --- |
| Start | no question | asks for the password |
| The key | is kept by Windows for your account on this PC (DPAPI) | is derived from the password |
| Someone at your unlocked PC | can use Syncject | needs the password |
| Folder on another PC or account | jobs and remotes come along, the credentials cannot be read there | everything works with the password |

Set it up, change or remove it in the menu *File*. The credentials are kept.

## Schedules

A job with a schedule gets its own task in the Windows Task Scheduler that starts `syncject.exe --run <id>` without a window.

- A schedule belongs to one account on one computer. In a copy of the folder on another computer it does not run.
- *Run whether user is logged on or not* hands your Windows password to the Task Scheduler, Syncject does not store it.
- A sync without a valid approval is skipped and noted in the history.
- Jobs with a remote that needs a sign-in in the browser (such as OneDrive or Google Drive) cannot be scheduled.

## Updates

Syncject asks GitHub for a new version every 7 days, or when you choose *Help > Check for updates*. You see the changes first
and decide whether to install. An update is only installed if its signature and its checksum are right. The automatic check can be
turned off in the same window. Apart from that Syncject only talks to the remotes you set up, and to rclone.org when you ask for it.

## Your data

Everything is kept next to the exe, with the MSI in `%LOCALAPPDATA%\Programs\Syncject`:

| File | Content |
| --- | --- |
| `syncject.json`, `syncject.json.bak` | configuration, credentials encrypted |
| `history.jsonl` | one line per run |
| `logs\` | one log per run |
| `cache\`, `work\`, `locks\`, `explorer\` | temporary files |

Uninstalling the MSI removes the program and rclone, the configuration, history and logs stay.

## Building it yourself

You need Rust with the target `x86_64-pc-windows-msvc` and the Visual Studio Build Tools.

```powershell
cargo build --release -p syncject-gui
```

The program is then `target\release\syncject.exe`. `cargo test --workspace` runs the tests. Tests with the real rclone are left out,
they run with `scripts\fetch-rclone.ps1` and `cargo test -p syncject-app -- --ignored acceptance --test-threads=1`.
`make-release.ps1` builds the packages, for the MSI it needs [WiX 5](https://wixtoolset.org).

| Folder | Content |
| --- | --- |
| `crates\core\` | logic without a window: vault, rclone, runs, schedules, updater |
| `crates\app\` | state and commands, scheduled runs, languages |
| `crates\gui\` | the program itself |
| `crates\rclone-fake\` | stand-in for rclone in the tests |
| `Language\` | one file per language, `cargo test` reports missing texts |
| `vendor\frameject\` | the renderer, a copy that a test checks for changes |
| `tools\` | `licenses.py`, to be run after changes to the Rust packages |

Comments in the source are mostly in German.

## Translating

Unless you choose a language under *View > Language*, Syncject follows Windows. French, Spanish, Italian, Portuguese and Dutch were
translated with AI assistance and have not been checked by native speakers yet. Corrections are welcome as an issue. The
descriptions of the rclone options come from rclone and are always in English.

Every line in `Language\` holds the English text, a tab and the translation. A new language also needs an entry in
`crates\app\src\i18n.rs`.

## License

Syncject is available under the [MIT License](LICENSE), and so is the copy of Frameject. The licenses of the packages built into
the program are in [crates/gui/assets/LICENSES.txt](crates/gui/assets/LICENSES.txt) and in the program under *Help > About*. rclone
is a project of its own, also under the [MIT License](https://github.com/rclone/rclone/blob/master/COPYING). Syncject is not
affiliated with it. The lists of options and backends in `crates\core\tests\fixtures` were written by rclone.
