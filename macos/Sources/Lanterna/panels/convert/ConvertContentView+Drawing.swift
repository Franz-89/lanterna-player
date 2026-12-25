import AppKit
import LanternaCore

extension ConvertContentView {
    /// Height of the name of a failed file; the reason stands under it.
    private static let nameH: CGFloat = 21
    private static let failureRadius: CGFloat = 6

    private var body: NSFont { .systemFont(ofSize: Theme.fontBody, weight: .regular) }
    private var small: NSFont { .systemFont(ofSize: Theme.fontSmall, weight: .regular) }
    private var button: NSFont { .systemFont(ofSize: Theme.fontBody, weight: .medium) }

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let hairline = Theme.hairline(scale: window?.backingScaleFactor ?? 2)
        let x = Theme.settingsPad
        PanelPaint.text(
            shown.title, in: CGRect(x: x, y: 18, width: Theme.settingsW - 2 * x - 40, height: 36), font: Theme.titleFont,
            color: Theme.text, alignment: .left)
        PanelPaint.fill(
            ctx, CGRect(x: x, y: Theme.settingsHeaderH - 10, width: Theme.settingsW - 2 * x, height: hairline), radius: 0,
            Theme.buttonBorder)
        let viewport = CGRect(shown.viewport)
        ctx.saveGState()
        ctx.clip(to: viewport)
        for block in shown.blocks { drawBlock(ctx, block) }
        for frame in shown.frames { drawFrame(ctx, CGRect(frame), hairline: hairline) }
        for part in shown.parts where part.kind != .close { drawPart(ctx, part, hairline: hairline) }
        ctx.restoreGState()
        for part in shown.parts where part.kind == .close {
            PanelPaint.closeButton(
                ctx, CGRect(part.rect), highlight: PanelPaint.highlight(pressed: part.pressed, hovered: part.hovered),
                focused: part.focused, hairline: hairline)
        }
        if shown.maxScroll > 0 {
            PanelPaint.scrollThumb(
                ctx, x: Theme.settingsW - 9, top: viewport.minY, viewport: viewport.height, offset: CGFloat(shown.scroll),
                maximum: CGFloat(shown.maxScroll))
        }
    }

    private func drawBlock(_ ctx: CGContext, _ block: ConvertSceneBlock) {
        let r = CGRect(block.rect)
        switch block.kind {
        case .heading:
            PanelPaint.text(block.shown, in: r, font: body, color: Theme.warm, alignment: .left)
        case .line:
            PanelPaint.text(block.shown, in: r, font: body, color: Theme.textDim, alignment: .left)
        case .path:
            PanelPaint.text(block.shown, in: r, font: small, color: Theme.textDim, alignment: .left)
        case .note:
            PanelPaint.text(block.shown, in: r, font: small, color: Theme.textDim, alignment: .left, wrap: true)
        case .warning:
            PanelPaint.text(block.shown, in: r, font: small, color: Theme.noticeWarning, alignment: .left, wrap: true)
        case .progress(let share):
            let radius = r.height / 2
            PanelPaint.fill(ctx, r, radius: radius, Theme.sliderRest)
            let done = r.width * CGFloat(share)
            if done > 0 {
                PanelPaint.fill(ctx, CGRect(x: r.minX, y: r.minY, width: max(done, r.height), height: r.height), radius: radius, Theme.warm)
            }
        }
    }

    /// The body of a control, as in the settings panel.
    private func drawFrame(_ ctx: CGContext, _ r: CGRect, hairline: CGFloat) {
        let radius = Theme.controlRadius
        PanelPaint.fill(ctx, r, radius: radius, Theme.buttonBg)
        PanelPaint.stroke(ctx, r, radius: radius, width: hairline, Theme.buttonBorder)
        PanelPaint.stroke(ctx, r.insetBy(dx: 1, dy: 1), radius: radius - 1, width: 1, NSColor.black.withAlphaComponent(0.15))
    }

    private func drawPart(_ ctx: CGContext, _ part: ConvertScenePart, hairline: CGFloat) {
        let r = CGRect(part.rect)
        let radius = Theme.controlRadius
        if part.kind == .failure {
            // A list item: nothing happens on a click, so it does not light up.
            let name = CGRect(x: r.minX, y: r.minY, width: r.width, height: Self.nameH)
            PanelPaint.text(part.text, in: name, font: body, color: Theme.text, alignment: .left)
            let reason = CGRect(x: r.minX, y: r.minY + Self.nameH, width: r.width, height: max(r.height - Self.nameH, 0))
            PanelPaint.text(part.detail, in: reason, font: small, color: Theme.textDim, alignment: .left, wrap: true)
            if part.focused { PanelPaint.focus(ctx, r.insetBy(dx: -3, dy: 4), radius: Self.failureRadius) }
            return
        }
        // A choice of several shows which one is taken; a button the panel waits for is raised.
        let raised = part.kind == .choice ? part.selected : part.primary && part.enabled
        let face = r.insetBy(dx: 3, dy: 3)
        if !part.joined { drawFrame(ctx, r, hairline: hairline) }
        if raised {
            PanelPaint.fill(ctx, face.offsetBy(dx: 0, dy: 1.5), radius: radius - 3, NSColor.black.withAlphaComponent(0.30))
            PanelPaint.fill(ctx, face, radius: radius - 3, Theme.selectedBg)
            Draw.wash(ctx, face, radius - 3, Theme.glassWash.map { NSColor.white.withAlphaComponent($0) })
            Draw.rim(ctx, face, radius - 3)
        }
        if let hot = PanelPaint.highlight(pressed: part.pressed, hovered: part.hovered) {
            PanelPaint.fill(ctx, face, radius: radius - 3, hot)
        }
        if part.primary && part.enabled { PanelPaint.stroke(ctx, r, radius: radius, width: 1.5, Theme.warm) }
        if part.focused {
            PanelPaint.focus(ctx, part.joined ? face : r, radius: part.joined ? radius - 3 : radius)
        }
        let color: NSColor =
            if !part.enabled {
                Theme.iconDisabled
            } else if part.kind == .choice, !part.selected, !part.primary {
                Theme.textDim
            } else {
                Theme.text
            }
        PanelPaint.text(part.text, in: r.insetBy(dx: 4, dy: 0), font: button, color: color, alignment: .center)
    }
}
