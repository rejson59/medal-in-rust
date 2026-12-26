# Kliper

**Klipy z gier w Rust — bufor powtórki, który nie zabiera klatek ani jakości.**

Kliper — własny kliper gier napisany od zera w Rust (nie jest klientem medal.tv): GPU przechwytuje i koduje obraz,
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
| „Czy to na pewno nie zabiera klatek?” | Enkoder raportuje się sam: `-progress` daje fps, `speed` i `drop_frames`, widoczne w `medal status` i `medal bench`. Zero zgadywania. |
| H.264 marnuje bitrate | Wybór kodeka: `--codec hevc` lub `--codec av1` (+ `--ten-bit`) — ta sama jakość przy ~30-50% mniejszym pliku, czyli dłuższy bufor w tym samym RAM. |
| B-frames i długi GOP utrudniają cięcie | `-bf 0`, GOP = 2 s, `-forced-idr 1` — każdy fragment zaczyna się od IDR, więc cięcie jest natychmiastowe i dokładne. |

Bufor jest ograniczony **czasem i bajtami**, więc program nie zje RAM-u, gdy obraz jest bardzo dynamiczny.

## Instalacja bez Rusta

Historia zmian: [`docs/CHANGELOG.md`](docs/CHANGELOG.md). Gotowy instalator i paczka
Windows są w zakładce **Releases** (workflow `release.yml`, sumy kontrolne w
plikach `.sha256`); na Linuksie i macOS budujesz z źródeł jednym `cargo build --release`.
Windows krok po kroku: [`docs/WINDOWS.md`](docs/WINDOWS.md).

Wydanie robi się tagiem — reszta jest automatyczna:

```bash
git tag v1.3.0 && git push origin v1.3.0    # paczka Windows + Release
```

To samo ręcznie: **Actions → Release → Run workflow** z polem `tag`. Pakowanie jest
dodatkowo sprawdzane przy każdym pushu (job `paczka (dry run)`), żeby tag nie odkrył
błędu w skryptach dopiero przy wydaniu.

## Wymagania

* Rust 1.66+ (`cargo`), bez żadnych zależności z crates.io — kompiluje się offline.
* **FFmpeg 6.0+** w `PATH` (albo ścieżka w konfiguracji).
  * Windows: `winget install Gyan.FFmpeg` (ma `ddagrab`, NVENC/AMF/QSV)
  * macOS: `brew install ffmpeg`
  * Linux: `sudo apt install ffmpeg` (VA-API/NVENC zależnie od sterowników)

## Szybki start

```bash
cargo build --release            # jeden plik binarny, zero zależności
./target/release/medal setup      # zmierz sprzęt i zapisz dopasowany medal.toml
./target/release/medal doctor     # enkoder GPU, źródło obrazu, audio, filtry
./target/release/medal selftest   # test pipeline'u na syntetycznym źródle
./target/release/medal bench      # ile zapasu ma enkoder + ile RAM zje bufor
./target/release/medal audio      # lista urządzeń audio (pętla systemowa + mikrofony)
./target/release/medal run        # start bufora + hotkey
./target/release/medal tray        # Windows: to samo, ale z ikoną w zasobniku
```

W drugim terminalu (albo pod skrótem):

```bash
medal save --seconds 30 --title "ace"   # zapisz klip z ostatnich 30 s
medal status                            # bitrate, zajętość bufora, liczba klipów
medal clips                             # lista klipów (czas, rozmiar, gra)
medal open                              # otwórz ostatni klip w odtwarzaczu
medal stop                              # czyste zamknięcie
```

Po zapisie dostajesz sygnał dźwiękowy (i toast na Linuksie/macOS), a `medal autostart on`
wrzuca bufor do autostartu systemu — `medal run` nie trzeba już pamiętać. Druga kopia
`medal run` odmówi startu, żeby nie dublować obciążenia enkodera.

Dźwięk działa od razu: `audio.device = "auto"` wybiera pętlę systemową (co gra gra),
`--mic auto` dokłada mikrofon zmiksowany przez `amix`. Nagłówek klipu bierze się z okna gry
(`game_detect`), więc plik nazywa się np. `2026-12-19_18-30-05_Elden Ring.mp4`.

Konfiguracja: `medal config` tworzy `medal.toml`, potem `medal run`.

## Profile gier

Jedna gra potrafi chcieć czegoś innego niż druga: CS2 potrzebuje 120 fps i małego bufora,
Elden Ring — 1440p i 60 fps. Wpisujesz to raz w `medal.toml`:

```toml
[profiles]
"cs2.exe"        = "fps=120 quality=18"
"eldenring.exe"  = "width=2560 height=1440 fps=60 codec=hevc"
"fortnite.exe"   = "fps=60 quality=20 ten_bit=true"
```

`medal run` sprawdza co ~2 s okno z fokusem (`GetForegroundWindow` → nazwa procesu,
na X11 `xdotool`) i przy zmianie gry restartuje pipeline z ustawieniami z profilu —
bez rekonfiguracji z Twojej strony. Gdy gra nie ma profilu, zostają ustawienia domyślne
(albo poprzedni profil, żeby alt-tab nie restartował enkodera w kółko).

Jeśli enkoder przestanie nadążać, program sam na 5 s obniży odrobinę FPS i jakość,
a gdy znów ma zapas (przez 20 s) — przywróci ustawienia. Dzięki histerezie jakość
nie skacze w kółko, a gra nie traci klatek.

## Automatyczne klipy (opcjonalnie)

Bez wtyczek w grze i bez wysyłania czegokolwiek online: wskaż plik lub katalog z logami
gry i napisz, jakie frazy mają zapisać klip z bufora (tak samo jak `F8`):

```toml
[auto_clip]
enabled = true
log = "C:\\Program Files (x86)\\Steam\\steamapps\\common\\Counter-Strike Global Offensive\\game\\csgo"
seconds = 30.0
cooldown = 8.0
rules = "Zabicie=killed|zabito; Głowa=headshot; Wygrana=victory"
```

Obserwator czyta tylko **nowe** linie od końca pliku (nie odtwarza starej historii),
pilnuje odstępu `cooldown` i obsługuje obracanie logów. Domyślnie jest wyłączony.
W oknie `medal-desktop` włącza się go przełącznikiem **Auto-klip ON/OFF** na pasku
tytułu. Na stronie **Gry** możesz wybrać gotowe ustawienia dla CS2/CS:GO, Dota 2
albo dowolnej gry z angielskim logiem, wskazać plik lub folder z logiem
(i sprawdzić, czy program go widzi) oraz ustawić długość klipu: 15/30/60 s.

## Aplikacja okienkowa `medal-desktop` (Windows)

Dla osób, które nie chcą terminala: instalator stawia natywne okno medal —
Win32/GDI, bez Electrona i bez przeglądarki, więc startuje w milisekundach
i nie zabiera klatek grze.

- **jeden plik `medal-desktop-setup.exe`** → menu Start (ikona i nazwa z zasobów `.exe`),
  opcjonalny skrót na pulpicie, deinstalator w *Aplikacjach i funkcjach*,
- **własny pasek tytułu** (przeciąganie, dwuklik, Aero Snap, przyciski okna),
  **sidebar z ikonami**: Start, Klipy, Ustawienia, Aktualizacje, Dziennik,
- **motyw systemowy / ciemny / jasny** — przełączany w aplikacji, reaguje na zmianę
  ustawień Windows bez restartu i bez białego błysku,
- **zasobnik**: lewy klik pokazuje okno, prawy daje *Zapisz klip*, *Uruchom/Zatrzymaj
  bufor*, *Ustawienia*, *Sprawdź aktualizacje*, *Zakończ*; minimalizacja i zamknięcie
  mogą chować okno do zasobnika,
- **nakładka nad grą**: karta „klip zapisany” rysowana warstwowym oknem Win32 —
  bez zabierania fokusu grze i z kliknięciami przechodzącymi na wierzch,
- **linki do udostępniania**: „Link” przy klipie wysyła nagranie do Supabase
  Storage (strumień WinHTTP) i wkleja publiczny adres do schowka,
- **cicha aktualizacja z `main`**: aplikacja sama sprawdza `update.json` na
  głównej gałęzi repo, pobiera nowy `medal-desktop.exe` i `medal.exe`, sprawdza
  SHA-256 i podmienia pliki w tle — bez instalatora i bez czekania na wydanie,
- **log do pliku** z rotacją 1 MiB, ustawienia i stan okna w `%LOCALAPPDATA%\medal\settings.toml`,
- skróty: `Ctrl+1..5` (strony), `Ctrl+F` (szukaj), `F8`/`Ctrl+S` (klip), `F5` (odśwież), `← →` i `Delete` na karcie klipu, `Esc` (powrót / ukryj).

Wszystko bez nowych zależności: Win32, GDI, DWM, WinHTTP i własny generator `.res`
(ikona, wersja, manifest DPI) są wołane bezpośrednio. Szczegóły i tabela plików:
[`docs/DESKTOP.md`](docs/DESKTOP.md).

```powershell
cargo build --release --bin medal-desktop
.\target\release\medal-desktop.exe --selftest-ui --report ui.txt   # weryfikacja UI
```

## Ikona w zasobniku (Windows)

`medal tray` daje to, czego w medal.tv nie da się wyłączyć: jedną ikonę, zero okien.

- **dwuklik** — zapisuje klip z okna bufora (nazwa bierze się z okna gry),
- **prawy przycisk** — menu: *Zapisz ostatnie N s*, *Uruchom/Zatrzymaj nagrywanie*,
  *Otwórz folder klipów*, *Otwórz medal.toml*, *Zakończ*,
- podpowiedź ikony pokazuje, czy bufor działa, i ile sekund trzyma,
- jeśli demon nie działa, tray sam go uruchamia (i zamyka przy wyjściu z menu),
- po restarcie explorera ikona wraca automatycznie (`TaskbarCreated`).

`medal autostart on --tray` wpisuje do `HKCU\...\Run` wersję z ikoną — po zalogowaniu
dostajesz tray, a nie okno konsoli. Na Linuksie/macOS `medal tray` wypisze podpowiedź
(tam rolę ikony pełni hotkey + `medal save`).

## Klipy: lista, cięcie, porządki

```bash
medal clips                       # tabela: data, długość, rozmiar, tytuł, gra
medal clips --json                # to samo dla skryptów
medal open 2                      # otwórz drugi klip w systemowym odtwarzaczu
medal trim 1 --from 3 --to 12     # wytnij 3-12 s bez ponownego kodowania
medal trim 1 --from 2 --to 4 --remove-middle          # wytnij środek i złącz
medal trim 1 --from 3 --to 12 --speed 0.5 --caption "ACE 1v5"
medal rename 1 "ace 1v5"          # zmiana nazwy (data zostaje, tytuł się zmienia)
medal rm 3                        # usuwa klip + metadane + miniaturę
```

`trim` to strumieniowe kopiowanie (`-c copy`), więc trwa milisekundy i nie rusza jakości;
cięcie ląduje na najbliższej klatce kluczowej (maksymalnie jeden GOP wcześniej).

## Przeglądarka w terminalu

```bash
medal browse        # lista + podgląd klatki z klipu, bez okien i bez GUI
```

```
↑/↓ wybór   ←/→ przewijanie podglądu   Enter odtwórz   r nazwa   d usuń   q wyjście
```

Klatka jest wyciągana z klipu przez FFmpeg (`-f rawvideo -pix_fmt rgb24`) i rysowana
półblokami `▀` w kolorach 24-bit, więc podgląd naprawdę pokazuje materiał — nie miniaturę
JPEG. Lewa kolumna to data, długość, rozmiar i tytuł; prawa to obraz plus metadane
(gra, data, długość, ścieżka). `d` wymaga potwierdzenia, `r` edytuje nazwę w miejscu,
Enter otwiera klip w systemowym odtwarzaczu. W potoku (CI, `cron`, `| head`) tryb
interaktywny sam się wyłącza i `medal browse` wypisuje zwykłą listę.

## Konfiguracja (`medal.toml`)

```toml
[capture]
output_dir = "clips"
buffer_seconds = 30      # okno powtórki
fps = 60
width = 0                # 0 = natywna rozdzielczość (najszybciej)
height = 0
monitor = 0              # numer monitora (Windows: ddagrab output_idx)
capture_backend = "auto" # auto | ddagrab | gdigrab | x11grab | kmsgrab | custom
draw_mouse = true        # kursor w nagraniu (false = czystszy obraz)
display = ":0.0"         # Linux/X11
custom_args = ""         # dla capture_backend = "custom": własne "-f ... -i ..."

[encode]
encoder = "auto"         # auto | nvenc | nvenc_hevc | nvenc_av1 | amf | qsv | vaapi | x264 | x265 | svtav1
codec = "h264"           # h264 | hevc | av1 — kodek dla enkodera `auto`
ten_bit = false          # 10-bit (hevc/av1): mniej bitów przy tej samej jakości
quality = 21             # stała jakość: mniej = lepiej i większe pliki
preset = "p4"            # GPU: p1..p7, CPU: ultrafast..veryslow
segment_seconds = 2      # długość fragmentu / GOP
max_bitrate_kbps = 0     # 0 = bez limitu (tylko stała jakość)

[audio]
enabled = true
device = "auto"          # auto = pętla systemowa | none | nazwa urządzenia (dshow/pulse)
mic_device = "none"      # auto = domyślny mikrofon | none | nazwa
game_volume = 1.0        # balans w miksie (0.0 = cisza, max 4.0)
mic_volume = 1.0         # np. 1.6, gdy mikrofon jest za cichy względem gry urządzenia
mix = "mix"              # mix = jedna ścieżka (amix) | separate = gra i mikrofon osobno

[share]
thumbnail = true         # miniatura JPEG obok klipu
notify = true            # sygnał dźwiękowy + toast po zapisie
open_after = false       # otwórz klip po zapisie
game_detect = true       # nazwa klipu z tytułu okna gry
hook = ""                # np. "scp {file} serwer:~/klipy/"  ({file} {thumb} {title} {seconds} {game})
webhook = ""             # URL webhooka Discorda (upload przez `curl`)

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
automatyczny fallback na `gdigrab`. Nazwa klipu pochodzi z `GetForegroundWindow`.
Audio systemowe przez `dshow`: `medal audio` pokaże, co jest dostępne — jeśli nie masz pętli
(`virtual-audio-capturer`, Stereo Mix, VB-Cable), zainstaluj jeden z nich.

**Linux** — `x11grab` (XShm) albo `kmsgrab` (DRM, GPU) + NVENC/VA-API. Audio przez PulseAudio.
Hotkey wymaga grupy `input` (`sudo usermod -aG input $USER`), inaczej użyj `medal save` (można podpiąć
pod skrót w menedżerze okien). **Wayland**: najprościej przez helper — dowolne polecenie, które pisze surowe klatki na stdout:

```toml
[capture]
capture_backend = "pipe"
width = 1920            # rozdzielczość ekranu
height = 1080
fps = 60
input_pipe = "wf-recorder -c rawvideo -f -"
pipe_format = "bgra"    # gdy obraz jest przekłamany: "nv12"
```

Inne warianty (PipeWire przez `gst-launch-1.0 pipewiresrc`, `kmsgrab`, multi-monitor, dobór
`pipe_format`, tabela typowych problemów): [`docs/WAYLAND.md`](docs/WAYLAND.md).
`auto` wybierze `kmsgrab`, gdy `input_pipe` jest pusty i nie ma `DISPLAY`. Natywny backend
xdg-desktop-portal/PipeWire jest w roadmapie — dlaczego to duży projekt, opisuje ten dokument.

**macOS** — `avfoundation` + VideoToolbox, sterowanie przez `medal save`; autostart przez
`~/Library/LaunchAgents/pl.medal.clipper.plist` (`medal autostart on`).

Autostart: Windows `HKCU\...\Run` (uruchamiane zminimalizowane; `--tray` = ikona), Linux
`~/.config/autostart/medal.desktop`, macOS LaunchAgent.

## Diagnostyka

```bash
medal doctor     # enkodery GPU (H.264/HEVC/AV1), filtry, źródła, audio, szacowany RAM
medal selftest   # syntetyczne 720p60 -> bufor -> klip -> ponowny parse pliku
medal bench      # realny zapas enkodera (x realtime), bitrate, RAM bufora, czas zapisu
medal bench --matrix  # który enkoder na tym sprzęcie jest najszybszy/najoszczędniejszy
medal audio      # urządzenia audio: pętla systemowa vs mikrofony
medal status     # na żywo: fps enkodera, zapas (speed), drop_frames, bitrate, bufor
medal status --json   # to samo maszynowo (overlaye, Stream Deck, skrypty)
medal report     # wszystko powyższe w jednym pliku do wysłania (sekrety ukryte)
```

### `medal report` — jedna paczka zamiast pięciu zrzutów ekranu

```bash
medal report                  # -> medal-report-2026-12-19_18-30-05.txt
medal report --bench          # + pomiar bench (wolniejsze, dokładniejsze)
medal report --save-as -      # na stdout, np. do schowka
```

Raport zawiera: wersję i system, GPU (Windows: `Win32_VideoController`, Linux: `/sys/class/drm`),
konfigurację **bez sekretów** (token sterowania, webhook i hook → `«ukryte»`, katalog domowy → `~`),
pełny `doctor`, listę urządzeń audio, `status` oraz podsumowanie biblioteki klipów. To wystarcza,
żeby zdiagnozować „czemu u mnie nie działa” bez zgadywania.

`selftest` nie potrzebuje gry: generuje obraz, przetwarza go całym pipeline'em i sprawdza, czy
zapisany plik jest poprawnym, odtwarzalnym MP4 (obecność `ftyp`/`moov`/`mdat`, re-parse `moov`
oraz zgodność `ftyp` z próbką kodeka: `avc1`/`hvc1`/`av01`). `--codec hevc` i `--codec av1`
testują ścieżki x265 i SVT-AV1.

Każdy push uruchamia to samo w CI na prawdziwym FFmpeg (H.264, HEVC i AV1) — zielony przebieg
oznacza, że klip z każdego kodeka ma poprawny `ftyp`/`moov`/`mdat` i próbkę zgodną z kodekiem.

`bench` odpowiada na pytanie „czy to zabiera klatki”: mierzy, ile sekund materiału enkoder
produkuje na sekundę czasu rzeczywistego (zapas), jaki daje bitrate, ile RAM-u potrzebuje bufor
przy Twoich ustawieniach i ile trwa zapis klipu.

## Ograniczenia (uczciwie)

* To jest **klipier lokalny** — nie ma chmury, kanałów, komentarzy ani aplikacji mobilnej medal.tv.
  Klipy lądują w katalogu; `share.hook` / `share.webhook` potrafią je od razu wypchnąć
  (Discord, `scp`, S3 przez `aws s3 cp`, cokolwiek jako polecenie), ale nie ma własnego hostingu.
* Brak nagrywania całego meczu „od startu” i brak trybu „clip z 4K120” na sprzęcie, który tego nie koduje.
* Enkodery sprzętowe wymagają aktualnych sterowników; gdy ich nie ma, program zejdzie na x264
  (koszt CPU), co widać w `medal doctor`. Wybór enkodera jest **testowany realnie**
  (jedna klatka 320x240), bo FFmpeg potrafi reklamować NVENC/VA-API na maszynie bez GPU.
* Wayland (GNOME/KDE) nie ma jeszcze natywnego backendu portalowego — działa `kmsgrab`
  albo `capture_backend = "custom"` z zewnętrznym helperem.
* Audio systemowe na Windows wymaga pętli zwrotnej (Stereo Mix / VB-Cable / `virtual-audio-capturer`) —
  to ograniczenie dshow, nie programu; `medal audio` pokazuje, czego brakuje.

## Roadmapa

- [x] auto-wybór audio (pętla systemowa + mikrofon, `medal audio`)
- [x] AV1 / HEVC + 10-bit (`--codec`, `--ten-bit`), `ftyp` i próbka kodeka spójne w MP4
- [x] miniatura JPEG, metadane JSON, `medal clips` / `medal open`
- [x] hook po zapisie (webhook Discorda / dowolne polecenie)
- [x] `medal bench` — pomiar zapasu enkodera i RAM-u bufora
- [x] `capture_backend = "custom"` (furtka dla Wayland/PipeWire)
- [x] telemetria `-progress`: fps / speed / drop_frames w `status` i `bench`
- [x] jedna instancja, autostart z systemem, sygnał dźwiękowy po zapisie
- [x] osobne ścieżki audio (`audio.mix = "separate"`, `--separate-audio`)
- [x] `medal setup`, `medal trim`, `medal rm`, `medal rename`, `clips --json`
- [x] `capture.input_pipe` — Wayland (wf-recorder) i dowolne źródło surowych klatek
- [x] workflow wydań: binarki dla trzech systemów + sumy kontrolne
- [x] ikona w zasobniku Windows (`medal tray`, `autostart on --tray`)
- [ ] natywny backend `xdg-desktop-portal` (Wayland bez helperów) — obejście: `pipewiresrc` w `input_pipe`, patrz [`docs/WAYLAND.md`](docs/WAYLAND.md)
- [x] interaktywny podgląd klipu w terminalu (`medal browse`)

## Licencja

MIT.
