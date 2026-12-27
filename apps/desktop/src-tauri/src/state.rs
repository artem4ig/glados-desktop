use glados_ai::{ConversationService, OllamaConfig, OllamaProvider};
use glados_core::CoreEngine;
use tokio::sync::Mutex;

pub struct DesktopState {
    pub core: CoreEngine,
    pub conversation: ConversationService<OllamaProvider>,
    /// Serializes the state lifecycle across concurrent Tauri chat invocations.
    pub chat_request_gate: Mutex<()>,
}

impl Default for DesktopState {
    fn default() -> Self {
        Self {
            core: CoreEngine::default(),
            conversation: ConversationService::new(OllamaConfig::from_environment()),
            chat_request_gate: Mutex::new(()),
        }
    }
}
