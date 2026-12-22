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
        let rough = detail * lerp(0.10, 0.32, st.riffle.max(0.0)) * streak * shape.min(1.0 - 0.5 * shape) * 2.0;
        share = shape;
        hi = -st.depth * (shape + rough).max(0.06 * smoothstep(0.0, 0.03, -shore));
    } else if st.speed <= 0.0 {
        // Altwasser: kein Lauf, der ein Ufer unterschneidet. Ringsum flach ansteigend, auch
        // wo die Sim daneben einen Hang hat, sonst stünde der Tümpel in einem Krater.
        // Weiter weg gibt die Grenze den Hang frei, bevor das Profil endet.
        let y = (shore - bar).max(0.0);
        let free = (y - 0.5).max(0.0);
        hi = 0.004 * smoothstep(0.0, 0.02, shore) + 0.10 * shore.min(bar) + 0.45 * y + 0.45 * y * y + 6.0 * free * free;
        share = 0.0;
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
        // Der Damm ist kaum höher als nötig und läuft flach in die Aue aus: eine
        // Kante an seinem Außenrand zeichnete im Streiflicht eine dunkle Linie in
        // festem Abstand zum Fluss auf jede flache Wiese.
        let r = levee_reach(st);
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
pub fn level_drop(st: &Station, shore: f32) -> f32 {
    let y = (shore - 0.8 * levee_reach(st)).max(0.0);
    4.0 * y + 20.0 * y * y
}
