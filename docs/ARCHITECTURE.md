# Architektura

## 1. Cel

Zapisać klip z ostatnich N sekund, **nie wpływając** na rozgrywkę:

* brak dekodowania obrazu, brak skalowania na CPU, brak kopii klatek przez RAM,
* brak ponownego kodowania przy zapisie klipu,
* pamięć proporcjonalna do **bitrate × czas**, nie do liczby pikseli,
* opóźnienie od wciśnięcia klawisza do pliku na dysku rzędu kilkudziesięciu milisekund.

Kluczowa decyzja: bufor powtórki przechowuje **już zakodowane pakiety**, a nie klatki.
Dzięki temu bufor 30 s 1080p60 zajmuje ~60-100 MB i nie rośnie z rozdzielczością w sposób
kwadratowy.

## 2. Podział na procesy i wątki

```
proces medal
├── main            pętla sterująca (200 ms tick): komendy, restart, shutdown
├── medal-reader    czyta stdout FFmpeg, parsuje moof/mdat, wkłada do pierścienia
├── medal-stderr    loguje ostrzeżenia FFmpeg (ostatnie 60 linii trzyma w pamięci)
├── medal-ipc       TCP 127.0.0.1:42173 -> SAVE / STATUS / STOP / RESTART
└── medal-hotkey    polling klawisza (Windows) lub evdev (Linux)

proces potomny: ffmpeg   (przechwytywanie + kodowanie + fragmentacja MP4)
```

FFmpeg wykonuje całą pracę „ciężką”, ale **nigdy nie dotykamy jego wątku gry**: to osobny proces,
a my czytamy tylko strumień skompresowanych bajtów. Wątek gry (a właściwie kompozytor systemu)
nie ma pojęcia, że nagrywamy — poza kilkoma procentami GPU na enkoderze.

Gdy proces `medal` zginie, FFmpeg dostaje `EPIPE` na `stdout` i kończy się sam. Nie zostają
osierocone procesy nagrywające.

## 3. Pipeline FFmpeg

Windows (domyślnie):

```
-f lavfi -i ddagrab=framerate=60:output_idx=0:draw_mouse=1
-filter_complex "[0:v]hwmap=derive_device=cuda[vout]" -map [vout]
-c:v h264_nvenc -preset p4 -tune ll -rc vbr -cq 21 -b:v 0 -zerolatency 1 -rc-lookahead 0
-g 120 -bf 0 -forced-idr 1
-movflags +frag_keyframe+empty_moov+default_base_moof -flush_packets 1
-f mp4 pipe:1
```

* `ddagrab` to Direct3D11 Desktop Duplication — klatka zostaje w teksturze GPU.
* `hwmap=derive_device=cuda` mapuje ją bez kopii do NVENC.
* `-bf 0` + `-forced-idr` + `-g fps*2` dają IDR co 2 s, więc każdy fragment MP4 zaczyna się od
  klatki kluczowej, a cięcie jest dokładne i natychmiastowe.
* `empty_moov + frag_keyframe + default_base_moof` → FFmpeg może pisać do potoku (niemożliwe dla
  zwykłego MP4) i wysyła `moof`+`mdat` co ~2 s; `default_base_moof` sprawia, że offsety w `trun`
  są liczone względem początku `moof`, co pozwala trzymać fragment w jednym buforze.

Na Linuksie źródłem jest `x11grab` (XShm) lub `kmsgrab` (DRM, zostaje na GPU), a enkoderem
NVENC/VA-API. W razie braku sprzętu program schodzi na `libx264 -preset veryfast -tune zerolatency`.

## 4. Parser fragmentów (`src/mp4/parse.rs`)

Czytamy strumień box po boxie (`BoxStream`), z twardym limitem rozmiaru boxa (512 MiB) i bez
paniców na uszkodzonych danych. Dla `moof`:

1. `mfhd` → numer sekwencji,
2. dla każdego `traf`: `tfhd` (domyślne rozmiary/czasy/flagi, ewentualny `base_data_offset`),
   `tfdt` (bazowy czas dekodowania), `trun` (offsety, rozmiary, flagi, composition offsets),
3. offsety z `trun` są **indeksami w naszym buforze**, bo trzymamy `moof` i `mdat` sklejone,
4. `sample_is_non_sync_sample` (bit 16 flag) wyznacza klatki kluczowe.

`tfdt` jest źródłem absolutnego czasu; gdy go brak, używamy kursora czasu per tor.

Wynik: `Fragment { buf: Arc<Vec<u8>>, samples: Vec<SampleView>, start, end, key }`.
Payload **nie jest kopiowany** — `SampleView.off` wskazuje miejsce w `Arc`-owanym buforze.

## 5. Pierścień (`src/ring.rs`)

```rust
VecDeque<Arc<Fragment>>   // limit: window_secs oraz max_bytes
```

* `push` dokłada fragment i przycina z przodu, gdy przekroczone jest okno czasowe albo budżet bajtów,
* `snapshot(sekundy)` klonuje **tylko `Arc`-y** i przesuwa początek do pierwszej klatki kluczowej,
* zamek mutex jest trzymany przez mikrosekundy, więc wątek czytający nigdy nie czeka na dysk.

Zapis klipu: zrzut wskaźników → złożenie struktury `Clip` → zapis pliku. Wszystko poza zamkiem.

## 6. Muxer (`src/mp4/write.rs`)

Klip jest **progresywnym** MP4 (czyli „faststart”: `ftyp`, `moov`, `mdat`), więc od razu nadaje się
do wrzucenia na Discorda/YouTube i do przewijania.

Budujemy pełne tablice próbek własnym kodem:

| box | zawartość |
|---|---|
| `ftyp` | `isom` + `iso2/avc1/mp41` |
| `moov/mvhd` | timescale 1000, czas trwania = max z torów |
| `trak/tkhd` | id, czas trwania w timescale filmu, wymiary 16.16 |
| `trak/edts/elst` | pusta edycja, gdy audio zaczyna się później niż wideo |
| `mdia/mdhd` | timescale toru, czas trwania w tickach |
| `mdia/hdlr` | `vide` / `soun` |
| `minf/vmhd|smhd`, `dinf/dref/url` | standard |
| `stbl/stsd` | **kopiowane 1:1** z `moov` enkodera (avcC/hevcC/esds zostają nietknięte) |
| `stbl/stts`, `ctts`, `stss`, `stsz` | z czasów/rozmiarów/flags próbek |
| `stbl/stsc` | jedna próbka = jeden chunk (najprostszy poprawny wariant) |
| `stbl/stco` lub `co64` | offsety w `mdat` |

Dwie fazy: najpierw liczymy `moov` z offsetami 0, dzięki czemu znamy jego długość, potem budujemy
go ponownie z prawdziwą bazą `mdat`. Rozmiar `moov` nie zależy od wartości offsetów, więc wynik jest
deterministyczny. Powyżej ~4 GiB automatycznie włączamy `co64`.

**Wyrównanie A/V**: punktem zerowym jest pierwsza próbka wideo (klatka kluczowa). Audio może
zaczynać się kilka-kilkanaście milisekund później — zamiast przesuwać jego znaczniki (co
rozjechałoby synchronizację), dodajemy `elst` z pustą edycją o długości tego opóźnienia.

## 7. Sterowanie i hotkey

* TCP na `127.0.0.1` (nie `0.0.0.0`), opcjonalny token; polecenia jednolinijkowe.
* Windows: `GetAsyncKeyState` w pętli 100 Hz — jedno wywołanie FFI, bez okna i bez przechwytywania
  klawisza grze (w przeciwieństwie do `RegisterHotKey`).
* Linux: czytanie `struct input_event` z `/dev/input/eventN` (bez crate'a, offsety liczone pod
  32/64 bit), z łagodnym komunikatem, gdy brak uprawnień.
* `SIGINT`/`SIGTERM` (Unix): handler tylko ustawia `AtomicBool` (async-signal-safe), pętla główna
  robi porządne `kill()` + `wait()` na FFmpeg.

**Tray (Windows).** `src/tray.rs` to jedyne miejsce z kodem Win32 poza hotkeyem: rejestracja
klasy okna, ukryte okno, `Shell_NotifyIconW` (`NIM_ADD/MODIFY/DELETE`), menu
(`CreatePopupMenu` + `TrackPopupMenu` z `TPM_RETURNCMD`) i pętla `GetMessageW`. Stan żyje
w `thread_local!`, więc `wnd_proc` nie potrzebuje `Send`-owanych globali. Tray nie koduje
nic sam: `PING`/`SAVE`/`STOP` idą przez to samo gniazdo sterujące co CLI (z tokenem), a `PING`
ma 250 ms timeoutu, żeby menu nie zamarzało, gdy demon właśnie muxuje klip. Zapis klipu leci
w osobnym wątku (balonik „zapisano” przez `NIF_INFO`). Tray uruchamia `medal run` jako dziecko
(`CREATE_NO_WINDOW`, ten sam `--config`) i zamyka je przy *Zakończ*; po restarcie explorera
ikona wraca dzięki `RegisterWindowMessageW("TaskbarCreated")`.

## 8. Odporność na awarie

* Jeśli FFmpeg padnie (brak sterownika NVENC, brak dostępu do `:0`, zły monitor), pętla główna
  wypisuje ostatnie linie `stderr` i **eskaluje** do bezpieczniejszego wariantu:
  `x264` → `x264` + capture CPU (`gdigrab`/`x11grab`) → poddanie się z kodem błędu.
* Każdy błąd parsera jest raportowany i nie zabija procesu — pojedynczy uszkodzony fragment jest
  pomijany, bufor czyści się przy nowym `moov`.
* Nazwy plików nigdy nie nadpisują istniejących klipów.

## 9. Audio, kodeki i udostępnianie

**Audio (od instalacji).** `src/audio.rs` odpytuje system tym, co już mamy — FFmpeg i `pactl`:

| Platforma | Źródło listy | Rozpoznanie pętli systemowej |
|---|---|---|
| Windows | `ffmpeg -list_devices true -f dshow -i dummy` | nazwa zawiera `virtual-audio-capturer`, `stereo mix`, `cable output`, `voicemeeter`, `what u hear` |
| Linux | `pactl list short sources` | nazwa kończy się `.monitor`, dodatkowo `@DEFAULT_MONITOR@` |
| macOS | `ffmpeg -f avfoundation -list_devices true -i ""` | `BlackHole`, `Soundflower`, `Loopback`, `Aggregate` |

`audio.device = "auto"` bierze pierwszą pętlę (Linux: zawsze `@DEFAULT_MONITOR@` jako fallback),
`mic_device = "auto"` pierwszy mikrofon; oba trafiają do `-filter_complex` jako
`[1:a][2:a]amix=inputs=2:duration=longest:normalize=0`. Gdy urządzenia nie ma, pipeline startuje
bez audio zamiast umierać — a trzecia próba restartu (`session::fallback_plan`) dodatkowo wyłącza
audio, bo to najczęstsza przyczyna „FFmpeg wyszedł od razu”.

**Kodeki.** `encoder = "auto"` + `codec = h264|hevc|av1` wybiera enkoder z listy per platforma,
ale **nie wierzy samej liście**: `Ffmpeg::encoder_works` koduje jedną klatkę 320x240 i sprawdza
kod wyjścia (wynik cache'owany na proces). Bez tego Ubuntu z ffmpeg 8 reklamuje `h264_nvenc`,
`hevc_vaapi` i spokrewnione bez GPU, a pipeline umiera dopiero przy starcie — tak właśnie
`bench`/`setup` wybrały NVENC na maszynie bez karty. Teraz
(`AUTO_H264` / `AUTO_HEVC` / `AUTO_AV1`), a gdy żądany kodek jest niedostępny, schodzi niżej,
zamiast odmawiać nagrywania. 10-bit (`ten_bit`) idzie przez `p010le` (GPU) / `yuv420p10le` (CPU),
a na ścieżce `ddagrab → hwmap → cuda` przez `scale_cuda=format=p010le`; jeśli `scale_cuda`
nie ma, 10-bit jest wyłączany zamiast generować błąd w połowie strumienia.

**MP4 dla HEVC/AV1 — dlaczego to prawie nic nie kosztowało.** `moov` z init-segmentu FFmpeg jest
kopiowany do wyniku w całości, więc `stsd` (a z nim `avcC` / `hvcC` / `av1C`) jest **bajt w bajt**
oryginalny — nie budujemy tych pudełek ręcznie i nie ruszamy `hvcC`. Zmienia się tylko major brand
w `ftyp`: `codec_brand()` czyta FourCC pierwszej próbki (`stsd[20..24]`) i wystawia
`avc1` / `hvc1` / `av01`. `selftest` sprawdza tę spójność (brand == próbka kodeka).

**Udostępnianie (`src/share.rs`).** Po zapisie: sidecar JSON (`<klip>.json`: tytuł, gra, czas,
bajty, pipeline, data), miniatura JPEG (`ffmpeg -ss … -frames:v 1`), opcjonalny hook
(`{file} {thumb} {title} {game} {seconds} {bytes}`) i webhook Discorda. HTTPS bez crate'ów nie ma,
więc upload idzie przez `curl`, jeśli jest w `PATH` — hook i webhook są best-effort: ich błąd
nigdy nie psuje zapisanego klipu.

**Nazwa klipu.** `src/game.rs` czyta tytuł okna fokusu (`GetForegroundWindow`+`GetWindowTextW` na
Windows, `xdotool` na X11, `None` na macOS bez uprawnień Accessibility). Tytuł zastępuje „clip”
tylko wtedy, gdy użytkownik nie podał nazwy.

**Balans gry i mikrofonu.** `[audio] game_volume` / `mic_volume` (plus `--game-volume`,
`--mic-volume`) nie zmieniaja kolejnosci wejsc: gdy oba sa rowne 1.0, graf filtrow wyglada
dokladnie jak wczesniej (`amix ... normalize=0`), a filtr `volume` dokladany jest tylko dla
sciezki, ktora ktos realnie sciszył/podglosnil (`volume_filter`). Przy jednym wejsciu (tylko
petla albo tylko mikrofon) filtr trafia na `[1:a]` i mapa idzie z `[aout]`.

## 10. Telemetria, jedna instancja, porządki w klipach

**Telemetria.** `-progress` pisze do małego pliku w katalogu tymczasowym (`src/progress.rs`),
a wątek `medal-progress` odpytuje go co 400 ms i wrzuca liczby do atomików w `Stats`.
Pipe z MP4 zostaje nietknięty, więc pomiar nie kosztuje pipeline'u ani jednego bajtu kopii.
`medal status` pokazuje wtedy `fps`, `speed` (zapas względem realtime), `drop_frames`/`dup_frames`
i bitrate — to jest odpowiedź na „czy to zabiera klatki”, a nie szacunek. Ten sam plik czyta
`medal bench` i `medal setup`, żeby dobrać ustawienia pod zmierzony sprzęt.

**Jedna instancja.** `ipc::serve` binduje port sterowania **synchronicznie**, przed startem
jakiegokolwiek enkodera. Druga kopia `medal run` dostaje błąd, pyta `STATUS` i kończy się kodem 3
z podpowiedzią — dwie kopie nigdy nie będą kodować tego samego obrazu.

**Cięcie bez re-encode.** `medal trim` używa `-c copy`, więc przestawia tylko indeksy próbek;
start ląduje na klatce kluczowej (maks. jeden GOP wcześniej). `rename` przenosi też sidecar i
miniaturę oraz poprawia `title` w JSON, `rm` usuwa wszystkie trzy pliki razem.

**Przegladarka w terminalu.** `src/tui.rs` nie ciagnie zadnego TUI-crate'a: tryb raw to
`stty raw -echo` (Unix) albo `SetConsoleMode` bez `ENABLE_LINE_INPUT` i z
`ENABLE_VIRTUAL_TERMINAL_INPUT` (Windows), rozmiar z `stty size` / `GetConsoleScreenBufferInfo`,
a klawisze czytamy bajt po bajcie z malym buforem na „oddane” bajty (samotny ESC nie zjada
nastepnego klawisza). Klatke podgladu wyciaga FFmpeg do `rgb24` na stdout — bez plikow
tymczasowych — i rysujemy ja polblokami `▀` (`38;2;r;g;b` + `48;2;r;g;b`) dwa piksele na
wiersz. Podglad jest cache'owany po `(plik, pozycja)`, a `←/→` przesuwaja `-ss` po klipie.
Alt-screen (`?1049h`) wraca do stanu sprzed uruchomienia, takze w hooku paniki; bez TTY
(takze w CI) `medal browse` wypisuje zwykla liste.

## 11. Źródła spoza FFmpeg: `input_pipe` i profile gier

**`capture.input_pipe`** odwraca kierunek: to nie my czytamy stdout FFmpeg, a helper pisze
surowe klatki na **stdin** FFmpeg (`-f rawvideo -pix_fmt bgra -video_size WxH -framerate fps -i pipe:0`).
`Pipeline::start` uruchamia helper (`sh -c` / `cmd /C`), bierze jego `stdout` i podaje jako
`Stdio` wejścia enkodera, a `stderr` helpera loguje z prefiksem `[helper]`. Helper jest zabijany
razem z pipeline'em. Tak działa Wayland (`wf-recorder -c rawvideo -f -`) bez pisania klienta
portalu, a przy okazji dowolne inne źródło klatek.

**Profile gier.** `[profiles]` to sekcja z dowolnymi kluczami, więc parser obsługuje ją przed
rygorystycznym dopasowaniem kluczy: `"cs2.exe" = "fps=120 quality=18"` → `GameProfile`.
W pętli sesji co ~10 tyknięć (2 s) czytamy proces okna z fokusem (`GetForegroundWindow` +
`QueryFullProcessImageNameW`, na X11 `xdotool getwindowpid` + `/proc/<pid>/cmdline`), a gdy
pasuje inny profil niż aktywny — restart pipeline'u z nałożonymi ustawieniami. Bufor (okno
pierścienia) celowo **nie** jest częścią profilu, żeby nie alokować RAM-u od nowa.

**Raport diagnostyczny.** `medal report` (`src/report.rs`) nie duplikuje logiki `doctor`:
uruchamia *to samo binarke* z `doctor`/`audio`/`status`/`bench` i zbiera stdout, wiec raport nie
moze sie rozjechac z tym, co widzi uzytkownik. Sekrety sa czyszczone na poziomie `Config`
(`control_token`, `share_webhook`, `share_hook` -> `«ukryte»`), a sciezka domowa zamieniana na `~`.
Kazda sekcja jest ucinana do 220 linii, zeby raport nie puchl.

**Pomiar enkoderow (`bench --matrix`).** Petla po wszystkich `EncoderKind`: odsiew po liscie
FFmpeg, potem probe jednej klatki (`encoder_works`), potem krotki `build_plan` + syntetyczne
przechwycenie i telemetria `-progress`. Wyniki sortowane po zapasie; dwie rekomendacje liczone
czystymi funkcjami (`pick_fastest` — sprzet z zapasem >= 1.15x, `pick_leanest` — najmniejszy
bitrate przy zapasie >= 1.5x), wiec da sie je testowac bez GPU.

**Wayland.** Swiadoma decyzja: zamiast klienta portalu `input_pipe` (helper -> stdin FFmpeg),
bo to dziala z `wf-recorder`, `gst-launch-1.0 pipewiresrc` i dowolnym innym zrodlem. Warianty
i ograniczenia opisuje `docs/WAYLAND.md`; natywny backend portalu wymaga D-Bus + PipeWire
(bez crate'ow to tysiace linii protokolu), dlatego pozostaje w roadmapie.

## 12. Weryfikacja

Format został sprawdzony na prawdziwym strumieniu FFmpeg 9.0 (`testsrc2` + `libx264`,
`-movflags +frag_keyframe+empty_moov+default_base_moof`), a nie tylko „z pamięci”:

* `moof` jest boxem nadrzędnym — parser wchodzi do jego dzieci (`mfhd`, `traf`),
  co pilnuje test regresyjny `parses_moof_with_nested_traf` (z ręcznie zbudowanym
  `moof/traf/tfhd/tfdt/trun` + `mdat`),
* offsety z `trun` faktycznie wskazują początek danych próbki w `mdat`
  (próbki wideo zaczynają się od 4-bajtowego prefiksu długości NAL, audio od surowej ramki AAC),
* zmontowany klip odtwarza się w FFmpeg: `Duration: 6.00`, wideo 360 klatek
  (6 s × 60 fps), audio start 0.016 s (z `elst`), seek działa (bo `moov` jest przed `mdat`),
* cięcie na środku strumienia trafia w klatkę kluczową i daje dokładnie tyle klatek, ile ma okno.

To samo sprawdza **CI** na prawdziwym FFmpeg 8.0.1 (Ubuntu 24.04), dla trzech kodeków:

| ścieżka | wynik z CI |
|---|---|
| H.264 (`libx264`) | 3 fragmenty, 360 próbek, 6.00 s, próbka `avc1`, `brand=true` |
| HEVC (`libx265`) | 15 fragmentów, 360 próbek, 6.00 s, próbka `hvc1`, `brand=true` |
| AV1 (`libsvtav1`) | 3 fragmenty, 360 próbek, 6.00 s, próbka `av01`, `brand=true` |

Dodatkowo, poza CI, strumień AV1 przepuszczono przez port muxera w Pythonie (ten sam algorytm:
kopiowanie `stsd`, `stco`/`stsz`/`stts` z fragmentów) i plik odtworzył się w FFmpeg:
`Video: av1 (libdav1d) (Main) (av01), 1280x720, 60 fps`, `Duration: 00:00:06.00`.

Dwie lekcje z tych przebiegów, obie zapisane w kodzie:

* okno pierścienia musi być **większe** niż próg „mam dość materiału” — ewikcja trzyma zapas
  *pod* oknem, więc przy równych wartościach warunek nigdy nie zadziała (selftest czekał do
  deadline'u i raportował półpusty bufor),
* `-svtav1-params pred-struct=0` wymusza all-intra i część buildów SVT-AV1 odrzuca to razem
  z `-g` („Could not open encoder”); samo `-preset/-crf/-g` działa wszędzie.

W repo jest też `medal selftest`, który robi dokładnie to samo na maszynie użytkownika,
bez potrzeby uruchamiania gry (`--codec hevc|av1` przełącza ścieżkę kodeka).

## 13. Co można poprawić dalej

* `kmsgrab` + VA-API bez `hwdownload` na Linuksie (pełne GPU→GPU),
* własny muxer z `sidx`/`mfra`, żeby klipy były też indeksowalne strumieniowo,
* zapis dwóch ścieżek audio (gra/mikrofon) do późniejszego miksowania,
* backend Wayland (xdg-desktop-portal → PipeWire → VA-API).
