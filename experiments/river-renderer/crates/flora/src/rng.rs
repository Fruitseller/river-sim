//! Kleiner Zufall ohne Abhängigkeit (SplitMix64).
//!
//! Jeder Ast, jede Teilkrone zieht aus einem EIGENEN Strom, dessen Startwert
//! aus Baum-Seed und Index gehasht ist. Kommt mit dem Alter ein Ast dazu,
//! ändern sich die übrigen deshalb nicht.

use glam::Vec3;
use std::f32::consts::TAU;

pub(crate) struct Rng(u64);

fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

impl Rng {
    /// Strom für einen Teil des Baums, z. B. `[Etage, Ast]`.
    pub fn new(seed: u64, part: &[u64]) -> Self {
        let mut s = mix(seed.wrapping_add(0x9e37_79b9_7f4a_7c15));
        for &p in part {
            s = mix(s ^ p.wrapping_add(0x9e37_79b9_7f4a_7c15).wrapping_mul(0xd6e8_feb8_6659_fd93));
        }
        Rng(s)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        mix(self.0)
    }

    /// Gleichverteilt in [0, 1).
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }

    /// Gleichverteilt in [−a, a).
    pub fn sym(&mut self, a: f32) -> f32 {
        self.range(-a, a)
    }

    /// Gleichverteilte Richtung.
    pub fn dir(&mut self) -> Vec3 {
        let y = self.sym(1.0);
        let r = (1.0 - y * y).max(0.0).sqrt();
        let a = self.unit() * TAU;
        Vec3::new(a.cos() * r, y, a.sin() * r)
    }
}
