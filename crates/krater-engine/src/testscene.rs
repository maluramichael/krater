//! Testszene für K-01: Boden im Schachbrettmuster und ein Gitter aus Würfeln mit wechselnder Höhe.
//!
//! Dient als Sichtprüfung für Renderer, Kamera und `--shot`, bis es Karten gibt.

use crate::mesh::Mesh;
use glam::Vec3;

/// Würfel pro Kante des Gitters.
pub const GRID_CELLS: i32 = 16;
/// Abstand der Würfelmitten in Metern.
pub const GRID_SPACING: f32 = 4.0;
/// Kantenlänge eines Würfels in Metern (Grundfläche).
pub const CUBE_SIZE: f32 = 1.5;

const PALETTE: [[f32; 3]; 4] = [
    [0.60, 0.22, 0.12], // Rostrot
    [0.20, 0.38, 0.55], // Stahlblau
    [0.55, 0.48, 0.20], // Ocker
    [0.30, 0.45, 0.22], // Moosgrün
];

/// Deterministische Höhe 1 bis 4 m aus der Gitterzelle.
fn cube_height(i: i32, j: i32) -> f32 {
    let h = (i.wrapping_mul(73_856_093) ^ j.wrapping_mul(19_349_663)) as u32;
    1.0 + (h % 4) as f32
}

/// Baut die Testszene: Bodenplatte (Schachbrett, 4 m Felder) und `GRID_CELLS²` Würfel um den Ursprung.
/// Die Zelle unter dem Ursprung bleibt frei, damit die Standardkamera nicht in einem Würfel steht.
pub fn build() -> Mesh {
    let mut mesh = Mesh::default();
    let half = GRID_CELLS as f32 * GRID_SPACING * 0.5;
    let floor_a = [0.18, 0.18, 0.20];
    let floor_b = [0.26, 0.26, 0.28];
    for i in 0..GRID_CELLS {
        for j in 0..GRID_CELLS {
            let x0 = -half + i as f32 * GRID_SPACING;
            let z0 = -half + j as f32 * GRID_SPACING;
            let color = if (i + j) % 2 == 0 { floor_a } else { floor_b };
            mesh.push_quad(
                [
                    Vec3::new(x0, 0.0, z0 + GRID_SPACING),
                    Vec3::new(x0 + GRID_SPACING, 0.0, z0 + GRID_SPACING),
                    Vec3::new(x0 + GRID_SPACING, 0.0, z0),
                    Vec3::new(x0, 0.0, z0),
                ],
                Vec3::Y,
                color,
            );

            let cx = x0 + GRID_SPACING * 0.5;
            let cz = z0 + GRID_SPACING * 0.5;
            if cx.abs() < GRID_SPACING && cz.abs() < GRID_SPACING {
                continue;
            }
            let s = CUBE_SIZE * 0.5;
            let color = PALETTE[((i * 3 + j) % PALETTE.len() as i32) as usize];
            mesh.push_box(
                Vec3::new(cx - s, 0.0, cz - s),
                Vec3::new(cx + s, cube_height(i, j), cz + s),
                color,
            );
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_has_six_outward_faces() {
        let mut m = Mesh::default();
        m.push_box(Vec3::ZERO, Vec3::ONE, [1.0; 3]);
        assert_eq!(m.vertices.len(), 24);
        assert_eq!(m.indices.len(), 36);
        let center = Vec3::splat(0.5);
        for tri in m.indices.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|k| Vec3::from(m.vertices[tri[k] as usize].position));
            let n = (b - a).cross(c - a).normalize();
            let stored = Vec3::from(m.vertices[tri[0] as usize].normal);
            assert!((n - stored).length() < 1e-5, "Wicklung passt nicht zur Normale");
            assert!(n.dot(a - center) > 0.0, "Normale zeigt nach innen");
        }
    }

    #[test]
    fn oriented_box_matches_axis_box_and_rotates_cleanly() {
        let mut a = Mesh::default();
        a.push_box(Vec3::ZERO, Vec3::new(2.0, 4.0, 6.0), [1.0; 3]);
        let mut b = Mesh::default();
        b.push_oriented_box(
            Vec3::new(1.0, 2.0, 3.0),
            Vec3::new(1.0, 2.0, 3.0),
            [Vec3::X, Vec3::Y, Vec3::Z],
            [1.0; 3],
        );
        assert_eq!(a.vertices, b.vertices);
        // Gedreht (rechtshändige Achsen): Wicklung passt weiter zur Normale, Normalen zeigen nach außen.
        let q = glam::Quat::from_euler(glam::EulerRot::YXZ, 0.7, -0.3, 0.2);
        let mut c = Mesh::default();
        let center = Vec3::new(5.0, 1.0, -2.0);
        c.push_oriented_box(
            center,
            Vec3::new(0.5, 0.2, 0.8),
            [q * Vec3::X, q * Vec3::Y, q * Vec3::Z],
            [1.0; 3],
        );
        for tri in c.indices.chunks(3) {
            let [p0, p1, p2] = [0, 1, 2].map(|k| Vec3::from(c.vertices[tri[k] as usize].position));
            let n = (p1 - p0).cross(p2 - p0).normalize();
            assert!((n - Vec3::from(c.vertices[tri[0] as usize].normal)).length() < 1e-4);
            assert!(n.dot(p0 - center) > 0.0);
        }
    }

    #[test]
    fn floor_faces_up() {
        let m = build();
        for tri in m.indices.chunks(3).take(2) {
            let [a, b, c] = [0, 1, 2].map(|k| Vec3::from(m.vertices[tri[k] as usize].position));
            assert!((b - a).cross(c - a).normalize().y > 0.99);
        }
    }

    #[test]
    fn grid_counts_and_free_center() {
        let m = build();
        let cells = (GRID_CELLS * GRID_CELLS) as usize;
        let cubes = cells - 4;
        assert_eq!(m.vertices.len(), cells * 4 + cubes * 24);
        assert_eq!(m.indices.len(), cells * 6 + cubes * 36);
        assert!(m.indices.iter().all(|&i| (i as usize) < m.vertices.len()));
        // Über dem Ursprung liegt bis 4 m Höhe nichts außer dem Boden.
        let blocked = m.vertices.iter().any(|v| {
            let p = Vec3::from(v.position);
            p.y > 0.0 && p.x.abs() < 1.0 && p.z.abs() < 1.0
        });
        assert!(!blocked);
    }

    #[test]
    fn cube_heights_vary_between_one_and_four() {
        let hs: Vec<f32> = (0..8).map(|i| cube_height(i, 3)).collect();
        assert!(hs.iter().all(|h| (1.0..=4.0).contains(h)));
        assert!(hs.iter().any(|&h| h != hs[0]));
    }
}
