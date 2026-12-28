import Foundation
import XCTest

@testable import Lanterna

/// The script the menu installs as `lanterna`. Everything happens in temporary folders: the real `/usr/local/bin` is
/// never written and no password is asked.
@MainActor
final class CommandLineToolTests: XCTestCase {
    /// Spaces, both quotes, `$`, a backslash, a backtick and accents.
    private let oddName = #"a b 'c' "d" $HOME \n `e` è"#
    private var root: URL!

    override func setUpWithError() throws {
        root = FileManager.default.temporaryDirectory.appendingPathComponent("cli-tool-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: root.appendingPathComponent("locked").path)
        try FileManager.default.removeItem(at: root)
    }

    /// A bundle whose program prints its environment and arguments.
    private func fakeApp() throws -> String {
        let app = root.appendingPathComponent("\(oddName).app")
        let program = app.appendingPathComponent("Contents/MacOS/Lanterna")
        try FileManager.default.createDirectory(at: program.deletingLastPathComponent(), withIntermediateDirectories: true)
        try "#!/bin/sh\nprintf '%s\\n' \"$LANTERNA_CLI\" \"$0\" \"$@\"\n".write(to: program, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: program.path)
        return app.path
    }

    private func run(_ program: String, _ arguments: [String]) throws -> (status: Int32, out: String, err: String) {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: program)
        process.arguments = arguments
        let out = Pipe(), err = Pipe()
        process.standardOutput = out
        process.standardError = err
        try process.run()
        let output = out.fileHandleForReading.readDataToEndOfFile()
        let errors = err.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        return (process.terminationStatus, String(decoding: output, as: UTF8.self), String(decoding: errors, as: UTF8.self))
    }

    private func text(_ path: String) throws -> String { try String(contentsOfFile: path, encoding: .utf8) }

    private func mode(_ path: String) throws -> Int {
        try XCTUnwrap(FileManager.default.attributesOfItem(atPath: path)[.posixPermissions] as? Int)
    }

    private func noPrivileges(_: String) -> CommandLineTool.ScriptError? {
        XCTFail("the administrator was asked")
        return nil
    }

    func testScriptRunsTheAppWithTheArgumentsAsTheyAre() throws {
        let app = try fakeApp()
        let script = root.appendingPathComponent("lanterna").path
        try CommandLineTool.script(bundle: app).write(toFile: script, atomically: true, encoding: .utf8)
        let result = try run("/bin/sh", [script, "convert", "a b.heic", "$x", "*"])
        XCTAssertEqual(result.status, 0, result.err)
        XCTAssertEqual(result.out, "1\n\(app)/Contents/MacOS/Lanterna\nconvert\na b.heic\n$x\n*\n")
    }

    func testScriptSaysWhenTheAppIsGone() throws {
        let app = root.appendingPathComponent("\(oddName).app").path
        let script = root.appendingPathComponent("lanterna").path
        try CommandLineTool.script(bundle: app).write(toFile: script, atomically: true, encoding: .utf8)
        let result = try run("/bin/sh", [script, "--version"])
        XCTAssertEqual(result.status, 1)
        XCTAssertEqual(result.out, "")
        XCTAssertTrue(result.err.contains(app), result.err)
        XCTAssertTrue(result.err.contains("install the command line tool again"), result.err)
    }

    func testOursIsRecognisedAndAStrangersIsNot() {
        XCTAssertTrue(CommandLineTool.isOurs(CommandLineTool.script(bundle: "/Applications/Lanterna.app")))
        XCTAssertFalse(CommandLineTool.isOurs("#!/bin/sh\nexec something-else\n"))
        XCTAssertFalse(CommandLineTool.isOurs("#!/bin/sh\necho '\(CommandLineTool.marker)'\n"))
    }

    func testInstallWritesUpdatesAndLeavesTheSame() throws {
        let target = root.appendingPathComponent("usr/local/bin/lanterna").path
        func install(_ bundle: String) -> CommandLineTool.Installation {
            CommandLineTool.install(bundle: bundle, at: target, readOnly: { _ in false }, privileged: noPrivileges)
        }
        XCTAssertEqual(install("/Applications/Lanterna.app"), .installed)
        XCTAssertEqual(try text(target), CommandLineTool.script(bundle: "/Applications/Lanterna.app"))
        XCTAssertEqual(try mode(target), 0o755)
        XCTAssertEqual(install("/Applications/Lanterna.app"), .present)
        XCTAssertEqual(install("/Users/me/Lanterna.app"), .installed)
        XCTAssertEqual(try text(target), CommandLineTool.script(bundle: "/Users/me/Lanterna.app"))
        try FileManager.default.setAttributes([.posixPermissions: 0o644], ofItemAtPath: target)
        XCTAssertEqual(install("/Users/me/Lanterna.app"), .installed)
        XCTAssertEqual(try mode(target), 0o755)
    }

    func testSomethingElseIsNotReplaced() throws {
        let manager = FileManager.default
        func install(_ target: String) -> CommandLineTool.Installation {
            CommandLineTool.install(bundle: "/Applications/Lanterna.app", at: target, readOnly: { _ in false }, privileged: noPrivileges)
        }
        let file = root.appendingPathComponent("file").path
        try "#!/bin/sh\n".write(toFile: file, atomically: true, encoding: .utf8)
        XCTAssertEqual(install(file), .foreign)
        XCTAssertEqual(try text(file), "#!/bin/sh\n")
        let link = root.appendingPathComponent("link").path
        try manager.createSymbolicLink(atPath: link, withDestinationPath: root.appendingPathComponent("nowhere").path)
        XCTAssertEqual(install(link), .foreign)
        XCTAssertEqual(try manager.destinationOfSymbolicLink(atPath: link), root.appendingPathComponent("nowhere").path)
        XCTAssertEqual(install(root.path), .foreign)
    }

    func testAnAppThatWillNotStayIsNotInstalled() {
        let target = root.appendingPathComponent("lanterna").path
        for (bundle, readOnly) in [
            ("/private/var/folders/x/T/AppTranslocation/1234/d/Lanterna.app", false),
            ("/Volumes/Lanterna 1.2.0/Lanterna.app", true),
            ("/Users/me/lanterna/.build/debug", false),
        ] {
            XCTAssertEqual(
                CommandLineTool.install(bundle: bundle, at: target, readOnly: { _ in readOnly }, privileged: noPrivileges), .temporary, bundle)
        }
        XCTAssertFalse(FileManager.default.fileExists(atPath: target))
        XCTAssertFalse(CommandLineTool.isOnReadOnlyVolume(root.path))
    }

    func testAFolderThatCannotBeWrittenAsksTheAdministrator() throws {
        let locked = root.appendingPathComponent("locked")
        try FileManager.default.createDirectory(at: locked, withIntermediateDirectories: true)
        try FileManager.default.setAttributes([.posixPermissions: 0o555], ofItemAtPath: locked.path)
        let target = locked.appendingPathComponent("lanterna").path
        var asked: [String] = []
        func install(_ answer: CommandLineTool.ScriptError?) -> CommandLineTool.Installation {
            CommandLineTool.install(bundle: "/Applications/Lanterna.app", at: target, readOnly: { _ in false }) {
                asked.append($0)
                return answer
            }
        }
        XCTAssertEqual(install(nil), .installed)
        XCTAssertEqual(install(.init(number: -128, message: "User canceled.")), .cancelled)
        XCTAssertEqual(install(.init(number: 3, message: "")), .foreign)
        XCTAssertEqual(install(.init(number: 1, message: "no space")), .failed("no space"))
        XCTAssertEqual(asked.count, 4)
    }

    /// The command and its wrapping in AppleScript, run for real by `osascript` without the administrator.
    func testPrivilegedCommandSurvivesAppleScriptAndTheShell() throws {
        let folder = root.appendingPathComponent(oddName)
        let target = folder.appendingPathComponent("bin/lanterna").path
        let script = CommandLineTool.script(bundle: "/Applications/\(oddName)\nx.app")
        func apply() throws -> Int32 {
            let command = CommandLineTool.installCommand(script: script, target: target)
            return try run("/usr/bin/osascript", ["-e", CommandLineTool.appleScript(command, administrator: false)]).status
        }
        XCTAssertEqual(try apply(), 0)
        XCTAssertEqual(try text(target), script)
        XCTAssertEqual(try mode(target), 0o755)
        XCTAssertEqual(try apply(), 0, "ours is replaced")
        try "stranger".write(toFile: target, atomically: true, encoding: .utf8)
        XCTAssertNotEqual(try apply(), 0)
        XCTAssertEqual(try text(target), "stranger")
        XCTAssertTrue(CommandLineTool.appleScript("x", administrator: true).hasSuffix(" with administrator privileges"))
    }
}
