//! Stellwerte: `--set name=wert`, im Shader `$name`. Eine Tabelle, damit
//! Rust, WGSL und Hilfetext nicht auseinanderlaufen.

use anyhow::{Context, bail};

pub const PARAMS: &[(&str, f32, &str)] = &[
    ("debug", 0.0, "Ansicht: 0 Bild, 1 Iterationen, 2 Normale, 3 Schicht, 4 Makrofarbe, 5 Überhänge"),
    ("erode_k", 0.011, "Einschnitt je Schritt der Relief-Verstärkung"),
    ("erode_diff", 0.03, "Hangglättung je Schritt der Verstärkung"),
    ("erode_noise", 0.6, "Startrauschen der Verstärkung (Welt)"),
    ("sun", 3.6, "Bestrahlungsstärke der Sonne"),
    ("sky", 1.0, "Himmelshelligkeit gegen die Sonne"),
    ("sky_mie", 1.0, "Dunstanteil des Himmels"),
    ("sun_soft", 2.0, "Halbschattenbreite, 1 = physikalisch"),
    ("air", 0.8, "Luftperspektive"),
    ("river_wave", 0.8, "Wellengang im Fluss"),
    ("water_sigma", 1.0, "Trübung des Wassers"),
    ("caustic", 0.12, "Kaustik auf dem Flussbett"),
    ("leaf_sun", 1.0, "Sonnenlicht im Laub"),
    ("leaf_sky", 0.8, "Himmelslicht im Laub"),
    ("exposure", 1.65, "Belichtung in Blenden"),
    ("sharpen", 0.5, "Schärfe der Ausgabe"),
    ("contrast", 1.4, "Kontrast der Ausgabe"),
    ("saturation", 1.35, "Sättigung der Ausgabe"),
    ("gi_batches", 12.0, "Strahlbündel je Atlas-Durchgang (× 12 Richtungen)"),
    ("gi_bounces", 2.0, "Durchgänge des Strahlungsatlas"),
    ("trees", 1.0, "Baumdichte, 0 = ohne Wald"),
    ("clouds", 0.33, "Bewölkung, 0 = aus"),
    ("cloud_x", 0.0, "Versatz des Wolkenfelds"),
    ("cloud_z", 80.0, "Versatz des Wolkenfelds"),
    ("cloud_shadow", 0.85, "Stärke der Wolkenschatten"),
    ("shell", 1.0, "Weite der Felsschale (Überhänge), 0 = aus"),
    ("karis", 1.0, "Helligkeitsgewicht beim Mitteln (0 für Messungen)"),
    ("ref_bounces", 5.0, "Reflexionen der Referenz"),
    ("taa_alpha", 0.08, "Anteil des neuen Bilds im Zeitfilter"),
    ("taa_clip", 1.25, "Grenze der Vorgeschichte in Streuungen"),
    ("iter_scale", 160.0, "Iterationen bei Rot in der Heatmap"),
];

/// Größe des Uniform-Blocks (`PAR: array<vec4f, 32>`).
pub const BLOCK: usize = 128;

#[derive(Clone)]
pub struct Params(Vec<f32>);

impl Default for Params {
    fn default() -> Self {
        Params(PARAMS.iter().map(|p| p.1).collect())
    }
}

impl Params {
    pub fn set(&mut self, assignment: &str) -> anyhow::Result<()> {
        let (name, value) = assignment.split_once('=').context("--set erwartet name=wert")?;
        let Some(k) = PARAMS.iter().position(|p| p.0 == name) else {
            bail!("unbekannter Stellwert `{name}`, bekannt: {}", PARAMS.map_names())
        };
        self.0[k] = value.parse().with_context(|| format!("`{value}` ist keine Zahl"))?;
        Ok(())
    }

    pub fn get(&self, name: &str) -> f32 {
        let k = PARAMS.iter().position(|p| p.0 == name).unwrap_or_else(|| panic!("Stellwert {name}"));
        self.0[k]
    }

    pub fn block(&self) -> [f32; BLOCK] {
        let mut b = [0.0; BLOCK];
        b[..self.0.len()].copy_from_slice(&self.0);
        b
    }
}

trait MapNames {
    fn map_names(&self) -> String;
}

impl MapNames for [(&str, f32, &str)] {
    fn map_names(&self) -> String {
        self.iter().map(|p| p.0).collect::<Vec<_>>().join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_and_reject() {
        let mut p = Params::default();
        p.set("debug=2").unwrap();
        assert_eq!(p.get("debug"), 2.0);
        assert!(p.set("gibtsnicht=1").unwrap_err().to_string().contains("gibtsnicht"));
        assert!(p.set("debug=x").is_err());
        const { assert!(PARAMS.len() <= BLOCK) };
    }
}
