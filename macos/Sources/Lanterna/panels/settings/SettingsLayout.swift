import CoreGraphics
import LanternaCore

/// Where the panel sits and how it narrows the space left to the bar, the tooltip and the messages.
enum SettingsLayout {
    /// Width taken from the right of the window while the panel is `progress` (0 to 1) shown.
    static func reserve(progress: CGFloat) -> CGFloat { (Theme.settingsW + Theme.settingsInset) * progress }

    /// Width of the video area left of the panel, in which the bar, tooltip, messages and compass lay out.
    static func contentWidth(client: CGFloat, progress: CGFloat) -> CGFloat {
        max(client - reserve(progress: progress), 0)
    }

    /// Width of the bar. While the panel is open the bar never goes below `Theme.barFullMinW` (or the width the
    /// window itself would give it).
    static func barWidth(client: CGFloat, progress: CGFloat) -> CGFloat {
        let width = BarLayout.barWidth(clientWidth: contentWidth(client: client, progress: progress))
        guard progress > 0 else { return width }
        return max(width, min(Theme.barFullMinW, BarLayout.barWidth(clientWidth: client)))
    }

    /// Opacity of the bar while the panel is `progress` shown.
    static func barDim(progress: CGFloat) -> CGFloat { 1 - 0.58 * progress }

    /// Opacity of the empty state while the panel is `progress` shown.
    static func emptyDim(progress: CGFloat) -> CGFloat { 1 - 0.5 * progress }

    /// Where the panel sits when fully shown, top-left origin, in a window `client` large.
    static func panelFrame(client: CGSize, width: CGFloat = Theme.settingsW) -> CGRect {
        let inset = Theme.settingsInset
        return CGRect(
            x: (client.width - width - inset).rounded(), y: inset,
            width: width, height: max(client.height - 2 * inset, 0))
    }

    /// How far right of its place the panel is while `progress` shown (it slides in from the right).
    static func slide(progress: Double) -> CGFloat {
        CGFloat(1 - Motion.settle(progress)) * Theme.settingsSlide
    }
}
