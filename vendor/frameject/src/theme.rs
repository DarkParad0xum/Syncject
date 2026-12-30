//! Farben des Programms: hell, dunkel oder wie Windows, in einem der Themes aus [`crate::look`] oder im
//! klassischen Aussehen. Ein Programm mit eigenem klassischem Aussehen baut sich seine [`Palette`] selbst
//! und gibt sie an [`apply`].
//!
//! Gespeichert wird hier nichts: [`Choice`] ist, was das Programm in seinen Einstellungen ablegt.

use crate::look::{self, contrast};
use egui::{Color32, CornerRadius, Stroke, Visuals};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeMode {
    Light,
    Dark,
    System,
}

impl ThemeMode {
    /// Unbekanntes ist hell.
    pub fn from_setting(s: &str) -> Self {
        match s {
            "Dark" => ThemeMode::Dark,
            "System" => ThemeMode::System,
            _ => ThemeMode::Light,
        }
    }
    pub fn setting(self) -> &'static str {
        match self {
            ThemeMode::Light => "Light",
            ThemeMode::Dark => "Dark",
            ThemeMode::System => "System",
        }
    }
    /// Die gewünschte Fassung, dunkel oder hell. Bei `System` steht sie in der Registry.
    pub fn wants_dark(self) -> bool {
        match self {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::System => system_prefers_dark(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color32,
    pub panel: Color32,
    pub menubar: Color32,
    pub toolbar: Color32,
    pub dock_header: Color32,
    pub dock_header_active: Color32,
    pub tree_bg: Color32,
    pub text: Color32,
    pub text_weak: Color32,
    pub border: Color32,
    pub select: Color32,
    pub select_text: Color32,
    pub select_weak: Color32,
    pub tab_active: Color32,
    pub tab_inactive: Color32,
    pub grid_header: Color32,
    pub grid_bg: Color32,
    pub grid_line: Color32,
    pub link: Color32,
    pub label_blue: Color32,
    pub danger: Color32,
    pub warn: Color32,
    pub ok: Color32,
    pub status: Color32,
    pub input_bg: Color32,
    pub title_bar: Color32,
    /// Haken, Fortschritt, Kante des Felds mit Fokus
    pub accent: Color32,
    /// Linien im Baum
    pub tree_line: Color32,
    /// Leiste hinter den Reitern und Kopf der Dialoge
    pub strip: Color32,
    /// Das gewählte Theme, `None` ist das klassische Aussehen
    pub look: Option<&'static look::Theme>,
    /// Leisten mit sanftem Verlauf statt einfarbig, siehe [`bar`]
    pub gloss: bool,
}

pub const LIGHT: Palette = Palette {
    dark: false,
    bg: Color32::from_rgb(0xf0, 0xf0, 0xf0),
    panel: Color32::from_rgb(0xf0, 0xf0, 0xf0),
    menubar: Color32::from_rgb(0xf3, 0xf3, 0xf3),
    toolbar: Color32::from_rgb(0xf8, 0xf8, 0xf8),
    dock_header: Color32::from_rgb(0xca, 0xd7, 0xe5),
    dock_header_active: Color32::from_rgb(0xa1, 0xbb, 0xd7),
    tree_bg: Color32::WHITE,
    text: Color32::from_rgb(0x1a, 0x1a, 0x1a),
    text_weak: Color32::from_rgb(0x6a, 0x6a, 0x6a),
    border: Color32::from_rgb(0x86, 0x86, 0x86),
    select: Color32::from_rgb(0x00, 0x78, 0xd7),
    select_text: Color32::WHITE,
    select_weak: Color32::from_rgb(0x9f, 0xcb, 0xf0),
    tab_active: Color32::WHITE,
    tab_inactive: Color32::from_rgb(0xe3, 0xe3, 0xe3),
    grid_header: Color32::from_rgb(0xf0, 0xf0, 0xf0),
    grid_bg: Color32::from_rgb(0xfc, 0xfc, 0xfc),
    grid_line: Color32::from_rgb(0xd8, 0xd8, 0xd8),
    link: Color32::from_rgb(0x00, 0x66, 0xcc),
    label_blue: Color32::from_rgb(0x1e, 0x50, 0xa0),
    danger: Color32::from_rgb(0xd0, 0x10, 0x10),
    warn: Color32::from_rgb(0xa3, 0x4a, 0x04),
    ok: Color32::from_rgb(0x1b, 0x7a, 0x37),
    status: Color32::from_rgb(0xf0, 0xf0, 0xf0),
    input_bg: Color32::WHITE,
    title_bar: Color32::from_rgb(0x60, 0x60, 0x60),
    accent: Color32::from_rgb(0x00, 0x78, 0xd7),
    tree_line: Color32::from_gray(109),
    strip: Color32::from_rgb(0xf0, 0xf0, 0xf0),
    look: None,
    gloss: false,
};

pub const DARK: Palette = Palette {
    dark: true,
    bg: Color32::from_rgb(0x1e, 0x1f, 0x22),
    panel: Color32::from_rgb(0x25, 0x27, 0x2b),
    menubar: Color32::from_rgb(0x2b, 0x2d, 0x31),
    toolbar: Color32::from_rgb(0x2b, 0x2d, 0x31),
    dock_header: Color32::from_rgb(0x34, 0x3a, 0x44),
    dock_header_active: Color32::from_rgb(0x2f, 0x4f, 0x77),
    tree_bg: Color32::from_rgb(0x1b, 0x1c, 0x1f),
    text: Color32::from_rgb(0xe2, 0xe4, 0xe8),
    text_weak: Color32::from_rgb(0x94, 0x98, 0xa0),
    border: Color32::from_rgb(0x70, 0x75, 0x80),
    select: Color32::from_rgb(0x1f, 0x6f, 0xc5),
    select_text: Color32::WHITE,
    select_weak: Color32::from_rgb(0x2a, 0x4a, 0x70),
    tab_active: Color32::from_rgb(0x1e, 0x1f, 0x22),
    tab_inactive: Color32::from_rgb(0x30, 0x33, 0x38),
    grid_header: Color32::from_rgb(0x2b, 0x2d, 0x31),
    grid_bg: Color32::from_rgb(0x1b, 0x1c, 0x1f),
    grid_line: Color32::from_rgb(0x38, 0x3b, 0x41),
    link: Color32::from_rgb(0x5d, 0xa8, 0xff),
    label_blue: Color32::from_rgb(0x8c, 0xb8, 0xf0),
    danger: Color32::from_rgb(0xff, 0x5a, 0x5a),
    warn: Color32::from_rgb(0xe2, 0xa0, 0x3f),
    ok: Color32::from_rgb(0x5f, 0xc2, 0x7a),
    status: Color32::from_rgb(0x25, 0x27, 0x2b),
    input_bg: Color32::from_rgb(0x15, 0x16, 0x18),
    title_bar: Color32::from_rgb(0x20, 0x20, 0x20),
    accent: Color32::from_rgb(0x1f, 0x6f, 0xc5),
    tree_line: Color32::from_gray(110),
    strip: Color32::from_rgb(0x1e, 0x1f, 0x22),
    look: None,
    gloss: false,
};

impl Palette {
    /// Farben für die Bausteine aus `look`, nur mit Theme.
    pub fn tokens(&self) -> Option<&'static look::Tokens> {
        self.look.map(|t| &t.tokens)
    }

    /// Rollen des Programms aus den Farben eines Themes. Grün und Orange kennen die Themes nicht.
    pub fn from_theme(theme: &'static look::Theme) -> Palette {
        let t = &theme.tokens;
        let base = if t.dark { DARK } else { LIGHT };
        let grounds = [t.chrome, t.surface];
        Palette {
            dark: t.dark,
            bg: t.chrome,
            panel: t.chrome,
            menubar: t.chrome,
            toolbar: t.chrome,
            dock_header: t.strip,
            dock_header_active: t.strip,
            tree_bg: t.surface,
            text: t.text,
            text_weak: readable(t.weak, t.text, &grounds),
            border: t.border,
            select: t.select,
            select_text: t.text,
            select_weak: t.select_off,
            tab_active: t.chrome,
            tab_inactive: t.strip,
            grid_header: t.chrome,
            grid_bg: t.surface,
            grid_line: t.line,
            link: readable(t.link, t.text, &grounds),
            label_blue: readable(t.link, t.text, &grounds),
            danger: readable(t.danger, t.text, &grounds),
            warn: readable(base.warn, t.text, &grounds),
            ok: readable(base.ok, t.text, &grounds),
            status: t.chrome,
            input_bg: t.surface,
            title_bar: t.strip,
            accent: t.accent,
            tree_line: t.border,
            strip: t.strip,
            look: Some(theme),
            gloss: false,
        }
    }
}

/// `c`, so weit zur Textfarbe hin, bis es auf jedem Grund lesbar ist (4,5:1).
fn readable(c: Color32, text: Color32, grounds: &[Color32]) -> Color32 {
    (0..=20).map(|i| c.lerp_to_gamma(text, i as f32 / 20.0)).find(|c| grounds.iter().all(|g| contrast(*c, *g) >= 4.5)).unwrap_or(text)
}

/// Kennung des dunklen klassischen Aussehens. Hell ist "Klassisch" seit 0.8 ein Theme, [`look::CLASSIC_LIGHT`].
pub const CLASSIC: &str = "classic";
/// Die Themes ab Werk.
pub const STANDARD_LIGHT: &str = "kiesel";
pub const STANDARD_DARK: &str = "schiefer";

/// Themes bis 0.3: Kennung, was heute hell und was dunkel an ihre Stelle tritt, und ob es sie nur
/// dunkel gab. Steht noch in gespeicherten Einstellungen.
const OLD: &[(&str, &str, &str, bool)] = &[
    ("pro-medium", STANDARD_LIGHT, STANDARD_DARK, false),
    ("pro", "kiesel", "anthrazit", false),
    ("pro-light-gray", "beton", "schiefer", false),
    ("graphite", "papier", "anthrazit", false),
    ("studio", "papier", "anthrazit", false),
    ("soft", "gletscher", "lavendel", false),
    ("adwaita", "papier", "anthrazit", false),
    ("breeze", "gletscher", "tiefsee", false),
    ("coral", "koralle", "glut", false),
    ("coral-medium", "koralle", "abendrot", false),
    ("retro", "sandstein", "schiefer", false),
    ("nord", "gletscher", "fjord", true),
    ("one-dark", "gletscher", "tiefsee", true),
    ("gruvbox", "sandstein", "anthrazit", false),
    ("solarized-light", "sandstein", "schiefer", false),
    ("solarized-dark", "gletscher", "tiefsee", true),
    ("tokyo-night", "gletscher", "abendrot", false),
];

/// Helle Themes bis 0.7 und was an ihre Stelle tritt.
const GONE: &[(&str, &str)] = &[(CLASSIC, look::CLASSIC_LIGHT), ("lachs", "koralle")];

/// Die Kennung, wenn es sie in dieser Reihe gibt.
fn known(id: &str, dark: bool) -> Option<&'static str> {
    if dark && id == CLASSIC {
        return Some(CLASSIC);
    }
    if let Some(g) = GONE.iter().find(|g| !dark && g.0 == id) {
        return Some(g.1);
    }
    look::theme(id).filter(|t| t.tokens.dark == dark).map(|t| t.id)
}

/// Das klassische Aussehen in den Rollen der Themes, für Vorschau und Auswahlkarten.
pub fn classic_tokens() -> look::Tokens {
    look::Tokens {
        chrome: DARK.panel,
        strip: DARK.dock_header,
        surface: DARK.tree_bg,
        text: DARK.text,
        weak: DARK.text_weak,
        border: DARK.border,
        button_border: DARK.border,
        line: DARK.grid_line,
        select: DARK.select_weak,
        accent: DARK.accent,
        link: DARK.link,
        danger: DARK.danger,
        ..look::DARK
    }
}

/// Die Palette, mit der `apply` zuletzt lief, für alle Bausteine.
pub fn current(ctx: &egui::Context) -> Palette {
    ctx.data(|d| d.get_temp(egui::Id::unique("frameject_palette"))).unwrap_or(LIGHT)
}

/// `c` um `by` heller oder dunkler, je Kanal gleich: der Farbton bleibt.
fn shift(c: Color32, by: i32) -> Color32 {
    let f = |v: u8| (v as i32 + by).clamp(0, 255) as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

/// Verlauf einer Leiste aus ihrer Farbe: Lichtkante, oben, Mitte, unten, Schattenkante.
fn gloss_stops(c: Color32, dark: bool) -> [Color32; 5] {
    if dark {
        // Auf hellerem Grund braucht es mehr Abstand, um gleich auszusehen
        let k = 4 + c.g() as i32 / 14;
        [k * 5 / 2, k, 0, -k - 2, -3 * k].map(|by| shift(c, by))
    } else {
        [15, 1, -8, -20, -46].map(|by| shift(c, by))
    }
}

/// Grund einer waagerechten Leiste in der Farbe `fill`. Mit [`Palette::gloss`] als sanfter Verlauf mit
/// heller Kante oben und dunkler unten, sonst einfarbig.
pub fn bar(r: egui::Rect, fill: Color32, pal: &Palette) -> egui::Shape {
    bar_rounded(r, 0, fill, pal)
}

/// Wie [`bar`], oben mit runden Ecken: für den Kopf von Fenstern.
pub fn bar_rounded(r: egui::Rect, round: u8, fill: Color32, pal: &Palette) -> egui::Shape {
    use egui::{pos2, Rect, Shape};
    if !pal.gloss {
        return Shape::rect_filled(r, egui::CornerRadius { nw: round, ne: round, sw: 0, se: 0 }, fill);
    }
    let [light, top, mid, bottom, shade] = gloss_stops(fill, pal.dark);
    let mut shapes = Vec::new();
    // Ein Verlauf kann keine runden Ecken: dort Zeile für Zeile, je weiter oben, desto schmaler
    let inset = |y: f32| {
        let (n, d) = (round as f32, (round as f32 - y - 0.5).max(0.0));
        (n - (n * n - d * d).max(0.0).sqrt()).round()
    };
    let half = r.height() / 2.0;
    for i in 0..round {
        let (y, x) = (i as f32, inset(i as f32));
        let row = Rect::from_min_max(pos2(r.left() + x, r.top() + y), pos2(r.right() - x, r.top() + y + 1.0));
        shapes.push(Shape::rect_filled(row, 0.0, top.lerp_to_gamma(mid, (y / half).min(1.0))));
    }
    let start = r.top() + round as f32;
    let from = top.lerp_to_gamma(mid, (round as f32 / half).min(1.0));
    let mut m = egui::Mesh::default();
    for (i, (y, c)) in [(start, from), (r.center().y, mid), (r.bottom(), bottom)].into_iter().enumerate() {
        m.colored_vertex(pos2(r.left(), y), c);
        m.colored_vertex(pos2(r.right(), y), c);
        if i > 0 {
            let n = i as u32 * 2;
            m.add_triangle(n - 2, n - 1, n);
            m.add_triangle(n - 1, n + 1, n);
        }
    }
    let line = |y: f32, x: f32, c| Shape::rect_filled(Rect::from_min_max(pos2(r.left() + x, y), pos2(r.right() - x, y + 1.0)), 0.0, c);
    shapes.extend([Shape::mesh(m), line(r.top(), inset(0.0), light), line(r.bottom() - 1.0, 0.0, shade)]);
    Shape::Vec(shapes)
}

/// Stehen Programme in den Einstellungen von Windows auf dunkel?
#[cfg(windows)]
pub fn system_prefers_dark() -> bool {
    crate::winutil::reg_read_dword("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize", "AppsUseLightTheme") == Some(0)
}

/// Möchte der Browser dunkle Seiten? Bekannt ab dem ersten [`Choice::follow_system`].
#[cfg(not(windows))]
pub fn system_prefers_dark() -> bool {
    BROWSER_DARK.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(not(windows))]
static BROWSER_DARK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Was jemand als Aussehen gewählt hat: ein helles und ein dunkles Theme und welches davon gilt.
/// Gespeichert werden `mode`, [`Choice::look_setting`] und `gloss`, zurück geht es mit [`Choice::new`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Choice {
    pub mode: ThemeMode,
    /// Kennung des hellen Themes
    pub light: &'static str,
    /// Kennung des dunklen Themes oder [`CLASSIC`]
    pub dark: &'static str,
    /// Leisten mit sanftem Verlauf
    pub gloss: bool,
}

impl Default for Choice {
    fn default() -> Choice {
        Choice { mode: ThemeMode::Light, light: STANDARD_LIGHT, dark: STANDARD_DARK, gloss: true }
    }
}

impl Choice {
    /// Aus den Einstellungen, `look` wie von [`Choice::look_setting`].
    pub fn new(mode: ThemeMode, look: &str, gloss: bool) -> Choice {
        let mut c = Choice { mode, gloss, ..Default::default() };
        c.set_look(look);
        c
    }

    /// Beide Themes in einem Text, zum Speichern.
    pub fn look_setting(&self) -> String {
        format!("{} {}", self.light, self.dark)
    }

    /// Nimmt den Text von [`Choice::look_setting`] und die einzelnen Kennungen von früher. Unbekanntes
    /// (etwa aus einer neueren Version) ist der Standard. Ein Theme, das es nur dunkel gab, stellt
    /// `mode` auf dunkel: es war auch bei "Hell" zu sehen.
    pub fn set_look(&mut self, saved: &str) {
        let mut parts = saved.split_whitespace();
        let (light, dark) = (parts.next().unwrap_or_default(), parts.next());
        if let (Some((_, l, d, only_dark)), None) = (OLD.iter().find(|o| o.0 == light), dark) {
            (self.light, self.dark) = (l, d);
            if *only_dark {
                self.mode = ThemeMode::Dark;
            }
            return;
        }
        self.light = known(light, false).unwrap_or(STANDARD_LIGHT);
        self.dark = known(dark.unwrap_or(light), true).unwrap_or(STANDARD_DARK);
    }

    /// Kennung des Themes, das gerade gilt.
    pub fn id(&self) -> &'static str {
        if self.mode.wants_dark() { self.dark } else { self.light }
    }

    /// Ein Theme aus der Auswahl nehmen. Es gilt sofort, bei "Wie Windows" nur, wenn Windows gerade
    /// ebenso hell oder dunkel ist.
    pub fn pick(&mut self, id: &'static str, dark: bool) {
        if dark {
            self.dark = id;
        } else {
            self.light = id;
        }
        if self.mode != ThemeMode::System {
            self.mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
        }
    }

    /// Ist dieses Theme gewählt? Bei "Wie Windows" je eins in beiden Reihen.
    pub fn shows(&self, id: &str, dark: bool) -> bool {
        id == if dark { self.dark } else { self.light } && (self.mode == ThemeMode::System || self.mode.wants_dark() == dark)
    }

    /// "Wie Windows" an oder aus. Aus: es bleibt, was gerade zu sehen ist.
    pub fn toggle_system(&mut self) {
        self.mode = match (self.mode, self.mode.wants_dark()) {
            (ThemeMode::System, true) => ThemeMode::Dark,
            (ThemeMode::System, false) => ThemeMode::Light,
            _ => ThemeMode::System,
        };
    }

    pub fn palette(&self) -> Palette {
        let base = match look::theme(self.id()) {
            Some(t) => Palette::from_theme(t),
            None if self.mode.wants_dark() => DARK,
            None => LIGHT,
        };
        Palette { gloss: self.gloss, ..base }
    }

    /// Gilt ab dem nächsten Bild.
    pub fn apply(&self, ctx: &egui::Context) {
        apply(ctx, &self.palette(), self.mode);
    }

    /// Bei "Wie Windows" nachziehen, wenn Windows zwischen hell und dunkel gewechselt hat. Je Bild aus
    /// `WindowApp::logic` aufrufen; `true`: es hat sich etwas geändert.
    pub fn follow_system(&self, ctx: &egui::Context) -> bool {
        #[cfg(not(windows))]
        BROWSER_DARK.store(ctx.system_theme() == Some(egui::Theme::Dark), std::sync::atomic::Ordering::Relaxed);
        if self.mode != ThemeMode::System {
            return false;
        }
        // Winit meldet das Thema des Fensters; erst wenn es wechselt, lohnt der Blick in die Registry
        let id = egui::Id::unique("frameject_system_theme");
        let now = ctx.system_theme();
        if ctx.data(|d| d.get_temp::<Option<egui::Theme>>(id)) == Some(now) {
            return false;
        }
        ctx.data_mut(|d| d.insert_temp(id, now));
        let changed = current(ctx).dark != self.palette().dark;
        if changed {
            self.apply(ctx);
        }
        changed
    }
}

/// Textfelder wie bei egui, der Rahmen des Felds mit dem Fokus aber in der Markierungsfarbe: egui
/// nimmt die Farbe des markierten Texts, und Weiß auf Weiß ließ das Feld ohne Rahmen stehen.
struct FieldStyle;

impl egui::theme::StyleProvider<egui::widget_style::TextEditStyle> for FieldStyle {
    fn style(&mut self, args: &egui::widget_style::StyleArgs<'_>) -> egui::widget_style::TextEditStyle {
        use egui::class::HasClasses;
        let mut s: egui::widget_style::TextEditStyle = egui::theme::DefaultStyle.style(args);
        if args.state == egui::widget_style::WidgetState::Active && !args.classes.has_class(&egui::TextEdit::CLASS_READ_ONLY) {
            s.atom_layout.frame.stroke.color = args.style.visuals.widgets.hovered.bg_stroke.color;
        }
        s
    }
}

/// `mode` geht auch an das Fenster: nur ohne feste Vorgabe ("Wie Windows") meldet winit, dass Windows
/// zwischen hell und dunkel gewechselt hat.
pub fn apply(ctx: &egui::Context, p: &Palette, mode: ThemeMode) {
    ctx.replace_widget_theme::<egui::widget_style::TextEditStyle>(FieldStyle);
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("frameject_palette"), *p));
    let mut v = if p.dark { Visuals::dark() } else { Visuals::light() };
    v.panel_fill = p.panel;
    v.window_fill = p.panel;
    v.extreme_bg_color = p.input_bg;
    v.faint_bg_color = if p.dark { Color32::from_rgb(0x22, 0x24, 0x28) } else { Color32::from_rgb(0xf6, 0xf6, 0xf6) };
    v.override_text_color = Some(p.text);
    v.weak_text_color = Some(p.text_weak);
    v.error_fg_color = p.danger;
    v.warn_fg_color = p.warn;
    v.selection.bg_fill = p.select;
    v.selection.stroke = Stroke::new(1.0, p.select_text);
    v.hyperlink_color = p.link;
    v.window_corner_radius = CornerRadius::same(0);
    v.menu_corner_radius = CornerRadius::same(0);
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_shadow = egui::epaint::Shadow { offset: [2, 4], blur: 10, spread: 0, color: Color32::from_black_alpha(60) };
    v.popup_shadow = egui::epaint::Shadow { offset: [2, 3], blur: 6, spread: 0, color: Color32::from_black_alpha(50) };
    let radius = CornerRadius::same(2);
    let btn_bg = if p.dark { Color32::from_rgb(0x33, 0x36, 0x3c) } else { Color32::from_rgb(0xfd, 0xfd, 0xfd) };
    let btn_hover = if p.dark { Color32::from_rgb(0x3d, 0x45, 0x52) } else { Color32::from_rgb(0xe5, 0xf1, 0xfb) };
    v.widgets.noninteractive.bg_fill = p.panel;
    v.widgets.noninteractive.weak_bg_fill = p.panel;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, if p.dark { Color32::from_rgb(0x44, 0x48, 0x50) } else { Color32::from_rgb(0xdc, 0xdc, 0xdc) });
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.noninteractive.corner_radius = radius;
    v.widgets.inactive.bg_fill = btn_bg;
    v.widgets.inactive.weak_bg_fill = btn_bg;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.inactive.corner_radius = radius;
    v.widgets.hovered.bg_fill = btn_hover;
    v.widgets.hovered.weak_bg_fill = btn_hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.hovered.corner_radius = radius;
    v.widgets.active.bg_fill = if p.dark { Color32::from_rgb(0x2a, 0x4a, 0x70) } else { Color32::from_rgb(0xcc, 0xe4, 0xf7) };
    v.widgets.active.weak_bg_fill = v.widgets.active.bg_fill;
    v.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
    v.widgets.active.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.active.corner_radius = radius;
    v.widgets.open = v.widgets.active;
    if let Some(t) = p.tokens() {
        let mut style = egui::Style::default();
        look::apply(&mut style, t);
        v = style.visuals;
        v.override_text_color = Some(p.text);
        v.weak_text_color = Some(p.text_weak);
        v.error_fg_color = p.danger;
        v.warn_fg_color = p.warn;
        v.hyperlink_color = p.link;
        // Schrift in markierten Zeilen und Listeneinträgen, bei den Themes sonst die Akzentfarbe
        v.selection.stroke.color = p.select_text;
        v.widgets.hovered.bg_stroke.color = p.accent;
        v.widgets.active.bg_stroke.color = p.accent;
    }
    ctx.set_theme(match mode {
        ThemeMode::System => egui::ThemePreference::System,
        _ if p.dark => egui::ThemePreference::Dark,
        _ => egui::ThemePreference::Light,
    });
    // Beide Stile von egui bekommen die Palette: welchen es bei "Wie Windows" gerade nimmt, richtet
    // sich nach der Meldung des Fensters
    ctx.all_styles_mut(|s| {
        s.visuals = v.clone();
        s.spacing.item_spacing = egui::vec2(6.0, 4.0);
        s.spacing.button_padding = egui::vec2(6.0, 2.0);
        s.spacing.interact_size.y = 20.0;
        s.spacing.menu_margin = egui::Margin::same(2);
        s.spacing.window_margin = egui::Margin::same(8);
        use egui::{FontFamily, FontId, TextStyle};
        s.text_styles.insert(TextStyle::Body, FontId::new(12.5, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Button, FontId::new(12.5, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Small, FontId::new(10.5, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Heading, FontId::new(16.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Monospace, FontId::new(12.0, FontFamily::Monospace));
    });
}

/// Fette Schrift des Programms.
pub fn bold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("bold".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_palettes() -> Vec<Palette> {
        [LIGHT, DARK].into_iter().chain(look::THEMES.iter().map(Palette::from_theme)).collect()
    }

    #[test]
    fn choice_round_trip() {
        let c = Choice { mode: ThemeMode::System, light: "beton", dark: CLASSIC, gloss: false };
        assert_eq!(Choice::new(c.mode, &c.look_setting(), c.gloss), c);
        for t in look::THEMES {
            let mut c = Choice::default();
            c.pick(t.id, t.tokens.dark);
            assert_eq!((c.id(), c.palette().dark), (t.id, t.tokens.dark));
            assert_eq!(Choice::new(c.mode, &c.look_setting(), true), c);
        }
    }

    /// Einstellungen von früher und aus neueren Versionen.
    #[test]
    fn old_and_unknown_settings() {
        for (id, light, dark, only_dark) in OLD {
            assert!(known(light, false).is_some() && known(dark, true).is_some(), "{id}");
            assert!(look::theme(id).is_none(), "{id} gibt es wieder");
            let c = Choice::new(ThemeMode::Light, id, true);
            assert_eq!((c.light, c.dark, c.mode == ThemeMode::Dark), (*light, *dark, *only_dark), "{id}");
        }
        let looks = |s: &str| {
            let c = Choice::new(ThemeMode::Light, s, true);
            assert_eq!(c.mode, ThemeMode::Light);
            (c.light, c.dark)
        };
        assert_eq!(looks(CLASSIC), (look::CLASSIC_LIGHT, CLASSIC));
        assert_eq!(looks("classic glut"), (look::CLASSIC_LIGHT, "glut"));
        assert_eq!(looks("lachs classic"), ("koralle", CLASSIC));
        assert_eq!(looks("papier mitternacht"), ("papier", STANDARD_DARK));
        // Vertauscht: ein dunkles Theme gilt nie als helles
        for s in ["", "gibt-es-nicht", "schiefer kiesel"] {
            assert_eq!(looks(s), (STANDARD_LIGHT, STANDARD_DARK), "{s}");
        }
    }

    /// "Wie Windows" bleibt beim Auswählen an, sonst entscheidet das gewählte Theme.
    #[test]
    fn pick_sets_mode() {
        let mut c = Choice::default();
        c.pick("glut", true);
        assert_eq!(c, Choice { mode: ThemeMode::Dark, dark: "glut", ..Default::default() });
        c.mode = ThemeMode::System;
        c.pick("koralle", false);
        assert_eq!(c, Choice { mode: ThemeMode::System, light: "koralle", dark: "glut", gloss: true });
    }

    /// Text ist auf jeder Fläche lesbar (4,5:1), Rahmen von Knöpfen und Kästchen sind erkennbar (3:1).
    #[test]
    fn colors_have_contrast() {
        let mut bad = Vec::new();
        for p in all_palettes() {
            let look = p.look.map_or("klassisch", |t| t.id);
            let mut check = |what: &str, ground: &str, a, b, min: f32| {
                let k = contrast(a, b);
                if k < min {
                    bad.push(format!("{look} dark={} {what} auf {ground}: {k:.2}", p.dark));
                }
            };
            for (ground, bg) in [("bg", p.bg), ("panel", p.panel), ("grid_bg", p.grid_bg), ("input_bg", p.input_bg), ("toolbar", p.toolbar), ("strip", p.strip)] {
                for (name, c) in [("text", p.text), ("text_weak", p.text_weak), ("link", p.link), ("label_blue", p.label_blue), ("danger", p.danger), ("warn", p.warn), ("ok", p.ok)] {
                    // Auf der Leiste stehen nur Titel
                    if ground != "strip" || name == "text" {
                        check(name, ground, c, bg, 4.5);
                    }
                }
            }
            // Weiß auf dem Blau von Windows (klassisch) hat 4,497
            check("select_text", "select", p.select_text, p.select, 4.49);
            check("text", "select_weak", p.text, p.select_weak, 4.5);
            // Rahmen sind bei den Themes bewusst feiner, dort trägt die Fläche den Unterschied
            for (ground, bg) in [("bg", p.bg), ("panel", p.panel), ("input_bg", p.input_bg)].into_iter().filter(|_| p.look.is_none()) {
                check("border", ground, p.border, bg, 3.0);
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    /// Auch auf dem Verlauf bleibt die Schrift lesbar, und er läuft von hell nach dunkel.
    #[test]
    fn gloss_keeps_text_readable() {
        for p in all_palettes() {
            for fill in [p.menubar, p.toolbar, p.strip, p.status] {
                let stops = gloss_stops(fill, p.dark);
                for c in &stops[1..4] {
                    let k = contrast(p.text, *c);
                    assert!(k >= 4.5, "{:?} dark={}: {k:.2}", p.look.map(|l| l.id), p.dark);
                }
                let sum = |c: Color32| c.r() as u32 + c.g() as u32 + c.b() as u32;
                assert!(stops.windows(2).all(|w| sum(w[0]) >= sum(w[1])));
            }
        }
    }

    /// Das Feld, in dem man tippt, hat einen sichtbaren Rahmen.
    #[test]
    fn focused_field_has_border() {
        for p in all_palettes() {
            let ctx = egui::Context::default();
            apply(&ctx, &p, if p.dark { ThemeMode::Dark } else { ThemeMode::Light });
            let sel = ctx.global_style().visuals.selection;
            assert!(contrast(sel.stroke.color, sel.bg_fill) >= 4.49, "Schrift auf Auswahl: {:?}", p.look.map(|l| l.id));
            let mut text = String::new();
            let mut frame = || {
                ctx.run_ui(Default::default(), |ui| {
                    ui.add(egui::TextEdit::singleline(&mut text)).request_focus();
                })
            };
            frame().textures_delta.clear();
            let mut out = frame();
            out.textures_delta.clear();
            let seen = out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.fill == p.input_bg && r.stroke.width > 0.0 && r.stroke.color == p.accent));
            assert!(seen, "dark={}", p.dark);
        }
    }

    /// "Wie Windows" legt das Fenster nicht fest: sonst käme der Wechsel in Windows nie an. Beide Stile
    /// von egui tragen die Palette.
    #[test]
    fn system_mode_leaves_window_open() {
        use egui::{SystemTheme, ViewportCommand};
        for (mode, want) in [(ThemeMode::System, SystemTheme::SystemDefault), (ThemeMode::Light, SystemTheme::Light), (ThemeMode::Dark, SystemTheme::Dark)] {
            let ctx = egui::Context::default();
            apply(&ctx, &if mode == ThemeMode::Light { LIGHT } else { DARK }, mode);
            let mut out = ctx.run_ui(Default::default(), |_| {});
            out.textures_delta.clear();
            let sent: Vec<_> = out.viewport_output.values().flat_map(|v| &v.commands).filter_map(|c| match c {
                ViewportCommand::SetTheme(t) => Some(*t),
                _ => None,
            }).collect();
            assert_eq!(sent, [want], "{mode:?}");
            for theme in [egui::Theme::Light, egui::Theme::Dark] {
                assert_eq!(ctx.style_of(theme).visuals.panel_fill, ctx.style_of(egui::Theme::Dark).visuals.panel_fill);
                assert!(ctx.style_of(theme).visuals.override_text_color.is_some());
            }
        }
    }
}
