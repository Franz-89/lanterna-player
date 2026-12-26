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

    @Test func panelFiltersAreThoseOfWindows() {
        let filters = MediaFiles.filters()
        #expect(filters.map(\.title) == ["Tutti i file multimediali", "Video", "Audio", "Immagini", "Modelli 3D", "Tutti i file"])
        let (media, video, audio, image, model, all) = (
            filters[0], filters[1], filters[2], filters[3], filters[4], filters[5])
        #expect(all.contentTypes.isEmpty)
        #expect(video.contentTypes.contains(.movie))
        #expect(!video.contentTypes.contains(.audio))
        #expect(audio.contentTypes.contains(.audio))
        #expect(media.contentTypes.contains(.movie) && media.contentTypes.contains(.audio))
        #expect(media.contentTypes.contains(.image) && image.contentTypes.contains(.image))
        #expect(!image.contentTypes.contains(.movie))
        #expect(media.contentTypes.contains(.threeDContent) && model.contentTypes.contains(.threeDContent))
        #expect(!model.contentTypes.contains(.image))
    }

    /// The menu is made by looping over the core's `openableFormats()`: one entry per kind in its order, named by the
    /// core's label key, so a new kind needs no change here (only its base type, `baseType(of:)`, which the compiler
    /// asks for).
    @Test func panelFiltersFollowTheCoresFormats() {
        let formats = openableFormats()
        let filters = MediaFiles.filters()
        #expect(filters.count == formats.count + 2)
        #expect(filters.first?.title == Strings.mediaFiles && filters.last?.title == Strings.allFiles)
        for (format, filter) in zip(formats, filters.dropFirst()) {
            #expect(filter.title == MediaFiles.title(of: format))
            #expect(filter.title != format.labelKey, "\(format.labelKey) has no text in the catalog")
            #expect(filter.contentTypes == MediaFiles.contentTypes(of: format))
            #expect(filter.contentTypes.first == MediaFiles.baseType(of: format.kind))
            for ext in format.extensions {
                if let type = UTType(filenameExtension: ext) { #expect(filter.contentTypes.contains(type), ".\(ext)") }
            }
        }
        #expect(Set(filters[0].contentTypes) == Set(filters.dropFirst().dropLast().flatMap(\.contentTypes)))
        #expect(MediaFiles.camelCase("video_files") == "videoFiles" && MediaFiles.camelCase("all") == "all")
    }

    @Test func everyKindHasADistinctBaseType() {
        let kinds = mediaKinds()
        #expect(Set(kinds.map { MediaFiles.baseType(of: $0) }).count == kinds.count)
        #expect(Set(openableFormats().map(\.kind)) == Set(kinds))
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
    private func enabled(_ c: MenuCommand, _ ctx: MenuFacts) -> Bool { MenuRules.isEnabled(c, ctx) }

    @Test func withoutMediaOnlyTheFileAndWindowItemsWork() {
        let ctx = MenuFacts()
        let on = MenuCommand.allCases.filter { enabled($0, ctx) }
        #expect(Set(on) == [.about, .open, .openAddress, .close, .fullscreen, .alwaysOnTop, .recentMenu, .settings, .shortcuts, .sleepMenu, .introMenu, .phoneRemote, .volumeUp, .volumeDown, .mute, .convert])
    }

    @Test func pictureInPictureNeedsAFileAndFreezesAlwaysOnTop() {
        #expect(!enabled(.pictureInPicture, MenuFacts()))
        #expect(enabled(.pictureInPicture, MenuFacts(hasMedia: true)))
        #expect(enabled(.alwaysOnTop, MenuFacts()))
        #expect(!enabled(.alwaysOnTop, MenuFacts(hasMedia: true, pip: true)))
    }

    @Test func playbackItemsFollowTheMedia() {
        var ctx = MenuFacts(hasMedia: true)
        #expect(enabled(.playPause, ctx) && enabled(.screenshot, ctx) && enabled(.mute, ctx))
        #expect(!enabled(.nextFile, ctx) && !enabled(.previousFile, ctx))
        #expect(!enabled(.nextChapter, ctx) && !enabled(.audioTracks, ctx) && !enabled(.speedReset, ctx))
        ctx.hasNext = true; ctx.chapterCount = 3; ctx.audioCount = 2
        #expect(enabled(.nextFile, ctx) && enabled(.nextChapter, ctx) && enabled(.audioTracks, ctx))
        #expect(MenuRules.isEnabled(.speedReset, ctx, speed: 1.5))
        ctx.casting = true
        #expect(!enabled(.nextChapter, ctx) && enabled(.chaptersMenu, ctx) && !enabled(.speedUp, ctx), "a TV has no speed and no chapters")
        #expect(!enabled(.previousFile, ctx))
    }

    @Test func audioFilesTurnOffWhatNeedsAPicture() {
        let ctx = MenuFacts(hasMedia: true, is360: true, profile: mediaProfile(kind: .audio, duration: 0, image: nil))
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
        let partial = MenuFacts(hasMedia: true, profile: custom)
        #expect(enabled(.screenshot, partial) && enabled(.rotateMenu, partial))
        #expect(!enabled(.loadSubtitles, partial) && !enabled(.pictureInPicture, partial) && !enabled(.aspectMenu, partial) && !enabled(.fillScreen, partial))
    }

    @Test func aMuteThatIsOnCanBeTurnedOffWhilePassthroughHasTheVolume() {
        var ctx = MenuFacts(hasMedia: true, passthrough: true)
        #expect(!enabled(.mute, ctx) && !enabled(.volumeUp, ctx) && !enabled(.volumeDown, ctx))
        ctx.muted = true
        #expect(enabled(.mute, ctx), "turning mute off is always allowed")
        #expect(!enabled(.volumeUp, ctx) && !enabled(.volumeDown, ctx))
        #expect(enabled(.mute, MenuFacts(hasMedia: true)))
    }

    @Test func castingNeedsAFileThatIsNotAnAddress() {
        var ctx = MenuFacts(hasMedia: true)
        #expect(enabled(.castMenu, ctx))
        ctx.address = true
        #expect(!enabled(.castMenu, ctx))
        #expect(!enabled(.castMenu, MenuFacts()))
    }

    @Test func thePanelsAreOffInTheCompactWindow() {
        #expect(enabled(.settings, MenuFacts(hasMedia: true)))
        #expect(enabled(.settings, MenuFacts()))
        #expect(enabled(.shortcuts, MenuFacts(hasMedia: true, pip: true)))
        #expect(!enabled(.settings, MenuFacts(hasMedia: true, pip: true)) && !enabled(.about, MenuFacts(hasMedia: true, pip: true)))
    }

    @Test func bareKeyItemsNeedThePlayerWindow() {
        func behind(_ command: MenuCommand) -> Bool { MenuRules.isEnabled(command, MenuFacts(hasMedia: true), playerWindowIsKey: false) }
        #expect(!behind(.playPause) && !behind(.volumeUp))
        #expect(behind(.screenshot) && behind(.open))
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
        for ext in associatedExtensions {
            let identifier = try #require(declared[ext] ?? UTType(filenameExtension: ext)?.identifier, "no UTI for .\(ext)")
            #expect(listed.contains(identifier), ".\(ext) (\(identifier)) missing from CFBundleDocumentTypes")
        }
        // Pictures: the type is listed itself, or the system's type for the extension conforms to a listed one
        // (`public.image`, `public.camera-raw-image`), which Launch Services honours.
        let listedTypes = listed.compactMap { UTType($0) }
        for ext in offeredKinds.flatMap({ extensions(of: $0) }) {
            let identifier = try #require(declared[ext] ?? UTType(filenameExtension: ext)?.identifier, "no UTI for .\(ext)")
            let conforming = UTType(identifier).map { type in listedTypes.contains { type.conforms(to: $0) } } ?? false
            #expect(listed.contains(identifier) || conforming, ".\(ext) (\(identifier)) missing from CFBundleDocumentTypes")
        }
    }

    /// macOS prefers the app that names a file's exact type over one that names a general type, whatever the rank.
    /// Preview only names `public.camera-raw-image`, so naming a system RAW type here would make Lanterna the default.
    @Test func infoPlistNamesNoSystemRawType() throws {
        let (_, docTypes) = try infoPlistDocumentTypes()
        let listed = docTypes.flatMap { $0["LSItemContentTypes"] as? [String] ?? [] }
        #expect(listed.contains(UTType.rawImage.identifier))
        let systemRaw = listed.filter { identifier in
            guard let type = UTType(identifier), type != .rawImage else { return false }
            return type.conforms(to: .rawImage) && !identifier.hasPrefix("io.github.franz-89.lanterna.")
        }
        #expect(systemRaw.isEmpty, "the general RAW type already covers \(systemRaw)")
    }

    /// The kinds whose every extension Info.plist names, and the ones it only offers to open through a general type
    /// or as an alternative (pictures: `public.image`; 3D models: `public.3d-content`; never the default app). A new kind is in neither list until someone decides about
    /// its document type, so this fails and says so.
    private let associatedKinds: Set<MediaKind> = [.video, .audio]
    private let offeredKinds: Set<MediaKind> = [.image, .model]

    private func extensions(of kind: MediaKind) -> [String] {
        openableFormats().first { $0.kind == kind }?.extensions ?? []
    }

    private var associatedExtensions: [String] {
        openableFormats().filter { associatedKinds.contains($0.kind) }.flatMap(\.extensions)
    }

    @Test func infoPlistDecidesEveryKind() {
        let kinds = Set(mediaKinds())
        #expect(kinds == associatedKinds.union(offeredKinds), "a new kind needs a decision about Info.plist document types")
        #expect(associatedKinds.isDisjoint(with: offeredKinds))
        for kind in kinds { #expect(!extensions(of: kind).isEmpty) }
    }

    /// The Mac lists (the core's, through `openableFormats()`) must stay equal (same order) to the core's
    /// `VIDEO_EXTENSIONS`, `AUDIO_EXTENSIONS` and `IMAGE_EXTENSIONS` (the 3D list lives with its readers), which the Windows app and the folder playlist use, so the two cannot
    /// drift apart again.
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
        #expect(extensions(of: .video) == (try list("VIDEO_EXTENSIONS")))
        #expect(extensions(of: .audio) == (try list("AUDIO_EXTENSIONS")))
        // The picture list is one table of `"ext" => Format` pairs in `core/src/image/format.rs`; the ones after
        // `windows_only` are not in the Mac list.
        let imageURL = coreURL.deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("image/format.rs")
        let imageSource = try String(contentsOf: imageURL, encoding: .utf8)
        let table = try #require(imageSource.range(of: "image_extensions! {\n"))
        let rest = imageSource[table.upperBound...]
        let end = try #require(rest.range(of: "windows_only"))
        let images = rest[..<end.lowerBound].split(separator: "\"").enumerated().filter { $0.offset % 2 == 1 }.map { String($0.element) }
        #expect(extensions(of: .image) == images)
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

    /// 3D models are only offered. OBJ, STL and PLY are reached through the general `public.3d-content`: Preview
    /// names only that one up to macOS 15, so naming their exact types would take the default from it. It names
    /// the glTF, FBX, 3MF and USD types itself where it reads them. Blender files are only offered too: Blender owns them.
    @Test func modelDocumentTypeLeavesTheDefaultToPreview() throws {
        let (_, docTypes) = try infoPlistDocumentTypes()
        let model = try #require(docTypes.first { $0["CFBundleTypeName"] as? String == "3D model" })
        #expect(model["CFBundleTypeRole"] as? String == "Viewer")
        #expect(model["LSHandlerRank"] as? String == "Alternate")
        let types = model["LSItemContentTypes"] as? [String] ?? []
        #expect(Set(types) == [UTType.threeDContent.identifier, "org.khronos.gltf", "org.khronos.glb", "com.autodesk.fbx", "org.3mf.model", "org.blenderfoundation.blender.file", "com.pixar.universal-scene-description", "com.pixar.universal-scene-description-mobile"])
    }
}
