//! `medal setup` — jeden przebieg: zmierz sprzęt, dobierz kodek/jakość/bufor
//! i zapisz `medal.toml`, żeby `medal run` było jedyną komendą do zapamiętania.

use crate::config::Config;
use crate::ffmpeg::{self, Backend, Codec, EncoderKind, Ffmpeg};
use crate::fsutil;
use crate::selftest;
use std::path::Path;

/// Jakość, przy której HEVC/AV1 wyglądają jak H.264 CQ 21.
fn quality_for(codec: Codec) -> u32 {
    match codec {
        Codec::H264 => 21,
        Codec::Hevc => 24,
        Codec::Av1 => 28,
    }
}

/// Najlepszy sprzętowy enkoder dla danego kodeka (albo żaden).
fn gpu_encoder(ff: &Ffmpeg, codec: Codec) -> Option<EncoderKind> {
    let mut probe = Config::default();
    probe.encoder = String::from("auto");
    probe.codec = String::from(match codec {
        Codec::H264 => "h264",
        Codec::Hevc => "hevc",
        Codec::Av1 => "av1",
    });
    let encoder = ffmpeg::resolve_encoder(&probe, ff).ok()?;
    if encoder.family() == codec && !encoder.is_cpu() {
        Some(encoder)
    } else {
        None
    }
}

fn pick_encoder(ff: &Ffmpeg) -> (Codec, EncoderKind, String) {
    if let Some(encoder) = gpu_encoder(ff, Codec::Av1) {
        return (
            Codec::Av1,
            encoder,
            String::from("GPU AV1: najlepsza jakość na bit, wymaga RTX 40+/RDNA3/Arc"),
        );
    }
    if let Some(encoder) = gpu_encoder(ff, Codec::Hevc) {
        return (
            Codec::Hevc,
            encoder,
            String::from("GPU HEVC: ~30% mniej bitów niż H.264 przy tej samej jakości"),
        );
    }
    if let Some(encoder) = gpu_encoder(ff, Codec::H264) {
        return (
            Codec::H264,
            encoder,
            String::from("GPU H.264: maksymalna zgodność odtwarzaczy"),
        );
    }
    let encoder = ffmpeg::resolve_encoder(&Config::default(), ff)
        .unwrap_or(EncoderKind::X264);
    (
        Codec::H264,
        encoder,
        String::from("UWAGA: brak sprzętowego enkodera — CPU x264 obciąży grę"),
    )
}

pub fn run(cfg: &Config, path: &Path, force: bool) -> i32 {
    println!("medal setup — dobieram ustawienia pod ten komputer");
    if path.exists() && !force {
        eprintln!(
            "medal: {} juz istnieje. Uzyj `medal setup --force`, zeby nadpisac.",
            path.display()
        );
        return 1;
    }

    let ff = match Ffmpeg::detect(cfg) {
        Ok(ff) => ff,
        Err(e) => {
            eprintln!("medal: {}", e);
            return 2;
        }
    };
    println!("[setup] ffmpeg: {}", ff.version);

    let (codec, encoder, reason) = pick_encoder(&ff);
    println!("[setup] enkoder: {} ({})", encoder.label(), encoder.codec());
    println!("[setup] powod  : {}", reason);

    // --- ile realnie kosztuje sekunda materialu -----------------------------
    let mut probe = cfg.clone();
    probe.codec = String::from(match codec {
        Codec::H264 => "h264",
        Codec::Hevc => "hevc",
        Codec::Av1 => "av1",
    });
    probe.quality = quality_for(codec);
    probe.audio_enabled = false;
    probe.thumbnail = false;
    probe.share_hook.clear();
    probe.share_webhook.clear();

    let plan = match ffmpeg::build_plan(&probe, &ff, None, Some(Backend::Synthetic)) {
        Ok(plan) => plan,
        Err(e) => {
            eprintln!("medal: {}", e);
            return 2;
        }
    };
    println!("[setup] pomiar: {}", plan.summary);

    let progress_path = crate::progress::progress_path();
    let _ = std::fs::remove_file(&progress_path);
    let capture = match selftest::capture_with_progress(&ff, &plan, 5.0, Some(&progress_path)) {
        Ok(capture) => capture,
        Err(e) => {
            eprintln!("medal: pomiar nie wyszedl: {}", e);
            return 1;
        }
    };
    let media = capture.media_seconds.max(0.1);
    let bytes_per_second = capture.bytes as f64 / media;
    let wall = (capture.wall_ms as f64 / 1000.0).max(0.001);
    let speed = media / wall;

    // --- bufor: tyle sekund, ile bezpiecznie mieści się w RAM ---------------
    let budget = (cfg.max_buffer_mb as f64 * 1024.0 * 1024.0) * 0.8;
    let fits = (budget / bytes_per_second.max(1.0)).floor();
    let buffer = (fits.min(120.0).max(15.0) / 5.0).floor() * 5.0;

    let mut tuned = cfg.clone();
    tuned.codec = probe.codec.clone();
    tuned.quality = quality_for(codec);
    tuned.buffer_seconds = buffer;
    tuned.audio_enabled = true;
    tuned.audio_device = String::from("auto");
    tuned.mic_device = String::from("none");
    tuned.thumbnail = true;
    tuned.notify = true;
    tuned.game_detect = true;

    println!(
        "[setup] tempo  : {:.2}x realtime ({:.1} Mbit/s, {} / s materialu)",
        speed,
        bytes_per_second * 8.0 / 1_000_000.0,
        fsutil::human_bytes(bytes_per_second as u64)
    );
    println!(
        "[setup] bufor  : {:.0}s (~{} przy limicie {})",
        tuned.buffer_seconds,
        fsutil::human_bytes((bytes_per_second * tuned.buffer_seconds) as u64),
        fsutil::human_bytes(cfg.max_buffer_mb * 1024 * 1024)
    );

    match std::fs::write(path, tuned.to_toml()) {
        Ok(()) => println!("[setup] zapisano: {}", path.display()),
        Err(e) => {
            eprintln!("medal: nie moge zapisac {}: {}", path.display(), e);
            return 1;
        }
    }

    println!();
    println!("dalej:");
    println!("  medal doctor    # potwierdz enkoder, zrodlo obrazu i audio");
    println!("  medal audio     # sprawdz, czy widzi petle systemowa");
    println!("  medal bench     # ile zapasu ma enkoder");
    println!("  medal run       # start bufora (F8 = klip)");
    if speed < 1.15 {
        println!();
        println!("[setup] UWAGA: enkoder ma tylko {:.2}x zapasu — zejdz na nizsza rozdzielczosc", speed);
        println!("        (width/height w medal.toml) albo na H.264 (`codec = \"h264\"`).");
    }
    0
}
