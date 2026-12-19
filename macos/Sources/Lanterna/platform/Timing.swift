import Foundation

/// Startup instrumentation (`--measure`): milliseconds since process creation (the kernel's process
/// start time, so dyld and library loading count), the same origin and meaning as `windows/src/platform/timing.rs`.
enum Timing {
    private static var origin: Double = 0
    private static let lock = NSLock()
    private static var window = -1, loaded = -1, firstFrame = -1
    private static var splits: [(String, Int)] = []
    /// Set from `--measure`: enables the intermediate marks printed as `LANTERNA_SPLIT`.
    nonisolated(unsafe) static var detailed = false

    /// Records the process start time as the origin of all measurements. Call first in `main`.
    static func initOrigin() {
        var mib: [Int32] = [CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()]
        var info = kinfo_proc()
        var size = MemoryLayout<kinfo_proc>.size
        if sysctl(&mib, 4, &info, &size, nil, 0) == 0 {
            let tv = info.kp_proc.p_un.__p_starttime
            origin = Double(tv.tv_sec) + Double(tv.tv_usec) / 1e6
        }
    }

    private static func nowMs() -> Int {
        var tv = timeval()
        gettimeofday(&tv, nil)
        return Int((Double(tv.tv_sec) + Double(tv.tv_usec) / 1e6 - origin) * 1000)
    }

    /// Records an intermediate point of the startup (only with `--measure`).
    static func mark(_ name: String) {
        guard detailed else { return }
        lock.withLock { splits.append((name, nowMs())) }
    }

    /// The window is on screen (first call only).
    static func markWindow() {
        lock.withLock { if window < 0 { window = nowMs() } }
    }

    /// The file is loaded (first call only).
    static func markLoaded() {
        lock.withLock { if loaded < 0 { loaded = nowMs() } }
    }

    /// A frame was drawn after the file loaded. Returns true the first time only.
    static func markFirstFrame() -> Bool {
        lock.withLock {
            guard loaded >= 0, firstFrame < 0 else { return false }
            firstFrame = nowMs()
            return true
        }
    }

    static var isLoaded: Bool { lock.withLock { loaded >= 0 } }

    /// Prints the `LANTERNA_TIMING` line and appends it to `timings.log`: next to the app bundle, or
    /// at `LANTERNA_TIMINGS_LOG` when set.
    static func emit() {
        let line = lock.withLock {
            "LANTERNA_TIMING {\"impl\":\"macos\",\"window_ms\":\(window),\"loaded_ms\":\(loaded),\"first_frame_ms\":\(firstFrame)}"
        }
        print(line)
        if detailed {
            let parts = lock.withLock { splits.map { "\"\($0.0)\":\($0.1)" } }
            print("LANTERNA_SPLIT {\(parts.joined(separator: ","))}")
        }
        fflush(stdout)
        let path = ProcessInfo.processInfo.environment["LANTERNA_TIMINGS_LOG"] ?? defaultLogPath()
        guard let data = (line + "\n").data(using: .utf8) else { return }
        if !FileManager.default.fileExists(atPath: path) {
            FileManager.default.createFile(atPath: path, contents: nil)
        }
        if let handle = FileHandle(forWritingAtPath: path) {
            handle.seekToEndOfFile()
            handle.write(data)
            handle.closeFile()
        }
    }

    private static func defaultLogPath() -> String {
        var url = Bundle.main.bundleURL
        if url.pathExtension != "app" {
            url = URL(fileURLWithPath: CommandLine.arguments[0]).resolvingSymlinksInPath()
            url.deleteLastPathComponent()
            return url.appendingPathComponent("timings.log").path
        }
        return url.deletingLastPathComponent().appendingPathComponent("timings.log").path
    }
}
