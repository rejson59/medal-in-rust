//! Builds the FFmpeg capture + encode pipeline.
//!
//! Design goals, in order:
//!  1. never stall the game thread — capture and encode run in their own
//!     process/threads and we only ever read a compressed byte stream;
//!  2. stay on the GPU end to end (D3D11 duplication -> NVENC/AMF/QSV or
//!     DRM/X11 -> CUDA/VAAPI) so the CPU does no scaling or colour conversion;
//!  3. constant quality instead of a fixed bitrate, so motion-heavy scenes do
//!     not turn into mush.

use crate::audio;
use crate::config::Config;
use std::path::PathBuf;
use std::process::Command;

/// Codec family requested by `[encode] codec`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    H264,
    Hevc,
    Av1,
}

impl Codec {
    pub fn parse(text: &str) -> Option<Codec> {
        match text.trim().to_ascii_lowercase().as_str() {
            "" | "h264" | "avc" | "avc1" => Some(Codec::H264),
            "hevc" | "h265" | "hvc1" | "hev1" => Some(Codec::Hevc),
            "av1" | "av01" => Some(Codec::Av1),
            _ => None,
        }
    }

    pub fn from_config(cfg: &Config) -> Codec {
        Codec::parse(&cfg.codec).unwrap_or(Codec::H264)
    }

    pub fn label(self) -> &'static str {
        match self {
            Codec::H264 => "H.264",
            Codec::Hevc => "HEVC/H.265",
            Codec::Av1 => "AV1",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncoderKind {
    NvencH264,
    NvencHevc,
    NvencAv1,
    AmfH264,
    AmfHevc,
    AmfAv1,
    QsvH264,
    QsvHevc,
    QsvAv1,
    VaapiH264,
    VaapiHevc,
    VaapiAv1,
    VideoToolbox,
    X264,
    X265,
    SvtAv1,
}

impl EncoderKind {
    pub fn codec(self) -> &'static str {
        match self {
            EncoderKind::NvencH264 => "h264_nvenc",
            EncoderKind::NvencHevc => "hevc_nvenc",
            EncoderKind::NvencAv1 => "av1_nvenc",
            EncoderKind::AmfH264 => "h264_amf",
            EncoderKind::AmfHevc => "hevc_amf",
            EncoderKind::AmfAv1 => "av1_amf",
            EncoderKind::QsvH264 => "h264_qsv",
            EncoderKind::QsvHevc => "hevc_qsv",
            EncoderKind::QsvAv1 => "av1_qsv",
            EncoderKind::VaapiH264 => "h264_vaapi",
            EncoderKind::VaapiHevc => "hevc_vaapi",
            EncoderKind::VaapiAv1 => "av1_vaapi",
            EncoderKind::VideoToolbox => "h264_videotoolbox",
            EncoderKind::X264 => "libx264",
            EncoderKind::X265 => "libx265",
            EncoderKind::SvtAv1 => "libsvtav1",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            EncoderKind::NvencH264 => "NVENC H.264 (GPU)",
            EncoderKind::NvencHevc => "NVENC HEVC (GPU)",
            EncoderKind::NvencAv1 => "NVENC AV1 (GPU)",
            EncoderKind::AmfH264 => "AMD AMF H.264 (GPU)",
            EncoderKind::AmfHevc => "AMD AMF HEVC (GPU)",
            EncoderKind::AmfAv1 => "AMD AMF AV1 (GPU)",
            EncoderKind::QsvH264 => "Intel QuickSync H.264 (GPU)",
            EncoderKind::QsvHevc => "Intel QuickSync HEVC (GPU)",
            EncoderKind::QsvAv1 => "Intel QuickSync AV1 (GPU)",
            EncoderKind::VaapiH264 => "VA-API H.264 (GPU)",
            EncoderKind::VaapiHevc => "VA-API HEVC (GPU)",
            EncoderKind::VaapiAv1 => "VA-API AV1 (GPU)",
            EncoderKind::VideoToolbox => "VideoToolbox H.264 (GPU)",
            EncoderKind::X264 => "x264 (CPU)",
            EncoderKind::X265 => "x265 (CPU)",
            EncoderKind::SvtAv1 => "SVT-AV1 (CPU)",
        }
    }

    pub fn family(self) -> Codec {
        match self {
            EncoderKind::NvencH264
            | EncoderKind::AmfH264
            | EncoderKind::QsvH264
            | EncoderKind::VaapiH264
            | EncoderKind::VideoToolbox
            | EncoderKind::X264 => Codec::H264,
            EncoderKind::NvencHevc | EncoderKind::AmfHevc | EncoderKind::QsvHevc
            | EncoderKind::VaapiHevc | EncoderKind::X265 => Codec::Hevc,
            EncoderKind::NvencAv1
            | EncoderKind::AmfAv1
            | EncoderKind::QsvAv1
            | EncoderKind::VaapiAv1
            | EncoderKind::SvtAv1 => Codec::Av1,
        }
    }

    pub fn is_hevc(self) -> bool {
        self.family() == Codec::Hevc
    }

    pub fn is_nvenc(self) -> bool {
        matches!(
            self,
            EncoderKind::NvencH264 | EncoderKind::NvencHevc | EncoderKind::NvencAv1
        )
    }

    pub fn needs_hwupload(self) -> bool {
        matches!(
            self,
            EncoderKind::VaapiH264 | EncoderKind::VaapiHevc | EncoderKind::VaapiAv1
        )
    }

    #[allow(dead_code)]
    pub fn is_cpu(self) -> bool {
        matches!(
            self,
            EncoderKind::X264 | EncoderKind::X265 | EncoderKind::SvtAv1
        )
    }

    pub fn from_name(name: &str) -> Option<EncoderKind> {
        match name.trim().to_ascii_lowercase().as_str() {
            "nvenc" | "h264_nvenc" | "nvidia" => Some(EncoderKind::NvencH264),
            "nvenc_hevc" | "hevc_nvenc" => Some(EncoderKind::NvencHevc),
            "nvenc_av1" | "av1_nvenc" => Some(EncoderKind::NvencAv1),
            "amf" | "h264_amf" | "amd" => Some(EncoderKind::AmfH264),
            "amf_hevc" | "hevc_amf" => Some(EncoderKind::AmfHevc),
            "amf_av1" | "av1_amf" => Some(EncoderKind::AmfAv1),
            "qsv" | "h264_qsv" | "intel" => Some(EncoderKind::QsvH264),
            "qsv_hevc" | "hevc_qsv" => Some(EncoderKind::QsvHevc),
            "qsv_av1" | "av1_qsv" => Some(EncoderKind::QsvAv1),
            "vaapi" | "h264_vaapi" => Some(EncoderKind::VaapiH264),
            "vaapi_hevc" | "hevc_vaapi" => Some(EncoderKind::VaapiHevc),
            "vaapi_av1" | "av1_vaapi" => Some(EncoderKind::VaapiAv1),
            "videotoolbox" | "h264_videotoolbox" | "vt" => Some(EncoderKind::VideoToolbox),
            "x264" | "libx264" | "cpu" => Some(EncoderKind::X264),
            "x265" | "libx265" => Some(EncoderKind::X265),
            "svtav1" | "libsvtav1" | "av1" => Some(EncoderKind::SvtAv1),
            _ => None,
        }
    }
}

#[cfg(windows)]
const AUTO_H264: &[(&str, EncoderKind)] = &[
    ("h264_nvenc", EncoderKind::NvencH264),
    ("h264_amf", EncoderKind::AmfH264),
    ("h264_qsv", EncoderKind::QsvH264),
    ("libx264", EncoderKind::X264),
];

#[cfg(windows)]
const AUTO_HEVC: &[(&str, EncoderKind)] = &[
    ("hevc_nvenc", EncoderKind::NvencHevc),
    ("hevc_amf", EncoderKind::AmfHevc),
    ("hevc_qsv", EncoderKind::QsvHevc),
    ("libx265", EncoderKind::X265),
];

#[cfg(windows)]
const AUTO_AV1: &[(&str, EncoderKind)] = &[
    ("av1_nvenc", EncoderKind::NvencAv1),
    ("av1_amf", EncoderKind::AmfAv1),
    ("av1_qsv", EncoderKind::QsvAv1),
    ("libsvtav1", EncoderKind::SvtAv1),
];

#[cfg(target_os = "macos")]
const AUTO_H264: &[(&str, EncoderKind)] = &[
    ("h264_videotoolbox", EncoderKind::VideoToolbox),
    ("libx264", EncoderKind::X264),
];

#[cfg(target_os = "macos")]
const AUTO_HEVC: &[(&str, EncoderKind)] = &[
    ("hevc_videotoolbox", EncoderKind::VideoToolbox),
    ("libx265", EncoderKind::X265),
];

#[cfg(target_os = "macos")]
const AUTO_AV1: &[(&str, EncoderKind)] = &[("libsvtav1", EncoderKind::SvtAv1)];

#[cfg(all(unix, not(target_os = "macos")))]
const AUTO_H264: &[(&str, EncoderKind)] = &[
    ("h264_nvenc", EncoderKind::NvencH264),
    ("h264_vaapi", EncoderKind::VaapiH264),
    ("h264_qsv", EncoderKind::QsvH264),
    ("libx264", EncoderKind::X264),
];

#[cfg(all(unix, not(target_os = "macos")))]
const AUTO_HEVC: &[(&str, EncoderKind)] = &[
    ("hevc_nvenc", EncoderKind::NvencHevc),
    ("hevc_vaapi", EncoderKind::VaapiHevc),
    ("hevc_qsv", EncoderKind::QsvHevc),
    ("libx265", EncoderKind::X265),
];

#[cfg(all(unix, not(target_os = "macos")))]
const AUTO_AV1: &[(&str, EncoderKind)] = &[
    ("av1_nvenc", EncoderKind::NvencAv1),
    ("av1_vaapi", EncoderKind::VaapiAv1),
    ("av1_qsv", EncoderKind::QsvAv1),
    ("libsvtav1", EncoderKind::SvtAv1),
];

fn auto_candidates(codec: Codec) -> &'static [(&'static str, EncoderKind)] {
    match codec {
        Codec::H264 => AUTO_H264,
        Codec::Hevc => AUTO_HEVC,
        Codec::Av1 => AUTO_AV1,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Ddagrab,
    Gdigrab,
    X11Grab,
    Kmsgrab,
    AvFoundation,
    /// Frames read from a helper process on stdin (`capture.input_pipe`).
    Pipe,
    /// Fully user supplied input arguments (`capture_backend = "custom"`).
    Custom,
    /// Synthetic source, used by `medal selftest` / `medal bench`.
    Synthetic,
}

impl Backend {
    pub fn label(self) -> &'static str {
        match self {
            Backend::Ddagrab => "DXGI Desktop Duplication (GPU)",
            Backend::Gdigrab => "GDI (CPU fallback)",
            Backend::X11Grab => "X11 (XShm)",
            Backend::Kmsgrab => "KMS/DRM (GPU)",
            Backend::AvFoundation => "AVFoundation",
            Backend::Pipe => "pipe (helper -> rawvideo -> stdin)",
            Backend::Custom => "custom (wlasne argumenty)",
            Backend::Synthetic => "testsrc2 (syntetyczny)",
        }
    }
}

#[derive(Clone)]
pub struct Ffmpeg {
    pub path: PathBuf,
    pub version: String,
    pub encoders: Vec<String>,
    /// `encoder -> can it really start here?` (probing costs one tiny ffmpeg run).
    pub(crate) verified: std::sync::Arc<std::sync::Mutex<Vec<(String, bool)>>>,
}

impl Ffmpeg {
    pub fn detect(cfg: &Config) -> Result<Ffmpeg, String> {
        let path = find_binary(&cfg.ffmpeg_path).ok_or_else(|| {
            format!(
                "nie znaleziono FFmpeg („{}”).\n\
                 Zainstaluj: Windows `winget install Gyan.FFmpeg`, \
                 macOS `brew install ffmpeg`, Linux `sudo apt install ffmpeg`.\n\
                 Albo ustaw sciezke w medal.toml: ffmpeg_path = \"C:/ffmpeg/bin/ffmpeg.exe\"",
                cfg.ffmpeg_path
            )
        })?;
        let version = Command::new(&path)
            .args(["-hide_banner", "-version"])
            .output()
            .map_err(|e| format!("nie mozna uruchomic FFmpeg: {}", e))
            .map(|out| {
                String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .next()
                    .unwrap_or("ffmpeg")
                    .to_string()
            })?;
        let encoders = Command::new(&path)
            .args(["-hide_banner", "-encoders"])
            .output()
            .map(|out| parse_encoders(&String::from_utf8_lossy(&out.stdout)))
            .unwrap_or_default();
        Ok(Ffmpeg {
            path,
            version,
            encoders,
            verified: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        })
    }

    /// Some FFmpeg builds advertise NVENC/AMF/QSV/VA-API on machines that have
    /// no GPU, no driver or no render node; the encoder then fails at init. We
    /// encode one 320x240 frame to find out for real (cached per process).
    pub fn encoder_works(&self, kind: EncoderKind, cfg: &Config) -> bool {
        let name = kind.codec().to_string();
        if let Ok(cache) = self.verified.lock() {
            if let Some((_, ok)) = cache.iter().find(|(key, _)| key == &name) {
                return *ok;
            }
        }
        let works = self.probe_encoder(kind, cfg);
        if let Ok(mut cache) = self.verified.lock() {
            cache.push((name, works));
        }
        works
    }

    fn probe_encoder(&self, kind: EncoderKind, cfg: &Config) -> bool {
        if !self.has_encoder(kind.codec()) {
            return false;
        }
        let mut args: Vec<String> = vec![
            String::from("-hide_banner"),
            String::from("-v"),
            String::from("error"),
            String::from("-nostdin"),
        ];
        if kind.needs_hwupload() {
            args.push(String::from("-vaapi_device"));
            args.push(cfg.vaapi_device.clone());
        }
        args.extend(
            [
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x240:rate=30",
                "-frames:v",
                "1",
            ]
            .iter()
            .map(|value| value.to_string()),
        );
        if kind.needs_hwupload() {
            args.push(String::from("-vf"));
            args.push(String::from("format=nv12,hwupload"));
        }
        args.push(String::from("-c:v"));
        args.push(String::from(kind.codec()));
        args.extend(
            ["-f", "null", "-"]
                .iter()
                .map(|value| value.to_string()),
        );
        Command::new(&self.path)
            .args(&args)
            .stdin(std::process::Stdio::null())
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    pub fn has_encoder(&self, name: &str) -> bool {
        self.encoders.iter().any(|e| e == name)
    }

    pub fn encoder_count(&self) -> usize {
        self.encoders.len()
    }

    pub fn has_filter(&self, name: &str) -> bool {
        self.probe("filter", name)
    }

    fn probe(&self, kind: &str, name: &str) -> bool {
        let arg = format!("{}={}", kind, name);
        let output = match Command::new(&self.path)
            .args(["-hide_banner", "-h", arg.as_str()])
            .output()
        {
            Ok(output) => output,
            Err(_) => return false,
        };
        let mut text = String::from_utf8_lossy(&output.stdout).to_string();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        !text.contains("Unknown") && text.contains(name)
    }

    /// Capture devices (x11grab, kmsgrab, avfoundation, dshow, pulse) are
    /// *demuxers*, not filters — `-h filter=x11grab` reports "Unknown filter".
    pub fn has_demuxer(&self, name: &str) -> bool {
        self.probe("demuxer", name)
    }

    /// Runs the pipeline that `plan` describes (used by `medal selftest`).
    pub fn run_capture(&self, plan: &Plan) -> Result<std::process::Child, String> {
        self.spawn(plan, None, std::process::Stdio::null())
    }

    /// Runs the pipeline with frames/bytes fed on stdin (helper capture).
    pub fn run_capture_from_stdin(
        &self,
        plan: &Plan,
        stdin: std::process::Stdio,
    ) -> Result<std::process::Child, String> {
        self.spawn(plan, None, stdin)
    }

    /// Same, but also asks FFmpeg to dump `-progress` blocks into `progress`
    /// so the caller can report fps / speed / dropped frames.
    pub fn run_capture_progress(
        &self,
        plan: &Plan,
        progress: &std::path::Path,
    ) -> Result<std::process::Child, String> {
        self.spawn(plan, Some(progress), std::process::Stdio::null())
    }

    fn spawn(
        &self,
        plan: &Plan,
        progress: Option<&std::path::Path>,
        stdin: std::process::Stdio,
    ) -> Result<std::process::Child, String> {
        let mut args: Vec<String> = Vec::with_capacity(plan.args.len() + 2);
        if let Some(path) = progress {
            // Global option: must come before the output, safest at the front.
            args.push(String::from("-progress"));
            args.push(path.display().to_string());
        }
        args.extend(plan.args.iter().cloned());
        Command::new(&self.path)
            .args(&args)
            .stdin(stdin)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| format!("nie mozna uruchomic FFmpeg: {}", e))
    }
}

fn parse_encoders(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            continue;
        }
        // Lines look like: " V....D h264_nvenc   NVIDIA NVENC H.264 encoder"
        let mut parts = trimmed.split_whitespace();
        let flags = match parts.next() {
            Some(f) => f,
            None => continue,
        };
        if flags.len() < 5 || !(flags.starts_with('V') || flags.starts_with('A')) {
            continue;
        }
        if let Some(name) = parts.next() {
            if name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            {
                out.push(name.to_string());
            }
        }
    }
    out
}

/// Miejsca, w których FFmpeg ląduje po typowych instalacjach na Windows.
/// Sprawdzamy je, gdy nie ma go w `PATH` — użytkownik nie musi nic wpisywać.
fn common_locations(name: &str) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let local = PathBuf::from(local);
        dirs.push(local.join("Microsoft/WinGet/Links"));
        // Paczki winget/scoop/choco trzymają binarkę w podkatalogu.
        for root in [
            local.join("Microsoft/WinGet/Packages"),
            local.join("ffmpeg/bin"),
            local.join("Programs/ffmpeg/bin"),
            local.join("scoop/shims"),
        ] {
            dirs.push(root.clone());
            if let Ok(entries) = std::fs::read_dir(&root) {
                for entry in entries.flatten() {
                    dirs.push(entry.path());
                    dirs.push(entry.path().join("bin"));
                }
            }
        }
    }
    for var in ["ProgramFiles", "ProgramFiles(x86)", "ProgramData"] {
        if let Some(base) = std::env::var_os(var) {
            dirs.push(PathBuf::from(base).join("ffmpeg/bin"));
        }
    }
    if let Some(choco) = std::env::var_os("ChocolateyInstall") {
        dirs.push(PathBuf::from(choco).join("bin"));
    }
    dirs.push(PathBuf::from("C:/ffmpeg/bin"));
    let exts: &[&str] = if cfg!(windows) { &["", ".exe"] } else { &[""] };
    let mut found = Vec::new();
    for dir in dirs {
        for ext in exts {
            let candidate = dir.join(format!("{name}{ext}"));
            if candidate.is_file() {
                found.push(candidate);
            }
        }
    }
    found
}

/// Szuka FFmpeg w typowych miejscach instalacji (bez zaglądania do `PATH`).
/// Wynik zapisujemy w `medal.toml`, więc kolejne uruchomienia są natychmiastowe.
pub fn discover() -> Option<PathBuf> {
    // Najpierw własny katalog narzędzi — tam trafia FFmpeg pobrany z GitHuba.
    if let Some(found) = crate::ffmpeg_fetch::installed() {
        return Some(found);
    }
    if let Some(found) = common_locations("ffmpeg").into_iter().next() {
        return Some(found);
    }
    find_binary("ffmpeg")
}

pub fn find_binary(name: &str) -> Option<PathBuf> {
    if let Some(found) = common_locations(name).into_iter().next() {
        return Some(found);
    }
    let is_pathy = name.contains('/') || name.contains('\\') || name.contains(':');
    if is_pathy {
        let p = PathBuf::from(name);
        return if p.is_file() { Some(p) } else { None };
    }
    let exts: Vec<&str> = if cfg!(windows) {
        vec!["", ".exe", ".cmd", ".bat"]
    } else {
        vec![""]
    };
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for ext in &exts {
            let candidate = dir.join(format!("{}{}", name, ext));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub struct Plan {
    pub args: Vec<String>,
    pub encoder: EncoderKind,
    pub backend: Backend,
    pub audio: bool,
    /// Shell command whose stdout becomes FFmpeg's stdin (`Backend::Pipe`).
    pub helper: Option<String>,
    pub summary: String,
}

struct Args(Vec<String>);

impl Args {
    fn new() -> Args {
        Args(Vec::new())
    }
    fn a(&mut self, value: impl Into<String>) -> &mut Args {
        self.0.push(value.into());
        self
    }
    fn pair(&mut self, flag: impl Into<String>, value: impl Into<String>) -> &mut Args {
        self.0.push(flag.into());
        self.0.push(value.into());
        self
    }
}

fn cpu_preset(cfg: &Config) -> String {
    let preset = cfg.preset.trim();
    // GPU presets (p1..p7) are meaningless for x264/x265.
    if preset.len() == 2
        && preset.starts_with('p')
        && preset[1..].parse::<u8>().map(|v| v <= 7).unwrap_or(false)
    {
        String::from("veryfast")
    } else if preset.is_empty() {
        String::from("veryfast")
    } else {
        preset.to_string()
    }
}

/// SVT-AV1 uses numeric presets 0 (slowest) .. 13 (fastest).
fn svt_preset(cfg: &Config) -> String {
    let preset = cfg.preset.trim();
    if !preset.is_empty() {
        if let Ok(value) = preset.parse::<u32>() {
            if value <= 13 {
                return value.to_string();
            }
        }
    }
    String::from("10")
}

fn gpu_preset(cfg: &Config) -> String {
    let preset = cfg.preset.trim();
    if preset.len() == 2
        && preset.starts_with('p')
        && preset[1..]
            .parse::<u8>()
            .map(|v| (1..=7).contains(&v))
            .unwrap_or(false)
    {
        preset.to_string()
    } else {
        String::from("p4")
    }
}

/// Splits `capture.custom_args` the way a shell would (quotes supported).
pub fn split_args(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for ch in text.chars() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else {
                    current.push(ch);
                }
                started = true;
            }
            None => {
                if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                    started = true;
                } else if ch.is_whitespace() {
                    if started {
                        out.push(std::mem::take(&mut current));
                        started = false;
                    }
                } else {
                    current.push(ch);
                    started = true;
                }
            }
        }
    }
    if started {
        out.push(current);
    }
    out
}

impl EncoderKind {
    fn video_args(self, cfg: &Config, gop: u32, deep: bool) -> Vec<String> {
        let q = cfg.quality.to_string();
        let gop = gop.to_string();
        let mut a = Args::new();
        a.pair("-c:v", self.codec());
        match self {
            EncoderKind::NvencH264 | EncoderKind::NvencHevc | EncoderKind::NvencAv1 => {
                a.pair("-preset", gpu_preset(cfg));
                a.pair("-tune", "ll");
                a.pair("-zerolatency", "1");
                a.pair("-rc-lookahead", "0");
                a.pair("-g", gop);
                a.pair("-bf", "0");
                if self.family() != Codec::Av1 {
                    // AV1 NVENC has no usable `-forced-idr` in every build.
                    a.pair("-forced-idr", "1");
                }
                if deep {
                    a.pair("-pix_fmt", "p010le");
                    a.pair("-profile:v", "main10");
                }
                if preset_uses_bitrate(cfg.quality_preset.as_str()) && cfg.max_bitrate_kbps > 0 {
                    // Staly bitrate (preset `medal`) — jak domyslnie w oryginalnym kliencie.
                    a.pair("-rc", "cbr");
                    a.pair("-b:v", format!("{}k", cfg.max_bitrate_kbps));
                    a.pair("-maxrate", format!("{}k", cfg.max_bitrate_kbps));
                    a.pair("-bufsize", format!("{}k", cfg.max_bitrate_kbps * 2));
                } else {
                    a.pair("-rc", "vbr");
                    a.pair("-cq", q);
                    a.pair("-b:v", "0");
                }
            }
            EncoderKind::AmfH264 | EncoderKind::AmfHevc | EncoderKind::AmfAv1 => {
                a.pair("-usage", "ultralowlatency");
                a.pair("-quality", "speed");
                a.pair("-rc", "cqp");
                a.pair("-qp_i", q.clone());
                a.pair("-qp_p", q);
                if self.is_hevc() {
                    a.pair("-qp_b", "26");
                }
                if deep {
                    a.pair("-pix_fmt", "p010le");
                    a.pair("-profile:v", "main10");
                }
                a.pair("-g", gop);
                a.pair("-bf", "0");
            }
            EncoderKind::QsvH264 | EncoderKind::QsvHevc | EncoderKind::QsvAv1 => {
                a.pair("-preset", "veryfast");
                a.pair("-global_quality", q);
                a.pair("-look_ahead", "0");
                if deep {
                    a.pair("-pix_fmt", "p010le");
                    a.pair("-profile:v", "main10");
                }
                a.pair("-g", gop);
                a.pair("-bf", "0");
            }
            EncoderKind::VaapiH264 | EncoderKind::VaapiHevc | EncoderKind::VaapiAv1 => {
                a.pair("-rc_mode", "CQP");
                a.pair("-qp", q);
                if deep && self.is_hevc() {
                    a.pair("-profile:v", "main10");
                }
                a.pair("-g", gop);
                a.pair("-bf", "0");
            }
            EncoderKind::VideoToolbox => {
                a.pair("-realtime", "1");
                let vt = (100i32 - cfg.quality as i32 * 2).clamp(10, 100).to_string();
                a.pair("-q:v", vt);
                a.pair("-g", gop);
                a.pair("-bf", "0");
            }
            EncoderKind::X264 | EncoderKind::X265 => {
                a.pair("-preset", cpu_preset(cfg));
                a.pair("-tune", "zerolatency");
                if preset_uses_bitrate(cfg.quality_preset.as_str()) && cfg.max_bitrate_kbps > 0 {
                    // Staly bitrate (preset `medal`).
                    a.pair("-crf", q);
                    a.pair("-b:v", format!("{}k", cfg.max_bitrate_kbps));
                    a.pair("-maxrate", format!("{}k", cfg.max_bitrate_kbps));
                    a.pair("-bufsize", format!("{}k", cfg.max_bitrate_kbps * 2));
                } else {
                    a.pair("-crf", q);
                }
                a.pair("-g", gop.clone());
                a.pair("-keyint_min", gop);
                a.pair("-sc_threshold", "0");
                a.pair("-bf", "0");
                a.pair("-threads", "0");
                if deep {
                    a.pair("-pix_fmt", "yuv420p10le");
                    a.pair("-profile:v", "main10");
                }
                if self == EncoderKind::X265 {
                    a.pair("-x265-params", "log-level=error");
                }
            }
            EncoderKind::SvtAv1 => {
                // Deliberately bare: `pred-struct=0` forces all-intra and some
                // SVT-AV1 builds (Ubuntu 24.04) reject the combination with
                // `-g`, failing at encoder init.
                a.pair("-preset", svt_preset(cfg));
                a.pair("-crf", q);
                a.pair("-g", gop);
                if deep {
                    a.pair("-pix_fmt", "yuv420p10le");
                }
            }
        }
        if self.is_hevc() {
            a.pair("-tag:v", "hvc1");
        }
        a.0
    }
}

/// Wartosc CQ dla presetu jakosci obrazu (jak w oryginalnym kliencie Medal).
/// `medal` to preset domyslny — stala jakosc CQ 21.
fn preset_quality(preset: &str) -> u32 {
    match preset {
        "medium" => 28,
        "high" => 23,
        "very_high" => 19,
        "ultra" => 15,
        _ => 21,
    }
}

/// Czy preset uzywa staego bitrate (`medal`) — wtedy max_bitrate_kbps jest sensowna.
fn preset_uses_bitrate(preset: &str) -> bool {
    preset == "medal"
}

pub fn resolve_encoder(cfg: &Config, ff: &Ffmpeg) -> Result<EncoderKind, String> {
    if !cfg.encoder.eq_ignore_ascii_case("auto") {
        let kind = EncoderKind::from_name(&cfg.encoder).ok_or_else(|| {
            format!(
                "nieznany enkoder „{}” (dozwolone: auto, nvenc, nvenc_hevc, nvenc_av1, amf, amf_hevc, \
                 amf_av1, qsv, qsv_hevc, qsv_av1, vaapi, vaapi_hevc, vaapi_av1, videotoolbox, \
                 x264, x265, svtav1)",
                cfg.encoder
            )
        })?;
        if !ff.has_encoder(kind.codec()) {
            return Err(format!(
                "ten FFmpeg nie ma enkodera `{}`. Wybierz inny lub `auto`.",
                kind.codec()
            ));
        }
        if !ff.encoder_works(kind, cfg) {
            return Err(format!(
                "enkoder `{}` jest w tym FFmpeg, ale nie startuje na tej maszynie \
                 (brak sterownika, GPU albo /dev/dri). Uzyj `auto` albo `x264`.",
                kind.codec()
            ));
        }
        return Ok(kind);
    }
    let codec = Codec::from_config(cfg);
    for (name, kind) in auto_candidates(codec) {
        if ff.has_encoder(name) && ff.encoder_works(*kind, cfg) {
            return Ok(*kind);
        }
    }
    // Requested codec impossible here: degrade to whatever works rather than
    // refusing to record.
    for codec in [Codec::H264, Codec::Hevc, Codec::Av1] {
        for (name, kind) in auto_candidates(codec) {
            if ff.has_encoder(name) && ff.encoder_works(*kind, cfg) {
                return Ok(*kind);
            }
        }
    }
    Err(String::from(
        "ten FFmpeg nie ma zadnego uzytecznego enkodera wideo (sprawdz instalacje)",
    ))
}

#[cfg(windows)]
fn platform_backend(want: &str, auto: bool, ff: &Ffmpeg) -> Result<Backend, String> {
    if want == "custom" {
        return Ok(Backend::Custom);
    }
    if auto || want == "ddagrab" {
        if ff.has_filter("ddagrab") {
            return Ok(Backend::Ddagrab);
        }
        if auto {
            return Ok(Backend::Gdigrab);
        }
        return Err(String::from(
            "ten FFmpeg nie ma filtra `ddagrab` — uzyj FFmpeg 6.0+ lub capture_backend = \"gdigrab\"",
        ));
    }
    if want == "gdigrab" {
        return Ok(Backend::Gdigrab);
    }
    Err(format!("backend `{}` nie jest dostepny na Windows", want))
}

#[cfg(target_os = "macos")]
fn platform_backend(want: &str, auto: bool, ff: &Ffmpeg) -> Result<Backend, String> {
    let _ = ff;
    if want == "custom" {
        return Ok(Backend::Custom);
    }
    if auto || want == "avfoundation" {
        return Ok(Backend::AvFoundation);
    }
    Err(format!("backend `{}` nie jest dostepny na macOS", want))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_backend(want: &str, auto: bool, ff: &Ffmpeg) -> Result<Backend, String> {
    if want == "custom" {
        return Ok(Backend::Custom);
    }
    if want == "kmsgrab" {
        if !ff.has_demuxer("kmsgrab") {
            return Err(String::from(
                "ten FFmpeg nie ma wejscia `kmsgrab` (wymaga libdrm + uprawnien do /dev/dri)",
            ));
        }
        return Ok(Backend::Kmsgrab);
    }
    if auto || want == "x11grab" || want == "xshm" {
        if ff.has_demuxer("x11grab") {
            return Ok(Backend::X11Grab);
        }
        if auto && ff.has_demuxer("kmsgrab") && std::env::var_os("DISPLAY").is_none() {
            // Wayland session without XWayland: DRM capture is the only native
            // path FFmpeg offers.
            return Ok(Backend::Kmsgrab);
        }
        return Err(String::from(
            "ten FFmpeg nie ma wejscia `x11grab` (zainstaluj build z XCB/libxcb)",
        ));
    }
    Err(format!(
        "backend `{}` nie jest dostepny na tym systemie (auto, x11grab, kmsgrab, custom)",
        want
    ))
}

pub fn resolve_backend(cfg: &Config, ff: &Ffmpeg) -> Result<Backend, String> {
    let want = cfg.capture_backend.to_ascii_lowercase();
    let auto = want == "auto" || want.is_empty();
    // Zrodlo syntetyczne: do testow i `medal run --dry-run` na maszynie bez gry.
    if want == "synthetic" || want == "testsrc" {
        return Ok(Backend::Synthetic);
    }
    if (auto || want == "pipe" || want == "helper") && !cfg.input_pipe.trim().is_empty() {
        return Ok(Backend::Pipe);
    }
    if want == "pipe" || want == "helper" {
        return Err(String::from(
            "capture_backend = \"pipe\" wymaga capture.input_pipe = \"...\" (np. wf-recorder)",
        ));
    }
    platform_backend(&want, auto, ff)
}

/// `1`/`0` dla opcji kursora w zrodlach FFmpeg (kursor bywa zbędny w klipach).
fn cursor_flag(cfg: &Config) -> &'static str {
    if cfg.draw_cursor {
        "1"
    } else {
        "0"
    }
}

/// Filtr `volume` dla jednego wejscia audio; `None` = glosnosc domyslna.
fn volume_filter(label: &str, volume: f32, tag: &str) -> Option<String> {
    if (volume - 1.0).abs() < 0.005 {
        None
    } else {
        Some(format!("{}volume={:.2}[{}]", label, volume, tag))
    }
}

fn add_video_input(a: &mut Args, cfg: &Config, backend: Backend) {
    match backend {
        Backend::Ddagrab => {
            a.pair("-f", "lavfi");
            a.pair(
                "-i",
                format!(
                    "ddagrab=framerate={}:output_idx={}:draw_mouse={}",
                    cfg.fps,
                    cfg.monitor,
                    if cfg.draw_cursor { 1 } else { 0 }
                ),
            );
        }
        Backend::Gdigrab => {
            a.pair("-f", "gdigrab");
            a.pair("-framerate", cfg.fps.to_string());
            a.pair("-draw_mouse", cursor_flag(cfg));
            if cfg.width > 0 && cfg.height > 0 {
                a.pair("-video_size", format!("{}x{}", cfg.width, cfg.height));
            }
            a.pair("-offset_x", cfg.capture_offset_x.to_string());
            a.pair("-offset_y", cfg.capture_offset_y.to_string());
            a.pair("-i", "desktop");
        }
        Backend::X11Grab => {
            a.pair("-f", "x11grab");
            a.pair("-framerate", cfg.fps.to_string());
            a.pair("-draw_mouse", cursor_flag(cfg));
            if cfg.width > 0 && cfg.height > 0 {
                a.pair("-video_size", format!("{}x{}", cfg.width, cfg.height));
            }
            a.pair(
                "-i",
                format!(
                    "{}+{},{}",
                    cfg.display, cfg.capture_offset_x, cfg.capture_offset_y
                ),
            );
        }
        Backend::Kmsgrab => {
            a.pair("-device", cfg.drm_device.clone());
            a.pair("-f", "kmsgrab");
            a.pair("-framerate", cfg.fps.to_string());
            a.pair("-i", "-");
        }
        Backend::AvFoundation => {
            a.pair("-f", "avfoundation");
            a.pair("-framerate", cfg.fps.to_string());
            a.pair("-capture_cursor", cursor_flag(cfg));
            a.pair("-i", format!("{}:none", cfg.monitor));
        }
        Backend::Pipe => {
            a.pair("-f", "rawvideo");
            a.pair("-pix_fmt", cfg.pipe_format.clone());
            a.pair("-video_size", format!("{}x{}", cfg.width, cfg.height));
            a.pair("-framerate", cfg.fps.to_string());
            a.pair("-i", "pipe:0");
        }
        Backend::Custom => {
            for token in split_args(&cfg.custom_args) {
                a.a(token);
            }
        }
        Backend::Synthetic => {
            a.pair("-f", "lavfi");
            a.pair(
                "-i",
                format!("testsrc2=size=1280x720:rate={}", cfg.fps),
            );
        }
    }
}

fn audio_supported() -> bool {
    cfg!(windows) || cfg!(all(unix, not(target_os = "macos")))
}

/// Adds one audio input; returns false when this platform cannot record audio.
fn add_audio_input(a: &mut Args, device: &str) -> bool {
    if device.is_empty() {
        return false;
    }
    #[cfg(windows)]
    {
        // WASAPI: `loopback` = systemowy dźwięk gry, nazwa urządzenia = mikrofon.
        // Natywne na Windows, bez wirtualnych kabli audio.
        a.pair("-f", "wasapi");
        a.pair("-i", device);
        true
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        a.pair("-f", "pulse");
        a.pair("-i", device);
        true
    }
    #[cfg(target_os = "macos")]
    {
        a.pair("-f", "avfoundation");
        a.pair("-i", format!(":{}", device));
        true
    }
}

pub fn build_plan(
    cfg: &Config,
    ff: &Ffmpeg,
    forced_encoder: Option<EncoderKind>,
    forced_backend: Option<Backend>,
) -> Result<Plan, String> {
    let encoder = match forced_encoder {
        Some(kind) => {
            if !ff.has_encoder(kind.codec()) {
                return Err(format!("ten FFmpeg nie ma enkodera `{}`", kind.codec()));
            }
            kind
        }
        None => resolve_encoder(cfg, ff)?,
    };
    let backend = match forced_backend {
        Some(b) => b,
        None => resolve_backend(cfg, ff)?,
    };

    if backend == Backend::Pipe && (cfg.width == 0 || cfg.height == 0) {
        return Err(String::from(
            "capture.input_pipe wymaga width i height — rawvideo nie niesie rozmiaru klatki",
        ));
    }
    if backend == Backend::Custom
        && !split_args(&cfg.custom_args)
            .iter()
            .any(|token| token.as_str() == "-i")
    {
        return Err(String::from(
            "capture.custom_args musi zawierac `-i <wejscie>` (np. \"-f x11grab -i :0.0\")",
        ));
    }

    let gop = (cfg.fps * cfg.segment_seconds).max(1);
    // Preset jakosci obrazu jak w kliencie Medal: `medal` to stala jakosc domyslna,
    // pozostale presety przekladaja sie na wartosci CQ.
    let mut plan_cfg = (*cfg).clone();
    if preset_uses_bitrate(cfg.quality_preset.as_str()) {
        // Staly bitrate: jesli nie podano limitu, przyjmujemy domysl 40 Mbps (jak Medal).
        if plan_cfg.max_bitrate_kbps == 0 {
            plan_cfg.max_bitrate_kbps = 40_000;
        }
    } else {
        plan_cfg.quality = preset_quality(cfg.quality_preset.as_str());
    }
    let mut a = Args::new();
    a.a("-hide_banner");
    a.a("-nostdin");
    a.a("-nostats");
    a.pair("-loglevel", "warning");

    add_video_input(&mut a, cfg, backend);

    // ---- audio -------------------------------------------------------------
    let selection = if cfg.audio_enabled && audio_supported() {
        audio::resolve(cfg, ff)
    } else {
        audio::Selection::default()
    };
    let mut audio_inputs = 0usize;
    let mut system_present = false;
    if let Some(device) = selection.system.as_deref() {
        if add_audio_input(&mut a, device) {
            audio_inputs += 1;
            system_present = true;
        }
    }
    let mut mic_present = false;
    if let Some(device) = selection.mic.as_deref() {
        if add_audio_input(&mut a, device) {
            audio_inputs += 1;
            mic_present = true;
        }
    }

    // ---- video filter chain ------------------------------------------------
    let mut deep = cfg.ten_bit && encoder.family() != Codec::H264;
    if deep && encoder.is_nvenc() && backend == Backend::Ddagrab && !ff.has_filter("scale_cuda") {
        // No way to reach 10-bit on the GPU without scale_cuda.
        deep = false;
    }
    let sw_format = if deep { "yuv420p10le" } else { "yuv420p" };
    let hw_format = if deep { "p010le" } else { "nv12" };

    let mut vf: Vec<String> = Vec::new();
    match backend {
        Backend::Ddagrab => {
            if encoder.is_nvenc() && ff.has_filter("hwmap") {
                // Fully on GPU: D3D11 texture -> CUDA frame -> NVENC.
                vf.push("hwmap=derive_device=cuda".to_string());
                if deep && ff.has_filter("scale_cuda") {
                    vf.push("scale_cuda=format=p010le".to_string());
                }
            } else if encoder.needs_hwupload() {
                vf.push("hwdownload".into());
                vf.push("format=bgra".into());
                vf.push(format!("format={}", hw_format));
                vf.push("hwupload".into());
            } else {
                // One copy to system memory, still no scaling on the CPU.
                vf.push("hwdownload".into());
                vf.push("format=bgra".into());
                vf.push(format!("format={}", sw_format));
            }
        }
        Backend::Kmsgrab => {
            if encoder.needs_hwupload() {
                vf.push(format!("format={}", hw_format));
                vf.push("hwupload".into());
            } else if encoder.is_nvenc() {
                vf.push("hwmap=derive_device=cuda".into());
            } else {
                vf.push("hwdownload".into());
                vf.push("format=bgra".into());
                vf.push(format!("format={}", sw_format));
            }
        }
        _ => {
            if encoder.needs_hwupload() {
                vf.push(format!("format={}", hw_format));
                vf.push("hwupload".into());
            }
        }
    }
    if cfg.width > 0 && cfg.height > 0 {
        let scale = format!("scale={}:{}:flags=fast_bilinear", cfg.width, cfg.height);
        if encoder.needs_hwupload() {
            // scale before uploading to the GPU
            vf.insert(0, scale);
        } else {
            vf.push(scale);
        }
    }
    if deep && encoder.is_cpu() {
        // Make sure the CPU encoder receives 10-bit frames after scaling.
        vf.push(format!("format={}", sw_format));
    }
    // Zakres kolorow: `full` wymusza pewny zakres kolorow w wyjsciu (jak opcja
    // "Full" w oryginalnym kliencie Medal). `limited` to domysl i nie dodajemy filtra.
    if cfg.color_range == "full" {
        vf.push(String::from("setparams=range=full"));
    }

    let mut graph: Vec<String> = Vec::new();
    let mut video_map: Option<String> = None;
    if !vf.is_empty() {
        graph.push(format!("[0:v]{}[vout]", vf.join(",")));
        video_map = Some(String::from("[vout]"));
    }
    // Two audio inputs can either be mixed into one track or kept apart
    // (game / microphone), which lets you re-balance them after the fact.
    let separate_audio = cfg.audio_separate && audio_inputs == 2;
    let mut audio_maps: Vec<String> = Vec::new();
    if separate_audio {
        audio_maps.push(String::from("1:a:0"));
        audio_maps.push(String::from("2:a:0"));
    } else if audio_inputs == 2 {
        // Balans gry i mikrofonu. Filtr `volume` dokladamy tylko wtedy, gdy
        // ktos go realnie zmienil — inaczej sciezka zostaje bez filtra.
        let mut game_label = String::from("[1:a]");
        if let Some(chain) = volume_filter("[1:a]", cfg.game_volume, "game") {
            graph.push(chain);
            game_label = String::from("[game]");
        }
        let mut mic_label = String::from("[2:a]");
        if let Some(chain) = volume_filter("[2:a]", cfg.mic_volume, "mic") {
            graph.push(chain);
            mic_label = String::from("[mic]");
        }
        graph.push(format!(
            "{}{}amix=inputs=2:duration=longest:dropout_transition=0:normalize=0[aout]",
            game_label, mic_label
        ));
        audio_maps.push(String::from("[aout]"));
    } else if audio_inputs == 1 {
        let volume = if mic_present && !system_present {
            cfg.mic_volume
        } else {
            cfg.game_volume
        };
        match volume_filter("[1:a]", volume, "aout") {
            Some(chain) => {
                graph.push(chain);
                audio_maps.push(String::from("[aout]"));
            }
            None => audio_maps.push(String::from("1:a:0")),
        }
    }

    if !graph.is_empty() {
        a.pair("-filter_complex", graph.join(";"));
    }
    match &video_map {
        Some(label) => {
            a.pair("-map", label.clone());
        }
        None => {
            a.pair("-map", "0:v:0");
        }
    }
    for label in &audio_maps {
        a.pair("-map", label.clone());
    }

    // ---- hardware device flags --------------------------------------------
    if encoder.needs_hwupload() {
        a.pair("-vaapi_device", cfg.vaapi_device.clone());
    }

    // ---- codec args --------------------------------------------------------
    for arg in encoder.video_args(&plan_cfg, gop, deep) {
        a.a(arg);
    }
    if !audio_maps.is_empty() {
        a.pair("-c:a", plan_cfg.audio_codec.as_str());
        a.pair("-b:a", "192k");
        a.pair("-ar", "48000");
        a.pair("-ac", "2");
        // Tytuly sladów jak w oryginalnym kliencie Medal — editor czyta je z ffprobe.
        // Oddzielne slady: system + mikrofon; wspoldzielony: połączony „All Audio".
        let separate = cfg.audio_separate && audio_inputs == 2;
        if separate {
            a.pair("-metadata:s:a:0", "title=All PC Audio");
            a.pair("-metadata:s:a:1", "title=Mic");
        } else if audio_inputs == 2 {
            a.pair("-metadata:s:a:0", "title=All Audio");
        } else if mic_present && !system_present {
            a.pair("-metadata:s:a:0", "title=Mic");
        } else {
            a.pair("-metadata:s:a:0", "title=All Audio");
        }
    }

    // ---- tryb klatek: CFR (stala) albo VFR (zmienna, jak domyslnie w Medal) ----
    a.pair("-fps_mode", plan_cfg.fps_mode.as_str());

    // ---- muxer: fragmented MP4 on stdout -----------------------------------
    // -thread_queue_size to opcja MUXRERA (wyjscia), a nie wejscia — musi
    // trafiac przed plikiem wyjsciowym, inaczej FFmpeg odrzuca ja:
    // "cannot be applied to input url ...".
    a.pair("-thread_queue_size", "2048");
    a.pair("-movflags", "+frag_keyframe+empty_moov+default_base_moof");
    a.pair("-flush_packets", "1");
    a.pair("-f", "mp4");
    a.a("pipe:1");

    let resolution = if cfg.width > 0 && cfg.height > 0 {
        format!("{}x{}", cfg.width, cfg.height)
    } else {
        String::from("native")
    };
    let summary = format!(
        "{} -> {}{} | {}@{} | {} | GOP {} kl. | audio: {}",
        backend.label(),
        encoder.label(),
        if deep { " 10-bit" } else { "" },
        resolution,
        cfg.fps,
        if preset_uses_bitrate(cfg.quality_preset.as_str()) {
            format!("CBR {} kbit/s", plan_cfg.max_bitrate_kbps)
        } else {
            format!("CQ {}", plan_cfg.quality)
        },
        gop,
        if audio_maps.is_empty() {
            String::from("nie")
        } else if separate_audio {
            format!("{} (2 osobne sciezki)", selection.describe())
        } else {
            selection.describe()
        }
    );

    Ok(Plan {
        args: a.0,
        encoder,
        backend,
        audio: !audio_maps.is_empty(),
        helper: if backend == Backend::Pipe {
            Some(cfg.input_pipe.trim().to_string())
        } else {
            None
        },
        summary,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_encoder_listing() {
        let text = "Encoders:\n V..... = Video\n ------\n \
                    V....D libx264              libx264 H.264 / AVC\n \
                    V....D h264_nvenc           NVIDIA NVENC H.264 encoder\n \
                    A....D aac                  AAC (Advanced Audio Coding)\n";
        let encoders = parse_encoders(text);
        assert!(encoders.contains(&String::from("libx264")));
        assert!(encoders.contains(&String::from("h264_nvenc")));
        assert!(!encoders.contains(&String::from("Video")));
    }

    #[test]
    fn volume_filter_only_when_changed() {
        assert!(volume_filter("[1:a]", 1.0, "game").is_none());
        assert!(volume_filter("[2:a]", 1.004, "mic").is_none());
        assert_eq!(
            volume_filter("[1:a]", 0.5, "game").unwrap(),
            "[1:a]volume=0.50[game]"
        );
        assert_eq!(
            volume_filter("[2:a]", 1.75, "mic").unwrap(),
            "[2:a]volume=1.75[mic]"
        );
    }

    #[test]
    fn cpu_preset_translation() {
        let mut cfg = Config::default();
        cfg.preset = String::from("p6");
        assert_eq!(cpu_preset(&cfg), "veryfast");
        cfg.preset = String::from("medium");
        assert_eq!(cpu_preset(&cfg), "medium");
    }

    #[test]
    fn svt_preset_is_numeric() {
        let mut cfg = Config::default();
        assert_eq!(svt_preset(&cfg), "10");
        cfg.preset = String::from("8");
        assert_eq!(svt_preset(&cfg), "8");
        cfg.preset = String::from("p4");
        assert_eq!(svt_preset(&cfg), "10");
    }

    #[test]
    fn nvenc_args_are_low_latency() {
        let cfg = Config::default();
        let args = EncoderKind::NvencH264.video_args(&cfg, 120, false);
        let joined = args.join(" ");
        assert!(joined.contains("h264_nvenc"));
        assert!(joined.contains("-bf 0"));
        assert!(joined.contains("-g 120"));
        assert!(joined.contains("-zerolatency 1"));
    }

    #[test]
    fn hevc_and_av1_tagging() {
        let cfg = Config::default();
        let hevc = EncoderKind::NvencHevc.video_args(&cfg, 120, true).join(" ");
        assert!(hevc.contains("hevc_nvenc"));
        assert!(hevc.contains("-tag:v hvc1"));
        assert!(hevc.contains("-pix_fmt p010le"));
        let av1 = EncoderKind::SvtAv1.video_args(&cfg, 120, false).join(" ");
        assert!(av1.contains("libsvtav1"));
        assert!(!av1.contains("hvc1"));
    }

    #[test]
    fn splits_custom_args() {
        assert_eq!(
            split_args("-f x11grab -i :0.0 -video_size 1920x1080"),
            vec![
                "-f",
                "x11grab",
                "-i",
                ":0.0",
                "-video_size",
                "1920x1080"
            ]
        );
        assert_eq!(
            split_args("-f lavfi -i \"testsrc2=size=800x600\""),
            vec!["-f", "lavfi", "-i", "testsrc2=size=800x600"]
        );
    }

    #[test]
    fn thread_queue_size_is_output_option_not_input() {
        // -thread_queue_size to opcja MUXRERA (wyjscia). Jesli wstawimy ja
        // przed -i, FFmpeg odrzuca: "cannot be applied to input url ...".
        // Sprawdzamy, ze trafi do sekcji wyjsciowej, czyli za -i.
        let ff = Ffmpeg {
            path: std::path::PathBuf::from("ffmpeg"),
            version: String::from("test"),
            encoders: vec![String::from("libx264")],
            verified: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        };
        let cfg = Config::default();
        let plan = build_plan(&cfg, &ff, Some(EncoderKind::X264), Some(Backend::Ddagrab))
            .expect("plan dla Ddagrab + x264");
        let args = &plan.args;
        let input_pos = args.iter().position(|x| x == "-i").expect("ma -i");
        let tqs_pos = args
            .iter()
            .position(|x| x == "-thread_queue_size")
            .expect("ma -thread_queue_size");
        assert!(
            tqs_pos > input_pos,
            "-thread_queue_size musi byc za -i (opcja wyjscia), ale jest na miejscu {}",
            tqs_pos
        );
        // Nie ma tego przed wejściem.
        assert!(!args.iter().take(input_pos).any(|x| x == "-thread_queue_size"));
    }

    #[test]
    fn codec_names_round_trip() {
        assert_eq!(Codec::parse("h264"), Some(Codec::H264));
        assert_eq!(Codec::parse("H265"), Some(Codec::Hevc));
        assert_eq!(Codec::parse("AV1"), Some(Codec::Av1));
        assert_eq!(Codec::parse("mpeg2"), None);
        assert_eq!(EncoderKind::from_name("av1").map(|k| k.family()), Some(Codec::Av1));
        assert_eq!(
            EncoderKind::from_name("hevc_vaapi").map(|k| k.codec()),
            Some("hevc_vaapi")
        );
    }
}
