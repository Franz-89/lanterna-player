import Foundation

/// The language handed to the core for first-run defaults. A Mac app started from Finder or the Dock
/// usually has no LANG, so the core cannot read the language from the environment; the first of the
/// user's preferred languages (a BCP-47 tag such as "it-IT") is passed in instead.
enum SystemLanguage {
    static var current: String? { first(of: Locale.preferredLanguages) }

    /// The first non-empty tag of `languages`, or nil when there is none.
    static func first(of languages: [String]) -> String? {
        languages.first { !$0.trimmingCharacters(in: .whitespaces).isEmpty }
    }
}
