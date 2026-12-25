//! Bäume und Bodenpflanzen gepackt in EINER Datei, damit der Renderer sie nur beim
//! ersten Start rechnet.

use crate::{GroundKind, GroundPlant, PackedMesh, Species, Tree, ground_library, library, pack};
use bake::on_all_cores;
use bake::store::{self, Reader, Writer};
use std::path::Path;

/// Beide Bibliotheken, gepackt wie in der Datei. Reihenfolge wie [`library`] und
/// [`ground_library`], also gelten [`crate::library_index`] und
/// [`crate::ground_index`].
#[derive(Clone, Debug, PartialEq)]
pub struct Library {
    pub trees: Vec<Tree<PackedMesh>>,
    pub ground: Vec<GroundPlant<PackedMesh>>,
}

/// Liest `cache_dir/flora-<seed>.bin` oder rechnet neu und legt die Datei an.
/// Ein Cache aus anderen Quellen, von einer anderen Plattform oder mit Schaden
/// wird still ersetzt; ohne Schreibrecht wird nur gerechnet.
pub fn library_cached(seed: u64, cache_dir: impl AsRef<Path>) -> Library {
    let path = cache_dir.as_ref().join(format!("flora-{seed:016x}.bin"));
    let key = store::key(env!("SOURCE_HASH"), seed);
    store::cached(&path, key, read, write, || Library {
        trees: on_all_cores(&library(seed), |t| t.map(pack)),
        ground: on_all_cores(&ground_library(seed), |g| g.map(pack)),
    })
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

fn write(w: &mut Writer, library: &Library) {
    w.list(&library.trees, |w, t| {
        w.one(t.species as u8);
        w.one(t.age);
        w.one(t.seed);
        w.one(t.crown);
        w.one(t.bounds);
        w.one(t.albedo);
        w.meshes(&t.lods);
    });
    w.list(&library.ground, |w, g| {
        w.one(g.kind as u8);
        w.one([g.variant as u64, g.seed]);
        w.one(g.bounds);
        w.one(g.albedo);
        w.meshes(&g.lods);
    });
}

/// Die Felder stehen in der Reihenfolge von [`write`].
fn read(r: &mut Reader) -> Option<Library> {
    let trees = r.list(|r| {
        Some(Tree {
            species: *Species::ALL.get(r.one::<u8>()? as usize)?,
            age: r.one()?,
            seed: r.one()?,
            crown: r.one()?,
            bounds: r.one()?,
            albedo: r.one()?,
            lods: r.meshes()?,
        })
    })?;
    let ground = r.list(|r| {
        let code = r.one::<u8>()?;
        let kind = GroundKind::ALL.into_iter().find(|k| *k as u8 == code)?;
        let [variant, seed] = r.one::<[u64; 2]>()?;
        let variant = variant as usize;
        Some(GroundPlant { kind, variant, seed, bounds: r.one()?, albedo: r.one()?, lods: r.meshes()? })
    })?;
    Some(Library { trees, ground })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kalt steht jede Art an ihrem Platz, warm kommt alles heil aus der Datei. Den Rest prüft `bake::store`.
    #[test]
    fn library_survives_the_file() {
        let dir = std::env::temp_dir().join(format!("flora-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cold = library_cached(5, &dir);
        assert!(cold.trees == library(5).iter().map(|t| t.map(pack)).collect::<Vec<_>>());
        assert!(cold.ground == ground_library(5).iter().map(|g| g.map(pack)).collect::<Vec<_>>());

        let (path, key) = (dir.join("flora-0000000000000005.bin"), store::key(env!("SOURCE_HASH"), 5));
        let warm = store::cached(&path, key, read, write, || panic!("Datei nicht gelesen"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(warm == cold);
    }
}
