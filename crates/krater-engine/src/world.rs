//! Welt aus SDF-Chunks, adressiert über ganzzahlige Voxelkoordinaten.
//!
//! Voxel `v` liegt bei `v * VOXEL_SIZE` Metern. Chunk `c` umfasst die Voxel `c * 32` bis `c * 32 + 31`.
//! Chunks, die es nicht gibt, gelten als Luft.

use crate::chunk::{Chunk, N, Voxel, quantize};
use crate::config::{CHUNK_VOXELS, VOXEL_SIZE};
use crate::material::Material;
use glam::{IVec3, Vec3};
use std::collections::HashMap;

static AIR_CHUNK: Chunk = Chunk::Uniform(Voxel::AIR);

/// Chunk-Koordinate und lokaler Index eines Voxels.
pub fn split(v: IVec3) -> (IVec3, [usize; 3]) {
    let n = CHUNK_VOXELS as i32;
    let c = IVec3::new(v.x.div_euclid(n), v.y.div_euclid(n), v.z.div_euclid(n));
    let l = v - c * n;
    (c, [l.x as usize, l.y as usize, l.z as usize])
}

/// Weltposition (Meter) eines Voxels.
pub fn voxel_position(v: IVec3) -> Vec3 {
    v.as_vec3() * VOXEL_SIZE
}

#[derive(Debug, Default, Clone)]
pub struct World {
    pub(crate) chunks: HashMap<IVec3, Chunk>,
}

impl World {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn chunk(&self, c: IVec3) -> &Chunk {
        self.chunks.get(&c).unwrap_or(&AIR_CHUNK)
    }

    pub fn insert_chunk(&mut self, c: IVec3, chunk: Chunk) {
        self.chunks.insert(c, chunk);
    }

    /// Alle gespeicherten Chunk-Koordinaten.
    pub fn chunk_keys(&self) -> impl Iterator<Item = IVec3> + '_ {
        self.chunks.keys().copied()
    }

    pub fn contains(&self, c: IVec3) -> bool {
        self.chunks.contains_key(&c)
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    /// FNV-1a über alle Chunks in fester Reihenfolge, für Determinismus-Tests.
    pub fn content_hash(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut eat = |bytes: &[u8]| {
            for &b in bytes {
                h ^= b as u64;
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        let mut keys: Vec<IVec3> = self.chunks.keys().copied().collect();
        keys.sort_by_key(|k| (k.z, k.y, k.x));
        for k in keys {
            for c in k.to_array() {
                eat(&c.to_le_bytes());
            }
            match &self.chunks[&k] {
                Chunk::Uniform(v) => eat(&[0, v.dist as u8, v.material]),
                Chunk::Dense { dist, material } => {
                    eat(&[1]);
                    eat(bytemuck::cast_slice(dist));
                    eat(material);
                }
            }
        }
        h
    }

    pub fn get(&self, v: IVec3) -> Voxel {
        let (c, [x, y, z]) = split(v);
        self.chunk(c).get(x, y, z)
    }

    pub fn set(&mut self, v: IVec3, voxel: Voxel) {
        let (c, [x, y, z]) = split(v);
        self.chunks.entry(c).or_default().set(x, y, z, voxel);
    }

    /// Füllt die Chunks `min..max` (exklusiv) aus einer SDF über Weltpositionen in Metern.
    /// `sdf` liefert Abstand (negativ = massiv) und Material für massive Punkte.
    pub fn fill_sdf(&mut self, min: IVec3, max: IVec3, sdf: impl Fn(Vec3) -> (f32, Material)) {
        let n = CHUNK_VOXELS as i32;
        for cz in min.z..max.z {
            for cy in min.y..max.y {
                for cx in min.x..max.x {
                    let c = IVec3::new(cx, cy, cz);
                    let origin = c * n;
                    let chunk = Chunk::from_fn(|x, y, z| {
                        let p = voxel_position(origin + IVec3::new(x as i32, y as i32, z as i32));
                        let (d, m) = sdf(p);
                        let dist = quantize(d);
                        Voxel {
                            dist,
                            material: if dist < 0 { m } else { crate::material::AIR },
                        }
                    });
                    self.chunks.insert(c, chunk);
                }
            }
        }
    }
}

/// Abtaster mit Merker für den zuletzt benutzten Chunk: trilinearer Abstand in Metern zwischen den
/// Voxeln, dazu der Gradient. Für Umgebungsverdeckung und später Kollision.
pub struct Sampler<'a> {
    world: &'a World,
    key: IVec3,
    chunk: &'a Chunk,
}

impl<'a> Sampler<'a> {
    pub fn new(world: &'a World) -> Self {
        Self {
            world,
            key: IVec3::ZERO,
            chunk: world.chunk(IVec3::ZERO),
        }
    }

    /// Abstand (Meter) eines einzelnen Voxels.
    pub fn voxel(&mut self, v: IVec3) -> f32 {
        self.voxel_dist(v)
    }

    fn voxel_dist(&mut self, v: IVec3) -> f32 {
        let (c, [x, y, z]) = split(v);
        if c != self.key {
            self.key = c;
            self.chunk = self.world.chunk(c);
        }
        crate::chunk::dequantize(self.chunk.get(x, y, z).dist)
    }

    /// Abstand am Weltpunkt `p` (Meter), trilinear aus den acht umliegenden Voxeln.
    pub fn sample(&mut self, p: Vec3) -> f32 {
        let g = p / VOXEL_SIZE;
        let base = g.floor();
        let t = g - base;
        let b = base.as_ivec3();
        let mut acc = 0.0;
        for i in 0..8 {
            let o = IVec3::new(i & 1, (i >> 1) & 1, (i >> 2) & 1);
            let w = (if o.x == 1 { t.x } else { 1.0 - t.x })
                * (if o.y == 1 { t.y } else { 1.0 - t.y })
                * (if o.z == 1 { t.z } else { 1.0 - t.z });
            if w > 0.0 {
                acc += w * self.voxel_dist(b + o);
            }
        }
        acc
    }

    /// Gradient (zeigt von massiv nach Luft), zentrale Differenzen über eine Voxelbreite.
    pub fn gradient(&mut self, p: Vec3) -> Vec3 {
        self.gradient_step(p, VOXEL_SIZE)
    }

    /// Gradient mit Schrittweite `h`. Klein (wenige Zentimeter) ergibt den örtlichen Gradienten des
    /// trilinearen Felds, groß glättet über benachbarte Flächen.
    pub fn gradient_step(&mut self, p: Vec3, h: f32) -> Vec3 {
        Vec3::new(
            self.sample(p + Vec3::X * h) - self.sample(p - Vec3::X * h),
            self.sample(p + Vec3::Y * h) - self.sample(p - Vec3::Y * h),
            self.sample(p + Vec3::Z * h) - self.sample(p - Vec3::Z * h),
        ) / (2.0 * h)
    }
}

/// Lokale Kopie eines Chunks plus Rand: Voxel `-1..=32` je Achse (34³), für das Meshing.
pub struct Neighborhood {
    pub dist: Vec<i8>,
    pub material: Vec<u8>,
}

/// Kantenlänge der Nachbarschaft in Voxeln.
pub const HOOD: usize = N + 2;

impl Neighborhood {
    #[inline]
    pub fn index(x: usize, y: usize, z: usize) -> usize {
        x + HOOD * (y + HOOD * z)
    }

    /// Liest Chunk `c` und den einen Voxel breiten Rand aus den 26 Nachbarn.
    pub fn gather(world: &World, c: IVec3) -> Self {
        let mut chunks: [&Chunk; 27] = [&AIR_CHUNK; 27];
        for (i, slot) in chunks.iter_mut().enumerate() {
            let o = IVec3::new(i as i32 % 3, (i as i32 / 3) % 3, i as i32 / 9) - IVec3::ONE;
            *slot = world.chunk(c + o);
        }
        // Lokale Koordinate s in 0..34 entspricht Voxel s-1: Chunk-Versatz und Index im Nachbarn.
        let part = |s: usize| -> (usize, usize) {
            match s {
                0 => (0, N - 1),
                s if s <= N => (1, s - 1),
                _ => (2, 0),
            }
        };
        let mut dist = vec![0i8; HOOD * HOOD * HOOD];
        let mut material = vec![0u8; HOOD * HOOD * HOOD];
        for z in 0..HOOD {
            let (oz, lz) = part(z);
            for y in 0..HOOD {
                let (oy, ly) = part(y);
                for x in 0..HOOD {
                    let (ox, lx) = part(x);
                    let v = chunks[ox + 3 * (oy + 3 * oz)].get(lx, ly, lz);
                    let i = Self::index(x, y, z);
                    dist[i] = v.dist;
                    material[i] = v.material;
                }
            }
        }
        Self { dist, material }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_handles_negative_coordinates() {
        assert_eq!(split(IVec3::new(0, 31, 32)), (IVec3::new(0, 0, 1), [0, 31, 0]));
        assert_eq!(split(IVec3::new(-1, -32, -33)), (IVec3::new(-1, -1, -2), [31, 0, 31]));
    }

    #[test]
    fn missing_chunks_are_air_and_set_get_roundtrip() {
        let mut w = World::new();
        let v = IVec3::new(-5, 40, 70);
        assert_eq!(w.get(v), Voxel::AIR);
        let rock = Voxel { dist: -20, material: 1 };
        w.set(v, rock);
        assert_eq!(w.get(v), rock);
        assert_eq!(w.get(v + IVec3::X), Voxel::AIR);
        assert_eq!(w.chunk_count(), 1);
    }

    #[test]
    fn fill_sdf_compresses_far_chunks() {
        let mut w = World::new();
        // Ebene bei y = 4 m: Chunk y=0 (0..8 m) schneidet sie, y=1 (8..16 m) ist reine Luft, y=-1 rein massiv.
        w.fill_sdf(IVec3::new(0, -1, 0), IVec3::new(1, 2, 1), |p| (p.y - 4.0, 1));
        assert!(!w.chunk(IVec3::ZERO).is_uniform());
        assert_eq!(w.chunk(IVec3::new(0, 1, 0)).uniform_solid(), Some(false));
        assert_eq!(w.chunk(IVec3::new(0, -1, 0)).uniform_solid(), Some(true));
        assert!(w.get(IVec3::new(0, 15, 0)).solid());
        assert!(!w.get(IVec3::new(0, 16, 0)).solid());
    }

    #[test]
    fn sampler_interpolates_a_plane() {
        let mut w = World::new();
        w.fill_sdf(IVec3::new(0, -1, 0), IVec3::new(1, 2, 1), |p| (p.y - 4.0, 1));
        let mut s = Sampler::new(&w);
        assert!((s.sample(Vec3::new(3.1, 4.6, 2.2)) - 0.6).abs() < 0.02);
        assert!((s.sample(Vec3::new(3.1, 3.3, 2.2)) + 0.7).abs() < 0.02);
        let g = s.gradient(Vec3::new(3.0, 4.0, 3.0));
        assert!((g - Vec3::Y).length() < 0.02, "{g}");
    }

    #[test]
    fn neighborhood_reads_border_from_neighbors() {
        let mut w = World::new();
        let mark = |d: i8| Voxel { dist: d, material: 2 };
        w.set(IVec3::new(-1, 0, 0), mark(-1));
        w.set(IVec3::new(32, 31, 32), mark(-2));
        w.set(IVec3::new(5, 6, 7), mark(-3));
        let h = Neighborhood::gather(&w, IVec3::ZERO);
        assert_eq!(h.dist[Neighborhood::index(0, 1, 1)], -1);
        assert_eq!(h.dist[Neighborhood::index(33, 32, 33)], -2);
        assert_eq!(h.dist[Neighborhood::index(6, 7, 8)], -3);
        assert_eq!(h.dist[Neighborhood::index(1, 1, 1)], 127);
    }
}
