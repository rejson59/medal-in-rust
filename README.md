# medal-in-rust

**Klipy z gier w Rust — bufor powtórki, który nie zabiera klatek ani jakości.**

Odpowiednik medal.tv / ShadowPlay napisany od zera w Rust: GPU przechwytuje i koduje obraz,
program trzyma w RAM **tylko skompresowane pakiety** ostatnich N sekund, a klawisz `F8`
natychmiast składa z nich gotowy plik MP4 — bez ponownego kodowania i bez zatrzymywania gry.

```
F8  ->  clips/2026-12-19_18-30-05_ace-1v5.mp4      (~40-150 ms)
```

---

## Dlaczego to nie psuje rozgrywki

| Problem w typowych klipierach | Rozwiązanie tutaj |
|---|---|
| Kopiowanie klatek z GPU do RAM (PCIe + CPU) | Ścieżka **GPU → GPU**: `ddagrab` (DXGI Desktop Duplication) → `hwmap` → NVENC/AMF/QSV. Zero kopii do systemu. |
| Surowy bufor klatek w RAM | Bufor trzyma **pakiety H.264/HEVC** (kompresja ~100×), więc 30 s 1080p60 to ~60-100 MB, a nie ~24 GB. |
| Zapis klipu = ponowne kodowanie = lagi | Klip jest **remuxowany** z już zakodowanych pakietów, wyrównany do klatki kluczowej. Zero dekodowania, zero enkodowania. |
| Blokada wątku gry przy zapisie | Wątek czytający tylko dopisuje `Arc`-y do pierścienia; zapis dzieje się w tle, a zrzut bufora to klon wskaźników (mikrosekundy). |
| Stały bitrate = rozmazany ruch | Tryb **stałej jakości** (`-rc vbr -cq 21` / `-qp` / `-crf`) — scena z akcją nie zamienia się w papkę. |
| B-frames i długi GOP utrudniają cięcie | `-bf 0`, GOP = 2 s, `-forced-idr 1` — każdy fragment zaczyna się od IDR, więc cięcie jest natychmiastowe i dokładne. |

Bufor jest ograniczony **czasem i bajtami**, więc program nie zje RAM-u, gdy obraz jest bardzo dynamiczny.

## Wymagania

* Rust 1.66+ (`cargo`), bez żadnych zależności z crates.io — kompiluje się offline.
* **FFmpeg 6.0+** w `PATH` (albo ścieżka w konfiguracji).
  * Windows: `winget install Gyan.FFmpeg` (ma `ddagrab`, NVENC/AMF/QSV)
  * macOS: `brew install ffmpeg`
  * Linux: `sudo apt install ffmpeg` (VA-API/NVENC zależnie od sterowników)

## Szybki start

```bash
cargo build --release           # ~8 s, jeden plik binarny, zero zależności
./target/release/medal doctor    # co wykryto: enkoder GPU, źródło obrazu, filtry
./target/release/medal selftest  # test całego pipeline na syntetycznym źródle
./target/release/medal run       # start bufora + hotkey
```

W drugim terminalu (albo pod skrótem):

```bash
medal save --seconds 30 --title "ace"   # zapisz klip z ostatnich 30 s
medal status                            # bitrate, zajętość bufora, liczba klipów
medal stop                              # czyste zamknięcie
```

Konfiguracja: `medal config` tworzy `medal.toml`, potem `medal run`.

## Konfiguracja (`medal.toml`)

```toml
[capture]
output_dir = "clips"
buffer_seconds = 30      # okno powtórki
fps = 60
width = 0                # 0 = natywna rozdzielczość (najszybciej)
height = 0
monitor = 0              # numer monitora (Windows: ddagrab output_idx)
capture_backend = "auto" # auto | ddagrab | gdigrab | x11grab | kmsgrab
display = ":0.0"         # Linux/X11

[encode]
encoder = "auto"         # auto | nvenc | nvenc_hevc | amf | qsv | vaapi | videotoolbox | x264
quality = 21             # stała jakość: mniej = lepiej i większe pliki
preset = "p4"            # GPU: p1..p7, CPU: ultrafast..veryslow
segment_seconds = 2      # długość fragmentu / GOP
max_bitrate_kbps = 0     # 0 = bez limitu (tylko stała jakość)

[audio]
enabled = true
device = ""              # Windows: nazwa urządzenia dshow, Linux: źródło PulseAudio
mic_device = ""          # opcjonalnie drugi input -> amix

[hotkey]
key = "F8"               # F1..F12, "off" = tylko `medal save`
linux_code = 66          # evdev: KEY_F8
device = "/dev/input/event0"

[control]
port = 42173             # loopback: medal save/status/stop
token = ""               # opcjonalne hasło

[runtime]
ffmpeg_path = "ffmpeg"
max_buffer_mb = 512
tz_offset_minutes = 0    # np. 60 dla czasu letniego w Polsce
auto_restart = true      # po awarii pipeline przechodzi na bezpieczniejszy
```

Wszystko można nadpisać flagami: `medal run --fps 120 --buffer 60 --quality 18`.

## Co dokładnie się dzieje (skrót)

```
             ┌─────────────── FFmpeg (osobny proces) ───────────────┐
gra / pulpit │ ddagrab → hwmap → NVENC → fragmentowany MP4 na stdout │
             └──────────────────────────┬───────────────────────────┘
                                        │  moof + mdat (już skompresowane)
                              ┌─────────▼──────────┐
                              │  parser MP4 (Rust) │  bez kopiowania payloadu
                              └─────────┬──────────┘
                              ┌─────────▼──────────┐
                              │  pierścień bufora  │  Arc<Fragment>, limit czasu i bajtów
                              └─────────┬──────────┘
                     F8 / `medal save` │
                              ┌─────────▼──────────┐
                              │  muxer MP4 (Rust)  │  własne moov/stbl, faststart
                              └─────────┬──────────┘
                                   clips/*.mp4
```

Szczegóły implementacji (muxer, wybór klatki kluczowej, edycje A/V): [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).

## Platformy

**Windows** — domyślnie `ddagrab` (D3D11 Desktop Duplication) + NVENC/AMF/QSV, czyli pełna ścieżka GPU.
Hotkey czytany przez `GetAsyncKeyState` (nie zabiera klawisza grze). Jeśli FFmpeg nie ma `ddagrab`,
automatyczny fallback na `gdigrab`. Audio systemowe przez `dshow` (np. VB-Cable / Stereo Mix).

**Linux** — `x11grab` (XShm) albo `kmsgrab` (DRM, GPU) + NVENC/VA-API. Audio przez PulseAudio.
Hotkey wymaga grupy `input` (`sudo usermod -aG input $USER`), inaczej użyj `medal save` (można podpiąć
pod skrót w menedżerze okien). **Wayland**: użyj `capture_backend = "kmsgrab"` lub poczekaj na
backend xdg-desktop-portal (roadmapa).

**macOS** — `avfoundation` + VideoToolbox, sterowanie przez `medal save`.

## Diagnostyka

```bash
medal doctor     # wykryte enkodery GPU, filtry, źródło obrazu, szacowany RAM
medal selftest   # syntetyczne 720p60 -> bufor -> klip -> ponowny parse pliku
medal status     # na żywo: kbit/s, zajętość bufora, czas ostatniego zapisu
```

`selftest` nie potrzebuje gry: generuje obraz, przetwarza go całym pipeline'em i sprawdza, czy
zapisany plik jest poprawnym, odtwarzalnym MP4 (obecność `ftyp`/`moov`/`mdat` + re-parse `moov`).

## Ograniczenia (uczciwie)

* To jest **klipier lokalny** — nie ma chmury, kanałów, komentarzy ani aplikacji mobilnej medal.tv.
  Klipy lądują w katalogu (i można je dalej wrzucać np. skryptem do Discorda/YouTube).
* Brak nagrywania całego meczu „od startu” i brak trybu „clip z 4K120” na sprzęcie, który tego nie koduje.
* Enkodery sprzętowe wymagają aktualnych sterowników; gdy ich nie ma, program zejdzie na x264
  (koszt CPU), co widać w `medal doctor`.
* Wayland (GNOME/KDE) nie ma jeszcze natywnego backendu — patrz roadmapa.

## Roadmapa

- [ ] backend `xdg-desktop-portal` (Wayland)
- [ ] podgląd ostatniego klipu (miniatura + skrót „otwórz”)
- [ ] eksport do WebM/AV1 (SVT-AV1 przez GPU)
- [ ] auto-upload (Discord webhook, S3/Supabase, YouTube)
- [ ] zapis audio w dwóch ścieżkach (gra/mikrofon osobno) do późniejszego miksowania

## Licencja

MIT.
