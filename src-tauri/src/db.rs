use crate::cleaner;
use crate::csv_import::CsvTrack;
use crate::listenbrainz::build_external_links;
use crate::models::{Playlist, Recommendation, Track};
use crate::scanner::ScannedTrack;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;

#[derive(Debug, Clone)]
pub struct CachedLyrics {
    pub track_id: i64,
    pub plain_lyrics: Option<String>,
    pub synced_lyrics: Option<String>,
    pub source: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone)]
pub struct NewRecommendation {
    pub artist: String,
    pub title: String,
    pub score: f64,
    pub reason: String,
    pub match_url: Option<String>,
    pub cover_url: Option<String>,
}

pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    pub fn open(db_path: &Path) -> Result<Self, rusqlite::Error> {
        let conn = Connection::open(db_path)?;
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA journal_mode = WAL;",
        )?;
        init_schema(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    #[allow(dead_code)]
    pub fn open_in_memory() -> Result<Self, rusqlite::Error> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        init_schema(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn count_tracks(&self) -> Result<i64, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get(0))
    }

    /// Inserts new local tracks or updates metadata of existing ones by `file_path`
    /// while preserving `id`, `play_count`, `skip_count`, `last_played_at`, and playlist links.
    /// Returns `(added, updated)`.
    pub fn upsert_local_tracks(
        &self,
        tracks: &[ScannedTrack],
    ) -> Result<(usize, usize), rusqlite::Error> {
        let mut conn = self.conn.lock().expect("database mutex poisoned");
        let tx = conn.transaction()?;

        let mut added = 0usize;
        let mut updated = 0usize;

        {
            let mut exists_stmt =
                tx.prepare("SELECT 1 FROM tracks WHERE file_path = ?1 LIMIT 1")?;
            let mut upsert_stmt = tx.prepare(
                "INSERT INTO tracks (
                    source_type, file_path, title, artist, album, duration_sec, cover_path
                ) VALUES ('local', ?1, ?2, ?3, ?4, ?5, ?6)
                ON CONFLICT(file_path) DO UPDATE SET
                    title = excluded.title,
                    artist = excluded.artist,
                    album = excluded.album,
                    duration_sec = excluded.duration_sec,
                    cover_path = COALESCE(excluded.cover_path, tracks.cover_path)",
            )?;

            for track in tracks {
                let exists = exists_stmt.exists(params![track.file_path])?;
                upsert_stmt.execute(params![
                    track.file_path,
                    track.title,
                    track.artist,
                    track.album,
                    track.duration_sec,
                    track.cover_path,
                ])?;

                if exists {
                    updated += 1;
                } else {
                    added += 1;
                }
            }
        }

        tx.commit()?;
        Ok((added, updated))
    }

    pub fn get_local_tracks(&self) -> Result<Vec<Track>, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, source_type, file_path, title, artist, album,
                    duration_sec, cover_path, play_count, skip_count, last_played_at
             FROM tracks
             WHERE source_type = 'local'
             ORDER BY LOWER(artist), LOWER(title), id",
        )?;

        let rows = stmt.query_map([], map_track_row)?;
        rows.collect()
    }

    pub fn get_track_by_id(&self, track_id: i64) -> Result<Option<Track>, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.query_row(
            "SELECT id, source_type, file_path, title, artist, album,
                    duration_sec, cover_path, play_count, skip_count, last_played_at
             FROM tracks
             WHERE id = ?1",
            params![track_id],
            map_track_row,
        )
        .optional()
    }

    pub fn record_track_play(
        &self,
        track_id: i64,
        played_at: i64,
    ) -> Result<(i64, i64), rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "UPDATE tracks
             SET play_count = play_count + 1, last_played_at = ?2
             WHERE id = ?1",
            params![track_id, played_at],
        )?;
        conn.query_row(
            "SELECT play_count, skip_count FROM tracks WHERE id = ?1",
            params![track_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
    }

    pub fn record_track_skip(&self, track_id: i64) -> Result<(i64, i64), rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "UPDATE tracks SET skip_count = skip_count + 1 WHERE id = ?1",
            params![track_id],
        )?;
        conn.query_row(
            "SELECT play_count, skip_count FROM tracks WHERE id = ?1",
            params![track_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
    }

    pub fn delete_track(&self, track_id: i64) -> Result<bool, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let affected = conn.execute("DELETE FROM tracks WHERE id = ?1", params![track_id])?;
        Ok(affected > 0)
    }

    pub fn get_known_artists(&self) -> Result<Vec<String>, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT DISTINCT artist FROM tracks
             WHERE source_type = 'local' AND TRIM(artist) != '' AND artist != ?1",
        )?;
        let rows = stmt.query_map(params![cleaner::UNKNOWN_ARTIST], |row| row.get(0))?;
        rows.collect()
    }

    pub fn update_track_metadata(
        &self,
        track_id: i64,
        artist: &str,
        title: &str,
    ) -> Result<bool, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let affected = conn.execute(
            "UPDATE tracks SET artist = ?2, title = ?3 WHERE id = ?1",
            params![track_id, artist, title],
        )?;
        Ok(affected > 0)
    }

    /// Cleans download junk from existing local track titles and splits tracks
    /// marked as `UNKNOWN_ARTIST` using artists already known in the library.
    /// Returns the number of updated rows.
    pub fn repair_unparsed_local_tracks(&self) -> Result<usize, rusqlite::Error> {
        let mut conn = self.conn.lock().expect("database mutex poisoned");
        let tracks: Vec<(i64, String, String)> = {
            let mut stmt = conn.prepare(
                "SELECT id, artist, title FROM tracks WHERE source_type = 'local'",
            )?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        let known_artists: Vec<String> = tracks
            .iter()
            .filter(|(_, artist, _)| {
                !artist.trim().is_empty() && artist != cleaner::UNKNOWN_ARTIST
            })
            .map(|(_, artist, _)| artist.clone())
            .collect();

        let tx = conn.transaction()?;
        let mut repaired = 0usize;
        {
            let mut update_stmt =
                tx.prepare("UPDATE tracks SET artist = ?2, title = ?3 WHERE id = ?1")?;
            for (id, artist, title) in tracks {
                let mut new_artist = artist.clone();
                let mut new_title = cleaner::clean_display_title(&title);

                if new_artist == cleaner::UNKNOWN_ARTIST {
                    if let Some((split_artist, split_title)) =
                        cleaner::try_split_by_known_artists(&new_title, &known_artists)
                    {
                        new_artist = split_artist;
                        new_title = split_title;
                    }
                }

                if new_artist != artist || new_title != title {
                    update_stmt.execute(params![id, new_artist, new_title])?;
                    repaired += 1;
                }
            }
        }
        tx.commit()?;
        Ok(repaired)
    }

    pub fn add_watched_folder(&self, path: &str, added_at: i64) -> Result<(), rusqlite::Error> {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "INSERT OR IGNORE INTO watched_folders (path, added_at) VALUES (?1, ?2)",
            params![trimmed, added_at],
        )?;
        Ok(())
    }

    pub fn get_watched_folders(&self) -> Result<Vec<String>, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let mut stmt =
            conn.prepare("SELECT path FROM watched_folders ORDER BY added_at ASC, path ASC")?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        rows.collect()
    }

    pub fn get_local_file_paths(&self) -> Result<HashSet<String>, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT file_path FROM tracks WHERE source_type = 'local' AND file_path IS NOT NULL",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        rows.collect()
    }

    /// Seeds `watched_folders` from parent directories of existing local tracks
    /// if no folders are tracked yet, so existing libraries begin auto-watching automatically.
    pub fn seed_watched_folders_from_existing_tracks(
        &self,
        now_unix: i64,
    ) -> Result<usize, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let existing_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM watched_folders", [], |r| r.get(0))?;
        if existing_count > 0 {
            return Ok(0);
        }

        let file_paths: Vec<String> = {
            let mut stmt = conn.prepare(
                "SELECT file_path FROM tracks WHERE source_type = 'local' AND file_path IS NOT NULL",
            )?;
            let rows = stmt.query_map([], |row| row.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        let mut parents: HashSet<String> = HashSet::new();
        for fp in file_paths {
            if let Some(parent) = Path::new(&fp).parent() {
                let p = parent.to_string_lossy().into_owned();
                if !p.is_empty() {
                    parents.insert(p);
                }
            }
        }

        let mut inserted = 0usize;
        for dir in parents {
            let affected = conn.execute(
                "INSERT OR IGNORE INTO watched_folders (path, added_at) VALUES (?1, ?2)",
                params![dir, now_unix],
            )?;
            inserted += affected;
        }
        Ok(inserted)
    }

    pub fn create_playlist(
        &self,
        name: &str,
        created_at: i64,
    ) -> Result<Playlist, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "INSERT INTO playlists (name, created_at) VALUES (?1, ?2)",
            params![name, created_at],
        )?;
        let id = conn.last_insert_rowid();
        Ok(Playlist {
            id,
            name: name.to_string(),
            created_at,
            track_count: 0,
        })
    }

    pub fn get_playlists(&self) -> Result<Vec<Playlist>, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT p.id, p.name, p.created_at, COUNT(pt.track_id) AS track_count
             FROM playlists p
             LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id
             GROUP BY p.id
             ORDER BY p.created_at DESC, p.id DESC",
        )?;

        let rows = stmt.query_map([], |row| {
            Ok(Playlist {
                id: row.get(0)?,
                name: row.get(1)?,
                created_at: row.get(2)?,
                track_count: row.get(3)?,
            })
        })?;

        rows.collect()
    }

    pub fn get_playlist_by_id(&self, playlist_id: i64) -> Result<Option<Playlist>, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.query_row(
            "SELECT p.id, p.name, p.created_at, COUNT(pt.track_id) AS track_count
             FROM playlists p
             LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id
             WHERE p.id = ?1
             GROUP BY p.id",
            params![playlist_id],
            |row| {
                Ok(Playlist {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    created_at: row.get(2)?,
                    track_count: row.get(3)?,
                })
            },
        )
        .optional()
    }

    pub fn rename_playlist(
        &self,
        playlist_id: i64,
        new_name: &str,
    ) -> Result<bool, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let affected = conn.execute(
            "UPDATE playlists SET name = ?2 WHERE id = ?1",
            params![playlist_id, new_name],
        )?;
        Ok(affected > 0)
    }

    pub fn delete_playlist(&self, playlist_id: i64) -> Result<bool, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let affected = conn.execute("DELETE FROM playlists WHERE id = ?1", params![playlist_id])?;
        Ok(affected > 0)
    }

    pub fn add_track_to_playlist(
        &self,
        playlist_id: i64,
        track_id: i64,
    ) -> Result<bool, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let next_pos: i64 = conn.query_row(
            "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_tracks WHERE playlist_id = ?1",
            params![playlist_id],
            |row| row.get(0),
        )?;
        let affected = conn.execute(
            "INSERT OR IGNORE INTO playlist_tracks (playlist_id, track_id, position)
             VALUES (?1, ?2, ?3)",
            params![playlist_id, track_id, next_pos],
        )?;
        Ok(affected > 0)
    }

    pub fn remove_track_from_playlist(
        &self,
        playlist_id: i64,
        track_id: i64,
    ) -> Result<bool, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let affected = conn.execute(
            "DELETE FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2",
            params![playlist_id, track_id],
        )?;
        Ok(affected > 0)
    }

    pub fn get_playlist_tracks(&self, playlist_id: i64) -> Result<Vec<Track>, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT t.id, t.source_type, t.file_path, t.title, t.artist, t.album,
                    t.duration_sec, t.cover_path, t.play_count, t.skip_count, t.last_played_at
             FROM playlist_tracks pt
             JOIN tracks t ON t.id = pt.track_id
             WHERE pt.playlist_id = ?1
             ORDER BY pt.position ASC, pt.track_id ASC",
        )?;

        let rows = stmt.query_map(params![playlist_id], map_track_row)?;
        rows.collect()
    }

    /// Creates a playlist populated with external tracks (e.g. imported from a CSV table)
    /// without polluting the local audio library. Reuses existing external rows matching
    /// `(LOWER(artist), LOWER(title))` to avoid duplicates on re-import.
    pub fn create_playlist_from_external_tracks(
        &self,
        name: &str,
        created_at: i64,
        tracks: &[CsvTrack],
    ) -> Result<(Playlist, usize), rusqlite::Error> {
        let mut conn = self.conn.lock().expect("database mutex poisoned");
        let tx = conn.transaction()?;

        tx.execute(
            "INSERT INTO playlists (name, created_at) VALUES (?1, ?2)",
            params![name, created_at],
        )?;
        let playlist_id = tx.last_insert_rowid();

        let mut linked = 0usize;
        {
            let mut find_stmt = tx.prepare(
                "SELECT id FROM tracks
                 WHERE source_type = 'external' AND LOWER(artist) = LOWER(?1) AND LOWER(title) = LOWER(?2)
                 LIMIT 1",
            )?;
            let mut insert_track_stmt = tx.prepare(
                "INSERT INTO tracks (source_type, file_path, title, artist, album, duration_sec)
                 VALUES ('external', NULL, ?1, ?2, ?3, ?4)",
            )?;
            let mut link_stmt = tx.prepare(
                "INSERT OR IGNORE INTO playlist_tracks (playlist_id, track_id, position)
                 VALUES (?1, ?2, ?3)",
            )?;

            for (pos, track) in tracks.iter().enumerate() {
                let existing_id: Option<i64> = find_stmt
                    .query_row(params![track.artist, track.title], |row| row.get(0))
                    .optional()?;

                let track_id = if let Some(id) = existing_id {
                    id
                } else {
                    insert_track_stmt.execute(params![
                        track.title,
                        track.artist,
                        track.album,
                        track.duration_sec,
                    ])?;
                    tx.last_insert_rowid()
                };

                let affected =
                    link_stmt.execute(params![playlist_id, track_id, pos as i64])?;
                linked += affected;
            }
        }

        tx.commit()?;
        Ok((
            Playlist {
                id: playlist_id,
                name: name.to_string(),
                created_at,
                track_count: linked as i64,
            },
            linked,
        ))
    }

    pub fn get_cached_api_response(
        &self,
        cache_key: &str,
        now_unix: i64,
    ) -> Result<Option<String>, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.query_row(
            "SELECT response_json FROM api_cache WHERE cache_key = ?1 AND expires_at > ?2",
            params![cache_key, now_unix],
            |row| row.get(0),
        )
        .optional()
    }

    pub fn get_cached_api_response_stale(
        &self,
        cache_key: &str,
    ) -> Result<Option<String>, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.query_row(
            "SELECT response_json FROM api_cache WHERE cache_key = ?1",
            params![cache_key],
            |row| row.get(0),
        )
        .optional()
    }

    pub fn put_cached_api_response(
        &self,
        cache_key: &str,
        response_json: &str,
        expires_at: i64,
    ) -> Result<(), rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "INSERT INTO api_cache (cache_key, response_json, expires_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(cache_key) DO UPDATE SET
                 response_json = excluded.response_json,
                 expires_at = excluded.expires_at",
            params![cache_key, response_json, expires_at],
        )?;
        Ok(())
    }

    pub fn replace_recommendations(
        &self,
        items: &[NewRecommendation],
    ) -> Result<Vec<Recommendation>, rusqlite::Error> {
        let mut conn = self.conn.lock().expect("database mutex poisoned");
        let tx = conn.transaction()?;

        tx.execute("DELETE FROM recommendations", [])?;
        let mut saved = Vec::with_capacity(items.len());
        {
            let mut stmt = tx.prepare(
                "INSERT INTO recommendations (artist, title, score, reason, match_url, cover_url)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for item in items {
                stmt.execute(params![
                    item.artist,
                    item.title,
                    item.score,
                    item.reason,
                    item.match_url,
                    item.cover_url,
                ])?;
                let id = tx.last_insert_rowid();
                saved.push(Recommendation {
                    id,
                    artist: item.artist.clone(),
                    title: item.title.clone(),
                    score: item.score,
                    reason: item.reason.clone(),
                    match_url: item.match_url.clone(),
                    cover_url: item.cover_url.clone(),
                    links: build_external_links(&item.artist, &item.title),
                });
            }
        }

        tx.commit()?;
        Ok(saved)
    }

    pub fn get_recommendations(&self) -> Result<Vec<Recommendation>, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, artist, title, score, reason, match_url, cover_url
             FROM recommendations
             ORDER BY score DESC, id ASC",
        )?;

        let rows = stmt.query_map([], |row| {
            let artist: String = row.get(1)?;
            let title: String = row.get(2)?;
            let links = build_external_links(&artist, &title);
            Ok(Recommendation {
                id: row.get(0)?,
                artist,
                title,
                score: row.get(3)?,
                reason: row.get(4)?,
                match_url: row.get(5)?,
                cover_url: row.get(6)?,
                links,
            })
        })?;

        rows.collect()
    }

    pub fn update_recommendation_enrichment(
        &self,
        id: i64,
        cover_url: Option<&str>,
        match_url: Option<&str>,
    ) -> Result<bool, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let rows = conn.execute(
            "UPDATE recommendations
             SET cover_url = COALESCE(?2, cover_url),
                 match_url = COALESCE(?3, match_url)
             WHERE id = ?1",
            params![id, cover_url, match_url],
        )?;
        Ok(rows > 0)
    }

    pub fn get_lyrics_cache(
        &self,
        track_id: i64,
    ) -> Result<Option<CachedLyrics>, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.query_row(
            "SELECT track_id, plain_lyrics, synced_lyrics, source, updated_at
             FROM lyrics_cache
             WHERE track_id = ?1",
            params![track_id],
            |row| {
                Ok(CachedLyrics {
                    track_id: row.get(0)?,
                    plain_lyrics: row.get(1)?,
                    synced_lyrics: row.get(2)?,
                    source: row.get(3)?,
                    updated_at: row.get(4)?,
                })
            },
        )
        .optional()
    }

    pub fn upsert_lyrics_cache(
        &self,
        track_id: i64,
        plain_lyrics: Option<&str>,
        synced_lyrics: Option<&str>,
        source: &str,
        updated_at: i64,
    ) -> Result<(), rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "INSERT INTO lyrics_cache (track_id, plain_lyrics, synced_lyrics, source, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(track_id) DO UPDATE SET
                 plain_lyrics = excluded.plain_lyrics,
                 synced_lyrics = excluded.synced_lyrics,
                 source = excluded.source,
                 updated_at = excluded.updated_at",
            params![track_id, plain_lyrics, synced_lyrics, source, updated_at],
        )?;
        Ok(())
    }

    pub fn delete_lyrics_cache(&self, track_id: i64) -> Result<bool, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let rows = conn.execute(
            "DELETE FROM lyrics_cache WHERE track_id = ?1",
            params![track_id],
        )?;
        Ok(rows > 0)
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>, rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), rusqlite::Error> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "INSERT INTO app_settings (key, value)
             VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}

fn map_track_row(row: &rusqlite::Row<'_>) -> Result<Track, rusqlite::Error> {
    Ok(Track {
        id: row.get(0)?,
        source_type: row.get(1)?,
        file_path: row.get(2)?,
        title: row.get(3)?,
        artist: row.get(4)?,
        album: row.get(5)?,
        duration_sec: row.get(6)?,
        cover_path: row.get(7)?,
        play_count: row.get(8)?,
        skip_count: row.get(9)?,
        last_played_at: row.get(10)?,
    })
}

fn init_schema(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS tracks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            source_type TEXT NOT NULL CHECK (source_type IN ('local', 'external')),
            file_path TEXT NULL UNIQUE,
            title TEXT NOT NULL,
            artist TEXT NOT NULL,
            album TEXT NULL,
            duration_sec INTEGER NULL,
            cover_path TEXT NULL,
            play_count INTEGER NOT NULL DEFAULT 0,
            skip_count INTEGER NOT NULL DEFAULT 0,
            last_played_at INTEGER NULL
        );

        CREATE TABLE IF NOT EXISTS playlists (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS playlist_tracks (
            playlist_id INTEGER NOT NULL,
            track_id INTEGER NOT NULL,
            position INTEGER NOT NULL,
            PRIMARY KEY (playlist_id, track_id),
            FOREIGN KEY (playlist_id) REFERENCES playlists(id) ON DELETE CASCADE,
            FOREIGN KEY (track_id) REFERENCES tracks(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS api_cache (
            cache_key TEXT PRIMARY KEY,
            response_json TEXT NOT NULL,
            expires_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS recommendations (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            artist TEXT NOT NULL,
            title TEXT NOT NULL,
            score REAL NOT NULL,
            reason TEXT NOT NULL,
            match_url TEXT NULL,
            cover_url TEXT NULL
        );

        CREATE TABLE IF NOT EXISTS watched_folders (
            path TEXT PRIMARY KEY,
            added_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS lyrics_cache (
            track_id INTEGER PRIMARY KEY,
            plain_lyrics TEXT NULL,
            synced_lyrics TEXT NULL,
            source TEXT NOT NULL,
            updated_at INTEGER NOT NULL,
            FOREIGN KEY (track_id) REFERENCES tracks(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS app_settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_tracks_source_type ON tracks(source_type);
        CREATE INDEX IF NOT EXISTS idx_api_cache_expires ON api_cache(expires_at);
        ",
    )?;

    // Idempotent migration for existing databases created before `cover_url` existed
    let has_cover_url = {
        let mut stmt = conn.prepare("PRAGMA table_info(recommendations)")?;
        let cols: Vec<String> = stmt
            .query_map([], |row| row.get(1))?
            .collect::<Result<_, _>>()?;
        cols.iter().any(|c| c == "cover_url")
    };
    if !has_cover_url {
        conn.execute("ALTER TABLE recommendations ADD COLUMN cover_url TEXT NULL", [])?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_init_schema_creates_all_tables() {
        let db = Database::open_in_memory().expect("failed to open in-memory db");
        let conn = db.conn.lock().expect("lock poisoned");

        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .expect("prepare failed");
        let tables: Vec<String> = stmt
            .query_map([], |row| row.get(0))
            .expect("query failed")
            .collect::<Result<_, _>>()
            .expect("collect failed");

        for expected in [
            "api_cache",
            "app_settings",
            "lyrics_cache",
            "playlist_tracks",
            "playlists",
            "recommendations",
            "tracks",
        ] {
            assert!(
                tables.iter().any(|t| t == expected),
                "missing table {expected}, found: {tables:?}"
            );
        }

        // Verify ON DELETE CASCADE on playlist_tracks
        conn.execute(
            "INSERT INTO tracks (source_type, file_path, title, artist) VALUES ('local', 'C:/Музыка/трек.mp3', 'Трек', 'Артист')",
            [],
        )
        .expect("insert track");
        let track_id = conn.last_insert_rowid();

        conn.execute(
            "INSERT INTO playlists (name, created_at) VALUES ('Любимое', 1700000000)",
            [],
        )
        .expect("insert playlist");
        let playlist_id = conn.last_insert_rowid();

        conn.execute(
            "INSERT INTO playlist_tracks (playlist_id, track_id, position) VALUES (?1, ?2, 0)",
            params![playlist_id, track_id],
        )
        .expect("insert playlist_track");

        conn.execute(
            "DELETE FROM playlists WHERE id = ?1",
            params![playlist_id],
        )
        .expect("delete playlist");

        let remaining: i64 = conn
            .query_row("SELECT COUNT(*) FROM playlist_tracks", [], |r| r.get(0))
            .expect("count playlist_tracks");
        assert_eq!(remaining, 0);

        drop(stmt);
        drop(conn);
        assert_eq!(db.count_tracks().expect("count_tracks"), 1);
    }

    #[test]
    fn test_upsert_and_list_local_tracks() {
        let db = Database::open_in_memory().expect("open in-memory db");

        let initial = vec![
            ScannedTrack {
                file_path: "C:/Музыка/zeta.mp3".to_string(),
                title: "Beta".to_string(),
                artist: "Zeta".to_string(),
                album: Some("Album Z".to_string()),
                duration_sec: Some(200),
                cover_path: Some("C:/cache/cover1.jpg".to_string()),
            },
            ScannedTrack {
                file_path: "C:/Музыка/alpha.mp3".to_string(),
                title: "Alpha".to_string(),
                artist: "alpha".to_string(),
                album: None,
                duration_sec: Some(150),
                cover_path: None,
            },
        ];

        let (added, updated) = db.upsert_local_tracks(&initial).expect("initial upsert");
        assert_eq!((added, updated), (2, 0));

        // Simulate play_count increment on zeta.mp3
        {
            let conn = db.conn.lock().expect("lock");
            conn.execute(
                "UPDATE tracks SET play_count = 5 WHERE file_path = ?1",
                params!["C:/Музыка/zeta.mp3"],
            )
            .expect("update play_count");
        }

        // Re-scan with updated title and None cover_path — play_count and cover_path must survive
        let rescan = vec![ScannedTrack {
            file_path: "C:/Музыка/zeta.mp3".to_string(),
            title: "Beta (Fixed)".to_string(),
            artist: "Zeta".to_string(),
            album: Some("Album Z+".to_string()),
            duration_sec: Some(201),
            cover_path: None,
        }];
        let (added2, updated2) = db.upsert_local_tracks(&rescan).expect("rescan upsert");
        assert_eq!((added2, updated2), (0, 1));

        let tracks = db.get_local_tracks().expect("list tracks");
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].artist, "alpha");
        assert_eq!(tracks[1].artist, "Zeta");
        assert_eq!(tracks[1].title, "Beta (Fixed)");
        assert_eq!(tracks[1].play_count, 5);
        assert_eq!(tracks[1].cover_path.as_deref(), Some("C:/cache/cover1.jpg"));

        assert!(db.delete_track(tracks[0].id).expect("delete first"));
        assert!(!db.delete_track(tracks[0].id).expect("delete again"));
        assert_eq!(db.get_local_tracks().expect("list after delete").len(), 1);
    }

    #[test]
    fn test_record_play_and_skip_stats() {
        let db = Database::open_in_memory().expect("open in-memory db");
        let tracks = vec![ScannedTrack {
            file_path: "C:/Музыка/test.mp3".to_string(),
            title: "Test".to_string(),
            artist: "Artist".to_string(),
            album: None,
            duration_sec: Some(180),
            cover_path: None,
        }];
        db.upsert_local_tracks(&tracks).expect("insert track");
        let id = db.get_local_tracks().expect("list")[0].id;

        assert_eq!(db.record_track_play(id, 1700000100).expect("play 1"), (1, 0));
        assert_eq!(db.record_track_skip(id).expect("skip 1"), (1, 1));
        assert_eq!(db.record_track_play(id, 1700000200).expect("play 2"), (2, 1));

        let fetched = db.get_track_by_id(id).expect("get").expect("exists");
        assert_eq!(fetched.play_count, 2);
        assert_eq!(fetched.skip_count, 1);
        assert_eq!(fetched.last_played_at, Some(1700000200));
    }

    #[test]
    fn test_playlists_crud_and_tracks() {
        let db = Database::open_in_memory().expect("open in-memory db");
        let tracks = vec![
            ScannedTrack {
                file_path: "C:/Музыка/p1.mp3".to_string(),
                title: "First".to_string(),
                artist: "Artist A".to_string(),
                album: None,
                duration_sec: Some(120),
                cover_path: None,
            },
            ScannedTrack {
                file_path: "C:/Музыка/p2.mp3".to_string(),
                title: "Second".to_string(),
                artist: "Artist B".to_string(),
                album: None,
                duration_sec: Some(180),
                cover_path: None,
            },
        ];
        db.upsert_local_tracks(&tracks).expect("insert tracks");
        let local = db.get_local_tracks().expect("list local");

        let pl = db.create_playlist("Любимое", 1700000000).expect("create playlist");
        assert_eq!(pl.name, "Любимое");
        assert_eq!(pl.track_count, 0);

        assert!(db.add_track_to_playlist(pl.id, local[1].id).expect("add second"));
        assert!(db.add_track_to_playlist(pl.id, local[0].id).expect("add first"));
        assert!(!db.add_track_to_playlist(pl.id, local[0].id).expect("duplicate ignored"));

        let fetched = db.get_playlist_by_id(pl.id).expect("get").expect("exists");
        assert_eq!(fetched.track_count, 2);

        let pl_tracks = db.get_playlist_tracks(pl.id).expect("get playlist tracks");
        assert_eq!(pl_tracks.len(), 2);
        // Preserves insertion order (position)
        assert_eq!(pl_tracks[0].title, "Second");
        assert_eq!(pl_tracks[1].title, "First");

        assert!(db.rename_playlist(pl.id, "Избранное").expect("rename"));
        assert_eq!(
            db.get_playlists().expect("list playlists")[0].name,
            "Избранное"
        );

        assert!(db
            .remove_track_from_playlist(pl.id, local[1].id)
            .expect("remove track"));
        assert_eq!(db.get_playlist_tracks(pl.id).expect("tracks").len(), 1);

        assert!(db.delete_playlist(pl.id).expect("delete playlist"));
        assert!(db.get_playlists().expect("empty playlists").is_empty());
        assert_eq!(db.get_local_tracks().expect("local tracks intact").len(), 2);
    }

    #[test]
    fn test_api_cache_and_recommendations_storage() {
        let db = Database::open_in_memory().expect("open in-memory db");

        db.put_cached_api_response("similar_artist:kino", r#"{"ok":true}"#, 2000)
            .expect("put cache");
        assert_eq!(
            db.get_cached_api_response("similar_artist:kino", 1500)
                .expect("fresh hit"),
            Some(r#"{"ok":true}"#.to_string())
        );
        assert_eq!(
            db.get_cached_api_response("similar_artist:kino", 2500)
                .expect("expired miss"),
            None
        );
        assert_eq!(
            db.get_cached_api_response_stale("similar_artist:kino")
                .expect("stale hit"),
            Some(r#"{"ok":true}"#.to_string())
        );

        let items = vec![
            NewRecommendation {
                artist: "Агата Кристи".to_string(),
                title: "Как на войне".to_string(),
                score: 3.4,
                reason: "Похоже на «Группа крови»".to_string(),
                match_url: Some("https://musicbrainz.org/recording/test".to_string()),
                cover_url: Some("https://coverartarchive.org/release/abc/front-250".to_string()),
            },
            NewRecommendation {
                artist: "Наутилус Помпилиус".to_string(),
                title: "Крылья".to_string(),
                score: 5.1,
                reason: "Похоже на «Группа крови»".to_string(),
                match_url: None,
                cover_url: None,
            },
        ];
        let saved = db.replace_recommendations(&items).expect("replace");
        assert_eq!(saved.len(), 2);

        let loaded = db.get_recommendations().expect("get");
        assert_eq!(loaded.len(), 2);
        // Sorted by score DESC
        assert_eq!(loaded[0].title, "Крылья");
        assert_eq!(loaded[0].cover_url, None);
        assert_eq!(loaded[1].title, "Как на войне");
        assert_eq!(
            loaded[1].cover_url.as_deref(),
            Some("https://coverartarchive.org/release/abc/front-250")
        );
        assert!(loaded[0].links.spotify.starts_with("https://open.spotify.com/search/"));
    }

    #[test]
    fn test_repair_unparsed_local_tracks() {
        let db = Database::open_in_memory().expect("open in-memory db");
        let tracks = vec![
            ScannedTrack {
                file_path: "C:/Музыка/1.mp3".to_string(),
                title: "Get You Closer 68779141".to_string(),
                artist: "And One".to_string(),
                album: None,
                duration_sec: Some(200),
                cover_path: None,
            },
            ScannedTrack {
                file_path: "C:/Музыка/2.mp3".to_string(),
                title: "And One Driving With My Darling".to_string(),
                artist: cleaner::UNKNOWN_ARTIST.to_string(),
                album: None,
                duration_sec: Some(180),
                cover_path: None,
            },
        ];
        db.upsert_local_tracks(&tracks).expect("insert");

        let repaired = db.repair_unparsed_local_tracks().expect("repair");
        assert_eq!(repaired, 2);

        let list = db.get_local_tracks().expect("list");
        assert_eq!(list[0].artist, "And One");
        assert_eq!(list[0].title, "Driving With My Darling");
        assert_eq!(list[1].artist, "And One");
        assert_eq!(list[1].title, "Get You Closer");

        let known = db.get_known_artists().expect("known");
        assert_eq!(known, vec!["And One"]);
    }

    #[test]
    fn test_watched_folders_and_seeding() {
        let db = Database::open_in_memory().expect("open in-memory db");
        let tracks = vec![ScannedTrack {
            file_path: "C:/Музыка/Rock/song.mp3".to_string(),
            title: "Song".to_string(),
            artist: "Artist".to_string(),
            album: None,
            duration_sec: Some(120),
            cover_path: None,
        }];
        db.upsert_local_tracks(&tracks).expect("upsert");

        let seeded = db
            .seed_watched_folders_from_existing_tracks(1700000000)
            .expect("seed");
        assert_eq!(seeded, 1);

        // Calling seed again is a no-op once populated
        assert_eq!(
            db.seed_watched_folders_from_existing_tracks(1700000001)
                .expect("seed again"),
            0
        );

        db.add_watched_folder("D:/MoreMusic", 1700000010)
            .expect("add folder");
        let folders = db.get_watched_folders().expect("list folders");
        assert_eq!(folders.len(), 2);
        assert!(folders.contains(&"D:/MoreMusic".to_string()));

        let paths = db.get_local_file_paths().expect("file paths");
        assert!(paths.contains("C:/Музыка/Rock/song.mp3"));
    }

    #[test]
    fn test_create_playlist_from_external_tracks() {
        let db = Database::open_in_memory().expect("open in-memory db");
        let csv_tracks = vec![
            CsvTrack {
                title: "Eyeless".to_string(),
                artist: "Slipknot".to_string(),
                album: Some("Slipknot".to_string()),
                duration_sec: Some(236),
            },
            CsvTrack {
                title: "Clint Eastwood".to_string(),
                artist: "Gorillaz".to_string(),
                album: None,
                duration_sec: Some(340),
            },
        ];

        let (pl1, linked1) = db
            .create_playlist_from_external_tracks("Liked Songs", 1700000000, &csv_tracks)
            .expect("import 1");
        assert_eq!(linked1, 2);
        assert_eq!(pl1.track_count, 2);
        // Must NOT pollute local library
        assert!(db.get_local_tracks().expect("local empty").is_empty());

        let loaded = db.get_playlist_tracks(pl1.id).expect("playlist tracks");
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].source_type, "external");
        assert_eq!(loaded[0].title, "Eyeless");
        assert_eq!(loaded[1].title, "Clint Eastwood");

        // Re-importing should reuse external track rows rather than duplicating them
        let (_pl2, linked2) = db
            .create_playlist_from_external_tracks("Liked Songs 2", 1700000010, &csv_tracks)
            .expect("import 2");
        assert_eq!(linked2, 2);
        assert_eq!(db.count_tracks().expect("total tracks without dupes"), 2);
    }
}
