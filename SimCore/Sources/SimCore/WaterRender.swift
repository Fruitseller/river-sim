import Foundation

/// Kalibrierung des Wasser-Renderings: Kohärenz-Fade der Wasser-Komponenten
/// (Issue #32) und die Fenster, mit denen `game/shaders/terrain.gdshader` die
/// Kanäle des Wasserfelds liest.
///
/// Wie `Strahler` eine reine RENDER-Ableitung ohne Sim-Zustand — und wie dort
/// eine bewusste Ausnahme von „SimCore = Physik". Grund: die Zahlen hängen
/// paarweise zusammen (Komponentengröße ↔ Shader-Smoothstep ↔ Altarm-Stempel),
/// stehen aber sonst verstreut in der GDExtension (nur mit 20-Minuten-Build
/// prüfbar) und im Shader (überhaupt nicht prüfbar). Hier sind sie headless
/// testbar; Wächter: `SimCoreTests/WaterRenderTests.swift`.
///
/// Diese Werte ändern KEINE Physik — sie entscheiden nur, was gemalt wird.
public enum WaterRender {

    // MARK: Kohärenz-Fade über Wasser-Komponenten (Issue #32)

    // Die rauen Braid-Ebenen tragen tausende isolierte Wasser-Fetzen, die als
    // blaue Punktfelder dithern („zu viele Flüsse/Seen"). Zusammenhängende
    // Komponenten (4er-Nachbarschaft) unter `componentFadeLoCells` bleiben
    // unsichtbar, bis `componentFadeHiCells` steigt die Deckkraft linear.
    // FADE statt hartem Cutoff bei 25 Zellen: beim Überschreiten der Schwelle
    // PLOPPTEN wachsende Seen.

    /// Untere Fenstergrenze: Komponenten bis hierher bleiben unsichtbar.
    public static let componentFadeLoCells = 10.0
    /// Obere Fenstergrenze: ab hier volle Deckkraft.
    public static let componentFadeHiCells = 50.0

    /// Deckkraft-Fade einer zusammenhängenden Wasser-Komponente aus ihrer
    /// Zellzahl. Reine Funktion der Größe — die Flood-Fill-Reihenfolge kann das
    /// Ergebnis nicht beeinflussen (Determinismus).
    @inline(__always)
    public static func componentFade(cells: Int) -> Double {
        min(1, max(0, (Double(cells) - componentFadeLoCells)
                      / (componentFadeHiCells - componentFadeLoCells)))
    }

    // MARK: Fenster, mit denen der Shader die Kanäle liest

    // Die beiden Kanäle kommen auf VERSCHIEDENEN Wegen zur Sichtbarkeit, weil
    // der Shader sie verschieden liest — gewollt, aber leicht zu übersehen:
    //   See:   GATE. smoothstep(lakeGateLo, lakeGateHi, fade) — voll ab
    //          Fade ≥ 0.35 (= 24 Zellen), unsichtbar unter 0.04 (≈ 12 Zellen).
    //   Fluss: KEIN Gate. riverMask = smoothstep(riverMaskLo, riverMaskHi, sd)
    //          liest den Kanal als INTENSITÄT, der Fade skaliert sie also nur.
    // Die Gate-Kurve NICHT „symmetrisch" auch auf den Fluss-Kanal legen: sie
    // sättigt bei 0.35, riverMask erst bei 0.45 — kombiniert wären 18-Zell-
    // Fetzen VOLL sichtbar, also genau die Sprenkel, die der Fade verhindern
    // soll (nachgerechnet, verworfen).

    /// `lake_gate_at` in `terrain.gdshader`: smoothstep über den G-Kanal.
    public static let lakeGateLo = 0.04
    /// s. `lakeGateLo`.
    public static let lakeGateHi = 0.35
    /// `riverMask` in `terrain.gdshader`: smoothstep über den R-Kanal.
    public static let riverMaskLo = 0.16
    /// s. `riverMaskLo`.
    public static let riverMaskHi = 0.45
    /// Tiefe eines Raster-Flusses in `terrain.gdshader`: smoothstep über den
    /// R-Kanal, früh gesättigt. Die Intensität springt zwischen Nachbarzellen
    /// (8-Bit-Feld, Korridor-Deckel); linear in die Farbe übernommen malte das
    /// bilinear gefilterte Feld helle und dunkle Zellblöcke in breite Läufe.
    /// Bis zum Review zu #174 stand das Fenster als Zahl im Shader.
    public static let riverDepthLo = 0.05
    /// s. `riverDepthLo`.
    public static let riverDepthHi = 0.6

    // Ufer-Saum: der Shader tönt den weichen Blur-Halo der Wasserfelder als
    // nassen Sand-/Kies-Streifen. Sein Fenster liegt UNTER dem Wasser-Fenster des
    // Fluss-Kanals (0.09..0.16 gegen 0.16..0.45) — genau deshalb entsteht rund um
    // sichtbares Wasser ein Ufer statt einer harten Farbkante.
    /// `shore` in `terrain.gdshader`: smoothstep über max(R-Kanal, G-Kanal).
    public static let shoreLo = 0.09
    /// s. `shoreLo` — ab hier deckt der Saum voll.
    public static let shoreHi = 0.16

    /// Saum-Intensität des Ribbon-Korridors (Issue #31,
    /// `SimRender.WaterFieldRenderer`): im Ribbon-Modus rendert die Band-Geometrie
    /// das Wasser, das Feld stempelt den Korridor nur noch als Nass-Halo. Der Wert
    /// MUSS zwischen `shoreLo` und `riverMaskLo` liegen — darunter fiele der Halo
    /// aus, darüber malte das Feld unter dem Band eine zweite, sprenklige
    /// Fluss-Version.
    public static let ribbonHaloIntensity = 0.14

    // MARK: Schutzmaske (Issue #154)

    // `SimRender.WaterProtectMask` sperrt Kronendach und Verschiebung an
    // Wasser. „Sichtbar" heißt dabei dasselbe wie im Shader: die beiden
    // Wasser-Schwellen SIND die unteren smoothstep-Kanten oben, keine eigene
    // Kalibrierung. Gepinnt in `WaterRenderTests`.

    /// Fluss sichtbar ab der Unterkante von `riverMask` (R-Kanal).
    public static let protectRiverThreshold = riverMaskLo
    /// See sichtbar ab der Unterkante von `lake_gate_at` (G-Kanal).
    public static let protectLakeThreshold = lakeGateLo
    /// Band gilt als gebaut, sobald es an der Zelle überhaupt deckt. Nicht 0:
    /// `bandCoverage` ist ein Maximum über Alpha-Verläufe, und die
    /// auslaufenden Enden (Alpha → 0) sind unsichtbar; 0.01 ≈ 3/255, also
    /// unter jeder darstellbaren Deckkraft eines 8-Bit-Ziels.
    public static let protectBandThreshold = 0.01
    /// Saum in Zellen (Chebyshev). 2, weil (a) #154 „etwa zwei Zellen"
    /// verlangt (Ufer dürfen nicht über ein Band wachsen) und (b) die Rohbytes
    /// des `RS_WATER_GPU`-Pfads ungeblurt sind: der See-Kanal wird CPU-seitig
    /// zweimal geblurt (`blurMax`, 1 Zelle je Pass), der Saum deckt genau das.
    /// Der Shader (`protect.gdshaderinc`) legt KEINEN zweiten Saum darüber.
    public static let protectSeamCells = 2

    // MARK: Kohärenz-Gate des Fluss-Kanals

    // Der Fluss-Kanal verträgt KEINEN weichen Fade. Der Shader liest ihn als
    // Intensität, und sein Unter-Wasser-Bereich IST das Saum-Fenster: ein voller
    // Lauf (sd ≈ 1) in einer Komponente mit Fade 0.15 landet bei stream = 0.15 —
    // riverMask 0 (kein Wasser), shore aber ≈ 0.94 (voller Sandstreifen). Eine
    // 14–16-Zell-Komponente malte damit einen sandbraunen Fleck ohne Wasser
    // darin, wo der alte harte Cutoff exakt 0 lieferte. Deshalb bleibt der
    // Fluss-Kanal ein GATE: unter `streamGateFade` trägt die Komponente nichts,
    // darüber ihre volle Intensität.
    //
    // Das Gate liegt bei `riverMaskHi`, also bei der Fade-Höhe, ab der ein voller
    // Lauf bereits deckendes Wasser ist (riverMask = 1 → shore = 0 im Kern) —
    // beim Einschalten kann also per Konstruktion kein Saum ohne Wasser stehen.
    // In Zellen: 10 + 0.45·40 = 28 (alter harter Cutoff: 25).
    //
    // Der SEE-Kanal behält den weichen Fade: dort lag der Auslöser von #32
    // (wachsende Seen PLOPPTEN), und er wird über ein Gate gelesen, dessen
    // Fenster (0.04..0.35) vor dem Saum-Fenster sättigt.
    public static let streamGateFade = riverMaskHi

    /// Faktor, mit dem der Fluss-Kanal einer Komponente skaliert wird: 1 ab
    /// `streamGateFade`, sonst 0.
    @inline(__always)
    public static func streamGate(componentFade fade: Double) -> Double {
        fade >= streamGateFade ? 1 : 0
    }

    /// Kleinste Komponente (Zellen), deren Fluss-Kanal überhaupt gemalt wird.
    public static var streamGateCells: Int {
        var cells = Int(componentFadeLoCells)
        while Double(cells) <= componentFadeHiCells,
              streamGate(componentFade: componentFade(cells: cells)) == 0 {
            cells += 1
        }
        return cells
    }

    // MARK: Shader-Lesarten als reine Funktionen

    // Nachbau der Stellen aus `terrain.gdshader`, die diese Kalibrierung lesen —
    // damit die REGRESSION (Saum ohne Wasser) headless prüfbar ist statt nur auf
    // der GPU. Die Zahlen reisen als Uniforms zum Shader (Gruppe `water`
    // im `SimRender.CalibrationRegistry`, #91/#92/#213); der Struktur-Vertrag in `WaterRenderTests` hält
    // fest, welche Shader-Stelle welches Fenster liest.

    @inline(__always)
    static func smoothstep(_ edge0: Double, _ edge1: Double, _ x: Double) -> Double {
        let t = min(1, max(0, (x - edge0) / (edge1 - edge0)))
        return t * t * (3 - 2 * t)
    }

    /// `riverMask` — Wasserdeckung aus dem R-Kanal.
    public static func riverMask(stream: Double) -> Double {
        smoothstep(riverMaskLo, riverMaskHi, stream)
    }

    /// `lake_gate_at` — Sichtbarkeits-Gate aus dem G-Kanal.
    public static func lakeGate(channel: Double) -> Double {
        smoothstep(lakeGateLo, lakeGateHi, channel)
    }

    /// `lakeMask` — Gate × Per-Pixel-Uferkontur der Wassersäule.
    public static func lakeMask(channel: Double, pond: Double) -> Double {
        smoothstep(pondContourLo, pondContourHi, pond) * lakeGate(channel: channel)
    }

    /// `shore` — Ufer-Saum. Er ist ein LAND-Effekt: der Faktor über der
    /// Wassersäule hält ihn aus allem heraus, wo real Wasser steht. Ohne ihn
    /// tönte eine halb eingeblendete Seefläche (Gate 0.16 → lakeMask 0.29) ihren
    /// eigenen Grund zu 71 % sandbraun, bevor das Wasser sichtbar wird. Auf dem
    /// Uferring ist pond = 0, der gemessene Saum bleibt also unverändert
    /// (docs/lake-shore-contour-measurements.md).
    public static func shore(stream: Double, lakeGateChannel: Double, pond: Double) -> Double {
        let s = stream.isFinite ? stream : 0
        let l = lakeGateChannel.isFinite ? lakeGateChannel : 0
        let wet = max(riverMask(stream: s), lakeMask(channel: l, pond: pond))
        let dry = 1 - smoothstep(pondContourLo, pondContourHi, pond)
        return smoothstep(shoreLo, shoreHi, max(s, l)) * (1 - wet) * dry
    }

    // MARK: Per-Pixel-Uferkontur (Issue #32)

    // Die FORM der Uferlinie rechnet der Shader je Pixel aus der Wassersäule
    // `pond = waterLevel − h` (volles Sim-Gitter, bilinear) — der G-Kanal ist
    // nur noch das Sichtbarkeits-Gate. Dieses Fenster ist der Fuß/Sattel der
    // Farb-Kontur; es liegt bewusst UNTER der Hebe-Schwelle der Wasser-
    // Geometrie (0.015), damit die Farbe bis fast an die echte Uferlinie
    // reicht, während die Geometrie erst später sanft hebt.
    //
    // Der Fuß ist zugleich die Präsenz-Schwelle des Altarm-Overlays
    // (`SimRender.WaterFieldRenderer`): dessen Deckkraft wird im Shader mit
    // dieser Kontur multipliziert, also darf das Overlay nur so tief stempeln,
    // wie die Kontur noch zeichnet — sonst sind gerade die seichten
    // Altarm-Enden unsichtbar. Wer den Fuß verschiebt, verschiebt beides.
    public static let pondContourLo = 0.003
    /// Wassersäule, ab der die Farb-Kontur voll deckt.
    public static let pondContourHi = 0.02

    // MARK: Weitere Fenster über derselben Wassersäule

    // Drei Fenster lesen `pond` — Farb-Kontur, Geometrie-Hub und Tiefen-Rampe —
    // und ihre REIHENFOLGE ist die Kalibrierung: erst Farbe (ab 0.003), dann
    // Geometrie (ab 0.015), die Tiefe füllt dazwischen. Verschiebt man eines
    // allein, löst sich die Farbe von der gehobenen Wasserfläche.

    /// `lift` in `terrain.gdshader`: ab hier hebt die Wasser-Geometrie.
    /// Bewusst ÜBER `pondContourLo` — die Farbe reicht bis fast an die echte
    /// Uferlinie, die Geometrie hebt erst danach sanft.
    public static let geometryLiftLo = 0.015
    /// s. `geometryLiftLo` — ab hier hebt sie voll.
    public static let geometryLiftHi = 0.05

    /// `lake_depth` in `terrain.gdshader`: Fuß der Tiefen-Rampe fürs Blau.
    public static let lakeDepthLo = 0.004
    /// Spanne der Tiefen-Rampe: volle Sättigung bei `lakeDepthLo + lakeDepthSpan`.
    public static let lakeDepthSpan = 0.05

    // MARK: Geometrie-Wasser (Issue #34): Mündungen, Deltas, Altarme

    // Mit #34 rendert die BAND-GEOMETRIE das bewegte Wasser (Mäander, Deltas,
    // Altarme), das Raster-Feld nur noch das stehende (Seen/Meer über
    // `pond`/Gate) plus die dendritischen Zubringer unterhalb der Mäander-
    // Schwelle. Die drei Zahlen unten sind die NAHTSTELLE zwischen beiden:
    // wo das Band endet, wo das Feld übernimmt, und was als Delta gilt.

    /// Typ-Kennung im Vertex-Vertrag (`UV2.x`, gelesen von `water.gdshader`):
    /// fließendes Fluss-Band.
    public static let ribbonKindRiver = 0.0
    /// s. `ribbonKindRiver` — Delta-Distributär (Flachwasser über dem
    /// Ablagerungskörper, trüb statt tiefblau).
    public static let ribbonKindDelta = 0.5
    /// s. `ribbonKindRiver` — Altarm: STILLWASSER, keine Fließrichtung
    /// (der Shader schaltet Strömungs-Schimmer aus und dämpft die Kräuselung).
    public static let ribbonKindOxbow = 1.0

    /// Mündung: so weit (Zellen) läuft ein Fluss-Band in die Wasserfläche
    /// hinein, bevor seine Deckkraft auf 0 ist.
    ///
    /// Beide Enden dieses Werts sind ein Fehlerbild: 0 lässt zwischen Bandende
    /// und Uferkontur einen SPALT (die Kontur liegt per-Pixel auf der
    /// Wassersäule, das Band auf der zell-gerundeten Zentrumslinie — sie treffen
    /// sich nie exakt), zu groß malt das Band eine zweite, hellere Wasserfläche
    /// ÜBER den See (Overdraw). 2 Zellen ≈ 0,31 Welteinheiten decken den
    /// Diskretisierungs-Versatz und sind bei Ribbon-Halbbreiten bis 3,2 Zellen
    /// noch kürzer als das Band breit ist.
    public static let mouthOverlapCells = 2.0
    /// Im MEER gilt die Überlappung nicht als Blende, sondern als Vorlauf: das
    /// Band liegt dort unter der opaken Ozean-Ebene, ist also ohnehin
    /// unsichtbar. Es bleibt deshalb bis `mouthOverlapCells` unter Wasser voll
    /// und blendet erst zwischen einer und zwei Überlappungen aus; die
    /// Mündungs-Kette läuft dafür so viele Zellen ins Meer (`mouthPath`).
    /// Vorher lagen Übergabe und Enden-Taper auf den letzten zwei Zellen VOR
    /// der Wasserlinie (Meereszellen haben keinen D8-Empfänger, die Kette
    /// endete an der ersten): das Band endete auf dem Strand (Befund #174,
    /// gemessen in `docs/zielbild-measurements.md` § Delta, Mündung).
    public static let mouthSeaCells = 2 * mouthOverlapCells + 1
    /// Laufknoten vor der Mündungs-Kette, über die `RiverRibbonRenderer` den
    /// Knick am Übergang glättet (Stützpunkte im Abstand ~0,5 Zellen, also
    /// fünf Zellen Lauf). Mit 6 blieb das Zellen-Zickzack der letzten
    /// Gürtel-Knoten an der Küste stehen, und der Krümmungs-Deckel verengte
    /// das Band dort auf 0,5 Halbbreiten (Seed 1337, Wächter
    /// `testRiverBandsReachTheSeaAtFullWidthAndOpacity`).
    public static let mouthJunctionSmoothSamples = 10
    /// Höchstzahl der Glättungsdurchgänge am Übergang Zentrumslinie →
    /// Mündungs-Kette (`RiverRibbonRenderer`, mindestens drei; weiter nur,
    /// solange der Krümmungs-Deckel dort die Halbbreite halbieren würde). Ein
    /// Durchgang ist eine 1-2-1-Mittelung; 24 runden einen rechten Winkel
    /// über das Fenster ab, ohne die Kette vom Lauf zu lösen.
    public static let mouthJunctionMaxSmoothPasses = 24
    /// Höchstens so viele Landzellen läuft die Geradeaus-Mündung
    /// (`SimRender.mouthPath` mit Richtung) vom Laufende bis zum Meer; weiter
    /// läge das Band nicht mehr sicher auf dem Bett, dann gilt die D8-Kette.
    public static let mouthRayLandCells = 3

    /// Wassersäule, ab der das RASTER-Feld eine Fläche überhaupt als See malt
    /// (`rawWet` in `SimRender.WaterFieldRenderer`). Seichteres Ponding bleibt
    /// dort bewusst trocken („zu viele Seen"), und genau darum ist dieser Wert die
    /// NAHTSTELLE zur Geometrie: unterhalb malt niemand, oberhalb der Raster-See.
    public static let lakeRawWetDepth = 0.03
    /// Strandsee: abgeschnürtes Wasser mit Boden unter dem Meeresspiegel,
    /// dessen Spiegel höchstens so weit über dem Meer liegt, malt das Raster
    /// nicht als See — die Ozean-Ebene deckt es (`WaterFieldRenderer`). Der
    /// doppelte Delta-Scheitel (`SimConfig.deltaTopset` 0,0015): so hoch
    /// schüttet das Delta seine Inseln und Wälle, die eine Rinne abschnüren.
    /// Gemessen (Seed 1337, Jahr 20.000, 1000-Jahr-Schritte): bis 62
    /// Lagunenzellen inselweit, je nach Schritt, bei 100-Jahr-Schritten 0–2.
    public static let lagoonMaxRise = 0.003

    /// Delta-Front: bis zu dieser Wassersäule gilt eine überflutete Zelle als
    /// Delta-Apron (Ablagerungskörper knapp unter Wasser), darüber beginnt das
    /// offene Becken — dort hören die Distributär-Arme auf.
    ///
    /// GEMESSEN (Seed 1337, Jahr 20.000, `docs/geometry-water-measurements.md`
    /// §A): an den 14 größten Mündungen liegt die Wassersäule direkt vor der
    /// Mündung entweder bei 0.002…0.02 (flacher Ablagerungskörper, der über
    /// mehrere Zellen trägt) oder sofort bei 0.03…0.05 (Steilufer, der Lauf
    /// stürzt ins Becken). Eine eigene Zahl dazwischen wäre eine dritte
    /// Kalibrierung — stattdessen IST die Front die Raster-See-Schwelle:
    /// die Geometrie malt exakt den Saum, den das Raster-Feld nicht malen
    /// kann, und hört auf, wo es übernimmt. Kein Spalt, keine Doppelung.
    public static let deltaFrontDepth = lakeRawWetDepth

    /// Kürzester Distributär-Arm (Zellen Apron zwischen Uferlinie und Front),
    /// der überhaupt gemalt wird — kürzere Aprons sind Steilufer ohne Delta.
    public static let deltaMinArmCells = 3
    /// Längster Distributär-Arm (Zellen). Der Arm endet normalerweise an der
    /// Front; der Deckel begrenzt ihn auf ausgedehnt flachen Aprons — vor
    /// flachen Schelfen lief er sonst über die ganze Bucht (A/B-Screenshot:
    /// drei helle Strahlen ins Meer statt eines Fächers an der Mündung).
    public static let deltaMaxArmCells = 10
    /// Winkel-Aufweitung der äußeren Distributär-Arme gegen die Mündungs-
    /// richtung (Bogenmaß ≈ 25°) — die Auffächerung des Fächers.
    public static let deltaArmSpread = 0.44
    /// Mindestabstand (Zellen) zweier Delta-Fächer: münden mehrere Kanäle so
    /// dicht beieinander, bekommt nur der größte einen Fächer. Vorher lagen an
    /// einer Mündung bis zu vier identische Fächer übereinander (Seed 1337,
    /// Jahr 230.000) und addierten sich zu einem dunklen Block.
    public static let deltaFanSpacingCells = 3.0
    /// Verdeckungs-Fenster der Bänder untereinander (`RiverRibbonRenderer.
    /// emitRibbon`): ein Band blendet über der Deckung FRÜHER gebauter Bänder
    /// aus — ab 0,3 beginnend, ab 0,9 ganz. Zwei halbtransparente Bänder
    /// übereinander malten sonst dunkle Blöcke und Stöße an Zusammenflüssen.
    public static let ribbonOcclusionLo = 0.3
    /// s. `ribbonOcclusionLo`.
    public static let ribbonOcclusionHi = 0.9

    // Höhen-Versatz eines Bands auf einer Wasserfläche, in GODOT-WELT-Y (wie
    // `RenderContract.riverLift`, NICHT in Sim-Höhen). Auf Land trägt das Band den vollen
    // `lift`, der den Chord-Fehler des gröberen Render-Gitters im Talgrund
    // abdeckt; über Wasser hob genau der es sichtbar aus der Fläche heraus.
    /// See: ein Hauch ÜBER dem Spiegel — im Apron liegt das Terrain-Gitter noch
    /// unter dem Spiegel (der Vertex-Hub des Shaders greift erst ab
    /// `geometryLiftLo`), das Band darf dort nicht im Grund verschwinden.
    public static let ribbonLakeSurfaceLift = 0.04
    /// Meer: knapp UNTER die Wasser-Ebene — dann liest sich das Band als Trübung
    /// IM Wasser statt als Platte darauf (A/B-Befund, s.
    /// `docs/geometry-water-measurements.md` §C).
    public static let ribbonSeaSurfaceSink = -0.06

    // Wie `water.gdshader` den Typ-Kanal (UV2.x) liest: zwei Smoothsteps statt
    // einer if-Kaskade, damit der Wert über das Band interpoliert werden darf.
    // Die Fenster liegen zwischen den Typ-Werten — wer `ribbonKind*` verschiebt,
    // muss sie mitziehen (Wächter: `WaterRenderTests`).
    public static let ribbonStillLo = 0.75
    /// s. `ribbonStillLo`.
    public static let ribbonStillHi = 1.0
    /// s. `ribbonStillLo`.
    public static let ribbonDeltaLo = 0.25
    /// s. `ribbonStillLo`.
    public static let ribbonDeltaHi = 0.5

    /// `still` im Shader: 1 = Stillwasser (Altarm, keine Fließrichtung).
    public static func ribbonStillWeight(kind: Double) -> Double {
        smoothstep(ribbonStillLo, ribbonStillHi, kind)
    }

    /// `delta` im Shader: 1 = Distributär-Arm (Trübungsfahne, Flachwasser).
    public static func ribbonDeltaWeight(kind: Double) -> Double {
        (1 - ribbonStillWeight(kind: kind)) * smoothstep(ribbonDeltaLo, ribbonDeltaHi, kind)
    }
    /// Deckkraft-Deckel eines Delta-Arms. Bewusst klein: der Fächer liegt im
    /// Wasser des Beckens (am Meer sogar UNTER dessen Wasser-Ebene) und soll als
    /// Trübungsfahne über dem Ablagerungskörper lesen, nicht als zweite
    /// Wasserfläche. 0.55 war messbar zu viel — die Arme standen als helle
    /// Strahlen auf dem Meer.
    public static let deltaArmOpacity = 0.35

    // MARK: Kanalbreiten der Band-Geometrie (Issue #31, zentralisiert mit #51)

    /// Halbbreite (Zellen) eines Fluss-Bands am Referenz-Abfluss
    /// `SimConfig.renderMinCells`: dort ≈ die Optik des alten Raster-Stempels.
    public static let ribbonHalfWidthAtReference = 0.8
    /// Boden der Halbbreite — hält Oberläufe als feine Fäden sichtbar.
    public static let ribbonHalfWidthFloorCells = 0.12
    /// Deckel der Halbbreite: verhindert Ströme-als-Seen auf den verknäulten
    /// Ebenen (Lehre aus dem Blob-Felder-Rückbau des Stempels).
    public static let ribbonHalfWidthCapCells = 3.2

    /// Maximale QUER-Neigung eines Land-Bands (Welt-Y je Welt-Breite): jede
    /// Kante folgt ihrer eigenen Geländehöhe (sanfte Quergefälle schneiden das
    /// Band sonst ins Terrain), aber nur bis zu dieser Neigung um die
    /// Zentrums-Höhe. Ohne die Klemme drapierte sich ein Band, das breiter als
    /// die Schluchtsohle ist, die WÄNDE hoch — aus der Nähe als große blaue
    /// Platten/Dreiecke an den Felswänden sichtbar (User-Screenshots, frische
    /// Steilwelt). Eine Wasserfläche steht quer zur Fließrichtung praktisch
    /// eben; 0.4 (≈ 22°) lässt Auen-Schrägen durch und begräbt Wand-Kanten im
    /// Fels — sichtbar bleibt die Sohlenbreite.
    public static let ribbonMaxCrossSlope = 0.4

    /// Halbbreite (Zellen) eines Fluss-Bands aus dem Abfluss `dischargeCells`
    /// (Zellen Einzugsgebiet), bezogen auf `referenceCells`
    /// (= `SimConfig.renderMinCells`).
    ///
    /// Hydraulische Geometrie w ∝ √Q (Leopold/Maddock, Exponent b ≈ 0.5) statt
    /// des 1-Zellen-Deckels des Stempels — dieselbe Kurve speist die
    /// Band-Geometrie UND den Radius des Nass-Halos im Wasserfeld, damit der
    /// Halo das Band immer ganz umfasst.
    @inline(__always)
    public static func ribbonHalfWidthCells(dischargeCells: Double,
                                            referenceCells: Double) -> Double {
        guard referenceCells > 0 else { return ribbonHalfWidthFloorCells }
        let w = ribbonHalfWidthAtReference
            * (max(0, dischargeCells) / referenceCells).squareRoot()
        return min(ribbonHalfWidthCapCells, max(ribbonHalfWidthFloorCells, w))
    }

    /// Rand (Zellen), den der Halo-Korridor im Wasserfeld über die Band-
    /// Halbbreite hinaus stempelt — ohne ihn endete der Nass-Saum an der
    /// Bandkante statt sie zu umfassen.
    public static let ribbonHaloMarginCells = 1.0

    /// Halbbreite des Altarm-Bands (Zellen). Ein Altarm ist der verlassene Bogen
    /// EINES Laufs — knapp unter dem Ribbon-Deckel und über dem Boden, also
    /// bewusst konstant statt abflussabhängig: Abfluss hat ein Altarm per
    /// Definition keinen mehr.
    public static let oxbowHalfWidthCells = 1.0

    /// Mindest-Halbbreite eines Delta-Arms (Zellen): ein Delta-Arm ist BREITER
    /// als der Lauf, aus dem er kommt (der Strom verliert an der Mündung seine
    /// Tiefe, nicht sein Wasser). Ohne dieses Mindestmaß wurden aus schmalen
    /// Mündungen drei nadeldünne Strahlen (A/B-Screenshot).
    public static let deltaArmMinHalfWidthCells = 1.5
    /// Breiten-Profil eines Delta-Arms über seine Länge f ∈ [0,1]:
    /// `armWidth * (deltaArmWidthAtMouth − deltaArmWidthTaper · f)` — an der
    /// Mündung etwas breiter als der Lauf, zur Front hin schmaler.
    public static let deltaArmWidthAtMouth = 1.2
    /// s. `deltaArmWidthAtMouth`.
    public static let deltaArmWidthTaper = 0.6
    /// Rang-Dämpfung eines Delta-Arms: der Fächer ist Flachwasser, seine
    /// Tiefenfarbe darf nicht die des Hauptlaufs sein.
    public static let deltaArmRankFactor = 0.35

    // MARK: Enden, Taper und Sichtbarkeits-Gates der Bänder

    /// Quellen-Taper eines Fluss-Bands (Zellen Bogenlänge): der Oberlauf wächst
    /// aus dem Nichts, statt mit voller Breite anzufangen.
    public static let ribbonSourceTaperCells = 4.0
    /// Enden-Taper (Zellen Bogenlänge) — gilt für den im Land versickernden
    /// Lauf, den Überlappungs-Deckel an der Mündung und die Delta-Arme.
    public static let ribbonTailTaperCells = 2.0
    /// Mindestlänge der beiden LAND-Taper (Quelle und versickerndes Ende) in
    /// Vielfachen der Halbbreite dort: ein Band endet spitz statt stumpf.
    /// Mit den festen 4 bzw. 2 Zellen lief ein Hauptlauf am Deckel
    /// (Halbbreite 3,2) auf weniger als seiner halben Breite von voll auf null
    /// aus: ein rechtwinklig abgeschnittenes Band, wo die Sim den Lauf vor
    /// einer Steilstrecke enden lässt und das Raster weitermalt (Review #181).
    /// Bei 3 Halbbreiten liegt Deckkraft 0,5 eineinhalb Halbbreiten vor dem
    /// Ende. Mündungen behalten `ribbonTailTaperCells`: dort endet das Band
    /// im Wasser, und die Übergabe regelt die Wassersäule.
    /// GEMESSEN: `docs/river-belt-render-measurements.md` §C.
    public static let ribbonLandTaperHalfWidths = 3.0
    /// Größte Änderung der gemalten Halbbreite je Zelle Bogenlänge (Zellen je
    /// Zelle). Der Krümmungs-Deckel (`ribbonCurvatureWidthFactor`) greift je
    /// Stützpunkt; auf der Mündungs-Kette (D8, ganze Zellen, dazwischen ein
    /// Mittelpunkt) wechselten gedeckelte Knickpunkte und ungedeckelte
    /// Mittelpunkte ab, die Breite sprang zwischen 6,4 und 1,3 Zellen: das Band
    /// zerfiel in versetzte Rechteck-Blöcke. Die Grenze senkt nur ab (wie
    /// `ribbonMaxAlphaStep`), der Krümmungs-Deckel bleibt also eingehalten.
    /// GEMESSEN (Seed 42, Jahr 20.000, Segmente mit Breitensprung > 0,75
    /// Zellen von 1928): ohne Grenze 68, 1,0 → 10, 0,5 → 7. 0,5 verengte die
    /// Bänder um einen Knick aber über bis zu 4 Zellen je Seite (Band-Zellen
    /// mit Deckung ≥ 0,7, Seed 1337: 12.318 gegen 12.664 bei 1,0).
    public static let ribbonMaxHalfWidthSlope = 1.0
    /// Deckkraft, unter der ein Stützpunkt als unsichtbar gilt: Bänder ohne
    /// einen einzigen Punkt darüber werden gar nicht erst emittiert.
    public static let ribbonMinimumAlpha = 0.02
    /// Größter Deckkraft-Sprung zwischen zwei benachbarten Stützpunkten eines
    /// Bands. Der Glattheits-Vertrag (`WaterRendererTests`) erlaubt 0.40 je Segment; der Deckel steht mit
    /// Abstand darunter, damit Float-Rundung ihn nicht reißt. Er SENKT nur
    /// (s. `RiverRibbonRenderer.limitAlphaSteps`): eine quer liegende
    /// Ein-Zellen-Pfütze ließ die See-Übergabe sonst in EINEM halben
    /// Zellschritt von 0.69 auf 0.25 fallen (Seed 1337, Jahr 4000, macOS).
    public static let ribbonMaxAlphaStep = 0.35
    /// Radius (Stützpunkte à ~0,5 Zellen) der Längs-Glättung der See-/Meer-
    /// Übergabe (`RiverRibbonRenderer.erodeAndSmooth`): Minimum, dann Mittel
    /// über ±1 Zelle. Eine Zentrumslinie, die an einer Uferlinie entlangläuft,
    /// wechselte vorher je Stützpunkt zwischen nass und trocken, und die
    /// Deckkraft sprang mit — Querstreifen im Band (Befund #174, Seed 1337).
    public static let ribbonHandoverSmoothSamples = 2
    /// Normierung des Strahler-Rangs für den Farbkanal (`COLOR.b` des
    /// Vertex-Vertrags, gelesen von `water.gdshader` als `v_rank`): Rang/6, auf
    /// 1 geklemmt. Ändert sich der Divisor, verschiebt sich die Tiefenfarbe
    /// ALLER Bänder — und `ribbonMinimumRank` mit.
    public static let ribbonRankDivisor = 6.0
    /// Kartografische Hierarchie: nur Zentrumslinien, die wenigstens Strahler 3
    /// erreichen, bekommen ein Band (der Rang kommt als Rang/6 im Farbkanal, 3/6
    /// = 0.5 > 0.48). Von Strahler 4 gesenkt (Aug 2026): seit der Korridor nur
    /// noch unter ECHTEN Bändern stempelt, fielen die Ordnung-3-Hauptläufe ins
    /// Zell-Raster und zeichneten sich als Treppen-Zickzack (ein 1-Zellen-
    /// Raster kann Diagonalen nicht glätten; gemessen Jahr 0/Seed 1337: 289
    /// der 1036 sichtbaren Kanäle erreichen genau Ordnung 3). Das damalige
    /// Gegenargument — „Ordnung 3 ließ im fokussierten 20k-A/B hunderte
    /// überlagerte Mäander auf der Ebene sichtbar werden" — stammt von VOR dem
    /// kanalweisen Kohärenz-Gate (`ribbonSupport*`): verknäulte Altpfade
    /// blenden heute als Einheit aus. Das 20k-A/B wurde mit Ordnung 3 neu
    /// gefahren (Aug 2026, Seed 1337, RS_STEP=20000, Ebenen-Ausschnitt
    /// RS_TARGET="-40,-20") und blieb ruhig — Bänder bei Jahr 0: 229 → 434.
    public static let ribbonMinimumRank = 0.48

    /// Wasser fließt nicht bergauf (Issue #174, Befund im Zeitraffer um Jahr
    /// 230.000: „als würden die Flüsse hochfließen, während sie einen Bogen
    /// bilden"). Ein Land-Band liegt auf dem Gelände unter seiner
    /// Zentrumslinie, und nichts hält dieses Gelände stromab fallend: die
    /// Lagrange-Linie ist nicht an die D8-Entwässerung gebunden. Seit dem
    /// Mäandergürtel (#174 B) trägt sie zudem den Abfluss als laufendes
    /// Maximum, eine abgekoppelte Linie bleibt damit breit und sichtbar.
    /// Liegt das Gelände unter dem Band um mehr als `ribbonUphillFadeStart`
    /// (Sim-Höhe) über dem tiefsten Punkt stromauf, blendet das Band aus, voll
    /// ab `ribbonUphillFadeEnd`; dort malt das Raster das echte D8-Wasser
    /// (`bandCoverage`). Die Höhen bleiben unangetastet (Vertrag
    /// `WaterRendererTests`: jede Kante auf ihrem Gelände).
    /// 0,004 = 16 m im Physik-Maßstab (Kopf von `SimConfig`), rund zwei
    /// Bankvoll-Tiefen des Hauptlaufs (`SimConfig.meanderBeltDepthPerWidth`,
    /// 8,4 m bei 1 km Breite): Kolke und Schwellen
    /// des Gürtel-Stempels bleiben sichtbar, der Bogen, der eine Talwand oder
    /// einen Hügel hinaufläuft, nicht.
    /// GEMESSEN: `docs/zielbild-measurements.md` § Flüsse laufen bergauf.
    public static let ribbonUphillFadeStart = 0.004
    /// s. `ribbonUphillFadeStart` (32 m im Physik-Maßstab).
    public static let ribbonUphillFadeEnd = 0.008

    /// Deckkraft-Faktor eines Band-Stützpunkts, dessen Gelände `rise`
    /// (Sim-Höhe) über dem tiefsten Punkt stromauf liegt: 1 bis
    /// `ribbonUphillFadeStart`, 0 ab `ribbonUphillFadeEnd`.
    @inline(__always)
    public static func ribbonUphillFade(rise: Double) -> Double {
        1 - smoothstep(ribbonUphillFadeStart, ribbonUphillFadeEnd, rise)
    }

    /// Kaskaden-Übergabe Band → Raster (Aug 2026): ein Band ist ein ruhender
    /// Wasserspiegel — an Kaskaden gibt es keinen. Ab dieser LÄNGS-Neigung
    /// (Sim-Höhe je Welt-Einheit; × heightScale 24 ≈ 26° sichtbare Neigung)
    /// blendet das Band aus, und der Raster-Deckel unter dem Band entfällt,
    /// damit das D8-Feld die Strecke malt. Grund: ein 3D-Band verliert an
    /// Steilstrecken gegen das Render-Mesh (taucht ein, ragt an Dreieckskämmen
    /// als blaue Zacken heraus — auf JEDER Gitterauflösung, gemessen im
    /// Steillauf-A/B Seed 1337, RS_TARGET="-23,41"), während die aufgemalte
    /// Textur der sichtbaren Oberfläche per Definition folgt.
    public static let cascadeSlopeLo = 0.02
    /// s. `cascadeSlopeLo` — volle Raster-Übergabe ab Lo + Span (≈ 50°
    /// sichtbar). Als Spanne notiert wie `trackMaskSpan`.
    public static let cascadeSlopeSpan = 0.03

    /// Gewicht der Kaskaden-Übergabe: 0 = ruhiger Spiegel (Band malt),
    /// 1 = Kaskade (Raster malt). BEIDE Seiten müssen dieselbe Entscheidung
    /// lesen, sonst entsteht im Übergang doppeltes Wasser oder ein Loch: das
    /// Band blendet über diese Funktion aus, und der Raster-Deckel liest seit
    /// #174 C2 genau diese Blende über die Band-Deckung (`bandCoverage`)
    /// statt einer eigenen Zell-Neigung.
    @inline(__always)
    public static func cascadeWeight(slope: Double) -> Double {
        min(1, max(0, (abs(slope) - cascadeSlopeLo) / cascadeSlopeSpan))
    }

    /// Raster-Fluss auf den Bänken des Mäandergürtels (Befund #174, Seed 1337 /
    /// Jahr 2.305, `RS_TARGET="13.8,6.8"`): auf Zellen mit Gleithang-Bank
    /// (`Terrain.barAge ≥ 0`), die höchstens so viele Zellen (Chebyshev) von
    /// einem Band (Deckung ≥ 0,3) entfernt liegen, trägt das Raster nur den
    /// Saum (`ribbonHaloIntensity`). Grund: Gürtel-Linie und D8-Entwässerung
    /// sind nicht gekoppelt (`docs/zielbild-measurements.md` § Flüsse laufen
    /// bergauf). Der D8-Lauf nimmt die Abkürzung über den Gleithang, während
    /// das Band den Bogen außen herum malt; das Raster malte die Abkürzung als
    /// zweiten Hauptlauf, 7–17 Zellen breit, mit Zellkanten-Ufer quer durch
    /// die Schlinge und eckig am Band abgeschnitten. Dort ist das Band der
    /// Fluss. Fern jedes Bands bleibt das Raster, sonst risse ein Hauptlauf
    /// ohne Band ab. GEMESSEN (Ausschnitt ±110 Zellen um den Befund, Jahr
    /// 2.305, Zeitraffer-Takt 15 J.): 8 Zellen ließ von der Abkürzung (476
    /// Zellen) 158 stehen, 16 nahm sie ganz, 32 schnitt schon den bandlosen
    /// Hauptlauf daneben an (1249 → 730 Zellen). Messreihe und Lücken im
    /// Hauptlauf: `docs/zielbild-measurements.md` § Raster-Abkürzungen im
    /// Mäandergürtel.
    public static let rasterBarBandReachCells = 16
    /// Band-Deckung, ab der eine Zentrumslinien-Zelle für
    /// `rasterBarBandReachCells` als sichtbares Band zählt (dieselbe Schwelle
    /// wie „Band" in den Messreihen).
    public static let rasterBarBandCoverage = 0.3
    /// Das Band in Reichweite muss mindestens diesen Anteil des Abflusses der
    /// Raster-Zelle tragen (MFD-Einzugsgebiet gegen Knoten-Abfluss des Laufs):
    /// nur dann ist es DERSELBE (oder ein größerer) Fluss, und ein schmales
    /// Zubringer-Band nimmt einem bandlosen Hauptlauf daneben nichts weg. Auf
    /// den Messwelten (Seeds 1337/42/20, Jahr 2.300 und 20.000) änderte der
    /// Vergleich keine Zahl; er hält die Regel bei ihrer Begründung.
    public static let rasterBarBandDischargeRatio = 0.5

    /// Abzweig (Befund des Eigners 2026-10-18, „der Fluss fließt durchgehend
    /// weiter, aber man sieht das Wasser nicht durchgehend"): verlässt ein
    /// D8-Lauf ein Band (Deckung ≥ `rasterBarBandCoverage`, ±
    /// `ribbonTrustBandClearanceCells`) und kehrt binnen so vieler Zellen
    /// nicht zu DEMSELBEN Band zurück, malt das Raster ihn wie einen
    /// getrackten Lauf, auch auf einer Gleithang-Bank, bis er ein anderes
    /// Fluss-Band erreicht oder im offenen Wasser endet; dahinter übernimmt
    /// die Kontinuitäts-Kette (`continuityFloor`). Kehrt er zurück, ist er die
    /// Abkürzung über die Bank, die `rasterBarBandReachCells` meint, und das
    /// Band malt den Fluss. Die Länge ist deren Reichweite (16 Zellen
    /// Chebyshev) quer über die Bank hin und zurück.
    public static let departureMaxCells = 2 * rasterBarBandReachCells
    /// Die Austrittszelle selbst gehört zum Abzweig, solange das Band dort
    /// weniger als so viel deckt (die auslaufende Bandkante); darunter
    /// deckelt der Korridor das Raster anteilig.
    public static let departureEdgeCoverage = 0.5

    /// Mündung in einen größeren Fluss (Befund des Eigners 2026-10-18): ein
    /// Lauf ohne offenes Wasser am Ende folgt seinem D8-Empfänger bis zu so
    /// vielen Zellen, bis er im Band eines früher gebauten (größeren) Laufs
    /// liegt, statt davor spitz auszulaufen. Die Kopplung lässt die Linie des
    /// Hauptlaufs bis `SimConfig.meanderBeltCouplingSlackCells` (4) plus halbe
    /// Gürtelbreite neben dessen D8-Zelle liegen; doppelt reicht über beides.
    public static let ribbonJoinSearchCells = 8
    /// Ab dieser Deckung des früheren Bands ist der Zubringer angekommen.
    public static let ribbonJoinCoverage = 0.5
    /// So viele Zellen läuft der Zubringer über die erste Zelle im sichtbaren
    /// Wasser des Hauptlaufs hinaus (Gremium 4, Befund 5): dort blendet er
    /// unter dessen Wasser aus, nicht schon an der Wasserlinie.
    public static let ribbonJoinOverlapCells = 2
    /// Endsegment eines Laufs, ab dem der Render es nicht mehr zeichnet
    /// (Zellen, `renderNodeCount` in SimRender): der letzte Knoten eines
    /// Zubringers ist sein Anschluss im Hauptlauf und bleibt stehen, wenn der
    /// Lauf wandert. Knotenabstand sonst ~1,5 Zellen (`meanderNodeSpacing`),
    /// das Doppelte trennt beides (Seed 7, Jahr 20.000: 168 Endsegmente über
    /// 3 Zellen, bis 12,4).
    public static let ribbonJunctionJumpCells = 3.0
    /// Wende eines Knotens, ab der der Render ihn weglässt (Kosinus des
    /// Winkels zwischen ankommendem und abgehendem Segment): −0,5 = 120°.
    /// Seed 7, Jahr 20.000: Läufe mit drei Lagen übereinander (Z-Form),
    /// Wenden bis 173°; echte Mäanderbögen wenden je Knoten um wenige Grad.
    public static let ribbonHairpinCos = -0.5
    /// Eigener Rang (Strahler/`ribbonRankDivisor`), ab dem der Rang des
    /// Anschlusses einen Lauf über `ribbonMinimumRank` hebt: Strahler 2.
    /// Kleinstarme (Strahler 1) blieben sonst als Fäden stehen (Gremium 4).
    public static let ribbonJunctionOwnRank = 2.0 / ribbonRankDivisor
    /// Anteil der Deckung eines früheren Bands, der außerhalb seines
    /// sichtbaren Wassers (Böschung, Halbbreite + ½ Zelle) verdeckt: der
    /// Zubringer blendet dort auf gut die Hälfte ab und erst im Wasser ganz
    /// aus (Gremium 4, Befund 5; voll verdeckt endete er 1–2 Zellen davor,
    /// gar nicht verdeckt stumpf auf einer Zelle).
    public static let ribbonBankOcclusion = 0.55
    /// Längste nasse Strecke eines Sees (Stützpunkte à ~0,5 Zellen), die ein
    /// Band mit Land auf beiden Seiten als Gerinne überbrückt: Kolke im
    /// Lauf, keine Seen (Gremium 3, Befund 3).
    public static let ribbonPondBridgeSamples = 8
    /// Stützpunkte (≈ 4 Zellen, wie `ribbonPondBridgeSamples`), über die das
    /// Band am Laufende auf den Rang seines Anschlusses einblendet
    /// (`RiverRibbonRenderer`, Review #248): an einem Stützpunkt sprang die
    /// Tiefenfarbe als harte Stufe.
    public static let ribbonJunctionRankRampSamples = 8


    /// Raster-Wasser an Steilwänden (Befund #174, Seed 1337 / Jahr 2.305,
    /// Schrägsicht): ab dieser SICHTBAREN Neigung (Welt-Y je Welt-Einheit,
    /// `terrain.gdshader` aus dem Höhenfeld je Pixel) blendet das Fluss-Raster
    /// aus, voll ab `rasterWallSlopeHi`. Grund: das Abfluss-Feld ist ein
    /// Zellraster, bilinear gelesen; seine Kontur reicht eine halbe Zelle über
    /// die Rinne hinaus. In der Fläche ist das eine halbe Zelle, an einer
    /// Wand aber deren ganze Höhe — das Raster malte senkrechte dunkelblaue
    /// Platten in Schluchten und unter die Abbruchkante, mit Rauten und Zacken
    /// (die Konturen einzelner Zellen, senkrecht gestreckt). Wasser steigt
    /// keine Wand hoch. Auf der Rinnensohle bleibt der Lauf: dort misst die
    /// Neigung nur das LÄNGS-Gefälle, solange es flacher als die Wand ist.
    ///
    /// Paarung: Lo == volle Kaskaden-Übergabe des Bands
    /// (`cascadeSlopeLo + cascadeSlopeSpan`, ≈ 50°) in sichtbarer Neigung —
    /// bis dahin malt das Raster die Kaskade, die das Band abgegeben hat,
    /// darüber steht Wand. Wächter: `WaterRenderTests`.
    public static let rasterWallSlopeLo = (cascadeSlopeLo + cascadeSlopeSpan) * RenderContract.heightScale
    /// s. `rasterWallSlopeLo` (≈ 62°). Im A/B-Screenshot verschwanden die
    /// Wand-Platten ab hier vollständig, die Sohle der Schlucht blieb als
    /// dünner Faden stehen.
    public static let rasterWallSlopeHi = 1.9

    /// Band-Überblende im Zeitraffer (`water.gdshader`, Main.gd
    /// `ribbon_fade`): der alte und der neue Band-Stand teilen sich die
    /// OPTISCHE DICKE statt der Pixel. Bei Blende `t` zeichnet der neue Stand
    /// mit `1 − (1 − a)^t`, der alte mit `1 − (1 − a)^(1−t)`; wo beide mit
    /// derselben Deckkraft `a` liegen, lässt das Paar zusammen genau
    /// `(1 − a)^t · (1 − a)^(1−t) = 1 − a` durch — der stehende Lauf bleibt
    /// mitten in der Blende so deckend wie ohne (lineares Mischen machte aus
    /// 0,95 dort 0,72 und pulste im Takt der Band-Bauten). Wo nur EIN Stand
    /// liegt (der Lauf ist gewandert), blendet er stetig ein bzw. aus.
    ///
    /// Vorher teilte ein Rausch-Los die Pixel komplementär zwischen den
    /// Ständen: exakte Deckkraft, aber überall dort, wo die Stände
    /// auseinanderliegen, sah man je Pixel mal den einen, mal den anderen —
    /// körnige Bandränder im Zeitraffer, an jedem gewanderten Ufer (Befund
    /// des Projekteigners, Seed 1337 / Jahr 2.305, Retina).
    ///
    /// Die Deckel-Zahl hält die optische Dicke endlich: bei `a = 1` wäre sie
    /// unendlich, ein allein liegender Stand spränge bei `t > 0` sofort auf
    /// voll. Mit 0,99 erreicht ein neuer Stand die halbe Deckkraft bei
    /// t ≈ 0,15 (ein alter verliert sie bei t ≈ 0,85); das deckende Innere
    /// eines Bands ist während der Blende 1 % durchsichtiger.
    public static let ribbonFadeOpacityCap = 0.99

    /// Deckkraft eines Band-Pixels mit eigener Deckkraft `alpha` und dem
    /// Anteil `share` an der Überblende (neuer Stand: Blende, alter: 1 −
    /// Blende); `water.gdshader` `ribbon_fade_alpha` ist dieselbe Formel.
    @inline(__always)
    public static func ribbonFadeOpacity(alpha: Double, share: Double) -> Double {
        if share >= 1 { return alpha }
        let a = min(max(alpha, 0), ribbonFadeOpacityCap)
        return 1 - pow(1 - a, max(share, 0))
    }

    /// Kohärenz-Fenster eines ganzen Bands: gemittelte Track-Maske über den
    /// Kanal (`corridorMask`, abfluss-gewichtet). Darunter ist die Zentrumslinie
    /// verwaist/verknäult und das Band blendet als EINHEIT aus — lokale
    /// Raster-Spitzen als Alpha zu übernehmen erzeugte isolierte Dreiecksfächer.
    public static let ribbonSupportLo = 0.35
    /// s. `ribbonSupportLo` (Spanne, s. Begründung bei `trackMaskSpan`).
    public static let ribbonSupportSpan = 0.3

    /// Abfluss-Vertrauen (Issue #174, Paket C Teil 2): ab diesem Abfluss (in
    /// Vielfachen des Referenz-Abflusses `SimConfig.renderMinCells`) braucht
    /// ein Band die Stream-Map-Stütze nicht mehr, ab `ribbonTrustHiReferences`
    /// gar nicht. Die Stütze filtert verwaiste Zentrumslinien; ein Lauf mit
    /// so viel Abfluss ist nicht verwaist — seit dem Gürtel (Paket B) liest
    /// die Sim den Abfluss je Knoten frisch aus dem Einzugsgebiet unter ihm
    /// (`Terrain.refreshBeltDischarge`), eine verlassene Linie fällt also auf
    /// wenige Zellen. GEMESSEN (Jahr 20.000, Hauptlauf per D8):
    /// die Stream-Map trackt die großen Läufe der neuen Großform kaum (Stütze
    /// 0,09–0,35 bei bis zu 26.000 Zellen Abfluss), auf Seed 20 fiel der ganze
    /// Hauptlauf weg (0 % Band, 85 % Lücke), auf Seed 42 die Hälfte.
    /// Gilt auch für das Raster (`WaterFieldRenderer`, Track-Maske), sonst
    /// blieb die Lücke dort, wo der Hauptlauf keine Zentrumslinie hat — dort
    /// aber nur in den Lücken des Bands (`ribbonTrustBandClearanceCells`).
    /// GEMESSEN (Seeds 1337/42/20, Lücke im Hauptlauf in %, in Klammern
    /// Band-Zellen ohne großen D8-Lauf in 3 Zellen, Gegenprobe Doppelwasser):
    /// ohne Vertrauen 5,6/50,3/85,2 (10,6/10,8/11,5); 6×…16× 3,0/27,4/16,6;
    /// 3×…10× 3,0/19,6/6,9 (10,2/14,2/13,5); 2×…8× 3,0/18,7/3,9. 3×…10×
    /// nimmt den Großteil der Lücken und malt weniger zusätzliche Läufe als
    /// 2×…8× (Band-Zellen Seed 1337: 14.166 ohne, 18.123 mit 3×, ~19.900 mit
    /// 2× — „zu viele Flüsse" war eine frühere Klage). Den Strahler-Rang
    /// braucht auch ein vertrauter Lauf: eine Ausnahme davon änderte keine
    /// Lücke (gemessen) und hätte den Wächter in `river_ribbons.gd`
    /// aufgeweicht. Messreihe: `docs/river-belt-render-measurements.md`.
    public static let ribbonTrustLoReferences = 3.0
    /// s. `ribbonTrustLoReferences`.
    public static let ribbonTrustHiReferences = 10.0

    /// 0 … 1: wie weit ein Band-Stützpunkt mit diesem Abfluss ohne
    /// Stream-Map-Stütze sichtbar bleibt.
    @inline(__always)
    public static func ribbonTrust(dischargeCells: Double, referenceCells: Double) -> Double {
        guard referenceCells > 0, dischargeCells.isFinite else { return 0 }
        return smoothstep(ribbonTrustLoReferences * referenceCells,
                          ribbonTrustHiReferences * referenceCells, dischargeCells)
    }

    /// Das Abfluss-Vertrauen im RASTER gilt nur in den Lücken des Bands: es
    /// wird mit (1 − größte Band-Deckung im Quadrat ±diesem Abstand, in
    /// Zellen) gewichtet. Ohne die Schranke malte das Raster jeden großen
    /// D8-Lauf voll, auch dort, wo ein Band ihn schon trägt: D8-Pfad und
    /// Zentrumslinie liegen bis zu einigen Zellen auseinander, und neben bzw.
    /// unter dem glatten Band stand die D8-Treppe als zweites Wasser (Review
    /// #181, Draufsicht Seed 42, Jahr 20.000). Anteilig statt binär: wo das
    /// Band an Kaskaden oder Enden ausblendet, kehrt das Vertrauen zurück.
    /// GEMESSEN (Seeds 1337/42/20, Jahr 20.000, zusammen mit dem Raster-Deckel
    /// ohne eigene Kaskaden-Ausnahme in `WaterFieldRenderer`; Lücke im
    /// Hauptlauf in %, Raster-Fluss unter Band-Deckung ≥ 0,7 in %, Raster-Fluss
    /// ohne Band in ±3 Zellen eines Bands in Zellen):
    ///   vorher       3,0/19,6/6,9 | 37,9/32,0/26,9 | 1295/677/651
    ///   0 Zellen     3,0/19,6/6,9 | 11,8/9,3/10,4  | 901/508/439
    ///   1 Zelle      3,0/19,6/6,9 | 11,6/8,8/10,0  | 863/480/427
    ///   2 Zellen     3,0/19,8/6,9 | 11,5/8,2/9,6   | 827/408/398
    ///   4 Zellen     3,3/25,7/8,7 | 11,2/7,6/9,2   | 706/261/326
    /// 1 Zelle ist der größte Abstand ohne neue Lücke: ab 2 Zellen nimmt die
    /// Schranke dem Raster auch Strecken hinter einem Bandende, die das Band
    /// nicht mehr malt. Den Großteil des Doppelwassers nimmt der Deckel.
    /// Messreihe: `docs/river-belt-render-measurements.md` §C.
    public static let ribbonTrustBandClearanceCells = 1

    // MARK: Einwachsen und Versiegen im Zeitraffer (Befund Punkt 50, #174)

    /// Die Kopplung Gürtel ↔ D8 (`SimConfig.meanderBeltCouplingYears`, 1000
    /// Jahre) setzt ALLE Läufe zugleich neu: neue Arme, Avulsionen, verlassene
    /// Strecken. Ohne Übergang erschienen und verschwanden die Bänder im
    /// Kopplungstakt auf voller Breite (gemessen um Jahr 21.000, Seed 1337:
    /// Bandwechsel 4–5×, Wald 11–18× eines normalen Band-Baus; der Eigner bei
    /// 30 und 60 J./Sek.: „in einer Sekunde sieht der Fluss so aus und in der
    /// anderen komplett anders"). Beide Übergänge laufen in SIM-Jahren, nicht
    /// in Sekunden: in jedem Zeitraffer-Tempo sieht derselbe Vorgang gleich
    /// aus, nur schneller oder langsamer, und ein Sprung über viele Jahre
    /// zeigt den fertigen Zustand.
    ///
    /// Ein neuer Arm (Knoten mit `RiverChannel.born` nach der Kopplung) wächst
    /// über so viele Sim-Jahre von einer dünnen Rinne auf volle Breite und
    /// Deckkraft; bei 60 J./Sek. sind das 3 s, bei 10 J./Sek. 18 s. Wo der
    /// vorige Band-Bau schon ein ausgewachsenes Band hatte, gilt der Knoten
    /// als ausgewachsen: kleine Nachsetzungen der Kopplung neben dem alten
    /// Lauf dürfen keinen Engpass in einen fertigen Fluss schnüren.
    public static let ribbonGrowYears = 180.0
    /// Breite eines frisch eingesetzten Arms relativ zur vollen Breite. Die
    /// Deckkraft beginnt bei 0, und der Shader verengt das Band mit ihr
    /// ohnehin (`water.gdshader`, `presence`); der Rest Breite hält die
    /// Bandgeometrie sauber, solange sie noch unsichtbar ist.
    public static let ribbonGrowMinWidth = 0.2
    /// Deckung des vorigen Band-Baus, unter der ein Stück nach einer Kopplung
    /// als bisher unsichtbar gilt und einwächst, auch wenn sein Knoten
    /// übernommen ist (die Kopplung setzt die Läufe neu zusammen, Rang und
    /// Kohärenz hängen am ganzen Lauf). Klein: ein schon sichtbares, nur
    /// schwach deckendes Band soll nicht noch einmal einwachsen.
    public static let ribbonGrowVisibleCoverage = 0.05
    /// Breitenfaktor zur Ausbildung `growth`; ausgewachsen GENAU 1, damit ein
    /// ausgewachsener Arm bit-gleich zu einem ohne Geburtsjahr baut.
    public static func ribbonGrowWidth(_ growth: Double) -> Double {
        growth >= 1 ? 1 : ribbonGrowMinWidth + (1 - ribbonGrowMinWidth) * max(0, growth)
    }
    /// Anteil der vollen Ausbildung nach `age` Sim-Jahren (0 … 1). `age`
    /// nicht endlich (`born` = −∞, schon immer da) → 1.
    public static func ribbonGrowth(ageYears age: Double) -> Double {
        guard age.isFinite else { return age > 0 ? 1 : 0 }
        return smoothstep(0, ribbonGrowYears, age)
    }
    /// Ein verlassener Arm (Strecke des Band-Baus VOR der Kopplung, die der
    /// Bau danach nicht mehr deckt) versiegt über so viele Sim-Jahre: das
    /// alte Band bleibt liegen und blendet aus, verdeckt von jedem heutigen
    /// Band. Kürzer als das Einwachsen: der neue Arm übernimmt das Wasser,
    /// der alte soll nicht als zweiter Fluss danebenstehen.
    public static let ribbonGhostYears = 150.0
    /// Deckkraft-Faktor eines versiegenden Arms nach `age` Sim-Jahren.
    public static func ribbonGhostFade(ageYears age: Double) -> Double {
        guard age.isFinite else { return age > 0 ? 0 : 1 }
        return 1 - smoothstep(0, ribbonGhostYears, age)
    }

    // MARK: Altarm-Filter (gemeinsam für Geometrie und Raster-Stempel)

    // Beide Pfade müssen DIESELBEN Schleifen meinen: im Geometrie-Modus nimmt
    // das Wasserfeld genau die Zellen aus dem See-Kanal, die die Geometrie malt
    // — driften die Filter, entsteht doppeltes Wasser oder ein Loch.

    /// Nur substanzielle Schleifen sind Altarme; die Migration schnürt auch
    /// kleine Schlingen ab, die als Blobs die Ebenen sprenkeln.
    ///
    /// 10 → 20 (Aug 2026, User: „Altarm-Teppich"): bei `meanderNodeSpacing`
    /// 1.5 Zellen ist eine 10-Knoten-Schleife ~15 Zellen Bogen ≈ 2.3
    /// Welt-Einheiten — kaum länger als das Band breit ist, also ein Kringel,
    /// keine Schleife. GEMESSEN (Seed 1337, Jahr 20 000, n = 832): von 5946
    /// Altarmen erreichen 1322 zehn Knoten, aber nur **204** zwanzig, 40
    /// dreißig, 2 fünfzig. Die 1118 dazwischen waren der Teppich.
    public static let oxbowMinimumNodes = 20
    /// Die Cutoff-Enden (Hals) liegen eng beieinander — ungetrimmt schlösse sich
    /// der Altarm zu einem unnatürlichen Wasserring.
    public static let oxbowMaximumTrimmedNodes = 3
    /// Knoten, über die die Deckkraft an den Bogen-Enden einblendet.
    public static let oxbowEndFadeSteps = 3.0
    /// Deckkraft eines frischen Altarms (blendet über `oxbowVisibleYears` aus).
    public static let oxbowMaximumOpacity = 0.7

    /// Sicht-Horizont eines Altarms als offene Wasserfläche (Jahre).
    ///
    /// Getrennt von `SimConfig.oxbowMaxAge` (25 000 = wann er aus der
    /// Mäander-LISTE fällt) und bewusst viel kürzer: die Liste ist Sim-Zustand
    /// für die Bett-Verlandung (`oxbowFillYears` = 5500), die Sichtbarkeit ist
    /// Optik. Ein Altarm ist nur solange offenes Wasser, wie sein Bett noch
    /// nicht zugesedimentet ist — mit dem Listen-Alter als Blende blieben
    /// Altarme 25 000 Jahre als glänzende Flächen stehen und akkumulierten zum
    /// Teppich. GEMESSEN (Seed 1337, Jahr 20 000): von 1322 gemalten Altarmen
    /// sind 466 jünger als 6000 Jahre, 249 jünger als 3000, 102 jünger als
    /// 1000. Zusammen mit `oxbowMinimumNodes` = 20 bleiben ~70 statt 1322.
    ///
    /// An `oxbowFillYears` orientiert (Bett verlandet exponentiell mit τ = 5500
    /// → nach 6000 Jahren ist das Defizit auf ~1/e abgebaut): die Fläche
    /// verschwindet, wenn die Senke weg ist, nicht vorher.
    public static let oxbowVisibleYears = 6000.0

    /// Deckel der Band-Halbbreite am lokalen KRÜMMUNGSRADIUS der Zentrumslinie
    /// (Anteil des Radius, in denselben Einheiten — Zellen).
    ///
    /// Ein Band ist eine extrudierte Polylinie: wird es breiter als der Radius
    /// der Kurve, auf der es liegt, überschlagen sich seine Quads an der
    /// Kurveninnenseite. Sichtbar wurde das als FÄCHER spitzer Dreiecke in der
    /// Tiefebene, wo die Läufe am engsten mäandern (User: „das Wasser der
    /// Flüsse besteht teilweise aus hässlichen Dreiecken"; A/B-belegt gegen
    /// `RS_DIAG_RIBBON=norivers`, Seed 1337 / Jahr 20 000). Die Zentrumslinie
    /// ist Catmull-Rom-geglättet, ihre Stützpunkte stehen aber nur
    /// `meanderNodeSpacing` = 1.5 Zellen auseinander, während die Halbbreite
    /// bis `ribbonHalfWidthCapCells` = 3.2 Zellen geht — die Faltung ist damit
    /// die Regel, nicht der Ausnahmefall.
    ///
    /// 0.5 = das Band darf höchstens so breit wie sein Krümmungsradius werden
    /// (Halbbreite ≤ r/2). Das ist zugleich die konservative Seite der
    /// Naturbeobachtung: bei Leopold/Wolman liegt der Krümmungsradius eines
    /// Mäanders bei 2–3 Gerinne-BREITEN, hier fordern wir nur ≥ 1.
    public static let ribbonCurvatureWidthFactor = 0.5

    /// Suchweite der Mündungs-Verlängerung (Zellen). Reicht das Wasser nicht so
    /// weit, endet der Lauf im Land (Versickerung/Trockental) und bekommt seinen
    /// weichen Enden-Taper statt einer Mündung. Vorher 8: seit dem Delta
    /// (Issue #174, Punkt 26) läuft ein Fluss oft über seine junge Deltaebene,
    /// bevor er das Meer erreicht; die Zentrumslinie des Gürtels endet an der
    /// alten Küste. Mit 8 lief das Band dort spitz aus, und das D8-Raster
    /// malte den Rest des Laufs als breite dunkle Flecken über die Ebene.
    public static let mouthSearchCells = 16
    /// Deckkraft-Halt vor der Mündung (Zellen Bogenlänge vor dem letzten
    /// Landpunkt): darüber fällt die Deckkraft eines Bands, das ins Wasser
    /// mündet, stromab nicht mehr (laufendes Maximum). Die Deckkraft kommt aus
    /// dem Abfluss-Vertrauen der Stream-Map, und die Tropfen folgen dem Lauf
    /// kurz vor der Küste schlechter (Sperre im Gürtelbett, Eintritt ins Meer).
    /// Ein Lauf, dessen D8-Kette im Wasser endet, führt dort aber sicher
    /// Wasser. Gemessen (Produktion, Seed 1337 nach Einlauf + 1000 Jahre): an
    /// 2 von 12 Mündungen lag die Deckkraft am letzten Landpunkt bei 0,59 /
    /// 0,74 statt 0,79 / 0,93 stromauf, auf Linux an 2 von 14.
    public static let mouthAlphaHoldCells = 5.0

    // MARK: Raster-Feld: Track-Maske, Abstufung, Verbreiterung

    // Der dendritische Teil des Wassers (alles unterhalb der Mäander-Entitäten)
    // entsteht als Raster: Stream-Map × MFD-Abfluss → Intensität → Verbreiterung.
    // Die Zahlen standen bis #51 als Literale in `SimNode.waterFieldBytes` und
    // waren damit nur mit einem ~20-Minuten-Build prüfbar; hier sind sie
    // headless gepinnt (`SimCoreTests/WaterRenderTests.swift`).

    /// Ponding-Toleranz des Abfluss-Stempels: über echten Wasserflächen malt der
    /// See-Kanal, das Fluss-Feld hält sich an nahezu ungeflutete Zellen.
    public static let streamPondTolerance = 0.01

    /// Track-Maske (Stream-Map = zeitgemittelte Tropfenpfade): unter `trackMaskLo`
    /// bleibt eine Zelle trocken, ab `trackMaskLo + trackMaskSpan` zählt sie voll.
    /// Von 0.12..0.35 angehoben: Zufallspfad-Speckle bleibt drunter, konsistente
    /// Läufe drüber.
    public static let trackMaskLo = 0.18
    /// Spanne der Track-Maske (Obergrenze = `trackMaskLo + trackMaskSpan` = 0.42).
    /// Als SPANNE notiert, nicht als Obergrenze: `0.42 − 0.18` ist in Double
    /// nicht exakt `0.24`, ein aus lo/hi berechneter Divisor würde das Feld also
    /// gegenüber dem Stand vor #51 verschieben (wie `lakeDepthSpan`).
    public static let trackMaskSpan = 0.24
    /// Grundanteil, den eine Zelle trägt, sobald sie die Track-Maske überhaupt
    /// passiert — der Rest skaliert linear mit der Maske.
    public static let trackWeightFloor = 0.35
    /// s. `trackWeightFloor`.
    public static let trackWeightSpan = 0.65

    /// Abstufung der Fluss-Intensität mit dem Abfluss (Breiten-/Farbhierarchie):
    /// `min(1, base + log(q/creek + 1) / divisor)`.
    public static let streamIntensityBase = 0.4
    /// s. `streamIntensityBase`.
    public static let streamIntensityLogDivisor = 4.0

    /// Track-Maske einer Zelle aus ihrem Stream-Map-Wert.
    @inline(__always)
    public static func trackMask(streamMap: Double) -> Double {
        min(1, max(0, (streamMap - trackMaskLo) / trackMaskSpan))
    }

    /// Gewicht der Track-Maske auf die Intensität (nie ganz 0: eine Zelle, die
    /// die Maske passiert, ist ein echter Lauf). NaN oder negative Maskenwerte
    /// fallen defensiv auf den Bodenwert, +∞ wird auf 1.0 geklemmt.
    @inline(__always)
    public static func trackWeight(mask: Double) -> Double {
        trackWeightFloor + trackWeightSpan * min(1, max(0, mask))
    }

    /// Intensität des Fluss-Kanals aus dem Abfluss (Zellen Einzugsgebiet),
    /// bezogen auf die Render-Schwelle `creekCells` (= `SimConfig.renderMinCells`).
    ///
    /// Der Abfluss wird wie bei den Geschwister-Funktionen selbst geklemmt: ohne
    /// `max(…, 0)` liefert `log` unter `−creekCells` NaN, und ein solcher Wert
    /// wanderte als Byte ins Wasserfeld. Der heutige Aufrufer filtert vorher
    /// (`cu < creek → continue`) — die Klemme hält den Vertrag aber auch für den
    /// nächsten.
    @inline(__always)
    public static func streamIntensity(dischargeCells: Double, creekCells: Double) -> Double {
        guard creekCells > 0 else { return streamIntensityBase }
        return min(1, streamIntensityBase
                      + log(max(0, dischargeCells) / creekCells + 1) / streamIntensityLogDivisor)
    }

    /// Kontinuität: die Intensität wird dem D8-Empfänger entlang bergab
    /// propagiert und verliert je Zelle diesen Betrag — ohne den Pass zerfielen
    /// gealterte Läufe zu Punktketten, wo die Track-Maske Lücken lässt.
    public static let continuityDecayPerCell = 0.015
    /// Boden-Intensität der Kette: der Abfall wird hierauf GEKLEMMT und die
    /// Kette läuft bis zum offenen Wasser durch — vorher ENDETE sie an dieser
    /// Grenze, womit eine Quelle knapp über dem Boden nur ≈ 7 Zellen weit trug
    /// und sichtbare Läufe abrissen („kein zusammenhängender Lauf"). Muss über
    /// `riverMaskLo` bleiben, sonst wird die garantierte Kette unsichtbar.
    /// Quellen UNTER dem Boden propagieren nicht (kein Speckle-Verstärker).
    public static let continuityFloor = 0.3

    // Abfluss-Modulation der kosmetischen Shader-Rinnen (Detail-Layer im
    // terrain.gdshader): der Layer allein degeneriert auf der gealterten Welt
    // zu einem uniformen Tapeten-Muster, weil er nirgends an echte Struktur
    // gebunden ist (Nutzer-Abnahme 2026-09-02, PR #106). Das R8-Feld
    // `WaterFieldRenderer.flowDetailField` trägt deshalb die log-normierte
    // MFD-Abflussdichte UNTERHALB der Sichtbarkeits-Schwelle des Wassers, und
    // der Shader konzentriert seine Rinnen dort, wo Wasser wirklich abfließt.

    /// Untergrenze (Zellen Einzugsgebiet): darunter bleibt das Feld 0 —
    /// Einzelzellen-Abfluss ist Rauschen, keine Rinne.
    public static let flowDetailFloorCells = 3.0
    /// Stärke-Fenster der Shader-Modulation: `mix(lo, hi, flow)` auf
    /// `detail_strength`. Abseits der Abflussbahnen sinkt das Detail unter den
    /// bisherigen Uniform-Look, in den Bahnen bündelt es sich. Der Shader
    /// liest beide als `water_flow_detail_gain_lo/hi` über das
    /// Kalibrier-Register (#262).
    public static let flowDetailGainLo = 0.3
    /// s. `flowDetailGainLo`.
    public static let flowDetailGainHi = 1.8

    /// Intensität des Abfluss-Felds fürs Shader-Detail: 0 unter
    /// `flowDetailFloorCells`, log-normiert bis 1 an der Render-Schwelle
    /// `creekCells` (= `SimConfig.renderMinCells`) — ab dort malt das sichtbare
    /// Wasser selbst, das Detail muss nicht weiter wachsen.
    @inline(__always)
    public static func flowDetailIntensity(dischargeCells: Double, creekCells: Double) -> Double {
        guard dischargeCells > flowDetailFloorCells else { return 0 }
        // Konstante zuerst: fängt NaN/nicht-endliche Werte in creekCells ab
        // (in Swift liefert max(c, .nan) die Konstante c, während max(.nan, c) NaN propagieren würde).
        let ceiling = max(flowDetailFloorCells * 2, creekCells)
        return min(1, max(0, log(dischargeCells / flowDetailFloorCells)
                             / log(ceiling / flowDetailFloorCells)))
    }

    /// Intensitäts-Stützstellen der Verbreiterung: die erste lässt Bäche
    /// fadendünn, die zweite trennt mittlere und kräftige Läufe. Der alte
    /// A/B-Arm nutzt sie als Schwellen seiner zwei Diamant-Dilatationen.
    public static let widenThresholds = [0.55, 0.8]
    /// Intensitäts-Verlust je Zelle Abstand vom Scheiben-Mittelpunkt;
    /// im alten A/B-Arm je Dilatations-Schritt.
    public static let widenFalloff = 0.09
    /// Feste, symmetrische Wasserspiegel-Toleranz der Verbreiterung:
    /// Zielbett und Quell-Spiegel dürfen höchstens so weit auseinanderliegen.
    /// Sie wächst NICHT mit dem Abstand. Sonst würden niedrige Mittelbänke
    /// und Zellen unter Geländestufen wieder nass (Wächter in RiverWideningTests).
    public static let widenBarTolerance = 0.004

    // MARK: Verbreiterung als Scheibe (Issue #174, „Kästen")
    //
    // BEFUND (Seeds 1337/42/20, Jahr 20.000, `docs/geometry-water-measurements.md`
    // § H): die dunklen, geraden „Kästen" im Tiefland sind KEINE Seen, Altarme
    // oder Gürtel-Stempel, sondern der Raster-Fluss großer Läufe ohne Band
    // (Verteiler der Hauptläufe auf der Küstenebene, Abkürzungen durch Mäander-
    // Hälse). Ihre Form macht die Verbreiterung: eine Diamant-Dilatation
    // (4er-Nachbarschaft, zwei Pässe) um einen D8/MFD-Pfad, der auf Ebenen
    // zellgerade läuft. Ergebnis: gleichbreite Streifen mit geraden Kanten,
    // stumpfen Enden und Achs-/45°-Ecken, so breit wie der Hauptlauf und dunkler
    // als er. Die Messreihe trennt Raster-Fluss, Seen und Bänder, statt
    // dunkles Wasser pauschal als Artefakt zu behandeln.
    //
    // Statt zweier Stufen-Pässe stempelt jetzt jede kräftige Linienzelle eine
    // SCHEIBE (rund statt Diamant) mit einem Radius, der stetig mit der
    // Intensität wächst (Kopf der Linie läuft spitz aus statt stumpf zu
    // beginnen), mit Breiten-Rauschen und einem Versatz des Mittelpunkts
    // (statische Formvariation ohne Änderung der Drainage). Die Schwellen und das Gefälle oben bleiben
    // die Kalibrierung: `widenThresholds[0]` ist der Beginn der Verbreiterung
    // (Bäche bleiben fadendünn), `widenFalloff` der Intensitätsverlust je Zelle
    // Abstand, `widenBarTolerance` die Wasserspiegel-Toleranz (Bank-Schranke).

    /// Radius (Zellen) einer Linienzelle knapp über `widenThresholds[0]` — der
    /// alte Pass 1 reichte eine Zelle weit, ein Bach über der Render-Schwelle
    /// blieb damit gut drei Zellen breit.
    public static let widenRadiusAtFirstThreshold = 1.0
    /// Radius (Zellen) bei `widenThresholds[1]` (alt: Pass 2 beginnt hier).
    public static let widenRadiusAtSecondThreshold = 1.1
    /// Radius (Zellen) bei Intensität 1 (alt: zwei Zellen).
    public static let widenRadiusFull = 1.35
    /// Breite (Zellen) der Schulter hinter dem Kern der Scheibe: der Wert fällt dort
    /// linear von der Kern-Intensität auf 0.
    public static let widenShoulderCells = 1.0
    /// Relative Schwankung des Radius entlang des Laufs (± Anteil).
    public static let widenWidthJitter = 0.4
    /// Wellenlänge (Zellen) von Breiten-Rauschen und Versatz.
    public static let widenWavelengthCells = 12.0
    /// Versatz des Scheiben-Mittelpunkts in Vielfachen des Grundradius.
    public static let widenWanderRadii = 2.4
    /// Halbe Kantenlänge (Zellen) des Fensters, in dem die Dichte kräftiger Zellen
    /// gezählt wird (Fenster 7 × 7).
    public static let widenCrowdCells = 3
    /// Anteil kräftiger Zellen im Fenster, ab dem der Radius zu schrumpfen beginnt
    /// (eine einzelne Linie belegt rund 7 von 49 Zellen, also 0,15)…
    public static let widenCrowdLo = 0.2
    /// … und bei dem er seinen kleinsten Anteil erreicht (Flächenabfluss).
    public static let widenCrowdHi = 0.5
    /// Kleinster Radius-Anteil im dichten Flächenabfluss.
    public static let widenCrowdMinimum = 0.55

    /// Radius-Anteil für den Anteil `share` kräftiger Zellen im Fenster: 1 für eine
    /// einzelne Linie, linear bis `widenCrowdMinimum` im dichten Abfluss.
    @inline(__always)
    public static func widenCrowdFactor(share: Double) -> Double {
        let u = min(1, max(0, (share - widenCrowdLo) / (widenCrowdHi - widenCrowdLo)))
        return 1 - (1 - widenCrowdMinimum) * u
    }

    /// Länge (Zellen) der Verjüngung am Kopf eines Laufs: die ersten Zellen hinter
    /// dem Anfang tragen nur einen Bruchteil des Radius, ein Lauf beginnt spitz
    /// statt als stumpfer Kasten.
    public static let widenHeadTaperCells = 6

    /// Anteil des Radius an einer Linienzelle, hinter der `upstreamCells` kräftige
    /// Zellen stromauf liegen (0 am Kopf, 1 ab `widenHeadTaperCells`). Am Kopf bleibt
    /// ein Rest, damit die Linie dort nicht abreißt.
    @inline(__always)
    public static func widenHeadTaper(upstreamCells: Int) -> Double {
        let u = min(1, Double(upstreamCells) / Double(max(1, widenHeadTaperCells)))
        return 0.35 + 0.65 * u
    }

    /// Radius der Scheibe einer Linienzelle mit Intensität `s`: 0 bis
    /// `widenThresholds[0]` (keine Verbreiterung), darüber stückweise linear und
    /// monoton durch die drei Radien oben.
    @inline(__always)
    public static func widenRadius(intensity s: Double) -> Double {
        let t0 = widenThresholds[0], t1 = widenThresholds[1]
        if !(s > t0) { return 0 }
        if s <= t1 {
            return widenRadiusAtFirstThreshold
                + (widenRadiusAtSecondThreshold - widenRadiusAtFirstThreshold) * (s - t0) / (t1 - t0)
        }
        let u = min(1, (s - t1) / (1 - t1))
        return widenRadiusAtSecondThreshold + (widenRadiusFull - widenRadiusAtSecondThreshold) * u
    }

    /// Track-Maske des gestempelten Mäander-Korridors: wo dem gestempelten Bett
    /// real kein Wasser folgt (verwaiste/verknäulte Linien), verblasst der
    /// Stempel, statt voll zu leuchten. Eigenes, tieferes Fenster als
    /// `trackMask` — der Korridor IST per Definition ein echter Lauf.
    public static let corridorTrackLo = 0.1
    /// s. `corridorTrackLo` (Spanne, s. Begründung bei `trackMaskSpan`).
    public static let corridorTrackSpan = 0.2
    /// s. `trackWeightFloor` — für den Korridor.
    public static let corridorWeightFloor = 0.3
    /// s. `corridorWeightFloor`.
    public static let corridorWeightSpan = 0.7

    /// Track-Maske des Korridor-Stempels.
    @inline(__always)
    public static func corridorMask(streamMap: Double) -> Double {
        min(1, max(0, (streamMap - corridorTrackLo) / corridorTrackSpan))
    }

    /// Gewicht der Korridor-Maske auf die Stempel-Intensität. NaN oder negative
    /// Maskenwerte fallen defensiv auf den Bodenwert, +∞ wird auf 1.0 geklemmt.
    @inline(__always)
    public static func corridorWeight(mask: Double) -> Double {
        corridorWeightFloor + corridorWeightSpan * min(1, max(0, mask))
    }

    // MARK: Legacy-Stempelpfad (`RS_WATER_STAMP`, A/B-Vergleich)

    // Ohne Band-Geometrie malt das Wasserfeld die Mäander selbst. Der Pfad ist
    // seit #34 nicht mehr Standard, aber der einzige A/B-Vergleich gegen die
    // Geometrie — seine Kalibrierung gehört deshalb genauso in den Vertrag.

    /// Halbbreite (Zellen) des Mäander-Stempels: `base + log(q/creek + 1)/divisor`,
    /// gedeckelt auf `stampHalfWidthCapCells`. Der Deckel war 3 — über 10k+ Jahre
    /// verknäulen die migrierten Linien auf den Ebenen, breite Stempel machten
    /// aus den Knäueln blaue Blob-Felder („zu viele Flüsse").
    public static let stampHalfWidthBase = 0.3
    /// s. `stampHalfWidthBase`.
    public static let stampHalfWidthLogDivisor = 2.6
    /// s. `stampHalfWidthBase`.
    public static let stampHalfWidthCapCells = 1.0
    /// Intensität des Mäander-Stempels (Abstufung wie beim Abfluss-Feld, nur
    /// höherer Sockel: eine Zentrumslinie IST ein Fluss).
    public static let stampIntensityBase = 0.6
    /// s. `stampIntensityBase`.
    public static let stampIntensityLogDivisor = 4.0

    /// Halbbreite (Zellen) des Mäander-Stempels aus dem Abfluss. Der Abfluss ist
    /// hier auf ≥ 1 Zelle geklemmt: der Stempel folgt einer Zentrumslinie, und
    /// die trägt auch am Oberlauf-Ende noch Wasser. Nicht-endliche (NaN) Abflüsse
    /// oder ungültige Schwellen (creekCells ≤ 0 oder NaN) fallen defensiv auf die
    /// Basis-Halbbreite; unendlicher Abfluss sättigt auf den Deckel (`stampHalfWidthCapCells`).
    @inline(__always)
    public static func stampHalfWidthCells(dischargeCells: Double, creekCells: Double) -> Double {
        guard creekCells > 0, !dischargeCells.isNaN else { return stampHalfWidthBase }
        return min(stampHalfWidthCapCells,
                   max(0.0,
                       stampHalfWidthBase
                       + log(max(1.0, dischargeCells) / creekCells + 1) / stampHalfWidthLogDivisor))
    }

    /// Intensität des Mäander-Stempels aus dem Abfluss (Klemmung s. o.). Nicht-endliche
    /// (NaN) Abflüsse oder ungültige Schwellen (creekCells ≤ 0 oder NaN) fallen defensiv
    /// auf die Basis-Intensität; unendlicher Abfluss sättigt auf 1.0.
    @inline(__always)
    public static func stampIntensity(dischargeCells: Double, creekCells: Double) -> Double {
        guard creekCells > 0, !dischargeCells.isNaN else { return stampIntensityBase }
        return min(1.0, max(0.0, stampIntensityBase
                                 + log(max(1.0, dischargeCells) / creekCells + 1) / stampIntensityLogDivisor))
    }

    // MARK: Gemeinsame Wasser-Optik aller drei Shader (Issue #51)

    // `terrain.gdshader` (Raster-Wasser), `water.gdshader` (Band-Geometrie) und
    // `ocean.gdshader` malen DASSELBE Wasser. Fresnel, Spiegelung und
    // Glanz müssen zusammenfallen, sonst zerfallen Mündung und Küste sichtbar in
    // verschiedene Materialien. Die Werte reisen als `water_*`-Uniforms über die
    // Brücke (Gruppe `water` im `SimRender.CalibrationRegistry`, #213); `WaterRenderTests` pinnt als
    // Struktur, welche Shader welche Uniforms lesen. Seicht/Tief-Farbe und
    // Strömungs-Schimmer gelten seit #155 nur fürs Binnenwasser: das Meer färbt
    // nach der Schelf-Tiefe (s. „Offenes Meer" unten), die abgenommene
    // Flusstal-Studie hat den Farbsprung an der Mündung so bestätigt.

    // Spiegelung statt Farbe (Befund #174 „See bei flachem Blick milchig",
    // Messung `docs/zielbild-measurements.md` § Fels und Wasser): bis dahin
    // mischten alle drei Shader eine feste Himmelsfarbe (0,62/0,70/0,76) mit
    // bis zu 55 % IN DIE ALBEDO, zusätzlich zu Godots eigener Spiegelung der
    // Umgebung (SPECULAR bis 1,0 bei streifendem Blick, also F0 = 0,16). Die
    // Sonne beleuchtete diese „Spiegelung" wie Farbe; bei flachem Blick lag
    // jede Wasserfläche als heller, kontrastloser Film da, der von der Wellung
    // nichts zeigte. Jetzt spiegelt allein Godot (SPECULAR/ROUGHNESS gegen
    // den Himmel), und der Wasserkörper tritt mit dem Fresnel-Anteil zurück
    // (`× (1 − fresnel)`; Godot dämpft die diffuse Albedo nicht selbst).

    /// Farbe seichten Wassers (das Bett scheint grünlich getrübt durch).
    /// Mit #174 dunkler (vorher 0,18/0,37/0,42, linear): Wasser schluckt
    /// Licht, die Helligkeit trägt die Spiegelung.
    ///
    /// Look-Iteration 14: grünlich-satter Petrol-Ton (vorher 0,06/0,17/0,18).
    /// Bläulicher (0,035/0,15/0,17, Tief 0,005/0,042/0,072, Riffel
    /// 0,08/0,19/0,21) urteilte der Bewerter in `diorama` nur GLEICH zu keep4
    /// (A 0 B 6 GLEICH 3), mit diesem Ton B (A 0 B 8 GLEICH 1). Danach eine
    /// Spur dunkler (0,05/0,19/0,15, Riffel 0,075/0,18/0,15, Riffel-Tiefe
    /// 0,4): die A-Stimmen lasen das Wasser in `diorama` als „heller türkis,
    /// durchscheinendes Bett“.
    public static let waterShallowColor = (r: 0.04, g: 0.16, b: 0.14)
    /// Farbe tiefen Wassers (opak, dunkel blaugrün; vorher 0,03/0,12/0,26,
    /// das las sich im Licht als Schwimmbad-Blau).
    ///
    /// Look-Iteration 14: Petrol statt Schieferblau (vorher 0,010/0,050/0,085).
    ///
    /// Gremium 3, Befund 6: in der Totalen lasen sich die Läufe dunkel und
    /// matt wie Asphalt (vorher 0,006/0,050/0,062); eine Spur heller.
    public static let waterDeepColor = (r: 0.011, g: 0.068, b: 0.080)
    /// Schlick-Näherung: `pow(1 − n·v, fresnelExponent)`. Um diesen Anteil
    /// tritt der Wasserkörper hinter Godots Spiegelung zurück.
    public static let fresnelExponent = 5.0
    /// Deckkraft seichten Wassers (das Bett scheint durch) …
    public static let waterOpacityShallow = 0.55
    /// … und tiefen Wassers.
    public static let waterOpacityDeep = 0.95
    /// Rauheit der Wasserfläche. Vorher 0,34 bei steilem bis 0,08 bei
    /// streifendem Blick: die 0,34 zogen die Sonne bei Gegenlicht zu einem
    /// breiten, milchigen Glanzfleck über Meer und Flussschleifen (Seed 20,
    /// Tal-Kamera). Die Wellung der Normalen bricht den Glanz jetzt in Funkeln.
    public static let waterRoughness = 0.08
    /// Specular (Godot: F0 = 0,16 · s² = 0,04, dielektrisch). Vorher stieg
    /// er zum streifenden Blick bis 1,0 (F0 = 0,16) und rechnete den
    /// Fresnel-Anstieg damit doppelt, den Godot schon selbst macht.
    public static let waterSpecular = 0.5
    /// Strömungs-Schimmer stromab (Bewegung im Zeitraffer ablesbar).
    public static let flowShimmerColor = (r: 0.012, g: 0.018, b: 0.025)
    /// Trübungsfahne eines Delta-Arms: heller und wärmer als das Becken, sonst
    /// läse sich der Fächer als zweite Wasserfläche (`water.gdshader`).
    public static let deltaPlumeColor = (r: 0.34, g: 0.38, b: 0.33)
    /// Stehendes, trübes Auwasser eines Altarms — grünlicher als der klare Lauf
    /// (`water.gdshader`).
    public static let oxbowWaterColor = (r: 0.16, g: 0.28, b: 0.24)

    // MARK: Offenes Meer (Issue #155)

    // Übernommen aus dem abgenommenen Hebel `frame` der Flusstal-Studie (#121).
    // Vorher bauten drei Sinuswellen und ein Sinus-Schimmer die Normalen; aus
    // der Übersicht wurde daraus ein regelmäßiges Streifenmuster bis zum
    // Horizont, und die Insel las sich als Modell auf einem Tisch. Jetzt:
    // Rausch-Wellen, die mit ihrer Pixelgröße ausblenden, und Farbe aus der
    // echten Wassertiefe über dem Sim-Schelf mit gebrochenem Brandungssaum.
    // Fresnel, Himmels-Spiegelung und Glanz bleiben die gemeinsame Optik oben.
    // Nur `ocean.gdshader` liest diese Werte.

    /// Wassertiefe (Sim-Höheneinheiten unter `seaLevel`), ab der das Meer voll
    /// tief gefärbt ist. 0.06 ≈ 1,4 Welteinheiten ≈ 140 m.
    public static let oceanDepthSpan = 0.06
    /// Meerfarben von der Sandbank bis zum offenen Meer (Hill-Climber Nr. 16).
    /// Das Blau im Tiefwasser zieht leicht ins Petrol wie in Referenz d/e.
    public static let oceanShallowColor = (r: 0.055, g: 0.39, b: 0.33)
    public static let oceanMidColor = (r: 0.012, g: 0.123, b: 0.156)
    public static let oceanDeepColor = (r: 0.005, g: 0.038, b: 0.069)
    /// Knick der Farbkurve (normierte Schelftiefe). Der breitere Verlauf gibt
    /// Sandbänken und Rinnen Raum, ohne die Tiefenfarbe aufzuhellen.
    public static let oceanMidDepth = 0.31
    /// Statisches Rauschen (je Welteinheit) und sein Einfluss auf die
    /// Schelftiefe. Nur die Färbung liest die gestörte Tiefe.
    public static let oceanShoalScale = 0.85
    public static let oceanShoalDepthVariation = 0.68
    /// Breite des Schaums unmittelbar an der scharfen Wasserlinie (Nr. 8).
    public static let oceanSurfDepth = 0.055
    /// Neigungsfenster fürs Brechen der Wellen am Schelf.
    public static let oceanSurfSlopeLo = 0.0019
    public static let oceanSurfSlopeHi = 0.006
    /// Wellenkämme und Gischt vor der Wasserlinie, in Welteinheiten.
    public static let oceanBreakerSpacing = 0.40
    public static let oceanBreakerWidth = 0.15
    /// Tiefe, bis zu der sich Brecher seewärts gut abheben (normiert).
    public static let oceanBreakerDepth = 0.29
    /// Maximaler Anteil der äußeren Wellenkämme gegenüber dem Ufersaum.
    public static let oceanBreakerStrength = 0.71
    /// Farbe und maximaler Anteil des Schaums an der Wasserfarbe.
    public static let oceanSurfColor = (r: 0.92, g: 0.95, b: 0.96)
    public static let oceanSurfStrength = 0.98
    /// Rausch-Fenster, das die Linien in einzelne Brecher auflöst.
    public static let oceanSurfNoiseLo = 0.27
    public static let oceanSurfNoiseHi = 0.64
    /// Die Trübung dämpft den Schaum über der Mündungsrinne.
    public static let oceanSurfPlumeCut = 3.0
    /// Rausch-Frequenz der Brechung (je Welteinheit) …
    public static let oceanSurfScale = 3.1
    /// … und ihre Drift (Rausch-Zellen je Sekunde).
    public static let oceanSurfDrift = 0.6
    /// Rausch-Wellen: Frequenz (je Welteinheit) und Normalen-Gradient der
    /// ersten Oktave …
    public static let oceanWaveFrequency = 0.55
    public static let oceanWaveAmplitude = 0.045
    /// … je Oktave feiner (Lacunarity) und schwächer (Gain).
    public static let oceanWaveLacunarity = 2.3
    public static let oceanWaveGain = 0.7
    /// Ausblenden einer Oktave über `Pixelgröße · Frequenz` (Rausch-Zellen je
    /// Pixel). Ohne dieses Fenster flimmern feine Oktaven in der Ferne und
    /// bilden Moiré.
    public static let oceanWaveFadeLo = 0.2
    public static let oceanWaveFadeHi = 0.8
    /// Drift der Wellen (Rausch-Zellen je Sekunde, Welt-x und Welt-z) …
    public static let oceanWaveDriftX = 0.21
    public static let oceanWaveDriftZ = 0.13
    /// … je Oktave um diesen Anteil schneller (feine Wellen laufen schneller).
    public static let oceanWaveOctaveSpeedup = 0.35

    // MARK: Nasse Wiese statt Tümpel-Teppich (Issue #174, Paket C)

    // Die Übersicht zeigte in den Tälern Matten kleiner blauer Flecken: Tümpel
    // des Raster-Felds, über Bäche und Pfützen zu Komponenten verbunden, die
    // der Komponenten-Fade oben (ab 50 Zellen voll) zeigt, einzeln aber zu
    // klein, um als See zu lesen. Unter
    // `wetMeadowMaxCells` malt das Raster sie nicht mehr als Wasserspiegel,
    // sondern meldet sie als nasse Wiese; `RenderState` tönt das Material
    // dort dunkelgrün und hält Wald und Verschiebung fern (Schutzmaske).
    // Ausgenommen sind Komponenten an einem Band- oder Altarm-Korridor: dort
    // malt die Geometrie, und die Übergabe Band ↔ Raster (`lakeRawWetDepth`,
    // Mündungs-Überlappung) darf keine Lücke bekommen.

    /// Tümpel (Zellen stehenden Wassers über `lakeRawWetDepth`,
    /// 4er-Nachbarschaft, OHNE ihre Zubringer) unter dieser Größe werden
    /// nasse Wiese. Messreihe: `docs/river-coast-render-measurements.md` §A.
    public static let wetMeadowMaxCells = 200

    /// Rest-Flecken am Band (zweite Regel von `wetMeadowMaxCells`): eine kleine
    /// Wasser-Komponente zählt nur dann als Raster-Rest UNTER einem Band, wenn
    /// das Band an ihren Zellen mindestens diesen Anteil deckt
    /// (`bandCoverage`). Darunter trägt das Raster das Wasser: an einer
    /// Steilstufe blendet das Band über `cascadeWeight` aus, seine Deckung
    /// läuft über kleine Werte gegen 0, und ein kleines Raster-Stück dort ist
    /// die Kaskade selbst, kein Rest. Ohne die Schwelle (`cover > 0`) fiel es
    /// auf den Saum zurück und wurde nasse Wiese. 0,5 = das Band malt dort
    /// mehr Wasser als das Raster; Messreihe: `docs/river-coast-render-
    /// measurements.md` §A (Review-Nachtrag).
    public static let remnantMinBandCoverage = 0.5

    /// Wird ein Tümpel als nasse Wiese gemalt? Nur ohne Band-Korridor
    /// (`banded`); den Fluss-Kanal seiner Zellen regelt weiter `streamGate`.
    @inline(__always)
    public static func isWetMeadow(pondCells: Int, banded: Bool) -> Bool {
        !banded && pondCells < wetMeadowMaxCells
    }

    /// Vegetationsgewicht (R-Kanal der Materialgewichte), auf das eine nasse
    /// Wiese mindestens gehoben wird: dunkles Grün der Vegetations-Farbe statt
    /// des hellen Wiesen-Tons aus #168.
    public static let wetMeadowVegetation = 0.85
    /// Makrofarbe der nassen Wiese (dunkler und satter als trockenes Grasland) …
    public static let wetMeadowColor = (r: 0.07, g: 0.16, b: 0.06)
    /// … und ihr Anteil an der Makrofarbe der Zelle.
    public static let wetMeadowColorMix = 0.7

    // MARK: Strand und Felsküste (Issue #174, Paket C)

    // Bisher trug jede Küstenzelle in Reichweite der Brandung Sand, sobald sie
    // flach war und knapp über dem Meer lag — genau dort arbeitet
    // `Terrain.wavePass` (|h − sea| ≤ `SimConfig.waveBand`) Material auf EIN
    // Strandprofil. Das trifft jede Küstenzelle: ein gleichbreiter Sandring um
    // die ganze Insel, auch unter Felswänden (Befund und Messung §E). Jetzt
    // entscheidet der Zusammenhang je Küstenpunkt (`SimRender.CoastMaterial`):
    //  * Rückland-Relief (Höhe über der Küstenzelle binnen
    //    `beachReliefRadiusCells`): Küstenebene trägt Strand, Steilhang nicht;
    //  * Offenheit (Meeresanteil im Fenster, Stellvertreter für die
    //    Wellenenergie, die die Sim nicht kennt): Bucht sammelt, Landzunge
    //    wird abgetragen;
    //  * Sedimentzufuhr nahe Flussmündungen;
    //  * Rauschen entlang der Küste, damit die Breite schwankt.
    // Aus beidem folgt die Strandbreite (0 … `beachMaxWidthCells`); die
    // Höhen- und Steigungsfenster unten bleiben als Gate je Zelle. Steiles
    // Rückland wird Felsküste: die Brandung räumt den Bewuchs ab, der Saum im
    // Ozean-Shader (#155) bleibt. Gewichte im `TerrainColorRenderer`.
    // Messreihe: `docs/river-coast-render-measurements.md` §B und §E.

    /// Reichweite der Brandung landeinwärts (Zellen, Chebyshev-Abstand zur
    /// nächsten Meereszelle) für die Felsküste. 3 Zellen ≈ 47 m.
    public static let coastReachCells = 3
    /// Breitester Strand (Zellen): Pocket-Strände und Mündungsstrände. Die
    /// Breite schwankt zwischen 0 und diesem Wert. 5 Zellen ≈ 78 m.
    /// Hill-Climber Nr. 8: vorher 5 (≈ 78 m), las sich als breite Kleckse;
    /// 3 ließ gerade, offene Küste fast ohne Strand (`CoastMaterialTests`).
    public static let beachMaxWidthCells = 4.0
    /// Größte Breite des Sand-Gras-Übergangs (Zellen). Der Auslauf wächst
    /// mit der Strandbreite erst oberhalb der Breite einer Delta-Insel.
    public static let beachBackshoreFadeCells = 2.0
    /// Radius (Zellen) des Fensters für das Rückland-Relief …
    public static let beachReliefRadiusCells = 8
    /// … Rückland-Relief (Sim-Höhe über der Küstenzelle), bis zu dem die
    /// Küste als Ebene gilt (voller Strand) …
    public static let beachReliefLo = 0.020
    /// … und ab dem sie kein Strand mehr ist. GEMESSEN (§E, Jahr 20.000): das
    /// Relief der Küstenzellen liegt bei p10 ≈ 0,018…0,028, p50 ≈ 0,032…0,042
    /// und p90 ≈ 0,064…0,100; die Fenster stehen an dieser Verteilung.
    public static let beachReliefHi = 0.042
    /// Radius (Zellen) des Fensters für die Offenheit.
    public static let beachOpenRadiusCells = 10
    /// Meeresanteil im Fenster, bis zu dem die Küste als geschützt gilt …
    public static let beachOpenLo = 0.40
    /// … und ab dem sie offene Landzunge ist. GEMESSEN: p10 ≈ 0,41, p50 ≈ 0,47,
    /// p90 ≈ 0,53 (eine gerade Küste liegt wegen der Landseite des Küstenpunkts
    /// bei 0,47); das Fenster 0,40…0,50 lässt gerade Küste halb geschützt.
    public static let beachOpenHi = 0.50
    /// Anteil des Strandpotenzials, den eine offene Küstenebene behält.
    public static let beachExposedShare = 0.2
    /// Mündungen ab diesem Einzugsgebiet (Zellen) liefern Sand …
    public static let beachSupplyMinCells = 300.0
    /// … ab diesem das volle Gewicht (log-Rampe) …
    public static let beachSupplyFullCells = 6000.0
    /// … der kleinste zählende Fluss liefert diesen Anteil …
    public static let beachSupplyFloor = 0.5
    /// … und der Einfluss reicht so weit (Zellen) entlang der Küste.
    public static let beachSupplyReachCells = 16.0
    /// Die Mündung öffnet das Rückland: das Relief zählt um diesen Anteil weniger.
    public static let beachSupplyReliefCut = 0.5
    /// Nahe einer Mündung (Zufuhr 1) wirkt das Rauschen um diesen Anteil schwächer.
    public static let beachSupplyNoiseCut = 0.7
    /// Wellenlänge (Zellen) des Rauschens entlang der Küste …
    public static let beachNoiseCells = 30.0
    /// … und seine Stärke auf dem Strandpotenzial 0…1.
    public static let beachNoiseAmplitude = 0.6
    /// Strandpotenzial, unter dem kein Strand liegt …
    public static let beachPotentialLo = 0.30
    /// … und ab dem er voll breit ist. Die breite Rampe (0,3…0,9) macht die
    /// Breite stetig: mit 0,25…0,55 war sie fast nur 0 oder voll (Sweep §E:
    /// 1053 Küstenzellen ohne Strand, 1178 voll breit, 360 dazwischen; jetzt
    /// 1437 / 353 / 740).
    public static let beachPotentialHi = 0.90
    /// Radius (Zellen) des Fensters für die Kliffhöhe: Anstieg direkt hinter
    /// der Küstenzelle, ≈ 47 m. Bis #174 (Befund Seed 42, Südküste) stand der
    /// Fels am Rückland-Relief des Radius 8 (`beachReliefRadiusCells`,
    /// `cliffReliefLo/Hi` 0,045…0,075): eine flache Uferterrasse vor einem
    /// Berg wurde zur Felsküste, gemessen 32–55 % der Felszellen im Saum auf
    /// Boden flacher als 0,003 (Seeds 42/1337, Jahr 20.000,
    /// `docs/zielbild-measurements.md` § Delta, Küste).
    public static let cliffRiseRadiusCells = 3
    /// Kliffhöhe (Sim-Höhe über der Küstenzelle), ab der eine Küste
    /// Felsküste wird …
    public static let cliffRiseLo = 0.012
    /// … und ab der sie voll Fels ist. GEMESSEN (Jahr 20.000, Seeds
    /// 1337/42/20): p50 0,005/0,012/0,013, p75 0,011/0,016/0,018, p90
    /// 0,016/0,019/0,023 — das Fenster liegt am oberen Viertel.
    public static let cliffRiseHi = 0.024
    /// Eigene Makro-Steigung, ab der eine Zelle unter einem Kliff Fels trägt …
    public static let cliffFaceSlopeLo = 0.0024
    /// … und ab der voll. Darunter ist sie Terrasse oder Strand vor dem Kliff
    /// (Wächter: `CoastMaterialTests.testFlatTerraceBelowAMountainIsNoRockCoast`).
    /// GEMESSEN (Saum bis 3 Zellen, Jahr 20.000, Seeds 1337/42/20): ganzer
    /// Saum p50 0,0011/0,0021/0,0023; Saum unter einem Kliff (geerbter Anteil
    /// ≥ 0,5) p25 0,0027–0,0029, p50 0,0029–0,0033. Das Fenster trennt die
    /// beiden.
    public static let cliffFaceSlopeHi = 0.0036
    /// Offene Landzungen wirken um diesen Anteil steiler.
    public static let cliffExposedBoost = 0.3
    /// Höhe über dem Meeresspiegel (Sim-Einheiten), bis zu der eine flache
    /// Küstenzelle voll Sand ist …
    /// Hill-Climber Nr. 8: vorher 0,008…0,018; die Terrassen dahinter lagen
    /// als breite, aufgesetzte Sandpolster da.
    public static let beachHeightLo = 0.004
    /// … und ab der sie kein Sand mehr ist. Muss innerhalb des Wellenbands
    /// `SimConfig.waveBand` liegen (Wächter: `CoastMaterialTests`).
    public static let beachHeightHi = 0.011
    /// Delta-Inseln (Issue #174, Punkt 26): flaches Land bis zu dieser Höhe
    /// über dem Meer, das nirgends an höheres Land grenzt, ist eine
    /// Mündungsbarre (`Terrain.deltaDeposit`, Scheitel `deltaTopset` 0,0015)
    /// und trägt die volle Strandbreite — unabhängig von Offenheit und
    /// Rückland, nach denen eine Insel sonst als offene Landzunge ohne Strand
    /// läse (gemessen: 0 / 19 / 0 % der Inselzellen hell, Seeds 1337/42/20,
    /// Jahr 20.000; mit der Regel 100 %, `docs/zielbild-measurements.md`
    /// § Delta). Doppelter Barrenscheitel: Tropfen und Bänke dürfen die Insel
    /// etwas aufhöhen; die Küstenrampe des Festlands grenzt nach einer Zelle
    /// an höheres Land und bleibt beim Strandmodell.
    public static let deltaIslandMaxHeight = 0.003
    /// So viele Zellen stromauf löscht `CoastMaterial.clearRiverBeds` den
    /// Strandsaum über dem Gerinne einer Mündung: weiter als der breiteste
    /// Strand (`beachMaxWidthCells`) plus eine Kreis-Halbbreite.
    public static let mouthClearCells = 8
    // Schmaler Sandrand statt Vollsand auf breiteren, flachen Inseln.
    public static let deltaIslandBeachCells = 2.6
    // > 0,02 der normalen Bodenauflage: ein aufgeschütteter Sandkörper,
    // keine Felsklippe trotz steiler Unterwasserflanke.
    public static let deltaIslandMinSediment = 0.03
    /// Makro-Steigung (`Terrain.macroSlope`), bis zu der eine Küstenzelle voll
    /// Sand ist … GEMESSEN (§B, drei Matrix-Seeds, Jahr 0 bis 100.000): die
    /// Brandung hält die Küste nahe am Wellen-Talus, Küstenzellen liegen bei
    /// p50 ≈ 0,0035…0,0045 und p90 ≈ 0,005…0,006. Steil ist an dieser Küste
    /// also schon, was über p90 liegt; ein Fenster an der allgemeinen
    /// Klippen-Schwelle (0,004…0,026 im `TerrainColorRenderer`) fände keine
    /// einzige Felsküste.
    public static let beachSlopeLo = 0.0042
    /// … und ab der sie kein Sand mehr ist.
    public static let beachSlopeHi = 0.0058
    /// Höhe über dem Meer, bis zu der das Steigungsfenster oben NICHT gilt
    /// (Übergang bis zum Doppelten): die Küstenrampe direkt an der
    /// Wasserlinie trägt den nassen Sand eines Strands, sonst begann der
    /// Strand erst hinter einem Grünstreifen (Hill-Climber Nr. 8). Felsküste
    /// bleibt davon unberührt: ihr Küstenpunkt hat Strandbreite 0.
    public static let beachWaterlineHeight = 0.003
    /// Makro-Steigung, ab der eine Küstenzelle Felsküste wird …
    public static let cliffCoastSlopeLo = 0.006
    /// … und ab der sie voll Fels ist. Die Fenster von Strand und Fels
    /// überlappen nicht (Wächter): eine Zelle ist Strand ODER Fels.
    public static let cliffCoastSlopeHi = 0.011

    // MARK: Sedimentfahne im Meer (Issue #174, Paket C)

    // Nur die großen Flüsse bekommen eine Trübungsfahne. SimRender
    // (`SedimentPlume`) rechnet sie als Dichte je Meereszelle: ein Pfad ab der
    // Mündung über Zellen KÜSTENNAH (`plumeBand*`), der mit der Pfadlänge
    // abklingt (`plumeDecayCells`); `ocean.gdshader` liest die Dichte, zeichnet
    // sie mit einer leichten Weichzeichnung und färbt das Wasser damit.
    // Die Fahne bevorzugt die Richtung der Küstenströmung (die Drift der
    // Ozean-Wellen, `oceanWaveDriftX/Z`), damit Fahne und Wellen in dieselbe
    // Richtung ziehen.
    //
    // Fracht: es gibt im Sim-Kern kein Frachtfeld. Stellvertreter ist das
    // Relief des Einzugsgebiets (höchster Punkt über dem Meer): nach Milliman &
    // Syvitski (1992) steigt die Schwebstofffracht eines Flusses mit Fläche
    // UND maximaler Höhe seines Einzugsgebiets — Gebirgsflüsse trüben das
    // Meer, Tieflandbäche kaum. Messreihe: §C und §F.
    //
    // Vor dem Befund „Rauchfächer" (§F) legte der Shader EINE Quellzelle über
    // eine Mip-Kette aus und zog sie entlang der Strömung auf: Breite und
    // Reichweite wuchsen mit jeder Stufe (bis 32 Zellen breit), unabhängig von
    // der Küste, dazu ein lehmbrauner Ton bei 60 % Deckung. Das ist ersetzt.

    /// Mündungen unter diesem Einzugsgebiet (Zellen) bekommen keine Fahne.
    public static let plumeMinDischargeCells = 3200.0
    /// Einzugsgebiet (Zellen), ab dem das Abfluss-Gewicht voll ist (log-Rampe
    /// zwischen `plumeMinDischargeCells` und diesem Wert).
    public static let plumeFullDischargeCells = 18000.0
    /// Relief des Einzugsgebiets (Sim-Höhe über dem Meer), ab dem das
    /// Fracht-Gewicht voll ist …
    public static let plumeFullRelief = 0.5
    /// … und der Anteil, den auch ein flaches Einzugsgebiet behält.
    public static let plumeReliefFloor = 0.3

    /// Abklinglänge der Dichte entlang des Pfads (Zellen): bei dieser
    /// Pfadlänge ist sie auf 1/e gefallen.
    public static let plumeDecayCells = 18.0
    /// Der Pfad endet bei dieser Zahl von Abklinglängen (Dichte dort e^−3,5 ≈ 3 %).
    public static let plumeCutoffDecays = 3.5
    /// Breite des Streifens (Zellen Abstand zum Land). Die Fahne reicht
    /// über den küstennahen Schelf bis zu den unterseeischen Delta-Fächern.
    public static let plumeBandCells = 8.0
    /// Bis zu diesem Abstand zum Land (Zellen) ist die Dichte voll; zum Rand
    /// des Streifens blendet sie aus.
    public static let plumeCoreCells = 2.5
    /// Aufschlag der Pfadkosten gegen die Strömung: stromab 1×, quer 1 + p/2,
    /// stromauf 1 + p. Mit 2 klingt die Fahne stromauf auf einem Drittel der
    /// Länge ab.
    public static let plumeUpstreamPenalty = 2.0

    /// Weichzeichnung der Dichte im Shader (Mip-Stufe der Textur, 2^lod Zellen).
    public static let oceanPlumeLod = 1.0
    /// Höchster Anteil der Trübung an der Wasserfarbe.
    public static let oceanPlumeOpacity = 0.85
    /// Farbe sedimentreicher Untiefen vor den Mündungen (Türkis mit Sandton).
    public static let oceanPlumeColor = (r: 0.20, g: 0.45, b: 0.34)

    // MARK: Mäandergürtel im Render (Issue #174, Paket C Teil 2)

    // Paket B hat den Gürtel als Physik gebaut: Kanalbreite, asymmetrisches
    // Querprofil, Gleithang-Bänke mit Alter (`Terrain.barAge`), Altarme. Diese
    // Werte machen ihn sichtbar, ohne die Physik anzufassen. Zwei Leser:
    //  - `SimRender.BarMaterial` (CPU, je Terrain-Update): Sand auf frischen
    //    Bänken, Scroll-Bars über Isolinien des Bankalters, Verlandung der
    //    Altarme. Diese Schwellen erreichen keinen Shader.
    //  - `water.gdshader` und `terrain.gdshader`: Tiefenfarbe im Band nach dem
    //    Querprofil und das Bank-Material. Diese Werte reisen als
    //    `water_*`-Uniforms (`SimRender.CalibrationRegistry`).
    // Messreihe: `docs/river-belt-render-measurements.md`.

    /// Sand nur auf der JUNGEN Gleithang-Bank direkt am Gerinne. In der Natur
    /// ist nur die Bank am Innenufer kahl (Größenordnung eine Kanalbreite, bis
    /// knapp unter bankfull); ältere Bankflächen tragen binnen Jahrzehnten
    /// Pionierweiden, dann Auwald. Zwei Bedingungen, multipliziert:
    ///  - **Alter** (`Terrain.barAge`): voll bis `barSandYearsLo`, weg ab
    ///    `barSandYearsHi` Jahren nach der letzten Ablagerung. Das Raster der
    ///    Sim ist der Gürtel-Teilschritt im 100-Jahr-Schritt; darunter lässt
    ///    sich „jung“ nicht auflösen.
    ///  - **Nähe** zum Gleithang-Ufer der AKTUELLEN Zentrumslinie
    ///    (`barSandReachLo/Hi`, in örtlichen Kanalbreiten ab der Wasserlinie
    ///    `barSandWaterlineWidths`, geteilt durch den Innenbogen-Anteil
    ///    `barSandInnerShare`, s. `SimRender.BarMaterial.lineDistance`).
    ///
    /// Befund #174 („sieht komisch aus“, Seed 1337, Jahr 2.305): mit dem
    /// Alters-Horizont allein (800/3000, `ac5a85b`, kalibriert in Jahr 20.000)
    /// war das GANZE Innere jeder Schlinge eine Sandfläche mit hellen
    /// Scroll-Ringen. Der Gürtel überstreicht in den ersten Jahrtausenden
    /// (3000 J. Einlauf + Laufzeit) große Teile der Aue; alles davon war
    /// jünger als 3000 Jahre. GEMESSEN (`testBarSandExtentDiagnostic`, Sand
    /// > 0,5, Seed 1337 / 42, Jahr 2300): 10.389 / 5.593 Zellen = 43 / 50 % der
    /// Bankfläche, 55 / 47 % davon 800–3000 Jahre alt, 33 / 38 % weiter als 1,5
    /// Kanalbreiten von der Zentrumslinie (bis 8 Breiten). Nachher (Jahr
    /// 2300): 4.036 / 2.006 Zellen, alle innerhalb 1,5 Breiten, 62–69 % in
    /// 0,5–1 Breite. Das Alter (400/1500) sortiert jetzt nur noch alte Bank
    /// an einem stehenden Lauf aus; die junge Bank am Gerinne (0,5–1,5
    /// Breiten, jünger als 800 J.) trägt weiter zu 62–71 % Sand. Kürzer
    /// (150/600, erste Fassung von #181) blieb nur ein Saum unter dem Band.
    /// Messreihe: `docs/river-belt-render-measurements.md` § F.
    public static let barSandYearsLo = 400.0
    /// s. `barSandYearsLo`.
    public static let barSandYearsHi = 1500.0
    /// s. `barSandYearsLo`.
    ///
    /// Look-Iteration 12 (Auwald): 0,8/1,2 statt 1,0/1,5 — offener Sand nur
    /// noch an der Bank direkt am Gerinne, dahinter rasch Grün und Gehölz;
    /// mit dem breiteren Sand lag jeder Mäander in einem hellen Korridor.
    ///
    /// Gremium 3, Befund 2a („Fluss im Fluss“): 0,8/1,2 zählten ab der
    /// ZENTRUMSLINIE und auf beiden Seiten; der Sand lag als heller Streifen
    /// von 3,7-facher Wasserbreite symmetrisch um den Lauf und las sich als
    /// zweites, breiteres Flussbett. Jetzt ab der Wasserlinie und nur am
    /// Gleithang voll: 0,15/0,45 Kanalbreiten (eine schmale Bank, im starken
    /// Bogen bis ~0,8 Breiten ab der Mitte, auf gerader Strecke die Hälfte,
    /// am Prallhang keine).
    public static let barSandReachLo = 0.15
    /// s. `barSandYearsLo`.
    public static let barSandReachHi = 0.45
    /// Wasserlinie in Kanalbreiten ab der Zentrumslinie: dort endet das Band
    /// am Korridor-Ufer (`corridorShoreFraction` der Halbbreite).
    public static let barSandWaterlineWidths = 0.5 * corridorShoreFraction
    /// Innenbogen-Anteil einer Seite: `smoothstep(−x, x, ±Bogenstärke)`,
    /// + am Gleithang. Ab Bogenstärke 0,25 voller Sand, gerade Strecke halb,
    /// Prallhang ab 0,25 kein Sand (die Bogenstärke der Sim, dieselbe wie im
    /// Querprofil des Bands, `water_ribbon_bend_depth`).
    public static let barSandInnerShare = 0.25

    /// Sprenkel-Filter: Sand bleibt nur, wo von den 8 Nachbarn mindestens
    /// `barSandNeighboursLo` selbst Sand tragen (voll ab `…Hi`). Feste Läufe
    /// stempeln je Schritt einzelne Zellen frisch; ohne Filter lagen sie als
    /// helle Pünktchen über der ganzen Aue (Draufsicht Seed 20, Jahr 20.000).
    public static let barSandNeighboursLo = 1.5
    /// s. `barSandNeighboursLo`.
    public static let barSandNeighboursHi = 3.5
    /// Ab diesem Sandgewicht zählt ein Nachbar für den Sprenkel-Filter
    /// (`barSandNeighboursLo/Hi`) als Sand: die Rampe am Bankrand (Gewichte
    /// unter 5 %) trägt keine Bank. Bis zum Review von #174 stand die Zahl als
    /// Literal im Filter; sie gehört zu dessen Fenster.
    public static let barSandNeighbourMin = 0.05

    /// Sandgewicht einer Bank aus ihrem Alter (`Terrain.barAge`, −1 = keine)
    /// und dem Abstand zur nächsten aktuellen Zentrumslinie in Kanalbreiten
    /// (`.infinity` = kein Lauf in Reichweite).
    @inline(__always)
    public static func barSand(age: Double, lineDistanceWidths: Double) -> Double {
        guard age >= 0, lineDistanceWidths.isFinite else { return 0 }
        return (1 - smoothstep(barSandYearsLo, barSandYearsHi, age))
            * (1 - smoothstep(barSandReachLo, barSandReachHi, lineDistanceWidths))
    }

    /// Pionier-Grün auf junger Bank, wo kein Sand liegt: die Sim setzt den
    /// Bewuchs beim Stempeln auf 0 und lässt ihn mit `vegTimeConstant` (250 J.)
    /// nachwachsen. GEMESSEN (Bank-Zellen, Seed 1337 / 42, Jahr 2300–100.000):
    /// Sim-Bewuchs 0,18–0,22 unter 100 Jahren, 0,32–0,40 unter 300, 0,44–0,53
    /// unter 800, ab 1500 Jahren 0,5–0,65 wie die übrige Aue. Ohne Ausgleich
    /// liest die junge Bank hinter dem Sand als heller Trockenrasen, also
    /// wieder als Sandfläche. Die Verschiebung hebt sie um `barPioneerVeg`,
    /// voll bis `barPioneerYearsLo`, weg ab `barPioneerYearsHi` — dann trägt
    /// die Sim selbst.
    ///
    /// Look-Iteration 12 (Auwald): 0,40 statt 0,25 — die junge Bank hinter
    /// dem Sand liest sonst als blasses Beige-Grün und trägt keinen
    /// Galeriewald (`CanopyRender.riparianVegLo/Hi`).
    public static let barPioneerVeg = 0.40
    /// s. `barPioneerVeg`.
    public static let barPioneerYearsLo = 300.0
    /// s. `barPioneerVeg`.
    public static let barPioneerYearsHi = 1500.0

    /// Pionier-Verschiebung des Bewuchses (0 … `barPioneerVeg`) aus dem Bankalter.
    @inline(__always)
    public static func barPioneer(age: Double) -> Double {
        guard age >= 0 else { return 0 }
        return barPioneerVeg * (1 - smoothstep(barPioneerYearsLo, barPioneerYearsHi, age))
    }

    /// Scroll-Bars: Periode der Rippen im BANKALTER (Jahre). Die Höhe kann sie
    /// auf diesem Gitter nicht tragen (eine Rippe ist schmaler als eine Zelle),
    /// das Alter schon: jede Isolinie ist eine frühere Lage des Gleithangs.
    /// Rücken (trockener, magerer Bewuchs) und Senken (feucht, grüner) wechseln
    /// je Periode.
    public static let barScrollPeriodYears = 400.0
    /// Rippen-Abstand in Zellen, unter dem das Muster ausblendet (Aliasing:
    /// unter ~2 Zellen je Periode ist es Rauschen), und ab dem es voll steht.
    public static let barScrollMinSpacingLo = 2.0
    /// s. `barScrollMinSpacingLo`.
    public static let barScrollMinSpacingHi = 3.5
    /// Alter, ab dem die Rippen verflachen, und ab dem sie verschwunden sind
    /// (Auelehm überdeckt sie).
    public static let barScrollFadeYearsLo = 8000.0
    /// s. `barScrollFadeYearsLo`.
    public static let barScrollFadeYearsHi = 20000.0
    /// Hub der Rippen als Verschiebung des Vegetationsgewichts (Senke grüner,
    /// Rücken magerer). Bis zum Befund #174 („Sandwüste“) standen die Rippen
    /// zusätzlich im Sand (Senke 35 % dunkler) und mit 0,22 im Bewuchs: auf
    /// der großen Sandfläche lagen sie als helle konzentrische Ringe, in der
    /// Wiese machten die Rücken den Bewuchs so mager, dass der helle
    /// Trockenrasen durchkam. Jetzt nur noch leise Bewuchs-Bänder.
    public static let barScrollVegGain = 0.10

    /// Rippe −1 … +1 (−1 = Rücken, +1 = Senke, 0 = keine Rippe) aus Alter und
    /// örtlichem Altersgradienten (Jahre je Zelle), mit Aliasing- und
    /// Alters-Blende. Ohne Gradient (einzelne Bankzelle) gibt es keine
    /// Isolinie und damit keine Rippe.
    @inline(__always)
    public static func barScroll(age: Double, gradientYearsPerCell: Double) -> Double {
        guard age >= 0, barScrollPeriodYears > 0, gradientYearsPerCell > 1e-9,
              gradientYearsPerCell.isFinite else { return 0 }
        let spacing = barScrollPeriodYears / gradientYearsPerCell
        let amp = smoothstep(barScrollMinSpacingLo, barScrollMinSpacingHi, spacing)
            * (1 - smoothstep(barScrollFadeYearsLo, barScrollFadeYearsHi, age))
        return -amp * cos(2 * Double.pi * age / barScrollPeriodYears)
    }

    /// Schutzmaske (#154): ab diesem Sandgewicht trägt eine Bank weder Wald
    /// noch Render-Verschiebung.
    public static let barProtectSand = 0.25

    /// Altarm-Lebenszyklus (Vorlage D: offen → verlandend → Bogen in der
    /// Vegetation). Das Band blendet über `oxbowVisibleYears` aus wie bisher;
    /// auf dem Gelände liegt darunter von Anfang an Ried (feuchte Senke), das
    /// zwischen 1,5 und 2,5 × `oxbowVisibleYears` einem Vegetationsbogen weicht.
    /// Das Ried beginnt bewusst sofort und nicht erst mit dem Ausblenden des
    /// Bands: auf dem Gürtel (Paket B) sind junge Altarme selten wassergefüllt
    /// (gemessen 0–1 gleichzeitig, Seed 1337), und ein Altarm-Band entsteht nur
    /// über offenem Wasser. Ohne Ried wäre ein trockener junger Altarm
    /// unsichtbar; wo Wasser steht, deckt das Band das Ried ab.
    /// Alle Alter als Anteil von `oxbowVisibleYears`.
    public static let oxbowReedStart = 0.0
    /// s. `oxbowReedStart`.
    public static let oxbowReedFull = 0.15
    /// s. `oxbowReedStart`.
    public static let oxbowArcStart = 1.5
    /// s. `oxbowReedStart`.
    public static let oxbowArcFull = 2.5
    /// Der Bogen blendet vor dem Listen-Horizont der Sim aus
    /// (`SimConfig.oxbowMaxAge`), ab diesem Anteil davon.
    public static let oxbowArcFadeShare = 0.6
    /// Ried färbt die Makrofarbe olivbraun …
    public static let oxbowReedColor = (r: 0.27, g: 0.29, b: 0.14)
    /// … mit diesem Anteil, und hebt das Vegetationsgewicht leicht (Röhricht,
    /// kein Wald) …
    public static let oxbowReedTint = 0.6
    /// s. `oxbowReedTint`.
    public static let oxbowReedVeg = 0.12
    /// … der Vegetationsbogen hebt es deutlich (dichter Auwald im alten Bett).
    public static let oxbowArcVeg = 0.40

    /// Ried- und Bogengewicht eines Altarms aus seinem Alter (Jahre).
    @inline(__always)
    public static func oxbowStages(age: Double, maxAge: Double) -> (reed: Double, arc: Double) {
        let v = oxbowVisibleYears
        guard age >= 0, v > 0 else { return (0, 0) }
        let arcIn = smoothstep(oxbowArcStart * v, oxbowArcFull * v, age)
        let reed = smoothstep(oxbowReedStart * v, oxbowReedFull * v, age) * (1 - arcIn)
        let arcOut = maxAge > 0 ? 1 - smoothstep(oxbowArcFadeShare * maxAge, maxAge, age) : 1
        return (reed, arcIn * arcOut)
    }

    /// Bank-Material im Terrain-Shader: trockener und feuchter Sand (gemischt
    /// über Rauschen), Rauheit. Seit der Vereinigung von #174 C und C2 malt
    /// derselbe Sand-Block auch den Strand (`CoastMaterial`): der A-Kanal der
    /// Makrofarbe trägt `max(Strand, Bank)` und unterscheidet die Quellen
    /// nicht. Der Strand hatte vorher fest (0,56|0,51|0,41)…(0,68|0,62|0,50)
    /// und Rauheit 0,88 im Shader, also nur wenige Hundertstel daneben.
    ///
    /// Gremium 4, Befund 10: 0,58/0,54/0,45 statt 0,70/0,65/0,54 — kreidig hell
    /// las sich der Sand als Fremdkörper neben Wiese und Wasser.
    public static let barSandColor = (r: 0.58, g: 0.54, b: 0.45)
    /// s. `barSandColor`.
    public static let barSandWetColor = (r: 0.45, g: 0.42, b: 0.35)
    /// s. `barSandColor`.
    public static let barRoughness = 0.86

    /// Strand an der Meeresküste (Hill-Climber Nr. 8, Problem 4): direkt an
    /// der Wasserlinie nasser, dunkler Sand, dahinter heller trockener. Gilt
    /// im Terrain-Shader nur bis `beachHeightHi` über dem Meer; Bänke im
    /// Binnenland behalten `barSand*` (Mischung über Rauschen).
    public static let beachDryColor = (r: 0.82, g: 0.75, b: 0.55)
    /// s. `beachDryColor`.
    public static let beachWetColor = (r: 0.33, g: 0.30, b: 0.22)
    /// Höhe über dem Meer (Sim-Einheiten), bis zu der der Sand nass ist; der
    /// Übergang läuft bis zum Doppelten. ≈ eine Zelle Küstenrampe.
    public static let beachWetHeight = 0.0008
    /// Rückkante des Strands: hier mischt der Shader das Sandgewicht
    /// in den Grasbewuchs über, nur im Strandband.
    public static let beachEdgeLo = 0.32
    /// s. `beachEdgeLo`.
    public static let beachEdgeHi = 0.82
    /// Über diese Höhe (Sim-Einheiten) unterhalb von `beachHeightHi` blendet
    /// der Shader die Strand-Behandlung (Rückkante, nass/trocken) in die der
    /// Bänke über. Bis zum Review Neon Nr. 3 schaltete sie an
    /// `beachHeightHi` hart ab: bilinear gelesenes Sandgewicht einer
    /// tieferen Strandzelle sprang dort ungeschärft auf und wechselte die
    /// Farbe. Schmal gegen das Strandband (0,004 … 0,011), damit der Strand
    /// selbst unverändert bleibt.
    public static let beachBlendHeight = 0.001

    /// Tiefenfarbe im Band nach dem Querprofil (Vorlage E): `UV2.y` trägt die
    /// signierte Bogenstärke (`MeanderState.bendStrength`, −1 … +1). Am
    /// Prallhang (außen) wird die Tiefe um bis zu diesen Betrag tiefer, am
    /// Gleithang (innen) seichter; im Wendepunkt bleibt das Profil symmetrisch.
    /// 0,55 → 0,35 mit dem Querprofil aus dem Befund #174: das Band ist dort
    /// ohnehin fast überall voll tief, die Verschiebung wirkte also nur noch
    /// nach innen und zog die halbe Breite jedes Bogens milchig auf.
    public static let ribbonBendDepth = 0.35
    /// Seichtes Wasser über der Bank: Sand scheint durch.
    public static let ribbonShoalColor = (r: 0.46, g: 0.50, b: 0.42)
    /// Anteil der Sand-Tönung am Gleithang-Ufer bei voller Bogenstärke.
    public static let ribbonShoalMix = 0.45
    /// Reichweite der Kiesbank-Tönung ab der Wasserlinie (Anteil des
    /// Querprofils). Gremium 4, Befund 4: 0,06 statt 0,15, die breite
    /// Tönung las sich als helle Innenrinne („Fluss im Fluss“).
    public static let ribbonShoalReach = 0.06

    // MARK: Band mit Korridor (Gremium 4)

    /// Deckkraft des Bands mit Korridor über dem Riffel (Gremium 4, Befund
    /// 3/4): vorher die Raster-Rampe 0,55…0,95 über der Querlage, damit
    /// schien das Bett als zweites Wasser durch.
    ///
    /// #341: 1,0 statt 0,86/0,96 — das Band malt das durchscheinende Bett
    /// seither selbst (Beer-Lambert über Kies bzw. Rinnengrund nach dem
    /// Querprofil des Korridors, `water.gdshader`); das Korridor-Bett
    /// darunter hätte nur ein zweites, anderes Bett beigemischt.
    public static let ribbonBodyShallow = 1.0
    /// … und im Kolk.
    public static let ribbonBodyDeep = 1.0
    /// Verstärkung der Kräuselung an Gefälle/Riffel: × (1 + dies ×
    /// max(Riffel, Gefälle)). Gremium 4, Befund 6: 0,5 statt 1,5, die
    /// Kräuselung brannte an Gefällestrecken zu Weißflächen aus.
    public static let ribbonSteepRippleGain = 0.5
    /// Glanz an Gefällestrecken × (1 − dies × Gefälle) (Gremium 4, Befund
    /// 6). Eine höhere Rauheit (0,3) verbreiterte den Glanz zur Fläche und
    /// ist verworfen.
    public static let ribbonSteepSpecular = 0.5
    /// Emission des Sonnenglitzerns im Band. Gremium 4, Befund 6: 1,2 statt
    /// 3,0 (ausgebrannte Weißflächen).
    public static let ribbonGlintGain = 1.2

    // MARK: Querprofil und Oberfläche des Bands (Befund #174 „hässlich")
    //
    // Bis hier federte das Band über die äußeren 35 % seiner Breite
    // halbtransparent ins Gelände aus: ein gleichförmiger blauer Schlauch mit
    // Dunstsaum über dem Gras, der wie aufgemalt wirkte. Jetzt liegt im Band
    // eine Wasserlinie, außen ein nasses Ufer, innen Flachwasser über dem Bett
    // (`water.gdshader`). Gemessen an Seed 1337 (Jahr 230.000) und 42, Nah-
    // und Übersichtsaufnahmen im maximierten Fenster.

    /// Wasserlinie im Band als Anteil der Halbbreite, von der Bandkante aus:
    /// außen davon nasses Ufer, innen Wasser. Die sichtbare Wasserbreite ist
    /// damit ~65 % der Bandbreite — so breit, wie das alte Ausfedern deckend
    /// wirkte; die Band-Breiten (`ribbonHalfWidthCells`) bleiben unverändert.
    ///
    /// Look-Iteration 12 (Auwald) hatte 0,42 mit fast durchsichtigem Ufer
    /// versucht; das Band schwebte damals noch über dem Ufer (Issue #233,
    /// seit Iteration 13 behoben, s. `ribbonWaterlineLift`).
    public static let ribbonWaterline = 0.35
    /// Versatz der Wasserlinie über Rauschen (± Anteil der Halbbreite): das
    /// Ufer läuft nicht als Lineal parallel zur Zentrumslinie.
    public static let ribbonWaterlineJitter = 0.15
    /// Frequenz dieses Rauschens je Welteinheit (Zelle ≈ 0,156): ~2 Zellen.
    public static let ribbonWaterlineScale = 3.0
    /// Äußerste Wasserlinie als Anteil der Halbbreite eines voll sichtbaren
    /// Bands (`1 − ribbonWaterline + ribbonWaterlineJitter`): bis hierhin
    /// malt `water.gdshader` Wasser. Dort richtet `RiverRibbonRenderer` die
    /// Bandhöhe am Gelände aus (Look-Iteration 13, Issue #233). Schmaler
    /// sichtbare Bänder (Vertex-Alpha) skalieren mit `ribbonVisibleWidth`,
    /// mindestens `ribbonWaterlineReachMin` (sonst kippte die Querlinie
    /// aus zwei eng benachbarten Punkten beliebig steil).
    public static let ribbonWaterlineReach = 1 - ribbonWaterline + ribbonWaterlineJitter
    /// Uferlinie des Korridors (Look E, #239): Anteil der sichtbaren
    /// Wasser-Halbbreite, an dem das Wasser die Böschung trifft, auf gerader
    /// Strecke. Gleich der Wasserlinie des Bands ohne Korridor.
    /// EINE Quelle für drei Leser: `CorridorProfile.section` (Geometrie),
    /// `water.gdshader` (das Band endet genau dort) und
    /// `corridor.gdshaderinc` (nasser Saum ab dort). Bis zum Gremium
    /// (Befund 1) endete das Band mit Korridor erst bei 92 % der Bandbreite,
    /// das Wasser lag als zweiter Lauf über der trockenen Böschung.
    public static let corridorShoreFraction = 1 - ribbonWaterline
    /// Verschiebung der Uferlinie im Bogen (Anteil der Wasser-Halbbreite ×
    /// Bogenstärke) am PRALLHANG nach außen. Den Gleithang schiebt
    /// `corridorShoreInnerShift` nach innen.
    ///
    /// #341 (Generationssprung Fluss): 0,24 statt 0,18 — das Wasser drängt
    /// zum Außenufer (Kolk, steile Wand), Vorlage f.
    public static let corridorShoreBendShift = 0.24
    /// Verschiebung der Uferlinie am GLEITHANG nach innen (Anteil der
    /// Wasser-Halbbreite × Bogenstärke). #341: 0,42 statt der gemeinsamen
    /// 0,18 — im Innenbogen liegt eine breite Kiesbank frei (Vorlage f), die
    /// Wasserbreite im Bogen schrumpft dafür um ~15 %. Die Bank selbst
    /// zeichnet der Korridor (`CorridorProfile.barExtraCells`).
    public static let corridorShoreInnerShift = 0.42
    /// Uferlinie je Seite als Anteil der Wasser-Halbbreite; `gamma` = +1 am
    /// Prallhang, −1 am Gleithang (`−Seite × Bogenstärke`). EINE Formel für
    /// `CorridorProfile.section`, `water.gdshader` und `corridor.gdshaderinc`.
    @inline(__always)
    public static func corridorShoreShare(gamma g: Double) -> Double {
        corridorShoreFraction + (g > 0 ? corridorShoreBendShift : corridorShoreInnerShift) * g
    }
    /// s. `ribbonWaterlineReach`.
    public static let ribbonWaterlineReachMin = 0.3
    /// Innerste Wasserlinie als Anteil von `ribbonWaterlineReach`:
    /// `(1 − ribbonWaterline − ribbonWaterlineJitter) / ribbonWaterlineReach`.
    public static let ribbonWaterlineInner =
        (1 - ribbonWaterline - ribbonWaterlineJitter) / ribbonWaterlineReach
    /// Höchster Abstand der Wasserlinie über dem gerenderten Gelände
    /// (Welt-Y; Zelle 0,156 breit): genug gegen Z-Kämpfe mit dem Gelände,
    /// zu wenig, um als Platte zu schweben. Vorher stand die ganze Kante um
    /// `RenderContract.riverLift` (0,35) darüber.
    public static let ribbonWaterlineLift = 0.03
    /// Mindestabstand der Wasserfläche über dem gerenderten Gelände in der
    /// Bandmitte (Welt-Y, Look-Iteration 14): darunter stachen kleine
    /// Geländeinseln durch die Bandfläche.
    public static let ribbonCenterClearance = 0.02
    /// Höchste Anhebung der Wasserlinien dafür (Welt-Y). Mit
    /// `ribbonWaterlineLift` zusammen 0,07 < `RibbonFloat.floatTolerance`.
    public static let ribbonCenterRaiseMax = 0.04
    /// Sichtbarer Breiten-Anteil eines Bands mit Deckkraft `alpha`
    /// (Vertex-Alpha): `water.gdshader` schrumpft den Querschnitt statt ihn
    /// durchsichtig zu machen, `visible = smoothstep(lo, hi, presence)`.
    /// Der Shader liest das Fenster als `water_ribbon_visible_lo/hi` über das
    /// Kalibrier-Register (#284; Wächter `CalibrationRegistryTests`, die
    /// Formel im Shader `CanopyTests`); gelesen außerdem von
    /// `RiverRibbonRenderer.bandVisibleCoverage` (Look-Iteration 12) und
    /// `CorridorProfile.lidPresence`.
    public static let ribbonVisibleLo = 0.05
    /// s. `ribbonVisibleLo`.
    public static let ribbonVisibleHi = 0.75
    @inline(__always)
    public static func ribbonVisibleWidth(_ alpha: Double) -> Double {
        let t = min(1, max(0, (alpha - ribbonVisibleLo) / (ribbonVisibleHi - ribbonVisibleLo)))
        return t * t * (3 - 2 * t)
    }

    /// Deckkraft des nassen Ufers (dunkler Saum zwischen Bandkante und
    /// Wasserlinie, läuft nach außen auf 0).
    ///
    ///
    /// Look-Iteration 13: 0,12 statt 0,6. Der deckende Saum verbarg nur, dass
    /// das Band über dem Ufer schwebte (Issue #233), und lag als dunkle
    /// Konturlinie um jedes Gewässer. Seit die Wasserlinie am Gelände liegt
    /// (`ribbonWaterlineLift`), bleibt nur ein Hauch feuchter Boden.
    public static let ribbonBankOpacity = 0.12
    /// Farbe des nassen Ufers: feuchter, bewachsener Boden. Look-Iteration 12:
    /// moosdunkel statt Schlamm-Schwarz (0,13/0,12/0,09), damit der Saum
    /// neben dem Galeriewald als dessen Schatten liest statt als Konturlinie.
    public static let ribbonBankColor = (r: 0.11, g: 0.13, b: 0.07)
    /// Bett unter dem Wasser, GEMEINSAM für Band und Raster-Wasser: scheint
    /// über die Deckkraft-Rampe (`waterOpacityShallow/Deep`) durch. Das
    /// Raster-Wasser mischte vorher das abgedunkelte Gelände selbst darunter,
    /// samt Erosions-Detail — dessen Rinnen standen als Höhenlinien-Moiré und
    /// Ringe im Wasser (Befund #174, Seen und breite Raster-Läufe). Es nimmt
    /// jetzt überwiegend diese Farbe (s. `terrain.gdshader`).
    /// Look-Iteration 14: grünlich-dunkler (vorher 0,17/0,17/0,12): das
    /// graue Bett lag im Flachwasser am Gleithang als heller Streifen.
    public static let waterBedColor = (r: 0.11, g: 0.13, b: 0.08)
    /// Kräuselung: Grundfrequenz je Welteinheit, Amplitude der Normalen-
    /// Neigung, Streckung längs der Strömung (< 1 = längliche Wellen) und
    /// Wandergeschwindigkeit stromab. Oktaven-Folge und Pixel-Ausblendung
    /// teilt das Band mit dem Ozean (`oceanWaveLacunarity/Gain/FadeLo/Hi`).
    public static let ribbonRippleFrequency = 3.0
    /// s. `ribbonRippleFrequency`.
    public static let ribbonRippleAmplitude = 0.04
    /// s. `ribbonRippleFrequency`.
    public static let ribbonRippleStretch = 0.4
    /// s. `ribbonRippleFrequency`.
    public static let ribbonRippleSpeed = 1.5

    // MARK: Lauf-Größen des Bands (Look-Iteration 14, `RibbonMesh.flows`)
    //
    // Befund Nr. 13: das Wasser saß im Gelände, las sich aber als einfarbige
    // schieferblaue Folie („flaches, hellblau-graues Band"). Ein Fluss ist
    // ein Wasserkörper, weil er ENTLANG (Kolk ↔ Riffel, Stufen) und QUER
    // (Prallhang tief, Gleithang seicht) wechselt. Die Größen dafür kommen je
    // Stützpunkt aus der Geometrie des Laufs
    // (`RiverRibbonRenderer.flowAttributes`), die Farben unten.

    /// Halbes Fenster (Zellen Bogenlänge) für das Längsgefälle.
    public static let ribbonSlopeWindowCells = 3.0
    /// Längsgefälle (Sim-Höhe je Zelle) → `flows.z` 0 … 1. Gemessen auf
    /// der Produktionswelt (Seed 1337, 20.000 J., `RibbonFlowTests`
    /// Diagnose): Median 0,0015, 90 % 0,005, 98 % 0,009 je Zelle.
    public static let ribbonSlopeLo = 0.001
    /// s. `ribbonSlopeLo`.
    public static let ribbonSlopeHi = 0.006
    /// Bogenstärke, unter der ein Stück als Übergang zwischen zwei Bögen
    /// (Riffel) gilt; darüber Bogenscheitel (Kolk).
    public static let ribbonRiffleBendLo = 0.2
    /// s. `ribbonRiffleBendLo`.
    public static let ribbonRiffleBendHi = 0.6
    /// Abstand Riffel → Riffel auf gerader Strecke, in Bandbreiten
    /// (Leopold-Wolman: 5–7 Gerinnebreiten).
    public static let ribbonRiffleSpacingWidths = 6.0
    /// Mindest-Bandbreite (Zellen) für diesen Abstand: sehr schmale Bänder
    /// wechselten sonst im Zellentakt.
    public static let ribbonRiffleMinWidthCells = 2.0
    /// Anteil, um den steiles Gefälle (`flows.z`) ein Stück zum Riffel macht.
    public static let ribbonRiffleSteepShare = 0.6
    /// Längsgefälle (Sim-Höhe je Zelle) einer Gefällestufe mit Weißwasser.
    public static let ribbonWhiteSlopeLo = 0.004
    /// s. `ribbonWhiteSlopeLo`.
    public static let ribbonWhiteSlopeHi = 0.012
    /// Engstelle: relativer Breitenverlust gegen den Lauf oberhalb
    /// (2 Bandbreiten).
    public static let ribbonConstrictionLo = 0.15
    /// s. `ribbonConstrictionLo`.
    public static let ribbonConstrictionHi = 0.4
    /// Zusammenfluss: Deckung eines früher gebauten Bands am Stützpunkt
    /// (das Ende des Zubringers taucht unter den Hauptlauf).
    public static let ribbonConfluenceLo = 0.05
    /// s. `ribbonConfluenceLo`.
    public static let ribbonConfluenceHi = 0.5
    /// Weißwasser-Anteil aus Engstelle, Zusammenfluss und steilem Riffel
    /// (die Stufe selbst zählt voll).
    public static let ribbonWhiteRiffleShare = 0.6

    /// Belüftete Oberfläche über einem Riffel (linear): heller, grünlich klar,
    /// kein Cyan (Nr. 3 fiel mit Helltürkis durch).
    public static let waterRiffleColor = (r: 0.06, g: 0.15, b: 0.14)
    /// Tiefen-Faktor über einem Riffel (`flows.x` = 1): seicht über die
    /// ganze Breite; im Kolk die volle Tiefe.
    public static let waterRiffleDepth = 0.6
    /// Farbe des Weißwassers (linear).
    public static let waterFoamColor = (r: 0.80, g: 0.85, b: 0.86)
    /// Stärke des Weißwassers (Deckung der Schaumflecken).
    public static let waterFoamAmount = 0.9
    /// Frequenz der Strömungsstreifen je Welteinheit (quer; längs um
    /// `ribbonRippleStretch` gestreckt). In der Ferne trägt ein Viertel davon
    /// (gröbere Flecken, die bei 8–10 px Laufbreite stehen bleiben).
    public static let waterFoamScale = 6.0
    /// Specular des FLIESSENDEN Wassers (Godot F0 = 0,16 · s²): weniger
    /// Himmel über dem Wasserkörper. Stillwasser behält `waterSpecular`.
    ///
    /// Gremium 3, Befund 6: 0,32 statt 0,25 — etwas mehr Himmel, damit der
    /// Lauf in der Totalen nicht matt wie Asphalt liegt.
    public static let waterRiverSpecular = 0.32
    /// Tiefe eines Sees (Raster-Wasser, linear): blauer und dunkler als der
    /// petrolgrüne Lauf, damit See und Fluss sich unterscheiden (Referenz f).
    ///
    /// Gremium 3, Befund 2b: näher am Lauf (vorher 0,008/0,040/0,095): das
    /// stehende Raster-Wasser las sich als anderes Wasser als das Band daneben.
    ///
    /// Gremium 4, Befund 3: noch näher an `waterDeepColor` (vorher
    /// 0,010/0,055/0,085): der Raster-See neben einem Band las sich als
    /// anderes Wasser.
    public static let waterLakeColor = (r: 0.011, g: 0.064, b: 0.084)
    /// Wolkenspiegelung auf Stillwasser (Seen, Altarme): Helligkeit der
    /// gespiegelten Wolkendeckung.
    ///
    /// Gremium 4, Befund 6: 0,39 statt 0,6 (× 0,65): die gespiegelten Wolken
    /// lasen sich auf Band und Raster-See als Eisfläche. Stand in Runde 4 als
    /// Faktor in beiden Shadern; der Wert geht dort linear ein, das Register
    /// ist die eine Quelle (Review #248).
    public static let waterCloudReflection = 0.39

    /// Raster-Wasser (Zubringer): Gefällestufe der Rinnensohle über die
    /// sichtbare Steigung `world_slope` (tan, mit Überhöhung) im
    /// Terrain-Shader. Ein Längsgefälle von 0,0015 Sim-Höhe je Zelle (Median
    /// der Bänder) ist sichtbar 0,23; Wände beginnen bei
    /// `rasterWallSlopeLo` (≈ 1,2).
    public static let rasterSteepLo = 0.3
    /// s. `rasterSteepLo`.
    public static let rasterSteepHi = 0.8

    /// Tiefen-Verschiebung im Band: `across` = UV.x (0 … 1), `bend` = UV2.y.
    /// Positiv = tiefer. Spiegel der Formel in `water.gdshader`.
    @inline(__always)
    public static func ribbonBendShift(across: Double, bend: Double) -> Double {
        ribbonBendDepth * ribbonOutward(across: across, bend: bend)
    }

    /// −1 … +1: +1 = Prallhang-Ufer, −1 = Gleithang-Ufer. Die Bandkante bei
    /// UV.x = 1 liegt auf der LINKEN Normalen der Fließrichtung (wie
    /// `BeltGeometry.nx/nz`); bei positiver Krümmung (Linksbogen) ist die
    /// Außenseite rechts, also UV.x = 0 — dieselbe Konvention wie der
    /// Gürtel-Stempel (`Terrain.beltStamp`).
    @inline(__always)
    public static func ribbonOutward(across: Double, bend: Double) -> Double {
        -(2 * across - 1) * max(-1, min(1, bend))
    }
}
