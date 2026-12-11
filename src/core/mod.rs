pub mod config;
pub mod history;
pub mod placement;
pub mod popup;
pub mod quick_session;
pub mod window_size;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WritingStyle {
    #[default]
    Default,
    Simple,
    Business,
    Academic,
    Casual,
}
impl WritingStyle {
    pub fn value(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Simple => Some("simple"),
            Self::Business => Some("business"),
            Self::Academic => Some("academic"),
            Self::Casual => Some("casual"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TranslationRequest {
    pub text: String,
    pub source: String,
    pub target: String,
    #[serde(default)]
    pub style: WritingStyle,
}

impl TranslationRequest {
    pub fn validate_write(&self) -> Result<(), String> {
        self.validate()?;
        if !WRITE_LANGUAGES.contains(&self.target.as_str()) {
            return Err("Write unterstützt diese Sprache nicht.".into());
        }
        if self.style != WritingStyle::Default && !STYLE_LANGUAGES.contains(&self.target.as_str()) {
            return Err(
                "Schreibstile sind für diese Sprache nicht verfügbar. Bitte Standard wählen."
                    .into(),
            );
        }
        Ok(())
    }
    /// The limit of the selected service: the undocumented web backend stays at
    /// 5,000 characters; the official API accepts request bodies up to 128 KiB.
    pub fn validate_for(&self, provider: config::ProviderMode) -> Result<(), String> {
        if provider == config::ProviderMode::Web {
            if self.text.chars().count() > WEB_MAX_CHARS {
                return Err("Maximal 5.000 Zeichen pro Anfrage.".into());
            }
        } else if serde_json::to_string(&self.text).map_or(usize::MAX, |json| json.len())
            > API_MAX_TEXT_BYTES
        {
            return Err("Der Text ist zu groß für eine DeepL-API-Anfrage (maximal 128 KB).".into());
        }
        Ok(())
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.text.trim().is_empty() {
            return Err("Bitte Text eingeben.".into());
        }
        if self.text.chars().count() > MAX_CHARS {
            return Err("Maximal 100.000 Zeichen pro Anfrage.".into());
        }
        if !LANGUAGES.contains(&self.target.as_str()) || self.target == "AUTO" {
            return Err("Ungültige Zielsprache.".into());
        }
        if !LANGUAGES.contains(&self.source.as_str()) {
            return Err("Ungültige Quellsprache.".into());
        }
        Ok(())
    }
}

/// Upper bound for any text the app processes (editor, clipboard, selection, OCR).
pub const MAX_CHARS: usize = 100_000;
pub const WEB_MAX_CHARS: usize = 5_000;
/// DeepL caps the whole request at 128 KiB; keep 1 KiB for the other JSON fields.
const API_MAX_TEXT_BYTES: usize = 127 * 1024;

pub const STYLE_LANGUAGES: &[&str] = &[
    "DE", "EN", "EN-GB", "EN-US", "FR", "ES", "IT", "PT", "PT-BR", "PT-PT",
];

pub const WRITE_LANGUAGES: &[&str] = &[
    "DE", "EN", "EN-GB", "EN-US", "FR", "ES", "IT", "PT", "PT-BR", "PT-PT", "JA", "ZH", "KO",
];

pub const LANGUAGES: &[&str] = &[
    "AUTO", "DE", "EN", "EN-GB", "EN-US", "FR", "ES", "IT", "NL", "PL", "PT", "PT-BR", "PT-PT",
    "JA", "ZH", "KO", "RU", "UK", "CS", "DA", "EL", "FI", "HU", "ID", "NB", "RO", "SK", "SL", "SV",
    "TR", "BG", "ET", "LT", "LV", "AR",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Translation {
    pub text: String,
    pub detected_source: String,
}

#[cfg(test)]
mod limit_tests {
    use super::{TranslationRequest, config::ProviderMode};
    fn request(text: String) -> TranslationRequest {
        TranslationRequest {
            text,
            source: "AUTO".into(),
            target: "DE".into(),
            style: Default::default(),
        }
    }
    #[test]
    fn web_keeps_5000_characters_and_the_api_follows_its_request_size() {
        let web = request("a".repeat(5_001));
        assert!(web.validate().is_ok());
        assert!(web.validate_for(ProviderMode::Web).is_err());
        assert!(web.validate_for(ProviderMode::ApiFree).is_ok());
        let ascii = request("a".repeat(super::MAX_CHARS));
        assert!(ascii.validate().is_ok());
        assert!(ascii.validate_for(ProviderMode::ApiPro).is_ok());
        // Umlauts take two UTF-8 bytes: 100,000 of them are 200 KB.
        assert!(
            request("ä".repeat(super::MAX_CHARS))
                .validate_for(ProviderMode::ApiPro)
                .is_err()
        );
        // JSON escaping counts: newlines become two bytes in the request body.
        assert!(
            request("a\n".repeat(45_000))
                .validate_for(ProviderMode::ApiFree)
                .is_err()
        );
        assert!(
            request("a".repeat(super::MAX_CHARS + 1))
                .validate()
                .is_err()
        );
        // 50,000 CJK characters are 150 KB and exceed the 128 KiB request.
        assert!(
            request("界".repeat(50_000))
                .validate_for(ProviderMode::ApiFree)
                .is_err()
        );
        assert!(
            request("界".repeat(40_000))
                .validate_for(ProviderMode::ApiFree)
                .is_ok()
        );
    }
}
