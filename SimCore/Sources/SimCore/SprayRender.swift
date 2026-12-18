/// Kalibrierung der Gischt an Stufen und Kaskaden der Fluss-Bänder (Issue #293).
///
/// Wie `CanopyRender` eine reine Render-Ableitung ohne Sim-Zustand. Ein
/// Höhenfeld hat je Zelle einen Wert und kann keinen fallenden Wasserschleier
/// darstellen; an einer Gefällestufe endet das Band an einer Kante („Aquädukt",
/// #249). Vorbild ist LightSpeed Photon (GDC 2023, Mao & Wu,
/// `docs/research-river-rendering.md` § 2): an Kanten aus Höhendifferenz und
/// Pegel Partikel spawnen, Zahl aus dem Durchfluss, ballistisch fallen lassen,
/// beim Auftreffen auflösen.
///
/// Zwei Hälften mit getrennten Lesern:
///  - WO Gischt entsteht (Stufe, Fallhöhe, Rate), rechnet
///    `SimRender.RiverSpray` auf der CPU aus dem fertigen Band-Mesh, einmal je
///    Band-Bau. Deterministisch und headless prüfbar; diese Schwellen
///    erreichen keinen Shader.
///  - WIE sie fliegt und aussieht (Schwerkraft, Wurf, Größe, Ausblenden in der
///    Entfernung), rechnet `game/shaders/spray.gdshader` je Partikel. Diese
///    Zahlen reisen über `SimRender.CalibrationRegistry` (Gruppe `spray`).
///
/// Maßstab: 1 Welt-Einheit ≈ 100 m (s. `CanopyRender`), eine Zelle der
/// Produktionswelt 0,156 Einheiten, Welt-Y = Sim-Höhe × `RenderContract.heightScale`.
///
/// Zeit: Alle Sekunden in diesem Vertrag (Raten je s, `throwSpeed`,
/// `gravity`, `billow`, `cycleSeconds`) laufen auf der Wasser-Uhr `u_time`
/// aus `Main.gd`, nicht in Echtzeit. Sie geht im Zeitraffer 2,5-mal, sonst
/// 0,7-mal so schnell wie die Echtzeit; ein Zyklus von 1,6 dauert also real
/// 0,64 s bzw. 2,3 s. Gewollt: Strömungsstriche, Schaum und Schimmer der
/// Bänder (`water.gdshader`) und der Korridor laufen auf derselben Uhr, die
/// Gischt bleibt damit im Takt des Wassers, das sie abwirft, und wechselt beim
/// Starten oder Anhalten des Zeitraffers ihr Tempo mit ihm (Review #302).
///
/// Wächter: `SimCoreTests/RiverSprayTests.swift`, End-to-End `game/tests/river_spray.gd`.
public enum SprayRender {

    // MARK: Auswahl der Stufen (CPU, SimRender.RiverSpray)

    /// Mindest-Fallhöhe (Welt-Y) des Wasserspiegels in der Bandmitte über
    /// `dropReachCells` stromab, ab der eine Stelle als Stufe zählt.
    /// 0,12 Welt-Y sind bei `RenderContract.heightScale` 24 nur 0,005
    /// Sim-Höhe, über drei Zellen also im Mittel 0,0017 je Zelle, unter dem
    /// Einsatz des Weißwassers im Band (`ribbonWhiteSlopeLo` 0,004 je Zelle).
    /// Die Schwelle ist damit NICHT ans Weißwasser gekoppelt: sie misst den
    /// Sprung der GEMALTEN Wasserfläche, und der entsteht vor allem dort, wo
    /// das Band an einer Kante endet und tiefer weiterläuft (`emitRibbon`
    /// legt jede Kante auf ihr Gelände). Dort zeigt das Band einen stumpfen
    /// Absatz, den die Gischt verdecken soll. Gewählt nach den Bildern
    /// (Seed 7, Jahr 20.000, `docs/look/river-spray/`; die Quellenzahl je
    /// Fassung der Auswahl steht dort unter § Auswahl). Die in Nahsicht
    /// geprüften Quellen sitzen an sichtbaren Absätzen des Bands.
    public static let dropMin = 0.12

    /// Weg stromab (Zellen), über den die Fallhöhe gemessen wird. Kurz genug,
    /// dass eine lange gleichmäßige Rampe nicht zur Stufe wird, lang genug für
    /// die Stützpunkt-Abstände der Bänder (bis ~1,5 Zellen).
    public static let dropReachCells = 3.0

    /// Fallhöhe (Welt-Y), ab der die Rate voll ist; darunter wächst sie linear
    /// ab `dropMin`.
    public static let dropFull = 0.4

    /// Mindest-Deckkraft des Bands an der Stufe: ein ausgeblendetes Band
    /// (Verdeckung, Einwachsen, Versiegen) wirft keine Gischt.
    public static let minAlpha = 0.3

    /// Mindest-Korridor-Anteil (`RibbonMesh.profile.x`) an Kante und Fuß der
    /// Stufe. Er ist 1 auf Land und läuft zu See- und Meeresspiegeln hin auf 0
    /// aus; dort springt das Band auf den Spiegel. Gemessen Seed 7, Jahr
    /// 20.000 (erste Fassung der Auswahl): ohne diese Sperre waren es 62 statt
    /// 56 Quellen, die sechs zusätzlichen an Mündungen und Seen auf dem
    /// Spiegel.
    public static let minCorridorPresence = 0.999

    /// Mindestabstand zweier Quellen (Zellen). Auf einer langen Kaskade folgen
    /// sonst Quelle auf Quelle; eine je ~6 Zellen liest sich als Folge von
    /// Stufen.
    public static let spacingCells = 6.0

    /// Höchstzahl der Quellen in der Welt; bei Überschuss bleiben die mit der
    /// höchsten Rate. Deckel der Partikel-Kosten.
    public static let maxEmitters = 96

    /// Partikel je Sekunde je Quelle bei voller Fallhöhe, bezogen auf
    /// (Bandbreite in Zellen)². Die Bandbreite folgt w ∝ √Q
    /// (`WaterRender.ribbonHalfWidthCells`), die Rate damit dem Abfluss.
    public static let ratePerWidthSquared = 2.0

    /// Rate einer Quelle (Partikel/s): Untergrenze, damit auch ein schmaler
    /// Bach an der Stufe sichtbar sprüht, und Obergrenze je Quelle.
    public static let rateMin = 8.0
    /// s. `rateMin`. 40 statt der ersten 60: `RiverSpray.gd` deckelte je
    /// Quelle bei 64 Partikeln, über 40/s (64 / `cycleSeconds`) sahen alle
    /// Quellen gleich aus (Review #302). Jetzt ist `rateMax × cycleSeconds`
    /// der Deckel selbst; 96 Quellen × 64 Partikel ist der gemessene
    /// Deckelfall des Hochladens (Wächter: `RiverSprayTests`).
    public static let rateMax = 40.0

    // MARK: Flug und Aussehen (spray.gdshader)

    /// Schwerkraft (Welt-Einheiten/s²) der BAHNFORM, nicht der Fallzeit: Seit
    /// die Phase am festen Zyklus hängt (`cycleSeconds`), fällt jedes Partikel
    /// unabhängig von der Fallhöhe in `cycleSeconds / (1 + afterImpact)`
    /// ≈ 1,19 s. Die Schwerkraft legt nur fest, wie weit es in dieser Zeit
    /// stromab geworfen wird (`throwSpeed · √(2·Fallhöhe/gravity)`) und wie
    /// weit der Nebel danach aufquillt. Physikalisch wären es 0,098 (9,81 m/s²
    /// bei 100 m je Einheit); dreifach hält den Wurf bei der Überhöhung kurz.
    public static let gravity = 0.3

    /// Wurfgeschwindigkeit stromab (Welt-Einheiten/s) an der Kante, je Partikel
    /// zwischen 0,5- und 1-fach gestreut.
    public static let throwSpeed = 0.12

    /// Seitliche Streuung über die Bandbreite (Anteil der halben Breite).
    public static let lateralSpread = 0.9

    /// Auftrieb des Sprühnebels: Aufwärtsgeschwindigkeit (Einheiten/s) am
    /// Aufschlag, mit der die Wolke unten aufquillt statt zu verschwinden.
    public static let billow = 0.08

    /// Partikelgröße (Welt-Einheiten, Kantenlänge) am Start und am Aufschlag.
    public static let sizeStart = 0.06
    /// s. `sizeStart`.
    public static let sizeEnd = 0.24

    /// Anteil der Lebenszeit nach dem Aufschlag (Aufquellen und Auflösen),
    /// bezogen auf die Fallzeit (Bahn und Ausblenden im Shader).
    public static let afterImpact = 0.35

    /// Zyklusdauer eines Partikels (s): die Phase hängt nur an ihr und an
    /// der Zeit. Hinge sie an der Lebenszeit (aus der Fallhöhe), würfelte
    /// jede kleine Fallhöhen-Änderung beim Band-Bau die Phasen neu, sobald
    /// die Uhr groß ist (Zeitraffer, Review #302). Die ganze Bahn (Fall und
    /// Aufquellen) läuft in dieser Zeit ab, bewusst für jede Fallhöhe gleich
    /// schnell: eine Stufe von 0,12 Welt-Y fällt damit langsamer als frei,
    /// eine von 1,0 rund 2,2-mal schneller. Die Partikelzahl je Quelle ist
    /// Rate × Zyklusdauer.
    public static let cycleSeconds = 1.6

    /// Deckkraft eines Partikels (vor dem weichen Rand und dem Ausblenden).
    public static let opacity = 0.3

    /// Kameraabstand (Welt-Einheiten), ab dem die Gischt ausdünnt, und ab dem
    /// sie ganz fehlt. Die Nahsicht-Kameras liegen bei 9–14, die Totale
    /// (`RS_CAMERA=diorama`) bei rund 150: dort ist eine Stufe wenige Pixel
    /// groß und Gischt nur Flimmern.
    public static let fadeNear = 18.0
    /// s. `fadeNear`.
    public static let fadeFar = 45.0

    /// Farbe der Gischt (linear), leicht bläulich gegen reines Weiß.
    public static let color = (r: 0.90, g: 0.94, b: 0.97)
}
