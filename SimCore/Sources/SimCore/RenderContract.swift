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

    /// Seed der Kalibrierwelt.
    public static let defaultSeed: UInt32 = 1337
}
