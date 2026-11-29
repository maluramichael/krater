//! Kartenformat `maps/<name>.ron`: geordnete Brush-Liste plus Entities.
//!
//! Die Welt einer Karte reicht von (0, 0, 0) bis `size` Meter (auf ganze Chunks aufgerundet) und ist
//! am Anfang massiv aus `base_material`. Danach werden die Brushes der Reihe nach verrechnet, zuletzt
//! die unterste Schicht Grundgestein (`fest`). Siehe `bake`.

use crate::brush::{Form, Op};
use crate::camera::FlyCamera;
use crate::lighting::{Lighting, PointLight};
use crate::material::{self, Material};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Augenhöhe über dem Spawnpunkt in Metern, dieselbe wie beim stehenden Spieler.
pub const EYE_HEIGHT_M: f32 = crate::player::EYE_STANDING;

fn default_bedrock() -> f32 {
    1.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaterialName {
    Fels,
    Geroell,
    Erde,
    Beton,
    Metall,
    Grundgestein,
    Rost,
}

impl MaterialName {
    pub fn id(self) -> Material {
        match self {
            MaterialName::Fels => material::FELS,
            MaterialName::Geroell => material::GEROELL,
            MaterialName::Erde => material::ERDE,
            MaterialName::Beton => material::BETON,
            MaterialName::Metall => material::METALL,
            MaterialName::Grundgestein => material::GRUNDGESTEIN,
            MaterialName::Rost => material::ROST,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Brush {
    pub op: Op,
    pub form: Form,
    /// Mittelpunkt in Metern.
    pub pos: [f32; 3],
    /// Gier, Nick, Roll in Grad.
    #[serde(default)]
    pub rot: [f32; 3],
    /// Material für Solid-Brushes. Bei Air ohne Bedeutung.
    #[serde(default = "default_material")]
    pub material: MaterialName,
    /// Unzerstörbar (Explosionen überspringen diese Voxel).
    #[serde(default)]
    pub fest: bool,
}

fn default_material() -> MaterialName {
    MaterialName::Fels
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Entity {
    /// Startpunkt des Spielers (Füße), Blickrichtung als Gier und Nick in Grad.
    Spawn {
        pos: [f32; 3],
        #[serde(default)]
        yaw: f32,
        #[serde(default)]
        pitch: f32,
    },
    /// Punktlicht, Farbe linear RGB, Reichweite in Metern.
    Licht {
        pos: [f32; 3],
        color: [f32; 3],
        radius: f32,
    },
    /// Munition, `pos` ist die Unterkante der Kiste (die Kiste selbst ist ein Brush).
    Munitionskiste { pos: [f32; 3] },
    /// Sprengfass, `pos` ist die Mitte der Unterseite.
    Fass { pos: [f32; 3] },
    /// Abrissziel: Quader von `min` bis `max` (Meter), zerstört ab 70 Prozent verlorener Voxel.
    /// `anteil` (0 bis 1) überschreibt die Schwelle für sehr feste Ziele wie den Bunker.
    Ziel {
        name: String,
        min: [f32; 3],
        max: [f32; 3],
        #[serde(default)]
        anteil: Option<f32>,
    },
}

/// Sonne: Richtung zur Sonne und Farbe (linear RGB).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Sun {
    pub dir: [f32; 3],
    pub color: [f32; 3],
}

/// Linearer Nebel, die Farbe ist zugleich der Hintergrund.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Fog {
    pub color: [f32; 3],
    pub start: f32,
    pub end: f32,
}

fn default_ambient() -> [f32; 3] {
    [0.16, 0.16, 0.18]
}

fn default_fog() -> Fog {
    Fog {
        color: [0.03, 0.03, 0.035],
        start: 18.0,
        end: 55.0,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Map {
    pub name: String,
    /// Ausdehnung in Metern ab dem Ursprung.
    pub size: [f32; 3],
    pub base_material: MaterialName,
    /// Dicke der Grundgestein-Schicht am Boden in Metern.
    #[serde(default = "default_bedrock")]
    pub bedrock: f32,
    pub brushes: Vec<Brush>,
    #[serde(default)]
    pub entities: Vec<Entity>,
    /// Umgebungslicht (linear RGB).
    #[serde(default = "default_ambient")]
    pub ambient: [f32; 3],
    /// Ohne Angabe keine Sonne (Innenräume).
    #[serde(default)]
    pub sun: Option<Sun>,
    #[serde(default = "default_fog")]
    pub fog: Fog,
}

impl Map {
    pub fn parse(text: &str) -> Result<Self, String> {
        let map: Map = ron::from_str(text).map_err(|e| e.to_string())?;
        map.validate()?;
        Ok(map)
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn validate(&self) -> Result<(), String> {
        if self.size.iter().any(|&s| !(s > 0.0 && s <= 1024.0)) {
            return Err(format!("size muss in (0, 1024] Meter liegen: {:?}", self.size));
        }
        for (i, b) in self.brushes.iter().enumerate() {
            let h = b.form.half_extent();
            if !(h.min_element() > 0.0 && h.is_finite()) {
                return Err(format!("Brush {i}: Form braucht positive Maße: {:?}", b.form));
            }
        }
        Ok(())
    }

    /// Licht und Nebel der Karte, Punktlichter aus den `Licht`-Entities.
    pub fn lighting(&self) -> Lighting {
        let lights = self
            .entities
            .iter()
            .filter_map(|e| match e {
                Entity::Licht { pos, color, radius } => Some(PointLight {
                    position: Vec3::from(*pos),
                    color: Vec3::from(*color),
                    radius: *radius,
                }),
                _ => None,
            })
            .collect();
        let (sun_direction, sun_color) = match self.sun {
            Some(s) => (Vec3::from(s.dir), Vec3::from(s.color)),
            None => (Vec3::Y, Vec3::ZERO),
        };
        Lighting {
            ambient: Vec3::from(self.ambient),
            sun_direction,
            sun_color,
            lights,
            fog_color: Vec3::from(self.fog.color),
            fog_start: self.fog.start,
            fog_end: self.fog.end,
        }
    }

    /// Startkamera: erster Spawnpunkt auf Augenhöhe, sonst über der Kartenmitte mit Blick nach unten.
    pub fn start_camera(&self) -> FlyCamera {
        for e in &self.entities {
            if let Entity::Spawn { pos, yaw, pitch } = e {
                return FlyCamera::new(Vec3::from(*pos) + Vec3::Y * EYE_HEIGHT_M, *yaw, *pitch);
            }
        }
        let s = Vec3::from(self.size);
        FlyCamera::new(Vec3::new(s.x * 0.5, s.y + 10.0, s.z * 1.2), 0.0, -35.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: &str = r#"
        Map(
            name: "klein",
            size: (16.0, 8.0, 16.0),
            base_material: Fels,
            brushes: [
                Brush(op: Air, form: Box(size: (4.0, 3.0, 4.0)), pos: (8.0, 4.0, 8.0)),
                Brush(op: Solid, form: Zylinder(radius: 0.5, height: 3.0), pos: (8.0, 4.0, 8.0),
                      rot: (0.0, 0.0, 0.0), material: Metall, fest: true),
            ],
            entities: [
                Spawn(pos: (8.0, 2.5, 9.0), yaw: 90.0),
                Licht(pos: (8.0, 5.0, 8.0), color: (1.0, 0.8, 0.6), radius: 6.0),
                Munitionskiste(pos: (9.0, 2.5, 9.0)),
            ],
        )
    "#;

    #[test]
    fn parses_brushes_defaults_and_entities() {
        let m = Map::parse(SMALL).unwrap();
        assert_eq!(m.bedrock, 1.0);
        assert_eq!(m.brushes.len(), 2);
        assert_eq!(m.brushes[0].material, MaterialName::Fels);
        assert!(!m.brushes[0].fest);
        assert_eq!(m.brushes[1].material.id(), material::METALL);
        assert!(m.brushes[1].fest);
        assert_eq!(m.entities.len(), 3);
        let l = m.lighting();
        assert_eq!(l.lights.len(), 1);
        assert_eq!(l.lights[0].radius, 6.0);
        assert_eq!(l.sun_color, Vec3::ZERO);
        assert_eq!(l.fog_end, default_fog().end);
        let cam = m.start_camera();
        assert_eq!(cam.position, Vec3::new(8.0, 2.5 + EYE_HEIGHT_M, 9.0));
        assert_eq!(cam.yaw, 90.0);
    }

    #[test]
    fn rejects_broken_maps() {
        assert!(Map::parse("Map(name: \"x\")").is_err());
        let bad_size = SMALL.replace("(16.0, 8.0, 16.0)", "(16.0, -1.0, 16.0)");
        assert!(Map::parse(&bad_size).unwrap_err().contains("size"));
        let bad_form = SMALL.replace("radius: 0.5", "radius: 0.0");
        assert!(Map::parse(&bad_form).unwrap_err().contains("Brush 1"));
        let bad_mat = SMALL.replace("Metall", "Gold");
        assert!(Map::parse(&bad_mat).is_err());
    }

    #[test]
    fn repo_test_map_parses() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps/test.ron");
        let m = Map::load(&path).unwrap();
        assert!(m.brushes.iter().any(|b| b.fest && b.material == MaterialName::Metall));
        assert!(m.entities.iter().any(|e| matches!(e, Entity::Spawn { .. })));
    }

    #[test]
    fn steinbruch_spawn_stands_on_the_ground() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps/steinbruch.ron");
        let m = Map::load(&path).unwrap();
        let lights = m.entities.iter().filter(|e| matches!(e, Entity::Licht { .. })).count();
        assert!((6..=10).contains(&lights), "{lights} Lichter");
        let cam = m.start_camera();
        assert!(cam.pitch < -10.0, "Spawn blickt in den Bruch");
        let feet = cam.position - Vec3::Y * EYE_HEIGHT_M;
        let world = crate::bake::bake(&m);
        let mut p = crate::player::Player::new(feet);
        for _ in 0..60 {
            p.tick(&world, &crate::player::PlayerInput::default(), crate::player::TICK);
        }
        assert!(p.on_ground, "Spawn schwebt oder fällt");
        assert!((p.position.y - feet.y).abs() < 0.1, "Spawn {feet} -> {}", p.position);
        // Vor dem Spieler geht es hinunter in den Bruch.
        let below = cam.position + cam.forward() * 12.0;
        assert!(
            world
                .raycast(below, Vec3::NEG_Y, 30.0)
                .is_some_and(|hit| hit.y < feet.y - 3.0)
        );
        // Keine unsichtbaren Flächen, wo Luft-Brushes aneinanderstoßen (Himmel, Terrassen, Stollen).
        let mut s = crate::world::Sampler::new(&world);
        for p in [
            Vec3::new(48.0, 20.0, 40.0),
            Vec3::new(48.0, 16.0, 50.0),
            Vec3::new(48.0, 12.0, 60.0),
            Vec3::new(26.0, 9.5, 56.0),
            Vec3::new(84.0, 17.5, 50.0),
        ] {
            assert!(s.sample(p) > 0.5, "Fläche mit Abstand {} bei {p}", s.sample(p));
        }
    }

    /// Bergwerk (K-23): Spawn steht im Tal, an allen Stellen, wo Luft-Brushes aneinanderstoßen, ist
    /// wirklich Luft (Tal und Himmel, Felsband, Stollenmund, Seitenstrecke, Schacht unten und oben,
    /// Kaverne, Tür des Lagers).
    #[test]
    fn bergwerk_spawn_stands_and_air_joins_are_open() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps/bergwerk.ron");
        let m = Map::load(&path).unwrap();
        let cam = m.start_camera();
        let feet = cam.position - Vec3::Y * EYE_HEIGHT_M;
        let world = crate::bake::bake(&m);
        let mut p = crate::player::Player::new(feet);
        for _ in 0..60 {
            p.tick(&world, &crate::player::PlayerInput::default(), crate::player::TICK);
        }
        assert!(p.on_ground, "Spawn schwebt oder fällt");
        assert!((p.position.y - feet.y).abs() < 0.1, "Spawn {feet} -> {}", p.position);
        let mut s = crate::world::Sampler::new(&world);
        for p in [
            Vec3::new(48.0, 26.5, 65.0),
            Vec3::new(40.0, 19.0, 40.0),
            Vec3::new(40.0, 26.5, 37.0),
            Vec3::new(30.0, 12.0, 40.5),
            Vec3::new(31.5, 11.5, 20.0),
            Vec3::new(30.0, 13.5, 22.0),
            Vec3::new(30.0, 26.5, 22.0),
            Vec3::new(46.5, 11.5, 20.0),
            Vec3::new(16.0, 11.0, 71.6),
        ] {
            assert!(s.sample(p) > 0.3, "Fläche mit Abstand {} bei {p}", s.sample(p));
        }
    }
}
