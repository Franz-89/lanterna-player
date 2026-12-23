import LanternaCore

/// The icons of the photo editor.
enum PhotoEditIcons {
    /// The icon that core names for `icon`.
    static func symbol(_ icon: EditorIcon) -> MaterialIcon {
        switch icon {
        case .crop: .crop
        case .light: .exposure
        case .color: .palette
        case .curves: .showChart
        case .effects: .filterVintage
        case .turnLeft: .rotateLeft
        case .turnRight: .rotateRight
        case .mirror: .flip
        case .undo: .undo
        case .redo: .redo
        case .reset: .restartAlt
        case .compare: .compare
        }
    }
}
