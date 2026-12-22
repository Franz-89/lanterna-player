import AppKit
import Testing
import UniformTypeIdentifiers
@testable import Lanterna

@Suite @MainActor struct FileTypePopUpTests {
    @Test func theKindComesFirstAndAllFilesLiftsTheFilter() throws {
        let panel = NSOpenPanel()
        let cube = try #require(UTType(filenameExtension: "cube"))
        let popUp = FileTypePopUp.attach(to: panel, kindTitle: Strings.text(.lutFiles), types: [cube])
        #expect(panel.allowedContentTypes == [cube])
        #expect(panel.accessoryView === popUp.view)
        let button = try #require((popUp.view as? NSStackView)?.views.compactMap { $0 as? NSPopUpButton }.first)
        #expect(button.itemTitles == [Strings.text(.lutFiles), Strings.allFiles])
        button.selectItem(at: 1)
        _ = button.target?.perform(button.action, with: button)
        #expect(panel.allowedContentTypes.isEmpty, "every file can be picked")
        button.selectItem(at: 0)
        _ = button.target?.perform(button.action, with: button)
        #expect(panel.allowedContentTypes == [cube])
    }
}
