//! Fly-Kamera: Position plus Gier- und Nickwinkel, rechtshändig, Y zeigt nach oben.
//!
//! Gier 0 schaut nach -Z, positive Gier dreht nach links (gegen den Uhrzeigersinn von oben gesehen).
//! Winkel werden in Grad angegeben (CLI, Karten), intern in Bogenmaß gerechnet.

use glam::{Mat4, Vec3};

/// Größter Nickwinkel nach oben und unten, knapp unter 90 Grad, damit `look_to` nie entartet.
pub const MAX_PITCH_DEG: f32 = 89.0;

/// Vertikales Sichtfeld in Grad.
pub const FOV_Y_DEG: f32 = 70.0;

pub const Z_NEAR: f32 = 0.05;
pub const Z_FAR: f32 = 500.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlyCamera {
    pub position: Vec3,
    /// Gier in Grad.
    pub yaw: f32,
    /// Nickwinkel in Grad, auf `±MAX_PITCH_DEG` begrenzt.
    pub pitch: f32,
}

impl Default for FlyCamera {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 4.0, 0.0),
            yaw: 0.0,
            pitch: 0.0,
        }
    }
}

impl FlyCamera {
    pub fn new(position: Vec3, yaw: f32, pitch: f32) -> Self {
        Self {
            position,
            yaw,
            pitch: pitch.clamp(-MAX_PITCH_DEG, MAX_PITCH_DEG),
        }
    }

    /// Liest `x,y,z,yaw,pitch` (Meter und Grad), wie es `--cam` erwartet.
    pub fn parse(spec: &str) -> Result<Self, String> {
        let parts: Vec<&str> = spec.split(',').map(str::trim).collect();
        if parts.len() != 5 {
            return Err(format!(
                "--cam erwartet 5 Werte x,y,z,yaw,pitch, bekommen: {} ({spec})",
                parts.len()
            ));
        }
        let mut v = [0.0f32; 5];
        for (slot, part) in v.iter_mut().zip(&parts) {
            *slot = part
                .parse::<f32>()
                .map_err(|_| format!("--cam: '{part}' ist keine Zahl"))?;
            if !slot.is_finite() {
                return Err(format!("--cam: '{part}' ist nicht endlich"));
            }
        }
        Ok(Self::new(Vec3::new(v[0], v[1], v[2]), v[3], v[4]))
    }

    /// Blickrichtung (Einheitsvektor).
    pub fn forward(&self) -> Vec3 {
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        let (sp, cp) = self.pitch.to_radians().sin_cos();
        Vec3::new(-sy * cp, sp, -cy * cp)
    }

    /// Rechts, waagerecht (ohne Nickwinkel), damit Seitwärtslaufen die Höhe nicht ändert.
    pub fn right(&self) -> Vec3 {
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        Vec3::new(cy, 0.0, -sy)
    }

    pub fn view(&self) -> Mat4 {
        glam::camera::rh::view::look_to_mat4(self.position, self.forward(), Vec3::Y)
    }

    /// Projektion für wgpu (NDC wie DirectX: Tiefe 0 bis 1, Y nach oben).
    pub fn projection(aspect: f32) -> Mat4 {
        glam::camera::rh::proj::directx::perspective(FOV_Y_DEG.to_radians(), aspect, Z_NEAR, Z_FAR)
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        Self::projection(aspect) * self.view()
    }

    /// Mausbewegung in Pixeln. Rechts dreht nach rechts, oben schaut nach oben.
    pub fn apply_mouse(&mut self, dx: f32, dy: f32, deg_per_pixel: f32) {
        self.yaw = (self.yaw - dx * deg_per_pixel).rem_euclid(360.0);
        self.pitch = (self.pitch - dy * deg_per_pixel).clamp(-MAX_PITCH_DEG, MAX_PITCH_DEG);
    }

    /// Bewegung im Kamerarahmen: `local.x` rechts, `local.y` welt-oben, `local.z` vorwärts (Blickrichtung).
    /// `local` wird normiert, schräg ist also nicht schneller als gerade.
    pub fn fly(&mut self, local: Vec3, speed: f32, dt: f32) {
        let dir = self.right() * local.x + Vec3::Y * local.y + self.forward() * local.z;
        if let Some(n) = dir.try_normalize() {
            self.position += n * speed * dt;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-5
    }

    #[test]
    fn parse_reads_five_values() {
        let c = FlyCamera::parse("1, 2.5,-3,90,10").unwrap();
        assert_eq!(c.position, Vec3::new(1.0, 2.5, -3.0));
        assert_eq!(c.yaw, 90.0);
        assert_eq!(c.pitch, 10.0);
    }

    #[test]
    fn parse_rejects_bad_input() {
        assert!(FlyCamera::parse("1,2,3,4").is_err());
        assert!(FlyCamera::parse("1,2,3,4,x").is_err());
        assert!(FlyCamera::parse("1,2,3,4,NaN").is_err());
    }

    #[test]
    fn parse_clamps_pitch() {
        assert_eq!(FlyCamera::parse("0,0,0,0,120").unwrap().pitch, MAX_PITCH_DEG);
    }

    #[test]
    fn yaw_zero_looks_down_negative_z() {
        let c = FlyCamera::default();
        assert!(close(c.forward(), Vec3::NEG_Z));
        assert!(close(c.right(), Vec3::X));
    }

    #[test]
    fn positive_yaw_turns_left() {
        let c = FlyCamera::new(Vec3::ZERO, 90.0, 0.0);
        assert!(close(c.forward(), Vec3::NEG_X));
    }

    #[test]
    fn mouse_right_turns_right_and_pitch_is_clamped() {
        let mut c = FlyCamera::default();
        c.apply_mouse(100.0, 0.0, 0.9);
        assert!(close(c.forward(), Vec3::X));
        c.apply_mouse(0.0, -10_000.0, 0.1);
        assert_eq!(c.pitch, MAX_PITCH_DEG);
    }

    #[test]
    fn fly_moves_at_constant_speed() {
        let mut c = FlyCamera::default();
        c.fly(Vec3::new(1.0, 0.0, 1.0), 2.0, 0.5);
        assert!(((c.position - Vec3::new(0.0, 4.0, 0.0)).length() - 1.0).abs() < 1e-5);
        let mut c = FlyCamera::default();
        c.fly(Vec3::new(0.0, 0.0, 1.0), 4.0, 0.25);
        assert!(close(c.position, Vec3::new(0.0, 4.0, -1.0)));
    }

    #[test]
    fn view_proj_puts_point_ahead_in_center() {
        let c = FlyCamera::default();
        let clip = c.view_proj(16.0 / 9.0) * glam::Vec4::new(0.0, 4.0, -10.0, 1.0);
        let ndc = clip.truncate() / clip.w;
        assert!(ndc.x.abs() < 1e-5 && ndc.y.abs() < 1e-5);
        assert!(ndc.z > 0.0 && ndc.z < 1.0);
    }
}
