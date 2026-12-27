use glados_ai::{
    ChatMessage, ChatProvider, ConversationError, ConversationErrorCode, ConversationService,
    ProviderFuture,
};
use glados_core::{CompanionState, CompanionStatus, CoreEngine, PersonalityProfile};
use tauri::State;
use tokio::sync::Mutex;

use crate::state::DesktopState;

#[tauri::command]
pub fn get_companion_status(state: State<'_, DesktopState>) -> Result<CompanionStatus, String> {
    state.core.status().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_companion_state(
    engine: State<'_, DesktopState>,
    state: CompanionState,
) -> Result<CompanionStatus, String> {
    engine
        .core
        .set_state(state)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_personality(
    state: State<'_, DesktopState>,
    personality: PersonalityProfile,
) -> Result<CompanionStatus, String> {
    state
        .core
        .set_personality(personality)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn send_message(
    state: State<'_, DesktopState>,
    message: String,
) -> Result<ChatMessage, ConversationError> {
    process_chat_message(
        &state.core,
        &state.conversation,
        &state.chat_request_gate,
        &message,
    )
    .await
}

#[tauri::command]
pub async fn get_conversation_history(state: State<'_, DesktopState>) -> Vec<ChatMessage> {
    state.conversation.history().await
}

#[tauri::command]
pub async fn clear_conversation(state: State<'_, DesktopState>) {
    state.conversation.clear().await;
}

fn companion_state_error(message: String) -> ConversationError {
    ConversationError {
        code: ConversationErrorCode::CompanionStateError,
        message,
    }
}

async fn process_chat_message<P: ChatProvider>(
    core: &CoreEngine,
    conversation: &ConversationService<P>,
    request_gate: &Mutex<()>,
    message: &str,
) -> Result<ChatMessage, ConversationError> {
    let _request_guard = request_gate.lock().await;
    let status = core
        .status()
        .map_err(|error| companion_state_error(error.to_string()))?;
    let operation = conversation.send_message(&status.active_personality.system_prompt, message);

    core.while_thinking(operation)
        .await
        .map_err(|error| companion_state_error(error.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use glados_ai::{OllamaConfig, ProviderError, ProviderErrorKind};

    struct MockProvider {
        result: Result<String, ProviderError>,
    }

    impl ChatProvider for MockProvider {
        fn complete<'a>(
            &'a self,
            _endpoint: &'a str,
            _model: &'a str,
            _messages: &'a [ChatMessage],
        ) -> ProviderFuture<'a> {
            let result = self.result.clone();
            Box::pin(async move { result })
        }
    }

    fn mock_service(result: Result<String, ProviderError>) -> ConversationService<MockProvider> {
        ConversationService::with_provider(
            OllamaConfig {
                endpoint: "http://localhost:11434".to_owned(),
                model: "mock-model".to_owned(),
            },
            MockProvider { result },
        )
    }

    #[tokio::test]
    async fn successful_request_restores_idle_and_returns_assistant_message() {
        let core = CoreEngine::default();
        let conversation = mock_service(Ok("Mock answer".to_owned()));
        let request_gate = Mutex::new(());

        let response = process_chat_message(&core, &conversation, &request_gate, "Hello GLaDOS")
            .await
            .expect("mock request should succeed");

        assert_eq!(response.role, "assistant");
        assert_eq!(response.content, "Mock answer");
        assert_eq!(
            core.status().expect("status should be available").state,
            CompanionState::Idle
        );
    }

    #[tokio::test]
    async fn failed_request_restores_idle_and_returns_structured_error() {
        let core = CoreEngine::default();
        let conversation = mock_service(Err(ProviderError {
            kind: ProviderErrorKind::EndpointUnavailable,
            message: "connection refused".to_owned(),
        }));
        let request_gate = Mutex::new(());

        let error = process_chat_message(&core, &conversation, &request_gate, "Hello GLaDOS")
            .await
            .expect_err("mock provider should fail");

        assert_eq!(error.code, ConversationErrorCode::EndpointUnavailable);
        assert_eq!(
            core.status().expect("status should be available").state,
            CompanionState::Idle
        );
    }
}
