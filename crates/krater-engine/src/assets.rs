//! Laden der erzeugten Assets: Palette (`assets/palette.png`) und Texturen (`assets/textures/*.png`).
//!
//! Der Ordner ist `KRATER_ASSETS`, sonst `assets` im aktuellen Verzeichnis, sonst der `assets`-Ordner
//! des Repos (zur Bauzeit bekannt), damit `cargo run` und Tests aus jedem Unterordner funktionieren.

use crate::material::TEXTURE_LAYERS;
use image::RgbaImage;
use std::path::{Path, PathBuf};

/// Kantenlänge einer Textur.
pub const TEXTURE_SIZE: u32 = 64;
/// Farben der Palette.
pub const PALETTE_SIZE: usize = 64;

pub fn assets_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("KRATER_ASSETS") {
        return PathBuf::from(dir);
    }
    let local = PathBuf::from("assets");
    if local.join("palette.png").is_file() {
        return local;
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// Was der Renderer braucht: Texture-Array-Layer (RGBA, sRGB) und die Palette (sRGB).
#[derive(Debug, Clone)]
pub struct RenderAssets {
    pub textures: Vec<RgbaImage>,
    pub palette: [[u8; 3]; PALETTE_SIZE],
}

impl RenderAssets {
    pub fn load(dir: &Path) -> Result<Self, String> {
        Ok(Self {
            textures: load_textures(dir)?,
            palette: load_palette(dir)?,
        })
    }
}

fn open(path: &Path) -> Result<RgbaImage, String> {
    image::open(path).map(|i| i.to_rgba8()).map_err(|e| {
        format!(
            "{}: {e} (erst `cargo run --release -p texgen` ausführen?)",
            path.display()
        )
    })
}

/// Palette aus `palette.png` (8 x 8 Pixel, zeilenweise gelesen).
pub fn load_palette(dir: &Path) -> Result<[[u8; 3]; PALETTE_SIZE], String> {
    let path = dir.join("palette.png");
    let img = open(&path)?;
    if (img.width() * img.height()) as usize != PALETTE_SIZE {
        return Err(format!(
            "{}: erwartet 64 Pixel, hat {}x{}",
            path.display(),
            img.width(),
            img.height()
        ));
    }
    let mut out = [[0u8; 3]; PALETTE_SIZE];
    for (slot, p) in out.iter_mut().zip(img.pixels()) {
        *slot = [p[0], p[1], p[2]];
    }
    Ok(out)
}

/// Alle Texturen in der Reihenfolge von `TEXTURE_LAYERS`, jede 64x64.
pub fn load_textures(dir: &Path) -> Result<Vec<RgbaImage>, String> {
    TEXTURE_LAYERS
        .iter()
        .map(|name| {
            let path = dir.join("textures").join(format!("{name}.png"));
            let img = open(&path)?;
            if img.dimensions() != (TEXTURE_SIZE, TEXTURE_SIZE) {
                return Err(format!(
                    "{}: erwartet 64x64, hat {:?}",
                    path.display(),
                    img.dimensions()
                ));
            }
            Ok(img)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn repo_assets_load_and_textures_use_the_palette() {
        let a = RenderAssets::load(&assets_dir()).unwrap();
        assert_eq!(a.textures.len(), TEXTURE_LAYERS.len());
        let pal: HashSet<[u8; 3]> = a.palette.iter().copied().collect();
        assert_eq!(pal.len(), PALETTE_SIZE);
        for t in &a.textures {
            assert!(t.pixels().all(|p| pal.contains(&[p[0], p[1], p[2]])));
        }
    }

    #[test]
    fn missing_dir_gives_a_helpful_error() {
        let err = RenderAssets::load(Path::new("gibt/es/nicht")).unwrap_err();
        assert!(err.contains("texgen"), "{err}");
    }
}
