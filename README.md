# krater

<!-- links:start -->
[![Support me on Ko-fi](https://malura.de/assets/badge/kofi.svg)](https://malura.de/go/kofi?ref=krater)
[![Check out my page](https://malura.de/assets/badge/malura.svg)](https://malura.de/go/site?ref=krater)
[![Join the Discord](https://malura.de/assets/badge/discord.svg)](https://malura.de/go/discord?ref=krater)
<!-- links:end -->

**A small retro first-person shooter demo where every explosion leaves a hole in the world.**

Rockets blow craters into the rock, sticky charges open tunnels, the drill eats through walls. Whatever loses its support breaks off and tumbles down as debris. There are no enemies, no story and no menus. You get a quarry, four targets and a clock: bring down the chimney, the water tower, the conveyor bridge and the bunker as fast as you can. Blow out a support and the whole structure comes down. Red barrels go up in chain reactions, ammo crates refill your weapons. The engine is written from scratch in Rust on top of wgpu.

[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)

![The quarry](docs/img/quarry.png)

## How it works

- **Voxel distance field.** The world is made of 25 cm voxels in 32³ chunks. Each voxel stores the distance to the nearest surface, and Surface Nets turn that into a mesh. A crater only remeshes the chunks it touches.
- **Collapse.** After every hit a flood fill looks for pieces that are no longer attached to anything. Each one becomes its own rigid body in [rapier](https://rapier.rs), tips over, rolls and comes to rest.
- **Retro look.** The scene renders at 480 x 270 with unfiltered 64x64 textures, a fixed 64-color palette and optional Bayer dithering, then scales up to the window.
- **Generated assets.** Textures come from `tools/texgen`, sounds from `tools/sfxgen` (noise, filters, envelopes). Sounds play back positionally through kira.
- **Maps as brush lists.** A map in `maps/*.ron` starts as solid rock. Air brushes carve rooms out, solid brushes add material back, in order.

![Sticky charges going off](docs/img/crater.png)

## Build and run

Needs Rust 1.91 or newer. Developed and measured on Windows with an RTX 3090, where it runs at around 1700 fps.

```bash
cargo build --release
target/release/krater          # starts the quarry map (maps/steinbruch.ron)
target/release/krater --demo   # 30 s scripted run with frame time stats, screenshots go to demo/
```

A second map, a mine with a headframe, an ore silo, a radio mast and an explosives depot: `target/release/krater maps/bergwerk.ron`.

More options (other maps, headless screenshots with `--shot`, a benchmark): `krater --help`.

Bugs, questions, ideas: come to the [Discord](https://malura.de/go/discord?ref=krater).


## Controls

| Key | Action |
|---|---|
| Left click | Capture the mouse, then fire |
| Right click | Detonate all sticky charges |
| 1 to 4, mouse wheel | Assault rifle, rocket launcher, sticky charge, drill |
| W A S D | Move |
| Space | Jump |
| C or Ctrl | Crouch |
| Shift | Sprint |
| R | Restart the map (best time is kept) |
| F1 | Fly camera (debug) |
| F2 | Toggle dithering |
| F3 | Show fps |
| F11 | Fullscreen |
| E, Q | Carve a 2 m or 4 m crater where you look (debug) |
| Esc | Quit |

## Docs

The design notes in [docs/design.md](docs/design.md) and the research on destructible terrain in [docs/recherche-geomod.md](docs/recherche-geomod.md) are in German.

## License

MIT, see [LICENSE](LICENSE).
