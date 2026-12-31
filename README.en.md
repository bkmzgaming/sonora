# Sonora

[Русский](./README.md) | **English**

A lightweight desktop audio player and music discovery engine for Windows built with **Rust + Tauri v2 + TypeScript**.

Local tracks play natively without blocking the UI, while music discovery supports two independent modes: free open **ListenBrainz + MusicBrainz** APIs (no API keys required) and **BYO-AI** (export a compact prompt for any external or local LLM and import the JSON response back into Sonora).

> **Performance (idle measurements on a standard Windows laptop):** **~140 MB** RAM (Private Working Set including WebView2, of which **~32 MB** is the Rust `sonora.exe` process itself) and **~0.8–2% CPU**. Installer size: **~4.7 MB**.

---

## Screenshots

### Library & bottom player bar
![Sonora Library](./docs/screenshots/en/library.png)

### Recommendations & quick-search side panel
![Sonora Recommendations](./docs/screenshots/en/recommendations.png)

### BYO-AI mode (LLM prompt export)
![Sonora BYO-AI Prompt Export](./docs/screenshots/en/byo-ai.png)

---

## Installation

Download the latest Windows installer from the [**Releases**](https://github.com/bkmzgaming/sonora/releases) page and run `Sonora_0.2.1_x64-setup.exe`. No Rust or Node.js installation is required.

*(Sonora uses the system **Microsoft Edge WebView2 Runtime**, which is pre-installed on most Windows 10/11 machines.)*

---

## Features

- **Local library**
  - Recursive folder scanning for `MP3`, `FLAC`, `OGG`, and `WAV` with full Unicode / Cyrillic and space handling on Windows.
  - Tag reading and cover art extraction via `lofty` with deduplicated local cover caching.
  - Filename noise cleanup (bitrates like `320K`, site domains, trailing numeric IDs, empty brackets, `(with ...)` / `(feat. ...)` tails) and optional MusicBrainz tag resolution.
  - Background folder watcher (every 15 seconds) automatically picks up newly added audio files.

- **Isolated audio engine & queue**
  - Powered by `rodio` / `cpal` on a dedicated OS thread (`std::thread::spawn`) with an enlarged output buffer (`4096` frames), `128 KB` file read buffering, Alt+Tab stutter protection, and `crossbeam-channel` control.
  - Automatic default output device hot-swap (including Bluetooth headphones) preserving track, seek position, volume, pause state, and EQ settings.
  - Full **Shuffle** (Fisher–Yates) and **Repeat** (`off` / `all` / `one`) modes, seek, volume with mute toggle, persisted in `localStorage`.
  - Automatic listening stats: `play_count` (`> 70%` played) and `skip_count` (`< 20%` skipped).

- **Synced Lyrics**
  - Checks local `.lrc` files adjacent to audio tracks and falls back to the free **LRCLIB API** (no API keys) with SQLite caching (`lyrics_cache`).
  - Side panel with active-line highlight, smooth autoscroll (3s pause on manual scroll), click-to-seek, `.lrc` file import, and manual retry.

- **Hybrid Equalizer**
  - Built-in zero-dependency `f64` biquad DSP engine: **Simple (10-band)** and **Parametric (up to 16 bands)** with `Auto-Preamp`, soft-knee limiter, zero-CPU bypass, and presets (`Flat`, `Rock`, `Electronic`, `Bass Boost`, `Vocal`).
  - Updates live without clicks and persists in SQLite (`app_settings`).

- **Playlists & CSV import**
  - Create, rename, and delete playlists; add or remove tracks.
  - Import external playlists from CSV files (e.g., Spotify / Exportify exports or custom `,`/`;` spreadsheets with UTF-8 BOM and Unicode support) without polluting your local library.

- **Discovery (ListenBrainz + MusicBrainz)**
  - No API keys or accounts required — uses open `labs.api.listenbrainz.org`, `api.listenbrainz.org`, and `musicbrainz.org/ws/2` endpoints.
  - 7-day SQLite response cache (`api_cache`) and polite rate limiting (`1050 ms` for MusicBrainz).
  - Diverse seed selection (up to `8` seeds, or `14` when a playlist has `> 30` unique artists), popularity filtering, and a diversity cap of at most `2` tracks per recommended artist.
  - Cover art from Cover Art Archive / Archive.org and a sticky side panel with recommendation reasons and quick-search links for **Spotify**, **Yandex Music**, **YouTube Music**, and **SoundCloud**.

- **BYO-AI mode (Prompt Export + JSON Import)**
  - Works with any external or local LLM (ChatGPT, Claude, Gemini, DeepSeek, Ollama / Qwen) — no API keys or embedded models.
  - **Prompt export:** choose `1..200` tracks (with a subtle token-usage warning above `50`), automatic compression for large playlists (`> 120` tracks → top 80 by plays/skips + uniform sample up to 120 + unique artists list), flicker-free live preview, clipboard copy, and `.md`/`.txt` export.
  - **JSON import:** paste LLM output or load a `.json`/`.txt` file (UTF-8 BOM stripped). Tolerant parser supports raw JSON objects, ```` ```json ... ``` ```` code blocks, bare arrays `[...]`, and text with commentary before/after.
  - Filters out already-owned tracks, caps at `<= 2` tracks per artist, and optionally enriches covers and MusicBrainz links in the background without closing the side panel or resetting scroll position.

- **Bilingual UI (RU / EN)**
  - Lightweight built-in dictionary (`src/i18n.ts`) with a compact `RU / EN` toggle in the header, persisted in `localStorage` (`sonora_lang`) and auto-detected from `navigator.language`.
  - Switching languages updates the UI and BYO-AI prompt language without interrupting playback or losing scroll position.

---

## BYO-AI JSON Contract

```json
{
  "recommendations": [
    {
      "artist": "Artist Name",
      "title": "Track Title",
      "score": 9.2,
      "reason": "Short explanation of why this track fits the playlist"
    }
  ]
}
```

- `score` — optional number (`0.0..=10.0`). Defaults to descending position (`10.0 - index * 0.2`).
- `reason` — optional string. Defaults to a localized message referencing the source playlist or library.

---

## Tech Stack

| Layer | Technologies |
| --- | --- |
| Shell | Tauri v2 |
| Backend | Rust, `tokio`, `crossbeam-channel`, `serde`, `serde_json` |
| Audio & tags | `rodio 0.20`, `lofty 0.22`, `walkdir`, `regex` |
| Database | `rusqlite 0.32` (SQLite `bundled`, `WAL` mode) |
| HTTP | `reqwest 0.12` (`rustls-tls`), `urlencoding` |
| Frontend | Vite 6, TypeScript, vanilla HTML/CSS (graphite minimalist UI, no heavy frameworks) |
| Windows packaging | NSIS installer (`Sonora_0.2.1_x64-setup.exe`) |

---

## Project Structure

```text
audio-discovery-player/
├── LICENSE                     # GNU GPL v3.0 license
├── README.md                   # Russian documentation
├── README.en.md                # English documentation
├── docs/
│   └── screenshots/            # UI screenshots (RU + en/)
├── build-sonora.bat            # Double-click build helper launcher
├── scripts/
│   └── build-sonora.ps1        # Interactive build menu (.exe / NSIS / tests)
├── index.html                  # Frontend entry point
├── package.json                # Vite / Tauri CLI scripts
├── src/
│   ├── api.ts                  # Tauri command, dialog, and event wrappers
│   ├── i18n.ts                 # Lightweight RU / EN dictionary
│   ├── main.ts                 # Tabs, player bar, lyrics, EQ, BYO-AI modals
│   ├── queue.ts                # Playback queue logic (Shuffle / Repeat)
│   ├── styles.css              # Graphite theme, grids, scrollbars, modals
│   └── types.ts                # Shared TypeScript interfaces
└── src-tauri/
    ├── Cargo.toml
    ├── tauri.conf.json         # Sonora app config & NSIS bundle settings
    ├── capabilities/
    │   └── default.json        # dialog:open/save and opener:open-url permissions
    └── src/
        ├── main.rs             # Entry point
        ├── lib.rs              # Tauri setup, watcher, command registration
        ├── commands.rs         # Tauri commands exposed to the frontend
        ├── models.rs           # Shared structs and event payloads
        ├── db.rs               # SQLite schema, CRUD, API cache, stats
        ├── audio.rs            # Isolated playback thread (cpal + rodio, hot-swap)
        ├── eq.rs               # Hybrid biquad equalizer with Auto-Preamp
        ├── lyrics.rs           # Local .lrc + LRCLIB API & SQLite cache
        ├── scanner.rs          # Folder scanner, tags, cover cache
        ├── cleaner.rs          # Title/artist cleanup & Lucene query builder
        ├── listenbrainz.rs     # ListenBrainz + MusicBrainz client & scoring
        ├── ai_bridge.rs        # Prompt builder, JSON parser, cover enrichment
        ├── csv_import.rs       # RFC 4180 CSV playlist parser
        └── logger.rs           # Rotating file logger
```

---

## Building from Source (Windows)

### Prerequisites
- **Rust** (stable, `x86_64-pc-windows-msvc` toolchain)
- **Visual Studio Build Tools 2022** ("Desktop development with C++" + Windows SDK)
- **Node.js** (LTS) and `npm`
- **WebView2 Runtime** (usually pre-installed on Windows 10/11)

```powershell
# Install frontend dependencies
npm install

# Run in development mode
npm run tauri -- dev

# Build frontend (TypeScript + Vite)
npm run build

# Check and test Rust backend
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml

# Build release binary + NSIS installer
npm run tauri -- build
```

Build outputs:
- Executable: `src-tauri/target/release/sonora.exe`
- Windows installer: `src-tauri/target/release/bundle/nsis/Sonora_0.2.1_x64-setup.exe`

---

## Local Data & Logs

All user data is stored locally under your Windows user profile (`identifier`: `com.audiodiscovery.player`):

- SQLite database: `%APPDATA%\com.audiodiscovery.player\library.db`
- Log file (rotated at 2 MB): `%APPDATA%\com.audiodiscovery.player\app_log.txt`
- Cached cover art: `%LOCALAPPDATA%\com.audiodiscovery.player\covers\`

---

## License

Licensed under the **GNU General Public License v3.0 (GPL-3.0)**. See [LICENSE](./LICENSE) for details.
