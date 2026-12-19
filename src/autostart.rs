//! `medal autostart on|off|status` — run the replay buffer with the session,
//! without asking the user to edit shortcuts by hand.

use std::path::PathBuf;
#[cfg(windows)]
use std::process::Command;

pub enum Mode {
    On,
    Off,
    Status,
}

impl Mode {
    pub fn parse(text: &str) -> Option<Mode> {
        match text.trim().to_ascii_lowercase().as_str() {
            "" | "status" | "show" => Some(Mode::Status),
            "on" | "enable" | "install" => Some(Mode::On),
            "off" | "disable" | "uninstall" | "remove" => Some(Mode::Off),
            _ => None,
        }
    }
}

fn exe_path() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| format!("nie znam sciezki do medal: {}", e))
}

/// `tray` wybiera, co ma sie uruchamiac po zalogowaniu: `medal tray`
/// (ikona + menu) czy samo `medal run`.
pub fn apply(mode: Mode, tray: bool) -> Result<String, String> {
    match mode {
        Mode::Status => status(),
        Mode::On => install(tray),
        Mode::Off => remove(),
    }
}

#[cfg(windows)]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

#[cfg(windows)]
fn install(tray: bool) -> Result<String, String> {
    let exe = exe_path()?;
    let mode = if tray { "tray" } else { "run" };
    // `start /min` keeps the console out of the way at logon.
    let command = format!(r#"cmd /c start "" /min "{}" {}"#, exe.display(), mode);
    run_reg(&["add", RUN_KEY, "/v", "Medal", "/t", "REG_SZ", "/d", &command, "/f"])?;
    Ok(format!(
        "autostart wlaczony (HKCU Run): {} {}",
        exe.display(),
        mode
    ))
}

#[cfg(windows)]
fn remove() -> Result<String, String> {
    match run_reg(&["delete", RUN_KEY, "/v", "Medal", "/f"]) {
        Ok(_) => Ok(String::from("autostart wylaczony")),
        Err(_) => Ok(String::from("autostart i tak nie byl ustawiony")),
    }
}

#[cfg(windows)]
fn status() -> Result<String, String> {
    match run_reg(&["query", RUN_KEY, "/v", "Medal"]) {
        Ok(text) => {
            let line = text
                .lines()
                .find(|line| line.contains("Medal"))
                .unwrap_or("")
                .trim()
                .to_string();
            let mode = if line.contains("tray") { "z ikona" } else { "w tle" };
            Ok(format!("autostart: wlaczony ({}, {})", mode, line))
        }
        Err(_) => Ok(String::from("autostart: wylaczony")),
    }
}

#[cfg(windows)]
fn run_reg(args: &[&str]) -> Result<String, String> {
    let output = Command::new("reg")
        .args(args)
        .output()
        .map_err(|e| format!("nie mozna uruchomic `reg`: {}", e))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn desktop_file() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config/autostart/medal.desktop")
}

#[cfg(all(unix, not(target_os = "macos")))]
fn install(tray: bool) -> Result<String, String> {
    let exe = exe_path()?;
    let path = desktop_file();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("nie moge utworzyc {}: {}", parent.display(), e))?;
    }
    let body = format!(
        "[Desktop Entry]\nType=Application\nName=Medal\nComment=Bufor powtorki medal\nExec=\"{}\" run\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        exe.display()
    );
    std::fs::write(&path, body).map_err(|e| format!("nie moge zapisac {}: {}", path.display(), e))?;
    Ok(if tray {
        format!(
            "autostart wlaczony: {} (ikona w zasobniku jest tylko na Windows — wpisano `run`)",
            path.display()
        )
    } else {
        format!("autostart wlaczony: {}", path.display())
    })
}

#[cfg(all(unix, not(target_os = "macos")))]
fn remove() -> Result<String, String> {
    let path = desktop_file();
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| format!("nie moge usunac {}: {}", path.display(), e))?;
        Ok(format!("autostart wylaczony (usunieto {})", path.display()))
    } else {
        Ok(String::from("autostart i tak nie byl ustawiony"))
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn status() -> Result<String, String> {
    let path = desktop_file();
    if path.exists() {
        Ok(format!("autostart: wlaczony ({})", path.display()))
    } else {
        Ok(String::from("autostart: wylaczony"))
    }
}

#[cfg(target_os = "macos")]
fn plist_file() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join("Library/LaunchAgents/pl.medal.clipper.plist")
}

#[cfg(target_os = "macos")]
fn install(tray: bool) -> Result<String, String> {
    let exe = exe_path()?;
    let path = plist_file();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("nie moge utworzyc {}: {}", parent.display(), e))?;
    }
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>Label</key><string>pl.medal.clipper</string>\n<key>ProgramArguments</key><array><string>{}</string><string>run</string></array>\n<key>RunAtLoad</key><true/>\n<key>KeepAlive</key><false/>\n</dict></plist>\n",
        exe.display()
    );
    std::fs::write(&path, body).map_err(|e| format!("nie moge zapisac {}: {}", path.display(), e))?;
    let note = if tray {
        " (ikona w zasobniku jest tylko na Windows — wpisano `run`)"
    } else {
        ""
    };
    Ok(format!(
        "autostart wlaczony: {}{} (wyloguj sie i zaloguj, albo: launchctl load {})",
        path.display(),
        note,
        path.display()
    ))
}

#[cfg(target_os = "macos")]
fn remove() -> Result<String, String> {
    let path = plist_file();
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| format!("nie moge usunac {}: {}", path.display(), e))?;
        Ok(format!("autostart wylaczony (usunieto {})", path.display()))
    } else {
        Ok(String::from("autostart i tak nie byl ustawiony"))
    }
}

#[cfg(target_os = "macos")]
fn status() -> Result<String, String> {
    let path = plist_file();
    if path.exists() {
        Ok(format!("autostart: wlaczony ({})", path.display()))
    } else {
        Ok(String::from("autostart: wylaczony"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modes() {
        assert!(matches!(Mode::parse("on"), Some(Mode::On)));
        assert!(matches!(Mode::parse("OFF"), Some(Mode::Off)));
        assert!(matches!(Mode::parse(""), Some(Mode::Status)));
        assert!(Mode::parse("moze").is_none());
    }
}
