//! Local push-to-talk, speech recognition, and speech synthesis abstractions.

mod engine;
mod error;
mod local_engines;
mod microphone;
mod providers;

pub use engine::{AudioEngine, AudioSettings, AudioState, AudioStatus, TtsBackend};
pub use error::{AudioError, AudioErrorCode};
pub use local_engines::{HybridTts, KokoroCli, PiperCli, RodioOutput, TeraTtsCli, WhisperCppCli};
pub use microphone::Microphone;
pub use providers::{AudioOutput, MicrophoneCapture, SpeechRecognizer, TextToSpeech};

pub fn default_engine() -> AudioEngine {
    AudioEngine::new(
        std::sync::Arc::new(Microphone::default()),
        std::sync::Arc::new(WhisperCppCli::from_environment()),
        std::sync::Arc::new(HybridTts::from_environment()),
        std::sync::Arc::new(RodioOutput),
    )
}
