import AppKit
import LanternaCore

extension AppDelegate {
    /// An audio file's cover comes after the file: the window and the system's Now Playing both show it. A video
    /// (or a file without a cover) leaves them as they are.
    func loadCover(_ info: MediaInfo) {
        covers.cancel()
        guard info.kind == .audio else { return }
        let path = info.path
        covers.load(path: path) { [weak self] image in
            self?.controls.setCover(image)
            self?.nowPlaying?.coverReady(image, path: path)
        }
    }

    func open(_ request: MediaFiles.OpenRequest) {
        do {
            switch request {
            case .single(let path): try controller?.open(path)
            case .playlist(let paths): try controller?.openFiles(paths)
            }
        } catch {
            openFailed("\(Strings.cannotOpen): \(error)")
        }
    }

    /// Adds the file to the recent list (File > Apri recenti, the Dock and Finder). Not before the first
    /// frame: start-up does not wait for it. A `--measure` run leaves the list alone.
    func noteRecent(_ path: String) {
        guard !measure, controller?.settings?.rememberRecent ?? true else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { SystemRecentStore().note(URL(fileURLWithPath: path)) }
    }

    /// The file cannot be played: the window goes back to the empty state with the error pill, no alert.
    func openFailed(_ message: String) {
        Log.error(message)
        recent.record()
        recent.cancelManualResume()
        recent.refresh()
        window.title = Strings.appName
        nowPlaying?.mediaCleared()
        covers.cancel()
        window.setAudio(false)
        controls.mediaFailed()
        showEmptyState(true)
        controls.showError(Strings.cannotOpen)
    }

    /// The empty state replaces the video while nothing plays.
    func showEmptyState(_ visible: Bool, audio: Bool = false) {
        empty.isHidden = !visible
        // No picture for audio: mpv draws nothing, and the controls view shows the cover.
        videoView.isHidden = visible || audio
    }

    func openDropped(_ urls: [URL]) {
        guard let request = MediaFiles.request(from: urls) else { return }
        if controller == nil { pendingFile = request } else { open(request) }
        window.makeKeyAndOrderFront(nil)
    }

    // MARK: Actions

    /// The open panel (⌘O and the button). Not modal, so playback keeps running behind it.
    func chooseFile() {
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
