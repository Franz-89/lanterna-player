import AppKit
import LanternaCore
import Testing

@testable import Lanterna

@Suite @MainActor struct ImageInfoPanelTests {
    private func text(_ field: InfoField, _ value: String) -> InfoRow { InfoRow(field: field, value: .text(text: value)) }

    private var everyRow: [InfoRow] {
        [
            text(.fileName, "IMG_0042.jpg"), text(.format, "JPEG"), text(.size, "6000 \u{00d7} 4000"), text(.fileSize, "8.2 MB"),
            text(.frames, "12"), text(.taken, "2026-12-01 10:20"), text(.camera, "Maker Model"), text(.lens, "35 mm f/1.8"),
            text(.exposure, "1/250 s, f/2.8, ISO 100"), text(.focal, "35 mm"), InfoRow(field: .location, value: .present),
        ]
    }

    /// What the core says for a 3D model, in its order.
    private var modelRows: [InfoRow] {
        [
            text(.fileName, "benchy.glb"), text(.format, "glTF Binary"), text(.triangles, "225,154"), text(.vertices, "112,501"),
            text(.parts, "6"), text(.textures, "2"), text(.fileSize, "11.4 MB"), text(.missingFiles, "benchy.mtl"),
        ]
    }

    private func values(_ rows: [SettingsRow]) -> [String] {
        rows.compactMap { if case .info(let value) = $0.control { value } else { nil } }
    }

    // MARK: The rows

    @Test func theRowsFollowTheCoresOrderWithTheirLabels() {
        let rows = ImageInfoRows.make(everyRow)
        #expect(rows.map(\.id) == [
            .imageInfoName, .imageInfoFormat, .imageInfoSize, .imageInfoFileSize, .imageInfoFrames, .imageInfoTaken,
            .imageInfoCamera, .imageInfoLens, .imageInfoExposure, .imageInfoFocal, .imageInfoLocation,
        ])
        #expect(rows.map(\.label) == [
            .imageInfoName, .imageInfoFormat, .imageInfoSize, .imageInfoFileSize, .imageInfoFrames, .imageInfoTaken,
            .imageInfoCamera, .imageInfoLens, .imageInfoExposure, .imageInfoFocal, .imageInfoLocation,
        ].map { Strings.text($0) })
        #expect(values(rows).first == "IMG_0042.jpg")
        #expect(rows.allSatisfy { $0.id.isImageInfo && !$0.id.isStatistics && !$0.id.isRemote })
    }

    @Test func aLocationIsAYesInTheWordsOfTheAppNeverACoordinate() {
        let rows = ImageInfoRows.make(everyRow)
        #expect(values(rows).last == Strings.text(.imageInfoLocationPresent))
    }

    @Test func onlyTheRowsTheCoreGaveAreShownAndAllOfThemAreReadOnly() {
        let rows = ImageInfoRows.make([text(.format, "PNG"), text(.size, "64 \u{00d7} 64")])
        #expect(rows.map(\.id) == [.imageInfoFormat, .imageInfoSize])
        #expect(rows.allSatisfy { if case .info = $0.control { true } else { false } })
        #expect(ImageInfoRows.make([]).isEmpty)
    }

    @Test func aLongValueIsCutOnScreenAndWholeForVoiceOver() {
        let name = String(repeating: "a-very-long-file-name-", count: 8) + ".jpg"
        var model = SettingsPanelModel(rows: ImageInfoRows.make([text(.fileName, name)]), height: 800)
        model.isImageInfo = true
        let (_, view) = mountTestPanel(SettingsPanelView(model: model))
        let children = view.content.accessibilityChildren() as? [NSAccessibilityElement] ?? []
        let row = children.first { $0.accessibilityLabel() == Strings.text(.imageInfoName) }
        #expect(row?.accessibilityValue() as? String == name)
        #expect(view.accessibilityLabel() == Strings.text(.imageInfo))
    }

    // MARK: The panel

    @Test func thePanelHasItsTitleNoFootnoteAndNothingToPressButClose() {
        let rows = ImageInfoRows.make(everyRow)
        var model = SettingsPanelModel(rows: rows, height: 300)
        model.isImageInfo = true
        model.focus = .close
        #expect(model.title == Strings.text(.imageInfo))
        #expect(model.contentHeight == model.rowTop(rows.count) + SettingsPanelModel.statisticsBottomH)
        #expect(model.stops == [.close])
        #expect(model.key(.activate) == .close)
        // Before the first reading there are no rows, and the keys still have somewhere to go.
        var waiting = SettingsPanelModel(rows: [], height: 300)
        waiting.isImageInfo = true
        waiting.focus = .close
        #expect(waiting.key(.activate) == .close)
        #expect(waiting.key(.tab(backwards: false)) == .none)
        // The rows of the next picture keep the place in the list.
        model.scrollBy(10_000)
        let scrolled = model.scroll
        model.setRows(ImageInfoRows.make(Array(everyRow.prefix(8))))
        #expect(model.scroll <= scrolled && model.scroll == min(scrolled, model.maxScroll))
    }

    @Test func aModelsRowsAreLabelledWithTheModelWordsAndKeepTheCoresOrder() {
        let rows = ImageInfoRows.make(modelRows)
        #expect(rows.map(\.id) == [
            .imageInfoName, .imageInfoFormat, .imageInfoTriangles, .imageInfoVertices, .imageInfoParts, .imageInfoTextures,
            .imageInfoFileSize, .imageInfoMissing,
        ])
        // Name, Format and File size are the picture's labels; the others are the model's.
        #expect(rows.map(\.label) == [
            Strings.text(.imageInfoName), Strings.text(.imageInfoFormat), Strings.text(.infoModelTriangles),
            Strings.text(.infoModelVertices), Strings.text(.infoModelParts), Strings.text(.infoModelTextures),
            Strings.text(.imageInfoFileSize), Strings.text(.infoModelMissing),
        ])
        #expect(values(rows) == ["benchy.glb", "glTF Binary", "225,154", "112,501", "6", "2", "11.4 MB", "benchy.mtl"])
        #expect(rows.allSatisfy { $0.id.isImageInfo && !$0.id.isStatistics && !$0.id.isRemote })
        // A model without textures or missing files has fewer rows, never an empty one.
        #expect(ImageInfoRows.make(Array(modelRows.prefix(4))).count == 4)
    }

    @Test func thePictureInformationIsNotASetting() {
        #expect(SettingsRowID.settingsRows.allSatisfy { !$0.isImageInfo })
        #expect(SettingsRowID.allCases.filter(\.isImageInfo).count == 16)
        var settings = Settings.forTests()
        for id in SettingsRowID.allCases where id.isImageInfo {
            #expect(!SettingsRows.apply(SettingsChange(row: id, index: 1), to: &settings), "\(id)")
        }
    }

    // MARK: When it is offered and which reading is shown

    @Test func theCommandIsOfferedForEveryPictureAndForNothingElse() {
        #expect(ImageInfoPanel.offered(hasMedia: true, profile: mediaProfile(kind: .image, duration: 0, image: nil)))
        // An animation is a picture too.
        #expect(ImageInfoPanel.offered(hasMedia: true, profile: mediaProfile(kind: .image, duration: 12, image: nil)))
        for kind in [MediaKind.video, .audio] {
            #expect(!ImageInfoPanel.offered(hasMedia: true, profile: mediaProfile(kind: kind, duration: 100, image: nil)), "\(kind)")
        }
        // A 3D model has an information panel too: the profile's `info` field says so, not `imagePipeline`.
        let model = mediaProfile(kind: .model, duration: 0, image: nil)
        #expect(!model.imagePipeline && model.info)
        #expect(ImageInfoPanel.offered(hasMedia: true, profile: model))
        #expect(!ImageInfoPanel.offered(hasMedia: false, profile: model))
        #expect(!ImageInfoPanel.offered(hasMedia: false, profile: mediaProfile(kind: .image, duration: 0, image: nil)))
        #expect(!ImageInfoPanel.offered(hasMedia: false, profile: defaultMediaProfile()))
    }

    @Test func aReadingOfAReplacedLoadOrOfAClosedPanelIsDropped() {
        #expect(ImageInfoPanel.accepts(askedRun: 3, run: 3, askedLoad: 7, load: 7, isOpen: true))
        // The next picture is on screen already.
        #expect(!ImageInfoPanel.accepts(askedRun: 3, run: 3, askedLoad: 7, load: 8, isOpen: true))
        // The panel was closed, or closed and opened again, since the reading started.
        #expect(!ImageInfoPanel.accepts(askedRun: 3, run: 4, askedLoad: 7, load: 7, isOpen: true))
        #expect(!ImageInfoPanel.accepts(askedRun: 3, run: 3, askedLoad: 7, load: 7, isOpen: false))
        // Nothing is open any more.
        #expect(!ImageInfoPanel.accepts(askedRun: 3, run: 3, askedLoad: 7, load: nil, isOpen: true))
    }
}
