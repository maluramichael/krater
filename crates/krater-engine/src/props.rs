//! Objekte aus den Karten-Entities, die im Spiel leben.
//!
//! Munitionskisten (K-15): Die Kiste selbst ist ein Rost-Brush im SDF, die Entity markiert nur die
//! Stelle (Unterkante). Über verfügbaren Kisten schwebt ein leuchtendes Symbol. Wer nah genug steht,
//! bekommt die Munition aller Waffen bis zum Startwert aufgefüllt, danach ist die Kiste 30 s leer.
//! Der Pickup hängt an der Stelle, nicht am Brush: Ist die Kiste weggesprengt, liegt die Munition
//! trotzdem dort.

use crate::map::Entity;
use crate::mesh::Mesh;
use glam::Vec3;

/// Waagerechter Abstand von der Kistenmitte zur Spielerachse, ab dem man aufsammelt (Meter). Die Kiste
/// ist 1 m breit, die Kapsel hat 0,35 m Radius: Wer an der Kiste steht, ist nah genug.
pub const PICKUP_REACH: f32 = 1.4;
/// So lange bleibt eine Kiste nach dem Aufsammeln leer (Sekunden).
pub const RESPAWN_S: f32 = 30.0;
/// Material für leuchtende, unbeleuchtete Flächen (wie die Partikel, siehe `scene.wgsl`).
const MAT_GLOW: u32 = 100;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pickup {
    /// Unterkante der Kiste.
    pub position: Vec3,
    /// Restzeit bis zum Respawn, 0 heißt verfügbar.
    pub respawn: f32,
}

impl Pickup {
    pub fn new(position: Vec3) -> Self {
        Self { position, respawn: 0.0 }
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

#[cfg(test)]
mod tests {
    use super::*;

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
