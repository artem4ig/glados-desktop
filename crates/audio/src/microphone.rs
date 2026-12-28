use std::{
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
    thread::JoinHandle,
};

use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    SampleFormat,
};

use crate::{providers::MicrophoneCapture, AudioError, AudioErrorCode};

const TARGET_RATE: u32 = 16_000;
const MAX_RECORDING_SECONDS: usize = 180;

enum RecorderCommand {
    Finish(mpsc::SyncSender<Result<(Vec<f32>, u32), AudioError>>),
    Cancel(mpsc::SyncSender<()>),
}

struct ActiveCapture {
    commands: mpsc::Sender<RecorderCommand>,
    worker: JoinHandle<()>,
}

/// Explicit, user-started microphone capture. CPAL's non-Send Stream is owned by
/// a dedicated thread and never enters Tauri-managed state.
pub struct Microphone {
    active: Mutex<Option<ActiveCapture>>,
}

impl Default for Microphone {
    fn default() -> Self {
        Self {
            active: Mutex::new(None),
        }
    }
}

impl Microphone {
    pub fn start(&self) -> Result<(), AudioError> {
        let mut active = self.active.lock().map_err(|_| microphone_lock_error())?;
        if active.is_some() {
            return Err(AudioError::new(
                AudioErrorCode::RecordingAlreadyActive,
                "Запис уже триває.",
            ));
        }

        let (command_tx, command_rx) = mpsc::channel();
        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let worker = std::thread::Builder::new()
            .name("glados-microphone-capture".to_owned())
            .spawn(move || recorder_thread(command_rx, started_tx))
            .map_err(|error| {
                AudioError::new(
                    AudioErrorCode::MicrophoneUnavailable,
                    format!("Не вдалося створити потік запису: {error}"),
                )
            })?;
        match started_rx.recv() {
            Ok(Ok(())) => {
                *active = Some(ActiveCapture {
                    commands: command_tx,
                    worker,
                });
                Ok(())
            }
            Ok(Err(error)) => {
                let _ = worker.join();
                Err(error)
            }
            Err(error) => {
                let _ = worker.join();
                Err(AudioError::new(
                    AudioErrorCode::MicrophoneUnavailable,
                    format!("Потік запису не запустився: {error}"),
                ))
            }
        }
    }

    pub fn finish(&self) -> Result<PathBuf, AudioError> {
        let capture = self
            .active
            .lock()
            .map_err(|_| microphone_lock_error())?
            .take()
            .ok_or_else(|| {
                AudioError::new(AudioErrorCode::RecordingNotActive, "Запис не активний.")
            })?;
        let (result_tx, result_rx) = mpsc::sync_channel(1);
        capture
            .commands
            .send(RecorderCommand::Finish(result_tx))
            .map_err(|error| {
                AudioError::new(
                    AudioErrorCode::MicrophoneUnavailable,
                    format!("Потік запису завершився неочікувано: {error}"),
                )
            })?;
        let (samples, source_rate) = result_rx.recv().map_err(|error| {
            AudioError::new(
                AudioErrorCode::MicrophoneUnavailable,
                format!("Не вдалося отримати запис із мікрофона: {error}"),
            )
        })??;
        let _ = capture.worker.join();
        if samples.is_empty() {
            return Err(AudioError::new(
                AudioErrorCode::RecognitionFailed,
                "Мікрофон не записав аудіо. Спробуйте говорити голосніше або перевірте вхідний пристрій.",
            ));
        }

        let samples = resample_linear(&samples, source_rate, TARGET_RATE);
        let path = temp_wav_path("glados-voice-input");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: TARGET_RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).map_err(|error| {
            AudioError::new(
                AudioErrorCode::MicrophoneUnavailable,
                format!("Не вдалося зберегти запис: {error}"),
            )
        })?;
        for sample in samples {
            writer
                .write_sample((sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
                .map_err(|error| {
                    AudioError::new(AudioErrorCode::MicrophoneUnavailable, error.to_string())
                })?;
        }
        writer.finalize().map_err(|error| {
            AudioError::new(AudioErrorCode::MicrophoneUnavailable, error.to_string())
        })?;
        Ok(path)
    }

    pub fn cancel(&self) -> Result<(), AudioError> {
        let capture = self
            .active
            .lock()
            .map_err(|_| microphone_lock_error())?
            .take();
        if let Some(capture) = capture {
            let (done_tx, done_rx) = mpsc::sync_channel(1);
            let _ = capture.commands.send(RecorderCommand::Cancel(done_tx));
            let _ = done_rx.recv();
            let _ = capture.worker.join();
        }
        Ok(())
    }
}

impl MicrophoneCapture for Microphone {
    fn start(&self) -> Result<(), AudioError> {
        Microphone::start(self)
    }

    fn finish(&self) -> Result<PathBuf, AudioError> {
        Microphone::finish(self)
    }

    fn cancel(&self) -> Result<(), AudioError> {
        Microphone::cancel(self)
    }
}

fn recorder_thread(
    commands: mpsc::Receiver<RecorderCommand>,
    started: mpsc::SyncSender<Result<(), AudioError>>,
) {
    let host = cpal::default_host();
    let device = match host.default_input_device() {
        Some(device) => device,
        None => {
            let _ = started.send(Err(AudioError::new(
                AudioErrorCode::MicrophoneUnavailable,
                "Не знайдено мікрофон за замовчуванням. Перевірте пристрій і дозвіл Windows на мікрофон.",
            )));
            return;
        }
    };
    let supported = match device.default_input_config() {
        Ok(config) => config,
        Err(error) => {
            let _ = started.send(Err(AudioError::new(
                AudioErrorCode::MicrophoneUnavailable,
                format!("Не вдалося отримати параметри мікрофона: {error}"),
            )));
            return;
        }
    };
    let channels = usize::from(supported.channels());
    let sample_rate = supported.sample_rate().0;
    let config: cpal::StreamConfig = supported.clone().into();
    let samples = Arc::new(Mutex::new(Vec::new()));
    let callback_error = Arc::new(Mutex::new(None));
    let max_samples = sample_rate as usize * MAX_RECORDING_SECONDS;
    let on_error_slot = Arc::clone(&callback_error);
    let on_error = move |error: cpal::StreamError| {
        if let Ok(mut slot) = on_error_slot.lock() {
            *slot = Some(error.to_string());
        }
    };
    let data_samples = Arc::clone(&samples);
    let stream = match supported.sample_format() {
        SampleFormat::F32 => {
            let callback = move |data: &[f32], _: &cpal::InputCallbackInfo| {
                push_mono(data.iter().copied(), channels, max_samples, &data_samples);
            };
            device.build_input_stream(&config, callback, on_error, None)
        }
        SampleFormat::I16 => {
            let callback = move |data: &[i16], _: &cpal::InputCallbackInfo| {
                push_mono(
                    data.iter().map(|sample| *sample as f32 / i16::MAX as f32),
                    channels,
                    max_samples,
                    &data_samples,
                );
            };
            device.build_input_stream(&config, callback, on_error, None)
        }
        SampleFormat::U16 => {
            let callback = move |data: &[u16], _: &cpal::InputCallbackInfo| {
                push_mono(
                    data.iter()
                        .map(|sample| (*sample as f32 - 32768.0) / 32768.0),
                    channels,
                    max_samples,
                    &data_samples,
                );
            };
            device.build_input_stream(&config, callback, on_error, None)
        }
        format => {
            let _ = started.send(Err(AudioError::new(
                AudioErrorCode::MicrophoneUnavailable,
                format!("Формат мікрофона {format:?} поки не підтримується."),
            )));
            return;
        }
    };
    let stream = match stream {
        Ok(stream) => stream,
        Err(error) => {
            let _ = started.send(Err(AudioError::new(
                AudioErrorCode::MicrophoneUnavailable,
                format!("Не вдалося відкрити мікрофон: {error}"),
            )));
            return;
        }
    };
    if let Err(error) = stream.play() {
        let _ = started.send(Err(AudioError::new(
            AudioErrorCode::MicrophoneUnavailable,
            format!("Не вдалося почати запис із мікрофона: {error}"),
        )));
        return;
    }
    if started.send(Ok(())).is_err() {
        return;
    }

    match commands.recv() {
        Ok(RecorderCommand::Finish(result)) => {
            drop(stream);
            let callback_failure = callback_error.lock().ok().and_then(|mut slot| slot.take());
            let samples_result = if let Some(message) = callback_failure {
                Err(AudioError::new(
                    AudioErrorCode::MicrophoneUnavailable,
                    format!("Помилка під час запису: {message}"),
                ))
            } else {
                samples
                    .lock()
                    .map(|samples| (samples.clone(), sample_rate))
                    .map_err(|_| microphone_lock_error())
            };
            let _ = result.send(samples_result);
        }
        Ok(RecorderCommand::Cancel(done)) => {
            drop(stream);
            let _ = done.send(());
        }
        Err(_) => drop(stream),
    }
}

fn push_mono<I>(input: I, channels: usize, max_samples: usize, target: &Mutex<Vec<f32>>)
where
    I: Iterator<Item = f32>,
{
    if channels == 0 {
        return;
    }
    let mut samples = match target.lock() {
        Ok(samples) => samples,
        Err(_) => return,
    };
    let mut frame = Vec::with_capacity(channels);
    for sample in input {
        frame.push(sample);
        if frame.len() == channels {
            if samples.len() >= max_samples {
                break;
            }
            samples.push(frame.iter().sum::<f32>() / channels as f32);
            frame.clear();
        }
    }
}

fn resample_linear(input: &[f32], source_rate: u32, target_rate: u32) -> Vec<f32> {
    if source_rate == target_rate || input.len() < 2 {
        return input.to_vec();
    }
    let output_len = (input.len() as u64 * target_rate as u64 / source_rate as u64) as usize;
    (0..output_len)
        .map(|index| {
            let position = index as f64 * source_rate as f64 / target_rate as f64;
            let left = position.floor() as usize;
            let right = (left + 1).min(input.len() - 1);
            let fraction = (position - left as f64) as f32;
            input[left] * (1.0 - fraction) + input[right] * fraction
        })
        .collect()
}

pub(crate) fn temp_wav_path(prefix: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_ID: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "{prefix}-{}-{}.wav",
        std::process::id(),
        NEXT_ID.fetch_add(1, Ordering::Relaxed)
    ))
}

fn microphone_lock_error() -> AudioError {
    AudioError::new(
        AudioErrorCode::MicrophoneUnavailable,
        "Стан мікрофона недоступний.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampler_converts_to_whisper_sample_rate_without_emptying_signal() {
        let samples = [0.0, 1.0, 0.0, -1.0, 0.0, 1.0, 0.0, -1.0];
        let output = resample_linear(&samples, 48_000, TARGET_RATE);
        assert_eq!(output.len(), 2);
        assert!(output.iter().any(|sample| *sample != 0.0));
    }

    #[test]
    fn microphone_without_an_active_session_reports_a_typed_error() {
        let mic = Microphone::default();
        let error = mic.finish().expect_err("capture has not started");
        assert_eq!(error.code, AudioErrorCode::RecordingNotActive);
    }
}
