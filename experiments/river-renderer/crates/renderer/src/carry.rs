//! Was auf der GPU von einem Weltstand zum nächsten reist. Der alte Renderer gibt es heraus
//! (`Renderer::carry`), der neue bekommt es beim Bau (`Renderer::following`). Je Teil ein Feld,
//! das sein Modul füllt und liest; es hält vor allem Griffe auf Texturen und Puffer des Vorgängers,
//! kopiert nichts auf die CPU und lässt sie spätestens nach dem ersten Bild des neuen los.
//!
//! Großer CPU-Zustand reist im Worker mit der Szene. Hier liegen nur die Bezugshöhe (`GroundCarry`) und die Eingänge
//! der Form (`ShapeCarry`), beide geteilt und unveränderlich, dazu die Quellen der Gischt und das laufende Wasser (`live`).

use crate::fields::past_water::WaterCarry;
use crate::fields::relief::BoulderCarry;
use crate::fields::rest::GroundCarry;
use crate::fields::synth::ShapeCarry;
use crate::passes::vegetation::FloraCarry;

#[derive(Clone)]
pub struct Carry {
    /// Welt des Vorgängers; passt sie nicht (`fits`), beginnt der neue Renderer von vorn.
    world: scene::World,
    pub flora: Option<FloraCarry>,
    /// Für den Übergang der Form, s. `fields::rest`.
    pub ground: Option<GroundCarry>,
    /// Spiegel und Ufer, s. `fields::past_water`.
    pub water: Option<WaterCarry>,
    /// Quellen der Gischt; sie klingen beim Übergang aus.
    pub spray: Vec<scene::channel::Emitter>,
    /// Wasser, das nach einem Strich noch unterwegs ist.
    pub live: Option<crate::fields::live::Changes>,
    /// Rinnen und Grate: Sie bleiben, wo die Sim stillstand.
    pub shape: Option<ShapeCarry>,
    pub boulders: Option<BoulderCarry>,
}

impl Carry {
    pub(crate) fn of(world: &scene::World) -> Carry {
        Carry {
            world: world.clone(),
            flora: None,
            ground: None,
            water: None,
            spray: Vec::new(),
            live: None,
            shape: None,
            boulders: None,
        }
    }

    /// Derselbe Ausschnitt, nicht früher. Ob es dieselbe Welt ist (Neu, Laden), weiß nur der Aufrufer.
    pub(crate) fn fits(&self, world: &scene::World) -> bool {
        self.world.n == world.n && self.world.world_size == world.world_size && self.world.year <= world.year
    }

    /// Sim-Jahre vom Vorgänger bis `world`.
    pub fn years(&self, world: &scene::World) -> f32 {
        (world.year - self.world.year) as f32
    }
}
