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
    AudioError, AudioErrorCode, AudioSettings, TtsBackend,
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
    fn has_any_model(&self) -> bool {
        [
            self.default_model.as_deref(),
            self.english_model.as_deref(),
            self.ukrainian_model.as_deref(),
        ]
        .into_iter()
        .flatten()
        .any(Path::is_file)
    }
}

impl TextToSpeech for PiperCli {
    fn is_available(&self) -> bool {
        self.executable
            .as_ref()
            .is_some_and(|path| path_or_command_exists(path))
            && self.has_any_model()
    }

    fn availability_message(&self) -> String {
        if self.executable.is_none() {
            return "Не налаштовано Piper. Вкажіть GLADOS_PIPER_EXECUTABLE і шлях до голосової моделі.".to_owned();
        }
        if !self.has_any_model() {
            return "Не знайдено Piper voice model. Задайте GLADOS_PIPER_MODEL або відповідні GLADOS_PIPER_EN_MODEL / GLADOS_PIPER_UK_MODEL.".to_owned();
        }
        "Piper готовий.".to_owned()
    }

    fn synthesize<'a>(
        &'a self,
        text: &'a str,
        cancel: watch::Receiver<bool>,
    ) -> AudioFuture<'a, PathBuf> {
        self.synthesize_with_settings(text, AudioSettings::default(), cancel)
    }

    fn synthesize_with_settings<'a>(
        &'a self,
        text: &'a str,
        settings: AudioSettings,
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
            let length_scale = (1.0 / settings.speaking_rate.clamp(0.65, 1.25)).clamp(0.75, 1.5);
            let mut child = Command::new(executable)
                .arg("-m")
                .arg(model)
                .arg("-f")
                .arg(&wav_path)
                .arg("--length-scale")
                .arg(format!("{length_scale:.2}"))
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
pub struct KokoroCli {
    python: Option<PathBuf>,
    script: Option<PathBuf>,
    model: Option<PathBuf>,
    voices: Option<PathBuf>,
    primary_voice: String,
    secondary_voice: String,
}

impl KokoroCli {
    pub fn from_environment() -> Self {
        Self {
            python: env_path("GLADOS_KOKORO_PYTHON"),
            script: env_path("GLADOS_KOKORO_SCRIPT"),
            model: env_path("GLADOS_KOKORO_MODEL"),
            voices: env_path("GLADOS_KOKORO_VOICES"),
            primary_voice: env_string("GLADOS_KOKORO_VOICE", "bf_emma"),
            secondary_voice: env_string("GLADOS_KOKORO_SECONDARY_VOICE", "bf_isabella"),
        }
    }
}

impl TextToSpeech for KokoroCli {
    fn is_available(&self) -> bool {
        self.python
            .as_ref()
            .is_some_and(|path| path_or_command_exists(path))
            && self.script.as_ref().is_some_and(|path| path.is_file())
            && self.model.as_ref().is_some_and(|path| path.is_file())
            && self.voices.as_ref().is_some_and(|path| path.is_file())
    }

    fn availability_message(&self) -> String {
        if self.python.is_none() || self.script.is_none() {
            return "Не налаштовано Kokoro TTS. Задайте GLADOS_KOKORO_PYTHON, GLADOS_KOKORO_SCRIPT, GLADOS_KOKORO_MODEL і GLADOS_KOKORO_VOICES.".to_owned();
        }
        if !self.script.as_ref().is_some_and(|path| path.is_file()) {
            return "Не знайдено скрипт Kokoro (GLADOS_KOKORO_SCRIPT).".to_owned();
        }
        if !self.model.as_ref().is_some_and(|path| path.is_file())
            || !self.voices.as_ref().is_some_and(|path| path.is_file())
        {
            return "Не знайдено файли моделі Kokoro (GLADOS_KOKORO_MODEL / GLADOS_KOKORO_VOICES)."
                .to_owned();
        }
        "Kokoro-82M готовий (EN).".to_owned()
    }

    fn synthesize<'a>(
        &'a self,
        text: &'a str,
        cancel: watch::Receiver<bool>,
    ) -> AudioFuture<'a, PathBuf> {
        self.synthesize_with_settings(text, AudioSettings::default(), cancel)
    }

    fn synthesize_with_settings<'a>(
        &'a self,
        text: &'a str,
        settings: AudioSettings,
        mut cancel: watch::Receiver<bool>,
    ) -> AudioFuture<'a, PathBuf> {
        Box::pin(async move {
            let python = self.python.as_ref().ok_or_else(|| {
                AudioError::new(
                    AudioErrorCode::EngineNotConfigured,
                    self.availability_message(),
                )
            })?;
            let script = self
                .script
                .as_ref()
                .filter(|path| path.is_file())
                .ok_or_else(|| {
                    AudioError::new(
                        AudioErrorCode::EngineNotConfigured,
                        self.availability_message(),
                    )
                })?;
            let model = self
                .model
                .as_ref()
                .filter(|path| path.is_file())
                .ok_or_else(|| {
                    AudioError::new(
                        AudioErrorCode::ModelUnavailable,
                        self.availability_message(),
                    )
                })?;
            let voices = self
                .voices
                .as_ref()
                .filter(|path| path.is_file())
                .ok_or_else(|| {
                    AudioError::new(
                        AudioErrorCode::ModelUnavailable,
                        self.availability_message(),
                    )
                })?;

            let wav_path = temp_wav_path("glados-kokoro-tts");
            let mut child = Command::new(python)
                .arg(script)
                .arg("--model")
                .arg(model)
                .arg("--voices")
                .arg(voices)
                .arg("-f")
                .arg(&wav_path)
                .arg("--voice")
                .arg(&self.primary_voice)
                .arg("--secondary-voice")
                .arg(&self.secondary_voice)
                .arg("--speed")
                .arg(format!("{:.2}", settings.speaking_rate.clamp(0.65, 1.25)))
                .arg("--pause-ms")
                .arg(settings.pause_ms.min(1500).to_string())
                .arg("--expressiveness")
                .arg(format!("{:.2}", settings.expressiveness.clamp(0.0, 1.0)))
                .arg("--stability")
                .arg(format!("{:.2}", settings.stability.clamp(0.0, 1.0)))
                .arg("--subtle-synth")
                .arg(format!("{:.2}", settings.subtle_synth.clamp(0.0, 1.0)))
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
                        format!("Не вдалося запустити Kokoro TTS: {error}"),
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
                        "Kokoro TTS завершив синтез із кодом {}.",
                        status.code().unwrap_or(-1)
                    ),
                ));
            }
            if !wav_path.is_file() {
                return Err(AudioError::new(
                    AudioErrorCode::SynthesisFailed,
                    "Kokoro TTS не створив аудіофайл.",
                ));
            }
            Ok(wav_path)
        })
    }

    fn kokoro_available(&self) -> bool {
        self.is_available()
    }

    fn piper_available(&self) -> bool {
        false
    }

    fn active_backend_label(&self, _settings: AudioSettings) -> String {
        if self.is_available() {
            "kokoro".to_owned()
        } else {
            "unavailable".to_owned()
        }
    }
}

#[derive(Clone)]
pub struct TeraTtsCli {
    python: Option<PathBuf>,
    script: Option<PathBuf>,
    model_dir: Option<PathBuf>,
    accent_dir: Option<PathBuf>,
}

impl TeraTtsCli {
    pub fn from_environment() -> Self {
        let local_voice_root = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|path| path.join("glados-voice"));
        Self {
            python: env_path_or("GLADOS_TERATTS_PYTHON", || {
                local_voice_root
                    .as_ref()
                    .map(|root| root.join("teratts-venv").join("Scripts").join("python.exe"))
            }),
            script: env_path_or("GLADOS_TERATTS_SCRIPT", || {
                local_voice_root
                    .as_ref()
                    .map(|root| root.join("scripts").join("teratts_synth.py"))
            }),
            model_dir: env_path_or("GLADOS_TERATTS_MODEL_DIR", || {
                local_voice_root
                    .as_ref()
                    .map(|root| root.join("models").join("teratts-glados2"))
            }),
            accent_dir: env_path_or("GLADOS_TERATTS_ACCENT_DIR", || {
                local_voice_root
                    .as_ref()
                    .map(|root| root.join("models").join("ruaccent"))
            }),
        }
    }

    fn model_file_present(&self) -> bool {
        self.model_dir.as_ref().is_some_and(|dir| {
            dir.join("model.onnx").is_file()
                && dir.join("config.json").is_file()
                && dir.join("dictionary.txt").is_file()
        })
    }

    fn accent_data_present(&self) -> bool {
        self.accent_dir.as_ref().is_some_and(|dir| {
            dir.is_dir() && dir.join("dictionary").join("accents.json.gz").is_file()
        })
    }
}

impl TextToSpeech for TeraTtsCli {
    fn is_available(&self) -> bool {
        self.python
            .as_ref()
            .is_some_and(|path| path_or_command_exists(path))
            && self.script.as_ref().is_some_and(|path| path.is_file())
            && self.model_file_present()
            && self.accent_data_present()
    }

    fn availability_message(&self) -> String {
        if self.python.is_none() || self.script.is_none() {
            return "Не налаштовано TeraTTS (RU GLaDOS). Задайте GLADOS_TERATTS_PYTHON, GLADOS_TERATTS_SCRIPT і GLADOS_TERATTS_MODEL_DIR.".to_owned();
        }
        if !self.script.as_ref().is_some_and(|path| path.is_file()) {
            return "Не знайдено скрипт TeraTTS (GLADOS_TERATTS_SCRIPT).".to_owned();
        }
        if !self.model_file_present() {
            return "У GLADOS_TERATTS_MODEL_DIR мають бути model.onnx, config.json і dictionary.txt.".to_owned();
        }
        if !self.accent_data_present() {
            return "Не знайдено локальний RUAccent кеш. Перевірте GLADOS_TERATTS_ACCENT_DIR (dictionary/accents.json.gz).".to_owned();
        }
        "TeraTTS (RU GLaDOS) готовий.".to_owned()
    }

    fn synthesize<'a>(
        &'a self,
        text: &'a str,
        cancel: watch::Receiver<bool>,
    ) -> AudioFuture<'a, PathBuf> {
        self.synthesize_with_settings(text, AudioSettings::default(), cancel)
    }

    fn synthesize_with_settings<'a>(
        &'a self,
        text: &'a str,
        settings: AudioSettings,
        mut cancel: watch::Receiver<bool>,
    ) -> AudioFuture<'a, PathBuf> {
        Box::pin(async move {
            let python = self.python.as_ref().ok_or_else(|| {
                AudioError::new(
                    AudioErrorCode::EngineNotConfigured,
                    self.availability_message(),
                )
            })?;
            let script = self
                .script
                .as_ref()
                .filter(|path| path.is_file())
                .ok_or_else(|| {
                    AudioError::new(
                        AudioErrorCode::EngineNotConfigured,
                        self.availability_message(),
                    )
                })?;
            let model_dir = self
                .model_dir
                .as_ref()
                .filter(|dir| dir.join("model.onnx").is_file() && dir.join("config.json").is_file())
                .ok_or_else(|| {
                    AudioError::new(
                        AudioErrorCode::ModelUnavailable,
                        self.availability_message(),
                    )
                })?;

            let wav_path = temp_wav_path("glados-teratts");
            let mut command = Command::new(python);
            command
                .arg(script)
                .arg("--model-dir")
                .arg(model_dir)
                .arg("-f")
                .arg(&wav_path)
                .arg("--speed")
                .arg(format!("{:.2}", settings.speaking_rate.clamp(0.65, 1.25)))
                .arg("--pause-ms")
                .arg(settings.pause_ms.min(1500).to_string())
                .arg("--expressiveness")
                .arg(format!("{:.2}", settings.expressiveness.clamp(0.0, 1.0)))
                .arg("--stability")
                .arg(format!("{:.2}", settings.stability.clamp(0.0, 1.0)));
            if let Some(accent_dir) = &self.accent_dir {
                command.arg("--accent-workdir").arg(accent_dir);
            }
            let mut child = command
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
                        format!("Не вдалося запустити TeraTTS: {error}"),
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
                        "TeraTTS завершив синтез із кодом {}.",
                        status.code().unwrap_or(-1)
                    ),
                ));
            }
            if !wav_path.is_file() {
                return Err(AudioError::new(
                    AudioErrorCode::SynthesisFailed,
                    "TeraTTS не створив аудіофайл.",
                ));
            }
            Ok(wav_path)
        })
    }

    fn teratts_available(&self) -> bool {
        self.is_available()
    }

    fn piper_available(&self) -> bool {
        false
    }

    fn active_backend_label(&self, _settings: AudioSettings) -> String {
        if self.is_available() {
            "tera_tts".to_owned()
        } else {
            "unavailable".to_owned()
        }
    }
}

/// Primary TTS router that supports Kokoro-82M (EN), TeraTTS (RU GLaDOS),
/// and keeps Piper as the Ukrainian engine and automatic fallback.
#[derive(Clone)]
pub struct HybridTts {
    kokoro: KokoroCli,
    teratts: TeraTtsCli,
    piper: PiperCli,
}

impl HybridTts {
    pub fn from_environment() -> Self {
        Self {
            kokoro: KokoroCli::from_environment(),
            teratts: TeraTtsCli::from_environment(),
            piper: PiperCli::from_environment(),
        }
    }

    pub fn new(kokoro: KokoroCli, teratts: TeraTtsCli, piper: PiperCli) -> Self {
        Self {
            kokoro,
            teratts,
            piper,
        }
    }

    fn has_cyrillic(text: &str) -> bool {
        text.chars()
            .any(|ch| ('\u{0400}'..='\u{052f}').contains(&ch))
    }

    fn has_ukrainian_letters(text: &str) -> bool {
        text.chars()
            .any(|ch| matches!(ch, 'і' | 'ї' | 'є' | 'ґ' | 'І' | 'Ї' | 'Є' | 'Ґ'))
    }
}

impl TextToSpeech for HybridTts {
    fn is_available(&self) -> bool {
        self.kokoro.is_available() || self.teratts.is_available() || self.piper.is_available()
    }

    fn kokoro_available(&self) -> bool {
        self.kokoro.is_available()
    }

    fn teratts_available(&self) -> bool {
        self.teratts.is_available()
    }

    fn teratts_availability_message(&self) -> String {
        self.teratts.availability_message()
    }

    fn piper_available(&self) -> bool {
        self.piper.is_available()
    }

    fn active_backend_label(&self, settings: AudioSettings) -> String {
        match settings.tts_backend {
            TtsBackend::Piper => {
                if self.piper.is_available() {
                    "piper".to_owned()
                } else {
                    "unavailable".to_owned()
                }
            }
            TtsBackend::TeraTts => {
                if self.teratts.is_available() {
                    "tera_tts (ru glados)".to_owned()
                } else {
                    "tera_tts (unavailable)".to_owned()
                }
            }
            TtsBackend::Kokoro => {
                if self.kokoro.is_available() {
                    "kokoro".to_owned()
                } else if self.piper.is_available() {
                    "piper (fallback)".to_owned()
                } else {
                    "unavailable".to_owned()
                }
            }
            TtsBackend::Auto => {
                if self.kokoro.is_available()
                    && self.teratts.is_available()
                    && self.piper.is_available()
                {
                    "auto (kokoro en + teratts ru + piper uk)".to_owned()
                } else if self.teratts.is_available() && self.piper.is_available() {
                    "auto (teratts ru + piper uk)".to_owned()
                } else if self.kokoro.is_available() && self.piper.is_available() {
                    "auto (kokoro en + piper uk)".to_owned()
                } else if self.teratts.is_available() {
                    "tera_tts (ru glados)".to_owned()
                } else if self.kokoro.is_available() {
                    "kokoro (en)".to_owned()
                } else if self.piper.is_available() {
                    "piper".to_owned()
                } else {
                    "unavailable".to_owned()
                }
            }
        }
    }

    fn availability_message(&self) -> String {
        let mut ready = Vec::new();
        if self.kokoro.is_available() {
            ready.push("Kokoro-82M (EN)");
        }
        if self.teratts.is_available() {
            ready.push("TeraTTS (RU GLaDOS)");
        }
        if self.piper.is_available() {
            ready.push("Piper (UK/fallback)");
        }
        if ready.is_empty() {
            format!(
                "{} {}",
                self.kokoro.availability_message(),
                self.piper.availability_message()
            )
        } else {
            format!("{} готові.", ready.join(" + "))
        }
    }

    fn synthesize<'a>(
        &'a self,
        text: &'a str,
        cancel: watch::Receiver<bool>,
    ) -> AudioFuture<'a, PathBuf> {
        self.synthesize_with_settings(text, AudioSettings::default(), cancel)
    }

    fn synthesize_with_settings<'a>(
        &'a self,
        text: &'a str,
        settings: AudioSettings,
        cancel: watch::Receiver<bool>,
    ) -> AudioFuture<'a, PathBuf> {
        Box::pin(async move {
            let is_cyrillic = Self::has_cyrillic(text);
            let is_ukrainian = Self::has_ukrainian_letters(text);

            // Preserve Ukrainian TTS even when the Russian GLaDOS backend is selected.
            if is_ukrainian && self.piper.is_available() {
                return self
                    .piper
                    .synthesize_with_settings(text, settings, cancel)
                    .await;
            }

            if settings.tts_backend == TtsBackend::TeraTts {
                if self.teratts.is_available() {
                    return self
                        .teratts
                        .synthesize_with_settings(text, settings, cancel)
                        .await;
                }
                return Err(AudioError::new(
                    AudioErrorCode::EngineNotConfigured,
                    self.teratts.availability_message(),
                ));
            }

            // In Auto mode, route Russian/Cyrillic text to the selected Russian GLaDOS
            // model before falling through to generic Piper. Ukrainian remains on Piper.
            if settings.tts_backend == TtsBackend::Auto
                && is_cyrillic
                && !is_ukrainian
                && self.teratts.is_available()
            {
                return self
                    .teratts
                    .synthesize_with_settings(text, settings, cancel)
                    .await;
            }

            let try_kokoro = !is_cyrillic
                && matches!(settings.tts_backend, TtsBackend::Auto | TtsBackend::Kokoro)
                && self.kokoro.is_available();

            if try_kokoro {
                match self
                    .kokoro
                    .synthesize_with_settings(text, settings, cancel.clone())
                    .await
                {
                    Ok(path) => return Ok(path),
                    Err(error)
                        if error.code != AudioErrorCode::Cancelled
                            && settings.tts_backend == TtsBackend::Auto
                            && self.piper.is_available() =>
                    {
                        return self
                            .piper
                            .synthesize_with_settings(text, settings, cancel)
                            .await;
                    }
                    Err(error) => return Err(error),
                }
            }

            if settings.tts_backend == TtsBackend::Kokoro
                && !is_cyrillic
                && !self.kokoro.is_available()
            {
                return Err(AudioError::new(
                    AudioErrorCode::EngineNotConfigured,
                    self.kokoro.availability_message(),
                ));
            }

            self.piper
                .synthesize_with_settings(text, settings, cancel)
                .await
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

fn env_path_or<F>(name: &str, fallback: F) -> Option<PathBuf>
where
    F: FnOnce() -> Option<PathBuf>,
{
    env_path(name).or_else(fallback)
}

fn env_string(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| default.to_owned())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_tts_detects_cyrillic_for_ukrainian_fallback() {
        assert!(HybridTts::has_cyrillic("Привіт, GLaDOS."));
        assert!(HybridTts::has_cyrillic("Система працює."));
        assert!(!HybridTts::has_cyrillic("Hello. All systems nominal."));
    }

    #[test]
    fn piper_availability_message_accepts_uk_only_model() {
        let model_path = temp_wav_path("glados-uk-model-check").with_extension("onnx");
        std::fs::write(&model_path, b"placeholder").expect("temp model file");
        let piper = PiperCli {
            executable: Some(PathBuf::from("piper")),
            default_model: None,
            english_model: None,
            ukrainian_model: Some(model_path.clone()),
        };

        assert!(piper.is_available());
        assert_eq!(piper.availability_message(), "Piper готовий.");

        let _ = std::fs::remove_file(model_path);
    }

    #[test]
    fn hybrid_tts_labels_fallback_when_kokoro_is_unconfigured() {
        let model_path = temp_wav_path("glados-fallback-check").with_extension("onnx");
        std::fs::write(&model_path, b"placeholder").expect("temp model file");
        let hybrid = HybridTts::new(
            KokoroCli {
                python: None,
                script: None,
                model: None,
                voices: None,
                primary_voice: "bf_emma".to_owned(),
                secondary_voice: "bf_isabella".to_owned(),
            },
            TeraTtsCli {
                python: None,
                script: None,
                model_dir: None,
                accent_dir: None,
            },
            PiperCli {
                executable: Some(PathBuf::from("piper")),
                default_model: Some(model_path.clone()),
                english_model: None,
                ukrainian_model: None,
            },
        );

        assert!(hybrid.is_available());
        assert!(!hybrid.kokoro_available());
        assert!(!hybrid.teratts_available());
        assert!(hybrid.piper_available());
        assert!(HybridTts::has_ukrainian_letters("Вітаю, система працює."));
        assert!(!HybridTts::has_ukrainian_letters("Здравствуйте. Я ГЛаДОС."));
        assert_eq!(
            hybrid.active_backend_label(AudioSettings::default()),
            "piper (fallback)"
        );
        assert_eq!(
            hybrid.active_backend_label(AudioSettings {
                tts_backend: TtsBackend::Piper,
                ..AudioSettings::default()
            }),
            "piper"
        );

        let _ = std::fs::remove_file(model_path);
    }
}
