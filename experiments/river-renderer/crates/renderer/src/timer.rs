//! GPU-Zeit je Pass über Timestamp-Queries (`Features::TIMESTAMP_QUERY`).
//! Für `rr bench` und `rr shot --timings`; ohne die Fähigkeit gibt es keinen Timer, und die
//! Messung weist CPU-Zeit aus.

use std::cell::RefCell;

const MAX_PASSES: u32 = 128;

pub struct GpuTimer {
    query_set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    names: RefCell<Vec<&'static str>>,
    period_ns: f32,
}

impl GpuTimer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<GpuTimer> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let count = MAX_PASSES * 2;
        let size = count as u64 * 8;
        Some(GpuTimer {
            query_set: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("pass timestamps"),
                ty: wgpu::QueryType::Timestamp,
                count,
            }),
            resolve: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("timestamp resolve"),
                size,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            readback: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("timestamp readback"),
                size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            names: RefCell::new(Vec::new()),
            period_ns: queue.get_timestamp_period(),
        })
    }

    /// Query-Index für den Anfang eines Passes; `None`, wenn alle Plätze vergeben sind.
    fn slot(&self, name: &'static str) -> Option<u32> {
        let mut names = self.names.borrow_mut();
        let k = names.len() as u32;
        if k >= MAX_PASSES {
            return None;
        }
        names.push(name);
        Some(2 * k)
    }

    pub fn pass(&self, name: &'static str) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        let k = self.slot(name)?;
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &self.query_set,
            beginning_of_pass_write_index: Some(k),
            end_of_pass_write_index: Some(k + 1),
        })
    }

    pub fn compute_pass(&self, name: &'static str) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
        let k = self.slot(name)?;
        Some(wgpu::ComputePassTimestampWrites {
            query_set: &self.query_set,
            beginning_of_pass_write_index: Some(k),
            end_of_pass_write_index: Some(k + 1),
        })
    }

    /// Nach `submit`: wartet auf die GPU und liefert Millisekunden je Pass.
    ///
    /// Metal lässt die Vertex-Arbeit eines Passes neben den Fragmenten des
    /// vorigen laufen; Anfang bis Ende zählte diese Zeit doppelt. Ein Pass
    /// bekommt deshalb nur die Zeit seit dem Ende aller früheren. Letzter
    /// Eintrag `gesamt`: erster Anfang bis letztes Ende, samt Kopien.
    pub fn read(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Vec<(&'static str, f64)> {
        let names = std::mem::take(&mut *self.names.borrow_mut());
        if names.is_empty() {
            return Vec::new();
        }
        let wait = || device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU antwortet");
        // Erst auflösen, wenn das Bild fertig ist: im selben Befehlspuffer fehlte
        // unter Metal der Endstempel des letzten Passes (0).
        wait();
        let bytes = names.len() as u64 * 16;
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("timestamps") });
        encoder.resolve_query_set(&self.query_set, 0..names.len() as u32 * 2, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, bytes);
        queue.submit([encoder.finish()]);
        self.readback.map_async(wgpu::MapMode::Read, 0..bytes, |r| r.expect("Zeitstempel lesbar"));
        wait();
        let ticks: Vec<u64> = {
            let view = self.readback.get_mapped_range(0..bytes).expect("gemappt");
            bytemuck::pod_collect_to_vec(&view)
        };
        self.readback.unmap();
        let ms = |a: u64, b: u64| b.saturating_sub(a) as f64 * self.period_ns as f64 * 1e-6;
        let mut out = Vec::with_capacity(names.len() + 1);
        let (mut first, mut last) = (u64::MAX, 0);
        for (name, t) in names.into_iter().zip(ticks.as_chunks::<2>().0) {
            out.push((name, ms(t[0].max(last), t[1])));
            first = first.min(t[0]);
            last = last.max(t[1]);
        }
        out.push(("gesamt", ms(first, last)));
        out
    }
}
