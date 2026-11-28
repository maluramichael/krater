//! SDF-Chunk: 32³ Voxel mit quantisiertem Abstand (`i8`) und Material (`u8`).
//!
//! Vorzeichen: negativ heißt massiv, null und positiv heißt Luft. Der Abstand ist auf ein schmales Band
//! um die Oberfläche begrenzt (±127 Einheiten, knapp 8 Voxel oder 2 m). Chunks, in denen alle Voxel
//! denselben Wert haben (typisch: weit über oder unter der Oberfläche), speichern nur diesen einen Wert.

use crate::config::{CHUNK_VOXELS, VOXEL_SIZE};
use crate::material::{AIR, Material};

/// Kantenlänge in Voxeln als `usize`.
pub const N: usize = CHUNK_VOXELS as usize;
/// Voxel pro Chunk.
pub const VOLUME: usize = N * N * N;
/// Abstandseinheiten pro Voxelkante.
pub const DIST_UNITS_PER_VOXEL: f32 = 16.0;

/// Abstand in Metern auf `i8` (gerundet, auf ±127 begrenzt).
pub fn quantize(distance_m: f32) -> i8 {
    (distance_m / VOXEL_SIZE * DIST_UNITS_PER_VOXEL)
        .round()
        .clamp(-127.0, 127.0) as i8
}

/// `i8` zurück in Meter.
pub fn dequantize(q: i8) -> f32 {
    q as f32 / DIST_UNITS_PER_VOXEL * VOXEL_SIZE
}

/// Ein Voxel: quantisierter Abstand und Material.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Voxel {
    pub dist: i8,
    pub material: Material,
}

impl Voxel {
    pub const AIR: Voxel = Voxel {
        dist: 127,
        material: AIR,
    };

    pub fn solid(&self) -> bool {
        self.dist < 0
    }
}

/// Index im Chunk, x läuft am schnellsten.
#[inline]
pub fn index(x: usize, y: usize, z: usize) -> usize {
    debug_assert!(x < N && y < N && z < N);
    x + N * (y + N * z)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Chunk {
    Uniform(Voxel),
    Dense { dist: Box<[i8]>, material: Box<[u8]> },
}

impl Default for Chunk {
    fn default() -> Self {
        Chunk::Uniform(Voxel::AIR)
    }
}

impl Chunk {
    /// Baut einen Chunk aus einer Funktion über lokale Voxelkoordinaten und komprimiert ihn, wenn möglich.
    pub fn from_fn(mut f: impl FnMut(usize, usize, usize) -> Voxel) -> Self {
        let mut dist = vec![0i8; VOLUME].into_boxed_slice();
        let mut material = vec![0u8; VOLUME].into_boxed_slice();
        for z in 0..N {
            for y in 0..N {
                for x in 0..N {
                    let v = f(x, y, z);
                    let i = index(x, y, z);
                    dist[i] = v.dist;
                    material[i] = v.material;
                }
            }
        }
        let mut c = Chunk::Dense { dist, material };
        c.compress();
        c
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize, z: usize) -> Voxel {
        match self {
            Chunk::Uniform(v) => *v,
            Chunk::Dense { dist, material } => {
                let i = index(x, y, z);
                Voxel {
                    dist: dist[i],
                    material: material[i],
                }
            }
        }
    }

    /// Setzt ein Voxel. Ein einheitlicher Chunk wird dabei zu einem dichten.
    pub fn set(&mut self, x: usize, y: usize, z: usize, v: Voxel) {
        if let Chunk::Uniform(u) = *self {
            if u == v {
                return;
            }
            *self = Chunk::Dense {
                dist: vec![u.dist; VOLUME].into_boxed_slice(),
                material: vec![u.material; VOLUME].into_boxed_slice(),
            };
        }
        if let Chunk::Dense { dist, material } = self {
            let i = index(x, y, z);
            dist[i] = v.dist;
            material[i] = v.material;
        }
    }

    /// Fasst einen dichten Chunk zu einem Wert zusammen, wenn alle Voxel gleich sind. Verlustfrei.
    pub fn compress(&mut self) {
        if let Chunk::Dense { dist, material } = self {
            let (d0, m0) = (dist[0], material[0]);
            if dist.iter().all(|&d| d == d0) && material.iter().all(|&m| m == m0) {
                *self = Chunk::Uniform(Voxel { dist: d0, material: m0 });
            }
        }
    }

    pub fn is_uniform(&self) -> bool {
        matches!(self, Chunk::Uniform(_))
    }

    /// `Some(massiv?)` für einheitliche Chunks, sonst `None`.
    pub fn uniform_solid(&self) -> Option<bool> {
        match self {
            Chunk::Uniform(v) => Some(v.solid()),
            Chunk::Dense { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantize_roundtrip_and_clamp() {
        assert_eq!(quantize(0.0), 0);
        assert_eq!(quantize(VOXEL_SIZE), 16);
        assert_eq!(quantize(-VOXEL_SIZE * 0.5), -8);
        assert_eq!(quantize(100.0), 127);
        assert_eq!(quantize(-100.0), -127);
        assert!((dequantize(quantize(0.3)) - 0.3).abs() <= VOXEL_SIZE / DIST_UNITS_PER_VOXEL);
    }

    #[test]
    fn uniform_fill_is_compressed() {
        let c = Chunk::from_fn(|_, _, _| Voxel::AIR);
        assert_eq!(c, Chunk::Uniform(Voxel::AIR));
    }

    #[test]
    fn set_expands_and_compress_restores() {
        let mut c = Chunk::default();
        let rock = Voxel { dist: -10, material: 1 };
        c.set(3, 4, 5, rock);
        assert!(!c.is_uniform());
        assert_eq!(c.get(3, 4, 5), rock);
        assert_eq!(c.get(0, 0, 0), Voxel::AIR);
        c.set(3, 4, 5, Voxel::AIR);
        c.compress();
        assert_eq!(c, Chunk::Uniform(Voxel::AIR));
    }

    #[test]
    fn mixed_chunk_stays_dense() {
        let c = Chunk::from_fn(|_, y, _| Voxel {
            dist: quantize((y as f32 - 16.0) * VOXEL_SIZE),
            material: 1,
        });
        assert!(!c.is_uniform());
        assert_eq!(c.get(0, 15, 0).dist, -16);
        assert_eq!(c.uniform_solid(), None);
    }
}
