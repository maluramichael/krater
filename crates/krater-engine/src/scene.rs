//! Eine darstellbare Szene: Meshes pro Chunk, Licht, Startkamera und (falls vorhanden) die SDF-Welt
//! für den Spieler. Kommt aus einer Karte oder einer der Testszenen und geht an Fenster (`app`) oder
//! `--shot` (`shot`).

use crate::camera::FlyCamera;
use crate::crater::{CarveResult, RemeshQueue};
use crate::game::Game;
use crate::lighting::Lighting;
use crate::map::Entity;
use crate::mesh::ChunkMeshes;
use crate::player::{EYE_STANDING, Player, PlayerInput, TICK};
use crate::world::World;
use glam::Vec3;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Zeitbudget fürs Neu-Meshen pro Frame.
pub const REMESH_BUDGET: Duration = Duration::from_millis(4);

/// Messwerte eines Kraters vom Treffer bis zum fertigen Mesh.
#[derive(Debug, Clone)]
pub struct CraterReport {
    pub carve: CarveResult,
    /// Reine Meshzeit über alle Frames.
    pub remesh: Duration,
    /// Frames mit `REMESH_BUDGET`, bis alles gemesht war.
    pub frames: u32,
    /// Längste Meshzeit in einem dieser Frames.
    pub max_frame: Duration,
    /// Treffer bis fertiges Mesh (Abtrag plus Meshen, ohne Rendern).
    pub total: Duration,
}

#[derive(Debug, Clone)]
pub struct Scene {
    pub meshes: ChunkMeshes,
    pub lighting: Lighting,
    pub camera: FlyCamera,
    /// Welt für Kollision. Ohne Welt (Würfelgitter `test`) gibt es nur die Fly-Kamera.
    pub world: Option<Arc<World>>,
    /// Entities der Karte (Munitionskisten usw.), leer für die Testszenen.
    pub entities: Vec<Entity>,
    /// Name der Karte oder Szene (Schlüssel für die Bestzeit).
    pub name: String,
}

impl Scene {
    /// Spiel auf einer Kopie der Welt, Spieler am Spawn, mit den Entities der Karte. `None` ohne Welt.
    pub fn new_game(&self) -> Option<Game> {
        let world = self.world.as_ref()?;
        Some(Game::new((**world).clone(), self.spawn_player()).with_entities(&self.entities))
    }

    pub fn triangle_count(&self) -> usize {
        self.meshes.iter().map(|(_, m)| m.triangle_count()).sum()
    }

    /// Sprengt einen Krater, mesht die betroffenen Chunks im Frame-Budget neu und ersetzt ihre Meshes.
    /// `None` ohne Welt.
    pub fn carve(&mut self, center: Vec3, radius: f32, seed: u32) -> Option<CraterReport> {
        let world = Arc::make_mut(self.world.as_mut()?);
        let start = Instant::now();
        let carve = world.carve(center, radius, seed);
        let mut queue = RemeshQueue::default();
        queue.push(carve.dirty.iter().copied());
        let mut frames = 0;
        let mut remesh = Duration::ZERO;
        let mut max_frame = Duration::ZERO;
        let mut updated = Vec::new();
        while !queue.is_empty() {
            let t = Instant::now();
            updated.extend(queue.process(world, REMESH_BUDGET));
            let dt = t.elapsed();
            remesh += dt;
            max_frame = max_frame.max(dt);
            frames += 1;
        }
        let total = start.elapsed();
        self.replace_meshes(updated);
        Some(CraterReport {
            carve,
            remesh,
            frames,
            max_frame,
            total,
        })
    }

    /// Ersetzt die Meshes der genannten Chunks, leere Meshes entfernen den Chunk.
    pub fn replace_meshes(&mut self, updated: impl IntoIterator<Item = (glam::IVec3, crate::mesh::Mesh)>) {
        for (key, mesh) in updated {
            self.meshes.retain(|(k, _)| *k != key);
            if !mesh.is_empty() {
                self.meshes.push((key, mesh));
            }
        }
    }

    /// Spieler an der Startkamera: Füße eine Augenhöhe darunter.
    pub fn spawn_player(&self) -> Player {
        Player::new(self.camera.position - Vec3::Y * EYE_STANDING)
    }

    /// Simuliert den Spieler headless: `idle` Sekunden ohne Eingabe (fallen, landen), dann `walk`
    /// Sekunden geradeaus in Blickrichtung der Startkamera. Liefert den Spieler danach.
    pub fn simulate(&self, idle: f32, walk: f32) -> Option<Player> {
        let world = self.world.as_ref()?;
        let mut p = self.spawn_player();
        let still = PlayerInput {
            yaw: self.camera.yaw,
            ..Default::default()
        };
        let forward = PlayerInput { forward: 1.0, ..still };
        for _ in 0..(idle / TICK).round() as usize {
            p.tick(world, &still, TICK);
        }
        for _ in 0..(walk / TICK).round() as usize {
            p.tick(world, &forward, TICK);
        }
        Some(p)
    }
}
