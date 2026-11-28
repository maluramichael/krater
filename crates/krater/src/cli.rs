//! Kommandozeile von krater, von Hand geparst (zwei Modi, wenige Flags, kein Crate nötig).

use krater_engine::camera::FlyCamera;
use std::path::PathBuf;

pub const USAGE: &str = "\
krater [<szene>] [--cam x,y,z,yaw,pitch] [--dither] [--no-vsync] [--demo [--out ordner]]
krater --shot <szene> [--cam x,y,z,yaw,pitch] [--dither] [--sim S] [--walk S] [--waffe N] [--feuer S] [--warten S] [--zuenden] [--krater x,y,z,r]... [--out bild.png] [--bench N]

  <szene>        Karte (`maps/<name>.ron`), `huegel` (SDF-Testwelt) oder `test` (Würfelgitter).
                 Ohne Angabe: maps/steinbruch.ron.
  --cam          Startkamera: Position in Metern, Gier und Nickwinkel in Grad (Standard: je nach Szene).
  --dither       Ordered Dithering vor der Palette (im Fenster mit F2 umschaltbar).
  --no-vsync     Im Fenster nicht auf den Bildschirm warten (fps messen).
  --demo         30 s automatischer Lauf im Fenster (Rundgang, 20 Raketen, Haftladungen, Bohrer), misst
                 Bildzeiten und speichert Screenshots nach --out (Standard: demo), schließt danach.
  --shot         Ohne Fenster rendern.
  --krater ...   Vor dem Bild einen Krater sprengen (Mitte in Metern, Grundradius), mehrfach möglich.
                 Mit --sim, --warten oder einer Waffe läuft er durchs Spiel: Was danach keinen Halt hat, stürzt ein.
  --waffe N      Waffe 1 bis 4 (Sturmgewehr, Raketenwerfer, Haftladung, Bohrer) mit Viewmodel und HUD zeigen.
  --feuer S      Nach --sim/--walk S Sekunden mit der Waffe feuern.
  --warten S     Danach S Sekunden ohne Eingabe weiterlaufen lassen (Projektile fliegen, Funken verglühen).
  --zuenden      Danach alle Haftladungen zünden.
  --sim S        Vor dem Bild den Spieler S Sekunden ohne Eingabe simulieren (fallen, landen), Bild aus seinen Augen.
  --walk S       Danach S Sekunden geradeaus in Blickrichtung gehen.
  --out          PNG in interner Auflösung schreiben (mit --shot).
  --bench N      N Bilder inklusive Blit auf 1920x1080 offscreen rendern und Frame-Zeit ausgeben (mit --shot).";

/// Fenstergröße des Benchmarks.
pub const BENCH_WINDOW: (u32, u32) = (1920, 1080);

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
        dither: bool,
        vsync: bool,
        /// Demo-Lauf, Screenshots in diesen Ordner.
        demo: Option<PathBuf>,
    },
    Shot {
        scene: Scene,
        camera: Option<FlyCamera>,
        dither: bool,
        out: Option<PathBuf>,
        bench: Option<u32>,
        /// Spieler vorher simulieren: (Sekunden ohne Eingabe, Sekunden vorwärts).
        sim: Option<(f32, f32)>,
        /// Krater vor dem Bild: Mittelpunkt und Grundradius.
        craters: Vec<([f32; 3], f32)>,
        /// Waffe 1 bis 4 zeigen.
        weapon: Option<u8>,
        /// Sekunden Dauerfeuer.
        fire: f32,
        /// Sekunden danach ohne Eingabe.
        wait: f32,
        detonate: bool,
    },
    Help,
}

/// Karte ohne Argument.
pub const DEFAULT_MAP: &str = "maps/steinbruch.ron";

fn scene_from(arg: &str) -> Scene {
    match arg {
        "test" => Scene::Test,
        "huegel" => Scene::Huegel,
        _ => Scene::Map(PathBuf::from(arg)),
    }
}

/// `x,y,z,r` in Metern, Radius zwischen 0,25 und 16 m.
fn parse_crater(spec: &str) -> Result<([f32; 3], f32), String> {
    let v: Vec<f32> = spec
        .split(',')
        .map(|p| p.trim().parse::<f32>())
        .collect::<Result<_, _>>()
        .map_err(|_| format!("--krater erwartet x,y,z,r als Zahlen: {spec}"))?;
    if v.len() != 4 || v.iter().any(|x| !x.is_finite()) {
        return Err(format!("--krater erwartet 4 Werte x,y,z,r: {spec}"));
    }
    if !(0.25..=16.0).contains(&v[3]) {
        return Err(format!("--krater: Radius {} liegt nicht zwischen 0,25 und 16 m", v[3]));
    }
    Ok(([v[0], v[1], v[2]], v[3]))
}

/// Parst die Argumente ohne Programmnamen.
pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Command, String> {
    let mut args = args.into_iter();
    let mut shot: Option<Scene> = None;
    let mut scene: Option<Scene> = None;
    let mut camera = None;
    let mut out: Option<PathBuf> = None;
    let mut bench: Option<u32> = None;
    let mut dither = false;
    let mut vsync = true;
    let mut demo = false;
    let mut craters: Vec<([f32; 3], f32)> = Vec::new();
    let mut weapon: Option<u8> = None;
    let mut fire = 0.0;
    let mut wait = 0.0;
    let mut detonate = false;
    let mut sim_idle: Option<f32> = None;
    let mut sim_walk: Option<f32> = None;
    let seconds = |flag: &str, v: String| -> Result<f32, String> {
        let s: f32 = v.parse().map_err(|_| format!("{flag}: '{v}' ist keine Zahl"))?;
        if !(0.0..=600.0).contains(&s) {
            return Err(format!("{flag}: {s} liegt nicht zwischen 0 und 600 Sekunden"));
        }
        Ok(s)
    };

    while let Some(arg) = args.next() {
        let mut value = |flag: &str| args.next().ok_or_else(|| format!("{flag} braucht einen Wert"));
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--shot" => shot = Some(scene_from(&value("--shot")?)),
            "--cam" => camera = Some(FlyCamera::parse(&value("--cam")?)?),
            "--out" => out = Some(PathBuf::from(value("--out")?)),
            "--bench" => {
                let v = value("--bench")?;
                let n: u32 = v.parse().map_err(|_| format!("--bench: '{v}' ist keine Zahl"))?;
                if n == 0 {
                    return Err("--bench braucht mindestens 1 Bild".into());
                }
                bench = Some(n);
            }
            "--krater" => craters.push(parse_crater(&value("--krater")?)?),
            "--waffe" => {
                let v = value("--waffe")?;
                let n: u8 = v.parse().map_err(|_| format!("--waffe: '{v}' ist keine Zahl"))?;
                if !(1..=4).contains(&n) {
                    return Err(format!("--waffe: {n} gibt es nicht, nur 1 bis 4"));
                }
                weapon = Some(n);
            }
            "--feuer" => fire = seconds("--feuer", value("--feuer")?)?,
            "--warten" => wait = seconds("--warten", value("--warten")?)?,
            "--zuenden" => detonate = true,
            "--sim" => sim_idle = Some(seconds("--sim", value("--sim")?)?),
            "--walk" => sim_walk = Some(seconds("--walk", value("--walk")?)?),
            "--dither" => dither = true,
            "--no-vsync" => vsync = false,
            "--demo" => demo = true,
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
            if out.is_none() && bench.is_none() {
                return Err("--shot braucht --out bild.png oder --bench N".into());
            }
            if !vsync || demo {
                return Err("--no-vsync und --demo gelten nur im Fenster".into());
            }
            let sim = match (sim_idle, sim_walk) {
                (None, None) => None,
                (i, w) => Some((i.unwrap_or(0.0), w.unwrap_or(0.0))),
            };
            Ok(Command::Shot {
                scene: shot_scene,
                camera,
                dither,
                out,
                bench,
                sim,
                craters,
                weapon,
                fire,
                wait,
                detonate,
            })
        }
        None => {
            if (out.is_some() && !demo)
                || bench.is_some()
                || sim_idle.is_some()
                || sim_walk.is_some()
                || !craters.is_empty()
                || weapon.is_some()
                || fire > 0.0
                || wait > 0.0
                || detonate
            {
                return Err(
                    "--out (außer mit --demo), --bench, --sim, --walk und --krater gibt es nur zusammen mit --shot"
                        .into(),
                );
            }
            Ok(Command::Play {
                scene: scene.unwrap_or_else(|| Scene::Map(PathBuf::from(DEFAULT_MAP))),
                camera,
                dither,
                vsync,
                demo: demo.then(|| out.unwrap_or_else(|| PathBuf::from("demo"))),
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
    fn no_args_plays_the_quarry_with_scene_camera() {
        assert_eq!(
            p(&[]).unwrap(),
            Command::Play {
                scene: Scene::Map(PathBuf::from(DEFAULT_MAP)),
                camera: None,
                dither: false,
                vsync: true,
                demo: None,
            }
        );
        assert_eq!(
            p(&["test", "--dither", "--no-vsync"]).unwrap(),
            Command::Play {
                scene: Scene::Test,
                camera: None,
                dither: true,
                vsync: false,
                demo: None,
            }
        );
        assert_eq!(
            p(&["--demo", "--no-vsync", "--out", "bilder"]).unwrap(),
            Command::Play {
                scene: Scene::Map(PathBuf::from(DEFAULT_MAP)),
                camera: None,
                dither: false,
                vsync: false,
                demo: Some(PathBuf::from("bilder")),
            }
        );
        assert!(
            matches!(p(&["--demo"]).unwrap(), Command::Play { demo: Some(d), .. } if d == std::path::Path::new("demo"))
        );
        assert!(p(&["--out", "x.png"]).is_err());
        assert!(p(&["--shot", "test", "--demo", "--out", "x.png"]).is_err());
    }

    #[test]
    fn shot_with_cam_out_and_dither() {
        let cmd = p(&[
            "--shot",
            "test",
            "--cam",
            "1,2,3,45,-10",
            "--out",
            "a/b.png",
            "--dither",
        ])
        .unwrap();
        assert_eq!(
            cmd,
            Command::Shot {
                scene: Scene::Test,
                camera: Some(FlyCamera::new(Vec3::new(1.0, 2.0, 3.0), 45.0, -10.0)),
                dither: true,
                out: Some(PathBuf::from("a/b.png")),
                bench: None,
                sim: None,
                craters: vec![],
                weapon: None,
                fire: 0.0,
                wait: 0.0,
                detonate: false,
            }
        );
    }

    #[test]
    fn bench_without_png() {
        let cmd = p(&["--shot", "maps/test.ron", "--bench", "200"]).unwrap();
        assert!(matches!(
            cmd,
            Command::Shot {
                out: None,
                bench: Some(200),
                ..
            }
        ));
    }

    #[test]
    fn sim_and_walk() {
        let cmd = p(&["--shot", "maps/test.ron", "--walk", "2.5", "--out", "x.png"]).unwrap();
        assert!(matches!(
            cmd,
            Command::Shot {
                sim: Some((0.0, 2.5)),
                ..
            }
        ));
        let cmd = p(&["--shot", "huegel", "--sim", "3", "--out", "x.png"]).unwrap();
        assert!(matches!(
            cmd,
            Command::Shot {
                sim: Some((3.0, 0.0)),
                ..
            }
        ));
        assert!(p(&["--sim", "3"]).is_err());
        assert!(p(&["--shot", "test", "--sim", "-1", "--out", "x.png"]).is_err());
    }

    #[test]
    fn craters_are_collected() {
        let cmd = p(&[
            "--shot",
            "maps/test.ron",
            "--krater",
            "16,2,14,2",
            "--krater",
            "1,2,3,4",
            "--out",
            "x.png",
        ])
        .unwrap();
        let Command::Shot { craters, .. } = cmd else { panic!() };
        assert_eq!(craters, vec![([16.0, 2.0, 14.0], 2.0), ([1.0, 2.0, 3.0], 4.0)]);
        assert!(p(&["--shot", "test", "--krater", "1,2,3", "--out", "x.png"]).is_err());
        assert!(p(&["--shot", "test", "--krater", "1,2,3,99", "--out", "x.png"]).is_err());
        assert!(p(&["--krater", "1,2,3,2"]).is_err());
    }

    #[test]
    fn weapon_fire_and_detonate() {
        let cmd = p(&[
            "--shot",
            "maps/test.ron",
            "--waffe",
            "3",
            "--feuer",
            "1.5",
            "--zuenden",
            "--out",
            "x.png",
        ])
        .unwrap();
        assert!(matches!(
            cmd,
            Command::Shot {
                weapon: Some(3),
                detonate: true,
                ..
            }
        ));
        assert!(p(&["--shot", "test", "--waffe", "5", "--out", "x.png"]).is_err());
        assert!(p(&["--waffe", "1"]).is_err());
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
        assert!(p(&["--shot", "test"]).is_err(), "weder --out noch --bench");
        assert!(p(&["--shot"]).is_err(), "fehlender Wert");
        assert!(p(&["--out", "x.png"]).is_err(), "--out ohne --shot");
        assert!(p(&["--bench", "10"]).is_err(), "--bench ohne --shot");
        assert!(p(&["--shot", "test", "--bench", "0"]).is_err());
        assert!(p(&["--shot", "test", "--bench", "x"]).is_err());
        assert!(p(&["--shot", "test", "--out", "a.png", "--no-vsync"]).is_err());
        assert!(p(&["--bogus"]).is_err());
        assert!(p(&["test", "noch-eins"]).is_err());
        assert!(p(&["--cam", "1,2"]).is_err());
    }
}
