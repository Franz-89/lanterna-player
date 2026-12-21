import AppKit
import LanternaCore

/// The words and colours of the phone's browser page, from the app's own catalog and theme (the Windows page uses the
/// same keys, in the same order).
enum PhoneRemotePage {
    /// The page's key for each word and the text it shows.
    static let words: [(name: String, key: Key)] = [
        ("title", .remoteTitle), ("connected", .remoteConnected), ("disconnected", .remoteDisconnected),
        ("failed", .remoteCommandFailed), ("idle", .remoteIdle), ("back", .remoteBack), ("forward", .remoteForward),
        ("play", .accPlay), ("pause", .accPause), ("position", .accSeek), ("volume", .accVolume), ("mute", .accMute),
        ("unmute", .accUnmute), ("previous", .accPrevious), ("next", .accNext), ("audio", .menuAudio),
        ("subtitles", .menuSubtitles), ("off", .subtitlesOff), ("speed", .menuSpeed), ("fullscreen", .accFullscreen),
        ("windowed", .accWindowed), ("intro", .skipIntro), ("recap", .skipRecap), ("credits", .skipCredits),
        ("preview", .skipPreview), ("undo", .skipUndo),
    ]

    /// The theme values the page's style sheet takes as CSS custom properties.
    static var colors: [(name: String, color: NSColor)] {
        [
            ("background", Theme.glass.withAlphaComponent(1)), ("glass", Theme.floatingGlass), ("text", Theme.text),
            ("dim", Theme.textDim), ("accent", Theme.warm), ("ink", Theme.ink), ("border", Theme.buttonBorder),
            ("button", Theme.buttonBg), ("focus", Theme.focusRing),
        ]
    }

    static func css(_ colors: [(name: String, color: NSColor)]) -> String {
        colors.map { name, color in
            let c = color.usingColorSpace(.sRGB) ?? color
            return "--\(name):rgba(\(Int((c.redComponent * 255).rounded())),\(Int((c.greenComponent * 255).rounded())),"
                + "\(Int((c.blueComponent * 255).rounded())),\(cssNumber(c.alphaComponent)));"
        }.joined()
    }

    private static func cssNumber(_ value: CGFloat) -> String {
        var text = String(format: "%.3f", Double(value))
        while text.hasSuffix("0") { text.removeLast() }
        if text.hasSuffix(".") { text.removeLast() }
        return text
    }

    static func make() -> PhonePage {
        PhonePage(
            language: Strings.language.code,
            words: words.map { PhoneWord(name: $0.name, text: Strings.text($0.key)) },
            theme: css(colors))
    }
}
