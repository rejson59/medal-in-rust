//! Przegladarka klipow w terminalu: lista, metadane i podglad klatki w ANSI
//! (prawdziwy obraz z klipu, nie tylko miniatura JPEG).
//!
//! Bez zadnego crate'a: tryb raw ustawiamy przez `stty` (Unix) albo
//! `SetConsoleMode` (Windows), a klatke wyciaga FFmpeg (`-f rawvideo
//! -pix_fmt rgb24`), ktora rysujemy polblokami `▀` z kolorami 24-bit.
//!
//! Gdy stdin nie jest terminalem (potok, CI, `cron`) tryb interaktywny jest
//! wylaczony i `medal browse` wypisuje zwykla liste — skrypt nie zawiesi sie.

use crate::config::Config;
use crate::share::{self, ClipEntry};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Wiersze metadanych po prawej stronie podgladu.
const META_LINES: usize = 9;
/// Minimalna szerokosc podgladu w znakach.
const MIN_PREVIEW_COLS: usize = 16;

pub fn browse(cfg: &Config) -> i32 {
    let clips = share::list_clips(cfg);
    if clips.is_empty() {
        println!("brak klipow w {}", cfg.output_dir.display());
        return 0;
    }
    if !term::is_tty() {
        print_plain(cfg, &clips);
        return 0;
    }
    let ff = crate::ffmpeg::Ffmpeg::detect(cfg).ok().map(|ff| ff.path);
    let mut app = App {
        cfg: cfg.clone(),
        ff,
        clips,
        selected: 0,
        scroll: 0,
        at: 0.25,
        preview: None,
        status: String::new(),
        mode: Mode::Browse,
    };
    app.run()
}

fn print_plain(cfg: &Config, clips: &[ClipEntry]) {
    println!(
        "browse: {} klipow w {} (tryb interaktywny wymaga terminala)",
        clips.len(),
        cfg.output_dir.display()
    );
    for (index, clip) in clips.iter().enumerate() {
        println!(
            "{:>3}. {} {:>7.1}s {:>9} {}",
            index + 1,
            clip.created,
            clip.seconds,
            crate::fsutil::human_bytes(clip.bytes),
            clip.title
        );
    }
    println!("browse: `medal clips --json` daje te sama liste dla skryptow");
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Esc,
    Backspace,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    Char(char),
    Quit,
    Eof,
    Unknown,
}

/// Czyta klawisze z terminala w trybie raw, z malym buforem na „oddane” bajty.
struct Reader {
    pending: VecDeque<u8>,
}

impl Reader {
    fn new() -> Reader {
        Reader {
            pending: VecDeque::new(),
        }
    }

    fn byte(&mut self) -> Option<u8> {
        if let Some(byte) = self.pending.pop_front() {
            return Some(byte);
        }
        let mut buf = [0u8; 1];
        match std::io::stdin().read(&mut buf) {
            Ok(1) => Some(buf[0]),
            _ => None,
        }
    }

    fn next_key(&mut self) -> Key {
        let first = match self.byte() {
            Some(byte) => byte,
            None => return Key::Eof,
        };
        match first {
            0x1b => self.escape(),
            b'\r' | b'\n' => Key::Enter,
            0x7f | 0x08 => Key::Backspace,
            0x03 => Key::Quit,
            0x04 => Key::Eof,
            byte if byte < 0x20 => Key::Unknown,
            byte if byte < 0x80 => Key::Char(byte as char),
            _ => {
                let need = utf8_len(first);
                let mut bytes = vec![first];
                for _ in 1..need {
                    match self.byte() {
                        Some(byte) => bytes.push(byte),
                        None => break,
                    }
                }
                match std::str::from_utf8(&bytes) {
                    Ok(text) => text.chars().next().map(Key::Char).unwrap_or(Key::Unknown),
                    Err(_) => Key::Unknown,
                }
            }
        }
    }

    fn escape(&mut self) -> Key {
        let second = match self.byte() {
            Some(byte) => byte,
            None => return Key::Esc,
        };
        if second != b'[' && second != b'O' {
            // Samotny ESC: oddajemy bajt, zeby nie zgubic nastepnego klawisza.
            self.pending.push_front(second);
            return Key::Esc;
        }
        let third = match self.byte() {
            Some(byte) => byte,
            None => return Key::Unknown,
        };
        match third {
            b'A' => Key::Up,
            b'B' => Key::Down,
            b'C' => Key::Right,
            b'D' => Key::Left,
            b'H' => Key::Home,
            b'F' => Key::End,
            b'1'..=b'9' => {
                // Sekwencje z parametrem: `ESC [ 5 ~` itd.
                let mut last = third;
                while last != b'~' {
                    match self.byte() {
                        Some(byte) => last = byte,
                        None => break,
                    }
                }
                match third {
                    b'5' => Key::PageUp,
                    b'6' => Key::PageDown,
                    b'3' => Key::Delete,
                    _ => Key::Unknown,
                }
            }
            _ => Key::Unknown,
        }
    }
}

fn utf8_len(first: u8) -> usize {
    match first {
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => 1,
    }
}

/// Obcina tekst do `width` znakow, konczac wielokropkiem (liczy znaki, nie bajty).
fn fit(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if text.chars().count() <= width {
        return text.to_string();
    }
    if width == 1 {
        return String::from("…");
    }
    let mut out: String = text.chars().take(width - 1).collect();
    out.push('…');
    out
}

/// Uklad ekranu: (szerokosc listy, wiersze na tresc, wiersze na podglad).
fn layout(cols: usize, rows: usize) -> (usize, usize, usize) {
    let cols = cols.max(40);
    let rows = rows.max(10);
    let list_width = (cols / 3).clamp(24, 52).min(cols / 2);
    let body = rows.saturating_sub(3);
    let preview = body.saturating_sub(META_LINES).max(2);
    (list_width, body, preview)
}

/// Rysuje piksele RGB jako polbloki (dwa piksele na jeden wiersz terminala).
fn render_blocks(pixels: &[u8], width: usize, height: usize, rows: usize) -> Vec<String> {
    let mut out = Vec::with_capacity(rows);
    if width == 0 || height == 0 {
        return out;
    }
    let usable = rows.min((height + 1) / 2);
    for row in 0..usable {
        let top = row * 2;
        let bottom = top + 1;
        let mut line = String::with_capacity(width * 32);
        for column in 0..width {
            let top_index = (top * width + column) * 3;
            if top_index + 2 >= pixels.len() {
                break;
            }
            let (rt, gt, bt) = (
                pixels[top_index],
                pixels[top_index + 1],
                pixels[top_index + 2],
            );
            line.push_str(&format!("\x1b[38;2;{};{};{}m", rt, gt, bt));
            if bottom < height {
                let bottom_index = (bottom * width + column) * 3;
                if bottom_index + 2 < pixels.len() {
                    let (rb, gb, bb) = (
                        pixels[bottom_index],
                        pixels[bottom_index + 1],
                        pixels[bottom_index + 2],
                    );
                    line.push_str(&format!("\x1b[48;2;{};{};{}m", rb, gb, bb));
                }
            } else {
                line.push_str("\x1b[49m");
            }
            line.push('▀');
        }
        line.push_str("\x1b[0m");
        out.push(line);
    }
    out
}

struct Preview {
    path: PathBuf,
    at: f64,
    rows: Vec<String>,
}

enum Mode {
    Browse,
    Rename(String),
    ConfirmDelete,
}

struct App {
    cfg: Config,
    ff: Option<PathBuf>,
    clips: Vec<ClipEntry>,
    selected: usize,
    scroll: usize,
    /// Pozycja podgladu w klipie jako ulamek dlugosci (0.0 .. 1.0).
    at: f64,
    preview: Option<Preview>,
    status: String,
    mode: Mode,
}

fn col(width: usize, text: &str) -> String {
    let text = fit(text, width);
    let pad = width.saturating_sub(text.chars().count());
    format!("{}{}", text, " ".repeat(pad))
}

impl App {
    fn run(&mut self) -> i32 {
        let guard = term::Raw::enter();
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            term::restore_now();
            previous(info);
        }));
        let mut stdout = std::io::stdout();
        let _ = write!(stdout, "\x1b[?1049h\x1b[?25l\x1b[2J");
        let mut reader = Reader::new();
        let code = loop {
            let (cols, rows) = term::size().unwrap_or((100, 30));
            let frame = self.render(cols, rows);
            let _ = write!(stdout, "{}", frame);
            let _ = stdout.flush();
            let key = reader.next_key();
            if !self.handle_key(key, cols, rows) {
                break 0;
            }
        };
        let _ = write!(stdout, "\x1b[0m\x1b[?25h\x1b[?1049l");
        let _ = stdout.flush();
        drop(guard);
        code
    }

    /// Zwraca `false`, gdy trzeba wyjsc.
    fn handle_key(&mut self, key: Key, cols: usize, rows: usize) -> bool {
        let (_, body, _) = layout(cols, rows);
        match std::mem::replace(&mut self.mode, Mode::Browse) {
            Mode::Rename(buffer) => {
                match key {
                    Key::Enter => self.finish_rename(&buffer),
                    Key::Esc => self.status = String::from("zmiana nazwy anulowana"),
                    Key::Backspace => {
                        let mut buffer = buffer;
                        buffer.pop();
                        self.mode = Mode::Rename(buffer);
                    }
                    Key::Char(ch) if buffer.chars().count() < 80 => {
                        let mut buffer = buffer;
                        buffer.push(ch);
                        self.mode = Mode::Rename(buffer);
                    }
                    _ => self.mode = Mode::Rename(buffer),
                }
                return true;
            }
            Mode::ConfirmDelete => {
                if matches!(key, Key::Char('d') | Key::Delete | Key::Enter) {
                    self.remove_selected();
                } else {
                    self.status = String::from("usuwanie anulowane");
                }
                return true;
            }
            Mode::Browse => {}
        }

        match key {
            Key::Quit | Key::Eof => return false,
            Key::Esc => return false,
            Key::Char('q') => return false,
            Key::Up | Key::Char('k') => self.move_selection(-1, body),
            Key::Down | Key::Char('j') => self.move_selection(1, body),
            Key::PageUp => self.move_selection(-(body as i64), body),
            Key::PageDown => self.move_selection(body as i64, body),
            Key::Home => self.select(0, body),
            Key::End => self.select(self.clips.len().saturating_sub(1), body),
            Key::Left | Key::Char('h') => self.scrub(-0.05),
            Key::Right | Key::Char('l') => self.scrub(0.05),
            Key::Enter | Key::Char('o') => self.open_selected(),
            Key::Char('r') => {
                if let Some(clip) = self.clips.get(self.selected) {
                    self.mode = Mode::Rename(clip.title.clone());
                    self.status = String::from("nowa nazwa: Enter zatwierdza, Esc anuluje");
                }
            }
            Key::Char('d') | Key::Delete => {
                if let Some(clip) = self.clips.get(self.selected) {
                    self.mode = Mode::ConfirmDelete;
                    self.status = format!("usunac „{}”? d / Enter = tak, inny klawisz = nie", clip.title);
                }
            }
            Key::Char('g') => self.select(0, body),
            Key::Char('G') => self.select(self.clips.len().saturating_sub(1), body),
            _ => {}
        }
        true
    }

    fn select(&mut self, index: usize, body: usize) {
        if self.clips.is_empty() {
            return;
        }
        let index = index.min(self.clips.len() - 1);
        if index != self.selected {
            self.selected = index;
            self.at = 0.25;
            self.preview = None;
        }
        if self.selected < self.scroll {
            self.scroll = self.selected;
        }
        if self.selected >= self.scroll + body {
            self.scroll = self.selected + 1 - body;
        }
    }

    fn move_selection(&mut self, delta: i64, body: usize) {
        let current = self.selected as i64;
        let target = (current + delta).clamp(0, self.clips.len() as i64 - 1);
        self.select(target as usize, body);
    }

    fn scrub(&mut self, delta: f64) {
        let next = (self.at + delta).clamp(0.0, 1.0);
        if (next - self.at).abs() > f64::EPSILON {
            self.at = next;
            self.preview = None;
        }
    }

    fn open_selected(&mut self) {
        let path = match self.clips.get(self.selected) {
            Some(clip) => clip.path.clone(),
            None => return,
        };
        match share::open_path(&path) {
            Ok(()) => self.status = format!("otwieram: {}", path.display()),
            Err(e) => self.status = e,
        }
    }

    fn finish_rename(&mut self, buffer: &str) {
        let path = match self.clips.get(self.selected) {
            Some(clip) => clip.path.clone(),
            None => return,
        };
        let title = buffer.trim();
        if title.is_empty() {
            self.status = String::from("nazwa nie moze byc pusta");
            return;
        }
        match share::rename_clip(&path, title) {
            Ok(new_path) => {
                self.status = format!("zmieniono nazwe: {}", new_path.display());
                self.reload();
            }
            Err(e) => self.status = e,
        }
    }

    fn remove_selected(&mut self) {
        let path = match self.clips.get(self.selected) {
            Some(clip) => clip.path.clone(),
            None => return,
        };
        match share::remove_clip(&path) {
            Ok(()) => {
                self.status = format!("usunieto: {}", path.display());
                self.reload();
            }
            Err(e) => self.status = e,
        }
    }

    fn reload(&mut self) {
        self.clips = share::list_clips(&self.cfg);
        self.preview = None;
        if self.clips.is_empty() {
            self.selected = 0;
            self.scroll = 0;
        } else {
            self.selected = self.selected.min(self.clips.len() - 1);
        }
    }

    fn ensure_preview(&mut self, width: usize, rows: usize) {
        let clip = match self.clips.get(self.selected) {
            Some(clip) => clip.clone(),
            None => return,
        };
        let at = self.at;
        let fresh = matches!(&self.preview, Some(preview) if preview.path == clip.path && (preview.at - at).abs() < 1e-6);
        if fresh {
            return;
        }
        let ff = match &self.ff {
            Some(path) => path.clone(),
            None => {
                self.preview = Some(Preview {
                    path: clip.path.clone(),
                    at,
                    rows: vec![String::from("brak FFmpeg — podglad wylaczony")],
                });
                return;
            }
        };
        let seconds = clip.seconds.max(0.1);
        let position = (at * seconds).clamp(0.0, (seconds - 0.05).max(0.0));
        match grab_frame(&ff, &clip.path, position, width) {
            Some((pixels, pixel_width, pixel_height)) => {
                let rows = render_blocks(&pixels, pixel_width, pixel_height, rows);
                self.preview = Some(Preview {
                    path: clip.path.clone(),
                    at,
                    rows,
                });
            }
            None => {
                self.preview = Some(Preview {
                    path: clip.path.clone(),
                    at,
                    rows: vec![String::from("nie moge zdekodowac klatki (uszkodzony klip?)")],
                });
            }
        }
    }

    fn render(&mut self, cols: usize, rows: usize) -> String {
        let (list_width, body, preview_rows) = layout(cols, rows);
        let preview_width = cols.saturating_sub(list_width + 3).max(MIN_PREVIEW_COLS);
        self.ensure_preview(preview_width.saturating_sub(1), preview_rows);
        if self.selected < self.scroll {
            self.scroll = self.selected;
        }
        if self.selected >= self.scroll + body {
            self.scroll = self.selected + 1 - body;
        }

        let mut out = String::with_capacity(cols * rows * 4);
        out.push_str("\x1b[H");
        let header = format!(
            "medal — przegladarka klipow · {} klipow · {}",
            self.clips.len(),
            self.cfg.output_dir.display()
        );
        out.push_str(&col(cols, &header));
        out.push_str("\x1b[K\r\n");
        let help = String::from(
            "↑/↓ wybor  ←/→ podglad  Enter odtworz  r nazwa  d usun  q wyjscie",
        );
        out.push_str(&col(cols, &help));
        out.push_str("\x1b[K\r\n");

        let list: Vec<String> = (0..body)
            .map(|row| {
                let index = self.scroll + row;
                match self.clips.get(index) {
                    Some(clip) => {
                        let marker = if index == self.selected { "▶" } else { " " };
                        let line = format!(
                            "{} {:>3}. {:>6.1}s {:>9} {}",
                            marker,
                            index + 1,
                            clip.seconds,
                            crate::fsutil::human_bytes(clip.bytes),
                            clip.title
                        );
                        if index == self.selected {
                            format!("\x1b[7m{}\x1b[0m", col(list_width.saturating_sub(1), &line))
                        } else {
                            col(list_width.saturating_sub(1), &line)
                        }
                    }
                    None => " ".repeat(list_width.saturating_sub(1)),
                }
            })
            .collect();

        // Prawa kolumna: podglad (tyle wierszy, ile sie zmiescilo) + metadane.
        let mut right: Vec<String> = match &self.preview {
            Some(preview) => preview.rows.clone(),
            None => Vec::new(),
        };
        while right.len() < preview_rows {
            right.push(String::new());
        }
        right.extend(self.meta_lines());
        for row in 0..body {
            out.push_str(&list.get(row).cloned().unwrap_or_default());
            out.push_str(" │ ");
            out.push_str(&fit(&right.get(row).cloned().unwrap_or_default(), preview_width));
            out.push_str("\x1b[K\r\n");
        }

        let footer = match &self.mode {
            Mode::Rename(buffer) => format!("nazwa: {}", buffer),
            _ => {
                if self.status.is_empty() {
                    self.default_status()
                } else {
                    self.status.clone()
                }
            }
        };
        out.push_str("\x1b[7m");
        out.push_str(&col(cols, &footer));
        out.push_str("\x1b[0m\x1b[K");
        out
    }

    fn default_status(&self) -> String {
        match self.clips.get(self.selected) {
            Some(clip) => format!(
                "{} · {} · {} · podglad {:.0}%",
                clip.title,
                clip.created,
                crate::fsutil::human_bytes(clip.bytes),
                self.at * 100.0
            ),
            None => String::from("brak klipow"),
        }
    }

    fn meta_lines(&self) -> Vec<String> {
        let clip = match self.clips.get(self.selected) {
            Some(clip) => clip,
            None => return Vec::new(),
        };
        let file = clip
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let position = self.at * clip.seconds.max(0.0);
        vec![
            String::new(),
            format!("tytul    : {}", clip.title),
            format!(
                "gra      : {}",
                if clip.game.is_empty() {
                    "—"
                } else {
                    clip.game.as_str()
                }
            ),
            format!("data     : {}", clip.created),
            format!(
                "dlugosc  : {:.1}s  (podglad {:.1}s, ←/→)",
                clip.seconds, position
            ),
            format!("rozmiar  : {}", crate::fsutil::human_bytes(clip.bytes)),
            format!("plik     : {}", file),
            format!("sciezka  : {}", clip.path.display()),
            format!("kodowanie: {}", self.cfg.codec),
        ]
    }
}

/// Wyciaga jedna klatke jako RGB24 (bez zapisu na dysk, prosto z FFmpeg).
fn grab_frame(ff: &Path, clip: &Path, at: f64, width: usize) -> Option<(Vec<u8>, usize, usize)> {
    let width = width.clamp(8, 200);
    let output = Command::new(ff)
        .args([
            "-hide_banner",
            "-nostdin",
            "-loglevel",
            "error",
            "-ss",
            &format!("{:.3}", at.max(0.0)),
            "-i",
        ])
        .arg(clip)
        .args([
            "-frames:v",
            "1",
            "-vf",
            &format!("scale={}:-2", width),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() || output.stdout.is_empty() {
        return None;
    }
    let pixels = output.stdout;
    let pixel_width = width;
    if pixels.len() % (pixel_width * 3) != 0 {
        return None;
    }
    let pixel_height = pixels.len() / (pixel_width * 3);
    if pixel_height == 0 {
        return None;
    }
    Some((pixels, pixel_width, pixel_height))
}

#[cfg(unix)]
mod term {
    use std::process::Command;

    pub fn is_tty() -> bool {
        Command::new("stty")
            .arg("size")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }

    pub fn size() -> Option<(usize, usize)> {
        let output = Command::new("stty")
            .arg("size")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        let mut parts = text.split_whitespace();
        let rows: usize = parts.next()?.parse().ok()?;
        let cols: usize = parts.next()?.parse().ok()?;
        if cols == 0 || rows == 0 {
            return None;
        }
        Some((cols, rows))
    }

    pub struct Raw;

    impl Raw {
        pub fn enter() -> Raw {
            let _ = Command::new("stty").args(["raw", "-echo"]).status();
            Raw
        }
    }

    impl Drop for Raw {
        fn drop(&mut self) {
            restore_now();
        }
    }

    pub fn restore_now() {
        let _ = Command::new("stty").arg("sane").status();
    }
}

#[cfg(windows)]
mod term {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    type Handle = *mut c_void;

    const STD_INPUT: u32 = 0xFFFF_FFF6; // -10 jako DWORD
    const STD_OUTPUT: u32 = 0xFFFF_FFF5; // -11
    const ENABLE_PROCESSED_INPUT: u32 = 0x0001;
    const ENABLE_LINE_INPUT: u32 = 0x0002;
    const ENABLE_ECHO_INPUT: u32 = 0x0004;
    const ENABLE_VIRTUAL_TERMINAL_INPUT: u32 = 0x0200;
    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;

    #[repr(C)]
    #[allow(dead_code)]
    struct Coord {
        x: i16,
        y: i16,
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct SmallRect {
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct ScreenBufferInfo {
        size: Coord,
        cursor: Coord,
        attributes: u16,
        window: SmallRect,
        max_window: Coord,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(std: u32) -> Handle;
        fn GetConsoleMode(handle: Handle, mode: *mut u32) -> i32;
        fn SetConsoleMode(handle: Handle, mode: u32) -> i32;
        fn GetConsoleScreenBufferInfo(handle: Handle, info: *mut ScreenBufferInfo) -> i32;
    }

    static SAVED_IN: AtomicU32 = AtomicU32::new(0);
    static SAVED_OUT: AtomicU32 = AtomicU32::new(0);
    static ACTIVE: AtomicBool = AtomicBool::new(false);

    fn mode_of(std: u32) -> Option<u32> {
        let mut mode = 0u32;
        let ok = unsafe { GetConsoleMode(GetStdHandle(std), &mut mode) };
        if ok == 0 {
            None
        } else {
            Some(mode)
        }
    }

    pub fn is_tty() -> bool {
        mode_of(STD_INPUT).is_some()
    }

    pub fn size() -> Option<(usize, usize)> {
        let mut info: ScreenBufferInfo = unsafe { std::mem::zeroed() };
        let ok = unsafe { GetConsoleScreenBufferInfo(GetStdHandle(STD_OUTPUT), &mut info) };
        if ok == 0 {
            return None;
        }
        let cols = (info.window.right as i32 - info.window.left as i32 + 1).max(1) as usize;
        let rows = (info.window.bottom as i32 - info.window.top as i32 + 1).max(1) as usize;
        Some((cols, rows))
    }

    pub struct Raw;

    impl Raw {
        pub fn enter() -> Raw {
            if let Some(mode) = mode_of(STD_INPUT) {
                SAVED_IN.store(mode, Ordering::Relaxed);
                let raw = (mode & !(ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT))
                    | ENABLE_VIRTUAL_TERMINAL_INPUT;
                unsafe {
                    SetConsoleMode(GetStdHandle(STD_INPUT), raw);
                }
            }
            if let Some(mode) = mode_of(STD_OUTPUT) {
                SAVED_OUT.store(mode, Ordering::Relaxed);
                unsafe {
                    SetConsoleMode(GetStdHandle(STD_OUTPUT), mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
                }
            }
            ACTIVE.store(true, Ordering::Relaxed);
            Raw
        }
    }

    impl Drop for Raw {
        fn drop(&mut self) {
            restore_now();
        }
    }

    pub fn restore_now() {
        if !ACTIVE.swap(false, Ordering::Relaxed) {
            return;
        }
        unsafe {
            let input = GetStdHandle(STD_INPUT);
            SetConsoleMode(input, SAVED_IN.load(Ordering::Relaxed));
            SetConsoleMode(
                GetStdHandle(STD_OUTPUT),
                SAVED_OUT.load(Ordering::Relaxed),
            );
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod term {
    pub fn is_tty() -> bool {
        false
    }

    pub fn size() -> Option<(usize, usize)> {
        None
    }

    pub struct Raw;

    impl Raw {
        pub fn enter() -> Raw {
            Raw
        }
    }

    pub fn restore_now() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(bytes: &[u8]) -> Vec<Key> {
        let mut reader = Reader {
            pending: bytes.iter().copied().collect(),
        };
        let mut out = Vec::new();
        while !reader.pending.is_empty() {
            out.push(reader.next_key());
        }
        out
    }

    #[test]
    fn parses_arrows_and_page_keys() {
        assert_eq!(
            keys(b"\x1b[A\x1b[B\x1b[C\x1b[D"),
            vec![Key::Up, Key::Down, Key::Right, Key::Left]
        );
        assert_eq!(keys(b"\x1b[5~\x1b[6~"), vec![Key::PageUp, Key::PageDown]);
        assert_eq!(keys(b"\x1b[3~"), vec![Key::Delete]);
        assert_eq!(keys(b"\x1b[H\x1b[F"), vec![Key::Home, Key::End]);
    }

    #[test]
    fn parses_plain_keys_and_polish_letters() {
        assert_eq!(
            keys(b"q\r\x7f"),
            vec![Key::Char('q'), Key::Enter, Key::Backspace]
        );
        // „ż” w UTF-8: 0xC5 0xBC
        assert_eq!(keys(b"\xc5\xbc"), vec![Key::Char('ż')]);
        assert_eq!(keys(b"\x03"), vec![Key::Quit]);
    }

    #[test]
    fn lone_escape_does_not_swallow_next_key() {
        assert_eq!(keys(b"\x1bq"), vec![Key::Esc, Key::Char('q')]);
    }

    #[test]
    fn fit_counts_characters_not_bytes() {
        assert_eq!(fit("żółw", 10), "żółw");
        assert_eq!(fit("żółw", 3), "żó…");
        assert_eq!(fit("abcdef", 1), "…");
        assert_eq!(fit("abc", 0), "");
    }

    #[test]
    fn layout_keeps_preview_usable_on_small_terms() {
        let (list, body, preview) = layout(80, 24);
        assert!(list >= 24 && list <= 52);
        assert_eq!(body, 21);
        assert_eq!(preview, body - META_LINES);
        let (list, _, preview) = layout(20, 8);
        assert!(list >= 2, "lista nie moze zjesc calego ekranu");
        assert!(preview >= 2);
    }

    #[test]
    fn blocks_draw_two_pixels_per_row() {
        // 1x2 px: gora czerwony, dol niebieski.
        let pixels = [255u8, 0, 0, 0, 0, 255];
        let rows = render_blocks(&pixels, 1, 2, 1);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].contains("\x1b[38;2;255;0;0m"));
        assert!(rows[0].contains("\x1b[48;2;0;0;255m"));
        assert!(rows[0].contains('▀'));
        // Wysokosc nieparzysta: ostatni wiersz ma tylko gorny piksel.
        let pixels = [0u8, 255, 0, 255, 0, 0, 10, 20, 30];
        let rows = render_blocks(&pixels, 1, 3, 4);
        assert_eq!(rows.len(), 2);
        assert!(rows[1].contains("\x1b[49m"));
    }

    #[test]
    fn blocks_survive_truncated_frame() {
        let pixels = [1u8, 2, 3];
        let rows = render_blocks(&pixels, 4, 2, 1);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].contains('▀'));
    }
}
