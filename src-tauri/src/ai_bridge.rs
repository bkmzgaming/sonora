use crate::cleaner;
use crate::db::{Database, NewRecommendation};
use crate::listenbrainz::ListenBrainzClient;
use crate::logger;
use crate::models::{Recommendation, RecommendationResult, RecommendationUpdatedPayload, Track};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tauri::{AppHandle, Emitter};

pub const DEFAULT_PROMPT_REC_COUNT: usize = 20;
const MAX_PROMPT_REC_COUNT: usize = 200;
const MAX_PROMPT_TRACKS: usize = 120;
const TOP_PRIORITY_TRACKS: usize = 80;
const MAX_RECS_PER_ARTIST: usize = 2;
const MAX_UNIQUE_ARTISTS_IN_PROMPT: usize = 120;

#[derive(Debug, Deserialize)]
struct AiRecommendationEnvelope {
    recommendations: Vec<AiRecommendationItem>,
}

#[derive(Debug, Deserialize)]
struct AiRecommendationItem {
    #[serde(default)]
    artist: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    score: Option<f64>,
    #[serde(default)]
    reason: Option<String>,
}

fn normalized_track_key(artist: &str, title: &str) -> String {
    format!(
        "{}::{}",
        cleaner::clean_artist(artist).to_lowercase(),
        cleaner::clean_title(title).to_lowercase()
    )
}

fn round2(val: f64) -> f64 {
    (val * 100.0).round() / 100.0
}

fn format_track_line(track: &Track) -> String {
    let artist = track.artist.trim();
    let title = track.title.trim();
    let base = if artist.is_empty() || artist == cleaner::UNKNOWN_ARTIST {
        format!("- {title}")
    } else {
        format!("- {artist} — {title}")
    };
    if track.play_count > 0 || track.skip_count > 0 {
        format!("{base} [plays: {}, skips: {}]", track.play_count, track.skip_count)
    } else {
        base
    }
}

fn is_english(lang: Option<&str>) -> bool {
    matches!(
        lang.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("en")
    )
}

fn build_ai_prompt_from_tracks(
    tracks: &[Track],
    source_label: &str,
    count: usize,
    lang: Option<&str>,
) -> String {
    let en = is_english(lang);
    let target_count = if count == 0 {
        DEFAULT_PROMPT_REC_COUNT
    } else {
        count.min(MAX_PROMPT_REC_COUNT)
    };

    let selected_tracks: Vec<&Track> = if tracks.len() <= MAX_PROMPT_TRACKS {
        tracks.iter().collect()
    } else {
        let mut ranked_indices: Vec<(usize, i64, i64)> = tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (i, t.play_count * 2 - t.skip_count, t.play_count))
            .collect();
        ranked_indices.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| b.2.cmp(&a.2))
                .then_with(|| a.0.cmp(&b.0))
        });

        let mut picked: Vec<&Track> = Vec::with_capacity(MAX_PROMPT_TRACKS);
        let mut used_indices: HashSet<usize> = HashSet::new();

        for (idx, _, _) in ranked_indices.iter().take(TOP_PRIORITY_TRACKS) {
            used_indices.insert(*idx);
            picked.push(&tracks[*idx]);
        }

        let remaining_indices: Vec<usize> = (0..tracks.len())
            .filter(|i| !used_indices.contains(i))
            .collect();
        let slots = MAX_PROMPT_TRACKS.saturating_sub(picked.len());
        if slots > 0 && !remaining_indices.is_empty() {
            if remaining_indices.len() <= slots {
                for idx in remaining_indices {
                    picked.push(&tracks[idx]);
                }
            } else {
                let len = remaining_indices.len();
                for s in 0..slots {
                    let pos = (s * len) / slots;
                    picked.push(&tracks[remaining_indices[pos]]);
                }
            }
        }
        picked
    };

    let track_lines = selected_tracks
        .iter()
        .map(|t| format_track_line(t))
        .collect::<Vec<_>>()
        .join("\n");

    let mut artists_section = String::new();
    if tracks.len() > MAX_PROMPT_TRACKS {
        let mut seen_artists: HashSet<String> = HashSet::new();
        let mut unique_artists: Vec<String> = Vec::new();
        for t in tracks {
            let trimmed = t.artist.trim();
            if trimmed.is_empty() || trimmed == cleaner::UNKNOWN_ARTIST {
                continue;
            }
            let key = cleaner::clean_artist(trimmed).to_lowercase();
            if !key.is_empty() && seen_artists.insert(key) {
                unique_artists.push(trimmed.to_string());
            }
        }
        let total_unique = unique_artists.len();
        if total_unique > 0 {
            let shown: Vec<String> = unique_artists
                .into_iter()
                .take(MAX_UNIQUE_ARTISTS_IN_PROMPT)
                .collect();
            let suffix = if total_unique > shown.len() { ", ..." } else { "" };
            artists_section = if en {
                format!(
                    "\n\n### Unique artists in list (total {total_unique}):\n{}{suffix}\n",
                    shown.join(", ")
                )
            } else {
                format!(
                    "\n\n### Уникальные исполнители в списке (всего {total_unique}):\n{}{suffix}\n",
                    shown.join(", ")
                )
            };
        }
    }

    let compression_note = if en {
        if tracks.len() > MAX_PROMPT_TRACKS {
            format!(
                " (showing {} of {} tracks: top by plays + uniform sample)",
                selected_tracks.len(),
                tracks.len()
            )
        } else {
            format!(" (tracks: {})", tracks.len())
        }
    } else if tracks.len() > MAX_PROMPT_TRACKS {
        format!(
            " (показаны {} из {} треков: топ по прослушиваниям + равномерная выборка)",
            selected_tracks.len(),
            tracks.len()
        )
    } else {
        format!(" (треков: {})", tracks.len())
    };

    if en {
        return format!(
            r#"You are an experienced music curator.

Recommend {target_count} **real, existing** tracks based on {source_label}{compression_note}.

### Strict rules:
1. Only suggest real, officially released tracks (do not invent artist or track names).
2. Do not include tracks that are already in the list below.
3. At most 2 tracks per artist.
4. Respect listening stats in square brackets when present: higher `plays` means stronger preference; higher `skips` means less preferred.
5. Write `reason` concisely in English (1 short sentence).
6. Reply with **strictly valid JSON** following the schema below — no greetings, explanations, or extra text before or after the JSON.

### Response format (JSON):
```json
{{
  "recommendations": [
    {{
      "artist": "Artist Name",
      "title": "Track Title",
      "score": 9.2,
      "reason": "Short explanation in English of why this track fits"
    }}
  ]
}}
```

### Source track list:
{track_lines}{artists_section}"#
        );
    }

    format!(
        r#"Ты — опытный музыкальный куратор.

Подбери {target_count} **реально существующих** треков на основе {source_label}{compression_note}.

### Строгие правила:
1. Предлагай только реально существующие релизы (не выдумывай названия треков и артистов).
2. Не включай треки, которые уже присутствуют в списке ниже.
3. Не больше 2 треков от одного исполнителя.
4. Учитывай статистику в квадратных скобках, если она указана: больше `plays` — сильнее нравится; больше `skips` — скорее не нравится.
5. Поле `reason` пиши кратко и понятно на русском языке (1 короткое предложение).
6. Ответь **строго валидным JSON** по схеме ниже — без приветствий, пояснений и лишнего текста до или после JSON.

### Формат ответа (JSON):
```json
{{
  "recommendations": [
    {{
      "artist": "Название исполнителя",
      "title": "Название трека",
      "score": 9.2,
      "reason": "Краткое объяснение на русском, почему трек подходит"
    }}
  ]
}}
```

### Исходный список треков:
{track_lines}{artists_section}"#
    )
}

pub fn build_ai_prompt(
    db: &Database,
    playlist_id: Option<i64>,
    count: usize,
    lang: Option<&str>,
) -> Result<String, String> {
    let en = is_english(lang);
    let (tracks, source_label) = if let Some(pid) = playlist_id {
        let playlist = db
            .get_playlist_by_id(pid)
            .map_err(|e| {
                if en {
                    format!("Failed to read playlist: {e}")
                } else {
                    format!("Ошибка чтения плейлиста: {e}")
                }
            })?
            .ok_or_else(|| {
                if en {
                    "Selected playlist not found".to_string()
                } else {
                    "Выбранный плейлист не найден".to_string()
                }
            })?;
        let tracks = db.get_playlist_tracks(pid).map_err(|e| {
            if en {
                format!("Failed to read playlist tracks: {e}")
            } else {
                format!("Ошибка чтения треков плейлиста: {e}")
            }
        })?;
        let label = if en {
            format!("playlist \"{}\"", playlist.name)
        } else {
            format!("плейлиста «{}»", playlist.name)
        };
        (tracks, label)
    } else {
        let tracks = db.get_local_tracks().map_err(|e| {
            if en {
                format!("Failed to read library: {e}")
            } else {
                format!("Ошибка чтения библиотеки: {e}")
            }
        })?;
        let label = if en {
            "your entire local library".to_string()
        } else {
            "всей локальной библиотеки".to_string()
        };
        (tracks, label)
    };

    if tracks.is_empty() {
        return Err(if en {
            "No tracks in the selected source to generate a prompt.".to_string()
        } else {
            "В выбранном источнике нет треков для формирования промпта.".to_string()
        });
    }

    Ok(build_ai_prompt_from_tracks(&tracks, &source_label, count, lang))
}

fn try_parse_items(slice: &str) -> Option<Vec<AiRecommendationItem>> {
    let trimmed = slice.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(env) = serde_json::from_str::<AiRecommendationEnvelope>(trimmed) {
        return Some(env.recommendations);
    }
    if let Ok(arr) = serde_json::from_str::<Vec<AiRecommendationItem>>(trimmed) {
        return Some(arr);
    }
    None
}

fn extract_fenced_blocks(text: &str) -> Vec<&str> {
    let mut blocks = Vec::new();
    let mut rest = text;
    while let Some(start_marker) = rest.find("```") {
        let after_marker = &rest[start_marker + 3..];
        let content_start = match after_marker.find('\n') {
            Some(nl) => nl + 1,
            None => break,
        };
        let body = &after_marker[content_start..];
        if let Some(end_marker) = body.find("```") {
            blocks.push(&body[..end_marker]);
            rest = &body[end_marker + 3..];
        } else {
            break;
        }
    }
    blocks
}

fn extract_balanced_json_candidates(text: &str) -> Vec<&str> {
    let mut candidates = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let open = bytes[i];
        if open != b'{' && open != b'[' {
            i += 1;
            continue;
        }
        let close = if open == b'{' { b'}' } else { b']' };
        let start = i;
        let mut depth: usize = 0;
        let mut in_string = false;
        let mut escaped = false;
        let mut j = i;

        while j < bytes.len() {
            let b = bytes[j];
            if in_string {
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == b'"' {
                    in_string = false;
                }
            } else if b == b'"' {
                in_string = true;
            } else if b == open {
                depth += 1;
            } else if b == close {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    candidates.push(&text[start..=j]);
                    i = j;
                    break;
                }
            }
            j += 1;
        }
        i += 1;
    }

    candidates
}

pub fn parse_ai_recommendations_json(
    raw: &str,
    default_reason: &str,
) -> Result<Vec<NewRecommendation>, String> {
    let cleaned = raw.trim_start_matches('\u{feff}').trim();
    if cleaned.is_empty() {
        return Err("Вставленный текст пуст. Вставьте JSON-ответ от ИИ.".to_string());
    }

    let items = try_parse_items(cleaned)
        .or_else(|| {
            extract_fenced_blocks(cleaned)
                .into_iter()
                .find_map(try_parse_items)
        })
        .or_else(|| {
            extract_balanced_json_candidates(cleaned)
                .into_iter()
                .find_map(try_parse_items)
        })
        .ok_or_else(|| {
            "Не удалось распарсить JSON-рекомендации. Ожидается объект { \"recommendations\": [...] } или массив [...]."
                .to_string()
        })?;

    let mut parsed: Vec<NewRecommendation> = Vec::with_capacity(items.len());
    for item in items {
        let artist = item.artist.trim().to_string();
        let title = item.title.trim().to_string();
        if artist.is_empty() || title.is_empty() {
            continue;
        }
        let idx = parsed.len();
        let score = match item.score {
            Some(s) if s.is_finite() => round2(s.clamp(0.0, 10.0)),
            _ => round2((10.0 - idx as f64 * 0.2).max(0.1)),
        };
        let reason = match item.reason {
            Some(r) if !r.trim().is_empty() => r.trim().to_string(),
            _ => default_reason.to_string(),
        };
        parsed.push(NewRecommendation {
            artist,
            title,
            score,
            reason,
            match_url: None,
            cover_url: None,
        });
    }

    if parsed.is_empty() {
        return Err(
            "В JSON не найдено валидных рекомендаций с заполненными полями artist и title."
                .to_string(),
        );
    }

    Ok(parsed)
}

pub fn import_ai_recommendations_sync(
    db: &Database,
    raw_text: &str,
    playlist_id: Option<i64>,
    lang: Option<&str>,
) -> Result<RecommendationResult, String> {
    let en = is_english(lang);
    let default_reason = if let Some(pid) = playlist_id {
        match db.get_playlist_by_id(pid) {
            Ok(Some(pl)) if en => format!("Picked by AI based on playlist \"{}\"", pl.name),
            Ok(Some(pl)) => format!("Подобрано ИИ на основе плейлиста «{}»", pl.name),
            _ if en => "Picked by AI based on the selected playlist".to_string(),
            _ => "Подобрано ИИ на основе выбранного плейлиста".to_string(),
        }
    } else if en {
        "Picked by AI based on your library".to_string()
    } else {
        "Подобрано ИИ на основе вашей библиотеки".to_string()
    };

    let parsed = parse_ai_recommendations_json(raw_text, &default_reason)?;

    let local_tracks = db
        .get_local_tracks()
        .map_err(|e| format!("Ошибка чтения библиотеки: {e}"))?;
    let mut owned_keys: HashSet<String> = local_tracks
        .iter()
        .map(|t| normalized_track_key(&t.artist, &t.title))
        .collect();

    if let Some(pid) = playlist_id {
        if let Ok(pl_tracks) = db.get_playlist_tracks(pid) {
            for t in pl_tracks {
                owned_keys.insert(normalized_track_key(&t.artist, &t.title));
            }
        }
    }

    let mut seen_keys: HashSet<String> = HashSet::new();
    let mut artist_counts: HashMap<String, usize> = HashMap::new();
    let mut filtered: Vec<NewRecommendation> = Vec::new();
    let mut skipped_owned = 0usize;

    for rec in parsed {
        let track_key = normalized_track_key(&rec.artist, &rec.title);
        if owned_keys.contains(&track_key) {
            skipped_owned += 1;
            continue;
        }
        if !seen_keys.insert(track_key) {
            continue;
        }
        let cleaned_artist = cleaner::clean_artist(&rec.artist).to_lowercase();
        let artist_key = if cleaned_artist.is_empty() {
            rec.artist.trim().to_lowercase()
        } else {
            cleaned_artist
        };
        let count = artist_counts.entry(artist_key).or_insert(0);
        if *count >= MAX_RECS_PER_ARTIST {
            continue;
        }
        *count += 1;
        filtered.push(rec);
    }

    if filtered.is_empty() {
        return Err(
            "Все треки из ответа ИИ уже есть в вашей библиотеке или плейлисте.".to_string(),
        );
    }

    let saved = db
        .replace_recommendations(&filtered)
        .map_err(|e| format!("Ошибка сохранения рекомендаций: {e}"))?;

    logger::log_info(
        "ai_bridge",
        &format!(
            "Импортировано рекомендаций от ИИ: {} (пропущено уже имеющихся: {skipped_owned})",
            saved.len()
        ),
    );

    Ok(RecommendationResult {
        items: saved,
        used_cache_only: false,
        warning: None,
    })
}

pub fn spawn_cover_enrichment(
    app_handle: AppHandle,
    db: Arc<Database>,
    discovery: ListenBrainzClient,
    items: Vec<Recommendation>,
) {
    tauri::async_runtime::spawn(async move {
        let mut enriched = 0usize;
        for item in items {
            let (cover_url, match_url) = discovery
                .lookup_track_cover_and_url(&db, &item.artist, &item.title)
                .await;

            if cover_url.is_none() && match_url.is_none() {
                continue;
            }

            match db.update_recommendation_enrichment(
                item.id,
                cover_url.as_deref(),
                match_url.as_deref(),
            ) {
                Ok(false) => {
                    // Recommendations list was replaced by a newer batch — stop obsolete enrichment
                    logger::log_info(
                        "ai_bridge",
                        "Фоновая догрузка обложек остановлена: список рекомендаций обновлён",
                    );
                    break;
                }
                Ok(true) => {
                    enriched += 1;
                    let _ = app_handle.emit(
                        "recommendations:updated",
                        RecommendationUpdatedPayload {
                            id: item.id,
                            cover_url,
                            match_url,
                        },
                    );
                }
                Err(e) => {
                    logger::log_warn(
                        "ai_bridge",
                        &format!("Ошибка обновления обложки рекомендации {}: {e}", item.id),
                    );
                }
            }
        }
        if enriched > 0 {
            logger::log_info(
                "ai_bridge",
                &format!("Фоновая догрузка обложек завершена: обновлено={enriched}"),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::csv_import::CsvTrack;
    use crate::scanner::ScannedTrack;

    fn make_track(id: i64, artist: &str, title: &str, plays: i64, skips: i64) -> Track {
        Track {
            id,
            source_type: "external".to_string(),
            file_path: None,
            title: title.to_string(),
            artist: artist.to_string(),
            album: None,
            duration_sec: None,
            cover_path: None,
            play_count: plays,
            skip_count: skips,
            last_played_at: None,
        }
    }

    #[test]
    fn test_build_ai_prompt_formats_stats_and_compresses_500_tracks() {
        let small = vec![
            make_track(1, "Кино", "Группа крови", 5, 1),
            make_track(2, "Электрофорез", "Зло", 0, 0),
        ];
        let small_prompt = build_ai_prompt_from_tracks(&small, "плейлиста «Рок»", 15, Some("ru"));
        assert!(small_prompt.contains("15 **реально существующих** треков"));
        assert!(small_prompt.contains("- Кино — Группа крови [plays: 5, skips: 1]"));
        assert!(small_prompt.contains("- Электрофорез — Зло\n") || small_prompt.ends_with("- Электрофорез — Зло"));
        assert!(!small_prompt.contains("Зло [plays:"));
        assert!(!small_prompt.contains("Уникальные исполнители"));

        let mut big = Vec::with_capacity(500);
        for i in 0..500 {
            let plays = if i == 450 { 99 } else { (i % 5) as i64 };
            let skips = if i == 451 { 50 } else { 0 };
            big.push(make_track(
                i as i64 + 1,
                &format!("Artist {i}"),
                &format!("Track {i}"),
                plays,
                skips,
            ));
        }

        let big_prompt = build_ai_prompt_from_tracks(&big, "плейлиста «Большой»", 20, Some("ru"));
        let track_line_count = big_prompt
            .lines()
            .filter(|l| l.starts_with("- Artist "))
            .count();
        assert_eq!(track_line_count, MAX_PROMPT_TRACKS);
        assert!(big_prompt.contains("- Artist 450 — Track 450 [plays: 99, skips: 0]"));
        assert!(big_prompt.contains("Уникальные исполнители в списке (всего 500):"));

        let large_count_prompt = build_ai_prompt_from_tracks(&big, "плейлиста «Большой»", 120, Some("ru"));
        assert!(large_count_prompt.contains("120 **реально существующих** треков"));
    }

    #[test]
    fn test_build_ai_prompt_english_and_fallback_reason() {
        let mut big = Vec::with_capacity(130);
        for i in 0..130 {
            big.push(make_track(
                i as i64 + 1,
                &format!("Artist {i}"),
                &format!("Track {i}"),
                if i == 5 { 12 } else { 0 },
                0,
            ));
        }

        let en_prompt = build_ai_prompt_from_tracks(&big, "playlist \"Favorites\"", 25, Some("en"));
        assert!(en_prompt.contains("You are an experienced music curator."));
        assert!(en_prompt.contains("25 **real, existing** tracks based on playlist \"Favorites\""));
        assert!(en_prompt.contains("showing 120 of 130 tracks"));
        assert!(en_prompt.contains("### Unique artists in list (total 130):"));

        let db = Database::open_in_memory().expect("open in-memory db");
        let payload = r#"[{"artist":"Covenant","title":"Call the Ships to Port"}]"#;
        let res = import_ai_recommendations_sync(&db, payload, None, Some("en")).expect("import en");
        assert_eq!(res.items[0].reason, "Picked by AI based on your library");
    }

    #[test]
    fn test_parse_ai_recommendations_json_variants() {
        // 1. Clean JSON object with BOM
        let clean = "\u{feff}{\"recommendations\":[{\"artist\":\"Covenant\",\"title\":\"Call the Ships to Port\",\"score\":9.4,\"reason\":\"Классика EBM\"}]}";
        let r1 = parse_ai_recommendations_json(clean, "fallback").expect("clean json");
        assert_eq!(r1.len(), 1);
        assert_eq!(r1[0].artist, "Covenant");
        assert_eq!(r1[0].score, 9.4);
        assert_eq!(r1[0].reason, "Классика EBM");

        // 2. Wrapped in markdown ```json ... ``` fence with prose before/after
        let fenced = r#"
Вот подборка треков для тебя:

```json
{
  "recommendations": [
    { "artist": "VNV Nation", "title": "Darkangel", "score": 12.5 },
    { "artist": "  ", "title": "Skip Me" },
    { "artist": "Icon of Coil", "title": "Dead Enough for Life", "reason": "  " }
  ]
}
```

Надеюсь, понравится!
"#;
        let r2 = parse_ai_recommendations_json(fenced, "Дефолт").expect("fenced json");
        assert_eq!(r2.len(), 2);
        assert_eq!(r2[0].score, 10.0); // clamped
        assert_eq!(r2[0].reason, "Дефолт");
        assert_eq!(r2[1].score, 9.8); // 10.0 - 1 * 0.2
        assert_eq!(r2[1].reason, "Дефолт");

        // 3. Bare array with commentary around it (no fence)
        let bare = "Конечно! [{\"artist\":\"Apoptygma Berzerk\",\"title\":\"Kathy's Song\"}] Приятного прослушивания.";
        let r3 = parse_ai_recommendations_json(bare, "Подобрано ИИ").expect("bare array");
        assert_eq!(r3.len(), 1);
        assert_eq!(r3[0].artist, "Apoptygma Berzerk");
        assert_eq!(r3[0].title, "Kathy's Song");
        assert_eq!(r3[0].score, 10.0);
        assert_eq!(r3[0].reason, "Подобрано ИИ");

        // 4. Commentary containing braces before the real JSON object
        let noisy = "Примечание {не json} тут, а ниже ответ: {\"recommendations\":[{\"artist\":\"And One\",\"title\":\"Military Fashion Show\"}]} конец.";
        let r4 = parse_ai_recommendations_json(noisy, "fallback").expect("noisy json");
        assert_eq!(r4.len(), 1);
        assert_eq!(r4[0].artist, "And One");
    }

    #[test]
    fn test_import_ai_recommendations_filters_owned_and_caps_artist() {
        let db = Database::open_in_memory().expect("open in-memory db");
        db.upsert_local_tracks(&[ScannedTrack {
            file_path: "C:/Music/And One - Love.mp3".to_string(),
            title: "Love & Fingers".to_string(),
            artist: "And One".to_string(),
            album: None,
            duration_sec: Some(200),
            cover_path: None,
        }])
        .expect("insert local");

        let (pl, _) = db
            .create_playlist_from_external_tracks(
                "Favorites",
                1700000000,
                &[CsvTrack {
                    artist: "Gorillaz".to_string(),
                    title: "Clint Eastwood".to_string(),
                    album: None,
                    duration_sec: None,
                }],
            )
            .expect("create playlist");

        let payload = r#"{
          "recommendations": [
            { "artist": "And One", "title": "Love & Fingers", "score": 9.9, "reason": "local owned" },
            { "artist": "Gorillaz", "title": "Clint Eastwood", "score": 9.8, "reason": "playlist owned" },
            { "artist": "Bones", "title": "Trash", "score": 9.5, "reason": "ok 1" },
            { "artist": "BONES", "title": "Reb&Vodka", "score": 9.4, "reason": "ok 2" },
            { "artist": "Bones", "title": "WeDontBelieveYou", "score": 9.3, "reason": "capped 3" },
            { "artist": "bones", "title": "trash", "score": 9.2, "reason": "dup" },
            { "artist": "Covenant", "title": "Dead Stars", "score": 9.1, "reason": "ok" }
          ]
        }"#;

        let res = import_ai_recommendations_sync(&db, payload, Some(pl.id), Some("ru")).expect("import ok");
        let titles: Vec<&str> = res.items.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(titles, vec!["Trash", "Reb&Vodka", "Dead Stars"]);

        // Verify enrichment updates row and returns false for unknown id
        let first_id = res.items[0].id;
        assert!(db
            .update_recommendation_enrichment(
                first_id,
                Some("https://coverartarchive.org/release/abc/front-250"),
                Some("https://musicbrainz.org/recording/xyz"),
            )
            .expect("update ok"));
        assert!(!db
            .update_recommendation_enrichment(99999, Some("x"), None)
            .expect("missing ok"));

        let stored = db.get_recommendations().expect("read recs");
        let updated = stored.iter().find(|r| r.id == first_id).expect("found");
        assert_eq!(
            updated.cover_url.as_deref(),
            Some("https://coverartarchive.org/release/abc/front-250")
        );
        assert_eq!(
            updated.match_url.as_deref(),
            Some("https://musicbrainz.org/recording/xyz")
        );
    }
}
