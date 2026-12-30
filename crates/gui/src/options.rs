//! rclone-Optionen im Formular: Werte, Prüfung und die Tabelle mit Suche. Genutzt von "Alle Optionen"
//! eines Jobs und von den Feldern eines Remotes.

use std::collections::{BTreeMap, BTreeSet};

use egui::{vec2, Align2, Sense, Stroke, TextEdit, Ui};
use syncject_app::i18n::{t, tf};
use frameject::look::Art;
use frameject::{theme, ui};
use syncject_core::meta::{OptionDef, OptionKind};
use syncject_core::model::FlagValue;

use crate::grid;

/// Wert im Formular. Listen stehen als Text, ein Eintrag je Zeile.
#[derive(Clone, PartialEq, Debug)]
pub enum Val {
    Bool(bool),
    Text(String),
}

/// Gespeicherte Werte und was daran geändert wurde. Unberührtes bleibt, wie es war, auch wenn rclone
/// die Option nicht (mehr) kennt; sonst verfiele beim Speichern eine Freigabe ohne Grund.
#[derive(Clone, Default)]
pub struct Opts {
    pub orig: BTreeMap<String, FlagValue>,
    edits: BTreeMap<String, Val>,
    /// Geheime Optionen: `Some("")` löscht, sonst neu
    pub secrets: BTreeMap<String, Option<String>>,
    /// Geheimnisse, die schon gespeichert sind
    pub stored: Vec<String>,
}

/// Vorgabe zum Anzeigen; Listen kommen von rclone als "[]".
pub fn default_text(o: &OptionDef) -> &str {
    if o.kind == OptionKind::List && o.default == "[]" { "" } else { &o.default }
}

pub fn lines(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn number(s: &str) -> bool {
    let s = s.strip_prefix('-').unwrap_or(s);
    match s.split_once('.') {
        Some((a, b)) => digits(a) && digits(b),
        None => digits(s),
    }
}

/// "10M", "1.5G", "off"
fn size(s: &str) -> bool {
    let s = s.to_ascii_uppercase();
    let s = s.strip_suffix('B').unwrap_or(&s);
    let s = s.strip_suffix('I').unwrap_or(s);
    let s = s.strip_suffix(['K', 'M', 'G', 'T', 'P']).unwrap_or(s);
    !s.starts_with('-') && number(s)
}

/// "30s", "1h30m", "off"
pub fn duration(s: &str) -> bool {
    let mut rest = s;
    while !rest.is_empty() {
        let n = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
        if !number(&rest[..n]) || rest.starts_with('-') {
            return false;
        }
        rest = &rest[n..];
        let Some(unit) = ["ms", "s", "m", "h", "d"].iter().find(|u| rest.starts_with(**u)) else { return false };
        rest = &rest[unit.len()..];
    }
    !s.is_empty()
}

/// Was an einem Wert nicht stimmt. Leer ist immer richtig, dann gilt die Vorgabe.
pub fn check(kind: OptionKind, value: &str) -> Option<&'static str> {
    let s = value.trim();
    if s.is_empty() || (s == "off" && matches!(kind, OptionKind::Size | OptionKind::Duration)) {
        return None;
    }
    match kind {
        OptionKind::Size if !size(s) => Some(t("Keine gültige Größe, zum Beispiel 10M oder 1.5G.", "Not a valid size, for example 10M or 1.5G.")),
        OptionKind::Duration if !duration(s) => Some(t("Keine gültige Dauer, zum Beispiel 30s, 5m oder 1h30m.", "Not a valid duration, for example 30s, 5m or 1h30m.")),
        OptionKind::Int if !digits(s.strip_prefix('-').unwrap_or(s)) => Some(t("Bitte eine ganze Zahl.", "Please enter a whole number.")),
        OptionKind::Float if !number(s) => Some(t("Bitte eine Zahl.", "Please enter a number.")),
        _ => None,
    }
}

impl Opts {
    pub fn new(orig: BTreeMap<String, FlagValue>, stored: Vec<String>) -> Opts {
        Opts { orig, stored, ..Default::default() }
    }

    /// Aus den Feldern eines Remotes, dort ist alles Text.
    pub fn from_fields(fields: &BTreeMap<String, String>, stored: Vec<String>) -> Opts {
        Opts::new(fields.iter().map(|(k, v)| (k.clone(), FlagValue::Text(v.clone()))).collect(), stored)
    }

    pub fn get(&self, d: &OptionDef) -> Val {
        if let Some(v) = self.edits.get(&d.name) {
            return v.clone();
        }
        let list = d.kind == OptionKind::List;
        match (self.orig.get(&d.name), d.kind) {
            (None, OptionKind::Bool) => Val::Bool(d.default == "true"),
            (None, _) => Val::Text(String::new()),
            (Some(FlagValue::Bool(b)), OptionKind::Bool) => Val::Bool(*b),
            (Some(FlagValue::Bool(b)), _) => Val::Text(b.to_string()),
            (Some(FlagValue::Text(s)), OptionKind::Bool) => Val::Bool(s == "true"),
            (Some(FlagValue::Text(s)), _) if list => Val::Text(s.split(',').map(str::trim).collect::<Vec<_>>().join("\n")),
            (Some(FlagValue::Text(s)), _) => Val::Text(s.clone()),
            (Some(FlagValue::List(l)), _) => Val::Text(l.join(if list { "\n" } else { "," })),
        }
    }

    pub fn set(&mut self, name: &str, value: Val) {
        self.edits.insert(name.into(), value);
    }

    /// Text eines Feldes ohne Beschreibung (Host, Benutzer ...).
    pub fn text(&self, name: &str) -> String {
        match (self.edits.get(name), self.orig.get(name)) {
            (Some(Val::Text(s)), _) => s.clone(),
            (Some(Val::Bool(b)), _) => b.to_string(),
            (None, Some(FlagValue::Text(s))) => s.clone(),
            _ => String::new(),
        }
    }

    pub fn remove(&mut self, name: &str) {
        self.orig.remove(name);
        self.edits.remove(name);
    }

    /// Weicht die Option von der Vorgabe ab?
    pub fn is_set(&self, d: &OptionDef) -> bool {
        if d.secret {
            return match self.secrets.get(&d.name) {
                Some(Some(v)) => !v.is_empty(),
                _ => self.stored.contains(&d.name),
            };
        }
        match self.get(d) {
            Val::Bool(b) => b != (d.default == "true"),
            Val::Text(s) => !s.trim().is_empty() && s.trim() != default_text(d),
        }
    }

    pub fn error(&self, d: &OptionDef) -> Option<&'static str> {
        match self.get(d) {
            Val::Text(s) if !d.secret => check(d.kind, &s),
            _ => None,
        }
    }

    /// Zum Speichern: Unberührtes wie gehabt, Geändertes nur, wenn es von der Vorgabe abweicht.
    pub fn flags(&self, defs: &[OptionDef]) -> BTreeMap<String, FlagValue> {
        let mut out = self.orig.clone();
        for (name, v) in &self.edits {
            let d = defs.iter().find(|d| &d.name == name);
            let value = match v {
                Val::Bool(b) => (d.is_none_or(|d| *b != (d.default == "true"))).then_some(FlagValue::Bool(*b)),
                Val::Text(s) if d.is_some_and(|d| d.kind == OptionKind::List) => {
                    let l = lines(s);
                    (!l.is_empty()).then_some(FlagValue::List(l))
                }
                Val::Text(s) => {
                    let s = s.trim();
                    (!s.is_empty() && d.is_none_or(|d| s != default_text(d))).then(|| FlagValue::Text(s.into()))
                }
            };
            match value {
                Some(v) => out.insert(name.clone(), v),
                None => out.remove(name),
            };
        }
        out
    }

    /// Dasselbe als Felder eines Remotes.
    pub fn fields(&self, defs: &[OptionDef]) -> BTreeMap<String, String> {
        self.flags(defs)
            .into_iter()
            .map(|(k, v)| {
                let v = match v {
                    FlagValue::Bool(b) => b.to_string(),
                    FlagValue::Text(s) => s,
                    FlagValue::List(l) => l.join(","),
                };
                (k, v)
            })
            .collect()
    }
}

/// Geheimes Feld: gespeichert, neu oder zum Löschen vorgemerkt.
pub fn secret(ui: &mut Ui, name: &str, width: f32, opts: &mut Opts) {
    let stored = opts.stored.iter().any(|s| s == name);
    let value = opts.secrets.entry(name.into()).or_default();
    ui.horizontal(|ui| {
        if value.as_deref() == Some("") {
            ui.label(egui::RichText::new(t("Wird beim Speichern gelöscht.", "Will be deleted on save.")).weak());
            if ui.link(t("Doch behalten", "Keep it")).clicked() {
                *value = None;
            }
            return;
        }
        let mut text = value.clone().unwrap_or_default();
        let hint = stored.then(|| t("gespeichert", "stored"));
        ui.push_id(name, |ui| ui::password_edit(ui, &mut text, width, true, hint));
        *value = (!text.is_empty()).then_some(text);
        if stored && value.is_none() {
            let r = ui::tool_button(ui, Art::Trash, "", false).on_hover_text(t("Gespeicherten Wert löschen", "Delete the stored value"));
            if r.clicked() {
                *value = Some(String::new());
            }
        }
    });
}

/// Eingabe für eine Option, passend zu ihrer Art.
pub fn field(ui: &mut Ui, d: &OptionDef, width: f32, opts: &mut Opts) {
    if d.secret {
        return secret(ui, &d.name, width - 24.0, opts);
    }
    let before = opts.get(d);
    let mut v = before.clone();
    match (&mut v, d.kind) {
        (Val::Bool(b), _) => {
            ui.checkbox(b, if *b { t("an", "on") } else { t("aus", "off") });
        }
        (Val::Text(s), OptionKind::Choice | OptionKind::Tristate) => {
            let default = default_text(d);
            let mut all = vec![(String::new(), if default.is_empty() { t("Vorgabe", "Default").into() } else { tf("Vorgabe: {}", "Default: {}", &[default]) })];
            match d.kind {
                OptionKind::Tristate => all.extend(["true", "false"].map(|x| (x.to_string(), x.to_string()))),
                _ => all.extend(d.choices.iter().filter(|c| !c.value.is_empty()).map(|c| (c.value.clone(), c.value.clone()))),
            }
            if !all.iter().any(|(k, _)| k == s) {
                all.push((s.clone(), s.clone()));
            }
            ui::combo(ui, ("wahl", &d.name), width, s, &all);
        }
        (Val::Text(s), OptionKind::List) => {
            let rows = s.lines().count().clamp(1, 6) + usize::from(s.ends_with('\n'));
            ui.add(TextEdit::multiline(s).desired_width(width).desired_rows(rows).hint_text(t("eins je Zeile", "one per line")));
        }
        (Val::Text(s), _) => {
            ui.horizontal(|ui| {
                let w = if d.choices.is_empty() { width } else { width - 26.0 };
                let bad = check(d.kind, s);
                let mut edit = TextEdit::singleline(s).desired_width(w).hint_text(default_text(d));
                if bad.is_some() {
                    edit = edit.text_color(theme::current(ui.ctx()).danger);
                }
                let r = ui.add(edit);
                if let Some(b) = bad {
                    r.on_hover_text(b);
                }
                if !d.choices.is_empty() {
                    ui.menu_button("...", |ui| {
                        egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                            for c in &d.choices {
                                let text = if c.help.is_empty() || c.help == c.value { c.value.clone() } else { format!("{}  ({})", c.value, c.help.lines().next().unwrap_or_default()) };
                                if ui.selectable_label(*s == c.value, text).clicked() {
                                    *s = c.value.clone();
                                    ui.close();
                                }
                            }
                        });
                    });
                }
            });
        }
    }
    if v != before {
        opts.set(&d.name, v);
    }
}

/// Zustand der Tabelle: Suche, offene Gruppen und was beim Öffnen schon gesetzt war (bleibt oben).
#[derive(Default)]
pub struct Table {
    pub search: String,
    open: BTreeSet<String>,
    pinned: Option<BTreeSet<String>>,
}

impl Table {
    /// `defs` als Tabelle in der Höhe `height`: Gesetztes zuerst, darunter die Gruppen von rclone.
    pub fn show(&mut self, ui: &mut Ui, defs: &[&OptionDef], opts: &mut Opts, grouped: bool, height: f32) {
        let pal = theme::current(ui.ctx());
        let pinned = self.pinned.get_or_insert_with(|| defs.iter().filter(|d| opts.is_set(d)).map(|d| d.name.clone()).collect());
        ui.add(TextEdit::singleline(&mut self.search).hint_text(t("Optionen durchsuchen", "Search options")).desired_width(ui.available_width() - 8.0));
        ui.add_space(4.0);
        let q = self.search.trim().to_lowercase();
        let hit = |name: &str, help: &str| q.is_empty() || name.to_lowercase().contains(&q) || help.to_lowercase().contains(&q);
        let top: Vec<&OptionDef> = defs.iter().copied().filter(|d| pinned.contains(&d.name) && hit(&d.name, &d.help)).collect();
        let mut groups: Vec<(&str, Vec<&OptionDef>)> = Vec::new();
        for d in defs.iter().copied().filter(|d| !pinned.contains(&d.name) && hit(&d.name, &d.help)) {
            let g = if grouped { d.group.as_str() } else { "" };
            match groups.iter_mut().find(|x| x.0 == g) {
                Some(x) => x.1.push(d),
                None => groups.push((g, vec![d])),
            }
        }
        // Im Job gesetzt, aber rclone unbekannt: zeigen, damit man es löschen kann
        let unknown: Vec<String> = opts.orig.keys().filter(|k| grouped && !defs.iter().any(|d| &d.name == *k) && !crate::job_form::HANDMADE.contains(&k.as_str()) && hit(k, "")).cloned().collect();
        egui::Frame::new().fill(pal.grid_bg).stroke(Stroke::new(1.0, pal.border)).inner_margin(1).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).max_height(height - 32.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if top.is_empty() && groups.is_empty() && unknown.is_empty() {
                    ui.add_space(6.0);
                    ui.colored_label(pal.text_weak, t(" Keine Option passt.", " No option matches."));
                }
                if !top.is_empty() || !unknown.is_empty() {
                    if grouped {
                        head(ui, t("Gesetzt", "Set"), top.len() + unknown.len(), None);
                    }
                    for d in top {
                        option(ui, d, opts);
                    }
                    for name in unknown {
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            ui.label(egui::RichText::new(&name).font(theme::bold(grid::body(ui).size)));
                            ui.colored_label(pal.warn, t("kennt rclone nicht, geht trotzdem an rclone", "not known to rclone, passed on anyway"));
                            if ui.link(t("Entfernen", "Remove")).clicked() {
                                opts.remove(&name);
                            }
                        });
                    }
                }
                for (g, list) in groups {
                    let open = !grouped || !q.is_empty() || self.open.contains(g);
                    if grouped && head(ui, g, list.len(), Some(open)) && q.is_empty() && !self.open.remove(g) {
                        self.open.insert(g.into());
                    }
                    if open {
                        for d in list {
                            option(ui, d, opts);
                        }
                    }
                }
            });
        });
    }
}

fn head(ui: &mut Ui, name: &str, count: usize, open: Option<bool>) -> bool {
    let (r, resp, pal) = grid::row(ui, 24.0, false, name);
    ui.painter().rect_filled(r, 0.0, if resp.hovered() && open.is_some() { pal.select_weak } else { pal.grid_header });
    let inner = r.shrink2(vec2(8.0, 0.0));
    let sign = match open {
        Some(true) => "-  ",
        Some(false) => "+  ",
        None => "",
    };
    grid::text(ui, inner, Align2::LEFT_CENTER, &format!("{sign}{name}"), theme::bold(grid::body(ui).size), pal.text);
    grid::text(ui, inner, Align2::RIGHT_CENTER, &count.to_string(), grid::small(ui), pal.text_weak);
    resp.clicked()
}

fn option(ui: &mut Ui, d: &OptionDef, opts: &mut Opts) {
    let pal = theme::current(ui.ctx());
    let at = ui.cursor().min;
    let width = ui.available_width();
    // Das Eingabefeld bestimmt die Höhe: eine Liste kann mehrere Zeilen haben
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(&d.name).max_rect(egui::Rect::from_min_size(at + vec2(180.0, 3.0), vec2(196.0, 200.0))));
    field(&mut child, d, 188.0, opts);
    let (r, _) = ui.allocate_exact_size(vec2(width, (child.min_rect().height() + 6.0).max(26.0)), Sense::hover());
    let line = egui::Rect::from_min_size(r.min, vec2(width, 26.0));
    let font = if opts.is_set(d) { theme::bold(grid::body(ui).size) } else { grid::body(ui) };
    let name = egui::Rect::from_min_max(line.min + vec2(8.0, 0.0), egui::pos2(line.left() + 174.0, line.bottom()));
    grid::text(ui, name, Align2::LEFT_CENTER, &d.name, font, pal.text);
    let help = line.with_min_x(line.left() + 388.0).with_max_x(line.right() - 6.0);
    grid::text(ui, help, Align2::LEFT_CENTER, d.help.lines().next().unwrap_or_default(), grid::body(ui), pal.text_weak);
    ui.interact(help, ui.scope_id().with(("hilfe", &d.name)), Sense::hover()).on_hover_text(&d.help);
    ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, pal.grid_line));
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn def(name: &str, kind: OptionKind, default: &str) -> OptionDef {
        OptionDef { name: name.into(), group: "G".into(), help: String::new(), kind, default: default.into(), advanced: false, secret: false, is_password: false, sensitive: false, choices: vec![] }
    }

    #[test]
    fn values_are_checked() {
        use OptionKind::*;
        for (kind, good, bad) in [
            (Size, vec!["10M", "1.5G", "100", "10MiB", "off", ""], vec!["10X", "M", "-5M", "1.G"]),
            (Duration, vec!["30s", "1h30m", "5ms", "1.5h", "off"], vec!["30", "s", "5x", "-3s"]),
            (Int, vec!["3", "-1"], vec!["1.5", "a", "-"]),
            (Float, vec!["1.5", "2"], vec![".", "x"]),
        ] {
            good.iter().for_each(|v| assert_eq!(check(kind, v), None, "{kind:?} {v}"));
            bad.iter().for_each(|v| assert!(check(kind, v).is_some(), "{kind:?} {v}"));
        }
    }

    /// Nur Abweichungen landen im Job, Unberührtes und Unbekanntes bleibt.
    #[test]
    fn only_differences_are_saved() {
        let defs = [def("checksum", OptionKind::Bool, "false"), def("max-age", OptionKind::Duration, "off"), def("exclude-from", OptionKind::List, "[]")];
        let orig = BTreeMap::from([("neu-in-2.0".to_string(), FlagValue::Text("1".into())), ("max-age".into(), FlagValue::Text("off".into()))]);
        let mut o = Opts::new(orig.clone(), vec![]);
        assert_eq!(o.flags(&defs), orig);
        assert!(!o.is_set(&defs[1]));
        o.set("checksum", Val::Bool(true));
        o.set("max-age", Val::Text(" 30m ".into()));
        o.set("exclude-from", Val::Text("a\n\n b ".into()));
        let f = o.flags(&defs);
        assert_eq!((&f["checksum"], &f["max-age"]), (&FlagValue::Bool(true), &FlagValue::Text("30m".into())));
        assert_eq!(f["exclude-from"], FlagValue::List(vec!["a".into(), "b".into()]));
        o.set("checksum", Val::Bool(false));
        o.set("max-age", Val::Text("".into()));
        o.remove("neu-in-2.0");
        assert_eq!(o.flags(&defs).into_keys().collect::<Vec<_>>(), ["exclude-from"]);
    }

    #[test]
    fn remote_fields_are_text() {
        let defs = [def("disable", OptionKind::List, ""), def("use_x", OptionKind::Bool, "false")];
        let mut o = Opts::from_fields(&BTreeMap::from([("disable".to_string(), "a, b".to_string()), ("use_x".into(), "true".into())]), vec![]);
        assert_eq!((o.get(&defs[0]), o.get(&defs[1])), (Val::Text("a\nb".into()), Val::Bool(true)));
        o.set("disable", Val::Text("a\nc".into()));
        assert_eq!(o.fields(&defs)["disable"], "a,c");
    }
}
