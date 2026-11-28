//! Brushes: Grundformen als SDF im lokalen Raum, dazu Lage und Drehung in der Welt.
//!
//! Alle Formen sind um ihren lokalen Ursprung zentriert, Y zeigt nach oben. Box, Kugel und Zylinder
//! liefern exakte Abstände, Keil und Kegel eine untere Schranke (innen und außen mit richtigem Vorzeichen).

use glam::{EulerRot, Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Op {
    /// Schneidet aus: `max(welt, -form)`.
    Air,
    /// Füllt auf: `min(welt, form)`, das Material der Form überschreibt.
    Solid,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Form {
    /// Quader mit voller Kantenlänge `size` (Meter).
    Box {
        size: [f32; 3],
    },
    /// Zylinder entlang Y.
    Zylinder {
        radius: f32,
        height: f32,
    },
    Kugel {
        radius: f32,
    },
    /// Keil: Quader `size`, dessen Oberseite von der Unterkante bei -Z zur Oberkante bei +Z ansteigt (Rampe).
    Keil {
        size: [f32; 3],
    },
    /// Kegel entlang Y, Grundfläche unten mit `radius`, Spitze oben.
    Kegel {
        radius: f32,
        height: f32,
    },
}

fn box_sdf(p: Vec3, half: Vec3) -> f32 {
    let q = p.abs() - half;
    q.max(Vec3::ZERO).length() + q.max_element().min(0.0)
}

impl Form {
    /// Abstand vom lokalen Punkt `p` zur Form, negativ innen.
    pub fn sdf(&self, p: Vec3) -> f32 {
        match *self {
            Form::Box { size } => box_sdf(p, Vec3::from(size) * 0.5),
            Form::Kugel { radius } => p.length() - radius,
            Form::Zylinder { radius, height } => {
                let d = Vec2::new(Vec2::new(p.x, p.z).length() - radius, p.y.abs() - height * 0.5);
                d.max(Vec2::ZERO).length() + d.max_element().min(0.0)
            }
            Form::Keil { size } => {
                let half = Vec3::from(size) * 0.5;
                // Ebene durch (y=-hy, z=-hz) und (y=+hy, z=+hz): innen gilt y*hz - z*hy <= 0.
                let n = Vec2::new(half.z, -half.y).normalize_or_zero();
                let plane = p.y * n.x + p.z * n.y;
                box_sdf(p, half).max(plane)
            }
            Form::Kegel { radius, height } => {
                let h = height;
                // Radius auf Höhe y (Grundfläche bei -h/2, Spitze bei +h/2).
                let r_at = radius * (0.5 - p.y / h);
                let side = (Vec2::new(p.x, p.z).length() - r_at) * h / (h * h + radius * radius).sqrt();
                side.max(-p.y - h * 0.5).max(p.y - h * 0.5)
            }
        }
    }

    /// Halbe Ausdehnung der lokalen Hüllbox.
    pub fn half_extent(&self) -> Vec3 {
        match *self {
            Form::Box { size } | Form::Keil { size } => Vec3::from(size) * 0.5,
            Form::Kugel { radius } => Vec3::splat(radius),
            Form::Zylinder { radius, height } | Form::Kegel { radius, height } => {
                Vec3::new(radius, height * 0.5, radius)
            }
        }
    }
}

/// Drehung aus Gier, Nick, Roll in Grad (Reihenfolge Y, X, Z), wie in der Karte angegeben.
pub fn rotation(rot_deg: [f32; 3]) -> Quat {
    let [yaw, pitch, roll] = rot_deg.map(f32::to_radians);
    Quat::from_euler(EulerRot::YXZ, yaw, pitch, roll)
}

/// Brush mit vorberechneter Inversen der Drehung und Welt-Hüllbox.
#[derive(Debug, Clone, Copy)]
pub struct Placed {
    pub op: Op,
    pub form: Form,
    pub pos: Vec3,
    pub inv_rot: Quat,
    pub material: u8,
    pub aabb_min: Vec3,
    pub aabb_max: Vec3,
}

impl Placed {
    pub fn new(op: Op, form: Form, pos: Vec3, rot_deg: [f32; 3], material: u8) -> Self {
        let rot = rotation(rot_deg);
        let h = form.half_extent();
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for i in 0..8 {
            let corner = Vec3::new(
                if i & 1 == 0 { -h.x } else { h.x },
                if i & 2 == 0 { -h.y } else { h.y },
                if i & 4 == 0 { -h.z } else { h.z },
            );
            let w = pos + rot * corner;
            min = min.min(w);
            max = max.max(w);
        }
        Self {
            op,
            form,
            pos,
            inv_rot: rot.inverse(),
            material,
            aabb_min: min,
            aabb_max: max,
        }
    }

    /// Abstand vom Weltpunkt zur Form.
    pub fn sdf(&self, world: Vec3) -> f32 {
        self.form.sdf(self.inv_rot * (world - self.pos))
    }

    /// Schneidet die um `margin` vergrößerte Hüllbox den Bereich `min..max`?
    pub fn touches(&self, min: Vec3, max: Vec3, margin: f32) -> bool {
        (self.aabb_min - margin).cmple(max).all() && (self.aabb_max + margin).cmpge(min).all()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Form; 5] = [
        Form::Box { size: [2.0, 1.0, 3.0] },
        Form::Zylinder {
            radius: 1.0,
            height: 2.0,
        },
        Form::Kugel { radius: 1.5 },
        Form::Keil { size: [2.0, 1.0, 3.0] },
        Form::Kegel {
            radius: 1.0,
            height: 2.0,
        },
    ];

    #[test]
    fn exact_distances() {
        let b = Form::Box { size: [2.0, 2.0, 2.0] };
        assert!((b.sdf(Vec3::new(3.0, 0.0, 0.0)) - 2.0).abs() < 1e-6);
        assert!((b.sdf(Vec3::ZERO) + 1.0).abs() < 1e-6);
        let z = Form::Zylinder {
            radius: 1.0,
            height: 2.0,
        };
        assert!((z.sdf(Vec3::new(0.0, 3.0, 0.0)) - 2.0).abs() < 1e-6);
        assert!((z.sdf(Vec3::new(2.0, 0.0, 0.0)) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn center_inside_far_outside_and_aabb_contains_shape() {
        for f in ALL {
            // Der Mittelpunkt liegt in jeder Form (beim Keil knapp unter der Schräge).
            assert!(f.sdf(Vec3::new(0.0, -0.1, 0.1)) < 0.0, "{f:?}");
            assert!(f.sdf(Vec3::splat(10.0)) > 0.0, "{f:?}");
            let h = f.half_extent() * 1.01;
            for i in 0..8 {
                let c = Vec3::new(
                    if i & 1 == 0 { -h.x } else { h.x },
                    if i & 2 == 0 { -h.y } else { h.y },
                    if i & 4 == 0 { -h.z } else { h.z },
                );
                assert!(f.sdf(c) > 0.0, "Ecke der Hüllbox liegt in {f:?}");
            }
        }
    }

    #[test]
    fn wedge_rises_towards_positive_z() {
        let k = Form::Keil { size: [2.0, 2.0, 2.0] };
        assert!(k.sdf(Vec3::new(0.0, 0.8, 0.9)) < 0.0, "hinten oben massiv");
        assert!(k.sdf(Vec3::new(0.0, 0.8, -0.9)) > 0.0, "vorne oben frei");
        assert!(k.sdf(Vec3::new(0.0, -0.9, -0.7)) < 0.0, "vorne unten massiv");
    }

    #[test]
    fn cone_narrows_upwards() {
        let k = Form::Kegel {
            radius: 1.0,
            height: 2.0,
        };
        assert!(k.sdf(Vec3::new(0.8, -0.9, 0.0)) < 0.0);
        assert!(k.sdf(Vec3::new(0.8, 0.5, 0.0)) > 0.0);
        assert!(k.sdf(Vec3::new(0.0, 0.9, 0.0)) < 0.0);
    }

    #[test]
    fn placement_moves_and_rotates() {
        let p = Placed::new(
            Op::Solid,
            Form::Box { size: [4.0, 1.0, 1.0] },
            Vec3::new(10.0, 0.0, 0.0),
            [90.0, 0.0, 0.0],
            1,
        );
        // Um 90 Grad gegiert liegt die lange Achse entlang Z.
        assert!(p.sdf(Vec3::new(10.0, 0.0, 1.8)) < 0.0);
        assert!(p.sdf(Vec3::new(11.8, 0.0, 0.0)) > 0.0);
        assert!((p.aabb_max - Vec3::new(10.5, 0.5, 2.0)).abs().max_element() < 1e-5);
        assert!(p.touches(Vec3::new(10.4, -1.0, 1.9), Vec3::new(20.0, 1.0, 5.0), 0.0));
        assert!(!p.touches(Vec3::new(13.0, -1.0, -1.0), Vec3::new(20.0, 1.0, 1.0), 2.0));
    }
}
