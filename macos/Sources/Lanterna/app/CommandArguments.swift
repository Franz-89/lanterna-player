import AppKit

/// Command line parsing.
enum Geometry {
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
