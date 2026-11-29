//! Waffen: Sturmgewehr (Hitscan, Kerben), Raketenwerfer (Projektil, Krater 2 m, Splash, Rückstoß),
//! Haftladung (Ballistik, klebt, Fernzündung, Krater 4 m), Bohrer (Tunnel mit 1,2 m Durchmesser).
//!
//! Alles läuft im festen Takt in [`Weapons::tick`] und arbeitet direkt auf dem SDF der Welt. Für die
//! Darstellung liefert das Modul Meshes (Viewmodel, Projektile), Partikel, Blitzlichter und ein HUD-Bild,
//! für den Ton Sound-Ereignisse.

use crate::audio::{Sfx, SoundEvent};
use crate::camera::FlyCamera;
use crate::crater::{CarveResult, CarveStyle};
use crate::font;
use crate::lighting::PointLight;
use crate::mesh::Mesh;
use crate::particles::{self, Particles};
use crate::player::Player;
use crate::world::{Sampler, World};
use glam::Vec3;
use image::RgbaImage;

pub const GRAVITY: f32 = 20.0;
pub const ROCKET_SPEED: f32 = 25.0;
pub const ROCKET_CRATER_M: f32 = 2.0;
pub const ROCKET_PUSH: f32 = 12.0;
pub const CHARGE_CRATER_M: f32 = 4.0;
pub const CHARGE_PUSH: f32 = 16.0;
/// Abstand zwischen den Haftladungen beim Fernzünden (Sekunden).
pub const CHARGE_RIPPLE_S: f32 = 0.06;
pub const CHARGE_THROW: f32 = 12.0;
pub const MAX_CHARGES: usize = 10;
pub const RIFLE_NICK_M: f32 = 0.3;
pub const RIFLE_SPREAD_DEG: f32 = 1.5;
pub const RIFLE_RANGE: f32 = 150.0;
pub const DRILL_RADIUS: f32 = 0.6;
pub const DRILL_REACH: f32 = 2.2;
pub const DRILL_INTERVAL: f32 = 0.05;
/// Größte Strecke pro Substep eines Projektils.
const PROJECTILE_SUBSTEP: f32 = 0.1;
/// Abstand zur Oberfläche, ab dem Rakete und Ladung als aufgeschlagen gelten.
const IMPACT_DIST: f32 = 0.12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeaponKind {
    Sturmgewehr,
    Raketenwerfer,
    Haftladung,
    Bohrer,
}

impl WeaponKind {
    pub const ALL: [WeaponKind; 4] = [
        WeaponKind::Sturmgewehr,
        WeaponKind::Raketenwerfer,
        WeaponKind::Haftladung,
        WeaponKind::Bohrer,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    /// Anzeige im HUD.
    pub fn name(self) -> &'static str {
        match self {
            WeaponKind::Sturmgewehr => "STURMGEWEHR",
            WeaponKind::Raketenwerfer => "RAKETENWERFER",
            WeaponKind::Haftladung => "HAFTLADUNG",
            WeaponKind::Bohrer => "BOHRER",
        }
    }

    pub fn start_ammo(self) -> u32 {
        match self {
            WeaponKind::Sturmgewehr => 150,
            WeaponKind::Raketenwerfer => 12,
            WeaponKind::Haftladung => 8,
            WeaponKind::Bohrer => 200,
        }
    }

    /// Sekunden zwischen zwei Schüssen.
    pub fn cooldown(self) -> f32 {
        match self {
            WeaponKind::Sturmgewehr => 0.1,
            WeaponKind::Raketenwerfer => 0.8,
            WeaponKind::Haftladung => 0.4,
            WeaponKind::Bohrer => DRILL_INTERVAL,
        }
    }
}

/// Eingabe für einen Tick. `fire` gehalten, `detonate` nur im Tick des Drückens.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WeaponInput {
    pub fire: bool,
    pub detonate: bool,
    pub select: Option<WeaponKind>,
    /// Mausrad: +1 nächste, -1 vorige Waffe.
    pub cycle: i32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rocket {
    pub position: Vec3,
    pub velocity: Vec3,
    pub age: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Charge {
    pub position: Vec3,
    pub velocity: Vec3,
    pub stuck: bool,
    /// Restzeit nach dem Fernzünden, `None` solange nicht gezündet.
    pub fuse: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Flash {
    position: Vec3,
    color: Vec3,
    radius: f32,
    age: f32,
    life: f32,
}

#[derive(Debug, Clone)]
pub struct Weapons {
    pub current: WeaponKind,
    pub ammo: [u32; 4],
    pub rockets: Vec<Rocket>,
    pub charges: Vec<Charge>,
    cooldown: f32,
    /// Funken, Staub und Explosionen.
    pub effects: Particles,
    /// Sounds seit dem letzten Abholen.
    pub sounds: Vec<SoundEvent>,
    flashes: Vec<Flash>,
    /// Mündungsfeuer, Restzeit in Sekunden.
    muzzle: f32,
    rng: u32,
    seed: u32,
    /// Rückstoß des Viewmodels, 1 direkt nach dem Schuss, klingt ab.
    kick: f32,
    /// Laufzeit für Animationen (Bohrerspitze).
    time: f32,
    drilling: bool,
    /// Kugeln (Mitte, Radius), an denen Gewehrkugeln und Raketen vor dem Terrain hängen bleiben
    /// (Sprengfässer). Setzt das Spiel vor jedem Tick.
    pub blockers: Vec<(Vec3, f32)>,
    /// Indizes in `blockers`, die das Gewehr in diesem Tick getroffen hat.
    pub blocker_hits: Vec<usize>,
}

impl Default for Weapons {
    fn default() -> Self {
        Self::new(1)
    }
}

/// Splash-Reichweite eines Kraters mit Radius `r`.
pub fn splash_radius(r: f32) -> f32 {
    r * 2.0 + 1.5
}

impl Weapons {
    pub fn new(seed: u32) -> Self {
        Self {
            current: WeaponKind::Sturmgewehr,
            ammo: WeaponKind::ALL.map(WeaponKind::start_ammo),
            rockets: Vec::new(),
            charges: Vec::new(),
            cooldown: 0.0,
            effects: Particles::default(),
            sounds: Vec::new(),
            flashes: Vec::new(),
            muzzle: 0.0,
            rng: seed.max(1),
            seed: seed.wrapping_mul(7919),
            kick: 0.0,
            time: 0.0,
            drilling: false,
            blockers: Vec::new(),
            blocker_hits: Vec::new(),
        }
    }

    pub fn ammo(&self, kind: WeaponKind) -> u32 {
        self.ammo[kind.index()]
    }

    /// Munition aller Waffen bis zum Startwert auffüllen. `false`, wenn schon alles voll war.
    pub fn refill(&mut self) -> bool {
        let mut changed = false;
        for k in WeaponKind::ALL {
            let full = k.start_ammo();
            if self.ammo[k.index()] < full {
                self.ammo[k.index()] = full;
                changed = true;
            }
        }
        changed
    }

    /// Xorshift, deterministisch, Werte in [0, 1).
    fn random(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    fn next_seed(&mut self) -> u32 {
        self.seed = self.seed.wrapping_add(1);
        self.seed
    }

    /// Richtung mit Streuung bis `deg` Grad um `dir`.
    fn spread(&mut self, view: &FlyCamera, deg: f32) -> Vec3 {
        let a = self.random() * std::f32::consts::TAU;
        let r = self.random().sqrt() * deg.to_radians().tan();
        (view.forward() + view.right() * (a.cos() * r) + up_of(view) * (a.sin() * r)).normalize()
    }

    fn burst(&mut self, at: Vec3, n: usize, speed: f32) {
        self.effects.sparks(at, n, speed);
    }

    fn sound(&mut self, sfx: Sfx, position: Vec3) {
        self.sounds.push(SoundEvent { sfx, position });
    }

    /// Mündungsfeuer: kurz im Viewmodel und als Licht.
    fn muzzle_flash(&mut self, at: Vec3, time: f32) {
        self.muzzle = time;
        self.flashes.push(Flash {
            position: at,
            color: Vec3::new(1.6, 1.1, 0.5),
            radius: 5.0,
            age: 0.0,
            life: time,
        });
    }

    /// Explosion: Krater, Splash mit Rückstoß auf den Spieler, Blitz, Funken.
    pub(crate) fn explode(
        &mut self,
        world: &mut World,
        player: &mut Player,
        at: Vec3,
        radius: f32,
        push: f32,
    ) -> CarveResult {
        let seed = self.next_seed();
        let result = world.carve(at, radius, seed);
        let center = player.position + Vec3::Y * (player.height * 0.5);
        let reach = splash_radius(radius);
        let d = center.distance(at);
        if d < reach {
            let dir = (center - at).try_normalize().unwrap_or(Vec3::Y);
            player.velocity += dir * push * (1.0 - d / reach);
            if player.velocity.y > 0.0 {
                player.on_ground = false;
            }
        }
        self.flashes.push(Flash {
            position: at,
            color: Vec3::new(2.2, 1.2, 0.45),
            radius: radius * 4.0,
            age: 0.0,
            life: 0.25,
        });
        self.burst(at, 16, 9.0);
        result
    }

    /// Ein Tick: Waffenwahl, Feuern, Projektile, Effekte. Liefert alle Abträge (für das Neu-Meshen).
    pub fn tick(
        &mut self,
        world: &mut World,
        player: &mut Player,
        view: &FlyCamera,
        input: &WeaponInput,
        dt: f32,
    ) -> Vec<CarveResult> {
        let mut out = Vec::new();
        self.time += dt;
        self.kick = (self.kick - dt * 6.0).max(0.0);
        self.cooldown -= dt;

        self.muzzle = (self.muzzle - dt).max(0.0);

        let eye = view.position;
        let fwd = view.forward();
        let before = self.current;
        if let Some(k) = input.select {
            self.current = k;
        }
        if input.cycle != 0 {
            let i = (self.current.index() as i32 + input.cycle).rem_euclid(4) as usize;
            self.current = WeaponKind::ALL[i];
        }
        if self.current != before {
            self.sound(Sfx::Klick, eye);
        }
        self.drilling = false;
        if input.fire && self.cooldown <= 0.0 && self.ammo(self.current) > 0 {
            let kind = self.current;
            match kind {
                WeaponKind::Sturmgewehr => {
                    self.ammo[kind.index()] -= 1;
                    self.kick = 1.0;
                    self.sound(Sfx::Schuss, eye);
                    self.muzzle_flash(eye + fwd * 0.9, 0.05);
                    let dir = self.spread(view, RIFLE_SPREAD_DEG);
                    let wall = world.raycast(eye, dir, RIFLE_RANGE);
                    let wall_t = wall.map_or(RIFLE_RANGE, |h| h.distance(eye));
                    if let Some((i, t)) = crate::props::ray_spheres(eye, dir, &self.blockers, wall_t) {
                        self.blocker_hits.push(i);
                        self.burst(eye + dir * (t - 0.05), 6, 5.0);
                    } else if let Some(hit) = wall {
                        let seed = self.next_seed();
                        out.push(world.carve_with(hit, RIFLE_NICK_M, seed, CarveStyle::ROUND));
                        self.burst(hit - dir * 0.05, 6, 5.0);
                        self.effects.puff(hit - dir * 0.1, 2);
                    }
                }
                WeaponKind::Raketenwerfer => {
                    self.ammo[kind.index()] -= 1;
                    self.kick = 1.0;
                    self.sound(Sfx::Rakete, eye);
                    self.muzzle_flash(eye + fwd * 1.0, 0.08);
                    self.rockets.push(Rocket {
                        position: eye + fwd * 0.5,
                        velocity: fwd * ROCKET_SPEED,
                        age: 0.0,
                    });
                }
                WeaponKind::Haftladung => {
                    if self.charges.len() < MAX_CHARGES {
                        self.ammo[kind.index()] -= 1;
                        self.kick = 0.6;
                        self.sound(Sfx::Klick, eye);
                        self.charges.push(Charge {
                            position: eye + fwd * 0.4,
                            velocity: fwd * CHARGE_THROW + Vec3::Y * 2.5 + player.velocity * 0.5,
                            stuck: false,
                            fuse: None,
                        });
                    }
                }
                WeaponKind::Bohrer => {
                    self.drilling = true;
                    if let Some(hit) = world.raycast(eye, fwd, DRILL_REACH) {
                        self.ammo[kind.index()] -= 1;
                        let seed = self.next_seed();
                        out.push(world.carve_with(hit + fwd * 0.25, DRILL_RADIUS, seed, CarveStyle::ROUND));
                        self.burst(hit - fwd * 0.1, 2, 4.0);
                        self.effects.puff(hit - fwd * 0.2, 1);
                    }
                }
            }
            self.cooldown = kind.cooldown();
        } else if input.fire && self.cooldown <= 0.0 && self.ammo(self.current) == 0 {
            // Leer: Klicken, nicht in jedem Tick.
            self.sound(Sfx::Klick, eye);
            self.cooldown = 0.3;
        } else if input.fire && self.current == WeaponKind::Bohrer && self.ammo(WeaponKind::Bohrer) > 0 {
            self.drilling = true;
        }

        // Fernzünden: Die Ladungen gehen in der Reihenfolge des Werfens im Abstand von CHARGE_RIPPLE_S
        // hoch, die erste sofort. Das verteilt die Krater auf mehrere Ticks (K-25).
        if input.detonate {
            let mut k = 0.0;
            for c in self.charges.iter_mut().filter(|c| c.fuse.is_none()) {
                c.fuse = Some(k * CHARGE_RIPPLE_S);
                k += 1.0;
            }
        }
        let mut i = 0;
        while i < self.charges.len() {
            let due = self.charges[i].fuse.is_some_and(|f| f <= 0.0);
            if due {
                let c = self.charges.remove(i);
                out.push(self.explode(world, player, c.position, CHARGE_CRATER_M, CHARGE_PUSH));
            } else {
                if let Some(f) = &mut self.charges[i].fuse {
                    *f -= dt;
                }
                i += 1;
            }
        }

        // Raketen: geradeaus in Substeps, Aufschlag, wenn die Oberfläche nah ist.
        let rockets = std::mem::take(&mut self.rockets);
        for mut r in rockets {
            r.age += dt;
            let impact = {
                let mut s = Sampler::new(world);
                let delta = r.velocity * dt;
                let steps = (delta.length() / PROJECTILE_SUBSTEP).ceil().max(1.0) as usize;
                let mut hit = None;
                for _ in 0..steps {
                    r.position += delta / steps as f32;
                    let blocked = self.blockers.iter().any(|&(c, rad)| c.distance(r.position) < rad);
                    if blocked || s.sample(r.position) < IMPACT_DIST {
                        hit = Some(r.position);
                        break;
                    }
                }
                hit
            };
            match impact {
                Some(at) => out.push(self.explode(world, player, at, ROCKET_CRATER_M, ROCKET_PUSH)),
                None if r.age < 6.0 => self.rockets.push(r),
                None => {}
            }
        }

        // Haftladungen: Wurfparabel, kleben beim ersten Kontakt.
        {
            let mut s = Sampler::new(world);
            for c in self.charges.iter_mut().filter(|c| !c.stuck) {
                c.velocity.y -= GRAVITY * dt;
                let delta = c.velocity * dt;
                let steps = (delta.length() / PROJECTILE_SUBSTEP).ceil().max(1.0) as usize;
                for _ in 0..steps {
                    let next = c.position + delta / steps as f32;
                    if s.sample(next) < IMPACT_DIST {
                        c.stuck = true;
                        c.velocity = Vec3::ZERO;
                        break;
                    }
                    c.position = next;
                }
            }
        }

        self.effects.tick(dt);
        for f in &mut self.flashes {
            f.age += dt;
        }
        self.flashes.retain(|f| f.age < f.life);
        out
    }

    /// Blitzlichter der Explosionen, klingen über ihre Lebenszeit ab.
    pub fn lights(&self) -> Vec<PointLight> {
        self.flashes
            .iter()
            .map(|f| PointLight {
                position: f.position,
                color: f.color * (1.0 - f.age / f.life),
                radius: f.radius,
            })
            .collect()
    }

    /// Wird gerade gebohrt (für die Bohrer-Schleife im Ton)?
    pub fn drilling(&self) -> bool {
        self.drilling
    }

    /// Projektile in Weltkoordinaten (werden von Wänden verdeckt). Partikel kommen aus `effects`.
    pub fn world_mesh(&self) -> Mesh {
        let mut m = Mesh::default();
        let axes = [Vec3::X, Vec3::Y, Vec3::Z];
        for r in &self.rockets {
            let f = r.velocity.normalize_or_zero();
            let (right, up) = basis(f);
            m.push_oriented_box(
                r.position,
                Vec3::new(0.06, 0.06, 0.22),
                [right, up, -f],
                [0.35, 0.38, 0.30],
            );
            m.push_oriented_box(
                r.position - f * 0.28,
                Vec3::splat(0.07),
                [right, up, -f],
                [3.0, 1.6, 0.4],
            );
        }
        for c in &self.charges {
            m.push_oriented_box(c.position, Vec3::new(0.12, 0.07, 0.12), axes, [0.30, 0.28, 0.24]);
            let blink = if (self.time * 4.0).fract() < 0.5 {
                [3.0, 0.2, 0.1]
            } else {
                [0.4, 0.05, 0.05]
            };
            m.push_oriented_box(c.position + Vec3::Y * 0.08, Vec3::splat(0.025), axes, blink);
        }
        m
    }

    /// Viewmodel der aktuellen Waffe, vor der Kamera. Wird in einem eigenen Pass ohne Tiefe der Welt
    /// gezeichnet und steckt deshalb nie in der Wand.
    pub fn view_mesh(&self, view: &FlyCamera) -> Mesh {
        let mut m = Mesh::default();
        let (f, r, u) = (view.forward(), view.right(), up_of(view));
        let axes = [r, u, -f];
        let back = 0.06 * self.kick;
        let at = |x: f32, y: f32, z: f32| view.position + r * x + u * y + f * (z - back);
        let steel = [0.16, 0.18, 0.20];
        let dark = [0.06, 0.06, 0.07];
        match self.current {
            WeaponKind::Sturmgewehr => {
                m.push_oriented_box(at(0.22, -0.2, 0.45), Vec3::new(0.035, 0.05, 0.24), axes, steel);
                m.push_oriented_box(at(0.22, -0.29, 0.42), Vec3::new(0.025, 0.06, 0.035), axes, dark);
                m.push_oriented_box(at(0.22, -0.18, 0.76), Vec3::new(0.014, 0.014, 0.1), axes, dark);
                m.push_oriented_box(at(0.22, -0.14, 0.40), Vec3::new(0.012, 0.012, 0.05), axes, dark);
            }
            WeaponKind::Raketenwerfer => {
                m.push_oriented_box(
                    at(0.26, -0.19, 0.52),
                    Vec3::new(0.075, 0.075, 0.36),
                    axes,
                    [0.22, 0.25, 0.15],
                );
                m.push_oriented_box(at(0.26, -0.19, 0.89), Vec3::new(0.085, 0.085, 0.02), axes, dark);
                m.push_oriented_box(at(0.26, -0.3, 0.38), Vec3::new(0.025, 0.06, 0.03), axes, dark);
            }
            WeaponKind::Haftladung => {
                m.push_oriented_box(
                    at(0.24, -0.24, 0.5),
                    Vec3::new(0.08, 0.05, 0.1),
                    axes,
                    [0.30, 0.28, 0.24],
                );
                m.push_oriented_box(
                    at(0.24, -0.18, 0.5),
                    Vec3::new(0.02, 0.012, 0.02),
                    axes,
                    [3.0, 0.2, 0.1],
                );
            }
            WeaponKind::Bohrer => {
                m.push_oriented_box(
                    at(0.22, -0.22, 0.42),
                    Vec3::new(0.07, 0.07, 0.18),
                    axes,
                    [0.55, 0.42, 0.12],
                );
                // Spitze aus drei kleiner werdenden Scheiben, dreht sich beim Bohren.
                let spin = if self.drilling { self.time * 30.0 } else { 0.0 };
                let (s, c) = spin.sin_cos();
                let rr = r * c + u * s;
                let uu = u * c - r * s;
                for (i, (z, h)) in [(0.66, 0.05), (0.74, 0.035), (0.81, 0.02)].into_iter().enumerate() {
                    let col = if i % 2 == 0 { steel } else { [0.35, 0.36, 0.38] };
                    m.push_oriented_box(at(0.22, -0.22, z), Vec3::new(h, h, 0.04), [rr, uu, -f], col);
                }
            }
        }
        if self.muzzle > 0.0 {
            let tip = match self.current {
                WeaponKind::Raketenwerfer => at(0.26, -0.19, 0.98),
                _ => at(0.22, -0.18, 0.9),
            };
            let size = if self.current == WeaponKind::Raketenwerfer {
                0.09
            } else {
                0.05
            };
            // Quadrat plus um 45 Grad gedrehtes Quadrat ergibt einen achtzackigen Stern.
            let (dr, du) = (
                (r + u) * std::f32::consts::FRAC_1_SQRT_2,
                (u - r) * std::f32::consts::FRAC_1_SQRT_2,
            );
            particles::billboard(&mut m, tip, size, r, u, -f, [1.0, 0.5, 0.08], 0.75, true);
            particles::billboard(
                &mut m,
                tip - f * 0.005,
                size * 0.8,
                dr,
                du,
                -f,
                [1.0, 0.8, 0.35],
                1.0,
                true,
            );
        }
        m
    }

    /// HUD in interner Auflösung: Fadenkreuz in der Mitte, unten links die Waffe, unten rechts die
    /// Munition. Farben kommen aus der Palette, damit das HUD nicht aus dem Look fällt.
    pub fn hud(&self, width: u32, height: u32, palette: &[[u8; 3]; 64]) -> RgbaImage {
        let mut img = RgbaImage::new(width, height);
        let text = palette[3 * 8 + 7];
        let shadow = palette[6 * 8];
        let cross = palette[7];
        let (cx, cy) = ((width / 2) as i32, (height / 2) as i32);
        for d in 2..5 {
            for (x, y) in [(cx + d, cy), (cx - d, cy), (cx, cy + d), (cx, cy - d)] {
                font::put(&mut img, x, y, cross);
            }
        }
        let y = height as i32 - (font::GLYPH_H as i32) - 5;
        font::draw_text(&mut img, 5, y, self.current.name(), text, shadow);
        let mut ammo = format!("{}", self.ammo(self.current));
        if self.current == WeaponKind::Haftladung && !self.charges.is_empty() {
            ammo = format!("{} AKTIV {}", ammo, self.charges.len());
        }
        let w = font::text_width(&ammo) as i32;
        font::draw_text(&mut img, width as i32 - w - 6, y, &ammo, text, shadow);
        img
    }
}

/// Oben der Kamera (senkrecht zu Blick und Rechts).
fn up_of(view: &FlyCamera) -> Vec3 {
    view.right().cross(view.forward()).normalize()
}

/// Rechts und oben zu einer Richtung (rechtshändig).
fn basis(f: Vec3) -> (Vec3, Vec3) {
    let helper = if f.y.abs() > 0.95 { Vec3::X } else { Vec3::Y };
    let right = f.cross(helper).normalize();
    (right, right.cross(f).normalize())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bake::bake;
    use crate::brush::{Form, Op};
    use crate::map::{Brush, Fog, Map, MaterialName};
    use crate::player::TICK;
    use glam::IVec3;

    /// Raum 30 x 10 x 30 m, Boden auf y = 2 m, Wände bei x = 1 und x = 31.
    fn room() -> World {
        bake(&Map {
            name: "t".into(),
            size: [32.0, 16.0, 32.0],
            base_material: MaterialName::Fels,
            bedrock: 1.0,
            brushes: vec![Brush {
                op: Op::Air,
                form: Form::Box {
                    size: [30.0, 10.0, 30.0],
                },
                pos: [16.0, 7.0, 16.0],
                rot: [0.0; 3],
                material: MaterialName::Fels,
                fest: false,
            }],
            entities: vec![],
            ambient: [0.2; 3],
            sun: None,
            fog: Fog {
                color: [0.0; 3],
                start: 10.0,
                end: 20.0,
            },
        })
    }

    struct Sim {
        world: World,
        player: Player,
        weapons: Weapons,
        carves: Vec<CarveResult>,
    }

    impl Sim {
        fn new(feet: Vec3) -> Self {
            Self {
                world: room(),
                player: Player::new(feet),
                weapons: Weapons::new(3),
                carves: Vec::new(),
            }
        }

        fn step(&mut self, view: &FlyCamera, input: WeaponInput) {
            let r = self.weapons.tick(&mut self.world, &mut self.player, view, &input, TICK);
            self.carves.extend(r);
        }
    }

    fn fire(kind: WeaponKind) -> WeaponInput {
        WeaponInput {
            fire: true,
            select: Some(kind),
            ..Default::default()
        }
    }

    #[test]
    fn rocket_into_wall_makes_a_crater() {
        // Blick nach +x auf die Wand bei x = 31 m, 10 m entfernt.
        let mut sim = Sim::new(Vec3::new(21.0, 2.0, 16.0));
        let view = FlyCamera::new(Vec3::new(21.0, 4.0, 16.0), -90.0, 0.0);
        // Voxel 0,5 m tief in der Wand (Wandoberfläche bei x = 31 m, Kartenrand bei 32 m).
        let wall = IVec3::new((31.5 / 0.25) as i32, 16, 64);
        assert!(sim.world.get(wall).solid());
        sim.step(&view, fire(WeaponKind::Raketenwerfer));
        assert_eq!(sim.weapons.rockets.len(), 1);
        assert_eq!(
            sim.weapons.ammo(WeaponKind::Raketenwerfer),
            WeaponKind::Raketenwerfer.start_ammo() - 1
        );
        for _ in 0..60 {
            sim.step(&view, WeaponInput::default());
        }
        assert!(sim.weapons.rockets.is_empty(), "Rakete fliegt noch");
        assert_eq!(sim.carves.len(), 1);
        assert!(sim.carves[0].removed > 100);
        assert!(!sim.carves[0].dirty.is_empty());
        assert!(!sim.world.get(wall).solid(), "Wand an der Einschlagstelle steht noch");
        // Einschlag in ~0,4 s (10 m bei 25 m/s), Blitzlicht ist schon wieder weg.
        assert!(sim.weapons.lights().is_empty());
    }

    #[test]
    fn rocket_jump_pushes_the_player_up() {
        let mut sim = Sim::new(Vec3::new(16.0, 2.0, 16.0));
        sim.player.on_ground = true;
        let view = FlyCamera::new(sim.player.eye(), 0.0, -89.0);
        sim.step(&view, fire(WeaponKind::Raketenwerfer));
        for _ in 0..5 {
            sim.step(&view, WeaponInput::default());
        }
        assert_eq!(sim.carves.len(), 1, "Rakete nicht im Boden eingeschlagen");
        assert!(sim.player.velocity.y > 5.0, "Rückstoß {}", sim.player.velocity);
        assert!(!sim.player.on_ground);
    }

    #[test]
    fn rifle_hitscan_hits_the_wall_in_front() {
        let mut sim = Sim::new(Vec3::new(21.0, 2.0, 16.0));
        let view = FlyCamera::new(Vec3::new(21.0, 4.0, 16.0), -90.0, 0.0);
        for _ in 0..30 {
            sim.step(&view, fire(WeaponKind::Sturmgewehr));
        }
        // 10 Schuss pro Sekunde: in 0,5 s fünf Treffer.
        assert_eq!(sim.carves.len(), 5);
        assert_eq!(sim.weapons.ammo(WeaponKind::Sturmgewehr), 145);
        // Alle Kerben an der Wand (x = 31 m), innerhalb der Streuung um den Zielpunkt.
        let mut s = Sampler::new(&sim.world);
        for _ in 0..20 {
            let dir = sim.weapons.spread(&view, RIFLE_SPREAD_DEG);
            let angle = dir.angle_between(view.forward()).to_degrees();
            assert!(angle <= RIFLE_SPREAD_DEG + 1e-3, "Streuung {angle}");
            let hit = sim.world.raycast(view.position, dir, RIFLE_RANGE).unwrap();
            // Frühere Kerben (0,3 m) vertiefen die Wand stellenweise.
            assert!(hit.x > 30.9 && hit.x < 31.8, "{hit}");
            assert!((hit.z - 16.0).abs() < 0.3 && (hit.y - 4.0).abs() < 0.3);
            assert!(s.sample(hit).abs() < 0.05);
        }
    }

    #[test]
    fn charge_follows_the_throw_parabola_and_sticks() {
        // Wurf waagerecht aus 4 m Höhe über dem Boden (y = 2): Flugzeit sqrt(2h/g), Weite v * t.
        let mut sim = Sim::new(Vec3::new(5.0, 2.0, 16.0));
        let view = FlyCamera::new(Vec3::new(5.0, 6.0, 16.0), -90.0, 0.0);
        sim.step(&view, fire(WeaponKind::Haftladung));
        let start = sim.weapons.charges[0];
        for _ in 0..120 {
            sim.step(&view, WeaponInput::default());
        }
        let c = sim.weapons.charges[0];
        assert!(c.stuck, "klebt nicht");
        // Analytisch mit Startgeschwindigkeit (12 vorwärts, 2,5 hoch) und Höhe über dem Boden.
        let (vx, vy, h) = (start.velocity.x, start.velocity.y, start.position.y - 2.0);
        let t = (vy + (vy * vy + 2.0 * GRAVITY * h).sqrt()) / GRAVITY;
        let expected_x = start.position.x + vx * t;
        assert!(
            (c.position.x - expected_x).abs() < 0.4,
            "landet bei x {} statt {expected_x}",
            c.position.x
        );
        assert!((c.position.y - 2.0).abs() < 0.2, "y {}", c.position.y);
        // Fernzündung: 4-m-Krater, Ladung verbraucht.
        sim.step(
            &view,
            WeaponInput {
                detonate: true,
                ..Default::default()
            },
        );
        assert!(sim.weapons.charges.is_empty());
        assert_eq!(sim.carves.len(), 1);
        assert!(sim.carves[0].radius > 3.9);
    }

    /// Drei Haftladungen gehen nach dem Fernzünden nacheinander hoch, die erste sofort (K-25).
    #[test]
    fn remote_detonation_ripples_over_several_ticks() {
        let mut sim = Sim::new(Vec3::new(16.0, 2.0, 16.0));
        let view = FlyCamera::new(Vec3::new(16.0, 3.6, 16.0), 0.0, 0.0);
        for k in 0..3 {
            sim.weapons.charges.push(Charge {
                position: Vec3::new(6.0 + k as f32 * 5.0, 2.0, 6.0),
                velocity: Vec3::ZERO,
                stuck: true,
                fuse: None,
            });
        }
        sim.step(
            &view,
            WeaponInput {
                detonate: true,
                ..Default::default()
            },
        );
        assert_eq!(sim.carves.len(), 1, "erste Ladung sofort");
        let mut ticks = 1;
        while !sim.weapons.charges.is_empty() && ticks < 60 {
            let before = sim.carves.len();
            sim.step(&view, WeaponInput::default());
            assert!(sim.carves.len() - before <= 1, "zwei Ladungen im selben Tick");
            ticks += 1;
        }
        assert_eq!(sim.carves.len(), 3);
        let expected = (2.0 * CHARGE_RIPPLE_S / TICK).round() as i32;
        assert!(
            (ticks - 1 - expected).abs() <= 1,
            "{ticks} Ticks, erwartet etwa {expected}"
        );
        let xs: Vec<f32> = sim.carves.iter().map(|c| c.center.x).collect();
        assert!(xs.windows(2).all(|w| w[1] > w[0]), "Reihenfolge {xs:?}");
    }

    #[test]
    fn drill_bores_a_tunnel_of_about_one_point_two_meters() {
        let mut sim = Sim::new(Vec3::new(29.5, 2.0, 16.0));
        let view = FlyCamera::new(Vec3::new(29.5, 4.0, 16.0), -90.0, 0.0);
        // Ohne vorzurücken bohrt der Bohrer bis zu seiner Reichweite.
        for _ in 0..120 {
            sim.step(&view, fire(WeaponKind::Bohrer));
        }
        assert!(sim.weapons.ammo(WeaponKind::Bohrer) < WeaponKind::Bohrer.start_ammo());
        let v = |x: f32, y: f32, z: f32| sim.world.get((Vec3::new(x, y, z) / 0.25).round().as_ivec3());
        // Ein Stück in der Wand (x = 31 bis 31,4 m) ist auf der Achse frei, 0,9 m daneben massiv.
        assert!(!v(31.2, 4.0, 16.0).solid(), "kein Tunnel");
        assert!(!v(31.2, 4.0, 16.4).solid(), "Tunnel zu schmal");
        assert!(v(31.2, 4.0, 16.9).solid(), "Tunnel zu breit");
    }

    #[test]
    fn switching_cycling_and_empty_magazine() {
        let mut w = Weapons::new(1);
        let mut world = room();
        let mut p = Player::new(Vec3::new(16.0, 2.0, 16.0));
        let view = FlyCamera::new(Vec3::new(16.0, 4.0, 16.0), 0.0, 0.0);
        let mut tick = |w: &mut Weapons, i: WeaponInput| w.tick(&mut world, &mut p, &view, &i, TICK);
        tick(
            &mut w,
            WeaponInput {
                cycle: -1,
                ..Default::default()
            },
        );
        assert_eq!(w.current, WeaponKind::Bohrer);
        tick(
            &mut w,
            WeaponInput {
                cycle: 2,
                ..Default::default()
            },
        );
        assert_eq!(w.current, WeaponKind::Raketenwerfer);
        w.ammo[WeaponKind::Raketenwerfer.index()] = 0;
        tick(&mut w, fire(WeaponKind::Raketenwerfer));
        assert!(w.rockets.is_empty(), "ohne Munition gefeuert");
    }

    #[test]
    fn view_mesh_and_hud_exist_for_every_weapon() {
        let pal = [[200u8, 180, 120]; 64];
        let view = FlyCamera::default();
        for k in WeaponKind::ALL {
            let mut w = Weapons::new(1);
            w.current = k;
            let m = w.view_mesh(&view);
            assert!(!m.is_empty());
            // Viewmodel liegt vor der Kamera, unten rechts, nah.
            for v in &m.vertices {
                let p = Vec3::from(v.position) - view.position;
                assert!(p.dot(view.forward()) > 0.1 && p.length() < 1.2, "{k:?}: {p}");
            }
            let hud = w.hud(480, 270, &pal);
            assert_eq!(hud.dimensions(), (480, 270));
            assert!(hud.get_pixel(242, 135)[3] > 0, "kein Fadenkreuz");
            assert!(hud.pixels().filter(|p| p[3] > 0).count() > 40);
        }
    }
}
