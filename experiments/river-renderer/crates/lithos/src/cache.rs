//! Alle Meshes gepackt in EINER Datei, damit der Renderer sie nur beim ersten
//! Start rechnet.

use crate::{AggregateKind, Mesh, PackedMesh, RockKind, aggregate_library, library, pack};
use bake::on_all_cores;
use bake::store::{self, Reader, Writer};
use std::path::Path;

/// LOD-Ketten, GPU-fertig gepackt, in der Reihenfolge von [`library`] und
/// [`aggregate_library`].
#[derive(Clone, Debug, PartialEq)]
pub struct Library {
    pub rocks: Vec<Vec<PackedMesh>>,
    pub aggregates: Vec<Vec<PackedMesh>>,
}

/// Liest `cache_dir/lithos-<seed>.bin` oder rechnet neu und legt die Datei an.
/// Ein Cache mit anderer Auswahl, aus anderen Quellen, von einer anderen
/// Plattform oder mit Schaden wird still ersetzt; ohne Schreibrecht wird nur
/// gerechnet.
pub fn library_cached(
    rocks: &[(RockKind, f32)],
    aggregates: &[AggregateKind],
    seed: u64,
    cache_dir: impl AsRef<Path>,
) -> Library {
    let path = cache_dir.as_ref().join(format!("lithos-{seed:016x}.bin"));
    let key = store::key(&format!("{} {rocks:?} {aggregates:?}", env!("SOURCE_HASH")), seed);
    let chain = |lods: &Vec<Mesh>| lods.iter().map(pack).collect();
    store::cached(&path, key, read, write, || Library {
        rocks: on_all_cores(&library(rocks, seed), |r| chain(&r.lods)),
        aggregates: on_all_cores(&aggregate_library(aggregates, seed), |a| chain(&a.lods)),
    })
}

fn write(w: &mut Writer, library: &Library) {
    w.list(&library.rocks, |w, lods| w.meshes(lods));
    w.list(&library.aggregates, |w, lods| w.meshes(lods));
}

fn read(r: &mut Reader) -> Option<Library> {
    Some(Library { rocks: r.list(Reader::meshes)?, aggregates: r.list(Reader::meshes)? })
}
