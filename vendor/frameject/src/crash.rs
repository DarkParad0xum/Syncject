//! Absturzberichte: ein Panic oder ein Fehler einer Windows-Komponente schreibt eine Textdatei in den
//! Ordner, den das Programm nennt, sonst wäre ein Absturz nur ein verschwundenes Fenster. Der nächste
//! Start meldet sie (`take`).
//! In einen Bericht kommt nur, was der Quelltext vorgibt: Inhalte von Texten nie, sie könnten
//! Kennwörter sein (`redact`).

use crate::i18n::t;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

/// Endung eines noch nicht gemeldeten Berichts, danach nur noch `.txt`.
const NEW: &str = ".neu.txt";
const PREFIX: &str = "absturz-";
/// So viele Berichte bleiben liegen.
const KEEP: usize = 20;
/// So viele Einträge schreibt ein Lauf höchstens, falls ein Hintergrund-Thread immer wieder fällt.
const MAX_ENTRIES: usize = 10;
/// Zeile im Bericht: das Programm war danach weg, ohne dass es jemand beendet hat.
const FATAL: &str = "[beendet]";

struct Run {
    since: Instant,
    main: std::thread::ThreadId,
    /// Name und Version des Programms
    program: String,
    file: PathBuf,
}

static START: OnceLock<Run> = OnceLock::new();
static ENTRIES: AtomicUsize = AtomicUsize::new(0);
static EXITING: AtomicBool = AtomicBool::new(false);

/// Ab hier landen Abstürze in einem Bericht. Aufruf im Haupt-Thread. `program`: Name und Version, etwa
/// `concat!("Vorlage ", env!("CARGO_PKG_VERSION"))`. `dir`: je Person und PC, etwa unter
/// `%LOCALAPPDATA%`, nicht im Netz.
pub fn install(program: &str, dir: &Path) {
    let file = dir.join(format!("{PREFIX}{}-{}{NEW}", now().0, std::process::id()));
    let run = Run { since: Instant::now(), main: std::thread::current().id(), program: program.into(), file };
    if START.set(run).is_err() {
        return;
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let cur = std::thread::current();
        let main = START.get().is_some_and(|s| s.main == cur.id());
        let message = message(info.payload());
        // Aus einem Rückruf von Windows heraus endet jeder Panic mit dem Prozess, egal in welchem Thread
        let fatal = main || message.contains("cannot unwind");
        let place = info.location().map(|l| format!("{}:{}:{}", short_path(l.file()), l.line(), l.column())).unwrap_or_default();
        record(fatal, cur.name().unwrap_or("-"), &place, &message);
        before(info);
    }));
    fault::install();
}

/// Das Programm geht gerade zu: ein Absturz kommt noch in den Bericht, gilt aber nicht mehr als
/// unerwartetes Ende.
pub fn exiting() {
    EXITING.store(true, Ordering::Relaxed);
}

fn record(fatal: bool, thread: &str, place: &str, message: &str) {
    let Some(run) = START.get() else { return };
    // Der tödliche Eintrag kommt immer hinein
    if ENTRIES.fetch_add(1, Ordering::Relaxed) >= MAX_ENTRIES && !fatal {
        return;
    }
    let fatal = fatal && !EXITING.load(Ordering::Relaxed);
    write_entry(&run.file, &entry(&run.program, fatal, run.since.elapsed().as_secs(), thread, place, message));
}

/// Ortszeit für den Dateinamen (`20261223-140509`) und zum Lesen (`23.12.2026 14:05:09`).
fn now() -> (String, String) {
    // SAFETY: füllt nur das übergebene Feld
    let t = unsafe {
        let mut t = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        t
    };
    let (y, mo, d, h, mi, s) = (t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    (format!("{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}"), format!("{d:02}.{mo:02}.{y:04} {h:02}:{mi:02}:{s:02}"))
}

fn entry(program: &str, fatal: bool, uptime: u64, thread: &str, place: &str, message: &str) -> String {
    let lines = [
        format!("{program}, {}", now().1),
        format!("{}: {:02}:{:02}:{:02}", t("Läuft seit", "Running for"), uptime / 3600, uptime / 60 % 60, uptime % 60),
        format!("Thread: {thread}"),
        format!("{}: {place}", t("Stelle", "Location")),
        format!("{}: {message}", t("Meldung", "Message")),
        if fatal { FATAL.to_string() } else { t("Das Programm lief weiter oder wurde gerade beendet.", "The program kept running or was just being closed.").to_string() },
    ];
    lines.join("\r\n") + "\r\n\r\n"
}

fn write_entry(file: &Path, text: &str) {
    if let Some(d) = file.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = f.write_all(text.as_bytes());
        let _ = f.sync_all();
    }
}

/// Quelldatei ohne den Weg auf dem Rechner, der gebaut hat.
fn short_path(p: &str) -> &str {
    let at = p.rfind("registry\\src\\").map(|i| i + 13).or_else(|| p.rfind("registry/src/").map(|i| i + 13));
    match at {
        // Danach steht noch der Name der Quelle
        Some(i) => p[i..].split_once(['\\', '/']).map_or(&p[i..], |x| x.1),
        None => p,
    }
}

fn message(payload: &(dyn std::any::Any + Send)) -> String {
    match (payload.downcast_ref::<&'static str>(), payload.downcast_ref::<String>()) {
        // Steht so im Quelltext
        (Some(s), _) => s.to_string(),
        (_, Some(s)) => redact(s),
        _ => "-".into(),
    }
}

/// Zusammengesetzte Meldung ohne Inhalte: Schluss am ersten Anführungszeichen oder an der ersten
/// Liste. Zahlen und die festen Wörter von Rust bleiben. Rust selbst druckt bei falsch
/// geschnittenen Texten den ganzen Text.
fn redact(s: &str) -> String {
    const KNOWN: [&str; 9] = ["`Result::unwrap()`", "`Result::expect()`", "`Option::unwrap()`", "`Option::expect()`", "`Err`", "`Ok`", "`None`", "`left == right`", "`left != right`"];
    let mut out = String::new();
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        if out.chars().count() >= 400 {
            return out + " ...";
        }
        if let Some(k) = KNOWN.iter().find(|k| rest.starts_with(**k)) {
            out.push_str(k);
            rest = &rest[k.len()..];
            continue;
        }
        let next = rest[c.len_utf8()..].chars().next();
        // Apostroph im Wort ("can't")
        let inside = c == '\'' && out.chars().last().is_some_and(char::is_alphabetic) && next.is_some_and(char::is_alphabetic);
        if matches!(c, '`' | '"' | '\'' | '[' | '\u{201e}' | '\u{201c}') && !inside {
            return out + "...";
        }
        out.push(if c.is_control() { ' ' } else { c });
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// Bericht eines früheren Laufs.
#[derive(Debug, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    /// Das Programm war danach weg
    pub fatal: bool,
}

/// Noch nicht gemeldete Berichte, älteste zuerst. Sie gelten damit als gemeldet; alte Berichte
/// über `KEEP` hinaus gehen weg.
pub fn take(dir: &Path) -> Vec<Found> {
    let names = || -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.starts_with(PREFIX) && n.ends_with(".txt"))
            .collect();
        v.sort();
        v
    };
    let mut out = Vec::new();
    for n in names().iter().filter(|n| n.ends_with(NEW)) {
        let (old, new) = (dir.join(n), dir.join(format!("{}.txt", n.trim_end_matches(NEW))));
        if std::fs::rename(&old, &new).is_ok() {
            let fatal = std::fs::read(&new).is_ok_and(|b| String::from_utf8_lossy(&b).lines().any(|l| l == FATAL));
            out.push(Found { path: new, fatal });
        }
    }
    let all = names();
    for n in &all[..all.len().saturating_sub(KEEP)] {
        let _ = std::fs::remove_file(dir.join(n));
    }
    out
}

/// Fehler außerhalb von Rust (Zugriffsverletzung, Stapelüberlauf): Windows ruft den Filter im
/// kaputten Thread auf. Der merkt nur Nummer und Adresse, geschrieben wird in einem Thread, der dafür
/// schon bereitsteht. Hängt der (Speicherverwaltung gesperrt), endet das Programm nach 3 Sekunden
/// ohne Bericht.
mod fault {
    use super::*;
    use std::sync::atomic::AtomicPtr;
    use windows_sys::Win32::Foundation::{HANDLE, HMODULE};
    use windows_sys::Win32::System::Diagnostics::Debug::{SetUnhandledExceptionFilter, EXCEPTION_POINTERS};
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT};
    use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject, INFINITE};

    static SEEN: AtomicBool = AtomicBool::new(false);
    static CODE: AtomicUsize = AtomicUsize::new(0);
    static ADDRESS: AtomicUsize = AtomicUsize::new(0);
    static GO: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());
    static DONE: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());

    pub fn install() {
        let event = || -> HANDLE { unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) } };
        let (go, done) = (event(), event());
        if go.is_null() || done.is_null() {
            return;
        }
        GO.store(go, Ordering::SeqCst);
        DONE.store(done, Ordering::SeqCst);
        let writer = std::thread::Builder::new().name("absturzbericht".into()).spawn(|| unsafe {
            WaitForSingleObject(GO.load(Ordering::SeqCst), INFINITE);
            let code = CODE.load(Ordering::SeqCst) as u32;
            record(true, "-", &place(ADDRESS.load(Ordering::SeqCst)), &format!("0x{code:08X} {}", name(code)));
            SetEvent(DONE.load(Ordering::SeqCst));
        });
        if writer.is_ok() {
            unsafe { SetUnhandledExceptionFilter(Some(filter)) };
        }
    }

    unsafe extern "system" fn filter(p: *const EXCEPTION_POINTERS) -> i32 {
        if !SEEN.swap(true, Ordering::SeqCst) {
            if let Some(r) = p.as_ref().and_then(|p| p.ExceptionRecord.as_ref()) {
                CODE.store(r.ExceptionCode as u32 as usize, Ordering::SeqCst);
                ADDRESS.store(r.ExceptionAddress as usize, Ordering::SeqCst);
            }
            SetEvent(GO.load(Ordering::SeqCst));
            WaitForSingleObject(DONE.load(Ordering::SeqCst), 3000);
        }
        // Weiter wie ohne Filter (EXCEPTION_CONTINUE_SEARCH)
        0
    }

    fn name(code: u32) -> &'static str {
        match code {
            0xC000_0005 => t("Zugriffsverletzung", "Access violation"),
            0xC000_00FD => t("Stapelüberlauf", "Stack overflow"),
            0xC000_001D => t("Unbekannter Prozessorbefehl", "Illegal instruction"),
            0xE06D_7363 => t("C++-Ausnahme", "C++ exception"),
            _ => t("Fehler einer Windows-Komponente", "Fault in a Windows component"),
        }
    }

    /// Datei und Abstand zu ihrem Anfang, etwa `comctl32.dll+0x1234`.
    fn place(address: usize) -> String {
        unsafe {
            let mut m: HMODULE = std::ptr::null_mut();
            if GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, address as *const u16, &mut m) == 0 {
                return format!("0x{address:X}");
            }
            let mut buf = [0u16; 600];
            let n = GetModuleFileNameW(m, buf.as_mut_ptr(), buf.len() as u32) as usize;
            let path = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
            format!("{}+0x{:X}", path.rsplit('\\').next().unwrap_or_default(), address.wrapping_sub(m as usize))
        }
    }

    #[cfg(test)]
    #[test]
    fn place_names_the_module() {
        let p = place(place_names_the_module as *const () as usize);
        assert!(p.contains(".exe+0x"), "{p}");
        assert_eq!(place(1), "0x1");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Meldungen, wie sie Rust selbst baut, verraten nie den Text, um den es ging.
    #[test]
    fn messages_never_contain_contents() {
        let secret = std::hint::black_box("geh\u{e4}im`x\"y".to_string());
        let caught = |f: Box<dyn Fn() + '_>| {
            let e = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_err();
            message(&*e)
        };
        let all = [
            caught(Box::new(|| {
                std::hint::black_box(&secret[..4]);
            })),
            caught(Box::new(|| {
                std::hint::black_box(&secret[99..]);
            })),
            caught(Box::new(|| {
                Err::<(), _>(secret.clone()).unwrap();
            })),
            caught(Box::new(|| assert_eq!(secret, "anders"))),
            caught(Box::new(|| {
                Err::<(), _>(secret.as_bytes().to_vec()).expect("Schlüssel");
            })),
        ];
        for m in &all {
            assert!(!m.contains("geh") && !m.contains("im") && !m.contains("103") && !m.contains("anders"), "{m}");
        }
        assert!(all[2].contains("`Result::unwrap()` on an `Err` value"), "{}", all[2]);
        let v: Vec<u8> = Vec::new();
        assert_eq!(caught(Box::new(|| {
            std::hint::black_box(v[3]);
        })), "index out of bounds: the len is 0 but the index is 3");
        assert_eq!(redact("can't open: 5"), "can't open: 5");
    }

    #[test]
    fn source_path_without_build_machine() {
        assert_eq!(short_path("src\\app.rs"), "src\\app.rs");
        assert_eq!(short_path("C:\\Users\\x\\.cargo\\registry\\src\\index.crates.io-1\\egui-0.38.0\\src\\ui.rs"), "egui-0.38.0\\src\\ui.rs");
    }

    /// Ein Bericht wird genau einmal gemeldet, bleibt liegen, und nur die neuesten bleiben.
    #[test]
    fn reports_are_taken_once() {
        let dir = std::env::temp_dir().join(format!("frameject-crash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(take(&dir).is_empty(), "ohne Ordner");
        for i in 0..KEEP {
            write_entry(&dir.join(format!("{PREFIX}20200101-0000{i:02}-1.txt")), "alt");
        }
        write_entry(&dir.join(format!("{PREFIX}20261222-100000-1{NEW}")), &entry("Test 1.0", false, 61, "hintergrund", "src\\a.rs:1:1", "x"));
        let b = dir.join(format!("{PREFIX}20261222-110000-1{NEW}"));
        write_entry(&b, &entry("Test 1.0", false, 5, "hintergrund", "src\\a.rs:1:1", "x"));
        write_entry(&b, &entry("Test 1.0", true, 3725, "main", "src\\b.rs:2:2", "y"));
        std::fs::write(dir.join("notiz.txt"), "bleibt").unwrap();
        let found = take(&dir);
        assert_eq!(found.iter().map(|f| f.fatal).collect::<Vec<_>>(), [false, true]);
        let text = std::fs::read_to_string(&found[1].path).unwrap();
        assert!(text.contains("Test 1.0, ") && text.contains("01:02:05") && text.contains("src\\b.rs:2:2"), "{text}");
        assert!(take(&dir).is_empty(), "nur einmal");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), KEEP + 1);
        assert!(dir.join("notiz.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
