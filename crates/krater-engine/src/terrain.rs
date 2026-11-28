//! Testwelt für K-02: Ebene mit Hügeln aus Rauschen, 96 x 32 x 96 m (12 x 4 x 12 Chunks) um den Ursprung.
//!
//! Schichten: oben Erde (stellenweise liegt Fels frei), darunter Fels, am Boden Grundgestein.

use crate::camera::FlyCamera;
use crate::material::{ERDE, FELS, GRUNDGESTEIN, Material};
use crate::noise::fbm2;
use crate::world::World;
use glam::{IVec3, Vec3};

pub const CHUNKS_MIN: IVec3 = IVec3::new(-6, 0, -6);
pub const CHUNKS_MAX: IVec3 = IVec3::new(6, 4, 6);

const BASE_HEIGHT_M: f32 = 10.0;
const HILL_AMPLITUDE_M: f32 = 8.0;
const HILL_SCALE_M: f32 = 22.0;
const SEED: u32 = 0x6b72_6174;
const EARTH_DEPTH_M: f32 = 1.5;
const BEDROCK_TOP_M: f32 = 1.0;

/// Geländehöhe in Metern an (x, z).
pub fn height(x: f32, z: f32) -> f32 {
    BASE_HEIGHT_M + HILL_AMPLITUDE_M * fbm2(x / HILL_SCALE_M, z / HILL_SCALE_M, 4, SEED)
}

/// SDF des Geländes: Höhendifferenz als Abstandsnäherung (für flache Hänge genau genug), dazu das Material.
pub fn sdf(p: Vec3) -> (f32, Material) {
    let h = height(p.x, p.z);
    let d = p.y - h;
    let m = if p.y < BEDROCK_TOP_M {
        GRUNDGESTEIN
    } else if d > -EARTH_DEPTH_M && !rock_exposed(p.x, p.z) {
        ERDE
    } else {
        FELS
    };
    (d, m)
}

/// Flecken, an denen der Fels ohne Erdschicht an die Oberfläche tritt.
pub fn rock_exposed(x: f32, z: f32) -> bool {
    fbm2(x / 9.0, z / 9.0, 2, SEED ^ 0xf00d) > 0.35
}

pub fn build() -> World {
    let mut w = World::new();
    w.fill_sdf(CHUNKS_MIN, CHUNKS_MAX, sdf);
    w
}

/// Startkamera: am Südrand über dem Gelände, Blick nach Norden leicht nach unten.
pub fn start_camera() -> FlyCamera {
    FlyCamera::new(Vec3::new(0.0, height(0.0, 40.0) + 8.0, 40.0), 0.0, -15.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn height_stays_inside_world() {
        for i in -48..48 {
            for j in -48..48 {
                let h = height(i as f32, j as f32 * 1.3);
                assert!(h > BEDROCK_TOP_M + 1.0 && h < 32.0 - 2.0, "h={h}");
            }
        }
    }

    #[test]
    fn layers_from_top_to_bottom() {
        let (x, z) = (0..200)
            .map(|i| (i as f32 * 1.7, 4.0))
            .find(|&(x, z)| !rock_exposed(x, z))
            .unwrap();
        let h = height(x, z);
        assert!(sdf(Vec3::new(x, h + 1.0, z)).0 > 0.0);
        assert_eq!(sdf(Vec3::new(x, h - 0.5, z)).1, ERDE);
        let (x, z) = (0..400)
            .map(|i| (i as f32 * 1.3, 9.0))
            .find(|&(x, z)| rock_exposed(x, z))
            .unwrap();
        assert_eq!(sdf(Vec3::new(x, height(x, z) - 0.5, z)).1, FELS);
        let (x, z) = (3.0, 4.0);
        let h = height(x, z);
        assert_eq!(sdf(Vec3::new(3.0, h - 3.0, 4.0)).1, FELS);
        assert_eq!(sdf(Vec3::new(3.0, 0.5, 4.0)).1, GRUNDGESTEIN);
    }
}
