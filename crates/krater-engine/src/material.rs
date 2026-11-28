//! Materialien der Welt als `u8` pro Voxel: Bit 0 bis 6 sind die Material-ID, Bit 7 ist das Flag `fest`
//! (unzerstörbar, Explosionen überspringen das Voxel). Die Härte skaliert die Kratergröße.

pub type Material = u8;

pub const AIR: Material = 0;
pub const FELS: Material = 1;
pub const GEROELL: Material = 2;
pub const ERDE: Material = 3;
pub const BETON: Material = 4;
pub const METALL: Material = 5;
pub const GRUNDGESTEIN: Material = 6;
pub const ROST: Material = 7;
/// Frisch freigelegter, verbrannter Fels an der Innenseite eines Kraters.
pub const KRATER: Material = 8;

/// Flag `fest` im Material-Byte.
pub const FEST: Material = 0x80;

/// Material-ID ohne Flag.
pub fn id(m: Material) -> Material {
    m & !FEST
}

pub fn is_fest(m: Material) -> bool {
    m & FEST != 0
}

/// Material mit gesetztem oder gelöschtem `fest`.
pub fn with_fest(m: Material, fest: bool) -> Material {
    if fest { m | FEST } else { id(m) }
}

/// Texturen im Texture-Array, in Layer-Reihenfolge (Dateinamen in `assets/textures`, ohne Endung).
/// Material-ID `m` (1 bis 8) nutzt Layer `m - 1`.
pub const TEXTURE_LAYERS: [&str; 8] = [
    "fels",
    "geroell",
    "erde",
    "beton",
    "metallplatten",
    "grundgestein",
    "rost",
    "krater",
];

/// Layer im Texture-Array für ein Material, `None` ohne Textur (dann gilt die Eckpunktfarbe).
/// Muss zu `layer_of` in `shaders/scene.wgsl` passen.
pub fn texture_layer(m: Material) -> Option<u32> {
    match id(m) {
        FELS..=KRATER => Some(id(m) as u32 - 1),
        _ => None,
    }
}

/// Faktor auf den Kraterradius: weiches Material gibt größere Krater, hartes kleinere.
/// `fest` wird gar nicht abgetragen, das regelt `carve` getrennt.
pub fn crater_scale(m: Material) -> f32 {
    match id(m) {
        ERDE => 1.4,
        GEROELL => 1.25,
        FELS | KRATER => 1.0,
        BETON => 0.7,
        ROST => 0.55,
        METALL => 0.4,
        GRUNDGESTEIN => 0.3,
        _ => 1.0,
    }
}

/// Grundfarbe in linearem RGB, für Objekte ohne Textur.
pub fn base_color(m: Material) -> [f32; 3] {
    match id(m) {
        FELS => [0.33, 0.30, 0.28],
        GEROELL => [0.42, 0.38, 0.33],
        ERDE => [0.36, 0.24, 0.13],
        BETON => [0.50, 0.50, 0.48],
        METALL => [0.30, 0.34, 0.38],
        GRUNDGESTEIN => [0.12, 0.11, 0.12],
        ROST => [0.40, 0.18, 0.08],
        KRATER => [0.15, 0.13, 0.12],
        _ => [1.0, 0.0, 1.0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soft_materials_give_bigger_craters() {
        assert!(crater_scale(ERDE) > crater_scale(FELS));
        assert!(crater_scale(FELS) > crater_scale(BETON));
        assert!(crater_scale(BETON) > crater_scale(METALL));
        assert_eq!(crater_scale(METALL | FEST), crater_scale(METALL));
    }

    #[test]
    fn fest_flag_is_independent_of_id() {
        let m = with_fest(METALL, true);
        assert!(is_fest(m));
        assert_eq!(id(m), METALL);
        assert_eq!(base_color(m), base_color(METALL));
        assert!(!is_fest(with_fest(m, false)));
    }

    #[test]
    fn texture_layers_match_materials() {
        let name = |m| texture_layer(m).map(|l| TEXTURE_LAYERS[l as usize]);
        assert_eq!(name(FELS), Some("fels"));
        assert_eq!(name(GEROELL), Some("geroell"));
        assert_eq!(name(ERDE), Some("erde"));
        assert_eq!(name(BETON), Some("beton"));
        assert_eq!(name(METALL | FEST), Some("metallplatten"));
        assert_eq!(name(GRUNDGESTEIN), Some("grundgestein"));
        assert_eq!(name(ROST), Some("rost"));
        assert_eq!(name(KRATER), Some("krater"));
        assert_eq!(texture_layer(AIR), None);
    }

    #[test]
    fn every_material_has_its_own_color() {
        let all = [FELS, GEROELL, ERDE, BETON, METALL, GRUNDGESTEIN, ROST, KRATER];
        for (i, a) in all.iter().enumerate() {
            assert_ne!(base_color(*a), [1.0, 0.0, 1.0]);
            for b in &all[i + 1..] {
                assert_ne!(base_color(*a), base_color(*b));
            }
        }
    }
}
