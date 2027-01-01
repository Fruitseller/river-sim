//! Geteilte GPU-Objekte zweier Renderer. Bei der Übernahme eines Weltstands entsteht der
//! neue Renderer im Hintergrund, während der alte noch zeichnet; danach zeichnet der alte
//! nie wieder. Drei Arten von Objekten dürfen deshalb beiden gehören:
//!
//! - Texturen ohne Anfangsinhalt: Was die GPU selbst füllt (Bildziele, Arbeitstexturen,
//!   abgeleitete Felder), beschreibt der neue Renderer erst in seinem ersten Bild.
//! - Puffer, die jedes Bild füllt, bevor es sie liest.
//! - Unveränderliche Daten des Programms (Bibliotheken, Scans, Rauschen).
//!
//! Eigene Kopien braucht, was der Worker beim Bauen hochlädt, und jeder andere Puffer. Shader, Layouts
//! und Pipelines teilt [`crate::programs`].
//!
//! [`Pool::scope`] schaltet das Teilen für einen Bau ein; [`crate::memory::Tracked`] fragt
//! hier nach. Die k-te Textur gleicher Beschreibung bekommt den k-ten Platz. Voraussetzung:
//! Wer eine Textur nur stellenweise beschreibt und den Rest als null liest, holt sie mit
//! `texture_own`.

use std::cell::RefCell;
use std::sync::atomic::AtomicU32;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

#[derive(Clone, PartialEq)]
struct Key {
    label: String,
    size: wgpu::Extent3d,
    mips: u32,
    samples: u32,
    dimension: wgpu::TextureDimension,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
    /// Adresse der Daten, 0 = ohne Anfangsinhalt.
    data: usize,
}

#[derive(Clone, PartialEq)]
struct BufferKey {
    label: String,
    usage: wgpu::BufferUsages,
    /// Wie bei [`Key`].
    data: usize,
    len: u64,
}

struct Slot<K, T> {
    key: K,
    object: T,
    used: bool,
    /// Erst im laufenden Bau angelegt.
    new: bool,
    /// Was der Nachfolger über den Inhalt wissen muss, s. [`filled`].
    filled: Arc<AtomicU32>,
    /// Gilt der Inhalt für jede Welt, s. [`timeless`]?
    timeless: bool,
}

#[derive(Default)]
struct Slots {
    textures: Vec<Slot<Key, wgpu::Texture>>,
    buffers: Vec<Slot<BufferKey, wgpu::Buffer>>,
}

/// Je GPU-Gerät einer. Höchstens ein Bau zur Zeit.
#[derive(Clone, Default)]
pub struct Pool(Arc<Mutex<Slots>>);

thread_local! {
    static ACTIVE: RefCell<Option<Pool>> = const { RefCell::new(None) };
}

impl Pool {
    /// Auch nach einer Panik mitten in `take`: Dann fehlt nur der neue Platz.
    fn slots(&self) -> MutexGuard<'_, Slots> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Andere Welt: Der nächste Bau übernimmt nur, was für jede gilt.
    pub fn forget_world(&self) {
        let mut slots = self.slots();
        slots.textures.iter_mut().filter(|s| !s.timeless).for_each(|s| s.filled = Default::default());
    }

    /// Ein Bau ist gescheitert: Der nächste übernimmt keinen Inhalt. Eine Marke kann stehen, ohne dass die GPU die
    /// Textur je gefüllt hat.
    pub fn forget(&self) {
        let mut slots = self.slots();
        slots.textures.iter_mut().for_each(|s| s.filled = Default::default());
    }

    /// Baut mit geteilten Objekten. Was dieser Bau nicht mehr braucht, gibt der Vorrat frei;
    /// der alte Renderer hält es, solange er lebt. Scheitert er, auch mit einer Panik, bleibt der Vorrat, wie er war:
    /// Was neu dazukam, kann ungültig sein.
    pub fn scope<R>(&self, build: impl FnOnce() -> anyhow::Result<R>) -> anyhow::Result<R> {
        ACTIVE.set(Some(self.clone()));
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(build));
        ACTIVE.set(None);
        let done = matches!(out, Ok(Ok(_)));
        {
            let mut slots = self.slots();
            slots.textures.retain_mut(|s| s.keep(done));
            slots.buffers.retain_mut(|s| s.keep(done));
        }
        out.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    }
}

impl<K, T> Slot<K, T> {
    /// Nach einem Bau: Bleibt es im Vorrat?
    fn keep(&mut self, done: bool) -> bool {
        let (used, new) = (std::mem::take(&mut self.used), std::mem::take(&mut self.new));
        if done { used } else { !new }
    }
}

fn take<K: PartialEq, T: Clone>(slots: &mut Vec<Slot<K, T>>, key: K, make: impl FnOnce() -> T) -> T {
    if let Some(s) = slots.iter_mut().find(|s| !s.used && s.key == key) {
        s.used = true;
        return s.object.clone();
    }
    let object = make();
    let filled = Default::default();
    slots.push(Slot { key, object: object.clone(), used: true, new: true, filled, timeless: false });
    object
}

/// Aus dem Vorrat des laufenden Baus, sonst neu. `data`: `None` = ohne Anfangsinhalt.
pub(crate) fn texture(
    desc: &wgpu::TextureDescriptor,
    data: Option<&'static [u8]>,
    make: impl FnOnce() -> wgpu::Texture,
) -> wgpu::Texture {
    let Some(pool) = ACTIVE.with_borrow(Clone::clone) else { return make() };
    let key = Key {
        label: desc.label.unwrap_or_default().into(),
        size: desc.size,
        mips: desc.mip_level_count,
        samples: desc.sample_count,
        dimension: desc.dimension,
        format: desc.format,
        usage: desc.usage,
        data: data.map_or(0, |d| d.as_ptr() as usize),
    };
    take(&mut pool.slots().textures, key, make)
}

/// Marke einer Textur, deren Inhalt der Nachfolger weiter benutzt: 0 = leer, sonst ein Wert
/// des Erzeugers. Wer die Textur füllt, setzt sie. Außerhalb eines geteilten Baus ist sie
/// immer neu, nach [`Pool::forget_world`] auch.
pub(crate) fn filled(texture: &wgpu::Texture) -> Arc<AtomicU32> {
    mark(texture, false)
}

/// Dasselbe für Inhalt, der an keiner Welt und keinem Schalter hängt: Die Marke übersteht den Wechsel der Welt.
pub(crate) fn timeless(texture: &wgpu::Texture) -> Arc<AtomicU32> {
    mark(texture, true)
}

fn mark(texture: &wgpu::Texture, timeless: bool) -> Arc<AtomicU32> {
    let Some(pool) = ACTIVE.with_borrow(Clone::clone) else { return Default::default() };
    let mut slots = pool.slots();
    let Some(slot) = slots.textures.iter_mut().find(|s| s.object == *texture) else { return Default::default() };
    slot.timeless = timeless;
    slot.filled.clone()
}

/// Wie [`texture`]: ein Puffer aus Daten des Programms, oder `len` Bytes, die jedes Bild neu füllt.
pub(crate) fn buffer(
    label: &str,
    usage: wgpu::BufferUsages,
    len: u64,
    data: Option<&'static [u8]>,
    make: impl FnOnce() -> wgpu::Buffer,
) -> wgpu::Buffer {
    let Some(pool) = ACTIVE.with_borrow(Clone::clone) else { return make() };
    let key = BufferKey { label: label.into(), usage, data: data.map_or(0, |d| d.as_ptr() as usize), len };
    take(&mut pool.slots().buffers, key, make)
}
