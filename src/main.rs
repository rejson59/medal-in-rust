//! medal — medal.tv-style game clipping, rewritten in Rust.
//!
//! A GPU capture + encode pipeline feeds a compressed-packet ring buffer; the
//! hotkey instantly muxes the last N seconds into a progressive MP4. No frame is
//! ever decoded, copied through user space, or re-encoded to make a clip.

use medal::*;

use medal::config::Config;
use std::path::Path;

const USAGE: &str = "\
medal — klipy z gier w Rust, bez spadku FPS

UZYCIE:
  medal [polecenie] [opcje]

POLECENIA:
  run            uruchom bufor powtorki (domyslnie) i nasluchuj klawisza
                 (--dry-run: pokaz gotowe polecenie ffmpeg, nic nie uruchamiaj)
  save           zapisz klip z ostatnich N sekund (dziala na dzialajacym `run`)
  status         pokaz stan bufora, bitrate, liczbe klipow (--json dla skryptow)
  stop           zatrzymaj `medal run`
  restart        zrestartuj pipeline enkodera
  doctor         diagnostyka: FFmpeg, enkodery GPU, filtry, audio, konfiguracja
  report         paczka diagnostyczna do zgloszenia (config bez sekretow, doctor, audio, status)
  selftest       test calego pipeline na syntetycznym zrodle (bez gry)
  bench          pomiar narzutu: predkosc enkodera, bitrate, RAM bufora, czas zapisu
                 (--matrix: porownanie wszystkich enkoderow na tej maszynie)
  clips          lista zapisanych klipow
  browse         przegladarka klipow w terminalu (podglad klatki, Enter/r/d, q)
  open [nr]      otworz klip (domyslnie ostatni) w systemowym odtwarzaczu
  audio          lista urzadzen audio (petla systemowa + mikrofony)
  setup          zmierz sprzet i zapisz dopasowany medal.toml (--force nadpisuje)
  autostart      on|off|status — uruchamiaj bufor razem z systemem (--tray: z ikona)
  tray           ikona w zasobniku Windows: zapis klipu, start/stop, folder klipow
  desktop        uruchom aplikacje okienkowa medal-desktop (Windows: okno, zasobnik)
  overlay        pokaz powiadomienie nakladki nad gra (test: --title --detail --seconds)
  share          wyslij klip do chmury (Supabase Storage) i wypisz link do udostepnienia
  trim           przytnij klip bez ponownego kodowania
  ffmpeg         pokaz sciezke FFmpeg i adres zipa do pobrania (--force: zawsze)
  gif            eksportuj wycinek do GIF-a (paleta 256 kolorów)
  poster         ustaw klatkę okładki (miniatury) klipu
  rm / rename    usun / zmien nazwe klipu
  config         zapisz domyslny medal.toml

OPCJE:
  -c, --config <plik>     plik konfiguracji (domyslnie ./medal.toml)
      --seconds <sek>     dlugosc klipu (domyslnie = okno bufora)
  -t, --title <tekst>     nazwa klipu
  -e, --encoder <nazwa>   auto|nvenc|nvenc_hevc|nvenc_av1|amf|qsv|vaapi|x264|x265|svtav1
      --codec <nazwa>     h264|hevc|av1 (kodek dla enkodera `auto`)
      --ten-bit           kodowanie 10-bit (hevc/av1): mniej bitow, ta sama jakosc
      --mic <nazwa>       auto|none|<nazwa urzadzenia>
      --audio <nazwa>     auto|none|<nazwa petli systemowej>
      --no-audio          nagrywaj bez dzwieku
      --separate-audio  gra i mikrofon jako dwie osobne sciezki
      --from <sek>      trim/gif: poczatek wycinka
      --to <sek>        trim/gif: koniec wycinka
      --at <sek>        poster: moment klatki okladki (domyslnie 1 s)
      --width <px>      gif: szerokosc (domyslnie 480), --fps: klatki (domyslnie 15)
      --json            clips: wynik w JSON
      --backend <nazwa>   auto|ddagrab|gdigrab|x11grab|kmsgrab|custom
      --fps <n>           liczba klatek na sekunde przechwytywania
      --buffer <sek>      okno bufora powtorki
      --quality <1-51>    stalosc jakosci (CQ/QP/CRF, mniej = lepiej)
      --output <katalog>  katalog na klipy
      --port <n>          port sterowania TCP (domyslnie 42173)
      --save-as <plik>    gdzie zapisac raport (`-` = na stdout)
      --bench             dolacz pomiar `bench` do raportu
      --matrix            z `bench`: porownaj wszystkie enkodery (NVENC/AMF/QSV/VA-API/x264…)
      --mic-volume <x>    glosnosc mikrofonu w miksie (0.0-4.0, domyslnie 1.0)
      --game-volume <x>   glosnosc dzwieku gry w miksie (0.0-4.0, domyslnie 1.0)
      --no-cursor         nie rysuj kursora w nagraniu (--cursor przywraca)
      --no-hotkey         nie instaluj globalnego skrotu
  -h, --help              ta pomoc
  -V, --version           wersja

PRZYKLADY:
  medal run --buffer 45 --fps 120
  medal run --quality 18 --encoder nvenc
  medal run --codec av1 --ten-bit
  medal run --audio auto --mic auto
  medal save --seconds 20 --title \"ace 1v5\"
  medal bench
  medal setup
  medal clips
  medal trim 1 --from 3 --to 12
  medal rename 1 \"ace 1v5\"
  medal open 1
  medal doctor
";

fn main() {
    // Jednorazowa migracja ustawień z `%APPDATA%` (wersje ≤ 1.6) do
    // `%LOCALAPPDATA%` — zanim ktokolwiek odczyta konfigurację.
    paths::migrate_legacy_config();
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
        "run" | "start" | "record" => {
            if args.dry_run {
                print_plan(&cfg)
            } else if already_running(&cfg, &args) {
                0
            } else {
                session::run(cfg)
            }
        }
        "save" | "clip" => save_command(&cfg, &args),
        "status" => {
            if args.json {
                simple_command(&cfg, "STATUSJSON")
            } else {
                simple_command(&cfg, "STATUS")
            }
        }
        "stop" | "quit" => simple_command(&cfg, "STOP"),
        "restart" => simple_command(&cfg, "RESTART"),
        "doctor" | "check" | "diagnose" => doctor(&cfg),
        "report" | "zglos" | "raport" => report_command(&cfg, &args),
        "bench" | "benchmark" => {
            if args.matrix {
                bench::matrix(&cfg, args.seconds.unwrap_or(5.0))
            } else {
                bench::run(&cfg, args.seconds.unwrap_or(15.0))
            }
        }
        "clips" | "list" | "library" => clips_command(&cfg, &args),
        "browse" | "tui" | "przegladaj" | "browser" => tui::browse(&cfg),
        "trim" | "cut" => trim_command(&cfg, &args),
        "gif" => gif_command(&cfg, &args),
        "ffmpeg" | "pobierz-ffmpeg" => ffmpeg_command(&args),
        "poster" | "okladka" | "cover" => poster_command(&cfg, &args),
        "rm" | "remove" | "delete" => rm_command(&cfg, &args),
        "rename" | "mv" | "title" => rename_command(&cfg, &args),
        "setup" | "wizard" => {
            let path = args
                .config
                .clone()
                .unwrap_or_else(|| std::path::PathBuf::from("medal.toml"));
            setup::run(&cfg, &path, args.force)
        }
        "open" | "show" | "play" => open_command(&cfg, &args),
        "audio" | "audio-devices" | "devices" => audio_command(&cfg),
        "autostart" => autostart_command(&args),
        "tray" | "ikona" | "tray-icon" => tray_command(&cfg, &args),
        "desktop" | "okno" | "gui" => desktop_command(),
        "overlay" | "nakladka" | "powiadomienie" => overlay_command(&cfg, &args),
        "share" | "udostepnij" | "link" => share_command(&cfg, &args),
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

/// Drugi bufor na tym samym porcie to podwójne kodowanie i walka o port —
/// dlatego `medal run` kończy się od razu, gdy bufor już odpowiada.
/// `--force` pozwala wystartować mimo to (np. po zawieszeniu starego procesu).
fn already_running(cfg: &Config, args: &cli::Args) -> bool {
    if args.force {
        return false;
    }
    let line = format!("PING {}", cfg.control_token);
    if crate::ipc::request(cfg.control_port, &line).is_ok() {
        println!(
            "medal: bufor już działa na porcie {} — nic nie uruchamiam (--force wymusza drugi).",
            cfg.control_port
        );
        return true;
    }
    false
}

fn apply_overrides(cfg: &mut Config, args: &cli::Args) {
    if let Some(dir) = &args.output {
        cfg.output_dir = dir.clone();
    }
    if let Some(v) = args.mic_volume {
        cfg.mic_volume = v;
    }
    if let Some(v) = args.game_volume {
        cfg.game_volume = v;
    }
    if let Some(v) = args.cursor {
        cfg.draw_cursor = v;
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
    if let Some(v) = args.codec.clone() {
        cfg.codec = v;
    }
    if args.ten_bit {
        cfg.ten_bit = true;
    }
    if let Some(v) = args.audio.clone() {
        cfg.audio_device = v;
        cfg.audio_enabled = true;
    }
    if let Some(v) = args.mic.clone() {
        cfg.mic_device = v;
        cfg.audio_enabled = true;
    }
    if args.no_audio {
        cfg.audio_enabled = false;
    }
    if args.separate_audio {
        cfg.audio_separate = true;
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
            let title = parts.get(4).copied().unwrap_or("");
            println!("zapisano: {}", path);
            if !title.is_empty() {
                println!("  tytul: {}", title);
            }
            println!(
                "  {:.1}s, {}, {} ms",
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

/// `medal run --dry-run`: dokladnie to polecenie polecialoby do FFmpeg.
fn print_plan(cfg: &Config) -> i32 {
    let ff = match ffmpeg::Ffmpeg::detect(cfg) {
        Ok(ff) => ff,
        Err(e) => {
            eprintln!("medal: {}", e);
            return 2;
        }
    };
    let plan = match ffmpeg::build_plan(cfg, &ff, None, None) {
        Ok(plan) => plan,
        Err(e) => {
            eprintln!("medal: {}", e);
            return 1;
        }
    };
    println!("medal {} — plan bez uruchamiania", env!("CARGO_PKG_VERSION"));
    println!("[plan] pipeline : {}", plan.summary);
    println!(
        "[plan] enkoder  : {} | zrodlo: {} | audio: {}",
        plan.encoder.codec(),
        plan.backend.label(),
        if plan.audio { "tak" } else { "nie" }
    );
    if let Some(helper) = &plan.helper {
        println!("[plan] helper   : {}", helper);
    }
    println!("[plan] ffmpeg   : {}", shell_join(&plan.args));
    println!("[plan] (wklej to do zgloszenia, jesli pipeline nie startuje)");
    0
}

/// Skleja argumenty w linie do skopiowania (cytuje to, co ma spacje).
fn shell_join(args: &[String]) -> String {
    let mut out = String::new();
    for arg in args {
        if !out.is_empty() {
            out.push(' ');
        }
        // Cudzyslow tylko tam, gdzie naprawde trzeba (spacja albo pusty argument).
        // Backslash nie wymaga cytowania: w cmd jest zwyklym znakiem, a sciezki
        // z bashem trafiaja tu rzadko — wtedy i tak warto wkleic recznie.
        let needs_quotes = arg.is_empty() || arg.chars().any(|ch| ch.is_whitespace() || ch == '"');
        if needs_quotes {
            out.push('"');
            for ch in arg.chars() {
                if ch == '"' || ch == '\\' {
                    out.push('\\');
                }
                out.push(ch);
            }
            out.push('"');
        } else {
            out.push_str(arg);
        }
    }
    out
}

fn report_command(cfg: &Config, args: &cli::Args) -> i32 {
    // `medal report -` pisze na stdout, `medal report plik.txt` do pliku.
    let destination = args
        .save_as
        .clone()
        .or_else(|| args.positional.first().map(std::path::PathBuf::from));
    report::run(cfg, destination, args.bench)
}

/// `medal share [klip|latest]` — wysyła klip do Storage i wypisuje link.
fn share_command(cfg: &Config, args: &cli::Args) -> i32 {
    let request = args
        .positional
        .first()
        .map(|text| text.as_str())
        .unwrap_or("latest");
    let clip = match share::resolve_clip(cfg, request) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("[medal] {}", error);
            return 2;
        }
    };
    if !upload::configured(cfg) {
        eprintln!("[medal] {}", upload::missing_help());
        return 2;
    }
    println!(
        "[medal] wysylam {} ({}) do {}",
        clip.display(),
        fsutil::human_bytes(std::fs::metadata(&clip).map(|m| m.len()).unwrap_or(0)),
        cfg.upload_url.trim()
    );
    let mut last_percent = 0u64;
    let mut progress = |done: u64, total: u64| {
        let percent = if total > 0 { done * 100 / total } else { 100 };
        if percent >= last_percent + 10 || done >= total {
            println!("[medal] wyslano {}%", percent);
            last_percent = percent;
        }
    };
    match upload::upload(cfg, &clip, &mut progress) {
        Ok(shared) => {
            if let Err(error) = upload::remember_link(&clip, &shared) {
                eprintln!("[medal] {}", error);
            }
            if args.json {
                println!(
                    "{{\"url\": \"{}\", \"object\": \"{}\", \"bytes\": {}}}",
                    shared.url, shared.object, shared.bytes
                );
            } else {
                println!("[medal] link: {}", shared.url);
                overlay::notify(
                    overlay::Kind::Saved,
                    "Klip w chmurze",
                    shared.url.clone(),
                );
            }
            if args.force || args.open {
                let _ = share::open_path(std::path::Path::new(&shared.url));
            }
            0
        }
        Err(error) => {
            eprintln!("[medal] {}", error);
            2
        }
    }
}

/// `medal overlay` — pokazuje powiadomienie nakładki i czeka, aż zniknie.
///
/// Służy do sprawdzenia wyglądu bez gry (`--kind saved` itd.) i jako test
/// w CI, że warstwowe okno nakładki naprawdę powstaje na Windows.
fn overlay_command(cfg: &Config, args: &cli::Args) -> i32 {
    let kind = args
        .kind
        .as_deref()
        .map(overlay::Kind::parse)
        .unwrap_or(overlay::Kind::Info);
    let title = args
        .title
        .clone()
        .unwrap_or_else(|| String::from("Podgląd nakładki"));
    let detail = args
        .detail
        .clone()
        .unwrap_or_else(|| String::from("Tak wygląda powiadomienie nad grą"));
    let seconds = args.seconds.unwrap_or(3.0).clamp(1.0, 15.0) as f32;
    let corner = args
        .corner
        .clone()
        .unwrap_or_else(|| cfg.overlay_corner.clone());
    overlay::configure(true, &corner, seconds);
    println!(
        "[medal] nakladka: rog {}, {:.1}s, rodzaj {}",
        corner,
        seconds,
        kind.as_str()
    );
    if overlay::show_and_wait(kind, &title, &detail, seconds) {
        println!("[medal] nakladka pokazana i zamknieta");
        0
    } else {
        eprintln!("[medal] nie udalo sie pokazac nakladki (brak sesji graficznej?)");
        2
    }
}

/// `medal desktop` — uruchamia aplikację okienkową leżącą obok CLI.
///
/// Instalator stawia oba pliki w jednym katalogu; ścieżka jest liczona od
/// katalogu `exe`, więc działa niezależnie od tego, skąd wywołano polecenie.
fn desktop_command() -> i32 {
    let name = if cfg!(windows) {
        "medal-desktop.exe"
    } else {
        "medal-desktop"
    };
    let candidate = paths::exe_dir().join(name);
    if !candidate.is_file() {
        eprintln!(
            "medal: nie znaleziono {} — aplikacja okienkowa jest w paczce desktopowej (Windows).",
            candidate.display()
        );
        return 2;
    }
    match std::process::Command::new(&candidate).spawn() {
        Ok(child) => {
            println!("medal: uruchomiono okno medal (pid {})", child.id());
            0
        }
        Err(e) => {
            eprintln!("medal: nie mozna uruchomic {}: {}", candidate.display(), e);
            1
        }
    }
}

fn tray_command(cfg: &Config, args: &cli::Args) -> i32 {
    // Demon dostaje ten sam plik konfiguracji, ktory wczytal tray — inaczej
    // uruchomiony z ikony `medal run` czytalby medal.toml z innego katalogu.
    let path = args.config.clone().or_else(|| {
        let candidate = std::path::PathBuf::from("medal.toml");
        if candidate.exists() {
            Some(candidate)
        } else {
            None
        }
    });
    tray::run(cfg, path)
}

fn autostart_command(args: &cli::Args) -> i32 {
    let request = args.positional.first().map(|s| s.as_str()).unwrap_or("status");
    let mode = match autostart::Mode::parse(request) {
        Some(mode) => mode,
        None => {
            eprintln!("medal: nieznany tryb „{}” (on | off | status)", request);
            return 2;
        }
    };
    match autostart::apply(mode, args.tray) {
        Ok(message) => {
            println!("{}", message);
            0
        }
        Err(e) => {
            eprintln!("medal: {}", e);
            1
        }
    }
}

fn clips_command(cfg: &Config, args: &cli::Args) -> i32 {
    if args.json {
        println!("{}", share::clips_json(cfg));
        return 0;
    }
    let clips = share::list_clips(cfg);
    if clips.is_empty() {
        println!("brak klipow w {}", cfg.output_dir.display());
        return 0;
    }
    println!("klipy w {} ({}):", cfg.output_dir.display(), clips.len());
    for (index, clip) in clips.iter().enumerate() {
        let duration = if clip.seconds > 0.0 {
            format!("{:.1}s", clip.seconds)
        } else {
            String::from("  ?")
        };
        let game = if clip.game.is_empty() {
            String::new()
        } else {
            format!("  [{}]", clip.game)
        };
        println!(
            "  {:>2}. {}  {:>6}  {:>9}  {}{}",
            index + 1,
            clip.created,
            duration,
            fsutil::human_bytes(clip.bytes),
            clip.title,
            game
        );
    }
    0
}

fn trim_command(cfg: &Config, args: &cli::Args) -> i32 {
    let request = args
        .positional
        .first()
        .cloned()
        .unwrap_or_else(|| String::from("last"));
    let source = match share::resolve_clip(cfg, &request) {
        Ok(path) => path,
        Err(e) => {
            eprintln!("medal: {}", e);
            return 1;
        }
    };
    let ff = match ffmpeg::Ffmpeg::detect(cfg) {
        Ok(ff) => ff,
        Err(e) => {
            eprintln!("medal: {}", e);
            return 2;
        }
    };
    let from = args.from.unwrap_or(0.0);
    let to = args.to.unwrap_or(0.0);
    let audio = match args.audio_mode.as_deref().unwrap_or("").to_ascii_lowercase().as_str() {
        "game" | "gra" => share::AudioMode::GameOnly,
        "mic" | "mikrofon" => share::AudioMode::MicOnly,
        "mute" | "none" | "off" => share::AudioMode::Mute,
        _ => {
            if args.no_audio {
                share::AudioMode::Mute
            } else {
                share::AudioMode::All
            }
        }
    };
    let opts = share::TrimOptions {
        precise: args.speed.is_some() || args.remove_middle || args.caption.is_some(),
        audio,
        volume_pct: args.volume.unwrap_or(100).clamp(0, 300),
        caption: args.caption.clone().unwrap_or_default(),
        caption_top: args.caption_top,
    };
    let speed = args.speed.unwrap_or(1.0).clamp(0.25, 4.0);
    match share::edit_clip(
        &ff,
        &cfg,
        &source,
        from,
        to,
        args.title.as_deref(),
        &opts,
        speed,
        args.remove_middle,
    ) {
        Ok(path) => {
            println!("przycieto: {}", path.display());
            0
        }
        Err(e) => {
            eprintln!("medal: {}", e);
            1
        }
    }
}

/// `medal ffmpeg` — gdzie jest FFmpeg i skąd go pobrać (diagnostyka wsparcia).
fn ffmpeg_command(args: &cli::Args) -> i32 {
    match ffmpeg::discover() {
        Some(path) => {
            println!("ffmpeg: {}", path.display());
            if !args.force {
                return 0;
            }
        }
        None => println!("ffmpeg: nie znaleziono lokalnie"),
    }
    match ffmpeg_fetch::asset_url() {
        Ok(url) => {
            println!("pobierz: {url}");
            0
        }
        Err(error) => {
            eprintln!("medal: {error}");
            1
        }
    }
}

fn gif_command(cfg: &Config, args: &cli::Args) -> i32 {
    let request = args
        .positional
        .first()
        .cloned()
        .unwrap_or_else(|| String::from("last"));
    let source = match share::resolve_clip(cfg, &request) {
        Ok(path) => path,
        Err(e) => {
            eprintln!("medal: {}", e);
            return 1;
        }
    };
    let ff = match ffmpeg::Ffmpeg::detect(cfg) {
        Ok(ff) => ff,
        Err(e) => {
            eprintln!("medal: {}", e);
            return 2;
        }
    };
    let from = args.from.unwrap_or(0.0);
    let fps = args.fps.unwrap_or(15);
    let width = args.width.unwrap_or(480);
    match share::export_gif(&ff, &source, from, args.to, fps, width) {
        Ok(path) => {
            println!("gif: {}", path.display());
            0
        }
        Err(e) => {
            eprintln!("medal: {}", e);
            1
        }
    }
}

fn poster_command(cfg: &Config, args: &cli::Args) -> i32 {
    let request = args
        .positional
        .first()
        .cloned()
        .unwrap_or_else(|| String::from("last"));
    let source = match share::resolve_clip(cfg, &request) {
        Ok(path) => path,
        Err(e) => {
            eprintln!("medal: {}", e);
            return 1;
        }
    };
    let ff = match ffmpeg::Ffmpeg::detect(cfg) {
        Ok(ff) => ff,
        Err(e) => {
            eprintln!("medal: {}", e);
            return 2;
        }
    };
    let at = args.at.or(args.from).unwrap_or(1.0);
    match share::set_poster(&ff, &source, at) {
        Ok(path) => {
            println!("okladka: {}", path.display());
            0
        }
        Err(e) => {
            eprintln!("medal: {}", e);
            1
        }
    }
}

fn rm_command(cfg: &Config, args: &cli::Args) -> i32 {
    let request = args
        .positional
        .first()
        .cloned()
        .unwrap_or_else(|| String::from("last"));
    let path = match share::resolve_clip(cfg, &request) {
        Ok(path) => path,
        Err(e) => {
            eprintln!("medal: {}", e);
            return 1;
        }
    };
    match share::remove_clip(&path) {
        Ok(()) => {
            println!("usunieto: {}", path.display());
            0
        }
        Err(e) => {
            eprintln!("medal: {}", e);
            1
        }
    }
}

fn rename_command(cfg: &Config, args: &cli::Args) -> i32 {
    let request = args
        .positional
        .first()
        .cloned()
        .unwrap_or_else(|| String::from("last"));
    let title = match &args.title {
        Some(title) => title.clone(),
        None => args.positional.iter().skip(1).cloned().collect::<Vec<String>>().join(" "),
    };
    if title.trim().is_empty() {
        eprintln!("medal: podaj nowa nazwe, np. `medal rename 1 \"ace 1v5\"`");
        return 2;
    }
    let path = match share::resolve_clip(cfg, &request) {
        Ok(path) => path,
        Err(e) => {
            eprintln!("medal: {}", e);
            return 1;
        }
    };
    match share::rename_clip(&path, &title) {
        Ok(path) => {
            println!("zmieniono nazwe: {}", path.display());
            0
        }
        Err(e) => {
            eprintln!("medal: {}", e);
            1
        }
    }
}

fn open_command(cfg: &Config, args: &cli::Args) -> i32 {
    let clips = share::list_clips(cfg);
    if clips.is_empty() {
        eprintln!("medal: brak klipow w {}", cfg.output_dir.display());
        return 1;
    }
    let request = args
        .positional
        .first()
        .cloned()
        .or_else(|| args.seconds.map(|value| format!("{}", value as usize)))
        .unwrap_or_default();
    let index = match share::parse_index(&request, clips.len()) {
        Some(index) => index,
        None => {
            let label = if request.is_empty() {
                "?"
            } else {
                request.as_str()
            };
            eprintln!("medal: nie ma klipu „{}” (1..{})", label, clips.len());
            return 1;
        }
    };
    let path = clips[index].path.clone();
    println!("otwieram: {}", path.display());
    match share::open_path(&path) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("medal: {}", e);
            1
        }
    }
}

fn audio_command(cfg: &Config) -> i32 {
    let ff = match ffmpeg::Ffmpeg::detect(cfg) {
        Ok(ff) => ff,
        Err(e) => {
            eprintln!("medal: {}", e);
            return 2;
        }
    };
    let devices = audio::devices(&ff);
    let selection = audio::resolve(cfg, &ff);

    println!("urzadzenia audio wykryte przez FFmpeg: {}", devices.len());
    if devices.is_empty() {
        println!("  (zadne — sprawdz sterowniki, PulseAudio/PipeWire, ew. ffmpeg -list_devices)");
    }
    for device in &devices {
        let chosen = selection.system.as_deref() == Some(device.name.as_str())
            || selection.mic.as_deref() == Some(device.name.as_str());
        println!(
            "  {} {:<9} {}",
            if chosen { "*" } else { " " },
            device.kind.label(),
            device.display
        );
        if device.display != device.name {
            println!("      nazwa dla ffmpeg: {}", device.name);
        }
    }
    if cfg!(all(unix, not(target_os = "macos"))) {
        println!();
        println!("  FFmpeg rozumie tez @DEFAULT_MONITOR@ (petla systemowa) i @DEFAULT_SOURCE@ (mikrofon).");
    }
    println!();
    println!(
        "konfiguracja: audio.device = \"{}\", mic_device = \"{}\"",
        cfg.audio_device, cfg.mic_device
    );
    println!("wybor: {}", selection.describe());
    if selection.inputs() == 0 {
        println!("  dzwiek jest wylaczony — ustaw audio.device = \"auto\" albo podaj nazwe z listy");
    }
    0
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
        "  kursor        : {}",
        if cfg.draw_cursor {
            "w nagraniu"
        } else {
            "ukryty (draw_mouse = false)"
        }
    );
    if cfg.fps > 120 {
        println!(
            "  uwaga         : fps = {} — enkoder dostaje {:.1}x wiecej klatek niz przy 60 fps;",
            cfg.fps,
            cfg.fps as f64 / 60.0
        );
        println!("                  jesli klipy sa za ciezkie, ustaw fps = 60 (bufor sie nie zmieni)");
    }
    if (cfg.game_volume - 1.0).abs() > 0.005 || (cfg.mic_volume - 1.0).abs() > 0.005 {
        println!(
            "  balans audio  : gra {:.2} / mikrofon {:.2}",
            cfg.game_volume, cfg.mic_volume
        );
    }
    println!(
        "  bufor         : {:.0}s, szacowany RAM {}",
        cfg.buffer_seconds,
        fsutil::human_bytes(cfg.estimated_buffer_bytes())
    );
    println!(
        "  kodek         : {} ({})",
        ffmpeg::Codec::from_config(cfg).label(),
        if cfg.ten_bit { "10-bit" } else { "8-bit" }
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

    println!("\n  enkodery wideo (wg listy FFmpeg; wybor ponizej jest testowany realnie):");
    for (codec, label) in [
        ("h264_nvenc", "NVENC H.264 (NVIDIA)"),
        ("hevc_nvenc", "NVENC HEVC (NVIDIA)"),
        ("av1_nvenc", "NVENC AV1 (NVIDIA RTX 40+)"),
        ("h264_amf", "AMF H.264 (AMD)"),
        ("hevc_amf", "AMF HEVC (AMD)"),
        ("av1_amf", "AMF AV1 (AMD RDNA3+)"),
        ("h264_qsv", "QuickSync H.264 (Intel)"),
        ("hevc_qsv", "QuickSync HEVC (Intel)"),
        ("av1_qsv", "QuickSync AV1 (Intel Arc)"),
        ("h264_vaapi", "VA-API H.264 (Linux)"),
        ("hevc_vaapi", "VA-API HEVC (Linux)"),
        ("av1_vaapi", "VA-API AV1 (Linux)"),
        ("h264_videotoolbox", "VideoToolbox (macOS)"),
        ("libx264", "x264 (CPU, awaryjnie)"),
        ("libx265", "x265 (CPU)"),
        ("libsvtav1", "SVT-AV1 (CPU)"),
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
        ("scale_cuda", "filter"),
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
        println!(
            "    {:<20} {}  ({})",
            name,
            if ok { "[ok]" } else { "[--]" },
            kind
        );
    }

    match ffmpeg::resolve_encoder(cfg, &ff) {
        Ok(kind) => println!(
            "\n  wybrany enkoder: {} ({}) — test 1 klatki: OK",
            kind.codec(),
            kind.label()
        ),
        Err(e) => println!("\n  wybrany enkoder: BLAD — {}", e),
    }
    match ffmpeg::resolve_backend(cfg, &ff) {
        Ok(backend) => println!("  wybrane zrodlo : {}", backend.label()),
        Err(e) => println!("  wybrane zrodlo : BLAD — {}", e),
    }

    println!("\n  audio:");
    if !cfg.audio_enabled {
        println!("    wylaczone (audio.enabled = false)");
    } else {
        let devices = audio::devices(&ff);
        let selection = audio::resolve(cfg, &ff);
        println!("    urzadzen wykrytych: {}", devices.len());
        for device in &devices {
            println!("      {:<9} {}", device.kind.label(), device.display);
        }
        println!("    wybor: {}", selection.describe());
        if selection.inputs() == 0 {
            println!("    UWAGA: dzwiek bedzie pusty — uruchom `medal audio` po nazwy");
        }
    }

    if !cfg.input_pipe.trim().is_empty() {
        println!("\n  zrodlo potokowe (input_pipe): {}", cfg.input_pipe);
        println!(
            "    format {}x{} @ {} fps, piksele {}",
            cfg.width, cfg.height, cfg.fps, cfg.pipe_format
        );
    }

    let session_type = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
    let wayland = session_type.eq_ignore_ascii_case("wayland")
        || std::env::var_os("WAYLAND_DISPLAY").is_some();
    if wayland {
        println!("\n  Wayland: x11grab dziala tylko przez XWayland.");
        println!("    helpery w PATH:");
        for helper in ["wf-recorder", "wl-screenrec", "gst-launch-1.0"] {
            println!(
                "      {:<16} {}",
                helper,
                if ffmpeg::find_binary(helper).is_some() {
                    "[ok]"
                } else {
                    "[--]"
                }
            );
        }
        let wf = ffmpeg::find_binary("wf-recorder").is_some();
        let gst = ffmpeg::find_binary("gst-launch-1.0").is_some();
        if wf {
            println!("    gotowa konfiguracja (caly ekran przez wf-recorder):");
            println!("      [capture]");
            println!("      capture_backend = \"pipe\"");
            println!("      width = 1920      # rozdzielczosc Twojego ekranu");
            println!("      height = 1080");
            println!("      fps = 60");
            println!("      input_pipe = \"wf-recorder -c rawvideo -f -\"");
            println!("    (jesli obraz jest przeklamany, zmien pipe_format = \"nv12\")");
        }
        if gst {
            println!("    alternatywa przez PipeWire (portal/gnome-shell, bez wf-recorder):");
            println!("      input_pipe = \"gst-launch-1.0 -q pipewiresrc ! videoconvert ! video/x-raw,format=BGRA ! fdsink fd=1\"");
            println!("      pipe_format = \"bgra\"");
        }
        if !wf && !gst {
            println!("    zainstaluj `wf-recorder` (wlroots) albo `gstreamer1.0-pipewire` i uzyj capture.input_pipe");
        }
        println!("    szczegoly i warianty: docs/WAYLAND.md");
        println!("    alternatywy: capture_backend = \"kmsgrab\" (DRM, wymaga uprawnien do /dev/dri)");
        if std::path::Path::new("/usr/libexec/xdg-desktop-portal").exists()
            || std::path::Path::new("/usr/lib/xdg-desktop-portal").exists()
        {
            println!("    portal xdg-desktop-portal jest w systemie, ale natywny backend to nadal");
            println!("    roadmapa (D-Bus + PipeWire) — dzis najblizej celu jest pipewiresrc w input_pipe");
        }
    }

    println!("\n  udostepnianie:");
    if cfg.thumbnail {
        println!("    miniatura JPEG: tak");
    }
    if cfg.share_webhook.trim().is_empty() {
        println!("    webhook: brak (share.webhook)");
    } else {
        println!("    webhook: ustawiony");
    }
    if cfg.share_hook.trim().is_empty() {
        println!("    hook: brak (share.hook)");
    } else {
        println!("    hook: {}", cfg.share_hook);
    }
    if cfg.game_detect {
        println!("    nazwa klipu z okna gry: tak");
    }

    if !cfg.profiles.is_empty() {
        println!("\n  profile gier (dopasowanie po nazwie procesu):");
        for profile in &cfg.profiles {
            println!("    {:<24} {}", profile.process, profile.describe());
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_join_quotes_only_what_needs_it() {
        let args: Vec<String> = vec![
            String::from("-hide_banner"),
            String::from("-i"),
            String::from("ddagrab=framerate=60:output_idx=0"),
            String::from("tytul z spacja"),
            String::from(r"c:\temp\clip.mp4"),
            String::from(r"c:\Program Files\medal\clip.mp4"),
            String::new(),
        ];
        let joined = shell_join(&args);
        assert!(joined.starts_with("-hide_banner -i ddagrab="));
        assert!(joined.contains(r#""tytul z spacja""#));
        // Sciezka bez spacji zostaje bez cudzyslowu (czytelniejsza do wklejenia).
        assert!(joined.contains(r" c:\temp\clip.mp4 "));
        // Spacja -> cudzyslow + podwojone backslashe.
        assert!(joined.contains(r#""c:\\Program Files\\medal\\clip.mp4""#));
        // Pusty argument musi zostac widoczny.
        assert!(joined.ends_with(" \"\""));
    }
}
