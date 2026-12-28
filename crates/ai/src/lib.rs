//! Ollama provider adapter and in-memory conversation service.

use std::time::Duration;

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};

mod conversation;
mod error;

pub use conversation::{
    ChatProvider, ConversationService, ModelListFuture, OllamaConfig, OllamaProvider,
    ProviderFuture, DEFAULT_OLLAMA_ENDPOINT,
};
pub use error::{ConversationError, ConversationErrorCode, ProviderError, ProviderErrorKind};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OllamaModel {
    pub name: String,
    pub size: u64,
    pub digest: String,
    #[serde(rename = "modifiedAt", alias = "modified_at")]
    pub modified_at: String,
    #[serde(default)]
    pub details: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct OllamaTagsResponse {
    #[serde(default)]
    models: Vec<OllamaModel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Deserialize)]
struct OllamaStreamFrame {
    #[serde(default)]
    message: Option<ChatMessage>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    #[serde(rename = "done")]
    _done: bool,
}

/// Decode one Ollama NDJSON line. Empty keep-alive lines do not produce tokens.
pub fn parse_stream_frame(line: &[u8]) -> Result<Option<String>, ProviderError> {
    if line.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    let frame: OllamaStreamFrame = serde_json::from_slice(line).map_err(|error| {
        ProviderError::new(
            ProviderErrorKind::RequestFailed,
            format!("Invalid Ollama streaming response: {error}"),
        )
    })?;
    if let Some(error) = frame.error {
        return Err(classify_ollama_error(&error));
    }
    Ok(frame
        .message
        .map(|message| message.content)
        .filter(|text| !text.is_empty()))
}

#[derive(Default)]
struct NdjsonDecoder {
    pending: Vec<u8>,
}

impl NdjsonDecoder {
    fn push(&mut self, bytes: &[u8]) -> Result<Vec<String>, ProviderError> {
        self.pending.extend_from_slice(bytes);
        let mut chunks = Vec::new();
        while let Some(newline) = self.pending.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=newline).collect();
            if let Some(text) = parse_stream_frame(&line[..line.len() - 1])? {
                chunks.push(text);
            }
        }
        Ok(chunks)
    }

    fn finish(&mut self) -> Result<Vec<String>, ProviderError> {
        if self.pending.is_empty() {
            return Ok(Vec::new());
        }
        let final_line = std::mem::take(&mut self.pending);
        Ok(parse_stream_frame(&final_line)?.into_iter().collect())
    }
}

pub async fn list_models(base_url: &str) -> Result<Vec<OllamaModel>, ProviderError> {
    let endpoint = format!("{}/api/tags", base_url.trim_end_matches('/'));
    let client = http_client()?;
    let response = client.get(endpoint).send().await.map_err(|error| {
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
        return Err(ProviderError::new(
            ProviderErrorKind::RequestFailed,
            format!("Ollama returned HTTP {status}: {}", body.trim()),
        ));
    }
    response
        .json::<OllamaTagsResponse>()
        .await
        .map(|tags| tags.models)
        .map_err(|error| ProviderError::new(ProviderErrorKind::RequestFailed, error.to_string()))
}

/// Stream content tokens from Ollama until completion or cancellation.
pub async fn stream_chat(
    base_url: &str,
    model: &str,
    messages: &[ChatMessage],
    chunks: mpsc::Sender<String>,
    mut cancellation: watch::Receiver<bool>,
) -> Result<(), ProviderError> {
    let endpoint = format!("{}/api/chat", base_url.trim_end_matches('/'));
    let client = http_client()?;
    let response = tokio::select! {
        _ = cancellation_requested(&mut cancellation) => {
            return Err(ProviderError::new(ProviderErrorKind::Cancelled, "Generation cancelled."));
        }
        response = client.post(endpoint).json(&ChatRequest { model, messages, stream: true }).send() => {
            response.map_err(|error| {
                if error.is_connect() {
                    ProviderError::new(ProviderErrorKind::EndpointUnavailable, format!("Could not reach {base_url}: {error}"))
                } else {
                    ProviderError::new(ProviderErrorKind::RequestFailed, error.to_string())
                }
            })?
        }
    };

    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(classify_http_error(status, model, &body));
    }

    let mut bytes = response.bytes_stream();
    let mut decoder = NdjsonDecoder::default();
    loop {
        let next = tokio::select! {
            _ = cancellation_requested(&mut cancellation) => {
                return Err(ProviderError::new(ProviderErrorKind::Cancelled, "Generation cancelled."));
            }
            next = bytes.next() => next,
        };
        let Some(next) = next else { break };
        let chunk = next.map_err(|error| {
            ProviderError::new(ProviderErrorKind::RequestFailed, error.to_string())
        })?;
        for text in decoder.push(&chunk)? {
            if chunks.send(text).await.is_err() {
                return Err(ProviderError::new(
                    ProviderErrorKind::Cancelled,
                    "Generation consumer closed.",
                ));
            }
        }
    }
    for text in decoder.finish()? {
        if chunks.send(text).await.is_err() {
            return Err(ProviderError::new(
                ProviderErrorKind::Cancelled,
                "Generation consumer closed.",
            ));
        }
    }
    Ok(())
}

/// Send a non-streaming chat request to an Ollama-compatible `/api/chat` endpoint.
pub async fn chat(
    base_url: &str,
    model: &str,
    messages: &[ChatMessage],
) -> Result<String, ProviderError> {
    let endpoint = format!("{}/api/chat", base_url.trim_end_matches('/'));
    let client = http_client()?;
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
        return Err(classify_http_error(status, model, &detail));
    }

    response
        .json::<ChatResponse>()
        .await
        .map(|response| response.message.content)
        .map_err(|error| ProviderError::new(ProviderErrorKind::RequestFailed, error.to_string()))
}

fn http_client() -> Result<reqwest::Client, ProviderError> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|error| ProviderError::new(ProviderErrorKind::RequestFailed, error.to_string()))
}

fn classify_http_error(status: reqwest::StatusCode, model: &str, body: &str) -> ProviderError {
    let detail = body.trim().chars().take(300).collect::<String>();
    let lower_detail = detail.to_ascii_lowercase();
    let model_missing = lower_detail.contains("model")
        && (lower_detail.contains("not found")
            || lower_detail.contains("does not exist")
            || lower_detail.contains("pull"));
    if model_missing {
        ProviderError::new(
            ProviderErrorKind::ModelUnavailable,
            format!("Model '{model}' is unavailable: {detail}"),
        )
    } else {
        ProviderError::new(
            ProviderErrorKind::RequestFailed,
            format!("Ollama returned HTTP {status}: {detail}"),
        )
    }
}

fn classify_ollama_error(message: &str) -> ProviderError {
    let detail = message.to_ascii_lowercase();
    if detail.contains("model")
        && (detail.contains("not found")
            || detail.contains("does not exist")
            || detail.contains("pull"))
    {
        ProviderError::new(ProviderErrorKind::ModelUnavailable, message)
    } else {
        ProviderError::new(ProviderErrorKind::RequestFailed, message)
    }
}

async fn cancellation_requested(cancellation: &mut watch::Receiver<bool>) {
    loop {
        if *cancellation.borrow() || cancellation.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoder_handles_split_ndjson_lines_and_multiple_content_chunks() {
        let mut decoder = NdjsonDecoder::default();
        assert!(decoder
            .push(br#"{"message":{"role":"assistant","content":"Hel"}"#)
            .expect("partial frame should buffer")
            .is_empty());
        let chunks = decoder
            .push(
                concat!(
                    ",\"done\":false}\n",
                    "{\"message\":{\"role\":\"assistant\",\"content\":\"lo\"},\"done\":false}\n",
                    "{\"message\":{\"role\":\"assistant\",\"content\":\"!\"},\"done\":true}"
                )
                .as_bytes(),
            )
            .expect("complete frames should parse");
        let mut complete = chunks.concat();
        complete.push_str(&decoder.finish().expect("final frame should parse").concat());
        assert_eq!(complete, "Hello!");
    }

    #[test]
    fn decoder_surfaces_provider_errors_inside_stream_frames() {
        let mut decoder = NdjsonDecoder::default();
        let error = decoder
            .push(b"{\"error\":\"model qwen not found\"}\n")
            .expect_err("stream error should be surfaced");
        assert_eq!(error.kind, ProviderErrorKind::ModelUnavailable);
    }

    #[test]
    fn parses_available_model_metadata() {
        let response: OllamaTagsResponse = serde_json::from_str(
            r#"{"models":[{"name":"qwen2.5:3b","size":123,"digest":"sha256:abc","modified_at":"2026-01-01T00:00:00Z","details":{"family":"qwen2"}}]}"#,
        )
        .expect("model metadata should deserialize");
        assert_eq!(response.models[0].name, "qwen2.5:3b");
        assert_eq!(response.models[0].size, 123);
        assert_eq!(
            response.models[0].details.as_ref().unwrap()["family"],
            "qwen2"
        );
    }
}
