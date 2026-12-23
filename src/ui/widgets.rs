//! Widżety rysowane ręcznie: przyciski, przełączniki, segmenty, ikony.
//!
//! Każdy widżet robi trzy rzeczy naraz: rysuje się, rejestruje obszar klikalny
//! (`hotspot`) i zwraca postęp podświetlenia (0..1), żeby mikroanimacja była
//! płynna. Stan `disabled` jest widoczny (przygaszony tekst, brak kursora łapki).

#![allow(dead_code)]

use super::app::{Action, App, Icon};
use super::draw::{Fonts, Painter};
use super::theme::{self, Palette};
use super::win32::{self, Colorref, Point, Rect};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ButtonKind {
    Primary,
    Ghost,
    Danger,
    Link,
}

fn ease(value: f32) -> f32 {
    let v = value.clamp(0.0, 1.0);
    v * v * (3.0 - 2.0 * v)
}

impl App {
    pub fn px(&self, value: i32) -> i32 {
        (value as f32 * self.scale).round() as i32
    }

    /// Rejestruje obszar klikalny i zwraca postęp podświetlenia.
    ///
    /// Obszar rejestrujemy także dla wyłączonych elementów (z `enabled: false`),
    /// żeby trafienia w nie nie „przeciekały” do paska tytułu i żeby test po
    /// buildzie widział komplet elementów strony. Wyłączone nie animują się.
    pub fn hit(&mut self, rect: Rect, action: Action, enabled: bool) -> f32 {
        if rect.width() <= 0 || rect.height() <= 0 {
            return 0.0;
        }
        self.hotspots.push(super::app::Hotspot {
            rect,
            action: action.clone(),
            enabled,
        });
        if enabled {
            self.hover_value(&action)
        } else {
            0.0
        }
    }

    pub fn hover_value(&mut self, action: &Action) -> f32 {
        if let Some((_, value)) = self.hover.iter().find(|(key, _)| key == action) {
            return *value;
        }
        self.hover.push((action.clone(), 0.0));
        0.0
    }

    pub fn action_at(&self, point: Point) -> Option<Action> {
        self.hotspots
            .iter()
            .rev()
            .find(|spot| spot.enabled && spot.rect.contains(point.x, point.y))
            .map(|spot| spot.action.clone())
    }

    pub fn action_under_mouse(&self) -> Option<Action> {
        self.action_at(self.mouse)
    }

    fn pressed_bonus(&self, action: &Action) -> f32 {
        if self.pressed.as_ref() == Some(action) {
            1.0
        } else {
            0.0
        }
    }

    // ------------------------------------------------------------- przyciski

    /// Standardowy przycisk z tekstem (i opcjonalną ikoną).
    pub fn button(
        &mut self,
        p: &mut Painter,
        rect: Rect,
        label: &str,
        action: Action,
        kind: ButtonKind,
        enabled: bool,
        icon: Option<Icon>,
    ) {
        let palette: Palette = self.palette;
        let hover = self.hit(rect, action.clone(), enabled);
        let pressed = self.pressed_bonus(&action);
        let t = ease(hover.max(pressed * 0.7));
        let radius = self.px(8);
        let font = self.fonts.body_strong;

        match kind {
            ButtonKind::Primary => {
                let base = if enabled { palette.accent } else { palette.surface_alt };
                let fill = theme::mix(base, palette.accent_hover, t);
                p.card(rect, radius, fill, theme::mix(fill, palette.border_strong, 0.5));
            }
            ButtonKind::Ghost => {
                let fill = theme::mix(palette.window, palette.hover, t);
                let border = if enabled {
                    theme::mix(palette.border, palette.border_strong, t)
                } else {
                    palette.border
                };
                p.card(rect, radius, fill, border);
            }
            ButtonKind::Danger => {
                let base = if enabled { palette.danger_soft } else { palette.surface_alt };
                let fill = theme::mix(base, palette.danger, t * 0.35);
                p.card(rect, radius, fill, theme::mix(palette.border, palette.danger, t * 0.6));
            }
            ButtonKind::Link => {
                let color = if !enabled {
                    palette.text_muted
                } else {
                    theme::mix(palette.text_soft, palette.accent, 0.55 + t * 0.45)
                };
                let width = p.text_width(font, label);
                let text_rect = Rect::new(
                    rect.left,
                    rect.top,
                    (rect.left + width + self.px(2)).min(rect.right),
                    rect.bottom,
                );
                p.label(font, label, text_rect, color);
                return;
            }
        }

        let text_color = match kind {
            ButtonKind::Primary => {
                if enabled {
                    palette.on_accent
                } else {
                    palette.text_muted
                }
            }
            ButtonKind::Ghost => {
                if enabled {
                    palette.text
                } else {
                    palette.text_muted
                }
            }
            ButtonKind::Danger => {
                if enabled {
                    palette.danger
                } else {
                    palette.text_muted
                }
            }
            ButtonKind::Link => palette.accent,
        };

        match icon {
            Some(icon) => {
                let icon_size = self.px(14);
                let gap = self.px(8);
                let advance = p.text_width(font, label) + icon_size + gap;
                let start = rect.left + (rect.width() - advance) / 2;
                let icon_rect = Rect::new(
                    start,
                    rect.top + (rect.height() - icon_size) / 2,
                    start + icon_size,
                    rect.top + (rect.height() + icon_size) / 2,
                );
                self.icon(p, icon_rect, icon, text_color);
                let text_rect = Rect::new(
                    icon_rect.right + gap,
                    rect.top,
                    rect.right,
                    rect.bottom,
                );
                p.label(font, label, text_rect, text_color);
            }
            None => p.label_center(font, label, rect, text_color),
        }
    }

    /// Przycisk paska tytułu (minimalizuj / maksymalizuj / zamknij).
    pub fn caption_button(&mut self, p: &mut Painter, rect: Rect, icon: Icon, action: Action) {
        let palette = self.palette;
        let hover = self.hit(rect, action.clone(), true);
        let pressed = self.pressed_bonus(&action);
        let t = ease(hover.max(pressed * 0.9));
        let is_close = icon == Icon::Close;
        if t > 0.01 {
            let fill = if is_close {
                theme::mix(palette.titlebar, win32::rgb(0xC4, 0x2B, 0x1C), t)
            } else {
                theme::mix(palette.titlebar, palette.hover, t)
            };
            p.fill(rect, fill);
        }
        let color = if is_close && t > 0.5 {
            win32::rgb(0xFF, 0xFF, 0xFF)
        } else {
            palette.text_soft
        };
        let size = self.px(12);
        let icon_rect = Rect::new(
            rect.left + (rect.width() - size) / 2,
            rect.top + (rect.height() - size) / 2,
            rect.left + (rect.width() + size) / 2,
            rect.top + (rect.height() + size) / 2,
        );
        self.icon(p, icon_rect, icon, color);
    }

    /// Element nawigacji bocznej: ikona + etykieta, aktywny ma akcent.
    pub fn nav_item(&mut self, p: &mut Painter, rect: Rect, page: super::app::Page, active: bool) {
        let palette = self.palette;
        let hover = self.hit(rect, Action::Nav(page), true);
        let t = ease(hover);
        if active {
            p.card(rect, self.px(8), palette.surface_alt, palette.border);
            let bar = Rect::new(
                rect.left,
                rect.top + self.px(9),
                rect.left + self.px(3),
                rect.bottom - self.px(9),
            );
            p.round_fill(bar, self.px(2), palette.accent);
        } else if t > 0.01 {
            p.card(
                rect,
                self.px(8),
                theme::mix(palette.sidebar, palette.hover, t),
                theme::mix(palette.sidebar, palette.border, t),
            );
        }
        let color = if active {
            palette.text
        } else {
            theme::mix(palette.text_muted, palette.text, t)
        };
        // Ikona w zaokrąglonem kafelku, jak w oryginalnym kliencie Medal.
        let tile = self.px(28);
        let icon_rect = Rect::new(
            rect.left + self.px(10),
            rect.top + (rect.height() - tile) / 2,
            rect.left + self.px(10) + tile,
            rect.top + (rect.height() + tile) / 2,
        );
        self.icon_tile(p, icon_rect, page.icon(), active);
        let text_rect = Rect::new(
            icon_rect.right + self.px(10),
            rect.top,
            rect.right - self.px(8),
            rect.bottom,
        );
        p.label(self.fonts.body, page.title(), text_rect, color);
    }

    /// Przełącznik (switch) bez tekstu — etykieta obok.
    pub fn toggle(&mut self, p: &mut Painter, rect: Rect, on: bool, action: Action) {
        let palette = self.palette;
        let hover = self.hit(rect, action.clone(), true);
        let press = self.pressed_bonus(&action);
        let t = ease(hover);
        let track_h = self.px(22);
        let track_w = self.px(38);
        let track = Rect::new(
            rect.left + (rect.width() - track_w) / 2,
            rect.top + (rect.height() - track_h) / 2,
            rect.left + (rect.width() + track_w) / 2,
            rect.top + (rect.height() + track_h) / 2,
        );
        let base = if on { palette.accent } else { palette.surface_alt };
        let hovered = if on { palette.accent_hover } else { palette.hover };
        let fill = theme::mix(base, hovered, t);
        let border = if on {
            theme::mix(palette.accent, palette.accent_hover, t)
        } else {
            theme::mix(palette.border, palette.border_strong, t.max(press))
        };
        p.card(track, track_h / 2, fill, border);

        let knob_r = self.px(7);
        let offset = if on { track.right - knob_r - self.px(5) } else { track.left + knob_r + self.px(5) };
        let center = Point {
            x: offset,
            y: (track.top + track.bottom) / 2,
        };
        let knob_color = if on { palette.on_accent } else { palette.text_soft };
        p.dot(center, knob_r, knob_color);
    }

    /// Przełącznik motywu: trzy segmenty (Systemowy / Ciemny / Jasny).
    pub fn segmented(
        &mut self,
        p: &mut Painter,
        rect: Rect,
        options: &[(super::theme::Mode, &str)],
        active: super::theme::Mode,
    ) {
        let palette = self.palette;
        p.card(rect, self.px(8), palette.surface_alt, palette.border);
        if options.is_empty() {
            return;
        }
        let cell_w = rect.width() / options.len() as i32;
        for (index, (mode, label)) in options.iter().enumerate() {
            let left = rect.left + cell_w * index as i32 + self.px(3);
            let right = if index + 1 == options.len() {
                rect.right - self.px(3)
            } else {
                rect.left + cell_w * (index as i32 + 1) - self.px(3)
            };
            let cell = Rect::new(left, rect.top + self.px(3), right, rect.bottom - self.px(3));
            let selected = *mode == active;
            let hover = self.hit(cell, Action::Theme(*mode), true);
            let t = ease(hover);
            if selected {
                p.card(cell, self.px(6), palette.surface, palette.border_strong);
            } else if t > 0.01 {
                p.round_fill(cell, self.px(6), theme::mix(palette.surface_alt, palette.hover, t));
            }
            let color = if selected {
                palette.text
            } else {
                theme::mix(palette.text_muted, palette.text, t)
            };
            p.label_center(self.fonts.body, label, cell, color);
        }
    }

    pub fn progress(&mut self, p: &mut Painter, rect: Rect, ratio: f32) {
        let palette = self.palette;
        p.round_fill(rect, rect.height() / 2, palette.surface_alt);
        let clamped = ratio.clamp(0.0, 1.0);
        if clamped > 0.0 {
            let filled = Rect::new(
                rect.left,
                rect.top,
                rect.left + ((rect.width() as f32) * clamped) as i32,
                rect.bottom,
            );
            if filled.width() > 1 {
                p.round_fill(filled, rect.height() / 2, palette.accent);
            }
        }
    }

    /// Karta z tłem i cienką ramką (spójny promień i padding).
    pub fn card(&mut self, p: &mut Painter, rect: Rect) {
        let palette = self.palette;
        p.card(rect, self.px(10), palette.surface, palette.border);
    }

    /// Mała plakietka tekstowa (np. „H.264 · 60 fps”).
    pub fn chip(&mut self, p: &mut Painter, rect: Rect, text: &str, fg: Colorref, bg: Colorref) {
        p.round_fill(rect, rect.height() / 2, bg);
        let inner = Rect::new(rect.left + self.px(9), rect.top, rect.right - self.px(9), rect.bottom);
        p.label(self.fonts.small, text, inner, fg);
    }

    /// Plakietka stanu w górnym pasku (styl Medal: kropka + krótki status).
    /// Z `action` staje się klikalna i reaguje na najechanie.
    pub fn status_pill(
        &mut self,
        p: &mut Painter,
        rect: Rect,
        text: &str,
        active: bool,
        action: Option<Action>,
    ) {
        let palette = self.palette;
        let hover = action
            .map(|action| ease(self.hit(rect, action, true)))
            .unwrap_or(0.0);
        let (fg, bg, dot) = if active {
            (palette.text, palette.accent_soft, palette.success)
        } else {
            (palette.text_muted, palette.surface_alt, palette.text_muted)
        };
        let bg = theme::mix(bg, palette.hover, hover);
        p.round_fill(rect, rect.height() / 2, bg);
        let dot_x = rect.left + self.px(11);
        p.dot(
            Point {
                x: dot_x,
                y: rect.top + rect.height() / 2,
            },
            self.px(3),
            dot,
        );
        let inner = Rect::new(dot_x + self.px(9), rect.top, rect.right - self.px(10), rect.bottom);
        p.label(self.fonts.small, text, inner, fg);
    }

    /// Klikalny przełącznik w kształcie kafelka (włączony = akcent).
    pub fn toggle_chip(
        &mut self,
        p: &mut Painter,
        rect: Rect,
        text: &str,
        action: Action,
        active: bool,
    ) {
        let palette = self.palette;
        let hover = ease(self.hit(rect, action, true));
        let (fg, bg) = if active {
            (palette.window, theme::mix(palette.accent, palette.accent_hover, hover))
        } else {
            (
                palette.text_soft,
                theme::mix(palette.surface_alt, palette.hover, hover),
            )
        };
        self.chip(p, rect, text, fg, bg);
    }

    pub fn text_block(
        &mut self,
        p: &mut Painter,
        rect: Rect,
        text: &str,
        font: win32::Hfont,
        color: Colorref,
    ) {
        let units_rect = rect;
        p.text(
            font,
            text,
            units_rect,
            color,
            win32::DT_LEFT | win32::DT_TOP | win32::DT_WORDBREAK,
        );
    }

    pub fn row_text(
        &mut self,
        p: &mut Painter,
        rect: Rect,
        title: &str,
        subtitle: Option<&str>,
        palette: Palette,
    ) {
        let line = self.px(20);
        let title_rect = Rect::new(rect.left, rect.top, rect.right, (rect.top + line).min(rect.bottom));
        p.label(self.fonts.body_strong, title, title_rect, palette.text);
        if let Some(subtitle) = subtitle {
            let sub_rect = Rect::new(
                rect.left,
                (rect.top + line).min(rect.bottom),
                rect.right,
                rect.bottom,
            );
            p.text(
                self.fonts.small,
                subtitle,
                sub_rect,
                palette.text_muted,
                win32::DT_LEFT | win32::DT_TOP | win32::DT_END_ELLIPSIS | win32::DT_SINGLELINE,
            );
        }
    }

    // ------------------------------------------------------------------ ikony

    /// Rysuje ikonę wektorową w kwadracie `rect` (bez plików i fontów ikon).
    pub fn icon(&mut self, p: &mut Painter, rect: Rect, icon: Icon, color: Colorref) {
        let x = rect.left;
        let y = rect.top;
        let w = rect.width();
        let h = rect.height();
        let cx = x + w / 2;
        let cy = y + h / 2;
        let u = self.px(1).max(1);
        let thin = u;
        match icon {
            Icon::Minimize => p.line_ex(x + w / 5, cy, x + w - w / 5, cy, color, thin),
            Icon::Maximize => {
                let inset = w / 5;
                let r = Rect::new(x + inset, y + inset, x + w - inset, y + h - inset);
                p.stroke(r, color, thin);
            }
            Icon::Restore => {
                let a = Rect::new(x + w / 5, y + h / 4, x + w - w / 4, y + h - h / 5);
                let b = Rect::new(x + w / 4, y + h / 5, x + w - w / 5, y + h - h / 4);
                p.stroke(b, color, thin);
                p.fill(Rect::new(a.left, a.top, a.right - self.px(1), a.bottom - self.px(1)), self.palette.titlebar);
                p.stroke(a, color, thin);
            }
            Icon::Close => {
                let inset = w / 4;
                p.line_ex(x + inset, y + inset, x + w - inset, y + h - inset, color, thin);
                p.line_ex(x + w - inset, y + inset, x + inset, y + h - inset, color, thin);
            }
            Icon::Home => {
                let roof_y = y + (h as f32 * 0.44) as i32;
                p.line_ex(x + w / 6, roof_y, cx, y + h / 6, color, thin);
                p.line_ex(cx, y + h / 6, x + w - w / 6, roof_y, color, thin);
                p.line_ex(x + w / 4, roof_y - u, x + w / 4, y + h - h / 6, color, thin);
                p.line_ex(x + w / 4, y + h - h / 6, x + w - w / 4, y + h - h / 6, color, thin);
                p.line_ex(x + w - w / 4, y + h - h / 6, x + w - w / 4, roof_y - u, color, thin);
            }
            Icon::Album => {
                // Dwie zachodzące na siebie kartki — symbol albumu/kolekcji.
                let card_w = (w * 3 / 5).max(5);
                let card_h = (h * 3 / 5).max(5);
                p.stroke(
                    Rect::new(x + w - card_w, y, x + w, y + card_h),
                    color,
                    thin,
                );
                p.stroke(
                    Rect::new(x, y + h - card_h, x + card_w, y + h),
                    color,
                    thin,
                );
            }
            Icon::Chevron => {
                // Mała strzałka w dół (rozwijane menu filtrów).
                let mid = x + w / 2;
                let top = y + h * 2 / 5;
                let bottom = y + h * 3 / 5;
                p.line_ex(mid - w / 6, top, mid, bottom, color, thin);
                p.line_ex(mid, bottom, mid + w / 6, top, color, thin);
            }
            Icon::Clips => {
                let r = Rect::new(x + w / 8, y + h / 5, x + w - w / 8, y + h - h / 5);
                p.stroke(r, color, thin);
                self.icon(p, r, Icon::Play, color);
            }
            Icon::Gamepad => {
                // Pad: korpus + dwa przyciski po prawej.
                let body = Rect::new(x + w / 8, y + h / 4, x + w - w / 8, y + h - h / 4);
                p.round_fill(body, h / 5, color);
                let cut = theme::mix(color, self.palette.window, 0.62);
                p.dot(Point { x: x + w * 5 / 12, y: y + h / 2 }, thin.max(1) + 1, cut);
                p.dot(Point { x: x + w * 3 / 4, y: y + h * 2 / 5 }, thin.max(1) + 1, cut);
                p.dot(Point { x: x + w * 3 / 4, y: y + h * 3 / 5 }, thin.max(1) + 1, cut);
            }
            Icon::Settings => {
                for (index, offset) in [0.32f32, 0.5, 0.68].iter().enumerate() {
                    let line_y = y + (h as f32 * offset) as i32;
                    p.line_ex(x + w / 6, line_y, x + w - w / 6, line_y, color, thin);
                    let knob_x = if index % 2 == 0 { x + w / 3 } else { x + w - w / 3 };
                    p.dot(Point { x: knob_x, y: line_y }, self.px(2).max(2), color);
                }
            }
            Icon::Updates | Icon::Download => {
                p.line_ex(cx, y + h / 6, cx, y + (h as f32 * 0.66) as i32, color, thin);
                let tip_y = y + (h as f32 * 0.66) as i32;
                p.line_ex(cx, tip_y, cx - w / 5, tip_y - h / 6, color, thin);
                p.line_ex(cx, tip_y, cx + w / 5, tip_y - h / 6, color, thin);
                p.line_ex(x + w / 5, y + h - h / 6, x + w - w / 5, y + h - h / 6, color, thin);
            }
            Icon::Logs | Icon::File => {
                let r = Rect::new(x + w / 5, y + h / 8, x + w - w / 5, y + h - h / 8);
                p.stroke(r, color, thin);
                let mut index = 0;
                while index < 3 {
                    let line_y = y + h / 3 + index * (h / 6);
                    p.line_ex(r.left + self.px(3), line_y, r.right - self.px(3), line_y, color, thin);
                    index += 1;
                }
            }
            Icon::Play => {
                let pts = [
                    Point {
                        x: x + w / 3,
                        y: y + h / 4,
                    },
                    Point {
                        x: x + w - w / 4,
                        y: cy,
                    },
                    Point {
                        x: x + w / 3,
                        y: y + h - h / 4,
                    },
                ];
                p.polygon(&pts, color);
            }
            Icon::Stop => {
                let r = Rect::new(x + w / 4, y + h / 4, x + w - w / 4, y + h - h / 4);
                p.fill(r, color);
            }
            Icon::Save => {
                let r = Rect::new(x + w / 6, y + h / 6, x + w - w / 6, y + h - h / 6);
                p.stroke(r, color, thin);
                p.dot(Point { x: cx, y: cy }, self.px(3).max(2), color);
            }
            Icon::Refresh => {
                p.line_ex(x + w / 6, cy, x + w - w / 6, cy, color, thin);
                p.line_ex(x + w / 6, cy, x + w / 4, cy - h / 5, color, thin);
                p.line_ex(x + w / 6, cy, x + w / 4, cy + h / 5, color, thin);
                p.line_ex(x + w - w / 6, cy, x + w - w / 4, cy - h / 5, color, thin);
                p.line_ex(x + w - w / 6, cy, x + w - w / 4, cy + h / 5, color, thin);
            }
            Icon::Folder => {
                let tab = Rect::new(x + w / 8, y + h / 4, x + w / 2, y + h / 3);
                p.fill(tab, color);
                let body = Rect::new(x + w / 8, y + h / 3, x + w - w / 8, y + h - h / 4);
                p.stroke(body, color, thin);
            }
            Icon::Check => {
                p.line_ex(x + w / 4, cy, cx - self.px(1), y + h - h / 3, color, thin + 1);
                p.line_ex(cx - self.px(1), y + h - h / 3, x + w - w / 5, y + h / 3, color, thin + 1);
            }
            Icon::External => {
                let r = Rect::new(x + w / 6, y + h / 4, x + w - w / 4, y + h - h / 6);
                p.stroke(r, color, thin);
                p.line_ex(cx, y + h / 4, x + w - w / 6, y + h / 6, color, thin);
                p.line_ex(x + w / 2, y + h / 3, x + w - w / 6, y + h / 6, color, thin);
                p.line_ex(x + w - w / 6, y + h / 6, x + w - w / 6, y + h / 2, color, thin);
            }
            Icon::Copy => {
                let back = Rect::new(x + w / 6, y + h / 6, x + w - w / 3, y + h - h / 3);
                let front = Rect::new(x + w / 3, y + h / 3, x + w - w / 6, y + h - h / 6);
                p.stroke(back, color, thin);
                p.card(front, 0, self.palette.surface, color);
            }
            Icon::Trash => {
                p.line_ex(x + w / 5, y + h / 4, x + w - w / 5, y + h / 4, color, thin);
                p.line_ex(cx, y + h / 6, cx, y + h / 4, color, thin);
                let body = Rect::new(x + w / 4, y + h / 4, x + w - w / 4, y + h - h / 6);
                p.stroke(body, color, thin);
            }
        }
    }

    /// Ikona w zaokrąglonem kafelku, jak w oryginalnym kliencie Medal:
    /// kafelek (tlo + ramka) i ikona w akcencie limonkowym wewnatrz.
    /// `active` = kafelek wypełniony akcentem, ikona ciemna.
    pub fn icon_tile(&mut self, p: &mut Painter, rect: Rect, icon: Icon, active: bool) {
        let palette = self.palette;
        let radius = (rect.height() * 3 / 10).max(self.px(4));
        if active {
            // Jak w kliencie Medal: ciemny kafelek w jasnej, 2-pikselowej ramce akcentu.
            let inset = self.px(2);
            let inner = Rect::new(
                rect.left + inset,
                rect.top + inset,
                rect.right - inset,
                rect.bottom - inset,
            );
            p.card(rect, radius, palette.accent, palette.accent);
            p.card(inner, (radius - inset).max(1), palette.accent_soft, palette.accent_soft);
            let glyph = self.px(16).min(rect.width() - self.px(6)).min(rect.height() - self.px(6));
            let glyph_rect = self.center_inset(rect, glyph);
            self.icon(p, glyph_rect, icon, palette.accent);
        } else {
            p.card(rect, radius, palette.icon_tile, palette.icon_tile_border);
            let glyph = self.px(16).min(rect.width() - self.px(6)).min(rect.height() - self.px(6));
            let inner = self.center_inset(rect, glyph);
            self.icon(p, inner, icon, palette.accent);
        }
    }

    /// Wysrodkuje podany rozmiar w rect (ma wymiar <= rect).
    fn center_inset(&self, rect: Rect, size: i32) -> Rect {
        let x = rect.left + (rect.width() - size) / 2;
        let y = rect.top + (rect.height() - size) / 2;
        Rect::new(x, y, x + size, y + size)
    }

    /// Linia oddzielająca sekcje (cieńsza niż ramka karty).
    /// Pole tekstowe: wartość, placeholder i migający kursor. Klik aktywuje
    /// edycję (`Action::Edit(field)`), reszta dzieje się w `on_char`/`on_key`.
    pub fn text_field(
        &mut self,
        p: &mut Painter,
        rect: Rect,
        field: super::app::Field,
        value: &str,
        placeholder: &str,
        action: Action,
    ) {
        let palette = self.palette;
        let active = self
            .editing
            .as_ref()
            .map(|editing| editing.field == field)
            .unwrap_or(false);
        let hover = self.hit(rect, action, true);
        let border = if active {
            palette.accent
        } else if hover > 0.4 {
            palette.border_strong
        } else {
            palette.border
        };
        p.card(rect, self.px(8), palette.surface_alt, border);
        let inner = Rect::new(
            rect.left + self.px(10),
            rect.top,
            rect.right - self.px(10),
            rect.bottom,
        );
        if value.is_empty() && !active {
            p.label(self.fonts.body, placeholder, inner, palette.text_muted);
            return;
        }
        p.label(self.fonts.body, value, inner, palette.text);
        if active {
            // Kursor: pionowa kreska po tekście przed pozycją kursora.
            let caret = self
                .editing
                .as_ref()
                .map(|editing| editing.caret)
                .unwrap_or(0);
            let prefix: String = value.chars().take(caret).collect();
            let x = inner.left + p.text_width(self.fonts.body, &prefix);
            let top = rect.top + self.px(8);
            p.vline(x, top, rect.bottom - self.px(8), palette.accent);
        }
    }

    pub fn divider(&mut self, p: &mut Painter, x1: i32, x2: i32, y: i32) {
        let palette = self.palette;
        p.hline(y, x1, x2, palette.border);
    }
}

/// Wysokość wiersza ustawień liczona z DPI (spójna siatka 4 px).
pub fn row_height(scale: f32) -> i32 {
    (56.0 * scale).round() as i32
}

/// Odstęp na siatce 4 px.
pub fn gap(scale: f32, units: i32) -> i32 {
    (4.0 * units as f32 * scale).round() as i32
}

/// Pomocnik: dostęp do czcionek bez importu w każdej funkcji strony.
pub fn body_font(fonts: &Fonts) -> win32::Hfont {
    fonts.body
}
