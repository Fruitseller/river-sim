// swift-tools-version: 6.0
import PackageDescription

// `simexport` (Issue #344): schreibt die Zustandsfelder eines Spielstands als
// Rohpuffer für den Rust-Renderer. Eigenes Paket neben `SimCore`, damit
// `SimCore/Sources` (Quelle des Build-Stempels der Godot-Extension) unberührt
// bleibt. Sprachmodus wie SimCore: Swift 6 je Target.
let package = Package(
    name: "simexport",
    platforms: [.macOS(.v13)],
    products: [
        .executable(name: "simexport", targets: ["simexport"]),
    ],
    dependencies: [
        .package(name: "SimCore", path: "../../../SimCore"),
    ],
    targets: [
        // Die ganze Logik, damit die Tests sie ohne Prozessstart erreichen.
        .target(name: "SimExportKit",
                dependencies: [.product(name: "SimCore", package: "SimCore")],
                swiftSettings: [.swiftLanguageMode(.v6)]),
        .executableTarget(name: "simexport", dependencies: ["SimExportKit"],
                          swiftSettings: [.swiftLanguageMode(.v6)]),
        .testTarget(name: "SimExportTests",
                    dependencies: ["SimExportKit",
                                   .product(name: "SimCore", package: "SimCore")],
                    swiftSettings: [.swiftLanguageMode(.v6)]),
    ]
)
