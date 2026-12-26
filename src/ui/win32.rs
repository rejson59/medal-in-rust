//! Minimalne, jawne wiązania Win32/GDI/DWM/WinHTTP — bez crate'ów.
//!
//! Deklarujemy tylko to, czego naprawdę używamy. Handlery są `unsafe extern
//! "system"`, a wszystkie wywołania są zebrane w małe, opisane funkcje powyżej,
//! żeby kod interfejsu (`app.rs`) nie tonął w `unsafe`.

#![allow(dead_code)]

use std::ffi::c_void;
use std::ptr;

pub type Hwnd = *mut c_void;
pub type Hdc = *mut c_void;
pub type Hbrush = *mut c_void;
pub type Hpen = *mut c_void;
pub type Hfont = *mut c_void;
pub type Hicon = *mut c_void;
pub type Hmenu = *mut c_void;
pub type Hinstance = *mut c_void;
pub type Hbitmap = *mut c_void;
pub type Hgdiobj = *mut c_void;
pub type Hkey = *mut c_void;
pub type Hmonitor = *mut c_void;
pub type Lresult = isize;
pub type Wparam = usize;
pub type Lparam = isize;
pub type Colorref = u32;
pub type Bool = i32;

pub const WM_NULL: u32 = 0x0000;
pub const WM_CREATE: u32 = 0x0001;
pub const WM_DESTROY: u32 = 0x0002;
pub const WM_MOVE: u32 = 0x0003;
pub const WM_SIZE: u32 = 0x0005;
pub const WM_ACTIVATE: u32 = 0x0006;
pub const WM_SETFOCUS: u32 = 0x0007;
pub const WM_KILLFOCUS: u32 = 0x0008;
pub const WM_PAINT: u32 = 0x000F;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_QUIT: u32 = 0x0012;
pub const WM_ERASEBKGND: u32 = 0x0014;
pub const WM_SHOWWINDOW: u32 = 0x0018;
pub const WM_SETTINGCHANGE: u32 = 0x001A;
pub const WM_ACTIVATEAPP: u32 = 0x001C;
pub const WM_SYSCOMMAND: u32 = 0x0112;
pub const WM_TIMER: u32 = 0x0113;
pub const WM_NCCALCSIZE: u32 = 0x0083;
pub const WM_NCCREATE: u32 = 0x0081;
pub const WM_NCHITTEST: u32 = 0x0084;
pub const WM_NCPAINT: u32 = 0x0085;
pub const WM_NCACTIVATE: u32 = 0x0086;
pub const WM_MOUSELEAVE: u32 = 0x02A3;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_LBUTTONDBLCLK: u32 = 0x0203;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_CAPTURECHANGED: u32 = 0x0215;
pub const WM_MOUSEWHEEL: u32 = 0x020A;
pub const WM_CHAR: u32 = 0x0102;
pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_KEYUP: u32 = 0x0101;
pub const WM_GETMINMAXINFO: u32 = 0x0024;
pub const WM_DPICHANGED: u32 = 0x02E0;
pub const WM_DWMCOLORIZATIONCOLORCHANGED: u32 = 0x0320;
pub const WM_APP: u32 = 0x8000;

pub const SW_HIDE: i32 = 0;
pub const SW_SHOW: i32 = 5;
pub const SW_MINIMIZE: i32 = 6;
pub const SW_RESTORE: i32 = 9;
pub const SW_SHOWNORMAL: i32 = 1;
pub const SW_SHOWMINIMIZED: i32 = 2;
pub const SW_SHOWMINNOACTIVE: i32 = 7;
/// Pokazanie okna bez odbierania fokusu grze (nakładka).
pub const SW_SHOWNOACTIVATE: i32 = 4;

pub const WS_OVERLAPPEDWINDOW: u32 = 0x00CF0000;
pub const WS_POPUP: u32 = 0x8000_0000;
pub const WS_VISIBLE: u32 = 0x1000_0000;
pub const WS_CLIPCHILDREN: u32 = 0x0200_0000;
pub const WS_SYSMENU: u32 = 0x0008_0000;
pub const WS_MINIMIZEBOX: u32 = 0x0002_0000;
pub const WS_MAXIMIZEBOX: u32 = 0x0001_0000;
pub const WS_THICKFRAME: u32 = 0x0004_0000;
pub const WS_CAPTION: u32 = 0x00C0_0000;
pub const WS_EX_APPWINDOW: u32 = 0x0004_0000;
pub const WS_EX_TOPMOST: u32 = 0x0000_0008;
pub const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
pub const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
pub const WS_EX_LAYERED: u32 = 0x0008_0000;
pub const WS_EX_NOACTIVATE: u32 = 0x0800_0000;

/// `LWA_ALPHA` dla `SetLayeredWindowAttributes`.
pub const LWA_ALPHA: u32 = 0x0000_0002;
/// `SPI_GETWORKAREA` — obszar pulpitu bez paska zadań.
pub const SPI_GETWORKAREA: u32 = 0x0030;
/// `HTTRANSPARENT` — kliknięcia przechodzą przez okno nakładki.
pub const HTTRANSPARENT: u32 = 0xFFFF_FFFF;

pub const CS_HREDRAW: u32 = 0x0002;
pub const CS_VREDRAW: u32 = 0x0001;
pub const CS_DBLCLKS: u32 = 0x0008;

pub const SWP_NOSIZE: u32 = 0x0001;
pub const SWP_NOMOVE: u32 = 0x0002;
pub const SWP_NOZORDER: u32 = 0x0004;
pub const SWP_NOACTIVATE: u32 = 0x0010;
pub const SWP_FRAMECHANGED: u32 = 0x0020;
pub const SWP_SHOWWINDOW: u32 = 0x0040;

pub const HWND_TOP: Hwnd = 0 as Hwnd;
pub const HWND_TOPMOST: isize = -1;

pub const HTCLIENT: u32 = 1;
pub const HTCAPTION: u32 = 2;
pub const HTLEFT: u32 = 10;
pub const HTRIGHT: u32 = 11;
pub const HTTOP: u32 = 12;
pub const HTTOPLEFT: u32 = 13;
pub const HTTOPRIGHT: u32 = 14;
pub const HTBOTTOM: u32 = 15;
pub const HTBOTTOMLEFT: u32 = 16;
pub const HTBOTTOMRIGHT: u32 = 17;

pub const SC_MINIMIZE: usize = 0xF020;
pub const SC_MAXIMIZE: usize = 0xF030;
pub const SC_RESTORE: usize = 0xF120;
pub const SC_CLOSE: usize = 0xF060;

pub const IDC_ARROW: usize = 32512;
pub const IDC_HAND: usize = 32649;
pub const IDC_SIZENS: usize = 32645;
pub const IDC_SIZEWE: usize = 32644;
pub const IDI_APPLICATION: usize = 32512;

pub const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;

pub const PS_SOLID: i32 = 0;
pub const TRANSPARENT: i32 = 1;
pub const OPAQUE: i32 = 2;

pub const DT_LEFT: u32 = 0x0000;
pub const DT_CENTER: u32 = 0x0001;
pub const DT_RIGHT: u32 = 0x0002;
pub const DT_VCENTER: u32 = 0x0004;
pub const DT_SINGLELINE: u32 = 0x0020;
pub const DT_END_ELLIPSIS: u32 = 0x8000;
pub const DT_NOPREFIX: u32 = 0x0800;
pub const DT_TOP: u32 = 0x0000;

pub const FW_NORMAL: i32 = 400;
pub const FW_MEDIUM: i32 = 500;
pub const FW_SEMIBOLD: i32 = 600;
pub const FW_BOLD: i32 = 700;
pub const CLEARTYPE_QUALITY: u32 = 5;
pub const ANTIALIASED_QUALITY: u32 = 4;
pub const DEFAULT_CHARSET: u32 = 1;
pub const OUT_DEFAULT_PRECIS: u32 = 0;
pub const CLIP_DEFAULT_PRECIS: u32 = 0;
pub const DEFAULT_PITCH: u32 = 0;

pub const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
pub const DWMWA_BORDER_COLOR: u32 = 34;
pub const DWMWA_CAPTION_COLOR: u32 = 35;
pub const DWMWA_TEXT_COLOR: u32 = 36;
pub const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
pub const DWMWCP_ROUND: u32 = 2;

pub const MONITOR_DEFAULTTONEAREST: u32 = 2;

pub const NIM_ADD: u32 = 0;
pub const NIM_MODIFY: u32 = 1;
pub const NIM_DELETE: u32 = 2;
pub const NIF_MESSAGE: u32 = 0x01;
pub const NIF_ICON: u32 = 0x02;
pub const NIF_TIP: u32 = 0x04;
pub const NIF_INFO: u32 = 0x10;
pub const NIIF_INFO: u32 = 0x01;
pub const NIIF_ERROR: u32 = 0x03;

pub const MF_STRING: u32 = 0x0000;
pub const MF_SEPARATOR: u32 = 0x0800;
pub const MF_GRAYED: u32 = 0x0001;
pub const MF_CHECKED: u32 = 0x0008;
pub const TPM_RIGHTBUTTON: u32 = 0x0002;
pub const TPM_NONOTIFY: u32 = 0x0080;
pub const TPM_RETURNCMD: u32 = 0x0100;
pub const TPM_LEFTALIGN: u32 = 0x0000;

pub const MB_OK: u32 = 0x0000;
pub const MB_YESNO: u32 = 0x0004;
pub const MB_ICONQUESTION: u32 = 0x0020;
pub const IDYES: i32 = 6;
pub const MB_ICONERROR: u32 = 0x0010;
pub const MB_ICONWARNING: u32 = 0x0030;

pub const KEY_DOWN: i32 = 0x8000;
pub const VK_SHIFT: i32 = 0x10;
pub const VK_CONTROL: i32 = 0x11;
pub const VK_MENU: i32 = 0x12;
pub const VK_BACK: i32 = 0x08;
pub const VK_ESCAPE: i32 = 0x1B;
pub const VK_LEFT: i32 = 0x25;
pub const VK_RIGHT: i32 = 0x27;
pub const VK_HOME: i32 = 0x24;
pub const VK_END: i32 = 0x23;
pub const VK_RETURN: i32 = 0x0D;
pub const VK_SPACE: i32 = 0x20;
pub const VK_F5: i32 = 0x74;
pub const VK_F8: i32 = 0x77;
pub const VK_OEM_COMMA: i32 = 0xBC;
pub const VK_UP: i32 = 0x26;
pub const VK_DOWN: i32 = 0x28;
pub const VK_TAB: i32 = 0x09;
pub const VK_DELETE: i32 = 0x2E;

pub const GWLP_USERDATA: i32 = -21;
pub const TME_LEAVE: u32 = 0x0002;
pub const DT_WORDBREAK: u32 = 0x0010;
pub const DT_CALCRECT: u32 = 0x0400;
pub const GWL_STYLE: i32 = -16;
pub const GWL_EXSTYLE: i32 = -20;

pub const SW_SHOWMAXIMIZED: i32 = 3;

pub const HKEY_CURRENT_USER: usize = 0x8000_0001;
pub const KEY_READ: u32 = 0x20019;
pub const REG_SZ: u32 = 1;
pub const REG_DWORD: u32 = 4;

pub const SM_CXSCREEN: i32 = 0;
pub const SM_CYSCREEN: i32 = 1;
pub const SM_XVIRTUALSCREEN: i32 = 76;
pub const SM_YVIRTUALSCREEN: i32 = 77;
pub const SM_CXVIRTUALSCREEN: i32 = 78;
pub const SM_CYVIRTUALSCREEN: i32 = 79;

pub const SD_BOTH: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn new(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn width(&self) -> i32 {
        (self.right - self.left).max(0)
    }

    pub fn height(&self) -> i32 {
        (self.bottom - self.top).max(0)
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    pub fn inset(&self, dx: i32, dy: i32) -> Rect {
        Rect::new(self.left + dx, self.top + dy, self.right - dx, self.bottom - dy)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
pub struct Msg {
    pub hwnd: Hwnd,
    pub message: u32,
    pub wparam: Wparam,
    pub lparam: Lparam,
    pub time: u32,
    pub pt: Point,
    pub private: u32,
    /// Bufor większy niż `MSG`: nowsze SDK dokładają pola, a Windows zapisuje całość.
    pub reserved: [usize; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PaintStruct {
    pub hdc: Hdc,
    pub erase: Bool,
    pub paint: Rect,
    pub restore: Bool,
    pub inc_update: Bool,
    pub reserved: [u8; 32],
}

#[repr(C)]
pub struct WndClassExW {
    pub size: u32,
    pub style: u32,
    pub wnd_proc: unsafe extern "system" fn(Hwnd, u32, Wparam, Lparam) -> Lresult,
    pub cls_extra: i32,
    pub wnd_extra: i32,
    pub instance: Hinstance,
    pub icon: Hicon,
    pub cursor: *mut c_void,
    pub background: Hbrush,
    pub menu_name: *const u16,
    pub class_name: *const u16,
    pub icon_small: Hicon,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MinMaxInfo {
    pub reserved: Point,
    pub max_size: Point,
    pub max_position: Point,
    pub min_track: Point,
    pub max_track: Point,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MonitorInfo {
    pub size: u32,
    pub monitor: Rect,
    pub work: Rect,
    pub flags: u32,
}

#[repr(C)]
pub struct CreateStruct {
    pub create_params: *mut c_void,
    pub instance: Hinstance,
    pub menu: Hmenu,
    pub parent: Hwnd,
    pub height: i32,
    pub width: i32,
    pub y: i32,
    pub x: i32,
    pub style: i32,
    pub name: *const u16,
    pub class: *const u16,
    pub ex_style: u32,
}

#[repr(C)]
pub struct TrackMouseEventData {
    pub size: u32,
    pub flags: u32,
    pub track: Hwnd,
    pub hover_time: u32,
}

#[repr(C)]
pub struct NotifyIconDataW {
    pub cb_size: u32,
    pub hwnd: Hwnd,
    pub id: u32,
    pub flags: u32,
    pub callback_message: u32,
    pub icon: Hicon,
    pub tip: [u16; 128],
    pub state: u32,
    pub state_mask: u32,
    pub info: [u16; 256],
    pub timeout: u32,
    pub info_title: [u16; 64],
    pub info_flags: u32,
    pub guid: [u8; 16],
    pub balloon_icon: Hicon,
}

#[link(name = "user32")]
extern "system" {
    pub fn RegisterClassExW(class: *const WndClassExW) -> u16;
    pub fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Hwnd,
        menu: Hmenu,
        instance: Hinstance,
        param: *mut c_void,
    ) -> Hwnd;
    pub fn DefWindowProcW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> Lresult;
    pub fn DestroyWindow(hwnd: Hwnd) -> Bool;
    pub fn ShowWindow(hwnd: Hwnd, cmd: i32) -> Bool;
    pub fn UpdateWindow(hwnd: Hwnd) -> Bool;
    pub fn IsWindowVisible(hwnd: Hwnd) -> Bool;
    pub fn IsIconic(hwnd: Hwnd) -> Bool;
    pub fn IsZoomed(hwnd: Hwnd) -> Bool;
    pub fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
    pub fn PeekMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32, remove: u32) -> Bool;
    pub fn TranslateMessage(msg: *const Msg) -> Bool;
    pub fn DispatchMessageW(msg: *const Msg) -> Lresult;
    pub fn PostQuitMessage(code: i32);
    pub fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> Bool;
    pub fn SendMessageW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> Lresult;
    pub fn SetWindowPos(
        hwnd: Hwnd,
        after: Hwnd,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> Bool;
    pub fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> Bool;
    pub fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> Bool;
    pub fn InvalidateRect(hwnd: Hwnd, rect: *const Rect, erase: Bool) -> Bool;
    pub fn BeginPaint(hwnd: Hwnd, paint: *mut PaintStruct) -> Hdc;
    pub fn EndPaint(hwnd: Hwnd, paint: *const PaintStruct) -> Bool;
    pub fn GetDC(hwnd: Hwnd) -> Hdc;
    pub fn ReleaseDC(hwnd: Hwnd, hdc: Hdc) -> i32;
    pub fn GetSystemMetrics(index: i32) -> i32;
    pub fn GetCursorPos(point: *mut Point) -> Bool;
    pub fn SetCursor(cursor: *mut c_void) -> *mut c_void;
    pub fn LoadCursorW(instance: *mut c_void, name: *const u16) -> *mut c_void;
    pub fn LoadIconW(instance: *mut c_void, name: *const u16) -> Hicon;
    pub fn LoadImageW(
        instance: Hinstance,
        name: *const u16,
        kind: u32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> *mut c_void;
    pub fn RegisterWindowMessageW(name: *const u16) -> u32;
    pub fn GetModuleHandleW(name: *const u16) -> Hinstance;
    pub fn SetForegroundWindow(hwnd: Hwnd) -> Bool;
    pub fn SetActiveWindow(hwnd: Hwnd) -> Hwnd;
    pub fn SetFocus(hwnd: Hwnd) -> Hwnd;
    pub fn SetCapture(hwnd: Hwnd) -> Hwnd;
    pub fn ReleaseCapture() -> Bool;
    pub fn GetKeyState(key: i32) -> i16;
    pub fn GetDpiForWindow(hwnd: Hwnd) -> u32;
    pub fn AdjustWindowRectEx(rect: *mut Rect, style: u32, menu: Bool, ex_style: u32) -> Bool;
    pub fn MonitorFromWindow(hwnd: Hwnd, flags: u32) -> Hmonitor;
    pub fn MonitorFromPoint(pt: Point, flags: u32) -> Hmonitor;
    pub fn GetMonitorInfoW(monitor: Hmonitor, info: *mut MonitorInfo) -> Bool;
    pub fn SystemParametersInfoW(action: u32, param: u32, data: *mut c_void, flags: u32) -> Bool;
    pub fn MessageBoxW(hwnd: Hwnd, text: *const u16, caption: *const u16, kind: u32) -> i32;
    pub fn SetLayeredWindowAttributes(
        hwnd: Hwnd,
        key: Colorref,
        alpha: u8,
        flags: u32,
    ) -> Bool;
    pub fn SetWindowRgn(hwnd: Hwnd, region: *mut c_void, redraw: Bool) -> i32;
    pub fn GetClassNameW(hwnd: Hwnd, buffer: *mut u16, max: i32) -> i32;
    pub fn SetTimer(hwnd: Hwnd, id: usize, millis: u32, callback: *const c_void) -> usize;
    pub fn KillTimer(hwnd: Hwnd, id: usize) -> Bool;
    pub fn OpenClipboard(hwnd: Hwnd) -> Bool;
    pub fn CloseClipboard() -> Bool;
    pub fn EmptyClipboard() -> Bool;
    pub fn SetClipboardData(format: u32, data: *mut c_void) -> *mut c_void;
    pub fn GetClipboardData(format: u32) -> *mut c_void;
    pub fn IsClipboardFormatAvailable(format: u32) -> Bool;
    pub fn GlobalAlloc(flags: u32, bytes: usize) -> *mut c_void;
    pub fn GlobalLock(handle: *mut c_void) -> *mut c_void;
    pub fn GlobalUnlock(handle: *mut c_void) -> Bool;
    pub fn GlobalFree(handle: *mut c_void) -> *mut c_void;
    pub fn GetParent(hwnd: Hwnd) -> Hwnd;
    pub fn GetWindowLongPtrW(hwnd: Hwnd, index: i32) -> isize;
    pub fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, value: isize) -> isize;
    pub fn ScreenToClient(hwnd: Hwnd, point: *mut Point) -> Bool;
    pub fn TrackMouseEvent(data: *mut TrackMouseEventData) -> Bool;
    pub fn CreatePopupMenu() -> Hmenu;
    pub fn AppendMenuW(menu: Hmenu, flags: u32, id: usize, text: *const u16) -> Bool;
    pub fn DestroyMenu(menu: Hmenu) -> Bool;
    pub fn TrackPopupMenu(
        menu: Hmenu,
        flags: u32,
        x: i32,
        y: i32,
        reserved: i32,
        hwnd: Hwnd,
        rect: *const c_void,
    ) -> i32;
    pub fn ClientToScreen(hwnd: Hwnd, point: *mut Point) -> Bool;
    pub fn DragQueryFileW(drop: *mut c_void, index: u32, file: *mut u16, max: u32) -> u32;
}

/// Nagłówek DIB (TOP-DOWN RGB24: `biHeight` ujemny = pierwszy wiersz u góry).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct BitmapInfoHeader {
    pub bi_size: u32,
    pub bi_width: i32,
    pub bi_height: i32,
    pub bi_planes: u16,
    pub bi_bit_count: u16,
    pub bi_compression: u32,
    pub bi_size_image: u32,
    pub bi_x_pels_per_meter: i32,
    pub bi_y_pels_per_meter: i32,
    pub bi_clr_used: u32,
    pub bi_clr_important: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct BitmapInfo {
    pub bmi_header: BitmapInfoHeader,
    pub bmi_colors: [u32; 1],
}

pub const DIB_RGB_COLORS: u32 = 0;

#[link(name = "gdi32")]
extern "system" {
    pub fn CreateDIBSection(
        hdc: Hdc,
        info: *const BitmapInfo,
        usage: u32,
        bits: *mut *mut c_void,
        section: *mut c_void,
        offset: u32,
    ) -> Hbitmap;
    pub fn CreateSolidBrush(color: Colorref) -> Hbrush;
    pub fn CreatePen(style: i32, width: i32, color: Colorref) -> Hpen;
    pub fn SelectObject(hdc: Hdc, object: Hgdiobj) -> Hgdiobj;
    pub fn DeleteObject(object: Hgdiobj) -> Bool;
    pub fn Rectangle(hdc: Hdc, left: i32, top: i32, right: i32, bottom: i32) -> Bool;
    pub fn RoundRect(
        hdc: Hdc,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        width: i32,
        height: i32,
    ) -> Bool;
    pub fn MoveToEx(hdc: Hdc, x: i32, y: i32, previous: *mut Point) -> Bool;
    pub fn LineTo(hdc: Hdc, x: i32, y: i32) -> Bool;
    pub fn SetBkMode(hdc: Hdc, mode: i32) -> i32;
    pub fn SetBkColor(hdc: Hdc, color: Colorref) -> Colorref;
    pub fn SetTextColor(hdc: Hdc, color: Colorref) -> Colorref;
    pub fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike_out: u32,
        charset: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch: u32,
        face: *const u16,
    ) -> Hfont;
    pub fn DrawTextW(hdc: Hdc, text: *const u16, count: i32, rect: *mut Rect, format: u32) -> i32;
    pub fn GetTextExtentPoint32W(hdc: Hdc, text: *const u16, count: i32, size: *mut Point) -> Bool;
    pub fn CreateCompatibleDC(hdc: Hdc) -> Hdc;
    pub fn CreateCompatibleBitmap(hdc: Hdc, width: i32, height: i32) -> Hbitmap;
    pub fn BitBlt(
        dst: Hdc,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        src: Hdc,
        src_x: i32,
        src_y: i32,
        rop: u32,
    ) -> Bool;
    pub fn DeleteDC(hdc: Hdc) -> Bool;
    pub fn GetDeviceCaps(hdc: Hdc, index: i32) -> i32;
    pub fn GetPixel(hdc: Hdc, x: i32, y: i32) -> u32;
    pub fn SetPixel(hdc: Hdc, x: i32, y: i32, color: Colorref) -> Colorref;
    pub fn PatBlt(hdc: Hdc, x: i32, y: i32, width: i32, height: i32, rop: u32) -> Bool;
    pub fn GetStockObject(index: i32) -> Hgdiobj;
    pub fn Polygon(hdc: Hdc, points: *const Point, count: i32) -> Bool;
    pub fn Ellipse(hdc: Hdc, left: i32, top: i32, right: i32, bottom: i32) -> Bool;
    pub fn SetStretchBltMode(hdc: Hdc, mode: i32) -> i32;
    pub fn SetBrushOrgEx(hdc: Hdc, x: i32, y: i32, previous: *mut Point) -> Bool;
    pub fn StretchBlt(
        dst: Hdc,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        src: Hdc,
        src_x: i32,
        src_y: i32,
        src_width: i32,
        src_height: i32,
        rop: u32,
    ) -> Bool;
    pub fn CreateRoundRectRgn(
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        width: i32,
        height: i32,
    ) -> *mut c_void;
}

#[link(name = "shell32")]
extern "system" {
    pub fn Shell_NotifyIconW(message: u32, data: *mut NotifyIconDataW) -> Bool;
    pub fn ShellExecuteW(
        hwnd: Hwnd,
        operation: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show: i32,
    ) -> isize;
}

#[link(name = "dwmapi")]
extern "system" {
    pub fn DwmSetWindowAttribute(
        hwnd: Hwnd,
        attribute: u32,
        value: *const c_void,
        size: u32,
    ) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    pub fn RegOpenKeyExW(
        key: usize,
        sub_key: *const u16,
        options: u32,
        access: u32,
        result: *mut Hkey,
    ) -> i32;
    pub fn RegQueryValueExW(
        key: Hkey,
        name: *const u16,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        bytes: *mut u32,
    ) -> i32;
    pub fn RegCloseKey(key: Hkey) -> i32;
}

// ---------------------------------------------------------------- pomocnicze

pub const WM_SETICON: u32 = 0x0080;
pub const ICON_SMALL: usize = 0;
pub const ICON_BIG: usize = 1;
pub const IMAGE_ICON: u32 = 1;
pub const LR_DEFAULTCOLOR: u32 = 0;
pub const CF_UNICODETEXT: u32 = 13;
pub const GMEM_MOVEABLE: u32 = 0x0002;
pub const SRCCOPY: u32 = 0x00CC_0020;
pub const LOGPIXELSX: i32 = 88;
pub const NULL_BRUSH: i32 = 5;
pub const NULL_PEN: i32 = 8;
pub const FW_LIGHT: i32 = 300;

/// Kod ostatniego błędu Win32 (diagnostyka w logu).
pub fn last_error() -> u32 {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLastError() -> u32;
    }
    unsafe { GetLastError() }
}

/// Uchwyt mutezy jądra (kernel object).
pub type Handle = *mut std::ffi::c_void;

/// Tworzy nazwany mutex. `false` w wyniku = mutex już istniał, czyli druga
/// instancja programu działa (klasyczna blokada single-instance).
#[cfg(windows)]
pub fn create_single_instance_mutex(name: &str) -> Option<(Handle, bool)> {
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(attributes: *mut std::ffi::c_void, owner: Bool, name: *const u16) -> Handle;
    }
    let wide_name = wide(name);
    let handle = unsafe { CreateMutexW(std::ptr::null_mut(), 0, wide_name.as_ptr()) };
    if handle.is_null() {
        None
    } else {
        // 183 = ERROR_ALREADY_EXISTS
        Some((handle, last_error() == 183))
    }
}

/// Zamyka uchwyt jądra (np. mutex single-instance).
#[cfg(windows)]
pub fn close_handle(handle: Handle) {
    #[link(name = "kernel32")]
    extern "system" {
        fn CloseHandle(handle: Handle) -> Bool;
    }
    unsafe {
        CloseHandle(handle);
    }
}

/// Szuka okna po nazwie klasy (żeby przywrócić już działającą instancję).
#[cfg(windows)]
pub fn find_window(class: &str) -> Hwnd {
    #[link(name = "user32")]
    extern "system" {
        fn FindWindowW(class: *const u16, title: *const u16) -> Hwnd;
    }
    let wide_class = wide(class);
    unsafe { FindWindowW(wide_class.as_ptr(), std::ptr::null()) }
}

/// Przywraca i aktywuje okno innej instancji (klik na skrót przy działającej aplikacji).
#[cfg(windows)]
pub fn restore_window(hwnd: Hwnd) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        } else {
            ShowWindow(hwnd, SW_SHOW);
        }
        SetForegroundWindow(hwnd);
    }
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// COLORREF jest w kolejności 0x00BBGGRR.
pub fn rgb(red: u8, green: u8, blue: u8) -> Colorref {
    (red as u32) | ((green as u32) << 8) | ((blue as u32) << 16)
}

pub fn rgb_ref(color: (u8, u8, u8)) -> Colorref {
    rgb(color.0, color.1, color.2)
}

pub fn low_word(value: Lparam) -> u32 {
    (value as u32) & 0xFFFF
}

pub fn signed_low_word(value: Lparam) -> i32 {
    let raw = (value as u32) & 0xFFFF;
    raw as i16 as i32
}

pub fn signed_high_word(value: Lparam) -> i32 {
    let raw = ((value as u32) >> 16) & 0xFFFF;
    raw as i16 as i32
}

pub fn instance() -> Hinstance {
    unsafe { GetModuleHandleW(ptr::null()) }
}

/// Ikona z zasobów `.exe` (build.rs wbudował grupę o ID 1).
pub fn app_icon(size: i32) -> Hicon {
    unsafe {
        let handle = LoadImageW(
            instance(),
            1usize as *const u16,
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        );
        if !handle.is_null() {
            return handle as Hicon;
        }
        LoadIconW(instance(), IDI_APPLICATION as *const u16)
    }
}

pub fn set_text<const N: usize>(buffer: &mut [u16; N], text: &str) {
    let units: Vec<u16> = text.encode_utf16().collect();
    let count = units.len().min(N.saturating_sub(1));
    for (slot, unit) in buffer.iter_mut().zip(units.iter()).take(count) {
        *slot = *unit;
    }
    for slot in buffer.iter_mut().skip(count) {
        *slot = 0;
    }
}

/// Motyw aplikacji wg Windows: `AppsUseLightTheme` (1 = jasny).
pub fn system_uses_light_theme() -> bool {
    unsafe {
        let mut key: Hkey = ptr::null_mut();
        let path = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        if RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_READ, &mut key) != 0 {
            return false;
        }
        let mut data = [0u8; 4];
        let mut bytes = 4u32;
        let mut kind = 0u32;
        let name = wide("AppsUseLightTheme");
        let status = RegQueryValueExW(
            key,
            name.as_ptr(),
            ptr::null_mut(),
            &mut kind,
            data.as_mut_ptr(),
            &mut bytes,
        );
        RegCloseKey(key);
        if status != 0 || kind != REG_DWORD || bytes < 4 {
            return false;
        }
        u32::from_le_bytes(data) != 0
    }
}

/// Animacje systemu (Wyłącz efekty animacji / "Reduce motion").
pub fn system_allows_animations() -> bool {
    let mut value: i32 = 1;
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            &mut value as *mut i32 as *mut c_void,
            0,
        )
    };
    ok == 0 || value != 0
}

/// Ekran roboczy monitora, na którym jest okno (bez paska zadań).
pub fn work_area(hwnd: Hwnd) -> Rect {
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MonitorInfo {
            size: std::mem::size_of::<MonitorInfo>() as u32,
            ..MonitorInfo::default()
        };
        if GetMonitorInfoW(monitor, &mut info) != 0 {
            return info.work;
        }
    }
    Rect::new(
        0,
        0,
        unsafe { GetSystemMetrics(SM_CXSCREEN) },
        unsafe { GetSystemMetrics(SM_CYSCREEN) },
    )
}

/// Ekran wirtualny (wszystkie monitory) — do przywracania okna po zmianie układu.
pub fn virtual_screen() -> Rect {
    unsafe {
        Rect::new(
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_XVIRTUALSCREEN) + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN) + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

pub fn dpi_of(hwnd: Hwnd) -> u32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        96
    } else {
        dpi
    }
}

pub fn dpi_scale(hwnd: Hwnd) -> f32 {
    dpi_of(hwnd) as f32 / 96.0
}

/// Skalowanie metryki z 96 DPI do DPI okna.
pub fn scale(hwnd: Hwnd, value: i32) -> i32 {
    ((value as f32) * dpi_scale(hwnd)).round() as i32
}

pub fn open_url(url: &str) {
    let operation = wide("open");
    let target = wide(url);
    unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            operation.as_ptr(),
            target.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn open_path(path: &std::path::Path) {
    open_url(&path.to_string_lossy());
}

pub fn message_box(hwnd: Hwnd, text: &str, caption: &str, kind: u32) {
    let text = wide(text);
    let caption = wide(caption);
    unsafe {
        MessageBoxW(hwnd, text.as_ptr(), caption.as_ptr(), kind);
    }
}

/// Ustawia ikonę okna (małą i dużą) z zasobów `.exe`.
pub fn apply_window_icon(hwnd: Hwnd) {
    unsafe {
        let small = app_icon(16);
        let big = app_icon(32);
        if !small.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL, small as Lparam);
        }
        if !big.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG, big as Lparam);
        }
    }
}

/// Tryb ciemny ramki okna (DWM) — bez białego błysku przy starcie.
pub fn set_dark_frame(hwnd: Hwnd, dark: bool) {
    let value: i32 = if dark { 1 } else { 0 };
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &value as *const i32 as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let corner = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

/// Kolor obramowania okna zgodny z paletą (Win11 22000+).
pub fn set_border_color(hwnd: Hwnd, color: Colorref) {
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &color as *const Colorref as *const c_void,
            std::mem::size_of::<Colorref>() as u32,
        );
    }
}

pub fn set_cursor(name: usize) {
    unsafe {
        let cursor = LoadCursorW(ptr::null_mut(), name as *const u16);
        if !cursor.is_null() {
            SetCursor(cursor);
        }
    }
}

pub fn is_key_down(key: i32) -> bool {
    (unsafe { GetKeyState(key) } as i32 & KEY_DOWN) != 0
}

pub fn set_clipboard_text(hwnd: Hwnd, text: &str) -> bool {
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return false;
        }
        let _ = EmptyClipboard();
        let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = units.len() * 2;
        let handle = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if handle.is_null() {
            let _ = CloseClipboard();
            return false;
        }
        let target = GlobalLock(handle) as *mut u16;
        if target.is_null() {
            GlobalFree(handle);
            let _ = CloseClipboard();
            return false;
        }
        ptr::copy_nonoverlapping(units.as_ptr(), target, units.len());
        let _ = GlobalUnlock(handle);
        SetClipboardData(CF_UNICODETEXT, handle);
        let _ = CloseClipboard();
        true
    }
}
