//! Filesystem + time helpers. Deliberately dependency free (no chrono, no walkdir).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn unix_now() -> u64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs(),
        Err(_) => 0,
    }
}

/// Converts "days since unix epoch" into (year, month, day).
/// Howard Hinnant's `civil_from_days`, integer only, valid for any sane date.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as i64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

/// `2026-12-19_18-30-05` in the given offset from UTC (minutes east).
pub fn format_stamp(unix_secs: u64, tz_offset_minutes: i32) -> String {
    let shifted = unix_secs as i64 + (tz_offset_minutes as i64) * 60;
    let days = shifted.div_euclid(86_400);
    let rem = shifted.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
        y,
        m,
        d,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

pub fn human_bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = n as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} {}", n, UNITS[unit])
    } else {
        format!("{:.1} {}", value, UNITS[unit])
    }
}

/// Keeps clip names safe on Windows, macOS and Linux + for upload endpoints.
pub fn sanitize_title(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut last_was_dash = false;
    for ch in title.chars() {
        let keep = ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' || ch == '-' || ch == ' ';
        if keep {
            if ch == ' ' {
                if !last_was_dash {
                    out.push('-');
                    last_was_dash = true;
                }
            } else {
                out.push(ch);
                last_was_dash = false;
            }
        } else if !last_was_dash {
            out.push('-');
            last_was_dash = true;
        }
        if out.len() >= 48 {
            break;
        }
    }
    let trimmed = out.trim_matches(|c| c == '-' || c == '.').to_string();
    if trimmed.is_empty() {
        "clip".to_string()
    } else {
        trimmed
    }
}

pub fn ensure_dir(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)
}

/// `dir/stem.ext`, `dir/stem-2.ext`, ... never overwrites an existing clip.
pub fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{}.{}", stem, ext));
    if !first.exists() {
        return first;
    }
    for n in 2u32..10_000 {
        let candidate = dir.join(format!("{}-{}.{}", stem, n, ext));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{}-{}.{}", stem, unix_now(), ext))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_formats() {
        assert_eq!(format_stamp(0, 0), "1970-01-01_00-00-00");
        // 2026-12-19T18:30:05Z
        assert_eq!(format_stamp(1_797_705_005, 0), "2026-12-19_18-30-05");
        assert_eq!(format_stamp(1_797_705_005, 60), "2026-12-19_19-30-05");
        // a leap day, to exercise the calendar math
        assert_eq!(format_stamp(1_709_164_800, 0), "2024-02-29_00-00-00");
    }

    #[test]
    fn titles_are_sanitized() {
        assert_eq!(sanitize_title("Ace 1v5 / clutch!"), "Ace-1v5-clutch");
        assert_eq!(sanitize_title("   "), "clip");
    }
}
