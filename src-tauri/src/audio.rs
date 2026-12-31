use crate::db::Database;
use crate::eq::{EqShared, EqualizerSource};
use crate::logger;
use crate::models::{PlayerState, TrackEndedPayload, TrackStatsPayload};
use crossbeam_channel::{unbounded, RecvTimeoutError, Sender};
use rodio::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rodio::cpal::{
    self, BufferSize, Sample as CpalSample, SampleFormat, StreamConfig, SupportedBufferSize,
};
use rodio::dynamic_mixer::{self, DynamicMixerController};
use rodio::{Decoder, Sink, Source};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

const TICK_INTERVAL: Duration = Duration::from_millis(250);
const DEVICE_POLL_INTERVAL: Duration = Duration::from_millis(1500);
const DEVICE_RETRY_INTERVAL: Duration = Duration::from_millis(500);
const AUDIO_READ_BUFFER_BYTES: usize = 128 * 1024;
const PREFERRED_BUFFER_FRAMES: u32 = 4096; // ~85 ms @ 48 kHz / ~93 ms @ 44.1 kHz
const FALLBACK_BUFFER_FRAMES: u32 = 2048; // ~42 ms @ 48 kHz / ~46 ms @ 44.1 kHz
const DEFAULT_VOLUME: f32 = 0.85;

pub enum AudioCommand {
    Play {
        track_id: i64,
        path: PathBuf,
        duration_sec: Option<f64>,
    },
    Pause,
    Resume,
    Stop,
    SetVolume(f32),
    Seek(Duration),
    GetState(Sender<PlayerState>),
}

#[derive(Clone)]
pub struct AudioController {
    tx: Sender<AudioCommand>,
}

struct ActiveTrack {
    track_id: i64,
    path: PathBuf,
    duration_sec: f64,
    played_counted: bool,
}

#[derive(Clone, Copy)]
struct PendingResume {
    position: Duration,
    was_paused: bool,
}

impl AudioController {
    /// Spawns a dedicated OS thread that owns `rodio::OutputStream` and `rodio::Sink`.
    /// This keeps audio state off async tasks and prevents UI blocking.
    pub fn spawn(app: AppHandle, db: Arc<Database>, eq: Arc<EqShared>) -> Self {
        let (tx, rx) = unbounded::<AudioCommand>();

        thread::Builder::new()
            .name("audio-engine".to_string())
            .spawn(move || run_audio_loop(rx, app, db, eq))
            .expect("failed to spawn audio engine thread");

        Self { tx }
    }

    pub fn play(&self, track_id: i64, path: PathBuf, duration_sec: Option<f64>) -> Result<(), String> {
        self.tx
            .send(AudioCommand::Play {
                track_id,
                path,
                duration_sec,
            })
            .map_err(|_| "Аудиопоток недоступен".to_string())
    }

    pub fn pause(&self) -> Result<(), String> {
        self.tx
            .send(AudioCommand::Pause)
            .map_err(|_| "Аудиопоток недоступен".to_string())
    }

    pub fn resume(&self) -> Result<(), String> {
        self.tx
            .send(AudioCommand::Resume)
            .map_err(|_| "Аудиопоток недоступен".to_string())
    }

    pub fn stop(&self) -> Result<(), String> {
        self.tx
            .send(AudioCommand::Stop)
            .map_err(|_| "Аудиопоток недоступен".to_string())
    }

    pub fn set_volume(&self, volume: f32) -> Result<(), String> {
        self.tx
            .send(AudioCommand::SetVolume(volume))
            .map_err(|_| "Аудиопоток недоступен".to_string())
    }

    pub fn seek(&self, position: Duration) -> Result<(), String> {
        self.tx
            .send(AudioCommand::Seek(position))
            .map_err(|_| "Аудиопоток недоступен".to_string())
    }

    pub fn get_state(&self) -> Result<PlayerState, String> {
        let (reply_tx, reply_rx) = unbounded::<PlayerState>();
        self.tx
            .send(AudioCommand::GetState(reply_tx))
            .map_err(|_| "Аудиопоток недоступен".to_string())?;
        reply_rx
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| "Таймаут получения состояния плеера".to_string())
    }
}

/// Returns `true` when playback passed strictly more than 70% of track duration.
pub fn should_count_play(position_sec: f64, duration_sec: f64) -> bool {
    duration_sec > 0.0 && (position_sec / duration_sec) > 0.70
}

/// Returns `true` when user switched away before 20% of track duration (and play was not counted).
pub fn should_count_skip(position_sec: f64, duration_sec: f64, already_counted_play: bool) -> bool {
    !already_counted_play && duration_sec > 0.0 && (position_sec / duration_sec) < 0.20
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn build_state(
    active: &Option<ActiveTrack>,
    sink: &Option<Sink>,
    pending_resume: &Option<PendingResume>,
    volume: f32,
) -> PlayerState {
    match (active, sink, pending_resume) {
        (Some(track), Some(s), _) => {
            let is_paused = s.is_paused();
            let is_empty = s.empty();
            let position_sec = s.get_pos().as_secs_f64();
            let clamped_pos = if track.duration_sec > 0.0 {
                position_sec.min(track.duration_sec)
            } else {
                position_sec
            };
            PlayerState {
                track_id: Some(track.track_id),
                is_playing: !is_empty && !is_paused,
                is_paused: !is_empty && is_paused,
                position_sec: clamped_pos,
                duration_sec: track.duration_sec,
                volume,
            }
        }
        (Some(track), None, Some(resume)) => {
            let position_sec = resume.position.as_secs_f64();
            let clamped_pos = if track.duration_sec > 0.0 {
                position_sec.min(track.duration_sec)
            } else {
                position_sec
            };
            PlayerState {
                track_id: Some(track.track_id),
                is_playing: false,
                is_paused: true,
                position_sec: clamped_pos,
                duration_sec: track.duration_sec,
                volume,
            }
        }
        _ => PlayerState {
            track_id: None,
            is_playing: false,
            is_paused: false,
            position_sec: 0.0,
            duration_sec: 0.0,
            volume,
        },
    }
}

fn emit_state(
    app: &AppHandle,
    active: &Option<ActiveTrack>,
    sink: &Option<Sink>,
    pending_resume: &Option<PendingResume>,
    volume: f32,
) {
    let state = build_state(active, sink, pending_resume, volume);
    let _ = app.emit("player:state", state);
}

fn emit_error(app: &AppHandle, msg: impl Into<String>) {
    let text = msg.into();
    logger::log_error("audio", &text);
    let _ = app.emit("player:error", text);
}

fn current_default_device_name() -> Option<String> {
    cpal::default_host()
        .default_output_device()
        .and_then(|dev| dev.name().ok())
}

fn has_default_device_changed(prev: &Option<String>, next: &Option<String>) -> bool {
    prev != next
}

fn clamp_seek_position(pos: Duration, duration_sec: f64) -> Duration {
    if duration_sec > 0.0 {
        let max_secs = (duration_sec - 0.1).max(0.0);
        Duration::from_secs_f64(pos.as_secs_f64().clamp(0.0, max_secs))
    } else {
        pos
    }
}

fn open_decoded_source(path: &Path) -> Result<Decoder<BufReader<File>>, String> {
    let file = File::open(path)
        .map_err(|e| format!("Не удалось открыть файл {}: {e}", path.to_string_lossy()))?;
    let reader = BufReader::with_capacity(AUDIO_READ_BUFFER_BYTES, file);
    Decoder::new(reader)
        .map_err(|e| format!("Не удалось декодировать аудио {}: {e}", path.to_string_lossy()))
}

fn choose_buffer_sizes(supported: &SupportedBufferSize) -> Vec<BufferSize> {
    match supported {
        SupportedBufferSize::Range { min, max } => {
            let preferred = PREFERRED_BUFFER_FRAMES.clamp(*min, *max);
            let fallback = FALLBACK_BUFFER_FRAMES.clamp(*min, *max);
            let mut sizes = vec![BufferSize::Fixed(preferred)];
            if fallback != preferred {
                sizes.push(BufferSize::Fixed(fallback));
            }
            sizes.push(BufferSize::Default);
            sizes
        }
        SupportedBufferSize::Unknown => vec![
            BufferSize::Fixed(PREFERRED_BUFFER_FRAMES),
            BufferSize::Fixed(FALLBACK_BUFFER_FRAMES),
            BufferSize::Default,
        ],
    }
}

struct CustomOutputStream {
    mixer: Arc<DynamicMixerController<f32>>,
    _stream: cpal::Stream,
    errored: Arc<AtomicBool>,
    device_name: Option<String>,
}

fn build_cpal_stream(
    device: &cpal::Device,
    config: &StreamConfig,
    sample_format: SampleFormat,
    mut mixer_rx: dynamic_mixer::DynamicMixer<f32>,
    errored: Arc<AtomicBool>,
) -> Result<cpal::Stream, cpal::BuildStreamError> {
    let error_callback = move |err| {
        logger::log_warn("audio", &format!("Ошибка потока вывода cpal: {err}"));
        errored.store(true, Ordering::Release);
    };

    match sample_format {
        SampleFormat::F32 => device.build_output_stream::<f32, _, _>(
            config,
            move |data, _| {
                data.iter_mut()
                    .for_each(|d| *d = mixer_rx.next().unwrap_or(0.0f32));
            },
            error_callback,
            None,
        ),
        SampleFormat::F64 => device.build_output_stream::<f64, _, _>(
            config,
            move |data, _| {
                data.iter_mut()
                    .for_each(|d| *d = mixer_rx.next().map(CpalSample::from_sample).unwrap_or(0.0f64));
            },
            error_callback,
            None,
        ),
        SampleFormat::I8 => device.build_output_stream::<i8, _, _>(
            config,
            move |data, _| {
                data.iter_mut()
                    .for_each(|d| *d = mixer_rx.next().map(CpalSample::from_sample).unwrap_or(0i8));
            },
            error_callback,
            None,
        ),
        SampleFormat::I16 => device.build_output_stream::<i16, _, _>(
            config,
            move |data, _| {
                data.iter_mut()
                    .for_each(|d| *d = mixer_rx.next().map(CpalSample::from_sample).unwrap_or(0i16));
            },
            error_callback,
            None,
        ),
        SampleFormat::I32 => device.build_output_stream::<i32, _, _>(
            config,
            move |data, _| {
                data.iter_mut()
                    .for_each(|d| *d = mixer_rx.next().map(CpalSample::from_sample).unwrap_or(0i32));
            },
            error_callback,
            None,
        ),
        SampleFormat::I64 => device.build_output_stream::<i64, _, _>(
            config,
            move |data, _| {
                data.iter_mut()
                    .for_each(|d| *d = mixer_rx.next().map(CpalSample::from_sample).unwrap_or(0i64));
            },
            error_callback,
            None,
        ),
        SampleFormat::U8 => device.build_output_stream::<u8, _, _>(
            config,
            move |data, _| {
                data.iter_mut().for_each(|d| {
                    *d = mixer_rx
                        .next()
                        .map(CpalSample::from_sample)
                        .unwrap_or(u8::MAX / 2);
                });
            },
            error_callback,
            None,
        ),
        SampleFormat::U16 => device.build_output_stream::<u16, _, _>(
            config,
            move |data, _| {
                data.iter_mut().for_each(|d| {
                    *d = mixer_rx
                        .next()
                        .map(CpalSample::from_sample)
                        .unwrap_or(u16::MAX / 2);
                });
            },
            error_callback,
            None,
        ),
        SampleFormat::U32 => device.build_output_stream::<u32, _, _>(
            config,
            move |data, _| {
                data.iter_mut().for_each(|d| {
                    *d = mixer_rx
                        .next()
                        .map(CpalSample::from_sample)
                        .unwrap_or(u32::MAX / 2);
                });
            },
            error_callback,
            None,
        ),
        SampleFormat::U64 => device.build_output_stream::<u64, _, _>(
            config,
            move |data, _| {
                data.iter_mut().for_each(|d| {
                    *d = mixer_rx
                        .next()
                        .map(CpalSample::from_sample)
                        .unwrap_or(u64::MAX / 2);
                });
            },
            error_callback,
            None,
        ),
        _ => Err(cpal::BuildStreamError::StreamConfigNotSupported),
    }
}

impl CustomOutputStream {
    /// Opens strictly the current OS default output device with an enlarged buffer.
    /// Does NOT silently fall back to non-default devices (which breaks Bluetooth hot-swap).
    fn try_open_default() -> Result<Self, String> {
        let default_device = cpal::default_host()
            .default_output_device()
            .ok_or_else(|| "Аудиоустройство недоступно".to_string())?;
        let device_name = default_device.name().ok();
        let supported_cfg = default_device
            .default_output_config()
            .map_err(|e| format!("Конфигурация устройства {device_name:?} недоступна: {e}"))?;

        let sample_format = supported_cfg.sample_format();
        let base_cfg = supported_cfg.config();
        let mut last_err = String::from("неизвестная ошибка");

        for buf_size in choose_buffer_sizes(supported_cfg.buffer_size()) {
            let mut cfg = base_cfg.clone();
            cfg.buffer_size = buf_size;

            let (mixer, mixer_rx) = dynamic_mixer::mixer::<f32>(cfg.channels, cfg.sample_rate.0);
            let errored = Arc::new(AtomicBool::new(false));

            match build_cpal_stream(&default_device, &cfg, sample_format, mixer_rx, Arc::clone(&errored)) {
                Ok(stream) => match stream.play() {
                    Ok(()) => {
                        logger::log_info(
                            "audio",
                            &format!(
                                "Открыт аудиопоток на {:?} ({} Hz, {} ch, buffer={:?})",
                                device_name, cfg.sample_rate.0, cfg.channels, buf_size
                            ),
                        );
                        return Ok(Self {
                            mixer,
                            _stream: stream,
                            errored,
                            device_name,
                        });
                    }
                    Err(e) => {
                        last_err = format!("ошибка запуска потока ({buf_size:?}): {e}");
                    }
                },
                Err(e) => {
                    last_err = format!("ошибка создания потока ({buf_size:?}): {e}");
                }
            }
        }

        Err(format!(
            "Не удалось открыть аудиоустройство {device_name:?}: {last_err}"
        ))
    }

    fn create_sink(&self) -> Sink {
        let (sink, queue_rx) = Sink::new_idle();
        self.mixer.add(queue_rx);
        sink
    }

    fn has_error(&self) -> bool {
        self.errored.load(Ordering::Acquire)
    }
}

fn ensure_output_stream<'a>(
    output: &'a mut Option<CustomOutputStream>,
    current_device_name: &mut Option<String>,
) -> Result<&'a CustomOutputStream, String> {
    let needs_reopen = output.as_ref().map(|o| o.has_error()).unwrap_or(true);
    if needs_reopen {
        *output = None;
        let created = CustomOutputStream::try_open_default()?;
        *current_device_name = created.device_name.clone();
        *output = Some(created);
    }
    Ok(output.as_ref().expect("just initialized"))
}

fn create_sink_with_retry(
    output: &mut Option<CustomOutputStream>,
    current_device_name: &mut Option<String>,
) -> Result<Sink, String> {
    let latest_device = current_default_device_name();
    let stream_errored = output.as_ref().map(|o| o.has_error()).unwrap_or(false);
    if has_default_device_changed(current_device_name, &latest_device) || stream_errored {
        *output = None;
        *current_device_name = latest_device;
    }

    let stream = ensure_output_stream(output, current_device_name)?;
    Ok(stream.create_sink())
}

enum RestoreError {
    File(String),
}

fn restore_track_on_new_output(
    stream: &CustomOutputStream,
    track: &ActiveTrack,
    resume: PendingResume,
    volume: f32,
    eq: &Arc<EqShared>,
) -> Result<Sink, RestoreError> {
    let source = open_decoded_source(&track.path).map_err(RestoreError::File)?;
    let new_sink = stream.create_sink();
    let eq_source = EqualizerSource::new(source, Arc::clone(eq));

    // Avoid a brief 0:00 audio blip before seek completes on resumed playback
    if resume.was_paused {
        new_sink.pause();
        new_sink.set_volume(volume);
        new_sink.append(eq_source);
    } else {
        new_sink.set_volume(0.0);
        new_sink.append(eq_source);
        new_sink.play();
    }

    if resume.position > Duration::from_millis(50) {
        let target = clamp_seek_position(resume.position, track.duration_sec);
        if let Err(e) = new_sink.try_seek(target) {
            logger::log_warn(
                "audio",
                &format!(
                    "Не удалось восстановить позицию {:?} для track_id={}: {e}",
                    target, track.track_id
                ),
            );
        }
    }

    if !resume.was_paused {
        new_sink.set_volume(volume);
    }

    Ok(new_sink)
}

#[allow(clippy::too_many_arguments)]
fn check_and_hotswap_device(
    app: &AppHandle,
    output: &mut Option<CustomOutputStream>,
    sink: &mut Option<Sink>,
    active: &mut Option<ActiveTrack>,
    pending_resume: &mut Option<PendingResume>,
    current_device_name: &mut Option<String>,
    volume: f32,
    eq: &Arc<EqShared>,
) {
    let next_device = current_default_device_name();
    let changed = has_default_device_changed(current_device_name, &next_device);
    let stream_failed = output.as_ref().map(|o| o.has_error()).unwrap_or(false);
    let should_retry_resume = pending_resume.is_some() && next_device.is_some();
    if !changed && !stream_failed && !should_retry_resume {
        return;
    }

    if changed {
        logger::log_info(
            "audio",
            &format!(
                "Смена аудиоустройства вывода: {:?} -> {:?}",
                current_device_name, next_device
            ),
        );
    } else if stream_failed {
        logger::log_warn(
            "audio",
            "Обнаружена ошибка текущего потока вывода; пересоздаём поток",
        );
    }

    if let Some(prev_sink) = sink.take() {
        if active.is_some() && !prev_sink.empty() {
            *pending_resume = Some(PendingResume {
                position: prev_sink.get_pos(),
                was_paused: prev_sink.is_paused(),
            });
        }
        prev_sink.stop();
    }

    // Always drop OutputStream after Sink
    *output = None;
    *current_device_name = next_device.clone();

    if next_device.is_some() {
        match CustomOutputStream::try_open_default() {
            Ok(new_stream) => {
                *current_device_name = new_stream.device_name.clone();
                *output = Some(new_stream);
                if let (Some(track), Some(resume), Some(stream)) =
                    (active.as_ref(), *pending_resume, output.as_ref())
                {
                    match restore_track_on_new_output(stream, track, resume, volume, eq) {
                        Ok(new_sink) => {
                            *sink = Some(new_sink);
                            *pending_resume = None;
                            logger::log_info(
                                "audio",
                                &format!(
                                    "Воспроизведение восстановлено на {:?} (track_id={}, pos={:.1}s, paused={})",
                                    current_device_name,
                                    track.track_id,
                                    resume.position.as_secs_f64(),
                                    resume.was_paused
                                ),
                            );
                        }
                        Err(RestoreError::File(msg)) => {
                            // Device is healthy — clear track state so we don't loop every 500ms on a missing/corrupt file
                            *pending_resume = None;
                            *active = None;
                            emit_error(app, msg);
                        }
                    }
                }
            }
            Err(e) => {
                logger::log_warn(
                    "audio",
                    &format!("Новое аудиоустройство ещё не готово: {e}"),
                );
                *output = None;
                *current_device_name = None;
            }
        }
    }

    emit_state(app, active, sink, pending_resume, volume);
}

fn record_play_and_emit(app: &AppHandle, db: &Database, track_id: i64) {
    if let Ok((play_count, skip_count)) = db.record_track_play(track_id, now_unix_secs()) {
        logger::log_info(
            "audio",
            &format!("play_count++ для track_id={track_id} (play={play_count}, skip={skip_count})"),
        );
        let _ = app.emit(
            "player:stats_updated",
            TrackStatsPayload {
                track_id,
                play_count,
                skip_count,
            },
        );
    }
}

fn record_skip_and_emit(app: &AppHandle, db: &Database, track_id: i64) {
    if let Ok((play_count, skip_count)) = db.record_track_skip(track_id) {
        logger::log_info(
            "audio",
            &format!("skip_count++ для track_id={track_id} (play={play_count}, skip={skip_count})"),
        );
        let _ = app.emit(
            "player:stats_updated",
            TrackStatsPayload {
                track_id,
                play_count,
                skip_count,
            },
        );
    }
}

fn run_audio_loop(
    rx: crossbeam_channel::Receiver<AudioCommand>,
    app: AppHandle,
    db: Arc<Database>,
    eq: Arc<EqShared>,
) {
    let mut output: Option<CustomOutputStream> = CustomOutputStream::try_open_default().ok();
    let mut current_device_name: Option<String> = output
        .as_ref()
        .and_then(|o| o.device_name.clone())
        .or_else(current_default_device_name);
    let mut sink: Option<Sink> = None;
    let mut active: Option<ActiveTrack> = None;
    let mut pending_resume: Option<PendingResume> = None;
    let mut volume: f32 = DEFAULT_VOLUME;
    let mut last_device_check = Instant::now();

    loop {
        let stream_errored = output.as_ref().map(|o| o.has_error()).unwrap_or(false);
        let poll_interval = if pending_resume.is_some() || stream_errored {
            DEVICE_RETRY_INTERVAL
        } else {
            DEVICE_POLL_INTERVAL
        };
        if stream_errored || last_device_check.elapsed() >= poll_interval {
            last_device_check = Instant::now();
            check_and_hotswap_device(
                &app,
                &mut output,
                &mut sink,
                &mut active,
                &mut pending_resume,
                &mut current_device_name,
                volume,
                &eq,
            );
        }

        match rx.recv_timeout(TICK_INTERVAL) {
            Ok(cmd) => match cmd {
                AudioCommand::Play {
                    track_id,
                    path,
                    duration_sec: fallback_duration,
                } => {
                    // Check skip condition if switching from another active track
                    if let (Some(prev_track), Some(prev_sink)) = (&active, &sink) {
                        if prev_track.track_id != track_id && !prev_sink.empty() {
                            let pos = prev_sink.get_pos().as_secs_f64();
                            if should_count_skip(
                                pos,
                                prev_track.duration_sec,
                                prev_track.played_counted,
                            ) {
                                record_skip_and_emit(&app, &db, prev_track.track_id);
                            }
                        }
                    }

                    // Stop and drop previous sink before opening next file
                    if let Some(prev_sink) = sink.take() {
                        prev_sink.stop();
                    }
                    active = None;
                    pending_resume = None;

                    let new_sink = match create_sink_with_retry(&mut output, &mut current_device_name) {
                        Ok(s) => s,
                        Err(err) => {
                            emit_error(&app, err);
                            emit_state(&app, &active, &sink, &pending_resume, volume);
                            continue;
                        }
                    };

                    let source = match open_decoded_source(&path) {
                        Ok(s) => s,
                        Err(err) => {
                            emit_error(&app, err);
                            emit_state(&app, &active, &sink, &pending_resume, volume);
                            continue;
                        }
                    };

                    let duration_sec = source
                        .total_duration()
                        .map(|d| d.as_secs_f64())
                        .filter(|d| *d > 0.0)
                        .or_else(|| fallback_duration.filter(|d| *d > 0.0))
                        .unwrap_or(0.0);

                    let eq_source = EqualizerSource::new(source, Arc::clone(&eq));
                    new_sink.set_volume(volume);
                    new_sink.append(eq_source);
                    new_sink.play();

                    sink = Some(new_sink);
                    active = Some(ActiveTrack {
                        track_id,
                        path,
                        duration_sec,
                        played_counted: false,
                    });
                    emit_state(&app, &active, &sink, &pending_resume, volume);
                }
                AudioCommand::Pause => {
                    if let Some(s) = &sink {
                        s.pause();
                    } else if let Some(resume) = &mut pending_resume {
                        resume.was_paused = true;
                    }
                    emit_state(&app, &active, &sink, &pending_resume, volume);
                }
                AudioCommand::Resume => {
                    if let Some(s) = &sink {
                        s.play();
                    } else if let Some(resume) = &mut pending_resume {
                        resume.was_paused = false;
                        last_device_check = Instant::now() - DEVICE_POLL_INTERVAL;
                    }
                    emit_state(&app, &active, &sink, &pending_resume, volume);
                }
                AudioCommand::Stop => {
                    if let Some(s) = sink.take() {
                        s.stop();
                    }
                    active = None;
                    pending_resume = None;
                    emit_state(&app, &active, &sink, &pending_resume, volume);
                }
                AudioCommand::SetVolume(v) => {
                    volume = v.clamp(0.0, 1.0);
                    if let Some(s) = &sink {
                        s.set_volume(volume);
                    }
                    emit_state(&app, &active, &sink, &pending_resume, volume);
                }
                AudioCommand::Seek(pos) => {
                    if let (Some(track), Some(s)) = (&active, &sink) {
                        let target = clamp_seek_position(pos, track.duration_sec);
                        if let Err(e) = s.try_seek(target) {
                            emit_error(&app, format!("Перемотка не поддерживается для этого файла: {e}"));
                        }
                    } else if let (Some(track), Some(resume)) = (&active, &mut pending_resume) {
                        resume.position = clamp_seek_position(pos, track.duration_sec);
                    }
                    emit_state(&app, &active, &sink, &pending_resume, volume);
                }
                AudioCommand::GetState(reply) => {
                    let _ = reply.send(build_state(&active, &sink, &pending_resume, volume));
                }
            },
            Err(RecvTimeoutError::Timeout) => {
                let stream_errored = output.as_ref().map(|o| o.has_error()).unwrap_or(false);
                let poll_interval = if pending_resume.is_some() || stream_errored {
                    DEVICE_RETRY_INTERVAL
                } else {
                    DEVICE_POLL_INTERVAL
                };
                if stream_errored || last_device_check.elapsed() >= poll_interval {
                    last_device_check = Instant::now();
                    check_and_hotswap_device(
                        &app,
                        &mut output,
                        &mut sink,
                        &mut active,
                        &mut pending_resume,
                        &mut current_device_name,
                        volume,
                        &eq,
                    );
                }

                let mut ended_track_id: Option<i64> = None;

                if let (Some(track), Some(s)) = (&mut active, &sink) {
                    if s.empty() {
                        if !track.played_counted {
                            track.played_counted = true;
                            record_play_and_emit(&app, &db, track.track_id);
                        }
                        ended_track_id = Some(track.track_id);
                    } else if !s.is_paused() {
                        let pos = s.get_pos().as_secs_f64();
                        if !track.played_counted && should_count_play(pos, track.duration_sec) {
                            track.played_counted = true;
                            record_play_and_emit(&app, &db, track.track_id);
                        }
                        emit_state(&app, &active, &sink, &pending_resume, volume);
                    }
                }

                if let Some(track_id) = ended_track_id {
                    sink = None;
                    active = None;
                    pending_resume = None;
                    let _ = app.emit("player:ended", TrackEndedPayload { track_id });
                    emit_state(&app, &active, &sink, &pending_resume, volume);
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_threshold_requires_strictly_over_70_percent() {
        assert!(!should_count_play(70.0, 100.0));
        assert!(should_count_play(70.1, 100.0));
        assert!(should_count_play(99.0, 100.0));
        assert!(!should_count_play(10.0, 0.0));
    }

    #[test]
    fn skip_threshold_requires_under_20_percent_and_not_played() {
        assert!(should_count_skip(0.0, 100.0, false));
        assert!(should_count_skip(19.9, 100.0, false));
        assert!(!should_count_skip(20.0, 100.0, false));
        assert!(!should_count_skip(50.0, 100.0, false));
        assert!(!should_count_skip(5.0, 100.0, true));
        assert!(!should_count_skip(5.0, 0.0, false));
    }

    #[test]
    fn audio_buffer_is_at_least_64kb() {
        const {
            assert!(AUDIO_READ_BUFFER_BYTES >= 64 * 1024);
        }
    }

    #[test]
    fn open_decoded_source_returns_error_for_missing_file() {
        let missing = std::env::temp_dir().join("sonora_definitely_missing_audio_12345.mp3");
        assert!(open_decoded_source(&missing).is_err());
    }

    #[test]
    fn device_change_detection_handles_switch_unplug_and_replug() {
        let a = Some("Speakers (Realtek)".to_string());
        let b = Some("Headphones (USB)".to_string());
        assert!(has_default_device_changed(&a, &b));
        assert!(has_default_device_changed(&a, &None));
        assert!(has_default_device_changed(&None, &a));
        assert!(!has_default_device_changed(&a, &a.clone()));
        assert!(!has_default_device_changed(&None, &None));
    }

    #[test]
    fn clamp_seek_position_stays_within_bounds() {
        assert_eq!(
            clamp_seek_position(Duration::from_secs(120), 100.0),
            Duration::from_secs_f64(99.9)
        );
        assert_eq!(
            clamp_seek_position(Duration::from_secs(25), 100.0),
            Duration::from_secs(25)
        );
        assert_eq!(
            clamp_seek_position(Duration::from_secs(25), 0.0),
            Duration::from_secs(25)
        );
    }

    #[test]
    fn choose_buffer_sizes_prefers_large_fixed_then_fallbacks() {
        assert_eq!(
            choose_buffer_sizes(&SupportedBufferSize::Range {
                min: 128,
                max: 8192
            }),
            vec![
                BufferSize::Fixed(4096),
                BufferSize::Fixed(2048),
                BufferSize::Default,
            ]
        );
        assert_eq!(
            choose_buffer_sizes(&SupportedBufferSize::Range {
                min: 128,
                max: 1024
            }),
            vec![BufferSize::Fixed(1024), BufferSize::Default]
        );
        assert_eq!(
            choose_buffer_sizes(&SupportedBufferSize::Unknown),
            vec![
                BufferSize::Fixed(4096),
                BufferSize::Fixed(2048),
                BufferSize::Default,
            ]
        );
    }
}
