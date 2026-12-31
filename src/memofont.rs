//! How memo text looks: the installed-font list, loading a font when a memo uses it, and the
//! "text format" window.
//!
//! A document stores only a font's family name; it is looked up among the fonts installed on
//! this PC and never used as a path. egui panics on a family it does not know and on a font
//! file it cannot parse, so a family is drawn only once egui has it, and every file is checked
//! with the same parser egui uses before it gets there.

use crate::i18n::{Lang, t};
use crate::node::{MEMO_SIZE_MAX, MEMO_SIZE_MIN, MemoStyle, NOTE_TEXT_SIZE, TextAlign};
use crate::state::App;
use crate::theme::INK;
use eframe::egui::{
    self, Color32, FontData, FontDefinitions, FontFamily, FontId, TextFormat, text::LayoutJob,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

/// Family and font-data names of loaded memo fonts start with this.
const FONT_KEY_PREFIX: &str = "memo:";
/// Larger files are skipped: a font in use stays in memory.
const MAX_FONT_FILE: u64 = 64 * 1024 * 1024;
/// How deep font folders are searched.
const MAX_FOLDER_DEPTH: usize = 4;
/// Text colors offered as one click (the color button picks any other).
const MEMO_INKS: [[u8; 3]; 7] = [
    [31, 41, 55],
    [107, 114, 128],
    [220, 38, 38],
    [217, 119, 6],
    [22, 163, 74],
    [37, 99, 235],
    [147, 51, 234],
];

/// Sizes offered on a note's editing bar.
const MEMO_SIZE_PRESETS: [f32; 15] = [
    8.0, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 36.0, 48.0, 72.0,
];
/// About how tall the editing bar is, to tell whether it fits above its note.
const NOTE_BAR_HEIGHT: f32 = 40.0;

/// Which memo the format window edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoTarget {
    Note(usize),
    Card(usize),
}

impl MemoTarget {
    fn selection_key(self) -> egui::Id {
        match self {
            Self::Note(id) => egui::Id::unique(("memo-selection", "note", id)),
            Self::Card(id) => egui::Id::unique(("memo-selection", "card", id)),
        }
    }

    /// The cursor or the selection it had when it was last typed in (`keep_selection`).
    fn selection(self, ctx: &egui::Context) -> Option<egui::text::CCursorRange> {
        ctx.data(|d| d.get_temp(self.selection_key()))
    }
}

/// One installed font family.
#[derive(Clone, Debug, PartialEq)]
pub struct FontEntry {
    /// English family name: what a document stores, the same on every Windows language.
    pub name: String,
    /// Korean family name, when the font has one.
    pub korean: Option<String>,
    path: PathBuf,
    index: u32,
}

impl FontEntry {
    fn label(&self, lang: Lang) -> &str {
        match (&self.korean, lang) {
            (Some(k), Lang::Ko) => k,
            _ => &self.name,
        }
    }

    fn matches(&self, lowercase_query: &str) -> bool {
        self.name.to_lowercase().contains(lowercase_query)
            || self
                .korean
                .as_ref()
                .is_some_and(|k| k.to_lowercase().contains(lowercase_query))
    }
}

enum FontMsg {
    Catalog(Vec<FontEntry>),
    Loaded(String, FontData),
    Failed(String),
}

/// Installed fonts (read once, off the UI thread) and the loads in progress.
pub struct MemoFonts {
    catalog: Option<Vec<FontEntry>>,
    scanning: bool,
    loading: HashSet<String>,
    /// Not installed here, or unreadable: drawn in the default font, not tried again.
    missing: HashSet<String>,
    /// Asked for this frame but not in egui yet.
    wanted: HashSet<String>,
    tx: Sender<FontMsg>,
    rx: Receiver<FontMsg>,
    pub(crate) filter: String,
    /// The pointer is still down on the change that took the last undo step.
    undo_held: bool,
}

/// The font search box of one place the font list shows (see `MemoFonts::font_list`).
pub(crate) fn font_filter_id(salt: &'static str) -> egui::Id {
    egui::Id::unique(("memo-font-filter", salt))
}

impl Default for MemoFonts {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            catalog: None,
            scanning: false,
            loading: HashSet::new(),
            missing: HashSet::new(),
            wanted: HashSet::new(),
            tx,
            rx,
            filter: String::new(),
            undo_held: false,
        }
    }
}

impl MemoFonts {
    /// The font for a memo: `default_px` when no size is set, else its size at zoom `z`.
    /// A font egui does not have yet is asked for, and the default is used until it arrives.
    pub fn font_id(
        &mut self,
        ctx: &egui::Context,
        style: &MemoStyle,
        default_px: f32,
        z: f32,
    ) -> FontId {
        let px = style.clean_size().map_or(default_px, |s| s * z);
        FontId::new(px, self.family(ctx, &style.font))
    }

    fn family(&mut self, ctx: &egui::Context, name: &str) -> FontFamily {
        if name.is_empty() {
            return FontFamily::Proportional;
        }
        let family = FontFamily::Name(font_key(name).into());
        if ctx.fonts(|f| f.families().contains(&family)) {
            family
        } else {
            self.wanted.insert(name.to_string());
            FontFamily::Proportional
        }
    }

    #[cfg(all(test, target_os = "windows"))]
    pub(crate) fn has_catalog(&self) -> bool {
        self.catalog.is_some()
    }

    #[cfg(test)]
    pub(crate) fn scan_started(&self) -> bool {
        self.scanning || self.catalog.is_some()
    }

    /// Skips the folder scan: this PC's Malgun Gothic is the whole list.
    #[cfg(all(test, target_os = "windows"))]
    pub(crate) fn use_catalog_of_malgun(&mut self) {
        let path = Path::new(&std::env::var("WINDIR").unwrap()).join("Fonts/malgun.ttf");
        self.catalog = Some(faces_in(&std::fs::read(&path).unwrap(), &path));
    }

    fn start_scan(&mut self) {
        if self.catalog.is_some() || self.scanning {
            return;
        }
        let tx = self.tx.clone();
        self.scanning = crate::aside::spawn("memo-fonts", move || {
            // A font it cannot read must not leave the list waiting for good.
            let list = std::panic::catch_unwind(|| scan(&font_dirs())).unwrap_or_default();
            let _ = tx.send(FontMsg::Catalog(list));
        });
    }

    fn start_load(&mut self, name: String) {
        if self.loading.contains(&name) || self.missing.contains(&name) {
            return;
        }
        let entry = self
            .catalog
            .as_ref()
            .and_then(|list| list.iter().find(|e| e.name == name))
            .cloned();
        let Some(entry) = entry else {
            self.missing.insert(name);
            return;
        };
        let tx = self.tx.clone();
        let started = crate::aside::spawn("memo-font", move || {
            let msg = match load_face(&entry.path, entry.index) {
                Some(data) => FontMsg::Loaded(entry.name, data),
                None => FontMsg::Failed(entry.name),
            };
            let _ = tx.send(msg);
        });
        if started {
            self.loading.insert(name);
        }
    }

    /// Once a frame: takes finished work, starts what memos asked for, and hands new fonts to
    /// egui. Fonts no memo uses any more (`in_use`) are dropped then, so trying many fonts
    /// does not keep them all in memory.
    pub fn pump(&mut self, ctx: &egui::Context, in_use: impl FnOnce() -> HashSet<String>) {
        let mut loaded = Vec::new();
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                FontMsg::Catalog(list) => {
                    self.catalog = Some(list);
                    self.scanning = false;
                }
                FontMsg::Loaded(name, data) => {
                    self.loading.remove(&name);
                    loaded.push((name, data));
                }
                FontMsg::Failed(name) => {
                    self.loading.remove(&name);
                    self.missing.insert(name);
                }
            }
        }
        for name in std::mem::take(&mut self.wanted) {
            if self.catalog.is_some() {
                self.start_load(name);
            } else {
                self.start_scan();
            }
        }
        if !loaded.is_empty() {
            let mut defs = ctx.fonts(|f| f.definitions().clone());
            register_fonts(&mut defs, loaded, &in_use());
            ctx.set_fonts(defs);
            ctx.request_repaint();
        }
        if self.scanning || !self.loading.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// `lines`: how many lines the memo has to put on a side (None: a table, whose cells have
    /// their own), and those the cursor or the selection is on.
    fn controls(
        &mut self,
        ui: &mut egui::Ui,
        lang: Lang,
        style: &mut MemoStyle,
        default: f32,
        lines: Option<(usize, Option<[usize; 2]>)>,
    ) {
        ui.horizontal(|ui| {
            let mut toggle = |on: &mut bool, label: egui::RichText, tip: &str| {
                if ui.selectable_label(*on, label).on_hover_text(tip).clicked() {
                    *on = !*on;
                }
            };
            toggle(
                &mut style.bold,
                egui::RichText::new("B").strong(),
                t(lang, "굵게"),
            );
            toggle(
                &mut style.italic,
                egui::RichText::new("I").italics(),
                t(lang, "기울임"),
            );
            toggle(
                &mut style.underline,
                egui::RichText::new("U").underline(),
                t(lang, "밑줄"),
            );
            toggle(
                &mut style.strike,
                egui::RichText::new("S").strikethrough(),
                t(lang, "취소선"),
            );
            if let Some((count, _)) = lines {
                ui.separator();
                let now = style.side_of([0, count.saturating_sub(1)]);
                if let Some(to) = align_buttons(ui, lang, t(lang, "정렬"), now, "") {
                    style.align_all(to);
                }
            }
        });
        // One line of several: which ones is said, as the cursor is not seen from here.
        if let Some((count, Some(at))) = lines
            && count > 1
        {
            let name = if at[0] == at[1] {
                t(lang, "{n}번째 줄").replace("{n}", &(at[0] + 1).to_string())
            } else {
                t(lang, "{a}~{b}번째 줄")
                    .replace("{a}", &(at[0] + 1).to_string())
                    .replace("{b}", &(at[1] + 1).to_string())
            };
            ui.horizontal(|ui| {
                ui.label(&name);
                if let Some(to) =
                    align_buttons(ui, lang, &name, style.side_of(at), t(lang, LINES_TIP))
                {
                    style.align_lines(at, count, to);
                }
            });
        }
        ui.horizontal(|ui| {
            ui.label(t(lang, "크기"));
            let was = style.clean_size().unwrap_or(default);
            let mut size = was;
            if ui
                .small_button("−")
                .on_hover_text(t(lang, "글자 작게"))
                .clicked()
            {
                size -= 1.0;
            }
            ui.add(
                egui::DragValue::new(&mut size)
                    .range(MEMO_SIZE_MIN..=MEMO_SIZE_MAX)
                    .speed(0.25)
                    .max_decimals(1),
            );
            if ui
                .small_button("+")
                .on_hover_text(t(lang, "글자 크게"))
                .clicked()
            {
                size += 1.0;
            }
            if size != was {
                style.size = Some(size.clamp(MEMO_SIZE_MIN, MEMO_SIZE_MAX));
            }
            if style.size.is_some() && ui.small_button(t(lang, "기본")).clicked() {
                style.size = None;
            }
        });
        ui.horizontal(|ui| {
            ui.label(t(lang, "글자색"));
            for c in MEMO_INKS {
                let (sw, resp) =
                    ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
                ui.painter()
                    .rect_filled(sw, 3.0, Color32::from_rgb(c[0], c[1], c[2]));
                // An edge in the window's text color: the dark ink was the window's own
                // color in Storm (about 1:1) and its swatch was not there.
                ui.painter().rect_stroke(
                    sw,
                    3.0,
                    egui::Stroke::new(1.0_f32, ui.visuals().text_color().gamma_multiply(0.6)),
                    egui::StrokeKind::Inside,
                );
                if style.color == Some(c) {
                    ui.painter().rect_stroke(
                        sw,
                        3.0,
                        egui::Stroke::new(2.0_f32, ui.visuals().strong_text_color()),
                        egui::StrokeKind::Outside,
                    );
                }
                if resp.clicked() {
                    style.color = Some(c);
                }
            }
            let [r, g, b, _] = INK.to_array();
            let mut rgb = style.color.unwrap_or([r, g, b]);
            if egui::color_picker::color_edit_button_srgb(ui, &mut rgb).changed() {
                style.color = Some(rgb);
            }
            if style.color.is_some() && ui.small_button(t(lang, "기본")).clicked() {
                style.color = None;
            }
        });
        ui.separator();
        ui.label(t(lang, "글꼴"));
        self.font_list(ui, lang, style, "format-window");
        ui.separator();
        if ui.button(t(lang, "기본값으로")).clicked() {
            *style = MemoStyle::default();
        }
    }

    /// The searchable font list. True when a row was clicked. `salt` tells its places apart:
    /// the format window and the editing bar's list can be open together, and one search
    /// box id for both made them fight over focus and typing.
    pub(crate) fn font_list(
        &mut self,
        ui: &mut egui::Ui,
        lang: Lang,
        style: &mut MemoStyle,
        salt: &'static str,
    ) -> bool {
        let mut picked = false;
        match &self.catalog {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(t(lang, "글꼴 목록을 읽는 중…"));
                });
            }
            Some(list) => {
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .id(font_filter_id(salt))
                        .desired_width(f32::INFINITY)
                        .hint_text(t(lang, "글꼴 검색")),
                );
                let query = self.filter.trim().to_lowercase();
                let mut rows: Vec<&FontEntry> = list.iter().filter(|e| e.matches(&query)).collect();
                rows.sort_by_cached_key(|e| e.label(lang).to_lowercase());
                let row_h = ui
                    .text_style_height(&egui::TextStyle::Button)
                    .max(ui.spacing().interact_size.y);
                egui::ScrollArea::vertical()
                    .id_salt("memo-font-list")
                    .max_height(190.0)
                    .auto_shrink([false, false])
                    .show_rows(ui, row_h, rows.len() + 1, |ui, range| {
                        for i in range {
                            let (name, label) = match i.checked_sub(1) {
                                None => ("", t(lang, "기본 글꼴")),
                                Some(r) => (rows[r].name.as_str(), rows[r].label(lang)),
                            };
                            if ui.selectable_label(style.font == name, label).clicked() {
                                style.font = name.to_string();
                                picked = true;
                            }
                        }
                    });
                if !style.font.is_empty() && !list.iter().any(|e| e.name == style.font) {
                    ui.label(
                        egui::RichText::new(
                            t(lang, "이 PC에 없는 글꼴입니다: {name}")
                                .replace("{name}", &style.font),
                        )
                        .small(),
                    );
                }
            }
        }
        picked
    }

    /// The editing bar's font choice. Reading the installed fonts starts when it first opens.
    /// (Its search box is `font_filter_id("note-bar")`.)
    /// True when a font was picked.
    fn font_combo(&mut self, ui: &mut egui::Ui, lang: Lang, style: &mut MemoStyle) -> bool {
        let shown = match &self.catalog {
            _ if style.font.is_empty() => t(lang, "기본 글꼴").to_string(),
            Some(list) => list
                .iter()
                .find(|e| e.name == style.font)
                .map_or(style.font.clone(), |e| e.label(lang).to_string()),
            None => style.font.clone(),
        };
        let mut picked = false;
        egui::ComboBox::from_id_salt("note-bar-font")
            .selected_text(shown)
            .width(150.0)
            .height(280.0)
            .wrap_mode(egui::TextWrapMode::Truncate)
            // The search box is inside: a click on it must not close the list.
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                self.start_scan();
                ui.set_min_width(240.0);
                picked = self.font_list(ui, lang, style, "note-bar");
                if picked {
                    ui.close();
                }
            });
        picked
    }

    /// The editing bar's size: one smaller, the usual sizes, one larger. True when used.
    fn size_row(ui: &mut egui::Ui, lang: Lang, style: &mut MemoStyle) -> bool {
        let was = style.clean_size().unwrap_or(NOTE_TEXT_SIZE);
        let mut size = was;
        let mut used = false;
        if ui
            .small_button("−")
            .on_hover_text(t(lang, "글자 크기 줄이기"))
            .clicked()
        {
            size -= 1.0;
            used = true;
        }
        egui::ComboBox::from_id_salt("note-bar-size")
            .selected_text(format!("{was}"))
            .width(48.0)
            // Every usual size in view, no scrolling.
            .height(420.0)
            .show_ui(ui, |ui| {
                for p in MEMO_SIZE_PRESETS {
                    if ui.selectable_label(p == was, format!("{p}")).clicked() {
                        size = p;
                        used = true;
                    }
                }
            });
        if ui
            .small_button("+")
            .on_hover_text(t(lang, "글자 크기 키우기"))
            .clicked()
        {
            size += 1.0;
            used = true;
        }
        if size != was {
            style.size = Some(size.clamp(MEMO_SIZE_MIN, MEMO_SIZE_MAX));
        }
        used
    }
}

fn note_bar_id() -> egui::Id {
    egui::Id::unique("note-bar")
}

/// Which lines the buttons on the bar put on a side.
const LINES_TIP: &str = "커서가 있는 줄이나 선택한 줄을 정렬합니다.";

/// Left, center, right: where `what` sits, on `now` (None: on several). The side clicked.
pub(crate) fn align_buttons(
    ui: &mut egui::Ui,
    lang: Lang,
    what: &str,
    now: Option<TextAlign>,
    tip: &str,
) -> Option<TextAlign> {
    let mut used = None;
    for (name, side) in [
        ("왼쪽", TextAlign::Left),
        ("가운데", TextAlign::Center),
        ("오른쪽", TextAlign::Right),
    ] {
        let name = format!("{what}: {}", t(lang, name));
        let mut resp = crate::tableview::side_button(ui, &name, side.into(), now == Some(side));
        if !tip.is_empty() {
            resp = resp.on_hover_text(tip);
        }
        if resp.clicked() {
            used = Some(side);
        }
    }
    used
}

/// How many lines a text has, by its line breaks.
fn line_count(text: &str) -> usize {
    text.matches('\n').count() + 1
}

/// The first and last line a cursor or a selection is on. One that ends right after a line
/// break does not take in the next line.
fn touched_lines(range: egui::text::CCursorRange, text: &str) -> [usize; 2] {
    let range = range.as_sorted_char_range();
    let (from, mut to) = (range.start.0, range.end.0);
    if to > from && text.chars().nth(to - 1) == Some('\n') {
        to -= 1;
    }
    let line = |at: usize| text.chars().take(at).filter(|c| *c == '\n').count();
    [line(from), line(to)]
}

/// Keeps the cursor or the selection in a memo's text box while it has the keyboard. egui
/// lets go of a selection once the keyboard is elsewhere, and a press on the bar or in the
/// format window is: of the lines selected only the last was put on a side.
pub(crate) fn keep_selection(ui: &egui::Ui, memo: MemoTarget, resp: &egui::Response) {
    if resp.has_focus()
        && let Some(state) = egui::TextEdit::load_state(ui.ctx(), resp.id)
        && let Some(range) = state.cursor.char_range()
    {
        ui.data_mut(|d| d.insert_temp(memo.selection_key(), range));
    }
}

/// The format of a memo's text. `default_color` is used when the memo has no color.
pub fn memo_format(style: &MemoStyle, font: FontId, default_color: Color32) -> TextFormat {
    let color = style
        .color
        .map_or(default_color, |c| Color32::from_rgb(c[0], c[1], c[2]));
    let line = egui::Stroke::new((font.size / 14.0).max(1.0), color);
    let line_if = |on: bool| if on { line } else { egui::Stroke::NONE };
    TextFormat {
        font_id: font,
        color,
        italics: style.italic,
        underline: line_if(style.underline),
        strikethrough: line_if(style.strike),
        ..Default::default()
    }
}

/// `memo_format` on a fill of its own (the memo paper, a note's color): a picked color that
/// would not read there (amber on the yellow paper, gray on a dark note) moves toward ink.
pub fn memo_format_on(
    style: &MemoStyle,
    font: FontId,
    default_color: Color32,
    fill: Color32,
) -> TextFormat {
    let mut format = memo_format(style, font, default_color);
    let color = crate::theme::readable_over(format.color, &[fill], 4.5);
    if color != format.color {
        format.color = color;
        if format.underline != egui::Stroke::NONE {
            format.underline.color = color;
        }
        if format.strikethrough != egui::Stroke::NONE {
            format.strikethrough.color = color;
        }
    }
    format
}

pub fn memo_job(text: &str, format: TextFormat, wrap_width: f32) -> LayoutJob {
    let mut job = LayoutJob::single_section(text.to_owned(), format);
    job.wrap.max_width = wrap_width;
    job
}

/// The top of a text's place on its side.
pub fn side(align: TextAlign) -> egui::Align2 {
    match align {
        TextAlign::Left => egui::Align2::LEFT_TOP,
        TextAlign::Center => egui::Align2::CENTER_TOP,
        TextAlign::Right => egui::Align2::RIGHT_TOP,
    }
}

/// `memo_job` with its lines on their side. Spaces at a line's end count only while it is
/// typed in: without them a space just typed would show nowhere (the cursor stayed at the
/// last letter), but a wrapped line, which ends in one, stops short of the edge.
pub fn aligned_job(
    text: &str,
    format: TextFormat,
    wrap_width: f32,
    align: TextAlign,
    typing: bool,
) -> LayoutJob {
    let mut job = memo_job(text, format, wrap_width);
    if !align.is_left() {
        job.halign = side(align).x();
        job.keep_trailing_whitespace = typing;
    }
    job
}

/// The side a memo's text box is on: with lines on sides of their own, the left, from which
/// `layout` moves them.
pub fn box_side(style: &MemoStyle) -> egui::Align2 {
    side(if style.lines.is_empty() {
        style.align
    } else {
        TextAlign::Left
    })
}

/// A memo's text laid out `wrap` wide, every line on its side. `was`: the text the sides in
/// `style` are of (`MemoStyle::text_before`), as a key just pressed changed it.
pub fn layout(
    ui: &egui::Ui,
    text: &str,
    format: TextFormat,
    wrap: f32,
    style: &MemoStyle,
    was: &str,
    typing: bool,
) -> Arc<egui::Galley> {
    if style.lines.is_empty() {
        let job = aligned_job(text, format, wrap, style.align, typing);
        return ui.fonts_mut(|f| f.layout_job(job));
    }
    let galley = ui.fonts_mut(|f| f.layout_job(memo_job(text, format, wrap)));
    let mut style = style.clone();
    style.follow(was, text);
    on_own_sides(galley, wrap, &style, typing)
}

/// Moves every row of a text laid out on the left to the side of the line it is part of. The
/// cursor, the selection and a click follow: they are found from the rows. Spaces at a row's
/// end count as in `aligned_job`.
fn on_own_sides(
    galley: Arc<egui::Galley>,
    width: f32,
    style: &MemoStyle,
    typing: bool,
) -> Arc<egui::Galley> {
    let mut galley = Arc::unwrap_or_clone(galley);
    let scale = galley.pixels_per_point;
    let mut mesh = egui::Rect::NOTHING;
    let mut line = 0;
    for row in &mut galley.rows {
        let words = |g: &&egui::epaint::text::Glyph| !g.chr.is_whitespace();
        let from = row.glyphs.iter().find(words).or(row.glyphs.first());
        let to = if typing {
            None
        } else {
            row.glyphs.iter().rfind(words)
        };
        let from = from.map_or(0.0, |g| g.pos.x);
        let to = to.or(row.glyphs.last()).map_or(0.0, |g| g.max_x());
        let x = match style.line(line) {
            TextAlign::Left => row.pos.x,
            TextAlign::Center => (width - from - to) / 2.0,
            TextAlign::Right => width - to,
        };
        // On a whole pixel, as egui puts them: between two the letters blur.
        row.pos.x = (x * scale).round() / scale;
        mesh |= row.visuals.mesh_bounds.translate(row.pos.to_vec2());
        line += usize::from(row.ends_with_newline);
    }
    galley.mesh_bounds = mesh;
    galley.rect.min.x = 0.0;
    galley.rect.max.x = galley.rect.max.x.max(width);
    Arc::new(galley)
}

/// Where a text box painted its words. `galley_pos` is their left edge, while a galley on
/// another side counts from its middle or its right.
pub fn painted_at(output: &egui::text_edit::TextEditOutput) -> egui::Pos2 {
    output.galley_pos - egui::vec2(output.galley.rect.left(), 0.0)
}

/// egui draws the line under letters still being composed (macOS, Linux) as if the words
/// were on the left; the older look, a highlight, follows them.
pub fn compose_on_side(visuals: &mut egui::Visuals, style: &MemoStyle) {
    visuals.ime_composition.legacy_visuals |= !style.align.is_left() || !style.lines.is_empty();
}

/// egui has no font weights and many Korean fonts have no bold face, so bold is the text drawn
/// again, nudged by a fraction of its size. Hangul that falls back to another font thickens too.
pub fn paint_bold(painter: &egui::Painter, pos: egui::Pos2, galley: Arc<egui::Galley>, px: f32) {
    // Words are painted on whole pixels: nudged by less than one, those of some columns fell
    // on themselves and were not bold.
    use egui::emath::GuiRounding as _;
    let pixels = painter.pixels_per_point();
    let nudge = (px * 0.05 * pixels).round().max(1.0) / pixels;
    let pos = egui::pos2(pos.x.round_to_pixels(pixels) + nudge, pos.y);
    painter.galley(pos, galley, Color32::PLACEHOLDER);
}

fn font_key(name: &str) -> String {
    format!("{FONT_KEY_PREFIX}{name}")
}

/// Adds loaded fonts as families that fall back to the app's font (a Latin font still shows
/// Hangul), and drops the memo fonts `keep` does not name.
fn register_fonts(
    defs: &mut FontDefinitions,
    loaded: Vec<(String, FontData)>,
    keep: &HashSet<String>,
) {
    let stale = |key: &str| {
        key.strip_prefix(FONT_KEY_PREFIX)
            .is_some_and(|name| !keep.contains(name))
    };
    defs.font_data.retain(|key, _| !stale(key));
    defs.families
        .retain(|family, _| !matches!(family, FontFamily::Name(key) if stale(key)));
    let fallback = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    for (name, data) in loaded {
        let key = font_key(&name);
        let mut chain = vec![key.clone()];
        chain.extend(fallback.iter().cloned());
        defs.font_data.insert(key.clone(), Arc::new(data));
        defs.families.insert(FontFamily::Name(key.into()), chain);
    }
}

/// A face egui can draw text with. Symbol and emoji fonts have no letters and are left out.
fn usable_face(data: &[u8], index: u32) -> Option<skrifa::FontRef<'_>> {
    let face = skrifa::FontRef::from_index(data, index).ok()?;
    let outlines = [b"glyf", b"CFF ", b"CFF2"]
        .iter()
        .any(|tag| face.table_data(skrifa::Tag::new(tag)).is_some());
    (outlines && maps_letters(&face)).then_some(face)
}

/// 'A' or '가' in one of the font's Unicode character maps, read as they are. skrifa's
/// charmap also looks 'A' up at U+F041 in a symbol map, which let Wingdings into the list.
fn maps_letters(face: &skrifa::FontRef<'_>) -> bool {
    use skrifa::raw::TableProvider as _;
    use skrifa::raw::tables::cmap::PlatformId;
    let Ok(cmap) = face.cmap() else {
        return false;
    };
    cmap.encoding_records().iter().any(|record| {
        let unicode = match record.platform_id() {
            PlatformId::Unicode => true,
            PlatformId::Windows => matches!(record.encoding_id(), 1 | 10),
            _ => false,
        };
        unicode
            && record.subtable(cmap.offset_data()).is_ok_and(|table| {
                table.map_codepoint('A').is_some() || table.map_codepoint('가').is_some()
            })
    })
}

/// Bold or italic by the OS/2 style bits (italic also by a slanted `post` angle).
fn styled(face: &skrifa::FontRef<'_>) -> bool {
    use skrifa::raw::TableProvider as _;
    use skrifa::raw::tables::os2::SelectionFlags;
    let bits = face.os2().map(|os2| os2.fs_selection()).ok();
    let bold = bits.is_some_and(|b| b.contains(SelectionFlags::BOLD));
    let italic = bits.is_some_and(|b| b.contains(SelectionFlags::ITALIC));
    let slanted = face
        .post()
        .is_ok_and(|post| post.italic_angle() != skrifa::raw::types::Fixed::ZERO);
    bold || italic || slanted
}

/// The face's family names: (English or first found, Korean).
fn family_names(face: &skrifa::FontRef<'_>) -> Option<(String, Option<String>)> {
    use skrifa::raw::TableProvider as _;
    const WINDOWS: u16 = 3;
    const WINDOWS_ENGLISH_US: u16 = 0x0409;
    const WINDOWS_KOREAN: u16 = 0x0412;
    let name = face.name().ok()?;
    let (mut english, mut korean, mut first) = (None, None, None);
    for record in name.name_record() {
        // Only Unicode records: a Mac Roman name is a guess at its code page.
        if record.name_id() != skrifa::raw::types::NameId::FAMILY_NAME || !record.is_unicode() {
            continue;
        }
        let Some(text) = record
            .string(name.string_data())
            .ok()
            .map(|s| s.chars().collect::<String>())
            .filter(|s| !s.trim().is_empty())
        else {
            continue;
        };
        let windows = record.platform_id() == WINDOWS;
        if windows && record.language_id() == WINDOWS_ENGLISH_US {
            english.get_or_insert_with(|| text.clone());
        } else if windows && record.language_id() == WINDOWS_KOREAN {
            korean.get_or_insert_with(|| text.clone());
        }
        first.get_or_insert(text);
    }
    let name = english.or(first)?;
    let korean = korean.filter(|k| *k != name);
    Some((name, korean))
}

/// The regular faces in a font file (a `.ttc` holds several families).
fn faces_in(data: &[u8], path: &Path) -> Vec<FontEntry> {
    let count = match skrifa::raw::FileRef::new(data) {
        Ok(skrifa::raw::FileRef::Collection(fonts)) => fonts.len(),
        _ => 1,
    };
    (0..count)
        .filter_map(|index| {
            let face = usable_face(data, index)?;
            if styled(&face) {
                return None;
            }
            let (name, korean) = family_names(&face)?;
            Some(FontEntry {
                name,
                korean,
                path: path.to_path_buf(),
                index,
            })
        })
        .collect()
}

fn load_face(path: &Path, index: u32) -> Option<FontData> {
    let bytes = std::fs::read(path).ok()?;
    usable_face(&bytes, index)?;
    let mut data = FontData::from_owned(bytes);
    data.index = index;
    Some(data)
}

pub(crate) fn font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Ok(windir) = std::env::var("WINDIR") {
            dirs.push(Path::new(&windir).join("Fonts"));
        }
        // Fonts installed for this user only.
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            dirs.push(Path::new(&local).join("Microsoft/Windows/Fonts"));
        }
    }
    #[cfg(target_os = "linux")]
    {
        dirs.push(PathBuf::from("/usr/share/fonts"));
        dirs.push(PathBuf::from("/usr/local/share/fonts"));
        // Fonts installed for this user only.
        if let Some(user) = directories::UserDirs::new() {
            dirs.extend(user.font_dir().map(Path::to_path_buf));
            dirs.push(user.home_dir().join(".fonts"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        dirs.push(PathBuf::from("/System/Library/Fonts"));
        dirs.push(PathBuf::from("/Library/Fonts"));
        // Fonts installed for this user only.
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(Path::new(&home).join("Library/Fonts"));
        }
    }
    dirs
}

fn font_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if depth < MAX_FOLDER_DEPTH {
                font_files(&path, depth + 1, out);
            }
        } else if path.extension().is_some_and(|x| {
            ["ttf", "ttc", "otf", "otc"]
                .iter()
                .any(|known| x.eq_ignore_ascii_case(known))
        }) && entry.metadata().is_ok_and(|m| m.len() <= MAX_FONT_FILE)
        {
            out.push(path);
        }
    }
}

/// Every usable family in the folders, one entry per name.
fn scan(dirs: &[PathBuf]) -> Vec<FontEntry> {
    let mut files = Vec::new();
    for dir in dirs {
        font_files(dir, 0, &mut files);
    }
    files.sort();
    let mut seen = HashSet::new();
    let mut list = Vec::new();
    for path in files {
        let Ok(data) = std::fs::read(&path) else {
            continue;
        };
        for entry in faces_in(&data, &path) {
            if seen.insert(entry.name.clone()) {
                list.push(entry);
            }
        }
    }
    list
}

impl App {
    fn memo_style_of(&self, target: MemoTarget) -> Option<&MemoStyle> {
        match target {
            MemoTarget::Note(id) => self.notes.iter().find(|n| n.id == id).map(|n| &n.style),
            MemoTarget::Card(id) => self
                .nodes
                .iter()
                .find(|n| n.id == id)
                .map(|n| &n.memo_style),
        }
    }

    /// One undo step per click or per held drag.
    pub(crate) fn apply_memo_style(
        &mut self,
        ctx: &egui::Context,
        target: MemoTarget,
        style: MemoStyle,
    ) {
        let down = ctx.input(|i| i.pointer.any_down());
        if self.memo_style_of(target) == Some(&style) {
            self.memo_fonts.undo_held &= down;
            return;
        }
        if !self.memo_fonts.undo_held {
            self.push_undo();
        }
        self.memo_fonts.undo_held = down;
        match target {
            MemoTarget::Note(id) => {
                if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                    n.style = style;
                    // Bigger words need higher rows: the table grows to fit them.
                    if n.is_table() {
                        self.table_fit.push(id);
                    }
                }
            }
            MemoTarget::Card(id) => {
                if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
                    n.memo_style = style;
                }
            }
        }
        self.mark_dirty();
    }

    /// Whether `p` is on the bar beside note `id`.
    pub(crate) fn on_note_bar(&self, ctx: &egui::Context, id: usize, p: egui::Pos2) -> bool {
        self.note_bar == Some(id)
            && ctx
                .memory(|m| m.area_rect(note_bar_id()))
                .is_some_and(|bar| bar.contains(p))
    }

    /// Font and size controls beside the note being typed in. egui takes the keyboard from a
    /// text box at any press elsewhere, so the bar outlives the box's focus and hands the
    /// keyboard back once a control has done its work.
    pub(crate) fn render_note_bar(&mut self, ctx: &egui::Context) {
        // Not in a picture of the canvas.
        if self.shooting {
            return;
        }
        let Some(id) = self.note_bar else {
            return;
        };
        let Some(note) = self.notes.iter().find(|n| n.id == id) else {
            self.note_bar = None;
            return;
        };
        // Zoomed far out, by the note in the lens.
        let (_, r) = self.note_on_screen(note);
        let before = note.style.clone();
        let count = line_count(&note.text);
        let picked = MemoTarget::Note(id).selection(ctx);
        let lines = picked.map_or([0, count - 1], |range| touched_lines(range, &note.text));
        // A table's cells have sides of their own: the buttons are about the ones picked or
        // typed in, or with the table picked as a whole, all of them.
        let cells = self.table_of(id).map(|table| {
            let all = [0, 0, table.rows.len().max(1) - 1, table.cols().max(1) - 1];
            let (range, [r, c]) = self.table_worked_in(id).unwrap_or((all, [0, 0]));
            let [r, c] = table.anchor(r, c);
            (range, table.side_of(r, c))
        });
        let mut cell_side = None;
        let bar = note_bar_id();
        let bar_rect = ctx.memory(|m| m.area_rect(bar));
        let pressed_away = ctx.input(|i| i.pointer.any_pressed())
            && ctx
                .pointer_interact_pos()
                .is_some_and(|p| !r.contains(p) && !bar_rect.is_some_and(|b| b.contains(p)));
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        // An open list takes those first: its rows lie outside the bar.
        let ended = (pressed_away || esc) && !egui::Popup::is_any_open(ctx);
        if ended || self.modal_open() {
            self.note_bar = None;
            return;
        }
        let Some(view) = self
            .central_rect
            .map(|c| egui::Rect::from_min_max(egui::pos2(c[0], c[1]), egui::pos2(c[2], c[3])))
        else {
            return;
        };
        if !view.intersects(r) {
            return;
        }
        self.stage_modal_rect(ctx, "note-bar");
        let lang = self.config.lang;
        let above = r.min.y - NOTE_BAR_HEIGHT >= view.min.y;
        let (anchor, pivot) = if above {
            (
                r.left_top() - egui::vec2(0.0, 6.0),
                egui::Align2::LEFT_BOTTOM,
            )
        } else {
            (
                r.left_bottom() + egui::vec2(0.0, 6.0),
                egui::Align2::LEFT_TOP,
            )
        };
        let mut style = before;
        let mut used = false;
        let mut full = false;
        let fonts = &mut self.memo_fonts;
        egui::Area::new(bar)
            .order(egui::Order::Foreground)
            .pivot(pivot)
            .fixed_pos(anchor)
            .constrain_to(view)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        used |= fonts.font_combo(ui, lang, &mut style);
                        used |= MemoFonts::size_row(ui, lang, &mut style);
                        let (what, now) = (t(lang, "정렬"), style.side_of(lines));
                        if let Some((_, now)) = cells {
                            cell_side = crate::tableview::cell_side_buttons(ui, lang, Some(now));
                            used |= cell_side.is_some();
                        } else if let Some(to) =
                            align_buttons(ui, lang, what, now, t(lang, LINES_TIP))
                        {
                            style.align_lines(lines, count, to);
                            used = true;
                        }
                        full = ui
                            .small_button("Aa")
                            .on_hover_text(t(lang, "글자 서식"))
                            .clicked();
                    });
                });
            });
        self.apply_memo_style(ctx, MemoTarget::Note(id), style);
        if let (Some((range, _)), Some(to)) = (cells, cell_side) {
            self.table_side(id, range, to);
        }
        if full {
            self.memo_format = Some(MemoTarget::Note(id));
        }
        if used || full {
            let field = if cells.is_some() {
                // Cells picked, or the table, have the keys without a text box.
                let Some((_, r, c)) = self.note_cell.filter(|cell| cell.0 == id) else {
                    return;
                };
                self.note_cell_focus = true;
                egui::Id::unique(("note-cell", id, r, c))
            } else {
                egui::Id::unique(("note-text", id))
            };
            // What was selected is selected again, for the next button.
            if let Some(range) = picked
                && let Some(mut state) = egui::TextEdit::load_state(ctx, field)
            {
                state.cursor.set_char_range(Some(range));
                state.store(ctx, field);
            }
            ctx.memory_mut(|m| m.request_focus(field));
        }
    }

    /// The floating "text format" window. Not a dialog: the memo stays editable beside it.
    pub(crate) fn render_memo_format(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        if let Some(target) = self.memo_format {
            // The memo may be gone (deleted, undone, another document).
            let Some(before) = self.memo_style_of(target).cloned() else {
                self.memo_format = None;
                return;
            };
            self.memo_fonts.start_scan();
            self.stage_modal_rect(ctx, "memo-format");
            let default_size = match target {
                MemoTarget::Note(_) => NOTE_TEXT_SIZE,
                MemoTarget::Card(_) => ctx.global_style().text_styles[&egui::TextStyle::Body].size,
            };
            let text = match target {
                MemoTarget::Note(id) => (self.notes.iter())
                    .find(|n| n.id == id && !n.is_table())
                    .map(|n| &n.text),
                MemoTarget::Card(id) => self.nodes.iter().find(|n| n.id == id).map(|n| &n.memo),
            };
            let lines = text.map(|text| {
                let at = target
                    .selection(ctx)
                    .map(|range| touched_lines(range, text));
                (line_count(text), at)
            });
            let mut style = before;
            let mut open = true;
            let at = ctx.pointer_latest_pos().unwrap_or(egui::pos2(200.0, 120.0))
                + egui::vec2(16.0, 16.0);
            let fonts = &mut self.memo_fonts;
            // Above the cards (the shell's order): clicking a card must not bury it.
            crate::gui::Shell::new(
                "memo-format",
                crate::gui::Icon::TextFormat,
                t(lang, "글자 서식"),
                lang,
                self.config.theme,
            )
            .size(320.0, 360.0)
            .fixed()
            .at(at)
            .show(ctx, &mut open, |ui| {
                fonts.controls(ui, lang, &mut style, default_size, lines)
            });
            self.apply_memo_style(ctx, target, style);
            if !open {
                self.memo_format = None;
            }
        }
        let (notes, nodes) = (&self.notes, &self.nodes);
        self.memo_fonts.pump(ctx, || {
            notes
                .iter()
                .map(|n| n.style.font.clone())
                .chain(nodes.iter().map(|n| n.memo_style.font.clone()))
                .collect()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bold is bold wherever the words stand: painted on whole pixels, the second time is
    /// beside the first at every place, size and screen scale.
    #[test]
    fn bold_never_falls_on_itself() {
        use egui::emath::GuiRounding as _;
        for scale in [1.0_f32, 1.25, 1.5, 2.0] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(scale);
            for px in [7.0, 13.0, 22.0, 60.0] {
                let places: Vec<f32> = (0..20).map(|i| 30.0 + i as f32 * 0.17).collect();
                let out = crate::theme::test_pass(&ctx, egui::RawInput::default(), |ctx| {
                    let p = ctx.debug_painter();
                    assert_eq!(p.pixels_per_point(), scale);
                    for x in &places {
                        let g = p.layout_no_wrap("a".into(), egui::FontId::default(), Color32::RED);
                        paint_bold(&p, egui::pos2(*x, 40.0), g, px);
                    }
                });
                let second = out.shapes.iter().filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.pos.round_to_pixels(scale).x),
                    _ => None,
                });
                let second: Vec<f32> = second.collect();
                assert_eq!(second.len(), places.len());
                for (x, second) in places.iter().zip(second) {
                    let first = egui::pos2(*x, 0.0).round_to_pixels(scale).x;
                    let by = (second - first) * scale;
                    let most = (px * 0.05 * scale).round().max(1.0);
                    assert!(
                        (by - most).abs() < 0.01,
                        "{px} at {x}, {scale}: {by} pixels"
                    );
                }
            }
        }
    }

    /// The format window's font list and the editing bar's can be open at once: their
    /// search boxes are two widgets, not one id drawn twice.
    #[cfg(target_os = "windows")]
    #[test]
    fn two_open_font_lists_have_their_own_search_boxes() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut fonts = MemoFonts::default();
        fonts.use_catalog_of_malgun();
        let mut style = MemoStyle::default();
        let mut out = None;
        for _ in 0..2 {
            out = Some(crate::theme::test_pass(
                &ctx,
                egui::RawInput::default(),
                |ctx| {
                    egui::Area::new(egui::Id::unique("font-lists")).show(ctx, |ui| {
                        ui.push_id("window", |ui| {
                            fonts.font_list(ui, Lang::Ko, &mut style, "format-window");
                        });
                        ui.push_id("bar", |ui| {
                            fonts.font_list(ui, Lang::Ko, &mut style, "note-bar");
                        });
                    });
                },
            ));
        }
        let update = out.unwrap().platform_output.accesskit_update.unwrap();
        let boxes = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == egui::accesskit::Role::TextInput)
            .count();
        assert_eq!(boxes, 2, "one search box per list");
        assert_ne!(font_filter_id("format-window"), font_filter_id("note-bar"));
    }

    /// A real font from this PC, the one the app itself falls back on.
    #[cfg(target_os = "windows")]
    fn malgun() -> (PathBuf, Vec<u8>) {
        let path = Path::new(&std::env::var("WINDIR").unwrap()).join("Fonts/malgun.ttf");
        let bytes = std::fs::read(&path).unwrap();
        (path, bytes)
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn family_names_come_from_the_font_itself() {
        let (path, bytes) = malgun();
        let faces = faces_in(&bytes, &path);
        assert_eq!(faces.len(), 1, "{faces:?}");
        assert_eq!(faces[0].name, "Malgun Gothic");
        assert_eq!(faces[0].korean.as_deref(), Some("맑은 고딕"));
        assert_eq!(faces[0].label(Lang::Ko), "맑은 고딕");
        assert_eq!(faces[0].label(Lang::En), "Malgun Gothic");
        assert!(faces[0].matches("맑은") && faces[0].matches("malgun"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_collection_lists_each_family_and_bold_files_none() {
        let fonts = Path::new(&std::env::var("WINDIR").unwrap()).join("Fonts");
        // Gulim is in the optional Korean supplemental fonts, which a PC (and the ARM64
        // Windows of CI) may not have; Cambria's collection comes with every Windows.
        let mut read = 0;
        for (file, first, second) in [
            ("gulim.ttc", "Gulim", "Dotum"),
            ("cambria.ttc", "Cambria", "Cambria Math"),
        ] {
            let path = fonts.join(file);
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            read += 1;
            let faces = faces_in(&bytes, &path);
            assert!(
                faces.iter().any(|f| f.name == first && f.index == 0),
                "{faces:?}"
            );
            assert!(
                faces.iter().any(|f| f.name == second && f.index > 0),
                "{faces:?}"
            );
        }
        assert!(read > 0, "no font collection in {}", fonts.display());
        let bold = fonts.join("malgunbd.ttf");
        assert!(faces_in(&std::fs::read(&bold).unwrap(), &bold).is_empty());
        // A symbol map only: no letters, though skrifa's charmap finds 'A' at U+F041.
        let symbols = fonts.join("wingding.ttf");
        assert!(faces_in(&std::fs::read(&symbols).unwrap(), &symbols).is_empty());
    }

    /// Reads every installed font (~700 MB here): run by hand.
    #[cfg(target_os = "windows")]
    #[test]
    #[ignore]
    fn the_real_font_folders_scan() {
        let started = std::time::Instant::now();
        let list = scan(&font_dirs());
        println!("{} families in {:?}", list.len(), started.elapsed());
        for name in ["Malgun Gothic", "Gulim", "Batang", "Arial", "Consolas"] {
            assert!(list.iter().any(|e| e.name == name), "{name}");
        }
        for name in [
            "Wingdings",
            "Webdings",
            "Segoe MDL2 Assets",
            "Malgun Gothic Bold",
        ] {
            assert!(!list.iter().any(|e| e.name == name), "{name}");
        }
        let unique: HashSet<&str> = list.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(unique.len(), list.len());
        for entry in &list {
            assert!(load_face(&entry.path, entry.index).is_some(), "{entry:?}");
        }
    }

    #[test]
    fn style_saves_only_when_set_and_old_files_load() {
        use crate::node::{CanvasNote, PromptNode};
        let old: CanvasNote = serde_json::from_str(r#"{"id":1,"text":"a","pos":[0,0]}"#).unwrap();
        assert!(old.style.is_default());
        let mut note = old.clone();
        assert!(!serde_json::to_string(&note).unwrap().contains("style"));
        note.style = MemoStyle {
            font: "Arial".to_string(),
            size: Some(20.0),
            color: Some([1, 2, 3]),
            bold: true,
            italic: true,
            underline: true,
            strike: true,
            align: TextAlign::Center,
            lines: vec![TextAlign::Left, TextAlign::Right],
        };
        let back: CanvasNote =
            serde_json::from_str(&serde_json::to_string(&note).unwrap()).unwrap();
        assert_eq!(back, note);

        let mut card = PromptNode::new(1, "t".to_string(), "p".to_string(), true, [0.0, 0.0]);
        assert!(!serde_json::to_string(&card).unwrap().contains("memo_style"));
        card.memo_style.size = Some(18.0);
        let copy = card.cloned_with_id(2, [0.0, 0.0]);
        assert_eq!(copy.memo_style, card.memo_style, "a copy keeps the look");
        let back: PromptNode =
            serde_json::from_str(&serde_json::to_string(&card).unwrap()).unwrap();
        assert_eq!(back.memo_style, card.memo_style);
    }

    #[test]
    fn garbage_is_not_a_font() {
        let path = Path::new("x.ttf");
        assert!(faces_in(b"", path).is_empty());
        assert!(faces_in(&[0u8; 4096], path).is_empty());
        assert!(usable_face(b"ttcf\0\0\0\0", 0).is_none());
    }

    #[test]
    fn scan_skips_junk_and_empty_folders() {
        let dir = std::env::temp_dir().join(format!("symphony-fontscan-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/fake.ttf"), b"not a font").unwrap();
        assert!(scan(&[dir.clone(), dir.join("no-such-folder")]).is_empty());
        let mut files = Vec::new();
        font_files(&dir, 0, &mut files);
        assert_eq!(files, vec![dir.join("sub/fake.ttf")], "subfolders searched");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn registering_falls_back_to_the_app_font_and_drops_unused() {
        let (path, _) = malgun();
        let mut defs = FontDefinitions::default();
        let first_fallback = defs.families[&FontFamily::Proportional][0].clone();
        let font = |defs: &FontDefinitions, name: &str| {
            defs.families
                .contains_key(&FontFamily::Name(font_key(name).into()))
        };
        let data = || load_face(&path, 0).unwrap();
        let keep: HashSet<String> = ["A".to_string()].into();
        register_fonts(
            &mut defs,
            vec![("A".to_string(), data()), ("B".to_string(), data())],
            &keep,
        );
        let chain = &defs.families[&FontFamily::Name(font_key("A").into())];
        assert_eq!(chain[0], font_key("A"));
        assert_eq!(chain[1], first_fallback, "Hangul still has a font");
        register_fonts(&mut defs, vec![("C".to_string(), data())], &keep);
        assert!(font(&defs, "A"), "still used");
        assert!(!font(&defs, "B"), "no memo uses it");
        assert!(!defs.font_data.contains_key(&font_key("B")));
        assert!(font(&defs, "C"), "just chosen");
        assert!(
            defs.families.contains_key(&FontFamily::Proportional),
            "the app's own families stay"
        );
    }

    #[test]
    fn format_carries_every_setting() {
        let plain = memo_format(
            &MemoStyle::default(),
            FontId::proportional(13.0),
            Color32::BLACK,
        );
        assert_eq!(plain.color, Color32::BLACK);
        assert!(!plain.italics);
        assert_eq!(plain.underline, egui::Stroke::NONE);
        assert_eq!(plain.strikethrough, egui::Stroke::NONE);
        let style = MemoStyle {
            color: Some([1, 2, 3]),
            italic: true,
            underline: true,
            strike: true,
            ..Default::default()
        };
        let f = memo_format(&style, FontId::proportional(28.0), Color32::BLACK);
        assert_eq!(f.color, Color32::from_rgb(1, 2, 3));
        assert!(f.italics);
        assert_eq!(f.underline.width, 2.0);
        assert_eq!(f.underline.color, f.color);
        assert_eq!(f.strikethrough, f.underline);
        // Each decoration follows its own switch.
        let strike_only = MemoStyle {
            strike: true,
            ..Default::default()
        };
        let f = memo_format(&strike_only, FontId::proportional(14.0), Color32::BLACK);
        assert_eq!(f.underline, egui::Stroke::NONE);
        assert_eq!(f.strikethrough.width, 1.0);
    }
}
