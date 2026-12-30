use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const LOG_FILE_NAME: &str = "app_log.txt";
const PREV_LOG_FILE_NAME: &str = "app_log.prev.txt";
const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024; // 2 MB

static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();
static LOG_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn lock() -> &'static Mutex<()> {
    LOG_LOCK.get_or_init(|| Mutex::new(()))
}

/// Initializes the file logger inside `app_data_dir/app_log.txt`.
pub fn init(app_data_dir: &Path) -> PathBuf {
    let _ = fs::create_dir_all(app_data_dir);
    let path = app_data_dir.join(LOG_FILE_NAME);
    let _ = LOG_PATH.set(path.clone());
    log_info("app", &format!("=== Запущен Sonora (лог: {}) ===", path.to_string_lossy()));
    path
}

fn format_utc_timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let days = secs.div_euclid(86_400);
    let day_secs = secs.rem_euclid(86_400);
    let hour = day_secs / 3600;
    let minute = (day_secs % 3600) / 60;
    let second = day_secs % 60;

    // Howard Hinnant civil-from-days algorithm
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    format!("{year:04}-{m:02}-{d:02} {hour:02}:{minute:02}:{second:02}")
}

fn write_line_to_path(path: &Path, level: &str, module: &str, message: &str) {
    if let Ok(meta) = fs::metadata(path) {
        if meta.len() >= MAX_LOG_BYTES {
            if let Some(parent) = path.parent() {
                let prev = parent.join(PREV_LOG_FILE_NAME);
                let _ = fs::remove_file(&prev);
                let _ = fs::rename(path, prev);
            }
        }
    }

    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let ts = format_utc_timestamp();
        let line = format!("[{ts}] [{level}] [{module}] {message}\n");
        let _ = file.write_all(line.as_bytes());
    }
}

fn log_message(level: &str, module: &str, message: &str) {
    let Some(path) = LOG_PATH.get() else {
        return;
    };
    let _guard = match lock().lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    write_line_to_path(path, level, module, message);
}

pub fn log_info(module: &str, message: &str) {
    log_message("INFO", module, message);
}

pub fn log_warn(module: &str, message: &str) {
    log_message("WARN", module, message);
}

pub fn log_error(module: &str, message: &str) {
    log_message("ERROR", module, message);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_formatted_log_line_to_file() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("adp_log_test_{nanos}"));
        fs::create_dir_all(&dir).expect("create dir");
        let file = dir.join(LOG_FILE_NAME);

        write_line_to_path(&file, "INFO", "scanner", "Найдено треков: 3");
        write_line_to_path(&file, "WARN", "listenbrainz", "HTTP 503 retry");

        let content = fs::read_to_string(&file).expect("read log");
        assert!(content.contains("[INFO] [scanner] Найдено треков: 3"));
        assert!(content.contains("[WARN] [listenbrainz] HTTP 503 retry"));

        let _ = fs::remove_dir_all(&dir);
    }
}
