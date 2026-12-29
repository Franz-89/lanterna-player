import AppKit
import LanternaCore

// The `lanterna` command of the Terminal starts this program too: it runs the command and ends here.
CommandLineTool.runIfAsked()
Timing.initOrigin()
initLogging()

let arguments = Geometry.parseArguments(CommandLine.arguments)
Timing.detailed = arguments.measure
Timing.mark("main")
Prewarm.start()
let startup = Startup()
// A file named like an Insta360 preview waits for the window: the question about its original is a sheet, and
// the disk is read for it after the window is up. An address or any other file keeps the preload.
let request = MediaFiles.request(fromArguments: arguments.files)
let askFirst = request.map { Insta360FullResolution.mayOffer(for: $0) } ?? false
startup.begin(request: askFirst ? nil : request)

let app = NSApplication.shared
Timing.mark("appShared")
let delegate = AppDelegate(initialFile: request == nil ? nil : arguments.files.first, measure: arguments.measure, startup: startup)
app.delegate = delegate
delegate.startupNotice = MediaFiles.notice(fromArguments: arguments.files)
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
