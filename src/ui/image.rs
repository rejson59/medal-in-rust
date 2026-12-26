//! Miniatury klipów: dekodowanie JPEG i skalowanie do karty biblioteki.
//!
//! Używamy wąskiego wycinka **GDI+** (`gdiplus.dll`), który jest częścią
//! Windows od XP — bez crate'ów, bez bibliotek zewnętrznych. Plik `.jpg`
//! obok klipu powstaje przy zapisie (`[share] thumbnail`), tutaj tylko go
//! dekodujemy do `HBITMAP` i rysujemy `StretchBlt` z filtrem HALFTONE.
//!
//! Miniatury są cache'owane po ścieżce i czasie modyfikacji, więc przewijanie
//! biblioteki nie dekoduje tego samego JPEG-a w każdej klatce.
//!
//! **Wydajność**: JPEG zrzutu ma zwykle pełną rozdzielczość (np. 1920×1080).
//! Skalowanie takiego obrazu filtrem HALFTONE przy każdej klatce kosztuje
//! dziesiątki milisekund na kartę, więc dekodowanie od razu tworzy gotową
//! miniaturę [`THUMB_W`]×[`THUMB_H`] (kadr „cover”), a rysowanie to zwykły
//! `BitBlt` z małego bitmapu — ułamek milisekundy na kartę.

use super::win32::{self, Hbitmap, Hdc, Hgdiobj, Rect};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Szerokość gotowej miniatury w pamięci (tyle wystarcza dla karty 16:9
/// nawet przy 150 % DPI; większe karty są rzadkie i skalują się z małego obrazu).
pub const THUMB_W: i32 = 512;
/// Wysokość gotowej miniatury (16:9).
pub const THUMB_H: i32 = 288;

/// Jedna gotowa miniatura.
#[derive(Clone, Copy)]
pub struct Image {
    pub bitmap: Hbitmap,
    pub width: i32,
    pub height: i32,
}

/// Cache miniatur: ścieżka → (czas modyfikacji, obraz).
#[derive(Default)]
pub struct Thumbnails {
    cache: HashMap<PathBuf, (u64, Option<Image>)>,
}

impl Thumbnails {
    pub fn new() -> Thumbnails {
        Thumbnails::default()
    }

    /// Miniatura dla klipu (albo `None`, gdy JPEG-a nie ma lub nie da się go otworzyć).
    pub fn get(&mut self, path: &Path) -> Option<Image> {
        let stamp = std::fs::metadata(path)
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|delta| delta.as_secs())
            .unwrap_or(0);
        if let Some((cached_stamp, image)) = self.cache.get(path) {
            if *cached_stamp == stamp {
                return *image;
            }
        }
        let image = decode(path);
        self.cache.insert(path.to_path_buf(), (stamp, image));
        image
    }

    /// Usuwa z cache wpisy, których plików już nie ma (po sprzątaniu klipów).
    pub fn prune(&mut self) {
        self.cache.retain(|path, _| path.exists());
    }

    pub fn destroy(&mut self) {
        for (_, (_, image)) in self.cache.iter() {
            if let Some(image) = image {
                unsafe {
                    win32::DeleteObject(image.bitmap as Hgdiobj);
                }
            }
        }
        self.cache.clear();
        shutdown();
    }
}

/// Rysuje klatkę odtwarzanego klipu (RGB24 480×270) w `rect`.
/// DIB z ujemnym `biHeight` jest odczytywany bezpośrednio z pamięci — bez GDI+.
pub fn draw_frame(hdc: Hdc, frame: &super::player::Frame, rect: Rect) {
    if frame.width <= 0 || frame.height <= 0 || rect.width() <= 0 || rect.height() <= 0 {
        return;
    }
    let row_bytes = (frame.width as usize) * 3;
    let expected = row_bytes * (frame.height as usize);
    if frame.rgb.len() < expected {
        return;
    }
    unsafe {
        let info = win32::BitmapInfo {
            bmi_header: win32::BitmapInfoHeader {
                bi_size: std::mem::size_of::<win32::BitmapInfoHeader>() as u32,
                bi_width: frame.width,
                bi_height: -frame.height,
                bi_planes: 1,
                bi_bit_count: 24,
                bi_compression: 0,
                bi_size_image: expected as u32,
                bi_x_pels_per_meter: 0,
                bi_y_pels_per_meter: 0,
                bi_clr_used: 0,
                bi_clr_important: 0,
            },
            bmi_colors: [0],
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let bitmap = win32::CreateDIBSection(
            hdc,
            &info,
            win32::DIB_RGB_COLORS,
            &mut bits,
            std::ptr::null_mut(),
            0,
        );
        if bitmap.is_null() || bits.is_null() {
            return;
        }
        std::ptr::copy_nonoverlapping(frame.rgb.as_ptr(), bits as *mut u8, expected);
        let memory = win32::CreateCompatibleDC(hdc);
        if !memory.is_null() {
            let old = win32::SelectObject(memory, bitmap as win32::Hgdiobj);
            win32::SetStretchBltMode(hdc, 4);
            win32::StretchBlt(
                hdc,
                rect.left,
                rect.top,
                rect.width(),
                rect.height(),
                memory,
                0,
                0,
                frame.width,
                frame.height,
                0x00CC_0020,
            );
            win32::SelectObject(memory, old);
            win32::DeleteDC(memory);
        }
        win32::DeleteObject(bitmap as win32::Hgdiobj);
    }
}

/// Rysuje miniaturę wypełniając `rect` z zachowaniem proporcji (kadrowanie „cover”).
///
/// Miniatura w cache ma już proporcje 16:9 i rozmiar [`THUMB_W`]×[`THUMB_H`],
/// więc w typowym przypadku to jeden `BitBlt` bez skalowania.
pub fn draw_cover(hdc: Hdc, image: Image, rect: Rect) {
    if image.width <= 0 || image.height <= 0 || rect.width() <= 0 || rect.height() <= 0 {
        return;
    }
    unsafe {
        let memory = win32::CreateCompatibleDC(hdc);
        if memory.is_null() {
            return;
        }
        let old = win32::SelectObject(memory, image.bitmap as Hgdiobj);
        if image.width == rect.width() && image.height == rect.height() {
            win32::BitBlt(
                hdc,
                rect.left,
                rect.top,
                rect.width(),
                rect.height(),
                memory,
                0,
                0,
                0x00CC_0020,
            );
        } else {
            // Skala „cover” z małego źródła: tanie, bo źródło ma 512×288.
            let scale = (rect.width() as f32 / image.width as f32)
                .max(rect.height() as f32 / image.height as f32);
            let draw_w = ((image.width as f32 * scale).round() as i32).max(1);
            let draw_h = ((image.height as f32 * scale).round() as i32).max(1);
            let dx = rect.left + (rect.width() - draw_w) / 2;
            let dy = rect.top + (rect.height() - draw_h) / 2;
            win32::SetStretchBltMode(hdc, 4);
            win32::StretchBlt(
                hdc, dx, dy, draw_w, draw_h, memory, 0, 0, image.width, image.height, 0x00CC_0020,
            );
        }
        win32::SelectObject(memory, old);
        win32::DeleteDC(memory);
    }
}

/// Rysuje pasek `frames` klatek z jednego zdjęcia `tile=frames x 1`,
/// rozciągając każdą klatkę na odpowiedni fragment osi czasu.
pub fn draw_strip(hdc: Hdc, image: Image, rect: Rect, frames: i32) {
    if image.width <= 0 || image.height <= 0 || rect.width() <= 0 || rect.height() <= 0 || frames <= 0 {
        return;
    }
    let source_w = image.width / frames;
    if source_w <= 0 {
        return;
    }
    unsafe {
        let memory = win32::CreateCompatibleDC(hdc);
        if memory.is_null() {
            return;
        }
        let old = win32::SelectObject(memory, image.bitmap as Hgdiobj);
        win32::SetStretchBltMode(hdc, 4);
        for index in 0..frames {
            let left = rect.left + (rect.width() * index) / frames;
            let right = if index + 1 == frames {
                rect.right
            } else {
                rect.left + (rect.width() * (index + 1)) / frames
            };
            win32::StretchBlt(
                hdc,
                left,
                rect.top,
                (right - left).max(1),
                rect.height(),
                memory,
                index * source_w,
                0,
                source_w,
                image.height,
                0x00CC_0020,
            );
        }
        win32::SelectObject(memory, old);
        win32::DeleteDC(memory);
    }
}

/// Tworzy z pełnowymiarowego bitmapu gotową miniaturę (kadr „cover” 16:9).
fn downscale(hdc: Hdc, source: Hbitmap, width: i32, height: i32) -> Option<Image> {
    if width <= 0 || height <= 0 {
        return None;
    }
    unsafe {
        let source_dc = win32::CreateCompatibleDC(hdc);
        let target_dc = win32::CreateCompatibleDC(hdc);
        if source_dc.is_null() || target_dc.is_null() {
            if !source_dc.is_null() {
                win32::DeleteDC(source_dc);
            }
            if !target_dc.is_null() {
                win32::DeleteDC(target_dc);
            }
            return None;
        }
        let target = win32::CreateCompatibleBitmap(hdc, THUMB_W, THUMB_H);
        if target.is_null() {
            win32::DeleteDC(source_dc);
            win32::DeleteDC(target_dc);
            return None;
        }
        let old_source = win32::SelectObject(source_dc, source as Hgdiobj);
        let old_target = win32::SelectObject(target_dc, target as Hgdiobj);
        // Kadr „cover”: bierzemy środkowy fragment o proporcjach 16:9.
        let source_ratio = width as f32 / height as f32;
        let target_ratio = THUMB_W as f32 / THUMB_H as f32;
        let (crop_w, crop_h) = if source_ratio > target_ratio {
            ((height as f32 * target_ratio).round() as i32, height)
        } else {
            (width, (width as f32 / target_ratio).round() as i32)
        };
        let crop_w = crop_w.clamp(1, width);
        let crop_h = crop_h.clamp(1, height);
        let source_x = (width - crop_w) / 2;
        let source_y = (height - crop_h) / 2;
        win32::SetStretchBltMode(target_dc, 4);
        win32::SetBrushOrgEx(target_dc, 0, 0, std::ptr::null_mut());
        win32::StretchBlt(
            target_dc,
            0,
            0,
            THUMB_W,
            THUMB_H,
            source_dc,
            source_x,
            source_y,
            crop_w,
            crop_h,
            0x00CC_0020,
        );
        win32::SelectObject(source_dc, old_source);
        win32::SelectObject(target_dc, old_target);
        win32::DeleteDC(source_dc);
        win32::DeleteDC(target_dc);
        Some(Image {
            bitmap: target,
            width: THUMB_W,
            height: THUMB_H,
        })
    }
}

fn decode(path: &Path) -> Option<Image> {
    let full = gdiplus::load(path)?;
    // Od razu robimy miniaturę w docelowym rozmiarze — reszta to już tanie
    // kopiowanie pikseli. Pełny bitmap zwalniamy od razu.
    let screen = unsafe { win32::GetDC(std::ptr::null_mut()) };
    let thumb = if screen.is_null() {
        None
    } else {
        let result = downscale(screen, full.bitmap, full.width, full.height);
        unsafe {
            win32::ReleaseDC(std::ptr::null_mut(), screen);
        }
        result
    };
    unsafe {
        win32::DeleteObject(full.bitmap as Hgdiobj);
    }
    thumb
}

mod gdiplus {
    use super::Image;
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::{Mutex, OnceLock};

    type GpBitmap = *mut c_void;
    type GpImage = *mut c_void;

    #[repr(C)]
    struct StartupInput {
        version: u32,
        callback: *mut c_void,
        callback_data: *mut c_void,
        suppress_background_thread: i32,
        suppress_external_codecs: i32,
    }

    #[link(name = "gdiplus")]
    extern "system" {
        fn GdiplusStartup(token: *mut usize, input: *const StartupInput, output: *mut c_void) -> u32;
        fn GdiplusShutdown(token: usize);
        fn GdipCreateBitmapFromFile(filename: *const u16, bitmap: *mut GpBitmap) -> u32;
        fn GdipCreateHBITMAPFromBitmap(
            bitmap: GpBitmap,
            result: *mut *mut c_void,
            background: u32,
        ) -> u32;
        fn GdipGetImageWidth(image: GpImage, width: *mut u32) -> u32;
        fn GdipGetImageHeight(image: GpImage, height: *mut u32) -> u32;
        fn GdipDisposeImage(image: GpImage) -> u32;
    }

    static TOKEN: OnceLock<Mutex<Option<usize>>> = OnceLock::new();

    fn token_slot() -> &'static Mutex<Option<usize>> {
        TOKEN.get_or_init(|| Mutex::new(None))
    }

    fn ensure_startup() -> Option<usize> {
        let slot = token_slot();
        let mut guard = slot.lock().ok()?;
        if let Some(token) = *guard {
            return Some(token);
        }
        let input = StartupInput {
            version: 1,
            callback: std::ptr::null_mut(),
            callback_data: std::ptr::null_mut(),
            suppress_background_thread: 0,
            suppress_external_codecs: 0,
        };
        let mut token = 0usize;
        let status = unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) };
        if status != 0 || token == 0 {
            crate::logging::log_warn("ui", &format!("GDI+ nie wystartowal (status {status})"));
            return None;
        }
        *guard = Some(token);
        Some(token)
    }

    /// Zwalnia GDI+ (wołane przy zamykaniu okna).
    pub fn shutdown() {
        if let Ok(mut guard) = token_slot().lock() {
            if let Some(token) = guard.take() {
                unsafe { GdiplusShutdown(token) };
            }
        }
    }

    pub fn load(path: &Path) -> Option<Image> {
        ensure_startup()?;
        let text: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let mut bitmap: GpBitmap = std::ptr::null_mut();
            if GdipCreateBitmapFromFile(text.as_ptr(), &mut bitmap) != 0 || bitmap.is_null() {
                return None;
            }
            let mut width = 0u32;
            let mut height = 0u32;
            GdipGetImageWidth(bitmap as GpImage, &mut width);
            GdipGetImageHeight(bitmap as GpImage, &mut height);
            let mut handle: *mut c_void = std::ptr::null_mut();
            let status = GdipCreateHBITMAPFromBitmap(bitmap, &mut handle, 0);
            GdipDisposeImage(bitmap as GpImage);
            if status != 0 || handle.is_null() {
                return None;
            }
            Some(Image {
                bitmap: handle,
                width: width as i32,
                height: height as i32,
            })
        }
    }
}

/// Zwalnia GDI+ przy zamykaniu aplikacji.
pub fn shutdown() {
    gdiplus::shutdown();
}
