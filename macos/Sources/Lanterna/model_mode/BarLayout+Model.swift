import CoreGraphics

extension BarLayout {
    /// The bar of a 3D model: previous and next, then reset view, turntable and wireframe, then fullscreen. It is only as wide
    /// as its controls (the caller centres it). The controls go as the bar narrows: wireframe, turntable, reset
    /// view, then previous and next together. Fullscreen stays. The information button of a model goes between
    /// wireframe and fullscreen: it has its own entry in `rightItems` when it exists.
    static func modelLayout(_ p: BarLayoutParams) -> (width: CGFloat, frames: [BarItem: CGRect]) {
        let cy = p.mode.height / 2
        let pad = Theme.barPad, btn = Theme.buttonSize, btnGap = Theme.barButtonGap, groupGap = Theme.barGroupGap

        var showWireframe = true, showTurntable = true, showReset = true, showSkip = true

        /// The controls of the view and the window, left to right, as far as they are shown.
        func rightItems() -> [BarItem] {
            var items: [BarItem] = []
            if showReset { items.append(.resetView) }
            if showTurntable { items.append(.turntable) }
            if showWireframe { items.append(.wireframe) }
            items.append(.fullscreen)
            return items
        }
        func requiredNow() -> CGFloat {
            let count = CGFloat(rightItems().count)
            let right = count * btn + (count - 1) * btnGap
            let left = showSkip ? 2 * btn + btnGap + groupGap : 0
            return pad + left + right + pad
        }
        func fits() -> Bool { requiredNow() <= p.width + 0.01 }
        if showWireframe && !fits() { showWireframe = false }
        if showTurntable && !fits() { showTurntable = false }
        if showReset && !fits() { showReset = false }
        if showSkip && !fits() { showSkip = false }

        func box(_ x: CGFloat) -> CGRect { CGRect(x: x, y: cy - btn / 2, width: btn, height: btn) }
        var out: [BarItem: CGRect] = [:]
        var x = pad
        if showSkip {
            out[.previous] = box(x)
            x += btn + btnGap
            out[.next] = box(x)
            x += btn + groupGap
        }
        for item in rightItems() {
            out[item] = box(x)
            x += btn + btnGap
        }
        return (min(requiredNow(), p.width), out)
    }
}
