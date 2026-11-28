//! Deterministisches 2D-Wertrauschen mit Oktaven (fBm), ohne Abhängigkeit. Für Testgelände und später Kraterformen.

fn hash(x: i32, y: i32, seed: u32) -> u32 {
    let mut h =
        (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^ (h >> 15)
}

/// Gitterwert in [-1, 1].
fn lattice(x: i32, y: i32, seed: u32) -> f32 {
    (hash(x, y, seed) & 0xffff) as f32 / 32767.5 - 1.0
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Wertrauschen in [-1, 1], stetig, Gitterabstand 1.
pub fn value2(x: f32, y: f32, seed: u32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (ix, iy) = (x0 as i32, y0 as i32);
    let (tx, ty) = (smooth(x - x0), smooth(y - y0));
    let a = lattice(ix, iy, seed);
    let b = lattice(ix + 1, iy, seed);
    let c = lattice(ix, iy + 1, seed);
    let d = lattice(ix + 1, iy + 1, seed);
    let top = a + (b - a) * tx;
    let bottom = c + (d - c) * tx;
    top + (bottom - top) * ty
}

fn hash3(x: i32, y: i32, z: i32, seed: u32) -> f32 {
    let h = hash(
        x,
        y.wrapping_add(z.wrapping_mul(0x01b8_73a5)),
        seed ^ (z as u32).wrapping_mul(0x9e37_79b9),
    );
    (h & 0xffff) as f32 / 32767.5 - 1.0
}

/// 3D-Wertrauschen in [-1, 1], stetig, Gitterabstand 1. Für Kraterformen.
pub fn value3(p: glam::Vec3, seed: u32) -> f32 {
    let b = p.floor();
    let t = (p - b).to_array().map(smooth);
    let i = b.as_ivec3();
    let mut acc = 0.0;
    for k in 0..8 {
        let (dx, dy, dz) = (k & 1, (k >> 1) & 1, (k >> 2) & 1);
        let w = (if dx == 1 { t[0] } else { 1.0 - t[0] })
            * (if dy == 1 { t[1] } else { 1.0 - t[1] })
            * (if dz == 1 { t[2] } else { 1.0 - t[2] });
        acc += w * hash3(i.x + dx, i.y + dy, i.z + dz, seed);
    }
    acc
}

/// Zwei Oktaven 3D-Wertrauschen, normiert auf [-1, 1].
pub fn fbm3(p: glam::Vec3, seed: u32) -> f32 {
    (value3(p, seed) + 0.5 * value3(p * 2.0, seed.wrapping_add(1))) / 1.5
}

/// Summe von `octaves` Oktaven (Frequenz mal 2, Amplitude mal 0,5), normiert auf [-1, 1].
pub fn fbm2(x: f32, y: f32, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut freq, mut norm) = (0.0, 1.0, 1.0, 0.0);
    for o in 0..octaves {
        sum += amp * value2(x * freq, y * freq, seed.wrapping_add(o));
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    sum / norm
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_and_in_range() {
        for i in 0..500 {
            let (x, y) = (i as f32 * 0.37 - 50.0, i as f32 * 0.91 - 120.0);
            let v = fbm2(x, y, 4, 7);
            assert_eq!(v, fbm2(x, y, 4, 7));
            assert!((-1.0..=1.0).contains(&v));
        }
    }

    #[test]
    fn continuous_across_lattice_lines() {
        for i in -5..5 {
            let x = i as f32;
            let left = value2(x - 1e-4, 0.3, 1);
            let right = value2(x + 1e-4, 0.3, 1);
            assert!((left - right).abs() < 1e-2);
        }
    }

    #[test]
    fn value3_is_continuous_and_in_range() {
        for i in 0..300 {
            let p = glam::Vec3::new(i as f32 * 0.13 - 7.0, i as f32 * 0.07, -(i as f32) * 0.11);
            let v = fbm3(p, 4);
            assert!((-1.0..=1.0).contains(&v));
            assert!((value3(p, 4) - value3(p + glam::Vec3::splat(1e-4), 4)).abs() < 1e-2);
        }
    }

    #[test]
    fn seed_changes_result() {
        assert_ne!(value2(0.5, 0.5, 1), value2(0.5, 0.5, 2));
    }
}
