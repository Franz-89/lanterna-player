import Foundation

/// Brings the player up on a background thread from the first line of `main`, in parallel with AppKit's
/// own start: libmpv is loaded and initialised, the renderer is attached and the first file is opened
/// before the window exists. The main thread only picks the result up (`whenReady`).
final class Startup: @unchecked Sendable {
    struct Ready {
        let controller: PlayerController
        let renderer: any VideoRenderer
        /// Set when the first file could not be opened; the player itself is fine.
        let openError: Error?
    }

    private var outcome: Result<Ready, Error>?
    private var handler: ((Result<Ready, Error>) -> Void)?

    /// Starts the work. `files` are opened as soon as the renderer is attached: one file as itself, several as a playlist.
    func begin(files: [String]) {
        Thread.detachNewThread { [self] in
            let result = Result<Ready, Error> {
                let controller = try PlayerController()
                Timing.mark("playerCreated")
                let renderer = makeVideoRenderer()
                try renderer.attach(player: controller.player!)
                Timing.mark("rendererAttached")
                var openError: Error?
                if !files.isEmpty {
                    Timing.mark("open")
                    do { try controller.open(files) } catch { openError = error }
                }
                return Ready(controller: controller, renderer: renderer, openError: openError)
            }
            DispatchQueue.main.async { self.finish(result) }
        }
    }

    /// Calls `handler` on the main thread once the player is up (at once if it already is).
    func whenReady(_ handler: @escaping (Result<Ready, Error>) -> Void) {
        if let outcome {
            handler(outcome)
        } else {
            self.handler = handler
        }
    }

    private func finish(_ result: Result<Ready, Error>) {
        outcome = result
        handler?(result)
        handler = nil
    }
}
