import AppKit

Timing.initOrigin()

let arguments = Geometry.parseArguments(CommandLine.arguments)
Timing.detailed = arguments.measure
Timing.mark("main")
Prewarm.start()
let startup = Startup()
// A file that may be an Insta360 preview waits for the window: the question about its original is a sheet.
// Only a preview whose original is really there waits; an address or any other file keeps the preload.
let askFirst = arguments.file.map { Insta360FullResolution.fullResolution(for: .single($0)) != nil } ?? false
startup.begin(file: askFirst ? nil : arguments.file)

let app = NSApplication.shared
Timing.mark("appShared")
let delegate = AppDelegate(initialFile: arguments.file, measure: arguments.measure, startup: startup)
app.delegate = delegate
if askFirst, let file = arguments.file { delegate.pendingFile = .single(file) }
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
