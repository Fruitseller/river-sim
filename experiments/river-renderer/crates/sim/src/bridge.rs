//! [`LiveWorld`]: der Sim-Thread über der Swift-Brücke, und der Bau der Szene aus
//! der laufenden Welt.

use std::path::Path;
use std::sync::Arc;

use scene::{Buffer, Camera, DType, Light, Scene};
use simbridge::{ElementType, World};

use crate::engine::{Backend, Result, Water, Worker};
use crate::{Command, Dab, Packet, Tool, WorldSource};

/// Felder des vollen Pakets: alles, was `renderer` und `scene` lesen
/// (`docs/LIVE_PLAN.md` § 2.2 und 2.4), dazu `sim_meander_born` zum Einblenden neuer
/// Arme (README § Der Sprung alle 1000 Jahre).
const FIELDS: &[&str] = &[
    "heights",
    "filled",
    "bands",
    "water",
    "color",
    "surface",
    "cover",
    "flow",
    "protect",
    "forest",
    "plume",
    "sim_area",
    "sim_receiver",
    "sim_disturb",
    "sim_barAge",
    "sim_rain",
    "sim_temperature",
    "sim_ice",
    "sim_veg",
    "sim_vegClass",
    "sim_flowWeight",
    "sim_lithErodeK",
    "sim_riparian",
    "sim_lithBed",
    "sim_lithProvince",
    "sim_meander_cell",
    "sim_meander_discharge",
    "sim_meander_strip_starts",
    "sim_meander_width",
    "sim_meander_born",
    "sim_oxbow_cell",
    "sim_oxbow_strip_starts",
    "sim_oxbow_age",
];

/// `fields` im `Fast` am Ende eines Strichs. Nur Namen mit `sim_`: die anderen brauchen
/// `prepare_frame`, das kostet so viel wie ein volles Paket.
const STROKE_FIELDS: &[&str] = &["sim_receiver", "sim_area"];

/// Die echte Simulation hinter [`WorldSource`]. `Drop` wartet nur ein offenes
/// Speichern ab, das Spiel kann also jederzeit enden, auch während der Erzeugung.
pub struct LiveWorld(Worker);

impl LiveWorld {
    /// Kehrt sofort zurück; die Welt entsteht samt Einlauf auf dem Sim-Thread, ihr
    /// `Full` ist das erste Paket.
    pub fn start(seed: u32) -> LiveWorld {
        Self::with_grid(seed, 0, None)
    }

    /// Kleinere oder kürzer eingelaufene Welt für Tests, s. [`World::with_grid`].
    pub fn with_grid(seed: u32, n: i32, settle_years: Option<f64>) -> LiveWorld {
        LiveWorld(Worker::spawn(move || {
            let mut world = World::with_grid(seed, n, settle_years).map_err(text)?;
            // Nach dem Erzeugen immer: Ohne diesen Nachzug altert dieselbe Welt anders.
            world.recompute_flow().map_err(text)?;
            Ok(Bridge { world, settle_years })
        }))
    }

    /// Beginnt mit einem Spielstand; das Gitter bestimmt die Datei. Liest sie gleich
    /// hier (Zehntelsekunden, die Welt entsteht nicht neu): Ein Fehler kommt an, bevor
    /// es ein Fenster gibt, und es läuft keine fremde Welt an.
    pub fn load(path: &Path) -> Result<LiveWorld> {
        let world = World::open(path).map_err(text)?;
        Ok(LiveWorld(Worker::spawn(move || Ok(Bridge { world, settle_years: None }))))
    }
}

impl WorldSource for LiveWorld {
    fn send(&mut self, command: Command) {
        self.0.send(command);
    }

    fn try_recv(&mut self) -> Option<Packet> {
        self.0.try_recv()
    }

    fn quit(&mut self) -> Vec<String> {
        self.0.quit()
    }
}

struct Bridge {
    world: World,
    settle_years: Option<f64>,
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

impl Backend for Bridge {
    fn generate(&mut self, seed: u32) -> Result<()> {
        self.world.generate(seed, self.settle_years).map_err(text)?;
        self.world.recompute_flow().map_err(text)
    }

    fn load(&mut self, path: &Path) -> Result<()> {
        let (n, own) = (simbridge::saved_grid_size(path).map_err(text)?, self.world.grid_size());
        if n != own {
            return Err(format!("Der Spielstand hat ein Gitter von {n}×{n} Zellen, das Spiel rechnet {own}×{own}"));
        }
        // Andere Weltgröße auf gleichem Gitter hieße andere Zellgröße, also andere Physik.
        // Die Toleranz deckt nur Rundung.
        let (size, own) = (simbridge::saved_world_size(path).map_err(text)?, self.world.world_size());
        if (size - own).abs() > 1e-5 * own {
            return Err(format!("Der Spielstand ist {size:.3} Welteinheiten groß, das Spiel rechnet {own:.3}"));
        }
        self.world.load(path).map_err(text)
    }

    fn save(&mut self, path: &Path) -> Result<usize> {
        self.world.save(path).map_err(text)
    }

    fn step(&mut self, years: f64) -> Result<()> {
        self.world.step(years).map_err(text)
    }

    fn dab(&mut self, dab: &Dab) -> Result<()> {
        let tool = match dab.tool {
            Tool::Raise => simbridge::Tool::Raise,
            Tool::Lower => simbridge::Tool::Lower,
            Tool::Smooth => simbridge::Tool::Smooth,
            Tool::Flatten => simbridge::Tool::Flatten { target: dab.target.into() },
            Tool::Roughen => simbridge::Tool::Roughen,
            Tool::Pickaxe => simbridge::Tool::Pickaxe,
        };
        self.world.brush(tool, dab.x.into(), dab.z.into(), dab.radius.into(), dab.strength.into()).map_err(text)
    }

    fn recompute_flow(&mut self) -> Result<()> {
        self.world.recompute_flow().map_err(text)
    }

    fn year(&self) -> f64 {
        self.world.year()
    }

    fn heights(&self) -> Result<Arc<[f32]>> {
        self.world.field("sim_h").map(Arc::from).map_err(text)
    }

    fn water(&self) -> Result<Water> {
        Ok(Water {
            // Quelle von `filled`, aber ohne `prepare_frame` lesbar.
            filled: Some(self.world.field("sim_waterLevel").map(Arc::from).map_err(text)?),
            fields: STROKE_FIELDS.iter().map(|name| buffer(&self.world, name)).collect::<Result<_>>()?,
        })
    }

    fn scene(&mut self) -> Result<Scene> {
        build_scene(&mut self.world)
    }
}

/// Die Szene zum jetzigen Weltstand, wie der Export sie auf die Platte schriebe, nur
/// mit den Feldern, die der Renderer liest. Kopiert Felder und rechnet den Seespiegel nach
/// (`Scene::from_parts`), kein Gerinne.
/// Kamera: Platzhalter, die setzt das Spiel.
pub fn build_scene(world: &mut World) -> Result<Scene> {
    build_scene_with(world, FIELDS)
}

/// Wie [`build_scene`], mit den genannten Feldern der Brücke.
pub fn build_scene_with(world: &mut World, names: &[&str]) -> Result<Scene> {
    world.prepare_frame().map_err(text)?;
    let n = world.grid_size();
    let mut buffers = Vec::with_capacity(names.len());
    for name in names {
        // Leer heißt: Physik aus oder kein Lauf da. Der Export lässt den Puffer weg.
        buffers.extend(Some(buffer(world, name)?).filter(|b| !b.bytes.is_empty()));
    }
    let edge = world.world_size();
    let description = scene::World {
        seed: world.seed().into(),
        year: world.year(),
        n,
        world_size: edge as f32,
        sea_level: world.sea_level() as f32,
        height_scale: simbridge::height_scale() as f32,
        height_floor: world.height_floor() as f32,
        height_ceiling: simbridge::height_ceiling() as f32,
        grid_origin: [(-0.5 * edge) as f32; 2],
        cell: world.cell_size() as f32,
        axes: "godot".into(),
    };
    let camera = Camera::overview(&description, description.sea_level * description.height_scale);
    Scene::from_parts(description, camera, Light::fixed(), buffers).map_err(text)
}

/// Ein Feld der Brücke als Puffer der Szene.
fn buffer(world: &World, name: &str) -> Result<Buffer> {
    let n = world.grid_size();
    let field = simbridge::fields().iter().find(|f| f.name == name).ok_or(format!("die Brücke kennt {name} nicht"))?;
    let bytes = world.field_bytes(name).map_err(text)?;
    let mut shape =
        if field.is_grid { vec![n, n] } else { vec![bytes.len() / field.element.size() / field.components] };
    if field.components > 1 {
        shape.push(field.components);
    }
    Ok(Buffer {
        name: name.into(),
        dtype: match field.element {
            ElementType::F32 => DType::F32,
            ElementType::I32 => DType::I32,
            ElementType::U32 => DType::U32,
            ElementType::U8 => DType::U8,
        },
        shape,
        bytes,
        // Entscheidet im Renderer über das Texturformat (`format_of`).
        source: if name.starts_with("sim_") { "sim" } else { "frame" }.into(),
        desc: String::new(),
    })
}
