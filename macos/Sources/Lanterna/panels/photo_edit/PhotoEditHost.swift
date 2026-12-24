import AppKit
import LanternaCore

/// What the core's editor asks of the app: the height of its notes, a place to run its requests, and a call when the
/// player has answered. It is used from the threads of the core too, so it only passes things on.
final class PhotoEditHost: PhotoEditorHost, @unchecked Sendable {
    /// Set once, before anything of the editor is used.
    weak var editor: PhotoEditor?
    private weak var player: PlayerController?
    private let onHeard: () -> Void

    /// `onHeard` runs on the main thread: the answers of the player wait.
    init(player: PlayerController, onHeard: @escaping () -> Void) {
        self.player = player
        self.onHeard = onHeard
    }

    func noteHeight(text: String, width: Double) -> Double {
        Double(PhotoEditText.noteHeight(text, width: CGFloat(width)))
    }

    func onRequests() {
        // Held until they ran: the last request of an editor that closes goes out after the app let go of it.
        guard let editor else { return }
        player?.run("photo editor") { _ in editor.runRequests() }
    }

    func onNews() {
        DispatchQueue.main.async { [self] in onHeard() }
    }
}
