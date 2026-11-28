//! Feste Palette: 64 Farben aus acht Rampen zu je acht Stufen (dunkel nach hell), erdig und staubig.
//! Alle Texturen werden auf diese Farben quantisiert. Werte in sRGB.

pub const RAMPS: usize = 8;
pub const STEPS: usize = 8;
pub const SIZE: usize = RAMPS * STEPS;

/// Rampen-Indizes.
pub const NEUTRALGRAU: usize = 0;
pub const WARMGRAU: usize = 1;
pub const ERDBRAUN: usize = 2;
pub const OCKER: usize = 3;
pub const ROST: usize = 4;
pub const STAHL: usize = 5;
pub const RUSS: usize = 6;
pub const OLIV: usize = 7;

/// Dunkelster und hellster Ton je Rampe (sRGB).
const ENDS: [([u8; 3], [u8; 3]); RAMPS] = [
    ([22, 22, 24], [198, 196, 190]), // Neutralgrau: Beton
    ([30, 26, 23], [194, 178, 158]), // Warmgrau: Fels
    ([28, 18, 12], [170, 126, 86]),  // Erdbraun
    ([42, 31, 17], [218, 190, 136]), // Ocker, Sand, Staub
    ([38, 15, 9], [208, 116, 62]),   // Rost
    ([18, 22, 28], [164, 176, 186]), // Stahl
    ([11, 10, 10], [104, 92, 82]),   // Ruß, verbrannt
    ([21, 25, 15], [152, 158, 106]), // Oliv, Moos
];

/// Farbe Nummer `i` (Rampe `i / 8`, Stufe `i % 8`).
pub fn color(i: usize) -> [u8; 3] {
    let (dark, light) = ENDS[i / STEPS];
    let t = (i % STEPS) as f32 / (STEPS - 1) as f32;
    [0, 1, 2].map(|c| (dark[c] as f32 + (light[c] as f32 - dark[c] as f32) * t).round() as u8)
}

pub fn all() -> [[u8; 3]; SIZE] {
    std::array::from_fn(color)
}

/// Durchgehender Ton auf einer Rampe, `t` von 0 (dunkel) bis 1 (hell), unquantisiert.
pub fn ramp(r: usize, t: f32) -> [f32; 3] {
    let (dark, light) = ENDS[r];
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|c| dark[c] as f32 + (light[c] as f32 - dark[c] as f32) * t)
}

fn distance(p: &[u8; 3], c: [f32; 3]) -> f32 {
    let d = [0, 1, 2].map(|k| p[k] as f32 - c[k]);
    2.0 * d[0] * d[0] + 4.0 * d[1] * d[1] + 3.0 * d[2] * d[2]
}

/// Nächste Palettenfarbe, gewichteter Abstand in sRGB (Grün zählt am meisten).
pub fn nearest(palette: &[[u8; 3]; SIZE], c: [f32; 3]) -> [u8; 3] {
    *palette
        .iter()
        .min_by(|a, b| distance(a, c).total_cmp(&distance(b, c)))
        .expect("Palette ist nicht leer")
}

/// Wie [`nearest`], aber nur unter den Farben der Rampen `ramps`. So kippen Zwischentöne nicht in
/// fremde Rampen (etwa Betongrau nach Stahlblau).
pub fn nearest_in(palette: &[[u8; 3]; SIZE], ramps: &[usize], c: [f32; 3]) -> [u8; 3] {
    *ramps
        .iter()
        .flat_map(|&r| &palette[r * STEPS..(r + 1) * STEPS])
        .min_by(|a, b| distance(a, c).total_cmp(&distance(b, c)))
        .expect("mindestens eine Rampe")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luma(c: [u8; 3]) -> f32 {
        0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32
    }

    #[test]
    fn sixty_four_distinct_colors() {
        let p = all();
        for i in 0..SIZE {
            for j in i + 1..SIZE {
                assert_ne!(p[i], p[j], "Farbe {i} und {j} gleich");
            }
        }
    }

    #[test]
    fn ramps_get_brighter() {
        for r in 0..RAMPS {
            for s in 1..STEPS {
                assert!(luma(color(r * STEPS + s)) > luma(color(r * STEPS + s - 1)));
            }
        }
    }

    #[test]
    fn nearest_in_stays_inside_the_ramps() {
        let p = all();
        let blueish = [120.0, 140.0, 160.0];
        assert!(nearest(&p, blueish)[2] > nearest(&p, blueish)[0]);
        let c = nearest_in(&p, &[NEUTRALGRAU], blueish);
        assert!(p[..STEPS].contains(&c));
    }

    #[test]
    fn nearest_returns_exact_palette_colors() {
        let p = all();
        for c in p {
            assert_eq!(nearest(&p, c.map(|v| v as f32)), c);
        }
    }
}
