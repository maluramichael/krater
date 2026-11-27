# krater

Ego-Shooter-Demo mit zerstörbarem Terrain im Retro-Look, eigene Engine in Rust (wgpu). Kein Nachbau eines bestehenden Spiels. Design: `docs/design.md`, Recherche: `docs/recherche-geomod.md`.

## Orte

- Mac: `~/development/projects/games/krater`
- beast (Windows, RTX 3090): `C:/development/projects/games/krater`, Git Bash, Pfade immer mit `/`
- Remote: `git@vault:maluramichael/krater.git`, Branch `master`, direkt auf `master` arbeiten und pushen
- Kanboard: Board krater, Karten mit Schlüssel `K-NN` im Titel

## Aufbau

- `crates/krater`: Binary (Start, CLI, `--shot`)
- `crates/krater-engine`: Engine-Bibliothek, Eckwerte in `config.rs` (Voxel 0,25 m, Chunk 32, intern 480x270)
- `tools/`: `gates.sh`, später `texgen` und `sfxgen` als Workspace-Binaries
- `maps/`, `assets/`: Karten (RON), erzeugte Texturen und Sounds
- `rust-version = "1.91"` (Stand beast), keine neueren Sprachfeatures nutzen

## Bauen und prüfen

```bash
cargo build --release
cargo run --release -- maps/steinbruch.ron            # spielen
cargo run --release -- --shot maps/steinbruch.ron --cam 0,4,0,0,0 --out shot.png   # headless Bild
tools/gates.sh                                        # alle Gates, muss vor jedem Commit grün sein
```

`tools/gates.sh` führt aus: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build --release`, `cargo deny check`.

## Regeln

- Jede nicht-triviale Logik bekommt einen Test (SDF, Meshing, Backen, Krater, Kollision).
- Sichtnachweis per `--shot`, Bilder nach `~/.claude/screenshots/krater/<K-NN>/`, nie löschen.
- Neue Crates erst auf crates.io prüfen (Name, Autor, Downloads, Typosquatting), dann `cargo deny check`.
- Keine Assets, Namen oder Level aus Red Faction oder anderen Spielen. Texturen und Sounds erzeugen wir selbst.
- Doku Deutsch mit echten Umlauten, Commit-Titel Englisch, keine Gedankenstriche (U+2014).
- Nur eigene Dateien per Pfad committen (`git add <pfade>`), nie `-A`, nie force-push.
