import SimCore

/// Eine Gischt-Quelle an einer Stufe eines Fluss-Bands (Issue #293).
///
/// `position` ist die Wasserfläche in der Bandmitte an der Kante (Welt),
/// `direction` die Fallrichtung (xz, Einheitsvektor, stromab zur tieferen
/// Seite), `drop` die Fallhöhe bis zum Wasserspiegel unter der Stufe
/// (Welt-Y), `width` die gemalte Bandbreite (Welt) und `rate` die Partikel je
/// Sekunde (∝ Abfluss, s. `SprayRender.ratePerWidthSquared`). `lid` ist der
/// Deckel des Bands an der Kante (Welt-Y, `RibbonMesh.profile.y`): die
/// Partikel schreiben ihre Tiefe wie das Wasser darunter auf einen Deckel,
/// der je Partikel um `lid − position.y` über ihm liegt
/// (`spray.gdshader`, `corridor_lid.gdshaderinc`). Ohne ihn verdeckte das
/// Gelände, über dem das Band dank Deckel liegt, die fallende Gischt mit
/// gezackter Unterkante.
public struct SprayEmitter: Equatable, Sendable {
    public var position: SIMD3<Float>
    public var direction: SIMD2<Float>
    public var drop: Float
    public var width: Float
    public var rate: Float
    public var lid: Float

    public init(position: SIMD3<Float>, direction: SIMD2<Float>, drop: Float,
                width: Float, rate: Float, lid: Float) {
        self.position = position
        self.direction = direction
        self.drop = drop
        self.width = width
        self.rate = rate
        self.lid = lid
    }

    /// Floats je Quelle in `flatten` (Frame-Schlüssel `spray`).
    public static let stride = 9

    /// Flach für die Brücke: x, y, z, Richtung x, Richtung z, Fallhöhe,
    /// Breite, Rate, Deckel — je Quelle `stride` Floats.
    public static func flatten(_ emitters: [SprayEmitter]) -> [Float] {
        var out: [Float] = []
        out.reserveCapacity(emitters.count * stride)
        for e in emitters {
            out += [e.position.x, e.position.y, e.position.z,
                    e.direction.x, e.direction.y, e.drop, e.width, e.rate, e.lid]
        }
        return out
    }
}

/// Auswahl der Gischt-Quellen aus dem fertigen Band-Mesh (Issue #293).
///
/// Gelesen wird nur, was ohnehin im Frame reist: die Wasserfläche der Bänder
/// (Mitte des Kantenpaars), ihr Typ (`uv2s.x`), ihre Deckkraft (`colors.w`)
/// und Breite (`flows.w`), dazu Korridor-Anteil und Deckel (`profile.x`,
/// `profile.y`). Eine Stufe ist, wo der Wasserspiegel über
/// `SprayRender.dropReachCells` um mindestens `SprayRender.dropMin` fällt.
/// Weil die Fallhöhe aus dem Mesh kommt, folgt die Gischt jeder späteren
/// Änderung der Band-Höhen (#249) ohne eigene Nachführung.
///
/// Reine Funktion, zustandslos, deterministisch; nur Darstellung.
public enum RiverSpray {

    /// Wie weit (Anteil von `SprayRender.dropMin`) das Wasser schon gefallen
    /// sein darf, bis die Suche nach der Kante endet.
    static let lipTolerance = 0.25

    /// Quellen aus `mesh`, höchstens `SprayRender.maxEmitters`, nach Rate
    /// absteigend. `cellSize` = Weltbreite einer Zelle.
    public static func emitters(_ mesh: RibbonMesh, cellSize cs: Double) -> [SprayEmitter] {
        guard cs > 0, mesh.vertices.count == mesh.colors.count,
              mesh.vertices.count == mesh.uv2s.count,
              mesh.vertices.count == mesh.flows.count,
              mesh.vertices.count == mesh.profile.count else { return [] }
        var candidates: [SprayEmitter] = []
        let starts = mesh.stripStarts.map(Int.init) + [mesh.vertices.count]
        for s in 0..<max(0, starts.count - 1) {
            candidates += strip(mesh, from: starts[s], to: starts[s + 1], cellSize: cs)
        }
        // Weltweit: die stärkste Quelle zuerst, Nachbarn im Mindestabstand
        // weichen ihr (auch über Bänder hinweg, etwa am Zusammenfluss).
        candidates.sort { ($0.rate, $0.drop) > ($1.rate, $1.drop) }
        let spacing = Float(SprayRender.spacingCells * cs)
        var kept: [SprayEmitter] = []
        for c in candidates where kept.count < SprayRender.maxEmitters {
            let near = kept.contains { k in
                let dx = k.position.x - c.position.x, dz = k.position.z - c.position.z
                return dx * dx + dz * dz < spacing * spacing
            }
            if !near { kept.append(c) }
        }
        return kept
    }

    /// Kandidaten EINES Bands: je Stufe der Stützpunkt mit der größten
    /// Fallhöhe im Mindestabstand.
    private static func strip(_ mesh: RibbonMesh, from lo: Int, to hi: Int,
                              cellSize cs: Double) -> [SprayEmitter] {
        let m = (hi - lo) / 2
        guard m >= 2, Double(mesh.uv2s[lo].x) == WaterRender.ribbonKindRiver else { return [] }
        var center = [SIMD3<Float>](repeating: .zero, count: m)
        var arc = [Double](repeating: 0, count: m)
        for a in 0..<m {
            center[a] = (mesh.vertices[lo + 2 * a] + mesh.vertices[lo + 2 * a + 1]) * 0.5
            if a > 0 {
                let dx = Double(center[a].x - center[a - 1].x)
                let dz = Double(center[a].z - center[a - 1].z)
                arc[a] = arc[a - 1] + (dx * dx + dz * dz).squareRoot()
            }
        }
        // Nur sichtbar und auf Land. Ein ausgeblendeter Stützpunkt
        // (Verdeckung, Einwachsen, Versiegen) ist weder Kante noch Fuß: sonst
        // unterdrückte er in der Maximum-Suche eine sichtbare Stufe daneben,
        // ohne selbst Gischt zu werfen (verdecktes Zubringer-Ende am
        // Zusammenfluss, Review #302). Wo das Band auf einen See- oder Meeresspiegel
        // wechselt, springt seine Höhe von Gelände + Anhebung auf den Spiegel
        // (`RiverRibbonRenderer.emitRibbon`). Das ist keine Stufe im Lauf;
        // dort läuft auch der Korridor aus (`corridorPresence`).
        var usable = [Bool](repeating: false, count: m)
        for a in 0..<m {
            usable[a] = Double(mesh.profile[lo + 2 * a].x) >= SprayRender.minCorridorPresence
                && Double(mesh.colors[lo + 2 * a].w) >= SprayRender.minAlpha
        }
        let reach = SprayRender.dropReachCells * cs
        // Fallhöhe je Stützpunkt, nur stromab gemessen: die Stützpunkte laufen
        // von der Quelle zur Mündung (Vertrag von `RiverRibbonRenderer.emitRibbon`,
        // COLOR.rg = Fließrichtung). Steigt die gemalte Fläche stromab an
        // (Buckel unter der Seen-Schwelle), fällt das Wasser dort nicht, und
        // Gischt gegen die Strömung wäre falsch (Review #302). Gezählt wird
        // nur, was unten BLEIBT: ein Fuß zählt mit dem höchsten Spiegel der
        // nächsten Reichweite hinter ihm. Eine kurze Mulde, nach der das
        // Wasser wieder steigt (die Bandmitte sinkt, wo eine Kante kurz einer
        // Senke am Ufer folgt), ist keine Stufe (Review #302).
        var stays = [Double](repeating: 0, count: m)
        for b in 0..<m where usable[b] {
            var top = Double(center[b].y)
            var c = b + 1
            while c < m, usable[c], arc[c] - arc[b] <= reach { top = max(top, Double(center[c].y)); c += 1 }
            stays[b] = top
        }
        var drop = [Double](repeating: 0, count: m)
        for a in 0..<m where usable[a] {
            let y = Double(center[a].y)
            var b = a + 1
            while b < m, usable[b], arc[b] - arc[a] <= reach { drop[a] = max(drop[a], y - stays[b]); b += 1 }
        }
        // Kante und Fall je Stützpunkt VOR der Maximum-Suche: Die Fallhöhe
        // gilt ab jedem Stützpunkt, von dem aus die Stufe in Reichweite
        // liegt; die Quelle gehört an die Kante selbst, in Fallrichtung
        // weiter, solange das Wasser noch oben steht. Gemessen wurde ab `a`;
        // die Kante liegt bis zu `lipTolerance · dropMin` tiefer, um so viel
        // ist der Fall ab ihr kürzer. Nur wo die Stufe ab der Kante die
        // Schwelle hält, ist der Stützpunkt Kandidat (`score` ≥ 0). Ein
        // Stützpunkt, dessen Kante sie verfehlt, verdrängt sonst gültige
        // Stufen im Mindestabstand, ohne selbst zu sprühen (Review #302).
        var lip = [Int](repeating: 0, count: m)
        var fall = [Double](repeating: 0, count: m)
        var score = [Double](repeating: -1, count: m)
        for a in 0..<m where drop[a] >= SprayRender.dropMin {
            var l = a
            while l + 1 < m, usable[l + 1],
                  Double(center[a].y - center[l + 1].y) < lipTolerance * SprayRender.dropMin {
                l += 1
            }
            lip[a] = l
            fall[a] = drop[a] - Double(center[a].y - center[l].y)
            // Rangfolge im Mindestabstand nach dem Maß, das die Quelle
            // tatsächlich trägt: Fall ab der Kante × Ausblendung an der Kante.
            // Ein halb ausgeblendeter Stützpunkt verdrängt so keine voll
            // sichtbare Stufe (Review #302).
            if fall[a] >= SprayRender.dropMin {
                score[a] = fall[a] * fade(Double(mesh.colors[lo + 2 * l].w))
            }
        }
        let spacing = SprayRender.spacingCells * cs
        var out: [SprayEmitter] = []
        for a in 0..<m where score[a] >= 0 {
            // Größtes lokales Maximum im Mindestabstand (bei Gleichstand der
            // erste Stützpunkt, damit flache Plateaus nicht doppelt zählen).
            var isMax = true
            var b = a - 1
            while isMax, b >= 0, arc[a] - arc[b] < spacing { if score[b] >= score[a] { isMax = false }; b -= 1 }
            b = a + 1
            while isMax, b < m, arc[b] - arc[a] < spacing { if score[b] > score[a] { isMax = false }; b += 1 }
            guard isMax else { continue }
            let lip = lip[a], fall = fall[a]
            // Fallrichtung: Bandtangente zum nächsten Stützpunkt stromab.
            let next = min(m - 1, lip + 1)
            var dx = center[next].x - center[lip].x, dz = center[next].z - center[lip].z
            let len = (dx * dx + dz * dz).squareRoot()
            guard len > 1e-6 else { continue }
            dx /= len; dz /= len
            // Breite (Rate, Querstreuung) wie Ort und Fall ab der Kante.
            let width = Double(mesh.flows[lo + 2 * lip].w)
            let widthCells = width / cs
            let strength = min(1, max(0, fall - SprayRender.dropMin)
                                   / max(1e-9, SprayRender.dropFull - SprayRender.dropMin))
            // Versiegende und einwachsende Arme blenden über Sim-Jahre
            // (`alpha`); die Gischt blendet mit, statt an `minAlpha` hart zu
            // kippen (Review #302).
            let rate = min(SprayRender.rateMax,
                           max(SprayRender.rateMin,
                               SprayRender.ratePerWidthSquared * widthCells * widthCells * (0.25 + 0.75 * strength)))
                * fade(Double(mesh.colors[lo + 2 * lip].w))
            // Deckel: der höhere der beiden Kanten-Deckel an der Kante, nie
            // unter dem Wasser selbst.
            let lid = max(center[lip].y, mesh.profile[lo + 2 * lip].y, mesh.profile[lo + 2 * lip + 1].y)
            out.append(SprayEmitter(position: center[lip], direction: SIMD2(dx, dz),
                                    drop: Float(fall), width: Float(width), rate: Float(rate),
                                    lid: lid))
        }
        return out
    }

    /// Ausblendung der Gischt mit der Band-Deckkraft: smoothstep über
    /// `minAlpha…1`.
    static func fade(_ alpha: Double) -> Double {
        let a0 = SprayRender.minAlpha
        let f = min(1, max(0, (alpha - a0) / (1 - a0)))
        return f * f * (3 - 2 * f)
    }
}
