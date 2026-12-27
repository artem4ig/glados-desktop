//! Ollama provider adapter and in-memory conversation service.

use std::time::Duration;

use serde::{Deserialize, Serialize};

mod conversation;
mod error;

pub use conversation::{
    ChatProvider, ConversationService, OllamaConfig, OllamaProvider, ProviderFuture,
    DEFAULT_OLLAMA_ENDPOINT,
};
pub use error::{ConversationError, ConversationErrorCode, ProviderError, ProviderErrorKind};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: &'a [ChatMessage],
    stream: bool,
}

#[derive(Deserialize)]
struct ChatResponse {
    message: ChatMessage,
}

/// Send a non-streaming chat request to an Ollama-compatible `/api/chat` endpoint.
pub async fn chat(
    base_url: &str,
    model: &str,
    messages: &[ChatMessage],
) -> Result<String, ProviderError> {
    let endpoint = format!("{}/api/chat", base_url.trim_end_matches('/'));
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|error| ProviderError::new(ProviderErrorKind::RequestFailed, error.to_string()))?;
    let response = client
        .post(endpoint)
        .json(&ChatRequest {
            model,
            messages,
            stream: false,
        })
        .send()
        .await
        .map_err(|error| {
            if error.is_connect() {
                ProviderError::new(
                    ProviderErrorKind::EndpointUnavailable,
                    format!("Could not reach {base_url}: {error}"),
                )
            } else {
                ProviderError::new(ProviderErrorKind::RequestFailed, error.to_string())
            }
        })?;

    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        let detail = body.trim().chars().take(300).collect::<String>();
        let lower_detail = detail.to_ascii_lowercase();
        let model_missing = lower_detail.contains("model")
            && (lower_detail.contains("not found")
                || lower_detail.contains("does not exist")
                || lower_detail.contains("pull"));
        let (kind, message) = if model_missing {
            (
                ProviderErrorKind::ModelUnavailable,
                format!("Model '{model}' is unavailable: {detail}"),
            )
        } else {
            (
                ProviderErrorKind::RequestFailed,
                format!("Ollama returned HTTP {status}: {detail}"),
            )
        };
        return Err(ProviderError::new(kind, message));
    }

    response
        .json::<ChatResponse>()
        .await
        .map(|response| response.message.content)
        .map_err(|error| ProviderError::new(ProviderErrorKind::RequestFailed, error.to_string()))
}
