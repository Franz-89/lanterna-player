import AppKit

/// Pure window-size helpers.
enum Geometry {
    /// Largest content size with the video's aspect ratio that fits `fraction` of `area` in both directions.
    static func fittedContentSize(video: NSSize, in area: NSSize, fraction: CGFloat) -> NSSize {
        guard video.width > 0, video.height > 0, area.width > 0, area.height > 0 else { return area }
        let scale = min(area.width * fraction / video.width, area.height * fraction / video.height)
        return NSSize(width: (video.width * scale).rounded(), height: (video.height * scale).rounded())
    }

    /// The window before any video is known: `size`, shrunk (never enlarged) to `fraction` of `area` when
    /// the screen is small.
    static func emptyContentSize(_ size: NSSize, in area: NSSize, fraction: CGFloat) -> NSSize {
        guard size.width > 0, size.height > 0, area.width > 0, area.height > 0 else { return size }
        let scale = min(1, area.width * fraction / size.width, area.height * fraction / size.height)
        return NSSize(width: (size.width * scale).rounded(), height: (size.height * scale).rounded())
    }

    /// Parses `Lanterna [file...] [--measure]`: every argument not starting with `-` is a file (several make a
    /// playlist, as on Windows and Linux). The system's own options (`-AppleLanguages (it)`,
    /// `-NSDocumentRevisionsDebugMode YES`) carry a value that is not a file.
    static func parseArguments(_ args: [String]) -> (files: [String], measure: Bool) {
        let rest = args.dropFirst()
        var files: [String] = []
        var skipValue = false
        for arg in rest {
            if skipValue {
                skipValue = false
            } else if arg.hasPrefix("--") {
                continue
            } else if arg.hasPrefix("-") {
                skipValue = arg.hasPrefix("-Apple") || arg.hasPrefix("-NS")
            } else {
                files.append(arg)
            }
        }
        return (files, rest.contains("--measure"))
    }
}
