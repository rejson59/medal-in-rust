//! Zasoby Windows wbudowywane w `.exe` bez żadnych crate'ów.
//!
//! `rc.exe`/`windres` nie są gwarantowane na maszynie budującej, więc ten skrypt
//! sam składa plik `.res` (format MS Res) i podaje go linkerowi:
//!
//! * `RT_GROUP_ICON` + `RT_ICON`  — wielorozmiarowa ikona z `assets/medal.ico`,
//! * `RT_VERSION`                 — nazwa produktu, wersja, opis, licencja,
//! * `RT_MANIFEST`                — DPI (PerMonitorV2), long paths, asInvoker.
//!
//! Dzięki temu `.exe` ma własną ikonę (nie domyślną linkera), a Explorer pokazuje
//! normalne właściwości pliku. Działa dla targetu `*-pc-windows-msvc`; dla GNU
//! wymagałoby `windres`, więc tam tylko ostrzegamy.

use std::path::PathBuf;

const RT_ICON: u32 = 3;
const RT_GROUP_ICON: u32 = 14;
const RT_VERSION: u32 = 16;
const RT_MANIFEST: u32 = 24;
const LANG_EN_US: u16 = 0x0409;

fn main() {
    println!("cargo:rerun-if-changed=assets/medal.ico");
    println!("cargo:rerun-if-changed=build.rs");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env != "msvc" {
        println!(
            "cargo:warning=ikona i wersja w .exe wymagaja targetu windows-msvc (jest: {}); pomijam zasoby",
            target_env
        );
        return;
    }

    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."));
    let out_dir = std::env::var("OUT_DIR").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."));
    let icon_path = manifest_dir.join("assets").join("medal.ico");
    let icon = match std::fs::read(&icon_path) {
        Ok(bytes) => bytes,
        Err(e) => {
            println!(
                "cargo:warning=nie moge odczytac {} ({}) — .exe bedzie bez wlasnej ikony",
                icon_path.display(),
                e
            );
            return;
        }
    };
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| String::from("0.0.0"));

    let images = match parse_ico(&icon) {
        Some(images) => images,
        None => {
            println!("cargo:warning=assets/medal.ico jest niepoprawne — pomijam ikone");
            Vec::new()
        }
    };

    let mut resources: Vec<(u32, u32, u16, Vec<u8>)> = Vec::new();
    // Ikony: kazdy obraz osobno (ID 1..N), potem grupa, ktora je spina.
    // Flagi pamieci jak w rc.exe: ikony MOVEABLE|PURE|DISCARDABLE, reszta MOVEABLE|PURE.
    const FLAGS_ICON: u16 = 0x0030 | 0x1000;
    const FLAGS_DATA: u16 = 0x0030;
    for (index, image) in images.iter().enumerate() {
        resources.push((RT_ICON, index as u32 + 1, FLAGS_ICON, image.data.clone()));
    }
    if !images.is_empty() {
        resources.push((RT_GROUP_ICON, 1, FLAGS_ICON, group_icon(&images)));
    }
    resources.push((RT_VERSION, 1, FLAGS_DATA, version_info(&version)));
    resources.push((RT_MANIFEST, 1, FLAGS_DATA, manifest(&version).into_bytes()));

    let res = build_res(&resources);
    let res_path = out_dir.join("medal-resources.res");
    if let Err(e) = std::fs::write(&res_path, &res) {
        println!("cargo:warning=nie moge zapisac {:?}: {}", res_path, e);
        return;
    }
    println!("cargo:rustc-link-arg={}", res_path.display());
    println!(
        "cargo:warning=zasoby .exe: {} ikon + wersja {} + manifest ({} B)",
        images.len(),
        version,
        res.len()
    );
}

struct IconImage {
    width: u8,
    height: u8,
    colours: u8,
    planes: u16,
    bits: u16,
    data: Vec<u8>,
}

/// Czyta ICO (format z PNG w środku — taki generuje `tools/make_icon.py`).
fn parse_ico(bytes: &[u8]) -> Option<Vec<IconImage>> {
    if bytes.len() < 6 {
        return None;
    }
    let reserved = read_u16(bytes, 0)?;
    let kind = read_u16(bytes, 2)?;
    let count = read_u16(bytes, 4)? as usize;
    if reserved != 0 || kind != 1 || count == 0 || bytes.len() < 6 + 16 * count {
        return None;
    }
    let mut images = Vec::with_capacity(count);
    for index in 0..count {
        let base = 6 + 16 * index;
        let width = bytes[base];
        let height = bytes[base + 1];
        let colours = bytes[base + 2];
        let planes = read_u16(bytes, base + 4)?;
        let bits = read_u16(bytes, base + 6)?;
        let size = read_u32(bytes, base + 8)? as usize;
        let offset = read_u32(bytes, base + 12)? as usize;
        if size == 0 || offset + size > bytes.len() {
            return None;
        }
        images.push(IconImage {
            width,
            height,
            colours,
            planes,
            bits,
            data: bytes[offset..offset + size].to_vec(),
        });
    }
    Some(images)
}

/// GRPICONDIR: 6 bajtów nagłówka + 14 bajtów na obraz (bez danych).
fn group_icon(images: &[IconImage]) -> Vec<u8> {
    let mut out = Vec::with_capacity(6 + 14 * images.len());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    for (index, image) in images.iter().enumerate() {
        out.push(image.width);
        out.push(image.height);
        out.push(image.colours);
        out.push(0);
        out.extend_from_slice(&image.planes.to_le_bytes());
        out.extend_from_slice(&image.bits.to_le_bytes());
        out.extend_from_slice(&(image.data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(index as u16 + 1).to_le_bytes());
    }
    out
}

fn manifest(version: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="medal.desktop" version="{version}.0" processorArchitecture="*"/>
  <description>medal — klipy z gier</description>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
</assembly>
"#
    )
}

/// VS_VERSIONINFO (UTF-16, wszystkie `wLength` liczone dokładnie z paddingiem).
fn version_info(version: &str) -> Vec<u8> {
    let parts: Vec<u64> = version
        .split('.')
        .map(|part| part.parse::<u64>().unwrap_or(0))
        .collect();
    let ms = (parts.first().copied().unwrap_or(0) & 0xFFFF) << 16
        | (parts.get(1).copied().unwrap_or(0) & 0xFFFF);
    let ls = (parts.get(2).copied().unwrap_or(0) & 0xFFFF) << 16
        | (parts.get(3).copied().unwrap_or(0) & 0xFFFF);
    let file_version = format!("{}.{}.{}.{}", parts.first().copied().unwrap_or(0), parts.get(1).copied().unwrap_or(0), parts.get(2).copied().unwrap_or(0), parts.get(3).copied().unwrap_or(0));

    // VS_FIXEDFILEINFO: 13 DWORD-ów, sygnatura 0xFEEF04BD.
    let mut fixed = Vec::with_capacity(52);
    for value in [
        0xFEEF04BDu32,
        0x0001_0000,
        ms as u32,
        ls as u32,
        ms as u32,
        ls as u32,
        0x3F,      // VOS_NT_WINDOWS32
        0x0004_0000, // VFT_APP
        0, 0, 0, 0, 0,
    ] {
        fixed.extend_from_slice(&value.to_le_bytes());
    }

    let strings: Vec<(&str, String)> = vec![
        ("CompanyName", String::from("medal-in-rust")),
        ("FileDescription", String::from("medal — klipy z gier")),
        ("FileVersion", file_version.clone()),
        ("InternalName", String::from("medal")),
        ("LegalCopyright", String::from("MIT License")),
        ("OriginalFilename", String::from("medal-desktop.exe")),
        ("ProductName", String::from("medal")),
        ("ProductVersion", version.to_string()),
    ];
    let mut table_children = Vec::new();
    for (key, value) in &strings {
        table_children.push(block(
            key,
            1,
            Some(&utf16_with_nul(value)),
            &[],
        ));
    }
    let table = block("040904B0", 1, None, &table_children);
    let string_info = block("StringFileInfo", 1, None, &[table]);

    let mut translation = Vec::new();
    translation.extend_from_slice(&LANG_EN_US.to_le_bytes());
    translation.extend_from_slice(&0x04B0u16.to_le_bytes()); // Unicode codepage
    let translation_block = block("Translation", 0, Some(&translation), &[]);
    let var_info = block("VarFileInfo", 1, None, &[translation_block]);

    block(
        "VS_VERSION_INFO",
        0,
        Some(&fixed),
        &[string_info, var_info],
    )
}

/// Blok VS_VERSIONINFO: nagłówek + klucz UTF-16 + wartość + dzieci, z paddingiem.
fn block(key: &str, value_type: u16, value: Option<&[u8]>, children: &[Vec<u8>]) -> Vec<u8> {
    let key_utf16: Vec<u8> = key
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    let value_len = match value {
        Some(bytes) if value_type == 1 => bytes.len() / 2, // znaki (z terminatorem)
        Some(bytes) => bytes.len(),
        None => 0,
    };
    let header_len = 6 + key_utf16.len();
    let header_padded = align4(header_len);
    let value_padded = value.map(|bytes| align4(bytes.len())).unwrap_or(0);
    let children_len: usize = children.iter().map(|child| align4(child.len())).sum();
    let total = header_padded + value_padded + children_len;

    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&(total as u16).to_le_bytes());
    out.extend_from_slice(&(value_len as u16).to_le_bytes());
    out.extend_from_slice(&value_type.to_le_bytes());
    out.extend_from_slice(&key_utf16);
    out.resize(header_padded, 0);
    if let Some(bytes) = value {
        out.extend_from_slice(bytes);
        out.resize(header_padded + value_padded, 0);
    }
    for child in children {
        out.extend_from_slice(child);
        let target = align4(out.len());
        out.resize(target, 0);
    }
    out
}

fn utf16_with_nul(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(|unit| unit.to_le_bytes())
        .collect()
}

fn align4(value: usize) -> usize {
    (value + 3) & !3
}

/// Plik `.res` (format MS Res) — tak jak pisze go `rc.exe`/`llvm-rc`:
///
/// ```text
/// DWORD DataSize
/// DWORD HeaderSize            // od początku nagłówka do danych (tu: 0x20)
/// WORD  0xFFFF, WORD type     // identyfikator liczbowy = 0xFFFF + ordinal
/// WORD  0xFFFF, WORD name     // (napis byłby kodowany jako UTF-16)
/// <pad do 4>
/// DWORD DataVersion
/// WORD  MemoryFlags
/// WORD  LanguageId
/// DWORD Version
/// DWORD Characteristics
/// <dane>
/// <pad do 4>
/// ```
fn build_res(resources: &[(u32, u32, u16, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    // Plik .res zaczyna sie od 32-bajtowego wstepu („magic” + pusty wpis),
    // ktory czytniki (link.exe, llvm-rc, windres) po prostu pomijaja.
    // Bez niego linker uznaje plik za uszkodzony (LNK1136).
    out.extend_from_slice(&0u32.to_le_bytes()); // DataSize = 0
    out.extend_from_slice(&0x20u32.to_le_bytes()); // HeaderSize = 0x20
    out.extend_from_slice(&0xFFFFu16.to_le_bytes()); // typ: ordinal 0
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes()); // nazwa: ordinal 0
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&[0u8; 16]); // pusty wpis (suffix + rezerwa)
    debug_assert_eq!(out.len(), 32);
    for (kind, name, flags, data) in resources {
        let header_start = out.len();
        out.extend_from_slice(&(data.len() as u32).to_le_bytes()); // DataSize
        out.extend_from_slice(&0x20u32.to_le_bytes()); // HeaderSize
        out.extend_from_slice(&0xFFFFu16.to_le_bytes()); // typ: ordinal
        out.extend_from_slice(&(*kind as u16).to_le_bytes());
        out.extend_from_slice(&0xFFFFu16.to_le_bytes()); // nazwa: ordinal
        out.extend_from_slice(&(*name as u16).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
        out.extend_from_slice(&flags.to_le_bytes()); // MemoryFlags
        out.extend_from_slice(&LANG_EN_US.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // Version
        out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
        debug_assert_eq!(
            out.len() - header_start,
            32,
            "naglowek .res musi miec dokladnie 32 B"
        );
        out.extend_from_slice(data);
        let padded = align4(out.len());
        out.resize(padded, 0);
    }
    out
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}
