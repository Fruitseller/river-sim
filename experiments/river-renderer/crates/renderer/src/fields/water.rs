//! Wasser- und Gerinnefelder (`scene::channel`, CPU, einmal je Szene), gelesen
//! über `common/channel.wgsl` (Gruppe 1, Bindungen 2–4):
//!
//! | Feld | Format | Kanäle |
//! | --- | --- | --- |
//! | `water_level` | Rg32Float, `channel_res`² | R Wasserspiegel W (Welt-Y; ohne Wasser −100, jenseits des Ufers stetig unter das Gelände fallend) · G Untergrenze des Geländes (Welt-Y) |
//! | `channel` | Rgba16Float, `channel_res`² | R Bett-Solltiefe unter W (negativ = Obergrenze des Geländes über W) · G Abstand zur Uferlinie (Welt, negativ im Wasser, gekappt bei 4) · B Seite −1 Gleithang … +1 Prallhang (im Altarm −1 Luv-Ende … +1 Lee-Ende) · A Riffel (0 Kolk … 1; negativ = stehendes Wasser, Altarm oder verlassenes Bett, −0,05 offen … −1 verlandet: Schilf) |
//! | `flow_velocity` | Rgba16Float, halbe Auflösung, Mips | RG Oberflächengeschwindigkeit xz (Welt/s) · B Weißwasser 0…1 · A Halbbreite des Gerinnes (Welt) |
//! | `water_quality` | Rgba8Unorm, halbe Auflösung | R Fracht · G Gletschermilch · B Huminstoffe · A Bindung der Simulation |
//! | `opening` | Rg16Float, (2n)² | R Beginn · G Dauer, mit denen sich ein neues Bett im Übergang der Stände öffnet (Anteile, `common/lift.wgsl`) |
//! | `drift` | Rgba16Float, (2n)² | RG Versatz eines wandernden Laufs vom vorigen in diesen Stand (Welt, xz) · B wann sein vorderes Ufer ankommt, an einer weichenden Wand deren Kante · A wann das hintere abzieht (Anteile des Wegs) |
//! | `delta` | Rg16Float, (2n)² | R Höhe der Deltas über dem Meer mal Deckung · G Deckung (`scene::channel::delta`, Bindung 18, nur `fields/height.wgsl`); ohne Delta 1² |
//! | `coast` | Rg32Float, n² | R Abstand zur Küstenlinie (Welt, + im Meer) · G Laufzeit der Wellen zur Küste (s) |
//! | `silt` | R8Unorm, n², sonst 1² | Quelle des Schwebstoffstoßes nach einem Durchstich (`scene::channel::silt`) |
//! | `sim_flow` | Rgba16Float, Kachelatlas (`sim_atlas.wgsl`), je Bild | RG simulierte Geschwindigkeit · B Spiegel − W · A 0 außerhalb der Kacheln, sonst 1 + Schaumquelle (Erzeuger: `passes/water/sim.rs`) |
//!
//! `flow_velocity` heißt nicht `flow`, weil der Export schon einen Puffer `flow` hat.
//!
//! Auflösung: 4096² über 112,6 Einheiten sind 0,0275 je Texel, wie das Feld
//! `height`, das den Einschnitt trägt; der größte Fluss ist 23 Texel breit, der
//! schmalste Bach zwei. In `nah` (0,008 je Pixel) liegt ein Texel auf 3,5 px; das
//! genügt, weil alle Kanäle glatte Funktionen sind und die Uferlinie als
//! Schnitt interpolierter Flächen entsteht, nicht an Texelkanten.

use anyhow::Context;

use super::{Field, FieldStore, world_rect};
use crate::frame::PassInit;
use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "channel_res", default: 4096.0, doc: "Kantenlänge der Gerinnefelder, wirkt beim Start" },
    Switch { name: "river_boulders", default: 1.0, doc: "Felsblöcke in Schnellen, wirkt beim Start" },
    Switch { name: "channel_carve", default: 1.0, doc: "Bett und Ufer ins Gelände schneiden" },
];

/// `generated/opening.wgsl`
pub fn wgsl() -> String {
    use scene::channel::opening::DURATION;
    format!("const OPENING_DURATION: f32 = {DURATION:?};\n")
}

/// `generated/delta.wgsl`
pub fn delta_wgsl() -> String {
    use scene::channel::{PLATE_HIGH, PLATE_REACH, PLATE_SHARE};
    let [from, to] = PLATE_SHARE;
    format!(
        "const DELTA_HIGH: f32 = {PLATE_HIGH:?};\nconst DELTA_REACH: f32 = {PLATE_REACH:?};\n\
         const DELTA_SHARE: vec2<f32> = vec2<f32>({from:?}, {to:?});\n"
    )
}

/// Gerechnet, aber noch nicht auf der GPU.
pub struct Pending(scene::channel::WaterFields, scene::floodplain::AueFields);

/// Rechnet die Felder samt denen der Aue (`aue`): beide teilen den teuersten Teil der Rechnung. Auf die GPU kommt
/// davon erst `water_level`, mehr braucht die Höhen-Synthese nicht, und neben ihren Zwischenstufen ist wenig Platz.
/// Einmal je Szene, `R` rechnet nicht neu.
pub fn compute(init: &PassInit) -> anyhow::Result<Option<Pending>> {
    if init.fields.get("water_level").is_ok() {
        return Ok(None);
    }
    let params = scene::channel::Params {
        res: (init.switches.get("channel_res").clamp(256.0, 8192.0) as usize).next_power_of_two(),
        boulders: init.switches.get("river_boulders"),
        ..Default::default()
    };
    let memory = &mut init.memory.borrow_mut();
    let (f, aue) =
        scene::channel::fields_with_floodplain(init.scene, &params, memory).context("Gerinne- und Aue-Felder")?;
    upload(init, "water_level", f.res, 1, wgpu::TextureFormat::Rg32Float, bytemuck::cast_slice(&f.level));
    Ok(Some(Pending(f, aue)))
}

fn upload(init: &PassInit, name: &str, size: usize, mips: u32, format: wgpu::TextureFormat, bytes: &[u8]) {
    init.fields.create(name, [size, size], mips, format, bytes, world_rect(&init.scene.manifest.world));
}

/// Der Rest von `compute`.
pub fn register(init: &PassInit, pending: Pending) {
    let Pending(f, aue) = pending;
    super::aue::upload(init, &aue);
    let upload = |name: &str, size, mips, format, bytes: &[u8]| upload(init, name, size, mips, format, bytes);
    use wgpu::TextureFormat as F;
    upload("channel", f.res, 1, F::Rgba16Float, bytemuck::cast_slice(&f.channel));
    upload("flow_velocity", f.res / 2, (f.res / 2).ilog2() + 1, F::Rgba16Float, bytemuck::cast_slice(&f.flow));
    upload("water_quality", f.res / 2, 1, F::Rgba8Unorm, bytemuck::cast_slice(&f.quality));
    init.fields.register_list("sim_tiles", &f.sim);
    init.fields.register_list("spray_emitters", &f.spray);
    let silt = if f.silt.is_empty() { (1, &[0u8][..]) } else { (f.coast.n, &f.silt[..]) };
    upload("silt", silt.0, 1, F::R8Unorm, silt.1);
    // Ohne neues Bett überall der gewöhnliche Gang: Beginn 0, Dauer 1 (halbe Genauigkeit). Ohne
    // wandernden Lauf kein Versatz.
    let o = f.opening;
    let (size, beds, drift) =
        if o.size == 0 { (1, vec![[0, 0x3c00]], vec![[0; 4]]) } else { (o.size, o.beds, o.drift) };
    upload("opening", size, 1, F::Rg16Float, bytemuck::cast_slice(&beds));
    upload("drift", size, 1, F::Rgba16Float, bytemuck::cast_slice(&drift));
    init.fields.set_opening((size > 1).then(|| super::local::Opening { size, beds: beds.into(), drift: drift.into() }));
    let delta = if f.delta.size == 0 { (1, &[[0; 2]][..]) } else { (f.delta.size, &f.delta.data[..]) };
    upload("delta", delta.0, 1, F::Rg16Float, bytemuck::cast_slice(delta.1));
    upload("coast", f.coast.n, 1, F::Rg32Float, bytemuck::cast_slice(&f.coast.data));
}

/// Bindungen 2–4 der Gruppe 1, in dieser Reihenfolge.
pub fn bindings(fields: &FieldStore) -> anyhow::Result<[Field; 3]> {
    Ok([fields.get("water_level")?, fields.get("channel")?, fields.get("flow_velocity")?])
}
