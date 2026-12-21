//! Kontaktbögen der Bäume als PNG, ohne GPU.
//!
//! `flora-preview [Zielordner]` schreibt `arten-*.png` (Arten × Altersstufen,
//! LOD0), `lod-*.png` (LOD-Kette in Verwendungsgröße, jeweils neben der
//! feineren Stufe) und `wald.png` (Mischwald aus der Diorama-Sicht) und
//! druckt Dreieckszahlen und Erzeugungszeit.
//!
//! Licht: eine Sonne, Himmel von oben, das gebackene `ao`, einfache
//! Transluzenz. KEIN Schlagschatten: Tiefe in der Krone kommt hier nur aus
//! `ao` und Normalen, der Renderer legt seine Schatten noch darüber.

use flora::raster::Raster;
use flora::{
    GROUND_LODS, GROUND_VARIANTS, GroundKind, GroundPlant, LIBRARY_AGES, LIBRARY_VARIANTS, LODS, Mesh, PackedMesh,
    PackedVertex, STAND_CLOSED, STAND_LODS, STAND_TILE, STAND_VARIANTS, Species, Stand, StandKind, Tree, Vertex,
    ground_index, ground_library, library, library_index, pack, stand_index, stands_from,
};
use glam::{Vec2, Vec3};
use std::path::Path;

/// Überabtastung je Achse, Ersatz für das TAA des Renderers.
const SS: usize = 3;
/// Vergrößerung der Lupen im LOD-Bogen.
const LENS: usize = 4;
const SOIL: Vec3 = Vec3::new(0.115, 0.150, 0.050);

struct Canvas {
    raster: Raster,
    color: Vec<Vec3>,
    /// Lupen: Quelle (x, y, Breite, Höhe) in Bildpunkten, Ziel (x, y).
    lenses: Vec<([usize; 4], [usize; 2])>,
}

struct View {
    right: Vec3,
    up: Vec3,
    eye: Vec3,
    sun: Vec3,
}

impl View {
    fn new(yaw: f32, pitch: f32) -> Self {
        let eye = Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos());
        let right = Vec3::Y.cross(eye).normalize();
        let up = eye.cross(right);
        // Sonne von links vorn, etwa 42° hoch.
        let sun = (-right * 0.75 + Vec3::Y * 0.80 + eye.with_y(0.0) * 0.45).normalize();
        View { right, up, eye, sun }
    }
}

fn shade(v: &Vertex, view: &View) -> Vec3 {
    let albedo = Vec3::from(v.color);
    let n = Vec3::from(v.normal).normalize_or(Vec3::Y);
    let sky = Vec3::new(0.62, 0.78, 1.05) * (v.ao * (0.55 + 0.45 * n.y) * 0.95);
    let direct = v.ao.powf(0.7) * n.dot(view.sun).max(0.0);
    let through = v.leaf * 0.35 * v.ao * (-n.dot(view.sun)).max(0.0);
    let sun = Vec3::new(1.0, 0.90, 0.72) * 2.5;
    albedo * (sky + sun * direct) + albedo * Vec3::new(1.1, 1.2, 0.4) * sun * through
}

impl Canvas {
    fn new(w: usize, h: usize, background: Vec3) -> Self {
        Canvas { raster: Raster::new(w * SS, h * SS), color: vec![background; w * h * SS * SS], lenses: vec![] }
    }

    /// `foot`: Pixel des Baumfußes, `zoom`: Pixel je Welteinheit.
    fn mesh(&mut self, mesh: &Mesh, view: &View, foot: Vec2, zoom: f32, depth: f32, turn: f32) {
        let ss = SS as f32;
        let (s, c) = turn.sin_cos();
        let spin = |p: Vec3| Vec3::new(c * p.x + s * p.z, p.y, c * p.z - s * p.x);
        let color = &mut self.color;
        self.raster.draw(
            mesh,
            |p| {
                let p = spin(p);
                Vec3::new(
                    (foot.x + p.dot(view.right) * zoom) * ss,
                    (foot.y - p.dot(view.up) * zoom) * ss,
                    depth - p.dot(view.eye) * zoom,
                )
            },
            |i, t, w| {
                let mut v = mesh.sample(t, w);
                // Der Stamm reicht unter den Boden (Hanglage).
                if v.position[1] < 0.0 {
                    return false;
                }
                v.normal = spin(v.normal.into()).into();
                color[i] = shade(&v, view);
                true
            },
        );
    }

    /// Weicher Kontaktschatten auf dem Boden.
    fn shadow(&mut self, view: &View, foot: Vec2, radius: f32) {
        let (w, ss) = (self.raster.width, SS as f32);
        let squash = view.eye.y.max(0.15);
        let r = Vec2::new(radius, radius * squash) * ss;
        let c = foot * ss + Vec2::new(r.x * 0.35, -r.y * 0.15);
        for y in (c.y - r.y).max(0.0) as usize..((c.y + r.y).max(0.0) as usize).min(self.raster.height) {
            for x in (c.x - r.x).max(0.0) as usize..((c.x + r.x).max(0.0) as usize).min(w) {
                let d = ((Vec2::new(x as f32, y as f32) - c) / r).length();
                let i = y * w + x;
                if d < 1.0 && self.raster.depth[i] == f32::INFINITY {
                    self.color[i] *= 1.0 - 0.6 * (1.0 - d * d);
                }
            }
        }
    }

    fn text(&mut self, x: usize, y: usize, text: &str) {
        let w = self.raster.width;
        for (k, ch) in text.chars().enumerate() {
            let rows = glyph(ch);
            for (r, bits) in rows.iter().enumerate() {
                for b in 0..3 {
                    if bits >> (2 - b) & 1 == 1 {
                        for dy in 0..2 * SS {
                            for dx in 0..2 * SS {
                                let px = (x + k * 8 + b * 2) * SS + dx;
                                let py = (y + r * 2) * SS + dy;
                                if px < w && py < self.raster.height {
                                    self.color[py * w + px] = Vec3::splat(0.9);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn save(&self, path: &Path) {
        let (w, h) = (self.raster.width / SS, self.raster.height / SS);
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
        for ([sx, sy, sw, sh], [dx, dy]) in &self.lenses {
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

fn name(s: Species) -> &'static str {
    match s {
        Species::Spruce => "FICHTE",
        Species::Fir => "TANNE",
        Species::Larch => "LAERCHE",
        Species::Pine => "KIEFER",
        Species::MountainPine => "KRUMMHOLZ",
        Species::Birch => "BIRKE",
        Species::Willow => "WEIDE",
        Species::Alder => "ERLE",
        Species::Poplar => "PAPPEL",
        Species::Beech => "BUCHE",
        Species::Maple => "AHORN",
        Species::Shrub => "STRAUCH",
        Species::Snag => "TOTHOLZ",
        Species::Oak => "EICHE",
        Species::Ash => "ESCHE",
    }
}

/// Pixel je Welteinheit im Artenbogen. Kleine Arten bleiben kleiner (Wurzel
/// der Höhe), aber groß genug zum Beurteilen.
fn scale(s: Species, px: f32) -> f32 {
    px / s.mature_height() * s.mature_height().sqrt().min(1.0)
}

/// Breite einer Zelle im Artenbogen.
fn cell(tree: &Tree, px: f32) -> f32 {
    (tree.crown.radius * scale(tree.species, px) * 2.0).max(40.0) + 30.0
}

/// Arten × Altersstufen, LOD0; rechts eine zweite Variante der reifen Stufe.
fn species_sheet(trees: &[Tree], list: &[Species], path: &Path) {
    let px = 290.0f32;
    let view = View::new(0.5, 0.42);
    let rows: Vec<Vec<&Tree>> = list
        .iter()
        .map(|&s| (0..4).map(|a| &trees[library_index(s, a, 0)]).chain([&trees[library_index(s, 2, 1)]]).collect())
        .collect();
    let width = rows.iter().map(|r| r.iter().map(|t| cell(t, px)).sum::<f32>()).fold(0.0, f32::max) as usize + 20;
    let row_h = 350;
    let mut c = Canvas::new(width, row_h * rows.len(), SOIL);
    for (j, row) in rows.iter().enumerate() {
        let zoom = scale(row[0].species, px);
        let mut x = 10.0;
        for t in row {
            let w = cell(t, px);
            let foot = Vec2::new(x + w * 0.5, (j * row_h) as f32 + 305.0);
            c.shadow(&view, foot, t.crown.radius * zoom);
            c.mesh(&t.lods[0], &view, foot, zoom, 0.0, 0.0);
            x += w;
        }
        c.text(8, j * row_h + 8, name(row[0].species));
    }
    c.save(path);
}

/// LOD-Kette: je Größe die dort benutzte Stufe neben den feineren; oben
/// rechts die 12-Pixel-Gruppe unter der Lupe.
fn lod_sheet(trees: &[Tree], list: &[Species], path: &Path) {
    let view = View::new(0.5, 0.55);
    let steps: [(f32, &[usize]); 4] = [(300.0, &[0]), (120.0, &[0, 1]), (40.0, &[0, 1, 2, 3]), (12.0, &[0, 2, 3])];
    let block = 830;
    let row_h = 330;
    let mut c = Canvas::new(block * 2, row_h * list.len().div_ceil(2), SOIL);
    for (n, &s) in list.iter().enumerate() {
        let t = &trees[library_index(s, 2, 0)];
        let (x0, y0) = (n % 2 * block, n / 2 * row_h);
        let mut x = x0 as f32 + 6.0;
        for (px, lods) in steps {
            let start = x;
            let tiny = px < 20.0;
            // Breite Arten verkleinern, damit die Reihe in den Block passt.
            let px = px * (0.42 / (t.crown.radius / s.mature_height())).clamp(0.45, 1.0);
            let zoom = px / s.mature_height();
            for &lod in lods {
                let w = (t.crown.radius * zoom * 2.15).max(px * 0.4).max(14.0) + 4.0;
                let foot = Vec2::new(x + w * 0.5, y0 as f32 + 300.0);
                c.shadow(&view, foot, t.crown.radius * zoom);
                c.mesh(&t.lods[lod], &view, foot, zoom, 0.0, 0.0);
                if !tiny {
                    c.text((x + w * 0.5) as usize - 2, y0 + 313, &lod.to_string());
                }
                x += w;
            }
            if tiny {
                let width = (x - start) as usize;
                c.lenses.push(([start as usize, y0 + 280, width, 26], [x0 + block - width * LENS - 12, y0 + 24]));
                c.text(x0 + block - width * LENS - 12, y0 + 8, "0 / 2 / 3");
            }
            x += 8.0;
        }
        c.text(x0 + 8, y0 + 8, name(s));
    }
    c.save(path);
}

/// Nahsicht: reife Bäume mit fester Pixelhöhe `px`, `columns` je Zeile.
fn close_sheet(trees: &[Tree], list: &[(Species, usize)], px: f32, columns: usize, path: &Path) {
    let view = View::new(0.5, 0.32);
    let (cell_w, row_h) = ((px * 1.02) as usize, (px * 1.22) as usize);
    let mut c = Canvas::new(cell_w * columns, row_h * list.len().div_ceil(columns), SOIL);
    for (n, &(s, stage)) in list.iter().enumerate() {
        let t = &trees[library_index(s, stage, 0)];
        // Breite Arten nach der Breite einpassen.
        let zoom = (px / t.crown.top).min(px * 0.48 / t.crown.radius);
        let (x, y) = (n % columns * cell_w, n / columns * row_h);
        let foot = Vec2::new(x as f32 + cell_w as f32 * 0.5, y as f32 + px * 1.12);
        c.shadow(&view, foot, t.crown.radius * zoom);
        c.mesh(&t.lods[0], &view, foot, zoom, 0.0, 0.0);
        c.text(x + 8, y + 8, name(s));
    }
    c.save(path);
}

fn ground_name(k: GroundKind) -> &'static str {
    match k {
        GroundKind::GrassShort => "GRAS KURZ",
        GroundKind::GrassLong => "GRAS LANG",
        GroundKind::GrassDry => "GRAS TROCKEN",
        GroundKind::Sedge => "SEGGE",
        GroundKind::Reed => "SCHILF",
        GroundKind::Fern => "FARN",
        GroundKind::Flowers => "WIESENBLUMEN",
        GroundKind::TallHerb => "HOCHSTAUDEN",
        GroundKind::Heath => "HEIDE",
        GroundKind::Alpenrose => "ALPENROSE",
        GroundKind::Saplings => "JUNGWUCHS",
        GroundKind::Log => "LIEGENDER STAMM",
        GroundKind::Driftwood => "TREIBHOLZ",
        GroundKind::Stump => "STUMPF",
    }
}

/// Bodenpflanzen: je Art vier Varianten LOD0 formatfüllend, dahinter Variante
/// 0 in LOD1 und beide Stufen in kleiner Verwendungsgröße.
fn ground_sheet(plants: &[GroundPlant], path: &Path) {
    let view = View::new(0.5, 0.5);
    let (cell_w, row_h) = (118usize, 142usize);
    let block = cell_w * 5 + 70;
    let rows = GroundKind::ALL.len().div_ceil(2);
    let mut c = Canvas::new(block * 2, row_h * rows, SOIL);
    for (n, kind) in GroundKind::ALL.into_iter().enumerate() {
        let (x0, y0) = (n % 2 * block, n / 2 * row_h);
        let zoom = |p: &GroundPlant| 50.0 / p.bounds.radius;
        let put = |c: &mut Canvas, p: &GroundPlant, lod: usize, x: usize, zoom: f32| {
            let foot = Vec2::new((x0 + x) as f32, y0 as f32 + 104.0);
            c.shadow(&view, foot, p.bounds.radius * zoom * 0.9);
            c.mesh(&p.lods[lod], &view, foot, zoom, 0.0, 0.0);
        };
        for v in 0..GROUND_VARIANTS {
            let p = &plants[ground_index(kind, v)];
            put(&mut c, p, 0, cell_w / 2 + v * cell_w, zoom(p));
        }
        let p = &plants[ground_index(kind, 0)];
        put(&mut c, p, 1, cell_w / 2 + 4 * cell_w, zoom(p));
        for lod in 0..2 {
            put(&mut c, p, lod, 5 * cell_w + 14 + 32 * lod, zoom(p) * 0.22);
        }
        c.text(x0 + 6, y0 + 6, ground_name(kind));
        c.text(x0 + cell_w * 4 + cell_w / 2 - 2, y0 + 6, "1");
    }
    c.save(path);
}

fn stand_name(k: StandKind) -> &'static str {
    match k {
        StandKind::Spruce => "FICHTE/TANNE",
        StandKind::Larch => "LAERCHE",
        StandKind::Pine => "KIEFER",
        StandKind::MountainPine => "KRUMMHOLZ",
        StandKind::Beech => "BUCHE",
        StandKind::Mixed => "BERGMISCHWALD",
        StandKind::Birch => "BIRKE",
        StandKind::Riparian => "WEICHHOLZAUE",
        StandKind::Hardwood => "HARTHOLZAUE",
        StandKind::Shrub => "GEBUESCH",
    }
}

/// Bestands-Körper, je Typ: Einzelbäume derselben Arten, geschlossen in
/// LOD0–2, Rand schräg, geschlossen von oben.
fn stand_sheet(trees: &[Tree], stands: &[Stand], kinds: &[StandKind], path: &Path) {
    let (slant, high) = (View::new(0.35, 0.55), View::new(0.35, 1.35));
    let (cell_w, row_h) = (232usize, 262usize);
    let mut c = Canvas::new(cell_w * 6, row_h * kinds.len(), SOIL);
    for (j, &kind) in kinds.iter().enumerate() {
        let closed = &stands[stand_index(kind, 0)];
        let zoom = if closed.crown.top < 0.5 { 125.0 } else { 105.0 };
        let y = (j * row_h) as f32 + 175.0;
        let mut put = |k: usize, view: &View, m: &Mesh, dx: f32, dy: f32, turn: f32, r: f32| {
            let foot = Vec2::new((k * cell_w + cell_w / 2) as f32 + dx, y + dy);
            c.shadow(view, foot, r * zoom);
            c.mesh(m, view, foot, zoom, -dy / view.eye.y, turn);
        };
        let list = kind.species();
        for i in 0..6usize {
            let t = &trees[library_index(list[i % list.len()], 2, i % LIBRARY_VARIANTS)];
            let (x, z) = ((i % 3) as f32 - 1.0 + 0.3 * (i / 3) as f32, (i / 3) as f32 - 0.5);
            put(0, &slant, &t.lods[1], x * 62.0, z * 70.0, i as f32, t.crown.radius);
        }
        for (lod, m) in closed.lods.iter().enumerate() {
            put(1 + lod, &slant, m, 0.0, 0.0, 0.0, 0.8);
        }
        put(4, &slant, &stands[stand_index(kind, STAND_CLOSED)].lods[0], 0.0, 0.0, 0.0, 0.7);
        put(5, &high, &closed.lods[0], 0.0, 0.0, 0.0, 0.8);
        c.text(6, j * row_h + 6, stand_name(kind));
        for lod in 0..STAND_LODS {
            c.text((1 + lod) * cell_w + 6, j * row_h + 6, &lod.to_string());
        }
        c.text(4 * cell_w + 6, j * row_h + 6, "RAND");
        c.text(5 * cell_w + 6, j * row_h + 6, "OBEN");
    }
    c.save(path);
}

/// Verwendungsgröße: links Einzelbäume, rechts gekachelte Körper derselben
/// Arten; oben Kronen von 24 px (LOD0/1), unten 11 px (LOD2).
fn stand_area(trees: &[Tree], stands: &[Stand], path: &Path) {
    let view = View::new(0.35, 0.62);
    let kinds = [StandKind::Spruce, StandKind::Mixed, StandKind::Beech, StandKind::Hardwood, StandKind::Riparian];
    let (half, row_h) = (430usize, 190usize);
    let mut c = Canvas::new(half * 2, row_h * kinds.len(), SOIL);
    for (j, kind) in kinds.into_iter().enumerate() {
        for (zoom, x0, y0, lod) in [(30.0f32, 25.0f32, 45.0f32, 1usize), (13.0, 290.0, 40.0, 2)] {
            let (nx, nz) = if lod == 1 { (6i32, 5i32) } else { (7, 6) };
            let mut put = |side: usize, m: &Mesh, wx: f32, wz: f32, turn: f32| {
                // Weltkoordinaten → Bild, Kacheln achsparallel zur Bildebene.
                let foot =
                    Vec2::new((side * half) as f32 + x0 + wx * zoom, (j * row_h) as f32 + y0 + wz * zoom * view.eye.y);
                c.mesh(m, &view, foot, zoom, -wz * zoom * view.eye.y / view.eye.y, turn + 0.35);
            };
            for tz in 0..nz {
                for tx in 0..nx {
                    let k = (tz * nx + tx) as u32;
                    let (wx, wz) = (tx as f32 * STAND_TILE, tz as f32 * STAND_TILE);
                    let quarter = (hash(k * 3) * 4.0).floor() * std::f32::consts::FRAC_PI_2;
                    let last = tx + 1 == nx;
                    let variant = (hash(k * 3 + 1) * 2.0) as usize + if last { STAND_CLOSED } else { 0 };
                    let s = &stands[stand_index(kind, variant)];
                    put(1, &s.lods[lod], wx, wz, if last { 0.0 } else { quarter });
                    let list = kind.species();
                    let near = if list[0] == Species::Spruce { 0.38 } else { 0.52 };
                    let n = (STAND_TILE * STAND_TILE / (near * near)) as u32;
                    for i in 0..n {
                        let q = k * 64 + i;
                        let t = &trees[library_index(
                            list[(hash(q * 5) * list.len() as f32) as usize % list.len()],
                            2,
                            q as usize % LIBRARY_VARIANTS,
                        )];
                        let (dx, dz) = (hash(q * 5 + 1) - 0.5, hash(q * 5 + 2) - 0.5);
                        put(
                            0,
                            &t.lods[lod + 1],
                            wx + dx * STAND_TILE,
                            wz + dz * STAND_TILE,
                            hash(q * 5 + 3) * std::f32::consts::TAU,
                        );
                    }
                }
            }
        }
        c.text(6, j * row_h + 6, stand_name(kind));
    }
    c.save(path);
}

/// Waldrand im gemeinsamen Maßstab: Bäume und Bodenschicht zusammen.
fn meadow(trees: &[Tree], plants: &[GroundPlant], path: &Path) {
    let (w, h) = (1200usize, 520usize);
    let view = View::new(0.5, 0.42);
    let zoom = 420.0;
    let mut c = Canvas::new(w, h, SOIL);
    let mut put = |mesh: &Mesh, radius: f32, x: f32, y: f32, turn: f32| {
        c.shadow(&view, Vec2::new(x, y), radius * zoom);
        c.mesh(mesh, &view, Vec2::new(x, y), zoom, -y / view.eye.y, turn * std::f32::consts::TAU);
    };
    use GroundKind::*;
    use Species::*;
    for i in 0..620u32 {
        let (x, y) = (hash(i * 5) * w as f32, 150.0 + hash(i * 5 + 1) * 380.0);
        // Links trockene Kuppe, Mitte Wiese, rechts nasser Uferstreifen.
        let u = x / w as f32 + 0.05 * (y * 0.03).sin();
        let list: &[GroundKind] = if u < 0.28 {
            &[GrassDry, GrassShort, Heath, Heath, GrassDry, Alpenrose, Saplings]
        } else if u < 0.72 {
            &[GrassLong, GrassShort, GrassShort, Flowers, GrassLong, Flowers, TallHerb, Fern]
        } else {
            &[Sedge, Reed, Sedge, Reed, GrassLong, Fern, TallHerb]
        };
        let kind = list[(hash(i * 5 + 2) * list.len() as f32) as usize % list.len()];
        let p = &plants[ground_index(kind, i as usize % GROUND_VARIANTS)];
        put(&p.lods[0], p.bounds.radius * 0.8, x, y, hash(i * 5 + 3));
    }
    for (kind, x, y, turn) in [
        (Log, 330.0, 440.0, 0.1),
        (Stump, 480.0, 390.0, 0.0),
        (Driftwood, 860.0, 460.0, 0.45),
        (Driftwood, 1060.0, 300.0, 0.1),
    ] {
        let p = &plants[ground_index(kind, 1)];
        put(&p.lods[0], p.bounds.radius * 0.7, x, y, turn);
    }
    for (s, stage, x, y) in [
        (Spruce, 1, 60.0, 210.0),
        (MountainPine, 2, 200.0, 250.0),
        (Birch, 1, 420.0, 230.0),
        (Shrub, 2, 610.0, 260.0),
        (Beech, 1, 740.0, 215.0),
        (Willow, 1, 1000.0, 240.0),
        (Spruce, 0, 270.0, 330.0),
        (Maple, 0, 560.0, 350.0),
    ] {
        let t = &trees[library_index(s, stage, 0)];
        put(&t.lods[0], t.crown.radius, x, y, 0.0);
    }
    c.save(path);
}

fn hash(i: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
    x = (x ^ (x >> 15)).wrapping_mul(0x2c1b_3c6d);
    x = (x ^ (x >> 12)).wrapping_mul(0x297a_2d39);
    (x ^ (x >> 15)) as f32 / u32::MAX as f32
}

/// Mischwald aus der Diorama-Sicht: links Nadelwald, unten Auwald, rechts
/// Laubwald, dazwischen Lichtungen. LOD-Wahl nach Pixelhöhe.
fn forest(trees: &[Tree], path: &Path) {
    let (w, h) = (900usize, 560usize);
    let view = View::new(0.5, 0.75);
    let mut c = Canvas::new(w, h, SOIL);
    let mut placed = vec![];
    let step = 15.0;
    let (nx, ny) = ((w as f32 / step) as u32 + 8, (h as f32 / (step * view.eye.y)) as u32 + 12);
    for j in 0..ny {
        for i in 0..nx {
            let k = j * nx + i;
            let x = (i as f32 - 3.0 + hash(k * 7)) * step;
            let y = (j as f32 - 2.0 + hash(k * 7 + 1)) * step * view.eye.y;
            let (u, v) = (x / w as f32, y / h as f32);
            // Weiche Lichtungen aus zwei Wellen.
            let glade = (u * 9.0 + (v * 7.0).sin()).sin() + (v * 11.0 - u * 5.0).sin();
            if glade < -0.55 + 0.5 * hash(k * 7 + 2) {
                continue;
            }
            let r = hash(k * 7 + 3);
            let pick = |list: &[Species]| list[((r * list.len() as f32) as usize).min(list.len() - 1)];
            let edge = glade < 0.1;
            use Species::*;
            let s = if v > 0.80 {
                pick(&[Willow, Willow, Alder, Alder, Poplar, Shrub])
            } else if v < 0.16 {
                pick(&[MountainPine, MountainPine, Larch, Spruce, Pine, MountainPine])
            } else if u + 0.12 * (v * 9.0).sin() < 0.42 {
                if edge {
                    pick(&[Spruce, Larch, Birch, Pine, Shrub])
                } else {
                    pick(&[Spruce, Spruce, Spruce, Fir, Fir, Pine, Snag])
                }
            } else if edge {
                pick(&[Birch, Shrub, Maple, Pine])
            } else {
                pick(&[Beech, Beech, Maple, Alder, Birch, Spruce])
            };
            let stage =
                if edge { (hash(k * 7 + 4) * 3.4) as usize } else { 1 + (0.6 + hash(k * 7 + 4) * 2.2) as usize };
            placed.push((x, y, &trees[library_index(s, stage.min(3), k as usize % LIBRARY_VARIANTS)], hash(k * 7 + 5)));
        }
    }
    for &(x, y, t, turn) in &placed {
        // Hintere Bäume etwas kleiner: angedeutete Perspektive.
        let zoom = (34.0 + 52.0 * y / h as f32) * (0.85 + 0.3 * turn);
        let px = (t.crown.top) * zoom;
        c.shadow(&view, Vec2::new(x, y), t.crown.radius * zoom * 1.15);
        let lod = if px > 90.0 {
            0
        } else if px > 45.0 {
            1
        } else if px > 16.0 {
            2
        } else {
            3
        };
        c.mesh(&t.lods[lod], &view, Vec2::new(x, y), zoom, -y * view.eye.y.recip(), turn * std::f32::consts::TAU);
    }
    println!("wald: {} Bäume", placed.len());
    c.save(path);
}

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/preview").into());
    let out = Path::new(&out);
    std::fs::create_dir_all(out).expect("Zielordner");
    let start = std::time::Instant::now();
    let trees = library(1);
    let took = start.elapsed();

    println!(
        "Dreiecke je LOD, Mittel über {LIBRARY_VARIANTS} Varianten (reif | Sämling | Krone reif: Basis, Dach, Radius, σ)"
    );
    for s in Species::ALL {
        let mean = |stage: usize, lod: usize| {
            (0..LIBRARY_VARIANTS).map(|v| trees[library_index(s, stage, v)].lods[lod].triangles()).sum::<usize>()
                / LIBRARY_VARIANTS
        };
        let row = |stage| (0..LODS).map(|l| format!("{:>6}", mean(stage, l))).collect::<String>();
        let crown = trees[library_index(s, 2, 0)].crown;
        println!(
            "{:<10}{} |{} | {:.2} {:.2} {:.2} {:.1}",
            name(s),
            row(2),
            row(0),
            crown.base,
            crown.top,
            crown.radius,
            crown.extinction
        );
    }
    let bytes = |lod: usize| -> usize {
        trees.iter().map(|t| t.lods[lod].vertices.len() * size_of::<Vertex>() + t.lods[lod].indices.len() * 4).sum()
    };
    println!(
        "Bibliothek: {} Bäume, {:.0} ms, {:.1} MB ({})",
        trees.len(),
        took.as_secs_f64() * 1e3,
        (0..LODS).map(bytes).sum::<usize>() as f64 / 1e6,
        (0..LODS).map(|l| format!("LOD{l} {:.2}", bytes(l) as f64 / 1e6)).collect::<Vec<_>>().join(", ")
    );
    let size = |m: PackedMesh| (m.vertices.len() * size_of::<PackedVertex>() + m.indices.len() * 2) as f64 / 1e6;
    println!("gepackt: {:.1} MB", trees.iter().flat_map(|t| &t.lods).map(|m| size(pack(m))).sum::<f64>());
    let start = std::time::Instant::now();
    let stands = stands_from(&trees, 1);
    println!(
        "Bestände: {} Körper in {:.0} ms, gepackt {:.1} MB; Dreiecke im Mittel, Dach, Radius",
        stands.len(),
        start.elapsed().as_secs_f64() * 1e3,
        stands.iter().flat_map(|s| &s.lods).map(|m| size(pack(m))).sum::<f64>()
    );
    for k in StandKind::ALL {
        let set = &stands[stand_index(k, 0)..][..STAND_VARIANTS];
        let mean = |lod: usize| set.iter().map(|p| p.lods[lod].triangles()).sum::<usize>() / STAND_VARIANTS;
        let n = (0..STAND_LODS).map(|l| format!("{:>5}", mean(l))).collect::<String>();
        println!("{:<16}{n} | {:.2} {:.2}", stand_name(k), set[0].crown.top, set[0].crown.radius);
    }
    assert_eq!(trees.len(), Species::ALL.len() * LIBRARY_AGES.len() * LIBRARY_VARIANTS);

    stand_sheet(&trees, &stands, &StandKind::ALL[..5], &out.join("bestand-1.png"));
    stand_sheet(&trees, &stands, &StandKind::ALL[5..], &out.join("bestand-2.png"));
    stand_area(&trees, &stands, &out.join("bestand-flaeche.png"));

    use Species::*;
    species_sheet(&trees, &[Spruce, Fir, Larch], &out.join("arten-nadel.png"));
    species_sheet(&trees, &[Pine, MountainPine, Snag], &out.join("arten-kiefer-totholz.png"));
    species_sheet(&trees, &[Beech, Maple, Alder], &out.join("arten-laub.png"));
    species_sheet(&trees, &[Oak, Ash, Maple], &out.join("arten-aue.png"));
    species_sheet(&trees, &[Birch, Poplar, Willow, Shrub], &out.join("arten-pionier.png"));
    let (needle, leafy): (Vec<Species>, Vec<Species>) =
        Species::ALL.iter().partition(|s| matches!(s, Spruce | Fir | Larch | Pine | MountainPine | Snag));
    lod_sheet(&trees, &needle, &out.join("lod-nadel.png"));
    lod_sheet(&trees, &leafy, &out.join("lod-laub.png"));
    let start = std::time::Instant::now();
    let plants = ground_library(1);
    println!(
        "Bodenpflanzen: {} Meshes in {:.0} ms; Dreiecke im Mittel, Höhe, Radius",
        plants.len(),
        start.elapsed().as_secs_f64() * 1e3
    );
    for k in GroundKind::ALL {
        let set = &plants[ground_index(k, 0)..][..GROUND_VARIANTS];
        let mean = |lod: usize| set.iter().map(|p| p.lods[lod].triangles()).sum::<usize>() / GROUND_VARIANTS;
        let n = (0..GROUND_LODS).map(|l| format!("{:>5}", mean(l))).collect::<String>();
        println!("{:<16}{n} | {:.3} {:.3}", ground_name(k), k.height(), set[0].bounds.radius);
    }
    ground_sheet(&plants, &out.join("boden.png"));
    meadow(&trees, &plants, &out.join("waldrand.png"));
    let mature = |list: &[Species]| list.iter().map(|&s| (s, 2)).collect::<Vec<_>>();
    let living: Vec<Species> = Species::ALL.into_iter().filter(|&s| s != Snag).collect();
    close_sheet(&trees, &mature(&living), 300.0, 5, &out.join("nah-300.png"));
    close_sheet(&trees, &mature(&[Beech, Maple, Birch, Willow]), 600.0, 2, &out.join("nah-600-laub.png"));
    close_sheet(&trees, &mature(&[Oak, Ash]), 600.0, 2, &out.join("nah-600-aue.png"));
    close_sheet(&trees, &mature(&[Spruce, Fir, Pine, MountainPine]), 600.0, 2, &out.join("nah-600-nadel.png"));
    forest(&trees, &out.join("wald.png"));
}
