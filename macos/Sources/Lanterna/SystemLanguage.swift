import Foundation

/// The language handed to the core for first-run defaults. A Mac app started from Finder or the Dock
/// usually has no LANG, so the core cannot read the language from the environment; the first of the
/// user's preferred languages (a BCP-47 tag such as "it-IT") is passed in instead.
enum SystemLanguage {
    static var current: String? { first(of: preferred) }

    /// The Mac's own preferred languages. Not `Locale.preferredLanguages`: once the app writes its per-app
    /// `AppleLanguages` override (see `AppLanguagePreference`), that call returns the override, so the
    /// "Automatica" choice would stay on the language picked before. The user's global list is read instead.
    static var preferred: [String] { preferred(global: globalLanguages(), fallback: Locale.preferredLanguages) }

    /// The user's global `AppleLanguages` list, or nil when the Mac has none.
    static func globalLanguages(defaults: UserDefaults = .standard) -> [String]? {
        defaults.persistentDomain(forName: UserDefaults.globalDomain)?["AppleLanguages"] as? [String]
    }

    /// The global list when it has any language, else `fallback`.
    static func preferred(global: [String]?, fallback: [String]) -> [String] {
        if let global, first(of: global) != nil { return global }
        return fallback
    }

    /// The first non-empty tag of `languages`, or nil when there is none.
    static func first(of languages: [String]) -> String? {
        languages.first { !$0.trimmingCharacters(in: .whitespaces).isEmpty }
    }
}
