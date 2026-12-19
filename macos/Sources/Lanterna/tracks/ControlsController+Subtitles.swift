import AppKit
import LanternaCore

extension ControlsController {
    // MARK: Subtitles menu

    func showSubtitleMenu(from anchor: NSView) {
        let menu = NSMenu()
        let tracks = info?.tracks.filter { $0.kind == .subtitle } ?? []
        if tracks.isEmpty {
            let none = menu.addItem(withTitle: Strings.noSubtitles, action: nil, keyEquivalent: "")
            none.isEnabled = false
        } else {
            let off = menu.addItem(withTitle: Strings.subtitlesNone, action: #selector(pickSubtitle(_:)), keyEquivalent: "")
            off.target = self
            off.state = state.subtitleTrack == nil ? .on : .off
            menu.addItem(.separator())
            for track in tracks {
                let item = menu.addItem(
                    withTitle: Strings.trackLabel(title: track.title, lang: track.lang, id: track.id),
                    action: #selector(pickSubtitle(_:)), keyEquivalent: "")
                item.target = self
                item.representedObject = NSNumber(value: track.id)
                item.state = state.subtitleTrack == track.id ? .on : .off
            }
        }
        // Opens above the button so the bar stays in view.
        let origin = NSPoint(x: 0, y: anchor.bounds.maxY + menu.size.height + 6)
        menuOpen = true
        reschedule()
        menu.popUp(positioning: nil, at: origin, in: anchor)
        menuOpen = false
        activity()
    }

    @objc private func pickSubtitle(_ sender: NSMenuItem) {
        let id = (sender.representedObject as? NSNumber)?.int64Value
        player?.selectSubtitle(id)
        if let id, let track = info?.tracks.first(where: { $0.id == id }) {
            osd(Strings.subtitleTrack(Strings.trackLabel(title: track.title, lang: track.lang, id: id)))
        } else {
            osd(Strings.subtitlesOff)
        }
    }
}
