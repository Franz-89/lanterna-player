import AppKit
import LanternaCore

/// The window frame and volume kept between launches, in the core's settings file
/// (`~/Library/Application Support/Lanterna/settings.toml`, never shared with Windows).
enum WindowMemory {
    /// A saved frame is used only when it is at least half visible on a connected screen and not smaller
    /// than the minimum window size; otherwise the default size applies. `screens` are visible frames.
    /// The rule is the core's, the same on every platform.
    static func restoredFrame(saved: NSRect, screens: [NSRect], minimum: NSSize) -> NSRect? {
        let areas = screens.map { ScreenArea(left: $0.minX, top: $0.minY, right: $0.maxX, bottom: $0.maxY) }
        let usable = savedWindowIsUsable(
            saved: geometry(for: saved, maximized: false), screens: areas,
            minWidth: UInt32(clamping: Int(minimum.width.rounded(.up))),
            minHeight: UInt32(clamping: Int(minimum.height.rounded(.up))))
        return usable ? saved : nil
    }

    static func geometry(for frame: NSRect, maximized: Bool) -> WindowGeometry {
        WindowGeometry(
            x: Int32(clamping: Int(frame.minX.rounded())), y: Int32(clamping: Int(frame.minY.rounded())),
            width: UInt32(clamping: Int(frame.width.rounded())), height: UInt32(clamping: Int(frame.height.rounded())),
            maximized: maximized)
    }

    static func frame(of geometry: WindowGeometry) -> NSRect {
        NSRect(x: Int(geometry.x), y: Int(geometry.y), width: Int(geometry.width), height: Int(geometry.height))
    }

    /// The saved frame, read synchronously before the window exists: the settings file is a few lines.
    static func loadSavedFrame() -> NSRect? {
        guard let settings = try? AppSettingsFile.load(), let saved = settings.window else { return nil }
        return frame(of: saved)
    }

    /// Writes the window frame and the volume into the settings loaded at start (nothing else changes).
    static func save(settings: Settings, volume: Double?, window: WindowGeometry?) {
        var updated = settings
        if let volume { updated.volume = UInt32(min(max(volume.rounded(), 0), volumeLimit(casting: false))) }
        if let window { updated.window = window }
        AppSettingsFile.save(updated)
    }
}
