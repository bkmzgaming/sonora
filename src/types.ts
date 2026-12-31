export interface Track {
  id: number;
  source_type: "local" | "external";
  file_path: string | null;
  title: string;
  artist: string;
  album: string | null;
  duration_sec: number | null;
  cover_path: string | null;
  play_count: number;
  skip_count: number;
  last_played_at: number | null;
}

export interface Playlist {
  id: number;
  name: string;
  created_at: number;
  track_count: number;
}

export interface ExternalSearchLinks {
  spotify: string;
  yandex_music: string;
  youtube_music: string;
  soundcloud: string;
}

export interface Recommendation {
  id: number;
  artist: string;
  title: string;
  score: number;
  reason: string;
  match_url: string | null;
  cover_url: string | null;
  links: ExternalSearchLinks;
}

export interface RecommendationResult {
  items: Recommendation[];
  used_cache_only: boolean;
  warning: string | null;
}

export interface AppStatus {
  db_ready: boolean;
  tracks_count: number;
  covers_dir: string;
  recommendation_source: string;
  log_path: string;
}

export interface LibraryUpdatedPayload {
  added_tracks: number;
  folder: string;
}

export interface CsvImportSummary {
  playlist: Playlist;
  imported_tracks: number;
  skipped_rows: number;
}

export interface ScanSummary {
  scanned_files: number;
  added_tracks: number;
  updated_tracks: number;
  skipped_errors: number;
}

export interface PlayerState {
  track_id: number | null;
  is_playing: boolean;
  is_paused: boolean;
  position_sec: number;
  duration_sec: number;
  volume: number;
}

export interface TrackEndedPayload {
  track_id: number;
}

export interface TrackStatsPayload {
  track_id: number;
  play_count: number;
  skip_count: number;
}

export interface RecommendationUpdatedPayload {
  id: number;
  cover_url: string | null;
  match_url: string | null;
}

export interface LyricLine {
  time_ms: number;
  text: string;
}

export interface TrackLyrics {
  track_id: number;
  found: boolean;
  source: string;
  synced: LyricLine[];
  plain: string | null;
  instrumental: boolean;
}

export type EqMode = "simple" | "parametric";
export type EqFilterType = "low_shelf" | "peaking" | "high_shelf";

export interface EqBand {
  id: string;
  enabled: boolean;
  filter_type: EqFilterType;
  freq: number;
  gain_db: number;
  q: number;
}

export interface EqState {
  enabled: boolean;
  mode: EqMode;
  preamp_db: number;
  auto_preamp: boolean;
  active_preset: string | null;
  bands: EqBand[];
}
