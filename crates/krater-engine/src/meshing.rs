//! Surface Nets pro Chunk: ein Eckpunkt pro Zelle mit Vorzeichenwechsel, ein Viereck pro gekreuzter Kante.
//!
//! Nahtlos über Chunkgrenzen: Jede Voxelkante gehört genau einem Chunk (der ihres Startvoxels),
//! die Zellen am unteren Rand (Index -1) werden aus den Nachbarn gelesen und dort bitgleich berechnet.
//! Flache Normalen: jedes Dreieck bekommt eigene Eckpunkte. Material pro Eckpunkt kommt vom massiven
//! Voxel der Kante, die das Viereck erzeugt hat.

use crate::chunk::N;
use crate::config::{CHUNK_VOXELS, VOXEL_SIZE};
use crate::material;
use crate::mesh::{ChunkMeshes, Mesh};
use crate::world::{HOOD, Neighborhood, Sampler, World};
use glam::{IVec3, Vec3};
use rayon::prelude::*;

/// Zellen je Achse in der Nachbarschaft: Zelle i hat ihre untere Ecke bei Nachbarschafts-Voxel i.
const CELLS: usize = HOOD - 1;

const CORNERS: [[usize; 3]; 8] = [
    [0, 0, 0],
    [1, 0, 0],
    [0, 1, 0],
    [1, 1, 0],
    [0, 0, 1],
    [1, 0, 1],
    [0, 1, 1],
    [1, 1, 1],
];

/// Die zwölf Zellkanten als Eckenpaare (Indizes in `CORNERS`).
const EDGES: [[usize; 2]; 12] = [
    [0, 1],
    [2, 3],
    [4, 5],
    [6, 7],
    [0, 2],
    [1, 3],
    [4, 6],
    [5, 7],
    [0, 4],
    [1, 5],
    [2, 6],
    [3, 7],
];

/// Umgebungsverdeckung am Oberflächenpunkt `p` aus dem SDF: entlang der Gradientenrichtung in fünf
/// Schritten abtasten. Liegt dort Fels näher als die Schrittweite, ist der Punkt verdeckt.
/// 1 bedeutet frei, kleinere Werte dunkler (Ecken, Spalten, Tunnel).
pub fn ambient_occlusion(s: &mut Sampler, p: Vec3) -> f32 {
    let n = s.gradient(p).try_normalize().unwrap_or(Vec3::Y);
    let mut occ = 0.0;
    let mut weight = 1.0;
    for i in 1..=5 {
        let h = i as f32 * 0.25;
        occ += weight * (h - s.sample(p + n * h)).max(0.0) / h;
        weight *= 0.7;
    }
    (1.0 - occ * 0.45).clamp(0.15, 1.0)
}

fn axis(a: usize) -> [usize; 3] {
    let mut e = [0; 3];
    e[a] = 1;
    e
}

/// Erzeugt das Mesh von Chunk `c`. Leer, wenn der Chunk und seine Nachbarn in +x, +y, +z
/// einheitlich und gleichen Vorzeichens sind (dann kreuzt keine eigene Kante die Oberfläche).
pub fn mesh_chunk(world: &World, c: IVec3) -> Mesh {
    if let Some(solid) = world.chunk(c).uniform_solid()
        && [IVec3::X, IVec3::Y, IVec3::Z]
            .iter()
            .all(|&o| world.chunk(c + o).uniform_solid() == Some(solid))
    {
        return Mesh::default();
    }

    let hood = Neighborhood::gather(world, c);
    let d = |x: usize, y: usize, z: usize| hood.dist[Neighborhood::index(x, y, z)];

    // Eckpunkte der Zellen, in Weltvoxeln. Zelle i liegt bei Weltvoxel origin + i - 1.
    let origin = c * CHUNK_VOXELS as i32 - IVec3::ONE;
    let mut cell_vertex = vec![Vec3::NAN; CELLS * CELLS * CELLS];
    let mut cell_ao = vec![1.0f32; CELLS * CELLS * CELLS];
    let mut sampler = Sampler::new(world);
    let cell_index = |x: usize, y: usize, z: usize| x + CELLS * (y + CELLS * z);
    for z in 0..CELLS {
        for y in 0..CELLS {
            for x in 0..CELLS {
                let vals = CORNERS.map(|[cx, cy, cz]| d(x + cx, y + cy, z + cz) as f32);
                let inside = vals.iter().filter(|&&v| v < 0.0).count();
                if inside == 0 || inside == 8 {
                    continue;
                }
                let mut sum = Vec3::ZERO;
                let mut count = 0.0;
                for [a, b] in EDGES {
                    let (va, vb) = (vals[a], vals[b]);
                    if (va < 0.0) != (vb < 0.0) {
                        let t = va / (va - vb);
                        let pa = Vec3::from(CORNERS[a].map(|k| k as f32));
                        let pb = Vec3::from(CORNERS[b].map(|k| k as f32));
                        sum += pa + (pb - pa) * t;
                        count += 1.0;
                    }
                }
                let base = (origin + IVec3::new(x as i32, y as i32, z as i32)).as_vec3();
                let p = (base + sum / count) * VOXEL_SIZE;
                cell_vertex[cell_index(x, y, z)] = p;
                cell_ao[cell_index(x, y, z)] = ambient_occlusion(&mut sampler, p);
            }
        }
    }

    let mut mesh = Mesh::default();
    // Eigene Kanten: Startvoxel lokal 0..32, in der Nachbarschaft also 1..=32.
    for z in 1..=N {
        for y in 1..=N {
            for x in 1..=N {
                let s0 = d(x, y, z);
                for a in 0..3 {
                    let e = axis(a);
                    let (x1, y1, z1) = (x + e[0], y + e[1], z + e[2]);
                    let s1 = d(x1, y1, z1);
                    let solid0 = s0 < 0;
                    if solid0 == (s1 < 0) {
                        continue;
                    }
                    let (b, cc) = ((a + 1) % 3, (a + 2) % 3);
                    let (eb, ec) = (axis(b), axis(cc));
                    let q = [x, y, z];
                    let sub = |p: [usize; 3], o: [usize; 3]| [p[0] - o[0], p[1] - o[1], p[2] - o[2]];
                    // Vier Zellen um die Kante, gegen den Uhrzeigersinn um +a.
                    let cells = [sub(sub(q, eb), ec), sub(q, ec), q, sub(q, eb)].map(|[i, j, k]| cell_index(i, j, k));
                    let normal_axis = Vec3::from(e.map(|k| k as f32));
                    let (cells, normal, mat) = if solid0 {
                        (cells, normal_axis, hood.material[Neighborhood::index(x, y, z)])
                    } else {
                        (
                            [cells[0], cells[3], cells[2], cells[1]],
                            -normal_axis,
                            hood.material[Neighborhood::index(x1, y1, z1)],
                        )
                    };
                    let quad = cells.map(|i| cell_vertex[i]);
                    let ao = cells.map(|i| cell_ao[i]);
                    let color = material::base_color(mat);
                    let mat = material::id(mat) as u32;
                    mesh.push_flat_triangle([quad[0], quad[1], quad[2]], [ao[0], ao[1], ao[2]], normal, color, mat);
                    mesh.push_flat_triangle([quad[0], quad[2], quad[3]], [ao[0], ao[2], ao[3]], normal, color, mat);
                }
            }
        }
    }
    mesh
}

/// Statistik über das Meshen einer ganzen Welt.
#[derive(Debug, Clone, Copy, Default)]
pub struct MeshStats {
    /// Untersuchte Chunks, inklusive der ungespeicherten Rand-Nachbarn.
    pub chunks: usize,
    /// Gespeicherte Chunks, die nur einen Wert halten.
    pub uniform_chunks: usize,
    pub meshed_chunks: usize,
    pub triangles: usize,
    pub total: std::time::Duration,
    /// Mittlere Zeit pro Chunk mit Mesh, gemessen im jeweiligen Thread (Summe durch Anzahl).
    /// `total` ist die Wandzeit über alle Threads.
    pub per_meshed_chunk: std::time::Duration,
}

/// Mesht alle gespeicherten Chunks und die fehlenden (Luft-)Nachbarn in -x, -y, -z, denen die
/// Randkanten der Welt gehören. Leere Meshes werden ausgelassen.
pub fn mesh_world(world: &World) -> (ChunkMeshes, MeshStats) {
    let mut keys: Vec<IVec3> = world
        .chunk_keys()
        .flat_map(|k| [k, k - IVec3::X, k - IVec3::Y, k - IVec3::Z])
        .collect();
    keys.sort_by_key(|k| (k.z, k.y, k.x));
    keys.dedup();
    let mut out = Vec::new();
    let mut stats = MeshStats {
        chunks: keys.len(),
        uniform_chunks: keys
            .iter()
            .filter(|&&c| world.contains(c) && world.chunk(c).is_uniform())
            .count(),
        ..Default::default()
    };
    let start = std::time::Instant::now();
    // Parallel pro Chunk; die Reihenfolge des Ergebnisses folgt `keys`, ist also stabil.
    let results: Vec<(IVec3, Mesh, std::time::Duration)> = keys
        .par_iter()
        .map(|&c| {
            let t = std::time::Instant::now();
            let mesh = mesh_chunk(world, c);
            (c, mesh, t.elapsed())
        })
        .collect();
    stats.total = start.elapsed();
    let mut meshed_time = std::time::Duration::ZERO;
    for (c, mesh, time) in results {
        if !mesh.is_empty() {
            meshed_time += time;
            stats.meshed_chunks += 1;
            stats.triangles += mesh.triangle_count();
            out.push((c, mesh));
        }
    }
    if stats.meshed_chunks > 0 {
        stats.per_meshed_chunk = meshed_time / stats.meshed_chunks as u32;
    }
    (out, stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::{Chunk, Voxel};
    use std::collections::HashMap;

    fn sphere_world(center: Vec3, radius: f32) -> World {
        let mut w = World::new();
        w.fill_sdf(IVec3::splat(-1), IVec3::splat(3), |p| {
            ((p - center).length() - radius, material::FELS)
        });
        w
    }

    /// Prüft, dass alle Dreiecke zusammen eine geschlossene, orientierte 2-Mannigfaltigkeit bilden:
    /// Jede gerichtete Kante kommt genau einmal vor und ihre Gegenrichtung ebenfalls genau einmal.
    fn assert_closed_manifold(meshes: &ChunkMeshes) -> usize {
        let key = |v: [f32; 3]| v.map(f32::to_bits);
        let mut ids: HashMap<[u32; 3], u32> = HashMap::new();
        let mut directed: HashMap<(u32, u32), u32> = HashMap::new();
        let mut triangles = 0;
        for (_, m) in meshes {
            for tri in m.indices.chunks(3) {
                let v = [0, 1, 2].map(|k| {
                    let next = ids.len() as u32;
                    *ids.entry(key(m.vertices[tri[k] as usize].position)).or_insert(next)
                });
                assert!(v[0] != v[1] && v[1] != v[2] && v[0] != v[2], "entartetes Dreieck");
                for k in 0..3 {
                    *directed.entry((v[k], v[(k + 1) % 3])).or_default() += 1;
                }
                triangles += 1;
            }
        }
        for (&(a, b), &n) in &directed {
            assert_eq!(n, 1, "gerichtete Kante {a}->{b} kommt {n}-mal vor");
            assert_eq!(
                directed.get(&(b, a)),
                Some(&1),
                "Kante {a}->{b} ohne Gegenkante (Loch oder Naht)"
            );
        }
        // Euler-Charakteristik einer Kugel: V - E + F = 2.
        let (v, e, f) = (ids.len() as i64, directed.len() as i64 / 2, triangles as i64);
        assert_eq!(v - e + f, 2, "V={v} E={e} F={f}");
        triangles
    }

    #[test]
    fn sphere_across_chunks_is_closed() {
        // Mittelpunkt auf einer Chunkecke (8 m): die Kugel liegt in acht Chunks.
        let w = sphere_world(Vec3::splat(8.0), 5.3);
        let (meshes, stats) = mesh_world(&w);
        assert!(meshes.len() >= 8, "nur {} Chunks gemesht", meshes.len());
        let tris = assert_closed_manifold(&meshes);
        assert_eq!(tris, stats.triangles);
    }

    #[test]
    fn off_center_sphere_is_closed_and_points_outward() {
        let center = Vec3::new(7.3, 9.1, 8.6);
        let w = sphere_world(center, 3.7);
        let (meshes, _) = mesh_world(&w);
        assert_closed_manifold(&meshes);
        for (_, m) in &meshes {
            for v in &m.vertices {
                let p = Vec3::from(v.position);
                assert!((p - center).length() - 3.7 < 0.2, "Eckpunkt weit neben der Kugel");
                assert!(Vec3::from(v.normal).dot(p - center) > 0.0, "Normale zeigt nach innen");
                assert_eq!(v.material, material::FELS as u32);
            }
        }
    }

    #[test]
    fn ambient_occlusion_open_plane_vs_inner_corner() {
        let mut w = World::new();
        // Boden bei y = 4 m und eine Wand ab x = 4 m.
        w.fill_sdf(IVec3::new(-1, -1, -1), IVec3::new(2, 2, 2), |p| {
            ((p.y - 4.0).min(4.0 - p.x), 1)
        });
        let mut s = Sampler::new(&w);
        let open = ambient_occlusion(&mut s, Vec3::new(1.0, 4.0, 2.0));
        let corner = ambient_occlusion(&mut s, Vec3::new(3.9, 4.0, 2.0));
        assert!(open > 0.95, "offen {open}");
        assert!(corner < 0.8, "Ecke {corner}");
    }

    #[test]
    fn sphere_mesh_has_unoccluded_vertices() {
        let w = sphere_world(Vec3::splat(8.0), 3.0);
        let (meshes, _) = mesh_world(&w);
        for (_, m) in &meshes {
            for v in &m.vertices {
                assert!(v.ao > 0.9, "Kugel außen ist frei, ao {}", v.ao);
            }
        }
    }

    #[test]
    fn uniform_chunks_produce_no_mesh() {
        let mut w = World::new();
        let rock = Voxel {
            dist: -127,
            material: material::FELS,
        };
        for c in [IVec3::ZERO, IVec3::X, IVec3::Y, IVec3::Z] {
            w.insert_chunk(c, Chunk::Uniform(rock));
        }
        assert!(mesh_chunk(&w, IVec3::ZERO).is_empty());
        let air = World::new();
        assert!(mesh_chunk(&air, IVec3::ZERO).is_empty());
    }

    #[test]
    fn uniform_chunk_next_to_air_closes_its_face() {
        // Ein massiver Chunk ohne Nachbarn bekommt an den eigenen +Seiten eine Fläche.
        let mut w = World::new();
        w.insert_chunk(
            IVec3::ZERO,
            Chunk::Uniform(Voxel {
                dist: -127,
                material: material::FELS,
            }),
        );
        let (meshes, _) = mesh_world(&w);
        assert!(!meshes.is_empty());
        // Mit den Luft-Nachbarn in -x, -y, -z ist der Würfel rundum geschlossen.
        assert_closed_manifold(&meshes);
    }
}
