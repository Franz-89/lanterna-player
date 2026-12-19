import AppKit
import LanternaCore

/// The content view: accepts files dropped anywhere on the window, in every state, and shows a thin
/// amber outline while a drag is over it.
final class DropView: NSView {
    var onDrop: (([URL]) -> Void)?
    private let outline = CALayer()

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.backgroundColor = Theme.background.cgColor
        outline.borderColor = Theme.warm.faded(0.5).cgColor
        outline.borderWidth = 2
        outline.cornerRadius = 12
        outline.opacity = 0
        layer?.addSublayer(outline)
        registerForDraggedTypes([.fileURL])
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Compact, the window floats over other apps: the click that would only bring Lanterna forward
    /// pauses, drags or presses a button at once.
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { (window as? PlayerWindow)?.isPip ?? false }

    override func layout() {
        super.layout()
        withoutActions { outline.frame = bounds.insetBy(dx: 8, dy: 8) }
    }

    private func files(_ info: NSDraggingInfo) -> [URL] {
        (info.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL]) ?? []
    }

    private func highlight(_ on: Bool) {
        CATransaction.begin()
        CATransaction.setAnimationDuration(Theme.hoverAnim)
        outline.opacity = on ? 1 : 0
        CATransaction.commit()
    }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        guard MediaFiles.pick(from: files(sender)) != nil else { return [] }
        highlight(true)
        return .copy
    }

    override func draggingExited(_ sender: NSDraggingInfo?) { highlight(false) }
    override func draggingEnded(_ sender: NSDraggingInfo) { highlight(false) }

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        highlight(false)
        let urls = files(sender)
        guard MediaFiles.pick(from: urls) != nil else { return false }
        onDrop?(urls)
        return true
    }
}
