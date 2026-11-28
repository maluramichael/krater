//! Die Texturen als Funktionen über (u, v) im Einheitsquadrat, Ergebnis unquantisiert in sRGB.
//! Jede Funktion nutzt nur periodisches Rauschen (Periode 1), daher sind alle Kacheln nahtlos.

use crate::noise::{fbm, rand01, value, value2, worley};
use crate::palette::{ERDBRAUN, NEUTRALGRAU, OCKER, ROST, RUSS, STAHL, WARMGRAU, ramp};
use std::f32::consts::TAU;

pub type TexFn = fn(f32, f32, u32) -> [f32; 3];

/// Eine Textur: Dateiname ohne Endung, Funktion und die Rampen, auf die quantisiert wird.
pub struct Texture {
    pub name: &'static str,
    pub f: TexFn,
    pub ramps: &'static [usize],
}

/// Alle Texturen in der Reihenfolge der Übersicht.
pub const ALL: [Texture; 8] = [
    Texture {
        name: "fels",
        f: fels,
        ramps: &[WARMGRAU],
    },
    Texture {
        name: "geroell",
        f: geroell,
        ramps: &[OCKER, WARMGRAU, ERDBRAUN],
    },
    Texture {
        name: "erde",
        f: erde,
        ramps: &[ERDBRAUN, OCKER],
    },
    Texture {
        name: "beton",
        f: beton,
        ramps: &[NEUTRALGRAU],
    },
    Texture {
        name: "metallplatten",
        f: metallplatten,
        ramps: &[STAHL],
    },
    Texture {
        name: "rost",
        f: rost,
        ramps: &[STAHL, ROST],
    },
    Texture {
        name: "grundgestein",
        f: grundgestein,
        ramps: &[RUSS, NEUTRALGRAU],
    },
    Texture {
        name: "krater",
        f: krater,
        ramps: &[WARMGRAU, RUSS],
    },
];

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
}

/// Feiner Riss: wo ein Rauschfeld nahe null liegt.
fn crack(u: f32, v: f32, period: u32, width: f32, seed: u32) -> bool {
    fbm(u, v, period, 3, seed).abs() < width
}

/// Fels: warmgrau, grobe Flecken, leichte Schichtung, feine dunkle Risse.
pub fn fels(u: f32, v: f32, seed: u32) -> [f32; 3] {
    let n = fbm(u, v, 4, 4, seed);
    let strata = (v * TAU * 3.0 + n * 2.5).sin() * 0.06;
    let mut t = 0.48 + 0.28 * n + strata;
    if crack(u, v, 3, 0.035, seed ^ 0x11) {
        t *= 0.45;
    }
    ramp(WARMGRAU, t)
}

/// Geröll: runde Steine verschiedener Farbe, von links oben beleuchtet, dunkle Fugen aus Erde.
pub fn geroell(u: f32, v: f32, seed: u32) -> [f32; 3] {
    let c = worley(u, v, 7, seed);
    let edge = c.f2 - c.f1;
    if edge < 0.08 {
        return ramp(ERDBRAUN, 0.12 + 0.6 * edge);
    }
    let pick = rand01(c.id, 7, seed);
    let base = 0.35 + 0.4 * rand01(c.id, 3, seed);
    let light = -(c.offset[0] + c.offset[1]) * 0.35;
    let grain = 0.05 * value(u, v, 32, seed ^ 0x22);
    let t = base + light + grain - (0.3 - edge).max(0.0) * 0.4;
    ramp(if pick < 0.5 { OCKER } else { WARMGRAU }, t)
}

/// Erde: braun, fleckig, mit hellen und dunklen Krümeln und kleinen Steinchen.
pub fn erde(u: f32, v: f32, seed: u32) -> [f32; 3] {
    let n = fbm(u, v, 4, 4, seed);
    let mut t = 0.4 + 0.22 * n;
    let speck = value(u, v, 32, seed ^ 0x33);
    if speck > 0.6 {
        t += 0.15;
    } else if speck < -0.6 {
        t -= 0.15;
    }
    let stones = worley(u, v, 10, seed ^ 0x44);
    if stones.f1 < 0.16 && rand01(stones.id, 1, seed) < 0.35 {
        return ramp(OCKER, 0.5 - stones.f1 * 2.0);
    }
    ramp(ERDBRAUN, t)
}

/// Beton: hellgrau, feinkörnig, dunkle Poren, Schalungsfugen alle 32 Pixel (bei Zeile 24 und 56,
/// nicht auf dem Kachelrand).
pub fn beton(u: f32, v: f32, seed: u32) -> [f32; 3] {
    let mut t = 0.62 + 0.07 * fbm(u, v, 8, 3, seed) + 0.03 * value(u, v, 64, seed ^ 0x55);
    if value(u, v, 32, seed ^ 0x66) > 0.72 {
        t -= 0.22;
    }
    let row = (v * 2.0 + 0.25).rem_euclid(1.0);
    if row < 1.0 / 32.0 {
        t -= 0.18;
    } else if row < 2.0 / 32.0 {
        t += 0.05;
    }
    ramp(NEUTRALGRAU, t)
}

/// Platte mit Fase, Nieten und gebürsteter Oberfläche. `local` in [0, 1) innerhalb der Platte.
fn plate(lx: f32, ly: f32, u: f32, v: f32, seed: u32) -> f32 {
    let b = 1.0 / 16.0;
    let mut t = 0.5 + 0.05 * fbm(u, v, 4, 3, seed) + 0.04 * value2(u, v, 4, 64, seed ^ 0x77);
    if lx < b * 0.5 || ly < b * 0.5 {
        return 0.12;
    }
    if lx < b || ly < b {
        t += 0.2;
    } else if lx > 1.0 - b || ly > 1.0 - b {
        t -= 0.22;
    }
    for (rx, ry) in [(0.14, 0.14), (0.86, 0.14), (0.14, 0.86), (0.86, 0.86)] {
        let (dx, dy) = (lx - rx, ly - ry);
        if dx * dx + dy * dy < 0.055 * 0.055 {
            t = if dx + dy < 0.0 { 0.85 } else { 0.3 };
        }
    }
    t
}

/// Metallplatten: 2 x 2 Platten aus Stahl mit Fugen, Fasen und Nieten. Um eine halbe Platte versetzt,
/// damit die Fugen im Inneren der Kachel liegen.
pub fn metallplatten(u: f32, v: f32, seed: u32) -> [f32; 3] {
    let (lx, ly) = ((u * 2.0 + 0.5).rem_euclid(1.0), (v * 2.0 + 0.5).rem_euclid(1.0));
    ramp(STAHL, plate(lx, ly, u, v, seed))
}

/// Rost: eine Stahlplatte, großflächig von Rost überzogen, Laufspuren nach unten, dunkle Löcher.
pub fn rost(u: f32, v: f32, seed: u32) -> [f32; 3] {
    let metal = ramp(
        STAHL,
        plate((u + 0.5).rem_euclid(1.0), (v + 0.5).rem_euclid(1.0), u, v, seed),
    );
    let mask = fbm(u, v, 4, 4, seed ^ 0x88) + 0.35 * value2(u, v, 16, 2, seed ^ 0x99).max(0.0) + 0.15;
    let rust_t = 0.4 + 0.3 * fbm(u, v, 8, 3, seed ^ 0xaa);
    let mut c = mix(metal, ramp(ROST, rust_t), (mask * 4.0).clamp(0.0, 1.0));
    if value(u, v, 32, seed ^ 0xbb) > 0.78 && mask > 0.1 {
        c = ramp(ROST, 0.08);
    }
    c
}

/// Grundgestein: fast schwarz, grobe Blöcke mit dunklen Fugen, helle Adern.
pub fn grundgestein(u: f32, v: f32, seed: u32) -> [f32; 3] {
    let blocks = worley(u, v, 5, seed);
    let mut t = 0.28 + 0.14 * fbm(u, v, 4, 4, seed ^ 0xcc) + 0.08 * (rand01(blocks.id, 2, seed) - 0.5);
    if blocks.f2 - blocks.f1 < 0.05 {
        t = 0.08;
    }
    if crack(u, v, 2, 0.03, seed ^ 0xdd) {
        return ramp(NEUTRALGRAU, 0.38);
    }
    ramp(RUSS, t)
}

/// Krater-Innenseite: frisch gebrochener Fels in flachen Facetten, darüber Ruß aus der Explosion.
pub fn krater(u: f32, v: f32, seed: u32) -> [f32; 3] {
    let facet = worley(u, v, 6, seed);
    let shade = 0.5 + 0.35 * rand01(facet.id, 5, seed);
    let mut rock = ramp(WARMGRAU, shade + 0.03 * value(u, v, 64, seed ^ 0xee));
    if facet.f2 - facet.f1 < 0.06 {
        rock = ramp(WARMGRAU, 0.18);
    }
    let soot = fbm(u, v, 4, 4, seed ^ 0xff) + 0.25;
    let black = ramp(RUSS, 0.12 + 0.2 * (fbm(u, v, 16, 2, seed ^ 0x123) * 0.5 + 0.5));
    mix(rock, black, soot * 2.5)
}
