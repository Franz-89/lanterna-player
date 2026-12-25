import AppKit
import LanternaCore

/// The geometry of the audio window in points, shared by the view, the window and the tests. Where everything
/// sits and where the window goes are the core's rules (`common/audio_window.rs`); here they become AppKit values.
enum AudioGeometry {
    /// The elements of the audio view: the block that holds them and, inside it, the cover and the text lines.
    struct Layout: Equatable {
        var bounds: CGRect
        var cover: CGRect
        var title: CGRect
        var details: CGRect?
        /// Fullscreen: the text is centred under the cover.
        var centered: Bool
    }

    /// Cover, title and details for the layout area `client` (the window's content below the title bar), with the
    /// origin at its top left. Compact: the cover on the left, the text on the right. Fullscreen (`compact`
    /// false): a large cover in the middle with the text below it, above the bar.
    static func layout(client: CGSize, compact: Bool, hasDetails: Bool) -> Layout {
        let layout = audioWindowLayout(
            width: Double(client.width), height: Double(client.height), compact: compact, details: hasDetails)
        return Layout(
            bounds: CGRect(layout.bounds), cover: CGRect(layout.cover), title: CGRect(layout.title),
            details: layout.details.map { CGRect($0) }, centered: layout.centered)
    }

    // MARK: The window

    /// The layout-area width to give the window: the remembered one (660 when there is none), kept between the
    /// minimum and the width of the screen.
    static func width(requested: CGFloat?, screenWidth: CGFloat) -> CGFloat {
        CGFloat(
            fitAudioWindowWidth(
                remembered: requested.map { UInt32(max($0, 0).rounded()) },
                defaultWidth: UInt32(Theme.audioWindowDefaultW), min: UInt32(Theme.audioWindowMinW),
                max: UInt32(max(screenWidth, 0).rounded(.down))))
    }

    /// The window frame for the compact size: the top left corner stays where it is, and the window is pushed
    /// back inside `area` (the screen's visible frame) if it would stick out. `titleBar` is the height the
    /// title bar takes above the layout area; `panel` the wanted height of the open panel, `nil` when closed.
    static func frame(current: NSRect, titleBar: CGFloat, requestedWidth: CGFloat?, area: NSRect, panel: CGFloat? = nil) -> NSRect {
        let fitted = panel.map { fittedPanel($0, titleBar: titleBar, area: area) }
        let placed = placeAudioWindow(
            current: GeoFrame(current), width: Double(width(requested: requestedWidth, screenWidth: area.width)),
            height: Double(height(titleBar: titleBar, panel: fitted)), area: GeoFrame(area))
        return NSRect(x: placed.x, y: placed.y, width: placed.width, height: placed.height)
    }

    /// The height of the compact window, `titleBar` included.
    static func height(titleBar: CGFloat, panel: CGFloat? = nil) -> CGFloat {
        CGFloat(audioContentHeight(panel: panel.map { UInt32(max($0, 0).rounded()) })) + titleBar
    }

    /// The tallest panel a window on the screen area `area` has room for.
    static func panelRoom(titleBar: CGFloat, area: NSRect) -> CGFloat {
        CGFloat(audioPanelShare(height: UInt32(max(area.height - titleBar, 0).rounded(.down))))
    }

    /// The height the panel is given there: the wanted one, within the room there is.
    static func fittedPanel(_ wanted: CGFloat, titleBar: CGFloat, area: NSRect) -> CGFloat {
        CGFloat(
            fitAudioPanelHeight(
                remembered: UInt32(max(wanted, 0).rounded()), defaultHeight: UInt32(Theme.audioPanelDefaultH),
                min: UInt32(Theme.audioPanelMinH), max: UInt32(panelRoom(titleBar: titleBar, area: area))))
    }

    /// The smallest and the largest window height: closed, only the player's; open, the lower edge can be dragged.
    static func heightLimits(titleBar: CGFloat, area: NSRect, panelOpen: Bool) -> (min: CGFloat, max: CGFloat) {
        guard panelOpen else {
            let closed = height(titleBar: titleBar)
            return (closed, closed)
        }
        let room = panelRoom(titleBar: titleBar, area: area)
        return (
            height(titleBar: titleBar, panel: min(Theme.audioPanelMinH, room)),
            height(titleBar: titleBar, panel: room))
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
    /// The stored width, raised to the minimum when smaller; `nil` when missing or not a number.
    static func load(from directory: URL) -> CGFloat? {
        loadAudioWindowWidth(dir: directory.path, min: UInt32(Theme.audioWindowMinW)).map { CGFloat($0) }
    }

    /// Written in one step by the core, so a crash never leaves half a number.
    static func save(_ width: CGFloat, to directory: URL) throws {
        try saveAudioWindowWidth(dir: directory.path, width: UInt32(max(width, 0).rounded()))
    }
}

/// The height of the transcript panel, kept between launches in a file of its own next to the settings
/// (`audio-panel-height`, in points): read once, when the panel first opens, then kept in memory; a new height is
/// written on a background queue and flushed when the app ends.
final class RememberedPanelHeight {
    private let directory: URL
    private var loaded = false
    private var value: CGFloat?
    private let writer: LatestWriter<CGFloat>

    init(directory: URL) {
        self.directory = directory
        writer = LatestWriter<CGFloat>(label: "lanterna.audio-panel-height") { height in
            do { try saveAudioPanelHeight(dir: directory.path, height: UInt32(max(height, 0).rounded())) } catch {
                Log.error("cannot save the panel height: \(error)")
            }
        }
    }

    /// The height, `nil` when none is remembered.
    func height() -> CGFloat? {
        if !loaded {
            value = loadAudioPanelHeight(dir: directory.path, min: UInt32(Theme.audioPanelMinH)).map { CGFloat($0) }
            loaded = true
        }
        return value
    }

    func save(_ height: CGFloat) {
        value = height
        loaded = true
        writer.submit(height)
    }

    /// Returns when the last height is on disk.
    func flush() { writer.flush() }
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
