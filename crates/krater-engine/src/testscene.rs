//! Testszene für K-01: Boden im Schachbrettmuster und ein Gitter aus Würfeln mit wechselnder Höhe.
//!
//! Dient als Sichtprüfung für Renderer, Kamera und `--shot`, bis es Karten gibt.

use bytemuck::{Pod, Zeroable};
use glam::Vec3;

/// Eckpunkt mit flacher Normale (pro Fläche) und Farbe in linearem RGB.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
}

#[derive(Debug, Default, Clone)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl Mesh {
    /// Ein Viereck aus vier Ecken gegen den Uhrzeigersinn (von außen gesehen).
    fn push_quad(&mut self, corners: [Vec3; 4], normal: Vec3, color: [f32; 3]) {
        let base = self.vertices.len() as u32;
        for c in corners {
            self.vertices.push(Vertex {
                position: c.to_array(),
                normal: normal.to_array(),
                color,
            });
        }
        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// Achsparallele Box von `min` bis `max`, sechs Flächen mit eigenen Normalen.
    pub fn push_box(&mut self, min: Vec3, max: Vec3, color: [f32; 3]) {
        let (a, b) = (min, max);
        let p = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
        // +Y oben, -Y unten
        self.push_quad(
            [p(a.x, b.y, b.z), p(b.x, b.y, b.z), p(b.x, b.y, a.z), p(a.x, b.y, a.z)],
            Vec3::Y,
            color,
        );
        self.push_quad(
            [p(a.x, a.y, a.z), p(b.x, a.y, a.z), p(b.x, a.y, b.z), p(a.x, a.y, b.z)],
            Vec3::NEG_Y,
            color,
        );
        // +X, -X
        self.push_quad(
            [p(b.x, a.y, b.z), p(b.x, a.y, a.z), p(b.x, b.y, a.z), p(b.x, b.y, b.z)],
            Vec3::X,
            color,
        );
        self.push_quad(
            [p(a.x, a.y, a.z), p(a.x, a.y, b.z), p(a.x, b.y, b.z), p(a.x, b.y, a.z)],
            Vec3::NEG_X,
            color,
        );
        // +Z, -Z
        self.push_quad(
            [p(a.x, a.y, b.z), p(b.x, a.y, b.z), p(b.x, b.y, b.z), p(a.x, b.y, b.z)],
            Vec3::Z,
            color,
        );
        self.push_quad(
            [p(b.x, a.y, a.z), p(a.x, a.y, a.z), p(a.x, b.y, a.z), p(b.x, b.y, a.z)],
            Vec3::NEG_Z,
            color,
        );
    }
}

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
