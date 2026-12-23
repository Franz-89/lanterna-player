import Foundation
import LanternaCore

/// What the photo editor asks of the player. Both wait for the disk or for mpv, so they run on the command queue.
extension PlayerController {
    /// Starts an edit of the open picture; `done` runs on the main thread with what came of it.
    func beginPhotoEdit(done: @escaping (EditBegin) -> Void) {
        run("open the photo editor") { player in
            let begin = player.beginPhotoEdit()
            DispatchQueue.main.async { done(begin) }
        }
    }

    /// Ends an edit no panel was opened for.
    func endPhotoEdit() {
        run("close the photo editor") { try $0.endPhotoEdit() }
    }
}
