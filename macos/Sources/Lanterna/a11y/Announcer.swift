import AppKit

/// Speaks the on-screen messages (the pill at the top of the video) to VoiceOver. Windows raises UIA notifications
/// for them; on the Mac the announcement is the only way a message reaches someone who cannot see it.
enum Announcer {
    /// Replaces the delivery for tests (nothing is spoken then).
    nonisolated(unsafe) static var sink: ((String) -> Void)?

    /// `text` with medium priority: it waits for what VoiceOver is saying instead of cutting it off.
    static func say(_ text: String, from element: Any?) {
        if let sink { return sink(text) }
        guard let element else { return }
        NSAccessibility.post(
            element: element, notification: .announcementRequested,
            userInfo: [
                .announcement: text,
                .priority: NSAccessibilityPriorityLevel.medium.rawValue,
            ])
    }
}
