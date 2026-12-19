import AppKit

/// Every colour, size, duration and font of the interface, in one place.
///
/// The values that are the same in the Windows, Linux and macOS apps are generated from
/// `shared/theme/theme.toml` by `tools/gen-theme.py` (`Generated/ThemeValues.swift`, an `extension Theme`), with
/// the names they always had; what stays here exists only on the Mac, or has another value than on Windows.
/// Sizes are points (Windows: device-independent pixels). The block at the top holds the values that only
/// exist on the Mac.
enum Theme {
    // MARK: Mac window (no Windows counterpart)

    /// Fraction of the screen's visible frame the window takes when the video size is known.
    static let initialWindowFraction: CGFloat = 0.7
    /// Largest share of the screen the empty window takes (it is 960 × 540, smaller on small screens).
    static let emptyWindowFraction: CGFloat = 0.9
    static let minimumContentSize = NSSize(width: 320, height: 180)
    /// Size of the window before any video is known.
    static let emptyContentSize = NSSize(width: 960, height: 540)
    static let background = NSColor.black
    /// Hairline stroke: one physical pixel.
    static func hairline(scale: CGFloat) -> CGFloat { 1 / max(scale, 1) }

    // MARK: Colours

    static let tooltipText = white(0.98)
    /// Shadow under the slider knob.
    static let knobShadow = black(0.28)

    // MARK: Bottom bar

    /// Radius of the dot under the subtitles icon while subtitles are on, and its distance below the centre.
    static let activeDotRadius: CGFloat = 1.6
    static let activeDotDrop: CGFloat = 13
    /// Knob radius at rest (it grows to `knobR` on hover) and how far its shadow sits below it.
    static let knobRestR: CGFloat = 3.5
    static let knobShadowDrop: CGFloat = 0.75
    /// Height of the time labels in the bar.
    static let labelH: CGFloat = 24
    /// Space between the groups of the bar (Windows uses a literal 8).
    static let barGroupGap: CGFloat = 8

    // MARK: Audio window

    /// Corner radius of the bar beside the cover (the other bars are capsules).
    static let audioBarRadius: CGFloat = 12

    // MARK: Top bar

    /// Height of the title line (Windows draws the title in a 30 pt box).
    static let topTitleH: CGFloat = 30
    /// The title's drop shadow: its alpha and how far below the text it sits.
    static let titleShadow = black(0.65)
    static let titleShadowDrop: CGFloat = 1

    // MARK: OSD, glyph, tooltip, empty state

    /// Differs from Windows and Linux (`OSD_W` is 760 there; a possible drift, see the pull request that moved the shared values).
    static let osdW: CGFloat = 520
    static let osdH: CGFloat = 44
    /// Top of the message when the title would run into it, and how far it slides while it fades in.
    static let osdTopBelowTitle: CGFloat = 54
    static let osdSlide: CGFloat = 5
    /// The turn of the spinner's arc (radians) and its line.
    static let workingArcSweep: CGFloat = 4.4
    static let workingArcWidth: CGFloat = 1.75
    static let tooltipMaxH: CGFloat = 168
    static let tooltipThumbBorder = white(0.16)
    /// The glass look: a wash from the top, and the rim, as alphas of white at `glassStops`.
    static let glassStops: [NSNumber] = [0, 0.24, 0.68, 1]
    static let glassInnerStroke = black(0.15)

    // MARK: Picture-in-Picture (the same numbers as Windows)

    static let pipBarPad: CGFloat = 6
    /// Top of the message in the compact window.
    static let pipOsdTop: CGFloat = 8

    // MARK: Settings panel


    // MARK: Window (the Mac window keeps its own minimum and initial sizes, see the top of this enum)


    // MARK: Timing (seconds)

    /// One turn of the spinner.
    static let workingTurn: TimeInterval = 1.000
    /// Ease-out cubic, the curve of every animation.
    static var easeOut: CAMediaTimingFunction { CAMediaTimingFunction(controlPoints: 0.33, 1, 0.68, 1) }

    // MARK: Fonts (the system font replaces Segoe UI)

    static let fontEmptyHint: CGFloat = 14

    /// Body text for the times: the digits have a fixed width so the label does not jitter.
    static var bodyFont: NSFont { .monospacedDigitSystemFont(ofSize: fontBody, weight: .regular) }
    static var titleFont: NSFont { .systemFont(ofSize: fontTitle, weight: .semibold) }
    static var tooltipFont: NSFont { .systemFont(ofSize: fontBody, weight: .semibold) }
    static var compassFont: NSFont { .systemFont(ofSize: 11, weight: .semibold) }
    static var osdFont: NSFont { .systemFont(ofSize: fontOsd, weight: .semibold) }
    static var emptyNameFont: NSFont { .systemFont(ofSize: fontEmptyName, weight: .light) }
    static var emptyHintFont: NSFont { .systemFont(ofSize: fontEmptyHint, weight: .regular) }

    // MARK: Icons (SF Symbols; Segoe Fluent Icons on Windows)

    static let symbolPlay = "play.fill"
    static let symbolPause = "pause.fill"
    static let symbolPrevious = "backward.end.fill"
    static let symbolNext = "forward.end.fill"
    static let symbolVolumeHigh = "speaker.wave.3.fill"
    static let symbolVolumeMid = "speaker.wave.2.fill"
    static let symbolVolumeLow = "speaker.wave.1.fill"
    static let symbolMute = "speaker.slash.fill"
    static let symbolSubtitles = "captions.bubble"
    /// The cast button: Windows draws the TV monitor glyph (U+E7F4) of Segoe Fluent Icons, a screen on a stand.
    static let symbolCast = "display"
    static let symbolFullscreen = "arrow.up.left.and.arrow.down.right"
    static let symbolWindowed = "arrow.down.right.and.arrow.up.left"
    static let symbolFolder = "folder"
    static let symbolClose = "xmark"
    static let symbolPipExit = "pip.exit"
    static let symbolChevronLeft = "chevron.left"
    static let symbolChevronRight = "chevron.right"
    /// Differs from Windows and Linux (`CHEVRON_SIZE` is 13 there): an SF Symbol, not the Segoe glyph.
    static let chevronSize: CGFloat = 12

    // MARK: Colour helpers

    private static func rgba(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat) -> NSColor {
        NSColor(srgbRed: r, green: g, blue: b, alpha: a)
    }
    private static func white(_ a: CGFloat) -> NSColor { rgba(1, 1, 1, a) }
    private static func black(_ a: CGFloat) -> NSColor { rgba(0, 0, 0, a) }
}

extension NSColor {
    /// The colour with its alpha scaled (used for disabled and animated states).
    func faded(_ k: CGFloat) -> NSColor { withAlphaComponent(alphaComponent * k) }
}
