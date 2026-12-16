import Foundation

/// Where libmpv lives. The core loads it, on the startup thread (see `Startup`).
enum LibMpv {
    /// `LANTERNA_MPV_DLL`, else the Homebrew copy (until the app bundles its own).
    static var path: String {
        ProcessInfo.processInfo.environment["LANTERNA_MPV_DLL"] ?? "/opt/homebrew/lib/libmpv.2.dylib"
    }
}
