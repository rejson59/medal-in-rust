//! Builds the FFmpeg capture + encode pipeline.
//!
//! Design goals, in order:
//!  1. never stall the game thread — capture and encode run in their own
//!     process/threads and we only ever read a compressed byte stream;
//!  2. stay on the GPU end to end (D3D11 duplication -> NVENC/AMF/QSV or
//!     DRM/X11 -> CUDA/VAAPI) so the CPU does no scaling or colour conversion;
//!  3. constant quality instead of a fixed bitrate, so motion-heavy scenes do
//!     not turn into mush.

use crate::config::Config;
use std::path::PathBuf;
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncoderKind {
    NvencH264,
    NvencHevc,
    AmfH264,
    AmfHevc,
    QsvH264,
    VaapiH264,
    VideoToolbox,
    X264,
    X265,
}

impl EncoderKind {
    pub fn codec(self) -> &'static str {
        match self {
            EncoderKind::NvencH264 => "h264_nvenc",
            EncoderKind::NvencHevc => "hevc_nvenc",
            EncoderKind::AmfH264 => "h264_amf",
            EncoderKind::AmfHevc => "hevc_amf",
            EncoderKind::QsvH264 => "h264_qsv",
            EncoderKind::VaapiH264 => "h264_vaapi",
            EncoderKind::VideoToolbox => "h264_videotoolbox",
            EncoderKind::X264 => "libx264",
            EncoderKind::X265 => "libx265",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            EncoderKind::NvencH264 => "NVENC H.264 (GPU)",
            EncoderKind::NvencHevc => "NVENC HEVC (GPU)",
            EncoderKind::AmfH264 => "AMD AMF H.264 (GPU)",
            EncoderKind::AmfHevc => "AMD AMF HEVC (GPU)",
            EncoderKind::QsvH264 => "Intel QuickSync H.264 (GPU)",
            EncoderKind::VaapiH264 => "VA-API H.264 (GPU)",
            EncoderKind::VideoToolbox => "VideoToolbox H.264 (GPU)",
            EncoderKind::X264 => "x264 (CPU)",
            EncoderKind::X265 => "x265 (CPU)",
        }
    }

    pub fn is_nvenc(self) -> bool {
        matches!(self, EncoderKind::NvencH264 | EncoderKind::NvencHevc)
    }

    pub fn needs_hwupload(self) -> bool {
        matches!(self, EncoderKind::VaapiH264)
    }

    pub fn is_hevc(self) -> bool {
        matches!(
            self,
            EncoderKind::NvencHevc | EncoderKind::AmfHevc | EncoderKind::X265
        )
    }

    #[allow(dead_code)]
    pub fn is_cpu(self) -> bool {
        matches!(self, EncoderKind::X264 | EncoderKind::X265)
    }

    pub fn from_name(name: &str) -> Option<EncoderKind> {
        match name {
            "nvenc" | "h264_nvenc" | "nvidia" => Some(EncoderKind::NvencH264),
            "nvenc_hevc" | "hevc_nvenc" | "nvenc_hevc265" => Some(EncoderKind::NvencHevc),
            "amf" | "h264_amf" | "amd" => Some(EncoderKind::AmfH264),
            "amf_hevc" | "hevc_amf" => Some(EncoderKind::AmfHevc),
            "qsv" | "h264_qsv" | "intel" => Some(EncoderKind::QsvH264),
            "vaapi" | "h264_vaapi" => Some(EncoderKind::VaapiH264),
            "videotoolbox" | "h264_videotoolbox" | "vt" => Some(EncoderKind::VideoToolbox),
            "x264" | "libx264" | "cpu" => Some(EncoderKind::X264),
            "x265" | "libx265" => Some(EncoderKind::X265),
            _ => None,
        }
    }

    fn auto_order() -> &'static [(&'static str, EncoderKind)] {
        AUTO_ORDER
    }
}

#[cfg(windows)]
const AUTO_ORDER: &[(&str, EncoderKind)] = &[
    ("h264_nvenc", EncoderKind::NvencH264),
    ("h264_amf", EncoderKind::AmfH264),
    ("h264_qsv", EncoderKind::QsvH264),
    ("libx264", EncoderKind::X264),
];

#[cfg(target_os = "macos")]
const AUTO_ORDER: &[(&str, EncoderKind)] = &[
    ("h264_videotoolbox", EncoderKind::VideoToolbox),
    ("libx264", EncoderKind::X264),
];

#[cfg(all(unix, not(target_os = "macos")))]
const AUTO_ORDER: &[(&str, EncoderKind)] = &[
    ("h264_nvenc", EncoderKind::NvencH264),
    ("h264_vaapi", EncoderKind::VaapiH264),
    ("h264_qsv", EncoderKind::QsvH264),
    ("libx264", EncoderKind::X264),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Ddagrab,
    Gdigrab,
    X11Grab,
    Kmsgrab,
    AvFoundation,
    /// Synthetic source, used by `medal selftest`.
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
            Backend::Synthetic => "testsrc2 (syntetyczny)",
        }
    }
}

pub struct Ffmpeg {
    pub path: PathBuf,
    pub version: String,
    encoders: Vec<String>,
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
        })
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
        Command::new(&self.path)
            .args(&plan.args)
            .stdin(std::process::Stdio::null())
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

pub fn find_binary(name: &str) -> Option<PathBuf> {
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

fn gpu_preset(cfg: &Config) -> String {
    let preset = cfg.preset.trim();
    if preset.len() == 2
        && preset.starts_with('p')
        && preset[1..].parse::<u8>().map(|v| (1..=7).contains(&v)).unwrap_or(false)
    {
        preset.to_string()
    } else {
        String::from("p4")
    }
}

impl EncoderKind {
    fn video_args(self, cfg: &Config, gop: u32) -> Vec<String> {
        let q = cfg.quality.to_string();
        let gop = gop.to_string();
        let mut a = Args::new();
        a.pair("-c:v", self.codec());
        match self {
            EncoderKind::NvencH264 | EncoderKind::NvencHevc => {
                a.pair("-preset", gpu_preset(cfg));
                a.pair("-tune", "ll");
                a.pair("-rc", "vbr");
                a.pair("-cq", q);
                a.pair("-b:v", "0");
                a.pair("-zerolatency", "1");
                a.pair("-rc-lookahead", "0");
                a.pair("-g", gop);
                a.pair("-bf", "0");
                a.pair("-forced-idr", "1");
                if cfg.max_bitrate_kbps > 0 {
                    a.pair("-maxrate", format!("{}k", cfg.max_bitrate_kbps));
                    a.pair("-bufsize", format!("{}k", cfg.max_bitrate_kbps * 2));
                }
            }
            EncoderKind::AmfH264 | EncoderKind::AmfHevc => {
                a.pair("-usage", "ultralowlatency");
                a.pair("-quality", "speed");
                a.pair("-rc", "cqp");
                a.pair("-qp_i", q.clone());
                a.pair("-qp_p", q);
                if self.is_hevc() {
                    a.pair("-qp_b", "26");
                }
                a.pair("-g", gop);
                a.pair("-bf", "0");
            }
            EncoderKind::QsvH264 => {
                a.pair("-preset", "veryfast");
                a.pair("-global_quality", q);
                a.pair("-look_ahead", "0");
                a.pair("-g", gop);
                a.pair("-bf", "0");
            }
            EncoderKind::VaapiH264 => {
                a.pair("-rc_mode", "CQP");
                a.pair("-qp", q);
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
                a.pair("-crf", q);
                a.pair("-g", gop.clone());
                a.pair("-keyint_min", gop);
                a.pair("-sc_threshold", "0");
                a.pair("-bf", "0");
                a.pair("-threads", "0");
            }
        }
        if self.is_hevc() {
            a.pair("-tag:v", "hvc1");
        }
        a.0
    }
}

pub fn resolve_encoder(cfg: &Config, ff: &Ffmpeg) -> Result<EncoderKind, String> {
    if !cfg.encoder.eq_ignore_ascii_case("auto") {
        let kind = EncoderKind::from_name(&cfg.encoder).ok_or_else(|| {
            format!(
                "nieznany enkoder „{}” (dozwolone: auto, nvenc, nvenc_hevc, amf, qsv, vaapi, videotoolbox, x264, x265)",
                cfg.encoder
            )
        })?;
        if !ff.has_encoder(kind.codec()) {
            return Err(format!(
                "ten FFmpeg nie ma enkodera `{}`. Wybierz inny lub `auto`.",
                kind.codec()
            ));
        }
        return Ok(kind);
    }
    for (name, kind) in EncoderKind::auto_order() {
        if ff.has_encoder(name) {
            return Ok(*kind);
        }
    }
    Err(String::from(
        "ten FFmpeg nie ma zadnego uzytecznego enkodera wideo (sprawdz instalacje)",
    ))
}

#[cfg(windows)]
fn platform_backend(want: &str, auto: bool, ff: &Ffmpeg) -> Result<Backend, String> {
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
    if auto || want == "avfoundation" {
        return Ok(Backend::AvFoundation);
    }
    Err(format!("backend `{}` nie jest dostepny na macOS", want))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_backend(want: &str, auto: bool, ff: &Ffmpeg) -> Result<Backend, String> {
    if auto || want == "x11grab" || want == "xshm" {
        if !ff.has_demuxer("x11grab") {
            return Err(String::from(
                "ten FFmpeg nie ma wejscia `x11grab` (zainstaluj build z XCB/libxcb)",
            ));
        }
        return Ok(Backend::X11Grab);
    }
    if want == "kmsgrab" {
        if !ff.has_demuxer("kmsgrab") {
            return Err(String::from(
                "ten FFmpeg nie ma wejscia `kmsgrab` (wymaga libdrm + uprawnien do /dev/dri)",
            ));
        }
        return Ok(Backend::Kmsgrab);
    }
    Err(format!(
        "backend `{}` nie jest dostepny na tym systemie (auto, x11grab, kmsgrab)",
        want
    ))
}

pub fn resolve_backend(cfg: &Config, ff: &Ffmpeg) -> Result<Backend, String> {
    let want = cfg.capture_backend.to_ascii_lowercase();
    let auto = want == "auto" || want.is_empty();
    platform_backend(&want, auto, ff)
}

fn add_video_input(a: &mut Args, cfg: &Config, backend: Backend) {
    match backend {
        Backend::Ddagrab => {
            a.pair("-thread_queue_size", "2048");
            a.pair("-f", "lavfi");
            a.pair(
                "-i",
                format!(
                    "ddagrab=framerate={}:output_idx={}:draw_mouse=1",
                    cfg.fps, cfg.monitor
                ),
            );
        }
        Backend::Gdigrab => {
            a.pair("-thread_queue_size", "2048");
            a.pair("-f", "gdigrab");
            a.pair("-framerate", cfg.fps.to_string());
            a.pair("-draw_mouse", "1");
            if cfg.width > 0 && cfg.height > 0 {
                a.pair("-video_size", format!("{}x{}", cfg.width, cfg.height));
            }
            a.pair("-offset_x", cfg.capture_offset_x.to_string());
            a.pair("-offset_y", cfg.capture_offset_y.to_string());
            a.pair("-i", "desktop");
        }
        Backend::X11Grab => {
            a.pair("-thread_queue_size", "2048");
            a.pair("-f", "x11grab");
            a.pair("-framerate", cfg.fps.to_string());
            a.pair("-draw_mouse", "1");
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
            a.pair("-thread_queue_size", "2048");
            a.pair("-device", cfg.drm_device.clone());
            a.pair("-f", "kmsgrab");
            a.pair("-framerate", cfg.fps.to_string());
            a.pair("-i", "-");
        }
        Backend::AvFoundation => {
            a.pair("-thread_queue_size", "2048");
            a.pair("-f", "avfoundation");
            a.pair("-framerate", cfg.fps.to_string());
            a.pair("-capture_cursor", "1");
            a.pair("-i", format!("{}:none", cfg.monitor));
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

fn add_audio_input(a: &mut Args, cfg: &Config, device: &str) -> bool {
    let _ = cfg;
    if device.is_empty() {
        return false;
    }
    a.pair("-thread_queue_size", "1024");
    #[cfg(windows)]
    {
        a.pair("-f", "dshow");
        a.pair("-i", format!("audio={}", device));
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
        false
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
                return Err(format!(
                    "ten FFmpeg nie ma enkodera `{}`",
                    kind.codec()
                ));
            }
            kind
        }
        None => resolve_encoder(cfg, ff)?,
    };
    let backend = match forced_backend {
        Some(b) => b,
        None => resolve_backend(cfg, ff)?,
    };

    let gop = (cfg.fps * cfg.segment_seconds).max(1);
    let mut a = Args::new();
    a.a("-hide_banner");
    a.a("-nostdin");
    a.a("-nostats");
    a.pair("-loglevel", "warning");

    add_video_input(&mut a, cfg, backend);

    let want_audio = cfg.audio_enabled && audio_supported();
    let mut audio_inputs = 0usize;
    if want_audio && !cfg.audio_device.is_empty() {
        if add_audio_input(&mut a, cfg, &cfg.audio_device) {
            audio_inputs += 1;
        }
    }
    if want_audio && !cfg.mic_device.is_empty() {
        let mic = cfg.mic_device.clone();
        if add_audio_input(&mut a, cfg, &mic) {
            audio_inputs += 1;
        }
    }

    // ---- video filter chain ------------------------------------------------
    let mut vf: Vec<String> = Vec::new();
    match backend {
        Backend::Ddagrab => {
            if encoder.is_nvenc() && ff.has_filter("hwmap") {
                // Fully on GPU: D3D11 texture -> CUDA frame -> NVENC.
                vf.push("hwmap=derive_device=cuda".to_string());
            } else if encoder.needs_hwupload() {
                vf.push("hwdownload".into());
                vf.push("format=bgra".into());
                vf.push("format=nv12".into());
                vf.push("hwupload".into());
            } else {
                // One copy to system memory, still no scaling on the CPU.
                vf.push("hwdownload".into());
                vf.push("format=bgra".into());
                vf.push("format=yuv420p".into());
            }
        }
        Backend::Kmsgrab => {
            if encoder.needs_hwupload() {
                vf.push("format=nv12".into());
                vf.push("hwupload".into());
            } else if encoder.is_nvenc() {
                vf.push("hwmap=derive_device=cuda".into());
            } else {
                vf.push("hwdownload".into());
                vf.push("format=bgra".into());
                vf.push("format=yuv420p".into());
            }
        }
        _ => {
            if encoder.needs_hwupload() {
                vf.push("format=nv12".into());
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

    let mut graph: Vec<String> = Vec::new();
    let mut video_map: Option<String> = None;
    if !vf.is_empty() {
        graph.push(format!("[0:v]{}[vout]", vf.join(",")));
        video_map = Some(String::from("[vout]"));
    }
    let mut audio_map: Option<String> = None;
    if audio_inputs == 2 {
        graph.push(String::from(
            "[1:a][2:a]amix=inputs=2:duration=longest:dropout_transition=0[aout]",
        ));
        audio_map = Some(String::from("[aout]"));
    } else if audio_inputs == 1 {
        audio_map = Some(String::from("1:a:0"));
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
    if let Some(label) = &audio_map {
        a.pair("-map", label.clone());
    }

    // ---- hardware device flags --------------------------------------------
    if encoder.needs_hwupload() {
        a.pair("-vaapi_device", cfg.vaapi_device.clone());
    }

    // ---- codec args --------------------------------------------------------
    for arg in encoder.video_args(cfg, gop) {
        a.a(arg);
    }
    if audio_map.is_some() {
        a.pair("-c:a", "aac");
        a.pair("-b:a", "192k");
        a.pair("-ar", "48000");
        a.pair("-ac", "2");
    }

    // ---- muxer: fragmented MP4 on stdout -----------------------------------
    a.pair(
        "-movflags",
        "+frag_keyframe+empty_moov+default_base_moof",
    );
    a.pair("-flush_packets", "1");
    a.pair("-f", "mp4");
    a.a("pipe:1");

    let summary = format!(
        "{} -> {} | {}x{}@{} | CQ {} | GOP {} kl. | audio: {}",
        backend.label(),
        encoder.label(),
        if cfg.width > 0 { cfg.width.to_string() } else { String::from("native") },
        if cfg.height > 0 { cfg.height.to_string() } else { String::from("-") },
        cfg.fps,
        cfg.quality,
        gop,
        if audio_map.is_some() { "tak" } else { "nie" }
    );

    Ok(Plan {
        args: a.0,
        encoder,
        backend,
        audio: audio_map.is_some(),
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
    fn cpu_preset_translation() {
        let mut cfg = Config::default();
        cfg.preset = String::from("p6");
        assert_eq!(cpu_preset(&cfg), "veryfast");
        cfg.preset = String::from("medium");
        assert_eq!(cpu_preset(&cfg), "medium");
    }

    #[test]
    fn nvenc_args_are_low_latency() {
        let cfg = Config::default();
        let args = EncoderKind::NvencH264.video_args(&cfg, 120);
        let joined = args.join(" ");
        assert!(joined.contains("h264_nvenc"));
        assert!(joined.contains("-bf 0"));
        assert!(joined.contains("-g 120"));
        assert!(joined.contains("-zerolatency 1"));
    }
}
