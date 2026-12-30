//! Arbeit im Hintergrund: rclone, Tresor und Plattenzugriffe halten nie das Fenster auf. Ergebnisse
//! kommen als Nachricht zurück und laufen im Fenster-Thread.

use std::sync::mpsc::Sender;
use std::sync::Arc;

use syncject_app::state::AppState;
use syncject_core::error::{CoreError, Result};

use crate::app::App;

pub type Msg = Box<dyn FnOnce(&mut App) + Send>;

#[derive(Clone)]
pub struct Bg {
    pub core: Arc<AppState>,
    tx: Sender<Msg>,
    ctx: egui::Context,
}

impl Bg {
    pub fn new(core: Arc<AppState>, tx: Sender<Msg>, ctx: &egui::Context) -> Bg {
        Bg { core, tx, ctx: ctx.clone() }
    }

    pub fn send(&self, msg: impl FnOnce(&mut App) + Send + 'static) {
        let _ = self.tx.send(Box::new(msg));
        self.ctx.request_repaint();
    }

    /// `work` in einem eigenen Thread, danach `then` im Fenster. Auch ein Panic meldet sich, sonst
    /// wartete ein Dialog für immer.
    pub fn run<T: Send + 'static>(&self, work: impl FnOnce(&Arc<AppState>) -> Result<T> + Send + 'static, then: impl FnOnce(&mut App, Result<T>) + Send + 'static) {
        let me = self.clone();
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&me.core)));
            let result = result.unwrap_or_else(|_| Err(CoreError::new("app.task_failed").arg("detail", "panic")));
            me.send(move |app| then(app, result));
        });
    }
}
