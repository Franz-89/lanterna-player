import Foundation
import LanternaCore
import UniformTypeIdentifiers

/// Which files count as media: the open panel's filters and the choice among dropped files.
enum MediaFiles {
    /// The core's lists (`core/src/media/formats.rs`, also used by the folder playlist), lowercase without the dot.
    static let videoExtensions: [String] = LanternaCore.videoExtensions()
    static let audioExtensions: [String] = LanternaCore.audioExtensions()

    /// The kind of a file by its extension; `nil` when it is neither.
    static func kind(of url: URL) -> MediaKind? { mediaKindOfPath(path: url.path) }

    static func isMedia(_ url: URL) -> Bool { kind(of: url) != nil }

    /// What the open panel's file type menu offers, in this order.
    enum Filter: CaseIterable {
        case media, video, audio, all

        var title: String {
            switch self {
            case .media: Strings.mediaFiles
            case .video: Strings.videoFiles
            case .audio: Strings.audioFiles
            case .all: Strings.allFiles
            }
        }

        /// The types the open panel accepts: every type of the kind that the system knows plus the listed
        /// extensions (some, like mkv or opus, may not be registered). Empty means every file.
        var contentTypes: [UTType] {
            switch self {
            case .media: MediaFiles.types(.movie, MediaFiles.videoExtensions) + MediaFiles.types(.audio, MediaFiles.audioExtensions)
            case .video: MediaFiles.types(.movie, MediaFiles.videoExtensions)
            case .audio: MediaFiles.types(.audio, MediaFiles.audioExtensions)
            case .all: []
            }
        }
    }

    private static func types(_ base: UTType, _ extensions: [String]) -> [UTType] {
        var types = [base]
        for ext in extensions {
            if let type = UTType(filenameExtension: ext), !types.contains(type) { types.append(type) }
        }
        return types
    }

    /// What opening a set of files does: one file plays as before (its folder is the playlist); several media files
    /// become the playlist, in the order received.
    enum OpenRequest: Equatable {
        case single(String)
        case playlist([String])
    }

    static func request(from urls: [URL]) -> OpenRequest? {
        let files = urls.filter(\.isFileURL)
        if files.isEmpty { return nil }
        switch prepareOpenFiles(paths: files.map(\.path)) {
        case .single(let path): return .single(path)
        case .playlist(let paths): return .playlist(paths)
        }
    }

    /// The file to open among several dropped or opened ones: the first media file, else the first file
    /// (mpv may still play it); `nil` when there is no file URL at all.
    static func pick(from urls: [URL]) -> URL? {
        let files = urls.filter(\.isFileURL)
        return files.first(where: isMedia) ?? files.first
    }
}

/// The window title: the media title, else the file name, else the app name.
enum WindowTitle {
    static func make(mediaTitle: String?, path: String?) -> String {
        if let mediaTitle, !mediaTitle.trimmingCharacters(in: .whitespaces).isEmpty { return mediaTitle }
        if let path, !path.isEmpty {
            let name = URL(fileURLWithPath: path).lastPathComponent
            if !name.isEmpty { return name }
        }
        return Strings.appName
    }
}

/// File name of a screenshot: "<title> <yyyy-MM-dd HH.mm.ss>.png" (no characters a file name cannot hold).
enum ScreenshotName {
    static func make(title: String, date: Date, timeZone: TimeZone = .current) -> String {
        let cleaned = String(title.map { "/:\\\0".contains($0) ? "-" : $0 })
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let base = cleaned.isEmpty ? Strings.appName : cleaned
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = timeZone
        formatter.dateFormat = "yyyy-MM-dd HH.mm.ss"
        return "\(base) \(formatter.string(from: date)).png"
    }
}
