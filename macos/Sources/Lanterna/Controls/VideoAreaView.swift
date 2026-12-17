import AppKit

/// The video as seen by assistive technology: one element named after the file, covering the whole window
/// under the controls. It takes no pointer; it exists only so that VoiceOver has something to say about the
/// picture (which it cannot read) and a place to start from.
final class VideoAreaView: NSView {
    /// Title of the file being played; empty when nothing is open (the element is then not exposed, and the
    /// empty state's button speaks instead).
    var title = "" {
        didSet { setAccessibilityLabel(Strings.videoArea(title: title)) }
    }
    var hasMedia = false

    func refreshLanguage() { setAccessibilityLabel(Strings.videoArea(title: title)) }

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func isAccessibilityElement() -> Bool { hasMedia }
    override func accessibilityRole() -> NSAccessibility.Role? { .group }
    override func accessibilityRoleDescription() -> String? { Strings.videoArea.lowercased() }
}
