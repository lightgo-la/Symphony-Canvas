//! The canvas saved as a picture (12-20): what is on the canvas as the person sees it, or the
//! whole canvas fitted into view first. The window's own picture is taken in a frame drawn
//! without the canvas's overlays (zoom bar, minimap, tips, the note's font bar) and cut to
//! the canvas, so the file holds the cards, links, notes, tables and pictures exactly as
//! drawn, at the screen's resolution.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use eframe::egui;

use crate::i18n::t;
use crate::state::App;

/// Frames to wait for the window's picture before saying it did not come (a minimized
/// window is not drawn, so it never comes).
const SHOT_WAIT_FRAMES: u16 = 180;

/// How long the canvas's own pictures may take to load before it is taken without them.
const PICTURES_WAIT: Duration = Duration::from_secs(15);

/// A picture of the canvas on its way to a file.
pub(crate) struct CanvasShot {
    path: PathBuf,
    asked: std::time::Instant,
    /// Frames to wait before the picture is taken: the view fitted to the whole canvas is
    /// laid out again first.
    wait: u8,
    /// The window's picture once asked for: the painter sends it after the frame is drawn.
    pixels: Option<mpsc::Receiver<Arc<egui::ColorImage>>>,
    /// Where the canvas was on screen (points), and the screen's pixels per point, in the
    /// frame the picture is of.
    rect: egui::Rect,
    ppp: f32,
    /// The view to go back to after a picture of the whole canvas.
    back: Option<([f32; 2], f32)>,
    /// Frames since it was asked for.
    waited: u16,
}

impl App {
    /// Starts a picture of the canvas for the file `path`: the view as it is, or (`whole`)
    /// fitted to everything on the canvas first.
    pub(crate) fn shoot_canvas(&mut self, path: &Path, whole: bool) {
        let lang = self.config.lang;
        if self.canvas_shot.is_some() || self.canvas_save.is_some() {
            self.status = t(lang, "캔버스 이미지를 이미 저장하는 중입니다.").to_string();
            return;
        }
        let empty = self.nodes.is_empty() && self.notes.is_empty() && self.groups.is_empty();
        let back = (whole && !empty).then_some((self.canvas, self.zoom));
        if back.is_some() {
            self.fit_view();
        }
        self.canvas_shot = Some(CanvasShot {
            path: path.to_path_buf(),
            asked: std::time::Instant::now(),
            wait: if back.is_some() { 2 } else { 0 },
            pixels: None,
            rect: egui::Rect::NOTHING,
            ppp: 1.0,
            back,
            waited: 0,
        });
        self.status = t(lang, "캔버스를 찍는 중…").to_string();
    }

    /// Once a frame, before anything is drawn: whether this frame may be the one pictured.
    /// Its overlays are left out (`shooting`) from the frame the picture is asked for until
    /// it comes: eframe reads the window after drawing the frame *after* the one that asked.
    pub(crate) fn canvas_shot_begin(&mut self, ctx: &egui::Context) {
        self.shooting = false;
        let Some(shot) = self.canvas_shot.as_mut() else {
            return;
        };
        if shot.wait > 0 {
            shot.wait -= 1;
            ctx.request_repaint();
            return;
        }
        // The canvas's own pictures first: with the view fitted to everything, the ones that
        // were out of it until now were still being read, and left blank in the file.
        if shot.pixels.is_none()
            && shot.asked.elapsed() < PICTURES_WAIT
            && (self.note_textures.waiting(ctx) || self.node_textures.waiting(ctx))
        {
            ctx.request_repaint_after(Duration::from_millis(16));
            return;
        }
        self.shooting = true;
    }

    /// Once a frame, after everything is drawn: asks for the picture of the frame drawn
    /// without overlays, and saves the canvas from it once it comes.
    pub(crate) fn canvas_shot_end(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        if let Some(rx) = &self.canvas_save {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(50));
                }
                done => {
                    self.canvas_save = None;
                    self.status = match done {
                        Ok(Ok((name, [w, h]))) => {
                            t(lang, "캔버스 이미지를 저장했습니다: {name} ({w}×{h})")
                                .replace("{name}", &name)
                                .replace("{w}", &w.to_string())
                                .replace("{h}", &h.to_string())
                        }
                        Ok(Err(e)) => t(lang, "캔버스 이미지 저장 실패: {e}").replace("{e}", &e),
                        Err(_) => t(lang, "캔버스 이미지 저장 실패: {e}").replace("{e}", "?"),
                    };
                }
            }
        }
        let Some(shot) = self.canvas_shot.as_mut() else {
            return;
        };
        if !self.shooting {
            return;
        }
        self.shooting = false;
        if shot.pixels.is_none() {
            let Some(c) = self.central_rect else {
                self.end_canvas_shot();
                self.status = t(lang, "캔버스가 보이지 않아 찍을 수 없습니다.").to_string();
                return;
            };
            shot.rect = egui::Rect::from_min_max(egui::pos2(c[0], c[1]), egui::pos2(c[2], c[3]));
            shot.ppp = ctx.pixels_per_point();
            let (tx, rx) = mpsc::channel();
            let repaint = ctx.clone();
            ctx.request_screenshot(move |image| {
                let _ = tx.send(image);
                repaint.request_repaint();
            });
            shot.pixels = Some(rx);
            ctx.request_repaint();
            return;
        }
        let Some(rx) = &shot.pixels else {
            return;
        };
        let image = match rx.try_recv() {
            Ok(image) => image,
            Err(mpsc::TryRecvError::Empty) if shot.waited < SHOT_WAIT_FRAMES => {
                // This frame may be the one pictured: where the canvas is in it.
                if let Some(c) = self.central_rect {
                    shot.rect =
                        egui::Rect::from_min_max(egui::pos2(c[0], c[1]), egui::pos2(c[2], c[3]));
                    shot.ppp = ctx.pixels_per_point();
                }
                shot.waited += 1;
                ctx.request_repaint_after(Duration::from_millis(16));
                return;
            }
            Err(_) => {
                self.end_canvas_shot();
                self.status = t(
                    lang,
                    "캔버스를 찍지 못했습니다. 창을 최소화하지 않은 채로 다시 해 보세요.",
                )
                .to_string();
                return;
            }
        };
        let (path, rect, ppp) = (shot.path.clone(), shot.rect, shot.ppp);
        self.end_canvas_shot();
        let (tx, rx) = mpsc::channel();
        crate::aside::spawn("canvas-picture", move || {
            let saved = canvas_part(&image, rect, ppp)
                .ok_or_else(|| "empty".to_string())
                .and_then(|part| write_picture(&part, &path))
                .map(|size| {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    (name, size)
                });
            let _ = tx.send(saved);
        });
        self.canvas_save = Some(rx);
        self.status = t(lang, "캔버스 이미지를 저장하는 중…").to_string();
    }

    /// The picture is taken or given up: the view fitted for it goes back to the person's.
    fn end_canvas_shot(&mut self) {
        if let Some(shot) = self.canvas_shot.take()
            && let Some((canvas, zoom)) = shot.back
        {
            self.canvas = canvas;
            self.zoom = zoom;
        }
        self.shooting = false;
    }
}

/// The canvas's part of the window's picture: `rect` in points, cut at whole pixels within
/// the picture. None when nothing of it is in the picture.
pub(crate) fn canvas_part(
    image: &egui::ColorImage,
    rect: egui::Rect,
    ppp: f32,
) -> Option<egui::ColorImage> {
    let [w, h] = image.size;
    let px = |v: f32, max: usize| ((v * ppp).round().max(0.0) as usize).min(max);
    let (x0, x1) = (px(rect.min.x, w), px(rect.max.x, w));
    let (y0, y1) = (px(rect.min.y, h), px(rect.max.y, h));
    if !ppp.is_finite() || x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some(image.region_by_pixels([x0, y0], [x1 - x0, y1 - y0]))
}

/// Writes the picture as the file's extension says (JPEG for .jpg/.jpeg, else PNG), whole
/// in memory first: a failure leaves the file that was there. Its size in pixels.
pub(crate) fn write_picture(image: &egui::ColorImage, path: &Path) -> Result<[u32; 2], String> {
    let [w, h] = image.size.map(|v| v as u32);
    let mut rgb = Vec::with_capacity(image.pixels.len() * 3);
    for c in &image.pixels {
        // The window is opaque: what shows is the color itself.
        let [r, g, b, _] = c.to_srgba_unmultiplied();
        rgb.extend_from_slice(&[r, g, b]);
    }
    let picture = image::RgbImage::from_raw(w, h, rgb).ok_or_else(|| "size".to_string())?;
    let jpeg = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"));
    let format = if jpeg {
        image::ImageFormat::Jpeg
    } else {
        image::ImageFormat::Png
    };
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut bytes, format)
        .map_err(|e| e.to_string())?;
    crate::knowledge::write_atomic(path, &bytes.into_inner())?;
    Ok([w, h])
}

/// The file a picture goes to: a name typed without .png (or with a kind of file that is
/// not a picture) gets .png, so it opens as a picture.
pub(crate) fn picture_path(path: &Path) -> PathBuf {
    let known = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["png", "jpg", "jpeg"].contains(&e.to_ascii_lowercase().as_str()));
    if known {
        path.to_path_buf()
    } else {
        let mut name = path.as_os_str().to_owned();
        name.push(".png");
        PathBuf::from(name)
    }
}

/// The file name offered: the canvas's, with the time, so pictures do not replace each other.
pub(crate) fn suggested_name(doc_path: &str) -> String {
    let stem = Path::new(doc_path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "symphony-canvas".to_string());
    format!("{stem}-{}.png", chrono::Local::now().format("%Y%m%d-%H%M"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_canvas_is_cut_at_whole_pixels_within_the_picture() {
        let mut image = egui::ColorImage::filled([200, 100], egui::Color32::RED);
        // The canvas in points at 1.5 pixels per point: x 20..100, y 10..60.
        for y in 15..90 {
            for x in 30..150 {
                image.pixels[y * 200 + x] = egui::Color32::BLUE;
            }
        }
        let rect = egui::Rect::from_min_max(egui::pos2(20.0, 10.0), egui::pos2(100.0, 60.0));
        let part = canvas_part(&image, rect, 1.5).unwrap();
        assert_eq!(part.size, [120, 75]);
        assert!(part.pixels.iter().all(|c| *c == egui::Color32::BLUE));
        // Past the picture's edge: cut at it, no panic.
        let wide = egui::Rect::from_min_max(egui::pos2(-10.0, 50.0), egui::pos2(500.0, 500.0));
        assert_eq!(canvas_part(&image, wide, 1.0).unwrap().size, [200, 50]);
        assert!(canvas_part(&image, egui::Rect::NOTHING, 1.0).is_none());
        assert!(canvas_part(&image, rect, f32::NAN).is_none());
    }

    #[test]
    fn a_picture_is_written_as_its_extension_says() {
        let dir = crate::store::TestDir::new("canvas-shot");
        let image = egui::ColorImage::filled([30, 20], egui::Color32::from_rgb(10, 200, 30));
        let png = dir.path().join("a.png");
        assert_eq!(write_picture(&image, &png).unwrap(), [30, 20]);
        let back = image::open(&png).unwrap().to_rgb8();
        assert_eq!(back.dimensions(), (30, 20));
        assert_eq!(back.get_pixel(3, 3).0, [10, 200, 30]);
        let jpg = dir.path().join("b.JPG");
        write_picture(&image, &jpg).unwrap();
        assert_eq!(
            image::ImageFormat::from_path(&jpg).unwrap(),
            image::ImageFormat::Jpeg
        );
        assert_eq!(&std::fs::read(&jpg).unwrap()[..2], &[0xFF, 0xD8]);
        // A folder that is not there: an error, nothing written.
        assert!(write_picture(&image, &dir.path().join("no/such/c.png")).is_err());
    }

    #[test]
    fn a_picture_file_gets_a_picture_extension() {
        let p = |s: &str| picture_path(Path::new(s));
        assert_eq!(p(r"C:\a\회의"), PathBuf::from(r"C:\a\회의.png"));
        assert_eq!(p(r"C:\a\b.PNG"), PathBuf::from(r"C:\a\b.PNG"));
        assert_eq!(p(r"C:\a\b.jpeg"), PathBuf::from(r"C:\a\b.jpeg"));
        assert_eq!(p(r"C:\a\v1.2"), PathBuf::from(r"C:\a\v1.2.png"));
        assert_eq!(p(r"C:\a\b.txt"), PathBuf::from(r"C:\a\b.txt.png"));
    }

    #[test]
    fn the_offered_name_is_the_canvas_and_the_time() {
        // The app's own kind of path: a Windows one has no folders on macOS or Linux.
        let doc = std::path::Path::new("work").join("분기 보고.json");
        let name = suggested_name(doc.to_str().unwrap());
        assert!(
            name.starts_with("분기 보고-") && name.ends_with(".png"),
            "{name}"
        );
        assert!(suggested_name("").starts_with("symphony-canvas-"));
    }
}
