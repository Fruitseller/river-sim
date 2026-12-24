//! Kamera in Godot-Konvention: rechtshändig, +Y oben, Blick entlang −Z,
//! `fov_y` vertikal (Godot `keep_aspect = KEEP_HEIGHT`). Projektion mit
//! umgekehrtem Z (nah → 1, fern → 0), Clip-Raum wie wgpu (z ∈ [0, 1],
//! +Y oben, Bildzeile 0 oben); damit landet ein Weltpunkt auf demselben
//! Pixel wie in Godot.

use glam::{Mat4, Vec3};

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    /// Kamera → Welt (Godot `Camera3D.global_transform`).
    pub world_from_camera: Mat4,
    /// Vertikaler Öffnungswinkel in Radiant.
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
}

impl Camera {
    pub fn from_scene(c: &scene::Camera) -> Camera {
        Camera {
            world_from_camera: Mat4::from_cols_array(&c.world_from_camera),
            fov_y: c.fov_y_deg.to_radians(),
            near: c.near,
            far: c.far,
        }
    }

    pub fn position(&self) -> Vec3 {
        self.world_from_camera.w_axis.truncate()
    }

    /// Blickrichtung (−Z der Kamera) in Welt.
    pub fn forward(&self) -> Vec3 {
        -self.world_from_camera.z_axis.truncate().normalize()
    }

    pub fn view(&self) -> Mat4 {
        self.world_from_camera.inverse()
    }

    /// Perspektive mit umgekehrtem Z: z_ndc = (A·z + B)/(−z) mit
    /// z = −near → 1 und z = −far → 0, also A = n/(f−n), B = n·f/(f−n).
    /// x/y wie Godot (`set_perspective`, vertikales fov).
    pub fn proj(&self, aspect: f32) -> Mat4 {
        let f = 1.0 / (self.fov_y * 0.5).tan();
        let (n, fa) = (self.near, self.far);
        let a = n / (fa - n);
        let b = n * fa / (fa - n);
        Mat4::from_cols(
            glam::Vec4::new(f / aspect, 0.0, 0.0, 0.0),
            glam::Vec4::new(0.0, f, 0.0, 0.0),
            glam::Vec4::new(0.0, 0.0, a, -1.0),
            glam::Vec4::new(0.0, 0.0, b, 0.0),
        )
    }

    /// Strahl durch einen Bildpunkt (Pixel, y nach unten): Richtung, normiert, ab
    /// `position()`. Umkehrung von `project`.
    pub fn ray(&self, pixel: [f32; 2], size: [u32; 2]) -> Vec3 {
        let half = (self.fov_y * 0.5).tan();
        let x = (pixel[0] / size[0] as f32 * 2.0 - 1.0) * half * size[0] as f32 / size[1] as f32;
        let y = (1.0 - pixel[1] / size[1] as f32 * 2.0) * half;
        self.world_from_camera.transform_vector3(Vec3::new(x, y, -1.0)).normalize()
    }

    /// Weltpunkt → Pixel (x nach rechts, y nach unten) und Tiefe; `None` hinter
    /// der Kamera. Für Prüfungen und Markierungen ohne GPU.
    pub fn project(&self, p: Vec3, size: [u32; 2]) -> Option<(f32, f32, f32)> {
        self.projector(size)(p)
    }

    /// [`Camera::project`] für viele Punkte: Die Matrix entsteht nur einmal.
    pub fn projector(&self, size: [u32; 2]) -> impl Fn(Vec3) -> Option<(f32, f32, f32)> + use<> {
        let [w, h] = size.map(|s| s as f32);
        let clip_from_world = self.proj(w / h) * self.view();
        move |p| {
            let clip = clip_from_world * p.extend(1.0);
            if clip.w <= 0.0 {
                return None;
            }
            let ndc = clip.truncate() / clip.w;
            Some(((ndc.x * 0.5 + 0.5) * w, (0.5 - ndc.y * 0.5) * h, ndc.z))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam() -> Camera {
        // Kamera bei (0, 10, 20), blickt auf den Ursprung.
        let eye = Vec3::new(0.0, 10.0, 20.0);
        let back = eye.normalize();
        let right = Vec3::Y.cross(back).normalize();
        let up = back.cross(right);
        let world_from_camera = Mat4::from_cols(right.extend(0.0), up.extend(0.0), back.extend(0.0), eye.extend(1.0));
        Camera { world_from_camera, fov_y: 60f32.to_radians(), near: 0.1, far: 500.0 }
    }

    #[test]
    fn center_maps_to_image_center_and_axes_are_not_mirrored() {
        let c = cam();
        let size = [800, 600];
        let (x, y, _) = c.project(Vec3::ZERO, size).unwrap();
        assert!((x - 400.0).abs() < 1e-3 && (y - 300.0).abs() < 1e-3);
        // +X der Welt liegt rechts (Kamera blickt nach −Z), +Y oben.
        let (xr, _, _) = c.project(Vec3::X, size).unwrap();
        let (_, yu, _) = c.project(Vec3::Y, size).unwrap();
        assert!(xr > 400.0 && yu < 300.0);
    }

    #[test]
    fn reverse_z_near_is_one_far_is_zero() {
        let c = Camera { world_from_camera: Mat4::IDENTITY, fov_y: 1.0, near: 0.5, far: 100.0 };
        let (_, _, zn) = c.project(Vec3::new(0.0, 0.0, -0.5), [100, 100]).unwrap();
        let (_, _, zf) = c.project(Vec3::new(0.0, 0.0, -100.0), [100, 100]).unwrap();
        assert!((zn - 1.0).abs() < 1e-5 && zf.abs() < 1e-5);
    }

    #[test]
    fn ray_inverts_project() {
        let c = cam();
        let p = Vec3::new(3.0, 1.0, -4.0);
        let (x, y, _) = c.project(p, [800, 600]).unwrap();
        let off = c.ray([x, y], [800, 600]) - (p - c.position()).normalize();
        assert!(off.length() < 1e-4, "{off}");
    }

    #[test]
    fn vertical_fov_is_kept() {
        // Punkt auf der oberen Bildkante: tan(fov/2) · Abstand.
        let c = Camera { world_from_camera: Mat4::IDENTITY, fov_y: 1.0, near: 0.1, far: 100.0 };
        let d = 10.0;
        let (_, y, _) = c.project(Vec3::new(0.0, (0.5f32).tan() * d, -d), [1600, 900]).unwrap();
        assert!(y.abs() < 1e-2, "{y}");
    }
}
