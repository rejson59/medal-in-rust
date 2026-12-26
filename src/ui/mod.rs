//! Natywny interfejs `medal-desktop` (Win32 + GDI, bez zależności).
//!
//! Moduły są dostępne tylko na Windows — reszta platform nadal buduje CLI,
//! testy i TUI. Wejście do aplikacji: [`run`] z [`Options`].

#[cfg(windows)]
pub mod app;
#[cfg(windows)]
pub mod draw;
#[cfg(windows)]
pub mod image;
#[cfg(windows)]
pub mod overlay;
#[cfg(windows)]
pub mod pages;
#[cfg(windows)]
pub mod player;
#[cfg(windows)]
pub mod settings;
#[cfg(windows)]
pub mod task;
#[cfg(windows)]
pub mod theme;
#[cfg(windows)]
pub mod tray;
#[cfg(windows)]
pub mod widgets;
#[cfg(windows)]
pub mod win32;

#[cfg(windows)]
pub use app::{run, Action, App, Options, Page};
#[cfg(windows)]
pub use settings::Settings;
#[cfg(windows)]
pub use theme::Mode;

/// Opcje startowe aplikacji okienkowej (poza Windows tylko sygnalizują brak UI).
#[cfg(not(windows))]
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub start_hidden: bool,
    pub selftest: bool,
    pub report: Option<std::path::PathBuf>,
}

/// Poza Windows aplikacja okienkowa nie istnieje — zwracamy kod 0, żeby
/// budowanie i testy na Linuksie/macOS pozostały zielone.
#[cfg(not(windows))]
pub fn run(_options: Options) -> i32 {
    eprintln!("medal-desktop: interfejs okienkowy jest dostępny tylko na Windows.");
    0
}
