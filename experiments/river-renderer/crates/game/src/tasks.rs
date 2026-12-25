//! Was gerade läuft und anderes sperrt: Zeitsprung, Weltwechsel, Speichern, Beenden. Hier stehen nur
//! die Regeln, ohne GPU und Fenster; Befehle, Pakete und Meldungen gehören `game.rs`.

use std::collections::VecDeque;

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
    /// Speicherbefehle ohne Antwort, je mit dem Jahr, das beim Befehl im Bild war.
    saving: VecDeque<f64>,
    /// Ausgang des letzten beantworteten.
    saved: bool,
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

    /// Die Simulation meldet das Ende des Sprungs.
    pub fn end_jump(&mut self) {
        self.jump = None;
    }

    /// Nie neben einem Zeitsprung ([`Tasks::obstacle`]): Scheiterte der Tausch, liefe der in der
    /// Simulation weiter. Der Befehl geht hinaus, sobald [`Tasks::change_due`] es sagt.
    pub fn begin_change(&mut self, change: Change) {
        self.change = Some(change);
    }

    /// Der Tausch, wenn kein Speichern davor mehr offen ist. Ginge er gleich hinaus und das Speichern
    /// scheiterte, wäre die Welt weg, die es sichern sollte. Neben einem Tausch beginnt kein Speichern:
    /// Fällig wird er nur einmal, am Anfang oder mit der letzten Antwort.
    pub fn change_due(&self) -> Option<Change> {
        self.change.filter(|_| !self.saving())
    }

    /// Die andere Welt ist im Bild, oder sie kommt nicht mehr.
    pub fn end_change(&mut self) -> Option<Change> {
        self.change.take()
    }

    /// Der Befehl ist unterwegs; `seen` = das Jahr im Bild.
    pub fn begin_save(&mut self, seen: f64) {
        self.saving.push_back(seen);
    }

    pub fn saving(&self) -> bool {
        !self.saving.is_empty()
    }

    /// Die Antworten kommen in der Reihenfolge der Befehle. Liefert das Jahr, das beim Befehl im Bild war.
    pub fn end_save(&mut self, done: bool) -> Option<f64> {
        self.saved = done;
        self.saving.pop_front()
    }

    /// Die alte Welt bleibt. Laden hatte sie angehalten, sie läuft weiter.
    fn drop_change(&mut self) -> Option<bool> {
        matches!(self.change.take(), Some(Change::Load { running: true })).then_some(true)
    }

    /// In der Simulation ist etwas gescheitert: Hier endet genau das, was dort endete. `Some`: So
    /// steht jetzt der Zeitraffer.
    pub fn lost(&mut self, what: Failed) -> Option<bool> {
        match what {
            Failed::Part | Failed::Full => None,
            Failed::Jump => {
                self.end_jump();
                None
            }
            Failed::Step => {
                self.jump = None;
                Some(false)
            }
            Failed::World => self.drop_change(),
            Failed::Save => {
                self.end_save(false);
                // Der Tausch wartete auf dieses Speichern.
                if self.saving() { None } else { self.drop_change() }
            }
            Failed::Thread => {
                (self.jump, self.change, self.gone) = (None, None, true);
                self.saving.clear();
                self.saved = false;
                Some(false)
            }
        }
    }

    pub fn leave(&mut self) {
        self.leaving = Leaving::Waiting;
    }

    /// „Speichern und beenden“ ist bestätigt und noch nicht gescheitert: Ein Hieb käme jetzt ungewollt
    /// in den Spielstand. Nicht Teil von [`Tasks::closed`], das hielte auch dieses Speichern auf.
    pub fn leaving(&self) -> bool {
        self.leaving != Leaving::No
    }

    /// „Speichern und beenden“ ist bestätigt, sein Befehl aber noch nicht unterwegs: Er wartet auf das Ende
    /// eines Sprungs oder Tauschs.
    pub fn owes_save(&self) -> bool {
        self.leaving == Leaving::Waiting
    }

    /// Das Speichern kam gar nicht erst in Gang, oder der Spieler verzichtet darauf.
    pub fn stay(&mut self) {
        self.leaving = Leaving::No;
    }

    /// Nach [`Tasks::leave`] in jedem Bild zu fragen. Scheitert das Speichern, bleibt das Spiel offen.
    pub fn exit(&mut self) -> Exit {
        match self.leaving {
            Leaving::Waiting if self.free() => {
                self.leaving = Leaving::Saving;
                Exit::Save
            }
            // Ein F5 davor kann noch offen sein. Es zählt der letzte Befehl, der vom Beenden.
            Leaving::Saving if !self.saving() => {
                self.leaving = Leaving::No;
                if self.saved { Exit::Quit } else { Exit::Stay }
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
        // Danach: Sprung da, Tausch da, Speichern offen, Zeitraffer.
        for (what, change, after) in [
            (Failed::Part, load, (true, true, true, None)),
            (Failed::Full, load, (true, true, true, None)),
            (Failed::Jump, load, (false, true, true, None)),
            (Failed::Step, load, (false, true, true, Some(false))),
            (Failed::World, load, (true, false, true, Some(true))),
            (Failed::World, Change::Load { running: false }, (true, false, true, None)),
            (Failed::World, island, (true, false, true, None)),
            (Failed::Save, load, (true, false, false, Some(true))),
            (Failed::Save, Change::Load { running: false }, (true, false, false, None)),
            (Failed::Save, island, (true, false, false, None)),
            (Failed::Thread, load, (false, false, false, Some(false))),
        ] {
            let mut t = Tasks { change: Some(change), ..Tasks::default() };
            t.begin_jump(0.0, 1000.0);
            t.begin_save(0.0);
            let running = t.lost(what);
            assert_eq!((t.jump.is_some(), t.change.is_some(), t.saving(), running), after, "{what:?}, {change:?}");
            assert_eq!(t.gone(), what == Failed::Thread);
        }
    }

    /// Ein Tausch beginnt erst, wenn die Welt davor geschrieben ist. Es zählt das letzte Speichern.
    #[test]
    fn an_exchange_waits_for_the_save_before_it() {
        for change in [Change::Island(3), Change::Load { running: true }] {
            let mut t = Tasks::default();
            t.begin_change(change);
            assert_eq!(t.change_due(), Some(change), "nichts offen");
            for (first, last) in [(true, true), (false, true), (true, false)] {
                let mut t = Tasks::default();
                t.begin_save(0.0);
                t.begin_save(0.0);
                t.begin_change(change);
                assert_eq!(t.change_due(), None);
                for (done, due) in [(first, None), (last, last.then_some(change))] {
                    if done {
                        t.end_save(true);
                    } else {
                        t.lost(Failed::Save);
                    }
                    assert_eq!(t.change_due(), due, "{first}, {last}");
                }
                assert_eq!(t.change().is_some(), last, "{first}, {last}");
            }
        }
    }

    /// Bis zur Antwort rollt das Bild weiter: Jede gehört zu dem Jahr, das bei ihrem Befehl zu sehen war.
    #[test]
    fn a_save_remembers_the_year_on_the_screen() {
        let mut t = Tasks::default();
        [100.0, 200.0, 300.0].into_iter().for_each(|seen| t.begin_save(seen));
        assert_eq!(t.end_save(true), Some(100.0));
        t.lost(Failed::Save);
        assert_eq!((t.end_save(true), t.saving(), t.end_save(true)), (Some(300.0), false, None));
    }

    #[test]
    fn a_cancelled_jump_runs_until_the_simulation_ends_it() {
        let mut t = Tasks::default();
        assert!(!t.cancel_jump());
        t.begin_jump(400.0, 1000.0);
        assert!(t.cancel_jump() && t.jump().is_some_and(|j| j.cancelled));
        t.end_jump();
        assert!(t.free());
    }

    /// „Speichern und beenden“ mitten im Zeitsprung wartet sein Ende ab.
    #[test]
    fn leaving_waits_saves_and_quits() {
        let mut t = Tasks::default();
        assert_eq!(t.exit(), Exit::Stay);
        t.begin_jump(0.0, 1000.0);
        assert!(!t.owes_save());
        t.leave();
        t.cancel_jump();
        assert_eq!(t.exit(), Exit::Stay);
        assert!(t.owes_save(), "endet das Programm jetzt, fehlt der Spielstand");
        t.end_jump();
        assert_eq!(t.exit(), Exit::Save);
        assert!(!t.owes_save(), "speichert zweimal");
        t.begin_save(0.0);
        // Fremde Fehler ändern nichts daran.
        t.lost(Failed::Part);
        assert_eq!(t.exit(), Exit::Stay);
        t.end_save(true);
        assert_eq!((t.exit(), t.exit()), (Exit::Quit, Exit::Stay));
        // Gescheitert: Das Spiel bleibt offen.
        t.leave();
        assert_eq!(t.exit(), Exit::Save);
        t.begin_save(0.0);
        t.lost(Failed::Save);
        assert_eq!((t.exit(), t.exit()), (Exit::Stay, Exit::Stay));
    }

    /// Das Beenden sperrt von der Bestätigung bis zur Antwort aufs Speichern, nach einem Fehler nicht
    /// mehr. Sein eigenes Speichern hält es nicht auf.
    #[test]
    fn leaving_locks_until_the_save_is_answered() {
        let mut t = Tasks::default();
        assert!(!t.leaving());
        t.begin_jump(0.0, 1000.0);
        t.leave();
        t.cancel_jump();
        assert_eq!(t.exit(), Exit::Stay);
        assert!(t.leaving() && t.closed().is_none());
        t.end_jump();
        assert!(t.leaving() && t.obstacle().is_none(), "steht dem eigenen Speichern im Weg");
        assert_eq!(t.exit(), Exit::Save);
        t.begin_save(0.0);
        assert_eq!(t.exit(), Exit::Stay);
        assert!(t.leaving(), "frei, bevor die Antwort da ist");
        t.lost(Failed::Save);
        assert_eq!(t.exit(), Exit::Stay);
        assert!(!t.leaving(), "bleibt nach einem Fehler gesperrt");
        // Es kam gar nicht in Gang, etwa ohne Ordner.
        t.leave();
        assert_eq!(t.exit(), Exit::Save);
        t.stay();
        assert!(!t.leaving());
    }

    /// Es zählt das Speichern vom Beenden, nicht ein F5 kurz davor.
    #[test]
    fn leaving_waits_for_its_own_save() {
        for (first, own, exit) in [(true, false, Exit::Stay), (false, true, Exit::Quit)] {
            let mut t = Tasks::default();
            t.begin_save(0.0);
            t.leave();
            assert_eq!(t.exit(), Exit::Save);
            t.begin_save(0.0);
            t.end_save(first);
            assert_eq!(t.exit(), Exit::Stay);
            t.end_save(own);
            assert_eq!(t.exit(), exit);
        }
        // Ein früheres F5 gelang, dieses Speichern kam nicht in Gang.
        let mut t = Tasks::default();
        t.begin_save(0.0);
        t.end_save(true);
        t.leave();
        assert_eq!(t.exit(), Exit::Save);
        t.stay();
        assert_eq!(t.exit(), Exit::Stay);
    }

    /// Ohne Sim-Thread käme auf keinen Befehl je eine Antwort.
    #[test]
    fn nothing_starts_without_the_simulation() {
        let mut t = Tasks::default();
        assert_eq!(t.obstacle(), None);
        t.begin_save(0.0);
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
        t.end_jump();
        for change in [Change::Island(3), Change::Load { running: true }] {
            t.begin_change(change);
            assert!(t.closed().is_some() && t.obstacle() == t.closed(), "{change:?}");
            t.end_change();
            assert_eq!((t.closed(), t.obstacle()), (None, None));
        }
    }
}
