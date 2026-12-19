import AppKit

/// Puts `panel` in an offscreen titled window, where the real panel sits: 12 from the top and right edges of a
/// 1000 by 800 content area, 360 by 776. Returns the window (keep it alive for the test) and the laid out panel.
@MainActor
func mountTestPanel<View: NSView>(_ panel: View) -> (NSWindow, View) {
    _ = NSApplication.shared
    let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 1000, height: 800), styleMask: [.titled], backing: .buffered, defer: true)
    panel.frame = NSRect(x: 628, y: 12, width: 360, height: 776)
    window.contentView!.addSubview(panel)
    panel.layoutSubtreeIfNeeded()
    return (window, panel)
}

/// Installs a recorder on the outcome callback of `panel` and returns what it has seen so far when called.
@MainActor
func recordPanelOutcomes<Panel: NSView, Outcome>(
    of panel: Panel, _ callback: ReferenceWritableKeyPath<Panel, ((Outcome) -> Void)?>
) -> () -> [Outcome] {
    var seen: [Outcome] = []
    panel[keyPath: callback] = { seen.append($0) }
    return { seen }
}
