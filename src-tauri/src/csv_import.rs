use regex::Regex;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

const MAX_CSV_FILE_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvTrack {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_sec: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct CsvParseResult {
    pub playlist_name: String,
    pub tracks: Vec<CsvTrack>,
    pub skipped_rows: usize,
}

fn duplicate_suffix_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s*\(\d+\)$").expect("valid duplicate suffix regex"))
}

/// Derives a clean playlist name from a CSV file path (e.g. `Liked_Songs (1).csv` -> `Liked Songs`).
pub fn derive_playlist_name(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let without_dup = duplicate_suffix_regex().replace(stem.trim(), "");
    let cleaned = without_dup
        .replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if cleaned.is_empty() {
        "Импортированный плейлист".to_string()
    } else {
        cleaned
    }
}

/// Parses RFC 4180 CSV text with the given single-byte ASCII delimiter (`,` or `;`).
/// Handles quoted fields, escaped quotes `""`, embedded commas/semicolons, CRLF/LF, and UTF-8 BOM.
fn parse_csv_rows(content: &str, delimiter: char) -> Vec<Vec<String>> {
    let text = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut current_field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    current_field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                current_field.push(ch);
            }
        } else if ch == '"' && current_field.is_empty() {
            in_quotes = true;
        } else if ch == delimiter {
            current_row.push(current_field.trim().to_string());
            current_field.clear();
        } else if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            current_row.push(current_field.trim().to_string());
            current_field.clear();
            if current_row.iter().any(|f| !f.is_empty()) {
                rows.push(current_row);
            }
            current_row = Vec::new();
        } else if ch == '\n' {
            current_row.push(current_field.trim().to_string());
            current_field.clear();
            if current_row.iter().any(|f| !f.is_empty()) {
                rows.push(current_row);
            }
            current_row = Vec::new();
        } else {
            current_field.push(ch);
        }
    }

    if !current_field.is_empty() || !current_row.is_empty() {
        current_row.push(current_field.trim().to_string());
        if current_row.iter().any(|f| !f.is_empty()) {
            rows.push(current_row);
        }
    }

    rows
}

fn detect_delimiter(content: &str) -> char {
    let first_line = content
        .strip_prefix('\u{feff}')
        .unwrap_or(content)
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    let commas = first_line.matches(',').count();
    let semis = first_line.matches(';').count();
    if semis > commas {
        ';'
    } else {
        ','
    }
}

fn find_column(headers_lc: &[String], candidates: &[&str]) -> Option<usize> {
    for candidate in candidates {
        if let Some(idx) = headers_lc.iter().position(|h| h == candidate) {
            return Some(idx);
        }
    }
    None
}

fn parse_duration_sec(raw: &str, is_ms: bool) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(num) = trimmed.parse::<f64>() {
        if num > 0.0 && num.is_finite() {
            let secs = if is_ms { num / 1000.0 } else { num };
            return Some(secs.round() as i64).filter(|&s| s > 0);
        }
    }
    // Support mm:ss format if encountered
    if let Some((m, s)) = trimmed.split_once(':') {
        if let (Ok(mins), Ok(secs)) = (m.trim().parse::<i64>(), s.trim().parse::<i64>()) {
            let total = mins * 60 + secs;
            if total > 0 {
                return Some(total);
            }
        }
    }
    None
}

fn normalize_artist_list(raw: &str) -> String {
    raw.split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Parses CSV text into playlist tracks with automatic header & delimiter detection.
pub fn parse_csv_str(content: &str, playlist_name: String) -> Result<CsvParseResult, String> {
    let delimiter = detect_delimiter(content);
    let rows = parse_csv_rows(content, delimiter);
    if rows.is_empty() {
        return Err("CSV-файл пуст".to_string());
    }

    let headers_lc: Vec<String> = rows[0].iter().map(|h| h.trim().to_lowercase()).collect();

    let title_idx = find_column(
        &headers_lc,
        &["track name", "title", "track", "song", "name", "название", "трек"],
    )
    .ok_or_else(|| {
        "Не найдена колонка с названием трека (ожидается Track Name, Title, Название и т.п.)"
            .to_string()
    })?;

    let artist_idx = find_column(
        &headers_lc,
        &[
            "artist name(s)",
            "artist name",
            "artist",
            "artists",
            "исполнитель",
            "артист",
            "автор",
        ],
    )
    .ok_or_else(|| {
        "Не найдена колонка с исполнителем (ожидается Artist Name(s), Artist, Исполнитель и т.п.)"
            .to_string()
    })?;

    let album_idx = find_column(&headers_lc, &["album name", "album", "альбом"]);
    let (dur_idx, dur_is_ms) = if let Some(idx) =
        find_column(&headers_lc, &["duration (ms)", "duration_ms"])
    {
        (Some(idx), true)
    } else if let Some(idx) = find_column(&headers_lc, &["duration_sec", "duration", "длительность"]) {
        (Some(idx), false)
    } else {
        (None, false)
    };

    let mut tracks: Vec<CsvTrack> = Vec::new();
    let mut skipped_rows = 0usize;

    for row in rows.iter().skip(1) {
        let raw_title = row.get(title_idx).map(|s| s.trim()).unwrap_or("");
        let raw_artist = row.get(artist_idx).map(|s| s.trim()).unwrap_or("");
        let artist = normalize_artist_list(raw_artist);

        if raw_title.is_empty() || artist.is_empty() {
            skipped_rows += 1;
            continue;
        }

        let album = album_idx
            .and_then(|i| row.get(i))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        let duration_sec = dur_idx
            .and_then(|i| row.get(i))
            .and_then(|s| parse_duration_sec(s, dur_is_ms));

        tracks.push(CsvTrack {
            title: raw_title.to_string(),
            artist,
            album,
            duration_sec,
        });
    }

    if tracks.is_empty() {
        return Err("В CSV-файле не найдено ни одного валидного трека".to_string());
    }

    Ok(CsvParseResult {
        playlist_name,
        tracks,
        skipped_rows,
    })
}

/// Reads and parses a CSV file from disk (supports Cyrillic Windows paths).
pub fn parse_csv_file(path: &Path) -> Result<CsvParseResult, String> {
    let meta = fs::metadata(path)
        .map_err(|e| format!("Не удалось открыть CSV-файл {}: {e}", path.to_string_lossy()))?;
    if meta.len() > MAX_CSV_FILE_BYTES {
        return Err("CSV-файл слишком большой (максимум 10 МБ)".to_string());
    }
    let file = File::open(path)
        .map_err(|e| format!("Не удалось открыть CSV-файл {}: {e}", path.to_string_lossy()))?;
    let mut buf = Vec::with_capacity(meta.len().min(MAX_CSV_FILE_BYTES) as usize);
    file.take(MAX_CSV_FILE_BYTES.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("Не удалось прочитать CSV-файл {}: {e}", path.to_string_lossy()))?;
    if buf.len() as u64 > MAX_CSV_FILE_BYTES {
        return Err("CSV-файл слишком большой (максимум 10 МБ)".to_string());
    }
    let content = String::from_utf8(buf).map_err(|e| {
        format!(
            "CSV-файл {} должен быть в кодировке UTF-8: {e}",
            path.to_string_lossy()
        )
    })?;
    let playlist_name = derive_playlist_name(path);
    parse_csv_str(&content, playlist_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_clean_playlist_name() {
        assert_eq!(
            derive_playlist_name(Path::new(r"C:\Downloads\Liked_Songs (1).csv")),
            "Liked Songs"
        );
        assert_eq!(
            derive_playlist_name(Path::new(r"Мой_плейлист (12).csv")),
            "Мой плейлист"
        );
    }

    #[test]
    fn parses_exportify_csv_with_bom_quotes_and_cyrillic() {
        let sample = "\u{feff}Track URI,ISRC,Track Name,Album Name,Artist Name(s),Duration (ms)\r\n\
spotify:track:1,RU1,\"Ты Никогда Не Узнаешь\",\"EXECUTE, Pt. 3\",\"CAKEBOY;ENTYPE\",145890\r\n\
spotify:track:2,RU2,\"Say \"\"Hi\"\"\",\"Album 2\",\"Big Baby Tape;kizaru\",173303\r\n\
spotify:track:3,RU3,\"\",\"Empty Track\",\"Nobody\",100000\r\n";

        let res = parse_csv_str(sample, "Liked Songs".to_string()).expect("parse exportify");
        assert_eq!(res.playlist_name, "Liked Songs");
        assert_eq!(res.skipped_rows, 1);
        assert_eq!(res.tracks.len(), 2);

        assert_eq!(res.tracks[0].title, "Ты Никогда Не Узнаешь");
        assert_eq!(res.tracks[0].artist, "CAKEBOY, ENTYPE");
        assert_eq!(res.tracks[0].album.as_deref(), Some("EXECUTE, Pt. 3"));
        assert_eq!(res.tracks[0].duration_sec, Some(146));

        assert_eq!(res.tracks[1].title, r#"Say "Hi""#);
        assert_eq!(res.tracks[1].artist, "Big Baby Tape, kizaru");
        assert_eq!(res.tracks[1].duration_sec, Some(173));
    }

    #[test]
    fn parses_semicolon_russian_csv() {
        let sample = "Исполнитель;Название;Длительность\nКино;Группа крови;04:45\n";
        let res = parse_csv_str(sample, "Русский рок".to_string()).expect("parse semicolon");
        assert_eq!(res.tracks.len(), 1);
        assert_eq!(res.tracks[0].artist, "Кино");
        assert_eq!(res.tracks[0].title, "Группа крови");
        assert_eq!(res.tracks[0].duration_sec, Some(285));
    }
}
