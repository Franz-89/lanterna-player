import CoreGraphics
import LanternaCore

/// The controls of the bottom bar, in the order they appear.
enum BarItem: CaseIterable {
    case previous, playPause, next, mute, volume, elapsed, seek, total, subtitles, settings, pip, cast, fullscreen
    /// The controls only the picture bar has.
    case zoom, rotate, slideshow, info, motion
    /// The controls only the bar of a 3D model has (`model_mode/BarLayout+Model.swift`).
    case resetView, turntable, wireframe
}

/// The controls of the compact bar of Picture-in-Picture, left to right.
enum PipBarItem: CaseIterable {
    case restore, playPause, close
}

/// Which bar is shown: the full one, the compact one of Picture-in-Picture, the single-row one beside the
/// cover in the compact window, the one of a picture, or the one of a 3D model.
enum BarMode: Equatable {
    case full, pip, compact
    /// The bar of a picture: full height, with the controls of image mode.
    case picture
    /// The bar of a 3D model: full height, as wide as its controls.
    case model

    /// The bar that goes with what is shown. Picture-in-Picture is a state of the app and wins; otherwise the
    /// file's own `bar` decides. The compact set sits beside the cover, which only the small window has: in full
    /// screen the normal bar is used.
    static func make(bar: BarSet, pip: Bool, fullScreen: Bool) -> BarMode {
        if pip { return .pip }
        switch barSetShown(bar: bar, framed: !fullScreen) {
        case .timeline: return .full
        case .compact: return .compact
        case .picture: return .picture
        case .model: return .model
        }
    }

    var height: CGFloat {
        switch self {
        case .full, .picture, .model: Theme.barH
        case .pip: Theme.pipBarH
        case .compact: Theme.audioBarH
        }
    }
    var margin: CGFloat {
        switch self {
        case .full, .picture, .model: Theme.barMargin
        case .pip: Theme.pipBarMargin
        case .compact: Theme.audioPad
        }
    }
    var maxWidth: CGFloat { self == .pip ? Theme.pipBarMaxW : Theme.barMaxW }
}

/// Inputs of the single-row bar layout (`LayoutParams` in `windows/src/controls/bottom_bar.rs`).
struct BarLayoutParams {
    var width: CGFloat
    var mode = BarMode.full
    /// The Picture-in-Picture button takes part (not in the compact bar).
    var pipAllowed = true
    /// The cast button takes part.
    var cast = false
    /// How open the inline volume slider is, 0 (collapsed) to 1.
    var volumeExpandT: CGFloat = 0
    var elapsedW: CGFloat = 48
    /// Picture bar: the file can be paused (an animation), and it has a timeline to show.
    var playPause = false
    var timeline = false
    /// Picture bar: the picture has a clip, so the motion button takes part.
    var motion = false
    var totalW: CGFloat = 56
}

/// Where the controls sit in the bottom bar. Pure geometry, shared by the view and the tests.
/// Coordinates are bar-local with the origin at the top left (y grows downwards), like the Windows bar.
enum BarLayout {
    /// Width of the bar for a window `clientWidth` wide: full width minus the margins, capped.
    static func barWidth(clientWidth: CGFloat, mode: BarMode = .full) -> CGFloat {
        min(max(clientWidth - 2 * mode.margin, 0), mode.maxWidth)
    }

    /// Width of the compact bar for a window `clientWidth` wide.
    static func pipBarWidth(clientWidth: CGFloat) -> CGFloat { barWidth(clientWidth: clientWidth, mode: .pip) }

    /// The compact bar: restore on the left, play/pause in the middle, close on the right.
    static func pipFrames(width: CGFloat) -> [PipBarItem: CGRect] {
        let cy = Theme.pipBarH / 2
        func box(_ x: CGFloat, _ size: CGFloat) -> CGRect { CGRect(x: x, y: cy - size / 2, width: size, height: size) }
        return [
            .restore: box(Theme.pipBarPad, Theme.buttonSize),
            .playPause: box(((width - Theme.playSize) / 2).rounded(), Theme.playSize),
            .close: box(width - Theme.pipBarPad - Theme.buttonSize, Theme.buttonSize),
        ]
    }

    /// Like `frames(_:)` with the default time widths and a collapsed volume slider.
    static func frames(width: CGFloat, mode: BarMode = .full, cast: Bool = false) -> [BarItem: CGRect] {
        frames(BarLayoutParams(width: width, mode: mode, cast: cast))
    }

    /// Rectangle of every control shown in a bar `p.width` wide, in one row. The widest volume slider is reserved
    /// before the optional controls are fitted, so opening it never moves or drops anything. The optional
    /// controls go greedily as the bar narrows: Picture-in-Picture, cast, the total time, previous and next
    /// together, the elapsed time. The slider rectangles are the tracks (not the taller hit areas).
    static func frames(_ p: BarLayoutParams) -> [BarItem: CGRect] {
        if p.mode == .picture { return imageLayout(p).frames }
        if p.mode == .model { return modelLayout(p).frames }
        let cy = p.mode.height / 2
        let compact = p.mode == .compact
        let pad = compact ? Theme.audioBarPad : Theme.barPad
        let btn = compact ? Theme.audioButtonSize : Theme.buttonSize
        let play = compact ? Theme.audioPlaySize : Theme.playSize
        let btnGap = Theme.barButtonGap
        let groupGap = compact ? Theme.audioGroupGap : Theme.barGroupGap
        let volMax = compact ? Theme.audioVolumeW : Theme.barVolumeW
        let volGap = Theme.barVolumeGap
        let seekGap = pad + Theme.barKnobHoverR
        let showVideoRight = !compact
        let elapsedW = max(p.elapsedW, 36)
        let totalW = max(p.totalW, 40)

        var showPip = showVideoRight && p.pipAllowed
        var showCast = p.cast
        var showTotal = true
        var showSkip = true
        var showElapsed = true

        func rightWidth(pip: Bool, cast: Bool) -> CGFloat {
            if showVideoRight {
                let count = CGFloat(3 + (pip ? 1 : 0) + (cast ? 1 : 0))
                return count * btn + (count - 1) * btnGap
            }
            return cast ? btn : 0
        }
        func required(skip: Bool, elapsed: Bool, total: Bool, pip: Bool, cast: Bool, volumeW: CGFloat) -> CGFloat {
            let transport = skip ? btn + btnGap + play + btnGap + btn : play
            let left = transport + groupGap + btn + (volumeW > 0 ? volGap + volumeW : 0) + (elapsed ? groupGap + elapsedW : 0)
            let rw = rightWidth(pip: pip, cast: cast)
            let afterSeek: CGFloat
            if total {
                afterSeek = seekGap + totalW + (rw > 0 ? groupGap + rw : 0) + pad
            } else if rw > 0 {
                afterSeek = seekGap + rw + pad
            } else {
                afterSeek = seekGap
            }
            return pad + left + seekGap + Theme.seekMinW + afterSeek
        }
        func fits() -> Bool {
            required(skip: showSkip, elapsed: showElapsed, total: showTotal, pip: showPip, cast: showCast, volumeW: volMax)
                <= p.width + 0.01
        }
        if showPip && !fits() { showPip = false }
        if showCast && !fits() { showCast = false }
        if !fits() { showTotal = false }
        if !fits() { showSkip = false }
        if !fits() { showElapsed = false }

        let volTarget = volMax * min(max(p.volumeExpandT, 0), 1)
        var volW: CGFloat = 0
        if volTarget > 0 {
            let used = required(skip: showSkip, elapsed: showElapsed, total: showTotal, pip: showPip, cast: showCast, volumeW: 0)
            volW = min(volTarget, max(p.width - used - volGap, 0))
        }

        func box(_ x: CGFloat, _ side: CGFloat) -> CGRect { CGRect(x: x, y: cy - side / 2, width: side, height: side) }
        var out: [BarItem: CGRect] = [:]
        var x = pad
        if showSkip {
            out[.previous] = box(x, btn)
            x += btn + btnGap
        }
        out[.playPause] = box(x, play)
        x += play
        if showSkip {
            x += btnGap
            out[.next] = box(x, btn)
            x += btn
        }
        x += groupGap
        out[.mute] = box(x, btn)
        x += btn
        if volW >= 8 {
            out[.volume] = CGRect(x: x + volGap, y: cy - Theme.volumeTrackH / 2, width: volW, height: Theme.volumeTrackH)
        }
        if volW > 0 { x += volGap + volW }
        if showElapsed {
            x += groupGap
            out[.elapsed] = CGRect(x: x, y: cy - Theme.timeBoxH / 2, width: elapsedW, height: Theme.timeBoxH)
            x += elapsedW
        }
        let seekX = x + seekGap

        let rw = rightWidth(pip: showPip, cast: showCast)
        var rx = p.width - pad
        if rw > 0 {
            var start = rx - rw
            if showVideoRight {
                out[.subtitles] = box(start, btn)
                start += btn + btnGap
                out[.settings] = box(start, btn)
                start += btn + btnGap
                if showPip {
                    out[.pip] = box(start, btn)
                    start += btn + btnGap
                }
                if showCast {
                    out[.cast] = box(start, btn)
                    start += btn + btnGap
                }
                out[.fullscreen] = box(start, btn)
            } else if showCast {
                out[.cast] = box(start, btn)
            }
            rx -= rw + (showTotal ? groupGap : seekGap)
        }
        if showTotal {
            rx -= totalW
            out[.total] = CGRect(x: rx, y: cy - Theme.timeBoxH / 2, width: totalW, height: Theme.timeBoxH)
            rx -= seekGap
        } else if rw == 0 {
            rx -= Theme.barKnobHoverR
        }
        out[.seek] = CGRect(x: seekX, y: cy - Theme.seekTrackH / 2, width: max(rx - seekX, 0), height: Theme.seekTrackH)
        return out
    }

    /// The area of a slider that reacts to the pointer: taller than the track, and `sliderEdge` wider on each
    /// side so that the knob at either end can be grabbed.
    static func sliderHitFrame(track: CGRect) -> CGRect {
        CGRect(x: track.minX - sliderEdge, y: track.midY - Theme.sliderHitH / 2,
               width: track.width + 2 * sliderEdge, height: Theme.sliderHitH)
    }

    /// Room kept on each side of a slider track for the knob at its largest.
    static let sliderEdge = Theme.barKnobHoverR
}

/// The local volume slider: 0...100 % in a first segment, 100...130 % in an amber boost segment after a
/// chapter-sized gap, so 100 % has its own place on the track (`VolumeTrack` in
/// `windows/src/controls/bottom_bar.rs`). Positions are fractions of the track.
struct VolumeTrack {
    /// The slider's 100 % mark in its logical range 0...`maxVolume`.
    static let normalVolume = volumeLimit(casting: true)
    static let maxVolume = volumeLimit(casting: false)
    static let normalFraction = normalVolume / maxVolume
    /// Pointer snap radius around 100 %, in percentage points, while dragging.
    static let snap = 3.0

    let normalEnd: Double
    let boostStart: Double

    /// `width` is the track width: the gap keeps its size while the inline slider opens.
    init(width: CGFloat) {
        let w = max(Double(width), Double(Theme.chapterGap))
        let gap = min(Double(Theme.chapterGap) / w, 0.25)
        normalEnd = (1 - gap) * Self.normalFraction
        boostStart = normalEnd + gap
    }

    /// Where the knob sits for `value`, a fraction of 0...`maxVolume`.
    func knob(value: Double) -> Double {
        let n = Self.normalFraction
        if value < n { return normalEnd * value / n }
        if value > n { return boostStart + (1 - boostStart) * (value - n) / (1 - n) }
        return (normalEnd + boostStart) / 2
    }

    /// The volume (percent) for a pointer at `fraction` of the track; a drag within 3 points of 100 snaps to it.
    func volume(fraction: Double, dragging: Bool) -> Double {
        let v: Double
        if fraction < normalEnd {
            v = Self.normalVolume * fraction / normalEnd
        } else if fraction > boostStart {
            v = Self.normalVolume + (Self.maxVolume - Self.normalVolume) * (fraction - boostStart) / (1 - boostStart)
        } else {
            v = Self.normalVolume
        }
        if dragging && abs(v - Self.normalVolume) <= Self.snap { return Self.normalVolume }
        return v.rounded()
    }

    /// The dark notch drawn across the knob while it overlaps the 100 % gap, so the boost boundary stays visible.
    func splitNotch(track: CGRect, playedX: CGFloat, cy: CGFloat, knobR: CGFloat) -> CGRect? {
        let x0 = track.minX + track.width * CGFloat(normalEnd)
        let x1 = track.minX + track.width * CGFloat(boostStart)
        guard x1 > x0, playedX + knobR > x0, playedX - knobR < x1 else { return nil }
        return CGRect(x: x0, y: cy - knobR, width: x1 - x0, height: knobR * 2)
    }
}

/// Mapping between a position in the media and an x along a slider track.
enum SliderMath {
    /// 0...1 along a track starting at `trackX`, `trackWidth` wide, for a pointer at `x`.
    static func fraction(x: CGFloat, trackX: CGFloat, trackWidth: CGFloat) -> Double {
        guard trackWidth > 0 else { return 0 }
        return Double(min(max((x - trackX) / trackWidth, 0), 1))
    }

    /// Seconds for a pointer at `x` on a seek track.
    static func position(x: CGFloat, trackX: CGFloat, trackWidth: CGFloat, duration: Double) -> Double {
        fraction(x: x, trackX: trackX, trackWidth: trackWidth) * max(duration, 0)
    }

    /// Chapter starts as fractions of the duration (0 when the duration is unknown).
    static func tickFractions(chapterStarts: [Double], duration: Double) -> [Double] {
        guard duration > 0 else { return [] }
        return chapterStarts.map { min(max($0 / duration, 0), 1) }
    }

    /// Segments of a track split at chapter ticks, as `(start, end)` fractions. Ticks outside (0, 1)
    /// and duplicates are ignored.
    static func segments(ticks: [Double]) -> [(start: Double, end: Double)] {
        var cuts = ticks.filter { $0 > 0.001 && $0 < 0.999 }.sorted()
        var unique: [Double] = []
        for c in cuts where unique.last.map({ abs(c - $0) >= 0.001 }) ?? true { unique.append(c) }
        cuts = unique
        var out: [(Double, Double)] = []
        var start = 0.0
        for c in cuts {
            out.append((start, c))
            start = c
        }
        out.append((start, 1))
        return out
    }

    /// Horizontal extent of every segment on a track `width` wide, leaving `Theme.chapterGap` between
    /// neighbours (half of it is taken from each side of a cut). Segments squeezed to nothing are dropped.
    static func segmentSpans(ticks: [Double], width: CGFloat) -> [(x0: CGFloat, x1: CGFloat)] {
        let gap = Theme.chapterGap / 2
        return segments(ticks: ticks).compactMap { a, b in
            let x0 = width * CGFloat(a) + (a > 0 ? gap : 0)
            let x1 = width * CGFloat(b) - (b < 1 ? gap : 0)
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

extension BarLayout {
    /// The bar of a picture: previous, next and play/pause (an animation) on the left; with a timeline the elapsed
    /// time, the seek bar and the total time; zoom, rotate, the motion of a photo (when it has one), slideshow,
    /// information, settings and fullscreen on the right. Without a timeline the bar is only as wide as its controls
    /// (the caller centres it). The controls go as the bar narrows: total time, elapsed time, information, motion,
    /// rotate, zoom, previous and next together.
    static func imageLayout(_ p: BarLayoutParams) -> (width: CGFloat, frames: [BarItem: CGRect]) {
        let cy = p.mode.height / 2
        let pad = Theme.barPad, btn = Theme.buttonSize, play = Theme.playSize
        let btnGap = Theme.barButtonGap, groupGap = Theme.barGroupGap
        let seekGap = pad + Theme.barKnobHoverR
        let elapsedW = max(p.elapsedW, 36), totalW = max(p.totalW, 40)

        var showTotal = p.timeline, showElapsed = p.timeline
        var showRotate = true, showZoom = true, showSkip = true, showInfo = true, showMotion = p.motion

        func leftWidth(skip: Bool) -> CGFloat {
            var w: CGFloat = 0
            var count = 0
            if skip {
                w += btn + btnGap + btn
                count += 2
            }
            if p.playPause {
                if count > 0 { w += btnGap }
                w += play
            }
            return w
        }
        func rightWidth(zoom: Bool, rotate: Bool, info: Bool, motion: Bool) -> CGFloat {
            let count = CGFloat(3 + (zoom ? 1 : 0) + (rotate ? 1 : 0) + (info ? 1 : 0) + (motion ? 1 : 0))
            return count * btn + (count - 1) * btnGap
        }
        func required(skip: Bool, elapsed: Bool, total: Bool, zoom: Bool, rotate: Bool, info: Bool, motion: Bool) -> CGFloat {
            let lw = leftWidth(skip: skip), rw = rightWidth(zoom: zoom, rotate: rotate, info: info, motion: motion)
            if p.timeline {
                let beforeSeek = lw + (elapsed ? (lw > 0 ? groupGap : 0) + elapsedW : 0)
                let afterSeek = total ? seekGap + totalW + groupGap + rw + pad : seekGap + rw + pad
                return pad + beforeSeek + (beforeSeek > 0 ? seekGap : Theme.barKnobHoverR) + Theme.seekMinW + afterSeek
            }
            return pad + lw + (lw > 0 ? groupGap : 0) + rw + pad
        }
        func requiredNow() -> CGFloat {
            required(skip: showSkip, elapsed: showElapsed, total: showTotal, zoom: showZoom, rotate: showRotate, info: showInfo,
                     motion: showMotion)
        }
        func fits() -> Bool { requiredNow() <= p.width + 0.01 }
        if showTotal && !fits() { showTotal = false }
        if showElapsed && !fits() { showElapsed = false }
        if showInfo && !fits() { showInfo = false }
        if showMotion && !fits() { showMotion = false }
        if showRotate && !fits() { showRotate = false }
        if showZoom && !fits() { showZoom = false }
        if showSkip && !fits() { showSkip = false }

        let barW = p.timeline ? p.width : min(requiredNow(), p.width)

        func box(_ x: CGFloat, _ side: CGFloat) -> CGRect { CGRect(x: x, y: cy - side / 2, width: side, height: side) }
        // The controls on the right, left to right, from `start`.
        func rightControls(from start: CGFloat) -> [(BarItem, CGRect)] {
            let items: [(shown: Bool, item: BarItem)] = [
                (showZoom, .zoom), (showRotate, .rotate), (showMotion, .motion), (true, .slideshow), (showInfo, .info), (true, .settings), (true, .fullscreen),
            ]
            var at = start
            var placed: [(BarItem, CGRect)] = []
            for entry in items where entry.shown {
                placed.append((entry.item, box(at, btn)))
                at += btn + btnGap
            }
            return placed
        }
        var out: [BarItem: CGRect] = [:]
        var x = pad
        var leftAny = false
        if showSkip {
            out[.previous] = box(x, btn)
            x += btn + btnGap
            out[.next] = box(x, btn)
            x += btn
            leftAny = true
        }
        if p.playPause {
            if leftAny { x += btnGap }
            out[.playPause] = box(x, play)
            x += play
            leftAny = true
        }

        if p.timeline {
            if showElapsed {
                if leftAny { x += groupGap }
                out[.elapsed] = CGRect(x: x, y: cy - Theme.timeBoxH / 2, width: elapsedW, height: Theme.timeBoxH)
                x += elapsedW
                leftAny = true
            }
            let seekX = x + (leftAny ? seekGap : Theme.barKnobHoverR)
            let rw = rightWidth(zoom: showZoom, rotate: showRotate, info: showInfo, motion: showMotion)
            var rx = barW - pad
            for (item, frame) in rightControls(from: rx - rw) { out[item] = frame }
            rx -= rw + (showTotal ? groupGap : seekGap)
            if showTotal {
                rx -= totalW
                out[.total] = CGRect(x: rx, y: cy - Theme.timeBoxH / 2, width: totalW, height: Theme.timeBoxH)
                rx -= seekGap
            }
            out[.seek] = CGRect(x: seekX, y: cy - Theme.seekTrackH / 2, width: max(rx - seekX, 0), height: Theme.seekTrackH)
        } else {
            if leftAny { x += groupGap }
            for (item, frame) in rightControls(from: x) { out[item] = frame }
        }
        return (barW, out)
    }
}
