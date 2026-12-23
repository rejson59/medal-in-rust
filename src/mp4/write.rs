//! Assembles a progressive (faststart) MP4 from captured fragments.
//!
//! Everything is written from already-compressed samples: no decode, no encode,
//! no pixel ever touches this code path.

use super::{keyframe_start, Fragment, MediaInfo, TrackInfo, MOVIE_TIMESCALE};
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::sync::Arc;

#[derive(Clone)]
pub struct ClipSample {
    /// Normalised decode timestamp (starts at 0 for the first sample).
    pub dts: u64,
    pub dur: u32,
    pub cts: i32,
    pub size: u32,
    pub sync: bool,
    pub data: Arc<Vec<u8>>,
    pub off: usize,
}

pub struct ClipTrack {
    pub info: TrackInfo,
    pub samples: Vec<ClipSample>,
    /// Delay of this track relative to the clip start, in movie timescale.
    pub start_delay_ms: u32,
}

pub struct Clip {
    pub tracks: Vec<ClipTrack>,
    pub timescale: u32,
}

impl Clip {
    pub fn duration_secs(&self) -> f64 {
        let mut max = 0.0f64;
        for t in &self.tracks {
            let ticks: u64 = t.samples.iter().map(|s| s.dur as u64).sum();
            let secs = t.info.seconds(ticks) + t.start_delay_ms as f64 / 1000.0;
            if secs > max {
                max = secs;
            }
        }
        max
    }

    pub fn payload_bytes(&self) -> u64 {
        self.tracks
            .iter()
            .flat_map(|t| t.samples.iter())
            .map(|s| s.size as u64)
            .sum()
    }

    pub fn sample_count(&self) -> usize {
        self.tracks.iter().map(|t| t.samples.len()).sum()
    }
}

/// Builds a clip of the last `want_seconds`, starting on a keyframe.
pub fn assemble(
    frags: &[Arc<Fragment>],
    info: &MediaInfo,
    want_seconds: f64,
) -> Result<Clip, String> {
    if frags.is_empty() {
        return Err(String::from("bufor jest pusty — brak materialu do zapisu"));
    }
    let video = info.video().ok_or("strumien nie ma toru wideo")?;
    let start_idx = keyframe_start(frags, want_seconds)
        .ok_or("brak klatki kluczowej w wybranym oknie")?;
    let selected = &frags[start_idx..];

    let mut origin = f64::MAX;
    for f in selected {
        for s in &f.samples {
            if s.track == video.id {
                let t = video.seconds(s.dts);
                if t < origin {
                    origin = t;
                }
            }
        }
    }
    if origin == f64::MAX {
        return Err(String::from("wybrane fragmenty nie zawieraja wideo"));
    }

    let mut tracks = Vec::new();
    for t in &info.tracks {
        let mut samples: Vec<ClipSample> = Vec::new();
        let mut first_time: Option<f64> = None;
        for f in selected {
            for s in &f.samples {
                if s.track != t.id {
                    continue;
                }
                let time = t.seconds(s.dts);
                if time + 1e-6 < origin {
                    continue;
                }
                let end = match s.off.checked_add(s.size as usize) {
                    Some(e) => e,
                    None => continue,
                };
                if end > f.buf.len() {
                    continue;
                }
                if first_time.is_none() {
                    first_time = Some(time);
                }
                samples.push(ClipSample {
                    dts: s.dts,
                    dur: s.dur,
                    cts: s.cts,
                    size: s.size,
                    sync: s.sync,
                    data: Arc::clone(&f.buf),
                    off: s.off,
                });
            }
        }
        if samples.is_empty() {
            continue;
        }
        let base = samples[0].dts;
        for s in samples.iter_mut() {
            s.dts = s.dts.saturating_sub(base);
        }
        let delay = first_time
            .map(|ft| ((ft - origin).max(0.0) * MOVIE_TIMESCALE as f64).round())
            .unwrap_or(0.0) as u32;
        tracks.push(ClipTrack {
            info: t.clone(),
            samples,
            start_delay_ms: if delay > 5 { delay } else { 0 },
        });
    }

    if tracks.is_empty() {
        return Err(String::from("nie udalo sie zlozyc zadnego toru"));
    }
    Ok(Clip {
        tracks,
        timescale: MOVIE_TIMESCALE,
    })
}

// ---------------------------------------------------------------------------
// box writer
// ---------------------------------------------------------------------------

struct Bw {
    buf: Vec<u8>,
    stack: Vec<usize>,
}

impl Bw {
    fn new() -> Bw {
        Bw {
            buf: Vec::with_capacity(4096),
            stack: Vec::new(),
        }
    }

    fn start(&mut self, typ: &[u8; 4]) {
        self.stack.push(self.buf.len());
        self.buf.extend_from_slice(&[0, 0, 0, 0]);
        self.buf.extend_from_slice(typ);
    }

    fn end(&mut self) {
        if let Some(start) = self.stack.pop() {
            let size = (self.buf.len() - start) as u32;
            self.buf[start..start + 4].copy_from_slice(&size.to_be_bytes());
        }
    }

    fn bu16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }
    fn bu32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }
    fn bi32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }
    fn bu64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }
    fn zeros(&mut self, n: usize) {
        self.buf.resize(self.buf.len() + n, 0);
    }
    fn bytes(&mut self, b: &[u8]) {
        self.buf.extend_from_slice(b);
    }
    fn cstr(&mut self, s: &str) {
        self.buf.extend_from_slice(s.as_bytes());
        self.buf.push(0);
    }
}

fn write_matrix(w: &mut Bw) {
    for v in [
        0x0001_0000u32,
        0,
        0,
        0,
        0x0001_0000,
        0,
        0,
        0,
        0x4000_0000,
    ] {
        w.bu32(v);
    }
}

/// ISO-BMFF brand that matches the video codec we stored (`avc1`/`hvc1`/`av01`).
fn codec_brand(clip: &Clip) -> &'static [u8; 4] {
    let entry = match clip.tracks.iter().find(|t| t.info.is_video()) {
        Some(track) => track.info.sample_entry_type(),
        None => return b"avc1",
    };
    if entry == *b"hvc1" || entry == *b"hev1" {
        b"hvc1"
    } else if entry == *b"av01" {
        b"av01"
    } else {
        b"avc1"
    }
}

fn build_ftyp(clip: &Clip) -> Vec<u8> {
    let mut w = Bw::new();
    let brand = codec_brand(clip);
    w.start(b"ftyp");
    w.bytes(brand);
    w.bu32(0x200);
    for entry in [b"isom", b"iso2", brand, b"mp41"] {
        w.bytes(entry);
    }
    w.end();
    w.buf
}

fn sample_sizes(track: &ClipTrack) -> Vec<u32> {
    track.samples.iter().map(|s| s.size).collect()
}

fn track_duration_ticks(track: &ClipTrack) -> u64 {
    track.samples.iter().map(|s| s.dur as u64).sum()
}

fn to_movie_ts(ticks: u64, track_ts: u32, movie_ts: u32) -> u64 {
    if track_ts == 0 {
        return 0;
    }
    ticks.saturating_mul(movie_ts as u64) / track_ts as u64
}

fn write_trak(w: &mut Bw, track: &ClipTrack, movie_ts: u32, offsets: &[u64], co64: bool) {
    let mut dur_ticks = track_duration_ticks(track);
    if dur_ticks == 0 && !track.samples.is_empty() {
        dur_ticks = track.samples.len() as u64;
    }
    let movie_dur = to_movie_ts(dur_ticks, track.info.timescale, movie_ts);

    w.start(b"trak");

    // --- tkhd -------------------------------------------------------------
    w.start(b"tkhd");
    w.bu32(0x0000_0003); // version 0, flags: enabled | in movie
    w.bu32(0);
    w.bu32(0);
    w.bu32(track.info.id.max(1));
    w.bu32(0);
    w.bu32((movie_dur + track.start_delay_ms as u64) as u32);
    w.zeros(8);
    w.bu16(0); // layer
    w.bu16(0); // alternate group
    w.bu16(if track.info.is_audio() { 0x0100 } else { 0 });
    w.bu16(0);
    write_matrix(w);
    w.bu32((track.info.width as u32) << 16);
    w.bu32((track.info.height as u32) << 16);
    w.end();

    // --- edts (keeps audio aligned when its first sample is late) ---------
    if track.start_delay_ms > 0 {
        w.start(b"edts");
        w.start(b"elst");
        w.bu32(0); // version 0, flags
        w.bu32(2); // two entries: empty gap + the real media
        w.bu32(track.start_delay_ms); // empty segment duration
        w.bi32(-1); // media_time -1 == empty edit
        w.bu32(0x0001_0000);
        w.bu32(movie_dur as u32);
        w.bu32(0);
        w.bu32(0x0001_0000);
        w.end();
        w.end();
    }

    // --- mdia -------------------------------------------------------------
    w.start(b"mdia");

    w.start(b"mdhd");
    w.bu32(0);
    w.bu32(0);
    w.bu32(0);
    w.bu32(track.info.timescale.max(1));
    w.bu32(dur_ticks as u32);
    w.bu16(0x55C4); // language "und"
    w.bu16(0);
    w.end();

    w.start(b"hdlr");
    w.bu32(0);
    w.bu32(0);
    w.bytes(&track.info.handler);
    w.zeros(12);
    w.cstr(if track.info.is_audio() {
        "SoundHandler"
    } else {
        "VideoHandler"
    });
    w.end();

    w.start(b"minf");
    if track.info.is_audio() {
        w.start(b"smhd");
        w.bu32(0);
        w.bu16(0);
        w.bu16(0);
        w.end();
    } else {
        w.start(b"vmhd");
        w.bu32(0x0000_0001);
        w.bu16(0);
        w.bu16(0);
        w.bu16(0);
        w.bu16(0);
        w.end();
    }

    w.start(b"dinf");
    w.start(b"dref");
    w.bu32(0);
    w.bu32(1);
    w.start(b"url ");
    w.bu32(0x0000_0001); // self contained
    w.end();
    w.end();
    w.end();

    // --- stbl -------------------------------------------------------------
    w.start(b"stbl");
    w.bytes(&track.info.stsd); // verbatim from the encoder's moov

    // stts
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for s in &track.samples {
        let mut merged = false;
        if let Some(last) = runs.last_mut() {
            if last.1 == s.dur {
                last.0 += 1;
                merged = true;
            }
        }
        if !merged {
            runs.push((1, s.dur));
        }
    }
    w.start(b"stts");
    w.bu32(0);
    w.bu32(runs.len() as u32);
    for (count, delta) in &runs {
        w.bu32(*count);
        w.bu32(*delta);
    }
    w.end();

    // ctts (only when composition offsets are present)
    if track.samples.iter().any(|s| s.cts != 0) {
        let mut cruns: Vec<(u32, i32)> = Vec::new();
        for s in &track.samples {
            let mut merged = false;
            if let Some(last) = cruns.last_mut() {
                if last.1 == s.cts {
                    last.0 += 1;
                    merged = true;
                }
            }
            if !merged {
                cruns.push((1, s.cts));
            }
        }
        w.start(b"ctts");
        w.bu32(0x0100_0000); // version 1 (signed offsets), flags 0
        w.bu32(cruns.len() as u32);
        for (count, offset) in &cruns {
            w.bu32(*count);
            w.bi32(*offset);
        }
        w.end();
    }

    // stss (only when some samples are not sync samples)
    let sync_count = track.samples.iter().filter(|s| s.sync).count();
    if sync_count > 0 && sync_count < track.samples.len() {
        w.start(b"stss");
        w.bu32(0);
        w.bu32(sync_count as u32);
        for (i, s) in track.samples.iter().enumerate() {
            if s.sync {
                w.bu32((i + 1) as u32);
            }
        }
        w.end();
    }

    // stsz
    let sizes = sample_sizes(track);
    let uniform = sizes.first().copied().unwrap_or(0);
    let all_uniform = !sizes.is_empty() && sizes.iter().all(|s| *s == uniform);
    w.start(b"stsz");
    w.bu32(0);
    if all_uniform {
        w.bu32(uniform);
        w.bu32(sizes.len() as u32);
    } else {
        w.bu32(0);
        w.bu32(sizes.len() as u32);
        for size in &sizes {
            w.bu32(*size);
        }
    }
    w.end();

    // stsc: one chunk per sample
    w.start(b"stsc");
    w.bu32(0);
    w.bu32(1);
    w.bu32(1);
    w.bu32(1);
    w.bu32(1);
    w.end();

    // stco / co64
    if co64 {
        w.start(b"co64");
        w.bu32(0);
        w.bu32(offsets.len() as u32);
        for off in offsets {
            w.bu64(*off);
        }
        w.end();
    } else {
        w.start(b"stco");
        w.bu32(0);
        w.bu32(offsets.len() as u32);
        for off in offsets {
            w.bu32(*off as u32);
        }
        w.end();
    }

    w.end(); // stbl
    w.end(); // minf
    w.end(); // mdia
    w.end(); // trak
}

fn layout_offsets(clip: &Clip, base: u64) -> Vec<Vec<u64>> {
    let mut out = Vec::with_capacity(clip.tracks.len());
    let mut cursor = base;
    for track in &clip.tracks {
        let mut offsets = Vec::with_capacity(track.samples.len());
        for s in &track.samples {
            offsets.push(cursor);
            cursor = cursor.saturating_add(s.size as u64);
        }
        out.push(offsets);
    }
    out
}

fn build_moov(clip: &Clip, chunk_base: u64, co64: bool) -> Vec<u8> {
    let offsets = layout_offsets(clip, chunk_base);
    let next_track_id = clip.tracks.iter().map(|t| t.info.id).max().unwrap_or(1) + 1;
    let movie_dur = clip
        .tracks
        .iter()
        .map(|t| to_movie_ts(track_duration_ticks(t), t.info.timescale, clip.timescale) + t.start_delay_ms as u64)
        .max()
        .unwrap_or(0);

    let mut w = Bw::new();
    w.start(b"moov");

    w.start(b"mvhd");
    w.bu32(0);
    w.bu32(0);
    w.bu32(0);
    w.bu32(clip.timescale);
    w.bu32(movie_dur as u32);
    w.bu32(0x0001_0000); // rate 1.0
    w.bu16(0x0100); // volume 1.0
    w.zeros(10);
    write_matrix(&mut w);
    w.zeros(24);
    w.bu32(next_track_id);
    w.end();

    for (i, track) in clip.tracks.iter().enumerate() {
        write_trak(&mut w, track, clip.timescale, &offsets[i], co64);
    }

    w.end();
    w.buf
}

/// Writes the clip. Returns the number of bytes written.
pub fn write_clip(clip: &Clip, path: &Path) -> io::Result<u64> {
    let ftyp = build_ftyp(clip);
    let payload = clip.payload_bytes();

    // Chunk offsets are 32 bit unless the file could grow past ~4 GiB.
    // (1 MiB of slack covers a moov with hundreds of thousands of samples.)
    let mdat_size = payload + 8;
    let co64 = ftyp.len() as u64 + (1 << 20) + payload > u32::MAX as u64;
    if mdat_size > u32::MAX as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "klip wiekszy niz 4 GiB — skroc okno bufora",
        ));
    }

    let moov0 = build_moov(clip, 0, co64);
    let base1 = ftyp.len() as u64 + moov0.len() as u64 + 8;
    let moov = build_moov(clip, base1, co64);
    let moov = if moov.len() == moov0.len() {
        moov
    } else {
        let base2 = ftyp.len() as u64 + moov.len() as u64 + 8;
        build_moov(clip, base2, co64)
    };

    let file = File::create(path)?;
    let mut out = BufWriter::with_capacity(1 << 20, file);
    out.write_all(&ftyp)?;
    out.write_all(&moov)?;

    out.write_all(&(mdat_size as u32).to_be_bytes())?;
    out.write_all(b"mdat")?;
    for track in &clip.tracks {
        for sample in &track.samples {
            let end = sample.off + sample.size as usize;
            if end > sample.data.len() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "probka poza buforem przy zapisie",
                ));
            }
            out.write_all(&sample.data[sample.off..end])?;
        }
    }
    out.flush()?;
    Ok(ftyp.len() as u64 + moov.len() as u64 + mdat_size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mp4::{Fragment, TrackInfo};

    fn track() -> TrackInfo {
        TrackInfo {
            id: 1,
            timescale: 60,
            handler: *b"vide",
            stsd: Arc::new(vec![0, 0, 0, 16, b's', b't', b's', b'd', 0, 0, 0, 0, 0, 0, 0, 0]),
            width: 1920,
            height: 1080,
            sample_rate: 0,
            channels: 0,
        }
    }

    fn frag(seq: u32, start: f64, key: bool) -> Arc<Fragment> {
        let payload = vec![0xABu8; 32];
        let mut buf = vec![0u8; 64]; // fake moof prefix, offsets point past it
        buf.extend_from_slice(&payload);
        let samples = vec![crate::mp4::SampleView {
            track: 1,
            dts: (start * 60.0) as u64,
            dur: 2,
            cts: 0,
            size: 32,
            off: 64,
            sync: key,
        }];
        Arc::new(Fragment {
            buf: Arc::new(buf),
            samples,
            seq,
            start,
            end: start + 2.0 / 60.0,
            key,
        })
    }

    #[test]
    fn assemble_skips_to_keyframe() {
        let mut info = MediaInfo {
            movie_timescale: 1000,
            ..Default::default()
        };
        info.tracks.push(track());
        let frags = vec![frag(1, 0.0, false), frag(2, 0.033, true), frag(3, 0.066, false)];
        let clip = assemble(&frags, &info, 10.0).unwrap();
        assert_eq!(clip.tracks.len(), 1);
        assert_eq!(clip.tracks[0].samples.len(), 2);
        assert_eq!(clip.tracks[0].samples[0].dts, 0);
        assert!(clip.duration_secs() > 0.0);
    }

    #[test]
    fn assemble_keeps_video_and_delayed_audio_aligned() {
        let mut info = MediaInfo {
            movie_timescale: 1000,
            ..Default::default()
        };
        let mut audio = track();
        audio.id = 2;
        audio.handler = *b"soun";
        audio.timescale = 48000;
        audio.sample_rate = 48000;
        audio.channels = 2;
        info.tracks.push(track());
        info.tracks.push(audio);

        let video_buf = Arc::new(vec![0xABu8; 128]);
        let audio_buf = Arc::new(vec![0xCDu8; 128]);
        let frags = vec![Arc::new(Fragment {
            buf: video_buf,
            samples: vec![crate::mp4::SampleView {
                track: 1,
                dts: 600, // 10 s @ 60 Hz
                dur: 60,
                cts: 0,
                size: 64,
                off: 0,
                sync: true,
            }],
            seq: 1,
            start: 10.0,
            end: 11.0,
            key: true,
        })];
        let mut with_audio = frags[0].as_ref().clone();
        with_audio.buf = audio_buf;
        with_audio.samples = vec![crate::mp4::SampleView {
            track: 2,
            dts: 480_960, // 10.02 s @ 48 kHz — 20 ms po początku wideo
            dur: 1024,
            cts: 0,
            size: 64,
            off: 0,
            sync: true,
        }];
        let frags = vec![frags[0].clone(), Arc::new(with_audio)];

        let clip = assemble(&frags, &info, 10.0).unwrap();
        assert_eq!(clip.tracks.len(), 2);
        assert_eq!(clip.tracks[0].samples[0].dts, 0);
        assert_eq!(clip.tracks[1].samples[0].dts, 0);
        assert!(clip.tracks[1].start_delay_ms >= 15);

        let path = std::env::temp_dir().join(format!("medal-av-{}.mp4", std::process::id()));
        let bytes = write_clip(&clip, &path).unwrap();
        let data = std::fs::read(&path).unwrap();
        assert_eq!(bytes, data.len() as u64);
        assert_eq!(&data[4..8], b"ftyp");
        let moov = data.windows(4).position(|w| w == b"moov").expect("moov");
        let mdat = data.windows(4).position(|w| w == b"mdat").expect("mdat");
        assert!(moov < mdat, "faststart: moov przed mdat");
        assert!(data.windows(4).any(|w| w == b"elst"), "edit list dla audio");
        let _ = std::fs::remove_file(&path);
    }
}
