use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};

use rodio::{Decoder, OutputStreamBuilder, Sink};
use tokio::{
    process::{Child, Command},
    sync::watch,
};

use crate::{
    microphone::temp_wav_path,
    providers::{AudioFuture, AudioOutput, SpeechRecognizer, TextToSpeech},
    AudioError, AudioErrorCode, AudioSettings,
};

#[derive(Clone)]
pub struct PiperCli {
    executable: Option<PathBuf>,
    default_model: Option<PathBuf>,
    english_model: Option<PathBuf>,
    ukrainian_model: Option<PathBuf>,
}

impl PiperCli {
    pub fn from_environment() -> Self {
        Self {
            executable: env_path("GLADOS_PIPER_EXECUTABLE"),
            default_model: env_path("GLADOS_PIPER_MODEL"),
            english_model: env_path("GLADOS_PIPER_EN_MODEL"),
            ukrainian_model: env_path("GLADOS_PIPER_UK_MODEL"),
        }
    }

    fn model_for(&self, text: &str) -> Option<&Path> {
        let has_cyrillic = text
            .chars()
            .any(|ch| ('\u{0400}'..='\u{052f}').contains(&ch));
        let preferred = if has_cyrillic {
            self.ukrainian_model.as_deref()
        } else {
            self.english_model.as_deref()
        };
        preferred.or(self.default_model.as_deref())
    }
}

impl TextToSpeech for PiperCli {
    fn is_available(&self) -> bool {
        self.executable
            .as_ref()
            .is_some_and(|path| path_or_command_exists(path))
            && [
                self.default_model.as_deref(),
                self.english_model.as_deref(),
                self.ukrainian_model.as_deref(),
            ]
            .into_iter()
            .flatten()
            .any(Path::is_file)
    }

    fn availability_message(&self) -> String {
        if self.executable.is_none() {
            return "Не налаштовано Piper. Вкажіть GLADOS_PIPER_EXECUTABLE і шлях до голосової моделі.".to_owned();
        }
        if self
            .model_for("GLaDOS voice readiness check")
            .is_none_or(|model| !model.is_file())
        {
            return "Не знайдено Piper voice model. Задайте GLADOS_PIPER_MODEL або відповідні GLADOS_PIPER_EN_MODEL / GLADOS_PIPER_UK_MODEL.".to_owned();
        }
        "Piper готовий.".to_owned()
    }

    fn synthesize<'a>(
        &'a self,
        text: &'a str,
        mut cancel: watch::Receiver<bool>,
    ) -> AudioFuture<'a, PathBuf> {
        Box::pin(async move {
            let executable = self.executable.as_ref().ok_or_else(|| {
                AudioError::new(
                    AudioErrorCode::EngineNotConfigured,
                    self.availability_message(),
                )
            })?;
            let model = self
                .model_for(text)
                .filter(|path| path.is_file())
                .ok_or_else(|| {
                    AudioError::new(
                        AudioErrorCode::ModelUnavailable,
                        self.availability_message(),
                    )
                })?;
            let wav_path = temp_wav_path("glados-tts");
            let mut child = Command::new(executable)
                .arg("-m")
                .arg(model)
                .arg("-f")
                .arg(&wav_path)
                .arg("--")
                .arg(text)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .map_err(|error| {
                    AudioError::new(
                        AudioErrorCode::EngineNotConfigured,
                        format!("Не вдалося запустити Piper: {error}"),
                    )
                })?;
            let status = match wait_child_or_cancel(
                &mut child,
                &mut cancel,
                AudioErrorCode::SynthesisFailed,
            )
            .await
            {
                Ok(status) => status,
                Err(error) => {
                    let _ = std::fs::remove_file(&wav_path);
                    return Err(error);
                }
            };
            if !status.success() {
                let _ = std::fs::remove_file(&wav_path);
                return Err(AudioError::new(
                    AudioErrorCode::SynthesisFailed,
                    format!(
                        "Piper завершив синтез із кодом {}.",
                        status.code().unwrap_or(-1)
                    ),
                ));
            }
            if !wav_path.is_file() {
                return Err(AudioError::new(
                    AudioErrorCode::SynthesisFailed,
                    "Piper не створив аудіофайл. Перевірте голосову модель.",
                ));
            }
            Ok(wav_path)
        })
    }
}

#[derive(Clone)]
pub struct WhisperCppCli {
    executable: Option<PathBuf>,
    model: Option<PathBuf>,
}

impl WhisperCppCli {
    pub fn from_environment() -> Self {
        Self {
            executable: env_path("GLADOS_WHISPER_EXECUTABLE"),
            model: env_path("GLADOS_WHISPER_MODEL"),
        }
    }
}

impl SpeechRecognizer for WhisperCppCli {
    fn is_available(&self) -> bool {
        self.executable
            .as_ref()
            .is_some_and(|path| path_or_command_exists(path))
            && self.model.as_ref().is_some_and(|model| model.is_file())
    }

    fn availability_message(&self) -> String {
        if self.executable.is_none() {
            "Не налаштовано whisper.cpp. Вкажіть GLADOS_WHISPER_EXECUTABLE і шлях до multilingual моделі.".to_owned()
        } else if self.model.as_ref().is_none_or(|model| !model.is_file()) {
            "Не знайдено модель whisper.cpp. Задайте GLADOS_WHISPER_MODEL; потрібна multilingual модель для української та англійської.".to_owned()
        } else {
            "whisper.cpp готовий (автовизначення мови).".to_owned()
        }
    }

    fn transcribe<'a>(
        &'a self,
        wav_path: &'a Path,
        mut cancel: watch::Receiver<bool>,
    ) -> AudioFuture<'a, String> {
        Box::pin(async move {
            let executable = self.executable.as_ref().ok_or_else(|| {
                AudioError::new(
                    AudioErrorCode::EngineNotConfigured,
                    self.availability_message(),
                )
            })?;
            let model = self
                .model
                .as_ref()
                .filter(|model| model.is_file())
                .ok_or_else(|| {
                    AudioError::new(
                        AudioErrorCode::ModelUnavailable,
                        self.availability_message(),
                    )
                })?;
            let output_base = temp_wav_path("glados-stt-output").with_extension("");
            let output_text = output_base.with_extension("txt");
            let mut child = Command::new(executable)
                .arg("-m")
                .arg(model)
                .arg("-f")
                .arg(wav_path)
                .arg("-l")
                .arg("auto")
                .arg("-nt")
                .arg("-np")
                .arg("-otxt")
                .arg("-of")
                .arg(&output_base)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .map_err(|error| {
                    AudioError::new(
                        AudioErrorCode::EngineNotConfigured,
                        format!("Не вдалося запустити whisper.cpp: {error}"),
                    )
                })?;
            let status = match wait_child_or_cancel(
                &mut child,
                &mut cancel,
                AudioErrorCode::RecognitionFailed,
            )
            .await
            {
                Ok(status) => status,
                Err(error) => {
                    let _ = std::fs::remove_file(&output_text);
                    return Err(error);
                }
            };
            if !status.success() {
                let _ = std::fs::remove_file(&output_text);
                return Err(AudioError::new(
                    AudioErrorCode::RecognitionFailed,
                    format!(
                        "whisper.cpp завершив розпізнавання з кодом {}.",
                        status.code().unwrap_or(-1)
                    ),
                ));
            }
            let transcript = std::fs::read_to_string(&output_text).map_err(|error| {
                AudioError::new(
                    AudioErrorCode::RecognitionFailed,
                    format!("Не вдалося прочитати результат розпізнавання: {error}"),
                )
            })?;
            let _ = std::fs::remove_file(output_text);
            let transcript = transcript.trim().to_owned();
            if transcript.is_empty() {
                return Err(AudioError::new(
                    AudioErrorCode::RecognitionFailed,
                    "whisper.cpp не розпізнав мовлення. Спробуйте повторити запис.",
                ));
            }
            Ok(transcript)
        })
    }
}

#[derive(Default)]
pub struct RodioOutput;

impl AudioOutput for RodioOutput {
    fn play<'a>(
        &'a self,
        wav_path: &'a Path,
        settings: AudioSettings,
        mut cancel: watch::Receiver<bool>,
    ) -> AudioFuture<'a, ()> {
        Box::pin(async move {
            let stream = OutputStreamBuilder::open_default_stream().map_err(|error| {
                AudioError::new(
                    AudioErrorCode::PlaybackFailed,
                    format!("Не вдалося відкрити аудіовихід: {error}"),
                )
            })?;
            let sink = Sink::connect_new(stream.mixer());
            sink.set_volume(settings.volume);
            let file = std::fs::File::open(wav_path).map_err(|error| {
                AudioError::new(
                    AudioErrorCode::PlaybackFailed,
                    format!("Не вдалося відкрити WAV: {error}"),
                )
            })?;
            let source = Decoder::try_from(file).map_err(|error| {
                AudioError::new(
                    AudioErrorCode::PlaybackFailed,
                    format!("Не вдалося декодувати WAV: {error}"),
                )
            })?;
            sink.append(source);
            loop {
                if sink.empty() {
                    return Ok(());
                }
                tokio::select! {
                    changed = wait_for_cancel(&mut cancel) => {
                        changed?;
                        sink.stop();
                        return Err(cancelled());
                    }
                    _ = tokio::time::sleep(Duration::from_millis(30)) => {}
                }
            }
        })
    }
}

async fn wait_for_cancel(cancel: &mut watch::Receiver<bool>) -> Result<(), AudioError> {
    loop {
        if *cancel.borrow() {
            return Ok(());
        }
        if cancel.changed().await.is_err() {
            return std::future::pending().await;
        }
        if *cancel.borrow() {
            return Ok(());
        }
    }
}

async fn wait_child_or_cancel(
    child: &mut Child,
    cancel: &mut watch::Receiver<bool>,
    failure_code: AudioErrorCode,
) -> Result<std::process::ExitStatus, AudioError> {
    tokio::select! {
        status = child.wait() => status.map_err(|error| {
            AudioError::new(failure_code, format!("Не вдалося дочекатися завершення локального аудіорушія: {error}"))
        }),
        _ = wait_for_cancel(cancel) => {
            let _ = child.kill().await;
            Err(cancelled())
        }
    }
}

fn cancelled() -> AudioError {
    AudioError::new(AudioErrorCode::Cancelled, "Аудіооперацію скасовано.")
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
}

fn path_or_command_exists(path: &Path) -> bool {
    if path.components().count() > 1 || path.is_absolute() {
        path.is_file()
    } else {
        // A bare executable name is resolved by CreateProcess/PATH when spawned.
        true
    }
}

#[allow(dead_code)]
fn _share_provider<T: Send + Sync + 'static>(provider: T) -> Arc<T> {
    Arc::new(provider)
}
