//! `medal selftest` — proves the whole pipeline works on this machine without
//! needing a game: a synthetic 720p60 source is captured, ring-buffered and
//! written as a clip, then the clip is parsed again to verify its structure.
//!
//! If the auto-selected (hardware) encoder cannot run here (no GPU, CI runner,
//! missing driver) the test retries with libx264 and says so, instead of failing
//! with a cryptic message.

use crate::config::Config;
use crate::ffmpeg::{self, Backend, EncoderKind, Ffmpeg, Plan};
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

struct Capture {
    info: MediaInfo,
    frags: Vec<Arc<Fragment>>,
    fragments: usize,
    capture_ms: u128,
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

/// Runs one pipeline for ~5 s of media and returns what landed in the ring.
fn capture(ff: &Ffmpeg, plan: &Plan, buffer_seconds: f64) -> Result<Capture, String> {
    let started = Instant::now();
    let mut child = ff.run_capture(plan)?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| String::from("FFmpeg nie oddal stdout"))?;
    let tail = Arc::new(Mutex::new(VecDeque::new()));
    let stderr_thread = match child.stderr.take() {
        Some(stderr) => {
            let tail_writer = Arc::clone(&tail);
            Some(std::thread::spawn(move || {
                stderr_loop(stderr, tail_writer)
            }))
        }
        None => None,
    };

    let mut stream = BoxStream::new(BufReader::with_capacity(1 << 20, stdout));
    let mut pump = Pump::new();
    let mut ring = ReplayRing::new(buffer_seconds, 256 * 1024 * 1024);
    let mut fragments = 0usize;
    let deadline = Instant::now() + Duration::from_secs(40);
    let mut stream_error: Option<String> = None;

    while Instant::now() < deadline {
        match pump.step(&mut stream) {
            Ok(Event::Header(_)) => {}
            Ok(Event::Fragment(fragment)) => {
                fragments += 1;
                ring.push(Arc::new(fragment));
                if ring.info().span_secs >= 5.0 {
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
        return Err(format!("blad strumienia: {} (ffmpeg: {})", err, tail_text(&tail)));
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

    Ok(Capture {
        info,
        frags: ring.snapshot(buffer_seconds),
        fragments,
        capture_ms: started.elapsed().as_millis(),
    })
}

pub fn run(cfg: &Config) -> i32 {
    println!("medal selftest — syntetyczne zrodlo 1280x720@60");
    let mut test_cfg = cfg.clone();
    test_cfg.audio_enabled = false;
    test_cfg.width = 1280;
    test_cfg.height = 720;
    test_cfg.fps = 60;
    test_cfg.segment_seconds = 2;
    test_cfg.buffer_seconds = 10.0;

    let ff = match Ffmpeg::detect(&test_cfg) {
        Ok(ff) => ff,
        Err(e) => {
            eprintln!("[selftest] {}", e);
            return 2;
        }
    };
    println!("[selftest] {}", ff.version);

    // Try the auto-selected hardware encoder first, then fall back to x264.
    let mut plans: Vec<Plan> = Vec::new();
    match ffmpeg::build_plan(&test_cfg, &ff, None, Some(Backend::Synthetic)) {
        Ok(plan) => plans.push(plan),
        Err(e) => println!("[selftest] auto: {}", e),
    }
    if ff.has_encoder("libx264") {
        if let Ok(plan) = ffmpeg::build_plan(
            &test_cfg,
            &ff,
            Some(EncoderKind::X264),
            Some(Backend::Synthetic),
        ) {
            if !plans.iter().any(|p| p.args == plan.args) {
                plans.push(plan);
            }
        }
    }
    if plans.is_empty() {
        eprintln!("[selftest] ten FFmpeg nie ma zadnego uzytecznego enkodera (potrzebny libx264 lub GPU)");
        return 2;
    }

    let mut captured: Option<(Capture, Plan)> = None;
    for plan in plans {
        println!("[selftest] probuje: {}", plan.summary);
        println!("[selftest] ffmpeg {}", plan.args.join(" "));
        match capture(&ff, &plan, test_cfg.buffer_seconds) {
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

    println!();
    println!("[selftest] pipeline             : {}", plan.summary);
    println!("[selftest] fragmentow w buforze : {}", capture.fragments);
    println!("[selftest] probek w klipie      : {}", sample_count);
    println!("[selftest] dlugosc klipu        : {:.2}s", duration);
    println!("[selftest] rozmiar mdat         : {}", fsutil::human_bytes(payload));
    println!("[selftest] plik                 : {}", path.display());
    println!("[selftest] rozmiar pliku        : {}", fsutil::human_bytes(written));
    println!(
        "[selftest] czas przechwytywania : {} ms",
        capture.capture_ms
    );
    println!(
        "[selftest] pudelka              : ftyp={} moov={} mdat={} (reparse={})",
        has(b"ftyp"),
        has(b"moov"),
        has(b"mdat"),
        reparse_ok
    );

    let ok = has(b"ftyp") && has(b"moov") && has(b"mdat") && reparse_ok && sample_count > 0;
    if ok {
        println!("\n[selftest] OK — pipeline dziala, klip jest poprawnym MP4 (progressive, faststart).");
        0
    } else {
        println!("\n[selftest] BLAD — klip nie przeszedl weryfikacji struktury.");
        1
    }
}
