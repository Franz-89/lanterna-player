import CoreGraphics

/// How the video layer shows colours: the ordinary 8-bit SDR output, or HDR on an EDR screen
/// (extended dynamic range: the screen shows brighter than SDR white, up to `peakNits`).
enum ColourOutput: Equatable {
    case sdr
    case edr(peakNits: Int)

    var isEDR: Bool { self != .sdr }
}

/// The pure decisions behind the HDR output (tested): when to use EDR and which mpv options go with it.
enum HDRPolicy {
    /// Brightness of SDR white on an EDR screen: macOS maps 100 nits of a PQ picture to 1.0.
    static let sdrWhiteNits = 100.0

    /// Whether mpv's `video-out-params/gamma` names an HDR transfer curve (PQ for HDR10 and Dolby Vision
    /// profiles mpv can play, HLG for broadcast HDR).
    static func isHDR(gamma: String?) -> Bool {
        gamma == "pq" || gamma == "hlg"
    }

    /// EDR for an HDR picture on a screen that can go above SDR white (`headroom` is the screen's
    /// `maximumPotentialExtendedDynamicRangeColorComponentValue`, 1 without EDR); SDR otherwise, where
    /// mpv tone-maps HDR down as before.
    static func output(gamma: String?, headroom: CGFloat) -> ColourOutput {
        guard isHDR(gamma: gamma), headroom.isFinite, headroom > 1 else { return .sdr }
        let nits = (Double(headroom) * sdrWhiteNits).rounded()
        return .edr(peakNits: Int(min(max(nits, 101), 10_000)))
    }

    /// mpv's output options for `output`. EDR: PQ with Display P3 primaries, matching the layer's colour
    /// space (`displayP3_PQ`): the gamut of Apple's EDR screens, so mpv maps wider BT.2020 colours itself
    /// instead of leaving them to be clipped; tone-mapped by mpv to the screen's peak; and not dithered: mpv
    /// cannot see that the layer's buffer is 16-bit float and would otherwise dither to 8 bits. SDR: mpv's
    /// defaults.
    static func mpvOptions(_ output: ColourOutput) -> [(key: String, value: String)] {
        switch output {
        case .sdr:
            [("target-trc", "auto"), ("target-prim", "auto"), ("target-peak", "auto"), ("dither-depth", "auto")]
        case .edr(let peak):
            [("target-trc", "pq"), ("target-prim", "display-p3"), ("target-peak", "\(peak)"), ("dither-depth", "no")]
        }
    }
}
