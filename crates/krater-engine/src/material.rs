//! Materialien der Welt als `u8` pro Voxel: Bit 0 bis 6 sind die Material-ID, Bit 7 ist das Flag `fest`
//! (unzerstörbar, Explosionen überspringen das Voxel). Die Härte kommt mit der Zerstörung.

pub type Material = u8;

pub const AIR: Material = 0;
pub const FELS: Material = 1;
pub const GEROELL: Material = 2;
pub const ERDE: Material = 3;
pub const BETON: Material = 4;
pub const METALL: Material = 5;
pub const GRUNDGESTEIN: Material = 6;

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

/// Grundfarbe in linearem RGB, bis es Texturen gibt.
pub fn base_color(m: Material) -> [f32; 3] {
    match id(m) {
        FELS => [0.33, 0.30, 0.28],
        GEROELL => [0.42, 0.38, 0.33],
        ERDE => [0.36, 0.24, 0.13],
        BETON => [0.50, 0.50, 0.48],
        METALL => [0.30, 0.34, 0.38],
        GRUNDGESTEIN => [0.12, 0.11, 0.12],
        _ => [1.0, 0.0, 1.0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fest_flag_is_independent_of_id() {
        let m = with_fest(METALL, true);
        assert!(is_fest(m));
        assert_eq!(id(m), METALL);
        assert_eq!(base_color(m), base_color(METALL));
        assert!(!is_fest(with_fest(m, false)));
    }

    #[test]
    fn every_material_has_its_own_color() {
        let all = [FELS, GEROELL, ERDE, BETON, METALL, GRUNDGESTEIN];
        for (i, a) in all.iter().enumerate() {
            assert_ne!(base_color(*a), [1.0, 0.0, 1.0]);
            for b in &all[i + 1..] {
                assert_ne!(base_color(*a), base_color(*b));
            }
        }
    }
}
