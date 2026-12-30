//! Aufgaben in der Windows-Aufgabenplanung: je geplantem Job eine Aufgabe, die
//! `syncject.exe --run <id>` startet. Das XML ist rein und getestet, die COM-Schicht duenn.

use std::path::Path;

use sha2::{Digest, Sha256};

use crate::model::{Schedule, ScheduleKind};
use crate::paths::AppPaths;
use crate::schedule::parse_time;

/// Gemeinsamer Anfang aller Aufgaben eines Kontos und Datenordners. Die Kennung (8 Hex aus
/// dem Datenordner) trennt mehrere portable Ordner, der Benutzername mehrere Konten.
pub fn task_prefix(paths: &AppPaths, user: &str) -> String {
    let root = paths.root.display().to_string().to_lowercase();
    let hash = Sha256::digest(root.as_bytes());
    format!("Syncject {user} {} Job ", hex::encode(&hash[..4]))
}

pub fn task_name(paths: &AppPaths, user: &str, job_id: u32) -> String {
    format!("{}{job_id}", task_prefix(paths, user))
}

/// Job-Id aus einem Aufgabennamen mit diesem Anfang.
pub fn job_of(name: &str, prefix: &str) -> Option<u32> {
    name.strip_prefix(prefix)?.parse().ok()
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

const DAYS: [&str; 7] = [
    "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday",
];

/// Start aller Kalender-Trigger: fester Tag, Uhrzeit aus dem Zeitplan (siehe `schedule::interval_anchor`).
fn start(s: &Schedule) -> String {
    let t = parse_time(&s.time).unwrap_or_default();
    format!("<StartBoundary>{}</StartBoundary>", crate::schedule::interval_anchor(t).format("%Y-%m-%dT%H:%M:%S"))
}

fn trigger(s: &Schedule, user_sid: &str) -> String {
    match s.kind {
        ScheduleKind::Daily => format!(
            "<CalendarTrigger>{}<Enabled>true</Enabled><ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay></CalendarTrigger>",
            start(s)
        ),
        ScheduleKind::Weekly => {
            let mut days: Vec<u8> = s.weekdays.iter().copied().filter(|d| (1..=7).contains(d)).collect();
            days.sort_unstable();
            days.dedup();
            let list: String = days.iter().map(|d| format!("<{} />", DAYS[*d as usize - 1])).collect();
            format!(
                "<CalendarTrigger>{}<Enabled>true</Enabled><ScheduleByWeek><DaysOfWeek>{list}</DaysOfWeek><WeeksInterval>1</WeeksInterval></ScheduleByWeek></CalendarTrigger>",
                start(s)
            )
        }
        ScheduleKind::Interval => format!(
            "<TimeTrigger><Repetition><Interval>PT{}M</Interval><StopAtDurationEnd>false</StopAtDurationEnd></Repetition>{}<Enabled>true</Enabled></TimeTrigger>",
            s.every_minutes,
            start(s)
        ),
        ScheduleKind::Boot => "<BootTrigger><Enabled>true</Enabled></BootTrigger>".into(),
        ScheduleKind::Logon => format!(
            "<LogonTrigger><Enabled>true</Enabled><UserId>{}</UserId></LogonTrigger>",
            esc(user_sid)
        ),
    }
}

/// Aufgaben-XML (Schema 1.4) fuer einen Job.
pub fn task_xml(s: &Schedule, exe: &Path, job_id: u32, user_sid: &str) -> String {
    let dir = exe.parent().map(|d| d.display().to_string()).unwrap_or_default();
    let logon = if s.unattended { "Password" } else { "InteractiveToken" };
    format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-16"?>"#,
            r#"<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">"#,
            "<RegistrationInfo><Description>Syncject: Job {id}</Description></RegistrationInfo>",
            "<Triggers>{trigger}</Triggers>",
            r#"<Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>{logon}</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>"#,
            "<Settings>",
            "<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>",
            "<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>",
            "<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>",
            "<StartWhenAvailable>true</StartWhenAvailable>",
            "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>",
            "<Hidden>false</Hidden><Enabled>{enabled}</Enabled>",
            "</Settings>",
            r#"<Actions Context="Author"><Exec><Command>{cmd}</Command><Arguments>--run {id}</Arguments><WorkingDirectory>{dir}</WorkingDirectory></Exec></Actions>"#,
            "</Task>"
        ),
        id = job_id,
        trigger = trigger(s, user_sid),
        user = esc(user_sid),
        logon = logon,
        enabled = s.enabled,
        cmd = esc(&exe.display().to_string()),
        dir = esc(&dir),
    )
}

// ---- COM: ITaskService ----

use windows::core::{BSTR, VARIANT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::TaskScheduler::{
    IRegisteredTask, ITaskFolder, ITaskService, TaskScheduler, TASK_CREATE_OR_UPDATE,
    TASK_ENUM_HIDDEN, TASK_LOGON_INTERACTIVE_TOKEN, TASK_LOGON_PASSWORD,
};

use crate::error::{CoreError, Result};

/// Zustand einer angemeldeten Aufgabe.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskStatus {
    pub enabled: bool,
    /// Programm der Aktion (zeigt die Aufgabe noch auf diese exe?)
    pub exe: String,
    /// Ergebnis des letzten Starts (0 = ok, 0x41303 = noch nie gelaufen, ...)
    pub last_result: i32,
}

const E_FILE_NOT_FOUND: u32 = 0x8007_0002;
const E_PATH_NOT_FOUND: u32 = 0x8007_0003;
const E_ACCESS_DENIED: u32 = 0x8007_0005;
const E_LOGON_FAILURE: u32 = 0x8007_052E;
const E_LOGON_TYPE_NOT_GRANTED: u32 = 0x8007_0569;

/// Letztes Ergebnis einer Aufgabe, deren Anmeldung scheiterte (Windows-Passwort geaendert).
pub fn is_logon_failure(code: i32) -> bool {
    matches!(code as u32, E_LOGON_FAILURE | E_LOGON_TYPE_NOT_GRANTED)
}

fn hex(e: &windows::core::Error) -> String {
    format!("0x{:08X}", e.code().0 as u32)
}

fn com_err(e: windows::core::Error) -> CoreError {
    CoreError::new("schedule.task_failed").arg("code", hex(&e))
}

fn not_found(e: &windows::core::Error) -> bool {
    matches!(e.code().0 as u32, E_FILE_NOT_FOUND | E_PATH_NOT_FOUND)
}

fn register_err(e: windows::core::Error) -> CoreError {
    // Nie das Passwort in den Fehler, nur der Code.
    match e.code().0 as u32 {
        E_LOGON_FAILURE => CoreError::new("schedule.bad_password"),
        E_LOGON_TYPE_NOT_GRANTED => CoreError::new("schedule.no_batch_right"),
        E_ACCESS_DENIED => CoreError::new("schedule.access_denied"),
        _ => CoreError::new("schedule.register_failed").arg("code", hex(&e)),
    }
}

/// Stammordner der Aufgabenplanung. Ein eigener Unterordner braeuchte Adminrechte.
fn root() -> Result<ITaskFolder> {
    unsafe {
        // Schon anders initialisiert (STA im UI-Thread) ist kein Fehler.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let svc: ITaskService =
            CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER).map_err(com_err)?;
        let none = VARIANT::default();
        svc.Connect(&none, &none, &none, &none).map_err(com_err)?;
        svc.GetFolder(&BSTR::from("\\")).map_err(com_err)
    }
}

/// Legt die Aufgabe an oder ersetzt sie. Mit `password` laeuft sie auch ohne Anmeldung
/// (`logon` = `DOMAIN\Benutzer`); das Passwort geht nur an die Aufgabenplanung.
pub fn register(name: &str, xml: &str, logon: &str, password: Option<&str>) -> Result<()> {
    let folder = root()?;
    let none = VARIANT::default();
    // Den Passwort-BSTR nach dem Aufruf nullen: VARIANT uebernimmt den Zeiger, ohne zu kopieren.
    let mut secret: Option<(*mut u16, usize)> = None;
    let (user, pass, kind) = match password {
        Some(p) => {
            let b = BSTR::from(p);
            secret = Some((b.as_ptr() as *mut u16, b.len()));
            (VARIANT::from(BSTR::from(logon)), VARIANT::from(b), TASK_LOGON_PASSWORD)
        }
        None => (VARIANT::default(), VARIANT::default(), TASK_LOGON_INTERACTIVE_TOKEN),
    };
    let result = unsafe {
        folder
            .RegisterTask(
                &BSTR::from(name),
                &BSTR::from(xml),
                TASK_CREATE_OR_UPDATE.0,
                &user,
                &pass,
                kind,
                &none,
            )
            .map(|_| ())
            .map_err(register_err)
    };
    if let Some((ptr, len)) = secret {
        // `pass` lebt noch und haelt den Puffer.
        unsafe { std::ptr::write_bytes(ptr, 0, len) };
    }
    drop(pass);
    result
}

fn get(folder: &ITaskFolder, name: &str) -> Result<Option<IRegisteredTask>> {
    match unsafe { folder.GetTask(&BSTR::from(name)) } {
        Ok(t) => Ok(Some(t)),
        Err(e) if not_found(&e) => Ok(None),
        Err(e) => Err(com_err(e)),
    }
}

/// Fehlt die Aufgabe, ist das kein Fehler.
pub fn delete(name: &str) -> Result<()> {
    let folder = root()?;
    match unsafe { folder.DeleteTask(&BSTR::from(name), 0) } {
        Ok(()) => Ok(()),
        Err(e) if not_found(&e) => Ok(()),
        Err(e) => Err(com_err(e)),
    }
}

fn command_of(xml: &str) -> String {
    let Some(a) = xml.find("<Command>") else {
        return String::new();
    };
    let rest = &xml[a + "<Command>".len()..];
    let end = rest.find("</Command>").unwrap_or(rest.len());
    rest[..end]
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

pub fn status(name: &str) -> Result<Option<TaskStatus>> {
    let folder = root()?;
    let Some(t) = get(&folder, name)? else {
        return Ok(None);
    };
    unsafe {
        Ok(Some(TaskStatus {
            enabled: t.Enabled().map_err(com_err)?.as_bool(),
            exe: command_of(&t.Xml().map_err(com_err)?.to_string()),
            last_result: t.LastTaskResult().map_err(com_err)?,
        }))
    }
}

/// Zustand aller Aufgaben dieses Kontos und Datenordners, mit einer Verbindung.
pub fn statuses(paths: &AppPaths, user: &str) -> Result<std::collections::BTreeMap<String, TaskStatus>> {
    let prefix = task_prefix(paths, user);
    let folder = root()?;
    let mut out = std::collections::BTreeMap::new();
    unsafe {
        let all = folder.GetTasks(TASK_ENUM_HIDDEN.0).map_err(com_err)?;
        let n = all.Count().map_err(com_err)?;
        for i in 1..=n {
            let t = all.get_Item(&VARIANT::from(i)).map_err(com_err)?;
            let name = t.Name().map_err(com_err)?.to_string();
            if job_of(&name, &prefix).is_none() {
                continue;
            }
            let st = TaskStatus {
                enabled: t.Enabled().map_err(com_err)?.as_bool(),
                exe: command_of(&t.Xml().map_err(com_err)?.to_string()),
                last_result: t.LastTaskResult().map_err(com_err)?,
            };
            out.insert(name, st);
        }
    }
    Ok(out)
}

/// Startet die Aufgabe sofort (Abnahme-Tests).
pub fn run_now(name: &str) -> Result<()> {
    let folder = root()?;
    let t = get(&folder, name)?.ok_or_else(|| CoreError::new("schedule.task_missing"))?;
    unsafe { t.Run(&VARIANT::default()).map(|_| ()).map_err(com_err) }
}

/// Aufgaben dieses Kontos und Datenordners mit ihrer Job-Id.
pub fn list_own(paths: &AppPaths, user: &str) -> Result<Vec<(String, u32)>> {
    let prefix = task_prefix(paths, user);
    let folder = root()?;
    let mut out = Vec::new();
    unsafe {
        let all = folder.GetTasks(TASK_ENUM_HIDDEN.0).map_err(com_err)?;
        let n = all.Count().map_err(com_err)?;
        for i in 1..=n {
            let t = all.get_Item(&VARIANT::from(i)).map_err(com_err)?;
            let name = t.Name().map_err(com_err)?.to_string();
            if let Some(id) = job_of(&name, &prefix) {
                out.push((name, id));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Schedule, ScheduleKind};
    use crate::paths::AppPaths;
    use std::path::Path;

    fn sched(kind: ScheduleKind) -> Schedule {
        Schedule {
            enabled: true,
            kind,
            time: "09:30".into(),
            weekdays: vec![],
            every_minutes: 60,
            unattended: false,
            host: "PC\\S-1-5-21-1".into(),
            host_label: "PC\\anna".into(),
        }
    }

    fn xml(s: &Schedule) -> String {
        task_xml(s, Path::new(r"D:\Apps\Syncject\syncject.exe"), 3, "S-1-5-21-1")
    }

    #[test]
    fn xml_daily_has_calendar_trigger_and_start_when_available() {
        let x = xml(&sched(ScheduleKind::Daily));
        assert!(x.contains("<CalendarTrigger><StartBoundary>2026-01-01T09:30:00</StartBoundary>"), "{x}");
        assert!(x.contains("<ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay>"));
        assert!(x.contains("<StartWhenAvailable>true</StartWhenAvailable>"));
        assert!(x.contains("<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>"));
        assert!(x.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(x.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(x.contains("<LogonType>InteractiveToken</LogonType>"));
        assert!(x.contains("<UserId>S-1-5-21-1</UserId>"));
        assert!(x.contains("<Command>D:\\Apps\\Syncject\\syncject.exe</Command>"));
        assert!(x.contains("<Arguments>--run 3</Arguments>"));
        assert!(x.contains("<WorkingDirectory>D:\\Apps\\Syncject</WorkingDirectory>"));
        assert!(x.contains("<Hidden>false</Hidden><Enabled>true</Enabled>"));
    }

    #[test]
    fn xml_weekly_lists_monday_friday() {
        let mut s = sched(ScheduleKind::Weekly);
        s.weekdays = vec![5, 1];
        let x = xml(&s);
        assert!(x.contains("<DaysOfWeek><Monday /><Friday /></DaysOfWeek>"), "{x}");
        assert!(x.contains("<WeeksInterval>1</WeeksInterval>"));
    }

    #[test]
    fn xml_interval_repetition_pt120m() {
        let mut s = sched(ScheduleKind::Interval);
        s.every_minutes = 120;
        s.time = "06:00".into();
        let x = xml(&s);
        assert!(x.contains("<TimeTrigger><Repetition><Interval>PT120M</Interval>"), "{x}");
        assert!(x.contains("<StartBoundary>2026-01-01T06:00:00</StartBoundary>"));
        assert!(!x.contains("<Duration>"));
    }

    #[test]
    fn xml_boot_and_logon() {
        assert!(xml(&sched(ScheduleKind::Boot)).contains("<BootTrigger><Enabled>true</Enabled></BootTrigger>"));
        let x = xml(&sched(ScheduleKind::Logon));
        assert!(x.contains("<LogonTrigger><Enabled>true</Enabled><UserId>S-1-5-21-1</UserId></LogonTrigger>"), "{x}");
    }

    #[test]
    fn xml_unattended_uses_password_logon() {
        let mut s = sched(ScheduleKind::Daily);
        s.unattended = true;
        assert!(xml(&s).contains("<LogonType>Password</LogonType>"));
    }

    #[test]
    fn xml_disabled_schedule_disables_task() {
        let mut s = sched(ScheduleKind::Daily);
        s.enabled = false;
        let x = xml(&s);
        assert!(x.contains("<Hidden>false</Hidden><Enabled>false</Enabled>"), "{x}");
    }

    #[test]
    fn xml_escapes_exe_path() {
        let x = task_xml(&sched(ScheduleKind::Daily), Path::new(r"D:\A&B<x>\syncject.exe"), 3, "S-1");
        assert!(x.contains(r"<Command>D:\A&amp;B&lt;x&gt;\syncject.exe</Command>"), "{x}");
    }

    #[test]
    fn task_name_differs_per_root_and_user() {
        let a = AppPaths::at(Path::new(r"D:\Syncject"));
        let b = AppPaths::at(Path::new(r"E:\Syncject"));
        let n = task_name(&a, "anna", 3);
        assert!(n.starts_with("Syncject anna "), "{n}");
        assert!(n.ends_with(" Job 3"));
        assert_ne!(n, task_name(&b, "anna", 3));
        assert_ne!(n, task_name(&a, "kollege", 3));
        // Gross/klein des Pfads egal
        assert_eq!(n, task_name(&AppPaths::at(Path::new(r"d:\syncject")), "anna", 3));
        assert_eq!(job_of(&n, &task_prefix(&a, "anna")), Some(3));
        assert_eq!(job_of("Syncject anna abc Job x", &task_prefix(&a, "anna")), None);
    }

    /// Echte Aufgabenplanung: anlegen, Zustand lesen, auflisten, loeschen.
    #[test]
    #[ignore]
    fn acceptance_task_register_status_delete() {
        let dir = crate::testutil::test_dir();
        let paths = AppPaths::at(dir.path());
        let acc = crate::machinekey::account().unwrap();
        let sid = acc.id.split_once('\\').unwrap().1.to_string();
        let name = task_name(&paths, &acc.user, 77);
        let exe = dir.path().join("syncject.exe");
        let mut s = sched(ScheduleKind::Daily);
        s.time = "03:17".into();
        register(&name, &task_xml(&s, &exe, 77, &sid), &acc.logon, None).unwrap();
        let st = status(&name).unwrap().expect("Aufgabe fehlt");
        assert!(st.enabled);
        assert_eq!(st.exe, exe.display().to_string());
        let own = list_own(&paths, &acc.user).unwrap();
        assert!(own.contains(&(name.clone(), 77)), "{own:?}");
        let all = statuses(&paths, &acc.user).unwrap();
        assert_eq!(all.get(&name), Some(&st));
        s.enabled = false;
        register(&name, &task_xml(&s, &exe, 77, &sid), &acc.logon, None).unwrap();
        assert!(!status(&name).unwrap().unwrap().enabled);
        delete(&name).unwrap();
        assert!(status(&name).unwrap().is_none());
        // Loeschen einer fehlenden Aufgabe ist kein Fehler
        delete(&name).unwrap();
    }
}
