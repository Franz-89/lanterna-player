import AppKit
import LanternaCore

extension EditorPart {
    /// The name of the part may need a tip: the other parts always show theirs whole, or are not named by it.
    var mayNeedTip: Bool {
        switch kind {
        case .tab, .segment, .button, .toggle: true
        case .title, .label, .note, .close, .slider, .graph: false
        }
    }

    /// The part shows its name whole, given the `width` of a text in the small font.
    func showsItsName(width: (String) -> CGFloat) -> Bool {
        switch kind {
        case .button(_, let icon): icon == nil && width(name) <= CGFloat(rect.width) - 16
        case .toggle(_, let icon): icon == nil && width(name) <= CGFloat(rect.width) - 16
        case .tab: width(name) <= CGFloat(rect.width)
        case .segment: width(name) <= CGFloat(rect.width) - 8
        case .title, .label, .note, .close, .slider, .graph: true
        }
    }
}

/// The fonts of the panel and what they measure.
enum PhotoEditText {
    static var body: NSFont { .systemFont(ofSize: Theme.fontBody, weight: .regular) }
    static var small: NSFont { .systemFont(ofSize: Theme.fontSmall, weight: .regular) }
    static var button: NSFont { .systemFont(ofSize: Theme.fontBody, weight: .medium) }

    static func width(_ text: String, _ font: NSFont) -> CGFloat {
        NSAttributedString(string: text, attributes: [.font: font]).size().width
    }

    /// The height of a note wrapped to `width`, in the small font.
    static func noteHeight(_ text: String, width: CGFloat) -> CGFloat {
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byWordWrapping
        let note = NSAttributedString(string: text, attributes: [.font: small, .paragraphStyle: style])
        let size = CGSize(width: width, height: CGFloat.greatestFiniteMagnitude)
        return note.boundingRect(with: size, options: [.usesLineFragmentOrigin]).height.rounded(.up)
    }
}

extension PhotoEditContentView {
    private static let segmentRadius: CGFloat = 10
    /// Height of the name in a tab, under its icon.
    private static let tabNameH: CGFloat = 20
    private static let trackH: CGFloat = 4
    /// Height of the name and the value of a slider.
    private static let nameH: CGFloat = 22
    /// Room kept between the name of a slider and its value.
    private static let valueGap: CGFloat = 10

    // MARK: Drawing

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let hairline = Theme.hairline(scale: window?.backingScaleFactor ?? 2)
        drawDivider(ctx, y: Theme.settingsHeaderH - 10, hairline: hairline)
        let visible = shown.parts.filter { $0.visible != nil }
        for part in visible where !part.scrolls { drawPart(ctx, part, hairline: hairline) }
        let viewport = CGRect(shown.viewport)
        ctx.saveGState()
        ctx.clip(to: viewport)
        for part in visible where part.scrolls { drawPart(ctx, part, hairline: hairline) }
        ctx.restoreGState()
        if shown.maxScroll > 0 {
            PanelPaint.scrollThumb(
                ctx, x: Theme.settingsW - 9, top: viewport.minY, viewport: viewport.height, offset: CGFloat(shown.scroll),
                maximum: CGFloat(shown.maxScroll), minimumHeight: 24)
        }
        if let y = shown.footerTop { drawDivider(ctx, y: CGFloat(y), hairline: hairline) }
        drawTip(ctx, hairline: hairline)
    }

    private func drawDivider(_ ctx: CGContext, y: CGFloat, hairline: CGFloat) {
        let x = Theme.settingsPad
        PanelPaint.fill(ctx, CGRect(x: x, y: y, width: Theme.settingsW - 2 * x, height: hairline), radius: 0, Theme.buttonBorder)
    }

    private func drawPart(_ ctx: CGContext, _ part: EditorPart, hairline: CGFloat) {
        let r = CGRect(part.rect)
        let focused = part.focused && shown.focusVisible
        let hot = part.enabled ? PanelPaint.highlight(pressed: part.pressed, hovered: part.hovered) : nil
        switch part.kind {
        case .title:
            PanelPaint.text(part.name, in: r, font: Theme.titleFont, color: Theme.text, alignment: .left)
        case .close:
            PanelPaint.closeButton(ctx, r, highlight: hot, focused: focused, hairline: hairline)
        case .label:
            PanelPaint.text(part.name, in: r, font: PhotoEditText.body, color: color(of: part.tone), alignment: .left)
        case .note:
            PanelPaint.text(part.name, in: r, font: PhotoEditText.small, color: color(of: part.tone), alignment: .left, wrap: true)
        case .tab(let selected, let icon):
            drawTab(ctx, part, r, selected: selected, icon: icon, hot: hot)
            if focused { PanelPaint.focus(ctx, r.insetBy(dx: 3, dy: 3), radius: Theme.controlRadius - 3) }
        case .segment(let selected):
            if !selected { PanelPaint.fill(ctx, r, radius: Self.segmentRadius, Theme.buttonBg) }
            drawChoice(ctx, r, radius: Self.segmentRadius, selected: selected, hot: hot)
            drawName(part, in: r.insetBy(dx: 4, dy: 0), color: textColor(part, strong: selected))
            if focused { PanelPaint.focus(ctx, r, radius: Self.segmentRadius) }
        case .button(let primary, let icon):
            if primary, part.enabled {
                drawPrimary(ctx, part, r, focused: focused)
            } else {
                drawButton(ctx, part, r, on: false, icon: icon, hot: hot, focused: focused, hairline: hairline)
            }
        case .toggle(let on, let icon):
            drawButton(ctx, part, r, on: on, icon: icon, hot: hot, focused: focused, hairline: hairline)
        case .slider(let fraction, let origin, let track, _):
            drawSlider(ctx, part, r, fraction: CGFloat(fraction), origin: CGFloat(origin), track: CGRect(track))
            if focused { PanelPaint.focus(ctx, r.insetBy(dx: -2, dy: 1), radius: Self.segmentRadius) }
        case .graph(let graph):
            PhotoEditGraph.draw(ctx, graph, in: r, radius: Self.segmentRadius, hairline: hairline)
            if focused { PanelPaint.focus(ctx, r, radius: Self.segmentRadius) }
        }
    }

    private func color(of tone: EditorTone) -> NSColor {
        switch tone {
        case .plain: Theme.text
        case .warm: Theme.warm
        case .dim: Theme.textDim
        case .warning: Theme.noticeWarning
        }
    }

    private func textColor(_ part: EditorPart, strong: Bool) -> NSColor {
        if !part.enabled { return Theme.iconDisabled }
        return strong ? Theme.text : Theme.textDim
    }

    /// The name in the middle of `r`: in the font of the buttons where it fits, else in the small one, which is cut
    /// with an ellipsis.
    private func drawName(_ part: EditorPart, in r: CGRect, color: NSColor) {
        let fits = PhotoEditText.width(part.name, PhotoEditText.button) <= r.width
        PanelPaint.text(part.name, in: r, font: fits ? PhotoEditText.button : PhotoEditText.small, color: color, alignment: .center)
    }

    /// The raised face of the chosen one of several choices, or the highlight of another one.
    private func drawChoice(_ ctx: CGContext, _ face: CGRect, radius: CGFloat, selected: Bool, hot: NSColor?) {
        if selected {
            PanelPaint.fill(ctx, face.offsetBy(dx: 0, dy: 1.5), radius: radius, NSColor.black.withAlphaComponent(0.30))
            PanelPaint.fill(ctx, face, radius: radius, Theme.selectedBg)
            Draw.wash(ctx, face, radius, Theme.glassWash.map { NSColor.white.withAlphaComponent($0) })
            Draw.rim(ctx, face, radius)
        }
        if let hot { PanelPaint.fill(ctx, face, radius: radius, hot) }
    }

    private func drawIcon(_ ctx: CGContext, _ icon: EditorIcon, in r: CGRect, color: NSColor) {
        let size = Theme.panelIconSize
        let square = CGRect(x: r.midX - size / 2, y: r.midY - size / 2, width: size, height: size)
        IconArt.draw(PhotoEditIcons.symbol(icon), in: ctx, rect: square, color: color)
    }

    private func drawTab(_ ctx: CGContext, _ part: EditorPart, _ r: CGRect, selected: Bool, icon: EditorIcon, hot: NSColor?) {
        drawChoice(ctx, r.insetBy(dx: 1, dy: 0), radius: Theme.controlRadius - 3, selected: selected, hot: hot)
        let color = textColor(part, strong: selected)
        let above = CGRect(x: r.minX, y: r.minY + 4, width: r.width, height: r.height - Self.tabNameH - 6)
        drawIcon(ctx, icon, in: above, color: color)
        let name = CGRect(x: r.minX, y: r.maxY - Self.tabNameH - 3, width: r.width, height: Self.tabNameH)
        PanelPaint.text(part.name, in: name, font: PhotoEditText.small, color: color, alignment: .center)
    }

    /// The amber button of the main action.
    private func drawPrimary(_ ctx: CGContext, _ part: EditorPart, _ r: CGRect, focused: Bool) {
        let face = part.pressed ? r.insetBy(dx: 2, dy: 1) : r
        let radius = face.height / 2
        Draw.wash(ctx, face, radius, [Theme.cream, Theme.warm, Theme.warm, Theme.honey])
        if part.hovered, !part.pressed { PanelPaint.fill(ctx, face, radius: radius, NSColor.white.withAlphaComponent(0.12)) }
        Draw.rim(ctx, face, radius)
        drawName(part, in: r.insetBy(dx: 8, dy: 0), color: Theme.ink)
        if focused { PanelPaint.focus(ctx, r, radius: r.height / 2) }
    }

    /// A plain button, or one that stays down while `on`.
    private func drawButton(
        _ ctx: CGContext, _ part: EditorPart, _ r: CGRect, on: Bool, icon: EditorIcon?, hot: NSColor?, focused: Bool,
        hairline: CGFloat
    ) {
        let radius = min(Theme.controlRadius, r.height / 2)
        if on {
            drawChoice(ctx, r, radius: radius, selected: true, hot: hot)
        } else {
            let face = part.enabled ? Theme.buttonBg : Theme.buttonBg.faded(0.5)
            PanelPaint.fill(ctx, r, radius: radius, hot ?? face)
            PanelPaint.stroke(ctx, r, radius: radius, width: hairline, Theme.buttonBorder)
        }
        let color = textColor(part, strong: true)
        if let icon {
            drawIcon(ctx, icon, in: r, color: color)
        } else {
            drawName(part, in: r.insetBy(dx: 8, dy: 0), color: color)
        }
        if focused { PanelPaint.focus(ctx, r, radius: radius) }
    }

    private func drawSlider(_ ctx: CGContext, _ part: EditorPart, _ r: CGRect, fraction: CGFloat, origin: CGFloat, track: CGRect) {
        let dim: CGFloat = part.enabled ? 1 : 0.4
        // The value keeps its room: a long name is cut before it.
        let valueW = PhotoEditText.width(part.value, PhotoEditText.body).rounded(.up) + 1
        let row = CGRect(x: track.minX, y: r.minY, width: track.width, height: min(track.minY - r.minY, Self.nameH))
        let name = CGRect(x: row.minX, y: row.minY, width: max(row.width - valueW - Self.valueGap, 0), height: row.height)
        PanelPaint.text(part.name, in: name, font: PhotoEditText.body, color: Theme.text.faded(dim), alignment: .left)
        let value = CGRect(x: row.maxX - valueW, y: row.minY, width: valueW, height: row.height)
        PanelPaint.text(part.value, in: value, font: PhotoEditText.body, color: Theme.textDim.faded(dim), alignment: .right)

        let cy = track.minY
        func bar(_ from: CGFloat, _ to: CGFloat) -> CGRect {
            let start = min(from, to), end = max(from, to)
            return CGRect(
                x: track.minX + track.width * start, y: cy - Self.trackH / 2, width: track.width * (end - start), height: Self.trackH)
        }
        PanelPaint.fill(ctx, bar(0, 1), radius: Self.trackH / 2, Theme.sliderRest.faded(dim))
        if origin > 0, origin < 1 {
            // Where nothing changes.
            let tick = CGRect(x: track.minX + track.width * origin - 1, y: cy - 6, width: 2, height: 12)
            PanelPaint.fill(ctx, tick, radius: 1, Theme.sliderBuffered.faded(dim))
        }
        PanelPaint.fill(ctx, bar(origin, fraction), radius: Self.trackH / 2, Theme.sliderPlayed.faded(dim))
        let knob = part.hovered || part.pressed ? Theme.barKnobHoverR : Theme.barKnobRestR
        let x = track.minX + track.width * fraction
        let face = part.enabled ? Theme.text : NSColor(srgbRed: 0.5, green: 0.5, blue: 0.53, alpha: 1)
        PhotoEditGraph.dot(ctx, CGPoint(x: x, y: cy + Theme.knobShadowDrop), radius: knob + 1, Theme.knobShadow)
        PhotoEditGraph.dot(ctx, CGPoint(x: x, y: cy), radius: knob, face)
    }

    /// The name of a part that does not show it: the one under the pointer, else the one the keyboard is on.
    private func drawTip(_ ctx: CGContext, hairline: CGFloat) {
        guard let id = tip ?? (shown.focusVisible ? shown.focus : nil),
            let part = shown.parts.first(where: { $0.id == id }), let visible = part.visible,
            !part.showsItsName(width: { PhotoEditText.width($0, PhotoEditText.small) })
        else { return }
        let most = Theme.settingsW - 2 * Theme.settingsInset
        let pad = PhotoEditGeometry.tipPad
        let width = min(PhotoEditText.width(part.name, PhotoEditText.small).rounded(.up) + 2 * pad, most)
        let r = PhotoEditGeometry.tipRect(part: CGRect(visible), width: width)
        let radius = r.height / 2
        PanelPaint.fill(ctx, r.insetBy(dx: -1, dy: -1), radius: radius + 1, NSColor.black.withAlphaComponent(0.5))
        PanelPaint.fill(ctx, r, radius: radius, Theme.settingsBg.withAlphaComponent(1))
        PanelPaint.stroke(ctx, r, radius: radius, width: hairline, Theme.buttonBorder)
        PanelPaint.text(part.name, in: r.insetBy(dx: pad - 2, dy: 0), font: PhotoEditText.small, color: Theme.text, alignment: .center)
    }
}
