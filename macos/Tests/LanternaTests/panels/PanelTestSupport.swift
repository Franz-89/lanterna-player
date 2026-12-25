import AppKit
import LanternaCore

@testable import Lanterna

/// Puts `panel` in an offscreen titled window, where the real panel sits: 12 from the top and right edges of a
/// 1000 by 800 content area, 360 by 776. Returns the window (keep it alive for the test) and the laid out panel.
@MainActor
func mountTestPanel<View: NSView>(_ panel: View) -> (NSWindow, View) {
    _ = NSApplication.shared
    let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 1000, height: 800), styleMask: [.titled], backing: .buffered, defer: true)
    panel.frame = NSRect(x: 628, y: 12, width: 360, height: 776)
    window.contentView!.addSubview(panel)
    panel.layoutSubtreeIfNeeded()
    return (window, panel)
}

/// Installs a recorder on the outcome callback of `panel` and returns what it has seen so far when called.
@MainActor
func recordPanelOutcomes<Panel: NSView, Outcome>(
    of panel: Panel, _ callback: ReferenceWritableKeyPath<Panel, ((Outcome) -> Void)?>
) -> () -> [Outcome] {
    var seen: [Outcome] = []
    panel[keyPath: callback] = { seen.append($0) }
    return { seen }
}

/// The settings of a test: Italian tracks, everything else as the app starts.
func testSettings(_ edit: (inout Settings) -> Void = { _ in }) -> Settings {
    var s = Settings(
        audioLanguages: ["it"], subtitleLanguages: ["it"], subtitleMode: .auto, subtitleScale: .normal, subtitleBackground: false,
        volume: 100, rememberPosition: true, rememberRecent: true, clearerDialogue: false, audioPassthrough: false, audioDevice: nil,
        hardwareDecoding: true, seekStepSecs: 5, volumeStep: 5,
        autoUpdate: nil, uiLanguage: nil, windowSize: .original, window: nil, levelHorizon: true, castQuality: .auto, castAutoSearch: true, castKnownTvs: [],
        speechModel: .auto, speechLanguage: nil, speechTurboRtf: nil, translationChoice: .auto, translateAuto: false, translateNeverAsk: false, saveSubtitlesNextToVideo: true, skipIntro: .ask, autoNextEpisode: true, sleepAction: .pause)
    edit(&s)
    return s
}

/// A Mac with an Apple chip that runs both translation models.
func testHardware() -> HardwareState {
    HardwareState(
        chip: "Apple M2 Pro", memoryGb: 16, hasGpu: true, light: .available, accurate: .available, accurateMaySlowDown: false,
        speechAccurateFits: true)
}

/// The panel of the settings, `height` points tall, measured by the app's own host.
func testSettingsBridge(_ settings: Settings = testSettings(), height: CGFloat = 776) -> PanelBridge {
    PanelBridge.settings(settings: settings, hardware: testHardware(), speechBytes: 0, height: Double(height), host: PanelTextMeasure())
}
