use super::{ProviderError, TranslationProvider, decode, decode_many, decode_write};
use crate::core::{Translation, TranslationRequest, config::key_entry};
use async_trait::async_trait;
use serde_json::json;

pub struct ApiProvider {
    pub client: reqwest::Client,
}
/// Free-plan keys (legacy API Free and the newer free plans) end in ":fx" and use
/// api-free.deepl.com; paid keys use api.deepl.com. The other host is the fallback.
fn hosts(key: &str) -> [&'static str; 2] {
    if key.trim().ends_with(":fx") {
        ["api-free.deepl.com", "api.deepl.com"]
    } else {
        ["api.deepl.com", "api-free.deepl.com"]
    }
}
impl ApiProvider {
    pub fn write_payload(request: &TranslationRequest) -> serde_json::Value {
        let mut payload =
            json!({"text": [&request.text], "target_lang": request.target.to_lowercase()});
        if let Some(style) = request.style.value() {
            payload["writing_style"] = json!(style);
        }
        payload
    }
    /// `client` is shared app-wide so connections and TLS sessions are reused.
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }
    /// DeepL answers 403 when a key is sent to the wrong plan's host; retry once there.
    async fn post(
        &self,
        path: &str,
        payload: &serde_json::Value,
    ) -> Result<reqwest::Response, ProviderError> {
        let key = self.key().await?;
        let auth = format!("DeepL-Auth-Key {}", key.trim());
        let [first, second] = hosts(&key);
        let send = |host: &str| {
            self.client
                .post(format!("https://{host}/v2/{path}"))
                .header("Authorization", &auth)
                .json(payload)
                .send()
        };
        let response = send(first).await?;
        if response.status() == reqwest::StatusCode::FORBIDDEN {
            return Ok(send(second).await?);
        }
        Ok(response)
    }
    async fn key(&self) -> Result<String, ProviderError> {
        let key = tokio::task::spawn_blocking(|| {
            key_entry()
                .map_err(|e| ProviderError::Keyring(e.to_string()))?
                .get_password()
                .map_err(|e| match e {
                    keyring_core::Error::NoEntry => ProviderError::MissingKey,
                    other => ProviderError::Keyring(other.to_string()),
                })
        })
        .await
        .map_err(|_| ProviderError::MissingKey)??;
        if key.trim().is_empty() {
            return Err(ProviderError::MissingKey);
        }
        Ok(key)
    }
}
/// One body for single and batched translations, so both always use the same options.
fn translate_payload(request: &TranslationRequest, texts: &[String]) -> serde_json::Value {
    let mut payload = json!({"text": texts, "target_lang": &request.target});
    if request.source != "AUTO" {
        payload["source_lang"] = json!(request.source.split('-').next().unwrap_or(&request.source));
    }
    payload
}
#[async_trait]
impl TranslationProvider for ApiProvider {
    async fn translate(&self, request: &TranslationRequest) -> Result<Translation, ProviderError> {
        let payload = translate_payload(request, std::slice::from_ref(&request.text));
        decode(self.post("translate", &payload).await?).await
    }
    async fn write(&self, request: &TranslationRequest) -> Result<Translation, ProviderError> {
        let payload = Self::write_payload(request);
        decode_write(self.post("write/rephrase", &payload).await?).await
    }
    /// One request for all texts; DeepL accepts up to 50 texts and 128 KiB per request.
    async fn translate_many(
        &self,
        request: &TranslationRequest,
        texts: &[String],
    ) -> Result<Vec<String>, ProviderError> {
        let payload = translate_payload(request, texts);
        decode_many(self.post("translate", &payload).await?, texts.len()).await
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn free_keys_try_the_free_host_first_and_paid_keys_the_paid_host() {
        assert_eq!(
            super::hosts(" 1234:fx "),
            ["api-free.deepl.com", "api.deepl.com"]
        );
        assert_eq!(
            super::hosts("1234"),
            ["api.deepl.com", "api-free.deepl.com"]
        );
    }
}
