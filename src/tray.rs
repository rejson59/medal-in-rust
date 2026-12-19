//! Ikona w zasobniku systemowym (Windows): zapis klipu, start/stop i folder
//! klipow bez otwierania konsoli.
//!
//! `medal tray` trzyma ikone i rozmawia z demonem przez to samo gniazdo
//! sterujace, co `medal save`/`medal status` (127.0.0.1 + token). Zero
//! zaleznosci: Win32 wolane bezposrednio przez `extern "system"`, wiec binarka
//! dalej buduje sie offline i nie ciagnie zadnego crate'a.

use crate::config::Config;
use std::path::PathBuf;

/// Uruchamia ikone w zasobniku (blokuje watek do zamkniecia z menu).
pub fn run(cfg: &Config, config_path: Option<PathBuf>) -> i32 {
    imp::run(cfg, config_path)
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn run(_cfg: &Config, _config_path: Option<PathBuf>) -> i32 {
        eprintln!("medal: ikona w zasobniku jest tylko na Windows.");
        eprintln!("  Linux/macOS: `medal run` + skrot klawiszowy (hotkey) robi to samo.");
        eprintln!("  Windows:     `medal tray` albo `medal autostart on --tray`.");
        1
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::ipc;
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    use std::ptr::{null, null_mut};
    use std::thread;

    type Hwnd = *mut c_void;
    type Hmenu = *mut c_void;
    type Hicon = *mut c_void;

    const WM_COMMAND: u32 = 0x0111;
    const WM_DESTROY: u32 = 0x0002;
    const WM_TIMER: u32 = 0x0113;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_CONTEXTMENU: u32 = 0x007B;
    /// WM_APP + 1 — wlasny komunikat ikony.
    const WM_TRAY: u32 = 0x8001;

    const NIM_ADD: u32 = 0x0000;
    const NIM_MODIFY: u32 = 0x0001;
    const NIM_DELETE: u32 = 0x0002;
    const NIF_MESSAGE: u32 = 0x0001;
    const NIF_ICON: u32 = 0x0002;
    const NIF_TIP: u32 = 0x0004;
    const NIF_INFO: u32 = 0x0010;
    const NIIF_INFO: u32 = 0x0001;

    const MF_STRING: u32 = 0x0000;
    const MF_GRAYED: u32 = 0x0001;
    const MF_SEPARATOR: u32 = 0x0800;

    const TPM_RIGHTBUTTON: u32 = 0x0002;
    const TPM_NONOTIFY: u32 = 0x0080;
    const TPM_RETURNCMD: u32 = 0x0100;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const IDI_APPLICATION: usize = 32512;
    const IDC_ARROW: usize = 32512;

    const ID_SAVE: u32 = 1;
    const ID_TOGGLE: u32 = 2;
    const ID_CLIPS: u32 = 3;
    const ID_CONFIG: u32 = 4;
    const ID_QUIT: u32 = 5;

    const TIMER_REFRESH: usize = 1;
    const ICON_ID: u32 = 1;

    #[repr(C)]
    #[allow(dead_code)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        pt: Point,
        private: u32,
        // Wiekszy bufor niz MSG: nowsze SDK dokladaja pola, a Windows zapisuje
        // cala strukture.
        reserved: [usize; 4],
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct NotifyIconDataW {
        cb_size: u32,
        hwnd: Hwnd,
        id: u32,
        flags: u32,
        callback_message: u32,
        icon: Hicon,
        tip: [u16; 128],
        state: u32,
        state_mask: u32,
        info: [u16; 256],
        timeout: u32,
        info_title: [u16; 64],
        info_flags: u32,
        guid: [u8; 16],
        balloon_icon: Hicon,
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct WndClassW {
        style: u32,
        wnd_proc: unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize,
        cls_extra: i32,
        wnd_extra: i32,
        instance: *mut c_void,
        icon: Hicon,
        cursor: *mut c_void,
        background: *mut c_void,
        menu_name: *const u16,
        class_name: *const u16,
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(class: *const WndClassW) -> u16;
        fn CreateWindowExW(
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
            instance: *mut c_void,
            param: *mut c_void,
        ) -> Hwnd;
        fn DefWindowProcW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn DestroyWindow(hwnd: Hwnd) -> i32;
        fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn PostQuitMessage(code: i32);
        fn CreatePopupMenu() -> Hmenu;
        fn AppendMenuW(menu: Hmenu, flags: u32, id: usize, text: *const u16) -> i32;
        fn DestroyMenu(menu: Hmenu) -> i32;
        fn TrackPopupMenu(
            menu: Hmenu,
            flags: u32,
            x: i32,
            y: i32,
            reserved: i32,
            hwnd: Hwnd,
            rect: *const c_void,
        ) -> i32;
        fn SetForegroundWindow(hwnd: Hwnd) -> i32;
        fn GetCursorPos(point: *mut Point) -> i32;
        fn SetTimer(hwnd: Hwnd, id: usize, millis: u32, callback: *const c_void) -> usize;
        fn KillTimer(hwnd: Hwnd, id: usize) -> i32;
        fn LoadIconW(instance: *mut c_void, name: *const u16) -> Hicon;
        fn LoadCursorW(instance: *mut c_void, name: *const u16) -> *mut c_void;
        fn RegisterWindowMessageW(name: *const u16) -> u32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn Shell_NotifyIconW(message: u32, data: *mut NotifyIconDataW) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    }

    /// Uchwyt ikony w formie `Send`, zeby watki (np. zapis klipu) mogly
    /// pokazac balonik bez siegania do stanu watku UI.
    #[derive(Clone, Copy)]
    struct IconRef {
        hwnd: usize,
        icon: usize,
        id: u32,
    }

    struct State {
        cfg: Config,
        config_path: Option<PathBuf>,
        hwnd: Hwnd,
        icon: Hicon,
        child: Option<Child>,
        tip: String,
        taskbar_message: u32,
    }

    thread_local! {
        static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
        STATE.with(|cell| match cell.try_borrow_mut() {
            Ok(mut guard) => guard.as_mut().map(f),
            Err(_) => None,
        })
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Kopiuje tekst do bufora UTF-16 z terminatorem (Win32 wymaga NUL).
    fn set_text<const N: usize>(buf: &mut [u16; N], text: &str) {
        let units: Vec<u16> = text.encode_utf16().collect();
        let count = units.len().min(N.saturating_sub(1));
        for (slot, unit) in buf.iter_mut().zip(units.iter()).take(count) {
            *slot = *unit;
        }
        for slot in buf.iter_mut().skip(count) {
            *slot = 0;
        }
    }

    fn token_of(cfg: &Config) -> String {
        if cfg.control_token.is_empty() {
            String::from("-")
        } else {
            cfg.control_token.clone()
        }
    }

    /// Szybkie `PING` z krotkim timeoutem — nie blokuje petli komunikatow,
    /// nawet gdy demon wlasnie zapisuje klip.
    fn ping(port: u16, token: &str) -> bool {
        use std::io::{BufRead, BufReader, Write};
        use std::net::{SocketAddr, TcpStream};
        use std::time::Duration;

        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let mut stream = match TcpStream::connect_timeout(&addr, Duration::from_millis(250)) {
            Ok(stream) => stream,
            Err(_) => return false,
        };
        if stream.set_read_timeout(Some(Duration::from_millis(500))).is_err() {
            return false;
        }
        if stream
            .write_all(format!("PING {}\n", token).as_bytes())
            .is_err()
        {
            return false;
        }
        let mut line = String::new();
        if BufReader::new(stream).read_line(&mut line).is_err() {
            return false;
        }
        line.trim().eq_ignore_ascii_case("PONG")
    }

    fn data_for(icon: IconRef) -> NotifyIconDataW {
        NotifyIconDataW {
            cb_size: size_of::<NotifyIconDataW>() as u32,
            hwnd: icon.hwnd as Hwnd,
            id: icon.id,
            flags: 0,
            callback_message: WM_TRAY,
            icon: icon.icon as Hicon,
            tip: [0; 128],
            state: 0,
            state_mask: 0,
            info: [0; 256],
            timeout: 0,
            info_title: [0; 64],
            info_flags: 0,
            guid: [0; 16],
            balloon_icon: null_mut(),
        }
    }

    fn icon_ref() -> Option<IconRef> {
        with_state(|state| IconRef {
            hwnd: state.hwnd as usize,
            icon: state.icon as usize,
            id: ICON_ID,
        })
    }

    fn set_tip(icon: IconRef, text: &str) {
        let mut data = data_for(icon);
        data.flags = NIF_TIP;
        set_text(&mut data.tip, text);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &mut data);
        }
    }

    fn balloon(icon: IconRef, title: &str, text: &str) {
        let mut data = data_for(icon);
        data.flags = NIF_INFO;
        data.info_flags = NIIF_INFO;
        data.timeout = 5000;
        set_text(&mut data.info_title, title);
        set_text(&mut data.info, text);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &mut data);
        }
    }

    fn add_icon() {
        if let Some((icon, tip)) = with_state(|state| (icon_ref_locked(state), state.tip.clone())) {
            let mut data = data_for(icon);
            data.flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            set_text(&mut data.tip, &tip);
            unsafe {
                Shell_NotifyIconW(NIM_ADD, &mut data);
            }
        }
    }

    /// Wariant `icon_ref()` dla kodu, ktory juz trzyma `&mut State`.
    fn icon_ref_locked(state: &State) -> IconRef {
        IconRef {
            hwnd: state.hwnd as usize,
            icon: state.icon as usize,
            id: ICON_ID,
        }
    }

    /// Odswieza podpowiedz ikony na podstawie odpowiedzi demona.
    fn refresh() {
        let info = with_state(|state| {
            let alive = ping(state.cfg.control_port, &token_of(&state.cfg));
            let running = alive || state.child.is_some();
            let tip = if running {
                format!(
                    "medal — nagrywa ({} s buforu) · dwuklik = klip",
                    state.cfg.buffer_seconds.round() as i64
                )
            } else {
                String::from("medal — zatrzymany · PPM = menu")
            };
            let changed = state.tip != tip;
            state.tip = tip.clone();
            (tip, changed)
        });
        if let Some((tip, true)) = info {
            if let Some(icon) = icon_ref() {
                set_tip(icon, &tip);
            }
        }
    }

    fn start_daemon() {
        let exe = match std::env::current_exe() {
            Ok(path) => path,
            Err(e) => {
                if let Some(icon) = icon_ref() {
                    balloon(icon, "medal", &format!("nie znam sciezki do medal: {}", e));
                }
                return;
            }
        };
        let config_path = with_state(|state| state.config_path.clone()).flatten();
        let mut command = Command::new(&exe);
        command.arg("run");
        if let Some(path) = &config_path {
            command.arg("--config");
            command.arg(path);
        }
        command.stdin(Stdio::null());
        let _ = command.creation_flags(CREATE_NO_WINDOW);
        match command.spawn() {
            Ok(child) => {
                println!("[medal] tray: bufor powtorki uruchomiony ({})", exe.display());
                with_state(|state| state.child = Some(child));
            }
            Err(e) => {
                if let Some(icon) = icon_ref() {
                    balloon(icon, "medal", &format!("nie moge uruchomic bufora: {}", e));
                }
            }
        }
    }

    fn save_clip() {
        let request = with_state(|state| {
            (
                state.cfg.control_port,
                token_of(&state.cfg),
                state.cfg.buffer_seconds,
            )
        });
        let (port, token, seconds) = match request {
            Some(pair) => pair,
            None => return,
        };
        let icon = icon_ref();
        // Zapis trwa tyle, ile muxowanie bufora — poza petla komunikatow, zeby
        // menu i podpowiedz ikony nie zamarznely.
        thread::spawn(move || {
            let title = crate::game::foreground_title().unwrap_or_else(|| String::from("klip"));
            let line = format!("SAVE {} {:.2} {}", token, seconds, title);
            let text = match ipc::request(port, &line) {
                Ok(reply) if reply.starts_with("OK") => {
                    let body = reply.trim_start_matches("OK ").to_string();
                    let path = body.split('|').next().unwrap_or("").to_string();
                    let name = std::path::Path::new(&path)
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or(path);
                    format!("zapisano klip: {}", name)
                }
                Ok(reply) => format!("blad zapisu: {}", reply.trim_start_matches("ERR ")),
                Err(e) => format!("blad zapisu: {}", e),
            };
            if let Some(icon) = icon {
                balloon(icon, "medal", &text);
            }
        });
    }

    fn toggle() {
        let was_running = with_state(|state| {
            let token = token_of(&state.cfg);
            let port = state.cfg.control_port;
            if !ping(port, &token) {
                return false;
            }
            let _ = ipc::request(port, &format!("STOP {}", token));
            // Demon konczy sie sam po STOP; nie zabijamy go drugi raz.
            state.child = None;
            true
        });
        match was_running {
            Some(true) => {
                if let Some(icon) = icon_ref() {
                    balloon(icon, "medal", "bufor zatrzymany");
                }
            }
            Some(false) => start_daemon(),
            None => {}
        }
        refresh();
    }

    fn open_clips() {
        let dir = with_state(|state| state.cfg.output_dir.clone());
        if let Some(dir) = dir {
            let _ = Command::new("explorer").arg(dir).spawn();
        }
    }

    fn open_config() {
        let path = with_state(|state| state.config_path.clone())
            .flatten()
            .unwrap_or_else(|| PathBuf::from("medal.toml"));
        let _ = Command::new("notepad").arg(path).spawn();
    }

    fn quit() {
        if let Some(hwnd) = with_state(|state| state.hwnd) {
            unsafe {
                DestroyWindow(hwnd);
            }
        }
    }

    fn on_command(id: u32) {
        match id {
            ID_SAVE => save_clip(),
            ID_TOGGLE => toggle(),
            ID_CLIPS => open_clips(),
            ID_CONFIG => open_config(),
            ID_QUIT => quit(),
            _ => {}
        }
    }

    fn append(menu: Hmenu, flags: u32, id: u32, text: &str) {
        let text = wide(text);
        unsafe {
            AppendMenuW(menu, flags, id as usize, text.as_ptr());
        }
    }

    fn show_menu(hwnd: Hwnd) {
        let (alive, buffer) = match with_state(|state| {
            (
                ping(state.cfg.control_port, &token_of(&state.cfg)) || state.child.is_some(),
                state.cfg.buffer_seconds.round() as i64,
            )
        }) {
            Some(pair) => pair,
            None => return,
        };
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            let save_flags = MF_STRING | if alive { 0 } else { MF_GRAYED };
            append(menu, save_flags, ID_SAVE, &format!("Zapisz ostatnie {} s", buffer));
            append(
                menu,
                MF_STRING,
                ID_TOGGLE,
                if alive {
                    "Zatrzymaj nagrywanie"
                } else {
                    "Uruchom nagrywanie"
                },
            );
            append(menu, MF_SEPARATOR, 0, "");
            append(menu, MF_STRING, ID_CLIPS, "Otwórz folder klipów");
            append(menu, MF_STRING, ID_CONFIG, "Otwórz medal.toml");
            append(menu, MF_SEPARATOR, 0, "");
            append(menu, MF_STRING, ID_QUIT, "Zakończ");

            let mut point = Point { x: 0, y: 0 };
            GetCursorPos(&mut point);
            // Bez SetForegroundWindow menu nie zamyka sie po kliknieciu obok.
            SetForegroundWindow(hwnd);
            let choice = TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
                point.x,
                point.y,
                0,
                hwnd,
                null_mut(),
            );
            DestroyMenu(menu);
            if choice > 0 {
                on_command(choice as u32);
            }
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: Hwnd,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize {
        match msg {
            WM_TRAY => {
                let event = (lparam as u32) & 0xffff;
                match event {
                    WM_LBUTTONDBLCLK => save_clip(),
                    WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                    _ => {}
                }
                0
            }
            WM_COMMAND => {
                on_command((wparam & 0xffff) as u32);
                0
            }
            WM_TIMER => {
                refresh();
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => {
                // Explorer restartuje sie (aktualizacja, crash) i gubi ikony —
                // wtedy trzeba ja dodac od nowa.
                let taskbar = with_state(|state| state.taskbar_message).unwrap_or(0);
                if taskbar != 0 && msg == taskbar {
                    add_icon();
                    return 0;
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
    }

    fn load_icon(instance: *mut c_void) -> Hicon {
        unsafe {
            let mut icon = LoadIconW(instance, IDI_APPLICATION as *const u16);
            if icon.is_null() {
                icon = LoadIconW(null_mut(), IDI_APPLICATION as *const u16);
            }
            icon
        }
    }

    pub fn run(cfg: &Config, config_path: Option<PathBuf>) -> i32 {
        let class_name = wide("MedalTrayWindow");
        let window_name = wide("medal");
        unsafe {
            let instance = GetModuleHandleW(null_mut());
            let icon = load_icon(instance);
            let class = WndClassW {
                style: 0,
                wnd_proc,
                cls_extra: 0,
                wnd_extra: 0,
                instance,
                icon,
                cursor: LoadCursorW(null_mut(), IDC_ARROW as *const u16),
                background: null_mut(),
                menu_name: null(),
                class_name: class_name.as_ptr(),
            };
            RegisterClassW(&class);
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                window_name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            );
            if hwnd.is_null() {
                eprintln!("medal: nie moge utworzyc okna ikony (blad Win32)");
                return 1;
            }
            let taskbar_message = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
            STATE.with(|cell| {
                *cell.borrow_mut() = Some(State {
                    cfg: cfg.clone(),
                    config_path,
                    hwnd,
                    icon,
                    child: None,
                    tip: String::new(),
                    taskbar_message,
                });
            });
            add_icon();
            refresh();
            SetTimer(hwnd, TIMER_REFRESH, 2000, null_mut());
            println!(
                "[medal] tray: ikona w zasobniku — PPM = menu, dwuklik = zapisz {} s",
                cfg.buffer_seconds.round() as i64
            );
            if !ping(cfg.control_port, &token_of(cfg)) {
                start_daemon();
            }
            let mut msg: Msg = zeroed();
            loop {
                let ret = GetMessageW(&mut msg, null_mut(), 0, 0);
                if ret <= 0 {
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            // Sprzatanie: ikona znika od razu, demon (jesli nasz) tez.
            KillTimer(hwnd, TIMER_REFRESH);
            if let Some(icon) = icon_ref() {
                let mut data = data_for(icon);
                data.flags = 0;
                Shell_NotifyIconW(NIM_DELETE, &mut data);
            }
            if let Some(Some(mut child)) = with_state(|state| state.child.take()) {
                let _ = child.kill();
                let _ = child.wait();
            }
            DestroyWindow(hwnd);
        }
        0
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn text_is_nul_terminated_and_truncated() {
            let mut buf = [1u16; 8];
            set_text(&mut buf, "medal");
            assert_eq!(buf[..6], [109, 101, 100, 97, 108, 0]);
            assert_eq!(buf[7], 0);
            // 8 komorek = 7 znakow + NUL; "bardzo " -> ostatni zapisany to spacja.
            set_text(&mut buf, "bardzo dlugi tekst");
            assert_eq!(buf[7], 0);
            assert_eq!(buf[6], u16::from(b' '));
        }

        #[test]
        fn wide_adds_terminator() {
            let text = wide("medal");
            assert_eq!(text.len(), 6);
            assert_eq!(*text.last().unwrap(), 0);
            assert_eq!(wide("").len(), 1);
        }
    }
}
