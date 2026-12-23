//! Configuration: a tiny TOML-subset reader so the binary stays dependency free.
//! Supported syntax: `[section]`, `key = value`, `#` comments, strings in quotes,
//! integers, floats and booleans.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

/// Ustawienia dla jednej gry, dopasowywane po nazwie procesu.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameProfile {
    /// Fragment nazwy procesu, np. `cs2.exe` (porównanie bez wielkości liter).
    pub process: String,
    pub fps: Option<u32>,
    pub quality: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub codec: Option<String>,
    pub ten_bit: Option<bool>,
    /// Auto-start: bufor nagrywa sam, gdy uruchomiona jest ta gra.
    pub auto_start: Option<bool>,
    /// Auto-stop: bufor zatrzymuje się sam, gdy ta gra się wyłączy.
    pub auto_stop: Option<bool>,
}

impl GameProfile {
    /// `"cs2.exe" = "fps=120 quality=18 codec=hevc"` -> wpis profilu.
    pub fn parse(process: &str, spec: &str) -> Result<GameProfile, String> {
        let mut profile = GameProfile {
            process: unquote(process).trim().to_ascii_lowercase(),
            ..GameProfile::default()
        };
        if profile.process.is_empty() {
            return Err(String::from("profil bez nazwy procesu"));
        }
        // Wartosc bywa w cudzyslowach (`"fps=120 quality=18"`) — zdejmujemy je
        // przed dzieleniem, inaczej pierwszy token to `\"fps=120`.
        let spec = unquote(spec);
        let name = profile.process.clone();
        let number = |value: &str| -> Result<u32, String> {
            unquote(value).trim().parse().map_err(|_| {
                format!("profil „{}”: oczekiwano liczby, jest `{}`", name, value)
            })
        };
        for token in spec.split_whitespace() {
            let (key, value) = match token.split_once('=') {
                Some(pair) => pair,
                None => {
                    return Err(format!(
                        "profil „{}”: oczekiwano `klucz=wartosc`, jest `{}`",
                        name, token
                    ))
                }
            };
            match key.trim().to_ascii_lowercase().as_str() {
                "fps" => profile.fps = Some(number(value)?),
                "quality" | "cq" | "crf" => profile.quality = Some(number(value)?),
                "width" => profile.width = Some(number(value)?),
                "height" => profile.height = Some(number(value)?),
                "codec" => profile.codec = Some(unquote(value).trim().to_ascii_lowercase()),
                "ten_bit" | "10bit" => {
                    profile.ten_bit = Some(parse_bool(value).ok_or_else(|| {
                        format!("profil „{}”: oczekiwano true/false", name)
                    })?);
                }
                "auto" | "auto_start" => {
                    profile.auto_start = Some(parse_bool(value).ok_or_else(|| {
                        format!("profil „{}”: oczekiwano true/false", name)
                    })?);
                }
                "auto_stop" => {
                    profile.auto_stop = Some(parse_bool(value).ok_or_else(|| {
                        format!("profil „{}”: oczekiwano true/false", name)
                    })?);
                }
                other => {
                    return Err(format!(
                        "profil „{}”: nieznane ustawienie `{}`",
                        profile.process, other
                    ))
                }
            }
        }
        Ok(profile)
    }

    /// Nakłada profil na konfigurację sesji.
    pub fn apply(&self, cfg: &mut Config) {
        if let Some(fps) = self.fps {
            cfg.fps = fps;
        }
        if let Some(quality) = self.quality {
            cfg.quality = quality;
        }
        if let (Some(width), Some(height)) = (self.width, self.height) {
            cfg.width = width;
            cfg.height = height;
        }
        if let Some(codec) = &self.codec {
            cfg.codec = codec.clone();
        }
        if let Some(ten_bit) = self.ten_bit {
            cfg.ten_bit = ten_bit;
        }
    }

    pub fn describe(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if let Some(fps) = self.fps {
            parts.push(format!("{} fps", fps));
        }
        if let Some(quality) = self.quality {
            parts.push(format!("CQ {}", quality));
        }
        if let (Some(width), Some(height)) = (self.width, self.height) {
            parts.push(format!("{}x{}", width, height));
        }
        if let Some(codec) = &self.codec {
            parts.push(codec.clone());
        }
        if self.ten_bit == Some(true) {
            parts.push(String::from("10-bit"));
        }
        if self.auto_start == Some(true) {
            parts.push(String::from("auto-start"));
        }
        if self.auto_stop == Some(true) {
            parts.push(String::from("auto-stop"));
        }
        if parts.is_empty() {
            String::from("bez zmian")
        } else {
            parts.join(", ")
        }
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    // --- capture -----------------------------------------------------------
    /// Where clips are written.
    pub output_dir: PathBuf,
    /// Replay buffer depth in seconds (memory = bitrate * seconds).
    pub buffer_seconds: f64,
    pub fps: u32,
    /// Downscale on the fly (`0` = native resolution, zero scaling cost).
    pub width: u32,
    pub height: u32,
    /// Monitor index for Windows (`ddagrab output_idx`) / X11 screen offset.
    pub monitor: u32,
    pub capture_offset_x: i32,
    pub capture_offset_y: i32,
    /// `auto` | `ddagrab` | `gdigrab` | `x11grab` | `kmsgrab` | `avfoundation`
    pub capture_backend: String,
    /// X11 display, e.g. `:0.0`.
    pub display: String,
    /// VA-API render node (Linux, hardware encoding).
    pub vaapi_device: String,
    /// DRM card used by the `kmsgrab` backend.
    pub drm_device: String,
    /// Command that writes raw frames to stdout (e.g. `wf-recorder -c rawvideo
    /// --file=-`); those bytes become FFmpeg's stdin. This is how Wayland is
    /// captured without a portal client.
    pub input_pipe: String,
    /// Pixel format of that raw stream (`bgra`, `nv12`, ...).
    pub pipe_format: String,
    /// Draw the mouse cursor in the capture (ddagrab/gdigrab/x11grab/avfoundation).
    pub draw_cursor: bool,
    /// Raw FFmpeg input arguments, used when `capture_backend = "custom"`
    /// (e.g. Wayland/PipeWire via an external helper: `-f rawvideo ... -i -`).
    pub custom_args: String,

    // --- encoding ----------------------------------------------------------
    /// `auto` | `nvenc` | `nvenc_hevc` | `amf` | `amf_hevc` | `qsv` | `vaapi` | `videotoolbox` | `x264` | `x265`
    pub encoder: String,
    /// Codec family the `auto` encoder should target: `h264` | `hevc` | `av1`.
    pub codec: String,
    /// 10-bit encoding (hevc/av1 only): same quality with ~10-20% fewer bits.
    pub ten_bit: bool,
    /// Constant-quality value (CQ/QP/CRF). Lower = better quality, bigger files.
    pub quality: u32,
    /// Optional cap in kbit/s (0 = uncapped CQ mode).
    pub max_bitrate_kbps: u32,
    /// Preset jakosci obrazu, jak w oryginalnym kliencie Medal:
    /// `medal` (staly bitrate) albo `medium`/`high`/`very_high`/`ultra` (stala jakosc).
    pub quality_preset: String,
    /// Tryb klatek: `cfr` (stala) albo `vfr` (zmienna — zachowuje tempo klatek gry).
    pub fps_mode: String,
    /// Zakres kolorow: `limited` albo `full`.
    pub color_range: String,
    /// Kodek audio wyjscia: `opus` (domyslny, jak w Medal) albo `aac`.
    pub audio_codec: String,
    /// Encoder preset name (GPU encoders: `p1`..`p7`, CPU: `ultrafast`..`veryslow`).
    pub preset: String,
    /// GOP / fragment length. Every clip starts on a keyframe boundary.
    pub segment_seconds: u32,

    // --- audio -------------------------------------------------------------
    pub audio_enabled: bool,
    /// Windows: dshow device name. Linux: pulse source name.
    /// `auto` picks the loopback/monitor device, `none` disables audio.
    pub audio_device: String,
    /// Optional second input mixed into the clip (microphone).
    /// `auto` picks the default microphone, `none` disables it.
    pub mic_device: String,
    /// `false` = gra+mikrofon zmiksowane (`amix`), `true` = dwie osobne sciezki.
    pub audio_separate: bool,
    /// Głośność ścieżki gry w miksie (1.0 = bez zmian, 0.0 = cisza).
    pub game_volume: f32,
    /// Głośność mikrofonu w miksie (1.0 = bez zmian, 0.0 = cisza).
    pub mic_volume: f32,

    // --- sharing -----------------------------------------------------------
    /// Shell command run after every save; `{file}`, `{thumb}`, `{title}`,
    /// `{seconds}` and `{bytes}` are substituted.
    pub share_hook: String,
    /// Discord-compatible webhook URL (uploaded with `curl`).
    pub share_webhook: String,
    /// Write a JPEG thumbnail next to every clip.
    pub thumbnail: bool,
    /// Beep / desktop notification once the clip is written.
    pub notify: bool,
    /// Open the clip in the system player right after saving.
    pub open_after_save: bool,
    /// Name clips after the foreground window (the game) when no title is given.
    pub game_detect: bool,

    // --- udostępnianie klipów (Supabase Storage / S3-kompatybilne) ----------
    /// Bazowy adres projektu, np. `https://abc.supabase.co`.
    pub upload_url: String,
    /// Klucz API (`anon` lub `service_role`) z prawem zapisu do bucketa.
    pub upload_key: String,
    /// Nazwa bucketa w Storage (domyślnie `klipsy`).
    pub upload_bucket: String,
    /// Czy bucket jest publiczny (link działa bez logowania).
    pub upload_public: bool,

    // --- overlay (powiadomienia nad grą) -----------------------------------
    /// Rysuj powiadomienia nakładki nad grą ("klip zapisany", stan bufora).
    pub overlay_enabled: bool,
    /// Jak długo powiadomienie zostaje na ekranie, w sekundach.
    pub overlay_seconds: f32,
    /// Róg ekranu: `bottom-left`, `bottom-right`, `top-left`, `top-right`.
    pub overlay_corner: String,

    // --- automatyczne klipy (obserwacja logów gier) -------------------------
    /// Automatycznie zapisuje klip, gdy w logu gry pojawi się zdefiniowana fraza.
    /// Domyślnie wyłączone — nic nie jest wysyłane ani zapisywane bez Twojej zgody.
    pub auto_clip_enabled: bool,
    /// Katalog z logami gry albo dokładna ścieżka do pliku logu.
    pub auto_clip_log: String,
    /// Długość automatycznego klipu w sekundach.
    pub auto_clip_seconds: f64,
    /// Minimalny odstęp między automatycznymi klipami w sekundach.
    pub auto_clip_cooldown: f64,
    /// Reguły `Tytuł=fragment|fragment;Inny=fragment` (bez wielkości liter).
    pub auto_clip_rules: String,

    // --- interaction -------------------------------------------------------
    /// `F8`-`F12`, `F1`..`F12` supported out of the box.
    pub hotkey: String,
    /// Linux evdev key code used when the hotkey daemon is available.
    pub hotkey_linux_code: u16,
    /// Linux input device for the hotkey listener (needs `input` group).
    pub hotkey_device: String,
    /// Loopback TCP port for `medal save` / `medal status` / `medal stop`.
    pub control_port: u16,
    /// Shared secret for the control socket (empty = local trust only).
    pub control_token: String,

    // --- misc --------------------------------------------------------------
    pub ffmpeg_path: String,
    /// Hard memory cap for the packet ring, in MiB.
    pub max_buffer_mb: u64,
    pub title_prefix: String,
    pub tz_offset_minutes: i32,
    /// Automatically restart FFmpeg if the capture pipeline dies.
    pub auto_restart: bool,
    /// Per-game overrides from `[profiles]`.
    pub profiles: Vec<GameProfile>,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            output_dir: PathBuf::from("clips"),
            buffer_seconds: 30.0,
            fps: 60,
            width: 0,
            height: 0,
            monitor: 0,
            capture_offset_x: 0,
            capture_offset_y: 0,
            capture_backend: String::from("auto"),
            display: String::from(":0.0"),
            vaapi_device: String::from("/dev/dri/renderD128"),
            drm_device: String::from("/dev/dri/card0"),
            input_pipe: String::new(),
            pipe_format: String::from("bgra"),
            custom_args: String::new(),
            draw_cursor: true,
            encoder: String::from("auto"),
            codec: String::from("h264"),
            ten_bit: false,
            quality: 21,
            max_bitrate_kbps: 0,
            quality_preset: String::from("medal"),
            fps_mode: String::from("vfr"),
            color_range: String::from("limited"),
            audio_codec: String::from("opus"),
            preset: String::from("p4"),
            segment_seconds: 2,
            audio_enabled: true,
            audio_device: String::from("auto"),
            mic_device: String::from("none"),
            audio_separate: false,
            game_volume: 1.0,
            mic_volume: 1.0,
            share_hook: String::new(),
            share_webhook: String::new(),
            thumbnail: true,
            notify: true,
            open_after_save: false,
            game_detect: true,
            upload_url: String::new(),
            upload_key: String::new(),
            upload_bucket: String::from("klipsy"),
            upload_public: true,
            overlay_enabled: cfg!(windows),
            overlay_seconds: 4.0,
            overlay_corner: String::from("bottom-left"),
            auto_clip_enabled: false,
            auto_clip_log: String::new(),
            auto_clip_seconds: 30.0,
            auto_clip_cooldown: 8.0,
            auto_clip_rules: String::new(),
            hotkey: String::from("F8"),
            hotkey_linux_code: 66,
            hotkey_device: String::from("/dev/input/event0"),
            control_port: 42_173,
            control_token: String::new(),
            ffmpeg_path: String::from("ffmpeg"),
            max_buffer_mb: 512,
            title_prefix: String::from(""),
            tz_offset_minutes: 0,
            auto_restart: true,
            profiles: Vec::new(),
        }
    }
}

fn strip_inline_comment(line: &str) -> &str {
    let mut in_string = false;
    for (i, ch) in line.char_indices() {
        if ch == '"' {
            in_string = !in_string;
        } else if ch == '#' && !in_string {
            return &line[..i];
        }
    }
    line
}

fn unquote(value: &str) -> String {
    let v = value.trim();
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        v[1..v.len() - 1].to_string()
    } else {
        v.to_string()
    }
}

fn parse_bool(value: &str) -> Option<bool> {
    match unquote(value).to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Some(true),
        "false" | "no" | "off" | "0" => Some(false),
        _ => None,
    }
}

fn parse_u64(value: &str) -> Option<u64> {
    unquote(value).trim().parse::<u64>().ok()
}

fn parse_i32(value: &str) -> Option<i32> {
    unquote(value).trim().parse::<i32>().ok()
}

fn parse_f32(value: &str) -> Option<f32> {
    unquote(value).trim().replace(',', ".").parse::<f32>().ok()
}

fn parse_f64(value: &str) -> Option<f64> {
    unquote(value).trim().replace(',', ".").parse::<f64>().ok()
}

impl Config {
    pub fn load(path: &Path) -> Result<Config, String> {
        let text = fs::read_to_string(path)
            .map_err(|e| format!("nie mozna odczytac {}: {}", path.display(), e))?;
        Config::from_str_with(&text, Config::default())
    }

    pub fn from_str_with(text: &str, mut cfg: Config) -> Result<Config, String> {
        let mut section = String::new();
        for (lineno, raw) in text.lines().enumerate() {
            let line = strip_inline_comment(raw).trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') {
                if !line.ends_with(']') {
                    return Err(format!("linia {}: niezamkniety naglowek sekcji", lineno + 1));
                }
                section = line[1..line.len() - 1].trim().to_ascii_lowercase();
                continue;
            }
            let eq = match line.find('=') {
                Some(p) => p,
                None => return Err(format!("linia {}: oczekiwano `klucz = wartosc`", lineno + 1)),
            };
            let key = line[..eq].trim().to_ascii_lowercase();
            let value = line[eq + 1..].trim();
            let full = if section.is_empty() {
                key.clone()
            } else {
                format!("{}.{}", section, key)
            };
            cfg.apply(&full, value)
                .map_err(|e| format!("linia {}: {}", lineno + 1, e))?;
        }
        cfg.validate()?;
        Ok(cfg)
    }

    /// Profil dopasowany do nazwy procesu (np. `cs2.exe`).
    pub fn profile_for(&self, process: &str) -> Option<GameProfile> {
        let needle = process.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return None;
        }
        self.profiles
            .iter()
            .find(|profile| needle.contains(&profile.process))
            .cloned()
    }

    fn apply(&mut self, key: &str, value: &str) -> Result<(), String> {
        // `[profiles]` holds arbitrary keys (`"cs2.exe" = "fps=120"`), so it is
        // handled before the strict key matching below.
        if let Some(rest) = key.strip_prefix("profiles.") {
            let profile = GameProfile::parse(rest, value)?;
            let process = profile.process.clone();
            self.profiles.retain(|existing| existing.process != process);
            self.profiles.push(profile);
            return Ok(());
        }
        // Section-qualified keys win: they disambiguate `device`/`enabled`/`key`.
        match key {
            "audio.enabled" => {
                self.audio_enabled = parse_bool(value).ok_or("oczekiwano true/false")?;
                return Ok(());
            }
            "audio.device" => {
                self.audio_device = unquote(value);
                return Ok(());
            }
            "audio.mix" => {
                let mode = unquote(value).to_ascii_lowercase();
                self.audio_separate = matches!(mode.as_str(), "separate" | "split" | "osobno" | "2");
                if !self.audio_separate && !matches!(mode.as_str(), "mix" | "amix" | "razem" | "1" | "") {
                    return Err(format!(
                        "audio.mix = \"{}\" jest nieznany (mix | separate)",
                        mode
                    ));
                }
                return Ok(());
            }
            "audio.separate" => {
                self.audio_separate = parse_bool(value).ok_or("oczekiwano true/false")?;
                return Ok(());
            }
            "audio.game_volume" => {
                self.game_volume = parse_f32(value).ok_or("oczekiwano liczby")?;
                return Ok(());
            }
            "audio.mic_volume" => {
                self.mic_volume = parse_f32(value).ok_or("oczekiwano liczby")?;
                return Ok(());
            }
            "auto_clip.enabled" | "autoclip.enabled" | "auto_clip" => {
                self.auto_clip_enabled = parse_bool(value).ok_or("oczekiwano true/false")?;
                return Ok(());
            }
            "auto_clip.log" | "auto_clip.log_dir" | "autoclip.log" => {
                self.auto_clip_log = unquote(value);
                return Ok(());
            }
            "auto_clip.seconds" | "auto_clip.length" => {
                self.auto_clip_seconds = parse_f64(value).ok_or("oczekiwano liczby")?;
                return Ok(());
            }
            "auto_clip.cooldown" | "auto_clip.cooldown_seconds" => {
                self.auto_clip_cooldown = parse_f64(value).ok_or("oczekiwano liczby")?;
                return Ok(());
            }
            "auto_clip.rules" | "autoclip.rules" => {
                self.auto_clip_rules = unquote(value);
                return Ok(());
            }
            "hotkey.enabled" => {
                return Ok(());
            }
            "hotkey.key" => {
                self.hotkey = unquote(value).to_ascii_uppercase();
                return Ok(());
            }
            "hotkey.linux_code" => {
                self.hotkey_linux_code = parse_u64(value).ok_or("oczekiwano liczby")? as u16;
                return Ok(());
            }
            "hotkey.device" => {
                self.hotkey_device = unquote(value);
                return Ok(());
            }
            "control.port" => {
                self.control_port = parse_u64(value).ok_or("oczekiwano liczby")? as u16;
                return Ok(());
            }
            "control.token" => {
                self.control_token = unquote(value);
                return Ok(());
            }
            "share.hook" => {
                self.share_hook = unquote(value);
                return Ok(());
            }
            "share.webhook" => {
                self.share_webhook = unquote(value);
                return Ok(());
            }
            "share.thumbnail" => {
                self.thumbnail = parse_bool(value).ok_or("oczekiwano true/false")?;
                return Ok(());
            }
            "share.notify" => {
                self.notify = parse_bool(value).ok_or("oczekiwano true/false")?;
                return Ok(());
            }
            "share.open_after" | "share.open_after_save" => {
                self.open_after_save = parse_bool(value).ok_or("oczekiwano true/false")?;
                return Ok(());
            }
            "share.game_detect" => {
                self.game_detect = parse_bool(value).ok_or("oczekiwano true/false")?;
                return Ok(());
            }
            "share.upload_url" | "share.upload" => {
                self.upload_url = unquote(value);
                return Ok(());
            }
            "share.upload_key" | "share.upload_apikey" => {
                self.upload_key = unquote(value);
                return Ok(());
            }
            "share.upload_bucket" | "share.bucket" => {
                self.upload_bucket = unquote(value);
                return Ok(());
            }
            "share.upload_public" => {
                self.upload_public = parse_bool(value).ok_or("oczekiwano true/false")?;
                return Ok(());
            }
            "overlay.enabled" | "overlay.on" => {
                self.overlay_enabled = parse_bool(value).ok_or("oczekiwano true/false")?;
                return Ok(());
            }
            "overlay.seconds" | "overlay.time" => {
                self.overlay_seconds = parse_f32(value).ok_or("oczekiwano liczby")?;
                return Ok(());
            }
            "overlay.corner" | "overlay.position" => {
                self.overlay_corner = unquote(value);
                return Ok(());
            }
            "share.mic_device" => {
                self.mic_device = unquote(value);
                return Ok(());
            }
            "capture.draw_mouse" | "capture.draw_cursor" | "capture.cursor" => {
                self.draw_cursor = parse_bool(value).ok_or("oczekiwano true/false")?;
                return Ok(());
            }
            "capture.custom_args" => {
                self.custom_args = unquote(value);
                return Ok(());
            }
            "capture.input_pipe" | "capture.pipe" => {
                self.input_pipe = unquote(value);
                return Ok(());
            }
            "capture.pipe_format" => {
                self.pipe_format = unquote(value);
                return Ok(());
            }
            "encode.codec" => {
                self.codec = unquote(value).to_ascii_lowercase();
                return Ok(());
            }
            "encode.ten_bit" | "encode.10bit" => {
                self.ten_bit = parse_bool(value).ok_or("oczekiwano true/false")?;
                return Ok(());
            }
            _ => {}
        }
        // Accept both `buffer_seconds` and `capture.buffer_seconds`.
        let leaf = key.rsplit('.').next().unwrap_or(key);
        match leaf {
            "output_dir" => self.output_dir = PathBuf::from(unquote(value)),
            "buffer_seconds" => {
                self.buffer_seconds = parse_f64(value).ok_or("oczekiwano liczby")?
            }
            "fps" => self.fps = parse_u64(value).ok_or("oczekiwano liczby")? as u32,
            "width" => self.width = parse_u64(value).ok_or("oczekiwano liczby")? as u32,
            "height" => self.height = parse_u64(value).ok_or("oczekiwano liczby")? as u32,
            "monitor" => self.monitor = parse_u64(value).ok_or("oczekiwano liczby")? as u32,
            "capture_offset_x" => {
                self.capture_offset_x = parse_i32(value).ok_or("oczekiwano liczby")?
            }
            "capture_offset_y" => {
                self.capture_offset_y = parse_i32(value).ok_or("oczekiwano liczby")?
            }
            "capture_backend" => self.capture_backend = unquote(value).to_ascii_lowercase(),
            "display" => self.display = unquote(value),
            "vaapi_device" => self.vaapi_device = unquote(value),
            "drm_device" => self.drm_device = unquote(value),
            "encoder" => self.encoder = unquote(value).to_ascii_lowercase(),
            "codec" => self.codec = unquote(value).to_ascii_lowercase(),
            "ten_bit" | "10bit" => {
                self.ten_bit = parse_bool(value).ok_or("oczekiwano true/false")?
            }
            "custom_args" | "input_args" => self.custom_args = unquote(value),
            "draw_mouse" | "draw_cursor" => {
                self.draw_cursor = parse_bool(value).ok_or("oczekiwano true/false")?
            }
            "game_volume" => self.game_volume = parse_f32(value).ok_or("oczekiwano liczby")?,
            "mic_volume" => self.mic_volume = parse_f32(value).ok_or("oczekiwano liczby")?,
            "input_pipe" | "pipe" => self.input_pipe = unquote(value),
            "pipe_format" => self.pipe_format = unquote(value),
            "quality" => self.quality = parse_u64(value).ok_or("oczekiwano liczby")? as u32,
            "max_bitrate_kbps" | "bitrate_kbps" => {
                self.max_bitrate_kbps = parse_u64(value).ok_or("oczekiwano liczby")? as u32
            }
            "quality_preset" => self.quality_preset = unquote(value).to_ascii_lowercase(),
            "fps_mode" => self.fps_mode = unquote(value).to_ascii_lowercase(),
            "color_range" => self.color_range = unquote(value).to_ascii_lowercase(),
            "audio_codec" => self.audio_codec = unquote(value).to_ascii_lowercase(),
            "preset" => self.preset = unquote(value),
            "segment_seconds" => {
                self.segment_seconds = parse_u64(value).ok_or("oczekiwano liczby")? as u32
            }
            "audio_enabled" | "audio" => {
                self.audio_enabled = parse_bool(value).ok_or("oczekiwano true/false")?
            }
            "audio_device" => self.audio_device = unquote(value),
            "mic_device" => self.mic_device = unquote(value),
            "audio_separate" | "separate_audio" => {
                self.audio_separate = parse_bool(value).ok_or("oczekiwano true/false")?
            }
            "share_hook" | "hook" => self.share_hook = unquote(value),
            "share_webhook" | "webhook" => self.share_webhook = unquote(value),
            "thumbnail" => self.thumbnail = parse_bool(value).ok_or("oczekiwano true/false")?,
            "notify" => self.notify = parse_bool(value).ok_or("oczekiwano true/false")?,
            "open_after_save" => {
                self.open_after_save = parse_bool(value).ok_or("oczekiwano true/false")?
            }
            "game_detect" => self.game_detect = parse_bool(value).ok_or("oczekiwano true/false")?,
            "hotkey" => self.hotkey = unquote(value).to_ascii_uppercase(),
            "hotkey_linux_code" => {
                self.hotkey_linux_code = parse_u64(value).ok_or("oczekiwano liczby")? as u16
            }
            "hotkey_device" => self.hotkey_device = unquote(value),
            "control_port" | "port" => {
                self.control_port = parse_u64(value).ok_or("oczekiwano liczby")? as u16
            }
            "control_token" | "token" => self.control_token = unquote(value),
            "ffmpeg_path" | "ffmpeg" => self.ffmpeg_path = unquote(value),
            "max_buffer_mb" => {
                self.max_buffer_mb = parse_u64(value).ok_or("oczekiwano liczby")?
            }
            "title_prefix" => self.title_prefix = unquote(value),
            "tz_offset_minutes" => {
                self.tz_offset_minutes = parse_i32(value).ok_or("oczekiwano liczby")?
            }
            "auto_restart" => {
                self.auto_restart = parse_bool(value).ok_or("oczekiwano true/false")?
            }
            other => return Err(format!("nieznany klucz `{}`", other)),
        }
        Ok(())
    }

    pub fn validate(&mut self) -> Result<(), String> {
        // Bufor pamieci jak w oryginalnym kliencie Medal: min 30 s, max 600 s.
        if self.buffer_seconds < 30.0 {
            self.buffer_seconds = 30.0;
        }
        if self.buffer_seconds > 600.0 {
            return Err(String::from("buffer_seconds > 600 nie ma sensu (limit 600s)"));
        }
        if self.fps == 0 || self.fps > 480 {
            return Err(String::from("fps musi byc w zakresie 1..=480"));
        }
        if self.segment_seconds == 0 || self.segment_seconds > 10 {
            return Err(String::from("segment_seconds musi byc w zakresie 1..=10"));
        }
        if self.quality < 1 || self.quality > 51 {
            return Err(String::from("quality musi byc w zakresie 1..=51"));
        }
        self.auto_clip_seconds = self.auto_clip_seconds.clamp(5.0, 600.0);
        self.auto_clip_cooldown = self.auto_clip_cooldown.clamp(0.0, 600.0);
        if !matches!(self.quality_preset.as_str(), "medal" | "medium" | "high" | "very_high" | "ultra") {
            return Err(format!(
                "quality_preset = \"{}\" jest nieznany (dozwolone: medal, medium, high, very_high, ultra)",
                self.quality_preset
            ));
        }
        if !matches!(self.fps_mode.as_str(), "cfr" | "vfr") {
            return Err(format!(
                "fps_mode = \"{}\" jest nieznany (dozwolone: cfr, vfr)",
                self.fps_mode
            ));
        }
        if !matches!(self.color_range.as_str(), "limited" | "full") {
            return Err(format!(
                "color_range = \"{}\" jest nieznany (dozwolone: limited, full)",
                self.color_range
            ));
        }
        if !matches!(self.audio_codec.as_str(), "opus" | "aac") {
            return Err(format!(
                "audio_codec = \"{}\" jest nieznany (dozwolone: opus, aac)",
                self.audio_codec
            ));
        }
        if self.control_port == 0 {
            self.control_port = 42_173;
        }
        if self.max_buffer_mb < 32 {
            self.max_buffer_mb = 32;
        }
        if self.width == 0 || self.height == 0 {
            self.width = 0;
            self.height = 0;
        }
        self.codec = self.codec.trim().to_ascii_lowercase();
        if self.codec.is_empty() {
            self.codec = String::from("h264");
        }
        if !matches!(self.codec.as_str(), "h264" | "hevc" | "h265" | "av1") {
            return Err(format!(
                "codec = \"{}\" jest nieznany (dozwolone: h264, hevc, av1)",
                self.codec
            ));
        }
        if self.codec == "h265" {
            self.codec = String::from("hevc");
        }
        if self.ten_bit && self.codec == "h264" {
            return Err(String::from(
                "ten_bit = true wymaga codec = \"hevc\" lub \"av1\" (H.264 10-bit nie jest wspierany)",
            ));
        }
        if !self.input_pipe.trim().is_empty() && (self.width == 0 || self.height == 0) {
            return Err(String::from(
                "capture.input_pipe wymaga podanego width i height (strumien rawvideo nie niesie rozmiaru)",
            ));
        }
        if self.pipe_format.trim().is_empty() {
            self.pipe_format = String::from("bgra");
        }
        for (name, value) in [("game_volume", self.game_volume), ("mic_volume", self.mic_volume)] {
            if !value.is_finite() || !(0.0..=4.0).contains(&value) {
                return Err(format!(
                    "{} = {} jest poza zakresem (0.0 = cisza, 1.0 = bez zmian, max 4.0)",
                    name, value
                ));
            }
        }
        if !(1..=240).contains(&self.fps) {
            return Err(format!(
                "fps = {} jest poza zakresem (1-240); 60 to najtanszy sensowny wybor",
                self.fps
            ));
        }
        if self.capture_backend == "custom" && self.custom_args.trim().is_empty() {
            return Err(String::from(
                "capture_backend = \"custom\" wymaga capture.custom_args (np. \"-f x11grab -i :0.0\")",
            ));
        }
        Ok(())
    }

    /// Rough RAM estimate for the packet ring (compressed bytes only).
    pub fn estimated_buffer_bytes(&self) -> u64 {
        // Assume ~0.20 bit per pixel per frame for CQ21-ish quality.
        let width: u64 = if self.width > 0 { self.width as u64 } else { 1920 };
        let height: u64 = if self.height > 0 { self.height as u64 } else { 1080 };
        let bits_per_frame = width * height * 2 / 10;
        let bytes = bits_per_frame / 8 * self.fps as u64 * self.buffer_seconds as u64;
        bytes.min(self.max_buffer_mb * 1024 * 1024)
    }

    pub fn to_toml(&self) -> String {
        let mut s = String::new();
        s.push_str("# medal — konfiguracja\n\n[capture]\n");
        let _ = writeln!(s, "output_dir = \"{}\"", self.output_dir.display());
        let _ = writeln!(s, "buffer_seconds = {}", self.buffer_seconds);
        let _ = writeln!(s, "fps = {}", self.fps);
        let _ = writeln!(s, "width = {}", self.width);
        let _ = writeln!(s, "height = {}", self.height);
        let _ = writeln!(s, "monitor = {}", self.monitor);
        let _ = writeln!(s, "capture_offset_x = {}", self.capture_offset_x);
        let _ = writeln!(s, "capture_offset_y = {}", self.capture_offset_y);
        let _ = writeln!(s, "capture_backend = \"{}\"", self.capture_backend);
        let _ = writeln!(s, "display = \"{}\"", self.display);
        let _ = writeln!(s, "vaapi_device = \"{}\"", self.vaapi_device);
        let _ = writeln!(s, "drm_device = \"{}\"", self.drm_device);
        let _ = writeln!(s, "input_pipe = \"{}\"", self.input_pipe);
        let _ = writeln!(s, "pipe_format = \"{}\"", self.pipe_format);
        let _ = writeln!(s, "custom_args = \"{}\"", self.custom_args);
        let _ = writeln!(s, "draw_mouse = {}", self.draw_cursor);
        s.push_str("\n[encode]\n");
        let _ = writeln!(s, "encoder = \"{}\"", self.encoder);
        let _ = writeln!(s, "codec = \"{}\"", self.codec);
        let _ = writeln!(s, "ten_bit = {}", self.ten_bit);
        let _ = writeln!(s, "quality = {}", self.quality);
        let _ = writeln!(s, "max_bitrate_kbps = {}", self.max_bitrate_kbps);
        let _ = writeln!(s, "quality_preset = \"{}\"", self.quality_preset);
        let _ = writeln!(s, "fps_mode = \"{}\"", self.fps_mode);
        let _ = writeln!(s, "color_range = \"{}\"", self.color_range);
        let _ = writeln!(s, "audio_codec = \"{}\"", self.audio_codec);
        let _ = writeln!(s, "preset = \"{}\"", self.preset);
        let _ = writeln!(s, "segment_seconds = {}", self.segment_seconds);
        s.push_str("\n[audio]\n");
        let _ = writeln!(s, "enabled = {}", self.audio_enabled);
        let _ = writeln!(s, "device = \"{}\"", self.audio_device);
        let _ = writeln!(s, "mic_device = \"{}\"", self.mic_device);
        let _ = writeln!(
            s,
            "mix = \"{}\"",
            if self.audio_separate { "separate" } else { "mix" }
        );
        let _ = writeln!(s, "game_volume = {:.2}", self.game_volume);
        let _ = writeln!(s, "mic_volume = {:.2}", self.mic_volume);
        s.push_str("\n[share]\n");
        let _ = writeln!(s, "thumbnail = {}", self.thumbnail);
        let _ = writeln!(s, "notify = {}", self.notify);
        let _ = writeln!(s, "open_after = {}", self.open_after_save);
        let _ = writeln!(s, "game_detect = {}", self.game_detect);
        let _ = writeln!(s, "hook = \"{}\"", self.share_hook);
        let _ = writeln!(s, "webhook = \"{}\"", self.share_webhook);
        let _ = writeln!(s, "upload_url = \"{}\"", self.upload_url);
        let _ = writeln!(s, "upload_key = \"{}\"", self.upload_key);
        let _ = writeln!(s, "upload_bucket = \"{}\"", self.upload_bucket);
        let _ = writeln!(s, "upload_public = {}", self.upload_public);
        s.push_str("\n[overlay]\n");
        let _ = writeln!(s, "enabled = {}", self.overlay_enabled);
        let _ = writeln!(s, "seconds = {:.1}", self.overlay_seconds);
        let _ = writeln!(s, "corner = \"{}\"", self.overlay_corner);
        s.push_str("\n[auto_clip]\n");
        let _ = writeln!(s, "enabled = {}", self.auto_clip_enabled);
        let _ = writeln!(s, "log = \"{}\"", self.auto_clip_log);
        let _ = writeln!(s, "seconds = {:.1}", self.auto_clip_seconds);
        let _ = writeln!(s, "cooldown = {:.1}", self.auto_clip_cooldown);
        let _ = writeln!(s, "rules = \"{}\"", self.auto_clip_rules);
        s.push_str("\n[hotkey]\n");
        let _ = writeln!(s, "key = \"{}\"", self.hotkey);
        let _ = writeln!(s, "linux_code = {}", self.hotkey_linux_code);
        let _ = writeln!(s, "device = \"{}\"", self.hotkey_device);
        s.push_str("\n[control]\n");
        let _ = writeln!(s, "port = {}", self.control_port);
        let _ = writeln!(s, "token = \"{}\"", self.control_token);
        if !self.profiles.is_empty() {
            s.push_str("\n[profiles]\n");
            for profile in &self.profiles {
                let mut spec: Vec<String> = Vec::new();
                if let Some(fps) = profile.fps {
                    spec.push(format!("fps={}", fps));
                }
                if let Some(quality) = profile.quality {
                    spec.push(format!("quality={}", quality));
                }
                if let Some(width) = profile.width {
                    spec.push(format!("width={}", width));
                }
                if let Some(height) = profile.height {
                    spec.push(format!("height={}", height));
                }
                if let Some(codec) = &profile.codec {
                    spec.push(format!("codec={}", codec));
                }
                if profile.ten_bit == Some(true) {
                    spec.push(String::from("ten_bit=true"));
                }
                if profile.auto_start == Some(true) {
                    spec.push(String::from("auto=true"));
                }
                if profile.auto_stop == Some(true) {
                    spec.push(String::from("auto_stop=true"));
                }
                let _ = writeln!(s, "\"{}\" = \"{}\"", profile.process, spec.join(" "));
            }
        }
        s.push_str("\n[runtime]\n");
        let _ = writeln!(s, "ffmpeg_path = \"{}\"", self.ffmpeg_path);
        let _ = writeln!(s, "max_buffer_mb = {}", self.max_buffer_mb);
        let _ = writeln!(s, "title_prefix = \"{}\"", self.title_prefix);
        let _ = writeln!(s, "tz_offset_minutes = {}", self.tz_offset_minutes);
        let _ = writeln!(s, "auto_restart = {}", self.auto_restart);
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sections_and_overrides() {
        let text = r#"
            # komentarz
            [capture]
            buffer_seconds = 45
            fps = 120
            [encode]
            encoder = "nvenc"
            quality = 18
            [audio]
            enabled = false
        "#;
        let cfg = Config::from_str_with(text, Config::default()).unwrap();
        assert_eq!(cfg.buffer_seconds, 45.0);
        assert_eq!(cfg.fps, 120);
        assert_eq!(cfg.encoder, "nvenc");
        assert_eq!(cfg.quality, 18);
        assert!(!cfg.audio_enabled);
    }

    #[test]
    fn parses_auto_clip_section() {
        let text = r#"
            [auto_clip]
            enabled = true
            log = "C:\\Games\\csgo\\console.log"
            seconds = 20
            cooldown = 5
            rules = "Zabicie=killed|zabito; Głowa=headshot"
        "#;
        let cfg = Config::from_str_with(text, Config::default()).unwrap();
        assert!(cfg.auto_clip_enabled);
        assert_eq!(cfg.auto_clip_seconds, 20.0);
        assert_eq!(cfg.auto_clip_cooldown, 5.0);
        assert!(cfg.auto_clip_rules.contains("headshot"));
    }

    #[test]
    fn example_config_parses() {
        let text = include_str!("../config.example.toml");
        let cfg = Config::from_str_with(text, Config::default())
            .expect("config.example.toml musi sie parsowac");
        assert_eq!(cfg.codec, "h264");
        assert_eq!(cfg.audio_device, "auto");
        assert_eq!(cfg.mic_device, "none");
        assert!(cfg.thumbnail);
    }

    #[test]
    fn parses_and_applies_game_profiles() {
        let text = r#"
            [capture]
            fps = 60
            [profiles]
            "cs2.exe" = "fps=120 quality=18"
            "eldenring.exe" = "width=2560 height=1440 codec=hevc ten_bit=true"
        "#;
        let cfg = Config::from_str_with(text, Config::default()).unwrap();
        assert_eq!(cfg.profiles.len(), 2);
        let profile = cfg.profile_for("C:\\Games\\CS2\\cs2.exe").unwrap();
        assert_eq!(profile.fps, Some(120));
        assert_eq!(profile.quality, Some(18));
        let mut tuned = cfg.clone();
        profile.apply(&mut tuned);
        assert_eq!(tuned.fps, 120);
        assert_eq!(tuned.quality, 18);
        let ring = cfg.profile_for("eldenring.exe").unwrap();
        assert_eq!(ring.codec.as_deref(), Some("hevc"));
        assert_eq!(ring.width, Some(2560));
        assert_eq!(ring.ten_bit, Some(true));
        // brak dopasowania
        assert!(cfg.profile_for("explorer.exe").is_none());
    }

    #[test]
    fn rejects_unknown_profile_setting() {
        let text = "[profiles]\n\"cs2.exe\" = \"fps=120 wat=1\"\n";
        assert!(Config::from_str_with(text, Config::default()).is_err());
    }

    #[test]
    fn parses_volume_and_cursor_settings() {
        let text = "[capture]\ndraw_mouse = false\n[audio]\nmic_volume = 1.75\ngame_volume = 0.5\n";
        let cfg = Config::from_str_with(text, Config::default()).unwrap();
        assert!(!cfg.draw_cursor);
        assert_eq!(cfg.mic_volume, 1.75);
        assert_eq!(cfg.game_volume, 0.5);
        let toml = cfg.to_toml();
        assert!(toml.contains("draw_mouse = false"));
        assert!(toml.contains("mic_volume = 1.75"));
        assert!(toml.contains("game_volume = 0.50"));
    }

    #[test]
    fn rejects_volume_out_of_range() {
        let text = "[audio]\nmic_volume = 9\n";
        assert!(Config::from_str_with(text, Config::default()).is_err());
    }

    #[test]
    fn rejects_ten_bit_h264() {
        let text = "[encode]\ncodec = \"h264\"\nten_bit = true\n";
        assert!(Config::from_str_with(text, Config::default()).is_err());
    }

    #[test]
    fn custom_backend_needs_args() {
        let text = "[capture]\ncapture_backend = \"custom\"\n";
        assert!(Config::from_str_with(text, Config::default()).is_err());
    }

    #[test]
    fn default_round_trips() {
        let cfg = Config::default();
        let parsed = Config::from_str_with(&cfg.to_toml(), Config::default()).unwrap();
        assert_eq!(parsed.control_port, cfg.control_port);
        assert_eq!(parsed.encoder, cfg.encoder);
        assert_eq!(parsed.buffer_seconds, cfg.buffer_seconds);
    }
}
