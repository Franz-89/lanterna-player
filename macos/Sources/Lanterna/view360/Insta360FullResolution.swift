import Foundation
import LanternaCore

/// The question asked when the user opens an Insta360 low-resolution preview (LRV) and its complete original is
/// beside it: play the original instead? Which entry is asked about, and which file replaces it, is the core's rule
/// (the same on Windows and Linux).
enum Insta360FullResolution {
    /// The two lines of the question, as in the Windows dialog.
    static var text: String { "\(Strings.text(.insta360FullQuestion))\n\n\(Strings.text(.insta360FullDetail))" }

    private static func paths(of request: MediaFiles.OpenRequest) -> [String] {
        switch request {
        case .single(let path): [path]
        case .playlist(let paths): paths
        }
    }

    /// Whether the request could need the question: the entry that starts playing is named like a preview. Names
    /// only (the core's rule): it does not touch the disk, so an ordinary open pays nothing.
    static func mayOffer(for request: MediaFiles.OpenRequest) -> Bool {
        insta360PreviewEntry(paths: paths(of: request)) != nil
    }

    /// The request with the preview replaced by its original, or `nil` when there is nothing to ask. Reads the disk:
    /// not for the main thread.
    static func fullResolution(for request: MediaFiles.OpenRequest) -> MediaFiles.OpenRequest? {
        guard let offer = insta360FullResolutionOffer(paths: paths(of: request)) else { return nil }
        switch request {
        case .single: return .single(offer.path)
        case .playlist(var paths):
            paths[Int(offer.index)] = offer.path
            return .playlist(paths)
        }
    }
}
