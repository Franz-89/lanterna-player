// swift-tools-version:5.9
import PackageDescription

// Throwaway prototype: calls Homebrew's libmpv (mpv 0.42) directly. Not the production build.
let package = Package(
    name: "macos-video",
    platforms: [.macOS(.v14)],
    targets: [
        .target(
            name: "CMpv",
            path: "Sources/CMpv",
            publicHeadersPath: "include",
            cSettings: [.unsafeFlags(["-I/opt/homebrew/include"])],
            linkerSettings: [.unsafeFlags(["-L/opt/homebrew/lib", "-lmpv"])]
        ),
        .executableTarget(
            name: "macos-video",
            dependencies: ["CMpv"],
            path: "Sources/macos-video",
            swiftSettings: [.unsafeFlags(["-Xcc", "-I/opt/homebrew/include"])]
        ),
    ]
)
