//! Cienka warstwa rysowania (GDI): prostokąty, zaokrąglone karty, linie, tekst.
//!
//! `Painter` trzyma HDC jednej klatki i cache pędzli/piór, więc malowanie nie
//! alokuje obiektów GDI w pętli. Wszystkie rozmiary podajemy w pikselach przy
//! 96 DPI i skalujemy przez `px()`.

#![allow(dead_code)]

use super::theme::Palette;
use super::win32::{self, Colorref, Hbrush, Hdc, Hfont, Hgdiobj, Hpen, Point, Rect};

pub struct Painter {
    pub hdc: Hdc,
    pub scale: f32,
    brushes: Vec<(Colorref, Hbrush)>,
    pens: Vec<(Colorref, i32, Hpen)>,
    null_brush: Hgdiobj,
    null_pen: Hgdiobj,
    pub palette: Palette,
}

impl Painter {
    pub fn new(hdc: Hdc, scale: f32, palette: Palette) -> Painter {
        unsafe {
            let null_brush = win32::GetStockObject(win32::NULL_BRUSH);
            let null_pen = win32::GetStockObject(win32::NULL_PEN);
            Painter {
                hdc,
                scale: if scale > 0.0 { scale } else { 1.0 },
                brushes: Vec::new(),
                pens: Vec::new(),
                null_brush,
                null_pen,
                palette,
            }
        }
    }

    /// Skaluje metrykę 96 DPI do bieżącego DPI.
    pub fn px(&self, value: i32) -> i32 {
        (value as f32 * self.scale).round() as i32
    }

    fn brush(&mut self, color: Colorref) -> Hbrush {
        if let Some((_, handle)) = self.brushes.iter().find(|(c, _)| *c == color) {
            return *handle;
        }
        let handle = unsafe { win32::CreateSolidBrush(color) };
        self.brushes.push((color, handle));
        handle
    }

    fn pen(&mut self, color: Colorref, width: i32) -> Hpen {
        if let Some((_, _, handle)) = self
            .pens
            .iter()
            .find(|(c, w, _)| *c == color && *w == width)
        {
            return *handle;
        }
        let handle = unsafe { win32::CreatePen(win32::PS_SOLID, width.max(1), color) };
        self.pens.push((color, width, handle));
        handle
    }

    pub fn fill(&mut self, rect: Rect, color: Colorref) {
        let brush = self.brush(color);
        unsafe {
            let old_brush = win32::SelectObject(self.hdc, brush as Hgdiobj);
            let old_pen = win32::SelectObject(self.hdc, self.null_pen);
            win32::Rectangle(self.hdc, rect.left, rect.top, rect.right, rect.bottom);
            win32::SelectObject(self.hdc, old_pen);
            win32::SelectObject(self.hdc, old_brush);
        }
    }

    pub fn stroke(&mut self, rect: Rect, color: Colorref, width: i32) {
        let pen = self.pen(color, width);
        unsafe {
            let old_brush = win32::SelectObject(self.hdc, self.null_brush);
            let old_pen = win32::SelectObject(self.hdc, pen as Hgdiobj);
            win32::Rectangle(self.hdc, rect.left, rect.top, rect.right, rect.bottom);
            win32::SelectObject(self.hdc, old_pen);
            win32::SelectObject(self.hdc, old_brush);
        }
    }

    pub fn round_fill(&mut self, rect: Rect, radius: i32, color: Colorref) {
        let brush = self.brush(color);
        let radius = radius.max(0) * 2;
        unsafe {
            let old_brush = win32::SelectObject(self.hdc, brush as Hgdiobj);
            let old_pen = win32::SelectObject(self.hdc, self.null_pen);
            win32::RoundRect(
                self.hdc,
                rect.left,
                rect.top,
                rect.right,
                rect.bottom,
                radius,
                radius,
            );
            win32::SelectObject(self.hdc, old_pen);
            win32::SelectObject(self.hdc, old_brush);
        }
    }

    /// Karta: wypełnienie + cienka ramka, opcjonalnie zaokrąglona.
    pub fn card(&mut self, rect: Rect, radius: i32, fill: Colorref, border: Colorref) {
        let brush = self.brush(fill);
        let pen = self.pen(border, 1);
        let radius = if radius > 0 { radius * 2 } else { 0 };
        unsafe {
            let old_brush = win32::SelectObject(self.hdc, brush as Hgdiobj);
            let old_pen = win32::SelectObject(self.hdc, pen as Hgdiobj);
            if radius > 0 {
                win32::RoundRect(
                    self.hdc,
                    rect.left,
                    rect.top,
                    rect.right,
                    rect.bottom,
                    radius,
                    radius,
                );
            } else {
                win32::Rectangle(self.hdc, rect.left, rect.top, rect.right, rect.bottom);
            }
            win32::SelectObject(self.hdc, old_pen);
            win32::SelectObject(self.hdc, old_brush);
        }
    }

    pub fn line(&mut self, x1: i32, y1: i32, x2: i32, y2: i32, color: Colorref) {
        self.line_ex(x1, y1, x2, y2, color, 1);
    }

    pub fn line_ex(&mut self, x1: i32, y1: i32, x2: i32, y2: i32, color: Colorref, width: i32) {
        let pen = self.pen(color, width.max(1));
        unsafe {
            let old_pen = win32::SelectObject(self.hdc, pen as Hgdiobj);
            win32::MoveToEx(self.hdc, x1, y1, std::ptr::null_mut());
            win32::LineTo(self.hdc, x2, y2);
            win32::SelectObject(self.hdc, old_pen);
        }
    }

    pub fn vline(&mut self, x: i32, top: i32, bottom: i32, color: Colorref) {
        self.line(x, top, x, bottom, color);
    }

    pub fn hline(&mut self, y: i32, left: i32, right: i32, color: Colorref) {
        self.line(left, y, right, y, color);
    }

    pub fn dot(&mut self, center: Point, radius: i32, color: Colorref) {
        let brush = self.brush(color);
        unsafe {
            let old_brush = win32::SelectObject(self.hdc, brush as Hgdiobj);
            let old_pen = win32::SelectObject(self.hdc, self.null_pen);
            win32::Ellipse(
                self.hdc,
                center.x - radius,
                center.y - radius,
                center.x + radius,
                center.y + radius,
            );
            win32::SelectObject(self.hdc, old_pen);
            win32::SelectObject(self.hdc, old_brush);
        }
    }

    pub fn polygon(&mut self, points: &[Point], color: Colorref) {
        if points.len() < 3 {
            return;
        }
        let brush = self.brush(color);
        unsafe {
            let old_brush = win32::SelectObject(self.hdc, brush as Hgdiobj);
            let old_pen = win32::SelectObject(self.hdc, self.null_pen);
            win32::Polygon(self.hdc, points.as_ptr(), points.len() as i32);
            win32::SelectObject(self.hdc, old_pen);
            win32::SelectObject(self.hdc, old_brush);
        }
    }

    /// Trójkąt „play” w kwadracie `rect` (logo / akcja nagrywania).
    pub fn play_triangle(&mut self, rect: Rect, color: Colorref) {
        let w = rect.width();
        let h = rect.height();
        let left = rect.left + (w as f32 * 0.34) as i32;
        let right = rect.left + (w as f32 * 0.74) as i32;
        let top = rect.top + (h as f32 * 0.24) as i32;
        let bottom = rect.top + (h as f32 * 0.76) as i32;
        let mid = (top + bottom) / 2;
        let points = [
            Point { x: left, y: top },
            Point { x: right, y: mid },
            Point { x: left, y: bottom },
        ];
        self.polygon(&points, color);
    }

    pub fn text(&mut self, font: Hfont, text: &str, rect: Rect, color: Colorref, format: u32) {
        let units: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let old = win32::SelectObject(self.hdc, font as Hgdiobj);
            win32::SetBkMode(self.hdc, win32::TRANSPARENT);
            win32::SetTextColor(self.hdc, color);
            let mut area = rect;
            win32::DrawTextW(
                self.hdc,
                units.as_ptr(),
                units.len() as i32,
                &mut area,
                format | win32::DT_NOPREFIX,
            );
            win32::SelectObject(self.hdc, old);
        }
    }

    /// Tekst jednolinijkowy wyrównany do lewej i wyśrodkowany w pionie.
    pub fn label(&mut self, font: Hfont, text: &str, rect: Rect, color: Colorref) {
        self.text(
            font,
            text,
            rect,
            color,
            win32::DT_LEFT | win32::DT_VCENTER | win32::DT_SINGLELINE,
        );
    }

    pub fn label_center(&mut self, font: Hfont, text: &str, rect: Rect, color: Colorref) {
        self.text(
            font,
            text,
            rect,
            color,
            win32::DT_CENTER | win32::DT_VCENTER | win32::DT_SINGLELINE,
        );
    }

    pub fn label_right(&mut self, font: Hfont, text: &str, rect: Rect, color: Colorref) {
        self.text(
            font,
            text,
            rect,
            color,
            win32::DT_RIGHT | win32::DT_VCENTER | win32::DT_SINGLELINE,
        );
    }

    pub fn text_width(&mut self, font: Hfont, text: &str) -> i32 {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut size = Point::default();
        unsafe {
            let old = win32::SelectObject(self.hdc, font as Hgdiobj);
            win32::GetTextExtentPoint32W(self.hdc, units.as_ptr(), units.len() as i32, &mut size);
            win32::SelectObject(self.hdc, old);
        }
        size.x
    }

    pub fn destroy(&mut self) {
        unsafe {
            for (_, handle) in self.brushes.drain(..) {
                win32::DeleteObject(handle as Hgdiobj);
            }
            for (_, _, handle) in self.pens.drain(..) {
                win32::DeleteObject(handle as Hgdiobj);
            }
        }
    }
}

/// Zestaw czcionek jednego DPI. Odtwarzany przy zmianie DPI okna.
pub struct Fonts {
    pub display: Hfont,
    pub title: Hfont,
    pub subtitle: Hfont,
    pub body: Hfont,
    pub body_strong: Hfont,
    pub small: Hfont,
    pub mono: Hfont,
}

fn font(size: i32, weight: i32, face: &str, scale: f32) -> Hfont {
    let height = -((size as f32 * scale).round() as i32).max(6);
    let face = win32::wide(face);
    unsafe {
        win32::CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            win32::DEFAULT_CHARSET,
            win32::OUT_DEFAULT_PRECIS,
            win32::CLIP_DEFAULT_PRECIS,
            win32::CLEARTYPE_QUALITY,
            win32::DEFAULT_PITCH,
            face.as_ptr(),
        )
    }
}

impl Fonts {
    pub fn create(scale: f32) -> Fonts {
        let ui = "Segoe UI";
        Fonts {
            display: font(26, win32::FW_SEMIBOLD, ui, scale),
            title: font(18, win32::FW_SEMIBOLD, ui, scale),
            subtitle: font(15, win32::FW_SEMIBOLD, ui, scale),
            body: font(14, win32::FW_NORMAL, ui, scale),
            body_strong: font(14, win32::FW_SEMIBOLD, ui, scale),
            small: font(12, win32::FW_NORMAL, ui, scale),
            mono: font(12, win32::FW_NORMAL, "Consolas", scale),
        }
    }

    pub fn destroy(&mut self) {
        unsafe {
            for handle in [
                self.display,
                self.title,
                self.subtitle,
                self.body,
                self.body_strong,
                self.small,
                self.mono,
            ] {
                if !handle.is_null() {
                    win32::DeleteObject(handle as Hgdiobj);
                }
            }
        }
    }
}

/// Wysokość linii tekstu danej czcionki (do układu pionowego).
pub fn line_height(scale: f32, size: i32) -> i32 {
    ((size as f32 * scale) * 1.45).round() as i32
}
