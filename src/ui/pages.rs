//! Rysowanie paska tytułu, sidebara i pięciu stron aplikacji.
//!
//! Układ jest jednolity: siatka 4 px, karty z promieniem 10 px, nagłówek strony,
//! treść, pasek statusu. Każda strona ma stan pusty/błędu, więc interfejs nigdy
//! nie wygląda jak „zawieszony”.

#![allow(dead_code)]

use super::app::{
    human_bytes, human_ms, Action, Album, App, Icon, MenuKind, Page, Sort, UpdateUi, Visibility,
};
use crate::share;
use std::path::Path;
use super::draw::Painter;
use super::theme::{self, Mode};
use super::win32::{self, Point, Rect};

/// Czy nazwa pipeline'u oznacza enkoder programowy (CPU)?
fn software_encoder(pipeline: &str) -> bool {
    let name = pipeline.to_ascii_lowercase();
    ["libx264", "libx265", "libsvtav1", "libaom", "x264", "x265", "svt-av1"]
        .iter()
        .any(|software| name.contains(software))
}

impl App {
    // ------------------------------------------------------------ pasek tytułu

    pub fn draw_titlebar(&mut self, p: &mut Painter, rect: Rect) {
        let palette = self.palette;
        let height = self.px(40);
        let bar = Rect::new(rect.left, rect.top, rect.right, rect.top + height);
        p.fill(bar, palette.titlebar);
        p.hline(bar.bottom - 1, bar.left, bar.right, palette.border);

        let logo_size = self.px(18);
        let logo = Rect::new(
            bar.left + self.px(14),
            bar.top + (height - logo_size) / 2,
            bar.left + self.px(14) + logo_size,
            bar.top + (height + logo_size) / 2,
        );
        p.card(logo, self.px(5), palette.surface_alt, palette.border_strong);
        p.play_triangle(logo, palette.accent);

        let title_rect = Rect::new(
            logo.right + self.px(10),
            bar.top,
            logo.right + self.px(200),
            bar.bottom,
        );
        p.label(self.fonts.body_strong, "medal", title_rect, palette.text);
        let version = format!("v{}", crate::update::CURRENT_VERSION);
        let version_rect = Rect::new(
            title_rect.left + p.text_width(self.fonts.body_strong, "medal") + self.px(8),
            bar.top,
            bar.right - self.px(160),
            bar.bottom,
        );
        p.label(self.fonts.small, &version, version_rect, palette.text_muted);

        // Przyciski systemowe po prawej.
        let button_w = self.px(46);
        let close = Rect::new(bar.right - button_w, bar.top, bar.right, bar.bottom);
        let maximize = Rect::new(close.left - button_w, bar.top, close.left, bar.bottom);
        let minimize = Rect::new(maximize.left - button_w, bar.top, maximize.left, bar.bottom);

        // Plakietki stanu na pasku tytułu (jak w Medal: „Recorder Inactive / Auto Clip ON”).
        let running = self.snapshot.running;
        let auto_on = self.snapshot.engine.auto_clip_enabled;
        let pills = [
            (
                if running { "Bufor działa" } else { "Bufor wyłączony" }.to_string(),
                running,
            ),
            (
                format!("{} · {:.0} s", self.snapshot.hotkey, self.snapshot.buffer_seconds),
                running,
            ),
            (
                format!("Auto-klip {}", if auto_on { "ON" } else { "OFF" }),
                auto_on,
            ),
        ];
        let pill_h = self.px(22);
        let pill_y = bar.top + (height - pill_h) / 2;
        let mut x = version_rect.left + p.text_width(self.fonts.small, &version) + self.px(16);
        let limit = minimize.left - self.px(12);
        for (index, (text, active)) in pills.into_iter().enumerate() {
            let w = p.text_width(self.fonts.small, &text) + self.px(34);
            if x + w > limit {
                break;
            }
            let action = match index {
                0 if !running => Some(Action::StartEngine),
                2 => Some(Action::ToggleAutoClip),
                _ => None,
            };
            self.status_pill(
                p,
                Rect::new(x, pill_y, x + w, pill_y + pill_h),
                &text,
                active,
                action,
            );
            x += w + self.px(8);
        }
        // Gdy bufor działa: „Zapisz F8” zawsze pod ręką, niezależnie od strony.
        if running {
            let label = "Zapisz F8";
            let save_w = p.text_width(self.fonts.small, label) + self.px(42);
            if x + save_w <= limit {
                self.button(
                    p,
                    Rect::new(x, pill_y, x + save_w, pill_y + pill_h),
                    label,
                    Action::Save,
                    super::widgets::ButtonKind::Primary,
                    true,
                    Some(Icon::Save),
                );
            }
        }

        self.caption_button(p, minimize, Icon::Minimize, Action::Minimize);
        let maximized = unsafe { win32::IsZoomed(self.hwnd) != 0 };
        self.caption_button(
            p,
            maximize,
            if maximized { Icon::Restore } else { Icon::Maximize },
            Action::Maximize,
        );
        self.caption_button(p, close, Icon::Close, Action::Close);
    }

    // --------------------------------------------------------------- sidebar

    pub fn draw_sidebar(&mut self, p: &mut Painter, rect: Rect) {
        let palette = self.palette;
        let top = rect.top + self.px(40);
        let sidebar = Rect::new(rect.left, top, rect.left + self.px(216), rect.bottom);
        p.fill(sidebar, palette.sidebar);
        p.vline(sidebar.right - 1, sidebar.top, sidebar.bottom, palette.border);

        let mut y = sidebar.top + self.px(18);
        let item_h = self.px(38);
        let items: [Page; 4] = Page::nav();
        for page in items {
            let item = Rect::new(
                sidebar.left + self.px(12),
                y,
                sidebar.right - self.px(12),
                y + item_h,
            );
            let active = self.page == page;
            self.nav_item(p, item, page, active);
            y += item_h + self.px(4);
        }

        // Dolny blok jak w Medal: zajętość dysku, zębatka (Ustawienia),
        // stan bufora i numer wersji.
        let footer_h = self.px(150);
        let footer = Rect::new(
            sidebar.left + self.px(12),
            sidebar.bottom - footer_h,
            sidebar.right - self.px(12),
            sidebar.bottom - self.px(12),
        );
        p.hline(footer.top, footer.left, footer.right, palette.border);

        // Zajętość dysku przez klipy (Medal pokazuje to nad zębatką).
        let (count, bytes) = (
            self.snapshot.clips.len(),
            self.snapshot
                .clips
                .iter()
                .map(|clip| clip.bytes)
                .sum::<u64>(),
        );
        p.label(
            self.fonts.small,
            &format!("Klipy: {} ({})", count, human_bytes(bytes)),
            Rect::new(footer.left, footer.top + self.px(8), footer.right, footer.top + self.px(26)),
            palette.text_muted,
        );

        // Zębatka — otwiera Ustawienia (jak w oryginale, w lewym dolnym rogu).
        let gear = Rect::new(
            footer.left,
            footer.top + self.px(30),
            footer.right,
            footer.top + self.px(62),
        );
        self.button(
            p,
            gear,
            "Ustawienia",
            Action::Nav(Page::Settings),
            if self.page == Page::Settings {
                super::widgets::ButtonKind::Primary
            } else {
                super::widgets::ButtonKind::Ghost
            },
            true,
            Some(Icon::Settings),
        );

        let running = self.snapshot.running;
        let dot_color = if running { palette.success } else { palette.text_muted };
        p.dot(
            Point {
                x: footer.left + self.px(4),
                y: footer.top + self.px(78),
            },
            self.px(4),
            dot_color,
        );
        p.label(
            self.fonts.small,
            if running { "Bufor działa" } else { "Bufor zatrzymany" },
            Rect::new(
                footer.left + self.px(14),
                footer.top + self.px(68),
                footer.right,
                footer.top + self.px(90),
            ),
            palette.text_soft,
        );

        let theme_label = format!("Motyw: {}", self.settings.theme.label());
        self.button(
            p,
            Rect::new(
                footer.left,
                footer.top + self.px(92),
                footer.right,
                footer.top + self.px(118),
            ),
            &theme_label,
            Action::CycleTheme,
            super::widgets::ButtonKind::Ghost,
            true,
            None,
        );

        p.label(
            self.fonts.small,
            &format!("wersja {}", crate::update::CURRENT_VERSION),
            Rect::new(footer.left, footer.bottom - self.px(16), footer.right, footer.bottom),
            palette.text_muted,
        );
    }

    // ----------------------------------------------------------- pasek statusu

    pub fn draw_status_bar(&mut self, p: &mut Painter, rect: Rect) {
        let palette = self.palette;
        let height = self.px(34);
        let left = rect.left + self.px(216);
        let bar = Rect::new(left, rect.bottom - height, rect.right, rect.bottom);
        p.fill(bar, palette.window);
        p.hline(bar.top, bar.left, bar.right, palette.border);

        let toast = self.toast.clone();
        let saved_index = toast
            .as_ref()
            .and_then(|toast| toast.clip.as_ref())
            .and_then(|path| self.snapshot.clips.iter().position(|clip| &clip.path == path));
        let actions_w = if saved_index.is_some() {
            self.px(180)
        } else {
            0
        };
        let text_rect = Rect::new(
            bar.left + self.px(28),
            bar.top,
            bar.right - self.px(20) - actions_w,
            bar.bottom,
        );
        match toast {
            Some(toast) => {
                let color = match toast.kind {
                    super::task::ToastKind::Error => palette.danger,
                    super::task::ToastKind::Success => palette.success,
                    super::task::ToastKind::Info => palette.text_soft,
                };
                p.label(self.fonts.small, &toast.text, text_rect, color);
            }
            None => {
                let hint = if self.snapshot.running {
                    "F8 zapisuje klip, Ctrl+F szuka, Ctrl+1..4 zmienia stronę, ‹ › i Delete działają na karcie klipu."
                } else {
                    "Bufor jest wyłączony — uruchom go, żeby zapisywać klipy z ostatnich sekund."
                };
                p.label(self.fonts.small, hint, text_rect, palette.text_muted);
            }
        }
        // Po zapisie klipu: „Otwórz” i „Przytnij” od razu na pasku.
        if let Some(index) = saved_index {
            let y = bar.top + self.px(5);
            let h = self.px(24);
            let trim_w = self.px(84);
            let trim = Rect::new(
                bar.right - self.px(12) - trim_w,
                y,
                bar.right - self.px(12),
                y + h,
            );
            self.button(
                p,
                trim,
                "Przytnij",
                Action::OpenClipDetail(index),
                super::widgets::ButtonKind::Primary,
                true,
                None,
            );
            let open_w = self.px(76);
            self.button(
                p,
                Rect::new(trim.left - self.px(6) - open_w, y, trim.left - self.px(6), y + h),
                "Otwórz",
                Action::OpenClip(index),
                super::widgets::ButtonKind::Ghost,
                true,
                None,
            );
        }
    }

    // ------------------------------------------------------------------ strony

    pub fn draw_page(&mut self, p: &mut Painter, content: Rect) {
        let palette = self.palette;
        p.fill(
            Rect::new(content.left, content.top, content.right, content.bottom),
            palette.window,
        );
        let area = self.page_area(content);
        let title_rect = Rect::new(area.left, area.top, area.right, area.top + self.px(34));
        p.label(self.fonts.display, self.page.title(), title_rect, palette.text);
        let subtitle_rect = Rect::new(
            area.left,
            title_rect.bottom - self.px(2),
            area.right,
            title_rect.bottom + self.px(20),
        );
        p.label(
            self.fonts.body,
            self.page.subtitle(),
            subtitle_rect,
            palette.text_muted,
        );
        let body = Rect::new(
            area.left,
            subtitle_rect.bottom + self.px(14),
            area.right,
            area.bottom,
        );
        match self.page {
            Page::Home => self.draw_home(p, body),
            Page::Clips => self.draw_clips(p, body),
            Page::Albums => self.draw_albums(p, body),
            Page::Clip => self.draw_clip(p, body),
            Page::Games => self.draw_games(p, body),
            Page::Settings => self.draw_settings(p, body),
            Page::Updates => self.draw_updates(p, body),
            Page::Logs => self.draw_logs(p, body),
        }
        self.draw_menu(p, content);
    }

    /// Rozwinięte menu filtra biblioteki — rysowane nad treścią, zamykane klikiem obok.
    fn draw_menu(&mut self, p: &mut Painter, content: Rect) {
        let Some(kind) = self.popup else {
            return;
        };
        let palette = self.palette;
        let anchor = self.menu_anchors[match kind {
            MenuKind::Games => 0,
            MenuKind::Visibility => 1,
            MenuKind::Sort => 2,
        }];
        if anchor.width() <= 0 {
            return;
        }
        let row_h = self.px(30);
        let mut items: Vec<(String, Action, bool)> = Vec::new();
        match kind {
            MenuKind::Games => {
                items.push((
                    "Wszystkie gry".to_string(),
                    Action::SetGameFilter(None),
                    self.game_filter.is_none(),
                ));
                let mut games: Vec<String> = self
                    .snapshot
                    .clips
                    .iter()
                    .map(|clip| clip.game.clone())
                    .filter(|game| !game.is_empty())
                    .collect();
                games.sort_by_key(|game| game.to_lowercase());
                games.dedup();
                for game in games {
                    let active = self
                        .game_filter
                        .as_ref()
                        .map(|current| current.eq_ignore_ascii_case(&game))
                        .unwrap_or(false);
                    items.push((game.clone(), Action::SetGameFilter(Some(game)), active));
                }
            }
            MenuKind::Visibility => {
                for option in [Visibility::All, Visibility::OnDevice, Visibility::Shared] {
                    items.push((
                        option.title().to_string(),
                        Action::SetVisibility(option),
                        self.visibility == option,
                    ));
                }
            }
            MenuKind::Sort => {
                for option in [
                    Sort::Newest,
                    Sort::Oldest,
                    Sort::Largest,
                    Sort::Longest,
                    Sort::Title,
                ] {
                    items.push((
                        option.title().to_string(),
                        Action::SetSort(option),
                        self.sort == option,
                    ));
                }
            }
        }
        items.push(("Zamknij".to_string(), Action::CloseMenu, false));

        let width = self.px(232);
        let height = row_h * items.len() as i32 + self.px(12);
        let top = (anchor.bottom + self.px(6)).min(content.bottom - height - self.px(8));
        let panel = Rect::new(
            (anchor.right - width).max(content.left),
            top,
            ((anchor.right - width).max(content.left) + width).min(content.right),
            top + height,
        );
        // Klik poza menu zamyka je (rejestrowany przed pozycjami, więc pozycje wygrywają).
        self.hit(self.client, Action::CloseMenu, true);
        p.card(
            panel,
            self.px(10),
            palette.surface,
            palette.border_strong,
        );
        let mut y = panel.top + self.px(6);
        for (label, action, active) in items {
            let row = Rect::new(
                panel.left + self.px(6),
                y,
                panel.right - self.px(6),
                y + row_h,
            );
            let hover = self.hit(row, action, true);
            if hover > 0.01 {
                p.round_fill(row, self.px(6), palette.hover);
            }
            if active {
                p.dot(
                    Point {
                        x: row.left + self.px(9),
                        y: row.top + row_h / 2,
                    },
                    self.px(3),
                    palette.accent,
                );
            }
            p.label(
                self.fonts.body,
                &label,
                Rect::new(row.left + self.px(20), row.top, row.right, row.bottom),
                if active { palette.text } else { palette.text_soft },
            );
            y += row_h;
        }
    }

    /// Tekst „x z y klipów” przy pasku biblioteki.
    fn library_count_text(&self) -> String {
        let total = match self.album {
            Some(Album::Trash) => self.snapshot.trash.len(),
            _ => self.snapshot.clips.len(),
        };
        let filtered = match self.album {
            Some(Album::Trash) => self
                .snapshot
                .trash
                .iter()
                .filter(|clip| album_matches(Album::Trash, clip))
                .count(),
            _ => self
                .snapshot
                .clips
                .iter()
                .filter(|clip| match self.album {
                    Some(album) => album_matches(album, clip),
                    None => true,
                })
                .filter(|clip| match &self.game_filter {
                    Some(game) => clip.game.eq_ignore_ascii_case(game),
                    None => true,
                })
                .filter(|clip| match self.visibility {
                    Visibility::All => true,
                    Visibility::OnDevice => !clip.shared,
                    Visibility::Shared => clip.shared,
                })
                .count(),
        };
        if filtered == total {
            format!("{total} klipów")
        } else {
            format!("{filtered} z {total} klipów")
        }
    }

    /// Strona „Gry”: wykrywanie gier i profile per gra.
    fn draw_games(&mut self, p: &mut Painter, area: Rect) {
        let palette = self.palette;
        let detect = self.snapshot.engine.game_detect;
        let card = Rect::new(area.left, area.top, area.right, area.top + self.px(72));
        self.card(p, card);
        p.label(
            self.fonts.body_strong,
            "Nazwa klipu z okna gry",
            Rect::new(card.left + self.px(16), card.top + self.px(14), card.right - self.px(140), card.top + self.px(36)),
            palette.text,
        );
        p.label(
            self.fonts.small,
            "Klip dostaje tytuł gry, w której byłeś, zamiast daty i godziny.",
            Rect::new(card.left + self.px(16), card.top + self.px(38), card.right - self.px(140), card.top + self.px(60)),
            palette.text_muted,
        );
        let toggle = Rect::new(
            card.right - self.px(72),
            card.top + self.px(20),
            card.right - self.px(16),
            card.top + self.px(52),
        );
        self.toggle(p, toggle, detect, Action::ToggleGameDetect);

        // Auto-klip: gotowe ustawienia gier, ścieżka logu i włącznik z paska tytułu.
        let auto_card = Rect::new(
            area.left,
            card.bottom + self.px(12),
            area.right,
            card.bottom + self.px(236),
        );
        self.card(p, auto_card);
        let auto_on = self.snapshot.engine.auto_clip_enabled;
        let preset = crate::auto_clip::preset_for_rules(&self.snapshot.engine.auto_clip_rules);
        p.label(
            self.fonts.body_strong,
            "Auto-klip z logu gry",
            Rect::new(
                auto_card.left + self.px(16),
                auto_card.top + self.px(12),
                auto_card.right - self.px(140),
                auto_card.top + self.px(34),
            ),
            palette.text,
        );
        p.label(
            self.fonts.small,
            "Gdy w logu gry pojawi się zabicie, zapisuje ostatnie sekundy — bez naciskania F8.",
            Rect::new(
                auto_card.left + self.px(16),
                auto_card.top + self.px(36),
                auto_card.right - self.px(140),
                auto_card.top + self.px(58),
            ),
            palette.text_muted,
        );
        self.toggle(
            p,
            Rect::new(
                auto_card.right - self.px(72),
                auto_card.top + self.px(18),
                auto_card.right - self.px(16),
                auto_card.top + self.px(50),
            ),
            auto_on,
            Action::ToggleAutoClip,
        );

        let row_h = self.px(28);
        let mut ax = auto_card.left + self.px(16);
        let row_y = auto_card.top + self.px(68);
        p.label(
            self.fonts.small,
            "Długość:",
            Rect::new(ax, row_y, ax + self.px(68), row_y + row_h),
            palette.text_soft,
        );
        ax += self.px(72);
        for seconds in [15.0, 30.0, 60.0] {
            let label = format!("{:.0} s", seconds);
            let width = p.text_width(self.fonts.small, &label) + self.px(24);
            self.button(
                p,
                Rect::new(ax, row_y, ax + width, row_y + row_h),
                &label,
                Action::SetAutoClipSeconds(seconds),
                if (self.snapshot.engine.auto_clip_seconds - seconds).abs() < 0.1 {
                    super::widgets::ButtonKind::Primary
                } else {
                    super::widgets::ButtonKind::Ghost
                },
                true,
                None,
            );
            ax += width + self.px(8);
        }
        self.button(
            p,
            Rect::new(
                auto_card.right - self.px(132),
                row_y,
                auto_card.right - self.px(16),
                row_y + row_h,
            ),
            "Konfiguracja",
            Action::OpenConfigFile,
            super::widgets::ButtonKind::Ghost,
            true,
            None,
        );

        // Gotowe zestawy reguł: kliknięcie wpisuje je do medal.toml.
        let preset_y = auto_card.top + self.px(106);
        let mut px = auto_card.left + self.px(16);
        p.label(
            self.fonts.small,
            "Gotowa gra:",
            Rect::new(px, preset_y, px + self.px(80), preset_y + row_h),
            palette.text_soft,
        );
        px += self.px(84);
        for item in crate::auto_clip::PRESETS {
            let width = p.text_width(self.fonts.small, item.label) + self.px(24);
            if px + width > auto_card.right - self.px(16) {
                break;
            }
            self.button(
                p,
                Rect::new(px, preset_y, px + width, preset_y + row_h),
                item.label,
                Action::ApplyAutoClipPreset(item.id.to_string()),
                if preset.map(|current| current.id) == Some(item.id) {
                    super::widgets::ButtonKind::Primary
                } else {
                    super::widgets::ButtonKind::Ghost
                },
                true,
                None,
            );
            px += width + self.px(8);
        }
        let own_w = p.text_width(self.fonts.small, "Własne reguły") + self.px(24);
        if px + own_w <= auto_card.right - self.px(16) {
            self.button(
                p,
                Rect::new(px, preset_y, px + own_w, preset_y + row_h),
                "Własne reguły",
                Action::OpenConfigFile,
                if preset.is_none() {
                    super::widgets::ButtonKind::Primary
                } else {
                    super::widgets::ButtonKind::Ghost
                },
                true,
                None,
            );
        }

        // Ścieżka do logu (plik albo folder) + natychmiastowa informacja, co wykryto.
        let log_y = auto_card.top + self.px(146);
        let log_h = self.px(32);
        p.label(
            self.fonts.small,
            "Log gry:",
            Rect::new(
                auto_card.left + self.px(16),
                log_y,
                auto_card.left + self.px(80),
                log_y + log_h,
            ),
            palette.text_soft,
        );
        let check_w = self.px(92);
        let log_value = self.snapshot.engine.auto_clip_log.clone();
        self.text_field(
            p,
            Rect::new(
                auto_card.left + self.px(84),
                log_y,
                auto_card.right - check_w - self.px(24),
                log_y + log_h,
            ),
            super::app::Field::AutoClipLog,
            &log_value,
            "Plik .log albo folder z logami",
            Action::Edit(super::app::Field::AutoClipLog),
        );
        self.button(
            p,
            Rect::new(
                auto_card.right - check_w - self.px(16),
                log_y,
                auto_card.right - self.px(16),
                log_y + log_h,
            ),
            "Sprawdź",
            Action::CheckAutoClipLog,
            super::widgets::ButtonKind::Ghost,
            true,
            None,
        );
        let active_log = crate::auto_clip::active_log_file(Path::new(
            self.snapshot.engine.auto_clip_log.trim(),
        ));
        let status = match (&active_log, preset) {
            (Some(path), _) => format!(
                "Gotowy log: {} — auto-klip zacznie działać po restarcie bufora.",
                path.display()
            ),
            (None, Some(item)) => item.hint.to_string(),
            (None, None) => String::from("Wybierz gotową grę powyżej albo wklej ścieżkę do logu."),
        };
        p.label(
            self.fonts.small,
            &status,
            Rect::new(
                auto_card.left + self.px(16),
                auto_card.top + self.px(190),
                auto_card.right - self.px(16),
                auto_card.top + self.px(216),
            ),
            if active_log.is_some() {
                palette.success
            } else {
                palette.text_muted
            },
        );

        // Nagłówek listy profili + dodawanie gry z fokusu.
        let list_top = auto_card.bottom + self.px(18);
        let header = Rect::new(area.left, list_top, area.right, list_top + self.px(34));
        p.label(
            self.fonts.subtitle,
            "Ustawienia dla gier",
            Rect::new(header.left, header.top, header.right - self.px(240), header.bottom),
            palette.text,
        );
        let add_w = self.px(230);
        self.button(
            p,
            Rect::new(header.right - add_w, header.top, header.right, header.bottom),
            "Dodaj grę z okna",
            Action::AddGameProfile,
            super::widgets::ButtonKind::Primary,
            true,
            Some(Icon::Gamepad),
        );

        let rows_top = header.bottom + self.px(12);
        let profiles = self.snapshot.engine.profiles.clone();
        if profiles.is_empty() {
            let empty = Rect::new(area.left, rows_top, area.right, rows_top + self.px(120));
            self.card(p, empty);
            p.label_center(
                self.fonts.body_strong,
                "Brak profili — jedna konfiguracja dla wszystkich gier",
                Rect::new(empty.left, empty.top + self.px(30), empty.right, empty.top + self.px(56)),
                palette.text_soft,
            );
            p.label_center(
                self.fonts.small,
                "Uruchom grę i kliknij „Dodaj grę z okna”. Wtedy np. CS2 może mieć 120 fps, a RPG 60.",
                Rect::new(empty.left + self.px(16), empty.top + self.px(58), empty.right - self.px(16), empty.top + self.px(88)),
                palette.text_muted,
            );
            return;
        }

        let row_h = self.px(56);
        let mut y = rows_top;
        for (index, profile) in profiles.iter().enumerate() {
            if y + row_h > area.bottom {
                break;
            }
            let row = Rect::new(area.left, y, area.right, y + row_h);
            p.card(row, self.px(10), palette.surface, palette.border);
            p.label(
                self.fonts.body_strong,
                &profile.process,
                Rect::new(row.left + self.px(16), row.top + self.px(8), row.right - self.px(420), row.top + self.px(32)),
                palette.text,
            );
            p.label(
                self.fonts.small,
                &profile.describe(),
                Rect::new(row.left + self.px(16), row.top + self.px(30), row.right - self.px(420), row.bottom - self.px(6)),
                palette.text_muted,
            );
            let button_h = self.px(30);
            let top = row.top + (row_h - button_h) / 2;
            let remove = Rect::new(row.right - self.px(104), top, row.right - self.px(16), top + button_h);
            let fps = Rect::new(remove.left - self.px(96), top, remove.left - self.px(8), top + button_h);
            let quality = Rect::new(fps.left - self.px(112), top, fps.left - self.px(8), top + button_h);
            self.button(
                p,
                quality,
                &format!("CQ {}", profile.quality.unwrap_or(self.snapshot.engine.quality)),
                Action::CycleProfileQuality(index),
                super::widgets::ButtonKind::Ghost,
                true,
                None,
            );
            self.button(
                p,
                fps,
                &format!("{} fps", profile.fps.unwrap_or(self.snapshot.engine.fps)),
                Action::CycleProfileFps(index),
                super::widgets::ButtonKind::Ghost,
                true,
                None,
            );
            self.button(
                p,
                remove,
                "Usuń",
                Action::RemoveProfile(profile.process.clone()),
                super::widgets::ButtonKind::Ghost,
                true,
                Some(Icon::Trash),
            );
            y += row_h + self.px(8);
        }
    }

    /// Kreator pierwszego uruchomienia — przykrywa treść, dopóki nie skończy.
    pub fn draw_onboarding(&mut self, p: &mut Painter, content: Rect) {
        if self.settings.onboarded || self.selftest {
            return;
        }
        let palette = self.palette;
        // Tło blokujące kliknięcia w strony pod spodem.
        self.hit(content, Action::Noop, true);
        let width = self.px(520).min(content.width() - self.px(24));
        let height = self.px(360).min(content.height() - self.px(24));
        let card = Rect::new(
            content.left + (content.width() - width) / 2,
            content.top + (content.height() - height) / 2,
            content.left + (content.width() + width) / 2,
            content.top + (content.height() + height) / 2,
        );
        p.card(card, self.px(14), palette.surface, palette.border_strong);
        self.hit(card, Action::Noop, true);

        let step = self.onboarding_step;
        let titles = ["Jak zapisywać klipy?", "Jak dobry ma być obraz?", "Gotowe"];
        p.label(
            self.fonts.title,
            titles[step as usize],
            Rect::new(card.left + self.px(24), card.top + self.px(20), card.right - self.px(24), card.top + self.px(48)),
            palette.text,
        );
        p.label(
            self.fonts.small,
            &format!("Krok {} z 3", step + 1),
            Rect::new(card.left + self.px(24), card.top + self.px(46), card.right - self.px(24), card.top + self.px(68)),
            palette.text_muted,
        );

        let body_top = card.top + self.px(80);
        match step {
            0 => {
                p.label(
                    self.fonts.body,
                    "Klawisz zapisuje ostatnie sekundy z bufora — bez zatrzymywania gry.",
                    Rect::new(card.left + self.px(24), body_top, card.right - self.px(24), body_top + self.px(24)),
                    palette.text_soft,
                );
                let mut x = card.left + self.px(24);
                for key in ["F8", "F9", "F10", "F12"] {
                    let width = self.px(64);
                    let rect = Rect::new(x, body_top + self.px(34), x + width, body_top + self.px(68));
                    let chosen = self.onboard_hotkey == key;
                    self.button(
                        p,
                        rect,
                        key,
                        Action::OnbHotkey(key.to_string()),
                        if chosen {
                            super::widgets::ButtonKind::Primary
                        } else {
                            super::widgets::ButtonKind::Ghost
                        },
                        true,
                        None,
                    );
                    x += width + self.px(8);
                }
                p.label(
                    self.fonts.body_strong,
                    "Długość bufora",
                    Rect::new(card.left + self.px(24), body_top + self.px(86), card.right - self.px(24), body_top + self.px(108)),
                    palette.text,
                );
                let mut x = card.left + self.px(24);
                for seconds in [30.0, 60.0, 120.0] {
                    let width = self.px(88);
                    let rect = Rect::new(x, body_top + self.px(114), x + width, body_top + self.px(148));
                    let chosen = (self.onboard_buffer - seconds).abs() < 0.5;
                    self.button(
                        p,
                        rect,
                        &format!("{:.0} s", seconds),
                        Action::OnbBuffer(seconds),
                        if chosen {
                            super::widgets::ButtonKind::Primary
                        } else {
                            super::widgets::ButtonKind::Ghost
                        },
                        true,
                        None,
                    );
                    x += width + self.px(8);
                }
            }
            1 => {
                p.label(
                    self.fonts.body,
                    "CQ = jakość. Niżej znaczy ostrzej, ale większe pliki.",
                    Rect::new(card.left + self.px(24), body_top, card.right - self.px(24), body_top + self.px(24)),
                    palette.text_soft,
                );
                let mut x = card.left + self.px(24);
                for (quality, label) in [(18u32, "18 · maksymalna"), (21, "21 · zalecana"), (24, "24 · lekka")] {
                    let width = self.px(140);
                    let rect = Rect::new(x, body_top + self.px(34), x + width, body_top + self.px(74));
                    let chosen = self.onboard_quality == quality;
                    self.button(
                        p,
                        rect,
                        label,
                        Action::OnbQuality(quality),
                        if chosen {
                            super::widgets::ButtonKind::Primary
                        } else {
                            super::widgets::ButtonKind::Ghost
                        },
                        true,
                        None,
                    );
                    x += width + self.px(8);
                }
                p.label(
                    self.fonts.small,
                    &format!("Bufor: {:.0} s · klawisz: {} · CQ {}", self.onboard_buffer, self.onboard_hotkey, self.onboard_quality),
                    Rect::new(card.left + self.px(24), body_top + self.px(88), card.right - self.px(24), body_top + self.px(112)),
                    palette.text_muted,
                );
            }
            _ => {
                p.label(
                    self.fonts.body,
                    "Ustawienia zapisują się w medal.toml. Możesz je zmienić w każdej chwili.",
                    Rect::new(card.left + self.px(24), body_top, card.right - self.px(24), body_top + self.px(48)),
                    palette.text_soft,
                );
                p.label(
                    self.fonts.small,
                    &format!(
                        "{} zapisuje ostatnie {:.0} s, CQ {}, gra w nazwie klipu: {}.",
                        self.onboard_hotkey,
                        self.onboard_buffer,
                        self.onboard_quality,
                        if self.snapshot.engine.game_detect { "tak" } else { "nie" }
                    ),
                    Rect::new(card.left + self.px(24), body_top + self.px(52), card.right - self.px(24), body_top + self.px(96)),
                    palette.text_muted,
                );
            }
        }

        // Nawigacja kreatora.
        let button_h = self.px(34);
        let bottom = card.bottom - self.px(20) - button_h;
        let skip = Rect::new(card.left + self.px(24), bottom, card.left + self.px(120), bottom + button_h);
        self.button(
            p,
            skip,
            "Pomiń",
            Action::OnboardingSkip,
            super::widgets::ButtonKind::Link,
            true,
            None,
        );
        let width = self.px(160);
        let start = Rect::new(card.right - self.px(24) - width, bottom, card.right - self.px(24), bottom + button_h);
        match step {
            0 | 1 => self.button(
                p,
                start,
                "Dalej",
                Action::OnboardingNext,
                super::widgets::ButtonKind::Primary,
                true,
                None,
            ),
            _ => {
                let back = Rect::new(start.left - self.px(8) - self.px(150), bottom, start.left - self.px(8), bottom + button_h);
                self.button(
                    p,
                    back,
                    "Zapisz bez startu",
                    Action::OnbFinish(false),
                    super::widgets::ButtonKind::Ghost,
                    true,
                    None,
                );
                self.button(
                    p,
                    start,
                    "Zapisz i uruchom",
                    Action::OnbFinish(true),
                    super::widgets::ButtonKind::Primary,
                    true,
                    Some(Icon::Play),
                );
            }
        }
    }

    fn draw_home(&mut self, p: &mut Painter, area: Rect) {
        let palette = self.palette;
        // Pasek nagrywania jak w Medal: po lewej gra (albo „Czekam na grę”),
        // po prawej klawisz zapisu i stan bufora.
        let bar_h = self.px(44);
        let bar = Rect::new(area.left, area.top, area.right, area.top + bar_h);
        self.card(p, bar);
        let game = self
            .snapshot
            .game
            .clone()
            .unwrap_or_else(|| "Czekam na grę".to_string());
        let waiting = self.snapshot.game.is_none();
        p.dot(
            Point {
                x: bar.left + self.px(18),
                y: bar.top + bar_h / 2,
            },
            self.px(4),
            if waiting { palette.text_muted } else { palette.accent },
        );
        p.label(
            self.fonts.body_strong,
            &game,
            Rect::new(
                bar.left + self.px(30),
                bar.top,
                bar.right - self.px(260),
                bar.top + bar_h,
            ),
            if waiting { palette.text_muted } else { palette.text },
        );
        let save_label = format!("Zapisz klip  {}", self.snapshot.hotkey);
        let save_w = p.text_width(self.fonts.body, &save_label) + self.px(30);
        let save_rect = Rect::new(
            bar.right - save_w - self.px(12),
            bar.top + self.px(7),
            bar.right - self.px(12),
            bar.bottom - self.px(7),
        );
        self.button(
            p,
            save_rect,
            &save_label,
            Action::Save,
            super::widgets::ButtonKind::Primary,
            self.snapshot.running,
            None,
        );

        // Szybki zapis wybranej długości jednym kliknięciem (15 / 30 / 60 s).
        let running = self.snapshot.running;
        let quick_h = self.px(28);
        let quick_top = bar.bottom + self.px(10);
        let label = "Zapisz szybko:";
        let label_w = p.text_width(self.fonts.small, label) + self.px(10);
        p.label(
            self.fonts.small,
            label,
            Rect::new(
                area.left + self.px(4),
                quick_top,
                area.left + label_w,
                quick_top + quick_h,
            ),
            palette.text_muted,
        );
        let mut qx = area.left + label_w;
        for seconds in [15.0, 30.0, 60.0] {
            let text = format!("{} s", seconds as u32);
            let w = p.text_width(self.fonts.small, &text) + self.px(22);
            self.button(
                p,
                Rect::new(qx, quick_top, qx + w, quick_top + quick_h),
                &text,
                Action::SaveSeconds(seconds),
                super::widgets::ButtonKind::Ghost,
                running,
                None,
            );
            qx += w + self.px(8);
        }

        let mut area = area;
        area.top = quick_top + quick_h + self.px(12);
        let status_card = Rect::new(area.left, area.top, area.right, area.top + self.px(96));
        self.card(p, status_card);

        let dot_x = status_card.left + self.px(24);
        let dot_y = status_card.top + self.px(32);
        p.dot(
            Point { x: dot_x, y: dot_y },
            self.px(5),
            if running { palette.success } else { palette.text_muted },
        );
        let headline = if running { "Bufor działa" } else { "Bufor zatrzymany" };
        p.label(
            self.fonts.subtitle,
            headline,
            Rect::new(
                dot_x + self.px(16),
                status_card.top + self.px(18),
                status_card.right - self.px(320),
                status_card.top + self.px(44),
            ),
            palette.text,
        );
        let detail = if running {
            let status = self.snapshot.status.clone().unwrap_or_default();
            format!(
                "{} w pamięci · {} · {:.0} fps · {} kb/s",
                human_bytes(status.ring_bytes),
                human_ms(status.span_ms),
                status.fps,
                status.bitrate_kbps
            )
        } else if let Some(error) = &self.snapshot.status_error {
            format!("Silnik nie odpowiada: {error}")
        } else {
            format!(
                "Bufor {} s · enkoder {} · klawisz {}",
                self.snapshot.buffer_seconds,
                self.snapshot.encoder,
                self.snapshot.hotkey
            )
        };
        p.text(
            self.fonts.small,
            &detail,
            Rect::new(
                dot_x + self.px(16),
                status_card.top + self.px(44),
                status_card.right - self.px(300),
                status_card.top + self.px(84),
            ),
            palette.text_muted,
            win32::DT_LEFT | win32::DT_TOP | win32::DT_WORDBREAK,
        );
        // Enkoder programowy obciąża CPU całego komputera, nie tylko gry —
        // mówimy o tym wprost zamiast zostawiać użytkownika z „laguje”.
        if running {
            let pipeline = self
                .snapshot
                .status
                .as_ref()
                .map(|status| status.encoder.clone())
                .unwrap_or_default();
            if software_encoder(&pipeline) {
                p.label(
                    self.fonts.small,
                    "Enkoder programowy (CPU) — uruchom `medal setup`, żeby wybrać sprzętowy.",
                    Rect::new(
                        dot_x + self.px(16),
                        status_card.top + self.px(66),
                        status_card.right - self.px(300),
                        status_card.top + self.px(88),
                    ),
                    palette.warning,
                );
            }
        }

        // Akcje po prawej stronie karty.
        let button_h = self.px(34);
        let save_w = self.px(132);
        let save = Rect::new(
            status_card.right - self.px(16) - save_w,
            status_card.top + (self.px(96) - button_h) / 2,
            status_card.right - self.px(16),
            status_card.top + (self.px(96) + button_h) / 2,
        );
        self.button(
            p,
            save,
            "Zapisz klip",
            Action::Save,
            super::widgets::ButtonKind::Primary,
            running,
            Some(Icon::Save),
        );
        let toggle_w = self.px(150);
        let toggle = Rect::new(
            save.left - self.px(10) - toggle_w,
            save.top,
            save.left - self.px(10),
            save.bottom,
        );
        if running {
            self.button(
                p,
                toggle,
                "Zatrzymaj bufor",
                Action::StopEngine,
                super::widgets::ButtonKind::Ghost,
                true,
                Some(Icon::Stop),
            );
        } else {
            let starting = self.engine_starting;
            self.button(
                p,
                toggle,
                if starting { "Startuję…" } else { "Uruchom bufor" },
                Action::StartEngine,
                super::widgets::ButtonKind::Ghost,
                !starting,
                Some(Icon::Play),
            );
        }

        // Karta problemu: pokazuje się, dopóki coś jest naprawdę zepsute
        // (brak FFmpeg, martwy silnik) — z akcją naprawy zamiast tylko tosta.
        let mut stats_top = status_card.bottom + self.px(16);
        if let Some(problem) = self.problem.clone() {
            let card_h = self.px(112);
            let problem_card = Rect::new(area.left, stats_top, area.right, stats_top + card_h);
            p.card(problem_card, self.px(12), palette.surface, palette.warning);
            p.label(
                self.fonts.body_strong,
                "Coś nie działa — oto co zrobić",
                Rect::new(
                    problem_card.left + self.px(18),
                    problem_card.top + self.px(10),
                    problem_card.right - self.px(18),
                    problem_card.top + self.px(32),
                ),
                palette.warning,
            );
            p.text(
                self.fonts.small,
                &problem,
                Rect::new(
                    problem_card.left + self.px(18),
                    problem_card.top + self.px(34),
                    problem_card.right - self.px(18),
                    problem_card.top + self.px(74),
                ),
                palette.text_soft,
                win32::DT_LEFT | win32::DT_TOP | win32::DT_WORDBREAK,
            );
            let button_h = self.px(30);
            let mut bx = problem_card.right - self.px(18);
            for (label, action, kind) in [
                ("Ukryj", Action::DismissProblem, super::widgets::ButtonKind::Ghost),
                ("Instrukcja", Action::OpenFfmpegGuide, super::widgets::ButtonKind::Ghost),
                ("winget", Action::FixFfmpegWinget, super::widgets::ButtonKind::Ghost),
                ("Pobierz FFmpeg", Action::FixFfmpeg, super::widgets::ButtonKind::Primary),
            ] {
                let width = p.text_width(self.fonts.body, label) + self.px(36);
                let rect = Rect::new(
                    bx - width,
                    problem_card.bottom - button_h - self.px(10),
                    bx,
                    problem_card.bottom - self.px(10),
                );
                self.button(p, rect, label, action, kind, true, None);
                bx -= width + self.px(8);
            }
            stats_top = problem_card.bottom + self.px(16);
        }

        // Cztery kafelki ze statystykami.
        let gap = self.px(12);
        let tile_w = (area.width() - gap * 3) / 4;
        let tile_h = self.px(78);
        let status = self.snapshot.status.clone().unwrap_or_default();
        let tiles: [(&str, String); 4] = [
            ("Bufor", human_ms(status.span_ms)),
            ("Bitrate", format!("{} kb/s", status.bitrate_kbps)),
            ("Kodowanie", format!("{:.0} fps", status.fps)),
            ("Klipy", format!("{}", self.snapshot.clips.len())),
        ];
        for (index, (label, value)) in tiles.iter().enumerate() {
            let tile = Rect::new(
                area.left + (tile_w + gap) * index as i32,
                stats_top,
                area.left + (tile_w + gap) * index as i32 + tile_w,
                stats_top + tile_h,
            );
            self.card(p, tile);
            p.label(
                self.fonts.small,
                label,
                Rect::new(tile.left + self.px(16), tile.top + self.px(10), tile.right - self.px(12), tile.top + self.px(30)),
                palette.text_muted,
            );
            p.label(
                self.fonts.title,
                value,
                Rect::new(tile.left + self.px(16), tile.top + self.px(30), tile.right - self.px(12), tile.bottom - self.px(8)),
                palette.text,
            );
        }

        // Druga linia akcji.
        let actions_top = stats_top + tile_h + self.px(16);
        let action_h = self.px(34);
        let mut x = area.left;
        let entries: [(&str, Action, Icon); 4] = [
            ("Odśwież", Action::Refresh, Icon::Refresh),
            ("Folder klipów", Action::OpenClipsFolder, Icon::Folder),
            ("Log silnika", Action::OpenEngineLog, Icon::External),
            ("Dziennik", Action::Nav(Page::Logs), Icon::Logs),
        ];
        for (label, action, icon) in entries {
            let width = p.text_width(self.fonts.body, label) + self.px(56);
            let rect = Rect::new(x, actions_top, x + width, actions_top + action_h);
            self.button(
                p,
                rect,
                label,
                action,
                super::widgets::ButtonKind::Ghost,
                true,
                Some(icon),
            );
            x += width + self.px(10);
        }

        // Ostatnie klipy.
        let list_top = actions_top + action_h + self.px(20);
        p.label(
            self.fonts.body_strong,
            "Ostatnie klipy",
            Rect::new(area.left, list_top, area.right, list_top + self.px(22)),
            palette.text_soft,
        );
        let rows_top = list_top + self.px(28);
        if self.snapshot.clips.is_empty() {
            let empty = Rect::new(area.left, rows_top, area.right, rows_top + self.px(92));
            p.card(empty, self.px(10), palette.surface_alt, palette.border);
            p.label_center(
                self.fonts.body,
                "Brak klipów. Uruchom bufor i naciśnij klawisz zapisu w grze.",
                Rect::new(empty.left + self.px(16), empty.top, empty.right - self.px(16), empty.bottom),
                palette.text_muted,
            );
            return;
        }
        let mut y = rows_top;
        let row_h = self.px(52);
        let recent = self.snapshot.clips.clone();
        for (index, clip) in recent.iter().take(4).enumerate() {
            let row = Rect::new(area.left, y, area.right, y + row_h);
            p.card(row, self.px(10), palette.surface, palette.border);
            let name = clip
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| clip.title.clone());
            p.label(
                self.fonts.body_strong,
                &name,
                Rect::new(row.left + self.px(16), row.top + self.px(8), row.right - self.px(120), row.top + self.px(30)),
                palette.text,
            );
            let meta = format!(
                "{} · {:.1} s · {}",
                clip.created,
                clip.seconds,
                human_bytes(clip.bytes)
            );
            p.label(
                self.fonts.small,
                &meta,
                Rect::new(row.left + self.px(16), row.top + self.px(28), row.right - self.px(120), row.bottom),
                palette.text_muted,
            );
            let open = Rect::new(
                row.right - self.px(104),
                row.top + (row_h - self.px(28)) / 2,
                row.right - self.px(16),
                row.top + (row_h + self.px(28)) / 2,
            );
            self.button(
                p,
                open,
                "Otwórz",
                Action::OpenClip(index),
                super::widgets::ButtonKind::Ghost,
                true,
                None,
            );
            y += row_h + self.px(8);
            if y + row_h > area.bottom {
                break;
            }
        }
    }

    /// Strona „Albumy”: kolekcje liczone z metadanych klipów.
    fn draw_albums(&mut self, p: &mut Painter, area: Rect) {
        let palette = self.palette;
        let albums = [
            Album::Recent,
            Album::Favorites,
            Album::Shared,
            Album::Large,
            Album::Long,
            Album::Trash,
        ];
        let gap = self.px(16);
        let cards = 3;
        let card_w = ((area.right - area.left) - gap * (cards - 1)) / cards;
        let card_h = self.px(112);
        let mut x = area.left;
        let mut y = area.top;
        let mut column = 0;
        let albums_len = albums.len();
        for album in albums {
            let pool = if album == Album::Trash {
                &self.snapshot.trash
            } else {
                &self.snapshot.clips
            };
            let count = pool.iter().filter(|clip| album_matches(album, clip)).count();
            let rect = Rect::new(x, y, x + card_w, y + card_h);
            x += card_w + gap;
            column += 1;
            if column == cards {
                column = 0;
                y += card_h + gap;
                x = area.left;
            }
            self.card(p, rect);
            p.label(
                self.fonts.body_strong,
                album.title(),
                Rect::new(rect.left + self.px(16), rect.top + self.px(16), rect.right - self.px(16), rect.top + self.px(40)),
                palette.text,
            );
            p.label(
                self.fonts.small,
                album.subtitle(),
                Rect::new(rect.left + self.px(16), rect.top + self.px(42), rect.right - self.px(16), rect.top + self.px(66)),
                palette.text_muted,
            );
            p.label(
                self.fonts.subtitle,
                &format!("{} klipów", count),
                Rect::new(rect.left + self.px(16), rect.top + self.px(70), rect.right - self.px(16), rect.top + self.px(96)),
                if count > 0 { palette.text_soft } else { palette.text_muted },
            );
            self.hit(
                rect,
                Action::OpenAlbum(album),
                matches!(self.album, Some(active) if active == album),
            );
        }
        let rows = (albums_len + cards as usize - 1) / cards as usize;
        let info_top = area.top + rows as i32 * (card_h + gap) + self.px(2);
        let info = Rect::new(area.left, info_top, area.right, info_top + self.px(76));
        self.card(p, info);
        p.label(
            self.fonts.body,
            "Albumy nie kopiują plików — to widoki na Twoją bibliotekę.",
            Rect::new(info.left + self.px(16), info.top + self.px(14), info.right - self.px(16), info.top + self.px(36)),
            palette.text_soft,
        );
        p.label(
            self.fonts.small,
            &format!("Wszystkie klipy: {}. Kliknij album, żeby zawęzić bibliotekę.", self.snapshot.clips.len()),
            Rect::new(info.left + self.px(16), info.top + self.px(40), info.right - self.px(16), info.top + self.px(62)),
            palette.text_muted,
        );
    }

    fn draw_clips(&mut self, p: &mut Painter, area: Rect) {
        let palette = self.palette;
        self.scroll_max = 0.0;
        let toolbar_h = self.px(34);
        let chips_h = self.px(30);

        // Rząd 1: szukanie po lewej, filtry po prawej (jak pasek biblioteki w Medal).
        let filter_h = self.px(34);
        let games_label = match &self.game_filter {
            Some(game) => format!("Gra: {game}"),
            None => "Wszystkie gry".to_string(),
        };
        let visibility_label = format!("Widoczność: {}", self.visibility.title());
        let sort_label = format!("Sortuj: {}", self.sort.title());
        let mut right = area.right;
        let mut anchors = [Rect::new(0, 0, 0, 0); 3];
        for (slot, (label, kind)) in [
            (sort_label.as_str(), MenuKind::Sort),
            (visibility_label.as_str(), MenuKind::Visibility),
            (games_label.as_str(), MenuKind::Games),
        ]
        .iter()
        .enumerate()
        {
            let width = p.text_width(self.fonts.body, label) + self.px(38);
            let rect = Rect::new(right - width, area.top, right, area.top + filter_h);
            self.button(
                p,
                rect,
                label,
                Action::ToggleMenu(*kind),
                if self.popup == Some(*kind) {
                    super::widgets::ButtonKind::Primary
                } else {
                    super::widgets::ButtonKind::Ghost
                },
                true,
                Some(Icon::Chevron),
            );
            anchors[2 - slot] = rect;
            right -= width + self.px(8);
        }
        self.menu_anchors = anchors;

        // Szukanie zajmuje resztę miejsca po lewej (min. 160 px).
        let search_w = (right - area.left).max(self.px(120));
        let search_rect = Rect::new(area.left, area.top, area.left + search_w, area.top + toolbar_h);
        let search_value = self.search.clone();
        self.text_field(
            p,
            search_rect,
            super::app::Field::Search,
            &search_value,
            "Szukaj klipów, gier…",
            Action::Edit(super::app::Field::Search),
        );

        // Rząd 2: akcje narzędziowe i aktywne filtry jako chipy.
        let chips_top = area.top + toolbar_h + self.px(10);
        let mut x = area.left;
        for (label, action, icon) in [
            ("Odśwież", Action::Refresh, Icon::Refresh),
            ("Folder klipów", Action::OpenClipsFolder, Icon::Folder),
        ] {
            let width = p.text_width(self.fonts.small, label) + self.px(46);
            let rect = Rect::new(x, chips_top, x + width, chips_top + chips_h);
            self.button(
                p,
                rect,
                label,
                action,
                super::widgets::ButtonKind::Ghost,
                true,
                Some(icon),
            );
            x += width + self.px(8);
        }
        let mut chips: Vec<(String, Action)> = Vec::new();
        if let Some(album) = self.album {
            chips.push((format!("Album: {}", album.title()), Action::ClearAlbum));
        }
        if let Some(game) = self.game_filter.clone() {
            chips.push((format!("Gra: {game}"), Action::SetGameFilter(None)));
        }
        if self.visibility != Visibility::All {
            chips.push((
                format!("Widoczność: {}", self.visibility.title()),
                Action::SetVisibility(Visibility::All),
            ));
        }
        if !chips.is_empty() || !self.search.is_empty() {
            chips.push(("Wyczyść filtry".to_string(), Action::ClearFilters));
        }
        for (label, action) in chips {
            let width = p.text_width(self.fonts.small, &label) + self.px(28);
            if x + width > area.right {
                break;
            }
            let rect = Rect::new(x, chips_top, x + width, chips_top + chips_h);
            self.button(
                p,
                rect,
                &label,
                action,
                super::widgets::ButtonKind::Ghost,
                true,
                None,
            );
            x += width + self.px(8);
        }
        p.label_right(
            self.fonts.small,
            &self.library_count_text(),
            Rect::new(area.right - self.px(180), chips_top, area.right, chips_top + chips_h),
            palette.text_muted,
        );
        let filter = self.search.trim().to_lowercase();

        let list_top = chips_top + chips_h + self.px(14);
        let (source, trash_mode) = match self.album {
            Some(Album::Trash) => (self.snapshot.trash.clone(), true),
            _ => (self.snapshot.clips.clone(), false),
        };
        if source.is_empty() {
            let empty = Rect::new(area.left, list_top, area.right, list_top + self.px(160));
            self.card(p, empty);
            let (title, hint) = if trash_mode {
                (
                    "Kosz jest pusty",
                    "Usunięte klipy trafiają tutaj i można je przywrócić.".to_string(),
                )
            } else {
                (
                    "Tu pojawią się Twoje klipy",
                    format!(
                        "Uruchom bufor i naciśnij {}, a potem wróć tutaj. Katalog: {}",
                        self.snapshot.hotkey,
                        self.snapshot.output_dir.display()
                    ),
                )
            };
            p.label_center(
                self.fonts.subtitle,
                title,
                Rect::new(empty.left, empty.top + self.px(46), empty.right, empty.top + self.px(74)),
                palette.text_soft,
            );
            p.label_center(
                self.fonts.small,
                &hint,
                Rect::new(empty.left + self.px(16), empty.top + self.px(76), empty.right - self.px(16), empty.top + self.px(104)),
                palette.text_muted,
            );
            return;
        }

        // Siatka kart: miniatura 16:9 + tytuł + meta (jak w bibliotece medala).
        let gap = self.px(16);
        let min_card = self.px(216);
        let available = (area.right - area.left).max(min_card);
        let columns = ((available + gap) / (min_card + gap)).max(1) as usize;
        let card_w = ((available - gap * (columns as i32 - 1)) / columns as i32).max(min_card);
        let thumb_h = ((card_w as f32) * 9.0 / 16.0).round() as i32;
        let card_h = thumb_h + self.px(52);

        // Filtr biblioteki: album (kolekcja), gra, widoczność, szukanie — potem sortowanie.
        let game_filter = self.game_filter.clone();
        let visibility = self.visibility;
        let mut all: Vec<share::ClipEntry> = source
            .iter()
            .filter(|clip| match self.album {
                Some(album) => album_matches(album, clip),
                None => true,
            })
            .filter(|clip| match &game_filter {
                Some(game) => clip.game.eq_ignore_ascii_case(game),
                None => true,
            })
            .filter(|clip| match visibility {
                Visibility::All => true,
                Visibility::OnDevice => !clip.shared,
                Visibility::Shared => clip.shared,
            })
            .cloned()
            .collect();
        sort_clips(&mut all, self.sort);
        let total_all = all.len();
        let (clips, origins): (Vec<share::ClipEntry>, Vec<usize>) = if filter.is_empty() {
            // Bez filtra wystarczy jedna kopia listy (było: dwie na każdą klatkę).
            (all.clone(), (0..total_all).collect())
        } else {
            all.iter()
                .enumerate()
                .filter(|(_, clip)| {
                    let stem = clip
                        .path
                        .file_stem()
                        .map(|stem| stem.to_string_lossy().to_lowercase())
                        .unwrap_or_default();
                    clip.title.to_lowercase().contains(&filter)
                        || clip.game.to_lowercase().contains(&filter)
                        || stem.contains(&filter)
                })
                .map(|(index, clip)| (clip.clone(), index))
                .unzip()
        };
        let total = clips.len();
        if total == 0 {
            // Filtr nic nie znalazł — to nie to samo, co pusta biblioteka.
            let empty = Rect::new(area.left, list_top, area.right, list_top + self.px(140));
            self.card(p, empty);
            p.label_center(
                self.fonts.subtitle,
                "Nic nie znaleziono",
                Rect::new(empty.left, empty.top + self.px(38), empty.right, empty.top + self.px(66)),
                palette.text_soft,
            );
            p.label_center(
                self.fonts.small,
                &format!(
                    "Brak klipów pasujących do „{}”. Wyczyść filtr, aby zobaczyć wszystkie {}.",
                    self.search, total_all
                ),
                Rect::new(empty.left + self.px(16), empty.top + self.px(68), empty.right - self.px(16), empty.top + self.px(96)),
                palette.text_muted,
            );
            return;
        }
        let rows = (total + columns - 1) / columns;
        let visible_rows = (((area.bottom - list_top) / (card_h + gap)).max(1)) as usize;
        self.scroll_max = rows.saturating_sub(visible_rows) as f32 * (card_h + gap) as f32;
        self.scroll = self.scroll.clamp(0.0, self.scroll_max);
        let first_row = ((self.scroll / (card_h + gap) as f32) as usize).min(rows.saturating_sub(1));
        let start_index = first_row * columns;

        let mut y = list_top;
        let mut index = start_index;
        while index < total && index < start_index + visible_rows * columns {
            let mut column = 0;
            while column < columns && index < total {
                let clip = &clips[index];
                let card = Rect::new(
                    area.left + column as i32 * (card_w + gap),
                    y,
                    area.left + column as i32 * (card_w + gap) + card_w,
                    y + card_h,
                );
                let origin = origins[index];
                let card_action = if trash_mode {
                    Action::RestoreClip(origin)
                } else {
                    Action::OpenClipDetail(origin)
                };
                let hover = self.hit(card, card_action, true);
                let border = if self.selected_clip == Some(index) {
                    palette.accent
                } else if hover > 0.5 {
                    palette.border_strong
                } else {
                    palette.border
                };
                p.card(card, self.px(12), palette.surface, border);

                // Miniatura (JPEG obok klipu, dekodowany raz i cache'owany).
                let thumb_rect = Rect::new(
                    card.left + self.px(6),
                    card.top + self.px(6),
                    card.right - self.px(6),
                    card.top + self.px(6) + thumb_h,
                );
                p.round_fill(thumb_rect, self.px(8), palette.surface_alt);
                let thumb_path = clip.path.with_extension("jpg");
                match self.thumbnails.get(&thumb_path) {
                    Some(image) => super::image::draw_cover(p.hdc, image, thumb_rect),
                    None => {
                        let center = Point {
                            x: thumb_rect.left + thumb_rect.width() / 2,
                            y: thumb_rect.top + thumb_rect.height() / 2,
                        };
                        p.dot(center, self.px(18), palette.surface);
                        p.play_triangle(
                            Rect::new(center.x - self.px(7), center.y - self.px(9), center.x + self.px(9), center.y + self.px(9)),
                            palette.text_muted,
                        );
                    }
                }

                // Czas na miniaturze (prawy dolny róg).
                let badge_text = human_ms((clip.seconds * 1000.0) as u64);
                let badge_w = p.text_width(self.fonts.small, &badge_text) + self.px(14);
                let badge = Rect::new(
                    thumb_rect.right - badge_w - self.px(8),
                    thumb_rect.bottom - self.px(24),
                    thumb_rect.right - self.px(8),
                    thumb_rect.bottom - self.px(6),
                );
                p.round_fill(badge, self.px(4), palette.window);
                p.label_center(self.fonts.small, &badge_text, badge, palette.text);

                // Nazwa gry (lewy górny róg) — medal pokazuje ją na miniaturze.
                let game = if clip.game.is_empty() { "Bez gry" } else { clip.game.as_str() };
                let game_rect = Rect::new(
                    thumb_rect.left + self.px(8),
                    thumb_rect.top + self.px(6),
                    thumb_rect.right - self.px(10),
                    thumb_rect.top + self.px(24),
                );
                p.label(self.fonts.small, game, game_rect, palette.text_soft);

                if trash_mode {
                    p.label_right(
                        self.fonts.small,
                        "Przywróć",
                        Rect::new(
                            thumb_rect.left + self.px(8),
                            thumb_rect.bottom - self.px(26),
                            thumb_rect.right - self.px(8),
                            thumb_rect.bottom - self.px(8),
                        ),
                        palette.text_soft,
                    );
                } else {
                    // Gwiazdka „ulubione” (album Ulubione) w prawym górnym rogu miniatury.
                    let star = Rect::new(
                        thumb_rect.right - self.px(30),
                        thumb_rect.top + self.px(6),
                        thumb_rect.right - self.px(8),
                        thumb_rect.top + self.px(28),
                    );
                    let star_hover = self.hit(star, Action::ToggleFavorite(origin), true);
                    let fill = if clip.favorite {
                        palette.accent
                    } else if star_hover > 0.5 {
                        palette.hover
                    } else {
                        palette.window
                    };
                    p.card(star, self.px(6), fill, palette.border);
                    p.dot(
                        Point {
                            x: star.left + star.width() / 2,
                            y: star.top + star.height() / 2,
                        },
                        self.px(3),
                        if clip.favorite { palette.window } else { palette.text_muted },
                    );
                }

                // Tytuł i data pod miniaturą.
                let title = clip
                    .path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_else(|| clip.title.clone());
                p.label(
                    self.fonts.body_strong,
                    &title,
                    Rect::new(
                        card.left + self.px(12),
                        thumb_rect.bottom + self.px(8),
                        card.right - self.px(12),
                        thumb_rect.bottom + self.px(30),
                    ),
                    palette.text,
                );
                let meta = format!("{} · {}", clip.created, human_bytes(clip.bytes));
                p.label(
                    self.fonts.small,
                    &meta,
                    Rect::new(
                        card.left + self.px(12),
                        thumb_rect.bottom + self.px(28),
                        card.right - self.px(12),
                        card.bottom - self.px(6),
                    ),
                    palette.text_muted,
                );

                index += 1;
                column += 1;
            }
            y += card_h + gap;
        }
    }

    /// Karta jednego klipu: duża miniatura, metadane i akcje.
    fn draw_clip(&mut self, p: &mut Painter, area: Rect) {
        let palette = self.palette;
        let clips = self.snapshot.clips.clone();
        let index = match self.selected_clip {
            Some(index) if index < clips.len() => index,
            _ => {
                let empty = Rect::new(area.left, area.top, area.right, area.top + self.px(140));
                self.card(p, empty);
                p.label_center(
                    self.fonts.subtitle,
                    "Nie wybrano klipu",
                    Rect::new(empty.left, empty.top + self.px(40), empty.right, empty.top + self.px(68)),
                    palette.text_soft,
                );
                let back = Rect::new(
                    empty.left + (empty.width() - self.px(160)) / 2,
                    empty.top + self.px(80),
                    empty.left + (empty.width() + self.px(160)) / 2,
                    empty.top + self.px(114),
                );
                self.button(
                    p,
                    back,
                    "Wróć do biblioteki",
                    Action::BackToClips,
                    super::widgets::ButtonKind::Primary,
                    true,
                    None,
                );
                return;
            }
        };
        let clip = clips[index].clone();

        // Górny pasek: powrót, strzałki poprzedni/następny, akcje (jak w Medal).
        let bar_h = self.px(34);
        self.button(
            p,
            Rect::new(area.left, area.top, area.left + self.px(120), area.top + bar_h),
            "← Biblioteka",
            Action::BackToClips,
            super::widgets::ButtonKind::Ghost,
            true,
            None,
        );
        let nav_w = self.px(34);
        let mut nav_x = area.left + self.px(126);
        for (label, action, enabled) in [
            ("‹", Action::PrevClip, index > 0),
            ("›", Action::NextClip, index + 1 < clips.len()),
        ] {
            let rect = Rect::new(nav_x, area.top, nav_x + nav_w, area.top + bar_h);
            self.button(
                p,
                rect,
                label,
                action,
                super::widgets::ButtonKind::Ghost,
                enabled,
                None,
            );
            nav_x += nav_w + self.px(6);
        }
        let mut right = area.right;
        let favorite_label = if clip.favorite {
            "W ulubionych"
        } else {
            "Ulubione"
        };
        let favorite_w = p.text_width(self.fonts.body, favorite_label) + self.px(56);
        self.button(
            p,
            Rect::new(right - favorite_w, area.top, right, area.top + bar_h),
            favorite_label,
            Action::ToggleFavorite(index),
            super::widgets::ButtonKind::Ghost,
            true,
            Some(Icon::Check),
        );
        right -= favorite_w + self.px(8);
        for (label, action, kind, icon, enabled) in [
            (
                "Udostępnij",
                Action::ShareClip(index),
                super::widgets::ButtonKind::Primary,
                Some(Icon::External),
                true,
            ),
            (
                "Kopiuj",
                Action::CopyShareLink(index),
                super::widgets::ButtonKind::Ghost,
                Some(Icon::Copy),
                clip.shared,
            ),
            (
                "Wycofaj",
                Action::UnshareClip(index),
                super::widgets::ButtonKind::Ghost,
                Some(Icon::External),
                clip.shared,
            ),
            (
                "Otwórz",
                Action::OpenClip(index),
                super::widgets::ButtonKind::Ghost,
                Some(Icon::Play),
                true,
            ),
            (
                "Folder",
                Action::RevealClip(index),
                super::widgets::ButtonKind::Ghost,
                Some(Icon::Folder),
                true,
            ),
            (
                "Usuń",
                Action::DeleteClip(index),
                super::widgets::ButtonKind::Ghost,
                Some(Icon::Trash),
                true,
            ),
        ] {
            let width = p.text_width(self.fonts.body, label) + self.px(56);
            let rect = Rect::new(right - width, area.top, right, area.top + bar_h);
            self.button(p, rect, label, action, kind, enabled, icon);
            right -= width + self.px(8);
        }

        // Podgląd 16:9 po lewej: klatka odtwarzania albo miniatura klipu.
        let preview_top = area.top + bar_h + self.px(14);
        let preview_h = ((area.bottom - preview_top - self.px(322)).max(self.px(150)) as f32 * 0.8) as i32;
        let preview_w = ((preview_h as f32) * 16.0 / 9.0) as i32;
        let preview_w = preview_w.min(area.width() - self.px(320)).max(self.px(200));
        let preview = Rect::new(area.left, preview_top, area.left + preview_w, preview_top + preview_h);
        p.round_fill(preview, self.px(12), palette.surface_alt);
        let playing_this = self.player_path.as_ref() == Some(&clip.path);
        if playing_this {
            if let Some(frame) = self.player_frame.clone() {
                super::image::draw_frame(p.hdc, &frame, preview);
            }
        }
        if !playing_this || self.player_frame.is_none() {
            if let Some(image) = self.thumbnails.get(&clip.path.with_extension("jpg")) {
                super::image::draw_cover(p.hdc, image, preview);
            } else {
                p.play_triangle(
                    Rect::new(
                        preview.left + preview.width() / 2 - self.px(16),
                        preview.top + preview.height() / 2 - self.px(20),
                        preview.left + preview.width() / 2 + self.px(20),
                        preview.top + preview.height() / 2 + self.px(20),
                    ),
                    palette.text_muted,
                );
            }
        }
        // Kliknięcie w obraz włącza/wstrzymuje odtwarzanie w oknie.
        self.hit(preview, Action::TogglePlay, true);

        // Pasek odtwarzacza: Odtwórz/Pauza, Zapętl i klikalny pasek postępu.
        let ctrl_top = preview.bottom + self.px(10);
        let ctrl_h = self.px(30);
        let play_label = if self.player_playing { "Pauza" } else { "Odtwórz" };
        let play_w = p.text_width(self.fonts.small, play_label) + self.px(28);
        self.button(
            p,
            Rect::new(preview.left, ctrl_top, preview.left + play_w, ctrl_top + ctrl_h),
            play_label,
            Action::TogglePlay,
            super::widgets::ButtonKind::Primary,
            true,
            if self.player_playing { Some(Icon::Stop) } else { Some(Icon::Play) },
        );
        let loop_label = if self.player_loop { "Zapętlone" } else { "Zapętl" };
        let loop_w = p.text_width(self.fonts.small, loop_label) + self.px(24);
        self.toggle_chip(
            p,
            Rect::new(
                preview.left + play_w + self.px(8),
                ctrl_top,
                preview.left + play_w + self.px(8) + loop_w,
                ctrl_top + ctrl_h,
            ),
            loop_label,
            Action::TogglePlayerLoop,
            self.player_loop,
        );
        let time_label = format!(
            "{}:{:02} / {}:{:02}",
            (self.player_position.max(0.0) as u32) / 60,
            (self.player_position.max(0.0) as u32) % 60,
            (clip.seconds.max(0.0) as u32) / 60,
            (clip.seconds.max(0.0) as u32) % 60
        );
        let time_w = p.text_width(self.fonts.small, &time_label) + self.px(10);
        let track = Rect::new(
            preview.left + play_w + self.px(8) + loop_w + self.px(12),
            ctrl_top + self.px(11),
            preview.right - time_w,
            ctrl_top + ctrl_h - self.px(11),
        );
        if track.width() > self.px(20) {
            p.round_fill(track, self.px(3), palette.surface_alt);
            let ratio = if self.player_duration > 0.0 {
                (self.player_position / self.player_duration).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let filled = Rect::new(
                track.left,
                track.top,
                track.left + ((track.width() as f32 * ratio as f32).round() as i32),
                track.bottom,
            );
            if filled.width() > 0 {
                p.round_fill(filled, self.px(3), palette.accent);
            }
            for step in 0..20 {
                let seg = Rect::new(
                    track.left + (track.width() * step) / 20,
                    ctrl_top,
                    track.left + (track.width() * (step + 1)) / 20,
                    ctrl_top + ctrl_h,
                );
                self.hit(seg, Action::PlayerSeek((step as f64 + 0.5) / 20.0), true);
            }
        }
        p.label_right(
            self.fonts.small,
            &time_label,
            Rect::new(preview.right - time_w, ctrl_top, preview.right, ctrl_top + ctrl_h),
            palette.text_muted,
        );

        // Metadane po prawej.
        let info = Rect::new(preview.right + self.px(24), preview.top, area.right, preview.bottom);
        let title = clip
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| clip.title.clone());
        p.label(
            self.fonts.title,
            &title,
            Rect::new(info.left, info.top, info.right, info.top + self.px(28)),
            palette.text,
        );
        let game = if clip.game.is_empty() { "Bez gry" } else { clip.game.as_str() };
        let mut y = info.top + self.px(34);
        for (label, value) in [
            ("Gra", game.to_string()),
            ("Data", clip.created.clone()),
            ("Długość", format!("{:.1} s", clip.seconds)),
            ("Rozmiar", human_bytes(clip.bytes)),
            ("Plik", clip.path.display().to_string()),
        ] {
            p.label(
                self.fonts.small,
                label,
                Rect::new(info.left, y, info.left + self.px(70), y + self.px(18)),
                palette.text_muted,
            );
            p.label(
                self.fonts.body,
                &value,
                Rect::new(info.left + self.px(76), y - self.px(3), info.right, y + self.px(20)),
                palette.text_soft,
            );
            y += self.px(24);
        }

        // Historia publikacji (dzieje z LocalAppData — linki z wcześniejszych wysłań).
        let history: Vec<crate::upload::Publication> = self
            .snapshot
            .publications
            .iter()
            .filter(|entry| entry.clip == clip.path.display().to_string())
            .cloned()
            .take(6)
            .collect();
        if !history.is_empty() {
            y += self.px(16);
            self.card(p, Rect::new(info.left, y, info.right, y + self.px(24) + self.px(26) * history.len() as i32));
            p.label(
                self.fonts.body_strong,
                &format!("Dzieje publikacji ({})", history.len()),
                Rect::new(info.left + self.px(16), y + self.px(10), info.right - self.px(16), y + self.px(28)),
                palette.text,
            );
            let mut hy = y + self.px(32);
            for entry in &history {
                let url = entry.url.clone();
                p.label(
                    self.fonts.small,
                    &entry.at,
                    Rect::new(info.left + self.px(16), hy, info.left + self.px(150), hy + self.px(18)),
                    palette.text_muted,
                );
                p.label(
                    self.fonts.small,
                    &format!("{} · {}", crate::fsutil::human_bytes(entry.bytes), url),
                    Rect::new(info.left + self.px(166), hy - self.px(2), info.right - self.px(16), hy + self.px(20)),
                    palette.text_soft,
                );
                hy += self.px(26);
            }
        }

        // Edytor: oś czasu z uchwytami (przeciąganie) + akcje pod spodem.
        let trim_top = ctrl_top + ctrl_h + self.px(14);
        let trim = Rect::new(area.left, trim_top, area.right, trim_top + self.px(268));
        self.card(p, trim);
        p.label(
            self.fonts.body_strong,
            "Przytnij klip",
            Rect::new(trim.left + self.px(16), trim.top + self.px(12), trim.right - self.px(16), trim.top + self.px(32)),
            palette.text,
        );
        p.label_right(
            self.fonts.small,
            &format!("{:.1} s – {:.1} s  ·  {:.1} s", self.trim_from, self.trim_to, (self.trim_to - self.trim_from).max(0.0)),
            Rect::new(trim.right - self.px(320), trim.top + self.px(12), trim.right - self.px(16), trim.top + self.px(32)),
            palette.text_muted,
        );
        let range = Rect::new(
            trim.left + self.px(16),
            trim.top + self.px(44),
            trim.right - self.px(16),
            trim.top + self.px(78),
        );
        // Oś czasu trzymamy w `trim_range` — z niej `update_trim_from_cursor`
        // liczy czas przy przeciąganiu uchwytów myszą.
        self.trim_range = range;
        // Pasek 8 klatek z klipu (.powstaje w tle po otwarciu karty).
        let strip = self.thumbnails.get(&share::storyboard_path(&clip.path));
        match strip {
            Some(image) => super::image::draw_strip(p.hdc, image, range, 8),
            None => p.round_fill(range, self.px(4), palette.surface_alt),
        }
        let duration = clip.seconds.max(0.1);
        let from_ratio = (self.trim_from / duration).clamp(0.0, 1.0) as f32;
        let to_ratio = (self.trim_to / duration).clamp(0.0, 1.0) as f32;
        let width_px = range.width() as f32;
        let start_x = range.left + (width_px * from_ratio) as i32;
        let end_x = range.left + (width_px * to_ratio.max(from_ratio + 0.02)) as i32;
        if strip.is_some() {
            // Na zdjęciach podglądu zaznaczamy wycinek ramką, żeby nie zasłaniać klatek.
            let line = self.px(2).max(1);
            p.line_ex(start_x, range.top, end_x, range.top, palette.accent, line);
            p.line_ex(start_x, range.bottom - line, end_x, range.bottom - line, palette.accent, line);
        } else {
            p.round_fill(Rect::new(start_x, range.top, end_x, range.bottom), self.px(4), palette.accent);
        }
        // Uchwyty: pionowe słupki, które można złapać myszą i przeciągnąć.
        let knob_w = self.px(6);
        for (x, handle) in [
            (start_x, Action::TrimHandleStart),
            (end_x, Action::TrimHandleEnd),
        ] {
            let rect = Rect::new(
                x - knob_w - self.px(5),
                range.top - self.px(4),
                x + knob_w + self.px(5),
                range.bottom + self.px(4),
            );
            let hover = self.hit(rect, handle, true);
            let color = if hover > 0.3 {
                palette.text
            } else {
                palette.text_soft
            };
            p.round_fill(
                Rect::new(
                    x - knob_w / 2,
                    range.top - self.px(4),
                    x + (knob_w + 1) / 2,
                    range.bottom + self.px(4),
                ),
                self.px(3),
                color,
            );
        }
        // Pod osią: szybkie zakresy po lewej, akcje po prawej.
        let mut x = trim.left + self.px(16);
        let options: [(f64, &str); 4] = [
            (5.0, "5 s"),
            (15.0, "15 s"),
            (30.0, "30 s"),
            (clip.seconds, "Całość"),
        ];
        for (seconds, label) in options {
            let width = p.text_width(self.fonts.small, label) + self.px(24);
            let rect = Rect::new(x, trim.top + self.px(88), x + width, trim.top + self.px(116));
            self.button(p, rect, label, Action::SetTrim(seconds), super::widgets::ButtonKind::Ghost, true, None);
            x += width + self.px(6);
        }
        let valid = self.trim_to > self.trim_from + 0.2;
        let cut_w = p.text_width(self.fonts.body, "Odetnij") + self.px(56);
        let cut = Rect::new(
            trim.right - cut_w - self.px(16),
            trim.top + self.px(88),
            trim.right - self.px(16),
            trim.top + self.px(116),
        );
        self.button(
            p,
            cut,
            "Odetnij",
            Action::TrimClip(index),
            super::widgets::ButtonKind::Primary,
            valid,
            Some(Icon::Save),
        );
        let gif_w = p.text_width(self.fonts.body, "GIF") + self.px(48);
        let gif = Rect::new(cut.left - gif_w - self.px(8), cut.top, cut.left - self.px(8), cut.bottom);
        self.button(
            p,
            gif,
            "GIF",
            Action::GifClip(index),
            super::widgets::ButtonKind::Ghost,
            valid,
            None,
        );
        let poster_w = p.text_width(self.fonts.body, "Okładka") + self.px(48);
        let poster = Rect::new(
            gif.left - poster_w - self.px(8),
            cut.top,
            gif.left - self.px(8),
            cut.bottom,
        );
        self.button(
            p,
            poster,
            "Okładka",
            Action::PosterClip(index),
            super::widgets::ButtonKind::Ghost,
            true,
            None,
        );

        // Opcje eksportu: dokładność cięcia i głośność.
        let opt_y = trim.top + self.px(126);
        let opt_h = self.px(26);
        let mut ox = trim.left + self.px(16);
        let precise_label = "Dokładne cięcie";
        let w = p.text_width(self.fonts.small, precise_label) + self.px(24);
        self.toggle_chip(
            p,
            Rect::new(ox, opt_y, ox + w, opt_y + opt_h),
            precise_label,
            Action::ToggleTrimPrecise,
            self.trim_precise,
        );
        ox += w + self.px(16);
        p.label(
            self.fonts.small,
            "Głośność:",
            Rect::new(ox, opt_y, ox + self.px(70), opt_y + opt_h),
            palette.text_soft,
        );
        ox += self.px(74);
        for pct in [50_u32, 100, 150] {
            let label = format!("{}%", pct);
            let w = p.text_width(self.fonts.small, &label) + self.px(22);
            self.button(
                p,
                Rect::new(ox, opt_y, ox + w, opt_y + opt_h),
                &label,
                Action::SetTrimVolume(pct),
                if self.trim_volume == pct {
                    super::widgets::ButtonKind::Primary
                } else {
                    super::widgets::ButtonKind::Ghost
                },
                true,
                None,
            );
            ox += w + self.px(6);
        }

        // Dźwięk: wszystkie ścieżki, tylko gra, tylko mikrofon, bez dźwięku.
        let audio_y = trim.top + self.px(162);
        let mut ax = trim.left + self.px(16);
        p.label(
            self.fonts.small,
            "Dźwięk:",
            Rect::new(ax, audio_y, ax + self.px(64), audio_y + opt_h),
            palette.text_soft,
        );
        ax += self.px(68);
        use crate::share::AudioMode;
        let mut modes = vec![AudioMode::All, AudioMode::GameOnly];
        if self.snapshot.engine.audio_separate {
            modes.push(AudioMode::MicOnly);
        }
        modes.push(AudioMode::Mute);
        for mode in modes {
            let label = mode.label();
            let w = p.text_width(self.fonts.small, label) + self.px(22);
            if ax + w > trim.right - self.px(16) {
                break;
            }
            self.button(
                p,
                Rect::new(ax, audio_y, ax + w, audio_y + opt_h),
                label,
                Action::SetTrimAudio(mode),
                if self.trim_audio == mode {
                    super::widgets::ButtonKind::Primary
                } else {
                    super::widgets::ButtonKind::Ghost
                },
                true,
                None,
            );
            ax += w + self.px(6);
        }
        if !self.snapshot.engine.audio_separate {
            p.label(
                self.fonts.small,
                "Tylko mikrofon: audio.mix = separate",
                Rect::new(ax + self.px(8), audio_y, trim.right - self.px(16), audio_y + opt_h),
                palette.text_muted,
            );
        }

        // Prędkość wycinka i usuwanie zaznaczonego fragmentu.
        let edit_y = trim.top + self.px(198);
        let mut ex = trim.left + self.px(16);
        p.label(
            self.fonts.small,
            "Prędkość:",
            Rect::new(ex, edit_y, ex + self.px(74), edit_y + opt_h),
            palette.text_soft,
        );
        ex += self.px(78);
        for speed in [0.5_f64, 1.0, 2.0] {
            let label = if speed == 1.0 {
                String::from("1×")
            } else {
                format!("{:.1}×", speed)
            };
            let w = p.text_width(self.fonts.small, &label) + self.px(24);
            self.button(
                p,
                Rect::new(ex, edit_y, ex + w, edit_y + opt_h),
                &label,
                Action::SetTrimSpeed(speed),
                if (self.trim_speed - speed).abs() < 0.01 {
                    super::widgets::ButtonKind::Primary
                } else {
                    super::widgets::ButtonKind::Ghost
                },
                true,
                None,
            );
            ex += w + self.px(8);
        }
        let remove_w = p.text_width(self.fonts.small, "Usuń zaznaczone") + self.px(24);
        self.button(
            p,
            Rect::new(
                trim.right - remove_w - self.px(16),
                edit_y,
                trim.right - self.px(16),
                edit_y + opt_h,
            ),
            "Usuń zaznaczone",
            Action::CutMiddle(index),
            super::widgets::ButtonKind::Ghost,
            valid,
            None,
        );

        // Opcjonalny podpis w rogu zapisywanego klipu.
        let cap_y = trim.top + self.px(234);
        let cap_h = self.px(28);
        p.label(
            self.fonts.small,
            "Napis:",
            Rect::new(
                trim.left + self.px(16),
                cap_y,
                trim.left + self.px(72),
                cap_y + cap_h,
            ),
            palette.text_soft,
        );
        let caption = self.clip_caption.clone();
        self.text_field(
            p,
            Rect::new(
                trim.left + self.px(76),
                cap_y,
                trim.right - self.px(210),
                cap_y + cap_h,
            ),
            super::app::Field::ClipCaption,
            &caption,
            "np. ACE 1v5 (puste = bez napisu)",
            Action::Edit(super::app::Field::ClipCaption),
        );
        let pos_label = if self.caption_top { "U góry" } else { "U dołu" };
        let pos_w = p.text_width(self.fonts.small, pos_label) + self.px(24);
        self.toggle_chip(
            p,
            Rect::new(
                trim.right - pos_w - self.px(16),
                cap_y,
                trim.right - self.px(16),
                cap_y + cap_h,
            ),
            pos_label,
            Action::ToggleCaptionTop,
            !self.caption_top,
        );

        // Pasek dolny: ścieżka + stan.
        let footer = Rect::new(trim.bottom + self.px(12), trim.bottom + self.px(12), area.right, area.bottom);
        p.label(
            self.fonts.small,
            &format!("Katalog klipów: {}", self.snapshot.output_dir.display()),
            Rect::new(area.left, footer.top, area.right, footer.top + self.px(20)),
            palette.text_muted,
        );
    }

    /// Ustawienia z sekcjami jak w Medal: Nagrywanie / Aplikacja / Aktualizacje / Dziennik.
    fn draw_settings(&mut self, p: &mut Painter, area: Rect) {
        let palette = self.palette;
        let tab_h = self.px(34);
        let mut x = area.left;
        for (index, label) in ["Nagrywanie", "Aplikacja", "Aktualizacje", "Dziennik"]
            .iter()
            .enumerate()
        {
            let width = p.text_width(self.fonts.body, label) + self.px(34);
            let rect = Rect::new(x, area.top, x + width, area.top + tab_h);
            let active = self.settings_section == index;
            self.button(
                p,
                rect,
                label,
                Action::SettingsSection(index),
                if active {
                    super::widgets::ButtonKind::Primary
                } else {
                    super::widgets::ButtonKind::Ghost
                },
                true,
                None,
            );
            x += width + self.px(8);
        }
        let body = Rect::new(
            area.left,
            area.top + tab_h + self.px(16),
            area.right,
            area.bottom,
        );
        let _ = palette;
        match self.settings_section {
            1 => self.draw_settings_appearance(p, body),
            2 => self.draw_updates(p, body),
            3 => self.draw_logs(p, body),
            _ => self.draw_settings_recording(p, body),
        }
    }

    /// Ustawienia → Nagrywanie: silnik, klawisz, jakość, chmura.
    fn draw_settings_recording(&mut self, p: &mut Painter, area: Rect) {
        let palette = self.palette;
        let mut y = area.top;
        let row_h = self.px(58);
        let _ = palette;
        // Silnik i chmura: pola tekstowe edytowane w miejscu (Enter = zapis).
        let field_row_h = self.px(52);
        let engine_card = Rect::new(area.left, y, area.right, y + field_row_h * 4 + self.px(44));
        self.card(p, engine_card);
        p.label(
            self.fonts.subtitle,
            "Silnik i chmura",
            Rect::new(
                engine_card.left + self.px(18),
                engine_card.top + self.px(10),
                engine_card.right - self.px(18),
                engine_card.top + self.px(34),
            ),
            palette.text,
        );
        p.label(
            self.fonts.small,
            "Enter zatwierdza, Escape anuluje, klik poza polem zapisuje.",
            Rect::new(
                engine_card.left + self.px(18),
                engine_card.top + self.px(32),
                engine_card.right - self.px(18),
                engine_card.top + self.px(50),
            ),
            palette.text_muted,
        );
        let engine_rows: [(super::app::Field, &str, String, &str); 4] = [
            (
                super::app::Field::Hotkey,
                "Klawisz zapisu",
                self.snapshot.engine.hotkey.clone(),
                "F8",
            ),
            (
                super::app::Field::UploadUrl,
                "Adres wysyłki",
                self.snapshot.engine.upload_url.clone(),
                "https://…",
            ),
            (
                super::app::Field::UploadKey,
                "Klucz API",
                self.snapshot.engine.upload_key.clone(),
                "klucz z panelu",
            ),
            (
                super::app::Field::UploadBucket,
                "Bucket",
                self.snapshot.engine.upload_bucket.clone(),
                "klipsy",
            ),
        ];
        let mut row_y = engine_card.top + self.px(46);
        for (field, label, value, placeholder) in engine_rows {
            let row = Rect::new(engine_card.left, row_y, engine_card.right, row_y + field_row_h);
            p.label(
                self.fonts.body,
                label,
                Rect::new(row.left + self.px(18), row.top, row.right - self.px(340), row.bottom),
                palette.text_soft,
            );
            let field_rect = Rect::new(
                row.right - self.px(330),
                row.top + self.px(9),
                row.right - self.px(18),
                row.top + self.px(9) + self.px(34),
            );
            self.text_field(p, field_rect, field, &value, placeholder, Action::Edit(field));
            row_y += field_row_h;
        }
        y = engine_card.bottom + self.px(12);

        // Jakosci obrazu: presety jakosci jak w oryginalnym kliencie Medal.
        let preset_card = Rect::new(area.left, y, area.right, y + self.px(118));
        self.card(p, preset_card);
        p.label(
            self.fonts.subtitle,
            "Jakość obrazu",
            Rect::new(
                preset_card.left + self.px(18),
                preset_card.top + self.px(10),
                preset_card.right - self.px(18),
                preset_card.top + self.px(34),
            ),
            palette.text,
        );
        let presets: [(&str, &str, &str); 5] = [
            ("medal", "Medal", "Stały bitrate · zalecany"),
            ("medium", "Medium", "Słaba jakość · małe pliki"),
            ("high", "High", "Jak Medal · ostrzejsze"),
            ("very_high", "Very High", "Wysoka jakość"),
            ("ultra", "Ultra", "Największa jakość"),
        ];
        let col_w = (preset_card.width() - self.px(36) - self.px(8) * 4) / 5;
        let mut x = preset_card.left + self.px(18);
        for (value, title, desc) in presets {
            let rect = Rect::new(x, preset_card.top + self.px(42), x + col_w, preset_card.top + self.px(98));
            let chosen = self.snapshot.engine.quality_preset == value;
            self.button(
                p,
                rect,
                title,
                Action::SetQualityPreset(String::from(value)),
                if chosen {
                    super::widgets::ButtonKind::Primary
                } else {
                    super::widgets::ButtonKind::Ghost
                },
                true,
                None,
            );
            p.label(
                self.fonts.small,
                desc,
                Rect::new(x, preset_card.top + self.px(100), x + col_w, preset_card.top + self.px(116)),
                palette.text_muted,
            );
            x += col_w + self.px(8);
        }
        y = preset_card.bottom + self.px(12);

        // Tryb klatek, zakres kolorow, kodek audio: przełączniki toggle/chips.
        let toggle_card = Rect::new(area.left, y, area.right, y + self.px(248));
        self.card(p, toggle_card);
        p.label(
            self.fonts.subtitle,
            "Klatki, kolory i audio",
            Rect::new(
                toggle_card.left + self.px(18),
                toggle_card.top + self.px(10),
                toggle_card.right - self.px(18),
                toggle_card.top + self.px(34),
            ),
            palette.text,
        );

        let fps_modes: [(&str, &str); 2] = [("vfr", "Zmienna (VFR)"), ("cfr", "Stała (CFR)")];
        p.label(
            self.fonts.small,
            "Tryb klatek",
            Rect::new(toggle_card.left + self.px(18), toggle_card.top + self.px(42), toggle_card.left + self.px(150), toggle_card.top + self.px(62)),
            palette.text_soft,
        );
        let mut x = toggle_card.left + self.px(18);
        for (value, label) in fps_modes {
            let width = self.px(140);
            let rect = Rect::new(x, toggle_card.top + self.px(64), x + width, toggle_card.top + self.px(96));
            let chosen = self.snapshot.engine.fps_mode == value;
            self.button(
                p,
                rect,
                label,
                Action::SetFpsMode(String::from(value)),
                if chosen { super::widgets::ButtonKind::Primary } else { super::widgets::ButtonKind::Ghost },
                true,
                None,
            );
            x += width + self.px(8);
        }

        let color_modes: [(&str, &str); 2] = [("limited", "Ograniczony"), ("full", "Pelny")];
        p.label(
            self.fonts.small,
            "Zakres kolorów",
            Rect::new(toggle_card.left + self.px(18), toggle_card.top + self.px(104), toggle_card.left + self.px(150), toggle_card.top + self.px(124)),
            palette.text_soft,
        );
        let mut x = toggle_card.left + self.px(18);
        for (value, label) in color_modes {
            let width = self.px(140);
            let rect = Rect::new(x, toggle_card.top + self.px(126), x + width, toggle_card.top + self.px(158));
            let chosen = self.snapshot.engine.color_range == value;
            self.button(
                p,
                rect,
                label,
                Action::SetColorRange(String::from(value)),
                if chosen { super::widgets::ButtonKind::Primary } else { super::widgets::ButtonKind::Ghost },
                true,
                None,
            );
            x += width + self.px(8);
        }

        let audio_codecs: [(&str, &str); 2] = [("opus", "Opus (zalecany)"), ("aac", "AAC")];
        p.label(
            self.fonts.small,
            "Kodek audio",
            Rect::new(toggle_card.left + self.px(18), toggle_card.top + self.px(166), toggle_card.left + self.px(150), toggle_card.top + self.px(186)),
            palette.text_soft,
        );
        let mut x = toggle_card.left + self.px(18);
        for (value, label) in audio_codecs {
            let width = self.px(140);
            let rect = Rect::new(x, toggle_card.top + self.px(188), x + width, toggle_card.top + self.px(220));
            let chosen = self.snapshot.engine.audio_codec == value;
            self.button(
                p,
                rect,
                label,
                Action::SetAudioCodec(String::from(value)),
                if chosen { super::widgets::ButtonKind::Primary } else { super::widgets::ButtonKind::Ghost },
                true,
                None,
            );
            x += width + self.px(8);
        }
        y = toggle_card.bottom + self.px(12);

        let _ = row_h;
        let _ = y;
    }

    /// Ustawienia → Aplikacja: motyw, zachowanie okna, pliki i logi.
    fn draw_settings_appearance(&mut self, p: &mut Painter, area: Rect) {
        let palette = self.palette;
        let mut y = area.top;
        let row_h = self.px(58);
        let _ = palette;
        // Motyw.
        let theme_row = Rect::new(area.left, y, area.right, y + self.px(70));
        self.card(p, theme_row);
        self.row_text(
            p,
            Rect::new(theme_row.left + self.px(18), theme_row.top + self.px(10), theme_row.right - self.px(320), theme_row.bottom - self.px(8)),
            "Motyw",
            Some("Systemowy podąża za ustawieniem Windows; zmiana działa od razu."),
            palette,
        );
        let segments = Rect::new(
            theme_row.right - self.px(300),
            theme_row.top + (self.px(70) - self.px(32)) / 2,
            theme_row.right - self.px(18),
            theme_row.top + (self.px(70) + self.px(32)) / 2,
        );
        let options = [
            (Mode::System, "Systemowy"),
            (Mode::Dark, "Ciemny"),
            (Mode::Light, "Jasny"),
        ];
        self.segmented(p, segments, &options, self.settings.theme);
        y += self.px(82);

        // Przełączniki.
        let switches: [(&str, &str, bool, Action); 4] = [
            (
                "Minimalizuj do zasobnika",
                "Przycisk minimalizacji ukrywa okno zamiast chować je na pasku zadań.",
                self.settings.minimize_to_tray,
                Action::ToggleMinimizeToTray,
            ),
            (
                "Zamykaj do zasobnika",
                "Krzyżyk ukrywa medal w zasobniku — bufor dalej działa w tle.",
                self.settings.close_to_tray,
                Action::ToggleCloseToTray,
            ),
            (
                "Startuj zminimalizowane",
                "Przy autostarcie okno nie pojawia się na ekranie.",
                self.settings.start_minimized,
                Action::ToggleStartMinimized,
            ),
            (
                "Automatycznie sprawdzaj aktualizacje",
                "Raz na dobę, w tle, bez blokowania interfejsu.",
                self.settings.auto_check_updates,
                Action::ToggleAutoUpdate,
            ),
        ];
        for (title, subtitle, value, action) in switches {
            let row = Rect::new(area.left, y, area.right, y + row_h);
            self.card(p, row);
            self.row_text(
                p,
                Rect::new(row.left + self.px(18), row.top + self.px(10), row.right - self.px(90), row.bottom - self.px(8)),
                title,
                Some(subtitle),
                palette,
            );
            let toggle = Rect::new(row.right - self.px(72), row.top, row.right - self.px(16), row.bottom);
            self.toggle(p, toggle, value, action);
            y += row_h + self.px(8);
        }

        y += self.px(8);
        // Pliki aplikacji.
        let files: [(&str, String, Action); 3] = [
            ("Ustawienia aplikacji", crate::paths::settings_file().display().to_string(), Action::OpenConfigFile),
            ("Log aplikacji", crate::paths::log_file().display().to_string(), Action::OpenLogFile),
            ("Folder danych", crate::paths::config_dir().display().to_string(), Action::OpenConfigFolder),
        ];
        for (title, path, action) in files {
            if y + row_h > area.bottom {
                break;
            }
            let row = Rect::new(area.left, y, area.right, y + row_h);
            self.card(p, row);
            self.row_text(
                p,
                Rect::new(row.left + self.px(18), row.top + self.px(10), row.right - self.px(190), row.bottom - self.px(8)),
                title,
                Some(path.as_str()),
                palette,
            );
            let open = Rect::new(
                row.right - self.px(150),
                row.top + (row_h - self.px(30)) / 2,
                row.right - self.px(16),
                row.top + (row_h + self.px(30)) / 2,
            );
            self.button(
                p,
                open,
                "Otwórz",
                action,
                super::widgets::ButtonKind::Ghost,
                true,
                Some(Icon::External),
            );
            y += row_h + self.px(8);
        }
    }

    fn draw_updates(&mut self, p: &mut Painter, area: Rect) {
        let palette = self.palette;
        let card = Rect::new(area.left, area.top, area.right, area.top + self.px(96));
        self.card(p, card);
        p.label(
            self.fonts.small,
            "Zainstalowana wersja",
            Rect::new(card.left + self.px(18), card.top + self.px(12), card.right - self.px(200), card.top + self.px(32)),
            palette.text_muted,
        );
        p.label(
            self.fonts.title,
            &format!("medal-desktop {}", crate::update::CURRENT_VERSION),
            Rect::new(card.left + self.px(18), card.top + self.px(32), card.right - self.px(200), card.top + self.px(60)),
            palette.text,
        );
        let source = self.settings.update_source.clone();
        p.text(
            self.fonts.small,
            &format!("Źródło: {source}"),
            Rect::new(card.left + self.px(18), card.top + self.px(62), card.right - self.px(200), card.bottom - self.px(6)),
            palette.text_muted,
            win32::DT_LEFT | win32::DT_TOP | win32::DT_END_ELLIPSIS | win32::DT_SINGLELINE,
        );
        let check_w = self.px(178);
        let check = Rect::new(
            card.right - self.px(16) - check_w,
            card.top + (self.px(96) - self.px(34)) / 2,
            card.right - self.px(16),
            card.top + (self.px(96) + self.px(34)) / 2,
        );
        let busy = self.update.is_busy();
        self.button(
            p,
            check,
            if busy { "Sprawdzam…" } else { "Sprawdź aktualizacje" },
            Action::CheckUpdates,
            super::widgets::ButtonKind::Primary,
            !busy,
            Some(Icon::Updates),
        );

        let mut y = card.bottom + self.px(12);
        let toggle_row = Rect::new(area.left, y, area.right, y + self.px(52));
        self.card(p, toggle_row);
        self.row_text(
            p,
            Rect::new(toggle_row.left + self.px(18), toggle_row.top + self.px(8), toggle_row.right - self.px(90), toggle_row.bottom - self.px(6)),
            "Automatyczne sprawdzanie",
            Some("Sprawdzanie w tle raz na dobę, bez blokowania pracy."),
            palette,
        );
        self.toggle(
            p,
            Rect::new(toggle_row.right - self.px(72), toggle_row.top, toggle_row.right - self.px(16), toggle_row.bottom),
            self.settings.auto_check_updates,
            Action::ToggleAutoUpdate,
        );
        y += self.px(64);

        if let Some(checked) = &self.update_checked {
            p.label(
                self.fonts.small,
                &format!("Ostatnie sprawdzenie: {checked}"),
                Rect::new(area.left, y, area.right, y + self.px(20)),
                palette.text_muted,
            );
            y += self.px(24);
        }

        let panel = Rect::new(area.left, y, area.right, area.bottom);
        self.card(p, panel);
        let inner = Rect::new(
            panel.left + self.px(18),
            panel.top + self.px(16),
            panel.right - self.px(18),
            panel.bottom - self.px(16),
        );
        match self.update.clone() {
            UpdateUi::Idle => {
                p.label(
                    self.fonts.body,
                    "Kliknij „Sprawdź aktualizacje”, żeby odpytać źródło.",
                    inner,
                    palette.text_muted,
                );
            }
            UpdateUi::Checking => {
                p.label(
                    self.fonts.body,
                    "Sprawdzam dostępne wersje…",
                    inner,
                    palette.text_soft,
                );
            }
            UpdateUi::UpToDate => {
                p.label(
                    self.fonts.body_strong,
                    "Masz najnowszą wersję.",
                    Rect::new(inner.left, inner.top, inner.right, inner.top + self.px(24)),
                    palette.success,
                );
                p.label(
                    self.fonts.small,
                    "Kolejne sprawdzenie możesz wykonać w dowolnym momencie.",
                    Rect::new(inner.left, inner.top + self.px(26), inner.right, inner.top + self.px(48)),
                    palette.text_muted,
                );
            }
            UpdateUi::Failed(message) => {
                p.label(
                    self.fonts.body_strong,
                    "Nie udało się sprawdzić aktualizacji",
                    Rect::new(inner.left, inner.top, inner.right, inner.top + self.px(24)),
                    palette.danger,
                );
                p.text(
                    self.fonts.small,
                    &message,
                    Rect::new(inner.left, inner.top + self.px(26), inner.right, inner.top + self.px(96)),
                    palette.text_soft,
                    win32::DT_LEFT | win32::DT_TOP | win32::DT_WORDBREAK,
                );
                let retry = Rect::new(inner.left, inner.top + self.px(100), inner.left + self.px(170), inner.top + self.px(132));
                if inner.bottom > retry.bottom {
                    self.button(
                        p,
                        retry,
                        "Spróbuj ponownie",
                        Action::CheckUpdates,
                        super::widgets::ButtonKind::Ghost,
                        true,
                        Some(Icon::Refresh),
                    );
                }
            }
            UpdateUi::Available(release) => {
                p.label(
                    self.fonts.body_strong,
                    &format!("Dostępna wersja {}", release.version),
                    Rect::new(inner.left, inner.top, inner.right, inner.top + self.px(24)),
                    palette.text,
                );
                let mut line_y = inner.top + self.px(28);
                for line in release.summary(6) {
                    if line_y + self.px(18) > inner.bottom - self.px(44) {
                        break;
                    }
                    p.label(
                        self.fonts.small,
                        &format!("• {line}"),
                        Rect::new(inner.left, line_y, inner.right - self.px(300), line_y + self.px(18)),
                        palette.text_soft,
                    );
                    line_y += self.px(18);
                }
                let download = Rect::new(
                    inner.right - self.px(330),
                    inner.bottom - self.px(34),
                    inner.right - self.px(180),
                    inner.bottom,
                );
                let page = Rect::new(
                    inner.right - self.px(170),
                    inner.bottom - self.px(34),
                    inner.right,
                    inner.bottom,
                );
                if release.download_url.is_some() && download.bottom <= inner.bottom {
                    self.button(
                        p,
                        download,
                        "Pobierz",
                        Action::DownloadUpdate,
                        super::widgets::ButtonKind::Primary,
                        true,
                        Some(Icon::Download),
                    );
                }
                if release.page_url.is_some() {
                    self.button(
                        p,
                        page,
                        "Otwórz wydanie",
                        Action::OpenRelease,
                        super::widgets::ButtonKind::Ghost,
                        true,
                        Some(Icon::External),
                    );
                }
            }
            UpdateUi::Downloading { done, total, .. } => {
                p.label(
                    self.fonts.body_strong,
                    "Pobieram aktualizację…",
                    Rect::new(inner.left, inner.top, inner.right, inner.top + self.px(24)),
                    palette.text,
                );
                let ratio = match total {
                    Some(total) if total > 0 => done as f32 / total as f32,
                    _ => 0.0,
                };
                let bar = Rect::new(
                    inner.left,
                    inner.top + self.px(34),
                    inner.right,
                    inner.top + self.px(44),
                );
                self.progress(p, bar, ratio);
                let label = match total {
                    Some(total) if total > 0 => {
                        format!("{} z {} ({:.0}%)", human_bytes(done), human_bytes(total), ratio * 100.0)
                    }
                    _ => format!("{} pobrane", human_bytes(done)),
                };
                p.label(
                    self.fonts.small,
                    &label,
                    Rect::new(inner.left, bar.bottom + self.px(6), inner.right, bar.bottom + self.px(26)),
                    palette.text_muted,
                );
            }
            UpdateUi::Ready { path, release } => {
                p.label(
                    self.fonts.body_strong,
                    &format!("Aktualizacja {} gotowa", release.version),
                    Rect::new(inner.left, inner.top, inner.right, inner.top + self.px(24)),
                    palette.success,
                );
                p.text(
                    self.fonts.small,
                    &format!("Plik: {}", path.display()),
                    Rect::new(inner.left, inner.top + self.px(26), inner.right, inner.top + self.px(60)),
                    palette.text_muted,
                    win32::DT_LEFT | win32::DT_TOP | win32::DT_END_ELLIPSIS | win32::DT_SINGLELINE,
                );
                let install = Rect::new(
                    inner.left,
                    inner.bottom - self.px(34),
                    inner.left + self.px(210),
                    inner.bottom,
                );
                self.button(
                    p,
                    install,
                    "Zainstaluj i zamknij",
                    Action::InstallUpdate,
                    super::widgets::ButtonKind::Primary,
                    true,
                    Some(Icon::Check),
                );
            }
        }
    }

    fn draw_logs(&mut self, p: &mut Painter, area: Rect) {
        let palette = self.palette;
        let toolbar_h = self.px(34);
        let mut x = area.left;
        let buttons: [(&str, Action, Icon); 4] = [
            ("Odśwież", Action::RefreshLogs, Icon::Refresh),
            ("Otwórz plik", Action::OpenLogFile, Icon::File),
            ("Log silnika", Action::OpenEngineLog, Icon::External),
            ("Archiwizuj", Action::ClearLogs, Icon::Trash),
        ];
        for (label, action, icon) in buttons {
            let width = p.text_width(self.fonts.body, label) + self.px(56);
            let rect = Rect::new(x, area.top, x + width, area.top + toolbar_h);
            self.button(
                p,
                rect,
                label,
                action,
                super::widgets::ButtonKind::Ghost,
                true,
                Some(icon),
            );
            x += width + self.px(10);
        }

        let panel = Rect::new(
            area.left,
            area.top + toolbar_h + self.px(14),
            area.right,
            area.bottom,
        );
        self.card(p, panel);
        let inner = Rect::new(
            panel.left + self.px(14),
            panel.top + self.px(12),
            panel.right - self.px(14),
            panel.bottom - self.px(12),
        );
        if let Some(error) = self.log_error.clone() {
            p.label(
                self.fonts.body,
                &format!("Nie można odczytać logu: {error}"),
                inner,
                palette.danger,
            );
            return;
        }
        if self.logs.is_empty() {
            p.label_center(
                self.fonts.body,
                "Dziennik jest pusty — pojawią się tu wpisy diagnostyczne.",
                inner,
                palette.text_muted,
            );
            return;
        }
        let line_h = self.px(16);
        let capacity = ((inner.height() / line_h).max(1)) as usize;
        let total = self.logs.len();
        let max_scroll = total.saturating_sub(capacity) as f32 * line_h as f32;
        self.scroll_max = max_scroll;
        if self.log_scroll > max_scroll {
            self.log_scroll = max_scroll;
        }
        let first = (self.log_scroll / line_h as f32) as usize;
        let mut y = inner.top;
        for line in self.logs.iter().skip(first).take(capacity) {
            let color = if line.contains("ERROR") {
                palette.danger
            } else if line.contains("WARN") {
                palette.warning
            } else {
                palette.text_soft
            };
            p.label(
                self.fonts.mono,
                line,
                Rect::new(inner.left, y, inner.right, y + line_h),
                color,
            );
            y += line_h;
        }
        let more = Rect::new(inner.left, inner.bottom - self.px(16), inner.right, inner.bottom);
        let info = format!(
            "{} wpisów · rolka myszy przewija · plik: {}",
            total,
            crate::paths::log_file().display()
        );
        p.label(self.fonts.small, &info, more, palette.text_muted);
    }
}

/// Kolor tła karty w zależności od motywu (dla testów kontrastu).
pub fn card_background(app: &App) -> u32 {
    theme::palette(app.settings.theme).surface
}

/// Czy klip należy do albumu (kolekcje liczone z metadanych, bez kopiowania).
fn album_matches(album: Album, clip: &share::ClipEntry) -> bool {
    match album {
        Album::Recent => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|delta| delta.as_secs())
                .unwrap_or(0);
            clip.order.saturating_add(7 * 86_400) >= now
        }
        Album::Large => clip.bytes >= 100 * 1024 * 1024,
        Album::Long => clip.seconds > 60.0,
        Album::Favorites => clip.favorite,
        Album::Shared => clip.shared,
        // Źródłem listy dla kosza jest już katalog `.trash`.
        Album::Trash => true,
    }
}

/// Sortowanie biblioteki według wybranego trybu (stabilne, bez alokacji pomocniczych).
fn sort_clips(clips: &mut [share::ClipEntry], sort: Sort) {
    match sort {
        Sort::Newest => clips.sort_by(|a, b| b.order.cmp(&a.order)),
        Sort::Oldest => clips.sort_by(|a, b| a.order.cmp(&b.order)),
        Sort::Largest => clips.sort_by(|a, b| b.bytes.cmp(&a.bytes)),
        Sort::Longest => clips.sort_by(|a, b| {
            b.seconds
                .partial_cmp(&a.seconds)
                .unwrap_or(std::cmp::Ordering::Equal)
        }),
        Sort::Title => clips.sort_by_cached_key(|clip| clip.title.to_lowercase()),
    }
}
