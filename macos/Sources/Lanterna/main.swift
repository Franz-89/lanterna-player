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
#if DEBUG
// `Lanterna --debug-ask [--debug-lang=<code>]`: shows the confirmation dialogs once, to check how they look.
if CommandLine.arguments.contains("--debug-ask") {
    if let code = CommandLine.arguments.first(where: { $0.hasPrefix("--debug-lang=") })?.dropFirst("--debug-lang=".count),
        let lang = Lang.allCases.first(where: { $0.code == code })
    {
        Strings.setLanguage(lang)
    }
    DispatchQueue.main.async { DebugAsk.run() }
}
#endif
app.run()
