//! Periodisches Rauschen auf dem Einheitsquadrat: Alles hier wiederholt sich mit Periode 1 in u und v,
//! deshalb sind die Texturen ohne Nachbearbeitung kachelbar.

fn hash(x: u32, y: u32, seed: u32) -> u32 {
    let mut h = x.wrapping_mul(0x8da6_b343) ^ y.wrapping_mul(0xd816_3841) ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^ (h >> 15)
}

/// Zufallswert in [0, 1) aus zwei Ganzzahlen und Seed.
pub fn rand01(x: u32, y: u32, seed: u32) -> f32 {
    (hash(x, y, seed) >> 8) as f32 / (1u32 << 24) as f32
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Wertrauschen in [-1, 1] mit `period` Gitterzellen pro Einheit, periodisch in u und v.
pub fn value(u: f32, v: f32, period: u32, seed: u32) -> f32 {
    value2(u, v, period, period, seed)
}

/// Wie [`value`], aber mit eigener Periode je Achse (gestreckte Streifen).
pub fn value2(u: f32, v: f32, period_u: u32, period_v: u32, seed: u32) -> f32 {
    let (x, y) = (u.rem_euclid(1.0) * period_u as f32, v.rem_euclid(1.0) * period_v as f32);
    let (x0, y0) = (x.floor(), y.floor());
    let (tx, ty) = (smooth(x - x0), smooth(y - y0));
    let (ix, iy) = (x0 as u32 % period_u, y0 as u32 % period_v);
    let (jx, jy) = ((ix + 1) % period_u, (iy + 1) % period_v);
    let l = |a: u32, b: u32| rand01(a, b, seed) * 2.0 - 1.0;
    let top = l(ix, iy) + (l(jx, iy) - l(ix, iy)) * tx;
    let bottom = l(ix, jy) + (l(jx, jy) - l(ix, jy)) * tx;
    top + (bottom - top) * ty
}

/// Oktaven ab `period`, je Oktave doppelte Periode und halbe Amplitude, normiert auf [-1, 1].
pub fn fbm(u: f32, v: f32, period: u32, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut norm) = (0.0, 1.0, 0.0);
    for o in 0..octaves {
        sum += amp * value(u, v, period << o, seed.wrapping_add(o * 101));
        norm += amp;
        amp *= 0.5;
    }
    sum / norm
}

/// Ergebnis der Zellsuche.
#[derive(Debug, Clone, Copy)]
pub struct Cell {
    /// Abstand zum nächsten Zellpunkt (in Zellbreiten).
    pub f1: f32,
    /// Abstand zum zweitnächsten.
    pub f2: f32,
    /// Kennung der nächsten Zelle, stabil über die Kachelgrenze.
    pub id: u32,
    /// Vektor vom nächsten Zellpunkt zum Abfragepunkt (in Zellbreiten).
    pub offset: [f32; 2],
}

/// Worley-Zellen: `cells` x `cells` Zellen pro Einheit, je ein zufälliger Punkt, periodisch.
pub fn worley(u: f32, v: f32, cells: u32, seed: u32) -> Cell {
    let (x, y) = (u.rem_euclid(1.0) * cells as f32, v.rem_euclid(1.0) * cells as f32);
    let (cx, cy) = (x.floor() as i32, y.floor() as i32);
    let n = cells as i32;
    let mut best = Cell {
        f1: f32::INFINITY,
        f2: f32::INFINITY,
        id: 0,
        offset: [0.0; 2],
    };
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (gx, gy) = (cx + dx, cy + dy);
            let (wx, wy) = (gx.rem_euclid(n) as u32, gy.rem_euclid(n) as u32);
            let px = gx as f32 + 0.15 + 0.7 * rand01(wx, wy, seed);
            let py = gy as f32 + 0.15 + 0.7 * rand01(wx, wy, seed ^ 0x5bd1_e995);
            let off = [x - px, y - py];
            let d = (off[0] * off[0] + off[1] * off[1]).sqrt();
            if d < best.f1 {
                best.f2 = best.f1;
                best.f1 = d;
                best.id = wx + wy * cells;
                best.offset = off;
            } else if d < best.f2 {
                best.f2 = d;
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_and_fbm_are_periodic() {
        for i in 0..50 {
            let (u, v) = (i as f32 * 0.037, i as f32 * 0.051);
            assert!((value(u, v, 4, 3) - value(u + 1.0, v - 1.0, 4, 3)).abs() < 1e-4);
            assert!((fbm(u, v, 4, 4, 3) - fbm(u - 1.0, v + 2.0, 4, 4, 3)).abs() < 1e-4);
            assert!((-1.0..=1.0).contains(&fbm(u, v, 4, 4, 3)));
        }
    }

    #[test]
    fn worley_is_periodic_and_continuous_at_the_seam() {
        let a = worley(0.9999, 0.3, 6, 9);
        let b = worley(0.0001, 0.3, 6, 9);
        assert!((a.f1 - b.f1).abs() < 0.01);
        let c = worley(0.25, 0.7, 6, 9);
        let d = worley(1.25, -0.3, 6, 9);
        assert_eq!(c.id, d.id);
        assert!(c.f1 <= c.f2);
    }
}
