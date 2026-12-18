import AppKit
import LanternaCore

/// Generated and translated subtitles on the window side: the words of the messages, the questions the runs ask
/// (the confirmation of a download, the notice that text goes online), the deletion of the models and the dialog
/// of the online translation service. The work itself (the engines, the track in the player, what the menu shows)
/// is in the core's `SpeechController`; this class is its `SpeechHost`. Port of `windows/src/app/speech_ui.rs` and
/// `translate_ui.rs`. The core calls the host from its own threads, so every method that touches the window hops
/// to the main thread; `settings()` and the other reads answer from a copy kept under a lock.
final class SpeechUI: SpeechHost, @unchecked Sendable {
    private unowned let controls: ControlsController
    private var controller: SpeechController?
    private let lock = NSLock()
    private var settingsCopy: Settings?
    /// Opens the dialog of the online service (set by the window that draws it).
    var onSetupOnline: (() -> Void)?
    /// The rows of the settings panel show the summary of the service and the space of the models.
    var onRowsChanged: (() -> Void)?

    init(controls: ControlsController) {
        self.controls = controls
    }

    /// The shared texts the worker threads put into questions (name in the translation files, text).
    static var coreTexts: [String: String] {
        let keys: [(String, Key)] = [
            ("speech_component_engine", .speechComponentEngine),
            ("speech_component_model_accurate", .speechComponentModelAccurate),
            ("speech_component_model_fast", .speechComponentModelFast),
            ("speech_confirm_download", .speechConfirmDownload),
            ("speech_download_item", .speechDownloadItem),
            ("translation_component_engine", .translationComponentEngine),
            ("translation_component_model_light", .translationComponentModelLight),
            ("translation_confirm_download", .translationConfirmDownload),
            ("mac_translation_no_gpu", .macTranslationNoGpu),
            ("mac_translation_notice_online", .macTranslationNoticeOnline),
            ("mac_translation_reason_address", .macTranslationReasonAddress),
            ("mac_translation_reason_forbidden", .macTranslationReasonForbidden),
            ("mac_translation_reason_key", .macTranslationReasonKey),
            ("mac_translation_reason_limit", .macTranslationReasonLimit),
            ("mac_translation_reason_model", .macTranslationReasonModel),
            ("translation_reason_network", .translationReasonNetwork),
            ("translation_reason_other", .translationReasonOther),
            ("translation_reason_server", .translationReasonServer),
            ("translation_reason_timeout", .translationReasonTimeout),
            ("mac_translation_service_lmstudio", .macTranslationServiceLmstudio),
            ("mac_translation_service_none", .macTranslationServiceNone),
            ("mac_translation_service_ollama", .macTranslationServiceOllama),
            ("mac_translation_service_other", .macTranslationServiceOther),
            ("speech_error_unavailable", .speechErrorUnavailable),
        ]
        return Dictionary(uniqueKeysWithValues: keys.map { ($0.0, Strings.text($0.1)) })
    }

    // MARK: Connecting

    /// Makes the core's controller for `player`. Called once, when the controls start following the player.
    func connect(player: Player, settings: Settings?) {
        lock.withLock {
            settingsCopy = settings
            languageCode = Strings.language.code
        }
        controller = SpeechController(
            player: player, host: self, texts: Self.coreTexts, ffmpegPath: FfmpegLocator.find())
    }

    /// The settings changed (main thread): the copy the core reads follows.
    func settingsChanged(_ settings: Settings) {
        lock.withLock { settingsCopy = settings }
    }

    func languageChanged() {
        lock.withLock { languageCode = Strings.language.code }
        controller?.setTexts(texts: Self.coreTexts)
    }

    func shutdown() { controller?.shutdown() }

    // MARK: What the player reports (any thread)

    func opening() { controller?.opening() }

    func loaded(_ info: MediaInfo) {
        controller?.loaded(media: SpeechMedia(path: info.path, duration: info.duration, isVideo: info.kind == .video, tracks: info.tracks))
    }

    func tracksChanged(_ tracks: [Track]) { controller?.tracksChanged(tracks: tracks) }

    func stateChanged() { controller?.stateChanged() }

    // MARK: Commands (main thread)

    var menuState: SpeechMenuState {
        controller?.menuState()
            ?? SpeechMenuState(
                run: .idle, language: nil, canGenerate: false, translateRun: .idle, translateTarget: "", translate: .noSubtitle)
    }

    // MARK: Automatic translation (main thread)

    /// The user picked a subtitle track by hand (called before the choice is made).
    func userChoseSubtitle() { controller?.userChoseSubtitle() }
    func subtitleModeChanged() { controller?.subtitleModeChanged() }
    /// The switch of the settings was turned on (translation starts as soon as it can) or off.
    func translateAutoChanged(_ on: Bool) { controller?.translateAutoChanged(on: on) }
    func translationEngineChanged() { controller?.translationEngineChanged() }
    func settingsOpenChanged(_ open: Bool) { controller?.settingsOpenChanged(open: open) }

    func toggleGeneration() { controller?.toggleGeneration() }
    func toggleTranslation() { controller?.toggleTranslation() }
    func setSpokenLanguage(_ code: String?) { controller?.setSpokenLanguage(language: code) }

    /// Bytes the downloaded engines and models use (read from the disk).
    var spaceUsed: UInt64 { controller?.spaceUsed() ?? 0 }

    /// What the settings row of the online service says: the service's name, or "Not set up".
    var serviceSummary: String { controller?.onlineSummary() ?? "" }

    func deleteModels() { controller?.deleteModels() }

    // MARK: Online service (the dialog is drawn by the window)

    var services: [OnlineService] { controller?.onlineServices() ?? [] }

    /// The saved service with its key (reads the Keychain: not on the main thread).
    func savedForm() -> OnlineForm? { controller?.onlineForm() }

    func preset(for service: String) -> OnlineForm? { controller?.onlinePreset(service: service) }

    func test(_ form: OnlineForm) -> String? {
        do {
            try controller?.testOnline(form: form)
            return nil
        } catch { return Self.reason(error) }
    }

    func save(_ form: OnlineForm) -> String? {
        do {
            try controller?.saveOnline(saved: form)
            return nil
        } catch { return Self.reason(error) }
    }

    func check(_ form: OnlineForm) -> OnlineCheck? { controller?.onlineCheck(form: form) }

    func pair(_ form: OnlineForm) -> String { controller?.onlinePair(form: form) ?? "" }

    func dialogClosed() { controller?.onlineDialogClosed() }

    private static func reason(_ error: Error) -> String {
        if case OnlineError.Failed(let message) = error { return message }
        return "\(error)"
    }

    // MARK: SpeechHost (core threads)

    func settings() -> Settings {
        // The core exists only after `connect`, which sets the copy.
        lock.withLock { settingsCopy }!
    }

    func updateSettings(settings: Settings) {
        lock.withLock { settingsCopy = settings }
        DispatchQueue.main.async { [self] in controls.applySpeechSettings(settings) }
    }

    func interfaceLanguage() -> String { lock.withLock { languageCode } }

    func castActive() -> Bool { lock.withLock { castFlag } }
    private var castFlag = false
    private var languageCode = "en"
    /// The cast state is read from the main thread and copied here for the core.
    func castChanged(active: Bool) { lock.withLock { castFlag = active } }

    func message(message: SpeechMessage, severity: SpeechSeverity) {
        DispatchQueue.main.async { [self] in
            controls.osd(Self.text(message), severity: Self.severity(severity))
        }
    }

    func ask(id: UInt64, answers: SpeechAnswers, text: String, link: String?) {
        DispatchQueue.main.async { [self] in
            let yes = Self.runQuestion(text: text, answers: answers, link: link)
            controller?.answer(id: id, yes: yes)
        }
    }

    func confirmDelete(megabytes: UInt64) {
        DispatchQueue.main.async { [self] in
            let yes = ConfirmDialog.ask(Strings.format(.speechDeleteConfirm, ["size": "\(megabytes)"]), buttons: .yesNo)
            controller?.answerDelete(yes: yes)
        }
    }

    func menuChanged() {}

    func settingsChanged() {
        DispatchQueue.main.async { [self] in onRowsChanged?() }
    }

    func setupOnline() {
        DispatchQueue.main.async { [self] in
            if let onSetupOnline { onSetupOnline() } else { controller?.onlineDialogClosed() }
        }
    }

    /// The question about translating the subtitles that are shown. The alert is the native one; the text and
    /// the words of the buttons and the box are those of the Windows window. A question the core withdraws
    /// closes and is answered as withdrawn.
    func autoAsk(id: UInt64, source: String, target: String) {
        DispatchQueue.main.async { [self] in
            #if DEBUG
            // `LANTERNA_DEBUG_SPEECH=1`: the question is answered No without a dialog (checks with nobody at the keyboard).
            if ProcessInfo.processInfo.environment["LANTERNA_DEBUG_SPEECH"] != nil {
                print("auto translation question (answered no): \(source) -> \(target)")
                controller?.answerAuto(id: id, yes: false, never: false, withdrawn: false)
                return
            }
            #endif
            let alert = Self.autoAlert(source: source, target: target)
            openQuestions[id] = alert
            let answer = ConfirmDialog.askWithCheck(alert)
            openQuestions[id] = nil
            let withdrawn = withdrawnQuestions.remove(id) != nil
            controller?.answerAuto(id: id, yes: answer.agreed, never: answer.checked, withdrawn: withdrawn)
        }
    }

    func autoWithdraw(id: UInt64) {
        DispatchQueue.main.async { [self] in
            guard openQuestions[id] != nil else { return }
            withdrawnQuestions.insert(id)
            NSApp.abortModal()
        }
    }

    func workingChanged(visible: Bool) {
        DispatchQueue.main.async { [self] in controls.setWorking(visible) }
    }

    /// The questions that are on screen (main thread), and those the core has taken back.
    private var openQuestions: [UInt64: NSAlert] = [:]
    private var withdrawnQuestions: Set<UInt64> = []

    /// The alert of the offer: "The subtitles of this video are in {source}. ... {target} ...", with the box.
    @MainActor
    static func autoAlert(source: String, target: String) -> NSAlert {
        let text = Strings.format(.translateAskText, ["source": languageName(source), "target": languageName(target)])
        return ConfirmDialog.makeAlert(text, buttons: .translate, check: Strings.text(.translateAskNever))
    }

    /// A language code (`en`, `pt-BR`, `eng`) in words, in the interface language; the code in capitals when
    /// the name is not known.
    static func languageName(_ code: String) -> String {
        let language = code.trimmingCharacters(in: .whitespaces).split(whereSeparator: { $0 == "-" || $0 == "_" }).first.map(String.init) ?? code
        return Strings.languageName(language) ?? code.uppercased()
    }

    func trackTitle(translated: Bool, language: String?) -> String {
        let name = language.flatMap { $0.isEmpty ? nil : (Strings.languageName($0) ?? $0.uppercased()) }
        if translated { return Strings.format(.translationTrackTitle, ["language": name ?? ""]) }
        guard let name else { return Strings.text(.speechTrackTitleUnknown) }
        return Strings.format(.speechTrackTitle, ["language": name])
    }

    // MARK: Words

    static func severity(_ severity: SpeechSeverity) -> NoticeSeverity {
        switch severity {
        case .info: .info
        case .warning: .warning
        case .error: .error
        }
    }

    static func failure(_ fail: SpeechFail) -> String {
        switch fail {
        case .network: Strings.text(.speechErrorNetwork)
        case .corrupt: Strings.text(.speechErrorCorrupt)
        case .disk: Strings.text(.speechErrorDisk)
        case .extract: Strings.text(.speechErrorExtract)
        case .unavailable: Strings.text(.speechErrorUnavailable)
        case .engine: Strings.text(.speechErrorEngine)
        case .missingFfmpeg: Strings.text(.speechErrorFfmpeg)
        case .unknown: Strings.text(.speechErrorUnknown)
        }
    }

    static func text(_ message: SpeechMessage) -> String {
        switch message {
        case .starting: Strings.text(.osdSpeechStarting)
        case .done: Strings.text(.osdSpeechDone)
        case .stopped: Strings.text(.osdSpeechStopped)
        case .downloadCancelled: Strings.text(.osdSpeechDownloadCancelled)
        case .downloadingEngine(let percent): Strings.format(.osdSpeechDownloadingEngine, ["percent": "\(percent)"])
        case .downloadingModel(let percent): Strings.format(.osdSpeechDownloadingModel, ["percent": "\(percent)"])
        case .failed(let fail): failure(fail)
        case .deleted: Strings.text(.osdSpeechDeleted)
        case .deleteFailed: Strings.text(.osdSpeechDeleteFailed)
        case .deleteBusy: Strings.text(.speechDeleteBusy)
        case .translateStarting: Strings.text(.osdTranslateStarting)
        case .translateStopped: Strings.text(.osdTranslateStopped)
        case .translateDone: Strings.text(.osdTranslateDone)
        case .translateDownloading(let percent): Strings.format(.osdTranslateDownloading, ["percent": "\(percent)"])
        case .translateFailed(let reason): Strings.format(.translationFailed, ["reason": reason])
        case .translateDownloadFailed(let fail): failure(fail)
        case .translateEngineFailed: Strings.text(.translationErrorEngine)
        case .translateSourceFailed: Strings.text(.translationErrorSource)
        case .translateSetupMissing: Strings.text(.macTranslationErrorSetup)
        case .translateUnknown: Strings.text(.translationErrorUnknown)
        case .missingFfmpeg: Strings.text(.speechErrorFfmpeg)
        case .keyNotSaved: Strings.text(.macTranslationErrorSetup)
        }
    }

    /// Shows a question of a run and returns the answer. The buttons are the ones of the Windows dialog.
    @MainActor
    static func runQuestion(text: String, answers: SpeechAnswers, link: String?) -> Bool {
        #if DEBUG
        // `LANTERNA_DEBUG_SPEECH=1`: questions are answered yes without a dialog (checks with nobody at the keyboard).
        if ProcessInfo.processInfo.environment["LANTERNA_DEBUG_SPEECH"] != nil {
            print("speech question (answered yes): \(text)")
            return true
        }
        #endif
        let buttons: ConfirmButtons
        switch answers {
        case .download: buttons = .download
        case .continue: buttons = .continueCancel
        case .ok: buttons = .okCancel
        }
        return ConfirmDialog.ask(text, buttons: buttons, link: link)
    }
}
