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
}

pub trait AudioOutput: Send + Sync {
    fn play<'a>(
        &'a self,
        wav_path: &'a Path,
        settings: AudioSettings,
        cancel: watch::Receiver<bool>,
    ) -> AudioFuture<'a, ()>;
}
