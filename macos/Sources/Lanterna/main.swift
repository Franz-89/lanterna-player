import AppKit

Timing.initOrigin()

let arguments = Geometry.parseArguments(CommandLine.arguments)
Timing.detailed = arguments.measure
Timing.mark("main")
Prewarm.start()
let startup = Startup()
// A file that may be an Insta360 preview waits for the window: the question about its original is a sheet.
// Only a preview whose original is really there waits; an address or any other file keeps the preload.
let request: MediaFiles.OpenRequest? = arguments.files.count > 1 ? .playlist(arguments.files) : arguments.files.first.map { .single($0) }
let askFirst = request.map { Insta360FullResolution.fullResolution(for: $0) != nil } ?? false
startup.begin(files: askFirst ? [] : arguments.files)

let app = NSApplication.shared
Timing.mark("appShared")
let delegate = AppDelegate(initialFile: arguments.files.first, measure: arguments.measure, startup: startup)
app.delegate = delegate
if askFirst, let request { delegate.pendingFile = request }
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
