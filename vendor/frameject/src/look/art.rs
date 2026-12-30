//! Bunte Symbole für Menüs, Knöpfe, Werkzeugleisten und Fenster: flache Flächen im 16er-Raster,
//! einmal je Pixelgröße geglättet gerechnet und als Textur gemerkt. Gemeinsamer Zeichensatz mit
//! dem RDP-Manager, die Zeichenbefehle von egui könnten keine nicht konvexen Flächen.

use egui::{Color32, ColorImage, Painter, Rect, TextureHandle};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Name des Symbols nach dem, was es zeigt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Art {
    Folder,
    Network,
    Host,
    Hosts,
    Terminal,
    Globe,
    AppWindow,
    Search,
    Monitor,
    Language,
    Rack,
    Overview,
    Star,
    Lock,
    Connect,
    Disconnect,
    Logbook,
    Chart,
    History,
    Image,
    TabSwap,
    Check,
    Cancel,
    Delete,
    Add,
    Info,
    Error,
    Help,
    Warning,
    New,
    Page,
    Edit,
    Copy,
    Refresh,
    User,
    Users,
    Key,
    SshKey,
    Database,
    Gear,
    Exit,
    ArrowUp,
    ArrowDown,
    Palette,
    Drive,
    Shield,
    Keyboard,
    Certificate,
    Open,
    Pause,
    Play,
    Stop,
    Skip,
    Transfer,
    Upload,
    Download,
    Queue,
    QueueAdd,
    Home,
    Tree,
    FolderAdd,
    FolderUp,
    View,
    Rename,
    Move,
    Trash,
    Cut,
    Paste,
    Undo,
    Redo,
    SelectAll,
    Disk,
    Print,
    FindNext,
    Replace,
    Goto,
    Filter,
    Clock,
    Calendar,
    Compare,
    Sync,
    Speaker,
    Flag,
    Link,
    Speed,
    Tray,
    Sort,
    Font,
    Archive,
    Swap,
    Panes,
    Single,
    Sun,
    Moon,
    Pulse,
    Power,
}

/// Alle Symbole, für Übersichten und Tests.
pub const ALL: &[Art] = &[
    Art::Folder,
    Art::Network,
    Art::Host,
    Art::Hosts,
    Art::Terminal,
    Art::Globe,
    Art::AppWindow,
    Art::Search,
    Art::Monitor,
    Art::Language,
    Art::Rack,
    Art::Overview,
    Art::Star,
    Art::Lock,
    Art::Connect,
    Art::Disconnect,
    Art::Logbook,
    Art::Chart,
    Art::History,
    Art::Image,
    Art::TabSwap,
    Art::Check,
    Art::Cancel,
    Art::Delete,
    Art::Add,
    Art::Info,
    Art::Error,
    Art::Help,
    Art::Warning,
    Art::New,
    Art::Page,
    Art::Edit,
    Art::Copy,
    Art::Refresh,
    Art::User,
    Art::Users,
    Art::Key,
    Art::SshKey,
    Art::Database,
    Art::Gear,
    Art::Exit,
    Art::ArrowUp,
    Art::ArrowDown,
    Art::Palette,
    Art::Drive,
    Art::Shield,
    Art::Keyboard,
    Art::Certificate,
    Art::Open,
    Art::Pause,
    Art::Play,
    Art::Stop,
    Art::Skip,
    Art::Transfer,
    Art::Upload,
    Art::Download,
    Art::Queue,
    Art::QueueAdd,
    Art::Home,
    Art::Tree,
    Art::FolderAdd,
    Art::FolderUp,
    Art::View,
    Art::Rename,
    Art::Move,
    Art::Trash,
    Art::Cut,
    Art::Paste,
    Art::Undo,
    Art::Redo,
    Art::SelectAll,
    Art::Disk,
    Art::Print,
    Art::FindNext,
    Art::Replace,
    Art::Goto,
    Art::Filter,
    Art::Clock,
    Art::Calendar,
    Art::Compare,
    Art::Sync,
    Art::Speaker,
    Art::Flag,
    Art::Link,
    Art::Speed,
    Art::Tray,
    Art::Sort,
    Art::Font,
    Art::Archive,
    Art::Swap,
    Art::Panes,
    Art::Single,
    Art::Sun,
    Art::Moon,
    Art::Pulse,
    Art::Power,
];

type P = (f32, f32);

enum Shape {
    /// Fläche aus geschlossenen Linienzügen
    Fill(Vec<Vec<P>>, Color32),
    /// Linienzug mit runden Enden, Breite
    Line(Vec<P>, f32, Color32),
    /// Fläche wegnehmen (Loch oder Lücke um etwas Davorliegendes)
    Cut(Vec<P>),
}

const BLUE: u32 = 0x4a90e2;
const DBLUE: u32 = 0x2f6db5;
const GREEN: u32 = 0x34a853;
const RED: u32 = 0xe5484d;
const YELLOW: u32 = 0xffc943;
const ORANGE: u32 = 0xf07f2e;
const STEEL: u32 = 0x7a8699;
const DARK: u32 = 0x2b3340;
/// Leuchte an Servern und Laufwerken
const LAMP: u32 = 0x8cf0a0;
/// Papier und Fenster, deren Rand und die Zeilen darauf
const PAPER: u32 = 0xf2f4f7;
const BORDER: u32 = 0x9aa5b4;
const LINES: u32 = 0x8fa3bd;

/// Teiler je Pixel und Richtung beim Glätten
const SUB: usize = 6;

fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

fn circle((x, y): P, r: f32) -> Vec<P> {
    (0..=40).map(|i| (i as f32 / 40.0 * std::f32::consts::TAU).sin_cos()).map(|(s, c)| (x + r * c, y + r * s)).collect()
}

/// Rechteck mit runden Ecken, geschlossen (letzter Punkt = erster).
fn round_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Vec<P> {
    let mut v = Vec::new();
    for (cx, cy, from) in [(x + w - r, y + r, -90.0f32), (x + w - r, y + h - r, 0.0), (x + r, y + h - r, 90.0), (x + r, y + r, 180.0)] {
        for i in 0..=8 {
            let (s, c) = (from + i as f32 * 11.25).to_radians().sin_cos();
            v.push((cx + r * c, cy + r * s));
        }
    }
    v.push(v[0]);
    v
}

/// Pfad in SVG-Schreibweise, nur M, L, C, c und Z.
fn path(d: &str) -> Vec<Vec<P>> {
    let mut out: Vec<Vec<P>> = Vec::new();
    let mut nums: Vec<f32> = Vec::new();
    let mut cmd = ' ';
    let mut flush = |cmd: char, nums: &mut Vec<f32>| {
        let pts: Vec<P> = nums.chunks_exact(2).map(|c| (c[0], c[1])).collect();
        nums.clear();
        match cmd {
            'M' => out.push(pts),
            'L' => out.last_mut().expect("M zuerst").extend(pts),
            'C' | 'c' => {
                let line = out.last_mut().expect("M zuerst");
                for k in pts.chunks_exact(3) {
                    let a = *line.last().expect("Punkt");
                    let abs = |p: P| if cmd == 'c' { (a.0 + p.0, a.1 + p.1) } else { p };
                    let (b, c, d) = (abs(k[0]), abs(k[1]), abs(k[2]));
                    for i in 1..=10 {
                        let t = i as f32 / 10.0;
                        let u = 1.0 - t;
                        let f = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
                        line.push((f(a.0, b.0, c.0, d.0), f(a.1, b.1, c.1, d.1)));
                    }
                }
            }
            _ => {}
        }
    };
    let mut num = String::new();
    for ch in d.chars().chain(std::iter::once(' ')) {
        let goes_on = ch.is_ascii_digit() || (ch == '.' && !num.contains('.')) || (ch == '-' && num.is_empty());
        if goes_on {
            num.push(ch);
            continue;
        }
        if !num.is_empty() {
            nums.push(num.parse().unwrap_or(0.0));
            num.clear();
        }
        if ch == '-' || ch == '.' {
            num.push(ch);
        } else if ch.is_ascii_alphabetic() {
            flush(cmd, &mut nums);
            cmd = ch;
        }
    }
    flush(cmd, &mut nums);
    out
}

const LAND: &str = "M2.1 5.2C3 3.2 4.8 1.9 7 1.6c.8 .5 .4 1.3 -.5 1.7 -.1 1.2 -1.4 1.3 -1.8 2.3 -.4 1 -1.2 1 -1.5 1.9 -.6 .2 -1.2 -.3 -1.5 -.8 0 -.5 .2 -1 .4 -1.5Z\
M4.2 8.7c1.2 0 2.3 .6 2.4 1.6 -.1 1.2 -1 1.7 -1.4 2.9 -.3 .2 -.6 0 -.8 -.2 -.8 -1.3 -1.1 -2.9 -.2 -4.3Z\
M9.3 3c.9 -.9 2 -1.1 3 -.7 1 .9 1.7 2 2 3.3 -.6 .5 -1.4 0 -2.1 -.2 -.2 .6 .7 .9 1 1.5 -.1 1.7 -1.1 2.6 -1.4 4.1 -.4 .8 -1.1 .7 -1.3 -.1 -.2 -1.1 0 -2 -.5 -2.9 -1.1 -.2 -1.7 -1.1 -1.5 -2.2 .2 -.8 .6 -1.2 1 -1.6 -.3 -.3 -.4 -.8 -.2 -1.2Z";

/// Weltkugel um `at` mit Radius `r`.
fn globe(v: &mut Vec<Shape>, at: P, r: f32) {
    let k = r / 6.7;
    let land = path(LAND).into_iter().map(|l| l.into_iter().map(|(x, y)| (at.0 + (x - 8.0) * k, at.1 + (y - 7.8) * k)).collect()).collect();
    v.push(Shape::Fill(vec![circle(at, r)], rgb(0x3a82d2)));
    v.push(Shape::Fill(land, rgb(0xe9eff6)));
    // Feiner Rand, sonst fransen die hellen Kontinente auf weißem Grund aus
    v.push(Shape::Line(circle(at, r - 0.35), 0.7, rgb(0x2a66ae)));
}

/// Zwei Einschübe übereinander, `lamp` in Grün oder Weiß.
fn server(v: &mut Vec<Shape>, x: f32, y: f32, w: f32, h: f32, gap: f32, lamp: Color32, slot: bool) {
    for (i, c) in [0x4a90e2, 0x2f6db5].into_iter().enumerate() {
        let top = y + i as f32 * (h + gap);
        let mid = top + h / 2.0;
        v.push(Shape::Fill(vec![round_rect(x, top, w, h, 1.4)], rgb(c)));
        v.push(Shape::Fill(vec![circle((x + w * 0.21, mid), h * 0.19)], lamp));
        if slot {
            v.push(Shape::Line(vec![(x + w * 0.46, mid), (x + w * 0.81, mid)], 1.2, Color32::WHITE));
        }
    }
}

/// Runder Grund der Zeichen für OK, Abbrechen, Info und so weiter.
fn disc(v: &mut Vec<Shape>, col: u32) {
    v.push(Shape::Fill(vec![circle((8.0, 8.0), 6.8)], rgb(col)));
}

/// Fenster mit farbiger Titelleiste.
fn window(v: &mut Vec<Shape>, title: Color32) {
    let frame = round_rect(1.0, 2.0, 14.0, 12.0, 1.8);
    v.push(Shape::Fill(vec![frame.clone()], rgb(PAPER)));
    v.push(Shape::Line(frame, 0.8, rgb(BORDER)));
    v.push(Shape::Fill(path("M0.6 5.6L0.6 3.8C.6 2.6 1.6 1.6 2.8 1.6L13.2 1.6C14.4 1.6 15.4 2.6 15.4 3.8L15.4 5.6Z"), title));
}

/// Blatt mit umgeknickter Ecke, `at` oben links.
fn page(v: &mut Vec<Shape>, at: P, size: P) {
    let (x, y, r, b, f) = (at.0, at.1, at.0 + size.0, at.1 + size.1, 3.2);
    let sheet = vec![(x, y), (r - f, y), (r, y + f), (r, b), (x, b), (x, y)];
    v.push(Shape::Line(sheet.clone(), 1.0, rgb(BORDER)));
    v.push(Shape::Fill(vec![sheet], rgb(PAPER)));
    v.push(Shape::Fill(vec![vec![(r - f, y - 0.3), (r + 0.3, y + f), (r - f, y + f)]], rgb(BORDER)));
}

/// Bildschirm auf Fuß.
fn monitor(v: &mut Vec<Shape>, at: P, size: P, foot: Color32) {
    let (m, b) = (at.0 + size.0 / 2.0, at.1 + size.1);
    v.push(Shape::Line(vec![(m, b - 0.5), (m, b + 1.9)], 2.0, rgb(0x64748b)));
    v.push(Shape::Line(vec![(m - 2.5, b + 2.5), (m + 2.5, b + 2.5)], 1.5, foot));
    v.push(Shape::Fill(vec![round_rect(at.0, at.1, size.0, size.1, 1.6)], rgb(DBLUE)));
    v.push(Shape::Fill(vec![round_rect(at.0 + 1.2, at.1 + 1.2, size.0 - 2.4, size.1 - 2.4, 0.6)], rgb(0x7fb8f5)));
}

/// Person, `top` Mitte der Kopfoberkante, `k` Größe (1 = ganze Höhe).
fn person(v: &mut Vec<Shape>, top: P, k: f32, shirt: Color32) {
    let at = |(x, y): P| (top.0 + x * k, top.1 + y * k);
    let body = path("M-5.8 13C-5.8 9.2 -3.4 7.2 0 7.2C3.4 7.2 5.8 9.2 5.8 13Z").into_iter().map(|l| l.into_iter().map(at).collect()).collect();
    v.push(Shape::Fill(body, shirt));
    v.push(Shape::Fill(vec![circle(at((0.0, 3.0)), 3.0 * k)], rgb(0xf0b98d)));
}

/// Runde Marke unten rechts, für Zusätze wie "neu".
fn badge(v: &mut Vec<Shape>, col: u32) {
    v.push(Shape::Cut(circle((11.6, 11.6), 4.4)));
    v.push(Shape::Fill(vec![circle((11.6, 11.6), 3.6)], rgb(col)));
}

/// Plus in der Marke.
fn plus(v: &mut Vec<Shape>) {
    v.push(Shape::Line(vec![(9.8, 11.6), (13.4, 11.6)], 1.2, Color32::WHITE));
    v.push(Shape::Line(vec![(11.6, 9.8), (11.6, 13.4)], 1.2, Color32::WHITE));
}

fn shapes(g: Art, dark: bool) -> Vec<Shape> {
    use Shape::{Cut, Fill, Line};
    let mut v = Vec::new();
    // Auf dunklem Grund heller, sonst geht Grau darin unter
    let steel = rgb(if dark { 0xa9b4c3 } else { STEEL });
    match g {
        Art::Folder | Art::Network => {
            v.push(Fill(path("M1.5 12.5L1.5 3.5C1.5 2.9 1.9 2.5 2.5 2.5L5.9 2.5L7.5 4.2L13.5 4.2C14.1 4.2 14.5 4.6 14.5 5.2L14.5 8L14.5 12.5Z"), rgb(0xd9961a)));
            v.push(Fill(vec![round_rect(1.5, 5.7, 13.0, 8.0, 1.2)], rgb(YELLOW)));
            if g == Art::Network {
                v.push(Cut(round_rect(6.6, 6.9, 9.4, 10.0, 1.5)));
                v.push(Line(vec![(9.6, 14.6), (13.0, 14.6)], 1.2, steel));
                v.push(Line(vec![(11.3, 12.6), (11.3, 14.4)], 1.4, steel));
                v.push(Fill(vec![round_rect(7.5, 7.8, 7.6, 5.2, 0.9)], rgb(BLUE)));
            }
        }
        Art::Host => server(&mut v, 1.5, 2.0, 13.0, 5.4, 1.2, rgb(0x8cf0a0), true),
        Art::Hosts => {
            server(&mut v, 1.0, 1.3, 11.0, 4.5, 1.0, Color32::WHITE, false);
            v.push(Cut(circle((10.8, 10.8), 5.2)));
            globe(&mut v, (10.8, 10.8), 4.5);
        }
        Art::Terminal => {
            v.push(Fill(vec![round_rect(1.0, 2.0, 14.0, 12.0, 2.0)], rgb(0x2b3340)));
            v.push(Line(round_rect(1.0, 2.0, 14.0, 12.0, 2.0), 0.8, rgb(0x6b7789)));
            v.push(Line(vec![(4.0, 5.5), (6.6, 8.0), (4.0, 10.5)], 1.5, rgb(0x5fe08a)));
            v.push(Line(vec![(8.3, 10.8), (11.9, 10.8)], 1.4, Color32::WHITE));
        }
        Art::Globe => globe(&mut v, (8.0, 8.0), 6.7),
        Art::AppWindow => {
            window(&mut v, rgb(ORANGE));
            v.push(Line(vec![(5.0, 9.8), (10.4, 9.8)], 1.4, rgb(0xf07f2e)));
            v.push(Line(vec![(8.2, 7.5), (10.6, 9.8), (8.2, 12.1)], 1.4, rgb(0xf07f2e)));
        }
        Art::Search => {
            v.push(Line(vec![(10.3, 10.3), (14.0, 14.0)], 2.4, steel));
            v.push(Fill(vec![circle((6.7, 6.7), 4.6)], rgb(0xd8f3df)));
            v.push(Line(circle((6.7, 6.7), 4.6), 1.8, rgb(0x34a853)));
        }
        Art::Monitor => {
            monitor(&mut v, (1.0, 2.0), (14.0, 9.5), steel);
        }
        Art::Language => {
            v.push(Fill(vec![round_rect(0.8, 0.8, 9.6, 9.6, 1.6)], rgb(BLUE)));
            v.push(Line(vec![(2.9, 7.9), (5.1, 2.9), (7.3, 7.9)], 1.2, Color32::WHITE));
            v.push(Line(vec![(3.8, 6.2), (6.4, 6.2)], 1.1, Color32::WHITE));
            v.push(Cut(round_rect(5.4, 5.4, 11.0, 11.0, 2.2)));
            v.push(Fill(vec![round_rect(6.2, 6.2, 9.2, 9.2, 1.6)], rgb(DBLUE)));
            v.push(Line(vec![(10.8, 7.5), (10.8, 8.8)], 1.1, Color32::WHITE));
            v.push(Line(vec![(8.2, 9.2), (13.4, 9.2)], 1.1, Color32::WHITE));
            v.push(Line(path("M12.4 9.4C11.8 11.6 10.4 13 8.4 13.8").remove(0), 1.1, Color32::WHITE));
            v.push(Line(path("M9.2 9.4C9.8 11.6 11.2 13 13.2 13.8").remove(0), 1.1, Color32::WHITE));
        }
        Art::Rack => {
            for (i, y) in [1.3f32, 5.9, 10.5].into_iter().enumerate() {
                v.push(Fill(vec![round_rect(2.0, y, 12.0, 4.0, 1.1)], rgb(match (dark, i == 1) { (false, true) => 0x64748b, (false, false) => STEEL, (true, true) => 0x8492a6, (true, false) => 0x98a5b7 })));
                v.push(Fill(vec![circle((4.4, y + 2.0), 0.9)], rgb(LAMP)));
                v.push(Line(vec![(7.4, y + 2.0), (11.6, y + 2.0)], 1.0, Color32::WHITE));
            }
        }
        Art::Overview => {
            window(&mut v, rgb(BLUE));
            for (x, top, col) in [(3.4, 9.6, GREEN), (6.9, 7.4, ORANGE), (10.4, 8.6, RED)] {
                v.push(Fill(vec![round_rect(x, top, 2.2, 12.6 - top, 0.5)], rgb(col)));
            }
        }
        Art::Star => {
            let star: Vec<P> = (0..=10)
                .map(|i| {
                    let (s, c) = (i as f32 * std::f32::consts::PI / 5.0 - std::f32::consts::FRAC_PI_2).sin_cos();
                    let r = if i % 2 == 0 { 6.6 } else { 3.1 };
                    (8.0 + r * c, 8.6 + r * s)
                })
                .collect();
            v.push(Line(star.clone(), 1.6, rgb(0xe9a71e)));
            v.push(Fill(vec![star], rgb(YELLOW)));
        }
        Art::Lock => {
            v.push(Line(path("M4.9 8L4.9 5.2C4.9 1.2 11.1 1.2 11.1 5.2L11.1 8").remove(0), 1.8, steel));
            v.push(Fill(vec![round_rect(2.8, 6.8, 10.4, 7.8, 1.6)], rgb(0xffb92e)));
            v.push(Fill(vec![circle((8.0, 10.0), 1.3)], rgb(0x7a4f00)));
            v.push(Line(vec![(8.0, 10.2), (8.0, 12.1)], 1.1, rgb(0x7a4f00)));
        }
        Art::Connect | Art::Disconnect => {
            let d = if g == Art::Connect { 0.0 } else { 1.0 };
            v.push(Line(vec![(2.0, 14.0), (5.0 - d, 11.0 + d)], 1.7, steel));
            v.push(Line(vec![(14.0, 2.0), (11.0 + d, 5.0 - d)], 1.7, steel));
            if g == Art::Disconnect {
                v.push(Line(vec![(5.4, 7.6), (7.0, 6.0)], 1.3, steel));
                v.push(Line(vec![(7.9, 10.1), (9.5, 8.5)], 1.3, steel));
            }
            v.push(Fill(vec![vec![(4.4 - d, 7.0 + d), (9.0 - d, 11.6 + d), (6.9 - d, 13.0 + d), (4.0 - d, 12.6 + d), (3.0 - d, 9.1 + d)]], rgb(DBLUE)));
            v.push(Fill(vec![vec![(7.0 + d, 4.4 - d), (11.6 + d, 9.0 - d), (13.0 + d, 6.9 - d), (12.6 + d, 3.6 - d), (9.1 + d, 3.0 - d)]], rgb(BLUE)));
        }
        Art::Logbook => {
            v.push(Fill(vec![round_rect(2.2, 1.2, 11.8, 13.6, 1.7)], rgb(BLUE)));
            v.push(Fill(path("M5 1.2L3.9 1.2C3 1.2 2.2 2 2.2 2.9L2.2 13.1C2.2 14 3 14.8 3.9 14.8L5 14.8Z"), rgb(0x245a99)));
            for (y, x) in [(4.6, 11.6), (7.4, 11.6), (10.2, 9.8)] {
                v.push(Line(vec![(7.2, y), (x, y)], 1.1, Color32::WHITE));
            }
        }
        Art::Chart => {
            page(&mut v, (1.4, 1.2), (10.2, 13.0));
            for (y, x) in [(4.2, 8.8), (6.6, 6.4)] {
                v.push(Line(vec![(3.8, y), (x, y)], 1.0, rgb(LINES)));
            }
            v.push(Cut(round_rect(4.7, 8.1, 3.9, 8.5, 0.8)));
            v.push(Cut(round_rect(8.1, 4.9, 3.9, 11.7, 0.8)));
            v.push(Cut(round_rect(11.5, 6.9, 3.9, 9.7, 0.8)));
            for (x, top, col) in [(5.4, 8.8, RED), (8.8, 5.6, BLUE), (12.2, 7.6, GREEN)] {
                v.push(Fill(vec![round_rect(x, top, 2.5, 15.0 - top, 0.6)], rgb(col)));
            }
        }
        Art::History => {
            page(&mut v, (1.4, 1.2), (10.2, 13.0));
            for (y, x) in [(4.2, 7.4), (6.6, 6.2), (9.0, 5.4)] {
                v.push(Line(vec![(3.8, y), (x, y)], 1.0, rgb(LINES)));
            }
            v.push(Cut(circle((10.6, 10.6), 5.1)));
            v.push(Fill(vec![circle((10.6, 10.6), 4.3)], rgb(BLUE)));
            v.push(Line(vec![(10.6, 8.0), (10.6, 10.9), (12.6, 10.9)], 1.2, Color32::WHITE));
        }
        Art::Image => {
            let frame = round_rect(1.2, 2.4, 13.6, 11.2, 1.6);
            v.push(Fill(vec![frame], rgb(0x8cc4f7)));
            v.push(Fill(vec![circle((11.0, 5.7), 1.5)], rgb(0xffd45e)));
            v.push(Fill(path("M1.2 11.4L5.6 6.8L10 11.2L11.6 9.6L14.8 12.4C14.6 13.1 14 13.6 13.2 13.6L2.8 13.6C1.9 13.6 1.2 12.9 1.2 12Z"), rgb(GREEN)));
        }
        Art::TabSwap => {
            v.push(Fill(vec![round_rect(1.2, 5.2, 9.8, 9.4, 1.4)], rgb(DBLUE)));
            v.push(Cut(round_rect(4.0, 0.6, 11.6, 10.6, 2.0)));
            let front = round_rect(5.2, 1.8, 9.4, 8.2, 1.2);
            v.push(Fill(vec![front.clone()], rgb(PAPER)));
            v.push(Line(front, 0.8, rgb(BLUE)));
            v.push(Fill(path("M4.8 4.4L4.8 2.8C4.8 2 5.4 1.4 6.2 1.4L13.6 1.4C14.4 1.4 15 2 15 2.8L15 4.4Z"), rgb(BLUE)));
        }
        Art::Check => {
            disc(&mut v, GREEN);
            v.push(Line(vec![(4.9, 8.3), (7.1, 10.5), (11.2, 5.8)], 1.7, Color32::WHITE));
        }
        Art::Cancel => {
            disc(&mut v, RED);
            v.push(Line(vec![(5.6, 5.6), (10.4, 10.4)], 1.7, Color32::WHITE));
            v.push(Line(vec![(10.4, 5.6), (5.6, 10.4)], 1.7, Color32::WHITE));
        }
        Art::Delete => {
            disc(&mut v, RED);
            v.push(Line(vec![(4.9, 8.0), (11.1, 8.0)], 1.9, Color32::WHITE));
        }
        Art::Add => {
            disc(&mut v, GREEN);
            v.push(Line(vec![(4.9, 8.0), (11.1, 8.0)], 1.8, Color32::WHITE));
            v.push(Line(vec![(8.0, 4.9), (8.0, 11.1)], 1.8, Color32::WHITE));
        }
        Art::Info => {
            disc(&mut v, 0x3a82d2);
            v.push(Fill(vec![circle((8.0, 4.9), 1.05)], Color32::WHITE));
            v.push(Line(vec![(8.0, 7.6), (8.0, 11.2)], 1.8, Color32::WHITE));
        }
        Art::Error => {
            disc(&mut v, RED);
            v.push(Line(vec![(8.0, 4.6), (8.0, 8.4)], 1.8, Color32::WHITE));
            v.push(Fill(vec![circle((8.0, 11.3), 1.05)], Color32::WHITE));
        }
        Art::Help => {
            disc(&mut v, 0x3a82d2);
            v.push(Line(path("M5.8 6.2C5.8 3.4 10.2 3.4 10.2 6.2C10.2 7.8 8 7.7 8 9.2").remove(0), 1.6, Color32::WHITE));
            v.push(Fill(vec![circle((8.0, 11.7), 1.0)], Color32::WHITE));
        }
        Art::Warning => {
            let tri = vec![(8.0, 2.4), (14.1, 13.3), (1.9, 13.3), (8.0, 2.4)];
            v.push(Line(tri.clone(), 2.0, rgb(0xffb92e)));
            v.push(Fill(vec![tri], rgb(0xffb92e)));
            v.push(Line(vec![(8.0, 6.2), (8.0, 9.4)], 1.6, rgb(0x4a3200)));
            v.push(Fill(vec![circle((8.0, 12.0), 1.0)], rgb(0x4a3200)));
        }
        Art::New => {
            page(&mut v, (2.4, 1.2), (10.4, 13.4));
            for (y, x) in [(6.2, 10.2), (8.6, 8.4)] {
                v.push(Line(vec![(4.9, y), (x, y)], 1.0, rgb(LINES)));
            }
            v.push(Cut(circle((11.6, 11.6), 4.4)));
            v.push(Fill(vec![circle((11.6, 11.6), 3.6)], rgb(GREEN)));
            v.push(Line(vec![(9.8, 11.6), (13.4, 11.6)], 1.2, Color32::WHITE));
            v.push(Line(vec![(11.6, 9.8), (11.6, 13.4)], 1.2, Color32::WHITE));
        }
        Art::Page => {
            page(&mut v, (2.4, 1.2), (11.2, 13.4));
            for (y, x) in [(6.2, 11.0), (8.7, 11.0), (11.2, 8.6)] {
                v.push(Line(vec![(4.9, y), (x, y)], 1.0, rgb(LINES)));
            }
        }
        Art::Edit => {
            v.push(Fill(vec![vec![(1.7, 14.3), (2.8, 10.4), (5.6, 13.2)]], rgb(0xf3cf9f)));
            v.push(Fill(vec![vec![(1.7, 14.3), (2.2, 12.5), (3.5, 13.8)]], rgb(0x3a4658)));
            v.push(Fill(vec![vec![(2.8, 10.4), (9.2, 4.0), (12.0, 6.8), (5.6, 13.2)]], rgb(0xffb02e)));
            v.push(Fill(vec![vec![(3.8, 11.4), (10.2, 5.0), (11.0, 5.8), (4.6, 12.2)]], rgb(0xe28f12)));
            v.push(Fill(vec![vec![(9.2, 4.0), (10.2, 3.0), (13.0, 5.8), (12.0, 6.8)]], rgb(0xb9c2ce)));
            v.push(Fill(path("M10.2 3L11.2 2C11.8 1.4 12.6 1.4 13.2 2L14 2.8C14.6 3.4 14.6 4.2 14 4.800L13 5.800Z"), rgb(RED)));
        }
        Art::Copy => {
            v.push(Fill(vec![round_rect(1.6, 1.2, 8.8, 10.4, 1.3)], rgb(0x8cb9ec)));
            v.push(Cut(round_rect(4.4, 3.4, 11.2, 12.4, 1.9)));
            let front = round_rect(5.6, 4.6, 8.8, 10.0, 1.2);
            v.push(Fill(vec![front.clone()], rgb(PAPER)));
            v.push(Line(front, 0.8, rgb(BLUE)));
            for y in [7.6, 9.8, 12.0] {
                v.push(Line(vec![(7.7, y), (12.3, y)], 0.9, rgb(BLUE)));
            }
        }
        Art::Refresh => {
            let arc = (2..=30).map(|i| (i as f32 * 10.0).to_radians().sin_cos()).map(|(s, c)| (8.0 + 5.2 * c, 8.2 + 5.2 * s)).collect();
            v.push(Line(arc, 2.0, rgb(GREEN)));
            v.push(Fill(vec![vec![(12.2, 0.9), (13.9, 6.2), (8.7, 6.0)]], rgb(GREEN)));
        }
        Art::User => person(&mut v, (8.0, 1.6), 1.0, rgb(0xe5575c)),
        Art::Users => {
            person(&mut v, (10.9, 1.3), 0.82, rgb(GREEN));
            v.push(Cut(circle((5.9, 5.8), 3.6)));
            v.push(Cut(path("M0 16C0 11 2 8.7 5.9 8.700C9.8 8.7 11.8 11 11.8 16Z").remove(0)));
            person(&mut v, (5.9, 3.0), 0.9, rgb(BLUE));
        }
        Art::Key => {
            let gold = rgb(0xe9a71e);
            v.push(Line(circle((4.9, 8.0), 2.9), 2.0, gold));
            v.push(Line(vec![(8.0, 8.0), (14.2, 8.0)], 1.9, gold));
            v.push(Line(vec![(13.7, 8.0), (13.7, 10.8)], 1.7, gold));
            v.push(Line(vec![(10.7, 8.0), (10.7, 10.2)], 1.6, gold));
        }
        Art::SshKey => {
            // Konsole oben links, davor ein Schlüssel
            v.push(Fill(vec![round_rect(0.8, 0.8, 12.6, 8.2, 1.6)], rgb(DARK)));
            v.push(Line(vec![(3.0, 3.2), (5.0, 4.9), (3.0, 6.6)], 1.3, rgb(0x5fe08a)));
            v.push(Line(vec![(6.3, 6.8), (9.2, 6.8)], 1.2, Color32::WHITE));
            let gold = rgb(0xe9a71e);
            v.push(Line(circle((4.6, 12.4), 2.2), 1.7, gold));
            v.push(Line(vec![(6.9, 12.4), (15.0, 12.4)], 1.6, gold));
            v.push(Line(vec![(14.4, 12.4), (14.4, 14.8)], 1.4, gold));
            v.push(Line(vec![(11.8, 12.4), (11.8, 14.4)], 1.4, gold));
        }
        Art::Database => {
            v.push(Fill(path("M2.4 3.8L2.4 12.2C2.4 13.6 4.9 14.8 8 14.8C11.1 14.8 13.6 13.6 13.6 12.2L13.6 3.8Z"), rgb(0x14a89d)));
            for y in [7.0f32, 10.4] {
                let line = [(2.4, 0.0), (3.6, 1.2), (5.6, 1.8), (8.0, 2.0), (10.4, 1.8), (12.4, 1.2), (13.6, 0.0)].map(|(x, d)| (x, y + d));
                v.push(Line(line.to_vec(), 1.0, rgb(0xd5f5f1)));
            }
            v.push(Fill(path("M2.4 3.8C2.4 2.4 4.9 1.2 8 1.2C11.1 1.2 13.6 2.4 13.6 3.8C13.6 5.2 11.1 6.4 8 6.4C4.9 6.4 2.4 5.2 2.4 3.8Z"), rgb(0x6fd6cc)));
        }
        Art::Gear => {
            let mut gear = Vec::new();
            for k in 0..8 {
                for (a, r) in [(-15.0f32, 5.0), (-10.0, 7.0), (10.0, 7.0), (15.0, 5.0)] {
                    let (s, c) = (k as f32 * 45.0 + a).to_radians().sin_cos();
                    gear.push((8.0 + r * c, 8.0 + r * s));
                }
            }
            v.push(Fill(vec![gear], steel));
            v.push(Cut(circle((8.0, 8.0), 2.3)));
        }
        Art::Exit => {
            v.push(Fill(vec![round_rect(6.2, 1.2, 8.4, 13.6, 1.4)], rgb(0xb9793f)));
            v.push(Fill(vec![circle((12.6, 8.2), 0.8)], rgb(0xffd45e)));
            v.push(Cut(round_rect(2.0, 6.1, 8.9, 3.8, 1.9)));
            v.push(Line(vec![(2.0, 8.0), (9.0, 8.0)], 1.8, rgb(GREEN)));
            v.push(Line(vec![(4.6, 5.2), (1.8, 8.0), (4.6, 10.8)], 1.8, rgb(GREEN)));
        }
        Art::ArrowUp | Art::ArrowDown => {
            let y = |v: f32| if g == Art::ArrowUp { v } else { 16.0 - v };
            v.push(Line(vec![(8.0, y(13.6)), (8.0, y(2.8))], 2.0, rgb(GREEN)));
            v.push(Line(vec![(3.9, y(6.8)), (8.0, y(2.7)), (12.1, y(6.8))], 2.0, rgb(GREEN)));
        }
        Art::Palette => {
            for (i, col) in [RED, ORANGE, 0xffc943, GREEN, 0x14a89d, BLUE, 0x8b63e6, 0xe06aa8, STEEL].into_iter().enumerate() {
                v.push(Fill(vec![round_rect(1.2 + (i % 3) as f32 * 4.8, 1.2 + (i / 3) as f32 * 4.8, 4.0, 4.0, 1.0)], rgb(col)));
            }
        }
        Art::Drive => {
            v.push(Fill(vec![round_rect(1.0, 3.8, 14.0, 8.6, 1.8)], rgb(0xa9b4c3)));
            v.push(Fill(path("M1 8.2L15 8.2L15 10.6C15 11.6 14.2 12.4 13.2 12.4L2.8 12.4C1.8 12.4 1 11.6 1 10.6Z"), rgb(STEEL)));
            v.push(Fill(vec![circle((12.4, 10.3), 1.0)], rgb(LAMP)));
            v.push(Line(vec![(3.4, 10.3), (7.4, 10.3)], 1.0, Color32::WHITE));
        }
        Art::Shield => {
            v.push(Fill(path("M8 1.1C9.8 2.5 11.8 3.2 14 3.300L14 7.600C14 11.2 11.6 13.7 8 15C4.4 13.7 2 11.2 2 7.600L2 3.300C4.2 3.2 6.2 2.5 8 1.100Z"), rgb(BLUE)));
            v.push(Fill(path("M8 1.1C9.8 2.5 11.8 3.2 14 3.300L14 7.600C14 11.2 11.6 13.7 8 15Z"), rgb(DBLUE)));
            v.push(Line(vec![(5.2, 8.0), (7.3, 10.1), (10.9, 5.9)], 1.6, Color32::WHITE));
        }
        Art::Keyboard => {
            v.push(Fill(vec![round_rect(0.8, 3.6, 14.4, 9.0, 1.7)], rgb(0x64748b)));
            for (y, xs) in [(5.4, &[2.6f32, 5.0, 7.4, 9.8, 12.2][..]), (7.7, &[2.6, 5.0, 7.4, 9.8, 12.2][..])] {
                for x in xs {
                    v.push(Fill(vec![round_rect(*x, y, 1.4, 1.4, 0.3)], rgb(PAPER)));
                }
            }
            v.push(Line(vec![(4.8, 10.7), (11.2, 10.7)], 1.2, rgb(PAPER)));
        }
        Art::Certificate => {
            let card = round_rect(1.0, 2.8, 14.0, 10.4, 1.6);
            v.push(Fill(vec![card.clone()], rgb(PAPER)));
            v.push(Line(card, 0.8, rgb(BORDER)));
            v.push(Fill(vec![circle((5.2, 6.5), 1.7)], rgb(ORANGE)));
            v.push(Fill(path("M2.4 11.600C2.4 9.5 3.5 8.8 5.2 8.800C6.9 8.8 8 9.5 8 11.600Z"), rgb(ORANGE)));
            for (y, x) in [(6.2, 13.0), (8.4, 13.0), (10.6, 11.8)] {
                v.push(Line(vec![(9.8, y), (x, y)], 1.0, rgb(STEEL)));
            }
        }
        Art::Open => {
            v.push(Fill(path("M1 12.6L1 3.5C1 2.9 1.4 2.5 2 2.5L5.4 2.5L7 4.2L12 4.2C12.6 4.2 13 4.6 13 5.2L13 12.6Z"), rgb(0xd9961a)));
            v.push(Fill(path("M3.6 6.8C3.8 6.4 4.2 6.2 4.6 6.2L14.8 6.2C15.4 6.2 15.8 6.8 15.5 7.3L13 13C12.8 13.4 12.4 13.6 12 13.6L1.8 13.6C1.2 13.6 .9 13.1 1.1 12.6Z"), rgb(YELLOW)));
        }
        // Ergänzungen für Dateiübertragung, gleiche Farben und gleiches Raster
        Art::Pause => {
            for x in [3.4, 9.2] {
                v.push(Fill(vec![round_rect(x, 2.4, 3.6, 11.2, 1.0)], rgb(BLUE)));
            }
        }
        Art::Play => {
            let tri = vec![(4.4, 3.0), (12.8, 8.0), (4.4, 13.0), (4.4, 3.0)];
            v.push(Line(tri.clone(), 1.8, rgb(GREEN)));
            v.push(Fill(vec![tri], rgb(GREEN)));
        }
        Art::Stop => {
            let p: Vec<P> = (0..=8).map(|i| (i as f32 * 45.0 + 22.5).to_radians().sin_cos()).map(|(s, c)| (8.0 + 7.2 * c, 8.0 + 7.2 * s)).collect();
            v.push(Fill(vec![p], rgb(RED)));
            v.push(Line(vec![(5.6, 5.6), (10.4, 10.4)], 1.8, Color32::WHITE));
            v.push(Line(vec![(10.4, 5.6), (5.6, 10.4)], 1.8, Color32::WHITE));
        }
        Art::Skip => {
            for x in [2.0, 7.4] {
                v.push(Fill(vec![vec![(x, 3.2), (x + 5.4, 8.0), (x, 12.8)]], rgb(BLUE)));
            }
            v.push(Line(vec![(13.8, 3.8), (13.8, 12.2)], 1.8, rgb(DBLUE)));
        }
        Art::Transfer => {
            v.push(Line(vec![(1.8, 5.0), (11.0, 5.0)], 2.0, rgb(BLUE)));
            v.push(Fill(vec![vec![(9.8, 1.4), (14.8, 5.0), (9.8, 8.6)]], rgb(BLUE)));
            v.push(Line(vec![(14.2, 11.0), (5.0, 11.0)], 2.0, rgb(GREEN)));
            v.push(Fill(vec![vec![(6.2, 7.4), (1.2, 11.0), (6.2, 14.6)]], rgb(GREEN)));
        }
        Art::Upload | Art::Download => {
            let (up, col) = (g == Art::Upload, if g == Art::Upload { BLUE } else { GREEN });
            v.push(Line(vec![(2.0, 10.6), (2.0, 13.8), (14.0, 13.8), (14.0, 10.6)], 1.8, steel));
            let y = |a: f32| if up { a } else { 12.2 - a };
            v.push(Line(vec![(8.0, y(10.6)), (8.0, y(5.0))], 2.2, rgb(col)));
            v.push(Fill(vec![vec![(3.8, y(6.4)), (8.0, y(1.2)), (12.2, y(6.4))]], rgb(col)));
        }
        Art::Queue | Art::QueueAdd => {
            for (y, col) in [(3.4, GREEN), (8.0, BLUE), (12.6, ORANGE)] {
                v.push(Fill(vec![round_rect(1.4, y - 1.6, 3.2, 3.2, 0.8)], rgb(col)));
                v.push(Line(vec![(6.8, y), (13.8, y)], 1.8, steel));
            }
            if g == Art::QueueAdd {
                badge(&mut v, GREEN);
                plus(&mut v);
            }
        }
        Art::Home => {
            v.push(Fill(vec![round_rect(3.2, 6.6, 9.6, 7.8, 0.8)], rgb(0xf3e3bf)));
            v.push(Fill(vec![round_rect(6.5, 9.4, 3.0, 5.0, 0.5)], rgb(0xb9793f)));
            v.push(Line(vec![(2.0, 7.9), (8.0, 2.4), (14.0, 7.9)], 2.2, rgb(RED)));
            v.push(Fill(vec![vec![(3.4, 7.4), (8.0, 3.2), (12.6, 7.4)]], rgb(RED)));
        }
        Art::Tree => {
            v.push(Line(vec![(4.2, 5.0), (4.2, 12.6), (8.6, 12.6)], 1.2, steel));
            v.push(Line(vec![(4.2, 8.0), (8.6, 8.0)], 1.2, steel));
            v.push(Fill(vec![round_rect(1.4, 1.4, 6.0, 4.0, 0.9)], rgb(YELLOW)));
            v.push(Fill(vec![round_rect(8.4, 6.2, 6.2, 3.6, 0.9)], rgb(BLUE)));
            v.push(Fill(vec![round_rect(8.4, 10.9, 6.2, 3.6, 0.9)], rgb(GREEN)));
        }
        Art::FolderAdd | Art::FolderUp => {
            v.append(&mut shapes(Art::Folder, dark));
            if g == Art::FolderAdd {
                badge(&mut v, GREEN);
                plus(&mut v);
            } else {
                v.push(Line(vec![(8.0, 12.6), (8.0, 8.4)], 1.5, rgb(0x2f7d3f)));
                v.push(Line(vec![(5.6, 9.8), (8.0, 7.4), (10.4, 9.8)], 1.5, rgb(0x2f7d3f)));
            }
        }
        Art::View => {
            page(&mut v, (1.6, 1.2), (10.4, 13.4));
            for (y, x) in [(4.4, 7.0), (6.8, 6.0)] {
                v.push(Line(vec![(3.9, y), (x, y)], 1.0, rgb(LINES)));
            }
            v.push(Cut(circle((10.2, 9.8), 4.4)));
            v.push(Line(vec![(12.4, 12.0), (14.6, 14.2)], 2.0, steel));
            v.push(Fill(vec![circle((10.2, 9.8), 3.0)], rgb(0xd8f3df)));
            v.push(Line(circle((10.2, 9.8), 3.0), 1.5, rgb(GREEN)));
        }
        Art::Rename => {
            let f = round_rect(1.0, 4.4, 14.0, 7.2, 1.3);
            v.push(Fill(vec![f.clone()], rgb(PAPER)));
            v.push(Line(f, 1.0, rgb(BLUE)));
            v.push(Line(vec![(3.4, 8.0), (6.8, 8.0)], 1.6, rgb(LINES)));
            v.push(Cut(round_rect(7.7, 1.0, 3.4, 14.0, 0.6)));
            v.push(Line(vec![(9.4, 2.4), (9.4, 13.6)], 1.4, rgb(ORANGE)));
            for y in [2.0, 14.0] {
                v.push(Line(vec![(8.0, y), (10.8, y)], 1.2, rgb(ORANGE)));
            }
        }
        Art::Move => {
            v.append(&mut shapes(Art::Folder, dark));
            v.push(Cut(round_rect(5.8, 7.2, 10.6, 6.6, 2.4)));
            v.push(Line(vec![(7.6, 10.5), (12.0, 10.5)], 1.9, rgb(BLUE)));
            v.push(Fill(vec![vec![(11.0, 7.4), (15.4, 10.5), (11.0, 13.6)]], rgb(BLUE)));
        }
        Art::Trash => {
            v.push(Line(vec![(2.4, 4.2), (13.6, 4.2)], 1.7, steel));
            v.push(Line(vec![(6.2, 3.8), (6.2, 2.0), (9.8, 2.0), (9.8, 3.8)], 1.3, steel));
            v.push(Fill(path("M3.4 5.6L12.6 5.6L11.9 13.4C11.8 14.2 11.2 14.8 10.4 14.8L5.6 14.8C4.8 14.8 4.2 14.2 4.1 13.4Z"), rgb(RED)));
            for x in [6.3, 9.7] {
                v.push(Line(vec![(x, 7.8), (x, 12.6)], 1.1, Color32::WHITE));
            }
        }
        Art::Cut => {
            v.push(Line(vec![(4.4, 1.8), (10.2, 10.6)], 1.7, steel));
            v.push(Line(vec![(11.6, 1.8), (5.8, 10.6)], 1.7, steel));
            v.push(Line(circle((4.4, 12.2), 1.9), 1.6, rgb(RED)));
            v.push(Line(circle((11.6, 12.2), 1.9), 1.6, rgb(RED)));
        }
        Art::Paste => {
            v.push(Fill(vec![round_rect(1.8, 2.2, 10.6, 12.4, 1.4)], rgb(0xb9793f)));
            v.push(Fill(vec![round_rect(4.4, 1.0, 5.4, 2.8, 0.9)], rgb(0xb9c2ce)));
            v.push(Cut(round_rect(5.4, 5.0, 10.6, 11.0, 1.6)));
            let s = round_rect(6.4, 6.0, 8.2, 8.8, 1.0);
            v.push(Fill(vec![s.clone()], rgb(PAPER)));
            v.push(Line(s, 0.8, rgb(BLUE)));
            for y in [8.6, 10.6, 12.6] {
                v.push(Line(vec![(8.2, y), (12.8, y)], 0.9, rgb(BLUE)));
            }
        }
        Art::Undo | Art::Redo => {
            let x = |a: f32| if g == Art::Undo { a } else { 16.0 - a };
            let arc = path("M5 5.6C10.4 4.2 13.4 6.6 13.2 9.6C13 12.2 10.8 13.4 7.4 13.2").remove(0);
            v.push(Line(arc.into_iter().map(|(a, y)| (x(a), y)).collect(), 2.0, rgb(BLUE)));
            v.push(Fill(vec![vec![(x(1.2), 6.2), (x(6.6), 1.8), (x(6.8), 9.2)]], rgb(BLUE)));
        }
        Art::SelectAll => {
            v.push(Fill(vec![round_rect(1.4, 1.4, 13.2, 13.2, 1.4)], rgb(PAPER)));
            v.push(Line(round_rect(1.4, 1.4, 13.2, 13.2, 1.4), 1.0, rgb(BLUE)));
            for (y, x) in [(4.6, 12.0), (8.0, 12.0), (11.4, 9.6)] {
                v.push(Line(vec![(4.0, y), (x, y)], 2.2, rgb(0x7fb8f5)));
            }
        }
        Art::Disk => {
            v.push(Fill(path("M1.4 3C1.4 2.1 2.1 1.4 3 1.4L11.6 1.4L14.6 4.4L14.6 13C14.6 13.9 13.9 14.6 13 14.6L3 14.6C2.1 14.6 1.4 13.9 1.4 13Z"), rgb(DBLUE)));
            v.push(Fill(vec![round_rect(4.4, 1.4, 6.4, 4.4, 0.4)], rgb(0xcfd8e3)));
            v.push(Fill(vec![round_rect(8.2, 2.2, 1.6, 2.8, 0.3)], rgb(DBLUE)));
            v.push(Fill(vec![round_rect(3.6, 8.2, 8.8, 6.4, 0.6)], rgb(PAPER)));
            for y in [10.3, 12.4] {
                v.push(Line(vec![(5.4, y), (10.6, y)], 0.9, rgb(LINES)));
            }
        }
        Art::Print => {
            v.push(Fill(vec![round_rect(4.0, 1.2, 8.0, 5.4, 0.6)], rgb(PAPER)));
            v.push(Line(round_rect(4.0, 1.2, 8.0, 5.4, 0.6), 0.8, rgb(BORDER)));
            v.push(Fill(vec![round_rect(1.2, 5.4, 13.6, 6.8, 1.4)], rgb(0x64748b)));
            v.push(Fill(vec![circle((12.6, 7.4), 0.7)], rgb(LAMP)));
            v.push(Fill(vec![round_rect(4.0, 9.2, 8.0, 5.6, 0.6)], rgb(PAPER)));
            for y in [11.2, 13.0] {
                v.push(Line(vec![(5.6, y), (10.4, y)], 0.9, rgb(LINES)));
            }
        }
        Art::FindNext => {
            v.append(&mut shapes(Art::Search, dark));
            v.push(Cut(circle((11.8, 4.4), 4.0)));
            v.push(Fill(vec![vec![(9.6, 1.0), (14.8, 4.4), (9.6, 7.8)]], rgb(BLUE)));
        }
        Art::Replace => {
            v.push(Fill(vec![round_rect(1.0, 1.4, 8.4, 5.6, 1.2)], rgb(ORANGE)));
            v.push(Fill(vec![round_rect(6.6, 9.0, 8.4, 5.6, 1.2)], rgb(BLUE)));
            v.push(Line(vec![(3.0, 9.0), (3.0, 11.8), (5.0, 11.8)], 1.4, steel));
            v.push(Line(vec![(13.0, 7.0), (13.0, 4.2), (11.0, 4.2)], 1.4, steel));
        }
        Art::Goto => {
            for y in [3.4, 8.0, 12.6] {
                v.push(Line(vec![(8.4, y), (14.2, y)], 1.6, steel));
            }
            v.push(Line(vec![(1.6, 8.0), (4.0, 8.0)], 2.0, rgb(GREEN)));
            v.push(Fill(vec![vec![(3.4, 4.6), (7.4, 8.0), (3.4, 11.4)]], rgb(GREEN)));
        }
        Art::Filter => {
            v.push(Fill(path("M1.4 2.2L14.6 2.2L9.8 8.4L9.8 13L6.2 14.8L6.2 8.4Z"), rgb(BLUE)));
            v.push(Fill(path("M1.4 2.2L14.6 2.2L13 4.3L3 4.3Z"), rgb(DBLUE)));
        }
        Art::Clock => {
            v.push(Fill(vec![circle((8.0, 8.0), 6.9)], rgb(DBLUE)));
            v.push(Fill(vec![circle((8.0, 8.0), 5.3)], rgb(PAPER)));
            v.push(Line(vec![(8.0, 4.6), (8.0, 8.2), (10.6, 9.6)], 1.4, rgb(DARK)));
        }
        Art::Calendar => {
            let f = round_rect(1.4, 2.6, 13.2, 12.0, 1.5);
            v.push(Fill(vec![f.clone()], rgb(PAPER)));
            v.push(Line(f, 0.8, rgb(BORDER)));
            v.push(Fill(path("M1 6.2L1 4.2C1 3.1 1.9 2.2 3 2.2L13 2.2C14.1 2.2 15 3.1 15 4.2L15 6.2Z"), rgb(RED)));
            for x in [4.8, 11.2] {
                v.push(Line(vec![(x, 1.5), (x, 3.6)], 1.3, steel));
            }
            for (x, y, c) in [(3.4, 7.8, LINES), (6.9, 7.8, LINES), (10.4, 7.8, LINES), (3.4, 11.0, LINES), (6.9, 11.0, BLUE)] {
                v.push(Fill(vec![round_rect(x, y, 2.2, 2.0, 0.4)], rgb(c)));
            }
        }
        Art::Compare => {
            for (x, c) in [(1.0, BLUE), (8.6, GREEN)] {
                let f = round_rect(x, 2.0, 6.4, 12.0, 1.0);
                v.push(Fill(vec![f.clone()], rgb(PAPER)));
                v.push(Line(f, 0.9, rgb(c)));
                for (y, col) in [(4.8, LINES), (7.4, if x < 5.0 { RED } else { LINES }), (10.0, LINES)] {
                    v.push(Line(vec![(x + 1.6, y), (x + 4.8, y)], 1.2, rgb(col)));
                }
            }
        }
        Art::Sync => {
            v.append(&mut shapes(Art::Folder, dark));
            v.push(Cut(circle((10.8, 10.4), 5.2)));
            let arc = |a: i32| (0..=14).map(|i| ((a + i * 10) as f32).to_radians().sin_cos()).map(|(s, c)| (10.8 + 3.2 * c, 10.4 + 3.2 * s)).collect::<Vec<P>>();
            v.push(Line(arc(190), 1.5, rgb(GREEN)));
            v.push(Line(arc(10), 1.5, rgb(GREEN)));
            v.push(Fill(vec![vec![(12.2, 9.0), (15.6, 9.2), (14.4, 6.2)]], rgb(GREEN)));
            v.push(Fill(vec![vec![(9.4, 11.8), (6.0, 11.6), (7.2, 14.6)]], rgb(GREEN)));
        }
        Art::Speaker => {
            v.push(Fill(path("M1.2 5.6L4 5.6L8 2.2L8 13.8L4 10.4L1.2 10.4Z"), rgb(0x64748b)));
            v.push(Line(path("M10 5.6C11.2 7 11.2 9 10 10.4").remove(0), 1.5, rgb(BLUE)));
            v.push(Line(path("M12 3.4C14.6 6 14.6 10 12 12.6").remove(0), 1.5, rgb(BLUE)));
        }
        Art::Flag => {
            v.push(Line(vec![(3.4, 1.8), (3.4, 14.4)], 1.6, steel));
            v.push(Fill(path("M4.2 2C7 .8 9 3.6 13.8 2.2L12 5.8L13.8 9.4C9 10.8 7 8 4.2 9.2Z"), rgb(RED)));
        }
        Art::Link => {
            v.push(Line(round_rect(1.4, 5.4, 8.0, 5.2, 2.6), 1.8, rgb(DBLUE)));
            v.push(Cut(round_rect(5.8, 4.2, 10.0, 7.6, 3.8)));
            v.push(Line(round_rect(6.6, 5.4, 8.0, 5.2, 2.6), 1.8, rgb(BLUE)));
            v.push(Line(vec![(4.4, 10.6), (6.8, 10.6)], 1.8, rgb(DBLUE)));
        }
        Art::Speed => {
            v.push(Fill(path("M1 11.6C1 1 15 1 15 11.6C15 12.4 14.6 13 13.8 13L2.2 13C1.4 13 1 12.4 1 11.6Z"), rgb(0x64748b)));
            for (a, c) in [(200.0f32, GREEN), (235.0, GREEN), (270.0, YELLOW), (305.0, ORANGE), (340.0, RED)] {
                let (s, k) = a.to_radians().sin_cos();
                v.push(Fill(vec![circle((8.0 + 5.2 * k, 10.0 + 5.2 * s), 0.85)], rgb(c)));
            }
            v.push(Line(vec![(8.0, 10.4), (10.6, 6.8)], 1.5, Color32::WHITE));
            v.push(Fill(vec![circle((8.0, 10.4), 1.4)], Color32::WHITE));
        }
        Art::Tray => {
            v.push(Fill(vec![round_rect(1.0, 2.0, 14.0, 12.0, 1.6)], rgb(0x7fb8f5)));
            v.push(Fill(path("M1 10.6L15 10.6L15 12.4C15 13.3 14.3 14 13.4 14L2.6 14C1.7 14 1 13.3 1 12.4Z"), rgb(DARK)));
            v.push(Line(vec![(11.6, 12.3), (12.8, 12.3)], 1.2, rgb(LAMP)));
            v.push(Line(vec![(6.0, 3.8), (10.2, 7.8)], 1.5, Color32::WHITE));
            v.push(Line(vec![(10.4, 5.2), (10.4, 8.0), (7.6, 8.0)], 1.5, Color32::WHITE));
        }
        Art::Sort => {
            for (y, x) in [(3.2, 14.2), (6.4, 12.6), (9.6, 11.0), (12.8, 9.4)] {
                v.push(Line(vec![(7.4, y), (x, y)], 1.6, steel));
            }
            v.push(Line(vec![(3.6, 2.8), (3.6, 11.0)], 1.8, rgb(BLUE)));
            v.push(Fill(vec![vec![(0.8, 9.8), (6.4, 9.8), (3.6, 13.8)]], rgb(BLUE)));
        }
        Art::Font => {
            v.push(Fill(vec![round_rect(1.2, 1.2, 13.6, 13.6, 2.0)], rgb(BLUE)));
            v.push(Line(vec![(4.4, 12.0), (8.0, 3.8), (11.6, 12.0)], 1.7, Color32::WHITE));
            v.push(Line(vec![(5.8, 9.2), (10.2, 9.2)], 1.5, Color32::WHITE));
        }
        Art::Archive => {
            v.push(Fill(vec![round_rect(2.0, 5.0, 12.0, 9.6, 1.2)], rgb(0xb9793f)));
            v.push(Fill(vec![round_rect(1.0, 1.8, 14.0, 4.0, 1.0)], rgb(0xd29a5c)));
            v.push(Fill(vec![round_rect(5.8, 7.6, 4.4, 2.0, 0.8)], rgb(PAPER)));
        }
        Art::Swap => {
            v.push(Fill(vec![round_rect(0.9, 2.0, 6.0, 12.0, 1.1)], rgb(0x8cb9ec)));
            v.push(Fill(vec![round_rect(9.1, 2.0, 6.0, 12.0, 1.1)], rgb(0x86d29b)));
            v.push(Cut(round_rect(2.6, 3.6, 10.8, 8.8, 1.5)));
            v.push(Line(vec![(4.0, 5.8), (10.4, 5.8)], 1.6, rgb(DBLUE)));
            v.push(Fill(vec![vec![(9.6, 3.4), (13.0, 5.8), (9.6, 8.2)]], rgb(DBLUE)));
            v.push(Line(vec![(12.0, 10.4), (5.6, 10.4)], 1.6, rgb(GREEN)));
            v.push(Fill(vec![vec![(6.4, 8.0), (3.0, 10.4), (6.4, 12.8)]], rgb(GREEN)));
        }
        Art::Panes => {
            window(&mut v, rgb(BLUE));
            v.push(Line(vec![(8.0, 5.8), (8.0, 13.8)], 1.0, rgb(BORDER)));
            for x in [3.0, 9.8] {
                for y in [8.0, 10.6] {
                    v.push(Line(vec![(x, y), (x + 3.2, y)], 1.1, rgb(LINES)));
                }
            }
        }
        Art::Single => {
            window(&mut v, rgb(GREEN));
            for (y, x) in [(8.0, 12.6), (10.6, 9.8)] {
                v.push(Line(vec![(3.4, y), (x, y)], 1.1, rgb(LINES)));
            }
        }
        Art::Sun => {
            for i in 0..8 {
                let (s, c) = (i as f32 * 45.0).to_radians().sin_cos();
                v.push(Line(vec![(8.0 + 5.4 * c, 8.0 + 5.4 * s), (8.0 + 6.8 * c, 8.0 + 6.8 * s)], 1.5, rgb(0xf0a51e)));
            }
            v.push(Fill(vec![circle((8.0, 8.0), 3.7)], rgb(YELLOW)));
        }
        Art::Moon => {
            v.push(Fill(vec![circle((7.4, 8.4), 6.2)], rgb(if dark { 0x9db4f2 } else { 0x5b6fc4 })));
            v.push(Cut(circle((10.6, 6.0), 5.2)));
        }
        Art::Pulse => {
            v.push(Fill(path("M8 14.4C2.6 10.6 1 8 1 5.4C1 1.4 6 .6 8 3.8C10 .6 15 1.4 15 5.4C15 8 13.4 10.6 8 14.4Z"), rgb(RED)));
            v.push(Line(vec![(2.4, 7.8), (5.4, 7.8), (6.8, 5.2), (9.0, 10.4), (10.4, 7.8), (13.6, 7.8)], 1.2, Color32::WHITE));
        }
        Art::Power => {
            let arc = (0..=28).map(|i| (-60.0 + i as f32 * 300.0 / 28.0).to_radians().sin_cos()).map(|(s, c)| (8.0 + 5.4 * c, 8.6 + 5.4 * s)).collect();
            v.push(Line(arc, 2.0, rgb(RED)));
            v.push(Line(vec![(8.0, 1.8), (8.0, 7.6)], 2.0, rgb(RED)));
        }
    }
    v
}

/// Liegt `p` in der Fläche (Windungszahl ungleich 0)?
fn inside(rings: &[Vec<P>], p: P) -> bool {
    let mut w = 0;
    for r in rings {
        for (a, b) in r.iter().zip(r.iter().skip(1).chain(r.first())) {
            let side = (b.0 - a.0) * (p.1 - a.1) - (p.0 - a.0) * (b.1 - a.1);
            if a.1 <= p.1 && b.1 > p.1 && side > 0.0 {
                w += 1;
            } else if a.1 > p.1 && b.1 <= p.1 && side < 0.0 {
                w -= 1;
            }
        }
    }
    w != 0
}

/// Quadrat des Abstands von `p` zum Linienzug.
fn dist2(line: &[P], p: P) -> f32 {
    line.windows(2).fold(f32::MAX, |best, s| {
        let (a, b) = (s[0], s[1]);
        let d = (b.0 - a.0, b.1 - a.1);
        let t = (((p.0 - a.0) * d.0 + (p.1 - a.1) * d.1) / (d.0 * d.0 + d.1 * d.1).max(1e-9)).clamp(0.0, 1.0);
        let (x, y) = (p.0 - a.0 - t * d.0, p.1 - a.1 - t * d.1);
        best.min(x * x + y * y)
    })
}

/// Symbol in `n` x `n` Pixeln.
fn render(g: Art, n: usize, dark: bool) -> ColorImage {
    let shapes = shapes(g, dark);
    let mut pixels = Vec::with_capacity(n * n);
    let step = 16.0 / (n * SUB) as f32;
    for i in 0..n * n {
        let (x, y) = (i % n, i / n);
        let mut sum = [0u32; 4];
        for s in 0..SUB * SUB {
            let p = (((x * SUB + s % SUB) as f32 + 0.5) * step, ((y * SUB + s / SUB) as f32 + 0.5) * step);
            // Alles ist deckend: die oberste getroffene Fläche zählt
            let hit = shapes.iter().rev().find_map(|sh| match sh {
                Shape::Fill(r, c) => inside(r, p).then_some(Some(*c)),
                Shape::Line(l, w, c) => (dist2(l, p) <= w * w / 4.0).then_some(Some(*c)),
                Shape::Cut(r) => inside(std::slice::from_ref(r), p).then_some(None),
            });
            if let Some(Some(c)) = hit {
                for (s, v) in sum.iter_mut().zip(c.to_array()) {
                    *s += v as u32;
                }
            }
        }
        let k = (SUB * SUB) as u32;
        let [r, g, b, a] = sum.map(|v| ((v + k / 2) / k) as u8);
        pixels.push(Color32::from_rgba_premultiplied(r, g, b, a));
    }
    ColorImage::new([n, n], pixels)
}

type Cache = Arc<Mutex<HashMap<(Art, usize, bool), TextureHandle>>>;

/// Zeichnet `g` mittig in `r`, auf ganzen Pixeln. `dark` meint den Grund darunter, gesperrt
/// (`enabled == false`) steht es blass da.
pub fn paint_art(p: &Painter, r: Rect, g: Art, dark: bool, enabled: bool) {
    let ctx = p.ctx();
    let ppp = ctx.pixels_per_point();
    let n = ((r.width().min(r.height()) * ppp).round() as usize).clamp(1, 512);
    let cache: Cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(egui::Id::unique("frameject_art")).clone());
    let id = {
        let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
        c.entry((g, n, dark)).or_insert_with(|| ctx.load_texture(format!("art-{g:?}-{n}"), render(g, n, dark), egui::TextureOptions::NEAREST)).id()
    };
    let side = n as f32 / ppp;
    let at = r.center() - egui::Vec2::splat(side / 2.0);
    let at = egui::pos2((at.x * ppp).round() / ppp, (at.y * ppp).round() / ppp);
    let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    p.image(id, Rect::from_min_size(at, egui::Vec2::splat(side)), uv, if enabled { Color32::WHITE } else { Color32::WHITE.gamma_multiply(0.35) });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_reads_absolute_and_relative() {
        let p = path("M1 2L3 -.5Z M0 0c0 0 1 1 2 2 .5 .5 1 1 1 1Z");
        assert_eq!(p[0], [(1.0, 2.0), (3.0, -0.5)]);
        let last = *p[1].last().unwrap();
        assert!((last.0 - 3.0).abs() < 1e-4 && (last.1 - 3.0).abs() < 1e-4, "{last:?}");
        assert_eq!(path(LAND).len(), 3, "drei Landflächen");
    }

    /// Alle Symbole füllen ihr Feld, ohne über den Rand zu laufen, und keins gleicht einem anderen.
    #[test]
    fn all_icons_render_and_differ() {
        let mut seen: Vec<(Art, ColorImage)> = Vec::new();
        for g in ALL {
            for n in [16usize, 18, 27] {
                let img = render(*g, n, false);
                let full = img.pixels().iter().filter(|c| c.a() == 255).count();
                assert!(full > n * n / 12, "{g:?} {n}: {full}");
                assert_eq!(img.pixels()[0].a(), 0, "{g:?} {n}: Ecke frei");
                if n == 16 {
                    if let Some((o, _)) = seen.iter().find(|(_, i)| i.pixels() == img.pixels()) {
                        panic!("{g:?} sieht aus wie {o:?}");
                    }
                    seen.push((*g, img));
                }
            }
        }
    }

    /// Alle Symbole als rohe RGBA-Bytes zum Ansehen: je Symbol 48x48, erst hell, dann dunkel.
    #[test]
    #[ignore = "schreibt eine Datei nach FRAMEJECT_SHEET"]
    fn icon_sheet() {
        let out = std::env::var("FRAMEJECT_SHEET").expect("FRAMEJECT_SHEET");
        let mut raw = Vec::new();
        for dark in [false, true] {
            for g in ALL {
                raw.extend(render(*g, 48, dark).pixels().iter().flat_map(|c| c.to_array()));
            }
        }
        std::fs::write(&out, raw).unwrap();
        std::fs::write(format!("{out}.txt"), ALL.iter().map(|g| format!("{g:?}\n")).collect::<String>()).unwrap();
    }
}
