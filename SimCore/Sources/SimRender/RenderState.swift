import Foundation
import SimCore

/// Wie sich das Terrain geändert hat (Argument von `RenderState.invalidate`).
enum TerrainChange {
    /// Die Sim ist fortgeschritten (`step`): Render-Gedächtnisse laufen weiter.
    case advanced
    /// Pinsel oder Nachzug danach (`sculpt`, `brush`, `recomputeFlow`):
    /// dieselbe Welt, aber kein Gedächtnis darf den alten Stand zeigen.
    case edited
    /// Eine ANDERE Welt (neu generiert oder geladen).
    case replaced
}

/// Der Render-Zustand EINER Welt: die zustandstragenden Renderer mit
/// Arbeitspuffern und Dirty-Snapshot, die Caches der zustandslosen Pässe
/// `TerrainColorRenderer` (Issue #93), `WaterProtectMask` (Issue #154) und
/// `ForestCanopyMask` (Issue #152) und das Gedächtnis der Waldmaske.
///
/// Es gibt genau EINEN Einstieg für Weltänderungen (`invalidate`); der
/// Unterschied zwischen „dieselbe Welt hat sich geändert" und „es ist eine
/// ANDERE Welt" ist ein benannter Parameter statt zweier Aufrufstellen.
///
/// Wie die Renderer selbst liest der Typ das Terrain und ändert es nie; die
/// Physik bleibt vollständig in `SimCore`. Die WELT reist deshalb als Parameter
/// durch jeden Einstieg und wohnt nicht hier: Besitzer des `Terrain` ist die
/// Welt-Sitzung.
///
/// Gefahren wird er nur über `frame` und `invalidate` (Issue #214). Die
/// reihenfolgeabhängigen Einzelschritte (Bänder bauen/markieren, Wasserfeld,
/// Masken, Material, Fahnen) laufen NUR in der Reihenfolge des Frames; die
/// Wächter beobachten ihre Zwischenergebnisse über `@testable`.
final class RenderState {

    /// Band-Neubau erst ab dieser Knoten-Verschiebung (Zellen). Struktur-
    /// Änderungen (Cutoff, neuer/verschwundener Kanal) melden ein Riesen-Delta
    /// und bauen damit im nächsten Frame.
    static let ribbonRebuildDelta = 0.05

    private let waterField = WaterFieldRenderer()
    private let ribbons = RiverRibbonRenderer()

    /// Farbe und Materialgewichte entstehen gemeinsam und bleiben bis zur
    /// nächsten Terrain-Änderung gepuffert: die teure Standortauswertung läuft
    /// nur einmal.
    private var materials: TerrainColorRenderer.Buffers?
    /// Nasse Wiese des zuletzt ausgelieferten Wasserfelds (Issue #174 C,
    /// `WaterFieldRenderer.wetMeadow`). Sie geht ins Material (`WetMeadow`)
    /// und in die Schutzmaske; ändert sie sich, fällt der Material-Cache.
    private var visibleWetMeadow: [Bool] = []
    /// Nasse Wiese des zuletzt ausgelieferten Wasserfelds (leer vor dem ersten).
    var wetMeadowMask: [Bool] { visibleWetMeadow }
    /// Bandkern des letzten Baus (`RiverRibbonRenderer.bandVisibleCoverage`),
    /// für die Wächter der Waldmaske.
    var bandCore: [Double] { ribbons.bandVisibleCoverage }

    /// Dichte der Sedimentfahnen (Issue #174 C, `SedimentPlume`), gepuffert
    /// bis zur nächsten Terrain-Änderung.
    private var plumeCache: [Float]?

    /// Material des Mäandergürtels (Issue #174 C2): Sand, Scroll-Rippen,
    /// Altarm-Verlandung. Liest nur das Terrain, fällt also mit dem
    /// Material-Cache; Farbe und Schutzmaske lesen DASSELBE Feld.
    private var barCache: BarMaterial.Field?

    /// Schutzmaske (R8), gepuffert bis sich eine ihrer beiden Quellen ändert:
    /// das zuletzt ausgelieferte Wasserfeld (`visibleWater`) oder die
    /// Bandabdeckung (`buildRiverRibbons`).
    private var protectMaskCache: [UInt8]?
    /// Das zuletzt ausgelieferte Wasserfeld. Die Masken folgen ihm; ein eigenes
    /// Nachrechnen kostete einen zweiten Wasserfeld-Lauf (~13 ms).
    private var visibleWater: [UInt8]?

    /// Waldmaske des Kronendachs (R8). Sie liest Materialgewichte UND
    /// Schutzmaske und fällt deshalb mit beiden (`dropMasks`).
    private var forestMaskCache: [UInt8]?
    /// Lichtungs-Rauschen: hängt nur an Gittergröße und Weltbreite, einmal
    /// gerechnet.
    private var clumpField: [Float] = []
    /// Auwald-Rauschen (Look-Iteration 12), wie `clumpField` einmal gerechnet.
    private var riparianNoise: [Float] = []
    private var clumpWorld = 0.0
    /// Gedächtnis der Waldmaske (Issue #167, s. `ForestCanopyMask.regrow`):
    /// der zuletzt gezeigte Wald je Zelle und das Sim-Jahr dazu. Leer = kein
    /// Gedächtnis, die nächste Maske übernimmt das Ziel.
    private var forestMemory: [Float] = []
    /// Seit dem letzten Band-Bau gab es einen Welt-Eingriff (`.edited`): der
    /// nächste Frame baut die Bänder neu (s. `rebuildRibbonsIfDue`).
    private var editedSinceRibbonBuild = false
    private var forestMemoryYear = 0.0

    /// Schutz- und Waldmaske fallen immer gemeinsam: die Waldmaske endet an
    /// der Schutzmaske, ein veralteter Wald stünde sonst über neuem Wasser.
    private func dropMasks() {
        protectMaskCache = nil
        forestMaskCache = nil
    }

    // MARK: - Invalidierung (DER eine Einstieg)

    /// Meldet, dass sich das Terrain geändert hat: der Material-Cache fällt,
    /// die nächste Abfrage rechnet gegen den frischen Stand. `change` sagt,
    /// WIE (s. `TerrainChange`).
    ///
    /// `.replaced` = es ist eine ANDERE Welt (neu generiert oder geladen).
    /// Dann fällt zusätzlich der Dirty-Snapshot der Bänder, damit der nächste
    /// Frame sie neu baut, statt über eine Delta-Heuristik gegen eine fremde
    /// Welt zu prüfen (ohne Vergleichsstand meldet er „riesig", 1e9 — weit über
    /// `ribbonRebuildDelta`).
    ///
    /// `.edited` und `.replaced` setzen außerdem das Gedächtnis der Waldmaske
    /// zurück (Issue #167): nach Pinsel, Neugenerieren und Laden steht der Wald
    /// sofort dort, wo er hingehört, statt über Jahrhunderte nachzuwachsen.
    /// Nur `.advanced` lässt ihn nachwachsen.
    func invalidate(_ terrain: Terrain, _ change: TerrainChange) {
        materials = nil
        plumeCache = nil
        barCache = nil
        dropMasks()
        if change == .edited { editedSinceRibbonBuild = true }
        if change != .advanced {
            forestMemory = []
            // Pinsel, Laden, Neugenerieren zeigen den Stand sofort, ohne
            // versiegende Arme; eine andere Welt verwirft auch die Deckung.
            ribbons.endTransitions(otherWorld: change == .replaced)
        }
        guard change == .replaced else { return }
        // Eine ANDERE Welt: das alte Wasserfeld passt nicht mehr dazu.
        visibleWater = nil
        visibleWetMeadow = []
        ribbons.invalidateSnapshot()
    }

    // MARK: - Frame (Issue #94)

    /// Die Felder eines Frames, in der einzigen gültigen Reihenfolge:
    /// Bänder → Wasserfeld (liest `bandChannelFlags`/`bandCoverage` DIESES
    /// Baus) → Schutzmaske (liest beides) → Waldmaske (liest die Schutzmaske).
    func frame(_ terrain: Terrain) -> RenderFrame {
        let rebuilt = rebuildRibbonsIfDue(terrain)
        // Vor den übrigen Puffern: Material und Masken lesen dieses Wasser.
        let water = waterFieldBytes(terrain)
        return RenderFrame(
            water: water,
            colors: terrainColorBytes(terrain), surfaces: terrainSurfaceBytes(terrain),
            covers: terrainCoverBytes(terrain), flowDetail: flowDetailBytes(terrain),
            protectMask: protectMaskBytes(terrain), forestMask: forestMaskBytes(terrain),
            plume: sedimentPlume(terrain), ribbonsRebuilt: rebuilt)
    }

    /// Bänder neu bauen, wenn sich die Zentrumslinien merklich bewegt haben.
    ///
    /// Nach einem Welt-Eingriff (Pinselstrich samt Nachzug) baut der Frame
    /// IMMER: die Bänder lesen außer den Zentrumslinien auch Gelände, Abfluss
    /// und Seespiegel (Breite, Deckkraft, sichtbarer Kern); der Pinsel ändert
    /// die, ohne die Zentrumslinien merklich zu verschieben. Vorher blieb der
    /// Bau des Vor-Pinsel-Stands stehen, und erst das Laden des Spielstands
    /// baute neu: Wald und Schutzmaske wichen nach dem Laden ab (Review Neon
    /// Nr. 5, Wächter `RenderFrameTests`).
    private func rebuildRibbonsIfDue(_ terrain: Terrain) -> Bool {
        // Ein laufender Übergang (Einwachsen, Versiegen) baut auch ohne
        // Knoten-Bewegung weiter, sonst bliebe er mitten im Vorgang stehen.
        guard editedSinceRibbonBuild || riversMaxDelta(terrain) > Self.ribbonRebuildDelta
                || ribbons.inTransition else { return false }
        buildRiverRibbons(terrain, hscale: RenderContract.heightScale,
                          lift: RenderContract.riverLift)
        markRiversBuilt(terrain)
        editedSinceRibbonBuild = false
        return true
    }

    // MARK: - Material-Puffer (Farbe + Gewichte, gemeinsam berechnet)
    //
    // Diese Puffer entstehen im Frame nach dem Wasserfeld: dessen nasse Wiese
    // geht ins Material.

    /// Großräumige Biom-/Höhen-Farbe als RGBA8-Puffer.
    func terrainColorBytes(_ terrain: Terrain) -> [UInt8] {
        cachedMaterials(terrain).colors
    }

    /// R = Vegetation, G = freier Fels, B = Schnee/Eis, A = Lithologie-Härte.
    func terrainSurfaceBytes(_ terrain: Terrain) -> [UInt8] {
        cachedMaterials(terrain).surfaces
    }

    /// R = Schutthalde, G = blankes Gletschereis, B = Rohboden,
    /// A = Talboden-Wiese (Issue #174 D).
    func terrainCoverBytes(_ terrain: Terrain) -> [UInt8] {
        cachedMaterials(terrain).covers
    }

    private func cachedMaterials(_ terrain: Terrain) -> TerrainColorRenderer.Buffers {
        if let materials { return materials }
        let buffers = WetMeadow.apply(TerrainColorRenderer.buffers(terrain, bars: barMaterial(terrain)),
                                      mask: visibleWetMeadow)
        materials = buffers
        return buffers
    }

    // MARK: - Sedimentfahnen (Issue #174 C)

    /// Dichtefeld der Sedimentfahnen (Float32, n×n) — s. `SedimentPlume`.
    func sedimentPlume(_ terrain: Terrain) -> [Float] {
        if let plumeCache { return plumeCache }
        let field = SedimentPlume.field(terrain)
        plumeCache = field
        return field
    }

    // MARK: - Mäandergürtel (Issue #174 C2)

    /// Gürtel-Material (Issue #174 C2) — s. `BarMaterial`. Farbe und
    /// Schutzmaske lesen DASSELBE Feld.
    func barMaterial(_ terrain: Terrain) -> BarMaterial.Field {
        if let barCache { return barCache }
        let field = BarMaterial.field(terrain)
        barCache = field
        return field
    }

    // MARK: - Wasser-Feld (Raster-Pfad)

    /// Wasser-Feld (Flüsse/Seen/Altarme) als RGBA8-Puffer — Kanäle und
    /// Kalibrierung: `WaterFieldRenderer`. `blurred: false` nur für Wächter.
    ///
    /// Die Kopplung der beiden Wasser-Pfade liegt hier, nicht beim Aufrufer:
    /// `bandChannelFlags`/`bandCoverage` sind das ECHTE Bau-Ergebnis des
    /// letzten Ribbon-Builds, und nur Kanäle MIT Band werden im Feld zum Saum
    /// gedeckelt (Issue #34).
    ///
    /// Setzt `visibleWater` und verwirft die Masken, läuft im Frame also VOR
    /// ihnen.
    func waterFieldBytes(_ terrain: Terrain, blurred: Bool = true) -> [UInt8] {
        let bytes = waterField.bytes(terrain,
                                     bandChannelFlags: ribbons.bandChannelFlags,
                                     bandCoverage: ribbons.bandCoverage,
                                     bandOwner: ribbons.bandOwner,
                                     blurred: blurred)
        visibleWater = bytes
        // Nasse Wiese (#174 C): ändert sie sich, gilt das Material nicht mehr.
        if waterField.wetMeadow != visibleWetMeadow {
            visibleWetMeadow = waterField.wetMeadow
            materials = nil
        }
        dropMasks()
        return bytes
    }

    // MARK: - Schutzmaske (Issue #154)

    /// Schutzmaske (R8-Puffer, n×n): vereint das zuletzt ausgelieferte
    /// Wasserfeld (s. `visibleWater`), die gebauten Flussbänder und einen Saum.
    /// Im Frame entsteht sie NACH dem Wasser.
    func protectMaskBytes(_ terrain: Terrain) -> [UInt8] {
        if let protectMaskCache { return protectMaskCache }
        let mask = WaterProtectMask.bytes(n: terrain.cfg.n,
                                          bandCoverage: ribbons.bandCoverage,
                                          waterBytes: visibleWater ?? [],
                                          wetMeadow: visibleWetMeadow,
                                          barSand: barMaterial(terrain).sand)
        protectMaskCache = mask
        return mask
    }

    // MARK: - Kronendach (Issue #152)

    /// Waldmaske des Kronendachs (R8-Puffer, n×n) — s. `ForestCanopyMask`.
    /// Folgt Terrain, Wasserfeld und Band-Bau wie die Schutzmaske; wo der
    /// Wald zurückkommt, wächst er über Sim-Jahre nach (Issue #167). Im Frame
    /// entsteht sie nach der Schutzmaske.
    func forestMaskBytes(_ terrain: Terrain) -> [UInt8] {
        if let forestMaskCache { return forestMaskCache }
        let target = forestTarget(terrain)
        // Eine Uhr, die rückwärts läuft, gehört zu keiner fortgeschriebenen Welt.
        if terrain.years < forestMemoryYear { forestMemory = [] }
        let mask = target.regrow(&forestMemory, dtYears: terrain.years - forestMemoryYear)
        forestMemoryYear = terrain.years
        forestMaskCache = mask
        return mask
    }

    /// Ziel der Waldmaske VOR dem Gedächtnis, mit dem, was das Gedächtnis
    /// dazu liest. Eigener Wert, damit `testCanopyChurnDiagnostic` den echten
    /// Frame fährt und nur die Zeitkonstante variiert (Issue #273).
    struct ForestTarget {
        let mask: [UInt8]
        /// Zellen in Galeriewald-Reichweite: wachsen über
        /// `CanopyRender.riparianRegrowYears` nach.
        let riparian: [Bool]
        /// Sichtbares Wasser JETZT: dort weicht der Wald sofort.
        let wet: WetNow

        /// Das Gedächtnis (`ForestCanopyMask.regrow`) in der Parametrierung
        /// der Produktion. Nur der Messlauf übergibt ein anderes `tau`.
        func regrow(_ memory: inout [Float], dtYears: Double,
                    tau: Double = CanopyRender.regrowYears) -> [UInt8] {
            ForestCanopyMask.regrow(&memory, toward: mask, dtYears: dtYears, tau: tau,
                                    wet: wet, retreatTau: CanopyRender.retreatYears,
                                    fast: riparian, fastTau: CanopyRender.riparianRegrowYears)
        }
    }

    /// Das Ziel der Waldmaske zum Stand des letzten Frames (Bänder, Wasser,
    /// Schutzmaske, Material), ohne das Gedächtnis anzufassen.
    func forestTarget(_ terrain: Terrain) -> ForestTarget {
        let n = terrain.cfg.n
        if clumpField.count != n * n || clumpWorld != terrain.cfg.world {
            clumpField = ForestCanopyMask.clumpField(n: n, world: terrain.cfg.world)
            riparianNoise = ForestCanopyMask.riparianField(n: n, world: terrain.cfg.world)
            clumpWorld = terrain.cfg.world
        }
        // Das Kronendach endet nicht an der Schutzmaske (Saum 2 Zellen, für die
        // Verschiebung), sondern eine Zelle vor dem Wasserkörper, und davor
        // steht der Galeriewald (Look-Iteration 12, `CanopyRender.riparian*`).
        let (target, distance) = ForestCanopyMask.target(
            terrain, surfaces: terrainSurfaceBytes(terrain), colors: terrainColorBytes(terrain),
            bandCore: ribbons.bandVisibleCoverage, waterBytes: visibleWater ?? [],
            wetMeadow: visibleWetMeadow, barSand: barMaterial(terrain).sand,
            clump: clumpField, riparianNoise: riparianNoise, protect: protectMaskBytes(terrain))
        return ForestTarget(
            mask: target,
            riparian: distance.map { Int($0) <= Int(CanopyRender.riparianWidthHi) + 1 },
            wet: WetNow(bandCoverage: ribbons.bandCoverage, waterBytes: visibleWater ?? [],
                        bandThreshold: CanopyRender.retreatInstantBandCoverage))
    }

    /// Abfluss-Dichte (R8) — s. `WaterFieldRenderer.flowDetailField`.
    func flowDetailBytes(_ terrain: Terrain) -> [UInt8] {
        waterField.flowDetailField(terrain)
    }

    // MARK: - Fluss-Bänder

    func riversMaxDelta(_ terrain: Terrain) -> Double { ribbons.maxDelta(terrain) }

    func markRiversBuilt(_ terrain: Terrain) { ribbons.markBuilt(terrain) }

    /// Baut die Bänder der Mäander-Hauptläufe, Delta-Arme und Altarme.
    /// `hscale` = Render-Überhöhung, `lift` = Anhebung über Gelände (Welt-Y).
    func buildRiverRibbons(_ terrain: Terrain, hscale: Double, lift: Double) {
        ribbons.build(terrain, hscale: hscale, lift: lift)
        dropMasks()
    }

    /// Letztes Band-Bauergebnis, für die Wächter.
    var riverRibbonMesh: RibbonMesh { ribbons.mesh }
    /// Zahl der versiegenden Band-Stände (Diagnose, s. `RiverRibbonRenderer.ghostCount`).
    var ribbonGhostCount: Int { ribbons.ghostCount }
    var ribbonGrowthStats: (young: Int, exempt: Int) { ribbons.growthStats }
    var ribbonMatureCoverage: [Double] { ribbons.matureCoverageForDiagnostics }
}
