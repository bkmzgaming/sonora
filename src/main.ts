import {
  addTrackToPlaylist,
  createPlaylist,
  deletePlaylist,
  exportAiPrompt,
  getAppStatus,
  getCoverUrl,
  getEqState,
  getLibraryTracks,
  getLyrics,
  getPlayerState,
  getPlaylistTracks,
  getPlaylists,
  getRecommendations,
  importAiRecommendations,
  importAiRecommendationsFile,
  importCsvPlaylist,
  importLrcFile,
  onLibraryUpdated,
  onPlayerError,
  onPlayerState,
  onRecommendationsUpdated,
  onTrackEnded,
  onTrackStatsUpdated,
  openExternalUrl,
  pausePlayback,
  pickAiJsonFile,
  pickCsvFile,
  pickLrcFile,
  pickMusicFolder,
  pickSavePromptFile,
  playTrack,
  refreshRecommendations,
  removeTrack,
  removeTrackFromPlaylist,
  renamePlaylist,
  resetEq,
  resolveUnknownTracks,
  resumePlayback,
  saveAiPromptFile,
  scanFolder,
  seekPlayback,
  setEqState,
  setVolume,
  stopPlayback,
} from "./api";
import { formatArtistDisplay, getLang, t, toggleLang } from "./i18n";
import { PlaybackQueue } from "./queue";
import type {
  AppStatus,
  EqBand,
  EqFilterType,
  EqMode,
  EqState,
  PlayerState,
  Playlist,
  Recommendation,
  Track,
  TrackLyrics,
} from "./types";
import "./styles.css";

type TabId = "library" | "playlists" | "recommendations";
type PlaybackContext =
  | { kind: "library" }
  | { kind: "playlist"; playlistId: number };

interface UiState {
  activeTab: TabId;
  status: AppStatus | null;
  tracks: Track[];
  playlists: Playlist[];
  selectedPlaylistId: number | null;
  selectedPlaylistTracks: Track[];
  recommendations: Recommendation[];
  selectedRecId: number | null;
  openPlaylistMenuTrackId: number | null;
  recSourcePlaylistId: number | null;
  recWarning: string | null;
  isRefreshingRecs: boolean;
  searchQuery: string;
  isScanning: boolean;
  isResolvingTags: boolean;
  isImportingCsv: boolean;
  notice: { text: string; kind: "info" | "success" | "error" | "warn" } | null;
  player: PlayerState;
  playbackContext: PlaybackContext;
  isSeeking: boolean;
  lastNonZeroVolume: number;
  aiModal: "export" | "import" | null;
  aiPromptText: string;
  aiPromptCount: number;
  aiImportText: string;
  aiEnrichCovers: boolean;
  isAiBusy: boolean;
  isLyricsOpen: boolean;
  lyricsTrackId: number | null;
  lyricsData: TrackLyrics | null;
  isLoadingLyrics: boolean;
  lyricsError: string | null;
  activeLyricIndex: number;
  eqState: EqState | null;
  isEqOpen: boolean;
}

const state: UiState = {
  activeTab: "library",
  status: null,
  tracks: [],
  playlists: [],
  selectedPlaylistId: null,
  selectedPlaylistTracks: [],
  recommendations: [],
  selectedRecId: null,
  openPlaylistMenuTrackId: null,
  recSourcePlaylistId: null,
  recWarning: null,
  isRefreshingRecs: false,
  searchQuery: "",
  isScanning: false,
  isResolvingTags: false,
  isImportingCsv: false,
  notice: null,
  player: {
    track_id: null,
    is_playing: false,
    is_paused: false,
    position_sec: 0,
    duration_sec: 0,
    volume: 0.85,
  },
  playbackContext: { kind: "library" },
  isSeeking: false,
  lastNonZeroVolume: 0.85,
  aiModal: null,
  aiPromptText: "",
  aiPromptCount: 20,
  aiImportText: "",
  aiEnrichCovers: true,
  isAiBusy: false,
  isLyricsOpen: false,
  lyricsTrackId: null,
  lyricsData: null,
  isLoadingLyrics: false,
  lyricsError: null,
  activeLyricIndex: -1,
  eqState: null,
  isEqOpen: false,
};

let aiPromptDebounceTimer: number | null = null;
let aiPromptRequestSeq = 0;
let lyricsRequestSeq = 0;
let lyricsUserScrollUntil = 0;
let lyricsProgrammaticScrollUntil = 0;
const LYRICS_MANUAL_SCROLL_PAUSE_MS = 3000;
const VOLUME_STORAGE_KEY = "sonora_volume";
let eqSyncTimer: number | null = null;

interface PlayerBarCache {
  trackKey: string | null;
  isPlaying: boolean | null;
  lang: string | null;
  volBucket: number | null;
  volPct: number | null;
  shuffle: boolean | null;
  repeat: string | null;
}

const playerBarCache: PlayerBarCache = {
  trackKey: null,
  isPlaying: null,
  lang: null,
  volBucket: null,
  volPct: null,
  shuffle: null,
  repeat: null,
};

function resetPlayerBarCache(): void {
  playerBarCache.trackKey = null;
  playerBarCache.isPlaying = null;
  playerBarCache.lang = null;
  playerBarCache.volBucket = null;
  playerBarCache.volPct = null;
  playerBarCache.shuffle = null;
  playerBarCache.repeat = null;
}

function loadSavedVolume(): number | null {
  try {
    const raw = localStorage.getItem(VOLUME_STORAGE_KEY);
    if (raw === null) return null;
    const val = Number(raw);
    if (!Number.isFinite(val)) return null;
    return Math.max(0, Math.min(1, val));
  } catch {
    return null;
  }
}

function saveVolume(vol: number): void {
  try {
    const clamped = Math.max(0, Math.min(1, vol));
    localStorage.setItem(VOLUME_STORAGE_KEY, String(clamped));
  } catch {
    // Ignore storage errors
  }
}

function getVolumeBucket(volume: number): number {
  if (volume <= 0.001) return 0;
  if (volume < 0.5) return 1;
  return 2;
}
const playbackQueue = new PlaybackQueue();
let pendingRepeatTrackId: number | null = null;
let pendingRepeatUntil = 0;

const EQ_SIMPLE_FREQS = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
const EQ_MAX_BANDS = 16;
const EQ_PRESETS: Record<string, number[]> = {
  flat: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
  rock: [4, 3, 1.5, -1, -2, 0.5, 2.5, 3.5, 4, 3],
  electronic: [5, 4, 1.5, -1, -1.5, 0, 2, 3.5, 4.5, 5],
  bass_boost: [6.5, 5.5, 4, 2, 0, 0, 0, 0, 0, 0],
  vocal: [-2, -2, -1, 1, 3.5, 4, 3, 1.5, 0.5, -1],
};

const ICON_EQ = `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><line x1="6" y1="20" x2="6" y2="14"/><line x1="6" y1="10" x2="6" y2="4"/><line x1="12" y1="20" x2="12" y2="10"/><line x1="12" y1="6" x2="12" y2="4"/><line x1="18" y1="20" x2="18" y2="16"/><line x1="18" y1="12" x2="18" y2="4"/><circle cx="6" cy="12" r="2"/><circle cx="12" cy="8" r="2"/><circle cx="18" cy="14" r="2"/></svg>`;

const ICON_LYRICS = `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 6h16"/><path d="M4 12h10"/><path d="M4 18h7"/><path d="M19 11v7a2 2 0 1 1-2-2h2"/></svg>`;

const ICON_PREV = `<svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M6 5h2v14H6V5zm3.5 7 9.5 6.5V5.5L9.5 12z"/></svg>`;
const ICON_PLAY = `<svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M8 5.14v13.72a.75.75 0 0 0 1.14.64l11.1-6.86a.75.75 0 0 0 0-1.28L9.14 4.5A.75.75 0 0 0 8 5.14z"/></svg>`;
const ICON_PAUSE = `<svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M7 5a1 1 0 0 1 1-1h2.5a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H8a1 1 0 0 1-1-1V5zm5.5 0a1 1 0 0 1 1-1H16a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1h-2.5a1 1 0 0 1-1-1V5z"/></svg>`;
const ICON_NEXT = `<svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M16 5h2v14h-2V5zM5 5.5v13L14.5 12 5 5.5z"/></svg>`;
const ICON_SHUFFLE = `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="16 3 21 3 21 8"/><line x1="4" y1="20" x2="21" y2="3"/><polyline points="21 16 21 21 16 21"/><line x1="15" y1="15" x2="21" y2="21"/><line x1="4" y1="4" x2="9" y2="9"/></svg>`;
const ICON_REPEAT = `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="17 2 21 6 17 10"/><path d="M3 11V9a4 4 0 0 1 4-4h14"/><polyline points="7 22 3 18 7 14"/><path d="M21 13v2a4 4 0 0 1-4 4H3"/></svg>`;
const ICON_REPEAT_ONE = `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="17 2 21 6 17 10"/><path d="M3 11V9a4 4 0 0 1 4-4h14"/><polyline points="7 22 3 18 7 14"/><path d="M21 13v2a4 4 0 0 1-4 4H3"/><path d="M10.8 10.6 12.2 9.5v5" stroke-width="1.9"/></svg>`;

function renderVolumeIcon(volume: number): string {
  if (volume <= 0.001) {
    return `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M11 5 6 9H3v6h3l5 4V5z"/><path d="m22 9-6 6"/><path d="m16 9 6 6"/></svg>`;
  }
  if (volume < 0.5) {
    return `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M11 5 6 9H3v6h3l5 4V5z"/><path d="M15.54 8.46a5 5 0 0 1 0 7.07"/></svg>`;
  }
  return `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M11 5 6 9H3v6h3l5 4V5z"/><path d="M15.54 8.46a5 5 0 0 1 0 7.07"/><path d="M19.07 4.93a10 10 0 0 1 0 14.14"/></svg>`;
}

function escapeHtml(value: string): string {
  return value
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function formatDuration(sec: number | null): string {
  if (sec === null || !Number.isFinite(sec) || sec <= 0) {
    return "0:00";
  }
  const total = Math.floor(sec);
  const mins = Math.floor(total / 60);
  const rem = total % 60;
  return `${mins}:${String(rem).padStart(2, "0")}`;
}

function getFilteredTracks(): Track[] {
  const q = state.searchQuery.trim().toLowerCase();
  if (!q) return state.tracks;
  return state.tracks.filter(
    (t) =>
      t.title.toLowerCase().includes(q) ||
      t.artist.toLowerCase().includes(q) ||
      (t.album && t.album.toLowerCase().includes(q)),
  );
}

function getCurrentQueue(): Track[] {
  if (
    state.playbackContext.kind === "playlist" &&
    state.playbackContext.playlistId === state.selectedPlaylistId
  ) {
    return state.selectedPlaylistTracks.filter((t) => t.source_type === "local");
  }
  return getFilteredTracks();
}

function getActiveTrack(): Track | null {
  if (state.player.track_id === null) return null;
  return (
    state.tracks.find((t) => t.id === state.player.track_id) ??
    state.selectedPlaylistTracks.find((t) => t.id === state.player.track_id) ??
    null
  );
}

function showNotice(
  text: string,
  kind: "info" | "success" | "error" | "warn",
): void {
  state.notice = { text, kind };
  renderNotice();
}

function buildShell(): void {
  const root = document.getElementById("app");
  if (!root) return;
  resetPlayerBarCache();

  root.innerHTML = `
    <div class="app-shell">
      <header class="topbar">
        <div class="brand">
          <svg class="brand-logo" viewBox="0 0 24 24" fill="none" aria-hidden="true">
            <rect x="1" y="1" width="22" height="22" rx="5.5" fill="#1c1c20" stroke="rgba(255,255,255,0.14)" stroke-width="1"/>
            <rect x="5.4" y="9.5" width="1.7" height="5" rx="0.85" fill="#f5f5f5" opacity="0.78"/>
            <rect x="8.3" y="6.8" width="1.7" height="10.4" rx="0.85" fill="#f5f5f5" opacity="0.92"/>
            <rect x="11.15" y="4.5" width="1.7" height="15" rx="0.85" fill="#f5f5f5"/>
            <rect x="14" y="7" width="1.7" height="10" rx="0.85" fill="#f5f5f5" opacity="0.92"/>
            <rect x="16.9" y="9" width="1.7" height="6" rx="0.85" fill="#f5f5f5" opacity="0.78"/>
          </svg>
          <h1>Sonora</h1>
        </div>
        <div class="topbar-right">
          <nav class="tabs" aria-label="${escapeHtml(t("tabs.ariaLabel"))}">
            <button class="tab-btn active" data-tab="library">${escapeHtml(t("tabs.library"))}</button>
            <button class="tab-btn" data-tab="playlists">${escapeHtml(t("tabs.playlists"))}</button>
            <button class="tab-btn" data-tab="recommendations">${escapeHtml(t("tabs.recommendations"))}</button>
          </nav>
          <span class="topbar-divider" aria-hidden="true"></span>
          <button id="lang-toggle-btn" class="lang-toggle" type="button" title="${escapeHtml(t("lang.toggleTooltip"))}">
            <span class="lang-opt" data-lang="ru">RU</span>
            <span class="lang-sep">/</span>
            <span class="lang-opt" data-lang="en">EN</span>
          </button>
        </div>
      </header>
      <div id="notice-host"></div>
      <div class="workspace-body">
        <main id="content" class="content"></main>
        <aside id="lyrics-panel" class="lyrics-panel" aria-label="${escapeHtml(t("lyrics.panelAria"))}" hidden></aside>
      </div>
      <footer class="player-bar">
        <div id="player-track-info" class="player-track-info">
          <div class="player-cover-placeholder" aria-hidden="true">♪</div>
          <div class="player-meta">
            <div class="player-title">${escapeHtml(t("player.nothingPlaying"))}</div>
            <div class="player-artist">${escapeHtml(t("player.selectTrack"))}</div>
          </div>
        </div>
        <div class="player-center">
          <div class="player-controls">
            <button id="shuffle-btn" class="btn-ctrl mode-btn" type="button" title="${escapeHtml(t("player.shuffle"))}" aria-label="${escapeHtml(t("player.shuffle"))}" aria-pressed="false">${ICON_SHUFFLE}</button>
            <button id="prev-btn" class="btn-ctrl" type="button" title="${escapeHtml(t("player.prev"))}" aria-label="${escapeHtml(t("player.prev"))}">${ICON_PREV}</button>
            <button id="play-pause-btn" class="btn-ctrl primary" type="button" title="${escapeHtml(t("player.play"))}" aria-label="${escapeHtml(t("player.play"))}">${ICON_PLAY}</button>
            <button id="next-btn" class="btn-ctrl" type="button" title="${escapeHtml(t("player.next"))}" aria-label="${escapeHtml(t("player.next"))}">${ICON_NEXT}</button>
            <button id="repeat-btn" class="btn-ctrl mode-btn" type="button" title="${escapeHtml(t("player.repeatOff"))}" aria-label="${escapeHtml(t("player.repeatOff"))}">${ICON_REPEAT}</button>
          </div>
          <div class="player-seek-row">
            <span id="player-pos" class="time-label left">0:00</span>
            <input
              id="seek-slider"
              class="range-slider seek"
              type="range"
              min="0"
              max="0"
              step="0.5"
              value="0"
            />
            <span id="player-dur" class="time-label right">0:00</span>
          </div>
        </div>
        <div class="player-volume">
          <button id="eq-toggle-btn" class="btn-ctrl eq-toggle-btn" title="${escapeHtml(t("eq.toggleTooltip"))}" aria-label="${escapeHtml(t("eq.toggleTooltip"))}">${ICON_EQ}</button>
          <button id="lyrics-toggle-btn" class="btn-ctrl lyrics-toggle-btn" title="${escapeHtml(t("lyrics.toggleTooltip"))}" aria-label="${escapeHtml(t("lyrics.toggleTooltip"))}">${ICON_LYRICS}</button>
          <button id="volume-mute-btn" class="btn-ctrl volume-btn" title="${escapeHtml(t("player.muteTooltip", { pct: 85 }))}" aria-label="${escapeHtml(t("player.volumeAria"))}">${renderVolumeIcon(0.85)}</button>
          <input
            id="volume-slider"
            class="range-slider volume"
            type="range"
            min="0"
            max="1"
            step="0.01"
            value="0.85"
            title="${escapeHtml(t("player.volumeTooltip", { pct: 85 }))}"
          />
        </div>
      </footer>
      <div id="eq-host"></div>
      <div id="modal-host"></div>
    </div>
  `;

  root.querySelectorAll<HTMLButtonElement>(".tab-btn[data-tab]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const tab = btn.dataset.tab as TabId;
      state.activeTab = tab;
      renderHeader();
      renderActiveTab();
    });
  });

  document.getElementById("lang-toggle-btn")?.addEventListener("click", () => {
    handleLanguageToggle();
  });

  document.getElementById("eq-toggle-btn")?.addEventListener("click", () => {
    state.isEqOpen = !state.isEqOpen;
    if (state.isEqOpen && !state.eqState) {
      void getEqState()
        .then((eq) => {
          state.eqState = eq;
          renderEqPopover();
        })
        .catch((e) => showNotice(t("notice.eqError", { err: String(e) }), "error"));
      return;
    }
    renderEqPopover();
  });

  document.getElementById("lyrics-toggle-btn")?.addEventListener("click", () => {
    state.isLyricsOpen = !state.isLyricsOpen;
    if (
      state.isLyricsOpen &&
      state.player.track_id !== null &&
      state.lyricsTrackId !== state.player.track_id
    ) {
      void loadLyricsForCurrentTrack(false);
    } else {
      renderLyricsPanel();
      if (state.isLyricsOpen) {
        syncLyricsHighlight(true);
      }
    }
  });

  document.getElementById("shuffle-btn")?.addEventListener("click", () => {
    handleToggleShuffle();
  });
  document.getElementById("repeat-btn")?.addEventListener("click", () => {
    handleCycleRepeat();
  });
  document.getElementById("prev-btn")?.addEventListener("click", () => {
    void handlePrevTrack();
  });
  document.getElementById("next-btn")?.addEventListener("click", () => {
    void handleNextTrack("manual");
  });
  document.getElementById("play-pause-btn")?.addEventListener("click", () => {
    void togglePlayPause();
  });
  updatePlaybackModeButtons();

  const seekSlider = document.getElementById("seek-slider") as HTMLInputElement;
  seekSlider.addEventListener("pointerdown", () => {
    state.isSeeking = true;
  });
  seekSlider.addEventListener("input", () => {
    const val = Number(seekSlider.value);
    const max = Number(seekSlider.max) || 0;
    const pct = max > 0 ? Math.min(100, Math.max(0, (val / max) * 100)) : 0;
    seekSlider.style.setProperty("--progress", `${pct}%`);
    const posEl = document.getElementById("player-pos");
    if (posEl) posEl.textContent = formatDuration(val);
  });
  seekSlider.addEventListener("change", () => {
    const target = Number(seekSlider.value);
    state.isSeeking = false;
    void seekPlayback(target).catch((e) =>
      showNotice(t("notice.seekError", { err: String(e) }), "error"),
    );
  });
  window.addEventListener("pointerup", () => {
    state.isSeeking = false;
  });
  document.addEventListener("click", (ev) => {
    const target = ev.target as HTMLElement;
    const eqHost = document.getElementById("eq-host");
    const path = ev.composedPath();
    if (
      state.isEqOpen &&
      !(eqHost && path.includes(eqHost)) &&
      !target.closest("#eq-toggle-btn")
    ) {
      state.isEqOpen = false;
      renderEqPopover();
    }
    if (state.openPlaylistMenuTrackId === null) return;
    if (!target.closest("[data-pl-menu-root]")) {
      state.openPlaylistMenuTrackId = null;
      if (state.activeTab === "library") {
        renderLibraryTab();
      }
    }
  });
  window.addEventListener("keydown", (ev) => {
    if (ev.key === "Escape") {
      if (state.aiModal !== null) {
        if (aiPromptDebounceTimer !== null) {
          window.clearTimeout(aiPromptDebounceTimer);
          aiPromptDebounceTimer = null;
        }
        state.aiModal = null;
        renderAiModal();
        return;
      }
      if (state.isEqOpen) {
        state.isEqOpen = false;
        renderEqPopover();
        return;
      }
      if (state.openPlaylistMenuTrackId !== null) {
        state.openPlaylistMenuTrackId = null;
        if (state.activeTab === "library") {
          renderLibraryTab();
        }
        return;
      }
      if (
        state.activeTab === "recommendations" &&
        state.selectedRecId !== null
      ) {
        state.selectedRecId = null;
        renderRecommendationsTab();
        return;
      }
      if (state.isLyricsOpen) {
        state.isLyricsOpen = false;
        renderLyricsPanel();
      }
    }
  });

  const volumeSlider = document.getElementById("volume-slider") as HTMLInputElement;
  const volumeMuteBtn = document.getElementById("volume-mute-btn") as HTMLButtonElement | null;
  volumeSlider.style.setProperty("--progress", "85%");
  const applyVolumeUi = (vol: number): void => {
    const pct = Math.round(vol * 100);
    const bucket = getVolumeBucket(vol);
    const lang = getLang();
    volumeSlider.value = String(vol);
    volumeSlider.style.setProperty("--progress", `${pct}%`);
    volumeSlider.title = t("player.volumeTooltip", { pct });
    if (volumeMuteBtn) {
      if (playerBarCache.volBucket !== bucket) {
        volumeMuteBtn.innerHTML = renderVolumeIcon(vol);
        playerBarCache.volBucket = bucket;
      }
      if (playerBarCache.volPct !== pct || playerBarCache.lang !== lang) {
        volumeMuteBtn.title =
          vol <= 0.001
            ? t("player.unmuteTooltip")
            : t("player.muteTooltip", { pct });
        volumeMuteBtn.setAttribute("aria-label", t("player.volumeAria"));
        playerBarCache.volPct = pct;
      }
    }
  };
  volumeSlider.addEventListener("input", () => {
    const vol = Number(volumeSlider.value);
    state.player.volume = vol;
    if (vol > 0.001) {
      state.lastNonZeroVolume = vol;
    }
    saveVolume(vol);
    applyVolumeUi(vol);
    void setVolume(vol).catch((e) =>
      showNotice(t("notice.volumeError", { err: String(e) }), "error"),
    );
  });
  volumeMuteBtn?.addEventListener("click", () => {
    const nextVol =
      state.player.volume <= 0.001
        ? state.lastNonZeroVolume > 0.001
          ? state.lastNonZeroVolume
          : 0.5
        : 0;
    state.player.volume = nextVol;
    if (nextVol > 0.001) {
      state.lastNonZeroVolume = nextVol;
    }
    saveVolume(nextVol);
    applyVolumeUi(nextVol);
    void setVolume(nextVol).catch((e) =>
      showNotice(t("notice.volumeError", { err: String(e) }), "error"),
    );
  });
}

function handleLanguageToggle(): void {
  const contentEl = document.getElementById("content");
  const prevContentScroll = contentEl?.scrollTop ?? 0;
  const detailPanelEl = document.querySelector<HTMLElement>(".rec-detail-panel");
  const prevDetailScroll = detailPanelEl?.scrollTop ?? 0;

  toggleLang();

  renderHeader();
  renderNotice();
  renderActiveTab();
  updatePlayerBar();

  const prevBtn = document.getElementById("prev-btn");
  if (prevBtn) {
    prevBtn.title = t("player.prev");
    prevBtn.setAttribute("aria-label", t("player.prev"));
  }
  const nextBtn = document.getElementById("next-btn");
  if (nextBtn) {
    nextBtn.title = t("player.next");
    nextBtn.setAttribute("aria-label", t("player.next"));
  }

  if (contentEl) {
    contentEl.scrollTop = prevContentScroll;
  }
  const nextDetailPanelEl = document.querySelector<HTMLElement>(".rec-detail-panel");
  if (nextDetailPanelEl) {
    nextDetailPanelEl.scrollTop = prevDetailScroll;
  }

  if (state.aiModal !== null) {
    renderAiModal();
    if (state.aiModal === "export") {
      void refreshAiPromptPreviewOnly(state.aiPromptCount);
    }
  }

  const lyricsBtn = document.getElementById("lyrics-toggle-btn");
  if (lyricsBtn) {
    lyricsBtn.title = t("lyrics.toggleTooltip");
    lyricsBtn.setAttribute("aria-label", t("lyrics.toggleTooltip"));
  }
  const eqBtn = document.getElementById("eq-toggle-btn");
  if (eqBtn) {
    eqBtn.title = t("eq.toggleTooltip");
    eqBtn.setAttribute("aria-label", t("eq.toggleTooltip"));
  }
  if (state.isEqOpen) {
    renderEqPopover();
  }
  if (state.isLyricsOpen) {
    const prevLyricsScroll =
      document.querySelector<HTMLElement>(".lyrics-body")?.scrollTop ?? 0;
    renderLyricsPanel();
    const nextLyricsBody = document.querySelector<HTMLElement>(".lyrics-body");
    if (nextLyricsBody) {
      nextLyricsBody.scrollTop = prevLyricsScroll;
    }
  }
}

function renderHeader(): void {
  const nav = document.querySelector(".tabs");
  if (nav) {
    nav.setAttribute("aria-label", t("tabs.ariaLabel"));
  }
  const labels: Record<TabId, string> = {
    library: t("tabs.library"),
    playlists: t("tabs.playlists"),
    recommendations: t("tabs.recommendations"),
  };
  document.querySelectorAll<HTMLButtonElement>(".tab-btn[data-tab]").forEach((btn) => {
    const tab = btn.dataset.tab as TabId;
    btn.classList.toggle("active", tab === state.activeTab);
    if (labels[tab]) {
      btn.textContent = labels[tab];
    }
  });

  const lang = getLang();
  const langBtn = document.getElementById("lang-toggle-btn");
  if (langBtn) {
    langBtn.title = t("lang.toggleTooltip");
    langBtn.querySelectorAll<HTMLElement>(".lang-opt[data-lang]").forEach((opt) => {
      opt.classList.toggle("active", opt.dataset.lang === lang);
    });
  }
}

function renderNotice(): void {
  const host = document.getElementById("notice-host");
  if (!host) return;

  if (!state.notice) {
    host.innerHTML = "";
    return;
  }

  host.innerHTML = `
    <div class="notice ${state.notice.kind}">
      <span>${escapeHtml(state.notice.text)}</span>
      <button id="notice-close-btn" class="notice-close" aria-label="${escapeHtml(t("common.close"))}">×</button>
    </div>
  `;
  document.getElementById("notice-close-btn")?.addEventListener("click", () => {
    state.notice = null;
    renderNotice();
  });
}

function renderActiveTab(): void {
  switch (state.activeTab) {
    case "library":
      renderLibraryTab();
      break;
    case "playlists":
      renderPlaylistsTab();
      break;
    case "recommendations":
      renderRecommendationsTab();
      break;
  }
}

function renderLibraryTab(): void {
  const content = document.getElementById("content");
  if (!content) return;

  const activeEl = document.activeElement;
  const hadSearchFocus =
    activeEl instanceof HTMLInputElement && activeEl.id === "search-input";
  const selStart = hadSearchFocus ? activeEl.selectionStart : null;
  const selEnd = hadSearchFocus ? activeEl.selectionEnd : null;

  const filtered = getFilteredTracks();

  const unknownCount = state.tracks.filter(
    (t) => t.artist === "Неизвестный исполнитель",
  ).length;
  const resolveBtnHtml =
    unknownCount > 0
      ? `<button id="resolve-tags-btn" class="btn-secondary" ${state.isResolvingTags ? "disabled" : ""}>
           ${state.isResolvingTags ? escapeHtml(t("library.resolving")) : escapeHtml(t("library.resolveTags", { count: unknownCount }))}
         </button>`
      : "";

  const toolbarHtml = `
    <div class="toolbar">
      <div class="toolbar-group">
        <input
          id="search-input"
          class="text-input search-input"
          type="search"
          placeholder="${escapeHtml(t("library.searchPlaceholder"))}"
          value="${escapeHtml(state.searchQuery)}"
        />
      </div>
      <div class="toolbar-group">
        ${resolveBtnHtml}
        <button id="add-folder-btn" class="btn-primary" ${state.isScanning ? "disabled" : ""}>
          ${state.isScanning ? escapeHtml(t("library.scanning")) : escapeHtml(t("library.addFolder"))}
        </button>
      </div>
    </div>
  `;

  let bodyHtml = "";
  if (state.tracks.length === 0) {
    bodyHtml = `
      <section class="empty-state">
        <h2>${escapeHtml(t("library.emptyTitle"))}</h2>
        <p>${escapeHtml(t("library.emptyDesc"))}</p>
        <button id="empty-add-folder-btn" class="btn-primary" ${state.isScanning ? "disabled" : ""}>
          ${escapeHtml(t("library.addFolder"))}
        </button>
      </section>
    `;
  } else if (filtered.length === 0) {
    bodyHtml = `
      <section class="empty-state">
        <h2>${escapeHtml(t("library.noMatchTitle"))}</h2>
        <p>${escapeHtml(t("library.noMatchDesc", { query: state.searchQuery }))}</p>
      </section>
    `;
  } else {
    const rows = filtered
      .map((track) => {
        const isActive = state.player.track_id === track.id;
        const isMenuOpen = state.openPlaylistMenuTrackId === track.id;
        const playGlyph = isActive && state.player.is_playing ? "⏸" : "▶";
        const coverUrl = getCoverUrl(track.cover_path);
        const coverHtml = coverUrl
          ? `<img class="cover-thumb" src="${escapeHtml(coverUrl)}" alt="" loading="lazy" />`
          : `<div class="cover-placeholder" aria-hidden="true">♪</div>`;

        const popoverHtml = isMenuOpen
          ? `<div class="playlist-popover" data-pl-menu-root>
               ${
                 state.playlists.length === 0
                   ? `<div class="playlist-popover-empty">${escapeHtml(t("library.noPlaylistsYet"))}</div>`
                   : state.playlists
                       .map(
                         (p) =>
                           `<button class="playlist-popover-item" data-action="pick-playlist" data-playlist-id="${p.id}" data-track-id="${track.id}">${escapeHtml(p.name)}</button>`,
                       )
                       .join("")
               }
             </div>`
          : "";

        return `
          <tr data-track-id="${track.id}" class="${isActive ? "is-active" : ""} ${isMenuOpen ? "menu-open" : ""}">
            <td class="play-col">
              <button class="btn-play-row" title="${escapeHtml(isActive && state.player.is_playing ? t("player.pause") : t("player.play"))}">${playGlyph}</button>
            </td>
            <td class="cover-cell">${coverHtml}</td>
            <td class="track-title">${escapeHtml(track.title)}</td>
            <td class="track-sub">${escapeHtml(formatArtistDisplay(track.artist))}</td>
            <td class="track-sub">${escapeHtml(track.album ?? "—")}</td>
            <td class="num-col">${track.duration_sec ? formatDuration(track.duration_sec) : "—"}</td>
            <td class="num-col" data-stats-id="${track.id}" title="${escapeHtml(t("col.statsTooltip"))}">${track.play_count} / ${track.skip_count}</td>
            <td class="actions-col" data-pl-menu-root>
              <div class="row-actions">
                <button
                  class="btn-icon"
                  data-action="open-pl-menu"
                  data-track-id="${track.id}"
                  title="${escapeHtml(t("library.addToPlaylist"))}"
                >+</button>
                <button
                  class="btn-icon-danger"
                  data-action="remove-track"
                  data-track-id="${track.id}"
                  title="${escapeHtml(t("library.removeTrack"))}"
                >✕</button>
              </div>
              ${popoverHtml}
            </td>
          </tr>
        `;
      })
      .join("");

    bodyHtml = `
      <div class="library-meta">
        <span>${escapeHtml(t("library.showing", { shown: filtered.length, total: state.tracks.length }))}</span>
        <span>MP3 · FLAC · OGG · WAV</span>
      </div>
      <table class="track-table">
        <thead>
          <tr>
            <th class="play-col"></th>
            <th class="cover-cell"></th>
            <th>${escapeHtml(t("col.title"))}</th>
            <th>${escapeHtml(t("col.artist"))}</th>
            <th>${escapeHtml(t("col.album"))}</th>
            <th class="num-col">${escapeHtml(t("col.duration"))}</th>
            <th class="num-col" title="${escapeHtml(t("col.statsTooltip"))}">▶ / ⏭</th>
            <th class="actions-col"></th>
          </tr>
        </thead>
        <tbody>${rows}</tbody>
      </table>
    `;
  }

  content.innerHTML = `${toolbarHtml}${bodyHtml}`;

  const searchInput = document.getElementById("search-input") as HTMLInputElement | null;
  if (searchInput) {
    searchInput.addEventListener("input", () => {
      state.searchQuery = searchInput.value;
      renderLibraryTab();
    });
    if (hadSearchFocus) {
      searchInput.focus();
      if (selStart !== null && selEnd !== null) {
        searchInput.setSelectionRange(selStart, selEnd);
      }
    }
  }

  document.getElementById("add-folder-btn")?.addEventListener("click", () => {
    void handleAddFolder();
  });
  document.getElementById("resolve-tags-btn")?.addEventListener("click", () => {
    void handleResolveUnknownTracks();
  });
  document.getElementById("empty-add-folder-btn")?.addEventListener("click", () => {
    void handleAddFolder();
  });

  content.querySelectorAll<HTMLTableRowElement>("tbody tr[data-track-id]").forEach((row) => {
    row.addEventListener("click", (ev) => {
      const target = ev.target as HTMLElement;
      if (
        target.closest("[data-action='remove-track']") ||
        target.closest("[data-pl-menu-root]")
      ) {
        return;
      }
      const id = Number(row.dataset.trackId);
      if (Number.isFinite(id)) {
        state.playbackContext = { kind: "library" };
        void handleTrackClick(id);
      }
    });
  });

  content
    .querySelectorAll<HTMLButtonElement>("[data-action='open-pl-menu']")
    .forEach((btn) => {
      btn.addEventListener("click", (ev) => {
        ev.stopPropagation();
        const trackId = Number(btn.dataset.trackId);
        if (!Number.isFinite(trackId)) return;
        state.openPlaylistMenuTrackId =
          state.openPlaylistMenuTrackId === trackId ? null : trackId;
        renderLibraryTab();
      });
    });

  content
    .querySelectorAll<HTMLButtonElement>("[data-action='pick-playlist']")
    .forEach((btn) => {
      btn.addEventListener("click", (ev) => {
        ev.stopPropagation();
        const playlistId = Number(btn.dataset.playlistId);
        const trackId = Number(btn.dataset.trackId);
        state.openPlaylistMenuTrackId = null;
        if (Number.isFinite(playlistId) && Number.isFinite(trackId)) {
          void handleAddTrackToPlaylist(playlistId, trackId);
        }
      });
    });

  content.querySelectorAll<HTMLButtonElement>("[data-action='remove-track']").forEach((btn) => {
    btn.addEventListener("click", (ev) => {
      ev.stopPropagation();
      const id = Number(btn.dataset.trackId);
      if (Number.isFinite(id)) {
        void handleRemoveTrack(id);
      }
    });
  });
}

function renderPlaylistsTab(): void {
  const content = document.getElementById("content");
  if (!content) return;

  const selectedPlaylist =
    state.playlists.find((p) => p.id === state.selectedPlaylistId) ?? null;

  const listHtml =
    state.playlists.length === 0
      ? `<p class="track-sub">${escapeHtml(t("playlists.emptyList"))}</p>`
      : state.playlists
          .map(
            (p) => `
          <div class="playlist-item ${p.id === state.selectedPlaylistId ? "active" : ""}" data-playlist-id="${p.id}">
            <div class="playlist-item-info">
              <div class="playlist-item-name">${escapeHtml(p.name)}</div>
              <div class="playlist-item-count">${escapeHtml(t("playlists.trackCount", { count: p.track_count }))}</div>
            </div>
            <div class="playlist-item-actions">
              <button class="btn-icon" data-action="rename-pl" data-playlist-id="${p.id}" title="${escapeHtml(t("playlists.rename"))}">✎</button>
              <button class="btn-icon-danger" data-action="delete-pl" data-playlist-id="${p.id}" title="${escapeHtml(t("playlists.delete"))}">✕</button>
            </div>
          </div>
        `,
          )
          .join("");

  let mainHtml = "";
  if (!selectedPlaylist) {
    mainHtml = `
      <section class="empty-state">
        <h2>${escapeHtml(t("playlists.selectTitle"))}</h2>
        <p>${escapeHtml(t("playlists.selectDesc"))}</p>
      </section>
    `;
  } else {
    const existingIds = new Set(state.selectedPlaylistTracks.map((t) => t.id));
    const availableToAdd = state.tracks.filter((t) => !existingIds.has(t.id));
    const addOptions = availableToAdd
      .map(
        (tr) =>
          `<option value="${tr.id}">${escapeHtml(formatArtistDisplay(tr.artist))} — ${escapeHtml(tr.title)}</option>`,
      )
      .join("");

    const addBarHtml =
      availableToAdd.length > 0
        ? `<div class="playlist-add-bar">
             <select id="pl-add-track-select" class="select-input">
               <option value="">${escapeHtml(t("playlists.addTrackPlaceholder"))}</option>
               ${addOptions}
             </select>
             <button id="pl-add-track-btn" class="btn-secondary">${escapeHtml(t("playlists.addTrackBtn"))}</button>
           </div>`
        : "";

    const tracksHtml =
      state.selectedPlaylistTracks.length === 0
        ? `<section class="empty-state">
             <h2>${escapeHtml(t("playlists.emptyTracksTitle"))}</h2>
             <p>${escapeHtml(t("playlists.emptyTracksDesc"))}</p>
           </section>`
        : `<table class="track-table">
             <thead>
               <tr>
                 <th class="play-col"></th>
                 <th class="cover-cell"></th>
                 <th>${escapeHtml(t("col.title"))}</th>
                 <th>${escapeHtml(t("col.artist"))}</th>
                 <th class="num-col">${escapeHtml(t("col.duration"))}</th>
                 <th class="num-col" title="${escapeHtml(t("col.statsTooltip"))}">▶ / ⏭</th>
                 <th class="actions-col"></th>
               </tr>
             </thead>
             <tbody>
               ${state.selectedPlaylistTracks
                 .map((track) => {
                   const isExternal = track.source_type === "external";
                   const isActive = !isExternal && state.player.track_id === track.id;
                   const playGlyph = isActive && state.player.is_playing ? "⏸" : "▶";
                   const coverUrl = getCoverUrl(track.cover_path);
                   const coverHtml = coverUrl
                     ? `<img class="cover-thumb" src="${escapeHtml(coverUrl)}" alt="" loading="lazy" />`
                     : `<div class="cover-placeholder" aria-hidden="true">♪</div>`;
                   const playCellHtml = isExternal
                     ? `<span class="external-dot" title="${escapeHtml(t("playlists.externalTooltip"))}">◦</span>`
                     : `<button class="btn-play-row">${playGlyph}</button>`;
                   const statsCellHtml = isExternal
                     ? `<span class="external-tag" title="${escapeHtml(t("playlists.externalBadgeTitle"))}">CSV</span>`
                     : `${track.play_count} / ${track.skip_count}`;
                   return `
                     <tr data-track-id="${track.id}" data-external="${isExternal ? "1" : "0"}" class="${isActive ? "is-active" : ""} ${isExternal ? "is-external" : ""}">
                       <td class="play-col">${playCellHtml}</td>
                       <td class="cover-cell">${coverHtml}</td>
                       <td class="track-title">${escapeHtml(track.title)}</td>
                       <td class="track-sub">${escapeHtml(formatArtistDisplay(track.artist))}</td>
                       <td class="num-col">${track.duration_sec ? formatDuration(track.duration_sec) : "—"}</td>
                       <td class="num-col" data-stats-id="${track.id}">${statsCellHtml}</td>
                       <td class="actions-col single">
                         <div class="row-actions">
                           <button
                             class="btn-icon-danger"
                             data-action="remove-from-pl"
                             data-track-id="${track.id}"
                             title="${escapeHtml(t("playlists.removeFromPlaylist"))}"
                           >✕</button>
                         </div>
                       </td>
                     </tr>
                   `;
                 })
                 .join("")}
             </tbody>
           </table>`;

    mainHtml = `
      <div class="playlist-header">
        <div>
          <h2>${escapeHtml(selectedPlaylist.name)}</h2>
          <div class="track-sub">${escapeHtml(t("playlists.tracksInPlaylist", { count: selectedPlaylist.track_count }))}</div>
        </div>
        <button id="rec-for-pl-btn" class="btn-primary">${escapeHtml(t("playlists.recommendFromPlaylist"))}</button>
      </div>
      ${addBarHtml}
      ${tracksHtml}
    `;
  }

  content.innerHTML = `
    <div class="playlists-layout">
      <aside class="playlists-sidebar">
        <form id="create-playlist-form" class="playlist-create-form">
          <input
            id="new-playlist-name"
            class="text-input"
            type="text"
            placeholder="${escapeHtml(t("playlists.newPlaceholder"))}"
          />
          <button type="submit" class="btn-primary">${escapeHtml(t("playlists.create"))}</button>
        </form>
        <button id="import-csv-btn" class="btn-secondary btn-import-csv" ${state.isImportingCsv ? "disabled" : ""}>
          ${state.isImportingCsv ? escapeHtml(t("playlists.importingCsv")) : escapeHtml(t("playlists.importCsv"))}
        </button>
        <div class="playlist-list">${listHtml}</div>
      </aside>
      <section class="playlists-main">${mainHtml}</section>
    </div>
  `;

  document
    .getElementById("create-playlist-form")
    ?.addEventListener("submit", (ev) => {
      ev.preventDefault();
      const input = document.getElementById("new-playlist-name") as HTMLInputElement;
      const name = input.value.trim();
      if (!name) return;
      void handleCreatePlaylist(name);
    });

  document.getElementById("import-csv-btn")?.addEventListener("click", () => {
    void handleImportCsv();
  });

  content.querySelectorAll<HTMLElement>(".playlist-item[data-playlist-id]").forEach((item) => {
    item.addEventListener("click", (ev) => {
      const target = ev.target as HTMLElement;
      if (
        target.closest("[data-action='rename-pl']") ||
        target.closest("[data-action='delete-pl']")
      ) {
        return;
      }
      const id = Number(item.dataset.playlistId);
      if (Number.isFinite(id)) {
        void selectPlaylist(id);
      }
    });
  });

  content.querySelectorAll<HTMLButtonElement>("[data-action='rename-pl']").forEach((btn) => {
    btn.addEventListener("click", (ev) => {
      ev.stopPropagation();
      const id = Number(btn.dataset.playlistId);
      const pl = state.playlists.find((p) => p.id === id);
      if (!pl) return;
      const nextName = window.prompt(t("playlists.renamePrompt"), pl.name);
      if (nextName && nextName.trim() && nextName.trim() !== pl.name) {
        void handleRenamePlaylist(id, nextName.trim());
      }
    });
  });

  content.querySelectorAll<HTMLButtonElement>("[data-action='delete-pl']").forEach((btn) => {
    btn.addEventListener("click", (ev) => {
      ev.stopPropagation();
      const id = Number(btn.dataset.playlistId);
      if (Number.isFinite(id)) {
        void handleDeletePlaylist(id);
      }
    });
  });

  document.getElementById("pl-add-track-btn")?.addEventListener("click", () => {
    const select = document.getElementById("pl-add-track-select") as HTMLSelectElement | null;
    if (!select || !state.selectedPlaylistId) return;
    const trackId = Number(select.value);
    if (Number.isFinite(trackId) && trackId > 0) {
      void handleAddTrackToPlaylist(state.selectedPlaylistId, trackId);
    }
  });

  document.getElementById("rec-for-pl-btn")?.addEventListener("click", () => {
    if (!selectedPlaylist) return;
    state.recSourcePlaylistId = selectedPlaylist.id;
    state.activeTab = "recommendations";
    renderHeader();
    renderRecommendationsTab();
    void handleRefreshRecommendations();
  });

  content.querySelectorAll<HTMLTableRowElement>("tbody tr[data-track-id]").forEach((row) => {
    row.addEventListener("click", (ev) => {
      const target = ev.target as HTMLElement;
      if (target.closest("[data-action='remove-from-pl']")) return;
      if (row.dataset.external === "1") return;
      const id = Number(row.dataset.trackId);
      if (Number.isFinite(id) && state.selectedPlaylistId !== null) {
        state.playbackContext = {
          kind: "playlist",
          playlistId: state.selectedPlaylistId,
        };
        void handleTrackClick(id);
      }
    });
  });

  content
    .querySelectorAll<HTMLButtonElement>("[data-action='remove-from-pl']")
    .forEach((btn) => {
      btn.addEventListener("click", (ev) => {
        ev.stopPropagation();
        const trackId = Number(btn.dataset.trackId);
        if (state.selectedPlaylistId !== null && Number.isFinite(trackId)) {
          void handleRemoveTrackFromPlaylist(state.selectedPlaylistId, trackId);
        }
      });
    });
}

function renderRecCoverHtml(
  coverUrl: string | null,
  variant: "thumb" | "detail",
): string {
  const placeholderClass =
    variant === "detail" ? "rec-detail-cover-placeholder" : "cover-placeholder";
  const imgClass = variant === "detail" ? "rec-detail-cover" : "cover-thumb";
  if (!coverUrl) {
    return `<div class="${placeholderClass}" aria-hidden="true">♪</div>`;
  }
  return `<img class="${imgClass}" src="${escapeHtml(coverUrl)}" data-fallback-cover="${variant}" alt="" loading="lazy" />`;
}

function attachCoverFallbacks(container: HTMLElement): void {
  container
    .querySelectorAll<HTMLImageElement>("img[data-fallback-cover]")
    .forEach((img) => {
      img.addEventListener("error", () => {
        const variant = img.dataset.fallbackCover;
        const placeholder = document.createElement("div");
        placeholder.className =
          variant === "detail"
            ? "rec-detail-cover-placeholder"
            : "cover-placeholder";
        placeholder.setAttribute("aria-hidden", "true");
        placeholder.textContent = "♪";
        img.replaceWith(placeholder);
      });
    });
}

function renderRecommendationsTab(): void {
  const content = document.getElementById("content");
  if (!content) return;

  const sourceOptions = [
    `<option value="" ${state.recSourcePlaylistId === null ? "selected" : ""}>${escapeHtml(t("recs.entireLibrary"))}</option>`,
    ...state.playlists.map(
      (p) =>
        `<option value="${p.id}" ${state.recSourcePlaylistId === p.id ? "selected" : ""}>${escapeHtml(t("recs.playlistOption", { name: p.name, count: p.track_count }))}</option>`,
    ),
  ].join("");

  const warningHtml = state.recWarning
    ? `<div class="rec-warning">${escapeHtml(state.recWarning)}</div>`
    : "";

  const selectedRec =
    state.recommendations.find((r) => r.id === state.selectedRecId) ?? null;

  let bodyHtml = "";
  if (state.recommendations.length === 0) {
    bodyHtml = `
      <section class="empty-state">
        <h2>${escapeHtml(t("recs.emptyTitle"))}</h2>
        <p>${escapeHtml(t("recs.emptyDesc"))}</p>
      </section>
    `;
  } else {
    const rowsHtml = state.recommendations
      .map((rec) => {
        const isSelected = selectedRec?.id === rec.id;
        return `
          <tr data-rec-id="${rec.id}" class="${isSelected ? "is-active" : ""}">
            <td class="cover-cell">${renderRecCoverHtml(rec.cover_url, "thumb")}</td>
            <td class="track-title">${escapeHtml(rec.title)}</td>
            <td class="track-sub">${escapeHtml(rec.artist)}</td>
            <td class="rec-reason-cell" title="${escapeHtml(rec.reason)}">${escapeHtml(rec.reason)}</td>
            <td class="num-col"><span class="rec-score">${rec.score.toFixed(1)}</span></td>
          </tr>
        `;
      })
      .join("");

    const detailPanelHtml = selectedRec
      ? `
        <aside class="rec-detail-panel" aria-label="${escapeHtml(t("recs.detailAria"))}">
          <div class="rec-detail-top">
            <span class="rec-detail-label">${escapeHtml(t("recs.detailLabel"))}</span>
            <button id="close-rec-detail-btn" class="btn-icon" title="${escapeHtml(t("common.closeEsc"))}" aria-label="${escapeHtml(t("recs.closePanelAria"))}">✕</button>
          </div>
          <div class="rec-detail-cover-wrap">
            ${renderRecCoverHtml(selectedRec.cover_url, "detail")}
          </div>
          <div class="rec-detail-meta">
            <h3 class="rec-detail-title">${escapeHtml(selectedRec.title)}</h3>
            <p class="rec-detail-artist">${escapeHtml(selectedRec.artist)}</p>
            <span class="rec-score" title="${escapeHtml(t("recs.relevanceTooltip"))}">${escapeHtml(t("recs.relevance", { score: selectedRec.score.toFixed(1) }))}</span>
          </div>
          <p class="rec-reason">${escapeHtml(selectedRec.reason)}</p>
          <div class="rec-detail-links">
            <button class="btn-service" data-open-url="${escapeHtml(selectedRec.links.spotify)}">
              <span>Spotify</span><span aria-hidden="true">↗</span>
            </button>
            <button class="btn-service" data-open-url="${escapeHtml(selectedRec.links.yandex_music)}">
              <span>${escapeHtml(t("recs.externalYandex"))}</span><span aria-hidden="true">↗</span>
            </button>
            <button class="btn-service" data-open-url="${escapeHtml(selectedRec.links.youtube_music)}">
              <span>YouTube Music</span><span aria-hidden="true">↗</span>
            </button>
            <button class="btn-service" data-open-url="${escapeHtml(selectedRec.links.soundcloud)}">
              <span>SoundCloud</span><span aria-hidden="true">↗</span>
            </button>
          </div>
          ${
            selectedRec.match_url
              ? `<button class="btn-lastfm-link" data-open-url="${escapeHtml(selectedRec.match_url)}">${escapeHtml(t("recs.openMusicBrainz"))}</button>`
              : ""
          }
        </aside>
      `
      : "";

    bodyHtml = `
      <div class="library-meta">
        <span>${escapeHtml(t("recs.countLabel", { count: state.recommendations.length }))}</span>
        <span>${escapeHtml(t("recs.clickHint"))}</span>
      </div>
      <div class="rec-workspace ${selectedRec ? "has-detail" : ""}">
        <div class="rec-list-pane">
          <table class="track-table">
            <thead>
              <tr>
                <th class="cover-cell"></th>
                <th>${escapeHtml(t("col.title"))}</th>
                <th>${escapeHtml(t("col.artist"))}</th>
                <th>${escapeHtml(t("col.reason"))}</th>
                <th class="num-col">${escapeHtml(t("col.score"))}</th>
              </tr>
            </thead>
            <tbody>${rowsHtml}</tbody>
          </table>
        </div>
        ${detailPanelHtml}
      </div>
    `;
  }

  content.innerHTML = `
    <div class="toolbar">
      <div class="toolbar-group">
        <select id="rec-source-select" class="select-input">
          ${sourceOptions}
        </select>
        <button id="refresh-recs-btn" class="btn-primary" ${state.isRefreshingRecs ? "disabled" : ""}>
          ${state.isRefreshingRecs ? escapeHtml(t("recs.refreshing")) : escapeHtml(t("recs.refresh"))}
        </button>
      </div>
      <div class="toolbar-group">
        <button id="ai-export-btn" class="btn-secondary">${escapeHtml(t("recs.exportAi"))}</button>
        <button id="ai-import-btn" class="btn-secondary">${escapeHtml(t("recs.importJson"))}</button>
      </div>
    </div>
    ${warningHtml}
    ${bodyHtml}
  `;

  attachCoverFallbacks(content);

  document.getElementById("rec-source-select")?.addEventListener("change", (ev) => {
    const val = (ev.target as HTMLSelectElement).value;
    state.recSourcePlaylistId = val ? Number(val) : null;
  });

  document.getElementById("refresh-recs-btn")?.addEventListener("click", () => {
    void handleRefreshRecommendations();
  });

  document.getElementById("ai-export-btn")?.addEventListener("click", () => {
    void openAiExportModal();
  });

  document.getElementById("ai-import-btn")?.addEventListener("click", () => {
    state.aiModal = "import";
    renderAiModal();
  });

  content.querySelectorAll<HTMLTableRowElement>("tbody tr[data-rec-id]").forEach((row) => {
    row.addEventListener("click", () => {
      const id = Number(row.dataset.recId);
      if (!Number.isFinite(id)) return;
      state.selectedRecId = state.selectedRecId === id ? null : id;
      renderRecommendationsTab();
    });
  });

  document.getElementById("close-rec-detail-btn")?.addEventListener("click", () => {
    state.selectedRecId = null;
    renderRecommendationsTab();
  });

  content.querySelectorAll<HTMLButtonElement>("[data-open-url]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const url = btn.dataset.openUrl;
      if (url) {
        void openExternalUrl(url).catch((e) =>
          showNotice(t("notice.openUrlError", { err: String(e) }), "error"),
        );
      }
    });
  });
}

function updatePlayerBar(): void {
  const lang = getLang();
  const langChanged = playerBarCache.lang !== lang;
  const track = getActiveTrack();
  const coverUrl = track ? getCoverUrl(track.cover_path) : null;
  const trackKey = track
    ? `${track.id}|${track.title}|${track.artist}|${coverUrl ?? ""}|${lang}`
    : `__none__|${lang}`;

  const infoEl = document.getElementById("player-track-info");
  if (infoEl && playerBarCache.trackKey !== trackKey) {
    playerBarCache.trackKey = trackKey;
    if (track) {
      const coverHtml = coverUrl
        ? `<img class="player-cover" src="${escapeHtml(coverUrl)}" alt="" />`
        : `<div class="player-cover-placeholder" aria-hidden="true">♪</div>`;
      infoEl.innerHTML = `
        ${coverHtml}
        <div class="player-meta">
          <div class="player-title">${escapeHtml(track.title)}</div>
          <div class="player-artist">${escapeHtml(formatArtistDisplay(track.artist))}</div>
        </div>
      `;
    } else {
      infoEl.innerHTML = `
        <div class="player-cover-placeholder" aria-hidden="true">♪</div>
        <div class="player-meta">
          <div class="player-title">${escapeHtml(t("player.nothingPlaying"))}</div>
          <div class="player-artist">${escapeHtml(t("player.selectTrack"))}</div>
        </div>
      `;
    }
  }

  const playPauseBtn = document.getElementById("play-pause-btn");
  if (
    playPauseBtn &&
    (playerBarCache.isPlaying !== state.player.is_playing || langChanged)
  ) {
    if (playerBarCache.isPlaying !== state.player.is_playing) {
      playPauseBtn.innerHTML = state.player.is_playing ? ICON_PAUSE : ICON_PLAY;
      playerBarCache.isPlaying = state.player.is_playing;
    }
    const playLabel = state.player.is_playing ? t("player.pause") : t("player.play");
    playPauseBtn.title = playLabel;
    playPauseBtn.setAttribute("aria-label", playLabel);
  }

  const dur = state.player.duration_sec > 0 ? state.player.duration_sec : 0;
  const pos = Math.min(Math.max(0, state.player.position_sec), dur || 0);

  const durEl = document.getElementById("player-dur");
  if (durEl) {
    const durText = formatDuration(dur);
    if (durEl.textContent !== durText) durEl.textContent = durText;
  }

  const seekSlider = document.getElementById("seek-slider") as HTMLInputElement | null;
  if (seekSlider && !state.isSeeking) {
    seekSlider.max = String(dur > 0 ? dur : 0);
    seekSlider.value = String(pos);
    const pct = dur > 0 ? Math.min(100, Math.max(0, (pos / dur) * 100)) : 0;
    seekSlider.style.setProperty("--progress", `${pct}%`);
    const posEl = document.getElementById("player-pos");
    if (posEl) {
      const posText = formatDuration(pos);
      if (posEl.textContent !== posText) posEl.textContent = posText;
    }
  }

  const vol = state.player.volume;
  const volPct = Math.round(vol * 100);
  const volBucket = getVolumeBucket(vol);
  if (vol > 0.001) {
    state.lastNonZeroVolume = vol;
  }
  const volSlider = document.getElementById("volume-slider") as HTMLInputElement | null;
  if (volSlider && document.activeElement !== volSlider) {
    volSlider.value = String(vol);
    volSlider.style.setProperty("--progress", `${volPct}%`);
    if (playerBarCache.volPct !== volPct || langChanged) {
      volSlider.title = t("player.volumeTooltip", { pct: volPct });
    }
  }
  const volMuteBtn = document.getElementById("volume-mute-btn") as HTMLButtonElement | null;
  if (volMuteBtn) {
    if (playerBarCache.volBucket !== volBucket) {
      volMuteBtn.innerHTML = renderVolumeIcon(vol);
      playerBarCache.volBucket = volBucket;
    }
    if (playerBarCache.volPct !== volPct || langChanged) {
      volMuteBtn.title =
        vol <= 0.001
          ? t("player.unmuteTooltip")
          : t("player.muteTooltip", { pct: volPct });
      volMuteBtn.setAttribute("aria-label", t("player.volumeAria"));
      playerBarCache.volPct = volPct;
    }
  }

  updatePlaybackModeButtons();
  playerBarCache.lang = lang;
}

function updatePlaybackModeButtons(): void {
  const lang = getLang();
  const langChanged = playerBarCache.lang !== lang;

  const shuffleBtn = document.getElementById("shuffle-btn") as HTMLButtonElement | null;
  if (shuffleBtn && (playerBarCache.shuffle !== playbackQueue.shuffle || langChanged)) {
    shuffleBtn.classList.toggle("is-active", playbackQueue.shuffle);
    const label = t("player.shuffle");
    shuffleBtn.title = label;
    shuffleBtn.setAttribute("aria-label", label);
    shuffleBtn.setAttribute("aria-pressed", String(playbackQueue.shuffle));
    playerBarCache.shuffle = playbackQueue.shuffle;
  }

  const repeatBtn = document.getElementById("repeat-btn") as HTMLButtonElement | null;
  if (repeatBtn && (playerBarCache.repeat !== playbackQueue.repeat || langChanged)) {
    const mode = playbackQueue.repeat;
    if (playerBarCache.repeat !== mode) {
      repeatBtn.innerHTML = mode === "one" ? ICON_REPEAT_ONE : ICON_REPEAT;
      playerBarCache.repeat = mode;
    }
    repeatBtn.classList.toggle("is-active", mode !== "off");
    const label =
      mode === "one"
        ? t("player.repeatOne")
        : mode === "all"
          ? t("player.repeatAll")
          : t("player.repeatOff");
    repeatBtn.title = label;
    repeatBtn.setAttribute("aria-label", label);
  }
}

function handleToggleShuffle(): void {
  playbackQueue.toggleShuffle(
    state.player.track_id,
    getCurrentQueue().map((t) => t.id),
  );
  updatePlaybackModeButtons();
}

function handleCycleRepeat(): void {
  playbackQueue.cycleRepeat();
  updatePlaybackModeButtons();
}

async function handleTrackClick(trackId: number): Promise<void> {
  try {
    if (state.player.track_id === trackId) {
      if (playbackQueue.playQueue.length === 0) {
        playbackQueue.setQueue(
          getCurrentQueue().map((t) => t.id),
          trackId,
        );
      }
      if (state.player.is_playing) {
        await pausePlayback();
      } else if (state.player.is_paused) {
        await resumePlayback();
      } else {
        pendingRepeatTrackId = null;
        await playTrack(trackId);
      }
      return;
    }
    pendingRepeatTrackId = null;
    playbackQueue.setQueue(
      getCurrentQueue().map((t) => t.id),
      trackId,
    );
    await playTrack(trackId);
  } catch (err) {
    showNotice(t("notice.playError", { err: String(err) }), "error");
  }
}

async function togglePlayPause(): Promise<void> {
  try {
    if (state.player.is_playing) {
      await pausePlayback();
    } else if (state.player.is_paused) {
      await resumePlayback();
    } else if (state.player.track_id !== null) {
      await playTrack(state.player.track_id);
    } else {
      const firstId = playbackQueue.startFromContext(
        getCurrentQueue().map((t) => t.id),
      );
      if (firstId !== null) {
        pendingRepeatTrackId = null;
        await playTrack(firstId);
      }
    }
  } catch (err) {
    showNotice(t("notice.playError", { err: String(err) }), "error");
  }
}

async function handleNextTrack(
  reason: "auto" | "manual",
  fromTrackId?: number,
): Promise<void> {
  const refId = fromTrackId ?? state.player.track_id;
  const decision = playbackQueue.next(
    reason,
    refId,
    getCurrentQueue().map((t) => t.id),
  );

  if (decision.action === "stop") {
    pendingRepeatTrackId = null;
    if (reason === "manual" && state.player.track_id !== null) {
      try {
        await stopPlayback();
      } catch (err) {
        showNotice(t("notice.switchError", { err: String(err) }), "error");
      }
    }
    return;
  }

  if (decision.action === "repeat-one") {
    pendingRepeatTrackId = decision.trackId;
    pendingRepeatUntil = Date.now() + 2500;
    try {
      await playTrack(decision.trackId);
    } catch (err) {
      pendingRepeatTrackId = null;
      showNotice(t("notice.switchError", { err: String(err) }), "error");
    }
    return;
  }

  pendingRepeatTrackId = null;
  try {
    await playTrack(decision.trackId);
  } catch (err) {
    showNotice(t("notice.switchError", { err: String(err) }), "error");
  }
}

async function handlePrevTrack(): Promise<void> {
  const decision = playbackQueue.prev(
    state.player.position_sec,
    state.player.track_id,
    getCurrentQueue().map((t) => t.id),
  );

  if (decision.action === "noop") return;

  if (decision.action === "restart") {
    try {
      await seekPlayback(0);
    } catch (err) {
      showNotice(t("notice.seekError", { err: String(err) }), "error");
    }
    return;
  }

  pendingRepeatTrackId = null;
  try {
    await playTrack(decision.trackId);
  } catch (err) {
    showNotice(t("notice.switchError", { err: String(err) }), "error");
  }
}

async function handleAddFolder(): Promise<void> {
  if (state.isScanning) return;
  try {
    const folderPath = await pickMusicFolder();
    if (!folderPath) return;

    state.isScanning = true;
    renderActiveTab();
    showNotice(t("notice.scanningFolder", { path: folderPath }), "info");

    const summary = await scanFolder(folderPath);
    const [status, tracks] = await Promise.all([
      getAppStatus(),
      getLibraryTracks(),
    ]);
    state.status = status;
    state.tracks = tracks;
    if (
      state.playbackContext.kind === "library" &&
      playbackQueue.originalQueue.length > 0
    ) {
      playbackQueue.reconcileContext(getCurrentQueue().map((t) => t.id));
    }

    const errSuffix =
      summary.skipped_errors > 0
        ? t("notice.scanSkipped", { count: summary.skipped_errors })
        : "";
    showNotice(
      t("notice.scanDone", {
        files: summary.scanned_files,
        added: summary.added_tracks,
        updated: summary.updated_tracks,
        skipped: errSuffix,
      }),
      "success",
    );
  } catch (err) {
    showNotice(t("notice.scanError", { err: String(err) }), "error");
  } finally {
    state.isScanning = false;
    renderHeader();
    renderActiveTab();
  }
}

async function handleRemoveTrack(trackId: number): Promise<void> {
  try {
    if (state.player.track_id === trackId) {
      pendingRepeatTrackId = null;
      await stopPlayback();
    }
    await removeTrack(trackId);
    playbackQueue.removeTrack(trackId);
    state.tracks = state.tracks.filter((t) => t.id !== trackId);
    state.selectedPlaylistTracks = state.selectedPlaylistTracks.filter(
      (t) => t.id !== trackId,
    );
    const [status, playlists] = await Promise.all([
      getAppStatus(),
      getPlaylists(),
    ]);
    state.status = status;
    state.playlists = playlists;
    renderHeader();
    renderActiveTab();
    updatePlayerBar();
  } catch (err) {
    showNotice(t("notice.removeTrackError", { err: String(err) }), "error");
  }
}

async function selectPlaylist(playlistId: number): Promise<void> {
  state.selectedPlaylistId = playlistId;
  try {
    state.selectedPlaylistTracks = await getPlaylistTracks(playlistId);
  } catch (err) {
    showNotice(t("notice.loadPlaylistError", { err: String(err) }), "error");
  }
  renderActiveTab();
}

async function handleImportCsv(): Promise<void> {
  if (state.isImportingCsv) return;
  try {
    const csvPath = await pickCsvFile();
    if (!csvPath) return;

    state.isImportingCsv = true;
    renderActiveTab();
    showNotice(t("notice.importingCsv"), "info");

    const summary = await importCsvPlaylist(csvPath);
    state.playlists = await getPlaylists();
    state.selectedPlaylistId = summary.playlist.id;
    state.selectedPlaylistTracks = await getPlaylistTracks(summary.playlist.id);

    const skippedSuffix =
      summary.skipped_rows > 0
        ? t("notice.scanSkipped", { count: summary.skipped_rows })
        : "";
    showNotice(
      t("notice.csvDone", {
        name: summary.playlist.name,
        count: summary.imported_tracks,
        skipped: skippedSuffix,
      }),
      "success",
    );
  } catch (err) {
    showNotice(t("notice.csvError", { err: String(err) }), "error");
  } finally {
    state.isImportingCsv = false;
    renderActiveTab();
  }
}

async function handleCreatePlaylist(name: string): Promise<void> {
  try {
    const created = await createPlaylist(name);
    state.playlists = await getPlaylists();
    state.selectedPlaylistId = created.id;
    state.selectedPlaylistTracks = [];
    showNotice(t("notice.playlistCreated", { name: created.name }), "success");
    renderActiveTab();
  } catch (err) {
    showNotice(t("notice.createPlaylistError", { err: String(err) }), "error");
  }
}

async function handleRenamePlaylist(
  playlistId: number,
  name: string,
): Promise<void> {
  try {
    await renamePlaylist(playlistId, name);
    state.playlists = await getPlaylists();
    renderActiveTab();
  } catch (err) {
    showNotice(t("notice.renamePlaylistError", { err: String(err) }), "error");
  }
}

async function handleDeletePlaylist(playlistId: number): Promise<void> {
  try {
    await deletePlaylist(playlistId);
    state.playlists = await getPlaylists();
    if (state.selectedPlaylistId === playlistId) {
      state.selectedPlaylistId = state.playlists[0]?.id ?? null;
      state.selectedPlaylistTracks = state.selectedPlaylistId
        ? await getPlaylistTracks(state.selectedPlaylistId)
        : [];
    }
    if (state.recSourcePlaylistId === playlistId) {
      state.recSourcePlaylistId = null;
    }
    renderActiveTab();
  } catch (err) {
    showNotice(t("notice.deletePlaylistError", { err: String(err) }), "error");
  }
}

async function handleAddTrackToPlaylist(
  playlistId: number,
  trackId: number,
): Promise<void> {
  try {
    const added = await addTrackToPlaylist(playlistId, trackId);
    state.playlists = await getPlaylists();
    if (state.selectedPlaylistId === playlistId) {
      state.selectedPlaylistTracks = await getPlaylistTracks(playlistId);
    }
    const plName =
      state.playlists.find((p) => p.id === playlistId)?.name ??
      t("playlists.defaultName");
    showNotice(
      added
        ? t("notice.trackAdded", { name: plName })
        : t("notice.trackAlreadyInPlaylist", { name: plName }),
      added ? "success" : "info",
    );
    renderActiveTab();
  } catch (err) {
    showNotice(t("notice.addTrackError", { err: String(err) }), "error");
  }
}

async function handleRemoveTrackFromPlaylist(
  playlistId: number,
  trackId: number,
): Promise<void> {
  try {
    await removeTrackFromPlaylist(playlistId, trackId);
    if (
      state.playbackContext.kind === "playlist" &&
      state.playbackContext.playlistId === playlistId
    ) {
      playbackQueue.removeTrack(trackId);
    }
    state.playlists = await getPlaylists();
    state.selectedPlaylistTracks = await getPlaylistTracks(playlistId);
    renderActiveTab();
  } catch (err) {
    showNotice(
      t("notice.removeFromPlaylistError", { err: String(err) }),
      "error",
    );
  }
}

async function handleResolveUnknownTracks(): Promise<void> {
  if (state.isResolvingTags) return;
  state.isResolvingTags = true;
  renderActiveTab();
  showNotice(t("notice.resolvingTags"), "info");

  try {
    const resolved = await resolveUnknownTracks();
    const [tracks, playlists] = await Promise.all([
      getLibraryTracks(),
      getPlaylists(),
    ]);
    state.tracks = tracks;
    state.playlists = playlists;
    if (state.selectedPlaylistId !== null) {
      state.selectedPlaylistTracks = await getPlaylistTracks(state.selectedPlaylistId);
    }
    showNotice(
      resolved > 0
        ? t("notice.resolvedCount", { count: resolved })
        : t("notice.resolvedNone"),
      resolved > 0 ? "success" : "info",
    );
  } catch (err) {
    showNotice(t("notice.resolveError", { err: String(err) }), "error");
  } finally {
    state.isResolvingTags = false;
    renderHeader();
    renderActiveTab();
    updatePlayerBar();
  }
}

async function handleRefreshRecommendations(): Promise<void> {
  if (state.isRefreshingRecs) return;
  state.isRefreshingRecs = true;
  state.recWarning = null;
  renderRecommendationsTab();

  try {
    const result = await refreshRecommendations(state.recSourcePlaylistId);
    state.recommendations = result.items;
    if (
      state.selectedRecId !== null &&
      !state.recommendations.some((r) => r.id === state.selectedRecId)
    ) {
      state.selectedRecId = null;
    }
    state.recWarning = result.warning;
    // Refresh library tracks quietly in case unparsed seeds were auto-resolved
    try {
      state.tracks = await getLibraryTracks();
      if (state.selectedPlaylistId !== null) {
        state.selectedPlaylistTracks = await getPlaylistTracks(state.selectedPlaylistId);
      }
      updatePlayerBar();
    } catch {
      // Ignore secondary refresh errors
    }
    if (!result.warning && result.items.length > 0) {
      showNotice(t("notice.recsDone", { count: result.items.length }), "success");
    }
  } catch (err) {
    state.recWarning = t("notice.recsError", { err: String(err) });
  } finally {
    state.isRefreshingRecs = false;
    if (state.activeTab === "recommendations") {
      renderRecommendationsTab();
    }
  }
}

async function init(): Promise<void> {
  buildShell();
  renderHeader();
  renderActiveTab();
  updatePlayerBar();

  await Promise.all([
    onPlayerState((next) => {
      if (
        next.track_id === null &&
        pendingRepeatTrackId !== null &&
        Date.now() < pendingRepeatUntil
      ) {
        return;
      }

      if (pendingRepeatTrackId !== null && next.track_id !== null) {
        const isRepeatRestart = next.track_id === pendingRepeatTrackId;
        pendingRepeatTrackId = null;
        if (isRepeatRestart) {
          state.player = next;
          playbackQueue.syncCurrentTrack(next.track_id);
          updatePlayerBar();
          if (state.isLyricsOpen) {
            syncLyricsHighlight(true);
          }
          return;
        }
      }

      const trackChanged = state.player.track_id !== next.track_id;
      const activeChanged =
        trackChanged || state.player.is_playing !== next.is_playing;
      state.player = next;
      playbackQueue.syncCurrentTrack(next.track_id);
      updatePlayerBar();
      if (
        activeChanged &&
        (state.activeTab === "library" || state.activeTab === "playlists")
      ) {
        renderActiveTab();
      }
      if (state.isLyricsOpen) {
        if (trackChanged) {
          void loadLyricsForCurrentTrack(false);
        } else {
          syncLyricsHighlight(false);
        }
      }
    }),
    onTrackEnded((payload) => {
      void handleNextTrack("auto", payload.track_id);
    }),
    onTrackStatsUpdated((payload) => {
      for (const list of [state.tracks, state.selectedPlaylistTracks]) {
        const track = list.find((t) => t.id === payload.track_id);
        if (track) {
          track.play_count = payload.play_count;
          track.skip_count = payload.skip_count;
        }
      }
      document
        .querySelectorAll(`[data-stats-id="${payload.track_id}"]`)
        .forEach((cell) => {
          cell.textContent = `${payload.play_count} / ${payload.skip_count}`;
        });
    }),
    onPlayerError((message) => {
      showNotice(message, "error");
    }),
    onLibraryUpdated((payload) => {
      void (async () => {
        try {
          const [status, tracks] = await Promise.all([
            getAppStatus(),
            getLibraryTracks(),
          ]);
          state.status = status;
          state.tracks = tracks;
          if (
            state.playbackContext.kind === "library" &&
            playbackQueue.originalQueue.length > 0
          ) {
            playbackQueue.reconcileContext(getCurrentQueue().map((t) => t.id));
          }
          renderHeader();
          if (state.activeTab === "library") {
            renderActiveTab();
          }
          showNotice(
            t("notice.autoAdded", { count: payload.added_tracks }),
            "success",
          );
        } catch {
          // Ignore transient UI refresh errors
        }
      })();
    }),
    onRecommendationsUpdated((payload) => {
      const rec = state.recommendations.find((r) => r.id === payload.id);
      if (!rec) return;
      if (payload.cover_url) {
        rec.cover_url = payload.cover_url;
      }
      if (payload.match_url) {
        rec.match_url = payload.match_url;
      }
      if (state.activeTab !== "recommendations") return;

      // Surgical DOM patch: never re-render #content, never close side panel or reset scroll
      if (payload.cover_url) {
        const thumbCell = document.querySelector<HTMLElement>(
          `tr[data-rec-id="${payload.id}"] td.cover-cell`,
        );
        if (thumbCell) {
          thumbCell.innerHTML = renderRecCoverHtml(rec.cover_url, "thumb");
          attachCoverFallbacks(thumbCell);
        }
      }

      if (state.selectedRecId === payload.id) {
        const panel = document.querySelector<HTMLElement>(".rec-detail-panel");
        if (!panel) return;

        if (payload.cover_url) {
          const coverWrap = panel.querySelector<HTMLElement>(".rec-detail-cover-wrap");
          if (coverWrap) {
            coverWrap.innerHTML = renderRecCoverHtml(rec.cover_url, "detail");
            attachCoverFallbacks(coverWrap);
          }
        }

        if (payload.match_url) {
          const existingLink = panel.querySelector<HTMLButtonElement>(".btn-lastfm-link");
          if (existingLink) {
            existingLink.dataset.openUrl = payload.match_url;
          } else {
            const url = payload.match_url;
            const linkBtn = document.createElement("button");
            linkBtn.className = "btn-lastfm-link";
            linkBtn.dataset.openUrl = url;
            linkBtn.textContent = t("recs.openMusicBrainz");
            linkBtn.addEventListener("click", () => {
              const targetUrl = linkBtn.dataset.openUrl;
              if (targetUrl) {
                void openExternalUrl(targetUrl).catch((e) =>
                  showNotice(t("notice.openUrlError", { err: String(e) }), "error"),
                );
              }
            });
            panel.appendChild(linkBtn);
          }
        }
      }
    }),
  ]);

  try {
    const [status, tracks, playlists, recs, playerState, eqState] = await Promise.all([
      getAppStatus(),
      getLibraryTracks(),
      getPlaylists(),
      getRecommendations(),
      getPlayerState(),
      getEqState(),
    ]);
    state.status = status;
    state.tracks = tracks;
    state.playlists = playlists;
    state.recommendations = recs;
    state.player = playerState;
    const savedVolume = loadSavedVolume();
    if (savedVolume !== null) {
      state.player.volume = savedVolume;
      if (savedVolume > 0.001) {
        state.lastNonZeroVolume = savedVolume;
      }
      if (Math.abs(savedVolume - playerState.volume) > 0.005) {
        void setVolume(savedVolume).catch(() => {
          // Ignore transient startup volume error
        });
      }
    }
    state.eqState = eqState;
    if (playlists.length > 0) {
      state.selectedPlaylistId = playlists[0].id;
      state.selectedPlaylistTracks = await getPlaylistTracks(playlists[0].id);
    }
  } catch (err) {
    showNotice(t("notice.initError", { err: String(err) }), "error");
  }

  renderHeader();
  renderActiveTab();
  updatePlayerBar();
  renderLyricsPanel();
  updateEqButtonIndicator();
}

function formatFreqLabel(freq: number): string {
  if (freq >= 1000) {
    const k = freq / 1000;
    return Number.isInteger(k) ? `${k}k` : `${k.toFixed(1)}k`;
  }
  return `${Math.round(freq)}`;
}

function formatDbLabel(db: number): string {
  const rounded = Math.round(db * 10) / 10;
  return `${rounded > 0 ? "+" : ""}${rounded.toFixed(1)}`;
}

function computeEffectivePreamp(eq: EqState): number {
  if (eq.auto_preamp) {
    const maxBoost = eq.bands
      .filter((b) => b.enabled)
      .reduce((acc, b) => Math.max(acc, Math.max(0, b.gain_db)), 0);
    return Math.max(-18, Math.min(0, -maxBoost));
  }
  return Math.max(-12, Math.min(6, eq.preamp_db));
}

function updateEqButtonIndicator(): void {
  const btn = document.getElementById("eq-toggle-btn");
  if (!btn) return;
  btn.classList.toggle("is-active", state.isEqOpen);
  btn.classList.toggle("is-enabled", Boolean(state.eqState?.enabled));
}

function updateEqPreampReadoutDom(): void {
  if (!state.eqState) return;
  const valEl = document.getElementById("eq-preamp-val");
  if (valEl) {
    valEl.textContent = `${formatDbLabel(computeEffectivePreamp(state.eqState))} dB`;
  }
}

function pushEqStateNow(): void {
  if (!state.eqState) return;
  if (eqSyncTimer !== null) {
    window.clearTimeout(eqSyncTimer);
    eqSyncTimer = null;
  }
  const snapshot = structuredClone(state.eqState);
  void setEqState(snapshot).catch((e) =>
    showNotice(t("notice.eqError", { err: String(e) }), "error"),
  );
}

function pushEqStateThrottled(): void {
  if (!state.eqState) return;
  if (eqSyncTimer !== null) return;
  eqSyncTimer = window.setTimeout(() => {
    eqSyncTimer = null;
    if (!state.eqState) return;
    const snapshot = structuredClone(state.eqState);
    void setEqState(snapshot).catch((e) =>
      showNotice(t("notice.eqError", { err: String(e) }), "error"),
    );
  }, 30);
}

function buildSimpleBandsFromExisting(existing: EqBand[]): EqBand[] {
  return EQ_SIMPLE_FREQS.map((freq, idx) => {
    const matched = existing.find((b) => Math.abs(b.freq - freq) / freq < 0.15);
    return {
      id: `b${idx + 1}`,
      enabled: matched ? matched.enabled : true,
      filter_type: "peaking",
      freq,
      gain_db: matched ? matched.gain_db : 0,
      q: 1.41,
    };
  });
}

function renderEqPopover(): void {
  updateEqButtonIndicator();
  const host = document.getElementById("eq-host");
  if (!host) return;

  if (!state.isEqOpen || !state.eqState) {
    host.innerHTML = "";
    return;
  }

  const eq = state.eqState;
  const effPreamp = computeEffectivePreamp(eq);
  const presetVal = eq.active_preset ?? "custom";

  const presetOptions = [
    ["flat", t("eq.presetFlat")],
    ["rock", t("eq.presetRock")],
    ["electronic", t("eq.presetElectronic")],
    ["bass_boost", t("eq.presetBassBoost")],
    ["vocal", t("eq.presetVocal")],
    ["custom", t("eq.presetCustom")],
  ]
    .map(
      ([val, label]) =>
        `<option value="${val}" ${presetVal === val ? "selected" : ""}>${escapeHtml(label)}</option>`,
    )
    .join("");

  let bodyHtml = "";
  if (eq.mode === "simple") {
    const cols = eq.bands
      .map(
        (band, idx) => `
          <div class="eq-band-col">
            <span class="eq-band-db" data-eq-db="${idx}">${escapeHtml(formatDbLabel(band.gain_db))}</span>
            <div class="eq-vslider-wrap">
              <input
                class="eq-vslider"
                type="range"
                min="-12"
                max="12"
                step="0.5"
                value="${band.gain_db}"
                data-eq-idx="${idx}"
                aria-label="${escapeHtml(formatFreqLabel(band.freq))} Hz"
              />
            </div>
            <span class="eq-band-freq">${escapeHtml(formatFreqLabel(band.freq))}</span>
          </div>
        `,
      )
      .join("");
    bodyHtml = `<div class="eq-graphic-grid">${cols}</div>`;
  } else {
    const rows = eq.bands
      .map(
        (band, idx) => `
          <tr data-eq-row="${idx}">
            <td>
              <input type="checkbox" data-eq-field="enabled" data-eq-idx="${idx}" ${band.enabled ? "checked" : ""} />
            </td>
            <td>
              <select class="eq-param-select" data-eq-field="filter_type" data-eq-idx="${idx}">
                <option value="low_shelf" ${band.filter_type === "low_shelf" ? "selected" : ""}>${escapeHtml(t("eq.typeLowShelf"))}</option>
                <option value="peaking" ${band.filter_type === "peaking" ? "selected" : ""}>${escapeHtml(t("eq.typePeaking"))}</option>
                <option value="high_shelf" ${band.filter_type === "high_shelf" ? "selected" : ""}>${escapeHtml(t("eq.typeHighShelf"))}</option>
              </select>
            </td>
            <td>
              <input class="eq-param-num" type="number" min="20" max="20000" step="1" value="${Math.round(band.freq)}" data-eq-field="freq" data-eq-idx="${idx}" />
            </td>
            <td>
              <input class="eq-param-num" type="number" min="-12" max="12" step="0.5" value="${band.gain_db}" data-eq-field="gain_db" data-eq-idx="${idx}" />
            </td>
            <td>
              <input class="eq-param-num" type="number" min="0.3" max="10" step="0.1" value="${Number(band.q.toFixed(2))}" data-eq-field="q" data-eq-idx="${idx}" />
            </td>
            <td>
              <button class="btn-icon-danger" type="button" data-eq-remove="${idx}" title="${escapeHtml(t("eq.removeBand"))}" ${eq.bands.length <= 1 ? "disabled" : ""}>✕</button>
            </td>
          </tr>
        `,
      )
      .join("");

    bodyHtml = `
      <div class="eq-param-wrap">
        <table class="eq-param-table">
          <thead>
            <tr>
              <th style="width: 28px"></th>
              <th style="width: 112px" class="has-help" title="${escapeHtml(t("eq.colTypeTooltip"))}">${escapeHtml(t("eq.colType"))}</th>
              <th class="has-help" title="${escapeHtml(t("eq.colFreqTooltip"))}">${escapeHtml(t("eq.colFreq"))}</th>
              <th class="has-help" title="${escapeHtml(t("eq.colGainTooltip"))}">${escapeHtml(t("eq.colGain"))}</th>
              <th class="has-help" title="${escapeHtml(t("eq.colQTooltip"))}">${escapeHtml(t("eq.colQ"))}</th>
              <th style="width: 32px"></th>
            </tr>
          </thead>
          <tbody>${rows}</tbody>
        </table>
      </div>
      <div class="eq-param-footer">
        <button id="eq-add-band-btn" class="btn-secondary" type="button" ${eq.bands.length >= EQ_MAX_BANDS ? "disabled" : ""}>${escapeHtml(t("eq.addBand"))}</button>
        <span class="eq-max-hint">${eq.bands.length} / ${EQ_MAX_BANDS}</span>
      </div>
    `;
  }

  host.innerHTML = `
    <div id="eq-popover" class="eq-popover" role="dialog" aria-label="${escapeHtml(t("eq.ariaLabel"))}">
      <div class="eq-header">
        <div class="eq-header-left">
          <span class="eq-title">${escapeHtml(t("eq.title"))}</span>
          <label class="eq-switch ${eq.enabled ? "is-on" : ""}" title="${escapeHtml(t("eq.enabledTooltip"))}">
            <input id="eq-enabled-toggle" type="checkbox" ${eq.enabled ? "checked" : ""} />
            <span>${escapeHtml(eq.enabled ? t("eq.on") : t("eq.off"))}</span>
          </label>
          <div class="eq-segmented" role="group">
            <button class="eq-seg-btn ${eq.mode === "simple" ? "active" : ""}" type="button" data-eq-mode="simple" title="${escapeHtml(t("eq.modeSimpleTooltip"))}">${escapeHtml(t("eq.modeSimple"))}</button>
            <button class="eq-seg-btn ${eq.mode === "parametric" ? "active" : ""}" type="button" data-eq-mode="parametric" title="${escapeHtml(t("eq.modeParametricTooltip"))}">${escapeHtml(t("eq.modeParametric"))}</button>
          </div>
        </div>
        <div class="eq-header-right">
          <select id="eq-preset-select" class="eq-preset-select" title="${escapeHtml(t("eq.presetTooltip"))}">${presetOptions}</select>
          <button id="eq-close-btn" class="btn-icon" type="button" title="${escapeHtml(t("common.closeEsc"))}" aria-label="${escapeHtml(t("common.close"))}">✕</button>
        </div>
      </div>
      <div class="eq-preamp-bar">
        <div class="eq-preamp-control" title="${escapeHtml(t("eq.preampTooltip"))}">
          <span>${escapeHtml(t("eq.preamp"))}</span>
          <input
            id="eq-preamp-slider"
            class="range-slider eq-preamp-slider"
            type="range"
            min="-12"
            max="6"
            step="0.5"
            value="${eq.preamp_db}"
            ${eq.auto_preamp ? "disabled" : ""}
            style="--progress: ${Math.round(((eq.preamp_db + 12) / 18) * 100)}%"
          />
          <span id="eq-preamp-val" class="eq-preamp-val">${escapeHtml(formatDbLabel(effPreamp))} dB</span>
        </div>
        <div class="eq-preamp-actions">
          <label class="eq-auto-label" title="${escapeHtml(t("eq.autoPreampTooltip"))}">
            <input id="eq-auto-preamp" type="checkbox" ${eq.auto_preamp ? "checked" : ""} />
            <span>${escapeHtml(t("eq.autoPreamp"))}</span>
          </label>
          <button id="eq-reset-btn" class="btn-secondary eq-reset-btn" type="button" title="${escapeHtml(t("eq.resetTooltip"))}">${escapeHtml(t("eq.reset"))}</button>
        </div>
      </div>
      <div class="eq-body ${eq.enabled ? "" : "is-bypassed"}">${bodyHtml}</div>
      <div class="eq-hint-bar">${escapeHtml(eq.mode === "simple" ? t("eq.hintSimple") : t("eq.hintParametric"))}</div>
    </div>
  `;

  document.getElementById("eq-popover")?.addEventListener("click", (ev) => {
    ev.stopPropagation();
  });

  document.getElementById("eq-close-btn")?.addEventListener("click", () => {
    state.isEqOpen = false;
    renderEqPopover();
  });

  document.getElementById("eq-enabled-toggle")?.addEventListener("change", (ev) => {
    if (!state.eqState) return;
    state.eqState.enabled = (ev.target as HTMLInputElement).checked;
    pushEqStateNow();
    renderEqPopover();
  });

  host.querySelectorAll<HTMLButtonElement>("[data-eq-mode]").forEach((btn) => {
    btn.addEventListener("click", () => {
      if (!state.eqState) return;
      const mode = btn.dataset.eqMode as EqMode;
      if (mode === state.eqState.mode) return;
      state.eqState.mode = mode;
      if (mode === "simple") {
        state.eqState.bands = buildSimpleBandsFromExisting(state.eqState.bands);
      }
      pushEqStateNow();
      renderEqPopover();
    });
  });

  document.getElementById("eq-preset-select")?.addEventListener("change", (ev) => {
    if (!state.eqState) return;
    const preset = (ev.target as HTMLSelectElement).value;
    const curve = EQ_PRESETS[preset];
    if (!curve) return;
    state.eqState.active_preset = preset;
    state.eqState.bands = EQ_SIMPLE_FREQS.map((freq, idx) => ({
      id: `b${idx + 1}`,
      enabled: true,
      filter_type: "peaking",
      freq,
      gain_db: curve[idx],
      q: 1.41,
    }));
    pushEqStateNow();
    renderEqPopover();
  });

  const preampSlider = document.getElementById("eq-preamp-slider") as HTMLInputElement | null;
  preampSlider?.addEventListener("input", () => {
    if (!state.eqState) return;
    const val = Number(preampSlider.value);
    state.eqState.preamp_db = val;
    preampSlider.style.setProperty("--progress", `${Math.round(((val + 12) / 18) * 100)}%`);
    updateEqPreampReadoutDom();
    pushEqStateThrottled();
  });

  document.getElementById("eq-auto-preamp")?.addEventListener("change", (ev) => {
    if (!state.eqState) return;
    state.eqState.auto_preamp = (ev.target as HTMLInputElement).checked;
    pushEqStateNow();
    renderEqPopover();
  });

  document.getElementById("eq-reset-btn")?.addEventListener("click", () => {
    void resetEq()
      .then((next) => {
        state.eqState = next;
        renderEqPopover();
      })
      .catch((e) => showNotice(t("notice.eqError", { err: String(e) }), "error"));
  });

  host.querySelectorAll<HTMLInputElement>(".eq-vslider[data-eq-idx]").forEach((slider) => {
    slider.addEventListener("input", () => {
      if (!state.eqState) return;
      const idx = Number(slider.dataset.eqIdx);
      const val = Number(slider.value);
      const band = state.eqState.bands[idx];
      if (!band || !Number.isFinite(val)) return;
      band.gain_db = val;
      state.eqState.active_preset = null;
      const presetSel = document.getElementById("eq-preset-select") as HTMLSelectElement | null;
      if (presetSel) presetSel.value = "custom";
      const label = host.querySelector<HTMLElement>(`[data-eq-db="${idx}"]`);
      if (label) label.textContent = formatDbLabel(val);
      updateEqPreampReadoutDom();
      pushEqStateThrottled();
    });
  });

  host.querySelectorAll<HTMLInputElement | HTMLSelectElement>("[data-eq-field]").forEach((el) => {
    const evt = el instanceof HTMLSelectElement || el.type === "checkbox" ? "change" : "input";
    el.addEventListener(evt, () => {
      if (!state.eqState) return;
      const idx = Number(el.dataset.eqIdx);
      const field = el.dataset.eqField;
      const band = state.eqState.bands[idx];
      if (!band || !field) return;

      if (field === "enabled" && el instanceof HTMLInputElement) {
        band.enabled = el.checked;
      } else if (field === "filter_type" && el instanceof HTMLSelectElement) {
        band.filter_type = el.value as EqFilterType;
      } else if (field === "freq" && el instanceof HTMLInputElement) {
        const raw = el.value.trim();
        if (raw === "" || raw === "-" || raw === "." || raw === "-.") return;
        const v = Number(raw);
        if (!Number.isFinite(v)) return;
        band.freq = Math.max(20, Math.min(20000, v));
      } else if (field === "gain_db" && el instanceof HTMLInputElement) {
        const raw = el.value.trim();
        if (raw === "" || raw === "-" || raw === "." || raw === "-.") return;
        const v = Number(raw);
        if (!Number.isFinite(v)) return;
        band.gain_db = Math.max(-12, Math.min(12, v));
      } else if (field === "q" && el instanceof HTMLInputElement) {
        const raw = el.value.trim();
        if (raw === "" || raw === "-" || raw === "." || raw === "-.") return;
        const v = Number(raw);
        if (!Number.isFinite(v)) return;
        band.q = Math.max(0.3, Math.min(10, v));
      }

      state.eqState.active_preset = null;
      const presetSel = document.getElementById("eq-preset-select") as HTMLSelectElement | null;
      if (presetSel) presetSel.value = "custom";
      updateEqPreampReadoutDom();
      pushEqStateThrottled();
    });

    if (el instanceof HTMLInputElement && el.classList.contains("eq-param-num")) {
      el.addEventListener("blur", () => {
        if (!state.eqState) return;
        const idx = Number(el.dataset.eqIdx);
        const field = el.dataset.eqField;
        const band = state.eqState.bands[idx];
        if (!band || !field) return;
        if (field === "freq") {
          el.value = String(Math.round(band.freq));
        } else if (field === "gain_db") {
          el.value = String(band.gain_db);
        } else if (field === "q") {
          el.value = String(Number(band.q.toFixed(2)));
        }
      });
    }
  });

  host.querySelectorAll<HTMLButtonElement>("[data-eq-remove]").forEach((btn) => {
    btn.addEventListener("click", () => {
      if (!state.eqState || state.eqState.bands.length <= 1) return;
      const idx = Number(btn.dataset.eqRemove);
      state.eqState.bands.splice(idx, 1);
      state.eqState.active_preset = null;
      pushEqStateNow();
      renderEqPopover();
    });
  });

  document.getElementById("eq-add-band-btn")?.addEventListener("click", () => {
    if (!state.eqState || state.eqState.bands.length >= EQ_MAX_BANDS) return;
    state.eqState.bands.push({
      id: `p_${Date.now()}_${Math.floor(Math.random() * 1000)}`,
      enabled: true,
      filter_type: "peaking",
      freq: 1000,
      gain_db: 0,
      q: 1.41,
    });
    state.eqState.active_preset = null;
    pushEqStateNow();
    renderEqPopover();
  });
}

function getLyricsSourceLabel(source: string): string {
  switch (source) {
    case "local_lrc":
      return t("lyrics.sourceLocal");
    case "imported_lrc":
      return t("lyrics.sourceImported");
    case "lrclib":
    case "lrclib_instrumental":
      return t("lyrics.sourceLrclib");
    default:
      return "";
  }
}

async function loadLyricsForCurrentTrack(forceRefresh: boolean): Promise<void> {
  const trackId = state.player.track_id;
  const seq = ++lyricsRequestSeq;

  if (trackId === null) {
    state.lyricsTrackId = null;
    state.lyricsData = null;
    state.isLoadingLyrics = false;
    state.lyricsError = null;
    state.activeLyricIndex = -1;
    renderLyricsPanel();
    return;
  }

  state.lyricsTrackId = trackId;
  state.isLoadingLyrics = true;
  state.lyricsError = null;
  state.activeLyricIndex = -1;
  if (forceRefresh || state.lyricsData?.track_id !== trackId) {
    state.lyricsData = null;
  }
  lyricsUserScrollUntil = 0;
  renderLyricsPanel();

  try {
    const data = await getLyrics(trackId, forceRefresh);
    if (seq !== lyricsRequestSeq || state.player.track_id !== trackId) return;
    state.lyricsData = data;
    state.lyricsError = null;
  } catch (err) {
    if (seq !== lyricsRequestSeq || state.player.track_id !== trackId) return;
    state.lyricsData = null;
    state.lyricsError = String(err);
  } finally {
    if (seq === lyricsRequestSeq) {
      state.isLoadingLyrics = false;
      renderLyricsPanel();
      syncLyricsHighlight(true);
    }
  }
}

async function handleImportLrcForCurrentTrack(): Promise<void> {
  const trackId = state.player.track_id;
  if (trackId === null) return;
  try {
    const filePath = await pickLrcFile();
    if (!filePath) return;
    const data = await importLrcFile(trackId, filePath);
    if (state.player.track_id !== trackId) return;
    state.lyricsTrackId = trackId;
    state.lyricsData = data;
    state.lyricsError = null;
    state.activeLyricIndex = -1;
    lyricsUserScrollUntil = 0;
    renderLyricsPanel();
    syncLyricsHighlight(true);
    showNotice(t("notice.lrcImported"), "success");
  } catch (err) {
    showNotice(t("notice.lrcError", { err: String(err) }), "error");
  }
}

function syncLyricsHighlight(forceScroll: boolean): void {
  if (!state.isLyricsOpen || !state.lyricsData) return;
  if (state.lyricsTrackId !== state.player.track_id) return;
  const synced = state.lyricsData.synced;
  if (synced.length === 0) return;

  const posMs = state.player.position_sec * 1000 + 150;
  let nextIdx = -1;
  for (let i = 0; i < synced.length; i += 1) {
    if (synced[i].time_ms <= posMs) {
      nextIdx = i;
    } else {
      break;
    }
  }

  if (nextIdx === state.activeLyricIndex && !forceScroll) return;
  state.activeLyricIndex = nextIdx;

  const body = document.querySelector<HTMLElement>(".lyrics-body");
  if (!body) return;

  body.querySelectorAll<HTMLElement>(".lyrics-line[data-idx]").forEach((el) => {
    const idx = Number(el.dataset.idx);
    el.classList.toggle("is-active", idx === nextIdx);
    el.classList.toggle("is-past", nextIdx >= 0 && idx < nextIdx);
  });

  if (nextIdx >= 0 && (forceScroll || Date.now() >= lyricsUserScrollUntil)) {
    const activeEl = body.querySelector<HTMLElement>(`.lyrics-line[data-idx="${nextIdx}"]`);
    if (activeEl) {
      const centeredTop =
        activeEl.offsetTop - body.clientHeight * 0.35 + activeEl.offsetHeight / 2;
      const maxSafeTop = activeEl.offsetTop - 12;
      const targetTop = Math.max(0, Math.min(centeredTop, maxSafeTop));
      lyricsProgrammaticScrollUntil = Date.now() + (forceScroll ? 150 : 750);
      body.scrollTo({
        top: targetTop,
        behavior: forceScroll ? "auto" : "smooth",
      });
    }
  }
}

function renderLyricsPanel(): void {
  const panel = document.getElementById("lyrics-panel");
  const toggleBtn = document.getElementById("lyrics-toggle-btn");
  if (toggleBtn) {
    toggleBtn.classList.toggle("is-active", state.isLyricsOpen);
  }
  if (!panel) return;

  panel.hidden = !state.isLyricsOpen;
  panel.setAttribute("aria-label", t("lyrics.panelAria"));
  if (!state.isLyricsOpen) {
    return;
  }

  const activeTrack = getActiveTrack();
  const sourceLabel =
    state.lyricsData && state.lyricsData.found
      ? getLyricsSourceLabel(state.lyricsData.source)
      : "";
  const hasSynced =
    !state.isLoadingLyrics &&
    !state.lyricsError &&
    Boolean(state.lyricsData?.found && state.lyricsData.synced.length > 0);

  const actionsHtml = activeTrack
    ? `
      <button id="lyrics-import-btn" class="btn-icon" title="${escapeHtml(t("lyrics.importTooltip"))}" aria-label="${escapeHtml(t("lyrics.importTooltip"))}">＋</button>
      <button id="lyrics-retry-icon-btn" class="btn-icon" title="${escapeHtml(t("lyrics.retryTooltip"))}" aria-label="${escapeHtml(t("lyrics.retryTooltip"))}" ${state.isLoadingLyrics ? "disabled" : ""}>↻</button>
    `
    : "";

  let bodyHtml = "";
  if (!activeTrack) {
    bodyHtml = `
      <div class="lyrics-empty">
        <h4>${escapeHtml(t("lyrics.noTrackTitle"))}</h4>
        <p>${escapeHtml(t("lyrics.noTrackDesc"))}</p>
      </div>
    `;
  } else if (state.isLoadingLyrics) {
    bodyHtml = `
      <div class="lyrics-empty">
        <p>${escapeHtml(t("lyrics.loading"))}</p>
      </div>
    `;
  } else if (state.lyricsError) {
    bodyHtml = `
      <div class="lyrics-empty">
        <h4>${escapeHtml(t("lyrics.notFoundTitle"))}</h4>
        <p>${escapeHtml(t("notice.lyricsError", { err: state.lyricsError }))}</p>
        <div class="lyrics-empty-actions">
          <button id="lyrics-pick-lrc-btn" class="btn-primary">${escapeHtml(t("lyrics.pickLrcBtn"))}</button>
          <button id="lyrics-retry-btn" class="btn-secondary">${escapeHtml(t("lyrics.retryBtn"))}</button>
        </div>
      </div>
    `;
  } else if (!state.lyricsData || !state.lyricsData.found) {
    bodyHtml = `
      <div class="lyrics-empty">
        <h4>${escapeHtml(t("lyrics.notFoundTitle"))}</h4>
        <p>${escapeHtml(t("lyrics.notFoundDesc"))}</p>
        <div class="lyrics-empty-actions">
          <button id="lyrics-pick-lrc-btn" class="btn-primary">${escapeHtml(t("lyrics.pickLrcBtn"))}</button>
          <button id="lyrics-retry-btn" class="btn-secondary">${escapeHtml(t("lyrics.retryBtn"))}</button>
        </div>
      </div>
    `;
  } else if (state.lyricsData.instrumental) {
    bodyHtml = `
      <div class="lyrics-empty">
        <h4>${escapeHtml(t("lyrics.instrumentalTitle"))}</h4>
        <p>${escapeHtml(t("lyrics.instrumentalDesc"))}</p>
        <div class="lyrics-empty-actions">
          <button id="lyrics-pick-lrc-btn" class="btn-secondary">${escapeHtml(t("lyrics.pickLrcBtn"))}</button>
          <button id="lyrics-retry-btn" class="btn-secondary">${escapeHtml(t("lyrics.retryBtn"))}</button>
        </div>
      </div>
    `;
  } else if (state.lyricsData.synced.length > 0) {
    const linesHtml = state.lyricsData.synced
      .map((line, idx) => {
        const isActive = idx === state.activeLyricIndex;
        const isPast = state.activeLyricIndex >= 0 && idx < state.activeLyricIndex;
        const cls = isActive ? "is-active" : isPast ? "is-past" : "";
        return `<button class="lyrics-line ${cls}" type="button" data-idx="${idx}" data-time-ms="${line.time_ms}">${escapeHtml(line.text)}</button>`;
      })
      .join("");
    bodyHtml = `<div class="lyrics-lines">${linesHtml}</div>`;
  } else if (state.lyricsData.plain) {
    bodyHtml = `<div class="lyrics-plain">${escapeHtml(state.lyricsData.plain)}</div>`;
  }

  panel.innerHTML = `
    <div class="lyrics-header">
      <div class="lyrics-header-meta">
        <div class="lyrics-header-title">${escapeHtml(t("lyrics.panelTitle"))}</div>
        ${
          activeTrack
            ? `
              <div class="lyrics-track-title" title="${escapeHtml(activeTrack.title)}">${escapeHtml(activeTrack.title)}</div>
              <div class="lyrics-track-sub" title="${escapeHtml(formatArtistDisplay(activeTrack.artist))}">${escapeHtml(formatArtistDisplay(activeTrack.artist))}</div>
              ${sourceLabel ? `<div class="lyrics-source">${escapeHtml(sourceLabel)}</div>` : ""}
            `
            : ""
        }
      </div>
      <div class="lyrics-header-actions">
        ${actionsHtml}
        <button id="lyrics-close-btn" class="btn-icon" title="${escapeHtml(t("common.closeEsc"))}" aria-label="${escapeHtml(t("common.close"))}">✕</button>
      </div>
    </div>
    ${hasSynced ? `<div class="lyrics-hint">${escapeHtml(t("lyrics.seekHint"))}</div>` : ""}
    <div class="lyrics-body">${bodyHtml}</div>
  `;

  document.getElementById("lyrics-close-btn")?.addEventListener("click", () => {
    state.isLyricsOpen = false;
    renderLyricsPanel();
  });
  document.getElementById("lyrics-import-btn")?.addEventListener("click", () => {
    void handleImportLrcForCurrentTrack();
  });
  document.getElementById("lyrics-pick-lrc-btn")?.addEventListener("click", () => {
    void handleImportLrcForCurrentTrack();
  });
  document.getElementById("lyrics-retry-icon-btn")?.addEventListener("click", () => {
    void loadLyricsForCurrentTrack(true);
  });
  document.getElementById("lyrics-retry-btn")?.addEventListener("click", () => {
    void loadLyricsForCurrentTrack(true);
  });

  const bodyEl = panel.querySelector<HTMLElement>(".lyrics-body");
  if (bodyEl) {
    const pauseAutoScroll = (): void => {
      lyricsUserScrollUntil = Date.now() + LYRICS_MANUAL_SCROLL_PAUSE_MS;
    };
    bodyEl.addEventListener("wheel", pauseAutoScroll, { passive: true });
    bodyEl.addEventListener("touchstart", pauseAutoScroll, { passive: true });
    bodyEl.addEventListener("pointerdown", pauseAutoScroll, { passive: true });
    bodyEl.addEventListener(
      "scroll",
      () => {
        if (Date.now() >= lyricsProgrammaticScrollUntil) {
          pauseAutoScroll();
        }
      },
      { passive: true },
    );
  }

  panel.querySelectorAll<HTMLButtonElement>(".lyrics-line[data-time-ms]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const timeMs = Number(btn.dataset.timeMs);
      if (!Number.isFinite(timeMs)) return;
      lyricsUserScrollUntil = 0;
      const targetSec = Math.max(0, timeMs / 1000);
      state.player.position_sec = targetSec;
      syncLyricsHighlight(true);
      void seekPlayback(targetSec).catch((e) =>
        showNotice(t("notice.seekError", { err: String(e) }), "error"),
      );
    });
  });
}

async function refreshAiPromptPreviewOnly(count: number): Promise<void> {
  const seq = ++aiPromptRequestSeq;
  try {
    const text = await exportAiPrompt(state.recSourcePlaylistId, count);
    if (seq !== aiPromptRequestSeq || state.aiModal !== "export") return;
    state.aiPromptText = text;
    const preview = document.querySelector<HTMLElement>(".ai-prompt-preview");
    if (preview && preview.textContent !== text) {
      preview.textContent = text;
    }
    const copyBtn = document.getElementById("ai-copy-prompt-btn") as HTMLButtonElement | null;
    const saveBtn = document.getElementById("ai-save-prompt-btn") as HTMLButtonElement | null;
    const hasText = text.length > 0;
    if (copyBtn) copyBtn.disabled = !hasText;
    if (saveBtn) saveBtn.disabled = !hasText;
  } catch (err) {
    if (seq !== aiPromptRequestSeq || state.aiModal !== "export") return;
    showNotice(t("notice.promptError", { err: String(err) }), "error");
  }
}

async function openAiExportModal(): Promise<void> {
  if (aiPromptDebounceTimer !== null) {
    window.clearTimeout(aiPromptDebounceTimer);
    aiPromptDebounceTimer = null;
  }
  const seq = ++aiPromptRequestSeq;
  state.aiModal = "export";
  state.aiPromptText = "";
  state.isAiBusy = true;
  renderAiModal();
  try {
    const text = await exportAiPrompt(
      state.recSourcePlaylistId,
      state.aiPromptCount,
    );
    if (seq !== aiPromptRequestSeq || state.aiModal !== "export") return;
    state.aiPromptText = text;
  } catch (err) {
    if (seq !== aiPromptRequestSeq) return;
    state.aiModal = null;
    showNotice(t("notice.promptError", { err: String(err) }), "error");
  } finally {
    if (seq === aiPromptRequestSeq) {
      state.isAiBusy = false;
      renderAiModal();
    }
  }
}

async function copyTextToClipboard(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    return;
  } catch {
    const area = document.createElement("textarea");
    area.value = text;
    area.style.position = "fixed";
    area.style.opacity = "0";
    document.body.appendChild(area);
    area.select();
    document.execCommand("copy");
    document.body.removeChild(area);
  }
}

function renderAiModal(): void {
  const host = document.getElementById("modal-host");
  if (!host) return;

  if (state.aiModal === null) {
    host.innerHTML = "";
    return;
  }

  if (state.aiModal === "export") {
    const sourcePlaylist = state.playlists.find(
      (p) => p.id === state.recSourcePlaylistId,
    );
    const sourceDesc = sourcePlaylist
      ? t("ai.sourcePlaylist", {
          name: sourcePlaylist.name,
          count: sourcePlaylist.track_count,
        })
      : t("ai.sourceLibrary", { count: state.tracks.length });

    host.innerHTML = `
      <div class="modal-backdrop" id="ai-modal-backdrop">
        <div class="modal-dialog" role="dialog" aria-modal="true" aria-label="${escapeHtml(t("ai.exportTitle"))}">
          <div class="modal-header">
            <h3>${escapeHtml(t("ai.exportTitle"))}</h3>
            <button id="ai-modal-close" class="btn-icon" title="${escapeHtml(t("common.closeEsc"))}" aria-label="${escapeHtml(t("common.close"))}">✕</button>
          </div>
          <div class="modal-body">
            <div class="ai-export-controls">
              <span class="track-sub">${escapeHtml(sourceDesc)}</span>
              <label class="ai-count-label">
                ${escapeHtml(t("ai.tracksLabel"))}
                <input
                  id="ai-prompt-count"
                  class="text-input ai-count-input"
                  type="number"
                  min="1"
                  max="200"
                  step="1"
                  value="${state.aiPromptCount}"
                />
              </label>
            </div>
            <div id="ai-count-warning-wrap" class="ai-count-warning-wrap ${state.aiPromptCount > 50 ? "is-visible" : ""}">
              <div class="ai-count-warning">
                ${escapeHtml(t("ai.largeCountWarning"))}
              </div>
            </div>
            <pre class="ai-prompt-preview">${
              state.isAiBusy
                ? escapeHtml(t("ai.generatingPrompt"))
                : escapeHtml(state.aiPromptText)
            }</pre>
          </div>
          <div class="modal-footer">
            <button id="ai-save-prompt-btn" class="btn-secondary" ${state.isAiBusy || !state.aiPromptText ? "disabled" : ""}>${escapeHtml(t("ai.saveMd"))}</button>
            <button id="ai-copy-prompt-btn" class="btn-primary" ${state.isAiBusy || !state.aiPromptText ? "disabled" : ""}>${escapeHtml(t("ai.copyPrompt"))}</button>
          </div>
        </div>
      </div>
    `;

    const closeExportModal = (): void => {
      if (aiPromptDebounceTimer !== null) {
        window.clearTimeout(aiPromptDebounceTimer);
        aiPromptDebounceTimer = null;
      }
      state.aiModal = null;
      renderAiModal();
    };

    document.getElementById("ai-modal-backdrop")?.addEventListener("click", (ev) => {
      if (ev.target === ev.currentTarget) {
        closeExportModal();
      }
    });
    document.getElementById("ai-modal-close")?.addEventListener("click", () => {
      closeExportModal();
    });
    const countInput = document.getElementById("ai-prompt-count") as HTMLInputElement | null;
    const countWarningWrap = document.getElementById("ai-count-warning-wrap");
    countInput?.addEventListener("input", () => {
      const raw = Number(countInput.value);
      countWarningWrap?.classList.toggle("is-visible", Number.isFinite(raw) && raw > 50);
      if (aiPromptDebounceTimer !== null) {
        window.clearTimeout(aiPromptDebounceTimer);
      }
      aiPromptDebounceTimer = window.setTimeout(() => {
        aiPromptDebounceTimer = null;
        if (!Number.isFinite(raw) || countInput.value.trim() === "") return;
        const clamped = Math.min(200, Math.max(1, Math.round(raw)));
        if (clamped !== state.aiPromptCount) {
          state.aiPromptCount = clamped;
          void refreshAiPromptPreviewOnly(clamped);
        }
      }, 280);
    });
    countInput?.addEventListener("blur", () => {
      const raw = Number(countInput.value);
      if (!Number.isFinite(raw) || countInput.value.trim() === "") {
        countInput.value = String(state.aiPromptCount);
        countWarningWrap?.classList.toggle("is-visible", state.aiPromptCount > 50);
        return;
      }
      const clamped = Math.min(200, Math.max(1, Math.round(raw)));
      countInput.value = String(clamped);
      countWarningWrap?.classList.toggle("is-visible", clamped > 50);
      if (clamped !== state.aiPromptCount) {
        state.aiPromptCount = clamped;
        void refreshAiPromptPreviewOnly(clamped);
      }
    });
    document.getElementById("ai-copy-prompt-btn")?.addEventListener("click", () => {
      void copyTextToClipboard(state.aiPromptText)
        .then(() => {
          showNotice(t("notice.promptCopied"), "success");
        })
        .catch((err) => {
          showNotice(t("notice.promptCopyError", { err: String(err) }), "error");
        });
    });
    document.getElementById("ai-save-prompt-btn")?.addEventListener("click", () => {
      void (async () => {
        try {
          const target = await pickSavePromptFile("sonora-ai-prompt.md");
          if (!target) return;
          await saveAiPromptFile(target, state.aiPromptText);
          showNotice(t("notice.promptSaved"), "success");
        } catch (err) {
          showNotice(t("notice.promptSaveError", { err: String(err) }), "error");
        }
      })();
    });
    return;
  }

  host.innerHTML = `
    <div class="modal-backdrop" id="ai-modal-backdrop">
      <div class="modal-dialog" role="dialog" aria-modal="true" aria-label="${escapeHtml(t("ai.importAria"))}">
        <div class="modal-header">
          <h3>${escapeHtml(t("ai.importTitle"))}</h3>
          <button id="ai-modal-close" class="btn-icon" title="${escapeHtml(t("common.closeEsc"))}" aria-label="${escapeHtml(t("common.close"))}">✕</button>
        </div>
        <div class="modal-body">
          <p class="track-sub">${escapeHtml(t("ai.importHint"))}</p>
          <textarea
            id="ai-import-textarea"
            class="ai-import-textarea"
            placeholder='${escapeHtml(t("ai.importPlaceholder"))}'
            ${state.isAiBusy ? "disabled" : ""}
          >${escapeHtml(state.aiImportText)}</textarea>
          <label class="ai-checkbox-row">
            <input id="ai-enrich-covers" type="checkbox" ${state.aiEnrichCovers ? "checked" : ""} ${state.isAiBusy ? "disabled" : ""} />
            <span>${escapeHtml(t("ai.enrichCovers"))}</span>
          </label>
        </div>
        <div class="modal-footer">
          <button id="ai-load-file-btn" class="btn-secondary" ${state.isAiBusy ? "disabled" : ""}>${escapeHtml(t("ai.loadFile"))}</button>
          <button id="ai-import-submit-btn" class="btn-primary" ${state.isAiBusy ? "disabled" : ""}>
            ${state.isAiBusy ? escapeHtml(t("ai.importingBtn")) : escapeHtml(t("ai.importBtn"))}
          </button>
        </div>
      </div>
    </div>
  `;

  document.getElementById("ai-modal-backdrop")?.addEventListener("click", (ev) => {
    if (ev.target === ev.currentTarget && !state.isAiBusy) {
      state.aiModal = null;
      renderAiModal();
    }
  });
  document.getElementById("ai-modal-close")?.addEventListener("click", () => {
    if (!state.isAiBusy) {
      state.aiModal = null;
      renderAiModal();
    }
  });
  const textarea = document.getElementById("ai-import-textarea") as HTMLTextAreaElement | null;
  textarea?.addEventListener("input", () => {
    state.aiImportText = textarea.value;
  });
  document.getElementById("ai-enrich-covers")?.addEventListener("change", (ev) => {
    state.aiEnrichCovers = (ev.target as HTMLInputElement).checked;
  });
  document.getElementById("ai-load-file-btn")?.addEventListener("click", () => {
    void (async () => {
      try {
        const filePath = await pickAiJsonFile();
        if (!filePath) return;
        state.isAiBusy = true;
        renderAiModal();
        const result = await importAiRecommendationsFile(
          filePath,
          state.recSourcePlaylistId,
          state.aiEnrichCovers,
        );
        state.recommendations = result.items;
        state.selectedRecId = null;
        state.recWarning = result.warning;
        state.aiImportText = "";
        state.aiModal = null;
        state.activeTab = "recommendations";
        renderHeader();
        renderRecommendationsTab();
        renderAiModal();
        showNotice(t("notice.aiImported", { count: result.items.length }), "success");
      } catch (err) {
        showNotice(String(err), "error");
      } finally {
        state.isAiBusy = false;
        renderAiModal();
      }
    })();
  });
  document.getElementById("ai-import-submit-btn")?.addEventListener("click", () => {
    const raw = state.aiImportText.trim();
    if (!raw) {
      showNotice(t("notice.aiEmptyInput"), "warn");
      return;
    }
    void (async () => {
      state.isAiBusy = true;
      renderAiModal();
      try {
        const result = await importAiRecommendations(
          raw,
          state.recSourcePlaylistId,
          state.aiEnrichCovers,
        );
        state.recommendations = result.items;
        state.selectedRecId = null;
        state.recWarning = result.warning;
        state.aiImportText = "";
        state.aiModal = null;
        state.activeTab = "recommendations";
        renderHeader();
        renderRecommendationsTab();
        renderAiModal();
        showNotice(t("notice.aiImported", { count: result.items.length }), "success");
      } catch (err) {
        showNotice(String(err), "error");
      } finally {
        state.isAiBusy = false;
        renderAiModal();
      }
    })();
  });
}

void init();
