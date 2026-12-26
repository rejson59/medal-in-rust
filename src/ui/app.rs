//! Aplikacja okienkowa `medal-desktop`: okno, obsługa komunikatów, stan UI.
//!
//! Okno jest w pełni rysowane przez aplikację (GDI): własny pasek tytułu,
//! sidebar, strony i animacje mikro. Ramka systemowa jest usunięta przez
//! `WM_NCCALCSIZE`, ale zachowane są zachowania Windows: przeciąganie,
//! Aero Snap (przez `HTCAPTION`), zmiana rozmiaru (krawędzie), maksymalizacja.
//! Wątek UI nigdy nie blokuje się na I/O — wszystko idzie przez `task::Bus`.

#![allow(dead_code)]

use std::path::PathBuf;
use std::process::Child;
use std::ptr;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::paths;
use crate::update::{CheckOutcome, Release};

use super::draw::{Fonts, Painter};
use super::settings::Settings;
use super::task::{self, Bus, Event, Snapshot, ToastKind};
use super::theme::{self, Mode, Palette};
use super::tray::Tray;
use super::win32::{self, Hdc, Hwnd, Lparam, Lresult, Point, Rect, Wparam};

pub const CLASS_NAME: &str = "MedalDesktopWindow";
const TIMER_ANIM: usize = 1;
const TIMER_CLOCK: usize = 2;
/// Komunikat ikony w zasobniku (`WM_APP + 10`, jak w klasycznym `NOTIFYICONDATA`).
pub const TRAY_MESSAGE: u32 = win32::WM_APP + 10;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Home,
    Clips,
    Albums,
    Clip,
    Games,
    Settings,
    Updates,
    Logs,
}

impl Page {
    /// Wszystkie strony (także szczegóły klipu) — używane przez selftest.
    pub fn all() -> [Page; 8] {
        [
            Page::Home,
            Page::Clips,
            Page::Albums,
            Page::Clip,
            Page::Games,
            Page::Settings,
            Page::Updates,
            Page::Logs,
        ]
    }

    /// Pozycje w lewym pasku (`Ctrl+1`..`Ctrl+4`) — jak w kliencie Medal:
    /// Start, Biblioteka, Albumy, Gry. Ustawienia otwiera zębatka na dole.
    pub fn nav() -> [Page; 4] {
        [Page::Home, Page::Clips, Page::Albums, Page::Games]
    }

    pub fn title(self) -> &'static str {
        match self {
            Page::Home => "Start",
            Page::Clips => "Biblioteka",
            Page::Albums => "Albumy",
            Page::Clip => "Klip",
            Page::Games => "Gry",
            Page::Settings => "Ustawienia",
            Page::Updates => "Aktualizacje",
            Page::Logs => "Dziennik",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Page::Home => "Stan bufora powtórki i szybkie akcje",
            Page::Clips => "Wszystkie nagrania — miniatury, gry i linki",
            Page::Albums => "Kolekcje klipów: ostatnie, duże, długie", 
            Page::Clip => "Podgląd, przycinanie i udostępnianie wybranego klipu",
            Page::Games => "Wykrywanie gier i ustawienia dla każdej gry",
            Page::Settings => "Motyw, zasobnik i pliki aplikacji",
            Page::Updates => "Wersja aplikacji i aktualizacje",
            Page::Logs => "Ostatnie wpisy diagnostyczne",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Page::Home => "home",
            Page::Clips => "clips",
            Page::Albums => "albums",
            Page::Clip => "clip",
            Page::Games => "games",
            Page::Settings => "settings",
            Page::Updates => "updates",
            Page::Logs => "logs",
        }
    }

    pub fn from_key(text: &str) -> Option<Page> {
        Page::all().into_iter().find(|page| page.key() == text)
    }

    pub fn icon(self) -> Icon {
        match self {
            Page::Home => Icon::Home,
            Page::Clips => Icon::Clips,
            Page::Albums => Icon::Album,
            Page::Clip => Icon::Play,
            Page::Games => Icon::Gamepad,
            Page::Settings => Icon::Settings,
            Page::Updates => Icon::Updates,
            Page::Logs => Icon::Logs,
        }
    }

    /// Skrót klawiszowy `Ctrl+1`..`Ctrl+4` (pasek boczny).
    pub fn for_index(index: usize) -> Option<Page> {
        Page::nav().get(index).copied()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Home,
    Clips,
    Album,
    Gamepad,
    Settings,
    Updates,
    Logs,
    Minimize,
    Maximize,
    Restore,
    Close,
    Save,
    Play,
    Stop,
    Refresh,
    Folder,
    File,
    Download,
    Check,
    External,
    Copy,
    Trash,
    /// Strzałka w dół przy przyciskach filtrów.
    Chevron,
}

// Bez `Eq`: `SetTrim(f64)` niesie ułamek sekundy (f64 nie jest Eq).
#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    ShowWindow,
    Quit,
    Nav(Page),
    Minimize,
    Maximize,
    Close,
    Save,
    /// Szybki zapis wybranej liczby sekund z ekranu Start.
    SaveSeconds(f64),
    StartEngine,
    StopEngine,
    Refresh,
    Theme(Mode),
    CycleTheme,
    ToggleMinimizeToTray,
    ToggleCloseToTray,
    ToggleStartMinimized,
    ToggleAutoUpdate,
    CheckUpdates,
    DownloadUpdate,
    InstallUpdate,
    OpenRelease,
    OpenLogFile,
    OpenLogFolder,
    OpenConfigFile,
    OpenConfigFolder,
    OpenClipsFolder,
    OpenClip(usize),
    RevealClip(usize),
    /// Wyślij klip do chmury i skopiuj link do schowka.
    ShareClip(usize),
    /// Otwórz kartę klipu (podgląd, przycinanie, udostępnianie).
    OpenClipDetail(usize),
    /// Powrót z karty klipu do biblioteki.
    BackToClips,
    /// Ustaw zakres przycinania (`5`, `15`, `30` s albo całość).
    SetTrim(f64),
    /// Odetnij wybrany zakres i zapisz nowy klip.
    TrimClip(usize),
    /// Usuń wybrany fragment ze środka klipu i zapisz nowy plik.
    CutMiddle(usize),
    /// Prędkość zapisywanego wycinka (0,5× / 1× / 2×).
    SetTrimSpeed(f64),
    /// Dokładne cięcie co do klatki vs szybkie kopiowanie strumieni.
    ToggleTrimPrecise,
    /// Które ścieżki dźwięku zostawić w zapisanym wycinku.
    SetTrimAudio(crate::share::AudioMode),
    /// Głośność zapisywanego wycinka (50 / 100 / 150 %).
    SetTrimVolume(u32),
    /// Pozycja napisu na klipie (góra / dół).
    ToggleCaptionTop,
    /// Uchwyt początku wycinka na timeline (przeciąganie).
    TrimHandleStart,
    /// Uchwyt końca wycinka na timeline (przeciąganie).
    TrimHandleEnd,
    /// Odtwórz / wstrzymaj klip w podglądzie.
    TogglePlay,
    /// Zapętlenie odtwarzania w podglądzie.
    TogglePlayerLoop,
    /// Przewiń odtwarzanie do wybranej części klipu (0.0–1.0).
    PlayerSeek(f64),
    /// Eksport wycinka do GIF-a.
    GifClip(usize),
    /// Ustaw klatkę okładki z początku wycinka.
    PosterClip(usize),
    /// Usuń klip (z potwierdzeniem).
    DeleteClip(usize),
    /// Nic nie rób (tło modala blokuje kliknięcia w treść pod nim).
    Noop,
    /// Rozpocznij edycję pola tekstowego.
    Edit(Field),
    /// Zatwierdź (Enter) i zapisz wartość pola.
    SubmitEdit,
    /// Wyczyść filtr biblioteki.
    ClearSearch,
    /// Otwiera album (kolekcję) i zawęża bibliotekę.
    OpenAlbum(Album),
    /// Wraca do pełnej biblioteki.
    ClearAlbum,
    /// Przełącza sekcję Ustawień.
    SettingsSection(usize),
    /// Otwiera/zamyka menu filtra biblioteki.
    ToggleMenu(MenuKind),
    /// Zamyka menu filtra.
    CloseMenu,
    /// Filtr gry (None = wszystkie).
    SetGameFilter(Option<String>),
    /// Filtr widoczności.
    SetVisibility(Visibility),
    /// Sortowanie biblioteki.
    SetSort(Sort),
    /// Czyści wszystkie filtry biblioteki.
    ClearFilters,
    /// Gwiazdka „ulubione” na karcie klipu.
    ToggleFavorite(usize),
    /// Przywraca klip z kosza.
    RestoreClip(usize),
    /// Wycofuje link udostępnienia klipu (zwraca go do „Na urządzeniu”).
    UnshareClip(usize),
    /// Kopia aktualnego linku udostępnienia do schowka.
    CopyShareLink(usize),
    /// Poprzedni / następny klip w podglądzie.
    PrevClip,
    NextClip,
    /// Pobierz FFmpeg bezpośrednio z GitHuba i zapisz ścieżkę.
    FixFfmpeg,
    /// Zainstaluj FFmpeg przez winget (alternatywa bez pobierania ZIP-a).
    FixFfmpegWinget,
    /// Otwórz stronę pobierania FFmpeg (gdy winget nie pomoże).
    OpenFfmpegGuide,
    /// Ukryj kartę problemu (użytkownik wie, co robić).
    DismissProblem,
    /// Otwórz log silnika (`medal-engine.log`) w edytorze systemowym.
    OpenEngineLog,
    /// Włącz/wyłącz branie nazwy gry z okna foreground (`share.game_detect`).
    ToggleGameDetect,
    /// Włącz/wyłącz automatyczne zapisywanie klipów z logu gry.
    ToggleAutoClip,
    /// Długość klipu przy auto-cięciu (15 / 30 / 60 s).
    SetAutoClipSeconds(f64),
    /// Wybiera gotowy zestaw reguł auto-klipu dla gry.
    ApplyAutoClipPreset(String),
    /// Sprawdza, czy wskazany plik/folder z logiem zawiera aktywny log.
    CheckAutoClipLog,
    /// Dodaj profil dla gry, która ma teraz fokus.
    AddGameProfile,
    /// Wybierz preset jakości obrazu (medal/medium/high/very_high/ultra).
    SetQualityPreset(String),
    /// Wybierz tryb klatek (cfr/vfr).
    SetFpsMode(String),
    /// Wybierz zakres kolorów (limited/full).
    SetColorRange(String),
    /// Wybierz kodek audio (opus/aac).
    SetAudioCodec(String),
    /// Zmień jakość (CQ) w profilu gry o indeksie.
    CycleProfileQuality(usize),
    /// Zmień fps w profilu gry o indeksie.
    CycleProfileFps(usize),
    /// Usuń profil gry (po nazwie procesu).
    RemoveProfile(String),
    /// Kreator pierwszego uruchomienia.
    OnboardingNext,
    OnboardingSkip,
    OnbHotkey(String),
    OnbBuffer(f64),
    OnbQuality(u32),
    OnbFinish(bool),
    RefreshLogs,
    ClearLogs,
}

/// Pola tekstowe aplikacji (jednoliniowe, edytowane w miejscu).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    /// Szukanie w bibliotece (tytuł albo gra).
    Search,
    /// Klawisz zapisu (`hotkey` w `medal.toml`).
    Hotkey,
    /// Adres projektu dla wysyłki klipów.
    UploadUrl,
    /// Klucz API do wysyłki.
    UploadKey,
    /// Nazwa bucketa.
    UploadBucket,
    /// Plik albo folder z logami gry dla auto-klipu (`auto_clip.log`).
    AutoClipLog,
    /// Krótki napis na klipie (np. „ACE 1v5”).
    ClipCaption,
}

/// Kolekcja klipów (album) w bibliotece — liczona z metadanych, bez kopiowania plików.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Album {
    /// Klipy z ostatnich 7 dni.
    Recent,
    /// Klipy większe niż 100 MB.
    Large,
    /// Klipy dłuższe niż 60 s.
    Long,
    /// Klipy oznaczone gwiazdką.
    Favorites,
    /// Klipy z linkiem do udostępnienia.
    Shared,
    /// Kosz — ostatnio usunięte klipy.
    Trash,
}

/// Widoczność klipów w bibliotece (filtr „Widoczność”).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Visibility {
    All,
    OnDevice,
    Shared,
}

impl Visibility {
    pub const fn title(self) -> &'static str {
        match self {
            Visibility::All => "Wszystkie",
            Visibility::OnDevice => "Na urządzeniu",
            Visibility::Shared => "Udostępnione",
        }
    }
}

/// Sortowanie biblioteki (filtr „Sortuj”).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    Newest,
    Oldest,
    Largest,
    Longest,
    Title,
}

impl Sort {
    pub const fn title(self) -> &'static str {
        match self {
            Sort::Newest => "Najnowsze",
            Sort::Oldest => "Najstarsze",
            Sort::Largest => "Największe",
            Sort::Longest => "Najdłuższe",
            Sort::Title => "Nazwa A–Z",
        }
    }
}

/// Otwarte rozwinięte menu filtra w bibliotece.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MenuKind {
    Games,
    Visibility,
    Sort,
}

impl Album {
    pub fn title(self) -> &'static str {
        match self {
            Album::Recent => "Ostatnie 7 dni",
            Album::Large => "Duże klipy",
            Album::Long => "Długie klipy",
            Album::Favorites => "Ulubione",
            Album::Shared => "Udostępnione",
            Album::Trash => "Ostatnio usunięte",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Album::Recent => "Wszystko nagrane w tym tygodniu",
            Album::Large => "Ponad 100 MB — dobre do posprzątania",
            Album::Long => "Ponad minuta — sesje i dłuższe fragmenty",
            Album::Favorites => "Klipy oznaczone gwiazdką",
            Album::Shared => "Mają gotowy link do wklejenia",
            Album::Trash => "Można je przywrócić do biblioteki",
        }
    }
}

/// Uchwyt timeline, który użytkownik przeciąga.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TrimHandle {
    Start,
    End,
}

/// Aktywna edycja: które pole, tekst i pozycja kursora (w znakach).
#[derive(Clone, Debug)]
pub struct Editing {
    pub field: Field,
    pub text: String,
    pub caret: usize,
}

#[derive(Clone, Debug)]
pub struct Hotspot {
    pub rect: Rect,
    pub action: Action,
    pub enabled: bool,
}

#[derive(Clone, Debug)]
pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub until: u64,
    /// Zapisany klip, który można od razu otworzyć albo przytnąć z paska.
    pub clip: Option<std::path::PathBuf>,
}

#[derive(Clone, Debug)]
pub enum UpdateUi {
    Idle,
    Checking,
    UpToDate,
    Available(Box<Release>),
    Downloading {
        done: u64,
        total: Option<u64>,
        release: Box<Release>,
    },
    Ready {
        path: std::path::PathBuf,
        release: Box<Release>,
    },
    Failed(String),
}

impl UpdateUi {
    pub fn is_busy(&self) -> bool {
        matches!(self, UpdateUi::Checking | UpdateUi::Downloading { .. })
    }
}

pub struct Options {
    /// Start bez pokazywania okna (autostart „cicho w tle”).
    pub start_hidden: bool,
    /// Tryb weryfikacji po buildzie: rysuje klatkę do pamięci i sprawdza UI.
    pub selftest: bool,
    /// Gdzie zapisać raport selftestu (CI czyta ten plik).
    pub report: Option<std::path::PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            start_hidden: false,
            selftest: false,
            report: None,
        }
    }
}

pub struct App {
    pub hwnd: Hwnd,
    pub settings: Settings,
    pub palette: Palette,
    pub fonts: Fonts,
    /// Bufor rysowania (bitmap w pamięci) — cała klatka powstaje poza ekranem,
    /// a na koniec idzie jeden `BitBlt`. Bez tego każdy element miga osobno.
    pub mem_dc: Hdc,
    pub mem_bitmap: win32::Hbitmap,
    pub mem_size: (i32, i32),
    mem_old: win32::Hgdiobj,
    /// Czas ostatniej klatki (ms) i licznik wolnych klatek — diagnostyka.
    pub frame_ms: f32,
    pub slow_frames: u64,
    /// Czy ostrzeżenie o enkoderze CPU zostało już zapisane w logu.
    pub encoder_warned: bool,
    pub last_slow_log: u64,
    /// Licznik klatek w bieżącej sekundzie — wykrywa „ciągłe przerysowywanie”.
    paint_count: u32,
    paint_window: u64,
    last_rate_log: u64,
    pub scale: f32,
    pub client: Rect,
    pub normal_rect: Rect,
    pub mouse: Point,
    pub hotspots: Vec<Hotspot>,
    pub hover: Vec<(Action, f32)>,
    pub hovered: Option<Action>,
    pub pressed: Option<Action>,
    pub page: Page,
    pub bus: Arc<Bus>,
    pub snapshot: Snapshot,
    pub provider: String,
    pub logs: Vec<String>,
    pub log_error: Option<String>,
    pub log_scroll: f32,
    pub scroll: f32,
    /// Maksymalny przewijalny zakres dla bieżącej strony (ustawiany przy rysowaniu).
    pub scroll_max: f32,
    pub update: UpdateUi,
    pub update_checked: Option<String>,
    pub toast: Option<Toast>,
    /// Ostatni link do udostępnienia (widoczny w Ustawieniach i Klipach).
    pub last_link: Option<String>,
    /// Indeks klipu otwartego na stronie szczegółów.
    pub selected_clip: Option<usize>,
    /// Miniatury JPEG (cache z dekodowaniem GDI+).
    pub thumbnails: super::image::Thumbnails,
    /// Zakres przycinania na karcie klipu (sekundy).
    pub trim_from: f64,
    pub trim_to: f64,
    /// Prędkość zapisywanego wycinka (0,5 = spowolnij, 2 = przyspiesz).
    pub trim_speed: f64,
    /// Dokładne cięcie (re-kodowanie) zamiast szybkiego `-c copy`.
    pub trim_precise: bool,
    /// Które ścieżki dźwięku zostawić w wycinku.
    pub trim_audio: crate::share::AudioMode,
    /// Głośność wycinka w procentach (100 = bez zmian).
    pub trim_volume: u32,
    /// Opcjonalny napis na klipie (np. „ACE 1v5”).
    pub clip_caption: String,
    /// Napis u góry zamiast u dołu.
    pub caption_top: bool,
    /// Filtr biblioteki (wpisany w polu szukania).
    pub search: String,
    /// Aktywnie edytowane pole tekstowe (jeśli jakieś).
    pub editing: Option<Editing>,
    /// Wybrana kolekcja (album) zawężająca bibliotekę.
    pub album: Option<Album>,
    /// Filtr gry (None = wszystkie gry).
    pub game_filter: Option<String>,
    /// Filtr widoczności.
    pub visibility: Visibility,
    /// Sortowanie biblioteki.
    pub sort: Sort,
    /// Otwarte menu filtra (None = zamknięte).
    pub popup: Option<MenuKind>,
    /// Położenie przycisków filtrów (menu rozwija się pod nimi).
    pub menu_anchors: [Rect; 3],
    /// Sekcja na stronie Ustawienia (0 = Nagrywanie, 1 = Aplikacja, …).
    pub settings_section: usize,
    /// Trwały problem pokazywany na stronie Start (brak FFmpeg, martwy silnik…).
    pub problem: Option<String>,
    /// Trwa próba startu bufora — blokuje podwójne kliknięcia.
    pub engine_starting: bool,
    /// Który uchwyt timeline jest właśnie przeciągany.
    pub dragging_trim: Option<TrimHandle>,
    /// Prostokąt osi czasu z ostatniej klatki — z niego liczymy czas z pozycji myszy.
    pub trim_range: Rect,
    /// Stan odtwarzacza w oknie (klatki z FFmpeg przez Bus).
    pub player_playing: bool,
    pub player_loop: bool,
    pub player_position: f64,
    pub player_duration: f64,
    pub player_generation: u64,
    pub player_path: Option<PathBuf>,
    pub player_frame: Option<super::player::Frame>,
    pub player_child: Option<Child>,
    /// Kreator pierwszego uruchomienia: krok (0..2) i wybory użytkownika.
    pub onboarding_step: u8,
    pub onboard_hotkey: String,
    pub onboard_buffer: f64,
    pub onboard_quality: u32,
    pub tray: Tray,
    pub anim_enabled: bool,
    pub animating: bool,
    pub last_tick: u64,
    pub quitting: bool,
    pub hidden: bool,
    pub selftest: bool,
    pub started: bool,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|delta| delta.as_millis() as u64)
        .unwrap_or(0)
}

pub fn now_secs() -> u64 {
    now_ms() / 1000
}

/// Tekst ISO 8601 dla UI (UTC, bez zależności).
pub fn time_text(unix_secs: u64) -> String {
    crate::logging::timestamp(unix_secs)
}

pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub fn human_ms(ms: u64) -> String {
    let seconds = ms as f64 / 1000.0;
    if seconds >= 60.0 {
        format!("{:.0} min {:.0} s", (seconds / 60.0).floor(), seconds % 60.0)
    } else {
        format!("{seconds:.1} s")
    }
}

impl App {
    pub fn new(bus: Arc<Bus>, options: &Options) -> App {
        let (settings, warnings) = Settings::load();
        let mut app = App {
            hwnd: ptr::null_mut(),
            palette: theme::palette(settings.theme),
            settings,
            fonts: Fonts::create(1.0),
            mem_dc: ptr::null_mut(),
            mem_bitmap: ptr::null_mut(),
            mem_size: (0, 0),
            mem_old: std::ptr::null_mut(),
            frame_ms: 0.0,
            slow_frames: 0,
            encoder_warned: false,
            last_slow_log: 0,
            paint_count: 0,
            paint_window: 0,
            last_rate_log: 0,
            scale: 1.0,
            client: Rect::new(0, 0, 1180, 760),
            normal_rect: Rect::new(0, 0, 1180, 760),
            mouse: Point::default(),
            hotspots: Vec::new(),
            hover: Vec::new(),
            hovered: None,
            pressed: None,
            page: Page::Home,
            bus,
            snapshot: Snapshot::default(),
            provider: String::new(),
            logs: Vec::new(),
            log_error: None,
            log_scroll: 0.0,
            scroll: 0.0,
            scroll_max: 0.0,
            update: UpdateUi::Idle,
            update_checked: None,
            toast: None,
            last_link: None,
            selected_clip: None,
            thumbnails: super::image::Thumbnails::new(),
            trim_from: 0.0,
            trim_to: 15.0,
            trim_speed: 1.0,
            trim_precise: true,
            trim_audio: crate::share::AudioMode::All,
            trim_volume: 100,
            clip_caption: String::new(),
            caption_top: false,
            search: String::new(),
            editing: None,
            album: None,
            game_filter: None,
            visibility: Visibility::All,
            sort: Sort::Newest,
            popup: None,
            menu_anchors: [Rect::new(0, 0, 0, 0); 3],
            settings_section: 0,
            problem: None,
            engine_starting: false,
            dragging_trim: None,
            trim_range: Rect::default(),
            player_playing: false,
            player_loop: false,
            player_position: 0.0,
            player_duration: 0.0,
            player_generation: 0,
            player_path: None,
            player_frame: None,
            player_child: None,
            onboarding_step: 0,
            onboard_hotkey: String::from("F8"),
            onboard_buffer: 30.0,
            onboard_quality: 21,
            tray: Tray::new(),
            anim_enabled: win32::system_allows_animations(),
            animating: false,
            last_tick: now_ms(),
            quitting: false,
            hidden: false,
            selftest: options.selftest,
            started: false,
        };
        for warning in warnings {
            app.set_toast(warning, ToastKind::Error);
        }
        // Strona szczegółów klipu nie wraca po restarcie (nie ma wybranego klipu).
        app.page = Page::from_key(&app.settings.selected_page)
            .filter(|page| *page != Page::Clip)
            .unwrap_or(Page::Home);
        app
    }

    /// Zwalnia bitmapę bufora rysowania.
    pub fn drop_back_buffer(&mut self) {
        unsafe {
            if !self.mem_dc.is_null() && !self.mem_old.is_null() {
                // Najpierw odczepiamy bitmapę od DC, inaczej DeleteObject ją pominie.
                win32::SelectObject(self.mem_dc, self.mem_old);
                self.mem_old = std::ptr::null_mut();
            }
            if !self.mem_bitmap.is_null() {
                win32::DeleteObject(self.mem_bitmap as win32::Hgdiobj);
                self.mem_bitmap = std::ptr::null_mut();
            }
            if !self.mem_dc.is_null() {
                win32::DeleteDC(self.mem_dc);
                self.mem_dc = std::ptr::null_mut();
            }
            self.mem_size = (0, 0);
        }
    }

    /// Kontekst rysowania w pamięci dla klatki o rozmiarze `rect`.
    /// `None` = nie udało się, rysujemy wprost na ekran.
    fn back_buffer(&mut self, screen: Hdc, rect: Rect) -> Option<Hdc> {
        if rect.width() <= 0 || rect.height() <= 0 {
            return None;
        }
        if self.mem_dc.is_null() || self.mem_size != (rect.width(), rect.height()) {
            self.drop_back_buffer();
            unsafe {
                let mem = win32::CreateCompatibleDC(screen);
                if mem.is_null() {
                    return None;
                }
                let bitmap = win32::CreateCompatibleBitmap(screen, rect.width(), rect.height());
                if bitmap.is_null() {
                    win32::DeleteDC(mem);
                    return None;
                }
                let old = win32::SelectObject(mem, bitmap as win32::Hgdiobj);
                self.mem_old = old;
                self.mem_dc = mem;
                self.mem_bitmap = bitmap;
                self.mem_size = (rect.width(), rect.height());
            }
        }
        Some(self.mem_dc)
    }

    // ------------------------------------------------------------- cykl życia

    /// Wywoływane po `CreateWindowExW`, gdy okno i kontekst urządzenia istnieją.
    pub fn attach(&mut self, hwnd: Hwnd, options: &Options) {
        self.hwnd = hwnd;
        self.scale = win32::dpi_scale(hwnd);
        self.fonts.destroy();
        self.fonts = Fonts::create(self.scale);

        win32::apply_window_icon(hwnd);
        let dark = !self.palette.light;
        win32::set_dark_frame(hwnd, dark);
        win32::set_border_color(hwnd, self.palette.border);

        self.bus.attach(hwnd);
        crate::logging::log_info(
            "ui",
            &format!(
                "start aplikacji {} (motyw: {}, skala: {:.2})",
                env!("CARGO_PKG_VERSION"),
                self.settings.theme.as_str(),
                self.scale
            ),
        );

        // Ikona w zasobniku: dodawana od razu, żeby program działał w tle.
        let icon = win32::app_icon(16);
        if !self.tray.add(hwnd, "Kliper — bufor powtórki", icon) {
            crate::logging::log_warn("ui", "nie udało się dodać ikony do zasobnika");
        }

        // Rozmiar i pozycja okna: zawsze widoczne na aktualnym monitorze.
        let work = win32::work_area(hwnd);
        let restored = self.settings.window.clamped(work);
        self.normal_rect = restored.rect();
        unsafe {
            win32::SetWindowPos(
                hwnd,
                ptr::null_mut(),
                restored.x,
                restored.y,
                restored.width,
                restored.height,
                win32::SWP_NOZORDER | win32::SWP_NOACTIVATE,
            );
        }
        let mut client = Rect::default();
        unsafe {
            win32::GetClientRect(hwnd, &mut client);
        }
        self.client = client;

        self.refresh_all();
        if self.settings.auto_check_updates {
            let due = self.settings.last_check_unix == 0
                || now_secs().saturating_sub(self.settings.last_check_unix) > 24 * 3600;
            if due {
                self.request_update_check();
            }
        }

        let show = !options.start_hidden && !self.settings.start_minimized && !options.selftest;
        if show {
            unsafe {
                if restored.maximized {
                    win32::ShowWindow(hwnd, win32::SW_SHOWMAXIMIZED);
                } else {
                    win32::ShowWindow(hwnd, win32::SW_SHOW);
                }
                win32::UpdateWindow(hwnd);
                win32::SetForegroundWindow(hwnd);
            }
            self.hidden = false;
        } else {
            self.hidden = true;
        }
        self.started = true;
    }

    pub fn refresh_all(&mut self) {
        task::refresh(&self.bus);
        task::refresh_provider(&self.bus);
        task::refresh_logs(&self.bus);
        // Od razu sprawdzamy środowisko (FFmpeg), żeby problem był widoczny
        // przed pierwszym kliknięciem „Uruchom bufor”.
        task::check_environment(&self.bus);
    }

    /// Pokazuje okno (z zasobnika) i przywraca poprzedni stan.
    pub fn show_window(&mut self) {
        if self.hwnd.is_null() {
            return;
        }
        unsafe {
            win32::ShowWindow(self.hwnd, win32::SW_RESTORE);
            win32::SetForegroundWindow(self.hwnd);
            win32::UpdateWindow(self.hwnd);
        }
        self.hidden = false;
    }

    pub fn hide_to_tray(&mut self) {
        if self.hwnd.is_null() {
            return;
        }
        unsafe {
            win32::ShowWindow(self.hwnd, win32::SW_HIDE);
        }
        self.hidden = true;
        crate::logging::log_info("ui", "okno ukryte w zasobniku");
    }

    /// Minimalizacja: do zasobnika albo klasycznie, zależnie od ustawień.
    pub fn minimize(&mut self) {
        if self.settings.minimize_to_tray {
            self.hide_to_tray();
        } else if !self.hwnd.is_null() {
            unsafe {
                win32::ShowWindow(self.hwnd, win32::SW_MINIMIZE);
            }
        }
    }

    /// Zamknięcie okna: ukrycie w zasobniku albo pełne wyjście.
    pub fn close_or_hide(&mut self) {
        if self.settings.close_to_tray && !self.quitting {
            self.hide_to_tray();
            self.set_toast(
                "Kliper działa w tle — ikona w zasobniku obok zegara.",
                ToastKind::Info,
            );
        } else {
            self.quit();
        }
    }

    pub fn quit(&mut self) {
        self.quitting = true;
        self.drop_back_buffer();
        unsafe {
            if !self.hwnd.is_null() {
                win32::DestroyWindow(self.hwnd);
            }
        }
    }

    pub fn set_toast(&mut self, text: impl Into<String>, kind: ToastKind) {
        self.set_clip_toast(text, kind, None);
    }

    /// Powiadomienie z przyciskami „Otwórz / Przytnij” dla nowego klipu.
    pub fn set_clip_toast(
        &mut self,
        text: impl Into<String>,
        kind: ToastKind,
        clip: Option<std::path::PathBuf>,
    ) {
        let text = text.into();
        match kind {
            ToastKind::Error => crate::logging::log_error("ui", &text),
            ToastKind::Success => crate::logging::log_info("ui", &text),
            ToastKind::Info => crate::logging::log_info("ui", &text),
        }
        let seconds = if clip.is_some() { 10 } else { 6 };
        self.toast = Some(Toast {
            text,
            kind,
            until: now_secs() + seconds,
            clip,
        });
        self.invalidate();
    }

    pub fn invalidate(&self) {
        if !self.hwnd.is_null() {
            unsafe {
                win32::InvalidateRect(self.hwnd, ptr::null(), 0);
            }
        }
    }

    pub fn set_page(&mut self, page: Page) {
        if self.page == page {
            return;
        }
        if page != Page::Clip {
            self.stop_player();
        }
        self.page = page;
        self.settings.selected_page = page.key().to_string();
        self.scroll = 0.0;
        self.scroll_max = 0.0;
        self.pressed = None;
        self.hovered = None;
        if page == Page::Logs {
            task::refresh_logs(&self.bus);
        }
        if page == Page::Clips || page == Page::Home {
            task::refresh(&self.bus);
        }
        self.invalidate();
    }

    pub fn request_update_check(&mut self) {
        if self.update.is_busy() {
            return;
        }
        self.update = UpdateUi::Checking;
        self.settings.last_check_unix = now_secs();
        self.save_settings();
        task::check_updates(&self.bus, self.settings.update_source.clone());
        self.invalidate();
    }

    pub fn save_settings(&mut self) {
        if let Err(error) = self.settings.save() {
            crate::logging::log_error("settings", &error);
            self.set_toast(format!("Nie udało się zapisać ustawień: {error}"), ToastKind::Error);
        }
    }

    /// Podmienia pliki w tle (bez instalatora) albo uruchamia starszy instalator.
    fn finish_update(&mut self, path: &std::path::Path) {
        let result = if path
            .file_name()
            .and_then(|name| name.to_str())
            .map(|name| name.eq_ignore_ascii_case("medal-desktop.exe"))
            .unwrap_or(false)
        {
            task::apply_update_silently(path)
        } else {
            task::run_installer(path)
        };
        match result {
            Ok(()) => {
                crate::logging::log_info("update", "zastosowano pobraną aktualizację");
                self.set_toast(
                    "Aktualizacja gotowa — restartuję Kliper…",
                    ToastKind::Success,
                );
                self.quit();
            }
            Err(error) => self.set_toast(error, ToastKind::Error),
        }
    }

    // ------------------------------------------------------------ odtwarzacz

    /// Zatrzymuje odtwarzanie i zabija proces dekodujący (bez czekania w UI).
    pub fn stop_player(&mut self) {
        if let Some(mut child) = self.player_child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.player_playing = false;
        self.player_generation = self.player_generation.wrapping_add(1);
        self.player_frame = None;
        self.player_position = 0.0;
        self.player_path = None;
    }

    /// Uruchamia odtwarzanie klipu w podglądzie od `from` sekund.
    pub fn start_player(&mut self, path: PathBuf, from: f64, duration: f64) {
        self.stop_player();
        let (_, loaded) = task::load_config();
        let cfg = loaded.unwrap_or_default();
        let ff = match crate::ffmpeg::Ffmpeg::detect(&cfg) {
            Ok(ff) => ff,
            Err(error) => {
                self.set_toast(
                    format!("Nie mogę odtworzyć klipu: {error}"),
                    ToastKind::Error,
                );
                return;
            }
        };
        let mut child = match std::process::Command::new(&ff.path)
            .args(super::player::decode_args(&path, from))
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(error) => {
                self.set_toast(
                    format!("Nie mogę uruchomić odtwarzania: {error}"),
                    ToastKind::Error,
                );
                return;
            }
        };
        task::play_stream(
            &self.bus,
            path.clone(),
            from,
            self.player_generation,
            child.stdout.take(),
        );
        self.player_playing = true;
        self.player_path = Some(path);
        self.player_position = from.max(0.0);
        self.player_duration = duration.max(0.1);
        self.player_child = Some(child);
    }

    /// Przełącza odtwarzanie dla aktualnie otwartego klipu.
    fn toggle_play(&mut self, index: usize) {
        let Some(clip) = self.snapshot.clips.get(index).cloned() else {
            return;
        };
        if self.player_playing {
            self.stop_player();
            self.player_duration = clip.seconds.max(0.1);
        } else {
            let from = if self.player_position >= clip.seconds - 0.2 {
                0.0
            } else {
                self.player_position
            };
            self.start_player(clip.path, from, clip.seconds);
        }
        self.invalidate();
    }

    /// Przewija odtwarzanie do `ratio` (0..1) długości klipu.
    fn seek_player(&mut self, index: usize, ratio: f64) {
        let Some(clip) = self.snapshot.clips.get(index).cloned() else {
            return;
        };
        let was_playing = self.player_playing;
        let target = (ratio.clamp(0.0, 0.99) * clip.seconds.max(0.1)).max(0.0);
        self.stop_player();
        self.player_position = target;
        self.player_duration = clip.seconds.max(0.1);
        if was_playing {
            self.start_player(clip.path, target, clip.seconds);
        }
        self.invalidate();
    }

    // ------------------------------------------------------------ dyspozycje

    /// Zapis klipu z bufora: `None` = długość z ustawień, `Some(s)` = szybki zapis `s` sekund.
    fn save_clip_now(&mut self, seconds: Option<f64>) {
        if !self.snapshot.running {
            self.set_toast(
                "Bufor nie działa — najpierw uruchom go przyciskiem „Uruchom bufor”.",
                ToastKind::Error,
            );
        } else {
            task::save_clip_seconds(&self.bus, seconds);
            self.set_toast("Zapisuję klip…", ToastKind::Info);
        }
    }

    pub fn dispatch(&mut self, action: Action) {
        match action {
            Action::ShowWindow => self.show_window(),
            Action::Quit => self.quit(),
            Action::Nav(page) => self.set_page(page),
            Action::Minimize => self.minimize(),
            Action::Maximize => {
                if !self.hwnd.is_null() {
                    unsafe {
                        let cmd = if win32::IsZoomed(self.hwnd) != 0 {
                            win32::SC_RESTORE
                        } else {
                            win32::SC_MAXIMIZE
                        };
                        win32::SendMessageW(self.hwnd, win32::WM_SYSCOMMAND, cmd, 0);
                    }
                }
            }
            Action::Close => self.close_or_hide(),
            Action::Save => self.save_clip_now(None),
            Action::SaveSeconds(seconds) => self.save_clip_now(Some(seconds)),
            Action::StartEngine => {
                // Jedno kliknięcie = jedna próba. Bez tej blokady szybkie
                // klikanie tworzyło kilka procesów `medal run` naraz.
                if self.engine_starting || self.snapshot.running {
                    self.set_toast(
                        "Bufor już startuje — czekam na odpowiedź silnika…",
                        ToastKind::Info,
                    );
                    return;
                }
                // Brak FFmpeg: zamiast komunikatu „nie da się” naprawiamy to
                // od razu — pobieramy FFmpeg i po instalacji startujemy bufor.
                let missing_ffmpeg = self
                    .problem
                    .as_deref()
                    .map(|text| text.contains("FFmpeg"))
                    .unwrap_or(false)
                    && crate::ffmpeg::discover().is_none();
                if missing_ffmpeg {
                    self.engine_starting = true;
                    task::fetch_ffmpeg(&self.bus);
                    self.set_toast(
                        "Nie ma FFmpeg — pobieram go teraz (ok. 100 MB) i uruchomię bufor.",
                        ToastKind::Info,
                    );
                    return;
                }
                self.engine_starting = true;
                task::start_engine(&self.bus);
                self.set_toast("Uruchamiam bufor powtórki…", ToastKind::Info);
                self.invalidate();
            }
            Action::FixFfmpeg => {
                task::fetch_ffmpeg(&self.bus);
                self.set_toast(
                    "Pobieram FFmpeg z GitHuba — to jednorazowe ok. 100 MB.",
                    ToastKind::Info,
                );
            }
            Action::FixFfmpegWinget => {
                task::install_ffmpeg(&self.bus);
                self.set_toast("Instaluję FFmpeg przez winget…", ToastKind::Info);
            }
            Action::OpenFfmpegGuide => {
                win32::open_url("https://ffmpeg.org/download.html");
            }
            Action::DismissProblem => self.problem = None,
            Action::StopEngine => {
                task::stop_engine(&self.bus);
                self.set_toast("Zatrzymuję bufor…", ToastKind::Info);
            }
            Action::Refresh => {
                self.refresh_all();
                self.set_toast("Odświeżam stan…", ToastKind::Info);
            }
            Action::Theme(mode) => self.apply_theme(mode),
            Action::CycleTheme => {
                let next = self.settings.theme.next();
                self.apply_theme(next);
            }
            Action::ToggleMinimizeToTray => {
                self.settings.minimize_to_tray = !self.settings.minimize_to_tray;
                self.save_settings();
                self.invalidate();
            }
            Action::ToggleCloseToTray => {
                self.settings.close_to_tray = !self.settings.close_to_tray;
                self.save_settings();
                self.invalidate();
            }
            Action::ToggleStartMinimized => {
                self.settings.start_minimized = !self.settings.start_minimized;
                self.save_settings();
                self.invalidate();
            }
            Action::ToggleAutoUpdate => {
                self.settings.auto_check_updates = !self.settings.auto_check_updates;
                self.save_settings();
                self.invalidate();
            }
            Action::CheckUpdates => self.request_update_check(),
            Action::DownloadUpdate => {
                if let UpdateUi::Available(release) = &self.update {
                    let release = release.clone();
                    self.update = UpdateUi::Downloading {
                        done: 0,
                        total: release.size,
                        release: Box::new(release.clone()),
                    };
                    task::download_update(&self.bus, *release);
                    self.invalidate();
                }
            }
            Action::InstallUpdate => {
                if let UpdateUi::Ready { path, .. } = &self.update {
                    let path = path.clone();
                    self.finish_update(&path);
                }
            }
            Action::OpenRelease => {
                let url = match &self.update {
                    UpdateUi::Available(release) => release.page_url.clone(),
                    UpdateUi::Downloading { release, .. } => release.page_url.clone(),
                    UpdateUi::Ready { release, .. } => release.page_url.clone(),
                    _ => None,
                };
                if let Some(url) = url {
                    win32::open_url(&url);
                }
            }
            Action::OpenLogFile => {
                let path = paths::log_file();
                if path.exists() {
                    win32::open_path(&path);
                } else {
                    self.set_toast("Plik logu jest jeszcze pusty.", ToastKind::Info);
                }
            }
            Action::OpenLogFolder => {
                let dir = paths::logs_dir();
                let _ = std::fs::create_dir_all(&dir);
                win32::open_path(&dir);
            }
            Action::OpenConfigFile => {
                let path = paths::settings_file();
                if !path.exists() {
                    self.save_settings();
                }
                win32::open_path(&path);
            }
            Action::OpenConfigFolder => {
                let dir = paths::config_dir();
                let _ = std::fs::create_dir_all(&dir);
                win32::open_path(&dir);
            }
            Action::OpenClipsFolder => {
                let dir = self.snapshot.output_dir.clone();
                let _ = std::fs::create_dir_all(&dir);
                win32::open_path(&dir);
            }
            Action::OpenClip(index) => {
                if let Some(clip) = self.snapshot.clips.get(index) {
                    let path = clip.path.clone();
                    if path.exists() {
                        win32::open_path(&path);
                    } else {
                        self.set_toast("Ten klip już nie istnieje.", ToastKind::Error);
                    }
                }
            }
            Action::RevealClip(index) => {
                if let Some(clip) = self.snapshot.clips.get(index) {
                    let dir = clip
                        .path
                        .parent()
                        .map(|parent| parent.to_path_buf())
                        .unwrap_or_else(|| self.snapshot.output_dir.clone());
                    win32::open_path(&dir);
                }
            }
            Action::ShareClip(index) => {
                if let Some(clip) = self.snapshot.clips.get(index) {
                    let path = clip.path.clone();
                    task::share_clip(&self.bus, path);
                    self.set_toast(
                        "Wysyłam klip do chmury — link pojawi się w schowku.",
                        ToastKind::Info,
                    );
                }
            }
            Action::OpenClipDetail(index) => {
                if index < self.snapshot.clips.len() {
                    self.stop_player();
                    self.selected_clip = Some(index);
                    self.page = Page::Clip;
                    self.scroll = 0.0;
                    self.trim_speed = 1.0;
                    self.trim_audio = crate::share::AudioMode::All;
                    self.trim_volume = 100;
                    self.clip_caption.clear();
                    self.caption_top = false;
                    let clip = &self.snapshot.clips[index];
                    task::storyboard_clip(&self.bus, clip.path.clone(), clip.seconds);
                    self.invalidate();
                }
            }
            Action::BackToClips => {
                self.page = Page::Clips;
                self.scroll = 0.0;
                self.invalidate();
            }
            Action::SetTrim(seconds) => {
                let duration = self
                    .selected_clip
                    .and_then(|index| self.snapshot.clips.get(index))
                    .map(|clip| clip.seconds)
                    .unwrap_or(0.0);
                self.trim_from = 0.0;
                self.trim_to = if duration > 0.0 {
                    seconds.min(duration)
                } else {
                    seconds
                };
                self.invalidate();
            }
            Action::TrimClip(index) => {
                if let Some(clip) = self.snapshot.clips.get(index) {
                    let path = clip.path.clone();
                    let (from, to) = (self.trim_from, self.trim_to);
                    if to <= from + 0.2 {
                        self.set_toast("Zakres przycinania jest pusty.", ToastKind::Error);
                    } else {
                        let opts = crate::share::TrimOptions {
                            precise: self.trim_precise,
                            audio: self.trim_audio,
                            volume_pct: self.trim_volume,
                            caption: self.clip_caption.clone(),
                            caption_top: self.caption_top,
                        };
                        let speed = self.trim_speed;
                        let mode = if (speed - 1.0).abs() > 0.01 {
                            format!("prędkość {:.1}×", speed)
                        } else if opts.precise {
                            String::from("dokładnie")
                        } else {
                            String::from("szybko")
                        };
                        task::trim_clip(
                            &self.bus, path, clip.seconds, from, to, String::new(), opts, speed, false,
                        );
                        self.set_toast(
                            format!("Przycinam klip ({mode}): {:.1} s – {:.1} s…", from, to),
                            ToastKind::Info,
                        );
                    }
                }
            }
            Action::CutMiddle(index) => {
                if let Some(clip) = self.snapshot.clips.get(index) {
                    let path = clip.path.clone();
                    let (from, to) = (self.trim_from, self.trim_to);
                    if to <= from + 0.2 {
                        self.set_toast("Zaznacz fragment do usunięcia.", ToastKind::Error);
                    } else {
                        let opts = crate::share::TrimOptions {
                            precise: true,
                            audio: self.trim_audio,
                            volume_pct: self.trim_volume,
                            caption: self.clip_caption.clone(),
                            caption_top: self.caption_top,
                        };
                        task::trim_clip(
                            &self.bus, path, clip.seconds, from, to, String::new(), opts, 1.0, true,
                        );
                        self.set_toast(
                            format!("Usuwam środek {:.1} s – {:.1} s i sklejam klip…", from, to),
                            ToastKind::Info,
                        );
                    }
                }
            }
            Action::SetTrimSpeed(speed) => {
                self.trim_speed = speed;
                self.invalidate();
            }
            Action::ToggleTrimPrecise => {
                self.trim_precise = !self.trim_precise;
            }
            Action::SetTrimAudio(mode) => {
                self.trim_audio = mode;
                self.invalidate();
            }
            Action::SetTrimVolume(pct) => {
                self.trim_volume = pct;
                self.invalidate();
            }
            Action::ToggleCaptionTop => {
                self.caption_top = !self.caption_top;
                self.invalidate();
            }
            Action::TrimHandleStart => self.update_trim_from_cursor(TrimHandle::Start),
            Action::TrimHandleEnd => self.update_trim_from_cursor(TrimHandle::End),
            Action::TogglePlay => {
                if let Some(index) = self.selected_clip {
                    self.toggle_play(index);
                }
            }
            Action::TogglePlayerLoop => {
                self.player_loop = !self.player_loop;
                self.invalidate();
            }
            Action::PlayerSeek(ratio) => {
                if let Some(index) = self.selected_clip {
                    self.seek_player(index, ratio);
                }
            }
            Action::GifClip(index) => {
                if let Some(clip) = self.snapshot.clips.get(index) {
                    let path = clip.path.clone();
                    let (from, to) = (self.trim_from, self.trim_to);
                    if to <= from + 0.2 {
                        self.set_toast("Zakres przycinania jest pusty.", ToastKind::Error);
                    } else {
                        task::export_gif(&self.bus, path, from, to);
                        self.set_toast(
                            format!("Robię GIF z zakresu {from:.1} s – {to:.1} s…"),
                            ToastKind::Info,
                        );
                    }
                }
            }
            Action::PosterClip(index) => {
                if let Some(clip) = self.snapshot.clips.get(index) {
                    let path = clip.path.clone();
                    let at = self.trim_from;
                    task::set_poster(&self.bus, path, at);
                    self.set_toast(
                        format!("Ustawiam okładkę z klatki {at:.1} s…"),
                        ToastKind::Info,
                    );
                }
            }
            Action::DeleteClip(index) => {
                if let Some(clip) = self.snapshot.clips.get(index) {
                    let path = clip.path.clone();
                    let text = win32::wide("Przenieść klip do „Ostatnio usunięte”? Można go przywrócić.");
                    let caption = win32::wide("Usuwanie klipu");
                    let answer = unsafe {
                        win32::MessageBoxW(
                            self.hwnd,
                            text.as_ptr(),
                            caption.as_ptr(),
                            win32::MB_YESNO | win32::MB_ICONQUESTION,
                        )
                    };
                    if answer == win32::IDYES {
                        let cfg = self.snapshot.engine.clone();
                        match crate::share::trash_clip(&cfg, &path) {
                            Ok(_) => {
                                self.selected_clip = None;
                                self.page = Page::Clips;
                                self.set_toast(
                                    "Klip przeniesiony do „Ostatnio usunięte”.",
                                    ToastKind::Success,
                                );
                                task::refresh(&self.bus);
                            }
                            Err(error) => self.set_toast(error, ToastKind::Error),
                        }
                    }
                }
            }
            Action::ToggleMenu(kind) => {
                self.popup = if self.popup == Some(kind) {
                    None
                } else {
                    Some(kind)
                };
                self.invalidate();
            }
            Action::CloseMenu => {
                if self.popup.is_some() {
                    self.popup = None;
                    self.invalidate();
                }
            }
            Action::SetGameFilter(game) => {
                self.game_filter = game;
                self.popup = None;
                self.scroll = 0.0;
                self.invalidate();
            }
            Action::SetVisibility(visibility) => {
                self.visibility = visibility;
                self.popup = None;
                self.scroll = 0.0;
                self.invalidate();
            }
            Action::SetSort(sort) => {
                self.sort = sort;
                self.popup = None;
                self.scroll = 0.0;
                self.invalidate();
            }
            Action::ClearFilters => {
                self.album = None;
                self.game_filter = None;
                self.visibility = Visibility::All;
                self.sort = Sort::Newest;
                self.search.clear();
                self.popup = None;
                self.scroll = 0.0;
                self.invalidate();
            }
            Action::ToggleFavorite(index) => {
                if let Some(clip) = self.snapshot.clips.get(index) {
                    let (path, favorite) = (clip.path.clone(), clip.favorite);
                    match crate::share::set_favorite(&path, !favorite) {
                        Ok(()) => {
                            let text = if favorite {
                                "Usunięto z ulubionych."
                            } else {
                                "Dodano do ulubionych."
                            };
                            self.set_toast(text, ToastKind::Success);
                            task::refresh(&self.bus);
                        }
                        Err(error) => self.set_toast(error, ToastKind::Error),
                    }
                }
            }
            Action::RestoreClip(index) => {
                if let Some(clip) = self.snapshot.trash.get(index) {
                    let path = clip.path.clone();
                    match crate::share::restore_clip(&self.snapshot.engine, &path) {
                        Ok(_) => {
                            self.set_toast("Klip przywrócony do biblioteki.", ToastKind::Success);
                            task::refresh(&self.bus);
                        }
                        Err(error) => self.set_toast(error, ToastKind::Error),
                    }
                }
            }
            Action::UnshareClip(index) => {
                if let Some(clip) = self.snapshot.clips.get(index) {
                    let path = clip.path.clone();
                    match crate::upload::forget_link(&path) {
                        Ok(()) => {
                            self.set_toast(
                                "Link udostępnienia wycofano — klip znowu jest na urządzeniu.",
                                ToastKind::Success,
                            );
                            task::refresh(&self.bus);
                        }
                        Err(error) => self.set_toast(error, ToastKind::Error),
                    }
                }
            }
            Action::CopyShareLink(index) => {
                if let Some(clip) = self.snapshot.clips.get(index) {
                    if let Some(link) = self.link_for(&clip.path) {
                        win32::set_clipboard_text(self.hwnd, &link);
                        self.set_toast("Link udostępnienia wklejony do schowka.", ToastKind::Success);
                    } else {
                        self.set_toast(
                            "Klip nie ma linku — najpierw go udostępnij.",
                            ToastKind::Info,
                        );
                    }
                }
            }
            Action::PrevClip => self.step_clip(-1),
            Action::NextClip => self.step_clip(1),
            Action::Noop => {}
            Action::Edit(field) => {
                let current = match field {
                    Field::Search => self.search.clone(),
                    Field::Hotkey => self.snapshot.engine.hotkey.clone(),
                    Field::UploadUrl => self.snapshot.engine.upload_url.clone(),
                    Field::UploadKey => self.snapshot.engine.upload_key.clone(),
                    Field::UploadBucket => self.snapshot.engine.upload_bucket.clone(),
                    Field::AutoClipLog => self.snapshot.engine.auto_clip_log.clone(),
                    Field::ClipCaption => self.clip_caption.clone(),
                };
                let caret = current.chars().count();
                self.editing = Some(Editing {
                    field,
                    text: current,
                    caret,
                });
                self.invalidate();
            }
            Action::SubmitEdit => self.finish_edit(),
            Action::OpenEngineLog => {
                let path = crate::paths::logs_dir().join("medal-engine.log");
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if !path.exists() {
                    let _ = std::fs::write(
                        &path,
                        "Log silnika jest pusty — bufor jeszcze nie był uruchamiany.\n",
                    );
                }
                win32::open_path(&path);
                self.set_toast(
                    format!("Otwieram log silnika: {}", path.display()),
                    ToastKind::Info,
                );
            }
            Action::OpenAlbum(album) => {
                self.album = Some(album);
                self.search.clear();
                self.page = Page::Clips;
                self.invalidate();
            }
            Action::ClearAlbum => {
                self.album = None;
                self.invalidate();
            }
            Action::SettingsSection(index) => {
                if index < 4 && self.settings_section != index {
                    self.settings_section = index;
                    self.invalidate();
                }
            }
            Action::ClearSearch => {
                self.search.clear();
                if matches!(self.editing.as_ref().map(|edit| edit.field), Some(Field::Search)) {
                    self.editing = None;
                }
                self.invalidate();
            }
            Action::ToggleGameDetect => {
                let enabled = !self.snapshot.engine.game_detect;
                match task::edit_engine_config(|cfg| cfg.game_detect = enabled) {
                    Ok(cfg) => {
                        self.snapshot.engine = cfg;
                        self.set_toast(
                            if enabled {
                                "Nazwa klipu będzie brana z okna gry."
                            } else {
                                "Nazwa klipu będzie z daty i godziny."
                            },
                            ToastKind::Success,
                        );
                        task::refresh(&self.bus);
                    }
                    Err(error) => self.set_toast(error, ToastKind::Error),
                }
            }
            Action::ToggleAutoClip => {
                let enabled = !self.snapshot.engine.auto_clip_enabled;
                match task::edit_engine_config(|cfg| cfg.auto_clip_enabled = enabled) {
                    Ok(cfg) => {
                        self.snapshot.engine = cfg;
                        let hint = if enabled {
                            if self.snapshot.running {
                                "Auto-klip włączony — zacznie działać po restarcie bufora."
                            } else {
                                "Auto-klip włączony — uruchom bufor, by zaczął obserwować log gry."
                            }
                        } else {
                            "Auto-klip wyłączony."
                        };
                        self.set_toast(hint, ToastKind::Success);
                        task::refresh(&self.bus);
                    }
                    Err(error) => self.set_toast(error, ToastKind::Error),
                }
            }
            Action::SetAutoClipSeconds(seconds) => {
                match task::edit_engine_config(|cfg| cfg.auto_clip_seconds = seconds) {
                    Ok(cfg) => {
                        self.snapshot.engine = cfg;
                        self.set_toast(
                            format!("Auto-klip: {:.0} s klipu po wykrytym zdarzeniu.", seconds),
                            ToastKind::Success,
                        );
                        task::refresh(&self.bus);
                    }
                    Err(error) => self.set_toast(error, ToastKind::Error),
                }
            }
            Action::ApplyAutoClipPreset(id) => {
                let Some(preset) = crate::auto_clip::PRESETS
                    .iter()
                    .find(|preset| preset.id == id.as_str())
                else {
                    return;
                };
                let rules = preset.rules.to_string();
                let suggested = if preset.id == "cs2"
                    && self.snapshot.engine.auto_clip_log.trim().is_empty()
                {
                    crate::auto_clip::suggested_cs2_log()
                        .map(|path| path.to_string_lossy().into_owned())
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                match task::edit_engine_config(|cfg| {
                    cfg.auto_clip_rules = rules.clone();
                    if !suggested.is_empty() {
                        cfg.auto_clip_log = suggested.clone();
                    }
                }) {
                    Ok(cfg) => {
                        self.snapshot.engine = cfg;
                        self.set_toast(
                            format!("Gotowe reguły: {} — {}", preset.label, preset.hint),
                            ToastKind::Success,
                        );
                        task::refresh(&self.bus);
                    }
                    Err(error) => self.set_toast(error, ToastKind::Error),
                }
            }
            Action::CheckAutoClipLog => {
                let target = PathBuf::from(self.snapshot.engine.auto_clip_log.trim());
                match crate::auto_clip::active_log_file(&target) {
                    Some(path) => self.set_toast(
                        format!("Plik logu znaleziony: {}", path.display()),
                        ToastKind::Success,
                    ),
                    None => self.set_toast(
                        "Nie znalazłem jeszcze pliku .log pod tą ścieżką — sprawdź ścieżkę i uruchom grę z logowaniem.",
                        ToastKind::Error,
                    ),
                }
            }
            Action::SetQualityPreset(preset) => {
                let captured = preset.clone();
                match task::edit_engine_config(|cfg| cfg.quality_preset = captured) {
                    Ok(mut cfg) => {
                        if let Err(error) = cfg.validate() {
                            self.set_toast(error, ToastKind::Error);
                            task::refresh(&self.bus);
                            return;
                        }
                        self.snapshot.engine = cfg;
                        self.set_toast(format!("Preset jakości: {}", preset), ToastKind::Success);
                        task::refresh(&self.bus);
                    }
                    Err(error) => self.set_toast(error, ToastKind::Error),
                }
            }
            Action::SetFpsMode(mode) => {
                let captured = mode.clone();
                match task::edit_engine_config(|cfg| cfg.fps_mode = captured) {
                    Ok(mut cfg) => {
                        if let Err(error) = cfg.validate() {
                            self.set_toast(error, ToastKind::Error);
                            task::refresh(&self.bus);
                            return;
                        }
                        self.snapshot.engine = cfg;
                        self.set_toast(format!("Tryb klatek: {}", mode), ToastKind::Success);
                        task::refresh(&self.bus);
                    }
                    Err(error) => self.set_toast(error, ToastKind::Error),
                }
            }
            Action::SetColorRange(range) => {
                let captured = range.clone();
                match task::edit_engine_config(|cfg| cfg.color_range = captured) {
                    Ok(mut cfg) => {
                        if let Err(error) = cfg.validate() {
                            self.set_toast(error, ToastKind::Error);
                            task::refresh(&self.bus);
                            return;
                        }
                        self.snapshot.engine = cfg;
                        self.set_toast(format!("Zakres kolorów: {}", range), ToastKind::Success);
                        task::refresh(&self.bus);
                    }
                    Err(error) => self.set_toast(error, ToastKind::Error),
                }
            }
            Action::SetAudioCodec(codec) => {
                let captured = codec.clone();
                match task::edit_engine_config(|cfg| cfg.audio_codec = captured) {
                    Ok(mut cfg) => {
                        if let Err(error) = cfg.validate() {
                            self.set_toast(error, ToastKind::Error);
                            task::refresh(&self.bus);
                            return;
                        }
                        self.snapshot.engine = cfg;
                        self.set_toast(format!("Kodek audio: {}", codec), ToastKind::Success);
                        task::refresh(&self.bus);
                    }
                    Err(error) => self.set_toast(error, ToastKind::Error),
                }
            }
            Action::AddGameProfile => match crate::game::foreground_process() {
                Some(process) => {
                    let process = process.trim().to_ascii_lowercase();
                    let quality = self.snapshot.engine.quality;
                    let fps = self.snapshot.engine.fps;
                    match task::edit_engine_config(|cfg| {
                        if cfg.profile_for(&process).is_none() {
                            if let Ok(profile) = crate::config::GameProfile::parse(
                                &process,
                                &format!("fps={} quality={}", fps, quality),
                            ) {
                                cfg.profiles.push(profile);
                            }
                        }
                    }) {
                        Ok(cfg) => {
                            self.snapshot.engine = cfg;
                            self.set_toast(
                                format!("Dodano profil dla „{}”.", process),
                                ToastKind::Success,
                            );
                            task::refresh(&self.bus);
                        }
                        Err(error) => self.set_toast(error, ToastKind::Error),
                    }
                }
                None => self.set_toast(
                    "Nie widzę okna gry — uruchom grę i spróbuj ponownie.",
                    ToastKind::Error,
                ),
            },
            Action::CycleProfileQuality(index) => {
                let process = self
                    .snapshot
                    .engine
                    .profiles
                    .get(index)
                    .map(|profile| profile.process.clone());
                if let Some(process) = process {
                    let next = {
                        let current = self.snapshot.engine.profiles[index]
                            .quality
                            .unwrap_or(self.snapshot.engine.quality);
                        match current {
                            0..=17 => 18,
                            18..=20 => 21,
                            21..=23 => 24,
                            24..=27 => 28,
                            _ => 16,
                        }
                    };
                    match task::edit_engine_config(|cfg| {
                        if let Some(profile) = cfg.profiles.get_mut(index) {
                            profile.quality = Some(next);
                        }
                        let _ = &process;
                    }) {
                        Ok(cfg) => {
                            self.snapshot.engine = cfg;
                            self.set_toast(
                                format!("„{}”: CQ {}.", process, next),
                                ToastKind::Success,
                            );
                            task::refresh(&self.bus);
                        }
                        Err(error) => self.set_toast(error, ToastKind::Error),
                    }
                }
            }
            Action::CycleProfileFps(index) => {
                let process = self
                    .snapshot
                    .engine
                    .profiles
                    .get(index)
                    .map(|profile| profile.process.clone());
                if let Some(process) = process {
                    let next = {
                        let current = self.snapshot.engine.profiles[index]
                            .fps
                            .unwrap_or(self.snapshot.engine.fps);
                        match current {
                            0..=45 => 60,
                            46..=90 => 120,
                            91..=130 => 144,
                            _ => 30,
                        }
                    };
                    match task::edit_engine_config(|cfg| {
                        if let Some(profile) = cfg.profiles.get_mut(index) {
                            profile.fps = Some(next);
                        }
                    }) {
                        Ok(cfg) => {
                            self.snapshot.engine = cfg;
                            self.set_toast(
                                format!("„{}”: {} fps.", process, next),
                                ToastKind::Success,
                            );
                            task::refresh(&self.bus);
                        }
                        Err(error) => self.set_toast(error, ToastKind::Error),
                    }
                }
            }
            Action::RemoveProfile(process) => {
                let name = process.clone();
                match task::edit_engine_config(|cfg| {
                    cfg.profiles
                        .retain(|profile| !profile.process.eq_ignore_ascii_case(&name));
                }) {
                    Ok(cfg) => {
                        self.snapshot.engine = cfg;
                        self.set_toast(format!("Usunięto profil „{}”.", process), ToastKind::Success);
                        task::refresh(&self.bus);
                    }
                    Err(error) => self.set_toast(error, ToastKind::Error),
                }
            }
            Action::OnboardingNext => {
                if self.onboarding_step < 2 {
                    self.onboarding_step += 1;
                }
                self.invalidate();
            }
            Action::OnboardingSkip => {
                self.settings.onboarded = true;
                self.save_settings();
                self.invalidate();
            }
            Action::OnbHotkey(key) => {
                self.onboard_hotkey = key;
                self.invalidate();
            }
            Action::OnbBuffer(seconds) => {
                self.onboard_buffer = seconds;
                self.invalidate();
            }
            Action::OnbQuality(quality) => {
                self.onboard_quality = quality;
                self.invalidate();
            }
            Action::OnbFinish(start_buffer) => {
                let hotkey = self.onboard_hotkey.clone();
                let buffer = self.onboard_buffer;
                let quality = self.onboard_quality;
                match task::edit_engine_config(|cfg| {
                    cfg.hotkey = hotkey.clone();
                    cfg.buffer_seconds = buffer;
                    cfg.quality = quality;
                }) {
                    Ok(cfg) => {
                        self.snapshot.engine = cfg;
                        self.settings.onboarded = true;
                        self.save_settings();
                        self.set_toast(
                            format!("Gotowe: {} zapisuje ostatnie {:.0} s.", hotkey, buffer),
                            ToastKind::Success,
                        );
                        if start_buffer {
                            task::start_engine(&self.bus);
                        }
                        task::refresh(&self.bus);
                    }
                    Err(error) => self.set_toast(error, ToastKind::Error),
                }
                self.invalidate();
            }
            Action::RefreshLogs => {
                task::refresh_logs(&self.bus);
                self.set_toast("Odświeżam dziennik…", ToastKind::Info);
            }
            Action::ClearLogs => match crate::logging::logger().rotate_now() {
                Ok(()) => {
                    self.logs.clear();
                    self.set_toast("Dziennik zarchiwizowany jako .1.log.", ToastKind::Success);
                    task::refresh_logs(&self.bus);
                }
                Err(error) => self.set_toast(format!("Nie udało się wyczyścić logu: {error}"), ToastKind::Error),
            },
        }
    }

    pub fn apply_theme(&mut self, mode: Mode) {
        if self.settings.theme == mode {
            return;
        }
        self.settings.theme = mode;
        self.save_settings();
        self.palette = theme::palette(mode);
        if !self.hwnd.is_null() {
            win32::set_dark_frame(self.hwnd, !self.palette.light);
            win32::set_border_color(self.hwnd, self.palette.border);
        }
        crate::logging::log_info("ui", &format!("motyw: {}", mode.as_str()));
        self.invalidate();
    }

    /// System zmienił motyw (Windows 10/11) — aktualizujemy, gdy tryb = systemowy.
    pub fn on_system_theme_changed(&mut self) {
        if self.settings.theme == Mode::System {
            self.palette = theme::palette(Mode::System);
            if !self.hwnd.is_null() {
                win32::set_dark_frame(self.hwnd, !self.palette.light);
                win32::set_border_color(self.hwnd, self.palette.border);
            }
            self.invalidate();
        }
    }

    // ------------------------------------------------------------- zdarzenia

    pub fn handle_events(&mut self) {
        let events = self.bus.drain();
        if events.is_empty() {
            return;
        }
        for event in events {
            self.apply_event(event);
        }
        self.invalidate();
    }

    fn apply_event(&mut self, event: Event) {
        match event {
            Event::Snapshot(snapshot) => {
                let was_running = self.snapshot.running;
                self.snapshot = *snapshot;
                if self.snapshot.running {
                    self.engine_starting = false;
                    self.problem = None;
                }
                if was_running != self.snapshot.running {
                    crate::logging::log_info(
                        "engine",
                        if self.snapshot.running {
                            "bufor działa"
                        } else {
                            "bufor zatrzymany"
                        },
                    );
                }
                // Żywy overlay stanów na grze: podaj dane, gdy bufór działa,
                // zakryj, gdy nie — overlay pokazuje liczniki zamiast powiadomień.
                if self.snapshot.running {
                    if let Some(status) = &self.snapshot.status {
                        crate::overlay::set_live(crate::overlay::LiveStatus {
                            elapsed_ms: status.encoded_ms,
                            fps: status.fps,
                            bitrate_kbps: status.bitrate_kbps,
                            span_ms: status.span_ms,
                            buffer_seconds: self.snapshot.buffer_seconds,
                            game: self.snapshot.game.clone(),
                        });
                    }
                } else {
                    crate::overlay::clear_live();
                }
                if let Some(error) = &self.snapshot.config_error {
                    self.set_toast(format!("Konfiguracja: {error}"), ToastKind::Error);
                }
                // Enkoder programowy potrafi zjeść cały CPU — zapisujemy to raz
                // w logu, żeby przy zgłoszeniu „laguje” było wiadomo dlaczego.
                if self.snapshot.running && !self.encoder_warned {
                    let pipeline = self
                        .snapshot
                        .status
                        .as_ref()
                        .map(|status| status.encoder.to_ascii_lowercase())
                        .unwrap_or_default();
                    let software = ["libx264", "libx265", "libsvtav1", "libaom", "x264", "x265"]
                        .iter()
                        .any(|name| pipeline.contains(name));
                    if software {
                        self.encoder_warned = true;
                        crate::logging::log_warn(
                            "engine",
                            &format!(
                                "enkoder programowy ({pipeline}) obciąża CPU — `medal setup` wybierze sprzętowy"
                            ),
                        );
                    }
                }
            }
            Event::Provider(text) => self.provider = text,
            Event::Saved(Ok(saved)) => {
                self.set_clip_toast(
                    format!(
                        "Klip zapisany: {} ({}, {:.1} s, {} ms)",
                        saved
                            .path
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| saved.title.clone()),
                        human_bytes(saved.bytes),
                        saved.seconds,
                        saved.elapsed_ms
                    ),
                    ToastKind::Success,
                    Some(saved.path.clone()),
                );
                task::refresh(&self.bus);
            }
            Event::Saved(Err(error)) => self.set_toast(error, ToastKind::Error),
            Event::RefreshRequest => task::refresh(&self.bus),
            Event::Problem(problem) => {
                self.problem = problem;
                self.engine_starting = false;
                self.invalidate();
            }
            Event::Shared(url) => {
                let copied = if self.hwnd.is_null() {
                    false
                } else {
                    win32::set_clipboard_text(self.hwnd, &url)
                };
                self.last_link = Some(url.clone());
                let text = if copied {
                    format!("Link w schowku: {}", url)
                } else {
                    format!("Klip w chmurze: {}", url)
                };
                self.set_toast(text, ToastKind::Success);
                task::refresh(&self.bus);
            }
            Event::Control(Ok(message)) => {
                self.engine_starting = false;
                self.set_toast(message, ToastKind::Success);
                task::refresh(&self.bus);
            }
            Event::Control(Err(error)) => {
                self.engine_starting = false;
                self.set_toast(error, ToastKind::Error);
            }
            Event::Update(Ok(CheckOutcome::UpToDate)) => {
                self.update = UpdateUi::UpToDate;
                self.update_checked = Some(time_text(now_secs()));
                self.set_toast("Masz najnowszą wersję.", ToastKind::Success);
            }
            Event::Update(Ok(CheckOutcome::Newer(release))) => {
                self.update_checked = Some(time_text(now_secs()));
                if self.settings.auto_check_updates && release.is_portable() {
                    // Cicha aktualizacja prosto z `main`: pobieramy i podmieniamy
                    // pliki bez pokazywania instalatora i bez pytań.
                    self.update = UpdateUi::Downloading {
                        done: 0,
                        total: release.size,
                        release: release.clone(),
                    };
                    self.set_toast(
                        format!("Pobieram Kliper {}…", release.version),
                        ToastKind::Info,
                    );
                    task::download_update(&self.bus, *release);
                } else {
                    self.set_toast(
                        format!("Dostępna nowa wersja: {}.", release.version),
                        ToastKind::Info,
                    );
                    self.update = UpdateUi::Available(Box::new(release));
                }
            }
            Event::Update(Err(error)) => {
                self.update = UpdateUi::Failed(error.message());
                self.update_checked = Some(time_text(now_secs()));
            }
            Event::Progress { done, total } => {
                if let UpdateUi::Downloading {
                    done: current,
                    total: known,
                    release,
                } = &mut self.update
                {
                    *current = done;
                    if total.is_some() {
                        *known = total;
                    }
                    let _ = release;
                }
            }
            Event::Downloaded(Ok((path, release))) => {
                if release.is_portable() {
                    self.finish_update(&path);
                } else {
                    self.set_toast(
                        format!("Pobrano aktualizację {}.", release.version),
                        ToastKind::Success,
                    );
                    self.update = UpdateUi::Ready {
                        path,
                        release: Box::new(release),
                    };
                }
            }
            Event::Downloaded(Err(error)) => {
                self.update = UpdateUi::Failed(error.message());
            }
            Event::Logs(lines, error) => {
                self.logs = lines;
                self.log_error = error;
            }
            Event::Toast(text, kind) => self.set_toast(text, kind),
            Event::Storyboard(_) => self.invalidate(),
            Event::PlayerFrame {
                generation,
                path,
                position,
                frame,
            } => {
                if super::player::is_current(
                    generation,
                    &path,
                    self.player_generation,
                    self.player_path.as_ref(),
                ) {
                    self.player_frame = Some(frame);
                    self.player_position = position;
                    self.invalidate();
                }
            }
            Event::PlayerEnded {
                generation,
                path,
            } => {
                if super::player::is_current(
                    generation,
                    &path,
                    self.player_generation,
                    self.player_path.as_ref(),
                ) && self.player_playing
                {
                    if self.player_loop {
                        self.start_player(path, 0.0, self.player_duration);
                    } else {
                        // Zostawiamy ostatnią klatkę na podglądzie.
                        self.player_child = None;
                        self.player_playing = false;
                        self.player_generation = self.player_generation.wrapping_add(1);
                        self.player_position = self.player_duration;
                    }
                    self.invalidate();
                }
            }
        }
    }

    // --------------------------------------------------------------- animacje

    pub fn tick(&mut self) {
        let now = now_ms();
        let delta = now.saturating_sub(self.last_tick).min(200) as f32 / 1000.0;
        self.last_tick = now;
        let target = self.action_under_mouse();
        let mut busy = false;

        // Wygaszanie podświetleń: 120 ms na zmianę stanu.
        let step = if self.anim_enabled && delta > 0.0 {
            (delta / 0.12).min(0.5)
        } else {
            1.0
        };
        for (action, value) in self.hover.iter_mut() {
            let goal = if Some(action.clone()) == target { 1.0 } else { 0.0 };
            if (*value - goal).abs() > 0.02 {
                if *value < goal {
                    *value = (*value + step).min(goal);
                } else {
                    *value = (*value - step).max(goal);
                }
                busy = true;
            } else if *value != goal {
                *value = goal;
            }
        }
        if let Some(toast) = &self.toast {
            if now_secs() >= toast.until {
                self.toast = None;
                busy = true;
            }
        }
        if busy {
            self.invalidate();
        }
        self.animating = busy;
        if !busy && !self.hwnd.is_null() {
            unsafe {
                win32::KillTimer(self.hwnd, TIMER_ANIM);
            }
        }
    }

    pub fn start_anim_timer(&mut self) {
        if self.hwnd.is_null() {
            return;
        }
        unsafe {
            win32::SetTimer(self.hwnd, TIMER_ANIM, 16, ptr::null());
            win32::SetTimer(self.hwnd, TIMER_CLOCK, 1000, ptr::null());
        }
    }

    pub fn on_timer(&mut self, id: usize) {
        match id {
            TIMER_ANIM => self.tick(),
            TIMER_CLOCK => {
                if let Some(toast) = &self.toast {
                    if now_secs() >= toast.until {
                        self.toast = None;
                        self.invalidate();
                    }
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ okno

    pub fn on_size(&mut self) {
        if self.hwnd.is_null() {
            return;
        }
        unsafe {
            let mut client = Rect::default();
            win32::GetClientRect(self.hwnd, &mut client);
            if client.width() != self.client.width() || client.height() != self.client.height() {
                self.client = client;
                self.invalidate();
            }
            if win32::IsZoomed(self.hwnd) == 0 && win32::IsIconic(self.hwnd) == 0 {
                let mut window = Rect::default();
                win32::GetWindowRect(self.hwnd, &mut window);
                if window.width() > 200 && window.height() > 200 {
                    self.normal_rect = window;
                }
            }
        }
    }

    pub fn on_dpi_changed(&mut self, suggested: Option<Rect>) {
        if self.hwnd.is_null() {
            return;
        }
        self.scale = win32::dpi_scale(self.hwnd);
        self.fonts.destroy();
        self.fonts = Fonts::create(self.scale);
        // Bufor rysowania ma rozmiar w pikselach — po zmianie DPI odtwarzamy go.
        self.drop_back_buffer();
        if let Some(rect) = suggested {
            unsafe {
                win32::SetWindowPos(
                    self.hwnd,
                    ptr::null_mut(),
                    rect.left,
                    rect.top,
                    rect.width(),
                    rect.height(),
                    win32::SWP_NOZORDER | win32::SWP_NOACTIVATE,
                );
            }
        }
        crate::logging::log_info("ui", &format!("skala DPI: {:.2}", self.scale));
        self.invalidate();
    }

    /// Minimalny rozmiar okna — poniżej nie da się sensownie ułożyć treści.
    pub fn on_min_max_info(&mut self, info: &mut win32::MinMaxInfo) {
        let width = (760.0 * self.scale) as i32;
        let height = (520.0 * self.scale) as i32;
        info.min_track = Point { x: width, y: height };
        // Okno nie ma systemowego paska tytułu, więc Windows maksymalizowałby
        // je na cały ekran i zasłaniał pasek zadań. Maksimum = obszar roboczy.
        if !self.hwnd.is_null() {
            let work = win32::work_area(self.hwnd);
            info.max_position = Point { x: work.left, y: work.top };
            info.max_size = Point {
                x: work.width(),
                y: work.height(),
            };
        }
    }

    pub fn persist_window_state(&mut self) {
        if self.hwnd.is_null() {
            return;
        }
        let maximized = unsafe { win32::IsZoomed(self.hwnd) != 0 };
        let mut rect = self.normal_rect;
        if !maximized {
            let mut window = Rect::default();
            unsafe {
                if win32::GetWindowRect(self.hwnd, &mut window) != 0 && window.width() > 200 {
                    rect = window;
                }
            }
        }
        self.settings.window.x = rect.left;
        self.settings.window.y = rect.top;
        self.settings.window.width = rect.width().max(760);
        self.settings.window.height = rect.height().max(520);
        self.settings.window.maximized = maximized;
        self.save_settings();
    }

    /// Sprzątanie przy zamknięciu okna: zasobnik, ustawienia, czcionki.
    pub fn on_destroy(&mut self) {
        self.persist_window_state();
        if !self.hwnd.is_null() {
            self.tray.remove(self.hwnd);
            unsafe {
                win32::KillTimer(self.hwnd, TIMER_ANIM);
                win32::KillTimer(self.hwnd, TIMER_CLOCK);
            }
        }
        self.bus.detach();
        self.thumbnails.destroy();
        self.fonts.destroy();
        crate::logging::log_info("ui", "koniec aplikacji");
        unsafe {
            win32::PostQuitMessage(0);
        }
    }
}

/// Rysowanie jednej klatki do dowolnego kontekstu (WM_PAINT i selftest).
impl App {
    pub fn render(&mut self, hdc: Hdc, rect: Rect) {
        self.client = rect;
        let palette = self.palette;
        let scale = self.scale;
        let mut painter = Painter::new(hdc, scale, palette);
        painter.fill(rect, palette.window);
        self.hotspots.clear();
        self.draw_titlebar(&mut painter, rect);
        self.draw_sidebar(&mut painter, rect);
        let content = self.content_rect(rect);
        self.draw_page(&mut painter, content);
        self.draw_status_bar(&mut painter, rect);
        // Kreator pierwszego uruchomienia rysujemy na końcu — jest nad treścią
        // i przechwytuje kliknięcia (hotspoty rejestrowane później wygrywają).
        self.draw_onboarding(&mut painter, content);
        painter.destroy();
    }

    /// Przechodzi do poprzedniego/następnego klipu w podglądzie (jak strzałki w Medal).
    fn step_clip(&mut self, delta: isize) {
        let Some(index) = self.selected_clip else {
            return;
        };
        let clips = &self.snapshot.clips;
        if clips.is_empty() {
            return;
        }
        let target = index as isize + delta;
        if target < 0 || target as usize >= clips.len() {
            return;
        }
        let target_seconds = clips[target as usize].seconds;
        let target_path = clips[target as usize].path.clone();
        self.stop_player();
        self.selected_clip = Some(target as usize);
        self.scroll = 0.0;
        self.trim_from = 0.0;
        self.trim_to = target_seconds;
        self.trim_speed = 1.0;
        self.trim_audio = crate::share::AudioMode::All;
        self.trim_volume = 100;
        self.clip_caption.clear();
        self.caption_top = false;
        task::storyboard_clip(&self.bus, target_path, target_seconds);
        self.invalidate();
    }

    /// Najnowszy link udostępnienia danego klipu (z metadanych).
    fn link_for(&self, path: &std::path::Path) -> Option<String> {
        self.snapshot
            .clips
            .iter()
            .find(|clip| clip.path == path)
            .and_then(|clip| clip.share_url.clone())
    }

    pub fn content_rect(&self, rect: Rect) -> Rect {
        let titlebar = self.px(40);
        let sidebar = self.px(216);
        Rect::new(
            sidebar,
            titlebar,
            rect.right,
            rect.bottom,
        )
    }

    pub fn page_area(&self, content: Rect) -> Rect {
        let pad = self.px(28);
        let status = self.px(34);
        Rect::new(
            content.left + pad,
            content.top + pad,
            content.right - pad,
            content.bottom - status,
        )
    }
}

// ------------------------------------------------------- obsługa komunikatów

impl App {
    /// Obsługa komunikatu okna. `None` = oddaj sprawę do `DefWindowProc`.
    pub fn handle_message(&mut self, msg: u32, wparam: Wparam, lparam: Lparam) -> Option<Lresult> {
        match msg {
            win32::WM_NCCALCSIZE => Some(self.on_nc_calc_size(wparam, lparam)),
            win32::WM_NCHITTEST => Some(self.on_hit_test(lparam)),
            win32::WM_NCACTIVATE => Some(1),
            win32::WM_NCPAINT => Some(0),
            win32::WM_ERASEBKGND => Some(1),
            win32::WM_PAINT => {
                self.on_paint();
                Some(0)
            }
            win32::WM_SIZE | win32::WM_MOVE => {
                self.on_size();
                Some(0)
            }
            win32::WM_GETMINMAXINFO => {
                unsafe {
                    let info = &mut *(lparam as *mut win32::MinMaxInfo);
                    self.on_min_max_info(info);
                }
                Some(0)
            }
            win32::WM_DPICHANGED => {
                let suggested = unsafe {
                    let rect = &*(lparam as *const Rect);
                    Some(*rect)
                };
                self.on_dpi_changed(suggested);
                Some(0)
            }
            win32::WM_MOUSEMOVE => {
                self.on_mouse_move(lparam);
                Some(0)
            }
            win32::WM_MOUSELEAVE => {
                self.hovered = None;
                self.invalidate();
                Some(0)
            }
            win32::WM_LBUTTONDOWN => {
                self.on_left_down(lparam);
                Some(0)
            }
            win32::WM_LBUTTONUP => {
                self.on_left_up(lparam);
                Some(0)
            }
            win32::WM_MOUSEWHEEL => {
                self.on_wheel(wparam);
                Some(0)
            }
            win32::WM_KEYDOWN => {
                self.on_key(wparam);
                Some(0)
            }
            win32::WM_CHAR => {
                self.on_char(wparam);
                Some(0)
            }
            win32::WM_TIMER => {
                self.on_timer(wparam);
                Some(0)
            }
            win32::WM_SETTINGCHANGE => {
                self.on_system_theme_changed();
                Some(0)
            }
            win32::WM_SYSCOMMAND => {
                let command = wparam & 0xFFF0;
                if command == win32::SC_CLOSE {
                    self.close_or_hide();
                    Some(0)
                } else if command == win32::SC_MINIMIZE && self.settings.minimize_to_tray {
                    self.minimize();
                    Some(0)
                } else {
                    None
                }
            }
            win32::WM_CLOSE => {
                self.close_or_hide();
                Some(0)
            }
            win32::WM_DESTROY => {
                self.on_destroy();
                Some(0)
            }
            TRAY_MESSAGE => {
                self.on_tray_message(lparam);
                Some(0)
            }
            task::WM_APP_EVENT => {
                self.handle_events();
                Some(0)
            }
            _ => None,
        }
    }

    /// Klient zajmuje całe okno; przy maksymalizacji dokładnie obszar roboczy.
    fn on_nc_calc_size(&mut self, wparam: Wparam, lparam: Lparam) -> Lresult {
        if wparam == 0 {
            unsafe {
                return win32::DefWindowProcW(self.hwnd, win32::WM_NCCALCSIZE, wparam, lparam);
            }
        }
        if unsafe { win32::IsZoomed(self.hwnd) } != 0 && !self.hwnd.is_null() {
            let work = win32::work_area(self.hwnd);
            unsafe {
                *(lparam as *mut Rect) = work;
            }
        }
        0
    }

    fn on_hit_test(&mut self, lparam: Lparam) -> Lresult {
        let mut point = Point {
            x: win32::signed_low_word(lparam),
            y: win32::signed_high_word(lparam),
        };
        unsafe {
            win32::ScreenToClient(self.hwnd, &mut point);
        }
        let maximized = unsafe { win32::IsZoomed(self.hwnd) } != 0;
        let border = self.px(6);
        if !maximized {
            let client = self.client;
            let left = point.x < border;
            let right = point.x >= client.right - border;
            let top = point.y < border;
            let bottom = point.y >= client.bottom - border;
            if top && left {
                return win32::HTTOPLEFT as Lresult;
            }
            if top && right {
                return win32::HTTOPRIGHT as Lresult;
            }
            if bottom && left {
                return win32::HTBOTTOMLEFT as Lresult;
            }
            if bottom && right {
                return win32::HTBOTTOMRIGHT as Lresult;
            }
            if left {
                return win32::HTLEFT as Lresult;
            }
            if right {
                return win32::HTRIGHT as Lresult;
            }
            if top {
                return win32::HTTOP as Lresult;
            }
            if bottom {
                return win32::HTBOTTOM as Lresult;
            }
        }
        // Przyciski i inne elementy klikalne są „klientem”.
        if self.action_at(point).is_some() {
            return win32::HTCLIENT as Lresult;
        }
        if point.y < self.px(40) {
            return win32::HTCAPTION as Lresult;
        }
        win32::HTCLIENT as Lresult
    }

    fn on_paint(&mut self) {
        let started = std::time::Instant::now();
        unsafe {
            let mut paint: win32::PaintStruct = std::mem::zeroed();
            let hdc = win32::BeginPaint(self.hwnd, &mut paint);
            if !hdc.is_null() {
                let mut client = Rect::default();
                win32::GetClientRect(self.hwnd, &mut client);
                match self.back_buffer(hdc, client) {
                    Some(mem) => {
                        self.render(mem, client);
                        // Jedno kopiowanie całej klatki — brak migotania.
                        win32::BitBlt(
                            hdc,
                            0,
                            0,
                            client.width(),
                            client.height(),
                            mem,
                            0,
                            0,
                            0x00CC_0020,
                        );
                    }
                    None => self.render(hdc, client),
                }
            }
            win32::EndPaint(self.hwnd, &paint);
        }
        self.frame_ms = started.elapsed().as_secs_f32() * 1000.0;
        // Ile klatek na sekundę naprawdę malujemy? Jeśli okno przerysowuje się
        // ciągle bez powodu, to widać to w logu jako konkretną liczbę.
        let second = now_secs();
        if second != self.paint_window {
            self.paint_window = second;
            self.paint_count = 0;
        } else {
            self.paint_count += 1;
            if self.paint_count > 40 && second.saturating_sub(self.last_rate_log) >= 10 {
                self.last_rate_log = second;
                crate::logging::log_warn(
                    "ui",
                    &format!(
                        "wysoka częstość rysowania: {} klatek/s (strona {}, {:.1} ms/klatkę)",
                        self.paint_count,
                        self.page.key(),
                        self.frame_ms
                    ),
                );
            }
        }
        if self.frame_ms > 32.0 {
            self.slow_frames += 1;
            let now = now_secs();
            // Logowanie co najwyżej raz na 5 s — żeby diagnostyka nie zalewała pliku.
            if now.saturating_sub(self.last_slow_log) >= 5 {
                self.last_slow_log = now;
                crate::logging::log_warn(
                    "ui",
                    &format!(
                        "wolna klatka: {:.1} ms (strona {}, {} hotspotów, skala {:.2})",
                        self.frame_ms,
                        self.page.key(),
                        self.hotspots.len(),
                        self.scale
                    ),
                );
            }
        }
    }

    fn on_mouse_move(&mut self, lparam: Lparam) {
        let point = Point {
            x: win32::signed_low_word(lparam),
            y: win32::signed_high_word(lparam),
        };
        self.mouse = point;
        if let Some(handle) = self.dragging_trim {
            self.update_trim_from_cursor(handle);
            win32::set_cursor(win32::IDC_SIZEWE);
        } else {
            let previous = self.hovered.clone();
            self.hovered = self.action_at(point);
            if self.hovered.is_some() {
                win32::set_cursor(win32::IDC_HAND);
            } else {
                win32::set_cursor(win32::IDC_ARROW);
            }
            if previous != self.hovered {
                self.start_anim_timer();
                self.invalidate();
            }
        }
        unsafe {
            let mut track = win32::TrackMouseEventData {
                size: std::mem::size_of::<win32::TrackMouseEventData>() as u32,
                flags: win32::TME_LEAVE,
                track: self.hwnd,
                hover_time: 0,
            };
            win32::TrackMouseEvent(&mut track);
        }
    }

    fn on_left_down(&mut self, lparam: Lparam) {
        let point = Point {
            x: win32::signed_low_word(lparam),
            y: win32::signed_high_word(lparam),
        };
        self.pressed = self.action_at(point);
        // Przeciąganie uchwytu zaczyna się już przy naciśnięciu, nie po puszczeniu myszy.
        self.dragging_trim = match self.pressed {
            Some(Action::TrimHandleStart) => Some(TrimHandle::Start),
            Some(Action::TrimHandleEnd) => Some(TrimHandle::End),
            _ => None,
        };
        if let Some(handle) = self.dragging_trim {
            self.mouse = point;
            win32::set_cursor(win32::IDC_SIZEWE);
            self.update_trim_from_cursor(handle);
        }
        // Klik poza polem tekstowym zatwierdza jego wartość.
        if self.editing.is_some() {
            let same = match (self.editing.as_ref(), self.pressed.clone()) {
                (Some(editing), Some(Action::Edit(field))) => editing.field == field,
                _ => false,
            };
            if !same {
                self.finish_edit();
            }
        }
        if self.pressed.is_some() {
            unsafe {
                win32::SetCapture(self.hwnd);
            }
        }
        self.invalidate();
    }

    fn on_left_up(&mut self, lparam: Lparam) {
        let point = Point {
            x: win32::signed_low_word(lparam),
            y: win32::signed_high_word(lparam),
        };
        let released = self.action_at(point);
        let pressed = self.pressed.take();
        let was_dragging = self.dragging_trim.take().is_some();
        unsafe {
            win32::ReleaseCapture();
        }
        if was_dragging {
            win32::set_cursor(win32::IDC_ARROW);
        } else if let (Some(pressed), Some(released)) = (pressed, released) {
            if pressed == released {
                self.dispatch(pressed);
            }
        }
        self.invalidate();
    }

    /// Przelicza pozycję kursora na czas w klipie i przesuwa przeciągany uchwyt.
    fn update_trim_from_cursor(&mut self, handle: TrimHandle) {
        let range = self.trim_range;
        if range.width() <= 0 {
            return;
        }
        let duration = self
            .selected_clip
            .and_then(|index| self.snapshot.clips.get(index))
            .map(|clip| clip.seconds)
            .unwrap_or(0.0)
            .max(0.1);
        let x = self.mouse.x.clamp(range.left, range.right);
        let ratio = (x - range.left) as f64 / range.width() as f64;
        let time = (ratio * duration).clamp(0.0, duration);
        match handle {
            TrimHandle::Start => {
                self.trim_from = time.min(self.trim_to - 0.2).max(0.0);
            }
            TrimHandle::End => {
                self.trim_to = time.max(self.trim_from + 0.2).min(duration);
            }
        }
        self.invalidate();
    }

    /// Kończy edycję: waliduje i zapisuje wartość (Enter albo klik poza polem).
    pub fn finish_edit(&mut self) {
        let Some(editing) = self.editing.take() else {
            return;
        };
        let text = editing.text.trim().to_string();
        match editing.field {
            Field::Search => {
                self.search = text;
            }
            Field::Hotkey => {
                if !crate::hotkey::is_supported(&text) {
                    self.set_toast(
                        "Nie znam takiego klawisza — użyj np. F8, F9, F12 albo PRINTSCREEN.",
                        ToastKind::Error,
                    );
                } else {
                    match task::edit_engine_config(|cfg| cfg.hotkey = text.clone()) {
                        Ok(cfg) => {
                            self.snapshot.engine = cfg;
                            self.set_toast(format!("Klawisz zapisu: {}.", text), ToastKind::Success);
                            task::refresh(&self.bus);
                        }
                        Err(error) => self.set_toast(error, ToastKind::Error),
                    }
                }
            }
            Field::AutoClipLog => {
                match task::edit_engine_config(|cfg| cfg.auto_clip_log = text.clone()) {
                    Ok(cfg) => {
                        self.snapshot.engine = cfg;
                        self.set_toast("Ścieżka do logu gry zapisana.", ToastKind::Success);
                        task::refresh(&self.bus);
                    }
                    Err(error) => self.set_toast(error, ToastKind::Error),
                }
            }
            Field::ClipCaption => {
                let chars: String = text.chars().take(60).collect();
                self.clip_caption = chars;
                self.invalidate();
            }
            Field::UploadUrl | Field::UploadKey | Field::UploadBucket => {
                let field = editing.field;
                match task::edit_engine_config(|cfg| match field {
                    Field::UploadUrl => cfg.upload_url = text.clone(),
                    Field::UploadKey => cfg.upload_key = text.clone(),
                    Field::UploadBucket => {
                        cfg.upload_bucket = if text.is_empty() {
                            String::from("klipsy")
                        } else {
                            text.clone()
                        }
                    }
                    _ => {}
                }) {
                    Ok(cfg) => {
                        self.snapshot.engine = cfg;
                        self.set_toast("Ustawienia wysyłki zapisane.", ToastKind::Success);
                        task::refresh(&self.bus);
                    }
                    Err(error) => self.set_toast(error, ToastKind::Error),
                }
            }
        }
        self.invalidate();
    }

    /// Znak z klawiatury (`WM_CHAR`) — trafia tylko do aktywnego pola.
    fn on_char(&mut self, wparam: Wparam) {
        let Some(mut editing) = self.editing.take() else {
            return;
        };
        if let Some(ch) = char::from_u32(wparam as u32) {
            // Bezpieczny limit: pola są krótkie, a okno nie może „zjeść” pamięci.
            if !ch.is_control() && editing.text.chars().count() < 400 {
                let index = editing
                    .text
                    .char_indices()
                    .nth(editing.caret)
                    .map(|(index, _)| index)
                    .unwrap_or(editing.text.len());
                editing.text.insert(index, ch);
                editing.caret += 1;
            }
        }
        if editing.field == Field::Search {
            self.search = editing.text.clone();
        }
        self.editing = Some(editing);
        self.invalidate();
    }

    fn on_wheel(&mut self, wparam: Wparam) {
        let delta = win32::signed_high_word(wparam as Lparam) as f32 / 120.0;
        if delta == 0.0 {
            return;
        }
        match self.page {
            Page::Clips => {
                // Krok w zależności od DPI; clamp do realnego zakresu, żeby
                // kółko nigdy nie „utknęło” w pustej przestrzeni.
                let step = self.px(90) as f32;
                self.scroll = (self.scroll - delta * step).clamp(0.0, self.scroll_max);
            }
            Page::Logs => {
                let step = self.px(66) as f32;
                self.log_scroll = (self.log_scroll - delta * step).clamp(0.0, self.scroll_max);
            }
            _ => return,
        }
        self.invalidate();
    }

    fn on_key(&mut self, wparam: Wparam) {
        let key = wparam as i32;
        let control = win32::is_key_down(win32::VK_CONTROL);
        // Edycja pola tekstowego ma pierwszeństwo przed skrótami.
        if self.editing.is_some() {
            if self.editing_key(key, control) {
                return;
            }
        }
        // Skróty wymagają Ctrl albo klawisza funkcyjnego, więc nie kolidują
        // z pisaniem w polach tekstowych (te obsługuje `editing_key`).
        if control {
            match key {
                win32::VK_OEM_COMMA => self.set_page(Page::Settings),
                0x31..=0x34 => {
                    if let Some(page) = Page::for_index((key - 0x31) as usize) {
                        self.set_page(page);
                    }
                }
                0x46 => {
                    self.set_page(Page::Clips);
                    self.dispatch(Action::Edit(Field::Search));
                }
                0x53 => self.dispatch(Action::Save),
                0x52 => self.dispatch(Action::Refresh),
                0x57 | 0x51 => self.dispatch(Action::Close),
                0x4C => self.set_page(Page::Logs),
                0x4D => self.dispatch(Action::Minimize),
                0x55 => {
                    self.set_page(Page::Updates);
                    self.dispatch(Action::CheckUpdates);
                }
                _ => {}
            }
            return;
        }
        match key {
            win32::VK_SPACE if self.page == Page::Clip => self.dispatch(Action::TogglePlay),
            win32::VK_F5 => self.dispatch(Action::Refresh),
            win32::VK_F8 => self.dispatch(Action::Save),
            win32::VK_ESCAPE => {
                if self.popup.is_some() {
                    self.dispatch(Action::CloseMenu);
                } else if self.page == Page::Clip {
                    self.dispatch(Action::BackToClips);
                } else if self.toast.is_some() {
                    self.toast = None;
                    self.invalidate();
                } else if self.settings.close_to_tray {
                    self.hide_to_tray();
                } else {
                    self.close_or_hide();
                }
            }
            win32::VK_BACK if self.page == Page::Clip => self.dispatch(Action::BackToClips),
            win32::VK_LEFT | win32::VK_RIGHT if self.page == Page::Clip => {
                self.dispatch(if key == win32::VK_LEFT {
                    Action::PrevClip
                } else {
                    Action::NextClip
                });
            }
            win32::VK_RETURN if self.page == Page::Clip => {
                if let Some(index) = self.selected_clip {
                    self.dispatch(Action::OpenClip(index));
                }
            }
            win32::VK_DELETE
                if matches!(self.page, Page::Clip | Page::Clips)
                    && self.album != Some(Album::Trash) =>
            {
                if let Some(index) = self.selected_clip {
                    self.dispatch(Action::DeleteClip(index));
                }
            }
            _ => {}
        }
    }

    /// Obsługa klawiszy w trakcie edycji. `true` = klawisz obsłużony.
    fn editing_key(&mut self, key: i32, control: bool) -> bool {
        let Some(mut editing) = self.editing.take() else {
            return false;
        };
        let mut keep = true;
        let mut submit = false;
        let mut clear_search = false;
        match key {
            win32::VK_ESCAPE => {
                // Escape w szukaniu czyści filtr, w pozostałych polach anuluje edycję.
                if editing.field == Field::Search {
                    editing.text.clear();
                    editing.caret = 0;
                    clear_search = true;
                }
                keep = false;
            }
            win32::VK_RETURN => submit = true,
            win32::VK_BACK => {
                if editing.caret > 0 {
                    let index = editing
                        .text
                        .char_indices()
                        .nth(editing.caret - 1)
                        .map(|(index, _)| index)
                        .unwrap_or(0);
                    editing.text.remove(index);
                    editing.caret -= 1;
                }
            }
            win32::VK_DELETE => {
                if editing.caret < editing.text.chars().count() {
                    let index = editing
                        .text
                        .char_indices()
                        .nth(editing.caret)
                        .map(|(index, _)| index)
                        .unwrap_or(editing.text.len());
                    editing.text.remove(index);
                }
            }
            win32::VK_LEFT => editing.caret = editing.caret.saturating_sub(1),
            win32::VK_RIGHT => {
                let len = editing.text.chars().count();
                editing.caret = (editing.caret + 1).min(len);
            }
            win32::VK_HOME => editing.caret = 0,
            win32::VK_END => editing.caret = editing.text.chars().count(),
            _ if control => {}
            _ => {
                self.editing = Some(editing);
                return false;
            }
        }
        if clear_search {
            self.search.clear();
        } else if editing.field == Field::Search {
            self.search = editing.text.clone();
        }
        if submit {
            self.editing = Some(editing);
            self.finish_edit();
        } else if keep {
            self.editing = Some(editing);
        }
        self.invalidate();
        true
    }

    fn on_tray_message(&mut self, lparam: Lparam) {
        let mouse = lparam as u32 & 0xFFFF;
        match mouse {
            win32::WM_LBUTTONUP | win32::WM_LBUTTONDBLCLK => self.show_window(),
            win32::WM_RBUTTONUP | 0x007B => {
                if let Some(action) = self.tray.popup(self.hwnd, self.snapshot.running) {
                    self.dispatch(action);
                }
            }
            _ => {}
        }
    }

    // --------------------------------------------------------- weryfikacja UI

    /// Test po buildzie: rysuje każdą stronę do pamięci i sprawdza elementy.
    pub fn selftest_run(&mut self) -> Result<String, String> {
        let mut report = Vec::new();
        unsafe {
            let screen = win32::GetDC(ptr::null_mut());
            if screen.is_null() {
                return Err("brak kontekstu urządzenia ekranu".to_string());
            }
            let dc = win32::CreateCompatibleDC(screen);
            let width = 1180;
            let height = 760;
            let bitmap = win32::CreateCompatibleBitmap(screen, width, height);
            if dc.is_null() || bitmap.is_null() {
                if !dc.is_null() {
                    win32::DeleteDC(dc);
                }
                win32::ReleaseDC(ptr::null_mut(), screen);
                return Err("nie udało się utworzyć bufora rysowania".to_string());
            }
            let old_bitmap = win32::SelectObject(dc, bitmap as win32::Hgdiobj);
            let rect = Rect::new(0, 0, width, height);
            let white = win32::CreateSolidBrush(win32::rgb(255, 255, 255));
            let old_brush = win32::SelectObject(dc, white as win32::Hgdiobj);
            win32::PatBlt(dc, 0, 0, width, height, 0x00F0_0021);
            win32::SelectObject(dc, old_brush);
            win32::DeleteObject(white as win32::Hgdiobj);

            for page in Page::all() {
                self.page = page;
                self.render(dc, rect);
                let mut painted = 0;
                let mut y = 5;
                while y < height {
                    let mut x = 5;
                    while x < width {
                        if win32::GetPixel(dc, x, y) != 0x00FF_FFFF {
                            painted += 1;
                        }
                        x += 23;
                    }
                    y += 17;
                }
                if painted < 200 {
                    win32::SelectObject(dc, old_bitmap);
                    win32::DeleteObject(bitmap as win32::Hgdiobj);
                    win32::DeleteDC(dc);
                    win32::ReleaseDC(ptr::null_mut(), screen);
                    return Err(format!(
                        "strona „{}” nie została narysowana ({} próbek)",
                        page.title(),
                        painted
                    ));
                }
                if !self
                    .hotspots
                    .iter()
                    .any(|spot| matches!(spot.action, Action::Nav(_)))
                {
                    return Err(format!("strona „{}” bez nawigacji", page.title()));
                }
                report.push(format!("{}: {} px, {} akcji", page.title(), painted, self.hotspots.len()));
            }

            self.page = Page::Home;
            self.render(dc, rect);
            for expected in [Action::Minimize, Action::Maximize, Action::Close, Action::Save] {
                if !self.hotspots.iter().any(|spot| spot.action == expected) {
                    return Err(format!("brak elementu {expected:?} na stronie startowej"));
                }
            }

            win32::SelectObject(dc, old_bitmap);
            win32::DeleteObject(bitmap as win32::Hgdiobj);
            win32::DeleteDC(dc);
            win32::ReleaseDC(ptr::null_mut(), screen);
        }

        // Brak ikony (np. sesja bez Eksploratora Windows) to ostrzeżenie, nie błąd:
        // aplikacja dalej działa, a użytkownik może dodać ją po zalogowaniu.
        let tray_state = if self.tray.added { "tak" } else { "nie (brak Eksploratora?)" };
        crate::logging::log_info("selftest", &report.join("; "));
        let log_path = paths::log_file();
        if !log_path.exists() {
            return Err(format!("brak pliku logu {}", log_path.display()));
        }
        if !self.tray.added {
            crate::logging::log_warn("selftest", "ikona w zasobniku niedostępna w tej sesji");
        }
        Ok(format!(
            "OK; {}; zasobnik: {}; log: {}",
            report.join("; "),
            tray_state,
            log_path.display()
        ))
    }
}

// ------------------------------------------------------------- pętla i start

unsafe extern "system" fn wnd_proc(
    hwnd: Hwnd,
    msg: u32,
    wparam: Wparam,
    lparam: Lparam,
) -> Lresult {
    if msg == win32::WM_NCCREATE {
        let create = &*(lparam as *const win32::CreateStruct);
        if !create.create_params.is_null() {
            let app = &mut *(create.create_params as *mut App);
            app.hwnd = hwnd;
            win32::SetWindowLongPtrW(hwnd, win32::GWLP_USERDATA, create.create_params as isize);
        }
        return win32::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let data = win32::GetWindowLongPtrW(hwnd, win32::GWLP_USERDATA);
    if data != 0 {
        let app = &mut *(data as *mut App);
        if let Some(result) = app.handle_message(msg, wparam, lparam) {
            return result;
        }
    }
    win32::DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn message_loop() -> i32 {
    let mut msg: win32::Msg = std::mem::zeroed();
    loop {
        let result = win32::GetMessageW(&mut msg, ptr::null_mut(), 0, 0);
        if result <= 0 {
            return result;
        }
        win32::TranslateMessage(&msg);
        win32::DispatchMessageW(&msg);
    }
}

/// Uruchamia aplikację okienkową i zwraca kod wyjścia procesu.
pub fn run(options: Options) -> i32 {
    unsafe {
        // Jedna instancja: druga podmiana po prostu przywraca okno pierwszej.
        let mutex = win32::create_single_instance_mutex("Local\\medal-desktop-single-instance");
        let single = match &mutex {
            Some((_, true)) => false,
            _ => true,
        };
        if !single {
            let existing = win32::find_window(CLASS_NAME);
            if !existing.is_null() {
                win32::restore_window(existing);
                crate::logging::log_info("ui", "druga instancja: przywrócono istniejące okno");
            } else {
                // Okno jeszcze się tworzy (albo instancja kończy pracę) — chwila
                // i próba ponowna, żeby klik w skrót nigdy nie „nic nie robił”.
                for _ in 0..20 {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    let again = win32::find_window(CLASS_NAME);
                    if !again.is_null() {
                        win32::restore_window(again);
                        break;
                    }
                }
            }
            if let Some((handle, _)) = mutex {
                win32::close_handle(handle);
            }
            return 0;
        }

        let instance = win32::instance();
        let class = win32::wide(CLASS_NAME);
        let window_class = win32::WndClassExW {
            size: std::mem::size_of::<win32::WndClassExW>() as u32,
            style: win32::CS_DBLCLKS | win32::CS_HREDRAW | win32::CS_VREDRAW,
            wnd_proc,
            cls_extra: 0,
            wnd_extra: 0,
            instance,
            icon: win32::app_icon(32),
            cursor: win32::LoadCursorW(ptr::null_mut(), win32::IDC_ARROW as *const u16),
            background: ptr::null_mut(),
            menu_name: ptr::null(),
            class_name: class.as_ptr(),
            icon_small: win32::app_icon(16),
        };
        if win32::RegisterClassExW(&window_class) == 0 {
            let error = std::io::Error::last_os_error();
            // 1410 = klasa już zarejestrowana (np. drugie okno w tym procesie).
            if error.raw_os_error() != Some(1410) {
                crate::logging::log_error(
                    "ui",
                    &format!("RegisterClassExW nie powiodło się: {error}"),
                );
                return 1;
            }
        }

        let bus = Bus::new();
        let app = Box::new(App::new(Arc::clone(&bus), &options));
        let raw = Box::into_raw(app);
        let title = win32::wide("Kliper");
        let style = win32::WS_POPUP
            | win32::WS_THICKFRAME
            | win32::WS_MINIMIZEBOX
            | win32::WS_MAXIMIZEBOX
            | win32::WS_CLIPCHILDREN;
        let hwnd = win32::CreateWindowExW(
            win32::WS_EX_APPWINDOW,
            class.as_ptr(),
            title.as_ptr(),
            style,
            120,
            80,
            1180,
            760,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            raw as *mut std::ffi::c_void,
        );
        if hwnd.is_null() {
            let error = std::io::Error::last_os_error();
            crate::logging::log_error("ui", &format!("CreateWindowExW nie powiodło się: {error}"));
            drop(Box::from_raw(raw));
            return 1;
        }
        win32::SetWindowLongPtrW(hwnd, win32::GWLP_USERDATA, raw as isize);
        {
            let app = &mut *raw;
            app.attach(hwnd, &options);
        }

        if options.selftest {
            let result = (*raw).selftest_run();
            let code = match &result {
                Ok(report) => {
                    crate::logging::log_info("selftest", report);
                    0
                }
                Err(error) => {
                    crate::logging::log_error("selftest", error);
                    3
                }
            };
            if let Some(path) = &options.report {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let text = match &result {
                    Ok(report) => format!("OK\n{report}\n"),
                    Err(error) => format!("ERROR\n{error}\n"),
                };
                if let Err(error) = std::fs::write(path, text) {
                    crate::logging::log_error("selftest", &format!("raport: {error}"));
                }
            }
            (*raw).quit();
            message_loop();
            drop(Box::from_raw(raw));
            return code;
        }

        message_loop();
        drop(Box::from_raw(raw));
        0
    }
}
