//! Trwałe ustawienia aplikacji okienkowej (motyw, okno, taca, aktualizacje).
//!
//! Plik to czytelny TOML bez zależności: `%APPDATA%\medal\settings.toml`
//! (albo `$MEDAL_HOME/settings.toml`). Zapis jest atomowy (plik tymczasowy +
//! rename), więc przerwany zapis nie psuje konfiguracji.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use crate::paths;
use crate::ui::theme::Mode;
use crate::ui::win32::Rect;

pub const DEFAULT_UPDATE_SOURCE: &str = crate::update::DEFAULT_SOURCE;

#[derive(Clone, Debug, PartialEq)]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}

impl Default for WindowState {
    fn default() -> Self {
        WindowState {
            x: i32::MIN,
            y: i32::MIN,
            width: 1180,
            height: 760,
            maximized: false,
        }
    }
}

impl WindowState {
    pub fn has_position(&self) -> bool {
        self.x != i32::MIN && self.y != i32::MIN
    }

    pub fn rect(&self) -> Rect {
        Rect::new(self.x, self.y, self.x + self.width, self.y + self.height)
    }

    /// Przywraca rozmiar/pozycję tak, by okno było widoczne na ekranie roboczym
    /// (monitor mógł zniknąć, rozdzielczość się zmienić).
    pub fn clamped(&self, work: Rect) -> WindowState {
        let min_width = 720.max(240);
        let min_height = 480.max(200);
        let mut width = self.width.max(min_width);
        let mut height = self.height.max(min_height);
        width = width.min(work.width().max(min_width));
        height = height.min(work.height().max(min_height));

        let mut x = if self.has_position() { self.x } else { work.left + (work.width() - width) / 2 };
        let mut y = if self.has_position() { self.y } else { work.top + (work.height() - height) / 3 };

        // Zapas widocznego fragmentu paska tytułu — inaczej okna nie da się złapać.
        let margin = 64;
        let max_x = work.right - margin;
        let max_y = work.bottom - margin;
        if x > max_x {
            x = max_x;
        }
        if y > max_y {
            y = max_y;
        }
        if x + width < work.left + margin {
            x = work.left + margin - width;
        }
        if y + height < work.top + margin {
            y = work.top + margin - height;
        }
        if y < work.top {
            y = work.top;
        }
        WindowState {
            x,
            y,
            width,
            height,
            maximized: self.maximized,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub window: WindowState,
    pub theme: Mode,
    pub minimize_to_tray: bool,
    pub close_to_tray: bool,
    pub start_minimized: bool,
    pub auto_check_updates: bool,
    pub update_source: String,
    pub last_check_unix: u64,
    pub cls_name: String,
    pub selected_page: String,
    /// Czy kreator pierwszego uruchomienia został ukończony (albo pominięty).
    pub onboarded: bool,
    /// Wersja pliku ustawień: pozwala jednorazowo zmienić domyślne wartości
    /// u osób, które mają już `settings.toml` ze starego wydania.
    pub ui_version: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            window: WindowState::default(),
            // Domyślnie ciemny limonkowy wygląd (niezależny od motywu Windows).
            theme: Mode::Dark,
            // Minimalizacja zostawia przycisk na pasku zadań, jak w każdym oknie.
            minimize_to_tray: false,
            close_to_tray: true,
            start_minimized: false,
            auto_check_updates: true,
            update_source: DEFAULT_UPDATE_SOURCE.to_string(),
            last_check_unix: 0,
            cls_name: String::new(),
            selected_page: "home".to_string(),
            onboarded: false,
            ui_version: 2,
        }
    }
}

impl Settings {
    pub fn path() -> PathBuf {
        paths::settings_file()
    }

    /// Wczytuje ustawienia; uszkodzone pola zachowują wartość domyślną,
    /// a problem trafia do listy ostrzeżeń (log + pasek statusu w UI).
    pub fn load() -> (Settings, Vec<String>) {
        Self::load_from(&Self::path())
    }

    pub fn load_from(path: &Path) -> (Settings, Vec<String>) {
        let mut settings = Settings::default();
        let mut warnings = Vec::new();
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                if error.kind() != std::io::ErrorKind::NotFound {
                    warnings.push(format!("Nie udało się odczytać {}: {error}", path.display()));
                }
                return (settings, warnings);
            }
        };
        let mut section = String::new();
        // Stare pliki nie mają klucza `onboarded` — taki użytkownik ma już
        // wszystko ustawione, więc kreator nie powinien się pokazać.
        let mut seen_onboarded = false;
        let mut seen_ui_version = false;
        for (index, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].trim().to_ascii_lowercase();
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                warnings.push(format!("{}:{}: pominięto wiersz", path.display(), index + 1));
                continue;
            };
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim();
            let parsed = match (section.as_str(), key.as_str()) {
                ("window", "x") => parse_int(value).map(|v| settings.window.x = v as i32),
                ("window", "y") => parse_int(value).map(|v| settings.window.y = v as i32),
                ("window", "width") => parse_int(value).map(|v| settings.window.width = v as i32),
                ("window", "height") => parse_int(value).map(|v| settings.window.height = v as i32),
                ("window", "maximized") => parse_bool(value).map(|v| settings.window.maximized = v),
                // Motyw zapisujemy w cudzysłowach (theme = "dark"), więc
                // najpierw zdejmujemy cytaty, dopiero potem parsujemy nazwę.
                ("ui", "theme") => match parse_string(value).as_deref().and_then(Mode::parse) {
                    Some(mode) => {
                        settings.theme = mode;
                        Some(())
                    }
                    None => None,
                },
                ("ui", "minimize_to_tray") => {
                    parse_bool(value).map(|v| settings.minimize_to_tray = v)
                }
                ("ui", "close_to_tray") => parse_bool(value).map(|v| settings.close_to_tray = v),
                ("ui", "start_minimized") => parse_bool(value).map(|v| settings.start_minimized = v),
                ("ui", "page") => parse_string(value).map(|v| settings.selected_page = v),
                ("ui", "onboarded") => {
                    seen_onboarded = true;
                    parse_bool(value).map(|v| settings.onboarded = v)
                }
                ("ui", "ui_version") => {
                    seen_ui_version = true;
                    parse_int(value).map(|v| settings.ui_version = v.max(0) as u32)
                }
                ("updates", "auto_check") => parse_bool(value).map(|v| settings.auto_check_updates = v),
                ("updates", "source") => parse_string(value).map(|v| settings.update_source = v),
                ("updates", "last_check_unix") => {
                    parse_int(value).map(|v| settings.last_check_unix = v.max(0) as u64)
                }
                ("cli", "last_class") => parse_string(value).map(|v| settings.cls_name = v),
                _ => {
                    warnings.push(format!(
                        "{}:{}: nieznany klucz [{section}] {key}",
                        path.display(),
                        index + 1
                    ));
                    continue;
                }
            };
            if parsed.is_none() {
                warnings.push(format!(
                    "{}:{}: niepoprawna wartość {value:?} dla [{section}] {key}",
                    path.display(),
                    index + 1
                ));
            }
        }
        if !seen_onboarded {
            settings.onboarded = true;
        }
        if !seen_ui_version {
            // Jednorazowa migracja starych plików: limonkowy motyw, zwykła
            // minimalizacja do paska zadań i sprawdzanie `update.json` na `main`
            // zamiast starego endpointu GitHub Releases.
            if settings.theme == Mode::System {
                settings.theme = Mode::Dark;
            }
            settings.minimize_to_tray = false;
            if settings.update_source.contains("api.github.com/repos/rejson59/medal-in-rust/releases") {
                settings.update_source = DEFAULT_UPDATE_SOURCE.to_string();
            }
            settings.ui_version = 2;
        }
        (settings, warnings)
    }

    /// Zapisuje ustawienia, zwracając błąd zamiast paniki.
    pub fn save(&self) -> Result<(), String> {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|error| format!("Nie można utworzyć {}: {error}", dir.display()))?;
        }
        let mut text = String::from("# Kliper — ustawienia (edytuj przy zamkniętej aplikacji)\n\n");
        text.push_str("[window]\n");
        text.push_str(&format!("x = {}\n", self.window.x));
        text.push_str(&format!("y = {}\n", self.window.y));
        text.push_str(&format!("width = {}\n", self.window.width));
        text.push_str(&format!("height = {}\n", self.window.height));
        text.push_str(&format!("maximized = {}\n\n", self.window.maximized));
        text.push_str("[ui]\n");
        text.push_str(&format!("theme = \"{}\"\n", self.theme.as_str()));
        text.push_str(&format!("minimize_to_tray = {}\n", self.minimize_to_tray));
        text.push_str(&format!("close_to_tray = {}\n", self.close_to_tray));
        text.push_str(&format!("start_minimized = {}\n", self.start_minimized));
        text.push_str(&format!("page = \"{}\"\n", escape(&self.selected_page)));
        text.push_str(&format!("onboarded = {}\n", self.onboarded));
        text.push_str(&format!("ui_version = {}\n\n", self.ui_version));
        text.push_str("[updates]\n");
        text.push_str(&format!("auto_check = {}\n", self.auto_check_updates));
        text.push_str(&format!("source = \"{}\"\n", escape(&self.update_source)));
        text.push_str(&format!("last_check_unix = {}\n\n", self.last_check_unix));
        text.push_str("[cli]\n");
        text.push_str(&format!("last_class = \"{}\"\n", escape(&self.cls_name)));
        let temp = path.with_extension("toml.tmp");
        std::fs::write(&temp, text.as_bytes())
            .map_err(|error| format!("Nie można zapisać {}: {error}", temp.display()))?;
        std::fs::rename(&temp, &path)
            .map_err(|error| format!("Nie można podmienić {}: {error}", path.display()))?;
        Ok(())
    }
}

fn parse_int(value: &str) -> Option<i64> {
    value.trim().trim_end_matches(',').parse::<i64>().ok()
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "tak" | "1" | "on" => Some(true),
        "false" | "nie" | "0" | "off" => Some(false),
        _ => None,
    }
}

fn parse_string(value: &str) -> Option<String> {
    let value = value.trim();
    let trimmed = value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(value);
    Some(trimmed.to_string())
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_round_trip_fields() {
        let settings = Settings::default();
        assert_eq!(settings.theme, Mode::Dark);
        assert!(!settings.minimize_to_tray);
        assert_eq!(settings.ui_version, 2);
        assert!(settings.close_to_tray);
        assert_eq!(settings.selected_page, "home");
        assert_eq!(settings.update_source, crate::update::DEFAULT_SOURCE);
    }

    #[test]
    fn clamp_keeps_window_on_screen() {
        let work = Rect::new(0, 0, 1600, 900);
        let off = WindowState {
            x: 5000,
            y: -500,
            width: 1180,
            height: 760,
            maximized: false,
        };
        let fixed = off.clamped(work);
        assert!(fixed.x < work.right);
        assert!(fixed.y >= work.top);
        assert!(fixed.x + fixed.width > work.left);
    }

    #[test]
    fn clamp_rejects_tiny_sizes() {
        let work = Rect::new(0, 0, 1280, 720);
        let tiny = WindowState {
            x: 10,
            y: 10,
            width: 100,
            height: 80,
            maximized: false,
        };
        let fixed = tiny.clamped(work);
        assert!(fixed.width >= 720);
        assert!(fixed.height >= 480);
    }

    #[test]
    fn parses_known_keys_and_flags_garbage() {
        let dir = std::env::temp_dir().join(format!("medal-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.toml");
        std::fs::write(
            &path,
            "[window]\nx = 40\ny = 60\nwidth = 1000\n\n[ui]\ntheme = \"dark\"\nclose_to_tray = false\n\n[updates]\nsource = \"http://example.test/feed.json\"\n",
        )
        .unwrap();
        let (settings, warnings) = Settings::load_from(&path);
        assert_eq!(settings.window.x, 40);
        assert_eq!(settings.window.width, 1000);
        assert_eq!(settings.window.height, 760);
        assert_eq!(settings.theme, Mode::Dark);
        assert!(!settings.close_to_tray);
        assert_eq!(settings.update_source, "http://example.test/feed.json");
        assert!(warnings.is_empty(), "{warnings:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_values_keep_defaults_and_warn() {
        let dir = std::env::temp_dir().join(format!("medal-settings-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.toml");
        std::fs::write(&path, "[window]\nx = abc\n[ui]\ntheme = \"neon\"\n")
            .unwrap();
        let (settings, warnings) = Settings::load_from(&path);
        assert_eq!(settings.window.x, i32::MIN);
        assert_eq!(settings.theme, Mode::Dark);
        assert_eq!(warnings.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_old_minimize_and_theme_defaults_once() {
        let dir = std::env::temp_dir().join(format!("medal-settings-v1-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.toml");
        std::fs::write(
            &path,
            "[ui]\ntheme = \"system\"\nminimize_to_tray = true\nclose_to_tray = true\n",
        )
        .unwrap();
        let (settings, _) = Settings::load_from(&path);
        assert_eq!(settings.theme, Mode::Dark);
        assert!(!settings.minimize_to_tray);
        assert_eq!(settings.update_source, DEFAULT_UPDATE_SOURCE);
        assert_eq!(settings.ui_version, 2);
        // Po zapisaniu `ui_version = 2` wybory użytkownika są już szanowane.
        std::fs::write(
            &path,
            "[ui]\ntheme = \"light\"\nminimize_to_tray = true\nui_version = 2\n",
        )
        .unwrap();
        let (reloaded, _) = Settings::load_from(&path);
        assert_eq!(reloaded.theme, Mode::Light);
        assert!(reloaded.minimize_to_tray);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
