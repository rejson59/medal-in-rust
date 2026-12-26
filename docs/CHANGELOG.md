# Zmiany

Wersjonowanie: `MAJOR.MINOR.PATCH` — od v1.9.3 wydania publikują instalator
Windows i paczkę z plikami `.sha256` w
[Releases](https://github.com/rejson59/medal-in-rust/releases).

## [Niepublikowane]

- **Własna nazwa: Kliper** — limonkowy motyw domyślny (niezależny od systemu),
  własny tytuł okna, zasoby `.exe`, skróty i strona. Pliki i polecenia
  (`medal.toml`, `medal.exe`) zostają bez zmian, więc klipy i ustawienia są
  bezpieczne.
- **Zwykła minimalizacja i pełny ekran z paskiem zadań** — „Minimalizuj”
  zostawia przycisk na pasku zadań, a maksymalizacja nie zasłania paska.
- **Naprawiony scroll** w bibliotece i dzienniku (ograniczony zakres, krok
  dopasowany do DPI).
- **Ciche samoakutualizowanie z `main`**: `update.json` wskazuje przenośne
  `medal-desktop.exe` i `medal.exe` w `updates/` na głównej gałęzi repo;
  aplikacja sama pobiera pliki, weryfikuje SHA-256 i podmienia je bez
  instalatora i bez pytań.
- **Odtwarzanie klipu w oknie** (`Odtwórz / Pauza`, pasek postępu, `Zapętl`,
  `Spacja`) oraz **szybkie „Zapisz 15 / 30 / 60 s”** na ekranie Start.

- **Naprawa kompilacji i testów** po wprowadzeniu żywego overlayu stanów bufora.
- **Weryfikacja SHA-256 aktualizacji** przed uruchomieniem instalatora oraz blokada
  przekierowań HTTPS → HTTP; bezpieczniejsza podmiana pobieranego FFmpeg.
- **Ciągłość bufora przy zmianie profilu gry i restarcie** — stary bufor zostaje
  dostępny do chwili nadejścia nowego nagłówka `moov` (atomowa podmiana).
- **Automatyczne odciążanie enkodera** przy zapasie poniżej 1.15x przez 5 s
  (max. 3 kroki: niższy FPS i wyższy CQ/CRF).
- **CI bez zaśmiecania issue #1** — podsumowanie kroku i artefakt z logiem.
- **Automatyczne klipy z logów gier** (`[auto_clip]`, domyślnie wyłączone) —
  własne reguły typu `Zabicie=killed`, bez wtyczek i bez wysyłania online.
- **Złoty środek dla jakości**: automatyczne obniżenie przy przeciążeniu
  i przywrócenie po 20 s zapasu (histereza 1.15x / 1.6x).
- **Dokładne cięcie i dźwięk w oknie (Windows)**: przełącznik „Dokładne cięcie”
  (co do klatki, GPU przed CPU) oraz „Bez dźwięku” / „Bez mikrofonu” przy
  eksporcie wycinka.
- **Poprawa wyglądu w stronę Medala**: plakietki stanu na pasku tytułu oraz
  aktywna ikona w limonkowej ramce zamiast pełnego wypełnienia.
- **Auto-klip z okna**: włącznik „Auto-klip ON/OFF” na pasku tytułu i na stronie
  „Gry” oraz wybór długości klipu (15/30/60 s); ustawienia zapisują się do
  `medal.toml`, obserwowanie logu startuje z buforem.
- **Gotowe ustawienia auto-klipu dla gier** (CS2/CS:GO, Dota 2, inne gry z
  angielskim logiem) — bez ręcznego wpisywania reguł, z polem na ścieżkę logu
  i sprawdzeniem, czy program plik widzi.
- **Pasek klatek podglądu przy przycinaniu**: 8 zdjęć z klipu na osi czasu,
  więc łatwiej złapać dokładny moment (generowane w tle i cache'owane).
- **Więcej w edytorze**: „Usuń zaznaczone” (wytnij środek i złącz części),
  prędkość zapisu wycinka 0,5× / 1× / 2× oraz wybór dźwięku (*Wszystko /
  Tylko gra / Tylko mikrofon / Bez dźwięku*) i głośności (50 / 100 / 150 %).
- **Podpis na klipie** (np. „ACE 1v5”) u góry lub u dołu oraz **przyciski
  „Otwórz / Przytnij”** na pasku po zapisaniu klipu i skróty klawiszowe
  (`Ctrl+F`, strzałki, `Delete`, `Backspace`, `Enter`, `Esc`).
- **Szybkie „Zapisz 15 / 30 / 60 s”** na ekranie Start i naprawa przeciągania
  uchwytów wycinka myszą (zamiast tylko klikania).
- **Odtwarzanie klipu w oknie**: podgląd z klatkami FFmpeg, przyciskiem
  *Odtwórz / Pauza*, klikalnym paskiem postępu, zapętleniem i skrótem `Spacja`.

## [1.9.3] — 2026-12-19

**Szybszy system aktualizacji — sprawdzanie plików z repo**

- **Aktualizacje sprawdzane bezpośrednio z repo** — domyślne źródło zmienione
  z endpointu `releases/latest` na plik `update.json` na głównej gałąży repo
  (`raw.githubusercontent.com`). Aplikacja odbiera manifest z repo zamiast
  czekając na publikację release'a — nowa wersja jest widoczna za moment.
- **Manifest `update.json` w repo** — plik z wersją, adresem pobierania,
  rozmiarem i notatkami. Workflow CI (`update-manifest.yml`) automatycznie
  buduje instalator i odświeża manifest przy zmianie wersji.
- **Workflow release uproszczony do Windows** — publikacja nie blokuje się na
  kolejkę macOS; binarka Windows (instalator NSIS + zip) opublikowana
  bezpośrednio przy tagu `v*`.

## [1.9.2] — 2026-12-19

**Wygląd zgodny z oryginalnym klientem Medal**

- **Akcent limonkowy `#b8e63c`** — prawdziwy akcent klienta Medal (zamiast
  fioletu). Tego samego koloru używa logo i ikony oryginału.
- **Ikony w zaokrąglonych kafelkach** — ikony nawigacji bocznej teraz
  renderowane są wewnątrz zaokrąglonych kafelków (tło + ramka + ikona w
  akcencie), dokładnie jak w oryginalnym kliencie Medal. Aktywny wybór
  ma kafelek wypełniony akcentem z ciemną ikoną.
- **Spójna akcent limonkowy na całym UI** (przyciski, aktywne stany) i na
  stronie promocyjnej.

## [1.9.1] — 2026-12-19

**Naprawa krytyczna: FFmpeg nie uruchamiający się na Windows**

- **`-thread_queue_size` przeniesiono z opcji wejścia na opcję wyjścia.**
  Opcja ta dotyczy **muxera**, ale była wstawiana przed `-i <wejście>` w
  `add_video_input`/`add_audio_input`. FFmpeg odrzucał ją z błędem
  `Option thread_queue_size ... cannot be applied to input url
  ddagrab/desktop ... Move this option before the file it belongs to`,
  co powodowało kaskad restartów i ostateczny brak działającego
  pipeline'u (DXGI Desktop Duplication oraz GDI fallback) — bufor nie
  startował na Windows. Opcja została przeniesiona do sekcji wyjścia
  (przed `pipe:1`), raz dla całego procesu.
- Dodano test jednostkowy weryfikujący, że `-thread_queue_size` trafia
  do sekcji wyjściowej (po `-i`), a nie przed wejście.

## [1.9.0] — 2026-12-19

**Interfejs zgodny z oryginalnym klientem Medal**

Aplikacja nie jest już „własnym dashboardem” — powłoka, nazwy i przepływ pracy
odpowiadają klientowi Medal na Windows:

- **Pasek boczny**: `Start`, `Biblioteka`, `Albumy`, `Gry` (`Ctrl+1`..`Ctrl+4`),
  a na dole — zajętość dysku przez klipy, **zębatka otwierająca Ustawienia**
  i numer wersji (tak jak w oryginale).
- **Start**: pasek nagrywania z nazwą gry z okna w fokusie albo napisem
  **„Czekam na grę”**, plus przycisk zapisu klipu z aktualnym klawiszem.
- **Albumy**: sześć kolekcji liczonych z metadanych — *Ostatnie 7 dni*,
  *Ulubione* (gwiazdka na karcie klipu), *Udostępnione* (mają link),
  *Duże klipy* (ponad 100 MB), *Długie klipy* (ponad minuta) oraz
  *Ostatnio usunięte* z przywracaniem. Kliknięcie albumu zawęża bibliotekę,
  aktywny album widać jako chip „Album: …”. Pliki nie są kopiowane.
- **Pasek biblioteki jak w Medal**: szukanie po lewej, a po prawej trzy
  rozwijane filtry — **Gra** (lista gier z biblioteki), **Widoczność**
  (*Wszystkie / Na urządzeniu / Udostępnione*) i **Sortuj**
  (*Najnowsze / Najstarsze / Największe / Najdłuższe / Nazwa A–Z*).
  Aktywne filtry widać jako chipy, jest też „Wyczyść filtry”.
- **Ustawienia** mają sekcje jak w Medal: **Nagrywanie**, **Aplikacja**,
  **Aktualizacje**, **Dziennik** — zamiast trzech osobnych stron w pasku.
- Biblioteka pokazuje „x z y klipów” i dalej filtruje na żywo po tytule, grze
  i nazwie pliku.
- **Podgląd klipu**: strzałki ‹ › przechodzą do poprzedniego/następnego klipu,
  przycisk **Ulubione** dodaje gwiazdkę, a **Usuń** przenosi klip do
  *Ostatnio usunięte* (z możliwością przywrócenia), zamiast kasować na stałe.
- **Dzieje publikacji**: każde wysłanie klip do chmury zapisywane jest w
  `%LOCALAPPDATA%\medal\shares.json` (link, rozmiar, godzina). Na karcie
  klipu poniżej metadanych widać ostatnie publikacje; **Kopiuj** wkłada link
  do schowka, a **Wycofaj** zwraca klip do grupy *Na urządzeniu*.
- **Auto start/stop**: profil gry może zawierać `auto=true` — bufor zaczyna
  nagrywać sam, gdy gra się uruchomi, i `auto_stop=true` — zatrzymuje się
  sam, gdy gra się wyłączy, a następnie czekaje na kolejną z `auto=true`.
- **Jakość obrazu jak w Medal**: presety jakości (karty w Ustawienia →
  Nagrywanie) — `Medal` (stały bitrate, zalecany), `Medium`, `High`,
  `Very High`, `Ultra` (stała jakość). Dotyczy to kontroli strumienia
  wykorzystywanego przez encoder (CBR dla presetu Medal, CQ dla pozostałych).
- **Tryb klatek**: `Zmienna (VFR)` (domyślnie, jak Medal) albo `Stała (CFR)`.
- **Zakres kolorów**: `Ograniczony` (domyślny) albo `Pelny`.
- **Kodek audio**: `Opus` (domyślny, jak Medal) albo `AAC`.
- **Tytuły śladów audio**: ślady są opisane tytułami `All Audio`,
  `All PC Audio` i `Mic` — tak jak w oryginale, editor potrafi je odczytać.
- **Brzeg bufora zgodny z oryginałem**: bufor nie może być krótszy niż 30 s
  (limit dolny Medal), maksymalnie 600 s.

## [1.8.2] — 2026-12-19

**Naprawy: FFmpeg instaluje się sam, jednym kliknięciem**

- **„Pobierz FFmpeg”** na karcie problemu: aplikacja pobiera ZIP z FFmpeg
  (GitHub Releases, build BtbN x86-64 GPL) przez WinHTTP, rozpakowuje go
  wbudowanym w Windows PowerShell (`Expand-Archive`) do
  `%LOCALAPPDATA%\medal\tools\ffmpeg`, zapisuje `ffmpeg_path` w `medal.toml`
  i **od razu uruchamia bufor**. Zero `winget`, zero instalatorów.
- Kliknięcie **„Uruchom bufor”** bez FFmpeg nie kończy się już komunikatem —
  aplikacja sama pobiera FFmpeg (z postępem na karcie), a potem startuje.
- **WinHTTP idzie za przekierowaniami** (`WINHTTP_OPTION_REDIRECT_POLICY`):
  GitHub przekierowuje pliki wydań na CDN, co wcześniej mogło kończyć się
  błędem pobrania (dotyczy też aktualizacji aplikacji).
- `medal ffmpeg` — pokazuje, gdzie jest FFmpeg, a gdy go nie ma: adres ZIP-a
  do pobrania. Przydatne w zgłoszeniach.
- Test jednostkowy sprawdza wybór właściwego pliku ZIP (win64, GPL, nie
  `shared`, nie ARM64).

## [1.8.1] — 2026-12-19

**Naprawy: „nie chce się uruchomić” i brak informacji**

- **Brak FFmpeg to najczęstsza przyczyna martwego bufora** — aplikacja sprawdza
  środowisko już przy starcie okna i pokazuje na stronie Start **trwałą kartę
  problemu** (zamiast znikającego tosta) z przyciskami:
  **„Zainstaluj FFmpeg”** (winget, jeden klik), **„Instrukcja”**
  (ffmpeg.org) i **„Ukryj”**.
- **Samonaprawa ścieżki**: jeśli `ffmpeg.exe` leży w typowym miejscu
  (`WinGet`, `scoop`, `choco`, `C:\ffmpeg\bin`, `Program Files`), aplikacja
  sama zapisuje `ffmpeg_path` w `medal.toml` i loguje to jako „wykryto FFmpeg”.
- **Koniec z wieloma buforami**: „Uruchom bufor” ma blokadę na czas startu
  (przycisk pokazuje „Startuję…”), więc szybkie klikanie nie tworzy już
  czterech procesów `medal run` naraz.
- Zamiast uruchamiać proces, który padnie w pierwszej sekundzie, start jest
  **weryfikowany przez FFmpeg + PING**; nieudany start daje trwały komunikat
  z powodem z końca `medal-engine.log`.
- Progi „wolnej klatki” w logu podniesiony do 32 ms — pierwsza klatka po
  starcie (fonty, GDI+) nie zaśmieca już logu.
- **O żywotności bufora decyduje `PING`, nie statystyki**: błąd parsowania
  `STATUSJSON` pokazywał „Bufor nie działa” mimo działającego procesu
  (i zachęcał do kolejnych startów). Teraz to tylko brak statystyk, a stan
  „działa” jest prawdziwy.

## [1.8.0] — 2026-12-19

**Nowe**

- **Edytor klipu z osią czasu**: pod podglądem jest timeline z dwoma uchwytami
  (`od` i `do`), które przeciąga się myszą — zakres pokazuje się na żywo
  w nagłówku karty (`12,4 s – 27,9 s · 15,5 s`). Obok szybkie zakresy
  5/15/30 s / „Całość”.
- **Eksport GIF** (`medal gif`, przycisk **GIF**): wycinek trafia do GIF-a
  przez `palettegen` + `paletteuse` z ditheringiem (256 kolorów, 15 kl./s,
  480 px — powyżej tego plik rośnie bez widocznej poprawy). Wynik ląduje
  obok klipu jako `…_gif-OD-DO.gif`.
- **Klatka okładki** (`medal poster`, przycisk **Okładka**): z miejsca
  wskazanego uchwytem powstaje nowy `plik.jpg` (960 px, jakość 3), więc
  biblioteka od razu pokazuje inną miniaturę.
- `medal gif [klip|latest] --from --to --fps --width`,
  `medal poster [klip|latest] --at`; kroki weryfikacyjne w CI sprawdzają,
  że GIF ma realne klatki (> 2 kB), a okładka istnieje.

**Poprawki**

- Karta edytora ma 124 px i osobny rząd akcji — uchwyty nie kolidują
  z przyciskami szybkich zakresów przy węższym oknie.

## [1.7.2] — 2026-12-19

**Nowe**

- **Ostrzeżenie o enkoderze programowym**: gdy bufor koduje na CPU
  (`libx264`, `libx265`, `libsvtav1`…), na stronie Start pojawia się
  jednoznaczna informacja z podpowiedzią `medal setup`, a w logu zapis
  `engine: enkoder programowy … obciąża CPU`. To najczęstsza przyczyna
  „cały komputer laguje”, gdy bufor pracuje w tle.

## [1.7.1] — 2026-12-19

**Poprawki wydajności (lagi interfejsu)**

- **Miniatury w rozmiarze karty**: dekodowanie JPEG od razu tworzy bitmapę
  512×288 z kadrem „cover”. Wcześniej każda klatka skalowała pełnowymiarowy
  zrzut (1920×1080) filtrem HALFTONE — dziesiątki milisekund na kartę.
  Teraz rysowanie miniatury to jeden `BitBlt` z małego obrazu.
- **Podwójne buforowanie**: cała klatka powstaje w bitmapie w pamięci i idzie
  na ekran jednym `BitBlt`. Koniec migotania i widocznego „przerysowywania”
  okna; bufor jest odtwarzany po zmianie rozmiaru i DPI, zwalniany przy wyjściu.
- **Mniej klatek na sekundę bez powodu**: wygaszanie podświetleń kończy się
  przy różnicy 0,02 (było 0,001) i ma ograniczony krok, więc animacja nie
  trzyma timera 60 Hz dłużej, niż trzeba.
- **Biblioteka** kopiuje listę klipów raz na klatkę (było dwa razy).

**Diagnostyka**

- Pomiar czasu klatki i licznik wolnych klatek (> 24 ms) oraz częstości
  rysowania (> 40 kl./s) — wpisy w logu najwyżej raz na 5 s, a na stronie
  Dziennik wskaźnik „klatka X ms · wolnych klatek: N”.
- **Start bufora jest weryfikowany**: przez ~4 s aplikacja sprawdza `PING`,
  a gdy silnik nie wstanie, pokazuje powód z końca `medal-engine.log`
  (np. brak FFmpeg, zajęty enkoder, zły `medal.toml`) zamiast milczącego
  „Bufor zatrzymany”.
- Przycisk **„Log silnika”** na Start i w Dzienniku otwiera `medal-engine.log`.
- `medal run` kończy się od razu, gdy bufor już odpowiada na porcie kontrolnym
  (`--force` wymusza drugi). Wcześniej dwa bufory mogły kodować równolegle —
  to realnie obciążało cały komputer i psuło stan w interfejsie.

## [1.7.0] — 2026-12-19

**Nowe**

- **Kreator pierwszego uruchomienia**: 3 kroki (klawisz zapisu, długość bufora,
  jakość CQ) zapisujące `medal.toml`, z opcją „Zapisz i uruchom” albo „Pomiń”
  w każdym kroku. Stare pliki ustawień traktujemy jako skonfigurowane
  (`[ui] onboarded`), więc kreator nie wraca po aktualizacji.
- **Strona „Gry”**: przełącznik nazwy klipu z okna gry (`[share] game_detect`),
  lista profili per gra (`[profiles]`, dopasowanie po nazwie procesu) z edycją
  CQ i fps w miejscu, dodawanie gry, która ma fokus („Dodaj grę z okna”) oraz
  usuwanie profili. Każda zmiana od razu ląduje w `medal.toml` i jest
  podświetlona w pasku stanu.
- **Pola tekstowe w interfejsie**: jednoliniowa edycja z kursorem (`WM_CHAR`,
  Backspace/Delete, strzałki, Home/End), Enter zatwierdza, Escape anuluje,
  klik poza polem zapisuje. Obsłużone: szukanie w bibliotece, klawisz zapisu,
  adres wysyłki, klucz API i bucket.
- **Szukanie i filtr biblioteki**: filtrowanie na żywo po tytule, nazwie gry
  i nazwie pliku, przycisk „Wyczyść” oraz osobny stan „Nic nie znaleziono”
  (inny niż pusta biblioteka).
- **Blokada wielu instancji**: nazwany mutex `Local\medal-desktop-single-instance`;
  ponowne uruchomienie przywraca okno pierwszej instancji (także zwinięte)
  zamiast otwierać duplikat.
- **Konfiguracja w `%LOCALAPPDATA%\medal`**: ustawienia i `medal.toml` leżą teraz
  obok logów i klipów. Przy pierwszym starcie pliki z `%APPDATA%\medal`
  (wersje ≤ 1.6) są kopiowane, bez nadpisywania i bez usuwania starych.
- **Strona produktu na GitHub Pages**: `site/` (statyczny HTML/CSS/JS, bez
  zależności) plus workflow `pages.yml` publikujący ją z `main`; pobieranie
  instalatora, wersja i rozmiar z GitHub Releases API, sekcja zmian i instrukcja
  instalacji.
- **Skróty**: `Ctrl+1…6` wybiera sześć stron nawigacji (doszedł „Gry”).

**Poprawki**

- Kreator i pola tekstowe nie kolidują z klawiaturą gry ani ze skrótami —
  edycja pola przechwytuje klawisze tylko wtedy, gdy pole jest aktywne.

## [1.6.0] — 2026-12-19

**Nowe**

- **Interfejs w stylu klienta medal**: fioletowy akcent (`#7C5CFF`) na głębokiej
  grafitowej bazie, **biblioteka jako siatka kart z miniaturami 16:9**
  (nazwa gry na miniaturze, czas trwania w rogu, tytuł i data pod spodem)
  oraz **karta klipu**: duży podgląd, metadane i akcje (Udostępnij, Otwórz,
  Folder, Usuń z potwierdzeniem, przycinanie 5/15/30 s / całość).
  Miniatury JPEG dekoduje GDI+ (`gdiplus.dll`) z cache po czasie modyfikacji.
- **Nakładka nad grą (overlay)**: po zapisie klipu i przy starcie/stopie bufora
  nad grą pojawia się karta potwierdzenia. Osobny wątek, okno warstwowe
  (`WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`),
  więc gra nie traci fokusu, a kliknięcia przechodzą na wierzch. Animacja
  wejścia/wyjścia 16 ms/klatkę, kolejka 5 powiadomień, pozycja i czas
  w `[overlay]` (`enabled`, `seconds`, `corner`). Podgląd: `medal overlay`.
- **Udostępnianie klipów linkiem**: przycisk „Link” przy klipie (i `medal share`)
  wysyła nagranie do **Supabase Storage** strumieniem przez WinHTTP (512 KiB
  na kawałek — bez ładowania całego pliku do pamięci), kopiuje publiczny adres
  do schowka i dopisuje go do metadanych klipu (`share_url`, `shared_at`).
  Konfiguracja w `[share]`: `upload_url`, `upload_key`, `upload_bucket`,
  `upload_public`. Błędy po polsku z podpowiedzią (401/403/404/413, brak sieci).
- `medal overlay` — pokazuje powiadomienie nakładki bez gry (test ręczny i krok
  weryfikacyjny w CI), `medal share [klip|latest] [--json]`.
- `medal.toml`: sekcje `[overlay]` i pola `share.upload_*`; `config.example.toml`
  opisuje je po polsku.

**Poprawki**

- Zapis klipu pokazuje teraz wynik od razu na ekranie (sukces i błąd),
  zamiast tylko w logu.
- `medal desktop` uruchamia okno z katalogu `exe` (nie z CWD).

## [1.5.0] — 2026-12-19

**Nowe**

- **`medal-desktop` — natywna aplikacja okienkowa (Windows)**: własny pasek tytułu
  (przeciąganie, dwuklik, Aero Snap, przyciski min/max/zamknij), sidebar z ikonami
  i pięć stron: Start (stan bufora, kafelki, szybkie akcje), Klipy (lista, otwieranie,
  folder), Ustawienia, Aktualizacje, Dziennik. Bez zależności: Win32 + GDI.
- **Motyw**: systemowy (podąża za Windows bez restartu), ciemny i jasny; ciemna ramka
  DWM ustawiana przed pierwszym pokazaniem okna — brak białego błysku, brak animacji
  przy „Wyłącz efekty animacji”. Spokojna paleta, jeden wyciszony akcent, siatka 4 px.
- **Zasobnik**: ikona 16/32/48/256 z tego samego `.ico`, menu z akcjami (otwórz,
  zapisz klip, start/stop bufora, ustawienia, aktualizacje, zakończ), konfigurowalne
  „minimalizuj do zasobnika” i „zamykaj do zasobnika”, cichy start `--start-hidden`.
- **Ustawienia i stan okna** w `%APPDATA%\medal\settings.toml` (zapis atomowy);
  okno po zmianie monitora/rozdzielczości wraca w widoczne miejsce.
- **Aktualizacje**: GitHub Releases API albo własny manifest JSON; porównanie wersji,
  changelog, pobieranie instalatora w tle z postępem (WinHTTP), instalacja po
  potwierdzeniu; czytelne błędy (brak sieci, limit GitHub, 404, zły JSON).
- **Log do pliku** (`%LOCALAPPDATA%\medal\logs\medal-desktop.log`) z rotacją 1 MiB,
  ISO 8601, kontekstem operacji i odpornością na błąd zapisu; podgląd w Dzienniku.
- **Instalator NSIS** (`installer/medal.nsi`): menu Start (ikona/nazwa z `.exe`),
  opcjonalny skrót na pulpicie, deinstalator z pytaniem o dane użytkownika.
- **Zasoby `.exe` bez `rc.exe`**: `build.rs` pisze własny plik `.res` — wielorozmiarowa
  ikona, `RT_VERSION` (nazwa, wersja, licencja) i manifest (PerMonitorV2, long paths,
  asInvoker, Common-Controls 6).
- **Weryfikacja po buildzie**: `medal-desktop --selftest-ui` rysuje wszystkie strony
  do pamięci i sprawdza elementy; nowy job CI (Windows) weryfikuje zasoby `.exe`,
  ikonę, brak wpisów `ERROR` w logu, start okna bez crasha, `--update-check`
  i buduje instalator.
- `medal-desktop --update-check --report plik` — sprawdzanie aktualizacji bez okna
  (kod 0 = sprawdzone, 2 = błąd sieci).

**Poprawki**

- `medal status --json` jest teraz źródłem stanu także dla GUI (jedno IPC, zero
  uruchamiania procesów przy każdym odświeżeniu),
- logowanie CLI i GUI korzysta z jednego modułu `logging` (rotacja, ISO 8601),
- ścieżki aplikacji liczone od katalogu `exe` (skróty i instalator nie zależą od CWD).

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
