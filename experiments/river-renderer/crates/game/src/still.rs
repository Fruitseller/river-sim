//! `riversim <szene> --still <ziel>`: Standbilder einer Szene durch die Kameras des Spiels (F1–F3),
//! ohne Fenster, ohne Simulation und ohne Wanduhr. Gleicher Ordner, gleiche Schalter, gleiches
//! Bild: gedacht für Vorher und Nachher.

use std::path::{Path, PathBuf};

use anyhow::{Context, ensure};
use glam::{Vec2, Vec3};
use renderer::orbit::{Ground, Orbit};
use renderer::{Camera, Gpu, Offscreen, Renderer, Switches};

use crate::camera::{GameCamera, LENS, PRESETS};

/// Bilder, bis das TAAU steht (wie `rr shot`).
const SETTLE_FRAMES: u32 = 64;
/// Bilder der Zeitmessung: erst warm werden, dann zählen.
const TIMED: [u32; 2] = [30, 60];

pub struct Still {
    pub out: PathBuf,
    pub size: [u32; 2],
    /// Zeitpunkt der Wellen (s).
    pub time: f32,
    /// x, z, Abstand, Gier, Neigung statt F1–F3.
    pub orbit: Option<[f32; 5]>,
    /// Danach GPU-Zeit je Pass bei laufendem Wasser messen.
    pub timings: bool,
}

/// `a,b,c` bzw. `axb` in genau `N` Zahlen.
pub fn numbers<const N: usize>(text: &str, by: char) -> anyhow::Result<[f32; N]> {
    let v = text.split(by).map(|p| Ok(p.trim().parse()?)).collect::<anyhow::Result<Vec<f32>>>()?;
    v.try_into().map_err(|_| anyhow::anyhow!("{text}: erwartet {N} Zahlen, getrennt mit `{by}`"))
}

impl Still {
    pub fn run(&self, world: &Path, view: Option<usize>, mut switches: Switches, shaders: &Path) -> anyhow::Result<()> {
        ensure!(self.size.iter().all(|&s| (64..=8192).contains(&s)), "--size {:?}", self.size);
        // Sonst hinge das Bild daran, wann der Skalierer fertig ist.
        if switches.on("metalfx") {
            switches.set("metalfx", 2.0).map_err(anyhow::Error::msg)?;
        }
        std::fs::create_dir_all(&self.out)?;
        let scene = scene::Scene::load(world).with_context(|| format!("Szene {}", world.display()))?;
        let ground = Ground::new(&scene)?;
        let aspect = self.size[0] as f32 / self.size[1] as f32;
        let mut cameras: Vec<(String, Camera, f32)> = Vec::new();
        if let Some([x, z, dist, yaw, pitch]) = self.orbit {
            let target = Vec3::new(x, ground.at(Vec2::new(x, z)), z);
            cameras.push(("eigen".into(), Orbit { target, dist, yaw, pitch }.camera(&LENS), dist));
        } else {
            for k in view.map_or(0..PRESETS.len(), |k| k..k + 1) {
                let mut camera = GameCamera::new();
                camera.set_world(scene.manifest.world.world_size, true);
                camera.preset(&PRESETS[k], &scene, &ground, aspect, true)?;
                cameras.push((format!("f{}", k + 1), camera.camera(&ground), camera.orbit.dist));
                let o = camera.orbit;
                eprintln!("F{}: --orbit {},{},{},{},{}", k + 1, o.target.x, o.target.z, o.dist, o.yaw, o.pitch);
            }
        }
        let gpu = Gpu::headless()?;
        let mut renderer = Renderer::new(&gpu, scene, switches, shaders, Offscreen::FORMAT, self.size)?;
        let target = Offscreen::new(&gpu.device, self.size);
        for (name, camera, dist) in &cameras {
            renderer.focus = *dist;
            renderer.mark_history_lost();
            for _ in 0..SETTLE_FRAMES {
                renderer.render(&gpu, camera, self.time, 0.0, &target.view);
                gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
            }
            let file = self.out.join(format!("{name}.jpg"));
            let [w, h] = self.size;
            let image = image::RgbaImage::from_raw(w, h, target.read(&gpu)).context("Bildgröße")?;
            let to = std::io::BufWriter::new(std::fs::File::create(&file)?);
            image::codecs::jpeg::JpegEncoder::new_with_quality(to, 93)
                .encode_image(&image::DynamicImage::from(image).to_rgb8())?;
            println!("{}", file.display());
            eprintln!("{name}: {}", renderer.upscaler());
        }
        // Erst danach: Das Messen lässt das Wasser laufen, die Bilder sollen ohne `--timings` dieselben sein.
        let mut time = self.time;
        for (name, camera, dist) in cameras.iter().filter(|_| self.timings) {
            println!("{name}");
            renderer.focus = *dist;
            renderer.mark_history_lost();
            time = measure(&gpu, &mut renderer, camera, time, &target)?;
        }
        Ok(())
    }
}

/// Mittlere GPU-Zeit je Pass (ms) bei laufendem Wasser; gibt die Zeit des letzten Bilds zurück.
fn measure(gpu: &Gpu, r: &mut Renderer, camera: &Camera, mut time: f32, target: &Offscreen) -> anyhow::Result<f32> {
    const DT: f32 = 1.0 / 60.0;
    r.timer = renderer::timer::GpuTimer::new(&gpu.device, &gpu.queue);
    let mut sums: Vec<(&'static str, Vec<f64>)> = Vec::new();
    for k in 0..TIMED[0] + TIMED[1] {
        time += DT;
        r.render(gpu, camera, time, DT, &target.view);
        gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
        let Some(timer) = &r.timer else { anyhow::bail!("keine GPU-Zeitstempel") };
        for (name, ms) in timer.collect(&gpu.device, &gpu.queue).into_iter().flatten().filter(|_| k >= TIMED[0]) {
            match sums.iter_mut().find(|s| s.0 == name) {
                Some(s) => s.1.push(ms),
                None => sums.push((name, vec![ms])),
            }
        }
    }
    r.timer = None;
    // Median je Pass: Ein fremdes Fenster dazwischen verzieht das Mittel.
    for (name, v) in &mut sums {
        v.sort_by(f64::total_cmp);
        println!("  {name:<28} {:6.2} ms", v[v.len() / 2]);
    }
    Ok(time)
}

#[cfg(test)]
mod tests {
    #[test]
    fn numbers_come_in_the_expected_count() {
        assert_eq!(super::numbers::<2>("1728x1052", 'x').unwrap(), [1728.0, 1052.0]);
        assert!(super::numbers::<5>("1,2,3", ',').is_err());
        assert!(super::numbers::<2>("1,b", ',').is_err());
    }
}
