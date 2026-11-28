//! Backen: Brush-Liste einer Karte in SDF-Chunks, parallel pro Chunk (rayon), deterministisch.
//!
//! Pro Voxel: Start massiv aus dem Grundmaterial (Abstand -unendlich), dann jeder Brush in Reihenfolge,
//! Air mit `max(d, -form)`, Solid mit `min(d, form)` plus Material innerhalb der Form. Zuletzt die
//! Grundgestein-Schicht (`fest`). Brushes, deren Hüllbox den Chunk samt Band nicht berührt, werden
//! übersprungen: Bei exakten Abständen ändern sie nach der Quantisierung nichts.

use crate::brush::{Op, Placed};
use crate::chunk::{Chunk, Voxel, dequantize, quantize};
use crate::config::{CHUNK_VOXELS, VOXEL_SIZE};
use crate::map::Map;
use crate::material::{self, AIR, FEST, GRUNDGESTEIN, Material};
use crate::world::{World, voxel_position};
use glam::{IVec3, Vec3};
use rayon::prelude::*;

/// Chunk-Bereich `0..max` (exklusiv) einer Karte.
pub fn chunk_extent(map: &Map) -> IVec3 {
    let chunk_m = VOXEL_SIZE * CHUNK_VOXELS as f32;
    let s = Vec3::from(map.size) / chunk_m;
    s.ceil().as_ivec3().max(IVec3::ONE)
}

/// Abstand und Material eines Weltpunkts nach allen Brushes (vor der Quantisierung).
fn evaluate(p: Vec3, brushes: &[&Placed], base: Material, bedrock: f32) -> (f32, Material) {
    let mut d = f32::NEG_INFINITY;
    let mut m = base;
    for b in brushes {
        let s = b.sdf(p);
        match b.op {
            Op::Air => d = d.max(-s),
            Op::Solid => {
                d = d.min(s);
                if s < 0.0 {
                    m = b.material;
                }
            }
        }
    }
    d = d.min(p.y - bedrock);
    if p.y < bedrock {
        m = GRUNDGESTEIN | FEST;
    }
    (d, m)
}

fn bake_chunk(c: IVec3, brushes: &[Placed], base: Material, bedrock: f32) -> Chunk {
    let origin = c * CHUNK_VOXELS as i32;
    let min = voxel_position(origin);
    let max = voxel_position(origin + IVec3::splat(CHUNK_VOXELS as i32 - 1));
    let band = dequantize(127) + VOXEL_SIZE;
    let relevant: Vec<&Placed> = brushes.iter().filter(|b| b.touches(min, max, band)).collect();
    Chunk::from_fn(|x, y, z| {
        let p = voxel_position(origin + IVec3::new(x as i32, y as i32, z as i32));
        let (d, m) = evaluate(p, &relevant, base, bedrock);
        let dist = quantize(d);
        Voxel {
            dist,
            material: if dist < 0 { m } else { AIR },
        }
    })
}

/// Backt die Karte in eine Welt.
pub fn bake(map: &Map) -> World {
    let placed: Vec<Placed> = map
        .brushes
        .iter()
        .map(|b| {
            Placed::new(
                b.op,
                b.form,
                Vec3::from(b.pos),
                b.rot,
                material::with_fest(b.material.id(), b.fest),
            )
        })
        .collect();
    let base = map.base_material.id();
    let ext = chunk_extent(map);
    let keys: Vec<IVec3> = (0..ext.z)
        .flat_map(|z| (0..ext.y).flat_map(move |y| (0..ext.x).map(move |x| IVec3::new(x, y, z))))
        .collect();
    let chunks: Vec<(IVec3, Chunk)> = keys
        .par_iter()
        .map(|&c| (c, bake_chunk(c, &placed, base, map.bedrock)))
        .collect();
    let mut world = World::new();
    for (c, chunk) in chunks {
        world.insert_chunk(c, chunk);
    }
    world
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brush::Form;
    use crate::map::{Brush, MaterialName};
    use crate::material::{BETON, METALL, is_fest};

    fn map(brushes: Vec<Brush>) -> Map {
        Map {
            name: "t".into(),
            size: [16.0, 8.0, 16.0],
            base_material: MaterialName::Fels,
            bedrock: 1.0,
            brushes,
            entities: vec![],
            ambient: [0.2; 3],
            sun: None,
            fog: crate::map::Fog {
                color: [0.0; 3],
                start: 10.0,
                end: 20.0,
            },
        }
    }

    fn brush(op: Op, size: f32, material: MaterialName, fest: bool) -> Brush {
        Brush {
            op,
            form: Form::Box {
                size: [size, size, size],
            },
            pos: [8.0, 4.0, 8.0],
            rot: [0.0; 3],
            material,
            fest,
        }
    }

    /// Voxel bei (8, 4, 8) m, der Mitte der Test-Brushes.
    fn center(w: &World) -> Voxel {
        w.get(IVec3::new(32, 16, 32))
    }

    #[test]
    fn baking_is_deterministic() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps/test.ron");
        let m = Map::load(&path).unwrap();
        let a = bake(&m);
        let b = bake(&m);
        assert_eq!(a.content_hash(), b.content_hash());
        assert_eq!(a.chunk_count(), b.chunk_count());
    }

    #[test]
    fn order_matters_solid_then_air_is_cut() {
        let w = bake(&map(vec![
            brush(Op::Solid, 2.0, MaterialName::Beton, false),
            brush(Op::Air, 3.0, MaterialName::Fels, false),
        ]));
        assert!(!center(&w).solid());
        assert_eq!(center(&w).material, AIR);
    }

    #[test]
    fn order_matters_air_then_solid_stays() {
        let w = bake(&map(vec![
            brush(Op::Air, 3.0, MaterialName::Fels, false),
            brush(Op::Solid, 2.0, MaterialName::Beton, false),
        ]));
        assert!(center(&w).solid());
        assert_eq!(center(&w).material, BETON);
        // Zwischen Solid (1 m halbe Kante) und Rand des Air-Brushs (1,5 m) ist Luft.
        assert!(!w.get(IVec3::new(32 + 5, 16, 32)).solid());
    }

    #[test]
    fn fest_flag_reaches_the_voxels() {
        let w = bake(&map(vec![
            brush(Op::Air, 3.0, MaterialName::Fels, false),
            brush(Op::Solid, 1.0, MaterialName::Metall, true),
        ]));
        let v = center(&w);
        assert!(is_fest(v.material));
        assert_eq!(material::id(v.material), METALL);
        // Grundmaterial ist nicht fest, Grundgestein am Boden schon.
        let rock = w.get(IVec3::new(4, 16, 4));
        assert!(rock.solid() && !is_fest(rock.material));
        let bedrock = w.get(IVec3::new(4, 1, 4));
        assert_eq!(bedrock.material, GRUNDGESTEIN | FEST);
    }

    #[test]
    fn untouched_map_is_solid_and_uniform_inside() {
        let w = bake(&map(vec![]));
        assert_eq!(w.chunk_count(), 4);
        assert!(w.get(IVec3::new(10, 20, 10)).solid());
    }

    #[test]
    fn culling_does_not_change_the_result() {
        // Ein Brush weit weg vom Chunk (0,0,0) darf dort nichts ändern.
        let far = Brush {
            pos: [14.0, 4.0, 14.0],
            ..brush(Op::Air, 1.0, MaterialName::Fels, false)
        };
        let with = bake(&map(vec![far]));
        let without = bake(&map(vec![]));
        assert_eq!(with.chunk(IVec3::ZERO), without.chunk(IVec3::ZERO));
        assert_ne!(with.content_hash(), without.content_hash());
    }
}
