//! Optik des fertigen Bilds: Schärfung und Bloom über dem (aufgelösten oder
//! internen) HDR. Kein eigener Pass: `compose.wgsl` läuft im Vollbild-Pass des
//! Tonemappings, das spart ein HDR-Bild in Ausgabegröße.

use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[Switch { name: "sharpen", default: 0.4, doc: "Schärfung nach dem TAAU (0…1)" }];

/// Was das Tonemapping zusammensetzt.
pub struct Inputs<'a> {
    /// Verlauf des TAA (Ausgabegröße) oder HDR (intern).
    pub source: &'a wgpu::TextureView,
    /// `source` kommt vom TAA (wird geschärft).
    pub resolved: bool,
    /// Bloom: feinste Stufe, alle gröberen.
    pub bloom: Option<[&'a wgpu::TextureView; 2]>,
}
