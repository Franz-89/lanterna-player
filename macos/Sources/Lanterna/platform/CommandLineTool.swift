import AppKit
import LanternaCore

/// The `lanterna` command of the Terminal: a small script that starts the app's program with `LANTERNA_CLI` set, and
/// the menu item that writes it.
@MainActor
enum CommandLineTool {
    nonisolated static let path = "/usr/local/bin/lanterna"
    /// The line by which the script of Lanterna is told from a `lanterna` of others.
    nonisolated static let marker = "# Lanterna command line tool"
    private nonisolated static let variable = "LANTERNA_CLI"

    enum Installation: Equatable {
        case installed, present, foreign, cancelled, temporary
        case failed(String)
    }

    struct ScriptError: Equatable {
        let number: Int
        let message: String
    }

    /// What the command for the administrator exits with when another `lanterna` is there.
    private static let foreignStatus = 3
    /// AppleScript's number for a dialog the user closed.
    private static let cancelledNumber = -128

    // MARK: Running a command

    /// Runs the command of the Terminal and ends the process, when it was started for that. Called before anything
    /// else of the app: no window, no Dock icon.
    nonisolated static func runIfAsked() {
        guard getenv("LANTERNA_CLI") != nil else { return }
        // The programs the command starts, the player among them, must not take themselves for a command.
        unsetenv("LANTERNA_CLI")
        exit(
            runCommand(
                args: Array(CommandLine.arguments.dropFirst()), libmpv: LibMpv.path, ffmpeg: FfmpegLocator.find(),
                bundle: Bundle.main.bundlePath))
    }

    // MARK: The script

    nonisolated static func script(bundle: String) -> String {
        """
        #!/bin/sh
        \(marker)
        app=\(shellQuoted(bundle))
        if [ ! -x "$app/Contents/MacOS/Lanterna" ]; then
          printf 'lanterna: Lanterna is no longer at %s\\n' "$app" >&2
          printf 'Open Lanterna and install the command line tool again from its menu.\\n' >&2
          exit 1
        fi
        export \(variable)=1
        exec "$app/Contents/MacOS/Lanterna" "$@"

        """
    }

    nonisolated static func isOurs(_ text: String) -> Bool {
        text.split(separator: "\n").dropFirst().first.map(String.init) == marker
    }

    private nonisolated static func shellQuoted(_ text: String) -> String {
        "'" + text.replacingOccurrences(of: "'", with: #"'\''"#) + "'"
    }

    // MARK: Installing

    /// Writes the script for `bundle` at `target`, as the administrator when the folder cannot be written. A
    /// `lanterna` that is not ours stays.
    static func install(
        bundle: String, at target: String = path, readOnly: (String) -> Bool = isOnReadOnlyVolume,
        privileged: @MainActor (String) -> ScriptError? = { run(asAdministrator: $0) }
    ) -> Installation {
        // A translocated app and one on a disk image are gone at the next start.
        guard bundle.hasSuffix(".app"), !bundle.contains("/AppTranslocation/"), !readOnly(bundle) else { return .temporary }
        let script = script(bundle: bundle)
        let manager = FileManager.default
        // Attributes of the item itself: a link is someone else's, wherever it leads.
        let existing = try? manager.attributesOfItem(atPath: target)
        if let existing {
            guard existing[.type] as? FileAttributeType == .typeRegular,
                let text = try? String(contentsOfFile: target, encoding: .utf8), isOurs(text)
            else { return .foreign }
            if text == script, (existing[.posixPermissions] as? Int ?? 0) & 0o111 == 0o111 { return .present }
        }
        do {
            let url = URL(fileURLWithPath: target)
            try manager.createDirectory(
                at: url.deletingLastPathComponent(), withIntermediateDirectories: true, attributes: [.posixPermissions: 0o755])
            try Data(script.utf8).write(to: url, options: existing == nil ? .withoutOverwriting : .atomic)
            try manager.setAttributes([.posixPermissions: 0o755], ofItemAtPath: target)
            return .installed
        } catch {
            guard let failure = privileged(installCommand(script: script, target: target)) else { return .installed }
            switch failure.number {
            case cancelledNumber: return .cancelled
            case foreignStatus: return .foreign
            default: return .failed(failure.message)
            }
        }
    }

    nonisolated static func isOnReadOnlyVolume(_ path: String) -> Bool {
        let values = try? URL(fileURLWithPath: path).resourceValues(forKeys: [.volumeIsReadOnlyKey])
        return values?.volumeIsReadOnly == true
    }

    /// The shell command that writes the script. It looks again for a stranger's file, which may have come while the
    /// password was being typed.
    static func installCommand(script: String, target: String) -> String {
        let folder = (target as NSString).deletingLastPathComponent
        return """
            umask 022
            t=\(shellQuoted(target))
            if [ -L "$t" ] || { [ -e "$t" ] && ! /usr/bin/grep -qxF \(shellQuoted(marker)) "$t"; }; then exit \(foreignStatus); fi
            /bin/mkdir -p \(shellQuoted(folder)) && printf %s \(shellQuoted(script)) > "$t" && /bin/chmod 755 "$t"
            """
    }

    /// The AppleScript that runs `command` in the shell.
    static func appleScript(_ command: String, administrator: Bool) -> String {
        var quoted = command
        for (plain, escaped) in [("\\", "\\\\"), ("\"", "\\\""), ("\n", "\\n"), ("\r", "\\r")] {
            quoted = quoted.replacingOccurrences(of: plain, with: escaped)
        }
        return "do shell script \"\(quoted)\"" + (administrator ? " with administrator privileges" : "")
    }

    /// Runs `command` after the system has asked for the password.
    static func run(asAdministrator command: String) -> ScriptError? {
        var error: NSDictionary?
        let script = NSAppleScript(source: appleScript(command, administrator: true))
        let result = script?.executeAndReturnError(&error)
        if result != nil, error == nil { return nil }
        return ScriptError(
            number: error?[NSAppleScript.errorNumber] as? Int ?? 0,
            message: error?[NSAppleScript.errorMessage] as? String ?? "")
    }

    // MARK: From the menu

    /// Installs the tool and says how it went.
    static func installFromMenu() {
        let text: String
        switch install(bundle: Bundle.main.bundlePath) {
        case .installed, .present: text = Strings.text(.macCliInstalled)
        case .foreign: text = Strings.macCliForeign(path)
        case .temporary: text = Strings.text(.macCliMoveApp)
        case .failed(let message): text = Strings.macCliFailed(message)
        case .cancelled: return
        }
        let alert = NSAlert()
        alert.messageText = Strings.appName
        alert.informativeText = text
        alert.window.appearance = NSAppearance(named: .darkAqua)
        alert.addButton(withTitle: Strings.text(.dialogOk))
        alert.runModal()
    }
}
