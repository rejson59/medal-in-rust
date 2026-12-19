//! `medal selftest` — proves the whole pipeline works on this machine without
//! needing a game: a synthetic 720p60 source is captured, ring-buffered and
//! written as a clip, then the clip is parsed again to verify its structure.
//!
//! If the auto-selected (hardware) encoder cannot run here (no GPU, CI runner,
//! missing driver) the test retries with libx264 and says so, instead of failing
//! with a cryptic message.

use crate::config::Config;
use crate::ffmpeg::{self, Backend, Codec, EncoderKind, Ffmpeg, Plan};
use crate::fsutil;
use crate::mp4::parse::{parse_moov, split_boxes, BoxStream};
use crate::mp4::write;
use crate::mp4::{Fragment, MediaInfo};
use crate::ring::ReplayRing;
use crate::session::{stderr_loop, Event, Pump};
use std::collections::VecDeque;
use std::io::BufReader;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct Capture {
    pub info: MediaInfo,
    pub frags: Vec<Arc<Fragment>>,
    /// Fragments read from the stream (not the ring size).
    pub fragments: usize,
    /// Seconds of media that landed in the ring.
    pub media_seconds: f64,
    /// Compressed payload bytes (what the ring holds).
    pub bytes: u64,
    /// Wall clock time the capture took.
    pub wall_ms: u128,
}

fn window_of(capture: &Capture) -> f64 {
    match (capture.frags.first(), capture.frags.last()) {
        (Some(first), Some(last)) => (last.end - first.start).max(0.0),
        _ => 0.0,
    }
}

fn tail_text(tail: &Arc<Mutex<VecDeque<String>>>) -> String {
    match tail.lock() {
        Ok(guard) => {
            if guard.is_empty() {
                String::from("(ffmpeg nie wypisal nic na stderr)")
            } else {
                guard
                    .iter()
                    .rev()
                    .take(6)
                    .rev()
                    .cloned()
                    .collect::<Vec<String>>()
                    .join(" | ")
            }
        }
        Err(_) => String::from("(brak dostepu do logu ffmpeg)"),
    }
}

/// Runs one pipeline until `target_secs` of media is buffered (or the wall
/// clock runs out) and returns what landed in the ring.
pub fn capture(ff: &Ffmpeg, plan: &Plan, target_secs: f64) -> Result<Capture, String> {
    capture_with_progress(ff, plan, target_secs, None)
}

/// Same as [`capture`], optionally collecting FFmpeg `-progress` telemetry.
pub fn capture_with_progress(
    ff: &Ffmpeg,
    plan: &Plan,
    target_secs: f64,
    progress: Option<&std::path::Path>,
) -> Result<Capture, String> {
    let started = Instant::now();
    let mut child = match progress {
        Some(path) => ff.run_capture_progress(plan, path)?,
        None => ff.run_capture(plan)?,
    };
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| String::from("FFmpeg nie oddal stdout"))?;
    let tail = Arc::new(Mutex::new(VecDeque::new()));
    let stderr_thread = match child.stderr.take() {
        Some(stderr) => {
            let tail_writer = Arc::clone(&tail);
            Some(std::thread::spawn(move || stderr_loop(stderr, tail_writer)))
        }
        None => None,
    };

    let mut stream = BoxStream::new(BufReader::with_capacity(1 << 20, stdout));
    let mut pump = Pump::new();
    // Ring window must stay comfortably above the break threshold: eviction
    // keeps the span *below* the window, so an equal window would never fire.
    let window = (target_secs * 2.0 + 2.0).max(12.0);
    let mut ring = ReplayRing::new(window, 512 * 1024 * 1024);
    let mut fragments = 0usize;
    let mut bytes = 0u64;
    // Encoding cannot run much faster than realtime for a synthetic source, so
    // allow three times the requested duration plus a fixed grace period.
    let budget = Duration::from_secs((target_secs * 3.0 + 20.0) as u64);
    let deadline = Instant::now() + budget;
    let mut stream_error: Option<String> = None;

    while Instant::now() < deadline {
        match pump.step(&mut stream) {
            Ok(Event::Header(_)) => {}
            Ok(Event::Fragment(fragment)) => {
                fragments += 1;
                bytes += fragment.bytes();
                ring.push(Arc::new(fragment));
                if ring.info().span_secs >= target_secs {
                    break;
                }
            }
            Ok(Event::Ignored) => {}
            Ok(Event::Eof) => break,
            Err(e) => {
                stream_error = Some(e);
                break;
            }
        }
    }

    let _ = child.kill();
    let _ = child.wait();
    if let Some(thread) = stderr_thread {
        let _ = thread.join();
    }

    if let Some(err) = stream_error {
        return Err(format!(
            "blad strumienia: {} (ffmpeg: {})",
            err,
            tail_text(&tail)
        ));
    }
    let info = match pump.info() {
        Some(info) => info.clone(),
        None => {
            return Err(format!(
                "FFmpeg nie wygenerowal naglowka `moov` — enkoder nie wystartowal (ffmpeg: {})",
                tail_text(&tail)
            ))
        }
    };
    if fragments == 0 {
        return Err(format!(
            "brak fragmentow wideo (ffmpeg: {})",
            tail_text(&tail)
        ));
    }
    let media_seconds = ring.info().span_secs;

    Ok(Capture {
        info,
        frags: ring.snapshot(target_secs.max(5.0)),
        fragments,
        media_seconds,
        bytes,
        wall_ms: started.elapsed().as_millis(),
    })
}

fn selftest_config(cfg: &Config) -> Config {
    let mut test_cfg = cfg.clone();
    // CI runners and headless boxes have no audio device; the codec path is
    // what this test is about.
    test_cfg.audio_enabled = false;
    test_cfg.width = 1280;
    test_cfg.height = 720;
    test_cfg.fps = 60;
    test_cfg.segment_seconds = 2;
    test_cfg.buffer_seconds = 10.0;
    test_cfg.thumbnail = false;
    test_cfg.share_hook.clear();
    test_cfg.share_webhook.clear();
    test_cfg.open_after_save = false;
    test_cfg.game_detect = false;
    test_cfg
}

/// Plans to try, best first. Only H.264 may fall back to another codec — a
/// requested `--codec av1` must fail loudly when AV1 is impossible.
fn plans(cfg: &Config, ff: &Ffmpeg) -> Vec<Plan> {
    let mut out: Vec<Plan> = Vec::new();
    match ffmpeg::build_plan(cfg, ff, None, Some(Backend::Synthetic)) {
        Ok(plan) => out.push(plan),
        Err(e) => println!("[selftest] auto: {}", e),
    }
    let codec = ffmpeg::Codec::from_config(cfg);
    let fallback = if codec == Codec::H264 {
        Some(EncoderKind::X264)
    } else {
        match codec {
            Codec::Hevc => Some(EncoderKind::X265),
            Codec::Av1 => Some(EncoderKind::SvtAv1),
            Codec::H264 => None,
        }
    };
    if let Some(kind) = fallback {
        if ff.has_encoder(kind.codec()) {
            if let Ok(plan) = ffmpeg::build_plan(cfg, ff, Some(kind), Some(Backend::Synthetic)) {
                if !out.iter().any(|existing| existing.args == plan.args) {
                    out.push(plan);
                }
            }
        }
    }
    out
}

pub fn run(cfg: &Config) -> i32 {
    let test_cfg = selftest_config(cfg);
    let codec = ffmpeg::Codec::from_config(&test_cfg);
    println!(
        "medal selftest — syntetyczne zrodlo 1280x720@60, kodek {}",
        codec.label()
    );

    let ff = match Ffmpeg::detect(&test_cfg) {
        Ok(ff) => ff,
        Err(e) => {
            eprintln!("[selftest] {}", e);
            return 2;
        }
    };
    println!("[selftest] {}", ff.version);

    let candidates = plans(&test_cfg, &ff);
    if candidates.is_empty() {
        eprintln!(
            "[selftest] ten FFmpeg nie ma zadnego uzytecznego enkodera dla {}",
            codec.label()
        );
        return 2;
    }

    let mut captured: Option<(Capture, Plan)> = None;
    for plan in candidates {
        println!("[selftest] probuje: {}", plan.summary);
        println!("[selftest] ffmpeg {}", plan.args.join(" "));
        match capture(&ff, &plan, 5.0) {
            Ok(result) => {
                captured = Some((result, plan));
                break;
            }
            Err(e) => eprintln!("[selftest] nie wyszlo: {}", e),
        }
    }

    let (capture, plan) = match captured {
        Some(pair) => pair,
        None => {
            eprintln!("[selftest] BLAD — zaden pipeline nie wystartowal na tej maszynie");
            return 1;
        }
    };

    let clip = match write::assemble(&capture.frags, &capture.info, test_cfg.buffer_seconds) {
        Ok(clip) => clip,
        Err(e) => {
            eprintln!("[selftest] NIE UDALO SIE przy skladaniu klipu: {}", e);
            return 1;
        }
    };
    let sample_count = clip.sample_count();
    let duration = clip.duration_secs();
    let payload = clip.payload_bytes();
    let brand = clip
        .tracks
        .iter()
        .find(|track| track.info.is_video())
        .map(|track| String::from_utf8_lossy(&track.info.sample_entry_type()).to_string())
        .unwrap_or_default();

    let out_dir = std::env::temp_dir().join("medal-selftest");
    if let Err(e) = fsutil::ensure_dir(&out_dir) {
        eprintln!("[selftest] nie moge utworzyc {}: {}", out_dir.display(), e);
        return 1;
    }
    let path = out_dir.join("selftest.mp4");
    let written = match write::write_clip(&clip, &path) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("[selftest] zapis nie powiodl sie: {}", e);
            return 1;
        }
    };

    // --- verify what we just wrote -----------------------------------------
    let data = match std::fs::read(&path) {
        Ok(data) => data,
        Err(e) => {
            eprintln!("[selftest] nie moge odczytac klipu: {}", e);
            return 1;
        }
    };
    let boxes = split_boxes(&data);
    let has = |name: &[u8; 4]| boxes.iter().any(|b| &b.typ == name);
    let reparsed = boxes
        .iter()
        .find(|b| &b.typ == b"moov")
        .and_then(|b| parse_moov(b.body).ok());
    let reparse_ok = reparsed
        .as_ref()
        .map(|m| !m.tracks.is_empty())
        .unwrap_or(false);
    // ftyp brand must match the sample entry (hvc1 for HEVC, av01 for AV1).
    let ftyp_ok = boxes
        .iter()
        .find(|b| &b.typ == b"ftyp")
        .map(|b| b.body.len() >= 4 && &b.body[0..4] == brand.as_bytes())
        .unwrap_or(false);

    println!();
    println!("[selftest] pipeline             : {}", plan.summary);
    println!(
        "[selftest] fragmentow w buforze  : {} (odczytanych: {}, okno {:.0}s)",
        capture.frags.len(),
        capture.fragments,
        window_of(&capture)
    );
    println!("[selftest] probek w klipie      : {}", sample_count);
    println!("[selftest] dlugosc klipu        : {:.2}s", duration);
    println!("[selftest] rozmiar mdat         : {}", fsutil::human_bytes(payload));
    println!("[selftest] probka kodeka        : {}", brand);
    println!("[selftest] plik                 : {}", path.display());
    println!("[selftest] rozmiar pliku        : {}", fsutil::human_bytes(written));
    println!("[selftest] czas przechwytywania : {} ms", capture.wall_ms);
    println!(
        "[selftest] pudelka              : ftyp={} moov={} mdat={} (reparse={}, brand={})",
        has(b"ftyp"),
        has(b"moov"),
        has(b"mdat"),
        reparse_ok,
        ftyp_ok
    );

    let ok = has(b"ftyp") && has(b"moov") && has(b"mdat") && reparse_ok && ftyp_ok && sample_count > 0;
    if ok {
        println!("\n[selftest] OK — pipeline dziala, klip jest poprawnym MP4 (progressive, faststart).");
        0
    } else {
        println!("\n[selftest] BLAD — klip nie przeszedl weryfikacji struktury.");
        1
    }
}
