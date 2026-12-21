import AppKit

extension SettingsContentView {
    // MARK: Drawing

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let hairline = Theme.hairline(scale: window?.backingScaleFactor ?? 2)
        drawHeader(ctx, hairline: hairline)
        // The rows scroll under the header: clipped to the area below it.
        ctx.saveGState()
        ctx.clip(to: CGRect(x: 0, y: Theme.settingsHeaderH, width: Theme.settingsW, height: model.viewportHeight))
        for (i, row) in model.rows.enumerated() {
            let top = model.rowTop(i) - model.scroll
            if let heading = row.id.heading {
                let h = row.id.headingHeight
                drawText(
                    Strings.text(heading), in: CGRect(x: Theme.settingsPad, y: top - h, width: Theme.settingsW - 2 * Theme.settingsPad, height: h - 4),
                    font: body, color: Theme.warm, alignment: .left)
            }
            if top < model.height, top + row.height > Theme.settingsHeaderH { drawRow(ctx, i, row, hairline: hairline) }
        }
        if model.hasFootnote {
            let footTop = model.rowTop(model.rows.count) - model.scroll
            drawText(
                Strings.settingsFootnote, in: CGRect(x: Theme.settingsPad, y: footTop + 4, width: Theme.settingsW - 2 * Theme.settingsPad, height: 40),
                font: small, color: Theme.textDim, alignment: .left, wrap: true)
        }
        ctx.restoreGState()
        if model.maxScroll > 0 {
            PanelPaint.scrollThumb(
                ctx, x: Theme.settingsW - 9, top: Theme.settingsHeaderH, viewport: model.viewportHeight, offset: model.scroll, maximum: model.maxScroll)
        }
    }

    private var body: NSFont { .systemFont(ofSize: Theme.fontBody, weight: .regular) }
    private var small: NSFont { .systemFont(ofSize: Theme.fontSmall, weight: .regular) }
    private var button: NSFont { .systemFont(ofSize: Theme.fontBody, weight: .medium) }

    private func drawHeader(_ ctx: CGContext, hairline: CGFloat) {
        let x = Theme.settingsPad
        drawText(model.title, in: CGRect(x: x, y: 18, width: 220, height: 36), font: Theme.titleFont, color: Theme.text, alignment: .left)
        let close = SettingsPanelModel.closeRect
        PanelPaint.closeButton(ctx, close, highlight: highlight(.close), focused: model.focusVisible && model.focus == .close, hairline: hairline)
        fill(ctx, CGRect(x: x, y: Theme.settingsHeaderH - 10, width: Theme.settingsW - 2 * x, height: hairline), radius: 0, Theme.buttonBorder)
    }

    private func highlight(_ part: SettingsPart) -> NSColor? {
        PanelPaint.highlight(pressed: model.pressed == part, hovered: model.hot == part)
    }

    private func drawRow(_ ctx: CGContext, _ i: Int, _ row: SettingsRow, hairline: CGFloat) {
        let r = model.controlRect(i)
        let top = model.rowTop(i) - model.scroll
        let focused = model.focusVisible && model.focus == .row(i)
        let radius = Theme.controlRadius
        if row.isNote { return drawNote(ctx, row, r, top: top, hairline: hairline) }
        if case .toggle = row.control {} else {
            drawText(row.label, in: CGRect(x: r.minX, y: top, width: r.width, height: 21), font: body, color: Theme.text, alignment: .left)
            if let detail = row.detail {
                drawText(
                    detail, in: CGRect(x: r.minX, y: top + 21, width: r.width, height: row.hintHeight), font: small, color: Theme.textDim,
                    alignment: .left, wrap: true)
            } else if let hint = row.hint {
                // One line each: the reasons a choice is unavailable come one under the other.
                for (n, line) in hint.split(separator: "\n", omittingEmptySubsequences: false).enumerated() {
                    drawText(String(line), in: CGRect(x: r.minX, y: top + 21 + 18 * CGFloat(n), width: r.width, height: 18), font: small, color: Theme.textDim, alignment: .left)
                }
            }
            fill(ctx, r, radius: radius, Theme.buttonBg)
            stroke(ctx, r, radius: radius, width: hairline, Theme.buttonBorder)
            stroke(ctx, r.insetBy(dx: 1, dy: 1), radius: radius - 1, width: 1, NSColor.black.withAlphaComponent(0.15))
            if focused { drawFocus(ctx, r, radius: radius) }
        }
        switch row.control {
        case .toggle(let on): drawToggle(ctx, i, row, on: on, rect: r, top: top, focused: focused, hairline: hairline)
        case .action(let value, let label):
            let b = SettingsPanelModel.actionButton(r)
            drawText(value, in: CGRect(x: r.minX + 14, y: r.minY, width: r.width - b.width - 14, height: r.height), font: button, color: Theme.text, alignment: .left)
            let face = b.insetBy(dx: 4, dy: 4)
            fill(ctx, face, radius: radius - 4, (row.actionDisabled ? nil : highlight(.action(i))) ?? Theme.buttonBg)
            stroke(ctx, face, radius: radius - 4, width: hairline, Theme.buttonBorder)
            drawText(label, in: b, font: button, color: row.actionDisabled ? Theme.textDim.withAlphaComponent(0.45) : Theme.text, alignment: .center)
        case .info(let value):
            drawText(value, in: CGRect(x: r.minX + 14, y: r.minY, width: r.width - 28, height: r.height), font: button, color: Theme.text, alignment: .left)
        case .stepper(let options, let selected):
            let arrow = model.stepperArrowW
            for (part, x, symbol) in [
                (SettingsPart.previous(i), r.minX, MaterialIcon.chevronLeft),
                (SettingsPart.next(i), r.maxX - arrow, MaterialIcon.chevronRight),
            ] {
                let button = CGRect(x: x, y: r.minY, width: arrow, height: r.height)
                fill(ctx, button.insetBy(dx: 4, dy: 4), radius: radius - 4, highlight(part) ?? Theme.buttonBg)
                drawSymbol(symbol, in: button)
            }
            let value = options.indices.contains(selected) ? options[selected] : ""
            drawText(value, in: r.insetBy(dx: arrow, dy: 0), font: button, color: Theme.text, alignment: .center)
        case .segmented(let options, let selected):
            let w = r.width / CGFloat(max(options.count, 1))
            for (j, label) in options.enumerated() {
                let seg = CGRect(x: r.minX + w * CGFloat(j), y: r.minY, width: w, height: r.height)
                let face = seg.insetBy(dx: 3, dy: 3)
                if j == selected {
                    fill(ctx, face.offsetBy(dx: 0, dy: 1.5), radius: radius - 3, NSColor.black.withAlphaComponent(0.30))
                    fill(ctx, face, radius: radius - 3, Theme.selectedBg)
                    wash(ctx, face, radius: radius - 3)
                    rim(ctx, face, radius: radius - 3, hairline: hairline)
                }
                if let bg = highlight(.segment(i, j)) { fill(ctx, face, radius: radius - 3, bg) }
                let color = row.isDisabled(j) ? Theme.textDim.withAlphaComponent(0.45) : (j == selected ? Theme.text : Theme.textDim)
                drawText(label, in: seg, font: button, color: color, alignment: .center)
            }
        }
    }

    /// A row of plain information (the phone remote's QR code and session code): the label, then the value under it.
    private func drawNote(_ ctx: CGContext, _ row: SettingsRow, _ r: CGRect, top: CGFloat, hairline: CGFloat) {
        drawText(row.label, in: CGRect(x: r.minX, y: top, width: r.width, height: 21), font: body, color: Theme.text, alignment: .left)
        if let qr = row.qr {
            drawQR(ctx, qr, in: r, hairline: hairline)
        } else if case .info(let value) = row.control {
            drawText(value, in: r, font: small, color: Theme.textDim, alignment: .left, wrap: true)
        }
    }

    /// The QR code in white with a four module quiet zone, its modules snapped to whole pixels so they stay sharp.
    private func drawQR(_ ctx: CGContext, _ qr: QRCode, in rect: CGRect, hairline: CGFloat) {
        let quiet = 4
        let modules = CGFloat(qr.size + 2 * quiet)
        let step = (min(rect.width, rect.height) / modules / hairline).rounded(.down) * hairline
        guard step > 0 else { return }
        let side = modules * step
        func snap(_ v: CGFloat) -> CGFloat { (v / hairline).rounded() * hairline }
        let left = snap(rect.minX + (rect.width - side) / 2), top = snap(rect.minY + (rect.height - side) / 2)
        ctx.setFillColor(NSColor.white.cgColor)
        ctx.fill(CGRect(x: left, y: top, width: side, height: side))
        ctx.setFillColor(NSColor.black.cgColor)
        for y in 0..<qr.size {
            var x = 0
            while x < qr.size {
                let start = x
                while x < qr.size && qr.isDark(row: y, column: x) { x += 1 }
                if x == start {
                    x += 1
                } else {
                    ctx.fill(CGRect(x: left + CGFloat(start + quiet) * step, y: top + CGFloat(y + quiet) * step, width: CGFloat(x - start) * step, height: step))
                }
            }
        }
    }

    private func drawToggle(
        _ ctx: CGContext, _ i: Int, _ row: SettingsRow, on: Bool, rect r: CGRect, top: CGFloat, focused: Bool, hairline: CGFloat
    ) {
        if let bg = highlight(.toggle(i)) {
            fill(ctx, r.insetBy(dx: -8, dy: 0), radius: Theme.controlRadius, bg.faded(0.55))
        }
        drawText(row.label, in: CGRect(x: r.minX, y: top + 8, width: r.width - 64, height: 22), font: body, color: Theme.text, alignment: .left)
        if let hint = row.hint {
            drawText(hint, in: CGRect(x: r.minX, y: top + 29, width: r.width - 64, height: 20), font: small, color: Theme.textDim, alignment: .left)
        }
        let pill = CGRect(x: r.maxX - Theme.switchW, y: r.midY - Theme.switchH / 2, width: Theme.switchW, height: Theme.switchH)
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
