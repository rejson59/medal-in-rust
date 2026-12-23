//! Nakładka (overlay) na grę — powiadomienia o klipie i stanie bufora.
//!
//! Osobny wątek z własnym oknem warstwowym:
//!
//! * `WS_EX_LAYERED` + `SetLayeredWindowAttributes` — płynne wejście/wyjście,
//! * `WS_EX_TRANSPARENT` + `WM_NCHITTEST → HTTRANSPARENT` — kliknięcia idą do gry,
//! * `WS_EX_NOACTIVATE` + `SW_SHOWNOACTIVATE` — fokus i klawiatura zostają w grze,
//! * `WS_EX_TOOLWINDOW` — brak wpisu na pasku zadań i w Alt+Tab.
//!
//! Kolejka powiadomień jest globalna (wysyłać może wątek zapisu, IPC albo GUI),
//! a rysowanie, animacje i timery żyją wyłącznie w wątku nakładki.

#![allow(dead_code)]

use super::draw::{Fonts, Painter};
use super::theme;
use super::win32::{self, Colorref, Hwnd, Lparam, Lresult, Point, Rect, Wparam};
use crate::overlay::{Corner, Kind, LiveStatus};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// Wiadomość budząca wątek nakładki (`WM_APP + 1`).
const WAKE_MESSAGE: u32 = win32::WM_APP + 1;
/// Timer animacji — 16 ms ≈ 60 klatek.
const TIMER_ANIM: usize = 71;
const FRAME_MS: u32 = 16;
/// Docelowa nieprzezroczystość (0–255): ciemna karta nie zasłania gry na amen.
const ALPHA_MAX: i32 = 236;
/// Skok krycia na klatkę (wejście ~150 ms, wyjście ~200 ms).
const ALPHA_IN: i32 = 30;
const ALPHA_OUT: i32 = 20;
/// Karta: 376×92 px przy 96 DPI.
const CARD_W: i32 = 376;
const CARD_H: i32 = 92;
const MARGIN: i32 = 24;

struct Notice {
    kind: Kind,
    title: String,
    detail: String,
}


static QUEUE: Mutex<VecDeque<Notice>> = Mutex::new(VecDeque::new());
/// Żywy stan bufora — puste, gdy bufór nie działa.
static LIVE: Mutex<Option<LiveStatus>> = Mutex::new(None);
static HWND: AtomicIsize = AtomicIsize::new(0);
static STARTED: AtomicBool = AtomicBool::new(false);
static CONFIG: Mutex<Option<(Corner, f32)>> = Mutex::new(None);
/// Timer do odświeżania żywego overlayu (1000 ms).
const TIMER_LIVE: usize = 72;

/// Ustawienia z `[overlay]` (róg ekranu, czas widoczności).
pub fn configure(corner: Corner, seconds: f32) {
    if let Ok(mut slot) = CONFIG.lock() {
        *slot = Some((corner, seconds.clamp(1.0, 15.0)));
    }
}

/// Nakładka jest dostępna, jeśli udało się zarejestrować klasę okna.
pub fn available() -> bool {
    if STARTED.load(Ordering::Relaxed) {
        return HWND.load(Ordering::Relaxed) != 0;
    }
    true
}

/// Kolejkuje powiadomienie; pierwsze wywołanie uruchamia wątek nakładki.
pub fn notify(kind: Kind, title: String, detail: String) {
    match QUEUE.lock() {
        Ok(mut queue) => {
            // Pięć najnowszych wystarczy — starsze i tak by się nie zmieściły.
            while queue.len() >= 5 {
                queue.pop_front();
            }
            queue.push_back(Notice {
                kind,
                title,
                detail,
            });
        }
        Err(_) => return,
    }
    ensure_thread();
    let hwnd = HWND.load(Ordering::Relaxed) as Hwnd;
    if !hwnd.is_null() {
        unsafe {
            win32::PostMessageW(hwnd, WAKE_MESSAGE, 0, 0);
        }
    }
}

/// Aktualizuje żywy stan bufora (tryb trwałego overlayu na grze).
/// Wątek nakładki odświeża dane co 1000 ms i pokazuje kartkę z licznikami,
/// zamiast chwilowych powiadomień.
pub fn set_live(status: LiveStatus) {
    match LIVE.lock() {
        Ok(mut slot) => *slot = Some(status),
        Err(_) => return,
    }
    ensure_thread();
    let hwnd = HWND.load(Ordering::Relaxed) as Hwnd;
    if !hwnd.is_null() {
        unsafe {
            win32::PostMessageW(hwnd, WAKE_MESSAGE, 0, 0);
        }
    }
}

/// Wyłącza żywy stan bufora — overlay wchodzi w tryb powiadomień.
pub fn clear_live() {
    if let Ok(mut slot) = LIVE.lock() {
        *slot = None;
    }
}

fn ensure_thread() {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name(String::from("medal-overlay"))
        .spawn(run_overlay);
    if spawned.is_err() {
        STARTED.store(false, Ordering::SeqCst);
        crate::logging::log_warn("overlay", "nie mozna uruchomic watku nakladki");
    }
}

struct OverlayState {
    notice: Option<Notice>,
    /// Żywy stan bufora (tryb trwałego overlayu) — ustawiany z `LIVE`.
    live: Option<LiveStatus>,
    /// 0 = wejście, 1 = widoczne, 2 = wyjście.
    phase: u8,
    alpha: i32,
    ticks: u32,
    hold_ticks: u32,
    scale: f32,
    fonts: Option<Fonts>,
    corner: Corner,
    seconds: f32,
}

impl OverlayState {
    fn new() -> OverlayState {
        let (corner, seconds) = CONFIG
            .lock()
            .ok()
            .and_then(|slot| *slot)
            .unwrap_or((Corner::BottomLeft, 4.0));
        let live = LIVE.lock().ok().and_then(|slot| slot.clone());
        OverlayState {
            notice: None,
            live,
            phase: 0,
            alpha: 0,
            ticks: 0,
            hold_ticks: 1,
            scale: 1.0,
            fonts: None,
            corner,
            seconds,
        }
    }

    fn fonts(&mut self) -> &Fonts {
        let scale = self.scale;
        if self.fonts.is_none() {
            self.fonts = Some(Fonts::create(scale));
        }
        self.fonts.as_ref().expect("czcionki nakladki")
    }

    fn refresh_config(&mut self) {
        if let Ok(slot) = CONFIG.lock() {
            if let Some((corner, seconds)) = *slot {
                self.corner = corner;
                self.seconds = seconds;
            }
        }
    }
}

fn run_overlay() {
    unsafe {
        let instance = win32::GetModuleHandleW(std::ptr::null());
        let class_name = win32::wide("medal-overlay-window");
        let class = win32::WndClassExW {
            size: std::mem::size_of::<win32::WndClassExW>() as u32,
            style: 0,
            wnd_proc: wnd_proc,
            cls_extra: 0,
            wnd_extra: 0,
            instance,
            icon: std::ptr::null_mut(),
            cursor: std::ptr::null_mut(),
            background: std::ptr::null_mut(),
            menu_name: std::ptr::null(),
            class_name: class_name.as_ptr(),
            icon_small: std::ptr::null_mut(),
        };
        if win32::RegisterClassExW(&class) == 0 {
            crate::logging::log_warn(
                "overlay",
                &format!("RegisterClassExW: {:#x}", win32::last_error()),
            );
            STARTED.store(false, Ordering::SeqCst);
            return;
        }

        let style = win32::WS_POPUP;
        let ex_style = win32::WS_EX_LAYERED
            | win32::WS_EX_TRANSPARENT
            | win32::WS_EX_TOOLWINDOW
            | win32::WS_EX_TOPMOST
            | win32::WS_EX_NOACTIVATE;
        let title = win32::wide("medal");
        let hwnd = win32::CreateWindowExW(
            ex_style,
            class_name.as_ptr(),
            title.as_ptr(),
            style,
            0,
            0,
            CARD_W,
            CARD_H,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null_mut(),
        );
        if hwnd.is_null() {
            crate::logging::log_warn(
                "overlay",
                &format!("CreateWindowExW: {:#x}", win32::last_error()),
            );
            STARTED.store(false, Ordering::SeqCst);
            return;
        }
        win32::SetLayeredWindowAttributes(hwnd, 0, 0, win32::LWA_ALPHA);
        let state = Box::into_raw(Box::new(OverlayState::new()));
        win32::SetWindowLongPtrW(hwnd, win32::GWLP_USERDATA, state as isize);
        HWND.store(hwnd as isize, Ordering::SeqCst);
        crate::logging::log_info("overlay", "nakladka gotowa (warstwowe okno Win32)");

        // `GetMessageW` zdejmuje wiadomość z kolejki; `DispatchMessageW`
        // wywołuje naszą procedurę okna.
        let mut message = std::mem::MaybeUninit::<win32::Msg>::zeroed();
        while win32::GetMessageW(message.as_mut_ptr(), std::ptr::null_mut(), 0, 0) > 0 {
            let msg = message.as_ptr();
            win32::TranslateMessage(msg);
            win32::DispatchMessageW(msg);
        }
        HWND.store(0, Ordering::SeqCst);
    }
}

unsafe extern "system" fn wnd_proc(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> Lresult {
    match msg {
        win32::WM_ERASEBKGND => 1,
        WAKE_MESSAGE => {
            handle_wake(hwnd);
            0
        }
        win32::WM_TIMER if wparam == TIMER_ANIM => {
            tick(hwnd);
            0
        }
        win32::WM_TIMER if wparam == TIMER_LIVE => {
            live_tick(hwnd);
            0
        }
        win32::WM_PAINT => {
            paint_now(hwnd);
            0
        }
        win32::WM_NCHITTEST => -1 as Lresult,
        win32::WM_DESTROY => {
            let raw = win32::GetWindowLongPtrW(hwnd, win32::GWLP_USERDATA) as *mut OverlayState;
            if !raw.is_null() {
                let mut state = Box::from_raw(raw);
                if let Some(fonts) = state.fonts.as_mut() {
                    fonts.destroy();
                }
                win32::SetWindowLongPtrW(hwnd, win32::GWLP_USERDATA, 0);
            }
            win32::PostQuitMessage(0);
            0
        }
        _ => win32::DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn state_of(hwnd: Hwnd) -> Option<&'static mut OverlayState> {
    let raw = win32::GetWindowLongPtrW(hwnd, win32::GWLP_USERDATA) as *mut OverlayState;
    raw.as_mut()
}

/// Nowe powiadomienie: ustaw rozmiar według DPI, pokaż i zacznij animację.
/// W trybie żywego overlayu (bufor działa) pokazuje kartkę z licznikami
/// zamiast/oraz chwilowe powiadomienia — żywy stan ma wysoki priorytet.
unsafe fn handle_wake(hwnd: Hwnd) {
    let Some(state) = state_of(hwnd) else { return };
    if state.notice.is_some() {
        // Rysowanie trwa — kolejka poczeka do końca animacji.
        return;
    }
    // Żywy stan bufora ma wysoki priorytet: pokazujemy kartkę z licznikami,
    // nawet gdy w kolejce powiadomień nie ma nic (bufor działa w tle).
    let live = LIVE.lock().ok().and_then(|slot| slot.clone());
    let notice = QUEUE.lock().ok().and_then(|mut queue| queue.pop_front());

    let (notice, live) = match (notice, live) {
        (Some(n), _) => (Some(n), None),
        (None, Some(l)) => (None, Some(l)),
        (None, None) => {
            state.live = None;
            win32::KillTimer(hwnd, TIMER_LIVE);
            win32::ShowWindow(hwnd, win32::SW_HIDE);
            return;
        }
    };

    state.refresh_config();
    // Jeśli żywy overlay już jest widoczny (alpha na maks), nie restartujemy
    // animacji — tylko odświeżamy dane, żeby liczniki nie migotały na każdym
    // snapshotcie.
    let already_live = state.live.is_some() && state.alpha >= ALPHA_MAX && state.phase == 1;
    state.live = live;
    state.notice = notice;
    if !already_live {
        state.phase = 0;
        state.alpha = 0;
        state.ticks = 0;
    }
    state.hold_ticks = ((state.seconds * 1000.0) / FRAME_MS as f32).round() as u32;

    let dpi = win32::GetDpiForWindow(hwnd);
    state.scale = if dpi >= 48 { dpi as f32 / 96.0 } else { 1.0 };
    if let Some(fonts) = state.fonts.as_mut() {
        fonts.destroy();
    }
    state.fonts = None;

    let (x, y, width, height) = geometry(hwnd, state.scale, state.corner);
    let radius = (12.0 * state.scale).round() as i32;
    let region = win32::CreateRoundRectRgn(0, 0, width + 1, height + 1, radius * 2, radius * 2);
    win32::SetWindowRgn(hwnd, region, 1);
    win32::SetWindowPos(
        hwnd,
        win32::HWND_TOPMOST as Hwnd,
        x,
        y,
        width,
        height,
        win32::SWP_NOACTIVATE | win32::SWP_SHOWWINDOW,
    );
    win32::SetLayeredWindowAttributes(hwnd, 0, 0, win32::LWA_ALPHA);
    win32::ShowWindow(hwnd, win32::SW_SHOWNOACTIVATE);
    if !already_live {
        win32::SetTimer(hwnd, TIMER_ANIM, FRAME_MS, std::ptr::null());
    }
    if state.live.is_some() {
        // Żywy overlay: odśwież liczniki co sekundę, a nie tylko animację wejścia.
        win32::SetTimer(hwnd, TIMER_LIVE, 1000, std::ptr::null());
        if already_live {
            state.alpha = ALPHA_MAX;
            win32::SetLayeredWindowAttributes(hwnd, 0, ALPHA_MAX as u8, win32::LWA_ALPHA);
        }
    }
    win32::InvalidateRect(hwnd, std::ptr::null(), 0);
}

/// Odświeża żywy stan bufora: czyta aktualne dane i wywołuje przerysowanie.
/// Timer 1000 ms odpowiada za żywy licznik czasu/FPS na grze.
unsafe fn live_tick(hwnd: Hwnd) {
    let Some(state) = state_of(hwnd) else { return };
    if state.live.is_none() {
        win32::KillTimer(hwnd, TIMER_LIVE);
        return;
    }
    if let Ok(slot) = LIVE.lock() {
        if let Some(status) = slot.as_ref() {
            state.live = Some(status.clone());
        }
    }
    win32::InvalidateRect(hwnd, std::ptr::null(), 0);
}

/// Jeden krok animacji: wejście → trzymanie → wyjście.
/// W trybie żywego overlayu (`state.live.is_some()`) po wejściu okno pozostaje
/// widoczne bez fazy wyjścia — żywy licznik odświeża się przez `TIMER_LIVE`.
unsafe fn tick(hwnd: Hwnd) {
    let Some(state) = state_of(hwnd) else { return };
    if state.notice.is_none() && state.live.is_none() {
        win32::KillTimer(hwnd, TIMER_ANIM);
        return;
    }
    let live = state.live.is_some();
    match state.phase {
        0 => {
            state.alpha = (state.alpha + ALPHA_IN).min(ALPHA_MAX);
            if state.alpha >= ALPHA_MAX {
                state.phase = 1;
                state.ticks = 0;
            }
        }
        1 => {
            state.ticks = state.ticks.saturating_add(1);
            // Żywy overlay: po wejściu zostaje widoczny — bez wyjścia.
            if live {
                state.alpha = ALPHA_MAX;
                win32::SetLayeredWindowAttributes(hwnd, 0, ALPHA_MAX as u8, win32::LWA_ALPHA);
                win32::InvalidateRect(hwnd, std::ptr::null(), 0);
                return;
            }
            if state.ticks >= state.hold_ticks {
                state.phase = 2;
            }
        }
        _ => {
            state.alpha -= ALPHA_OUT;
            if state.alpha <= 0 {
                state.alpha = 0;
                state.notice = None;
                win32::KillTimer(hwnd, TIMER_ANIM);
                win32::ShowWindow(hwnd, win32::SW_HIDE);
                let more = QUEUE
                    .lock()
                    .map(|queue| !queue.is_empty())
                    .unwrap_or(false);
                if more {
                    win32::PostMessageW(hwnd, WAKE_MESSAGE, 0, 0);
                }
                return;
            }
        }
    }
    win32::SetLayeredWindowAttributes(hwnd, 0, state.alpha.clamp(0, 255) as u8, win32::LWA_ALPHA);
    win32::InvalidateRect(hwnd, std::ptr::null(), 0);
}

/// Pozycja karty w obszarze roboczym pulpitu (bez paska zadań).
unsafe fn geometry(hwnd: Hwnd, scale: f32, corner: Corner) -> (i32, i32, i32, i32) {
    let mut work = Rect::default();
    let ok = win32::SystemParametersInfoW(
        win32::SPI_GETWORKAREA,
        0,
        &mut work as *mut Rect as *mut c_void,
        0,
    );
    if ok == 0 || work.width() <= 0 || work.height() <= 0 {
        work = Rect::new(
            0,
            0,
            win32::GetSystemMetrics(0).max(1024),
            win32::GetSystemMetrics(1).max(768),
        );
    }
    // Ekran, na którym stoi okno gry (albo kursor) — nie zawsze primary.
    let monitor = win32::MonitorFromWindow(hwnd, win32::MONITOR_DEFAULTTONEAREST);
    let mut info = win32::MonitorInfo::default();
    info.size = std::mem::size_of::<win32::MonitorInfo>() as u32;
    if !monitor.is_null() && win32::GetMonitorInfoW(monitor, &mut info) != 0 {
        work = info.work;
    }
    let width = ((CARD_W as f32) * scale).round() as i32;
    let height = ((CARD_H as f32) * scale).round() as i32;
    let margin = ((MARGIN as f32) * scale).round() as i32;
    let x = match corner {
        Corner::TopLeft | Corner::BottomLeft => work.left + margin,
        _ => work.right - width - margin,
    };
    let y = match corner {
        Corner::TopLeft | Corner::TopRight => work.top + margin,
        _ => work.bottom - height - margin,
    };
    (x, y, width, height)
}

/// Rysowanie żywego overlayu stanów bufora: licznik czasu, FPS, bitrate
/// i pasek przebiegu bufora. Wywoływane z [`paint_now`] gdy `state.live` jest
/// ustawione (bufor działa) — zamiast powiadomienia.
unsafe fn paint_live(state: &mut OverlayState, hwnd: Hwnd, live: &LiveStatus) {
    let mut client = Rect::default();
    win32::GetClientRect(hwnd, &mut client);
    let width = client.width();
    let height = client.height();
    if width <= 0 || height <= 0 {
        return;
    }

    let hdc = win32::GetDC(hwnd);
    if hdc.is_null() {
        return;
    }
    let memory = win32::CreateCompatibleDC(hdc);
    let bitmap = win32::CreateCompatibleBitmap(hdc, width, height);
    let old = win32::SelectObject(memory, bitmap);
    let scale = state.scale;
    let palette = theme::dark();
    let fonts = state.fonts();

    let mut painter = Painter::new(memory, scale, palette);
    let full = Rect::new(0, 0, width, height);
    painter.fill(full, palette.window);
    painter.card(full.inset(0, 0), (12.0 * scale).round() as i32, palette.surface, palette.border);

    // Pionowy akcent przy lewej krawędzi (nagrywanie).
    let bar_w = (3.0 * scale).round() as i32;
    let pad = (14.0 * scale).round() as i32;
    painter.round_fill(
        Rect::new(0, pad, bar_w, height - pad),
        bar_w / 2,
        palette.accent,
    );

    // Kropka „nagrywanie” w akcencie.
    let dot_x = (24.0 * scale).round() as i32 + bar_w;
    let dot_y = (30.0 * scale).round() as i32;
    painter.dot(Point { x: dot_x, y: dot_y }, (4.0 * scale).round() as i32, palette.accent);

    let text_left = dot_x + (16.0 * scale).round() as i32;
    let right_pad = (16.0 * scale).round() as i32;
    let text_width = width - text_left - right_pad;

    // Tytuł gry (jeśli znana) — jak Medal.
    if let Some(game) = &live.game {
        if !game.trim().is_empty() {
            painter.label(
                fonts.body_strong,
                game.trim(),
                Rect::new(text_left, (14.0 * scale).round() as i32, text_left + text_width, (14.0 * scale).round() as i32 + (20.0 * scale).round() as i32),
                palette.text,
            );
        }
    }

    // Licznik czasu (duży, mono) po lewej; FPS + bitrate po prawej.
    let clock_y = if live.game.is_some() { (38.0 * scale).round() as i32 } else { (14.0 * scale).round() as i32 };
    let clock = format_clock(live.elapsed_ms);
    painter.label(
        fonts.mono,
        &clock,
        Rect::new(text_left, clock_y, text_left + text_width, clock_y + (24.0 * scale).round() as i32),
        palette.accent,
    );

    let tele_y = clock_y + (26.0 * scale).round() as i32;
    let tele = format!("{} fps · {} kbps", live.fps.round() as u64, live.bitrate_kbps);
    painter.label_right(
        fonts.mono,
        &tele,
        Rect::new(text_left, tele_y, width - right_pad, tele_y + (18.0 * scale).round() as i32),
        palette.text_soft,
    );

    // Pasek przebiegu bufora na dole kartki.
    let bar_y = height - (18.0 * scale).round() as i32;
    let bar_left = (14.0 * scale).round() as i32 + bar_w;
    let bar_right = width - right_pad;
    let bar_w_len = (bar_right - bar_left).max(0);
    let radius = (3.0 * scale).round() as i32;
    // Tło paska.
    painter.round_fill(
        Rect::new(bar_left, bar_y, bar_left + bar_w_len, bar_y + (4.0 * scale).round() as i32),
        radius,
        palette.border_strong,
    );
    // Wypełnienie: przebieg bufora = zajęte / założona długość.
    if live.span_ms > 0 {
        let total = live.span_ms;
        let used = live.elapsed_ms.min(total);
        let frac = (used as f64 / total as f64).clamp(0.0, 1.0);
        let fill_w = ((bar_w_len as f64 * frac) as i32).max(radius * 2);
        if fill_w > 0 {
            painter.round_fill(
                Rect::new(bar_left, bar_y, bar_left + fill_w, bar_y + (4.0 * scale).round() as i32),
                radius,
                palette.accent,
            );
        }
    }

    // Podpis firmowy w prawym dolnym rogu.
    painter.label_right(
        fonts.small,
        "medal",
        Rect::new(text_left, height - (24.0 * scale).round() as i32, width - right_pad, height - (8.0 * scale).round() as i32),
        palette.border_strong,
    );

    win32::BitBlt(hdc, 0, 0, width, height, memory, 0, 0, 0x00CC_0020);
    painter.destroy();
    win32::SelectObject(memory, old);
    win32::DeleteObject(bitmap);
    win32::DeleteDC(memory);
    win32::ReleaseDC(hwnd, hdc);
}

/// Formatuje czas nagrania jako `mm:ss`.
fn format_clock(ms: u64) -> String {
    let total = ms / 1000;
    let minutes = total / 60;
    let seconds = total % 60;
    format!("{:02}:{:02}", minutes, seconds)
}

/// Rysowanie karty: akcent, tytuł, szczegóły i znak firmowy.
/// W trybie żywego overlayu (`state.live.is_some()`) rysuje liczniki bufora
/// (czas, FPS, bitrate, przebieg) — zamiast powiadomienia.
unsafe fn paint_now(hwnd: Hwnd) {
    let Some(state) = state_of(hwnd) else { return };

    // Żywy stan bufora ma priorytet — pokazujemy liczniki.
    // Klonujemy przed wywołaniem `paint_live`, żeby nie pożyczać `state`
    // jednocześnie jako `&` i `&mut`.
    if let Some(live) = state.live.clone() {
        paint_live(state, hwnd, &live);
        return;
    }
    let Some(notice) = state.notice.as_ref() else { return };
    let kind = notice.kind;
    let title = notice.title.clone();
    let detail = notice.detail.clone();
    let mut client = Rect::default();
    win32::GetClientRect(hwnd, &mut client);
    let width = client.width();
    let height = client.height();
    if width <= 0 || height <= 0 {
        return;
    }

    let hdc = win32::GetDC(hwnd);
    if hdc.is_null() {
        return;
    }
    let memory = win32::CreateCompatibleDC(hdc);
    let bitmap = win32::CreateCompatibleBitmap(hdc, width, height);
    let old = win32::SelectObject(memory, bitmap);
    let scale = state.scale;
    let palette = theme::dark();
    let fonts = state.fonts();
    let kind_color: Colorref = match kind {
        Kind::Saved => palette.success,
        Kind::Error => palette.danger,
        Kind::Started => palette.accent,
        Kind::Stopped => palette.text_muted,
        Kind::Info => palette.text_soft,
    };

    let mut painter = Painter::new(memory, scale, palette);
    let full = Rect::new(0, 0, width, height);
    painter.fill(full, palette.window);
    painter.card(full.inset(0, 0), (12.0 * scale).round() as i32, palette.surface, palette.border);

    // Pionowy akcent przy lewej krawędzi.
    let bar_w = (3.0 * scale).round() as i32;
    let pad = (14.0 * scale).round() as i32;
    painter.round_fill(
        Rect::new(0, pad, bar_w, height - pad),
        bar_w / 2,
        palette.accent,
    );

    // Kropka statusu.
    let dot_x = (24.0 * scale).round() as i32 + bar_w;
    let dot_y = (34.0 * scale).round() as i32;
    painter.dot(Point { x: dot_x, y: dot_y }, (4.0 * scale).round() as i32, kind_color);

    let text_left = dot_x + (16.0 * scale).round() as i32;
    let text_width = width - text_left - (16.0 * scale).round() as i32;
    let line = (18.0 * scale).round() as i32;
    painter.label(
        fonts.body_strong,
        &title,
        Rect::new(text_left, (16.0 * scale).round() as i32, text_left + text_width, (16.0 * scale).round() as i32 + line + 6),
        palette.text,
    );
    painter.label(
        fonts.small,
        &detail,
        Rect::new(text_left, (40.0 * scale).round() as i32, text_left + text_width, (40.0 * scale).round() as i32 + line + 6),
        palette.text_muted,
    );
    // Delikatny podpis w prawym dolnym rogu.
    painter.label_right(
        fonts.small,
        "medal",
        Rect::new(text_left, height - (26.0 * scale).round() as i32, width - (16.0 * scale).round() as i32, height - (8.0 * scale).round() as i32),
        palette.border_strong,
    );

    win32::BitBlt(hdc, 0, 0, width, height, memory, 0, 0, 0x00CC_0020);
    painter.destroy();
    win32::SelectObject(memory, old);
    win32::DeleteObject(bitmap);
    win32::DeleteDC(memory);
    win32::ReleaseDC(hwnd, hdc);
}

/// Pokazuje powiadomienie i czeka, aż zniknie — używane przez `medal overlay`
/// (test ręczny i weryfikacja w CI, że nakładka naprawdę się rysuje).
pub fn show_and_wait(kind: Kind, title: &str, detail: &str, seconds: f32) -> bool {
    if let Ok(mut slot) = CONFIG.lock() {
        let corner = slot.map(|(corner, _)| corner).unwrap_or(Corner::BottomLeft);
        *slot = Some((corner, seconds.clamp(1.0, 15.0)));
    }
    notify(kind, title.to_string(), detail.to_string());

    // Czekamy na okno (max 1,5 s), potem na pełny cykl animacji.
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_millis(1500) {
        if HWND.load(Ordering::Relaxed) != 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    if HWND.load(Ordering::Relaxed) == 0 {
        return false;
    }
    std::thread::sleep(Duration::from_secs_f32(seconds + 0.9));
    HWND.load(Ordering::Relaxed) != 0
}
