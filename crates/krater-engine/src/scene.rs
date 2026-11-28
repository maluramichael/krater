//! Eine darstellbare Szene: Meshes pro Chunk, Licht, Startkamera und (falls vorhanden) die SDF-Welt
//! für den Spieler. Kommt aus einer Karte oder einer der Testszenen und geht an Fenster (`app`) oder
//! `--shot` (`shot`).

use crate::camera::FlyCamera;
use crate::lighting::Lighting;
use crate::mesh::ChunkMeshes;
use crate::player::{EYE_STANDING, Player, PlayerInput, TICK};
use crate::world::World;
use glam::Vec3;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct Scene {
    pub meshes: ChunkMeshes,
    pub lighting: Lighting,
    pub camera: FlyCamera,
    /// Welt für Kollision. Ohne Welt (Würfelgitter `test`) gibt es nur die Fly-Kamera.
    pub world: Option<Arc<World>>,
}

impl Scene {
    pub fn triangle_count(&self) -> usize {
        self.meshes.iter().map(|(_, m)| m.triangle_count()).sum()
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
