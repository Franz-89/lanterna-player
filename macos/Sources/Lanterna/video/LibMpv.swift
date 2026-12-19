import Foundation

/// Where libmpv lives. The core loads it, on the startup thread (see `Startup`).
enum LibMpv {
    /// `LANTERNA_MPV_DLL`, else the copy inside the app (`Contents/Frameworks`). A debug build, which `build.sh` does
    /// not bundle, falls back to the Homebrew copy; a release build never does, so it cannot pick up a different libmpv.
    static var path: String {
        if let override = ProcessInfo.processInfo.environment["LANTERNA_MPV_DLL"] { return override }
        if let bundled = Bundle.main.privateFrameworksURL?.appendingPathComponent("libmpv.2.dylib").path,
           FileManager.default.fileExists(atPath: bundled) {
            return bundled
        }
        #if DEBUG
        return "/opt/homebrew/lib/libmpv.2.dylib"
        #else
        return Bundle.main.privateFrameworksURL?.appendingPathComponent("libmpv.2.dylib").path ?? "libmpv.2.dylib"
        #endif
    }
}
