//! What the dialog of the online translation service edits, and the rules about it: a service, an
//! address, a model and an API key. Pure: the dialog itself is in `ui/translation_dialog.rs`.

use std::sync::Arc;
use std::time::Duration;

use lanterna_core::speech::service::{self, SERVICES};
use lanterna_core::speech::{ChatClient, HttpTransport};

use super::logic::{TranslateFail, translate_failure};
use super::transport::UreqTransport;
use crate::strings::{self, Key};

/// What the dialog edits. The key is empty when there is none.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Form {
    pub service: String,
    pub address: String,
    pub model: String,
    pub key: String,
}

/// The key never shows up in a log or a panic message.
impl std::fmt::Debug for Form {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Form")
            .field("service", &self.service)
            .field("address", &self.address)
            .field("model", &self.model)
            .field("key", &if self.key.is_empty() { "" } else { "<hidden>" })
            .finish()
    }
}

impl Form {
    /// The form for the preset `id` with its own address and model.
    pub fn preset(id: &str) -> Form {
        let preset = service::find(id).copied().unwrap_or(SERVICES[0]);
        Form {
            service: preset.id.to_string(),
            address: preset.address.to_string(),
            model: preset.model.to_string(),
            key: String::new(),
        }
    }

    /// The form is complete enough to save: a service, a valid address and a model.
    pub fn is_complete(&self) -> bool {
        service::find(&self.service).is_some()
            && service::valid_address(self.address.trim())
            && !self.model.trim().is_empty()
    }

    /// A key would go in clear text to another computer: refused, whatever else the form says.
    pub fn sends_key_in_clear(&self) -> bool {
        !self.key.trim().is_empty() && service::would_send_key_in_clear(self.address.trim())
    }

    /// The form can be saved and used.
    pub fn is_usable(&self) -> bool {
        self.is_complete() && !self.sends_key_in_clear()
    }

    /// The service and address a saved key belongs to: a key is only ever used with this pair.
    pub fn pair(&self) -> (String, String) {
        (
            self.service.trim().to_ascii_lowercase(),
            normalized_address(&self.address),
        )
    }
}

/// An address without the spelling differences that do not change where it goes.
fn normalized_address(address: &str) -> String {
    address.trim().trim_end_matches('/').to_ascii_lowercase()
}

/// What the notice that the text goes online is remembered under: the service and its address, so
/// that another address of the same service asks again.
pub fn notice_id(form: &Form) -> String {
    let (service, address) = form.pair();
    format!("{service}@{address}")
}

/// The service name in the user's language.
pub fn service_name(id: &str) -> String {
    match id {
        "ollama" => strings::text(Key::TranslationServiceOllama).to_string(),
        "lmstudio" => strings::text(Key::TranslationServiceLmstudio).to_string(),
        "other" => strings::text(Key::TranslationServiceOther).to_string(),
        _ => service::find(id)
            .and_then(|s| s.name)
            .unwrap_or("?")
            .to_string(),
    }
}

/// The value shown in the settings row of the online service.
pub fn service_summary(s: &lanterna_core::Settings) -> String {
    match s.translation_service.as_deref().and_then(service::find) {
        Some(preset) => {
            let model = s.translation_model.as_deref().unwrap_or(preset.model);
            format!("{} · {model}", service_name(preset.id))
        }
        None => strings::text(Key::TranslationServiceNone).to_string(),
    }
}

/// The text a failed test or translation shows: the reason, in the user's language.
pub fn failure_text(fail: TranslateFail) -> String {
    let key = match fail {
        TranslateFail::KeyRefused => Key::TranslationReasonKeyRefused,
        TranslateFail::Forbidden => Key::TranslationReasonForbidden,
        TranslateFail::NoModel => Key::TranslationReasonModel,
        TranslateFail::Limit => Key::TranslationReasonLimit,
        TranslateFail::Network => Key::TranslationReasonNetwork,
        TranslateFail::Timeout => Key::TranslationReasonTimeout,
        TranslateFail::Address => Key::TranslationReasonAddress,
        TranslateFail::Server(code) => {
            return strings::text_with(
                Key::TranslationReasonServer,
                &[("code", &code.to_string())],
            );
        }
        TranslateFail::Other => Key::TranslationReasonOther,
    };
    strings::text(key).to_string()
}

/// One short line to the service, as the Test button does. `Ok` when it answers.
pub fn test_service(form: &Form) -> Result<(), String> {
    let transport: Arc<dyn HttpTransport> = Arc::new(UreqTransport::default());
    let client = client_for(transport, form);
    match client.complete("Reply with the single word: OK", 16) {
        Ok(_) => Ok(()),
        Err(e) => {
            log::warn!(
                "translation test failed: {}",
                super::logic::describe_failure(&e)
            );
            Err(failure_text(translate_failure(&e)))
        }
    }
}

/// The chat client for a form: a cloud service gets no token limit and no temperature, a local one
/// both.
pub fn client_for(transport: Arc<dyn HttpTransport>, form: &Form) -> ChatClient {
    let address = form.address.trim();
    let mut client = ChatClient::new(transport, address, form.model.trim());
    client.api_key = Some(form.key.trim().to_string()).filter(|k| !k.is_empty());
    client.tuned = service::is_local_address(address);
    client.timeout = Duration::from_secs(60);
    client
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::Lang;

    #[test]
    fn a_form_needs_a_known_service_a_valid_address_and_a_model() {
        let ok = Form {
            service: "openai".into(),
            address: "https://api.openai.com/v1".into(),
            model: "gpt-6-luna".into(),
            key: String::new(),
        };
        assert!(ok.is_complete());
        assert!(
            !Form {
                model: "  ".into(),
                ..ok.clone()
            }
            .is_complete()
        );
        assert!(
            !Form {
                address: "api.openai.com".into(),
                ..ok.clone()
            }
            .is_complete()
        );
        assert!(
            !Form {
                service: "nope".into(),
                ..ok
            }
            .is_complete()
        );
    }

    #[test]
    fn a_preset_fills_the_address_and_the_model_of_its_service() {
        for preset in SERVICES {
            let form = Form::preset(preset.id);
            assert_eq!(form.service, preset.id);
            // Every preset is usable as it is, except "Other", which the user fills in.
            assert_eq!(form.is_complete(), preset.id != "other", "{}", preset.id);
        }
        let ollama = Form::preset("ollama");
        assert!(ollama.is_usable(), "{ollama:?}");
        // An unknown id falls back to the first service.
        assert_eq!(Form::preset("nope").service, SERVICES[0].id);
    }

    #[test]
    fn the_client_of_a_cloud_service_sends_the_key_without_limits_and_a_local_one_the_opposite() {
        let transport: Arc<dyn HttpTransport> = Arc::new(UreqTransport::default());
        let cloud = Form {
            service: "openai".into(),
            address: " https://api.openai.com/v1 ".into(),
            model: "m".into(),
            key: " sk-x ".into(),
        };
        let client = client_for(Arc::clone(&transport), &cloud);
        assert_eq!(
            (
                client.base_url.as_str(),
                client.api_key.as_deref(),
                client.tuned
            ),
            ("https://api.openai.com/v1", Some("sk-x"), false)
        );
        let local = Form {
            service: "ollama".into(),
            address: "http://127.0.0.1:11434/v1".into(),
            model: "m".into(),
            key: String::new(),
        };
        let client = client_for(transport, &local);
        assert_eq!((client.api_key, client.tuned), (None, true));
    }

    #[test]
    fn a_key_is_for_one_service_and_address_and_never_for_plain_http_elsewhere() {
        let openai = Form {
            service: "openai".into(),
            address: "https://api.openai.com/v1".into(),
            model: "m".into(),
            key: "sk-x".into(),
        };
        assert!(openai.is_usable() && !openai.sends_key_in_clear());
        let lan = Form {
            service: "other".into(),
            address: "http://192.168.1.5:8080/v1".into(),
            ..openai.clone()
        };
        assert!(lan.is_complete() && lan.sends_key_in_clear() && !lan.is_usable());
        assert!(
            Form {
                key: String::new(),
                ..lan.clone()
            }
            .is_usable(),
            "no key, nothing to protect"
        );
        let loopback = Form {
            address: "http://127.0.0.1:1234/v1".into(),
            ..lan
        };
        assert!(loopback.is_usable());
        // The pair ignores case and a trailing slash; another address or service is another pair.
        let same = Form {
            address: " HTTPS://API.OPENAI.COM/v1/ ".into(),
            service: "OpenAI".into(),
            ..openai.clone()
        };
        assert_eq!(openai.pair(), same.pair());
        assert_ne!(
            openai.pair(),
            Form {
                address: "https://example.com/v1".into(),
                ..openai.clone()
            }
            .pair()
        );
        assert_ne!(
            openai.pair(),
            Form {
                service: "other".into(),
                ..openai.clone()
            }
            .pair()
        );
        // The remembered notice follows the pair too.
        assert_eq!(notice_id(&openai), notice_id(&same));
        assert_ne!(
            notice_id(&openai),
            notice_id(&Form {
                address: "https://example.com/v1".into(),
                ..openai
            })
        );
    }

    #[test]
    fn the_service_row_names_the_service_and_the_model() {
        strings::set_language(Lang::En);
        let mut s = lanterna_core::Settings::default();
        assert_eq!(service_summary(&s), "Not set up");
        s.translation_service = Some("openai".into());
        assert_eq!(service_summary(&s), "OpenAI · gpt-6-luna");
        s.translation_model = Some("gpt-x".into());
        assert_eq!(service_summary(&s), "OpenAI · gpt-x");
    }

    #[test]
    fn the_key_stays_out_of_the_debug_text() {
        let form = Form {
            service: "openai".into(),
            address: "a".into(),
            model: "m".into(),
            key: "sk-secret".into(),
        };
        assert!(!format!("{form:?}").contains("sk-secret"));
    }

    #[test]
    fn every_failure_has_a_text() {
        strings::set_language(Lang::En);
        assert!(failure_text(TranslateFail::KeyRefused).contains("401"));
        assert!(failure_text(TranslateFail::Server(502)).contains("502"));
        assert_ne!(
            failure_text(TranslateFail::Network),
            failure_text(TranslateFail::Timeout)
        );
    }
}
