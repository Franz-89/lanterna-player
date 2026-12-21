import CoreGraphics

/// The controls of the bottom bar, in the order they appear.
enum BarItem: CaseIterable {
    case previous, playPause, next, elapsed, seek, total, mute, volume, cast, subtitles, fullscreen
}

/// The controls of the compact bar of Picture-in-Picture, left to right.
enum PipBarItem: CaseIterable {
    case restore, playPause, close
}

/// Which bar is shown: the full one, the compact one of Picture-in-Picture, or the two-row one beside the cover
/// in the compact audio window.
enum BarMode: Equatable {
    case full, pip, audio

    var height: CGFloat {
        switch self {
        case .full: Theme.barH
        case .pip: Theme.pipBarH
        case .audio: Theme.audioBarH
        }
    }
    var margin: CGFloat {
        switch self {
        case .full: Theme.barMargin
        case .pip: Theme.pipBarMargin
        case .audio: Theme.audioPad
        }
    }
    var maxWidth: CGFloat { self == .pip ? Theme.pipBarMaxW : Theme.barMaxW }
}

/// Where the controls sit in the bottom bar. Pure geometry, shared by the view and the tests.
/// Coordinates are bar-local with the origin at the top left (y grows downwards), like the Windows bar.
enum BarLayout {
    /// Width of the bar for a window `clientWidth` wide: full width minus the margins, capped.
    static func barWidth(clientWidth: CGFloat) -> CGFloat {
        min(max(clientWidth - 2 * Theme.barMargin, 0), Theme.barMaxW)
    }

    /// Width of the compact bar for a window `clientWidth` wide.
    static func pipBarWidth(clientWidth: CGFloat) -> CGFloat {
        min(max(clientWidth - 2 * Theme.pipBarMargin, 0), Theme.pipBarMaxW)
    }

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

    /// The audio bar, two rows: the times and the seek bar on top, the buttons and the volume below. Only the
    /// controls of the audio window are listed (no subtitles, no fullscreen).
    static func audioFrames(width: CGFloat) -> [BarItem: CGRect] {
        let timeY: CGFloat = 14, controlsY: CGFloat = 46
        func button(_ x: CGFloat, _ side: CGFloat) -> CGRect { CGRect(x: x, y: controlsY - side / 2, width: side, height: side) }
        let small: CGFloat = 28, play: CGFloat = 36, pad: CGFloat = 8
        let elapsed = CGRect(x: pad, y: timeY - 10, width: 47, height: 20)
        let total = CGRect(x: width - pad - 54, y: timeY - 10, width: 54, height: 20)
        let seekX = elapsed.maxX + 8
        let volumeW = min(max(width - 148, 34), Theme.volumeW)
        let volumeX = width - pad - volumeW
        return [
            .elapsed: elapsed,
            .seek: CGRect(x: seekX, y: timeY - Theme.seekTrackH / 2, width: max(total.minX - seekX - 8, 1), height: Theme.seekTrackH),
            .total: total,
            .previous: button(pad, small),
            .playPause: button(pad + small, play),
            .next: button(pad + small + play, small),
            .mute: button(volumeX - small - 6, small),
            .volume: CGRect(x: volumeX, y: controlsY - Theme.volumeTrackH / 2, width: volumeW, height: Theme.volumeTrackH),
        ]
    }

    /// Rectangle of every control in a bar `width` wide; `cast` adds the cast button, left of the subtitles
    /// button. The least important controls go first as the bar narrows: the volume slider below `Theme.barCompactW`, then previous, next and mute below
    /// `Theme.barNarrowW`, then both times below `Theme.barTinyW`. The slider rectangles are the tracks
    /// (not the taller hit areas).
    static func frames(width: CGFloat, cast: Bool = false) -> [BarItem: CGRect] {
        let cy = Theme.barH / 2
        func box(_ x: CGFloat, _ w: CGFloat, _ h: CGFloat) -> CGRect { CGRect(x: x, y: cy - h / 2, width: w, height: h) }
        let showVolume = width >= Theme.barCompactW
        let showSkip = width >= Theme.barNarrowW
        let showTimes = width >= Theme.barTinyW
        var out: [BarItem: CGRect] = [:]
        var x = Theme.barPad
        if showSkip {
            out[.previous] = box(x, Theme.buttonSize, Theme.buttonSize)
            x += Theme.buttonSize + Theme.barGap
        }
        out[.playPause] = box(x, Theme.playSize, Theme.playSize)
        x += Theme.playSize
        if showSkip {
            x += Theme.barGap
            out[.next] = box(x, Theme.buttonSize, Theme.buttonSize)
            x += Theme.buttonSize
        }
        x += Theme.singleRowGroupGap
        if showTimes {
            out[.elapsed] = box(x, Theme.timeW, Theme.labelH)
            x += Theme.timeW + Theme.singleRowGroupGap
        }
        let seekX = x

        var rx = width - Theme.barPad - Theme.buttonSize
        out[.fullscreen] = box(rx, Theme.buttonSize, Theme.buttonSize)
        rx -= Theme.barGap + Theme.buttonSize
        out[.subtitles] = box(rx, Theme.buttonSize, Theme.buttonSize)
        // Room for it only once the bar is a button wider than the narrow layout needs; never at the cost of the
        // seek bar (the same rule as Windows).
        if cast && width >= Theme.barNarrowW + Theme.buttonSize + Theme.barGap {
            rx -= Theme.barGap + Theme.buttonSize
            out[.cast] = box(rx, Theme.buttonSize, Theme.buttonSize)
        }
        if showVolume {
            rx -= Theme.singleRowGroupGap + Theme.volumeW
            out[.volume] = CGRect(x: rx, y: cy - Theme.volumeTrackH / 2, width: Theme.volumeW, height: Theme.volumeTrackH)
        }
        if showSkip {
            rx -= Theme.singleRowGroupGap + Theme.buttonSize
            out[.mute] = box(rx, Theme.buttonSize, Theme.buttonSize)
        }
        if showTimes {
            rx -= Theme.singleRowGroupGap + Theme.totalW
            out[.total] = box(rx, Theme.totalW, Theme.labelH)
        }
        let seekW = max(rx - Theme.singleRowGroupGap - seekX, 20)
        out[.seek] = CGRect(x: seekX, y: cy - Theme.seekTrackH / 2, width: seekW, height: Theme.seekTrackH)
        return out
    }

    /// The area of a slider that reacts to the pointer: taller than the track, and 6 wider on each side
    /// so that the knob at either end can be grabbed.
    static func sliderHitFrame(track: CGRect) -> CGRect {
        CGRect(x: track.minX - Theme.knobR, y: track.midY - Theme.sliderHitH / 2,
               width: track.width + 2 * Theme.knobR, height: Theme.sliderHitH)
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

/// Which speaker symbol the mute button shows.
enum VolumeIcon {
    /// Silent when muted or at (almost) zero; then three steps at 34 and 67 percent, like Windows.
    static func symbol(volume: Double, muted: Bool) -> String {
        if muted || volume <= 0.5 { return Theme.symbolMute }
        if volume < 34 { return Theme.symbolVolumeLow }
        if volume < 67 { return Theme.symbolVolumeMid }
        return Theme.symbolVolumeHigh
    }
}
