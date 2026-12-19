import Foundation
import LanternaCore

/// Which interface language to use and how the languages are listed. Port of `choose_language` and
/// `match_language` in `windows/kit/src/i18n/strings.rs` (the Mac has no installer, so there is no second source).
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

    /// Maps a language tag (`de`, `pt_BR`, `zh-Hans-CN`, `en-GB`) to a bundled language, or nil. Case-insensitive,
    /// `_` counts as `-`. An exact code wins; otherwise the primary language decides (every `pt-*` is Brazilian
    /// Portuguese). Traditional Chinese (`zh-TW`, `zh-HK`, `zh-MO`, `zh-Hant*`) is not Simplified and never matches.
    static func match(_ tag: String) -> Lang? {
        let tag = tag.trimmingCharacters(in: .whitespaces).replacingOccurrences(of: "_", with: "-").lowercased()
        if let exact = Lang.allCases.first(where: { $0.code.lowercased() == tag }) { return exact }
        var parts = tag.split(separator: "-", omittingEmptySubsequences: false).map(String.init)
        let primary = parts.removeFirst()
        if primary == "zh" {
            let traditional = parts.contains { ["tw", "hk", "mo", "hant"].contains($0) }
            return traditional ? nil : .zhHans
        }
        if primary == "pt" { return .ptBR }
        return Lang.allCases.first { $0.code.lowercased() == primary }
    }

    /// The language to start with: the user's setting, then the first macOS preferred language that is bundled,
    /// then English. Values that match nothing are skipped.
    static func choose(setting: String?, system: [String]) -> (lang: Lang, source: Source) {
        if let lang = setting.flatMap(match) { return (lang, .setting) }
        if let lang = system.lazy.compactMap(match).first { return (lang, .system) }
        return (.en, .fallback)
    }

    /// The language for these settings (the saved choice, else the Mac's preferred languages, else English).
    static func resolve(_ settings: Settings?) -> Lang {
        choose(setting: settings?.uiLanguage, system: SystemLanguage.preferred).lang
    }

    /// Picks the language before the first window is built. Reads the settings file (a few lines) by itself
    /// because the player, which owns the settings, is still starting on its own thread.
    static func applyAtLaunch() {
        let settings = try? loadSettings(dir: defaultDirs().configDir, language: SystemLanguage.current)
        AppLanguagePreference.syncAtLaunch(setting: settings?.uiLanguage)
        Strings.setLanguage(resolve(settings))
    }
}
