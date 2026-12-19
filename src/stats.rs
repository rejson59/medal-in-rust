//! Live counters shared between the capture thread, the IPC server and the CLI.
//! Everything is lock free (atomics) so the encoder thread never waits on the UI.

use crate::fsutil::{human_bytes, unix_now};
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
            pipeline: Mutex::new(String::new()),
        }
    }

    pub fn add_fragment(&self, bytes: u64, samples: u64) {
        self.fragments.fetch_add(1, Ordering::Relaxed);
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
        self.samples.fetch_add(samples, Ordering::Relaxed);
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
        out.push_str(&format!("  pipeline         : {}\n", self.pipeline_text()));
        out
    }
}
