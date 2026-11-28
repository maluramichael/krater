//! Spieler: Kapsel mit Ego-Steuerung, Schwerkraft, Springen, Ducken, Stufen und Rutschen,
//! Kollision direkt gegen das SDF der Welt.
//!
//! Die Kapsel ist eine Reihe von Kugeln (Radius `RADIUS`) entlang der Hochachse. Liegt eine Kugel im
//! Fels (Abstand minus Radius negativ), wird der Spieler herausgeschoben und die Geschwindigkeit gegen
//! diese Fläche abgeschnitten. An Wänden, Decken und steilen Hängen entlang des SDF-Gradienten (dort
//! rutscht man ab), an begehbaren Böden senkrecht nach oben, damit man auf Hängen nicht wegdriftet. Bewegungen werden in Substeps von
//! höchstens `MAX_SUBSTEP` zerlegt, damit auch bei 20 m/s nichts durchtunnelt.
//! Die Simulation läuft im festen Takt `TICK` (60 Hz), gerendert wird interpoliert ([`FixedStep`]).

use crate::world::{Sampler, World};
use glam::{Vec2, Vec3};

pub const TICK: f32 = 1.0 / 60.0;
pub const RADIUS: f32 = 0.35;
pub const HEIGHT_STANDING: f32 = 1.8;
pub const HEIGHT_CROUCHED: f32 = 1.1;
/// Augenhöhe über den Füßen.
pub const EYE_STANDING: f32 = 1.6;
pub const EYE_CROUCHED: f32 = 0.95;

pub const WALK_SPEED: f32 = 5.0;
pub const SPRINT_SPEED: f32 = 8.0;
pub const CROUCH_SPEED: f32 = 2.5;
pub const GROUND_ACCEL: f32 = 60.0;
pub const AIR_ACCEL: f32 = 10.0;
pub const GRAVITY: f32 = 20.0;
pub const JUMP_SPEED: f32 = 6.5;
/// Höchste Stufe, die der Spieler ohne Springen nimmt.
pub const STEP_HEIGHT: f32 = 0.4;
/// Flächen mit Normale steiler als das (cos 45°) sind keine Böden, dort rutscht der Spieler.
pub const MIN_GROUND_NORMAL_Y: f32 = 0.7;
/// Größte Strecke pro Substep, deutlich unter dem Radius.
pub const MAX_SUBSTEP: f32 = 0.15;
/// Feinere Substeps beim senkrechten Absetzen: Auf Kanten dringt die Kugel sonst so tief ein, dass die
/// Normale zu waagerecht wird und der Spieler von der Stufe rutscht.
const SETTLE_SUBSTEP: f32 = 0.04;
/// Mindestreichweite des angehobenen Versuchs, wenn der normale Zug blockiert ist: Mit runder
/// Unterseite muss der Mittelpunkt so weit über die Kante, dass die Kante als Boden zählt.
const STEP_REACH: f32 = 0.15;
/// Wie weit unter den Füßen noch Boden gilt.
const GROUND_PROBE: f32 = 0.06;
/// Schrittweite für den Gradienten: örtlich, damit Boden und Wand in Ecken nicht verschmieren.
const GRADIENT_STEP: f32 = 0.02;

/// Wie eine Berührung aufgelöst wird: Wohin schieben und gegen welche Richtung die Geschwindigkeit
/// abschneiden. Begehbarer Boden senkrecht nach oben (kein Wegdriften am Hang). Wände und steile
/// Hänge nur waagerecht: Im Voxelgitter mischt das Feld in Ecken Boden und Wand, eine Aufwärts-
/// komponente würde den Spieler sonst Wände hochschieben. Abwärts gerichtete Flächen (Decken) entlang
/// der Normale. Liefert (Verschiebung, Normale fürs Abschneiden).
fn push_out(n: Vec3, depth: f32) -> (Vec3, Vec3) {
    if n.y >= MIN_GROUND_NORMAL_Y {
        (Vec3::Y * (depth / n.y), Vec3::Y)
    } else if n.y > 0.0 {
        let h = Vec3::new(n.x, 0.0, n.z);
        let len = h.length();
        if len < 1e-4 {
            return (Vec3::Y * depth, Vec3::Y);
        }
        let h = h / len;
        // Tiefe entlang der Normalen, waagerecht gemessen ist der Weg um 1 / cos länger.
        (h * (depth / len.max(0.5)), h)
    } else {
        (n * depth, n)
    }
}

/// Eingabe für einen Tick. `forward` und `right` in [-1, 1], `yaw` in Grad (wie die Kamera).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PlayerInput {
    pub forward: f32,
    pub right: f32,
    pub jump: bool,
    pub crouch: bool,
    pub sprint: bool,
    pub yaw: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Player {
    /// Fußpunkt (Unterkante der Kapsel).
    pub position: Vec3,
    pub velocity: Vec3,
    pub on_ground: bool,
    pub crouched: bool,
    /// Aktuelle Höhe der Kapsel (zwischen geduckt und stehend).
    pub height: f32,
    /// Aktuelle Augenhöhe, gleitet beim Ducken.
    pub eye_height: f32,
}

/// Mittelpunkte der Kollisionskugeln für eine Kapsel der Höhe `height` mit Fußpunkt `feet`.
fn sphere_centers(feet: Vec3, height: f32) -> impl Iterator<Item = Vec3> {
    let span = (height - 2.0 * RADIUS).max(0.0);
    let n = (span / RADIUS).ceil().max(1.0) as usize;
    (0..=n).map(move |i| feet + Vec3::Y * (RADIUS + span * i as f32 / n as f32))
}

impl Player {
    pub fn new(feet: Vec3) -> Self {
        Self {
            position: feet,
            velocity: Vec3::ZERO,
            on_ground: false,
            crouched: false,
            height: HEIGHT_STANDING,
            eye_height: EYE_STANDING,
        }
    }

    pub fn eye(&self) -> Vec3 {
        self.position + Vec3::Y * self.eye_height
    }

    /// Schiebt die Kapsel aus dem Fels und sammelt die Richtungen, gegen die die Geschwindigkeit
    /// abgeschnitten wird.
    fn resolve(&mut self, s: &mut Sampler, contacts: &mut Vec<Vec3>) {
        for _ in 0..6 {
            let mut moved = false;
            for c in sphere_centers(self.position, self.height) {
                let d = s.sample(c) - RADIUS;
                if d < 0.0 {
                    let n = s.gradient_step(c, GRADIENT_STEP).try_normalize().unwrap_or(Vec3::Y);
                    let (shift, clip) = push_out(n, -d + 1e-4);
                    self.position += shift;
                    contacts.push(clip);
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
    }

    /// Bewegt um `delta` in Substeps, schiebt nach jedem heraus und schneidet die Geschwindigkeit
    /// an den berührten Flächen ab.
    fn slide(&mut self, s: &mut Sampler, delta: Vec3) -> Vec<Vec3> {
        self.slide_with(s, delta, MAX_SUBSTEP)
    }

    fn slide_with(&mut self, s: &mut Sampler, delta: Vec3, max_substep: f32) -> Vec<Vec3> {
        let steps = (delta.length() / max_substep).ceil().max(1.0) as usize;
        let part = delta / steps as f32;
        let mut contacts = Vec::new();
        for _ in 0..steps {
            self.position += part;
            let before = contacts.len();
            self.resolve(s, &mut contacts);
            for n in &contacts[before..] {
                let into = self.velocity.dot(*n);
                if into < 0.0 {
                    self.velocity -= *n * into;
                }
            }
        }
        contacts
    }

    /// Boden direkt unter den Füßen? Liefert dessen Normale.
    fn ground_below(&self, s: &mut Sampler) -> Option<Vec3> {
        let c = self.position + Vec3::Y * (RADIUS - GROUND_PROBE);
        if s.sample(c) - RADIUS < 0.0 {
            let n = s.gradient_step(c, GRADIENT_STEP).try_normalize().unwrap_or(Vec3::Y);
            if n.y >= MIN_GROUND_NORMAL_Y {
                return Some(n);
            }
        }
        None
    }

    /// Passt eine Kapsel der Höhe `height` an die aktuelle Stelle, ohne dass der Kopf im Fels steckt?
    fn fits(&self, s: &mut Sampler, height: f32) -> bool {
        sphere_centers(self.position, height).all(|c| s.sample(c) - RADIUS > -0.01)
    }

    /// Waagerechte Bewegung am Boden mit Stufenlogik: normal gleiten und alternativ um `STEP_HEIGHT`
    /// angehoben gleiten und wieder absetzen. Gewonnen hat, was waagerecht weiter kommt.
    fn ground_move(&mut self, s: &mut Sampler, delta: Vec3) {
        let start = *self;
        self.slide(s, delta);
        let plain = *self;
        // Fortschritt in Bewegungsrichtung, vorzeichenbehaftet: Zurückgeschoben zählt negativ.
        let dir = Vec2::new(delta.x, delta.z).normalize_or_zero();
        let progress = |p: Vec3| Vec2::new(p.x - start.position.x, p.z - start.position.z).dot(dir);
        let plain_progress = progress(plain.position);

        *self = start;
        self.position.y += STEP_HEIGHT;
        if !self.fits(s, self.height) {
            *self = plain;
            return;
        }
        let len = delta.length();
        let reach = if plain_progress < len * 0.5 && len > 1e-6 {
            delta * (STEP_REACH.max(len) / len)
        } else {
            delta
        };
        self.slide(s, reach);
        // Absetzen: ein Stück tiefer als angehoben, der Boden schiebt zurück.
        let down = Vec3::new(0.0, -(STEP_HEIGHT + GROUND_PROBE), 0.0);
        let vy = self.velocity.y;
        self.slide_with(s, down, SETTLE_SUBSTEP);
        self.velocity.y = vy;
        let stepped_progress = progress(self.position);
        let landed = self.ground_below(s).is_some();
        if !(landed && stepped_progress > plain_progress + 1e-3) {
            *self = plain;
        }
    }

    /// Ein Simulationsschritt von `dt` Sekunden (normal `TICK`).
    pub fn tick(&mut self, world: &World, input: &PlayerInput, dt: f32) {
        let mut s = Sampler::new(world);

        // Ducken: sofort kleiner, aufstehen nur mit Platz über dem Kopf.
        if input.crouch {
            self.crouched = true;
        } else if self.crouched && self.fits(&mut s, HEIGHT_STANDING) {
            self.crouched = false;
        }
        self.height = if self.crouched {
            HEIGHT_CROUCHED
        } else {
            HEIGHT_STANDING
        };
        let eye_target = if self.crouched { EYE_CROUCHED } else { EYE_STANDING };
        self.eye_height += (eye_target - self.eye_height) * (1.0 - (-dt * 15.0).exp());

        // Gewünschte Richtung in der Ebene aus Gier und Eingabe.
        let (sy, cy) = input.yaw.to_radians().sin_cos();
        let forward = Vec3::new(-sy, 0.0, -cy);
        let right = Vec3::new(cy, 0.0, -sy);
        let wish = (forward * input.forward + right * input.right).clamp_length_max(1.0);
        let speed = if self.crouched {
            CROUCH_SPEED
        } else if input.sprint {
            SPRINT_SPEED
        } else {
            WALK_SPEED
        };
        let target = wish * speed;
        let accel = if self.on_ground { GROUND_ACCEL } else { AIR_ACCEL };
        let horiz = Vec3::new(self.velocity.x, 0.0, self.velocity.z);
        let diff = target - horiz;
        let change = diff.clamp_length_max(accel * dt);
        self.velocity.x += change.x;
        self.velocity.z += change.z;

        if self.on_ground && input.jump {
            self.velocity.y = JUMP_SPEED;
            self.on_ground = false;
        }
        self.velocity.y -= GRAVITY * dt;

        let delta = self.velocity * dt;
        let was_on_ground = self.on_ground;
        if self.on_ground {
            self.ground_move(&mut s, Vec3::new(delta.x, 0.0, delta.z));
            self.slide(&mut s, Vec3::new(0.0, delta.y, 0.0));
        } else {
            self.slide(&mut s, delta);
        }

        // Bergab und Stufen hinunter am Boden bleiben, statt kurz abzuheben.
        if was_on_ground && self.velocity.y <= 0.0 && self.ground_below(&mut s).is_none() {
            let before = *self;
            let vy = self.velocity.y;
            self.slide_with(&mut s, Vec3::new(0.0, -STEP_HEIGHT, 0.0), SETTLE_SUBSTEP);
            self.velocity.y = vy;
            if self.ground_below(&mut s).is_none() {
                *self = before;
            }
        }

        match self.ground_below(&mut s) {
            Some(_) if self.velocity.y <= 0.0 => {
                self.on_ground = true;
                self.velocity.y = 0.0;
            }
            _ => self.on_ground = false,
        }
    }
}

/// Fester Takt mit Rest für die Interpolation: `advance` liefert, wie viele Ticks fällig sind,
/// `alpha` den Anteil des angebrochenen Ticks (0 bis unter 1).
#[derive(Debug, Clone, Copy, Default)]
pub struct FixedStep {
    acc: f32,
}

impl FixedStep {
    /// Höchstens so viele Ticks pro Bild, damit ein Hänger nicht in eine Aufholspirale führt.
    pub const MAX_TICKS: u32 = 8;

    pub fn advance(&mut self, frame_dt: f32) -> u32 {
        self.acc += frame_dt.max(0.0);
        let mut n = 0;
        while self.acc >= TICK && n < Self::MAX_TICKS {
            self.acc -= TICK;
            n += 1;
        }
        if n == Self::MAX_TICKS {
            self.acc = self.acc.min(TICK);
        }
        n
    }

    pub fn alpha(&self) -> f32 {
        (self.acc / TICK).clamp(0.0, 0.999)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bake::bake;
    use crate::brush::{Form, Op};
    use crate::map::{Brush, Fog, Map, MaterialName};

    /// Ein Raum 30 x 10 x 30 m mit Boden auf y = 2 m, dazu weitere Brushes.
    fn room(extra: Vec<Brush>) -> World {
        let mut brushes = vec![Brush {
            op: Op::Air,
            form: Form::Box {
                size: [30.0, 10.0, 30.0],
            },
            pos: [16.0, 7.0, 16.0],
            rot: [0.0; 3],
            material: MaterialName::Fels,
            fest: false,
        }];
        brushes.extend(extra);
        bake(&Map {
            name: "test".into(),
            size: [32.0, 16.0, 32.0],
            base_material: MaterialName::Fels,
            bedrock: 1.0,
            brushes,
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

    fn solid_box(center: [f32; 3], size: [f32; 3], rot: [f32; 3]) -> Brush {
        Brush {
            op: Op::Solid,
            form: Form::Box { size },
            pos: center,
            rot,
            material: MaterialName::Beton,
            fest: false,
        }
    }

    fn run(world: &World, p: &mut Player, input: PlayerInput, seconds: f32) {
        for _ in 0..(seconds / TICK).round() as usize {
            p.tick(world, &input, TICK);
        }
    }

    /// Nach +x laufen (Gier -90 Grad schaut nach +x).
    fn east() -> PlayerInput {
        PlayerInput {
            forward: 1.0,
            yaw: -90.0,
            ..Default::default()
        }
    }

    #[test]
    fn falls_to_the_floor_and_stands_still() {
        let w = room(vec![]);
        let mut p = Player::new(Vec3::new(16.0, 8.0, 16.0));
        run(&w, &mut p, PlayerInput::default(), 2.0);
        assert!(p.on_ground, "steht nicht");
        assert!((p.position.y - 2.0).abs() < 0.05, "Füße bei {}", p.position.y);
        let rest = p.position;
        run(&w, &mut p, PlayerInput::default(), 2.0);
        assert!(
            (p.position - rest).length() < 1e-3,
            "rutscht: {} -> {}",
            rest,
            p.position
        );
        assert!(p.velocity.length() < 1e-3);
    }

    #[test]
    fn walks_and_jumps() {
        let w = room(vec![]);
        let mut p = Player::new(Vec3::new(8.0, 2.0, 16.0));
        run(&w, &mut p, PlayerInput::default(), 0.5);
        run(&w, &mut p, east(), 1.0);
        assert!((p.velocity.x - WALK_SPEED).abs() < 0.1, "v {}", p.velocity);
        assert!(p.position.x > 12.0 && p.position.x < 13.5, "x {}", p.position.x);
        // Sprung: höchster Punkt etwa v²/2g über dem Boden.
        let mut peak: f32 = 0.0;
        let jump = PlayerInput {
            jump: true,
            ..Default::default()
        };
        p.tick(&w, &jump, TICK);
        for _ in 0..60 {
            p.tick(&w, &PlayerInput::default(), TICK);
            peak = peak.max(p.position.y - 2.0);
        }
        let expected = JUMP_SPEED * JUMP_SPEED / (2.0 * GRAVITY);
        assert!((peak - expected).abs() < 0.1, "Sprunghöhe {peak}, erwartet {expected}");
        assert!(p.on_ground);
    }

    #[test]
    fn wall_stops_the_player() {
        // Wand ab x = 20 m, 1 m dick.
        let w = room(vec![solid_box([20.5, 5.0, 16.0], [1.0, 6.0, 30.0], [0.0; 3])]);
        let mut p = Player::new(Vec3::new(15.0, 2.0, 16.0));
        run(&w, &mut p, east(), 3.0);
        assert!(p.position.x < 20.0 - RADIUS + 0.05, "x {}", p.position.x);
        assert!(
            p.position.x > 20.0 - RADIUS - 0.1,
            "steht nicht an der Wand: x {}",
            p.position.x
        );
        // An der Wand schwebt die Kapsel ein paar Zentimeter: In der Raumecke liegt das trilinear
        // interpolierte Feld unter dem echten Abstand (Grenze des 0,25-m-Gitters).
        assert!((p.position.y - 2.0).abs() < 0.1, "y {}", p.position.y);
    }

    #[test]
    fn small_step_is_climbed_tall_step_is_not() {
        for (h, climbs) in [(0.3, true), (0.6, false)] {
            // Absatz ab x = 18 m mit Höhe h über dem Boden.
            let w = room(vec![solid_box(
                [24.0, 2.0 + h / 2.0 - 0.5, 16.0],
                [12.0, h + 1.0, 30.0],
                [0.0; 3],
            )]);
            let mut p = Player::new(Vec3::new(14.0, 2.0, 16.0));
            run(&w, &mut p, PlayerInput::default(), 0.3);
            run(&w, &mut p, east(), 2.0);
            if climbs {
                assert!(p.position.x > 19.0, "{h} m: nicht hoch, x {}", p.position.x);
                assert!((p.position.y - (2.0 + h)).abs() < 0.06, "{h} m: y {}", p.position.y);
            } else {
                assert!(p.position.x < 18.0, "{h} m: trotzdem hoch, x {}", p.position.x);
                assert!((p.position.y - 2.0).abs() < 0.1, "{h} m: y {}", p.position.y);
            }
        }
    }

    #[test]
    fn steps_work_at_every_speed_up_to_the_limit() {
        // Laufzeit je Fall so, dass der Spieler auf der 12 m langen Stufe endet.
        for (h, input, seconds) in [
            (0.3, PlayerInput { sprint: true, ..east() }, 1.0),
            (0.3, PlayerInput { crouch: true, ..east() }, 3.0),
            (0.38, east(), 1.8),
        ] {
            let w = room(vec![solid_box(
                [24.0, 2.0 + h / 2.0 - 0.5, 16.0],
                [12.0, h + 1.0, 30.0],
                [0.0; 3],
            )]);
            let mut p = Player::new(Vec3::new(14.0, 2.0, 16.0));
            run(&w, &mut p, PlayerInput::default(), 0.3);
            run(&w, &mut p, input, seconds);
            assert!(p.position.x > 19.0, "{h} m {input:?}: x {}", p.position.x);
            assert!(
                (p.position.y - (2.0 + h)).abs() < 0.06,
                "{h} m {input:?}: y {}, x {}",
                p.position.y,
                p.position.x
            );
        }
    }

    #[test]
    fn no_tunneling_at_twenty_meters_per_second() {
        // Dünne Wand (0,5 m) quer und dünner Boden über einer Grube.
        let w = room(vec![solid_box([20.25, 5.0, 16.0], [0.5, 6.0, 30.0], [0.0; 3])]);
        let mut p = Player::new(Vec3::new(14.0, 2.0, 16.0));
        run(&w, &mut p, PlayerInput::default(), 0.2);
        p.velocity = Vec3::new(20.0, 0.0, 0.0);
        p.on_ground = false;
        for _ in 0..60 {
            let v = p.velocity;
            p.tick(&w, &PlayerInput::default(), TICK);
            // Ständig 20 m/s gegen die Wand drücken.
            p.velocity.x = v.x.max(20.0);
        }
        assert!(p.position.x < 20.0, "durch die Wand: x {}", p.position.x);

        let floor = room(vec![]);
        let mut p = Player::new(Vec3::new(16.0, 6.0, 16.0));
        p.velocity = Vec3::new(0.0, -20.0, 0.0);
        for _ in 0..30 {
            p.tick(&floor, &PlayerInput::default(), TICK);
        }
        assert!((p.position.y - 2.0).abs() < 0.06, "durch den Boden: y {}", p.position.y);
    }

    #[test]
    fn steep_slope_slides_gentle_slope_holds() {
        // Hangoberfläche bei x = 17 m liegt für 60 Grad bei 7,7 m, für 25 Grad bei 4,7 m.
        for (angle, slides, spawn_y) in [(60.0_f32, true, 8.5), (25.0, false, 5.5)] {
            // Große, um die Z-Achse gekippte Platte als Hang.
            let w = room(vec![solid_box([16.0, 2.0, 16.0], [16.0, 4.0, 20.0], [0.0, 0.0, angle])]);
            let mut p = Player::new(Vec3::new(17.0, spawn_y, 16.0));
            run(&w, &mut p, PlayerInput::default(), 0.6);
            let a = p.position;
            run(&w, &mut p, PlayerInput::default(), 0.25);
            let dropped = a.y - p.position.y;
            if slides {
                assert!(dropped > 0.1, "{angle} Grad: rutscht nicht ({dropped} m)");
            } else {
                assert!(dropped.abs() < 0.02, "{angle} Grad: rutscht ({dropped} m)");
            }
        }
    }

    #[test]
    fn crouch_lowers_eye_and_needs_headroom_to_stand() {
        // Decke auf 3,4 m über einem Teil des Bodens: geduckt passt man drunter, stehend nicht.
        let w = room(vec![solid_box([20.0, 4.4, 16.0], [6.0, 2.0, 30.0], [0.0; 3])]);
        let mut p = Player::new(Vec3::new(20.0, 2.0, 16.0));
        let crouch = PlayerInput {
            crouch: true,
            ..Default::default()
        };
        run(&w, &mut p, crouch, 1.0);
        assert!(p.crouched);
        assert!((p.eye_height - EYE_CROUCHED).abs() < 0.02);
        run(&w, &mut p, PlayerInput::default(), 0.5);
        assert!(p.crouched, "steht unter der niedrigen Decke auf");
        run(&w, &mut p, PlayerInput { crouch: true, ..east() }, 2.0);
        run(&w, &mut p, PlayerInput::default(), 0.5);
        assert!(!p.crouched, "steht nach dem Hinausgehen nicht auf");
        assert!((p.eye_height - EYE_STANDING).abs() < 0.05);
    }

    #[test]
    fn fixed_step_counts_ticks_and_keeps_alpha() {
        let mut f = FixedStep::default();
        assert_eq!(f.advance(TICK * 2.5), 2);
        assert!((f.alpha() - 0.5).abs() < 1e-3);
        assert_eq!(f.advance(TICK * 0.6), 1);
        assert!((f.alpha() - 0.1).abs() < 1e-3);
        assert_eq!(f.advance(10.0), FixedStep::MAX_TICKS);
        assert!(f.alpha() < 1.0);
    }
}
