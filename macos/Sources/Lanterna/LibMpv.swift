import Foundation

/// Where libmpv lives and how to start loading it early.
enum LibMpv {
    /// `LANTERNA_MPV_DLL`, else the Homebrew copy (until the app bundles its own).
    static var path: String {
        ProcessInfo.processInfo.environment["LANTERNA_MPV_DLL"] ?? "/opt/homebrew/lib/libmpv.2.dylib"
    }

    /// Maps libmpv and its dependent libraries on a background thread so that the later load done by
    /// the core is a cheap reference-count bump. Call as the first thing in `main`.
    static func warmUp() {
        let path = path
        Thread.detachNewThread {
            _ = dlopen(path, RTLD_LAZY)
        }
    }
}
