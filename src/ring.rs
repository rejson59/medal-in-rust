//! The replay buffer.
//!
//! It stores **compressed** fragments (a few hundred KiB each) as `Arc`'d
//! buffers, so a 30 s buffer of 1080p60 costs ~50-90 MB of RAM instead of the
//! ~24 GB a raw-frame ring would need, and taking a snapshot is O(fragments)
//! pointer clones — never a byte copy.

use crate::mp4::Fragment;
use std::collections::VecDeque;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default)]
pub struct RingInfo {
    #[allow(dead_code)]
    pub fragments: usize,
    pub bytes: u64,
    pub span_secs: f64,
    pub start: f64,
    pub end: f64,
}

pub struct ReplayRing {
    frags: VecDeque<Arc<Fragment>>,
    bytes: u64,
    window: f64,
    max_bytes: u64,
}

impl ReplayRing {
    pub fn new(window_secs: f64, max_bytes: u64) -> ReplayRing {
        ReplayRing {
            frags: VecDeque::new(),
            bytes: 0,
            window: window_secs.max(1.0),
            max_bytes: max_bytes.max(1024),
        }
    }

    pub fn clear(&mut self) {
        self.frags.clear();
        self.bytes = 0;
    }

    pub fn push(&mut self, frag: Arc<Fragment>) {
        self.bytes = self.bytes.saturating_add(frag.bytes());
        self.frags.push_back(frag);
        self.trim();
    }

    fn trim(&mut self) {
        loop {
            if self.frags.len() < 2 {
                break;
            }
            let span = match (self.frags.front(), self.frags.back()) {
                (Some(first), Some(last)) => last.end - first.start,
                _ => break,
            };
            let too_old = span > self.window;
            let too_big = self.bytes > self.max_bytes;
            if too_old || too_big {
                if let Some(front) = self.frags.pop_front() {
                    self.bytes = self.bytes.saturating_sub(front.bytes());
                }
            } else {
                break;
            }
        }
    }

    /// Fragments covering (at most) the last `seconds`, guaranteed to begin on
    /// a keyframe so the clip is decodable from its very first frame.
    pub fn snapshot(&self, seconds: f64) -> Vec<Arc<Fragment>> {
        let newest = match self.frags.back() {
            Some(f) => f.end,
            None => return Vec::new(),
        };
        let span = seconds.max(0.5).min(self.window);
        let cutoff = newest - span;
        let mut out: Vec<Arc<Fragment>> = self
            .frags
            .iter()
            .filter(|f| f.end > cutoff)
            .cloned()
            .collect();
        if let Some(pos) = out.iter().position(|f| f.key) {
            let _ = out.drain(..pos);
        } else {
            out.clear();
        }
        out
    }

    pub fn info(&self) -> RingInfo {
        let mut info = RingInfo {
            fragments: self.frags.len(),
            bytes: self.bytes,
            ..Default::default()
        };
        if let (Some(first), Some(last)) = (self.frags.front(), self.frags.back()) {
            info.start = first.start;
            info.end = last.end;
            info.span_secs = (last.end - first.start).max(0.0);
        }
        info
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mp4::{Fragment, SampleView};

    fn fragment(start: f64, seconds: f64, key: bool) -> Arc<Fragment> {
        let mut samples = Vec::new();
        let frames = (seconds * 60.0) as usize;
        for i in 0..frames {
            samples.push(SampleView {
                track: 1,
                dts: ((start * 60.0) as u64) + i as u64,
                dur: 1,
                cts: 0,
                size: 1,
                off: 0,
                sync: i == 0 && key,
            });
        }
        Arc::new(Fragment {
            buf: Arc::new(vec![0u8; 1000]),
            samples,
            seq: 0,
            start,
            end: start + seconds,
            key,
        })
    }

    #[test]
    fn keeps_requested_window() {
        let mut ring = ReplayRing::new(10.0, 1 << 30);
        for i in 0..20 {
            ring.push(fragment(i as f64, 1.0, true));
        }
        let info = ring.info();
        assert!(info.span_secs <= 10.0 + 1.0);
        let snap = ring.snapshot(5.0);
        assert!(!snap.is_empty());
        assert!(snap[0].key);
    }

    #[test]
    fn respects_byte_budget() {
        let mut ring = ReplayRing::new(3600.0, 5000);
        for i in 0..20 {
            ring.push(fragment(i as f64, 1.0, true));
        }
        assert!(ring.info().bytes <= 5000);
    }

    #[test]
    fn snapshot_prefers_keyframe_start() {
        let mut ring = ReplayRing::new(60.0, 1 << 30);
        ring.push(fragment(0.0, 2.0, false));
        ring.push(fragment(2.0, 2.0, true));
        ring.push(fragment(4.0, 2.0, false));
        let snap = ring.snapshot(10.0);
        assert_eq!(snap.len(), 2);
        assert!(snap[0].key);
    }
}
