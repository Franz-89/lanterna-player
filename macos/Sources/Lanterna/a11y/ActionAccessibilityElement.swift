import AppKit

/// An accessibility stand-in for a part of a view that is drawn rather than made of views. It can be pressed when it
/// has a `press` action.
final class ActionAccessibilityElement: NSAccessibilityElement {
    var press: (() -> Void)?
    /// Report a successful press even when there is no action (the element stands for something that is always
    /// pressable).
    var alwaysReportsPress = false

    override func accessibilityPerformPress() -> Bool {
        press?()
        return alwaysReportsPress || press != nil
    }
}

extension NSView {
    /// A rectangle of this (flipped) view in screen coordinates. The accessibility frame in parent space does not know
    /// about flipped views and would put every element mirrored top to bottom.
    func screenFrame(of rect: CGRect) -> CGRect {
        let inWindow = convert(rect, to: nil)
        return window?.convertToScreen(inWindow) ?? inWindow
    }

    /// A stand-in for the part of this view in `rect` (view coordinates), pressable when `press` is given.
    func panelElement(
        role: NSAccessibility.Role, label: String, rect: CGRect, value: Any? = nil, enabled: Bool = true,
        press: (() -> Void)? = nil
    ) -> ActionAccessibilityElement {
        let element = ActionAccessibilityElement()
        element.setAccessibilityParent(self)
        element.setAccessibilityFrame(screenFrame(of: rect))
        element.setAccessibilityRole(role)
        element.setAccessibilityLabel(label)
        element.setAccessibilityValue(value)
        element.setAccessibilityEnabled(enabled)
        element.press = press
        return element
    }
}
