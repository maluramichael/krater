//! Spielzustand für einen Tick: Welt, Spieler, Waffen und die Remesh-Warteschlange. Fenster (`app`)
//! und Headless-Bilder (`--shot`) nutzen dieselbe Simulation.

use crate::camera::FlyCamera;
use crate::crater::RemeshQueue;
use crate::player::{Player, PlayerInput, TICK};
use crate::render::FrameExtras;
use crate::weapons::{WeaponInput, Weapons};
use crate::world::World;

/// Eingabe für einen Tick.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GameInput {
    pub player: PlayerInput,
    /// Nickwinkel der Kamera in Grad (Gier steckt in `player.yaw`).
    pub pitch: f32,
    pub weapon: WeaponInput,
}

#[derive(Debug, Clone)]
pub struct Game {
    pub world: World,
    pub player: Player,
    pub weapons: Weapons,
    pub remesh: RemeshQueue,
}

impl Game {
    pub fn new(world: World, player: Player) -> Self {
        Self {
            world,
            player,
            weapons: Weapons::default(),
            remesh: RemeshQueue::default(),
        }
    }

    /// Kamera aus den Augen des Spielers.
    pub fn view(&self, yaw: f32, pitch: f32) -> FlyCamera {
        FlyCamera::new(self.player.eye(), yaw, pitch)
    }

    /// Ein Tick. Mit `fly_view` (Debug-Kamera) bewegt sich der Spieler nicht, geschossen wird aus der
    /// Fly-Kamera. Abträge landen in der Remesh-Warteschlange.
    pub fn tick(&mut self, input: &GameInput, fly_view: Option<&FlyCamera>) {
        if fly_view.is_none() {
            self.player.tick(&self.world, &input.player, TICK);
        }
        let view = match fly_view {
            Some(v) => *v,
            None => self.view(input.player.yaw, input.pitch),
        };
        let results = self
            .weapons
            .tick(&mut self.world, &mut self.player, &view, &input.weapon, TICK);
        for r in results {
            self.remesh.push(r.dirty);
        }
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
            dynamic: self.weapons.world_mesh(),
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
