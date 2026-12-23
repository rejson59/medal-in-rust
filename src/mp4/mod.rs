//! Minimal, allocation-frugal MP4 support.
//!
//! FFmpeg gives us a *fragmented* MP4 on stdout (`frag_keyframe+empty_moov+
//! default_base_moof`). We keep every fragment (moof+mdat) verbatim in a ring,
//! then — on hotkey — assemble a clean **progressive** MP4 out of the still
//! compressed samples. No re-encoding, no frame copies, no FFmpeg call.

pub mod parse;
pub mod write;

use std::sync::Arc;

pub const MOVIE_TIMESCALE: u32 = 1000;

#[derive(Clone, Debug)]
pub struct TrackInfo {
    pub id: u32,
    pub timescale: u32,
    /// `vide`, `soun`, ...
    pub handler: [u8; 4],
    /// The complete `stsd` box copied from the input movie box.
    pub stsd: Arc<Vec<u8>>,
    pub width: u16,
    pub height: u16,
    pub sample_rate: u32,
    pub channels: u16,
}

impl TrackInfo {
    pub fn is_video(&self) -> bool {
        &self.handler == b"vide"
    }

    pub fn is_audio(&self) -> bool {
        &self.handler == b"soun"
    }

    pub fn seconds(&self, ticks: u64) -> f64 {
        if self.timescale == 0 {
            0.0
        } else {
            ticks as f64 / self.timescale as f64
        }
    }

    /// FourCC of the first sample entry (`avc1`, `hvc1`, `av01`, `mp4a`, ...).
    ///
    /// `stsd` layout: size | 'stsd' | version+flags | entry_count | entry...
    pub fn sample_entry_type(&self) -> [u8; 4] {
        if self.stsd.len() >= 24 {
            let mut fourcc = [0u8; 4];
            fourcc.copy_from_slice(&self.stsd[20..24]);
            fourcc
        } else {
            *b"avc1"
        }
    }

    #[allow(dead_code)] // API dla przyszlych klientow (seek/edycja)
    pub fn ticks(&self, seconds: f64) -> u64 {
        let raw = seconds * self.timescale as f64;
        if raw <= 0.0 {
            0
        } else {
            raw as u64
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SampleView {
    pub track: u32,
    /// Absolute decode timestamp in the track timescale.
    pub dts: u64,
    pub dur: u32,
    /// Composition time offset (PTS - DTS).
    pub cts: i32,
    pub size: u32,
    /// Offset of the payload inside `Fragment::buf`.
    pub off: usize,
    pub sync: bool,
}

#[derive(Clone, Debug)]
pub struct Fragment {
    /// `moof` bytes, then the `mdat` header, then the `mdat` payload.
    /// `trun.data_offset` is relative to the start of the moof, so it maps
    /// directly onto an index into this buffer.
    pub buf: Arc<Vec<u8>>,
    pub samples: Vec<SampleView>,
    pub seq: u32,
    /// Start / end of the fragment on the video track (seconds).
    pub start: f64,
    pub end: f64,
    /// The fragment begins with an IDR frame, so a clip may start here.
    pub key: bool,
}

impl Fragment {
    pub fn bytes(&self) -> u64 {
        self.buf.len() as u64
    }

    #[allow(dead_code)] // uzywane w testach i przez przyszlą galerię
    pub fn payload(&self, sample: &SampleView) -> Option<&[u8]> {
        let end = sample.off.checked_add(sample.size as usize)?;
        self.buf.get(sample.off..end)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Trex {
    pub duration: u32,
    pub size: u32,
    pub flags: u32,
}

#[derive(Clone, Debug, Default)]
pub struct MediaInfo {
    pub tracks: Vec<TrackInfo>,
    pub trex: Vec<(u32, Trex)>,
    pub movie_timescale: u32,
}

/// Indeks pierwszego fragmentu z klatką kluczową mieszczącego się w oknie
/// `want_seconds` liczonym od najnowszego fragmentu. Wspólne dla bufora
/// (`ReplayRing::snapshot`) i składania klipu (`write::assemble`), żeby oba
/// miejsca zawsze wybierały ten sam początek.
pub fn keyframe_start(frags: &[Arc<Fragment>], want_seconds: f64) -> Option<usize> {
    let newest = frags
        .iter()
        .map(|f| f.end)
        .fold(f64::NEG_INFINITY, f64::max);
    let cutoff = newest - want_seconds.max(0.5);
    frags.iter().position(|f| f.key && f.end > cutoff)
}

impl MediaInfo {
    #[allow(dead_code)]
    pub fn track(&self, id: u32) -> Option<&TrackInfo> {
        self.tracks.iter().find(|t| t.id == id)
    }

    pub fn trex(&self, id: u32) -> Option<Trex> {
        self.trex
            .iter()
            .find(|(track_id, _)| *track_id == id)
            .map(|(_, t)| *t)
    }

    pub fn video(&self) -> Option<&TrackInfo> {
        self.tracks.iter().find(|t| t.is_video())
    }

    pub fn audio(&self) -> Option<&TrackInfo> {
        self.tracks.iter().find(|t| t.is_audio())
    }
}

// ---------------------------------------------------------------------------
// big-endian readers (all bounds checked, no panics on malformed streams)
// ---------------------------------------------------------------------------

pub fn be_u16(data: &[u8], off: usize) -> Option<u16> {
    let s = data.get(off..off + 2)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

pub fn be_u24(data: &[u8], off: usize) -> Option<u32> {
    let s = data.get(off..off + 3)?;
    Some(((s[0] as u32) << 16) | ((s[1] as u32) << 8) | s[2] as u32)
}

pub fn be_u32(data: &[u8], off: usize) -> Option<u32> {
    let s = data.get(off..off + 4)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

pub fn be_i32(data: &[u8], off: usize) -> Option<i32> {
    be_u32(data, off).map(|v| v as i32)
}

pub fn be_u64(data: &[u8], off: usize) -> Option<u64> {
    let hi = be_u32(data, off)? as u64;
    let lo = be_u32(data, off + 4)? as u64;
    Some((hi << 32) | lo)
}

/// `sample_is_non_sync_sample` lives at bit 16 of the sample flags word.
pub fn flags_are_sync(flags: u32) -> bool {
    (flags & 0x0001_0000) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readers_are_bounds_checked() {
        let data = [0u8, 0, 1, 2, 3, 4, 5, 6, 7, 8];
        assert_eq!(be_u16(&data, 2), Some(0x0102));
        assert_eq!(be_u32(&data, 2), Some(0x0102_0304));
        assert_eq!(be_u64(&data, 2), Some(0x0102_0304_0506_0708));
        assert_eq!(be_u32(&data, 8), None);
    }

    #[test]
    fn sync_flag_semantics() {
        assert!(flags_are_sync(0x0200_0000)); // depends_on = I-frame, sync
        assert!(!flags_are_sync(0x0101_0000)); // non-sync sample
    }
}
