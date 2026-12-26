//! Prace w tle dla interfejsu: odczyt stanu silnika, klipy, zapis, sterowanie,
//! aktualizacje, logi.
//!
//! Zasada: **wątek UI nigdy nie czeka**. Każda operacja idzie na osobny wątek,
//! a wynik wraca przez kolejkę i `PostMessage(WM_APP_EVENT)`. Dzięki temu okno
//! nie zamarza, gdy FFmpeg nie odpowiada albo sieć nie działa.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::ChildStdout;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::config::Config;
use crate::paths;
use crate::share;
use crate::update::{self, CheckOutcome, Release, UpdateError};

use super::win32::{self, Hwnd};

/// Drugi komunikat aplikacji: „w kolejce są nowe wyniki”.
pub const WM_APP_EVENT: u32 = win32::WM_APP + 7;

#[derive(Clone, Debug, Default)]
pub struct StatusInfo {
    pub span_ms: u64,
    pub ring_bytes: u64,
    pub saves: u64,
    pub fps: f64,
    pub speed: f64,
    pub bitrate_kbps: u64,
    pub encoded_ms: u64,
    pub fragments: u64,
    pub encoder: String,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub config_path: PathBuf,
    /// Bieżąca konfiguracja silnika (`medal.toml`) — profile gier, hotkey, jakość.
    pub engine: Config,
    pub config_error: Option<String>,
    pub running: bool,
    pub status: Option<StatusInfo>,
    pub status_error: Option<String>,
    pub clips: Vec<share::ClipEntry>,
    /// Klipy w koszu („Ostatnio usunięte”).
    pub trash: Vec<share::ClipEntry>,
    /// Dzieje publikacji (linki do wklejenia z historią).
    pub publications: Vec<crate::upload::Publication>,
    pub buffer_seconds: f64,
    pub output_dir: PathBuf,
    pub encoder: String,
    pub codec: String,
    pub fps: u32,
    pub hotkey: String,
    pub cli_available: bool,
    /// Gra w fokusie (tytuł okna) — pasek nagrywania pokazuje ją jak Medal.
    pub game: Option<String>,
    pub control_port: u16,
    pub control_token: String,
}

impl Default for Snapshot {
    fn default() -> Self {
        Snapshot {
            config_path: paths::engine_config_file(),
            engine: Config::default(),
            config_error: None,
            running: false,
            status: None,
            status_error: None,
            clips: Vec::new(),
            trash: Vec::new(),
            publications: Vec::new(),
            buffer_seconds: 30.0,
            output_dir: paths::data_dir().join("clips"),
            encoder: "auto".to_string(),
            codec: "h264".to_string(),
            fps: 60,
            hotkey: "F8".to_string(),
            cli_available: false,
            game: None,
            control_port: 42_173,
            control_token: String::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct SavedClip {
    pub path: PathBuf,
    pub seconds: f64,
    pub bytes: u64,
    pub elapsed_ms: u64,
    pub title: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

#[derive(Debug)]
pub enum Event {
    Snapshot(Box<Snapshot>),
    Provider(String),
    Saved(Result<SavedClip, String>),
    Control(Result<String, String>),
    Update(Result<CheckOutcome, UpdateError>),
    Progress { done: u64, total: Option<u64> },
    Downloaded(Result<(PathBuf, Release), UpdateError>),
    Logs(Vec<String>, Option<String>),
    Toast(String, ToastKind),
    /// Klip wysłany do chmury — link gotowy do wklejenia.
    Shared(String),
    /// Prośba o odświeżenie stanu (np. po weryfikacji startu silnika).
    RefreshRequest,
    /// Trwały problem do pokazania w oknie (`None` = problem rozwiązany).
    Problem(Option<String>),
    /// Pasek klatek podglądu dla karty klipu jest gotowy.
    Storyboard(PathBuf),
    /// Kolejna klatka odtwarzanego klipu (RGB24).
    PlayerFrame {
        generation: u64,
        path: PathBuf,
        position: f64,
        frame: super::player::Frame,
    },
    /// Strumień klatek dobiegł końca.
    PlayerEnded {
        generation: u64,
        path: PathBuf,
    },
}

pub struct Bus {
    queue: Mutex<Vec<Event>>,
    hwnd: AtomicIsize,
}

impl Bus {
    pub fn new() -> Arc<Bus> {
        Arc::new(Bus {
            queue: Mutex::new(Vec::new()),
            hwnd: AtomicIsize::new(0),
        })
    }

    pub fn attach(&self, hwnd: Hwnd) {
        self.hwnd.store(hwnd as isize, Ordering::SeqCst);
    }

    pub fn detach(&self) {
        self.hwnd.store(0, Ordering::SeqCst);
    }

    pub fn post(&self, event: Event) {
        if let Ok(mut queue) = self.queue.lock() {
            // Kolejka nie może rosnąć bez końca, gdy okno jest zniszczone.
            if queue.len() > 512 {
                queue.remove(0);
            }
            queue.push(event);
        }
        let hwnd = self.hwnd.load(Ordering::SeqCst);
        if hwnd != 0 {
            unsafe {
                win32::PostMessageW(hwnd as Hwnd, WM_APP_EVENT, 0, 0);
            }
        }
    }

    pub fn drain(&self) -> Vec<Event> {
        match self.queue.lock() {
            Ok(mut queue) => std::mem::take(&mut *queue),
            Err(_) => Vec::new(),
        }
    }
}

fn spawn<F>(work: F)
where
    F: FnOnce() + Send + 'static,
{
    let builder = std::thread::Builder::new().name("medal-job".to_string());
    if builder.spawn(work).is_err() {
        crate::logging::log_error("ui", "nie udało się uruchomić wątku zadania");
    }
}

/// Ładuje konfigurację silnika; brak pliku to nie błąd (używane są wartości domyślne).
pub fn load_config() -> (PathBuf, Result<Config, String>) {
    let path = paths::engine_config_file();
    if !path.exists() {
        return (path, Ok(Config::default()));
    }
    let result = Config::load(&path);
    (path, result)
}

/// Zmienia `medal.toml` (profil gry, hotkey, jakość) i zapisuje go od razu.
///
/// Plik jest mały, więc robimy to w wątku UI — użytkownik klika i widzi efekt
/// natychmiast. Błąd wraca jako tekst, bez paniki.
pub fn edit_engine_config<F>(edit: F) -> Result<Config, String>
where
    F: FnOnce(&mut Config),
{
    let (path, loaded) = load_config();
    let mut cfg = loaded?;
    edit(&mut cfg);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("nie moge utworzyc {}: {e}", dir.display()))?;
    }
    std::fs::write(&path, cfg.to_toml())
        .map_err(|e| format!("nie moge zapisac {}: {e}", path.display()))?;
    crate::logging::log_info("engine", &format!("konfiguracja zapisana: {}", path.display()));
    Ok(cfg)
}

fn control_line(cfg: &Config, command: &str) -> String {
    let token = if cfg.control_token.is_empty() {
        "-".to_string()
    } else {
        cfg.control_token.clone()
    };
    format!("{command} {token}")
}

fn parse_status_json(text: &str) -> Result<StatusInfo, String> {
    let start = text.find('{').ok_or_else(|| "brak JSON w odpowiedzi".to_string())?;
    let end = text.rfind('}').ok_or_else(|| "niepełny JSON w odpowiedzi".to_string())?;
    let value = update::json::parse(&text[start..=end]).map_err(|error| error.to_string())?;
    let num = |key: &str| value.get(key).and_then(|v| v.as_f64()).unwrap_or(0.0);
    let encoder = value.get("encoder");
    Ok(StatusInfo {
        span_ms: num("buffer_span_ms") as u64,
        ring_bytes: num("ring_bytes") as u64,
        saves: num("saves") as u64,
        fragments: num("fragments") as u64,
        fps: encoder.and_then(|v| v.get("fps")).and_then(|v| v.as_f64()).unwrap_or(0.0),
        speed: encoder
            .and_then(|v| v.get("speed"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0),
        bitrate_kbps: encoder
            .and_then(|v| v.get("bitrate_kbps"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as u64,
        encoder: value
            .get("pipeline")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        encoded_ms: num("encoded_ms") as u64,
    })
}

/// Zbiera cały stan: konfigurację, status demona i listę klipów.
pub fn collect_snapshot() -> Snapshot {
    let (config_path, loaded) = load_config();
    let mut snapshot = Snapshot {
        config_path: config_path.clone(),
        cli_available: paths::cli_exe().is_some(),
        ..Snapshot::default()
    };
    match loaded {
        Ok(cfg) => {
            snapshot.engine = cfg.clone();
            snapshot.buffer_seconds = cfg.buffer_seconds;
            snapshot.output_dir = cfg.output_dir.clone();
            snapshot.encoder = cfg.encoder.clone();
            snapshot.codec = cfg.codec.clone();
            snapshot.fps = cfg.fps;
            snapshot.hotkey = cfg.hotkey.clone();
            snapshot.control_port = cfg.control_port;
            snapshot.control_token = cfg.control_token.clone();
            snapshot.clips = share::list_clips(&cfg);
            snapshot.trash = share::list_trash(&cfg);
            snapshot.publications = crate::upload::list_publications(&cfg);
            // O żywotności silnika decyduje PING, a statystyki są dodatkiem.
            // Wcześniej błąd parsowania STATUSJSON pokazywał „Bufor nie działa”
            // mimo działającego procesu — teraz to tylko brak statystyk.
            let ping = crate::ipc::request(cfg.control_port, &control_line(&cfg, "PING")).is_ok();
            match crate::ipc::request(cfg.control_port, &control_line(&cfg, "STATUSJSON")) {
                Ok(reply) => {
                    if reply.starts_with("ERR") {
                        snapshot.running = ping;
                        snapshot.status_error =
                            Some(reply.trim_start_matches("ERR ").to_string());
                    } else {
                        match parse_status_json(&reply) {
                            Ok(status) => {
                                snapshot.running = true;
                                snapshot.status = Some(status);
                            }
                            Err(error) => {
                                snapshot.running = ping;
                                snapshot.status_error = Some(error);
                            }
                        }
                    }
                }
                Err(error) => {
                    snapshot.running = ping;
                    if !ping {
                        snapshot.status_error = Some(error);
                    }
                }
            }
        }
        Err(error) => {
            snapshot.config_error = Some(error);
            snapshot.clips = share::list_clips(&Config::default());
            snapshot.trash = share::list_trash(&Config::default());
            snapshot.publications = crate::upload::list_publications(&Config::default());
        }
    }
    snapshot.game = crate::game::foreground_title();
    snapshot
}

pub fn refresh(bus: &Arc<Bus>) {
    let bus = Arc::clone(bus);
    spawn(move || {
        let snapshot = collect_snapshot();
        bus.post(Event::Snapshot(Box::new(snapshot)));
    });
}

pub fn refresh_provider(bus: &Arc<Bus>) {
    let bus = Arc::clone(bus);
    spawn(move || {
        let (_, loaded) = load_config();
        let text = match loaded {
            Ok(cfg) => match crate::ffmpeg::Ffmpeg::detect(&cfg) {
                Ok(ffmpeg) => ffmpeg.version.clone(),
                Err(error) => format!("brak FFmpeg: {error}"),
            },
            Err(error) => format!("błąd konfiguracji: {error}"),
        };
        bus.post(Event::Provider(text));
    });
}

/// `medal run` uruchomiony bez okna konsoli, z wyjściem do pliku logu.
/// Upewnia się, że FFmpeg jest dostępny. Jeśli konfiguracja nie zna ścieżki,
/// ale plik jest w typowym miejscu instalacji, zapisujemy ją sami (samonaprawa).
fn ensure_ffmpeg(cfg: &mut Config) -> Result<(), String> {
    if crate::ffmpeg::Ffmpeg::detect(cfg).is_ok() {
        return Ok(());
    }
    if let Some(found) = crate::ffmpeg::discover() {
        let path = found.display().to_string();
        match edit_engine_config(|config| config.ffmpeg_path = path.clone()) {
            Ok(updated) => {
                crate::logging::log_info(
                    "engine",
                    &format!("wykryto FFmpeg i zapisano ścieżkę: {path}"),
                );
                *cfg = updated;
            }
            Err(error) => crate::logging::log_warn("engine", &error),
        }
    }
    crate::ffmpeg::Ffmpeg::detect(cfg).map(|_| ())
}

/// Sprawdzenie środowiska przy starcie okna: brak FFmpeg od razu widać na
/// stronie Start, zanim użytkownik kliknie „Uruchom bufor”.
pub fn check_environment(bus: &Arc<Bus>) {
    let bus = Arc::clone(bus);
    spawn(move || {
        let (_, loaded) = load_config();
        let mut cfg = loaded.unwrap_or_default();
        match ensure_ffmpeg(&mut cfg) {
            Ok(()) => bus.post(Event::Problem(None)),
            Err(reason) => bus.post(Event::Problem(Some(format!(
                "Bufor nie może nagrywać, bo nie ma FFmpeg. {reason}"
            )))),
        }
    });
}

pub fn start_engine(bus: &Arc<Bus>) {
    let bus = Arc::clone(bus);
    spawn(move || {
        let (config_path, loaded) = load_config();
        let mut cfg = match loaded {
            Ok(cfg) => cfg,
            Err(error) => {
                bus.post(Event::Control(Err(error)));
                return;
            }
        };
        // Samonaprawa + czytelny komunikat, gdy nie ma czym nagrywać.
        if let Err(reason) = ensure_ffmpeg(&mut cfg) {
            crate::logging::log_error("engine", &format!("brak FFmpeg: {reason}"));
            bus.post(Event::Problem(Some(format!(
                "Bufor nie może nagrywać, bo nie ma FFmpeg. {reason}"
            ))));
            bus.post(Event::Control(Err(String::from(
                "Brak FFmpeg — zainstaluj go przyciskiem „Zainstaluj FFmpeg”.",
            ))));
            return;
        }
        if crate::ipc::request(cfg.control_port, &control_line(&cfg, "PING")).is_ok() {
            bus.post(Event::Control(Ok(
                "Bufor już działa — nic nie trzeba robić.".to_string(),
            )));
            return;
        }
        // Bez pliku konfiguracji `medal run --config ...` konczy sie bledem,
        // wiec przy pierwszym uruchomieniu zapisujemy wartosci domyslne.
        if !config_path.exists() {
            if let Some(dir) = config_path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            match std::fs::write(&config_path, Config::default().to_toml()) {
                Ok(()) => crate::logging::log_info(
                    "engine",
                    &format!("utworzono domyslna konfiguracje {}", config_path.display()),
                ),
                Err(error) => crate::logging::log_warn(
                    "engine",
                    &format!("nie mozna zapisac {}: {error}", config_path.display()),
                ),
            }
        }
        let Some(cli) = paths::cli_exe() else {
            bus.post(Event::Control(Err(
                "Nie znaleziono silnika (medal.exe) obok aplikacji — bufor nie wystartuje. Zainstaluj ponownie."
                    .to_string(),
            )));
            return;
        };
        let log_path = paths::logs_dir().join("medal-engine.log");
        if let Some(dir) = log_path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let output = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path);
        let mut command = std::process::Command::new(&cli);
        command
            .arg("run")
            .arg("--config")
            .arg(&config_path)
            .stdin(std::process::Stdio::null());
        match output {
            Ok(file) => {
                let clone = file.try_clone();
                command.stdout(std::process::Stdio::from(file));
                if let Ok(clone) = clone {
                    command.stderr(std::process::Stdio::from(clone));
                }
            }
            Err(_) => {
                command.stdout(std::process::Stdio::null());
                command.stderr(std::process::Stdio::null());
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
        }
        match command.spawn() {
            Ok(child) => {
                crate::logging::log_info(
                    "engine",
                    &format!("uruchomiono bufor (pid {}), log: {}", child.id(), log_path.display()),
                );
                let pid = child.id();
                // Silnik może od razu paść (brak FFmpeg, zajęty enkoder, zły
                // config). Sprawdzamy PING przez ~4 s i pokazujemy ostatnie
                // linie logu silnika, zamiast milczącego „Bufor zatrzymany”.
                let mut alive = false;
                for _ in 0..20 {
                    if crate::ipc::request(cfg.control_port, &control_line(&cfg, "PING")).is_ok() {
                        alive = true;
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
                if alive {
                    bus.post(Event::Problem(None));
                    bus.post(Event::Control(Ok(format!(
                        "Bufor działa (pid {pid}). Klip zapiszesz klawiszem {}.",
                        cfg.hotkey
                    ))));
                } else {
                    let reason = engine_log_tail(&log_path, 4);
                    crate::logging::log_error(
                        "engine",
                        &format!("bufor nie wystartował (pid {pid}): {reason}"),
                    );
                    bus.post(Event::Problem(Some(format!(
                        "Bufor nie wystartował: {reason}\nPełny log: {}",
                        log_path.display()
                    ))));
                    bus.post(Event::Control(Err(format!(
                        "Bufor nie wystartował: {reason}"
                    ))));
                }
                bus.post(Event::RefreshRequest);
            }
            Err(error) => bus.post(Event::Control(Err(format!(
                "Nie udało się uruchomić bufora: {error}"
            )))),
        }
    });
}

/// Ostatnie niepuste linie logu silnika — konkretny powód zamiast ogólnika.
fn engine_log_tail(path: &Path, count: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<&str> = text
        .lines()
        .rev()
        .filter(|line| !line.trim().is_empty())
        .take(count)
        .collect();
    lines.reverse();
    if lines.is_empty() {
        return String::from("brak wpisów w logu silnika.");
    }
    lines.join(" ")
}

/// Eksport wycinka do GIF-a w tle (paleta 256 kolorów, 15 kl./s, 480 px).
pub fn export_gif(bus: &Arc<Bus>, path: PathBuf, from: f64, to: f64) {
    let bus = Arc::clone(bus);
    spawn(move || {
        let (_, loaded) = load_config();
        let cfg = loaded.unwrap_or_default();
        let ffmpeg = match crate::ffmpeg::Ffmpeg::detect(&cfg) {
            Ok(ffmpeg) => ffmpeg,
            Err(error) => {
                bus.post(Event::Toast(error, ToastKind::Error));
                return;
            }
        };
        let end = if to > from { Some(to) } else { None };
        match crate::share::export_gif(&ffmpeg, &path, from, end, 15, 480) {
            Ok(out) => {
                let bytes = out.metadata().map(|meta| meta.len()).unwrap_or_default();
                bus.post(Event::Toast(
                    format!(
                        "GIF gotowy: {} ({})",
                        out.file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        crate::ui::app::human_bytes(bytes)
                    ),
                    ToastKind::Success,
                ));
                bus.post(Event::RefreshRequest);
            }
            Err(error) => bus.post(Event::Toast(error, ToastKind::Error)),
        }
    });
}

/// Ustawia klatkę okładki klipu (podmienia `plik.jpg` widoczny w bibliotece).
pub fn set_poster(bus: &Arc<Bus>, path: PathBuf, at: f64) {
    let bus = Arc::clone(bus);
    spawn(move || {
        let (_, loaded) = load_config();
        let cfg = loaded.unwrap_or_default();
        let ffmpeg = match crate::ffmpeg::Ffmpeg::detect(&cfg) {
            Ok(ffmpeg) => ffmpeg,
            Err(error) => {
                bus.post(Event::Toast(error, ToastKind::Error));
                return;
            }
        };
        match crate::share::set_poster(&ffmpeg, &path, at) {
            Ok(out) => {
                bus.post(Event::Toast(
                    format!("Okładka ustawiona ({:.1} s).", at),
                    ToastKind::Success,
                ));
                crate::logging::log_info("ui", &format!("okladka: {}", out.display()));
                bus.post(Event::RefreshRequest);
            }
            Err(error) => bus.post(Event::Toast(error, ToastKind::Error)),
        }
    });
}

/// Pobiera FFmpeg bezpośrednio z GitHub (ZIP + PowerShell Expand-Archive),
/// zapisuje ścieżkę w `medal.toml` i od razu uruchamia bufor.
pub fn fetch_ffmpeg(bus: &Arc<Bus>) {
    let bus = Arc::clone(bus);
    spawn(move || {
        bus.post(Event::Problem(Some(String::from(
            "Pobieram FFmpeg z GitHuba (ok. 100 MB)…",
        ))));
        let mut last_report = 0u64;
        let mut report = |done: u64, _total: Option<u64>| {
            // Kartę problemu odświeżamy co ~8 MB, żeby nie zalewać kolejki.
            let step = done / (8 * 1024 * 1024);
            if step != last_report {
                last_report = step;
                bus.post(Event::Problem(Some(format!(
                    "Pobieram FFmpeg z GitHuba… {} MB (ok. 100 MB całości)",
                    step * 8
                ))));
            }
        };
        let result = crate::ffmpeg_fetch::download_and_install(&mut report);
        match result {
            Ok(path) => {
                let text = path.display().to_string();
                crate::logging::log_info("engine", &format!("pobrano FFmpeg: {text}"));
                match edit_engine_config(|config| config.ffmpeg_path = text.clone()) {
                    Ok(_) => {
                        bus.post(Event::Problem(None));
                        bus.post(Event::Control(Ok(format!(
                            "FFmpeg gotowy ({text}) — uruchamiam bufor."
                        ))));
                        start_engine(&bus);
                    }
                    Err(error) => bus.post(Event::Problem(Some(format!(
                        "FFmpeg pobrany, ale nie udało się zapisać konfiguracji: {error}"
                    )))),
                }
            }
            Err(error) => {
                crate::logging::log_error("engine", &format!("pobranie FFmpeg: {error}"));
                bus.post(Event::Problem(Some(format!(
                    "Nie udało się pobrać FFmpeg: {error}. Możesz zainstalować ręcznie:                      ffmpeg.org/download.html i wpisać ścieżkę w Ustawieniach."
                ))));
            }
        }
    });
}

/// Instaluje FFmpeg przez `winget` (Windows 10/11 21H1+), a potem zapisuje
/// znalezioną ścieżkę w `medal.toml`. Jeden klik zamiast szukania ręcznego.
pub fn install_ffmpeg(bus: &Arc<Bus>) {
    let bus = Arc::clone(bus);
    spawn(move || {
        let Some(winget) = crate::ffmpeg::find_binary("winget") else {
            bus.post(Event::Problem(Some(String::from(
                "Nie ma `winget` na tym komputerze. Zainstaluj FFmpeg ręcznie:                  ffmpeg.org/download.html, a potem wpisz ścieżkę w Ustawieniach.",
            ))));
            return;
        };
        let mut command = std::process::Command::new(&winget);
        command.args([
            "install",
            "--id",
            "Gyan.FFmpeg",
            "-e",
            "--accept-source-agreements",
            "--accept-package-agreements",
            "--disable-interactivity",
        ]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        match command.output() {
            Ok(output) if output.status.success() => {
                crate::logging::log_info("engine", "winget zainstalowal FFmpeg");
                match crate::ffmpeg::discover() {
                    Some(found) => {
                        let path = found.display().to_string();
                        match edit_engine_config(|config| config.ffmpeg_path = path.clone()) {
                            Ok(_) => bus.post(Event::Control(Ok(format!(
                                "FFmpeg zainstalowany i zapisany: {path}"
                            )))),
                            Err(error) => bus.post(Event::Control(Err(error))),
                        }
                        bus.post(Event::Problem(None));
                    }
                    None => bus.post(Event::Problem(Some(String::from(
                        "winget zgłosił sukces, ale nie znalazłem ffmpeg.exe.                          Uruchom ponownie komputer i kliknij „Uruchom bufor”.",
                    )))),
                }
            }
            Ok(output) => {
                let err = String::from_utf8_lossy(&output.stderr);
                let short: String = err.trim().chars().take(240).collect();
                bus.post(Event::Problem(Some(format!(
                    "winget nie zainstalował FFmpeg: {short}"
                ))));
            }
            Err(error) => bus.post(Event::Problem(Some(format!(
                "Nie udało się uruchomić winget: {error}"
            )))),
        }
        bus.post(Event::RefreshRequest);
    });
}

pub fn stop_engine(bus: &Arc<Bus>) {
    let bus = Arc::clone(bus);
    spawn(move || {
        let (_, loaded) = load_config();
        let cfg = match loaded {
            Ok(cfg) => cfg,
            Err(error) => {
                bus.post(Event::Control(Err(error)));
                return;
            }
        };
        match crate::ipc::request(cfg.control_port, &control_line(&cfg, "STOP")) {
            Ok(reply) if !reply.starts_with("ERR") => {
                bus.post(Event::Control(Ok("Bufor zatrzymany.".to_string())))
            }
            Ok(reply) => bus.post(Event::Control(Err(reply))),
            Err(error) => bus.post(Event::Control(Ok(format!(
                "Bufor nie działał ({error})."
            )))),
        }
    });
}

pub fn save_clip(bus: &Arc<Bus>) {
    save_clip_seconds(bus, None);
}

/// Zapis klipu z bufora; `seconds` pozwala wybrać krótszy kawałek jednym kliknięciem.
pub fn save_clip_seconds(bus: &Arc<Bus>, seconds: Option<f64>) {
    let bus = Arc::clone(bus);
    spawn(move || {
        let (_, loaded) = load_config();
        let cfg = match loaded {
            Ok(cfg) => cfg,
            Err(error) => {
                bus.post(Event::Saved(Err(error)));
                return;
            }
        };
        let seconds = seconds
            .unwrap_or(cfg.buffer_seconds)
            .clamp(1.0, cfg.buffer_seconds.max(1.0));
        let line = format!("SAVE {} {:.1} klip", control_line(&cfg, "").trim(), seconds);
        let reply = crate::ipc::request(cfg.control_port, &line);
        match reply {
            Ok(reply) if reply.starts_with("OK ") => {
                let rest = &reply[3..];
                let mut parts = rest.split('|');
                let path = parts.next().unwrap_or("").to_string();
                let seconds = parts.next().unwrap_or("0").parse::<f64>().unwrap_or(0.0);
                let bytes = parts.next().unwrap_or("0").parse::<u64>().unwrap_or(0);
                let elapsed_ms = parts.next().unwrap_or("0").parse::<u64>().unwrap_or(0);
                let title = parts.next().unwrap_or("klip").to_string();
                let saved = SavedClip {
                    path: PathBuf::from(path),
                    seconds,
                    bytes,
                    elapsed_ms,
                    title,
                };
                crate::logging::log_info("clip", &format!("zapisano {}", saved.path.display()));
                bus.post(Event::Saved(Ok(saved)));
            }
            Ok(reply) => bus.post(Event::Saved(Err(format!(
                "Silnik nie zapisał klipu: {}. Uruchom bufor (Start bufora).",
                reply.trim_start_matches("ERR ").trim()
            )))),
            Err(error) => bus.post(Event::Saved(Err(format!(
                "Bufor nie odpowiada ({error}). Włącz go przyciskiem „Uruchom bufor”."
            )))),
        }
    });
}

pub fn check_updates(bus: &Arc<Bus>, source: String) {
    let bus = Arc::clone(bus);
    spawn(move || {
        crate::logging::log_info("update", &format!("sprawdzam {source}"));
        let result = update::check(&source);
        match &result {
            Ok(CheckOutcome::UpToDate) => {
                crate::logging::log_info("update", "najnowsza wersja")
            }
            Ok(CheckOutcome::Newer(release)) => crate::logging::log_info(
                "update",
                &format!("dostępna wersja {}", release.version),
            ),
            Err(error) => crate::logging::log_warn("update", &error.message()),
        }
        bus.post(Event::Update(result));
    });
}

pub fn download_update(bus: &Arc<Bus>, release: Release) {
    let bus = Arc::clone(bus);
    spawn(move || {
        let Some(url) = release.download_url.clone() else {
            bus.post(Event::Downloaded(Err(UpdateError::Parse(
                "wydanie nie podaje adresu instalatora".to_string(),
            ))));
            return;
        };
        let target = update::installer_path(&release.version, Some(&url));
        crate::logging::log_info(
            "update",
            &format!("pobieram {} → {}", url, target.display()),
        );
        let progress_bus = Arc::clone(&bus);
        let total = release.size;
        let mut last_post = 0u64;
        let mut progress = |done: u64, _total: Option<u64>| {
            // Nie zalewamy kolejki UI: aktualizacja co 64 KiB.
            if done.saturating_sub(last_post) >= 64 * 1024 {
                last_post = done;
                progress_bus.post(Event::Progress { done, total });
            }
        };
        match update::download(&url, &target, release.sha256.as_deref(), &mut progress) {
            Ok(written) => {
                bus.post(Event::Progress {
                    done: written,
                    total: Some(written),
                });
                crate::logging::log_info("update", &format!("pobrano {} B", written));
                // Przy cichej aktualizacji pobieramy też silnik (medal.exe),
                // żeby okno i bufor zawsze były z tej samej wersji.
                if let Some(cli_url) = release.cli_url.clone() {
                    let cli_target = update::installer_path(&release.version, Some(&cli_url));
                    if let Err(error) = update::download(
                        &cli_url,
                        &cli_target,
                        release.cli_sha256.as_deref(),
                        &mut |_, _| {},
                    ) {
                        crate::logging::log_error("update", &error.message());
                        bus.post(Event::Downloaded(Err(error)));
                        return;
                    }
                }
                bus.post(Event::Downloaded(Ok((target, release))));
            }
            Err(error) => {
                crate::logging::log_error("update", &error.message());
                bus.post(Event::Downloaded(Err(error)));
            }
        }
    });
}

/// Uruchamia instalator (EXE lub MSI) i zamyka aplikację po potwierdzeniu.
pub fn run_installer(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("brak pliku instalatora: {}", path.display()));
    }
    let mut command = if path
        .extension()
        .map(|ext| ext.to_string_lossy().eq_ignore_ascii_case("msi"))
        .unwrap_or(false)
    {
        let mut cmd = std::process::Command::new("msiexec");
        cmd.arg("/i").arg(path);
        cmd
    } else {
        std::process::Command::new(path)
    };
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("nie można uruchomić instalatora: {error}"))
}

/// Cicha podmiana plików aplikacji bez instalatora: osobny, odłączony helper
/// czeka na zamknięcie bieżącego procesu, kopiuje nowy `medal-desktop.exe`
/// (i `medal.exe`, jeśli pobrano) oraz uruchamia aplikację ponownie.
#[cfg(windows)]
pub fn apply_update_silently(downloaded: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let current = std::env::current_exe()
        .map_err(|error| format!("nie mogę odnaleźć bieżącego pliku: {error}"))?;
    let dir = current
        .parent()
        .ok_or_else(|| String::from("brak katalogu aplikacji"))?;
    let cli_target = dir.join("medal.exe");
    let cli_downloaded = downloaded.with_file_name("medal.exe");
    let quote = |path: &Path| path.to_string_lossy().replace('\'', "''");
    let pid = std::process::id();
    let script = format!(
        "try {{ Wait-Process -Id {pid} -ErrorAction SilentlyContinue }} catch {{}}; \
         Start-Sleep -Milliseconds 400; \
         Copy-Item -LiteralPath '{new}' -Destination '{exe}' -Force -ErrorAction Stop; \
         if (Test-Path -LiteralPath '{cli_new}') {{ Copy-Item -LiteralPath '{cli_new}' -Destination '{cli_exe}' -Force }}; \
         Remove-Item -LiteralPath '{new}' -Force -ErrorAction SilentlyContinue; \
         Start-Process -FilePath '{exe}'",
        new = quote(downloaded),
        exe = quote(&current),
        cli_new = quote(&cli_downloaded),
        cli_exe = quote(&cli_target),
    );
    let mut command = std::process::Command::new("powershell.exe");
    command.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        &script,
    ]);
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    command.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("nie mogę uruchomić cichej aktualizacji: {error}"))
}

#[cfg(not(windows))]
pub fn apply_update_silently(_downloaded: &Path) -> Result<(), String> {
    Err(String::from("cicha aktualizacja jest tylko na Windows"))
}

/// Wysyła klip do Storage (Supabase) w tle; wynik wraca jako [`Event::Shared`].
pub fn share_clip(bus: &Arc<Bus>, path: PathBuf) {
    let bus = Arc::clone(bus);
    spawn(move || {
        let (_, loaded) = load_config();
        let cfg = match loaded {
            Ok(cfg) => cfg,
            Err(error) => {
                bus.post(Event::Toast(error, ToastKind::Error));
                return;
            }
        };
        if !crate::upload::configured(&cfg) {
            bus.post(Event::Toast(crate::upload::missing_help(), ToastKind::Error));
            return;
        }
        bus.post(Event::Toast(
            String::from("Wysyłam klip do chmury…"),
            ToastKind::Info,
        ));
        let mut last = 0u64;
        let mut progress = |done: u64, total: u64| {
            let percent = if total > 0 { done * 100 / total } else { 100 };
            if percent >= last.saturating_add(5) || done >= total {
                last = percent;
                bus.post(Event::Progress {
                    done,
                    total: Some(total),
                });
            }
        };
        match crate::upload::upload(&cfg, &path, &mut progress) {
            Ok(shared) => {
                if let Err(error) = crate::upload::remember_link(&path, &shared) {
                    crate::logging::log_warn("share", &error);
                }
                if let Err(error) = crate::upload::record_publication(&cfg, &path, &shared) {
                    crate::logging::log_warn("share", &error);
                }
                bus.post(Event::Shared(shared.url));
            }
            Err(error) => bus.post(Event::Toast(error, ToastKind::Error)),
        }
    });
}

/// Przycina / edytuje klip w tle (`medal trim` bez uruchamiania procesu — wprost z biblioteki).
pub fn trim_clip(
    bus: &Arc<Bus>,
    path: PathBuf,
    original: f64,
    from: f64,
    to: f64,
    title: String,
    opts: crate::share::TrimOptions,
    speed: f64,
    remove: bool,
) {
    let bus = Arc::clone(bus);
    spawn(move || {
        let (_, loaded) = load_config();
        let cfg = loaded.unwrap_or_default();
        let ffmpeg = match crate::ffmpeg::Ffmpeg::detect(&cfg) {
            Ok(ffmpeg) => ffmpeg,
            Err(error) => {
                bus.post(Event::Toast(error, ToastKind::Error));
                return;
            }
        };
        let title = if title.trim().is_empty() {
            None
        } else {
            Some(title.trim())
        };
        match crate::share::edit_clip(&ffmpeg, &cfg, &path, from, to, title, &opts, speed, remove) {
            Ok(out) => {
                let bytes = out.metadata().map(|meta| meta.len()).unwrap_or_default();
                let kept = if to > from {
                    to - from
                } else {
                    (original - from).max(0.0)
                };
                let seconds = if remove {
                    (original - kept).max(0.0)
                } else {
                    kept / speed.abs().max(0.25)
                };
                bus.post(Event::Saved(Ok(SavedClip {
                    path: out,
                    seconds,
                    bytes,
                    elapsed_ms: 0,
                    title: String::from("przycięty klip"),
                })));
            }
            Err(error) => bus.post(Event::Toast(error, ToastKind::Error)),
        }
    });
}

/// Generuje w tle pasek 8 klatek do osi przycinania (`storyboards/*.jpg`).
/// Czyta klatki RGB24 z uruchomionego FFmpeg i przesyła je do okna.
/// `generation` pozwala oknu odrzucić spóźnione klatki po pauzie lub przewinięciu.
pub fn play_stream(
    bus: &Arc<Bus>,
    path: PathBuf,
    from: f64,
    generation: u64,
    mut stdout: Option<ChildStdout>,
) {
    use std::io::Read;
    let bus = Arc::clone(bus);
    spawn(move || {
        let mut index = 0u64;
        loop {
            let mut rgb = vec![0u8; super::player::FRAME_BYTES];
            match stdout.as_mut().and_then(|pipe| pipe.read_exact(&mut rgb).ok()) {
                Some(()) => {
                    bus.post(Event::PlayerFrame {
                        generation,
                        path: path.clone(),
                        position: from + index as f64 / super::player::FPS as f64,
                        frame: super::player::Frame {
                            width: super::player::FRAME_W,
                            height: super::player::FRAME_H,
                            rgb,
                        },
                    });
                    index += 1;
                }
                None => break,
            }
        }
        drop(stdout);
        if index == 0 {
            bus.post(Event::Toast(
                String::from("Nie udało się odtworzyć tego klipu."),
                ToastKind::Error,
            ));
        }
        bus.post(Event::PlayerEnded { generation, path });
    });
}

pub fn storyboard_clip(bus: &Arc<Bus>, path: PathBuf, seconds: f64) {
    if crate::share::storyboard_path(&path).is_file() {
        return;
    }
    let bus = Arc::clone(bus);
    spawn(move || {
        let (_, loaded) = load_config();
        let cfg = loaded.unwrap_or_default();
        let ffmpeg = match crate::ffmpeg::Ffmpeg::detect(&cfg) {
            Ok(ffmpeg) => ffmpeg,
            Err(_) => return,
        };
        if let Some(out) = crate::share::make_storyboard(&ffmpeg, &path, seconds) {
            bus.post(Event::Storyboard(out));
        }
    });
}

pub fn refresh_logs(bus: &Arc<Bus>) {
    let bus = Arc::clone(bus);
    spawn(move || {
        let path = paths::log_file();
        match crate::logging::tail(&path, 400) {
            Ok(lines) => bus.post(Event::Logs(lines, None)),
            Err(error) => bus.post(Event::Logs(Vec::new(), Some(error))),
        }
    });
}

/// Wersja ścieżki logu do wyświetlenia (bez sekretów).
pub fn log_path_display() -> String {
    paths::log_file().display().to_string()
}

/// Odczekanie w wątku tła (używane przez testy i opóźnione odświeżenia).
pub fn sleep_ms(millis: u64) {
    std::thread::sleep(Duration::from_millis(millis));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_daemon_status_json() {
        let text = r#"{"fragments":12,"samples":900,"bytes":123456,"ring_bytes":4096,"saves":2,"last_save_ms":0,"last_save_bytes":0,"restarts":0,"buffer_span_ms":30000,"encoder":{"fps":59.94,"speed":1.250,"bitrate_kbps":18000,"drop_frames":0,"dup_frames":0,"encoded_ms":1000},"pipeline":"h264_nvenc"}"#;
        let status = parse_status_json(text).expect("status");
        assert_eq!(status.span_ms, 30_000);
        assert_eq!(status.ring_bytes, 4096);
        assert_eq!(status.saves, 2);
        assert_eq!(status.fps, 59.94);
        assert_eq!(status.bitrate_kbps, 18_000);
        assert_eq!(status.encoder, "h264_nvenc");
    }

    #[test]
    fn parses_status_with_reply_prefix() {
        let status = parse_status_json("OK {\"ring_bytes\":1,\"encoder\":{\"fps\":30}}").expect("status");
        assert_eq!(status.ring_bytes, 1);
        assert_eq!(status.fps, 30.0);
    }

    #[test]
    fn bad_status_json_is_an_error() {
        assert!(parse_status_json("brak danych").is_err());
    }

    #[test]
    fn bus_collects_events_without_window() {
        let bus = Bus::new();
        bus.post(Event::Toast("test".to_string(), ToastKind::Info));
        bus.post(Event::Provider("ffmpeg".to_string()));
        assert_eq!(bus.drain().len(), 2);
        assert!(bus.drain().is_empty());
    }

    #[test]
    fn snapshot_defaults_are_sane() {
        let snapshot = Snapshot::default();
        assert!(snapshot.buffer_seconds > 0.0);
        assert!(snapshot.control_port > 0);
    }
}
