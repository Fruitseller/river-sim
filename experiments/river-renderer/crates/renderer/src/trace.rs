//! Protokoll des laufenden Bilds: CPU-Zeit je Abschnitt und einmalige Ereignisse
//! (Strömung neu gestartet, Pflanzen gesetzt …). Immer an, kostet je Bild ein paar
//! Uhrabfragen; wer einen Hänger sucht, liest es nach `Renderer::render`.

use std::cell::{Cell, RefCell};
use std::time::Instant;

#[derive(Default)]
pub struct Trace {
    since: Cell<Option<Instant>>,
    stages: RefCell<Vec<(&'static str, f64)>>,
    events: RefCell<Vec<String>>,
}

impl Trace {
    pub(crate) fn begin(&self) {
        self.stages.borrow_mut().clear();
        self.events.borrow_mut().clear();
        self.since.set(Some(Instant::now()));
    }

    /// Der Abschnitt seit der vorigen Marke heißt `name`.
    pub fn stage(&self, name: &'static str) {
        let now = Instant::now();
        if let Some(t) = self.since.replace(Some(now)) {
            self.stages.borrow_mut().push((name, (now - t).as_secs_f64() * 1e3));
        }
    }

    /// Etwas, das nicht in jedem Bild geschieht.
    pub fn event(&self, what: impl Into<String>) {
        self.events.borrow_mut().push(what.into());
    }

    /// Abschnitte (ms) und Ereignisse des letzten Bilds; leert beide.
    pub fn take(&self) -> (Vec<(&'static str, f64)>, Vec<String>) {
        (self.stages.take(), self.events.take())
    }
}
