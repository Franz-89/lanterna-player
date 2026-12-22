import AppKit

extension ControlsController {
    // MARK: Keyboard focus over the bar

    /// Tab and Shift+Tab: the keyboard moves to the next control of the bar (the first when it was nowhere).
    func moveBarFocus(backwards: Bool) {
        guard hasMedia, view.isShown || !view.visiblePrompts.isEmpty else { return }
        // The bar's controls, then the buttons over the video.
        let order = (view.isShown ? bar.focusOrder() : []) + view.visiblePrompts
        guard !order.isEmpty else { return }
        let current = (bar.focused ?? focusedPrompt).flatMap { order.firstIndex(of: $0) }
        let next: Int
        switch (current, backwards) {
        case (nil, false): next = 0
        case (nil, true): next = order.count - 1
        case (let i?, false): next = (i + 1) % order.count
        case (let i?, true): next = (i + order.count - 1) % order.count
        }
        setBarFocus(order[next])
    }

    /// The button over the video the keyboard is on, if any.
    var focusedPrompt: PromptButtonView? { view.visiblePrompts.first { $0.isFocused } }

    /// The keyboard is on a control of the bar or on a button over the video.
    var hasKeyboardFocus: Bool { bar.focused != nil || focusedPrompt != nil }

    /// The control the keyboard is on, if any: where a menu from the keyboard opens.
    var keyboardFocusView: NSView? { bar.focused ?? focusedPrompt }

    func setBarFocus(_ control: NSView?) {
        let prompt = control as? PromptButtonView
        bar.setFocus(prompt == nil ? control : nil)
        for button in [view.skipPrompt, view.nextPrompt] { button.isFocused = button === prompt }
        hideBarTooltip()
        NSAccessibility.post(element: control ?? bar, notification: .focusedUIElementChanged)
    }

    func clearBarFocus() {
        guard hasKeyboardFocus else { return }
        setBarFocus(nil)
    }

    /// Space and Return while the keyboard is on a control.
    func activateBarFocus() {
        keyboardActivation = true
        if let prompt = focusedPrompt { prompt.press() } else { bar.activateFocused() }
        keyboardActivation = false
    }

    /// A button over the video went away or was hidden: its focus and pointer state go with it.
    func promptFocusLost() {
        for button in [view.skipPrompt, view.nextPrompt] where button.isHidden {
            button.isFocused = false
            button.setHot(false)
        }
        NSAccessibility.post(element: view, notification: .layoutChanged)
    }

    /// The focus left a control that went away (the file closed, the control was disabled).
    func reconcileBarFocus() {
        guard let focused = bar.focused, !bar.isFocusable(focused) || !view.isShown || !hasMedia else { return }
        clearBarFocus()
    }

    /// The volume steps of the arrows while the keyboard is on the speaker or the volume slider: Left and Down
    /// lower, Right and Up raise, by the volume step; Home, End and the page keys also work on the slider.
    /// Home and End jump once: a held key (`repeating`) does nothing more, so End does not go from 100 to the boost.
    /// Returns the new volume and whether it unmutes, or `nil` when the key is not a volume key here.
    static func volumeFocusKey(
        on control: NSView?, bar: BottomBarView, keyCode: UInt16, repeating: Bool = false, shift: Bool, current: Double, maximum: Double, step: Double
    ) -> (volume: Double, unmute: Bool)? {
        guard !shift, control === bar.mute || control === bar.volume else { return nil }
        let clamp = { (value: Double) in min(max(value, 0), maximum) }
        if control === bar.volume {
            switch keyCode {
            case 115 where repeating, 119 where repeating: return nil
            case 115: return (0, false)
            case 119: let target = clamp(current < 100 ? 100 : maximum); return (target, target > 0)
            case 116: return (clamp(current + 10), true)
            case 121: return (clamp(current - 10), false)
            default: break
            }
        }
        switch keyCode {
        case KeyMap.left, KeyMap.down: return (clamp(current - step), false)
        case KeyMap.right, KeyMap.up: return (clamp(current + step), true)
        default: return nil
        }
    }
}
