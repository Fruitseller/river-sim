//! Tick-Kurve des Zeitraffers: je Bild, wie viel sich seit dem vorigen geändert hat, dazu
//! der gezeigte Weltstand. Ausgewertet von `scripts/tick.py`: Ballt sich die Veränderung am
//! Tausch der Stände, sieht man einen Takt, auch wenn jede Bildzeit stimmt.
//!
//! Zahlen aus den Bildpunkten, nicht aus einem Film: Dessen Schlüsselbilder ticken selbst.
//!
//! Stand 23.12.2026 (Welt 1337, 30 s, 60 Jahre je Sekunde), geänderte Landpixel am Tausch: Tal 3,7 %, Nah 3,8 %,
//! zwischen den Ständen je 3,5 %. Vor den gleitenden Übergängen waren es 63,6 und 64,4 %.

use std::io::Write;
use std::path::Path;
use std::time::Instant;

/// Helligkeitsschritte (von 255), ab denen ein Pixel als geändert zählt.
const STEPS: [f32; 2] = [3.0, 8.0];
/// Kante der Blöcke in `bloecke.u16`: mittlere Helligkeit × 256, Bild für Bild.
const BLOCK: usize = 8;
/// Dritte Zählung, `land18`: auf ein Viertel je Achse gemittelt, ab 18 von 255. Sie übersieht
/// feines Flimmern und zählt nur, was als Fläche umspringt.
const COARSE: (usize, f32) = (4, 18.0);

/// Was an einem Pixel steht (`Game::classes`).
pub const SKY: u8 = 0;
pub const LAND: u8 = 1;
pub const WATER: u8 = 2;

pub struct Tick {
    csv: std::io::BufWriter<std::fs::File>,
    blocks: std::io::BufWriter<std::fs::File>,
    width: usize,
    classes: Vec<u8>,
    last: Vec<f32>,
    coarse: Vec<f32>,
    started: Instant,
}

impl Tick {
    /// `classes`: je Pixel, vom ersten Bild. Die Kamera steht.
    pub fn start(out: &Path, width: u32, classes: Vec<u8>) -> anyhow::Result<Tick> {
        let file = |name| anyhow::Ok(std::io::BufWriter::new(std::fs::File::create(out.join(name))?));
        let mut csv = file("kurve.csv")?;
        writeln!(csv, "sekunde,jahr,stand,strich,settle,land3,land8,land_mittel,wasser3,wasser8,wasser_mittel,land18")?;
        let mask =
            image::GrayImage::from_raw(width, classes.len() as u32 / width, classes.iter().map(|c| c * 100).collect());
        mask.expect("Bildgröße").save(out.join("klassen.png"))?;
        let blocks = file("bloecke.u16")?;
        Ok(Tick {
            csv,
            blocks,
            width: width as usize,
            classes,
            last: Vec::new(),
            coarse: Vec::new(),
            started: Instant::now(),
        })
    }

    /// Ein fertiges Bild. `state` zählt die Übernahmen vor ihm: Steigt er, ist es ein Tausch-Bild.
    pub fn push(&mut self, rgba: &[u8], year: f64, state: usize, stroke: bool, settle: f32) -> anyhow::Result<()> {
        let luma = |p: &[u8; 4]| 0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32;
        let now: Vec<f32> = rgba.as_chunks::<4>().0.iter().map(luma).collect();
        let mut line =
            format!("{:.4},{year:.2},{state},{},{settle:.4}", self.started.elapsed().as_secs_f64(), stroke as u8);
        for class in [LAND, WATER] {
            let (mut n, mut over, mut sum) = (0u32, [0u32; 2], 0.0f64);
            for ((a, b), _) in now.iter().zip(&self.last).zip(&self.classes).filter(|(_, c)| **c == class) {
                let d = (a - b).abs();
                n += 1;
                sum += d as f64;
                over.iter_mut().zip(STEPS).for_each(|(k, s)| *k += (d > s) as u32);
            }
            let n = n.max(1) as f64;
            line += &format!(",{:.4},{:.4},{:.4}", 100.0 * over[0] as f64 / n, 100.0 * over[1] as f64 / n, sum / n);
        }
        let coarse = means(&now, self.width, COARSE.0);
        let cols = self.width / COARSE.0;
        let land = |k: usize| self.classes[(k / cols * self.width + k % cols) * COARSE.0] == LAND;
        let pairs = coarse.iter().zip(&self.coarse).enumerate().filter(|(k, _)| land(*k));
        let (n, over) = pairs.fold((0u32, 0u32), |s, (_, (a, b))| (s.0 + 1, s.1 + ((a - b).abs() > COARSE.1) as u32));
        writeln!(self.csv, "{line},{:.4}", 100.0 * over as f64 / n.max(1) as f64)?;
        self.coarse = coarse;
        let blocks = means(&now, self.width, BLOCK);
        let bytes: Vec<u8> = blocks.into_iter().flat_map(|v| ((v * 256.0) as u16).to_le_bytes()).collect();
        self.blocks.write_all(&bytes)?;
        self.last = now;
        Ok(())
    }
}

/// Mittel je Block von `edge`² Pixeln, angebrochene am Rand fallen weg.
fn means(image: &[f32], width: usize, edge: usize) -> Vec<f32> {
    let (cols, rows) = (width / edge, image.len() / width / edge);
    let mut sums = vec![0.0f32; cols * rows];
    for (y, row) in image.chunks_exact(width).take(rows * edge).enumerate() {
        for (x, part) in row.chunks_exact(edge).enumerate() {
            sums[y / edge * cols + x] += part.iter().sum::<f32>();
        }
    }
    let area = (edge * edge) as f32;
    sums.iter().map(|s| s / area).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn blocks_are_means_and_the_rest_falls_away() {
        let image: Vec<f32> = (0..5 * 5).map(|k| (k % 5 / 2 + k / 5 / 2 * 10) as f32).collect();
        assert_eq!(super::means(&image, 5, 2), [0.0, 1.0, 10.0, 11.0]);
    }
}
