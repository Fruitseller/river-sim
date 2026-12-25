//! Schreibt eine Folge von Weltständen als Ordner, die `Scene::load` liest, und die
//! Unterschiede je Feld dazwischen als Tabelle (`deltas.md`). Je Ordner alle Felder der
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
//! `--deltas <ordner>` rechnet nur `deltas.md` einer fertigen Folge neu, ohne Sim.
//! Was die Kopplung ändert, beschreibt `crates/sim/README.md`.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use scene::{Buffer, DType, Scene};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let usage = "Aufruf: record <ordner> [--seed …] [--year …] [--gaps …] [--step …] [--settle …] [--views 1] [--world …] | --deltas <ordner>";
    let first = args.next().context(usage)?;
    if first == "--deltas" {
        let dir = PathBuf::from(args.next().context(usage)?);
        let sequence: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("folge.json"))?)?;
        let names = sequence["staende"].as_array().context("folge.json ohne staende")?;
        let states: Result<Vec<_>, _> =
            names.iter().map(|s| Scene::load(dir.join(s["ordner"].as_str().unwrap_or_default()))).collect();
        return write_deltas(&dir, &states?);
    }
    let out = PathBuf::from(first);
    let (mut seed, mut year, mut gaps, mut tick) = (1337u32, None, None, 15.0f64);
    let (mut settle, mut views, mut saved) = (500.0f64, false, None::<PathBuf>);
    while let Some(flag) = args.next() {
        let value = args.next().with_context(|| format!("{flag} ohne Wert"))?;
        match flag.as_str() {
            "--seed" => seed = value.parse()?,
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

    let (mut world, start, steps) = match saved {
        Some(path) => {
            let world = simbridge::World::open(&path)?;
            let year = world.year();
            (world, year, vec![])
        }
        None => {
            let mut world = simbridge::World::new(seed)?;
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
    let mut states: Vec<Scene> = Vec::new();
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
        states.push(scene);
    }
    let sequence = serde_json::json!({ "seed": seed, "schritt_jahre": tick, "staende": sequence });
    std::fs::write(out.join("folge.json"), serde_json::to_string_pretty(&sequence)?)?;
    if states.len() > 1 {
        write_deltas(&out, &states)?;
    }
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

fn write_deltas(dir: &Path, states: &[Scene]) -> anyhow::Result<()> {
    let text = format!("{}\n{}", table(states)?, visible(states)?);
    std::fs::write(dir.join("deltas.md"), &text)?;
    println!("\n{text}");
    Ok(())
}

/// Was davon ins Auge fällt, und wie viel an den Flüssen liegt, die ihren Lauf wechseln.
fn visible(states: &[Scene]) -> anyhow::Result<String> {
    const ROWS: [&str; 14] = [
        "Läufe (Zahl)",
        "Läufe (Länge, Zellen)",
        "neuer Lauf (Zellen)",
        "verlassener Lauf (Zellen)",
        "größter Abfluss darin (neu / verlassen, Zellen)",
        "Umgebung davon (% der Fläche)",
        "Höhe: Zellen über 0,001",
        "Höhe: p99 in der Umgebung / sonst",
        "Fluss-Kanal (`water` R) über 64: heller",
        "Fluss-Kanal (`water` R) über 64: dunkler",
        "See-Kanal (`water` G) über 64",
        "Wald (`forest`) über 64: mehr",
        "Wald (`forest`) über 64: weniger",
        "Schutzmaske (`protect`): gewechselt",
    ];
    let mut rows: Vec<String> = ROWS.iter().map(|name| format!("| {name} |")).collect();
    let mut head = String::from("| |");
    for pair in states.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        write!(head, " {:.0} → {:.0} |", a.manifest.world.year, b.manifest.world.year)?;
        let n = a.manifest.world.n;
        let (old, new) = (Course::of(a)?, Course::of(b)?);
        let (old_near, new_near) = (near(n, old.points.iter(), 1.5), near(n, new.points.iter(), 1.5));
        let gone: Vec<_> = old.points.iter().filter(|p| !new_near[p.cell(n)]).collect();
        let fresh: Vec<_> = new.points.iter().filter(|p| !old_near[p.cell(n)]).collect();
        let around = near(n, gone.iter().chain(&fresh).copied(), 3.0);
        let flow = |points: &[&Point]| points.iter().map(|p| p.discharge).fold(0.0, f32::max);

        let change = |name: &str, component: usize| -> anyhow::Result<Vec<f64>> {
            let (a, b) = (a.buffer(name)?, b.buffer(name)?);
            let pick = |b: &Buffer| -> anyhow::Result<Vec<f64>> {
                Ok(values(b)?.into_iter().skip(component).step_by(b.len() / (n * n)).collect())
            };
            Ok(pick(a)?.iter().zip(pick(b)?).map(|(a, b)| b - a).collect())
        };
        // Zahl der Zellen, dahinter der Anteil in der Umgebung.
        let count = |change: &[f64], test: &dyn Fn(f64) -> bool| {
            let hits: Vec<bool> =
                change.iter().zip(&around).filter(|(d, _)| test(**d)).map(|(_, near)| *near).collect();
            let near = hits.iter().filter(|near| **near).count();
            format!("{} ({:.0} %)", hits.len(), 100.0 * near as f64 / hits.len().max(1) as f64)
        };
        let p99 = |change: &[f64], inside: bool| {
            let mut part: Vec<f64> =
                change.iter().zip(&around).filter(|(_, near)| **near == inside).map(|(d, _)| d.abs()).collect();
            part.sort_by(f64::total_cmp);
            part.get(part.len().saturating_sub(1) * 99 / 100).map_or("–".into(), |v| short(*v))
        };
        let height = change("heights", 0)?;
        let (river, lake) = (change("water", 0)?, change("water", 1)?);
        let (forest, protect) = (change("forest", 0)?, change("protect", 0)?);
        let share = 100.0 * around.iter().filter(|near| **near).count() as f64 / around.len() as f64;
        let cells = [
            format!("{} → {}", old.runs, new.runs),
            format!("{:.0} → {:.0}", old.length(), new.length()),
            format!("{:.0}", fresh.len() as f32 * SPACING),
            format!("{:.0}", gone.len() as f32 * SPACING),
            format!("{:.0} / {:.0}", flow(&fresh), flow(&gone)),
            format!("{share:.1}"),
            count(&height, &|d| d.abs() > 0.001),
            format!("{} / {}", p99(&height, true), p99(&height, false)),
            count(&river, &|d| d > 64.0),
            count(&river, &|d| d < -64.0),
            count(&lake, &|d| d.abs() > 64.0),
            count(&forest, &|d| d > 64.0),
            count(&forest, &|d| d < -64.0),
            count(&protect, &|d| d != 0.0),
        ];
        for (row, cell) in rows.iter_mut().zip(cells) {
            write!(row, " {cell} |")?;
        }
    }
    Ok(format!(
        "Neuer und verlassener Lauf: Strecke der Mäanderlinien, die weiter als 1,5 Zellen von \
         jeder Linie des anderen Stands liegt. Umgebung: 3 Zellen darum. In Klammern der Anteil der \
         Zellen, der darin liegt.\n\n{head}\n| --- |{}\n{}\n",
        " ---: |".repeat(states.len() - 1),
        rows.join("\n")
    ))
}

/// Abstand der Punkte, in die eine Linie zerlegt wird, in Zellen.
const SPACING: f32 = 0.25;

struct Point {
    x: f32,
    z: f32,
    discharge: f32,
}

impl Point {
    fn cell(&self, n: usize) -> usize {
        let clamp = |v: f32| (v.round().max(0.0) as usize).min(n - 1);
        clamp(self.z) * n + clamp(self.x)
    }
}

/// Alle Mäanderlinien eines Stands, dicht abgetastet.
struct Course {
    runs: usize,
    points: Vec<Point>,
}

impl Course {
    fn of(scene: &Scene) -> anyhow::Result<Course> {
        let cells = scene.buffer("sim_meander_cell")?.f32s()?;
        let discharge = scene.buffer("sim_meander_discharge")?.f32s()?;
        let starts = scene.buffer("sim_meander_strip_starts")?.indices()?;
        let mut points = Vec::new();
        for run in starts.windows(2) {
            for i in run[0] as usize..(run[1] as usize).saturating_sub(1) {
                let (x, z) = (cells[2 * i], cells[2 * i + 1]);
                let (dx, dz) = (cells[2 * i + 2] - x, cells[2 * i + 3] - z);
                let steps = (dx.hypot(dz) / SPACING).round() as usize;
                points.extend((0..steps).map(|s| {
                    let t = s as f32 / steps as f32;
                    Point { x: x + dx * t, z: z + dz * t, discharge: discharge[i] }
                }));
            }
        }
        Ok(Course { runs: starts.len().saturating_sub(1), points })
    }

    fn length(&self) -> f32 {
        self.points.len() as f32 * SPACING
    }
}

/// Zellen, deren Mitte höchstens `radius` von einem der Punkte entfernt ist.
fn near<'a>(n: usize, points: impl Iterator<Item = &'a Point>, radius: f32) -> Vec<bool> {
    let mut mask = vec![false; n * n];
    let range = |v: f32| (v - radius).ceil().max(0.0) as usize..=((v + radius).max(0.0) as usize).min(n - 1);
    for p in points {
        for j in range(p.z) {
            for i in range(p.x) {
                if (i as f32 - p.x).hypot(j as f32 - p.z) <= radius {
                    mask[j * n + i] = true;
                }
            }
        }
    }
    mask
}

/// Zeile je Feld, Spalte je Abstand: Anteil geänderter Werte in Prozent, dann p99 und
/// Maximum des Betrags der Änderung über ALLE Werte, in der Einheit des Felds.
fn table(states: &[Scene]) -> anyhow::Result<String> {
    let mut out =
        String::from("Je Abstand: geänderte Werte in % · p99 · Maximum der Änderung (Einheit des Felds).\n\n| Feld |");
    for pair in states.windows(2) {
        write!(out, " {:.0} J. |", pair[1].manifest.world.year - pair[0].manifest.world.year)?;
    }
    write!(out, "\n| --- |{}\n", " ---: |".repeat(states.len() - 1))?;
    // Ein Feld kann in einem Stand leer sein und fehlen.
    let names: std::collections::BTreeSet<&String> = states.iter().flat_map(|s| s.buffers.keys()).collect();
    for name in names {
        write!(out, "| `{name}` |")?;
        for pair in states.windows(2) {
            write!(out, " {} |", delta(pair[0].buffers.get(name), pair[1].buffers.get(name))?)?;
        }
        out.push('\n');
    }
    Ok(out)
}

/// Nummern und Klassen: der Abstand zweier Werte sagt nichts.
const LABELS: [&str; 4] = ["sim_receiver", "sim_floodParent", "sim_order", "sim_vegClass"];

fn delta(a: Option<&Buffer>, b: Option<&Buffer>) -> anyhow::Result<String> {
    let (Some(a), Some(b)) = (a, b) else { return Ok("fehlt".into()) };
    if a.shape != b.shape {
        return Ok(format!("{} → {} Einträge", a.rows(), b.rows()));
    }
    let (a_values, b_values) = (values(a)?, values(b)?);
    let mut change: Vec<f64> =
        a_values.iter().zip(&b_values).map(|(a, b)| if a == b { 0.0 } else { (a - b).abs() }).collect();
    let share = 100.0 * change.iter().filter(|d| **d != 0.0).count() as f64 / change.len() as f64;
    if share == 0.0 {
        return Ok("–".into());
    }
    if LABELS.contains(&a.name.as_str()) {
        return Ok(format!("{share:.1}"));
    }
    change.sort_by(f64::total_cmp);
    let (p99, max) = (change[(change.len() - 1) * 99 / 100], change[change.len() - 1]);
    Ok(format!("{share:.1} · {} · {}", short(p99), short(max)))
}

/// Drei geltende Stellen ohne Zehnerpotenz.
fn short(v: f64) -> String {
    if v == 0.0 || !v.is_finite() {
        return format!("{v}");
    }
    let digits = (2 - v.abs().log10().floor() as i32).clamp(0, 6) as usize;
    format!("{v:.digits$}")
}

fn values(b: &Buffer) -> anyhow::Result<Vec<f64>> {
    Ok(match b.dtype {
        DType::F32 => b.f32s()?.into_iter().map(f64::from).collect(),
        DType::U8 => b.u8s()?.iter().map(|&v| f64::from(v)).collect(),
        // Auch negative i32 (−1 = kein Empfänger).
        _ => b.bytes.as_chunks::<4>().0.iter().map(|c| f64::from(i32::from_le_bytes(*c))).collect(),
    })
}
