mod cli;

use cli::{Command, Scene};
use glam::IVec3;
use krater_engine::assets::{RenderAssets, assets_dir};
use krater_engine::camera::FlyCamera;
use krater_engine::config::RenderResolution;
use krater_engine::lighting::Lighting;
use krater_engine::map::Map;
use krater_engine::scene::Scene as SceneData;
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
            })
        }
        Scene::Map(path) => {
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
        } => {
            let mut data = load_scene(&scene)?;
            if let Some(c) = camera {
                data.camera = c;
            }
            let assets = RenderAssets::load(&assets_dir())?;
            app::run(data, assets, res, app::Options { dither, vsync }).map_err(|e| e.to_string())
        }
        Command::Shot {
            scene,
            camera,
            dither,
            out,
            bench,
            sim,
            craters,
        } => {
            let mut data = load_scene(&scene)?;
            if let Some(c) = camera {
                data.camera = c;
            }
            for (i, (center, radius)) in craters.iter().enumerate() {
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
            if let Some((idle, walk)) = sim {
                let p = data
                    .simulate(idle, walk)
                    .ok_or("--sim und --walk brauchen eine Szene mit Welt (Karte oder huegel)")?;
                camera.position = p.eye();
                println!(
                    "krater: Spieler nach {idle} s + {walk} s: Füße {:.2},{:.2},{:.2}, Boden {}, v {:.2} m/s",
                    p.position.x,
                    p.position.y,
                    p.position.z,
                    if p.on_ground { "ja" } else { "nein" },
                    p.velocity.length()
                );
            }
            let assets = RenderAssets::load(&assets_dir())?;
            if let Some(out) = out {
                let report = shot::render_png(&data, &assets, &camera, res, dither, &out).map_err(|e| e.to_string())?;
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
