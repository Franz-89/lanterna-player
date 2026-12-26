import AppKit
import LanternaCore

extension ControlsController {
    // MARK: Keyboard focus over the bar

    /// Tab and Shift+Tab: the keyboard moves to the next control of the bar (the first when it was nowhere).
    func moveBarFocus(backwards: Bool) {
        guard hasMedia, view.isShown || !view.visiblePrompts.isEmpty else { return }
        // The bar's controls, then the buttons over the video.
        let order = (view.isShown ? bar.focusOrder() : []) + view.visiblePrompts
        guard !order.isEmpty else { return }
        let current = (bar.focused ?? focusedPrompt).flatMap { order.firstIndex(of: $0) }
        // The transcript panel is between the last stop of the player and the first.
        let pastEnd = current.map { backwards ? $0 == 0 : $0 == order.count - 1 } ?? backwards
        if pastEnd, window.audioPanel != nil {
            clearBarFocus()
            if transcript.enter(backwards: backwards) { return }
        }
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
        if control != nil, window.audioPanel != nil { transcript.blur() }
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
            let focused = button.isFocused
            button.isFocused = false
            // The focus held the controls: the idle countdown starts again.
            if focused { reschedule() }
            button.setHot(false)
        }
        NSAccessibility.post(element: view, notification: .layoutChanged)
    }

    /// The focus left a control that went away (the file closed, the control was disabled).
    func reconcileBarFocus() {
        guard let focused = bar.focused, !bar.isFocusable(focused) || !view.isShown || !hasMedia else { return }
        clearBarFocus()
        // The focus held the controls: the idle countdown starts again.
        reschedule()
    }

    /// The volume a key asks for while the keyboard is on the speaker or the volume slider (`volumeKey` of the core), or
    /// `nil` when the key is not a volume key there.
    static func volumeFocusKey(
        on control: NSView?, bar: BottomBarView, event: NSEvent, current: Double, maximum: Double, step: UInt32
    ) -> VolumeKeyChange? {
        guard let focused: VolumeControl = control === bar.mute ? .mute : control === bar.volume ? .slider : nil,
            let key = KeyMap.key(keyCode: event.keyCode, characters: nil)
        else { return nil }
        return volumeKey(
            focused: focused, key: key, mods: KeyMap.mods(event.modifierFlags), repeating: event.isARepeat, current: current,
            step: step, maximum: maximum)
    }
}
