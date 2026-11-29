//! Partikel als Billboards: Explosionsblitz, Feuer, Rauch, Staub, Funken, Mündungsfeuer. Kein
//! Alpha-Blending: Transparenz entsteht im Shader als Raster (Screen-Door mit Bayer 4x4), die Farben
//! landen wie alles andere im Post-Pass auf der Palette. Leuchtende Farben bleiben unter 1, sonst werden
//! sie in der Palette weiß.

use crate::camera::FlyCamera;
use crate::mesh::{Mesh, Vertex};
use glam::Vec3;

/// Material-ID für leuchtende Partikel (unbeleuchtet), muss zu `scene.wgsl` passen.
pub const MAT_GLOW: u32 = 100;
/// Material-ID für beleuchtete Partikel (Rauch, Staub).
pub const MAT_SMOKE: u32 = 101;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Particle {
    pub position: Vec3,
    pub velocity: Vec3,
    pub age: f32,
    pub life: f32,
    /// Halbe Kantenlänge am Anfang und am Ende.
    pub size: [f32; 2],
    /// Farbe am Anfang und am Ende (linear).
    pub color: [[f32; 3]; 2],
    /// Deckung am Anfang und am Ende (0 bis 1).
    pub alpha: [f32; 2],
    /// Beschleunigung nach unten (negativ: steigt auf).
    pub gravity: f32,
    /// Luftwiderstand pro Sekunde.
    pub drag: f32,
    pub glow: bool,
}

impl Particle {
    /// Fortschritt 0 bis 1 über die Lebenszeit.
    pub fn t(&self) -> f32 {
        (self.age / self.life).clamp(0.0, 1.0)
    }

    pub fn current_size(&self) -> f32 {
        lerp(self.size[0], self.size[1], self.t())
    }

    pub fn current_alpha(&self) -> f32 {
        lerp(self.alpha[0], self.alpha[1], self.t())
    }

    pub fn current_color(&self) -> [f32; 3] {
        let t = self.t();
        [0, 1, 2].map(|i| lerp(self.color[0][i], self.color[1][i], t))
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[derive(Debug, Clone)]
pub struct Particles {
    pub list: Vec<Particle>,
    rng: u32,
}

impl Default for Particles {
    fn default() -> Self {
        Self {
            list: Vec::new(),
            rng: 0x1234_5679,
        }
    }
}

/// Höchstens so viele Partikel, darüber fallen neue weg.
pub const MAX_PARTICLES: usize = 4000;

impl Particles {
    fn random(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    fn random_dir(&mut self) -> Vec3 {
        loop {
            let v = Vec3::new(self.random(), self.random(), self.random()) * 2.0 - Vec3::ONE;
            let l = v.length_squared();
            if l > 0.01 && l <= 1.0 {
                return v / l.sqrt();
            }
        }
    }

    fn push(&mut self, p: Particle) {
        if self.list.len() < MAX_PARTICLES {
            self.list.push(p);
        }
    }

    /// Explosion mit Krater `radius` bei `at`, `out` zeigt aus der Oberfläche heraus: Blitz, Feuerball,
    /// Rauch, Staub.
    pub fn explosion(&mut self, at: Vec3, radius: f32, out: Vec3) {
        let at = at + out * 0.3;
        let p = Particle {
            position: at,
            velocity: Vec3::ZERO,
            age: 0.0,
            life: 0.12,
            size: [radius * 0.45, radius * 0.7],
            color: [[1.0, 0.8, 0.4], [0.9, 0.35, 0.05]],
            alpha: [1.0, 0.6],
            gravity: 0.0,
            drag: 0.0,
            glow: true,
        };
        self.push(p);
        let fire = (radius * 12.0) as usize + 8;
        for _ in 0..fire {
            let d = (self.random_dir() + out).normalize_or_zero();
            let s = 0.3 + self.random() * 0.35;
            let p = Particle {
                position: at + d * radius * 0.2,
                velocity: d * radius * (2.0 + self.random() * 3.0),
                age: 0.0,
                life: 0.25 + self.random() * 0.25,
                size: [radius * s * 0.6, radius * s],
                color: [[0.95, 0.42, 0.06], [0.35, 0.05, 0.01]],
                alpha: [1.0, 0.2],
                gravity: -2.0,
                drag: 3.0,
                glow: true,
            };
            self.push(p);
        }
        let smoke = (radius * 6.0) as usize + 4;
        for _ in 0..smoke {
            let d = (self.random_dir() + out * 0.8).normalize_or_zero();
            let grey = 0.18 + self.random() * 0.1;
            let p = Particle {
                position: at + d * radius * 0.4,
                velocity: d * radius * (0.6 + self.random()) + Vec3::Y * 0.6,
                age: 0.0,
                life: 1.6 + self.random() * 1.4,
                size: [radius * 0.15, radius * (0.4 + self.random() * 0.25)],
                color: [[grey * 0.8, grey * 0.75, grey * 0.7], [grey, grey, grey]],
                alpha: [0.9, 0.0],
                gravity: -0.8,
                drag: 1.5,
                glow: false,
            };
            self.push(p);
        }
        let dust = (radius * 10.0) as usize + 6;
        for _ in 0..dust {
            let d = (self.random_dir() + out * 1.5).normalize_or_zero();
            let p = Particle {
                position: at,
                velocity: d * (3.0 + self.random() * 5.0),
                age: 0.0,
                life: 0.6 + self.random() * 0.6,
                size: [0.05, 0.12],
                color: [[0.42, 0.36, 0.28], [0.30, 0.27, 0.22]],
                alpha: [1.0, 0.3],
                gravity: 9.0,
                drag: 1.0,
                glow: false,
            };
            self.push(p);
        }
    }

    /// Funken mit Schwerkraft, nach oben gestreut.
    pub fn sparks(&mut self, at: Vec3, n: usize, speed: f32) {
        for _ in 0..n {
            let d = Vec3::new(self.random() - 0.5, self.random() * 0.8, self.random() - 0.5).normalize_or_zero();
            let v = d * speed * (0.5 + self.random());
            let life = 0.2 + self.random() * 0.25;
            let p = Particle {
                position: at,
                velocity: v,
                age: 0.0,
                life,
                size: [0.035, 0.015],
                color: [[1.0, 0.6, 0.15], [0.6, 0.12, 0.02]],
                alpha: [1.0, 1.0],
                gravity: 20.0,
                drag: 0.0,
                glow: true,
            };
            self.push(p);
        }
    }

    /// Staubwolke am Treffer (Kerbe, Bohrer).
    pub fn puff(&mut self, at: Vec3, n: usize) {
        for _ in 0..n {
            let d = self.random_dir();
            let p = Particle {
                position: at,
                velocity: d * 0.6 + Vec3::Y * 0.3,
                age: 0.0,
                life: 0.5 + self.random() * 0.4,
                size: [0.06, 0.22],
                color: [[0.35, 0.32, 0.27], [0.35, 0.33, 0.30]],
                alpha: [0.8, 0.0],
                gravity: -0.3,
                drag: 2.0,
                glow: false,
            };
            self.push(p);
        }
    }

    /// Große Staubwolke, wo ein Trümmerkörper aufschlägt: flach nach außen, langsam, wächst. `size` ist
    /// etwa der Hüllradius des Körpers.
    pub fn dust(&mut self, at: Vec3, size: f32) {
        let n = (size * 10.0).clamp(6.0, 40.0) as usize;
        for _ in 0..n {
            let d = self.random_dir();
            let flat = Vec3::new(d.x, d.y.abs() * 0.3, d.z);
            let p = Particle {
                position: at + flat * (size * 0.5),
                velocity: flat * (1.5 + size) + Vec3::Y * 0.4,
                age: 0.0,
                life: 1.2 + self.random() * 1.0,
                size: [0.2 * size.max(0.6), 0.7 * size.max(0.6)],
                color: [[0.38, 0.35, 0.30], [0.40, 0.38, 0.34]],
                alpha: [0.85, 0.0],
                gravity: -0.2,
                drag: 1.8,
                glow: false,
            };
            self.push(p);
        }
    }

    pub fn tick(&mut self, dt: f32) {
        for p in &mut self.list {
            p.velocity.y -= p.gravity * dt;
            p.velocity *= (1.0 - p.drag * dt).max(0.0);
            p.position += p.velocity * dt;
            p.age += dt;
        }
        self.list.retain(|p| p.age < p.life);
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Billboards zur Kamera. Die Deckung steckt im AO-Feld des Eckpunkts.
    pub fn mesh(&self, view: &FlyCamera) -> Mesh {
        let mut m = Mesh::default();
        let f = view.forward();
        let r = view.right();
        let u = r.cross(f).normalize();
        for p in &self.list {
            billboard(
                &mut m,
                p.position,
                p.current_size(),
                r,
                u,
                -f,
                p.current_color(),
                p.current_alpha(),
                p.glow,
            );
        }
        m
    }
}

/// Quadrat um `center` in der Ebene von `r` und `u`, Normale `n` (zur Kamera).
#[allow(clippy::too_many_arguments)]
pub fn billboard(
    m: &mut Mesh,
    center: Vec3,
    half: f32,
    r: Vec3,
    u: Vec3,
    n: Vec3,
    color: [f32; 3],
    alpha: f32,
    glow: bool,
) {
    let base = m.vertices.len() as u32;
    let material = if glow { MAT_GLOW } else { MAT_SMOKE };
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        m.vertices.push(Vertex {
            position: (center + (r * x + u * y) * half).to_array(),
            normal: n.to_array(),
            color,
            material,
            ao: alpha,
        });
    }
    m.indices
        .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explosion_lives_grows_fades_and_dies() {
        let mut p = Particles::default();
        p.explosion(Vec3::new(0.0, 1.0, 0.0), 2.0, Vec3::Y);
        let n = p.len();
        assert!(n > 40, "zu wenige Partikel: {n}");
        let flash = p.list[0];
        assert!(flash.glow && flash.life < 0.2);
        let view = FlyCamera::new(Vec3::new(0.0, 1.0, 5.0), 0.0, 0.0);
        let m = p.mesh(&view);
        assert_eq!(m.vertices.len(), n * 4);
        assert_eq!(m.indices.len(), n * 6);
        // Billboards zeigen zur Kamera.
        assert!(Vec3::from(m.vertices[0].normal).dot(Vec3::Z) > 0.99);

        let smoke_size = |p: &Particles| {
            p.list
                .iter()
                .find(|q| !q.glow && q.size[1] > 0.5)
                .map(|q| q.current_size())
        };
        let s0 = smoke_size(&p).unwrap();
        for _ in 0..30 {
            p.tick(1.0 / 60.0);
        }
        assert!(p.len() < n, "Blitz und Feuer müssen nach 0,5 s weg sein");
        assert!(p.list.iter().all(|q| q.age < q.life));
        let s1 = smoke_size(&p).unwrap();
        assert!(s1 > s0, "Rauch wächst: {s0} -> {s1}");
        assert!(p.list.iter().all(|q| q.current_alpha() <= q.alpha[0]));
        for _ in 0..240 {
            p.tick(1.0 / 60.0);
        }
        assert!(p.is_empty(), "nach 4,5 s lebt noch etwas: {}", p.len());
    }

    #[test]
    fn sparks_fall_and_cap_holds() {
        let mut p = Particles::default();
        p.sparks(Vec3::ZERO, 10, 5.0);
        for _ in 0..12 {
            p.tick(1.0 / 60.0);
        }
        assert!(p.list.iter().all(|q| q.velocity.y < 5.0));
        for _ in 0..1000 {
            p.explosion(Vec3::ZERO, 4.0, Vec3::Y);
        }
        assert_eq!(p.len(), MAX_PARTICLES);
    }
}
