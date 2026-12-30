import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import type {
  AppStatus,
  CsvImportSummary,
  LibraryUpdatedPayload,
  PlayerState,
  Playlist,
  Recommendation,
  RecommendationResult,
  ScanSummary,
  Track,
  TrackEndedPayload,
  TrackStatsPayload,
} from "./types";

export function getAppStatus(): Promise<AppStatus> {
  return invoke<AppStatus>("get_app_status");
}

export function scanFolder(folderPath: string): Promise<ScanSummary> {
  return invoke<ScanSummary>("scan_folder", { folderPath });
}

export function getLibraryTracks(): Promise<Track[]> {
  return invoke<Track[]>("get_library_tracks");
}

export function removeTrack(trackId: number): Promise<boolean> {
  return invoke<boolean>("remove_track", { trackId });
}

export function playTrack(trackId: number): Promise<void> {
  return invoke<void>("play_track", { trackId });
}

export function pausePlayback(): Promise<void> {
  return invoke<void>("pause_playback");
}

export function resumePlayback(): Promise<void> {
  return invoke<void>("resume_playback");
}

export function stopPlayback(): Promise<void> {
  return invoke<void>("stop_playback");
}

export function setVolume(volume: number): Promise<void> {
  return invoke<void>("set_volume", { volume });
}

export function seekPlayback(positionSec: number): Promise<void> {
  return invoke<void>("seek_playback", { positionSec });
}

export function getPlayerState(): Promise<PlayerState> {
  return invoke<PlayerState>("get_player_state");
}

export function createPlaylist(name: string): Promise<Playlist> {
  return invoke<Playlist>("create_playlist", { name });
}

export function getPlaylists(): Promise<Playlist[]> {
  return invoke<Playlist[]>("get_playlists");
}

export function renamePlaylist(playlistId: number, name: string): Promise<boolean> {
  return invoke<boolean>("rename_playlist", { playlistId, name });
}

export function deletePlaylist(playlistId: number): Promise<boolean> {
  return invoke<boolean>("delete_playlist", { playlistId });
}

export function addTrackToPlaylist(
  playlistId: number,
  trackId: number,
): Promise<boolean> {
  return invoke<boolean>("add_track_to_playlist", { playlistId, trackId });
}

export function removeTrackFromPlaylist(
  playlistId: number,
  trackId: number,
): Promise<boolean> {
  return invoke<boolean>("remove_track_from_playlist", { playlistId, trackId });
}

export function getPlaylistTracks(playlistId: number): Promise<Track[]> {
  return invoke<Track[]>("get_playlist_tracks", { playlistId });
}

export function getRecommendations(): Promise<Recommendation[]> {
  return invoke<Recommendation[]>("get_recommendations");
}

export function refreshRecommendations(
  playlistId: number | null,
): Promise<RecommendationResult> {
  return invoke<RecommendationResult>("refresh_recommendations", { playlistId });
}

export function resolveUnknownTracks(): Promise<number> {
  return invoke<number>("resolve_unknown_tracks");
}

export function importCsvPlaylist(csvPath: string): Promise<CsvImportSummary> {
  return invoke<CsvImportSummary>("import_csv_playlist", { csvPath });
}

export async function pickCsvFile(): Promise<string | null> {
  const selected = await open({
    directory: false,
    multiple: false,
    title: "Выберите CSV-файл с треками",
    filters: [{ name: "CSV таблицы", extensions: ["csv"] }],
  });
  return typeof selected === "string" ? selected : null;
}

export function openExternalUrl(url: string): Promise<void> {
  return openUrl(url);
}

export function onPlayerState(
  handler: (state: PlayerState) => void,
): Promise<UnlistenFn> {
  return listen<PlayerState>("player:state", (e) => handler(e.payload));
}

export function onTrackEnded(
  handler: (payload: TrackEndedPayload) => void,
): Promise<UnlistenFn> {
  return listen<TrackEndedPayload>("player:ended", (e) => handler(e.payload));
}

export function onTrackStatsUpdated(
  handler: (payload: TrackStatsPayload) => void,
): Promise<UnlistenFn> {
  return listen<TrackStatsPayload>("player:stats_updated", (e) =>
    handler(e.payload),
  );
}

export function onPlayerError(
  handler: (message: string) => void,
): Promise<UnlistenFn> {
  return listen<string>("player:error", (e) => handler(e.payload));
}

export function onLibraryUpdated(
  handler: (payload: LibraryUpdatedPayload) => void,
): Promise<UnlistenFn> {
  return listen<LibraryUpdatedPayload>("library:updated", (e) =>
    handler(e.payload),
  );
}

export async function pickMusicFolder(): Promise<string | null> {
  const selected = await open({
    directory: true,
    multiple: false,
    title: "Выберите папку с музыкой",
  });
  return typeof selected === "string" ? selected : null;
}

export function getCoverUrl(coverPath: string | null): string | null {
  if (!coverPath) return null;
  return convertFileSrc(coverPath);
}
