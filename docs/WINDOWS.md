# medal na Windows — od zera do klipu

> Szukasz okna zamiast terminala? Zainstaluj **`medal-desktop-setup.exe`** —
> natywna aplikacja z zasobnikiem, motywami i aktualizacjami. Opis:
> [`DESKTOP.md`](DESKTOP.md). Dalej opisana jest ścieżka CLI.

Wszystko poniżej to jedna sesja, ~10 minut. Każdy krok kończy się czymś, co można sprawdzić.

## 1. FFmpeg (wymagany)

```powershell
winget install Gyan.FFmpeg
```

Po instalacji **otwórz nowy terminal** i sprawdź:

```powershell
ffmpeg -version
```

Wersja 6.0+ jest potrzebna dla `ddagrab` (przechwytywanie przez DXGI Desktop Duplication, czyli
na GPU). Jeśli `ffmpeg` nie jest w `PATH`, wskaż ścieżkę ręcznie w `medal.toml`:

```toml
[runtime]
ffmpeg_path = "C:/ffmpeg/bin/ffmpeg.exe"
```

## 2. medal

Pobierz `medal-windows-x86_64.zip` z zakładki **Releases**, rozpakuj np. do `C:\Tools\medal`:

```powershell
cd C:\Tools\medal
.\medal.exe --version
.\medal.exe setup        # zmierzy sprzęt, dobierze kodek/CQ/bufor, zapisze medal.toml
```

`setup` testuje enkoder **realnie** (koduje jedną klatkę). Jeśli zobaczysz
„brak sprzętowego enkodera”, to znaczy, że FFmpeg reklamuje NVENC/AMF/QSV, ale sterownik nie
pozwala go otworzyć — zaktualizuj sterowniki GPU (NVIDIA/AMD/Intel), to zwykle wystarcza.

## 3. Dźwięk

Windows nie ma wbudowanej „pętli zwrotnej” w `dshow`, więc potrzebujesz jednego z:

| Sposób | Co dać w `medal.toml` |
|---|---|
| **Stereo Mix** (Realtek) | `audio.device = "Stereo Mix (Realtek Audio)"` |
| **VB-Cable** | `audio.device = "CABLE Output (VB-Audio Virtual Cable)"` |
| **virtual-audio-capturer** (screen-capture-recorder) | `audio.device = "virtual-audio-capturer"` |

Sprawdź, co widzi program:

```powershell
.\medal.exe audio
```

Lista pokazuje urządzenia z rozpoznanym typem: `system` (to, co gra gra) i `mikrofon`.
`audio.device = "auto"` wybiera pierwszą pętlę. Mikrofon dołóż przez `--mic auto`
(albo `mic_device = "auto"`), a żeby mieć je **osobno** w pliku:
`audio.mix = "separate"` / `--separate-audio`.

## 4. Pierwszy klip

```powershell
.\medal.exe doctor      # enkoder (z testem), źródło obrazu, audio, filtry
.\medal.exe run         # bufor startuje; F8 zapisuje ostatnie 30 s
```

W drugim oknie (albo z tray'a): `medal.exe save --seconds 20 --title "ace"`.
Pliki lądują w `clips\` jako `2026-12-19_18-30-05_Elden Ring.mp4` — nazwa bierze się z okna gry.

## 5. Autostart

```powershell
.\medal.exe autostart on      # wpis w HKCU\...\Run, uruchamiany zminimalizowany
.\medal.exe autostart status
```

Druga kopia `medal.exe run` odmówi startu (port sterowania jest zajęty) — nie ma ryzyka, że
dwie kopie będą kodować ten sam obraz.

## 6. Przeglądarka klipów w terminalu

```powershell
.\medal.exe browse
```

Lista klipów po lewej, podgląd klatki po prawej (prawdziwy obraz z klipu, rysowany
półblokami w Windows Terminal / nowym cmd). `↑/↓` wybór, `←/→` przewijanie podglądu,
`Enter` odtwarzacz, `r` nazwa, `d` usunięcie (z potwierdzeniem), `q` wyjście.
W starym cmd bez obsługi ANSI 24-bit kolory mogą wyglądać płasko — Windows Terminal
albo `wt.exe` są tu bezpiecznym wyborem.

## 7. Ikona w zasobniku (tray)

Jeśli nie chcesz trzymać okna konsoli, uruchamiaj `medal tray` — to ten sam bufor,
tylko sterowany z ikony przy zegarze:

```powershell
.\medal.exe tray                     # ikona + menu; sam uruchamia bufor
.\medal.exe autostart on --tray      # to samo po zalogowaniu, bez okna
```

* dwuklik na ikonie = zapisz klip z bufora (tytuł z okna gry),
* prawy przycisk = *Zapisz ostatnie N s*, *Uruchom/Zatrzymaj*, *Otwórz folder klipów*,
  *Otwórz medal.toml*, *Zakończ*,
* podpowiedź ikony mówi, czy bufor działa i ile sekund trzyma,
* *Zakończ* zatrzymuje też bufor, który tray uruchomił,
* gdy explorer się zrestartuje, ikona wraca sama.

## Typowe problemy

| Objaw | Przyczyna i co zrobić |
|---|---|
| `nie znaleziono FFmpeg` | `ffmpeg.exe` nie w `PATH` — ustaw `runtime.ffmpeg_path` |
| `enkoder X nie startuje na tej maszynie` | sterownik GPU albo brak obsługi w FFmpeg — `medal doctor`, potem aktualizacja sterowników |
| brak `ddagrab` | FFmpeg < 6.0 — `winget upgrade Gyan.FFmpeg` albo `capture_backend = "gdigrab"` (CPU) |
| klip bez dźwięku | brak pętli zwrotnej — patrz sekcja 3 |
| `bufor jest pusty` | zapis w pierwszych sekundach po starcie — poczekaj, aż `medal status` pokaże okno bufora |
| gra w exclusive fullscreen nie jest nagrywana | przełącz na „borderless windowed” albo użyj `capture_backend = "gdigrab"` |
| F8 nie działa w grze | gra przechwytuje klawisz — użyj `medal save` (można podpiąć pod makro) |
| brak ikony przy zegarze | `medal tray` uruchomiony bez uprawnień? Sprawdź `medal status`; ikona wraca po restarcie explorera |
| dwuklik nie zapisuje klipu | bufor jeszcze nie działa — menu → *Uruchom nagrywanie*, potem `medal status` |
| za duży RAM | `medal bench` pokaże, ile sekund mieści się w `max_buffer_mb`; zmniejsz `buffer_seconds` |

## Co pokazać, gdy coś nie działa

```powershell
.\medal.exe report              # jeden plik: doctor + audio + status + config
.\medal.exe report --bench      # to samo z pomiarem wydajności
.\medal.exe report --save-as -  # na ekran (np. do skopiowania)
```

Raport sam ukrywa token sterowania, webhook i nazwę użytkownika w ścieżkach — można go
wkleić do zgłoszenia bez czyszczenia. Starszy sposób (dwa pliki):

```powershell
.\medal.exe doctor > doctor.txt
.\medal.exe bench  > bench.txt
```

`doctor` wypisuje: system, FFmpeg, enkodery (lista vs test), źródła obrazu, audio i konfigurację
udostępniania.
