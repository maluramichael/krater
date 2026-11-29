mod cli;

use cli::{Command, Scene};
use glam::IVec3;
use krater_engine::assets::{RenderAssets, assets_dir};
use krater_engine::camera::FlyCamera;
use krater_engine::config::RenderResolution;
use krater_engine::game::GameInput;
use krater_engine::lighting::Lighting;
use krater_engine::map::Map;
use krater_engine::player::{PlayerInput, TICK};
use krater_engine::render::FrameExtras;
use krater_engine::scene::Scene as SceneData;
use krater_engine::weapons::{WeaponInput, WeaponKind};
use krater_engine::{app, bake, meshing, shot, terrain, testscene};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

/// Baut Meshes, Licht und Startkamera einer Szene.
fn load_scene(scene: &Scene) -> Result<SceneData, String> {
    match scene {
        Scene::Test => Ok(SceneData {
            meshes: vec![(IVec3::ZERO, testscene::build())],
            lighting: Lighting::outdoor(),
            camera: FlyCamera::default(),
            world: None,
            entities: Vec::new(),
            name: "test".into(),
        }),
        Scene::Huegel => {
            let t = Instant::now();
            let world = terrain::build();
            let fill = t.elapsed();
            let (meshes, s) = meshing::mesh_world(&world);
            println!(
                "krater: Welt {} Chunks ({} einheitlich), Füllen {:.1} ms, Meshen {:.1} ms für {} Chunks mit Mesh, \
                 {:.0} µs pro Chunk, {} Dreiecke",
                world.chunk_count(),
                s.uniform_chunks,
                fill.as_secs_f64() * 1000.0,
                s.total.as_secs_f64() * 1000.0,
                s.meshed_chunks,
                s.per_meshed_chunk.as_secs_f64() * 1e6,
                s.triangles
            );
            Ok(SceneData {
                meshes,
                lighting: Lighting::outdoor(),
                camera: terrain::start_camera(),
                world: Some(Arc::new(world)),
                entities: Vec::new(),
                name: "huegel".into(),
            })
        }
        Scene::Map(path) => {
            // Relativ zum Arbeitsordner, sonst neben dem Asset-Ordner (Start aus target/release).
            let fallback = assets_dir().join("..").join(path);
            let path = if path.is_file() || !fallback.is_file() {
                path
            } else {
                &fallback
            };
            let map = Map::load(path)?;
            let t = Instant::now();
            let world = bake::bake(&map);
            let bake_time = t.elapsed();
            let (meshes, s) = meshing::mesh_world(&world);
            println!(
                "krater: Karte \"{}\" {} Brushes, {} Chunks ({} einheitlich), Backen {:.1} ms, Meshen {:.1} ms, \
                 {} Dreiecke in {} Meshes",
                map.name,
                map.brushes.len(),
                world.chunk_count(),
                s.uniform_chunks,
                bake_time.as_secs_f64() * 1000.0,
                s.total.as_secs_f64() * 1000.0,
                s.triangles,
                s.meshed_chunks
            );
            Ok(SceneData {
                meshes,
                lighting: map.lighting(),
                camera: map.start_camera(),
                world: Some(Arc::new(world)),
                name: map.name.clone(),
                entities: map.entities,
            })
        }
    }
}

fn run(cmd: Command) -> Result<(), String> {
    let res = RenderResolution::default();
    match cmd {
        Command::Help => {
            println!("{}", cli::USAGE);
            Ok(())
        }
        Command::Play {
            scene,
            camera,
            dither,
            vsync,
            demo,
        } => {
            let mut data = load_scene(&scene)?;
            if let Some(c) = camera {
                data.camera = c;
            }
            let assets = RenderAssets::load(&assets_dir())?;
            app::run(data, assets, res, app::Options { dither, vsync, demo }).map_err(|e| e.to_string())
        }
        Command::Shot {
            scene,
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
        } => {
            let mut data = load_scene(&scene)?;
            if let Some(c) = camera {
                data.camera = c;
            }
            let game_mode = sim.is_some() || weapon.is_some() || fire > 0.0 || wait > 0.0 || detonate;
            for (i, (center, radius)) in craters.iter().enumerate().filter(|_| !game_mode) {
                let r = data
                    .carve(glam::Vec3::from(*center), *radius, i as u32 + 1)
                    .ok_or("--krater braucht eine Szene mit Welt (Karte oder huegel)")?;
                println!(
                    "krater: Krater {} bei {:?}, Grundradius {} m, Material {} -> Radius {:.2} m, {} Voxel weg, Abtrag {:.1} ms, Remesh {} Chunks {:.1} ms in {} Frames (Budget 4 ms, längster {:.1} ms), Treffer bis Mesh {:.1} ms",
                    i + 1,
                    center,
                    radius,
                    r.carve.material,
                    r.carve.radius,
                    r.carve.removed,
                    r.carve.time.as_secs_f64() * 1000.0,
                    r.carve.dirty.len(),
                    r.remesh.as_secs_f64() * 1000.0,
                    r.frames,
                    r.max_frame.as_secs_f64() * 1000.0,
                    r.total.as_secs_f64() * 1000.0
                );
            }
            let mut camera = data.camera;
            let assets = RenderAssets::load(&assets_dir())?;
            let mut extras = FrameExtras::default();
            if game_mode {
                let mut game = data
                    .new_game()
                    .ok_or("--sim, --walk, --waffe und --feuer brauchen eine Szene mit Welt (Karte oder huegel)")?;
                let (yaw, pitch) = (camera.yaw, camera.pitch);
                let select = weapon.map(|n| WeaponKind::ALL[n as usize - 1]);
                let input = |forward: f32, fire: bool, detonate: bool| GameInput {
                    player: PlayerInput {
                        forward,
                        yaw,
                        ..Default::default()
                    },
                    pitch,
                    weapon: WeaponInput {
                        fire,
                        detonate,
                        select,
                        cycle: 0,
                    },
                };
                // Mit Simulation laufen Krater durchs Spiel, dann stürzt ein, was keinen Halt mehr hat.
                for (i, (center, radius)) in craters.iter().enumerate() {
                    let r = game.carve(glam::Vec3::from(*center), *radius, i as u32 + 1);
                    let c = game.last_collapse.as_ref().expect("carve setzt den Einsturz");
                    println!(
                        "krater: Krater {} bei {:?}, Radius {:.2} m, {} Voxel weg, Abtrag {:.1} ms, Flood-Fill {} Voxel in {:.2} ms, {} Trümmer mit {} Voxeln in {:.2} ms",
                        i + 1,
                        center,
                        r.radius,
                        r.removed,
                        r.time.as_secs_f64() * 1000.0,
                        c.visited,
                        c.flood.as_secs_f64() * 1000.0,
                        c.pieces,
                        c.voxels,
                        c.spawn.as_secs_f64() * 1000.0
                    );
                }
                let ticks = |s: f32| (s / TICK).round() as usize;
                // Längster Tick (Abtrag, Einsturz, Physik) für die Messung von Bildspitzen.
                let mut longest = std::time::Duration::ZERO;
                let mut timed = |g: &mut krater_engine::game::Game, i: GameInput| {
                    let t = std::time::Instant::now();
                    g.tick(&i, None);
                    longest = longest.max(t.elapsed());
                };
                let (idle, walk) = sim.unwrap_or((0.0, 0.0));
                for _ in 0..ticks(idle) {
                    timed(&mut game, input(0.0, false, false));
                }
                for _ in 0..ticks(walk) {
                    timed(&mut game, input(1.0, false, false));
                }
                for _ in 0..ticks(fire) {
                    timed(&mut game, input(0.0, true, false));
                }
                for _ in 0..ticks(wait) {
                    timed(&mut game, input(0.0, false, false));
                }
                if detonate {
                    timed(&mut game, input(0.0, false, true));
                    // Die Ladungen gehen nacheinander hoch, das Bild kommt kurz nach der letzten: Blitz und
                    // Funken noch sichtbar.
                    while !game.weapons.charges.is_empty() {
                        timed(&mut game, input(0.0, false, false));
                    }
                    for _ in 0..3 {
                        timed(&mut game, input(0.0, false, false));
                    }
                }
                let t = std::time::Instant::now();
                let mut chunks = 0;
                while !game.remesh.is_empty() {
                    let updated = game.remesh.process(&game.world, std::time::Duration::MAX);
                    chunks += updated.len();
                    data.replace_meshes(updated);
                }
                camera = game.view(yaw, pitch);
                let p = &game.player;
                println!(
                    "krater: Spieler nach {idle} s + {walk} s, {fire} s Feuer{}: Füße {:.2},{:.2},{:.2}, Boden {}, v {:.2} m/s, \
                     Munition {:?}, Trümmer {}, Remesh {chunks} Chunks in {:.1} ms, längster Tick {:.1} ms",
                    if detonate { ", gezündet" } else { "" },
                    p.position.x,
                    p.position.y,
                    p.position.z,
                    if p.on_ground { "ja" } else { "nein" },
                    p.velocity.length(),
                    game.weapons.ammo,
                    game.debris.len(),
                    t.elapsed().as_secs_f64() * 1000.0,
                    longest.as_secs_f64() * 1000.0
                );
                extras = game.extras(&camera, weapon.is_some(), (res.width, res.height), &assets.palette);
            }
            if let Some(out) = out {
                let report =
                    shot::render_png(&data, &assets, &camera, res, dither, &extras, &out).map_err(|e| e.to_string())?;
                println!(
                    "krater: {} geschrieben ({}x{}, {} Dreiecke in {} Meshes, Rendern+Readback {:.1} ms, {}{}{})",
                    out.display(),
                    report.width,
                    report.height,
                    data.triangle_count(),
                    data.meshes.len(),
                    report.render_time.as_secs_f64() * 1000.0,
                    report.adapter,
                    if report.fallback { ", Fallback" } else { "" },
                    if dither { ", Dithering" } else { "" }
                );
            }
            if let Some(frames) = bench {
                let b = shot::bench(&data, &assets, &camera, res, dither, frames, cli::BENCH_WINDOW)
                    .map_err(|e| e.to_string())?;
                println!(
                    "krater: Bench {} Bilder auf {}x{}: Mittel {:.3} ms, min {:.3} ms, max {:.3} ms ({:.0} fps), {}",
                    b.frames,
                    b.window.0,
                    b.window.1,
                    b.avg_ms,
                    b.min_ms,
                    b.max_ms,
                    1000.0 / b.avg_ms,
                    b.adapter
                );
            }
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    let cmd = match cli::parse(std::env::args().skip(1)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("krater: {e}\n\n{}", cli::USAGE);
            return ExitCode::from(2);
        }
    };
    match run(cmd) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("krater: {e}");
            ExitCode::FAILURE
        }
    }
}
