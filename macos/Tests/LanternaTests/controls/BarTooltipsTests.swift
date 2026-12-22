import AppKit
import LanternaCore
import Testing
@testable import Lanterna

@Suite struct BarTooltipsTests {
    @Test func buttonsNameWhatAClickDoesWithTheKey() {
        var c = BarTooltips.Context()
        #expect(BarTooltips.text(.playPause, c) == "\(Strings.pause) (k)")
        c.paused = true
        #expect(BarTooltips.text(.playPause, c) == "\(Strings.play) (k)")
        c.ended = true
        #expect(BarTooltips.text(.playPause, c) == "\(Strings.text(.accReplay)) (k)")
        #expect(BarTooltips.text(.previous, c) == "\(Strings.previousFile) (p)")
        #expect(BarTooltips.text(.next, c) == "\(Strings.nextFile) (n)")
        #expect(BarTooltips.text(.mute, c) == "\(Strings.mute) (m)")
        c.muted = true
        #expect(BarTooltips.text(.mute, c) == "\(Strings.unmute) (m)")
        #expect(BarTooltips.text(.pip, c) == "\(Strings.pictureInPicture) (i)")
        #expect(BarTooltips.text(.fullscreen, c) == "\(Strings.fullscreen) (f)")
        c.fullscreen = true
        #expect(BarTooltips.text(.fullscreen, c) == "\(Strings.windowed) (f)")
        c.scope = .image
        #expect(BarTooltips.text(.info, c) == "\(Strings.text(.imageInfo)) (i)")
        #expect(BarTooltips.text(.previous, c) == "\(Strings.previousFile) (←)", "the key made for pictures")
    }

    @Test func theMotionButtonOffersToPlayThenToStopWithItsKey() {
        var c = BarTooltips.Context(scope: .image)
        #expect(BarTooltips.text(.motion, c) == "\(Strings.text(.motionPlay)) (l)")
        c.motionOn = true
        #expect(BarTooltips.text(.motion, c) == "\(Strings.text(.motionStop)) (l)")
    }

    @Test func buttonsWithoutAKeyShowOnlyTheName() {
        let c = BarTooltips.Context()
        #expect(BarTooltips.text(.settings, c) == Strings.settingsTitle)
        #expect(BarTooltips.text(.cast, c) == Strings.text(.accCast))
        #expect(BarTooltips.text(.restore, c) == Strings.pipRestore)
        #expect(BarTooltips.text(.close, c) == Strings.pipClose)
    }

    @Test func subtitlesSayWhenThereAreNone() {
        var c = BarTooltips.Context()
        #expect(BarTooltips.text(.subtitles, c) == Strings.text(.subtitlesUnavailable))
        c.hasSubtitles = true
        #expect(BarTooltips.text(.subtitles, c) == "\(Strings.subtitles) (c)")
    }

    @Test func timesOfferTheOtherForm() {
        var c = BarTooltips.Context()
        #expect(BarTooltips.text(.time, c) == Strings.text(.showRemainingTime))
        c.showRemaining = true
        #expect(BarTooltips.text(.time, c) == Strings.text(.showElapsedTime))
    }

    @Test func symbolKeysStandTogetherTheMacWay() {
        #expect(tooltipKey(command: .toggleFullscreen, scope: .timed) == "f")
        #expect(tooltipKey(command: .seekSecs(-10), scope: .timed) == "j")
        #expect(tooltipKey(command: .seekStep(-1), scope: .timed) == "←")
    }
}
