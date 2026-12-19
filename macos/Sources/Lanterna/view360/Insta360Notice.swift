import Foundation
import LanternaCore

/// What to tell about an Insta360 file that just loaded: it plays as its low-resolution preview, one of its
/// lenses cannot be used, or the other half of the recording is not on disk (`insta360_notice` in
/// `windows/src/app.rs`). All of them are warnings.
enum Insta360Notice {
    /// The message, or `nil` when there is nothing to say. The twin is named whether it is missing or on disk but
    /// unusable (another size, unreadable): either way only one lens is shown, as on Windows and Linux.
    static func text(for info: MediaInfo) -> String? {
        if info.insta360Preview { return Strings.insta360Preview }
        if !info.insta360MissingTwin { return info.insta360MissingLens ? Strings.insta360MissingLens : nil }
        guard let twin = insta360TwinOf(path: info.path) else { return nil }
        return Strings.insta360MissingTwin(file: URL(fileURLWithPath: twin).lastPathComponent)
    }
}
