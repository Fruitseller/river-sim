/// Kalibrierung der geomorphologischen Materialverteilung (Issue #174, Paket D).
///
/// Wie `CanopyRender` eine reine Render-Ableitung ohne Sim-Zustand: nichts
/// hier ändert Physik. Das Land bekommt die
/// Materialien, die die Vorlagen tragen: grauer Fels auf steilen, konvexen
/// Formen, Schutthalden darunter, Gletschereis getrennt vom Schnee, brauner
/// Rohboden nur auf frisch gestörten Flächen und eine helle Talboden-Wiese.
///
/// WO ein Material liegt, rechnet `SimRender.TerrainColorRenderer` als Gewicht
/// je Sim-Zelle (`surfaces` und `covers`), einmal je Terrain-Update.
///
/// Steigungen sind WELTsteigungen (dy/dx in Welteinheiten, mit
/// `RenderContract.heightScale`), gemessen über `Terrain.macroSlope` (±2
/// Zellen, die EINE Quelle der Makro-Steigung, AGENTS.md) und umgerechnet wie
/// in `ForestCanopyMask`; damit sind die Winkel unten dieselben, die man im
/// Bild sieht.
///
/// Flächenanteile auf den Seeds 1337, 42 und 20 in den Jahren 2000, 20.000 und
/// 100.000 (Gewicht ≥ 0,5, % des Landes, bei Einführung in #174 gemessen):
/// Fels 7,5–23,5, Halde 2,1–10,6, Talboden 5,3–15,6, Wald 7,8–22,1 (davor
/// Fels 0,4–1,6, Wald 8,5–22,6). Verworfene Werte stehen bei den Konstanten.
///
/// Wächter: `SimCoreTests/MaterialTests.swift`.
public enum MaterialRender {

    // MARK: Fels (G-Kanal von `surfaces`)

    /// Weltsteigung, ab der Fels durchbricht, und ab der er die Zelle deckt
    /// (1,50 ≈ 56°, 2,60 ≈ 69°). Die Matrix-Welten sind steil (Median der
    /// Weltsteigung 0,9–1,3, p90 2,2–2,8); so trifft der Fels die steilsten
    /// 13–24 % des Landes. Mit 0,70/1,20
    /// waren es 52–63 %, und der Wald fiel auf ein Viertel. Vor #174 setzte
    /// der Fels erst bei `macroSlope` 0,004 ein und lag UNTER der Vegetation,
    /// die bis fast in die Senkrechte gewichtet war: unter 1,5 % des Landes
    /// trugen Fels, die Hänge lasen sich als brauner Boden mit grünem Schleier.
    public static let rockSlopeLo = 1.50
    public static let rockSlopeHi = 2.60

    /// Konvexität: Sim-Höhe der Zelle minus Mittel der vier Nachbarn im Abstand
    /// 2 (dieselbe Stencil-Weite wie `macroSlope`), in Welteinheiten. Positiv
    /// auf Graten und Rippen, negativ in Rinnen und Hangfüßen. Bei
    /// `convexRef` verschiebt sie die Fels-Schwellen um den vollen
    /// `convexSlopeShift`: auf Graten bricht Fels früher durch, in Rinnen
    /// später (dort sammelt sich Schutt).
    public static let convexRef = 0.12
    public static let convexSlopeShift = 0.50

    // MARK: Schutthalden (R-Kanal von `covers`)

    /// Reichweite der Halde unter einer Felswand in Zellen (3 ≈ 47 m): so weit
    /// wird der Fels quer verbreitert (Maximum-Filter), bevor die Halde ihn
    /// als Quelle sieht.
    public static let screeReachCells = 3

    /// Verbreiterter Felsanteil, ab dem eine Halde entsteht, und ab dem sie
    /// voll ist.
    public static let screeSourceLo = 0.55
    public static let screeSourceHi = 0.90

    /// Weltsteigung der Halde: steigend von `screeSlopeLo` (≈ 30°) bis
    /// `screeSlopeHi` (≈ 39°), dem Schüttwinkel; steiler übernimmt der Fels.
    /// Auf flachem Boden unter der Wand läuft die Halde aus.
    public static let screeSlopeLo = 0.58
    public static let screeSlopeHi = 0.80

    /// Hohlform der Halde: Konkavität (−Konvexität, Welteinheiten), ab der
    /// die Halde voll steht. Gerade Hänge und Rippen tragen keine Halde.
    /// Ohne diese Bedingung lagen 11–22 % des Landes als Halde da, weil auf
    /// den steilen Welten fast jeder Hang in Reichweite einer Wand liegt.
    public static let screeConcavity = 0.06

    /// Wann Bewuchs dem Mineral weicht: Fels- plus Haldenanteil, ab dem die
    /// Vegetation zurückgeht, und ab dem sie fehlt. Darunter füllen Fels und
    /// Schutt nur den unbewachsenen Rest (wie vor #174 der Fels). Ohne diese
    /// Stufe kostete jeder Teil-Felsanteil auf den steilen Matrix-Welten
    /// (Median-Weltsteigung 0,9–1,3) Bewuchs, und der Wald fiel auf Seed 1337
    /// bei Jahr 2000 von 8,5 auf 6,0 % des Landes.
    public static let vegYieldLo = 0.4
    public static let vegYieldHi = 0.9

    // MARK: Gletschereis (G-Kanal von `covers`)

    /// Blankes Eis liegt nur im Zehrgebiet: Temperatur (`Terrain.temperature`,
    /// °C), ab der das Eis aus dem Firn tritt, und ab der es voll blank ist.
    /// Die Gleichgewichtslinie liegt dort, wo `updateIce` zu schmelzen beginnt
    /// (0 °C). Darüber ist der Gletscher Firn und liest sich als Schnee (weiß),
    /// darunter als bläuliche Zunge; so ist er vom Schnee unterscheidbar
    /// (Vorlage B/C). Gemessen (Seed 1337, Jahr 2000): ohne diese Trennung war
    /// jede kalte Zelle „blankes Eis", weil der Schnee im Nährgebiet zu Eis
    /// wird und die Schneedeckung dort klein bleibt.
    ///
    /// Seit der Entkopplung der Eis-Firn-Grenze (`SimConfig.iceFirnTemp`, −2 °C,
    /// Issue #174) gelten beide Werte RELATIV zu ihr: die Gleichgewichtslinie
    /// des Gletschers ist dort, wo `updateIce` Firn bildet, nicht mehr an der
    /// 0-°C-Isotherme des Schnees. Mit dem festen 0 °C lag die Zunge zwischen
    /// −2 und 0 °C als Firn unter dem Schnee, und im Bild war kein Gletscher vom
    /// Schneefeld zu unterscheiden (Abnahmepunkt 36).
    public static let firnTempLo = -1.0
    public static let firnTempHi = 1.0

    /// Wie stark frischer Schnee das Eis zusätzlich zudeckt: blankes Eis ×
    /// (1 − `iceSnowHide` × Schneedeckung × (1 − Zehranteil)). Im Zehrgebiet
    /// schmilzt der Winterschnee auf dem Gletscher jeden Sommer ab; die
    /// Schneedecke der Sim ist ein Jahresmittel und deckte dort sonst die
    /// Zunge zu. Im Nährgebiet (Zehranteil 0) bleibt der Gletscher Firn.
    public static let iceSnowHide = 0.85

    // MARK: Schnee an Steilflanken (B-Kanal von `surfaces`)

    /// Weltsteigung, ab der Schnee von einer Flanke abgleitet, und ab der sie
    /// schneefrei ist (1,4 ≈ 55°, 2,2 ≈ 66°, Weltsteigung samt Höhenskala, also die
    /// Steigung, die man im Bild sieht). Steile Wände halten keinen
    /// Schnee, er geht als Lawine ab (dieselbe Physik wie der Firn-Abgang
    /// des Eises, `SimConfig.iceAvalancheSlopeLo/Hi`, dort in Sim-Steigung).
    /// Ohne das deckte die Kälte jede Wand über der Schneegrenze weiß zu, und
    /// Hörner, Grate und Karwände lasen sich als weiße Tafeln (Befund #174,
    /// Seeds 1337/20, Nahansicht des Kamms). Gemessen (Seed 1337, Jahr 20.000,
    /// Zellen über 0,5): Schnee liegt mit einer mittleren Weltsteigung von 1,36,
    /// 44 % über 1,5. Verworfen: 0,8/1,5 (Diorama fast nur graue Gipfel) und
    /// 1,2/2,0 (Grate in der Diorama-Kamera grauer als die Vorlagen von #174;
    /// mit 1,4/2,2 hält der Kamm sichtbar mehr Schnee, die Wände bleiben Fels).
    public static let snowShedSlopeLo = 1.4
    public static let snowShedSlopeHi = 2.2

    /// Dasselbe für die EIS-Deckung im Bild, steiler angesetzt (1,6 ≈ 58°,
    /// 2,6 ≈ 69°): Hängegletscher halten sich steiler als Schnee, darüber bricht Eis
    /// in Séracs ab. Die Sim behält ihr Eis (die Maske `underIce` und der
    /// Abtrag bleiben unberührt), nur die Kältedeckung im Render weicht dem
    /// Fels. Gemessen (Seed 1337, Jahr 20.000, Zellen über 0,5): Eis liegt mit
    /// einer mittleren Weltsteigung von 1,31, 42 % davon über 1,5 — ohne diese
    /// Abstufung blieben die Wände weiß, auch wenn der Schnee abglitt.
    /// Verworfen: 1,4/2,4 zusammen mit Schnee 1,2/2,0 (Grate zu grau, s. oben).
    public static let iceShedSlopeLo = 1.6
    public static let iceShedSlopeHi = 2.6

    // MARK: Rohboden (B-Kanal von `covers`)

    /// Störungsgrad (`Terrain.disturb`, Pinsel), ab dem brauner Rohboden
    /// sichtbar wird, und ab dem er die Zelle deckt. Er klingt mit der
    /// Regeneration der Sim ab (`disturbanceRecoveryYears`). Anderswo ist
    /// unbewachsener Boden kein Braun mehr, sondern Trockenrasen bzw. in der
    /// Höhe steiniger Grund.
    public static let rawDisturbLo = 0.04
    public static let rawDisturbHi = 0.30

    // MARK: Bewuchs und Makrofarbe (`colors` und R-Kanal von `surfaces`)

    /// Höchstes Vegetationsgewicht eines Standorts: ein bewachsener Hang
    /// bleibt zu 22 % Grundton. Eine Zahl für ZWEI Stellen im
    /// `TerrainColorRenderer`: den Bewuchs-Anteil, der Farbe und Gewicht
    /// speist, und den Deckel nach dem Gürtel-Zuschlag
    /// (`BarMaterial.vegShift`: Pionier-Grün darf das Gewicht nicht über das
    /// heben, was der Bewuchs selbst erreichen kann). Bis zum Review von #174
    /// stand sie dort als zwei Literale; wer eines änderte, verschob den
    /// Deckel gegen den Anteil.
    public static let vegAmountMax = 0.78

    /// Makrofarbe unter Fels und Halde: je Gewicht `rock + scree` wandert
    /// die Farbe zu diesem Ton, sonst trüge jede Felswand den Grünstich des
    /// Habitats darunter. Im Ton des Felses (Befund #174 „Fels zu hell"): mit
    /// 0,37 hob die Beimischung allein jede Wand um ein Drittel über ihren
    /// eigenen Grauton.
    public static let mineralTint = (r: 0.13, g: 0.13, b: 0.135)

    // MARK: Talboden-Wiese (A-Kanal von `covers`)

    /// Talboden = flach (Weltsteigung unter `valleySlopeLo` voll, ab
    /// `valleySlopeHi` nicht mehr) UND unterhalb des Nadelwald-Bands
    /// (`HeightBands.coniferLow/High`, #152). Dort ist die Wiese hell und
    /// saftig statt des Hangtons. Zweite Quelle (Maximum): die Aue, also
    /// Bänke, deren Sand-Fenster vorbei ist (`Terrain.barAge` über
    /// `WaterRender.barSandYearsLo/Hi`, ohne Steigungs- und Höhentor: der
    /// Gürtel liegt zu 83–97 % über `coniferLow`, Messcode zuletzt
    /// `git show 9b200936:SimCore/Tests/SimCoreTests/RiverBeltRender.swift`).
    public static let valleySlopeLo = 0.10
    public static let valleySlopeHi = 0.30
}
