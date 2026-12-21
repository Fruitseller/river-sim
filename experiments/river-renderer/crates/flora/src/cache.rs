//! Alle drei Bibliotheken gepackt in EINER Datei, damit der Renderer sie nur beim
//! ersten Start rechnet.

use crate::store::{self, Reader, Writer};
use crate::{
    CrownHull, GroundKind, GroundPlant, PackedMesh, Species, Sphere, Stand, StandKind, Tree, ground_library, library,
    on_all_cores, pack, stands_from,
};
use std::path::Path;

/// Alles, was der Renderer aus diesem Crate braucht, GPU-fertig gepackt.
/// Reihenfolge wie [`library`], [`ground_library`] und
/// [`crate::stand_library`], also gelten [`crate::library_index`],
/// [`crate::ground_index`] und [`crate::stand_index`].
#[derive(Clone, Debug, PartialEq)]
pub struct Library {
    pub trees: Vec<Tree<PackedMesh>>,
    pub ground: Vec<GroundPlant<PackedMesh>>,
    pub stands: Vec<Stand<PackedMesh>>,
}

/// Liest `cache_dir/flora-<seed>.bin` oder rechnet neu und legt die Datei an.
/// Ein Cache aus anderen Quellen, von einer anderen Plattform oder mit Schaden
/// wird still ersetzt; ohne Schreibrecht wird nur gerechnet.
pub fn library_cached(seed: u64, cache_dir: impl AsRef<Path>) -> Library {
    let path = cache_dir.as_ref().join(format!("flora-{seed:016x}.bin"));
    let key = store::key(env!("SOURCE_HASH"), seed);
    if let Some(found) = store::load(&path, key).and_then(|bytes| read(&bytes)) {
        return found;
    }
    let trees = library(seed);
    let made = Library {
        stands: on_all_cores(&stands_from(&trees, seed), |s| s.map(pack)),
        trees: on_all_cores(&trees, |t| t.map(pack)),
        ground: on_all_cores(&ground_library(seed), |g| g.map(pack)),
    };
    store::save(&path, key, &write(&made));
    made
}

impl<M> Tree<M> {
    /// Derselbe Baum mit umgewandelten Meshes, z. B. `tree.map(pack)`.
    pub fn map<N>(&self, f: impl Fn(&M) -> N) -> Tree<N> {
        let Tree { species, age, seed, ref lods, crown, bounds, albedo } = *self;
        Tree { species, age, seed, lods: lods.iter().map(f).collect(), crown, bounds, albedo }
    }
}

impl<M> GroundPlant<M> {
    /// Dieselbe Pflanze mit umgewandelten Meshes.
    pub fn map<N>(&self, f: impl Fn(&M) -> N) -> GroundPlant<N> {
        let GroundPlant { kind, variant, seed, ref lods, bounds, albedo } = *self;
        GroundPlant { kind, variant, seed, lods: lods.iter().map(f).collect(), bounds, albedo }
    }
}

impl<M> Stand<M> {
    /// Derselbe Körper mit umgewandelten Meshes.
    pub fn map<N>(&self, f: impl Fn(&M) -> N) -> Stand<N> {
        let Stand { kind, variant, seed, ref lods, crown, bounds, albedo } = *self;
        Stand { kind, variant, seed, lods: lods.iter().map(f).collect(), crown, bounds, albedo }
    }
}

fn write(library: &Library) -> Vec<u8> {
    let w = &mut Writer::default();
    w.one(library.trees.len() as u32);
    for t in &library.trees {
        w.one(t.species as u8);
        w.one(t.seed);
        w.one(t.age);
        hull(w, &t.crown);
        sphere(w, &t.bounds);
        w.one(t.albedo);
        w.meshes(&t.lods);
    }
    w.one(library.ground.len() as u32);
    for g in &library.ground {
        w.one(g.kind as u8);
        w.one([g.variant as u64, g.seed]);
        sphere(w, &g.bounds);
        w.one(g.albedo);
        w.meshes(&g.lods);
    }
    w.one(library.stands.len() as u32);
    for s in &library.stands {
        w.one(s.kind as u8);
        w.one([s.variant as u64, s.seed]);
        hull(w, &s.crown);
        sphere(w, &s.bounds);
        w.one(s.albedo);
        w.meshes(&s.lods);
    }
    std::mem::take(&mut w.0)
}

fn read(bytes: &[u8]) -> Option<Library> {
    let r = &mut Reader(bytes);
    let trees = r.list(|r| {
        let species = *Species::ALL.get(r.one::<u8>()? as usize)?;
        let seed = r.one()?;
        let age = r.one()?;
        let crown = read_hull(r)?;
        let bounds = read_sphere(r)?;
        Some(Tree { species, age, seed, crown, bounds, albedo: r.one()?, lods: r.meshes()? })
    })?;
    let ground = r.list(|r| {
        let kind = *GroundKind::ALL.get(r.one::<u8>()? as usize)?;
        let [variant, seed] = r.one::<[u64; 2]>()?;
        let bounds = read_sphere(r)?;
        Some(GroundPlant { kind, variant: variant as usize, seed, bounds, albedo: r.one()?, lods: r.meshes()? })
    })?;
    let stands = r.list(|r| {
        let kind = *StandKind::ALL.get(r.one::<u8>()? as usize)?;
        let [variant, seed] = r.one::<[u64; 2]>()?;
        let crown = read_hull(r)?;
        let bounds = read_sphere(r)?;
        Some(Stand { kind, variant: variant as usize, seed, crown, bounds, albedo: r.one()?, lods: r.meshes()? })
    })?;
    r.0.is_empty().then_some(Library { trees, ground, stands })
}

fn hull(w: &mut Writer, c: &CrownHull) {
    w.one([c.base, c.top, c.radius, c.extinction]);
    w.one(c.profile);
}

fn read_hull(r: &mut Reader) -> Option<CrownHull> {
    let [base, top, radius, extinction] = r.one()?;
    Some(CrownHull { base, top, radius, profile: r.one()?, extinction })
}

fn sphere(w: &mut Writer, s: &Sphere) {
    w.one(s.center);
    w.one(s.radius);
}

fn read_sphere(r: &mut Reader) -> Option<Sphere> {
    Some(Sphere { center: r.one()?, radius: r.one()? })
}
