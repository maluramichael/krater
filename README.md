# krater

Ego-Shooter-Demo mit zerstörbarem Terrain im Retro-Look: herumlaufen, ballern, Krater und Tunnel ins Gelände sprengen. Eigene Engine in Rust auf wgpu.

Design: [docs/design.md](docs/design.md) · Recherche: [docs/recherche-geomod.md](docs/recherche-geomod.md)

## Spielen

```bash
cargo build --release
target/release/krater          # startet den Steinbruch (maps/steinbruch.ron)
target/release/krater --demo   # 30 s automatischer Lauf mit Messung, Screenshots nach demo/
```

| Taste | Wirkung |
|---|---|
| Linksklick | Maus fangen, danach feuern |
| Rechtsklick | alle Haftladungen zünden |
| 1 bis 4, Mausrad | Sturmgewehr, Raketenwerfer, Haftladung, Bohrer |
| W A S D | laufen |
| Leertaste | springen |
| C oder Strg | ducken |
| Shift | sprinten |
| F1 | Fly-Kamera (Debug) an und aus |
| F2 | Dithering an und aus |
| F3 | fps-Anzeige |
| F11 | Vollbild |
| E, Q | Krater mit 2 m oder 4 m an der Blickposition (Debug) |
| Esc | beenden |

Weitere Optionen (andere Karte, headless Bilder mit `--shot`, Benchmark): `krater --help`.
