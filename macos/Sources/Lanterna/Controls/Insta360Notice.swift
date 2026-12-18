import Foundation
import LanternaCore

/// What to tell about an Insta360 file that just loaded: it plays as its low-resolution preview, one of its
/// lenses cannot be used, or the other half of the recording is not on disk (`insta360_notice` in
/// `windows/src/app.rs`). All of them are warnings.
enum Insta360Notice {
    /// The message, or `nil` when there is nothing to say. `twinExists` tells whether a file is on disk.
    static func text(for info: MediaInfo, twinExists: (String) -> Bool = { FileManager.default.fileExists(atPath: $0) }) -> String? {
        if info.insta360Preview { return Strings.insta360Preview }
        if !info.insta360MissingTwin { return info.insta360MissingLens ? Strings.insta360MissingLens : nil }
        // A twin that is on disk but unusable is not named: only a missing file is.
        guard let twin = insta360TwinOf(path: info.path), !twinExists(twin) else { return nil }
        return Strings.insta360MissingTwin(file: URL(fileURLWithPath: twin).lastPathComponent)
    }
}
