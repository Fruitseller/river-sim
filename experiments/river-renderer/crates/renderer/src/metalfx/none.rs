//! Ohne macOS gibt es kein MetalFX: gleiche Namen wie `apple.rs`, nichts davon lässt sich bauen.

use super::{Between, Receipt, Spans, Support, Upscale};
use std::convert::Infallible;

pub fn support(_: &wgpu::Device) -> Support {
    Support::default()
}

pub struct Upscaler(Infallible);

impl Upscaler {
    pub fn new(_: &wgpu::Device, _: [u32; 2], _: [u32; 2]) -> Option<Upscaler> {
        None
    }

    pub fn fits(&self, _: [u32; 2], _: [u32; 2]) -> bool {
        match self.0 {}
    }

    pub fn encode(&self, _: &wgpu::Queue, _: &Upscale, _: &Receipt) -> bool {
        match self.0 {}
    }

    pub fn give_up(&self) {
        match self.0 {}
    }

    pub fn broken(&self) -> bool {
        match self.0 {}
    }
}

pub struct Interpolator(Infallible);

impl Interpolator {
    pub fn new(_: &wgpu::Device, _: [u32; 2], _: [u32; 2], _: wgpu::TextureFormat) -> Option<Interpolator> {
        None
    }

    pub fn fits(&self, _: [u32; 2], _: [u32; 2]) -> bool {
        match self.0 {}
    }

    pub fn encode(&self, _: &wgpu::Queue, _: &Between) -> bool {
        match self.0 {}
    }

    pub fn take_times(&self) -> Spans {
        match self.0 {}
    }

    pub fn broken(&self) -> bool {
        match self.0 {}
    }
}
