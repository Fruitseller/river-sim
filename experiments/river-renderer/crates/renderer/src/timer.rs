//! GPU-Zeit je Pass über Timestamp-Queries (`Features::TIMESTAMP_QUERY`).
//! Für `rr bench` und `rr shot --timings`; ohne die Fähigkeit gibt es keinen
//! Timer, und die Messung weist nur die Bildzeit aus.
//!
//! Ein Ring aus Messplätzen, damit das Auslesen nie auf die GPU wartet: Bilder
//! überlappen wie im Betrieb. Ein Platz wird erst aufgelöst, wenn SEIN Bild
//! fertig ist; im selben Befehlspuffer fehlte unter Metal der Endstempel des
//! letzten Passes (0).

use crate::memory::Tracked;
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_PASSES: u32 = 128;
const SLOTS: usize = 5;

/// Millisekunden je Pass eines Bilds in Aufzeichnungsreihenfolge, zuletzt `gesamt`.
pub type FrameTimes = Vec<(&'static str, f64)>;

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Free,
    /// Bild eingereicht, `done` meldet sein Ende.
    Submitted,
    /// Stempel aufgelöst, `done` meldet den gemappten Puffer.
    Mapping,
}

struct Slot {
    query_set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    names: RefCell<Vec<&'static str>>,
    serial: Cell<u64>,
    phase: Cell<Phase>,
    done: RefCell<Arc<AtomicBool>>,
}

pub struct GpuTimer {
    slots: Vec<Slot>,
    /// Platz des Bilds, das gerade aufgezeichnet wird.
    current: Cell<Option<usize>>,
    /// Begonnene Bilder.
    count: Cell<u64>,
    /// Spätestes Ende (Ticks) aller schon gelesenen Bilder.
    ended: Cell<u64>,
    period_ns: f32,
    ends: RefCell<Vec<(u64, f64, f64)>>,
}

impl GpuTimer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<GpuTimer> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let count = MAX_PASSES * 2;
        let buffer = |label, usage| {
            device.buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: count as u64 * 8,
                usage,
                mapped_at_creation: false,
            })
        };
        use wgpu::BufferUsages as U;
        let slot = || Slot {
            query_set: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("pass timestamps"),
                ty: wgpu::QueryType::Timestamp,
                count,
            }),
            resolve: buffer("timestamp resolve", U::QUERY_RESOLVE | U::COPY_SRC),
            readback: buffer("timestamp readback", U::MAP_READ | U::COPY_DST),
            names: Default::default(),
            serial: Default::default(),
            phase: Cell::new(Phase::Free),
            done: Default::default(),
        };
        Some(GpuTimer {
            slots: (0..SLOTS).map(|_| slot()).collect(),
            current: Cell::new(None),
            count: Cell::new(0),
            ended: Cell::new(0),
            period_ns: queue.get_timestamp_period(),
            ends: Default::default(),
        })
    }

    /// Vor dem Aufzeichnen eines Bilds. Ohne freien Platz bleibt es ungemessen.
    pub(crate) fn begin(&self) {
        let free = self.slots.iter().position(|s| s.phase.get() == Phase::Free);
        self.count.set(self.count.get() + 1);
        if let Some(k) = free {
            self.slots[k].names.borrow_mut().clear();
            self.slots[k].serial.set(self.count.get());
        }
        self.current.set(free);
    }

    /// Nach dem Einreichen dieses Bilds.
    pub(crate) fn submitted(&self, queue: &wgpu::Queue) {
        let Some(slot) = self.current.take().map(|k| &self.slots[k]) else { return };
        let done = Arc::new(AtomicBool::new(false));
        *slot.done.borrow_mut() = done.clone();
        slot.phase.set(Phase::Submitted);
        queue.on_submitted_work_done(move || done.store(true, Ordering::Release));
    }

    /// Platz und Query-Index für den Anfang eines Passes.
    fn reserve(&self, name: &'static str) -> Option<(&wgpu::QuerySet, u32)> {
        let slot = &self.slots[self.current.get()?];
        let mut names = slot.names.borrow_mut();
        let k = names.len() as u32;
        if k >= MAX_PASSES {
            return None;
        }
        names.push(name);
        Some((&slot.query_set, 2 * k))
    }

    pub fn pass(&self, name: &'static str) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        let (query_set, k) = self.reserve(name)?;
        Some(wgpu::RenderPassTimestampWrites {
            query_set,
            beginning_of_pass_write_index: Some(k),
            end_of_pass_write_index: Some(k + 1),
        })
    }

    pub fn compute_pass(&self, name: &'static str) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
        let (query_set, k) = self.reserve(name)?;
        Some(wgpu::ComputePassTimestampWrites {
            query_set,
            beginning_of_pass_write_index: Some(k),
            end_of_pass_write_index: Some(k + 1),
        })
    }

    /// Nummer des zuletzt gezeichneten Bilds, s. `collect_numbered`.
    pub fn serial(&self) -> u64 {
        self.count.get()
    }

    /// Bringt fertige Bilder voran und liefert die inzwischen lesbaren Zeiten.
    /// Blockiert nie.
    pub fn collect(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Vec<FrameTimes> {
        self.collect_numbered(device, queue).into_iter().map(|(_, times)| times).collect()
    }

    /// Ende der inzwischen ausgelesenen Bilder auf der GPU: Nummer, `gesamt` (ms), Zeitpunkt
    /// (ns; auf dem Mac die Systemuhr `mach_absolute_time`). Leert die Liste.
    pub fn take_ends(&self) -> Vec<(u64, f64, f64)> {
        let mut ends = std::mem::take(&mut *self.ends.borrow_mut());
        ends.sort_by_key(|e| e.0);
        ends
    }

    /// Wie `collect`, mit der Nummer des Bilds (`serial`).
    pub fn collect_numbered(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Vec<(u64, FrameTimes)> {
        let _ = device.poll(wgpu::PollType::Poll);
        let mut out = Vec::new();
        // In der Reihenfolge der Bilder: jedes zählt ab dem Ende des vorigen.
        let mut slots: Vec<&Slot> = self.slots.iter().collect();
        slots.sort_by_key(|s| s.serial.get());
        for slot in slots {
            if slot.phase.get() == Phase::Free || !slot.done.borrow().load(Ordering::Acquire) {
                continue;
            }
            let count = slot.names.borrow().len();
            let bytes = count as u64 * 16;
            if slot.phase.get() == Phase::Submitted && count > 0 {
                let mut encoder =
                    device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("timestamps") });
                encoder.resolve_query_set(&slot.query_set, 0..count as u32 * 2, &slot.resolve, 0);
                encoder.copy_buffer_to_buffer(&slot.resolve, 0, &slot.readback, 0, bytes);
                queue.submit([encoder.finish()]);
                let done = Arc::new(AtomicBool::new(false));
                *slot.done.borrow_mut() = done.clone();
                // Auch ein Fehler zählt als fertig, etwa wenn der Renderer währenddessen geht: Dann lässt sich unten nichts
                // lesen, diese Zeiten fehlen, und der Platz wird wieder frei.
                slot.readback.map_async(wgpu::MapMode::Read, 0..bytes, move |_| done.store(true, Ordering::Release));
                slot.phase.set(Phase::Mapping);
                continue;
            }
            let read = || slot.readback.get_mapped_range(0..bytes).ok().map(|r| bytemuck::pod_collect_to_vec(&r));
            let ticks: Option<Vec<u64>> = if count > 0 { read() } else { None };
            if let Some(ticks) = ticks {
                slot.readback.unmap();
                let times = frame_times(&slot.names.borrow(), &ticks, self.ended.get(), self.period_ns);
                self.ended.set(ticks.iter().copied().fold(self.ended.get(), u64::max));
                let total = times.last().map_or(0.0, |t| t.1);
                let end = ticks.iter().max().copied().unwrap_or(0) as f64 * self.period_ns as f64;
                let mut ends = self.ends.borrow_mut();
                ends.push((slot.serial.get(), total, end));
                // Ohne Abnehmer (`rr bench`) nicht wachsen.
                if ends.len() > 64 {
                    ends.remove(0);
                }
                out.push((slot.serial.get(), times));
            }
            slot.phase.set(Phase::Free);
        }
        out
    }
}

/// Metal lässt die Vertex-Arbeit eines Passes neben den Fragmenten des
/// vorigen laufen; Anfang bis Ende zählte diese Zeit doppelt. Ein Pass
/// bekommt deshalb nur die Zeit seit dem Ende aller früheren, auch derer des
/// vorigen Bilds (`before`): sonst trüge der erste Pass dessen Rest. Letzter
/// Eintrag `gesamt`: erster Anfang bis letztes Ende, samt Kopien (die haben
/// keine eigenen Stempel, `gesamt` − Summe ist ihr Rest).
fn frame_times(names: &[&'static str], ticks: &[u64], before: u64, period_ns: f32) -> FrameTimes {
    let ms = |a: u64, b: u64| b.saturating_sub(a) as f64 * period_ns as f64 * 1e-6;
    let mut out = FrameTimes::with_capacity(names.len() + 1);
    let (mut first, mut last) = (u64::MAX, before);
    for (name, t) in names.iter().zip(ticks.as_chunks::<2>().0) {
        let time = ms(t[0].max(last), t[1]);
        match out.iter_mut().find(|(n, _)| n == name) {
            Some((_, sum)) => *sum += time,
            None => out.push((name, time)),
        }
        first = first.min(t[0]);
        last = last.max(t[1]);
    }
    out.push(("gesamt", ms(first.max(before), last)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_counts_from_the_end_of_the_previous_one() {
        let ticks = [2_000_000, 6_000_000, 5_000_000, 9_000_000];
        let times = |before| frame_times(&["a", "b"], &ticks, before, 1.0);
        assert_eq!(times(0), [("a", 4.0), ("b", 3.0), ("gesamt", 7.0)]);
        assert_eq!(times(5_000_000), [("a", 1.0), ("b", 3.0), ("gesamt", 4.0)]);
    }
}
