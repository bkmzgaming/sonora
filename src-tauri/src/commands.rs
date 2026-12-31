use crate::ai_bridge;
use crate::csv_import;
use crate::eq::EqState;
use crate::logger;
use crate::models::{
    AppStatus, CsvImportSummary, PlayerState, Playlist, Recommendation, RecommendationResult,
    ScanSummary, Track, TrackLyrics,
};
use crate::scanner;
use crate::AppState;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_AI_IMPORT_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_PROMPT_SAVE_BYTES: usize = 2 * 1024 * 1024;
const EQ_PERSIST_DEBOUNCE: Duration = Duration::from_millis(400);

fn validate_prompt_save_path(path: &Path) -> Result<(), String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    match ext.as_deref() {
        Some("md") | Some("txt") => Ok(()),
        _ => Err("Промпт можно сохранять только в файлы .md или .txt".to_string()),
    }
}

fn read_bounded_utf8_file(path: &Path, max_bytes: u64, label: &str) -> Result<String, String> {
    let meta = fs::metadata(path).map_err(|e| format!("Не удалось открыть {label}: {e}"))?;
    if meta.len() > max_bytes {
        return Err(format!(
            "{label} слишком большой (максимум {} МБ)",
            (max_bytes / (1024 * 1024)).max(1)
        ));
    }

    let file = File::open(path).map_err(|e| format!("Не удалось открыть {label}: {e}"))?;
    let mut buf = Vec::with_capacity(meta.len().min(max_bytes) as usize);
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("Не удалось прочитать {label}: {e}"))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!(
            "{label} слишком большой (максимум {} МБ)",
            (max_bytes / (1024 * 1024)).max(1)
        ));
    }

    String::from_utf8(buf).map_err(|e| format!("{label} должен быть в кодировке UTF-8: {e}"))
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[tauri::command]
pub fn get_app_status(state: tauri::State<'_, AppState>) -> Result<AppStatus, String> {
    let tracks_count = state
        .db
        .count_tracks()
        .map_err(|e| format!("Database error: {e}"))?;

    Ok(AppStatus {
        db_ready: true,
        tracks_count,
        covers_dir: state.covers_dir.to_string_lossy().into_owned(),
        recommendation_source: "ListenBrainz + MusicBrainz".to_string(),
        log_path: state.log_path.to_string_lossy().into_owned(),
    })
}

#[tauri::command]
pub async fn scan_folder(
    folder_path: String,
    state: tauri::State<'_, AppState>,
) -> Result<ScanSummary, String> {
    let root = PathBuf::from(&folder_path);
    let covers_dir = state.covers_dir.clone();
    let known_artists = state.db.get_known_artists().unwrap_or_default();

    let scan_result = tokio::task::spawn_blocking(move || {
        scanner::scan_directory(&root, &covers_dir, &known_artists)
    })
    .await
    .map_err(|e| format!("Ошибка потока сканирования: {e}"))??;

    let _ = state.db.add_watched_folder(&folder_path, now_unix_secs());

    let (added_tracks, updated_tracks) = state
        .db
        .upsert_local_tracks(&scan_result.tracks)
        .map_err(|e| format!("Ошибка сохранения треков в БД: {e}"))?;

    let _ = state.db.repair_unparsed_local_tracks();
    logger::log_info(
        "scanner",
        &format!(
            "Ручное сканирование «{folder_path}»: файлов={}, добавлено={added_tracks}, обновлено={updated_tracks}, ошибок={}",
            scan_result.scanned_files, scan_result.skipped_errors
        ),
    );

    Ok(ScanSummary {
        scanned_files: scan_result.scanned_files,
        added_tracks,
        updated_tracks,
        skipped_errors: scan_result.skipped_errors,
    })
}

#[tauri::command]
pub fn get_library_tracks(state: tauri::State<'_, AppState>) -> Result<Vec<Track>, String> {
    state
        .db
        .get_local_tracks()
        .map_err(|e| format!("Ошибка чтения библиотеки: {e}"))
}

#[tauri::command]
pub fn remove_track(track_id: i64, state: tauri::State<'_, AppState>) -> Result<bool, String> {
    state
        .db
        .delete_track(track_id)
        .map_err(|e| format!("Ошибка удаления трека: {e}"))
}

#[tauri::command]
pub fn play_track(track_id: i64, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let track = state
        .db
        .get_track_by_id(track_id)
        .map_err(|e| format!("Ошибка чтения трека: {e}"))?
        .ok_or_else(|| "Трек не найден в библиотеке".to_string())?;

    if track.source_type != "local" {
        return Err("Воспроизведение доступно только для локальных треков".to_string());
    }

    let file_path = track
        .file_path
        .ok_or_else(|| "У трека отсутствует путь к файлу".to_string())?;

    state.audio.play(
        track.id,
        PathBuf::from(file_path),
        track.duration_sec.map(|s| s as f64),
    )
}

#[tauri::command]
pub fn pause_playback(state: tauri::State<'_, AppState>) -> Result<(), String> {
    state.audio.pause()
}

#[tauri::command]
pub fn resume_playback(state: tauri::State<'_, AppState>) -> Result<(), String> {
    state.audio.resume()
}

#[tauri::command]
pub fn stop_playback(state: tauri::State<'_, AppState>) -> Result<(), String> {
    state.audio.stop()
}

#[tauri::command]
pub fn set_volume(volume: f32, state: tauri::State<'_, AppState>) -> Result<(), String> {
    state.audio.set_volume(volume)
}

#[tauri::command]
pub fn seek_playback(position_sec: f64, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let clamped = if position_sec.is_finite() {
        position_sec.max(0.0)
    } else {
        0.0
    };
    state.audio.seek(Duration::from_secs_f64(clamped))
}

#[tauri::command]
pub fn get_player_state(state: tauri::State<'_, AppState>) -> Result<PlayerState, String> {
    state.audio.get_state()
}

#[tauri::command]
pub fn create_playlist(name: String, state: tauri::State<'_, AppState>) -> Result<Playlist, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Название плейлиста не может быть пустым".to_string());
    }
    state
        .db
        .create_playlist(trimmed, now_unix_secs())
        .map_err(|e| format!("Ошибка создания плейлиста: {e}"))
}

#[tauri::command]
pub fn get_playlists(state: tauri::State<'_, AppState>) -> Result<Vec<Playlist>, String> {
    state
        .db
        .get_playlists()
        .map_err(|e| format!("Ошибка загрузки плейлистов: {e}"))
}

#[tauri::command]
pub fn rename_playlist(
    playlist_id: i64,
    name: String,
    state: tauri::State<'_, AppState>,
) -> Result<bool, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Название плейлиста не может быть пустым".to_string());
    }
    state
        .db
        .rename_playlist(playlist_id, trimmed)
        .map_err(|e| format!("Ошибка переименования плейлиста: {e}"))
}

#[tauri::command]
pub fn delete_playlist(playlist_id: i64, state: tauri::State<'_, AppState>) -> Result<bool, String> {
    state
        .db
        .delete_playlist(playlist_id)
        .map_err(|e| format!("Ошибка удаления плейлиста: {e}"))
}

#[tauri::command]
pub fn add_track_to_playlist(
    playlist_id: i64,
    track_id: i64,
    state: tauri::State<'_, AppState>,
) -> Result<bool, String> {
    state
        .db
        .add_track_to_playlist(playlist_id, track_id)
        .map_err(|e| format!("Ошибка добавления трека в плейлист: {e}"))
}

#[tauri::command]
pub fn remove_track_from_playlist(
    playlist_id: i64,
    track_id: i64,
    state: tauri::State<'_, AppState>,
) -> Result<bool, String> {
    state
        .db
        .remove_track_from_playlist(playlist_id, track_id)
        .map_err(|e| format!("Ошибка удаления трека из плейлиста: {e}"))
}

#[tauri::command]
pub fn get_playlist_tracks(
    playlist_id: i64,
    state: tauri::State<'_, AppState>,
) -> Result<Vec<Track>, String> {
    state
        .db
        .get_playlist_tracks(playlist_id)
        .map_err(|e| format!("Ошибка загрузки треков плейлиста: {e}"))
}

#[tauri::command]
pub fn get_recommendations(state: tauri::State<'_, AppState>) -> Result<Vec<Recommendation>, String> {
    state
        .db
        .get_recommendations()
        .map_err(|e| format!("Ошибка загрузки рекомендаций: {e}"))
}

#[tauri::command]
pub async fn refresh_recommendations(
    playlist_id: Option<i64>,
    state: tauri::State<'_, AppState>,
) -> Result<RecommendationResult, String> {
    state
        .discovery
        .generate_recommendations(&state.db, playlist_id)
        .await
}

#[tauri::command]
pub async fn resolve_unknown_tracks(state: tauri::State<'_, AppState>) -> Result<usize, String> {
    state.discovery.resolve_unknown_tracks(&state.db).await
}

#[tauri::command]
pub async fn import_csv_playlist(
    csv_path: String,
    state: tauri::State<'_, AppState>,
) -> Result<CsvImportSummary, String> {
    let path = PathBuf::from(&csv_path);
    let parsed = tokio::task::spawn_blocking(move || csv_import::parse_csv_file(&path))
        .await
        .map_err(|e| format!("Ошибка потока импорта CSV: {e}"))??;

    let (playlist, imported_tracks) = state
        .db
        .create_playlist_from_external_tracks(
            &parsed.playlist_name,
            now_unix_secs(),
            &parsed.tracks,
        )
        .map_err(|e| format!("Ошибка сохранения плейлиста из CSV: {e}"))?;

    logger::log_info(
        "csv_import",
        &format!(
            "Импортирован плейлист «{}» из «{}»: треков={imported_tracks}, пропущено строк={}",
            playlist.name, csv_path, parsed.skipped_rows
        ),
    );

    Ok(CsvImportSummary {
        playlist,
        imported_tracks,
        skipped_rows: parsed.skipped_rows,
    })
}

#[tauri::command]
pub fn export_ai_prompt(
    playlist_id: Option<i64>,
    count: Option<usize>,
    lang: Option<String>,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    ai_bridge::build_ai_prompt(
        &state.db,
        playlist_id,
        count.unwrap_or(ai_bridge::DEFAULT_PROMPT_REC_COUNT),
        lang.as_deref(),
    )
}

#[tauri::command]
pub async fn save_ai_prompt_file(path: String, content: String) -> Result<(), String> {
    let target = PathBuf::from(&path);
    validate_prompt_save_path(&target)?;
    if content.len() > MAX_PROMPT_SAVE_BYTES {
        return Err("Размер промпта превышает допустимый лимит (2 МБ)".to_string());
    }
    tokio::task::spawn_blocking(move || fs::write(&target, content))
        .await
        .map_err(|e| format!("Ошибка потока сохранения промпта: {e}"))?
        .map_err(|e| format!("Не удалось сохранить файл промпта: {e}"))
}

#[tauri::command]
pub async fn import_ai_recommendations(
    raw_text: String,
    playlist_id: Option<i64>,
    enrich_covers: Option<bool>,
    lang: Option<String>,
    app_handle: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<RecommendationResult, String> {
    let result = ai_bridge::import_ai_recommendations_sync(
        &state.db,
        &raw_text,
        playlist_id,
        lang.as_deref(),
    )?;
    if enrich_covers.unwrap_or(true) && !result.items.is_empty() {
        ai_bridge::spawn_cover_enrichment(
            app_handle,
            Arc::clone(&state.db),
            state.discovery.clone(),
            result.items.clone(),
        );
    }
    Ok(result)
}

#[tauri::command]
pub async fn import_ai_recommendations_file(
    path: String,
    playlist_id: Option<i64>,
    enrich_covers: Option<bool>,
    lang: Option<String>,
    app_handle: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<RecommendationResult, String> {
    let file_path = PathBuf::from(&path);
    let content = tokio::task::spawn_blocking(move || {
        read_bounded_utf8_file(&file_path, MAX_AI_IMPORT_FILE_BYTES, "JSON-файл")
    })
    .await
    .map_err(|e| format!("Ошибка потока чтения файла: {e}"))??;

    let cleaned = content.trim_start_matches('\u{feff}');
    let result = ai_bridge::import_ai_recommendations_sync(
        &state.db,
        cleaned,
        playlist_id,
        lang.as_deref(),
    )?;
    if enrich_covers.unwrap_or(true) && !result.items.is_empty() {
        ai_bridge::spawn_cover_enrichment(
            app_handle,
            Arc::clone(&state.db),
            state.discovery.clone(),
            result.items.clone(),
        );
    }
    Ok(result)
}

#[tauri::command]
pub async fn get_lyrics(
    track_id: i64,
    force_refresh: Option<bool>,
    state: tauri::State<'_, AppState>,
) -> Result<TrackLyrics, String> {
    state
        .lyrics
        .get_lyrics(&state.db, track_id, force_refresh.unwrap_or(false))
        .await
}

#[tauri::command]
pub async fn import_lrc_file(
    track_id: i64,
    path: String,
    state: tauri::State<'_, AppState>,
) -> Result<TrackLyrics, String> {
    let db = Arc::clone(&state.db);
    let lyrics = state.lyrics.clone();
    let file_path = PathBuf::from(&path);
    tokio::task::spawn_blocking(move || lyrics.import_lrc_file(&db, track_id, &file_path))
        .await
        .map_err(|e| format!("Ошибка потока импорта .lrc: {e}"))?
}

fn persist_eq_state(db: &crate::db::Database, eq_state: &EqState) -> Result<(), String> {
    let json = serde_json::to_string(eq_state)
        .map_err(|e| format!("Ошибка сериализации эквалайзера: {e}"))?;
    db.set_setting("eq_state", &json)
        .map_err(|e| format!("Ошибка сохранения настроек эквалайзера: {e}"))
}

#[tauri::command]
pub fn get_eq_state(state: tauri::State<'_, AppState>) -> EqState {
    state.eq.get()
}

#[tauri::command]
pub async fn set_eq_state(
    eq_state: EqState,
    state: tauri::State<'_, AppState>,
) -> Result<EqState, String> {
    let applied = state.eq.set(eq_state);
    let seq = state.eq_persist_seq.fetch_add(1, Ordering::AcqRel) + 1;
    let persist_seq = Arc::clone(&state.eq_persist_seq);
    let eq_shared = Arc::clone(&state.eq);
    let db = Arc::clone(&state.db);

    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(EQ_PERSIST_DEBOUNCE).await;
        if persist_seq.load(Ordering::Acquire) != seq {
            return;
        }
        let latest = eq_shared.get();
        let res = tokio::task::spawn_blocking(move || persist_eq_state(&db, &latest)).await;
        match res {
            Ok(Ok(())) => {}
            Ok(Err(e)) => logger::log_warn("eq", &format!("Ошибка сохранения eq_state: {e}")),
            Err(e) => logger::log_warn("eq", &format!("Ошибка потока сохранения eq_state: {e}")),
        }
    });

    Ok(applied)
}

#[tauri::command]
pub async fn reset_eq(state: tauri::State<'_, AppState>) -> Result<EqState, String> {
    let applied = state.eq.reset();
    state.eq_persist_seq.fetch_add(1, Ordering::AcqRel);
    let to_save = applied.clone();
    let db = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || persist_eq_state(&db, &to_save))
        .await
        .map_err(|e| format!("Ошибка потока сохранения эквалайзера: {e}"))??;
    Ok(applied)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_prompt_save_path_allows_only_md_and_txt() {
        assert!(validate_prompt_save_path(Path::new("prompt.md")).is_ok());
        assert!(validate_prompt_save_path(Path::new("prompt.MD")).is_ok());
        assert!(validate_prompt_save_path(Path::new("prompt.txt")).is_ok());
        assert!(validate_prompt_save_path(Path::new("script.ps1")).is_err());
        assert!(validate_prompt_save_path(Path::new("evil.exe")).is_err());
        assert!(validate_prompt_save_path(Path::new("no_ext")).is_err());
    }

    #[test]
    fn read_bounded_utf8_file_enforces_limit() {
        let dir = std::env::temp_dir().join(format!("sonora_cmd_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let small = dir.join("ok.json");
        let big = dir.join("big.json");
        fs::write(&small, b"{\"ok\":true}").expect("write small");
        fs::write(&big, vec![b'a'; 128]).expect("write big");

        assert_eq!(
            read_bounded_utf8_file(&small, 64, "JSON-файл").expect("read ok"),
            "{\"ok\":true}"
        );
        assert!(read_bounded_utf8_file(&big, 64, "JSON-файл").is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
