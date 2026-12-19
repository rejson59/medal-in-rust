//! `medal selftest` — proves the whole pipeline works on this machine without
//! needing a game: a synthetic 720p60 source is captured, ring-buffered and
//! written as a clip, then the clip is parsed again to verify its structure.

use crate::config::Config;
use crate::ffmpeg::{self, Backend, Ffmpeg};
use crate::fsutil;
use crate::mp4::parse::{parse_moov, split_boxes, BoxStream};
use crate::mp4::write;
use crate::ring::ReplayRing;
use crate::session::{Event, Pump};
use std::io::BufReader;
use std::time::{Duration, Instant};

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

    let plan = match ffmpeg::build_plan(&test_cfg, &ff, None, Some(Backend::Synthetic)) {
        Ok(plan) => plan,
        Err(e) => {
            eprintln!("[selftest] {}", e);
            return 2;
        }
    };
    println!("[selftest] pipeline: {}", plan.summary);
    println!("[selftest] ffmpeg {}", plan.args.join(" "));

    let started = Instant::now();
    let mut child = match ff.run_capture(&plan) {
        Ok(child) => child,
        Err(e) => {
            eprintln!("[selftest] {}", e);
            return 2;
        }
    };
    let stdout = match child.stdout.take() {
        Some(stdout) => stdout,
        None => {
            eprintln!("[selftest] brak stdout z FFmpeg");
            return 2;
        }
    };

    let mut stream = BoxStream::new(BufReader::with_capacity(1 << 20, stdout));
    let mut pump = Pump::new();
    let mut ring = ReplayRing::new(test_cfg.buffer_seconds, 256 * 1024 * 1024);
    let mut fragments = 0usize;
    let deadline = started + Duration::from_secs(40);

    while Instant::now() < deadline {
        match pump.step(&mut stream) {
            Ok(Event::Header(info)) => {
                println!("[selftest] naglowek: {} tor(y)", info.tracks.len());
            }
            Ok(Event::Fragment(fragment)) => {
                fragments += 1;
                ring.push(std::sync::Arc::new(fragment));
                let info = ring.info();
                if info.span_secs >= 5.0 {
                    break;
                }
            }
            Ok(Event::Ignored) => {}
            Ok(Event::Eof) => {
                eprintln!("[selftest] strumien skonczyl sie zbyt wczesnie");
                break;
            }
            Err(e) => {
                eprintln!("[selftest] blad strumienia: {}", e);
                break;
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();

    let capture_ms = started.elapsed().as_millis();
    let info = match pump.info() {
        Some(info) => info.clone(),
        None => {
            eprintln!("[selftest] NIE UDALO SIE: brak naglowka moov (ffmpeg nie wystartowal?)");
            return 1;
        }
    };
    if fragments == 0 {
        eprintln!("[selftest] NIE UDALO SIE: brak fragmentow wideo");
        return 1;
    }

    let frags = ring.snapshot(test_cfg.buffer_seconds);
    let clip = match write::assemble(&frags, &info, test_cfg.buffer_seconds) {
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
    let moov_ok = boxes
        .iter()
        .find(|b| &b.typ == b"moov")
        .and_then(|b| parse_moov(b.body).ok());
    let reparse_ok = moov_ok
        .as_ref()
        .map(|m| !m.tracks.is_empty())
        .unwrap_or(false);

    println!();
    println!("[selftest] fragmentow w buforze : {}", fragments);
    println!("[selftest] probek w klipie     : {}", sample_count);
    println!("[selftest] dlugosc klipu       : {:.2}s", duration);
    println!("[selftest] rozmiar mdat        : {}", fsutil::human_bytes(payload));
    println!("[selftest] plik                : {}", path.display());
    println!("[selftest] rozmiar pliku       : {}", fsutil::human_bytes(written));
    println!("[selftest] czas przechwytywania: {} ms", capture_ms);
    println!(
        "[selftest] pudelka             : ftyp={} moov={} mdat={}",
        has(b"ftyp"),
        has(b"moov"),
        has(b"mdat")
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
