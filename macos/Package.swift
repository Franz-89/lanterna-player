// swift-tools-version: 6.4
import PackageDescription

// `ffi/generate-swift.sh` (called from `build.sh`) builds the static library, generates the C module
// and the Swift bindings in Sources/LanternaFFI and Sources/LanternaCore, and copies the library it
// generated them from to ffi/target/lanterna/. Linking that one copy, whatever the Swift build
// configuration, keeps the bindings and the library from the same Rust build: a debug library with
// release bindings (or the reverse) fails UniFFI's checksum check at launch.
let ffiLib = "\(Context.packageDirectory)/ffi/target/lanterna/liblanterna_ffi.a"

let package = Package(
    name: "Lanterna",
    platforms: [.macOS(.v14)],
    products: [.executable(name: "Lanterna", targets: ["Lanterna"])],
    targets: [
        .systemLibrary(name: "LanternaFFI", path: "Sources/LanternaFFI"),
        .target(
            name: "LanternaCore",
            dependencies: ["LanternaFFI"],
            swiftSettings: [.swiftLanguageMode(.v5)],
            linkerSettings: [
                .unsafeFlags([ffiLib]),
                .linkedFramework("CoreFoundation"),
                .linkedFramework("Security"),
                .linkedFramework("SystemConfiguration"),
                // The meshopt decoders inside the Rust library are C++.
                .linkedLibrary("c++"),
            ]
        ),
        .executableTarget(
            name: "Lanterna",
            dependencies: ["LanternaCore"],
            swiftSettings: [.swiftLanguageMode(.v5)]
        ),
        .testTarget(
            name: "LanternaTests",
            dependencies: ["Lanterna"],
            swiftSettings: [.swiftLanguageMode(.v5)]
        ),
    ]
)
