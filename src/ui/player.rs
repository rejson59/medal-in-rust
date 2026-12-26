//! Odtwarzanie klipu w oknie: klatki RGB24 z FFmpeg, bez crate'ów i bez
//! zewnętrznego odtwarzacza.
//!
//! Wątek tła dekoduje klip z `-re` (tempem rzeczywistym), w stałym rozmiarze
//! 480×270 (listwy przy innych proporcjach), i wysyła gotowe klatki przez Bus.
//! Okno rysuje ostatnią klatkę `StretchBlt` z DIB-a — koszt jednej klatki
//! to kopiowanie ~390 KiB, więc interfejs pozostaje płynny.

use std::path::{Path, PathBuf};

/// Rozmiar dekodowanej klatki (16:9).
pub const FRAME_W: i32 = 480;
pub const FRAME_H: i32 = 270;
/// Liczba klatek na sekundę podglądu (złoty środek: płynność vs CPU).
pub const FPS: u32 = 20;
/// Liczba bajtów jednej klatki RGB24.
pub const FRAME_BYTES: usize = (FRAME_W as usize) * (FRAME_H as usize) * 3;

#[derive(Clone, Debug)]
pub struct Frame {
    pub width: i32,
    pub height: i32,
    pub rgb: Vec<u8>,
}

/// Argumenty FFmpeg dla strumienia klatek od `from` sekund.
/// Czysta funkcja, żeby test jednostkowy pilnował poprawnego filtra i rozmiaru.
pub fn decode_args(path: &Path, from: f64) -> Vec<String> {
    let vf = format!(
        "fps={},scale={}:{}:force_original_aspect_ratio=decrease,pad={}:{}:(ow-iw)/2:(oh-ih)/2",
        FPS, FRAME_W, FRAME_H, FRAME_W, FRAME_H
    );
    vec![
        "-hide_banner".into(),
        "-v".into(),
        "error".into(),
        "-nostdin".into(),
        "-re".into(),
        "-ss".into(),
        format!("{:.3}", from.max(0.0)),
        "-i".into(),
        path.to_string_lossy().into_owned(),
        "-an".into(),
        "-vf".into(),
        vf,
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "rgb24".into(),
        "pipe:1".into(),
    ]
}

/// Czy zdarzenie odtwarzacza dotyczy bieżącego klipu i bieżącej sesji odtwarzania.
pub fn is_current(
    generation: u64,
    path: &Path,
    current_generation: u64,
    current_path: Option<&PathBuf>,
) -> bool {
    generation == current_generation && current_path.map(|p| p == path).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_args_seek_and_fixed_frame_size() {
        let args = decode_args(Path::new("C:/klipy/ace.mp4"), 4.5);
        assert!(args.windows(2).any(|w| w == ["-ss", "4.500"]));
        assert!(args.windows(2).any(|w| w == ["-re", "-ss"]));
        assert!(args.windows(2).any(|w| w[0] == "-i" && w[1] == "C:/klipy/ace.mp4"));
        let vf = args
            .windows(2)
            .find(|w| w[0] == "-vf")
            .map(|w| w[1].as_str())
            .unwrap();
        assert!(vf.contains("fps=20"));
        assert!(vf.contains(&format!("scale={}:{}", FRAME_W, FRAME_H)));
        assert!(vf.contains(&format!("pad={}:{}", FRAME_W, FRAME_H)));
        assert!(args.windows(2).any(|w| w == ["-pix_fmt", "rgb24"]));
        assert_eq!(args.last().map(String::as_str), Some("pipe:1"));
        assert_eq!(FRAME_BYTES, 388_800);
    }

    #[test]
    fn stale_frames_are_ignored() {
        let path = PathBuf::from("a.mp4");
        assert!(is_current(2, &path, 2, Some(&path)));
        assert!(!is_current(1, &path, 2, Some(&path)));
        assert!(!is_current(2, &path, 2, None));
    }
}
