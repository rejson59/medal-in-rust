//! Foreground window title -> clip name.
//!
//! When the hotkey fires we want `Elden Ring_2026-12-19_...` instead of
//! `clip_2026-12-19_...`, without asking the user which game is running.

fn basename(path: &str) -> String {
    let cut = path
        .rsplit(|c| c == '\\' || c == '/')
        .next()
        .unwrap_or(path);
    cut.trim().to_ascii_lowercase()
}

/// Executable name of the focused window (`cs2.exe`, `eldenring.exe`), lowercased.
pub fn foreground_process() -> Option<String> {
    platform_process()
}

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
fn platform_process() -> Option<String> {
    use std::ffi::c_void;

    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> *mut c_void;
        fn GetWindowThreadProcessId(hwnd: *mut c_void, pid: *mut u32) -> u32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn QueryFullProcessImageNameW(
            handle: *mut c_void,
            flags: u32,
            buffer: *mut u16,
            size: *mut u32,
        ) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return None;
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut buffer = [0u16; 1024];
        let mut size = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut size);
        let _ = CloseHandle(handle);
        if ok == 0 || size == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&buffer[..size as usize]);
        Some(basename(&path))
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_process() -> Option<String> {
    let output = std::process::Command::new("xdotool")
        .args(["getactivewindow", "getwindowpid"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let pid = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if pid.is_empty() {
        return None;
    }
    let cmdline = std::fs::read(format!("/proc/{}/cmdline", pid)).ok()?;
    let exe = cmdline.split(|byte| *byte == 0).next()?;
    let name = basename(&String::from_utf8_lossy(exe));
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

#[cfg(target_os = "macos")]
fn platform_process() -> Option<String> {
    None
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
    fn basename_handles_windows_and_unix_paths() {
        assert_eq!(basename("C:\\Games\\CS2\\cs2.exe"), "cs2.exe");
        assert_eq!(basename("/usr/bin/steam"), "steam");
        assert_eq!(basename("eldenring.exe"), "eldenring.exe");
    }

    #[test]
    fn keeps_game_titles_and_truncates() {
        assert_eq!(clean("Elden Ring"), Some(String::from("Elden Ring")));
        let long = "A".repeat(120);
        assert_eq!(clean(&long).map(|s| s.chars().count()), Some(60));
    }
}
