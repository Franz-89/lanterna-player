import CoreGraphics
import LanternaCore

extension CGRect {
    init(_ r: LayoutRect) { self.init(x: r.x, y: r.y, width: r.width, height: r.height) }
}

extension LayoutRect {
    init(_ r: CGRect) { self.init(x: r.minX, y: r.minY, width: r.width, height: r.height) }
}

extension BarMode {
    /// The bar that goes with what is shown. Picture-in-Picture is a state of the app and wins; otherwise the
    /// file's own `bar` decides. The compact set sits beside the cover, which only the small window has: in full
    /// screen the normal bar is used.
    static func make(bar: BarSet, pip: Bool, fullScreen: Bool) -> BarMode {
        pip ? .pip : barMode(bar: bar, framed: !fullScreen)
    }

    /// The bar has the speaker with the slider that opens beside it.
    var hasVolume: Bool { self == .timeline || self == .compact }
}

/// The controls of a bar, asked from the core once for the slider beside the speaker closed and once for it open:
/// the frames in between, while it opens, are worked out here without asking again. Coordinates are bar-local with
/// the origin at the top left (y grows downwards). The rectangles of the sliders are the tracks, not the taller
/// areas that take the pointer (`SliderGeometry`).
struct BarFrames {
    let params: BarLayoutParams
    /// All of `params.width`, or what its buttons need for a picture without a timeline.
    let width: CGFloat
    private let closed: [BarControl: CGRect]
    private let open: [BarControl: CGRect]

    init(_ params: BarLayoutParams) {
        func frames(_ layout: BarLayout) -> [BarControl: CGRect] {
            Dictionary(uniqueKeysWithValues: layout.controls.map { ($0.control, CGRect($0.frame)) })
        }
        self.params = params
        let layout = barLayout(params: params, volumeOpen: 0)
        var closed = frames(layout)
        // The middle of a bar of odd width is half a point: the button stays sharp on a 1x display.
        if params.mode == .pip { closed[.playPause]?.origin.x.round() }
        width = layout.width
        self.closed = closed
        open = params.mode.hasVolume ? frames(barLayout(params: params, volumeOpen: 1)) : closed
    }

    /// The frames with the slider `t` open, 0 to 1. It pushes the elapsed time and the start of the seek bar.
    func at(volumeOpen t: CGFloat) -> [BarControl: CGRect] {
        guard t > 0, let slider = open[.volume] else { return closed }
        let shown = slider.width * min(t, 1), missing = slider.width - shown
        var frames = open
        frames[.volume]?.size.width = shown
        if shown < Theme.barVolumeMinW { frames[.volume] = nil }
        frames[.elapsed]?.origin.x -= missing
        frames[.seek]?.origin.x -= missing
        frames[.seek]?.size.width += missing
        return frames
    }
}

/// The view of a slider: the track with room around it.
enum SliderGeometry {
    /// Room kept on each side of the track for the knob at its largest, which the view draws.
    static let edge = Theme.barKnobHoverR

    /// The view for a track: it takes the pointer over all of its area.
    static func frame(track: CGRect) -> CGRect {
        CGRect(x: track.minX - edge, y: track.midY - Theme.sliderHitH / 2, width: track.width + 2 * edge, height: Theme.sliderHitH)
    }

    /// 0...1 along a track starting at `trackX`, `trackWidth` wide, for a pointer at `x`.
    static func fraction(x: CGFloat, trackX: CGFloat, trackWidth: CGFloat) -> Double {
        guard trackWidth > 0 else { return 0 }
        return Double(min(max((x - trackX) / trackWidth, 0), 1))
    }

    /// Chapter starts as fractions of the duration (none when the duration is unknown).
    static func ticks(chapterStarts: [Double], duration: Double) -> [Double] {
        guard duration > 0 else { return [] }
        return chapterStarts.map { min(max($0 / duration, 0), 1) }
    }

    /// Horizontal extent of every segment on a track `width` wide, leaving `Theme.chapterGap` between neighbours (half
    /// of it is taken from each side of a cut). Segments squeezed to nothing are dropped.
    static func spans(_ segments: [TrackSegment], width: CGFloat) -> [(x0: CGFloat, x1: CGFloat)] {
        let gap = Theme.chapterGap / 2
        return segments.compactMap { segment in
            let x0 = width * CGFloat(segment.start) + (segment.start > 0 ? gap : 0)
            let x1 = width * CGFloat(segment.end) - (segment.end < 1 ? gap : 0)
            return x1 > x0 ? (x0, x1) : nil
        }
    }
}

/// Which speaker icon the mute button shows.
enum VolumeIcon {
    /// Silent when muted or at (almost) zero; "down" below 50 percent; "up" otherwise, like Windows.
    static func icon(volume: Double, muted: Bool) -> MaterialIcon {
        if muted || volume <= 0.5 { return .volumeOff }
        return volume < 50 ? .volumeDown : .volumeUp
    }
}
