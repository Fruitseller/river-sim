import Foundation

/// Nicht-simulierter Erosionsfilter nach Rune Skovbo Johansen („Fast and
/// Gorgeous Erosion Filter", https://blog.runevision.com/2026/03/fast-and-gorgeous-erosion-filter.html,
/// Shadertoy wXcfWn — Referenz-GLSL in docs/references/runevision-erosion/).
///
/// Carvt verzweigte Rinnen/Grate („stacked faded gullies") in ein Höhenfeld —
/// jeder Punkt unabhängig auswertbar, daher parallel und deterministisch. Wird
/// EINMAL bei der Terrain-Generierung angewendet (Pre-Erosion): das Terrain
/// startet mit fertig erodiertem Look, statt ihn über zehntausende Sim-Jahre
/// einzucarven. Die Simulation (Droplets/Stream-Power/Mäander) arbeitet danach
/// ganz normal auf dem vor-erodierten Feld weiter.
///
/// Phacelle Noise + Erosionsfilter portiert aus GLSL:
/// Copyright (c) 2025 Rune Skovbo Johansen — Mozilla Public License v2.0
/// (https://mozilla.org/MPL/2.0/). Portierung Swift: river-sim.
public enum ErosionFilter {

    // MARK: - Utility (GLSL-Semantik)

    @inline(__always) private static func fract(_ x: Double) -> Double { x - x.rounded(.down) }
    @inline(__always) private static func clamp01(_ x: Double) -> Double { min(1, max(0, x)) }

    /// hash() aus dem Shadertoy-Common-Tab (deterministisch, ohne Tabellen).
    @inline(__always) private static func hash(_ x0: Double, _ y0: Double) -> (Double, Double) {
        let kx = 0.3183099, ky = 0.3678794
        let x = x0 * kx + ky
        let y = y0 * ky + kx
        let t = fract(x * y * (x + y))
        return (-1.0 + 2.0 * fract(16.0 * kx * t), -1.0 + 2.0 * fract(16.0 * ky * t))
    }

    @inline(__always) private static func powInv(_ t: Double, _ power: Double) -> Double {
        1.0 - pow(1.0 - clamp01(t), power)
    }

    @inline(__always) private static func easeOut(_ t: Double) -> Double {
        let v = 1.0 - clamp01(t)
        return 1.0 - v * v
    }

    @inline(__always) private static func smoothStart(_ t: Double, _ smoothing: Double) -> Double {
        if t >= smoothing { return t - 0.5 * smoothing }
        return smoothing <= 0 ? t : 0.5 * t * t / smoothing
    }

    // MARK: - Phacelle Noise

    /// Streifenmuster entlang `dir` (normalisiert): interpoliert cos/sin-Paare aus
    /// 4×4 zufällig versetzten Zellpunkten und normalisiert die Magnitude.
    /// Rückgabe: (cos, sin, sideDirX, sideDirY) — sideDir · sin = Ableitung des cos.
    /// Nicht-endliche Richtungs- oder Positionswerte liefern defensiv Nullen.
    @inline(__always) private static func phacelle(
        px: Double, py: Double, dirX: Double, dirY: Double,
        freq: Double, offset: Double, normalization: Double
    ) -> (c: Double, s: Double, dx: Double, dy: Double) {
        guard px.isFinite && py.isFinite && dirX.isFinite && dirY.isFinite else {
            return (0, 0, 0, 0)
        }
        let tau = 2.0 * Double.pi
        let sideX = -dirY * freq * tau
        let sideY = dirX * freq * tau
        let off = offset * tau
        let ix = px.rounded(.down), iy = py.rounded(.down)
        let fx = px - ix, fy = py - iy
        var phX = 0.0, phY = 0.0, wsum = 0.0
        for i in -1...2 {
            for j in -1...2 {
                let (rx, ry) = hash(ix + Double(i), iy + Double(j))
                let vx = fx - Double(i) - rx * 0.5
                let vy = fy - Double(j) - ry * 0.5
                let w = exp(-(vx * vx + vy * vy) * 2.0) - 0.01111
                if w <= 0 { continue }
                wsum += w
                let wave = vx * sideX + vy * sideY + off
                phX += cos(wave) * w
                phY += sin(wave) * w
            }
        }
        guard wsum > 0 else { return (0, 0, sideX, sideY) }
        let iX = phX / wsum, iY = phY / wsum
        var mag = (iX * iX + iY * iY).squareRoot()
        mag = max(1.0 - normalization, mag)
        guard mag > 0 else { return (0, 0, sideX, sideY) }
        return (iX / mag, iY / mag, sideX, sideY)
    }

    // MARK: - Filter-Parameter

    /// Codable und Equatable sind synthetisiert; die drei Gruppen unten
    /// (`Rounding`, `Onset`, `AssumedSlope`) entsprechen den `vec4`/`vec2` des
    /// GLSL-Originals (`EROSION_ROUNDING`, `EROSION_ONSET`,
    /// `EROSION_ASSUMED_SLOPE`), Feldreihenfolge = Komponenten x, y, z, w.
    public struct Params: Sendable, Codable, Equatable {
        public var strength = 0.20      // Gesamtstärke (× scale = Höhen-Offset Oktave 0)
        public var gullyWeight = 0.5    // 0 = nur Peak-Schärfung, 1 = volle Rinnen
        public var detail = 1.5         // < groß: feine Rinnen nur an steilen Hängen
        public var rounding = Rounding(ridge: 0.1, crease: 0.0,
                                       inputMultiplier: 0.1, octaveMultiplier: 2.0)
        public var onset = Onset(input: 1.25, octave: 1.25,
                                 ridgeMapInput: 2.8, ridgeMapOctave: 1.5)
        public var assumedSlope = AssumedSlope(slope: 0.7, amount: 1.0)
        public var scale = 0.06         // horizontale Skala der größten Rinnen (p-Einheiten)
        public var octaves = 5
        public var lacunarity = 2.0
        public var gain = 0.5
        public var cellScale = 0.7      // Phacelle-Zellgröße relativ zur Streifenbreite
        public var normalization = 0.5
        public init() {}

        /// Prüft, ob alle Parameter endlich und innerhalb gültiger Wertebereiche liegen.
        public var isValid: Bool {
            strength.isFinite &&
            gullyWeight.isFinite &&
            detail.isFinite &&
            rounding.isFinite &&
            onset.isFinite &&
            assumedSlope.isFinite &&
            scale.isFinite && scale > 0 &&
            octaves > 0 &&
            lacunarity.isFinite &&
            gain.isFinite &&
            cellScale.isFinite && cellScale > 0 &&
            normalization.isFinite &&
            (scale * cellScale) > 0 &&
            (1.0 / (scale * cellScale)).isFinite
        }

        /// Rundung an Graten und Kerben (`EROSION_ROUNDING`).
        public struct Rounding: Sendable, Equatable {
            /// Rundung der Grate.
            public var ridge: Double
            /// Rundung der Kerben.
            public var crease: Double
            /// Multiplikator auf das Eingangs-Höhenfeld.
            public var inputMultiplier: Double
            /// Multiplikator je weiterer Rinnen-Oktave.
            public var octaveMultiplier: Double
            public init(ridge: Double, crease: Double,
                        inputMultiplier: Double, octaveMultiplier: Double) {
                self.ridge = ridge
                self.crease = crease
                self.inputMultiplier = inputMultiplier
                self.octaveMultiplier = octaveMultiplier
            }
            var isFinite: Bool {
                ridge.isFinite && crease.isFinite && inputMultiplier.isFinite && octaveMultiplier.isFinite
            }
        }

        /// Wie weit von Graten/Kerben die Erosion einsetzt (`EROSION_ONSET`).
        public struct Onset: Sendable, Equatable {
            /// Einsatz auf dem Eingangs-Höhenfeld.
            public var input: Double
            /// Einsatz je Rinnen-Oktave.
            public var octave: Double
            /// RidgeMap-Einsatz auf dem Eingangs-Höhenfeld.
            public var ridgeMapInput: Double
            /// RidgeMap-Einsatz je Rinnen-Oktave.
            public var ridgeMapOctave: Double
            public init(input: Double, octave: Double,
                        ridgeMapInput: Double, ridgeMapOctave: Double) {
                self.input = input
                self.octave = octave
                self.ridgeMapInput = ridgeMapInput
                self.ridgeMapOctave = ridgeMapOctave
            }
            var isFinite: Bool {
                input.isFinite && octave.isFinite && ridgeMapInput.isFinite && ridgeMapOctave.isFinite
            }
        }

        /// Angenommene Steigung des Eingangsfelds (`EROSION_ASSUMED_SLOPE`).
        public struct AssumedSlope: Sendable, Equatable {
            /// Steigung, die die tatsächliche ersetzt.
            public var slope: Double
            /// Anteil 0…1 der Ersetzung.
            public var amount: Double
            public init(slope: Double, amount: Double) {
                self.slope = slope
                self.amount = amount
            }
            var isFinite: Bool { slope.isFinite && amount.isFinite }
        }
    }

    // MARK: - Kern (Port von ErosionFilter aus Buffer A)

    /// Wertet den Filter an einem Punkt aus. `h`/`sx`/`sy` = Höhe + Steigung des
    /// Eingangsfelds (dh/dp, p-Einheiten), `fadeTarget` ∈ [-1,1] (Tal → Gipfel).
    /// Rückgabe: Höhen-Delta, Steigungs-Delta, Gesamt-Magnitude, RidgeMap
    /// (-1 Kerbe … 1 Grat — dendritische Drainage-Linien bei -1).
    ///
    /// Nicht-endliche Koordinaten oder Steigungen, ungültige Skalierungs-Parameter
    /// (`scale <= 0`, `cellScale <= 0`, `octaves <= 0`, unterlaufendes `scale * cellScale`)
    /// oder nicht-endliche Filterparameter liefern defensiv Null-Deltas.
    public static func evaluate(
        px: Double, py: Double, h: Double, sx: Double, sy: Double,
        fadeTarget fadeTargetIn: Double, p: Params
    ) -> (dh: Double, dsx: Double, dsy: Double, magnitude: Double, ridgeMap: Double) {
        guard px.isFinite && py.isFinite && h.isFinite && sx.isFinite && sy.isFinite,
              p.isValid else {
            return (0, 0, 0, 0, 0)
        }
        let denom = p.scale * p.cellScale
        guard denom > 0 else { return (0, 0, 0, 0, 0) }
        var freq = 1.0 / denom
        guard freq.isFinite else { return (0, 0, 0, 0, 0) }
        let strength0 = p.strength * p.scale
        guard strength0.isFinite else { return (0, 0, 0, 0, 0) }
        var fadeTarget = min(1, max(-1, fadeTargetIn))

        var hs = (h, sx, sy)
        let h0 = hs
        let slopeLength = max(1e-10, (sx * sx + sy * sy).squareRoot())
        var magnitude = 0.0
        var roundingMult = 1.0
        var strength = strength0

        let roundingForInput = (p.rounding.crease + (p.rounding.ridge - p.rounding.crease) * clamp01(fadeTarget + 0.5)) * p.rounding.inputMultiplier
        var combiMask = easeOut(smoothStart(slopeLength * p.onset.input, roundingForInput * p.onset.input))

        var ridgeMapCombiMask = easeOut(slopeLength * p.onset.ridgeMapInput)
        var ridgeMapFadeTarget = fadeTarget

        // Rinnen-Richtung: Mix aus echter und angenommener Steigung.
        var gsx = sx + (sx / slopeLength * p.assumedSlope.slope - sx) * p.assumedSlope.amount
        var gsy = sy + (sy / slopeLength * p.assumedSlope.slope - sy) * p.assumedSlope.amount

        for _ in 0..<p.octaves {
            guard freq.isFinite && strength.isFinite && roundingMult.isFinite else { break }
            let gl = max(1e-10, (gsx * gsx + gsy * gsy).squareRoot())
            let ph = phacelle(px: px * freq, py: py * freq,
                              dirX: gsx / gl, dirY: gsy / gl,
                              freq: p.cellScale, offset: 0.25,
                              normalization: p.normalization)
            // freq-Skalierung (p wurde mit freq multipliziert), Slope zeigt bergab.
            let pdx = ph.dx * -freq, pdy = ph.dy * -freq
            let sloping = abs(ph.s)

            // Nicht maskierte, normalisierte Steigung für die nächsten Oktaven
            // (gerade Rinnen: sign statt sin).
            let sgn = ph.s >= 0 ? 1.0 : -1.0
            gsx += sgn * pdx * strength * p.gullyWeight
            gsy += sgn * pdy * strength * p.gullyWeight

            // Höhen-Offset + Ableitung, Richtung fadeTarget ausgefadet.
            let g = (ph.c, ph.s * pdx, ph.s * pdy)
            let fg = (fadeTarget + (g.0 * p.gullyWeight - fadeTarget) * combiMask,
                      g.1 * p.gullyWeight * combiMask,
                      g.2 * p.gullyWeight * combiMask)
            hs.0 += fg.0 * strength
            hs.1 += fg.1 * strength
            hs.2 += fg.2 * strength
            magnitude += strength

            fadeTarget = fg.0

            let roundingForOctave = (p.rounding.crease + (p.rounding.ridge - p.rounding.crease) * clamp01(ph.c + 0.5)) * roundingMult
            let newMask = easeOut(smoothStart(sloping * p.onset.octave, roundingForOctave * p.onset.octave))
            combiMask = powInv(combiMask, p.detail) * newMask

            ridgeMapFadeTarget += (g.0 - ridgeMapFadeTarget) * ridgeMapCombiMask
            ridgeMapCombiMask *= easeOut(sloping * p.onset.ridgeMapOctave)

            strength *= p.gain
            freq *= p.lacunarity
            roundingMult *= p.rounding.octaveMultiplier
        }

        let ridgeMap = ridgeMapFadeTarget * (1.0 - ridgeMapCombiMask)
        let dh = hs.0 - h0.0
        let dsx = hs.1 - h0.1
        let dsy = hs.2 - h0.2
        guard dh.isFinite && dsx.isFinite && dsy.isFinite && magnitude.isFinite && ridgeMap.isFinite else {
            return (0, 0, 0, 0, 0)
        }
        return (dh, dsx, dsy, magnitude, ridgeMap)
    }

    // MARK: - Anwendung aufs Höhenfeld (Pre-Erosion bei der Generierung)

    /// Wendet den Filter auf das n×n-Höhenfeld an (in-place). p-Koordinaten sind
    /// UV ∈ [0,1] plus Seed-Offset (jeder Seed andere Rinnen), Steigungen numerisch
    /// (zentrale Differenzen) aus dem UNVERÄNDERTEN Feld. Nur Land: unterhalb
    /// `sea` faden die Rinnen aus (Küste/Meeresboden bleiben unberührt).
    /// `heightOffset` (x: -1..1, y: 0..1 Ersetzung durch -fadeTarget) senkt das
    /// Feld ∝ magnitude — Rinnen CARVEN dann netto, statt Grate aufzuschütten.
    ///
    /// Degenerierte Gitter (`n <= 1`), nicht-endliche Parameter (`sea`,
    /// `seedOffsetX/Y`, `heightOffset`) sowie ungültige Filter-Parameter (`params.isValid == false`)
    /// werden defensiv abgefangen (No-op). Ein Pufferlängen-Mismatch (`h.count != n * n`)
    /// bricht per `precondition` ab.
    public static func apply(
        h: inout [Double], n: Int, sea: Double,
        seedOffsetX: Double, seedOffsetY: Double,
        params: Params, heightOffset: (Double, Double) = (-0.35, 0.5)
    ) {
        precondition(h.count == n * n, "Höhenfeld muss exakt n*n Elemente haben")
        guard n > 1, sea.isFinite,
              seedOffsetX.isFinite, seedOffsetY.isFinite,
              heightOffset.0.isFinite, heightOffset.1.isFinite,
              params.isValid else { return }
        let count = n * n
        let src = h // Steigungen aus dem Eingangsfeld (Filter ist punkt-unabhängig)
        var peak = sea + 0.1
        for k in 0..<count {
            let v = src[k]
            if v.isFinite { peak = max(peak, v) }
        }
        let valley = sea
        let scaleUV = Double(n - 1) * 0.5 // zentrale Differenz → dh/duv

        var out = [Double](repeating: 0, count: count)
        out.withUnsafeMutableBufferPointer { outBuf in
            src.withUnsafeBufferPointer { s in
                guard let outPtr = outBuf.baseAddress,
                      let sp = s.baseAddress else { return }
                // Swift 6 (Issue #201): `peak` ist an dieser Stelle fertig
                // berechnet und wird nur gelesen — der let-Rebind nimmt der
                // @Sendable-Closure die var-Referenz. Die Zeiger erfassen je
                // Zeile `j` disjunkt (Projektregel wie bei `Terrain.parallel`).
                let peakValue = peak
                nonisolated(unsafe) let outP = outPtr, spP = sp
                DispatchQueue.concurrentPerform(iterations: n) { j in
                    let inv = 1.0 / Double(n - 1)
                    for i in 0..<n {
                        let k = j * n + i
                        let hv = spP[k]
                        // Küsten-Fade: Meeresboden/Strand unangetastet.
                        let landT = clamp01((hv - (sea - 0.02)) / 0.07)
                        let landFade = landT * landT * (3 - 2 * landT)
                        if landFade <= 0 { outP[k] = hv; continue }
                        let iL = max(i - 1, 0), iR = min(i + 1, n - 1)
                        let jD = max(j - 1, 0), jU = min(j + 1, n - 1)
                        let sx = (spP[j * n + iR] - spP[j * n + iL]) * scaleUV
                        let sy = (spP[jU * n + i] - spP[jD * n + i]) * scaleUV
                        let fade = min(1, max(-1, (hv - valley) / (peakValue - valley) * 2 - 1))
                        let e = evaluate(px: Double(i) * inv + seedOffsetX,
                                         py: Double(j) * inv + seedOffsetY,
                                         h: hv, sx: sx, sy: sy,
                                         fadeTarget: fade, p: params)
                        let off = (heightOffset.0 + (-fade - heightOffset.0) * heightOffset.1) * e.magnitude
                        outP[k] = hv + (e.dh + off) * landFade
                    }
                }
            }
        }
        h = out
    }
}
