//! Ollama-compatible chat API adapter.

use anyhow::Result;
use serde::{Deserialize, Serialize};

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
pub async fn chat(base_url: &str, model: &str, messages: &[ChatMessage]) -> Result<String> {
    let endpoint = format!("{}/api/chat", base_url.trim_end_matches('/'));
    let response = reqwest::Client::new()
        .post(endpoint)
        .json(&ChatRequest {
            model,
            messages,
            stream: false,
        })
        .send()
        .await?
        .error_for_status()?;

    Ok(response.json::<ChatResponse>().await?.message.content)
}
