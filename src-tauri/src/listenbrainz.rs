use crate::cleaner;
use crate::db::{Database, NewRecommendation};
use crate::logger;
use crate::models::{ExternalSearchLinks, RecommendationResult, Track};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;
use tokio::time::Instant;

const MB_API_BASE: &str = "https://musicbrainz.org/ws/2";
const LB_API_BASE: &str = "https://api.listenbrainz.org/1";
const LB_LABS_BASE: &str = "https://labs.api.listenbrainz.org";
const LB_ALGORITHM: &str =
    "session_based_days_9000_session_300_contribution_5_threshold_15_limit_50_skip_30";
const USER_AGENT: &str =
    "Sonora/0.2.1 ( https://github.com/bkmzgaming/sonora )";

const CACHE_TTL_SECS: i64 = 7 * 24 * 60 * 60; // 7 days
const MB_RATE_LIMIT: Duration = Duration::from_millis(1050); // strict gap between MusicBrainz calls
const LB_RATE_LIMIT: Duration = Duration::from_millis(450); // ~2 req/s for ListenBrainz
const LB_RETRY_DELAY: Duration = Duration::from_millis(800);
const MB_RETRY_DELAYS: [Duration; 3] = [
    Duration::from_millis(1500),
    Duration::from_millis(2500),
    Duration::from_millis(4000),
];

const MAX_SEEDS: usize = 8;
const MAX_SEEDS_LARGE: usize = 14;
const LARGE_PLAYLIST_ARTIST_THRESHOLD: usize = 30;
const MAX_MATCHED_SIMILAR_ARTIST_SEEDS: usize = 10;
const MAX_RECS_PER_ARTIST: usize = 2;
const MAX_RESOLVE_PER_RUN: usize = 20;
const MAX_RECOMMENDATIONS: usize = 30;
const MULTI_SEED_BONUS: f64 = 0.25;
const TAG_MATCH_BONUS: f64 = 0.15;
const MAX_TAG_BONUS: f64 = 0.45;
const MIN_MB_UNSPLIT_SCORE: i64 = 80;
const MIN_MB_RELAXED_SCORE: i64 = 90;
const POPULARITY_BATCH_SIZE: usize = 50;

const MIN_TAG_LISTENS: i64 = 50;
const MIN_TAG_USERS: i64 = 15;
const MIN_GENERAL_LISTENS: i64 = 25;
const MIN_GENERAL_USERS: i64 = 8;
const MIN_CANDIDATES_AFTER_GENERAL_FILTER: usize = 10;

#[derive(Clone)]
pub struct ListenBrainzClient {
    http: reqwest::Client,
    mb_last_request: Arc<Mutex<Option<Instant>>>,
    lb_last_request: Arc<Mutex<Option<Instant>>>,
}

#[derive(Debug, Clone)]
pub struct MbRecordingMatch {
    pub recording_mbid: String,
    pub artist_mbid: Option<String>,
    pub title: String,
    pub artist: String,
    pub score: i64,
    pub tags: Vec<String>,
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MbArtistMatch {
    pub artist_mbid: String,
    pub name: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct LbSimilarRecording {
    pub recording_mbid: String,
    pub title: String,
    pub artist: String,
    pub raw_score: f64,
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LbSimilarArtist {
    pub artist_mbid: String,
    pub name: String,
    pub raw_score: f64,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecordingPopularity {
    pub total_listen_count: i64,
    pub total_user_count: i64,
}

enum FetchOutcome {
    Fresh(String),
    Stale(String),
    Unavailable(Option<String>),
}

#[derive(Debug, Clone)]
struct SeedTrack {
    track_id: i64,
    artist: String,
    title: String,
    unknown_artist: bool,
    weight: f64,
}

struct CandidateAccumulator {
    recording_mbid: Option<String>,
    artist: String,
    title: String,
    score: f64,
    match_url: Option<String>,
    cover_url: Option<String>,
    tags: HashSet<String>,
    seed_tracks: Vec<String>,
    seed_artists: Vec<String>,
    seed_tags: Vec<String>,
    distinct_seed_keys: HashSet<String>,
    from_tag_only: bool,
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Builds percent-encoded search URLs for Spotify, Yandex Music, YouTube Music, and SoundCloud.
pub fn build_external_links(artist: &str, title: &str) -> ExternalSearchLinks {
    let query = format!("{} {}", artist.trim(), title.trim());
    let encoded = urlencoding::encode(query.trim());
    ExternalSearchLinks {
        spotify: format!("https://open.spotify.com/search/{encoded}"),
        yandex_music: format!("https://music.yandex.ru/search?text={encoded}"),
        youtube_music: format!("https://music.youtube.com/search?q={encoded}"),
        soundcloud: format!("https://soundcloud.com/search?q={encoded}"),
    }
}

/// Computes recommendation seed weight from playlist presence, play count, and skip count.
pub fn compute_seed_weight(in_playlist: bool, play_count: i64, skip_count: i64) -> f64 {
    let playlist_bonus = if in_playlist { 3.0 } else { 0.0 };
    let raw = 1.0 + playlist_bonus + (play_count as f64) * 1.5 - (skip_count as f64) * 1.2;
    raw.max(0.15)
}

pub fn format_reason(
    seed_tracks: &[String],
    seed_artists: &[String],
    seed_tags: &[String],
    playlist_name: Option<&str>,
) -> String {
    let source_suffix = match playlist_name {
        Some(name) => format!("из плейлиста «{name}»"),
        None => "из вашей библиотеки".to_string(),
    };

    match seed_tracks.len() {
        0 => match seed_artists.len() {
            0 => match seed_tags.first() {
                Some(tag) => format!("Похоже по тегу «{tag}» {source_suffix}"),
                None => format!("Подобрано на основе вкуса {source_suffix}"),
            },
            1 => format!("Похоже на исполнителя «{}» {source_suffix}", seed_artists[0]),
            _ => format!(
                "Похоже на исполнителей «{}» и «{}» {source_suffix}",
                seed_artists[0], seed_artists[1]
            ),
        },
        1 => format!("Похоже на «{}» {source_suffix}", seed_tracks[0]),
        _ => format!(
            "Похоже на «{}» и «{}» {source_suffix}",
            seed_tracks[0], seed_tracks[1]
        ),
    }
}

fn normalized_track_key(artist: &str, title: &str) -> String {
    format!(
        "{}::{}",
        cleaner::clean_artist(artist).to_lowercase(),
        cleaner::clean_title(title).to_lowercase()
    )
}

fn mb_recording_url(recording_mbid: &str) -> Option<String> {
    let id = recording_mbid.trim();
    if id.is_empty() {
        None
    } else {
        Some(format!("https://musicbrainz.org/recording/{id}"))
    }
}

/// Builds a Cover Art Archive / Internet Archive 250px thumbnail URL when release MBID is known.
pub fn build_cover_url(
    caa_release_mbid: Option<&str>,
    caa_id: Option<u64>,
    release_mbid: Option<&str>,
) -> Option<String> {
    let clean_caa_mbid = caa_release_mbid.map(str::trim).filter(|s| !s.is_empty());
    let clean_rel_mbid = release_mbid.map(str::trim).filter(|s| !s.is_empty());

    if let (Some(mbid), Some(id)) = (clean_caa_mbid, caa_id.filter(|v| *v > 0)) {
        return Some(format!(
            "https://archive.org/download/mbid-{mbid}/mbid-{mbid}-{id}_thumb250.jpg"
        ));
    }

    let fallback_mbid = clean_caa_mbid.or(clean_rel_mbid)?;
    Some(format!(
        "https://coverartarchive.org/release/{fallback_mbid}/front-250"
    ))
}

fn popularity_bonus(listen_count: i64) -> f64 {
    if listen_count <= 0 {
        0.0
    } else {
        ((listen_count as f64 + 1.0).log10() * 0.2).min(1.2)
    }
}

/// Filters obscure candidates using ListenBrainz recording popularity data.
/// - `from_tag_only` candidates must meet `MIN_TAG_LISTENS` and `MIN_TAG_USERS`.
/// - Other candidates are filtered by `MIN_GENERAL_LISTENS` / `MIN_GENERAL_USERS`
///   only if at least `MIN_CANDIDATES_AFTER_GENERAL_FILTER` tracks remain (graceful fallback).
fn filter_candidates_by_popularity(
    candidates: Vec<CandidateAccumulator>,
    popularity_map: &HashMap<String, RecordingPopularity>,
) -> Vec<(CandidateAccumulator, RecordingPopularity)> {
    if popularity_map.is_empty() {
        return candidates
            .into_iter()
            .map(|c| (c, RecordingPopularity::default()))
            .collect();
    }

    let with_pop: Vec<(CandidateAccumulator, RecordingPopularity)> = candidates
        .into_iter()
        .map(|c| {
            let pop = c
                .recording_mbid
                .as_ref()
                .and_then(|id| popularity_map.get(id).copied())
                .unwrap_or_default();
            (c, pop)
        })
        .collect();

    let after_tag_filter: Vec<(CandidateAccumulator, RecordingPopularity)> = with_pop
        .into_iter()
        .filter(|(c, pop)| {
            if c.from_tag_only {
                pop.total_listen_count >= MIN_TAG_LISTENS && pop.total_user_count >= MIN_TAG_USERS
            } else {
                true
            }
        })
        .collect();

    let strict: Vec<(CandidateAccumulator, RecordingPopularity)> = after_tag_filter
        .iter()
        .filter(|(c, pop)| {
            if c.from_tag_only {
                true
            } else {
                pop.total_listen_count >= MIN_GENERAL_LISTENS
                    && pop.total_user_count >= MIN_GENERAL_USERS
            }
        })
        .map(|(c, pop)| {
            (
                CandidateAccumulator {
                    recording_mbid: c.recording_mbid.clone(),
                    artist: c.artist.clone(),
                    title: c.title.clone(),
                    score: c.score,
                    match_url: c.match_url.clone(),
                    cover_url: c.cover_url.clone(),
                    tags: c.tags.clone(),
                    seed_tracks: c.seed_tracks.clone(),
                    seed_artists: c.seed_artists.clone(),
                    seed_tags: c.seed_tags.clone(),
                    distinct_seed_keys: c.distinct_seed_keys.clone(),
                    from_tag_only: c.from_tag_only,
                },
                *pop,
            )
        })
        .collect();

    if strict.len() >= MIN_CANDIDATES_AFTER_GENERAL_FILTER {
        strict
    } else {
        after_tag_filter
    }
}

fn pick_best_relaxed_match(
    raw_query: &str,
    matches: Vec<MbRecordingMatch>,
) -> Option<MbRecordingMatch> {
    let query_words: HashSet<String> = cleaner::clean_title(raw_query)
        .replace(',', " ")
        .to_lowercase()
        .split_whitespace()
        .filter(|w| w.chars().count() >= 2)
        .map(|w| w.to_string())
        .collect();

    let eligible: Vec<MbRecordingMatch> = matches
        .into_iter()
        .filter(|m| {
            if m.score < MIN_MB_RELAXED_SCORE || m.artist.is_empty() {
                return false;
            }
            if query_words.is_empty() {
                return true;
            }
            let combined = format!("{} {}", m.artist, m.title).to_lowercase();
            let hit_count = query_words
                .iter()
                .filter(|w| combined.contains(w.as_str()))
                .count();
            // Require at least half of meaningful query words to appear in artist+title
            hit_count * 2 >= query_words.len()
        })
        .collect();

    if let Some(non_cover) = eligible
        .iter()
        .find(|m| !m.title.to_lowercase().contains("cover"))
    {
        return Some(non_cover.clone());
    }
    eligible.into_iter().next()
}

/// Scales seed count up for large playlists with many distinct artists.
fn compute_seed_limit(seeds: &[SeedTrack]) -> usize {
    let unique_artists: HashSet<String> = seeds
        .iter()
        .filter(|s| !s.unknown_artist && !s.artist.is_empty())
        .map(|s| s.artist.to_lowercase())
        .collect();
    if unique_artists.len() > LARGE_PLAYLIST_ARTIST_THRESHOLD {
        MAX_SEEDS_LARGE
    } else {
        MAX_SEEDS
    }
}

/// Caps recommended tracks per artist (case-insensitive normalized name) while preserving order.
fn limit_per_artist(
    items: Vec<NewRecommendation>,
    max_per_artist: usize,
) -> Vec<NewRecommendation> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<NewRecommendation> = Vec::with_capacity(items.len());
    for item in items {
        let cleaned = cleaner::clean_artist(&item.artist).to_lowercase();
        let key = if cleaned.is_empty() {
            item.artist.trim().to_lowercase()
        } else {
            cleaned
        };
        let count = counts.entry(key).or_insert(0);
        if *count < max_per_artist {
            *count += 1;
            out.push(item);
        }
    }
    out
}

/// Picks the best seeds up to `max_seeds`:
/// - Prioritizes distinct artists so a burst of tracks by one artist (e.g. an album added in CSV)
///   doesn't dominate all seeds.
/// - When distinct artist seeds all have the same weight (e.g. fresh CSV playlist with `play_count = 0`),
///   samples evenly across the list to capture the full taste profile.
/// - If there are fewer distinct artists than `max_seeds`, fills remaining slots with extra tracks.
fn select_diverse_seeds(mut seeds: Vec<SeedTrack>, max_seeds: usize) -> Vec<SeedTrack> {
    if seeds.len() <= max_seeds {
        seeds.sort_by(|a, b| b.weight.total_cmp(&a.weight));
        return seeds;
    }

    seeds.sort_by(|a, b| b.weight.total_cmp(&a.weight));

    let mut primary: Vec<SeedTrack> = Vec::new();
    let mut overflow: Vec<SeedTrack> = Vec::new();
    let mut seen_artists: HashSet<String> = HashSet::new();

    for seed in seeds {
        let key = if seed.unknown_artist {
            format!("__unknown__:{}", seed.track_id)
        } else {
            seed.artist.to_lowercase()
        };
        if seen_artists.insert(key) {
            primary.push(seed);
        } else {
            overflow.push(seed);
        }
    }

    let mut chosen: Vec<SeedTrack> = Vec::with_capacity(max_seeds);

    if primary.len() > max_seeds {
        let all_equal_weight = primary
            .first()
            .zip(primary.last())
            .map(|(a, b)| (a.weight - b.weight).abs() < 1e-6)
            .unwrap_or(false);

        if all_equal_weight {
            // Evenly sample across the whole playlist
            for i in 0..max_seeds {
                let idx = i * (primary.len() - 1) / (max_seeds - 1).max(1);
                chosen.push(primary[idx].clone());
            }
        } else {
            chosen.extend(primary.into_iter().take(max_seeds));
        }
    } else {
        chosen.extend(primary);
        let remaining = max_seeds.saturating_sub(chosen.len());
        chosen.extend(overflow.into_iter().take(remaining));
    }

    chosen
}

/// Picks the best MusicBrainz match for an unsplit filename, preferring originals over covers.
fn pick_best_unsplit_match(matches: Vec<MbRecordingMatch>) -> Option<MbRecordingMatch> {
    let eligible: Vec<MbRecordingMatch> = matches
        .into_iter()
        .filter(|m| m.score >= MIN_MB_UNSPLIT_SCORE && !m.artist.is_empty())
        .collect();

    if eligible.is_empty() {
        return None;
    }

    if let Some(non_cover) = eligible
        .iter()
        .find(|m| !m.title.to_lowercase().contains("cover"))
    {
        return Some(non_cover.clone());
    }
    eligible.into_iter().next()
}

// --- Serde DTOs for MusicBrainz ---

#[derive(Deserialize)]
struct MbTag {
    name: String,
    #[serde(default)]
    count: i64,
}

#[derive(Deserialize)]
struct MbArtistRef {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct MbArtistCredit {
    name: Option<String>,
    artist: Option<MbArtistRef>,
}

#[derive(Deserialize)]
struct MbReleaseRef {
    id: String,
}

#[derive(Deserialize)]
struct MbRecordingEntry {
    id: String,
    title: String,
    #[serde(default)]
    score: i64,
    #[serde(default, rename = "artist-credit")]
    artist_credit: Vec<MbArtistCredit>,
    #[serde(default)]
    tags: Vec<MbTag>,
    #[serde(default)]
    releases: Vec<MbReleaseRef>,
}

#[derive(Deserialize)]
struct MbRecordingSearchResponse {
    #[serde(default)]
    recordings: Vec<MbRecordingEntry>,
}

#[derive(Deserialize)]
struct MbArtistEntry {
    id: String,
    name: String,
    #[serde(default)]
    tags: Vec<MbTag>,
}

#[derive(Deserialize)]
struct MbArtistSearchResponse {
    #[serde(default)]
    artists: Vec<MbArtistEntry>,
}

fn extract_sorted_mb_tags(mut tags: Vec<MbTag>) -> Vec<String> {
    tags.sort_by_key(|a| std::cmp::Reverse(a.count));
    tags.into_iter()
        .map(|t| t.name.trim().to_lowercase())
        .filter(|t| !t.is_empty())
        .take(5)
        .collect()
}

pub fn parse_mb_recordings_json(raw: &str) -> Result<Vec<MbRecordingMatch>, String> {
    parse_mb_recordings_json_with_fallback(raw, None)
}

pub fn parse_mb_recordings_json_with_fallback(
    raw: &str,
    fallback_artist: Option<&str>,
) -> Result<Vec<MbRecordingMatch>, String> {
    let parsed: MbRecordingSearchResponse = serde_json::from_str(raw)
        .map_err(|e| format!("Ошибка разбора MusicBrainz recording response: {e}"))?;

    Ok(parsed
        .recordings
        .into_iter()
        .filter_map(|r| {
            let title = r.title.trim().to_string();
            if r.id.trim().is_empty() || title.is_empty() {
                return None;
            }
            let first_credit = r.artist_credit.into_iter().next();
            let (artist_mbid, artist) = match first_credit {
                Some(c) => {
                    let artist_name = c
                        .name
                        .or_else(|| c.artist.as_ref().map(|a| a.name.clone()))
                        .unwrap_or_default();
                    let mbid = c.artist.map(|a| a.id);
                    (mbid, artist_name)
                }
                None => (None, String::new()),
            };
            let final_artist = if artist.trim().is_empty() {
                fallback_artist.unwrap_or_default().trim().to_string()
            } else {
                artist.trim().to_string()
            };
            let first_release_id = r.releases.first().map(|rel| rel.id.as_str());
            let cover_url = build_cover_url(None, None, first_release_id);
            Some(MbRecordingMatch {
                recording_mbid: r.id,
                artist_mbid,
                title,
                artist: final_artist,
                score: r.score,
                tags: extract_sorted_mb_tags(r.tags),
                cover_url,
            })
        })
        .collect())
}

pub fn parse_mb_artists_json(raw: &str) -> Result<Vec<MbArtistMatch>, String> {
    let parsed: MbArtistSearchResponse = serde_json::from_str(raw)
        .map_err(|e| format!("Ошибка разбора MusicBrainz artist search: {e}"))?;

    Ok(parsed
        .artists
        .into_iter()
        .filter_map(|a| {
            let name = a.name.trim().to_string();
            if a.id.trim().is_empty() || name.is_empty() {
                None
            } else {
                Some(MbArtistMatch {
                    artist_mbid: a.id,
                    name,
                    tags: extract_sorted_mb_tags(a.tags),
                })
            }
        })
        .collect())
}

// --- Serde DTOs for ListenBrainz ---

#[derive(Serialize)]
struct LbSimilarRecordingsRequest<'a> {
    recording_mbids: &'a [String],
    algorithm: &'static str,
}

#[derive(Serialize)]
struct LbSimilarArtistsRequest<'a> {
    artist_mbids: [&'a str; 1],
    algorithm: &'static str,
}

#[derive(Serialize)]
struct LbPopularityRequest<'a> {
    recording_mbids: &'a [String],
}

#[derive(Deserialize)]
struct LbPopularityEntry {
    recording_mbid: String,
    #[serde(default)]
    total_listen_count: Option<i64>,
    #[serde(default)]
    total_user_count: Option<i64>,
}

pub fn parse_lb_popularity_json(raw: &str) -> Result<HashMap<String, RecordingPopularity>, String> {
    let entries: Vec<LbPopularityEntry> = serde_json::from_str(raw)
        .map_err(|e| format!("Ошибка разбора ListenBrainz popularity: {e}"))?;
    let mut map = HashMap::with_capacity(entries.len());
    for entry in entries {
        let id = entry.recording_mbid.trim().to_string();
        if !id.is_empty() {
            map.insert(
                id,
                RecordingPopularity {
                    total_listen_count: entry.total_listen_count.unwrap_or(0).max(0),
                    total_user_count: entry.total_user_count.unwrap_or(0).max(0),
                },
            );
        }
    }
    Ok(map)
}

#[derive(Deserialize)]
struct LbSimilarRecordingEntry {
    recording_mbid: String,
    recording_name: String,
    #[serde(default)]
    artist_credit_name: String,
    #[serde(default)]
    score: f64,
    #[serde(default)]
    caa_id: Option<u64>,
    #[serde(default)]
    caa_release_mbid: Option<String>,
    #[serde(default)]
    release_mbid: Option<String>,
}

#[derive(Deserialize)]
struct LbSimilarArtistEntry {
    artist_mbid: String,
    name: String,
    #[serde(default)]
    score: f64,
}

pub fn parse_lb_similar_recordings_json(raw: &str) -> Result<Vec<LbSimilarRecording>, String> {
    let entries: Vec<LbSimilarRecordingEntry> = serde_json::from_str(raw)
        .map_err(|e| format!("Ошибка разбора ListenBrainz similar-recordings: {e}"))?;

    Ok(entries
        .into_iter()
        .filter_map(|e| {
            let title = e.recording_name.trim().to_string();
            let artist = e.artist_credit_name.trim().to_string();
            if e.recording_mbid.trim().is_empty() || title.is_empty() || artist.is_empty() {
                None
            } else {
                Some(LbSimilarRecording {
                    recording_mbid: e.recording_mbid,
                    title,
                    artist,
                    raw_score: e.score.max(0.0),
                    cover_url: build_cover_url(
                        e.caa_release_mbid.as_deref(),
                        e.caa_id,
                        e.release_mbid.as_deref(),
                    ),
                })
            }
        })
        .collect())
}

pub fn parse_lb_similar_artists_json(raw: &str) -> Result<Vec<LbSimilarArtist>, String> {
    let entries: Vec<LbSimilarArtistEntry> = serde_json::from_str(raw)
        .map_err(|e| format!("Ошибка разбора ListenBrainz similar-artists: {e}"))?;

    Ok(entries
        .into_iter()
        .filter_map(|e| {
            let name = e.name.trim().to_string();
            if e.artist_mbid.trim().is_empty() || name.is_empty() {
                None
            } else {
                Some(LbSimilarArtist {
                    artist_mbid: e.artist_mbid,
                    name,
                    raw_score: e.score.max(0.0),
                })
            }
        })
        .collect())
}

impl ListenBrainzClient {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .http1_only()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(20))
            .user_agent(USER_AGENT)
            .build()
            .expect("failed to build reqwest client");
        Self {
            http,
            mb_last_request: Arc::new(Mutex::new(None)),
            lb_last_request: Arc::new(Mutex::new(None)),
        }
    }

    async fn wait_rate_limit(slot: &Arc<Mutex<Option<Instant>>>, interval: Duration) {
        let mut last = slot.lock().await;
        if let Some(prev) = *last {
            let elapsed = prev.elapsed();
            if elapsed < interval {
                tokio::time::sleep(interval - elapsed).await;
            }
        }
        *last = Some(Instant::now());
    }

    async fn fetch_mb_cached(
        &self,
        db: &Database,
        cache_key: &str,
        path: &str,
        query: &[(&str, String)],
    ) -> FetchOutcome {
        let now = now_unix_secs();
        if let Ok(Some(cached)) = db.get_cached_api_response(cache_key, now) {
            logger::log_info("musicbrainz", &format!("CACHE HIT: {cache_key}"));
            return FetchOutcome::Fresh(cached);
        }

        let url = format!("{MB_API_BASE}/{path}");
        let total_attempts = MB_RETRY_DELAYS.len() + 1;
        for attempt in 0..total_attempts {
            let next_delay = MB_RETRY_DELAYS.get(attempt).copied();
            Self::wait_rate_limit(&self.mb_last_request, MB_RATE_LIMIT).await;
            let resp_res = self
                .http
                .get(&url)
                .header("Accept", "application/json")
                .query(query)
                .send()
                .await;
            // Record completion timestamp so the next request waits a full interval after response finishes
            *self.mb_last_request.lock().await = Some(Instant::now());

            match resp_res {
                Ok(resp) if resp.status() == reqwest::StatusCode::SERVICE_UNAVAILABLE => {
                    if let Some(fallback_delay) = next_delay {
                        let retry_after_secs = resp
                            .headers()
                            .get(reqwest::header::RETRY_AFTER)
                            .and_then(|v| v.to_str().ok())
                            .and_then(|s| s.trim().parse::<u64>().ok())
                            .map(|s| Duration::from_secs(s.clamp(1, 6)));
                        let delay = retry_after_secs.unwrap_or(fallback_delay);
                        logger::log_info(
                            "musicbrainz",
                            &format!(
                                "HTTP 503 for {cache_key}, retry #{} after {}ms",
                                attempt + 1,
                                delay.as_millis()
                            ),
                        );
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    let msg = format!("MusicBrainz вернул статус {}", resp.status());
                    logger::log_warn("musicbrainz", &format!("{msg} ({cache_key})"));
                    return match db.get_cached_api_response_stale(cache_key) {
                        Ok(Some(stale)) => FetchOutcome::Stale(stale),
                        _ => FetchOutcome::Unavailable(Some(msg)),
                    };
                }
                Ok(resp) if resp.status().is_success() => match resp.text().await {
                    Ok(body) => {
                        let _ = db.put_cached_api_response(cache_key, &body, now + CACHE_TTL_SECS);
                        logger::log_info("musicbrainz", &format!("OK 200: {cache_key} ({} bytes)", body.len()));
                        return FetchOutcome::Fresh(body);
                    }
                    Err(e) => {
                        logger::log_error("musicbrainz", &format!("Read error for {cache_key}: {e}"));
                        return match db.get_cached_api_response_stale(cache_key) {
                            Ok(Some(stale)) => FetchOutcome::Stale(stale),
                            _ => FetchOutcome::Unavailable(Some(format!(
                                "Ошибка чтения ответа MusicBrainz: {e}"
                            ))),
                        };
                    }
                },
                Ok(resp) => {
                    let msg = format!("MusicBrainz вернул статус {}", resp.status());
                    logger::log_warn("musicbrainz", &format!("{msg} ({cache_key})"));
                    return match db.get_cached_api_response_stale(cache_key) {
                        Ok(Some(stale)) => FetchOutcome::Stale(stale),
                        _ => FetchOutcome::Unavailable(Some(msg)),
                    };
                }
                Err(e) => {
                    logger::log_warn("musicbrainz", &format!("Request error for {cache_key}: {e}"));
                    if let Some(delay) = next_delay {
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return match db.get_cached_api_response_stale(cache_key) {
                        Ok(Some(stale)) => FetchOutcome::Stale(stale),
                        _ => FetchOutcome::Unavailable(Some(format!(
                            "Нет связи с MusicBrainz: {e}"
                        ))),
                    };
                }
            }
        }

        FetchOutcome::Unavailable(Some("MusicBrainz временно недоступен".to_string()))
    }

    async fn fetch_lb_post_cached<T: Serialize>(
        &self,
        db: &Database,
        cache_key: &str,
        url: &str,
        payload: &T,
    ) -> FetchOutcome {
        let now = now_unix_secs();
        if let Ok(Some(cached)) = db.get_cached_api_response(cache_key, now) {
            return FetchOutcome::Fresh(cached);
        }

        for attempt in 0..2 {
            Self::wait_rate_limit(&self.lb_last_request, LB_RATE_LIMIT).await;
            let resp_res = self
                .http
                .post(url)
                .header("Accept", "application/json")
                .json(payload)
                .send()
                .await;

            match resp_res {
                Ok(resp) if resp.status().is_success() => match resp.text().await {
                    Ok(body) => {
                        let _ = db.put_cached_api_response(cache_key, &body, now + CACHE_TTL_SECS);
                        return FetchOutcome::Fresh(body);
                    }
                    Err(e) => {
                        return match db.get_cached_api_response_stale(cache_key) {
                            Ok(Some(stale)) => FetchOutcome::Stale(stale),
                            _ => FetchOutcome::Unavailable(Some(format!(
                                "Ошибка чтения ответа ListenBrainz: {e}"
                            ))),
                        };
                    }
                },
                Ok(resp)
                    if matches!(
                        resp.status(),
                        reqwest::StatusCode::BAD_GATEWAY
                            | reqwest::StatusCode::SERVICE_UNAVAILABLE
                            | reqwest::StatusCode::GATEWAY_TIMEOUT
                    ) && attempt == 0 =>
                {
                    tokio::time::sleep(LB_RETRY_DELAY).await;
                    continue;
                }
                Ok(resp) => {
                    let msg = format!("ListenBrainz вернул статус {}", resp.status());
                    return match db.get_cached_api_response_stale(cache_key) {
                        Ok(Some(stale)) => FetchOutcome::Stale(stale),
                        _ => FetchOutcome::Unavailable(Some(msg)),
                    };
                }
                Err(e) => {
                    if attempt == 0 {
                        tokio::time::sleep(LB_RETRY_DELAY).await;
                        continue;
                    }
                    return match db.get_cached_api_response_stale(cache_key) {
                        Ok(Some(stale)) => FetchOutcome::Stale(stale),
                        _ => FetchOutcome::Unavailable(Some(format!(
                            "Нет связи с ListenBrainz: {e}"
                        ))),
                    };
                }
            }
        }

        FetchOutcome::Unavailable(Some("ListenBrainz временно недоступен".to_string()))
    }

    async fn fetch_lb_recording_popularity(
        &self,
        db: &Database,
        mbids: &[String],
    ) -> HashMap<String, RecordingPopularity> {
        let now = now_unix_secs();
        let mut result: HashMap<String, RecordingPopularity> = HashMap::new();
        let mut missing: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        for mbid in mbids {
            let trimmed = mbid.trim();
            if trimmed.is_empty() || !seen.insert(trimmed.to_string()) {
                continue;
            }
            let key = format!("lb_pop_recording:{trimmed}");
            if let Ok(Some(cached)) = db.get_cached_api_response(&key, now) {
                if let Ok(pop) = serde_json::from_str::<RecordingPopularity>(&cached) {
                    result.insert(trimmed.to_string(), pop);
                    continue;
                }
            }
            missing.push(trimmed.to_string());
        }

        let url = format!("{LB_API_BASE}/popularity/recording");
        for chunk in missing.chunks(POPULARITY_BATCH_SIZE) {
            Self::wait_rate_limit(&self.lb_last_request, LB_RATE_LIMIT).await;
            let body = LbPopularityRequest {
                recording_mbids: chunk,
            };
            let resp_res = self
                .http
                .post(&url)
                .header("Accept", "application/json")
                .json(&body)
                .send()
                .await;

            match resp_res {
                Ok(resp) if resp.status().is_success() => {
                    if let Ok(text) = resp.text().await {
                        if let Ok(parsed) = parse_lb_popularity_json(&text) {
                            for id in chunk {
                                let pop = parsed.get(id).copied().unwrap_or_default();
                                result.insert(id.clone(), pop);
                                if let Ok(json) = serde_json::to_string(&pop) {
                                    let key = format!("lb_pop_recording:{id}");
                                    let _ = db.put_cached_api_response(
                                        &key,
                                        &json,
                                        now + CACHE_TTL_SECS,
                                    );
                                }
                            }
                        }
                    }
                }
                _ => {
                    for id in chunk {
                        let key = format!("lb_pop_recording:{id}");
                        if let Ok(Some(stale)) = db.get_cached_api_response_stale(&key) {
                            if let Ok(pop) = serde_json::from_str::<RecordingPopularity>(&stale) {
                                result.insert(id.clone(), pop);
                            }
                        }
                    }
                }
            }
        }

        result
    }

    async fn search_mb_recording(
        &self,
        db: &Database,
        artist: &str,
        title: &str,
    ) -> (Vec<MbRecordingMatch>, bool, Option<String>) {
        let key = format!(
            "mb_recording_v2:{}:{}",
            artist.to_lowercase(),
            title.to_lowercase()
        );
        let lucene = format!(
            "recording:\"{}\" AND artist:\"{}\"",
            cleaner::escape_lucene(title),
            cleaner::escape_lucene(artist)
        );
        let query = [
            ("query", lucene),
            ("fmt", "json".to_string()),
            ("limit", "5".to_string()),
        ];

        match self.fetch_mb_cached(db, &key, "recording/", &query).await {
            FetchOutcome::Fresh(raw) => (
                parse_mb_recordings_json(&raw).unwrap_or_default(),
                false,
                None,
            ),
            FetchOutcome::Stale(raw) => (
                parse_mb_recordings_json(&raw).unwrap_or_default(),
                true,
                None,
            ),
            FetchOutcome::Unavailable(err) => (Vec::new(), false, err),
        }
    }

    async fn search_mb_recording_unsplit(
        &self,
        db: &Database,
        raw_title: &str,
    ) -> (Option<MbRecordingMatch>, bool, Option<String>) {
        let cleaned = cleaner::clean_title(raw_title);
        if cleaned.is_empty() {
            return (None, false, None);
        }
        let key = format!("mb_recording_unsplit_v2:{}", cleaned.to_lowercase());
        let lucene = cleaner::build_smart_split_lucene_query(&cleaned);
        logger::log_info(
            "resolver",
            &format!("Поиск unsplit для «{cleaned}» | Lucene: {lucene}"),
        );
        let query = [
            ("query", lucene),
            ("fmt", "json".to_string()),
            ("limit", "5".to_string()),
        ];

        let (strict_match, stale_strict, err_strict) =
            match self.fetch_mb_cached(db, &key, "recording/", &query).await {
                FetchOutcome::Fresh(raw) => {
                    let list = parse_mb_recordings_json(&raw).unwrap_or_default();
                    let chosen = pick_best_unsplit_match(list);
                    if let Some(ref m) = chosen {
                        let cross_key = format!(
                            "mb_recording_v2:{}:{}",
                            cleaner::clean_artist(&m.artist).to_lowercase(),
                            cleaner::clean_title(&m.title).to_lowercase()
                        );
                        let _ = db.put_cached_api_response(
                            &cross_key,
                            &raw,
                            now_unix_secs() + CACHE_TTL_SECS,
                        );
                    }
                    (chosen, false, None)
                }
                FetchOutcome::Stale(raw) => {
                    let list = parse_mb_recordings_json(&raw).unwrap_or_default();
                    let chosen = pick_best_unsplit_match(list);
                    (chosen, true, None)
                }
                FetchOutcome::Unavailable(err) => (None, false, err),
            };

        if let Some(m) = strict_match {
            logger::log_info(
                "resolver",
                &format!(
                    "Совпадение (strict): «{}» -> {} — {} (score={})",
                    cleaned, m.artist, m.title, m.score
                ),
            );
            return (Some(m), stale_strict, err_strict);
        }

        // Relaxed fallback (handles punctuation differences like `AP ENT` vs `AP$ENT`)
        let relaxed_lucene = cleaner::build_relaxed_lucene_query(&cleaned);
        if relaxed_lucene.is_empty() {
            return (None, stale_strict, err_strict);
        }
        let relaxed_key = format!("mb_recording_unsplit_relaxed:{}", cleaned.to_lowercase());
        logger::log_info(
            "resolver",
            &format!("Strict не нашёл «{cleaned}», пробуем relaxed: {relaxed_lucene}"),
        );
        let relaxed_query = [
            ("query", relaxed_lucene),
            ("fmt", "json".to_string()),
            ("limit", "5".to_string()),
        ];

        let (relaxed_match, stale_rel, err_rel) = match self
            .fetch_mb_cached(db, &relaxed_key, "recording/", &relaxed_query)
            .await
        {
            FetchOutcome::Fresh(raw) => {
                let list = parse_mb_recordings_json(&raw).unwrap_or_default();
                let chosen = pick_best_relaxed_match(&cleaned, list);
                if let Some(ref m) = chosen {
                    let cross_key = format!(
                        "mb_recording_v2:{}:{}",
                        cleaner::clean_artist(&m.artist).to_lowercase(),
                        cleaner::clean_title(&m.title).to_lowercase()
                    );
                    let _ = db.put_cached_api_response(
                        &cross_key,
                        &raw,
                        now_unix_secs() + CACHE_TTL_SECS,
                    );
                }
                (chosen, false, None)
            }
            FetchOutcome::Stale(raw) => {
                let list = parse_mb_recordings_json(&raw).unwrap_or_default();
                let chosen = pick_best_relaxed_match(&cleaned, list);
                (chosen, true, None)
            }
            FetchOutcome::Unavailable(err) => (None, false, err),
        };

        if let Some(ref m) = relaxed_match {
            logger::log_info(
                "resolver",
                &format!(
                    "Совпадение (relaxed): «{}» -> {} — {} (score={})",
                    cleaned, m.artist, m.title, m.score
                ),
            );
        } else {
            logger::log_warn("resolver", &format!("Не удалось распознать «{cleaned}»"));
        }

        (
            relaxed_match,
            stale_strict || stale_rel,
            err_strict.or(err_rel),
        )
    }

    async fn search_mb_artist(
        &self,
        db: &Database,
        artist: &str,
    ) -> (Option<MbArtistMatch>, bool, Option<String>) {
        let key = format!("mb_artist:{}", artist.to_lowercase());
        let lucene = format!("artist:\"{}\"", cleaner::escape_lucene(artist));
        let query = [
            ("query", lucene),
            ("fmt", "json".to_string()),
            ("limit", "2".to_string()),
        ];

        match self.fetch_mb_cached(db, &key, "artist/", &query).await {
            FetchOutcome::Fresh(raw) => (
                parse_mb_artists_json(&raw)
                    .ok()
                    .and_then(|mut v| v.drain(..).next()),
                false,
                None,
            ),
            FetchOutcome::Stale(raw) => (
                parse_mb_artists_json(&raw)
                    .ok()
                    .and_then(|mut v| v.drain(..).next()),
                true,
                None,
            ),
            FetchOutcome::Unavailable(err) => (None, false, err),
        }
    }

    async fn fetch_mb_artist_recordings(
        &self,
        db: &Database,
        artist_mbid: &str,
        fallback_artist: &str,
    ) -> (Vec<MbRecordingMatch>, bool, Option<String>) {
        let key = format!("mb_artist_recordings_v2:{artist_mbid}");
        let query = [
            ("query", format!("arid:{artist_mbid}")),
            ("limit", "25".to_string()),
            ("fmt", "json".to_string()),
        ];

        match self.fetch_mb_cached(db, &key, "recording/", &query).await {
            FetchOutcome::Fresh(raw) => (
                parse_mb_recordings_json_with_fallback(&raw, Some(fallback_artist))
                    .unwrap_or_default(),
                false,
                None,
            ),
            FetchOutcome::Stale(raw) => (
                parse_mb_recordings_json_with_fallback(&raw, Some(fallback_artist))
                    .unwrap_or_default(),
                true,
                None,
            ),
            FetchOutcome::Unavailable(err) => (Vec::new(), false, err),
        }
    }

    async fn search_mb_recordings_by_tag(
        &self,
        db: &Database,
        tag: &str,
    ) -> (Vec<MbRecordingMatch>, bool, Option<String>) {
        let key = format!("mb_tag_recordings:{}", tag.to_lowercase());
        let lucene = format!("tag:\"{}\"", cleaner::escape_lucene(tag));
        let query = [
            ("query", lucene),
            ("fmt", "json".to_string()),
            ("limit", "25".to_string()),
        ];

        match self.fetch_mb_cached(db, &key, "recording/", &query).await {
            FetchOutcome::Fresh(raw) => (
                parse_mb_recordings_json(&raw).unwrap_or_default(),
                false,
                None,
            ),
            FetchOutcome::Stale(raw) => (
                parse_mb_recordings_json(&raw).unwrap_or_default(),
                true,
                None,
            ),
            FetchOutcome::Unavailable(err) => (Vec::new(), false, err),
        }
    }

    async fn fetch_lb_similar_recordings(
        &self,
        db: &Database,
        recording_mbids: &[String],
    ) -> (Vec<LbSimilarRecording>, bool, Option<String>) {
        if recording_mbids.is_empty() {
            return (Vec::new(), false, None);
        }
        let key = format!("lb_similar_recording:{}", recording_mbids.join(","));
        let url = format!("{LB_LABS_BASE}/similar-recordings/json");
        let body = [LbSimilarRecordingsRequest {
            recording_mbids,
            algorithm: LB_ALGORITHM,
        }];

        match self.fetch_lb_post_cached(db, &key, &url, &body).await {
            FetchOutcome::Fresh(raw) => (
                parse_lb_similar_recordings_json(&raw).unwrap_or_default(),
                false,
                None,
            ),
            FetchOutcome::Stale(raw) => (
                parse_lb_similar_recordings_json(&raw).unwrap_or_default(),
                true,
                None,
            ),
            FetchOutcome::Unavailable(err) => (Vec::new(), false, err),
        }
    }

    async fn fetch_lb_similar_artists(
        &self,
        db: &Database,
        artist_mbid: &str,
    ) -> (Vec<LbSimilarArtist>, bool, Option<String>) {
        let key = format!("lb_similar_artist:{artist_mbid}");
        let url = format!("{LB_LABS_BASE}/similar-artists/json");
        let body = [LbSimilarArtistsRequest {
            artist_mbids: [artist_mbid],
            algorithm: LB_ALGORITHM,
        }];

        match self.fetch_lb_post_cached(db, &key, &url, &body).await {
            FetchOutcome::Fresh(raw) => (
                parse_lb_similar_artists_json(&raw).unwrap_or_default(),
                false,
                None,
            ),
            FetchOutcome::Stale(raw) => (
                parse_lb_similar_artists_json(&raw).unwrap_or_default(),
                true,
                None,
            ),
            FetchOutcome::Unavailable(err) => (Vec::new(), false, err),
        }
    }

    /// Cleans local tracks and tries to identify remaining `UNKNOWN_ARTIST` tracks
    /// via MusicBrainz smart-split search (up to `MAX_RESOLVE_PER_RUN` tracks per call).
    pub async fn resolve_unknown_tracks(&self, db: &Database) -> Result<usize, String> {
        let mut resolved = db
            .repair_unparsed_local_tracks()
            .map_err(|e| format!("Ошибка локальной очистки треков: {e}"))?;

        let local_tracks = db
            .get_local_tracks()
            .map_err(|e| format!("Ошибка чтения библиотеки: {e}"))?;

        let unknowns: Vec<Track> = local_tracks
            .into_iter()
            .filter(|t| t.artist == cleaner::UNKNOWN_ARTIST)
            .take(MAX_RESOLVE_PER_RUN)
            .collect();

        for track in unknowns {
            let (matched, _, _) = self.search_mb_recording_unsplit(db, &track.title).await;
            if let Some(m) = matched {
                if db
                    .update_track_metadata(track.id, &m.artist, &m.title)
                    .unwrap_or(false)
                {
                    resolved += 1;
                }
            }
        }

        Ok(resolved)
    }

    pub async fn generate_recommendations(
        &self,
        db: &Database,
        playlist_id: Option<i64>,
    ) -> Result<RecommendationResult, String> {
        let _ = db.repair_unparsed_local_tracks();

        let local_tracks = db
            .get_local_tracks()
            .map_err(|e| format!("Ошибка чтения библиотеки: {e}"))?;

        let (source_tracks, playlist_name): (Vec<Track>, Option<String>) =
            if let Some(pid) = playlist_id {
                let playlist = db
                    .get_playlist_by_id(pid)
                    .map_err(|e| format!("Ошибка чтения плейлиста: {e}"))?
                    .ok_or_else(|| "Выбранный плейлист не найден".to_string())?;
                let tracks = db
                    .get_playlist_tracks(pid)
                    .map_err(|e| format!("Ошибка чтения треков плейлиста: {e}"))?;
                (tracks, Some(playlist.name))
            } else {
                (local_tracks.clone(), None)
            };

        if source_tracks.is_empty() {
            let msg = if playlist_name.is_some() {
                "В выбранном плейлисте нет треков. Добавьте локальные треки и повторите."
            } else {
                "Библиотека пуста. Сначала добавьте папку с музыкой."
            };
            return Ok(RecommendationResult {
                items: db.get_recommendations().unwrap_or_default(),
                used_cache_only: false,
                warning: Some(msg.to_string()),
            });
        }

        let in_playlist = playlist_name.is_some();
        let seeds: Vec<SeedTrack> = source_tracks
            .iter()
            .filter_map(|t| {
                let title = cleaner::clean_title(&t.title);
                if title.is_empty() {
                    return None;
                }
                let unknown_artist =
                    t.artist.trim().is_empty() || t.artist == cleaner::UNKNOWN_ARTIST;
                let artist = if unknown_artist {
                    String::new()
                } else {
                    cleaner::clean_artist(&t.artist)
                };
                Some(SeedTrack {
                    track_id: t.id,
                    artist,
                    title,
                    unknown_artist,
                    weight: compute_seed_weight(in_playlist, t.play_count, t.skip_count),
                })
            })
            .collect();

        if seeds.is_empty() {
            return Ok(RecommendationResult {
                items: db.get_recommendations().unwrap_or_default(),
                used_cache_only: false,
                warning: Some(
                    "Не найдено подходящих треков для поиска в MusicBrainz.".to_string(),
                ),
            });
        }

        let seed_limit = compute_seed_limit(&seeds);
        let seeds = select_diverse_seeds(seeds, seed_limit);
        let seed_summary: Vec<String> = seeds
            .iter()
            .map(|s| format!("{} — {} ({:.1})", s.artist, s.title, s.weight))
            .collect();
        logger::log_info(
            "listenbrainz",
            &format!("Выбрано сидов ({}): {}", seeds.len(), seed_summary.join(", ")),
        );

        let mut owned_keys: HashSet<String> = local_tracks
            .iter()
            .chain(source_tracks.iter())
            .map(|t| normalized_track_key(&t.artist, &t.title))
            .collect();

        let mut candidates: HashMap<String, CandidateAccumulator> = HashMap::new();
        let mut seed_tag_weights: HashMap<String, f64> = HashMap::new();
        let mut artist_mbids: Vec<(String, String, f64)> = Vec::new();
        let mut seen_artist_mbids: HashSet<String> = HashSet::new();
        let mut used_stale = false;
        let mut first_error: Option<String> = None;

        let mut record_err = |err: Option<String>| {
            if first_error.is_none() {
                first_error = err;
            }
        };

        // 1. Resolve MBIDs via MusicBrainz & pull ListenBrainz similar recordings (batching up to 5 MBIDs per seed)
        for seed in &seeds {
            let (rec_matches, resolved_artist, resolved_title) = if seed.unknown_artist {
                let (m, stale, err) = self.search_mb_recording_unsplit(db, &seed.title).await;
                used_stale |= stale;
                record_err(err);
                if let Some(matched) = m {
                    let _ = db.update_track_metadata(seed.track_id, &matched.artist, &matched.title);
                    owned_keys.insert(normalized_track_key(&matched.artist, &matched.title));
                    let a = matched.artist.clone();
                    let t = matched.title.clone();
                    (vec![matched], a, t)
                } else {
                    continue;
                }
            } else {
                let (matches, stale, err) = self
                    .search_mb_recording(db, &seed.artist, &seed.title)
                    .await;
                used_stale |= stale;
                record_err(err);
                (matches, seed.artist.clone(), seed.title.clone())
            };

            let mut recording_mbids: Vec<String> = Vec::new();
            let mut seen_rec_mbids: HashSet<String> = HashSet::new();
            let mut artist_mbid: Option<String> = None;
            let mut seed_tags: Vec<String> = Vec::new();

            for m in &rec_matches {
                if seen_rec_mbids.insert(m.recording_mbid.clone()) && recording_mbids.len() < 5 {
                    recording_mbids.push(m.recording_mbid.clone());
                }
                if artist_mbid.is_none() && m.artist_mbid.is_some() {
                    artist_mbid = m.artist_mbid.clone();
                }
                for tag in &m.tags {
                    if !seed_tags.contains(tag) {
                        seed_tags.push(tag.clone());
                    }
                }
            }

            let mut canonical_artist_name = resolved_artist.clone();
            if artist_mbid.is_none() {
                let (artist_match, stale_art, err_art) =
                    self.search_mb_artist(db, &resolved_artist).await;
                used_stale |= stale_art;
                record_err(err_art);
                if let Some(am) = artist_match {
                    artist_mbid = Some(am.artist_mbid);
                    canonical_artist_name = am.name;
                    for tag in am.tags {
                        if !seed_tags.contains(&tag) {
                            seed_tags.push(tag);
                        }
                    }
                }
            }

            if let Some(ref a_mbid) = artist_mbid {
                if seen_artist_mbids.insert(a_mbid.clone()) {
                    artist_mbids.push((a_mbid.clone(), canonical_artist_name, seed.weight));
                }
            }

            for tag in &seed_tags {
                *seed_tag_weights.entry(tag.clone()).or_insert(0.0) += seed.weight;
            }

            if !recording_mbids.is_empty() {
                let (sim_recs, stale_sim, err_sim) =
                    self.fetch_lb_similar_recordings(db, &recording_mbids).await;
                used_stale |= stale_sim;
                record_err(err_sim);

                let max_score = sim_recs
                    .iter()
                    .map(|r| r.raw_score)
                    .fold(0.0f64, f64::max)
                    .max(1.0);
                let seed_key = format!(
                    "track:{}:{}",
                    resolved_artist.to_lowercase(),
                    resolved_title.to_lowercase()
                );

                for item in sim_recs.into_iter().take(15) {
                    let cand_key = normalized_track_key(&item.artist, &item.title);
                    if owned_keys.contains(&cand_key) {
                        continue;
                    }
                    let norm_score = (item.raw_score / max_score).clamp(0.1, 1.0);
                    let entry = candidates
                        .entry(cand_key)
                        .or_insert_with(|| CandidateAccumulator {
                            recording_mbid: Some(item.recording_mbid.clone()),
                            artist: item.artist.clone(),
                            title: item.title.clone(),
                            score: 0.0,
                            match_url: mb_recording_url(&item.recording_mbid),
                            cover_url: item.cover_url.clone(),
                            tags: HashSet::new(),
                            seed_tracks: Vec::new(),
                            seed_artists: Vec::new(),
                            seed_tags: Vec::new(),
                            distinct_seed_keys: HashSet::new(),
                            from_tag_only: false,
                        });
                    entry.score += norm_score * seed.weight;
                    entry.from_tag_only = false;
                    if entry.recording_mbid.is_none() {
                        entry.recording_mbid = Some(item.recording_mbid.clone());
                    }
                    if entry.match_url.is_none() {
                        entry.match_url = mb_recording_url(&item.recording_mbid);
                    }
                    if entry.cover_url.is_none() {
                        entry.cover_url = item.cover_url;
                    }
                    if entry.distinct_seed_keys.insert(seed_key.clone()) {
                        let label = format!("{resolved_artist} — {resolved_title}");
                        if !entry.seed_tracks.contains(&label) {
                            entry.seed_tracks.push(label);
                        }
                    }
                }
            }
        }

        // 2. Similar artists via ListenBrainz Labs -> browse MusicBrainz recordings -> rank by open LB batch popularity
        artist_mbids.sort_by(|a, b| b.2.total_cmp(&a.2));
        let mut artist_groups: Vec<(String, String, f64, f64, Vec<MbRecordingMatch>)> = Vec::new();
        let mut group_mbids: Vec<String> = Vec::new();

        let per_seed_sim_limit = if artist_mbids.len() > 6 { 3 } else { 4 };
        let mut matched_seed_artists: usize = 0;

        for (a_mbid, seed_artist, seed_weight) in artist_mbids {
            let (sim_artists, stale_sa, err_sa) =
                self.fetch_lb_similar_artists(db, &a_mbid).await;
            used_stale |= stale_sa;
            record_err(err_sa);

            if !sim_artists.is_empty() {
                matched_seed_artists += 1;
            }

            let max_score = sim_artists
                .iter()
                .map(|a| a.raw_score)
                .fold(0.0f64, f64::max)
                .max(1.0);

            for sim_artist in sim_artists.into_iter().take(per_seed_sim_limit) {
                if sim_artist.artist_mbid == a_mbid {
                    continue;
                }
                let norm_artist_score = (sim_artist.raw_score / max_score).clamp(0.1, 1.0);
                let (mb_recs, stale_mr, err_mr) = self
                    .fetch_mb_artist_recordings(db, &sim_artist.artist_mbid, &sim_artist.name)
                    .await;
                used_stale |= stale_mr;
                record_err(err_mr);

                if mb_recs.is_empty() {
                    continue;
                }
                for r in &mb_recs {
                    group_mbids.push(r.recording_mbid.clone());
                }
                artist_groups.push((
                    seed_artist.clone(),
                    sim_artist.name,
                    seed_weight,
                    norm_artist_score,
                    mb_recs,
                ));
            }

            if matched_seed_artists >= MAX_MATCHED_SIMILAR_ARTIST_SEEDS {
                break;
            }
        }

        if !artist_groups.is_empty() {
            let group_pop = self.fetch_lb_recording_popularity(db, &group_mbids).await;

            for (seed_artist, _sim_name, seed_weight, norm_artist_score, mut mb_recs) in
                artist_groups
            {
                let seed_key = format!("artist:{}", seed_artist.to_lowercase());
                mb_recs.sort_by(|a, b| {
                    let pa = group_pop
                        .get(&a.recording_mbid)
                        .map(|p| p.total_listen_count)
                        .unwrap_or(0);
                    let pb = group_pop
                        .get(&b.recording_mbid)
                        .map(|p| p.total_listen_count)
                        .unwrap_or(0);
                    pb.cmp(&pa)
                });

                let mut picked_titles: HashSet<String> = HashSet::new();
                let mut picked_count = 0usize;
                for rec in mb_recs {
                    let title_lc = cleaner::clean_title(&rec.title).to_lowercase();
                    if title_lc.is_empty() || !picked_titles.insert(title_lc) {
                        continue;
                    }
                    let cand_key = normalized_track_key(&rec.artist, &rec.title);
                    if owned_keys.contains(&cand_key) {
                        continue;
                    }
                    let entry = candidates
                        .entry(cand_key)
                        .or_insert_with(|| CandidateAccumulator {
                            recording_mbid: Some(rec.recording_mbid.clone()),
                            artist: rec.artist.clone(),
                            title: rec.title.clone(),
                            score: 0.0,
                            match_url: mb_recording_url(&rec.recording_mbid),
                            cover_url: rec.cover_url.clone(),
                            tags: HashSet::new(),
                            seed_tracks: Vec::new(),
                            seed_artists: Vec::new(),
                            seed_tags: Vec::new(),
                            distinct_seed_keys: HashSet::new(),
                            from_tag_only: false,
                        });
                    entry.score += norm_artist_score * seed_weight * 0.75;
                    entry.from_tag_only = false;
                    for tag in rec.tags {
                        entry.tags.insert(tag);
                    }
                    if entry.recording_mbid.is_none() {
                        entry.recording_mbid = Some(rec.recording_mbid.clone());
                    }
                    if entry.match_url.is_none() {
                        entry.match_url = mb_recording_url(&rec.recording_mbid);
                    }
                    if entry.cover_url.is_none() {
                        entry.cover_url = rec.cover_url;
                    }
                    if entry.distinct_seed_keys.insert(seed_key.clone())
                        && !entry.seed_artists.contains(&seed_artist)
                    {
                        entry.seed_artists.push(seed_artist.clone());
                    }

                    picked_count += 1;
                    if picked_count >= 3 {
                        break;
                    }
                }
            }
        }

        // 3. Fallback by top MusicBrainz tags if candidates are sparse
        if candidates.len() < 12 && !seed_tag_weights.is_empty() {
            let mut tags_ranked: Vec<(String, f64)> = seed_tag_weights
                .iter()
                .map(|(k, v)| (k.clone(), *v))
                .collect();
            tags_ranked.sort_by(|a, b| b.1.total_cmp(&a.1));

            for (tag, tag_weight) in tags_ranked.into_iter().take(2) {
                let (tag_recs, stale_tag, err_tag) =
                    self.search_mb_recordings_by_tag(db, &tag).await;
                used_stale |= stale_tag;
                record_err(err_tag);

                let seed_key = format!("tag:{tag}");
                for item in tag_recs {
                    if item.artist.is_empty() {
                        continue;
                    }
                    let cand_key = normalized_track_key(&item.artist, &item.title);
                    if owned_keys.contains(&cand_key) {
                        continue;
                    }
                    let entry = candidates
                        .entry(cand_key)
                        .or_insert_with(|| CandidateAccumulator {
                            recording_mbid: Some(item.recording_mbid.clone()),
                            artist: item.artist.clone(),
                            title: item.title.clone(),
                            score: 0.0,
                            match_url: mb_recording_url(&item.recording_mbid),
                            cover_url: item.cover_url.clone(),
                            tags: HashSet::new(),
                            seed_tracks: Vec::new(),
                            seed_artists: Vec::new(),
                            seed_tags: Vec::new(),
                            distinct_seed_keys: HashSet::new(),
                            from_tag_only: true,
                        });
                    entry.score += 0.45 * tag_weight.min(4.0);
                    entry.tags.insert(tag.clone());
                    if entry.recording_mbid.is_none() {
                        entry.recording_mbid = Some(item.recording_mbid.clone());
                    }
                    if entry.cover_url.is_none() {
                        entry.cover_url = item.cover_url;
                    }
                    if entry.distinct_seed_keys.insert(seed_key.clone())
                        && !entry.seed_tags.contains(&tag)
                    {
                        entry.seed_tags.push(tag.clone());
                    }
                }
            }
        }

        if candidates.is_empty() {
            let existing = db.get_recommendations().unwrap_or_default();
            let warning = first_error
                .map(|e| format!("{e}. Показаны ранее сохранённые рекомендации."))
                .unwrap_or_else(|| {
                    "ListenBrainz / MusicBrainz не вернули новых рекомендаций для выбранных треков."
                        .to_string()
                });
            return Ok(RecommendationResult {
                items: existing,
                used_cache_only: used_stale,
                warning: Some(warning),
            });
        }

        // 4. Filter obscure/unstreamable tracks using ListenBrainz recording popularity
        let all_cand_mbids: Vec<String> = candidates
            .values()
            .filter_map(|c| c.recording_mbid.clone())
            .collect();
        let popularity_map = self
            .fetch_lb_recording_popularity(db, &all_cand_mbids)
            .await;

        let total_candidates = candidates.len();
        let filtered =
            filter_candidates_by_popularity(candidates.into_values().collect(), &popularity_map);
        logger::log_info(
            "listenbrainz",
            &format!(
                "Фильтр популярности: кандидатов до={total_candidates}, после={}, popularity_entries={}",
                filtered.len(),
                popularity_map.len()
            ),
        );

        if filtered.is_empty() {
            let existing = db.get_recommendations().unwrap_or_default();
            return Ok(RecommendationResult {
                items: existing,
                used_cache_only: used_stale,
                warning: Some(
                    "Подходящих популярных треков на ListenBrainz не найдено. Добавьте больше треков в библиотеку и повторите."
                        .to_string(),
                ),
            });
        }

        let top_seed_tags: HashSet<String> = seed_tag_weights.keys().cloned().collect();

        let mut ranked: Vec<NewRecommendation> = filtered
            .into_iter()
            .map(|(c, pop)| {
                let extra_seeds = c.distinct_seed_keys.len().saturating_sub(1) as f64;
                let shared_tags = c.tags.intersection(&top_seed_tags).count() as f64;
                let tag_bonus = (shared_tags * TAG_MATCH_BONUS).min(MAX_TAG_BONUS);
                let pop_bonus = popularity_bonus(pop.total_listen_count);
                let final_score = c.score + extra_seeds * MULTI_SEED_BONUS + tag_bonus + pop_bonus;
                let reason = format_reason(
                    &c.seed_tracks,
                    &c.seed_artists,
                    &c.seed_tags,
                    playlist_name.as_deref(),
                );
                NewRecommendation {
                    artist: c.artist,
                    title: c.title,
                    score: (final_score * 100.0).round() / 100.0,
                    reason,
                    match_url: c.match_url,
                    cover_url: c.cover_url,
                }
            })
            .collect();

        ranked.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.artist.cmp(&b.artist))
                .then_with(|| a.title.cmp(&b.title))
        });
        let mut ranked = limit_per_artist(ranked, MAX_RECS_PER_ARTIST);
        ranked.truncate(MAX_RECOMMENDATIONS);

        let saved = db
            .replace_recommendations(&ranked)
            .map_err(|e| format!("Ошибка сохранения рекомендаций: {e}"))?;

        let warning = if used_stale {
            Some(
                first_error
                    .map(|e| format!("{e} — использованы данные из локального кэша."))
                    .unwrap_or_else(|| "Часть данных взята из локального кэша.".to_string()),
            )
        } else if saved.len() < 5 {
            first_error
        } else {
            None
        };

        Ok(RecommendationResult {
            items: saved,
            used_cache_only: used_stale,
            warning,
        })
    }

    pub async fn lookup_track_cover_and_url(
        &self,
        db: &Database,
        artist: &str,
        title: &str,
    ) -> (Option<String>, Option<String>) {
        let clean_a = cleaner::clean_artist(artist);
        let clean_t = cleaner::clean_title(title);
        if clean_a.is_empty() || clean_t.is_empty() {
            return (None, None);
        }
        let (matches, _, _) = self.search_mb_recording(db, &clean_a, &clean_t).await;
        if matches.is_empty() {
            return (None, None);
        }
        let cover_url = matches.iter().find_map(|m| m.cover_url.clone());
        let match_url = matches
            .first()
            .and_then(|m| mb_recording_url(&m.recording_mbid));
        (cover_url, match_url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_external_links_encodes_cyrillic_and_special_chars() {
        let links = build_external_links("Кино", "Группа крови & Co");
        let expected_q = urlencoding::encode("Кино Группа крови & Co");
        assert_eq!(
            links.spotify,
            format!("https://open.spotify.com/search/{expected_q}")
        );
        assert_eq!(
            links.yandex_music,
            format!("https://music.yandex.ru/search?text={expected_q}")
        );
        assert_eq!(
            links.youtube_music,
            format!("https://music.youtube.com/search?q={expected_q}")
        );
        assert_eq!(
            links.soundcloud,
            format!("https://soundcloud.com/search?q={expected_q}")
        );
        assert!(!links.spotify.contains(' '));
        assert!(links.yandex_music.contains("%26"));
    }

    #[test]
    fn test_build_cover_url_variants() {
        assert_eq!(
            build_cover_url(Some("rel-caa"), Some(12345), Some("rel-other")),
            Some(
                "https://archive.org/download/mbid-rel-caa/mbid-rel-caa-12345_thumb250.jpg"
                    .to_string()
            )
        );
        assert_eq!(
            build_cover_url(Some("rel-caa"), None, Some("rel-other")),
            Some("https://coverartarchive.org/release/rel-caa/front-250".to_string())
        );
        assert_eq!(
            build_cover_url(None, None, Some("rel-other")),
            Some("https://coverartarchive.org/release/rel-other/front-250".to_string())
        );
        assert_eq!(build_cover_url(None, Some(123), None), None);
        assert_eq!(build_cover_url(Some("  "), None, Some("")), None);
    }

    #[test]
    fn test_parse_lb_popularity_json() {
        let raw = r#"[
            {"recording_mbid":"id-1","total_listen_count":1500,"total_user_count":300},
            {"recording_mbid":"id-2","total_listen_count":null,"total_user_count":null}
        ]"#;
        let map = parse_lb_popularity_json(raw).expect("parse popularity");
        assert_eq!(map["id-1"].total_listen_count, 1500);
        assert_eq!(map["id-1"].total_user_count, 300);
        assert_eq!(map["id-2"].total_listen_count, 0);
        assert_eq!(map["id-2"].total_user_count, 0);
    }

    #[test]
    fn test_filter_candidates_removes_obscure_tag_only_tracks() {
        let mk = |mbid: &str, title: &str, from_tag_only: bool| CandidateAccumulator {
            recording_mbid: Some(mbid.to_string()),
            artist: "Artist".to_string(),
            title: title.to_string(),
            score: 1.0,
            match_url: None,
            cover_url: None,
            tags: HashSet::new(),
            seed_tracks: Vec::new(),
            seed_artists: Vec::new(),
            seed_tags: Vec::new(),
            distinct_seed_keys: HashSet::new(),
            from_tag_only,
        };

        let candidates = vec![
            mk("rare-tag", "Burn", true),
            mk("popular-tag", "Known EBM Hit", true),
            mk("lb-sim", "Similar Track", false),
        ];

        let mut pop = HashMap::new();
        pop.insert(
            "rare-tag".to_string(),
            RecordingPopularity {
                total_listen_count: 5,
                total_user_count: 2,
            },
        );
        pop.insert(
            "popular-tag".to_string(),
            RecordingPopularity {
                total_listen_count: 500,
                total_user_count: 80,
            },
        );
        pop.insert(
            "lb-sim".to_string(),
            RecordingPopularity {
                total_listen_count: 15,
                total_user_count: 4,
            },
        );

        let filtered = filter_candidates_by_popularity(candidates, &pop);
        let titles: Vec<&str> = filtered.iter().map(|(c, _)| c.title.as_str()).collect();
        assert!(!titles.contains(&"Burn"));
        assert!(titles.contains(&"Known EBM Hit"));
        assert!(titles.contains(&"Similar Track"));
    }

    #[test]
    fn test_parse_musicbrainz_recording_and_artist_search() {
        let rec_json = r#"{
            "recordings": [
                {
                    "id": "rec-1",
                    "score": 100,
                    "title": "Karma Police",
                    "artist-credit": [
                        {"name": "Radiohead", "artist": {"id": "art-1", "name": "Radiohead"}}
                    ],
                    "tags": [
                        {"name": "Rock", "count": 1},
                        {"name": "Alternative Rock", "count": 5}
                    ],
                    "releases": [
                        {"id": "rel-ok-computer"}
                    ]
                }
            ]
        }"#;
        let recs = parse_mb_recordings_json(rec_json).expect("parse mb recordings");
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].recording_mbid, "rec-1");
        assert_eq!(recs[0].score, 100);
        assert_eq!(recs[0].artist_mbid.as_deref(), Some("art-1"));
        assert_eq!(recs[0].tags[0], "alternative rock");
        assert_eq!(
            recs[0].cover_url.as_deref(),
            Some("https://coverartarchive.org/release/rel-ok-computer/front-250")
        );

        let art_json = r#"{
            "artists": [
                {
                    "id": "art-2",
                    "name": "Кино",
                    "tags": [{"name": "post-punk", "count": 3}]
                }
            ]
        }"#;
        let artists = parse_mb_artists_json(art_json).expect("parse mb artists");
        assert_eq!(artists.len(), 1);
        assert_eq!(artists[0].artist_mbid, "art-2");
        assert_eq!(artists[0].tags, vec!["post-punk"]);
    }

    #[test]
    fn test_parse_mb_browse_artist_recordings_with_fallback_artist() {
        let browse_json = r#"{
            "recordings": [
                {
                    "id": "rec-vnv-1",
                    "title": "Beloved",
                    "releases": [{"id": "rel-futureperfect"}]
                }
            ]
        }"#;
        let recs = parse_mb_recordings_json_with_fallback(browse_json, Some("VNV Nation"))
            .expect("parse browse recordings");
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].artist, "VNV Nation");
        assert_eq!(recs[0].title, "Beloved");
        assert_eq!(
            recs[0].cover_url.as_deref(),
            Some("https://coverartarchive.org/release/rel-futureperfect/front-250")
        );
    }

    #[test]
    fn test_parse_listenbrainz_similar_recordings_and_artists() {
        let sim_rec_json = r#"[
            {
                "recording_mbid": "d201070b-ff15-49ce-877b-f91032617faf",
                "recording_name": "Where Is My Mind?",
                "artist_credit_name": "Pixies",
                "score": 1242,
                "caa_id": 3350498477,
                "caa_release_mbid": "e78fc156-e0be-4e1a-a668-9338356dfe29"
            }
        ]"#;
        let recs = parse_lb_similar_recordings_json(sim_rec_json).expect("parse sim recs");
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].artist, "Pixies");
        assert_eq!(recs[0].title, "Where Is My Mind?");
        assert_eq!(recs[0].raw_score, 1242.0);
        assert_eq!(
            recs[0].cover_url.as_deref(),
            Some("https://archive.org/download/mbid-e78fc156-e0be-4e1a-a668-9338356dfe29/mbid-e78fc156-e0be-4e1a-a668-9338356dfe29-3350498477_thumb250.jpg")
        );

        let sim_art_json = r#"[
            {
                "artist_mbid": "5b11f4ce-a62d-471e-81fc-a69a8278c7da",
                "name": "Nirvana",
                "score": 11782
            }
        ]"#;
        let artists = parse_lb_similar_artists_json(sim_art_json).expect("parse sim artists");
        assert_eq!(artists.len(), 1);
        assert_eq!(artists[0].name, "Nirvana");
        assert_eq!(artists[0].raw_score, 11782.0);
    }

    #[test]
    fn test_compute_seed_weight_weights_playlist_plays_and_skips() {
        let base = compute_seed_weight(false, 0, 0);
        let in_pl = compute_seed_weight(true, 0, 0);
        let played = compute_seed_weight(false, 4, 0);
        let skipped = compute_seed_weight(false, 0, 10);

        assert!(in_pl > base);
        assert!(played > base);
        assert!(skipped >= 0.15);
        assert!(skipped < base);
    }

    #[test]
    fn test_select_diverse_seeds_avoids_single_artist_domination() {
        let mk = |id: i64, artist: &str, title: &str, weight: f64| SeedTrack {
            track_id: id,
            artist: artist.to_string(),
            title: title.to_string(),
            unknown_artist: false,
            weight,
        };

        let seeds = vec![
            mk(1, "dekma", "T1", 4.0),
            mk(2, "dekma", "T2", 4.0),
            mk(3, "dekma", "T3", 4.0),
            mk(4, "dekma", "T4", 4.0),
            mk(5, "Slipknot", "Eyeless", 4.0),
            mk(6, "Arctic Monkeys", "AM", 4.0),
            mk(7, "Drake", "God's Plan", 4.0),
            mk(8, "Gorillaz", "Clint Eastwood", 4.0),
            mk(9, "Кино", "Группа крови", 4.0),
            mk(10, "Skillet", "Comatose", 4.0),
            mk(11, "M.I.A.", "Paper Planes", 4.0),
            mk(12, "$uicideboy$", "Thorns", 4.0),
        ];

        let chosen = select_diverse_seeds(seeds, 8);
        assert_eq!(chosen.len(), 8);
        let dekma_count = chosen.iter().filter(|s| s.artist == "dekma").count();
        assert_eq!(dekma_count, 1);
        // Should reach near the end of the playlist too when weights are equal
        assert!(chosen.iter().any(|s| s.artist == "$uicideboy$"));
    }

    #[test]
    fn test_format_reason_variants() {
        assert_eq!(
            format_reason(
                &["X".to_string(), "Y".to_string()],
                &[],
                &[],
                Some("Любимое")
            ),
            "Похоже на «X» и «Y» из плейлиста «Любимое»"
        );
        assert_eq!(
            format_reason(&["X".to_string()], &[], &[], None),
            "Похоже на «X» из вашей библиотеки"
        );
        assert_eq!(
            format_reason(&[], &["Кино".to_string()], &[], Some("Рок")),
            "Похоже на исполнителя «Кино» из плейлиста «Рок»"
        );
        assert_eq!(
            format_reason(&[], &[], &["post-punk".to_string()], Some("Вечер")),
            "Похоже по тегу «post-punk» из плейлиста «Вечер»"
        );
    }

    #[test]
    fn test_compute_seed_limit_scales_for_large_playlists() {
        let mk_seeds = |count: usize| -> Vec<SeedTrack> {
            (0..count)
                .map(|i| SeedTrack {
                    track_id: i as i64,
                    artist: format!("Artist {i}"),
                    title: format!("Title {i}"),
                    unknown_artist: false,
                    weight: 4.0,
                })
                .collect()
        };

        assert_eq!(compute_seed_limit(&mk_seeds(10)), MAX_SEEDS);
        assert_eq!(compute_seed_limit(&mk_seeds(30)), MAX_SEEDS);
        assert_eq!(compute_seed_limit(&mk_seeds(31)), MAX_SEEDS_LARGE);
    }

    #[test]
    fn test_limit_per_artist_caps_case_insensitively() {
        let mk = |artist: &str, title: &str, score: f64| NewRecommendation {
            artist: artist.to_string(),
            title: title.to_string(),
            score,
            reason: String::new(),
            match_url: None,
            cover_url: None,
        };

        let items = vec![
            mk("Bones", "Trash", 3.6),
            mk("BONES", "Reb&Vodka", 3.6),
            mk("Bones", "WeDontBelieveYou", 3.5),
            mk("LiL PEEP", "Girls", 2.8),
            mk("LiL PEEP", "Cobain", 2.8),
            mk("LiL PEEP", "OMFG", 2.7),
            mk("Freddie Dredd", "Weather", 2.6),
        ];

        let capped = limit_per_artist(items, 2);
        let titles: Vec<&str> = capped.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(
            titles,
            vec!["Trash", "Reb&Vodka", "Girls", "Cobain", "Weather"]
        );
    }
}
