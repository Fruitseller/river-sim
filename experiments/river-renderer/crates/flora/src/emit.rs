//! Plan → Dreiecke: Röhren, Laub-Elemente und die Fernhülle.

use crate::plan::{Blade, Plan, Shell, Tube, along, mix, wind};
use crate::rng::Rng;
use crate::shade::ShadeGrid;
use crate::{Mesh, Vertex};
use glam::Vec3;
use std::f32::consts::TAU;

pub(crate) struct Emit<'a> {
    pub plan: &'a Plan,
    pub grid: &'a ShadeGrid,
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
                (0, 0) if t.spots > 0.0 => (8, 36),
                (0, 0) => (if trunks > 1 { 6 } else { 8 }, t.points.len()),
                (0, 1) => (if limbs > 40 { 3 } else { 5 }, t.points.len()),
                (0, _) => (if bare { 3 } else { 2 }, t.points.len()),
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
                Shell::Hull => self.hull(&mut mesh, scale),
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
        for r in 0..rings {
            let k = r as f32 / (rings - 1) as f32;
            let f = k * (t.points.len() - 1) as f32;
            let i = (f as usize).min(t.points.len() - 2);
            let w = f - i as f32;
            let centre = along(&t.points, k);
            let radius = mix(t.radii[i], t.radii[i + 1], w) * widen;
            // Borke: dunkle Bänder über den halben Umfang; einzelne Flecken
            // wären auf dem schmalen Stamm nicht zu sehen. Ferne Stufen und
            // Äste tragen das Mittel.
            let banded = lod == 0 && t.order == 0;
            let (band, turn) = (rng.unit() < 2.0 * t.spots, rng.unit() * sides as f32);
            for s in 0..sides {
                let a = TAU * (s as f32 + 0.5 * (r % 2) as f32) / sides as f32;
                let n = u * a.cos() + v * a.sin();
                let mut color = t.color[0].lerp(t.color[1], k);
                if t.spots > 0.0 {
                    let dark = match banded {
                        true if band && (s + turn as usize) % sides < sides / 2 => 1.0,
                        true => 0.0,
                        false => t.spots,
                    };
                    color *= 1.0 - 0.85 * dark;
                }
                let p = centre + n * radius;
                mesh.vertices.push(Vertex {
                    position: p.into(),
                    normal: n.into(),
                    color: color.into(),
                    ao: self.grid.sample(p),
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
    }

    fn blade(&self, mesh: &mut Mesh, b: &Blade, scale: f32) {
        let first = mesh.vertices.len() as u32;
        let side = b.dir.cross(b.up).normalize_or(Vec3::X);
        let face = if b.up.dot(b.bend) < 0.0 { -b.up } else { b.up };
        // Um die Mitte wachsen, damit die Eichung das Laub nicht verschiebt.
        let base = b.base - b.dir * (b.len * (scale - 1.0) * 0.5);
        let (len, width) = (b.len * scale, b.width * scale);
        for (u, v) in [(0.0f32, 0.0f32), (0.45, -1.0), (0.45, 1.0), (1.0, 0.0)] {
            let p = base + b.dir * (len * u) + side * (width * 0.5 * v)
                - b.up * (width * 0.14 * v.abs())
                - Vec3::Y * (len * b.droop * u * u);
            let n = (face + side * (0.45 * v)).normalize_or(Vec3::Y);
            let bend = if b.leaf > 0.0 { self.normal_bend } else { 0.0 };
            mesh.vertices.push(Vertex {
                position: p.into(),
                normal: n.lerp(b.bend, bend).normalize_or(Vec3::Y).into(),
                color: b.color.into(),
                ao: self.grid.sample(p) * b.shade * mix(b.root_shade, 1.0, u),
                leaf: b.leaf,
                wind: (b.wind + 0.08 * u).min(1.0),
                phase: b.phase,
            });
        }
        mesh.indices.extend([first, first + 2, first + 3, first, first + 3, first + 1]);
    }

    /// Spitzen aller LOD0-Blätter: daran misst die Fernhülle ihre Form.
    fn tips(&self) -> Vec<(Vec3, Vec3)> {
        self.plan.blades[0].iter().map(|b| (b.base + b.dir * b.len, b.color)).collect()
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

    /// Geschlossene Hülle: zwei Sechseck-Ringe, Dach und Boden, jede Ecke an
    /// der äußersten Laubspitze ihrer Richtung.
    fn hull(&self, mesh: &mut Mesh, scale: f32) {
        const SIDES: usize = 6;
        let tips = self.tips();
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = Vec3::splat(f32::MIN);
        for (p, _) in &tips {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        let centre = (lo + hi) * 0.5;
        let half = ((hi - lo) * 0.5).max(Vec3::splat(1e-4));
        let color = tips.iter().map(|t| t.1).sum::<Vec3>() / tips.len() as f32;
        // Im auf die Einheitskugel gestauchten Raum, damit flache Schirme wie
        // runde Kuppeln behandelt werden.
        let unit: Vec<Vec3> = tips.iter().map(|t| (t.0 - centre) / half).collect();
        let vertex = |d: Vec3| {
            let r = unit.iter().filter(|q| q.dot(d) > 0.82 * q.length()).map(|q| q.dot(d)).fold(0.35, f32::max);
            let p = centre + d * half * (r * scale);
            self.shell_vertex(
                p,
                d / half * half.min_element() + Vec3::Y * 0.15,
                color,
                (p - centre).with_y(0.0).length() / half.x,
            )
        };
        let first = mesh.vertices.len() as u32;
        let n = SIDES as u32;
        mesh.vertices.push(vertex(Vec3::Y));
        for (ring, y) in [0.42f32, -0.40].into_iter().enumerate() {
            for s in 0..SIDES {
                let a = TAU * (s as f32 + 0.5 * ring as f32) / SIDES as f32;
                let r = (1.0 - y * y).sqrt();
                let mut v = vertex(Vec3::new(a.cos() * r, y, a.sin() * r));
                // Fleckig wie die Teilkronen, statt glatt wie ein Ball.
                v.ao *= if s % 2 == ring { 1.2 } else { 0.7 };
                mesh.vertices.push(v);
            }
        }
        mesh.vertices.push(vertex(-Vec3::Y));
        let (up, down, nadir) = (first + 1, first + 1 + n, first + 1 + 2 * n);
        for s in 0..n {
            let t = (s + 1) % n;
            mesh.indices.extend([first, up + t, up + s]);
            mesh.indices.extend([up + s, up + t, down + s]);
            mesh.indices.extend([up + t, down + t, down + s]);
            mesh.indices.extend([down + s, down + t, nadir]);
        }
    }
}
