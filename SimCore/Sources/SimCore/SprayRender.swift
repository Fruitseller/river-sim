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
/// Wächter: `SimCoreTests/RiverSprayTests.swift`, End-to-End `game/tests/river_spray.gd`.
public enum SprayRender {

    // MARK: Auswahl der Stufen (CPU, SimRender.RiverSpray)

    /// Mindest-Fallhöhe (Welt-Y) des Wasserspiegels in der Bandmitte über
    /// `dropReachCells` stromab, ab der eine Stelle als Stufe zählt.
    /// 0,12 Einheiten ≈ 12 m bei 0,47 Einheiten Weg: rund 15 % Gefälle über
    /// drei Zellen. Das Weißwasser im Band setzt mit `ribbonWhiteSlopeHi`
    /// (0,012 Sim-Höhe je Zelle ≈ 18 %) voll ein; die Gischt sitzt damit auf
    /// den Stufen, die im Band schon weiß schäumen, und nicht auf jeder Riffel.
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
    /// 20.000: ohne diese Sperre waren es 62 statt 56 Quellen, die sechs
    /// zusätzlichen an Mündungen und Seen auf dem Spiegel.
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
    /// s. `rateMin`.
    public static let rateMax = 60.0

    // MARK: Flug und Aussehen (spray.gdshader)

    /// Schwerkraft (Welt-Einheiten/s²). Physikalisch wären es 0,098 (9,81 m/s²
    /// bei 100 m je Einheit); bei der Überhöhung und dem Zeitraffer-Maßstab
    /// fiele die Gischt damit wie in Zeitlupe. Dreifach: eine Stufe von 0,3
    /// Einheiten fällt in rund 1,4 s.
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
