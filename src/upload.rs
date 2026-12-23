//! Wysyłanie klipów do chmury i linki do udostępniania.
//!
//! Docelowo mówimy językiem **Supabase Storage** (REST), ale ten sam format
//! obsługuje każdy kompatybilny serwis: `POST {url}/storage/v1/object/{bucket}/{ścieżka}`
//! z nagłówkami `Authorization: Bearer <klucz>` i `apikey: <klucz>`.
//! Plik leci przez WinHTTP w kawałkach 512 KiB — nigdy nie ładujemy całego
//! nagrania do pamięci, więc 200 MB klip nie zjada RAM-u i nie zamraża UI.
//!
//! Po udanym wysłaniu zwracamy **publiczny link**, który można wkleić na czacie
//! (przy `upload_public = true`), a sam link dopisujemy do metadanych klipu.

use crate::config::Config;
use crate::fsutil;
use crate::paths;
use std::path::{Path, PathBuf};

/// Co użytkownik dostaje po wysłaniu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shared {
    /// Link do wklejenia (publiczny, jeśli bucket jest publiczny).
    pub url: String,
    /// Nazwa obiektu w buckecie (`klipsy/2026-12-19/…mp4`).
    pub object: String,
    /// Ile bajtów poszło na serwer.
    pub bytes: u64,
}

/// Czy w `medal.toml` jest skonfigurowany upload.
pub fn configured(cfg: &Config) -> bool {
    !cfg.upload_url.trim().is_empty() && !cfg.upload_key.trim().is_empty()
}

/// Ile brakuje do działania (komunikat po polsku, gotowy do pokazania).
pub fn missing_help() -> String {
    String::from(
        "wysyłanie nie jest skonfigurowane — uzupełnij w medal.toml:\n\
         [share]\n\
         upload_url = \"https://twoj-projekt.supabase.co\"\n\
         upload_key = \"eyJ...\"            # klucz anon/service z panelu Supabase\n\
         upload_bucket = \"klipsy\"         # bucket w Storage (publiczny = link działa)\n\
         upload_public = true",
    )
}

/// Znacznik czasu w nazwie obiektu: `2026-12-19/2231-45`.
fn object_name(clip: &Path) -> String {
    let stamp = fsutil::format_stamp(fsutil::unix_now(), 0);
    // `2026-12-19_22-31-45` -> `2026-12-19/22-31-45`
    let (day, time) = match stamp.split_once('_') {
        Some(parts) => (parts.0.to_string(), parts.1.to_string()),
        None => (String::from("clips"), stamp.clone()),
    };
    let stem = clip
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| String::from("clip"));
    let safe = fsutil::sanitize_title(&stem);
    let safe: String = safe
        .chars()
        .map(|ch| match ch {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '.' => ch,
            'ą' => 'a',
            'ć' => 'c',
            'ę' => 'e',
            'ł' => 'l',
            'ń' => 'n',
            'ó' => 'o',
            'ś' => 's',
            'ź' | 'ż' => 'z',
            'Ą' => 'A',
            'Ć' => 'C',
            'Ę' => 'E',
            'Ł' => 'L',
            'Ń' => 'N',
            'Ó' => 'O',
            'Ś' => 'S',
            'Ź' | 'Ż' => 'Z',
            _ => '-',
        })
        .collect();
    format!("{}/{}-{}.mp4", day, time, safe.trim_matches('-'))
}

/// Bazowy adres API bez końcowego ukośnika.
fn base_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    let trimmed = trimmed.strip_suffix("/storage/v1").unwrap_or(trimmed);
    trimmed.trim_end_matches('/').to_string()
}

/// Ścieżka wysyłki (bez hosta) — łatwa do sprawdzenia w testach.
pub fn object_path(cfg: &Config, clip: &Path) -> String {
    let bucket = {
        let raw = cfg.upload_bucket.trim();
        if raw.is_empty() {
            "klipsy"
        } else {
            raw
        }
    };
    format!(
        "/storage/v1/object/{}/{}",
        bucket.trim_matches('/'),
        object_name(clip)
    )
}

/// Publiczny (albo podpisany) link do gotowego obiektu.
pub fn public_url(cfg: &Config, object: &str) -> String {
    let base = base_url(&cfg.upload_url);
    let bucket = {
        let raw = cfg.upload_bucket.trim();
        if raw.is_empty() {
            "klipsy"
        } else {
            raw
        }
    };
    let object = object
        .strip_prefix("/storage/v1/object/")
        .unwrap_or(object)
        .trim_start_matches('/');
    if cfg.upload_public {
        format!("{}/storage/v1/object/public/{}", base, object)
    } else {
        format!("{}/storage/v1/object/{}", base, bucket)
    }
}

/// Wysyła klip. `progress(done, total)` jest wołany co kawałek (UI/CLI).
pub fn upload(
    cfg: &Config,
    clip: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Shared, String> {
    if !configured(cfg) {
        return Err(missing_help());
    }
    if !clip.is_file() {
        return Err(format!("nie ma pliku {}", clip.display()));
    }
    let path = object_path(cfg, clip);
    let url = public_url(cfg, &path);
    let bytes = platform_upload(cfg, clip, &path, progress)?;
    Ok(Shared {
        url,
        object: path,
        bytes,
    })
}

/// Dopisuje link do metadanych klipu (`.json` obok nagrania), żeby był
/// widoczny w bibliotece także po restarcie aplikacji.
pub fn remember_link(clip: &Path, shared: &Shared) -> Result<PathBuf, String> {
    let sidecar = clip.with_extension("json");
    let mut text = match std::fs::read_to_string(&sidecar) {
        Ok(text) => text,
        Err(_) => String::from("{\n}\n"),
    };
    let stamp = fsutil::format_stamp(fsutil::unix_now(), 0);
    let entry = format!(
        "  \"share_url\": \"{}\",\n  \"shared_at\": \"{}\",\n  \"share_object\": \"{}\",\n",
        escape(&shared.url),
        stamp,
        escape(&shared.object)
    );
    if text.trim_end().ends_with('}') {
        // Wstawiamy przed zamykającą klamrą, zachowując dotychczasowe pola.
        let cut = text.trim_end().len() - 1;
        let mut out = String::with_capacity(text.len() + entry.len());
        out.push_str(text[..cut].trim_end());
        if !out.trim_end().ends_with('{') {
            out.push(',');
        }
        out.push('\n');
        out.push_str(&entry);
        out.push_str("}\n");
        text = out;
    }
    std::fs::write(&sidecar, text).map_err(|e| format!("nie moge zapisac metadanych: {}", e))?;
    Ok(sidecar)
}

/// Usuwa link udostępnienia z metadanych klipu („wycofaj”).
/// Przywraca klip do grupy *Na urządzeniu*, link nie działa od teraz w aplikacji.
pub fn forget_link(clip: &Path) -> Result<(), String> {
    let sidecar = clip.with_extension("json");
    let text = std::fs::read_to_string(&sidecar)
        .map_err(|e| format!("nie mogę odczytać metadanych: {}", e))?;
    let mut lines: Vec<String> = text.lines().map(|line| line.to_string()).collect();
    lines.retain(|line| {
        !line.trim_start().starts_with("\"share_url\"")
            && !line.trim_start().starts_with("\"shared_at\"")
            && !line.trim_start().starts_with("\"share_object\"")
    });
    let mut body = lines.join("\n");
    if !body.trim_end().ends_with('}') {
        body.push('}');
    }
    body.push('\n');
    std::fs::write(&sidecar, body).map_err(|e| format!("nie mogę zapisać metadanych: {}", e))
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Wpis historyczny jednego publikacji.
#[derive(Clone, Debug)]
pub struct Publication {
    pub title: String,
    pub clip: String,
    pub url: String,
    pub object: String,
    pub bytes: u64,
    pub at: String,
    pub unix: u64,
}

/// Plik z dziejem publikacji: `%LOCALAPPDATA%\medal\shares.json`.
/// Dzieje są dodatkowym pamięciowo źródłem prawdy — każde przesłanie jest
/// zapisywane tutaj, nawet jeśli metadane klipu zostały przepisane ręcznie.
fn history_file() -> PathBuf {
    paths::data_dir().join("shares.json")
}

/// Dopisuje wpis do dziejów publikacji (plik JSON, wymóg RAII nie jest
/// potrzebny — format małej biblioteki, którą zapisujemy atomycznie).
pub fn record_publication(cfg: &Config, clip: &Path, shared: &Shared) -> Result<PathBuf, String> {
    let mut entries: Vec<Publication> = list_publications(cfg);
    let unix = fsutil::unix_now();
    entries.push(Publication {
        title: clip
            .file_stem()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        clip: clip.display().to_string(),
        url: shared.url.clone(),
        object: shared.object.clone(),
        bytes: shared.bytes,
        at: fsutil::format_stamp(unix, 0),
        unix,
    });
    write_history(&entries).map_err(|e| format!("nie moge zapisac dziejów publikacji: {}", e))
}

/// Najnowsze wpisy — najpierw najnowsze.
pub fn list_publications(_cfg: &Config) -> Vec<Publication> {
    let path = history_file();
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(_) => return Vec::new(),
    };
    let mut entries: Vec<Publication> = Vec::new();
    for block in text.split('{') {
        let block = block.trim();
        if !block.starts_with('\"') {
            continue;
        }
        let title = json_str(block, "title").unwrap_or_default();
        let clip = json_str(block, "clip").unwrap_or_default();
        let url = json_str(block, "url").unwrap_or_default();
        let object = json_str(block, "object").unwrap_or_default();
        let bytes = json_num(block, "bytes").unwrap_or(0);
        let at = json_str(block, "at").unwrap_or_default();
        let unix = json_num(block, "unix").unwrap_or(0);
        if title.is_empty() || url.is_empty() {
            continue;
        }
        entries.push(Publication {
            title,
            clip,
            url,
            object,
            bytes,
            at,
            unix,
        });
    }
    entries.sort_by(|a, b| b.unix.cmp(&a.unix));
    entries.truncate(200);
    entries
}

fn write_history(entries: &[Publication]) -> std::io::Result<PathBuf> {
    let path = history_file();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut body = String::from("[\n");
    for (i, entry) in entries.iter().enumerate() {
        if i > 0 {
            body.push_str(",\n");
        }
        body.push_str(&format!(
            "{{\n    \"title\": \"{}\",\n    \"clip\": \"{}\",\n    \"url\": \"{}\",\n    \"object\": \"{}\",\n    \"bytes\": {},\n    \"at\": \"{}\",\n    \"unix\": {}\n  }}",
            escape(&entry.title),
            escape(&entry.clip),
            escape(&entry.url),
            escape(&entry.object),
            entry.bytes,
            escape(&entry.at),
            entry.unix
        ));
    }
    body.push_str("\n]\n");
    // Atomyczny zapis: plik tymczasowy, potem przemianowanie (jak aktualizator).
    let temp = path.with_extension("json.part");
    std::fs::write(&temp, &body)?;
    std::fs::rename(&temp, &path)?;
    Ok(path)
}

fn json_str(block: &str, key: &str) -> Option<String> {
    let needle = format!("\\\"{}\\\"", key);
    let start = block.find(&needle)? + needle.len();
    let rest = &block[start..];
    let colon = rest.find(':')? + 1;
    let rest = rest[colon..].trim_start();
    if let Some(stripped) = rest.strip_prefix('\"') {
        let mut out = String::new();
        let mut chars = stripped.chars();
        while let Some(ch) = chars.next() {
            match ch {
                '\"' => break,
                '\\' => {
                    if let Some(next) = chars.next() {
                        out.push(match next {
                            'n' => '\n',
                            't' => '\t',
                            other => other,
                        });
                    }
                }
                other => out.push(other),
            }
        }
        Some(out)
    } else {
        None
    }
}

fn json_num(block: &str, key: &str) -> Option<u64> {
    let needle = format!("\\\"{}\\\"", key);
    let start = block.find(&needle)? + needle.len();
    let rest = &block[start..];
    let colon = rest.find(':')? + 1;
    rest[colon..]
        .trim_start()
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .and_then(|text| text.parse().ok())
}

#[cfg(windows)]
fn platform_upload(
    cfg: &Config,
    clip: &Path,
    object_path: &str,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<u64, String> {
    winhttp::post_file(cfg, clip, object_path, progress)
}

#[cfg(not(windows))]
fn platform_upload(
    _cfg: &Config,
    _clip: &Path,
    _object_path: &str,
    _progress: &mut dyn FnMut(u64, u64),
) -> Result<u64, String> {
    Err(String::from(
        "wysyłanie klipów do chmury jest dostępne w wersji dla Windows",
    ))
}

#[cfg(windows)]
mod winhttp {
    use super::{base_url, escape};
    use crate::config::Config;
    use std::ffi::c_void;
    use std::io::Read;
    use std::path::Path;
    use std::ptr;

    type Hinternet = *mut c_void;
    type Bool = i32;

    const ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
    const FLAG_SECURE: u32 = 0x0080_0000;
    const QUERY_STATUS_CODE: u32 = 19;
    const ERROR_WINHTTP_CANNOT_CONNECT: u32 = 12029;
    const ERROR_WINHTTP_TIMEOUT: u32 = 12002;
    const ERROR_WINHTTP_NAME_NOT_RESOLVED: u32 = 12007;
    const ERROR_WINHTTP_SECURE_FAILURE: u32 = 12175;
    /// Kawałek wysyłany jednym `WinHttpWriteData` (512 KiB).
    const CHUNK: usize = 512 * 1024;

    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(
            agent: *const u16,
            access: u32,
            proxy: *const u16,
            bypass: *const u16,
            flags: u32,
        ) -> Hinternet;
        fn WinHttpConnect(
            session: Hinternet,
            host: *const u16,
            port: u16,
            reserved: u32,
        ) -> Hinternet;
        fn WinHttpOpenRequest(
            connect: Hinternet,
            verb: *const u16,
            path: *const u16,
            version: *const u16,
            referrer: *const u16,
            accept_types: *const *const u16,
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
        ) -> Bool;
        fn WinHttpWriteData(
            request: Hinternet,
            buffer: *const c_void,
            bytes: u32,
            written: *mut u32,
        ) -> Bool;
        fn WinHttpReceiveResponse(request: Hinternet, reserved: *mut c_void) -> Bool;
        fn WinHttpQueryHeaders(
            request: Hinternet,
            info_level: u32,
            name: *const u16,
            buffer: *mut c_void,
            length: *mut u32,
            index: *mut u32,
        ) -> Bool;
        fn WinHttpReadData(
            request: Hinternet,
            buffer: *mut c_void,
            bytes: u32,
            read: *mut u32,
        ) -> Bool;
        fn WinHttpAddRequestHeaders(
            request: Hinternet,
            headers: *const u16,
            len: u32,
            modifiers: u32,
        ) -> Bool;
        fn WinHttpCloseHandle(handle: Hinternet) -> Bool;
        fn WinHttpSetTimeouts(
            handle: Hinternet,
            resolve: i32,
            connect: i32,
            send: i32,
            receive: i32,
        ) -> Bool;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetLastError() -> u32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct Url {
        host: String,
        port: u16,
        secure: bool,
    }

    fn parse(url: &str) -> Result<Url, String> {
        let (secure, rest) = if let Some(rest) = url.strip_prefix("https://") {
            (true, rest)
        } else if let Some(rest) = url.strip_prefix("http://") {
            (false, rest)
        } else {
            return Err(String::from(
                "adres musi zaczynać się od https:// (np. https://projekt.supabase.co)",
            ));
        };
        let (authority, path) = match rest.find('/') {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, "/"),
        };
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => match port.parse::<u16>() {
                Ok(port) => (host.to_string(), port),
                Err(_) => (authority.to_string(), if secure { 443 } else { 80 }),
            },
            None => (
                authority.to_string(),
                if secure { 443 } else { 80 },
            ),
        };
        if host.is_empty() {
            return Err(String::from("brak nazwy serwera w adresie"));
        }
        // Ścieżka jest brana z `object_path`, ale walidujemy składnię adresu.
        if path.trim().is_empty() {
            return Err(String::from("adres bez ścieżki"));
        }
        Ok(Url { host, port, secure })
    }

    unsafe fn status_code(request: Hinternet) -> u32 {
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
        String::from_utf16_lossy(&units)
            .trim()
            .parse::<u32>()
            .unwrap_or(0)
    }

    unsafe fn response_body(request: Hinternet) -> String {
        let mut body = Vec::new();
        let mut chunk = vec![0u8; 8192];
        loop {
            let mut read = 0u32;
            if WinHttpReadData(request, chunk.as_mut_ptr() as *mut c_void, 8192, &mut read) == 0 {
                break;
            }
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > 64 * 1024 {
                break;
            }
        }
        String::from_utf8_lossy(&body).to_string()
    }

    fn network_error(code: u32) -> String {
        match code {
            ERROR_WINHTTP_CANNOT_CONNECT => String::from(
                "nie mogę połączyć się z serwerem — sprawdź `upload_url` i sieć",
            ),
            ERROR_WINHTTP_TIMEOUT => String::from("serwer nie odpowiedział na czas"),
            ERROR_WINHTTP_NAME_NOT_RESOLVED => {
                String::from("nie znam takiego adresu — literówka w `upload_url`?")
            }
            ERROR_WINHTTP_SECURE_FAILURE => String::from("certyfikat HTTPS serwera jest odrzucany"),
            other => format!("błąd sieci WinHTTP ({:#x})", other),
        }
    }

    /// Wysyła plik strumieniem i zwraca liczbę bajtów.
    pub fn post_file(
        cfg: &Config,
        clip: &Path,
        object_path: &str,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<u64, String> {
        let base = base_url(&cfg.upload_url);
        let url = parse(&base)?;
        let total = std::fs::metadata(clip)
            .map_err(|e| format!("nie moge odczytac klipu: {}", e))?
            .len();
        let mut file = std::fs::File::open(clip)
            .map_err(|e| format!("nie moge otworzyc klipu: {}", e))?;

        unsafe {
            let agent = wide("medal-desktop/1.6");
            let session = WinHttpOpen(
                agent.as_ptr(),
                ACCESS_TYPE_DEFAULT_PROXY,
                ptr::null(),
                ptr::null(),
                0,
            );
            if session.is_null() {
                return Err(network_error(GetLastError()));
            }
            WinHttpSetTimeouts(session, 15_000, 15_000, 120_000, 60_000);
            let host = wide(&url.host);
            let connect = WinHttpConnect(session, host.as_ptr(), url.port, 0);
            if connect.is_null() {
                let code = GetLastError();
                WinHttpCloseHandle(session);
                return Err(network_error(code));
            }
            let verb = wide("POST");
            let path = wide(object_path);
            let flags = if url.secure { FLAG_SECURE } else { 0 };
            let request = WinHttpOpenRequest(
                connect,
                verb.as_ptr(),
                path.as_ptr(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                flags,
            );
            if request.is_null() {
                let code = GetLastError();
                WinHttpCloseHandle(connect);
                WinHttpCloseHandle(session);
                return Err(network_error(code));
            }

            let headers = format!(
                "Authorization: Bearer {key}\r\napikey: {key}\r\nContent-Type: video/mp4\r\nAccept: application/json\r\nx-upsert: true\r\n",
                key = cfg.upload_key.trim()
            );
            let headers_w = wide(&headers);
            WinHttpAddRequestHeaders(
                request,
                headers_w.as_ptr(),
                u32::MAX,
                0x2000_0000, // WINHTTP_ADDREQ_FLAG_REPLACE
            );

            let sent = WinHttpSendRequest(
                request,
                ptr::null(),
                0,
                ptr::null_mut(),
                0,
                total as u32,
                0,
            );
            if sent == 0 {
                let code = GetLastError();
                WinHttpCloseHandle(request);
                WinHttpCloseHandle(connect);
                WinHttpCloseHandle(session);
                return Err(network_error(code));
            }

            let mut buffer = vec![0u8; CHUNK];
            let mut done: u64 = 0;
            loop {
                let read = file
                    .read(&mut buffer)
                    .map_err(|e| format!("odczyt klipu przerwany: {}", e))?;
                if read == 0 {
                    break;
                }
                let mut written = 0u32;
                let ok = WinHttpWriteData(
                    request,
                    buffer.as_ptr() as *const c_void,
                    read as u32,
                    &mut written,
                );
                if ok == 0 || written as usize != read {
                    let code = GetLastError();
                    WinHttpCloseHandle(request);
                    WinHttpCloseHandle(connect);
                    WinHttpCloseHandle(session);
                    return Err(match code {
                        0 => String::from("serwer przerwał wysyłanie"),
                        other => network_error(other),
                    });
                }
                done += read as u64;
                progress(done, total);
            }

            if WinHttpReceiveResponse(request, ptr::null_mut()) == 0 {
                let code = GetLastError();
                WinHttpCloseHandle(request);
                WinHttpCloseHandle(connect);
                WinHttpCloseHandle(session);
                return Err(network_error(code));
            }
            let status = status_code(request);
            let body = response_body(request);
            WinHttpCloseHandle(request);
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);

            match status {
                200 | 201 => Ok(done),
                400 => Err(format!(
                    "serwer odrzucił plik (400) — sprawdź nazwę bucketa `{}`: {}",
                    cfg.upload_bucket.trim(),
                    escape(body.trim().chars().take(160).collect::<String>().as_str())
                )),
                401 | 403 => Err(format!(
                    "klucz `upload_key` nie ma prawa zapisu do bucketa ({}): {}",
                    status,
                    body.trim().chars().take(160).collect::<String>()
                )),
                404 => Err(format!(
                    "nie ma bucketa `{}` — utwórz go w Supabase → Storage",
                    cfg.upload_bucket.trim()
                )),
                413 => Err(String::from("plik jest za duży dla tego bucketa (limit Supabase)")),
                other => Err(format!(
                    "serwer odpowiedział kodem {}: {}",
                    other,
                    body.trim().chars().take(160).collect::<String>()
                )),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn config() -> Config {
        Config {
            upload_url: String::from("https://demo.supabase.co/"),
            upload_key: String::from("key"),
            upload_bucket: String::from("klipsy"),
            ..Config::default()
        }
    }

    #[test]
    fn base_url_strips_storage_suffix_and_slash() {
        assert_eq!(base_url("https://a.supabase.co/"), "https://a.supabase.co");
        assert_eq!(
            base_url("https://a.supabase.co/storage/v1/"),
            "https://a.supabase.co"
        );
    }

    #[test]
    fn object_path_uses_bucket_and_sanitised_name() {
        let cfg = config();
        let path = object_path(&cfg, &PathBuf::from("/tmp/2026-12-19_22-31-45_Elden Ring.mp4"));
        assert!(path.starts_with("/storage/v1/object/klipsy/"));
        assert!(path.ends_with(".mp4"));
        assert!(!path.contains(' '), "spacje musza byc zamienione: {path}");
    }

    #[test]
    fn public_url_matches_supabase_layout() {
        let cfg = config();
        let path = object_path(&cfg, &PathBuf::from("/tmp/klip.mp4"));
        let url = public_url(&cfg, &path);
        assert!(url.starts_with("https://demo.supabase.co/storage/v1/object/public/klipsy/"));
        let private = Config {
            upload_public: false,
            ..config()
        };
        let url = public_url(&private, &path);
        assert!(url.starts_with("https://demo.supabase.co/storage/v1/object/klipsy"));
    }

    #[test]
    fn missing_configuration_explains_itself() {
        let empty = Config::default();
        assert!(!configured(&empty));
        assert!(missing_help().contains("upload_url"));
    }

    #[test]
    fn remembers_link_in_sidecar() {
        let dir = std::env::temp_dir().join(format!("medal-share-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let clip = dir.join("klip.mp4");
        std::fs::write(&clip, b"x").unwrap();
        let sidecar = dir.join("klip.json");
        std::fs::write(&sidecar, "{\n  \"title\": \"klip\"\n}\n").unwrap();
        let shared = Shared {
            url: String::from("https://demo/link.mp4"),
            object: String::from("klipsy/klip.mp4"),
            bytes: 1,
        };
        remember_link(&clip, &shared).unwrap();
        let text = std::fs::read_to_string(&sidecar).unwrap();
        assert!(text.contains("\"share_url\": \"https://demo/link.mp4\""));
        assert!(text.trim_end().ends_with('}'));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
