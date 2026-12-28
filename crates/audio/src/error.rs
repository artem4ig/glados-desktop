use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioErrorCode {
    EngineNotConfigured,
    ModelUnavailable,
    MicrophoneUnavailable,
    RecordingNotActive,
    RecordingAlreadyActive,
    InvalidAudioSettings,
    RecognitionFailed,
    SynthesisFailed,
    PlaybackFailed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Error)]
#[serde(rename_all = "camelCase")]
#[error("{message}")]
pub struct AudioError {
    pub code: AudioErrorCode,
    pub message: String,
}

impl AudioError {
    pub fn new(code: AudioErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}
