import AppKit
import LanternaCore

extension SettingsContentView {
    // MARK: Drawing

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let hairline = Theme.hairline(scale: window?.backingScaleFactor ?? 2)
        for item in scene.items where !item.scrolls { drawItem(ctx, item, hairline: hairline) }
        fill(ctx, CGRect(x: Theme.settingsPad, y: Theme.settingsHeaderH - 10, width: Theme.settingsW - 2 * Theme.settingsPad, height: hairline), radius: 0, Theme.buttonBorder)
        // The rows scroll under the header: clipped to the area below it.
        let viewport = CGRect(scene.viewport)
        ctx.saveGState()
        ctx.clip(to: viewport)
        for item in scene.items where item.scrolls && item.visible != nil { drawItem(ctx, item, hairline: hairline) }
        ctx.restoreGState()
        if scene.maxScroll > 0 {
            PanelPaint.scrollThumb(
                ctx, x: Theme.settingsW - 9, top: viewport.minY, viewport: viewport.height, offset: CGFloat(scene.scroll),
                maximum: CGFloat(scene.maxScroll))
        }
    }

    private var body: NSFont { .systemFont(ofSize: Theme.fontBody, weight: .regular) }
    private var small: NSFont { .systemFont(ofSize: Theme.fontSmall, weight: .regular) }
    private var button: NSFont { .systemFont(ofSize: Theme.fontBody, weight: .medium) }

    private func drawItem(_ ctx: CGContext, _ item: PanelItem, hairline: CGFloat) {
        let r = CGRect(item.rect)
        let focused = item.focused && scene.focusVisible
        let hot = PanelPaint.highlight(pressed: item.pressed, hovered: item.hovered)
        let radius = Theme.controlRadius
        switch item.kind {
        case .text(let text, let style): drawText(text, style, in: r)
        case .value(let text, let centered):
            drawText(text, in: r, font: button, color: Theme.text, alignment: centered ? .center : .left)
        case .close:
            PanelPaint.closeButton(ctx, r, highlight: hot, focused: focused, hairline: hairline)
        case .field:
            fill(ctx, r, radius: radius, Theme.buttonBg)
            stroke(ctx, r, radius: radius, width: hairline, Theme.buttonBorder)
            stroke(ctx, r.insetBy(dx: 1, dy: 1), radius: radius - 1, width: 1, NSColor.black.withAlphaComponent(0.15))
            if focused { drawFocus(ctx, r, radius: radius) }
        case .arrow(let next):
            fill(ctx, r.insetBy(dx: 4, dy: 4), radius: radius - 4, hot ?? Theme.buttonBg)
            drawSymbol(next ? MaterialIcon.chevronRight : MaterialIcon.chevronLeft, in: r)
        case .segment(let text, let selected):
            let face = r.insetBy(dx: 3, dy: 3)
            if selected {
                fill(ctx, face.offsetBy(dx: 0, dy: 1.5), radius: radius - 3, NSColor.black.withAlphaComponent(0.30))
                fill(ctx, face, radius: radius - 3, Theme.selectedBg)
                wash(ctx, face, radius: radius - 3)
                rim(ctx, face, radius: radius - 3, hairline: hairline)
            }
            if let hot { fill(ctx, face, radius: radius - 3, hot) }
            let color = item.enabled ? (selected ? Theme.text : Theme.textDim) : Theme.textDim.withAlphaComponent(0.45)
            drawText(text, in: r, font: button, color: color, alignment: .center)
        case .toggle(let on, let pill): drawToggle(ctx, on: on, pill: CGRect(pill), rect: r, hot: hot, focused: focused, hairline: hairline)
        case .action(let text):
            let face = r.insetBy(dx: 4, dy: 4)
            fill(ctx, face, radius: radius - 4, (item.enabled ? hot : nil) ?? Theme.buttonBg)
            stroke(ctx, face, radius: radius - 4, width: hairline, Theme.buttonBorder)
            drawText(text, in: r, font: button, color: item.enabled ? Theme.text : Theme.textDim.withAlphaComponent(0.45), alignment: .center)
        case .qr(let size, let modules): drawQR(ctx, size: Int(size), modules: modules, in: r, hairline: hairline)
        }
    }

    private func drawText(_ text: String, _ style: PanelTextStyle, in rect: CGRect) {
        switch style {
        case .title: drawText(text, in: rect, font: Theme.titleFont, color: Theme.text, alignment: .left)
        case .label: drawText(text, in: rect, font: body, color: Theme.text, alignment: .left)
        case .heading: drawText(text, in: rect, font: body, color: Theme.warm, alignment: .left)
        case .note: drawText(text, in: rect, font: small, color: Theme.textDim, alignment: .left, wrap: true)
        }
    }

    /// The QR code in white with a four module quiet zone, its modules snapped to whole pixels so they stay sharp.
    private func drawQR(_ ctx: CGContext, size: Int, modules: [Bool], in rect: CGRect, hairline: CGFloat) {
        let quiet = 4
        let count = CGFloat(size + 2 * quiet)
        let step = (min(rect.width, rect.height) / count / hairline).rounded(.down) * hairline
        guard step > 0 else { return }
        let side = count * step
        func snap(_ v: CGFloat) -> CGFloat { (v / hairline).rounded() * hairline }
        let left = snap(rect.minX + (rect.width - side) / 2), top = snap(rect.minY + (rect.height - side) / 2)
        ctx.setFillColor(NSColor.white.cgColor)
        ctx.fill(CGRect(x: left, y: top, width: side, height: side))
        ctx.setFillColor(NSColor.black.cgColor)
        for y in 0..<size {
            var x = 0
            while x < size {
                let start = x
                while x < size && modules[y * size + x] { x += 1 }
                if x == start {
                    x += 1
                } else {
                    ctx.fill(CGRect(x: left + CGFloat(start + quiet) * step, y: top + CGFloat(y + quiet) * step, width: CGFloat(x - start) * step, height: step))
                }
            }
        }
    }

    private func drawToggle(_ ctx: CGContext, on: Bool, pill: CGRect, rect r: CGRect, hot: NSColor?, focused: Bool, hairline: CGFloat) {
        if let hot {
            fill(ctx, r.insetBy(dx: -8, dy: 0), radius: Theme.controlRadius, hot.faded(0.55))
        }
        let rad = pill.height / 2
        if on {
            gradientFill(ctx, pill, radius: rad, colors: [Theme.cream, Theme.warm, Theme.warm, Theme.honey])
        } else {
            fill(ctx, pill, radius: rad, Theme.selectedBg)
        }
        rim(ctx, pill, radius: rad, hairline: hairline)
        let kx = on ? pill.maxX - rad : pill.minX + rad
        let ky = pill.midY
        circle(ctx, x: kx, y: ky + 1, radius: rad - 2, NSColor.black.withAlphaComponent(0.22))
        circle(ctx, x: kx, y: ky, radius: rad - 3, on ? Theme.ink : Theme.text)
        if focused { drawFocus(ctx, pill, radius: rad) }
    }

    // MARK: Drawing helpers

    private func fill(_ ctx: CGContext, _ rect: CGRect, radius: CGFloat, _ color: NSColor) {
        PanelPaint.fill(ctx, rect, radius: radius, color)
    }

    private func stroke(_ ctx: CGContext, _ rect: CGRect, radius: CGFloat, width: CGFloat, _ color: NSColor) {
        PanelPaint.stroke(ctx, rect, radius: radius, width: width, color)
    }

    private func circle(_ ctx: CGContext, x: CGFloat, y: CGFloat, radius: CGFloat, _ color: NSColor) {
        ctx.setFillColor(color.cgColor)
        ctx.fillEllipse(in: CGRect(x: x - radius, y: y - radius, width: 2 * radius, height: 2 * radius))
    }

    private func gradient(_ colors: [NSColor]) -> CGGradient? {
        let locations = Theme.glassStops.map { CGFloat(truncating: $0) }
        return CGGradient(colorsSpace: CGColorSpace(name: CGColorSpace.sRGB), colors: colors.map(\.cgColor) as CFArray, locations: locations)
    }

    /// A vertical gradient (top to bottom) at the glass stops, clipped to a rounded rectangle.
    private func gradientFill(_ ctx: CGContext, _ rect: CGRect, radius: CGFloat, colors: [NSColor]) {
        guard let gradient = gradient(colors) else { return }
        ctx.saveGState()
        ctx.addPath(CGPath(roundedRect: rect, cornerWidth: radius, cornerHeight: radius, transform: nil))
        ctx.clip()
        ctx.drawLinearGradient(gradient, start: CGPoint(x: 0, y: rect.minY), end: CGPoint(x: 0, y: rect.maxY), options: [])
        ctx.restoreGState()
    }

    /// The white wash of the glass on a selected segment.
    private func wash(_ ctx: CGContext, _ rect: CGRect, radius: CGFloat) {
        gradientFill(ctx, rect, radius: radius, colors: Theme.glassWash.map { NSColor.white.withAlphaComponent($0) })
    }

    /// The bright hairline edge of amber shapes and selected segments, kept inside the shape.
    private func rim(_ ctx: CGContext, _ rect: CGRect, radius: CGFloat, hairline: CGFloat) {
        guard let gradient = gradient(Theme.glassRim.map { NSColor.white.withAlphaComponent($0) }) else { return }
        let w = max(hairline, 0.75)
        let inner = rect.insetBy(dx: w / 2, dy: w / 2)
        let r = max(radius - w / 2, 0)
        ctx.saveGState()
        ctx.addPath(CGPath(roundedRect: inner, cornerWidth: r, cornerHeight: r, transform: nil))
        ctx.setLineWidth(w)
        ctx.replacePathWithStrokedPath()
        ctx.clip()
        ctx.drawLinearGradient(gradient, start: CGPoint(x: 0, y: rect.minY), end: CGPoint(x: 0, y: rect.maxY), options: [])
        ctx.restoreGState()
    }

    private func drawFocus(_ ctx: CGContext, _ rect: CGRect, radius: CGFloat) {
        PanelPaint.focus(ctx, rect, radius: radius)
    }

    private func drawSymbol(_ icon: MaterialIcon, in rect: CGRect) {
        PanelPaint.symbol(icon, in: rect)
    }

    private func drawText(
        _ text: String, in rect: CGRect, font: NSFont, color: NSColor, alignment: NSTextAlignment, wrap: Bool = false
    ) {
        PanelPaint.text(text, in: rect, font: font, color: color, alignment: alignment, wrap: wrap)
    }
}
