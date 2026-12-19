import AppKit

/// Every colour, size, duration and font of the interface, in one place.
///
/// Mirrors `windows/kit/src/theme.rs` constant by constant (same order, same names in camelCase), so a change
/// made on the Windows side is ported line by line. Sizes are points (Windows: device-independent pixels).
/// The block at the top holds the values that only exist on the Mac.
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

    static let text = white(0.98)
    static let tooltipText = white(0.98)
    static let textDim = white(0.76)
    static let icon = white(0.97)
    static let iconDisabled = white(0.37)
    static let hoverBg = white(0.13)
    static let pressedBg = white(0.23)
    static let focusRing = rgba(1.0, 0.83, 0.52, 1.0)
    static let sliderRest = white(0.22)
    static let sliderBuffered = white(0.34)
    static let sliderPlayed = white(0.98)
    static let thumbPlaceholder = black(0.32)
    /// Fill of the play button's medallion (its rim is `rim`).
    static let medallion = white(0.16)
    /// Shadow under the slider knob.
    static let knobShadow = black(0.28)
    /// Smoke tint of the glass: sets a contrast floor even over white video.
    static let glass = rgba(0.047, 0.055, 0.079, 0.68)
    /// The glass of the surfaces that float over the video alone (message, tooltip).
    static let floatingGlass = rgba(0.047, 0.055, 0.079, 0.78)
    /// Warning icon: an amber triangle with a dark mark. At least 3:1 against the glass even over a white video.
    static let noticeWarning = rgba(1.0, 0.78, 0.16, 1.0)
    /// Error icon: a red disc with a white mark.
    static let noticeError = rgba(1.0, 0.32, 0.30, 1.0)
    static let noticeErrorMark = rgba(1, 1, 1, 1)
    /// The warm lantern light of the empty state and accents.
    static let warm = rgba(1.0, 0.76, 0.39, 1.0)
    static let honey = rgba(0.98, 0.59, 0.19, 1.0)
    static let cream = rgba(1.0, 0.92, 0.74, 1.0)
    /// Dark text on the amber button.
    static let ink = rgba(0.16, 0.09, 0.035, 1.0)
    /// Top-to-bottom stops of the bright rim of amber shapes.
    static let rim = [white(0.61), white(0.26), white(0.11), white(0.30)]
    static let warmGlow = rgba(1.0, 0.53, 0.12, 0.24)
    static let buttonBg = white(0.085)
    static let buttonBorder = white(0.16)

    // MARK: Bottom bar

    static let barMaxW: CGFloat = 960
    static let barH: CGFloat = 60
    static let barMargin: CGFloat = 16
    static let barPad: CGFloat = 12
    static let barGap: CGFloat = 4
    /// Below this bar width the volume slider is dropped to make room.
    static let barCompactW: CGFloat = 640
    /// Below this width previous, next and mute are dropped too.
    static let barNarrowW: CGFloat = 432
    /// Below this width the elapsed and total times are dropped as well.
    static let barTinyW: CGFloat = 308
    /// The bar never gets narrower than this: play, a short seek track, subtitles and full screen.
    static let barMinW: CGFloat = 176
    static let buttonSize: CGFloat = 36
    static let playSize: CGFloat = 40
    static let timeW: CGFloat = 54
    static let totalW: CGFloat = 62
    static let volumeW: CGFloat = 84
    static let sliderHitH: CGFloat = 28
    static let seekTrackH: CGFloat = 4
    static let seekTrackHoverH: CGFloat = 6
    static let volumeTrackH: CGFloat = 4
    static let knobR: CGFloat = 6
    static let chapterGap: CGFloat = 2
    /// How far the bar travels while it fades in and out.
    static let barSlide: CGFloat = 11
    static let iconSize: CGFloat = 16
    static let playIconSize: CGFloat = 20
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

    /// The compact audio window's layout area (below the title bar) and its narrowest width.
    static let audioClientW: CGFloat = 440
    static let audioClientH: CGFloat = 160
    static let audioMinW: CGFloat = 360
    static let audioPad: CGFloat = 16
    static let audioBarH: CGFloat = 66
    /// Corner radius of the bar beside the cover (the other bars are capsules).
    static let audioBarRadius: CGFloat = 12
    static let audioCoverRadius: CGFloat = 10
    /// Side of the large cover in fullscreen, as a share of the shorter side of the window.
    static let audioCoverFraction: CGFloat = 0.40

    // MARK: Top bar

    static let topH: CGFloat = 96
    static let topPadX: CGFloat = 24
    static let topTitleY: CGFloat = 13
    /// Height of the title line (Windows draws the title in a 30 pt box).
    static let topTitleH: CGFloat = 30
    /// Black stops of the gradient from the top edge, at `glassStops`.
    static let topShade: [CGFloat] = [0.77, 0.64, 0.30, 0]
    /// The title's drop shadow: its alpha and how far below the text it sits.
    static let titleShadow = black(0.65)
    static let titleShadowDrop: CGFloat = 1

    // MARK: OSD, glyph, tooltip, empty state

    static let osdW: CGFloat = 520
    static let osdH: CGFloat = 44
    /// Top of the message when the title would run into it, and how far it slides while it fades in.
    static let osdTopBelowTitle: CGFloat = 54
    static let osdSlide: CGFloat = 5
    static let osdTop: CGFloat = 20
    static let osdPillH: CGFloat = 44
    static let osdPadX: CGFloat = 20
    /// The severity icon of a notice (about 1.2 times the cap height of the message font) and the gap before the text.
    static let osdIcon: CGFloat = 14
    static let osdIconGap: CGFloat = 10
    /// The "Translating subtitles…" indicator: a capsule with a spinner, over the subtitle area (the sizes of
    /// `windows/kit/src/theme.rs`).
    static let workingH: CGFloat = 34
    static let workingPadX: CGFloat = 12
    static let workingSpinner: CGFloat = 16
    static let workingSpinnerGap: CGFloat = 8
    /// Room between the capsule and the lowest subtitle line.
    static let workingSubtitleClearance: CGFloat = 26
    static let workingMinW: CGFloat = 200
    /// The turn of the spinner's arc (radians) and its line.
    static let workingArcSweep: CGFloat = 4.4
    static let workingArcWidth: CGFloat = 1.75
    static let glyphSurface: CGFloat = 128
    static let glyphDiameter: CGFloat = 80
    static let glyphIconSize: CGFloat = 30
    static let tooltipMaxW: CGFloat = 232
    static let tooltipMaxH: CGFloat = 168
    static let tooltipThumbW: CGFloat = 208
    static let tooltipThumbMaxH: CGFloat = 118
    static let tooltipPad: CGFloat = 7
    static let tooltipGap: CGFloat = 14
    static let tooltipRadius: CGFloat = 18
    static let tooltipCaptionH: CGFloat = 32
    static let tooltipThumbBorder = white(0.16)
    /// The glass shadow: how far it reaches around the shape and how far it is shifted down.
    static let glassShadowReach: CGFloat = 16
    static let glassShadowDrop: CGFloat = 4
    /// The glass look: a wash from the top, and the rim, as alphas of white at `glassStops`.
    static let glassStops: [NSNumber] = [0, 0.24, 0.68, 1]
    static let glassWash: [CGFloat] = [0.16, 0.045, 0, 0.055]
    static let glassRim: [CGFloat] = [0.61, 0.26, 0.11, 0.30]
    static let glassInnerStroke = black(0.15)
    static let lanternSize: CGFloat = 224
    static let lanternTop: CGFloat = 49
    static let lanternBase: CGFloat = 130
    static let emptyW: CGFloat = 448
    static let emptyH: CGFloat = 320
    static let emptyButtonW: CGFloat = 154
    static let emptyButtonH: CGFloat = 44

    // MARK: Picture-in-Picture (the same numbers as Windows)

    static let pipW: CGFloat = 400
    static let pipMinW: CGFloat = 240
    static let pipMargin: CGFloat = 16
    /// The compact bar (restore, play/pause, close): height, gap to the bottom, widest, and the padding
    /// before the outer buttons.
    static let pipBarH: CGFloat = 48
    static let pipBarMargin: CGFloat = 8
    static let pipBarMaxW: CGFloat = 240
    static let pipBarPad: CGFloat = 6
    /// Top of the message in the compact window.
    static let pipOsdTop: CGFloat = 8
    /// Width of the resize zone along the edges of the borderless window.
    static let pipEdge: CGFloat = 8
    static let pipCorner: CGFloat = 16

    // MARK: Settings panel

    static let settingsW: CGFloat = 360
    static let settingsBg = rgba(0.045, 0.052, 0.073, 0.91)
    static let settingsInset: CGFloat = 12
    static let settingsRadius: CGFloat = 24
    static let controlRadius: CGFloat = 15
    static let settingsPad: CGFloat = 24
    static let settingsHeaderH: CGFloat = 76
    static let settingsRowH: CGFloat = 78
    static let settingsSwitchRowH: CGFloat = 64
    static let settingsControlH: CGFloat = 40
    static let settingsSlide: CGFloat = 30
    static let settingsFade: TimeInterval = 0.260
    static let selectedBg = white(0.22)
    static let switchW: CGFloat = 46
    static let switchH: CGFloat = 26

    // MARK: Window (the Mac window keeps its own minimum and initial sizes, see the top of this enum)

    static let minClientW = 480
    static let minClientH = 270
    static let defaultClientW = 1280
    static let defaultClientH = 720
    /// Share of the work area a freshly opened video may take.
    static let fitFraction: CGFloat = 0.70

    // MARK: Timing (seconds)

    static let hideAfter: TimeInterval = 2.000
    static let fadeIn: TimeInterval = 0.220
    static let fadeOut: TimeInterval = 0.240
    static let hoverAnim: TimeInterval = 0.120
    static let osdFadeIn: TimeInterval = 0.150
    static let osdHold: TimeInterval = 1.000
    /// Plain notices that still have to be read (casting ended, accept on the TV).
    static let osdHoldLong: TimeInterval = 4.000
    /// Warnings and errors: whole sentences that have to be read (slow Mac, a failed open).
    static let osdHoldNotice: TimeInterval = 8.000
    static let osdFadeOut: TimeInterval = 0.250
    /// The indicator fades in and out, and stays at least this long once shown (so it never flickers).
    static let workingFade: TimeInterval = 0.120
    static let workingMinShow: TimeInterval = 0.400
    /// One turn of the spinner.
    static let workingTurn: TimeInterval = 1.000
    static let glyphAnim: TimeInterval = 0.260
    static let thumbDebounce: TimeInterval = 0.080
    /// How long a scrubbed position is shown while the player catches up.
    static let seekSettle: TimeInterval = 1.200
    /// Ease-out cubic, the curve of every animation.
    static var easeOut: CAMediaTimingFunction { CAMediaTimingFunction(controlPoints: 0.33, 1, 0.68, 1) }

    // MARK: Fonts (the system font replaces Segoe UI)

    static let fontBody: CGFloat = 13
    static let fontSmall: CGFloat = 12
    static let fontTitle: CGFloat = 16
    static let fontOsd: CGFloat = 16
    static let fontEmptyName: CGFloat = 36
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
