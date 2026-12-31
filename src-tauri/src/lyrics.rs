use crate::cleaner;
use crate::db::{CachedLyrics, Database};
use crate::logger;
use crate::models::{LyricLine, Track, TrackLyrics};
use regex::Regex;
use serde::Deserialize;
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const LRCLIB_GET_URL: &str = "https://lrclib.net/api/get";
const LRCLIB_SEARCH_URL: &str = "https://lrclib.net/api/search";
const LYRICS_USER_AGENT: &str = "Sonora/0.2.1 (https://github.com/bkmzgaming/sonora)";
const MAX_LRC_FILE_BYTES: u64 = 1024 * 1024;
const NOT_FOUND_CACHE_TTL_SECS: i64 = 24 * 60 * 60;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrclibResponse {
    #[serde(default)]
    plain_lyrics: Option<String>,
    #[serde(default)]
    synced_lyrics: Option<String>,
    #[serde(default)]
    instrumental: bool,
    #[serde(default)]
    duration: Option<f64>,
}

#[derive(Clone)]
pub struct LyricsClient {
    http: reqwest::Client,
}

impl LyricsClient {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .user_agent(LYRICS_USER_AGENT)
            .timeout(Duration::from_secs(12))
            .http1_only()
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { http }
    }

    pub async fn get_lyrics(
        &self,
        db: &Database,
        track_id: i64,
        force_refresh: bool,
    ) -> Result<TrackLyrics, String> {
        let track = db
            .get_track_by_id(track_id)
            .map_err(|e| format!("Ошибка чтения трека: {e}"))?
            .ok_or_else(|| "Трек не найден".to_string())?;

        if force_refresh {
            let _ = db.delete_lyrics_cache(track_id);
        } else if let Ok(Some(cached)) = db.get_lyrics_cache(track_id) {
            if cached.source != "not_found" {
                return Ok(cached_to_track_lyrics(cached));
            }
            // Check adjacent local `.lrc` before honoring the negative cache
            if let Some(ref file_path) = track.file_path {
                if let Some(local) = try_load_adjacent_lrc(db, track_id, file_path) {
                    return Ok(local);
                }
            }
            if is_negative_cache_fresh(cached.updated_at, now_unix_secs()) {
                return Ok(empty_not_found(track_id));
            }
        }

        // 1. Check adjacent local `.lrc` file in the same directory as the audio file
        if let Some(ref file_path) = track.file_path {
            if let Some(local) = try_load_adjacent_lrc(db, track_id, file_path) {
                return Ok(local);
            }
        }

        // 2. Query LRCLIB (free, no API key required)
        let artist = cleaner::clean_artist(&track.artist);
        let title = cleaner::clean_title(&track.title);
        if artist.is_empty() || track.artist == cleaner::UNKNOWN_ARTIST || title.is_empty() {
            let _ = db.upsert_lyrics_cache(track_id, None, None, "not_found", now_unix_secs());
            return Ok(empty_not_found(track_id));
        }

        match self.fetch_lrclib(&track, &artist, &title).await {
            Ok(Some(res)) => {
                let synced_raw = res
                    .synced_lyrics
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned);
                let plain = res
                    .plain_lyrics
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .or_else(|| synced_raw.as_deref().and_then(extract_plain_from_lrc));
                let synced = synced_raw
                    .as_deref()
                    .map(parse_lrc)
                    .unwrap_or_default();

                let has_lyrics = !synced.is_empty() || plain.is_some();
                if res.instrumental && !has_lyrics {
                    let _ = db.upsert_lyrics_cache(
                        track_id,
                        None,
                        None,
                        "lrclib_instrumental",
                        now_unix_secs(),
                    );
                    return Ok(TrackLyrics {
                        track_id,
                        found: true,
                        source: "lrclib_instrumental".to_string(),
                        synced: Vec::new(),
                        plain: None,
                        instrumental: true,
                    });
                }

                if has_lyrics {
                    let _ = db.upsert_lyrics_cache(
                        track_id,
                        plain.as_deref(),
                        synced_raw.as_deref(),
                        "lrclib",
                        now_unix_secs(),
                    );
                    logger::log_info(
                        "lyrics",
                        &format!(
                            "Найден текст в LRCLIB для «{artist} — {title}» (synced={})",
                            synced.len()
                        ),
                    );
                    return Ok(TrackLyrics {
                        track_id,
                        found: true,
                        source: "lrclib".to_string(),
                        synced,
                        plain,
                        instrumental: false,
                    });
                }

                let _ = db.upsert_lyrics_cache(track_id, None, None, "not_found", now_unix_secs());
                Ok(empty_not_found(track_id))
            }
            Ok(None) => {
                // Cache negative result to avoid spamming LRCLIB on every track click
                let _ = db.upsert_lyrics_cache(track_id, None, None, "not_found", now_unix_secs());
                Ok(empty_not_found(track_id))
            }
            Err(err) => {
                logger::log_warn(
                    "lyrics",
                    &format!("Ошибка LRCLIB для «{artist} — {title}»: {err}"),
                );
                Err(err)
            }
        }
    }

    pub fn import_lrc_file(
        &self,
        db: &Database,
        track_id: i64,
        path: &Path,
    ) -> Result<TrackLyrics, String> {
        let exists = db
            .get_track_by_id(track_id)
            .map_err(|e| format!("Ошибка чтения трека: {e}"))?;
        if exists.is_none() {
            return Err("Трек не найден".to_string());
        }

        let raw = read_text_lossy(path)
            .map_err(|e| format!("Не удалось прочитать файл текста: {e}"))?;
        let trimmed = raw.trim_start_matches('\u{feff}').trim();
        if trimmed.is_empty() {
            return Err("Выбранный файл текста пуст.".to_string());
        }

        let synced = parse_lrc(trimmed);
        let synced_raw = if synced.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
        let plain = if synced.is_empty() {
            Some(trimmed.to_string())
        } else {
            extract_plain_from_lrc(trimmed)
        };

        db.upsert_lyrics_cache(
            track_id,
            plain.as_deref(),
            synced_raw.as_deref(),
            "imported_lrc",
            now_unix_secs(),
        )
        .map_err(|e| format!("Ошибка сохранения текста в кэш: {e}"))?;

        logger::log_info(
            "lyrics",
            &format!(
                "Импортирован .lrc для track_id={track_id} из «{}» (строк={})",
                path.to_string_lossy(),
                synced.len()
            ),
        );

        Ok(TrackLyrics {
            track_id,
            found: true,
            source: "imported_lrc".to_string(),
            synced,
            plain,
            instrumental: false,
        })
    }

    async fn fetch_lrclib(
        &self,
        track: &Track,
        artist: &str,
        title: &str,
    ) -> Result<Option<LrclibResponse>, String> {
        let mut params: Vec<(&str, String)> = vec![
            ("track_name", title.to_string()),
            ("artist_name", artist.to_string()),
        ];
        if let Some(ref album) = track.album {
            let trimmed = album.trim();
            if !trimmed.is_empty() {
                params.push(("album_name", trimmed.to_string()));
            }
        }
        if let Some(dur) = track.duration_sec {
            if dur > 0 {
                params.push(("duration", dur.to_string()));
            }
        }

        let resp = self
            .http
            .get(LRCLIB_GET_URL)
            .query(&params)
            .send()
            .await
            .map_err(|e| format!("Нет связи с LRCLIB: {e}"))?;

        if resp.status().is_success() {
            let parsed = resp
                .json::<LrclibResponse>()
                .await
                .map_err(|e| format!("Ошибка разбора ответа LRCLIB: {e}"))?;
            return Ok(Some(parsed));
        }

        if resp.status().as_u16() == 404 {
            return self.search_lrclib_fallback(track, artist, title).await;
        }

        Err(format!("LRCLIB вернул HTTP {}", resp.status().as_u16()))
    }

    async fn search_lrclib_fallback(
        &self,
        track: &Track,
        artist: &str,
        title: &str,
    ) -> Result<Option<LrclibResponse>, String> {
        let resp = self
            .http
            .get(LRCLIB_SEARCH_URL)
            .query(&[("track_name", title), ("artist_name", artist)])
            .send()
            .await
            .map_err(|e| format!("Нет связи с LRCLIB search: {e}"))?;

        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(format!(
                "LRCLIB search вернул HTTP {}",
                resp.status().as_u16()
            ));
        }

        let list = resp
            .json::<Vec<LrclibResponse>>()
            .await
            .map_err(|e| format!("Ошибка разбора поиска LRCLIB: {e}"))?;

        Ok(pick_best_lrclib_match(list, track.duration_sec))
    }
}

fn pick_best_lrclib_match(
    candidates: Vec<LrclibResponse>,
    target_duration: Option<i64>,
) -> Option<LrclibResponse> {
    let mut best: Option<(i32, f64, LrclibResponse)> = None;
    for item in candidates {
        let has_synced = item
            .synced_lyrics
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let has_plain = item
            .plain_lyrics
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        if !has_synced && !has_plain && !item.instrumental {
            continue;
        }

        let dur_diff = match (target_duration, item.duration) {
            (Some(t), Some(d)) if t > 0 && d > 0.0 => (d - t as f64).abs(),
            _ => 0.0,
        };
        if target_duration.is_some_and(|t| t > 0) && item.duration.is_some() && dur_diff > 8.0 {
            continue;
        }

        let priority = if has_synced {
            3
        } else if has_plain {
            2
        } else {
            1
        };

        let replace = match &best {
            None => true,
            Some((best_p, best_diff, _)) => {
                priority > *best_p || (priority == *best_p && dur_diff < *best_diff)
            }
        };
        if replace {
            best = Some((priority, dur_diff, item));
        }
    }
    best.map(|(_, _, item)| item)
}

fn cached_to_track_lyrics(cached: CachedLyrics) -> TrackLyrics {
    let track_id = cached.track_id;
    match cached.source.as_str() {
        "not_found" => empty_not_found(track_id),
        "lrclib_instrumental" => TrackLyrics {
            track_id,
            found: true,
            source: cached.source,
            synced: Vec::new(),
            plain: None,
            instrumental: true,
        },
        _ => {
            let synced = cached
                .synced_lyrics
                .as_deref()
                .map(parse_lrc)
                .unwrap_or_default();
            let plain = cached
                .plain_lyrics
                .filter(|s| !s.trim().is_empty())
                .or_else(|| cached.synced_lyrics.as_deref().and_then(extract_plain_from_lrc));
            let found = !synced.is_empty() || plain.is_some();
            TrackLyrics {
                track_id,
                found,
                source: cached.source,
                synced,
                plain,
                instrumental: false,
            }
        }
    }
}

fn empty_not_found(track_id: i64) -> TrackLyrics {
    TrackLyrics {
        track_id,
        found: false,
        source: "not_found".to_string(),
        synced: Vec::new(),
        plain: None,
        instrumental: false,
    }
}

pub fn find_adjacent_lrc(audio_path: &Path) -> Option<PathBuf> {
    let candidate = audio_path.with_extension("lrc");
    if candidate.is_file() {
        Some(candidate)
    } else {
        None
    }
}

fn is_negative_cache_fresh(updated_at: i64, now: i64) -> bool {
    now.saturating_sub(updated_at) < NOT_FOUND_CACHE_TTL_SECS
}

fn try_load_adjacent_lrc(db: &Database, track_id: i64, file_path: &str) -> Option<TrackLyrics> {
    let lrc_path = find_adjacent_lrc(Path::new(file_path))?;
    let raw = read_text_lossy(&lrc_path).ok()?;
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return None;
    }

    let synced = parse_lrc(trimmed);
    let synced_raw = if synced.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    };
    let plain = if synced.is_empty() {
        Some(trimmed.to_string())
    } else {
        extract_plain_from_lrc(trimmed)
    };

    let _ = db.upsert_lyrics_cache(
        track_id,
        plain.as_deref(),
        synced_raw.as_deref(),
        "local_lrc",
        now_unix_secs(),
    );

    logger::log_info(
        "lyrics",
        &format!(
            "Загружен локальный .lrc для track_id={track_id} ({})",
            lrc_path.to_string_lossy()
        ),
    );

    Some(TrackLyrics {
        track_id,
        found: true,
        source: "local_lrc".to_string(),
        synced,
        plain,
        instrumental: false,
    })
}

fn read_text_lossy(path: &Path) -> Result<String, std::io::Error> {
    let meta = fs::metadata(path)?;
    if meta.len() > MAX_LRC_FILE_BYTES {
        return Err(std::io::Error::new(
            ErrorKind::InvalidData,
            "Файл текста превышает допустимый размер (1 МБ)",
        ));
    }
    let file = File::open(path)?;
    let mut bytes = Vec::with_capacity(meta.len().min(MAX_LRC_FILE_BYTES) as usize);
    file.take(MAX_LRC_FILE_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_LRC_FILE_BYTES {
        return Err(std::io::Error::new(
            ErrorKind::InvalidData,
            "Файл текста превышает допустимый размер (1 МБ)",
        ));
    }
    match String::from_utf8(bytes) {
        Ok(s) => Ok(s),
        Err(e) => Ok(String::from_utf8_lossy(e.as_bytes()).into_owned()),
    }
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn timestamp_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\[(\d{1,3}):(\d{2})(?:[.:](\d{1,3}))?\]").expect("valid lrc timestamp regex")
    })
}

fn offset_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^\[offset:\s*([+-]?\d+)\s*\]$").expect("valid lrc offset regex")
    })
}

fn meta_tag_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^\[(?:ar|ti|al|au|by|length|re|ve|id|offset):[^\]]*\]$")
            .expect("valid lrc meta regex")
    })
}

pub fn parse_lrc(raw: &str) -> Vec<LyricLine> {
    let cleaned = raw.trim_start_matches('\u{feff}');
    let mut offset_ms: i64 = 0;

    for line in cleaned.lines() {
        let trimmed = line.trim();
        if let Some(caps) = offset_regex().captures(trimmed) {
            if let Ok(val) = caps[1].parse::<i64>() {
                offset_ms = val;
            }
        }
    }

    let ts_re = timestamp_regex();
    let meta_re = meta_tag_regex();
    let mut lines: Vec<LyricLine> = Vec::new();

    for raw_line in cleaned.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || meta_re.is_match(trimmed) {
            continue;
        }

        let mut timestamps: Vec<u64> = Vec::new();
        let mut last_end = 0usize;
        for caps in ts_re.captures_iter(trimmed) {
            let full = caps.get(0).unwrap();
            // Only collect leading consecutive timestamp tags
            if !trimmed[last_end..full.start()].trim().is_empty() {
                break;
            }
            let mins = caps[1].parse::<u64>().unwrap_or(0);
            let secs = caps[2].parse::<u64>().unwrap_or(0);
            let frac_ms = caps
                .get(3)
                .map(|m| {
                    let s = m.as_str();
                    match s.len() {
                        1 => s.parse::<u64>().unwrap_or(0) * 100,
                        2 => s.parse::<u64>().unwrap_or(0) * 10,
                        _ => s[..3].parse::<u64>().unwrap_or(0),
                    }
                })
                .unwrap_or(0);
            let base_ms = (mins * 60 + secs) * 1000 + frac_ms;
            let adjusted = if offset_ms >= 0 {
                base_ms.saturating_add(offset_ms as u64)
            } else {
                base_ms.saturating_sub(offset_ms.unsigned_abs())
            };
            timestamps.push(adjusted);
            last_end = full.end();
        }

        if timestamps.is_empty() {
            continue;
        }

        let text = trimmed[last_end..].trim().to_string();
        if text.is_empty() {
            continue;
        }

        for time_ms in timestamps {
            lines.push(LyricLine {
                time_ms,
                text: text.clone(),
            });
        }
    }

    lines.sort_by_key(|l| l.time_ms);
    lines
}

pub fn extract_plain_from_lrc(raw: &str) -> Option<String> {
    let cleaned = raw.trim_start_matches('\u{feff}');
    let ts_re = timestamp_regex();
    let meta_re = meta_tag_regex();
    let mut out: Vec<String> = Vec::new();

    for line in cleaned.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || meta_re.is_match(trimmed) {
            continue;
        }
        let stripped = ts_re.replace_all(trimmed, "").trim().to_string();
        if !stripped.is_empty() {
            out.push(stripped);
        }
    }

    if out.is_empty() {
        None
    } else {
        Some(out.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scanner::ScannedTrack;

    #[test]
    fn test_parse_lrc_timestamps_multi_and_offset() {
        let raw = "\u{feff}[ar:And One]\n[ti:Military Fashion Show]\n[offset:500]\n\
                   [00:10.50][01:02.125]Chorus line\n\
                   [00:05.2]Intro line\n\
                   [00:20]\n\
                   [00:15:00]Third line\n";

        let parsed = parse_lrc(raw);
        assert_eq!(parsed.len(), 4);
        assert_eq!(
            parsed[0],
            LyricLine {
                time_ms: 5700,
                text: "Intro line".to_string()
            }
        );
        assert_eq!(
            parsed[1],
            LyricLine {
                time_ms: 11000,
                text: "Chorus line".to_string()
            }
        );
        assert_eq!(
            parsed[2],
            LyricLine {
                time_ms: 15500,
                text: "Third line".to_string()
            }
        );
        assert_eq!(
            parsed[3],
            LyricLine {
                time_ms: 62625,
                text: "Chorus line".to_string()
            }
        );
    }

    #[test]
    fn test_local_lrc_and_sqlite_cache_flow() {
        let temp_dir = std::env::temp_dir().join(format!(
            "sonora_lyrics_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).expect("create temp dir");

        let audio_path = temp_dir.join("Тестовый трек.mp3");
        let lrc_path = temp_dir.join("Тестовый трек.lrc");
        let imported_lrc_path = temp_dir.join("manual.lrc");

        fs::write(&audio_path, b"fake").expect("write audio");
        fs::write(&lrc_path, "[00:01.00]First local line\n[00:03.50]Second local line\n")
            .expect("write lrc");
        fs::write(&imported_lrc_path, "[00:02.00]Imported line\n")
            .expect("write imported lrc");

        assert_eq!(find_adjacent_lrc(&audio_path), Some(lrc_path.clone()));

        let db = Database::open_in_memory().expect("open db");
        db.upsert_local_tracks(&[ScannedTrack {
            file_path: audio_path.to_string_lossy().into_owned(),
            title: "Тестовый трек".to_string(),
            artist: "Артист".to_string(),
            album: None,
            duration_sec: Some(120),
            cover_path: None,
        }])
        .expect("insert track");
        let track_id = db.get_local_tracks().expect("list")[0].id;

        // Negative cache roundtrip
        db.upsert_lyrics_cache(track_id, None, None, "not_found", 1700000000)
            .expect("cache not_found");
        let cached = db.get_lyrics_cache(track_id).expect("read").expect("exists");
        let converted = cached_to_track_lyrics(cached);
        assert!(!converted.found);
        assert_eq!(converted.source, "not_found");

        // Manual import overwrites cache
        let client = LyricsClient::new();
        let imported = client
            .import_lrc_file(&db, track_id, &imported_lrc_path)
            .expect("import lrc");
        assert!(imported.found);
        assert_eq!(imported.source, "imported_lrc");
        assert_eq!(imported.synced.len(), 1);
        assert_eq!(imported.synced[0].text, "Imported line");
        assert_eq!(imported.synced[0].time_ms, 2000);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_local_lrc_overrides_not_found_cache_and_ttl_expires() {
        assert!(is_negative_cache_fresh(1000, 1000 + NOT_FOUND_CACHE_TTL_SECS - 1));
        assert!(!is_negative_cache_fresh(1000, 1000 + NOT_FOUND_CACHE_TTL_SECS));

        let temp_dir = std::env::temp_dir().join(format!(
            "sonora_lyrics_override_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).expect("create temp dir");

        let audio_path = temp_dir.join("override.mp3");
        let lrc_path = temp_dir.join("override.lrc");
        fs::write(&audio_path, b"fake").expect("write audio");
        fs::write(&lrc_path, "[00:05.00]Found locally\n").expect("write lrc");

        let db = Database::open_in_memory().expect("open db");
        db.upsert_local_tracks(&[ScannedTrack {
            file_path: audio_path.to_string_lossy().into_owned(),
            title: "Override".to_string(),
            artist: "Artist".to_string(),
            album: None,
            duration_sec: Some(60),
            cover_path: None,
        }])
        .expect("insert track");
        let track_id = db.get_local_tracks().expect("list")[0].id;
        db.upsert_lyrics_cache(track_id, None, None, "not_found", now_unix_secs())
            .expect("cache not_found");

        let loaded = try_load_adjacent_lrc(&db, track_id, &audio_path.to_string_lossy())
            .expect("local lrc loaded");
        assert!(loaded.found);
        assert_eq!(loaded.source, "local_lrc");
        assert_eq!(loaded.synced[0].text, "Found locally");

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_read_text_lossy_rejects_oversized_file() {
        let temp_dir = std::env::temp_dir().join(format!(
            "sonora_lyrics_size_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).expect("create temp dir");
        let big = temp_dir.join("big.lrc");
        fs::write(&big, vec![b'x'; (MAX_LRC_FILE_BYTES as usize) + 1]).expect("write big");
        assert!(read_text_lossy(&big).is_err());
        let _ = fs::remove_dir_all(&temp_dir);
    }
}
