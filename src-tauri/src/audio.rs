use crate::db::Database;
use crate::logger;
use crate::models::{PlayerState, TrackEndedPayload, TrackStatsPayload};
use crossbeam_channel::{unbounded, RecvTimeoutError, Sender};
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};
use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

const TICK_INTERVAL: Duration = Duration::from_millis(250);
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
    duration_sec: f64,
    played_counted: bool,
}

impl AudioController {
    /// Spawns a dedicated OS thread that owns `rodio::OutputStream` and `rodio::Sink`.
    /// This keeps audio state off async tasks and prevents UI blocking.
    pub fn spawn(app: AppHandle, db: Arc<Database>) -> Self {
        let (tx, rx) = unbounded::<AudioCommand>();

        thread::Builder::new()
            .name("audio-engine".to_string())
            .spawn(move || run_audio_loop(rx, app, db))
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

fn build_state(active: &Option<ActiveTrack>, sink: &Option<Sink>, volume: f32) -> PlayerState {
    match (active, sink) {
        (Some(track), Some(s)) => {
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

fn emit_state(app: &AppHandle, active: &Option<ActiveTrack>, sink: &Option<Sink>, volume: f32) {
    let state = build_state(active, sink, volume);
    let _ = app.emit("player:state", state);
}

fn emit_error(app: &AppHandle, msg: impl Into<String>) {
    let text = msg.into();
    logger::log_error("audio", &text);
    let _ = app.emit("player:error", text);
}

fn ensure_output_stream(
    output: &mut Option<(OutputStream, OutputStreamHandle)>,
) -> Result<&OutputStreamHandle, String> {
    if output.is_none() {
        let created = OutputStream::try_default()
            .map_err(|e| format!("Аудиоустройство недоступно: {e}"))?;
        *output = Some(created);
    }
    Ok(&output.as_ref().expect("just initialized").1)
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

fn run_audio_loop(rx: crossbeam_channel::Receiver<AudioCommand>, app: AppHandle, db: Arc<Database>) {
    let mut output: Option<(OutputStream, OutputStreamHandle)> = OutputStream::try_default().ok();
    let mut sink: Option<Sink> = None;
    let mut active: Option<ActiveTrack> = None;
    let mut volume: f32 = DEFAULT_VOLUME;

    loop {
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

                    let handle = match ensure_output_stream(&mut output) {
                        Ok(h) => h,
                        Err(err) => {
                            emit_error(&app, err);
                            emit_state(&app, &active, &sink, volume);
                            continue;
                        }
                    };

                    let file = match File::open(&path) {
                        Ok(f) => f,
                        Err(e) => {
                            emit_error(
                                &app,
                                format!("Не удалось открыть файл {}: {e}", path.to_string_lossy()),
                            );
                            emit_state(&app, &active, &sink, volume);
                            continue;
                        }
                    };

                    let source = match Decoder::new(BufReader::new(file)) {
                        Ok(s) => s,
                        Err(e) => {
                            emit_error(
                                &app,
                                format!("Не удалось декодировать аудио {}: {e}", path.to_string_lossy()),
                            );
                            emit_state(&app, &active, &sink, volume);
                            continue;
                        }
                    };

                    let duration_sec = source
                        .total_duration()
                        .map(|d| d.as_secs_f64())
                        .filter(|d| *d > 0.0)
                        .or_else(|| fallback_duration.filter(|d| *d > 0.0))
                        .unwrap_or(0.0);

                    let new_sink = match Sink::try_new(handle) {
                        Ok(s) => s,
                        Err(e) => {
                            emit_error(&app, format!("Не удалось создать аудиовыход: {e}"));
                            emit_state(&app, &active, &sink, volume);
                            continue;
                        }
                    };

                    new_sink.set_volume(volume);
                    new_sink.append(source);
                    new_sink.play();

                    sink = Some(new_sink);
                    active = Some(ActiveTrack {
                        track_id,
                        duration_sec,
                        played_counted: false,
                    });
                    emit_state(&app, &active, &sink, volume);
                }
                AudioCommand::Pause => {
                    if let Some(s) = &sink {
                        s.pause();
                    }
                    emit_state(&app, &active, &sink, volume);
                }
                AudioCommand::Resume => {
                    if let Some(s) = &sink {
                        s.play();
                    }
                    emit_state(&app, &active, &sink, volume);
                }
                AudioCommand::Stop => {
                    if let Some(s) = sink.take() {
                        s.stop();
                    }
                    active = None;
                    emit_state(&app, &active, &sink, volume);
                }
                AudioCommand::SetVolume(v) => {
                    volume = v.clamp(0.0, 1.0);
                    if let Some(s) = &sink {
                        s.set_volume(volume);
                    }
                    emit_state(&app, &active, &sink, volume);
                }
                AudioCommand::Seek(pos) => {
                    if let (Some(track), Some(s)) = (&active, &sink) {
                        let target = if track.duration_sec > 0.0 {
                            let max_secs = (track.duration_sec - 0.1).max(0.0);
                            Duration::from_secs_f64(pos.as_secs_f64().clamp(0.0, max_secs))
                        } else {
                            pos
                        };
                        if let Err(e) = s.try_seek(target) {
                            emit_error(&app, format!("Перемотка не поддерживается для этого файла: {e}"));
                        }
                    }
                    emit_state(&app, &active, &sink, volume);
                }
                AudioCommand::GetState(reply) => {
                    let _ = reply.send(build_state(&active, &sink, volume));
                }
            },
            Err(RecvTimeoutError::Timeout) => {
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
                        emit_state(&app, &active, &sink, volume);
                    }
                }

                if let Some(track_id) = ended_track_id {
                    sink = None;
                    active = None;
                    let _ = app.emit("player:ended", TrackEndedPayload { track_id });
                    emit_state(&app, &active, &sink, volume);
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
}
