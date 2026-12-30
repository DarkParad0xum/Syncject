//! Windows-Dialoge für Dateien und Ordner mit dem Hauptfenster als Besitzer, sonst rutscht einer
//! dahinter und Syncject wirkt abgestürzt. Dazu der Platz des Mauszeigers beim Ablegen von Dateien.

use std::num::NonZeroIsize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};

use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};

static OWNER: AtomicIsize = AtomicIsize::new(0);

pub fn set_owner(hwnd: isize) {
    OWNER.store(hwnd, Ordering::Relaxed);
}

struct Owner(NonZeroIsize);

impl HasWindowHandle for Owner {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: das HWND gehört dem Hauptfenster, das lebt, solange es Dialoge zeigt
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(self.0))) })
    }
}

impl HasDisplayHandle for Owner {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

fn dialog(title: &str, start: &str) -> rfd::FileDialog {
    let mut d = rfd::FileDialog::new().set_title(title);
    if !start.is_empty() && std::path::Path::new(start).is_dir() {
        d = d.set_directory(start);
    }
    match NonZeroIsize::new(OWNER.load(Ordering::Relaxed)) {
        Some(h) => d.set_parent(&Owner(h)),
        None => d,
    }
}

pub fn folder(title: &str, start: &str) -> Option<PathBuf> {
    dialog(title, start).pick_folder()
}

pub fn file(title: &str) -> Option<PathBuf> {
    dialog(title, "").pick_file()
}

/// Mauszeiger im Fenster in Punkten. Windows meldet dem Fenster beim Ziehen aus einem anderen
/// Programm keine Mausbewegung, egui kennt dann nur einen alten Platz.
pub fn cursor(pixels_per_point: f32) -> Option<egui::Pos2> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: gültiger Zeiger auf ein eigenes POINT, das HWND ist das Hauptfenster
    let ok = unsafe { GetCursorPos(&mut p) != 0 && ScreenToClient(OWNER.load(Ordering::Relaxed) as _, &mut p) != 0 };
    ok.then(|| egui::pos2(p.x as f32 / pixels_per_point, p.y as f32 / pixels_per_point))
}
