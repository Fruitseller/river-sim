//! Querprofil eines Gerinnes: Grenzen für das Gelände relativ zum Spiegel.

use super::station::Station;
use super::{lerp, noise, smoothstep};

/// Grenzen an einem Punkt neben der Mittellinie, Welteinheiten.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    /// Höchste erlaubte Geländehöhe über dem Spiegel; im Wasser −Tiefe.
    pub hi: f32,
    /// Niedrigste Geländehöhe über dem Spiegel (füllt alte Rinnen am Ufer auf).
    pub lo: f32,
    /// Abstand zur Uferlinie, negativ im Wasser.
    pub shore: f32,
    /// −1 Gleithang … +1 Prallhang.
    pub side: f32,
    /// Anteil der Tiefe im Stromstrich (0 am Ufer).
    pub share: f32,
}

/// Mindesthöhe des trockenen Ufers über dem Spiegel.
pub const FREEBOARD: f32 = 0.008;

/// So weit neben der Uferlinie hebt `lo` das Gelände über den Spiegel.
pub fn levee_reach(st: &Station) -> f32 {
    let w = st.half[0] + st.half[1];
    0.05 + w * lerp(0.6, 1.1, smoothstep(0.1, 0.45, w))
}

/// Größter Abstand von der Mittellinie, den das Profil noch prägt.
pub fn reach(st: &Station) -> f32 {
    let side = |k: usize| st.half[k] * 1.12 + st.bar[k].max(levee_reach(st)) + 1.0;
    side(0).max(side(1))
}

pub fn bounds(st: &Station, n: f32) -> Bounds {
    let outer = if st.bend >= 0.0 { 1.0 } else { -1.0 };
    let b = st.bend.abs();
    // Details brauchen Platz: an Bächen von wenigen Texeln entfallen sie.
    let detail = smoothstep(0.08, 0.35, st.half[0] + st.half[1]);
    let x = n * outer;
    let (half_o, half_i) = if outer > 0.0 { (st.half[1], st.half[0]) } else { (st.half[0], st.half[1]) };
    let bar = if outer > 0.0 { st.bar[0] } else { st.bar[1] };
    let bar_o = if outer > 0.0 { st.bar[1] } else { st.bar[0] };
    // Im Bogen rückt das Wasser an den Prallhang.
    // Die Uferlinie schlängelt: Buchten am Prallhang, Zungen an der Bank.
    let wobble = |seed: u32| noise(st.s / 0.55, 0.5, seed) * 0.6 + noise(st.s / 0.19, 0.5, seed + 1) * 0.4;
    let (seed_o, seed_i) = if outer > 0.0 { (21, 31) } else { (31, 21) };
    let edge_o = half_o * (1.0 + 0.10 * b + 0.13 * detail * wobble(seed_o));
    let edge_i = half_i * (1.0 - 0.30 * b + 0.20 * detail * wobble(seed_i));
    let thalweg = 0.6 * b * edge_o;
    let width = edge_o + edge_i;
    let side = (x / (0.5 * width).max(1e-4)).clamp(-1.0, 1.0) * b;

    // Rauschen in Gerinne-Koordinaten: Rippen und Rinnen längs der Strömung.
    let streak = noise(st.s / 0.42, n / 0.10, 3) * 0.6 + noise(st.s / 0.15, n / 0.055, 5) * 0.4;
    let shore = (x - edge_o).max(-x - edge_i);
    let (hi, share);
    if shore <= 0.0 {
        let shape = if x >= thalweg {
            let q = (x - thalweg) / (edge_o - thalweg).max(1e-4);
            1.0 - q.powf(2.0 + 7.0 * b)
        } else {
            let q = (thalweg - x) / (thalweg + edge_i).max(1e-4);
            // Gleithang: seichter Schelf, der flach ausläuft.
            lerp(1.0 - q * q, (1.0 - q).powf(2.1), b)
        };
        let rough = detail * lerp(0.10, 0.32, st.riffle) * streak * shape.min(1.0 - 0.5 * shape) * 2.0;
        share = shape;
        hi = -st.depth * (shape + rough).max(0.06 * smoothstep(0.0, 0.03, -shore));
    } else if x > 0.0 {
        // Prallhang: fast senkrecht; auf gerader Strecke ein schmaler Kiessaum.
        let ledge = bar_o * (1.0 - b);
        let y = (shore - ledge).max(0.0);
        // Abbrüche: die Wand springt längs vor und zurück.
        let slump = 1.0 + 0.45 * detail * noise(st.s / 0.12, 0.5, 51);
        // Nie steiler als etwa zwei Texel je Wand, sonst sägt das Raster.
        hi = 0.06 * shore.min(ledge) + y * lerp(0.9, 2.1, b) * slump + lerp(3.0, 6.0, b) * y * y + 9.0 * y * y * y;
        share = 0.0;
    } else {
        // Kiesbank knapp über dem Spiegel, dahinter die Kante der Aue.
        let y = (shore - bar).max(0.0);
        let on = shore.min(bar);
        let relief = 0.012 * streak * smoothstep(0.0, 0.10, on) * (1.0 - smoothstep(0.7 * bar, bar + 1e-3, shore));
        // Hochwasserrinne hinter der Bank, im engen Bogen zeitweise nass.
        let back = (shore - 0.68 * bar) / (0.16 * bar + 1e-3);
        let chute = 0.055
            * smoothstep(0.55, 0.95, b)
            * (-back * back).exp()
            * smoothstep(-0.2, 0.5, noise(st.s / 0.9, 0.5, 41));
        hi = 0.004 * smoothstep(0.0, 0.02, shore) + 0.075 * on + relief - chute
            + lerp(0.12, 0.45, 0.5 + 0.5 * noise(st.s / 0.8, 0.5, 61)) * y
            + 0.4 * y * y
            + 5.0 * y * y * y;
        share = 0.0;
    }
    let lo = if shore <= 0.0 {
        hi
    } else {
        let r = levee_reach(st);
        let fill = FREEBOARD * smoothstep(0.0, 0.02, shore) + 0.05 * shore.min(r) - 1.2 * (shore - r).max(0.0);
        fill.min(hi)
    };
    Bounds { hi, lo, shore, side, share }
}

/// Absenkung des Spiegel-Felds jenseits des Ufers: schneller als `lo` fällt.
pub fn level_drop(st: &Station, shore: f32) -> f32 {
    let y = (shore - 0.8 * levee_reach(st)).max(0.0);
    4.0 * y + 20.0 * y * y
}
