use std::{future::Future, pin::Pin};

use tokio::sync::{mpsc, watch, Mutex, RwLock};

use crate::{
    error::{ConversationError, ConversationErrorCode, ProviderError, ProviderErrorKind},
    list_models, stream_chat, ChatMessage, OllamaModel,
};

pub const DEFAULT_OLLAMA_ENDPOINT: &str = "http://localhost:11434";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OllamaConfig {
    pub endpoint: String,
    /// Empty until a user selects an installed model; no model is assumed to exist.
    pub model: String,
}

impl OllamaConfig {
    pub fn from_environment() -> Self {
        let endpoint = std::env::var("GLADOS_OLLAMA_ENDPOINT")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_OLLAMA_ENDPOINT.to_owned());
        let model = std::env::var("GLADOS_OLLAMA_MODEL")
            .unwrap_or_default()
            .trim()
            .to_owned();
        Self { endpoint, model }
    }
}

impl Default for OllamaConfig {
    fn default() -> Self {
        Self {
            endpoint: DEFAULT_OLLAMA_ENDPOINT.to_owned(),
            model: String::new(),
        }
    }
}

pub type ProviderFuture<'a> = Pin<Box<dyn Future<Output = Result<(), ProviderError>> + Send + 'a>>;
pub type ModelListFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<OllamaModel>, ProviderError>> + Send + 'a>>;

/// Provider boundary used by the conversation service and mocked tests.
pub trait ChatProvider: Send + Sync {
    fn stream<'a>(
        &'a self,
        endpoint: &'a str,
        model: &'a str,
        messages: &'a [ChatMessage],
        chunks: mpsc::Sender<String>,
        cancellation: watch::Receiver<bool>,
    ) -> ProviderFuture<'a>;

    fn list_models<'a>(&'a self, endpoint: &'a str) -> ModelListFuture<'a>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct OllamaProvider;

impl ChatProvider for OllamaProvider {
    fn stream<'a>(
        &'a self,
        endpoint: &'a str,
        model: &'a str,
        messages: &'a [ChatMessage],
        chunks: mpsc::Sender<String>,
        cancellation: watch::Receiver<bool>,
    ) -> ProviderFuture<'a> {
        Box::pin(stream_chat(endpoint, model, messages, chunks, cancellation))
    }

    fn list_models<'a>(&'a self, endpoint: &'a str) -> ModelListFuture<'a> {
        Box::pin(list_models(endpoint))
    }
}

/// Session-only transcript. Async locks serialize transcript writes and runtime model changes.
pub struct ConversationService<P: ChatProvider> {
    config: RwLock<OllamaConfig>,
    provider: P,
    history: Mutex<Vec<ChatMessage>>,
}

impl ConversationService<OllamaProvider> {
    pub fn new(config: OllamaConfig) -> Self {
        Self::with_provider(config, OllamaProvider)
    }
}

impl<P: ChatProvider> ConversationService<P> {
    pub fn with_provider(config: OllamaConfig, provider: P) -> Self {
        Self {
            config: RwLock::new(config),
            provider,
            history: Mutex::new(Vec::new()),
        }
    }

    pub async fn config(&self) -> OllamaConfig {
        self.config.read().await.clone()
    }

    pub async fn available_models(&self) -> Result<Vec<OllamaModel>, ConversationError> {
        let config = self.config.read().await.clone();
        self.provider
            .list_models(&config.endpoint)
            .await
            .map_err(map_provider_error)
    }

    pub async fn set_active_model(&self, model: &str) -> Result<OllamaConfig, ConversationError> {
        let model = model.trim();
        if model.is_empty() {
            return Err(ConversationError::new(
                ConversationErrorCode::ModelNotConfigured,
                "Оберіть встановлену модель Ollama.",
            ));
        }
        let config = self.config.read().await.clone();
        let models = self
            .provider
            .list_models(&config.endpoint)
            .await
            .map_err(map_provider_error)?;
        if !models.iter().any(|available| available.name == model) {
            return Err(ConversationError::new(
                ConversationErrorCode::ModelUnavailable,
                format!("Модель «{model}» не знайдена серед встановлених моделей Ollama."),
            ));
        }
        let mut active = self.config.write().await;
        active.model = model.to_owned();
        Ok(active.clone())
    }

    pub async fn stream_message<F>(
        &self,
        system_prompt: &str,
        user_message: &str,
        mut cancellation: watch::Receiver<bool>,
        mut on_chunk: F,
    ) -> Result<ChatMessage, ConversationError>
    where
        F: FnMut(&str),
    {
        let content = user_message.trim();
        if content.is_empty() {
            return Err(ConversationError::new(
                ConversationErrorCode::EmptyMessage,
                "Введіть повідомлення перед надсиланням.",
            ));
        }
        let config = self.config.read().await.clone();
        if config.model.trim().is_empty() {
            return Err(ConversationError::new(
                ConversationErrorCode::ModelNotConfigured,
                "Модель Ollama не налаштована. Оберіть встановлену модель у списку.",
            ));
        }

        // The async transcript lock serializes turns, but never blocks an executor thread.
        // User and assistant messages are committed together only after a complete response.
        let mut history = self.history.lock().await;
        let user_message = ChatMessage {
            role: "user".to_owned(),
            content: content.to_owned(),
        };
        let mut request_messages = Vec::with_capacity(history.len() + 2);
        request_messages.push(ChatMessage {
            role: "system".to_owned(),
            content: system_prompt.to_owned(),
        });
        request_messages.extend(history.iter().cloned());
        request_messages.push(user_message.clone());

        let (chunk_tx, mut chunk_rx) = mpsc::channel::<String>(16);
        let mut provider_request = Box::pin(self.provider.stream(
            &config.endpoint,
            config.model.trim(),
            &request_messages,
            chunk_tx,
            cancellation.clone(),
        ));
        let mut provider_finished = false;
        let mut response = String::new();
        loop {
            tokio::select! {
                changed = cancellation.changed() => {
                    if changed.is_err() || *cancellation.borrow() {
                        return Err(cancelled_error());
                    }
                }
                chunk = chunk_rx.recv(), if !provider_finished => {
                    if let Some(chunk) = chunk {
                        response.push_str(&chunk);
                        on_chunk(&chunk);
                    }
                }
                result = &mut provider_request, if !provider_finished => {
                    result.map_err(map_provider_error)?;
                    provider_finished = true;
                }
            }
            if provider_finished {
                while let Ok(chunk) = chunk_rx.try_recv() {
                    response.push_str(&chunk);
                    on_chunk(&chunk);
                }
                break;
            }
        }
        if *cancellation.borrow() {
            return Err(cancelled_error());
        }
        if response.trim().is_empty() {
            return Err(ConversationError::new(
                ConversationErrorCode::ProviderError,
                "Ollama завершила генерацію без тексту відповіді.",
            ));
        }

        let assistant_message = ChatMessage {
            role: "assistant".to_owned(),
            content: response,
        };
        history.push(user_message);
        history.push(assistant_message.clone());
        Ok(assistant_message)
    }

    pub async fn history(&self) -> Vec<ChatMessage> {
        self.history.lock().await.clone()
    }

    pub async fn clear(&self) {
        self.history.lock().await.clear();
    }
}

fn cancelled_error() -> ConversationError {
    ConversationError::new(
        ConversationErrorCode::Cancelled,
        "Генерацію відповіді зупинено.",
    )
}

fn map_provider_error(error: ProviderError) -> ConversationError {
    let (code, message) = match error.kind {
        ProviderErrorKind::EndpointUnavailable => (
            ConversationErrorCode::EndpointUnavailable,
            format!(
                "Не вдалося під’єднатися до Ollama. Перевірте, що сервіс запущений на налаштованій адресі. Деталі: {}",
                error.message
            ),
        ),
        ProviderErrorKind::ModelUnavailable => (
            ConversationErrorCode::ModelUnavailable,
            format!(
                "Модель Ollama не знайдена або не встановлена. Перевірте вибір моделі. Деталі: {}",
                error.message
            ),
        ),
        ProviderErrorKind::RequestFailed => (
            ConversationErrorCode::ProviderError,
            format!("Помилка запиту до Ollama: {}", error.message),
        ),
        ProviderErrorKind::Cancelled => (ConversationErrorCode::Cancelled, error.message),
    };
    ConversationError::new(code, message)
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{Arc, Mutex as StdMutex},
        time::Duration,
    };

    use super::*;

    #[derive(Clone)]
    struct MockProvider {
        chunks: Vec<String>,
        failure: Option<ProviderError>,
        models: Vec<OllamaModel>,
        calls: Arc<StdMutex<Vec<(String, Vec<ChatMessage>)>>>,
        wait_for_cancel: bool,
    }

    impl MockProvider {
        fn responding(chunks: &[&str]) -> Self {
            Self {
                chunks: chunks.iter().map(|chunk| (*chunk).to_owned()).collect(),
                failure: None,
                models: vec![model("qwen2.5:3b"), model("llama3.2")],
                calls: Arc::default(),
                wait_for_cancel: false,
            }
        }
    }

    impl ChatProvider for MockProvider {
        fn stream<'a>(
            &'a self,
            _endpoint: &'a str,
            model_name: &'a str,
            messages: &'a [ChatMessage],
            chunks: mpsc::Sender<String>,
            mut cancellation: watch::Receiver<bool>,
        ) -> ProviderFuture<'a> {
            let calls = Arc::clone(&self.calls);
            let messages = messages.to_vec();
            let model_name = model_name.to_owned();
            let chunks_to_send = self.chunks.clone();
            let failure = self.failure.clone();
            let wait_for_cancel = self.wait_for_cancel;
            Box::pin(async move {
                calls
                    .lock()
                    .expect("mock call lock should be available")
                    .push((model_name, messages));
                for chunk in chunks_to_send {
                    if *cancellation.borrow() {
                        return Err(ProviderError::new(
                            ProviderErrorKind::Cancelled,
                            "cancelled",
                        ));
                    }
                    chunks.send(chunk).await.map_err(|_| {
                        ProviderError::new(ProviderErrorKind::Cancelled, "consumer closed")
                    })?;
                }
                if wait_for_cancel {
                    loop {
                        if cancellation.changed().await.is_err() || *cancellation.borrow() {
                            return Err(ProviderError::new(
                                ProviderErrorKind::Cancelled,
                                "cancelled",
                            ));
                        }
                    }
                }
                if let Some(error) = failure {
                    Err(error)
                } else {
                    Ok(())
                }
            })
        }

        fn list_models<'a>(&'a self, _endpoint: &'a str) -> ModelListFuture<'a> {
            let models = self.models.clone();
            Box::pin(async move { Ok(models) })
        }
    }

    fn model(name: &str) -> OllamaModel {
        OllamaModel {
            name: name.to_owned(),
            size: 1024,
            digest: "sha256:test".to_owned(),
            modified_at: "2026-01-01T00:00:00Z".to_owned(),
            details: None,
        }
    }

    fn test_config() -> OllamaConfig {
        OllamaConfig {
            endpoint: DEFAULT_OLLAMA_ENDPOINT.to_owned(),
            model: "qwen2.5:3b".to_owned(),
        }
    }

    #[tokio::test]
    async fn streams_multiple_chunks_and_commits_one_complete_assistant_message() {
        let service = ConversationService::with_provider(
            test_config(),
            MockProvider::responding(&["Hello", " ", "there!"]),
        );
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let mut rendered = String::new();
        let response = service
            .stream_message("GLaDOS system prompt", "Hi", cancel_rx, |chunk| {
                rendered.push_str(chunk);
            })
            .await
            .expect("mock stream should complete");
        drop(cancel_tx);

        assert_eq!(rendered, "Hello there!");
        assert_eq!(response.content, "Hello there!");
        assert_eq!(service.history().await.len(), 2);
    }

    #[tokio::test]
    async fn injects_personality_prompt_but_never_persists_system_message() {
        let provider = MockProvider::responding(&["ok"]);
        let calls = Arc::clone(&provider.calls);
        let service = ConversationService::with_provider(test_config(), provider);
        let (_cancel_tx, cancel_rx) = watch::channel(false);

        service
            .stream_message("Active GLaDOS personality", "hello", cancel_rx, |_| {})
            .await
            .expect("mock stream should complete");

        let calls = calls.lock().expect("mock call lock should be available");
        assert_eq!(calls[0].1[0].role, "system");
        assert_eq!(calls[0].1[0].content, "Active GLaDOS personality");
        assert!(service
            .history()
            .await
            .iter()
            .all(|message| message.role != "system"));
    }

    #[tokio::test]
    async fn cancellation_discards_partial_turn_and_returns_error() {
        let provider = MockProvider {
            wait_for_cancel: true,
            ..MockProvider::responding(&["partial"])
        };
        let service = ConversationService::with_provider(test_config(), provider);
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let task = tokio::spawn(async move {
            service
                .stream_message("prompt", "question", cancel_rx, |_| {})
                .await
        });
        tokio::time::sleep(Duration::from_millis(10)).await;
        cancel_tx.send(true).expect("cancel channel should be open");
        let result = task.await.expect("conversation task should finish");

        assert_eq!(
            result.expect_err("cancel should return error").code,
            ConversationErrorCode::Cancelled
        );
    }

    #[tokio::test]
    async fn streaming_error_discards_partial_turn() {
        let mut provider = MockProvider::responding(&["partial"]);
        provider.failure = Some(ProviderError::new(
            ProviderErrorKind::RequestFailed,
            "stream failed",
        ));
        let service = ConversationService::with_provider(test_config(), provider);
        let (_cancel_tx, cancel_rx) = watch::channel(false);

        let error = service
            .stream_message("prompt", "question", cancel_rx, |_| {})
            .await
            .expect_err("streaming error should fail request");

        assert_eq!(error.code, ConversationErrorCode::ProviderError);
        assert!(service.history().await.is_empty());
    }

    #[tokio::test]
    async fn model_listing_and_switching_preserve_endpoint_and_history() {
        let provider = MockProvider::responding(&["reply"]);
        let calls = Arc::clone(&provider.calls);
        let service = ConversationService::with_provider(test_config(), provider);
        let (_cancel_tx, cancel_rx) = watch::channel(false);
        service
            .stream_message("personality prompt", "remember context", cancel_rx, |_| {})
            .await
            .expect("test conversation should succeed");

        assert_eq!(
            service.available_models().await.expect("models listed")[0].name,
            "qwen2.5:3b"
        );
        service
            .set_active_model("llama3.2")
            .await
            .expect("installed model can be selected");
        assert_eq!(service.config().await.model, "llama3.2");
        let (_cancel_tx, cancel_rx) = watch::channel(false);
        service
            .stream_message("personality prompt", "continue context", cancel_rx, |_| {})
            .await
            .expect("request after model switch should succeed");
        assert_eq!(service.history().await.len(), 4);

        let calls = calls.lock().expect("mock call lock should be available");
        assert_eq!(calls[0].0, "qwen2.5:3b");
        assert_eq!(calls[0].1[0].content, "personality prompt");
        assert_eq!(calls[1].0, "llama3.2");
        assert_eq!(calls[1].1[0].content, "personality prompt");
        assert_eq!(calls[1].1[1].content, "remember context");
    }

    #[tokio::test]
    async fn missing_model_is_rejected_without_changing_active_model() {
        let service =
            ConversationService::with_provider(test_config(), MockProvider::responding(&[]));
        let error = service
            .set_active_model("not-installed")
            .await
            .expect_err("unknown model should be rejected");
        assert_eq!(error.code, ConversationErrorCode::ModelUnavailable);
        assert_eq!(service.config().await.model, "qwen2.5:3b");
    }
}
