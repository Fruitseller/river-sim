//! Schreibt eine Folge von Weltständen als Ordner, die `Scene::load` liest. Je Ordner alle Felder der
//! Brücke: der Sim-Teil eines Exports und die Frame-Felder (Masken, Wasserfeld, Farben,
//! Höhenbänder), mehr als `Packet::Full` trägt. Ein Spielstand entsteht nicht, die Kamera ist ein
//! Platzhalter (außer mit `--views`). `folge.json` nennt die Stände der Reihe nach mit Jahr und Fingerabdruck
//! (nur je Maschine vergleichbar).
//!
//! ```sh
//! cargo run --release -p sim --features bridge --example record -- <ordner> \
//!     [--seed 1337] [--year 20000] [--gaps 15,45,60,120,240] [--step 15] [--settle 500] [--views 1] \
//!     [--world welt.rsworld]
//! ```
//!
//! `--world`: beginnt mit diesem Spielstand statt einer neuen Welt. Ohne `--year` und `--gaps`
//! entsteht genau ein Ordner mit seinen Feldern. Geburtsjahre der Mäander stehen nicht in der Datei.
//!
//! `--views 1`: nur den ersten Stand, dreimal als `<seed>-nah`, `-tal` und `-diorama` mit der
//! Abnahmekamera des Namens. Das sind die Exporte, die `scripts/shots.sh` und die Fahrten in
//! `paths/` lesen. Die Kameras sind auf Seed 1337 im Jahr 20.000 gestellt.
//!
//! `--gaps`: Jahre zwischen den Ständen. `--step`: Jahre je Schritt dazwischen; 15 ist
//! ein Takt bei 60 J./s. Wie im Spiel folgt auf jeden Schritt ein Frame: daran hängt
//! das Gedächtnis der Waldmaske (Wald wächst langsam nach).
//! `water`, `color`, `surface`, `cover`, `protect` und `forest` hängen damit an allen
//! früheren Frames. Dieselbe Folge entsteht nur mit derselben Vorgeschichte, also denselben
//! Schaltern; der Fingerabdruck in `folge.json` deckt diese sechs Felder NICHT ab.
//!
//! `--settle`: so viele Jahre vor dem ersten Stand laufen schon in kleinen Schritten,
//! davor in 2000ern; beim Wechsel springt die Welt nach. Dort und alle 1000 Jahre danach
//! koppelt der Mäandergürtel in EINEM Schritt neu ans Flussnetz
//! (`meanderBeltCouplingYears`). Mit 500 liegt das außerhalb der Folge. Die Folge ÜBER
//! eine Kopplung (vier Stände davor, der vierte unmittelbar; einer danach, zwei später):
//!
//! ```sh
//! cargo run --release -p sim --features bridge --example record -- <ordner> \
//!     --year 19955 --settle 955 --gaps 15,15,15,15,60,240
//! ```
//!
//! Was die Kopplung ändert, beschreibt `crates/sim/README.md`.

use std::path::PathBuf;

use anyhow::{Context, bail};
use scene::Scene;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let usage =
        "Aufruf: record <ordner> [--seed …] [--year …] [--gaps …] [--step …] [--settle …] [--views 1] [--world …]";
    let out = PathBuf::from(args.next().context(usage)?);
    let (mut seed, mut year, mut gaps, mut tick) = (None, None, None, 15.0f64);
    let (mut settle, mut views, mut saved) = (500.0f64, false, None::<PathBuf>);
    while let Some(flag) = args.next() {
        let value = args.next().with_context(|| format!("{flag} ohne Wert"))?;
        match flag.as_str() {
            "--seed" => seed = Some(value.parse()?),
            "--year" => year = Some(value.parse()?),
            "--gaps" => gaps = Some(value.split(',').map(str::parse).collect::<Result<_, _>>()?),
            "--step" => tick = value.parse()?,
            "--settle" => settle = value.parse()?,
            "--views" => views = value != "0",
            "--world" => saved = Some(value.into()),
            _ => bail!("unbekannter Schalter {flag}"),
        }
    }
    anyhow::ensure!(tick > 0.0, "--step muss positiv sein");
    anyhow::ensure!(seed.is_none() || saved.is_none(), "--seed gilt nicht neben --world, der Stand hat einen");

    let (mut world, start, steps) = match saved {
        Some(path) => {
            let world = simbridge::World::open(&path)?;
            let year = world.year();
            (world, year, vec![])
        }
        None => {
            let mut world = simbridge::World::new(seed.unwrap_or(1337))?;
            world.recompute_flow()?; // wie das Spiel nach dem Erzeugen
            (world, 20_000.0, vec![15.0, 45.0, 60.0, 120.0, 240.0])
        }
    };
    let (seed, year, gaps): (_, f64, Vec<f64>) = (world.seed(), year.unwrap_or(start), gaps.unwrap_or(steps));
    let timelapse = |world: &mut simbridge::World, years: f64| -> anyhow::Result<()> {
        let end = world.year() + years;
        while end - world.year() > 1e-6 {
            world.step(tick.min(end - world.year()))?;
            world.prepare_frame()?;
        }
        Ok(())
    };
    anyhow::ensure!(year >= world.year(), "--year {year} liegt vor dem Stand der Welt, Jahr {}", world.year());
    settle = settle.clamp(0.0, year - world.year());
    while year - settle - world.year() > 1e-6 {
        world.step((year - settle - world.year()).min(2000.0))?;
    }
    timelapse(&mut world, settle)?;

    let names: Vec<&str> = simbridge::fields().iter().map(|f| f.name).collect();
    if views {
        let mut scene = sim::build_scene_with(&mut world, &names).map_err(anyhow::Error::msg)?;
        for (name, orbit) in VIEWS {
            scene.manifest.camera = view_camera(&scene, orbit)?;
            let dir = out.join(format!("{seed}-{name}"));
            scene.save(&dir)?;
            println!("{}", dir.display());
        }
        return Ok(());
    }
    let mut sequence = Vec::new();
    for gap in std::iter::once(0.0).chain(gaps) {
        timelapse(&mut world, gap)?;
        let scene = sim::build_scene_with(&mut world, &names).map_err(anyhow::Error::msg)?;
        let name = format!("{seed}-{:06.0}", world.year());
        let dir = out.join(&name);
        scene.save(&dir)?;
        Scene::load(&dir)?;
        println!("{}", dir.display());
        let fingerprint = format!("{:016x}", world.fingerprint()?);
        sequence.push(serde_json::json!({ "ordner": name, "jahr": world.year(), "fingerabdruck": fingerprint }));
    }
    let sequence = serde_json::json!({ "seed": seed, "schritt_jahre": tick, "staende": sequence });
    std::fs::write(out.join("folge.json"), serde_json::to_string_pretty(&sequence)?)?;
    Ok(())
}

/// Abnahmekameras: Ziel x und z, Abstand, Gier, Nick (rad), wie `rr --orbit`.
const VIEWS: [(&str, [f32; 5]); 3] = [
    ("nah", [17.0, 10.0, 16.0, 0.0, 0.55]),
    ("tal", [-37.467, 2.425, 30.0, -1.0075, 0.4]),
    ("diorama", [9.509, 19.364, 54.433, 0.7, 0.62]),
];

fn view_camera(scene: &Scene, [x, z, dist, yaw, pitch]: [f32; 5]) -> anyhow::Result<scene::Camera> {
    let w = &scene.manifest.world;
    let cell = |p: f32, o: f32| (((p - o) / w.cell).round().max(0.0) as usize).min(w.n - 1);
    let ground = scene.buffer("heights")?.f32s()?[cell(z, w.grid_origin[1]) * w.n + cell(x, w.grid_origin[0])];
    let y = ground.max(w.sea_level) * w.height_scale;
    let flat = dist * pitch.cos();
    let eye = [x + flat * yaw.sin(), y + dist * pitch.sin(), z + flat * yaw.cos()];
    Ok(scene::Camera {
        world_from_camera: scene::synth::look_at(eye, [x, y, z]),
        fov_y_deg: 55.0,
        near: 0.05,
        far: 1000.0,
        viewport: [3456, 2104],
        render_scale: 1.0,
        quality: String::new(),
        orbit: serde_json::json!({ "target": [x, y, z], "dist": dist, "yaw": yaw, "pitch": pitch }),
    })
}
