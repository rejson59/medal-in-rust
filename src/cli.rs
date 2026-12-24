//! Argument parsing without clap: keeps the binary tiny and dependency free.

use std::path::PathBuf;

pub struct Args {
    pub command: String,
    pub positional: Vec<String>,
    pub config: Option<PathBuf>,
    pub port: Option<u16>,
    pub seconds: Option<f64>,
    pub title: Option<String>,
    /// Rodzaj powiadomienia nakładki (`saved`, `started`, `error`, `info`).
    pub kind: Option<String>,
    /// Druga linia powiadomienia nakładki.
    pub detail: Option<String>,
    pub encoder: Option<String>,
    pub backend: Option<String>,
    pub fps: Option<u32>,
    pub buffer_seconds: Option<f64>,
    pub output: Option<PathBuf>,
    pub quality: Option<u32>,
    pub codec: Option<String>,
    pub ten_bit: bool,
    pub mic: Option<String>,
    pub audio: Option<String>,
    pub no_audio: bool,
    pub from: Option<f64>,
    /// Róg ekranu dla nakładki (`--corner`).
    pub corner: Option<String>,
    pub to: Option<f64>,
    /// Prędkość wycinka (`--speed`, np. 0.5 / 2).
    pub speed: Option<f64>,
    /// Usuń zakres `--from..--to` ze środka klipu (`--remove-middle`).
    pub remove_middle: bool,
    /// Głośność dźwięku w procentach (`--volume`).
    pub volume: Option<u32>,
    /// Napis w rogu klipu (`--caption`).
    pub caption: Option<String>,
    /// Napis u góry zamiast u dołu (`--caption-top`).
    pub caption_top: bool,
    /// Wybór ścieżek audio (`--audio-mode`: all/game/mic/mute).
    pub audio_mode: Option<String>,
    /// Moment klatki okładki (`--at`).
    pub at: Option<f64>,
    /// Szerokość eksportowanego GIF-a (`--width`), domyślnie 480.
    pub width: Option<u32>,
    pub json: bool,
    /// `--open` — otwórz wynik w przeglądarce/odtwarzaczu po wysłaniu.
    pub open: bool,
    pub force: bool,
    pub separate_audio: bool,
    pub no_hotkey: bool,
    pub tray: bool,
    pub bench: bool,
    pub matrix: bool,
    pub save_as: Option<PathBuf>,
    pub mic_volume: Option<f32>,
    pub game_volume: Option<f32>,
    pub cursor: Option<bool>,
    pub dry_run: bool,
    pub help: bool,
}

impl Args {
    fn new() -> Args {
        Args {
            command: String::new(),
            positional: Vec::new(),
            config: None,
            port: None,
            seconds: None,
            title: None,
            kind: None,
            detail: None,
            encoder: None,
            backend: None,
            fps: None,
            buffer_seconds: None,
            output: None,
            quality: None,
            codec: None,
            ten_bit: false,
            mic: None,
            audio: None,
            no_audio: false,
            from: None,
            corner: None,
            to: None,
            speed: None,
            remove_middle: false,
            volume: None,
            caption: None,
            caption_top: false,
            audio_mode: None,
            at: None,
            width: None,
            json: false,
            open: false,
            force: false,
            separate_audio: false,
            no_hotkey: false,
            tray: false,
            bench: false,
            matrix: false,
            save_as: None,
            mic_volume: None,
            game_volume: None,
            cursor: None,
            dry_run: false,
            help: false,
        }
    }
}

fn split_flag(arg: &str) -> Option<(&str, Option<String>)> {
    let rest = if let Some(rest) = arg.strip_prefix("--") {
        rest
    } else if let Some(rest) = arg.strip_prefix('-') {
        rest
    } else {
        return None;
    };
    if rest.is_empty() {
        return None;
    }
    match rest.split_once('=') {
        Some((key, value)) => Some((key, Some(value.to_string()))),
        None => Some((rest, None)),
    }
}

fn value_of(inline: Option<String>, argv: &[String], idx: &mut usize) -> Option<String> {
    if inline.is_some() {
        return inline;
    }
    let next = *idx + 1;
    if next < argv.len() {
        *idx = next;
        Some(argv[next].clone())
    } else {
        None
    }
}

fn parse_f64(text: &str) -> Option<f64> {
    text.trim().replace(',', ".").parse::<f64>().ok()
}

fn parse_u32(text: &str) -> Option<u32> {
    text.trim().parse::<u32>().ok()
}

pub fn parse(argv: &[String]) -> Result<Args, String> {
    let mut out = Args::new();
    let mut idx = 0usize;

    while idx < argv.len() {
        let arg = argv[idx].clone();
        if !arg.starts_with('-') {
            if out.command.is_empty() {
                out.command = arg;
            } else {
                out.positional.push(arg);
            }
            idx += 1;
            continue;
        }

        let (key, inline) = match split_flag(&arg) {
            Some(pair) => pair,
            None => {
                idx += 1;
                continue;
            }
        };
        let key = key.to_ascii_lowercase();
        match key.as_str() {
            "help" | "h" | "?" => out.help = true,
            "version" | "v" => out.command = String::from("version"),
            "no-hotkey" => out.no_hotkey = true,
            "no-audio" | "mute" => out.no_audio = true,
            "ten-bit" | "10bit" | "hdr" => out.ten_bit = true,
            "json" => out.json = true,
            "open" | "otworz" | "otwórz" => out.open = true,
            "force" | "yes" | "y" => out.force = true,
            "separate-audio" | "two-tracks" => out.separate_audio = true,
            "tray" | "ikona" | "tray-icon" => out.tray = true,
            "bench" | "pomiar" => out.bench = true,
            "matrix" | "porownaj" | "compare" => out.matrix = true,
            "save-as" | "report-to" => out.save_as = value_of(inline, argv, &mut idx).map(PathBuf::from),
            "mic-volume" | "mic-gain" => {
                out.mic_volume = value_of(inline, argv, &mut idx).and_then(|v| v.parse::<f32>().ok())
            }
            "game-volume" => {
                out.game_volume = value_of(inline, argv, &mut idx).and_then(|v| v.parse::<f32>().ok())
            }
            "cursor" => out.cursor = Some(true),
            "dry-run" | "print-plan" | "plan" => out.dry_run = true,
            "no-cursor" | "hide-cursor" => out.cursor = Some(false),
            "from" => out.from = value_of(inline, argv, &mut idx).and_then(|v| parse_f64(&v)),
            "to" => out.to = value_of(inline, argv, &mut idx).and_then(|v| parse_f64(&v)),
            "speed" | "predkosc" => {
                out.speed = value_of(inline, argv, &mut idx).and_then(|v| parse_f64(&v))
            }
            "remove-middle" | "usun-srodek" => out.remove_middle = true,
            "volume" | "glosnosc" => {
                out.volume = value_of(inline, argv, &mut idx).and_then(|v| parse_u32(&v))
            }
            "caption" | "napis" => out.caption = value_of(inline, argv, &mut idx),
            "caption-top" | "napis-u-gory" => out.caption_top = true,
            "audio-mode" | "sciezka-audio" => {
                out.audio_mode = value_of(inline, argv, &mut idx)
            }
            "at" | "klatka" => out.at = value_of(inline, argv, &mut idx).and_then(|v| parse_f64(&v)),
            "width" | "szerokosc" => {
                out.width = value_of(inline, argv, &mut idx).and_then(|v| parse_u32(&v))
            }
            "codec" => out.codec = value_of(inline, argv, &mut idx),
            "mic" | "microphone" => out.mic = value_of(inline, argv, &mut idx),
            "audio" | "audio-device" => out.audio = value_of(inline, argv, &mut idx),
            "config" | "c" => out.config = value_of(inline, argv, &mut idx).map(PathBuf::from),
            "port" => {
                out.port = value_of(inline, argv, &mut idx)
                    .and_then(|value| parse_u32(&value))
                    .map(|port| port as u16);
            }
            "seconds" | "secs" | "s" => {
                out.seconds = value_of(inline, argv, &mut idx).and_then(|v| parse_f64(&v))
            }
            "title" | "t" => out.title = value_of(inline, argv, &mut idx),
            "kind" | "typ" => out.kind = value_of(inline, argv, &mut idx),
            "detail" | "opis" => out.detail = value_of(inline, argv, &mut idx),
            "corner" | "rog" => out.corner = value_of(inline, argv, &mut idx),
            "encoder" | "e" => out.encoder = value_of(inline, argv, &mut idx),
            "backend" | "capture" => out.backend = value_of(inline, argv, &mut idx),
            "fps" => out.fps = value_of(inline, argv, &mut idx).and_then(|v| parse_u32(&v)),
            "buffer" | "buffer-seconds" => {
                out.buffer_seconds = value_of(inline, argv, &mut idx).and_then(|v| parse_f64(&v))
            }
            "output" | "out" | "dir" => {
                out.output = value_of(inline, argv, &mut idx).map(PathBuf::from)
            }
            "quality" | "cq" | "crf" => {
                out.quality = value_of(inline, argv, &mut idx).and_then(|v| parse_u32(&v))
            }
            other => return Err(format!("nieznana opcja `--{}`", other)),
        }
        idx += 1;
    }

    if out.command.is_empty() {
        out.command = String::from("run");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_editor_flags() {
        let parsed = parse(&args(&[
            "trim", "last", "--from", "2", "--to", "4", "--remove-middle", "--volume", "150",
            "--caption", "ACE 1v5", "--caption-top", "--audio-mode", "mic",
        ]))
        .unwrap();
        assert_eq!(parsed.from, Some(2.0));
        assert_eq!(parsed.to, Some(4.0));
        assert!(parsed.remove_middle);
        assert_eq!(parsed.volume, Some(150));
        assert_eq!(parsed.caption.as_deref(), Some("ACE 1v5"));
        assert!(parsed.caption_top);
        assert_eq!(parsed.audio_mode.as_deref(), Some("mic"));
    }

    #[test]
    fn parses_subcommand_and_values() {
        let parsed = parse(&args(&[
            "save",
            "--seconds",
            "20",
            "--title=ace 1v5",
            "--port",
            "43500",
        ]))
        .unwrap();
        assert_eq!(parsed.command, "save");
        assert_eq!(parsed.seconds, Some(20.0));
        assert_eq!(parsed.title.as_deref(), Some("ace 1v5"));
        assert_eq!(parsed.port, Some(43500));
    }

    #[test]
    fn defaults_to_run() {
        let parsed = parse(&args(&["--fps", "120"])).unwrap();
        assert_eq!(parsed.command, "run");
        assert_eq!(parsed.fps, Some(120));
    }

    #[test]
    fn rejects_unknown_flags() {
        assert!(parse(&args(&["run", "--wat"])).is_err());
    }
}
