//! Kontaktbögen der Gesteine als PNG, ohne GPU.
//!
//! `lithos-preview [Zielordner]` schreibt `arten-*.png` (Arten × Rundung in
//! LOD0), `felsen.png` (anstehender Fels), `klein-40.png` (alle Arten 40 Pixel
//! groß), `lod-kette.png`, `haufen*.png` und `szene*.png` und druckt
//! Dreieckszahlen, Größe und Zeit.
//!
//! Licht: tiefe Sonne von der Seite mit Schattenkarte, Himmelslicht, das
//! gebackene `ao`. KEINE Textur und kein Rauschen je Pixel: zu sehen ist nur,
//! was im Mesh steckt.

use glam::{Quat, Vec3};
use lithos::raster::Raster;
use lithos::{
    AGGREGATE_VARIANTS, Aggregate, AggregateKind, LIBRARY_ROUNDING, LIBRARY_VARIANTS, LODS, Mesh, PackedVertex, Rock,
    RockKind, Surface, Vertex, aggregate_index, aggregate_library, library, library_index, pack,
};
use std::path::Path;
use std::time::Instant;

/// Überabtastung je Achse, Ersatz für das TAA des Renderers.
const SS: usize = 3;
const SHADOW: usize = 3000;
const LIMESTONE: Vec3 = Vec3::new(0.235, 0.215, 0.18);
const SOIL: Vec3 = Vec3::new(0.075, 0.092, 0.038);

struct Item<'a> {
    mesh: &'a Mesh,
    at: Vec3,
    turn: Quat,
    scale: f32,
    tint: Vec3,
    /// Unter dieser Welthöhe ist der Stein nass.
    wet: f32,
}

const DRY: f32 = f32::MIN;

/// Orthografische Kamera und Sonne.
struct View {
    right: Vec3,
    up: Vec3,
    eye: Vec3,
    sun: Vec3,
    /// Bildpunkte je Welteinheit.
    zoom: f32,
}

impl View {
    fn new(yaw: f32, pitch: f32, zoom: f32) -> Self {
        let eye = Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos());
        let right = Vec3::Y.cross(eye).normalize();
        let up = eye.cross(right);
        // Sonne von links, leicht vorn, 30° hoch.
        let sun = (-right * 0.80 + Vec3::Y * 0.55 + eye.with_y(0.0).normalize() * 0.45).normalize();
        View { right, up, eye, sun, zoom }
    }

    /// Punkt der Ebene y = 0 unter einem Bildpunkt.
    fn floor(&self, x: f32, y: f32) -> Vec3 {
        let ahead = -self.eye.with_y(0.0).normalize();
        self.right * (x / self.zoom) - ahead * (y / self.zoom / self.eye.y)
    }
}

struct Canvas {
    w: usize,
    h: usize,
    color: Vec<Vec3>,
}

/// Ebener Boden als Mesh; Farbe absolut, `at` im Weltraum.
fn floor(view: &View, w: usize, h: usize, color: Vec3) -> Mesh {
    let (w, h, m) = (w as f32, h as f32, 60.0);
    let vertices = [(-m, -m), (w + m, -m), (w + m, h + m), (-m, h + m)]
        .map(|(x, y)| Vertex {
            position: view.floor(x, y).into(),
            normal: [0.0, 1.0, 0.0],
            color: color.into(),
            ao: 1.0,
            ..Default::default()
        })
        .to_vec();
    Mesh { vertices, indices: vec![0, 2, 1, 0, 3, 2] }
}

fn render(w: usize, h: usize, view: &View, items: &[Item]) -> Canvas {
    let place = |item: &Item, p: Vec3| item.at + item.turn * (p * item.scale);
    // Schattenkarte: Ausschnitt um alles, was Schatten wirft.
    let (sx, sy) = view.sun.any_orthonormal_pair();
    let all = || items.iter().flat_map(|i| i.mesh.vertices.iter().map(move |v| place(i, v.position.into())));
    let span = |axis: Vec3| {
        let (lo, hi) = all().map(|p| p.dot(axis)).fold((f32::MAX, f32::MIN), |a, x| (a.0.min(x), a.1.max(x)));
        (lo, SHADOW as f32 / (hi - lo).max(1e-6))
    };
    let ((x0, kx), (y0, ky)) = (span(sx), span(sy));
    let light = |p: Vec3| Vec3::new((p.dot(sx) - x0) * kx, (p.dot(sy) - y0) * ky, -p.dot(view.sun));
    let mut shadow = Raster::new(SHADOW, SHADOW);
    for item in items {
        shadow.draw(item.mesh, |p| light(place(item, p)), |_, _, _| true);
    }
    let texel = 1.0 / kx.min(ky);
    let lit = |p: Vec3, n: Vec3| {
        let slope = (1.0 - n.dot(view.sun).clamp(0.0, 1.0)).sqrt();
        let q = light(p + n * (2.0 * texel * (0.5 + slope)));
        let mut sum = 0.0;
        for dy in -2i32..=2 {
            for dx in -2i32..=2 {
                let (x, y) = ((q.x as i32 + dx), (q.y as i32 + dy));
                let inside = x >= 0 && y >= 0 && (x as usize) < SHADOW && (y as usize) < SHADOW;
                if !inside || shadow.depth[y as usize * SHADOW + x as usize] > q.z - 1.0 * texel {
                    sum += 1.0 / 25.0;
                }
            }
        }
        sum
    };

    let ss = SS as f32;
    let mut raster = Raster::new(w * SS, h * SS);
    let mut hit: Vec<Option<(u32, u32, [f32; 3])>> = vec![None; w * h * SS * SS];
    for (k, item) in items.iter().enumerate() {
        raster.draw(
            item.mesh,
            |p| {
                let p = place(item, p) * view.zoom;
                Vec3::new(p.dot(view.right) * ss, -p.dot(view.up) * ss, -p.dot(view.eye))
            },
            |i, t, bary| {
                hit[i] = Some((k as u32, t as u32, bary));
                true
            },
        );
    }
    let color = hit
        .into_iter()
        .map(|h| {
            let Some((k, t, bary)) = h else { return SOIL * 0.4 };
            let item = &items[k as usize];
            let v = item.mesh.sample(t as usize, bary);
            let p = place(item, v.position.into());
            let n = (item.turn * Vec3::from(v.normal)).normalize_or(Vec3::Y);
            let tint = match v.face.round() {
                f if f == Surface::Wood.code() => Vec3::new(0.30, 0.25, 0.19),
                f if f == Surface::Soil.code() => Vec3::new(0.125, 0.100, 0.070),
                _ => item.tint,
            };
            let albedo = Vec3::from(v.color) * tint * if p.y < item.wet { 0.45 } else { 1.0 };
            let sky = Vec3::new(0.50, 0.66, 0.95) * (0.5 + 0.5 * n.y) + SOIL * (0.9 * (0.5 - 0.5 * n.y));
            let direct = n.dot(view.sun).max(0.0) * lit(p, n);
            albedo * (sky * (0.85 * v.ao) + Vec3::new(1.0, 0.86, 0.66) * (2.1 * direct))
        })
        .collect();
    Canvas { w, h, color }
}

impl Canvas {
    fn text(&mut self, x: usize, y: usize, text: &str) {
        let w = self.w * SS;
        for (k, ch) in text.chars().enumerate() {
            for (r, bits) in glyph(ch).iter().enumerate() {
                for b in (0..3).filter(|b| bits >> (2 - b) & 1 == 1) {
                    for dy in 0..2 * SS {
                        for dx in 0..2 * SS {
                            let (px, py) = ((x + k * 8 + b * 2) * SS + dx, (y + r * 2) * SS + dy);
                            if px < w && py < self.h * SS {
                                self.color[py * w + px] = Vec3::splat(0.9);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Schreibt das PNG; `lenses` vergrößert Ausschnitte vierfach: Quelle
    /// (x, y, Breite, Höhe), Ziel (x, y).
    fn save(&self, path: &Path, lenses: &[([usize; 4], [usize; 2])]) {
        const LENS: usize = 4;
        let (w, h) = (self.w, self.h);
        let mut out = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                let mut sum = Vec3::ZERO;
                for sy in 0..SS {
                    for sx in 0..SS {
                        sum += tone(self.color[(y * SS + sy) * w * SS + x * SS + sx]);
                    }
                }
                let c = sum / (SS * SS) as f32;
                out.extend([c.x, c.y, c.z].map(|c| {
                    let s = if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
                    (s * 255.0 + 0.5) as u8
                }));
            }
        }
        for ([sx, sy, sw, sh], [dx, dy]) in lenses {
            for y in 0..sh * LENS {
                for x in 0..sw * LENS {
                    let from = ((sy + y / LENS) * w + sx + x / LENS) * 3;
                    let to = ((dy + y) * w + dx + x) * 3;
                    if dx + x < w && to + 3 <= out.len() && from + 3 <= out.len() {
                        out.copy_within(from..from + 3, to);
                    }
                }
            }
        }
        let file = std::fs::File::create(path).expect("Zieldatei");
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::High);
        enc.write_header().and_then(|mut w| w.write_image_data(&out)).expect("PNG");
        println!("{} ({w}×{h})", path.display());
    }
}

/// Weiche Schulter, sonst linear.
fn tone(c: Vec3) -> Vec3 {
    c.map(|x| if x < 0.5 { x } else { 1.0 - 0.5 * (-(x - 0.5) * 2.0).exp() })
}

/// Schrift 3×5 für Beschriftungen (Großbuchstaben, Ziffern).
fn glyph(c: char) -> [u8; 5] {
    match c {
        'A' => [2, 5, 7, 5, 5],
        'B' => [6, 5, 6, 5, 6],
        'C' => [3, 4, 4, 4, 3],
        'D' => [6, 5, 5, 5, 6],
        'E' => [7, 4, 6, 4, 7],
        'F' => [7, 4, 6, 4, 4],
        'G' => [3, 4, 5, 5, 3],
        'H' => [5, 5, 7, 5, 5],
        'I' => [7, 2, 2, 2, 7],
        'J' => [1, 1, 1, 5, 2],
        'K' => [5, 5, 6, 5, 5],
        'L' => [4, 4, 4, 4, 7],
        'M' => [5, 7, 7, 5, 5],
        'N' => [6, 5, 5, 5, 5],
        'O' => [2, 5, 5, 5, 2],
        'P' => [6, 5, 6, 4, 4],
        'R' => [6, 5, 6, 5, 5],
        'S' => [3, 4, 2, 1, 6],
        'T' => [7, 2, 2, 2, 2],
        'U' => [5, 5, 5, 5, 7],
        'V' => [5, 5, 5, 5, 2],
        'W' => [5, 5, 7, 7, 5],
        'Y' => [5, 5, 2, 2, 2],
        'X' => [5, 5, 2, 5, 5],
        'Z' => [7, 1, 2, 4, 7],
        '0' => [7, 5, 5, 5, 7],
        '1' => [2, 6, 2, 2, 7],
        '2' => [6, 1, 2, 4, 7],
        '3' => [6, 1, 2, 1, 6],
        '4' => [5, 5, 7, 1, 1],
        '5' => [7, 4, 6, 1, 6],
        '6' => [3, 4, 6, 5, 2],
        '7' => [7, 1, 2, 2, 2],
        '8' => [2, 5, 2, 5, 2],
        '9' => [2, 5, 3, 1, 6],
        '.' => [0, 0, 0, 0, 2],
        '/' => [1, 1, 2, 4, 4],
        _ => [0; 5],
    }
}

fn name(k: RockKind) -> &'static str {
    match k {
        RockKind::Granite => "GRANIT",
        RockKind::Bedded => "KALK",
        RockKind::Slate => "SCHIEFER",
        RockKind::River => "FLUSSGEROELL",
        RockKind::Talus => "STURZSCHUTT",
        RockKind::Moraine => "MORAENE",
        RockKind::Knob => "FELSKOPF",
        RockKind::Ledge => "SCHICHTRIPPE",
        RockKind::Coast => "KUESTENBLOCK",
        RockKind::Shingle => "STRANDGEROELL",
    }
}

/// Stein auf den Boden unter Bildpunkt (x, y), `px` groß.
fn put<'a>(view: &View, rock: &'a Rock, lod: usize, x: f32, y: f32, px: f32, turn: f32) -> Item<'a> {
    let scale = px / view.zoom;
    Item {
        mesh: &rock.lods[lod],
        at: view.floor(x, y) - Vec3::Y * (rock.sink * scale),
        turn: Quat::from_rotation_y(turn),
        scale,
        tint: LIMESTONE,
        wet: DRY,
    }
}

/// Je Art eine Zeile: vier Rundungsstufen, dann zwei weitere Varianten.
fn kinds_sheet(rocks: &[Rock], kinds: &[RockKind], path: &Path) {
    let (cell_w, cell_h, px) = (230usize, 205usize, 180.0f32);
    let (w, h) = (cell_w * 6, cell_h * kinds.len());
    let view = View::new(0.45, 0.55, px);
    let ground = floor(&view, w, h, SOIL);
    let mut items =
        vec![Item { mesh: &ground, at: Vec3::ZERO, turn: Quat::IDENTITY, scale: 1.0, tint: Vec3::ONE, wet: DRY }];
    for (j, &k) in kinds.iter().enumerate() {
        for (i, (stage, variant)) in [(0, 0), (1, 1), (2, 2), (3, 3), (0, 4), (1, 5)].into_iter().enumerate() {
            let rock = &rocks[library_index(k, stage, variant)];
            let (x, y) = ((i * cell_w + cell_w / 2) as f32, (j * cell_h) as f32 + 0.68 * cell_h as f32);
            items.push(put(&view, rock, 0, x, y, px, 0.0));
        }
    }
    let mut c = render(w, h, &view, &items);
    for (j, &k) in kinds.iter().enumerate() {
        c.text(8, j * cell_h + 8, name(k));
    }
    c.save(path, &[]);
}

/// Unterscheidbarkeit: jede Art zehnmal, 40 Pixel groß, passende LOD-Stufe.
fn small_sheet(rocks: &[Rock], path: &Path) {
    let (cell, px) = (58usize, 40.0f32);
    let (w, h) = (110 + cell * 14, cell * RockKind::ALL.len());
    let view = View::new(0.45, 0.6, px);
    let ground = floor(&view, w, h, SOIL);
    let mut items =
        vec![Item { mesh: &ground, at: Vec3::ZERO, turn: Quat::IDENTITY, scale: 1.0, tint: Vec3::ONE, wet: DRY }];
    for (j, k) in RockKind::ALL.into_iter().enumerate() {
        for i in 0..14 {
            let rock = &rocks[library_index(k, i % 4, (i / 4 + i) % LIBRARY_VARIANTS)];
            let (x, y) = ((110 + i * cell + cell / 2) as f32, (j * cell) as f32 + 0.62 * cell as f32);
            items.push(put(&view, rock, 1, x, y, px, i as f32 * 0.9));
        }
    }
    let mut c = render(w, h, &view, &items);
    for (j, k) in RockKind::ALL.into_iter().enumerate() {
        c.text(6, j * cell + 24, name(k));
    }
    c.save(path, &[]);
}

/// LOD-Kette in Verwendungsgröße: 200 px LOD0, 60 px LOD0/1, 20 px LOD1/2,
/// 6 px LOD2/3; die 6-Pixel-Gruppe unter der Lupe, dazu alle Stufen groß.
fn lod_sheet(rocks: &[Rock], path: &Path) {
    let (w, row) = (1240usize, 170usize);
    let h = row * RockKind::ALL.len();
    let view = View::new(0.45, 0.55, 100.0);
    let ground = floor(&view, w, h, SOIL);
    let mut items =
        vec![Item { mesh: &ground, at: Vec3::ZERO, turn: Quat::IDENTITY, scale: 1.0, tint: Vec3::ONE, wet: DRY }];
    let mut lenses = vec![];
    for (j, k) in RockKind::ALL.into_iter().enumerate() {
        let rock = &rocks[library_index(k, 1, 0)];
        let y = (j * row) as f32 + 0.70 * row as f32;
        for (lod, x, px) in [
            (0, 125.0, 200.0),
            (0, 275.0, 60.0),
            (1, 345.0, 60.0),
            (1, 402.0, 20.0),
            (2, 430.0, 20.0),
            (2, 460.0, 6.0),
            (3, 470.0, 6.0),
            (0, 690.0, 130.0),
            (1, 835.0, 130.0),
            (2, 980.0, 130.0),
            (3, 1125.0, 130.0),
        ] {
            items.push(put(&view, rock, lod, x, y, px, 0.0));
        }
        lenses.push(([452, y as usize - 9, 26, 16], [500, j * row + 60]));
    }
    let mut c = render(w, h, &view, &items);
    for (j, k) in RockKind::ALL.into_iter().enumerate() {
        let y = j * row;
        c.text(8, y + 8, name(k));
        for (x, t) in [(110, "200"), (265, "60/0"), (335, "60/1"), (392, "20/1/2"), (500, "6/2/3 LUPE")] {
            c.text(x, y + row - 16, t);
        }
        for (lod, x) in [690, 835, 980, 1125].into_iter().enumerate() {
            c.text(x - 20, y + row - 16, &format!("LOD{lod}"));
        }
    }
    c.save(path, &lenses);
}

fn heap_name(k: AggregateKind) -> &'static str {
    match k {
        AggregateKind::Talus => "HALDE  HANGAB RECHTS",
        AggregateKind::BoulderBar => "BLOCKRIEGEL  FLUSS NACH RECHTS",
        AggregateKind::GravelPatch => "KIES  FLUSS NACH RECHTS",
        AggregateKind::DriftLine => "SPUELSAUM",
        AggregateKind::SurfBlocks => "KUESTENBLOECKE  SEE RECHTS",
        AggregateKind::ShingleBeach => "STRANDGEROELL  SEE RECHTS",
        AggregateKind::BoulderStep => "BLOCKSTUFE  FLUSS NACH RECHTS",
        AggregateKind::BankSlump => "UFERANBRUCH  FLUSS RECHTS",
        AggregateKind::FanTongue => "GEROELLZUNGE  TALAB RECHTS",
    }
}

/// Haufen: zwei Varianten groß in LOD0, dann alle Stufen kleiner.
fn heap_sheet(heaps: &[Aggregate], kinds: &[AggregateKind], path: &Path) {
    let (w, row) = (1300usize, 260usize);
    let h = row * kinds.len();
    let view = View::new(0.25, 0.65, 100.0);
    let ground = floor(&view, w, h, SOIL);
    let mut items =
        vec![Item { mesh: &ground, at: Vec3::ZERO, turn: Quat::IDENTITY, scale: 1.0, tint: Vec3::ONE, wet: DRY }];
    let slots = [(0usize, 0usize, 160.0, 290.0), (2, 0, 465.0, 290.0)];
    let chain = [(1usize, 0usize), (1, 1), (1, 2), (1, 3)];
    let chain = chain.into_iter().enumerate().map(|(i, (v, l))| (v, l, 710.0 + 160.0 * i as f32, 140.0));
    let list: Vec<_> = slots.into_iter().chain(chain).collect();
    for (j, k) in kinds.iter().copied().enumerate() {
        for &(v, lod, x, px) in &list {
            let y = (j * row) as f32 + 0.58 * row as f32;
            items.push(Item {
                mesh: &heaps[aggregate_index(k, v)].lods[lod],
                at: view.floor(x, y),
                turn: Quat::IDENTITY,
                scale: px / view.zoom,
                tint: LIMESTONE,
                wet: DRY,
            });
        }
    }
    let mut c = render(w, h, &view, &items);
    for (j, k) in kinds.iter().copied().enumerate() {
        c.text(8, j * row + 8, heap_name(k));
        for i in 0..4 {
            c.text(695 + 160 * i, j * row + row - 40, &format!("LOD{i}"));
        }
    }
    c.save(path, &[]);
}

fn hash(i: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
    x = (x ^ (x >> 15)).wrapping_mul(0x2c1b_3c6d);
    x = (x ^ (x >> 12)).wrapping_mul(0x297a_2d39);
    (x ^ (x >> 15)) as f32 / u32::MAX as f32
}

/// Glattes Rauschen in der Ebene für das Gelände der Szene.
fn wave(x: f32, z: f32) -> f32 {
    let (i, j) = (x.floor(), z.floor());
    let (u, v) = (x - i, z - j);
    let (u, v) = (u * u * (3.0 - 2.0 * u), v * v * (3.0 - 2.0 * v));
    let at = |a: f32, b: f32| {
        hash(((i + a) as i32 as u32).wrapping_mul(7919) ^ ((j + b) as i32 as u32).wrapping_mul(104_729))
    };
    let (a, b) = (at(0.0, 0.0) + (at(1.0, 0.0) - at(0.0, 0.0)) * u, at(0.0, 1.0) + (at(1.0, 1.0) - at(0.0, 1.0)) * u);
    2.0 * (a + (b - a) * v) - 1.0
}

/// Geländeprofil der Szene in hangab (d, 0 oben): Wand, Halde, Wiese, Bank,
/// Fluss.
struct Land {
    down: Vec3,
    along: Vec3,
}

impl Land {
    fn split(&self, p: Vec3) -> (f32, f32) {
        (p.dot(self.down), p.dot(self.along))
    }

    fn height(&self, p: Vec3) -> f32 {
        let (d, s) = self.split(p);
        let d = d + 0.10 * wave(s * 1.3, 3.0);
        let bump = 0.018 * wave(p.x * 2.6, p.z * 2.6) + 0.006 * wave(p.x * 8.0, p.z * 8.0);
        let wall = 1.7 * (0.85 - d).max(0.0) + 0.05 * wave(s * 5.0, d * 9.0) * f32::from(d < 0.85);
        let slope = 0.62 * (2.15 - d).clamp(0.0, 1.3);
        let meadow = 0.10 * (3.2 - d).max(0.0);
        wall + 0.5 * slope + meadow + bump - 0.13 * (d - 3.75).clamp(0.0, 0.5)
    }

    fn normal(&self, p: Vec3) -> Vec3 {
        let e = 0.03;
        let h = |v: Vec3| self.height(p + v * e) - self.height(p - v * e);
        Vec3::new(-h(Vec3::X), 2.0 * e, -h(Vec3::Z)).normalize()
    }

    fn color(&self, p: Vec3) -> Vec3 {
        let (d, s) = self.split(p);
        let d = d + 0.10 * wave(s * 1.3, 3.0) + 0.05 * wave(p.x * 6.0, p.z * 6.0);
        let grain = 1.0 + 0.14 * wave(p.x * 30.0, p.z * 30.0) + 0.10 * wave(p.x * 11.0, p.z * 11.0);
        let (rock, scree) = (Vec3::new(0.20, 0.188, 0.168), Vec3::new(0.165, 0.150, 0.125));
        let (grass, gravel) = (Vec3::new(0.068, 0.092, 0.026), Vec3::new(0.225, 0.195, 0.145));
        let bed = Vec3::new(0.030, 0.062, 0.064);
        let mut c = rock;
        for (from, next) in [(0.85, scree), (2.0, grass), (3.15, gravel), (3.9, bed)] {
            let t = ((d - from) / 0.10 + 0.5).clamp(0.0, 1.0);
            c = c.lerp(next, t);
        }
        c * grain
    }
}

/// Wandfuß → Schutthalde → Wiese → Kiesbank am Fluss, aus Haufen und
/// Einzelsteinen in einem Maßstab.
fn scene(rocks: &[Rock], heaps: &[Aggregate], path: &Path) {
    let (w, h) = (1120usize, 620usize);
    let view = View::new(0.55, 0.62, 260.0);
    let ahead = -view.eye.with_y(0.0).normalize();
    // Hangab läuft schräg durchs Bild nach vorn.
    let down = (-ahead * 0.92 + view.right * 0.40).normalize();
    let land = Land { down, along: Vec3::Y.cross(down) };
    let origin = view.floor(560.0, 60.0) - down * 1.05;
    let origin = origin.with_y(0.0);
    let world = |d: f32, s: f32| {
        let q = down * d + land.along * s;
        q.with_y(land.height(q))
    };
    // Gelände als Gitter über den Ausschnitt.
    let n = 420usize;
    let mut ground = Mesh::default();
    for j in 0..=n {
        for i in 0..=n {
            let q = down * (-0.6 + 6.2 * j as f32 / n as f32) + land.along * (-4.0 + 8.0 * i as f32 / n as f32);
            ground.vertices.push(Vertex {
                position: q.with_y(land.height(q)).into(),
                normal: land.normal(q).into(),
                color: land.color(q).into(),
                ao: 0.95,
                ..Default::default()
            });
        }
    }
    for j in 0..n as u32 {
        for i in 0..n as u32 {
            let (a, r) = (j * (n as u32 + 1) + i, n as u32 + 1);
            ground.indices.extend([a, a + r, a + 1, a + 1, a + r, a + r + 1]);
        }
    }
    let mut items =
        vec![Item { mesh: &ground, at: origin, turn: Quat::IDENTITY, scale: 1.0, tint: Vec3::ONE, wet: DRY }];
    // +X der Meshes zeigt hangab bzw. stromab, +Y entlang der Geländenormale.
    let align = |p: Vec3, x: Vec3, stand: f32| {
        let up = Vec3::Y.lerp(land.normal(p), stand).normalize();
        let x = (x - up * x.dot(up)).normalize();
        Quat::from_mat3(&glam::Mat3::from_cols(x, up, x.cross(up)))
    };
    let (mut piles, mut stones) = (vec![], vec![]);
    let heap = |k: AggregateKind, i: u32, d: f32, s: f32, x: Vec3, scale: f32, tint: Vec3| {
        let p = world(d, s);
        let lod = if scale * view.zoom > 110.0 { 0 } else { 1 };
        Item {
            mesh: &heaps[aggregate_index(k, i as usize % AGGREGATE_VARIANTS)].lods[lod],
            at: p + origin,
            turn: align(p, x, 1.0),
            scale,
            tint,
            wet: DRY,
        }
    };
    let stone = |k: RockKind, stage: usize, i: u32, d: f32, s: f32, x: Vec3, px: f32, tint: Vec3| {
        let rock = &rocks[library_index(k, stage, i as usize % LIBRARY_VARIANTS)];
        let (p, scale) = (world(d, s), px / view.zoom);
        let lod = if px > 80.0 {
            0
        } else if px > 26.0 {
            1
        } else if px > 10.0 {
            2
        } else {
            3
        };
        let turn = align(p, x, 0.7);
        Item {
            mesh: &rock.lods[lod],
            at: p + origin - turn * Vec3::Y * (1.4 * rock.sink * scale),
            turn,
            scale,
            tint,
            wet: DRY,
        }
    };
    let grey = Vec3::new(0.225, 0.213, 0.190);
    let pale = Vec3::new(0.27, 0.243, 0.195);
    let spin = |a: f32| down * a.cos() + land.along * a.sin();
    // Felsköpfe und Schichtrippen in der Wand und am Hang.
    for i in 0..26u32 {
        let (d, s) = (-0.1 + 0.95 * hash(i * 11), -3.4 + 6.8 * (i as f32 + hash(i * 11 + 1)) / 26.0);
        let kind = if i % 3 == 0 { RockKind::Knob } else { RockKind::Ledge };
        stones.push(stone(kind, i as usize % 2, i, d, s, spin(0.3), 110.0 + 90.0 * hash(i * 11 + 2), grey));
    }
    // Halde: oben fein, unten grob.
    for j in 0..5u32 {
        for i in 0..16u32 {
            let k = 1000 + j * 40 + i;
            if j == 4 && hash(k * 3) < 0.35 {
                continue;
            }
            let d = 0.92 + 0.27 * j as f32 + 0.10 * hash(k);
            let s = -3.4 + 0.45 * (i as f32 + 0.5 * (j % 2) as f32 + 0.5 * hash(k * 3 + 1));
            let scale = 0.40 + 0.075 * j as f32 + 0.10 * hash(k * 3 + 2);
            piles.push(heap(AggregateKind::Talus, k * 7 % 2, d, s, spin(1.3 * hash(k * 5) - 0.65), scale, grey));
        }
    }
    // Ausreißer am Haldenfuß und Sturzblöcke auf der Wiese.
    for i in 0..60u32 {
        let k = 3000 + i * 9;
        let far = hash(k).powi(2);
        let kind =
            [RockKind::Talus, RockKind::Granite, RockKind::Bedded, RockKind::Talus][(hash(k + 1) * 4.0) as usize % 4];
        let px = 10.0 + 70.0 * hash(k + 2).powi(3) + 18.0 * far;
        stones.push(stone(kind, 1, i, 2.0 + 1.0 * far, -3.2 + 6.4 * hash(k + 3), spin(TAU * hash(k + 4)), px, grey));
    }
    for (kind, d, s, px, i) in [
        (RockKind::Moraine, 2.72, -0.95, 105.0, 0),
        (RockKind::Granite, 2.72, 0.35, 125.0, 2),
        (RockKind::Granite, 2.92, 0.62, 50.0, 1),
        (RockKind::Knob, 2.92, -1.9, 150.0, 3),
    ] {
        stones.push(stone(kind, 2, i, d, s, spin(0.4 + s), px, grey));
    }
    // Kiesbank: Patches in Strömungsrichtung, dazwischen Einzelsteine.
    let flow = land.along;
    for j in 0..4u32 {
        for i in 0..20u32 {
            let k = 5000 + j * 40 + i;
            let (d, s) = (3.27 + 0.19 * j as f32 + 0.07 * hash(k), -3.4 + 0.36 * (i as f32 + 0.8 * hash(k * 3)));
            piles.push(heap(AggregateKind::GravelPatch, k, d, s, flow, 0.30 + 0.12 * hash(k * 3 + 1), pale));
        }
    }
    for i in 0..9u32 {
        let k = 6000 + i;
        piles.push(heap(AggregateKind::DriftLine, k, 3.22 + 0.05 * hash(k), -3.2 + 0.72 * i as f32, flow, 0.62, pale));
    }
    for i in 0..90u32 {
        let k = 7000 + i * 5;
        let d = 3.3 + 0.85 * hash(k);
        stones.push(stone(
            RockKind::River,
            2 + i as usize % 2,
            i,
            d,
            -3.3 + 6.6 * hash(k + 1),
            flow,
            8.0 + 34.0 * hash(k + 2).powi(2),
            pale,
        ));
    }
    // Blockriegel quer durch den Fluss.
    for (k, d, s) in [(0u32, 4.05, -0.7), (1, 4.45, -0.62), (2, 4.85, -0.75)] {
        piles.push(heap(AggregateKind::BoulderBar, k, d, s, flow, 0.62, grey));
    }
    println!("Szene: {} Haufen, {} Einzelsteine", piles.len(), stones.len());
    items.extend(piles.into_iter().chain(stones));
    let c = render(w, h, &view, &items);
    c.save(path, &[]);
}

/// Gelände- und Wassernetz der Wasser-Szenen: `land` liefert Höhe und Farbe,
/// `water` Spiegel und Schaum (0 … 1) an einer Stelle der Ebene.
struct Shore<'a> {
    land: &'a dyn Fn(Vec3) -> (f32, Vec3),
    water: &'a dyn Fn(Vec3) -> (f32, f32),
}

impl Shore<'_> {
    /// Zwei Netze über dem Rechteck `corner + a·u + b·v`, a und b in 0 … 1.
    fn meshes(&self, corner: Vec3, u: Vec3, v: Vec3) -> [Mesh; 2] {
        const N: u32 = 420;
        let mut out = [Mesh::default(), Mesh::default()];
        let mut depth = vec![];
        let e = 0.012;
        let slope = |h: &dyn Fn(Vec3) -> f32, q: Vec3| {
            Vec3::new(h(q - Vec3::X * e) - h(q + Vec3::X * e), 2.0 * e, h(q - Vec3::Z * e) - h(q + Vec3::Z * e))
                .normalize()
        };
        for j in 0..=N {
            for i in 0..=N {
                let q = corner + u * (i as f32 / N as f32) + v * (j as f32 / N as f32);
                let ((h, color), (level, foam)) = ((self.land)(q), (self.water)(q));
                let n = slope(&|q| (self.land)(q).0, q);
                let vertex = |y: f32, n: Vec3, c: Vec3| Vertex {
                    position: q.with_y(y).into(),
                    normal: n.into(),
                    color: c.into(),
                    ao: 0.95,
                    ..Default::default()
                };
                let deep = (level - h).max(0.0);
                out[0].vertices.push(vertex(h, n, color * if h < level + 0.012 { 0.6 } else { 1.0 }));
                // Seicht scheint der Grund durch, tief wird es blaugrün.
                let clear = (-deep * 14.0).exp();
                let body = Vec3::new(0.022, 0.066, 0.072).lerp(color * 0.75, clear);
                let ripple = Vec3::new(wave(q.x * 22.0, q.z * 22.0), 0.0, wave(q.z * 22.0, q.x * 22.0 + 7.0)) * 0.10;
                let n = (slope(&|q| (self.water)(q).0, q) + ripple).normalize();
                out[1].vertices.push(vertex(level, n, body.lerp(Vec3::splat(0.62), foam)));
                depth.push(level - h);
            }
        }
        for j in 0..N {
            for i in 0..N {
                let (a, r) = (j * (N + 1) + i, N + 1);
                let quad = [a, a + r, a + 1, a + 1, a + r, a + r + 1];
                out[0].indices.extend(quad);
                if [a, a + 1, a + r, a + r + 1].iter().any(|&k| depth[k as usize] > 0.0) {
                    out[1].indices.extend(quad);
                }
            }
        }
        // Umlaufsinn hängt von u × v ab; der Rasterizer zeichnet beide Seiten.
        out
    }
}

fn ramp(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// +X des Meshs nach `x`, aufrecht.
fn facing(x: Vec3) -> Quat {
    let x = x.with_y(0.0).normalize();
    Quat::from_mat3(&glam::Mat3::from_cols(x, Vec3::Y, x.cross(Vec3::Y)))
}

const GRASS: Vec3 = Vec3::new(0.068, 0.092, 0.026);
const GRAVEL: Vec3 = Vec3::new(0.200, 0.176, 0.135);
const GREY: Vec3 = Vec3::new(0.225, 0.213, 0.190);
const PALE: Vec3 = Vec3::new(0.27, 0.243, 0.195);

/// Küste: Klippenfuß, Strandwall aus Geröll, Blöcke in der Brandung.
fn coast_scene(rocks: &[Rock], heaps: &[Aggregate], path: &Path) {
    let (w, h) = (1120usize, 620usize);
    let view = View::new(0.40, 0.55, 260.0);
    let ahead = -view.eye.with_y(0.0).normalize();
    // d läuft vom Land zur See, s die Küste entlang.
    let sea = (-ahead * 0.90 + view.right * 0.44).normalize();
    let along = Vec3::Y.cross(sea);
    let origin = view.floor(520.0, 40.0).with_y(0.0) - sea * 0.4;
    let split =
        |q: Vec3| ((q - origin).dot(sea) + 0.10 * wave((q - origin).dot(along) * 0.9, 3.0), (q - origin).dot(along));
    let blocks =
        [(2.55f32, -1.25f32, 1.05f32, 0), (2.75, 0.55, 1.15, 1), (2.42, 1.75, 0.80, 2), (3.35, -0.35, 0.75, 3)];
    let land = |q: Vec3| {
        let (d, s) = split(q);
        let bump = 0.012 * wave(q.x * 5.0, q.z * 5.0);
        let y = 0.95 * (0.75 - d).max(0.0) + 0.17 * ramp(2.35, 1.35, d) - 0.13 * (d - 2.2).clamp(-0.4, 3.0) + bump;
        let grain = 1.0 + 0.16 * wave(q.x * 34.0, q.z * 34.0) + 0.10 * wave(q.x * 11.0, q.z * 11.0);
        let c = GREY
            .lerp(GRASS, ramp(0.60, 0.75, d + 0.1 * wave(s * 4.0, d * 4.0)))
            .lerp(GRAVEL, ramp(1.18, 1.34, d + 0.06 * wave(s * 6.0, 1.0)));
        (y, c * grain)
    };
    let water = |q: Vec3| {
        let (d, s) = split(q);
        let swell = 0.012 * (d * 11.0 + 1.6 * wave(s * 1.2, 5.0)).sin() * ramp(2.1, 2.8, d);
        // Schaum: Brandungssaum am Strand und Kränze um die Blöcke.
        let torn = wave(q.x * 16.0, q.z * 16.0) * 0.5 + wave(q.x * 37.0, q.z * 37.0) * 0.4;
        let edge = 1.0 - ramp(0.0, 0.045, swell - land(q).0);
        let rings = blocks.iter().map(|&(bd, bs, size, _)| {
            let r = ((d - bd) / 0.36).hypot((s - bs) / 0.60) / size;
            ramp(1.35, 0.9, r)
        });
        let crest = 0.8 * ramp(0.75, 1.0, (d * 11.0 + 1.6 * wave(s * 1.2, 5.0)).sin()) * ramp(3.6, 2.6, d);
        let foam = edge.max(rings.fold(0.0, f32::max)).max(crest);
        (swell, (foam * (0.75 + torn)).clamp(0.0, 1.0))
    };
    let place = |d: f32, s: f32| origin + sea * d + along * s;
    let [ground, surface] = Shore { land: &land, water: &water }.meshes(place(-0.9, -3.4), sea * 6.0, along * 6.8);
    let plain = |mesh| Item { mesh, at: Vec3::ZERO, turn: Quat::IDENTITY, scale: 1.0, tint: Vec3::ONE, wet: DRY };
    let mut items = vec![plain(&ground), plain(&surface)];
    let on = |d: f32, s: f32| {
        let q = place(d, s);
        q.with_y(land(q).0)
    };
    let spin = |a: f32| sea * a.cos() + along * a.sin();
    // Klippe aus Felsköpfen und Schichtrippen.
    for i in 0..15u32 {
        let (kind, s) = (if i % 3 == 0 { RockKind::Knob } else { RockKind::Ledge }, -3.1 + 0.43 * i as f32);
        let rock = &rocks[library_index(kind, i as usize % 2, i as usize % 6)];
        let scale = 0.55 + 0.25 * hash(i * 7);
        let at = on(0.42 + 0.22 * hash(i * 7 + 1), s) - Vec3::Y * 0.10;
        items.push(Item {
            mesh: &rock.lods[0],
            at,
            turn: facing(spin(0.5 * hash(i) - 0.25)),
            scale,
            tint: GREY,
            wet: DRY,
        });
    }
    // Strandwall: Säume in Reihen, seewärts feiner.
    for row in 0..4u32 {
        for i in 0..17u32 {
            let k = 100 + row * 40 + i;
            let scale = 0.62 - 0.09 * row as f32 + 0.08 * hash(k);
            let (d, s) =
                (1.42 + 0.235 * row as f32, -3.2 + 0.40 * (i as f32 + 0.5 * (row % 2) as f32 + 0.3 * hash(k + 5)));
            let heap = &heaps[aggregate_index(AggregateKind::ShingleBeach, k as usize % 4)];
            let lod = usize::from(scale < 0.45);
            items.push(Item {
                mesh: &heap.lods[lod],
                at: on(d, s) - Vec3::Y * 0.012,
                turn: facing(sea),
                scale,
                tint: PALE,
                wet: 0.03,
            });
        }
    }
    for (d, s, scale, v) in blocks {
        let heap = &heaps[aggregate_index(AggregateKind::SurfBlocks, v)];
        let line = heap.waterline.expect("Wasserlinie");
        let at = place(d, s) - Vec3::Y * (line.level * scale);
        let wet = (line.splash - line.level) * scale;
        items.push(Item { mesh: &heap.lods[0], at, turn: facing(sea), scale, tint: GREY, wet });
    }
    for (i, (d, s, scale)) in [(2.05f32, -2.3f32, 0.62f32), (3.45, 1.25, 0.70), (3.05, 2.35, 0.50), (3.0, -2.35, 0.45)]
        .into_iter()
        .enumerate()
    {
        let rock = &rocks[library_index(RockKind::Coast, i % 3, i + 1)];
        let line = rock.waterline.expect("Wasserlinie");
        let at = place(d, s) - Vec3::Y * (line.level * scale);
        let wet = (line.splash - line.level) * scale;
        items.push(Item { mesh: &rock.lods[0], at, turn: facing(spin(0.4 * i as f32 - 0.6)), scale, tint: GREY, wet });
    }
    render(w, h, &view, &items).save(path, &[]);
}

/// Stromschnelle: zwei Blockstufen mit Kolk, Uferanbruch am Prallhang,
/// Geröllzunge aus dem Seitental.
fn rapids_scene(rocks: &[Rock], heaps: &[Aggregate], path: &Path) {
    let (w, h) = (1120usize, 620usize);
    let view = View::new(0.35, 0.68, 270.0);
    let ahead = -view.eye.with_y(0.0).normalize();
    let flow = (view.right * 0.86 - ahead * 0.51).normalize();
    // t zeigt zum Betrachter: Prallhang hinten (t < 0), Gleithang vorn.
    let side = flow.cross(Vec3::Y);
    let side = if side.dot(ahead) > 0.0 { -side } else { side };
    let origin = view.floor(560.0, 300.0).with_y(0.0);
    let split = |q: Vec3| {
        let s = (q - origin).dot(flow);
        (s, (q - origin).dot(side) - 0.10 * (s * 1.1).sin())
    };
    // Lage im Lauf, Größe, Variante: je Stufe zwei Riegel nebeneinander.
    let steps = [(-0.80f32, 0.95f32, 0usize), (0.62, 0.95, 1)];
    let heap = |k: AggregateKind, v: usize| &heaps[aggregate_index(k, v % AGGREGATE_VARIANTS)];
    let level = |s: f32| -> f32 { steps.iter().map(|&(at, ..)| 0.10 * ramp(at + 0.12, at - 0.04, s)).sum() };
    let land = |q: Vec3| {
        let (s, t) = split(q);
        let bump = 0.014 * wave(q.x * 4.0, q.z * 4.0);
        // Die Ufer fallen gleichmäßig, nur das Bett in Stufen.
        let bank = 0.10 - 0.071 * (s + 0.09);
        let y0 = level(s) + (bank - level(s)) * ramp(0.50, 0.75, t.abs());
        let mut bed = y0 - 0.10;
        for &(at, size, v) in &steps {
            let scour = heap(AggregateKind::BoulderStep, v).scour.expect("Kolk");
            let r = ((s - at) / size - scour.center[0]) / scour.half[0];
            let r = r.hypot((t / size - scour.center[1]) / scour.half[1]);
            bed -= scour.depth * size * ramp(1.2, 0.2, r);
        }
        let back = ramp(-0.50, -0.78, t);
        let front = ramp(0.44, 0.95, t);
        let y = bed + (0.48 + 0.10 * wave(s * 1.4, 9.0)) * back + 0.20 * front + bump;
        // An der steilen Wand zöge das Raster die Körnung zu Streifen.
        let calm = 1.0 - 0.85 * ramp(-0.44, -0.56, t) * ramp(-0.86, -0.74, t);
        let grain = 1.0 + calm * (0.16 * wave(q.x * 34.0, q.z * 34.0) + 0.10 * wave(q.x * 11.0, q.z * 11.0));
        let soil = Vec3::new(0.125, 0.100, 0.070);
        let c = GRAVEL
            .lerp(soil, ramp(-0.48, -0.56, t))
            .lerp(GRASS, ramp(-0.70, -0.80, t).max(ramp(0.78, 0.92, t + 0.06 * wave(s * 5.0, 2.0))));
        (y, c * grain)
    };
    let water = |q: Vec3| {
        let (s, t) = split(q);
        let mut foam: f32 = 0.0;
        for &(at, ..) in &steps {
            let x = s - at;
            foam = foam.max(ramp(-0.10, 0.04, x) * ramp(0.62, 0.12, x + 0.5 * t * t));
        }
        let torn = 0.6 * wave(q.dot(side) * 26.0, q.dot(flow) * 7.0) + 0.5 * wave(q.x * 40.0, q.z * 40.0);
        let edge = 0.5 * (1.0 - ramp(0.0, 0.02, level(s) - land(q).0));
        (level(s), (foam * (0.72 + torn) + edge * (0.4 + torn)).clamp(0.0, 1.0))
    };
    let place = |s: f32, t: f32| origin + flow * s + side * (t + 0.10 * (s * 1.1).sin());
    let corner = origin - flow * 3.2 - side * 2.6;
    let [ground, surface] = Shore { land: &land, water: &water }.meshes(corner, flow * 6.4, side * 5.2);
    let plain = |mesh| Item { mesh, at: Vec3::ZERO, turn: Quat::IDENTITY, scale: 1.0, tint: Vec3::ONE, wet: DRY };
    let mut items = vec![plain(&ground), plain(&surface)];
    let on = |s: f32, t: f32| {
        let q = place(s, t);
        q.with_y(land(q).0)
    };
    for (at, scale, v, t) in
        steps.iter().flat_map(|&(at, scale, v)| [(at, scale, v, -0.36), (at + 0.03, scale, v + 2, 0.36)])
    {
        let mesh = heap(AggregateKind::BoulderStep, v);
        let line = mesh.waterline.expect("Wasserlinie");
        let y = level(at + 0.3) - line.level * scale;
        let wet = level(at + 0.3) + (line.splash - line.level) * scale;
        items.push(Item {
            mesh: &mesh.lods[0],
            at: place(at, t).with_y(y),
            turn: facing(flow),
            scale,
            tint: GREY,
            wet,
        });
    }
    // Uferanbruch: Fluss bei +X des Meshs, Höhe nach der Wasserlinie.
    for (s, scale, v) in [(-0.10f32, 1.05f32, 0usize), (1.45, 0.95, 1), (-1.75, 0.90, 2)] {
        let mesh = heap(AggregateKind::BankSlump, v);
        let line = mesh.waterline.expect("Wasserlinie");
        let at = place(s, -0.52).with_y(level(s) - line.level * scale + 0.005);
        let wet = level(s) + (line.splash - line.level) * scale * 0.5;
        items.push(Item { mesh: &mesh.lods[0], at, turn: facing(side), scale, tint: GREY, wet });
    }
    // Geröllzunge vom vorderen Ufer in den Fluss.
    let at = on(0.05, 0.78) + Vec3::Y * 0.004;
    let tongue = &heap(AggregateKind::FanTongue, 0).lods[0];
    items.push(Item { mesh: tongue, at, turn: facing(-side), scale: 0.95, tint: PALE, wet: level(0.1) + 0.02 });
    for i in 0..44u32 {
        let (s, t) = (-2.6 + 0.12 * i as f32, 0.46 + 0.22 * hash(i * 3));
        if (s - 0.05).abs() < 0.35 || steps.iter().any(|x| (s - x.0).abs() < 0.12) {
            continue;
        }
        let mesh = &heap(AggregateKind::GravelPatch, i as usize).lods[0];
        let scale = 0.40 + 0.16 * hash(i * 3 + 1);
        items.push(Item { mesh, at: on(s, t), turn: facing(flow), scale, tint: PALE, wet: level(s) + 0.02 });
    }
    // Einzelblöcke im Lauf und auf der Wiese.
    for i in 0..60u32 {
        let k = 900 + i * 7;
        let (s, t) =
            (-2.6 + 5.2 * hash(k), if i % 3 == 0 { 0.8 + 0.7 * hash(k + 1) } else { -0.36 + 0.72 * hash(k + 1) });
        let kind = [RockKind::River, RockKind::Granite, RockKind::River, RockKind::Moraine][i as usize % 4];
        let rock = &rocks[library_index(kind, 2, i as usize % LIBRARY_VARIANTS)];
        let scale = 0.06 + 0.17 * hash(k + 2).powi(3);
        let at = on(s, t) - Vec3::Y * (rock.sink * scale);
        items.push(Item {
            mesh: &rock.lods[1],
            at,
            turn: facing(flow * (TAU * hash(k + 3)).cos() + side * (TAU * hash(k + 3)).sin()),
            scale,
            tint: GREY,
            wet: level(s) + 0.03,
        });
    }
    render(w, h, &view, &items).save(path, &[]);
}

const TAU: f32 = std::f32::consts::TAU;

fn bytes(meshes: &mut dyn Iterator<Item = &Mesh>) -> [f64; 2] {
    meshes.fold([0.0; 2], |sum, m| {
        let p = pack(m);
        [
            sum[0] + (m.vertices.len() * size_of::<Vertex>() + m.indices.len() * 4) as f64 / 1e6,
            sum[1] + (p.vertices.len() * size_of::<PackedVertex>() + p.indices.len() * 2) as f64 / 1e6,
        ]
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args.first().cloned().unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/preview").into());
    // Zweites Argument: nur dieser Bogen, z. B. `szene`.
    let wants = |name: &str| args.get(1).is_none_or(|only| name.contains(only.as_str()));
    let out = Path::new(&out);
    std::fs::create_dir_all(out).expect("Zielordner");
    let start = Instant::now();
    let rocks = library(1);
    let took = start.elapsed().as_secs_f64() * 1e3;
    let start = Instant::now();
    let heaps = aggregate_library(1);
    let heap_took = start.elapsed().as_secs_f64() * 1e3;

    println!("Dreiecke je LOD, Mittel über {} Steine je Art", LIBRARY_ROUNDING.len() * LIBRARY_VARIANTS);
    for k in RockKind::ALL {
        let set = &rocks[library_index(k, 0, 0)..][..LIBRARY_ROUNDING.len() * LIBRARY_VARIANTS];
        let mean = |f: &dyn Fn(&Rock) -> f32| set.iter().map(f).sum::<f32>() / set.len() as f32;
        let row: String = (0..LODS).map(|l| format!("{:>6.0}", mean(&|r| r.lods[l].triangles() as f32))).collect();
        println!("{:<14}{row} | Vertices LOD0 {:>4.0}", name(k), mean(&|r| r.lods[0].vertices.len() as f32));
    }
    for k in AggregateKind::ALL {
        let set = &heaps[aggregate_index(k, 0)..][..AGGREGATE_VARIANTS];
        let row: String = (0..LODS)
            .map(|l| format!("{:>6}", set.iter().map(|a| a.lods[l].triangles()).sum::<usize>() / set.len()))
            .collect();
        let bodies = set.iter().map(|a| a.bodies).sum::<usize>() / set.len();
        println!("{:<14}{row} | {bodies} Körper", format!("{k:?}"));
    }
    let [raw, packed] = bytes(&mut rocks.iter().flat_map(|r| &r.lods));
    println!("Steine: {} in {took:.0} ms, {raw:.1} MB, gepackt {packed:.1} MB", rocks.len());
    let [raw, packed] = bytes(&mut heaps.iter().flat_map(|a| &a.lods));
    println!("Haufen: {} in {heap_took:.0} ms, {raw:.1} MB, gepackt {packed:.1} MB", heaps.len());

    use RockKind::*;
    for (file, kinds) in
        [("arten-hartgestein.png", [Granite, Talus, Moraine]), ("arten-geschichtet.png", [Bedded, Slate, Ledge])]
    {
        if wants(file) {
            kinds_sheet(&rocks, &kinds, &out.join(file));
        }
    }
    if wants("arten-wasser.png") {
        kinds_sheet(&rocks, &[River, Shingle, Coast], &out.join("arten-wasser.png"));
    }
    if wants("felsen.png") {
        kinds_sheet(&rocks, &[Knob, Ledge], &out.join("felsen.png"));
    }
    if wants("klein-40.png") {
        small_sheet(&rocks, &out.join("klein-40.png"));
    }
    if wants("lod-kette.png") {
        lod_sheet(&rocks, &out.join("lod-kette.png"));
    }
    if wants("haufen.png") {
        heap_sheet(&heaps, &AggregateKind::ALL[..4], &out.join("haufen.png"));
    }
    if wants("haufen-wasser.png") {
        heap_sheet(&heaps, &AggregateKind::ALL[4..], &out.join("haufen-wasser.png"));
    }
    if wants("szene.png") {
        scene(&rocks, &heaps, &out.join("szene.png"));
    }
    if wants("szene-kueste.png") {
        coast_scene(&rocks, &heaps, &out.join("szene-kueste.png"));
    }
    if wants("szene-stromschnelle.png") {
        rapids_scene(&rocks, &heaps, &out.join("szene-stromschnelle.png"));
    }
}
