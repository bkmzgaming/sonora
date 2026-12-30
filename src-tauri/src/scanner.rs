use crate::cleaner;
use crate::logger;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::{MimeType, PictureType};
use lofty::tag::Accessor;
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use walkdir::WalkDir;

const SUPPORTED_EXTENSIONS: &[&str] = &["mp3", "flac", "ogg", "wav"];

#[derive(Debug, Clone)]
pub struct ScannedTrack {
    pub file_path: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_sec: Option<i64>,
    pub cover_path: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ScanResult {
    pub tracks: Vec<ScannedTrack>,
    pub scanned_files: usize,
    pub skipped_errors: usize,
}

fn is_supported_audio(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = ext.to_ascii_lowercase();
    SUPPORTED_EXTENSIONS.contains(&lower.as_str())
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;
    let mut hash = FNV_OFFSET;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

fn extension_for_mime(mime: Option<&MimeType>) -> &'static str {
    match mime {
        Some(MimeType::Png) => "png",
        Some(MimeType::Jpeg) => "jpg",
        Some(MimeType::Gif) => "gif",
        Some(MimeType::Bmp) => "bmp",
        _ => "jpg",
    }
}

fn save_cover_to_cache(
    data: &[u8],
    mime: Option<&MimeType>,
    covers_dir: &Path,
) -> Option<String> {
    if data.is_empty() {
        return None;
    }
    let hash = fnv1a_64(data);
    let ext = extension_for_mime(mime);
    let target = covers_dir.join(format!("{hash:016x}.{ext}"));

    if !target.exists() && fs::write(&target, data).is_err() {
        return None;
    }
    Some(target.to_string_lossy().into_owned())
}

fn non_empty_trimmed(val: Option<String>) -> Option<String> {
    val.and_then(|s| {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

fn extract_track_metadata(path: &Path, covers_dir: &Path) -> ScannedTrack {
    let (fallback_artist, fallback_title) = cleaner::parse_filename_metadata(path);
    let file_path = path.to_string_lossy().into_owned();

    let Ok(tagged) = lofty::read_from_path(path) else {
        return ScannedTrack {
            file_path,
            title: cleaner::clean_display_title(&fallback_title),
            artist: fallback_artist,
            album: None,
            duration_sec: None,
            cover_path: None,
        };
    };

    let secs = tagged.properties().duration().as_secs() as i64;
    let duration_sec = if secs > 0 { Some(secs) } else { None };

    let mut title = None;
    let mut artist = None;
    let mut album = None;
    let mut cover_path = None;

    if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
        title = non_empty_trimmed(tag.title().map(|s| s.into_owned()));
        artist = non_empty_trimmed(tag.artist().map(|s| s.into_owned()));
        album = non_empty_trimmed(tag.album().map(|s| s.into_owned()));

        let picture = tag
            .pictures()
            .iter()
            .find(|p| p.pic_type() == PictureType::CoverFront)
            .or_else(|| tag.pictures().first());

        if let Some(pic) = picture {
            cover_path = save_cover_to_cache(pic.data(), pic.mime_type(), covers_dir);
        }
    }

    let final_title = cleaner::clean_display_title(&title.unwrap_or(fallback_title));

    ScannedTrack {
        file_path,
        title: final_title,
        artist: artist.unwrap_or(fallback_artist),
        album,
        duration_sec,
        cover_path,
    }
}

/// Recursively scans `root_dir` for audio files, extracts metadata via `lofty`,
/// caches embedded cover art into `covers_dir`, and runs a second pass to split
/// separator-less titles using known artists from both `existing_known_artists` and this scan.
pub fn scan_directory(
    root_dir: &Path,
    covers_dir: &Path,
    existing_known_artists: &[String],
) -> Result<ScanResult, String> {
    scan_directory_filtered(root_dir, covers_dir, None, existing_known_artists)
}

/// Fast incremental scan used by the background watcher: skips files whose path is
/// already present in `existing_paths`, avoiding unnecessary `lofty` metadata reads.
pub fn scan_directory_for_new_files(
    root_dir: &Path,
    covers_dir: &Path,
    existing_paths: &HashSet<String>,
    existing_known_artists: &[String],
) -> Result<ScanResult, String> {
    scan_directory_filtered(root_dir, covers_dir, Some(existing_paths), existing_known_artists)
}

fn scan_directory_filtered(
    root_dir: &Path,
    covers_dir: &Path,
    skip_existing: Option<&HashSet<String>>,
    existing_known_artists: &[String],
) -> Result<ScanResult, String> {
    if !root_dir.exists() {
        return Err(format!("Папка не найдена: {}", root_dir.to_string_lossy()));
    }
    if !root_dir.is_dir() {
        return Err(format!(
            "Указанный путь не является папкой: {}",
            root_dir.to_string_lossy()
        ));
    }

    fs::create_dir_all(covers_dir)
        .map_err(|e| format!("Не удалось создать папку кэша обложек: {e}"))?;

    let mut tracks = Vec::new();
    let mut scanned_files = 0usize;
    let mut skipped_errors = 0usize;

    for entry in WalkDir::new(root_dir).follow_links(false) {
        let Ok(entry) = entry else {
            skipped_errors += 1;
            continue;
        };

        if !entry.file_type().is_file() {
            continue;
        }

        let path = entry.path();
        if !is_supported_audio(path) {
            continue;
        }

        if let Some(existing) = skip_existing {
            let path_str = path.to_string_lossy();
            if existing.contains(path_str.as_ref()) {
                continue;
            }
        }

        scanned_files += 1;
        if fs::metadata(path).is_err() {
            skipped_errors += 1;
            logger::log_warn(
                "scanner",
                &format!("Не удалось прочитать метаданные файла: {}", path.to_string_lossy()),
            );
            continue;
        }

        tracks.push(extract_track_metadata(path, covers_dir));
    }

    // Second pass: resolve unsplit filenames using known artists from DB + current scan
    let mut known_set: HashSet<String> = HashSet::new();
    let mut all_known_artists: Vec<String> = Vec::new();
    for artist in existing_known_artists
        .iter()
        .map(|s| s.as_str())
        .chain(tracks.iter().map(|t| t.artist.as_str()))
    {
        let trimmed = artist.trim();
        if !trimmed.is_empty()
            && trimmed != cleaner::UNKNOWN_ARTIST
            && known_set.insert(trimmed.to_lowercase())
        {
            all_known_artists.push(trimmed.to_string());
        }
    }

    for track in &mut tracks {
        if track.artist == cleaner::UNKNOWN_ARTIST {
            if let Some((artist, title)) =
                cleaner::try_split_by_known_artists(&track.title, &all_known_artists)
            {
                track.artist = artist;
                track.title = title;
            }
        }
    }

    Ok(ScanResult {
        tracks,
        scanned_files,
        skipped_errors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_silent_wav(sample_rate: u32, seconds: u32) -> Vec<u8> {
        let num_samples = sample_rate * seconds;
        let channels: u16 = 1;
        let bits_per_sample: u16 = 8;
        let byte_rate = sample_rate * u32::from(channels) * u32::from(bits_per_sample) / 8;
        let block_align = channels * bits_per_sample / 8;
        let data_size = num_samples * u32::from(block_align);
        let chunk_size = 36 + data_size;

        let mut buf = Vec::with_capacity(44 + data_size as usize);
        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&chunk_size.to_le_bytes());
        buf.extend_from_slice(b"WAVE");
        buf.extend_from_slice(b"fmt ");
        buf.extend_from_slice(&16u32.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&channels.to_le_bytes());
        buf.extend_from_slice(&sample_rate.to_le_bytes());
        buf.extend_from_slice(&byte_rate.to_le_bytes());
        buf.extend_from_slice(&block_align.to_le_bytes());
        buf.extend_from_slice(&bits_per_sample.to_le_bytes());
        buf.extend_from_slice(b"data");
        buf.extend_from_slice(&data_size.to_le_bytes());
        buf.resize(44 + data_size as usize, 128);
        buf
    }

    #[test]
    fn scan_directory_handles_cyrillic_and_ignores_non_audio() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time went backwards")
            .as_nanos();
        let root = std::env::temp_dir().join(format!("adp_scan_test_{nanos}_Музыка"));
        let covers = root.join("обложки");
        fs::create_dir_all(&root).expect("create test root");

        fs::write(root.join("01 - Кино - Группа крови.wav"), make_silent_wav(8000, 1))
            .expect("write wav 1");
        fs::write(
            root.join("Кино Пачка сигарет 320K.wav"),
            make_silent_wav(8000, 1),
        )
        .expect("write wav 2");
        fs::write(root.join("readme.txt"), b"not audio").expect("write txt");

        let res = scan_directory(&root, &covers, &[]).expect("scan_directory failed");
        assert_eq!(res.scanned_files, 2);
        assert_eq!(res.skipped_errors, 0);
        assert_eq!(res.tracks.len(), 2);

        let first = res
            .tracks
            .iter()
            .find(|t| t.title == "Группа крови")
            .expect("first track");
        assert_eq!(first.artist, "Кино");
        assert_eq!(first.duration_sec, Some(1));

        let second = res
            .tracks
            .iter()
            .find(|t| t.title == "Пачка сигарет")
            .expect("second track split by known artist");
        assert_eq!(second.artist, "Кино");

        let _ = fs::remove_dir_all(&root);
    }
}
