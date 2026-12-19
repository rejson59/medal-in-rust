# Zmiany

Wersjonowanie: `MAJOR.MINOR.PATCH` — każda wersja to gotowe binarki w
[Releases](https://github.com/rejson59/medal-in-rust/releases) z `SHA256SUMS.txt`.

## [1.4.0] — 2026-12-19

**Nowe**

- `medal report` — jedna paczka diagnostyczna: system, GPU, konfiguracja **bez sekretów**
  (token, webhook, hook → `«ukryte»`, katalog domowy → `~`), `doctor`, `audio`, `status`,
  opcjonalnie `bench`, podsumowanie klipów. `--save-as -` pisze na stdout.
- `medal bench --matrix` — porównanie wszystkich enkoderów dostępnych na tej maszynie
  (zapas, kl./s, bitrate, drop) + dwie rekomendacje: najszybszy sprzęt i najmniejszy bitrate
  przy zapasie ≥ 1.5x.
- `medal run --dry-run` — wypisuje gotowe polecenie FFmpeg (z helperem i cytowaniem),
  nic nie uruchamiając; `capture_backend = "synthetic"` pozwala sprawdzić plan bez gry.
- `medal status --json` — maszynowy stan bufora (overlaye, Stream Deck, skrypty).
- `docs/WAYLAND.md` — warianty Waylanda: `wf-recorder`, PipeWire przez `gst-launch-1.0
  pipewiresrc`, `kmsgrab`, dobór `width`/`height`/`fps`, tabela problemów.
- `draw_mouse` / `--no-cursor` — kursor w nagraniu jednym przełącznikiem (ddagrab, gdigrab,
  x11grab, avfoundation).
- `audio.game_volume` / `audio.mic_volume` (`--game-volume`, `--mic-volume`) — balans gry
  i mikrofonu; filtr `volume` pojawia się tylko, gdy ktoś realnie go zmienił.

**Poprawki**

- walidacja `fps` (1–240) i głośności (0.0–4.0) z czytelnym komunikatem,
- `doctor` ostrzega przy `fps > 120` i pokazuje balans audio oraz tryb kursora,
- `medal autostart on --tray` wpisuje wersję z ikoną (na Linuksie/macOS uczciwa notka),
- pipeline `release.yml` sprawdzony na prawdziwym wydaniu (v1.3.0).

## [1.3.0] — 2026-12-19

**Nowe**

- **Ikona w zasobniku (Windows)**: `medal tray` — dwuklik zapisuje klip z bufora, menu daje
  *Zapisz ostatnie N s*, *Uruchom/Zatrzymaj*, *Otwórz folder klipów*, *Otwórz medal.toml*,
  *Zakończ*; ikona wraca po restarcie explorera, tray sam uruchamia i zamyka bufor.
- **Przeglądarka w terminalu**: `medal browse` — lista klipów + prawdziwy podgląd klatki
  (FFmpeg → RGB24 → półbloki ANSI), `←/→` przewija podgląd, `Enter` otwiera, `r` zmienia nazwę,
  `d` usuwa. Bez TTY (CI, potok) wypisuje zwykłą listę.
- **`capture.input_pipe`** — Wayland i dowolne źródło surowych klatek jako stdin FFmpeg
  (`wf-recorder`, `gst-launch-1.0 pipewiresrc`, …); helper jest zabijany razem z pipeline'em.
- **Profile gier** (`[profiles]`) — `"cs2.exe" = "fps=120 quality=18"`, stosowane automatycznie
  po wykryciu okna gry (restart pipeline'u, bufor bez zmian).
- **Wydania**: workflow `release.yml` (3 systemy, `SHA256SUMS.txt`, GitHub Release) plus job
  `paczka (dry run)` w CI, żeby tag nie odkrywał błędów w pakowaniu.
- `docs/WINDOWS.md` — Windows krok po kroku: FFmpeg, dźwięk (tabela pętli zwrotnej), pierwszy
  klip, autostart, tray, przeglądarka, typowe problemy.

## [1.2.0] — 2026-12-19

- telemetria `-progress` (fps / speed / drop_frames) w `status` i `bench`,
- jedna instancja (port sterowania), autostart, sygnał dźwiękowy po zapisie,
- osobne ścieżki audio (`audio.mix = "separate"`),
- `medal setup`, `medal trim`, `medal rm`, `medal rename`, `medal clips --json`,
- realne testowanie enkoderów GPU (probe jednej klatki zamiast wiary w listę FFmpeg).

## [1.1.0]

- AV1/HEVC + 10-bit, miniatury JPEG, metadane JSON, hook/webhook po zapisie,
  `medal bench`, `capture_backend = "custom"`.

## [1.0.0]

- Pierwsze wydanie: zero-copy pierścień pakietów, muxer MP4 z faststart pisanym od zera,
  NVENC/AMF/QSV/VA-API/VideoToolbox + x264/x265/SVT-AV1, `medal doctor`/`selftest`.
