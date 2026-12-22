import CoreGraphics
import LanternaCore

enum SettingsRows {
    /// ISO 639-1 codes of the languages offered for the audio and subtitle preferences, in the order of the list.
    static let languageCodes = preferredLanguages()
    /// Those languages with their names in the interface language.
    static var languages: [(code: String, name: String)] {
        languageCodes.map { ($0, Strings.languageName($0) ?? $0.uppercased()) }
    }
    static let seekSteps = offeredSeekSteps()
    /// What "Skip intro and credits" can be, in the display order of the core list. A new case does not compile
    /// until it has a text.
    static let skipModes: [(mode: SkipMode, key: Key)] = offeredSkipModes().map { ($0, skipModeKey($0)) }
    static let volumeSteps = offeredVolumeSteps()
    static let modes = offeredSubtitleModes()
    static let windowSizes = offeredWindowSizes()
    static let speechModels: [(model: SpeechModel, key: Key)] = offeredSpeechModels().map { ($0, speechModelKey($0)) }
    static let translationModels: [(choice: TranslationChoice, key: Key)] =
        offeredTranslationModels().map { ($0, translationModelKey($0)) }

    private static func skipModeKey(_ mode: SkipMode) -> Key {
        switch mode {
        case .ask: .skipModeAsk
        case .auto: .skipModeAuto
        case .never: .skipModeNever
        }
    }

    private static func speechModelKey(_ model: SpeechModel) -> Key {
        switch model {
        case .auto: .speechModelAuto
        case .accurate: .speechModelAccurate
        case .fast: .speechModelFast
        }
    }

    private static func translationModelKey(_ choice: TranslationChoice) -> Key {
        switch choice {
        case .auto: .translationModelAuto
        case .light: .translationModelLight
        case .accurate: .translationModelAccurate
        }
    }

    /// Why a translation model cannot run on this Mac, in words.
    static func reason(_ availability: ModelAvailability) -> String? {
        switch availability {
        case .available: nil
        case .noAppleChip: Strings.text(.macTranslationNeedsAppleChip)
        case .needsMemory(let ramGib): Strings.needsMemory(gib: Float(ramGib))
        }
    }

    /// What the translation model row says under its label: the sizes of the two models, or what the Mac
    /// cannot run and why.
    static func translationHint(_ hardware: HardwareState) -> String {
        if hardware.light == .available, hardware.accurate == .available {
            return Strings.text(hardware.accurateMaySlowDown ? .translationModelHint8gb : .translationModelHintGpu)
        }
        var lines: [String] = []
        if let why = reason(hardware.light) {
            lines.append(Strings.format(.translationModelHintDisabled, ["model": Strings.text(.translationModelLight), "reason": why]))
        } else {
            lines.append(Strings.text(.translationModelHintLightGpu))
        }
        if let why = reason(hardware.accurate) {
            lines.append(Strings.format(.translationModelHintDisabled, ["model": Strings.text(.translationModelAccurate), "reason": why]))
        }
        return lines.joined(separator: "\n")
    }

    /// The choice a saved one acts as on this Mac: one that cannot run here acts as Automatic.
    static func effectiveTranslationChoice(_ saved: TranslationChoice, _ hardware: HardwareState) -> TranslationChoice {
        switch saved {
        case .light where hardware.light != .available, .accurate where hardware.accurate != .available: .auto
        default: saved
        }
    }

    /// The speech model a saved one acts as: Accurate needs a GPU with 2 GB, else it acts as Automatic.
    static func effectiveSpeechModel(_ saved: SpeechModel, _ hardware: HardwareState) -> SpeechModel {
        saved == .accurate && !hardware.speechAccurateFits ? .auto : saved
    }

    /// The graphics card line: the chip and the memory it shares with the Mac, or why there is none.
    static func graphicsCardValue(_ hardware: HardwareState) -> String {
        guard hardware.hasGpu, !hardware.chip.isEmpty, hardware.memoryGb > 0 else { return Strings.text(.graphicsCardNone) }
        return Strings.format(.graphicsCardValue, ["name": hardware.chip, "size": "\(hardware.memoryGb)"])
    }

    /// The interface language row: "Automatica", then every language in its own name. The selected option is the
    /// language the setting stands for (none, or one that matches nothing, is "Automatica").
    static func interfaceLanguageRow(setting: String?) -> SettingsRow {
        let options = [Strings.settingUiLanguageAuto] + InterfaceLanguage.pickerOrder.map(InterfaceLanguage.nativeName)
        let selected = setting.flatMap(InterfaceLanguage.match).flatMap { InterfaceLanguage.pickerOrder.firstIndex(of: $0) }
        return SettingsRow(
            id: .uiLanguage, label: Strings.settingUiLanguage, hint: nil,
            control: .stepper(options: options, selected: selected.map { $0 + 1 } ?? 0))
    }

    /// Choices of a language row (the languages, then "Nessuna") and the one matching `current` (the first
    /// preferred language). An unknown current language is listed first.
    static func languageOptions(current: String?) -> (options: [String], selected: Int) {
        let core = preferredLanguageOptions(current: current)
        let options = core.codes.map { Strings.languageName($0) ?? $0.uppercased() } + [Strings.noLanguage]
        return (options, Int(core.selected))
    }

    /// Preferred-language list after choosing option `index` of a row built by `languageOptions` for
    /// `list`: the choice goes first, the other entries stay as fall-backs (at most three in all).
    static func languageChoice(list: [String], index: Int) -> [String] {
        applyPreferredLanguage(list: list, index: UInt32(clamping: index))
    }

    /// The rows for the current settings, in the groups of the Windows panel: Playback, Audio, Subtitles, Window.
    static func rows(for s: Settings, hardware: HardwareState = hardwareState(), speechBytes: UInt64 = 0) -> [SettingsRow] {
        let audio = languageOptions(current: s.audioLanguages.first)
        let subs = languageOptions(current: s.subtitleLanguages.first)
        return [
            SettingsRow(
                id: .rememberPosition, label: Strings.settingRemember, hint: Strings.settingRememberHint,
                control: .toggle(on: s.rememberPosition)),
            SettingsRow(
                id: .rememberRecent, label: Strings.text(.rememberRecent), hint: Strings.text(.rememberRecentHint),
                control: .toggle(on: s.rememberRecent)),
            SettingsRow(
                id: .hardwareDecoding, label: Strings.settingHwdec, hint: Strings.settingHwdecHint,
                control: .toggle(on: s.hardwareDecoding)),
            SettingsRow(
                id: .seekStep, label: Strings.settingSeekStep, hint: nil,
                control: .segmented(
                    options: seekSteps.map(Strings.seekStep), selected: seekSteps.firstIndex(of: s.seekStepSecs) ?? 0)),
            SettingsRow(
                id: .skipIntro, label: Strings.text(.settingSkipIntro), hint: Strings.text(.settingSkipIntroHint),
                control: .segmented(
                    options: skipModes.map { Strings.text($0.key) },
                    selected: skipModes.firstIndex { $0.mode == s.skipIntro } ?? 0)),
            SettingsRow(
                id: .autoNextEpisode, label: Strings.text(.settingAutoNext), hint: Strings.text(.settingAutoNextHint),
                control: .toggle(on: s.autoNextEpisode)),
            SettingsRow(
                id: .slideshowInterval, label: Strings.text(.settingSlideshowInterval), hint: nil,
                control: .stepper(
                    options: slideshowChoices(s.slideshowIntervalSecs).map(Strings.seekStep),
                    selected: slideshowChoices(s.slideshowIntervalSecs).firstIndex(of: s.slideshowIntervalSecs) ?? 0)),
            SettingsRow(
                id: .castQuality, label: Strings.text(.settingCastQuality), hint: Strings.text(.settingCastQualityHint),
                control: .segmented(
                    options: CastModel.qualities.map(CastModel.qualityName),
                    selected: CastModel.qualities.firstIndex(of: s.castQuality) ?? 0)),
            SettingsRow(
                id: .audioLanguage, label: Strings.settingAudioLanguage, hint: nil,
                control: .stepper(options: audio.options, selected: audio.selected)),
            SettingsRow(
                id: .clearerDialogue, label: Strings.text(.clearerDialogue), hint: nil, control: .toggle(on: s.clearerDialogue)),
            SettingsRow(
                id: .audioPassthrough, label: Strings.text(.settingPassthrough), hint: Strings.text(.settingPassthroughHint),
                control: .toggle(on: s.audioPassthrough)),
            SettingsRow(
                id: .volumeStep, label: Strings.settingVolumeStep, hint: nil,
                control: .segmented(
                    options: volumeSteps.map(Strings.volumeStep), selected: volumeSteps.firstIndex(of: s.volumeStep) ?? 1)),
            SettingsRow(
                id: .subtitleLanguage, label: Strings.settingSubtitleLanguage, hint: nil,
                control: .stepper(options: subs.options, selected: subs.selected)),
            SettingsRow(
                id: .subtitleMode, label: Strings.settingSubtitleMode, hint: nil,
                control: .segmented(
                    options: [Strings.modeAuto, Strings.modeAlways, Strings.modeNever],
                    selected: modes.firstIndex(of: s.subtitleMode) ?? 0)),
            SettingsRow(
                id: .subtitleSize, label: Strings.text(.subtitleSize), hint: nil,
                control: .stepper(
                    options: SubtitleSizes.all.map { Strings.text($0.key) },
                    selected: SubtitleSizes.all.firstIndex { $0.size == s.subtitleScale } ?? 1)),
            SettingsRow(
                id: .subtitleBackground, label: Strings.text(.subtitleBackground), hint: nil, control: .toggle(on: s.subtitleBackground)),
            SettingsRow(
                id: .speechModel, label: Strings.text(.settingSpeechModel),
                hint: hardware.speechAccurateFits ? Strings.text(.settingSpeechModelHint) : Strings.text(.speechAccurateNeedsGpu),
                control: .segmented(
                    options: speechModels.map { Strings.text($0.key) },
                    selected: speechModels.firstIndex { $0.model == effectiveSpeechModel(s.speechModel, hardware) } ?? 0),
                disabled: speechModels.map { $0.model == .accurate && !hardware.speechAccurateFits }),
            SettingsRow(
                id: .graphicsCard, label: Strings.text(.settingGraphicsCard), hint: nil,
                control: .info(value: graphicsCardValue(hardware))),
            SettingsRow(
                id: .translationModel, label: Strings.text(.settingTranslationModel), hint: translationHint(hardware),
                control: .segmented(
                    options: translationModels.map { Strings.text($0.key) },
                    selected: translationModels.firstIndex { $0.choice == effectiveTranslationChoice(s.translationChoice, hardware) } ?? 0),
                disabled: [false, hardware.light != .available, hardware.accurate != .available]),
            SettingsRow(
                id: .translateAuto, label: Strings.text(.settingTranslateAuto), hint: Strings.text(.settingTranslateAutoHint),
                control: .toggle(on: s.translateAuto)),
            SettingsRow(
                id: .saveSubtitles, label: Strings.text(.settingSaveSubtitles), hint: Strings.text(.settingSaveSubtitlesHint),
                control: .toggle(on: s.saveSubtitlesNextToVideo)),
            SettingsRow(
                id: .speechSpace, label: Strings.text(.settingSpeechSpace), hint: nil,
                control: .action(
                    value: Strings.format(.speechSpaceValue, ["size": "\((speechBytes + 500_000) / 1_000_000)"]),
                    button: Strings.text(.speechSpaceDelete))),
            interfaceLanguageRow(setting: s.uiLanguage),
            SettingsRow(
                id: .windowSize, label: Strings.settingWindowSize, hint: Strings.settingWindowSizeHint,
                control: .stepper(
                    options: [Strings.windowSizeHalf, Strings.windowSizeOriginal, Strings.windowSizeDouble, Strings.windowSizeCustom],
                    selected: windowSizes.firstIndex(of: s.windowSize) ?? 1)),
        ]
    }

    /// The interval choices for a saved value: the presets, with the value among them in its place when it is not one.
    static func slideshowChoices(_ current: UInt32) -> [UInt32] { offeredSlideshowIntervals(current: current) }

    /// Writes a change into the settings. Returns false when nothing changed.
    static func apply(_ change: SettingsChange, to s: inout Settings) -> Bool {
        let before = s
        switch change.row {
        case .uiLanguage:
            let order = InterfaceLanguage.pickerOrder
            s.uiLanguage = change.index >= 1 && change.index <= order.count ? order[change.index - 1].code : nil
        case .audioLanguage: s.audioLanguages = languageChoice(list: s.audioLanguages, index: change.index)
        case .subtitleLanguage: s.subtitleLanguages = languageChoice(list: s.subtitleLanguages, index: change.index)
        case .subtitleMode: s.subtitleMode = modes.indices.contains(change.index) ? modes[change.index] : .auto
        case .rememberPosition: s.rememberPosition = change.index == 1
        case .hardwareDecoding: s.hardwareDecoding = change.index == 1
        case .windowSize: s.windowSize = windowSizes.indices.contains(change.index) ? windowSizes[change.index] : .original
        case .seekStep: s.seekStepSecs = seekSteps.indices.contains(change.index) ? seekSteps[change.index] : 5
        case .volumeStep: s.volumeStep = volumeSteps.indices.contains(change.index) ? volumeSteps[change.index] : 5
        case .skipIntro: s.skipIntro = skipModes.indices.contains(change.index) ? skipModes[change.index].mode : .ask
        case .autoNextEpisode: s.autoNextEpisode = change.index == 1
        case .slideshowInterval:
            let choices = slideshowChoices(s.slideshowIntervalSecs)
            if choices.indices.contains(change.index) { s.slideshowIntervalSecs = choices[change.index] }
        case .castQuality: s.castQuality = CastModel.qualities.indices.contains(change.index) ? CastModel.qualities[change.index] : .auto
        case .subtitleSize:
            s.subtitleScale = SubtitleSizes.all.indices.contains(change.index) ? SubtitleSizes.all[change.index].size : .normal
        case .subtitleBackground: s.subtitleBackground = change.index == 1
        case .rememberRecent: s.rememberRecent = change.index == 1
        case .clearerDialogue: s.clearerDialogue = change.index == 1
        case .audioPassthrough: s.audioPassthrough = change.index == 1
        case .speechModel: s.speechModel = speechModels.indices.contains(change.index) ? speechModels[change.index].model : .auto
        case .translateAuto: s.translateAuto = change.index == 1
        case .saveSubtitles: s.saveSubtitlesNextToVideo = change.index == 1
        case .translationModel:
            s.translationChoice = translationModels.indices.contains(change.index) ? translationModels[change.index].choice : .auto
        // The graphics card is only shown; the button of the space row deletes the models and changes no setting.
        case .graphicsCard, .speechSpace: break
        // The statistics have nothing to change; the copy button is handled by the statistics panel.
        case .statisticsCopy, .statisticsSource, .statisticsContainer, .statisticsVideoCodec, .statisticsAudioCodec,
             .statisticsResolution, .statisticsFps, .statisticsHdr, .statisticsDolbyVision, .statisticsBitrate,
             .statisticsHwdec, .statisticsDecoderDropped, .statisticsOutputDropped, .statisticsAvSync, .statisticsAudioOutput:
            break
        // The phone remote's buttons are handled by the remote, not by a setting.
        case .remoteQr, .remoteAddress, .remoteCode, .remoteStop: break
        // The picture information is only shown.
        case .imageInfoName, .imageInfoFormat, .imageInfoSize, .imageInfoFileSize, .imageInfoFrames, .imageInfoTaken,
             .imageInfoCamera, .imageInfoLens, .imageInfoExposure, .imageInfoFocal, .imageInfoLocation,
             .imageInfoTriangles, .imageInfoVertices, .imageInfoParts, .imageInfoTextures, .imageInfoMissing:
            break
        }
        return s != before
    }
}
