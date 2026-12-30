use regex::Regex;
use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;

pub const UNKNOWN_ARTIST: &str = "Неизвестный исполнитель";

fn title_brackets_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)[\(\[]\s*(?:",
            r"official(?:\s+(?:music|lyric|audio))?\s+(?:video|audio|lyric\s+video|visualizer)|",
            r"lyric\s+video|music\s+video|visualizer|audio|video|",
            r"hd|hq|4k|flac|mp3|lossless|320\s*kbps|24\s*bit|",
            r"live\b[^\)\]]*|remaster(?:ed)?\b[^\)\]]*|deluxe\b[^\)\]]*|bonus\s+track\b[^\)\]]*|",
            r"explicit|clean|radio\s+edit|original\s+mix|acoustic|demo|",
            r"(?:feat|ft|featuring)\.?\s+[^\)\]]*|(?:with\s+[^\)\]]*)",
            r")\s*[\)\]]"
        ))
        .expect("valid title brackets regex")
    })
}

fn unclosed_collab_bracket_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)[\(\[]\s*(?:with|(?:feat|ft|featuring)\.?)\s+[^\)\]]*$")
            .expect("valid unclosed collab bracket regex")
    })
}

fn trailing_feat_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:\s+[-|–—])?\s+\b(?:feat|ft|featuring)\.?\s+.+$")
            .expect("valid trailing feat regex")
    })
}

fn artist_feat_brackets_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)[\(\[]\s*(?:feat|ft|featuring)\.?\s+[^\)\]]*[\)\]]")
            .expect("valid artist feat brackets regex")
    })
}

fn bitrate_junk_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:320|256|192|160|128|96|64)\s*(?:k|kb|kbps)\b")
            .expect("valid bitrate junk regex")
    })
}

fn site_junk_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:zaycev\.net|mp3party\.net|muzmo\.ru|hitmotop\.com|sefon\.pro|drivemusic\.\w+|vk\.com)\b")
            .expect("valid site junk regex")
    })
}

/// Removes trailing numeric site IDs of 5+ digits (e.g. `68779141`) while keeping 4-digit years (`1984`).
fn trailing_id_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:\s*[-_]\s*|\s+)\d{5,}$").expect("valid trailing id regex"))
}

fn leading_track_num_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^\d{1,3}\s*(?:[-–—.)]\s*|\s+)").expect("valid leading track num regex")
    })
}

fn trailing_ext_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\s*\.(?:m4a|mp3|flac|ogg|wav|aac|opus|wma)\b")
            .expect("valid trailing ext regex")
    })
}

fn empty_brackets_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:\(\s*\)|\[\s*\])").expect("valid empty brackets regex"))
}

fn multi_space_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s{2,}").expect("valid multi space regex"))
}

fn normalize_whitespace_and_edges(input: &str) -> String {
    let collapsed = multi_space_regex().replace_all(input, " ");
    collapsed
        .trim()
        .trim_matches(|c: char| matches!(c, '-' | '–' | '—' | '|' | '_'))
        .trim()
        .to_string()
}

fn strip_file_junk(input: &str) -> String {
    let no_ext = trailing_ext_regex().replace_all(input, " ");
    let no_site = site_junk_regex().replace_all(&no_ext, " ");
    let no_bitrate = bitrate_junk_regex().replace_all(&no_site, " ");
    let no_empty_brackets = empty_brackets_regex().replace_all(&no_bitrate, " ");
    let no_id = trailing_id_regex().replace(&no_empty_brackets, "");
    let no_empty_after_id = empty_brackets_regex().replace_all(&no_id, " ");
    normalize_whitespace_and_edges(&no_empty_after_id)
}

/// Cleans only obvious download/filename junk (bitrates like `320K`, site domains, 5+ digit trailing IDs)
/// without stripping legitimate subtitle info like `(Remix)` or `(Live)` for library display.
pub fn clean_display_title(raw: &str) -> String {
    let cleaned = strip_file_junk(raw);
    if cleaned.is_empty() {
        normalize_whitespace_and_edges(raw)
    } else {
        cleaned
    }
}

/// Cleans a track title before querying external APIs (e.g. MusicBrainz / ListenBrainz).
pub fn clean_title(raw: &str) -> String {
    let without_junk = strip_file_junk(raw);
    let without_brackets = title_brackets_regex().replace_all(&without_junk, " ");
    let without_unclosed = unclosed_collab_bracket_regex().replace_all(&without_brackets, " ");
    let without_empty = empty_brackets_regex().replace_all(&without_unclosed, " ");
    let without_feat = trailing_feat_regex().replace_all(&without_empty, " ");
    let cleaned = normalize_whitespace_and_edges(&without_feat);
    if cleaned.is_empty() {
        normalize_whitespace_and_edges(raw)
    } else {
        cleaned
    }
}

/// Cleans an artist name before querying external APIs.
/// For multi-artist credits (e.g. `"Big Baby Tape, kizaru"` or `"A;B"`),
/// extracts the primary artist while preserving `"Tyler, The Creator"`.
pub fn clean_artist(raw: &str) -> String {
    let without_brackets = artist_feat_brackets_regex().replace_all(raw, " ");
    let without_feat = trailing_feat_regex().replace_all(&without_brackets, " ");
    let primary = if let Some((first, _)) = without_feat.split_once(';') {
        first
    } else if let Some((first, rest)) = without_feat.split_once(", ") {
        if rest.trim_start().to_lowercase().starts_with("the ") {
            without_feat.as_ref()
        } else {
            first
        }
    } else {
        without_feat.as_ref()
    };
    let cleaned = normalize_whitespace_and_edges(primary);
    if cleaned.is_empty() {
        normalize_whitespace_and_edges(raw)
    } else {
        cleaned
    }
}

/// Escapes special Lucene characters for MusicBrainz search queries.
pub fn escape_lucene(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if matches!(
            ch,
            '"' | '\\' | '+' | '-' | '!' | '(' | ')' | '{' | '}' | '[' | ']' | '^' | '~' | '*' | '?' | ':' | '/'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Tries to split an unseparated track title (like `"And One Driving With My Darling"`)
/// using a list of known artists already present in the library/folder.
/// Checks both prefix (`Artist Title`) and suffix (`Title Artist`), longest artist first.
pub fn try_split_by_known_artists(
    raw_title: &str,
    known_artists: &[String],
) -> Option<(String, String)> {
    let cleaned_title = clean_display_title(raw_title);
    if cleaned_title.is_empty() {
        return None;
    }

    let mut artists: Vec<&str> = known_artists
        .iter()
        .map(|a| a.trim())
        .filter(|a| !a.is_empty() && *a != UNKNOWN_ARTIST)
        .collect();
    // Match longest artist name first so multi-word artists win over substrings
    artists.sort_by(|a, b| b.chars().count().cmp(&a.chars().count()));

    let title_lc = cleaned_title.to_lowercase();

    for artist in artists {
        let artist_lc = artist.to_lowercase();
        let artist_chars = artist_lc.chars().count();
        let title_chars = title_lc.chars().count();
        if title_chars <= artist_chars + 1 {
            continue;
        }

        // Prefix match: "<artist> <track>" or "<artist> - <track>"
        if title_lc.starts_with(&artist_lc) {
            if let Some(byte_idx) = char_boundary_after(&cleaned_title, artist_chars) {
                let rest = &cleaned_title[byte_idx..];
                if rest
                    .chars()
                    .next()
                    .map(|c| c.is_whitespace() || matches!(c, '-' | '–' | '—' | '_' | '|'))
                    .unwrap_or(false)
                {
                    let track_part = normalize_whitespace_and_edges(rest);
                    if !track_part.is_empty() {
                        return Some((artist.to_string(), track_part));
                    }
                }
            }
        }

        // Suffix match: "<track> <artist>"
        if title_lc.ends_with(&artist_lc) {
            let split_char = title_chars - artist_chars;
            if let Some(byte_idx) = char_boundary_after(&cleaned_title, split_char) {
                let prefix = &cleaned_title[..byte_idx];
                if prefix
                    .chars()
                    .last()
                    .map(|c| c.is_whitespace() || matches!(c, '-' | '–' | '—' | '_' | '|'))
                    .unwrap_or(false)
                {
                    let track_part = normalize_whitespace_and_edges(prefix);
                    if !track_part.is_empty() {
                        return Some((artist.to_string(), track_part));
                    }
                }
            }
        }
    }

    None
}

fn char_boundary_after(s: &str, char_count: usize) -> Option<usize> {
    if char_count == 0 {
        return Some(0);
    }
    s.char_indices()
        .nth(char_count)
        .map(|(idx, _)| idx)
        .or_else(|| {
            if s.chars().count() == char_count {
                Some(s.len())
            } else {
                None
            }
        })
}

fn push_split_clauses(variant: &str, clauses: &mut Vec<String>, seen: &mut HashSet<String>) {
    let words: Vec<&str> = variant.split_whitespace().collect();
    if words.len() < 2 {
        return;
    }

    let max_artist_words = (words.len() - 1).min(3);

    // Artist at the beginning: first `k` words = artist, rest = recording
    for k in 1..=max_artist_words {
        let artist = words[..k].join(" ");
        let recording = words[k..].join(" ");
        let clause = format!(
            "(artist:\"{}\" AND recording:\"{}\")",
            escape_lucene(&artist),
            escape_lucene(&recording)
        );
        if seen.insert(clause.clone()) {
            clauses.push(clause);
        }
    }

    // Artist at the end: last `k` words = artist, prefix = recording
    for k in 1..=max_artist_words {
        let split_idx = words.len() - k;
        let recording = words[..split_idx].join(" ");
        let artist = words[split_idx..].join(" ");
        let clause = format!(
            "(recording:\"{}\" AND artist:\"{}\")",
            escape_lucene(&recording),
            escape_lucene(&artist)
        );
        if seen.insert(clause.clone()) {
            clauses.push(clause);
        }
    }
}

/// Builds a single Lucene query combining plausible `Artist Title` and `Title Artist` splits
/// for an unseparated filename like `"Алкоголь мой враг Электрофорез"` or
/// `"немерено лампабикт, Элли на маковом поле"`.
pub fn build_smart_split_lucene_query(raw: &str) -> String {
    let cleaned = clean_title(raw);
    let mut clauses: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let no_commas = cleaned.replace(',', " ");
    push_split_clauses(&no_commas, &mut clauses, &mut seen);

    // If there is a comma (multi-artist list), also try the substring before the first comma
    if let Some((before_comma, _)) = cleaned.split_once(',') {
        let trimmed = normalize_whitespace_and_edges(before_comma);
        push_split_clauses(&trimmed, &mut clauses, &mut seen);
    }

    if clauses.is_empty() {
        format!("recording:\"{}\"", escape_lucene(&cleaned))
    } else {
        clauses.join(" OR ")
    }
}

/// Builds a relaxed unquoted Lucene query as fallback when strict phrase splits fail
/// (e.g., `"AP ENT"` vs `"AP$ENT"`).
pub fn build_relaxed_lucene_query(raw: &str) -> String {
    let cleaned = clean_title(raw).replace(',', " ");
    let words: Vec<String> = cleaned
        .split_whitespace()
        .map(|w| escape_lucene(w))
        .filter(|w| !w.is_empty())
        .collect();
    words.join(" ")
}

/// Fallback metadata parser from filename when audio tags are empty or missing.
/// Handles Cyrillic characters and spaces safely via `to_string_lossy`.
pub fn parse_filename_metadata(file_path: &Path) -> (String, String) {
    let stem = file_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();

    let replaced = stem.replace('_', " ");
    let stripped = leading_track_num_regex().replace(&replaced, "");
    let junk_cleaned = strip_file_junk(&stripped);
    let normalized = multi_space_regex()
        .replace_all(junk_cleaned.trim(), " ")
        .trim()
        .to_string();

    for sep in [" - ", " – ", " — "] {
        if let Some((artist_part, title_part)) = normalized.split_once(sep) {
            let artist = artist_part.trim();
            let title = clean_display_title(title_part);
            if !artist.is_empty() && !title.is_empty() {
                return (artist.to_string(), title);
            }
        }
    }

    let fallback_title = if normalized.is_empty() {
        "Без названия".to_string()
    } else {
        normalized
    };
    (UNKNOWN_ARTIST.to_string(), fallback_title)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_title_strips_noise_tags() {
        assert_eq!(
            clean_title("Smells Like Teen Spirit (Official Video) [FLAC]"),
            "Smells Like Teen Spirit"
        );
        assert_eq!(
            clean_title("Группа крови (Live at Олимпийский) (Remastered 2012)"),
            "Группа крови"
        );
        assert_eq!(
            clean_title("Midnight City feat. Someone (Radio Edit)"),
            "Midnight City"
        );
        assert_eq!(
            clean_title("Track Name [24bit] (Official Music Video) - ft. Guest"),
            "Track Name"
        );
        assert_eq!(clean_title("Кукушка [Lossless] (Acoustic)"), "Кукушка");
    }

    #[test]
    fn clean_display_title_strips_site_junk_keeps_years_and_subtitles() {
        assert_eq!(clean_display_title("Get You Closer 68779141"), "Get You Closer");
        assert_eq!(
            clean_display_title("Алкоголь мой враг Электрофорез 320K"),
            "Алкоголь мой враг Электрофорез"
        );
        assert_eq!(clean_display_title("Track 1984"), "Track 1984");
        assert_eq!(
            clean_display_title("Love & Fingers (Club Remix) hitmotop.com 320kbps"),
            "Love & Fingers (Club Remix)"
        );
    }

    #[test]
    fn clean_artist_strips_feat_clauses() {
        assert_eq!(
            clean_artist("Daft Punk feat. Pharrell Williams"),
            "Daft Punk"
        );
        assert_eq!(clean_artist("ДДТ (ft. Гость)"), "ДДТ");
        assert_eq!(clean_artist("  Radiohead  "), "Radiohead");
        assert_eq!(clean_artist("Big Baby Tape, kizaru"), "Big Baby Tape");
        assert_eq!(clean_artist("CAKEBOY;ENTYPE"), "CAKEBOY");
        assert_eq!(clean_artist("Tyler, The Creator"), "Tyler, The Creator");
    }

    #[test]
    fn parse_filename_handles_various_patterns() {
        assert_eq!(
            parse_filename_metadata(Path::new("C:/Музыка/01 - Кино - Группа крови.wav")),
            ("Кино".to_string(), "Группа крови".to_string())
        );
        assert_eq!(
            parse_filename_metadata(Path::new("02. Linkin_Park — Numb.mp3")),
            ("Linkin Park".to_string(), "Numb".to_string())
        );
        assert_eq!(
            parse_filename_metadata(Path::new("12) Just A Song 68779141.flac")),
            (UNKNOWN_ARTIST.to_string(), "Just A Song".to_string())
        );
        assert_eq!(
            parse_filename_metadata(Path::new("Алкоголь мой враг Электрофорез 320K.mp3")),
            (
                UNKNOWN_ARTIST.to_string(),
                "Алкоголь мой враг Электрофорез".to_string()
            )
        );
    }

    #[test]
    fn split_by_known_artists_handles_prefix_and_suffix() {
        let known = vec!["And One".to_string(), "Электрофорез".to_string()];
        assert_eq!(
            try_split_by_known_artists("And One Driving With My Darling", &known),
            Some(("And One".to_string(), "Driving With My Darling".to_string()))
        );
        assert_eq!(
            try_split_by_known_artists("and one Military Fashion Show", &known),
            Some(("And One".to_string(), "Military Fashion Show".to_string()))
        );
        assert_eq!(
            try_split_by_known_artists("Алкоголь мой враг Электрофорез 320K", &known),
            Some(("Электрофорез".to_string(), "Алкоголь мой враг".to_string()))
        );
        assert_eq!(
            try_split_by_known_artists("Unknown Song Title", &known),
            None
        );
    }

    #[test]
    fn clean_display_title_removes_empty_brackets_from_screenshot_cases() {
        assert_eq!(
            clean_display_title("В диапазоне Порнофильмы ( )"),
            "В диапазоне Порнофильмы"
        );
        assert_eq!(
            clean_display_title("Можно я с тобой AP ENT ( )"),
            "Можно я с тобой AP ENT"
        );
        assert_eq!(
            clean_display_title("Трек (320K) [hitmotop.com]"),
            "Трек"
        );
        assert_eq!(
            clean_display_title("Baby Hotline Jack Stauber's Micropop .m4a"),
            "Baby Hotline Jack Stauber's Micropop"
        );
    }

    #[test]
    fn smart_split_lucene_query_includes_prefix_and_suffix() {
        let q = build_smart_split_lucene_query("Алкоголь мой враг Электрофорез 320K");
        assert!(q.contains(r#"(recording:"Алкоголь мой враг" AND artist:"Электрофорез")"#));
        assert!(q.contains(r#"(artist:"Алкоголь" AND recording:"мой враг Электрофорез")"#));
        assert!(q.contains(" OR "));
        assert!(!q.contains("320K"));

        let q_comma = build_smart_split_lucene_query("немерено лампабикт, Элли на маковом поле");
        assert!(q_comma.contains(r#"(recording:"немерено" AND artist:"лампабикт")"#));
        assert!(!q_comma.contains(','));

        let q_relaxed = build_relaxed_lucene_query("Можно я с тобой AP ENT ( )");
        assert_eq!(q_relaxed, "Можно я с тобой AP ENT");
    }

    #[test]
    fn clean_title_strips_with_brackets_closed_and_unclosed() {
        assert_eq!(
            clean_title("Sucker for Pain (with Wiz Khalifa, Imagine Dragons, Logic & Ty Dolla $ign)"),
            "Sucker for Pain"
        );
        assert_eq!(
            clean_title("Sucker for Pain (with Wiz Khalifa, Imagine Dragons"),
            "Sucker for Pain"
        );
        assert_eq!(
            clean_title("Track Name [with Guest] (Official Video)"),
            "Track Name"
        );
        assert_eq!(
            clean_title("Track Name (feat. Drake"),
            "Track Name"
        );
        assert_eq!(clean_title("Living With Ghosts"), "Living With Ghosts");
    }
}
