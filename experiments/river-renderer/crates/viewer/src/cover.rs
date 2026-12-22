//! `rr cover`: Deckung des Kronendachs. Zeichnet die Pflanzen senkrecht von oben
//! (Meshes, nicht das Kronenfeld) und zählt, wo man zwischen ihnen Boden sieht.
//!
//! - Waldfläche der Sim: Zellen mit `forest` > 0,5 (die Maske des Exports).
//! - davon Waldboden: ohne Steilhang (Steigung > 1,1) und anstehenden Fels.
//! - Bestand: Texel mit `veg_site`.r > 0,9, also was der Renderer für Wald hält.
//! - Offenland: Bewuchs ohne beides.

use std::path::PathBuf;

use crate::Args;

/// Fenster je Kante × Texel je Fenster.
const WINDOWS: u32 = 8;
const TEXELS: u32 = 1024;

pub fn run(args: &Args) -> anyhow::Result<()> {
    let _lock = crate::lock::heavy()?;
    let (gpu, mut renderer, offscreen, camera) = crate::offscreen_renderer(args)?;
    // Weltgröße ohne Kartensymbol, ohne Wind.
    for s in ["veg_symbol=1", "veg_wind=0"] {
        renderer.switches.set_from_arg(s).map_err(anyhow::Error::msg)?;
    }
    renderer.render(&gpu, &camera, 0.0, 0.0, &offscreen.view);
    // 1 = Bild der Ferne: Bestands-Körper statt Einzelbäume.
    let aggregate: f32 = args.num("aggregate", 0.0)?;
    let rect = renderer.fields().get("veg_site")?.rect;
    let site = renderer.read_field(&gpu, "veg_site")?;
    let site_n = (site.len() / 4).isqrt();
    let n = renderer.scene().manifest.world.n;
    let forest = renderer.scene().buffer("forest")?.u8s()?.to_vec();
    let sea = renderer.scene().manifest.world.sea_level;
    let heights = renderer.scene().buffer("heights")?.f32s()?;
    let total = (WINDOWS * TEXELS) as usize;
    let size = rect[3] / WINDOWS as f32;
    let rock = renderer.scene().buffer("surface")?.u8s()?.to_vec();
    let (hs, cs) = (renderer.scene().manifest.world.height_scale, renderer.scene().manifest.world.cell);
    let steep = |c: usize| {
        let (i, j) = ((c % n).clamp(1, n - 2), (c / n).clamp(1, n - 2));
        let d = |a: usize, b: usize| (heights[a] - heights[b]) * hs / (2.0 * cs);
        d(j * n + i + 1, j * n + i - 1).hypot(d((j + 1) * n + i, (j - 1) * n + i)) > 1.1
    };
    let mut seen = [[0u64; 2]; 4];
    let mut picture = vec![0u8; total / 4 * (total / 4) * 3];
    for wz in 0..WINDOWS {
        for wx in 0..WINDOWS {
            let corner = [rect[0] + wx as f32 * size, rect[1] + wz as f32 * size];
            let depth = renderer.vegetation_from_above(&gpu, corner, size, TEXELS, aggregate);
            for (k, d) in depth.iter().enumerate() {
                let x = (wx * TEXELS) as usize + k % TEXELS as usize;
                let z = (wz * TEXELS) as usize + k / TEXELS as usize;
                let cell = z * n / total * n + x * n / total;
                if heights[cell] <= sea {
                    continue;
                }
                let stand = site[(z * site_n / total * site_n + x * site_n / total) * 4] > 229;
                let sim = forest[cell] > 127;
                let covered = (*d > 0.0) as usize;
                seen[0][covered] += sim as u64;
                seen[1][covered] += (sim && rock[cell * 4 + 1] < 77 && !steep(cell)) as u64;
                seen[2][covered] += stand as u64;
                seen[3][covered] += (!sim && !stand) as u64;
                let at = (z / 4 * (total / 4) + x / 4) * 3;
                // Rot Baumdichte, Grün gedeckter Anteil, Blau Waldmaske des Exports.
                picture[at] = site[(z * site_n / total * site_n + x * site_n / total) * 4];
                picture[at + 1] = picture[at + 1].saturating_add(covered as u8 * 16);
                picture[at + 2] = forest[cell];
            }
        }
    }
    for (name, [bare, crown]) in ["Waldfläche der Sim", "davon Waldboden", "Bestand", "Offenland"].iter().zip(seen) {
        let all = (bare + crown).max(1) as f64;
        println!(
            "{name:<20} {:6.2} % der Weltfläche, Boden sichtbar {:5.1} %, gedeckt {:5.1} %",
            all / (total * total) as f64 * 100.0,
            bare as f64 / all * 100.0,
            crown as f64 / all * 100.0
        );
    }
    println!("{}", renderer.vegetation_stats(&gpu).describe());
    if let Some(out) = args.opt("out") {
        let side = (total / 4) as u32;
        image::RgbImage::from_raw(side, side, picture).expect("Größe passt").save(PathBuf::from(out))?;
    }
    Ok(())
}
