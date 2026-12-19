import Foundation
import XCTest

/// Sampler-Budget des Compatibility-Renderers (Issue #336).
///
/// macOS-GL erlaubt nur 16 aktive Sampler je Fragment-Shader, und Godot belegt
/// davon in manchen Varianten selbst zwei. Mit 23 eigenen Samplern linkte
/// `terrain.gdshader` unter
/// `--rendering-method gl_compatibility` nicht, die Fläche blieb grau. CI sieht
/// das nicht: llvmpipe erlaubt mehr. Deshalb zählt dieser Wächter die Sampler,
/// die ein Shader im Zweig `#if CURRENT_RENDERER == RENDERER_COMPATIBILITY`
/// deklariert, samt Includes, gegen ein festes Budget.
final class CompatSamplerBudgetTests: XCTestCase {

    /// Gemessen auf dem M4-Max-Referenz-Mac (Godot 4.7.2, macOS-GL) am
    /// Terrain-Shader: mit 13 und 14 eigenen Samplern linken alle Varianten,
    /// mit 15 meldet Godot 17 und linkt nicht (Probe mit benutzten
    /// Zusatz-Samplern im Fragment). 14 ist also die Grenze, kein Puffer.
    static let budget = 14

    func testEveryShaderFitsTheCompatibilitySamplerBudget() throws {
        var checked = 0
        for path in try RepoSource.files(under: "game", suffixes: [".gdshader"]) {
            let samplers = try Self.compatSamplers(in: RepoSource.shader(path).code, path: path)
            XCTAssertLessThanOrEqual(samplers.count, Self.budget,
                                     "\(path): \(samplers.count) Sampler unter gl_compatibility "
                                     + "(\(samplers.joined(separator: ", "))); macOS-GL linkt dann nicht (#336)")
            checked += 1
        }
        XCTAssertGreaterThan(checked, 10, "zu wenige Shader gefunden")
    }

    /// Der Terrain-Shader braucht den Compat-Zweig wirklich: ohne ihn läge er
    /// über dem Budget. Fällt der Zweig weg, soll das hier auffallen, nicht
    /// erst auf einem Mac ohne Vulkan.
    func testTerrainNeedsItsCompatibilityBranch() throws {
        let code = try RepoSource.shader("game/shaders/terrain.gdshader").code
        let compat = try Self.compatSamplers(in: code, path: "terrain.gdshader")
        let forward = try Self.compatSamplers(in: code, path: "terrain.gdshader", compatibility: false)
        XCTAssertGreaterThan(forward.count, Self.budget)
        XCTAssertLessThanOrEqual(compat.count, Self.budget)
    }

    /// Namen der Sampler-Uniforms, die im gewählten Renderer-Zweig stehen,
    /// wie Godots Präprozessor sie sieht: `#define`/`#ifdef`/`#ifndef`
    /// (Include-Guards, `CORRIDOR_DRY`, …) und die Renderer-Bedingung. Was
    /// Godot zur Laufzeit voranstellt (`FLUSSTAL_STUDY` der Bildstudie), fehlt
    /// hier: geprüft wird der Produktions-Build. Jede andere `#if`-Form bricht
    /// laut ab, statt still beide Zweige zu zählen.
    static func compatSamplers(in code: String, path: String,
                               compatibility: Bool = true) throws -> [String] {
        let sampler = try NSRegularExpression(pattern: #"^\s*uniform\s+[iu]?sampler\w*\s+(\w+)"#)
        var defined = Set<String>()
        var active: [Bool] = []
        var names: [String] = []
        for line in code.components(separatedBy: "\n") {
            let words = line.split(whereSeparator: \.isWhitespace).map(String.init)
            guard let directive = words.first else { continue }
            let open = !active.contains(false)
            switch directive {
            case "#ifdef" where words.count == 2: active.append(defined.contains(words[1]))
            case "#ifndef" where words.count == 2: active.append(!defined.contains(words[1]))
            case "#if" where words == ["#if", "CURRENT_RENDERER", "==", "RENDERER_COMPATIBILITY"]:
                active.append(compatibility)
            case "#else":
                guard let last = active.popLast() else { XCTFail("\(path): #else ohne #if"); return names }
                active.append(!last)
            case "#endif":
                guard active.popLast() != nil else { XCTFail("\(path): #endif ohne #if"); return names }
            case "#define" where open && words.count >= 2: defined.insert(words[1])
            default:
                if directive.hasPrefix("#if") || directive == "#elif" {
                    XCTFail("\(path): unbekannte Bedingung „\(line.trimmingCharacters(in: .whitespaces))“, Wächter erweitern")
                    return names
                }
                let range = NSRange(line.startIndex..., in: line)
                if open, let m = sampler.firstMatch(in: line, range: range),
                   let name = Range(m.range(at: 1), in: line) {
                    names.append(String(line[name]))
                }
            }
        }
        XCTAssertTrue(active.isEmpty, "\(path): #if ohne #endif")
        return names
    }
}
