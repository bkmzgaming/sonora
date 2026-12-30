import {
  addTrackToPlaylist,
  createPlaylist,
  deletePlaylist,
  getAppStatus,
  getCoverUrl,
  getLibraryTracks,
  getPlayerState,
  getPlaylistTracks,
  getPlaylists,
  getRecommendations,
  importCsvPlaylist,
  onLibraryUpdated,
  onPlayerError,
  onPlayerState,
  onTrackEnded,
  onTrackStatsUpdated,
  openExternalUrl,
  pausePlayback,
  pickCsvFile,
  pickMusicFolder,
  playTrack,
  refreshRecommendations,
  removeTrack,
  removeTrackFromPlaylist,
  renamePlaylist,
  resolveUnknownTracks,
  resumePlayback,
  scanFolder,
  seekPlayback,
  setVolume,
  stopPlayback,
} from "./api";
import type {
  AppStatus,
  PlayerState,
  Playlist,
  Recommendation,
  Track,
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
};

function escapeHtml(value: string): string {
  return value
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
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
        <nav class="tabs" aria-label="Разделы">
          <button class="tab-btn active" data-tab="library">Библиотека</button>
          <button class="tab-btn" data-tab="playlists">Плейлисты</button>
          <button class="tab-btn" data-tab="recommendations">Рекомендации</button>
        </nav>
      </header>
      <div id="notice-host"></div>
      <main id="content" class="content"></main>
      <footer class="player-bar">
        <div id="player-track-info" class="player-track-info">
          <div class="player-cover-placeholder" aria-hidden="true">♪</div>
          <div class="player-meta">
            <div class="player-title">Ничего не воспроизводится</div>
            <div class="player-artist">Выберите трек из библиотеки</div>
          </div>
        </div>
        <div class="player-center">
          <div class="player-controls">
            <button id="prev-btn" class="btn-ctrl" title="Предыдущий трек">⏮</button>
            <button id="play-pause-btn" class="btn-ctrl primary" title="Воспроизвести / Пауза">▶</button>
            <button id="next-btn" class="btn-ctrl" title="Следующий трек">⏭</button>
            <button id="stop-btn" class="btn-ctrl" title="Стоп">⏹</button>
          </div>
          <div class="player-seek-row">
            <span id="player-pos" class="time-label">0:00</span>
            <input
              id="seek-slider"
              class="range-slider seek"
              type="range"
              min="0"
              max="0"
              step="0.5"
              value="0"
            />
            <span id="player-dur" class="time-label">0:00</span>
          </div>
        </div>
        <div class="player-volume">
          <span aria-hidden="true">🔊</span>
          <input
            id="volume-slider"
            class="range-slider volume"
            type="range"
            min="0"
            max="1"
            step="0.01"
            value="0.85"
          />
          <span id="volume-pct" class="volume-pct">85%</span>
        </div>
      </footer>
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

  document.getElementById("prev-btn")?.addEventListener("click", () => {
    void playAdjacentTrack(-1);
  });
  document.getElementById("next-btn")?.addEventListener("click", () => {
    void playAdjacentTrack(1);
  });
  document.getElementById("play-pause-btn")?.addEventListener("click", () => {
    void togglePlayPause();
  });
  document.getElementById("stop-btn")?.addEventListener("click", () => {
    void stopPlayback().catch((e) =>
      showNotice(`Ошибка остановки: ${String(e)}`, "error"),
    );
  });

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
      showNotice(`Ошибка перемотки: ${String(e)}`, "error"),
    );
  });
  window.addEventListener("pointerup", () => {
    state.isSeeking = false;
  });
  document.addEventListener("click", (ev) => {
    if (state.openPlaylistMenuTrackId === null) return;
    const target = ev.target as HTMLElement;
    if (!target.closest("[data-pl-menu-root]")) {
      state.openPlaylistMenuTrackId = null;
      if (state.activeTab === "library") {
        renderLibraryTab();
      }
    }
  });
  window.addEventListener("keydown", (ev) => {
    if (ev.key === "Escape") {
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
      }
    }
  });

  const volumeSlider = document.getElementById("volume-slider") as HTMLInputElement;
  volumeSlider.style.setProperty("--progress", "85%");
  volumeSlider.addEventListener("input", () => {
    const vol = Number(volumeSlider.value);
    state.player.volume = vol;
    volumeSlider.style.setProperty("--progress", `${Math.round(vol * 100)}%`);
    const pctEl = document.getElementById("volume-pct");
    if (pctEl) pctEl.textContent = `${Math.round(vol * 100)}%`;
    void setVolume(vol).catch((e) =>
      showNotice(`Ошибка громкости: ${String(e)}`, "error"),
    );
  });
}

function renderStatusFootnote(): string {
  const count = state.status?.tracks_count ?? state.tracks.length;
  const source = state.status?.recommendation_source ?? "ListenBrainz + MusicBrainz";
  const logHint = state.status?.log_path
    ? `Лог: ${state.status.log_path}`
    : "";
  return `
    <div class="status-footnote" title="${escapeHtml(logHint)}">
      <span>БД: ${count} треков · ${escapeHtml(source)}</span>
      <span>${state.status?.log_path ? "Лог: app_log.txt" : ""}</span>
    </div>
  `;
}

function renderHeader(): void {
  document.querySelectorAll<HTMLButtonElement>(".tab-btn[data-tab]").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.tab === state.activeTab);
  });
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
      <button id="notice-close-btn" class="notice-close" aria-label="Закрыть">×</button>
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
           ${state.isResolvingTags ? "Распознавание…" : `Распознать теги (${unknownCount})`}
         </button>`
      : "";

  const toolbarHtml = `
    <div class="toolbar">
      <div class="toolbar-group">
        <input
          id="search-input"
          class="text-input search-input"
          type="search"
          placeholder="Поиск по названию, артисту, альбому…"
          value="${escapeHtml(state.searchQuery)}"
        />
      </div>
      <div class="toolbar-group">
        ${resolveBtnHtml}
        <button id="add-folder-btn" class="btn-primary" ${state.isScanning ? "disabled" : ""}>
          ${state.isScanning ? "Сканирование…" : "+ Добавить папку"}
        </button>
      </div>
    </div>
  `;

  let bodyHtml = "";
  if (state.tracks.length === 0) {
    bodyHtml = `
      <section class="empty-state">
        <h2>Библиотека пуста</h2>
        <p>
          Добавьте папку с локальными аудиофайлами (MP3, FLAC, OGG, WAV), чтобы
          считать теги, обложки и начать слушать музыку.
        </p>
        <button id="empty-add-folder-btn" class="btn-primary" ${state.isScanning ? "disabled" : ""}>
          + Добавить папку
        </button>
      </section>
    `;
  } else if (filtered.length === 0) {
    bodyHtml = `
      <section class="empty-state">
        <h2>Ничего не найдено</h2>
        <p>По запросу «${escapeHtml(state.searchQuery)}» треков нет.</p>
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
                   ? `<div class="playlist-popover-empty">Сначала создайте плейлист</div>`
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
              <button class="btn-play-row" title="${isActive && state.player.is_playing ? "Пауза" : "Воспроизвести"}">${playGlyph}</button>
            </td>
            <td class="cover-cell">${coverHtml}</td>
            <td class="track-title">${escapeHtml(track.title)}</td>
            <td class="track-sub">${escapeHtml(track.artist)}</td>
            <td class="track-sub">${escapeHtml(track.album ?? "—")}</td>
            <td class="num-col">${track.duration_sec ? formatDuration(track.duration_sec) : "—"}</td>
            <td class="num-col" data-stats-id="${track.id}" title="Прослушивания / Пропуски">${track.play_count} / ${track.skip_count}</td>
            <td class="actions-col" data-pl-menu-root>
              <div class="row-actions">
                <button
                  class="btn-icon"
                  data-action="open-pl-menu"
                  data-track-id="${track.id}"
                  title="Добавить в плейлист"
                >+</button>
                <button
                  class="btn-icon-danger"
                  data-action="remove-track"
                  data-track-id="${track.id}"
                  title="Удалить из библиотеки"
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
        <span>Показано ${filtered.length} из ${state.tracks.length}</span>
        <span>MP3 · FLAC · OGG · WAV</span>
      </div>
      <table class="track-table">
        <thead>
          <tr>
            <th class="play-col"></th>
            <th class="cover-cell"></th>
            <th>Название</th>
            <th>Исполнитель</th>
            <th>Альбом</th>
            <th class="num-col">Время</th>
            <th class="num-col" title="Прослушивания / Пропуски">▶ / ⏭</th>
            <th class="actions-col"></th>
          </tr>
        </thead>
        <tbody>${rows}</tbody>
      </table>
    `;
  }

  content.innerHTML = `${toolbarHtml}${bodyHtml}${renderStatusFootnote()}`;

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
      ? `<p class="track-sub">Плейлистов пока нет. Создайте первый выше.</p>`
      : state.playlists
          .map(
            (p) => `
          <div class="playlist-item ${p.id === state.selectedPlaylistId ? "active" : ""}" data-playlist-id="${p.id}">
            <div class="playlist-item-info">
              <div class="playlist-item-name">${escapeHtml(p.name)}</div>
              <div class="playlist-item-count">Треков: ${p.track_count}</div>
            </div>
            <div class="playlist-item-actions">
              <button class="btn-icon" data-action="rename-pl" data-playlist-id="${p.id}" title="Переименовать">✎</button>
              <button class="btn-icon-danger" data-action="delete-pl" data-playlist-id="${p.id}" title="Удалить">✕</button>
            </div>
          </div>
        `,
          )
          .join("");

  let mainHtml = "";
  if (!selectedPlaylist) {
    mainHtml = `
      <section class="empty-state">
        <h2>Выберите плейлист</h2>
        <p>Создайте новый плейлист слева или выберите существующий, чтобы управлять треками и получать рекомендации по нему.</p>
      </section>
    `;
  } else {
    const existingIds = new Set(state.selectedPlaylistTracks.map((t) => t.id));
    const availableToAdd = state.tracks.filter((t) => !existingIds.has(t.id));
    const addOptions = availableToAdd
      .map(
        (t) =>
          `<option value="${t.id}">${escapeHtml(t.artist)} — ${escapeHtml(t.title)}</option>`,
      )
      .join("");

    const addBarHtml =
      availableToAdd.length > 0
        ? `<div class="playlist-add-bar">
             <select id="pl-add-track-select" class="select-input">
               <option value="">Выберите трек из библиотеки…</option>
               ${addOptions}
             </select>
             <button id="pl-add-track-btn" class="btn-secondary">+ Добавить трек</button>
           </div>`
        : "";

    const tracksHtml =
      state.selectedPlaylistTracks.length === 0
        ? `<section class="empty-state">
             <h2>Плейлист пуст</h2>
             <p>Добавьте треки из библиотеки выше или прямо из вкладки «Библиотека».</p>
           </section>`
        : `<table class="track-table">
             <thead>
               <tr>
                 <th class="play-col"></th>
                 <th class="cover-cell"></th>
                 <th>Название</th>
                 <th>Исполнитель</th>
                 <th class="num-col">Время</th>
                 <th class="num-col" title="Прослушивания / Пропуски">▶ / ⏭</th>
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
                     ? `<span class="external-dot" title="Трек из CSV — используется для рекомендаций">◦</span>`
                     : `<button class="btn-play-row">${playGlyph}</button>`;
                   const statsCellHtml = isExternal
                     ? `<span class="external-tag" title="Импортирован из CSV">CSV</span>`
                     : `${track.play_count} / ${track.skip_count}`;
                   return `
                     <tr data-track-id="${track.id}" data-external="${isExternal ? "1" : "0"}" class="${isActive ? "is-active" : ""} ${isExternal ? "is-external" : ""}">
                       <td class="play-col">${playCellHtml}</td>
                       <td class="cover-cell">${coverHtml}</td>
                       <td class="track-title">${escapeHtml(track.title)}</td>
                       <td class="track-sub">${escapeHtml(track.artist)}</td>
                       <td class="num-col">${track.duration_sec ? formatDuration(track.duration_sec) : "—"}</td>
                       <td class="num-col" data-stats-id="${track.id}">${statsCellHtml}</td>
                       <td class="actions-col single">
                         <div class="row-actions">
                           <button
                             class="btn-icon-danger"
                             data-action="remove-from-pl"
                             data-track-id="${track.id}"
                             title="Убрать из плейлиста"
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
          <div class="track-sub">Треков в плейлисте: ${selectedPlaylist.track_count}</div>
        </div>
        <button id="rec-for-pl-btn" class="btn-primary">Рекомендации по плейлисту</button>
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
            placeholder="Новый плейлист…"
          />
          <button type="submit" class="btn-primary">Создать</button>
        </form>
        <button id="import-csv-btn" class="btn-secondary btn-import-csv" ${state.isImportingCsv ? "disabled" : ""}>
          ${state.isImportingCsv ? "Импорт CSV…" : "Импорт CSV"}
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
      const nextName = window.prompt("Новое название плейлиста:", pl.name);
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
    `<option value="" ${state.recSourcePlaylistId === null ? "selected" : ""}>Вся библиотека</option>`,
    ...state.playlists.map(
      (p) =>
        `<option value="${p.id}" ${state.recSourcePlaylistId === p.id ? "selected" : ""}>Плейлист: ${escapeHtml(p.name)} (${p.track_count})</option>`,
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
        <h2>Рекомендации пока не сформированы</h2>
        <p>
          Выберите источник (вся библиотека или плейлист) и нажмите
          «Подобрать рекомендации». Подбор работает сразу через открытые
          ListenBrainz + MusicBrainz API — без ключей и регистрации.
        </p>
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
        <aside class="rec-detail-panel" aria-label="Ссылки на трек">
          <div class="rec-detail-top">
            <span class="rec-detail-label">Перейти к треку</span>
            <button id="close-rec-detail-btn" class="btn-icon" title="Закрыть (Esc)" aria-label="Закрыть панель">✕</button>
          </div>
          <div class="rec-detail-cover-wrap">
            ${renderRecCoverHtml(selectedRec.cover_url, "detail")}
          </div>
          <div class="rec-detail-meta">
            <h3 class="rec-detail-title">${escapeHtml(selectedRec.title)}</h3>
            <p class="rec-detail-artist">${escapeHtml(selectedRec.artist)}</p>
            <span class="rec-score" title="Оценка релевантности">Релевантность: ${selectedRec.score.toFixed(1)}</span>
          </div>
          <p class="rec-reason">${escapeHtml(selectedRec.reason)}</p>
          <div class="rec-detail-links">
            <button class="btn-service" data-open-url="${escapeHtml(selectedRec.links.spotify)}">
              <span>Spotify</span><span aria-hidden="true">↗</span>
            </button>
            <button class="btn-service" data-open-url="${escapeHtml(selectedRec.links.yandex_music)}">
              <span>Яндекс Музыка</span><span aria-hidden="true">↗</span>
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
              ? `<button class="btn-lastfm-link" data-open-url="${escapeHtml(selectedRec.match_url)}">Открыть на MusicBrainz ↗</button>`
              : ""
          }
        </aside>
      `
      : "";

    bodyHtml = `
      <div class="library-meta">
        <span>Рекомендовано треков: ${state.recommendations.length}</span>
        <span>Нажмите на трек, чтобы открыть панель перехода</span>
      </div>
      <div class="rec-workspace ${selectedRec ? "has-detail" : ""}">
        <div class="rec-list-pane">
          <table class="track-table">
            <thead>
              <tr>
                <th class="cover-cell"></th>
                <th>Название</th>
                <th>Исполнитель</th>
                <th>Почему рекомендовано</th>
                <th class="num-col">Оценка</th>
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
          ${state.isRefreshingRecs ? "Подбор рекомендаций…" : "Подобрать рекомендации"}
        </button>
      </div>
    </div>
    ${warningHtml}
    ${bodyHtml}
    ${renderStatusFootnote()}
  `;

  attachCoverFallbacks(content);

  document.getElementById("rec-source-select")?.addEventListener("change", (ev) => {
    const val = (ev.target as HTMLSelectElement).value;
    state.recSourcePlaylistId = val ? Number(val) : null;
  });

  document.getElementById("refresh-recs-btn")?.addEventListener("click", () => {
    void handleRefreshRecommendations();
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
          showNotice(`Не удалось открыть ссылку: ${String(e)}`, "error"),
        );
      }
    });
  });
}

function updatePlayerBar(): void {
  const track = getActiveTrack();
  const infoEl = document.getElementById("player-track-info");
  if (infoEl) {
    if (track) {
      const coverUrl = getCoverUrl(track.cover_path);
      const coverHtml = coverUrl
        ? `<img class="player-cover" src="${escapeHtml(coverUrl)}" alt="" />`
        : `<div class="player-cover-placeholder" aria-hidden="true">♪</div>`;
      infoEl.innerHTML = `
        ${coverHtml}
        <div class="player-meta">
          <div class="player-title">${escapeHtml(track.title)}</div>
          <div class="player-artist">${escapeHtml(track.artist)}</div>
        </div>
      `;
    } else {
      infoEl.innerHTML = `
        <div class="player-cover-placeholder" aria-hidden="true">♪</div>
        <div class="player-meta">
          <div class="player-title">Ничего не воспроизводится</div>
          <div class="player-artist">Выберите трек из библиотеки</div>
        </div>
      `;
    }
  }

  const playPauseBtn = document.getElementById("play-pause-btn");
  if (playPauseBtn) {
    playPauseBtn.textContent = state.player.is_playing ? "⏸" : "▶";
  }

  const dur = state.player.duration_sec > 0 ? state.player.duration_sec : 0;
  const pos = Math.min(Math.max(0, state.player.position_sec), dur || 0);

  const durEl = document.getElementById("player-dur");
  if (durEl) durEl.textContent = formatDuration(dur);

  const seekSlider = document.getElementById("seek-slider") as HTMLInputElement | null;
  if (seekSlider && !state.isSeeking) {
    seekSlider.max = String(dur > 0 ? dur : 0);
    seekSlider.value = String(pos);
    const pct = dur > 0 ? Math.min(100, Math.max(0, (pos / dur) * 100)) : 0;
    seekSlider.style.setProperty("--progress", `${pct}%`);
    const posEl = document.getElementById("player-pos");
    if (posEl) posEl.textContent = formatDuration(pos);
  }

  const volSlider = document.getElementById("volume-slider") as HTMLInputElement | null;
  const volPct = document.getElementById("volume-pct");
  if (volSlider && document.activeElement !== volSlider) {
    volSlider.value = String(state.player.volume);
    volSlider.style.setProperty("--progress", `${Math.round(state.player.volume * 100)}%`);
  }
  if (volPct) {
    volPct.textContent = `${Math.round(state.player.volume * 100)}%`;
  }
}

async function handleTrackClick(trackId: number): Promise<void> {
  try {
    if (state.player.track_id === trackId) {
      if (state.player.is_playing) {
        await pausePlayback();
      } else if (state.player.is_paused) {
        await resumePlayback();
      } else {
        await playTrack(trackId);
      }
      return;
    }
    await playTrack(trackId);
  } catch (err) {
    showNotice(`Ошибка воспроизведения: ${String(err)}`, "error");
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
      const list = getCurrentQueue();
      if (list.length > 0) {
        await playTrack(list[0].id);
      }
    }
  } catch (err) {
    showNotice(`Ошибка воспроизведения: ${String(err)}`, "error");
  }
}

async function playAdjacentTrack(
  delta: 1 | -1,
  fromTrackId?: number,
): Promise<void> {
  const list = getCurrentQueue();
  if (list.length === 0) return;

  const refId = fromTrackId ?? state.player.track_id;
  const currentIdx = list.findIndex((t) => t.id === refId);
  const nextIdx =
    currentIdx === -1 ? 0 : (currentIdx + delta + list.length) % list.length;

  try {
    await playTrack(list[nextIdx].id);
  } catch (err) {
    showNotice(`Ошибка переключения трека: ${String(err)}`, "error");
  }
}

async function handleAddFolder(): Promise<void> {
  if (state.isScanning) return;
  try {
    const folderPath = await pickMusicFolder();
    if (!folderPath) return;

    state.isScanning = true;
    renderActiveTab();
    showNotice(`Сканирование папки: ${folderPath}…`, "info");

    const summary = await scanFolder(folderPath);
    const [status, tracks] = await Promise.all([
      getAppStatus(),
      getLibraryTracks(),
    ]);
    state.status = status;
    state.tracks = tracks;

    const errSuffix =
      summary.skipped_errors > 0 ? `, пропущено: ${summary.skipped_errors}` : "";
    showNotice(
      `Сканирование завершено (файлов: ${summary.scanned_files}): добавлено ${summary.added_tracks}, обновлено ${summary.updated_tracks}${errSuffix}`,
      "success",
    );
  } catch (err) {
    showNotice(`Ошибка сканирования: ${String(err)}`, "error");
  } finally {
    state.isScanning = false;
    renderHeader();
    renderActiveTab();
  }
}

async function handleRemoveTrack(trackId: number): Promise<void> {
  try {
    if (state.player.track_id === trackId) {
      await stopPlayback();
    }
    await removeTrack(trackId);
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
    showNotice(`Не удалось удалить трек: ${String(err)}`, "error");
  }
}

async function selectPlaylist(playlistId: number): Promise<void> {
  state.selectedPlaylistId = playlistId;
  try {
    state.selectedPlaylistTracks = await getPlaylistTracks(playlistId);
  } catch (err) {
    showNotice(`Ошибка загрузки плейлиста: ${String(err)}`, "error");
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
    showNotice("Импорт CSV-таблицы…", "info");

    const summary = await importCsvPlaylist(csvPath);
    state.playlists = await getPlaylists();
    state.selectedPlaylistId = summary.playlist.id;
    state.selectedPlaylistTracks = await getPlaylistTracks(summary.playlist.id);

    const skippedSuffix =
      summary.skipped_rows > 0 ? `, пропущено: ${summary.skipped_rows}` : "";
    showNotice(
      `Импортирован плейлист «${summary.playlist.name}»: ${summary.imported_tracks} треков${skippedSuffix}. Нажмите «Рекомендации по плейлисту».`,
      "success",
    );
  } catch (err) {
    showNotice(`Ошибка импорта CSV: ${String(err)}`, "error");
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
    showNotice(`Плейлист «${created.name}» создан`, "success");
    renderActiveTab();
  } catch (err) {
    showNotice(`Ошибка создания плейлиста: ${String(err)}`, "error");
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
    showNotice(`Ошибка переименования: ${String(err)}`, "error");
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
    showNotice(`Ошибка удаления плейлиста: ${String(err)}`, "error");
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
      state.playlists.find((p) => p.id === playlistId)?.name ?? "плейлист";
    showNotice(
      added
        ? `Трек добавлен в «${plName}»`
        : `Трек уже есть в «${plName}»`,
      added ? "success" : "info",
    );
    renderActiveTab();
  } catch (err) {
    showNotice(`Ошибка добавления трека: ${String(err)}`, "error");
  }
}

async function handleRemoveTrackFromPlaylist(
  playlistId: number,
  trackId: number,
): Promise<void> {
  try {
    await removeTrackFromPlaylist(playlistId, trackId);
    state.playlists = await getPlaylists();
    state.selectedPlaylistTracks = await getPlaylistTracks(playlistId);
    renderActiveTab();
  } catch (err) {
    showNotice(`Ошибка удаления из плейлиста: ${String(err)}`, "error");
  }
}

async function handleResolveUnknownTracks(): Promise<void> {
  if (state.isResolvingTags) return;
  state.isResolvingTags = true;
  renderActiveTab();
  showNotice("Распознавание исполнителей и названий через MusicBrainz…", "info");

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
        ? `Распознано треков: ${resolved}`
        : "Новых совпадений в MusicBrainz не найдено",
      resolved > 0 ? "success" : "info",
    );
  } catch (err) {
    showNotice(`Ошибка распознавания: ${String(err)}`, "error");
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
      showNotice(`Подобрано рекомендаций: ${result.items.length}`, "success");
    }
  } catch (err) {
    state.recWarning = `Ошибка получения рекомендаций: ${String(err)}`;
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
      const activeChanged =
        state.player.track_id !== next.track_id ||
        state.player.is_playing !== next.is_playing;
      state.player = next;
      updatePlayerBar();
      if (
        activeChanged &&
        (state.activeTab === "library" || state.activeTab === "playlists")
      ) {
        renderActiveTab();
      }
    }),
    onTrackEnded((payload) => {
      void playAdjacentTrack(1, payload.track_id);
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
          renderHeader();
          if (state.activeTab === "library") {
            renderActiveTab();
          }
          showNotice(
            `Автоматически добавлены новые треки: +${payload.added_tracks}`,
            "success",
          );
        } catch {
          // Ignore transient UI refresh errors
        }
      })();
    }),
  ]);

  try {
    const [status, tracks, playlists, recs, playerState] = await Promise.all([
      getAppStatus(),
      getLibraryTracks(),
      getPlaylists(),
      getRecommendations(),
      getPlayerState(),
    ]);
    state.status = status;
    state.tracks = tracks;
    state.playlists = playlists;
    state.recommendations = recs;
    state.player = playerState;
    if (playlists.length > 0) {
      state.selectedPlaylistId = playlists[0].id;
      state.selectedPlaylistTracks = await getPlaylistTracks(playlists[0].id);
    }
  } catch (err) {
    showNotice(`Ошибка загрузки данных: ${String(err)}`, "error");
  }

  renderHeader();
  renderActiveTab();
  updatePlayerBar();
}

void init();
