//! medal — medal.tv-style game clipping, rewritten in Rust.
//!
//! A GPU capture + encode pipeline feeds a compressed-packet ring buffer; the
//! hotkey instantly muxes the last N seconds into a progressive MP4. No frame is
//! ever decoded, copied through user space, or re-encoded to make a clip.

mod cli;
mod config;
mod ffmpeg;
mod fsutil;
mod hotkey;
mod ipc;
mod mp4;
mod ring;
mod selftest;
mod session;
mod signals;
mod stats;

use config::Config;
use std::path::Path;

const USAGE: &str = "\
medal — klipy z gier w Rust, bez spadku FPS

UZYCIE:
  medal [polecenie] [opcje]

POLECENIA:
  run            uruchom bufor powtorki (domyslnie) i nasluchuj klawisza
  save           zapisz klip z ostatnich N sekund (dziala na dzialajacym `run`)
  status         pokaz stan bufora, bitrate, liczbe klipow
  stop           zatrzymaj `medal run`
  restart        zrestartuj pipeline enkodera
  doctor         diagnostyka: FFmpeg, enkodery GPU, filtry, konfiguracja
  selftest       test calego pipeline na syntetycznym zrodle (bez gry)
  config         zapisz domyslny medal.toml

OPCJE:
  -c, --config <plik>     plik konfiguracji (domyslnie ./medal.toml)
      --seconds <sek>     dlugosc klipu (domyslnie = okno bufora)
  -t, --title <tekst>     nazwa klipu
  -e, --encoder <nazwa>   auto|nvenc|nvenc_hevc|amf|qsv|vaapi|videotoolbox|x264
      --backend <nazwa>   auto|ddagrab|gdigrab|x11grab|kmsgrab
      --fps <n>           liczba klatek na sekunde przechwytywania
      --buffer <sek>      okno bufora powtorki
      --quality <1-51>    stalosc jakosci (CQ/QP/CRF, mniej = lepiej)
      --output <katalog>  katalog na klipy
      --port <n>          port sterowania TCP (domyslnie 42173)
      --no-hotkey         nie instaluj globalnego skrotu
  -h, --help              ta pomoc
  -V, --version           wersja

PRZYKLADY:
  medal run --buffer 45 --fps 120
  medal run --quality 18 --encoder nvenc
  medal save --seconds 20 --title \"ace 1v5\"
  medal doctor
";

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(run(&argv));
}

fn run(argv: &[String]) -> i32 {
    let args = match cli::parse(argv) {
        Ok(args) => args,
        Err(e) => {
            eprintln!("medal: {}", e);
            eprintln!("sprobuj: medal --help");
            return 2;
        }
    };
    if args.help {
        println!("{}", USAGE);
        return 0;
    }

    let mut cfg = match load_config(args.config.as_deref()) {
        Ok(cfg) => cfg,
        Err(e) => {
            eprintln!("medal: {}", e);
            return 2;
        }
    };
    apply_overrides(&mut cfg, &args);

    match args.command.as_str() {
        "run" | "start" | "record" => session::run(cfg),
        "save" | "clip" => save_command(&cfg, &args),
        "status" => simple_command(&cfg, "STATUS"),
        "stop" | "quit" => simple_command(&cfg, "STOP"),
        "restart" => simple_command(&cfg, "RESTART"),
        "doctor" | "check" | "diagnose" => doctor(&cfg),
        "selftest" | "test" => selftest::run(&cfg),
        "config" | "init" => write_default_config(&cfg, args.config.as_deref()),
        "version" => {
            println!("medal {}", env!("CARGO_PKG_VERSION"));
            0
        }
        other => {
            eprintln!("medal: nieznane polecenie `{}`", other);
            eprintln!("sprobuj: medal --help");
            2
        }
    }
}

fn load_config(explicit: Option<&Path>) -> Result<Config, String> {
    if let Some(path) = explicit {
        return Config::load(path);
    }
    if let Some(from_env) = std::env::var_os("MEDAL_CONFIG") {
        let path = std::path::PathBuf::from(from_env);
        if path.exists() {
            return Config::load(&path);
        }
    }
    let default = Path::new("medal.toml");
    if default.exists() {
        return Config::load(default);
    }
    Ok(Config::default())
}

fn apply_overrides(cfg: &mut Config, args: &cli::Args) {
    if let Some(dir) = &args.output {
        cfg.output_dir = dir.clone();
    }
    if let Some(v) = args.buffer_seconds {
        cfg.buffer_seconds = v;
    }
    if let Some(v) = args.fps {
        cfg.fps = v;
    }
    if let Some(v) = args.encoder.clone() {
        cfg.encoder = v;
    }
    if let Some(v) = args.backend.clone() {
        cfg.capture_backend = v;
    }
    if let Some(v) = args.quality {
        cfg.quality = v;
    }
    if let Some(v) = args.port {
        cfg.control_port = v;
    }
    if args.no_hotkey {
        cfg.hotkey = String::from("off");
    }
    let _ = cfg.validate();
}

fn token_field(cfg: &Config) -> String {
    if cfg.control_token.is_empty() {
        String::from("-")
    } else {
        cfg.control_token.clone()
    }
}

fn save_command(cfg: &Config, args: &cli::Args) -> i32 {
    let seconds = args.seconds.unwrap_or(cfg.buffer_seconds);
    let mut title = args.title.clone().unwrap_or_default();
    if title.trim().is_empty() {
        title = args.positional.join(" ");
    }
    if title.trim().is_empty() {
        title = String::from("clip");
    }
    let line = format!("SAVE {} {:.2} {}", token_field(cfg), seconds, title);
    match ipc::request(cfg.control_port, &line) {
        Ok(reply) if reply.starts_with("OK") => {
            // OK <sciezka>|<dlugosc>|<bajty>|<ms>
            let body = reply.trim_start_matches("OK ").to_string();
            let parts: Vec<&str> = body.split('|').collect();
            let path = parts.first().copied().unwrap_or("");
            let secs = parts
                .get(1)
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(0.0);
            let bytes = parts
                .get(2)
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            let ms = parts
                .get(3)
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            println!("zapisano: {}", path);
            println!(
                "  {:.1}s, {} , {} ms",
                secs,
                fsutil::human_bytes(bytes),
                ms
            );
            0
        }
        Ok(reply) => {
            eprintln!("medal: {}", reply);
            1
        }
        Err(e) => {
            eprintln!("medal: {}", e);
            1
        }
    }
}

fn simple_command(cfg: &Config, command: &str) -> i32 {
    let line = format!("{} {}", command, token_field(cfg));
    match ipc::request(cfg.control_port, &line) {
        Ok(reply) => {
            println!("{}", reply);
            if reply.starts_with("ERR") {
                1
            } else {
                0
            }
        }
        Err(e) => {
            eprintln!("medal: {}", e);
            1
        }
    }
}

fn doctor(cfg: &Config) -> i32 {
    println!("medal {} — diagnostyka", env!("CARGO_PKG_VERSION"));
    println!(
        "  system        : {} {}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    println!("  katalog klipow: {}", cfg.output_dir.display());
    println!(
        "  bufor         : {:.0}s, szacowany RAM {}",
        cfg.buffer_seconds,
        fsutil::human_bytes(cfg.estimated_buffer_bytes())
    );

    let ff = match ffmpeg::Ffmpeg::detect(cfg) {
        Ok(ff) => ff,
        Err(e) => {
            eprintln!("\n{}", e);
            return 2;
        }
    };
    println!("  ffmpeg        : {}", ff.version);
    println!("  enkodery      : {} dostepnych", ff.encoder_count());

    println!("\n  enkodery wideo:");
    for (codec, label) in [
        ("h264_nvenc", "NVENC H.264 (NVIDIA)"),
        ("hevc_nvenc", "NVENC HEVC (NVIDIA)"),
        ("h264_amf", "AMF H.264 (AMD)"),
        ("hevc_amf", "AMF HEVC (AMD)"),
        ("h264_qsv", "QuickSync H.264 (Intel)"),
        ("h264_vaapi", "VA-API H.264 (Linux)"),
        ("h264_videotoolbox", "VideoToolbox (macOS)"),
        ("libx264", "x264 (CPU, awaryjnie)"),
    ] {
        println!(
            "    {:<20} {}  {}",
            codec,
            if ff.has_encoder(codec) { "[ok]" } else { "[--]" },
            label
        );
    }

    println!("\n  zrodla obrazu (wejscia / filtry):");
    for (name, kind) in [
        ("ddagrab", "filter"),
        ("hwmap", "filter"),
        ("x11grab", "demuxer"),
        ("kmsgrab", "demuxer"),
        ("avfoundation", "demuxer"),
        ("dshow", "demuxer"),
        ("pulse", "demuxer"),
    ] {
        let ok = if kind == "filter" {
            ff.has_filter(name)
        } else {
            ff.has_demuxer(name)
        };
        println!("    {:<20} {}  ({})", name, if ok { "[ok]" } else { "[--]" }, kind);
    }

    match ffmpeg::resolve_encoder(cfg, &ff) {
        Ok(kind) => println!("\n  wybrany enkoder: {} ({})", kind.codec(), kind.label()),
        Err(e) => println!("\n  wybrany enkoder: BLAD — {}", e),
    }
    match ffmpeg::resolve_backend(cfg, &ff) {
        Ok(backend) => println!("  wybrane zrodlo : {}", backend.label()),
        Err(e) => println!("  wybrane zrodlo : BLAD — {}", e),
    }
    if cfg.audio_enabled {
        if cfg.audio_device.is_empty() {
            println!("  audio          : wylaczone (brak urzadzenia w konfiguracji)");
        } else {
            println!("  audio          : {}", cfg.audio_device);
        }
    } else {
        println!("  audio          : wylaczone");
    }
    println!("\n  jesli enkoder GPU jest [--], zainstaluj aktualne sterowniki");
    println!("  (NVIDIA/AMD/Intel) i FFmpeg 6.0+ z obsluga sprzetu.");
    0
}

fn write_default_config(cfg: &Config, explicit: Option<&Path>) -> i32 {
    let path = explicit
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| std::path::PathBuf::from("medal.toml"));
    if path.exists() {
        eprintln!(
            "medal: {} juz istnieje — usun go albo podaj inna sciezke (--config)",
            path.display()
        );
        return 1;
    }
    match std::fs::write(&path, cfg.to_toml()) {
        Ok(()) => {
            println!("zapisano {}", path.display());
            0
        }
        Err(e) => {
            eprintln!("medal: nie moge zapisac {}: {}", path.display(), e);
            1
        }
    }
}
