use std::{future::Future, pin::Pin};

use tokio::sync::Mutex;

use crate::{
    error::{ConversationError, ConversationErrorCode, ProviderError, ProviderErrorKind},
    ChatMessage,
};

pub const DEFAULT_OLLAMA_ENDPOINT: &str = "http://localhost:11434";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OllamaConfig {
    pub endpoint: String,
    /// Empty until the user configures a model; the app never assumes one is installed.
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

pub type ProviderFuture<'a> =
    Pin<Box<dyn Future<Output = Result<String, ProviderError>> + Send + 'a>>;

/// Provider boundary used by the conversation service and its test doubles.
pub trait ChatProvider: Send + Sync {
    fn complete<'a>(
        &'a self,
        endpoint: &'a str,
        model: &'a str,
        messages: &'a [ChatMessage],
    ) -> ProviderFuture<'a>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct OllamaProvider;

impl ChatProvider for OllamaProvider {
    fn complete<'a>(
        &'a self,
        endpoint: &'a str,
        model: &'a str,
        messages: &'a [ChatMessage],
    ) -> ProviderFuture<'a> {
        Box::pin(crate::chat(endpoint, model, messages))
    }
}

/// In-memory transcript for one application session.
/// The async mutex serializes sends and clears without blocking a runtime thread.
pub struct ConversationService<P: ChatProvider> {
    config: OllamaConfig,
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
            config,
            provider,
            history: Mutex::new(Vec::new()),
        }
    }

    pub fn config(&self) -> &OllamaConfig {
        &self.config
    }

    pub async fn send_message(
        &self,
        system_prompt: &str,
        user_message: &str,
    ) -> Result<ChatMessage, ConversationError> {
        let content = user_message.trim();
        if content.is_empty() {
            return Err(ConversationError::new(
                ConversationErrorCode::EmptyMessage,
                "Введіть повідомлення перед надсиланням.",
            ));
        }
        if self.config.model.trim().is_empty() {
            return Err(ConversationError::new(
                ConversationErrorCode::ModelNotConfigured,
                "Модель Ollama не налаштована. Встановіть GLADOS_OLLAMA_MODEL після завантаження моделі.",
            ));
        }

        // Keep the transcript consistent while one request is in flight. This is an async
        // mutex, so waiting does not block a Tauri runtime worker thread.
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

        let response = self
            .provider
            .complete(
                &self.config.endpoint,
                self.config.model.trim(),
                &request_messages,
            )
            .await
            .map_err(map_provider_error)?;
        if response.trim().is_empty() {
            return Err(ConversationError::new(
                ConversationErrorCode::ProviderError,
                "Ollama повернула порожню відповідь. Спробуйте ще раз.",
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
                "Модель Ollama не знайдена або не встановлена. Завантажте вибрану модель і перевірте GLADOS_OLLAMA_MODEL. Деталі: {}",
                error.message
            ),
        ),
        ProviderErrorKind::RequestFailed => (
            ConversationErrorCode::ProviderError,
            format!("Помилка запиту до Ollama: {}", error.message),
        ),
    };
    ConversationError::new(code, message)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex as StdMutex;

    use super::*;

    struct MockProvider {
        calls: StdMutex<Vec<Vec<ChatMessage>>>,
        result: Result<String, ProviderError>,
    }

    impl MockProvider {
        fn responding_with(response: &str) -> Self {
            Self {
                calls: StdMutex::new(Vec::new()),
                result: Ok(response.to_owned()),
            }
        }

        fn failing_with(error: ProviderError) -> Self {
            Self {
                calls: StdMutex::new(Vec::new()),
                result: Err(error),
            }
        }
    }

    impl ChatProvider for MockProvider {
        fn complete<'a>(
            &'a self,
            _endpoint: &'a str,
            _model: &'a str,
            messages: &'a [ChatMessage],
        ) -> ProviderFuture<'a> {
            let messages = messages.to_vec();
            Box::pin(async move {
                self.calls
                    .lock()
                    .expect("mock call lock should be available")
                    .push(messages);
                self.result.clone()
            })
        }
    }

    fn test_config() -> OllamaConfig {
        OllamaConfig {
            endpoint: "http://localhost:11434".to_owned(),
            model: "test-model".to_owned(),
        }
    }

    #[tokio::test]
    async fn appends_user_and_assistant_messages_to_history() {
        let service = ConversationService::with_provider(
            test_config(),
            MockProvider::responding_with("Hello from the mock."),
        );

        let response = service
            .send_message("Be helpful.", "Hello")
            .await
            .expect("mock request should succeed");
        let history = service.history().await;

        assert_eq!(response.role, "assistant");
        assert_eq!(response.content, "Hello from the mock.");
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].role, "user");
        assert_eq!(history[0].content, "Hello");
        assert_eq!(history[1], response);
    }

    #[tokio::test]
    async fn sends_system_prompt_and_history_in_conversation_order() {
        let service = ConversationService::with_provider(
            test_config(),
            MockProvider::responding_with("reply"),
        );

        service
            .send_message("GLaDOS prompt", "first")
            .await
            .expect("first request should succeed");
        service
            .send_message("GLaDOS prompt", "second")
            .await
            .expect("second request should succeed");

        let provider_calls = service
            .provider
            .calls
            .lock()
            .expect("mock call lock should be available");
        let second_call = &provider_calls[1];
        assert_eq!(second_call.len(), 4);
        assert_eq!(second_call[0].role, "system");
        assert_eq!(second_call[0].content, "GLaDOS prompt");
        assert_eq!(second_call[1].content, "first");
        assert_eq!(second_call[2].role, "assistant");
        assert_eq!(second_call[3].content, "second");
    }

    #[tokio::test]
    async fn clear_removes_history_from_later_requests() {
        let service = ConversationService::with_provider(
            test_config(),
            MockProvider::responding_with("reply"),
        );
        service
            .send_message("prompt", "before clear")
            .await
            .expect("first request should succeed");

        service.clear().await;
        assert!(service.history().await.is_empty());
        service
            .send_message("prompt", "after clear")
            .await
            .expect("request after clear should succeed");

        let provider_calls = service
            .provider
            .calls
            .lock()
            .expect("mock call lock should be available");
        let after_clear = &provider_calls[1];
        assert_eq!(after_clear.len(), 2);
        assert_eq!(after_clear[0].role, "system");
        assert_eq!(after_clear[1].content, "after clear");
    }

    #[tokio::test]
    async fn provider_failure_does_not_append_a_partial_turn() {
        let service = ConversationService::with_provider(
            test_config(),
            MockProvider::failing_with(ProviderError::new(
                ProviderErrorKind::EndpointUnavailable,
                "connection refused",
            )),
        );

        let error = service
            .send_message("prompt", "hello")
            .await
            .expect_err("mock provider should fail");

        assert_eq!(error.code, ConversationErrorCode::EndpointUnavailable);
        assert!(service.history().await.is_empty());
    }

    #[tokio::test]
    async fn requires_an_explicit_model_configuration() {
        let service = ConversationService::with_provider(
            OllamaConfig::default(),
            MockProvider::responding_with("should not be used"),
        );

        let error = service
            .send_message("prompt", "hello")
            .await
            .expect_err("model should be required");

        assert_eq!(error.code, ConversationErrorCode::ModelNotConfigured);
        assert!(service
            .provider
            .calls
            .lock()
            .expect("mock call lock should be available")
            .is_empty());
    }
}
