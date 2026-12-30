//! Kleinigkeiten um Windows, die mehrere Bausteine brauchen.

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Fenster von Windows als Zahl, 0 ohne.
pub type Hwnd = isize;

/// Text mit Schlusszeichen, wie ihn Windows erwartet.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Zahl aus HKEY_CURRENT_USER.
pub fn reg_read_dword(subkey: &str, value: &str) -> Option<u32> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let (mut data, mut size) = (0u32, 4u32);
    // SAFETY: Puffer und Größe gehören zusammen, die Texte sind abgeschlossen
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, wide(subkey).as_ptr(), wide(value).as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&mut data as *mut u32).cast(), &mut size) };
    (r == 0).then_some(data)
}

/// Kindfenster mit Tastaturfokus, als das Hauptfenster zuletzt deaktiviert wurde (`serve_children`)
static FOCUS_AT_DEACTIVATE: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Sichtbares direktes Kindfenster von `h` unter dem Punkt (Client-Koordinaten von `h`), das
/// einem anderen Thread gehört: ein eingebettetes fremdes Programm wie PuTTY. Eigene Kindfenster
/// (RDP-Steuerelement, WebView2) zählen nicht, sie holen sich den Fokus beim Klick selbst.
unsafe fn foreign_child_at(h: HWND, x: i32, y: i32) -> Option<HWND> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    let mut pt = POINT { x, y };
    ClientToScreen(h, &mut pt);
    let me = windows_sys::Win32::System::Threading::GetCurrentThreadId();
    let mut c = GetWindow(h, GW_CHILD);
    while !c.is_null() {
        let mut r: RECT = std::mem::zeroed();
        GetWindowRect(c, &mut r);
        let inside = pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom;
        // Eigenes Sichtbar-Flag: das Hauptfenster selbst kann (im Test) unsichtbar sein
        if inside && (GetWindowLongPtrW(c, GWL_STYLE) as u32) & WS_VISIBLE != 0 {
            return (GetWindowThreadProcessId(c, std::ptr::null_mut()) != me).then_some(c);
        }
        c = GetWindow(c, GW_HWNDNEXT);
    }
    None
}

/// Kümmert sich am Hauptfenster `h` um die eingebetteten Fenster (Unterklasse):
/// - Mauszeiger: eingebettete Fenster (RDP-Sitzung im Tab) bestimmen ihn selbst. Windows fragt
///   bei jeder Mausbewegung über ihnen erst das Hauptfenster, und winit setzt dann immer den
///   eigenen Pfeil: der Doppelpfeil am Fensterrand in der Sitzung war bei der nächsten Bewegung
///   wieder weg. Solche Fragen beantwortet jetzt Windows selbst, wie im eigenen Sitzungsfenster.
/// - Tastaturfokus fremder Programme (PuTTY): ein Klick hinein gibt ihnen den Fokus nicht von
///   selbst, sie fordern ihn als Kindfenster nicht an. Windows meldet den Klick dem Hauptfenster
///   (`WM_PARENTNOTIFY`), das gibt ihn weiter. Ein Klick auf die eigene Fläche holt ihn zurück
///   (`window::take_focus`).
/// - Fensterwechsel: beim Aktivieren legt Windows den Fokus auf das Hauptfenster; er kommt
///   zurück in das Kindfenster, das ihn beim Deaktivieren hatte (wie in Dialogen).
pub fn serve_children(h: Hwnd) {
    use std::sync::atomic::Ordering;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    unsafe extern "system" fn cb(h: HWND, msg: u32, wp: usize, lp: isize, id: usize, _data: usize) -> isize {
        match msg {
            WM_SETCURSOR if wp != h as usize => return DefWindowProcW(h, msg, wp, lp),
            WM_PARENTNOTIFY if matches!((wp & 0xFFFF) as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) => {
                let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
                if let Some(c) = foreign_child_at(h, x, y) {
                    SetFocus(c);
                }
            }
            WM_ACTIVATE if (wp & 0xFFFF) as u32 == WA_INACTIVE => {
                let f = GetFocus();
                let keep = !f.is_null() && f != h && IsChild(h, f) != 0;
                FOCUS_AT_DEACTIVATE.store(if keep { f as isize } else { 0 }, Ordering::Relaxed);
            }
            WM_ACTIVATE => {
                // Erst das Übliche (Fokus auf das Hauptfenster), dann zurück ins Kindfenster
                let r = DefSubclassProc(h, msg, wp, lp);
                let f = FOCUS_AT_DEACTIVATE.swap(0, Ordering::Relaxed) as HWND;
                if !f.is_null() && IsWindow(f) != 0 && IsChild(h, f) != 0 && (wp >> 16) & 0xFFFF == 0 {
                    SetFocus(f);
                }
                return r;
            }
            WM_NCDESTROY => {
                RemoveWindowSubclass(h, Some(cb), id);
            }
            _ => {}
        }
        DefSubclassProc(h, msg, wp, lp)
    }
    unsafe {
        SetWindowSubclass(h as HWND, Some(cb), 1, 0);
    }
}
