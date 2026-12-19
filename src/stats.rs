//! Live counters shared between the capture thread, the IPC server and the CLI.
//! Everything is lock free (atomics) so the encoder thread never waits on the UI.

use crate::fsutil::{human_bytes, unix_now};
use crate::progress::Telemetry;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

pub struct Stats {
    pub started_unix: AtomicU64,
    pub fragments: AtomicU64,
    pub samples: AtomicU64,
    pub bytes: AtomicU64,
    pub ring_bytes: AtomicU64,
    pub saves: AtomicU64,
    pub last_save_ms: AtomicU64,
    pub last_save_bytes: AtomicU64,
    pub restarts: AtomicU64,
    pub buffer_span_ms: AtomicU64,
    /// Encoder telemetry (from FFmpeg `-progress`), stored as fixed point.
    pub enc_fps_x100: AtomicU64,
    pub enc_speed_x1000: AtomicU64,
    pub enc_bitrate_kbps: AtomicU64,
    pub drop_frames: AtomicU64,
    pub dup_frames: AtomicU64,
    pub encoded_ms: AtomicU64,
    pub pipeline: Mutex<String>,
}

impl Stats {
    pub fn new() -> Stats {
        Stats {
            started_unix: AtomicU64::new(unix_now()),
            fragments: AtomicU64::new(0),
            samples: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            ring_bytes: AtomicU64::new(0),
            saves: AtomicU64::new(0),
            last_save_ms: AtomicU64::new(0),
            last_save_bytes: AtomicU64::new(0),
            restarts: AtomicU64::new(0),
            buffer_span_ms: AtomicU64::new(0),
            enc_fps_x100: AtomicU64::new(0),
            enc_speed_x1000: AtomicU64::new(0),
            enc_bitrate_kbps: AtomicU64::new(0),
            drop_frames: AtomicU64::new(0),
            dup_frames: AtomicU64::new(0),
            encoded_ms: AtomicU64::new(0),
            pipeline: Mutex::new(String::new()),
        }
    }

    pub fn add_fragment(&self, bytes: u64, samples: u64) {
        self.fragments.fetch_add(1, Ordering::Relaxed);
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
        self.samples.fetch_add(samples, Ordering::Relaxed);
    }

    /// Called by the `-progress` watcher thread, ~2x per second.
    pub fn set_telemetry(&self, telemetry: &Telemetry) {
        self.enc_fps_x100
            .store((telemetry.fps.max(0.0) * 100.0) as u64, Ordering::Relaxed);
        self.enc_speed_x1000.store(
            (telemetry.speed.max(0.0) * 1000.0) as u64,
            Ordering::Relaxed,
        );
        self.enc_bitrate_kbps
            .store(telemetry.bitrate_kbps.max(0.0) as u64, Ordering::Relaxed);
        self.drop_frames
            .store(telemetry.drop_frames, Ordering::Relaxed);
        self.dup_frames.store(telemetry.dup_frames, Ordering::Relaxed);
        self.encoded_ms
            .store(telemetry.out_time_ms, Ordering::Relaxed);
    }

    pub fn telemetry_line(&self) -> String {
        let speed = self.enc_speed_x1000.load(Ordering::Relaxed) as f64 / 1000.0;
        if speed <= 0.0 {
            return String::from("brak danych (enkoder dopiero startuje)");
        }
        format!(
            "{:.1} kl./s, zapas {:.2}x, {} kbit/s, drop {} / dup {}",
            self.enc_fps_x100.load(Ordering::Relaxed) as f64 / 100.0,
            speed,
            self.enc_bitrate_kbps.load(Ordering::Relaxed),
            self.drop_frames.load(Ordering::Relaxed),
            self.dup_frames.load(Ordering::Relaxed)
        )
    }

    pub fn set_pipeline(&self, text: &str) {
        if let Ok(mut guard) = self.pipeline.lock() {
            guard.clear();
            guard.push_str(text);
        }
    }

    pub fn pipeline_text(&self) -> String {
        self.pipeline
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| String::from("<unavailable>"))
    }

    pub fn uptime_secs(&self) -> u64 {
        unix_now().saturating_sub(self.started_unix.load(Ordering::Relaxed))
    }

    /// Throughput of the encoded stream (kbit/s) since the session started.
    pub fn bitrate_kbps(&self) -> u64 {
        let up = self.uptime_secs().max(1);
        self.bytes.load(Ordering::Relaxed) * 8 / 1000 / up
    }

    fn json_escape(text: &str) -> String {
        let mut out = String::with_capacity(text.len() + 4);
        for ch in text.chars() {
            match ch {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                c if (c as u32) < 0x20 => out.push(' '),
                c => out.push(c),
            }
        }
        out
    }

    /// Maszynowy stan dla `medal status --json` (overlaye, Stream Deck, skrypty).
    pub fn report_json(&self) -> String {
        let load = |value: &AtomicU64| value.load(Ordering::Relaxed);
        let pipeline = self
            .pipeline
            .lock()
            .map(|text| text.clone())
            .unwrap_or_default();
        format!(
            "{{\"fragments\":{},\"samples\":{},\"bytes\":{},\"ring_bytes\":{},\"saves\":{},\"last_save_ms\":{},\"last_save_bytes\":{},\"restarts\":{},\"buffer_span_ms\":{},\"encoder\":{{\"fps\":{:.2},\"speed\":{:.3},\"bitrate_kbps\":{},\"drop_frames\":{},\"dup_frames\":{},\"encoded_ms\":{}}},\"pipeline\":\"{}\"}}",
            load(&self.fragments),
            load(&self.samples),
            load(&self.bytes),
            load(&self.ring_bytes),
            load(&self.saves),
            load(&self.last_save_ms),
            load(&self.last_save_bytes),
            load(&self.restarts),
            load(&self.buffer_span_ms),
            load(&self.enc_fps_x100) as f64 / 100.0,
            load(&self.enc_speed_x1000) as f64 / 1000.0,
            load(&self.enc_bitrate_kbps),
            load(&self.drop_frames),
            load(&self.dup_frames),
            load(&self.encoded_ms),
            Self::json_escape(&pipeline)
        )
    }

    pub fn report(&self) -> String {
        let mut out = String::new();
        out.push_str("medal — status\n");
        out.push_str(&format!(
            "  uptime           : {}s\n",
            self.uptime_secs()
        ));
        out.push_str(&format!(
            "  bufor w pamieci  : {} ({} fragmentow)\n",
            human_bytes(self.ring_bytes.load(Ordering::Relaxed)),
            self.fragments.load(Ordering::Relaxed)
        ));
        out.push_str(&format!(
            "  zapisany strumien: {} @ ~{} kbit/s\n",
            human_bytes(self.bytes.load(Ordering::Relaxed)),
            self.bitrate_kbps()
        ));
        out.push_str(&format!(
            "  okno bufora      : {:.1}s\n",
            self.buffer_span_ms.load(Ordering::Relaxed) as f64 / 1000.0
        ));
        out.push_str(&format!(
            "  klipy            : {} (ostatni {} w {} ms)\n",
            self.saves.load(Ordering::Relaxed),
            human_bytes(self.last_save_bytes.load(Ordering::Relaxed)),
            self.last_save_ms.load(Ordering::Relaxed)
        ));
        out.push_str(&format!(
            "  restarty enkodera: {}\n",
            self.restarts.load(Ordering::Relaxed)
        ));
        out.push_str(&format!("  enkoder          : {}\n", self.telemetry_line()));
        out.push_str(&format!(
            "  zakodowany czas  : {:.1}s\n",
            self.encoded_ms.load(Ordering::Relaxed) as f64 / 1000.0
        ));
        out.push_str(&format!("  pipeline         : {}\n", self.pipeline_text()));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_report_has_fields_and_escapes_pipeline() {
        let stats = Stats::new();
        stats.add_fragment(1000, 60);
        stats.restarts.fetch_add(1, Ordering::Relaxed);
        stats.enc_speed_x1000.store(4321, Ordering::Relaxed);
        if let Ok(mut pipeline) = stats.pipeline.lock() {
            pipeline.push_str("x264 \"q\"");
        }
        let json = stats.report_json();
        assert!(json.starts_with('{') && json.ends_with('}'));
        assert!(json.contains("\"fragments\":1"));
        assert!(json.contains("\"restarts\":1"));
        assert!(json.contains("\"speed\":4.321"));
        assert!(json.contains("\\\""), "cudzyslow w pipeline musi byc zescapowany");
        assert_eq!(json.matches('{').count(), json.matches('}').count());
    }
}
