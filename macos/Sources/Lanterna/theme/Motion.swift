import AppKit

/// The motion curves of the interface (`windows/kit/src/draw/anim.rs`) and a way to play them on a layer.
enum Motion {
    /// Cubic ease-out: fast start, gentle stop.
    static func easeOutCubic(_ t: Double) -> Double {
        let t = min(max(t, 0), 1)
        return 1 - pow(1 - t, 3)
    }

    /// Ease-out with a short, damped return, for spatial motion only (opacity stays monotonic).
    /// Input is already eased.
    static func settle(_ progress: Double) -> Double {
        let p = min(max(progress, 0), 1)
        return p + 1.55 * p * p * p * (1 - p)
    }

    /// An animation of `keyPath` whose value at time fraction `u` (0...1, linear) is `value(u)`, sampled
    /// finely enough to look continuous. Used where the curve is not a plain timing function.
    static func curve(
        _ keyPath: String, duration: TimeInterval, additive: Bool = false, samples: Int = 24, value: (Double) -> Double
    ) -> CAKeyframeAnimation {
        let animation = CAKeyframeAnimation(keyPath: keyPath)
        animation.values = (0...samples).map { NSNumber(value: value(Double($0) / Double(samples))) }
        animation.calculationMode = .linear
        animation.duration = duration
        animation.isAdditive = additive
        return animation
    }
}
