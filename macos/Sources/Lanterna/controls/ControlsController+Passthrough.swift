import AppKit
import LanternaCore

extension ControlsController {
    /// The audio goes to a receiver as an encoded bitstream: the player has no volume to change, the receiver
    /// has it. Never true while a TV is cast to (its volume is the one in use).
    var passthroughActive: Bool { state.audioPassthrough }

    /// Tells the user where the volume is when the audio goes to a receiver. Returns whether it did, in which case
    /// the caller must not change the volume or the mute.
    @discardableResult
    func passthroughVolumeNotice() -> Bool {
        guard passthroughActive else { return false }
        // A drag repeats it for every move: the screen reader says it once, at the press.
        osd(Strings.text(.volumePassthrough), announce: !volumeDragging)
        return true
    }
}
