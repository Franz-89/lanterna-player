import Foundation
import CMpv

/// Thin wrapper over the libmpv client API (the part both modes share).
final class Mpv {
    let handle: OpaquePointer
    var onFileLoaded: (() -> Void)?
    var onPlaybackRestart: (() -> Void)?
    var onEndFile: ((_ reason: Int32, _ error: Int32) -> Void)?
    var onVideoReconfig: (() -> Void)?

    init() {
        handle = mpv_create()
    }

    func option(_ name: String, _ value: String) {
        let rc = mpv_set_option_string(handle, name, value)
        if rc < 0 { log("option \(name)=\(value) failed: \(String(cString: mpv_error_string(rc)))") }
    }

    func setWid(_ view: AnyObject) {
        var wid = Int64(Int(bitPattern: Unmanaged.passUnretained(view).toOpaque()))
        let rc = mpv_set_option(handle, "wid", MPV_FORMAT_INT64, &wid)
        if rc < 0 { log("wid option rejected: \(String(cString: mpv_error_string(rc)))") }
    }

    func initialize() -> Bool {
        mpv_request_log_messages(handle, ProcessInfo.processInfo.environment["LANTERNA_MPV_LOG"] ?? "warn")
        let rc = mpv_initialize(handle)
        if rc < 0 { log("mpv_initialize failed: \(String(cString: mpv_error_string(rc)))") }
        return rc >= 0
    }

    func command(_ args: [String]) {
        var cargs: [UnsafePointer<CChar>?] = args.map { UnsafePointer(strdup($0)) } + [nil]
        mpv_command(handle, &cargs)
        for p in cargs { free(UnsafeMutablePointer(mutating: p)) }
    }

    func property(_ name: String) -> String? {
        guard let c = mpv_get_property_string(handle, name) else { return nil }
        defer { mpv_free(c) }
        return String(cString: c)
    }

    func setProperty(_ name: String, _ value: String) { mpv_set_property_string(handle, name, value) }

    /// Runs until mpv shuts down; call on a background thread.
    func runEventLoop() {
        while true {
            guard let ev = mpv_wait_event(handle, 0.25) else { continue }
            switch ev.pointee.event_id {
            case MPV_EVENT_SHUTDOWN:
                return
            case MPV_EVENT_LOG_MESSAGE:
                if let d = ev.pointee.data?.assumingMemoryBound(to: mpv_event_log_message.self).pointee {
                    log("mpv[\(String(cString: d.level))] \(String(cString: d.prefix)): \(String(cString: d.text).trimmingCharacters(in: .newlines))")
                }
            case MPV_EVENT_FILE_LOADED: onFileLoaded?()
            case MPV_EVENT_VIDEO_RECONFIG: onVideoReconfig?()
            case MPV_EVENT_PLAYBACK_RESTART: onPlaybackRestart?()
            case MPV_EVENT_END_FILE:
                if let d = ev.pointee.data?.assumingMemoryBound(to: mpv_event_end_file.self).pointee {
                    let err = d.error
                    log("END_FILE reason=\(d.reason.rawValue) error=\(err)\(err < 0 ? " (" + String(cString: mpv_error_string(err)) + ")" : "")")
                    onEndFile?(Int32(d.reason.rawValue), err)
                }
            default: break
            }
        }
    }
}

func log(_ s: String) {
    FileHandle.standardError.write((s + "\n").data(using: .utf8)!)
}
