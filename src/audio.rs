//! Audio device discovery and auto-selection.
//!
//! Goal: `audio.enabled = true` should just work. Instead of asking the user to
//! type a dshow/pulse device name, we enumerate the devices FFmpeg can open and
//! tell game audio (loopback / monitor) apart from microphones.

use crate::config::Config;
use crate::ffmpeg::Ffmpeg;
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    /// What the game plays (speakers loopback / monitor).
    System,
    /// A real input (microphone, headset).
    Mic,
}

impl DeviceKind {
    pub fn label(self) -> &'static str {
        match self {
            DeviceKind::System => "system",
            DeviceKind::Mic => "mikrofon",
        }
    }
}

#[derive(Clone, Debug)]
pub struct AudioDevice {
    /// Value passed to FFmpeg (`-i audio=<name>`, `-i <source>`, `:<index>`).
    pub name: String,
    /// Human readable form for `medal audio-devices` / `doctor`.
    pub display: String,
    pub kind: DeviceKind,
}

impl AudioDevice {
    fn new(name: impl Into<String>, kind: DeviceKind) -> AudioDevice {
        let name = name.into();
        AudioDevice {
            display: name.clone(),
            name,
            kind,
        }
    }
}

/// Names that mean "this is what the speakers are playing".
const LOOPBACK_HINTS: &[&str] = &[
    "monitor",
    "stereo mix",
    "stereomix",
    "virtual-audio-capturer",
    "cable output",
    "voicemeeter out",
    "what u hear",
    "blackhole",
    "soundflower",
    "loopback",
    "aggregate",
];

pub fn classify(name: &str) -> DeviceKind {
    let lower = name.to_ascii_lowercase();
    if LOOPBACK_HINTS.iter().any(|hint| lower.contains(hint)) {
        DeviceKind::System
    } else {
        DeviceKind::Mic
    }
}

/// PulseAudio symbolic names that always resolve to "whatever is default now".
pub const PULSE_DEFAULT_MONITOR: &str = "@DEFAULT_MONITOR@";
pub const PULSE_DEFAULT_SOURCE: &str = "@DEFAULT_SOURCE@";

pub fn devices(ff: &Ffmpeg) -> Vec<AudioDevice> {
    platform_devices(ff)
}

#[cfg(windows)]
fn platform_devices(ff: &Ffmpeg) -> Vec<AudioDevice> {
    // WASAPI to natywne źródło audio Windows — dla systemowego dźwięku gry
    // służy nam `loopback` (brak potrzeby wirtualnych kabli: Stereo Mix/VB-Cable).
    // Enumerujemy tu urządzenia wejściowe (mikrofony/line-in).
    let output = match Command::new(&ff.path)
        .args([
            "-hide_banner",
            "-list_devices",
            "true",
            "-f",
            "wasapi",
            "-i",
            "dummy",
        ])
        .output()
    {
        Ok(output) => output,
        Err(_) => return Vec::new(),
    };
    parse_wasapi_audio(&String::from_utf8_lossy(&output.stderr))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_devices(_ff: &Ffmpeg) -> Vec<AudioDevice> {
    if let Ok(output) = Command::new("pactl")
        .args(["list", "short", "sources"])
        .output()
    {
        let list = parse_pactl_sources(&String::from_utf8_lossy(&output.stdout));
        if !list.is_empty() {
            return list;
        }
    }
    Vec::new()
}

#[cfg(target_os = "macos")]
fn platform_devices(ff: &Ffmpeg) -> Vec<AudioDevice> {
    let output = match Command::new(&ff.path)
        .args([
            "-hide_banner",
            "-f",
            "avfoundation",
            "-list_devices",
            "true",
            "-i",
            "",
        ])
        .output()
    {
        Ok(output) => output,
        Err(_) => return Vec::new(),
    };
    parse_avfoundation_audio(&String::from_utf8_lossy(&output.stderr))
}

/// Parses `ffmpeg -list_devices true -f wasapi -i dummy`.
/// Format: `[wasapi @ 0x...] AVDeviceInfoList:` następnie po jednej wstęgi
/// `[0] "Nazwa urządzenia"`. WASAPI enumeruje urządzenia wejściowe (mikrofony,
/// line-in); systemowy dźwięk gry jest zdobywany osobno przez `loopback`.
pub fn parse_wasapi_audio(text: &str) -> Vec<AudioDevice> {
    let mut out: Vec<AudioDevice> = Vec::new();
    let mut in_list = false;
    for line in text.lines() {
        if line.contains("AVDeviceInfoList") {
            in_list = true;
            continue;
        }
        if !in_list {
            continue;
        }
        // Wstęga `[0] "Nazwa"` — brak liczby to koniec listy.
        let Some(name) = bracketed_wasapi(line) else {
            continue;
        };
        if out.iter().any(|d| d.name == name) {
            continue;
        }
        let kind = classify(&name);
        out.push(AudioDevice::new(name, kind));
    }
    out
}

/// `[0] "Microphone (Realtek Audio)"` -> `"Microphone (Realtek Audio)"`.
fn bracketed_wasapi(line: &str) -> Option<String> {
    let _open = line.find('[')?;
    let close = line.find(']')?;
    let rest = &line[close + 1..];
    let Some(q) = rest.find('"') else {
        return None;
    };
    let after = &rest[q + 1..];
    let Some(end) = after.find('"') else {
        return None;
    };
    let name = after[..end].trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

/// Parses `ffmpeg -list_devices true -f dshow -i dummy`.
pub fn parse_dshow_audio(text: &str) -> Vec<AudioDevice> {
    let mut out: Vec<AudioDevice> = Vec::new();
    let mut in_audio = false;
    for line in text.lines() {
        if line.contains("DirectShow audio devices") {
            in_audio = true;
            continue;
        }
        if line.contains("DirectShow video devices") {
            in_audio = false;
            continue;
        }
        if !in_audio || line.contains("Alternative name") {
            continue;
        }
        if let Some(name) = quoted(line) {
            if !out.iter().any(|d| d.name == name) {
                let kind = classify(&name);
                out.push(AudioDevice::new(name, kind));
            }
        }
    }
    out
}

/// Parses `pactl list short sources` (index, name, driver, spec, state).
pub fn parse_pactl_sources(text: &str) -> Vec<AudioDevice> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut fields = line.split('\t');
        if fields.next().is_none() {
            continue;
        }
        let name = match fields.next() {
            Some(name) => name.trim(),
            None => continue,
        };
        if name.is_empty() || out.iter().any(|d: &AudioDevice| d.name == name) {
            continue;
        }
        out.push(AudioDevice::new(name, classify(name)));
    }
    out
}

/// Parses `ffmpeg -f avfoundation -list_devices true -i ""`.
pub fn parse_avfoundation_audio(text: &str) -> Vec<AudioDevice> {
    let mut out = Vec::new();
    let mut in_audio = false;
    for line in text.lines() {
        if line.contains("AVFoundation audio devices") {
            in_audio = true;
            continue;
        }
        if line.contains("AVFoundation video devices") {
            in_audio = false;
            continue;
        }
        if !in_audio {
            continue;
        }
        if let Some((index, name)) = bracketed(line) {
            let mut device = AudioDevice::new(index.to_string(), classify(&name));
            device.display = format!("[{}] {}", index, name);
            out.push(device);
        }
    }
    out
}

fn quoted(line: &str) -> Option<String> {
    let start = line.find('"')?;
    let rest = &line[start + 1..];
    let end = rest.find('"')?;
    let name = rest[..end].trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

/// `[dshow @ 0x1] [2] MacBook Pro Microphone` -> `(2, "MacBook Pro Microphone")`
fn bracketed(line: &str) -> Option<(u32, String)> {
    let close = line.find(']')?;
    let after = &line[close + 1..];
    let open = after.find('[')?;
    let rest = &after[open + 1..];
    let close2 = rest.find(']')?;
    let index: u32 = rest[..close2].trim().parse().ok()?;
    let name = rest[close2 + 1..].trim().to_string();
    if name.is_empty() {
        None
    } else {
        Some((index, name))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Selection {
    pub system: Option<String>,
    pub mic: Option<String>,
}

impl Selection {
    pub fn inputs(&self) -> usize {
        usize::from(self.system.is_some()) + usize::from(self.mic.is_some())
    }

    pub fn describe(&self) -> String {
        match (&self.system, &self.mic) {
            (None, None) => String::from("wylaczone"),
            (Some(system), None) => format!("system: {}", system),
            (None, Some(mic)) => format!("mikrofon: {}", mic),
            (Some(system), Some(mic)) => format!("system: {} + mikrofon: {}", system, mic),
        }
    }
}

fn is_off(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    matches!(lower.as_str(), "" | "none" | "off" | "no" | "false" | "0")
}

fn is_auto(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    matches!(lower.as_str(), "auto" | "default" | "domyslny" | "domyslne")
}

fn first_of(list: &[AudioDevice], kind: DeviceKind) -> Option<String> {
    list.iter()
        .find(|device| device.kind == kind)
        .map(|device| device.name.clone())
}

/// Resolves `audio_device` / `mic_device` into concrete device names.
pub fn resolve(cfg: &Config, ff: &Ffmpeg) -> Selection {
    if !cfg.audio_enabled {
        return Selection::default();
    }
    let needs_list = is_auto(&cfg.audio_device) || is_auto(&cfg.mic_device);
    let list = if needs_list { devices(ff) } else { Vec::new() };
    let system = if is_off(&cfg.audio_device) {
        None
    } else if is_auto(&cfg.audio_device) {
        auto_system(&list)
    } else {
        Some(cfg.audio_device.trim().to_string())
    };
    let mic = if is_off(&cfg.mic_device) {
        None
    } else if is_auto(&cfg.mic_device) {
        auto_mic(&list)
    } else {
        Some(cfg.mic_device.trim().to_string())
    };
    // Never open the same device twice: `amix` with one input is pointless.
    if let (Some(a), Some(b)) = (&system, &mic) {
        if a == b {
            return Selection {
                system: Some(a.clone()),
                mic: None,
            };
        }
    }
    Selection { system, mic }
}

fn auto_system(list: &[AudioDevice]) -> Option<String> {
    if let Some(name) = first_of(list, DeviceKind::System) {
        return Some(name);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // Pulse always exposes the monitor of the current default sink.
        return Some(PULSE_DEFAULT_MONITOR.to_string());
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    {
        // Windows: WASAPI `loopback` nagrywa systemowy dziewięk gry natywnie —
        // bez wirtualnych kabli (Stereo Mix, VB-Cable, virtual-audio-capturer).
        // To odpowiednik loopback'u klienta Medal na Windows.
        Some(String::from("loopback"))
    }
}

fn auto_mic(list: &[AudioDevice]) -> Option<String> {
    if let Some(name) = first_of(list, DeviceKind::Mic) {
        return Some(name);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return Some(PULSE_DEFAULT_SOURCE.to_string());
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_loopback_and_mics() {
        assert_eq!(
            classify("alsa_output.pci-0000_00_1f.3.analog-stereo.monitor"),
            DeviceKind::System
        );
        assert_eq!(classify("Stereo Mix (Realtek Audio)"), DeviceKind::System);
        assert_eq!(
            classify("virtual-audio-capturer"),
            DeviceKind::System
        );
        assert_eq!(classify("Microphone (USB Audio)"), DeviceKind::Mic);
        assert_eq!(classify("BlackHole 2ch"), DeviceKind::System);
    }

    #[test]
    fn parses_wasapi_listing() {
        let text = concat!(
            "[wasapi @ 000001] AVDeviceInfoList:\n",
            "[wasapi @ 000001]  [0] \"Microphone (Realtek Audio)\"\n",
            "[wasapi @ 000001]  [1] \"Microphone (USB Audio)\"\n",
        );
        let devices = parse_wasapi_audio(text);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].name, "Microphone (Realtek Audio)");
        assert_eq!(devices[0].kind, DeviceKind::Mic);
        assert_eq!(devices[1].name, "Microphone (USB Audio)");
    }

    #[test]
    fn wasapi_loopback_is_system_audio() {
        // `loopback` to natywne źródło systemowego dźwięku WASAPI (jak Medal).
        assert_eq!(classify("loopback"), DeviceKind::System);
    }

    #[test]
    fn parses_dshow_listing() {
        let text = "\
[dshow @ 000001] \"DirectShow video devices\"\n\
[dshow @ 000001]  \"Integrated Camera\"\n\
[dshow @ 000001] \"DirectShow audio devices\"\n\
[dshow @ 000001]  \"virtual-audio-capturer\"\n\
[dshow @ 000001]     Alternative name \"@device_cm_{33D9A762}\"\n\
[dshow @ 000001]  \"Microphone (USB Audio)\"\n";
        let devices = parse_dshow_audio(text);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].name, "virtual-audio-capturer");
        assert_eq!(devices[0].kind, DeviceKind::System);
        assert_eq!(devices[1].kind, DeviceKind::Mic);
    }

    #[test]
    fn parses_pactl_listing() {
        let text = "0\talsa_output.hdmi.monitor\tPipeWire\ts32le 2ch 48000Hz\tSUSPENDED\n\
                    1\talsa_input.usb-mic\tPipeWire\ts16le 1ch 44100Hz\tSUSPENDED\n";
        let devices = parse_pactl_sources(text);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].kind, DeviceKind::System);
        assert_eq!(devices[1].kind, DeviceKind::Mic);
    }

    #[test]
    fn parses_avfoundation_listing() {
        let text = "\
[AVFoundation indev @ 0x1] AVFoundation video devices:\n\
[AVFoundation indev @ 0x1] [0] FaceTime HD Camera\n\
[AVFoundation indev @ 0x1] AVFoundation audio devices:\n\
[AVFoundation indev @ 0x1] [1] MacBook Pro Microphone\n\
[AVFoundation indev @ 0x1] [2] BlackHole 2ch\n";
        let devices = parse_avfoundation_audio(text);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].name, "1");
        assert_eq!(devices[0].display, "[1] MacBook Pro Microphone");
        assert_eq!(devices[1].kind, DeviceKind::System);
    }

    #[test]
    fn resolve_prefers_loopback() {
        let mut cfg = Config::default();
        cfg.audio_enabled = false;
        assert_eq!(resolve(&cfg, &dummy_ffmpeg()).inputs(), 0);
        cfg.audio_enabled = true;
        cfg.audio_device = String::from("none");
        cfg.mic_device = String::from("none");
        assert_eq!(resolve(&cfg, &dummy_ffmpeg()).inputs(), 0);
        cfg.audio_device = String::from("Moja petla");
        let selection = resolve(&cfg, &dummy_ffmpeg());
        assert_eq!(selection.system.as_deref(), Some("Moja petla"));
    }

    fn dummy_ffmpeg() -> Ffmpeg {
        Ffmpeg {
            path: std::path::PathBuf::from("ffmpeg"),
            version: String::from("ffmpeg test"),
            encoders: Vec::new(),
            verified: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        }
    }
}
