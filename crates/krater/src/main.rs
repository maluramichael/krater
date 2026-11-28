mod cli;

use cli::{Command, Scene};
use krater_engine::config::RenderResolution;
use krater_engine::testscene::{self, Mesh};
use std::process::ExitCode;

fn load_scene(scene: &Scene) -> Result<Mesh, String> {
    match scene {
        Scene::Test => Ok(testscene::build()),
        Scene::Map(path) => Err(format!(
            "{}: Karten laden kommt mit dem Levelformat, bis dahin nur `test`",
            path.display()
        )),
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
            let mesh = load_scene(&scene)?;
            krater_engine::app::run(mesh, camera, res).map_err(|e| e.to_string())
        }
        Command::Shot { scene, camera, out } => {
            let mesh = load_scene(&scene)?;
            let report = krater_engine::shot::render_png(&mesh, &camera, res, &out).map_err(|e| e.to_string())?;
            println!(
                "krater: {} geschrieben ({}x{}, {} Dreiecke, Rendern+Readback {:.1} ms, {}{})",
                out.display(),
                report.width,
                report.height,
                mesh.indices.len() / 3,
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
