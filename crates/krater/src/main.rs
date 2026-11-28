mod cli;

use cli::{Command, Scene};
use glam::IVec3;
use krater_engine::camera::FlyCamera;
use krater_engine::config::RenderResolution;
use krater_engine::map::Map;
use krater_engine::mesh::ChunkMeshes;
use krater_engine::{bake, meshing, terrain, testscene};
use std::process::ExitCode;
use std::time::Instant;

/// Baut die Meshes einer Szene und liefert die passende Startkamera.
fn load_scene(scene: &Scene) -> Result<(ChunkMeshes, FlyCamera), String> {
    match scene {
        Scene::Test => Ok((vec![(IVec3::ZERO, testscene::build())], FlyCamera::default())),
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
            Ok((meshes, terrain::start_camera()))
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
            Ok((meshes, map.start_camera()))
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
        Command::Play { scene, camera } => {
            let (meshes, start) = load_scene(&scene)?;
            krater_engine::app::run(meshes, camera.unwrap_or(start), res).map_err(|e| e.to_string())
        }
        Command::Shot { scene, camera, out } => {
            let (meshes, start) = load_scene(&scene)?;
            let camera = camera.unwrap_or(start);
            let report = krater_engine::shot::render_png(&meshes, &camera, res, &out).map_err(|e| e.to_string())?;
            let triangles: usize = meshes.iter().map(|(_, m)| m.triangle_count()).sum();
            println!(
                "krater: {} geschrieben ({}x{}, {} Dreiecke in {} Meshes, Rendern+Readback {:.1} ms, {}{})",
                out.display(),
                report.width,
                report.height,
                triangles,
                meshes.len(),
                report.render_time.as_secs_f64() * 1000.0,
                report.adapter,
                if report.fallback { ", Fallback" } else { "" }
            );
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
