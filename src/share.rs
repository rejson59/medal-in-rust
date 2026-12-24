//! Post-save side effects: JSON sidecar, JPEG thumbnail, share hook / webhook,
//! clip listing and opening the result in the system player.

use crate::config::Config;
use crate::ffmpeg::{self, Ffmpeg};
use crate::fsutil;
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct SavedClip<'a> {
    pub path: &'a Path,
    pub title: &'a str,
    pub game: Option<&'a str>,
    pub seconds: f64,
    pub bytes: u64,
    pub created_unix: u64,
    pub pipeline: &'a str,
}

pub fn sidecar_path(clip: &Path) -> PathBuf {
    clip.with_extension("json")
}

pub fn thumbnail_path(clip: &Path) -> PathBuf {
    clip.with_extension("jpg")
}

/// Pasek 8 klatek podglądu na osi przycinania (cache w katalogu danych).
/// Nazwa zależy od nazwy klipu i czasu modyfikacji, więc przerobiony plik
/// nie używa starego paska.
pub fn storyboard_path(clip: &Path) -> PathBuf {
    let stamp = std::fs::metadata(clip)
        .ok()
        .and_then(|meta| meta.modified().ok())
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|delta| delta.as_secs())
        .unwrap_or(0);
    let stem = clip
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| String::from("clip"));
    let stem: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    crate::paths::data_dir()
        .join("storyboards")
        .join(format!("{}_{}.jpg", stem, stamp))
}

fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn write_sidecar(clip: &SavedClip) -> Option<PathBuf> {
    let path = sidecar_path(clip.path);
    let body = format!(
        "{{\n  \"file\": \"{}\",\n  \"title\": \"{}\",\n  \"game\": \"{}\",\n  \"seconds\": {:.3},\n  \"bytes\": {},\n  \"created_at\": \"{}\",\n  \"created_unix\": {},\n  \"pipeline\": \"{}\"\n}}\n",
        json_escape(&file_name(clip.path)),
        json_escape(clip.title),
        json_escape(clip.game.unwrap_or("")),
        clip.seconds,
        clip.bytes,
        fsutil::format_stamp(clip.created_unix, 0),
        clip.created_unix,
        json_escape(clip.pipeline),
    );
    match std::fs::write(&path, body) {
        Ok(()) => Some(path),
        Err(_) => None,
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// One JPEG frame ~1 s into the clip, small enough to embed anywhere.
fn make_thumbnail(ff: &Ffmpeg, clip: &Path, at: f64) -> Option<PathBuf> {
    let out = thumbnail_path(clip);
    let seek = if at.is_finite() && at > 0.0 { at } else { 0.5 };
    let mut command = Command::new(&ff.path);
    command.args(["-hide_banner", "-v", "error", "-y", "-nostdin"]);
    command.arg("-ss").arg(format!("{:.2}", seek));
    command.arg("-i").arg(clip);
    command.args(["-frames:v", "1", "-vf", "scale=480:-2", "-q:v", "4"]);
    command.arg(&out);
    let status = command.output().ok()?.status;
    if status.success() && out.is_file() {
        Some(out)
    } else {
        None
    }
}

/// Jedno zdjęcie z 8 klatek ułożonych w pasek (filmstrip) dla osi przycinania.
/// Jeden przebieg FFmpeg, małe JPEG-y (160 px na klatkę), bez dotykania pliku klipu.
pub fn make_storyboard(ff: &Ffmpeg, clip: &Path, seconds: f64) -> Option<PathBuf> {
    if seconds <= 0.0 || seconds > 120.0 {
        return None;
    }
    let out = storyboard_path(clip);
    if out.is_file() {
        return Some(out);
    }
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).ok()?;
    }
    let fps = 8.0 / seconds.max(1.0);
    let vf = format!("fps={:.6},scale=160:-2,tile=8x1", fps);
    let mut command = Command::new(&ff.path);
    command.args(["-hide_banner", "-v", "error", "-y", "-nostdin"]);
    command.arg("-i").arg(clip);
    command.args(["-vf", &vf, "-frames:v", "1", "-q:v", "5"]);
    command.arg(&out);
    let status = command.output().ok()?.status;
    if status.success() && out.is_file() {
        Some(out)
    } else {
        let _ = std::fs::remove_file(&out);
        None
    }
}

fn substitute(template: &str, clip: &SavedClip, thumb: Option<&Path>) -> String {
    let mut out = template.to_string();
    let pairs = [
        ("{file}", clip.path.display().to_string()),
        (
            "{thumb}",
            thumb.map(|p| p.display().to_string()).unwrap_or_default(),
        ),
        ("{title}", clip.title.to_string()),
        ("{game}", clip.game.unwrap_or("").to_string()),
        ("{seconds}", format!("{:.2}", clip.seconds)),
        ("{bytes}", clip.bytes.to_string()),
    ];
    for (needle, value) in pairs {
        out = out.replace(needle, &value);
    }
    out
}

fn run_shell(command: &str) -> Result<String, String> {
    #[cfg(windows)]
    let output = Command::new("cmd").args(["/C", command]).output();
    #[cfg(not(windows))]
    let output = Command::new("sh").args(["-c", command]).output();
    match output {
        Ok(output) => {
            if output.status.success() {
                Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
            } else {
                let err = String::from_utf8_lossy(&output.stderr);
                Err(err.trim().chars().take(200).collect::<String>())
            }
        }
        Err(e) => Err(e.to_string()),
    }
}

/// Discord-style multipart upload through `curl` (no TLS in std).
fn upload(url: &str, clip: &SavedClip, thumb: Option<&Path>) -> Result<String, String> {
    let curl = ffmpeg::find_binary("curl")
        .ok_or_else(|| String::from("brak `curl` w PATH — pomijam webhook"))?;
    let mut command = Command::new(curl);
    command.args(["-sS", "-X", "POST"]);
    let message = format!(
        "**{}** — {:.0}s, {}{}",
        clip.title,
        clip.seconds,
        fsutil::human_bytes(clip.bytes),
        clip.game.map(|g| format!(" ({})", g)).unwrap_or_default()
    );
    command.arg("-F").arg(format!("content={}", message));
    command
        .arg("-F")
        .arg(format!("file1=@{}", clip.path.display()));
    if let Some(thumb) = thumb {
        if thumb.is_file() {
            command
                .arg("-F")
                .arg(format!("file2=@{}", thumb.display()));
        }
    }
    command.arg(url);
    let output = command
        .output()
        .map_err(|e| format!("curl nie wystartowal: {}", e))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&output.stderr);
        Err(err.trim().chars().take(200).collect::<String>())
    }
}

/// Runs everything configured in `[share]`; returns human readable log lines.
pub fn after_save(cfg: &Config, ff: &Ffmpeg, clip: &SavedClip) -> Vec<String> {
    let mut log = Vec::new();

    if let Some(path) = write_sidecar(clip) {
        log.push(format!("metadane: {}", path.display()));
    }

    let thumb = if cfg.thumbnail {
        match make_thumbnail(ff, clip.path, clip.seconds.min(2.0).max(0.5) * 0.5) {
            Some(path) => {
                log.push(format!("miniatura: {}", path.display()));
                Some(path)
            }
            None => {
                log.push(String::from("miniaturę pominieto (ffmpeg nie zrobil klatki)"));
                None
            }
        }
    } else {
        None
    };

    if !cfg.share_hook.trim().is_empty() {
        let command = substitute(cfg.share_hook.trim(), clip, thumb.as_deref());
        match run_shell(&command) {
            Ok(out) => log.push(if out.is_empty() {
                String::from("hook: ok")
            } else {
                format!("hook: {}", out)
            }),
            Err(e) => log.push(format!("hook: blad — {}", e)),
        }
    }

    if !cfg.share_webhook.trim().is_empty() {
        match upload(cfg.share_webhook.trim(), clip, thumb.as_deref()) {
            Ok(body) => {
                let short: String = body.chars().take(120).collect();
                log.push(format!(
                    "webhook: ok{}",
                    if short.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", short)
                    }
                ))
            }
            Err(e) => log.push(format!("webhook: blad — {}", e)),
        }
    }

    if cfg.notify {
        let detail = format!(
            "{} — {:.0}s, {}",
            clip.title,
            clip.seconds,
            fsutil::human_bytes(clip.bytes)
        );
        crate::notify::clip_saved("Klip zapisany", &detail);
    }

    if cfg.open_after_save {
        match open_path(clip.path) {
            Ok(()) => log.push(String::from("otwarto w odtwarzaczu")),
            Err(e) => log.push(format!("nie moge otworzyc klipu: {}", e)),
        }
    }

    log
}

pub fn open_path(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let mut command = {
        let mut command = Command::new("cmd");
        command.args(["/C", "start", ""]).arg(path);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("open");
        command.arg(path);
        command
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut command = Command::new("xdg-open");
        command.arg(path);
        command
    };
    command
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("nie mozna uruchomic odtwarzacza: {}", e))
}

#[derive(Clone, Debug)]
pub struct ClipEntry {
    pub path: PathBuf,
    pub title: String,
    pub game: String,
    pub seconds: f64,
    pub bytes: u64,
    pub created: String,
    pub order: u64,
    /// Klip ma link do udostępnienia (metadana `share_url`).
    pub shared: bool,
    /// Ostatni link udostępnienia (jak w metadanych).
    pub share_url: Option<String>,
    /// Klip oznaczony jako ulubiony (metadana `favorite`).
    pub favorite: bool,
}

fn json_field(text: &str, key: &str) -> Option<String> {
    let needle = format!("\"{}\"", key);
    let start = text.find(&needle)? + needle.len();
    let rest = &text[start..];
    let colon = rest.find(':')? + 1;
    let rest = rest[colon..].trim_start();
    if let Some(stripped) = rest.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = stripped.chars();
        while let Some(ch) = chars.next() {
            match ch {
                '"' => break,
                '\\' => {
                    if let Some(next) = chars.next() {
                        out.push(match next {
                            'n' => '\n',
                            't' => '\t',
                            other => other,
                        });
                    }
                }
                other => out.push(other),
            }
        }
        Some(out)
    } else {
        let end = rest.find(|c: char| c == ',' || c == '\n' || c == '}')?;
        Some(rest[..end].trim().to_string())
    }
}

/// All clips in the output directory, newest first.
pub fn list_clips(cfg: &Config) -> Vec<ClipEntry> {
    scan_clips(cfg, &cfg.output_dir)
}

/// Klipy przeniesione do kosza („Ostatnio usunięte”).
pub fn list_trash(cfg: &Config) -> Vec<ClipEntry> {
    scan_clips(cfg, &trash_dir(cfg))
}

fn scan_clips(cfg: &Config, folder: &Path) -> Vec<ClipEntry> {
    let mut entries: Vec<ClipEntry> = Vec::new();
    let dir = match std::fs::read_dir(folder) {
        Ok(dir) => dir,
        Err(_) => return entries,
    };
    for item in dir.flatten() {
        let path = item.path();
        if path.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("mp4")) != Some(true)
        {
            continue;
        }
        let meta = match std::fs::metadata(&path) {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        let bytes = meta.len();
        let modified = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let sidecar = std::fs::read_to_string(sidecar_path(&path)).unwrap_or_default();
        let title = json_field(&sidecar, "title")
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| {
                path.file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default()
            });
        let game = json_field(&sidecar, "game").unwrap_or_default();
        let seconds = json_field(&sidecar, "seconds")
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0);
        let created = json_field(&sidecar, "created_unix")
            .and_then(|v| v.parse::<u64>().ok())
            .map(|unix| fsutil::format_stamp(unix, cfg.tz_offset_minutes))
            .unwrap_or_else(|| fsutil::format_stamp(modified, cfg.tz_offset_minutes));
        let share_url = json_field(&sidecar, "share_url");
        let shared = share_url
            .as_ref()
            .map(|link| !link.trim().is_empty())
            .unwrap_or(false);
        let favorite = json_field(&sidecar, "favorite")
            .map(|value| value.trim() == "true")
            .unwrap_or(false);
        entries.push(ClipEntry {
            path,
            title,
            game,
            seconds,
            bytes,
            created,
            order: modified,
            shared,
            share_url,
            favorite,
        });
    }
    entries.sort_by(|a, b| b.order.cmp(&a.order));
    entries
}

pub fn last_clip(cfg: &Config) -> Option<PathBuf> {
    list_clips(cfg).first().map(|entry| entry.path.clone())
}

pub fn parse_index(text: &str, count: usize) -> Option<usize> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("last") {
        return if count > 0 { Some(0) } else { None };
    }
    let index = trimmed.parse::<usize>().ok()?;
    if index == 0 || index > count {
        None
    } else {
        Some(index - 1)
    }
}

// ---------------------------------------------------------------------------
// clip management
// ---------------------------------------------------------------------------

fn looks_like_path(text: &str) -> bool {
    text.contains('/') || text.contains('\\') || text.to_ascii_lowercase().ends_with(".mp4")
}

/// Resolves `last`, an index (`1`), or a filesystem path into a real clip.
pub fn resolve_clip(cfg: &Config, request: &str) -> Result<PathBuf, String> {
    let trimmed = request.trim();
    if looks_like_path(trimmed) {
        let path = PathBuf::from(trimmed);
        return if path.is_file() {
            Ok(path)
        } else {
            Err(format!("nie ma pliku {}", trimmed))
        };
    }
    let clips = list_clips(cfg);
    if clips.is_empty() {
        return Err(format!("brak klipow w {}", cfg.output_dir.display()));
    }
    match parse_index(trimmed, clips.len()) {
        Some(index) => Ok(clips[index].path.clone()),
        None => Err(format!("nie ma klipu „{}” (1..{})", trimmed, clips.len())),
    }
}

/// Które ścieżki dźwięku zostawić w zapisanym klipie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioMode {
    /// Wszystkie nagrane ścieżki (gra + mikrofon).
    All,
    /// Tylko dźwięk gry.
    GameOnly,
    /// Tylko mikrofon — wymaga `audio.mix = separate`.
    MicOnly,
    /// Bez dźwięku.
    Mute,
}

impl Default for AudioMode {
    fn default() -> Self {
        AudioMode::All
    }
}

impl AudioMode {
    pub fn label(self) -> &'static str {
        match self {
            AudioMode::All => "Wszystko",
            AudioMode::GameOnly => "Tylko gra",
            AudioMode::MicOnly => "Tylko mikrofon",
            AudioMode::Mute => "Bez dźwięku",
        }
    }
}

/// Opcje eksportu wycinka (używane przez okno aplikacji).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrimOptions {
    /// Dokładne cięcie co do klatki (re-kodowanie wideo) zamiast `-c copy`.
    pub precise: bool,
    /// Które ścieżki audio zostawić.
    pub audio: AudioMode,
    /// Głośność w procentach (100 = bez zmian, 50 / 100 / 150 w oknie).
    pub volume_pct: u32,
    /// Opcjonalny napis w rogu klipu (puste = bez napisu).
    pub caption: String,
    /// Napis u góry zamiast u dołu.
    pub caption_top: bool,
}

impl Default for TrimOptions {
    fn default() -> Self {
        TrimOptions {
            precise: false,
            audio: AudioMode::All,
            volume_pct: 100,
            caption: String::new(),
            caption_top: false,
        }
    }
}

/// Ścieżka w filtrze FFmpeg: ukośniki do przodu i cytowany napęd (`'C\:/...'`).
fn escape_filter_path(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut out = String::from("'");
    for ch in text.chars() {
        match ch {
            ':' => out.push_str("\\:"),
            '\'' => out.push_str("\\'"),
            '%' => out.push_str("\\%"),
            _ => out.push(ch),
        }
    }
    out.push('\'');
    out
}

/// Zwraca filtr `drawtext` z napisem z pliku (bez problemów z cudzysłowami
/// i polskimi znakami) albo komunikat, gdy brak czcionki systemowej.
pub fn caption_filter(caption: &str, top: bool, source: &Path) -> Result<String, String> {
    let text = caption.trim();
    if text.is_empty() {
        return Ok(String::new());
    }
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| String::from("C:\\Windows"));
    let fonts = Path::new(&windir).join("Fonts");
    let mut candidates: Vec<PathBuf> = ["arial.ttf", "segoeui.ttf", "consola.ttf"]
        .iter()
        .map(|name| fonts.join(name))
        .collect();
    // Ścieżki systemowe używane m.in. przez selftest na Linuxie.
    candidates.extend([
        PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
        PathBuf::from("/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf"),
        PathBuf::from("/usr/share/fonts/truetype/freefont/FreeSans.ttf"),
    ]);
    let font = candidates
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| String::from("Nie znalazłem czcionki systemowej do napisu."))?;
    let dir = crate::paths::data_dir().join("captions");
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Nie mogę zapisać napisu: {}", e))?;
    let stem = source
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| String::from("clip"));
    let stem: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let textfile = dir.join(format!("{}.txt", stem));
    std::fs::write(&textfile, text)
        .map_err(|e| format!("Nie mogę zapisać napisu: {}", e))?;
    let y = if top { "24" } else { "h-text_h-24" };
    Ok(format!(
        "drawtext=fontfile={}:textfile={}:fontsize=34:fontcolor=white:shadowcolor=black@0.85:shadowx=2:shadowy=2:x=w-text_w-24:y={}",
        escape_filter_path(&font),
        escape_filter_path(&textfile),
        y
    ))
}

fn volume_filter(opts: &TrimOptions) -> Option<String> {
    if opts.audio == AudioMode::Mute || opts.volume_pct == 100 {
        None
    } else {
        Some(format!("volume={:.2}", opts.volume_pct as f32 / 100.0))
    }
}

fn audio_suffix(opts: &TrimOptions) -> &'static str {
    match opts.audio {
        AudioMode::All => "",
        AudioMode::GameOnly => "-tylko-gra",
        AudioMode::MicOnly => "-tylko-mikrofon",
        AudioMode::Mute => "-bez-dzwieku",
    }
}

fn append_export_suffix(suffix: &mut String, opts: &TrimOptions) {
    if opts.precise {
        suffix.push_str("-dokladny");
    }
    suffix.push_str(audio_suffix(opts));
    if opts.volume_pct != 100 && opts.audio != AudioMode::Mute {
        suffix.push_str(&format!("-glosnosc-{}", opts.volume_pct));
    }
}

/// Wybiera najszybszy dostępny koder H.264 do dokładnego cięcia (GPU przed CPU).
fn precise_encoder(ff: &Ffmpeg, cfg: &Config) -> ffmpeg::EncoderKind {
    [
        ffmpeg::EncoderKind::NvencH264,
        ffmpeg::EncoderKind::AmfH264,
        ffmpeg::EncoderKind::QsvH264,
        ffmpeg::EncoderKind::X264,
    ]
    .into_iter()
    .find(|kind| ff.encoder_works(*kind, cfg))
    .unwrap_or(ffmpeg::EncoderKind::X264)
}

fn encoder_args(kind: ffmpeg::EncoderKind, quality: u32) -> Vec<String> {
    let q = quality.to_string();
    match kind {
        ffmpeg::EncoderKind::NvencH264 => vec![
            "-c:v", "h264_nvenc", "-cq", &q, "-preset", "p4", "-pix_fmt", "yuv420p",
        ]
        .into_iter()
        .map(String::from)
        .collect(),
        ffmpeg::EncoderKind::AmfH264 => vec![
            "-c:v", "h264_amf", "-qp", &q, "-pix_fmt", "yuv420p",
        ]
        .into_iter()
        .map(String::from)
        .collect(),
        ffmpeg::EncoderKind::QsvH264 => vec![
            "-c:v", "h264_qsv", "-global_quality", &q, "-pix_fmt", "yuv420p",
        ]
        .into_iter()
        .map(String::from)
        .collect(),
        _ => vec![
            "-c:v", "libx264", "-crf", &q, "-preset", "veryfast", "-pix_fmt", "yuv420p",
        ]
        .into_iter()
        .map(String::from)
        .collect(),
    }
}

/// Czysta funkcja budująca argumenty FFmpeg dla wycinka `[from, from+duration)`.
/// `<out>` dopisuje wywołujący.
pub fn trim_args(
    from: f64,
    duration: Option<f64>,
    opts: &TrimOptions,
    video_args: &[String],
    source: &Path,
    caption: &str,
) -> Vec<String> {
    let mut args: Vec<String> = ["-hide_banner", "-v", "error", "-y", "-nostdin"]
        .into_iter()
        .map(String::from)
        .collect();
    if from > 0.0 {
        args.push("-ss".into());
        args.push(format!("{:.3}", from));
    }
    args.push("-i".into());
    args.push(source.to_string_lossy().into_owned());
    if let Some(duration) = duration {
        args.push("-t".into());
        args.push(format!("{:.3}", duration));
    }
    // Przy osobnych ścieżkach pierwsza to gra, druga to mikrofon.
    match opts.audio {
        AudioMode::Mute => args.extend(["-map", "0:v:0", "-an"].into_iter().map(String::from)),
        AudioMode::GameOnly => args.extend(["-map", "0:v:0", "-map", "0:a:0"].into_iter().map(String::from)),
        AudioMode::MicOnly => args.extend(["-map", "0:v:0", "-map", "0:a:1"].into_iter().map(String::from)),
        AudioMode::All => args.extend(["-map", "0"].into_iter().map(String::from)),
    }
    // Bez jawnego `-c` FFmpeg re-kodowałby domyślnym koderem — szybki tryb musi kopiować.
    if !opts.precise {
        args.extend(["-c", "copy"].into_iter().map(String::from));
    } else {
        args.extend(video_args.iter().cloned());
        if opts.audio != AudioMode::Mute {
            args.extend(["-c:a", "copy"].into_iter().map(String::from));
        }
    }
    if let Some(volume) = volume_filter(&opts) {
        // Filtr audio wymaga re-kodowania dźwięku; wideo nadal może być kopiowane.
        args.extend(["-af", &volume, "-c:a", "aac", "-b:a", "160k"].into_iter().map(String::from));
    }
    if !caption.is_empty() {
        args.extend(["-vf", caption].into_iter().map(String::from));
    }
    args.extend(["-movflags", "+faststart"].into_iter().map(String::from));
    args
}

/// Cuts `[from, to)` out of a saved clip. Stream copy: no re-encode, so the
/// cut snaps to the nearest keyframe (at most one GOP earlier).
pub fn trim(
    ff: &Ffmpeg,
    source: &Path,
    from: f64,
    to: Option<f64>,
    title: Option<&str>,
) -> Result<PathBuf, String> {
    trim_with_options(
        ff,
        &Config::default(),
        source,
        from,
        to,
        title,
        TrimOptions::default(),
    )
}

/// Eksport wycinka z opcjami dokładności i dźwięku.
pub fn trim_with_options(
    ff: &Ffmpeg,
    cfg: &Config,
    source: &Path,
    from: f64,
    to: Option<f64>,
    title: Option<&str>,
    opts: TrimOptions,
) -> Result<PathBuf, String> {
    let from = from.max(0.0);
    let duration = match to {
        Some(end) if end > from => Some(end - from),
        Some(_) => return Err(String::from("`--to` musi byc wieksze od `--from`")),
        None => None,
    };
    let caption = caption_filter(&opts.caption, opts.caption_top, source)?;
    // Napis wymaga przerobienia obrazu — szybkie kopiowanie strumieni tu nie działa.
    let opts = if !caption.is_empty() {
        TrimOptions {
            precise: true,
            ..opts
        }
    } else {
        opts
    };
    let stem = source
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| String::from("clip"));
    let mut suffix = match title {
        Some(title) => fsutil::sanitize_title(title),
        None => match duration {
            Some(duration) => format!("trim-{:.0}-{:.0}", from, from + duration),
            None => format!("trim-od-{:.0}", from),
        },
    };
    append_export_suffix(&mut suffix, &opts);
    if !caption.is_empty() {
        suffix.push_str("-napis");
    }
    let out = fsutil::unique_path(
        source.parent().unwrap_or_else(|| Path::new(".")),
        &format!("{}_{}", stem, suffix),
        "mp4",
    );
    let video_args = if opts.precise {
        encoder_args(precise_encoder(ff, cfg), cfg.quality)
    } else {
        Vec::new()
    };
    let mut command = Command::new(&ff.path);
    command.args(trim_args(from, duration, &opts, &video_args, source, &caption));
    command.arg(&out);
    let output = command
        .output()
        .map_err(|e| format!("nie mozna uruchomic FFmpeg: {}", e))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let short: String = err.trim().chars().take(200).collect();
        return Err(format!("ciecie nie powiodlo sie: {}", short));
    }
    Ok(out)
}

/// Czysta funkcja budująca argumenty FFmpeg dla edycji z filtrem:
/// usunięcie zakresu `[from, to)` albo zmiana prędkości wycinka.
/// `<out>` dopisuje wywołujący.
pub fn edit_args(
    from: f64,
    to: f64,
    speed: f64,
    remove: bool,
    opts: &TrimOptions,
    video_args: &[String],
    source: &Path,
    audio_separate: bool,
    caption: &str,
) -> Vec<String> {
    let mut args: Vec<String> = ["-hide_banner", "-v", "error", "-y", "-nostdin"]
        .into_iter()
        .map(String::from)
        .collect();
    let (audio_input, audio_prefix) = match opts.audio {
        AudioMode::Mute => (None, ""),
        AudioMode::GameOnly => (Some("[0:a:0]"), ""),
        AudioMode::MicOnly => (Some("[0:a:1]"), ""),
        AudioMode::All if audio_separate => (
            Some("[0:a:0][0:a:1]amix=inputs=2:duration=first:normalize=0"),
            ",",
        ),
        AudioMode::All => (Some("[0:a:0]"), ""),
    };
    let vf_base = if remove {
        let lo = from.min(to);
        let hi = from.max(to);
        format!(
            "[0:v]trim=start=0:end={:.3},setpts=PTS-STARTPTS[v0];[0:v]trim=start={:.3},setpts=PTS-STARTPTS[v1];[v0][v1]concat=n=2:v=1:a=0,setpts=N/FRAME_RATE/TB",
            lo, hi
        )
    } else {
        format!("[0:v]setpts=PTS/{:.3}", speed.abs().max(0.25))
    };
    let vf = if caption.is_empty() {
        if remove {
            format!("{}[v]", vf_base)
        } else {
            format!("{},setpts=N/FRAME_RATE/TB[v]", vf_base)
        }
    } else {
        format!("{},{}{}", vf_base, caption, "[v]")
    };
    let mut graph = vf;
    if let Some(input) = audio_input {
        if remove {
            let lo = from.min(to);
            let hi = from.max(to);
            graph.push(';');
            graph.push_str(&format!(
                "{}atrim=start=0:end={:.3},asetpts=PTS-STARTPTS[a0];{}atrim=start={:.3},asetpts=PTS-STARTPTS[a1];[a0][a1]concat=n=2:v=0:a=1",
                input, lo, input, hi
            ));
            if let Some(volume) = volume_filter(opts) {
                graph.push(',');
                graph.push_str(&volume);
            }
            graph.push_str("[a]");
        } else {
            graph.push(';');
            graph.push_str(input);
            graph.push_str(audio_prefix);
            graph.push_str(&format!("atempo={:.3}", speed.abs().max(0.25)));
            if let Some(volume) = volume_filter(opts) {
                graph.push(',');
                graph.push_str(&volume);
            }
            graph.push_str("[a]");
        }
    }
    if !remove && from > 0.0 {
        args.push("-ss".into());
        args.push(format!("{:.3}", from));
    }
    args.push("-i".into());
    args.push(source.to_string_lossy().into_owned());
    if !remove && to > from {
        args.push("-t".into());
        args.push(format!("{:.3}", to - from));
    }
    args.push("-filter_complex".into());
    args.push(graph);
    args.extend(["-map", "[v]"].into_iter().map(String::from));
    if opts.audio == AudioMode::Mute {
        args.push("-an".into());
    } else {
        args.extend(
            ["-map", "[a]", "-c:a", "aac", "-b:a", "160k"]
                .into_iter()
                .map(String::from),
        );
    }
    args.extend(video_args.iter().cloned());
    args.extend(["-movflags", "+faststart"].into_iter().map(String::from));
    args
}

/// Edycja klipu w oknie: usunięcie środka albo zmiana prędkości wycinka.
/// Zwykłe przycinanie (`speed == 1.0`, `remove == false`) nadal używa szybkiego remuxu.
pub fn edit_clip(
    ff: &Ffmpeg,
    cfg: &Config,
    source: &Path,
    from: f64,
    to: f64,
    title: Option<&str>,
    opts: &TrimOptions,
    speed: f64,
    remove: bool,
) -> Result<PathBuf, String> {
    let from = from.max(0.0);
    let to = to.max(0.0);
    if !remove && (speed - 1.0).abs() < 0.01 {
        return trim_with_options(
            ff,
            cfg,
            source,
            from,
            if to > from { Some(to) } else { None },
            title,
            opts.clone(),
        );
    }
    if remove && to <= from + 0.2 {
        return Err(String::from("Wybrany fragment do usunięcia jest zbyt krótki."));
    }
    let opts = TrimOptions {
        precise: true,
        ..opts.clone()
    };
    let caption = caption_filter(&opts.caption, opts.caption_top, source)?;
    let stem = source
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| String::from("clip"));
    let mut suffix = match title {
        Some(title) => fsutil::sanitize_title(title),
        None if remove => format!("bez-{:.0}-{:.0}", from, to),
        None => format!("predkosc-{:.2}x-{:.0}-{:.0}", speed, from, to).replace('.', "_"),
    };
    append_export_suffix(&mut suffix, &opts);
    if !caption.is_empty() {
        suffix.push_str("-napis");
    }
    let out = fsutil::unique_path(
        source.parent().unwrap_or_else(|| Path::new(".")),
        &format!("{}_{}", stem, suffix),
        "mp4",
    );
    let video_args = encoder_args(precise_encoder(ff, cfg), cfg.quality);
    let mut command = Command::new(&ff.path);
    command.args(edit_args(
        from,
        to,
        speed,
        remove,
        &opts,
        &video_args,
        source,
        cfg.audio_separate,
        &caption,
    ));
    command.arg(&out);
    let output = command
        .output()
        .map_err(|e| format!("nie mozna uruchomic FFmpeg: {}", e))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let short: String = err.trim().chars().take(200).collect();
        return Err(format!("edycja nie powiodla sie: {}", short));
    }
    Ok(out)
}

/// Eksport wycinka `[from, to)` do GIF-a.
///
/// Dwie fazy w jednym przebiegu FFmpeg: `palettegen` liczy optymalną paletę
/// z 256 kolorami dla tego materiału, `paletteuse` nanosi ją z ditheringiem.
/// Bez tego GIF ma pasy zamiast gradientów. Domyślnie 15 kl./s i 480 px —
/// powyżej tego GIF rośnie do dziesiątek megabajtów bez widocznej poprawy.
pub fn export_gif(
    ff: &Ffmpeg,
    source: &Path,
    from: f64,
    to: Option<f64>,
    fps: u32,
    width: u32,
) -> Result<PathBuf, String> {
    let from = from.max(0.0);
    let duration = match to {
        Some(end) if end > from => Some(end - from),
        Some(_) => return Err(String::from("koniec wycinka musi być większy od początku")),
        None => None,
    };
    let fps = fps.clamp(5, 30);
    let width = width.clamp(160, 960) / 2 * 2;
    let stem = source
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| String::from("clip"));
    let suffix = match duration {
        Some(duration) => format!("gif-{:.0}-{:.0}", from, from + duration),
        None => format!("gif-od-{:.0}", from),
    };
    let out = source.with_file_name(format!("{stem}_{suffix}.gif"));
    let filter = format!(
        "fps={fps},scale={width}:-2:flags=lanczos,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a"
    );
    let mut command = Command::new(&ff.path);
    command.args(["-hide_banner", "-v", "error", "-y", "-nostdin"]);
    if from > 0.0 {
        command.arg("-ss").arg(format!("{from:.3}"));
    }
    command.arg("-i").arg(source);
    if let Some(duration) = duration {
        command.arg("-t").arg(format!("{duration:.3}"));
    }
    command.args(["-filter_complex", &filter, "-loop", "0"]);
    command.arg(&out);
    let output = command
        .output()
        .map_err(|e| format!("nie można uruchomić FFmpeg: {e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let short: String = err.trim().chars().take(200).collect();
        return Err(format!("eksport GIF nie powiódł się: {short}"));
    }
    if !out.is_file() {
        return Err(String::from("FFmpeg nie utworzył pliku GIF"));
    }
    Ok(out)
}

/// Ustawia klatkę okładki (miniaturę) klipu na wybrany moment.
///
/// Zapisuje `plik.jpg` obok klipu — dokładnie ten plik, który biblioteka
/// pokazuje na kartach, więc zmiana jest widoczna od razu po odświeżeniu.
pub fn set_poster(ff: &Ffmpeg, source: &Path, at: f64) -> Result<PathBuf, String> {
    let out = thumbnail_path(source);
    let seek = if at.is_finite() && at > 0.0 { at } else { 0.0 };
    let mut command = Command::new(&ff.path);
    command.args(["-hide_banner", "-v", "error", "-y", "-nostdin"]);
    command.arg("-ss").arg(format!("{seek:.3}"));
    command.arg("-i").arg(source);
    command.args(["-frames:v", "1", "-vf", "scale=960:-2", "-q:v", "3"]);
    command.arg(&out);
    let output = command
        .output()
        .map_err(|e| format!("nie można uruchomić FFmpeg: {e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let short: String = err.trim().chars().take(200).collect();
        return Err(format!("nie udało się zapisać okładki: {short}"));
    }
    if !out.is_file() {
        return Err(String::from("FFmpeg nie utworzył pliku okładki"));
    }
    Ok(out)
}

/// Deletes the clip together with its sidecar and thumbnail.
/// Ustawia/usuwa metadaną `favorite` w sidecarze klipu (album „Ulubione”).
pub fn set_favorite(path: &Path, favorite: bool) -> Result<(), String> {
    let sidecar = sidecar_path(path);
    let text = std::fs::read_to_string(&sidecar)
        .map_err(|e| format!("brak metadanych klipu: {e}"))?;
    let mut out = String::with_capacity(text.len() + 20);
    let mut found = false;
    for line in text.lines() {
        if line.trim_start().starts_with("\"favorite\":") {
            found = true;
            out.push_str(&format!("  \"favorite\": {favorite},"));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    if !found {
        if let Some(close) = out.rfind('}') {
            out.insert_str(close, &format!("  \"favorite\": {favorite},\n"));
        } else {
            out.push_str(&format!("{{\n  \"favorite\": {favorite}\n}}\n"));
        }
    }
    std::fs::write(&sidecar, out).map_err(|e| format!("nie moge zapisac metadanych: {e}"))
}

/// Katalog kosza („Ostatnio usunięte”) wewnątrz biblioteki klipów.
pub fn trash_dir(cfg: &Config) -> PathBuf {
    cfg.output_dir.join(".trash")
}

/// Przenosi klip (z metadanymi i miniaturą) do kosza zamiast kasować.
pub fn trash_clip(cfg: &Config, path: &Path) -> Result<PathBuf, String> {
    let dir = trash_dir(cfg);
    std::fs::create_dir_all(&dir).map_err(|e| format!("nie moge utworzyc kosza: {e}"))?;
    let name = path
        .file_name()
        .map(|name| name.to_owned())
        .ok_or_else(|| String::from("klip bez nazwy"))?;
    let mut target = dir.join(&name);
    let mut counter = 1;
    while target.exists() {
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_else(|| String::from("clip"));
        target = dir.join(format!("{stem}-{counter}.mp4"));
        counter += 1;
    }
    std::fs::rename(path, &target).map_err(|e| format!("nie moge przeniesc klipu: {e}"))?;
    for (from, to) in [
        (sidecar_path(path), sidecar_path(&target)),
        (thumbnail_path(path), thumbnail_path(&target)),
    ] {
        if from.exists() {
            let _ = std::fs::rename(&from, &to);
        }
    }
    Ok(target)
}

/// Przywraca klip z kosza do biblioteki.
pub fn restore_clip(cfg: &Config, path: &Path) -> Result<PathBuf, String> {
    let target = cfg.output_dir.join(
        path.file_name()
            .map(|name| name.to_owned())
            .ok_or_else(|| String::from("klip bez nazwy"))?,
    );
    if target.exists() {
        return Err(format!("{} juz istnieje w bibliotece", target.display()));
    }
    std::fs::rename(path, &target).map_err(|e| format!("nie moge przywrocic klipu: {e}"))?;
    for (from, to) in [
        (sidecar_path(path), sidecar_path(&target)),
        (thumbnail_path(path), thumbnail_path(&target)),
    ] {
        if from.exists() {
            let _ = std::fs::rename(&from, &to);
        }
    }
    Ok(target)
}

pub fn remove_clip(path: &Path) -> Result<(), String> {
    for candidate in [
        path.to_path_buf(),
        sidecar_path(path),
        thumbnail_path(path),
    ] {
        if candidate.exists() {
            std::fs::remove_file(&candidate)
                .map_err(|e| format!("nie moge usunac {}: {}", candidate.display(), e))?;
        }
    }
    Ok(())
}

fn patch_sidecar_title(sidecar: &Path, title: &str) {
    let text = match std::fs::read_to_string(sidecar) {
        Ok(text) => text,
        Err(_) => return,
    };
    let mut out = String::with_capacity(text.len() + 16);
    for line in text.lines() {
        if line.trim_start().starts_with("\"title\":") {
            out.push_str(&format!("  \"title\": \"{}\",", json_escape(title)));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    let _ = std::fs::write(sidecar, out);
}

/// Renames a clip (keeping its timestamp prefix) and its sidecar/thumbnail.
pub fn rename_clip(path: &Path, new_title: &str) -> Result<PathBuf, String> {
    let title = new_title.trim();
    if title.is_empty() {
        return Err(String::from("pusta nazwa klipu"));
    }
    let safe = fsutil::sanitize_title(title);
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| String::from("clip"));
    // "2026-12-19_18-30-05_stary tytul" -> keep date + time, swap the title.
    let parts: Vec<&str> = stem.splitn(3, '_').collect();
    let new_stem = if parts.len() == 3 {
        format!("{}_{}_{}", parts[0], parts[1], safe)
    } else {
        format!("{}_{}", stem, safe)
    };
    let new_path = path.with_file_name(format!("{}.mp4", new_stem));
    if new_path.exists() {
        return Err(format!("{} juz istnieje", new_path.display()));
    }
    std::fs::rename(path, &new_path)
        .map_err(|e| format!("nie moge zmienic nazwy: {}", e))?;
    let old_sidecar = sidecar_path(path);
    let new_sidecar = sidecar_path(&new_path);
    if old_sidecar.exists() {
        let _ = std::fs::rename(&old_sidecar, &new_sidecar);
    }
    let old_thumb = thumbnail_path(path);
    if old_thumb.exists() {
        let _ = std::fs::rename(&old_thumb, thumbnail_path(&new_path));
    }
    patch_sidecar_title(&new_sidecar, title);
    Ok(new_path)
}

/// Machine readable library listing (`medal clips --json`).
pub fn clips_json(cfg: &Config) -> String {
    let mut out = String::from("[");
    for (index, clip) in list_clips(cfg).iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"file\": \"{}\",\"path\": \"{}\",\"title\": \"{}\",\"game\": \"{}\",\"seconds\": {:.3},\"bytes\": {},\"created\": \"{}\"}}",
            json_escape(&file_name(&clip.path)),
            json_escape(&clip.path.display().to_string()),
            json_escape(&clip.title),
            json_escape(&clip.game),
            clip.seconds,
            clip.bytes,
            json_escape(&clip.created),
        ));
    }
    out.push(']');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_field_reads_strings_and_numbers() {
        let text = "{\n  \"title\": \"ace \\\"1v5\\\"\",\n  \"seconds\": 30.000,\n  \"bytes\": 123\n}";
        assert_eq!(
            json_field(text, "title").as_deref(),
            Some("ace \"1v5\"")
        );
        assert_eq!(json_field(text, "seconds").as_deref(), Some("30.000"));
        assert_eq!(json_field(text, "bytes").as_deref(), Some("123"));
        assert_eq!(json_field(text, "missing"), None);
    }

    #[test]
    fn substitutes_placeholders() {
        let path = std::path::Path::new("clips/a.mp4");
        let clip = SavedClip {
            path,
            title: "ace",
            game: Some("CS2"),
            seconds: 12.5,
            bytes: 1024,
            created_unix: 0,
            pipeline: "x",
        };
        let out = substitute("cp {file} {title} {seconds} {game}", &clip, None);
        assert_eq!(out, "cp clips/a.mp4 ace 12.50 CS2");
    }

    #[test]
    fn parses_clip_index() {
        assert_eq!(parse_index("", 3), Some(0));
        assert_eq!(parse_index("last", 3), Some(0));
        assert_eq!(parse_index("2", 3), Some(1));
        assert_eq!(parse_index("9", 3), None);
    }

    #[test]
    fn edit_args_cut_middle_and_speed() {
        let video = vec!["-c:v".into(), "libx264".into(), "-crf".into(), "21".into()];
        let cut = edit_args(
            3.0,
            8.0,
            1.0,
            true,
            &TrimOptions::default(),
            &video,
            Path::new("in.mp4"),
            false,
            "",
        );
        assert!(cut.windows(2).any(|w| w[0] == "-i" && w[1] == "in.mp4"));
        assert!(!cut.contains(&String::from("-ss")));
        let graph = cut
            .windows(2)
            .find(|w| w[0] == "-filter_complex")
            .map(|w| w[1].as_str())
            .unwrap();
        assert!(graph.contains("[0:v]trim=start=0:end=3.000,setpts=PTS-STARTPTS[v0]"));
        assert!(graph.contains("[0:v]trim=start=8.000,setpts=PTS-STARTPTS[v1]"));
        assert!(graph.contains("[v0][v1]concat=n=2:v=1:a=0,setpts=N/FRAME_RATE/TB[v]"));
        assert!(graph.contains("[0:a:0]atrim=start=0:end=3.000,asetpts=PTS-STARTPTS[a0]"));
        assert!(graph.contains("[0:a:0]atrim=start=8.000,asetpts=PTS-STARTPTS[a1]"));
        assert!(cut.windows(2).any(|w| w[0] == "-map" && w[1] == "[v]"));
        assert!(cut.windows(2).any(|w| w[0] == "-c:a" && w[1] == "aac"));

        let slow = edit_args(
            1.0,
            6.0,
            0.5,
            false,
            &TrimOptions { audio: AudioMode::Mute, ..TrimOptions::default() },
            &video,
            Path::new("in.mp4"),
            false,
            "",
        );
        assert!(slow.windows(2).any(|w| w[0] == "-ss" && w[1] == "1.000"));
        assert!(slow.windows(2).any(|w| w[0] == "-t" && w[1] == "5.000"));
        let slow_graph = slow
            .windows(2)
            .find(|w| w[0] == "-filter_complex")
            .map(|w| w[1].as_str())
            .unwrap();
        assert!(slow_graph.contains("[0:v]setpts=PTS/0.500,setpts=N/FRAME_RATE/TB[v]"));
        assert!(slow.contains(&String::from("-an")));
        assert!(!slow_graph.contains("[0:a"));
    }

    #[cfg(windows)]
    #[test]
    fn caption_filter_escapes_windows_path() {
        let filter = caption_filter("ACE 1v5", false, Path::new("clips/test.mp4")).unwrap();
        assert!(filter.starts_with("drawtext=fontfile="));
        assert!(filter.contains("'C\\:/Windows/Fonts/"));
        assert!(filter.contains(":textfile='"));
        assert!(filter.contains("y=h-text_h-24"));
        assert_eq!(
            caption_filter("", false, Path::new("clips/test.mp4")).unwrap(),
            ""
        );
    }

    #[test]
    fn storyboard_path_is_stable_and_scoped_to_clip() {
        let a = Path::new("clips/2026-12-23_12-00-00_test.mp4");
        let b = Path::new("clips/2026-12-23_13-00-00_other.mp4");
        let path = storyboard_path(a);
        assert_eq!(path, storyboard_path(a));
        assert_ne!(path, storyboard_path(b));
        assert_eq!(path.extension().and_then(|e| e.to_str()), Some("jpg"));
        assert!(path.parent().unwrap().ends_with("storyboards"));
    }

    #[test]
    fn trim_args_keep_fast_copy_by_default() {
        let args = trim_args(
            2.5,
            Some(10.0),
            &TrimOptions::default(),
            &[],
            Path::new("in.mp4"),
            "",
        );
        assert!(args.windows(3).any(|w| w[0] == "-i" && w[1] == "in.mp4" && w[2] == "-t"));
        assert!(args.windows(2).any(|w| w[0] == "-ss" && w[1] == "2.500"));
        assert!(args.windows(2).any(|w| w[0] == "-t" && w[1] == "10.000"));
        assert!(args.windows(2).any(|w| w[0] == "-c" && w[1] == "copy"));
    }

    #[test]
    fn trim_args_precise_and_audio_options() {
        let video = vec!["-c:v".into(), "h264_nvenc".into(), "-cq".into(), "21".into()];
        let args = trim_args(
            1.0,
            Some(4.0),
            &TrimOptions {
                precise: true,
                audio: AudioMode::GameOnly,
                ..TrimOptions::default()
            },
            &video,
            Path::new("in.mp4"),
            "",
        );
        assert!(args.windows(2).any(|w| w[0] == "-map" && w[1] == "0:v:0"));
        assert!(args.windows(2).any(|w| w[0] == "-map" && w[1] == "0:a:0"));
        assert!(args.windows(2).any(|w| w[0] == "-c:v" && w[1] == "h264_nvenc"));
        assert!(args.windows(2).any(|w| w[0] == "-c:a" && w[1] == "copy"));

        let muted = trim_args(
            0.0,
            None,
            &TrimOptions {
                audio: AudioMode::Mute,
                ..TrimOptions::default()
            },
            &[],
            Path::new("in.mp4"),
            "",
        );
        assert!(muted.contains(&String::from("-an")));
        assert!(muted.windows(2).any(|w| w[0] == "-c" && w[1] == "copy"));
        assert!(!muted.contains(&String::from("-ss")));
    }

    #[test]
    fn audio_modes_and_volume() {
        let only_mic = trim_args(
            0.0,
            None,
            &TrimOptions {
                audio: AudioMode::MicOnly,
                ..TrimOptions::default()
            },
            &[],
            Path::new("in.mp4"),
            "",
        );
        assert!(only_mic.windows(2).any(|w| w[0] == "-map" && w[1] == "0:a:1"));

        let loud = trim_args(
            0.0,
            None,
            &TrimOptions {
                volume_pct: 150,
                ..TrimOptions::default()
            },
            &[],
            Path::new("in.mp4"),
            "",
        );
        assert!(loud.windows(2).any(|w| w[0] == "-af" && w[1] == "volume=1.50"));
        assert!(loud.windows(2).any(|w| w[0] == "-c:a" && w[1] == "aac"));
        assert!(loud.windows(2).any(|w| w[0] == "-c" && w[1] == "copy"));

        let sep = edit_args(
            0.0,
            0.0,
            2.0,
            false,
            &TrimOptions::default(),
            &[],
            Path::new("in.mp4"),
            true,
            "",
        );
        let graph = sep
            .windows(2)
            .find(|w| w[0] == "-filter_complex")
            .map(|w| w[1].as_str())
            .unwrap();
        assert!(graph.contains("amix=inputs=2"));
        assert!(graph.contains("atempo=2.000"));
    }
}
