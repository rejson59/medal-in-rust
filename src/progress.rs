//! Live encoder telemetry.
//!
//! FFmpeg writes `key=value` blocks to the URL given by `-progress` and closes
//! every block with `progress=continue`. We point that at a small file in the
//! temp dir and poll it, which costs the capture path nothing (the pipe with the
//! MP4 stays untouched) and works the same on every OS.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Telemetry {
    /// Frames pushed by the encoder.
    pub frame: u64,
    /// Encoder output rate (frames per second of media).
    pub fps: f64,
    pub bitrate_kbps: f64,
    /// Encoding speed relative to realtime; `1.0` means "just keeps up".
    pub speed: f64,
    pub drop_frames: u64,
    pub dup_frames: u64,
    /// Media time produced, in milliseconds.
    pub out_time_ms: u64,
}

impl Telemetry {
    /// Wall-clock budget the encoder uses per second of media (1.0 = full).
    pub fn headroom(&self) -> f64 {
        if self.speed > 0.0 {
            self.speed
        } else {
            0.0
        }
    }
}

pub fn progress_path() -> PathBuf {
    std::env::temp_dir().join(format!("medal-progress-{}.txt", std::process::id()))
}

fn number(text: &str) -> f64 {
    text.trim()
        .trim_end_matches("kbits/s")
        .trim_end_matches('x')
        .trim()
        .parse::<f64>()
        .unwrap_or(0.0)
}

/// Parses one complete block (the part before a `progress=` line).
pub fn parse_block(block: &str) -> Option<Telemetry> {
    let mut telemetry = Telemetry::default();
    let mut seen = false;
    for line in block.lines() {
        let (key, value) = match line.split_once('=') {
            Some(pair) => pair,
            None => continue,
        };
        match key.trim() {
            "frame" => {
                telemetry.frame = value.trim().parse().unwrap_or(0);
                seen = true;
            }
            "fps" => telemetry.fps = number(value),
            "bitrate" => telemetry.bitrate_kbps = number(value),
            "speed" => telemetry.speed = number(value),
            "drop_frames" => telemetry.drop_frames = value.trim().parse().unwrap_or(0),
            "dup_frames" => telemetry.dup_frames = value.trim().parse().unwrap_or(0),
            "out_time_ms" => telemetry.out_time_ms = value.trim().parse().unwrap_or(0),
            _ => {}
        }
    }
    if seen {
        Some(telemetry)
    } else {
        None
    }
}

/// Reads the last *complete* block from the progress file.
pub fn read(path: &Path) -> Option<Telemetry> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut ends: Vec<usize> = Vec::new();
    let mut offset = 0usize;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with("progress=") {
            ends.push(offset + line.len());
        }
        offset += line.len();
    }
    let end = *ends.last()?;
    let start = if ends.len() >= 2 {
        ends[ends.len() - 2]
    } else {
        0
    };
    parse_block(&text[start..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
frame=120
fps=59.94
stream_0_0_q=23.0
bitrate= 8420.3kbits/s
total_size=3512320
out_time_us=2000000
out_time_ms=2000000
out_time=00:00:02.000000
dup_frames=0
drop_frames=2
speed=1.01x
progress=continue
";

    #[test]
    fn parses_a_block() {
        let telemetry = parse_block(SAMPLE).expect("blok powinien sie parsowac");
        assert_eq!(telemetry.frame, 120);
        assert!((telemetry.fps - 59.94).abs() < 1e-6);
        assert!((telemetry.bitrate_kbps - 8420.3).abs() < 1e-6);
        assert!((telemetry.speed - 1.01).abs() < 1e-6);
        assert_eq!(telemetry.drop_frames, 2);
        assert_eq!(telemetry.out_time_ms, 2_000_000);
    }

    #[test]
    fn reads_only_the_last_complete_block() {
        let dir = std::env::temp_dir().join("medal-progress-test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("progress.txt");
        let mut text = String::new();
        text.push_str(&SAMPLE);
        text.push_str("frame=180\nfps=60.00\nbitrate=9000.0kbits/s\nspeed=1.02x\ndrop_frames=0\nprogress=continue\n");
        text.push_str("frame=190\nfps=60.00\n"); // incomplete trailing block
        std::fs::write(&path, text).unwrap();
        let telemetry = read(&path).expect("ostatni kompletny blok");
        assert_eq!(telemetry.frame, 180);
        assert!((telemetry.speed - 1.02).abs() < 1e-6);
    }

    #[test]
    fn missing_file_is_not_an_error() {
        assert!(read(Path::new("/nonexistent/medal/progress")).is_none());
    }
}
