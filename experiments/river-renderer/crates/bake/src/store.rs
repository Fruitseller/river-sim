//! Cache-Datei auf der Platte: Kopf mit Schlüssel und Prüfsumme, dahinter ein
//! flacher Byte-Strom. Das Schema steht in `cache.rs` von `flora` und `lithos`.
//!
//! Der Schlüssel enthält den Hash aller Generator-Quellen (`source_hash.rs`): jede
//! Änderung an Formeln oder Parametern macht alte Dateien von selbst
//! ungültig. Eine fehlende, fremde oder beschädigte Datei ist nie ein Fehler,
//! der Aufrufer rechnet dann neu.

use crate::PackedMesh;
use bytemuck::Pod;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

const MAGIC: [u8; 8] = *b"RRMESHES";
/// Bei jeder Änderung am Aufbau der Datei erhöhen.
const FORMAT: u64 = 1;
/// Magie, Format, Schlüssel, Länge und Prüfsumme der Nutzdaten.
const HEAD: usize = 40;

/// FNV-1a über Worte statt Bytes: schnell genug für einige zehn Megabyte.
fn hash(mut bytes: &[u8], start: u64) -> u64 {
    let step = |h: u64, w: u64| {
        let h = (h ^ w).wrapping_mul(0x0000_0100_0000_01b3);
        h ^ (h >> 29)
    };
    let mut h = start ^ bytes.len() as u64;
    while let Some((word, rest)) = bytes.split_first_chunk() {
        h = step(h, u64::from_le_bytes(*word));
        bytes = rest;
    }
    bytes.iter().fold(h, |h, b| step(h, *b as u64))
}

/// Schlüssel einer Bibliothek: Quellen (und was sonst das Ergebnis bestimmt),
/// Plattform und `seed`.
pub fn key(sources: &str, seed: u64) -> u64 {
    let place = [sources, std::env::consts::OS, std::env::consts::ARCH].join("/");
    hash(place.as_bytes(), hash(&seed.to_le_bytes(), 0xcbf2_9ce4_8422_2325))
}

/// Liest `path` oder rechnet mit `make` neu und legt die Datei an. Eine Datei mit
/// anderem Schlüssel oder Schaden wird still ersetzt; ohne Schreibrecht wird nur
/// gerechnet.
pub fn cached<T>(
    path: &Path,
    key: u64,
    read: impl Fn(&mut Reader) -> Option<T>,
    write: impl Fn(&mut Writer, &T),
    make: impl FnOnce() -> T,
) -> T {
    if let Some(bytes) = load(path, key) {
        let mut r = Reader(&bytes);
        if let Some(found) = read(&mut r).filter(|_| r.0.is_empty()) {
            return found;
        }
    }
    let made = make();
    let mut w = Writer::default();
    write(&mut w, &made);
    save(path, key, &w.0);
    made
}

/// Nutzdaten, wenn die Datei unversehrt ist und zum Schlüssel passt.
fn load(path: &Path, key: u64) -> Option<Vec<u8>> {
    let mut file = std::fs::read(path).ok()?;
    let body = file.get(HEAD..)?;
    if file[..HEAD] != *head(key, body) {
        return None;
    }
    file.drain(..HEAD);
    Some(file)
}

/// Schreibt atomar: erst eine eigene Datei daneben, dann umbenennen. Schlägt
/// etwas fehl (Platte voll, kein Schreibrecht), bleibt es beim Rechnen.
fn save(path: &Path, key: u64, body: &[u8]) {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let unique = format!("{}-{}.tmp", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
    let temp = path.with_extension(unique);
    let write = || {
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
        std::fs::write(&temp, [&head(key, body)[..], body].concat())?;
        std::fs::rename(&temp, path)
    };
    if write().is_err() {
        let _ = std::fs::remove_file(&temp);
    }
}

fn head(key: u64, body: &[u8]) -> Vec<u8> {
    [u64::from_le_bytes(MAGIC), FORMAT, key, body.len() as u64, hash(body, key)].map(u64::to_le_bytes).concat()
}

#[derive(Default)]
pub struct Writer(Vec<u8>);

impl Writer {
    pub fn one<T: Pod>(&mut self, value: T) {
        self.0.extend_from_slice(bytemuck::bytes_of(&value));
    }

    pub fn many<T: Pod>(&mut self, values: &[T]) {
        self.one(values.len() as u32);
        self.0.extend_from_slice(bytemuck::cast_slice(values));
    }

    /// Mit `u32` gezählt, Gegenstück zu [`Reader::list`].
    pub fn list<T>(&mut self, values: &[T], write: impl Fn(&mut Self, &T)) {
        self.one(values.len() as u32);
        values.iter().for_each(|v| write(self, v));
    }

    pub fn meshes<P: Pod>(&mut self, lods: &[PackedMesh<P>]) {
        self.list(lods, |w, m| {
            w.one(m.center);
            w.one(m.extent);
            w.many(&m.vertices);
            w.many(&m.indices);
        });
    }
}

/// Liest in derselben Reihenfolge; `None`, sobald etwas nicht passt.
pub struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    pub fn one<T: Pod>(&mut self) -> Option<T> {
        let (value, rest) = self.0.split_at_checked(size_of::<T>())?;
        self.0 = rest;
        Some(bytemuck::pod_read_unaligned(value))
    }

    pub fn many<T: Pod>(&mut self) -> Option<Vec<T>> {
        let count = self.one::<u32>()? as usize;
        let (bytes, rest) = self.0.split_at_checked(count.checked_mul(size_of::<T>())?)?;
        self.0 = rest;
        let mut out = vec![T::zeroed(); count];
        bytemuck::cast_slice_mut(&mut out).copy_from_slice(bytes);
        Some(out)
    }

    pub fn meshes<P: Pod>(&mut self) -> Option<Vec<PackedMesh<P>>> {
        self.list(|r| Some(PackedMesh { center: r.one()?, extent: r.one()?, vertices: r.many()?, indices: r.many()? }))
    }

    /// Eine mit `u32` gezählte Liste.
    pub fn list<T>(&mut self, read: impl Fn(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        (0..self.one::<u32>()?).map(|_| read(self)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_intact_file_with_the_right_key_loads() {
        let dir = std::env::temp_dir().join(format!("bake-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("a.bin");
        let body: Vec<u8> = (0..1003u32).map(|i| (i * i) as u8).collect();
        assert!(load(&path, 7).is_none());
        save(&path, 7, &body);
        assert_eq!(load(&path, 7), Some(body.clone()));
        assert!(load(&path, 8).is_none());

        let good = std::fs::read(&path).unwrap();
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 1;
            std::fs::write(&path, &bad).unwrap();
            assert!(load(&path, 7).is_none(), "Byte {at}");
        }
        for len in [0, 8, HEAD - 1, HEAD, good.len() - 1] {
            std::fs::write(&path, &good[..len]).unwrap();
            assert!(load(&path, 7).is_none(), "Länge {len}");
        }
        std::fs::write(&path, [&good[..], &[0]].concat()).unwrap();
        assert!(load(&path, 7).is_none());

        // Der Pfad führt durch eine Datei: kein Cache, aber auch kein Abbruch.
        save(&path.join("b.bin"), 7, &body);
        save(&path, 7, &body);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "Reste im Ordner");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Warm gleich kalt, gerechnet wird nur ohne brauchbare Datei, und danach
    /// liegt wieder die gute da.
    #[test]
    fn cached_makes_once_and_heals() {
        let dir = std::env::temp_dir().join(format!("bake-cached-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("a.bin");
        let mesh =
            |k: u16| PackedMesh { center: [1.0; 3], extent: [2.0; 3], vertices: vec![7u32], indices: vec![k; 3] };
        let chains = vec![vec![mesh(0), mesh(1)], vec![], vec![mesh(2)]];
        let made = std::cell::Cell::new(0);
        let load = |key: u64| {
            let make = || {
                made.set(made.get() + 1);
                chains.clone()
            };
            let found = cached(&path, key, |r| r.list(Reader::meshes), |w, c| w.list(c, |w, m| w.meshes(m)), make);
            assert_eq!(found, chains);
            made.take()
        };
        assert_eq!([load(1), load(1)], [1, 0], "kalt, warm");
        let good = std::fs::read(&path).unwrap();
        std::fs::write(&path, &good[..good.len() / 2]).unwrap();
        assert_eq!([load(1), load(1)], [1, 0], "beschädigt, geheilt");
        assert_eq!(std::fs::read(&path).unwrap(), good);
        // Unversehrt, aber mit Bytes hinter dem Schema.
        save(&path, 1, &[&good[HEAD..], &[0]].concat());
        assert_eq!([load(1), load(2), load(1)], [1, 1, 1], "zu lang, fremder Schlüssel");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn keys_differ() {
        assert_ne!(key("a", 1), key("a", 2));
        assert_ne!(key("a", 1), key("b", 1));
    }

    #[test]
    fn reader_stops_at_the_end() {
        let mut w = Writer::default();
        w.many(&[1.5f32, 2.5]);
        assert_eq!(Reader(&w.0).many::<f32>(), Some(vec![1.5, 2.5]));
        assert_eq!(Reader(&w.0[..11]).many::<f32>(), None);
        assert_eq!(Reader(&[255; 8]).many::<f32>(), None);
        assert_eq!(Reader(&[255; 8]).meshes::<u32>(), None);
    }
}
