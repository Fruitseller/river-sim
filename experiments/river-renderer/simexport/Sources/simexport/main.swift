import Foundation
import SimExportKit

// simexport (Issue #344): Zustandsfelder eines Spielstands als Rohpuffer für
// den Rust-Renderer (experiments/river-renderer).
//
//   simexport <world-datei> <export-ordner>
//
// Liest den Spielstand (`.rsworld`, `SimNode.saveWorld`), prüft ihn mit
// `WorldSnapshot.decode` und schreibt je Zustandsfeld
// `<export-ordner>/buffers/sim_<name>.bin` (little-endian, row-major n×n,
// idx = j*n + i; Double-Felder als f32, Bool als u8). Jeder Puffer steht mit
// dtype, shape, `source: "sim"` und `desc` (Bedeutung, Einheit, geladen oder
// nachgerechnet) in `<export-ordner>/manifest.json`; fehlt das Manifest, legt
// simexport ein minimales an. Einträge anderer Quellen bleiben unverändert,
// frühere `sim`-Einträge werden ersetzt. Skalare, Höhenbänder und die
// vollständige Config stehen im Manifest-Block `sim`.
//
// Geladen: das komplette Feld-Inventar des Spielstands (über einen eigenen
// Leser des selbstbeschreibenden Formats, weil ein Teil der Felder an
// `Terrain` nicht öffentlich ist), die Mäander-Läufe und Altarme.
// Nachgerechnet, ohne die Welt fortzuschreiben (kein `step`): `underIce`,
// `flowWeight` (computeRain auf einer Kopie), `strahler`, Kanalbreite und
// Bogenstärke je Mäander-Knoten. Feldtabelle: docs/EXPORT_FORMAT.md § Sim-Felder.
//
// Bauen und aufrufen (Linux: Swift-Umgebung wie in AGENTS.md):
//
//   swift build -c release --package-path experiments/river-renderer/simexport
//   experiments/river-renderer/simexport/.build/release/simexport world.rsworld exports/frame1
//
// Exit-Codes: 0 Erfolg, 1 Fehler (Meldung auf stderr), 2 falscher Aufruf.

func fail(_ message: String, code: Int32) -> Never {
    FileHandle.standardError.write(Data("simexport: \(message)\n".utf8))
    exit(code)
}

let args = Array(CommandLine.arguments.dropFirst())
guard args.count == 2 else {
    fail("Aufruf: simexport <world-datei> <export-ordner>", code: 2)
}

do {
    let report = try SimExport.run(worldPath: args[0], exportDir: args[1])
    for w in report.warnings {
        FileHandle.standardError.write(Data("simexport: Hinweis: \(w)\n".utf8))
    }
    let total = report.buffers.reduce(0) { $0 + $1.bytes }
    print("simexport: \(report.buffers.count) Puffer, \(total / 1_048_576) MiB → \(args[1])/buffers/")
    for (name, reason) in report.absent.sorted(by: { $0.key < $1.key }) {
        print("  ohne \(name): \(reason)")
    }
    print("simexport: Manifest \(report.createdManifest ? "angelegt" : "ergänzt"): \(report.manifestPath)")
} catch let e as ExportError {
    fail(e.description, code: 1)
} catch {
    fail("\(error)", code: 1)
}
