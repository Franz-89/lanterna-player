import LanternaCore

/// The icons of the photo editor.
enum PhotoEditIcons {
    /// The icon of `icon`: one of those the app has, until the editor has a set of its own.
    static func symbol(_ icon: EditorIcon) -> MaterialIcon {
        switch icon {
        case .crop: .fullscreen
        case .light: .bedtime
        case .color: .motionPhotosOn
        case .curves: .graphicEq
        case .effects: .deployedCode
        case .turnLeft: .replay
        case .turnRight: .rotateRight
        case .mirror: .rotation3d
        case .undo: .chevronLeft
        case .redo: .chevronRight
        case .reset: .centerFocusStrong
        case .compare: .slideshow
        }
    }
}
