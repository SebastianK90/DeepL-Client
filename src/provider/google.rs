//! Google Cloud Translation, Basic edition (v2), with an API key.
use super::{ProviderError, TranslationProvider, body, read_key, send_retrying, web::chunks};
use crate::core::{Translation, TranslationRequest, config::ProviderMode};
use async_trait::async_trait;
use serde::Deserialize;
use serde_json::json;

const URL: &str = "https://translation.googleapis.com/language/translate/v2";
/// Google recommends at most 5,000 characters per text.
const PIECE: usize = 5_000;
/// A request takes up to 128 texts and 100 KB; keep room for the JSON around them.
const MAX_TEXTS: usize = 128;
const MAX_BYTES: usize = 60_000;

pub struct GoogleProvider {
    pub client: reqwest::Client,
}

/// Google's code for a DeepL language code.
pub fn google_code(code: &str) -> String {
    match code {
        "EN-GB" | "EN-US" => "en".into(),
        "PT" | "PT-BR" => "pt".into(),
        "PT-PT" => "pt-PT".into(),
        "ZH" => "zh-CN".into(),
        "NB" => "no".into(),
        other => other.to_ascii_lowercase(),
    }
}
/// The DeepL code for a language Google detected.
pub fn deepl_code(code: &str) -> String {
    match code
        .split('-')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "no" | "nn" => "NB".into(),
        base => base.to_ascii_uppercase(),
    }
}

/// The messages for Google's error reasons; Gemini uses the same envelope.
pub(super) fn google_error(status: u16, body: &[u8]) -> Option<&'static str> {
    let text = String::from_utf8_lossy(body);
    let has = |reason: &str| text.contains(reason);
    if has("API_KEY_INVALID") || has("API key not valid") {
        Some("Access denied. Check your API key or try again later.")
    } else if has("SERVICE_DISABLED") || has("accessNotConfigured") {
        Some("The API is not enabled in your Google Cloud project.")
    } else if has("BILLING_DISABLED") {
        Some("Billing is not enabled for your Google Cloud project.")
    } else if status == 429 || has("RESOURCE_EXHAUSTED") {
        Some("Quota exhausted. Please try again later.")
    } else {
        None
    }
}

#[derive(Deserialize)]
struct Envelope {
    data: Data,
}
#[derive(Deserialize)]
struct Data {
    translations: Vec<Item>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    translated_text: String,
    #[serde(default)]
    detected_source_language: String,
}

/// Groups of piece indices that fit one request each.
fn batches(pieces: &[&str]) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    while start < pieces.len() {
        let (mut end, mut size) = (start, 0);
        while end < pieces.len()
            && end - start < MAX_TEXTS
            && (end == start || size + pieces[end].len() <= MAX_BYTES)
        {
            size += pieces[end].len();
            end += 1;
        }
        out.push(start..end);
        start = end;
    }
    out
}

/// The translated pieces put back together, each followed by its original whitespace.
fn join(split: &[Vec<(&str, &str)>], translated: Vec<String>) -> Vec<String> {
    let mut translated = translated.into_iter();
    split
        .iter()
        .map(|parts| {
            parts
                .iter()
                .map(|(_, gap)| translated.next().unwrap_or_default() + gap)
                .collect()
        })
        .collect()
}

impl GoogleProvider {
    /// Translates `texts` in order and returns the language detected in the first one.
    /// Long texts go out as pieces and are joined again with their whitespace.
    async fn run(
        &self,
        request: &TranslationRequest,
        texts: &[String],
    ) -> Result<(Vec<String>, String), ProviderError> {
        let key = read_key(ProviderMode::Google.key_name().unwrap_or_default()).await?;
        let split: Vec<Vec<(&str, &str)>> = texts.iter().map(|t| chunks(t, PIECE)).collect();
        let pieces: Vec<&str> = split.iter().flatten().map(|(piece, _)| *piece).collect();
        let mut translated = Vec::with_capacity(pieces.len());
        let mut detected = String::new();
        for range in batches(&pieces) {
            let mut payload = json!({
                "q": &pieces[range.clone()],
                "target": google_code(&request.target),
                "format": "text",
            });
            if request.source != "AUTO" {
                payload["source"] = json!(google_code(&request.source));
            }
            let response = self
                .client
                .post(URL)
                .header("X-goog-api-key", &key)
                .json(&payload);
            let response = send_retrying(response).await?;
            let bytes = body(response, google_error).await?;
            let items = serde_json::from_slice::<Envelope>(&bytes)
                .map_err(|_| ProviderError::InvalidResponse)?
                .data
                .translations;
            if items.len() != range.len() {
                return Err(ProviderError::InvalidResponse);
            }
            if detected.is_empty() {
                detected = deepl_code(&items[0].detected_source_language);
            }
            translated.extend(items.into_iter().map(|item| item.translated_text));
        }
        Ok((join(&split, translated), detected))
    }
}

#[async_trait]
impl TranslationProvider for GoogleProvider {
    async fn translate(&self, request: &TranslationRequest) -> Result<Translation, ProviderError> {
        let (mut texts, detected_source) = self
            .run(request, std::slice::from_ref(&request.text))
            .await?;
        Ok(Translation {
            text: texts.pop().ok_or(ProviderError::InvalidResponse)?,
            detected_source,
            target: String::new(),
        })
    }
    async fn write(&self, _: &TranslationRequest) -> Result<Translation, ProviderError> {
        Err(ProviderError::Unsupported)
    }
    async fn translate_many(
        &self,
        request: &TranslationRequest,
        texts: &[String],
    ) -> Result<Vec<String>, ProviderError> {
        Ok(self.run(request, texts).await?.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn language_codes_map_both_ways() {
        for (deepl, google) in [
            ("EN-GB", "en"),
            ("PT-BR", "pt"),
            ("PT-PT", "pt-PT"),
            ("ZH", "zh-CN"),
            ("NB", "no"),
            ("DE", "de"),
        ] {
            assert_eq!(google_code(deepl), google);
        }
        for (google, deepl) in [
            ("en", "EN"),
            ("zh-CN", "ZH"),
            ("no", "NB"),
            ("pt-PT", "PT"),
            ("", ""),
        ] {
            assert_eq!(deepl_code(google), deepl);
        }
    }
    #[test]
    fn long_texts_are_joined_with_their_whitespace() {
        let texts = ["Erster Satz. Zweiter Satz.".repeat(400), "kurz".into()];
        let split: Vec<_> = texts.iter().map(|t| chunks(t, PIECE)).collect();
        assert!(split[0].len() > 1);
        let pieces: Vec<String> = split
            .iter()
            .flatten()
            .map(|(p, _)| p.to_uppercase())
            .collect();
        let joined = join(&split, pieces);
        assert_eq!(joined, [texts[0].to_uppercase(), "KURZ".into()]);
    }
    #[test]
    fn requests_stay_within_google_limits() {
        let many = vec!["x"; 300];
        assert_eq!(batches(&many), [0..128, 128..256, 256..300]);
        let large = vec!["y".repeat(25_000).leak() as &str; 5];
        assert_eq!(batches(&large), [0..2, 2..4, 4..5]);
        let huge = ["z".repeat(80_000).leak() as &str];
        assert_eq!(batches(&huge).len(), 1);
    }
    #[test]
    fn google_errors_get_clear_messages_without_server_text() {
        let key = br#"{"error":{"code":400,"message":"API key not valid. secret","details":[{"reason":"API_KEY_INVALID"}]}}"#;
        assert_eq!(
            google_error(400, key),
            Some("Access denied. Check your API key or try again later.")
        );
        assert!(google_error(403, br#"{"reason":"SERVICE_DISABLED"}"#).is_some());
        assert!(google_error(429, b"").is_some());
        assert_eq!(google_error(500, b"secret"), None);
    }
}
