//! `medal report` — jedna paczka diagnostyczna do wyslania, gdy cos nie gra.
//!
//! Zbiera wersje, system, GPU, konfiguracje (bez sekretow), wynik `doctor`,
//! liste urzadzen audio, `status`, opcjonalnie `bench` i podsumowanie klipow.
//! Sekrety (token sterowania, webhook, hook) sa zamieniane na `«ukryte»`,
//! a sciezka domowa na `~`, zeby plik mozna bylo bezpiecznie wkleic do zgloszenia.

use crate::config::Config;
use crate::fsutil;
use crate::share;
use std::path::PathBuf;
use std::process::Command;

/// Ile linii z jednego polecenia trafia do raportu (reszta jest ucinana).
const MAX_SECTION_LINES: usize = 220;

pub fn run(cfg: &Config, destination: Option<PathBuf>, with_bench: bool) -> i32 {
    let home = home_dir();
    let mut body = String::new();
    body.push_str(&format!(
        "medal {} — report diagnostyczny\nzebrany: {}\n\n",
        env!("CARGO_PKG_VERSION"),
        fsutil::format_stamp(fsutil::unix_now(), 0)
    ));
    section(&mut body, "system", &system_lines());
    section(&mut body, "GPU", &gpu_lines());
    section(&mut body, "konfiguracja (sekrety ukryte)", &[redacted_config(cfg)]);
    section(&mut body, "medal doctor", &capture(&["doctor"]));
    section(&mut body, "medal audio", &capture(&["audio"]));
    section(&mut body, "medal status", &capture(&["status"]));
    if with_bench {
        section(&mut body, "medal bench", &capture(&["bench", "--seconds", "5"]));
    }
    section(&mut body, "klipy", &clip_lines(cfg));
    section(
        &mut body,
        "co dalej",
        &[
            String::from("1. dolacz ten plik do zgloszenia (GitHub issue) albo wyslij autorowi"),
            String::from("2. token sterowania, webhook i hook sa zamienione na «ukryte»; sciezka domowa na ~"),
            String::from("3. pelniejszy pomiar (wolniejszy): medal report --bench"),
            String::from("4. bez pliku: medal report --output - > report.txt"),
        ],
    );

    let text = redact_home(&body, home.as_deref());
    let path = match destination {
        Some(path) if path.as_os_str() == "-" => {
            print!("{}", text);
            return 0;
        }
        Some(path) => path,
        None => PathBuf::from(format!(
            "medal-report-{}.txt",
            fsutil::format_stamp(fsutil::unix_now(), 0)
                .replace(':', "-")
                .replace(' ', "-")
        )),
    };
    match std::fs::write(&path, &text) {
        Ok(()) => {
            println!("raport: {}", path.display());
            println!(
                "  {} linii, {} — dolacz go do zgloszenia",
                text.lines().count(),
                fsutil::human_bytes(text.len() as u64)
            );
            0
        }
        Err(e) => {
            eprintln!("medal: nie moge zapisac {}: {}", path.display(), e);
            1
        }
    }
}

fn section(out: &mut String, title: &str, lines: &[String]) {
    out.push_str(&"=".repeat(6));
    out.push(' ');
    out.push_str(title);
    out.push(' ');
    out.push_str(&"=".repeat(6));
    out.push('\n');
    for line in lines.iter().take(MAX_SECTION_LINES) {
        out.push_str(line);
        out.push('\n');
    }
    if lines.len() > MAX_SECTION_LINES {
        out.push_str(&format!(
            "… ({} linii wiecej)\n",
            lines.len() - MAX_SECTION_LINES
        ));
    }
    out.push('\n');
}

fn system_lines() -> Vec<String> {
    let mut lines = vec![
        format!(
            "medal          : {} ({} {})",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
        format!(
            "binarka        : {}",
            std::env::current_exe()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|_| String::from("?"))
        ),
        format!(
            "katalog        : {}",
            std::env::current_dir()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|_| String::from("?"))
        ),
    ];
    let threads = std::thread::available_parallelism()
        .map(|value| value.get())
        .unwrap_or(0);
    lines.push(format!("watki CPU      : {}", threads));
    for key in [
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XDG_SESSION_TYPE",
        "XDG_CURRENT_DESKTOP",
    ] {
        if let Ok(value) = std::env::var(key) {
            if !value.is_empty() {
                lines.push(format!("{:<14} : {}", key, value));
            }
        }
    }
    lines
}

fn gpu_lines() -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    #[cfg(windows)]
    {
        let output = Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                "(Get-CimInstance Win32_VideoController).Name",
            ])
            .output();
        if let Ok(output) = output {
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                let line = line.trim();
                if !line.is_empty() {
                    lines.push(format!("GPU: {}", line));
                }
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
            for entry in entries.flatten() {
                let uevent = entry.path().join("device/uevent");
                if let Ok(text) = std::fs::read_to_string(&uevent) {
                    for line in text.lines().filter(|line| line.starts_with("DRIVER=")) {
                        lines.push(format!(
                            "{}: {}",
                            entry.file_name().to_string_lossy(),
                            line.trim()
                        ));
                    }
                }
            }
        }
        if let Ok(text) = std::fs::read_to_string("/proc/driver/nvidia/version") {
            if let Some(line) = text.lines().next() {
                lines.push(format!("nvidia: {}", line.trim()));
            }
        }
    }
    if lines.is_empty() {
        lines.push(String::from(
            "GPU: nie wykryto automatycznie — zobacz sekcje `medal doctor`",
        ));
    }
    lines
}

/// Konfiguracja bez sekretow: token, webhook i hook nie moga wyciec.
fn redacted_config(cfg: &Config) -> String {
    const HIDDEN: &str = "«ukryte»";
    let mut copy = cfg.clone();
    if !copy.control_token.is_empty() {
        copy.control_token = String::from(HIDDEN);
    }
    if !copy.share_webhook.is_empty() {
        copy.share_webhook = String::from(HIDDEN);
    }
    if !copy.share_hook.is_empty() {
        copy.share_hook = String::from(HIDDEN);
    }
    copy.to_toml()
}

fn clip_lines(cfg: &Config) -> Vec<String> {
    let clips = share::list_clips(cfg);
    let total: u64 = clips.iter().map(|clip| clip.bytes).sum();
    let mut lines = vec![
        format!("katalog   : {}", cfg.output_dir.display()),
        format!(
            "klipy     : {} ({})",
            clips.len(),
            fsutil::human_bytes(total)
        ),
    ];
    for clip in clips.iter().take(10) {
        lines.push(format!(
            "  {} {:>6.1}s {:>9} {}",
            clip.created,
            clip.seconds,
            fsutil::human_bytes(clip.bytes),
            clip.title
        ));
    }
    if clips.len() > 10 {
        lines.push(format!("  … i {} wiecej", clips.len() - 10));
    }
    lines
}

/// Uruchamia to samo binarke z podanymi argumentami i zbiera wyjscie.
fn capture(args: &[&str]) -> Vec<String> {
    let exe = match std::env::current_exe() {
        Ok(path) => path,
        Err(e) => return vec![format!("nie znam sciezki do medal: {}", e)],
    };
    match Command::new(exe).args(args).output() {
        Ok(output) => {
            let mut lines: Vec<String> = String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(|line| line.to_string())
                .collect();
            for line in String::from_utf8_lossy(&output.stderr).lines() {
                if !line.trim().is_empty() {
                    lines.push(format!("[stderr] {}", line));
                }
            }
            lines.push(format!("[kod wyjscia: {}]", output.status.code().unwrap_or(-1)));
            lines
        }
        Err(e) => vec![format!(
            "nie mozna uruchomic `medal {}`: {}",
            args.join(" "),
            e
        )],
    }
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
}

/// Zastepuje sciezke domowa przez `~` (raport nie musi zawierac nazwy uzytkownika).
fn redact_home(text: &str, home: Option<&std::path::Path>) -> String {
    match home {
        Some(home) => {
            let raw = home.display().to_string();
            if raw.is_empty() || raw == "/" {
                return text.to_string();
            }
            text.replace(&raw, "~")
        }
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_do_not_reach_the_report() {
        let mut cfg = Config::default();
        cfg.control_token = String::from("sekret-123");
        cfg.share_webhook = String::from("https://discord.com/api/webhooks/1/abc");
        cfg.share_hook = String::from("curl https://example.com/?k=xyz");
        let text = redacted_config(&cfg);
        assert!(!text.contains("sekret-123"));
        assert!(!text.contains("discord.com"));
        assert!(!text.contains("example.com"));
        assert!(text.contains("«ukryte»"));
    }

    #[test]
    fn home_path_becomes_tilde() {
        let home = std::path::PathBuf::from("/home/ktos");
        let text = redact_home("klipy: /home/ktos/clips/a.mp4", Some(&home));
        assert_eq!(text, "klipy: ~/clips/a.mp4");
    }

    #[test]
    fn section_truncates_very_long_output() {
        let lines: Vec<String> = (0..(MAX_SECTION_LINES + 5))
            .map(|index| format!("linia {}", index))
            .collect();
        let mut out = String::new();
        section(&mut out, "test", &lines);
        assert!(out.contains("=== test ==="));
        assert!(out.contains("5 linii wiecej"));
    }

    #[test]
    fn system_lines_have_version_and_threads() {
        let lines = system_lines();
        assert!(lines.iter().any(|line| line.contains(env!("CARGO_PKG_VERSION"))));
        assert!(lines.iter().any(|line| line.starts_with("watki CPU")));
    }
}
