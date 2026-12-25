import AppKit
import LanternaCore
import Testing

@testable import Lanterna

@Suite struct ConvertRulesTests {
    @Test func quittingAsksOnceWhileABatchIsInTheWay() {
        #expect(ConvertRules.closeStep(busy: false, agreed: false, asking: false) == .close)
        #expect(ConvertRules.closeStep(busy: true, agreed: false, asking: false) == .ask)
        #expect(ConvertRules.closeStep(busy: true, agreed: false, asking: true) == .wait)
        #expect(ConvertRules.closeStep(busy: true, agreed: true, asking: false) == .close)
    }

    @Test func theClosingNoticeGoesWhereItIsSeen() {
        let finished = ConvertNotice(text: "done", problem: false, cannotWrite: false)
        let refused = ConvertNotice(text: "refused", problem: true, cannotWrite: true)
        #expect(ConvertRules.place(of: finished, panelShowing: true) == .spoken)
        #expect(ConvertRules.place(of: finished, panelShowing: false) == .message(warning: false))
        #expect(ConvertRules.place(of: refused, panelShowing: true) == .shown)
        #expect(ConvertRules.place(of: refused, panelShowing: false) == .message(warning: true))
    }

    @Test func theProgressIsSaidInWholePercents() {
        #expect(ConvertRules.percent(0) == 0)
        #expect(ConvertRules.percent(0.019) == 1)
        #expect(ConvertRules.percent(1) == 100)
    }

    @Test func whatIsScrolledOutOfSightIsFramedOnTheEdge() {
        let viewport = CGRect(x: 0, y: 60, width: 360, height: 400)
        func seen(_ y: CGFloat) -> CGRect { ConvertRules.seen(CGRect(x: 10, y: y, width: 100, height: 40), in: viewport) }
        #expect(seen(100) == CGRect(x: 10, y: 100, width: 100, height: 40))
        #expect(seen(40) == CGRect(x: 10, y: 60, width: 100, height: 20))
        #expect(seen(440) == CGRect(x: 10, y: 440, width: 100, height: 20))
        #expect(seen(-100) == CGRect(x: 10, y: 60, width: 100, height: 0))
        #expect(seen(900) == CGRect(x: 10, y: 460, width: 100, height: 0))
    }

    @Test func showInFolderFallsBackToTheNearestFolderThatIsThere() {
        let folders: Set<String> = ["/", "/music"]
        func target(_ file: String, there: Set<String> = []) -> ConvertRules.Reveal? {
            ConvertRules.revealTarget(file, exists: { there.contains($0) }, isFolder: { folders.contains($0) })
        }
        #expect(target("/music/a.mp3", there: ["/music/a.mp3"]) == .file("/music/a.mp3"))
        #expect(target("/music/gone/a.mp3") == .folder("/music"))
        #expect(target("/gone/a.mp3") == .folder("/"))
        #expect(ConvertRules.revealTarget("/a.mp3", exists: { _ in false }, isFolder: { _ in false }) == nil)
    }

    @Test func thePanelKeysAreTheOnesOfTheOtherApps() {
        #expect(ConvertRules.key(keyCode: 48, shift: false) == .tab)
        #expect(ConvertRules.key(keyCode: 48, shift: true) == .backTab)
        for code in [UInt16(49), 36, 76] { #expect(ConvertRules.key(keyCode: code, shift: false) == .activate) }
        #expect(ConvertRules.key(keyCode: 53, shift: false) == .escape)
        #expect(ConvertRules.key(keyCode: 119, shift: false) == .end)
        // K still pauses the film.
        #expect(ConvertRules.key(keyCode: 40, shift: false) == nil)
    }

    @Test func thePickerOffersEverythingFirstThenEachKindThenEveryFile() {
        let formats = convertInputFormats()
        let filters = ConvertRules.filters(formats)
        #expect(filters.count == formats.count + 2)
        #expect(filters.first?.title == Strings.mediaFiles)
        #expect(filters.last?.contentTypes.isEmpty == true)
    }
}
