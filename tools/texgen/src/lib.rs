//! texgen: prozedurale, kachelbare 64x64-Texturen auf fester Palette für krater.
//!
//! Aufruf: `cargo run --release -p texgen -- [--out assets] [--seed 1]`. Schreibt `palette.png`,
//! `textures/<name>.png` und `textures/_uebersicht.png` (jede Kachel 3 x 3 gekachelt).

pub mod noise;
pub mod palette;
pub mod textures;

use image::{Rgb, RgbImage};

/// Kantenlänge einer Textur in Pixeln.
pub const TEX: u32 = 64;

/// Erzeugt eine Textur: Funktion an den Pixelmitten auswerten und auf ihre Palettenrampen quantisieren.
pub fn render(tex: &textures::Texture, seed: u32) -> RgbImage {
    let pal = palette::all();
    RgbImage::from_fn(TEX, TEX, |x, y| {
        let (u, v) = ((x as f32 + 0.5) / TEX as f32, (y as f32 + 0.5) / TEX as f32);
        Rgb(palette::nearest_in(&pal, tex.ramps, (tex.f)(u, v, seed)))
    })
}

/// Alle Texturen mit Namen. Jede bekommt einen eigenen, aus `seed` abgeleiteten Seed.
pub fn render_all(seed: u32) -> Vec<(&'static str, RgbImage)> {
    textures::ALL
        .iter()
        .enumerate()
        .map(|(i, t)| (t.name, render(t, seed.wrapping_mul(1000).wrapping_add(i as u32))))
        .collect()
}

/// Palette als 8 x 8 Pixel, eine Zeile pro Rampe (dunkel links).
pub fn palette_image() -> RgbImage {
    let pal = palette::all();
    let n = palette::STEPS as u32;
    RgbImage::from_fn(n, palette::RAMPS as u32, |x, y| Rgb(pal[(y * n + x) as usize]))
}

/// Übersicht: je Textur ein 3 x 3-Kachelfeld, doppelt vergrößert, vier pro Zeile, darunter die Palette.
pub fn overview(textures: &[(&str, RgbImage)]) -> RgbImage {
    const SCALE: u32 = 2;
    const GAP: u32 = 8;
    const COLS: u32 = 4;
    let field = TEX * 3 * SCALE;
    let rows = (textures.len() as u32).div_ceil(COLS);
    let swatch = (COLS * field + (COLS - 1) * GAP) / palette::SIZE as u32;
    let width = COLS * field + (COLS + 1) * GAP;
    let height = rows * field + (rows + 2) * GAP + swatch;
    let mut img = RgbImage::from_pixel(width, height, Rgb([12, 12, 14]));
    for (i, (_, tex)) in textures.iter().enumerate() {
        let (ox, oy) = (
            GAP + (i as u32 % COLS) * (field + GAP),
            GAP + (i as u32 / COLS) * (field + GAP),
        );
        for y in 0..field {
            for x in 0..field {
                let p = *tex.get_pixel((x / SCALE) % TEX, (y / SCALE) % TEX);
                img.put_pixel(ox + x, oy + y, p);
            }
        }
    }
    let pal = palette::all();
    let py = GAP + rows * (field + GAP) + GAP;
    for (i, c) in pal.iter().enumerate() {
        for y in 0..swatch {
            for x in 0..swatch {
                img.put_pixel(GAP + i as u32 * swatch + x, py + y, Rgb(*c));
            }
        }
    }
    img
}

fn diff(a: &Rgb<u8>, b: &Rgb<u8>) -> f32 {
    (0..3).map(|k| (a[k] as f32 - b[k] as f32).abs()).sum::<f32>() / 3.0
}

/// Mittlere Farbdifferenz über die Naht (rechte gegen linke Spalte, untere gegen obere Zeile)
/// und im Inneren zwischen benachbarten Spalten und Zeilen. Kachelbar heißt: die Naht ist nicht
/// auffälliger als ein gewöhnlicher Pixelschritt.
pub fn seam_stats(img: &RgbImage) -> (f32, f32) {
    let (w, h) = img.dimensions();
    let mut seam = 0.0;
    for i in 0..h {
        seam += diff(img.get_pixel(w - 1, i), img.get_pixel(0, i));
    }
    for i in 0..w {
        seam += diff(img.get_pixel(i, h - 1), img.get_pixel(i, 0));
    }
    seam /= (w + h) as f32;
    let mut inner = 0.0;
    let mut n = 0.0;
    for y in 0..h {
        for x in 0..w - 1 {
            inner += diff(img.get_pixel(x, y), img.get_pixel(x + 1, y));
            n += 1.0;
        }
    }
    for y in 0..h - 1 {
        for x in 0..w {
            inner += diff(img.get_pixel(x, y), img.get_pixel(x, y + 1));
            n += 1.0;
        }
    }
    (seam, inner / n)
}

/// Toleranz für [`seam_stats`]: Naht höchstens 1,5-mal so stark wie das Innere plus 3 Stufen.
pub fn is_tileable(img: &RgbImage) -> bool {
    let (seam, inner) = seam_stats(img);
    seam <= inner * 1.5 + 3.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_texture_is_64_square_and_uses_only_palette_colors() {
        let pal: HashSet<[u8; 3]> = palette::all().into_iter().collect();
        for (name, img) in render_all(1) {
            assert_eq!(img.dimensions(), (TEX, TEX), "{name}");
            for p in img.pixels() {
                assert!(pal.contains(&p.0), "{name}: {:?} ist keine Palettenfarbe", p.0);
            }
        }
    }

    #[test]
    fn every_texture_tiles() {
        for (name, img) in render_all(1) {
            let (seam, inner) = seam_stats(&img);
            assert!(is_tileable(&img), "{name}: Naht {seam:.1} gegen innen {inner:.1}");
        }
    }

    #[test]
    fn seam_check_catches_a_gradient() {
        let ramp = RgbImage::from_fn(TEX, TEX, |x, _| Rgb([(x * 4) as u8; 3]));
        assert!(!is_tileable(&ramp));
    }

    #[test]
    fn deterministic_per_seed_and_textures_differ() {
        let a = render_all(1);
        let b = render_all(1);
        let c = render_all(2);
        for i in 0..a.len() {
            assert_eq!(a[i].1, b[i].1, "{}", a[i].0);
            assert_ne!(a[i].1, c[i].1, "{} hängt nicht vom Seed ab", a[i].0);
            for j in i + 1..a.len() {
                assert_ne!(a[i].1, a[j].1);
            }
        }
    }

    #[test]
    fn every_texture_uses_several_colors() {
        for (name, img) in render_all(1) {
            let colors: HashSet<[u8; 3]> = img.pixels().map(|p| p.0).collect();
            assert!(colors.len() >= 4, "{name}: nur {} Farben", colors.len());
        }
    }

    #[test]
    fn overview_layout() {
        let all = render_all(1);
        let img = overview(&all);
        assert_eq!(img.width(), 4 * 384 + 5 * 8);
        // Erste Kachel oben links ist die erste Textur, doppelt vergrößert.
        assert_eq!(img.get_pixel(8, 8), all[0].1.get_pixel(0, 0));
        assert_eq!(img.get_pixel(8 + 128, 8), all[0].1.get_pixel(0, 0));
        assert_eq!(palette_image().dimensions(), (8, 8));
    }
}
