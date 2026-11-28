//! Spielzustand für einen Tick: Welt, Spieler, Waffen und die Remesh-Warteschlange. Fenster (`app`)
//! und Headless-Bilder (`--shot`) nutzen dieselbe Simulation.

use crate::audio::{Sfx, SoundEvent};
use crate::camera::FlyCamera;
use crate::crater::RemeshQueue;
use crate::debris::{CollapseReport, Debris};
use crate::player::{Player, PlayerInput, TICK};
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
    time: f32,
    stride: f32,
}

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
            time: 0.0,
            stride: 0.0,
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
                m
            },
            overlay: if show_weapon {
                self.weapons.view_mesh(view)
            } else {
                Default::default()
            },
            hud: show_weapon.then(|| self.weapons.hud(size.0, size.1, palette)),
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
}
