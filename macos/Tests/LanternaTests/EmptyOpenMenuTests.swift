import Foundation
import UniformTypeIdentifiers
import Testing
@testable import Lanterna

@Suite struct VideoFilesTests {
    @Test func recognisesVideoExtensionsCaseInsensitively() {
        #expect(VideoFiles.isVideo(URL(fileURLWithPath: "/a/b.MKV")))
        #expect(VideoFiles.isVideo(URL(fileURLWithPath: "/a/b.mp4")))
        #expect(!VideoFiles.isVideo(URL(fileURLWithPath: "/a/b.txt")))
        #expect(!VideoFiles.isVideo(URL(fileURLWithPath: "/a/mp4")))
    }

    @Test func picksTheFirstVideoThenTheFirstFile() {
        let doc = URL(fileURLWithPath: "/a/notes.txt"), video = URL(fileURLWithPath: "/a/v.webm")
        #expect(VideoFiles.pick(from: [doc, video]) == video)
        #expect(VideoFiles.pick(from: [doc]) == doc)
        #expect(VideoFiles.pick(from: [URL(string: "https://example.com/v.mp4")!]) == nil)
        #expect(VideoFiles.pick(from: []) == nil)
    }

    @Test func panelAcceptsEveryListedExtension() {
        #expect(!VideoFiles.contentTypes.isEmpty)
    }
}

@Suite struct WindowTitleTests {
    @Test func prefersMediaTitleThenFileNameThenAppName() {
        #expect(WindowTitle.make(mediaTitle: "Film", path: "/x/y.mp4") == "Film")
        #expect(WindowTitle.make(mediaTitle: "  ", path: "/x/y.mp4") == "y.mp4")
        #expect(WindowTitle.make(mediaTitle: nil, path: "/x/y.mp4") == "y.mp4")
        #expect(WindowTitle.make(mediaTitle: nil, path: nil) == "Lanterna")
        #expect(WindowTitle.make(mediaTitle: nil, path: "") == "Lanterna")
    }

    @Test func screenshotNameIsSafeAndStamped() {
        let date = Date(timeIntervalSince1970: 0)
        let utc = TimeZone(identifier: "UTC")!
        #expect(ScreenshotName.make(title: "a/b:c", date: date, timeZone: utc) == "a-b-c 1970-01-01 00.00.00.png")
        #expect(ScreenshotName.make(title: " ", date: date, timeZone: utc) == "Lanterna 1970-01-01 00.00.00.png")
    }
}

@Suite struct MenuRulesTests {
    private func enabled(_ c: MenuCommand, _ ctx: MenuContext) -> Bool { MenuRules.isEnabled(c, ctx) }

    @Test func withoutMediaOnlyTheFileAndWindowItemsWork() {
        let ctx = MenuContext()
        let on = MenuCommand.allCases.filter { enabled($0, ctx) }
        #expect(Set(on) == [.about, .open, .close, .fullscreen, .alwaysOnTop, .recentMenu, .settings])
    }

    @Test func pictureInPictureNeedsAFileAndFreezesAlwaysOnTop() {
        #expect(!enabled(.pictureInPicture, MenuContext()))
        #expect(enabled(.pictureInPicture, MenuContext(hasMedia: true)))
        #expect(enabled(.alwaysOnTop, MenuContext()))
        #expect(!enabled(.alwaysOnTop, MenuContext(hasMedia: true, pip: true)))
    }

    @Test func playbackItemsFollowTheMedia() {
        var ctx = MenuContext(hasMedia: true)
        #expect(enabled(.playPause, ctx) && enabled(.screenshot, ctx) && enabled(.mute, ctx))
        #expect(!enabled(.nextFile, ctx) && !enabled(.previousFile, ctx))
        #expect(!enabled(.nextChapter, ctx) && !enabled(.audioTracks, ctx) && !enabled(.speedReset, ctx))
        ctx.hasNextFile = true; ctx.chapterCount = 3; ctx.audioTrackCount = 2; ctx.speed = 1.5
        #expect(enabled(.nextFile, ctx) && enabled(.nextChapter, ctx) && enabled(.audioTracks, ctx) && enabled(.speedReset, ctx))
        #expect(!enabled(.previousFile, ctx))
    }

    @Test func settingsAreAlwaysAvailable() {
        #expect(enabled(.settings, MenuContext(hasMedia: true)))
        #expect(enabled(.settings, MenuContext()))
    }

    @Test func bareKeyItemsNeedThePlayerWindow() {
        let ctx = MenuContext(hasMedia: true, playerWindowIsKey: false)
        #expect(!enabled(.playPause, ctx) && !enabled(.volumeUp, ctx))
        #expect(enabled(.screenshot, ctx) && enabled(.open, ctx))
    }
}

@Suite struct FileAssociationTests {
    /// Every extension Lanterna opens must be reachable from a type listed in Info.plist, else Finder's
    /// "Open With" would miss it. The plist lists UTIs, so each extension's UTI (or one it conforms to)
    /// has to be among them.
    @Test func infoPlistCoversEveryVideoExtension() throws {
        let plistURL = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("Info.plist")
        let plist = try #require(NSDictionary(contentsOf: plistURL) as? [String: Any])
        let docTypes = try #require(plist["CFBundleDocumentTypes"] as? [[String: Any]])
        let listed = Set(docTypes.flatMap { $0["LSItemContentTypes"] as? [String] ?? [] })
        let imported = (plist["UTImportedTypeDeclarations"] as? [[String: Any]] ?? []).compactMap { $0["UTTypeIdentifier"] as? String }
        #expect(!listed.isEmpty)
        for type in imported { #expect(listed.contains(type), "imported type \(type) is not a document type") }
        for ext in VideoFiles.extensions {
            let uti = try #require(UTType(filenameExtension: ext), "no UTI for .\(ext)")
            #expect(listed.contains(uti.identifier), ".\(ext) (\(uti.identifier)) missing from CFBundleDocumentTypes")
        }
    }
}
