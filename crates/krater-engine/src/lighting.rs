//! Licht und Nebel einer Szene: Umgebungslicht, optional eine Sonne, bis zu 16 Punktlichter,
//! linearer Nebel. Ausgewertet pro Eckpunkt im Vertex-Shader (`shaders/scene.wgsl`).

use glam::Vec3;

/// Mehr Punktlichter nimmt der Shader nicht, weitere werden ignoriert.
pub const MAX_LIGHTS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointLight {
    pub position: Vec3,
    /// Lineares RGB, 1 = volle Stärke.
    pub color: Vec3,
    /// Reichweite in Metern, dort ist das Licht auf null abgefallen.
    pub radius: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Lighting {
    pub ambient: Vec3,
    /// Richtung zur Sonne (wird normiert). Sonnenfarbe null heißt keine Sonne.
    pub sun_direction: Vec3,
    pub sun_color: Vec3,
    pub lights: Vec<PointLight>,
    /// Nebelfarbe, zugleich Hintergrund.
    pub fog_color: Vec3,
    pub fog_start: f32,
    pub fog_end: f32,
}

impl Lighting {
    /// Draußen: Himmel, Sonne schräg von oben, weiter Nebel. Für die Testszenen.
    pub fn outdoor() -> Self {
        Self {
            ambient: Vec3::splat(0.33),
            sun_direction: Vec3::new(0.4, 1.0, 0.3),
            sun_color: Vec3::splat(0.75),
            lights: Vec::new(),
            fog_color: Vec3::new(0.32, 0.36, 0.42),
            fog_start: 35.0,
            fog_end: 120.0,
        }
    }

    /// Lichtstärke eines Punktlichts in Abstand `d`: weicher Abfall auf null bei `radius`.
    pub fn attenuation(d: f32, radius: f32) -> f32 {
        let x = (d / radius).clamp(0.0, 1.0);
        let f = 1.0 - x * x;
        f * f
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attenuation_falls_from_one_to_zero() {
        assert_eq!(Lighting::attenuation(0.0, 5.0), 1.0);
        assert_eq!(Lighting::attenuation(5.0, 5.0), 0.0);
        assert_eq!(Lighting::attenuation(9.0, 5.0), 0.0);
        let mut last = 1.0;
        for i in 1..50 {
            let a = Lighting::attenuation(i as f32 * 0.1, 5.0);
            assert!(a < last);
            last = a;
        }
    }
}
