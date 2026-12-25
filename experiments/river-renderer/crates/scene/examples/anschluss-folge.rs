//! Wo verlieren Flüsse mitten im Übergang zweier Stände den Anschluss, den sie vorher und nachher haben?
//! `cargo run --release -p scene --example anschluss-folge -- <folge-ordner> [jahr jahr …]`
//! Je Unterordner ein Export, der Name ist egal: Es zählt `world.year` im Manifest. Braucht rund 4 GB Speicher. Mit
//! Jahren beginnt das Gedächtnis der Läufe beim ersten davon: Zum Vergleich zweier Stände immer dieselben angeben.
//!
//! Rechnet die Wassertiefe wie der Wasserpass (`live.wgsl`, `lift.wgsl`) auf den Texeln der Wasserfelder nach, ohne die
//! feine Form des Geländes; `renderer/tests/gpu.rs` bewacht die Bausteine der Abschrift, nicht `front_between` als Ganzes.
//! Das Nasse zerlegt es in zusammenhängende Flächen:
//! - `riss`: hängt in beiden Ständen mit einer größeren zusammen, dazwischen nicht,
//! - `insel`: lag im vorigen Stand trocken, gehört im neuen zu einer größeren und steht noch allein,
//! - `still`: beides, wenn das Wasser im neuen Stand steht (abgeschnittener Altarm, meist zu Recht),
//! - `stufe`: Nachbartexel, zwischen denen der Spiegel springt, obwohl er es in keinem der Stände tut.
//!
//! Vor und nach einer Änderung an `opening.rs`, `drift.rs` oder den Shadern über viele Übergänge laufen lassen: Was einen
//! Ort heilt, reißt leicht andere auf. Die Summe allein genügt nicht, die Orte zeigt `rr glide`.

use scene::channel::opening::DURATION;
use scene::channel::{Params, WaterFields, fields_with_floodplain};
use scene::floodplain::read::from_half;
use scene::{Manifest, Memory, Scene, World};
use std::collections::{BTreeMap, VecDeque};

const NO_WATER: f32 = -50.0;
const EMPTY: f32 = 0.35;
const TIMES: [f32; 5] = [0.2, 0.35, 0.5, 0.65, 0.8];
const WET: f32 = 0.008; // nass (Welt): dazwischen großzügig, an den Enden streng
const CLEAR: f32 = 0.015;
const SMALL: usize = 100; // kleinere Flächen (Texel) sieht niemand
const CAP: usize = 2000; // ab hier zählt eine ganz, darunter anteilig
const THIN: f32 = 0.10; // schmalere Läufe (Halbbreite, Welt) sieht niemand
const FLOWS: f32 = 0.05; // darunter (Welt/s) steht das Wasser
const STEP: f32 = 0.03; // so viel (Welt) springt der Spiegel an einer Stufe

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Bilinear auf `n`² bei `p` (Texel).
fn sample<const C: usize>(n: usize, p: [f32; 2], at: impl Fn(usize) -> [f32; C]) -> [f32; C] {
    let [x, z] = p.map(|p| p.clamp(0.0, n as f32 - 1.001));
    let k = z as usize * n + x as usize;
    let [a, b, c, d] = [at(k), at(k + 1), at(k + n), at(k + n + 1)];
    std::array::from_fn(|q| mix(mix(a[q], b[q], x.fract()), mix(c[q], d[q], x.fract()), z.fract()))
}

/// Ein gezeigter Stand; `water`: je Texel der Wasserfelder Spiegel, Boden und Abstand vom Ufer.
struct State {
    world: World,
    fields: WaterFields,
    res: usize,
    water: Vec<[f32; 3]>,
}

fn state(scene: &Scene, memory: &mut Memory) -> Result<State, Box<dyn std::error::Error>> {
    let (world, res) = (scene.manifest.world.clone(), Params::default().res);
    let h = scene.buffer("heights")?.f32s()?;
    let f = fields_with_floodplain(scene, &Params::default(), memory)?.0;
    let at = |k: usize| {
        let texel = |n: usize| [k % res, k / res].map(|v| (v as f32 + 0.5) / res as f32 * n as f32 - 0.5);
        let mut ground = sample(world.n, texel(world.n), |k| [h[k] * world.height_scale])[0];
        if f.delta.size > 1 {
            let [x, y] = sample(f.delta.size, texel(f.delta.size), |k| f.delta.data[k].map(from_half));
            ground = ground * (1.0 - y) + x + y * world.sea_level * world.height_scale;
        }
        let ([level, bed], [depth, shore, ..]) = (f.level[k], f.channel[k].map(from_half));
        [level, ground.max(bed).min(level - depth), shore]
    };
    let mut water = vec![[0.0; 3]; res * res];
    std::thread::scope(|scope| {
        for (j, rows) in water.chunks_mut(res * res / 8).enumerate() {
            let at = &at;
            scope.spawn(move || rows.iter_mut().enumerate().for_each(|(i, v)| *v = at(j * (res * res / 8) + i)));
        }
    });
    Ok(State { world, fields: f, res, water })
}

/// Uhr und Versatz an einem Ort (`lift.wgsl::glide_at`): Fortschritt, Anteil neues Bett, Versatz.
pub fn glide(bed: [f32; 2], drift: [f32; 4], at: f32) -> (f32, f32, [f32; 2]) {
    let share = ((1.0 - bed[1]) / (1.0 - DURATION)).clamp(0.0, 1.0);
    let p = ((at - bed[0]) / bed[1].min(1.0 - bed[0]).max(1e-3)).clamp(0.0, 1.0);
    let opened = p + share * (p * p * (3.0 - 2.0 * p) - p);
    let far = drift[0].hypot(drift[1]);
    let on = smoothstep(0.1, 0.5, far);
    let ahead = smoothstep(0.0, 0.32 / far.max(0.1), drift[2] - at);
    let behind = smoothstep(0.0, 0.25 / far.max(0.1), at - drift[3]) * on;
    let shift = [drift[0], drift[1]].map(|d| d * (1.0 - ahead * on) * (1.0 - behind));
    if far <= 0.1 {
        return (opened, share, shift);
    }
    let start = 1.0 - 0.35 * smoothstep(0.85, 1.0, drift[2]) - 0.65 * smoothstep(1.0, 1.7, drift[2]);
    let land = ((at - start) / (1.0 - start).max(1e-3)).clamp(0.0, 1.0);
    let moved = mix(mix(at, land, ahead * on), mix(at, 1.0, smoothstep(0.0, 0.2, drift[3])), behind);
    (mix(moved, opened, smoothstep(0.0, 0.45, share).max(1.0 - on)), share, shift)
}

/// Spiegel zur Uhr `clock` (`live.wgsl::front_between`) aus Spiegel und Boden im vorigen und im neuen Stand.
pub fn level(clock: f32, bed: f32, [past, now]: [f32; 2], [old, own]: [f32; 2], shore: f32, sea: f32) -> f32 {
    let ground = mix(old, own, clock);
    let coastal = |own: f32, level: f32| own >= sea || level > sea - 1e-3;
    let floods = coastal(own, now) && coastal(old, past) && ground < sea;
    let flooded = |level: f32| if floods { level.max(sea) } else { level };
    let settle = |rise: f32| (clock * (1.0 + bed * smoothstep(0.0, 0.05, rise))).min(1.0); // `front_settle`
    let start = if past > NO_WATER { past } else { now - EMPTY };
    let end = if now > NO_WATER { now } else { past - EMPTY };
    let level = flooded(mix(start, end, settle(end - start)));
    if past.max(now) <= NO_WATER || (level - sea).abs() < 1e-3 {
        return level;
    }
    let (start, end) = (past.max(now.min(old) - EMPTY), now.max(past.min(own) - EMPTY));
    let (level, depth) = [(start, end), (start - old, end - own)].map(|(a, b)| mix(a, b, settle(end - start))).into();
    let bank = 10.0 * smoothstep(1.0, 2.0, shore) * smoothstep(0.0, 0.15, depth);
    let most = ground + depth + 0.02 * smoothstep(-0.05, 0.02, depth) + bank;
    flooded(mix(level, level.min(most), smoothstep(0.0, 0.05, level - sea)))
}

/// Was Texel `k` zur Zeit `t` zeigt: Tiefe und Spiegel, und wo es im vorigen und im neuen Stand liegt.
fn shown(a: &State, b: &State, k: usize, t: f32) -> ([f32; 2], [usize; 2]) {
    let (res, sea, o) = (b.res, b.world.sea_level * b.world.height_scale, &b.fields.opening);
    let at = [k % res, k / res].map(|v| v as f32);
    let p = at.map(|v| (v + 0.5) / res as f32 * o.size as f32 - 0.5);
    let drift = if o.size > 0 { sample(o.size, p, |k| o.drift[k].map(from_half)) } else { [0.0; 4] };
    let (clock, bed, shift) = match drift == [0.0; 4] {
        true => (t, 0.0, [0.0; 2]),
        false => glide(sample(o.size, p, |k| o.beds[k].map(from_half)), drift, t),
    };
    let read = |s: &State, by: f32| {
        let p = [0, 1].map(|c| at[c] + by * shift[c] * res as f32 / (b.world.n as f32 * b.world.cell));
        let [x, z] = p.map(|p| p.round().clamp(0.0, res as f32 - 1.0) as usize);
        (if shift == [0.0; 2] { s.water[k] } else { sample(res, p, |k| s.water[k]) }, z * res + x)
    };
    let (([past, old, shore], from), ([now, own, _], to)) = (read(a, -clock), read(b, 1.0 - clock));
    let level = level(clock, bed, [past, now], [old, own], shore, sea);
    ([level - mix(old, own, clock), level], [from, to])
}

/// Ein Texel und seine acht Nachbarn.
fn around(res: usize, k: usize) -> impl Iterator<Item = usize> {
    let near = move |v: usize| v.saturating_sub(1)..(v + 2).min(res);
    near(k / res).flat_map(move |j| near(k % res).map(move |i| j * res + i))
}

/// Zusammenhängende Flächen: je Texel ihre Nummer, 0 = trocken, und ihre Größen.
fn areas(res: usize, wet: impl Fn(usize) -> bool) -> (Vec<u32>, Vec<usize>) {
    let (mut label, mut size) = (vec![0; res * res], vec![0]);
    for k in 0..res * res {
        if label[k] > 0 || !wet(k) {
            continue;
        }
        let (own, mut line) = (size.len() as u32, vec![k]);
        size.push(0);
        label[k] = own;
        while let Some(k) = line.pop() {
            size[own as usize] += 1;
            for q in around(res, k).filter(|&q| wet(q)) {
                if label[q] == 0 {
                    label[q] = own;
                    line.push(q);
                }
            }
        }
    }
    (label, size)
}

/// Risse, Inseln, stehendes Wasser und Stufen zur Zeit `t`, dazu je Fläche eine Zeile. `ends`: `areas` beider Stände.
fn torn(a: &State, b: &State, ends: [&[u32]; 2], t: f32) -> ([f32; 4], String) {
    let res = b.res;
    let all: Vec<_> = (0..res * res).map(|k| shown(a, b, k, t)).collect();
    let (label, size) = areas(res, |k| all[k].0[0] > WET);
    // Zu welchen Flächen beider Stände wie viele Texel gehören, und wie breit und schnell es dort fließt.
    let mut parts = vec![[const { BTreeMap::<u32, usize>::new() }; 2]; size.len()];
    let mut flow = vec![[0.0f32; 2]; size.len()];
    for (l, (_, at)) in label.iter().map(|&l| l as usize).zip(&all).filter(|(l, _)| size[*l] >= SMALL) {
        (0..2).for_each(|c| *parts[l][c].entry(ends[c][at[c]]).or_default() += 1);
        let [v, w] = [(b, at[1]), (a, at[0])].map(|(s, k)| s.fields.flow[k / res / 2 * (res / 2) + k % res / 2]);
        flow[l][0] = flow[l][0].max(from_half(v[3])).max(from_half(w[3]));
        flow[l][1] += from_half(v[0]).hypot(from_half(v[1])) / size[l] as f32;
    }
    let (mut sum, mut lines) = ([0.0; 4], String::new());
    for l in (1..size.len()).filter(|&l| size[l] >= SMALL && flow[l][0] >= THIN) {
        let [from, to] = [0, 1].map(|c| parts[l][c].iter().max_by_key(|p| (p.1, p.0)).map_or(0, |p| *p.0));
        let holds = |m: usize, c: usize, of: u32| parts[m][c].get(&of).is_some_and(|&n| n >= SMALL);
        let same = |m: usize| holds(m, 1, to) && (from == 0 || holds(m, 0, from));
        let others: Vec<bool> = (0..size.len()).map(|m| m != l && size[m] > size[l] && same(m)).collect();
        if to == 0 || !others.contains(&true) {
            continue;
        }
        // Wo sie der anderen am nächsten liegt.
        let mut line: VecDeque<usize> = (0..res * res).filter(|&k| label[k] as usize == l).collect();
        let mut seen = vec![false; res * res];
        let k = loop {
            let k = line.pop_front().expect("die andere Fläche");
            if others[label[k] as usize] {
                break k;
            }
            line.extend(around(res, k).filter(|&q| !std::mem::replace(&mut seen[q], true)));
        };
        let cell = [k % res, k / res].map(|v| v as f32 * b.world.n as f32 / res as f32 - 0.5);
        let [x, z] = [0, 1].map(|c| b.world.grid_origin[c] + cell[c] * b.world.cell);
        let kind = if flow[l][1] < FLOWS { 2 } else { usize::from(from == 0) };
        sum[kind] += size[l].min(CAP) as f32 / CAP as f32;
        lines += &format!("  {} {x:.1}/{z:.1} t {t} Texel {}\n", ["riss", "insel", "still"][kind], size[l]);
    }
    let right = (0..res * res).filter(|k| k % res + 1 < res).map(|k| (k, k + 1));
    for (k, q) in right.chain((0..res * (res - 1)).map(|k| (k, k + res))) {
        let [(s, at), (o, by)] = [all[k], all[q]];
        let was = |s: &State, c: usize| {
            let [k, q] = [s.water[at[c]], s.water[by[c]]];
            k[0] > k[1] && q[0] > q[1] && (k[0] - q[0]).abs() > 0.5 * STEP
        };
        sum[3] += f32::from(s[0].min(o[0]) >= 0.01 && (s[1] - o[1]).abs() >= STEP && !was(a, 0) && !was(b, 1));
    }
    (sum, lines)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let folder = args.first().ok_or("Aufruf: anschluss-folge <folge-ordner> [jahr …]")?;
    let mut states = BTreeMap::new();
    for path in std::fs::read_dir(folder)?.flatten().map(|e| e.path()).filter(|p| p.join("manifest.json").exists()) {
        let year = Manifest::read(&path.join("manifest.json"))?.world.year.round() as i64;
        assert!(states.insert(year, path).is_none(), "{folder}: Jahr {year} doppelt, liegen dort mehrere Welten?");
    }
    states.retain(|year, _| args.len() == 1 || args[1..].contains(&year.to_string()));
    (states.len() > 1).then_some(()).ok_or(format!("{folder}: {} Stände, ein Übergang braucht zwei", states.len()))?;
    let show = |s: [f32; 4]| format!("riss {:.2} insel {:.2} still {:.2} stufe {}", s[0], s[1], s[2], s[3]);
    let (mut memory, mut sum) = (Memory::default(), [0.0f32; 4]);
    let mut last: Option<(State, Vec<u32>)> = None;
    for (year, path) in states {
        let b = state(&Scene::load(path)?, &mut memory)?;
        let own = areas(b.res, |k| b.water[k][0] - b.water[k][1] > CLEAR).0;
        if let Some((a, before)) = &last {
            let (now, wet) = (&b, [&before[..], &own]);
            let found = std::thread::scope(|scope| {
                let threads = TIMES.map(|t| scope.spawn(move || torn(a, now, wet, t)));
                threads.map(|t| t.join().expect("Zeitpunkt"))
            });
            let part: [f32; 4] = std::array::from_fn(|c| found.iter().map(|f| f.0[c]).sum());
            println!("{} -> {year}: {}\n{}", a.world.year, show(part), found.map(|f| f.1).concat());
            sum = std::array::from_fn(|c| sum[c] + part[c]);
        }
        last = Some((b, own));
    }
    println!("SUMME {folder}: {}", show(sum));
    Ok(())
}
