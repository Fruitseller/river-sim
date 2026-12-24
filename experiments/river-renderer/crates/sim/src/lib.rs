//! Die laufende Welt für das Spiel (`docs/LIVE_PLAN.md` § 1.2, § 2.1): der
//! Hauptthread schickt [`Command`]s und holt [`Packet`]s ab, gerechnet wird auf
//! einem eigenen Thread. Ohne Feature hängt die Crate nicht an Swift, das Spiel
//! kann [`WorldSource`] also auch mit einer Attrappe erfüllen. Mit dem Feature
//! `bridge` rechnet [`LiveWorld`] die echte Simulation.

#[cfg(feature = "bridge")]
mod bridge;
#[cfg(any(feature = "bridge", test))]
mod engine;

#[cfg(feature = "bridge")]
pub use bridge::{LiveWorld, build_scene, build_scene_with};

use std::path::PathBuf;
use std::sync::Arc;

/// Einziger Weg vom Hauptthread zur Welt. `send` und `try_recv` kehren sofort zurück.
pub trait WorldSource {
    fn send(&mut self, command: Command);
    /// Pakete kommen in der Reihenfolge der Weltstände an.
    fn try_recv(&mut self) -> Option<Packet>;
    /// Vor dem Beenden: schreibt jeden noch unbeantworteten [`Command::Save`] zu Ende,
    /// ein laufender Sprung bricht dafür ab. Wartet nur, wenn es einen gibt. Rückgabe:
    /// Klartext jedes gescheiterten. Danach ist die Welt tot. Wer es nicht ruft, bekommt
    /// dasselbe beim `Drop`, Fehler dann nur auf stderr.
    fn quit(&mut self) -> Vec<String> {
        Vec::new()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Jahre je Sekunde, 0 = Pause. Takt (0,25 s) und Deckel (240 J. je Schritt)
    /// liegen im Sim-Thread. Ein Schritt, der schon rechnet, kommt nach einer 0 noch an; jede 0
    /// beantwortet [`Packet::Halted`].
    Rate(f64),
    /// Beginn eines Strichs. In der Pause und im Sprung ruht bis [`Command::StrokeEnd`]
    /// alles andere, auch volle Pakete: der Thread rechnet nur Hiebe, die Höhe fließt. Der
    /// Zeitraffer läuft weiter. Wartende Hiebe wirken vor seinem nächsten Schritt und gehen davor
    /// als eigenes `Fast` hinaus, s. [`Trigger::Stroke`].
    StrokeBegin,
    /// Wirkt nur innerhalb eines Strichs. Neu und Laden beenden ihn: Hiebe, die
    /// noch der alten Welt galten, verfallen. Wartende Hiebe geben EIN `Fast`.
    Dab(Dab),
    /// Abfluss neu (im Strich bleibt er alt), danach ein `Fast` mit [`Trigger::Settled`]
    /// samt neuem Seespiegel und Fließweg. Im Zeitraffer ohne beide: dort rechnet sie der
    /// nächste Schritt.
    StrokeEnd,
    /// Mehrere offene Anforderungen fallen zu EINER zusammen. Hält ein Strich die Welt an,
    /// wartet sie auf dessen Ende.
    RequestFull,
    /// Neue Welt. Der Zeitraffer läuft in seinem Tempo weiter, ein Sprung endet
    /// (Godot führte ihn auf der neuen Insel fort). Seed: [`next_seed`].
    Generate { seed: u32 },
    /// Ersetzt die Welt durch einen Spielstand, hält Zeitraffer und Sprung an.
    /// Bei Fehler (auch: anderes Gitter, laufender Sprung) bleibt die alte. Die
    /// nächste Insel folgt weiter aus dem Seed der Sitzung, nicht dem geladenen.
    Load(PathBuf),
    /// Schreibt den Spielstand, Antwort: [`Packet::Saved`] oder [`Failed::Save`].
    /// Im Sprung ein Fehler, außer beim Beenden, s. [`WorldSource::quit`].
    Save(PathBuf),
    /// So viele Jahre so schnell wie möglich, in Stücken zu 2.000. Jedes Stück
    /// meldet ein `Fast` mit [`Trigger::JumpChunk`], das letzte [`Trigger::JumpEnd`].
    /// Ein weiterer Sprung verfällt, solange einer läuft (Doppelklick).
    Jump(f64),
    /// Beendet den Sprung nach dem laufenden Stück mit einem [`Trigger::JumpEnd`].
    CancelJump,
}

/// Seed der nächsten Insel, wie `Main.gd::_regen`. Das Spiel führt den Seed der
/// Sitzung selbst; Laden ändert ihn nicht.
pub fn next_seed(seed: u32) -> u32 {
    ((u64::from(seed) * 16807 + 1) % 2_147_483_647) as u32
}

/// Ein Pinseleinsatz. Was `Main.gd` dazu tut, macht hier das Spiel:
/// - Stärke schon mit der Zeit verrechnet (Stärke × min(Δt, 0,05) × 60).
/// - Außer [`Tool::Pickaxe`]: Einzelhiebe mit Stärke × 1,5 ohne Zeit, einer am Anfang
///   des Strichs, dann alle 1,5 Zellen entlang des Wegs. Stillhalten gräbt nicht.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dab {
    pub tool: Tool,
    /// Welteinheiten, Weltmitte = (0, 0).
    pub x: f32,
    pub z: f32,
    pub radius: f32,
    pub strength: f32,
    /// Nur für [`Tool::Flatten`]: Sim-Höhe unter dem Zeiger am Anfang des Strichs.
    pub target: f32,
}

/// Werte wie `SimCore.BrushTool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Raise = 0,
    Lower = 1,
    Smooth = 2,
    Flatten = 3,
    Roughen = 4,
    Pickaxe = 5,
}

/// Welcher Weltstand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stamp {
    /// Steigt bei Neu und Laden.
    pub world: u32,
    /// Steigt mit jeder Änderung, auch über Welten hinweg.
    pub state: u64,
    pub year: f64,
}

/// Was den Stand ausgelöst hat, bis auf `JumpEnd` mit den Werten von `SimRender.FrameTrigger`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// Ende eines Strichs samt seinen letzten Hieben, oder eine neue Welt.
    Settled = 0,
    JumpChunk = 1,
    Timelapse = 2,
    /// Nur Hiebe, keine Jahre. Umgekehrt trägt kein Schritt und kein volles Paket Hiebe, die nicht
    /// schon in einem `Fast` davor steckten: Der Unterschied zum vorigen Paket ist Handarbeit.
    Stroke = 3,
    /// Ein Zeitsprung ist zu Ende, durchgelaufen oder abgebrochen. Für sich, weil auch im Sprung ein
    /// Strich enden kann: Dessen `Settled` darf nicht als Ende des Sprungs gelten.
    JumpEnd = 4,
}

/// Was mit einem [`Packet::Error`] endet. Alles andere läuft weiter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    /// Nur ein Hieb, ein Abfluss, ein `Fast` oder ein unsinniger Befehl fiel aus.
    Part,
    /// Ein volles Paket. Wer es noch braucht, fordert es neu an.
    Full,
    /// Das `Fast` mit [`Trigger::JumpEnd`]: Der Sprung ist zu Ende, nur sein Stand kam nicht an.
    Jump,
    /// Ein Schritt: Zeitraffer und Sprung stehen.
    Step,
    /// Neu oder Laden, die alte Welt bleibt.
    World,
    /// Speichern.
    Save,
    /// Der Sim-Thread: Es kommt nichts mehr.
    Thread,
}

// Ein paar Pakete je Sekunde: 600 Byte mehr je `Fast` sind egal.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum Packet {
    /// Je Takt und je Pinsel-Nachzug. n×n, row-major, Sim-Höhe. `filled` ist der
    /// Seespiegel desselben Stands, bitgleich dem Feld `filled` im `Full`. Es kommt nur
    /// mit dem `Fast` auf [`Command::StrokeEnd`] außerhalb des Zeitraffers, sonst `None`. Ebenso `fields`, sonst
    /// leer: weitere Felder des Stands, dieselben Puffer wie im `Full` (`sim_receiver`,
    /// `sim_area`; Liste: `STROKE_FIELDS` in `bridge.rs`).
    Fast { stamp: Stamp, trigger: Trigger, heights: Arc<[f32]>, filled: Option<Arc<[f32]>>, fields: Vec<scene::Buffer> },
    /// Alles aus EINEM Weltstand, auf [`Command::RequestFull`]. Außerdem ohne
    /// Anforderung das ERSTE Paket jeder Welt (Start, Neu, Laden). `trigger` sagt nur, was den
    /// Stand zuletzt geändert hat: Nach einem Sprung steht dort `JumpEnd`, bis die nächste
    /// Änderung kommt. Dass ein Sprung zu Ende ist, meldet allein das `Fast`.
    Full { stamp: Stamp, trigger: Trigger, scene: scene::Scene },
    /// Antwort auf [`Command::Rate`] mit 0: Der Zeitraffer hält, alle seine Schritte kamen davor.
    Halted,
    /// Spielstand geschrieben, Größe in Bytes.
    Saved { path: PathBuf, bytes: usize },
    /// Klartext für die Anzeige; die Welt läuft weiter.
    Error(Failed, String),
}
