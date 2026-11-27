# Recherche: Wie Red Faction (2001) Terrain zerstört und Level baut

Stand 27.11.2026. Grundlage für das Design von krater. Krater ist ein eigenes Spiel mit derselben Mechanik (zerstörbares Terrain), kein Nachbau: keine Namen, Texturen, Modelle oder Level aus Red Faction.

## Laufzeit-Zerstörung (Geo-Mod 1)

- Echtes subtraktives Boolean auf der Weltgeometrie zur Laufzeit. Die Lochform ist ein geladenes Mesh, das bei jedem Treffer zufällig rotiert wird, damit kein Krater aussieht wie der andere. Die Rechnung wird über mehrere Frames verteilt. Quelle: Kommentar eines RF-Engine-Entwicklers (John Slagel, Volition), [Gist](https://gist.github.com/ttvd/6bf721516f50d2dde344ce12bf0b263a). Einzelquelle, informell.
- Arbeitet auf n-eckigen konvexen Flächen, tesselliert bei Bedarf, pflegt Nachbarschaften und repariert T-Joints (gleiche Quelle). Genau dieser Teil ist der aufwändige.
- Teile, die vom Rest der Welt abgeschnitten werden, werden erkannt und gelöscht oder bekommen Physik (gleiche Quelle).
- RF1 begrenzte die Zahl der Geomods pro Level. Eine Zahl nennt keine Quelle (gleiche Quelle).
- Nach dem Schnitt werden Räume und Portale aktualisiert (ein Loch zwischen zwei Räumen wird zum Portal), ebenso KI-Pfade und die AABB-Kollision (gleiche Quelle).

## Levelbau im Editor RED

- Die Welt beginnt komplett massiv. Air-Brushes höhlen Raum aus, Solid-Brushes fügen Masse hinzu. Die Brushes werden in Reihenfolge verrechnet, ein früher Solid kann von einem späteren Air wieder ausgeschnitten werden. Quellen: [RED Brushes](https://www.redfactionwiki.com/wiki/RED_Brushes), [Beginner's Guide](https://redfactionwiki.com/wiki/The_Beginner's_Guide_to_Red_Faction_Mapping).
- Grundformen: Box, Kegel, Zylinder, Fläche, Mesh, Kugel, Keil ([RED Brushes](https://www.redfactionwiki.com/wiki/RED_Brushes)).
- Detail-Brushes nehmen nicht an Booleans teil und werden auch von Geomods nicht verändert. So schützt man Bereiche vor Zerstörung ([RED Brushes](https://www.redfactionwiki.com/wiki/RED_Brushes)).
- Unsichtbare Texturen gibt es für vier Materialklassen: Fels, Metall, Beton, massiv ([RED Brushes](https://www.redfactionwiki.com/wiki/RED_Brushes)).
- Zerbrechliches Glas ist ein Detail-Brush mit Lebenspunkten ([RED Brushes](https://www.redfactionwiki.com/wiki/RED_Brushes)).
- Texturen werden pro Fläche zugewiesen und per Box-Mapping projiziert ([Beginner's Guide](https://redfactionwiki.com/wiki/The_Beginner's_Guide_to_Red_Faction_Mapping)).

## Laufzeit-Welt

- Räume, die über Portale verbunden sind, jeder Raum wird für sich gerendert. Limit 2048 gerenderte Objekte pro Raum ([RED Portals](https://www.redfactionwiki.com/wiki/RED_Portals)).
- Beleuchtung über Lightmaps mit Schatten und dynamischem Licht ([Geomod-Wiki](https://redfactionwiki.com/wiki/Geomod)). Wie ausgeschnittene Flächen beleuchtet werden, ist nicht belegt.

## Texturen

- Formate TGA und VBM (eigenes Volition-Format, unkomprimiert, Mipmaps, Farbformate 565 und 4444). Quellen: [Importing Custom Assets](https://redfactionwiki.com/wiki/Importing_Custom_Assets_to_RF1), [VBM-Spezifikation](https://redfactionwiki.com/wiki/.vbm).
- Typische Texturgrößen von RF1 sind **nicht belegt**. Ein Community-Paket nennt höchstens 256 px, das sagt aber nichts über die Originale. Der 64x64-Look in krater ist eine bewusste Stilentscheidung von Michael (näher an Quake und PS1), keine Kopie von RF.

## Geo-Mod 2.0 (Guerrilla, 2009)

- Kein CSG mehr, sondern vorgebrochene Meshes, die physikalisch auf Stress und Stöße reagieren. Gebäude werden an tragenden Stellen geschwächt und stürzen ein ([GeoMod 2.0](https://www.redfactionwiki.com/wiki/GeoMod_2.0)). Details zur Stressberechnung sind nicht belegt.

## Was krater daraus übernimmt

| RF-Prinzip | Umsetzung in krater |
|---|---|
| Welt beginnt massiv, Air/Solid-Brushes in Reihenfolge | Brush-Liste im Levelformat, beim Laden in ein SDF gebacken |
| Boolean-Abzug zur Laufzeit | SDF-Abzug pro Chunk plus Remesh (Surface Nets), statt Polygon-CSG |
| Zufällig rotierte Kraterform | Krater-SDF aus Grundform plus Rauschen, zufällig rotiert |
| Detail-Brushes unzerstörbar | Material-Flag "fest" pro Voxel, Explosionen überspringen es |
| Abgetrennte Teile fallen | Flood-Fill nach Inseln, Inseln werden Rapier-Trümmer |
| Rechnung über Frames verteilt | Remesh-Budget pro Frame, parallel mit rayon |
| Lightmaps | Nicht übernommen: Vertex-/Flat-Licht plus AO aus dem SDF, weil Lightmaps nach jedem Krater neu gebacken werden müssten |
| Geo-Mod 2.0 Gebäude | Später, optional (Backlog) |

Warum SDF statt Polygon-CSG: Das Polygon-Boolean braucht laut RF-Entwickler T-Joint-Reparatur und Tessellierung konvexer Flächen und ist numerisch empfindlich. Ein SDF ist robust und leicht testbar. Den kantigen RF-Look holen grobe Voxel, flache Normalen und harte Texturen zurück.
