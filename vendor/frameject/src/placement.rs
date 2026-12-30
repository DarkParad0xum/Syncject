//! Platz des Hauptfensters: beim Schließen mit [`read`] merken, beim Start über
//! `WindowOptions::place` dort wieder öffnen. Wo der Text von [`Place`] steht, entscheidet das Programm.
//! Ohne Vorgabe stellt Windows jedes neue Fenster ein Stück weiter nach rechts unten, ein hohes
//! steckt dann in der Taskleiste. Alles in physischen Pixeln samt Rahmen, wie `GetWindowRect`.

use crate::winutil::Hwnd;
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow, HDC, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowPlacement, GetWindowRect, IsIconic, IsZoomed, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER, WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED,
};

/// Unsichtbarer Rahmen, den Windows links, rechts und unten um das Fenster legt (bei 100 %): ein am
/// Rand eingerastetes Fenster ragt so weit über den Monitor.
const SLACK: i32 = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    fn of(r: &RECT) -> Rect {
        Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }
    }
    fn overlap(&self, o: &Rect) -> i64 {
        let w = (self.x + self.w).min(o.x + o.w) - self.x.max(o.x);
        let h = (self.y + self.h).min(o.y + o.h) - self.y.max(o.y);
        if w > 0 && h > 0 { w as i64 * h as i64 } else { 0 }
    }
}

/// Gemerkter Platz (nicht maximiert, nicht minimiert) mit der Skalierung, bei der er galt.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Place {
    pub rect: Rect,
    pub dpi: u32,
}

impl Place {
    /// "x:y:b:h:dpi"; Unsinn und winzige Fenster zählen nicht.
    pub fn parse(s: &str) -> Option<Place> {
        let v: Vec<i32> = s.split(':').map(|p| p.trim().parse().ok()).collect::<Option<_>>()?;
        let [x, y, w, h, dpi] = v[..] else { return None };
        let sane = |n: i32, max: i32| (-max..=max).contains(&n);
        (sane(x, 100_000) && sane(y, 100_000) && (200..=50_000).contains(&w) && (150..=50_000).contains(&h) && (48..=960).contains(&dpi))
            .then_some(Place { rect: Rect { x, y, w, h }, dpi: dpi as u32 })
    }
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let r = self.rect;
        write!(f, "{}:{}:{}:{}:{}", r.x, r.y, r.w, r.h, self.dpi)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Monitor {
    pub full: Rect,
    /// ohne Taskleiste
    pub work: Rect,
    pub dpi: u32,
}

/// Wo das Fenster aufgeht: am gemerkten Platz, solange er ganz auf freien Flächen liegt (auch über
/// zwei Monitore), sonst auf dem Monitor mit dem größten Anteil hineingeschoben und höchstens so
/// groß wie dessen freie Fläche. Liegt er auf keinem Monitor mehr: mittig auf `home`.
pub fn fit(p: Place, monitors: &[Monitor], home: &Monitor) -> Rect {
    let Some(m) = monitors.iter().filter(|m| m.full.overlap(&p.rect) > 0).max_by_key(|m| m.full.overlap(&p.rect)) else {
        return center(p.rect.w, p.rect.h, p.dpi, home);
    };
    let mut r = p.rect;
    if p.dpi != m.dpi {
        (r.w, r.h) = scaled(r.w, r.h, p.dpi, m.dpi);
    }
    let s = SLACK * m.dpi as i32 / 96;
    let inner = Rect { x: r.x + s, y: r.y, w: r.w - 2 * s, h: r.h - s };
    let free: i64 = monitors.iter().map(|m| m.work.overlap(&inner)).sum();
    if free == inner.w as i64 * inner.h as i64 {
        return r;
    }
    r.w = r.w.min(m.work.w + 2 * s);
    r.h = r.h.min(m.work.h + s);
    r.x = r.x.clamp(m.work.x - s, m.work.x + m.work.w + s - r.w);
    r.y = r.y.clamp(m.work.y, m.work.y + m.work.h + s - r.h);
    r
}

/// Mittig auf der freien Fläche von `m`, höchstens so groß wie sie.
pub fn center(w: i32, h: i32, dpi: u32, m: &Monitor) -> Rect {
    let (w, h) = scaled(w, h, dpi, m.dpi);
    let (w, h) = (w.min(m.work.w), h.min(m.work.h));
    Rect { x: m.work.x + (m.work.w - w) / 2, y: m.work.y + (m.work.h - h) / 2, w, h }
}

fn scaled(w: i32, h: i32, from: u32, to: u32) -> (i32, i32) {
    let f = |n: i32| (n as i64 * to as i64 / from.max(1) as i64) as i32;
    (f(w), f(h))
}

fn monitor(h: HMONITOR) -> Option<Monitor> {
    unsafe {
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if h.is_null() || GetMonitorInfoW(h, &mut mi) == 0 {
            return None;
        }
        let (mut x, mut y) = (96, 96);
        GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        Some(Monitor { full: Rect::of(&mi.rcMonitor), work: Rect::of(&mi.rcWork), dpi: x.max(48) })
    }
}

/// Monitor, auf dem das Fenster (überwiegend) steht.
pub fn monitor_of(h: Hwnd) -> Option<Monitor> {
    monitor(unsafe { MonitorFromWindow(h as HWND, MONITOR_DEFAULTTONEAREST) })
}

fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn add(h: HMONITOR, _dc: HDC, _r: *mut RECT, out: LPARAM) -> i32 {
        let out = unsafe { &mut *(out as *mut Vec<Monitor>) };
        out.extend(monitor(h));
        1
    }
    let mut v: Vec<Monitor> = Vec::new();
    unsafe { EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(add), &mut v as *mut _ as LPARAM) };
    v
}

/// Platz des Fensters jetzt und ob es maximiert ist. Maximiert oder minimiert gilt der Platz, den
/// "Wiederherstellen" ergäbe, maximiert auf dem Monitor, auf dem es gerade steht.
pub fn read(h: Hwnd) -> Option<(Place, bool)> {
    let w = h as HWND;
    unsafe {
        let dpi = GetDpiForWindow(w);
        let (icon, zoomed) = (IsIconic(w) != 0, IsZoomed(w) != 0);
        if !icon && !zoomed {
            let mut r: RECT = std::mem::zeroed();
            return (dpi > 0 && GetWindowRect(w, &mut r) != 0).then(|| (Place { rect: Rect::of(&r), dpi }, false));
        }
        let mut wp: WINDOWPLACEMENT = std::mem::zeroed();
        wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
        if dpi == 0 || GetWindowPlacement(w, &mut wp) == 0 {
            return None;
        }
        let mut rect = Rect::of(&wp.rcNormalPosition);
        let all = monitors();
        if let Some(m) = all.iter().max_by_key(|m| m.full.overlap(&rect)) {
            // Koordinaten des Arbeitsbereichs: eine Taskleiste oben oder links zählt dort nicht mit
            rect.x += m.work.x - m.full.x;
            rect.y += m.work.y - m.full.y;
            if let Some(now) = monitor_of(h).filter(|n| zoomed && n.full != m.full) {
                rect.x += now.full.x - m.full.x;
                rect.y += now.full.y - m.full.y;
            }
        }
        Some((Place { rect, dpi }, zoomed || wp.flags & WPF_RESTORETOMAXIMIZED != 0))
    }
}

/// Das noch unsichtbare Fenster an seinen Platz setzen. Ohne gemerkten: mittig auf seinem Monitor.
pub fn apply(h: Hwnd, saved: Option<Place>) {
    let Some(home) = monitor_of(h) else { return };
    let target = match saved {
        Some(p) => fit(p, &monitors(), &home),
        None => match read(h) {
            Some((p, _)) => center(p.rect.w, p.rect.h, p.dpi, &home),
            None => return,
        },
    };
    // Zweimal: beim Wechsel auf einen Monitor mit anderer Skalierung ändert Windows die Größe
    for _ in 0..2 {
        unsafe { SetWindowPos(h as HWND, std::ptr::null_mut(), target.x, target.y, target.w, target.h, SWP_NOZORDER | SWP_NOACTIVATE) };
    }
}

/// Kleines Fenster, das für einen großen Dialog vorübergehend wächst.
#[derive(Default)]
pub struct Stretch {
    hwnd: Hwnd,
    /// Platz vor dem Vergrößern und der vergrößerte
    places: Option<(Place, Place)>,
    /// Bilder, bis die neue Größe auch bei egui angekommen ist
    wait: u8,
}

impl Stretch {
    pub fn new(hwnd: Hwnd) -> Stretch {
        Stretch { hwnd, ..Default::default() }
    }

    /// Auf mindestens `w` x `h` Punkte vergrößern, maximiert bleibt es, wie es ist.
    pub fn grow(&mut self, ctx: &egui::Context, w: i32, h: i32) {
        let Some((now, false)) = read(self.hwnd) else { return };
        // Schon vergrößert: den Platz von davor behalten
        let before = self.places.map_or(now, |(b, _)| b);
        let px = |n: i32| (n as f32 * ctx.zoom_factor() * now.dpi as f32 / 96.0).round() as i32;
        let mut big = now;
        (big.rect.w, big.rect.h) = (big.rect.w.max(px(w)), big.rect.h.max(px(h)));
        apply(self.hwnd, Some(big));
        // Am Bildschirmrand schiebt `apply` es herein
        self.places = Some((before, read(self.hwnd).map_or(big, |(p, _)| p)));
        self.wait = 2;
    }

    /// Wieder so groß wie vorher; wer das Fenster inzwischen verschoben hat, behält die Stelle.
    pub fn shrink(&mut self) {
        if let Some(p) = self.before() {
            apply(self.hwnd, Some(p));
        }
        self.places = None;
    }

    /// Einmal je Bild, bevor der Dialog gezeichnet wird: `false`, solange er noch schief säße.
    pub fn settled(&mut self, ctx: &egui::Context) -> bool {
        if self.wait == 0 {
            return true;
        }
        self.wait -= 1;
        ctx.request_repaint();
        false
    }

    /// Platz zum Merken, ohne die Vergrößerung.
    pub fn place(&self) -> Option<Place> {
        self.before().or_else(|| read(self.hwnd).map(|(p, _)| p))
    }

    /// `None`: nicht vergrößert oder inzwischen maximiert.
    fn before(&self) -> Option<Place> {
        let (before, grown) = self.places?;
        let (now, false) = read(self.hwnd)? else { return None };
        Some(ungrown(before, grown, now))
    }
}

/// Platz nach dem Verkleinern: der von vorher, an der Stelle, an die das Fenster inzwischen gezogen wurde.
/// Auf einem anders skalierten Monitor zählt dessen Skalierung.
fn ungrown(before: Place, grown: Place, now: Place) -> Place {
    if (now.rect.x, now.rect.y) == (grown.rect.x, grown.rect.y) {
        return before;
    }
    let px = |n: i32| (n as i64 * now.dpi as i64 / before.dpi.max(1) as i64) as i32;
    Place { rect: Rect { x: now.rect.x, y: now.rect.y, w: px(before.rect.w), h: px(before.rect.h) }, dpi: now.dpi }
}

/// "Fenster zurücksetzen": Ecke und Innenmaß (Pixel) für ein Fenster mit `inner` Punkten Innenmaß,
/// mittig auf seinem Monitor und höchstens so groß wie dessen freie Fläche.
pub fn reset(h: Hwnd, inner: (i32, i32)) -> Option<((i32, i32), (i32, i32))> {
    let m = monitor_of(h)?;
    // Rahmen und Titelleiste eines normalen Fensters bei 100 %
    let (fw, fh) = (16, 39);
    let c = center(inner.0 + fw, inner.1 + fh, 96, &m);
    let (fw, fh) = scaled(fw, fh, 96, m.dpi);
    Some(((c.x, c.y), (c.w - fw, c.h - fh)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ungrown_keeps_size_and_new_spot() {
        let p = |s: &str| Place::parse(s).unwrap();
        let (before, grown) = (p("1000:700:356:339:96"), p("900:300:736:719:96"));
        assert_eq!(ungrown(before, grown, grown), before, "am Rand hereingeschoben: wieder zurück");
        assert_eq!(ungrown(before, grown, p("50:60:736:719:96")), p("50:60:356:339:96"), "verschoben");
        assert_eq!(ungrown(before, grown, p("50:60:1104:1078:144")), p("50:60:534:508:144"), "anderer Monitor");
    }

    fn r(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    fn mon(x: i32, y: i32, w: i32, h: i32, dpi: u32) -> Monitor {
        Monitor { full: r(x, y, w, h), work: r(x, y, w, h - 32), dpi }
    }
    fn at(x: i32, y: i32, w: i32, h: i32) -> Place {
        Place { rect: r(x, y, w, h), dpi: 96 }
    }

    #[test]
    fn format_round_trip() {
        let p = Place { rect: r(-2560, 60, 1600, 1000), dpi: 144 };
        assert_eq!(p.to_string(), "-2560:60:1600:1000:144");
        assert_eq!(Place::parse(&p.to_string()), Some(p));
        for bad in ["", "1:2:3", "a:0:800:600:96", "0:0:16:16:96", "0:0:800:600:0", "0:0:800:600:96:1", "9999999:0:800:600:96"] {
            assert_eq!(Place::parse(bad), None, "{bad}");
        }
    }

    /// Wo es zuging, geht es auf; was in der Taskleiste steckte, rückt heraus.
    #[test]
    fn stays_unless_under_the_taskbar() {
        let m = mon(0, 0, 2560, 1440, 96);
        let fit = |p| fit(p, &[m], &m);
        assert_eq!(fit(at(100, 60, 1600, 1000)), r(100, 60, 1600, 1000));
        assert_eq!(fit(at(338, 338, 1565, 1133)), r(338, 283, 1565, 1133), "unten heraus");
        assert_eq!(fit(at(0, 0, 4000, 3000)), r(-8, 0, 2576, 1416), "höchstens die freie Fläche");
        assert_eq!(fit(at(100, -40, 800, 600)), r(100, 0, 800, 600), "Titelleiste erreichbar");
        assert_eq!(fit(at(2400, 100, 800, 600)), r(1768, 100, 800, 600), "nicht rechts hinaus");
        // Links bzw. rechts eingerastet: der unsichtbare Rahmen ragt hinaus, das bleibt so
        assert_eq!(fit(at(-7, 0, 1294, 1415)), r(-7, 0, 1294, 1415));
        assert_eq!(fit(at(1273, 0, 1294, 1415)), r(1273, 0, 1294, 1415));
    }

    #[test]
    fn several_monitors() {
        let (main, left) = (mon(0, 0, 3840, 1600, 96), mon(-2560, 0, 2560, 1440, 96));
        let all = [main, left];
        assert_eq!(fit(at(-2000, 100, 1600, 1000), &all, &main), r(-2000, 100, 1600, 1000), "zweiter Monitor");
        assert_eq!(fit(at(-800, 100, 1600, 1000), &all, &main), r(-800, 100, 1600, 1000), "über beide");
        // Zweiter Monitor abgesteckt: mittig auf dem, auf dem das Fenster entsteht
        assert_eq!(fit(at(-2000, 100, 1600, 1000), &[main], &main), r(1120, 284, 1600, 1000));
        // Andere Skalierung: gleiche Größe fürs Auge
        let big = mon(0, 0, 3840, 2160, 192);
        assert_eq!(fit(at(100, 100, 1000, 800), &[big], &big), r(100, 100, 2000, 1600));
    }

    #[test]
    fn centered_above_the_taskbar() {
        let m = mon(0, 0, 2560, 1440, 96);
        assert_eq!(center(1565, 1133, 96, &m), r(497, 137, 1565, 1133));
        assert_eq!(center(1565, 1133, 96, &mon(0, 0, 1366, 768, 96)), r(0, 0, 1366, 736), "kleiner Laptop");
    }

    /// Am echten (unsichtbaren) Fenster: setzen, lesen, wieder setzen ergibt dasselbe.
    #[test]
    fn apply_and_read_window() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_OVERLAPPEDWINDOW};
        let class = crate::winutil::wide("STATIC");
        // SAFETY: eigenes, nie gezeigtes Fenster dieses Threads
        let w = unsafe { CreateWindowExW(0, class.as_ptr(), std::ptr::null(), WS_OVERLAPPEDWINDOW, 0, 0, 600, 400, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null()) };
        assert!(!w.is_null());
        let h = w as Hwnd;
        let home = monitor_of(h).expect("Monitor");
        let p = Place { rect: r(home.work.x + 40, home.work.y + 30, 700, 500), dpi: home.dpi };
        apply(h, Some(p));
        assert_eq!(read(h), Some((p, false)));
        apply(h, None);
        let (c, _) = read(h).unwrap();
        assert_eq!(c.rect, center(700, 500, home.dpi, &home));
        unsafe { DestroyWindow(w) };
    }
}
