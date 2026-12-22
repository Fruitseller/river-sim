//! Der einzige Weg vom Hauptthread zur Welt: Befehle hinein, Pakete heraus.
//!
//! VORLÄUFIG hier: Diese Typen ziehen nach `crates/sim`, sobald die Brücke zur
//! Swift-Simulation steht (LIVE_PLAN.md § 1). Bis dahin beantwortet sie die
//! Attrappe (`mock.rs`).

use std::sync::Arc;

/// Beide Aufrufe kehren sofort zurück.
pub trait WorldSource {
    fn send(&mut self, command: Command);
    fn try_recv(&mut self) -> Option<Packet>;
}

/// Werkzeuge in der Reihenfolge von `SimCore.BrushTool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code, reason = "M1 kennt Anheben und Absenken, der Rest folgt mit M4")]
pub enum Tool {
    Raise,
    Lower,
    Smooth,
    Flatten,
    Roughen,
    Pickaxe,
}

/// Ein Pinseleinsatz. Ort und Radius in Welteinheiten, die Stärke ist schon mit der
/// Zeit verrechnet (× min(Δt, 0,05) × 60 wie in Godot).
#[derive(Clone, Copy, Debug)]
pub struct Dab {
    pub tool: Tool,
    pub x: f32,
    pub z: f32,
    pub radius: f32,
    pub strength: f32,
    /// Zielhöhe in Sim-Einheiten, nur fürs Einebnen.
    #[allow(dead_code, reason = "Einebnen folgt mit M4")]
    pub target: f32,
}

#[derive(Clone, Copy, Debug)]
pub enum Command {
    /// Jahre je Sekunde, 0 = Pause. Takt und Deckel je Schritt liegen hinter der Quelle.
    Rate(f64),
    /// Ab hier beginnt kein Zeitrafferschritt.
    StrokeBegin,
    Dab(Dab),
    /// Abfluss neu, danach ein Paket mit `Trigger::Settled`.
    StrokeEnd,
    /// Volles Paket anfordern; mehrere offene Anforderungen fallen zusammen.
    RequestFull,
}

/// Welcher Stand welcher Welt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stamp {
    /// Steigt bei Neu und Laden.
    pub world: u32,
    /// Steigt mit jeder Änderung.
    pub state: u64,
    pub year: f64,
}

/// Wie `SimRender.FrameTrigger`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code, reason = "Sprünge folgen mit M5")]
pub enum Trigger {
    Settled,
    JumpChunk,
    Timelapse,
    Stroke,
}

#[allow(dead_code, reason = "Höhe und Auslöser liest erst die Verschiebung (M2)")]
#[allow(clippy::large_enum_variant, reason = "ein paar Pakete je Sekunde")]
pub enum Packet {
    /// Je Takt und Pinsel-Nachzug: Sim-Höhe, n×n, row-major.
    Fast { stamp: Stamp, trigger: Trigger, heights: Arc<[f32]> },
    /// Auf `RequestFull` und unaufgefordert als erstes Paket einer Welt; alle Puffer
    /// aus EINEM Stand.
    Full { stamp: Stamp, trigger: Trigger, scene: scene::Scene },
    /// Klartext; die Welt läuft weiter.
    Error(String),
}
