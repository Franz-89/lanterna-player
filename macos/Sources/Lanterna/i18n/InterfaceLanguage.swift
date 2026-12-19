import Foundation
import LanternaCore

/// Which interface language to use and how the languages are listed. Uses the core's
/// `settings::ui_language` rules (the Mac has no installer, so there is no second source).
enum InterfaceLanguage {
    /// Where the language came from: the saved choice, the macOS preferred languages, or the English default.
    enum Source { case setting, system, fallback }

    /// The languages in the order of the picker in the settings panel (the same as on Windows).
    static let pickerOrder: [Lang] = [.it, .en, .es, .fr, .de, .ptBR, .ru, .zhHans, .ja, .ko]

    /// Each language in its own name, as shown in the picker whatever the interface language is.
    static func nativeName(_ lang: Lang) -> String {
        switch lang {
        case .it: "Italiano"
        case .en: "English"
        case .es: "Español"
        case .fr: "Français"
        case .de: "Deutsch"
        case .ptBR: "Português (Brasil)"
        case .ru: "Русский"
        case .zhHans: "简体中文"
        case .ja: "日本語"
        case .ko: "한국어"
        }
    }

    /// The codes of the bundled languages, as the core's matching rules want them.
    private static var bundledCodes: [String] { Lang.allCases.map(\.code) }

    private static func lang(code: String) -> Lang? { Lang.allCases.first { $0.code == code } }

    /// Maps a language tag (`de`, `pt_BR`, `zh-Hans-CN`, `en-GB`) to a bundled language, or nil. The rules (case, `_`,
    /// primary language, every `pt-*` is Brazilian Portuguese, Traditional Chinese never matches) are the core's.
    static func match(_ tag: String) -> Lang? {
        matchUiLanguage(tag: tag, bundled: bundledCodes).flatMap(lang(code:))
    }

    /// The language to start with: the user's setting, then the first macOS preferred language that is bundled,
    /// then English. Values that match nothing are skipped.
    static func choose(setting: String?, system: [String]) -> (lang: Lang, source: Source) {
        let choice = chooseUiLanguage(setting: setting, system: system, bundled: bundledCodes, fallback: Lang.en.code)
        let source: Source = switch choice.source {
        case .setting: .setting
        case .system: .system
        case .fallback: .fallback
        }
        return (lang(code: choice.code) ?? .en, source)
    }

    /// The language for these settings (the saved choice, else the Mac's preferred languages, else English).
    static func resolve(_ settings: Settings?) -> Lang {
        choose(setting: settings?.uiLanguage, system: SystemLanguage.preferred).lang
    }

    /// Picks the language before the first window is built. Reads the settings file (a few lines) by itself
    /// because the player, which owns the settings, is still starting on its own thread.
    static func applyAtLaunch() {
        let settings = try? AppSettingsFile.load()
        AppLanguagePreference.syncAtLaunch(setting: settings?.uiLanguage)
        Strings.setLanguage(resolve(settings))
    }
}
