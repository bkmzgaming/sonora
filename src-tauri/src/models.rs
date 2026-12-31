use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    pub id: i64,
    pub source_type: String,
    pub file_path: Option<String>,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_sec: Option<i64>,
    pub cover_path: Option<String>,
    pub play_count: i64,
    pub skip_count: i64,
    pub last_played_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    pub created_at: i64,
    pub track_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExternalSearchLinks {
    pub spotify: String,
    pub yandex_music: String,
    pub youtube_music: String,
    pub soundcloud: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recommendation {
    pub id: i64,
    pub artist: String,
    pub title: String,
    pub score: f64,
    pub reason: String,
    pub match_url: Option<String>,
    pub cover_url: Option<String>,
    pub links: ExternalSearchLinks,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecommendationResult {
    pub items: Vec<Recommendation>,
    pub used_cache_only: bool,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppStatus {
    pub db_ready: bool,
    pub tracks_count: i64,
    pub covers_dir: String,
    pub recommendation_source: String,
    pub log_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryUpdatedPayload {
    pub added_tracks: usize,
    pub folder: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CsvImportSummary {
    pub playlist: Playlist,
    pub imported_tracks: usize,
    pub skipped_rows: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanSummary {
    pub scanned_files: usize,
    pub added_tracks: usize,
    pub updated_tracks: usize,
    pub skipped_errors: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerState {
    pub track_id: Option<i64>,
    pub is_playing: bool,
    pub is_paused: bool,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub volume: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackEndedPayload {
    pub track_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackStatsPayload {
    pub track_id: i64,
    pub play_count: i64,
    pub skip_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecommendationUpdatedPayload {
    pub id: i64,
    pub cover_url: Option<String>,
    pub match_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LyricLine {
    pub time_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackLyrics {
    pub track_id: i64,
    pub found: bool,
    pub source: String,
    pub synced: Vec<LyricLine>,
    pub plain: Option<String>,
    pub instrumental: bool,
}
