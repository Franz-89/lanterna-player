//! Interface language matching for Swift. The rules live in `lanterna_core::settings::ui_language`; the
//! app passes the language codes it bundles (the generated `Lang` cases) and the languages it collected
//! from the system, and gets one of the bundled codes back.

use lanterna_core::settings::ui_language as core;

/// Where the chosen interface language came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum UiLanguageSource {
    /// The language saved in the settings.
    Setting,
    /// A preferred language of macOS.
    System,
    /// Nothing matched: the fallback language.
    Fallback,
}

/// The language chosen by [`choose_ui_language`].
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct UiLanguageChoice {
    /// One of the bundled codes.
    pub code: String,
    pub source: UiLanguageSource,
}

fn as_refs(codes: &[String]) -> Vec<&str> {
    codes.iter().map(String::as_str).collect()
}

/// Maps a language tag (`de`, `pt_BR`, `zh-Hans-CN`) to one of the `bundled` codes, or `None`.
#[uniffi::export]
pub fn match_ui_language(tag: String, bundled: Vec<String>) -> Option<String> {
    core::match_ui_language(&tag, &as_refs(&bundled)).map(str::to_owned)
}

/// The saved setting, then the first of `system` that is bundled, then `fallback`. Values that match nothing are skipped.
#[uniffi::export]
pub fn choose_ui_language(
    setting: Option<String>,
    system: Vec<String>,
    bundled: Vec<String>,
    fallback: String,
) -> UiLanguageChoice {
    let bundled = as_refs(&bundled);
    let (code, source) =
        core::choose_ui_language(setting.as_deref(), None, &system, &bundled, &fallback);
    let source = match source {
        core::LanguageSource::Setting | core::LanguageSource::Installer => {
            UiLanguageSource::Setting
        }
        core::LanguageSource::System => UiLanguageSource::System,
        core::LanguageSource::Default => UiLanguageSource::Fallback,
    };
    UiLanguageChoice {
        code: code.to_owned(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundled() -> Vec<String> {
        ["it", "en", "pt-BR", "zh-Hans"]
            .iter()
            .map(|c| (*c).to_owned())
            .collect()
    }

    #[test]
    fn matches_against_the_bundled_codes() {
        assert_eq!(
            match_ui_language("pt_PT".into(), bundled()),
            Some("pt-BR".into())
        );
        assert_eq!(match_ui_language("zh-TW".into(), bundled()), None);
    }

    #[test]
    fn the_setting_wins_then_the_system_then_the_fallback() {
        let pick = |s: Option<&str>, sys: &[&str]| {
            choose_ui_language(
                s.map(Into::into),
                sys.iter().map(|t| (*t).into()).collect(),
                bundled(),
                "en".into(),
            )
        };
        assert_eq!(
            pick(Some("it"), &["pt-BR"]),
            UiLanguageChoice {
                code: "it".into(),
                source: UiLanguageSource::Setting
            }
        );
        assert_eq!(
            pick(None, &["nl", "pt-PT"]),
            UiLanguageChoice {
                code: "pt-BR".into(),
                source: UiLanguageSource::System
            }
        );
        assert_eq!(
            pick(Some("xx"), &["nl"]),
            UiLanguageChoice {
                code: "en".into(),
                source: UiLanguageSource::Fallback
            }
        );
    }
}
