// swift-tools-version: 6.0
import PackageDescription

// `RiverSimBridge`: die Swift-Simulation als dynamische Bibliothek mit C-ABI
// für den Rust-Prozess. Gebaut und gelinkt wird sie von
// `crates/simbridge/build.rs`; Vertrag: `include/river_sim_bridge.h`.
let package = Package(
    name: "simbridge",
    platforms: [.macOS(.v13)],
    products: [
        .library(name: "RiverSimBridge", type: .dynamic, targets: ["RiverSimBridge"]),
    ],
    dependencies: [
        .package(name: "SimCore", path: "../../../SimCore"),
    ],
    targets: [
        .target(name: "RiverSimBridge",
                dependencies: [.product(name: "SimCore", package: "SimCore"),
                               .product(name: "SimRender", package: "SimCore")],
                swiftSettings: [.swiftLanguageMode(.v6)]),
    ]
)
