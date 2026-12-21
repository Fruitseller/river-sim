//! `rr sweep`: langsame Kamerabewegung gegen Flimmern und LOD-Sprünge. Bogen
//! (`--arc` Grad) und Zoom (`--zoom` Faktor am Ende) um den Blickpunkt, dazu je
//! Bild der Unterschied zum vorigen: ein Sprung ist eine Spitze in der Reihe.
//! `--ramp name=a:b` fährt stattdessen einen Schalter bei stehender Kamera, z. B.
//! `veg_budget=0.45:0.3` mit `--arc 0 --zoom 1`: dann bleibt nur der LOD-Wechsel übrig.
//! Eine Schalterfahrt verwirft den Verlauf des TAAU jedes Bild: dazu
//! `--set taa=0 --set render_scale=1`.

use std::path::PathBuf;

use anyhow::Context;
use renderer::Camera;

use crate::Args;

pub fn run(args: &Args) -> anyhow::Result<()> {
    let _lock = crate::lock::heavy()?;
    let out = PathBuf::from(args.opt("out").context("--out fehlt")?);
    let frames: u32 = args.num("frames", 48)?;
    let (arc, zoom): (f32, f32) = (args.num("arc", 1.0)?, args.num("zoom", 0.97)?);
    let (gpu, mut renderer, offscreen, camera) = crate::offscreen_renderer(args)?;
    let w = &renderer.scene().manifest.world;
    let (eye, fwd) = (camera.position(), camera.forward());
    let t = if fwd.y < -1e-3 { (w.sea_level * w.height_scale - eye.y) / fwd.y } else { 50.0 };
    let target = eye + fwd * t;
    let ramp = args
        .opt("ramp")
        .map(|r| {
            let (name, span) = r.split_once('=').context("--ramp name=a:b")?;
            let (a, b) = span.split_once(':').context("--ramp name=a:b")?;
            anyhow::Ok((name.to_string(), a.parse::<f32>()?, b.parse::<f32>()?))
        })
        .transpose()?;
    crate::settle(&gpu, &mut renderer, &camera, 0.0, &offscreen);
    let mut last: Option<Vec<u8>> = None;
    println!("Bild  Mittel |Δ|  Pixel mit |Δ| > 32 (%)");
    for f in 0..frames {
        let s = f as f32 / (frames - 1).max(1) as f32;
        if let Some((name, a, b)) = &ramp {
            renderer.switches.set(name, a + (b - a) * s).map_err(anyhow::Error::msg)?;
        }
        let rot = glam::Mat4::from_translation(target)
            * glam::Mat4::from_rotation_y((arc * s).to_radians())
            * glam::Mat4::from_translation(-target);
        let mut m = rot * camera.world_from_camera;
        let back = m.w_axis.truncate() - target;
        m.w_axis = (target + back * zoom.powf(s)).extend(1.0);
        let cam = Camera { world_from_camera: m, ..camera };
        renderer.render(&gpu, &cam, f as f32 / 60.0, 1.0 / 60.0, &offscreen.view);
        let px = offscreen.read(&gpu);
        if let Some(last) = &last {
            let d = px.iter().zip(last).map(|(a, b)| a.abs_diff(*b));
            let mean = d.clone().map(f64::from).sum::<f64>() / px.len() as f64 * 4.0 / 3.0;
            let big = d.collect::<Vec<_>>().as_chunks::<4>().0.iter().filter(|p| p.iter().any(|&v| v > 32)).count();
            println!("{f:4}  {mean:9.4}  {:7.4}", big as f64 / (px.len() / 4) as f64 * 100.0);
        }
        crate::save_png(&out.join(format!("{f:04}.png")), renderer.size(), px.clone())?;
        last = Some(px);
    }
    println!("{frames} Bilder nach {}", out.display());
    Ok(())
}
