use glados_ai::{ConversationService, OllamaConfig, OllamaProvider};
use glados_audio::AudioEngine;
use glados_core::CoreEngine;
use tokio::sync::{watch, Mutex};

pub struct ActiveGeneration {
    pub request_id: String,
    pub cancel: watch::Sender<bool>,
}

pub struct DesktopState {
    pub core: CoreEngine,
    pub conversation: ConversationService<OllamaProvider>,
    pub audio: AudioEngine,
    /// Serializes the state lifecycle across concurrent Tauri chat invocations.
    pub chat_request_gate: Mutex<()>,
    pub active_generation: Mutex<Option<ActiveGeneration>>,
}

impl Default for DesktopState {
    fn default() -> Self {
        Self {
            core: CoreEngine::default(),
            conversation: ConversationService::new(OllamaConfig::from_environment()),
            audio: glados_audio::default_engine(),
            chat_request_gate: Mutex::new(()),
            active_generation: Mutex::new(None),
        }
    }
}
