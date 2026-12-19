//! Streaming parser for the fragmented MP4 that FFmpeg writes to our stdin pipe.

use super::{
    be_i32, be_u16, be_u24, be_u32, be_u64, flags_are_sync, Fragment, MediaInfo, SampleView,
    TrackInfo, Trex,
};
use std::io::{self, Read};
use std::sync::Arc;

/// Hard cap for a single box we are willing to buffer (sanity guard).
const MAX_BOX_BYTES: u64 = 512 * 1024 * 1024;

// ---------------------------------------------------------------------------
// In-memory box splitting (used for moov / moof / traf, all small)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub struct Bx<'a> {
    pub typ: [u8; 4],
    /// Payload, header excluded.
    pub body: &'a [u8],
    /// Whole box, header included.
    pub raw: &'a [u8],
}

pub fn split_boxes(data: &[u8]) -> Vec<Bx<'_>> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + 8 <= data.len() {
        let size32 = match be_u32(data, off) {
            Some(v) => v,
            None => break,
        };
        let mut typ = [0u8; 4];
        typ.copy_from_slice(&data[off + 4..off + 8]);
        let mut header = 8u64;
        let size = if size32 == 1 {
            match be_u64(data, off + 8) {
                Some(v) => {
                    header = 16;
                    v
                }
                None => break,
            }
        } else if size32 == 0 {
            (data.len() - off) as u64
        } else {
            size32 as u64
        };
        if size < header || (off as u64).saturating_add(size) > data.len() as u64 {
            break;
        }
        let end = off + size as usize;
        out.push(Bx {
            typ,
            body: &data[off + header as usize..end],
            raw: &data[off..end],
        });
        off = end;
    }
    out
}

// ---------------------------------------------------------------------------
// Streaming box reader
// ---------------------------------------------------------------------------

pub struct BoxHead {
    pub typ: [u8; 4],
    /// Total box size, header included.
    pub size: u64,
    pub header_len: u64,
    /// Number of stream bytes consumed before this box started.
    #[allow(dead_code)]
    pub pos: u64,
    pub raw_header: Vec<u8>,
}

pub struct BoxStream<R: Read> {
    inner: R,
    pub pos: u64,
}

fn read_full_or_eof<R: Read>(r: &mut R, buf: &mut [u8]) -> io::Result<bool> {
    let mut filled = 0usize;
    while filled < buf.len() {
        match r.read(&mut buf[filled..]) {
            Ok(0) => {
                if filled == 0 {
                    return Ok(false);
                }
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "strumien urwany w srodku naglowka",
                ));
            }
            Ok(n) => filled += n,
            Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

impl<R: Read> BoxStream<R> {
    pub fn new(inner: R) -> BoxStream<R> {
        BoxStream { inner, pos: 0 }
    }

    pub fn next_box(&mut self) -> io::Result<Option<BoxHead>> {
        let mut head = [0u8; 8];
        if !read_full_or_eof(&mut self.inner, &mut head)? {
            return Ok(None);
        }
        let size32 = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        let mut typ = [0u8; 4];
        typ.copy_from_slice(&head[4..8]);
        let mut raw_header = head.to_vec();
        let (size, header_len) = if size32 == 1 {
            let mut ext = [0u8; 8];
            self.inner.read_exact(&mut ext)?;
            raw_header.extend_from_slice(&ext);
            (u64::from_be_bytes(ext), 16u64)
        } else if size32 == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "box o rozmiarze 0 (do konca pliku) nie wystepuje w strumieniu",
            ));
        } else {
            (size32 as u64, 8u64)
        };
        if size < header_len {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "box mniejszy niz jego naglowek",
            ));
        }
        if size > MAX_BOX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("box {} ma {} bajtow — za duzo", fourcc(&typ), size),
            ));
        }
        let pos = self.pos;
        self.pos += header_len;
        Ok(Some(BoxHead {
            typ,
            size,
            header_len,
            pos,
            raw_header,
        }))
    }

    pub fn body_len(&self, head: &BoxHead) -> u64 {
        head.size.saturating_sub(head.header_len)
    }

    pub fn read_body(&mut self, head: &BoxHead) -> io::Result<Vec<u8>> {
        let len = self.body_len(head);
        let mut buf = vec![0u8; len as usize];
        self.inner.read_exact(&mut buf)?;
        self.pos += len;
        Ok(buf)
    }

    /// Whole box (header + payload), as needed to keep fragments verbatim.
    pub fn read_box_raw(&mut self, head: &BoxHead) -> io::Result<Vec<u8>> {
        let body = self.read_body(head)?;
        let mut out = Vec::with_capacity(head.header_len as usize + body.len());
        out.extend_from_slice(&head.raw_header);
        out.extend_from_slice(&body);
        Ok(out)
    }

    pub fn skip_body(&mut self, head: &BoxHead) -> io::Result<()> {
        let len = self.body_len(head);
        let copied = io::copy(&mut self.inner.by_ref().take(len), &mut io::sink())?;
        if copied != len {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "strumien urwany w srodku boxa",
            ));
        }
        self.pos += len;
        Ok(())
    }

    /// Reads at most `len` bytes into `out`, extending it (mdat payload).
    pub fn read_body_into(&mut self, head: &BoxHead, out: &mut Vec<u8>) -> io::Result<()> {
        let len = self.body_len(head);
        if len > MAX_BOX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "mdat wiekszy niz limit",
            ));
        }
        let start = out.len();
        out.resize(start + len as usize, 0);
        self.inner.read_exact(&mut out[start..])?;
        self.pos += len;
        Ok(())
    }
}

pub fn fourcc(t: &[u8; 4]) -> String {
    t.iter()
        .map(|b| {
            if b.is_ascii_graphic() {
                *b as char
            } else {
                '.'
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// moov
// ---------------------------------------------------------------------------

pub fn parse_moov(body: &[u8]) -> Result<MediaInfo, String> {
    let mut info = MediaInfo {
        movie_timescale: 1000,
        ..Default::default()
    };
    for bx in split_boxes(body) {
        match &bx.typ {
            b"mvhd" => {
                let version = bx.body.first().copied().unwrap_or(0);
                let ts = if version == 1 {
                    be_u32(bx.body, 20)
                } else {
                    be_u32(bx.body, 12)
                };
                if let Some(ts) = ts {
                    if ts > 0 {
                        info.movie_timescale = ts;
                    }
                }
            }
            b"trak" => {
                if let Some(track) = parse_trak(bx.body) {
                    info.tracks.push(track);
                }
            }
            b"mvex" => parse_mvex(bx.body, &mut info),
            _ => {}
        }
    }
    if info.tracks.is_empty() {
        return Err(String::from("moov nie zawiera zadnego toru"));
    }
    Ok(info)
}

fn parse_trak(body: &[u8]) -> Option<TrackInfo> {
    let mut id = 0u32;
    let mut timescale = 0u32;
    let mut handler = [0u8; 4];
    let mut stsd: Option<Arc<Vec<u8>>> = None;
    let mut width = 0u16;
    let mut height = 0u16;
    let mut sample_rate = 0u32;
    let mut channels = 0u16;

    for bx in split_boxes(body) {
        match &bx.typ {
            b"tkhd" => {
                let version = bx.body.first().copied().unwrap_or(0);
                id = if version == 1 {
                    be_u32(bx.body, 20).unwrap_or(0)
                } else {
                    be_u32(bx.body, 12).unwrap_or(0)
                };
                let n = bx.body.len();
                if n >= 8 {
                    width = (be_u32(bx.body, n - 8).unwrap_or(0) >> 16) as u16;
                    height = (be_u32(bx.body, n - 4).unwrap_or(0) >> 16) as u16;
                }
            }
            b"mdia" => {
                for mdia in split_boxes(bx.body) {
                    match &mdia.typ {
                        b"mdhd" => {
                            let version = mdia.body.first().copied().unwrap_or(0);
                            timescale = if version == 1 {
                                be_u32(mdia.body, 20).unwrap_or(0)
                            } else {
                                be_u32(mdia.body, 12).unwrap_or(0)
                            };
                        }
                        b"hdlr" => {
                            if mdia.body.len() >= 12 {
                                handler.copy_from_slice(&mdia.body[8..12]);
                            }
                        }
                        b"minf" => {
                            for minf in split_boxes(mdia.body) {
                                if &minf.typ != b"stbl" {
                                    continue;
                                }
                                for stbl in split_boxes(minf.body) {
                                    if &stbl.typ == b"stsd" {
                                        stsd = Some(Arc::new(stbl.raw.to_vec()));
                                        let (sr, ch) = parse_stsd_audio(Some(stbl.body));
                                        sample_rate = sr;
                                        channels = ch;
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    let stsd = stsd?;
    if id == 0 || timescale == 0 {
        return None;
    }
    Some(TrackInfo {
        id,
        timescale,
        handler,
        stsd,
        width,
        height,
        sample_rate,
        channels,
    })
}

/// Channel count + sample rate straight out of an AAC sample entry.
fn parse_stsd_audio(body: Option<&[u8]>) -> (u32, u16) {
    let body = match body {
        Some(b) => b,
        None => return (0, 0),
    };
    // version/flags(4) + entry_count(4) then the sample entry.
    let entry = match body.get(8..) {
        Some(e) => e,
        None => return (0, 0),
    };
    if entry.len() < 8 {
        return (0, 0);
    }
    let typ = &entry[4..8];
    if typ != b"mp4a" && typ != b"ac-3" && typ != b"Opus" {
        return (0, 0);
    }
    // AudioSampleEntry: 8 (header) + 6 reserved + 2 dref + 8 reserved
    //                    + 2 channels + 2 sample size + 2 predef + 2 reserved
    //                    + 4 sample rate (16.16)
    let channels = be_u16(entry, 24).unwrap_or(0);
    let rate = be_u32(entry, 32).map(|v| v >> 16).unwrap_or(0);
    (rate, channels)
}

fn parse_mvex(body: &[u8], info: &mut MediaInfo) {
    for bx in split_boxes(body) {
        if &bx.typ != b"trex" {
            continue;
        }
        let track_id = match be_u32(bx.body, 4) {
            Some(v) => v,
            None => continue,
        };
        info.trex.push((
            track_id,
            Trex {
                duration: be_u32(bx.body, 12).unwrap_or(0),
                size: be_u32(bx.body, 16).unwrap_or(0),
                flags: be_u32(bx.body, 20).unwrap_or(0),
            },
        ));
    }
}

// ---------------------------------------------------------------------------
// moof / traf / trun
// ---------------------------------------------------------------------------

pub struct FragmentParser {
    /// Running decode time per track, used when `tfdt` is absent.
    cursors: Vec<(u32, u64)>,
}

impl FragmentParser {
    pub fn new() -> FragmentParser {
        FragmentParser { cursors: Vec::new() }
    }

    pub fn rewind(&mut self) {
        self.cursors.clear();
    }

    fn cursor(&self, track: u32) -> u64 {
        self.cursors
            .iter()
            .find(|(id, _)| *id == track)
            .map(|(_, v)| *v)
            .unwrap_or(0)
    }

    fn set_cursor(&mut self, track: u32, value: u64) {
        if let Some(entry) = self.cursors.iter_mut().find(|(id, _)| *id == track) {
            entry.1 = value;
        } else {
            self.cursors.push((track, value));
        }
    }

    /// `buf` = moof bytes ++ mdat header ++ mdat payload.
    pub fn parse(
        &mut self,
        buf: Arc<Vec<u8>>,
        moof_len: usize,
        info: &MediaInfo,
    ) -> Result<Fragment, String> {
        if moof_len > buf.len() {
            return Err(String::from("moof dluzszy niz bufor"));
        }
        let moof: &[u8] = &buf[..moof_len];
        let mut samples: Vec<SampleView> = Vec::new();
        let mut seq = 0u32;

        // `buf` starts with the `moof` box itself: descend into its children.
        let outer = split_boxes(moof);
        let children: &[u8] = match outer.first() {
            Some(bx) if &bx.typ == b"moof" => bx.body,
            _ => moof,
        };

        for bx in split_boxes(children) {
            match &bx.typ {
                b"mfhd" => {
                    seq = be_u32(bx.body, 4).ok_or("mfhd: uszkodzony")?;
                }
                b"traf" => self.parse_traf(bx.body, info, &mut samples)?,
                _ => {}
            }
        }

        if samples.is_empty() {
            return Err(String::from("moof bez probek"));
        }
        for s in &samples {
            let end = s
                .off
                .checked_add(s.size as usize)
                .ok_or("przepelnienie offsetu probki")?;
            if end > buf.len() {
                return Err(format!(
                    "probka poza buforem (off={} size={} len={})",
                    s.off,
                    s.size,
                    buf.len()
                ));
            }
        }

        let video = info
            .video()
            .ok_or("strumien nie ma toru wideo")?;
        let mut start = f64::MAX;
        let mut end = 0.0f64;
        let mut key = false;
        let mut first_video_sample = true;
        for s in &samples {
            if s.track != video.id {
                continue;
            }
            let t0 = video.seconds(s.dts);
            let t1 = video.seconds(s.dts + s.dur as u64);
            if first_video_sample {
                key = s.sync;
                first_video_sample = false;
            }
            if t0 < start {
                start = t0;
            }
            if t1 > end {
                end = t1;
            }
        }
        if start == f64::MAX {
            return Err(String::from("fragment bez wideo"));
        }

        Ok(Fragment {
            buf,
            samples,
            seq,
            start,
            end,
            key,
        })
    }

    fn parse_traf(
        &mut self,
        body: &[u8],
        info: &MediaInfo,
        out: &mut Vec<SampleView>,
    ) -> Result<(), String> {
        let boxes = split_boxes(body);
        let mut track_id = 0u32;
        let mut def_dur = 0u32;
        let mut def_size = 0u32;
        let mut def_flags = 0u32;
        let mut base_dts: Option<u64> = None;

        for bx in &boxes {
            if &bx.typ != b"tfhd" {
                continue;
            }
            let flags = be_u24(bx.body, 1).ok_or("tfhd: uszkodzony")?;
            track_id = be_u32(bx.body, 4).ok_or("tfhd: brak track_id")?;
            let mut pos = 8usize;
            if flags & 0x000001 != 0 {
                return Err(String::from(
                    "tfhd: absolutny base_data_offset nieobslugiwany (uzyj default_base_moof)",
                ));
            }
            if flags & 0x000002 != 0 {
                pos += 4;
            }
            if flags & 0x000008 != 0 {
                def_dur = be_u32(bx.body, pos).ok_or("tfhd: default_duration")?;
                pos += 4;
            }
            if flags & 0x000010 != 0 {
                def_size = be_u32(bx.body, pos).ok_or("tfhd: default_size")?;
                pos += 4;
            }
            if flags & 0x000020 != 0 {
                def_flags = be_u32(bx.body, pos).ok_or("tfhd: default_flags")?;
            }
        }
        if track_id == 0 {
            return Err(String::from("traf bez tfhd"));
        }
        for bx in &boxes {
            if &bx.typ != b"tfdt" {
                continue;
            }
            let version = bx.body.first().copied().unwrap_or(0);
            base_dts = if version == 1 {
                Some(be_u64(bx.body, 4).ok_or("tfdt: uszkodzony")?)
            } else {
                Some(be_u32(bx.body, 4).ok_or("tfdt: uszkodzony")? as u64)
            };
        }

        if let Some(trex) = info.trex(track_id) {
            if def_dur == 0 {
                def_dur = trex.duration;
            }
            if def_size == 0 {
                def_size = trex.size;
            }
            if def_flags == 0 {
                def_flags = trex.flags;
            }
        }

        let mut dts = base_dts.unwrap_or_else(|| self.cursor(track_id));
        let mut cursor: i64 = -1;

        for bx in &boxes {
            if &bx.typ != b"trun" {
                continue;
            }
            let flags = be_u24(bx.body, 1).ok_or("trun: uszkodzony")?;
            let count = be_u32(bx.body, 4).ok_or("trun: brak sample_count")?;
            let mut pos = 8usize;
            let mut first_flags: Option<u32> = None;
            if flags & 0x000001 != 0 {
                cursor = be_i32(bx.body, pos).ok_or("trun: data_offset")? as i64;
                pos += 4;
            }
            if flags & 0x000004 != 0 {
                first_flags = Some(be_u32(bx.body, pos).ok_or("trun: first_sample_flags")?);
                pos += 4;
            }
            for i in 0..count {
                let mut dur = def_dur;
                let mut size = def_size;
                let mut sample_flags = if i == 0 {
                    first_flags.unwrap_or(def_flags)
                } else {
                    def_flags
                };
                let mut cts = 0i32;
                if flags & 0x000100 != 0 {
                    dur = be_u32(bx.body, pos).ok_or("trun: duration")?;
                    pos += 4;
                }
                if flags & 0x000200 != 0 {
                    size = be_u32(bx.body, pos).ok_or("trun: size")?;
                    pos += 4;
                }
                if flags & 0x000400 != 0 {
                    sample_flags = be_u32(bx.body, pos).ok_or("trun: sample_flags")?;
                    pos += 4;
                }
                if flags & 0x000800 != 0 {
                    cts = be_i32(bx.body, pos).ok_or("trun: composition_offset")?;
                    pos += 4;
                }
                if cursor < 0 {
                    return Err(String::from("trun bez data_offset"));
                }
                out.push(SampleView {
                    track: track_id,
                    dts,
                    dur,
                    cts,
                    size,
                    off: cursor as usize,
                    sync: flags_are_sync(sample_flags),
                });
                cursor += size as i64;
                dts += dur as u64;
            }
        }

        self.set_cursor(track_id, dts);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    fn box_of(typ: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&((8 + body.len()) as u32).to_be_bytes());
        v.extend_from_slice(typ);
        v.extend_from_slice(body);
        v
    }

    #[test]
    fn splits_boxes() {
        let mut data = Vec::new();
        data.extend_from_slice(&box_of(b"ftyp", &[0u8; 12]));
        data.extend_from_slice(&box_of(b"moov", &[1u8; 4]));
        let boxes = split_boxes(&data);
        assert_eq!(boxes.len(), 2);
        assert_eq!(&boxes[0].typ, b"ftyp");
        assert_eq!(boxes[0].body.len(), 12);
        assert_eq!(&boxes[1].typ, b"moov");
    }

    fn be(n: u32) -> Vec<u8> {
        n.to_be_bytes().to_vec()
    }

    fn video_info() -> MediaInfo {
        let mut info = MediaInfo {
            movie_timescale: 1000,
            ..Default::default()
        };
        info.tracks.push(TrackInfo {
            id: 1,
            timescale: 60,
            handler: *b"vide",
            stsd: Arc::new(vec![0, 0, 0, 16, b's', b't', b's', b'd', 0, 0, 0, 0, 0, 0, 0, 0]),
            width: 64,
            height: 64,
            sample_rate: 0,
            channels: 0,
        });
        info
    }

    /// Regression: `parse` must descend into the `moof` box, not treat it as
    /// the only child. Uses a hand-built moof/traf/tfhd/tfdt/trun + mdat.
    #[test]
    fn parses_moof_with_nested_traf() {
        let mfhd = box_of(b"mfhd", &[0u8, 0, 0, 0, 0, 0, 0, 1]);

        // version/flags = 0x000018: default duration + default size present
        let mut tfhd_body = vec![0u8, 0, 0, 0x18];
        tfhd_body.extend_from_slice(&be(1)); // track_id
        tfhd_body.extend_from_slice(&be(1)); // default_sample_duration
        tfhd_body.extend_from_slice(&be(4)); // default_sample_size
        let tfhd = box_of(b"tfhd", &tfhd_body);

        let mut tfdt_body = vec![0u8, 0, 0, 0];
        tfdt_body.extend_from_slice(&be(0)); // baseMediaDecodeTime
        let tfdt = box_of(b"tfdt", &tfdt_body);

        // The payload starts right after `moof` + the 8-byte `mdat` header.
        let traf_len = 8 + tfhd.len() + tfdt.len() + 20;
        let moof_len = 8 + mfhd.len() + traf_len;
        let payload_off = moof_len + 8;

        // version/flags = 0x000001: data_offset present
        let mut trun_body = vec![0u8, 0, 0, 1];
        trun_body.extend_from_slice(&be(2)); // sample_count
        trun_body.extend_from_slice(&be(payload_off as u32));
        let trun = box_of(b"trun", &trun_body);

        let mut traf_body = Vec::new();
        traf_body.extend_from_slice(&tfhd);
        traf_body.extend_from_slice(&tfdt);
        traf_body.extend_from_slice(&trun);
        let traf = box_of(b"traf", &traf_body);

        let mut moof_body = Vec::new();
        moof_body.extend_from_slice(&mfhd);
        moof_body.extend_from_slice(&traf);
        let moof = box_of(b"moof", &moof_body);
        assert_eq!(moof.len(), moof_len, "fixture math");
        assert_eq!(moof_len, 92, "fixture math");

        let mut buf = moof;
        buf.extend_from_slice(&be(16)); // mdat size (header + 8 bytes)
        buf.extend_from_slice(b"mdat");
        buf.extend_from_slice(&[1u8, 2, 3, 4, 5, 6, 7, 8]);

        let info = video_info();
        let mut parser = FragmentParser::new();
        let fragment = parser
            .parse(Arc::new(buf), moof_len, &info)
            .expect("fragment powinien sie sparsowac");

        assert_eq!(fragment.seq, 1);
        assert_eq!(fragment.samples.len(), 2);
        assert!(fragment.key, "pierwsza probka jest sync");
        assert_eq!(fragment.samples[0].off, payload_off);
        assert_eq!(fragment.samples[1].off, payload_off + 4);
        assert_eq!(fragment.samples[1].dts, 1);
        assert_eq!(
            fragment.payload(&fragment.samples[0]),
            Some(&[1u8, 2, 3, 4][..])
        );
        assert!((fragment.end - 2.0 / 60.0).abs() < 1e-9);
    }

    #[test]
    fn reads_stream() {
        let mut data = Vec::new();
        data.extend_from_slice(&box_of(b"ftyp", &[7u8; 8]));
        data.extend_from_slice(&box_of(b"moov", &[9u8; 3]));
        let mut stream = BoxStream::new(io::Cursor::new(data));
        let first = stream.next_box().unwrap().unwrap();
        assert_eq!(&first.typ, b"ftyp");
        assert_eq!(first.size, 16);
        stream.skip_body(&first).unwrap();
        let second = stream.next_box().unwrap().unwrap();
        let body = stream.read_body(&second).unwrap();
        assert_eq!(body, vec![9u8; 3]);
        assert!(stream.next_box().unwrap().is_none());
    }
}
