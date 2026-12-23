//! Was gerade läuft und anderes sperrt: Zeitsprung, Weltwechsel, Speichern, Beenden. Hier stehen nur
//! die Regeln, ohne GPU und Fenster; Befehle, Pakete und Meldungen gehören `game.rs`.

use sim::Failed;

/// Laufender Zeitsprung.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Jump {
    pub from: f64,
    pub years: f64,
    /// Abgebrochen; das laufende Stück rechnet noch zu Ende.
    pub cancelled: bool,
}

/// Die Welt wird gerade ausgetauscht.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    /// Neue Insel mit diesem Seed.
    Island(u32),
    /// Spielstand; lief davor der Zeitraffer?
    Load { running: bool },
}

/// „Speichern und beenden“.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Leaving {
    #[default]
    No,
    /// Ein Zeitsprung oder Weltwechsel endet noch, vorher geht kein Speichern.
    Waiting,
    Saving,
}

/// Was fürs Beenden jetzt zu tun ist.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Exit {
    Stay,
    Save,
    Quit,
}

#[derive(Default)]
pub struct Tasks {
    jump: Option<Jump>,
    change: Option<Change>,
    /// Ausgang des letzten Speicherns, `None` = noch keiner.
    saved: Option<bool>,
    leaving: Leaving,
    /// Der Sim-Thread ist tot: Auf Befehle kommt keine Antwort mehr.
    gone: bool,
}

impl Tasks {
    pub fn jump(&self) -> Option<Jump> {
        self.jump
    }

    pub fn change(&self) -> Option<Change> {
        self.change
    }

    pub fn gone(&self) -> bool {
        self.gone
    }

    /// Kein Zeitsprung und kein Weltwechsel?
    pub fn free(&self) -> bool {
        self.jump.is_none() && self.change.is_none()
    }

    /// Weshalb die Welt gerade nichts annimmt, weder Hiebe noch Start oder Halt der Zeit.
    pub fn closed(&self) -> Option<&'static str> {
        match self.change {
            _ if self.gone => Some("Die Simulation ist ausgefallen, das geht nicht mehr"),
            Some(Change::Island(_)) => Some("Die neue Insel entsteht noch"),
            Some(Change::Load { .. }) => Some("Der Spielstand lädt noch"),
            None => None,
        }
    }

    /// Weshalb sie gerade nicht getauscht, gespeichert oder übersprungen werden kann.
    pub fn obstacle(&self) -> Option<&'static str> {
        self.closed().or(self.jump.map(|_| "Der Zeitsprung läuft noch"))
    }

    pub fn begin_jump(&mut self, from: f64, years: f64) {
        self.jump = Some(Jump { from, years, cancelled: false });
    }

    /// `false`: Es läuft keiner.
    pub fn cancel_jump(&mut self) -> bool {
        self.jump.as_mut().map(|j| j.cancelled = true).is_some()
    }

    /// Ein `Settled` aus diesem Jahr ist da. Endet damit der Sprung, oder war es nur ein Strich
    /// zwischen zwei Stücken?
    pub fn settled(&mut self, year: f64) -> bool {
        self.jump.take_if(|j| j.cancelled || year >= j.from + j.years - 1e-3).is_some()
    }

    /// Ein Zeitsprung endet mit seiner Welt.
    pub fn begin_change(&mut self, change: Change) {
        (self.jump, self.change) = (None, Some(change));
    }

    /// Eine andere Welt ist unterwegs ins Bild.
    pub fn other_world(&mut self) {
        self.jump = None;
    }

    /// Die andere Welt ist im Bild, oder sie kommt nicht mehr.
    pub fn end_change(&mut self) -> Option<Change> {
        self.change.take()
    }

    /// Der Befehl ist unterwegs.
    pub fn begin_save(&mut self) {
        self.saved = None;
    }

    pub fn end_save(&mut self, done: bool) {
        self.saved = Some(done);
    }

    /// In der Simulation ist etwas gescheitert: Hier endet genau das, was dort endete. `Some`: So
    /// steht jetzt der Zeitraffer.
    pub fn lost(&mut self, what: Failed) -> Option<bool> {
        match what {
            Failed::Part | Failed::Full => None,
            Failed::Step => {
                self.jump = None;
                Some(false)
            }
            // Laden hielt an, die alte Welt läuft weiter.
            Failed::World => matches!(self.change.take(), Some(Change::Load { running: true })).then_some(true),
            Failed::Save => {
                self.saved = Some(false);
                None
            }
            Failed::Thread => {
                (self.jump, self.change, self.saved, self.gone) = (None, None, Some(false), true);
                Some(false)
            }
        }
    }

    pub fn leave(&mut self) {
        self.leaving = Leaving::Waiting;
    }

    /// Nach [`Tasks::leave`] in jedem Bild zu fragen. Scheitert das Speichern, bleibt das Spiel offen.
    pub fn exit(&mut self) -> Exit {
        match (self.leaving, self.saved) {
            (Leaving::Waiting, _) if self.free() => {
                self.leaving = Leaving::Saving;
                Exit::Save
            }
            (Leaving::Saving, Some(done)) => {
                self.leaving = Leaving::No;
                if done { Exit::Quit } else { Exit::Stay }
            }
            _ => Exit::Stay,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ein Fehler beendet nur, was in der Simulation wirklich endete.
    #[test]
    fn an_error_ends_only_what_failed() {
        let (load, island) = (Change::Load { running: true }, Change::Island(3));
        // Danach: Sprung da, Tausch da, Ausgang des Speicherns, Zeitraffer.
        for (what, change, after) in [
            (Failed::Part, load, (true, true, None, None)),
            (Failed::Full, load, (true, true, None, None)),
            (Failed::Step, load, (false, true, None, Some(false))),
            (Failed::World, load, (true, false, None, Some(true))),
            (Failed::World, Change::Load { running: false }, (true, false, None, None)),
            (Failed::World, island, (true, false, None, None)),
            (Failed::Save, load, (true, true, Some(false), None)),
            (Failed::Thread, load, (false, false, Some(false), Some(false))),
        ] {
            let mut t = Tasks { change: Some(change), ..Tasks::default() };
            t.begin_jump(0.0, 1000.0);
            let running = t.lost(what);
            assert_eq!((t.jump.is_some(), t.change.is_some(), t.saved, running), after, "{what:?}, {change:?}");
            assert_eq!(t.gone(), what == Failed::Thread);
        }
    }

    #[test]
    fn a_jump_ends_at_its_year_or_when_cancelled() {
        let mut t = Tasks::default();
        assert!(!t.cancel_jump() && !t.settled(1e9));
        t.begin_jump(400.0, 1000.0);
        // Ein Strich zwischen zwei Stücken.
        assert!(!t.settled(900.0) && t.jump().is_some());
        assert!(t.settled(1400.0) && t.free());
        t.begin_jump(1400.0, 1000.0);
        assert!(t.cancel_jump() && t.jump().is_some_and(|j| j.cancelled));
        assert!(t.settled(1900.0) && t.free());
    }

    /// „Speichern und beenden“ mitten im Zeitsprung wartet sein Ende ab.
    #[test]
    fn leaving_waits_saves_and_quits() {
        let mut t = Tasks::default();
        assert_eq!(t.exit(), Exit::Stay);
        t.begin_jump(0.0, 1000.0);
        t.leave();
        t.cancel_jump();
        assert_eq!(t.exit(), Exit::Stay);
        assert!(t.settled(500.0));
        assert_eq!(t.exit(), Exit::Save);
        t.begin_save();
        // Fremde Fehler ändern nichts daran.
        t.lost(Failed::Part);
        assert_eq!(t.exit(), Exit::Stay);
        t.end_save(true);
        assert_eq!((t.exit(), t.exit()), (Exit::Quit, Exit::Stay));
        // Gescheitert: Das Spiel bleibt offen.
        t.leave();
        assert_eq!(t.exit(), Exit::Save);
        t.begin_save();
        t.lost(Failed::Save);
        assert_eq!((t.exit(), t.exit()), (Exit::Stay, Exit::Stay));
    }

    /// Ohne Sim-Thread käme auf keinen Befehl je eine Antwort.
    #[test]
    fn nothing_starts_without_the_simulation() {
        let mut t = Tasks::default();
        assert_eq!(t.obstacle(), None);
        t.begin_save();
        t.leave();
        assert_eq!(t.exit(), Exit::Save);
        t.lost(Failed::Thread);
        assert!(t.obstacle().is_some() && t.closed().is_some());
        assert_eq!((t.exit(), t.exit()), (Exit::Stay, Exit::Stay));
    }

    /// Neben einem Zeitsprung lässt sich malen und der Zeitraffer schalten, neben einem Tausch nicht.
    #[test]
    fn a_world_in_exchange_takes_nothing() {
        let mut t = Tasks::default();
        t.begin_jump(0.0, 1000.0);
        assert!(t.obstacle().is_some() && t.closed().is_none());
        for change in [Change::Island(3), Change::Load { running: true }] {
            t.begin_change(change);
            assert!(t.closed().is_some() && t.obstacle() == t.closed(), "{change:?}");
            t.end_change();
            assert_eq!((t.closed(), t.obstacle()), (None, None));
        }
    }
}
