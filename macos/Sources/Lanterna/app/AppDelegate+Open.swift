import AppKit
import LanternaCore

extension AppDelegate {
    /// An audio file's cover comes after the file: the window and the system's Now Playing both show it. A video
    /// (or a file without a cover) leaves them as they are.
    func loadCover(_ info: MediaInfo) {
        covers.cancel()
        guard info.kind == .audio, !SourceName.isAddress(info.path) else { return }
        let path = info.path
        covers.load(path: path) { [weak self] image in
            self?.controls.setCover(image)
            self?.nowPlaying?.coverReady(image, path: path)
        }
    }

    /// Opens a request. While the player is still starting the request waits (`pendingFile`); when it
    /// could not start, there is nothing to open with and the error is shown.
    func open(_ request: MediaFiles.OpenRequest) {
        controls?.dismissTransient()
        guard let controller else {
            if engineFailed { controls.showError(Strings.text(.errorEngine)) } else { pendingFile = request }
            return
        }
        controller.open(request, refused: { [weak self] message in self?.openRefused(message) },
                        failed: { [weak self] message in self?.openFailed("\(Strings.cannotOpen): \(message)") })
    }

    /// Adds the file to the recent list (File > Apri recenti, the Dock and Finder). Not before the first
    /// frame: start-up does not wait for it. A `--measure` run leaves the list alone.
    func noteRecent(_ path: String) {
        // The system's list is shared with Finder and keeps the whole item: an address (with its user name, password
        // and query) stays in the app's own list only.
        guard !measure, !SourceName.isAddress(path), controller?.settings?.rememberRecent ?? true else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in self?.systemRecents.note(URL(fileURLWithPath: path)) }
    }

    /// The request was refused before anything changed: what plays keeps playing, with its title and controls;
    /// the error pill says why nothing opened. With nothing playing the empty state is already showing.
    func openRefused(_ message: String) {
        Log.error(message)
        controls.showError(Strings.cannotOpen)
    }

    /// Holds or releases the display wake according to what is playing now.
    func updateSleepInhibitor() {
        sleepInhibitor.update(nowPlaying?.snapshot ?? MediaSnapshot())
    }

    /// The file cannot be played: the window goes back to the empty state with the error pill, no alert.
    func openFailed(_ message: String, notice: String = Strings.cannotOpen) {
        Log.error(message)
        recent.record()
        recent.cancelManualResume()
        recent.refresh()
        window.title = Strings.appName
        nowPlaying?.mediaCleared()
        updateSleepInhibitor()
        covers.cancel()
        window.setAudio(false)
        controls.mediaFailed()
        showEmptyState(true)
        controls.showError(notice)
    }

    /// The empty state replaces the video while nothing plays.
    func showEmptyState(_ visible: Bool, audio: Bool = false) {
        empty.isHidden = !visible
        // No picture for audio: mpv draws nothing, and the controls view shows the cover.
        videoView.isHidden = visible || audio
    }

    func openDropped(_ urls: [URL]) {
        guard let request = MediaFiles.request(from: urls) else { return }
        open(request)
        window.makeKeyAndOrderFront(nil)
    }

    // MARK: Actions

    /// The open panel (⌘O and the button). Not modal, so playback keeps running behind it.
    func chooseFile() {
        controls?.dismissTransient()
        let panel = NSOpenPanel()
        panel.message = Strings.openPanelMessage
        // Several files become one playlist, in the order of the panel.
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        let chooser = FilterPopUp(panel: panel)
        panel.accessoryView = chooser.view
        panel.isAccessoryViewDisclosed = true
        panel.begin { [weak self] response in
            _ = chooser
            guard response == .OK, let request = MediaFiles.request(from: panel.urls) else { return }
            self?.open(request)
        }
    }
}
