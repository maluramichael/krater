//! Objekte aus den Karten-Entities, die im Spiel leben.
//!
//! Munitionskisten (K-15): Die Kiste selbst ist ein Rost-Brush im SDF, die Entity markiert nur die
//! Stelle (Unterkante). Über verfügbaren Kisten schwebt ein leuchtendes Symbol. Wer nah genug steht,
//! bekommt die Munition aller Waffen bis zum Startwert aufgefüllt, danach ist die Kiste 30 s leer.
//! Der Pickup hängt an der Stelle, nicht am Brush: Ist die Kiste weggesprengt, liegt die Munition
//! trotzdem dort.
//!
//! Sprengfässer (K-16): eigene Objekte außerhalb des SDF. Drei Gewehrtreffer oder eine Explosion in
//! der Nähe zünden ein Fass, nach einer kurzen Verzögerung (länger mit dem Abstand zur auslösenden
//! Explosion) geht es mit einem 2,5-m-Krater hoch. So läuft eine Kette über mehrere Ticks, statt
//! alle Krater in einem Frame zu schneiden. Fehlt der Boden unter einem Fass, fällt es.

use crate::map::Entity;
use crate::material;
use crate::mesh::Mesh;
use crate::world::{Sampler, World};
use glam::Vec3;

/// Fass: Radius und Höhe (Meter).
pub const BARREL_RADIUS: f32 = 0.35;
pub const BARREL_HEIGHT: f32 = 1.0;
/// Kugel um die Fassmitte, an der Kugeln und Raketen hängen bleiben.
pub const BARREL_HIT_RADIUS: f32 = 0.5;
/// Krater eines explodierenden Fasses.
pub const BARREL_CRATER_M: f32 = 2.5;
/// Rückstoß auf den Spieler (wie Rakete und Haftladung, m/s am Explosionsort).
pub const BARREL_PUSH: f32 = 14.0;
/// So viele Gewehrtreffer zünden ein Fass.
pub const BULLETS_TO_IGNITE: u32 = 3;
/// Zünder nach Gewehrtreffern (Sekunden).
const BULLET_FUSE: f32 = 0.05;
/// Grundverzögerung in einer Kette plus Anteil pro Meter Abstand. Lang genug, dass man das Fass fliegen
/// sieht (K-22).
const CHAIN_FUSE: f32 = 0.3;
const CHAIN_FUSE_PER_M: f32 = 0.08;
/// So schnell (m/s) schleudert eine Explosion ein Fass direkt daneben weg, weiter weg weniger.
const BLAST_THROW: f32 = 14.0;
/// Höchstens so viele Fässer explodieren im selben Tick, der Rest folgt im nächsten (K-25: eins, ein Fass kostet mit Abtrag und Flood-Fill etwa 5 ms).
pub const MAX_BLASTS_PER_TICK: usize = 1;
const GRAVITY: f32 = 20.0;

/// Waagerechter Abstand von der Kistenmitte zur Spielerachse, ab dem man aufsammelt (Meter). Die Kiste
/// ist 1 m breit, die Kapsel hat 0,35 m Radius: Wer an der Kiste steht, ist nah genug.
pub const PICKUP_REACH: f32 = 1.4;
/// So lange bleibt eine Kiste nach dem Aufsammeln leer (Sekunden).
pub const RESPAWN_S: f32 = 30.0;
/// Material für leuchtende, unbeleuchtete Flächen (wie die Partikel, siehe `scene.wgsl`).
const MAT_GLOW: u32 = 100;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pickup {
    /// Mitte der Unterseite der Kiste.
    pub position: Vec3,
    /// Restzeit bis zum Respawn, 0 heißt verfügbar.
    pub respawn: f32,
    /// Geschwindigkeit beim Fliegen und Fallen (m/s), null im Stand.
    pub velocity: Vec3,
}

impl Pickup {
    pub fn new(position: Vec3) -> Self {
        Self {
            position,
            respawn: 0.0,
            velocity: Vec3::ZERO,
        }
    }

    pub fn available(&self) -> bool {
        self.respawn <= 0.0
    }

    /// Erreicht ein Spieler mit Füßen bei `feet` und Höhe `height` die Kiste?
    pub fn reaches(&self, feet: Vec3, height: f32) -> bool {
        let d = Vec3::new(self.position.x - feet.x, 0.0, self.position.z - feet.z).length();
        d <= PICKUP_REACH && self.position.y >= feet.y - 0.8 && self.position.y <= feet.y + height
    }
}

/// Alle Munitionskisten einer Karte.
pub fn pickups(entities: &[Entity]) -> Vec<Pickup> {
    entities
        .iter()
        .filter_map(|e| match e {
            Entity::Munitionskiste { pos } => Some(Pickup::new(Vec3::from(*pos))),
            _ => None,
        })
        .collect()
}

/// Kiste: halbe Kantenlängen (Meter), lang entlang X.
pub const CRATE_HALF: Vec3 = Vec3::new(0.5, 0.3, 0.35);
/// Kreis, mit dem die Kiste den Spieler wegschiebt (Radius in Metern).
pub const CRATE_PUSH_RADIUS: f32 = 0.45;

/// Fliegen und fallen: Schwerkraft, Schritte von höchstens 0,1 m. `position` ist die Mitte der
/// Unterseite, `radius` der Körper darüber (eine Kugel auf Höhe `radius`), damit er auch seitlich nicht
/// in Wände fliegt. Trifft er das Terrain, bleibt er stehen und fällt danach senkrecht, falls unter ihm
/// Luft ist. Ein stehender Gegenstand auf Boden kostet nur eine Abfrage.
fn settle(position: &mut Vec3, velocity: &mut Vec3, radius: f32, s: &mut Sampler, dt: f32) {
    if *velocity == Vec3::ZERO && s.sample(*position) <= 0.08 {
        return;
    }
    velocity.y -= GRAVITY * dt;
    let delta = *velocity * dt;
    let steps = (delta.length() / 0.1).ceil().max(1.0) as usize;
    for _ in 0..steps {
        let next = *position + delta / steps as f32;
        let body = next + Vec3::Y * radius;
        if s.sample(next) <= 0.0 || s.sample(body) <= radius * 0.9 {
            *velocity = Vec3::ZERO;
            break;
        }
        *position = next;
    }
}

/// Kisten herunterzählen und fallen lassen, wenn ihr Boden weggesprengt ist.
pub fn tick_pickups(pickups: &mut [Pickup], world: &World, dt: f32) {
    let mut s = Sampler::new(world);
    for p in pickups {
        p.respawn = (p.respawn - dt).max(0.0);
        settle(&mut p.position, &mut p.velocity, CRATE_HALF.z, &mut s, dt);
    }
}

/// Munitionskisten aus Metallplatten mit Rostbändern (Texturen der Welt). Leere Kisten stehen mit
/// offenem Deckel und dunklem Inneren da.
pub fn crate_mesh(pickups: &[Pickup]) -> Mesh {
    let mut m = Mesh::default();
    let (wood, band, lid_col, dark) = (
        [0.42, 0.28, 0.14],
        [0.16, 0.15, 0.14],
        [0.48, 0.33, 0.17],
        [0.04, 0.035, 0.03],
    );
    let h = CRATE_HALF;
    let axes = [Vec3::X, Vec3::Y, Vec3::Z];
    for p in pickups {
        let c = p.position + Vec3::Y * h.y;
        let start = m.vertices.len();
        m.push_oriented_box(c, h, axes, wood);
        textured(&mut m, start, material::METALL);
        let start = m.vertices.len();
        for x in [-0.36f32, 0.36] {
            m.push_oriented_box(c + Vec3::X * x, Vec3::new(0.05, h.y + 0.01, h.z + 0.01), axes, band);
        }
        textured(&mut m, start, material::ROST);
        let lid_start;
        let top = c + Vec3::Y * h.y;
        if p.available() {
            lid_start = m.vertices.len();
            m.push_oriented_box(
                top + Vec3::Y * 0.04,
                Vec3::new(h.x + 0.02, 0.04, h.z + 0.02),
                axes,
                lid_col,
            );
        } else {
            // Dunkles Inneres, Deckel um die hintere Kante (-Z) 110 Grad aufgeklappt.
            m.push_oriented_box(
                top + Vec3::Y * 0.005,
                Vec3::new(h.x - 0.05, 0.005, h.z - 0.05),
                axes,
                dark,
            );
            let a = 110f32.to_radians();
            let (sa, ca) = a.sin_cos();
            let up = Vec3::new(0.0, ca, -sa);
            let fwd = Vec3::new(0.0, sa, ca);
            let hinge = top - Vec3::Z * (h.z + 0.02);
            let center = hinge + fwd * (h.z + 0.02) + up * 0.04;
            lid_start = m.vertices.len();
            m.push_oriented_box(
                center,
                Vec3::new(h.x + 0.02, 0.04, h.z + 0.02),
                [Vec3::X, up, fwd],
                lid_col,
            );
        }
        textured(&mut m, lid_start, material::METALL);
    }
    m
}

/// Eckpunkte ab `from` bekommen eine Material-Textur (die Farbe gilt dann nur als Ersatz).
fn textured(m: &mut Mesh, from: usize, mat: material::Material) {
    for v in &mut m.vertices[from..] {
        v.material = mat as u32;
    }
}

/// Schwebendes Symbol über jeder verfügbaren Kiste: drei leuchtende Patronen, die sich drehen und
/// leicht auf und ab wippen.
pub fn pickup_mesh(pickups: &[Pickup], time: f32) -> Mesh {
    let mut m = Mesh::default();
    for (i, p) in pickups.iter().enumerate().filter(|(_, p)| p.available()) {
        let phase = i as f32 * 1.7;
        let center = p.position + Vec3::Y * (1.35 + (time * 2.2 + phase).sin() * 0.08);
        let a = time * 1.6 + phase;
        let right = Vec3::new(a.cos(), 0.0, a.sin());
        let back = right.cross(Vec3::Y);
        let axes = [right, Vec3::Y, back];
        for k in [-1.0f32, 0.0, 1.0] {
            let at = center + right * (k * 0.17);
            // Hülse in Messing, Spitze heller.
            m.push_oriented_box(at, Vec3::new(0.05, 0.13, 0.05), axes, [0.85, 0.62, 0.18]);
            m.push_oriented_box(
                at + Vec3::Y * 0.17,
                Vec3::new(0.042, 0.042, 0.042),
                axes,
                [0.95, 0.85, 0.5],
            );
        }
    }
    for v in &mut m.vertices {
        v.material = MAT_GLOW;
    }
    m
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Barrel {
    /// Mitte der Unterseite.
    pub position: Vec3,
    /// Geschwindigkeit beim Fliegen und Fallen (m/s), null im Stand.
    pub velocity: Vec3,
    /// Gewehrtreffer bisher.
    pub hits: u32,
    /// Restzeit bis zur Explosion, `None` solange nicht gezündet.
    pub fuse: Option<f32>,
}

impl Barrel {
    pub fn new(position: Vec3) -> Self {
        Self {
            position,
            velocity: Vec3::ZERO,
            hits: 0,
            fuse: None,
        }
    }

    pub fn center(&self) -> Vec3 {
        self.position + Vec3::Y * (BARREL_HEIGHT * 0.5)
    }

    /// Zünden. Ein schon laufender, kürzerer Zünder bleibt.
    pub fn ignite(&mut self, delay: f32) {
        self.fuse = Some(self.fuse.map_or(delay, |f| f.min(delay)));
    }

    /// Ein Gewehrtreffer. Der dritte zündet.
    pub fn shot(&mut self) {
        self.hits += 1;
        if self.hits >= BULLETS_TO_IGNITE {
            self.ignite(BULLET_FUSE);
        }
    }
}

/// Alle Sprengfässer einer Karte.
pub fn barrels(entities: &[Entity]) -> Vec<Barrel> {
    entities
        .iter()
        .filter_map(|e| match e {
            Entity::Fass { pos } => Some(Barrel::new(Vec3::from(*pos))),
            _ => None,
        })
        .collect()
}

/// Explosion mit Kraterradius `radius` bei `at`: zündet Fässer in Reichweite, je weiter weg, desto später,
/// und schleudert sie schräg nach oben vom Knall weg (K-22). Sie gehen dann dort hoch, wo sie landen.
pub fn ignite_near(barrels: &mut [Barrel], at: Vec3, radius: f32) {
    let reach = radius + 1.5;
    for b in barrels {
        let c = b.center();
        let d = c.distance(at);
        if d < reach {
            b.ignite(CHAIN_FUSE + d * CHAIN_FUSE_PER_M);
            let away = (c - at).with_y(0.0).normalize_or_zero();
            let dir = (away + Vec3::Y * 1.2).normalize();
            b.velocity += dir * BLAST_THROW * (1.0 - d / reach).max(0.3);
        }
    }
}

/// Fallen, Zünder herunterzählen. Liefert die Mitten der Fässer, die jetzt explodieren (höchstens
/// [`MAX_BLASTS_PER_TICK`]) und nimmt sie aus der Liste. Fässer unter der Karte verschwinden.
pub fn tick_barrels(barrels: &mut Vec<Barrel>, world: &World, dt: f32) -> Vec<Vec3> {
    let mut s = Sampler::new(world);
    for b in barrels.iter_mut() {
        if let Some(f) = &mut b.fuse {
            *f -= dt;
        }
        settle(&mut b.position, &mut b.velocity, BARREL_RADIUS, &mut s, dt);
    }
    barrels.retain(|b| b.position.y > -5.0);
    let mut blasts = Vec::new();
    let mut i = 0;
    while i < barrels.len() {
        if blasts.len() < MAX_BLASTS_PER_TICK && barrels[i].fuse.is_some_and(|f| f <= 0.0) {
            blasts.push(barrels.remove(i).center());
        } else {
            i += 1;
        }
    }
    blasts
}

/// Fässer als Achteck aus zwei um 45 Grad gedrehten Boxen, rot mit ockerfarbenem Band und dunklem
/// Deckel. Gezündete Fässer flackern hell.
pub fn barrel_mesh(barrels: &[Barrel], time: f32) -> Mesh {
    let mut m = Mesh::default();
    let side = BARREL_RADIUS * std::f32::consts::FRAC_1_SQRT_2 * 1.08;
    for b in barrels {
        let lit = b.fuse.is_some() && (time * 14.0).fract() < 0.5;
        let body = if lit { [0.95, 0.55, 0.2] } else { [0.55, 0.12, 0.07] };
        let c = b.center();
        for a in [0.0f32, std::f32::consts::FRAC_PI_4] {
            let x = Vec3::new(a.cos(), 0.0, a.sin());
            let axes = [x, Vec3::Y, x.cross(Vec3::Y)];
            m.push_oriented_box(c, Vec3::new(side, BARREL_HEIGHT * 0.5, side), axes, body);
            m.push_oriented_box(
                c + Vec3::Y * 0.12,
                Vec3::new(side + 0.015, 0.06, side + 0.015),
                axes,
                [0.75, 0.55, 0.12],
            );
            m.push_oriented_box(
                c + Vec3::Y * (BARREL_HEIGHT * 0.5),
                Vec3::new(side * 0.9, 0.02, side * 0.9),
                axes,
                [0.2, 0.18, 0.16],
            );
        }
    }
    m
}

/// Erster Schnitt eines Strahls mit einer der Kugeln, als (Index, Abstand).
pub fn ray_spheres(origin: Vec3, dir: Vec3, spheres: &[(Vec3, f32)], max: f32) -> Option<(usize, f32)> {
    let mut best: Option<(usize, f32)> = None;
    for (i, &(c, r)) in spheres.iter().enumerate() {
        let oc = origin - c;
        let b = oc.dot(dir);
        let disc = b * b - (oc.length_squared() - r * r);
        if disc < 0.0 {
            continue;
        }
        let t = -b - disc.sqrt();
        if t >= 0.0 && t <= max && best.is_none_or(|(_, bt)| t < bt) {
            best = Some((i, t));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Boden auf y = 2 m über einem 16-m-Feld.
    fn floor() -> World {
        let mut w = World::new();
        w.fill_sdf(glam::IVec3::new(0, 0, 0), glam::IVec3::new(2, 1, 2), |p| (p.y - 2.0, 1));
        w
    }

    #[test]
    fn three_bullets_ignite_a_barrel() {
        let mut b = Barrel::new(Vec3::ZERO);
        b.shot();
        b.shot();
        assert!(b.fuse.is_none());
        b.shot();
        assert_eq!(b.fuse, Some(BULLET_FUSE));
        // Eine Explosion verlängert einen kürzeren Zünder nicht.
        b.ignite(1.0);
        assert_eq!(b.fuse, Some(BULLET_FUSE));
    }

    #[test]
    fn barrel_rests_on_the_floor_and_falls_when_it_is_gone() {
        let w = floor();
        let mut bs = vec![Barrel::new(Vec3::new(8.0, 2.0, 8.0))];
        for _ in 0..60 {
            tick_barrels(&mut bs, &w, 1.0 / 60.0);
        }
        assert!((bs[0].position.y - 2.0).abs() < 0.1, "{:?}", bs[0].position);
        // In der Luft gestartet: fällt und landet auf dem Boden.
        let mut bs = vec![Barrel::new(Vec3::new(8.0, 6.0, 8.0))];
        for _ in 0..120 {
            tick_barrels(&mut bs, &w, 1.0 / 60.0);
        }
        assert!((bs[0].position.y - 2.0).abs() < 0.15, "{:?}", bs[0].position);
        assert_eq!(bs[0].velocity, Vec3::ZERO);
    }

    #[test]
    fn chain_reaction_runs_over_several_ticks_in_order_of_distance() {
        let w = floor();
        let mut bs: Vec<Barrel> = (0..4)
            .map(|i| Barrel::new(Vec3::new(4.0 + i as f32 * 2.0, 2.0, 8.0)))
            .collect();
        // Ein Krater links neben dem ersten Fass.
        ignite_near(&mut bs, Vec3::new(3.0, 2.5, 8.0), 2.0);
        let mut order = Vec::new();
        let dt = 1.0 / 60.0;
        for tick in 0..300 {
            for at in tick_barrels(&mut bs, &w, dt) {
                order.push((tick, at.x));
                // Jede Explosion zündet die Nachbarn, wie im Spiel.
                ignite_near(&mut bs, at, BARREL_CRATER_M);
            }
        }
        assert!(bs.is_empty(), "alle Fässer hoch");
        assert_eq!(order.len(), 4);
        // Zeitversetzt: jede folgende Explosion in einem späteren Tick.
        assert!(order.windows(2).all(|w| w[1].0 > w[0].0), "{order:?}");
        // Die Fässer fliegen vom Knall weg (nach +X), keines geht dort hoch, wo es stand (K-22).
        for (x0, (_, x)) in [4.0, 6.0, 8.0, 10.0].iter().zip(&order) {
            assert!(*x > *x0 - 1.0, "{order:?}");
        }
        let flown = [4.0, 6.0, 8.0, 10.0].iter().zip(&order).any(|(x0, o)| o.1 - x0 > 1.0);
        assert!(flown, "kein Fass ist weggeflogen: {order:?}");
    }

    /// Ein Fass neben einer Explosion fliegt im Bogen weg, landet auf dem Boden und bleibt dort liegen.
    #[test]
    fn blast_throws_a_barrel_in_an_arc() {
        let w = floor();
        let mut bs = vec![Barrel::new(Vec3::new(8.0, 2.0, 8.0))];
        ignite_near(&mut bs, Vec3::new(7.0, 2.5, 8.0), 2.0);
        bs[0].fuse = None;
        let mut top: f32 = 0.0;
        for _ in 0..120 {
            tick_barrels(&mut bs, &w, 1.0 / 60.0);
            top = top.max(bs[0].position.y);
        }
        let b = bs[0];
        assert!(top > 3.0, "kein Bogen, höchster Punkt {top}");
        assert!(b.position.x > 10.0, "nicht weggeflogen: {}", b.position);
        assert!((b.position.y - 2.0).abs() < 0.15 && b.velocity == Vec3::ZERO, "{b:?}");
    }

    #[test]
    fn blasts_per_tick_are_capped() {
        let w = floor();
        let mut bs: Vec<Barrel> = (0..5)
            .map(|i| Barrel::new(Vec3::new(4.0 + i as f32, 2.0, 8.0)))
            .collect();
        for b in &mut bs {
            b.ignite(0.0);
        }
        assert_eq!(tick_barrels(&mut bs, &w, 0.01).len(), MAX_BLASTS_PER_TICK);
        assert_eq!(bs.len(), 5 - MAX_BLASTS_PER_TICK);
    }

    #[test]
    fn crate_falls_when_its_ground_is_gone_and_counts_down() {
        let w = floor();
        let mut ps = vec![Pickup::new(Vec3::new(8.0, 5.0, 8.0))];
        ps[0].respawn = 1.0;
        for _ in 0..90 {
            tick_pickups(&mut ps, &w, 1.0 / 60.0);
        }
        assert!((ps[0].position.y - 2.0).abs() < 0.15, "{:?}", ps[0].position);
        assert!(ps[0].available());
    }

    #[test]
    fn empty_crate_has_an_open_lid() {
        let mut ps = vec![Pickup::new(Vec3::ZERO)];
        let full = crate_mesh(&ps);
        let top = |m: &Mesh| m.vertices.iter().map(|v| v.position[1]).fold(f32::MIN, f32::max);
        assert!((top(&full) - (CRATE_HALF.y * 2.0 + 0.08)).abs() < 1e-3);
        ps[0].respawn = 5.0;
        let open = crate_mesh(&ps);
        assert!(
            top(&open) > CRATE_HALF.y * 2.0 + 0.5,
            "Deckel steht nicht offen: {}",
            top(&open)
        );
    }

    #[test]
    fn ray_hits_the_nearest_sphere() {
        let spheres = [(Vec3::new(0.0, 0.0, -10.0), 0.5), (Vec3::new(0.0, 0.0, -5.0), 0.5)];
        let hit = ray_spheres(Vec3::ZERO, Vec3::NEG_Z, &spheres, 100.0).unwrap();
        assert_eq!(hit.0, 1);
        assert!((hit.1 - 4.5).abs() < 1e-4);
        assert!(ray_spheres(Vec3::ZERO, Vec3::NEG_Z, &spheres, 4.0).is_none());
        assert!(ray_spheres(Vec3::ZERO, Vec3::X, &spheres, 100.0).is_none());
    }

    #[test]
    fn reach_covers_standing_next_to_the_crate_but_not_above_or_far() {
        let p = Pickup::new(Vec3::new(10.0, 8.0, 10.0));
        // Neben der Kiste auf dem Boden.
        assert!(p.reaches(Vec3::new(10.9, 8.0, 10.0), 1.8));
        // Auf der Kiste stehend.
        assert!(p.reaches(Vec3::new(10.0, 8.7, 10.0), 1.8));
        // Zu weit weg.
        assert!(!p.reaches(Vec3::new(12.0, 8.0, 10.0), 1.8));
        // Eine Terrasse höher.
        assert!(!p.reaches(Vec3::new(10.0, 12.0, 10.0), 1.8));
        // Eine Terrasse tiefer.
        assert!(!p.reaches(Vec3::new(10.0, 4.0, 10.0), 1.8));
    }

    #[test]
    fn only_available_crates_get_a_symbol() {
        let mut ps = vec![Pickup::new(Vec3::ZERO), Pickup::new(Vec3::X * 5.0)];
        let full = pickup_mesh(&ps, 0.0).triangle_count();
        assert!(full > 0);
        ps[1].respawn = 3.0;
        assert_eq!(pickup_mesh(&ps, 0.0).triangle_count() * 2, full);
        assert!(pickup_mesh(&ps, 0.0).vertices.iter().all(|v| v.material == MAT_GLOW));
    }
}
