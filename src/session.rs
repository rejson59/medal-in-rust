//! The runtime: spawns FFmpeg, streams its fragmented MP4 output into the ring
//! buffer, and serves clip saves from the hotkey / control socket.

use crate::config::Config;
use crate::ffmpeg::{self, Backend, EncoderKind, Ffmpeg, Plan};
use crate::fsutil;
use crate::game;
use crate::hotkey;
use crate::ipc;
use crate::mp4::parse::{parse_moov, BoxStream, FragmentParser};
use crate::mp4::{write, Fragment, MediaInfo};
use crate::ring::ReplayRing;
use crate::share;
use crate::stats::Stats;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub struct Shared {
    pub cfg: Arc<Config>,
    pub ffmpeg: Arc<Ffmpeg>,
    pub ring: Mutex<ReplayRing>,
    pub info: Mutex<Option<MediaInfo>>,
    pub stats: Arc<Stats>,
    pub save_lock: Mutex<()>,
    pub last_error: Mutex<String>,
    pub pipeline: Mutex<String>,
    pub running: AtomicBool,
}

pub struct SaveResult {
    pub path: PathBuf,
    pub title: String,
    pub bytes: u64,
    pub seconds: f64,
    pub fragments: usize,
    pub elapsed_ms: u64,
    /// Lines reported by the `[share]` stage (thumbnail, hook, webhook...).
    pub messages: Vec<String>,
}

/// Łagodniejsze ustawienia, gdy enkoder nie nadąża z kodowaniem w czasie rzeczywistym.
/// Zmieniamy tylko FPS (nie niżej niż 30) i CQ/CRF (wyższa wartość = mniej bitów).
pub fn lighter_config(cfg: &Config) -> Config {
    let mut lighter = cfg.clone();
    if lighter.fps > 30 {
        lighter.fps = (lighter.fps * 4 / 5).max(30);
    }
    lighter.quality = (lighter.quality + 2).min(45);
    lighter
}

/// Plan dla danego poziomu odciążenia (0 = ustawienia bazowe + profil gry).
fn plan_for_degrade(
    cfg: &Config,
    ff: &Ffmpeg,
    active_profile: Option<&str>,
    level: u32,
) -> Option<Plan> {
    let mut tuned = cfg.clone();
    if let Some(active) = active_profile {
        if let Some(profile) = cfg.profile_for(active) {
            profile.apply(&mut tuned);
        }
    }
    for _ in 0..level {
        tuned = lighter_config(&tuned);
    }
    ffmpeg::build_plan(&tuned, ff, None, None).ok()
}

/// Telemetria `-progress` wskazuje na przeciążenie: dodatni, ale poniżej 1.15x.
/// `speed == 0.0` oznacza brak danych (start lub problem z odczytem), nie przeciążenie.
pub fn is_struggling(speed: f64) -> bool {
    speed > 0.0 && speed < 1.15
}

/// Snapshot the ring and write a clip. The ring lock is held only for pointer
/// clones, never during the disk write, so capture never stutters.
pub fn perform_save(shared: &Shared, seconds: f64, title: &str) -> Result<SaveResult, String> {
    let result = perform_save_quiet(shared, seconds, title);
    match &result {
        Ok(saved) => crate::overlay::notify_saved(&saved.title, None, saved.seconds),
        Err(error) => {
            let short: String = error.chars().take(90).collect();
            crate::overlay::notify_error(&short);
        }
    }
    result
}

/// Zapis bez powiadomienia na ekranie (nakładka jest wołana przez [`perform_save`]).
fn perform_save_quiet(shared: &Shared, seconds: f64, title: &str) -> Result<SaveResult, String> {
    let _guard = shared
        .save_lock
        .lock()
        .map_err(|_| String::from("wewnetrzny blad: blokada zapisu"))?;
    let started = Instant::now();

    // Kolejnosc blokad ring -> info jest wspolna z `reader_loop`, dzieki czemu
    // zapis widzi zawsze spójna parę (nagłówek, bufor) nawet przy restarcie.
    let (info, frags) = {
        let ring = shared
            .ring
            .lock()
            .map_err(|_| String::from("wewnetrzny blad: blokada bufora"))?;
        let frags = ring.snapshot(seconds);
        let guard = shared
            .info
            .lock()
            .map_err(|_| String::from("wewnetrzny blad: blokada informacji"))?;
        let info = guard
            .clone()
            .ok_or("enkoder jeszcze nie dostarczyl naglowka (poczekaj chwile)")?;
        (info, frags)
    };
    if frags.is_empty() {
        return Err(String::from(
            "bufor jest pusty — nagrywanie dopiero sie rozkreca",
        ));
    }

    let clip = write::assemble(&frags, &info, seconds)?;
    fsutil::ensure_dir(&shared.cfg.output_dir)
        .map_err(|e| format!("nie moge utworzyc katalogu klipow: {}", e))?;

    // "hotkey"/"clip" mean "the user did not name it": use the game window.
    let requested = title.trim();
    let anonymous = requested.is_empty()
        || requested.eq_ignore_ascii_case("hotkey")
        || requested.eq_ignore_ascii_case("clip");
    let game = if shared.cfg.game_detect {
        game::foreground_title()
    } else {
        None
    };
    let title = if anonymous {
        game.clone().unwrap_or_else(|| String::from("clip"))
    } else {
        requested.to_string()
    };

    let created = fsutil::unix_now();
    let stamp = fsutil::format_stamp(created, shared.cfg.tz_offset_minutes);
    let safe_title = fsutil::sanitize_title(&title);
    let prefix = shared.cfg.title_prefix.trim();
    let stem = if prefix.is_empty() {
        format!("{}_{}", stamp, safe_title)
    } else {
        format!("{}_{}_{}", prefix, stamp, safe_title)
    };
    let path = fsutil::unique_path(&shared.cfg.output_dir, &stem, "mp4");

    let bytes = write::write_clip(&clip, &path)
        .map_err(|e| format!("zapis klipu nie powiodl sie: {}", e))?;
    let seconds = clip.duration_secs();
    let elapsed_ms = started.elapsed().as_millis() as u64;

    let pipeline = match shared.pipeline.lock() {
        Ok(guard) => guard.clone(),
        Err(_) => String::new(),
    };
    let saved_clip = share::SavedClip {
        path: &path,
        title: &title,
        game: game.as_deref(),
        seconds,
        bytes,
        created_unix: created,
        pipeline: &pipeline,
    };
    let messages = share::after_save(&shared.cfg, &shared.ffmpeg, &saved_clip);
    for line in &messages {
        println!("[medal] {}", line);
    }

    shared.stats.saves.fetch_add(1, Ordering::Relaxed);
    shared
        .stats
        .last_save_ms
        .store(elapsed_ms, Ordering::Relaxed);
    shared
        .stats
        .last_save_bytes
        .store(bytes, Ordering::Relaxed);

    Ok(SaveResult {
        path,
        title,
        bytes,
        seconds,
        fragments: frags.len(),
        elapsed_ms,
        messages,
    })
}

fn record_error(shared: &Shared, message: &str) {
    if let Ok(mut slot) = shared.last_error.lock() {
        slot.clear();
        slot.push_str(message);
    }
    eprintln!("[medal] {}", message);
}

// ---------------------------------------------------------------------------
// stream pump (also used by `medal selftest`)
// ---------------------------------------------------------------------------

pub enum Event {
    Header(MediaInfo),
    Fragment(Fragment),
    Ignored,
    Eof,
}

/// Turns the FFmpeg byte stream into ready-to-store fragments.
pub struct Pump {
    parser: FragmentParser,
    info: Option<MediaInfo>,
}

impl Pump {
    pub fn new() -> Pump {
        Pump {
            parser: FragmentParser::new(),
            info: None,
        }
    }

    pub fn info(&self) -> Option<&MediaInfo> {
        self.info.as_ref()
    }

    pub fn step<R: Read>(&mut self, stream: &mut BoxStream<R>) -> Result<Event, String> {
        let head = match stream.next_box().map_err(|e| e.to_string())? {
            Some(head) => head,
            None => return Ok(Event::Eof),
        };
        match &head.typ {
            b"ftyp" | b"styp" | b"sidx" => {
                stream.skip_body(&head).map_err(|e| e.to_string())?;
                Ok(Event::Ignored)
            }
            b"moov" => {
                let body = stream.read_body(&head).map_err(|e| e.to_string())?;
                let info = parse_moov(&body)?;
                self.parser.rewind();
                self.info = Some(info.clone());
                Ok(Event::Header(info))
            }
            b"moof" => {
                let moof = stream.read_box_raw(&head).map_err(|e| e.to_string())?;
                let moof_len = moof.len();
                let mdat = match stream.next_box().map_err(|e| e.to_string())? {
                    Some(head) => head,
                    None => return Ok(Event::Eof),
                };
                if &mdat.typ != b"mdat" {
                    return Err(format!("oczekiwano `mdat`, otrzymano {:?}", mdat.typ));
                }
                let mut buf = moof;
                buf.extend_from_slice(&mdat.raw_header);
                stream
                    .read_body_into(&mdat, &mut buf)
                    .map_err(|e| e.to_string())?;
                let info = match self.info.clone() {
                    Some(info) => info,
                    None => return Err(String::from("fragment przed naglowkiem `moov`")),
                };
                let fragment = self.parser.parse(Arc::new(buf), moof_len, &info)?;
                Ok(Event::Fragment(fragment))
            }
            _ => {
                stream.skip_body(&head).map_err(|e| e.to_string())?;
                Ok(Event::Ignored)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// pipeline threads
// ---------------------------------------------------------------------------

fn reader_loop(shared: Arc<Shared>, stdout: std::process::ChildStdout) {
    let mut stream = BoxStream::new(BufReader::with_capacity(1 << 20, stdout));
    let mut pump = Pump::new();

    loop {
        match pump.step(&mut stream) {
            Ok(Event::Header(info)) => {
                let tracks = info.tracks.len();
                let audio = info
                    .audio()
                    .map(|t| format!(", audio {} Hz/{} kan.", t.sample_rate, t.channels))
                    .unwrap_or_default();
                // Podmiana nagłówka i wyczyszczenie pierścienia w jednej
                // sekcji krytycznej: stary bufor pozostaje ważny aż do tego
                // momentu, więc restart pipeline'u nie robi dziury w F8.
                if let Ok(mut ring) = shared.ring.lock() {
                    if let Ok(mut slot) = shared.info.lock() {
                        *slot = Some(info);
                        ring.clear();
                    }
                }
                println!(
                    "[medal] strumien gotowy: {} tor(y){} — bufor startuje",
                    tracks, audio
                );
            }
            Ok(Event::Fragment(fragment)) => {
                let bytes = fragment.bytes();
                let samples = fragment.samples.len() as u64;
                if let Ok(mut ring) = shared.ring.lock() {
                    ring.push(Arc::new(fragment));
                    let info = ring.info();
                    shared
                        .stats
                        .ring_bytes
                        .store(info.bytes, Ordering::Relaxed);
                    shared.stats.buffer_span_ms.store(
                        (info.span_secs * 1000.0).max(0.0) as u64,
                        Ordering::Relaxed,
                    );
                }
                shared.stats.add_fragment(bytes, samples);
            }
            Ok(Event::Ignored) => {}
            Ok(Event::Eof) => break,
            Err(e) => {
                record_error(&shared, &e);
                break;
            }
        }
    }

    shared.running.store(false, Ordering::SeqCst);
}

pub fn stderr_loop(stderr: std::process::ChildStderr, tail: Arc<Mutex<VecDeque<String>>>) {
    for line in BufReader::new(stderr).lines() {
        let line = match line {
            Ok(line) => line,
            Err(_) => break,
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        eprintln!("[ffmpeg] {}", trimmed);
        if let Ok(mut guard) = tail.lock() {
            if guard.len() >= 60 {
                guard.pop_front();
            }
            guard.push_back(trimmed.to_string());
        }
    }
}

struct Pipeline {
    child: Child,
    /// Helper process feeding raw frames into FFmpeg's stdin (Wayland etc.).
    helper: Option<Child>,
    reader: thread::JoinHandle<()>,
    stderr: thread::JoinHandle<()>,
    progress: Option<thread::JoinHandle<()>>,
    alive: Arc<AtomicBool>,
    tail: Arc<Mutex<VecDeque<String>>>,
}

fn spawn_helper(command: &str) -> Result<Child, String> {
    #[cfg(windows)]
    let mut builder = {
        let mut builder = Command::new("cmd");
        builder.args(["/C", command]);
        builder
    };
    #[cfg(not(windows))]
    let mut builder = {
        let mut builder = Command::new("sh");
        builder.args(["-c", command]);
        builder
    };
    builder
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("nie moge uruchomic helpera „{}”: {}", command, e))
}

impl Pipeline {
    fn start(ff: &Ffmpeg, plan: &Plan, shared: &Arc<Shared>) -> Result<Pipeline, String> {
        // `-progress` lands in a tiny file; the MP4 pipe stays untouched.
        let progress_path = crate::progress::progress_path();
        let _ = std::fs::remove_file(&progress_path);
        let mut args: Vec<String> = Vec::with_capacity(plan.args.len() + 2);
        args.push(String::from("-progress"));
        args.push(progress_path.display().to_string());
        args.extend(plan.args.iter().cloned());

        // Optional helper: its stdout is FFmpeg's stdin (`capture.input_pipe`).
        let mut helper: Option<Child> = None;
        let mut input = Stdio::null();
        if let Some(command) = plan.helper.as_deref() {
            if !command.trim().is_empty() {
                let mut child = spawn_helper(command)?;
                if let Some(helper_stderr) = child.stderr.take() {
                    thread::Builder::new()
                        .name(String::from("medal-helper-log"))
                        .spawn(move || {
                            for line in BufReader::new(helper_stderr).lines().map_while(Result::ok) {
                                let line = line.trim();
                                if !line.is_empty() {
                                    eprintln!("[helper] {}", line);
                                }
                            }
                        })
                        .ok();
                }
                let helper_stdout = child
                    .stdout
                    .take()
                    .ok_or_else(|| String::from("helper nie oddal stdout"))?;
                input = Stdio::from(helper_stdout);
                helper = Some(child);
                println!("[medal] zrodlo obrazu: {} (potok)", command);
            }
        }

        let mut child = Command::new(&ff.path)
            .args(&args)
            .stdin(input)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("nie mozna uruchomic FFmpeg: {}", e))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| String::from("FFmpeg nie oddal stdout"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| String::from("FFmpeg nie oddal stderr"))?;
        let tail = Arc::new(Mutex::new(VecDeque::new()));

        let shared_thread = Arc::clone(shared);
        let reader = thread::Builder::new()
            .name(String::from("medal-reader"))
            .spawn(move || reader_loop(shared_thread, stdout))
            .map_err(|e| format!("nie moge uruchomic watku czytajacego: {}", e))?;

        let tail_thread = Arc::clone(&tail);
        let stderr = thread::Builder::new()
            .name(String::from("medal-stderr"))
            .spawn(move || stderr_loop(stderr, tail_thread))
            .map_err(|e| format!("nie moge uruchomic watku logow: {}", e))?;

        let alive = Arc::new(AtomicBool::new(true));
        let progress = {
            let flag = Arc::clone(&alive);
            let stats = Arc::clone(&shared.stats);
            let path = progress_path.clone();
            thread::Builder::new()
                .name(String::from("medal-progress"))
                .spawn(move || {
                    while flag.load(Ordering::Relaxed) {
                        if let Some(telemetry) = crate::progress::read(&path) {
                            stats.set_telemetry(&telemetry);
                        }
                        thread::sleep(Duration::from_millis(400));
                    }
                    let _ = std::fs::remove_file(&path);
                })
                .ok()
        };

        Ok(Pipeline {
            child,
            helper,
            reader,
            stderr,
            progress,
            alive,
            tail,
        })
    }

    fn stop(mut self) -> Vec<String> {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(mut helper) = self.helper.take() {
            let _ = helper.kill();
            let _ = helper.wait();
        }
        self.alive.store(false, Ordering::Relaxed);
        let _ = self.reader.join();
        let _ = self.stderr.join();
        if let Some(progress) = self.progress.take() {
            let _ = progress.join();
        }
        match self.tail.lock() {
            Ok(guard) => guard.iter().cloned().collect(),
            Err(_) => Vec::new(),
        }
    }
}

fn fallback_plan(cfg: &Config, ff: &Ffmpeg, attempt: u32) -> Option<Plan> {
    let cpu_backend = if cfg!(windows) {
        Some(Backend::Gdigrab)
    } else if cfg!(target_os = "linux") {
        Some(Backend::X11Grab)
    } else {
        None
    };
    match attempt {
        1 => ffmpeg::build_plan(cfg, ff, Some(EncoderKind::X264), None).ok(),
        2 => ffmpeg::build_plan(cfg, ff, Some(EncoderKind::X264), cpu_backend).ok(),
        3 => {
            // Most likely culprit left: the audio device (unplugged headset,
            // stopped PulseAudio, dshow name mismatch).
            let mut silent = cfg.clone();
            silent.audio_enabled = false;
            ffmpeg::build_plan(&silent, ff, Some(EncoderKind::X264), cpu_backend).ok()
        }
        _ => None,
    }
}

pub fn run(cfg: Config) -> i32 {
    let cfg = Arc::new(cfg);
    let ff = match Ffmpeg::detect(&cfg) {
        Ok(ff) => ff,
        Err(e) => {
            eprintln!("[medal] {}", e);
            return 2;
        }
    };
    println!("[medal] {}", ff.version);
    println!("[medal] klipy: {}", cfg.output_dir.display());
    crate::overlay::configure(cfg.overlay_enabled, &cfg.overlay_corner, cfg.overlay_seconds);

    let stats = Arc::new(Stats::new());
    let shared = Arc::new(Shared {
        cfg: Arc::clone(&cfg),
        ffmpeg: Arc::new(ff.clone()),
        ring: Mutex::new(ReplayRing::new(
            cfg.buffer_seconds,
            cfg.max_buffer_mb.saturating_mul(1024 * 1024),
        )),
        info: Mutex::new(None),
        stats: Arc::clone(&stats),
        save_lock: Mutex::new(()),
        last_error: Mutex::new(String::new()),
        pipeline: Mutex::new(String::new()),
        running: AtomicBool::new(true),
    });

    if let Err(e) = fsutil::ensure_dir(&cfg.output_dir) {
        eprintln!(
            "[medal] nie moge utworzyc {}: {}",
            cfg.output_dir.display(),
            e
        );
    }

    let (tx, rx) = mpsc::channel::<ipc::Command>();
    // Never let the channel disconnect just because the control thread failed
    // to start: that would look like a `quit` command to the main loop.
    let _keepalive = tx.clone();
    if let Err(e) = ipc::serve(Arc::clone(&cfg), Arc::clone(&shared), tx) {
        eprintln!("[medal] {}", e);
        let token = if cfg.control_token.is_empty() {
            String::from("-")
        } else {
            cfg.control_token.clone()
        };
        match ipc::request(cfg.control_port, &format!("STATUS {}", token)) {
            Ok(reply) if reply.starts_with("medal") || reply.starts_with("OK") => {
                eprintln!(
                    "[medal] medal juz dziala — uzyj `medal save`, `medal status` albo `medal stop`.\n\
                     [medal] druga kopia tylko dublowalaby obciazenie enkodera."
                );
            }
            Ok(_) => eprintln!("[medal] port zajmuje inny program — zmien `control.port` w medal.toml"),
            Err(_) => eprintln!("[medal] port jest zajety, ale nie odpowiada po naszemu"),
        }
        return 3;
    }
    hotkey::spawn(Arc::clone(&cfg), Arc::clone(&shared));
    if cfg.auto_clip_enabled {
        crate::auto_clip::spawn(Arc::clone(&cfg), Arc::clone(&shared));
    }
    crate::signals::install();

    let mut plan = match ffmpeg::build_plan(&cfg, &ff, None, None) {
        Ok(plan) => plan,
        Err(e) => {
            eprintln!("[medal] {}", e);
            return 2;
        }
    };
    println!("[medal] hotkey: {} | `medal save` | `medal status` | `medal stop`", cfg.hotkey);
    println!(
        "[medal] bufor: {:.0}s, ~{} RAM (tylko skompresowane pakiety)",
        cfg.buffer_seconds,
        fsutil::human_bytes(cfg.estimated_buffer_bytes())
    );
    println!(
        "[medal] pipeline: {} (enkoder: {}, zrodlo: {}, audio: {})",
        plan.summary,
        plan.encoder.codec(),
        plan.backend.label(),
        if plan.audio { "tak" } else { "nie" }
    );

    let mut attempt = 0u32;
    let mut exit_code = 0;
    let mut slow_ticks = 0u32;
    let mut fast_ticks = 0u32;
    let mut degrade_level = 0u32;
    let mut last_degrade = Instant::now();
    // Which `[profiles]` entry is currently applied (kept until another matches).
    let mut active_profile: Option<String> = None;
    if !cfg.profiles.is_empty() {
        for profile in &cfg.profiles {
            println!(
                "[medal] profil „{}”: {}",
                profile.process,
                profile.describe()
            );
        }
    }

    loop {
        let mut pipeline = match Pipeline::start(&ff, &plan, &shared) {
            Ok(pipeline) => pipeline,
            Err(e) => {
                eprintln!("[medal] {}", e);
                exit_code = 2;
                break;
            }
        };
        shared.running.store(true, Ordering::SeqCst);
        stats.set_pipeline(&plan.summary);
        crate::overlay::notify_started(cfg.buffer_seconds);
        if let Ok(mut slot) = shared.pipeline.lock() {
            slot.clear();
            slot.push_str(&plan.summary);
        }

        let mut quit = false;
        let mut requested_restart = false;
        let mut degraded = false;
        let mut restored = false;
        let mut switch_to: Option<String> = None;
        let mut ticks: u32 = 0;
        let mut wait_for_game = false;
        loop {
            if crate::signals::interrupted() {
                quit = true;
                break;
            }
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(ipc::Command::Quit) => {
                    quit = true;
                    break;
                }
                Ok(ipc::Command::Restart) => {
                    requested_restart = true;
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    quit = true;
                    break;
                }
            }
            let dead = match pipeline.child.try_wait() {
                Ok(Some(_)) => true,
                Ok(None) => false,
                Err(_) => true,
            };
            if dead || !shared.running.load(Ordering::Relaxed) {
                break;
            }

            // Per-game profiles: every ~2 s look at the focused process.
            ticks = ticks.wrapping_add(1);
            if !cfg.profiles.is_empty() && ticks % 10 == 0 {
                let foreground = game::foreground_process();
                let matched = foreground
                    .as_deref()
                    .and_then(|process| cfg.profile_for(process));
                // auto-stop: aktywny profil chce, żeby bufor zatrzymał się sam,
                // gdy gra się wyłączy (fokalny proces już nie pasuje).
                if let Some(active) = active_profile.as_deref() {
                    if let Some(profile) = cfg.profiles.iter().find(|p| p.process == active) {
                        if profile.auto_stop == Some(true)
                            && matched.as_ref().map(|p| p.process.as_str()) != Some(active)
                        {
                            println!(
                                "[medal] gra „{}” z auto-stop zatrzymana — bufor oczekuje",
                                active
                            );
                            wait_for_game = true;
                            break;
                        }
                    }
                }
                if let Some(profile) = matched {
                    if active_profile.as_deref() != Some(profile.process.as_str()) {
                        switch_to = Some(profile.process.clone());
                        break;
                    }
                }
            }

            // Złoty środek: po 5 s przeciążenia (< 1.15x) obniżamy jakość,
            // a po 20 s wyraźnego zapasu (>= 1.6x) ją przywracamy. Histereza
            // zapobiega huśtawce między dwoma poziomami.
            if cfg.auto_restart && last_degrade.elapsed() >= Duration::from_secs(15) {
                let speed = stats.enc_speed_x1000.load(Ordering::Relaxed) as f64 / 1000.0;
                let encoded_ms = stats.encoded_ms.load(Ordering::Relaxed);
                if encoded_ms >= 5000 && is_struggling(speed) && degrade_level < 3 {
                    slow_ticks += 1;
                    fast_ticks = 0;
                    if slow_ticks >= 25 {
                        // 25 * 200 ms = 5 s ciągłego przeciążenia.
                        if let Some(next) = plan_for_degrade(
                            &cfg,
                            &ff,
                            active_profile.as_deref(),
                            degrade_level + 1,
                        ) {
                            println!(
                                "[medal] enkoder nie nadaza ({:.2}x) — lzejsze ustawienia: {}",
                                speed, next.summary
                            );
                            plan = next;
                            degraded = true;
                            degrade_level += 1;
                            slow_ticks = 0;
                            last_degrade = Instant::now();
                            break;
                        }
                    }
                } else if degrade_level > 0 && encoded_ms >= 5000 && speed >= 1.6 {
                    fast_ticks += 1;
                    slow_ticks = 0;
                    if fast_ticks >= 100 {
                        // 100 * 200 ms = 20 s zapasu.
                        if let Some(next) = plan_for_degrade(
                            &cfg,
                            &ff,
                            active_profile.as_deref(),
                            degrade_level - 1,
                        ) {
                            println!(
                                "[medal] enkoder ma zapas ({:.2}x) — przywracam jakosc: {}",
                                speed, next.summary
                            );
                            plan = next;
                            restored = true;
                            degrade_level -= 1;
                            fast_ticks = 0;
                            last_degrade = Instant::now();
                            break;
                        }
                    }
                } else {
                    slow_ticks = 0;
                    fast_ticks = 0;
                }
            }
        }

        let tail = pipeline.stop();
        if quit {
            break;
        }

        if wait_for_game {
            // OCZEKIWANIE: bufor nie nagrywa, dopóki nie uruchomiona gra z auto-start.
            // `wait_for_game` ustawiamy na false na pierwszym wyjściu z pętli,
            // a wartość jest odczytywana tuż po pętli — brak ostrzeżeń o marnowaniu.
            active_profile = None;
            let mut waited = 0u32;
            let mut stopped = false;
            while !crate::signals::interrupted() {
                match rx.recv_timeout(Duration::from_millis(500)) {
                    Ok(ipc::Command::Quit) => {
                        quit = true;
                        break;
                    }
                    Ok(ipc::Command::Restart) => {
                        stopped = true;
                    }
                    Err(_) => {}
                }
                if !stopped {
                    if let Some(process) = game::foreground_process() {
                        if let Some(profile) = cfg.profile_for(&process) {
                            if profile.auto_start == Some(true) {
                                println!(
                                    "[medal] gra „{}” z auto-start uruchomiona — zaczynam nagrywanie",
                                    profile.process
                                );
                                active_profile = Some(profile.process.clone());
                                stopped = true;
                            }
                        }
                    }
                }
                waited = waited.wrapping_add(1);
                if stopped || quit {
                    break;
                }
                if waited % 60 == 0 && waited > 0 {
                    println!("[medal] bufor czeka na grę z auto-start…");
                }
            }
            wait_for_game = !stopped;
            if quit {
                break;
            }
            if wait_for_game {
                continue;
            }
        }

        if let Some(process) = switch_to {
            active_profile = Some(process.clone());
            if let Some(profile) = cfg.profile_for(&process) {
                let mut tuned = (*cfg).clone();
                profile.apply(&mut tuned);
                match ffmpeg::build_plan(&tuned, &ff, None, None) {
                    Ok(next) => {
                        println!(
                            "[medal] profil „{}” ({}): {}",
                            process,
                            profile.describe(),
                            next.summary
                        );
                        plan = next;
                    }
                    Err(e) => eprintln!(
                        "[medal] profil „{}” nie wyszedl: {} — zostaje poprzedni pipeline",
                        process, e
                    ),
                }
            }
            // Bufor i nagłówek zostają ważne do chwili, gdy nowy strumień
            // dostarczy `moov` (podmiana atomowa w `reader_loop`).
            attempt = 0;
            slow_ticks = 0;
            fast_ticks = 0;
            last_degrade = Instant::now();
            continue;
        }

        if degraded {
            println!("[medal] restart z odciążonym enkoderem");
            continue;
        }

        if restored {
            println!("[medal] restart z przywróconą jakością");
            continue;
        }

        if requested_restart {
            // Manual `medal restart`: keep the configured encoder/quality.
            println!("[medal] restart na zadanie — ta sama konfiguracja");
            slow_ticks = 0;
            fast_ticks = 0;
            last_degrade = Instant::now();
            continue;
        }

        eprintln!("[medal] pipeline zatrzymany");
        if let Ok(err) = shared.last_error.lock() {
            if !err.is_empty() {
                eprintln!("[medal] ostatni blad: {}", err);
            }
        }
        for line in tail.iter().rev().take(10).rev() {
            eprintln!("[ffmpeg] {}", line);
        }
        stats.restarts.fetch_add(1, Ordering::Relaxed);

        if !cfg.auto_restart {
            exit_code = 1;
            break;
        }
        attempt += 1;
        match fallback_plan(&cfg, &ff, attempt) {
            Some(next) => {
                println!(
                    "[medal] restart z bezpieczniejszym ustawieniem: {}",
                    next.summary
                );
                plan = next;
            }
            None => {
                eprintln!(
                    "[medal] nie udalo sie uruchomic zadnego pipeline'u — uruchom `medal doctor`"
                );
                exit_code = 1;
                break;
            }
        }
    }

    crate::overlay::notify_stopped();
    println!("{}", stats.report());
    exit_code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn struggling_requires_measured_slow_speed() {
        assert!(!is_struggling(0.0)); // brak telemetrii
        assert!(!is_struggling(-1.0));
        assert!(is_struggling(0.95));
        assert!(is_struggling(1.14));
        assert!(!is_struggling(1.15));
        assert!(!is_struggling(2.0));
    }

    #[test]
    fn lighter_config_reduces_load_without_dropping_below_floor() {
        let cfg = Config {
            fps: 120,
            quality: 18,
            ..Config::default()
        };
        let once = lighter_config(&cfg);
        assert_eq!(once.fps, 96);
        assert_eq!(once.quality, 20);
        let twice = lighter_config(&once);
        assert_eq!(twice.fps, 76);
        assert_eq!(twice.quality, 22);

        let low = Config {
            fps: 30,
            quality: 44,
            ..Config::default()
        };
        let floored = lighter_config(&low);
        assert_eq!(floored.fps, 30);
        assert_eq!(floored.quality, 45);
    }
}
