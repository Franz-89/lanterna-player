import Foundation
import LanternaCore

/// The question asked when the user opens an Insta360 low-resolution preview (LRV) and its complete original is
/// beside it: play the original instead? The pairing rules are the core's (`full_resolution_for_lrv`); the
/// eligibility is the one of the Windows engine: only the entry the request starts playing is asked about.
enum Insta360FullResolution {
    /// The two lines of the question, as in the Windows dialog.
    static var text: String { "\(Strings.text(.insta360FullQuestion))\n\n\(Strings.text(.insta360FullDetail))" }

    /// A cheap test on the name alone, so an ordinary open pays nothing: only `LRV_…` recordings can be previews.
    static func mayBePreview(_ path: String) -> Bool {
        guard !path.contains("://") else { return false }
        let url = URL(fileURLWithPath: path)
        return url.lastPathComponent.uppercased().hasPrefix("LRV_") && ["lrv", "insv"].contains(url.pathExtension.lowercased())
    }

    /// The entry of the request that starts playing: the only one of a single file, else the first media file.
    private static func startingEntry(of request: MediaFiles.OpenRequest) -> (index: Int, path: String)? {
        switch request {
        case .single(let path): return SourceName.isAddress(path) ? nil : (0, path)
        case .playlist(let paths): return paths.enumerated().first { isMediaFile(path: $0.element) }.map { ($0.offset, $0.element) }
        }
    }

    /// Whether the request could need the question. Names only: it does not touch the disk.
    static func mayOffer(for request: MediaFiles.OpenRequest) -> Bool {
        startingEntry(of: request).map { mayBePreview($0.path) } ?? false
    }

    /// The request with the preview replaced by its original, or `nil` when there is nothing to ask. Reads the disk:
    /// not for the main thread.
    static func fullResolution(for request: MediaFiles.OpenRequest) -> MediaFiles.OpenRequest? {
        guard let entry = startingEntry(of: request), mayBePreview(entry.path),
            FileManager.default.fileExists(atPath: entry.path), let original = fullResolutionForLrv(path: entry.path)
        else { return nil }
        switch request {
        case .single: return .single(original)
        case .playlist(var paths):
            paths[entry.index] = original
            return .playlist(paths)
        }
    }
}
