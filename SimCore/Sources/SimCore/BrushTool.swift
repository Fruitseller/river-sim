/// Werkzeug-Modi des Pinsels: der EINE Vertrag „Zahl → Terrain-Operation"
/// zwischen Spiel und Sim (Issue #53). Die Rohwerte stehen auch in der
/// C-Schnittstelle (`experiments/river-renderer/simbridge/include/river_sim_bridge.h`)
/// und in `crates/simbridge` (`World::brush`): ein neues Werkzeug kommt hinten an, vorhandene
/// Zahlen bleiben. Das Routing jedes `case` prüft `ToolContractTests` auf einem
/// echten Terrain.
public enum BrushTool: Int, CaseIterable {
    case raise = 0
    case lower = 1
    case smooth = 2
    /// Einebnen auf `target` (die Höhe am Strich-Beginn).
    case flatten = 3
    /// Aufrauen mit fraktalem Rauschen.
    case roughen = 4
    /// Spitzhacke: tieferer, spitzer Hieb — leitet Flüsse um.
    case pickaxe = 5

    /// Führt den Hieb auf dem Terrain aus. `target` gilt nur fürs Einebnen; die
    /// übrigen Werkzeuge ignorieren ihn. Nicht-endliche Parameter führen bei
    /// allen Werkzeugen zum No-op.
    public func apply(to terrain: Terrain, gx: Double, gz: Double, radiusWorld: Double,
                      strength: Double, target: Double) {
        guard gx.isFinite && gz.isFinite && radiusWorld.isFinite && strength.isFinite && target.isFinite,
              abs(gx) < 1e9, abs(gz) < 1e9, abs(strength) < 1e9, abs(target) < 1e9,
              radiusWorld <= Double(terrain.cfg.n) * terrain.cfg.cellSize else { return }
        switch self {
        case .raise:
            terrain.sculpt(gx: gx, gz: gz, radiusWorld: radiusWorld, dir: 1, strength: strength)
        case .lower:
            terrain.sculpt(gx: gx, gz: gz, radiusWorld: radiusWorld, dir: -1, strength: strength)
        case .smooth:
            terrain.smooth(gx: gx, gz: gz, radiusWorld: radiusWorld, strength: strength)
        case .flatten:
            terrain.flatten(gx: gx, gz: gz, radiusWorld: radiusWorld,
                            targetHeight: target, strength: strength)
        case .roughen:
            terrain.roughen(gx: gx, gz: gz, radiusWorld: radiusWorld, strength: strength)
        case .pickaxe:
            terrain.pickaxe(gx: gx, gz: gz, radiusWorld: radiusWorld, strength: strength)
        }
    }
}
