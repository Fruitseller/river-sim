//! Kleiner Zufall ohne Abhängigkeit (SplitMix64).
//!
//! Jeder Teil eines Körpers zieht aus einem EIGENEN Strom, dessen Startwert aus
//! Seed und Index gehasht ist. Kommt mit dem Alter eines Baums ein Ast dazu,
//! ändern sich die übrigen deshalb nicht.

use glam::Vec3;
use std::f32::consts::TAU;

#[derive(Clone)]
pub struct Rng(u64);

fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

impl Rng {
    /// Strom für einen Teil des Körpers, z. B. `[Etage, Ast]`.
    pub fn new(seed: u64, part: &[u64]) -> Self {
        let mut s = mix(seed.wrapping_add(0x9e37_79b9_7f4a_7c15));
        for &p in part {
            s = mix(s ^ p.wrapping_add(0x9e37_79b9_7f4a_7c15).wrapping_mul(0xd6e8_feb8_6659_fd93));
        }
        Rng(s)
    }

    /// 64 Zufallsbits.
    pub fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        mix(self.0)
    }

    /// Gleichverteilt in [0, 1).
    pub fn unit(&mut self) -> f32 {
        (self.bits() >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }

    /// Gleichverteilt in [−a, a).
    pub fn sym(&mut self, a: f32) -> f32 {
        self.range(-a, a)
    }

    pub fn chance(&mut self, p: f32) -> bool {
        self.unit() < p
    }

    /// Ganzzahl in [a, b], beide Enden möglich.
    pub fn count(&mut self, a: usize, b: usize) -> usize {
        a + (self.bits() % (b - a + 1) as u64) as usize
    }

    /// Gleichverteilte Richtung.
    pub fn dir(&mut self) -> Vec3 {
        let y = self.sym(1.0);
        let r = (1.0 - y * y).max(0.0).sqrt();
        let a = self.unit() * TAU;
        Vec3::new(a.cos() * r, y, a.sin() * r)
    }

    /// `n`, um höchstens `angle` (rad) in zufälliger Richtung gekippt.
    pub fn tilt(&mut self, n: Vec3, angle: f32) -> Vec3 {
        (n + self.dir() * (angle.tan() * self.unit())).normalize()
    }
}
