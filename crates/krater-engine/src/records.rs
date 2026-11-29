//! Bestzeiten pro Karte (K-19): eine Textdatei mit einer Zeile `Kartenname<Tab>Sekunden` pro Karte.
//! Sie liegt in `KRATER_DATA`, sonst unter `%APPDATA%\krater` (Windows) oder `~/.local/share/krater`.
//! Kaputte Zeilen werden übersprungen, eine fehlende Datei heißt: noch keine Bestzeit.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const FILE: &str = "bestzeiten.txt";

/// Ordner für Spielerdaten, `None`, wenn keine der Variablen gesetzt ist.
pub fn data_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("KRATER_DATA") {
        return Some(PathBuf::from(d));
    }
    if let Some(d) = std::env::var_os("APPDATA") {
        return Some(PathBuf::from(d).join("krater"));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share/krater"))
}

/// Pfad der Bestzeiten-Datei.
pub fn default_path() -> Option<PathBuf> {
    data_dir().map(|d| d.join(FILE))
}

fn load(path: &Path) -> BTreeMap<String, f32> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    text.lines()
        .filter_map(|l| {
            let (name, secs) = l.rsplit_once('\t')?;
            let secs: f32 = secs.trim().parse().ok()?;
            (secs.is_finite() && secs > 0.0).then(|| (name.to_string(), secs))
        })
        .collect()
}

/// Bestzeit einer Karte.
pub fn best(path: &Path, map: &str) -> Option<f32> {
    load(path).get(map).copied()
}

/// Trägt `seconds` für `map` ein, wenn es schneller ist. Liefert die Bestzeit danach und ob sie neu ist.
pub fn submit(path: &Path, map: &str, seconds: f32) -> std::io::Result<(f32, bool)> {
    let mut all = load(path);
    if let Some(&old) = all.get(map)
        && old <= seconds
    {
        return Ok((old, false));
    }
    all.insert(map.to_string(), seconds);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text: String = all.iter().map(|(n, s)| format!("{n}\t{s:.2}\n")).collect();
    std::fs::write(path, text)?;
    Ok((seconds, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("krater-records-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join(FILE)
    }

    #[test]
    fn keeps_the_fastest_time_per_map() {
        let p = temp_file("fastest");
        assert_eq!(best(&p, "Steinbruch"), None);
        assert_eq!(submit(&p, "Steinbruch", 90.0).unwrap(), (90.0, true));
        assert_eq!(submit(&p, "Steinbruch", 120.0).unwrap(), (90.0, false));
        assert_eq!(submit(&p, "Steinbruch", 75.5).unwrap(), (75.5, true));
        assert_eq!(submit(&p, "Andere Karte", 200.0).unwrap(), (200.0, true));
        assert_eq!(best(&p, "Steinbruch"), Some(75.5));
        assert_eq!(best(&p, "Andere Karte"), Some(200.0));
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn broken_lines_are_skipped() {
        let p = temp_file("broken");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "Steinbruch\t61.25\nmüll\nX\tkeine Zahl\nY\t-3\n").unwrap();
        assert_eq!(best(&p, "Steinbruch"), Some(61.25));
        assert_eq!(best(&p, "X"), None);
        assert_eq!(best(&p, "Y"), None);
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }
}
