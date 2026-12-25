//! Platten-Cache: warm gleich kalt, und die Auswahl gehört zum Schlüssel. Den
//! Rest prüft `bake::store`.

use lithos::*;
use std::path::PathBuf;

#[test]
fn cache_is_transparent_and_keyed_by_selection() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("lithos-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let rows = [(RockKind::River, 1.0), (RockKind::Slate, 0.0)];
    let heaps = [AggregateKind::GravelPatch];
    let load = || library_cached(&rows, &heaps, 1, &dir);
    let packed = |lods: &Vec<Mesh>| lods.iter().map(pack).collect::<Vec<_>>();

    let cold = load();
    assert!(cold.rocks == library(&rows, 1).iter().map(|r| packed(&r.lods)).collect::<Vec<_>>());
    assert!(cold.aggregates == aggregate_library(&heaps, 1).iter().map(|a| packed(&a.lods)).collect::<Vec<_>>());
    let written = || -> Vec<_> {
        std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().metadata().unwrap().modified().unwrap()).collect()
    };
    let first = written();
    assert_eq!(first.len(), 1);
    assert!(load() == cold);
    assert_eq!(written(), first, "Datei nicht gelesen, sondern ersetzt");

    // Andere Auswahl, gleicher Seed: nicht die alte Datei.
    let other = library_cached(&rows[..1], &[], 1, &dir);
    assert!(other.rocks[..] == cold.rocks[..LIBRARY_VARIANTS] && other.aggregates.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}
