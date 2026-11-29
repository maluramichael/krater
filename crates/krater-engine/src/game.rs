//! Spielzustand für einen Tick: Welt, Spieler, Waffen und die Remesh-Warteschlange. Fenster (`app`)
//! und Headless-Bilder (`--shot`) nutzen dieselbe Simulation.

use crate::audio::{Sfx, SoundEvent};
use crate::camera::FlyCamera;
use crate::crater::RemeshQueue;
use crate::debris::{CollapseReport, Debris};
use crate::font;
use crate::map::Entity;
use crate::objectives::{self, Objective};
use crate::player::{Player, PlayerInput, TICK};
use crate::props::{self, Barrel, Pickup, RESPAWN_S};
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
    /// Sprengfässer, die noch stehen.
    pub barrels: Vec<Barrel>,
    /// Abrissziele der Karte.
    pub objectives: Vec<Objective>,
    /// Spielzeit, zu der das letzte Ziel fiel.
    pub finished: Option<f32>,
    /// Bestzeit dieser Karte (setzt das Fenster aus `records`), für das HUD.
    pub best: Option<f32>,
    /// Kurze Meldung im HUD und ihre Restzeit in Sekunden.
    pub notice: Option<(String, f32)>,
    time: f32,
    stride: f32,
}

/// So lange steht eine Meldung im HUD (Sekunden).
const NOTICE_S: f32 = 2.0;
/// So lange steht die Schlussmeldung.
const FINISH_NOTICE_S: f32 = 8.0;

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
            barrels: Vec::new(),
            objectives: Vec::new(),
            finished: None,
            best: None,
            notice: None,
            time: 0.0,
            stride: 0.0,
        }
    }

    /// Übernimmt die spielrelevanten Entities einer Karte (Munitionskisten, Sprengfässer, Ziele).
    pub fn with_entities(mut self, entities: &[Entity]) -> Self {
        self.pickups = props::pickups(entities);
        self.barrels = props::barrels(entities);
        self.objectives = objectives::objectives(&self.world, entities);
        self
    }

    /// Meldung ins HUD.
    pub fn notify(&mut self, text: impl Into<String>) {
        self.notice = Some((text.into(), NOTICE_S));
    }

    /// Ziele nach einem Abtrag im Voxelquader `lo..=hi` neu zählen, Meldungen für gefallene Ziele.
    fn objectives_after_carve(&mut self, lo: glam::IVec3, hi: glam::IVec3) {
        let mut fallen = Vec::new();
        for o in &mut self.objectives {
            if o.after_carve(&self.world, lo, hi) {
                fallen.push(o.name.clone());
            }
        }
        for name in fallen {
            self.notify(format!("{name} ZERSTÖRT"));
        }
        if self.finished.is_none() && !self.objectives.is_empty() && self.objectives.iter().all(|o| o.destroyed) {
            self.finished = Some(self.time);
            let text = format!("ALLE ZIELE ZERSTÖRT IN {}", objectives::clock(self.time));
            self.notice = Some((text, FINISH_NOTICE_S));
        }
    }

    /// Kisten herunterzählen, verfügbare Kisten in Reichweite auffüllen lassen.
    fn pickup_tick(&mut self) {
        props::tick_pickups(&mut self.pickups, &self.world, TICK);
        let (feet, height) = (self.player.position, self.player.height);
        for i in 0..self.pickups.len() {
            let p = &mut self.pickups[i];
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

    /// Fässer und Kisten sind nicht im SDF: Steckt die Kapsel in einem, schiebt sie waagerecht heraus.
    /// Beide zählen als stehender Zylinder (Fuß, Radius, Höhe).
    // ponytail: kein Draufstehen, Kisten als Kreis statt Box. Kollision im Spieler, falls es stört.
    fn push_out_of_props(&mut self) {
        let p = &mut self.player;
        let barrels = self
            .barrels
            .iter()
            .map(|b| (b.position, props::BARREL_RADIUS, props::BARREL_HEIGHT));
        let crates = self
            .pickups
            .iter()
            .map(|c| (c.position, props::CRATE_PUSH_RADIUS, props::CRATE_HALF.y * 2.0));
        for (foot, radius, height) in barrels.chain(crates) {
            let min_d = radius + crate::player::RADIUS;
            let overlap_y = p.position.y < foot.y + height && p.position.y + p.height > foot.y;
            let mut d = p.position - foot;
            d.y = 0.0;
            let len = d.length();
            if overlap_y && len < min_d {
                let n = if len > 1e-4 { d / len } else { Vec3::X };
                p.position += n * (min_d - len);
                let into = p.velocity.dot(n);
                if into < 0.0 {
                    p.velocity -= n * into;
                }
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
            props::ignite_near(&mut self.barrels, r.center, r.radius);
        }
        let c = self.debris.after_carve(&mut self.world, r);
        self.objectives_after_carve(r.lo, r.hi);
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
            self.push_out_of_props();
            self.pickup_tick();
        }
        let view = match fly_view {
            Some(v) => *v,
            None => self.view(input.player.yaw, input.pitch),
        };
        self.weapons.blockers = self
            .barrels
            .iter()
            .map(|b| (b.center(), props::BARREL_HIT_RADIUS))
            .collect();
        let results = self
            .weapons
            .tick(&mut self.world, &mut self.player, &view, &input.weapon, TICK);
        self.sounds.append(&mut self.weapons.sounds);
        for i in std::mem::take(&mut self.weapons.blocker_hits) {
            if let Some(b) = self.barrels.get_mut(i) {
                b.shot();
            }
        }
        for r in results {
            self.collapse(&r);
        }
        for at in props::tick_barrels(&mut self.barrels, &self.world, TICK) {
            let r = self.weapons.explode(
                &mut self.world,
                &mut self.player,
                at,
                props::BARREL_CRATER_M,
                props::BARREL_PUSH,
            );
            self.collapse(&r);
        }
        self.debris.tick(&self.world, TICK);
        for imp in std::mem::take(&mut self.debris.impacts) {
            self.impact(imp);
        }
    }

    /// Trümmer schlägt auf: Staub, dumpfer Schlag, Wackeln nach Stärke und Abstand.
    fn impact(&mut self, imp: crate::debris::Impact) {
        let size = (imp.strength / 6.0).clamp(0.5, 3.0);
        self.weapons.effects.dust(imp.position, size);
        self.sounds.push(SoundEvent {
            sfx: Sfx::Aufprall,
            position: imp.position,
        });
        let d = self.player.eye().distance(imp.position);
        let reach = 12.0 + size * 8.0;
        self.shake = (self.shake + (imp.strength * 0.02).min(0.5) * (1.0 - d / reach).max(0.0)).min(1.0);
    }

    /// Oben rechts: Zahl der zerstörten Ziele und Zeit, darunter jedes Ziel mit Fortschritt bis zur
    /// Zerstörung (100 Prozent bei der Schwelle des Ziels). Gefallene Ziele grau.
    fn objectives_hud(&self, img: &mut image::RgbaImage, palette: &[[u8; 3]; 64]) {
        if self.objectives.is_empty() {
            return;
        }
        let (text, dim, shadow) = (palette[3 * 8 + 7], palette[4], palette[6 * 8]);
        let done = self.objectives.iter().filter(|o| o.destroyed).count();
        let time = objectives::clock(self.finished.unwrap_or(self.time));
        let mut lines = vec![(format!("ZIELE {done}/{}  {time}", self.objectives.len()), text)];
        if let Some(best) = self.best {
            lines.push((format!("BESTZEIT {}", objectives::clock(best)), text));
        }
        for o in &self.objectives {
            if o.destroyed {
                lines.push((o.name.clone(), dim));
            } else {
                let pct = (o.progress() / o.threshold * 100.0).min(99.0) as u32;
                lines.push((format!("{} {pct}%", o.name), text));
            }
        }
        let right = img.width() as i32 - 6;
        for (i, (line, color)) in lines.iter().enumerate() {
            let x = right - font::text_width(line) as i32;
            font::draw_text(img, x, 5 + i as i32 * 10, line, *color, shadow);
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
            dynamic: {
                let mut m = self.weapons.world_mesh();
                m.append(&self.debris.mesh());
                m.append(&self.weapons.effects.mesh(view));
                m.append(&props::crate_mesh(&self.pickups));
                m.append(&props::pickup_mesh(&self.pickups, self.time));
                m.append(&props::barrel_mesh(&self.barrels, self.time));
                m
            },
            overlay: if show_weapon {
                self.weapons.view_mesh(view)
            } else {
                Default::default()
            },
            hud: show_weapon.then(|| {
                let mut img = self.weapons.hud(size.0, size.1, palette);
                self.objectives_hud(&mut img, palette);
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

    /// Drei Gewehrtreffer zünden das vordere Fass, dessen Explosion das zweite. Beide reißen Krater,
    /// die Kugeln selbst kerben nichts hinter dem Fass.
    #[test]
    fn rifle_ignites_barrel_and_chain_follows() {
        let mut w = World::new();
        w.fill_sdf(glam::IVec3::new(0, 0, 0), glam::IVec3::new(3, 1, 3), |p| (p.y - 2.0, 1));
        let mut g = Game::new(w, Player::new(Vec3::new(12.0, 2.0, 16.0))).with_entities(&[
            Entity::Fass { pos: [12.0, 2.0, 12.0] },
            Entity::Fass { pos: [12.0, 2.0, 10.0] },
        ]);
        for _ in 0..10 {
            g.tick(&GameInput::default(), None);
        }
        // Blick nach Norden (-Z) auf die Fassmitte, 4 m vor und 1,1 m unter dem Auge.
        let pitch = -(1.1f32 / 4.0).atan().to_degrees();
        let fire = GameInput {
            pitch,
            weapon: WeaponInput {
                fire: true,
                select: Some(WeaponKind::Sturmgewehr),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut shots = 0;
        while g.barrels.len() == 2 && g.barrels[0].fuse.is_none() && shots < 60 {
            g.tick(&fire, None);
            shots += 1;
        }
        assert_eq!(g.barrels[0].hits, props::BULLETS_TO_IGNITE, "nach {shots} Ticks");
        assert!(g.remesh.is_empty(), "Kugeln haben hinter dem Fass gekerbt");
        let mut blasts = Vec::new();
        for t in 0..120 {
            let before = g.barrels.len();
            g.tick(
                &GameInput {
                    pitch,
                    ..Default::default()
                },
                None,
            );
            if g.barrels.len() < before {
                blasts.push(t);
            }
        }
        assert!(g.barrels.is_empty(), "Kette hat nicht gezündet");
        assert_eq!(blasts.len(), 2);
        assert!(blasts[1] > blasts[0], "zweites Fass später: {blasts:?}");
        assert!(!g.remesh.is_empty(), "Krater fehlen");
        assert!(g.take_sounds().iter().filter(|s| s.sfx == Sfx::ExplosionGross).count() >= 2);
    }

    #[test]
    fn player_cannot_walk_through_a_barrel() {
        let mut w = World::new();
        w.fill_sdf(glam::IVec3::new(0, 0, 0), glam::IVec3::new(2, 1, 2), |p| (p.y - 2.0, 1));
        let mut g = Game::new(w, Player::new(Vec3::new(8.0, 2.0, 11.0)))
            .with_entities(&[Entity::Fass { pos: [8.0, 2.0, 8.0] }]);
        let walk = GameInput {
            player: PlayerInput {
                forward: 1.0,
                ..Default::default()
            },
            ..Default::default()
        };
        for _ in 0..120 {
            g.tick(&walk, None);
        }
        assert!(g.player.position.z > 8.0 + 0.69, "{:?}", g.player.position);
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

    /// Krater als (Mitte, Grundradius).
    type Craters = &'static [([f32; 3], f32)];

    fn load_map(file: &str) -> crate::map::Map {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../maps")
            .join(file);
        crate::map::Map::load(&path).unwrap()
    }

    /// Spiel auf einer Karte aus `maps/`, ohne Entities.
    fn game_on(map: &crate::map::Map) -> Game {
        let feet = map.start_camera().position - Vec3::Y * crate::map::EYE_HEIGHT_M;
        Game::new(crate::bake::bake(map), Player::new(feet))
    }

    fn quarry_map() -> crate::map::Map {
        load_map("steinbruch.ron")
    }

    fn quarry() -> Game {
        game_on(&quarry_map())
    }

    /// Bergwerk (K-23): Fördergerüst (zwei Krater an den Beinpaaren), Erzsilo und Funkmast (je ein
    /// Krater am Fuß) stürzen als Trümmer ein und zählen als zerstört. Das Sprengstofflager fällt durch
    /// seine eigenen Fässer, wenn ein Krater drinnen (Rakete durch die Tür) sie zündet.
    #[test]
    fn bergwerk_targets_fall() {
        let map = load_map("bergwerk.ron");
        let mut g = game_on(&map).with_entities(&map.entities);
        let names: Vec<&str> = g.objectives.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["FÖRDERGERÜST", "ERZSILO", "FUNKMAST", "SPRENGSTOFFLAGER"]);
        // Fässer aus dem Weg, außer denen im Lager: Es soll nur fallen, was gezielt gesprengt wird.
        g.barrels
            .retain(|b| (b.position.x - 16.0).abs() < 3.0 && (b.position.z - 69.5).abs() < 2.0);
        assert_eq!(g.barrels.len(), 4);
        let cases: [(usize, Craters); 3] = [
            (0, &[([30.0, 26.5, 20.4], 2.5), ([30.0, 26.5, 23.6], 2.5)]),
            (1, &[([60.0, 10.5, 60.0], 2.5)]),
            (2, &[([75.0, 26.4, 25.0], 2.0)]),
        ];
        for (i, (target, craters)) in cases.into_iter().enumerate() {
            let before = g.debris.len();
            for (k, &(at, r)) in craters.iter().enumerate() {
                g.carve(Vec3::from(at), r, 100 + (i * 10 + k) as u32);
            }
            let o = &g.objectives[target];
            assert!(o.destroyed, "{} bei {:.2}", o.name, o.progress());
            assert!(g.debris.len() > before, "{}: kein Trümmerkörper", o.name);
        }
        g.carve(Vec3::new(16.0, 11.0, 70.8), 1.5, 200);
        for _ in 0..(3.0 / TICK) as usize {
            g.tick(&GameInput::default(), None);
        }
        assert!(g.barrels.is_empty(), "Fässer im Lager nicht hochgegangen");
        let o = &g.objectives[3];
        assert!(o.destroyed, "{} bei {:.2}", o.name, o.progress());
        assert!(g.finished.is_some());
    }

    /// Mit Bestzeit zeigt das HUD eine Zeile mehr (K-19).
    #[test]
    fn hud_shows_the_best_time_line() {
        let map = quarry_map();
        let mut g = quarry().with_entities(&map.entities);
        let ink = |g: &Game| {
            let hud = g
                .extras(&g.view(0.0, 0.0), true, (480, 270), &[[200; 3]; 64])
                .hud
                .unwrap();
            hud.pixels().filter(|p| p.0[3] > 0).count()
        };
        let without = ink(&g);
        g.best = Some(83.4);
        let with = ink(&g);
        assert!(with > without + 50, "{without} -> {with}");
    }

    /// Der umstürzende Wasserturm schlägt auf: dumpfer Schlag, Staub und Wackeln (K-20).
    #[test]
    fn falling_tower_hits_the_ground_with_dust_and_sound() {
        let mut g = quarry();
        g.carve(Vec3::new(62.0, 8.5, 62.6), 2.5, 4);
        g.take_sounds();
        g.shake = 0.0;
        let mut hits = 0;
        for _ in 0..(3.0 / TICK) as usize {
            g.tick(&GameInput::default(), None);
            hits += g.take_sounds().iter().filter(|s| s.sfx == Sfx::Aufprall).count();
        }
        assert!((1..=6).contains(&hits), "{hits} Aufpralle");
        assert!(!g.weapons.effects.is_empty(), "kein Staub");
    }

    /// Ziele fallen durch Krater und Einsturz, die Brücke erst mit dem zweiten Pfeiler. Sind alle
    /// weg, steht die Zeit und die Schlussmeldung kommt.
    #[test]
    fn objectives_fall_with_their_structures() {
        let map = quarry_map();
        let mut g = quarry().with_entities(&map.entities);
        let names: Vec<&str> = g.objectives.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["SCHORNSTEIN", "WASSERTURM", "FÖRDERBRÜCKE", "BUNKER"]);
        assert!(g.objectives.iter().all(|o| o.initial > 100 && !o.destroyed));

        g.carve(Vec3::new(62.0, 16.6, 27.0), 2.5, 1);
        assert!(g.objectives[0].destroyed, "{}", g.objectives[0].progress());
        assert_eq!(g.notice.as_ref().unwrap().0, "SCHORNSTEIN ZERSTÖRT");

        g.carve(Vec3::new(48.0, 9.0, 46.0), 2.0, 2);
        assert!(!g.objectives[2].destroyed, "ein Pfeiler trägt noch");
        g.carve(Vec3::new(54.0, 9.0, 46.0), 2.0, 3);
        assert!(g.objectives[2].destroyed, "{}", g.objectives[2].progress());

        g.carve(Vec3::new(62.0, 8.5, 62.6), 2.5, 4);
        assert!(g.objectives[1].destroyed);
        assert!(g.finished.is_none(), "Bunker steht noch");

        // Bunker: Krater in Reihe über die Wände, bis er fällt.
        let mut n = 0;
        while !g.objectives[3].destroyed && n < 60 {
            let x = 29.5 + (n % 6) as f32 * 2.0;
            let z = if n / 6 % 2 == 0 { 62.2 } else { 69.8 };
            g.carve(Vec3::new(x, 9.0 + (n / 12) as f32 * 1.5, z), 4.0, 10 + n);
            n += 1;
        }
        assert!(
            g.objectives[3].destroyed,
            "Bunker nach {n} Kratern bei {}",
            g.objectives[3].progress()
        );
        assert!(g.finished.is_some());
        assert!(g.notice.as_ref().unwrap().0.starts_with("ALLE ZIELE ZERSTÖRT IN"));
        let hud = g
            .extras(&g.view(0.0, 0.0), true, (480, 270), &[[200; 3]; 64])
            .hud
            .unwrap();
        assert!(hud.pixels().filter(|p| p.0[3] > 0).count() > 500, "Zielanzeige fehlt");
    }

    /// Die Bauten im Steinbruch (K-17) stehen von selbst und stürzen als ein großer Trümmerkörper ein,
    /// wenn ihre Stützen weg sind. Ohne Fässer, damit nur die gezielten Krater zählen.
    #[test]
    fn quarry_structures_collapse_when_their_supports_go() {
        // (Name, Krater nacheinander, mindestens so viele Voxel im Trümmer)
        let cases: [(&str, Craters, usize); 3] = [
            ("Schornstein", &[([62.0, 16.6, 27.0], 2.5)], 700),
            ("Wasserturm", &[([62.0, 8.5, 62.6], 2.5)], 2000),
            (
                "Förderbrücke",
                &[([48.0, 9.0, 46.0], 2.0), ([54.0, 9.0, 46.0], 2.0)],
                350,
            ),
        ];
        for (name, craters, min_voxels) in cases {
            let mut g = quarry();
            let mut fallen = 0;
            for (i, &(at, r)) in craters.iter().enumerate() {
                g.carve(Vec3::from(at), r, 77 + i as u32);
                let c = g.last_collapse.as_ref().unwrap();
                if i + 1 < craters.len() {
                    assert_eq!(c.pieces, 0, "{name}: steht nach dem ersten Krater nicht mehr");
                }
                fallen += c.voxels;
            }
            assert!(!g.debris.is_empty(), "{name}: kein Trümmerkörper");
            assert!(fallen >= min_voxels, "{name}: nur {fallen} Voxel eingestürzt");
        }
    }
}
