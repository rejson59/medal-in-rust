//! `medal bench` — answers "does this hurt my framerate?" with numbers from
//! *this* machine: how fast the chosen encoder runs relative to realtime, how
//! many Mbit/s it produces, how much RAM the replay buffer needs and how long a
//! clip save takes.

use crate::config::Config;
use crate::ffmpeg::{self, Backend, Codec, EncoderKind, Ffmpeg};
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

/// Jedna probka z `bench --matrix`.
#[derive(Debug, Clone)]
pub struct Measure {
    pub label: &'static str,
    pub codec: &'static str,
    pub realtime: f64,
    pub encode_fps: f64,
    pub bitrate_mbps: f64,
    pub drop: u64,
    pub cpu: bool,
}

/// Ocena zapasu — te same progi co w werdykcie `bench`.
fn rating(realtime: f64) -> &'static str {
    if realtime >= 4.0 {
        "swietny"
    } else if realtime >= 2.0 {
        "dobry"
    } else if realtime >= 1.15 {
        "na granicy"
    } else {
        "za wolny"
    }
}

/// Najszybszy enkoder sprzetowy, ktory wyrabia w czasie rzeczywistym.
fn pick_fastest(rows: &[Measure]) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (index, row) in rows.iter().enumerate() {
        if row.cpu || row.realtime < 1.15 {
            continue;
        }
        let better = match best {
            Some(other) => row.realtime > rows[other].realtime,
            None => true,
        };
        if better {
            best = Some(index);
        }
    }
    best
}

/// Enkoder z najmniejszym bitrate przy zapasie co najmniej 1.5x (jakość na bit).
fn pick_leanest(rows: &[Measure]) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (index, row) in rows.iter().enumerate() {
        if row.realtime < 1.5 {
            continue;
        }
        let better = match best {
            Some(other) => row.bitrate_mbps < rows[other].bitrate_mbps,
            None => true,
        };
        if better {
            best = Some(index);
        }
    }
    best
}

fn bench_config(cfg: &Config) -> Config {
    let mut bench_cfg = cfg.clone();
    bench_cfg.audio_enabled = false;
    bench_cfg.thumbnail = false;
    bench_cfg.share_hook.clear();
    bench_cfg.share_webhook.clear();
    bench_cfg.open_after_save = false;
    bench_cfg.game_detect = false;
    bench_cfg
}

fn measure(bench_cfg: &Config, ff: &Ffmpeg, kind: EncoderKind, seconds: f64) -> Option<Measure> {
    let plan = ffmpeg::build_plan(bench_cfg, ff, Some(kind), Some(Backend::Synthetic)).ok()?;
    let progress_path = crate::progress::progress_path();
    let _ = std::fs::remove_file(&progress_path);
    let capture =
        selftest::capture_with_progress(ff, &plan, seconds, Some(&progress_path)).ok()?;
    let telemetry = crate::progress::read(&progress_path);
    let wall_seconds = (capture.wall_ms as f64 / 1000.0).max(0.001);
    let media_seconds = capture.media_seconds.max(0.001);
    let realtime = media_seconds / wall_seconds;
    let frames = media_seconds * bench_cfg.fps as f64;
    Some(Measure {
        label: kind.label(),
        codec: kind.codec(),
        realtime,
        encode_fps: frames / wall_seconds,
        bitrate_mbps: (capture.bytes as f64 * 8.0) / media_seconds / 1_000_000.0,
        drop: telemetry.map(|sample| sample.drop_frames).unwrap_or(0),
        cpu: kind.is_cpu(),
    })
}

/// `medal bench --matrix`: porownuje wszystkie enkodery dostepne na tej maszynie.
pub fn matrix(cfg: &Config, seconds: f64) -> i32 {
    let bench_cfg = bench_config(cfg);
    let ff = match Ffmpeg::detect(&bench_cfg) {
        Ok(ff) => ff,
        Err(e) => {
            eprintln!("[matrix] {}", e);
            return 2;
        }
    };
    let target = seconds.clamp(3.0, 30.0);
    println!("medal bench --matrix — porownanie enkoderow na tej maszynie");
    println!("[matrix] {}", ff.version);
    println!(
        "[matrix] {}s materialu na enkoder, {}x{}@{} fps, CQ {}, {}",
        target,
        if bench_cfg.width > 0 {
            bench_cfg.width.to_string()
        } else {
            String::from("native")
        },
        if bench_cfg.height > 0 {
            bench_cfg.height.to_string()
        } else {
            String::from("native")
        },
        bench_cfg.fps,
        bench_cfg.quality,
        if bench_cfg.ten_bit { "10-bit" } else { "8-bit" }
    );

    let candidates = [
        EncoderKind::NvencH264,
        EncoderKind::NvencHevc,
        EncoderKind::NvencAv1,
        EncoderKind::AmfH264,
        EncoderKind::AmfHevc,
        EncoderKind::AmfAv1,
        EncoderKind::QsvH264,
        EncoderKind::QsvHevc,
        EncoderKind::QsvAv1,
        EncoderKind::VaapiH264,
        EncoderKind::VaapiHevc,
        EncoderKind::VaapiAv1,
        EncoderKind::VideoToolbox,
        EncoderKind::X264,
        EncoderKind::X265,
        EncoderKind::SvtAv1,
    ];

    let started = Instant::now();
    let mut rows: Vec<Measure> = Vec::new();
    for kind in candidates {
        if !ff.has_encoder(kind.codec()) {
            println!("[matrix] {:<24} pominieto: brak w tym FFmpeg", kind.label());
            continue;
        }
        if !ff.encoder_works(kind, &bench_cfg) {
            println!(
                "[matrix] {:<24} pominieto: nie startuje na tej maszynie",
                kind.label()
            );
            continue;
        }
        match measure(&bench_cfg, &ff, kind, target) {
            Some(row) => {
                println!(
                    "[matrix] {:<24} {:>6.2}x {:>6.0} kl./s {:>12} drop {}",
                    row.label,
                    row.realtime,
                    row.encode_fps,
                    human_rate(row.bitrate_mbps),
                    row.drop
                );
                rows.push(row);
            }
            None => println!("[matrix] {:<24} blad pomiaru", kind.label()),
        }
    }

    if rows.is_empty() {
        eprintln!("[matrix] zadny enkoder nie dal sie zmierzyc — patrz `medal doctor`");
        return 1;
    }

    rows.sort_by(|left, right| {
        right
            .realtime
            .partial_cmp(&left.realtime)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    println!();
    println!(
        "[matrix] {:<24} {:>7} {:>8} {:>12} {:>5}  ocena",
        "enkoder", "zapas", "kl./s", "bitrate", "drop"
    );
    for row in &rows {
        println!(
            "[matrix] {:<24} {:>6.2}x {:>8.0} {:>12} {:>5}  {}",
            row.label,
            row.realtime,
            row.encode_fps,
            human_rate(row.bitrate_mbps),
            row.drop,
            rating(row.realtime)
        );
    }
    println!();
    if let Some(index) = pick_fastest(&rows) {
        let row = &rows[index];
        println!(
            "[matrix] rekomendacja: `{}` — {:.2}x zapasu, {} (najszybszy sprzet)",
            row.codec,
            row.realtime,
            human_rate(row.bitrate_mbps)
        );
    } else {
        println!("[matrix] UWAGA: zaden enkoder sprzetowy nie ma 1.15x zapasu — zostaje CPU.");
    }
    if let Some(index) = pick_leanest(&rows) {
        let row = &rows[index];
        println!(
            "[matrix] najmniej bitow: `{}` — {} przy {:.2}x zapasu (ta sama jakosc CQ = mniejsze pliki)",
            row.codec,
            human_rate(row.bitrate_mbps),
            row.realtime
        );
    }
    if let Some(index) = pick_leanest(&rows) {
        if let Some(fast) = pick_fastest(&rows) {
            if rows[index].codec != rows[fast].codec {
                println!(
                    "[matrix] kompromis: `{}` ({} bitrate) vs `{}` ({} zapasu)",
                    rows[index].codec,
                    human_rate(rows[index].bitrate_mbps),
                    rows[fast].codec,
                    rating(rows[fast].realtime)
                );
            }
        }
    }
    println!(
        "[matrix] pomiar trwal {:.1}s; w grze dojdzie narzut zrzutu ekranu — zostaw co najmniej 1.5x zapasu.",
        started.elapsed().as_secs_f64()
    );
    println!("[matrix] zapis do konfiguracji: `encoder = \"...\"` w medal.toml albo `--encoder` przy starcie.");
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(label: &'static str, codec: &'static str, realtime: f64, mbps: f64, cpu: bool) -> Measure {
        Measure {
            label,
            codec,
            realtime,
            encode_fps: 60.0 * realtime,
            bitrate_mbps: mbps,
            drop: 0,
            cpu,
        }
    }

    #[test]
    fn rating_uses_the_same_thresholds_as_the_verdict() {
        assert_eq!(rating(6.0), "swietny");
        assert_eq!(rating(2.0), "dobry");
        assert_eq!(rating(1.2), "na granicy");
        assert_eq!(rating(0.9), "za wolny");
    }

    #[test]
    fn fastest_prefers_hardware_that_keeps_up() {
        let rows = vec![
            sample("x264", "libx264", 9.0, 9.0, true),
            sample("nvenc h264", "h264_nvenc", 3.0, 8.0, false),
            sample("nvenc av1", "av1_nvenc", 0.8, 4.0, false),
        ];
        let index = pick_fastest(&rows).expect("jest szybszy sprzet");
        assert_eq!(rows[index].codec, "h264_nvenc");
    }

    #[test]
    fn fastest_is_none_when_only_cpu_keeps_up() {
        let rows = vec![sample("x264", "libx264", 4.0, 9.0, true)];
        assert!(pick_fastest(&rows).is_none());
    }

    #[test]
    fn leanest_skips_encoders_without_headroom() {
        let rows = vec![
            sample("nvenc av1", "av1_nvenc", 1.4, 4.0, false),
            sample("nvenc h264", "h264_nvenc", 3.0, 8.0, false),
            sample("nvenc hevc", "hevc_nvenc", 2.5, 5.5, false),
        ];
        let index = pick_leanest(&rows).expect("jest kandydat");
        assert_eq!(rows[index].codec, "hevc_nvenc");
    }
}
