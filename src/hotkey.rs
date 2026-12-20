//! Global hotkey.
//!
//! Windows: `GetAsyncKeyState` polled at 100 Hz from a dedicated thread — one
//! FFI call, no message loop, ~0.001 % CPU. (RegisterHotKey would need a window
//! and would steal the key from the game.)
//! Linux: `/dev/input/eventN` via evdev when the user is in the `input` group;
//! otherwise the control socket (`medal save`) is the trigger.

use crate::config::Config;
use crate::session::{perform_save, Shared};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// Virtual-key codes for the function keys (Windows).
#[allow(dead_code)]
fn vk_code(name: &str) -> Option<i32> {
    let name = name.trim().to_ascii_uppercase();
    if let Some(rest) = name.strip_prefix('F') {
        if let Ok(n) = rest.parse::<u32>() {
            if (1..=24).contains(&n) {
                return Some(0x70 + n as i32 - 1);
            }
        }
    }
    match name.as_str() {
        "PRINTSCREEN" | "PRTSC" => Some(0x2C),
        "INSERT" | "INS" => Some(0x2D),
        "PAUSE" => Some(0x13),
        "SCROLLLOCK" => Some(0x91),
        _ => name
            .chars()
            .next()
            .filter(|_| name.len() == 1)
            .map(|c| c as i32),
    }
}

#[allow(dead_code)]
fn evdev_code(name: &str) -> Option<u16> {
    let name = name.trim().to_ascii_uppercase();
    let n: u32 = name.strip_prefix('F')?.parse().ok()?;
    // KEY_F1 = 59, KEY_F10 = 68, then F11 = 87, F12 = 88
    match n {
        1..=10 => Some(58 + n as u16),
        11 => Some(87),
        12 => Some(88),
        _ => None,
    }
}

/// Czy nazwa klawisza ma sens na tej platformie (`F8`, `F12`, `PRINTSCREEN`, `K`).
pub fn is_supported(name: &str) -> bool {
    #[cfg(windows)]
    {
        vk_code(name).is_some()
    }
    #[cfg(not(windows))]
    {
        evdev_code(name).is_some() || name.trim().eq_ignore_ascii_case("off")
    }
}

pub fn spawn(cfg: Arc<Config>, shared: Arc<Shared>) {
    let key = cfg.hotkey.trim().to_string();
    let lowered = key.to_ascii_lowercase();
    if lowered.is_empty() || lowered == "off" || lowered == "none" || lowered == "disabled" {
        println!("[medal] globalny skrot wylaczony — zapisuj przez `medal save`");
        return;
    }
    thread::Builder::new()
        .name(String::from("medal-hotkey"))
        .spawn(move || {
            imp::listen(&cfg, &shared, &key);
        })
        .ok();
}

/// Saves a clip in response to a hotkey press and prints what happened.
pub fn trigger_save(shared: &Shared) {
    let seconds = shared.cfg.buffer_seconds;
    match perform_save(shared, seconds, "hotkey") {
        Ok(result) => {
            println!(
                "[medal] KLIP ZAPISANY: {} \"{}\" ({:.1}s, {}) w {} ms",
                result.path.display(),
                result.title,
                result.seconds,
                crate::fsutil::human_bytes(result.bytes),
                result.elapsed_ms
            );
            for line in &result.messages {
                println!("[medal] {}", line);
            }
        }
        Err(e) => {
            println!("[medal] nie udalo sie zapisac klipu: {}", e);
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;

    // `GetAsyncKeyState` lives in user32.dll — MSVC needs the import library.
    #[link(name = "user32")]
    extern "system" {
        fn GetAsyncKeyState(vkey: i32) -> i16;
    }

    pub fn listen(cfg: &Config, shared: &Shared, key: &str) {
        let vk = match super::vk_code(key) {
            Some(v) => v,
            None => {
                eprintln!("[medal] nieznany klawisz skrotu „{}” — uzyj np. F8", key);
                return;
            }
        };
        println!("[medal] globalny skrot: {} (VK 0x{:02X})", key, vk);
        let mut was_down = false;
        loop {
            thread::sleep(Duration::from_millis(10));
            let state = unsafe { GetAsyncKeyState(vk) };
            let is_down = (state as u16 & 0x8000) != 0;
            if is_down && !was_down {
                trigger_save(shared);
            }
            was_down = is_down;
            let _ = cfg;
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use super::*;
    use std::fs::File;
    use std::io::Read;

    pub fn listen(cfg: &Config, shared: &Shared, key: &str) {
        let code = match super::evdev_code(key) {
            Some(c) => c,
            None => cfg.hotkey_linux_code,
        };
        let path = cfg.hotkey_device.clone();
        let mut file = match File::open(&path) {
            Ok(f) => f,
            Err(e) => {
                eprintln!(
                    "[medal] hotkey: nie moge otworzyc {} ({}).\n\
                     [medal] dodaj sie do grupy `input` albo uzywaj `medal save`.",
                    path, e
                );
                return;
            }
        };
        println!(
            "[medal] hotkey: {} (evdev code {}) na {}",
            key, code, path
        );
        // `struct input_event { timeval, type, code, value }`
        let word = std::mem::size_of::<usize>();
        let ev_size = word * 2 + 8; // 64-bit: 24 B, 32-bit: 20 B
        let type_off = word * 2;
        let code_off = type_off + 2;
        let value_off = code_off + 2;
        let mut buf = vec![0u8; ev_size];
        loop {
            if file.read_exact(&mut buf).is_err() {
                thread::sleep(Duration::from_millis(500));
                continue;
            }
            let ev_type = u16::from_ne_bytes([buf[type_off], buf[type_off + 1]]);
            let ev_code = u16::from_ne_bytes([buf[code_off], buf[code_off + 1]]);
            let value = i32::from_ne_bytes([
                buf[value_off],
                buf[value_off + 1],
                buf[value_off + 2],
                buf[value_off + 3],
            ]);
            // EV_KEY == 1, value 1 == key press (0 release, 2 autorepeat)
            if ev_type == 1 && ev_code == code && value == 1 {
                trigger_save(shared);
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;

    pub fn listen(_cfg: &Config, _shared: &Shared, key: &str) {
        println!(
            "[medal] hotkey: na macOS uzyj `medal save` (skrot „{}” nieaktywny)",
            key
        );
        loop {
            thread::sleep(Duration::from_secs(60));
        }
    }
}

#[cfg(not(any(windows, unix)))]
mod imp {
    use super::*;

    pub fn listen(_cfg: &Config, _shared: &Shared, _key: &str) {
        loop {
            thread::sleep(Duration::from_secs(60));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keycodes() {
        assert_eq!(vk_code("F8"), Some(0x77));
        assert_eq!(vk_code("f1"), Some(0x70));
        assert_eq!(evdev_code("F8"), Some(66));
        assert_eq!(evdev_code("F12"), Some(88));
    }
}
