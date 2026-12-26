# Aplikacja okienkowa `medal-desktop` (Windows)

Natywne okno medal: bez Electrona, bez przeglądarki, bez zależności z crates.io.
Interfejs rysuje Win32/GDI, a silnik klipowania (`medal.exe`) pracuje w tle —
okno nigdy nie blokuje się na FFmpeg, sieci ani zapisie klipu.

```
┌──────────────────────────────────────────────────────────────────────────┐
│ ▮ medal   v1.9.3                                        ─   ▢   ✕        │  ← własny pasek tytułu
├──────────────┬───────────────────────────────────────────────────────────┤
│ Start        │  Biblioteka                                               │
│ Biblioteka   │  Wszystkie nagrania — miniatury, gry i linki              │
│ Ustawienia   │  [Odśwież] [Folder klipów]                 12 klipów       │
│ Aktualizacje │  ┌───────────┐ ┌───────────┐ ┌───────────┐                │
│ Dziennik     │  │ ▷ Elden   │ │ ▷ CS2     │ │ ▷ Fortnite│  ← miniatury   │
│              │  │   0:30    │ │   0:15    │ │   1:02    │   16:9 z GDI+  │
│ ● Bufor      │  └───────────┘ └───────────┘ └───────────┘                │
│ Motyw: …     │  ┌───────────┐ ┌───────────┐                              │
│ wersja 1.9.3 │  │ ▷ Wiedźmin│ │ ▷ Bez gry │                              │
└──────────────┴───────────────────────────────────────────────────────────┘
```

## Instalacja

1. Pobierz `medal-desktop-setup.exe` z [Releases](https://github.com/rejson59/medal-in-rust/releases).
2. Uruchom instalator. Bez UAC: wszystko trafia do `%LOCALAPPDATA%\Programs\medal`.
3. Instalator tworzy:
   * skrót **medal** w menu Start (ikona i nazwa z zasobów `.exe`),
   * skrót **medal (cicho w tle)** → `medal-desktop.exe --start-hidden`,
   * skrót na pulpicie (opcja, domyślnie włączona),
   * wpis w *Aplikacje i funkcje* z deinstalatorem (`uninstall.exe`).

Ręczne uruchomienie bez instalatora: skopiuj `medal.exe` i `medal-desktop.exe`
do jednego katalogu i uruchom `medal-desktop.exe` (albo `medal desktop`).
Program szuka `medal.exe` obok siebie (a potem w `PATH`), nigdy „w katalogu bieżącym”.

## Co jest w interfejsie

| Element | Zachowanie |
|---|---|
| Pasek tytułu | Ikona + nazwa, **plakietki stanu** („Bufor działa / wyłączony”, klawisz i długość bufora, „Auto-klip ON/OFF” jak w Medal); kliknięcie „Bufor wyłączony” uruchamia bufor, kliknięcie „Auto-klip” włącza/wyłącza auto-cięcie, a „Zapisz F8” zapisuje klip z dowolnej strony. Przeciąganie, dwuklik = maksymalizacja, Aero Snap do krawędzi, własne przyciski minimalizuj/maksymalizuj/zamknij. |
| Sidebar | Jak w oryginalnym kliencie Medal: **Start, Biblioteka, Albumy, Gry** (`Ctrl+1`..`Ctrl+4`), a na dole zajętość dysku przez klipy, **zębatka otwierająca Ustawienia**, stan bufora, przełącznik motywu i numer wersji. |
| Start | **Pasek nagrywania**: nazwa gry z okna w fokusie albo „Czekam na grę” i przycisk „Zapisz klip” z aktualnym klawiszem. Pod nim **„Zapisz szybko: 15 s / 30 s / 60 s”** — jednym kliknięciem zapisujesz wybrany kawałek bufora. Dalej stan bufora (pamięć, długość, fps, bitrate), kafelki statystyk, akcje: uruchom/zatrzymaj bufor, zapisz klip, odśwież, folder klipów, dziennik. Lista ostatnich klipów z przyciskiem „Otwórz”. |
| Biblioteka | Pasek jak w oryginalnym kliencie: szukanie po lewej i **trzy rozwijane filtry po prawej** — **Gry**, **Widoczność** (*Wszystkie / Na urządzeniu / Udostępnione*), **Sortuj** (*Najnowsze / Najstarsze / Największe / Najdłuższe / Nazwa A–Z*). Aktywne filtry widać jako chipy („Wyczyść filtry” zwraca wszystko). Siatka kart z miniaturami 16:9: nazwa gry na miniaturze, gwiazdka ulubionych, czas w rogu, tytuł i data. Klik otwiera kartę klipu. Pusta biblioteka i „Nic nie znaleziono” różnią się komunikatami. |
| Albumy | Sześć kolekcji liczonych z metadanych: **Ostatnie 7 dni**, **Ulubione** (gwiazdka na karcie), **Udostępnione** (mają link), **Duże klipy** (>100 MB), **Długie klipy** (>60 s), **Ostatnio usunięte** (z przywracaniem). Kliknięcie zawęża bibliotekę; pliki nie są kopiowane. |
| Gry | Nazwa klipu z okna gry, **auto-klip z logu gry** (włącznik, gotowe ustawienia dla CS2/CS:GO, Dota 2 i innych gier z angielskim logiem, pole na ścieżkę do pliku/folderu z logiem + przycisk „Sprawdź” z podglądem wykrytego logu, długość 15/30/60 s; włącznik jest też klikalny na pasku tytułu), lista profili per gra (`[profiles]`) z CQ i fps zmienianymi w miejscu, dodawanie gry z fokusu i usuwanie profili. |
| Klip | Duży podgląd z **odtwarzaniem w oknie** (kliknięcie w obraz, `Spacja` albo „Odtwórz / Pauza”, przewijanie kliknięciem na pasek postępu, „Zapętl”, bez otwierania zewnętrznego programu; nadal jest też „Otwórz”), metadane (gra, data, długość, rozmiar, ścieżka) i akcje: **Udostępnij** (link z progressem), **Kopiuj** link, **Wycofaj** (zwraca klip do „Na urządzeniu”), Otwórz, Folder, Usuń (przenosi do „Ostatnio usunięte”, z potwierdzeniem) oraz **przycinanie** — oś czasu z paskiem 8 klatek podglądu z klipu i uchwytami (wycinek zaznaczony limonkową ramką), zakresy 5/15/30 s / całość i „Odetnij” (nowy plik obok). Przełączniki przy eksporcie: **Dokładne cięcie** (re-kodowanie co do klatki zamiast skoku do klatki kluczowej), **Głośność** (50 / 100 / 150 %) oraz **Dźwięk** (*Wszystko / Tylko gra / Tylko mikrofon / Bez dźwięku*; „Tylko mikrofon” wymaga `audio.mix = separate`). Dodatkowo **Prędkość** (0,5× / 1× / 2×) dla zapisywanego wycinka, **Usuń zaznaczone** (wypina środek i skleja dwie części w nowy klip) oraz **Napis** (krótki podpis np. „ACE 1v5” w górnym lub dolnym rogu, dodawany przy eksporcie). Strzałki ‹ › przechodzą do poprzedniego/następnego klipu. Poniżej metadane: **dzieje publikacji** (linki z poprzednich wysłań). |
| Ustawienia | Sekcje **Nagrywanie / Aplikacja / Aktualizacje / Dziennik** (jak w Medal). Nagrywanie: silnik, klawisz, chmura + **prezty jakości obrazu** (Medal = stały bitrate, Medium/High/Very High/Ultra = stała jakość), **tryb klatek** (VFR/CFR), **zakres kolorów** (limited/full) i **kodek audio** (Opus/AAC). Aplikacja: motyw (systemowy/ciemny/jasny), minimalizacja i zamknięcie do zasobnika, start zminimalizowany, automatyczne aktualizacje, ścieżki do pliku ustawień, logu i katalogu danych (przyciski „Otwórz”). |
| Aktualizacje | Wersja, źródło, „Sprawdź aktualizacje”, changelog nowej wersji, pobieranie z paskiem postępu, „Zainstaluj i zamknij”. |
| Dziennik | Ostatnie wpisy logu (mono, kolory poziomów), przyciski: odśwież, otwórz plik, folder logów, archiwizuj. |

### Motyw i wygląd

* Domyślnie **motyw systemowy** — aplikacja słucha `WM_SETTINGCHANGE` i zmienia
  paletę w locie, bez restartu i bez białego błysku (ciemna ramka DWM ustawiana
  jest przed pierwszym `ShowWindow`).
* Paleta jak w kliencie **medal.tv**: głęboka grafitowa baza (`#0E0E11`,
  karty `#1A1A20`) i jeden **limonkowy akcent** (`#b8e63c`). Cienkie ramki
  1 px, promienie 8–12 px, siatka 4 px, brak gradientów i cieni.
* Miniatury biblioteki to JPEG-i zapisywane przy każdym klipie; dekoduje je
  **GDI+** (`gdiplus.dll`, bez crate'ów) i skaluje `StretchBlt` z filtrem
  HALFTONE. Cache po ścieżce i czasie modyfikacji — przewijanie siatki nie
  dekoduje tego samego pliku w każdej klatce.
* Mikroanimacje: 120 ms przejścia podświetleń; respektują ustawienie Windows
  „Wyłącz efekty animacji” (`SPI_GETCLIENTAREAANIMATION`).

### Zasobnik (tray)

* Ikona z tego samego pliku `.ico` co okno i `.exe` (16/32/48/256 px).
* Lewy klik / dwuklik — pokazuje okno; prawy klik — menu:
  *Otwórz medal*, *Zapisz klip*, *Uruchom/Zatrzymaj bufor*, *Ustawienia*,
  *Sprawdź aktualizacje*, *Zakończ medal*.
* Zachowanie minimalizacji i zamykania konfiguruje się w Ustawieniach:
  „Minimalizuj do zasobnika” i „Zamykaj do zasobnika” (domyślnie włączone).
* Start w tle bez okna: `medal-desktop.exe --start-hidden`.

### Skróty klawiszowe

| Skrót | Działanie |
|---|---|
| `Ctrl+1` … `Ctrl+4` | Start, Biblioteka, Albumy, Gry (Ustawienia: zębatka na dole paska) |
| `F5`, `Ctrl+R` | odśwież stan (status, klipy, logi) |
| `F8`, `Ctrl+S` | zapisz klip z bufora |
| `Ctrl+F` | szukanie klipów (przechodzi na Bibliotekę) |
| `Ctrl+U` | sprawdź aktualizacje (przechodzi na stronę Aktualizacje) |
| `Ctrl+,` | Ustawienia |
| `Ctrl+M` | minimalizuj (do zasobnika, jeśli tak ustawiono) |
| `←`, `→` | poprzedni / następny klip na karcie klipu |
| `Enter` | otwórz klip z karty w systemowym odtwarzaczu |
| `Spacja` | odtwórz / wstrzymaj klip w podglądzie |
| `Backspace`, `Esc` | powrót z karty klipu (lub zamknięcie menu / wygaszenie paska) |
| `Delete` | przenieś zaznaczony klip do „Ostatnio usunięte” (z potwierdzeniem) |
| `Esc`, `Ctrl+W`, `Ctrl+Q` | ukryj okno / zamknij według ustawień (gdy nie ma menu, karty ani paska) |

Skróty nie przechwytują pisania: podczas edycji pola tekstowego pierwszeństwo
mają klawisze kursora, Enter i Escape.

## Gdy coś nie działa

Strona **Start** pokazuje trwałą kartę problemu, dopóki przyczyna nie zniknie —
z akcją naprawy, nie tylko komunikatem:

| Problem | Co robi aplikacja |
| --- | --- |
| Brak FFmpeg | karta z przyciskami **„Pobierz FFmpeg”** (ZIP z GitHub + `Expand-Archive`, ~100 MB, jeden klik), „winget”, „Instrukcja”, „Ukryj”; pobrany plik ląduje w `%LOCALAPPDATA%\medal\tools\ffmpeg`, a ścieżka w `medal.toml`. Klik „Uruchom bufor” bez FFmpeg sam zaczyna pobieranie i po nim startuje. Przy starcie okna aplikacja szuka też `ffmpeg.exe` w WinGet/scoop/choco/`C:\ffmpeg\bin` |
| Silnik padł przy starcie | start jest weryfikowany (PING), a karta pokazuje ostatnie linie `medal-engine.log` |
| Kliknięto „Uruchom bufor” kilka razy | druga próba jest ignorowana, dopóki trwa pierwsza („Startuję…”) |

## Edytor klipu

Strona **Klip** ma pod podglądem oś czasu z dwoma uchwytami:

* przeciągnięcie uchwytu myszą ustawia początek i koniec wycinka
  (zakres widać na żywo w nagłówku karty),
* **Odetnij** zapisuje wycinek bez ponownego kodowania (`-c copy`),
* **GIF** eksportuje wycinek do GIF-a (`palettegen` + `paletteuse`, 15 kl./s,
  480 px) obok oryginału,
* **Okładka** ustawia miniaturę klipu z klatki wskazanej początkiem wycinka.

To samo z wiersza poleceń:

```bash
medal gif 1 --from 12 --to 28 --fps 15 --width 480
medal poster 1 --at 12.4
```

## Pierwsze uruchomienie

Bez `settings.toml` (świeża instalacja) aplikacja pokazuje **kreator w 3 krokach**:

1. **Jak zapisywać klipy** — klawisz (`F8`/`F9`/`F10`/`F12`) i długość bufora
   (30/60/120 s),
2. **Jak dobry ma być obraz** — CQ 18 / 21 / 24 z krótkim opisem,
3. **Gotowe** — „Zapisz i uruchom” (start bufora od razu) albo „Zapisz bez startu”,
   plus „Pomiń” w każdym kroku.

Wybory trafiają do `medal.toml` (hotkey, `buffer_seconds`, `quality`), a flaga
`[ui] onboarded = true` do `settings.toml` — kreator nie wraca. Pliki ustawień
z wcześniejszych wersji są traktowane jako już skonfigurowane.

## Gry i profile

Strona **Gry** pokazuje, czy nazwa klipu bierze się z okna gry, oraz listę
profili z `medal.toml`:

```toml
[profiles]
"cs2.exe"  = "fps=120 quality=18"
"eldenring.exe" = "fps=60 quality=21 codec=hevc"
```

* „Dodaj grę z okna” bierze proces, który ma teraz fokus (uruchom grę, ogniskuj,
  kliknij) i tworzy profil z bieżącymi fps/CQ.
* Przyciski `CQ` i `fps` przy profilu cyklicznie zmieniają wartość
  (CQ 16→18→21→24→28, fps 30→60→120→144), „Usuń” kasuje profil.
* Każda zmiana jest od razu zapisywana w `medal.toml`; silnik stosuje profil
  przy przełączeniu okna na grę (restart pipeline'u na ~1 s).

## Jedna instancja

Przy starcie aplikacja tworzy nazwany mutex
`Local\\medal-desktop-single-instance`. Jeśli mutex już istnieje, druga kopia
odnajduje okno pierwszej instancji (`FindWindowW` po klasie `MedalDesktopWindow`),
przywraca je (`ShowWindow` + `SetForegroundWindow`) i kończy się kodem 0 —
zamiast otwierać duplikat okna i drugi bufor. Krok `jedna instancja` w CI
sprawdza to zachowanie na prawdziwym `.exe`.

## Gdzie leżą dane

Wszystko w katalogu użytkownika, nigdy obok `.exe` ani w folderach chronionych:

| Co | Gdzie |
| --- | --- |
| Ustawienia UI (motyw, okno, tray, aktualizacje, `onboarded`) | `%LOCALAPPDATA%\medal\settings.toml` |
| Konfiguracja silnika (`medal.toml`, profile gier) | `%LOCALAPPDATA%\medal\medal.toml` |
| Logi, klipy, pobrane aktualizacje | `%LOCALAPPDATA%\medal\{logs,clips,updates}` |

Plik ustawień jest zapisywany atomowo (`settings.toml.tmp` → `rename`), a
uszkodzony plik nie blokuje startu — parser zwraca ostrzeżenia i wartości
domyślne. Wersje ≤ 1.6 trzymały konfigurację w `%APPDATA%\medal`; przy
pierwszym starcie 1.7 pliki są kopiowane do nowego katalogu (stare zostają,
nic nie jest nadpisywane).

## Pola tekstowe i szukanie

Pola są jednoliniowe, z kursorem i pełną obsługą klawiatury: `Backspace`,
`Delete`, `←`/`→`, `Home`, `End`, `Enter` (zatwierdza i zapisuje), `Esc`
(anuluje; w szukaniu czyści filtr). Klik poza polem też zatwierdza wartość.
Pola w Ustawieniach: klawisz zapisu (walidowany — musi być znany klawisz),
adres wysyłki, klucz API i bucket. Biblioteka filtruje na żywo po tytule,
nazwie gry i nazwie pliku, a „Wyczyść” przywraca pełną listę.

## Strona produktu

`site/` to statyczna strona (HTML/CSS/JS, bez zależności) publikowana na
GitHub Pages workflow `pages.yml` z gałęzi `main`. Pobieranie instalatora,
numer wersji i rozmiar pliku są uzupełniane z GitHub Releases API, a bez
sieci zostają wartości zapisane w HTML. Podgląd lokalny:

```bash
cd site && python3 -m http.server 8080
```

## Nakładka nad grą (overlay)

Po zapisie klipu (i przy starcie/stopie bufora) nad grą pojawia się karta
z potwierdzeniem — bez alt-tabu, bez zabierania fokusu.

| Cecha | Jak to działa |
|---|---|
| Okno | Warstwowe (`WS_EX_LAYERED`), zawsze na wierzchu, `WS_EX_TOOLWINDOW` (brak na pasku zadań) |
| Fokus | `WS_EX_NOACTIVATE` + `SW_SHOWNOACTIVATE` — gra dalej ma klawiaturę i mysz |
| Kliknięcia | `WS_EX_TRANSPARENT` + `WM_NCHITTEST → -1` — kliknięcia przechodzą do gry |
| Animacja | Wejście ~150 ms, wyjście ~200 ms, 16 ms na klatkę |
| Wygląd | Ciemna karta 376×92 px, pionowy akcent, kolor kropki zależny od zdarzenia, DPI-aware |
| Pozycja | Róg z `[overlay] corner` w `medal.toml`, obszar roboczy monitora gry (bez paska zadań) |
| Kolejka | Do 5 powiadomień, rysowane po kolei (szybkie `F8` nic nie gubi) |

```toml
[overlay]
enabled = true
seconds = 4.0
corner = "bottom-left"   # top-left | top-right | bottom-right
```

Podgląd bez gry (i test w CI, że okno naprawdę powstaje):

```powershell
medal overlay --kind saved --title "Test" --detail "Tak wygląda powiadomienie" --seconds 3
medal overlay --kind error --corner top-right
```

## Udostępnianie klipów (link)

„Link” przy klipie (albo `medal share`) wysyła nagranie do **Supabase Storage**
i wkleja gotowy adres do schowka. Plik leci strumieniem przez WinHTTP
(kawałki 512 KiB), więc 200 MB klip nie zjada pamięci i nie zamraża okna.

```toml
[share]
upload_url = "https://twojprojekt.supabase.co"
upload_key = "eyJ..."          # klucz anon/service_role
upload_bucket = "klipsy"       # bucket publiczny = link działa bez logowania
upload_public = true
```

```powershell
medal share                 # ostatni klip
medal share 2               # drugi z listy `medal clips`
medal share --json          # {"url": ..., "object": ..., "bytes": ...}
```

* Wysyłka: `POST {url}/storage/v1/object/{bucket}/{klipsy/RRRR-MM-DD/…mp4}`,
  nagłówki `Authorization: Bearer <klucz>`, `apikey`, `x-upsert: true`.
* Link: `{url}/storage/v1/object/public/{bucket}/…` (bucket publiczny)
  albo adres API przy `upload_public = false`.
* Adres jest dopisywany do metadanych klipu (`share_url`, `shared_at`),
  więc przetrwa restart aplikacji.
* Błędy są konkretne: brak sieci, zły klucz (401/403), brak bucketa (404),
  za duży plik (413), odrzucony plik (400) — po polsku, z podpowiedzią.

## Pliki i ustawienia

* Ścieżki są liczone od `exe` i katalogu użytkownika, a nie od katalogu
  roboczego, więc skróty i uruchamianie „z losowego miejsca” działają identycznie.
* Klipy leżą w `output_dir` z `medal.toml` (domyślnie katalog danych medal).
* Rozmiar i pozycja okna są zapamiętywane; po zmianie monitora/rozdzielczości
  okno wraca w widoczne miejsce (min. 64 px paska tytułu na ekranie).
* `MEDAL_HOME` nadpisuje katalog bazowy — używają tego testy i CI.

## Logi i diagnostyka

* Każdy wpis: `2026-12-19T12:34:56Z INFO  [ui] komunikat` — czas UTC (ISO 8601),
  poziom, kontekst operacji, treść.
* Rotacja przy 1 MiB: stary plik → `medal-desktop.1.log`; przycisk *Archiwizuj*
  w Dzienniku robi to samo na żądanie.
* Błąd zapisu logu nigdy nie wywala aplikacji — kolejny wpis próbuje ponownie.
* Sekrety nie trafiają do logu: adresy, tokeny i ścieżki użytkownika są
  pokazywane w UI, ale log zawiera tylko kontekst operacji.

## Aktualizacje

Dwa obsługiwane formaty źródła (pole `[updates] source` w `settings.toml`):

1. **GitHub Releases API** (domyślnie)
   `https://api.github.com/repos/rejson59/medal-in-rust/releases/latest` —
   `tag_name`, `body` (changelog), `assets[]` (preferowany
   `*-setup.exe`, potem `*.msi`, na końcu `*.zip`).
2. **Własny manifest JSON**
   ```json
   { "version": "1.9.3",
     "notes": "- szybszy start\n- nowe skróty",
     "download_url": "https://example.com/medal-desktop-setup.exe",
     "size": 5242880,
     "sha256": "<64 znaki szesnastkowe — weryfikowane przed uruchomieniem instalatora>" }
   ```
   albo `{ "releases": [ … ] }` — wybierane jest najnowsze wydanie.

Przebieg: pobranie metadanych → porównanie wersji (`1.5.0 > 1.5.0-beta`,
brakujące części = 0) → komunikat „masz najnowszą wersję” lub changelog →
pobranie instalatora w tle z postępem → uruchomienie instalatora po
potwierdzeniu i zamknięcie aplikacji.

Obsłużone błędy (zrozumiałe komunikaty w UI): brak sieci, limit zapytań GitHub
(403/429), brak wydania (404), inny kod HTTP, zły JSON, brak miejsca na dysku.
Sprawdzanie nigdy nie blokuje okna; automatyczne sprawdzanie raz na dobę.

Weryfikacja bez okna (CI, skrypty):

```powershell
medal-desktop.exe --update-check --report "$env:TEMP\update.txt"
# kod 0 = sprawdzone, 2 = błąd sieci/źródła
```

## Weryfikacja po buildzie

```powershell
medal-desktop.exe --selftest-ui --report "$env:TEMP\ui.txt"
```

`--selftest-ui` rysuje **każdą** stronę do bufora pamięci, sprawdza, że klatka
nie jest pusta, że nawigacja i przyciski paska tytułu istnieją, że ikona
zasobnika została zarejestrowana, a log powstał — i zapisuje raport (kod 3 =
błąd). Job `desktop UI (Windows)` w CI robi dodatkowo:

1. `cargo build --release --bin medal --bin medal-desktop`,
2. sprawdzenie zasobów `.exe` (ikona, `FileVersion`, `OriginalFilename`),
3. `--selftest-ui` + walidacja raportu (wszystkie 5 stron),
4. brak wpisów `ERROR` w logu,
5. start okna (`--start-hidden`), 4 s życia, brak crasha, zamknięcie,
6. `medal overlay --seconds 1` — warstwowe okno nakładki powstaje i znika,
7. `--update-check` z raportem (prawdziwe API GitHuba),
8. zbudowanie instalatora NSIS (`NSIS` doinstalowywany przez chocolatey),
9. artefakt `medal-windows-desktop.zip` + `medal-desktop-setup.exe`.

## Budowanie ze źródeł

```powershell
cargo build --release            # medal.exe + medal-desktop.exe
makensis /DAPP_VERSION=1.5.0 installer\medal.nsi   # dist\medal-desktop-setup.exe
```

`build.rs` sam składa plik `.res` (ikona, wersja, manifest DPI/long paths)
i podaje go linkerowi — `rc.exe` nie jest potrzebny.

## Ograniczenia (uczciwie)

* Interfejs jest tylko dla Windows; Linux/macOS mają CLI i TUI
  (`medal browse`). `medal-desktop` na tych platformach wypisuje komunikat.
* Okno pokazuje stan bufora z demona `medal run` (IPC na `127.0.0.1`).
  Jeśli `medal.exe` nie leży obok aplikacji, przycisk „Uruchom bufor” powie
  o tym wprost — zapis klipu bez działającego bufora nie jest możliwy.
* Instalator jest per-użytkownik (bez UAC); instalacja „dla wszystkich” to
  świadomie nieobsługiwany wariant.
* Podpisywanie kodu (Authenticode) nie jest częścią repozytorium — SmartScreen
  może ostrzec przy pierwszym uruchomieniu niepodpisanej binarki.
