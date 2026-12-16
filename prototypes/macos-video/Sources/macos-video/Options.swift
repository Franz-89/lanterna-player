import Foundation

enum Mode: String { case wid, render }

struct Options {
    var file = ""
    var mode = Mode.wid
    var measure = false
    var fullscreenTest = false
    var resizeTest = false
    var inputTest = false
    var captureDir: String?
    var extra: [(String, String)] = []

    static func parse() -> Options? {
        var o = Options()
        var args = Array(CommandLine.arguments.dropFirst())[...]
        while let a = args.popFirst() {
            switch a {
            case "--mode":
                guard let v = args.popFirst(), let m = Mode(rawValue: v) else { return nil }
                o.mode = m
            case "--measure": o.measure = true
            case "--fullscreen-test": o.fullscreenTest = true
            case "--resize-test": o.resizeTest = true
            case "--input-test": o.inputTest = true
            case "--capture-dir": o.captureDir = args.popFirst()
            case "--mpv":
                guard let kv = args.popFirst(), let eq = kv.firstIndex(of: "=") else { return nil }
                o.extra.append((String(kv[..<eq]), String(kv[kv.index(after: eq)...])))
            default:
                if a.hasPrefix("--") { return nil }
                o.file = a
            }
        }
        return o.file.isEmpty ? nil : o
    }

    static let usage = "usage: macos-video <file> --mode wid|render [--measure] [--fullscreen-test] [--resize-test] [--input-test] [--capture-dir DIR] [--mpv key=value]"
}
