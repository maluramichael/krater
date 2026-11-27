//! Feste Eckwerte aus `docs/design.md`, an einer Stelle, damit Renderer, Welt und Tests dieselben Zahlen nutzen.

/// Kantenlänge eines Voxels in Metern.
pub const VOXEL_SIZE: f32 = 0.25;

/// Voxel pro Chunk-Kante.
pub const CHUNK_VOXELS: u32 = 32;

/// Interne Renderauflösung, wird per Nearest-Filter aufs Fenster hochskaliert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderResolution {
    pub width: u32,
    pub height: u32,
}

impl Default for RenderResolution {
    fn default() -> Self {
        Self {
            width: 480,
            height: 270,
        }
    }
}

impl RenderResolution {
    /// Größter ganzzahliger Faktor, mit dem das interne Bild ins Fenster passt (mindestens 1).
    pub fn integer_scale(self, window_width: u32, window_height: u32) -> u32 {
        (window_width / self.width).min(window_height / self.height).max(1)
    }
}

/// Kantenlänge eines Chunks in Metern.
pub fn chunk_size_m() -> f32 {
    VOXEL_SIZE * CHUNK_VOXELS as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_is_eight_meters() {
        assert_eq!(chunk_size_m(), 8.0);
    }

    #[test]
    fn integer_scale_fits_window() {
        let r = RenderResolution::default();
        assert_eq!(r.integer_scale(1920, 1080), 4);
        assert_eq!(r.integer_scale(2560, 1440), 5);
        assert_eq!(r.integer_scale(100, 100), 1);
    }
}
