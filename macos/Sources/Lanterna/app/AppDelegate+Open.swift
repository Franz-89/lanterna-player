import AppKit
import LanternaCore

extension AppDelegate {
    /// A cover comes after the file when its profile says the cover stands for it (`artwork`): the window and the
    /// system's Now Playing both show it. A video (or a file without a cover) leaves them as they are.
    func loadCover(_ info: MediaInfo) {
        covers.cancel()
        guard info.profile.artwork == .cover, !SourceName.isAddress(info.path) else { return }
        let path = info.path
        covers.load(path: path) { [weak self] image in
            self?.controls.setCover(image)
            self?.nowPlaying?.coverReady(image, path: path)
        }
    }

    /// Opens a request. While the player is still starting the request waits (`pendingFile`); when it
    /// could not start, there is nothing to open with and the error is shown. An Insta360 preview with its
    /// complete original beside it first asks, in a sheet, whether to play the original; a request that comes
    /// meanwhile replaces the question and the one it belonged to.
    func open(_ request: MediaFiles.OpenRequest) {
        controls?.dismissTransient()
        guard controller != nil else {
            if engineFailed { controls.showError(Strings.text(.errorEngine)) } else { pendingFile = request }
            return
        }
        if controls?.leaveEditor(for: { [weak self] in self?.open(request) }) == true { return }
        controls?.createdPhotoEdit?.cancelOpening()
        openGeneration += 1
        let generation = openGeneration
        cancelFullResolutionQuestion()
        guard Insta360FullResolution.mayOffer(for: request) else { start(request); return }
        // The original is looked up on the disk, off the main thread: a slow volume must not freeze the window.
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let full = Insta360FullResolution.fullResolution(for: request)
            DispatchQueue.main.async {
                guard let self, generation == self.openGeneration else { return }
                if let full { self.askFullResolution(request, full: full, generation: generation) } else { self.start(request) }
            }
        }
    }

    private func start(_ request: MediaFiles.OpenRequest) {
        controller?.open(
            request,
            refused: { [weak self] message in self?.openRefused(message) },
            unsupportedRaw: { [weak self] maker in
                self?.openRefused("unsupported RAW format (\(maker))", notice: Strings.unsupportedRaw(maker))
            },
            modelRefused: { [weak self] message, notice in self?.openRefused(message, notice: notice) },
            failed: { [weak self] message in self?.openFailed("\(Strings.cannotOpen): \(message)") })
        // The open is pending now: a gear panel that is up greys what needs a settled file.
        controls.refreshGear()
    }

    /// The sheet of the window: "Play at full resolution" is the default button, Esc keeps the preview. With no
    /// window to hang it on, or another sheet already up, the preview plays as it was opened. A sheet of an ended
    /// question is waited for, so that a second preview is asked about too.
    private func askFullResolution(_ request: MediaFiles.OpenRequest, full: MediaFiles.OpenRequest, generation: Int, retries: Int = 20) {
        if let sheet = window.attachedSheet {
            if sheet === closingQuestionSheet, retries > 0 {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in
                    guard let self, generation == self.openGeneration else { return }
                    self.askFullResolution(request, full: full, generation: generation, retries: retries - 1)
                }
            } else {
                start(request)
            }
            return
        }
        closingQuestionSheet = nil
        guard window.isVisible || window.isMiniaturized else { return start(request) }
        // A full-screen video hides the pointer and the controls: the question must be seen and answerable.
        if window.isMiniaturized { window.deminiaturize(nil) }
        NSCursor.setHiddenUntilMouseMoves(false)
        controls?.activity()
        let alert = MainActor.assumeIsolated { ConfirmDialog.makeAlert(Insta360FullResolution.text, buttons: .fullResolution) }
        fullResolutionAlert = alert
        alert.beginSheetModal(for: window) { [weak self] response in
            // A newer request already ended the question: nothing starts for this one.
            guard let self, generation == self.openGeneration else { return }
            self.fullResolutionAlert = nil
            self.start(response == .alertFirstButtonReturn ? full : request)
        }
    }

    /// Ends the question that is on screen, if any, without answering it.
    func cancelFullResolutionQuestion() {
        guard let alert = fullResolutionAlert else { return }
        fullResolutionAlert = nil
        closingQuestionSheet = alert.window
        window.endSheet(alert.window, returnCode: .abort)
    }

    /// Forgets the question and the lookup that wait for an answer: another file starts by another route (a playlist
    /// step, the next episode, a media key, the phone) or the app is quitting. The request that asked is not played.
    func dropPendingOpen() {
        openGeneration += 1
        cancelFullResolutionQuestion()
    }

    /// Adds the file to the recent list (File > Apri recenti, the Dock and Finder). Not before the first
    /// frame: start-up does not wait for it. A `--measure` run leaves the list alone, and so does a picture: it leaves
    /// no trace in the app's list, so none in the system's either. The decision is the profile's `history`, not the
    /// extension.
    func noteRecent(_ path: String, history: Bool) {
        // The system's list is shared with Finder and keeps the whole item: an address (with its user name, password
        // and query) stays in the app's own list only.
        guard !measure, history, !SourceName.isAddress(path), controller?.settings?.rememberRecent ?? true else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in self?.systemRecents.note(URL(fileURLWithPath: path)) }
    }

    /// The request was refused before anything changed: what plays keeps playing, with its title and controls;
    /// the error pill says why nothing opened. With nothing playing the empty state is already showing.
    func openRefused(_ message: String, notice: String = Strings.cannotOpen) {
        Log.error(message)
        // Whoever asks for a file is awake: no suspend or shut down after it.
        controls.series.fileRequested()
        controls.showError(notice)
    }

    /// Holds or releases the display wake according to what is playing now.
    func updateSleepInhibitor() {
        sleepInhibitor.update(nowPlaying?.snapshot ?? MediaSnapshot())
        controls?.createdConvert?.playbackChanged()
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
        window.deferredFit = nil
        window.setLayout(.full)
        controls.mediaFailed()
        showEmptyState(true)
        controls.showError(notice)
    }

    /// The empty state replaces the video while nothing plays.
    func showEmptyState(_ visible: Bool, pictureless: Bool = false) {
        empty.isHidden = !visible
        window.showsStart = visible
        // A file without a picture of its own (a cover only): mpv draws nothing, and the controls view shows the cover.
        videoView.isHidden = visible || pictureless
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
