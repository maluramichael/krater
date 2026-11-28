//! Zerstörung: Krater ins SDF schneiden, betroffene Chunks neu meshen, Sichtstrahl für Treffer.
//!
//! Prinzip wie Geo-Mod (siehe `docs/recherche-geomod.md`), aber auf dem SDF statt mit Polygon-CSG:
//! Krater-Form aus abgeflachter Kugel plus Rauschen, pro Treffer zufällig gedreht, Abzug per
//! `max(welt, -krater)`. `fest`-Voxel (Detail-Brushes, Grundgestein) bleiben unberührt, dadurch
//! begrenzt das Grundgestein die Grabtiefe. Die Härte des getroffenen Materials skaliert den Radius.

use crate::chunk::{Chunk, Voxel, dequantize, quantize};
use crate::config::{CHUNK_VOXELS, VOXEL_SIZE};
use crate::material::{self, AIR, FELS, KRATER};
use crate::mesh::Mesh;
use crate::meshing::mesh_chunk;
use crate::noise::fbm3;
use crate::world::{Sampler, World, split, voxel_position};
use glam::{EulerRot, IVec3, Quat, Vec3};
use rayon::prelude::*;
use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant};

/// Abflachung: Tiefe im Verhältnis zum Radius.
pub const FLATTEN: f32 = 0.65;
/// Rauschanteil am Radius.
pub const ROUGHNESS: f32 = 0.18;
/// Fels bis zu diesem Abstand außerhalb der Kraterform wird zur Krater-Innenseite (verbrannt, frisch gebrochen).
pub const SCORCH_M: f32 = 0.35;
/// Geänderte Abstände unter diesem Betrag können ein Mesh oder seine AO beeinflussen.
const SIGNIFICANT_M: f32 = 1.0;
/// Reichweite, über die ein Voxel Meshes beeinflusst: AO-Abtastung (1,25 m plus Gradient) und Zellrand.
const DEPENDENCY_M: f32 = 1.75;

/// Bis hierher ändert ein Abzug gespeicherte Abstände (Band der Quantisierung plus eine Voxelbreite).
fn band() -> f32 {
    dequantize(127) + VOXEL_SIZE
}

fn hash(seed: u32, salt: u32) -> f32 {
    let mut h = seed.wrapping_mul(0x9e37_79b9) ^ salt.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// Form eines Abtrags: Abflachung (Tiefe zu Radius) und Rauschanteil.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CarveStyle {
    pub flatten: f32,
    pub roughness: f32,
}

impl CarveStyle {
    /// Explosionskrater: abgeflacht und zerklüftet.
    pub const CRATER: CarveStyle = CarveStyle {
        flatten: FLATTEN,
        roughness: ROUGHNESS,
    };
    /// Bohrer und Einschusskerben: fast rund, wenig Rauschen.
    pub const ROUND: CarveStyle = CarveStyle {
        flatten: 1.0,
        roughness: 0.06,
    };
}

/// Krater-Form: Mittelpunkt, Radius, Drehung und Seed fürs Rauschen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CraterShape {
    pub center: Vec3,
    pub radius: f32,
    pub inv_rot: Quat,
    pub seed: u32,
    pub style: CarveStyle,
}

impl CraterShape {
    /// Zufällige Drehung aus dem Seed: Gier frei, Neigung bis 30 Grad, damit die Abflachung grob
    /// waagerecht bleibt.
    pub fn new(center: Vec3, radius: f32, seed: u32) -> Self {
        Self::with_style(center, radius, seed, CarveStyle::CRATER)
    }

    pub fn with_style(center: Vec3, radius: f32, seed: u32, style: CarveStyle) -> Self {
        let yaw = hash(seed, 1) * std::f32::consts::TAU;
        let pitch = (hash(seed, 2) - 0.5) * 60f32.to_radians();
        let roll = (hash(seed, 3) - 0.5) * 60f32.to_radians();
        let rot = Quat::from_euler(EulerRot::YXZ, yaw, pitch, roll);
        Self {
            center,
            radius,
            inv_rot: rot.inverse(),
            seed,
            style,
        }
    }

    /// Abstand zur Kraterform (negativ innen), untere Schranke wie beim Ellipsoid üblich.
    pub fn sdf(&self, p: Vec3) -> f32 {
        let l = self.inv_rot * (p - self.center);
        let radii = Vec3::new(self.radius, self.radius * self.style.flatten, self.radius);
        let k = (l / radii).length();
        let base = (k - 1.0) * radii.min_element();
        base + fbm3(l / (self.radius * 0.45), self.seed) * self.style.roughness * self.radius
    }

    /// Hüllbox inklusive Rauschen.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let r = self.radius * (1.0 + self.style.roughness) + 0.1;
        (self.center - Vec3::splat(r), self.center + Vec3::splat(r))
    }
}

/// Ergebnis eines Kraters.
#[derive(Debug, Clone)]
pub struct CarveResult {
    /// Tatsächlicher Radius nach Härte.
    pub radius: f32,
    /// Material am Einschlag (bestimmt die Härte).
    pub material: material::Material,
    /// Voxel, die von massiv zu Luft wurden.
    pub removed: usize,
    /// Chunks, deren Meshes neu gebaut werden müssen.
    pub dirty: Vec<IVec3>,
    pub time: Duration,
    /// Einschlagpunkt.
    pub center: Vec3,
    /// Untersuchter Voxelquader (inklusive), außerhalb hat sich nichts geändert.
    pub lo: IVec3,
    pub hi: IVec3,
}

/// Chunks, deren Mesh von Änderungen im Voxelquader `lo..=hi` abhängt (Zellrand und AO-Reichweite),
/// sortiert nach Abstand zu `center`, nah zuerst.
pub fn dirty_chunks(lo: IVec3, hi: IVec3, center: Vec3) -> Vec<IVec3> {
    let mut dirty: Vec<IVec3> = Vec::new();
    if lo.x > hi.x {
        return dirty;
    }
    let reach = (DEPENDENCY_M / VOXEL_SIZE).ceil() as i32 + 1;
    let (clo, _) = split(lo - IVec3::splat(reach));
    let (chi, _) = split(hi + IVec3::splat(reach));
    for z in clo.z..=chi.z {
        for y in clo.y..=chi.y {
            for x in clo.x..=chi.x {
                dirty.push(IVec3::new(x, y, z));
            }
        }
    }
    let chunk_m = VOXEL_SIZE * CHUNK_VOXELS as f32;
    dirty.sort_by(|a, b| {
        let da = (a.as_vec3() + 0.5) * chunk_m - center;
        let db = (b.as_vec3() + 0.5) * chunk_m - center;
        da.length_squared().total_cmp(&db.length_squared())
    });
    dirty
}

/// Material am Einschlag: das massive, nicht feste Voxel, das dem Mittelpunkt am nächsten liegt (bis 1 m),
/// sonst Fels. Feste Voxel zählen nicht, sie werden ohnehin nicht abgetragen.
fn impact_material(world: &World, center: Vec3) -> material::Material {
    let c = (center / VOXEL_SIZE).round().as_ivec3();
    let mut best = (f32::INFINITY, FELS);
    for z in -4..=4 {
        for y in -4..=4 {
            for x in -4..=4 {
                let v = c + IVec3::new(x, y, z);
                let vox = world.get(v);
                let d = voxel_position(v).distance(center);
                if vox.solid() && !material::is_fest(vox.material) && d < best.0 && d <= 1.0 {
                    best = (d, vox.material);
                }
            }
        }
    }
    best.1
}

impl World {
    /// Sprengt einen Krater mit Grundradius `radius` (Meter) bei `center`. Der Radius wird mit der Härte
    /// des getroffenen Materials skaliert. Liefert die neu zu meshenden Chunks.
    pub fn carve(&mut self, center: Vec3, radius: f32, seed: u32) -> CarveResult {
        self.carve_with(center, radius, seed, CarveStyle::CRATER)
    }

    /// Wie [`World::carve`], mit wählbarer Form (Krater oder rund für Bohrer und Kerben).
    pub fn carve_with(&mut self, center: Vec3, radius: f32, seed: u32, style: CarveStyle) -> CarveResult {
        let start = Instant::now();
        let mat = impact_material(self, center);
        let r = radius * material::crater_scale(mat);
        let shape = CraterShape::with_style(center, r, seed, style);
        let (lo, hi) = shape.bounds();
        let (lo, hi) = (lo - Vec3::splat(band()), hi + Vec3::splat(band()));
        let vlo = (lo / VOXEL_SIZE).floor().as_ivec3();
        let vhi = (hi / VOXEL_SIZE).ceil().as_ivec3();

        // Pro Chunk parallel: Chunks aus der Welt nehmen, bearbeiten, zurücklegen. Fehlende und reine
        // Luft-Chunks ändern sich nicht (max(Luft, -krater) bleibt Luft).
        let n = CHUNK_VOXELS as i32;
        let (clo, _) = split(vlo);
        let (chi, _) = split(vhi);
        let mut work: Vec<(IVec3, Chunk)> = Vec::new();
        for z in clo.z..=chi.z {
            for y in clo.y..=chi.y {
                for x in clo.x..=chi.x {
                    let c = IVec3::new(x, y, z);
                    if self.chunk(c).uniform_solid() == Some(false) || !self.contains(c) {
                        continue;
                    }
                    if let Some(chunk) = self.chunks.remove(&c) {
                        work.push((c, chunk));
                    }
                }
            }
        }
        // Je Chunk: entfernte Voxel und die Hüllbox der Änderungen, die ein Mesh beeinflussen können
        // (Vorzeichenwechsel oder Abstände nahe einer Oberfläche; tiefer im Fels liest weder Meshing
        // noch AO).
        let results: Vec<(usize, IVec3, IVec3)> = work
            .par_iter_mut()
            .map(|(c, chunk)| {
                let origin = *c * n;
                let llo = (vlo - origin).max(IVec3::ZERO);
                let lhi = (vhi - origin).min(IVec3::splat(n - 1));
                let mut removed = 0;
                let mut lo = IVec3::splat(i32::MAX);
                let mut hi = IVec3::splat(i32::MIN);
                for z in llo.z..=lhi.z {
                    for y in llo.y..=lhi.y {
                        for x in llo.x..=lhi.x {
                            let (ux, uy, uz) = (x as usize, y as usize, z as usize);
                            let old = chunk.get(ux, uy, uz);
                            if material::is_fest(old.material) {
                                continue;
                            }
                            let v = origin + IVec3::new(x, y, z);
                            let cd = shape.sdf(voxel_position(v));
                            let dist = quantize(dequantize(old.dist).max(-cd));
                            let material = if dist >= 0 {
                                AIR
                            } else if cd < SCORCH_M {
                                KRATER
                            } else {
                                old.material
                            };
                            let new = Voxel { dist, material };
                            if new == old {
                                continue;
                            }
                            if old.solid() && !new.solid() {
                                removed += 1;
                            }
                            let near = dequantize(old.dist).abs().min(dequantize(new.dist).abs()) < SIGNIFICANT_M;
                            if old.solid() != new.solid() || near {
                                lo = lo.min(v);
                                hi = hi.max(v);
                            }
                            chunk.set(ux, uy, uz, new);
                        }
                    }
                }
                (removed, lo, hi)
            })
            .collect();
        for (c, chunk) in work {
            self.chunks.insert(c, chunk);
        }
        let removed = results.iter().map(|r| r.0).sum();
        let sig_lo = results.iter().fold(IVec3::splat(i32::MAX), |a, r| a.min(r.1));
        let sig_hi = results.iter().fold(IVec3::splat(i32::MIN), |a, r| a.max(r.2));

        // Ein Chunk-Mesh liest einen Voxel Rand, die AO reicht 1,5 m weit: Alle Chunks, deren Bereich
        // samt dieser Reichweite die relevanten Änderungen berührt, neu meshen.
        // Nah am Einschlag zuerst, damit das Wichtigste im ersten Frame fertig ist.
        let dirty = dirty_chunks(sig_lo, sig_hi, center);
        CarveResult {
            radius: r,
            material: mat,
            removed,
            dirty,
            time: start.elapsed(),
            center,
            lo: vlo,
            hi: vhi,
        }
    }

    /// Sichtstrahl per Sphere Tracing durch das SDF: erster Punkt auf der Oberfläche bis `max` Meter.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max: f32) -> Option<Vec3> {
        let dir = dir.try_normalize()?;
        let mut s = Sampler::new(self);
        let mut t = 0.0;
        while t < max {
            let p = origin + dir * t;
            let d = s.sample(p);
            if d < 0.02 {
                return Some(p);
            }
            t += d.max(0.05);
        }
        None
    }
}

/// Warteschlange für Chunks, deren Mesh neu gebaut werden muss. Gemesht wird parallel (rayon) in
/// Paketen, bis das Zeitbudget des Frames verbraucht ist. Mindestens ein Paket pro Aufruf, damit es
/// auch bei knappem Budget vorangeht.
#[derive(Debug, Default, Clone)]
pub struct RemeshQueue {
    pending: VecDeque<IVec3>,
    queued: HashSet<IVec3>,
    /// Chunks pro parallelem Paket, passt sich an die gemessene Paketzeit an (0 = noch nicht gesetzt).
    batch: usize,
}

impl RemeshQueue {
    pub fn push(&mut self, keys: impl IntoIterator<Item = IVec3>) {
        for k in keys {
            if self.queued.insert(k) {
                self.pending.push_back(k);
            }
        }
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Mesht, bis `budget` verbraucht ist. Leere Meshes bleiben im Ergebnis, damit der Renderer alte
    /// Meshes dieser Chunks entfernt.
    pub fn process(&mut self, world: &World, budget: Duration) -> Vec<(IVec3, Mesh)> {
        let start = Instant::now();
        let threads = rayon::current_num_threads().max(1);
        if self.batch == 0 {
            // Vorsichtig anfangen: Alle Threads gleichzeitig bremsen sich gegenseitig aus (gemessen
            // auf beast: 32 Chunks parallel etwa 7 ms, einzeln etwa 2 ms).
            self.batch = (threads / 4).max(1);
        }
        let mut out = Vec::new();
        let mut last = Duration::ZERO;
        while !self.pending.is_empty() {
            // Ein weiteres Paket nur, wenn es voraussichtlich noch ins Budget passt.
            if !out.is_empty() && start.elapsed() + last > budget {
                break;
            }
            let t = Instant::now();
            let keys: Vec<IVec3> = (0..self.batch).filter_map(|_| self.pending.pop_front()).collect();
            for k in &keys {
                self.queued.remove(k);
            }
            let meshes: Vec<(IVec3, Mesh)> = keys.par_iter().map(|&k| (k, mesh_chunk(world, k))).collect();
            out.extend(meshes);
            last = t.elapsed();
            // Paketgröße nachführen: über dem Budget halbieren, unter einem Drittel verdoppeln.
            if last > budget && self.batch > 1 {
                self.batch /= 2;
            } else if last < budget / 3 && self.batch < threads {
                self.batch = (self.batch * 2).min(threads);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::{BETON, ERDE, FEST, GRUNDGESTEIN, METALL};
    use crate::meshing::mesh_world;

    /// Massiver Block 32 x 16 x 32 m aus `mat`, oben bei y = 10 m Luft, unten 1 m Grundgestein (fest).
    fn block(mat: material::Material) -> World {
        let mut w = World::new();
        w.fill_sdf(IVec3::ZERO, IVec3::new(4, 2, 4), |p| {
            let d = p.y - 10.0;
            let m = if p.y < 1.0 { GRUNDGESTEIN | FEST } else { mat };
            (d, m)
        });
        w
    }

    fn solid_count(w: &World) -> usize {
        let mut n = 0;
        for z in 0..128 {
            for y in 0..64 {
                for x in 0..128 {
                    if w.get(IVec3::new(x, y, z)).solid() {
                        n += 1;
                    }
                }
            }
        }
        n
    }

    #[test]
    fn crater_removes_volume_and_leaves_crater_material() {
        let mut w = block(FELS);
        let before = solid_count(&w);
        let center = Vec3::new(16.0, 10.0, 16.0);
        let r = w.carve(center, 2.0, 7);
        let after = solid_count(&w);
        assert!(after < before);
        assert_eq!(before - after, r.removed);
        // Halbes abgeflachtes Ellipsoid: grob 2/3 pi r³ * 0,65 = 10,9 m³ = 697 Voxel.
        assert!((300..1400).contains(&r.removed), "{} Voxel entfernt", r.removed);
        assert!(!w.get((Vec3::new(16.0, 9.6, 16.0) / VOXEL_SIZE).as_ivec3()).solid());
        // Die neue Kraterwand hat das Material Krater-Innenseite.
        let mut s = Sampler::new(&w);
        let wall = w.raycast(Vec3::new(16.0, 14.0, 16.0), Vec3::NEG_Y, 20.0).unwrap();
        assert!(s.sample(wall).abs() < 0.1);
        // Erstes massives Voxel direkt unter dem Kraterboden.
        let below = (wall / VOXEL_SIZE).floor().as_ivec3();
        assert!(w.get(below).solid());
        assert_eq!(w.get(below).material, KRATER, "Boden des Kraters bei {wall}");
    }

    #[test]
    fn fest_voxels_stay_untouched() {
        let mut w = block(FELS);
        // Fester Metallträger quer durch den Einschlag.
        for x in 40..90 {
            for y in 34..38 {
                for z in 60..68 {
                    w.set(
                        IVec3::new(x, y, z),
                        Voxel {
                            dist: -64,
                            material: METALL | FEST,
                        },
                    );
                }
            }
        }
        let snapshot: Vec<Voxel> = (40..90)
            .flat_map(|x| (34..38).flat_map(move |y| (60..68).map(move |z| IVec3::new(x, y, z))))
            .map(|v| w.get(v))
            .collect();
        w.carve(Vec3::new(16.0, 9.0, 16.0), 4.0, 3);
        let after: Vec<Voxel> = (40..90)
            .flat_map(|x| (34..38).flat_map(move |y| (60..68).map(move |z| IVec3::new(x, y, z))))
            .map(|v| w.get(v))
            .collect();
        assert_eq!(snapshot, after);
    }

    #[test]
    fn bedrock_limits_the_depth() {
        let mut w = block(ERDE);
        // Viele große Krater übereinander bis ganz nach unten.
        for i in 0..12 {
            w.carve(Vec3::new(16.0, 10.0 - i as f32 * 1.5, 16.0), 4.0, i);
        }
        for z in 40..88 {
            for x in 40..88 {
                for y in 0..4 {
                    let v = w.get(IVec3::new(x, y, z));
                    assert!(v.solid(), "Grundgestein durchbrochen bei {x},{y},{z}");
                    assert_eq!(v.material, GRUNDGESTEIN | FEST);
                }
            }
        }
        // Darüber ist tatsächlich alles weg.
        assert!(!w.get(IVec3::new(64, 8, 64)).solid());
    }

    #[test]
    fn same_seed_same_crater_other_seed_other_crater() {
        let carve = |seed| {
            let mut w = block(FELS);
            w.carve(Vec3::new(16.0, 10.0, 16.0), 3.0, seed);
            w.content_hash()
        };
        assert_eq!(carve(5), carve(5));
        assert_ne!(carve(5), carve(6));
    }

    #[test]
    fn hardness_scales_the_crater() {
        let removed = |m| block(m).carve(Vec3::new(16.0, 10.0, 16.0), 2.0, 1).removed;
        assert!(removed(ERDE) > removed(FELS));
        assert!(removed(FELS) > removed(BETON));
        assert!(removed(BETON) > removed(METALL));
    }

    #[test]
    fn incremental_remesh_matches_full_mesh() {
        let mut w = block(FELS);
        let (before, _) = mesh_world(&w);
        let r = w.carve(Vec3::new(8.0, 10.0, 8.0), 4.0, 9);
        let mut q = RemeshQueue::default();
        q.push(r.dirty.iter().copied());
        q.push(r.dirty.iter().copied());
        assert_eq!(q.len(), r.dirty.len(), "doppelte Einträge");
        let mut updated: std::collections::HashMap<IVec3, Mesh> = before.into_iter().collect();
        while !q.is_empty() {
            for (k, m) in q.process(&w, Duration::ZERO) {
                if m.is_empty() {
                    updated.remove(&k);
                } else {
                    updated.insert(k, m);
                }
            }
        }
        let (full, _) = mesh_world(&w);
        assert_eq!(updated.len(), full.len());
        for (k, m) in full {
            let u = &updated[&k];
            assert_eq!(u.vertices, m.vertices, "Chunk {k} weicht ab");
        }
    }

    #[test]
    fn raycast_hits_the_surface() {
        let w = block(FELS);
        let hit = w
            .raycast(Vec3::new(5.0, 15.0, 5.0), Vec3::new(1.0, -1.0, 0.0), 50.0)
            .unwrap();
        assert!((hit.y - 10.0).abs() < 0.1, "{hit}");
        assert!((hit.x - 10.0).abs() < 0.15, "{hit}");
        assert!(w.raycast(Vec3::new(5.0, 15.0, 5.0), Vec3::Y, 50.0).is_none());
    }
}
