//! Rahmen für Programme mit mehreren Werkzeugen: oben ein Knopf je Werkzeug, darunter der Inhalt des gewählten und eine
//! Statusleiste. Das Programm hält die [`Tools`] und zeichnet sie, es merkt sich das zuletzt benutzte und zeigt Rückfragen
//! selbst. Rechte, Dialoge und Einstellungen bleiben im Programm. Einstieg: `vorlage/src/tools.rs`.

mod bar;

use crate::i18n::tf;
use crate::icon::Icon;

/// Ein Werkzeug im Rahmen. `R`: Wünsche an das Programm, welche es gibt, legt das Programm fest.
pub trait Tool<R = ()> {
    /// Feste Kennung, steht in den Einstellungen des Programms: nie ändern
    fn id(&self) -> &'static str;
    fn title(&self) -> &str;
    fn icon(&self) -> &dyn Icon;
    fn ui(&mut self, ui: &mut egui::Ui);
    /// Text der Statusleiste
    fn status(&self) -> String {
        String::new()
    }
    /// Einträge oben im Menü "Datei"
    fn file_menu(&mut self, _ui: &mut egui::Ui) {}
    /// Per Knopf, Menü oder Kennung nach vorn geholt, nicht beim Programmstart
    fn on_activate(&mut self) {}
    /// `false`, solange noch Daten laden. Für `--screenshot`: das Programm wartet darauf, bevor es `Shot::tick` aufruft.
    fn ready(&self) -> bool {
        true
    }
    /// Rückfrage vor dem Schließen, `None` ohne
    fn close_question(&self) -> Option<String> {
        None
    }
    /// Ungespeichertes, das ein Neustart verwirft, auch wenn Schließen dafür nicht fragt
    fn has_pending(&self) -> bool {
        false
    }
    /// Handle des Hauptfensters (HWND) als Besitzer von Windows-Dialogen, 0 ohne
    fn set_window(&mut self, _hwnd: isize) {}
    /// Das Programm endet
    fn on_exit(&mut self) {}
    /// Nächster Wunsch an das Programm, `None`, wenn keiner mehr da ist, siehe [`Tools::requests`]. Auch im Hintergrund
    /// abgefragt, aber nur, wenn gezeichnet wird: ein Thread ruft dafür `egui::Context::request_repaint`.
    fn take_request(&mut self) -> Option<R> {
        None
    }
}

/// Die Werkzeuge eines Programms und welches davon vorn ist.
pub struct Tools<R = ()> {
    list: Vec<Box<dyn Tool<R>>>,
    active: usize,
}

impl<R> Tools<R> {
    /// `wanted`: Kennungen nach Vorrang, etwa Startargument ([`tool_arg`]), dann das gemerkte Werkzeug. Passt keine,
    /// kommt das erste nach vorn. Eine leere Liste oder eine doppelte Kennung ist ein Fehler im Programm.
    pub fn new(list: Vec<Box<dyn Tool<R>>>, wanted: &[Option<&str>]) -> Tools<R> {
        assert!(!list.is_empty(), "kein Werkzeug");
        for (i, t) in list.iter().enumerate() {
            assert!(list[..i].iter().all(|o| o.id() != t.id()), "Kennung doppelt: {}", t.id());
        }
        let active = wanted.iter().flatten().find_map(|id| list.iter().position(|t| t.id() == *id)).unwrap_or(0);
        Tools { list, active }
    }

    pub fn active(&self) -> &dyn Tool<R> {
        &*self.list[self.active]
    }

    pub fn active_mut(&mut self) -> &mut dyn Tool<R> {
        &mut *self.list[self.active]
    }

    /// `true`, wenn gewechselt wurde: dann merkt sich das Programm die Kennung von [`Tools::active`].
    pub fn activate(&mut self, id: &str) -> bool {
        match self.list.iter().position(|t| t.id() == id) {
            Some(i) if i != self.active => {
                self.active = i;
                self.list[i].on_activate();
                true
            }
            _ => false,
        }
    }

    /// Wünsche aller Werkzeuge, auch der im Hintergrund. Je Bild einmal abholen.
    pub fn requests(&mut self) -> Vec<R> {
        self.list.iter_mut().flat_map(|t| std::iter::from_fn(|| t.take_request())).collect()
    }

    /// Rückfragen vor dem Schließen, von allen Werkzeugen. Leer: ohne Rückfrage schließen.
    pub fn close_questions(&self) -> Vec<String> {
        self.list.iter().filter_map(|t| t.close_question()).collect()
    }

    /// Wie [`Tools::close_questions`], dazu ein Satz je Werkzeug mit Ungespeichertem ohne eigene Rückfrage.
    pub fn restart_questions(&self) -> Vec<String> {
        let pending = |t: &dyn Tool<R>| t.has_pending().then(|| tf("Offene Änderungen in \"{}\" gehen verloren.", "Unsaved changes in \"{}\" will be lost.", &[t.title()]));
        self.list.iter().filter_map(|t| t.close_question().or_else(|| pending(&**t))).collect()
    }

    /// Hat das aktive Werkzeug seine Daten?
    pub fn ready(&self) -> bool {
        self.active().ready()
    }

    /// Sagt allen Werkzeugen, dass das Programm endet.
    pub fn on_exit(&mut self) {
        for t in &mut self.list {
            t.on_exit();
        }
    }
}

/// Wert hinter `--tool` in den Startargumenten.
pub fn tool_arg(args: &[String]) -> Option<&str> {
    args.iter().skip_while(|a| *a != "--tool").nth(1).map(String::as_str)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::look::Art;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    pub struct Fake {
        pub id: &'static str,
        pub title: String,
        pub status: String,
        pub question: Option<String>,
        pub pending: bool,
        pub requests: Vec<u8>,
        /// Inhalt des Textfelds
        pub text: Rc<RefCell<String>>,
        pub activated: Rc<Cell<u32>>,
        pub hwnd: Rc<Cell<isize>>,
        pub loading: bool,
        pub ended: Rc<Cell<bool>>,
    }

    pub fn fake(id: &'static str) -> Fake {
        Fake { id, title: id.into(), status: String::new(), question: None, pending: false, requests: vec![], text: Rc::default(), activated: Rc::default(), hwnd: Rc::default(), loading: false, ended: Rc::default() }
    }

    impl Tool<u8> for Fake {
        fn id(&self) -> &'static str {
            self.id
        }
        fn title(&self) -> &str {
            &self.title
        }
        fn icon(&self) -> &dyn Icon {
            &Art::Gear
        }
        fn ui(&mut self, ui: &mut egui::Ui) {
            ui.label(&self.title);
            ui.text_edit_singleline(&mut *self.text.borrow_mut());
        }
        fn status(&self) -> String {
            self.status.clone()
        }
        fn on_activate(&mut self) {
            self.activated.set(self.activated.get() + 1);
        }
        fn ready(&self) -> bool {
            !self.loading
        }
        fn on_exit(&mut self) {
            self.ended.set(true);
        }
        fn close_question(&self) -> Option<String> {
            self.question.clone()
        }
        fn has_pending(&self) -> bool {
            self.pending
        }
        fn set_window(&mut self, hwnd: isize) {
            self.hwnd.set(hwnd);
        }
        fn take_request(&mut self) -> Option<u8> {
            self.requests.pop()
        }
    }

    pub fn tools(list: Vec<Fake>, wanted: &[Option<&str>]) -> Tools<u8> {
        Tools::new(list.into_iter().map(|t| Box::new(t) as Box<dyn Tool<u8>>).collect(), wanted)
    }

    #[test]
    fn start_follows_wanted_then_first() {
        let id = |wanted: &[Option<&str>]| tools(vec![fake("a"), fake("b")], wanted).active().id();
        assert_eq!(id(&[]), "a");
        assert_eq!(id(&[None, Some("b")]), "b");
        assert_eq!(id(&[Some("b"), Some("a")]), "b", "das erste passende gewinnt");
        assert_eq!(id(&[Some("weg"), Some("b")]), "b");
        assert_eq!(id(&[Some("weg")]), "a", "gemerktes Werkzeug gibt es nicht mehr");
    }

    #[test]
    fn activate_reports_only_real_changes() {
        let b = fake("b");
        let count = b.activated.clone();
        let mut t = tools(vec![fake("a"), b], &[]);
        assert!(!t.activate("a"), "schon vorn");
        assert!(!t.activate("weg"));
        assert_eq!(count.get(), 0);
        assert!(t.activate("b"));
        assert_eq!((t.active().id(), count.get()), ("b", 1));
    }

    /// Auch das Werkzeug im Hintergrund, etwa wenn dort gerade eine Arbeit fertig ist.
    #[test]
    fn requests_come_from_all_tools_once() {
        let mut t = tools(vec![Fake { requests: vec![2, 1], ..fake("a") }, Fake { requests: vec![3], ..fake("b") }], &[]);
        assert_eq!(t.requests(), [1, 2, 3], "auch mehrere auf einmal");
        assert!(t.requests().is_empty());
    }

    #[test]
    fn questions_before_close_and_restart() {
        let asks = Fake { question: Some("Es wird noch geschrieben.".into()), pending: true, ..fake("a") };
        let t = tools(vec![asks, Fake { pending: true, ..fake("b") }, fake("c")], &[]);
        assert_eq!(t.close_questions(), ["Es wird noch geschrieben."]);
        assert_eq!(t.restart_questions(), ["Es wird noch geschrieben.", "Offene Änderungen in \"b\" gehen verloren."]);
    }

    #[test]
    #[should_panic(expected = "doppelt")]
    fn duplicate_ids_are_a_bug() {
        tools(vec![fake("a"), fake("a")], &[]);
    }

    /// Bildschirmfotos warten nur auf das Werkzeug, das sie zeigen.
    #[test]
    fn ready_asks_only_the_active_tool() {
        let mut t = tools(vec![fake("a"), Fake { loading: true, ..fake("b") }], &[]);
        assert!(t.ready());
        t.activate("b");
        assert!(!t.ready());
    }

    #[test]
    fn exit_reaches_every_tool() {
        let (a, b) = (fake("a"), fake("b"));
        let ended = [a.ended.clone(), b.ended.clone()];
        tools(vec![a, b], &[]).on_exit();
        assert!(ended.iter().all(|e| e.get()));
    }

    #[test]
    fn tool_arg_reads_value() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(tool_arg(&args(&["x.exe", "--tool", "b"])), Some("b"));
        assert_eq!(tool_arg(&args(&["x.exe", "--tool"])), None);
        assert_eq!(tool_arg(&args(&["x.exe"])), None);
    }
}
