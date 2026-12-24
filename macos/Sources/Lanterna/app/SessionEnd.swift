import AppKit

/// Saves the state when the session or the process ends from outside the app: log out, shutdown and
/// restart (the system posts `willPowerOffNotification` before it terminates the apps) and the
/// signals `kill` and a closing terminal send. ⌘Q needs nothing here: `applicationWillTerminate`
/// covers it. The save is the same one a normal quit does and it is safe to run twice. The two ways have
/// their own closure: after a signal the process is gone, after the notification the app is still asked to quit.
@MainActor
final class SessionEnd {
    /// The signals that mean "end now": a plain `kill`, a closing terminal, Ctrl-C.
    nonisolated static let signals: [Int32] = [SIGTERM, SIGHUP, SIGINT]

    /// The exit status a shell reports for a process ended by `signal`.
    nonisolated static func exitStatus(signal: Int32) -> Int32 { 128 + signal }

    private var sources: [DispatchSourceSignal] = []
    private var observer: NSObjectProtocol?
    private let powerOff: () -> Void
    private let save: () -> Void

    /// Both must be quick and idempotent: `powerOff` runs before the system asks the app to quit, `save` right before
    /// the process ends by a signal.
    init(powerOff: @escaping () -> Void, save: @escaping () -> Void) {
        self.powerOff = powerOff
        self.save = save
    }

    func install() {
        observer = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.willPowerOffNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.powerOff() }
        }
        for sig in Self.signals {
            // The default action would kill the process before the handler runs.
            signal(sig, SIG_IGN)
            let source = DispatchSource.makeSignalSource(signal: sig, queue: .main)
            source.setEventHandler { [weak self] in
                MainActor.assumeIsolated {
                    self?.save()
                    exit(Self.exitStatus(signal: sig))
                }
            }
            source.resume()
            sources.append(source)
        }
    }
}
