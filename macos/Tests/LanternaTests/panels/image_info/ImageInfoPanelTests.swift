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

    private func mounted(_ facts: [InfoRow]) -> SettingsPanelView {
        let bridge = PanelBridge.imageInfo(facts: facts, height: 800, host: PanelTextMeasure())
        return mountTestPanel(SettingsPanelView(bridge: bridge)).1
    }

    // MARK: The panel

    @Test func aLongValueIsCutOnScreenAndWholeForVoiceOver() {
        let name = String(repeating: "a-very-long-file-name-", count: 8) + ".jpg"
        let view = mounted([text(.fileName, name)])
        let children = view.content.accessibilityChildren() as? [NSAccessibilityElement] ?? []
        let row = children.first { $0.accessibilityLabel() == Strings.text(.imageInfoName) }
        #expect(row?.accessibilityValue() as? String == name)
        #expect(view.accessibilityLabel() == Strings.text(.imageInfo))
    }

    @Test func theRowsAreReadInTheCoresOrderAfterTheCloseButton() {
        let view = mounted(everyRow)
        let children = view.content.accessibilityChildren() as? [NSAccessibilityElement] ?? []
        let labels = children.compactMap { $0.accessibilityLabel() }
        #expect(labels.first == Strings.settingsClose)
        #expect(Array(labels.dropFirst().prefix(3)) == [.imageInfoName, .imageInfoFormat, .imageInfoSize].map { Strings.text($0) })
        let location = children.first { $0.accessibilityLabel() == Strings.text(.imageInfoLocation) }
        #expect(location?.accessibilityValue() as? String == Strings.text(.imageInfoLocationPresent))
    }

    @Test func aModelsRowsAreLabelledWithTheModelWords() {
        let view = mounted(modelRows)
        let children = view.content.accessibilityChildren() as? [NSAccessibilityElement] ?? []
        let triangles = children.first { $0.accessibilityLabel() == Strings.text(.infoModelTriangles) }
        #expect(triangles?.accessibilityValue() as? String == "225,154")
    }

    @Test func theKeysHaveOnlyTheCloseButtonToGoTo() {
        let view = mounted(everyRow)
        let seen = recordPanelOutcomes(of: view, \.onOutcome)
        view.handle(key: .tab(backwards: false))
        view.handle(key: .activate)
        #expect(seen() == [.close])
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
