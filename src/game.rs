//! Foreground window title -> clip name.
//!
//! When the hotkey fires we want `Elden Ring_2026-12-19_...` instead of
//! `clip_2026-12-19_...`, without asking the user which game is running.

/// Title of the window that currently has focus, if we can read it.
pub fn foreground_title() -> Option<String> {
    let raw = platform_title()?;
    clean(&raw)
}

fn clean(title: &str) -> Option<String> {
    let trimmed = title.trim().trim_matches('\u{0}');
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    // Desktop shells and our own window are not games.
    for skip in [
        "program manager",
        "desktop",
        "task switcher",
        "medal",
        "explorer",
    ] {
        if lower == skip {
            return None;
        }
    }
    let limited: String = trimmed.chars().take(60).collect();
    Some(limited)
}

#[cfg(windows)]
fn platform_title() -> Option<String> {
    use std::ffi::c_void;

    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> *mut c_void;
        fn GetWindowTextW(hwnd: *mut c_void, buffer: *mut u16, max: i32) -> i32;
    }

    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return None;
    }
    let mut buffer = [0u16; 512];
    let len = unsafe { GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
    if len <= 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buffer[..len as usize]))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_title() -> Option<String> {
    let output = std::process::Command::new("xdotool")
        .args(["getactivewindow", "getwindowname"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let title = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if title.is_empty() {
        None
    } else {
        Some(title)
    }
}

#[cfg(target_os = "macos")]
fn platform_title() -> Option<String> {
    // Reading the focused window needs the Accessibility permission; not worth
    // prompting for it on every save.
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_desktop_windows() {
        assert_eq!(clean("Program Manager"), None);
        assert_eq!(clean("   "), None);
    }

    #[test]
    fn keeps_game_titles_and_truncates() {
        assert_eq!(clean("Elden Ring"), Some(String::from("Elden Ring")));
        let long = "A".repeat(120);
        assert_eq!(clean(&long).map(|s| s.chars().count()), Some(60));
    }
}
