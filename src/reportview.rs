//! The AI window's table view of an answer: the whole report laid out as one table — a
//! title band, a facts table (kind, subject, model, time, tokens, sources), the report's
//! sections as rows (section | content, the Markdown tables inside drawn as tables) and
//! the sources as a table of their own.

use eframe::egui::{
    self, Color32, CornerRadius, FontId, Margin, Rect, Sense, Shape, Stroke, TextFormat, UiBuilder,
    text::LayoutJob,
};

use crate::filegen::{Block, blocks, broken_lines, plain, runs};
use crate::node::CellAlign;
use crate::reportdesign::{Band, Design, c32, hex};
use crate::theme::Palette;

/// One row of the report table: a `##` section and what is under it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Section {
    pub(crate) title: String,
    pub(crate) blocks: Vec<Block>,
}

/// The report's title (its first `#` heading, when it opens with one) and its sections.
/// Text before the first section goes under `intro`; a heading below `##` stays inside its
/// section; sections with nothing under them are left out.
pub(crate) fn sections(text: &str, intro: &str) -> (Option<String>, Vec<Section>) {
    let mut title = None;
    let mut out: Vec<Section> = Vec::new();
    for b in blocks(text) {
        match b {
            Block::Heading(1, h) if title.is_none() && out.is_empty() => title = Some(h),
            Block::Heading(level, h) if level <= 2 => out.push(Section {
                title: h,
                blocks: Vec::new(),
            }),
            Block::Rule => {}
            b => {
                if out.is_empty() {
                    out.push(Section {
                        title: intro.to_string(),
                        blocks: Vec::new(),
                    });
                }
                if let Some(s) = out.last_mut() {
                    s.blocks.push(b);
                }
            }
        }
    }
    out.retain(|s| !s.blocks.is_empty());
    (title, out)
}

/// A source row of the sources table.
#[derive(Clone, Debug)]
pub(crate) struct SourceRow {
    pub(crate) title: String,
    pub(crate) url: String,
    pub(crate) date: String,
    /// The date is old enough to say so.
    pub(crate) old: bool,
}

/// What the view shows; the words are in the reader's language already.
pub(crate) struct Report<'a> {
    /// The band's title when the text has no `#` heading.
    pub(crate) fallback_title: &'a str,
    /// The line under the title.
    pub(crate) byline: &'a str,
    /// (name, value) facts, two pairs to a row.
    pub(crate) facts: &'a [(String, String)],
    pub(crate) sources: &'a [SourceRow],
    /// [intro section, "section", "content", "sources", "#", "title", "date", "address"]
    pub(crate) words: [&'a str; 8],
    pub(crate) size: f32,
    /// The design chosen in the editor; None follows the app's theme.
    pub(crate) design: Option<&'a Design>,
}

/// The colours and measures of the view: the app theme's, or a design's on white paper.
#[derive(Clone, Copy)]
struct Look {
    /// The title band and the words on it.
    accent: Color32,
    on_accent: Color32,
    band_kind: Band,
    /// The report table's header row (and number badges) and its words.
    header: Color32,
    header_text: Color32,
    /// Marks in the accent colour (bars, bullets, sub-headings).
    mark: Color32,
    head: Color32,
    stripe: Color32,
    plain: Color32,
    line: Color32,
    text: Color32,
    strong: Color32,
    weak: Color32,
    warn: Color32,
    size: f32,
    title_size: f32,
    radius: u8,
    /// Room inside a cell (sideways, up and down).
    pad: egui::Vec2,
    /// Drawn on white paper (a design), not the app's panel.
    paper: bool,
}

impl Look {
    fn new(ui: &egui::Ui, pal: &Palette, size: f32, design: Option<&Design>) -> Self {
        if let Some(d) = design {
            return Self::paper(d, size);
        }
        let v = ui.visuals();
        let mix = |a: Color32, b: Color32, t: f32| {
            let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
            Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
        };
        let base = v.panel_fill;
        Self {
            accent: fill_accent(pal),
            on_accent: Color32::WHITE,
            band_kind: Band::Solid,
            header: fill_accent(pal),
            header_text: Color32::WHITE,
            mark: pal.accent,
            head: mix(base, pal.accent, if pal.dark { 0.28 } else { 0.14 }),
            stripe: mix(base, pal.accent, if pal.dark { 0.08 } else { 0.035 }),
            plain: base,
            line: mix(base, v.text_color(), if pal.dark { 0.22 } else { 0.16 }),
            text: v.text_color(),
            strong: v.strong_text_color(),
            weak: v.weak_text_color(),
            warn: mix(base, v.warn_fg_color, if pal.dark { 0.25 } else { 0.18 }),
            size,
            title_size: size + 7.0,
            radius: 10,
            pad: egui::vec2(10.0, 7.0),
            paper: false,
        }
    }

    /// A design on white paper; the title scaled as the design scales it in its files.
    fn paper(d: &Design, size: f32) -> Self {
        let text = c32(d.text);
        Self {
            accent: c32(d.band),
            on_accent: c32(d.band_text),
            band_kind: d.band_kind,
            header: c32(d.header),
            header_text: c32(d.header_text),
            mark: c32(d.mark),
            head: c32(d.tint),
            stripe: if d.stripes {
                c32(d.stripe)
            } else {
                Color32::WHITE
            },
            plain: Color32::WHITE,
            line: c32(d.line),
            text,
            strong: mix(text, Color32::BLACK, 0.35),
            weak: mix(text, Color32::WHITE, 0.45),
            warn: c32(d.warn),
            size,
            title_size: size * d.title_pt / d.body_pt.max(1.0),
            radius: d.radius,
            pad: egui::vec2(d.pad + 3.0, d.pad),
            paper: true,
        }
    }
}

/// The accent under white words: a deeper shade on dark themes, whose accents are light.
pub(crate) fn fill_accent(pal: &Palette) -> Color32 {
    if pal.dark {
        mix(pal.accent, Color32::BLACK, 0.38)
    } else {
        pal.accent
    }
}

/// A report's title and sections, as `sections` reads them: kept by a caller that draws
/// the same text on every frame.
pub(crate) type Parsed = (Option<String>, Vec<Section>);

/// Draws the report from its text parsed with `sections(text, r.words[0])`, which the
/// caller keeps between frames (parsed here on every frame, long answers made the window
/// slow). The answer's own text is selectable everywhere.
pub(crate) fn show_parsed(
    ui: &mut egui::Ui,
    pal: &Palette,
    r: &Report,
    parsed: &Parsed,
) -> egui::Response {
    let look = Look::new(ui, pal, r.size, r.design);
    let (title, sections) = (parsed.0.clone(), parsed.1.as_slice());
    let title = title.unwrap_or_else(|| r.fallback_title.to_string());
    if look.paper {
        // A design is shown as its page: white paper with a soft shadow.
        let inner = egui::Frame::new()
            .fill(Color32::WHITE)
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::same(18))
            .shadow(egui::epaint::Shadow {
                offset: [0, 2],
                blur: 10,
                spread: 0,
                color: Color32::from_black_alpha(40),
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                draw(ui, &look, &title, sections, r);
            });
        return inner.response;
    }
    let inner = ui.vertical(|ui| draw(ui, &look, &title, sections, r));
    inner.response
}

fn draw(ui: &mut egui::Ui, look: &Look, title: &str, sections: &[Section], r: &Report) {
    {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        band(ui, look, title, r.byline);
        ui.add_space(10.0);
        facts(ui, look, r.facts);
        ui.add_space(12.0);
        body(ui, look, sections, r.words[1], r.words[2]);
        if !r.sources.is_empty() {
            ui.add_space(12.0);
            sources(ui, look, r.sources, &r.words[3..8]);
        }
    }
}

/// The title band: the accent colour, the title large, the byline under it.
fn band(ui: &mut egui::Ui, look: &Look, title: &str, byline: &str) {
    let (fill, radius, margin) = match look.band_kind {
        Band::Solid => (look.accent, look.radius, Margin::symmetric(18, 14)),
        Band::Rule => (Color32::TRANSPARENT, 0, Margin::symmetric(2, 10)),
        Band::Side => (
            look.accent,
            look.radius,
            Margin {
                left: 22,
                right: 18,
                top: 14,
                bottom: 14,
            },
        ),
    };
    let shown = egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(radius))
        .inner_margin(margin)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                egui::Label::new(
                    egui::RichText::new(title)
                        .size(look.title_size)
                        .strong()
                        .color(look.on_accent),
                )
                .wrap()
                .selectable(true),
            );
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(byline)
                        .size(look.size - 1.0)
                        .color(look.on_accent.gamma_multiply(0.85)),
                )
                .wrap(),
            );
        });
    let r = shown.response.rect;
    match look.band_kind {
        Band::Solid => {}
        Band::Rule => {
            let y = r.bottom() + 2.0;
            ui.painter().line_segment(
                [egui::pos2(r.left(), y), egui::pos2(r.right(), y)],
                Stroke::new(4.0, look.accent),
            );
            ui.add_space(4.0);
        }
        Band::Side => {
            let bar = Rect::from_min_size(r.min, egui::vec2(6.0, r.height()));
            ui.painter().rect_filled(
                bar,
                CornerRadius {
                    nw: look.radius,
                    sw: look.radius,
                    ne: 0,
                    se: 0,
                },
                look.mark,
            );
        }
    }
}

/// One table row: each cell laid out in its column, then the row's fills and lines drawn
/// under them (the shapes were kept a place before the cells).
fn row(
    ui: &mut egui::Ui,
    look: &Look,
    widths: &[f32],
    fills: &[Color32],
    mut cell: impl FnMut(usize, &mut egui::Ui),
) -> Rect {
    let pad = look.pad;
    let under: Vec<egui::layers::ShapeIdx> = widths
        .iter()
        .map(|_| ui.painter().add(Shape::Noop))
        .collect();
    let top = ui.cursor().min;
    let mut x = top.x;
    let mut bottom = top.y + 2.0 * pad.y + look.size;
    for (i, w) in widths.iter().enumerate() {
        let inner = Rect::from_min_size(
            egui::pos2(x + pad.x, top.y + pad.y),
            egui::vec2((w - 2.0 * pad.x).max(8.0), 100_000.0),
        );
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(inner)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.spacing_mut().item_spacing.y = 4.0;
        cell(i, &mut child);
        bottom = bottom.max(child.min_rect().bottom() + pad.y);
        x += w;
    }
    let full = Rect::from_min_max(top, egui::pos2(x, bottom));
    let mut x = top.x;
    for (i, w) in widths.iter().enumerate() {
        let rect = Rect::from_min_max(egui::pos2(x, top.y), egui::pos2(x + w, bottom));
        let fill = fills.get(i).or(fills.last()).copied().unwrap_or(look.plain);
        ui.painter()
            .set(under[i], Shape::rect_filled(rect, 0.0, fill));
        x += w;
    }
    // Lines: under the row and between its cells.
    let stroke = Stroke::new(1.0, look.line);
    ui.painter().hline(full.x_range(), full.bottom(), stroke);
    let mut x = top.x;
    for w in &widths[..widths.len().saturating_sub(1)] {
        x += w;
        ui.painter().vline(x, full.y_range(), stroke);
    }
    ui.advance_cursor_after_rect(full);
    full
}

/// A table's frame: rounded, outlined, its rows inside.
fn table(ui: &mut egui::Ui, look: &Look, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .stroke(Stroke::new(1.0, look.line))
        .corner_radius(CornerRadius::same(look.radius.min(6)))
        .fill(look.plain)
        // The rows' square fills stay inside the outline and its rounded corners.
        .inner_margin(Margin::same(1))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.set_width(ui.available_width());
            add(ui);
        });
}

fn styled(text: &str, look: &Look, color: Color32, bold_color: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (words, bold) in runs(text) {
        job.append(
            &words,
            0.0,
            TextFormat::simple(
                FontId::proportional(look.size),
                if bold { bold_color } else { color },
            ),
        );
    }
    job
}

fn text_label(ui: &mut egui::Ui, look: &Look, text: &str) {
    ui.add(
        egui::Label::new(styled(text, look, look.text, look.strong))
            .wrap()
            .selectable(true),
    );
}

fn head_label(ui: &mut egui::Ui, look: &Look, text: &str, color: Color32) {
    ui.add(
        egui::Label::new(
            egui::RichText::new(text)
                .size(look.size - 0.5)
                .strong()
                .color(color),
        )
        .wrap()
        .selectable(true),
    );
}

/// The facts: name and value, two pairs to a row.
fn facts(ui: &mut egui::Ui, look: &Look, facts: &[(String, String)]) {
    if facts.is_empty() {
        return;
    }
    table(ui, look, |ui| {
        let w = ui.available_width();
        let key = (w * 0.16).clamp(70.0, 120.0);
        let widths = [key, w / 2.0 - key, key, w / 2.0 - key];
        for (n, pair) in facts.chunks(2).enumerate() {
            let fill = if n % 2 == 0 { look.plain } else { look.stripe };
            row(
                ui,
                look,
                &widths,
                &[look.head, fill, look.head, fill],
                |i, ui| {
                    let Some((name, value)) = pair.get(i / 2) else {
                        return;
                    };
                    if i % 2 == 0 {
                        head_label(ui, look, name, look.strong);
                    } else {
                        text_label(ui, look, value);
                    }
                },
            );
        }
    });
}

/// The report itself: a header row, then a row per section.
fn body(ui: &mut egui::Ui, look: &Look, sections: &[Section], section: &str, content: &str) {
    if sections.is_empty() {
        return;
    }
    table(ui, look, |ui| {
        let w = ui.available_width();
        let left = (w * 0.22).clamp(96.0, 190.0);
        let widths = [left, w - left];
        row(ui, look, &widths, &[look.header], |i, ui| {
            head_label(
                ui,
                look,
                if i == 0 { section } else { content },
                look.header_text,
            );
        });
        for (n, s) in sections.iter().enumerate() {
            let fill = if n % 2 == 0 { look.plain } else { look.stripe };
            row(ui, look, &widths, &[look.head, fill], |i, ui| {
                if i == 0 {
                    ui.horizontal_top(|ui| {
                        let (bar, _) = ui
                            .allocate_exact_size(egui::vec2(3.0, look.size + 4.0), Sense::hover());
                        ui.painter().rect_filled(bar, 1.5, look.mark);
                        head_label(ui, look, &s.title, look.strong);
                    });
                } else {
                    for b in &s.blocks {
                        block(ui, look, b);
                    }
                }
            });
        }
    });
}

/// Markdown in the app's own colours with no title band or section table around it: an
/// answer in a conversation.
pub(crate) fn words(ui: &mut egui::Ui, pal: &Palette, size: f32, blocks: &[Block]) {
    let look = Look::new(ui, pal, size, None);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        for b in blocks {
            block(ui, &look, b);
        }
    });
}

/// One piece of a section's content.
fn block(ui: &mut egui::Ui, look: &Look, b: &Block) {
    match b {
        Block::Para(t) => text_label(ui, look, t),
        Block::Heading(_, t) => head_label(ui, look, t, look.mark),
        Block::Bullet(t) => {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(egui::RichText::new("•").size(look.size).color(look.mark));
                text_label(ui, look, t);
            });
        }
        Block::Numbered(t) => {
            let (n, rest) = t.split_once(". ").unwrap_or(("", t));
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                egui::Frame::new()
                    .fill(look.header)
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(Margin::symmetric(6, 1))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(n)
                                .size(look.size - 2.0)
                                .strong()
                                .color(look.header_text),
                        );
                    });
                text_label(ui, look, rest);
            });
        }
        Block::Table(rows) => {
            ui.add_space(2.0);
            inner_table(ui, look, rows);
            ui.add_space(2.0);
        }
        Block::Code(lines) => {
            egui::Frame::new()
                .fill(look.stripe)
                .stroke(Stroke::new(1.0, look.line))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(lines.join("\n"))
                                .monospace()
                                .size(look.size - 1.0),
                        )
                        .selectable(true),
                    );
                });
        }
        Block::Rule => {
            ui.separator();
        }
    }
}

/// A figure, so it lines up on the right.
pub(crate) fn is_figure(cell: &str) -> bool {
    let t = cell.trim();
    !t.is_empty()
        && t.chars().any(|c| c.is_ascii_digit())
        && t.chars()
            .all(|c| c.is_ascii_digit() || " .,%+-−~$₩€£¥원만억천개명건배회x×()".contains(c))
}

/// A cell that says something is wrong or unconfirmed.
fn is_warning(cell: &str) -> bool {
    // "다름" as the verdict, also as a model writes it ("**다름**", "다름 (2023 기준)",
    // "예상과 다름"), not in "다름없다" or "다름 아닌"; the English verdict is "unverified".
    let differs = cell.match_indices("다름").any(|(i, m)| {
        let rest = cell[i + m.len()..].trim_start();
        !rest.starts_with('없') && !rest.starts_with("아니") && !rest.starts_with("아닌")
    });
    differs
        || [
            "⚠",
            "확인 불가",
            "contradicted",
            "unconfirmed",
            "unverified",
            "Unverified",
            "could not",
        ]
        .iter()
        .any(|m| cell.contains(m))
        || unverified_words().iter().any(|m| cell.contains(m))
}

/// The verdict "확인 불가" in every language the answer may be written in (its
/// "contradicted" carries "⚠").
fn unverified_words() -> &'static [&'static str] {
    static WORDS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    WORDS.get_or_init(|| {
        crate::i18n::Lang::ALL
            .iter()
            .map(|l| crate::i18n::t(*l, "확인 불가"))
            .collect()
    })
}

/// Column widths by how long each column's cells run, within `width`.
pub(crate) fn column_widths(rows: &[Vec<String>], width: f32) -> Vec<f32> {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
    let weight: Vec<f32> = (0..cols)
        .map(|c| {
            rows.iter()
                .filter_map(|r| r.get(c))
                .map(|s| s.chars().count())
                .max()
                .unwrap_or(1)
                .clamp(4, 40) as f32
        })
        .collect();
    let sum: f32 = weight.iter().sum();
    weight.iter().map(|w| width * w / sum).collect()
}

/// A Markdown table: its first row a header, stripes after, figures on the right and
/// warnings tinted.
fn inner_table(ui: &mut egui::Ui, look: &Look, rows: &[Vec<String>]) {
    let Some((head, rest)) = rows.split_first() else {
        return;
    };
    let inner_look = Look {
        size: look.size - 1.0,
        ..*look
    };
    let look = &inner_look;
    table(ui, look, |ui| {
        let widths = column_widths(rows, ui.available_width());
        row(ui, look, &widths, &[look.head], |i, ui| {
            if let Some(h) = head.get(i) {
                head_label(ui, look, &plain(h), look.strong);
            }
        });
        // Words picked across rows are copied from the rows drawn: all of them then.
        let picked = ui
            .ctx()
            .plugin::<egui::text_selection::LabelSelectionState>();
        let whole = picked.lock().has_selection();
        for (n, r) in rest.iter().enumerate() {
            let key = row_key(ui, look, &widths, r);
            if !whole && skipped(ui, &widths, key) {
                continue;
            }
            let base = if n % 2 == 0 { look.plain } else { look.stripe };
            let fills: Vec<Color32> = (0..widths.len())
                .map(|i| match r.get(i) {
                    Some(c) if is_warning(c) => look.warn,
                    _ => base,
                })
                .collect();
            let drawn = row(ui, look, &widths, &fills, |i, ui| {
                let Some(c) = r.get(i) else {
                    return;
                };
                if is_figure(c) {
                    ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                        text_label(ui, look, c);
                    });
                } else {
                    text_label(ui, look, c);
                }
            });
            ROW_HEIGHTS.with_borrow_mut(|h| {
                if h.len() > 50_000 {
                    h.clear();
                }
                h.insert(key, drawn.height());
            });
        }
    });
}

thread_local! {
    /// How high table rows came out, by what is in them (see `row_key`).
    static ROW_HEIGHTS: std::cell::RefCell<std::collections::HashMap<u64, f32>> =
        Default::default();
}

/// What a row's height comes from: its words, its columns' widths and the size of the text.
fn row_key(ui: &egui::Ui, look: &Look, widths: &[f32], cells: &[String]) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut h = std::hash::DefaultHasher::new();
    cells.hash(&mut h);
    widths.iter().for_each(|w| w.to_bits().hash(&mut h));
    look.size.to_bits().hash(&mut h);
    ui.pixels_per_point().to_bits().hash(&mut h);
    h.finish()
}

/// Leaves the room of a row that is out of sight, when its height is known: a table of 500
/// rows laid out every one of them every frame (7.5 ms).
fn skipped(ui: &mut egui::Ui, widths: &[f32], key: u64) -> bool {
    let Some(height) = ROW_HEIGHTS.with_borrow(|h| h.get(&key).copied()) else {
        return false;
    };
    let full = Rect::from_min_size(ui.cursor().min, egui::vec2(widths.iter().sum(), height));
    let seen = ui.clip_rect().y_range();
    if full.bottom() >= seen.min && full.top() <= seen.max {
        return false;
    }
    ui.advance_cursor_after_rect(full);
    true
}

/// The sources: number, title (a link when it has an address), date, address.
fn sources(ui: &mut egui::Ui, look: &Look, rows: &[SourceRow], words: &[&str]) {
    let [title, num, name, date, address] = [words[0], words[1], words[2], words[3], words[4]];
    head_label(ui, look, title, look.mark);
    ui.add_space(6.0);
    table(ui, look, |ui| {
        let w = ui.available_width();
        let widths = [
            36.0,
            (w - 36.0) * 0.42,
            (w - 36.0) * 0.18,
            (w - 36.0) * 0.40,
        ];
        row(ui, look, &widths, &[look.head], |i, ui| {
            head_label(ui, look, [num, name, date, address][i], look.strong);
        });
        for (n, s) in rows.iter().enumerate() {
            let fill = if n % 2 == 0 { look.plain } else { look.stripe };
            let date_fill = if s.old { look.warn } else { fill };
            row(
                ui,
                look,
                &widths,
                &[fill, fill, date_fill, fill],
                |i, ui| match i {
                    0 => {
                        ui.label(
                            egui::RichText::new(format!("{}", n + 1))
                                .size(look.size - 1.0)
                                .strong()
                                .color(look.mark),
                        );
                    }
                    1 => text_label(ui, look, &s.title),
                    2 => {
                        ui.label(
                            egui::RichText::new(&s.date)
                                .size(look.size - 1.0)
                                .color(look.weak),
                        );
                    }
                    _ if s.url.is_empty() => {}
                    _ if !crate::web::is_web_address(&s.url) => text_label(ui, look, &s.url),
                    _ => {
                        ui.hyperlink_to(egui::RichText::new(&s.url).size(look.size - 2.0), &s.url);
                    }
                },
            );
        }
    });
}

// ── Word ────────────────────────────────────────────────────────

/// What a file of an answer holds: the view's parts, owned (it is written on a thread of
/// its own), and the design it is drawn in.
#[derive(Clone, Debug)]
pub(crate) struct WordReport {
    pub(crate) fallback_title: String,
    pub(crate) byline: String,
    pub(crate) facts: Vec<(String, String)>,
    pub(crate) text: String,
    pub(crate) sources: Vec<SourceRow>,
    /// As `Report::words`.
    pub(crate) words: [String; 8],
    pub(crate) design: Design,
}

/// Page margin (2 cm) and the width inside the margins (A4), in twips.
/// The paragraph style of a code block's lines.
pub(crate) const CODE_STYLE: &str = "Code";
const PAGE_MARGIN: u32 = 1134;
const PAGE_W: u32 = 11906 - 2 * PAGE_MARGIN;

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// A design's colours as hex, and its measures, for the files.
pub(crate) struct Ink {
    band: String,
    band_text: String,
    header: String,
    header_text: String,
    tint: String,
    mark: String,
    stripe: String,
    line: String,
    warn: String,
    text: String,
    kind: Band,
    /// Half-points.
    body: u32,
    small: u32,
    title: u32,
    /// Cell room, twips: (top, bottom, sides).
    pad: (u32, u32, u32),
}

impl Ink {
    pub(crate) fn new(d: &Design) -> Self {
        let half = |pt: f32| (pt * 2.0).round().max(8.0) as u32;
        Self {
            band: hex(d.band),
            band_text: hex(d.band_text),
            header: hex(d.header),
            header_text: hex(d.header_text),
            tint: hex(d.tint),
            mark: hex(d.mark),
            stripe: hex(if d.stripes { d.stripe } else { [255, 255, 255] }),
            line: hex(d.line),
            warn: hex(d.warn),
            text: hex(d.text),
            kind: d.band_kind,
            body: half(d.body_pt),
            small: half(d.body_pt - 0.75),
            title: half(d.title_pt),
            pad: (
                (d.pad * 13.0) as u32,
                (d.pad * 9.0) as u32,
                (d.pad * 20.0) as u32,
            ),
        }
    }

    /// Run properties: the body size and colour, then `more`.
    fn run(&self, more: &str) -> String {
        format!(
            "<w:color w:val=\"{}\"/><w:sz w:val=\"{}\"/>{more}",
            self.text, self.body
        )
    }

    fn small(&self, more: &str) -> String {
        format!(
            "<w:color w:val=\"{}\"/><w:sz w:val=\"{}\"/>{more}",
            self.text, self.small
        )
    }
}

/// Runs of `text` (its `**bold**` read, its `<br>` a line break), `props` on each.
pub(crate) fn word_runs(text: &str, props: &str) -> String {
    runs(&broken_lines(text))
        .into_iter()
        .map(|(t, bold)| {
            let b = if bold { "<w:b/>" } else { "" };
            let words = t
                .split('\n')
                .map(|l| {
                    format!(
                        "<w:t xml:space=\"preserve\">{}</w:t>",
                        crate::filegen::xml(l)
                    )
                })
                .collect::<Vec<_>>()
                .join("<w:br/>");
            format!("<w:r><w:rPr>{b}{props}</w:rPr>{words}</w:r>")
        })
        .collect()
}

fn run(text: &str, props: &str) -> String {
    format!(
        "<w:r><w:rPr>{props}</w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>",
        crate::filegen::xml(text)
    )
}

/// A paragraph in a cell, with little space after.
fn cell_para(inner: &str, extra_ppr: &str) -> String {
    format!(
        "<w:p><w:pPr>{extra_ppr}<w:spacing w:before=\"0\" w:after=\"40\" w:line=\"252\" w:lineRule=\"auto\"/></w:pPr>{inner}</w:p>"
    )
}

const SIDES: [&str; 6] = ["top", "left", "bottom", "right", "insideH", "insideV"];

/// A table of fixed columns, outlined in `line` (or with no lines), its cells padded.
fn table_open(widths: &[u32], line: Option<&str>, pad: (u32, u32, u32)) -> String {
    let total: u32 = widths.iter().sum();
    let borders: String = SIDES
        .iter()
        .map(|side| match line {
            Some(c) => {
                format!("<w:{side} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"{c}\"/>")
            }
            None => format!("<w:{side} w:val=\"nil\"/>"),
        })
        .collect();
    let grid: String = widths
        .iter()
        .map(|w| format!("<w:gridCol w:w=\"{w}\"/>"))
        .collect();
    let (top, bottom, side) = pad;
    format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"{total}\" w:type=\"dxa\"/><w:tblBorders>{borders}</w:tblBorders><w:tblLayout w:type=\"fixed\"/><w:tblCellMar><w:top w:w=\"{top}\" w:type=\"dxa\"/><w:left w:w=\"{side}\" w:type=\"dxa\"/><w:bottom w:w=\"{bottom}\" w:type=\"dxa\"/><w:right w:w=\"{side}\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr><w:tblGrid>{grid}</w:tblGrid>"
    )
}

/// A cell `w` wide, filled with `fill`, holding `content` (a cell ends with a paragraph).
/// `borders` are extra cell borders (an accent bar, a rule).
fn cell(w: u32, fill: &str, content: &str, borders: Option<&str>) -> String {
    let borders = borders
        .map(|b| format!("<w:tcBorders>{b}</w:tcBorders>"))
        .unwrap_or_default();
    let content = if content.ends_with("</w:p>") {
        content.to_string()
    } else {
        format!("{content}<w:p><w:pPr><w:spacing w:after=\"0\"/></w:pPr></w:p>")
    };
    format!(
        "<w:tc><w:tcPr><w:tcW w:w=\"{w}\" w:type=\"dxa\"/>{borders}<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill}\"/></w:tcPr>{content}</w:tc>"
    )
}

/// A thick bar on the left of a cell.
fn left_bar(color: &str) -> String {
    format!("<w:left w:val=\"single\" w:sz=\"24\" w:space=\"0\" w:color=\"{color}\"/>")
}

/// A table row, kept on one page (a section's name stays with its content; Word still
/// breaks a row taller than a page); a `header` row repeats on each page the table runs
/// over.
fn tr(cells: &str, header: bool) -> String {
    let head = if header { "<w:tblHeader/>" } else { "" };
    format!("<w:tr><w:trPr><w:cantSplit/>{head}</w:trPr>{cells}</w:tr>")
}

/// Space between the parts (a table needs a paragraph after it anyway).
fn gap(after: u32) -> String {
    format!(
        "<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"{after}\" w:line=\"120\" w:lineRule=\"exact\"/></w:pPr></w:p>"
    )
}

/// The answer as a Word file laid out as the AI window shows it, in its design: the
/// title band, the facts, the report as a section | content table and the sources.
pub(crate) fn report_docx(r: &WordReport) -> Result<Vec<u8>, String> {
    let ink = Ink::new(&r.design);
    let (title, sections) = sections(&r.text, &r.words[0]);
    let title = title.unwrap_or_else(|| r.fallback_title.clone());
    let mut body = String::new();
    let mut links: Vec<String> = Vec::new();

    // The title band, as its kind draws it.
    body.push_str(&table_open(&[PAGE_W], None, (0, 0, 280)));
    let band = format!(
        "<w:p><w:pPr><w:spacing w:before=\"160\" w:after=\"60\"/></w:pPr>{}</w:p><w:p><w:pPr><w:spacing w:after=\"140\"/></w:pPr>{}</w:p>",
        run(
            &title,
            &format!(
                "<w:b/><w:color w:val=\"{}\"/><w:sz w:val=\"{}\"/>",
                ink.band_text, ink.title
            )
        ),
        run(
            &r.byline,
            &format!(
                "<w:color w:val=\"{}\"/><w:sz w:val=\"{}\"/>",
                ink.band_text, ink.small
            )
        ),
    );
    let band_cell = match ink.kind {
        Band::Solid => cell(PAGE_W, &ink.band, &band, None),
        Band::Rule => cell(
            PAGE_W,
            "FFFFFF",
            &band,
            Some(&format!(
                "<w:bottom w:val=\"single\" w:sz=\"36\" w:space=\"0\" w:color=\"{}\"/>",
                ink.band
            )),
        ),
        Band::Side => cell(
            PAGE_W,
            &ink.band,
            &band,
            Some(&left_bar(&ink.mark).replace("w:sz=\"24\"", "w:sz=\"48\"")),
        ),
    };
    body.push_str(&tr(&band_cell, false));
    body.push_str("</w:tbl>");
    body.push_str(&gap(160));

    // The facts, two pairs to a row.
    if !r.facts.is_empty() {
        let key = 1500;
        let value = PAGE_W / 2 - key;
        body.push_str(&table_open(
            &[key, value, key, value],
            Some(&ink.line),
            ink.pad,
        ));
        for (n, pair) in r.facts.chunks(2).enumerate() {
            let fill = if n % 2 == 0 {
                "FFFFFF"
            } else {
                ink.stripe.as_str()
            };
            let mut cells = String::new();
            for i in 0..2 {
                let (k, v) = pair.get(i).cloned().unwrap_or_default();
                let k = cell_para(&run(&k, &ink.small("<w:b/>")), "");
                let v = cell_para(&run(&v, &ink.small("")), "");
                cells.push_str(&cell(key, &ink.tint, &k, None));
                cells.push_str(&cell(value, fill, &v, None));
            }
            body.push_str(&tr(&cells, false));
        }
        body.push_str("</w:tbl>");
        body.push_str(&gap(200));
    }

    // The report: section | content, the header repeated on each page.
    if !sections.is_empty() {
        let left = 2100;
        let right = PAGE_W - left;
        body.push_str(&table_open(&[left, right], Some(&ink.line), ink.pad));
        let head = |t: &str| {
            cell_para(
                &run(
                    t,
                    &format!(
                        "<w:b/><w:color w:val=\"{}\"/><w:sz w:val=\"{}\"/>",
                        ink.header_text, ink.body
                    ),
                ),
                "",
            )
        };
        let cells = format!(
            "{}{}",
            cell(left, &ink.header, &head(&r.words[1]), None),
            cell(right, &ink.header, &head(&r.words[2]), None)
        );
        body.push_str(&tr(&cells, true));
        for (n, s) in sections.iter().enumerate() {
            let fill = if n % 2 == 0 {
                "FFFFFF"
            } else {
                ink.stripe.as_str()
            };
            let name = cell_para(&run(&s.title, &ink.run("<w:b/>")), "");
            let content: String = s
                .blocks
                .iter()
                .map(|b| word_block(b, &ink, right - 2 * ink.pad.2))
                .collect();
            let cells = format!(
                "{}{}",
                cell(left, &ink.tint, &name, Some(&left_bar(&ink.mark))),
                cell(right, fill, &content, None)
            );
            body.push_str(&tr(&cells, false));
        }
        body.push_str("</w:tbl>");
    }

    // The sources.
    if !r.sources.is_empty() {
        body.push_str(&gap(200));
        let title = run(
            &r.words[3],
            &format!(
                "<w:b/><w:color w:val=\"{}\"/><w:sz w:val=\"{}\"/>",
                ink.mark,
                ink.body + 3
            ),
        );
        body.push_str(&format!(
            "<w:p><w:pPr><w:keepNext/><w:spacing w:after=\"80\"/></w:pPr>{title}</w:p>"
        ));
        let widths = [560, 3900, 1700, PAGE_W - 560 - 3900 - 1700];
        body.push_str(&table_open(&widths, Some(&ink.line), ink.pad));
        let heads: String = (0..4)
            .map(|i| {
                let t = cell_para(&run(&r.words[4 + i], &ink.small("<w:b/>")), "");
                cell(widths[i], &ink.tint, &t, None)
            })
            .collect();
        body.push_str(&tr(&heads, true));
        for (n, s) in r.sources.iter().enumerate() {
            let fill = if n % 2 == 0 {
                "FFFFFF"
            } else {
                ink.stripe.as_str()
            };
            let address = if s.url.is_empty() {
                String::new()
            } else if !crate::web::is_web_address(&s.url) {
                // Only web addresses link: Word opens a `file:` link on a click.
                run(&s.url, &format!("<w:sz w:val=\"{}\"/>", ink.small - 2))
            } else {
                let id = links.len();
                links.push(s.url.clone());
                format!(
                    "<w:hyperlink r:id=\"rIdL{id}\">{}</w:hyperlink>",
                    run(
                        &s.url,
                        &format!(
                            "<w:color w:val=\"0563C1\"/><w:u w:val=\"single\"/><w:sz w:val=\"{}\"/>",
                            ink.small - 2
                        )
                    )
                )
            };
            let number = run(
                &(n + 1).to_string(),
                &format!(
                    "<w:b/><w:color w:val=\"{}\"/><w:sz w:val=\"{}\"/>",
                    ink.mark, ink.small
                ),
            );
            let date = run(
                &s.date,
                &format!(
                    "<w:color w:val=\"666666\"/><w:sz w:val=\"{}\"/>",
                    ink.small - 1
                ),
            );
            let date_fill = if s.old { ink.warn.as_str() } else { fill };
            let cells = [
                cell(widths[0], fill, &cell_para(&number, ""), None),
                cell(
                    widths[1],
                    fill,
                    &cell_para(&run(&s.title, &ink.small("")), ""),
                    None,
                ),
                cell(widths[2], date_fill, &cell_para(&date, ""), None),
                cell(widths[3], fill, &cell_para(&address, ""), None),
            ];
            body.push_str(&tr(&cells.concat(), false));
        }
        body.push_str("</w:tbl>");
    }
    body.push_str("<w:p/>");
    crate::filegen::word_package(&body, &links, PAGE_MARGIN, &r.design, &[])
}

/// A document's margin and the width between its margins, twips.
const DOC_MARGIN: u32 = 1440;
pub(crate) const DOC_W: u32 = 11906 - 2 * DOC_MARGIN;

/// Any text as a Word document in the design: headings Word knows as headings, real lists
/// (numbered on from the number each starts at), tables with their columns as wide as
/// their words need, aligned, the header repeated on every page.
pub(crate) fn document_docx(text: &str, design: &Design) -> Result<Vec<u8>, String> {
    let ink = Ink::new(design);
    let mut body = String::new();
    // Each numbered list with the number and level it starts at.
    let mut starts: Vec<(u32, usize)> = Vec::new();
    // The list open on each level, and the number its last item had.
    let mut open: Vec<Option<(usize, u32)>> = vec![None; 9];
    let styled = |style: &str, more: &str, runs: &str| {
        format!("<w:p><w:pPr><w:pStyle w:val=\"{style}\"/>{more}</w:pPr>{runs}</w:p>")
    };
    let listed = |list: usize, level: usize| {
        format!("<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{list}\"/></w:numPr>")
    };
    for p in crate::filegen::placed(text) {
        // Two to four spaces a level, as models write lists.
        let level = (p.indent / 2).min(8);
        match &p.block {
            Block::Heading(n, t) => body.push_str(&styled(
                &format!("Heading{}", (*n).min(3)),
                "",
                &word_runs(t, ""),
            )),
            Block::Bullet(t) => {
                body.push_str(&styled("ListBullet", &listed(1, level), &word_runs(t, "")));
            }
            Block::Numbered(t) => {
                let (n, rest) = t.split_once(". ").unwrap_or(("1", t));
                let n: u32 = n.parse().unwrap_or(1);
                // The next number goes on in its list; any other starts one, so what the
                // text counts is what Word counts.
                let list = match open[level] {
                    Some((list, last)) if n == last + 1 => list,
                    _ => {
                        starts.push((n, level));
                        starts.len() + 1
                    }
                };
                open[level] = Some((list, n));
                open[level + 1..].fill(None);
                body.push_str(&styled(
                    "ListBullet",
                    &listed(list, level),
                    &word_runs(rest, ""),
                ));
            }
            Block::Table(rows) => {
                body.push_str(&word_table(rows, &p.aligns, &ink, DOC_W, true));
            }
            Block::Code(lines) => {
                for line in lines {
                    body.push_str(&styled(CODE_STYLE, "", &run(line, "")));
                }
            }
            Block::Para(t) => body.push_str(&styled("Normal", "", &word_runs(t, ""))),
            Block::Rule => body.push_str(&format!(
                "<w:p><w:pPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"1\" w:color=\"{}\"/></w:pBdr></w:pPr></w:p>",
                ink.line
            )),
        }
    }
    crate::filegen::word_package(&body, &[], DOC_MARGIN, design, &starts)
}

/// One piece of a section's content, `width` twips wide.
fn word_block(b: &Block, ink: &Ink, width: u32) -> String {
    let marked = |more: &str| {
        format!(
            "<w:b/><w:color w:val=\"{}\"/><w:sz w:val=\"{}\"/>{more}",
            ink.mark, ink.body
        )
    };
    let body = ink.run("");
    match b {
        Block::Para(t) => cell_para(&word_runs(t, &body), ""),
        Block::Heading(_, t) => cell_para(&run(t, &marked("")), "<w:keepNext/>"),
        Block::Bullet(t) => cell_para(
            &format!("{}{}", run("•\t", &marked("")), word_runs(t, &body)),
            "<w:tabs><w:tab w:val=\"left\" w:pos=\"260\"/></w:tabs><w:ind w:left=\"260\" w:hanging=\"260\"/>",
        ),
        Block::Numbered(t) => {
            let (n, rest) = t.split_once(". ").unwrap_or(("", t));
            let badge = run(
                &format!(" {n} "),
                &format!(
                    "<w:b/><w:color w:val=\"{}\"/><w:sz w:val=\"{}\"/><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>",
                    ink.header_text, ink.small, ink.header
                ),
            );
            cell_para(
                &format!("{badge}{}{}", run("\t", ""), word_runs(rest, &body)),
                "<w:tabs><w:tab w:val=\"left\" w:pos=\"400\"/></w:tabs><w:ind w:left=\"400\" w:hanging=\"400\"/>",
            )
        }
        Block::Table(rows) => word_table(rows, &[], ink, width, false),
        Block::Code(lines) => lines
            .iter()
            .map(|l| {
                cell_para(
                    &run(
                        l,
                        &format!("<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\"/><w:sz w:val=\"{}\"/>", ink.small),
                    ),
                    &format!(
                        "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>",
                        ink.stripe
                    ),
                )
            })
            .collect(),
        Block::Rule => cell_para("", ""),
    }
}

/// A Markdown table: its header repeated on each page, stripes, each column where `aligns`
/// puts it (else figures on the right), warnings tinted. `own` gives it the header's full
/// colour, for a table standing in the document; inside a section it is only tinted.
pub(crate) fn word_table(
    rows: &[Vec<String>],
    aligns: &[CellAlign],
    ink: &Ink,
    width: u32,
    own: bool,
) -> String {
    let Some((head, rest)) = rows.split_first() else {
        return String::new();
    };
    let words: Vec<Vec<String>> = rows
        .iter()
        .map(|r| r.iter().map(|c| plain(c)).collect())
        .collect();
    let widths: Vec<u32> = column_widths(&words, width as f32)
        .into_iter()
        .map(|w| w as u32)
        .collect();
    let small = ink.small("");
    let side = |i: usize, cell: Option<&str>| match aligns.get(i).copied().unwrap_or_default() {
        CellAlign::Center => "<w:jc w:val=\"center\"/>",
        CellAlign::Right => "<w:jc w:val=\"right\"/>",
        CellAlign::Auto if cell.is_some_and(is_figure) => "<w:jc w:val=\"right\"/>",
        _ => "",
    };
    // A header goes with its column: over figures, on the right.
    let figures = |i: usize| {
        let mut cells = rest
            .iter()
            .filter_map(|r| r.get(i))
            .filter(|c| !c.trim().is_empty())
            .peekable();
        cells.peek().is_some() && cells.all(|c| is_figure(c))
    };
    let (head_fill, head_run) = if own {
        let run = format!(
            "<w:b/><w:color w:val=\"{}\"/><w:sz w:val=\"{}\"/>",
            ink.header_text, ink.small
        );
        (&ink.header, run)
    } else {
        (&ink.tint, ink.small("<w:b/>"))
    };
    let pad = (ink.pad.0 * 3 / 4, ink.pad.1 * 3 / 4, ink.pad.2 * 3 / 4);
    let mut out = table_open(&widths, Some(&ink.line), pad);
    let heads: String = widths
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let t = head.get(i).map(|h| plain(h)).unwrap_or_default();
            let over = if own && figures(i) { Some("1") } else { None };
            let t = cell_para(&word_runs(&t, &head_run), side(i, over));
            cell(*w, head_fill, &t, None)
        })
        .collect();
    out.push_str(&tr(&heads, true));
    for (n, r) in rest.iter().enumerate() {
        let base = if n % 2 == 0 {
            "FFFFFF"
        } else {
            ink.stripe.as_str()
        };
        let cells: String = widths
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let c = r.get(i).map(String::as_str).unwrap_or("");
                let fill = if is_warning(c) {
                    ink.warn.as_str()
                } else {
                    base
                };
                let align = side(i, Some(c));
                cell(*w, fill, &cell_para(&word_runs(c, &small), align), None)
            })
            .collect();
        out.push_str(&tr(&cells, false));
    }
    // A table in a cell needs a paragraph after it.
    out.push_str("</w:tbl><w:p><w:pPr><w:spacing w:after=\"40\"/></w:pPr></w:p>");
    out
}

// ── Web page and PDF ────────────────────────────────────────────

/// Words of `text` (its `**bold**` read), escaped for HTML.
fn html_runs(text: &str) -> String {
    runs(text)
        .into_iter()
        .map(|(t, bold)| {
            let t = crate::filegen::xml(&t);
            if bold {
                format!("<strong>{t}</strong>")
            } else {
                t
            }
        })
        .collect()
}

fn esc(text: &str) -> String {
    crate::filegen::xml(text)
}

/// A section's content as HTML: bullets grouped in a list, numbers as badges, tables
/// with a header, figures on the right and warnings tinted.
fn html_blocks(blocks: &[Block]) -> String {
    let mut out = String::new();
    let mut in_list = false;
    for b in blocks {
        if in_list && !matches!(b, Block::Bullet(_)) {
            out.push_str("</ul>");
            in_list = false;
        }
        match b {
            Block::Para(t) => {
                out.push_str(&format!("<p>{}</p>", html_runs(t).replace('\n', "<br>")))
            }
            Block::Heading(_, t) => out.push_str(&format!("<h4>{}</h4>", html_runs(t))),
            Block::Bullet(t) => {
                if !in_list {
                    out.push_str("<ul>");
                    in_list = true;
                }
                out.push_str(&format!("<li>{}</li>", html_runs(t)));
            }
            Block::Numbered(t) => {
                let (n, rest) = t.split_once(". ").unwrap_or(("", t));
                out.push_str(&format!(
                    "<p class=\"numbered\"><span class=\"num\">{}</span><span>{}</span></p>",
                    esc(n),
                    html_runs(rest)
                ));
            }
            Block::Table(rows) => {
                let Some((head, rest)) = rows.split_first() else {
                    continue;
                };
                out.push_str("<table class=\"inner\"><thead><tr>");
                for h in head {
                    out.push_str(&format!("<th>{}</th>", esc(&plain(h))));
                }
                out.push_str("</tr></thead><tbody>");
                for r in rest {
                    out.push_str("<tr>");
                    for i in 0..head.len().max(r.len()) {
                        let c = r.get(i).map(String::as_str).unwrap_or("");
                        let mut class = Vec::new();
                        if is_figure(c) {
                            class.push("fig");
                        }
                        if is_warning(c) {
                            class.push("warn");
                        }
                        let class = if class.is_empty() {
                            String::new()
                        } else {
                            format!(" class=\"{}\"", class.join(" "))
                        };
                        out.push_str(&format!("<td{class}>{}</td>", html_runs(c)));
                    }
                    out.push_str("</tr>");
                }
                out.push_str("</tbody></table>");
            }
            Block::Code(lines) => out.push_str(&format!("<pre>{}</pre>", esc(&lines.join("\n")))),
            Block::Rule => out.push_str("<hr>"),
        }
    }
    if in_list {
        out.push_str("</ul>");
    }
    out
}

/// The answer as a web page laid out as the AI window shows it, in its design, made to
/// print (the PDF is this page printed). Everything in it is escaped and its policy loads
/// nothing.
pub(crate) fn report_html(r: &WordReport) -> String {
    let d = &r.design;
    // The page's language, for screen readers and hyphenation (always "ko" before).
    let lang = if r.text.chars().any(|c| ('가'..='힣').contains(&c)) {
        "ko"
    } else {
        "en"
    };
    let (title, sections) = sections(&r.text, &r.words[0]);
    let title = title.unwrap_or_else(|| r.fallback_title.clone());
    let kind = match d.band_kind {
        Band::Solid => "solid",
        Band::Rule => "rule",
        Band::Side => "side",
    };
    let mut body = format!(
        "<header class=\"band {kind}\"><h1>{}</h1><div class=\"by\">{}</div></header>",
        esc(&title),
        esc(&r.byline)
    );
    if !r.facts.is_empty() {
        body.push_str("<table class=\"facts\"><tbody>");
        for pair in r.facts.chunks(2) {
            body.push_str("<tr>");
            for i in 0..2 {
                let (k, v) = pair.get(i).cloned().unwrap_or_default();
                body.push_str(&format!("<th>{}</th><td>{}</td>", esc(&k), esc(&v)));
            }
            body.push_str("</tr>");
        }
        body.push_str("</tbody></table>");
    }
    if !sections.is_empty() {
        body.push_str(&format!(
            "<table class=\"report\"><thead><tr><th class=\"sec\">{}</th><th>{}</th></tr></thead><tbody>",
            esc(&r.words[1]),
            esc(&r.words[2])
        ));
        for s in &sections {
            body.push_str(&format!(
                "<tr><th class=\"sec\" scope=\"row\">{}</th><td>{}</td></tr>",
                esc(&s.title),
                html_blocks(&s.blocks)
            ));
        }
        body.push_str("</tbody></table>");
    }
    if !r.sources.is_empty() {
        body.push_str(&format!(
            "<h2 class=\"src-title\">{}</h2><table class=\"src\"><thead><tr><th class=\"n\">{}</th><th>{}</th><th class=\"d\">{}</th><th>{}</th></tr></thead><tbody>",
            esc(&r.words[3]),
            esc(&r.words[4]),
            esc(&r.words[5]),
            esc(&r.words[6]),
            esc(&r.words[7])
        ));
        for (n, s) in r.sources.iter().enumerate() {
            // Only web addresses become links.
            let address = if s.url.starts_with("https://") || s.url.starts_with("http://") {
                format!("<a href=\"{0}\">{0}</a>", esc(&s.url))
            } else {
                esc(&s.url)
            };
            let old = if s.old {
                " class=\"d warn\""
            } else {
                " class=\"d\""
            };
            body.push_str(&format!(
                "<tr><td class=\"n\">{}</td><td>{}</td><td{old}>{}</td><td>{address}</td></tr>",
                n + 1,
                esc(&s.title),
                esc(&s.date)
            ));
        }
        body.push_str("</tbody></table>");
    }
    let stripe = if d.stripes { d.stripe } else { [255, 255, 255] };
    let style = [
        ("@band_text@", hex(d.band_text)),
        ("@header_text@", hex(d.header_text)),
        ("@band@", hex(d.band)),
        ("@header@", hex(d.header)),
        ("@tint@", hex(d.tint)),
        ("@mark@", hex(d.mark)),
        ("@stripe@", hex(stripe)),
        ("@line@", hex(d.line)),
        ("@warn@", hex(d.warn)),
        ("@text@", hex(d.text)),
        ("@font@", d.typeface.css().to_string()),
        ("@radius@", d.radius.to_string()),
        ("@small_radius@", (d.radius / 2).to_string()),
        ("@title@", format!("{:.1}", d.title_pt)),
        ("@body@", format!("{:.1}", d.body_pt)),
        ("@small@", format!("{:.1}", d.body_pt - 1.0)),
        ("@pad_v@", format!("{:.1}", d.pad)),
        ("@pad_h@", format!("{:.1}", d.pad * 1.45)),
    ]
    .iter()
    .fold(PAGE_STYLE.to_string(), |s, (k, v)| s.replace(k, v));
    format!(
        "<!doctype html>\n<html lang=\"{lang}\"><head><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\"><title>{}</title><style>{style}</style></head><body>\n{body}\n</body></html>\n",
        esc(&title)
    )
}

/// The page's look; `@name@` are the design's parts. The report table's own header and
/// rows are reached by child selectors, so the tables inside its cells keep their own.
const PAGE_STYLE: &str = "\
@page{size:A4;margin:16mm 14mm}\
*{box-sizing:border-box;-webkit-print-color-adjust:exact;print-color-adjust:exact}\
body{font-family:@font@;color:#@text@;font-size:@body@pt;line-height:1.55;max-width:900px;margin:24px auto;padding:0 16px}\
@media print{body{margin:0;max-width:none;padding:0}}\
.band{padding:18px 22px;margin-bottom:14px;border-radius:@radius@px;color:#@band_text@}\
.band.solid{background:#@band@}\
.band.rule{background:#fff;border-bottom:5px solid #@band@;border-radius:0;padding:10px 2px 12px}\
.band.side{background:#@band@;border-left:8px solid #@mark@}\
.band h1{margin:0 0 6px;font-size:@title@pt;line-height:1.3}\
.band .by{font-size:@small@pt;opacity:.9}\
table{border-collapse:collapse;width:100%;margin-bottom:14px}\
th,td{border:1px solid #@line@;padding:@pad_v@px @pad_h@px;vertical-align:top;text-align:left}\
thead{display:table-header-group}\
tr{break-inside:avoid;page-break-inside:avoid}\
.facts th{background:#@tint@;width:16%;white-space:nowrap}\
.facts tr:nth-child(even) td{background:#@stripe@}\
.report>thead>tr>th{background:#@header@;color:#@header_text@}\
.report th.sec{width:22%}\
.report>tbody>tr>th.sec{background:#@tint@;border-left:4px solid #@mark@}\
.report>tbody>tr:nth-child(even)>td{background:#@stripe@}\
.report td p{margin:0 0 4px}\
ul{margin:0 0 4px;padding:0;list-style:none}\
li{padding-left:16px;text-indent:-16px;margin-bottom:3px}\
li::before{content:'\\2022';color:#@mark@;font-weight:700;display:inline-block;width:16px;text-indent:0}\
p.numbered{display:flex;gap:8px;align-items:flex-start}\
.num{flex:none;min-width:20px;padding:0 6px;border-radius:9px;background:#@header@;color:#@header_text@;font-size:@small@pt;font-weight:700;text-align:center;line-height:18px;margin-top:2px}\
h4{color:#@mark@;margin:6px 0 2px;font-size:@body@pt}\
table.inner{margin:4px 0 6px;font-size:@small@pt;background:#fff}\
table.inner>thead>tr>th{background:#@tint@;color:#@text@}\
table.inner>tbody>tr:nth-child(even)>td{background:#@stripe@}\
table.inner>tbody>tr>td{background:#fff}\
td.fig{text-align:right;white-space:nowrap}\
table.inner>tbody>tr>td.warn,td.warn{background:#@warn@}\
pre{background:#@stripe@;border:1px solid #@line@;border-radius:@small_radius@px;padding:8px;white-space:pre-wrap;font-size:@small@pt}\
.src-title{color:#@mark@;font-size:12pt;margin:18px 0 6px}\
.src>thead>tr>th{background:#@tint@}\
.src>tbody>tr:nth-child(even)>td{background:#@stripe@}\
.src td.n{color:#@mark@;font-weight:700;width:36px}\
.src td.d{width:18%;color:#666}\
.src>tbody>tr>td.d.warn{background:#@warn@}\
a{color:#0563C1;word-break:break-all}\
";

/// The answer as a PDF: the web page printed by Edge.
pub(crate) fn report_pdf(r: &WordReport) -> Result<Vec<u8>, String> {
    crate::filegen::pdf_from_html(&report_html(r))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C8: the rows of a long table that are out of sight take their room and nothing else,
    /// and the table is as high as with all of them drawn.
    #[test]
    fn rows_out_of_sight_are_not_laid_out_again() {
        let rows: Vec<String> = (0..400)
            .map(|i| format!("| 행 {i} | {} |", "긴 글 ".repeat(i % 40)))
            .collect();
        let text = format!("| a | b |\n|---|---|\n{}\n", rows.join("\n"));
        let blocks = crate::filegen::blocks(&text);
        let pal = crate::theme::palette(crate::theme::Theme::default());
        let ctx = egui::Context::default();
        // How high it comes out, and how many texts are laid out.
        let frame = || {
            let mut high = 0.0;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600.0, 400.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    words(ui, &pal, 14.0, &blocks);
                    high = ui.min_rect().height();
                });
            });
            out.textures_delta.clear();
            (high, ctx.fonts(|f| f.num_galleys_in_cache()))
        };
        let (first, all) = frame();
        let (_, _) = frame();
        let (later, some) = frame();
        assert_eq!(first, later);
        assert!(all > 400 && some < 100, "{all} then {some}");
    }

    /// A10 (2026-11-25): the English verdict is a warning too, "다름" only as a verdict.
    #[test]
    fn warnings_are_read_in_either_language() {
        for w in [
            "unverified",
            "Unverified",
            "다름",
            "다름 ⚠",
            "확인 불가",
            "contradicted ⚠",
        ] {
            assert!(is_warning(w), "{w}");
        }
        for ok in ["다름없다", "confirmed", "맞음"] {
            assert!(!is_warning(ok), "{ok}");
        }
    }

    #[test]
    fn a_report_is_read_into_a_title_and_its_sections() {
        let text = "# 커피 가격 보고서\n\n앞글.\n\n## 요약\n\n짧게 **중요**.\n\n## 핵심 수치\n\n| 항목 | 값 |\n|---|---|\n| 라떼 | 4,500원 |\n\n### 세부\n\n- 하나\n\n## 빈 절\n\n---\n\n## 권고 사항\n\n1. 올린다\n";
        let (title, secs) = sections(text, "개요");
        assert_eq!(title.as_deref(), Some("커피 가격 보고서"));
        let names: Vec<&str> = secs.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(
            names,
            ["개요", "요약", "핵심 수치", "권고 사항"],
            "the empty one left out"
        );
        assert_eq!(
            secs[2].blocks[0],
            Block::Table(vec![
                vec!["항목".to_string(), "값".to_string()],
                vec!["라떼".to_string(), "4,500원".to_string()],
            ])
        );
        assert_eq!(
            secs[2].blocks[1],
            Block::Heading(3, "세부".into()),
            "kept inside"
        );
        assert_eq!(secs[3].blocks, [Block::Numbered("1. 올린다".into())]);
        // No heading at all: one intro row, no title.
        let (title, secs) = sections("그냥 글", "개요");
        assert!(title.is_none());
        assert_eq!(secs.len(), 1);
    }

    /// The parts of a Word file, by name.
    fn unzip(bytes: &[u8]) -> std::collections::HashMap<String, String> {
        use std::io::Read as _;
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        (0..z.len())
            .map(|i| {
                let mut f = z.by_index(i).unwrap();
                let mut s = String::new();
                f.read_to_string(&mut s).unwrap();
                (f.name().unwrap().to_string(), s)
            })
            .collect()
    }

    /// The Word file is laid out as the view: the band in the accent, the facts, the
    /// section table with its header repeated, the inner table's figures on the right and
    /// its warning tinted, the sources linked; Korean and digits not spaced apart.
    #[test]
    fn a_report_is_written_to_word_as_the_view_lays_it_out() {
        let r = WordReport {
            fallback_title: "보고".into(),
            byline: "AI 보고서 · 가격 · 2026-11-24".into(),
            facts: vec![("종류".into(), "AI 보고서".into()), ("모델".into(), "A & <B>".into())],
            text: "# 가격 보고서\n\n## 요약\n\n**중요**한 글 & <태그>\n\n## 수치\n\n| 메뉴 | 값 | 판정 |\n|---|---|---|\n| 라떼 | 4,500원 | 다름 ⚠ |\n\n## 권고\n\n1. 올린다\n- 점검\n".into(),
            sources: vec![SourceRow {
                title: "출처 글".into(),
                url: "https://example.test/a?b=1&c=2".into(),
                date: "2024-03-10".into(),
                old: true,
            }],
            words: ["개요", "항목", "내용", "출처", "#", "제목", "날짜", "주소"].map(str::to_string),
            design: crate::reportdesign::Design::from_accent(
                [0, 100, 224],
                [0, 100, 224],
                crate::reportdesign::Preset::Auto,
            ),
        };
        let parts = unzip(&report_docx(&r).unwrap());
        let doc = &parts["word/document.xml"];
        let rels = &parts["word/_rels/document.xml.rels"];
        // Band: the title in white on the accent.
        assert!(doc.contains("w:fill=\"0064E0\""));
        assert!(doc.contains(">가격 보고서</w:t>"));
        // Facts and the section table, its header row repeated on each page.
        assert!(doc.contains(">종류</w:t>") && doc.contains(">AI 보고서</w:t>"));
        assert!(doc.contains("<w:tblHeader/></w:trPr><w:tc><w:tcPr><w:tcW w:w=\"2100\""));
        assert!(doc.contains(">요약</w:t>") && doc.contains(">수치</w:t>"));
        // Bold kept, text escaped.
        let bold = doc.find(">중요</w:t>").unwrap();
        let start = doc[..bold].rfind("<w:r>").unwrap();
        assert!(doc[start..bold].contains("<w:b/>"), "bold kept");
        assert!(doc.contains("한 글 &amp; &lt;태그&gt;"));
        // The inner table: a figure on the right, a warning tinted.
        let figure = doc.find(">4,500원</w:t>").unwrap();
        assert!(
            doc[..figure]
                .rfind("<w:p>")
                .is_some_and(|p| doc[p..figure].contains("<w:jc w:val=\"right\"/>"))
        );
        let warning = doc.find(">다름 ⚠</w:t>").unwrap();
        let cell = doc[..warning].rfind("<w:tc>").unwrap();
        assert!(doc[cell..warning].contains("w:fill=\"FDE3D0\""));
        // A table in a cell is followed by a paragraph before the cell ends.
        assert!(!doc.contains("</w:tbl></w:tc>"));
        // No empty paragraph added to a cell that ends with one already.
        assert!(!doc.contains("<w:p><w:pPr><w:spacing w:after=\"0\"/></w:pPr></w:p></w:tc>"));
        assert!(
            doc.contains(">A &amp; &lt;B&gt;</w:t>"),
            "plain runs escaped too"
        );
        // Numbered and bulleted.
        assert!(doc.contains("> 1 </w:t>") && doc.contains(">•\t</w:t>"));
        // The source: its old date tinted, its address a link whose & is escaped.
        assert!(doc.contains("<w:hyperlink r:id=\"rIdL0\">"));
        assert!(rels.contains("Id=\"rIdL0\"") && rels.contains("TargetMode=\"External\""));
        assert!(rels.contains("https://example.test/a?b=1&amp;c=2"));
        assert!(parts["word/styles.xml"].contains("<w:autoSpaceDN w:val=\"0\"/>"));
        // Every row kept on its page.
        assert_eq!(
            doc.matches("<w:tr>").count(),
            doc.matches("<w:cantSplit/>").count()
        );
    }

    fn sample(design: Design) -> WordReport {
        WordReport {
            fallback_title: "보고".into(),
            byline: "AI 보고서 · 가격".into(),
            facts: vec![("종류".into(), "AI 보고서".into())],
            text: "# 제목 <script>alert(1)</script>\n\n## 요약\n\n글\n\n## 수치\n\n| 메뉴 | 값 |\n|---|---|\n| 라떼 | 4,500원 |\n| 우유 | 다름 ⚠ |\n\n1. 올린다\n".into(),
            sources: vec![
                SourceRow {
                    title: "글".into(),
                    url: "https://example.test/a?b=1&c=2".into(),
                    date: "2024-03-10".into(),
                    old: true,
                },
                SourceRow {
                    title: "기억".into(),
                    url: "javascript:alert(1)".into(),
                    date: "—".into(),
                    old: false,
                },
            ],
            words: ["개요", "항목", "내용", "출처", "#", "제목", "날짜", "주소"].map(str::to_string),
            design,
        }
    }

    /// A design reaches the Word file whole: its band kind, colours, typeface and sizes.
    #[test]
    fn the_word_file_takes_the_whole_design() {
        use crate::reportdesign::Preset;
        let mut d = Preset::SlateMinimal.design();
        d.body_pt = 12.0;
        d.title_pt = 26.0;
        d.stripes = false;
        let parts = unzip(&report_docx(&sample(d.clone())).unwrap());
        let doc = &parts["word/document.xml"];
        // Underline band: no fill, a thick rule in the band colour.
        assert!(
            doc.contains(
                "<w:bottom w:val=\"single\" w:sz=\"36\" w:space=\"0\" w:color=\"334155\"/>"
            )
        );
        assert!(doc.contains("<w:sz w:val=\"52\"/>"), "title 26 pt");
        assert!(
            parts["word/styles.xml"].contains("<w:sz w:val=\"24\"/>"),
            "body 12 pt"
        );
        assert!(!doc.contains(&hex(d.stripe)), "no stripes");
        assert!(doc.contains(&format!("w:fill=\"{}\"", hex(d.header))));
        // A serif design names its font.
        let parts = unzip(&report_docx(&sample(Preset::IvoryClassic.design())).unwrap());
        assert!(parts["word/styles.xml"].contains("w:ascii=\"Batang\""));
        // Side band: a wide bar in the mark colour on its left.
        let ivory = Preset::IvoryClassic.design();
        assert!(parts["word/document.xml"].contains(&format!(
            "<w:left w:val=\"single\" w:sz=\"48\" w:space=\"0\" w:color=\"{}\"/>",
            hex(ivory.mark)
        )));
    }

    /// The web page (and so the PDF) is drawn in the design, everything escaped, only web
    /// addresses linked, and the inner tables keep their own header colours.
    #[test]
    fn the_web_page_is_drawn_in_the_design_and_escaped() {
        use crate::reportdesign::Preset;
        let d = Preset::MidnightGold.design();
        let page = report_html(&sample(d.clone()));
        assert!(page.contains("<header class=\"band solid\">"));
        // A10: the page says its language.
        assert!(page.contains("<html lang=\"ko\">"));
        let mut english = sample(d.clone());
        english.text = "# Report\n\n## Summary\nAll good.\nOwner: Kim".to_string();
        let english = report_html(&english);
        assert!(english.contains("<html lang=\"en\">"));
        // A line of its own stays one (12-24).
        assert!(english.contains("<p>All good.<br>Owner: Kim</p>"));
        assert!(page.contains(&format!(".band.solid{{background:#{}}}", hex(d.band))));
        assert!(page.contains(d.typeface.css()));
        assert!(
            !page.contains("@band@") && !page.contains("@mark@"),
            "every part filled"
        );
        assert!(page.contains("&lt;script&gt;") && !page.contains("<script>"));
        assert!(page.contains("<a href=\"https://example.test/a?b=1&amp;c=2\">"));
        assert!(
            !page.contains("href=\"javascript"),
            "only web addresses link"
        );
        assert!(page.contains("<td class=\"fig\">4,500원</td>"));
        assert!(page.contains("<td class=\"warn\">다름 ⚠</td>"));
        assert!(page.contains("<td class=\"d warn\">2024-03-10</td>"));
        assert!(
            page.contains(".report>thead>tr>th{"),
            "the inner tables keep their header"
        );
        assert!(page.contains("default-src 'none'"));
        let rule = report_html(&sample(Preset::SlateMinimal.design()));
        assert!(rule.contains("<header class=\"band rule\">"));
    }

    /// The PDF is the page printed (Edge).
    #[test]
    fn the_pdf_is_the_page_printed() {
        let pdf = report_pdf(&sample(crate::reportdesign::Preset::Sapphire.design())).unwrap();
        assert!(pdf.starts_with(b"%PDF"));
    }

    /// Word refuses a cell that does not end with a paragraph: an empty one or one that
    /// ends with a table gets one.
    #[test]
    fn a_word_cell_always_ends_with_a_paragraph() {
        assert!(cell(100, "FFFFFF", "", None).ends_with("</w:p></w:tc>"));
        assert!(cell(100, "FFFFFF", "<w:tbl></w:tbl>", None).ends_with("</w:p></w:tc>"));
        let one = cell(100, "FFFFFF", "<w:p/><w:p>x</w:p>", None);
        assert_eq!(
            one.matches("<w:p").count(),
            2,
            "nothing added after a paragraph"
        );
    }

    #[test]
    fn figures_line_up_and_warnings_are_seen() {
        assert!(is_figure("4,500원") && is_figure("28%") && is_figure("$1.2"));
        assert!(!is_figure("라떼") && !is_figure("") && !is_figure("2026년 계획"));
        assert!(!is_figure("—") && !is_figure("만원"), "no digit, no figure");
        assert!(is_warning("⚠ 오래된 값") && is_warning("확인 불가"));
        assert!(is_warning("다름 ⚠") && is_warning("contradicted") && !is_warning("맞음"));
        // I8: the verdicts as the fact check asks for them in every language.
        for lang in crate::i18n::Lang::ALL {
            let t = |k| crate::i18n::t(lang, k);
            assert!(
                is_warning(t("확인 불가")) && is_warning(t("다름 ⚠")),
                "{lang:?}"
            );
            assert!(!is_warning(t("맞음")), "{lang:?}: {}", t("맞음"));
        }
        let w = column_widths(
            &[vec!["a".into(), "긴 설명이 들어가는 칸입니다".into()]],
            300.0,
        );
        assert!((w.iter().sum::<f32>() - 300.0).abs() < 0.01);
        assert!(w[1] > w[0]);
    }

    /// K11 (2026-11-25 evening): "다름" as a model writes it is a warning.
    #[test]
    fn a_written_differs_is_a_warning() {
        for w in ["**다름**", "다름 (2023 기준)", "예상과 다름"] {
            assert!(is_warning(w), "{w}");
        }
        for ok in ["다름 아닌 결과", "다름아니라"] {
            assert!(!is_warning(ok), "{ok}");
        }
    }
}
