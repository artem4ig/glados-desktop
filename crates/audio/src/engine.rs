use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::{watch, Mutex};

use crate::{
    providers::{AudioOutput, MicrophoneCapture, SpeechRecognizer, TextToSpeech},
    AudioError, AudioErrorCode,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioState {
    Idle,
    Listening,
    Processing,
    Speaking,
    Error,
}

#[cfg(test)]
mod tests {
    use std::{
        path::{Path, PathBuf},
        sync::Mutex as StdMutex,
        time::Duration,
    };

    use super::*;
    use crate::providers::AudioFuture;

    struct MockMicrophone {
        start_error: Option<AudioError>,
        starts: StdMutex<usize>,
    }

    impl MicrophoneCapture for MockMicrophone {
        fn start(&self) -> Result<(), AudioError> {
            *self.starts.lock().expect("mock mic lock") += 1;
            self.start_error.clone().map_or(Ok(()), Err)
        }

        fn finish(&self) -> Result<std::path::PathBuf, AudioError> {
            Ok(PathBuf::from("mock-recording.wav"))
        }

        fn cancel(&self) -> Result<(), AudioError> {
            Ok(())
        }
    }

    struct MockRecognizer {
        available: bool,
        transcript: Result<String, AudioError>,
        wait_for_cancel: bool,
    }

    impl SpeechRecognizer for MockRecognizer {
        fn is_available(&self) -> bool {
            self.available
        }

        fn availability_message(&self) -> String {
            "mock STT unavailable".to_owned()
        }

        fn transcribe<'a>(
            &'a self,
            _wav_path: &'a Path,
            mut cancel: watch::Receiver<bool>,
        ) -> AudioFuture<'a, String> {
            Box::pin(async move {
                if self.wait_for_cancel {
                    loop {
                        if cancel.changed().await.is_err() || *cancel.borrow() {
                            return Err(AudioError::new(AudioErrorCode::Cancelled, "cancelled"));
                        }
                    }
                }
                self.transcript.clone()
            })
        }
    }

    struct MockTts {
        available: bool,
        result: Result<PathBuf, AudioError>,
    }

    impl TextToSpeech for MockTts {
        fn is_available(&self) -> bool {
            self.available
        }

        fn availability_message(&self) -> String {
            "mock TTS unavailable".to_owned()
        }

        fn synthesize<'a>(
            &'a self,
            _text: &'a str,
            _cancel: watch::Receiver<bool>,
        ) -> AudioFuture<'a, PathBuf> {
            Box::pin(async move { self.result.clone() })
        }
    }

    struct MockOutput {
        wait_for_cancel: bool,
        volume_seen: Arc<StdMutex<Option<f32>>>,
    }

    impl AudioOutput for MockOutput {
        fn play<'a>(
            &'a self,
            _wav_path: &'a Path,
            settings: AudioSettings,
            mut cancel: watch::Receiver<bool>,
        ) -> AudioFuture<'a, ()> {
            *self.volume_seen.lock().expect("output lock") = Some(settings.volume);
            Box::pin(async move {
                if self.wait_for_cancel {
                    loop {
                        if cancel.changed().await.is_err() || *cancel.borrow() {
                            return Err(AudioError::new(AudioErrorCode::Cancelled, "cancelled"));
                        }
                    }
                }
                Ok(())
            })
        }
    }

    fn engine(
        microphone: MockMicrophone,
        recognizer: MockRecognizer,
        tts: MockTts,
        output: MockOutput,
    ) -> AudioEngine {
        AudioEngine::new(
            Arc::new(microphone),
            Arc::new(recognizer),
            Arc::new(tts),
            Arc::new(output),
        )
    }

    fn mock_mic() -> MockMicrophone {
        MockMicrophone {
            start_error: None,
            starts: StdMutex::new(0),
        }
    }

    fn mock_recognizer() -> MockRecognizer {
        MockRecognizer {
            available: true,
            transcript: Ok("Тестова фраза".to_owned()),
            wait_for_cancel: false,
        }
    }

    fn mock_tts() -> MockTts {
        MockTts {
            available: true,
            result: Ok(PathBuf::from("mock-speech.wav")),
        }
    }

    fn mock_output(wait_for_cancel: bool) -> MockOutput {
        MockOutput {
            wait_for_cancel,
            volume_seen: Arc::new(StdMutex::new(None)),
        }
    }

    #[tokio::test]
    async fn push_to_talk_moves_listening_processing_idle_and_returns_transcript_once() {
        let engine = engine(
            mock_mic(),
            mock_recognizer(),
            mock_tts(),
            mock_output(false),
        );

        assert_eq!(
            engine.start_recording().await.unwrap().state,
            AudioState::Listening
        );
        let transcript = engine.finish_recording().await.expect("STT mock succeeds");

        assert_eq!(transcript, "Тестова фраза");
        assert_eq!(engine.status().await.state, AudioState::Idle);
    }

    #[tokio::test]
    async fn microphone_errors_are_typed_and_visible_in_status() {
        let mut microphone = mock_mic();
        microphone.start_error = Some(AudioError::new(
            AudioErrorCode::MicrophoneUnavailable,
            "permission denied",
        ));
        let engine = engine(
            microphone,
            mock_recognizer(),
            mock_tts(),
            mock_output(false),
        );

        let error = engine
            .start_recording()
            .await
            .expect_err("mock microphone should fail");

        assert_eq!(error.code, AudioErrorCode::MicrophoneUnavailable);
        assert_eq!(engine.status().await.state, AudioState::Error);
        assert_eq!(engine.status().await.last_error, Some(error));
    }

    #[tokio::test]
    async fn cancelling_stt_restores_idle_without_transcript() {
        let recognizer = MockRecognizer {
            wait_for_cancel: true,
            ..mock_recognizer()
        };
        let engine = Arc::new(engine(
            mock_mic(),
            recognizer,
            mock_tts(),
            mock_output(false),
        ));
        engine.start_recording().await.expect("mock mic starts");
        let task_engine = Arc::clone(&engine);
        let task = tokio::spawn(async move { task_engine.finish_recording().await });
        tokio::time::sleep(Duration::from_millis(10)).await;
        engine
            .cancel_recording()
            .await
            .expect("STT cancellation sent");

        assert_eq!(
            task.await
                .unwrap()
                .expect_err("recognition was cancelled")
                .code,
            AudioErrorCode::Cancelled
        );
        assert_eq!(engine.status().await.state, AudioState::Idle);
    }

    #[tokio::test]
    async fn missing_tts_model_reports_error_and_clears_after_next_operation() {
        let engine = engine(
            mock_mic(),
            mock_recognizer(),
            MockTts {
                available: false,
                result: Err(AudioError::new(
                    AudioErrorCode::ModelUnavailable,
                    "voice absent",
                )),
            },
            mock_output(false),
        );

        let error = engine
            .speak("Hello")
            .await
            .expect_err("TTS is not configured");
        assert_eq!(error.code, AudioErrorCode::ModelUnavailable);
        assert_eq!(engine.status().await.state, AudioState::Error);
        assert!(engine.start_recording().await.is_ok());
    }

    #[tokio::test]
    async fn tts_provider_failures_are_reported() {
        let engine = engine(
            mock_mic(),
            mock_recognizer(),
            MockTts {
                available: true,
                result: Err(AudioError::new(
                    AudioErrorCode::SynthesisFailed,
                    "piper failed",
                )),
            },
            mock_output(false),
        );

        let error = engine
            .speak("Hello")
            .await
            .expect_err("mock Piper should fail");
        assert_eq!(error.code, AudioErrorCode::SynthesisFailed);
        assert_eq!(engine.status().await.state, AudioState::Error);
    }

    #[tokio::test]
    async fn stop_speaking_cancels_the_output_and_restores_idle() {
        let output = mock_output(true);
        let volume_seen = Arc::clone(&output.volume_seen);
        let engine = Arc::new(engine(mock_mic(), mock_recognizer(), mock_tts(), output));
        engine.set_settings(true, 0.35).await.unwrap();
        let task_engine = Arc::clone(&engine);
        let task = tokio::spawn(async move { task_engine.speak("Hello").await });
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(engine.status().await.state, AudioState::Speaking);
        tokio::time::timeout(Duration::from_secs(2), engine.stop_speaking())
            .await
            .expect("stop_speaking should return promptly")
            .expect("stop request is sent");
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), task)
                .await
                .expect("playback should observe cancellation")
                .unwrap()
                .unwrap_err()
                .code,
            AudioErrorCode::Cancelled
        );
        assert_eq!(engine.status().await.state, AudioState::Idle);
        assert_eq!(*volume_seen.lock().unwrap(), Some(0.35));
    }

    #[tokio::test]
    async fn volume_is_clamped_by_validation_and_auto_tts_is_configurable() {
        let engine = engine(
            mock_mic(),
            mock_recognizer(),
            mock_tts(),
            mock_output(false),
        );
        assert!(engine.set_settings(true, 1.1).await.is_err());
        let status = engine.set_settings(true, 0.6).await.unwrap();
        assert!(status.settings.auto_tts);
        assert_eq!(status.settings.volume, 0.6);
    }

    #[tokio::test]
    async fn voice_character_parameters_are_validated_and_preserved() {
        let engine = engine(
            mock_mic(),
            mock_recognizer(),
            mock_tts(),
            mock_output(false),
        );
        let mut settings = AudioSettings {
            auto_tts: true,
            volume: 0.75,
            tts_backend: TtsBackend::Kokoro,
            speaking_rate: 0.82,
            pause_ms: 620,
            expressiveness: 0.65,
            stability: 0.7,
            subtle_synth: 0.2,
        };
        let status = engine
            .apply_settings(settings)
            .await
            .expect("valid voice settings accepted");
        assert_eq!(status.settings, settings);

        // set_settings preserves existing voice character settings when updating auto_tts/volume.
        let status2 = engine
            .set_settings(false, 0.5)
            .await
            .expect("volume update accepted");
        assert_eq!(status2.settings.tts_backend, TtsBackend::Kokoro);
        assert_eq!(status2.settings.speaking_rate, 0.82);
        assert_eq!(status2.settings.pause_ms, 620);

        settings.speaking_rate = 2.0;
        assert!(engine.apply_settings(settings).await.is_err());
        settings.speaking_rate = 0.86;
        settings.pause_ms = 5000;
        assert!(engine.apply_settings(settings).await.is_err());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TtsBackend {
    #[default]
    Auto,
    Kokoro,
    TeraTts,
    Piper,
}

fn default_speaking_rate() -> f32 {
    0.86
}

fn default_pause_ms() -> u32 {
    480
}

fn default_expressiveness() -> f32 {
    0.55
}

fn default_stability() -> f32 {
    0.75
}

fn default_subtle_synth() -> f32 {
    0.18
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioSettings {
    pub auto_tts: bool,
    pub volume: f32,
    #[serde(default)]
    pub tts_backend: TtsBackend,
    #[serde(default = "default_speaking_rate")]
    pub speaking_rate: f32,
    #[serde(default = "default_pause_ms")]
    pub pause_ms: u32,
    #[serde(default = "default_expressiveness")]
    pub expressiveness: f32,
    #[serde(default = "default_stability")]
    pub stability: f32,
    #[serde(default = "default_subtle_synth")]
    pub subtle_synth: f32,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            auto_tts: false,
            volume: 0.8,
            tts_backend: TtsBackend::Auto,
            speaking_rate: default_speaking_rate(),
            pause_ms: default_pause_ms(),
            expressiveness: default_expressiveness(),
            stability: default_stability(),
            subtle_synth: default_subtle_synth(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioStatus {
    pub state: AudioState,
    pub settings: AudioSettings,
    pub stt_available: bool,
    pub tts_available: bool,
    pub kokoro_available: bool,
    pub teratts_available: bool,
    pub piper_available: bool,
    pub active_tts_backend: String,
    pub stt_message: String,
    pub tts_message: String,
    pub teratts_message: String,
    pub last_error: Option<AudioError>,
}

pub struct AudioEngine {
    microphone: Arc<dyn MicrophoneCapture>,
    recognizer: Arc<dyn SpeechRecognizer>,
    synthesizer: Arc<dyn TextToSpeech>,
    output: Arc<dyn AudioOutput>,
    settings: Mutex<AudioSettings>,
    state: Mutex<AudioState>,
    last_error: Mutex<Option<AudioError>>,
    active_operation: Mutex<Option<watch::Sender<bool>>>,
}

impl AudioEngine {
    pub fn new(
        microphone: Arc<dyn MicrophoneCapture>,
        recognizer: Arc<dyn SpeechRecognizer>,
        synthesizer: Arc<dyn TextToSpeech>,
        output: Arc<dyn AudioOutput>,
    ) -> Self {
        Self {
            microphone,
            recognizer,
            synthesizer,
            output,
            settings: Mutex::new(AudioSettings::default()),
            state: Mutex::new(AudioState::Idle),
            last_error: Mutex::new(None),
            active_operation: Mutex::new(None),
        }
    }

    pub async fn status(&self) -> AudioStatus {
        let settings = *self.settings.lock().await;
        AudioStatus {
            state: *self.state.lock().await,
            settings,
            stt_available: self.recognizer.is_available(),
            tts_available: self.synthesizer.is_available(),
            kokoro_available: self.synthesizer.kokoro_available(),
            teratts_available: self.synthesizer.teratts_available(),
            piper_available: self.synthesizer.piper_available(),
            active_tts_backend: self.synthesizer.active_backend_label(settings),
            stt_message: self.recognizer.availability_message(),
            tts_message: self.synthesizer.availability_message(),
            teratts_message: self.synthesizer.teratts_availability_message(),
            last_error: self.last_error.lock().await.clone(),
        }
    }

    pub async fn set_settings(
        &self,
        auto_tts: bool,
        volume: f32,
    ) -> Result<AudioStatus, AudioError> {
        let mut settings = *self.settings.lock().await;
        settings.auto_tts = auto_tts;
        settings.volume = volume;
        self.apply_settings(settings).await
    }

    pub async fn apply_settings(&self, settings: AudioSettings) -> Result<AudioStatus, AudioError> {
        if !settings.volume.is_finite() || !(0.0..=1.0).contains(&settings.volume) {
            return Err(AudioError::new(
                AudioErrorCode::InvalidAudioSettings,
                "Гучність має бути числом від 0 до 1.",
            ));
        }
        if !settings.speaking_rate.is_finite() || !(0.65..=1.25).contains(&settings.speaking_rate) {
            return Err(AudioError::new(
                AudioErrorCode::InvalidAudioSettings,
                "Темп мовлення має бути в межах від 0.65 до 1.25.",
            ));
        }
        if settings.pause_ms > 1500 {
            return Err(AudioError::new(
                AudioErrorCode::InvalidAudioSettings,
                "Пауза між реченнями має бути від 0 до 1500 мс.",
            ));
        }
        if !settings.expressiveness.is_finite() || !(0.0..=1.0).contains(&settings.expressiveness) {
            return Err(AudioError::new(
                AudioErrorCode::InvalidAudioSettings,
                "Виразність має бути в межах від 0 до 1.",
            ));
        }
        if !settings.stability.is_finite() || !(0.0..=1.0).contains(&settings.stability) {
            return Err(AudioError::new(
                AudioErrorCode::InvalidAudioSettings,
                "Стабільність має бути в межах від 0 до 1.",
            ));
        }
        if !settings.subtle_synth.is_finite() || !(0.0..=1.0).contains(&settings.subtle_synth) {
            return Err(AudioError::new(
                AudioErrorCode::InvalidAudioSettings,
                "Рівень синтетичного тембру має бути в межах від 0 до 1.",
            ));
        }
        *self.settings.lock().await = settings;
        Ok(self.status().await)
    }

    pub async fn start_recording(&self) -> Result<AudioStatus, AudioError> {
        self.ensure_idle().await?;
        if !self.recognizer.is_available() {
            return self.fail(self.recognizer_unavailable()).await;
        }
        if let Err(error) = self.microphone.start() {
            return self.fail(error).await;
        }
        *self.last_error.lock().await = None;
        *self.state.lock().await = AudioState::Listening;
        Ok(self.status().await)
    }

    pub async fn finish_recording(&self) -> Result<String, AudioError> {
        if *self.state.lock().await != AudioState::Listening {
            return Err(AudioError::new(
                AudioErrorCode::RecordingNotActive,
                "Наразі мікрофон не записує.",
            ));
        }
        *self.state.lock().await = AudioState::Processing;
        let (cancel_sender, cancel_receiver) = watch::channel(false);
        *self.active_operation.lock().await = Some(cancel_sender);
        let wav_path = match self.microphone.finish() {
            Ok(path) => path,
            Err(error) => {
                *self.active_operation.lock().await = None;
                return self.fail(error).await;
            }
        };
        let result = self.recognizer.transcribe(&wav_path, cancel_receiver).await;
        let _ = std::fs::remove_file(&wav_path);
        *self.active_operation.lock().await = None;
        match result {
            Ok(text) if !text.trim().is_empty() => {
                *self.last_error.lock().await = None;
                *self.state.lock().await = AudioState::Idle;
                Ok(text.trim().to_owned())
            }
            Ok(_) => {
                let error = AudioError::new(
                    AudioErrorCode::RecognitionFailed,
                    "Мовлення не розпізнано. Спробуйте повторити запис чіткіше.",
                );
                self.fail::<String>(error).await.map(|_| String::new())
            }
            Err(error) if error.code == AudioErrorCode::Cancelled => {
                *self.state.lock().await = AudioState::Idle;
                *self.last_error.lock().await = None;
                Err(error)
            }
            Err(error) => self.fail::<String>(error).await.map(|_| String::new()),
        }
    }

    pub async fn cancel_recording(&self) -> Result<AudioStatus, AudioError> {
        let current = *self.state.lock().await;
        match current {
            AudioState::Listening => {
                self.microphone.cancel()?;
                *self.state.lock().await = AudioState::Idle;
                *self.last_error.lock().await = None;
                Ok(self.status().await)
            }
            AudioState::Processing => {
                if let Some(cancel) = self.active_operation.lock().await.as_ref() {
                    cancel.send_replace(true);
                }
                Ok(self.status().await)
            }
            _ => Err(AudioError::new(
                AudioErrorCode::RecordingNotActive,
                "Немає запису або розпізнавання для скасування.",
            )),
        }
    }

    pub async fn speak(&self, text: &str) -> Result<(), AudioError> {
        if text.trim().is_empty() {
            return Ok(());
        }
        self.ensure_idle().await?;
        if !self.synthesizer.is_available() {
            return self.fail::<()>(self.tts_unavailable()).await.map(|_| ());
        }
        *self.state.lock().await = AudioState::Speaking;
        *self.last_error.lock().await = None;
        let (cancel_sender, cancel_receiver) = watch::channel(false);
        *self.active_operation.lock().await = Some(cancel_sender);
        let settings = *self.settings.lock().await;
        let result = self
            .synthesizer
            .synthesize_with_settings(text, settings, cancel_receiver.clone())
            .await;
        let result = match result {
            Ok(wav_path) => {
                let playback = self.output.play(&wav_path, settings, cancel_receiver).await;
                let _ = std::fs::remove_file(&wav_path);
                playback
            }
            Err(error) => Err(error),
        };
        *self.active_operation.lock().await = None;
        match result {
            Ok(()) => {
                *self.state.lock().await = AudioState::Idle;
                Ok(())
            }
            Err(error) if error.code == AudioErrorCode::Cancelled => {
                *self.state.lock().await = AudioState::Idle;
                *self.last_error.lock().await = None;
                Err(error)
            }
            Err(error) => self.fail::<()>(error).await.map(|_| ()),
        }
    }

    pub async fn stop_speaking(&self) -> Result<AudioStatus, AudioError> {
        if *self.state.lock().await != AudioState::Speaking {
            return Err(AudioError::new(
                AudioErrorCode::PlaybackFailed,
                "GLaDOS зараз не говорить.",
            ));
        }
        if let Some(cancel) = self.active_operation.lock().await.as_ref() {
            cancel.send_replace(true);
        }
        Ok(self.status().await)
    }

    pub async fn maybe_speak(&self, text: &str) -> Result<(), AudioError> {
        if self.settings.lock().await.auto_tts {
            self.speak(text).await
        } else {
            Ok(())
        }
    }

    pub async fn is_auto_tts_enabled(&self) -> bool {
        self.settings.lock().await.auto_tts
    }

    async fn ensure_idle(&self) -> Result<(), AudioError> {
        let mut state = self.state.lock().await;
        if *state == AudioState::Error {
            *state = AudioState::Idle;
            *self.last_error.lock().await = None;
        }
        if *state != AudioState::Idle {
            return Err(AudioError::new(
                AudioErrorCode::RecordingAlreadyActive,
                "Інша аудіооперація ще триває.",
            ));
        }
        Ok(())
    }

    async fn fail<T>(&self, error: AudioError) -> Result<T, AudioError> {
        *self.last_error.lock().await = Some(error.clone());
        *self.state.lock().await = AudioState::Error;
        Err(error)
    }

    fn recognizer_unavailable(&self) -> AudioError {
        AudioError::new(
            AudioErrorCode::ModelUnavailable,
            self.recognizer.availability_message(),
        )
    }

    fn tts_unavailable(&self) -> AudioError {
        AudioError::new(
            AudioErrorCode::ModelUnavailable,
            self.synthesizer.availability_message(),
        )
    }
}
