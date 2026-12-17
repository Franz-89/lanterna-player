import Foundation
import UniformTypeIdentifiers

/// Which files count as video: the open panel's filter and the choice among dropped files.
enum VideoFiles {
    /// Same list as the core's folder playlist (`core/src/playlist.rs`), lowercase without the dot.
    static let extensions = [
        "mkv", "mk3d", "mp4", "m4v", "mov", "qt", "3gp", "3g2", "avi", "divx", "webm", "wmv", "asf", "flv", "f4v", "ts",
        "mts", "m2ts", "m2t", "mpg", "mpeg", "m2v", "vob", "ogv", "ogm", "mxf", "rm", "rmvb", "dv",
    ]

    static func isVideo(_ url: URL) -> Bool {
        extensions.contains(url.pathExtension.lowercased())
    }

    /// The types the open panel accepts: every movie type the system knows plus the listed extensions
    /// (some, like mkv, may not be registered as movies).
    static var contentTypes: [UTType] {
        var types: [UTType] = [.movie]
        for ext in extensions {
            if let type = UTType(filenameExtension: ext), !types.contains(type) { types.append(type) }
        }
        return types
    }

    /// The file to open among several dropped or opened ones: the first video, else the first file
    /// (mpv may still play it, e.g. audio); `nil` when there is no file URL at all.
    static func pick(from urls: [URL]) -> URL? {
        let files = urls.filter(\.isFileURL)
        return files.first(where: isVideo) ?? files.first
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
