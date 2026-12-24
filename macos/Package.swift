// swift-tools-version:5.9
import Foundation
import PackageDescription

// The Rust core is built first; see build.sh.
let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
let core =
    ProcessInfo.processInfo.environment["PERISCOPE_CORE"]
    ?? root.appendingPathComponent("target/release/libperiscope_core.a").path

let package = Package(
    name: "Periscope",
    platforms: [.macOS(.v13)],
    targets: [
        .target(name: "CPeriscope"),
        .executableTarget(
            name: "Periscope",
            dependencies: ["CPeriscope"],
            linkerSettings: [.unsafeFlags([core])]
        ),
    ]
)
