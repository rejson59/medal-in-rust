//! Miniatury klipów: dekodowanie JPEG i skalowanie do karty biblioteki.
//!
//! Używamy wąskiego wycinka **GDI+** (`gdiplus.dll`), który jest częścią
//! Windows od XP — bez crate'ów, bez bibliotek zewnętrznych. Plik `.jpg`
//! obok klipu powstaje przy zapisie (`[share] thumbnail`), tutaj tylko go
//! dekodujemy do `HBITMAP` i rysujemy `StretchBlt` z filtrem HALFTONE.
//!
//! Miniatury są cache'owane po ścieżce i czasie modyfikacji, więc przewijanie
//! biblioteki nie dekoduje tego samego JPEG-a w każdej klatce.

use super::win32::{self, Hbitmap, Hdc, Hgdiobj, Rect};
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};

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

/// Rysuje miniaturę wypełniając `rect` z zachowaniem proporcji (kadrowanie „cover”).
pub fn draw_cover(hdc: Hdc, image: Image, rect: Rect) {
    if image.width <= 0 || image.height <= 0 || rect.width() <= 0 || rect.height() <= 0 {
        return;
    }
    let scale = (rect.width() as f32 / image.width as f32)
        .max(rect.height() as f32 / image.height as f32);
    let draw_w = (image.width as f32 * scale).round() as i32;
    let draw_h = (image.height as f32 * scale).round() as i32;
    let dx = rect.left + (rect.width() - draw_w) / 2;
    let dy = rect.top + (rect.height() - draw_h) / 2;
    unsafe {
        let memory = win32::CreateCompatibleDC(hdc);
        if memory.is_null() {
            return;
        }
        let old = win32::SelectObject(memory, image.bitmap as Hgdiobj);
        // HALFTONE = 4: gładkie skalowanie zamiast najbliższego sąsiada.
        win32::SetStretchBltMode(hdc, 4);
        win32::StretchBlt(
            hdc, dx, dy, draw_w, draw_h, memory, 0, 0, image.width, image.height, 0x00CC_0020,
        );
        win32::SelectObject(memory, old);
        win32::DeleteDC(memory);
    }
}

fn decode(path: &Path) -> Option<Image> {
    gdiplus::load(path)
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
