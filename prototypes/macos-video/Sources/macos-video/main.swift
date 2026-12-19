import AppKit

Timing.initOrigin()
guard let options = Options.parse() else {
    log(Options.usage)
    exit(2)
}
let app = NSApplication.shared
app.setActivationPolicy(.regular)
let delegate = AppDelegate(options: options)
app.delegate = delegate
app.run()
