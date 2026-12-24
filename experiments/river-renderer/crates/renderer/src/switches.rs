//! Feature-Schalter: Name → f32, im selben Build umschaltbar (`--set name=wert`,
//! im Viewer per Taste). Jeder Pass deklariert seine Schalter als
//! `pub const SWITCHES: &[Switch]`; `passes::SWITCHES` sammelt sie.
//!
//! In WGSL heißt Schalter `foo_bar` → Konstante `SW_FOO_BAR` (virtuelle Datei
//! `generated/switches.wgsl`, eingebunden von `common/frame.wgsl`), gelesen mit
//! `sw(SW_FOO_BAR)`. In Rust: `switches.get("foo_bar")`.

use std::fmt::Write;

/// Deklaration eines Schalters.
#[derive(Clone, Copy, Debug)]
pub struct Switch {
    pub name: &'static str,
    pub default: f32,
    pub doc: &'static str,
}

/// Größe des Uniform-Arrays (`array<vec4<f32>, 64>` in `common/frame.wgsl`).
pub const MAX_SWITCHES: usize = 256;

#[derive(Clone, Debug)]
pub struct Switches {
    decls: Vec<Switch>,
    values: Vec<f32>,
}

impl Switches {
    pub fn new(decls: &[&[Switch]]) -> Switches {
        let decls: Vec<Switch> = decls.iter().flat_map(|d| d.iter().copied()).collect();
        assert!(decls.len() <= MAX_SWITCHES, "mehr als {MAX_SWITCHES} Schalter");
        for (k, d) in decls.iter().enumerate() {
            assert!(decls[..k].iter().all(|o| o.name != d.name), "Schalter {} doppelt deklariert", d.name);
        }
        let values = decls.iter().map(|d| d.default).collect();
        Switches { decls, values }
    }

    pub fn decls(&self) -> &[Switch] {
        &self.decls
    }

    pub fn values(&self) -> &[f32] {
        &self.values
    }

    fn index(&self, name: &str) -> Option<usize> {
        self.decls.iter().position(|d| d.name == name)
    }

    /// Gleicher Stand wie `old`, bis auf die Schalter `ignored`?
    pub fn same_except(&self, old: &[f32], ignored: &[&str]) -> bool {
        let pairs = self.decls().iter().zip(self.values().iter().zip(old));
        pairs.into_iter().all(|(d, (a, b))| a == b || ignored.contains(&d.name))
    }

    /// Unbekannte Namen sind ein Fehler (Tippfehler sollen auffallen).
    pub fn set(&mut self, name: &str, value: f32) -> Result<(), String> {
        let k = self.index(name).ok_or_else(|| {
            let known: Vec<_> = self.decls.iter().map(|d| d.name).collect();
            format!("unbekannter Schalter `{name}`, bekannt: {}", known.join(", "))
        })?;
        self.values[k] = value;
        Ok(())
    }

    /// Zurück auf die Vorgabe.
    pub fn reset(&mut self, name: &str) -> Result<(), String> {
        let default = self.decls.iter().find(|d| d.name == name).map_or(0.0, |d| d.default);
        self.set(name, default)
    }

    /// `name=wert`, wie auf der Kommandozeile.
    pub fn set_from_arg(&mut self, arg: &str) -> Result<(), String> {
        let (name, value) = arg.split_once('=').ok_or_else(|| format!("--set {arg}: erwartet name=wert"))?;
        let value: f32 = value.trim().parse().map_err(|_| format!("--set {arg}: `{value}` ist keine Zahl"))?;
        self.set(name.trim(), value)
    }

    pub fn get(&self, name: &str) -> f32 {
        match self.index(name) {
            Some(k) => self.values[k],
            None => panic!("Schalter `{name}` nicht deklariert"),
        }
    }

    pub fn on(&self, name: &str) -> bool {
        self.get(name) != 0.0
    }

    /// Schaltet Ein/Aus: 0 → Vorgabe (bzw. 1, wenn die Vorgabe 0 ist), sonst 0.
    pub fn toggle(&mut self, k: usize) {
        let d = self.decls[k].default;
        self.values[k] = if self.values[k] != 0.0 {
            0.0
        } else if d != 0.0 {
            d
        } else {
            1.0
        };
    }

    pub fn uniform(&self) -> [[f32; 4]; MAX_SWITCHES / 4] {
        let mut out = [[0.0; 4]; MAX_SWITCHES / 4];
        for (k, v) in self.values.iter().enumerate() {
            out[k / 4][k % 4] = *v;
        }
        out
    }

    /// Inhalt von `generated/switches.wgsl`.
    pub fn wgsl(&self) -> String {
        let mut s = String::from("// generiert aus renderer/src/switches.rs, nicht editieren\n");
        for (k, d) in self.decls.iter().enumerate() {
            let _ = writeln!(s, "const SW_{}: u32 = {k}u; // {}", d.name.to_uppercase(), d.doc);
        }
        s
    }

    pub fn describe(&self) -> String {
        self.decls.iter().zip(&self.values).map(|(d, v)| format!("{}={v}", d.name)).collect::<Vec<_>>().join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &[Switch] = &[Switch { name: "sun", default: 1.0, doc: "Sonne" }];
    const B: &[Switch] = &[Switch { name: "exposure", default: 1.5, doc: "Belichtung" }];

    #[test]
    fn set_get_toggle_and_uniform() {
        let mut s = Switches::new(&[A, B]);
        s.set_from_arg("exposure=2.5").unwrap();
        assert_eq!(s.get("exposure"), 2.5);
        s.toggle(0);
        assert!(!s.on("sun"));
        s.toggle(0);
        assert_eq!(s.get("sun"), 1.0);
        assert_eq!(s.uniform()[0][1], 2.5);
        assert!(s.wgsl().contains("const SW_EXPOSURE: u32 = 1u;"));
        assert!(s.set_from_arg("sunn=0").unwrap_err().contains("bekannt: sun, exposure"));
    }
}
