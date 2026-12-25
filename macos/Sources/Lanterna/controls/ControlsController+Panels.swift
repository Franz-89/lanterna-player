import AppKit
import LanternaCore

extension ControlsController {
    // MARK: Settings panel

    var settingsOpen: Bool { settingsPanel?.isOpen ?? false }

    /// ⌘, and the menu item: opens the panel, or closes it when it is open (over the About panel it swaps).
    #if DEBUG
    func debugScrollSettings(_ delta: CGFloat) { overlay().debugScroll(delta) }
    #endif

    func toggleSettings() {
        guard !window.isPip else { return }
        if leaveEditor(for: { [weak self] in self?.toggleSettings() }) { return }
        closeGear()
        overlay().toggle()
    }

    /// F1 and the Help item: opens the keyboard shortcuts panel, or closes it when it is open.
    func toggleShortcuts() {
        guard !window.isPip else { return }
        if leaveEditor(for: { [weak self] in self?.toggleShortcuts() }) { return }
        closeGear()
        overlay().toggleShortcuts()
    }

    /// ⌘I and the Video menu: opens the playback statistics, or closes them when they are open.
    func toggleStatistics() { statistics.toggle() }

    /// I on a picture, the bar's Information button and the Video menu: opens the information panel of the picture, or
    /// closes it when it is open.
    func toggleImageInfo() { imageInfoPanel.toggle() }

    /// Playback > Phone remote control…: opens the panel with the QR code, switching the remote on when it is off.
    func showPhoneRemote() { phoneRemote.open() }

    /// "Convert…": opens the panel of the file conversion.
    func showConvert() { convert.show() }

    /// "Informazioni su Lanterna": opens the About panel in the settings' place.
    func showAbout() {
        guard !window.isPip else { return }
        if leaveEditor(for: { [weak self] in self?.showAbout() }) { return }
        closeGear()
        overlay().openAbout()
    }

    /// The panel controller the settings and the About panel share, built the first time one is needed.
    func overlay() -> SettingsController {
        if let settingsPanel { return settingsPanel }
        let created = SettingsController(window: window, player: { [weak self] in self?.player })
        created.onProgress = { [weak self] progress in
            self?.view.setSettingsProgress(progress, reservesSpace: created.reservesSpace, dims: created.dimsBar)
            self?.gearFollowsBar()
            self?.onSettingsProgress?(progress)
        }
        created.onOpenChanged = { [weak self] open in
            guard let self else { return }
            if open {
                dismissTransient()
                showControls()
            } else {
                lastActivity = Date()
            }
            speech.settingsOpenChanged(open)
            series.overlayChanged()
            transcript.coverChanged()
            syncBar()
            reschedule()
        }
        created.onPlayPlaylistItem = { [weak self] index, path in self?.playPlaylistItem(index: index, path: path) }
        created.modelOpen = { [weak self] in self?.isModelScope ?? false }
        created.onLanguageChanged = { [weak self] in self?.onLanguageChanged?() }
        created.onPhotoEditLeft = { [weak self] in self?.createdPhotoEdit?.abandon() }
        created.onConvertLeft = { [weak self] closed in self?.createdConvert?.panelLeft(closed: closed) }
        created.onConvertKey = { [weak self] event in self?.createdConvert?.handleKey(event) ?? false }
        created.onConvertLanguageChanged = { [weak self] in self?.createdConvert?.languageChanged() }
        created.onRemoteLanguageChanged = { [weak self] in self?.createdPhoneRemote?.languageChanged() }
        created.onSettingChanged = { [weak self] row in
            self?.series.settingsChanged()
            self?.onSettingChanged?(row)
        }
        created.onTranslateAuto = { [weak self] on in self?.speech.translateAutoChanged(on) }
        created.speechRows = { [weak self] in
            self?.speech.spaceUsed ?? 0
        }
        created.onAction = { [weak self] row in
            if row == .speechSpace { self?.speech.deleteModels() }
            if row == .statisticsCopy { self?.createdStatistics?.copyReport() }
            if row == .remoteAddress || row == .remoteStop { self?.createdPhoneRemote?.perform(row) }
        }
        settingsPanel = created
        return created
    }

    /// The interface language changed: every text this controller owns is set again in the new language
    /// (the bar names, the compass, the empty state's neighbours, the open panels, the lines beside a cover).
    func refreshLanguage() {
        view.refreshLanguage()
        speech.languageChanged()
        transcript.languageChanged()
        settingsPanel?.languageChanged()
        createdPhotoEdit?.languageChanged()
        gear?.languageChanged()
        if profile.layout == .compact, let info { view.audio.details = Strings.audioDetails(artist: info.artist, album: info.album) }
    }
}
