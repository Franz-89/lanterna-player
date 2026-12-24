import AppKit
import LanternaCore

/// Video > Statistics (⌘I): the panel with the readings of the loaded file, read again once a second while it is
/// open and not at all otherwise. Port of `windows/src/panels/statistics.rs`. Main thread only; the readings come
/// from the command queue (`PlayerController.readStatistics`), never from here.
final class StatisticsPanel {
    /// Seconds between two readings while the panel is open.
    static let interval: TimeInterval = 1

    private unowned let controls: ControlsController
    private var timer: Timer?
    /// Changes whenever the readings start or stop: a reading that comes back for an older one is dropped.
    private var run = 0
    /// The file the open panel shows readings of, as the window knows it (`ControlsController.loadID`).
    private var shownLoad: Int?
    private(set) var rows: [SettingsRow] = StatisticsRows.make(nil)
    /// Where the report goes (tests use a pasteboard of their own).
    var pasteboard = NSPasteboard.general

    init(controls: ControlsController) { self.controls = controls }

    var isOpen: Bool { controls.settingsPanel?.statisticsOpen ?? false }
    /// Whether the once-a-second reading is running.
    var isPolling: Bool { timer != nil }
    /// Seconds between the readings of the timer that runs now, 0 when none does.
    var pollInterval: TimeInterval { timer?.timeInterval ?? 0 }

    /// The shortcut and the menu item: opens the panel, or closes it when it is open.
    func toggle() {
        if isOpen {
            controls.settingsPanel?.close()
            return
        }
        guard controls.hasMedia, !controls.window.isPip, controls.player != nil else { return }
        if controls.leaveEditor(for: { [weak self] in self?.toggle() }) { return }
        controls.closeGear()
        start()
    }

    private func start() {
        run += 1
        shownLoad = controls.loadID
        rows = StatisticsRows.make(nil)
        let overlay = controls.overlay()
        overlay.onStatisticsLeft = { [weak self] in self?.stop() }
        overlay.onStatisticsLanguageChanged = { [weak self] in self?.languageChanged() }
        overlay.openStatistics(rows: rows)
        poll()
        timer?.invalidate()
        let timer = Timer(timeInterval: Self.interval, repeats: true) { [weak self] _ in self?.poll() }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    /// The panel closed or another panel took its place: nothing is read any more.
    func stop() {
        timer?.invalidate()
        timer = nil
        run += 1
        shownLoad = nil
    }

    /// Asks for a reading now.
    func poll() {
        guard isOpen, let player = controls.player, let load = controls.loadID else { return }
        let mine = run
        player.readStatistics { [weak self] snapshot in self?.deliver(snapshot, run: mine, load: load) }
    }

    private func deliver(_ snapshot: StatisticsReading?, run mine: Int, load: Int) {
        // Another file or another opening of the panel: the reading belongs to something that is gone.
        guard mine == run, isOpen, controls.loadID == load, let path = controls.info?.path else { return }
        show(snapshot.flatMap { $0.source == path ? $0 : nil })
    }

    private func show(_ stats: StatisticsReading?) {
        let new = StatisticsRows.make(stats)
        guard new != rows else { return }
        rows = new
        controls.settingsPanel?.showStatistics(rows: new)
    }

    /// Another file loaded: the readings of the old one go at once (the panel stays) and the new file is read.
    func fileChanged() {
        guard isOpen else { return }
        shownLoad = controls.loadID
        run += 1
        show(nil)
        poll()
    }

    /// The interface language changed: the labels are said again in the new language.
    func languageChanged() {
        guard isOpen else { return }
        rows = StatisticsRows.make(nil)
        controls.settingsPanel?.showStatistics(rows: rows)
        poll()
    }

    /// The copy button: the displayed readings go to the clipboard as plain text.
    func copyReport() {
        guard isOpen else { return }
        pasteboard.clearContents()
        if pasteboard.setString(StatisticsRows.report(rows), forType: .string) {
            controls.osd(Strings.text(.statisticsCopied))
        } else {
            Log.error("cannot copy the statistics")
            controls.osd(Strings.text(.statisticsCopyFailed), severity: .error)
        }
    }
}
