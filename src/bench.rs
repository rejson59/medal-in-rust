//! `medal bench` — answers "does this hurt my framerate?" with numbers from
//! *this* machine: how fast the chosen encoder runs relative to realtime, how
//! many Mbit/s it produces, how much RAM the replay buffer needs and how long a
//! clip save takes.

use crate::config::Config;
use crate::ffmpeg::{self, Backend, Codec, Ffmpeg};
use crate::fsutil;
use crate::mp4::write;
use crate::selftest;
use std::time::Instant;

fn human_rate(mbps: f64) -> String {
    if mbps >= 1.0 {
        format!("{:.1} Mbit/s", mbps)
    } else {
        format!("{:.0} kbit/s", mbps * 1000.0)
    }
}

pub fn run(cfg: &Config, seconds: f64) -> i32 {
    let mut bench_cfg = cfg.clone();
    bench_cfg.audio_enabled = false;
    bench_cfg.thumbnail = false;
    bench_cfg.share_hook.clear();
    bench_cfg.share_webhook.clear();
    bench_cfg.open_after_save = false;
    bench_cfg.game_detect = false;

    let ff = match Ffmpeg::detect(&bench_cfg) {
        Ok(ff) => ff,
        Err(e) => {
            eprintln!("[bench] {}", e);
            return 2;
        }
    };
    println!("medal bench — pomiar narzutu pipeline'u");
    println!("[bench] {}", ff.version);

    let plan = match ffmpeg::build_plan(&bench_cfg, &ff, None, Some(Backend::Synthetic)) {
        Ok(plan) => plan,
        Err(e) => {
            eprintln!("[bench] {}", e);
            return 2;
        }
    };
    println!("[bench] pipeline: {}", plan.summary);

    let target = seconds.clamp(5.0, 120.0);
    println!("[bench] nagrywam {:.0}s materialu syntetycznego...", target);
    let progress_path = crate::progress::progress_path();
    let _ = std::fs::remove_file(&progress_path);
    let capture = match selftest::capture_with_progress(&ff, &plan, target, Some(&progress_path)) {
        Ok(capture) => capture,
        Err(e) => {
            eprintln!("[bench] {}", e);
            return 1;
        }
    };

    let telemetry = crate::progress::read(&progress_path);
    let wall_seconds = (capture.wall_ms as f64 / 1000.0).max(0.001);
    let media_seconds = capture.media_seconds.max(0.001);
    let realtime_factor = media_seconds / wall_seconds;
    let frames = media_seconds * bench_cfg.fps as f64;
    let encode_fps = frames / wall_seconds;
    let bitrate_mbps = (capture.bytes as f64 * 8.0) / media_seconds / 1_000_000.0;

    // How much RAM would the configured buffer need at this bitrate?
    let buffer_bytes = (capture.bytes as f64 / media_seconds) * bench_cfg.buffer_seconds;
    let cap_bytes = bench_cfg.max_buffer_mb * 1024 * 1024;
    let fits = buffer_bytes <= cap_bytes as f64;

    println!();
    println!("[bench] material        : {:.2}s w {:.2}s czasu rzeczywistego", media_seconds, wall_seconds);
    println!("[bench] predkosc        : {:.2}x realtime ({:.0} kl./s przy {} fps)", realtime_factor, encode_fps, bench_cfg.fps);
    println!("[bench] bitrate         : {}", human_rate(bitrate_mbps));
    match telemetry {
        Some(t) => println!(
            "[bench] ffmpeg          : {:.1} kl./s, speed {:.2}x, drop {} / dup {} klatek",
            t.fps, t.speed, t.drop_frames, t.dup_frames
        ),
        None => println!("[bench] ffmpeg          : brak telemetrii (starszy FFmpeg?)"),
    }
    println!(
        "[bench] bufor {:.0}s      : {} (limit {})",
        bench_cfg.buffer_seconds,
        fsutil::human_bytes(buffer_bytes as u64),
        fsutil::human_bytes(cap_bytes)
    );

    // --- save latency -------------------------------------------------------
    let clip = match write::assemble(&capture.frags, &capture.info, bench_cfg.buffer_seconds) {
        Ok(clip) => clip,
        Err(e) => {
            eprintln!("[bench] zlozenie klipu nie powiodlo sie: {}", e);
            return 1;
        }
    };
    let dir = std::env::temp_dir().join("medal-bench");
    if let Err(e) = fsutil::ensure_dir(&dir) {
        eprintln!("[bench] {}", e);
        return 1;
    }
    let path = dir.join("bench.mp4");
    let started = Instant::now();
    let written = match write::write_clip(&clip, &path) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("[bench] zapis nie powiodl sie: {}", e);
            return 1;
        }
    };
    let write_ms = started.elapsed().as_millis();
    let clip_seconds = clip.duration_secs();
    let throughput = (written as f64 / 1_000_000.0) / (write_ms as f64 / 1000.0).max(0.001);

    println!();
    println!(
        "[bench] zapis klipu     : {:.1}s / {} w {} ms ({:.0} MB/s)",
        clip_seconds,
        fsutil::human_bytes(written),
        write_ms,
        throughput
    );
    println!("[bench] klip testowy    : {}", path.display());

    // --- verdict ------------------------------------------------------------
    println!();
    let mut warnings = 0;
    if realtime_factor >= 2.0 {
        println!("[bench] OK: enkoder ma {:.1}x zapasu — gra nie traci klatek z powodu medal.", realtime_factor);
    } else if realtime_factor >= 1.15 {
        println!(
            "[bench] UWAGA: tylko {:.2}x zapasu. W ciezkich scenach moze brakowac mocy — rozwaz nizsza rozdzielczosc albo szybszy preset.",
            realtime_factor
        );
        warnings += 1;
    } else {
        println!(
            "[bench] BLAD: {:.2}x realtime — enkoder nie wyrabia w czasie rzeczywistym. Zejdz na lżejszy preset/sprzetowy enkoder.",
            realtime_factor
        );
        warnings += 1;
    }
    if let Some(t) = telemetry {
        if t.drop_frames > 0 {
            println!(
                "[bench] UWAGA: ffmpeg zaraportowal {} porzuconych klatek — to jest realny spadek plynnosci.",
                t.drop_frames
            );
            warnings += 1;
        }
    }
    if !fits {
        let suggested = (cap_bytes as f64 / (capture.bytes as f64 / media_seconds)).floor();
        println!(
            "[bench] UWAGA: bufor {:.0}s nie zmiesci sie w {} — zmiesci sie ok. {:.0}s (max_buffer_mb podnies lub buffer_seconds zmniejsz).",
            bench_cfg.buffer_seconds,
            fsutil::human_bytes(cap_bytes),
            suggested
        );
        warnings += 1;
    }
    if plan.encoder.is_cpu() {
        println!("[bench] uwaga: uzywasz enkodera CPU — na GPU bedzie szybciej i taniej dla gry.");
        warnings += 1;
    }
    if ffmpeg::Codec::from_config(&bench_cfg) == Codec::H264 && !bench_cfg.ten_bit {
        println!(
            "[bench] wskazowka: `--codec hevc` lub `--codec av1` daje te sama jakosc przy ~30-50% mniejszym bitrate."
        );
    }
    if warnings == 0 {
        println!("[bench] wynik: pipeline gotowy do gry bez spadku FPS.");
        0
    } else {
        println!("[bench] wynik: {} ostrzezen — patrz wyzej.", warnings);
        0
    }
}
