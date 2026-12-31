//! Pictures placed on the canvas. The app keeps its own copy of each, named by its content,
//! so a picture stays when the file it came from is moved or deleted, and the same picture
//! added twice is kept once.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use eframe::egui;
use sha2::{Digest, Sha256};

/// Largest picture file taken.
pub(crate) const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// Why a picture was not kept.
#[derive(Debug, PartialEq)]
pub(crate) enum KeepError {
    TooBig,
    NotPicture,
    /// Wider or taller than any canvas picture decodes (`nodeimage::MAX_SIDE`).
    TooLarge,
    /// Reading the file or writing the copy failed (the system's message).
    Io(String),
}

impl KeepError {
    /// What the status bar says.
    pub(crate) fn message(&self, lang: crate::i18n::Lang) -> String {
        use crate::i18n::t;
        let why = match self {
            Self::TooBig => t(lang, "파일이 너무 큽니다 (64MB까지)").to_string(),
            Self::NotPicture => t(lang, "그림 파일이 아닙니다 (PNG·JPG·GIF·WebP·BMP)").to_string(),
            Self::TooLarge => t(lang, "그림이 너무 큽니다 (한 변 16,384px까지)").to_string(),
            Self::Io(e) => crate::i18n::translated(lang, e),
        };
        t(lang, "이미지를 넣지 못했습니다: {e}").replace("{e}", &why)
    }
}

/// A kept picture: the copy and its size in pixels.
#[derive(Debug)]
pub(crate) struct Kept {
    pub(crate) path: PathBuf,
    pub(crate) w: u32,
    pub(crate) h: u32,
}

/// The copies' folder, next to the save file. Not %TEMP%: files there get cleared.
pub(crate) fn images_dir() -> Option<PathBuf> {
    crate::store::store_path()?
        .parent()
        .map(|d| d.join("canvas-images"))
}

/// Copies a picture file in.
pub(crate) fn keep_file(src: &Path) -> Result<Kept, KeepError> {
    let io = |e: std::io::Error| KeepError::Io(e.to_string());
    if crate::photo::is_heif(src) {
        let jpeg = crate::photo::shown(src).map_err(KeepError::Io)?;
        let kept = std::fs::read(&jpeg).map_err(io);
        let _ = std::fs::remove_file(&jpeg);
        return keep_bytes(&kept?);
    }
    let len = std::fs::metadata(src).map_err(io)?.len();
    if len > MAX_BYTES {
        return Err(KeepError::TooBig);
    }
    let bytes = std::fs::read(src).map_err(io)?;
    keep_bytes(&bytes)
}

/// Keeps pasted pixels (a screenshot) as a PNG.
pub(crate) fn keep_pixels(img: &egui::ColorImage) -> Result<Kept, KeepError> {
    let [w, h] = img.size;
    let mut raw = Vec::with_capacity(w * h * 4);
    for c in &img.pixels {
        raw.extend_from_slice(&c.to_srgba_unmultiplied());
    }
    let (Ok(w), Ok(h)) = (u32::try_from(w), u32::try_from(h)) else {
        return Err(KeepError::TooLarge);
    };
    let rgba = image::RgbaImage::from_raw(w, h, raw).ok_or(KeepError::NotPicture)?;
    let mut png = Vec::new();
    // Fast: a full-screen capture is encoded while the person waits.
    let encoder = image::codecs::png::PngEncoder::new_with_quality(
        &mut png,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Adaptive,
    );
    rgba.write_with_encoder(encoder)
        .map_err(|e| KeepError::Io(e.to_string()))?;
    keep_bytes(&png)
}

/// Keeps picture bytes under the name of their content.
pub(crate) fn keep_bytes(bytes: &[u8]) -> Result<Kept, KeepError> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err(KeepError::TooBig);
    }
    let reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| KeepError::NotPicture)?;
    let ext = match reader.format() {
        Some(image::ImageFormat::Png) => "png",
        Some(image::ImageFormat::Jpeg) => "jpg",
        Some(image::ImageFormat::Gif) => "gif",
        Some(image::ImageFormat::WebP) => "webp",
        Some(image::ImageFormat::Bmp) => "bmp",
        _ => return Err(KeepError::NotPicture),
    };
    // The header only: a crafted one can claim any size, and the size decides what follows.
    let (w, h) = reader
        .into_dimensions()
        .map_err(|_| KeepError::NotPicture)?;
    if w == 0 || h == 0 {
        return Err(KeepError::NotPicture);
    }
    let max = crate::nodeimage::MAX_SIDE;
    if w > max || h > max {
        return Err(KeepError::TooLarge);
    }
    let digest = Sha256::digest(bytes);
    let name: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
    let dir = images_dir().ok_or_else(|| KeepError::Io("no app folder".to_string()))?;
    let io = |e: std::io::Error| KeepError::Io(e.to_string());
    std::fs::create_dir_all(&dir).map_err(io)?;
    let path = dir.join(format!("{name}.{ext}"));
    if !path.is_file() {
        // Whole or not at all: a half-written copy would sit under the right name for good.
        let tmp = dir.join(format!(
            "{name}.{}.{}.part",
            std::process::id(),
            crate::media::unique_stem("p")
        ));
        std::fs::write(&tmp, bytes).map_err(io)?;
        if let Err(e) = std::fs::rename(&tmp, &path) {
            let _ = std::fs::remove_file(&tmp);
            // Another add of the same picture got there first: the same bytes.
            if !path.is_file() {
                return Err(io(e));
            }
        }
    }
    Ok(Kept { path, w, h })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_bytes(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([200, 30, 30, 255]));
        let mut out = Vec::new();
        img.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    #[test]
    fn a_picture_is_kept_once_under_its_content() {
        let bytes = png_bytes(40, 20);
        let a = keep_bytes(&bytes).unwrap();
        let b = keep_bytes(&bytes).unwrap();
        assert_eq!(a.path, b.path, "the same picture is one copy");
        assert_eq!((a.w, a.h), (40, 20));
        assert_eq!(std::fs::read(&a.path).unwrap(), bytes);
        assert!(a.path.starts_with(images_dir().unwrap()));
        assert_eq!(a.path.extension().unwrap(), "png");
        let other = keep_bytes(&png_bytes(41, 20)).unwrap();
        assert_ne!(other.path, a.path);
        // No half-written copies of these pictures left behind (other tests write theirs
        // into the same folder at the same time).
        let stems: Vec<String> = [&a.path, &other.path]
            .iter()
            .map(|p| p.file_stem().unwrap().to_string_lossy().into_owned())
            .collect();
        let parts = std::fs::read_dir(images_dir().unwrap())
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".part") && stems.iter().any(|s| n.starts_with(s.as_str())))
            .count();
        assert_eq!(parts, 0);
    }

    #[test]
    fn the_copy_outlives_the_file_it_came_from() {
        let src = std::env::temp_dir().join(format!(
            "pc_canvasimg_{}.png",
            crate::media::unique_stem("t")
        ));
        std::fs::write(&src, png_bytes(8, 8)).unwrap();
        let kept = keep_file(&src).unwrap();
        std::fs::remove_file(&src).unwrap();
        assert!(kept.path.is_file());
        assert!(crate::nodeimage::read(&kept.path.display().to_string()).is_some());
    }

    #[test]
    fn what_is_not_a_picture_is_refused() {
        assert_eq!(
            keep_bytes(b"just some text").unwrap_err(),
            KeepError::NotPicture
        );
        assert_eq!(keep_bytes(&[]).unwrap_err(), KeepError::NotPicture);
        // A PNG header claiming a side past the limit is refused before decoding.
        let mut huge = png_bytes(1, 1);
        // IHDR width (bytes 16..20, big-endian).
        huge[16..20].copy_from_slice(&(crate::nodeimage::MAX_SIDE + 1).to_be_bytes());
        // With its checksum fixed, so it is the size that is refused.
        let crc = crc32(&huge[12..29]);
        huge[29..33].copy_from_slice(&crc.to_be_bytes());
        assert_eq!(keep_bytes(&huge).unwrap_err(), KeepError::TooLarge);
        let missing = std::env::temp_dir().join("pc_canvasimg_missing_file.png");
        assert!(matches!(keep_file(&missing), Err(KeepError::Io(_))));
    }

    #[test]
    fn pasted_pixels_become_a_png() {
        let img = egui::ColorImage::new([3, 2], vec![egui::Color32::from_rgb(1, 2, 3); 6]);
        let kept = keep_pixels(&img).unwrap();
        assert_eq!((kept.w, kept.h), (3, 2));
        let back = crate::nodeimage::read(&kept.path.display().to_string())
            .unwrap()
            .to_rgba8();
        assert_eq!(back.get_pixel(0, 0).0, [1, 2, 3, 255]);
    }
}
