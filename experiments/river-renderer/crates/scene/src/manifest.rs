//! `manifest.json` als Rust-Typen. Was der Renderer nicht auswertet
//! (`source`, `calibration`, `ambient`, `orbit`), bleibt als JSON-Wert
//! erhalten; unbekannte Schlüssel werden ignoriert.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{FORMAT, SceneError, VERSION};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub source: serde_json::Value,
    pub world: World,
    pub camera: Camera,
    #[serde(default)]
    pub light: Light,
    #[serde(default)]
    pub calibration: serde_json::Value,
    pub buffers: BTreeMap<String, BufferDesc>,
    #[serde(default)]
    pub meshes: BTreeMap<String, MeshDesc>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct World {
    #[serde(default)]
    pub seed: i64,
    #[serde(default)]
    pub year: f64,
    /// Gitter n×n, row-major, `idx = j*n + i`.
    pub n: usize,
    pub world_size: f32,
    /// Sim-Einheiten, vor `height_scale`.
    pub sea_level: f32,
    /// Welt-Y = Sim-Höhe × `height_scale`.
    pub height_scale: f32,
    #[serde(default)]
    pub height_floor: f32,
    #[serde(default)]
    pub height_ceiling: f32,
    /// Welt-Koordinate der Zelle (i, j): x = origin[0] + i·cell, z = origin[1] + j·cell.
    pub grid_origin: [f32; 2],
    pub cell: f32,
    #[serde(default)]
    pub axes: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Camera {
    /// 4×4 spaltenweise (Godot `Transform3D` als Matrix): Kamera → Welt.
    pub world_from_camera: [f32; 16],
    pub fov_y_deg: f32,
    /// Godots Projektionsmatrix (spaltenweise, OpenGL-Tiefe −1…1), nur zur Kontrolle.
    #[serde(default)]
    pub projection: Option<[f32; 16]>,
    pub near: f32,
    pub far: f32,
    /// Pixel des gespeicherten `godot.png`.
    pub viewport: [u32; 2],
    #[serde(default)]
    pub render_scale: f32,
    #[serde(default)]
    pub quality: String,
    #[serde(default)]
    pub orbit: serde_json::Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Light {
    /// Zeigt ZUR Sonne, Weltkoordinaten.
    pub sun_direction: [f32; 3],
    /// RGB oder RGBA (Godot `Color`); gelesen werden die ersten drei.
    pub sun_color: Vec<f32>,
    pub sun_energy: f32,
    #[serde(default)]
    pub ambient: serde_json::Value,
}

impl Light {
    pub fn sun_rgb(&self) -> [f32; 3] {
        let c = &self.sun_color;
        [0, 1, 2].map(|k| c.get(k).copied().unwrap_or(1.0))
    }

    /// Umgebungslicht: `ambient.color` × `ambient.energy` (linear).
    pub fn ambient_rgb(&self) -> [f32; 3] {
        let num = |v: &serde_json::Value, or: f64| v.as_f64().unwrap_or(or) as f32;
        let energy = num(&self.ambient["energy"], 0.7);
        [0, 1, 2].map(|k| num(&self.ambient["color"][k], 0.57) * energy)
    }
}

impl Light {
    /// Die feste Welt-Sonne aus `game/scripts/Lighting.gd` (`SUN_*`). Der Renderer
    /// liest davon nur die Richtung, Farbe und Energie rechnet seine Atmosphäre.
    pub fn godot() -> Light {
        let (azimuth, elevation) = ((-50.0f32).to_radians(), 26.0f32.to_radians());
        Light {
            sun_direction: [elevation.cos() * azimuth.sin(), elevation.sin(), elevation.cos() * azimuth.cos()],
            sun_color: vec![1.0, 0.79, 0.56],
            sun_energy: 2.7,
            ambient: serde_json::Value::Null,
        }
    }
}

impl Camera {
    /// Blick von Süden auf die ganze Welt, für Szenen ohne Kamera (live setzt sie das
    /// Spiel). `ground`: Welt-Y, auf die sie zielt.
    pub fn overview(world: &World, ground: f32) -> Camera {
        let d = world.world_size;
        Camera {
            world_from_camera: crate::synth::look_at([0.0, ground + 0.55 * d, 0.75 * d], [0.0, ground, 0.0]),
            fov_y_deg: 50.0,
            projection: None,
            near: 0.05,
            far: 10.0 * d,
            viewport: [1920, 1080],
            render_scale: 1.0,
            quality: String::new(),
            orbit: serde_json::Value::Null,
        }
    }
}

impl Default for Light {
    fn default() -> Self {
        Light {
            sun_direction: [0.4, 0.7, 0.3],
            sun_color: vec![1.0, 0.96, 0.9],
            sun_energy: 1.0,
            ambient: serde_json::Value::Null,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BufferDesc {
    pub file: String,
    pub dtype: String,
    pub shape: Vec<usize>,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub desc: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MeshDesc {
    /// Attributname (`position`, `color`, …) → Puffername.
    pub attributes: BTreeMap<String, String>,
    pub indices: String,
    #[serde(default)]
    pub desc: String,
}

impl Manifest {
    /// Liest und prüft Format und Version VOR dem Schema: ein Manifest einer
    /// anderen Version soll als Versionsfehler auffallen, nicht als
    /// fehlender Schlüssel.
    pub fn read(path: &Path) -> Result<Manifest, SceneError> {
        let text =
            std::fs::read_to_string(path).map_err(|e| SceneError::Io { path: path.into(), reason: e.to_string() })?;
        let json_err = |e: serde_json::Error| SceneError::Json { path: path.into(), reason: e.to_string() };
        let value: serde_json::Value = serde_json::from_str(&text).map_err(json_err)?;
        let format = value.get("format").and_then(|v| v.as_str()).unwrap_or("");
        if format != FORMAT {
            return Err(SceneError::Format { found: format.into() });
        }
        let version = value.get("version").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        if version != VERSION {
            return Err(SceneError::Version { found: version, expected: VERSION });
        }
        // Aus dem Text, nicht aus `value`: Fehler nennen dann Zeile und Spalte.
        serde_json::from_str(&text).map_err(json_err)
    }
}
