//! Prozedurale Soundeffekte für krater: Rauschen, Filter, Hüllkurven, Sinus-Sweeps. Keine Samples aus
//! anderen Quellen, alles deterministisch aus dem Seed.

pub const RATE: u32 = 44_100;
/// Ziel-Spitzenpegel nach dem Normalisieren (Abstand zu 1,0 gegen Clipping).
pub const PEAK: f32 = 0.9;

/// Länge in Sekunden je Sound, Name ohne Endung (muss zu `krater_engine::audio::Sfx` passen).
pub const SOUNDS: [(&str, f32); 9] = [
    ("schuss", 0.35),
    ("rakete", 0.9),
    ("explosion_gross", 2.6),
    ("explosion_klein", 1.3),
    ("bohrer", 1.0),
    ("schritt", 0.2),
    ("klick", 0.07),
    // Neue Sounds nur hinten anhängen: Die Position salzt den Seed, sonst ändern sich alte Dateien.
    ("aufnehmen", 0.45),
    ("aufprall", 1.4),
];

struct Rng(u32);

impl Rng {
    /// Weißes Rauschen in [-1, 1).
    fn noise(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }
}

/// Tiefpass erster Ordnung mit Grenzfrequenz `hz`.
#[derive(Default)]
struct Lowpass(f32);

impl Lowpass {
    fn run(&mut self, x: f32, hz: f32) -> f32 {
        let a = 1.0 - (-std::f32::consts::TAU * hz / RATE as f32).exp();
        self.0 += a * (x - self.0);
        self.0
    }
}

fn len(seconds: f32) -> usize {
    (seconds * RATE as f32).round() as usize
}

fn time(i: usize) -> f32 {
    i as f32 / RATE as f32
}

/// Exponentieller Abfall mit kurzem linearem Anstieg (`attack` Sekunden).
fn env(t: f32, attack: f32, tau: f32) -> f32 {
    if t < attack {
        t / attack
    } else {
        (-(t - attack) / tau).exp()
    }
}

/// Weiches Ausblenden der letzten `fade` Sekunden, damit nichts knackt.
fn tail(t: f32, total: f32, fade: f32) -> f32 {
    ((total - t) / fade).clamp(0.0, 1.0)
}

fn normalize(mut s: Vec<f32>) -> Vec<f32> {
    let peak = s.iter().fold(0.0f32, |a, x| a.max(x.abs()));
    if peak > 0.0 {
        for x in &mut s {
            *x *= PEAK / peak;
        }
    }
    s
}

fn schuss(rng: &mut Rng, total: f32) -> Vec<f32> {
    let (mut lp, mut body) = (Lowpass::default(), Lowpass::default());
    let mut phase = 0.0f32;
    (0..len(total))
        .map(|i| {
            let t = time(i);
            let n = rng.noise();
            let crack = lp.run(n, 9000.0 * (-t / 0.03).exp() + 600.0) * env(t, 0.001, 0.045);
            let freq = 50.0 + 90.0 * (-t / 0.03).exp();
            phase += std::f32::consts::TAU * freq / RATE as f32;
            let thump = phase.sin() * env(t, 0.002, 0.06);
            let room = body.run(n, 900.0) * env(t, 0.01, 0.12) * 0.6;
            (crack + thump * 0.8 + room) * tail(t, total, 0.05)
        })
        .collect()
}

fn rakete(rng: &mut Rng, total: f32) -> Vec<f32> {
    let (mut lo, mut hi) = (Lowpass::default(), Lowpass::default());
    (0..len(total))
        .map(|i| {
            let t = time(i);
            let n = rng.noise();
            // Bandpass als Differenz zweier Tiefpässe, Mitte steigt beim Abschuss und fällt dann.
            let center = 600.0 + 2200.0 * (t / 0.12).min(1.0) * (-t / 0.5).exp();
            let band = lo.run(n, center * 1.6) - hi.run(n, center * 0.6);
            let hiss = band * 2.5 * env(t, 0.02, 0.35);
            let pop = rng.noise() * env(t, 0.001, 0.015) * 0.6;
            (hiss + pop) * tail(t, total, 0.1)
        })
        .collect()
}

/// Explosion: heller Knall, tiefes Grollen (gefiltertes Rauschen), Sub-Wumms, Knistern.
fn explosion(rng: &mut Rng, total: f32, size: f32) -> Vec<f32> {
    let (mut crack_lp, mut rumble, mut rumble2) = (Lowpass::default(), Lowpass::default(), Lowpass::default());
    let mut phase = 0.0f32;
    (0..len(total))
        .map(|i| {
            let t = time(i);
            let n = rng.noise();
            let crack = crack_lp.run(n, 5000.0) * env(t, 0.001, 0.04 * size);
            let cutoff = 180.0 + 900.0 * (-t / (0.15 * size)).exp();
            let r = rumble2.run(rumble.run(n, cutoff), cutoff) * 4.0 * env(t, 0.005, 0.5 * size);
            let freq = 30.0 + 40.0 * (-t / 0.08).exp();
            phase += std::f32::consts::TAU * freq / RATE as f32;
            let sub = phase.sin() * env(t, 0.003, 0.25 * size) * 0.9;
            let crackle = if rng.noise() > 0.996 - 0.004 * (-t / 0.4).exp() {
                rng.noise() * env(t, 0.0, 0.6 * size) * 0.7
            } else {
                0.0
            };
            (crack + r + sub + crackle) * tail(t, total, 0.3)
        })
        .collect()
}

/// Bohrer als nahtlose Schleife: Sägezahn bei 110 Hz mit Schleifrauschen, moduliert mit 30 Hz. Alle
/// Frequenzen passen ganzzahlig in die Länge, das Rauschen wiederholt sich mit der Länge, und die Filter
/// laufen eine Periode ein, bevor aufgenommen wird.
fn bohrer(rng: &mut Rng, total: f32) -> Vec<f32> {
    let n = len(total);
    let noise: Vec<f32> = (0..n).map(|_| rng.noise()).collect();
    let (mut lp, mut grind) = (Lowpass::default(), Lowpass::default());
    let mut out = Vec::with_capacity(n);
    for i in 0..2 * n {
        let t = time(i % n);
        let saw = 2.0 * (t * 110.0).fract() - 1.0;
        let tone = lp.run(saw, 1500.0);
        let wobble = 0.65 + 0.35 * (std::f32::consts::TAU * 30.0 * t).sin();
        let g = grind.run(noise[i % n], 2500.0) * wobble * 1.5;
        if i >= n {
            out.push(tone * 0.7 + g);
        }
    }
    out
}

fn schritt(rng: &mut Rng, total: f32) -> Vec<f32> {
    let (mut thud, mut grit_lo, mut grit_hi) = (Lowpass::default(), Lowpass::default(), Lowpass::default());
    (0..len(total))
        .map(|i| {
            let t = time(i);
            let n = rng.noise();
            let low = thud.run(n, 350.0) * 3.0 * env(t, 0.003, 0.03);
            let grit = (grit_lo.run(n, 4000.0) - grit_hi.run(n, 1200.0)) * env(t, 0.004, 0.05) * 0.5;
            (low + grit) * tail(t, total, 0.03)
        })
        .collect()
}

fn klick(rng: &mut Rng, total: f32) -> Vec<f32> {
    (0..len(total))
        .map(|i| {
            let t = time(i);
            let first = (std::f32::consts::TAU * 2400.0 * t).sin() * env(t, 0.0005, 0.004);
            let t2 = (t - 0.025).max(0.0);
            let second = if t >= 0.025 {
                (std::f32::consts::TAU * 1700.0 * t2).sin() * env(t2, 0.0005, 0.006) * 0.8
            } else {
                0.0
            };
            (first + second + rng.noise() * env(t, 0.0, 0.002) * 0.3) * tail(t, total, 0.01)
        })
        .collect()
}

/// Aufsammeln: metallisches Klacken der Kiste, dann zwei aufsteigende Rechtecktöne (Quinte), weich gefiltert.
fn aufnehmen(rng: &mut Rng, total: f32) -> Vec<f32> {
    let mut soft = Lowpass::default();
    (0..len(total))
        .map(|i| {
            let t = time(i);
            let clack = rng.noise() * env(t, 0.0005, 0.012) * 0.6;
            let square = |hz: f32, t: f32| if (hz * t).fract() < 0.5 { 1.0 } else { -1.0 };
            let first = if t < 0.12 {
                square(660.0, t) * env(t, 0.003, 0.08)
            } else {
                0.0
            };
            let t2 = (t - 0.1).max(0.0);
            let second = if t >= 0.1 {
                square(990.0, t2) * env(t2, 0.003, 0.14)
            } else {
                0.0
            };
            let tone = soft.run((first + second) * 0.5, 3500.0);
            (clack + tone) * tail(t, total, 0.05)
        })
        .collect()
}

/// Aufprall eines Trümmerkörpers: dumpfer Schlag (Sinus 55 auf 28 Hz), dann Geröll, das nachrieselt
/// (tiefpassgefiltertes Rauschen mit vereinzelten Knacksern, länger als der Schlag).
fn aufprall(rng: &mut Rng, total: f32) -> Vec<f32> {
    let (mut thud_lp, mut rubble_lp, mut rubble_hp) = (Lowpass::default(), Lowpass::default(), Lowpass::default());
    let mut phase = 0.0f32;
    (0..len(total))
        .map(|i| {
            let t = time(i);
            let n = rng.noise();
            let freq = 28.0 + 27.0 * (-t / 0.1).exp();
            phase += std::f32::consts::TAU * freq / RATE as f32;
            let thud = phase.sin() * env(t, 0.004, 0.18);
            let body = thud_lp.run(n, 300.0) * 3.0 * env(t, 0.003, 0.12);
            let rubble = (rubble_lp.run(n, 2500.0) - rubble_hp.run(n, 400.0)) * env(t, 0.05, 0.45) * 0.5;
            let pebble = if rng.noise() > 0.995 {
                rng.noise() * env(t, 0.08, 0.5) * 0.8
            } else {
                0.0
            };
            (thud + body + rubble + pebble) * tail(t, total, 0.25)
        })
        .collect()
}

/// Ein Sound nach Name, `None` für unbekannte Namen.
pub fn render(name: &str, seed: u32) -> Option<Vec<f32>> {
    let (_, total) = SOUNDS.iter().find(|(n, _)| *n == name)?;
    let salt = SOUNDS.iter().position(|(n, _)| *n == name)? as u32;
    let mut rng = Rng((seed.wrapping_mul(0x9e37_79b9) ^ salt.wrapping_mul(0x85eb_ca6b)).max(1));
    let s = match name {
        "schuss" => schuss(&mut rng, *total),
        "rakete" => rakete(&mut rng, *total),
        "explosion_gross" => explosion(&mut rng, *total, 1.6),
        "explosion_klein" => explosion(&mut rng, *total, 0.8),
        "bohrer" => bohrer(&mut rng, *total),
        "schritt" => schritt(&mut rng, *total),
        "klick" => klick(&mut rng, *total),
        "aufnehmen" => aufnehmen(&mut rng, *total),
        "aufprall" => aufprall(&mut rng, *total),
        _ => return None,
    };
    Some(normalize(s))
}

pub fn render_all(seed: u32) -> Vec<(&'static str, Vec<f32>)> {
    SOUNDS
        .iter()
        .map(|(n, _)| (*n, render(n, seed).expect("Name aus SOUNDS")))
        .collect()
}

/// WAV-Datei: PCM, 16 Bit, mono, [`RATE`].
pub fn wav_bytes(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&RATE.to_le_bytes());
    b.extend_from_slice(&(RATE * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
        b.extend_from_slice(&v.to_le_bytes());
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_has_its_length_and_does_not_clip() {
        for (name, samples) in render_all(1) {
            let (_, total) = SOUNDS.iter().find(|(n, _)| *n == name).unwrap();
            assert_eq!(samples.len(), len(*total), "{name}: Länge");
            assert!(samples.iter().all(|s| s.is_finite()), "{name}: NaN");
            let peak = samples.iter().fold(0.0f32, |a, s| a.max(s.abs()));
            assert!(peak <= PEAK + 1e-4, "{name}: Spitze {peak} clippt");
            assert!(peak > 0.5, "{name}: zu leise, Spitze {peak}");
            // Kein Knacken am Ende (außer der Schleife).
            if name != "bohrer" {
                assert!(samples.last().unwrap().abs() < 0.01, "{name}: endet nicht leise");
            }
        }
    }

    #[test]
    fn drill_loops_without_a_jump() {
        let s = render("bohrer", 1).unwrap();
        let seam = (s[0] - s[s.len() - 1]).abs();
        let typical = s.windows(2).map(|w| (w[0] - w[1]).abs()).sum::<f32>() / (s.len() - 1) as f32;
        assert!(seam < typical * 6.0, "Naht {seam} gegen typisch {typical}");
    }

    #[test]
    fn same_seed_same_sound_and_header_is_valid() {
        assert_eq!(render("explosion_gross", 7), render("explosion_gross", 7));
        assert_ne!(render("explosion_gross", 7), render("explosion_gross", 8));
        assert!(render("gibt_es_nicht", 1).is_none());
        let s = render("klick", 1).unwrap();
        let b = wav_bytes(&s);
        assert_eq!(&b[0..4], b"RIFF");
        assert_eq!(&b[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize, b.len() - 8);
        assert_eq!(u32::from_le_bytes(b[40..44].try_into().unwrap()) as usize, s.len() * 2);
        assert_eq!(u32::from_le_bytes(b[24..28].try_into().unwrap()), RATE);
    }
}
