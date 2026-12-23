//! medal — silnik klipowania gier (biblioteka).
//!
//! Ten sam kod obsługuje trzy fronty:
//!
//! * `medal` (CLI, `src/main.rs`) — bufor, zapis, diagnostyka, TUI,
//! * `medal-desktop` (`src/bin/medal-desktop.rs`) — natywne okno Win32,
//!   zasobnik, ustawienia, aktualizacje, edytor klipów,
//! * testy integracyjne i `selftest`, które nie potrzebują gry.
//!
//! Zasada projektowa: żadnych zależności z crates.io. Win32, GDI i WinHTTP są
//! wołane bezpośrednio, a formaty (MP4, `.res`, ICO, TOML, JSON) są pisane
//! w tym repozytorium.

pub mod audio;
pub mod auto_clip;
pub mod autostart;
pub mod bench;
pub mod cli;
pub mod config;
pub mod ffmpeg;
pub mod ffmpeg_fetch;
pub mod fsutil;
pub mod game;
pub mod hotkey;
pub mod ipc;
pub mod logging;
pub mod mp4;
pub mod notify;
pub mod overlay;
pub mod paths;
pub mod progress;
pub mod report;
pub mod ring;
pub mod selftest;
pub mod session;
pub mod setup;
pub mod share;
pub mod sha256;
pub mod signals;
pub mod stats;
pub mod tray;
pub mod tui;
pub mod ui;
pub mod update;
pub mod upload;
