/// Bedeutung und Einheit je Inventarfeld, abgeleitet aus den Doc-Kommentaren
/// an `Terrain` (`SimCore/Sources/SimCore/Terrain.swift`, Kopf der Klasse) und
/// `TerrainState`. Höhen sind Sim-Einheiten (normiert, Meer bei `cfg.sea`);
/// Welt-Y in Godot = Sim-Höhe × `height_scale`.
///
/// Ein Feld, das hier fehlt (neu im Inventar), wird trotzdem exportiert, mit
/// dem Hinweis auf die fehlende Beschreibung; nachtragen genügt.
enum FieldDocs {
    /// Name im Inventar → Beschreibung für `desc` im Manifest.
    static let loaded: [String: String] = [
        "h": "Geländehöhe = rock + sed, Sim-Einheiten (Welt-Y = h · height_scale); Eis liegt NICHT in h",
        "rock": "hartes Grundgestein, Höhe der Felsoberfläche, Sim-Einheiten",
        "sed": "lockeres Sediment (Mächtigkeit über dem Fels), Sim-Einheiten",
        "upliftBase": "tektonisches Hebungsfeld (±, typ. −2…2, dimensionslos), fix je Seed bis auf Pinsel-Kopplung",
        "rain": "Luftfeuchte/Niederschlag (orographisch, Wind von Westen), relativ, dimensionslos; Stand des letzten computeRain",
        "rainWeight": "Abfluss-Gewicht aus rain, normiert auf Landmittel 1, über See 1.0, dimensionslos",
        "lithHardness": "Gesteinshärte −1 = weichstes … +1 = härtestes Gestein (Schichtwelle + Provinz), dimensionslos",
        "lithErodeK": "relative Erodierbarkeit = max(0.05, 1 − lithContrast · lithHardness), Mittel ≈ 1, dimensionslos",
        "lithBed": "Referenzhöhe der Schichtebene (geneigte Ebene + Faltung), fix je Seed, Sim-Einheiten; Schichtkoordinate = (h − lithBed) / lithLayerThickness",
        "lithProvince": "großräumige Härte-Provinz −1…1 (Batholith ↔ Sedimentbecken), fix je Seed, dimensionslos",
        "temperature": "Lufttemperatur in °C: T₀ − Γ · max(0, h − sea); Meer trägt T₀",
        "snow": "Schneedecke als Schneewasser-Äquivalent (SWE), abstrakt; 1.0 ≙ voll ausgebildete Dauerschneedecke",
        "ice": "Eisdicke als Auflage über dem Bett (h), Höheneinheiten (Sim)",
        "veg": "Vegetationsdichte 0…1",
        "riparian": "Flussnähe 0…1 (gedämpfte Dilatation der Wassermaske), Eingang der Auwald-Klasse",
        "barAge": "Alter der Gleithang-Bank in Sim-Jahren seit Ablagerung, −1 = keine Bank; Scroll-Bars sind Isolinien",
        "hf": "gefüllte Oberfläche (Priority-Flood): See wo hf > h, Sim-Einheiten",
        "waterLevel": "Darstellungs-Seespiegel (folgt hf ratenbegrenzt, nie über hf), Sim-Einheiten; Wassertiefe = waterLevel − h",
        "lakeBalance": "Bilanz-Seespiegel abflussloser Becken (Zufluss gegen Verdunstung), Sim-Einheiten; außerhalb solcher Becken ≈ hf oder veraltet",
        "saltCrust": "Salzkruste 0…1 auf trockengefallenem Beckenboden (Playa)",
        "endorheicInflow": "gemessener Zufluss abflussloser Becken, Abfluss-Einheiten wie area (Weltfläche); sonst 0",
        "area": "D8-Einzugsgebiet = Abfluss: Weltfläche (cell²) × Abfluss-Gewicht, aufsummiert; area / cell² = Zellen. Speist die Erosion",
        "areaMFD": "Multi-Flow-Einzugsgebiet (Freeman), gleiche Einheit wie area; NUR Render/Braiding",
        "streamMap": "Stream-Map 0…1: zeitgemittelte Tropfenpfade, gesättigt (streamRate / (streamRate + r0)); wo Wasser wirklich fließt",
        "streamRate": "EWMA der Tropfenbesuche je Jahr (Grundlage der streamMap), Besuche/Jahr",
        "disturb": "Störungsgrad 0…1 nach Pinsel-Eingriff (klingt exponentiell ab); > 0 = frische Baustelle",
        "regenPending": "offenes Regenerations-Budget nach Pinsel-Eingriff, Höheneinheiten (Sim), ±",
        "receiver": "D8-Abfluss-Nachbar als Zellindex j·n + i, −1 = Senke/Meer",
        "order": "Pop-Reihenfolge des Priority-Flood (aufsteigende Füllhöhe): Liste von Zellindizes, KEIN Zellfeld",
        "floodParent": "Zelle, von der der Priority-Flood diese Zelle erreicht hat (Zellindex, Richtung Auslass), −1 = Randsaat",
        "vegClass": "Vegetationsklasse: 0 kahl · 1 Gras · 2 Wald · 3 Auwald",
        "endorheicBasin": "Becken-Rolle: 0 kein verdunstungs-limitiertes Becken · 1 trockengefallener Boden (Playa) · 2 Wasserfläche (terminale Senke)",
        "isChannel": "1 = Zelle unter einer Mäander-Zentrumslinie (Kanalmaske), sonst 0",
        "playaBed": "1 = Zielmaske der Salzkruste (trockengefallen, substanziell überflutet gewesen), sonst 0",
    ]

    /// Inventarfelder, die keine n×n-Karte sind.
    static let listFields: Set<String> = ["order"]
}
