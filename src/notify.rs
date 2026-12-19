//! "Clip saved" feedback that does not need a GUI toolkit.
//!
//! A system beep is enough to know the hotkey worked (a clipper must not steal
//! focus); where a notification daemon exists we also post a short toast.

#[cfg(not(windows))]
use crate::ffmpeg::find_binary;
#[cfg(not(windows))]
use std::process::Command;

/// Signature click that the clip landed.
pub fn beep() {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        extern "system" {
            fn MessageBeep(kind: u32) -> i32;
        }
        // MB_ICONASTERISK
        unsafe {
            MessageBeep(0x0000_0040);
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(player) = find_binary("afplay") {
            let _ = Command::new(player)
                .arg("/System/Library/Sounds/Glass.aiff")
                .spawn();
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // No portable beep without a terminal; a toast below covers it.
        let _ = Command::new("sh").args(["-c", "printf '\\a'"]).spawn();
    }
}

/// Desktop notification (best effort — silently skipped when unavailable).
pub fn toast(title: &str, body: &str) {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(send) = find_binary("notify-send") {
            let _ = Command::new(send)
                .args(["-a", "medal", "-t", "4000", title, body])
                .spawn();
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(script) = find_binary("osascript") {
            let command = format!(
                "display notification \"{}\" with title \"{}\"",
                body.replace('"', "'"),
                title.replace('"', "'")
            );
            let _ = Command::new(script).args(["-e", &command]).spawn();
        }
    }
    #[cfg(windows)]
    {
        // Windows toast needs PowerShell + a registered AppID; the beep is the
        // reliable signal, so we keep this path silent.
        let _ = (title, body);
    }
}

/// Both signals, used after a successful save.
pub fn clip_saved(title: &str, detail: &str) {
    beep();
    toast(title, detail);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn does_not_panic_without_a_desktop() {
        // Nothing to assert — just make sure the "best effort" paths are silent.
        toast("medal", "test");
    }
}
