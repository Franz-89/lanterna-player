import AppKit
import LanternaCore
import UniformTypeIdentifiers

/// The transcript panel of the window: keeps the view up to date with the core's model and carries out what the
/// pointer, the keys and the screen reader ask of it. The text, the recognition and the translation are the
/// core's (`SpeechController`); here are the menus, the clipboard, the save dialog, the tooltips and the timer.
final class TranscriptController: NSObject {
    private unowned let controls: ControlsController
    private let measurer = TranscriptMeasurer()
    private(set) var isOpen = false
    private var tickTimer: Timer?
    private var tooltipTimer: Timer?
    private var tip: Tip?
    /// The words of the tooltip on screen.
    private var tipText: String?
    /// Where the pointer is over the panel.
    private var pointerAt: CGPoint?
    /// A menu of the panel that is on screen.
    private var menu: NSMenu?

    private enum Tip: Equatable {
        case button(TranscriptPart)
        /// The message, whole: it may be cut.
        case message
    }

    init(controls: ControlsController) {
        self.controls = controls
        super.init()
        controls.view.transcript.owner = self
    }

    private var view: TranscriptView { controls.view.transcript }
    private var core: SpeechController? { controls.speech.core }

    /// The panel is on screen: open in a compact window that is not full screen.
    private var isShown: Bool { isOpen && !view.isHidden }

    private var covered: Bool { controls.settingsOpen || controls.gearOpen }

    // MARK: Opening and what the core reports (main thread)

    /// The window opened or closed the panel.
    func setOpen(_ open: Bool) {
        guard open != isOpen, let core else { return }
        isOpen = open
        if open {
            core.transcriptOpen(width: Double(view.bounds.width), height: Double(view.bounds.height))
            refresh()
        } else {
            menu?.cancelTracking()
            hideTooltip()
            tickTimer?.invalidate()
            tickTimer = nil
            pointerAt = nil
            core.transcriptClose()
            view.show(nil)
        }
    }

    /// The core has something new; `anotherFile`: the panel is about to show another file.
    func changed(anotherFile: Bool) {
        // What was to be chosen there was for the file before.
        if anotherFile { menu?.cancelTracking() }
        refresh()
    }

    /// The interface language or the fonts changed: the words are new and the lines are measured again.
    func languageChanged() {
        guard isOpen else { return }
        core?.transcriptResize(
            width: Double(view.bounds.width), height: Double(view.bounds.height), fonts: true, measurer: measurer)
        refresh()
    }

    func resized() {
        // A panel off screen keeps the size it had.
        guard isShown, view.bounds.width > 0, view.bounds.height > 0 else { return }
        core?.transcriptResize(
            width: Double(view.bounds.width), height: Double(view.bounds.height), fonts: false, measurer: measurer)
        reload()
    }

    private func refresh() {
        guard isOpen, let core else { return }
        let said = core.transcriptRefresh(measurer: measurer)
        reload()
        if let said { Announcer.say(TranscriptWords.message(said), from: view) }
    }

    /// Takes what the model has now.
    private func reload() {
        guard isOpen, let core else { return }
        var snapshot = core.transcriptSnapshot()
        // Under a pointer at rest there may be another line now, or no button any more.
        if let pointerAt, snapshot?.pressed == nil,
            core.transcriptHover(at: covered ? nil : layoutPoint(pointerAt)) != snapshot?.hot {
            snapshot = core.transcriptSnapshot()
        }
        view.show(snapshot)
        updateTip()
        tickTimer?.invalidate()
        tickTimer = nil
        guard let wait = snapshot?.tickAfter else { return }
        schedule(after: min(max(wait, 0.02), 60))
    }

    private func schedule(after seconds: TimeInterval) {
        let timer = Timer(timeInterval: seconds, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, self.isOpen, let core = self.core else { return }
                if core.transcriptTick(measurer: self.measurer) {
                    self.reload()
                } else {
                    self.schedule(after: 1)
                }
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        tickTimer = timer
    }

    private func layoutPoint(_ point: CGPoint) -> LayoutPoint { LayoutPoint(x: Double(point.x), y: Double(point.y)) }

    // MARK: Pointer

    func pointer(at point: CGPoint?) {
        pointerAt = point
        guard isOpen, let core else { return }
        // Under an open panel of the window nothing lights up.
        _ = core.transcriptHover(at: covered ? nil : point.map(layoutPoint))
        view.show(core.transcriptSnapshot())
        updateTip()
    }

    /// A panel of the window opened over the transcript, or closed.
    func coverChanged() {
        if isOpen { pointer(at: pointerAt) }
    }

    func press(at point: CGPoint) {
        hideTooltip()
        controls.clearBarFocus()
        core?.transcriptPress(x: Double(point.x), y: Double(point.y))
        reload()
    }

    func release(at point: CGPoint) {
        guard let core else { return }
        perform(core.transcriptRelease(x: Double(point.x), y: Double(point.y)))
    }

    func scroll(by points: CGFloat) {
        guard isShown, !covered, points != 0 else { return }
        core?.transcriptScroll(by: Double(points), measurer: measurer)
        reload()
    }

    /// The press of a screen reader.
    func activate(_ part: TranscriptPart) {
        guard let core, isShown, !covered else { return }
        perform(core.transcriptClick(part: part))
    }

    /// A screen reader asks for the keyboard on `part`: the list scrolls to it, and more lines come with it.
    func focus(_ part: TranscriptPart) {
        guard let core, isShown, !covered, view.snapshot?.focus != part else { return }
        controls.clearBarFocus()
        core.transcriptFocus(part: part, measurer: measurer)
        reload()
        focusMoved()
    }

    // MARK: Keys

    /// A key while the panel shows its focus ring. False: it is for the player.
    func handleKey(_ event: NSEvent) -> Bool {
        guard isShown, !covered, view.snapshot?.focus != nil, let core,
            event.modifierFlags.intersection([.command, .control, .option]).isEmpty,
            !(controls.window.firstResponder is NSText)
        else { return false }
        let backwards = event.modifierFlags.contains(.shift)
        let key: TranscriptKey
        switch event.keyCode {
        case 126: key = .up
        case 125: key = .down
        case 116: key = .pageUp
        case 121: key = .pageDown
        case 115: key = .home
        case 119: key = .end
        case KeyMap.escape: key = .escape
        case 49, KeyMap.returnKey, KeyMap.keypadEnter:
            if event.isARepeat { return true }
            key = .activate
        case 48: key = .tab(backwards: backwards)
        default: return false
        }
        let result = core.transcriptKey(key: key, measurer: measurer)
        if result.leaves {
            // Round to the other stops of the window.
            core.transcriptBlur()
            reload()
            if !controls.focusBarEnd(backwards: backwards) { _ = enter(backwards: backwards) }
            return true
        }
        perform(result.command)
        if key != .activate, key != .escape { focusMoved() }
        return true
    }

    /// Tab comes into the panel from the player. False when it has no stop to give.
    func enter(backwards: Bool) -> Bool {
        guard isShown, let core, core.transcriptEnter(backwards: backwards, measurer: measurer) else { return false }
        reload()
        focusMoved()
        return true
    }

    /// The keyboard is elsewhere: the ring goes.
    func blur() {
        guard isOpen, view.snapshot?.focus != nil else { return }
        core?.transcriptBlur()
        reload()
    }

    private func focusMoved() {
        guard let part = view.snapshot?.focus, let element = view.element(of: part) else { return }
        NSAccessibility.post(element: element, notification: .focusedUIElementChanged)
    }

    // MARK: What a click or a key asks

    private func perform(_ command: TranscriptCommand) {
        switch command {
        case .nothing: reload()
        case .close:
            // The keyboard goes back to the button that opens the panel.
            let hadKeys = view.snapshot?.focus != nil
            controls.closeAudioPanel()
            if hadKeys, controls.bar.isFocusable(controls.bar.transcript) { controls.setBarFocus(controls.bar.transcript) }
        case .seek(let seconds):
            controls.player?.seek(to: seconds, precision: .exact)
            reload()
        case .translateMenu(let frame):
            reload()
            guard let core else { return }
            Strings.handOverTexts()
            showMenu(core.transcriptLanguageMenu(), at: CGRect(frame))
        case .languageMenu(let frame):
            reload()
            Strings.handOverTexts()
            showMenu(spokenLanguageMenuEntries(chosen: controls.player?.settings?.speechLanguage), at: CGRect(frame))
        case .copy(let text):
            NSPasteboard.general.clearContents()
            notice(NSPasteboard.general.setString(text, forType: .string) ? .copied : .copyFailed)
        case .save:
            reload()
            save()
        }
    }

    private func showMenu(_ entries: [MenuEntry], at frame: CGRect) {
        hideTooltip()
        controls.dismissTransient()
        let menu = makeMenu(entries)
        self.menu = menu
        controls.menuOpen = true
        controls.reschedule()
        menu.popUp(positioning: nil, at: NSPoint(x: frame.minX, y: frame.maxY + 4), in: view)
        controls.menuOpen = false
        self.menu = nil
        controls.activity()
    }

    private func makeMenu(_ entries: [MenuEntry]) -> NSMenu {
        let menu = NSMenu()
        menu.autoenablesItems = false
        for entry in entries {
            switch entry {
            case .separator: menu.addItem(.separator())
            case .item(let action, _, _, _, _, let checked, let enabled):
                let item = NSMenuItem(title: entry.shownTitle, action: #selector(pick(_:)), keyEquivalent: "")
                item.target = self
                item.state = checked ? .on : .off
                item.isEnabled = enabled
                item.representedObject = Pick(action: action)
                menu.addItem(item)
            case .submenu(let title, let enabled, let items):
                let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
                item.submenu = makeMenu(items)
                item.isEnabled = enabled
                menu.addItem(item)
            }
        }
        return menu
    }

    private final class Pick: NSObject {
        let action: MenuAction
        init(action: MenuAction) { self.action = action }
    }

    @objc private func pick(_ item: NSMenuItem) {
        switch (item.representedObject as? Pick)?.action {
        case .transcriptLanguage(let code): core?.transcriptTranslate(code: code)
        case .spokenLanguage(let code):
            controls.speech.setSpokenLanguage(code)
            refresh()
        default: break
        }
    }

    // MARK: Copy and Save

    private func notice(_ notice: TranscriptNotice) {
        guard let core else { return }
        let said = core.transcriptNotice(notice: notice, measurer: measurer)
        if said.shown {
            reload()
            Announcer.say(said.text, from: view)
        } else {
            // The panel was closed meanwhile: the message over the player says it.
            controls.osd(said.text, severity: notice == .copyFailed || notice == .saveFailed ? .error : .info)
        }
    }

    /// Asks where, then writes what the panel had when Save was pressed.
    private func save() {
        guard let core, let offer = core.transcriptSaveBegin() else { return }
        hideTooltip()
        controls.dismissTransient()
        let panel = NSSavePanel()
        if let folder = offer.folder { panel.directoryURL = URL(fileURLWithPath: folder, isDirectory: true) }
        panel.nameFieldStringValue = offer.name
        panel.canCreateDirectories = true
        let format = SaveFormatPopUp.attach(to: panel)
        // Not modal: playback keeps running while the panel is open.
        panel.begin { [weak self] response in
            _ = format
            let path = response == .OK ? panel.url?.path : nil
            if let outcome = core.transcriptSaveFinish(path: path) { self?.notice(outcome) }
        }
    }

    // MARK: Tooltips

    /// What the pointer rests on, when it has something to say there.
    private func tipUnderPointer() -> Tip? {
        guard isShown, !covered, let pointerAt, let snapshot = view.snapshot, snapshot.pressed == nil else { return nil }
        if let hot = snapshot.hot {
            if case .line = hot { return nil }
            return .button(hot)
        }
        guard let note = snapshot.note, CGRect(note.frame).contains(pointerAt), snapshot.lines > 0,
            TranscriptWords.width(TranscriptWords.message(note.message), font: TranscriptWords.textFont) > CGFloat(note.frame.width)
        else { return nil }
        return .message
    }

    private func updateTip() {
        let new = tipUnderPointer()
        if new == tip {
            // The words under a resting pointer changed.
            if let shown = tipText, let new, let now = content(of: new), now.text != shown { showTooltip() }
            return
        }
        hideTooltip()
        tip = new
        guard new != nil else { return }
        let timer = Timer(timeInterval: Theme.barTooltipDelay, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.showTooltip() }
        }
        RunLoop.main.add(timer, forMode: .common)
        tooltipTimer = timer
    }

    /// What the tooltip of `tip` says and where it belongs.
    private func content(of tip: Tip) -> (text: String, frame: CGRect)? {
        guard let snapshot = view.snapshot else { return nil }
        switch tip {
        case .button(let part):
            guard let button = snapshot.buttons.first(where: { $0.part == part }) else { return nil }
            return (button.whyOff ?? TranscriptWords.name(button, spoken: snapshot.spoken), CGRect(button.frame))
        case .message:
            guard let note = snapshot.note else { return nil }
            return (TranscriptWords.message(note.message), CGRect(note.frame))
        }
    }

    private func showTooltip() {
        tooltipTimer = nil
        guard let tip, tip == tipUnderPointer(), !controls.menuOpen, let shown = content(of: tip) else { return }
        tipText = shown.text
        let place = controls.view.convert(shown.frame, from: view)
        controls.view.tooltip.show(
            text: shown.text, withThumb: false, aspect: 16.0 / 9.0, anchorX: place.midX, barTop: place.minY,
            containerWidth: controls.view.contentWidth)
    }

    private func hideTooltip() {
        tooltipTimer?.invalidate()
        tooltipTimer = nil
        tipText = nil
        guard tip != nil else { return }
        tip = nil
        controls.view.tooltip.hide()
    }
}

/// The save panel's choice between the two formats of a transcript.
private final class SaveFormatPopUp: NSObject {
    private let button = NSPopUpButton(frame: .zero, pullsDown: false)
    private unowned let panel: NSSavePanel
    private let types: [UTType] = [.plainText, UTType(filenameExtension: "srt") ?? .plainText]

    private init(panel: NSSavePanel) {
        self.panel = panel
        super.init()
    }

    /// The panel with this menu as its accessory view; keep the returned object alive while the panel is open.
    static func attach(to panel: NSSavePanel) -> SaveFormatPopUp {
        let popUp = SaveFormatPopUp(panel: panel)
        popUp.button.addItems(withTitles: ["TXT", Strings.text(.subtitleFiles)])
        popUp.button.target = popUp
        popUp.button.action = #selector(SaveFormatPopUp.changed)
        let label = NSTextField(labelWithString: Strings.openFilterLabel)
        let container = NSStackView(views: [label, popUp.button])
        container.orientation = .horizontal
        container.spacing = 8
        // The compact save panel puts the view against its left edge.
        container.edgeInsets = NSEdgeInsets(top: 8, left: 20, bottom: 8, right: 20)
        panel.accessoryView = container
        popUp.changed()
        return popUp
    }

    /// The name takes the extension of the chosen format.
    @objc private func changed() {
        panel.allowedContentTypes = [types[max(button.indexOfSelectedItem, 0)]]
    }
}
