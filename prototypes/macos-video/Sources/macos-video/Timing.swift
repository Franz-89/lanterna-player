import Foundation

/// Milliseconds since process creation (kernel `p_starttime`, set at fork, so dyld and library loading count),
/// the same origin the Windows app uses (`GetProcessTimes` creation time).
enum Timing {
    private static var t0: Double = 0
    private static let lock = NSLock()
    private static var window = -1, loaded = -1, first = -1

    static func initOrigin() {
        var mib: [Int32] = [CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()]
        var info = kinfo_proc()
        var size = MemoryLayout<kinfo_proc>.size
        if sysctl(&mib, 4, &info, &size, nil, 0) == 0 {
            let tv = info.kp_proc.p_un.__p_starttime
            t0 = Double(tv.tv_sec) + Double(tv.tv_usec) / 1e6
        }
    }

    static func nowMs() -> Int {
        var tv = timeval()
        gettimeofday(&tv, nil)
        return Int((Double(tv.tv_sec) + Double(tv.tv_usec) / 1e6 - t0) * 1000)
    }

    static func markWindow() { lock.lock(); if window < 0 { window = nowMs() }; lock.unlock() }
    static func markLoaded() { lock.lock(); if loaded < 0 { loaded = nowMs() }; lock.unlock() }
    /// Only counts after the file is loaded, like `timing::mark_first_frame` on Windows.
    static func markFirstFrame() -> Bool {
        lock.lock(); defer { lock.unlock() }
        if loaded >= 0, first < 0 { first = nowMs(); return true }
        return false
    }
    static var isLoaded: Bool { lock.lock(); defer { lock.unlock() }; return loaded >= 0 }

    static func emit(impl: String) {
        lock.lock()
        let line = "LANTERNA_TIMING {\"impl\":\"\(impl)\",\"window_ms\":\(window),\"loaded_ms\":\(loaded),\"first_frame_ms\":\(first)}"
        lock.unlock()
        print(line)
        fflush(stdout)
        let path = ProcessInfo.processInfo.environment["LANTERNA_TIMINGS_LOG"] ?? "timings.log"
        if let h = FileHandle(forWritingAtPath: path) ?? {
            FileManager.default.createFile(atPath: path, contents: nil)
            return FileHandle(forWritingAtPath: path)
        }() {
            h.seekToEndOfFile()
            h.write((line + "\n").data(using: .utf8)!)
            h.closeFile()
        }
    }
}
