//! Kommandozeile von krater, von Hand geparst (zwei Modi, wenige Flags, kein Crate nötig).

use krater_engine::camera::FlyCamera;
use std::path::PathBuf;

pub const USAGE: &str = "\
krater [<szene>] [--cam x,y,z,yaw,pitch]
krater --shot <szene> [--cam x,y,z,yaw,pitch] --out bild.png

  <szene>        `huegel` (SDF-Testwelt, Standard) oder `test` (Würfelgitter). Karten kommen mit dem Levelformat.
  --cam          Startkamera: Position in Metern, Gier und Nickwinkel in Grad (Standard: je nach Szene).
  --shot         Ohne Fenster rendern und ein PNG in interner Auflösung schreiben.
  --out          Zieldatei für --shot.";

#[derive(Debug, Clone, PartialEq)]
pub enum Scene {
    Test,
    Huegel,
    Map(PathBuf),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Play {
        scene: Scene,
        camera: Option<FlyCamera>,
    },
    Shot {
        scene: Scene,
        camera: Option<FlyCamera>,
        out: PathBuf,
    },
    Help,
}

fn scene_from(arg: &str) -> Scene {
    match arg {
        "test" => Scene::Test,
        "huegel" => Scene::Huegel,
        _ => Scene::Map(PathBuf::from(arg)),
    }
}

/// Parst die Argumente ohne Programmnamen.
pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Command, String> {
    let mut args = args.into_iter();
    let mut shot: Option<Scene> = None;
    let mut scene: Option<Scene> = None;
    let mut camera = None;
    let mut out: Option<PathBuf> = None;

    while let Some(arg) = args.next() {
        let mut value = |flag: &str| args.next().ok_or_else(|| format!("{flag} braucht einen Wert"));
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--shot" => shot = Some(scene_from(&value("--shot")?)),
            "--cam" => camera = Some(FlyCamera::parse(&value("--cam")?)?),
            "--out" => out = Some(PathBuf::from(value("--out")?)),
            s if s.starts_with('-') => return Err(format!("unbekannte Option {s}")),
            s if scene.is_none() => scene = Some(scene_from(s)),
            s => return Err(format!("überzähliges Argument {s}")),
        }
    }

    match shot {
        Some(shot_scene) => {
            if scene.is_some() {
                return Err("bei --shot die Szene nur hinter --shot angeben".into());
            }
            let out = out.ok_or("--shot braucht --out bild.png")?;
            Ok(Command::Shot {
                scene: shot_scene,
                camera,
                out,
            })
        }
        None => {
            if out.is_some() {
                return Err("--out gibt es nur zusammen mit --shot".into());
            }
            Ok(Command::Play {
                scene: scene.unwrap_or(Scene::Huegel),
                camera,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    fn p(args: &[&str]) -> Result<Command, String> {
        parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn no_args_plays_hills_with_scene_camera() {
        assert_eq!(
            p(&[]).unwrap(),
            Command::Play {
                scene: Scene::Huegel,
                camera: None
            }
        );
        assert!(matches!(
            p(&["test"]).unwrap(),
            Command::Play { scene: Scene::Test, .. }
        ));
    }

    #[test]
    fn shot_with_cam_and_out() {
        let cmd = p(&["--shot", "test", "--cam", "1,2,3,45,-10", "--out", "a/b.png"]).unwrap();
        assert_eq!(
            cmd,
            Command::Shot {
                scene: Scene::Test,
                camera: Some(FlyCamera::new(Vec3::new(1.0, 2.0, 3.0), 45.0, -10.0)),
                out: PathBuf::from("a/b.png"),
            }
        );
    }

    #[test]
    fn map_path_is_kept() {
        let cmd = p(&["--shot", "maps/steinbruch.ron", "--out", "x.png"]).unwrap();
        assert!(
            matches!(cmd, Command::Shot { scene: Scene::Map(m), .. } if m == std::path::Path::new("maps/steinbruch.ron"))
        );
    }

    #[test]
    fn errors_are_reported() {
        assert!(p(&["--shot", "test"]).is_err(), "fehlendes --out");
        assert!(p(&["--shot"]).is_err(), "fehlender Wert");
        assert!(p(&["--out", "x.png"]).is_err(), "--out ohne --shot");
        assert!(p(&["--bogus"]).is_err());
        assert!(p(&["test", "noch-eins"]).is_err());
        assert!(p(&["--cam", "1,2"]).is_err());
    }
}
