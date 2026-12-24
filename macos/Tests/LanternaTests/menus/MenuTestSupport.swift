import LanternaCore
@testable import Lanterna

extension MenuFacts {
    /// Nothing open unless said otherwise.
    init(
        hasMedia: Bool = false, is360: Bool = false, pip: Bool = false, profile: MediaProfile = defaultMediaProfile(),
        playlistCount: UInt32 = 0, passthrough: Bool = false
    ) {
        self.init(
            hasMedia: hasMedia, loading: false, profile: profile, is360: is360, canLevel: false, pip: pip, casting: false,
            transcriptAvailable: false, transcriptOpen: false, address: false,
            playlistCount: playlistCount, hasPrevious: false, hasNext: false, slideshow: false, canMotion: false, model: nil, canRepeatAb: false,
            chapterCount: 0, audioCount: 0, passthrough: passthrough, muted: false)
    }
}

extension MenuEntry {
    var title: String? {
        switch self {
        case .item(_, let title, _, _, _, _, _), .submenu(let title, _, _): title
        case .separator: nil
        }
    }
}

extension MenuModel {
    /// The Playback menu inside the right-click menu.
    static func playback(_ state: MenuState) -> [MenuEntry] {
        for case .submenu(Strings.playbackMenu, _, let items) in contextMenu(state) { return items }
        return []
    }
}
