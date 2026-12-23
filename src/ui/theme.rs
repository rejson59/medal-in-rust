//! Palety kolorów i rozpoznawanie motywu Windows.
//!
//! Wygląd jak w kliencie medal.tv: głęboka grafitowa baza, karty z dużymi
//! miniaturami i **jeden** fioletowy akcent (`#7C5CFF`). Bez gradientów,
//! neonów i ciężkich cieni — tylko cienkie ramki i dużo powietrza.

#![allow(dead_code)]

use super::win32::{self, Colorref};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    System,
    Dark,
    Light,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::System => "system",
            Mode::Dark => "dark",
            Mode::Light => "light",
        }
    }

    pub fn parse(text: &str) -> Option<Mode> {
        match text.trim().to_ascii_lowercase().as_str() {
            "system" | "auto" => Some(Mode::System),
            "dark" | "ciemny" => Some(Mode::Dark),
            "light" | "jasny" => Some(Mode::Light),
            _ => None,
        }
    }

    /// Kolejny motyw w przełączniku (System → Ciemny → Jasny → System).
    pub fn next(self) -> Mode {
        match self {
            Mode::System => Mode::Dark,
            Mode::Dark => Mode::Light,
            Mode::Light => Mode::System,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Mode::System => "Systemowy",
            Mode::Dark => "Ciemny",
            Mode::Light => "Jasny",
        }
    }

    pub fn resolve(self, system_light: bool) -> bool {
        match self {
            Mode::System => system_light,
            Mode::Dark => false,
            Mode::Light => true,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub light: bool,
    pub window: Colorref,
    pub sidebar: Colorref,
    pub titlebar: Colorref,
    pub surface: Colorref,
    pub surface_alt: Colorref,
    pub hover: Colorref,
    pub pressed: Colorref,
    pub border: Colorref,
    pub border_strong: Colorref,
    pub text: Colorref,
    pub text_soft: Colorref,
    pub text_muted: Colorref,
    pub accent: Colorref,
    pub accent_hover: Colorref,
    pub accent_pressed: Colorref,
    pub on_accent: Colorref,
    pub accent_soft: Colorref,
    /// Tlo zaokraglonego kafelka ikon (style Medal: ikona w tile).
    pub icon_tile: Colorref,
    /// Ramka kafelka ikon.
    pub icon_tile_border: Colorref,
    pub success: Colorref,
    pub warning: Colorref,
    pub danger: Colorref,
    pub danger_soft: Colorref,
}

fn rgb(hex: (u8, u8, u8)) -> Colorref {
    win32::rgb_ref(hex)
}

pub fn dark() -> Palette {
    Palette {
        light: false,
        window: rgb((0x0E, 0x0E, 0x11)),
        sidebar: rgb((0x14, 0x14, 0x19)),
        titlebar: rgb((0x14, 0x14, 0x19)),
        surface: rgb((0x1A, 0x1A, 0x20)),
        surface_alt: rgb((0x22, 0x22, 0x2A)),
        hover: rgb((0x2A, 0x2A, 0x34)),
        pressed: rgb((0x33, 0x33, 0x3F)),
        border: rgb((0x27, 0x27, 0x30)),
        border_strong: rgb((0x38, 0x38, 0x44)),
        text: rgb((0xF4, 0xF4, 0xF7)),
        text_soft: rgb((0xC9, 0xC9, 0xD2)),
        text_muted: rgb((0x92, 0x92, 0x9F)),
        accent: rgb((0xB8, 0xE6, 0x3C)),
        accent_hover: rgb((0xC7, 0xEE, 0x63)),
        accent_pressed: rgb((0x9E, 0xC7, 0x2A)),
        on_accent: rgb((0x12, 0x12, 0x12)),
        accent_soft: rgb((0x1E, 0x2A, 0x10)),
        icon_tile: rgb((0x14, 0x16, 0x0F)),
        icon_tile_border: rgb((0x2C, 0x33, 0x19)),
        success: rgb((0x4A, 0xD6, 0x8A)),
        warning: rgb((0xE8, 0xB3, 0x5C)),
        danger: rgb((0xF0, 0x6B, 0x6B)),
        danger_soft: rgb((0x35, 0x1F, 0x22)),
    }
}

pub fn light() -> Palette {
    Palette {
        light: true,
        window: rgb((0xF6, 0xF6, 0xF9)),
        sidebar: rgb((0xEF, 0xEF, 0xF4)),
        titlebar: rgb((0xEF, 0xEF, 0xF4)),
        surface: rgb((0xFF, 0xFF, 0xFF)),
        surface_alt: rgb((0xF1, 0xF1, 0xF6)),
        hover: rgb((0xE8, 0xE8, 0xF0)),
        pressed: rgb((0xDD, 0xDD, 0xE8)),
        border: rgb((0xE2, 0xE2, 0xEA)),
        border_strong: rgb((0xCD, 0xCD, 0xD8)),
        text: rgb((0x17, 0x17, 0x1C)),
        text_soft: rgb((0x3C, 0x3C, 0x46)),
        text_muted: rgb((0x6B, 0x6B, 0x78)),
        accent: rgb((0x4E, 0x7D, 0x12)),
        accent_hover: rgb((0x5F, 0x93, 0x1E)),
        accent_pressed: rgb((0x3D, 0x6B, 0x0E)),
        on_accent: rgb((0xFF, 0xFF, 0xFF)),
        accent_soft: rgb((0xE8, 0xF0, 0xDA)),
        icon_tile: rgb((0xEC, 0xEF, 0xE4)),
        icon_tile_border: rgb((0xD3, 0xDA, 0xBC)),
        success: rgb((0x1F, 0x8A, 0x53)),
        warning: rgb((0x96, 0x6A, 0x18)),
        danger: rgb((0xC0, 0x3A, 0x3A)),
        danger_soft: rgb((0xFB, 0xE9, 0xE9)),
    }
}

/// Mieszanie dwóch kolorów (`t` = 0 → `a`, `t` = 1 → `b`). Bez alfa, bo GDI.
pub fn mix(a: Colorref, b: Colorref, t: f32) -> Colorref {
    let t = t.clamp(0.0, 1.0);
    let blend = |shift: u32| -> u8 {
        let left = ((a >> shift) & 0xFF) as f32;
        let right = ((b >> shift) & 0xFF) as f32;
        (left + (right - left) * t).round().clamp(0.0, 255.0) as u8
    };
    win32::rgb(blend(0), blend(8), blend(16))
}

pub fn palette(mode: Mode) -> Palette {
    if mode.resolve(win32::system_uses_light_theme()) {
        light()
    } else {
        dark()
    }
}
