//! Spielzustand für einen Tick: Welt, Spieler, Waffen und die Remesh-Warteschlange. Fenster (`app`)
//! und Headless-Bilder (`--shot`) nutzen dieselbe Simulation.

use crate::audio::{Sfx, SoundEvent};
use crate::camera::FlyCamera;
use crate::crater::RemeshQueue;
use crate::debris::{CollapseReport, Debris};
use crate::font;
use crate::map::Entity;
use crate::player::{Player, PlayerInput, TICK};
use crate::props::{Pickup, RESPAWN_S};
use crate::render::FrameExtras;
use crate::weapons::{WeaponInput, Weapons};
use crate::world::{Sampler, World};
use glam::Vec3;

/// Schrittlänge für Schrittgeräusche (Meter).
const STRIDE_M: f32 = 1.9;
/// Größter Wackelwinkel bei vollem Trauma (Grad).
const SHAKE_DEG: f32 = 3.0;

/// Eingabe für einen Tick.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GameInput {
    pub player: PlayerInput,
    /// Nickwinkel der Kamera in Grad (Gier steckt in `player.yaw`).
    pub pitch: f32,
    pub weapon: WeaponInput,
}

#[derive(Debug)]
pub struct Game {
    pub world: World,
    pub player: Player,
    pub weapons: Weapons,
    pub remesh: RemeshQueue,
    pub debris: Debris,
    /// Einsturz nach dem letzten Abtrag (Flood-Fill-Zeit, neue Trümmer).
    pub last_collapse: Option<CollapseReport>,
    /// Sounds seit dem letzten [`Game::take_sounds`].
    pub sounds: Vec<SoundEvent>,
    /// Trauma für das Kamera-Wackeln, 0 bis 1, klingt ab.
    pub shake: f32,
    /// Munitionskisten aus der Karte.
    pub pickups: Vec<Pickup>,
    /// Kurze Meldung im HUD und ihre Restzeit in Sekunden.
    pub notice: Option<(String, f32)>,
    time: f32,
    stride: f32,
}

/// So lange steht eine Meldung im HUD (Sekunden).
const NOTICE_S: f32 = 2.0;

impl Game {
    pub fn new(world: World, player: Player) -> Self {
        Self {
            world,
            player,
            weapons: Weapons::default(),
            remesh: RemeshQueue::default(),
            debris: Debris::default(),
            last_collapse: None,
            sounds: Vec::new(),
            shake: 0.0,
            pickups: Vec::new(),
            notice: None,
            time: 0.0,
            stride: 0.0,
        }
    }

    /// Übernimmt die spielrelevanten Entities einer Karte (Munitionskisten).
    pub fn with_entities(mut self, entities: &[Entity]) -> Self {
        self.pickups = crate::props::pickups(entities);
        self
    }

    /// Meldung ins HUD.
    pub fn notify(&mut self, text: impl Into<String>) {
        self.notice = Some((text.into(), NOTICE_S));
    }

    /// Kisten herunterzählen, verfügbare Kisten in Reichweite auffüllen lassen.
    fn pickup_tick(&mut self) {
        let (feet, height) = (self.player.position, self.player.height);
        for i in 0..self.pickups.len() {
            let p = &mut self.pickups[i];
            p.respawn = (p.respawn - TICK).max(0.0);
            if p.available() && p.reaches(feet, height) && self.weapons.refill() {
                let at = p.position;
                p.respawn = RESPAWN_S;
                self.sounds.push(SoundEvent {
                    sfx: Sfx::Aufnehmen,
                    position: at,
                });
                self.notify("MUNITION AUFGEFÜLLT");
            }
        }
    }

    /// Spielzeit in Sekunden seit dem Start.
    pub fn time(&self) -> f32 {
        self.time
    }

    /// Gesammelte Sounds abholen.
    pub fn take_sounds(&mut self) -> Vec<SoundEvent> {
        std::mem::take(&mut self.sounds)
    }

    /// Kamera mit Wackeln: Gier und Neigung zittern mit Trauma², zwei unabhängige Sinusmischungen.
    pub fn shaken(&self, cam: &FlyCamera) -> FlyCamera {
        let k = self.shake * self.shake * SHAKE_DEG;
        let t = self.time;
        let mut c = *cam;
        c.yaw += k * ((t * 31.0).sin() * 0.7 + (t * 53.0).sin() * 0.3);
        c.pitch += k * ((t * 37.0 + 1.3).sin() * 0.7 + (t * 61.0).sin() * 0.3);
        c
    }

    /// Krater von außen (Debug-Taste, `--krater`), mit Einsturz und Remesh.
    pub fn carve(&mut self, center: glam::Vec3, radius: f32, seed: u32) -> crate::crater::CarveResult {
        let r = self.world.carve(center, radius, seed);
        self.collapse(&r);
        r
    }

    fn collapse(&mut self, r: &crate::crater::CarveResult) {
        if r.radius >= 1.0 {
            // Explosion: Partikel aus dem Loch heraus, Knall, Wackeln nach Abstand.
            let out = Sampler::new(&self.world)
                .gradient(r.center)
                .try_normalize()
                .unwrap_or(Vec3::Y);
            self.weapons.effects.explosion(r.center, r.radius, out);
            let sfx = if r.radius >= 2.5 {
                Sfx::ExplosionGross
            } else {
                Sfx::ExplosionKlein
            };
            self.sounds.push(SoundEvent {
                sfx,
                position: r.center,
            });
            let d = self.player.eye().distance(r.center);
            let reach = r.radius * 10.0;
            self.shake = (self.shake + r.radius * 0.3 * (1.0 - d / reach).max(0.0)).min(1.0);
        }
        let c = self.debris.after_carve(&mut self.world, r);
        self.remesh.push(r.dirty.iter().copied());
        self.remesh.push(c.dirty.iter().copied());
        self.last_collapse = Some(c);
    }

    /// Kamera aus den Augen des Spielers, mit Wackeln.
    pub fn view(&self, yaw: f32, pitch: f32) -> FlyCamera {
        self.shaken(&FlyCamera::new(self.player.eye(), yaw, pitch))
    }

    /// Ein Tick. Mit `fly_view` (Debug-Kamera) bewegt sich der Spieler nicht, geschossen wird aus der
    /// Fly-Kamera. Abträge landen in der Remesh-Warteschlange.
    pub fn tick(&mut self, input: &GameInput, fly_view: Option<&FlyCamera>) {
        self.time += TICK;
        self.shake = (self.shake - TICK * 1.2).max(0.0);
        if let Some((_, t)) = &mut self.notice {
            *t -= TICK;
            if *t <= 0.0 {
                self.notice = None;
            }
        }
        if fly_view.is_none() {
            self.player.tick(&self.world, &input.player, TICK);
            let v = self.player.velocity;
            if self.player.on_ground {
                self.stride += Vec3::new(v.x, 0.0, v.z).length() * TICK;
                if self.stride >= STRIDE_M {
                    self.stride -= STRIDE_M;
                    self.sounds.push(SoundEvent {
                        sfx: Sfx::Schritt,
                        position: self.player.position,
                    });
                }
            }
            self.pickup_tick();
        }
        let view = match fly_view {
            Some(v) => *v,
            None => self.view(input.player.yaw, input.pitch),
        };
        let results = self
            .weapons
            .tick(&mut self.world, &mut self.player, &view, &input.weapon, TICK);
        self.sounds.append(&mut self.weapons.sounds);
        for r in results {
            self.collapse(&r);
        }
        self.debris.tick(&self.world, TICK);
    }

    /// Was zur Welt dazukommt: Projektile, Viewmodel (nur mit `show_weapon`), HUD, Blitzlichter.
    pub fn extras(
        &self,
        view: &FlyCamera,
        show_weapon: bool,
        size: (u32, u32),
        palette: &[[u8; 3]; 64],
    ) -> FrameExtras {
        FrameExtras {
            dynamic: {
                let mut m = self.weapons.world_mesh();
                m.append(&self.debris.mesh());
                m.append(&self.weapons.effects.mesh(view));
                m.append(&crate::props::pickup_mesh(&self.pickups, self.time));
                m
            },
            overlay: if show_weapon {
                self.weapons.view_mesh(view)
            } else {
                Default::default()
            },
            hud: show_weapon.then(|| {
                let mut img = self.weapons.hud(size.0, size.1, palette);
                if let Some((text, _)) = &self.notice {
                    let x = (size.0 as i32 - font::text_width(text) as i32) / 2;
                    let y = size.1 as i32 * 2 / 3;
                    font::draw_text(&mut img, x, y, text, palette[3 * 8 + 7], palette[6 * 8]);
                }
                img
            }),
            lights: self.weapons.lights(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weapons::WeaponKind;
    use glam::Vec3;

    #[test]
    fn firing_queues_remesh_and_player_keeps_standing() {
        let mut w = World::new();
        w.fill_sdf(glam::IVec3::new(0, 0, 0), glam::IVec3::new(2, 1, 2), |p| (p.y - 2.0, 1));
        let mut g = Game::new(w, Player::new(Vec3::new(8.0, 2.0, 8.0)));
        for _ in 0..30 {
            g.tick(&GameInput::default(), None);
        }
        assert!(g.player.on_ground);
        let input = GameInput {
            pitch: -60.0,
            weapon: WeaponInput {
                fire: true,
                select: Some(WeaponKind::Sturmgewehr),
                ..Default::default()
            },
            ..Default::default()
        };
        g.tick(&input, None);
        assert!(!g.remesh.is_empty(), "Kerbe im Boden nicht zum Neu-Meshen vorgemerkt");
        let view = g.view(0.0, -60.0);
        let extras = g.extras(&view, true, (480, 270), &[[255; 3]; 64]);
        assert!(!extras.overlay.is_empty());
        assert!(extras.hud.is_some());
    }

    /// Kiste füllt nur auf, wenn etwas fehlt, ist danach 30 s leer und füllt dann wieder auf.
    #[test]
    fn crate_refills_ammo_and_respawns() {
        let mut w = World::new();
        w.fill_sdf(glam::IVec3::new(0, 0, 0), glam::IVec3::new(2, 1, 2), |p| (p.y - 2.0, 1));
        let crate_at = [8.9, 2.0, 8.0];
        let mut g = Game::new(w, Player::new(Vec3::new(8.0, 2.0, 8.0)))
            .with_entities(&[Entity::Munitionskiste { pos: crate_at }]);
        let idle = GameInput::default();
        // Volle Munition: Kiste bleibt voll.
        g.tick(&idle, None);
        assert!(g.pickups[0].available());

        g.weapons.ammo[WeaponKind::Raketenwerfer.index()] = 1;
        g.tick(&idle, None);
        assert_eq!(g.weapons.ammo(WeaponKind::Raketenwerfer), 12);
        assert!(!g.pickups[0].available());
        assert!(g.notice.is_some());
        assert!(g.take_sounds().iter().any(|s| s.sfx == Sfx::Aufnehmen));
        let view = g.view(0.0, 0.0);
        let before = g
            .extras(&view, false, (480, 270), &[[255; 3]; 64])
            .dynamic
            .triangle_count();

        // Leer: nichts zu holen, bis der Respawn um ist.
        g.weapons.ammo[WeaponKind::Raketenwerfer.index()] = 1;
        for _ in 0..((RESPAWN_S - 1.0) / TICK) as usize {
            g.tick(&idle, None);
        }
        assert_eq!(g.weapons.ammo(WeaponKind::Raketenwerfer), 1);
        assert!(g.notice.is_none(), "Meldung läuft nach zwei Sekunden ab");
        for _ in 0..(2.0 / TICK) as usize {
            g.tick(&idle, None);
        }
        assert_eq!(g.weapons.ammo(WeaponKind::Raketenwerfer), 12);
        // Nach dem Respawn kommt das Symbol zurück, sobald die Kiste wieder voll ist.
        g.pickups[0].respawn = 0.0;
        let after = g
            .extras(&view, false, (480, 270), &[[255; 3]; 64])
            .dynamic
            .triangle_count();
        assert!(after > before, "Symbol über der vollen Kiste fehlt");
    }
}
