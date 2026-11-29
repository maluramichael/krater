//! Abrissziele (K-18): Quader auf der Karte, die gesprengt werden sollen. Ein Ziel zählt beim Start
//! seine massiven, nicht festen Voxel. Nach jedem Abtrag, dessen Suchbereich (Abtrag plus Rand des
//! Flood-Fills, dort können Inseln verschwinden) den Quader berührt, zählt es neu. Ab 70 Prozent
//! Verlust gilt es als zerstört. Krater und Einsturz zählen gleich, beide nehmen Voxel aus dem SDF.

use crate::config::VOXEL_SIZE;
use crate::debris::MARGIN_M;
use crate::map::Entity;
use crate::material;
use crate::world::World;
use glam::{IVec3, Vec3};

/// Anteil verlorener Voxel, ab dem ein Ziel zerstört ist, wenn die Karte nichts anderes sagt.
pub const DESTROYED_AT: f32 = 0.7;

#[derive(Debug, Clone, PartialEq)]
pub struct Objective {
    pub name: String,
    /// Voxelquader, beide Ecken eingeschlossen.
    pub lo: IVec3,
    pub hi: IVec3,
    /// Massive, nicht feste Voxel beim Start und jetzt.
    pub initial: usize,
    pub remaining: usize,
    pub destroyed: bool,
    /// Anteil verlorener Voxel, ab dem das Ziel zerstört ist.
    pub threshold: f32,
}

/// Massive Voxel im Quader, die man zerstören kann.
fn count(world: &World, lo: IVec3, hi: IVec3) -> usize {
    let mut n = 0;
    for z in lo.z..=hi.z {
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                let v = world.get(IVec3::new(x, y, z));
                if v.solid() && !material::is_fest(v.material) {
                    n += 1;
                }
            }
        }
    }
    n
}

impl Objective {
    /// Ziel über dem Quader `min..max` (Meter) in seinem jetzigen Zustand.
    pub fn new(world: &World, name: &str, min: Vec3, max: Vec3) -> Self {
        let lo = (min / VOXEL_SIZE).ceil().as_ivec3();
        let hi = (max / VOXEL_SIZE).floor().as_ivec3();
        let initial = count(world, lo, hi);
        Self {
            name: name.to_uppercase(),
            lo,
            hi,
            initial,
            remaining: initial,
            destroyed: initial == 0,
            threshold: DESTROYED_AT,
        }
    }

    /// Verlorener Anteil, 0 bis 1.
    pub fn progress(&self) -> f32 {
        if self.initial == 0 {
            1.0
        } else {
            1.0 - self.remaining as f32 / self.initial as f32
        }
    }

    /// Nach einem Abtrag im Voxelquader `lo..=hi`: neu zählen, falls der Suchbereich das Ziel berührt.
    /// `true`, wenn das Ziel dadurch gerade zerstört wurde.
    pub fn after_carve(&mut self, world: &World, lo: IVec3, hi: IVec3) -> bool {
        if self.destroyed {
            return false;
        }
        let m = IVec3::splat((MARGIN_M / VOXEL_SIZE).ceil() as i32 + 1);
        let (lo, hi) = (lo - m, hi + m);
        if hi.cmplt(self.lo).any() || lo.cmpgt(self.hi).any() {
            return false;
        }
        self.remaining = count(world, self.lo, self.hi);
        self.destroyed = self.progress() >= self.threshold;
        self.destroyed
    }
}

/// Alle Ziele einer Karte, gezählt in `world`.
pub fn objectives(world: &World, entities: &[Entity]) -> Vec<Objective> {
    entities
        .iter()
        .filter_map(|e| match e {
            Entity::Ziel { name, min, max, anteil } => {
                let mut o = Objective::new(world, name, Vec3::from(*min), Vec3::from(*max));
                o.threshold = anteil.unwrap_or(DESTROYED_AT).clamp(0.05, 1.0);
                Some(o)
            }
            _ => None,
        })
        .collect()
}

/// Zeit als m:ss.
pub fn clock(seconds: f32) -> String {
    let s = seconds.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Würfel aus Fels von 2 m Kante auf einem Boden aus Fels.
    fn cube() -> World {
        let mut w = World::new();
        w.fill_sdf(IVec3::ZERO, IVec3::new(2, 1, 2), |p| {
            let floor = p.y - 2.0;
            let q = (p - Vec3::new(8.0, 3.0, 8.0)).abs() - Vec3::ONE;
            let cube = q.max(Vec3::ZERO).length() + q.max_element().min(0.0);
            (floor.min(cube), material::FELS)
        });
        w
    }

    #[test]
    fn counts_carves_and_reports_destruction_once() {
        let mut w = cube();
        let mut o = Objective::new(&w, "Würfel", Vec3::new(7.0, 2.1, 7.0), Vec3::new(9.0, 4.0, 9.0));
        assert_eq!(o.name, "WÜRFEL");
        assert_eq!(o.initial, 7 * 7 * 7, "Randvoxel mit Abstand 0 zählen nicht als massiv");
        assert_eq!(o.progress(), 0.0);
        // Kleiner Krater an der Ecke: etwas weg, aber nicht zerstört.
        let r = w.carve(Vec3::new(9.0, 4.0, 9.0), 0.8, 1);
        assert!(!o.after_carve(&w, r.lo, r.hi));
        assert!(o.progress() > 0.0 && o.progress() < DESTROYED_AT, "{}", o.progress());
        // Großer Krater mitten hinein: zerstört, genau einmal gemeldet.
        let r = w.carve(Vec3::new(8.0, 3.0, 8.0), 3.0, 2);
        assert!(o.after_carve(&w, r.lo, r.hi));
        assert!(o.destroyed);
        assert!(!o.after_carve(&w, r.lo, r.hi));
    }

    #[test]
    fn far_carves_do_not_recount() {
        let w = cube();
        let mut o = Objective::new(&w, "w", Vec3::new(7.0, 2.1, 7.0), Vec3::new(9.0, 4.0, 9.0));
        // Ziel künstlich halb leer: Wird neu gezählt, fällt das auf.
        o.remaining = o.initial / 2;
        let far = IVec3::splat(1000);
        assert!(!o.after_carve(&w, far, far + IVec3::ONE));
        assert_eq!(o.remaining, o.initial / 2);
    }

    #[test]
    fn clock_formats_minutes_and_seconds() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(65.9), "1:05");
        assert_eq!(clock(600.0), "10:00");
    }
}
