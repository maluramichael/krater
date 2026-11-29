//! Sound: Ereignisse aus der Simulation und räumliche Wiedergabe mit kira. Die WAVs erzeugt
//! `tools/sfxgen` nach `assets/sounds/`. Ohne Audiogerät (oder ohne Dateien) bleibt das Spiel stumm,
//! statt abzubrechen.

use glam::{Quat, Vec3};
use kira::sound::static_sound::StaticSoundData;
use kira::track::{SpatialTrackBuilder, SpatialTrackDistances};
use kira::{AudioManager, AudioManagerSettings, DefaultBackend, Tween};
use std::path::Path;

/// Alle Sounds. Die Dateinamen müssen zu `tools/sfxgen` passen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sfx {
    Schuss,
    Rakete,
    ExplosionGross,
    ExplosionKlein,
    Bohrer,
    Schritt,
    Klick,
    Aufnehmen,
    Aufprall,
}

impl Sfx {
    pub const ALL: [Sfx; 9] = [
        Sfx::Schuss,
        Sfx::Rakete,
        Sfx::ExplosionGross,
        Sfx::ExplosionKlein,
        Sfx::Bohrer,
        Sfx::Schritt,
        Sfx::Klick,
        Sfx::Aufnehmen,
        Sfx::Aufprall,
    ];

    pub fn file(self) -> &'static str {
        match self {
            Sfx::Schuss => "schuss.wav",
            Sfx::Rakete => "rakete.wav",
            Sfx::ExplosionGross => "explosion_gross.wav",
            Sfx::ExplosionKlein => "explosion_klein.wav",
            Sfx::Bohrer => "bohrer.wav",
            Sfx::Schritt => "schritt.wav",
            Sfx::Klick => "klick.wav",
            Sfx::Aufnehmen => "aufnehmen.wav",
            Sfx::Aufprall => "aufprall.wav",
        }
    }

    /// Bis hierher (Meter) ist der Sound zu hören.
    fn reach(self) -> f32 {
        match self {
            Sfx::ExplosionGross => 120.0,
            Sfx::ExplosionKlein | Sfx::Rakete | Sfx::Schuss | Sfx::Aufprall => 80.0,
            Sfx::Bohrer => 30.0,
            Sfx::Schritt | Sfx::Klick | Sfx::Aufnehmen => 15.0,
        }
    }
}

/// Ein Sound an einer Stelle der Welt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoundEvent {
    pub sfx: Sfx,
    pub position: Vec3,
}

/// Blickrichtung der Kamera als Orientierung für kira (rechtes Ohr +X, Blick -Z wie die Kamera).
pub fn listener_orientation(yaw_deg: f32, pitch_deg: f32) -> Quat {
    Quat::from_rotation_y(yaw_deg.to_radians()) * Quat::from_rotation_x(pitch_deg.to_radians())
}

/// Spielt Ereignisse räumlich ab, der Bohrer läuft als Schleife, solange gebohrt wird.
pub struct Audio {
    manager: AudioManager<DefaultBackend>,
    listener: kira::listener::ListenerHandle,
    sounds: Vec<(Sfx, StaticSoundData)>,
    drill: Option<(
        kira::track::SpatialTrackHandle,
        kira::sound::static_sound::StaticSoundHandle,
    )>,
}

impl Audio {
    /// Öffnet das Standardgerät und lädt alle Sounds. Fehlt etwas, kommt eine Meldung zurück.
    pub fn new(dir: &Path) -> Result<Self, String> {
        let mut manager = AudioManager::<DefaultBackend>::new(AudioManagerSettings::default())
            .map_err(|e| format!("Audiogerät: {e}"))?;
        let listener = manager
            .add_listener(Vec3::ZERO, Quat::IDENTITY)
            .map_err(|e| format!("Audio-Listener: {e}"))?;
        let mut sounds = Vec::new();
        for sfx in Sfx::ALL {
            let path = dir.join(sfx.file());
            let data = StaticSoundData::from_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            sounds.push((sfx, data));
        }
        Ok(Self {
            manager,
            listener,
            sounds,
            drill: None,
        })
    }

    fn data(&self, sfx: Sfx) -> StaticSoundData {
        self.sounds
            .iter()
            .find(|(s, _)| *s == sfx)
            .map(|(_, d)| d.clone())
            .expect("alle Sounds geladen")
    }

    fn track(&mut self, sfx: Sfx, at: Vec3, persist: bool) -> Option<kira::track::SpatialTrackHandle> {
        let builder = SpatialTrackBuilder::new()
            .distances(SpatialTrackDistances {
                min_distance: 2.0,
                max_distance: sfx.reach(),
            })
            .persist_until_sounds_finish(persist);
        self.manager.add_spatial_sub_track(&self.listener, at, builder).ok()
    }

    /// Ohren an die Kamera setzen.
    pub fn set_listener(&mut self, position: Vec3, yaw_deg: f32, pitch_deg: f32) {
        self.listener.set_position(position, Tween::default());
        self.listener
            .set_orientation(listener_orientation(yaw_deg, pitch_deg), Tween::default());
    }

    /// Einmalige Sounds abspielen, jeder auf einer eigenen räumlichen Spur.
    pub fn play(&mut self, events: &[SoundEvent]) {
        for e in events {
            let data = self.data(e.sfx);
            if let Some(mut track) = self.track(e.sfx, e.position, true) {
                let _ = track.play(data);
            }
        }
    }

    /// Bohrer-Schleife an `at` starten, nachführen oder mit `None` stoppen.
    pub fn drill(&mut self, at: Option<Vec3>) {
        match (at, self.drill.as_mut()) {
            (Some(p), Some((track, _))) => track.set_position(p, Tween::default()),
            (Some(p), None) => {
                let data = self.data(Sfx::Bohrer).loop_region(..);
                if let Some(mut track) = self.track(Sfx::Bohrer, p, false)
                    && let Ok(handle) = track.play(data)
                {
                    self.drill = Some((track, handle));
                }
            }
            (None, Some(_)) => {
                if let Some((_, mut handle)) = self.drill.take() {
                    handle.stop(Tween::default());
                }
            }
            (None, None) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Braucht ein Audiogerät, deshalb nur von Hand: `cargo test -p krater-engine -- --ignored audio`.
    #[test]
    #[ignore]
    fn plays_on_the_default_device() {
        let mut a = Audio::new(&crate::assets::assets_dir().join("sounds")).unwrap();
        a.set_listener(Vec3::ZERO, 0.0, 0.0);
        a.play(&[SoundEvent {
            sfx: Sfx::ExplosionKlein,
            position: Vec3::new(-3.0, 0.0, -5.0),
        }]);
        a.drill(Some(Vec3::new(2.0, 0.0, -1.0)));
        std::thread::sleep(std::time::Duration::from_millis(600));
        a.drill(None);
        std::thread::sleep(std::time::Duration::from_millis(300));
    }

    #[test]
    fn orientation_matches_camera() {
        // Kamera: Gier 0 blickt nach -Z, positive Gier dreht nach links.
        let q = listener_orientation(90.0, 0.0);
        assert!((q * Vec3::NEG_Z - Vec3::NEG_X).length() < 1e-5);
        assert!((q * Vec3::X - Vec3::NEG_Z).length() < 1e-5);
        let up = listener_orientation(0.0, 30.0) * Vec3::NEG_Z;
        assert!(up.y > 0.4);
    }

    #[test]
    fn every_sound_has_a_wav_in_the_repo() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/sounds");
        for s in Sfx::ALL {
            let path = dir.join(s.file());
            let data = StaticSoundData::from_file(&path)
                .unwrap_or_else(|e| panic!("{}: {e}, tools/sfxgen laufen lassen", path.display()));
            let secs = data.duration().as_secs_f32();
            assert!(secs > 0.05 && secs < 3.0, "{}: {secs} s", s.file());
        }
    }
}
