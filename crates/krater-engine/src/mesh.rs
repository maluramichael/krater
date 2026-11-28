//! Mesh-Typen für den Renderer: Eckpunkte mit flacher Normale, Farbe und Material, Indexliste.

use bytemuck::{Pod, Zeroable};
use glam::{IVec3, Vec3};

/// Eckpunkt mit flacher Normale (pro Fläche), Farbe in linearem RGB, Material-ID
/// (siehe `material`, 0 für Objekte ohne Material wie die Testszene, dann gilt die Farbe)
/// und Umgebungsverdeckung `ao` (1 frei, kleiner in Ecken und Spalten).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
    pub material: u32,
    pub ao: f32,
}

#[derive(Debug, Default, Clone)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl Mesh {
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Hängt `other` an.
    pub fn append(&mut self, other: &Mesh) {
        let base = self.vertices.len() as u32;
        self.vertices.extend_from_slice(&other.vertices);
        self.indices.extend(other.indices.iter().map(|i| i + base));
    }

    /// Dreieck mit eigener, flacher Normale aus der Wicklung (gegen den Uhrzeigersinn = Vorderseite).
    /// Entartete Dreiecke (Fläche 0) bekommen `fallback` als Normale.
    pub fn push_flat_triangle(&mut self, p: [Vec3; 3], ao: [f32; 3], fallback: Vec3, color: [f32; 3], material: u32) {
        let normal = (p[1] - p[0]).cross(p[2] - p[0]).try_normalize().unwrap_or(fallback);
        let base = self.vertices.len() as u32;
        for (c, ao) in p.into_iter().zip(ao) {
            self.vertices.push(Vertex {
                position: c.to_array(),
                normal: normal.to_array(),
                color,
                material,
                ao,
            });
        }
        self.indices.extend_from_slice(&[base, base + 1, base + 2]);
    }

    /// Ein Viereck aus vier Ecken gegen den Uhrzeigersinn (von außen gesehen).
    pub fn push_quad(&mut self, corners: [Vec3; 4], normal: Vec3, color: [f32; 3]) {
        let base = self.vertices.len() as u32;
        for c in corners {
            self.vertices.push(Vertex {
                position: c.to_array(),
                normal: normal.to_array(),
                color,
                material: 0,
                ao: 1.0,
            });
        }
        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// Gedrehte Box: Mittelpunkt, halbe Kantenlängen und die drei Achsen (orthonormal, rechtshändig).
    /// Für Viewmodels, Projektile und Funken.
    pub fn push_oriented_box(&mut self, center: Vec3, half: Vec3, axes: [Vec3; 3], color: [f32; 3]) {
        let [ax, ay, az] = [axes[0] * half.x, axes[1] * half.y, axes[2] * half.z];
        let c = |sx: f32, sy: f32, sz: f32| center + ax * sx + ay * sy + az * sz;
        for (n, corners) in [
            (
                axes[1],
                [c(-1., 1., 1.), c(1., 1., 1.), c(1., 1., -1.), c(-1., 1., -1.)],
            ),
            (
                -axes[1],
                [c(-1., -1., -1.), c(1., -1., -1.), c(1., -1., 1.), c(-1., -1., 1.)],
            ),
            (
                axes[0],
                [c(1., -1., 1.), c(1., -1., -1.), c(1., 1., -1.), c(1., 1., 1.)],
            ),
            (
                -axes[0],
                [c(-1., -1., -1.), c(-1., -1., 1.), c(-1., 1., 1.), c(-1., 1., -1.)],
            ),
            (
                axes[2],
                [c(-1., -1., 1.), c(1., -1., 1.), c(1., 1., 1.), c(-1., 1., 1.)],
            ),
            (
                -axes[2],
                [c(1., -1., -1.), c(-1., -1., -1.), c(-1., 1., -1.), c(1., 1., -1.)],
            ),
        ] {
            self.push_quad(corners, n, color);
        }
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

/// Ein Mesh pro Chunk (oder eines für die ganze Testszene unter `IVec3::ZERO`). Der Renderer lädt jedes einzeln hoch.
pub type ChunkMeshes = Vec<(IVec3, Mesh)>;
