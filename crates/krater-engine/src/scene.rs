//! Eine darstellbare Szene: Meshes pro Chunk, Licht und Startkamera. Kommt aus einer Karte oder
//! einer der Testszenen und geht an Fenster (`app`) oder `--shot` (`shot`).

use crate::camera::FlyCamera;
use crate::lighting::Lighting;
use crate::mesh::ChunkMeshes;

#[derive(Debug, Clone)]
pub struct Scene {
    pub meshes: ChunkMeshes,
    pub lighting: Lighting,
    pub camera: FlyCamera,
}

impl Scene {
    pub fn triangle_count(&self) -> usize {
        self.meshes.iter().map(|(_, m)| m.triangle_count()).sum()
    }
}
