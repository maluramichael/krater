//! Automatischer Demo-Lauf (`krater --demo`): 30 Sekunden Rundgang, 20 Raketen in Folge, Haftladungen,
//! Bohrer. Das Skript hängt nur an der Spielzeit, läuft also im Fenster und im Test gleich ab.

use crate::game::{Game, GameInput};
use crate::player::PlayerInput;
use crate::weapons::{WeaponInput, WeaponKind};

pub const DEMO_SECONDS: f32 = 30.0;
/// Raketen in der Raketenphase (Abstand 0,8 s).
pub const ROCKETS: u32 = 20;
/// Zeitpunkte für Screenshots.
pub const SHOTS: [f32; 6] = [3.0, 9.0, 15.5, 21.0, 25.2, 28.5];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Phase {
    Rundgang,
    Raketen,
    Haftladung,
    Bohrer,
}

impl Phase {
    pub const ALL: [Phase; 4] = [Phase::Rundgang, Phase::Raketen, Phase::Haftladung, Phase::Bohrer];

    pub fn at(t: f32) -> Phase {
        match t {
            t if t < 6.0 => Phase::Rundgang,
            t if t < 22.0 => Phase::Raketen,
            t if t < 26.0 => Phase::Haftladung,
            _ => Phase::Bohrer,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Phase::Rundgang => "rundgang",
            Phase::Raketen => "raketen",
            Phase::Haftladung => "haftladung",
            Phase::Bohrer => "bohrer",
        }
    }
}

/// Munition für den Lauf: genau 20 Raketen.
pub fn prepare(game: &mut Game) {
    game.weapons.ammo[WeaponKind::Raketenwerfer.index()] = ROCKETS;
}

/// Eingabe und Blickrichtung (Gier, Nick in Grad) zur Spielzeit `t`, ausgehend von der Start-Gier.
pub fn step(t: f32, start_yaw: f32) -> GameInput {
    let (forward, yaw, pitch, weapon) = match Phase::at(t) {
        Phase::Rundgang => (
            1.0,
            start_yaw + 25.0 * (t * 0.6).sin(),
            -10.0,
            WeaponInput {
                select: Some(WeaponKind::Raketenwerfer),
                ..Default::default()
            },
        ),
        Phase::Raketen => {
            let u = t - 6.0;
            (
                0.0,
                start_yaw + 60.0 * (u * 0.4).sin(),
                -6.0 + 6.0 * (u * 0.7).sin(),
                WeaponInput {
                    fire: true,
                    select: Some(WeaponKind::Raketenwerfer),
                    ..Default::default()
                },
            )
        }
        Phase::Haftladung => {
            let u = t - 22.0;
            (
                0.0,
                start_yaw + 60.0 * (16.0f32 * 0.4).sin() - 30.0 * u,
                -15.0,
                WeaponInput {
                    fire: (0.2..1.8).contains(&u),
                    detonate: u >= 3.0,
                    select: Some(WeaponKind::Haftladung),
                    ..Default::default()
                },
            )
        }
        Phase::Bohrer => (
            1.0,
            start_yaw + 60.0 * (16.0f32 * 0.4).sin() - 120.0,
            -5.0,
            WeaponInput {
                fire: true,
                select: Some(WeaponKind::Bohrer),
                ..Default::default()
            },
        ),
    };
    GameInput {
        player: PlayerInput {
            forward,
            yaw,
            ..Default::default()
        },
        pitch,
        weapon,
    }
}

/// Bildzeiten je Phase und Remesh-Spitzen.
#[derive(Debug, Clone, Default)]
pub struct Stats {
    frames: Vec<(Phase, f32)>,
    remesh: Vec<(Phase, f32)>,
}

impl Stats {
    pub fn frame(&mut self, phase: Phase, ms: f32) {
        self.frames.push((phase, ms));
    }

    pub fn remesh(&mut self, phase: Phase, ms: f32) {
        self.remesh.push((phase, ms));
    }

    /// Zeilen: Phase, Bilder, Mittel-fps, mittlere und längste Bildzeit, 99. Perzentil, Remesh-Spitze.
    pub fn report(&self) -> Vec<String> {
        Phase::ALL
            .iter()
            .filter_map(|&p| {
                let mut ms: Vec<f32> = self.frames.iter().filter(|f| f.0 == p).map(|f| f.1).collect();
                if ms.is_empty() {
                    return None;
                }
                ms.sort_by(f32::total_cmp);
                let avg = ms.iter().sum::<f32>() / ms.len() as f32;
                let p99 = ms[((ms.len() as f32 * 0.99) as usize).min(ms.len() - 1)];
                let remesh = self.remesh.iter().filter(|r| r.0 == p).fold(0.0f32, |a, r| a.max(r.1));
                Some(format!(
                    "{:10} {:5} Bilder, {:6.0} fps, Mittel {:5.2} ms, 99 % {:5.2} ms, längstes {:6.2} ms, Remesh-Spitze {:5.2} ms",
                    p.name(),
                    ms.len(),
                    1000.0 / avg,
                    avg,
                    p99,
                    ms[ms.len() - 1],
                    remesh
                ))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::TICK;
    use std::path::Path;

    #[test]
    fn phases_cover_the_run() {
        assert_eq!(Phase::at(0.0), Phase::Rundgang);
        assert_eq!(Phase::at(10.0), Phase::Raketen);
        assert_eq!(Phase::at(23.0), Phase::Haftladung);
        assert_eq!(Phase::at(29.9), Phase::Bohrer);
        assert!(SHOTS.iter().all(|&t| t < DEMO_SECONDS));
        let mut s = Stats::default();
        s.frame(Phase::Rundgang, 2.0);
        s.frame(Phase::Rundgang, 4.0);
        s.remesh(Phase::Rundgang, 3.5);
        let r = s.report();
        assert_eq!(r.len(), 1);
        assert!(r[0].contains("333 fps") && r[0].contains("3.50 ms"), "{}", r[0]);
    }

    /// Der ganze Lauf auf dem Steinbruch: 20 Raketen, Haftladungen gezündet, Bohrer trägt ab, der Spieler
    /// bleibt in der Karte.
    #[test]
    fn demo_run_on_the_quarry() {
        let map =
            crate::map::Map::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps/steinbruch.ron")).unwrap();
        let cam = map.start_camera();
        let feet = cam.position - glam::Vec3::Y * crate::map::EYE_HEIGHT_M;
        let mut g = Game::new(crate::bake::bake(&map), crate::player::Player::new(feet)).with_entities(&map.entities);
        prepare(&mut g);
        let mut carves = [0usize; 4];
        let ticks = (DEMO_SECONDS / TICK) as usize;
        for _ in 0..ticks {
            let phase = Phase::at(g.time());
            g.tick(&step(g.time(), cam.yaw), None);
            // Ticks mit Abtrag zählen. Die Warteschlange wird geleert statt gemesht, sonst zählen
            // Chunks, die schon vorgemerkt sind (Fässer, frühere Krater), nicht mehr mit.
            if !g.remesh.is_empty() {
                carves[Phase::ALL.iter().position(|&p| p == phase).unwrap()] += 1;
                g.remesh = Default::default();
            }
        }
        assert_eq!(g.weapons.ammo(WeaponKind::Raketenwerfer), 0, "alle 20 Raketen raus");
        assert!(g.weapons.ammo(WeaponKind::Haftladung) < 8);
        assert!(g.weapons.charges.is_empty(), "Haftladungen gezündet");
        assert!(g.weapons.ammo(WeaponKind::Bohrer) < 200, "Bohrer hat gebohrt");
        assert!(carves[1] > 0 && carves[2] > 0 && carves[3] > 0, "{carves:?}");
        let p = g.player.position;
        assert!(
            p.y < 9.0,
            "Rundgang führt über die Terrassen hinunter auf die Sohle, Spieler bei {p}"
        );
        assert!(
            p.x > 0.0 && p.x < 96.0 && p.z > 0.0 && p.z < 96.0 && p.y > 1.0,
            "Spieler bei {p}"
        );
    }
}
