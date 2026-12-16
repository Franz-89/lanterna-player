import AppKit
import CMpv

/// Everything below is only for the prototype's checks (`--capture-dir`, `--input-test`, ...).
extension AppDelegate {
    /// Describes what mpv added to the window: subviews, sublayers, title and frame changes.
    func reportViews() {
        DispatchQueue.main.async {
            let w = self.window!
            log("REPORT window title='\(w.title)' frame=\(w.frame) contentView subviews=\(w.contentView!.subviews.map { String(describing: type(of: $0)) })")
            if let v = self.widView {
                log("REPORT wid view subviews=\(v.subviews.map { String(describing: type(of: $0)) }) sublayers=\((v.layer?.sublayers ?? []).map { String(describing: type(of: $0)) }) layer=\(String(describing: v.layer.map { type(of: $0) }))")
                for s in v.subviews { log("REPORT   mpv subview \(type(of: s)) frame=\(s.frame) hitTest(centre)=\(String(describing: s.hitTest(NSPoint(x: s.frame.midX, y: s.frame.midY)).map { type(of: $0) }))") }
            }
            log("REPORT screen maxEDR=\(NSScreen.main?.maximumExtendedDynamicRangeColorComponentValue ?? 0) maxPotentialEDR=\(NSScreen.main?.maximumPotentialExtendedDynamicRangeColorComponentValue ?? 0)")
        }
        guard options.captureDir != nil || options.inputTest else { return }
        DispatchQueue.global().async {
            guard let m = self.mpv else { return }
            for p in ["current-vo", "gpu-context", "hwdec-current", "video-params/gamma", "video-params/primaries", "video-params/colormatrix", "video-target-params/gamma", "video-target-params/primaries", "target-colorspace-hint", "target-trc", "target-prim", "tone-mapping", "hdr-compute-peak"] {
                log("MPVPROP \(p) = \(m.property(p) ?? "<nil>")")
            }
        }
    }

    private func capture(_ name: String) {
        guard let dir = options.captureDir else { return }
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        var id = 0
        DispatchQueue.main.sync { id = self.window.windowNumber; log("CAPTURE window frame=\(self.window.frame) active=\(self.window.isKeyWindow) fs=\(self.window.styleMask.contains(.fullScreen))") }
        let path = "\(dir)/\(options.mode.rawValue)-\(name).png"
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
        p.arguments = ["-l", "\(id)", "-o", "-x", path]
        try? p.run()
        p.waitUntilExit()
        log("CAPTURE \(path) status=\(p.terminationStatus)")
    }

    func runTests() {
        sleep(1)
        capture("base")
        if options.inputTest { inputTest() }
        if options.resizeTest {
            // Live resize: 2 s of 120 small frame changes, shrinking toward 55 % x 60 % of the start size.
            let start = DispatchQueue.main.sync { self.window.frame }
            for step in 1...120 {
                DispatchQueue.main.asyncAfter(deadline: .now() + Double(step) / 60) {
                    let t = Double(step) / 120
                    let w = start.width * (1 - 0.45 * t), h = start.height * (1 - 0.4 * t)
                    self.window.setFrame(NSRect(x: start.minX, y: start.maxY - h, width: w, height: h), display: true, animate: false)
                }
            }
            for i in 0..<4 { usleep(400_000); capture("resize\(i)") }
            sleep(1)
            capture("resized")
        }
        if options.fullscreenTest {
            DispatchQueue.main.async { self.window.toggleFullScreen(nil) }
            sleep(3)
            capture("fullscreen")
            DispatchQueue.main.async { self.window.toggleFullScreen(nil) }
            sleep(3)
            capture("windowed")
        }
        DispatchQueue.main.async {
            log("INPUT SUMMARY rootMouse=\(InputLog.rootMouse) windowKeys=\(InputLog.windowKeys) buttonClicks=\(InputLog.buttonClicks)")
            self.finish()
        }
    }

    private func inputTest() {
        var centre = CGPoint.zero, button = CGPoint.zero
        DispatchQueue.main.sync {
            let w = self.window!
            let frameView = w.contentView!.superview!
            let c = NSPoint(x: w.contentView!.bounds.midX, y: w.contentView!.bounds.midY)
            log("INPUT hitTest(window centre) -> \(String(describing: frameView.hitTest(frameView.convert(c, from: w.contentView)).map { type(of: $0) }))")
            let screenH = NSScreen.screens[0].frame.height
            let f = w.frame
            centre = CGPoint(x: f.midX, y: screenH - f.midY)
            if let bar = w.contentView!.subviews.first(where: { $0 is ControlBar }), let b = bar.subviews.first?.subviews.first {
                let r = b.convert(b.bounds, to: nil)
                let sr = w.convertToScreen(r)
                log("INPUT hitTest(first bar button centre) -> \(String(describing: frameView.hitTest(frameView.convert(NSPoint(x: r.midX, y: r.midY), from: nil)).map { type(of: $0) }))")
                button = CGPoint(x: sr.midX, y: screenH - sr.midY)
            }
            log("INPUT AXIsProcessTrusted=\(AXIsProcessTrusted())")
        }
        func click(_ p: CGPoint) {
            for type in [CGEventType.leftMouseDown, .leftMouseUp] {
                CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: p, mouseButton: .left)?.post(tap: .cghidEventTap)
                usleep(80_000)
            }
        }
        click(centre); usleep(300_000)
        click(button); usleep(300_000)
        for down in [true, false] {
            CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: down)?.post(tap: .cghidEventTap)
            usleep(80_000)
        }
        usleep(300_000)
        // CGEvent posting needs the Accessibility permission, so also feed events through the window's own
        // dispatch (the same hitTest and responder path real events take).
        DispatchQueue.main.sync {
            let w = self.window!
            let p = NSPoint(x: w.frame.width / 2, y: w.frame.height / 2)
            for t in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                if let e = NSEvent.mouseEvent(with: t, location: p, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: w.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) { w.sendEvent(e) }
            }
            if let e = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: w.windowNumber, context: nil, characters: "a", charactersIgnoringModifiers: "a", isARepeat: false, keyCode: 0) { w.sendEvent(e) }
        }
    }
}
