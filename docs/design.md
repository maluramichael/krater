# Design: krater

Eine Ego-Shooter-Demo mit zerstörbarem Terrain im Retro-Look. Man läuft herum, ballert und sprengt Krater und Tunnel ins Gelände. Gegner, Story und Menüs gibt es nicht. Recherche zum Vorbild: [recherche-geomod.md](recherche-geomod.md).

## Ziele

- Jede Explosion verändert die Welt dauerhaft: Krater, Tunnel, abgesprengte Brocken, die herunterfallen.
- Retro-Look: niedrige Renderauflösung, pixelige 64x64-Texturen mit Nearest-Filter, feste Palette, Nebel.
- Läuft flüssig auf beast (RTX 3090, Windows) und baut auch auf dem Mac.
- Eigene Engine in Rust, keine fertige Game-Engine.

## Nicht-Ziele

- Gegner, KI, Story, Multiplayer, Menüs, Speichern.
- Moderne Grafik (PBR, Schatten-Maps, Lightmaps).
- Vorgebrochene Gebäude im Stil von Geo-Mod 2.0: erst nach der Demo, siehe Backlog.

## Technik

| Teil | Wahl |
|---|---|
| Sprache | Rust (stable), ein Cargo-Workspace |
| Fenster, Input | `winit` |
| Rendering | `wgpu`, Shader in WGSL |
| Mathe | `glam` |
| Physik der Trümmer | `rapier3d` |
| Audio | `kira` |
| Parallelität | `rayon` |
| Levelformat | `ron` plus `serde` |
| Bilder | `image` (PNG lesen und schreiben) |

Jede neue Abhängigkeit vor dem Hinzufügen auf crates.io prüfen (Name, Autor, Downloads, Typosquatting), danach `cargo deny check`.

## Welt

- **SDF in Chunks.** Voxelgröße 0,25 m, Chunk 32x32x32 Voxel (8 m Kante). Pro Voxel ein Abstandswert (i8, quantisiert) und ein Material (u8). Chunks, die komplett Luft oder komplett massiv sind, speichern nur einen Wert.
- **Meshing:** Surface Nets pro Chunk, flache Normalen pro Dreieck für den kantigen Look. Remesh nur betroffener Chunks, parallel mit rayon, mit Zeitbudget pro Frame.
- **Materialien:** Fels, Geröll, Erde, Beton, Metall, Grundgestein. Jedes Material hat Härte (Kratergröße wird skaliert) und ein Flag `fest` (unzerstörbar, entspricht den Detail-Brushes von RF). Grundgestein am Kartenboden ist `fest` und begrenzt die Grabtiefe.
- **Krater:** Grundform (Kugel oder abgeflachte Kugel) plus Rauschen, bei jedem Treffer zufällig rotiert. Abzug per `max(welt, -krater)`, `fest`-Voxel bleiben unberührt.
- **Umsetzung Krater (K-07), Modul `crater`:** `world.carve(mitte, radius, seed)` schneidet ein abgeflachtes Ellipsoid (Tiefe 0,65 mal Radius) mit 3D-Rauschen (18 Prozent vom Radius) ein, gedreht aus dem Seed (Gier frei, Neigung bis 30 Grad). Das nächste massive, nicht feste Voxel am Einschlag bestimmt die Härte: Erde 1,4, Geröll 1,25, Fels 1,0, Beton 0,7, Rost 0,55, Metall 0,4. Feste Voxel werden übersprungen, so begrenzt das Grundgestein die Tiefe. Fels bis 0,35 m außerhalb der Kraterform wird zum Material Krater-Innenseite (eigene Textur). Bearbeitet wird pro Chunk parallel. Neu gemesht werden die Chunks, die samt 1,75 m Reichweite (AO und Zellrand) Änderungen mit Vorzeichenwechsel oder Abstand unter 1 m berühren. Die Remesh-Warteschlange arbeitet parallel in Paketen mit 4 ms Budget pro Frame, die Paketgröße passt sich an. Für die AO liest jeder Chunk einmal ein lokales Abstandsfeld (51³) statt über die HashMap. Messwerte auf beast: 2-m-Krater etwa 5 ms vom Treffer bis zum Mesh in einem Frame, 4-m-Krater 12 bis 23 ms über 3 bis 6 Frames, kein Frame über 4,8 ms.
- **Abgetrennte Inseln:** Nach einem Krater Flood-Fill über die betroffene Region. Teile ohne Verbindung zum Grundgestein werden aus dem SDF genommen, gemesht und als Rapier-Körper (konvexe Hülle) zu Trümmern.
- **Aufprall (K-20):** Jeder Trümmerkörper merkt sich seine jüngste Spitzengeschwindigkeit, die mit 8 m/s² abfällt (der Kontakt in rapier bremst über mehrere Ticks, nicht in einem). Liegt die Geschwindigkeit mehr als 4 m/s darunter und hat der Körper mindestens 0,5 m Hüllradius, meldet er einen Aufprall mit Stärke Hüllradius mal Verlust, danach 0,5 s Sperre gegen Hüpfer. Das Spiel macht daraus eine flache Staubwolke (`Particles::dust`, 6 bis 40 Partikel nach Größe), den Sound `aufprall` (Sinus 55 auf 28 Hz plus nachrieselndes Geröll, Reichweite 80 m) und Wackeln nach Stärke und Abstand.
- **Umsetzung Einsturz (K-09), Modul `debris`:** Nach jedem Abtrag startet eine Tiefensuche (6er-Nachbarschaft) von jedem massiven Voxel im Abtragsquader plus einem Voxel Rand. Eine Komponente gilt als verbunden, sobald sie ein `fest`-Voxel (Grundgestein, Detail-Brushes), ein schon verbundenes Voxel oder den Rand des Suchbereichs (Abtrag plus 6 m) erreicht oder mehr als 60 000 Voxel hat. Voxel mit Abstand genau 0 zählen als Berührung, sonst trennt eine Lage Nullvoxel einen Pfeiler vom Boden, wenn beide Flächen auf dem Raster liegen. Inseln verlassen das SDF (Abstand gespiegelt, Material Luft), Inseln unter 8 Voxeln werden nur zu Brocken. Größere bekommen ein eigenes Mesh (Inselvoxel plus Luftrand, gemesht wie Chunks) und einen dynamischen rapier3d-Körper mit konvexer Hülle (seit K-25 aus den Stützpunkten in 96 Richtungen statt aus allen Ecken: beim Wasserturm 0,7 statt 2,4 ms), CCD an, Schwerkraft 20 m/s² wie beim Spieler. Das Terrain kollidiert als Dreiecksnetz pro Chunk, gebaut aus dem Chunk-Mesh für Chunks um wache Körper (seit K-25 parallel mit rayon: nach dem Wasserturm-Einsturz 2 statt 5 bis 8 ms pro Tick) und verworfen, sobald ein Abtrag den Chunk ändert. Ruht ein Körper 2 s, schrumpft er in 1 s weg. Höchstens 64 Körper, darüber schrumpfen die ältesten zuerst. Jede Explosion ab 1 m Radius wirft Brocken in Materialfarbe aus dem Krater heraus, die vom SDF abprallen. Flood-Fill auf beast: 1 bis 1,3 ms (2 000 bis 8 000 untersuchte Voxel) für Säule und Brücke im Test und in der Testkarte.

## Levelformat

`maps/<name>.ron`: geordnete Brush-Liste wie im RF-Editor. Die Welt beginnt massiv (Grundmaterial der Karte), dann wird jeder Brush der Reihe nach verrechnet.

- Brush: `op` (Air oder Solid), `form` (Box, Zylinder, Kugel, Keil, Kegel), Transform, Material, `fest`.
- Dazu Entities: Spawnpunkt, Lichter (Punkt mit Farbe und Radius), Munitionskisten.
- Laden heißt backen: Brush-Liste rein, SDF-Chunks raus. Das Backen ist deterministisch und getestet.

Umsetzung (K-03), Beispiel `maps/test.ron`:

- `Map(name, size, base_material, bedrock, brushes, entities)`. Die Welt reicht von (0, 0, 0) bis `size` Meter, aufgerundet auf ganze Chunks.
- `Brush(op: Air|Solid, form, pos, rot, material, fest)`. Formen: `Box(size)`, `Zylinder(radius, height)`, `Kugel(radius)`, `Keil(size)` (Rampe, steigt nach +Z), `Kegel(radius, height)` (Spitze oben). Alle um `pos` zentriert, `rot` ist Gier, Nick, Roll in Grad. `rot`, `material` (Standard `Fels`) und `fest` (Standard `false`) dürfen fehlen.
- Materialnamen: `Fels`, `Geroell`, `Erde`, `Beton`, `Metall`, `Grundgestein`, `Rost`. Die Krater-Innenseite entsteht nur durch Sprengen.
- Entities: `Spawn(pos, yaw, pitch)` (Füße, Kamera auf 1,6 m Augenhöhe, `pitch` optional), `Licht(pos, color, radius)`, `Munitionskiste(pos)`, `Fass(pos)` (K-16), `Ziel(name, min, max, anteil)` (K-18). Die Kiste ist seit K-21 ein Modell, `pos` ist die Mitte ihrer Unterseite.
- Luft-Brushes, die aneinandergrenzen, müssen sich überlappen. Stoßen zwei Luft-Formen nur mit den Flächen aneinander (Himmel über einem Abbau, Stollen an einer Wand), ergibt `max(-a, -b)` dort Abstand 0, obwohl beide Seiten Luft sind: Es gibt kein Mesh, aber der Spieler steht auf einer unsichtbaren Fläche. Im Steinbruch ragt deshalb jede Terrasse 1 m in die darüber, ein Test prüft die Stellen.
- Backen pro Voxel: Start bei Abstand minus unendlich mit Grundmaterial, Air `max(d, -form)`, Solid `min(d, form)` und Material innerhalb der Form, zuletzt Grundgestein mit `fest` unter `bedrock`. `fest` steht als Bit 7 im Material-Byte. Chunks werden parallel (rayon) gebacken, Brushes außerhalb von Chunk plus Band übersprungen.

## Renderer

- Internes Ziel 480x270 (einstellbar), Nearest-Upscale aufs Fenster.
- Texturen 64x64 als Texture-Array, Triplanar-Projektion nach Flächennormale (ausgeschnittenes Terrain hat keine UVs), eine Kachel auf 2 m, Nearest-Filter.
- Feste Palette (64 Farben), Quantisierung im Post-Pass, optional Dithering.
- Licht: Vertex-Licht aus wenigen Punktlichtern plus Umgebungslicht, Ambient Occlusion aus dem SDF. Linearer Nebel.
- **Headless-Modus:** `krater --shot <map> --cam x,y,z,yaw,pitch --out bild.png` rendert offscreen ins Low-Res-Ziel und schreibt ein PNG. Das ist der Sichtnachweis für jede Karte, auch aus Sessions ohne Fenster.

Umsetzung (K-05):

- Drei Pässe: Szene in ein lineares `Rgba16Float`-Ziel, Post-Pass mit Palette in ein `Rgba8Unorm`-Ziel (enthält exakt die sRGB-Bytes der Palette, so landen sie unverändert im PNG), Blit aufs Fenster. Das Fenster bevorzugt ein Surface-Format ohne sRGB, sonst rechnet der Blit zurück.
- Texturen: `texture_2d_array` aus `assets/textures` in der Reihenfolge von `material::TEXTURE_LAYERS`, Material-ID `m` nutzt Layer `m - 1`. Projektion nach der dominanten Achse der Flächennormale (Box-Mapping), eine Kachel auf 2 m, Nearest, keine Mipmaps.
- Licht pro Eckpunkt im Vertex-Shader: Umgebung mal AO, optional Sonne, bis zu 16 Punktlichter mit weichem Abfall `(1 - (d/r)²)²`. AO wird beim Meshen pro Zellen-Eckpunkt aus dem SDF berechnet (fünf Schritte entlang des Gradienten), deshalb ist sie über Chunkgrenzen stetig.
- Post-Pass: linear nach sRGB, optional Bayer-4x4-Dithering (Streuung 20 Stufen), dann die nächste der 64 Palettenfarben mit derselben Gewichtung wie in `tools/texgen`.
- Schalter: `--dither` (im Fenster F2), `--no-vsync` im Fenster, `--shot <szene> --bench N` misst die Frame-Zeit offscreen mit Blit auf 1920x1080.
- Karten setzen Licht und Nebel über `ambient`, `sun: Some(Sun(dir, color))` und `fog: Fog(color, start, end)`. Ohne Angabe: dunkles Umgebungslicht, keine Sonne, dunkler Nebel. Die Testszenen `huegel` und `test` nutzen ein Außenlicht mit Sonne.

## Module

Stand K-21. Die Engine liegt in `crates/krater-engine`, das Binary `crates/krater` parst nur die Kommandozeile und ruft die Engine auf.

| Modul | Inhalt |
|---|---|
| `config` | Eckwerte: Voxelgröße, Chunkgröße, interne Auflösung |
| `camera` | Fly-Kamera (Position, Gier, Nickwinkel in Grad), View- und Projektionsmatrix, Parser für `--cam` |
| `mesh` | Mesh-Typen: Eckpunkt mit flacher Normale, Farbe und Material-ID, Indexliste, `ChunkMeshes` (ein Mesh pro Chunk) |
| `material` | Material-Byte: ID in Bit 0 bis 6, `fest` in Bit 7, Grundfarben bis es Texturen gibt |
| `chunk` | SDF-Chunk 32³: Abstand `i8` (16 Einheiten pro Voxel, Band ±2 m, negativ = massiv), Material `u8`, einheitliche Chunks als ein Wert |
| `world` | Chunks in einer HashMap, Zugriff über Voxelkoordinaten, Füllen aus einer SDF, Nachbarschaft 34³ fürs Meshen |
| `meshing` | Surface Nets pro Chunk, flache Normalen pro Dreieck, Material pro Eckpunkt, nahtlos über Chunkgrenzen |
| `brush` | Brush-Formen als SDF (Box, Zylinder, Kugel, Keil, Kegel), Lage, Drehung, Hüllbox |
| `map` | Kartenformat (RON, serde), Laden, Prüfen, Startkamera aus dem Spawnpunkt |
| `bake` | Brush-Liste in SDF-Chunks backen, parallel pro Chunk |
| `player` | Spieler-Kapsel: Laufen, Sprinten, Springen, Ducken, Stufen, Rutschen, Kollision gegen das SDF, fester 60-Hz-Takt |
| `crater` | Krater ins SDF schneiden, Sichtstrahl (Sphere Tracing), Remesh-Warteschlange mit Zeitbudget |
| `font` | Bitmap-Font 5x7 fürs HUD |
| `weapons` | Vier Waffen mit Munition, Projektilen, Splash, Funken, Viewmodels und HUD |
| `game` | Spielzustand pro Tick: Welt, Spieler, Waffen, Trümmer, Remesh |
| `debris` | Flood-Fill nach Inseln, Trümmerkörper mit rapier3d, Brocken |
| `particles` | Billboard-Partikel: Explosion, Rauch, Staub, Funken |
| `props` | Spielobjekte aus den Entities: Munitionskisten mit Pickup und Respawn, Sprengfässer mit Kettenreaktion |
| `objectives` | Abrissziele: Voxel im Quader zählen, Schwelle, Zeit und Anzeige im HUD |
| `records` | Bestzeiten pro Karte als Textdatei im Nutzerordner |
| `audio` | Sound-Ereignisse und räumliche Wiedergabe mit kira |
| `demo` | Skript für den 30-s-Demo-Lauf und seine Messung |
| `noise` | 2D-Wertrauschen mit Oktaven, deterministisch |
| `terrain` | Testwelt `huegel`: 96 x 32 x 96 m, Hügel aus Rauschen, Erde, Fels, Grundgestein |
| `testscene` | Testszene `test`: Schachbrettboden plus Würfelgitter |
| `gpu` | Instanz, Adapter, Device. Texturgröße vom Adapter (`downlevel_defaults` erlaubt nur 2048, ein breites Fenster brach damit ab), Surface höchstens so groß. Ohne Adapter zweiter Versuch mit `force_fallback_adapter`, `KRATER_FORCE_FALLBACK=1` erzwingt ihn |
| `assets` | Palette und Texturen aus `assets/` laden (`KRATER_ASSETS` überschreibt den Ordner) |
| `lighting` | Umgebungslicht, Sonne, Punktlichter, Nebel einer Szene |
| `scene` | Darstellbare Szene: Meshes, Licht, Startkamera |
| `render` | Szenen-Pass (Triplanar, Vertex-Licht, AO, Nebel), Post-Pass (Palette, Dithering), Blit mit Nearest-Filter und ganzzahliger Skalierung, ein GPU-Puffer pro Chunk-Mesh |
| `shot` | Headless: offscreen rendern, zurücklesen, PNG schreiben, Frame-Zeit messen |
| `app` | winit-Fenster, Surface, Eingabe, Fly-Steuerung |
| `tools/texgen` | Texturgenerator (eigenes Binary): Palette, periodisches Rauschen, Texturen, Übersicht, Nahtprüfung |
| `crates/krater/src/cli.rs` | Kommandozeile: Spielen oder `--shot` mit Karte oder Szene, `--cam`, `--out` |

Steuerung im Fenster: Linksklick fängt die Maus, danach feuert links und rechts zündet Haftladungen, 1 bis 4 oder Mausrad wählen die Waffe, WASD laufen, Leertaste springen, C oder Strg ducken, Shift sprinten, F1 Fly-Kamera (dann Leertaste hoch, C runter, Shift schneller), F2 Dithering, R Neustart der Karte, E Krater mit 2 m und Q mit 4 m an der Blickposition, Escape gibt die Maus frei, zweites Escape beendet. Der Fenstertitel zeigt fps, Frame-Zeit und die aktuelle Kamera im `--cam`-Format.

Fenster und `--shot` nehmen eine Karte (`maps/test.ron`) oder eine der Szenen `huegel` (Standard) und `test`.

**Nahtlose Chunks:** Jede Voxelkante gehört dem Chunk ihres Startvoxels. Die Zellen am unteren Rand (Voxel -1) liest der Mesher aus den Nachbarn und rechnet sie dort bitgleich, deshalb passen die Ränder ohne Nachbearbeitung. Kanten am Weltrand gehören ungespeicherten Luft-Chunks, `mesh_world` mesht diese mit. Getestet über einen Kanten-Manifold-Check (jede gerichtete Kante genau einmal mit Gegenkante, Euler-Charakteristik 2) an einer Kugel über acht Chunks.

## Spieler und Waffen

- Ego-Steuerung: Laufen, Springen, Ducken, Maus-Look. Kollision als Kapsel gegen das SDF.

  Umsetzung (K-06), Modul `player`:

  - Kapsel 1,8 m hoch (geduckt 1,1 m), Radius 0,35 m, Augenhöhe 1,6 m (geduckt 0,95 m). Gehen 5 m/s, Sprinten 8 m/s, geduckt 2,5 m/s, Schwerkraft 20 m/s², Sprung 6,5 m/s (gut 1 m hoch).
  - Kollision: Die Kapsel ist eine Reihe von Kugeln. Steckt eine im Fels (trilinearer Abstand minus Radius negativ), wird sie herausgeschoben und die Geschwindigkeit gegen die Fläche abgeschnitten. Begehbarer Boden (Normale steiler als 45 Grad nach oben) schiebt senkrecht, damit man auf Hängen nicht wegdriftet. Wände und steile Hänge schieben nur waagerecht, weil das Voxelfeld in Ecken Boden und Wand mischt und sonst Wände hochschieben würde. Decken schieben entlang der Normale. Auf steilen Hängen fehlt der Boden, die Schwerkraft zieht den Spieler hinunter.
  - Substeps von höchstens 0,15 m (deutlich unter dem Radius), deshalb kein Durchtunneln bei 20 m/s.
  - Stufen bis 0,4 m nach Quake-Art: angehoben bewegen und wieder absetzen, genommen wird der Zug mit mehr Fortschritt in Laufrichtung. Ist der normale Zug blockiert, reicht der angehobene Versuch mindestens 0,15 m weit, sonst rutscht die runde Unterseite von der Kante. Bergab bleibt der Spieler bis 0,4 m am Boden.
  - Fester Takt 60 Hz (`FixedStep`), die Kamera interpoliert zwischen den letzten zwei Ticks.
  - Bekannte Grenze: An Wänden schwebt die Kapsel wenige Zentimeter, weil das trilinear interpolierte Feld in Raumecken unter dem echten Abstand liegt.
  - Im Fenster startet man gehend am Spawnpunkt, F1 schaltet auf die Fly-Kamera und zurück. `--shot <szene> --sim S --walk S` simuliert den Spieler headless und rendert aus seinen Augen.
- Waffen:
  - Sturmgewehr: Hitscan, Funken, kleine Kerben im Terrain.
  - Raketenwerfer: Projektil, Krater etwa 2 m Radius, Splash, Rückstoß auf den Spieler.
  - Haftladung: werfen, klebt, Fernzündung, Krater etwa 4 m.
  - Bohrer: gräbt im Dauerbetrieb einen Tunnel vor dem Spieler.
- Effekte: Partikel, Staub, Kamera-Wackeln, Lichtblitz, Sound.

  Umsetzung (K-08), Module `weapons`, `game`, `font`:

  - Wahl mit 1 bis 4 oder Mausrad, linke Maustaste feuert, rechte zündet alle Haftladungen. Munition zum Start: Sturmgewehr 150, Raketen 12, Haftladungen 8, Bohrer 200.
  - Sturmgewehr: 10 Schuss pro Sekunde, Hitscan per Sphere Tracing mit 1,5 Grad Streuung, runde Kerbe mit 0,3 m Radius, Funken.
  - Raketenwerfer: Projektil mit 25 m/s in Substeps von 0,1 m, Aufschlag 0,12 m vor der Oberfläche, Krater 2 m, Splash bis 5,5 m mit bis zu 12 m/s Rückstoß (Rocket-Jump geht), Blitzlicht.
  - Haftladung: Wurf mit 12 m/s plus 2,5 m/s nach oben, Schwerkraft 20 m/s², klebt beim ersten Kontakt, höchstens 10 gleichzeitig, Zünden ergibt je einen 4-m-Krater. Seit K-25 gehen die Ladungen beim Fernzünden in Wurfreihenfolge im Abstand von 0,06 s hoch, die erste sofort, so verteilen sich die Krater auf mehrere Ticks.
  - Bohrer: alle 0,05 s eine runde Kugel mit 0,6 m Radius 0,25 m hinter dem Treffpunkt (Reichweite 2,2 m), also ein Tunnel mit 1,2 m Durchmesser.
  - Darstellung: Viewmodels aus gedrehten Boxen in einem eigenen Pass mit frischer Tiefe, Projektile und Funken als dynamisches Mesh, Explosionsblitze als zusätzliche Punktlichter. Das HUD (Fadenkreuz, Waffe, Munition, eigener 5x7-Bitmap-Font) blendet der Post-Pass nach der Palette ein, die Farben kommen aus der Palette.
  - `game::Game` bündelt Welt, Spieler, Waffen und Remesh-Warteschlange für Fenster und `--shot`. Headless: `--shot <karte> --waffe N --feuer S --warten S --zuenden`.

  Umsetzung Effekte und Ton (K-10), Module `particles`, `audio`, `tools/sfxgen`:

  - Partikel sind Billboards zur Kamera im dynamischen Mesh. Ohne Alpha-Blending: Die Deckung steckt im AO-Feld des Eckpunkts, der Shader stanzt per Bayer-Raster 4x4 aus (Material 100 leuchtend und unbeleuchtet, 101 beleuchtet für Rauch und Staub). Leuchtfarben bleiben unter 1, sonst landen sie in der Palette auf Weiß.
  - Explosion ab 1 m Radius: Blitz (0,12 s), Feuerball (12 Partikel pro Meter Radius, steigt auf, bremst), Rauch (bis 3 s, wächst, wird durchsichtig), Staub mit Schwerkraft, alles aus dem Loch heraus (Gradient des SDF am Einschlag). Dazu bleibt das Punktlicht aus K-08. Treffer von Gewehr und Bohrer geben Funken und eine kleine Staubwolke. Höchstens 4 000 Partikel.
  - Mündungsfeuer: achtzackiger Stern an der Laufspitze im Viewmodel-Pass (0,05 s Gewehr, 0,08 s Rakete) plus kurzes Punktlicht.
  - Kamera-Wackeln: Trauma 0 bis 1, Explosionen addieren Radius mal 0,3 abnehmend bis zum zehnfachen Radius, klingt mit 1,2 pro Sekunde ab. Gier und Neigung zittern mit Trauma² mal 3 Grad.
  - Ton: `Game` sammelt Sound-Ereignisse (Schuss, Rakete, Explosion groß ab 2,5 m Radius, sonst klein, Schritt alle 1,9 m auf dem Boden, Klicken bei Waffenwechsel, Wurf und leerem Magazin). Das Fenster spielt sie mit kira 0.12 je auf einer eigenen räumlichen Spur ab (Abstand 2 m voll, Reichweite 15 bis 120 m je Sound), die Ohren sitzen an der Kamera. Der Bohrer läuft als Schleife, solange gebohrt wird. Ohne Audiogerät bleibt das Spiel stumm.

  Umsetzung Munitionskisten (K-15), Modul `props`:

  - Die Kiste ist ein Rost-Brush im SDF, die Entity `Munitionskiste(pos)` markiert ihre Unterkante. `Scene::new_game` gibt die Entities der Karte über `Game::with_entities` ans Spiel weiter.
  - Wer waagerecht höchstens 1,4 m von der Kistenmitte steht (Höhe zwischen Füßen minus 0,8 m und Kopf), bekommt die Munition aller Waffen bis zum Startwert aufgefüllt. Ist schon alles voll, bleibt die Kiste voll. Danach ist sie 30 s leer.
  - Über einer vollen Kiste schweben drei leuchtende Patronen (Material 100 wie die Partikel), drehen sich und wippen. Beim Aufsammeln: Sound `aufnehmen` (Klacken plus zwei Rechtecktöne im Quintabstand) und 2 s die Meldung MUNITION AUFGEFÜLLT im HUD.
  - Der Pickup hängt an der Stelle, nicht am Brush: Auch eine weggesprengte Kiste füllt noch auf.
  - Seit K-21 sind die Kisten keine Rost-Brushes mehr (Surface Nets machten aus 1 x 0,7 x 0,7 m einen Klumpen), sondern Modelle im dynamischen Mesh: 1 x 0,6 x 0,7 m mit Textur `metallplatten`, zwei Bänder mit `rost` (Material-ID im Eckpunkt, der Shader nimmt dann die Textur statt der Farbe). Leere Kisten haben den Deckel 110 Grad nach hinten aufgeklappt und ein dunkles Inneres. Kisten fallen wie Fässer, wenn ihr Boden fehlt (gemeinsame Funktion `settle`), und schieben den Spieler als Kreis mit 0,45 m Radius weg. Unzerstörbar.

  Umsetzung Sprengfässer (K-16), Modul `props`:

  - Entity `Fass(pos)` (Mitte der Unterseite). Fässer liegen nicht im SDF, sondern sind eigene Objekte: Zylinder mit 0,35 m Radius und 1 m Höhe, gezeichnet als Achteck aus zwei gedrehten Boxen, rot mit ockerfarbenem Band. Gezündet flackern sie hell.
  - Zünden: drei Gewehrtreffer (Zünder 0,05 s) oder eine Explosion ab 1 m Kraterradius im Abstand bis Radius plus 1,5 m. Der Zünder ist dann 0,3 s plus 0,08 s pro Meter Abstand (bis K-22: 0,12 s plus 0,05 s), ein schon laufender kürzerer bleibt. Explosion wie eine Haftladung: 2,5-m-Krater, Splash mit 14 m/s Rückstoß, Blitz, großer Knall. So läuft eine Kette zeitversetzt durch eine Gruppe, und höchstens ein Fass geht im selben Tick hoch (der Rest in den nächsten, seit K-25 eins statt zwei), damit kein Frame alle Krater auf einmal schneiden muss.
  - Gewehrkugeln und Raketen bleiben an einer Kugel mit 0,5 m Radius um die Fassmitte hängen (`Weapons::blockers`, vom Spiel vor jedem Tick gesetzt). Kugeln kerben dann nichts dahinter, Raketen explodieren am Fass. Haftladungen und Bohrer gehen durch.
  - Fehlt Boden unter dem Fass (trilinearer Abstand an der Unterseite über 0,08 m), fällt es mit 20 m/s² in Schritten von höchstens 0,1 m, bis es aufsetzt. Unter der Karte verschwindet es.
  - Fliegende Fässer (K-22): Eine Explosion schleudert jedes Fass, das sie zündet, schräg nach oben vom Knall weg (14 m/s direkt daneben, bis 30 Prozent davon am Rand der Reichweite, Richtung waagerecht weg plus 1,2 nach oben). Der Zünder ist dafür länger: 0,3 s plus 0,08 s pro Meter. So fliegen Fässer im Bogen und gehen in der Luft oder beim Landen hoch. Geflogen wird ohne rapier mit derselben Funktion `settle` wie beim Fallen: Schwerkraft, Schritte von höchstens 0,1 m, Halt, sobald die Unterseite oder eine Kugel mit dem Fassradius das Terrain berührt. Im Bergwerk reicht deshalb eine Rakete durch die Tür für das Sprengstofflager.
  - Der Spieler wird waagerecht aus Fässern geschoben. Draufstellen geht nicht.
  - Im Steinbruch stehen zwölf Fässer in fünf Gruppen: in Sichtweite des Spawns auf Terrasse 1, am Nordrand von Terrasse 2, an der Nordwand des Bunkers, unter der westlichen Trägerstütze und im Stollen Ost. Dazu je zwei am Fuß des Schornsteins und unter dem Wasserturm (K-17).

  Umsetzung Einsturzbauten (K-17), nur Karte:

  - Freistehende Bauten aus normalen, nicht festen Brushes. Fällt ihre Stütze weg, findet der Flood-Fill aus K-09 den Rest als Insel ohne Verbindung, und er fällt als ein Trümmerkörper mit konvexer Hülle. Keine vorgebrochenen Teile, das bleibt K-13.
  - Grenze: Eine Insel muss ganz im Suchbereich liegen (Abtrag plus 6 m), sonst gilt sie als verbunden. Deshalb ist kein Bau höher oder länger als etwa 8 m ab der Stelle, an der er abreißt, und keiner berührt `fest`-Material.
  - Schornstein auf Terrasse 1 bei (62, 16, 27), vom Spawn aus zu sehen: Betonzylinder 0,8 m Radius und 7 m hoch mit Kragen und Rostkappe, zwei Fässer am Fuß. Ein Krater am Fuß reißt 910 Voxel ab, der Schornstein kippt und bleibt schräg liegen.
  - Wasserturm auf der Sohle bei (62, 8, 62,6): vier Betonbeine (4,6 m), Plattform, Rosttank (Radius 1,9 m) mit Kegeldach, zwei Fässer darunter. Ein 2,5-m-Krater zwischen den Beinen trennt alle vier, 2 540 Voxel stürzen um.
  - Förderbrücke auf der Sohle bei (51, 8, 46): 7,4 m Rostband mit Seitenwänden auf zwei Betonpfeilern. Ein Pfeiler allein trägt noch, erst der zweite Krater bringt das Band (430 Voxel) herunter.
  - Test `game::quarry_structures_collapse_when_their_supports_go` sprengt jeden Bau auf der echten Karte und prüft Körper und Voxelzahl.

  Umsetzung Abrissziele (K-18), Modul `objectives`:

  - Entity `Ziel(name, min, max, anteil)`: ein Quader in Metern. Beim Start zählt das Ziel seine massiven, nicht festen Voxel. Zerstört ist es, wenn der Anteil `anteil` davon fehlt (Standard 0,7).
  - Neu gezählt wird nach jedem Abtrag, dessen Quader samt Suchrand des Flood-Fills (6 m plus ein Voxel) das Ziel berührt. In diesem Bereich können auch Inseln verschwunden sein, so zählen Krater und Einsturz gleich.
  - HUD oben rechts: ZIELE x/y und die Zeit (m:ss, steht still, sobald alle Ziele gefallen sind), darunter jedes Ziel mit Fortschritt bis zur Schwelle in Prozent, gefallene Ziele grau. Fällt ein Ziel, kommt 2 s die Meldung NAME ZERSTÖRT, beim letzten 8 s ALLE ZIELE ZERSTÖRT IN m:ss. Der Font hat dafür ein `%`.
  - Neustart und Bestzeit (K-19, Modul `records`): R lädt die Karte neu (frische Welt aus der gebackenen Szene, alle Meshes neu hochgeladen, Spieler am Spawn), die Bestzeit bleibt. Fällt das letzte Ziel, vergleicht das Fenster die Zeit einmal mit der Bestzeit der Karte und speichert sie, wenn sie schneller ist: Textdatei `bestzeiten.txt` mit `Kartenname<Tab>Sekunden` pro Zeile in `KRATER_DATA`, sonst `%APPDATA%\krater` bzw. `~/.local/share/krater`. Das HUD zeigt BESTZEIT unter der Zielzeile, eine neue Bestzeit meldet es 8 s lang. Demo-Lauf und `--shot` lesen und schreiben keine Bestzeiten.
  - Im Steinbruch: Schornstein, Wasserturm, Förderbrücke (je 0,7) und der Bunker mit `anteil` 0,4. Bei 0,7 bräuchte der Bunker im Test 22 Haftladungs-Krater, bei 0,4 sind es 14. Die Munitionskiste neben dem Bunker füllt nach.

## Assets

- Texturen kommen aus einem eigenen Generator (`tools/texgen`, Rust-Binary): prozedural, kachelbar, 64x64, auf die Palette reduziert, fester Seed. Ausgabe nach `assets/textures/`, dazu ein Übersichtsbild.

  Umsetzung (K-04): `cargo run --release -p texgen` schreibt `assets/palette.png` (8 x 8 Pixel, eine Zeile pro Rampe, dunkel links) und `assets/textures/<name>.png` für `fels`, `geroell`, `erde`, `beton`, `metallplatten`, `rost`, `grundgestein`, `krater` (Krater-Innenseite), dazu `_uebersicht.png` mit jeder Kachel 3 x 3. Die Palette hat acht Rampen zu je acht Stufen: Neutralgrau, Warmgrau, Erdbraun, Ocker, Rost, Stahl, Ruß, Oliv. Kachelbar sind die Texturen, weil sie nur periodisches Wert- und Zellrauschen (Periode eine Kachel) nutzen. Jede Textur wird auf ihre eigenen Rampen quantisiert, damit Zwischentöne nicht in fremde Farben kippen. Gleicher Seed (`--seed`, Standard 1) ergibt bitgleiche Bilder. Die erzeugten Bilder liegen im Repo, damit das Spiel ohne Generatorlauf startet.
- Waffen- und Kistenmodelle: Low-Poly, im Code aus Grundformen gebaut.
- Sounds: prozedural erzeugt (sfxr-Stil), Ausgabe als WAV nach `assets/sounds/`.

  Umsetzung (K-10): `cargo run --release -p sfxgen` schreibt WAV (44,1 kHz, 16 Bit, mono) für `schuss`, `rakete`, `explosion_gross`, `explosion_klein`, `bohrer`, `schritt`, `klick`, dazu `aufnehmen` (K-15) und `aufprall` (K-20). Neue Sounds kommen nur hinten an die Liste, die Position salzt den Seed. Bausteine: weißes Rauschen, Tiefpässe erster Ordnung (Bandpass als Differenz), Hüllkurven mit exponentiellem Abfall, Sinus-Sweeps für den tiefen Wumms. Jeder Sound wird auf 0,9 Spitze normalisiert und am Ende ausgeblendet. Der Bohrer ist eine nahtlose Schleife: Frequenzen passen ganzzahlig in eine Sekunde, das Rauschen wiederholt sich mit der Länge, die Filter laufen eine Periode ein. Gleicher Seed ergibt bitgleiche Dateien, die WAVs liegen im Repo.
- Keine Assets aus Red Faction oder anderen Spielen.

## Release und Demo-Lauf

Umsetzung (K-12): Das Release-Profil baut mit `lto = true` und `codegen-units = 1` (etwa 2,5 min auf beast). `krater` ohne Argument startet den Steinbruch. Esc beendet, F3 blendet die fps oben links ins HUD ein, F11 schaltet randloses Vollbild.

`krater --demo [--no-vsync] [--out ordner]` lässt das Skript aus `demo` 30 s laufen: 6 s Rundgang vom Spawn über die Terrassen hinunter, 16 s Raketenwerfer mit genau 20 Raketen und schwenkender Kamera, 4 s Haftladungen werfen und zünden, 4 s Bohrer im Gehen. Das Skript hängt nur an der Spielzeit, ein Test spielt es ohne Fenster auf dem Steinbruch durch. Im Fenster misst der Lauf Bildzeiten und Remesh-Zeit pro Phase, speichert sechs Screenshots (das Bild nach dem Readback zählt nicht mit) und schließt danach.

Messung auf beast (RTX 3090, ohne VSync, 480x270 intern, Fenster 1440x810):

| Phase | Mittel | 99 % | längstes Bild | Remesh-Spitze |
|---|---|---|---|---|
| Rundgang | 1 690 fps, 0,59 ms | 2,06 ms | 4,9 ms | 0 ms |
| 20 Raketen | 1 716 fps, 0,58 ms | 2,12 ms | 13,1 ms | 3,6 ms |
| Haftladungen | 1 771 fps, 0,56 ms | 1,75 ms | 28,2 ms | 3,9 ms |
| Bohrer | 1 761 fps, 0,57 ms | 2,02 ms | 7,0 ms | 3,4 ms |

Die langen Einzelbilder kommen aus dem Tick (Abtrag, Flood-Fill und neue Trümmer, vier Haftladungen zugleich), nicht vom Remesh, das im Budget von 4 ms bleibt.

Nachmessung mit Fässern, Einsturzbauten und Zielen (K-18, gleiche Bedingungen): Rundgang 0,59 ms im Mittel (längstes 5,2 ms), Raketen 0,73 ms (längstes 26,1 ms), Haftladungen 0,60 ms (28,8 ms), Bohrer 0,58 ms (5,7 ms), Remesh-Spitze 4,3 ms. Die Raketen treffen jetzt Fässer und holen den Wasserturm herunter. Dessen Einsturz (2 500 Voxel als ein Körper mit konvexer Hülle) und die Fasskette machen das längere Einzelbild in der Raketenphase.

Nach K-25 (Hülle aus Stützpunkten, Terrain-Kollision parallel, Haftladungen als Zündkette, ein Fass pro Tick): Rundgang 0,62 ms (längstes 5,0 ms), Raketen 0,75 ms (17,8 ms statt 26,1), Haftladungen 0,61 ms (11,3 ms statt 28,8), Bohrer 0,60 ms (5,2 ms). Gemessen mit `--shot ... --krater` am Wasserturm: Trümmerkörper anlegen 5,0 ms (Inselmesh 3,6 ms, Hülle 0,7 ms), der Rest der Spitze sind Abtrag (2 ms) und Flood-Fill (2,7 ms) im selben Tick.

Nach K-22 (fliegende Fässer), zwei Läufe: Raketen 1,0 ms im Mittel statt 0,75 (mehr Explosionen in der Luft und mehr Partikel), 99 % 2,5 ms, längstes 17 bis 18 ms. Haftladungen 11 bis 14 ms, Bohrer 6 bis 7 ms. Ein einzelnes 34-ms-Bild im Rundgang des ersten Laufs kam beim zweiten nicht wieder (4,7 ms) und stammt nicht aus dem Spiel.

## Demo-Karte

`maps/steinbruch.ron`: ein Steinbruch mit Felswänden, einem Betonbunker, Metallträgern (`fest`), Stollen im Fels, Kisten mit Munition. Etwa 96x32x96 m.

Umsetzung (K-11): 96 x 32 x 96 m, 43 Brushes. Felsplateau auf 20 m mit 1,5 m Erde obenauf und einem Geröllband auf 12 bis 13 m, beide schneidet der Bruch an. Drei Terrassen (16 m, 12 m, Sohle auf 8 m), Kugel-Ausbrüche brechen die geraden Kanten, Geröllhalden am Wandfuß. Vier Rampen (Keile) verbinden Plateau, Terrassen und Sohle, alle begehbar. Auf der Sohle ein Betonbunker (Wände 0,5 m, Dach 1 m mit festen Stahlträgern) mit Fenstern nach Norden und Osten und Tür im Osten. Zwei feste Metallträger spannen auf 16 m über den Bruch, mit Stützen aus Rost bis zur Sohle. Ein L-förmiger Stollen führt von der Sohle nach Westen und Norden (Sturz aus Metall), ein kurzer von Terrasse 1 nach Osten. Vier Munitionskisten als zerstörbare Rost-Brushes plus `Munitionskiste`-Entities für spätere Pickups. Acht Punktlichter, Sonne, Nebel in Himmelfarbe ab 70 m. Spawn am Nordrand des Plateaus mit Blick nach unten in den Bruch (`Spawn` hat dafür jetzt `pitch`). `krater` ohne Argument lädt diese Karte, auch beim Start aus einem anderen Ordner. Messwerte auf beast: Backen 33 bis 41 ms, Meshen 93 ms, knapp eine Million Dreiecke in 475 Meshes, 0,6 ms pro Bild in 1920 x 1080.

## Zweite Karte Bergwerk

Umsetzung (K-23): `maps/bergwerk.ron`, 96 x 40 x 96 m, 52 Brushes. Starten mit `krater maps/bergwerk.ron`, Standard bleibt der Steinbruch, Demo-Lauf unverändert.

- Felsplateau auf 26 m mit 1,5 m Erde, davor ein Tal auf 10 m (84 x 50 m, Erdboden mit zwei Geröllflächen), ringsum bleibt Fels stehen. In der Bergwand ein Felsband auf 18 m, Ausbrüche, Geröllhalden. Eine 34 m lange Rampe (25 Grad) führt vom Tal aufs Plateau.
- Stollen 4 x 4 m vom Tal 26 m nach Norden, mit Stempeln und Kappen aus Rost alle 6 m, Gleis aus festem Metall (eine Voxelbreite, schmaler verschwindet es beim Meshen), Seitenstrecke nach Osten und eine Kaverne (Kugel, 5 m Radius). Ein Schacht (Radius 1,2 m) führt vom Stollen hinauf zum Plateau. Lore aus Rost am Stollenmund.
- Ziele: Fördergerüst über dem Schacht (vier Rostbeine, Bühne, Seilscheibe, fällt nach zwei Kratern an den Beinpaaren), Erzsilo im Tal (Betonbeine, Trichter, Behälter, ein Krater zwischen den Beinen), Funkmast auf dem Plateau (ein Krater am Fuß), Sprengstofflager (Betonhütte mit vier Fässern innen, `anteil` 0,5). Seit K-22 (fliegende Fässer) erledigt eine Rakete durch die Tür das Lager, vorher brachte sie es auf etwa drei Viertel der Schwelle.
- Zehn Fässer (Gerüst, Silo, Lager, Stollenmund, Kaverne), vier Kisten, sechs Lichter, Abendsonne von Westen, warmer Nebel.
- Tests: `map::bergwerk_spawn_stands_and_air_joins_are_open` (Spawn steht, neun Übergänge zwischen Luft-Brushes sind offen), `game::bergwerk_targets_fall` (alle vier Ziele fallen, die Uhr stoppt).
