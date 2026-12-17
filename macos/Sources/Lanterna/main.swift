import AppKit

Timing.initOrigin()

let arguments = Geometry.parseArguments(CommandLine.arguments)
Timing.detailed = arguments.measure
Timing.mark("main")
Prewarm.start()
let startup = Startup()
startup.begin(file: arguments.file)

let app = NSApplication.shared
Timing.mark("appShared")
let delegate = AppDelegate(initialFile: arguments.file, measure: arguments.measure, startup: startup)
app.delegate = delegate
app.setActivationPolicy(.regular)
InterfaceLanguage.applyAtLaunch()
delegate.prepare()
app.run()
