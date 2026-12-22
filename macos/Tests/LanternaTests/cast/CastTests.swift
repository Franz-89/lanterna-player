import CoreGraphics
import Foundation
import LanternaCore
import Testing
@testable import Lanterna

@Suite struct CastTests {
    private func device(_ id: UInt64, _ name: String, _ model: String = "") -> CastDeviceItem {
        CastDeviceItem(id: id, name: name, model: model)
    }

    private func session(
        phase: CastPhase = .playing, position: Double = 30, duration: Double = 120, volume: Double = 40, muted: Bool = false
    ) -> CastSessionInfo {
        CastSessionInfo(deviceName: "Salotto", phase: phase, position: position, duration: duration, volume: volume, muted: muted, leaving: false, takesCommands: true)
    }

    private var local: PlaybackState {
        PlaybackState(
            path: "/a.mp4", position: 5, duration: 100, paused: true, volume: 90, muted: false, speed: 2, audioPassthrough: false, addressSeekable: false, addressPreview: false,
            audioTrack: 1, subtitleTrack: nil, secondarySubtitleTrack: nil, eofReached: true, buffering: false, buffered: 50)
    }

    // MARK: The bar

    @Test func theCastButtonSitsBetweenPictureInPictureAndFullscreenWithoutOverlapOrSqueezingTheSeekBar() {
        for width in [960.0, 800, 700] as [CGFloat] {
            let frames = BarLayout.frames(width: width, cast: true)
            let cast = frames[.cast]!
            #expect(cast.minX >= frames[.settings]!.maxX, "\(width)")
            #expect(cast.maxX <= frames[.fullscreen]!.minX, "\(width)")
            #expect(cast.minY == frames[.fullscreen]!.minY)
            #expect(cast.width == Theme.buttonSize)
            #expect(frames[.seek]!.width >= Theme.seekMinW - 0.01)
            for (item, rect) in frames where item != .cast && item != .seek && item != .subtitles && item != .fullscreen {
                #expect(rect.maxX <= cast.minX + 0.01 || rect.minX >= cast.maxX - 0.01, "\(item) overlaps the cast button at \(width)")
            }
        }
    }

    @Test func theCastButtonIsOnlyThereWhenAskedForAndWhenTheBarIsWideEnough() {
        #expect(BarLayout.frames(width: 960)[.cast] == nil)
        #expect(BarLayout.frames(width: 960, cast: true)[.cast] != nil)
        // It is the second control to go as the bar narrows: at the narrowest bar it is gone, with the others kept.
        #expect(BarLayout.frames(width: Theme.barFullMinW, cast: true)[.cast] == nil)
        #expect(BarLayout.frames(width: Theme.barFullMinW, cast: true)[.seek] != nil)
        #expect(BarLayout.frames(width: 500, mode: .compact)[.cast] == nil)
        #expect(BarLayout.frames(width: 500, mode: .compact, cast: true)[.cast] != nil)
    }

    @Test func theSeekBarShrinksByTheButtonBeforeItIsWideEnough() {
        let without = BarLayout.frames(width: 960)[.seek]!.width
        let with = BarLayout.frames(width: 960, cast: true)[.seek]!.width
        #expect(without - with == Theme.buttonSize + Theme.barButtonGap)
    }

    // MARK: What the window shows while casting

    @Test func theWindowShowsTheTvWhileCasting() {
        #expect(CastModel.overlay(local, session: nil) == local)
        let shown = CastModel.overlay(local, session: session(phase: .paused, position: 33, duration: 200, volume: 40, muted: true))
        #expect((shown.position, shown.duration, shown.paused, shown.volume, shown.muted) == (33, 200, true, 40, true))
        #expect(shown.buffered == 0 && !shown.eofReached && shown.speed == 1)
        #expect(shown.audioTrack == 1, "the tracks are the local player's")
        // Until the TV says how long the file is, the local duration stays.
        #expect(CastModel.overlay(local, session: session(duration: 0)).duration == 100)
        // Anything but paused counts as playing: the bar shows the pause button while the TV loads.
        for phase in [CastPhase.connecting, .waiting, .playing, .error] {
            #expect(!CastModel.overlay(local, session: session(phase: phase)).paused)
        }
    }

    @Test func theStatusLineNamesTheTvAndItsState() {
        #expect(CastModel.statusText(nil) == "")
        let text = CastModel.statusText(session(phase: .playing))
        #expect(text.contains("Salotto") && text.contains(CastModel.phaseText(.playing)))
        #expect(CastModel.phaseText(.paused) != CastModel.phaseText(.playing))
    }

    @Test func theStatusCapsuleIsCenteredAndKeepsClearOfTheMessageLine() {
        #expect(CastStatusView.pillWidth(textWidth: 100, maxWidth: 520) == 100 + 2 * Theme.osdPadX + Theme.osdPillSlack)
        #expect(CastStatusView.pillWidth(textWidth: 900, maxWidth: 520) == 520)
        #expect(CastStatusView.pillWidth(textWidth: 2000, maxWidth: 2000) == Theme.osdW)
        #expect(Theme.osdW == 760)
        #expect(CastStatusView.pillWidth(textWidth: 900, maxWidth: 300) == 300)
        let below = Theme.osdTop + Theme.osdPillH + 8
        #expect(CastStatusView.top(areaHeight: 600, pip: false, compact: false) == (600 - Theme.osdPillH) / 2)
        #expect(CastStatusView.top(areaHeight: 100, pip: false, compact: false) == below, "a small window")
        #expect(CastStatusView.top(areaHeight: 600, pip: false, compact: true) == below)
        #expect(CastStatusView.top(areaHeight: 600, pip: true, compact: false) == Theme.pipOsdTop + Theme.osdPillH + 8)
    }

    @Test func noticesSayWhatHappenedAndHowSerious() {
        for notice in [CastNotice.acceptHint, .noConnection, .subtitleUnavailable, .colorsDiffer, .commandFailed, .ended, .stoppedOnTv, .lost, .failed, .noEncoder] {
            #expect(!CastModel.notice(notice).text.isEmpty)
        }
        #expect(CastModel.notice(.acceptHint).severity == .info && CastModel.notice(.acceptHint).hold == Theme.osdHoldLong)
        #expect(CastModel.notice(.ended).severity == .info)
        #expect(CastModel.notice(.noConnection).severity == .warning)
        #expect(CastModel.notice(.colorsDiffer).severity == .warning)
        #expect(CastModel.notice(.lost).severity == .error)
        #expect(CastModel.notice(.failed).severity == .error)
        #expect(CastModel.notice(.noEncoder).severity == .error)
    }

    // MARK: Menus

    private func titles(_ entries: [MenuEntry]) -> [String] { entries.map { $0.title ?? "-" } }

    @Test func theCastListShowsTheTvsWithTheirModelThenTheSearch() {
        let entries = MenuModel.cast(CastMenuState(devices: [device(7, "Salotto", "OLED55C31LA"), device(9, "Camera")]))
        #expect(entries.map(\.shownTitle) == ["Salotto  (OLED55C31LA)", "Camera", "", Strings.text(.menuCastSearch)])
        guard case .item(.castTo(7), _, _, _, _, _, true) = entries[0], case .item(.castSearch, _, _, _, _, _, true) = entries[3] else {
            Issue.record("unexpected entries \(entries)")
            return
        }
    }

    @Test func theCastListSaysWhenNothingWasFoundOrItIsSearching() {
        let none = MenuModel.cast(CastMenuState())
        #expect(titles(none) == [Strings.text(.menuCastNone), "-", Strings.text(.menuCastSearch)])
        guard case .item(_, _, _, _, _, _, false) = none[0] else { Issue.record("not disabled"); return }
        let searching = MenuModel.cast(CastMenuState(searching: true))
        guard case .item(.castSearch, let title, _, _, _, _, false)? = searching.last else { Issue.record("no search entry"); return }
        #expect(title == Strings.text(.menuCastSearching))
    }

    @Test func whileCastingTheListOffersToStop() {
        let entries = MenuModel.cast(CastMenuState(devices: [device(1, "TV")], casting: true))
        guard case .item(.castStop, let title, _, _, _, _, true) = entries[0] else { Issue.record("no stop entry"); return }
        #expect(title == Strings.text(.menuCastStop))
        #expect(!entries.contains { if case .item(.castTo, _, _, _, _, _, _) = $0 { true } else { false } })
    }

    @Test func theContextMenuHasTheCastListAfterPictureInPictureAndNeedsAFile() {
        var state = MenuState()
        state.hasMedia = true
        state.cast = CastMenuState(devices: [device(1, "TV")])
        let menu = MenuModel.contextMenu(state)
        let names = titles(menu)
        let cast = names.firstIndex(of: Strings.text(.menuCast))!
        #expect(names[cast - 1] == Strings.pictureInPicture)
        guard case .submenu(_, true, let items) = menu[cast] else { Issue.record("no cast submenu"); return }
        #expect(titles(items).first == "TV")
        state.hasMedia = false
        guard case .submenu(_, false, _) = MenuModel.contextMenu(state)[cast] else { Issue.record("enabled without a file"); return }
        #expect(MenuRules.isEnabled(.castMenu, MenuFacts(hasMedia: true)))
        #expect(!MenuRules.isEnabled(.castMenu, MenuFacts(hasMedia: false)))
    }

    @Test func theSubtitleStyleEntryAppearsOnlyWhenShownAndSaysWhenThereIsNoEncoder() {
        func entry(_ style: SubStyleMenuState) -> MenuEntry? {
            var s = MenuState()
            s.hasMedia = true
            s.subStyle = style
            for case .submenu(let title, _, let items) in MenuModel.part(.subtitles, s) where title == Strings.text(.subtitleAppearance) {
                return items.first { if case .item(.toggleKeepSubStyle, _, _, _, _, _, _) = $0 { true } else { false } }
            }
            return nil
        }
        #expect(entry(SubStyleMenuState()) == nil)
        guard case .item(_, let title, _, _, _, let checked, let enabled)? = entry(SubStyleMenuState(shown: true, on: true)) else {
            Issue.record("no entry")
            return
        }
        #expect(title == Strings.text(.menuKeepSubStyle) && checked && enabled)
        guard case .item(_, let blocked, _, _, _, false, false)? = entry(SubStyleMenuState(shown: true, on: true, noEncoder: true)) else {
            Issue.record("no blocked entry")
            return
        }
        #expect(blocked == Strings.text(.menuKeepSubStyleNoEncoder))
    }

    // MARK: Settings

    @Test func theQualityRowWritesAndReadsTheSettings() {
        var s = Settings(
            audioLanguages: [], subtitleLanguages: [], subtitleMode: .auto, subtitleScale: .normal, subtitleBackground: false,
            volume: 100, rememberPosition: true, rememberRecent: true, clearerDialogue: false, audioPassthrough: false, audioDevice: nil,
            hardwareDecoding: true, seekStepSecs: 5, volumeStep: 5, autoUpdate: nil, uiLanguage: nil, windowSize: .original,
            window: nil, levelHorizon: true, castQuality: .auto, castKnownTvs: [],
            speechModel: .auto, speechLanguage: nil, speechTurboRtf: nil, translationChoice: .auto, translateAuto: false, translateNeverAsk: false, saveSubtitlesNextToVideo: true, skipIntro: .ask, autoNextEpisode: true, sleepAction: .pause)
        func row() -> SettingsRow { SettingsRows.rows(for: s).first { $0.id == .castQuality }! }
        #expect(row().selected == 0 && row().optionCount == 4)
        #expect(row().label == Strings.text(.settingCastQuality) && row().hint == Strings.text(.settingCastQualityHint))
        for (index, quality) in [(1, CastQuality.p1080), (2, .p720), (3, .p2160)] {
            #expect(SettingsRows.apply(SettingsChange(row: .castQuality, index: index), to: &s))
            #expect(s.castQuality == quality)
            #expect(row().selected == index)
        }
        #expect(!SettingsRows.apply(SettingsChange(row: .castQuality, index: 3), to: &s), "no change, no save")
        #expect(SettingsRows.apply(SettingsChange(row: .castQuality, index: 0), to: &s))
        #expect(s.castQuality == .auto)
        #expect(row().selectedLabel == Strings.text(.castQualityAuto))
    }

    // MARK: ffmpeg

    @Test func ffmpegIsFoundNextToTheBundledLibmpvThenInHomebrewOnlyInDebugBuilds() {
        let bundle = Bundle.main
        let frameworks = bundle.privateFrameworksURL?.appendingPathComponent("ffmpeg").path
        let macOS = bundle.executableURL?.deletingLastPathComponent().appendingPathComponent("ffmpeg").path
        let brew = FfmpegLocator.debugFallbacks[0]
        #expect(FfmpegLocator.find(environment: [:], bundle: bundle, debug: false, exists: { _ in false }) == nil)
        #expect(FfmpegLocator.find(environment: [:], bundle: bundle, debug: false, exists: { $0 == brew }) == nil, "a release build never uses Homebrew's")
        #expect(FfmpegLocator.find(environment: [:], bundle: bundle, debug: true, exists: { $0 == brew }) == brew)
        if let frameworks {
            #expect(FfmpegLocator.find(environment: [:], bundle: bundle, debug: true, exists: { $0 == frameworks || $0 == brew }) == frameworks, "the bundled one wins")
        }
        if let macOS {
            #expect(FfmpegLocator.find(environment: [:], bundle: bundle, debug: false, exists: { $0 == macOS }) == macOS)
        }
        #expect(FfmpegLocator.find(environment: ["LANTERNA_FFMPEG": "/x/ffmpeg"], bundle: bundle, debug: false, exists: { $0 == "/x/ffmpeg" }) == "/x/ffmpeg")
    }
}
