//! Pictures as the AIs take them: one from an iPhone (HEIC) is turned into a JPEG by the
//! system's own reader, and one over an AI's limit is made smaller.

use std::path::{Path, PathBuf};

/// The file types of an iPhone's pictures.
pub(crate) const HEIF: [&str; 2] = ["heic", "heif"];

/// The largest file looked at, and the longest side of one made smaller: what the AIs look
/// at in full.
const MOST_BYTES: u64 = 100 * 1024 * 1024;
const SIDE: u32 = 2_048;

/// Whether `path` is a picture that only the system can read.
pub(crate) fn is_heif(path: &Path) -> bool {
    let ext = path.extension().unwrap_or_default();
    HEIF.iter().any(|e| ext.eq_ignore_ascii_case(e))
}

/// The picture at `path` with its type, at most `limit` bytes of it.
pub(crate) fn within(path: &Path, limit: u64) -> Result<(&'static str, Vec<u8>), String> {
    let name = crate::attach::file_name(&path.display().to_string());
    let said = |e: String| format!("{name}: {e}");
    let size = std::fs::metadata(path)
        .map_err(|e| said(e.to_string()))?
        .len();
    if size > MOST_BYTES {
        let most = MOST_BYTES / 1024 / 1024;
        return Err(said(format!("이미지가 {most}MB보다 큽니다")));
    }
    let picture = if is_heif(path) {
        from_heif(path).map_err(said)?
    } else {
        upright(path).map_err(said)?
    };
    // Letters on a screen stay sharp in a PNG; a photograph is far smaller as a JPEG.
    let screen = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("png"));
    smaller(&picture, limit, screen).map_err(said)
}

/// Reads a picture and turns it the way the camera was held: the note that says so is lost
/// when it is written anew.
fn upright(path: &Path) -> Result<image::DynamicImage, String> {
    use image::ImageDecoder as _;
    let read = || -> image::ImageResult<image::DynamicImage> {
        let mut from = image::ImageReader::open(path)?
            .with_guessed_format()?
            .into_decoder()?;
        let turned = from.orientation()?;
        let mut picture = image::DynamicImage::from_decoder(from)?;
        picture.apply_orientation(turned);
        Ok(picture)
    };
    read().map_err(|e| e.to_string())
}

fn smaller(
    picture: &image::DynamicImage,
    limit: u64,
    screen: bool,
) -> Result<(&'static str, Vec<u8>), String> {
    let mut side = SIDE.min(picture.width().max(picture.height()));
    loop {
        let fits = picture.width().max(picture.height()) <= side;
        let small = if fits {
            picture.clone()
        } else {
            picture.resize(side, side, image::imageops::FilterType::Triangle)
        };
        if screen && let Some(png) = as_png(&small).filter(|b| b.len() as u64 <= limit) {
            return Ok(("image/png", png));
        }
        let jpeg = as_jpeg(&small)?;
        if jpeg.len() as u64 <= limit {
            return Ok(("image/jpeg", jpeg));
        }
        side /= 2;
        if side < 64 {
            return Err("이미지를 줄이지 못했습니다".to_string());
        }
    }
}

fn as_png(picture: &image::DynamicImage) -> Option<Vec<u8>> {
    let mut out = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// On white where it is see-through: a JPEG has no such places, and they came out black.
fn as_jpeg(picture: &image::DynamicImage) -> Result<Vec<u8>, String> {
    let flat = if picture.color().has_alpha() {
        let mut flat = picture.to_rgba8();
        for p in flat.pixels_mut() {
            let a = u32::from(p[3]);
            let on_white = |c: u8| ((u32::from(c) * a + 255 * (255 - a)) / 255) as u8;
            *p = image::Rgba([on_white(p[0]), on_white(p[1]), on_white(p[2]), 255]);
        }
        image::DynamicImage::ImageRgba8(flat).into_rgb8()
    } else {
        picture.to_rgb8()
    };
    let mut out = std::io::Cursor::new(Vec::new());
    let to = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88);
    flat.write_with_encoder(to).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// A picture file the canvas can show: `path` itself, or a JPEG made of an iPhone's, kept
/// with the app's media.
pub(crate) fn shown(path: &Path) -> Result<PathBuf, String> {
    if !is_heif(path) {
        return Ok(path.to_path_buf());
    }
    let jpeg = as_jpeg(&from_heif(path)?)?;
    crate::media::save_media(&crate::media::unique_stem("photo"), "jpg", &jpeg)
}

/// What is said when the system cannot read an iPhone's picture.
const NO_READER: &str = "아이폰 사진(HEIC)을 읽을 수 없습니다 — Microsoft Store의 'HEIF 이미지 확장'과 'HEVC 비디오 확장'을 설치하거나 JPG로 저장해 넣으세요";

#[cfg(windows)]
fn from_heif(path: &Path) -> Result<image::DynamicImage, String> {
    use windows::Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode,
        ExifOrientationMode,
    };
    use windows::Storage::{FileAccessMode, StorageFile};
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let never = || false;
    macro_rules! wait {
        ($job:expr) => {
            match crate::filmsound::done!(never, until, $job) {
                Ok(Some(v)) => v,
                _ => return Err(NO_READER.to_string()),
            }
        };
    }
    let name = windows::core::HSTRING::from(path.as_os_str());
    let file = wait!(StorageFile::GetFileFromPathAsync(&name));
    let stream = wait!(file.OpenAsync(FileAccessMode::Read));
    let from = wait!(BitmapDecoder::CreateAsync(&stream));
    let as_is = BitmapTransform::new().map_err(|e| e.message())?;
    let pixels = wait!(from.GetPixelDataTransformedAsync(
        BitmapPixelFormat::Rgba8,
        BitmapAlphaMode::Ignore,
        &as_is,
        ExifOrientationMode::RespectExifOrientation,
        ColorManagementMode::ColorManageToSRgb,
    ));
    let size = || -> windows::core::Result<(u32, u32, Vec<u8>)> {
        let (w, h) = (from.OrientedPixelWidth()?, from.OrientedPixelHeight()?);
        Ok((w, h, pixels.DetachPixelData()?.to_vec()))
    };
    let (w, h, bytes) = size().map_err(|_| NO_READER.to_string())?;
    let picture = image::RgbaImage::from_raw(w, h, bytes).ok_or(NO_READER)?;
    // Nothing is see-through in it, whatever the last byte of a pixel says.
    Ok(image::DynamicImage::ImageRgb8(
        image::DynamicImage::ImageRgba8(picture).into_rgb8(),
    ))
}

/// macOS turns them with `sips`, which it comes with; Linux with `heif-convert`.
#[cfg(not(windows))]
fn from_heif(path: &Path) -> Result<image::DynamicImage, String> {
    let to = std::env::temp_dir().join(format!("{}.jpg", crate::media::unique_stem("heic")));
    let mut cmd = if cfg!(target_os = "macos") {
        let mut cmd = std::process::Command::new("/usr/bin/sips");
        cmd.args(["-s", "format", "jpeg"])
            .arg(path)
            .arg("--out")
            .arg(&to);
        cmd
    } else {
        let mut cmd = std::process::Command::new("heif-convert");
        cmd.arg(path).arg(&to);
        cmd
    };
    let ran = cmd.stdout(std::process::Stdio::null()).status();
    let picture = match ran {
        Ok(s) if s.success() => upright(&to),
        _ => Err(NO_READER.to_string()),
    };
    let _ = std::fs::remove_file(&to);
    picture
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(crate::media::unique_stem(name));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Noise: no file format makes it much smaller.
    fn noise(w: u32, h: u32) -> image::RgbImage {
        let mut x = 7u32;
        image::RgbImage::from_fn(w, h, |_, _| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            image::Rgb([(x >> 24) as u8, (x >> 16) as u8, (x >> 8) as u8])
        })
    }

    #[test]
    fn a_big_picture_is_sent_smaller() {
        let dir = folder("photo-big");
        let path = dir.join("big.png");
        noise(1_600, 1_200).save(&path).unwrap();
        assert!(std::fs::metadata(&path).unwrap().len() > 5 * 1024 * 1024);
        let input = crate::llm::ImageInput::from_file(&path).unwrap();
        assert_eq!(input.media_type, "image/jpeg");
        let sent = crate::mcpwire::decode_base64(&input.data).unwrap();
        assert!(sent.len() as u64 <= crate::llm::MAX_IMAGE_BYTES);
        let back = image::load_from_memory(&sent).unwrap();
        assert_eq!((back.width(), back.height()), (1_600, 1_200));
        // Smaller still for a smaller limit, and letters stay a PNG.
        let (kind, bytes) = within(&path, 200_000).unwrap();
        assert!(kind == "image/jpeg" && bytes.len() <= 200_000);
        let plain = dir.join("plain.png");
        image::RgbaImage::from_pixel(5_000, 100, image::Rgba([9, 9, 9, 0]))
            .save(&plain)
            .unwrap();
        let (kind, bytes) = within(&plain, 200_000).unwrap();
        assert_eq!(kind, "image/png");
        assert_eq!(image::load_from_memory(&bytes).unwrap().width(), SIDE);
        // See-through is white in a JPEG.
        let clear = image::DynamicImage::ImageRgba8(image::RgbaImage::new(8, 8));
        let white = image::load_from_memory(&as_jpeg(&clear).unwrap())
            .unwrap()
            .to_rgb8();
        assert!(white.pixels().all(|p| p.0.iter().all(|c| *c > 250)));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Taken with the phone on its side: the note that says so does not go along, so the
    /// picture itself is turned.
    #[test]
    fn a_picture_held_sideways_is_sent_upright() {
        let dir = folder("photo-turned");
        let path = dir.join("turned.jpg");
        noise(40, 20).save(&path).unwrap();
        let plain = std::fs::read(&path).unwrap();
        let size = |path: &Path| {
            let (_, bytes) = within(path, 100_000).unwrap();
            let back = image::load_from_memory(&bytes).unwrap();
            (back.width(), back.height())
        };
        assert_eq!(size(&path), (40, 20));
        // An Exif part of one entry: orientation 6, a quarter turn to the right.
        let mut exif = b"\xFF\xE1\x00\x22Exif\0\0II*\0\x08\0\0\0\x01\0".to_vec();
        exif.extend(b"\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0");
        let turned = [&plain[..2], &exif, &plain[2..]].concat();
        std::fs::write(&path, turned).unwrap();
        assert_eq!(size(&path), (20, 40));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_picture_that_is_none_says_so() {
        let dir = folder("photo-bad");
        for name in ["bad.heic", "bad.jpg"] {
            let path = dir.join(name);
            std::fs::write(&path, b"not a picture").unwrap();
            let why = within(&path, 1_000).unwrap_err();
            assert!(why.starts_with(name), "{why}");
        }
        assert!(within(&dir.join("none.heic"), 1_000).is_err());
        assert_eq!(shown(&dir.join("a.png")).unwrap(), dir.join("a.png"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// An iPhone's picture, written by Windows where it can, is read and shown.
    #[cfg(windows)]
    #[test]
    fn an_iphones_picture_is_read_where_windows_can() {
        let dir = folder("photo-heic");
        let path = dir.join("IMG_1.HEIC");
        if !write_heif(&path, 64, 48) {
            eprintln!("HEIF: this PC cannot write one, so reading one was not tried");
            std::fs::remove_dir_all(dir).unwrap();
            return;
        }
        let (kind, bytes) = within(&path, 1_000_000).expect("Windows wrote it, so it reads it");
        let back = image::load_from_memory(&bytes).unwrap().to_rgb8();
        assert_eq!((kind, back.width(), back.height()), ("image/jpeg", 64, 48));
        let p = back.get_pixel(32, 24).0;
        assert!(p[0] > 180 && p[1] < 80 && p[2] < 80, "red stays red: {p:?}");
        let kept = shown(&path).unwrap();
        assert!(crate::media::is_own_media(&kept.display().to_string()));
        std::fs::remove_file(kept).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        eprintln!("HEIF: written and read");
    }

    #[cfg(windows)]
    fn write_heif(path: &Path, w: u32, h: u32) -> bool {
        use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapEncoder, BitmapPixelFormat};
        use windows::Storage::{FileAccessMode, StorageFile};
        std::fs::write(path, b"").unwrap();
        let write = || -> windows::core::Result<()> {
            let name = windows::core::HSTRING::from(path.as_os_str());
            let file = StorageFile::GetFileFromPathAsync(&name)?.join()?;
            let stream = file.OpenAsync(FileAccessMode::ReadWrite)?.join()?;
            let to =
                BitmapEncoder::CreateAsync(BitmapEncoder::HeifEncoderId()?, &stream)?.join()?;
            let red = [220u8, 30, 30, 255].repeat((w * h) as usize);
            to.SetPixelData(
                BitmapPixelFormat::Rgba8,
                BitmapAlphaMode::Ignore,
                w,
                h,
                96.0,
                96.0,
                &red,
            )?;
            to.FlushAsync()?.join()?;
            stream.FlushAsync()?.join()?;
            Ok(())
        };
        write().is_ok() && std::fs::metadata(path).is_ok_and(|m| m.len() > 100)
    }
}
