/// How many files were handed to the player and have not reported yet. While any is pending the menus grey the entries
/// that need a settled file. The rule of the Linux app: every open adds one; a request that was refused or failed and a
/// playback error each settle one, never below zero, so an event that belongs to no request (an error of a playlist
/// item while nothing is being opened) changes nothing. A file that loaded settles all: an open replaced before its
/// file loaded never reports, and would leave the menus grey for good.
/// No path is compared: a folder, a symlink or a preview that plays another file settles its request like any other.
struct OpenGate: Equatable {
    private(set) var pending = 0

    var isLoading: Bool { pending > 0 }

    /// An open was handed to the player.
    mutating func began() { pending += 1 }

    /// An open was refused or failed, or playback failed.
    mutating func settled() { pending = max(pending - 1, 0) }

    /// A file loaded.
    mutating func loaded() { pending = 0 }
}
