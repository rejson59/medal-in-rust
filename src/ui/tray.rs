//! Ikona w zasobniku systemowym (bez `Shell_NotifyIcon` z crate'ów).
//!
//! Lewy klik (pojedynczy lub podwójny) pokazuje okno, prawy otwiera menu
//! z szybkimi akcjami. Menu ma polskie etykiety i jest budowane od zera przy
//! każdym otwarciu, więc jego stan (np. „Zatrzymaj bufor”) jest zawsze aktualny.

#![allow(dead_code)]

use std::ptr;

use super::app::{Action, Page, TRAY_MESSAGE};
use super::win32::{self, Hicon, Hwnd, Hmenu, NotifyIconDataW};

pub struct Tray {
    pub id: u32,
    pub added: bool,
}

impl Tray {
    pub fn new() -> Tray {
        Tray { id: 1, added: false }
    }

    fn data(&self, hwnd: Hwnd, tooltip: &str, icon: Hicon) -> NotifyIconDataW {
        let mut data = NotifyIconDataW {
            cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
            hwnd,
            id: self.id,
            flags: win32::NIF_MESSAGE | win32::NIF_ICON | win32::NIF_TIP,
            callback_message: TRAY_MESSAGE,
            icon,
            tip: [0u16; 128],
            state: 0,
            state_mask: 0,
            info: [0u16; 256],
            timeout: 0,
            info_title: [0u16; 64],
            info_flags: win32::NIIF_INFO,
            guid: [0u8; 16],
            balloon_icon: ptr::null_mut(),
        };
        win32::set_text(&mut data.tip, tooltip);
        data
    }

    pub fn add(&mut self, hwnd: Hwnd, tooltip: &str, icon: Hicon) -> bool {
        let mut data = self.data(hwnd, tooltip, icon);
        let ok = unsafe { win32::Shell_NotifyIconW(win32::NIM_ADD, &mut data) } != 0;
        self.added = ok;
        ok
    }

    pub fn update(&mut self, hwnd: Hwnd, tooltip: &str) {
        if !self.added {
            return;
        }
        let mut data = self.data(hwnd, tooltip, win32::app_icon(16));
        unsafe {
            win32::Shell_NotifyIconW(win32::NIM_MODIFY, &mut data);
        }
    }

    pub fn remove(&mut self, hwnd: Hwnd) {
        if !self.added {
            return;
        }
        let mut data = self.data(hwnd, "", ptr::null_mut());
        data.flags = 0;
        unsafe {
            win32::Shell_NotifyIconW(win32::NIM_DELETE, &mut data);
        }
        self.added = false;
    }

    fn append(menu: Hmenu, id: usize, text: &str, enabled: bool) {
        let label = win32::wide(text);
        let flags = win32::MF_STRING | if enabled { 0 } else { win32::MF_GRAYED };
        unsafe {
            win32::AppendMenuW(menu, flags, id, label.as_ptr());
        }
    }

    /// Menu kontekstowe ikony; zwraca akcję wybraną przez użytkownika.
    pub fn popup(&self, hwnd: Hwnd, running: bool) -> Option<Action> {
        const ID_OPEN: usize = 1001;
        const ID_SAVE: usize = 1002;
        const ID_TOGGLE: usize = 1003;
        const ID_SETTINGS: usize = 1004;
        const ID_UPDATES: usize = 1005;
        const ID_QUIT: usize = 1006;

        unsafe {
            let menu = win32::CreatePopupMenu();
            if menu.is_null() {
                return None;
            }
            Tray::append(menu, ID_OPEN, "Otwórz medal", true);
            Tray::append(menu, ID_SAVE, "Zapisz klip", running);
            Tray::append(
                menu,
                ID_TOGGLE,
                if running { "Zatrzymaj bufor" } else { "Uruchom bufor" },
                true,
            );
            win32::AppendMenuW(menu, win32::MF_SEPARATOR, 0, ptr::null());
            Tray::append(menu, ID_SETTINGS, "Ustawienia", true);
            Tray::append(menu, ID_UPDATES, "Sprawdź aktualizacje", true);
            win32::AppendMenuW(menu, win32::MF_SEPARATOR, 0, ptr::null());
            Tray::append(menu, ID_QUIT, "Zakończ medal", true);

            let mut point = win32::Point::default();
            win32::GetCursorPos(&mut point);
            win32::SetForegroundWindow(hwnd);
            let command = win32::TrackPopupMenu(
                menu,
                win32::TPM_RETURNCMD | win32::TPM_RIGHTBUTTON | win32::TPM_NONOTIFY,
                point.x,
                point.y,
                0,
                hwnd,
                ptr::null(),
            );
            win32::DestroyMenu(menu);
            win32::PostMessageW(hwnd, win32::WM_NULL, 0, 0);

            match command as usize {
                ID_OPEN => Some(Action::ShowWindow),
                ID_SAVE => Some(Action::Save),
                ID_TOGGLE => {
                    if running {
                        Some(Action::StopEngine)
                    } else {
                        Some(Action::StartEngine)
                    }
                }
                ID_SETTINGS => Some(Action::Nav(Page::Settings)),
                ID_UPDATES => Some(Action::CheckUpdates),
                ID_QUIT => Some(Action::Quit),
                _ => None,
            }
        }
    }
}
