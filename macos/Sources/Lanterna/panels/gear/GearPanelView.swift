import AppKit
import LanternaCore

/// The gear panel: the glass layer with the rows drawn on top. Paints `GearPanelModel`; the model decides everything
/// else. Port of `GearPanel::draw` in `windows/src/panels/gear/gear_panel.rs`. Built on first open, never at launch.
final class GearPanelView: GlassPanelView {
    let content: GearContentView

    var model: GearPanelModel {
        get { content.model }
        set { content.model = newValue }
    }

    /// What the user did: a choice, a page change or a request to close.
    var onOutcome: ((GearOutcome) -> Void)? {
        get { content.onOutcome }
        set { content.onOutcome = newValue }
    }

    /// The state a page is rebuilt from, asked when a click or a key opens or leaves a page.
    var state: (() -> MenuState)? {
        get { content.state }
        set { content.state = newValue }
    }

    init(model: GearPanelModel) {
        let content = GearContentView(model: model)
        self.content = content
        super.init(content: content, accessibilityLabel: Strings.settingsTitle, radius: Theme.gearRadius)
        // The panel is a list of choices, like a menu.
        setAccessibilityRole(.menu)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// A key while the panel is open (it reacts through the model, not as a responder).
    func handle(key: GearKey) {
        guard let state = content.state?() else { return }
        content.apply(content.model.key(key, state))
    }

    func reset(model: GearPanelModel) {
        content.model = model
        setAccessibilityLabel(Strings.settingsTitle)
        content.needsDisplay = true
        content.refreshAccessibility()
    }

    /// The state changed under the panel: the rows are rebuilt. Returns what changed.
    @discardableResult
    func update(state: MenuState) -> GearRefresh {
        let result = content.model.refresh(state)
        setAccessibilityLabel(Strings.settingsTitle)
        if result != .unchanged {
            content.needsDisplay = true
            // A switch that flipped is an `.updated` refresh: its value is read again too.
            content.refreshAccessibility()
        }
        return result
    }

    func setSize(width: CGFloat, maxHeight: CGFloat) {
        content.model.width = width
        content.model.setMaxHeight(maxHeight)
        content.needsDisplay = true
    }
}

/// The painted part of the panel, its pointer events and its accessibility elements.
final class GearContentView: PaintedPanelContentView<GearPanelModel> {
    var onOutcome: ((GearOutcome) -> Void)?
    var state: (() -> MenuState)?
    private var elements: [ActionAccessibilityElement] = []

    /// Passes a click's or key's outcome on; a page change redraws and tells assistive technology.
    func apply(_ outcome: GearOutcome) {
        needsDisplay = true
        if outcome == .navigated { refreshAccessibility() }
        if outcome != .none { onOutcome?(outcome) }
    }

    // MARK: Pointer

    override func pointerWillPress() { model.focusVisible = false }

    override func activate(_ part: GearPart) {
        guard let state = state?() else { return }
        apply(model.click(part, state))
    }

    override var refreshesAccessibilityAfterScroll: Bool { true }

    // MARK: Accessibility

    override func accessibilityChildren() -> [Any]? {
        var out: [ActionAccessibilityElement] = []
        if let rect = model.backRect {
            let back = panelElement(role: .button, label: Strings.text(.gearBack), rect: rect, value: model.title) { [weak self] in
                self?.activate(.back)
            }
            back.setAccessibilityFocused(model.focus == .back && model.focusVisible)
            out.append(back)
        }
        for (i, item) in model.items.enumerated() where !item.isDivider {
            let visible = model.visibleItemRect(i)
            let label = item.valueText.map { Strings.format(.accTime, ["label": item.label, "time": $0]) } ?? item.label
            // A switch says on or off, like the toggles of the bar; a choice among others says it is selected.
            var value: Any? = item.valueText
            if item.isSwitch { value = item.checkedState == true ? 1 : 0 }
            let row = panelElement(
                role: item.isSwitch ? .checkBox : .menuItem, label: label, rect: visible ?? model.itemRect(i), value: value,
                enabled: item.enabled, press: item.isInteractive ? { [weak self] in self?.activate(.item(i)) } : nil)
            if !item.isSwitch, let checked = item.checkedState { row.setAccessibilitySelected(checked) }
            if item.target != nil { row.setAccessibilityExpanded(false) }
            if visible == nil { row.setAccessibilityFrame(.zero) }
            out.append(row)
        }
        elements = out
        return out
    }

    // MARK: Drawing

    private func highlight(_ part: GearPart) -> NSColor? {
        PanelPaint.highlight(pressed: model.pressed == part, hovered: model.hot == part)
    }

    private var rowFont: NSFont { .systemFont(ofSize: Theme.fontBody, weight: .regular) }
    private var titleFont: NSFont { .systemFont(ofSize: Theme.fontBody, weight: .medium) }

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let hairline = Theme.hairline(scale: window?.backingScaleFactor ?? 2)
        let radius = GearPanelModel.rowRadius
        if let back = model.backRect {
            if let bg = highlight(.back) { PanelPaint.fill(ctx, back, radius: radius, bg) }
            PanelPaint.symbol(.chevronLeft, in: CGRect(x: back.minX + 8, y: back.minY, width: 24, height: back.height))
            if let title = model.title {
                PanelPaint.text(
                    title, in: CGRect(x: back.minX + 38, y: back.minY, width: max(back.width - 46, 0), height: back.height),
                    font: titleFont, color: Theme.text, alignment: .left)
            }
            if model.focusVisible, model.focus == .back { PanelPaint.focus(ctx, back, radius: radius) }
            PanelPaint.fill(ctx, CGRect(x: 0, y: back.maxY, width: model.width, height: hairline), radius: 0, Theme.buttonBorder)
        }
        ctx.saveGState()
        ctx.clip(to: CGRect(x: 0, y: model.viewTop, width: model.width, height: model.viewportHeight))
        drawItems(ctx, radius: radius, hairline: hairline)
        ctx.restoreGState()
        if model.maxScroll > 0, model.viewportHeight > 0 {
            PanelPaint.scrollThumb(
                ctx, x: model.width - 6, top: model.viewTop, viewport: model.viewportHeight, offset: model.scroll,
                maximum: model.maxScroll, minimumHeight: min(12, model.viewportHeight))
        }
    }

    private func drawItems(_ ctx: CGContext, radius: CGFloat, hairline: CGFloat) {
        for i in model.visibleRange {
            let item = model.items[i]
            let r = model.itemRect(i)
            if item.isDivider {
                PanelPaint.fill(ctx, CGRect(x: Theme.gearPad, y: r.midY - hairline / 2, width: r.width, height: hairline), radius: 0, Theme.buttonBorder)
                continue
            }
            if item.enabled, let bg = highlight(.item(i)) { PanelPaint.fill(ctx, r, radius: radius, bg) }
            let textColor = item.enabled ? Theme.text : Theme.iconDisabled
            let iconColor = item.enabled ? Theme.icon : Theme.iconDisabled
            switch item.kind {
            case .page(let target, let value):
                let labelX: CGFloat
                if let icon = target.icon {
                    drawIcon(icon, size: Theme.barIconSize, in: CGRect(x: r.minX + 10, y: r.minY, width: Theme.barIconSize, height: r.height), color: iconColor)
                    labelX = r.minX + 44
                } else {
                    labelX = r.minX + 42
                }
                let chevronX = r.maxX - 8 - Theme.iconSize
                drawIcon(.chevronRight, size: Theme.iconSize, in: CGRect(x: chevronX, y: r.minY, width: Theme.iconSize, height: r.height), color: iconColor)
                let valueW = value.isEmpty ? 0 : min(ceil((value as NSString).size(withAttributes: [.font: rowFont]).width), 124)
                if valueW > 0 {
                    PanelPaint.text(
                        value, in: CGRect(x: chevronX - 4 - valueW, y: r.minY, width: valueW, height: r.height), font: rowFont,
                        color: item.enabled ? Theme.textDim : Theme.iconDisabled, alignment: .right)
                }
                let labelRight = valueW > 0 ? chevronX - 4 - valueW - 8 : chevronX - 8
                PanelPaint.text(
                    item.label, in: CGRect(x: labelX, y: r.minY, width: max(labelRight - labelX, 0), height: r.height), font: rowFont,
                    color: textColor, alignment: .left)
            case .action(let action, _, let checked):
                let slot = CGRect(x: r.minX + 10, y: r.minY, width: Theme.barIconSize, height: r.height)
                if checked {
                    drawIcon(.check, size: Theme.panelIconSize, in: slot, color: Theme.warm)
                } else if action == .loadSubtitles {
                    drawIcon(.folder, size: Theme.panelIconSize, in: slot, color: iconColor)
                } else if action == .speechToggle {
                    drawIcon(.closedCaption, size: Theme.panelIconSize, in: slot, color: iconColor)
                }
                PanelPaint.text(
                    item.label, in: CGRect(x: r.minX + 42, y: r.minY, width: max(r.width - 52, 0), height: r.height), font: rowFont,
                    color: textColor, alignment: .left)
            case .divider: break
            }
            if model.focusVisible, model.focus == .item(i) { PanelPaint.focus(ctx, r, radius: radius) }
        }
    }

    /// Draws `icon` centred in `rect` at `size`, in `color`.
    private func drawIcon(_ icon: MaterialIcon, size: CGFloat, in rect: CGRect, color: NSColor) {
        let image = IconArt.image(icon, size: size, color: color)
        let target = CGRect(x: rect.midX - size / 2, y: rect.midY - size / 2, width: size, height: size)
        image.draw(in: target, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
    }
}
