//! Powiadomienia na ekranie (overlay) — wspólne API dla CLI i aplikacji okienkowej.
//!
//! Na Windows rysuje je [`crate::ui::overlay`]: osobny wątek z warstwowym oknem
//! (`WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE`), więc powiadomienie
//! „klip zapisany” widać nad grą, a kliknięcia i fokus zostają w grze.
//! Na innych systemach funkcje są bezpiecznymi no-opami, żeby silnik, testy i TUI
//! budowały się bez zmian.

use std::sync::atomic::{AtomicBool, Ordering};

/// Żywy stan bufora wyświetlany na grze (tryb trwałego overlayu).
/// Aplikacja wypełnia go przez [`set_live`], wątek nakładki czyta co 1000 ms.
#[derive(Clone, Debug)]
pub struct LiveStatus {
    /// Czas nagrania (ms) — policzony z `out_time_ms` telemetrii.
    pub elapsed_ms: u64,
    /// Aktualny FPS encodera.
    pub fps: f64,
    /// Bitrate w kbps.
    pub bitrate_kbps: u64,
    /// Długość bufora (ms).
    pub span_ms: u64,
    /// Ustawiona długość bufora (s).
    pub buffer_seconds: f64,
    /// Gra w fokusie (tytuł okna) — pokazana w overlay jak w Medal.
    pub game: Option<String>,
}

/// Rodzaj powiadomienia — dobiera akcent i ikonę.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Klip zapisany (`success`).
    Saved,
    /// Bufor wystartował (`accent`).
    Started,
    /// Bufor zatrzymany (`muted`).
    Stopped,
    /// Błąd zapisu/encji (`danger`).
    Error,
    /// Zwykła informacja.
    Info,
}

impl Kind {
    /// Nazwa do logów (`saved`, `started`, `stopped`, `error`, `info`).
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Saved => "saved",
            Kind::Started => "started",
            Kind::Stopped => "stopped",
            Kind::Error => "error",
            Kind::Info => "info",
        }
    }

    /// Odczyt z tekstu (argument `--kind`), domyślnie `Info`.
    pub fn parse(text: &str) -> Kind {
        match text.trim().to_ascii_lowercase().as_str() {
            "saved" | "klip" | "clip" => Kind::Saved,
            "started" | "start" | "bufor" => Kind::Started,
            "stopped" | "stop" => Kind::Stopped,
            "error" | "blad" | "błąd" => Kind::Error,
            _ => Kind::Info,
        }
    }
}

/// Róg ekranu, w którym pojawia się nakładka.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    pub fn as_str(self) -> &'static str {
        match self {
            Corner::TopLeft => "top-left",
            Corner::TopRight => "top-right",
            Corner::BottomLeft => "bottom-left",
            Corner::BottomRight => "bottom-right",
        }
    }

    pub fn parse(text: &str) -> Option<Corner> {
        match text.trim().to_ascii_lowercase().as_str() {
            "top-left" | "top_left" | "lewy-gora" | "lewy-góra" => Some(Corner::TopLeft),
            "top-right" | "top_right" | "prawy-gora" | "prawy-góra" => Some(Corner::TopRight),
            "bottom-left" | "bottom_left" | "lewy-dol" | "lewy-dół" => Some(Corner::BottomLeft),
            "bottom-right" | "bottom_right" | "prawy-dol" | "prawy-dół" => {
                Some(Corner::BottomRight)
            }
            _ => None,
        }
    }
}

static ENABLED: AtomicBool = AtomicBool::new(true);

/// Ustawienia nakładki z `[overlay]` w `medal.toml` (wołane raz przy starcie).
pub fn configure(enabled: bool, corner: &str, seconds: f32) {
    let corner = Corner::parse(corner).unwrap_or(Corner::BottomLeft);
    let seconds = seconds.clamp(1.0, 15.0);
    ENABLED.store(enabled, Ordering::Relaxed);
    imp::configure(corner, seconds);
    crate::logging::log_info(
        "overlay",
        &format!(
            "nakladka: {} (rog: {}, {:.1}s)",
            if enabled { "wlaczona" } else { "wylaczona" },
            corner.as_str(),
            seconds
        ),
    );
}

/// Czy nakładka jest włączona i możliwa do narysowania na tej platformie.
pub fn available() -> bool {
    ENABLED.load(Ordering::Relaxed) && imp::available()
}

/// Kolejkuje dowolne powiadomienie (rysowane jedno po drugim).
pub fn notify(kind: Kind, title: impl Into<String>, detail: impl Into<String>) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let title = title.into();
    let detail = detail.into();
    crate::logging::log_info(
        "overlay",
        &format!("{}: {} — {}", kind.as_str(), title, detail),
    );
    imp::notify(kind, title, detail);
}

/// „Klip zapisany · Elden Ring · 30 s".
pub fn notify_saved(title: &str, game: Option<&str>, seconds: f64) {
    let detail = match game {
        Some(game) if !game.trim().is_empty() => format!("{} · {:.0} s", game.trim(), seconds),
        _ => format!("{:.0} s · w katalogu klipów", seconds),
    };
    notify(Kind::Saved, "Klip zapisany", format!("{} · {}", title, detail));
}

/// Błąd zapisu klipu — widoczny od razu, bez szukania logu.
pub fn notify_error(text: &str) {
    notify(Kind::Error, "Nie udało się zapisać klipu", text);
}

/// Bufor powtórki wystartował.
pub fn notify_started(buffer_seconds: f64) {
    notify(
        Kind::Started,
        "Bufor działa",
        format!("Ostatnie {:.0} s jest gotowe do zapisu", buffer_seconds),
    );
}

/// Bufor zatrzymany (stop, wyjście, brak gry).
pub fn notify_stopped() {
    notify(Kind::Stopped, "Bufor zatrzymany", "Klipy zapisane do tej pory zostają");
}

/// Aktualizuje żywy stan bufora — pokazuje liczniki (czas, FPS, bitrate,
/// przebieg) na grze przez [`crate::ui::overlay`]. Wywoływane przez GUI, gdy
/// bufór działa. Bezoperacyjne na nie-Windows.
pub fn set_live(status: LiveStatus) {
    #[cfg(windows)]
    imp::set_live(status);
    #[cfg(not(windows))]
    drop(status);
}

/// Wyłącza żywy stan bufora — overlay wchodzi w tryb powiadomień.
pub fn clear_live() {
    #[cfg(windows)]
    imp::clear_live();
}

#[cfg(windows)]
pub use crate::ui::overlay::show_and_wait;

/// Na innych systemach nakładki nie ma — zwracamy `false`.
#[cfg(not(windows))]
pub fn show_and_wait(_kind: Kind, _title: &str, _detail: &str, _seconds: f32) -> bool {
    false
}

#[cfg(windows)]
use crate::ui::overlay as imp;

#[cfg(not(windows))]
#[allow(dead_code)] // API overlayu jest używane tylko na Windows.
mod imp {
    use super::{Corner, Kind, LiveStatus};

    pub fn configure(_corner: Corner, _seconds: f32) {}

    pub fn available() -> bool {
        false
    }

    pub fn notify(_kind: Kind, _title: String, _detail: String) {}

    pub fn set_live(_status: LiveStatus) {}

    pub fn clear_live() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_corners_in_both_languages() {
        assert_eq!(Corner::parse("bottom-left"), Some(Corner::BottomLeft));
        assert_eq!(Corner::parse(" Top-Right "), Some(Corner::TopRight));
        assert_eq!(Corner::parse("prawy-dół"), Some(Corner::BottomRight));
        assert_eq!(Corner::parse("srodek"), None);
    }

    #[test]
    fn parses_kinds() {
        assert_eq!(Kind::parse("klip"), Kind::Saved);
        assert_eq!(Kind::parse("STOP"), Kind::Stopped);
        assert_eq!(Kind::parse("błąd"), Kind::Error);
        assert_eq!(Kind::parse("cokolwiek"), Kind::Info);
        assert_eq!(Kind::Saved.as_str(), "saved");
    }
}
