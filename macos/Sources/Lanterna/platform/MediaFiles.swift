import Foundation
import LanternaCore
import UniformTypeIdentifiers

/// What the player offers for a loaded file. The kind of a loaded file is read here and nowhere else: every decision
/// asks a field of this profile.
extension MediaInfo {
    var profile: MediaProfile { mediaProfile(kind: kind, duration: duration, image: image) }
}

/// Which files count as media: the open panel's filters and the choice among dropped files.
enum MediaFiles {
    /// The kind of a file by its extension; `nil` when it is not media.
    static func kind(of url: URL) -> MediaKind? { mediaKindOfPath(path: url.path) }

    static func isMedia(_ url: URL) -> Bool { kind(of: url) != nil }

    /// One entry of the open panel's file type menu.
    struct Filter {
        let title: String
        /// The types the open panel accepts. Empty means every file.
        let contentTypes: [UTType]
    }

    /// What the open panel's file type menu offers, in this order: every media file (the union of the kinds), one
    /// entry per kind in the core's dialog order (`openableFormats()`), then every file.
    static func filters() -> [Filter] {
        let formats = openableFormats()
        let perKind = formats.map { Filter(title: title(of: $0), contentTypes: contentTypes(of: $0)) }
        let media = Filter(title: Strings.mediaFiles, contentTypes: perKind.flatMap(\.contentTypes))
        return [media] + perKind + [Filter(title: Strings.allFiles, contentTypes: [])]
    }

    /// The name of a kind's entry: the core names the text (`label_key`, such as `video_files`), the catalog has it
    /// as the same key in lowerCamelCase.
    static func title(of formats: KindFormats) -> String {
        let name = camelCase(formats.labelKey)
        var raw = 0
        while let key = Key(rawValue: raw) {
            if String(describing: key) == name { return Strings.text(key) }
            raw += 1
        }
        return formats.labelKey
    }

    /// `video_files` as `videoFiles`.
    static func camelCase(_ snake: String) -> String {
        let parts = snake.split(separator: "_")
        var name = String(parts.first ?? "")
        for part in parts.dropFirst() { name += part.prefix(1).uppercased() + part.dropFirst() }
        return name
    }

    /// The system type every file of a kind conforms to. A new kind in the core stops the build here until it is
    /// given its type.
    static func baseType(of media: MediaKind) -> UTType {
        switch media {
        case .video: .movie
        case .audio: .audio
        case .image: .image
        case .model: .threeDContent
        }
    }

    /// The types the open panel accepts for a kind: its base type plus the listed extensions (some, like mkv or
    /// opus, may not be registered with the system).
    static func contentTypes(of formats: KindFormats) -> [UTType] {
        var types = [baseType(of: formats.kind)]
        for ext in formats.extensions {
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

    /// The request for the paths on the command line: an address as the first argument opens on its own; otherwise the
    /// files (an address among them is left out) go through the same preparation as Finder and drops, so unsupported
    /// ones are dropped and one file keeps its folder as the playlist.
    static func request(fromArguments arguments: [String]) -> OpenRequest? {
        guard let first = arguments.first else { return nil }
        if SourceName.isAddress(first) { return .single(first) }
        let files = arguments.filter { !SourceName.isAddress($0) }
        switch prepareOpenFiles(paths: files) {
        case .single(let path): return .single(path)
        case .playlist(let paths): return .playlist(paths)
        }
    }

    /// Why a request cannot start, or `nil`. A folder (unless AVCHD), a broken alias or a path that
    /// vanished is refused before anything changes, so the file that plays keeps playing. Reads the
    /// file system: not for the main thread.
    static func refusal(for request: OpenRequest) -> String? {
        func isOpenable(_ path: String) -> Bool {
            var isDirectory: ObjCBool = false
            guard FileManager.default.fileExists(atPath: path, isDirectory: &isDirectory) else { return false }
            return !isDirectory.boolValue || isAvchdFolder(path: path)
        }
        switch request {
        case .single(let path): return SourceName.isAddress(path) || isOpenable(path) ? nil : "not a file: \(path)"
        case .playlist(let paths): return paths.contains(where: isOpenable) ? nil : "no supported media files"
        }
    }

    /// The file to open among several dropped or opened ones: the first media file, else the first file
    /// (mpv may still play it); `nil` when there is no file URL at all.
    static func pick(from urls: [URL]) -> URL? {
        let files = urls.filter(\.isFileURL)
        return files.first(where: isMedia) ?? files.first
    }
}

/// What a source (a file path or a network address) is called on screen and in the system.
enum SourceName {
    /// Whether the app's path for a source is a network address, which has no file behind it.
    static func isAddress(_ path: String) -> Bool { LanternaCore.isAddress(path: path) }

    /// The file name, or for an address its last part without user name, password, query and fragment (the
    /// core's rule, the same as on Windows and Linux).
    static func display(_ path: String) -> String {
        isAddress(path) ? sourceDisplayName(path: path) : URL(fileURLWithPath: path).lastPathComponent
    }

    /// The text a log or a copy may carry: an address without its user name, password, query and fragment.
    static func loggable(_ path: String) -> String { isAddress(path) ? sourceLogLabel(path: path) : path }
}

/// The window title: the media title, else the file name, else the app name.
enum WindowTitle {
    static func make(mediaTitle: String?, path: String?) -> String {
        if let mediaTitle, !mediaTitle.trimmingCharacters(in: .whitespaces).isEmpty { return mediaTitle }
        if let path, !path.isEmpty {
            let name = SourceName.display(path)
            if !name.isEmpty { return name }
        }
        return Strings.appName
    }
}

/// Where a screenshot goes: "<title> <yyyy-MM-dd HH-mm-ss>.png" in `directory`, named by the core's rule (the same as
/// on Windows and Linux), with " (2)" and so on when two shots come in one second.
enum ScreenshotName {
    static func timestamp(date: Date, timeZone: TimeZone = .current) -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = timeZone
        formatter.dateFormat = "yyyy-MM-dd HH-mm-ss"
        return formatter.string(from: date)
    }

    static func make(title: String, date: Date, timeZone: TimeZone = .current) -> String {
        screenshotFileName(title: title, fallback: Strings.appName, timestamp: timestamp(date: date, timeZone: timeZone))
    }

    static func path(in directory: URL, title: String, date: Date) -> String {
        screenshotFilePath(directory: directory.path, title: title, fallback: Strings.appName, timestamp: timestamp(date: date))
    }
}
