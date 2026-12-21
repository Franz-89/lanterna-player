import AppKit
import XCTest

@testable import Lanterna

@MainActor
final class BarLifetimeTests: XCTestCase {
    /// Windows holding the bar with its timers and accessibility closures can be closed again and again.
    func testClosingWindowsWithABarInTheMiddleOfAVolumeAnimationDoesNotCrash() {
        for _ in 0..<20 {
            let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 200), styleMask: [.titled], backing: .buffered, defer: true)
            window.isReleasedWhenClosed = false
            let bar = BottomBarView()
            bar.frame = NSRect(x: 0, y: 0, width: 560, height: 60)
            window.contentView?.addSubview(bar)
            bar.alphaValue = 1
            var model = BarModel()
            model.hasMedia = true
            model.duration = 100
            bar.apply(model)
            bar.mute.onAccessibilityFocus?()
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))
            window.close()
            bar.removeFromSuperview()
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.6))
    }
}
