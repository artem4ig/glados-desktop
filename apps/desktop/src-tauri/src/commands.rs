use glados_ai::{
    ChatMessage, ChatProvider, ConversationError, ConversationErrorCode, ConversationService,
    OllamaModel,
};
use glados_audio::{AudioError, AudioErrorCode, AudioStatus};
use glados_core::{CompanionState, CompanionStatus, CoreEngine, PersonalityProfile};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use tokio::sync::watch;

use crate::state::{ActiveGeneration, DesktopState};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OllamaModelStatus {
    pub endpoint: String,
    pub active_model: String,
    pub models: Vec<OllamaModel>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct StreamChunkEvent {
    request_id: String,
    content: String,
}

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
    app: AppHandle,
    state: State<'_, DesktopState>,
    message: String,
    request_id: String,
) -> Result<ChatMessage, ConversationError> {
    let _request_guard = state.chat_request_gate.lock().await;
    let companion = state
        .core
        .status()
        .map_err(|error| companion_state_error(error.to_string()))?;
    if companion.state != CompanionState::Idle {
        return Err(companion_state_error(
            "Завершіть поточну аудіооперацію перед надсиланням повідомлення.".to_owned(),
        ));
    }
    let personality = state
        .core
        .status()
        .map_err(|error| companion_state_error(error.to_string()))?
        .active_personality;
    let (cancel_sender, cancel_receiver) = watch::channel(false);
    *state.active_generation.lock().await = Some(ActiveGeneration {
        request_id: request_id.clone(),
        cancel: cancel_sender,
    });

    let result = process_chat_message(
        &state.core,
        &state.conversation,
        &message,
        &personality.system_prompt,
        cancel_receiver,
        |content| {
            let _ = app.emit(
                "glados://chat-stream-chunk",
                StreamChunkEvent {
                    request_id: request_id.clone(),
                    content: content.to_owned(),
                },
            );
        },
    )
    .await;

    let mut active = state.active_generation.lock().await;
    if active
        .as_ref()
        .is_some_and(|generation| generation.request_id == request_id)
    {
        *active = None;
    }
    drop(active);

    match result {
        Ok(response) => {
            if state.audio.is_auto_tts_enabled().await {
                let speech = state.audio.speak(&response.content);
                // TTS failures are reported through audio status; they do not discard a valid chat reply.
                let _ = state.core.while_speaking(speech).await;
            }
            Ok(response)
        }
        Err(error) => Err(error),
    }
}

#[tauri::command]
pub async fn get_conversation_history(
    state: State<'_, DesktopState>,
) -> Result<Vec<ChatMessage>, String> {
    Ok(state.conversation.history().await)
}

#[tauri::command]
pub async fn clear_conversation(state: State<'_, DesktopState>) -> Result<(), String> {
    let _request_guard = state.chat_request_gate.lock().await;
    state.conversation.clear().await;
    Ok(())
}

#[tauri::command]
pub async fn get_ollama_models(
    state: State<'_, DesktopState>,
) -> Result<OllamaModelStatus, ConversationError> {
    let config = state.conversation.config().await;
    let models = state.conversation.available_models().await?;
    Ok(OllamaModelStatus {
        endpoint: config.endpoint,
        active_model: config.model,
        models,
    })
}

#[tauri::command]
pub async fn set_active_model(
    state: State<'_, DesktopState>,
    model: String,
) -> Result<OllamaModelStatus, ConversationError> {
    let _request_guard = state.chat_request_gate.lock().await;
    let config = state.conversation.set_active_model(&model).await?;
    let models = state.conversation.available_models().await?;
    Ok(OllamaModelStatus {
        endpoint: config.endpoint,
        active_model: config.model,
        models,
    })
}

#[tauri::command]
pub async fn stop_generation(
    state: State<'_, DesktopState>,
    request_id: String,
) -> Result<bool, String> {
    let active = state.active_generation.lock().await;
    if let Some(generation) = active.as_ref().filter(|item| item.request_id == request_id) {
        generation.cancel.send_replace(true);
        Ok(true)
    } else {
        Ok(false)
    }
}

#[tauri::command]
pub async fn get_audio_status(state: State<'_, DesktopState>) -> Result<AudioStatus, String> {
    Ok(state.audio.status().await)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn set_audio_settings(
    state: State<'_, DesktopState>,
    auto_tts: bool,
    volume: f32,
    tts_backend: Option<glados_audio::TtsBackend>,
    speaking_rate: Option<f32>,
    pause_ms: Option<u32>,
    expressiveness: Option<f32>,
    stability: Option<f32>,
    subtle_synth: Option<f32>,
) -> Result<AudioStatus, AudioError> {
    let mut settings = state.audio.status().await.settings;
    settings.auto_tts = auto_tts;
    settings.volume = volume;
    if let Some(backend) = tts_backend {
        settings.tts_backend = backend;
    }
    if let Some(rate) = speaking_rate {
        settings.speaking_rate = rate;
    }
    if let Some(pause) = pause_ms {
        settings.pause_ms = pause;
    }
    if let Some(expr) = expressiveness {
        settings.expressiveness = expr;
    }
    if let Some(stab) = stability {
        settings.stability = stab;
    }
    if let Some(synth) = subtle_synth {
        settings.subtle_synth = synth;
    }
    state.audio.apply_settings(settings).await
}

#[tauri::command]
pub async fn start_voice_recording(
    state: State<'_, DesktopState>,
) -> Result<AudioStatus, AudioError> {
    let _request_guard = state.chat_request_gate.lock().await;
    if state
        .core
        .status()
        .map_err(|error| AudioError::new(AudioErrorCode::MicrophoneUnavailable, error.to_string()))?
        .state
        != CompanionState::Idle
    {
        return Err(AudioError::new(
            AudioErrorCode::RecordingAlreadyActive,
            "Спершу дочекайтеся завершення поточної операції.",
        ));
    }
    let status = state.audio.start_recording().await?;
    if let Err(error) = state.core.set_state(CompanionState::Listening) {
        let _ = state.audio.cancel_recording().await;
        return Err(AudioError::new(
            AudioErrorCode::MicrophoneUnavailable,
            error.to_string(),
        ));
    }
    Ok(status)
}

#[tauri::command]
pub async fn finish_voice_recording(state: State<'_, DesktopState>) -> Result<String, AudioError> {
    let _request_guard = state.chat_request_gate.lock().await;
    let recognition = state.audio.finish_recording();
    let result = state
        .core
        .while_thinking(recognition)
        .await
        .map_err(|error| AudioError::new(AudioErrorCode::RecognitionFailed, error.to_string()))?;
    result
}

#[tauri::command]
pub async fn cancel_voice_input(state: State<'_, DesktopState>) -> Result<AudioStatus, AudioError> {
    let status = state.audio.cancel_recording().await?;
    if matches!(
        state.core.status().map(|status| status.state),
        Ok(CompanionState::Listening | CompanionState::Thinking)
    ) {
        state
            .core
            .set_state(CompanionState::Idle)
            .map_err(|error| {
                AudioError::new(AudioErrorCode::MicrophoneUnavailable, error.to_string())
            })?;
    }
    Ok(status)
}

#[tauri::command]
pub async fn stop_speaking(state: State<'_, DesktopState>) -> Result<AudioStatus, AudioError> {
    state.audio.stop_speaking().await
}

fn companion_state_error(message: String) -> ConversationError {
    ConversationError {
        code: ConversationErrorCode::CompanionStateError,
        message,
    }
}

async fn process_chat_message<P, F>(
    core: &CoreEngine,
    conversation: &ConversationService<P>,
    message: &str,
    system_prompt: &str,
    cancellation: watch::Receiver<bool>,
    on_chunk: F,
) -> Result<ChatMessage, ConversationError>
where
    P: ChatProvider,
    F: FnMut(&str),
{
    let operation = conversation.stream_message(system_prompt, message, cancellation, on_chunk);

    core.while_thinking(operation)
        .await
        .map_err(|error| companion_state_error(error.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use glados_ai::{
        ModelListFuture, OllamaConfig, OllamaModel, ProviderError, ProviderErrorKind,
        ProviderFuture,
    };
    use std::sync::{Arc, Mutex as StdMutex};

    struct MockProvider {
        calls: Arc<StdMutex<Vec<Vec<ChatMessage>>>>,
        result: Result<String, ProviderError>,
        wait_for_cancel: bool,
    }

    impl ChatProvider for MockProvider {
        fn stream<'a>(
            &'a self,
            _endpoint: &'a str,
            _model: &'a str,
            messages: &'a [ChatMessage],
            chunks: tokio::sync::mpsc::Sender<String>,
            mut cancellation: watch::Receiver<bool>,
        ) -> ProviderFuture<'a> {
            let messages = messages.to_vec();
            let result = self.result.clone();
            let wait_for_cancel = self.wait_for_cancel;
            Box::pin(async move {
                self.calls
                    .lock()
                    .expect("mock call lock should be available")
                    .push(messages);
                if *cancellation.borrow() {
                    return Err(ProviderError {
                        kind: ProviderErrorKind::Cancelled,
                        message: "cancelled".to_owned(),
                    });
                }
                if result.is_ok() {
                    chunks
                        .send(result.as_ref().expect("result is ok").clone())
                        .await
                        .map_err(|_| ProviderError {
                            kind: ProviderErrorKind::Cancelled,
                            message: "consumer closed".to_owned(),
                        })?;
                    if wait_for_cancel {
                        loop {
                            if cancellation.changed().await.is_err() || *cancellation.borrow() {
                                return Err(ProviderError {
                                    kind: ProviderErrorKind::Cancelled,
                                    message: "cancelled".to_owned(),
                                });
                            }
                        }
                    }
                    Ok(())
                } else {
                    result.map(|_| ())
                }
            })
        }

        fn list_models<'a>(&'a self, _endpoint: &'a str) -> ModelListFuture<'a> {
            Box::pin(async {
                Ok(vec![OllamaModel {
                    name: "mock-model".to_owned(),
                    size: 1,
                    digest: "mock".to_owned(),
                    modified_at: String::new(),
                    details: None,
                }])
            })
        }
    }

    fn mock_service(result: Result<String, ProviderError>) -> ConversationService<MockProvider> {
        ConversationService::with_provider(
            OllamaConfig {
                endpoint: "http://localhost:11434".to_owned(),
                model: "mock-model".to_owned(),
            },
            MockProvider {
                calls: Arc::new(StdMutex::new(Vec::new())),
                result,
                wait_for_cancel: false,
            },
        )
    }

    async fn test_process<P: ChatProvider>(
        core: &CoreEngine,
        conversation: &ConversationService<P>,
        message: &str,
        prompt: &str,
    ) -> Result<ChatMessage, ConversationError> {
        let (_cancel_tx, cancel_rx) = watch::channel(false);
        process_chat_message(core, conversation, message, prompt, cancel_rx, |_| {}).await
    }

    #[tokio::test]
    async fn successful_request_restores_idle_and_returns_assistant_message() {
        let core = CoreEngine::default();
        let conversation = mock_service(Ok("Mock answer".to_owned()));
        let response = test_process(&core, &conversation, "Hello GLaDOS", "GLaDOS prompt")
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
        let error = test_process(&core, &conversation, "Hello GLaDOS", "GLaDOS prompt")
            .await
            .expect_err("mock provider should fail");

        assert_eq!(error.code, ConversationErrorCode::EndpointUnavailable);
        assert_eq!(
            core.status().expect("status should be available").state,
            CompanionState::Idle
        );
    }

    #[tokio::test]
    async fn active_glados_personality_persists_across_turns_and_reset() {
        let core = CoreEngine::default();
        let initial_personality = core
            .status()
            .expect("status should be available")
            .active_personality;
        assert_eq!(initial_personality.id, "glados");
        assert_eq!(initial_personality.name, "GLaDOS");

        let recorded_calls = Arc::new(StdMutex::new(Vec::new()));
        let conversation = ConversationService::with_provider(
            OllamaConfig {
                endpoint: "http://localhost:11434".to_owned(),
                model: "mock-model".to_owned(),
            },
            MockProvider {
                calls: Arc::clone(&recorded_calls),
                result: Ok("Noted.".to_owned()),
                wait_for_cancel: false,
            },
        );

        test_process(
            &core,
            &conversation,
            "Перше повідомлення",
            &initial_personality.system_prompt,
        )
        .await
        .expect("first request should succeed");
        test_process(
            &core,
            &conversation,
            "Друге повідомлення",
            &initial_personality.system_prompt,
        )
        .await
        .expect("second request should succeed");
        assert_eq!(conversation.history().await.len(), 4);

        conversation.clear().await;
        assert!(conversation.history().await.is_empty());
        assert_eq!(
            core.status()
                .expect("status should be available")
                .active_personality,
            initial_personality
        );

        test_process(
            &core,
            &conversation,
            "Після очищення",
            &initial_personality.system_prompt,
        )
        .await
        .expect("post-clear request should succeed");

        let calls = recorded_calls
            .lock()
            .expect("mock call lock should be available");
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[0].len(), 2);
        assert_eq!(calls[0][0].role, "system");
        assert_eq!(calls[0][0].content, initial_personality.system_prompt);
        assert_eq!(calls[1].len(), 4);
        assert_eq!(calls[1][0].role, "system");
        assert_eq!(calls[1][0].content, initial_personality.system_prompt);
        assert_eq!(calls[2].len(), 2);
        assert_eq!(calls[2][0].role, "system");
        assert_eq!(calls[2][0].content, initial_personality.system_prompt);
    }

    #[tokio::test]
    async fn cancelled_generation_restores_idle_and_does_not_commit_partial_turn() {
        let core = Arc::new(CoreEngine::default());
        let mut provider = MockProvider {
            calls: Arc::new(StdMutex::new(Vec::new())),
            result: Ok("partial".to_owned()),
            wait_for_cancel: true,
        };
        provider.wait_for_cancel = true;
        let conversation = Arc::new(ConversationService::with_provider(
            OllamaConfig {
                endpoint: "http://localhost:11434".to_owned(),
                model: "mock-model".to_owned(),
            },
            provider,
        ));
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let task_core = Arc::clone(&core);
        let task_conversation = Arc::clone(&conversation);
        let task = tokio::spawn(async move {
            process_chat_message(
                &task_core,
                &task_conversation,
                "question",
                "prompt",
                cancel_rx,
                |_| {},
            )
            .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        cancel_tx.send(true).expect("cancel channel should be open");
        let result = task.await.expect("request task should finish");

        assert_eq!(
            result.expect_err("request is cancelled").code,
            ConversationErrorCode::Cancelled
        );
        assert_eq!(
            core.status().expect("status available").state,
            CompanionState::Idle
        );
        assert!(conversation.history().await.is_empty());
    }

    #[tokio::test]
    async fn recognized_voice_transcript_is_committed_once_by_existing_conversation_engine() {
        let core = CoreEngine::default();
        let conversation = mock_service(Ok("Voice response".to_owned()));

        let reply = test_process(
            &core,
            &conversation,
            "Recognized voice transcript",
            "GLaDOS system prompt",
        )
        .await
        .expect("existing conversation service handles transcript");
        let history = conversation.history().await;

        assert_eq!(reply.content, "Voice response");
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].role, "user");
        assert_eq!(history[0].content, "Recognized voice transcript");
        assert_eq!(history[1].role, "assistant");
    }
}
