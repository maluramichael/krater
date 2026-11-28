use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

const USAGE: &str = "texgen [--out <ordner>] [--seed <zahl>]
  --out    Zielordner (Standard: assets). Schreibt palette.png und textures/*.png.
  --seed   Grundseed (Standard: 1). Gleicher Seed ergibt bitgleiche Bilder.";

fn run() -> Result<(), String> {
    let mut out = PathBuf::from("assets");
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

    let dir = out.join("textures");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let save = |img: &image::RgbImage, path: PathBuf| img.save(&path).map_err(|e| format!("{}: {e}", path.display()));

    let start = Instant::now();
    let all = texgen::render_all(seed);
    let gen_time = start.elapsed();
    save(&texgen::palette_image(), out.join("palette.png"))?;
    for (name, img) in &all {
        let (seam, inner) = texgen::seam_stats(img);
        save(img, dir.join(format!("{name}.png")))?;
        println!("texgen: {name:14} Naht {seam:5.1}  innen {inner:5.1}");
    }
    save(&texgen::overview(&all), dir.join("_uebersicht.png"))?;
    println!(
        "texgen: {} Texturen in {:.1} ms nach {} (Seed {seed})",
        all.len(),
        gen_time.as_secs_f64() * 1000.0,
        out.display()
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("texgen: {e}");
            ExitCode::FAILURE
        }
    }
}
