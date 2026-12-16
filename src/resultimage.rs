//! The results as one picture (PNG): every node's title and answer laid out on a page.
//!
//! Drawn with fonts of its own, away from the window's: a long answer at this size would
//! fill the window's glyph atlas, and the work runs on a thread.
use std::sync::Arc;

use eframe::egui::{
    Color32, FontFamily, FontId, Galley, Pos2, Rect, Vec2,
    epaint::text::{Fonts, FontsView, LayoutJob, TextFormat, TextOptions},
    pos2, vec2,
};
use image::{Rgba, RgbaImage};

use crate::cards::{Outcome, outcome};
use crate::filegen::{Block, blocks, plain, runs};
use crate::i18n::Lang;
use crate::node::PromptNode;

const WIDTH: f32 = 1200.0;
const MARGIN: f32 = 64.0;
const BODY: f32 = 26.0;
/// The tallest picture: viewers and sites refuse much taller ones.
const MAX_HEIGHT: f32 = 16_000.0;
/// Tables with more columns than this are written as lines: their cells had no width left.
const MAX_COLUMNS: usize = 8;

const INK: Color32 = Color32::from_rgb(32, 36, 44);
const SOFT: Color32 = Color32::from_rgb(98, 106, 120);
const ACCENT: Color32 = Color32::from_rgb(32, 74, 160);
const FAILED: Color32 = Color32::from_rgb(178, 38, 38);
const PLATE: Color32 = Color32::from_rgb(243, 245, 249);
const LINE: Color32 = Color32::from_rgb(208, 213, 222);

/// One node on the picture.
pub(crate) struct Section {
    title: String,
    text: String,
    /// Its picture's file, if it has one.
    image: Option<String>,
    failed: bool,
}

/// The nodes that have something to show, in the order of the combined results.
pub(crate) fn sections(nodes: &[PromptNode], lang: Lang) -> Vec<Section> {
    let mut shown: Vec<&PromptNode> = nodes
        .iter()
        .filter(|n| !n.output.trim().is_empty())
        .collect();
    shown.sort_by_key(|n| n.id);
    shown
        .into_iter()
        .map(|n| Section {
            title: n.title.clone(),
            text: n.output.clone(),
            image: n.image_path.clone(),
            failed: outcome(lang, &n.output) == Outcome::Error,
        })
        .collect()
}

enum Item {
    Text(Pos2, Arc<Galley>),
    Fill(Rect, Color32),
    Picture(Pos2, RgbaImage),
}

/// The page while it is laid out: what is on it, and how far down it goes.
struct Page<'a> {
    fonts: FontsView<'a>,
    items: Vec<Item>,
    y: f32,
    /// Something did not fit.
    cut: bool,
}

impl Page<'_> {
    fn room(&self) -> f32 {
        MAX_HEIGHT - MARGIN - self.y
    }

    /// Text in (words, bold) pieces, wrapped to `width`, with no more lines than fit.
    fn galley(
        &mut self,
        pieces: &[(String, bool)],
        size: f32,
        ink: Color32,
        mono: bool,
        width: f32,
    ) -> Arc<Galley> {
        let mut job = LayoutJob::default();
        for (text, bold) in pieces {
            let family = match (mono, bold) {
                (true, _) => FontFamily::Monospace,
                (_, true) => FontFamily::Name(crate::theme::BOLD_FAMILY.into()),
                _ => FontFamily::Proportional,
            };
            let mut format = TextFormat::simple(FontId::new(size, family), ink);
            format.line_height = Some((size * 1.5).round());
            job.append(text, 0.0, format);
        }
        job.wrap.max_width = width;
        job.wrap.max_rows = ((self.room() / (size * 1.5)) as usize).max(1);
        self.fonts.layout_job(job)
    }

    fn text(&mut self, indent: f32, pieces: &[(String, bool)], size: f32, ink: Color32) {
        if self.room() < size * 1.5 {
            self.cut = true;
            return;
        }
        let galley = self.galley(pieces, size, ink, false, WIDTH - MARGIN * 2.0 - indent);
        self.cut |= galley.elided;
        let h = galley.size().y;
        self.items
            .push(Item::Text(pos2(MARGIN + indent, self.y), galley));
        self.y += h;
    }

    fn code(&mut self, lines: &[String]) {
        let pad = 16.0;
        if self.room() < BODY * 1.5 + pad * 2.0 {
            self.cut = true;
            return;
        }
        let width = WIDTH - MARGIN * 2.0;
        self.y += pad;
        let galley = self.galley(
            &[(lines.join("\n"), false)],
            BODY - 4.0,
            INK,
            true,
            width - pad * 2.0,
        );
        self.cut |= galley.elided;
        let h = galley.size().y;
        let plate = Rect::from_min_size(pos2(MARGIN, self.y - pad), vec2(width, h + pad * 2.0));
        self.items.push(Item::Fill(plate, PLATE));
        self.items
            .push(Item::Text(pos2(MARGIN + pad, self.y), galley));
        self.y += h + pad;
    }

    fn table(&mut self, rows: &[Vec<String>]) {
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return;
        }
        if columns > MAX_COLUMNS {
            for row in rows {
                self.text(0.0, &runs(&row.join(" | ")), BODY, INK);
            }
            return;
        }
        let width = WIDTH - MARGIN * 2.0;
        let (cell, pad) = (width / columns as f32, 10.0);
        for (i, row) in rows.iter().enumerate() {
            if self.room() < BODY * 1.5 + pad * 2.0 {
                self.cut = true;
                return;
            }
            let galleys: Vec<Arc<Galley>> = row
                .iter()
                .map(|text| {
                    let pieces = if i == 0 {
                        vec![(plain(text), true)]
                    } else {
                        runs(text)
                    };
                    self.galley(&pieces, BODY - 3.0, INK, false, cell - pad * 2.0)
                })
                .collect();
            let h = galleys.iter().map(|g| g.size().y).fold(0.0, f32::max) + pad * 2.0;
            if i == 0 {
                let head = Rect::from_min_size(pos2(MARGIN, self.y), vec2(width, h));
                self.items.push(Item::Fill(head, PLATE));
            }
            for (c, galley) in galleys.into_iter().enumerate() {
                self.cut |= galley.elided;
                let at = pos2(MARGIN + cell * c as f32 + pad, self.y + pad);
                self.items.push(Item::Text(at, galley));
            }
            self.y += h;
            self.rule(LINE);
        }
    }

    fn rule(&mut self, color: Color32) {
        let line = Rect::from_min_size(
            pos2(MARGIN, self.y.round()),
            vec2(WIDTH - MARGIN * 2.0, 2.0),
        );
        self.items.push(Item::Fill(line, color));
        self.y += 2.0;
    }

    /// A node's picture, shrunk to the page's width. One that cannot be read is left out.
    fn picture(&mut self, path: &str) {
        let Some(img) = crate::nodeimage::read(path) else {
            return;
        };
        let (w, h) = (img.width() as f32, img.height() as f32);
        let scale = ((WIDTH - MARGIN * 2.0) / w).min(1200.0 / h).min(1.0);
        let (w, h) = ((w * scale).max(1.0), (h * scale).max(1.0));
        if h > self.room() {
            self.cut = true;
            return;
        }
        let img = img
            .resize_exact(w as u32, h as u32, image::imageops::FilterType::Triangle)
            .to_rgba8();
        self.items.push(Item::Picture(pos2(MARGIN, self.y), img));
        self.y += h + 16.0;
    }

    fn section(&mut self, s: &Section) {
        let top = self.y;
        self.text(
            24.0,
            &[(s.title.replace(['\r', '\n'], " "), true)],
            36.0,
            if s.failed { FAILED } else { ACCENT },
        );
        // A bar beside the title, as tall as it.
        let bar = Rect::from_min_max(pos2(MARGIN, top + 8.0), pos2(MARGIN + 7.0, self.y - 8.0));
        let bar_ink = if s.failed { FAILED } else { ACCENT };
        self.items.push(Item::Fill(bar, bar_ink));
        self.y += 12.0;
        if let Some(path) = &s.image {
            self.picture(path);
        }
        for block in blocks(&s.text) {
            if self.cut {
                return;
            }
            match block {
                Block::Heading(level, text) => {
                    self.y += 8.0;
                    let size = if level <= 2 { 32.0 } else { 29.0 };
                    self.text(0.0, &[(plain(&text), true)], size, INK);
                }
                Block::Bullet(text) => {
                    let mut pieces = vec![("• ".to_string(), false)];
                    pieces.extend(runs(&text));
                    self.text(14.0, &pieces, BODY, INK);
                }
                Block::Numbered(text) => self.text(14.0, &runs(&text), BODY, INK),
                Block::Table(rows) => self.table(&rows),
                Block::Code(lines) => self.code(&lines),
                Block::Para(text) => {
                    let ink = if s.failed { FAILED } else { INK };
                    self.text(0.0, &runs(&text), BODY, ink);
                }
                Block::Rule => self.rule(LINE),
            }
            self.y += 10.0;
        }
        self.y += 34.0;
    }
}

/// The picture as a PNG file, and whether the end of the results did not fit on it.
pub(crate) fn png(
    title: &str,
    sections: &[Section],
    lang: Lang,
) -> Result<(Vec<u8>, bool), String> {
    let (img, cut) = draw(title, sections, lang);
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok((out.into_inner(), cut))
}

fn draw(title: &str, sections: &[Section], lang: Lang) -> (RgbaImage, bool) {
    let options = TextOptions {
        // Room for every Hangul syllable a long answer uses.
        max_texture_side: 4096,
        subpixel_binning: false,
        ..Default::default()
    };
    let mut fonts = Fonts::new(options, crate::fonts::definitions(lang).0);
    let mut page = Page {
        fonts: fonts.with_pixels_per_point(1.0),
        items: Vec::new(),
        y: MARGIN,
        cut: false,
    };
    page.text(0.0, &[(title.to_string(), true)], 44.0, INK);
    page.y += 10.0;
    page.rule(ACCENT);
    page.y += 30.0;
    for s in sections {
        if page.cut {
            break;
        }
        page.section(s);
    }
    let cut = page.cut;
    if cut {
        // In the bottom margin, where there is always room.
        let galley = page.galley(&[("…".to_string(), true)], BODY, SOFT, false, 100.0);
        page.items.push(Item::Text(pos2(MARGIN, page.y), galley));
    }
    let height = (page.y + MARGIN).min(MAX_HEIGHT).ceil() as u32;
    let items = std::mem::take(&mut page.items);
    drop(page);
    let atlas = fonts.image();
    let mut img = RgbaImage::from_pixel(WIDTH as u32, height, Rgba([255; 4]));
    for item in items {
        match item {
            Item::Fill(rect, color) => fill(&mut img, rect, color),
            Item::Picture(at, pic) => {
                image::imageops::overlay(&mut img, &pic, at.x as i64, at.y as i64);
            }
            Item::Text(at, galley) => write(&mut img, &atlas, at, &galley),
        }
    }
    (img, cut)
}

fn fill(img: &mut RgbaImage, r: Rect, c: Color32) {
    let (w, h) = (img.width(), img.height());
    for y in (r.top().max(0.0) as u32)..(r.bottom().max(0.0) as u32).min(h) {
        for x in (r.left().max(0.0) as u32)..(r.right().max(0.0) as u32).min(w) {
            img.put_pixel(x, y, Rgba([c.r(), c.g(), c.b(), 255]));
        }
    }
}

/// Copies a text's glyphs from the fonts' atlas. Laid out at one pixel a point, a glyph is
/// as large on the page as in the atlas.
fn write(img: &mut RgbaImage, atlas: &eframe::egui::ColorImage, at: Pos2, galley: &Galley) {
    for row in &galley.rows {
        for g in &row.glyphs {
            if g.uv_rect.is_nothing() {
                continue;
            }
            let ink = row
                .visuals
                .mesh
                .vertices
                .get(g.first_vertex as usize)
                .map_or(INK, |v| v.color);
            let p: Vec2 = at.to_vec2() + row.pos.to_vec2() + g.pos.to_vec2() + g.uv_rect.offset;
            let (left, top) = (p.x.round() as i64, p.y.round() as i64);
            let ([u0, v0], [u1, v1]) = (g.uv_rect.min, g.uv_rect.max);
            for v in v0..v1 {
                for u in u0..u1 {
                    let (x, y) = (left + i64::from(u - u0), top + i64::from(v - v0));
                    if x < 0 || y < 0 || x >= i64::from(img.width()) || y >= i64::from(img.height())
                    {
                        continue;
                    }
                    let texel = atlas.pixels[usize::from(v) * atlas.size[0] + usize::from(u)];
                    let a = u32::from(texel.a());
                    if a == 0 {
                        continue;
                    }
                    let under = img.get_pixel_mut(x as u32, y as u32);
                    let over = [
                        (ink.r(), texel.r()),
                        (ink.g(), texel.g()),
                        (ink.b(), texel.b()),
                    ];
                    for (c, (ink, own)) in over.into_iter().enumerate() {
                        // A color glyph carries its own (premultiplied) color.
                        let front = if g.is_color {
                            u32::from(own)
                        } else {
                            (u32::from(ink) * a + 127) / 255
                        };
                        let back = (u32::from(under.0[c]) * (255 - a) + 127) / 255;
                        under.0[c] = (front + back).min(255) as u8;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(title: &str, text: &str) -> Section {
        Section {
            title: title.to_string(),
            text: text.to_string(),
            image: None,
            failed: false,
        }
    }

    /// Pixels that are not the page's white, from `top` down.
    fn inked(img: &RgbaImage, top: u32) -> usize {
        img.enumerate_pixels()
            .filter(|(_, y, p)| *y >= top && p.0 != [255; 4])
            .count()
    }

    #[test]
    fn the_answer_is_drawn_and_a_longer_one_makes_a_taller_picture() {
        let (empty, _) = draw("결과", &[section("가", "")], Lang::Ko);
        let (short, cut) = draw("결과", &[section("가", "안녕하세요 world")], Lang::Ko);
        let (long, _) = draw(
            "결과",
            &[section("가", &"안녕하세요 ".repeat(200))],
            Lang::Ko,
        );
        assert!(!cut);
        assert_eq!(short.width(), WIDTH as u32);
        assert!(inked(&short, 0) > inked(&empty, 0) + 300);
        assert!(long.height() > short.height() + 200);
        // Nothing runs into the margins.
        for img in [&short, &long] {
            for (x, _, p) in img.enumerate_pixels() {
                if x < MARGIN as u32 - 2 || x >= (WIDTH - MARGIN) as u32 + 2 {
                    assert_eq!(p.0, [255; 4], "ink at x {x}");
                }
            }
        }
    }

    /// Two syllables, two shapes: an empty or stale atlas drew boxes or nothing.
    #[test]
    fn different_words_look_different() {
        let of = |text: &str| draw("결과", &[section("가", text)], Lang::Ko).0;
        assert_eq!(of("가나다").as_raw(), of("가나다").as_raw());
        assert_ne!(of("가나다").as_raw(), of("라마바").as_raw());
    }

    #[test]
    fn markdown_is_laid_out() {
        let text = "## 제목\n- 하나\n- **둘**\n\n| 이름 | 값 |\n|---|---|\n| a | 1 |\n\n```\nlet x = 1;\n```";
        let (img, cut) = draw("결과", &[section("가", text)], Lang::Ko);
        assert!(!cut);
        let has = |c: Color32| img.pixels().any(|p| p.0 == [c.r(), c.g(), c.b(), 255]);
        assert!(has(PLATE), "no code plate or table head");
        assert!(has(LINE), "no table lines");
        assert!(has(ACCENT), "no title bar");
    }

    #[test]
    fn a_result_too_long_is_cut_and_says_so() {
        let many: Vec<Section> = (0..150)
            .map(|i| section(&format!("노드 {i}"), &"긴 답입니다. ".repeat(40)))
            .collect();
        let (img, cut) = draw("결과", &many, Lang::Ko);
        assert!(cut);
        assert!(img.height() <= MAX_HEIGHT as u32);
        // One endless answer too.
        let (img, cut) = draw("결과", &[section("가", &"가나 ".repeat(12_000))], Lang::Ko);
        assert!(cut);
        assert!(img.height() <= MAX_HEIGHT as u32);
    }

    #[test]
    fn a_nodes_picture_is_on_it() {
        let dir = std::env::temp_dir().join(format!("symphony-resimg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("red.png");
        RgbaImage::from_pixel(40, 30, Rgba([250, 10, 20, 255]))
            .save(&path)
            .unwrap();
        let mut s = section("그림", "본문");
        s.image = Some(path.display().to_string());
        let (bytes, _) = png("결과", &[s], Lang::Ko).unwrap();
        let back = image::load_from_memory(&bytes).unwrap().to_rgba8();
        let red = back.pixels().filter(|p| p.0 == [250, 10, 20, 255]).count();
        assert_eq!(red, 40 * 30);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_nodes_with_a_result_are_on_it() {
        let mut a = PromptNode::new(2, "둘".into(), String::new(), true, [0.0; 2]);
        a.output = "답".into();
        let b = PromptNode::new(3, "셋".into(), String::new(), true, [0.0; 2]);
        let mut c = PromptNode::new(1, "하나".into(), String::new(), true, [0.0; 2]);
        c.output = "답".into();
        let titles: Vec<String> = sections(&[a, b, c], Lang::Ko)
            .into_iter()
            .map(|s| s.title)
            .collect();
        assert_eq!(titles, ["하나", "둘"]);
    }
}
