/// Die Render-Felder EINES Frames, je n×n (`RenderState.frame`).
public struct RenderFrame {
    /// Wasserfeld (RGBA8, `WaterFieldRenderer.bytes`).
    public let water: [UInt8]
    /// Makrofarbe (RGB) und Sand (A), `TerrainColorRenderer.Buffers.colors`.
    public let colors: [UInt8]
    /// R = Vegetation, G = freier Fels, B = Schnee/Eis, A = Lithologie-Härte.
    public let surfaces: [UInt8]
    /// Bodenbedeckung (Issue #174 D, `TerrainColorRenderer.Buffers.covers`).
    public let covers: [UInt8]
    /// Abfluss-Dichte unterhalb des sichtbaren Wassers (R8).
    public let flowDetail: [UInt8]
    /// Schutzmaske (R8, `WaterProtectMask`): entsteht NACH Bändern und
    /// Wasser, sieht also beide dieses Frames.
    public let protectMask: [UInt8]
    /// Waldmaske (R8, Issue #152): endet an der Schutzmaske DIESES Frames.
    public let forestMask: [UInt8]
    /// Trübungsdichte der Sedimentfahnen (Issue #174 C, `SedimentPlume`),
    /// küstennah ab der Mündung.
    public let plume: [Float]
    /// Hat dieser Frame die Bänder neu gebaut? Für die Wächter.
    let ribbonsRebuilt: Bool
}
