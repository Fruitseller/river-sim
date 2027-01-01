import Foundation

/// Wie viele Fäden die parallelen Pässe nehmen: alle Kerne oder höchstens `RS_THREADS`, damit
/// neben der Simulation Kerne frei bleiben. Auf das Ergebnis hat die Zahl keinen Einfluss, die
/// Pässe sind bit-identisch zur sequenziellen Schleife.
///
/// Nicht am Deckel hängen die Stellen mit fester Blockzahl (Landsumme, Höhen-Histogramm) und die
/// zeilenweisen der Generierung (`Landform`, `ErosionFilter`).
public enum Workers {
    /// Fäden höchstens, mindestens einer.
    public static let count: Int = {
        let wanted = ProcessInfo.processInfo.environment["RS_THREADS"].flatMap { Int($0) }
        return max(1, min(cores, wanted ?? cores))
    }()

    /// Blöcke je Pass. Ohne Deckel mehr als Kerne, damit `concurrentPerform` ungleich schnelle
    /// Kerne auslastet. Mit Deckel genau einer je Faden: Es nimmt so viele Fäden, wie es Blöcke gibt.
    public static let chunks = count < cores ? count : cores * 4

    private static let cores = ProcessInfo.processInfo.activeProcessorCount
}
