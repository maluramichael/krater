//! Einsturz und Trümmer: Nach jedem Abtrag sucht ein Flood-Fill im betroffenen Bereich plus Rand nach
//! Inseln aus massiven Voxeln ohne Verbindung zu Grundgestein oder `fest`-Material. Solche Inseln
//! verlassen das SDF und fallen als starre Körper (rapier3d, konvexe Hülle) auf das Terrain. Liegen sie
//! still, schrumpfen sie weg. Dazu fliegen bei jeder Explosion kleine Brocken.

use crate::chunk::Voxel;
use crate::config::VOXEL_SIZE;
use crate::crater::{CarveResult, dirty_chunks};
use crate::material;
use crate::mesh::Mesh;
use crate::meshing::{mesh_chunk, mesh_world};
use crate::world::{Sampler, World, split, voxel_position};
use glam::{IVec3, Quat, Vec3};
use rapier3d::prelude::{ColliderBuilder, ColliderHandle, PhysicsWorld, RigidBodyBuilder, RigidBodyHandle};
use rayon::prelude::*;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Rand um den Abtrag, in dem der Flood-Fill nach Inseln sucht. Was ihn erreicht, gilt als verbunden.
pub const MARGIN_M: f32 = 6.0;
/// Größere Inseln gelten als verbunden (Schutz vor Riesenkörpern und langen Suchen).
pub const MAX_ISLAND_VOXELS: usize = 60_000;
/// Kleinere Inseln werden nur zu Brocken.
const MIN_BODY_VOXELS: usize = 8;
/// Höchstens so viele Trümmerkörper gleichzeitig, die ältesten schrumpfen zuerst weg.
pub const MAX_PIECES: usize = 64;
/// So lange muss ein Körper ruhen, bevor er wegschrumpft (Sekunden).
const REST_S: f32 = 2.0;
const FADE_S: f32 = 1.0;
const GRAVITY: f32 = 20.0;
/// Ab diesem Verlust gegenüber der jüngsten Spitzengeschwindigkeit (m/s) zählt es als Aufprall.
const IMPACT_DROP: f32 = 4.0;
/// So schnell vergisst die Aufprall-Erkennung die Spitzengeschwindigkeit (m/s²).
const PEAK_DECAY: f32 = 8.0;
/// Kleinere Körper (Hüllradius in Metern) schlagen leise auf.
const IMPACT_MIN_RADIUS: f32 = 0.5;
/// Ein Körper meldet höchstens alle so viele Sekunden einen Aufprall (Hüpfer).
const IMPACT_COOLDOWN_S: f32 = 0.5;

/// Frei schwebende Insel aus dem SDF, mit den ursprünglichen Voxeln.
#[derive(Debug, Clone)]
pub struct Island {
    pub voxels: Vec<(IVec3, Voxel)>,
}

/// Ergebnis eines Flood-Fills.
#[derive(Debug, Clone, Default)]
pub struct FloodReport {
    pub islands: Vec<Island>,
    /// Untersuchte massive Voxel.
    pub visited: usize,
    pub time: Duration,
}

/// Massiv oder genau auf der Oberfläche: Zwei Körper, deren Flächen aufeinanderliegen (Pfeiler auf dem
/// Boden, beide Flächen auf dem Raster), trennt sonst eine Lage Voxel mit Abstand 0.
fn touches(v: Voxel) -> bool {
    v.dist <= 0
}

/// Sucht nach Inseln, die ein Abtrag im Voxelquader `lo..=hi` abgetrennt haben kann. Startpunkte sind
/// alle massiven Voxel im Quader plus ein Voxel Rand (jede abgetrennte Insel grenzt an ein entferntes
/// Voxel). Tiefensuche über 6er-Nachbarschaft; sie bricht ab, sobald die Komponente `fest`-Material,
/// schon als verbunden bekannte Voxel oder den Rand des Suchbereichs erreicht.
pub fn find_islands(world: &World, lo: IVec3, hi: IVec3) -> FloodReport {
    let start = Instant::now();
    let margin = (MARGIN_M / VOXEL_SIZE).ceil() as i32;
    let rlo = lo - IVec3::splat(margin + 1);
    let rhi = hi + IVec3::splat(margin + 1);
    let dim = rhi - rlo + IVec3::ONE;
    let idx = |v: IVec3| {
        let l = v - rlo;
        (l.x + dim.x * (l.y + dim.y * l.z)) as usize
    };
    // 0 unbekannt, 1 aktuelle Komponente, 2 verbunden, 3 Insel, 4 Luft.
    let mut state = vec![0u8; (dim.x * dim.y * dim.z) as usize];
    let mut report = FloodReport::default();
    let mut stack: Vec<IVec3> = Vec::new();
    let mut current: Vec<(IVec3, Voxel)> = Vec::new();
    const NEIGHBORS: [IVec3; 6] = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];

    for z in lo.z - 1..=hi.z + 1 {
        for y in lo.y - 1..=hi.y + 1 {
            for x in lo.x - 1..=hi.x + 1 {
                let seed = IVec3::new(x, y, z);
                if state[idx(seed)] != 0 {
                    continue;
                }
                if !touches(world.get(seed)) {
                    state[idx(seed)] = 4;
                    continue;
                }
                stack.clear();
                current.clear();
                stack.push(seed);
                state[idx(seed)] = 1;
                let mut anchored = false;
                'search: while let Some(p) = stack.pop() {
                    let vox = world.get(p);
                    current.push((p, vox));
                    if material::is_fest(vox.material) || current.len() > MAX_ISLAND_VOXELS {
                        anchored = true;
                        break;
                    }
                    for o in NEIGHBORS {
                        let n = p + o;
                        if n.cmplt(rlo + IVec3::ONE).any() || n.cmpgt(rhi - IVec3::ONE).any() {
                            anchored = true;
                            break 'search;
                        }
                        let i = idx(n);
                        match state[i] {
                            2 => {
                                anchored = true;
                                break 'search;
                            }
                            0 => {
                                if touches(world.get(n)) {
                                    state[i] = 1;
                                    stack.push(n);
                                } else {
                                    state[i] = 4;
                                }
                            }
                            _ => {}
                        }
                    }
                }
                report.visited += current.len();
                if anchored {
                    for &(p, _) in &current {
                        state[idx(p)] = 2;
                    }
                    for &p in &stack {
                        state[idx(p)] = 2;
                    }
                } else {
                    for &(p, _) in &current {
                        state[idx(p)] = 3;
                    }
                    report.islands.push(Island {
                        voxels: std::mem::take(&mut current),
                    });
                }
            }
        }
    }
    report.time = start.elapsed();
    report
}

/// Mesh einer Insel in Weltkoordinaten: die Inselvoxel plus die Luft drumherum mit ihren echten
/// Abständen (sonst schrumpft die Oberfläche), alles andere gilt als Luft.
fn island_mesh(world: &World, island: &Island) -> Mesh {
    let mut tmp = World::new();
    for &(v, _) in &island.voxels {
        for z in -1..=1 {
            for y in -1..=1 {
                for x in -1..=1 {
                    let n = v + IVec3::new(x, y, z);
                    let vox = world.get(n);
                    if !vox.solid() {
                        tmp.set(n, vox);
                    }
                }
            }
        }
    }
    for &(v, vox) in &island.voxels {
        tmp.set(v, vox);
    }
    let mut mesh = Mesh::default();
    for (_, m) in mesh_world(&tmp).0 {
        mesh.append(&m);
    }
    mesh
}

/// Nimmt eine Insel aus dem SDF: Abstände gespiegelt (positiv, glatter Übergang), Material Luft.
fn remove_island(world: &mut World, island: &Island) {
    for &(v, vox) in &island.voxels {
        world.set(
            v,
            Voxel {
                dist: vox.dist.saturating_neg().max(1),
                material: material::AIR,
            },
        );
    }
}

/// Richtungen für die Stützpunkte der Trümmerhülle.
const HULL_DIRECTIONS: usize = 96;

/// Die äußersten Punkte in `n` gleichmäßig verteilten Richtungen (Fibonacci-Kugel), ohne Doppelte.
/// Ihre konvexe Hülle liegt knapp innerhalb der vollen Hülle, kostet aber nur einen Bruchteil: Ein Turm
/// mit 10 000 Ecken braucht sonst über 2 ms für die Hülle.
// ponytail: feste Richtungszahl, bei sehr langen Trümmern mit feinen Spitzen ggf. mehr Richtungen.
fn support_points(points: &[Vec3], n: usize) -> Vec<Vec3> {
    let mut out: Vec<Vec3> = Vec::with_capacity(n);
    if points.is_empty() {
        return out;
    }
    let golden = std::f32::consts::PI * (3.0 - 5f32.sqrt());
    for i in 0..n {
        let y = 1.0 - 2.0 * (i as f32 + 0.5) / n as f32;
        let r = (1.0 - y * y).sqrt();
        let a = golden * i as f32;
        let d = Vec3::new(a.cos() * r, y, a.sin() * r);
        let best = points
            .iter()
            .copied()
            .max_by(|a, b| a.dot(d).total_cmp(&b.dot(d)))
            .expect("nicht leer");
        if !out.contains(&best) {
            out.push(best);
        }
    }
    out
}

fn rv(v: Vec3) -> rapier3d::math::Vector {
    rapier3d::math::Vector::new(v.x, v.y, v.z)
}

fn gv(v: rapier3d::math::Vector) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

struct Piece {
    body: RigidBodyHandle,
    /// Mesh relativ zum Körperursprung.
    mesh: Mesh,
    /// Radius der Hüllkugel um den Ursprung.
    radius: f32,
    rest: f32,
    fade: Option<f32>,
    age: f32,
    /// Jüngste Spitzengeschwindigkeit (m/s), fällt langsam ab. Für die Aufprall-Erkennung.
    speed: f32,
    /// Sperre nach einem Aufprall (Sekunden).
    impact_cooldown: f32,
}

/// Ein Trümmerkörper ist hart aufgeschlagen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Impact {
    pub position: Vec3,
    /// Hüllradius mal Geschwindigkeitsverlust (m²/s), Maß für Staub, Ton und Wackeln.
    pub strength: f32,
}

#[derive(Debug, Clone, Copy)]
struct Particle {
    position: Vec3,
    velocity: Vec3,
    age: f32,
    life: f32,
    size: f32,
    color: [f32; 3],
}

/// Was nach einem Abtrag eingestürzt ist.
#[derive(Debug, Clone, Default)]
pub struct CollapseReport {
    pub flood: Duration,
    /// Trümmerkörper anlegen: Inselmesh, konvexe Hülle, Einfügen in die Physik.
    pub spawn: Duration,
    pub visited: usize,
    /// Neue Trümmerkörper.
    pub pieces: usize,
    /// Voxel, die das SDF als Trümmer verlassen haben.
    pub voxels: usize,
    /// Chunks, die durch entfernte Inseln neu gemesht werden müssen.
    pub dirty: Vec<IVec3>,
}

/// Trümmerkörper, Physik und Brocken.
pub struct Debris {
    physics: PhysicsWorld,
    pieces: Vec<Piece>,
    /// Terrain-Kollision pro Chunk (Dreiecksnetz), `None` für Chunks ohne Oberfläche.
    terrain: HashMap<IVec3, Option<ColliderHandle>>,
    particles: Vec<Particle>,
    rng: u32,
    /// Aufpralle seit dem letzten Abholen.
    pub impacts: Vec<Impact>,
}

impl std::fmt::Debug for Debris {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Debris")
            .field("pieces", &self.pieces.len())
            .field("terrain", &self.terrain.len())
            .field("particles", &self.particles.len())
            .finish()
    }
}

impl Default for Debris {
    fn default() -> Self {
        let mut physics = PhysicsWorld::new();
        physics.gravity = rv(Vec3::new(0.0, -GRAVITY, 0.0));
        physics.integration_parameters.dt = crate::player::TICK;
        Self {
            physics,
            pieces: Vec::new(),
            terrain: HashMap::new(),
            particles: Vec::new(),
            rng: 0x2545_f491,
            impacts: Vec::new(),
        }
    }
}

impl Debris {
    /// Anzahl Trümmerkörper.
    pub fn len(&self) -> usize {
        self.pieces.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    /// Mittelpunkte der Trümmerkörper.
    pub fn positions(&self) -> Vec<Vec3> {
        self.pieces
            .iter()
            .map(|p| gv(self.physics.bodies[p.body].translation()))
            .collect()
    }

    fn random(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    /// Nach einem Abtrag: Terrain-Kollision der geänderten Chunks verwerfen, Inseln suchen und als
    /// Körper loslassen, bei Explosionen Brocken werfen.
    pub fn after_carve(&mut self, world: &mut World, r: &CarveResult) -> CollapseReport {
        let flood = find_islands(world, r.lo, r.hi);
        let mut report = CollapseReport {
            flood: flood.time,
            visited: flood.visited,
            ..Default::default()
        };
        let mut lo = IVec3::splat(i32::MAX);
        let mut hi = IVec3::splat(i32::MIN);
        for island in &flood.islands {
            report.voxels += island.voxels.len();
            for &(v, _) in &island.voxels {
                lo = lo.min(v);
                hi = hi.max(v);
            }
            if island.voxels.len() < MIN_BODY_VOXELS {
                let (v, vox) = island.voxels[0];
                self.burst(voxel_position(v), vox.material, island.voxels.len() * 2, 2.0, Vec3::Y);
            } else {
                let t = Instant::now();
                self.spawn(world, island);
                report.spawn += t.elapsed();
                report.pieces += 1;
            }
            remove_island(world, island);
        }
        report.dirty = dirty_chunks(lo, hi, r.center);
        for c in r.dirty.iter().chain(&report.dirty) {
            if let Some(Some(h)) = self.terrain.remove(c) {
                self.physics.remove_collider(h);
            }
        }
        // Ruhende Körper in der Nähe wecken, ihr Untergrund kann fehlen.
        for p in &self.pieces {
            if let Some(b) = self.physics.bodies.get_mut(p.body) {
                b.wake_up(true);
            }
        }
        if r.radius >= 1.0 {
            // Weg von der Oberfläche: Im frischen Krater zeigt der Gradient aus dem Loch heraus.
            let out = Sampler::new(world)
                .gradient(r.center)
                .try_normalize()
                .unwrap_or(Vec3::Y);
            self.burst(r.center, r.material, (r.radius * 12.0) as usize, 8.0, out);
        }
        report
    }

    fn spawn(&mut self, world: &World, island: &Island) {
        let mesh = island_mesh(world, island);
        let center = island.voxels.iter().map(|&(v, _)| voxel_position(v)).sum::<Vec3>() / island.voxels.len() as f32;
        let mut local = mesh;
        let mut radius: f32 = 0.0;
        let mut points = Vec::with_capacity(local.vertices.len());
        for v in &mut local.vertices {
            let p = Vec3::from(v.position) - center;
            v.position = p.to_array();
            radius = radius.max(p.length());
            points.push(p);
        }
        let points: Vec<_> = support_points(&points, HULL_DIRECTIONS).into_iter().map(rv).collect();
        let collider = ColliderBuilder::convex_hull(&points)
            .unwrap_or_else(|| ColliderBuilder::ball(radius.max(VOXEL_SIZE)))
            .friction(0.8)
            .restitution(0.1);
        let body = RigidBodyBuilder::dynamic()
            .translation(rv(center))
            .ccd_enabled(true)
            .build();
        let (body, _) = self.physics.insert(body, collider);
        self.pieces.push(Piece {
            body,
            mesh: local,
            radius,
            rest: 0.0,
            fade: None,
            age: 0.0,
            speed: 0.0,
            impact_cooldown: 0.0,
        });
        // Zu viele: die ältesten schrumpfen weg.
        let mut active = self.pieces.iter().filter(|p| p.fade.is_none()).count();
        for p in &mut self.pieces {
            if active <= MAX_PIECES {
                break;
            }
            if p.fade.is_none() {
                p.fade = Some(0.0);
                active -= 1;
            }
        }
    }

    /// Brocken in der Farbe des Materials, um `out` gestreut.
    fn burst(&mut self, at: Vec3, mat: material::Material, n: usize, speed: f32, out: Vec3) {
        let base = material::base_color(mat);
        for _ in 0..n.min(48) {
            let r = Vec3::new(self.random() - 0.5, self.random() - 0.5, self.random() - 0.5) * 2.0;
            let d = (r + out * 1.3 + Vec3::Y * 0.3).normalize_or_zero();
            let tint = 0.7 + self.random() * 0.5;
            let p = Particle {
                position: at + out * 0.3,
                velocity: d * speed * (0.4 + self.random()),
                age: 0.0,
                life: 1.2 + self.random() * 1.3,
                size: 0.05 + self.random() * 0.07,
                color: base.map(|c| c * tint),
            };
            self.particles.push(p);
        }
    }

    /// Terrain-Kollision für Chunks um wache Körper bauen (aus dem Chunk-Mesh, einmal pro Änderung).
    fn ensure_terrain(&mut self, world: &World) {
        let mut needed: Vec<IVec3> = Vec::new();
        for p in &self.pieces {
            let b = &self.physics.bodies[p.body];
            if b.is_sleeping() || p.fade.is_some() {
                continue;
            }
            let t = gv(b.translation());
            let reach = Vec3::splat(p.radius + 0.5);
            let (clo, _) = split(((t - reach) / VOXEL_SIZE).floor().as_ivec3());
            let (chi, _) = split(((t + reach) / VOXEL_SIZE).ceil().as_ivec3());
            for z in clo.z..=chi.z {
                for y in clo.y..=chi.y {
                    for x in clo.x..=chi.x {
                        let c = IVec3::new(x, y, z);
                        if !self.terrain.contains_key(&c) && !needed.contains(&c) {
                            needed.push(c);
                        }
                    }
                }
            }
        }
        // Meshen und Dreiecksnetz parallel pro Chunk (K-25: nach einem Einsturz sonst 5 bis 8 ms in einem
        // Tick), eingefügt wird danach der Reihe nach.
        // ponytail: Kollision aus dem vollen Chunk-Mesh samt AO, eigenes Meshing ohne AO falls es zu teuer wird.
        let built: Vec<(IVec3, Option<ColliderBuilder>)> = needed
            .into_par_iter()
            .map(|c| {
                let m = mesh_chunk(world, c);
                if m.is_empty() {
                    return (c, None);
                }
                let vertices = m.vertices.iter().map(|v| rv(Vec3::from(v.position))).collect();
                let indices = m.indices.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
                (c, ColliderBuilder::trimesh(vertices, indices).ok())
            })
            .collect();
        for (c, builder) in built {
            let handle = builder.map(|b| self.physics.insert_collider(b.friction(0.8), None));
            self.terrain.insert(c, handle);
        }
    }

    /// Ein Tick: Physik, Ruhe und Wegschrumpfen, Brocken.
    pub fn tick(&mut self, world: &World, dt: f32) {
        if !self.pieces.is_empty() {
            self.ensure_terrain(world);
            self.physics.step();
            let mut gone = Vec::new();
            for (i, p) in self.pieces.iter_mut().enumerate() {
                let b = &self.physics.bodies[p.body];
                p.age += dt;
                // Aufprall: Die Geschwindigkeit bricht gegenüber der jüngsten Spitze stark ein. Die Spitze
                // fällt langsam ab, weil der Kontakt über mehrere Ticks bremst.
                let speed = b.linvel().length();
                p.impact_cooldown = (p.impact_cooldown - dt).max(0.0);
                p.speed = speed.max(p.speed - PEAK_DECAY * dt);
                let drop = p.speed - speed;
                if drop > IMPACT_DROP && p.radius >= IMPACT_MIN_RADIUS && p.impact_cooldown <= 0.0 && p.fade.is_none() {
                    p.impact_cooldown = IMPACT_COOLDOWN_S;
                    p.speed = speed;
                    self.impacts.push(Impact {
                        position: gv(b.translation()),
                        strength: p.radius * drop,
                    });
                }
                let still = b.is_sleeping() || (b.linvel().length() < 0.2 && b.angvel().length() < 0.5);
                p.rest = if still { p.rest + dt } else { 0.0 };
                if p.fade.is_none() && (p.rest > REST_S || p.age > 30.0 || b.translation().y < -64.0) {
                    p.fade = Some(0.0);
                }
                if let Some(f) = &mut p.fade {
                    *f += dt;
                    if *f >= FADE_S {
                        gone.push(i);
                    }
                }
            }
            for i in gone.into_iter().rev() {
                let p = self.pieces.remove(i);
                self.physics.remove_body(p.body);
            }
        }

        let mut s = Sampler::new(world);
        for p in &mut self.particles {
            p.velocity.y -= GRAVITY * dt;
            let next = p.position + p.velocity * dt;
            if s.sample(next) < 0.0 {
                let n = s.gradient(next).try_normalize().unwrap_or(Vec3::Y);
                p.velocity = (p.velocity - 2.0 * p.velocity.dot(n) * n) * 0.35;
            } else {
                p.position = next;
            }
            p.age += dt;
        }
        self.particles.retain(|p| p.age < p.life);
    }

    /// Trümmer und Brocken in Weltkoordinaten.
    pub fn mesh(&self) -> Mesh {
        let mut out = Mesh::default();
        for p in &self.pieces {
            let b = &self.physics.bodies[p.body];
            let t = gv(b.translation());
            let r = b.rotation();
            let rot = Quat::from_xyzw(r.x, r.y, r.z, r.w);
            let scale = p.fade.map_or(1.0, |f| (1.0 - f / FADE_S).max(0.0));
            let base = out.vertices.len() as u32;
            out.vertices.extend(p.mesh.vertices.iter().map(|v| {
                let mut v = *v;
                v.position = (t + rot * (Vec3::from(v.position) * scale)).to_array();
                v.normal = (rot * Vec3::from(v.normal)).to_array();
                v
            }));
            out.indices.extend(p.mesh.indices.iter().map(|i| i + base));
        }
        let axes = [Vec3::X, Vec3::Y, Vec3::Z];
        for p in &self.particles {
            let k = (1.0 - (p.age / p.life - 0.8).max(0.0) * 5.0).max(0.0);
            out.push_oriented_box(p.position, Vec3::splat(p.size * k), axes, p.color);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::{FELS, FEST, GRUNDGESTEIN};

    /// Boden aus Grundgestein (fest) bis y = 1 m, darauf `shape` aus Fels.
    fn world_with(shape: impl Fn(Vec3) -> f32) -> World {
        let mut w = World::new();
        w.fill_sdf(IVec3::new(0, 0, 0), IVec3::new(3, 2, 3), |p| {
            let ground = p.y - 1.0;
            let s = shape(p);
            if ground < s {
                (ground, GRUNDGESTEIN | FEST)
            } else {
                (s, FELS)
            }
        });
        w
    }

    fn sd_box(p: Vec3, center: Vec3, half: Vec3) -> f32 {
        let q = (p - center).abs() - half;
        q.max(Vec3::ZERO).length() + q.max_element().min(0.0)
    }

    #[test]
    fn bridge_halves_stay_standing() {
        // Zwei Pfeiler mit Brücke darüber; die Mitte der Brücke wird weggesprengt.
        let mut w = world_with(|p| {
            let left = sd_box(p, Vec3::new(8.0, 3.0, 12.0), Vec3::new(1.0, 2.0, 1.0));
            let right = sd_box(p, Vec3::new(16.0, 3.0, 12.0), Vec3::new(1.0, 2.0, 1.0));
            let bridge = sd_box(p, Vec3::new(12.0, 5.5, 12.0), Vec3::new(5.0, 0.5, 1.0));
            left.min(right).min(bridge)
        });
        let r = w.carve(Vec3::new(12.0, 5.5, 12.0), 1.6, 3);
        assert!(r.removed > 0);
        let mut d = Debris::default();
        let rep = d.after_carve(&mut w, &r);
        println!("Inseln: {} Körper, {} Voxel", rep.pieces, rep.voxels);
        assert_eq!(
            rep.pieces, 0,
            "Brückenhälften hängen an den Pfeilern und dürfen nicht fallen"
        );
        assert!(w.get((Vec3::new(9.5, 5.5, 12.0) / VOXEL_SIZE).as_ivec3()).solid());
        assert!(w.get((Vec3::new(14.5, 5.5, 12.0) / VOXEL_SIZE).as_ivec3()).solid());
        println!("Flood-Fill Brücke: {} Voxel in {:?}", rep.visited, rep.flood);
    }

    /// Stützpunkte eines Quaders samt Innenpunkten: genau die acht Ecken, nichts von innen.
    #[test]
    fn support_points_of_a_box_are_its_corners() {
        let mut pts = Vec::new();
        for x in 0..5 {
            for y in 0..5 {
                for z in 0..5 {
                    pts.push(Vec3::new(
                        x as f32 * 0.5 - 1.0,
                        y as f32 * 1.0 - 2.0,
                        z as f32 * 0.25 - 0.5,
                    ));
                }
            }
        }
        let s = support_points(&pts, HULL_DIRECTIONS);
        assert_eq!(s.len(), 8, "{s:?}");
        for p in s {
            assert!(p.x.abs() == 1.0 && p.y.abs() == 2.0 && p.z.abs() == 0.5, "{p}");
        }
        assert!(support_points(&[], 8).is_empty());
    }

    #[test]
    fn pillar_cut_at_base_falls() {
        let mut w = world_with(|p| sd_box(p, Vec3::new(12.0, 4.0, 12.0), Vec3::new(0.6, 3.0, 0.6)));
        let top = (Vec3::new(12.0, 5.5, 12.0) / VOXEL_SIZE).as_ivec3();
        assert!(w.get(top).solid());
        let r = w.carve(Vec3::new(12.6, 1.8, 12.0), 1.5, 5);
        let mut d = Debris::default();
        let rep = d.after_carve(&mut w, &r);
        println!(
            "Flood-Fill Pfeiler: {} Voxel in {:?}, {} Voxel fallen",
            rep.visited, rep.flood, rep.voxels
        );
        assert_eq!(
            rep.pieces, 1,
            "Oberteil des Pfeilers muss zu einem Trümmerkörper werden"
        );
        assert!(!w.get(top).solid(), "Oberteil muss das SDF verlassen");
        assert!(!rep.dirty.is_empty());
        let y0 = d.positions()[0].y;
        for _ in 0..30 {
            d.tick(&w, crate::player::TICK);
        }
        let y1 = d.positions()[0].y;
        assert!(y1 < y0 - 0.5, "Trümmer fällt nicht: {y0} -> {y1}");
        for _ in 0..240 {
            d.tick(&w, crate::player::TICK);
        }
        let y2 = d.positions().first().map_or(1.0, |p| p.y);
        assert!(y2 > 0.9, "Trümmer fällt durch den Boden: {y2}");
        assert!(!d.mesh().is_empty());
        // Beim Aufschlagen meldet der Körper einen Aufprall, Hüpfer danach nur mit Sperre.
        assert!(
            (1..=4).contains(&d.impacts.len()),
            "{} Aufpralle: {:?}",
            d.impacts.len(),
            d.impacts
        );
        let first = d.impacts[0];
        assert!(first.position.y < 4.0 && first.strength > 2.0, "{first:?}");
    }

    #[test]
    fn fest_keeps_island_attached() {
        // Schwebender Felsklotz: allein eine Insel, mit festem Stab darüber verbunden.
        let block = |p: Vec3| sd_box(p, Vec3::new(12.0, 5.0, 12.0), Vec3::splat(0.5));
        for rod in [false, true] {
            let mut w = world_with(block);
            if rod {
                for y in 22..30 {
                    w.set(
                        IVec3::new(48, y, 48),
                        Voxel {
                            dist: -8,
                            material: FELS | FEST,
                        },
                    );
                }
            }
            let r = w.carve(Vec3::new(12.5, 5.0, 12.0), 0.4, 1);
            let n = find_islands(&w, r.lo, r.hi).islands.len();
            assert_eq!(n, if rod { 0 } else { 1 }, "Stab {rod}");
        }
    }
}
