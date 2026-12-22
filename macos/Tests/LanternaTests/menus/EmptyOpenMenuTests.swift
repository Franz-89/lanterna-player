import Foundation
import LanternaCore
import UniformTypeIdentifiers
import Testing
@testable import Lanterna

@Suite struct MediaFilesTests {
    @Test func recognisesMediaExtensionsCaseInsensitively() {
        #expect(MediaFiles.kind(of: URL(fileURLWithPath: "/a/b.MKV")) == .video)
        #expect(MediaFiles.kind(of: URL(fileURLWithPath: "/a/b.mp4")) == .video)
        #expect(MediaFiles.kind(of: URL(fileURLWithPath: "/a/b.FLAC")) == .audio)
        #expect(MediaFiles.kind(of: URL(fileURLWithPath: "/a/b.m4b")) == .audio)
        #expect(!MediaFiles.isMedia(URL(fileURLWithPath: "/a/b.txt")))
        #expect(!MediaFiles.isMedia(URL(fileURLWithPath: "/a/mp4")))
    }

    @Test func picksTheFirstMediaFileThenTheFirstFile() {
        let doc = URL(fileURLWithPath: "/a/notes.txt"), video = URL(fileURLWithPath: "/a/v.webm")
        let song = URL(fileURLWithPath: "/a/s.mp3")
        #expect(MediaFiles.pick(from: [doc, video]) == video)
        #expect(MediaFiles.pick(from: [doc, song, video]) == song)
        #expect(MediaFiles.pick(from: [doc]) == doc)
        #expect(MediaFiles.pick(from: [URL(string: "https://example.com/v.mp4")!]) == nil)
        #expect(MediaFiles.pick(from: []) == nil)
    }

    @Test func panelFiltersAreTheFiveOfWindows() {
        #expect(MediaFiles.Filter.allCases.map(\.title) == ["Tutti i file multimediali", "Video", "Audio", "Immagini", "Tutti i file"])
        #expect(MediaFiles.Filter.all.contentTypes.isEmpty)
        #expect(MediaFiles.Filter.video.contentTypes.contains(.movie))
        #expect(!MediaFiles.Filter.video.contentTypes.contains(.audio))
        #expect(MediaFiles.Filter.audio.contentTypes.contains(.audio))
        #expect(MediaFiles.Filter.media.contentTypes.contains(.movie) && MediaFiles.Filter.media.contentTypes.contains(.audio))
        #expect(MediaFiles.Filter.media.contentTypes.contains(.image) && MediaFiles.Filter.image.contentTypes.contains(.image))
        #expect(!MediaFiles.Filter.image.contentTypes.contains(.movie))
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
        #expect(ScreenshotName.make(title: "a/b:c", date: date, timeZone: utc) == "a_b_c 1970-01-01 00-00-00.png")
        #expect(ScreenshotName.make(title: " ", date: date, timeZone: utc) == "Lanterna 1970-01-01 00-00-00.png")
    }
}

@Suite struct MenuRulesTests {
    private func enabled(_ c: MenuCommand, _ ctx: MenuContext) -> Bool { MenuRules.isEnabled(c, ctx) }

    @Test func withoutMediaOnlyTheFileAndWindowItemsWork() {
        let ctx = MenuContext()
        let on = MenuCommand.allCases.filter { enabled($0, ctx) }
        #expect(Set(on) == [.about, .open, .openAddress, .close, .fullscreen, .alwaysOnTop, .recentMenu, .settings, .shortcuts, .sleepMenu, .introMenu, .phoneRemote])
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

    @Test func audioFilesTurnOffWhatNeedsAPicture() {
        let ctx = MenuContext(hasMedia: true, is360: true, profile: mediaProfile(kind: .audio, duration: 0, image: nil))
        for command in [MenuCommand.loadSubtitles, .screenshot, .pictureInPicture, .aspectMenu, .projectionMenu, .projectionMode, .resetView, .fillScreen, .rotateMenu] {
            #expect(!enabled(command, ctx), "\(command) must be off for audio")
        }
        #expect(enabled(.playPause, ctx) && enabled(.mute, ctx) && enabled(.speedMenu, ctx) && enabled(.fullscreen, ctx))
        var video = ctx
        video.profile = mediaProfile(kind: .video, duration: 0, image: nil)
        #expect(enabled(.loadSubtitles, video) && enabled(.screenshot, video) && enabled(.pictureInPicture, video) && enabled(.aspectMenu, video))
        // Each command reads its own ability from the profile.
        var custom = mediaProfile(kind: .audio, duration: 0, image: nil)
        custom.screenshot = true
        custom.rotate = true
        let partial = MenuContext(hasMedia: true, profile: custom)
        #expect(enabled(.screenshot, partial) && enabled(.rotateMenu, partial))
        #expect(!enabled(.loadSubtitles, partial) && !enabled(.pictureInPicture, partial) && !enabled(.aspectMenu, partial) && !enabled(.fillScreen, partial))
    }

    @Test func aMuteThatIsOnCanBeTurnedOffWhilePassthroughHasTheVolume() {
        var ctx = MenuContext(hasMedia: true, passthrough: true)
        #expect(!enabled(.mute, ctx) && !enabled(.volumeUp, ctx) && !enabled(.volumeDown, ctx))
        ctx.muted = true
        #expect(enabled(.mute, ctx), "turning mute off is always allowed")
        #expect(!enabled(.volumeUp, ctx) && !enabled(.volumeDown, ctx))
        #expect(enabled(.mute, MenuContext(hasMedia: true)))
    }

    @Test func castingNeedsAFileThatIsNotAnAddress() {
        var ctx = MenuContext(hasMedia: true)
        #expect(enabled(.castMenu, ctx))
        ctx.address = true
        #expect(!enabled(.castMenu, ctx))
        #expect(!enabled(.castMenu, MenuContext()))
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
    /// The app's Info.plist and its `CFBundleDocumentTypes`, found from this file's place in the package.
    private func infoPlistDocumentTypes(file: String = #filePath) throws -> (plist: [String: Any], documentTypes: [[String: Any]]) {
        let plistURL = URL(fileURLWithPath: file)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("Info.plist")
        let plist = try #require(NSDictionary(contentsOf: plistURL) as? [String: Any])
        let docTypes = try #require(plist["CFBundleDocumentTypes"] as? [[String: Any]])
        return (plist, docTypes)
    }

    /// Every extension Lanterna opens must be reachable from a type listed in Info.plist, else Finder's
    /// "Open With" would miss it. The plist lists UTIs, so each extension's UTI (or one it conforms to)
    /// has to be among them.
    @Test func infoPlistCoversEveryMediaExtension() throws {
        let (plist, docTypes) = try infoPlistDocumentTypes()
        let listed = Set(docTypes.flatMap { $0["LSItemContentTypes"] as? [String] ?? [] })
        let declarations = plist["UTImportedTypeDeclarations"] as? [[String: Any]] ?? []
        let imported = declarations.compactMap { $0["UTTypeIdentifier"] as? String }
        // Extensions the plist declares itself (the system may not know them, e.g. before the app is registered).
        var declared: [String: String] = [:]
        for declaration in declarations {
            let tags = declaration["UTTypeTagSpecification"] as? [String: Any]
            for ext in tags?["public.filename-extension"] as? [String] ?? [] {
                declared[ext] = declaration["UTTypeIdentifier"] as? String
            }
        }
        #expect(!listed.isEmpty)
        for type in imported { #expect(listed.contains(type), "imported type \(type) is not a document type") }
        for ext in MediaFiles.videoExtensions + MediaFiles.audioExtensions {
            let identifier = try #require(declared[ext] ?? UTType(filenameExtension: ext)?.identifier, "no UTI for .\(ext)")
            #expect(listed.contains(identifier), ".\(ext) (\(identifier)) missing from CFBundleDocumentTypes")
        }
        // Pictures: the type is listed itself, or the system's type for the extension conforms to a listed one
        // (`public.image`, `public.camera-raw-image`), which Launch Services honours.
        let listedTypes = listed.compactMap { UTType($0) }
        for ext in MediaFiles.imageExtensions {
            let identifier = try #require(declared[ext] ?? UTType(filenameExtension: ext)?.identifier, "no UTI for .\(ext)")
            let conforming = UTType(identifier).map { type in listedTypes.contains { type.conforms(to: $0) } } ?? false
            #expect(listed.contains(identifier) || conforming, ".\(ext) (\(identifier)) missing from CFBundleDocumentTypes")
        }
    }

    /// The Mac lists must stay equal (same order) to the core's `VIDEO_EXTENSIONS`, `AUDIO_EXTENSIONS` and `IMAGE_EXTENSIONS`, which
    /// the Windows app and the folder playlist use, so the two cannot drift apart again.
    @Test func extensionsMatchCoreLists() throws {
        let coreURL = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("core/src/media/formats.rs")
        let source = try String(contentsOf: coreURL, encoding: .utf8)
        func list(_ name: String) throws -> [String] {
            let start = try #require(source.range(of: "\(name): &[&str] ="))
            let rest = source[start.upperBound...]
            let end = try #require(rest.range(of: "];"))
            // Extensions only some platforms decode (`#[cfg(windows)]`) are not in the Mac list.
            let body = rest[..<end.lowerBound].split(separator: "\n").filter { !$0.contains("#[cfg(") }.joined(separator: "\n")
            return body.split(separator: "\"").enumerated().filter { $0.offset % 2 == 1 }.map { String($0.element) }
        }
        #expect(!(try list("VIDEO_EXTENSIONS")).isEmpty)
        #expect(MediaFiles.videoExtensions == (try list("VIDEO_EXTENSIONS")))
        #expect(MediaFiles.audioExtensions == (try list("AUDIO_EXTENSIONS")))
        #expect(MediaFiles.imageExtensions == (try list("IMAGE_EXTENSIONS")))
    }

    /// The audio document type exists, is a viewer like the video one, and every audio extension reaches it.
    @Test func audioDocumentTypeMirrorsTheVideoOne() throws {
        let (plist, docTypes) = try infoPlistDocumentTypes()
        let video = try #require(docTypes.first { $0["CFBundleTypeName"] as? String == "Video" })
        let audio = try #require(docTypes.first { $0["CFBundleTypeName"] as? String == "Audio" })
        #expect(audio["CFBundleTypeRole"] as? String == video["CFBundleTypeRole"] as? String)
        #expect(audio["LSHandlerRank"] as? String == video["LSHandlerRank"] as? String)
        #expect((audio["LSItemContentTypes"] as? [String])?.contains("public.audio") == true)
    }

    /// Pictures are only offered: a viewer with the `Alternate` rank never becomes the default for a type, and
    /// the document type reaches every picture through `public.image` and `public.camera-raw-image`.
    @Test func imageDocumentTypeOnlyOffersTheApp() throws {
        let (_, docTypes) = try infoPlistDocumentTypes()
        let image = try #require(docTypes.first { $0["CFBundleTypeName"] as? String == "Image" })
        #expect(image["CFBundleTypeRole"] as? String == "Viewer")
        #expect(image["LSHandlerRank"] as? String == "Alternate")
        let types = image["LSItemContentTypes"] as? [String] ?? []
        #expect(types.contains("public.image") && types.contains("public.camera-raw-image"))
        #expect(docTypes.allSatisfy { $0["LSHandlerRank"] as? String == "Alternate" })
    }
}
