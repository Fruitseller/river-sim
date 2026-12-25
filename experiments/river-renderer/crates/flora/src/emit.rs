//! Plan → Dreiecke: Röhren, Laub-Elemente und die Fernhülle.

use crate::plan::{Blade, Outline, Plan, Shell, Tube, along, mix, smooth, wind};
use crate::shade::ShadeGrid;
use crate::{Mesh, Vertex};
use bake::Rng;
use glam::{Quat, Vec3};
use std::f32::consts::TAU;

/// Moos und helles Kernholz (lineare Albedo).
const MOSS: Vec3 = Vec3::new(0.085, 0.120, 0.024);
const HEARTWOOD: Vec3 = Vec3::new(0.42, 0.30, 0.17);

/// Querbänder am Birkenstamm.
const BANDS: usize = 13;

/// Körper der fernsten Stufe von Laubkronen (je 8 Dreiecke).
const BODIES: usize = 3;

pub(crate) struct Emit<'a> {
    pub plan: &'a Plan,
    pub grid: &'a ShadeGrid,
    /// Anteil der Kronenkugel an der Laubnormale: 0 Blattfläche … 1 Kugel.
    pub normal_bend: f32,
}

impl Emit<'_> {
    /// Eine LOD-Stufe; `scale` vergrößert das Laub (Eichung auf LOD0).
    pub fn lod(&self, lod: usize, scale: f32) -> Mesh {
        let mut mesh = Mesh::default();
        let trunks = self.plan.tubes.iter().filter(|t| t.order == 0).count();
        let limbs = self.plan.tubes.iter().filter(|t| t.order == 1).count();
        // Astwerk fast kahler Bäume zählt in jeder Stufe zur Silhouette.
        let bare = self.plan.shell == Shell::Bare;
        let mut drawn = 0;
        for t in &self.plan.tubes {
            let (sides, rings) = match (lod, t.order) {
                (0, 0) if trunks > 1 => (5, 12),
                (0, 0) if t.bark.spots > 0.0 => (10, 4 * BANDS),
                (0, 0) => (12, 20),
                (0, 1) => (if limbs > 40 { 3 } else { 5 }, t.points.len()),
                (0, 3) => (9, t.points.len()),
                (0, _) => (if bare { 3 } else { 2 }, t.points.len()),
                (1, 3) => (5, 3),
                (1, 0) => (if trunks > 1 { 3 } else { 5 }, if trunks > 1 { 4 } else { 7 }),
                (1, 1) if limbs <= 40 => (3, 3.min(t.points.len())),
                (2, 0) => (3, if trunks > 1 { 2 } else { 3 }),
                (3, 0) if drawn == 0 => (3, if bare { 3 } else { 2 }),
                _ => continue,
            };
            drawn += 1;
            // Wenige Seiten: Umfang wahren, sonst wird der Stamm schmaler.
            let widen = [1.0, 1.06, 1.18, 1.18][lod] * if bare { scale } else { 1.0 };
            self.tube(&mut mesh, t, sides, rings, widen, lod);
        }
        match lod {
            0..=2 => self.plan.blades[lod].iter().for_each(|b| self.blade(&mut mesh, b, scale)),
            _ => match self.plan.shell {
                Shell::Tiers => self.tiers(&mut mesh, scale),
                Shell::Hull => self.bodies(&mut mesh, scale),
                Shell::Bare => {
                    let mut stubs: Vec<&Blade> = self.plan.blades[2].iter().collect();
                    stubs.sort_by(|a, b| b.len.total_cmp(&a.len));
                    stubs.iter().take(4).for_each(|b| self.blade(&mut mesh, b, scale));
                }
            },
        }
        mesh
    }

    fn tube(&self, mesh: &mut Mesh, t: &Tube, sides: usize, rings: usize, widen: f32, lod: usize) {
        let first = mesh.vertices.len() as u32;
        let mut rng = Rng::new(t.phase.to_bits() as u64, &[t.points[0].x.to_bits() as u64]);
        let axis = (t.points[t.points.len() - 1] - t.points[0]).normalize_or(Vec3::Y);
        let u = axis.any_orthonormal_vector();
        let v = axis.cross(u);
        let (foot, top) = (t.points[0].y, t.points[t.points.len() - 1].y);
        // Risse und Rippen wechseln sich ab, unterschiedlich tief.
        let grooves: Vec<f32> = (0..sides).map(|s| rng.range(0.4, 1.0) * if s % 2 == 0 { 1.0 } else { -1.0 }).collect();
        let near = lod == 0 && matches!(t.order, 0 | 3);
        let banded = near && t.bark.spots > 0.0;
        let mut window = (0.0, 0.0);
        let buttress = rng.unit() * TAU;
        for r in 0..rings {
            let mut k = r as f32 / (rings - 1) as f32;
            if near && t.order == 0 && r > 0 {
                // Ein Ring unter der Erde, die übrigen am Fuß dichter: dort
                // sitzen die Wurzelanläufe.
                let mut h = (r - 1) as f32 / (rings - 2) as f32;
                if banded {
                    // Birke: je vier Ringe fassen ein Querband scharf ein.
                    let (group, part) = ((r / 4) as f32, r % 4);
                    if part == 0 {
                        window = (rng.range(0.0, 0.45), rng.unit());
                    }
                    let edge = [0.0, 0.08, 0.30, 0.38][part] * if (group as u32).is_multiple_of(3) { 0.5 } else { 1.0 };
                    h = if r + 1 == rings { 1.0 } else { (group + window.0 + edge) / BANDS as f32 };
                }
                k = (h.powf(1.35) * top * 1.004 - 0.004 * top - foot) / (top - foot);
            }
            let f = k * (t.points.len() - 1) as f32;
            let i = (f as usize).min(t.points.len() - 2);
            let w = f - i as f32;
            let centre = along(&t.points, k);
            let radius = mix(t.radii[i], t.radii[i + 1], w) * widen;
            // Borke: dunkle Bänder über den halben Umfang; einzelne Flecken
            // wären auf dem schmalen Stamm nicht zu sehen. Ferne Stufen und
            // Äste tragen das Mittel.
            let dark_ring = banded && matches!(r % 4, 1 | 2);
            let up = (centre.y / self.plan.height).max(0.0);
            let flare = t.bark.roots * (-up * 26.0).exp();
            for (s, groove) in grooves.iter().enumerate() {
                // Versetzte Ringe runden den Stamm; nah tragen die Seiten aber
                // Risse und Wurzeln und müssen senkrecht durchlaufen.
                let stagger = if near { 0.0 } else { 0.5 * (r % 2) as f32 };
                let a = TAU * (s as f32 + stagger) / sides as f32;
                let n = u * a.cos() + v * a.sin();
                let mut color = t.color[0].lerp(t.color[1], if t.order == 0 { smooth(0.2, 0.7, k) } else { k });
                if t.bark.spots > 0.0 {
                    let dark = match near {
                        true => {
                            let q = (s as f32 / sides as f32 + window.1).fract();
                            if dark_ring && q < t.bark.spots * 2.2 { 1.0 } else { 0.0 }
                        }
                        false => t.bark.spots,
                    };
                    color *= 1.0 - 0.85 * dark;
                }
                if near {
                    color *= (1.0 + t.bark.streaks * (0.75 * groove + 0.75 * rng.sym(1.0))).max(0.12);
                }
                // Der Fuß ist feucht und dunkel.
                if t.bark.roots > 0.0 {
                    color *= mix(0.62, 1.0, smooth(0.0, 0.09, up));
                }
                if t.bark.moss > 0.0 {
                    let cover = t.bark.moss * smooth(-0.1, 0.9, n.y + if near { rng.sym(0.5) } else { 0.0 });
                    color = color.lerp(MOSS, cover);
                }
                // Liegendes Holz: die Unterseite sieht nur den Boden.
                let ground = if t.order == 3 { mix(0.35, 1.0, smooth(-0.9, 0.4, n.y)) } else { 1.0 };
                let rib = t.bark.buttress * (5.0 * a + buttress).cos() * (1.2 - up).max(0.0);
                let root = 1.0 + rib + flare * (1.0 + if near { 0.75 * (4.0 * a + buttress).cos() } else { 0.0 });
                let p = centre + n * (radius * root);
                mesh.vertices.push(Vertex {
                    position: p.into(),
                    normal: n.into(),
                    color: color.into(),
                    ao: self.grid.sample(p) * ground,
                    leaf: 0.0,
                    wind: mix(t.wind[i], t.wind[i + 1], w),
                    phase: t.phase,
                });
            }
        }
        let n = sides as u32;
        for r in 0..rings as u32 - 1 {
            // Zwei Seiten: ein flaches Band für Zweige im Laub.
            for s in 0..if n == 2 { 1 } else { n } {
                let [a, b] = [first + r * n + s, first + r * n + (s + 1) % n];
                // Versetzte Ringe: die Diagonale wechselt je Reihe.
                if r % 2 == 0 {
                    mesh.indices.extend([a, a + n, b, b, a + n, b + n]);
                } else {
                    mesh.indices.extend([a, b + n, b, a, a + n, b + n]);
                }
            }
        }
        if t.order == 3 {
            self.cut(mesh, first + (rings as u32 - 1) * n, n, axis);
            if axis.y < 0.5 {
                self.cut(mesh, first, n, -axis);
            }
        }
    }

    /// Schnittfläche eines Totholz-Stücks: helles Kernholz, Rand wie die Rinde.
    fn cut(&self, mesh: &mut Mesh, ring: u32, sides: u32, normal: Vec3) {
        let first = mesh.vertices.len() as u32;
        let edge: Vec<Vertex> = mesh.vertices[ring as usize..(ring + sides) as usize].to_vec();
        let centre = edge.iter().map(|v| Vec3::from(v.position)).sum::<Vec3>() / sides as f32;
        let heart = edge.iter().map(|v| Vec3::from(v.color)).sum::<Vec3>() / sides as f32;
        let vertex = |v: Vertex, p: Vec3, color: Vec3| Vertex {
            position: p.into(),
            normal: normal.into(),
            color: color.into(),
            ao: 0.9,
            ..v
        };
        mesh.vertices.push(vertex(edge[0], centre, heart.lerp(HEARTWOOD, 0.45)));
        mesh.vertices
            .extend(edge.iter().map(|&v| vertex(v, v.position.into(), Vec3::from(v.color).lerp(HEARTWOOD, 0.8))));
        for s in 0..sides {
            let (a, b) = (first + 1 + s, first + 1 + (s + 1) % sides);
            mesh.indices.extend([first, b, a]);
        }
    }

    fn blade(&self, mesh: &mut Mesh, b: &Blade, scale: f32) {
        let first = mesh.vertices.len() as u32;
        let side = b.dir.cross(b.up).normalize_or(Vec3::X);
        let face = if b.up.dot(b.bend) < 0.0 { -b.up } else { b.up };
        // Um die Mitte wachsen, damit die Eichung das Laub nicht verschiebt.
        let base = b.base - b.dir * (b.len * (scale - 1.0) * 0.5);
        let (len, width) = (b.len * scale, b.width * scale);
        // Ein nahes Blatt ist tiefer gefaltet und längs gewölbt.
        let (fold, tilt, arch) =
            if matches!(b.outline, Outline::Fold(..)) { (0.22, 0.70, 0.40) } else { (0.14, 0.45, 0.0) };
        // `half`: Blatthälfte, deren Normale ein Punkt auf der Mittelrippe trägt.
        let mut corner = |u: f32, v: f32, half: f32| {
            let p = base + b.dir * (len * u) + side * (width * 0.5 * v)
                - b.up * (width * fold * v.abs())
                - Vec3::Y * (len * b.droop * u * u);
            let n = (face + side * (tilt * (v + 0.6 * half)) + b.dir * (arch * (u - 0.4))).normalize_or(Vec3::Y);
            let bend = if b.leaf > 0.0 { self.normal_bend } else { 0.0 };
            mesh.vertices.push(Vertex {
                position: p.into(),
                normal: n.lerp(b.bend, bend).normalize_or(Vec3::Y).into(),
                color: b.color.into(),
                ao: self.grid.sample(p) * b.shade * mix(b.root_shade, 1.0, u),
                leaf: b.leaf,
                wind: (b.wind + b.flex * u).min(1.0),
                phase: b.phase,
            });
        };
        match b.outline {
            Outline::Needle => {
                corner(0.0, -1.0, 0.0);
                corner(0.0, 1.0, 0.0);
                corner(1.0, 0.0, 0.0);
            }
            Outline::Leaf(right, left) => {
                corner(0.0, 0.0, 0.0);
                right.iter().for_each(|&(u, v)| corner(u, v, 0.0));
                corner(1.0, 0.0, 0.0);
                left.iter().rev().for_each(|&(u, v)| corner(u, -v, 0.0));
            }
            // Beide Hälften teilen nur den Ansatz: das Blatt bleibt EIN
            // zusammenhängendes Element, die Rippe trotzdem eine Kante.
            Outline::Fold(right, left) => {
                corner(0.0, 0.0, 0.0);
                corner(right, 1.0, 0.0);
                corner(1.0, 0.0, 1.0);
                corner(1.0, 0.0, -1.0);
                corner(left, -1.0, 0.0);
                mesh.indices.extend([0, 1, 2, 0, 3, 4].map(|k| first + k));
                return;
            }
        }
        for k in first + 1..mesh.vertices.len() as u32 - 1 {
            mesh.indices.extend([first, k, k + 1]);
        }
    }

    /// Spitzen aller LOD0-Blätter: daran misst die Fernhülle ihre Form.
    fn tips(&self) -> Vec<(Vec3, Vec3)> {
        self.plan.blades[0].iter().filter(|b| b.leaf > 0.0).map(|b| (b.base + b.dir * b.len, b.color)).collect()
    }

    fn shell_vertex(&self, p: Vec3, n: Vec3, color: Vec3, reach: f32) -> Vertex {
        Vertex {
            position: p.into(),
            normal: n.normalize_or(Vec3::Y).into(),
            color: color.into(),
            ao: self.grid.sample(p),
            leaf: 1.0,
            wind: wind(p.y, self.plan.height, reach),
            phase: 0.0,
        }
    }

    /// Vier Schirme mit gezacktem Rand; Radien aus den echten Astspitzen.
    fn tiers(&self, mesh: &mut Mesh, scale: f32) {
        const TIERS: usize = 4;
        const SIDES: usize = 6;
        let tips = self.tips();
        let low = tips.iter().map(|t| t.0.y).fold(f32::MAX, f32::min);
        let high = tips.iter().map(|t| t.0.y).fold(f32::MIN, f32::max);
        let color = tips.iter().map(|t| t.1).sum::<Vec3>() / tips.len() as f32;
        let widest = tips.iter().map(|t| t.0.with_y(0.0).length()).fold(1e-4, f32::max);
        for k in 0..TIERS {
            // Bänder werden nach oben kürzer, wie die Etagen selbst.
            let edge = |k: usize| low + (high - low) * (k as f32 / TIERS as f32).powf(0.88);
            let (y0, y1) = (edge(k), edge(k + 1));
            let apex_y = if k + 1 == TIERS { high } else { y1 + 0.45 * (y1 - y0) };
            let band: Vec<Vec3> = tips.iter().map(|t| t.0).filter(|p| p.y >= y0 && p.y <= y1).collect();
            let axis = along(&self.plan.tubes[0].points, (apex_y / self.plan.height * 0.9 + 0.1).min(1.0));
            let first = mesh.vertices.len() as u32;
            let apex = Vec3::new(axis.x, apex_y, axis.z);
            mesh.vertices.push(self.shell_vertex(apex, Vec3::Y, color, 0.0));
            for s in 0..SIDES {
                let a = TAU * (s as f32 + 0.5 * (k % 2) as f32) / SIDES as f32;
                let out = Vec3::new(a.cos(), 0.0, a.sin());
                let reach = band
                    .iter()
                    .map(|p| p.with_y(0.0))
                    .filter(|p| p.dot(out) > 0.8 * p.length())
                    .map(|p| p.dot(out))
                    .fold(0.0, f32::max);
                let notch = if s % 2 == 0 { 1.0 } else { 0.72 };
                let r = reach.max(0.02 * widest) * notch * scale;
                let p = out * r + Vec3::Y * mix(y0, y1, if s % 2 == 0 { 0.05 } else { 0.22 });
                mesh.vertices.push(self.shell_vertex(p, out * 0.75 + Vec3::Y * 0.6, color, r / widest));
            }
            for s in 0..SIDES as u32 {
                mesh.indices.extend([first, first + 1 + (s + 1) % SIDES as u32, first + 1 + s]);
            }
        }
    }

    /// Drei versetzte, verkippte Oktaeder, jedes an die Laubspitzen SEINES
    /// Kronenteils angepasst: die Kontur bleibt gelappt statt rund.
    fn bodies(&self, mesh: &mut Mesh, scale: f32) {
        let tips = self.tips();
        let widest = tips.iter().map(|t| t.0.with_y(0.0).length()).fold(1e-4, f32::max);
        let crown = tips.iter().map(|t| t.0).sum::<Vec3>() / tips.len().max(1) as f32;
        // Um diese Achse gekippt liegt eine Fläche oben: der Körper wirkt
        // rund statt wie ein stehender Rhombus.
        let tilt = Vec3::new(1.0, 0.0, -1.0).normalize();
        for (i, part) in split::<BODIES>(&tips).iter().enumerate().filter(|(_, p)| !p.is_empty()) {
            let lo = part.iter().fold(Vec3::splat(f32::MAX), |a, t| a.min(t.0));
            let hi = part.iter().fold(Vec3::splat(f32::MIN), |a, t| a.max(t.0));
            let (centre, half) = ((lo + hi) * 0.5, ((hi - lo) * 0.5).max(Vec3::splat(1e-4)));
            // Beim Eichen rücken die Körper mit zusammen, sonst reißen sie auseinander.
            let seat = crown + (centre - crown) * scale.min(1.0);
            let color = part.iter().map(|t| t.1).sum::<Vec3>() / part.len() as f32;
            let unit: Vec<Vec3> = part.iter().map(|t| (t.0 - centre) / half).collect();
            let turn = Quat::from_rotation_y(0.5 + 2.4 * i as f32) * Quat::from_axis_angle(tilt, 0.955);
            let first = mesh.vertices.len() as u32;
            for axis in [Vec3::Y, Vec3::X, Vec3::Z, -Vec3::X, -Vec3::Z, -Vec3::Y] {
                let d = turn * axis;
                let r = unit.iter().filter(|q| q.dot(d) > 0.82 * q.length()).map(|q| q.dot(d)).fold(0.45, f32::max);
                let p = seat + d * half * (r * scale);
                let mut v = self.shell_vertex(p, d + Vec3::Y * 0.15, color, p.with_y(0.0).length() / widest);
                v.ao *= mix(0.45, 1.15, smooth(-0.8, 0.8, d.y));
                mesh.vertices.push(v);
            }
            for s in 0..4 {
                let (a, b) = (first + 1 + s, first + 1 + (s + 1) % 4);
                mesh.indices.extend([first, b, a, a, b, first + 5]);
            }
        }
    }
}

/// Teilt die Laubspitzen in `N` räumliche Gruppen (k-Means mit
/// weit auseinanderliegenden Startpunkten).
fn split<const N: usize>(tips: &[(Vec3, Vec3)]) -> [Vec<(Vec3, Vec3)>; N] {
    let mean = |t: &[(Vec3, Vec3)]| t.iter().map(|t| t.0).sum::<Vec3>() / t.len().max(1) as f32;
    let mut seeds = [mean(tips); N];
    for i in 0..N {
        let far = |p: Vec3| seeds[..i.max(1)].iter().map(|s| s.distance(p)).fold(f32::MAX, f32::min);
        seeds[i] = tips.iter().map(|t| t.0).max_by(|a, b| far(*a).total_cmp(&far(*b))).unwrap_or_default();
    }
    let mut parts = std::array::from_fn(|_| vec![]);
    for _ in 0..6 {
        parts = std::array::from_fn(|_| vec![]);
        for t in tips {
            let near = (0..N).min_by(|&a, &b| seeds[a].distance(t.0).total_cmp(&seeds[b].distance(t.0)));
            parts[near.unwrap_or(0)].push(*t);
        }
        seeds = std::array::from_fn(|i| if parts[i].is_empty() { seeds[i] } else { mean(&parts[i]) });
    }
    parts
}
