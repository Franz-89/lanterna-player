import Foundation

/// Makes the items macOS adds by itself (the app menu's "Quit and Keep Windows", the Window menu's tiling
/// entries, the Open panel) follow the interface language chosen in the settings. AppKit picks the app's
/// localization at launch from the per-app `AppleLanguages` preference, so the choice is written there and
/// applies from the next launch; the live switch of Lanterna's own texts does not depend on it.
enum AppLanguagePreference {
    static let key = "AppleLanguages"

    /// Where the per-app language list lives: the user defaults, or a plain object in the tests (a defaults suite would
    /// leave a preferences file behind for every test).
    protocol Store {
        func languages() -> [String]?
        /// Whether anything is stored under the key, of whatever type.
        func hasValue() -> Bool
        func setLanguages(_ codes: [String])
        func removeLanguages()
    }

    /// Writes the per-app language for `setting` (a code such as "ja"): the matching bundled language, only
    /// when it differs from what is stored. Automatica (nil) or a value that matches no bundled language
    /// removes the key, so macOS uses the system list again.
    static func apply(setting: String?, store: some Store = UserDefaults.standard) {
        guard let code = setting.flatMap(InterfaceLanguage.match)?.code else {
            if store.hasValue() { store.removeLanguages() }
            return
        }
        if store.languages() != [code] { store.setLanguages([code]) }
    }

    /// At launch only a chosen language is written: on Automatica the preference may hold a language the user
    /// picked in System Settings > Language & Region > Applications, which must not be erased.
    static func syncAtLaunch(setting: String?, store: some Store = UserDefaults.standard) {
        guard setting != nil else { return }
        apply(setting: setting, store: store)
    }
}

extension UserDefaults: AppLanguagePreference.Store {
    func languages() -> [String]? { stringArray(forKey: AppLanguagePreference.key) }
    func hasValue() -> Bool { object(forKey: AppLanguagePreference.key) != nil }
    func setLanguages(_ codes: [String]) { set(codes, forKey: AppLanguagePreference.key) }
    func removeLanguages() { removeObject(forKey: AppLanguagePreference.key) }
}
