//! Optik des fertigen Bilds: Schärfung, Tiefenschärfe und Bloom über dem (aufgelösten oder
//! internen) HDR. Kein eigener Pass: `compose.wgsl` läuft im Vollbild-Pass des
//! Tonemappings, das spart ein HDR-Bild in Ausgabegröße.

use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[Switch { name: "sharpen", default: 0.4, doc: "Schärfung nach dem TAAU (0…1)" }];

/// Benannte Optik (`rr … --look name`): Tiefenschärfe, Bloom und Schärfung zusammen,
/// Schaltersätze über den Vorgaben, einzelne `--set` gelten danach.
pub const LOOKS: &[(&str, &[(&str, f32)])] = &[
    // Zum Beurteilen von Details und für Flimmer-Vergleiche.
    ("klar", &[("dof", 0.0), ("bloom", 0.02), ("sharpen", 0.4)]),
    // Leichte Tiefe, Glanz auf Wasser und Schnee; hält jedes Detail lesbar. Rund 1 Pixel
    // Zerstreuungsradius vorn und hinten in jedem Kameraabstand (3456 breit): mit
    // voller Öffnung (`dof_far` 1) wurden in der Totalen die Gipfel weich.
    ("natur", &[("dof", 0.2), ("dof_far", 0.3), ("bloom", 0.05), ("sharpen", 0.4)]),
    // Modell auf dem Tisch: scharfes Querband durch das Ziel.
    ("diorama", &[("dof", 1.0), ("dof_far", 1.0), ("bloom", 0.06), ("sharpen", 0.5)]),
];

/// Was das Tonemapping zusammensetzt.
pub struct Inputs<'a> {
    /// Verlauf des TAA (Ausgabegröße) oder HDR (intern).
    pub source: &'a wgpu::TextureView,
    /// `source` kommt vom TAA (wird geschärft).
    pub resolved: bool,
    /// Ebenen der starken Tiefenschärfe: Hintergrund, Vordergrund.
    pub blur: Option<[&'a wgpu::TextureView; 2]>,
    /// Bloom: feinste Stufe, alle gröberen.
    pub bloom: Option<[&'a wgpu::TextureView; 2]>,
}
