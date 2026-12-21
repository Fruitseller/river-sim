//! Beide Bibliotheken gepackt in EINER Datei, damit der Renderer sie nur beim
//! ersten Start rechnet.

use crate::store::{self, Reader, Writer};
use crate::{
    Aggregate, AggregateKind, Axes, PackedMesh, Rock, RockKind, Scour, SizeClass, Sphere, Support, Waterline,
    aggregate_library, library, on_all_cores, pack,
};
use std::path::Path;

/// Alles, was der Renderer aus diesem Crate braucht, GPU-fertig gepackt.
/// Reihenfolge wie [`library`] und [`aggregate_library`], also gelten
/// [`crate::library_index`] und [`crate::aggregate_index`].
#[derive(Clone, Debug, PartialEq)]
pub struct Library {
    pub rocks: Vec<Rock<PackedMesh>>,
    pub aggregates: Vec<Aggregate<PackedMesh>>,
}

/// Liest `cache_dir/lithos-<seed>.bin` oder rechnet neu und legt die Datei an.
/// Ein Cache aus anderen Quellen, von einer anderen Plattform oder mit Schaden
/// wird still ersetzt; ohne Schreibrecht wird nur gerechnet.
pub fn library_cached(seed: u64, cache_dir: impl AsRef<Path>) -> Library {
    let path = cache_dir.as_ref().join(format!("lithos-{seed:016x}.bin"));
    let key = store::key(env!("SOURCE_HASH"), seed);
    if let Some(found) = store::load(&path, key).and_then(|bytes| read(&bytes)) {
        return found;
    }
    let made = Library {
        rocks: on_all_cores(&library(seed), |r| r.map(pack)),
        aggregates: on_all_cores(&aggregate_library(seed), |a| a.map(pack)),
    };
    store::save(&path, key, &write(&made));
    made
}

impl<M> Rock<M> {
    /// Derselbe Stein mit umgewandelten Meshes, z. B. `rock.map(pack)`.
    pub fn map<N>(&self, f: impl Fn(&M) -> N) -> Rock<N> {
        let Rock { kind, rounding, size, seed, ref lods, bounds, axes, support, sink, waterline } = *self;
        let lods = lods.iter().map(f).collect();
        Rock { kind, rounding, size, seed, lods, bounds, axes, support, sink, waterline }
    }
}

impl<M> Aggregate<M> {
    /// Derselbe Haufen mit umgewandelten Meshes.
    pub fn map<N>(&self, f: impl Fn(&M) -> N) -> Aggregate<N> {
        let Aggregate { kind, variant, seed, bodies, ref lods, bounds, waterline, scour } = *self;
        let lods = lods.iter().map(f).collect();
        Aggregate { kind, variant, seed, bodies, lods, bounds, waterline, scour }
    }
}

const SIZES: [SizeClass; 3] = [SizeClass::Gravel, SizeClass::Cobble, SizeClass::Boulder];

fn write(library: &Library) -> Vec<u8> {
    let w = &mut Writer::default();
    w.one(library.rocks.len() as u32);
    for r in &library.rocks {
        w.one([r.kind as u8, r.size as u8]);
        w.one(r.seed);
        w.one([r.rounding, r.sink]);
        sphere(w, &r.bounds);
        w.one(r.axes.half);
        w.one(r.axes.dirs);
        w.one([r.support.half[0], r.support.half[1], r.support.angle, r.support.area]);
        waterline(w, &r.waterline);
        w.meshes(&r.lods);
    }
    w.one(library.aggregates.len() as u32);
    for a in &library.aggregates {
        w.one(a.kind as u8);
        w.one([a.variant as u64, a.seed, a.bodies as u64]);
        sphere(w, &a.bounds);
        waterline(w, &a.waterline);
        let s = a.scour.map(|s| [s.center[0], s.center[1], s.half[0], s.half[1], s.depth]);
        w.many(s.as_slice());
        w.meshes(&a.lods);
    }
    std::mem::take(&mut w.0)
}

fn read(bytes: &[u8]) -> Option<Library> {
    let r = &mut Reader(bytes);
    let rocks = r.list(|r| {
        let [kind, size] = r.one::<[u8; 2]>()?;
        let seed = r.one()?;
        let [rounding, sink] = r.one()?;
        let bounds = read_sphere(r)?;
        let axes = Axes { half: r.one()?, dirs: r.one()? };
        let [a, b, angle, area] = r.one()?;
        Some(Rock {
            kind: *RockKind::ALL.get(kind as usize)?,
            rounding,
            size: *SIZES.get(size as usize)?,
            seed,
            bounds,
            axes,
            support: Support { half: [a, b], angle, area },
            sink,
            waterline: read_waterline(r)?,
            lods: r.meshes()?,
        })
    })?;
    let aggregates = r.list(|r| {
        let kind = *AggregateKind::ALL.get(r.one::<u8>()? as usize)?;
        let [variant, seed, bodies] = r.one::<[u64; 3]>()?;
        let bounds = read_sphere(r)?;
        let waterline = read_waterline(r)?;
        let scour =
            r.many::<[f32; 5]>()?.first().map(|&[x, z, a, b, depth]| Scour { center: [x, z], half: [a, b], depth });
        let lods = r.meshes()?;
        Some(Aggregate {
            kind,
            variant: variant as usize,
            seed,
            bodies: bodies as usize,
            lods,
            bounds,
            waterline,
            scour,
        })
    })?;
    r.0.is_empty().then_some(Library { rocks, aggregates })
}

fn sphere(w: &mut Writer, s: &Sphere) {
    w.one(s.center);
    w.one(s.radius);
}

fn read_sphere(r: &mut Reader) -> Option<Sphere> {
    Some(Sphere { center: r.one()?, radius: r.one()? })
}

/// Fehlendes als leere Liste.
fn waterline(w: &mut Writer, line: &Option<Waterline>) {
    w.many(line.map(|l| [l.level, l.splash, l.toward[0], l.toward[1], l.shore]).as_slice());
}

fn read_waterline(r: &mut Reader) -> Option<Option<Waterline>> {
    let line = r.many::<[f32; 5]>()?;
    Some(line.first().map(|&[level, splash, x, z, shore]| Waterline { level, splash, toward: [x, z], shore }))
}
