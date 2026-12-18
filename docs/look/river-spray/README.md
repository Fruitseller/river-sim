# Gischt an Stufen der Fluss-Bänder (Issue #293)

Seed 7, Jahr 20.000, `RS_QUALITY=quality`, maximiert auf dem eingebauten
Bildschirm des M4-Max-Referenz-Macs (Viewport 3456×2104, Render-Skalierung
`quality` = 1,0). Je Bild links vorher (`RS_NO_SPRAY=1`), rechts nachher,
derselbe Build.

- `nahsicht.jpg`: `RS_TARGET=-14.95,-14.77 RS_DIST=4 RS_YAW=1.5 RS_PITCH=0.4`,
  die Quelle mit der höchsten Rate dieser Welt (Fallhöhe 0,28 Welt-Y,
  Bandbreite 1,0).
- `nahsicht-ausschnitt.jpg`: derselbe Blick, volle Auflösung, Ausschnitt um
  die zwei Stufen in der Bildmitte.
- `totale.jpg`: `RS_CAMERA=diorama`. Die Gischt fehlt hier bewusst
  (`SprayRender.fadeFar` 45, die Totale liegt bei rund 150); die Bilder
  unterscheiden sich nur im animierten Meer.

Befund: Die Quellen sitzen an den Kanten, an denen das Band heute stumpf
endet, und der Nebel verdeckt den Sprung. Er liest sich eher als Bausch am
Fuß als als fallender Schleier; bei 0,3 Welt-Y Fallhöhe (rund zwei Zellen)
ist der Fall selbst kurz.

## Auswahl

`SimRender.RiverSpray` aus dem fertigen Band-Mesh: Wasserspiegel der
Bandmitte fällt über drei Zellen um mindestens 0,12 Welt-Y, nur auf Land
(Korridor-Anteil 1), lokales Maximum im Abstand von sechs Zellen, höchstens
96 Quellen; ausgeblendete Stützpunkte (Verdeckung, Einwachsen, Versiegen)
zählen weder als Kante noch als Fuß, die Fallhöhe gilt ab der Kante und muss
auch dort `dropMin` erreichen. Seed 7, Jahr 20.000: 53 Quellen, 1283 Partikel. Fallhöhe nur stromab (Stützpunkte laufen von der Quelle zur Mündung) und nur, was eine weitere Reichweite unten bleibt (keine kurzen Mulden); Rangfolge im Mindestabstand nach dem Fall ab der Kante × Ausblendung an der Kante, und nur Stützpunkte, deren Kante die Schwelle hält, nehmen an der Maximum-Suche teil; Rate je Quelle höchstens 40/s.
Bevor Kante und Fall vor der Maximum-Suche bestimmt wurden, waren es 42
Quellen (1139 Partikel): ein Stützpunkt mit großem Fall ab dem Messpunkt,
dessen Kante die Schwelle dann verfehlte, verdrängte gültige Stufen im
Mindestabstand, ohne selbst zu sprühen (Review #302).
In der ersten Fassung (Bildzeit unten) waren es 56; dort unterdrückten
verdeckte Stützpunkte mit großem Sprung sichtbare Stufen daneben, und die
Fallhöhe wurde vor der Kante gemessen (Review #302). Ohne die Land-Sperre waren es damals 62; die sechs übrigen lagen an Mündungen und Seen, wo
das Band auf den Spiegel springt, und erschienen als Reihe weißer Bäusche
quer über dem Fluss.

## Bildzeit

`scripts/timelapse-timing.sh`, interleaved, 6 Runden je Stand,
`RS_TIMING_EXCLUSIVE=1` (kein fremdes Godot), Stufe `balanced` (Faktor 0,67,
MetalFX Spatial), Seed 7, Jahr 20.000, Kamera `-14.95,-14.77;8;1.5;0.5`
(mehrere Quellen im Bild). A = ohne Gischt (Main.gd-Kopie mit abgeschalteter
Gischt, sonst dieselbe Library), B = mit.

| Stand | Läufe | Mittel | p95 | p99 | Max | Hochladen Median | Hochladen Max | Viewport |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| A ohne | 6 | 8,1 ms | 8,7 ms | 15,1 ms | 16,2 ms | 2,2 ms | 6,8 ms | 3456×2104 |
| B mit | 6 | 8,1 ms | 8,7 ms | 15,0 ms | 16,4 ms | 2,2 ms | 7,1 ms | 3456×2104 |

Beide Stände laufen am 120-Hz-Takt des Bildschirms; ein Unterschied liegt
unter der Auflösung dieser Messung. Das Hochladen (GDScript füllt das
MultiMesh einmal je Band-Bau) liegt im Rauschen.

## Hochladen im Deckelfall (Review #302)

`RiverSpray.upload` mit 96 Quellen × 64 Partikeln (6144 Instanzen, der Deckel
aus `SprayRender.maxEmitters` und `rateMax × cycleSeconds`), Forward+, maximiert,
21 Aufrufe je Prozess, je Fassung drei Prozesse nacheinander (Median je
Prozess):

| Fassung | Median | Max |
| --- | ---: | ---: |
| erste Fassung: `set_instance_*`, Seed je Quelle aus dem Ort | 0,96–0,98 ms | 1,06–1,17 ms |
| `MultiMesh.buffer`, in GDScript gefüllt (20 Floats je Instanz) | 1,40–1,50 ms | 1,59–1,62 ms |
| jetzt: `set_instance_*`, feste Streuung je Partikel-Index | 0,81–0,82 ms | 0,93–0,97 ms |

Der Puffer kostet in GDScript elf Einzelschreibzugriffe je Partikel statt drei
nativer Aufrufe und ist deshalb langsamer. Die jetzige Fassung würfelt die
Streuung nicht mehr je Band-Bau aus dem Ort neu (im Zeitraffer wandern die
Quellen mit der Mittellinie), sie liest sie aus einer festen Tabelle je
Partikel-Index. Das spart das Neu-Setzen des Zufallsgenerators je Quelle.
Die Phase jedes Partikels hängt an einer festen Zyklusdauer
(`SprayRender.cycleSeconds`) statt an der Lebenszeit aus der Fallhöhe; sonst
würfelte im Zeitraffer jede kleine Fallhöhen-Änderung die Phasen neu. Die
Phase des k-ten Partikels ist `k · 0,618… mod 1` (goldener Schnitt), also
unabhängig von der Partikelzahl der Quelle: Ein Neubau der Bänder verschiebt
die Partikel nur, auch wenn sich die Rate ändert. Versiegende und einwachsende
Arme sprühen mit der Band-Deckkraft schwächer (Rate × smoothstep über
`minAlpha…1`). Offen bleibt: Kommt eine
Quelle hinzu oder fällt eine weg, wechselt die Belegung ohne Überblenden
(die Bänder blenden über `ribbon_fade`). Die Bildzeit-Tabelle oben lief mit
der ersten Fassung.
