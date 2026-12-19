# medal na Waylandzie

Na Waylandzie nie ma `x11grab`. `medal` nie udaje, że go ma: zamiast tego podajesz
**polecenie, które pisze surowe klatki na stdout** (`capture.input_pipe`), a `medal`
wstawia je jako wejście enkodera (`-f rawvideo -pix_fmt bgra -video_size WxH -framerate fps -i pipe:0`).
Żadna klatka nie przechodzi przez pamięć Rusta — helper pisze prosto w stdin FFmpeg.

```toml
[capture]
capture_backend = "pipe"
width = 1920          # rozdzielczość, którą ma dostać enkoder (nie musi = ekran)
height = 1080
fps = 60
input_pipe = "…"      # jeden z wariantów poniżej
pipe_format = "bgra"  # bgra | nv12 — zależy od helpera
```

Sprawdź, co masz: `medal doctor` wypisze znalezione helpery i gotową konfigurację.

## Wariant A — `wf-recorder` (wlroots: sway, Hyprland, river)

```bash
# podgląd, że działa:
wf-recorder -c rawvideo -f - | head -c 1000000 >/dev/null
```

```toml
input_pipe = "wf-recorder -c rawvideo -f -"
pipe_format = "bgra"
```

Wybór monitora: `wf-recorder -o DP-1 -c rawvideo -f -` (nazwy z `wlr-randr`).
Na słabszych maszynach warto ograniczyć: `wf-recorder -c rawvideo -m -f -` (maks. jedna
klatka na raz, mniejsze ciśnienie na kompozytor).

## Wariant B — PipeWire przez GStreamer (GNOME, KDE, portal)

Portal `xdg-desktop-portal` (ScreenCast) wystawia strumień PipeWire. Najprościej dostać się
do niego GStreamerem, bez pisania klienta portalu:

```bash
# podgląd listy źródeł:
gst-device-monitor-1.0 Video/Source
```

```toml
input_pipe = "gst-launch-1.0 -q pipewiresrc ! videoconvert ! video/x-raw,format=BGRA ! fdsink fd=1"
pipe_format = "bgra"
```

Konkretne okno/monitor wybierasz przez `path=`:

```toml
input_pipe = "gst-launch-1.0 -q pipewiresrc path=<id> ! videoconvert ! video/x-raw,format=BGRA ! fdsink fd=1"
```

`<id>` bierze się z `pw-cli ls Node` (pole `object.id`) albo z `gst-device-monitor-1.0`.
Wymagane pakiety: `gstreamer1.0-tools`, `gstreamer1.0-pipewire`, `gstreamer1.0-plugins-base`.

Uwaga: `videoconvert` robi konwersję na CPU. Jeśli chcesz oszczędzić rdzenie, użyj
`pipewiresrc ! video/x-raw,format=NV12 ! fdsink` i `pipe_format = "nv12"` — wtedy enkoder
sprzętowy (VA-API) dostaje format, który sam obsłuży.

## Wariant C — `kmsgrab` (DRM/KMS, pełne GPU)

Nie przez `input_pipe`, a natywnym backendem:

```toml
[capture]
capture_backend = "kmsgrab"
```

Wymaga dostępu do `/dev/dri/card0` (grupa `video` albo uruchomienie z uprawnieniami).
To najszybsza droga (obraz zostaje na GPU), ale nie działa pod każdym kompozytorem i nie
przechwytuje kursora.

## Jak dobrać `width` / `height` / `fps`

* `width`/`height` to rozmiar, na jaki helper ma oddać klatki. Ustaw rozdzielczość **ekranu**
  (albo mniejszą — wtedy enkoder dostanie mniej pikseli i będzie miał więcej zapasu).
* Zła para = artefakty „przesuniętych” klatek (obraz wygląda jak pocięty) — sprawdź
  `wlr-randr` (wlroots) lub ustawienia GNOME.
* `fps` musi zgadzać się z tym, co realnie daje helper. `wf-recorder` bez `-r` bierze
  odświeżanie ekranu; przy 144 Hz ustaw `fps = 60` i dodaj `-r 60` do polecenia, żeby nie
  karmić enkodera 2,4× większą liczbą klatek.

## Typowe problemy

| Objaw | Przyczyna i co zrobić |
|---|---|
| czarny obraz | helper nie dostał zgody na przechwytywanie (GNOME: zezwól w oknie portalu) albo `wf-recorder` działa bez `WAYLAND_DISPLAY` |
| przekłamane kolory (zielono-różowe) | zły `pipe_format` — zamień `bgra` ↔ `nv12` (albo dopisz `format=NV12` w `gst-launch`) |
| obraz „pocięty”, klatki przesunięte | `width`/`height` nie zgadzają się z tym, co pisze helper |
| wysokie CPU w grze | `videoconvert` na CPU — zejdź na `nv12`, zmniejsz `fps`/rozdzielczość albo użyj `kmsgrab` |
| brak dźwięku | audio jest niezależne od obrazu: `medal audio` (PulseAudio), ewentualnie `audio.device = "…"` |
| HDR wygląda blado | pipe podaje 8-bit — ustaw `ten_bit = false` i `codec = "hevc"` (albo `av1`), albo nagrywaj przez `kmsgrab` |
| `medal run` od razu kończy | helper kończy się z błędem — uruchom `input_pipe` ręcznie i zobacz jego stderr; `medal` loguje go z prefiksem `[helper]` |

## Dlaczego nie ma natywnego backendu portalu

To ostatni punkt roadmapy i jest uczciwie oznaczony jako niezrobiony. Powód: natywny ScreenCast
to nie jedno wywołanie, a trzy protokoły — D-Bus (`org.freedesktop.portal.ScreenCast`:
`CreateSession` → `SelectSources` → `Start`, plus oczekiwanie na sygnały Request/Response),
przekazanie fd strumienia przez D-Bus i negocjacja formatu w PipeWire (SPA pods, buforowanie,
renegocjacja przy zmianie rozdzielczości). Bez crate'ów (`zbus`, `pipewire`) to kilka tysięcy
linii kodu protokołu — a celem projektu jest zero zależności i binarka, która nie ciągnie
supply chainu do gry. Do tego czasu `input_pipe` z `pipewiresrc` daje ten sam obraz przy
jednym procesie więcej, a `kmsgrab` omija kompozytor całkowicie.
