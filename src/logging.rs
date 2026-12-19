//! Logowanie do pliku z rotacją — dla aplikacji desktopowej i CLI.
//!
//! Każdy wpis ma czas (UTC, ISO 8601), poziom, kontekst operacji i treść.
//! Plik jest rotowany, gdy przekroczy `max_bytes` (stary trafia do `*.1.log`),
//! a błąd zapisu logu nigdy nie wywala aplikacji: próbujemy ponownie przy
//! następnym wpisie. Ścieżka bierze się z `paths::log_file()`.

use crate::fsutil;
use crate::paths;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn label(self) -> &'static str {
        match self {
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        }
    }
}

pub struct Logger {
    path: PathBuf,
    max_bytes: u64,
    file: Mutex<Option<File>>,
}

impl Logger {
    pub fn new(path: PathBuf, max_bytes: u64) -> Logger {
        Logger {
            path,
            max_bytes: max_bytes.max(16 * 1024),
            file: Mutex::new(None),
        }
    }

    /// Domyślny logger aplikacji: `%LOCALAPPDATA%\medal\logs\medal-desktop.log`.
    pub fn open_default() -> Logger {
        Logger::new(paths::log_file(), 1024 * 1024)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn dir(&self) -> PathBuf {
        self.path
            .parent()
            .map(|parent| parent.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    /// Plik logu po rotacji (starszy wpis).
    pub fn rotated_path(&self) -> PathBuf {
        let stem = self
            .path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| String::from("medal"));
        self.path.with_file_name(format!("{}.1.log", stem))
    }

    pub fn info(&self, context: &str, message: &str) {
        self.log(Level::Info, context, message);
    }

    pub fn warn(&self, context: &str, message: &str) {
        self.log(Level::Warn, context, message);
    }

    pub fn error(&self, context: &str, message: &str) {
        self.log(Level::Error, context, message);
    }

    /// Jeden wpis; nigdy nie panikuje i nie blokuje UI na dłużej niż zapis.
    pub fn log(&self, level: Level, context: &str, message: &str) {
        let line = format!(
            "{} {:<5} [{}] {}\n",
            timestamp(fsutil::unix_now()),
            level.label(),
            sanitize(context, 48),
            sanitize(message, 2000)
        );
        let mut guard = match self.file.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if guard.is_none() {
            *guard = self.open();
        }
        let file = match guard.as_mut() {
            Some(file) => file,
            None => {
                // Nie ma jak zapisać (brak uprawnień, pełny dysk) — nie zaśmiecamy
                // konsoli GUI, ale nie gubimy informacji w kodzie.
                return;
            }
        };
        let too_big = file
            .metadata()
            .map(|meta| meta.len() + line.len() as u64 > self.max_bytes)
            .unwrap_or(false);
        if too_big {
            if self.rotate().is_ok() {
                *guard = self.open();
            }
        }
        if let Some(file) = guard.as_mut() {
            let _ = file.write_all(line.as_bytes());
            let _ = file.flush();
        }
    }

    /// Archiwizuje bieżący log do `*.1.log` (przycisk „Archiwizuj” w UI).
    ///
    /// Uchwyt pliku jest zamykany przed zmianą nazwy — Windows nie pozwala
    /// przemianować otwartego pliku.
    pub fn rotate_now(&self) -> Result<(), String> {
        if let Ok(mut guard) = self.file.lock() {
            *guard = None;
        }
        if !self.path.exists() {
            return Ok(());
        }
        let rotated = self.rotated_path();
        let _ = fs::remove_file(&rotated);
        fs::rename(&self.path, &rotated)
            .map_err(|error| format!("{}: {error}", self.path.display()))
    }

    /// Ostatnie `limit` linii logu (do podglądu w ustawieniach i raportu).
    pub fn tail(&self, limit: usize) -> Vec<String> {
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(_) => return Vec::new(),
        };
        let lines: Vec<&str> = text.lines().collect();
        let start = lines.len().saturating_sub(limit);
        lines[start..].iter().map(|line| line.to_string()).collect()
    }

    fn open(&self) -> Option<File> {
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .ok()
    }

    fn rotate(&self) -> std::io::Result<()> {
        let rotated = self.rotated_path();
        let _ = fs::remove_file(&rotated);
        fs::rename(&self.path, &rotated)
    }
}

/// Odczyt ostatnich linii dowolnego pliku logu (np. logu silnika).
///
/// Brak pliku to nie błąd — po prostu pusta lista.
pub fn tail(path: &Path, limit: usize) -> Result<Vec<String>, String> {
    match fs::read_to_string(path) {
        Ok(text) => {
            let lines: Vec<&str> = text.lines().collect();
            let start = lines.len().saturating_sub(limit);
            Ok(lines[start..].iter().map(|line| line.to_string()).collect())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

/// Globalny logger aplikacji okienkowej (jeden plik, jeden uchwyt).
pub fn logger() -> &'static Logger {
    static GLOBAL: std::sync::OnceLock<Logger> = std::sync::OnceLock::new();
    GLOBAL.get_or_init(Logger::open_default)
}

pub fn log_info(context: &str, message: &str) {
    logger().info(context, message);
}

pub fn log_warn(context: &str, message: &str) {
    logger().warn(context, message);
}

pub fn log_error(context: &str, message: &str) {
    logger().error(context, message);
}

/// Czas w ISO 8601 (UTC), bez zależności — ręczna konwersja dni.
pub fn timestamp(unix_secs: u64) -> String {
    let days = unix_secs / 86_400;
    let seconds = unix_secs % 86_400;
    let (year, month, day) = civil_from_days(days as i64);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        year,
        month,
        day,
        seconds / 3600,
        (seconds % 3600) / 60,
        seconds % 60
    )
}

/// Algorytm Howarda Hinnanta: dni od 1970-01-01 -> (rok, miesiąc, dzień).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as i64; // 0..146096
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // 0..399
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // 0..365
    let mp = (5 * doy + 2) / 153; // 0..11
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if m <= 2 { y + 1 } else { y };
    (year, m, d)
}

/// Wpisy nie mogą łamać linii (inaczej rotacja i grep przestają działać).
fn sanitize(text: &str, limit: usize) -> String {
    let mut out = String::with_capacity(text.len().min(limit));
    for ch in text.chars() {
        if out.chars().count() >= limit {
            out.push('…');
            break;
        }
        match ch {
            '\n' | '\r' | '\t' => out.push(' '),
            c if (c as u32) < 0x20 => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("medal-log-{}-{}", name, fsutil::unix_now()));
        let _ = fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn timestamp_is_iso_utc() {
        assert_eq!(timestamp(0), "1970-01-01T00:00:00Z");
        // 2026-12-19T12:34:56Z
        assert_eq!(timestamp(1_797_683_696), "2026-12-19T12:34:56Z");
    }

    #[test]
    fn writes_lines_with_level_and_context() {
        let dir = temp_dir("write");
        let logger = Logger::new(dir.join("a.log"), 64 * 1024);
        logger.info("start", "aplikacja wystartowala");
        logger.error("save", "nie ma miejsca");
        let tail = logger.tail(10);
        assert_eq!(tail.len(), 2);
        assert!(tail[0].contains(" INFO  [start]"));
        assert!(tail[1].contains(" ERROR [save]"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotates_when_too_big() {
        let dir = temp_dir("rotate");
        let logger = Logger::new(dir.join("a.log"), 16 * 1024);
        for index in 0..400 {
            logger.info("test", &format!("wpis numer {}", index));
        }
        assert!(logger.rotated_path().exists(), "stary log powinien byc odlozony");
        // Nowy plik nie przekracza limitu (z dokladnoscia do jednej linii).
        let size = fs::metadata(logger.path()).map(|meta| meta.len()).unwrap_or(0);
        assert!(size <= 16 * 1024 + 256, "plik po rotacji: {} B", size);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitize_keeps_one_line() {
        assert_eq!(sanitize("a\nb\tc", 100), "a b c");
        assert!(sanitize("x".repeat(50).as_str(), 10).chars().count() <= 11);
    }
}
