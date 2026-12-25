import AppKit
import LanternaCore

/// The decisions of the file conversion on the Mac's side, apart from the windows and the session.
enum ConvertRules {
    /// What a request to quit or to close the window does.
    enum CloseStep: Equatable {
        case close
        /// The question is already on screen.
        case wait
        case ask
    }

    static func closeStep(busy: Bool, agreed: Bool, asking: Bool) -> CloseStep {
        guard busy, !agreed else { return .close }
        return asking ? .wait : .ask
    }

    /// The progress of a batch as assistive technology hears it, in whole percents.
    static func percent(_ share: Double) -> Int { Int((share * 100).rounded(.down)) }

    /// What of `rect` is seen in `viewport`, which scrolls up and down: nothing of its height, on the edge it left by,
    /// when it is all out of sight.
    static func seen(_ rect: CGRect, in viewport: CGRect) -> CGRect {
        func inside(_ y: CGFloat) -> CGFloat { min(max(y, viewport.minY), viewport.maxY) }
        let top = inside(rect.minY)
        return CGRect(x: rect.minX, y: top, width: rect.width, height: inside(rect.maxY) - top)
    }

    /// Where the closing notice of a batch goes.
    enum NoticePlace: Equatable {
        /// The open panel shows it: it is only read aloud.
        case spoken
        /// The open panel shows and announces it itself.
        case shown
        /// A message over the window, with the warning mark when `warning`.
        case message(warning: Bool)
    }

    static func place(of notice: ConvertNotice, panelShowing: Bool) -> NoticePlace {
        if panelShowing { return notice.cannotWrite ? .shown : .spoken }
        return .message(warning: notice.problem)
    }

    /// What "Show in folder" shows.
    enum Reveal: Equatable {
        /// The file, selected in its folder.
        case file(String)
        /// The nearest folder that is still there.
        case folder(String)
    }

    /// What can be shown of the new file `file`; it asks the disk.
    static func revealTarget(_ file: String, exists: (String) -> Bool, isFolder: (String) -> Bool) -> Reveal? {
        if exists(file) { return .file(file) }
        var folder = file as NSString
        while folder.length > 1 {
            folder = folder.deletingLastPathComponent as NSString
            if isFolder(folder as String) { return .folder(folder as String) }
        }
        return nil
    }

    /// The key of the panel for a key press with no Command, Control or Option; `nil` for the ones it leaves alone.
    static func key(keyCode: UInt16, shift: Bool) -> ConvertKey? {
        switch keyCode {
        case 48: shift ? .backTab : .tab
        case 123: .left
        case 124: .right
        case 125: .down
        case 126: .up
        case 49, KeyMap.returnKey, KeyMap.keypadEnter: .activate
        case 53: .escape
        case 116: .pageUp
        case 121: .pageDown
        case 115: .home
        case 119: .end
        default: nil
        }
    }

    /// The file types of the picker of files to add, in order: all that can be converted (the default), one per kind,
    /// then every file.
    static func filters(_ formats: [KindFormats] = convertInputFormats()) -> [MediaFiles.Filter] {
        let perKind = formats.map {
            MediaFiles.Filter(title: MediaFiles.title(of: $0), contentTypes: MediaFiles.contentTypes(of: $0))
        }
        let every = MediaFiles.Filter(title: Strings.mediaFiles, contentTypes: perKind.flatMap(\.contentTypes))
        return [every] + perKind + [MediaFiles.Filter(title: Strings.allFiles, contentTypes: [])]
    }
}
