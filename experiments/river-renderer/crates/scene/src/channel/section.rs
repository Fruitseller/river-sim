//! Querprofil eines Gerinnes: Grenzen für das Gelände relativ zum Spiegel.

use super::quality::Tint;
use super::station::Station;
use super::{hash, lerp, noise, smoothstep};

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
    // Neben Fällen kein Damm: dort steht die Wand oder die Luft.
    (0.05 + w * lerp(0.6, 1.1, smoothstep(0.1, 0.45, w))) * lerp(1.0, 0.25, smoothstep(0.35, 0.8, st.slope))
}

/// Größter Abstand von der Mittellinie, den das Profil noch prägt.
pub fn reach(st: &Station) -> f32 {
    reach_beside(st, levee_reach(st))
}

/// Dasselbe, wenn `levee_reach(st)` schon bekannt ist.
pub fn reach_beside(st: &Station, levee: f32) -> f32 {
    let side = |k: usize| st.half[k] * 1.12 + st.bar[k].max(levee) + 1.0;
    side(0).max(side(1))
}

/// Obere Schranke von `reach` zwischen zwei Stützpunkten.
pub fn reach_within([a, b]: [&Station; 2]) -> f32 {
    let half = [0, 1].map(|k| a.half[k].max(b.half[k]));
    let bar = [0, 1].map(|k| a.bar[k].max(b.bar[k]));
    // Der Damm wächst mit der Breite und schrumpft mit dem Gefälle.
    let widest = Station { half, bar, slope: a.slope.min(b.slope), ..*a };
    1.0001 * reach(&widest)
}

/// `N` Werte von `noise` auf einmal, Bit für Bit dieselben: So bündelt sie der Übersetzer, vier
/// kosten kaum mehr als zwei einzelne.
pub fn noises<const N: usize>(x: [f32; N], y: [f32; N], seed: [u32; N]) -> [f32; N] {
    let mut out = [0.0; N];
    for l in 0..N {
        out[l] = noise(x[l], y[l], seed[l]);
    }
    out
}

/// `levee`: `levee_reach(st)`.
pub fn bounds(st: &Station, n: f32, levee: f32) -> Bounds {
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
    // Rauschen ist hier das Teuerste: gerechnet wird es nur, wo sein Faktor nicht null ist.
    let (seed_o, seed_i) = if outer > 0.0 { (21, 31) } else { (31, 21) };
    let [wobble_o, wobble_i] = if detail > 0.0 {
        let (wide, fine) = (st.s / 0.55, st.s / 0.19);
        let [a, b, c, d] = noises([wide, fine, wide, fine], [0.5; 4], [seed_o, seed_o + 1, seed_i, seed_i + 1]);
        [a * 0.6 + b * 0.4, c * 0.6 + d * 0.4]
    } else {
        [0.0; 2]
    };
    let edge_o = half_o * (1.0 + 0.10 * b + 0.13 * detail * wobble_o);
    let edge_i = half_i * (1.0 - 0.30 * b + 0.20 * detail * wobble_i);
    let thalweg = 0.6 * b * edge_o;
    let width = edge_o + edge_i;
    let side = (x / (0.5 * width).max(1e-4)).clamp(-1.0, 1.0) * b;

    // Rauschen in Gerinne-Koordinaten: Rippen und Rinnen längs der Strömung.
    let streak = || {
        let [a, b] = noises([st.s / 0.42, st.s / 0.15], [n / 0.10, n / 0.055], [3, 5]);
        a * 0.6 + b * 0.4
    };
    let shore = (x - edge_o).max(-x - edge_i);
    // Hinter der Kante der Bank ist Aue: ohne Seite endet dort auch ihr Kies. Sonst
    // läge er auf Wiesen, deren nächster Punkt zufällig ein enger Bogen ist.
    let side = if x < 0.0 { side * (1.0 - smoothstep(0.0, 0.04 + 0.25 * bar, shore - bar)) } else { side };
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
        let rough = if detail > 0.0 {
            detail * lerp(0.10, 0.32, st.riffle.max(0.0)) * streak() * shape.min(1.0 - 0.5 * shape) * 2.0
        } else {
            0.0
        };
        share = shape;
        hi = -st.depth * (shape + rough).max(0.06 * smoothstep(0.0, 0.03, -shore));
    } else {
        let pond = || {
            // Altwasser: kein Lauf, der ein Ufer unterschneidet. Ringsum flach ansteigend, auch
            // wo die Sim daneben einen Hang hat, sonst stünde der Tümpel in einem Krater.
            // Weiter weg gibt die Grenze den Hang frei, bevor das Profil endet.
            let y = (shore - bar).max(0.0);
            let free = (y - 0.5).max(0.0);
            0.004 * smoothstep(0.0, 0.02, shore) + 0.10 * shore.min(bar) + 0.45 * y + 0.45 * y * y + 6.0 * free * free
        };
        let bank = || {
            if x > 0.0 {
                // Prallhang: fast senkrecht; auf gerader Strecke ein schmaler Kiessaum.
                let ledge = bar_o * (1.0 - b);
                let y = (shore - ledge).max(0.0);
                // Abbrüche: die Wand springt längs vor und zurück.
                let slump = if detail > 0.0 { 1.0 + 0.45 * detail * noise(st.s / 0.12, 0.5, 51) } else { 1.0 };
                // Nie steiler als etwa zwei Texel je Wand, sonst sägt das Raster.
                0.06 * shore.min(ledge) + y * lerp(0.9, 2.1, b) * slump + lerp(3.0, 6.0, b) * y * y + 9.0 * y * y * y
            } else {
                // Kiesbank knapp über dem Spiegel, dahinter die Kante der Aue.
                let y = (shore - bar).max(0.0);
                let on = shore.min(bar);
                let (rise, fall) = (smoothstep(0.0, 0.10, on), 1.0 - smoothstep(0.7 * bar, bar + 1e-3, shore));
                let relief = if rise > 0.0 && fall > 0.0 { 0.012 * streak() * rise * fall } else { 0.0 };
                // Hochwasserrinne hinter der Bank, im engen Bogen zeitweise nass.
                let back = (shore - 0.68 * bar) / (0.16 * bar + 1e-3);
                let tight = smoothstep(0.55, 0.95, b);
                let chute = if tight > 0.0 {
                    0.055 * tight * (-back * back).exp() * smoothstep(-0.2, 0.5, noise(st.s / 0.9, 0.5, 41))
                } else {
                    0.0
                };
                let edge = if y > 0.0 { lerp(0.12, 0.45, 0.5 + 0.5 * noise(st.s / 0.8, 0.5, 61)) } else { 0.0 };
                0.004 * smoothstep(0.0, 0.02, shore) + 0.075 * on + relief - chute
                    + edge * y
                    + 0.4 * y * y
                    + 5.0 * y * y * y
            }
        };
        // Ein Arm, der zur Ruhe kommt, bekommt sein flaches Ufer allmählich.
        hi = match st.still() {
            1.0 => pond(),
            0.0 => bank(),
            still => lerp(bank(), pond(), still),
        };
        share = 0.0;
    }
    let lo = if shore <= 0.0 {
        hi
    } else {
        // Der Damm ist kaum höher als nötig und läuft flach in die Aue aus: eine
        // Kante an seinem Außenrand zeichnete im Streiflicht eine dunkle Linie in
        // festem Abstand zum Fluss auf jede flache Wiese.
        let r = levee;
        let past = (shore - r).max(0.0);
        let fill =
            FREEBOARD * smoothstep(0.0, 0.02, shore) + 0.012 * (shore / r).min(1.0) - 0.03 * past - 0.9 * past * past;
        fill.min(hi)
    };
    Bounds { hi, lo, shore, side, share }
}

/// Mitgeführte Stoffe an der Querlage `n`: hinter einem Zusammenfluss zieht das
/// fremde Wasser an seinem Ufer entlang, die Grenze franst stromab aus.
pub fn tint(st: &Station, n: f32) -> Tint {
    let [side, share, mixed] = st.veil;
    if share <= 0.0 {
        return st.tint;
    }
    let bank = if side > 0.0 { st.half[1] } else { st.half[0] };
    let x = (bank - n * side) / (st.half[0] + st.half[1]).max(1e-4);
    // Wirbel falten die Grenze, erst wenig, dann in breiten Zungen.
    let folds = noise(st.s / 0.30, 0.5, 71) * 0.6 + noise(st.s / 0.12, x * 2.0, 72) * 0.4;
    let edge = share + folds * (0.03 + 0.22 * mixed);
    let soft = 0.03 + 0.45 * mixed;
    let own = 1.0 - smoothstep(edge - soft, edge + soft, x);
    let even = smoothstep(0.55, 1.0, mixed);
    std::array::from_fn(|c| {
        let main = ((st.tint[c] - share * st.trib[c]) / (1.0 - share)).clamp(0.0, 1.0);
        lerp(lerp(main, st.trib[c], own), st.tint[c], even)
    })
}

/// Felsblock in einer Schnelle: Höhe seiner Kuppe über dem Spiegel an `p` (Welt),
/// weit negativ, wo keiner liegt. `rapid` 0…1 ist die Neigung zu Blöcken am Ort.
pub fn boulder(p: [f32; 2], rapid: f32) -> f32 {
    const CELL: f32 = 0.15;
    let (ci, cj) = ((p[0] / CELL).floor() as i32, (p[1] / CELL).floor() as i32);
    let mut top = -10.0f32;
    for j in cj - 1..=cj + 1 {
        for i in ci - 1..=ci + 1 {
            let r = |seed: u32| hash(i, j, 90 + seed);
            let lift = smoothstep(0.0, 0.12, rapid - 0.25 - 0.75 * r(0));
            if lift <= 0.0 {
                continue;
            }
            let c = [(i as f32 + 0.2 + 0.6 * r(1)) * CELL, (j as f32 + 0.2 + 0.6 * r(2)) * CELL];
            let d = [p[0] - c[0], p[1] - c[1]];
            // Längliche, verdrehte Blöcke mit kantigem Umriss.
            let a = r(3) * std::f32::consts::PI;
            let (u, v) = (d[0] * a.cos() + d[1] * a.sin(), d[1] * a.cos() - d[0] * a.sin());
            let radius = lerp(0.030, 0.075, r(4) * r(4));
            let q = (u / 1.35).hypot(v) / radius * (1.0 + 0.18 * noise(p[0] / 0.05, p[1] / 0.05, 97));
            let height = lerp(-0.02, 0.055, r(5)) * (0.5 + radius / 0.075);
            top = top.max(height - 0.12 * q * q * q - 0.2 * (1.0 - lift));
        }
    }
    top
}

/// Absenkung des Spiegel-Felds jenseits des Ufers: schneller als `lo` fällt.
pub fn level_drop(levee: f32, shore: f32) -> f32 {
    let y = (shore - 0.8 * levee).max(0.0);
    4.0 * y + 20.0 * y * y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_noise_has_the_same_bits() {
        for k in 0..2000 {
            let (x, y) = (k as f32 * 0.37 - 300.0, k as f32 * 0.053 - 50.0);
            let all = noises([x, y, 3.0 * x, y], [y, x, 0.5, 5.0 * x], [1, 2, 31, 99]);
            let each = [noise(x, y, 1), noise(y, x, 2), noise(3.0 * x, 0.5, 31), noise(y, 5.0 * x, 99)];
            assert_eq!(all.map(f32::to_bits), each.map(f32::to_bits));
        }
    }
}
