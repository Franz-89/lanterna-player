//! The online translation services the Mac app still offers. The shared core dropped them (the Windows
//! app translates with local models only), so this copy keeps the Mac dialog compiling until the Mac
//! gets the local-only translation UI; see `legacy.rs` for what is no longer saved.

/// One entry of the service list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Service {
    pub id: &'static str,
    /// Product name; `None` for "Other", which the app names in the user's language.
    pub name: Option<&'static str>,
    /// Base address of the OpenAI-compatible API.
    pub address: &'static str,
    /// Model id suggested for short, cheap requests.
    pub model: &'static str,
    /// Runs on this PC (no key, nothing leaves it).
    pub local: bool,
}

/// Model ids checked against each provider's own documentation on 2026-12-18.
pub const SERVICES: [Service; 6] = [
    Service {
        id: "openai",
        name: Some("OpenAI"),
        address: "https://api.openai.com/v1",
        model: "gpt-6-luna",
        local: false,
    },
    Service {
        id: "gemini",
        name: Some("Google Gemini"),
        address: "https://generativelanguage.googleapis.com/v1beta/openai",
        model: "gemini-3.5-flash-lite",
        local: false,
    },
    Service {
        id: "anthropic",
        name: Some("Anthropic Claude"),
        address: "https://api.anthropic.com/v1",
        model: "claude-haiku-5-5",
        local: false,
    },
    Service {
        id: "ollama",
        name: Some("Ollama"),
        address: "http://127.0.0.1:11434/v1",
        model: "gemma3:4b",
        local: true,
    },
    Service {
        id: "lmstudio",
        name: Some("LM Studio"),
        address: "http://127.0.0.1:1234/v1",
        model: "google/gemma-3-4b",
        local: true,
    },
    Service {
        id: "other",
        name: None,
        address: "",
        model: "",
        local: false,
    },
];

pub fn find(id: &str) -> Option<&'static Service> {
    SERVICES.iter().find(|s| s.id == id)
}

/// The address is an `http://` or `https://` URL with a host; what the translation will talk to.
pub fn valid_address(address: &str) -> bool {
    lanterna_core::speech::http::parse_url(address).is_some()
}

/// Whether a request to `address` stays on this PC.
pub fn is_local_address(address: &str) -> bool {
    lanterna_core::speech::http::parse_url(address)
        .is_some_and(|u| !u.https && lanterna_core::speech::http::is_loopback_host(&u.host))
}

/// A key would travel in clear text to another computer: a plain `http://` address that is not this PC.
pub fn would_send_key_in_clear(address: &str) -> bool {
    lanterna_core::speech::http::parse_url(address)
        .is_some_and(|u| !u.https && !lanterna_core::speech::http::is_loopback_host(&u.host))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_has_a_valid_address_except_other() {
        for s in SERVICES.iter().filter(|s| s.id != "other") {
            assert!(valid_address(s.address) && !s.model.is_empty(), "{}", s.id);
            assert_eq!(is_local_address(s.address), s.local, "{}", s.id);
        }
        assert!(find("anthropic").is_some_and(|s| s.model == "claude-haiku-5-5"));
        assert!(
            find("nope").is_none() && !valid_address("api.openai.com") && !valid_address("ftp://x")
        );
    }

    #[test]
    fn a_key_is_never_for_plain_http_to_another_computer() {
        assert!(
            would_send_key_in_clear("http://192.168.1.20:11434/v1")
                && would_send_key_in_clear("http://llm.example.com/v1")
        );
        assert!(!would_send_key_in_clear("https://api.openai.com/v1"));
        assert!(
            !would_send_key_in_clear("http://127.0.0.1:1234/v1")
                && !would_send_key_in_clear("http://localhost:1234/v1")
                && !would_send_key_in_clear("http://[::1]:1234/v1")
        );
        assert!(!would_send_key_in_clear("nonsense"));
    }

    #[test]
    fn ids_are_unique() {
        for s in SERVICES {
            assert_eq!(SERVICES.iter().filter(|o| o.id == s.id).count(), 1);
        }
    }
}
