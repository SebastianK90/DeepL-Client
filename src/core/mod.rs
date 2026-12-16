pub mod config;
pub mod history;
pub mod native_text;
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
            return Err("Write does not support this language.".into());
        }
        if self.style != WritingStyle::Default && !STYLE_LANGUAGES.contains(&self.target.as_str()) {
            return Err("Writing styles are unavailable for this language. Choose Default.".into());
        }
        Ok(())
    }
    /// The limit of the selected service: the web backend sends long texts as
    /// 1,500-character pieces, up to 15,000 in total, and Gemini gets one prompt of up
    /// to 15,000; the DeepL API accepts up to 128 KiB; Google Cloud Translation gets
    /// pieces of 5,000 characters.
    pub fn validate_for(&self, provider: config::ProviderMode) -> Result<(), String> {
        use config::ProviderMode::*;
        if provider == Google {
            return Ok(());
        }
        if matches!(provider, Web | Gemini) {
            if self.text.chars().count() > WEB_MAX_CHARS {
                return Err("Maximum 15,000 characters per request.".into());
            }
        } else if serde_json::to_string(&self.text).map_or(usize::MAX, |json| json.len())
            > API_MAX_TEXT_BYTES
        {
            return Err("The text is too large for a DeepL API request (maximum 128 KB).".into());
        }
        Ok(())
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.text.trim().is_empty() {
            return Err("Please enter text.".into());
        }
        if self.text.chars().count() > MAX_CHARS {
            return Err("Maximum 100,000 characters per request.".into());
        }
        if !LANGUAGES.contains(&self.target.as_str()) || self.target == "AUTO" {
            return Err("Invalid target language.".into());
        }
        if !LANGUAGES.contains(&self.source.as_str()) {
            return Err("Invalid source language.".into());
        }
        Ok(())
    }
}

/// Upper bound for any text the app processes (editor, clipboard, selection, OCR).
pub const MAX_CHARS: usize = 100_000;
pub const WEB_MAX_CHARS: usize = 15_000;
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
    /// Set when another target than the requested one was used (see `fallback_target`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target: String,
}

/// Where to translate instead when automatic detection finds the text already written in
/// the target language: the interface language, else English, else German.
pub fn fallback_target(detected: &str, target: &str, ui_language: &str) -> Option<String> {
    let base = |code: &str| code.split('-').next().unwrap_or("").to_ascii_uppercase();
    if detected.is_empty() || base(detected) != base(target) {
        return None;
    }
    [ui_language, "EN", "DE"]
        .iter()
        .map(|code| base(code))
        .find(|code| *code != base(target))
}

#[cfg(test)]
mod fallback_tests {
    use super::fallback_target;
    #[test]
    fn text_in_the_target_language_goes_to_another_language() {
        // Another language was detected: translate as asked.
        assert_eq!(fallback_target("EN", "DE", "de"), None);
        assert_eq!(fallback_target("", "DE", "de"), None);
        // German text, target German: English. English text, target English: the
        // interface language, also for a regional variant.
        assert_eq!(fallback_target("DE", "DE", "de").as_deref(), Some("EN"));
        assert_eq!(fallback_target("en", "EN-GB", "de").as_deref(), Some("DE"));
        assert_eq!(fallback_target("FR", "FR", "it").as_deref(), Some("IT"));
        assert_eq!(fallback_target("EN", "EN-US", "en").as_deref(), Some("DE"));
        assert_eq!(fallback_target("PT", "PT-BR", "en").as_deref(), Some("EN"));
    }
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
    fn web_keeps_15000_characters_and_the_api_follows_its_request_size() {
        let web = request("a".repeat(15_001));
        assert!(web.validate().is_ok());
        assert!(web.validate_for(ProviderMode::Web).is_err());
        assert!(web.validate_for(ProviderMode::Api).is_ok());
        let ascii = request("a".repeat(super::MAX_CHARS));
        assert!(ascii.validate().is_ok());
        assert!(ascii.validate_for(ProviderMode::Api).is_ok());
        // Umlauts take two UTF-8 bytes: 100,000 of them are 200 KB.
        assert!(
            request("ä".repeat(super::MAX_CHARS))
                .validate_for(ProviderMode::Api)
                .is_err()
        );
        // JSON escaping counts: newlines become two bytes in the request body.
        assert!(
            request("a\n".repeat(45_000))
                .validate_for(ProviderMode::Api)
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
                .validate_for(ProviderMode::Api)
                .is_err()
        );
        assert!(
            request("界".repeat(40_000))
                .validate_for(ProviderMode::Api)
                .is_ok()
        );
    }
}
