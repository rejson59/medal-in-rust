//! Samodzielne pobranie FFmpeg (Windows) — bez `winget`, bez instalatora.
//!
//! Skąd: GitHub Releases projektu BtbN/FFmpeg-Builds (ruchome wydanie `latest`,
//! stabilne nazwy plików). Jak: WinHTTP (`crate::update`) pobiera ZIP, wbudowany
//! w Windows PowerShell (`Expand-Archive`) go rozpakowuje, a my zapisujemy
//! `ffmpeg_path` w `medal.toml`. Zero zależności i zero zewnętrznych narzędzi
//! poza tym, co jest w każdym Windows 10/11.

use std::path::{Path, PathBuf};

/// Wydanie z aktualnymi buildami (tag `latest` utrzymywany przez BtbN).
#[cfg(windows)]
const RELEASES_API: &str =
    "https://api.github.com/repos/BtbN/FFmpeg-Builds/releases/tags/latest";

/// Katalog na własne narzędzia medal (`%LOCALAPPDATA%\medal\tools`).
pub fn tools_dir() -> PathBuf {
    crate::paths::data_dir().join("tools")
}

/// Adres ZIP-a z FFmpeg dla Windows x86-64 (GPL, statyczny).
///
/// Wybieramy zasób, którego nazwa zawiera `win64-gpl.zip`, ale nie `shared`
/// (wersje współdzielone wymagają DLL-i obok).
#[cfg(windows)]
pub fn asset_url() -> Result<String, String> {
    let text = crate::update::get_text(RELEASES_API).map_err(|error| error.message())?;
    pick_asset(&text)
}

/// Wybiera właściwy plik ZIP z odpowiedzi GitHub API (czysta funkcja — testowalna).
#[cfg(windows)]
pub fn pick_asset(text: &str) -> Result<String, String> {
    let value = crate::update::json::parse(text).map_err(|error| error.to_string())?;
    let assets = value
        .get("assets")
        .and_then(|assets| assets.as_array())
        .ok_or_else(|| String::from("odpowiedź GitHub nie ma listy plików"))?;
    for asset in assets {
        let name = asset.get("name").and_then(|name| name.as_str()).unwrap_or("");
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with(".zip") || !lower.contains("win64") || !lower.contains("gpl") {
            continue;
        }
        if lower.contains("shared") || lower.contains("arm64") {
            continue;
        }
        if let Some(url) = asset
            .get("browser_download_url")
            .and_then(|url| url.as_str())
        {
            return Ok(url.to_string());
        }
    }
    Err(String::from(
        "nie znalazłem pliku ZIP z FFmpeg w wydaniu GitHub",
    ))
}

#[cfg(not(windows))]
pub fn asset_url() -> Result<String, String> {
    Err(String::from(
        "automatyczne pobieranie FFmpeg jest tylko dla Windows — użyj menedżera paczek",
    ))
}

/// FFmpeg pobrany wcześniej do `%LOCALAPPDATA%\medal\tools\ffmpeg`.
pub fn installed() -> Option<PathBuf> {
    find_ffmpeg(&tools_dir().join("ffmpeg"))
}

/// Pobiera i rozpakowuje FFmpeg, zwracając ścieżkę do `ffmpeg.exe`.
///
/// `progress` wołamy po każdym kawałku (bajty pobrane).
#[cfg(windows)]
pub fn download_and_install(
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<PathBuf, String> {
    let url = asset_url()?;
    let dir = tools_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("nie można utworzyć {}: {error}", dir.display()))?;
    let zip = dir.join("ffmpeg.zip");
    crate::update::download(&url, &zip, None, progress).map_err(|error| error.message())?;

    // Rozpakowujemy do katalogu tymczasowego i podmieniamy dopiero po
    // powodzeniu — błąd pobrania/rozpakowania nie zostawia użytkownika bez
    // działającego FFmpeg.
    let staged = dir.join("ffmpeg-new");
    let _ = std::fs::remove_dir_all(&staged);
    std::fs::create_dir_all(&staged)
        .map_err(|error| format!("nie można utworzyć {}: {error}", staged.display()))?;
    let result = (|| -> Result<PathBuf, String> {
        expand_archive(&zip, &staged)?;
        find_ffmpeg(&staged)
            .ok_or_else(|| String::from("w rozpakowanym archiwum nie ma ffmpeg.exe"))
    })();
    let exe = match result {
        Ok(exe) => exe,
        Err(error) => {
            let _ = std::fs::remove_dir_all(&staged);
            return Err(error);
        }
    };
    let _ = std::fs::remove_file(&zip);

    let unpacked = dir.join("ffmpeg");
    let backup = dir.join("ffmpeg-old");
    let _ = std::fs::remove_dir_all(&backup);
    if unpacked.exists() {
        std::fs::rename(&unpacked, &backup)
            .map_err(|error| format!("nie można odsunąć poprzedniego FFmpeg: {error}"))?;
    }
    if let Err(error) = std::fs::rename(&staged, &unpacked) {
        let _ = std::fs::rename(&backup, &unpacked);
        let _ = std::fs::remove_dir_all(&staged);
        return Err(format!("nie można zainstalować FFmpeg: {error}"));
    }
    let _ = std::fs::remove_dir_all(&backup);

    let exe = unpacked.join(exe.strip_prefix(&staged).unwrap_or(exe.as_path()));
    Ok(exe)
}

#[cfg(not(windows))]
pub fn download_and_install(
    _progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<PathBuf, String> {
    Err(String::from(
        "automatyczne pobieranie FFmpeg jest tylko dla Windows",
    ))
}

/// Rozpakowanie ZIP-a wbudowanym PowerShell-em (Windows 10/11 ma go zawsze).
#[cfg(windows)]
fn expand_archive(zip: &Path, target: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let script = format!(
        "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
        zip.display().to_string().replace('\'', "''"),
        target.display().to_string().replace('\'', "''")
    );
    let mut command = std::process::Command::new("powershell.exe");
    command.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        &script,
    ]);
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
    let output = command
        .output()
        .map_err(|error| format!("nie można uruchomić PowerShell: {error}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let short: String = err.trim().chars().take(240).collect();
        return Err(format!("rozpakowanie nie powiodło się: {short}"));
    }
    Ok(())
}

/// Szuka `ffmpeg.exe` w rozpakowanym archiwum (maks. 4 poziomy katalogów).
fn find_ffmpeg(root: &Path) -> Option<PathBuf> {
    let mut queue = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = queue.pop() {
        if depth > 4 {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                queue.push((path, depth + 1));
            } else if path
                .file_name()
                .map(|name| name.to_string_lossy().eq_ignore_ascii_case("ffmpeg.exe"))
                .unwrap_or(false)
            {
                return Some(path);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_dir_is_inside_app_data() {
        let dir = tools_dir();
        assert!(dir.ends_with("tools"));
    }

    #[cfg(windows)]
    #[test]
    fn picks_the_win64_gpl_zip() {
        let text = r#"{"assets":[
            {"name":"ffmpeg-master-latest-win64-gpl-shared.zip","browser_download_url":"https://x/shared.zip"},
            {"name":"ffmpeg-master-latest-linux64-gpl.zip","browser_download_url":"https://x/linux.zip"},
            {"name":"ffmpeg-master-latest-win64-gpl.zip","browser_download_url":"https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip"}
        ]}"#;
        let url = pick_asset(text).expect("wybór pliku");
        assert!(url.ends_with("ffmpeg-master-latest-win64-gpl.zip"), "{url}");
    }

    #[test]
    fn find_ffmpeg_looks_into_subdirectories() {
        let root = std::env::temp_dir().join(format!("medal-ffmpeg-{}", std::process::id()));
        let bin = root.join("ffmpeg-7.1-essentials_build/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let exe = bin.join("ffmpeg.exe");
        std::fs::write(&exe, b"x").unwrap();
        let found = find_ffmpeg(&root);
        assert_eq!(found.as_deref(), Some(exe.as_path()));
        let _ = std::fs::remove_dir_all(&root);
    }
}
