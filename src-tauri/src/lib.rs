mod ai_bridge;
mod audio;
mod cleaner;
mod commands;
mod csv_import;
mod db;
mod eq;
mod listenbrainz;
mod logger;
mod lyrics;
mod models;
mod scanner;

use audio::AudioController;
use db::Database;
use eq::{EqShared, EqState};
use listenbrainz::ListenBrainzClient;
use lyrics::LyricsClient;
use models::LibraryUpdatedPayload;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

const WATCHER_INITIAL_DELAY: Duration = Duration::from_secs(3);
const WATCHER_POLL_INTERVAL: Duration = Duration::from_secs(15);

pub struct AppState {
    pub db: Arc<Database>,
    pub audio: AudioController,
    pub eq: Arc<EqShared>,
    pub eq_persist_seq: Arc<AtomicU64>,
    pub discovery: ListenBrainzClient,
    pub lyrics: LyricsClient,
    pub covers_dir: PathBuf,
    pub log_path: PathBuf,
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn spawn_folder_watcher(app_handle: AppHandle, db: Arc<Database>, covers_dir: PathBuf) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(WATCHER_INITIAL_DELAY).await;

        loop {
            let folders = match db.get_watched_folders() {
                Ok(f) => f,
                Err(e) => {
                    logger::log_warn("watcher", &format!("Ошибка чтения watched_folders: {e}"));
                    tokio::time::sleep(WATCHER_POLL_INTERVAL).await;
                    continue;
                }
            };

            if !folders.is_empty() {
                let existing_paths = db.get_local_file_paths().unwrap_or_default();
                let known_artists = db.get_known_artists().unwrap_or_default();

                for folder in folders {
                    let root = PathBuf::from(&folder);
                    if !Path::new(&root).is_dir() {
                        continue;
                    }

                    let covers_clone = covers_dir.clone();
                    let existing_clone = existing_paths.clone();
                    let artists_clone = known_artists.clone();

                    let scan_res = tokio::task::spawn_blocking(move || {
                        scanner::scan_directory_for_new_files(
                            &root,
                            &covers_clone,
                            &existing_clone,
                            &artists_clone,
                        )
                    })
                    .await;

                    if let Ok(Ok(result)) = scan_res {
                        if !result.tracks.is_empty() {
                            match db.upsert_local_tracks(&result.tracks) {
                                Ok((added, _)) if added > 0 => {
                                    let _ = db.repair_unparsed_local_tracks();
                                    logger::log_info(
                                        "watcher",
                                        &format!(
                                            "Автоматически добавлены новые треки (+{added}) из «{folder}»"
                                        ),
                                    );
                                    let _ = app_handle.emit(
                                        "library:updated",
                                        LibraryUpdatedPayload {
                                            added_tracks: added,
                                            folder,
                                        },
                                    );
                                }
                                Ok(_) => {}
                                Err(e) => {
                                    logger::log_error(
                                        "watcher",
                                        &format!("Ошибка сохранения новых треков: {e}"),
                                    );
                                }
                            }
                        }
                    }
                }
            }

            tokio::time::sleep(WATCHER_POLL_INTERVAL).await;
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_data_dir()
                .map_err(|e| format!("Failed to resolve app_data_dir: {e}"))?;
            let app_cache_dir = app
                .path()
                .app_cache_dir()
                .map_err(|e| format!("Failed to resolve app_cache_dir: {e}"))?;

            let covers_dir = app_cache_dir.join("covers");
            fs::create_dir_all(&app_data_dir)?;
            fs::create_dir_all(&covers_dir)?;

            let log_path = logger::init(&app_data_dir);

            let db_path = app_data_dir.join("library.db");
            let database = Arc::new(
                Database::open(&db_path)
                    .map_err(|e| format!("Failed to initialize SQLite database: {e}"))?,
            );

            match database.repair_unparsed_local_tracks() {
                Ok(count) if count > 0 => {
                    logger::log_info("app", &format!("Автоматически исправлено треков: {count}"));
                }
                Err(e) => {
                    logger::log_warn("app", &format!("Ошибка автоисправления треков: {e}"));
                }
                _ => {}
            }

            if let Ok(seeded) = database.seed_watched_folders_from_existing_tracks(now_unix_secs()) {
                if seeded > 0 {
                    logger::log_info(
                        "watcher",
                        &format!("Добавлены отслеживаемые папки из библиотеки: {seeded}"),
                    );
                }
            }

            let watched = database.get_watched_folders().unwrap_or_default();
            logger::log_info(
                "app",
                &format!("БД: {} | Отслеживаемых папок: {}", db_path.to_string_lossy(), watched.len()),
            );

            let initial_eq = database
                .get_setting("eq_state")
                .ok()
                .flatten()
                .and_then(|raw| serde_json::from_str::<EqState>(&raw).ok())
                .unwrap_or_else(EqState::default_flat);
            let eq = Arc::new(EqShared::new(initial_eq));

            let audio = AudioController::spawn(app.handle().clone(), Arc::clone(&database), Arc::clone(&eq));
            let discovery = ListenBrainzClient::new();
            let lyrics = LyricsClient::new();

            spawn_folder_watcher(app.handle().clone(), Arc::clone(&database), covers_dir.clone());

            app.manage(AppState {
                db: database,
                audio,
                eq,
                eq_persist_seq: Arc::new(AtomicU64::new(0)),
                discovery,
                lyrics,
                covers_dir,
                log_path,
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_status,
            commands::scan_folder,
            commands::get_library_tracks,
            commands::remove_track,
            commands::play_track,
            commands::pause_playback,
            commands::resume_playback,
            commands::stop_playback,
            commands::set_volume,
            commands::seek_playback,
            commands::get_player_state,
            commands::create_playlist,
            commands::get_playlists,
            commands::rename_playlist,
            commands::delete_playlist,
            commands::add_track_to_playlist,
            commands::remove_track_from_playlist,
            commands::get_playlist_tracks,
            commands::get_recommendations,
            commands::refresh_recommendations,
            commands::resolve_unknown_tracks,
            commands::import_csv_playlist,
            commands::export_ai_prompt,
            commands::save_ai_prompt_file,
            commands::import_ai_recommendations,
            commands::import_ai_recommendations_file,
            commands::get_lyrics,
            commands::import_lrc_file,
            commands::get_eq_state,
            commands::set_eq_state,
            commands::reset_eq,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
