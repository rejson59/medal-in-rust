//! Palety kolorów i rozpoznawanie motywu Windows.
//!
//! Zasada: spokojna, neutralna baza (grafity / chłodna biel) i **jeden** wyciszony
//! akcent (stalowy błękit). Żadnych neonów, gradientów ani ciężkich cieni.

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
        window: rgb((0x0F, 0x11, 0x14)),
        sidebar: rgb((0x11, 0x13, 0x17)),
        titlebar: rgb((0x11, 0x13, 0x17)),
        surface: rgb((0x16, 0x19, 0x1D)),
        surface_alt: rgb((0x1C, 0x20, 0x25)),
        hover: rgb((0x22, 0x26, 0x2C)),
        pressed: rgb((0x2A, 0x2F, 0x36)),
        border: rgb((0x26, 0x2B, 0x31)),
        border_strong: rgb((0x33, 0x39, 0x41)),
        text: rgb((0xE6, 0xE9, 0xEC)),
        text_soft: rgb((0xC2, 0xC8, 0xCE)),
        text_muted: rgb((0x94, 0x9C, 0xA5)),
        accent: rgb((0x84, 0xA2, 0xB4)),
        accent_hover: rgb((0x94, 0xB1, 0xC2)),
        accent_pressed: rgb((0x72, 0x8F, 0xA1)),
        on_accent: rgb((0x10, 0x13, 0x16)),
        accent_soft: rgb((0x24, 0x2E, 0x34)),
        success: rgb((0x7F, 0xB4, 0x92)),
        warning: rgb((0xC8, 0xA9, 0x78)),
        danger: rgb((0xD1, 0x8B, 0x86)),
        danger_soft: rgb((0x33, 0x25, 0x25)),
    }
}

pub fn light() -> Palette {
    Palette {
        light: true,
        window: rgb((0xF5, 0xF6, 0xF7)),
        sidebar: rgb((0xEE, 0xEF, 0xF1)),
        titlebar: rgb((0xEE, 0xEF, 0xF1)),
        surface: rgb((0xFF, 0xFF, 0xFF)),
        surface_alt: rgb((0xF2, 0xF3, 0xF5)),
        hover: rgb((0xE7, 0xE9, 0xEC)),
        pressed: rgb((0xDD, 0xE0, 0xE4)),
        border: rgb((0xE1, 0xE3, 0xE6)),
        border_strong: rgb((0xCE, 0xD2, 0xD7)),
        text: rgb((0x18, 0x1B, 0x1F)),
        text_soft: rgb((0x3B, 0x41, 0x48)),
        text_muted: rgb((0x67, 0x6F, 0x78)),
        accent: rgb((0x4A, 0x6B, 0x7E)),
        accent_hover: rgb((0x3D, 0x5C, 0x6E)),
        accent_pressed: rgb((0x33, 0x4E, 0x5E)),
        on_accent: rgb((0xFF, 0xFF, 0xFF)),
        accent_soft: rgb((0xE2, 0xEA, 0xEF)),
        success: rgb((0x3F, 0x7A, 0x55)),
        warning: rgb((0x8A, 0x65, 0x2A)),
        danger: rgb((0xA8, 0x45, 0x3F)),
        danger_soft: rgb((0xF8, 0xE7, 0xE6)),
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
