//! `bake`: was `flora` und `lithos` gleich brauchen, um Meshes auf der CPU zu
//! backen. Formen, Vertex-Attribute und das Schema der Cache-Datei stehen dort.
//!
//! Alle Quellen hier gehen mit in den Schlüssel des Mesh-Caches ein
//! (`source_hash.rs`, das Build-Skript beider Crates).

mod look;
mod mesh;
mod rng;
pub mod store;

pub use look::look;
pub use mesh::{Mesh, Packed, PackedMesh, Sphere, bounds, oct_decode, oct_encode, pack, real, snorm, unorm8, unorm16};
pub use rng::Rng;

/// Verteilt `jobs` auf alle Kerne; das Ergebnis steht in der Reihenfolge der
/// Aufträge und hängt nicht von der Kernzahl ab.
pub fn on_all_cores<J: Sync, T: Send>(jobs: &[J], make: impl Fn(&J) -> T + Sync) -> Vec<T> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let worker = || {
        let mut out = vec![];
        loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(job) = jobs.get(i) else {
                break out;
            };
            out.push((i, make(job)));
        }
    };
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut done: Vec<(usize, T)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers).map(|_| scope.spawn(worker)).collect();
        handles.into_iter().flat_map(|h| h.join().expect("Mesh-Erzeugung")).collect()
    });
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, t)| t).collect()
}
