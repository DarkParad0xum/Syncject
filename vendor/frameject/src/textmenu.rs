//! Kontextmenü für Eingabefelder wie das von Windows: Rückgängig, Ausschneiden, Kopieren, Einfügen, Löschen, Alles auswählen.
//! Die Windows-Sondereinträge (Lesefolge, Unicode-Steuerzeichen, IME) fehlen.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Cut,
    Copy,
    Paste,
    Delete,
    SelectAll,
}

/// Bearbeitung auf `text` mit Auswahl `sel` (Zeichen, in beliebiger Richtung). Liefert den
/// neuen Text, die neue Auswahl und was in die Zwischenablage soll.
pub fn apply(text: &str, sel: (usize, usize), op: Op, clip: Option<&str>) -> (String, (usize, usize), Option<String>) {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let (a, b) = (sel.0.min(sel.1).min(n), sel.0.max(sel.1).min(n));
    let picked: String = chars[a..b].iter().collect();
    let without = || chars[..a].iter().chain(&chars[b..]).collect::<String>();
    match op {
        Op::Copy => (text.to_string(), sel, Some(picked)),
        Op::Cut => (without(), (a, a), Some(picked)),
        Op::Delete => (without(), (a, a), None),
        Op::SelectAll => (text.to_string(), (0, n), None),
        Op::Paste => {
            let ins = clip.unwrap_or_default();
            let t: String = chars[..a].iter().copied().chain(ins.chars()).chain(chars[b..].iter().copied()).collect();
            let at = a + ins.chars().count();
            (t, (at, at), None)
        }
    }
}

/// Einzeilige Felder nehmen wie unter Windows nur die erste Zeile.
pub fn one_line(s: &str) -> &str {
    s.lines().next().unwrap_or_default()
}

/// Text aus der Zwischenablage für ein Feld: mehrzeilig mit Zeilenumbrüchen wie im Editor
/// (\n), einzeilig nur die erste Zeile.
pub fn for_field(s: &str, multiline: bool) -> String {
    if multiline { s.replace("\r\n", "\n") } else { one_line(s).to_string() }
}

/// Was sich das Menü für alle Felder von Bild zu Bild merkt.
#[derive(Clone, Copy, Default)]
struct Everywhere {
    /// Zuletzt benutztes Feld und seine Markierung: ein Rechtsklick hebt sie sonst auf
    last: Option<(egui::Id, egui::text::CCursorRange)>,
    /// Feld, dessen Menü von hier offen ist, mit der Markierung beim Öffnen
    open: Option<(egui::Id, egui::text::CCursorRange)>,
}

fn everywhere_id() -> egui::Id {
    egui::Id::unique("frameject_textmenu")
}

/// Vor dem Bild: die im Menü gewählte Eingabe dazulegen.
pub(crate) fn feed(ctx: &egui::Context, input: &mut egui::RawInput) {
    input.events.extend(ctx.data_mut(|d| d.remove_temp::<Vec<egui::Event>>(everywhere_id())).unwrap_or_default());
}

/// Liest das Feld, ohne ihm den Fokus zu nehmen: `read_response` wertet einen Klick daneben erneut aus. Wer den Fokus
/// erst nach dem Zeichnen bekam, etwa im Dialog, den dieser Klick geöffnet hat, verlöre ihn wieder.
fn peek(ctx: &egui::Context, id: egui::Id) -> Option<egui::Response> {
    let had = ctx.memory(|m| m.has_focus(id));
    let resp = ctx.read_response(id);
    // Nur wenn er weg ist: neu gesetzt vergisst egui, dass Pfeile und Tab dem Feld gehören
    if had && !ctx.memory(|m| m.has_focus(id)) {
        ctx.memory_mut(|m| m.request_focus(id));
    }
    resp
}

/// Das Kontextmenü für jedes Textfeld im Programm, das kein eigenes hat. `window` ruft es nach dem Zeichnen auf. Es kennt
/// den Text der Felder nicht, sondern schickt ihnen dieselben Eingaben wie die Tasten daneben.
pub(crate) fn everywhere(ctx: &egui::Context) {
    use egui::PointerButton::Secondary;
    let mut me: Everywhere = ctx.data(|d| d.get_temp(everywhere_id())).unwrap_or_default();
    // Zustand hat nur ein Textfeld. Schon das Drücken der rechten Taste gibt ihm den Fokus
    let field = ctx.memory(|m| m.focused()).and_then(|id| Some((id, egui::TextEdit::load_state(ctx, id)?, peek(ctx, id)?)));
    if let Some((id, mut state, resp)) = field {
        let right = resp.contains_pointer() && ctx.input(|i| i.pointer.button_down(Secondary) || i.pointer.button_released(Secondary));
        match me.last.filter(|l| right && l.0 == id && !l.1.is_empty()) {
            Some((_, range)) => {
                state.cursor.set_char_range(Some(range));
                state.store(ctx, id);
            }
            None => me.last = state.cursor.char_range().map(|r| (id, r)),
        }
        // Ein eigenes Menü des Feldes ist hier schon offen
        if resp.secondary_clicked() && !egui::Popup::is_id_open(ctx, egui::Popup::default_response_id(&resp)) {
            me.open = me.last;
        }
    }
    if let Some((id, range)) = me.open {
        let mut chosen = None;
        let shown = peek(ctx, id).and_then(|r| r.context_menu(|ui| chosen = items(ui, !range.is_empty())));
        if shown.is_none() || chosen.is_some() {
            me.open = None;
        }
        if let Some(event) = chosen {
            if let Some(mut state) = egui::TextEdit::load_state(ctx, id) {
                state.cursor.set_char_range(Some(range));
                state.store(ctx, id);
            }
            ctx.memory_mut(|m| m.request_focus(id));
            ctx.data_mut(|d| d.insert_temp(everywhere_id(), vec![event]));
            ctx.request_repaint();
        }
    }
    ctx.data_mut(|d| d.insert_temp(everywhere_id(), me));
}

/// Die Einträge, geliefert wird die Eingabe zum angeklickten.
fn items(ui: &mut egui::Ui, has_sel: bool) -> Option<egui::Event> {
    use crate::i18n::t;
    use crate::look::Art;
    use egui::{Event, Key, Modifiers};
    ui.set_min_width(180.0);
    let ctrl = |key: &str| format!("{}+{key}", t("Strg", "Ctrl"));
    let key = |key, modifiers| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
    let item = |ui: &mut egui::Ui, art: Art, text: &str, key: &str, on: bool| crate::menu::Item::new(art, text).key(key).enabled(on).show(ui);
    let mut out = None;
    if item(ui, Art::Undo, t("Rückgängig", "Undo"), &ctrl("Z"), true) {
        out = Some(key(Key::Z, Modifiers::COMMAND));
    }
    ui.separator();
    if item(ui, Art::Cut, t("Ausschneiden", "Cut"), &ctrl("X"), has_sel) {
        out = Some(Event::Cut);
    }
    if item(ui, Art::Copy, t("Kopieren", "Copy"), &ctrl("C"), has_sel) {
        out = Some(Event::Copy);
    }
    if item(ui, Art::Paste, t("Einfügen", "Paste"), &ctrl("V"), true) {
        out = read_clipboard().map(Event::Paste);
    }
    if item(ui, Art::Delete, t("Löschen", "Delete"), t("Entf", "Del"), has_sel) {
        out = Some(key(Key::Delete, Modifiers::NONE));
    }
    ui.separator();
    if item(ui, Art::SelectAll, t("Alles auswählen", "Select all"), &ctrl("A"), true) {
        out = Some(key(Key::A, Modifiers::COMMAND));
    }
    out
}

/// Kontextmenü an das einzeilige Eingabefeld `resp` mit dem Inhalt `text` hängen.
pub fn attach(resp: &egui::Response, text: &mut String, enabled: bool) {
    attach_with(resp, text, enabled, false);
}

/// Wie [`attach`], für mehrzeilige Felder (Text-Editor, Statusfenster).
pub fn attach_multiline(resp: &egui::Response, text: &mut String, enabled: bool) {
    attach_with(resp, text, enabled, true);
}

fn attach_with(resp: &egui::Response, text: &mut String, enabled: bool, multiline: bool) {
    use egui::text::{CCursor, CCursorRange};
    use crate::i18n::t;
    use crate::look::Art;
    let ctx = resp.ctx.clone();
    let id = resp.id;
    // egui setzt den Cursor bei jedem Klick ins Feld, auch mit rechts. Unter Windows bleibt
    // die Markierung für das Kontextmenü stehen, also die vom Bild davor zurückholen.
    let key = id.with("textmenu_sel");
    let right = resp.hovered() && ctx.input(|i| i.pointer.button_down(egui::PointerButton::Secondary) || i.pointer.button_released(egui::PointerButton::Secondary));
    if let Some(mut st) = egui::TextEdit::load_state(&ctx, id) {
        if right {
            if let Some((a, b)) = ctx.data(|d| d.get_temp::<(usize, usize)>(key)) {
                st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
                st.store(&ctx, id);
            }
        } else if let Some(r) = st.cursor.char_range() {
            ctx.data_mut(|d| d.insert_temp(key, (r.secondary.index.0, r.primary.index.0)));
        }
    }
    // Auswahl beim Öffnen des Menüs: Klickt man den Eintrag an, verliert das Feld den Fokus
    // und egui hebt die Markierung auf, bevor Kopieren sie lesen könnte.
    let menu_key = id.with("textmenu_menu_sel");
    if resp.secondary_clicked() {
        let sel = egui::TextEdit::load_state(&ctx, id).and_then(|s| s.cursor.char_range()).map(|r| (r.secondary.index.0, r.primary.index.0));
        ctx.data_mut(|d| match sel {
            Some(v) => {
                d.insert_temp(menu_key, v);
            }
            None => {
                d.remove::<(usize, usize)>(menu_key);
            }
        });
    }
    let menu_sel = || ctx.data(|d| d.get_temp::<(usize, usize)>(menu_key));
    let mut chosen: Option<Option<Op>> = None;
    resp.context_menu(|ui| {
        ui.set_min_width(180.0);
        let st = egui::TextEdit::load_state(&ctx, id);
        let sel = menu_sel().unwrap_or((0, 0));
        let has_sel = sel.0 != sel.1;
        let can_undo = st.as_ref().is_some_and(|s| {
            let r = s.cursor.char_range().unwrap_or(CCursorRange::one(CCursor::new(0)));
            s.undoer().has_undo(&(r, text.clone()))
        });
        let has_text = !text.is_empty();
        let ctrl = |key: &str| format!("{}+{key}", t("Strg", "Ctrl"));
        let mut item = |ui: &mut egui::Ui, art: Art, text: &str, key: &str, on: bool, op: Option<Op>| {
            if crate::menu::Item::new(art, text).key(key).enabled(on).show(ui) {
                chosen = Some(op);
            }
        };
        item(ui, Art::Undo, t("Rückgängig", "Undo"), &ctrl("Z"), enabled && can_undo, None);
        ui.separator();
        item(ui, Art::Cut, t("Ausschneiden", "Cut"), &ctrl("X"), enabled && has_sel, Some(Op::Cut));
        item(ui, Art::Copy, t("Kopieren", "Copy"), &ctrl("C"), has_sel, Some(Op::Copy));
        item(ui, Art::Paste, t("Einfügen", "Paste"), &ctrl("V"), enabled, Some(Op::Paste));
        item(ui, Art::Delete, t("Löschen", "Delete"), t("Entf", "Del"), enabled && has_sel, Some(Op::Delete));
        ui.separator();
        item(ui, Art::SelectAll, t("Alles auswählen", "Select all"), &ctrl("A"), has_text, Some(Op::SelectAll));
    });
    let Some(op) = chosen else { return };
    let Some(mut st) = egui::TextEdit::load_state(&ctx, id) else { return };
    let cur = match menu_sel() {
        Some((a, b)) => CCursorRange::two(CCursor::new(a), CCursor::new(b)),
        None => st.cursor.char_range().unwrap_or(CCursorRange::one(CCursor::new(text.chars().count()))),
    };
    match op {
        None => {
            let mut u = st.undoer();
            if let Some((r, t)) = u.undo(&(cur, text.clone())).cloned() {
                *text = t;
                st.cursor.set_char_range(Some(r));
                st.set_undoer(u);
            }
        }
        Some(op) => {
            let clip = if op == Op::Paste { read_clipboard() } else { None };
            let (t, (a, b), copy) = apply(text, (cur.primary.index.0, cur.secondary.index.0), op, clip.as_deref().map(|c| for_field(c, multiline)).as_deref());
            if let Some(c) = copy {
                ctx.copy_text(c);
            }
            *text = t;
            st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
        }
    }
    st.store(&ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
}

/// Text aus der Zwischenablage.
fn read_clipboard() -> Option<String> {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let h = GetClipboardData(CF_UNICODETEXT);
        let mut out = None;
        if !h.is_null() {
            let p = GlobalLock(h) as *const u16;
            if !p.is_null() {
                let mut n = 0;
                while *p.add(n) != 0 {
                    n += 1;
                }
                out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, n)));
                GlobalUnlock(h);
            }
        }
        CloseClipboard();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_copy_paste_delete_and_select_all() {
        let t = "D:/Daten/alt/x";
        assert_eq!(apply(t, (8, 12), Op::Copy, None), (t.to_string(), (8, 12), Some("/alt".to_string())));
        assert_eq!(apply(t, (12, 8), Op::Cut, None), ("D:/Daten/x".to_string(), (8, 8), Some("/alt".to_string())), "Auswahl rückwärts");
        assert_eq!(apply(t, (8, 12), Op::Paste, Some("/neu")), ("D:/Daten/neu/x".to_string(), (12, 12), None));
        assert_eq!(apply(t, (8, 12), Op::Delete, None), ("D:/Daten/x".to_string(), (8, 8), None));
        assert_eq!(apply(t, (3, 3), Op::SelectAll, None), (t.to_string(), (0, 14), None));
    }

    #[test]
    fn positions_count_characters_not_bytes() {
        assert_eq!(apply("Größe/ä", (0, 5), Op::Cut, None), ("/ä".to_string(), (0, 0), Some("Größe".to_string())));
        assert_eq!(apply("äb", (1, 1), Op::Paste, Some("ü")), ("äüb".to_string(), (2, 2), None));
    }

    /// Ein Bild mit einem Pfadfeld samt Menü; liefert die Auswahl danach.
    fn frame(ctx: &egui::Context, text: &mut String, events: Vec<egui::Event>) -> Option<(usize, usize)> {
        frame_out(ctx, text, events).0
    }

    fn frame_out(ctx: &egui::Context, text: &mut String, events: Vec<egui::Event>) -> (Option<(usize, usize)>, egui::FullOutput) {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0))), events, ..Default::default() };
        let mut out = None;
        let mut o = ctx.run_ui(input, |ui| {
            let resp = ui.add(egui::TextEdit::singleline(text).id(egui::Id::unique("pfad")).desired_width(300.0));
            attach(&resp, text, true);
            out = egui::TextEdit::load_state(ui.ctx(), resp.id).and_then(|s| s.cursor.char_range()).map(|r| (r.primary.index.0, r.secondary.index.0));
        });
        o.textures_delta.clear();
        (out, o)
    }

    /// Mitte des Menüeintrags, dessen Name mit `label` beginnt (aus dem Accessibility-Baum).
    fn item_pos(o: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        let upd = o.platform_output.accesskit_update.as_ref()?;
        upd.nodes.iter().find_map(|(_, n)| {
            let name = n.label().unwrap_or_default();
            let b = n.bounds()?;
            (n.role() == egui::accesskit::Role::MenuItem && name.starts_with(label)).then(|| egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32))
        })
    }

    fn copied(o: &egui::FullOutput) -> Option<String> {
        o.platform_output.commands.iter().find_map(|c| match c {
            egui::OutputCommand::CopyText(t) => Some(t.clone()),
            _ => None,
        })
    }

    #[test]
    fn copy_from_the_menu_puts_the_selection_on_the_clipboard() {
        use egui::text::{CCursor, CCursorRange};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut text = "/home/fhusr02/web".to_string();
        frame(&ctx, &mut text, vec![]);
        let id = egui::Id::unique("pfad");
        let mut st = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(17))));
        st.store(&ctx, id);
        ctx.memory_mut(|m| m.request_focus(id));
        frame(&ctx, &mut text, vec![]);
        let pos = egui::pos2(40.0, 10.0);
        let btn = |pos, button, pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() };
        frame(&ctx, &mut text, vec![egui::Event::PointerMoved(pos)]);
        frame(&ctx, &mut text, vec![btn(pos, egui::PointerButton::Secondary, true)]);
        frame(&ctx, &mut text, vec![btn(pos, egui::PointerButton::Secondary, false)]);
        let (_, o) = frame_out(&ctx, &mut text, vec![]);
        let copy = item_pos(&o, crate::i18n::t("Kopieren", "Copy")).expect("Menü mit Kopieren offen");
        frame(&ctx, &mut text, vec![egui::Event::PointerMoved(copy)]);
        // ein schneller Klick: Drücken und Loslassen kommen im selben Bild an
        let (_, o) = frame_out(&ctx, &mut text, vec![btn(copy, egui::PointerButton::Primary, true), btn(copy, egui::PointerButton::Primary, false)]);
        let mut got = copied(&o);
        for _ in 0..2 {
            let (_, o) = frame_out(&ctx, &mut text, vec![]);
            got = got.or(copied(&o));
        }
        assert_eq!(got.as_deref(), Some("/home/fhusr02/web"));
    }

    /// Ein Klick öffnet einen Dialog, der im selben Bild ein Feld auswählt. Es behält den Fokus, ein Klick daneben nimmt ihn.
    #[test]
    fn a_field_chosen_by_the_click_that_opens_it_keeps_the_focus() {
        let ctx = egui::Context::default();
        let (mut open, mut text, mut row) = (false, String::new(), egui::Rect::NOTHING);
        let mut step = |events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0))), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let r = ui.button("Datenbank");
                row = r.rect;
                let first = r.clicked() && !open;
                open |= first;
                if open {
                    ui.add_space(100.0);
                    let field = ui.add(egui::TextEdit::singleline(&mut text));
                    if first {
                        field.request_focus();
                    }
                }
                everywhere(ui.ctx());
            });
            out.textures_delta.clear();
            (row.center(), ctx.memory(|m| m.focused().is_some()))
        };
        let btn = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        step(vec![]);
        let (pos, _) = step(vec![]);
        let arrow = egui::Event::Key { key: egui::Key::ArrowUp, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        for (pos, focus) in [(pos, true), (egui::pos2(300.0, 280.0), false)] {
            step(vec![egui::Event::PointerMoved(pos)]);
            step(vec![btn(pos, true)]);
            step(vec![btn(pos, false)]);
            step(vec![]);
            assert_eq!(step(vec![]).1, focus, "nach dem Klick auf {pos:?}");
            if focus {
                let before = ctx.memory(|m| m.focused());
                step(vec![arrow.clone()]);
                step(vec![]);
                assert_eq!(ctx.memory(|m| m.focused()), before, "Pfeil hoch bleibt im Feld");
            }
        }
    }

    #[test]
    fn right_click_keeps_the_selection_for_the_menu() {
        use egui::text::{CCursor, CCursorRange};
        let ctx = egui::Context::default();
        let mut text = "/home/fhusr02/web".to_string();
        frame(&ctx, &mut text, vec![]);
        // alles markiert, wie nach Strg+A
        let id = egui::Id::unique("pfad");
        let mut st = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(17))));
        st.store(&ctx, id);
        ctx.memory_mut(|m| m.request_focus(id));
        frame(&ctx, &mut text, vec![]);
        let pos = egui::pos2(40.0, 10.0);
        let btn = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, modifiers: Default::default() };
        frame(&ctx, &mut text, vec![egui::Event::PointerMoved(pos)]);
        frame(&ctx, &mut text, vec![btn(true)]);
        let sel = frame(&ctx, &mut text, vec![btn(false)]);
        let sel = sel.map(|(a, b)| (a.min(b), a.max(b)));
        assert_eq!(sel, Some((0, 17)), "Rechtsklick darf die Markierung nicht aufheben");
    }

    /// Ohne eigenes Menü: der Rechtsklick zeigt eins, auch wenn das Feld noch keinen Fokus hatte, und die Einträge
    /// wirken wie ihre Tasten. Ein Feld mit eigenem Menü bekommt kein zweites, ein Kennwort wird nicht kopiert.
    #[test]
    fn every_field_has_a_menu() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let (mut plain, mut own, mut secret) = ("eins zwei".to_string(), "eigenes".to_string(), "geheim".to_string());
        let mut frame = |events: Vec<egui::Event>| {
            let mut input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0))), events, focused: true, ..Default::default() };
            feed(&ctx, &mut input);
            let mut o = ctx.run_ui(input, |ui| {
                ui.add(egui::TextEdit::singleline(&mut plain).desired_width(200.0));
                let r = ui.add(egui::TextEdit::singleline(&mut own).desired_width(200.0));
                attach(&r, &mut own, true);
                ui.add(egui::TextEdit::singleline(&mut secret).password(true).desired_width(200.0));
                everywhere(ui.ctx());
            });
            o.textures_delta.clear();
            (o, plain.clone())
        };
        let btn = |pos, button, pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() };
        let mut click = |pos: egui::Pos2, button| {
            frame(vec![egui::Event::PointerMoved(pos)]);
            let first = frame(vec![btn(pos, button, true)]).0;
            let second = frame(vec![btn(pos, button, false)]).0;
            let (last, text) = frame(vec![]);
            (copied(&first).or(copied(&second)).or(copied(&last)), last, text)
        };
        let (left, right) = (egui::PointerButton::Primary, egui::PointerButton::Secondary);
        let at = |y: f32| egui::pos2(30.0, y);
        let count = |o: &egui::FullOutput| {
            let nodes = &o.platform_output.accesskit_update.as_ref().unwrap().nodes;
            nodes.iter().filter(|(_, n)| n.role() == egui::accesskit::Role::MenuItem && n.label().unwrap_or_default().starts_with(crate::i18n::t("Einfügen", "Paste"))).count()
        };
        let (mut all, mut copy, mut delete, mut undo) = (None, None, None, None);
        let mut find = |o: &egui::FullOutput| {
            use crate::i18n::t;
            (all, copy, delete, undo) = (item_pos(o, t("Alles auswählen", "Select all")), item_pos(o, t("Kopieren", "Copy")), item_pos(o, t("Löschen", "Delete")), item_pos(o, t("Rückgängig", "Undo")));
            (all.expect("Menü"), copy.expect("Menü"), delete.expect("Menü"), undo.expect("Menü"))
        };
        let (_, o, _) = click(at(10.0), right);
        assert_eq!(count(&o), 1);
        let (all, ..) = find(&o);
        click(all, left);
        let (_, o, _) = click(at(10.0), right);
        let (_, copy, ..) = find(&o);
        assert_eq!(click(copy, left).0.as_deref(), Some("eins zwei"));
        let (_, o, _) = click(at(10.0), right);
        let (_, _, delete, _) = find(&o);
        assert_eq!(click(delete, left).2, "");
        let (_, o, _) = click(at(10.0), right);
        let (.., undo) = find(&o);
        assert_eq!(click(undo, left).2, "eins zwei");
        // Mit eigenem Menü bleibt es bei einem
        let (_, o, _) = click(at(34.0), right);
        assert_eq!(count(&o), 1);
        click(egui::pos2(550.0, 390.0), left);
        // Kennwort: markieren geht, kopieren nicht
        let (_, o, _) = click(at(58.0), right);
        let (all, ..) = find(&o);
        click(all, left);
        let (_, o, _) = click(at(58.0), right);
        let (_, copy, ..) = find(&o);
        assert_eq!(click(copy, left).0, None);
    }

    #[test]
    fn pasting_into_the_editor_keeps_all_lines() {
        assert_eq!(for_field("SITE WHO\r\nSITE STAT", true), "SITE WHO\nSITE STAT");
        assert_eq!(for_field("SITE WHO\r\nSITE STAT", false), "SITE WHO");
    }

    #[test]
    fn pasting_into_one_line_keeps_the_first_line() {
        assert_eq!(one_line("/pub/x\r\nzweite"), "/pub/x");
        assert_eq!(one_line("ohne"), "ohne");
    }
}
