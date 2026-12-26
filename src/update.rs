//! Silnik aplikacji okienkowej: aktualizacje, JSON, WinHTTP.
//!
//! Wszystko bez zależności: własny parser JSON, własne porównywanie wersji i
//! bezpośrednie wywołania WinHTTP. Aktualizacje rozumieją dwa formaty źródła:
//!
//! * GitHub Releases API (`.../releases/latest`): `tag_name`, `body`, `html_url`,
//!   `assets[].browser_download_url`,
//! * własny manifest JSON: `{"version": "...", "notes": "...", "download_url": "...",
//!   "size": 123, "sha256": "..."}`, albo tablica `{"releases": [...]}`.
//!
//! Błędy są rozróżnione (brak sieci, limit GitHub, brak wydania, zły JSON), żeby
//! interfejs mógł powiedzieć wprost, co się stało.

#![allow(dead_code)]

use std::cmp::Ordering;
use std::path::Path;

use self::json::Json;

/// Wersja tej kompilacji (z `Cargo.toml`, wstawiona przez `build.rs`).
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Domyślne źródło aktualizacji: manifest `update.json` na głównej gałąży repo.
/// Sprawdzamy plik bezpośrednio z repo — bez czekania na ręcznie tworzone
/// wydanie (release). Manifest aktualizowany jest przez CI przy każdym push
/// na `main`, więc nowa wersja jest dostępna za moment, bez konieczności
/// wydawania tagu/release.
pub const DEFAULT_SOURCE: &str =
    "https://raw.githubusercontent.com/rejson59/medal-in-rust/main/update.json";

// --------------------------------------------------------------------- JSON

pub mod json {
    //! Minimalny parser JSON (RFC 8259), wystarczający dla GitHub API.

    #[derive(Clone, Debug, PartialEq)]
    pub enum Json {
        Null,
        Bool(bool),
        Number(f64),
        String(String),
        Array(Vec<Json>),
        Object(Vec<(String, Json)>),
    }

    impl Json {
        pub fn get(&self, key: &str) -> Option<&Json> {
            match self {
                Json::Object(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
                _ => None,
            }
        }

        pub fn at(&self, index: usize) -> Option<&Json> {
            match self {
                Json::Array(items) => items.get(index),
                _ => None,
            }
        }

        pub fn as_str(&self) -> Option<&str> {
            match self {
                Json::String(text) => Some(text),
                _ => None,
            }
        }

        pub fn as_string(&self) -> Option<String> {
            self.as_str().map(|text| text.to_string())
        }

        pub fn as_f64(&self) -> Option<f64> {
            match self {
                Json::Number(value) => Some(*value),
                _ => None,
            }
        }

        pub fn as_u64(&self) -> Option<u64> {
            self.as_f64().filter(|value| *value >= 0.0).map(|v| v as u64)
        }

        pub fn as_bool(&self) -> Option<bool> {
            match self {
                Json::Bool(value) => Some(*value),
                _ => None,
            }
        }

        pub fn as_array(&self) -> Option<&[Json]> {
            match self {
                Json::Array(items) => Some(items),
                _ => None,
            }
        }
    }

    pub fn parse(text: &str) -> Result<Json, String> {
        let bytes: Vec<char> = text.chars().collect();
        let mut cursor = Cursor { chars: &bytes, at: 0 };
        cursor.skip_ws();
        let value = cursor.value()?;
        cursor.skip_ws();
        if cursor.at != cursor.chars.len() {
            return Err(format!("nieoczekiwany znak na pozycji {}", cursor.at));
        }
        Ok(value)
    }

    struct Cursor<'a> {
        chars: &'a [char],
        at: usize,
    }

    impl<'a> Cursor<'a> {
        fn peek(&self) -> Option<char> {
            self.chars.get(self.at).copied()
        }

        fn bump(&mut self) -> Option<char> {
            let ch = self.peek();
            if ch.is_some() {
                self.at += 1;
            }
            ch
        }

        fn skip_ws(&mut self) {
            while let Some(ch) = self.peek() {
                if ch.is_whitespace() {
                    self.at += 1;
                } else {
                    break;
                }
            }
        }

        fn expect(&mut self, ch: char) -> Result<(), String> {
            if self.peek() == Some(ch) {
                self.at += 1;
                Ok(())
            } else {
                Err(format!(
                    "oczekiwano {ch:?} na pozycji {}, jest {:?}",
                    self.at,
                    self.peek()
                ))
            }
        }

        fn value(&mut self) -> Result<Json, String> {
            match self.peek() {
                Some('{') => self.object(),
                Some('[') => self.array(),
                Some('"') => self.string().map(Json::String),
                Some('t') => self.literal("true", Json::Bool(true)),
                Some('f') => self.literal("false", Json::Bool(false)),
                Some('n') => self.literal("null", Json::Null),
                Some(ch) if ch == '-' || ch.is_ascii_digit() => self.number(),
                other => Err(format!("nieoczekiwany token {other:?} na pozycji {}", self.at)),
            }
        }

        fn literal(&mut self, word: &str, value: Json) -> Result<Json, String> {
            for expected in word.chars() {
                if self.bump() != Some(expected) {
                    return Err(format!("oczekiwano literału {word}"));
                }
            }
            Ok(value)
        }

        fn object(&mut self) -> Result<Json, String> {
            self.expect('{')?;
            let mut fields = Vec::new();
            self.skip_ws();
            if self.peek() == Some('}') {
                self.at += 1;
                return Ok(Json::Object(fields));
            }
            loop {
                self.skip_ws();
                let key = self.string()?;
                self.skip_ws();
                self.expect(':')?;
                self.skip_ws();
                let value = self.value()?;
                fields.push((key, value));
                self.skip_ws();
                match self.bump() {
                    Some(',') => continue,
                    Some('}') => return Ok(Json::Object(fields)),
                    other => return Err(format!("zły obiekt JSON, znak {other:?}")),
                }
            }
        }

        fn array(&mut self) -> Result<Json, String> {
            self.expect('[')?;
            let mut items = Vec::new();
            self.skip_ws();
            if self.peek() == Some(']') {
                self.at += 1;
                return Ok(Json::Array(items));
            }
            loop {
                self.skip_ws();
                items.push(self.value()?);
                self.skip_ws();
                match self.bump() {
                    Some(',') => continue,
                    Some(']') => return Ok(Json::Array(items)),
                    other => return Err(format!("zła tablica JSON, znak {other:?}")),
                }
            }
        }

        fn string(&mut self) -> Result<String, String> {
            self.expect('"')?;
            let mut out = String::new();
            loop {
                let ch = self
                    .bump()
                    .ok_or_else(|| "niezakończony napis JSON".to_string())?;
                match ch {
                    '"' => return Ok(out),
                    '\\' => {
                        let escaped = self
                            .bump()
                            .ok_or_else(|| "niezakończona sekwencja ucieczki".to_string())?;
                        match escaped {
                            '"' => out.push('"'),
                            '\\' => out.push('\\'),
                            '/' => out.push('/'),
                            'b' => out.push('\u{8}'),
                            'f' => out.push('\u{c}'),
                            'n' => out.push('\n'),
                            'r' => out.push('\r'),
                            't' => out.push('\t'),
                            'u' => {
                                let mut code = 0u32;
                                for _ in 0..4 {
                                    let digit = self
                                        .bump()
                                        .and_then(|c| c.to_digit(16))
                                        .ok_or_else(|| "zły kod \\u".to_string())?;
                                    code = code * 16 + digit;
                                }
                                // Pary surogatów: scal w jeden znak, resztę zostaw.
                                if (0xD800..0xDC00).contains(&code) {
                                    let saved = self.at;
                                    if self.peek() == Some('\\') {
                                        self.at += 1;
                                        if self.peek() == Some('u') {
                                            self.at += 1;
                                            let mut low = 0u32;
                                            let mut ok = true;
                                            for _ in 0..4 {
                                                match self.bump().and_then(|c| c.to_digit(16)) {
                                                    Some(digit) => low = low * 16 + digit,
                                                    None => {
                                                        ok = false;
                                                        break;
                                                    }
                                                }
                                            }
                                            if ok && (0xDC00..0xE000).contains(&low) {
                                                let combined =
                                                    0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                                                if let Some(chr) = char::from_u32(combined) {
                                                    out.push(chr);
                                                    continue;
                                                }
                                            }
                                        }
                                        self.at = saved;
                                    }
                                    out.push('\u{FFFD}');
                                } else if let Some(chr) = char::from_u32(code) {
                                    out.push(chr);
                                } else {
                                    out.push('\u{FFFD}');
                                }
                            }
                            other => return Err(format!("zła ucieczka JSON: \\{other}")),
                        }
                    }
                    control if (control as u32) < 0x20 => {
                        return Err(format!("surowy znak kontrolny w napisie: {control:?}"));
                    }
                    other => out.push(other),
                }
            }
        }

        fn number(&mut self) -> Result<Json, String> {
            let start = self.at;
            if self.peek() == Some('-') {
                self.at += 1;
            }
            while let Some(ch) = self.peek() {
                if ch.is_ascii_digit() || ch == '.' || ch == 'e' || ch == 'E' || ch == '+' || ch == '-'
                {
                    self.at += 1;
                } else {
                    break;
                }
            }
            let text: String = self.chars[start..self.at].iter().collect();
            text.parse::<f64>()
                .map(Json::Number)
                .map_err(|_| format!("zła liczba JSON: {text:?}"))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parses_github_shape() {
            let text = r#"{
                "tag_name": "v1.5.0",
                "body": "\\n## Co nowego\n- szybciej",
                "html_url": "https://github.com/rejson59/medal-in-rust/releases/tag/v1.5.0",
                "prerelease": false,
                "assets": [{"name": "medal-desktop-setup.exe", "size": 12, "browser_download_url": "https://x/y.exe"}]
            }"#;
            let value = parse(text).expect("json");
            assert_eq!(value.get("tag_name").and_then(|v| v.as_str()), Some("v1.5.0"));
            let asset = value
                .get("assets")
                .and_then(|v| v.at(0))
                .and_then(|v| v.get("browser_download_url"))
                .and_then(|v| v.as_str());
            assert_eq!(asset, Some("https://x/y.exe"));
            assert_eq!(value.get("prerelease").and_then(|v| v.as_bool()), Some(false));
        }

        #[test]
        fn parses_escapes_and_surrogates() {
            let value = parse(r#""a\"b\\c\u00af\uD83D\uDE00""#).expect("json");
            assert_eq!(value.as_str(), Some("a\"b\\c\u{af}\u{1F600}"));
        }

        #[test]
        fn rejects_trailing_garbage() {
            assert!(parse("{} x").is_err());
            assert!(parse("{\"a\": }").is_err());
            assert!(parse("[1, 2").is_err());
        }

        #[test]
        fn handles_nested_arrays_and_numbers() {
            let value = parse(r#"{"a":[1,-2.5,true,null,{"b":"c"}]}"#).expect("json");
            let array = value.get("a").and_then(|v| v.as_array()).expect("array");
            assert_eq!(array.len(), 5);
            assert_eq!(array[1].as_f64(), Some(-2.5));
            assert_eq!(array[4].get("b").and_then(|v| v.as_str()), Some("c"));
        }
    }
}

// ---------------------------------------------------------------- wersje

/// `1.4.0` → `[1, 4, 0]`; dopuszcza prefiks `v` i przyrostek `-beta`.
pub fn version_parts(version: &str) -> Option<(Vec<u64>, bool)> {
    let text = version.trim();
    let text = text
        .strip_prefix('v')
        .or_else(|| text.strip_prefix('V'))
        .unwrap_or(text);
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let (base, suffix) = match text.split_once('-') {
        Some((base, suffix)) => (base, suffix),
        None => (text, ""),
    };
    let base = base.split('+').next().unwrap_or(base);
    let mut parts = Vec::new();
    for piece in base.split('.') {
        if piece.is_empty() {
            return None;
        }
        parts.push(piece.parse::<u64>().ok()?);
    }
    let prerelease = !suffix.is_empty()
        && !suffix
            .split('+')
            .next()
            .unwrap_or("")
            .trim()
            .is_empty();
    Some((parts, prerelease))
}

/// Porównanie wersji: `1.5.0 > 1.4.9`, `1.5.0 > 1.5.0-beta`, brakujące części = 0.
pub fn compare_versions(left: &str, right: &str) -> Ordering {
    let (a, a_pre) = match version_parts(left) {
        Some(value) => value,
        None => return Ordering::Equal,
    };
    let (b, b_pre) = match version_parts(right) {
        Some(value) => value,
        None => return Ordering::Equal,
    };
    let len = a.len().max(b.len());
    for index in 0..len {
        let left_part = a.get(index).copied().unwrap_or(0);
        let right_part = b.get(index).copied().unwrap_or(0);
        match left_part.cmp(&right_part) {
            Ordering::Equal => {}
            other => return other,
        }
    }
    // Wydanie stabilne jest nowsze niż beta o tym samym numerze.
    match (a_pre, b_pre) {
        (false, true) => Ordering::Greater,
        (true, false) => Ordering::Less,
        _ => Ordering::Equal,
    }
}

/// Czy `candidate` jest nowsze niż `current`?
pub fn is_newer(candidate: &str, current: &str) -> bool {
    compare_versions(candidate, current) == Ordering::Greater
}

// --------------------------------------------------------------- wydanie

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub page_url: Option<String>,
    pub download_url: Option<String>,
    pub download_name: Option<String>,
    pub size: Option<u64>,
    pub sha256: Option<String>,
    /// Adres przenośnego `medal.exe` (silnika) do cichej aktualizacji razem z oknem.
    pub cli_url: Option<String>,
    pub cli_sha256: Option<String>,
}

impl Release {
    /// Czy wydanie dostarcza przenośny `medal-desktop.exe` (cicha podmiana),
    /// a nie instalator NSIS (`*-setup.exe`, który wymagałby potwierdzenia).
    pub fn is_portable(&self) -> bool {
        let name = self
            .download_name
            .as_deref()
            .or_else(|| self.download_url.as_deref().and_then(|url| url.rsplit('/').next()))
            .unwrap_or("");
        name.eq_ignore_ascii_case("medal-desktop.exe")
    }

    pub fn is_newer_than_current(&self) -> bool {
        is_newer(&self.version, CURRENT_VERSION)
    }

    /// Pierwsze linie changelogu, bez znaczników Markdown.
    pub fn summary(&self, max_lines: usize) -> Vec<String> {
        let mut lines = Vec::new();
        for raw in self.notes.lines() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            let cleaned = line
                .trim_start_matches('#')
                .trim_start_matches(['-', '*', '+'])
                .trim();
            if cleaned.is_empty() {
                continue;
            }
            lines.push(cleaned.replace("**", "").replace('`', ""));
            if lines.len() >= max_lines {
                break;
            }
        }
        lines
    }
}

fn notes_from(value: &Json) -> String {
    value
        .get("body")
        .or_else(|| value.get("notes"))
        .or_else(|| value.get("changelog"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn version_from(value: &Json) -> Option<String> {
    for key in ["tag_name", "version", "name"] {
        if let Some(text) = value.get(key).and_then(|v| v.as_str()) {
            if version_parts(text).is_some() {
                return Some(text.trim().to_string());
            }
        }
    }
    None
}

fn prefer_installer(assets: &[Json]) -> Option<(String, Option<String>, Option<u64>, Option<String>)> {
    let mut fallback: Option<(String, Option<String>, Option<u64>, Option<String>)> = None;
    for asset in assets {
        let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let url = asset
            .get("browser_download_url")
            .or_else(|| asset.get("download_url"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if url.is_empty() {
            continue;
        }
        let size = asset.get("size").and_then(|v| v.as_u64());
        let lower = name.to_ascii_lowercase();
        let entry = (
            name.to_string(),
            Some(url.clone()),
            size,
            None,
        );
        let is_windows = lower.contains("windows") || lower.ends_with(".exe") || lower.ends_with(".msi");
        let is_installer = lower.contains("setup") || lower.contains("installer") || lower.ends_with(".exe") || lower.ends_with(".msi");
        if is_windows && is_installer && lower.ends_with(".exe") {
            return Some(entry);
        }
        if is_installer && is_windows && fallback.is_none() {
            fallback = Some(entry);
        } else if fallback.is_none() && lower.ends_with(".zip") {
            fallback = Some(entry);
        }
    }
    fallback
}

/// Rozpoznaje odpowiedź GitHub Releases API oraz własny manifest.
pub fn parse_release(text: &str) -> Result<Release, String> {
    let value = json::parse(text).map_err(|error| format!("zły JSON źródła aktualizacji: {error}"))?;
    let mut release = Release {
        notes: notes_from(&value),
        page_url: value
            .get("html_url")
            .or_else(|| value.get("page_url"))
            .and_then(|v| v.as_str())
            .map(|v| v.to_string()),
        ..Release::default()
    };
    if let Some(version) = version_from(&value) {
        release.version = version;
    }
    // Tablica wydań albo pole `releases`: bierzemy najnowsze.
    let list = if let Some(items) = value.as_array() {
        Some(items.to_vec())
    } else {
        value
            .get("releases")
            .and_then(|v| v.as_array())
            .map(|items| items.to_vec())
    };
    if let Some(items) = list {
        let mut best: Option<(Release, Vec<u64>)> = None;
        for item in items {
            let Some(version) = version_from(&item) else {
                continue;
            };
            let Some((parts, _)) = version_parts(&version) else {
                continue;
            };
            let mut candidate = Release {
                version: version.clone(),
                notes: notes_from(&item),
                page_url: item
                    .get("html_url")
                    .or_else(|| item.get("page_url"))
                    .and_then(|v| v.as_str())
                    .map(|v| v.to_string()),
                ..Release::default()
            };
            fill_download(&mut candidate, &item);
            let better = match &best {
                None => true,
                Some((current, current_parts)) => {
                    compare_versions(&version, &current.version) == Ordering::Greater
                        || (compare_versions(&version, &current.version) == Ordering::Equal
                            && parts > *current_parts)
                }
            };
            if better {
                best = Some((candidate, parts));
            }
        }
        if let Some((best, _)) = best {
            return Ok(best);
        }
        return Err("źródło aktualizacji nie zawiera żadnego wydania".to_string());
    }
    if release.version.is_empty() {
        return Err("źródło aktualizacji nie podaje wersji".to_string());
    }
    fill_download(&mut release, &value);
    Ok(release)
}

fn fill_download(release: &mut Release, value: &Json) {
    if let Some(url) = value
        .get("download_url")
        .or_else(|| value.get("url_installer"))
        .or_else(|| value.get("browser_download_url"))
        .and_then(|v| v.as_str())
    {
        release.download_url = Some(url.to_string());
        release.size = value.get("size").and_then(|v| v.as_u64());
        release.sha256 = value.get("sha256").and_then(|v| v.as_string());
        release.download_name = value
            .get("download_name")
            .or_else(|| value.get("name"))
            .and_then(|v| v.as_string());
        release.cli_url = value
            .get("cli_url")
            .and_then(|v| v.as_str())
            .map(|v| v.to_string());
        release.cli_sha256 = value.get("cli_sha256").and_then(|v| v.as_string());
    }
    if let Some(assets) = value.get("assets").and_then(|v| v.as_array()) {
        if let Some((name, url, size, sha)) = prefer_installer(assets) {
            if release.download_url.is_none() {
                release.download_url = url;
                release.download_name = Some(name);
                release.size = size;
                release.sha256 = sha;
            }
        }
    }
}

// ---------------------------------------------------------------- błędy

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateError {
    /// Brak połączenia / DNS / timeout.
    Network(String),
    /// GitHub zwrócił 403 (limit zapytań).
    RateLimited,
    /// 404 — brak wydania lub zły adres.
    NotFound(String),
    /// Serwer odpowiedział kodem błędu.
    Status(u32),
    /// Odpowiedź nie jest poprawnym JSON-em / brak wersji.
    Parse(String),
    /// Problemy z plikiem (zapis, brak miejsca).
    Io(String),
    /// Pobrany plik nie zgadza się z sumą kontrolną z manifestu.
    ChecksumMismatch { expected: String, actual: String },
    /// Ta platforma nie pobiera aktualizacji.
    Unsupported,
}

impl UpdateError {
    /// Komunikat dla użytkownika: co się stało i co można zrobić.
    pub fn message(&self) -> String {
        match self {
            UpdateError::Network(details) => format!(
                "Brak połączenia z internetem ({details}). Sprawdź sieć i spróbuj ponownie."
            ),
            UpdateError::RateLimited => {
                "GitHub ograniczył liczbę zapytań. Spróbuj za kilka minut albo wskaż własny adres źródła aktualizacji.".to_string()
            }
            UpdateError::NotFound(details) => {
                format!("Nie znaleziono wydania pod podanym adresem ({details}).")
            }
            UpdateError::Status(code) => format!(
                "Serwer aktualizacji odpowiedział kodem {code}. Spróbuj później."
            ),
            UpdateError::Parse(details) => {
                format!("Nie można odczytać informacji o aktualizacji: {details}")
            }
            UpdateError::Io(details) => format!("Nie udało się zapisać aktualizacji: {details}"),
            UpdateError::ChecksumMismatch { .. } => {
                "Pobrany plik nie przeszedł weryfikacji SHA-256 — instalator został odrzucony.".to_string()
            }
            UpdateError::Unsupported => {
                "Aktualizacje są dostępne w wersji dla Windows.".to_string()
            }
        }
    }

    pub fn short(&self) -> &'static str {
        match self {
            UpdateError::Network(_) => "brak sieci",
            UpdateError::RateLimited => "limit zapytań",
            UpdateError::NotFound(_) => "brak wydania",
            UpdateError::Status(_) => "błąd serwera",
            UpdateError::Parse(_) => "zła odpowiedź",
            UpdateError::Io(_) => "błąd zapisu",
            UpdateError::ChecksumMismatch { .. } => "zła suma SHA-256",
            UpdateError::Unsupported => "tylko Windows",
        }
    }
}

pub type UpdateResult<T> = Result<T, UpdateError>;

/// Weryfikuje sumę kontrolną pobranego pliku przed podmianą pliku docelowego.
/// Gdy manifest nie podaje `sha256`, funkcja jest bezoperacyjna.
pub fn verify_download(path: &Path, expected: Option<&str>) -> UpdateResult<()> {
    let Some(expected) = expected else {
        return Ok(());
    };
    let bytes = std::fs::read(path)
        .map_err(|e| UpdateError::Io(format!("{}: {e}", path.display())))?;
    let actual = crate::sha256::hex(&bytes);
    if crate::sha256::verify_hex(&bytes, expected) {
        Ok(())
    } else {
        Err(UpdateError::ChecksumMismatch {
            expected: expected.trim().to_ascii_lowercase(),
            actual,
        })
    }
}

#[cfg(test)]
mod checksum_tests {
    use super::*;

    #[test]
    fn verifies_download_against_expected_sha256() {
        let path = std::env::temp_dir().join(format!("medal-sha-test-{}.bin", std::process::id()));
        std::fs::write(&path, b"abc").unwrap();
        assert!(verify_download(
            &path,
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        )
        .is_ok());
        assert_eq!(
            verify_download(&path, Some(&"0".repeat(64))),
            Err(UpdateError::ChecksumMismatch {
                expected: "0".repeat(64),
                actual: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
                    .to_string(),
            })
        );
        let _ = std::fs::remove_file(&path);
    }
}

/// Co pokazać po sprawdzeniu aktualizacji.
#[derive(Clone, Debug, PartialEq)]
pub enum CheckOutcome {
    UpToDate,
    Newer(Release),
}

pub fn check_from_text(text: &str) -> UpdateResult<CheckOutcome> {
    let release = parse_release(text).map_err(UpdateError::Parse)?;
    if release.is_newer_than_current() {
        Ok(CheckOutcome::Newer(release))
    } else {
        Ok(CheckOutcome::UpToDate)
    }
}

// --------------------------------------------------------------- WinHTTP

#[cfg(windows)]
mod http {
    use super::{UpdateError, UpdateResult};
    use std::ffi::c_void;
    use std::path::Path;
    use std::ptr;

    type Hinternet = *mut c_void;

    const ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
    const FLAG_SECURE: u32 = 0x0080_0000;
    const QUERY_STATUS_CODE: u32 = 19;
    const QUERY_RAW_HEADERS: u32 = 22;
    /// `WINHTTP_OPTION_REDIRECT_POLICY` — GitHub przekierowuje pliki wydań
    /// na CDN. `DISALLOW_HTTPS_TO_HTTP` pozwala na te przekierowania, ale
    /// blokuje obniżenie protokołu HTTPS → HTTP.
    const OPTION_REDIRECT_POLICY: u32 = 88;
    const REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP: u32 = 1;

    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(
            agent: *const u16,
            access: u32,
            proxy: *const u16,
            bypass: *const u16,
            flags: u32,
        ) -> Hinternet;
        fn WinHttpConnect(session: Hinternet, host: *const u16, port: u16, reserved: u32)
            -> Hinternet;
        fn WinHttpOpenRequest(
            connect: Hinternet,
            verb: *const u16,
            path: *const u16,
            version: *const u16,
            referrer: *const u16,
            accept: *const *const u16,
            flags: u32,
        ) -> Hinternet;
        fn WinHttpSendRequest(
            request: Hinternet,
            headers: *const u16,
            headers_len: u32,
            optional: *mut c_void,
            optional_len: u32,
            total_len: u32,
            context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(request: Hinternet, reserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(
            request: Hinternet,
            info_level: u32,
            name: *const u16,
            buffer: *mut c_void,
            len: *mut u32,
            index: *mut u32,
        ) -> i32;
        fn WinHttpReadData(request: Hinternet, buffer: *mut c_void, to_read: u32, read: *mut u32)
            -> i32;
        fn WinHttpCloseHandle(handle: Hinternet) -> i32;
        fn WinHttpSetTimeouts(session: Hinternet, resolve: i32, connect: i32, send: i32, receive: i32)
            -> i32;
        fn WinHttpSetOption(handle: Hinternet, option: u32, buffer: *mut c_void, len: u32) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Pozwala WinHTTP iść za przekierowaniami (GitHub → CDN).
    fn allow_redirects(request: Hinternet) {
        let mut policy = REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP;
        unsafe {
            WinHttpSetOption(
                request,
                OPTION_REDIRECT_POLICY,
                &mut policy as *mut u32 as *mut c_void,
                std::mem::size_of::<u32>() as u32,
            );
        }
    }

    fn last_error() -> u32 {
        std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32
    }

    struct Url {
        secure: bool,
        host: String,
        port: u16,
        path: String,
    }

    fn parse_url(url: &str) -> UpdateResult<Url> {
        let (secure, rest) = if let Some(rest) = url.strip_prefix("https://") {
            (true, rest)
        } else if let Some(rest) = url.strip_prefix("http://") {
            (false, rest)
        } else {
            return Err(UpdateError::Parse(format!(
                "adres musi zaczynać się od https:// ({url})"
            )));
        };
        let (authority, path) = match rest.find('/') {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, "/"),
        };
        if authority.is_empty() {
            return Err(UpdateError::Parse("adres bez nazwy serwera".to_string()));
        }
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) if port.chars().all(|c| c.is_ascii_digit()) && !port.is_empty() => (
                host.to_string(),
                port.parse::<u16>().unwrap_or(if secure { 443 } else { 80 }),
            ),
            _ => (authority.to_string(), if secure { 443 } else { 80 }),
        };
        Ok(Url {
            secure,
            host,
            port,
            path: path.to_string(),
        })
    }

    fn open_session() -> UpdateResult<Hinternet> {
        unsafe {
            let agent = wide(&format!("medal-desktop/{}", super::CURRENT_VERSION));
            let session = WinHttpOpen(
                agent.as_ptr(),
                ACCESS_TYPE_DEFAULT_PROXY,
                ptr::null(),
                ptr::null(),
                0,
            );
            if session.is_null() {
                return Err(UpdateError::Network(format!("WinHttpOpen {:#x}", last_error())));
            }
            WinHttpSetTimeouts(session, 10_000, 10_000, 15_000, 20_000);
            Ok(session)
        }
    }

    /// Kod statusu HTTP jako liczba (WinHTTP zwraca go jako napis UTF-16).
    unsafe fn query_status(request: Hinternet) -> u32 {
        let mut buffer = [0u8; 64];
        let mut length = buffer.len() as u32;
        let mut index = 0u32;
        let ok = WinHttpQueryHeaders(
            request,
            QUERY_STATUS_CODE,
            ptr::null(),
            buffer.as_mut_ptr() as *mut c_void,
            &mut length,
            &mut index,
        );
        if ok == 0 {
            return 0;
        }
        let units: Vec<u16> = buffer
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .take_while(|unit| *unit != 0)
            .collect();
        String::from_utf16_lossy(&units).trim().parse::<u32>().unwrap_or(0)
    }

    /// Surowa odpowiedź nagłówków (do diagnostyki limitu GitHub).
    unsafe fn query_headers(request: Hinternet) -> String {
        let mut length = 0u32;
        let mut index = 0u32;
        let _ = WinHttpQueryHeaders(
            request,
            QUERY_RAW_HEADERS,
            ptr::null(),
            ptr::null_mut(),
            &mut length,
            &mut index,
        );
        if length < 2 {
            return String::new();
        }
        let mut buffer = vec![0u16; (length as usize) / 2 + 2];
        let mut again = length;
        let mut index = 0u32;
        if WinHttpQueryHeaders(
            request,
            QUERY_RAW_HEADERS,
            ptr::null(),
            buffer.as_mut_ptr() as *mut c_void,
            &mut again,
            &mut index,
        ) == 0
        {
            return String::new();
        }
        String::from_utf16_lossy(&buffer)
    }

    unsafe fn close(handle: Hinternet) {
        if !handle.is_null() {
            WinHttpCloseHandle(handle);
        }
    }

    /// Wynik pojedynczego żądania GET.
    pub struct Response {
        pub status: u32,
        pub body: Vec<u8>,
        pub headers: String,
    }

    pub fn get(url: &str) -> UpdateResult<Response> {
        let parsed = parse_url(url)?;
        unsafe {
            let session = open_session()?;
            let host = wide(&parsed.host);
            let connect = WinHttpConnect(session, host.as_ptr(), parsed.port, 0);
            if connect.is_null() {
                close(session);
                return Err(UpdateError::Network(format!(
                    "WinHttpConnect {}: {:#x}",
                    parsed.host,
                    last_error()
                )));
            }
            let verb = wide("GET");
            let path = wide(&parsed.path);
            let flags = if parsed.secure { FLAG_SECURE } else { 0 };
            let request =
                WinHttpOpenRequest(connect, verb.as_ptr(), path.as_ptr(), ptr::null(), ptr::null(), ptr::null(), flags);
            if request.is_null() {
                close(connect);
                close(session);
                return Err(UpdateError::Network(format!(
                    "WinHttpOpenRequest {:#x}",
                    last_error()
                )));
            }
            allow_redirects(request);
            let headers = wide("User-Agent: medal-desktop\r\nAccept: application/json\r\nAccept-Encoding: identity\r\n");
            let sent = WinHttpSendRequest(
                request,
                headers.as_ptr(),
                u32::MAX,
                ptr::null_mut(),
                0,
                0,
                0,
            );
            if sent == 0 {
                let error = last_error();
                close(request);
                close(connect);
                close(session);
                return Err(UpdateError::Network(format!("połączenie {:#x}", error)));
            }
            if WinHttpReceiveResponse(request, ptr::null_mut()) == 0 {
                let error = last_error();
                close(request);
                close(connect);
                close(session);
                return Err(UpdateError::Network(format!("odpowiedź {:#x}", error)));
            }
            let status_code = query_status(request);
            let headers_text = query_headers(request);
            let mut body = Vec::new();
            let mut chunk = vec![0u8; 64 * 1024];
            loop {
                let mut read = 0u32;
                if WinHttpReadData(
                    request,
                    chunk.as_mut_ptr() as *mut c_void,
                    chunk.len() as u32,
                    &mut read,
                ) == 0
                {
                    break;
                }
                if read == 0 {
                    break;
                }
                body.extend_from_slice(&chunk[..read as usize]);
                if body.len() > 32 * 1024 * 1024 {
                    break;
                }
            }
            close(request);
            close(connect);
            close(session);
            Ok(Response {
                status: status_code,
                body,
                headers: headers_text,
            })
        }
    }

    fn classify(response: &Response, url: &str) -> UpdateResult<()> {
        match response.status {
            200..=299 => Ok(()),
            403 | 429 => Err(UpdateError::RateLimited),
            404 => Err(UpdateError::NotFound(url.to_string())),
            other => Err(UpdateError::Status(other)),
        }
    }

    /// Pobiera tekst pod adresem (np. JSON GitHub API).
    pub fn get_text(url: &str) -> UpdateResult<String> {
        let response = get(url)?;
        classify(&response, url)?;
        let text = String::from_utf8_lossy(&response.body).to_string();
        if text.trim().is_empty() {
            return Err(UpdateError::Parse("pusta odpowiedź serwera".to_string()));
        }
        Ok(text)
    }

    /// Pobiera plik instalatora, wołając `progress` po każdym kawałku.
    /// Jeśli manifest podał `expected_sha256`, plik jest weryfikowany przed
    /// podmianą celu — niezweryfikowany instalator nigdy nie trafia na disk.
    pub fn download(
        url: &str,
        target: &Path,
        expected_sha256: Option<&str>,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> UpdateResult<u64> {
        let parsed = parse_url(url)?;
        if let Some(dir) = target.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|error| UpdateError::Io(format!("{}: {error}", dir.display())))?;
        }
        let temp = target.with_extension("part");
        unsafe {
            let session = open_session()?;
            let host = wide(&parsed.host);
            let connect = WinHttpConnect(session, host.as_ptr(), parsed.port, 0);
            if connect.is_null() {
                close(session);
                return Err(UpdateError::Network(format!("WinHttpConnect {:#x}", last_error())));
            }
            let verb = wide("GET");
            let path = wide(&parsed.path);
            let flags = if parsed.secure { FLAG_SECURE } else { 0 };
            let request = WinHttpOpenRequest(
                connect,
                verb.as_ptr(),
                path.as_ptr(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                flags,
            );
            let cleanup = |request: Hinternet| {
                close(request);
                close(connect);
                close(session);
            };
            if request.is_null() {
                cleanup(ptr::null_mut());
                return Err(UpdateError::Network(format!("WinHttpOpenRequest {:#x}", last_error())));
            }
            allow_redirects(request);
            let headers = wide("User-Agent: medal-desktop\r\nAccept: application/octet-stream\r\nAccept-Encoding: identity\r\n");
            if WinHttpSendRequest(request, headers.as_ptr(), u32::MAX, ptr::null_mut(), 0, 0, 0) == 0 {
                let error = last_error();
                cleanup(request);
                return Err(UpdateError::Network(format!("połączenie {:#x}", error)));
            }
            if WinHttpReceiveResponse(request, ptr::null_mut()) == 0 {
                let error = last_error();
                cleanup(request);
                return Err(UpdateError::Network(format!("odpowiedź {:#x}", error)));
            }
            let code = query_status(request);
            if !(200..=299).contains(&code) {
                cleanup(request);
                return Err(match code {
                    403 | 429 => UpdateError::RateLimited,
                    404 => UpdateError::NotFound(url.to_string()),
                    other => UpdateError::Status(other),
                });
            }
            let file = std::fs::File::create(&temp)
                .map_err(|error| UpdateError::Io(format!("{}: {error}", temp.display())))?;
            let mut writer = std::io::BufWriter::new(file);
            let mut written = 0u64;
            let mut chunk = vec![0u8; 128 * 1024];
            loop {
                let mut read = 0u32;
                if WinHttpReadData(
                    request,
                    chunk.as_mut_ptr() as *mut c_void,
                    chunk.len() as u32,
                    &mut read,
                ) == 0
                {
                    break;
                }
                if read == 0 {
                    break;
                }
                use std::io::Write;
                writer
                    .write_all(&chunk[..read as usize])
                    .map_err(|error| UpdateError::Io(error.to_string()))?;
                written += read as u64;
                progress(written, None);
            }
            use std::io::Write;
            writer
                .flush()
                .map_err(|error| UpdateError::Io(error.to_string()))?;
            cleanup(request);
            if written == 0 {
                let _ = std::fs::remove_file(&temp);
                return Err(UpdateError::Network("pobrano 0 bajtów".to_string()));
            }
            if let Err(error) = super::verify_download(&temp, expected_sha256) {
                let _ = std::fs::remove_file(&temp);
                return Err(error);
            }
            std::fs::rename(&temp, target)
                .map_err(|error| UpdateError::Io(format!("{}: {error}", target.display())))?;
            Ok(written)
        }
    }

    /// Sprawdza źródło aktualizacji (GitHub API lub manifest JSON).
    pub fn check(source: &str) -> UpdateResult<super::CheckOutcome> {
        let text = get_text(source)?;
        super::check_from_text(&text)
    }

    pub fn fetch_release(source: &str) -> UpdateResult<super::Release> {
        let text = get_text(source)?;
        super::parse_release(&text).map_err(UpdateError::Parse)
    }
}

#[cfg(windows)]
pub use http::{check, download, fetch_release, get_text};

#[cfg(not(windows))]
mod other {
    use super::{CheckOutcome, Release, UpdateError, UpdateResult};
    use std::path::Path;

    pub fn check(_source: &str) -> UpdateResult<CheckOutcome> {
        Err(UpdateError::Unsupported)
    }

    pub fn fetch_release(_source: &str) -> UpdateResult<Release> {
        Err(UpdateError::Unsupported)
    }

    pub fn get_text(_url: &str) -> UpdateResult<String> {
        Err(UpdateError::Unsupported)
    }

    pub fn download(
        _url: &str,
        _target: &Path,
        _expected_sha256: Option<&str>,
        _progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> UpdateResult<u64> {
        Err(UpdateError::Unsupported)
    }
}

#[cfg(not(windows))]
pub use other::{check, download, fetch_release, get_text};

/// Nazwa pliku instalatora w katalogu aktualizacji.
pub fn installer_path(version: &str, url: Option<&str>) -> std::path::PathBuf {
    let directory = crate::paths::updates_dir();
    let name = url
        .and_then(|url| url.rsplit('/').next())
        .filter(|name| !name.is_empty() && name.len() < 120)
        .map(|name| name.to_string())
        .unwrap_or_else(|| format!("medal-desktop-{version}-setup.exe"));
    let name = name.replace(['?', '&', '=', '%'], "_");
    directory.join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versions() {
        assert_eq!(version_parts("v1.4.0"), Some((vec![1, 4, 0], false)));
        assert_eq!(version_parts("1.5"), Some((vec![1, 5], false)));
        assert_eq!(version_parts("1.5.0-beta.2"), Some((vec![1, 5, 0], true)));
        assert_eq!(version_parts("najnowsza"), None);
    }

    #[test]
    fn compares_versions() {
        assert_eq!(compare_versions("1.5.0", "1.4.9"), Ordering::Greater);
        assert_eq!(compare_versions("v1.4.0", "1.4.0"), Ordering::Equal);
        assert_eq!(compare_versions("1.4", "1.4.0"), Ordering::Equal);
        assert_eq!(compare_versions("1.5.0-beta", "1.5.0"), Ordering::Less);
        assert_eq!(compare_versions("1.5.0", "1.5.0-beta"), Ordering::Greater);
        assert!(is_newer("2.0.0", "1.99.99"));
        assert!(!is_newer("1.4.0", "1.4.0"));
    }

    #[test]
    fn reads_github_release_with_installer_asset() {
        // Wersja w teście nie może być zaszyta na sztywno — inaczej każdy
        // bump `Cargo.toml` przewraca asercję „jest nowsza”.
        let major = CURRENT_VERSION
            .split('.')
            .next()
            .and_then(|part| part.parse::<u32>().ok())
            .unwrap_or(1);
        let newer = format!("{}.0.0", major + 1);
        let text = format!(
            r#"{{
            "tag_name": "v{newer}",
            "body": "\n## Co nowego w v{newer}\n- szybszy start\n- nowe skróty",
            "html_url": "https://github.com/rejson59/medal-in-rust/releases/tag/v{newer}",
            "assets": [
                {{"name": "medal-windows-x86_64.zip", "size": 500, "browser_download_url": "https://github.com/x/medal-windows.zip"}},
                {{"name": "medal-desktop-setup.exe", "size": 900, "browser_download_url": "https://github.com/x/medal-desktop-setup.exe"}}
            ]
        }}"#
        );
        let release = parse_release(&text).expect("release");
        assert_eq!(release.version, format!("v{newer}"));
        assert_eq!(
            release.download_url.as_deref(),
            Some("https://github.com/x/medal-desktop-setup.exe")
        );
        assert_eq!(release.size, Some(900));
        assert!(release.is_newer_than_current());
        let summary = release.summary(3);
        assert_eq!(summary[0], format!("Co nowego w v{newer}"));
        assert_eq!(summary[1], "szybszy start");
    }

    #[test]
    fn reads_own_manifest_and_picks_newest() {
        let manifest = r#"{
            "releases": [
                {"version": "1.4.0", "notes": "stara", "download_url": "https://x/1.4.exe"},
                {"version": "1.7.2", "notes": "- nowość", "download_url": "https://x/1.7.2.exe", "size": 42},
                {"version": "1.5.0", "notes": "średnia", "download_url": "https://x/1.5.exe"}
            ]
        }"#;
        let release = parse_release(manifest).expect("manifest");
        assert_eq!(release.version, "1.7.2");
        assert_eq!(release.download_url.as_deref(), Some("https://x/1.7.2.exe"));
        assert_eq!(release.size, Some(42));
    }

    #[test]
    fn reads_repo_manifest_with_sha256() {
        // Format manifestu `update.json` na głównej gałąży: prosty obiekt
        // (nie tablica wydań), z adresem pobierania z repo, sumą i rozmiarem.
        let manifest = r#"{"version": "1.10.0", "download_url": "https://raw.githubusercontent.com/rejson59/medal-in-rust/main/updates/medal-desktop-setup.exe", "download_name": "medal-desktop-setup.exe", "size": 651623, "sha256": "abc123def456", "notes": "szybsze sprawdzanie z repo"}"#;
        let release = parse_release(manifest).expect("manifest repo");
        assert_eq!(release.version, "1.10.0");
        assert_eq!(
            release.download_url.as_deref(),
            Some("https://raw.githubusercontent.com/rejson59/medal-in-rust/main/updates/medal-desktop-setup.exe")
        );
        assert_eq!(release.download_name.as_deref(), Some("medal-desktop-setup.exe"));
        assert_eq!(release.size, Some(651623));
        assert_eq!(release.sha256.as_deref(), Some("abc123def456"));
        assert_eq!(release.summary(1), vec!["szybsze sprawdzanie z repo".to_string()]);
    }

    #[test]
    fn reads_cli_url_for_silent_self_update() {
        let manifest = r#"{"version": "1.10.0", "download_url": "https://raw.githubusercontent.com/rejson59/medal-in-rust/main/updates/medal-desktop.exe", "download_name": "medal-desktop.exe", "sha256": "aaa", "cli_url": "https://raw.githubusercontent.com/rejson59/medal-in-rust/main/updates/medal.exe", "cli_sha256": "bbb", "notes": "- cicha aktualizacja"}"#;
        let release = parse_release(manifest).expect("manifest");
        assert_eq!(release.download_name.as_deref(), Some("medal-desktop.exe"));
        assert_eq!(release.cli_url.as_deref(), Some("https://raw.githubusercontent.com/rejson59/medal-in-rust/main/updates/medal.exe"));
        assert_eq!(release.cli_sha256.as_deref(), Some("bbb"));
    }

    #[test]
    fn current_version_is_up_to_date_with_itself() {
        let text = format!(
            r#"{{"version": "{CURRENT_VERSION}", "download_url": "https://x/a.exe"}}"#
        );
        assert_eq!(check_from_text(&text), Ok(CheckOutcome::UpToDate));
    }

    #[test]
    fn newer_release_is_detected() {
        let text = r#"{"version": "99.0.0", "notes": "- duża zmiana", "download_url": "https://x/a.exe"}"#;
        match check_from_text(text) {
            Ok(CheckOutcome::Newer(release)) => assert_eq!(release.version, "99.0.0"),
            other => panic!("oczekiwano nowszej wersji, jest {other:?}"),
        }
    }

    #[test]
    fn broken_json_is_reported_as_parse_error() {
        assert!(matches!(check_from_text("<html>"), Err(UpdateError::Parse(_))));
        assert_eq!(
            UpdateError::RateLimited.message().contains("ograniczył"),
            true
        );
    }

    #[test]
    fn installer_path_uses_updates_dir() {
        let path = installer_path("1.6.0", Some("https://x/medal-desktop-setup.exe"));
        assert!(path.to_string_lossy().contains("medal-desktop-setup.exe"));
        let fallback = installer_path("1.6.0", None);
        assert!(fallback
            .to_string_lossy()
            .contains("medal-desktop-1.6.0-setup.exe"));
    }
}
