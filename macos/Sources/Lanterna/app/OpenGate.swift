/// How many files were handed to the player and have not reported yet. While any is pending the menus grey the entries
/// that need a settled file. The rule of the Linux app: every open adds one; a request that was refused or failed and a
/// playback error each settle one, never below zero, so an event that belongs to no request (an error of a playlist
/// item while nothing is being opened) changes nothing. A file that loaded settles all: an open replaced before its
/// file loaded never reports, and would leave the menus grey for good.
/// No path is compared: a folder, a symlink or a preview that plays another file settles its request like any other.
struct OpenGate: Equatable {
    private(set) var pending = 0

    var isLoading: Bool { pending > 0 }

    /// The requests that have not reached the player yet.
    private(set) var unsent = 0

    /// A file was asked for.
    mutating func began() {
        pending += 1
        unsent += 1
    }

    /// A request reached the player, or was refused without reaching it.
    mutating func sent() { unsent = max(unsent - 1, 0) }

    /// The player could not open what reached it. Trying made it give up on what it was preparing (a Blender file),
    /// which then never reports: only the requests still on their way are waited for.
    mutating func refusedByPlayer() { pending = min(pending, unsent) }

    /// An open was refused or failed, or playback failed.
    mutating func settled() { pending = max(pending - 1, 0) }

    /// A file loaded.
    mutating func loaded() { pending = 0 }
}
