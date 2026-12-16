import AppKit

Timing.initOrigin()
LibMpv.warmUp()

let arguments = Geometry.parseArguments(CommandLine.arguments)
let app = NSApplication.shared
let delegate = AppDelegate(initialFile: arguments.file, measure: arguments.measure)
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
