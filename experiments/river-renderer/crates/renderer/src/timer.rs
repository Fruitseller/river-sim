//! GPU-Zeit je Render-Pass über Timestamp-Queries (`Features::TIMESTAMP_QUERY`).
//! Nur für `rr bench`; ohne die Fähigkeit gibt es keinen Timer, und die
//! Messung weist CPU-Zeit aus.

use std::cell::RefCell;

const MAX_PASSES: u32 = 32;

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

    /// Anfang/Ende eines Passes; `None`, wenn alle Plätze vergeben sind.
    pub fn pass(&self, name: &'static str) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        let mut names = self.names.borrow_mut();
        let k = names.len() as u32;
        if k >= MAX_PASSES {
            return None;
        }
        names.push(name);
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &self.query_set,
            beginning_of_pass_write_index: Some(2 * k),
            end_of_pass_write_index: Some(2 * k + 1),
        })
    }

    /// Nach dem letzten Pass, vor `finish`.
    pub fn resolve(&self, encoder: &mut wgpu::CommandEncoder) {
        let n = self.names.borrow().len() as u32 * 2;
        if n == 0 {
            return;
        }
        encoder.resolve_query_set(&self.query_set, 0..n, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, n as u64 * 8);
    }

    /// Nach `submit`: wartet auf die GPU und liefert Millisekunden je Pass.
    pub fn read(&self, device: &wgpu::Device) -> Vec<(&'static str, f64)> {
        let names = std::mem::take(&mut *self.names.borrow_mut());
        if names.is_empty() {
            return Vec::new();
        }
        let bytes = names.len() as u64 * 16;
        self.readback.map_async(wgpu::MapMode::Read, 0..bytes, |r| r.expect("Zeitstempel lesbar"));
        device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU antwortet");
        let ticks: Vec<u64> = {
            let view = self.readback.get_mapped_range(0..bytes).expect("gemappt");
            bytemuck::pod_collect_to_vec(&view)
        };
        self.readback.unmap();
        names
            .into_iter()
            .enumerate()
            .map(|(k, name)| {
                let dt = ticks[2 * k + 1].saturating_sub(ticks[2 * k]);
                (name, dt as f64 * self.period_ns as f64 * 1e-6)
            })
            .collect()
    }
}
