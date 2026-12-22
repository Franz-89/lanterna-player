import AppKit

/// Where everything sits in the audio window (`windows/src/audio_mode/layout.rs`, `windows/src/window.rs`). Pure
/// geometry in points, shared by the view, the window and the tests. Coordinates have the origin at the top
/// left of the layout area: the window's content below the title bar, 660 × 160 by default.
enum AudioGeometry {
    private static let titleH: CGFloat = 26
    private static let detailsH: CGFloat = 20
    /// Widest the fullscreen cover and title block grows, so the text stays readable on a huge screen.
    private static let blockMaxW: CGFloat = 560

    /// Side of the square cover of the compact window.
    static func coverSide(clientHeight: CGFloat) -> CGFloat { max(clientHeight - 2 * Theme.audioPad, 0) }

    /// Width of the control bar to the right of the cover.
    static func barWidth(client: CGSize) -> CGFloat {
        max(client.width - 3 * Theme.audioPad - coverSide(clientHeight: client.height), 0)
    }

    /// The control bar of the compact window: against the right and bottom padding.
    static func barFrame(client: CGSize) -> CGRect {
        let width = barWidth(client: client)
        return CGRect(x: client.width - Theme.audioPad - width, y: client.height - Theme.audioPad - Theme.audioBarH,
                      width: width, height: Theme.audioBarH)
    }

    /// The elements of the audio view: the block that holds them and, inside it, the cover and the text lines.
    struct Layout: Equatable {
        var bounds: CGRect
        var cover: CGRect
        var title: CGRect
        var details: CGRect?
        /// Fullscreen: the text is centred under the cover.
        var centered: Bool
    }

    /// Compact: the cover on the left, the text on the right. Fullscreen (`compact` false): a large cover in
    /// the middle with the text below it, above the bar.
    static func layout(client: CGSize, compact: Bool, hasDetails: Bool) -> Layout {
        let pad = Theme.audioPad
        if compact {
            let side = coverSide(clientHeight: client.height)
            let bounds = CGRect(x: pad, y: pad, width: max(client.width - 2 * pad, 0), height: side)
            let x = side + pad
            let textW = max(bounds.width - x, 0)
            return Layout(
                bounds: bounds, cover: CGRect(x: 0, y: 0, width: side, height: side),
                title: CGRect(x: x, y: hasDetails ? 6 : 6 + detailsH / 2, width: textW, height: titleH),
                details: hasDetails ? CGRect(x: x, y: 6 + titleH, width: textW, height: detailsH) : nil,
                centered: false)
        }
        let side = min(client.width, client.height) * Theme.audioCoverFraction
        let width = min(max(client.width - 2 * pad, side), max(side, blockMaxW))
        let titleY = side + 12
        let height = titleY + titleH + (hasDetails ? detailsH : 0)
        let bottom = client.height - Theme.barH - 2 * Theme.barMargin
        let y = max(min((client.height - side) / 2, bottom - height), 0)
        return Layout(
            bounds: CGRect(x: (client.width - width) / 2, y: y, width: width, height: height),
            cover: CGRect(x: (width - side) / 2, y: 0, width: side, height: side),
            title: CGRect(x: 0, y: titleY, width: width, height: titleH),
            details: hasDetails ? CGRect(x: 0, y: titleY + titleH, width: width, height: detailsH) : nil,
            centered: true)
    }

    // MARK: The window

    /// The layout-area width to give the window: the remembered one (660 when there is none), kept between the
    /// minimum and the width of the screen.
    static func width(requested: CGFloat?, screenWidth: CGFloat) -> CGFloat {
        let wanted = requested ?? Theme.audioWindowDefaultW
        return min(max(wanted, Theme.audioWindowMinW), max(screenWidth, Theme.audioWindowMinW))
    }

    /// The window frame for the compact size: the top left corner stays where it is, and the window is pushed
    /// back inside `area` (the screen's visible frame) if it would stick out. `titleBar` is the height the
    /// title bar takes above the layout area.
    static func frame(current: NSRect, titleBar: CGFloat, requestedWidth: CGFloat?, area: NSRect) -> NSRect {
        let size = NSSize(width: width(requested: requestedWidth, screenWidth: area.width), height: Theme.audioClientH + titleBar)
        let x = min(max(current.minX, area.minX), max(area.maxX - size.width, area.minX))
        let top = min(max(current.maxY, area.minY + size.height), area.maxY)
        return NSRect(x: x, y: top - size.height, width: size.width, height: size.height)
    }

    /// The video window's frame to come back to when audio starts: the window's own frame, or, when it is
    /// fullscreen, the one it had before, or, when it is zoomed, the last unzoomed one (never the zoomed or
    /// fullscreen frame itself). Falls back to what was kept before.
    static func videoFrameToKeep(
        current: NSRect, beforeFullScreen: NSRect?, unzoomed: NSRect?, fullScreen: Bool, zoomed: Bool, previous: NSRect?
    ) -> NSRect {
        if fullScreen { return beforeFullScreen ?? previous ?? current }
        if zoomed { return unzoomed ?? previous ?? current }
        return current
    }

    /// The width worth remembering after the user resized the window: a whole number of points, and only a
    /// real choice (not a window that is zoomed, fullscreen or narrower than the minimum).
    static func widthToRemember(layoutWidth: CGFloat, fullScreen: Bool, zoomed: Bool) -> CGFloat? {
        guard !fullScreen, !zoomed, layoutWidth >= Theme.audioWindowMinW else { return nil }
        return layoutWidth.rounded()
    }
}

/// The width of the audio window, kept between launches in a file of its own next to the settings
/// (`audio-width`, in points), like the Windows app. Read once, when the first audio file opens.
enum AudioWidthStore {
    static let fileName = "audio-width"

    /// The stored width; `nil` when missing, not a number or under the minimum.
    static func load(from directory: URL) -> CGFloat? {
        guard let text = try? String(contentsOf: directory.appendingPathComponent(fileName), encoding: .utf8),
            let width = UInt32(text.trimmingCharacters(in: .whitespacesAndNewlines)), CGFloat(width) >= Theme.audioWindowMinW
        else { return nil }
        return CGFloat(width)
    }

    /// Writes through a temporary file so a crash never leaves half a number.
    static func save(_ width: CGFloat, to directory: URL) throws {
        let temp = directory.appendingPathComponent("audio-width.tmp")
        try "\(Int(width.rounded()))".write(to: temp, atomically: false, encoding: .utf8)
        let target = directory.appendingPathComponent(fileName)
        if FileManager.default.fileExists(atPath: target.path) {
            _ = try FileManager.default.replaceItemAt(target, withItemAt: temp)
        } else {
            try FileManager.default.moveItem(at: temp, to: target)
        }
    }
}

/// The remembered audio window width as the app uses it: read from the file once, when the first audio file opens,
/// then kept in memory; a new width is written on a background queue and flushed when the app ends.
final class RememberedAudioWidth {
    private let directory: URL
    private var loaded = false
    private var value: CGFloat?
    private let writer: LatestWriter<CGFloat>

    init(directory: URL) {
        self.directory = directory
        writer = LatestWriter<CGFloat>(label: "lanterna.audio-width") { width in
            do { try AudioWidthStore.save(width, to: directory) } catch { Log.error("cannot save the audio width: \(error)") }
        }
    }

    /// The width, `nil` when none is remembered.
    func width() -> CGFloat? {
        if !loaded {
            value = AudioWidthStore.load(from: directory)
            loaded = true
        }
        return value
    }

    func save(_ width: CGFloat) {
        value = width
        loaded = true
        writer.submit(width)
    }

    /// Returns when the last width is on disk.
    func flush() { writer.flush() }
}
