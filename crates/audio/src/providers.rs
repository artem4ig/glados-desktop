use std::{future::Future, path::Path, pin::Pin};

use tokio::sync::watch;

use crate::{AudioError, AudioSettings};

pub type AudioFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, AudioError>> + Send + 'a>>;

pub trait MicrophoneCapture: Send + Sync {
    fn start(&self) -> Result<(), AudioError>;
    fn finish(&self) -> Result<std::path::PathBuf, AudioError>;
    fn cancel(&self) -> Result<(), AudioError>;
}

pub trait SpeechRecognizer: Send + Sync {
    fn is_available(&self) -> bool;
    fn availability_message(&self) -> String;
    fn transcribe<'a>(
        &'a self,
        wav_path: &'a Path,
        cancel: watch::Receiver<bool>,
    ) -> AudioFuture<'a, String>;
}

pub trait TextToSpeech: Send + Sync {
    fn is_available(&self) -> bool;
    fn availability_message(&self) -> String;
    fn synthesize<'a>(
        &'a self,
        text: &'a str,
        cancel: watch::Receiver<bool>,
    ) -> AudioFuture<'a, std::path::PathBuf>;
    fn synthesize_with_settings<'a>(
        &'a self,
        text: &'a str,
        _settings: AudioSettings,
        cancel: watch::Receiver<bool>,
    ) -> AudioFuture<'a, std::path::PathBuf> {
        self.synthesize(text, cancel)
    }
    fn kokoro_available(&self) -> bool {
        false
    }
    fn teratts_available(&self) -> bool {
        false
    }
    fn teratts_availability_message(&self) -> String {
        self.availability_message()
    }
    fn piper_available(&self) -> bool {
        self.is_available()
    }
    fn active_backend_label(&self, _settings: AudioSettings) -> String {
        if self.is_available() {
            "piper".to_owned()
        } else {
            "unavailable".to_owned()
        }
    }
}

pub trait AudioOutput: Send + Sync {
    fn play<'a>(
        &'a self,
        wav_path: &'a Path,
        settings: AudioSettings,
        cancel: watch::Receiver<bool>,
    ) -> AudioFuture<'a, ()>;
}
