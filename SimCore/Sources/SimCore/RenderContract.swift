/// Zahlen, die Sim, Brücke und Darstellung gemeinsam annehmen müssen, damit sie
/// dieselbe Welt zeigen (Issue #51).
///
/// Wie `WaterRender` und `Strahler` eine reine Darstellungs-Ableitung ohne
/// Sim-Zustand; sie ändern keine Physik.
public enum RenderContract {

    /// Vertikale Überhöhung: Sim-Höhe (0…1) × `heightScale` = Welt-Y. Von 30
    /// gesenkt — weniger vertikale Überhöhung, sanfterer Look, ergänzt das
    /// gesenkte `baseRelief`.
    ///
    /// Der Renderer bekommt ihn über Brücke und Export; `SimRender` rechnet
    /// damit Weltsteigungen (Steilwand-Schwelle der Waldmaske, Fels).
    public static let heightScale = 24.0

    /// Anhebung der Wasser-Bänder über das Gelände (Godot-Welt-Y): deckt den
    /// Chord-Fehler des gröberen Render-Gitters im Talgrund ab (384er-Gitter auf
    /// 832er-Feld). Seit #153 hat nur noch die Stufe `performance` ein gröberes
    /// Gitter (256 auf 720); der Wert ist dafür nicht neu kalibriert. Über
    /// Wasser gilt er NICHT — dort tritt
    /// `WaterRender.ribbonLakeSurfaceLift` / `ribbonSeaSurfaceSink` an seine
    /// Stelle, und beide müssen deutlich kleiner bleiben als dieser Wert.
    public static let riverLift = 0.35

    /// Seed der Kalibrierwelt.
    public static let defaultSeed: UInt32 = 1337
}
