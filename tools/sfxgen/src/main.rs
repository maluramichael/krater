use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "sfxgen [--out <ordner>] [--seed <zahl>]
  --out    Zielordner (Standard: assets/sounds). Schreibt alle Sounds als WAV (44,1 kHz, 16 Bit, mono).
  --seed   Grundseed (Standard: 1). Gleicher Seed ergibt bitgleiche Dateien.";

fn run() -> Result<(), String> {
    let mut out = PathBuf::from("assets/sounds");
    let mut seed = 1u32;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--out" => out = PathBuf::from(args.next().ok_or("--out braucht einen Ordner")?),
            "--seed" => {
                let v = args.next().ok_or("--seed braucht eine Zahl")?;
                seed = v.parse().map_err(|_| format!("--seed: '{v}' ist keine Zahl"))?;
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => return Err(format!("unbekanntes Argument {other}\n\n{USAGE}")),
        }
    }
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    for (name, samples) in sfxgen::render_all(seed) {
        let path = out.join(format!("{name}.wav"));
        std::fs::write(&path, sfxgen::wav_bytes(&samples)).map_err(|e| format!("{}: {e}", path.display()))?;
        let peak = samples.iter().fold(0.0f32, |a, s| a.max(s.abs()));
        println!(
            "sfxgen: {name:16} {:5.2} s  Spitze {peak:.2}",
            samples.len() as f32 / sfxgen::RATE as f32
        );
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("sfxgen: {e}");
            ExitCode::FAILURE
        }
    }
}
