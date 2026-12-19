//! Ścieżki aplikacji — niezależne od bieżącego katalogu roboczego.
//!
//! Windows: `%APPDATA%\medal` (ustawienia), `%LOCALAPPDATA%\medal` (logi,
//! aktualizacje). Linux/macOS: `~/.config/medal` i `~/.local/state/medal`.
//! `MEDAL_HOME` nadpisuje katalog bazowy — używają tego testy i selftest, żeby
//! nie dotykać prawdziwego profilu użytkownika.

use std::path::PathBuf;

/// Katalog z danymi aplikacji (ustawienia, konfiguracja UI).
pub fn config_dir() -> PathBuf {
    if let Some(home) = override_home() {
        return home;
    }
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("medal");
        }
    }
    home_dir().unwrap_or_else(|| PathBuf::from(".")).join(".config/medal")
}

/// Katalog na dane lokalne (logi, pobrane aktualizacje).
pub fn data_dir() -> PathBuf {
    if let Some(home) = override_home() {
        return home.join("state");
    }
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("medal");
        }
    }
    home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".local/state/medal")
}

/// Katalog z logami.
pub fn logs_dir() -> PathBuf {
    data_dir().join("logs")
}

/// Główny plik logu aplikacji desktopowej.
pub fn log_file() -> PathBuf {
    logs_dir().join("medal-desktop.log")
}

/// Plik ustawień interfejsu (motyw, okno, zasobnik, aktualizacje).
pub fn settings_file() -> PathBuf {
    config_dir().join("settings.toml")
}

/// Katalog, w którym leży uruchomiony plik `.exe` (a nie CWD).
pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|parent| parent.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Ścieżka do CLI (`medal.exe`) obok uruchomionego pliku lub w `PATH`.
pub fn cli_exe() -> Option<PathBuf> {
    let name = if cfg!(windows) { "medal.exe" } else { "medal" };
    let candidate = exe_dir().join(name);
    if candidate.is_file() {
        return Some(candidate);
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Konfiguracja silnika (`medal.toml`) używana przez aplikację okienkową.
///
/// Ścieżka jest stała i niezależna od CWD; `MEDAL_CONFIG` ma pierwszeństwo,
/// więc użytkownik może wskazać własny plik. CLI dostaje tę samą ścieżkę
/// argumentem `--config`, dzięki czemu okno i demon czytają jeden plik.
pub fn engine_config_file() -> PathBuf {
    if let Some(explicit) = std::env::var_os("MEDAL_CONFIG") {
        let path = PathBuf::from(explicit);
        if !path.as_os_str().is_empty() {
            return path;
        }
    }
    config_dir().join("medal.toml")
}

/// Katalog na pliki tymczasowe pobieranych aktualizacji.
pub fn updates_dir() -> PathBuf {
    data_dir().join("updates")
}

fn override_home() -> Option<PathBuf> {
    override_from(std::env::var_os("MEDAL_HOME"))
}

/// Czysta część `override_home` — dzięki temu test nie rusza środowiska procesu.
fn override_from(value: Option<std::ffi::OsString>) -> Option<PathBuf> {
    match value {
        Some(value) if !value.is_empty() => Some(PathBuf::from(value)),
        _ => None,
    }
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_dir_is_absolute_or_dot() {
        let dir = exe_dir();
        assert!(dir.is_absolute() || dir == PathBuf::from("."));
    }

    #[test]
    fn engine_config_lives_in_config_dir_or_medal_config() {
        let path = engine_config_file();
        assert!(path.is_absolute(), "{}", path.display());
        assert_eq!(path.file_name().and_then(|n| n.to_str()), Some("medal.toml"));
    }

    #[test]
    fn override_home_wins() {
        assert_eq!(
            override_from(Some(std::ffi::OsString::from("/tmp/medal-test-home"))),
            Some(PathBuf::from("/tmp/medal-test-home"))
        );
        assert_eq!(override_from(Some(std::ffi::OsString::new())), None);
        assert_eq!(override_from(None), None);
    }
}
