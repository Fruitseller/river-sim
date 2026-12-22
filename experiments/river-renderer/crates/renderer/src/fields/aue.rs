//! Geschichte der Aue (`scene::floodplain`, CPU, einmal je Szene), gelesen über
//! `common/aue.wgsl` (Gruppe 1, Bindungen 5–7). Kanäle: Kopf von
//! `scene/src/floodplain/mod.rs`.
//!
//! | Feld | Format |
//! | --- | --- |
//! | `aue_time` | Rgba32Float, (2n)² |
//! | `aue_form` | Rgba16Float, 2n × 4n: zwei Hälften über demselben Weltquadrat |
//! | `aue_chron` | Rgba32Float, 4096×13, nur `textureLoad` |

use anyhow::Context;
use wgpu::TextureFormat as F;

use super::{Field, FieldStore};
use crate::frame::PassInit;
use crate::switches::Switch;

pub const SWITCHES: &[Switch] =
    &[Switch { name: "aue_relief", default: 1.0, doc: "Uferwälle, Altarm-Mulden und Kanten der Aue im Höhenfeld" }];

/// Rechnet und registriert die Felder; einmal je Szene, `R` rechnet nicht neu.
pub fn register(init: &PassInit) -> anyhow::Result<()> {
    if init.fields.get("aue_time").is_ok() {
        return Ok(());
    }
    let f = scene::floodplain::fields(init.scene).context("Aue-Felder")?;
    let size = [f.res, f.res];
    init.fields.create("aue_form", [f.res, 2 * f.res], 1, F::Rgba16Float, bytemuck::cast_slice(&f.form), f.rect);
    init.fields.create(
        "aue_chron",
        scene::floodplain::CHRON_SIZE,
        1,
        F::Rgba32Float,
        bytemuck::cast_slice(&f.chron),
        f.rect,
    );
    init.fields.create("aue_time", size, 1, F::Rgba32Float, bytemuck::cast_slice(&f.time), f.rect);
    Ok(())
}

/// Bindungen 5–7 der Gruppe 1, in dieser Reihenfolge.
pub fn bindings(fields: &FieldStore) -> anyhow::Result<[Field; 3]> {
    Ok([fields.get("aue_time")?, fields.get("aue_form")?, fields.get("aue_chron")?])
}
