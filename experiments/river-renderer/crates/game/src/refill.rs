//! Puffer, den jedes Bild neu füllt. Er wächst mit dem Bedarf und bleibt sonst derselbe.

use renderer::Gpu;
use renderer::memory::Tracked;

pub struct Refill {
    label: &'static str,
    usage: wgpu::BufferUsages,
    buffer: Option<wgpu::Buffer>,
}

impl Refill {
    pub fn new(label: &'static str, usage: wgpu::BufferUsages) -> Refill {
        Refill { label, usage: usage | wgpu::BufferUsages::COPY_DST, buffer: None }
    }

    /// Höchstens einmal je `submit`: Der Inhalt gilt ab dem nächsten.
    pub fn fill(&mut self, gpu: &Gpu, bytes: &[u8]) -> &wgpu::Buffer {
        let need = bytes.len() as u64;
        self.buffer.take_if(|b| b.size() < need);
        let buffer = self.buffer.get_or_insert_with(|| {
            let size = need.next_power_of_two().max(1 << 12);
            let (label, usage) = (Some(self.label), self.usage);
            gpu.device.buffer(&wgpu::BufferDescriptor { label, size, usage, mapped_at_creation: false })
        });
        gpu.queue.write_buffer(buffer, 0, bytes);
        buffer
    }
}
