//! A table note on the canvas: its cells drawn, picked and typed in, its edges and its menu.
//! What the menu does to the table is in `tables`.

use std::ops::Range;
use std::rc::Rc;

use eframe::egui::{self, Color32, Id, Sense};

use crate::app::App;
use crate::cards::{CARD_BG_PRESETS, LeftDrag as _, menu_check, menu_item};
use crate::filedialog::FileFor;
use crate::i18n::{Lang, t};
use crate::node::{
    CellAlign, CellMerge, MemoStyle, NoteTable, SharedTable, TextAlign, short_title,
};
use crate::state::TableSel;
use crate::theme::*;

/// What a table note's menu picked (its cell menu and its header's).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TablePick {
    Op(crate::state::TableOp),
    /// The row down (true) or up, the column right (true) or left.
    MoveRow(bool),
    MoveCol(bool),
    Merge,
    /// One joined cell in each row picked (of one cell, its whole row).
    MergeRows,
    Unmerge,
    Clear,
    /// The columns' alignment, and that of the cells picked alone.
    Align(crate::node::CellAlign),
    Side(crate::node::CellAlign),
    /// Picks the row, the column or all of the table.
    PickRow,
    PickCol,
    PickAll,
    Fill(Option<[u8; 3]>),
    /// Largest first (true) or smallest first.
    Sort(bool),
    Filter,
    /// One value of the column more or less among those shown.
    FilterValue(String),
    /// All of them, or none.
    FilterAll(bool),
    Unfilter,
    Header,
    Wrap,
    Total(Option<crate::node::TableTotal>),
    EqualWidths,
    FitWidths,
    CopyTsv,
    CopyMarkdown,
    SaveCsv,
    SaveXlsx,
    ToNode,
    IntoPrompt,
    Format,
    Duplicate,
    Delete,
}

/// What a table note's cells did this frame: menu picks (with the cell the menu was opened
/// on) and a drag that moves the table.
#[derive(Default)]
pub(crate) struct TableOut {
    pub(crate) picks: Vec<(TablePick, Option<[usize; 2]>)>,
    pub(crate) drag: Option<egui::Vec2>,
    pub(crate) drag_started: bool,
}

/// What a table note's menu shows: the table, the cell it was opened on and the cells it
/// acts on.
#[derive(Clone)]
pub(crate) struct TableMenuInfo {
    rows: usize,
    cols: usize,
    cell: [usize; 2],
    /// The cells picked, when the menu was opened on them.
    picked: Option<[usize; 4]>,
    /// How many of their rows are shown (all, without a filter).
    picked_rows: usize,
    header: bool,
    wrap: bool,
    total: Option<crate::node::TableTotal>,
    filtered: bool,
    joined_here: bool,
    joins_rows: bool,
    has_merges: bool,
    align: crate::node::CellAlign,
    /// The alignment the cells picked share, if they do.
    side: Option<crate::node::CellAlign>,
    /// The words of the cell it was opened on (the filter's value).
    value: String,
    /// The one card selected: the table can go into its prompt.
    card: Option<String>,
    /// Shared, not copied: its column's values are listed when that menu is opened.
    table: crate::node::SharedTable,
}

impl TableMenuInfo {
    pub(crate) fn of(
        t: &crate::node::SharedTable,
        cell: [usize; 2],
        picked: Option<[usize; 4]>,
        card: Option<String>,
    ) -> Self {
        let (rows, cols) = (t.rows.len().max(1), t.cols().max(1));
        let cell = t.anchor(cell[0].min(rows - 1), cell[1].min(cols - 1));
        let picked = picked
            .filter(|p| cell[0] >= p[0] && cell[0] <= p[2] && cell[1] >= p[1] && cell[1] <= p[3]);
        TableMenuInfo {
            table: t.clone(),
            rows,
            cols,
            cell,
            picked,
            picked_rows: picked.map_or(1, |p| t.shown_in(p).len().max(1)),
            header: t.header,
            wrap: t.wrap,
            total: t.total,
            filtered: t.filter.is_some(),
            joined_here: {
                let [r0, c0, r1, c1] = picked.unwrap_or_else(|| t.span(cell, cell));
                t.merges
                    .iter()
                    .any(|m| m.r >= r0 && m.r <= r1 && m.c >= c0 && m.c <= c1)
            },
            joins_rows: t.joins_rows(),
            has_merges: !t.merges.is_empty(),
            align: t.col_align(cell[1]),
            side: {
                let side = t.side_of(cell[0], cell[1]);
                let [r0, c0, r1, c1] = picked.unwrap_or([cell[0], cell[1], cell[0], cell[1]]);
                // With no cell on a side of its own the columns say it all: asked cell by
                // cell, a big table picked whole held its menu up.
                let one = if t.sides.is_empty() && t.merges.is_empty() {
                    (c0..=c1).all(|c| t.col_align(c) == side)
                } else {
                    let joined = t.merge_map();
                    (r0..=r1)
                        .all(|r| (c0..=c1).all(|c| joined.covered(r, c) || t.side_of(r, c) == side))
                };
                one.then_some(side)
            },
            value: t
                .rows
                .get(cell[0])
                .and_then(|r| r.get(cell[1]))
                .cloned()
                .unwrap_or_default(),
            card,
        }
    }

    /// Rows and columns of the cells picked (one of each without a pick).
    fn counts(&self) -> (usize, usize) {
        self.picked
            .map_or((1, 1), |p| (self.picked_rows, p[3] - p[1] + 1))
    }
}

/// A table note's menu items.
pub(crate) fn table_menu(ui: &mut egui::Ui, lang: Lang, info: &TableMenuInfo) -> Option<TablePick> {
    use crate::node::{CellAlign, TableTotal};
    use crate::state::TableOp as O;
    let mut pick = None;
    let (n_rows, n_cols) = info.counts();
    let (rows, cols) = (info.rows, info.cols);
    let many = |one: &'static str, several: &'static str, n: usize| {
        if n > 1 {
            t(lang, several).replace("{n}", &n.to_string())
        } else {
            t(lang, one).to_string()
        }
    };
    // First what is done to the cells picked: where their words sit, and joining them.
    ui.horizontal(|ui| {
        ui.label(subtle(t(lang, "칸 맞춤")));
        if let Some(a) = cell_side_buttons(ui, lang, info.side) {
            pick = Some(TablePick::Side(a));
            ui.close();
        }
    });
    let several = n_rows * n_cols > 1;
    if menu_item(ui, several && !info.filtered, t(lang, "칸 합치기"), "") {
        pick = Some(TablePick::Merge);
    }
    let by_row = if info.picked.is_some() && several {
        menu_item(
            ui,
            n_cols > 1 && n_rows > 1 && !info.filtered,
            t(lang, "줄마다 합치기"),
            "",
        )
    } else {
        menu_item(
            ui,
            cols > 1 && !info.filtered,
            t(lang, "이 행 전체 합치기"),
            "",
        )
    };
    if by_row {
        pick = Some(TablePick::MergeRows);
    }
    if menu_item(ui, info.joined_here, t(lang, "칸 나누기"), "") {
        pick = Some(TablePick::Unmerge);
    }
    ui.menu_button(t(lang, "범위 고르기"), |ui| {
        for (key, p) in [
            ("이 행 고르기", TablePick::PickRow),
            ("이 열 고르기", TablePick::PickCol),
            ("표 전체 고르기", TablePick::PickAll),
        ] {
            if menu_item(ui, true, t(lang, key), "") {
                pick = Some(p);
            }
        }
        ui.separator();
        ui.label(subtle(t(lang, "오른쪽 버튼으로 칸을 끌어도 고릅니다")));
    });
    ui.separator();
    for (one, several, n, op) in [
        ("위에 행 추가", "위에 행 {n}개 추가", n_rows, O::RowAbove),
        (
            "아래에 행 추가",
            "아래에 행 {n}개 추가",
            n_rows,
            O::RowBelow,
        ),
        ("왼쪽에 열 추가", "왼쪽에 열 {n}개 추가", n_cols, O::ColLeft),
        (
            "오른쪽에 열 추가",
            "오른쪽에 열 {n}개 추가",
            n_cols,
            O::ColRight,
        ),
    ] {
        if menu_item(ui, true, many(one, several, n), "") {
            pick = Some(TablePick::Op(op));
        }
    }
    ui.separator();
    if menu_item(
        ui,
        rows > n_rows,
        many("행 삭제", "행 {n}개 삭제", n_rows),
        "",
    ) {
        pick = Some(TablePick::Op(O::DelRow));
    }
    if menu_item(
        ui,
        cols > n_cols,
        many("열 삭제", "열 {n}개 삭제", n_cols),
        "",
    ) {
        pick = Some(TablePick::Op(O::DelCol));
    }
    ui.menu_button(t(lang, "행·열 옮기기"), |ui| {
        let [r, c] = info.cell;
        let rows_free = !info.joins_rows;
        for (enabled, key, p) in [
            (rows_free && r > 0, "행을 위로", TablePick::MoveRow(false)),
            (
                rows_free && r + 1 < rows,
                "행을 아래로",
                TablePick::MoveRow(true),
            ),
            (c > 0, "열을 왼쪽으로", TablePick::MoveCol(false)),
            (c + 1 < cols, "열을 오른쪽으로", TablePick::MoveCol(true)),
        ] {
            if menu_item(ui, enabled, t(lang, key), "") {
                pick = Some(p);
            }
        }
    });
    ui.separator();
    ui.menu_button(t(lang, "칸"), |ui| {
        if menu_item(ui, true, t(lang, "칸 비우기"), "Delete") {
            pick = Some(TablePick::Clear);
        }
        ui.separator();
        ui.label(subtle(t(lang, "칸 색")));
        ui.horizontal(|ui| {
            for (name, rgb) in CARD_BG_PRESETS.iter().take(5) {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::click());
                ui.painter()
                    .rect_filled(r, 3.0, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
                ui.painter().rect_stroke(
                    r,
                    3.0,
                    egui::Stroke::new(1.0_f32, INK_SUB),
                    egui::StrokeKind::Inside,
                );
                if resp.on_hover_text(t(lang, name)).clicked() {
                    pick = Some(TablePick::Fill(Some(*rgb)));
                    ui.close();
                }
            }
        });
        if menu_item(ui, true, t(lang, "칸 색 없애기"), "") {
            pick = Some(TablePick::Fill(None));
        }
        ui.separator();
        ui.label(subtle(t(lang, "열 맞춤")));
        for (key, a) in [
            ("자동 (숫자는 오른쪽)", CellAlign::Auto),
            ("왼쪽", CellAlign::Left),
            ("가운데", CellAlign::Center),
            ("오른쪽", CellAlign::Right),
        ] {
            if menu_check(ui, info.align == a, t(lang, key)) {
                pick = Some(TablePick::Align(a));
            }
        }
    });
    ui.menu_button(t(lang, "정렬·거르기"), |ui| {
        let sortable = !info.has_merges || !info.joins_rows && info.cell[0] == 0;
        if menu_item(ui, sortable, t(lang, "작은 값부터 정렬"), "") {
            pick = Some(TablePick::Sort(false));
        }
        if menu_item(ui, sortable, t(lang, "큰 값부터 정렬"), "") {
            pick = Some(TablePick::Sort(true));
        }
        ui.separator();
        let shown: String = info
            .value
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(20)
            .collect();
        let shown = if info.value.is_empty() {
            t(lang, "(빈 칸)").to_string()
        } else {
            shown
        };
        let label = t(lang, "«{value}»인 행만 보기").replace("{value}", &shown);
        let on_body = !(info.header && info.cell[0] == 0);
        if menu_item(ui, on_body && !info.joins_rows, label, "") {
            pick = Some(TablePick::Filter);
        }
        ui.add_enabled_ui(!info.joins_rows, |ui| {
            // Several are ticked one after another: the list stays.
            let stays = egui::containers::menu::MenuConfig::new()
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
            let values = t(lang, "여러 값으로 거르기");
            egui::containers::menu::SubMenuButton::new(values)
                .config(stays)
                .ui(ui, |ui| pick = value_ticks(ui, lang, info).or(pick.take()));
        });
        if menu_item(ui, info.filtered, t(lang, "거르기 해제"), "") {
            pick = Some(TablePick::Unfilter);
        }
    });
    ui.menu_button(t(lang, "표 모양"), |ui| {
        if menu_check(ui, info.header, t(lang, "첫 행은 머리글")) {
            pick = Some(TablePick::Header);
        }
        if menu_check(ui, info.wrap, t(lang, "칸 안에서 줄 바꾸기")) {
            pick = Some(TablePick::Wrap);
        }
        ui.separator();
        ui.label(subtle(t(lang, "아래 계산 줄")));
        for (key, total) in [
            ("없음", None),
            ("합계", Some(TableTotal::Sum)),
            ("평균", Some(TableTotal::Average)),
        ] {
            if menu_check(ui, info.total == total, t(lang, key)) {
                pick = Some(TablePick::Total(total));
            }
        }
        ui.separator();
        if menu_item(ui, true, t(lang, "열 너비를 글에 맞추기"), "") {
            pick = Some(TablePick::FitWidths);
        }
        if menu_item(ui, true, t(lang, "열 너비 같게"), "") {
            pick = Some(TablePick::EqualWidths);
        }
    });
    ui.separator();
    if menu_item(ui, true, t(lang, "표 복사 (엑셀용)"), "") {
        pick = Some(TablePick::CopyTsv);
    }
    if menu_item(ui, true, t(lang, "Markdown 표로 복사"), "") {
        pick = Some(TablePick::CopyMarkdown);
    }
    ui.menu_button(t(lang, "내보내기·AI로"), |ui| {
        if menu_item(ui, true, t(lang, "CSV 파일로 저장…"), "") {
            pick = Some(TablePick::SaveCsv);
        }
        if menu_item(ui, true, t(lang, "엑셀 파일로 저장…"), "") {
            pick = Some(TablePick::SaveXlsx);
        }
        ui.separator();
        if menu_item(ui, true, t(lang, "이 표로 새 노드 만들기"), "") {
            pick = Some(TablePick::ToNode);
        }
        let into = match &info.card {
            Some(title) => t(lang, "«{title}» 노드의 프롬프트에 붙이기")
                .replace("{title}", &short_title(title)),
            None => t(lang, "고른 노드의 프롬프트에 붙이기").to_string(),
        };
        let resp = ui.add_enabled(info.card.is_some(), egui::Button::new(into));
        let resp = if info.card.is_none() {
            resp.on_disabled_hover_text(t(lang, "노드 하나를 먼저 고르세요"))
        } else {
            resp
        };
        if resp.clicked() {
            pick = Some(TablePick::IntoPrompt);
            ui.close();
        }
    });
    ui.separator();
    if menu_item(ui, true, t(lang, "글자 서식"), "") {
        pick = Some(TablePick::Format);
    }
    if menu_item(ui, true, t(lang, "표 복제"), "") {
        pick = Some(TablePick::Duplicate);
    }
    let red = egui::RichText::new(t(lang, "표 삭제")).color(crate::theme::err_ink());
    if menu_item(ui, true, red, "") {
        pick = Some(TablePick::Delete);
    }
    pick
}

/// The most values of a column listed to tick.
const MOST_VALUES: usize = 200;

/// The values of the column the menu was opened on, each to tick: the rows of those are shown.
fn value_ticks(ui: &mut egui::Ui, lang: Lang, info: &TableMenuInfo) -> Option<TablePick> {
    let mut pick = None;
    let col = info.cell[1];
    let (values, more) = info.table.column_values(col, MOST_VALUES);
    let filter = info.table.filter.as_ref().filter(|f| f.col == col);
    ui.horizontal(|ui| {
        for (key, on) in [("모두 켜기", true), ("모두 끄기", false)] {
            if ui.small_button(t(lang, key)).clicked() {
                pick = Some(TablePick::FilterAll(on));
            }
        }
    });
    egui::ScrollArea::vertical()
        .max_height(280.0)
        .show(ui, |ui| {
            for value in values {
                let mut on = filter.is_none_or(|f| f.values.contains(value));
                let mut words = one_line(value, 40);
                if words.is_empty() {
                    words = t(lang, "(빈 칸)").to_string();
                }
                if ui.checkbox(&mut on, words).changed() {
                    pick = Some(TablePick::FilterValue(value.to_string()));
                }
            }
        });
    if more {
        ui.label(subtle(
            t(lang, "값이 많아 {n}개까지만 보입니다").replace("{n}", &MOST_VALUES.to_string()),
        ));
    }
    pick
}

fn one_line(text: &str, most: usize) -> String {
    let line = text.trim().lines().next().unwrap_or_default();
    let mut words: String = line.chars().take(most).collect();
    if words.len() < text.trim().len() {
        words.push('…');
    }
    words
}

/// Where the words of a table's cells sit, on `now` (None: on several). The side clicked.
pub(crate) fn cell_side_buttons(
    ui: &mut egui::Ui,
    lang: Lang,
    now: Option<CellAlign>,
) -> Option<CellAlign> {
    let mut used = None;
    for (name, side) in [
        ("왼쪽", CellAlign::Left),
        ("가운데", CellAlign::Center),
        ("오른쪽", CellAlign::Right),
        ("자동 (숫자는 오른쪽)", CellAlign::Auto),
    ] {
        let name = format!("{}: {}", t(lang, "칸 맞춤"), t(lang, name));
        if side_button(ui, &name, side, now == Some(side)).clicked() {
            used = Some(side);
        }
    }
    used
}

/// A button with the lines of a paragraph set to that side (`Auto`: an "A" for automatic).
pub(crate) fn side_button(
    ui: &mut egui::Ui,
    name: &str,
    align: CellAlign,
    on: bool,
) -> egui::Response {
    // As tall as the row's other widgets: 2 px more pushed the bar over a memo onto it.
    let size = egui::vec2(26.0, ui.spacing().interact_size.y);
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    let look = ui.style().interact_selectable(&resp, on);
    ui.painter().rect(
        r,
        4.0,
        look.weak_bg_fill,
        look.bg_stroke,
        egui::StrokeKind::Inside,
    );
    let ink = look.text_color();
    let inner = egui::Rect::from_center_size(r.center(), egui::vec2(14.0, 11.0));
    if align == CellAlign::Auto {
        let font = egui::FontId::proportional(13.0);
        let at = r.center();
        ui.painter()
            .text(at, egui::Align2::CENTER_CENTER, "A", font, ink);
    } else {
        for (i, part) in [1.0_f32, 0.55, 0.8].into_iter().enumerate() {
            let y = inner.min.y + inner.height() * i as f32 / 2.0;
            let w = inner.width() * part;
            let x = match align {
                CellAlign::Right => inner.max.x - w,
                CellAlign::Center => inner.center().x - w / 2.0,
                _ => inner.min.x,
            };
            ui.painter().line_segment(
                [egui::pos2(x, y), egui::pos2(x + w, y)],
                egui::Stroke::new(1.6_f32, ink),
            );
        }
    }
    resp.on_hover_text(name)
}

/// Takes a press of `key` with exactly `mods` (Shift, Ctrl, Alt as given): egui's own
/// `consume_key` lets Shift through, so Shift+Enter was taken for Enter and moved down.
fn take_key(i: &mut egui::InputState, mods: egui::Modifiers, key: egui::Key) -> bool {
    let at = i.events.iter().position(|e| {
        matches!(e, egui::Event::Key { key: k, pressed: true, modifiers: m, .. }
            if *k == key && m.shift == mods.shift && m.alt == mods.alt && m.command == mods.command)
    });
    if let Some(at) = at {
        i.events.remove(at);
    }
    at.is_some()
}

/// The start of `text` that can reach across `width` in letters `px` high, and whether some
/// was left out. The narrowest letters are over a tenth of their height wide: words past it
/// are out of sight, and a cell of a million letters is not laid out for them.
fn within(text: &str, width: f32, px: f32) -> (&str, bool) {
    let most = (width / (px * 0.1).max(0.1)) as usize + 64;
    match text.char_indices().nth(most) {
        Some((end, _)) => (&text[..end], true),
        None => (text, false),
    }
}

/// About how wide `line` is, in hundredths of its letters' height: enough to tell the longest
/// lines of a column without laying all of them out. No further than `most`.
pub(crate) fn about_wide(line: &str, most: u32) -> u32 {
    let mut wide = 0;
    for c in line.chars() {
        wide += match c {
            'i' | 'j' | 'l' | 'f' | 't' | 'I' | ' ' | '.' | ',' | ':' | ';' | '|' | '!' | '\'' => {
                30
            }
            'm' | 'w' | 'M' | 'W' | '@' | '%' => 90,
            'a'..='z' | '0'..='9' => 56,
            c if c.is_ascii() => 66,
            _ => 100,
        };
        if wide >= most {
            break;
        }
    }
    wide
}

/// A cell's words in `inner`, placed by `align`: each line cut at the cell's edge with "…",
/// or with `wrap` carried on to the next line, the lines that do not fit left off. True when
/// some of the words could not be shown.
#[allow(clippy::too_many_arguments)]
fn paint_cell_text(
    ui: &egui::Ui,
    painter: &egui::Painter,
    text: &str,
    format: &egui::TextFormat,
    inner: egui::Rect,
    align: crate::node::CellAlign,
    wrap: bool,
    bold: bool,
    px: f32,
) -> bool {
    use crate::node::CellAlign;
    let width = inner.width().max(1.0);
    let halign = match align {
        CellAlign::Right => egui::Align::RIGHT,
        CellAlign::Center => egui::Align::Center,
        _ => egui::Align::LEFT,
    };
    let row_h = ui.fonts_mut(|f| f.row_height(&format.font_id)).max(1.0);
    let fits = ((inner.height() / row_h).floor() as usize).max(1);
    let mut elided = false;
    let galleys: Vec<std::sync::Arc<egui::Galley>> = if wrap {
        let (text, cut) = within(text, width * fits as f32, format.font_id.size);
        elided = cut;
        let mut job = crate::memofont::memo_job(text, format.clone(), width);
        job.wrap.max_rows = fits;
        job.wrap.overflow_character = Some('…');
        job.halign = halign;
        vec![ui.fonts_mut(|f| f.layout_job(job))]
    } else {
        // The lines past the cell's height are not laid out; two more keep the words at its
        // top, as all of them would.
        text.split('\n')
            .take(fits + 2)
            .map(|line| {
                let (line, cut) = within(line, width, format.font_id.size);
                elided |= cut;
                let mut job = crate::memofont::memo_job(line, format.clone(), width);
                // One line, cut at the cell's edge: laid out in full, a 2,000-character cell
                // made 1.7 million vertices, and a cut word read as another ("수량" as "수링").
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                job.wrap.overflow_character = Some('…');
                job.halign = halign;
                ui.fonts_mut(|f| f.layout_job(job))
            })
            .collect()
    };
    let total: f32 = galleys.iter().map(|g| g.size().y).sum();
    let mut y = (inner.center().y - total / 2.0).max(inner.min.y);
    let x = match align {
        CellAlign::Right => inner.max.x,
        CellAlign::Center => inner.center().x,
        _ => inner.min.x,
    };
    for (i, g) in galleys.iter().enumerate() {
        elided |= g.elided;
        if i > 0 && y + g.size().y > inner.max.y + 1.0 {
            elided = true;
            break;
        }
        let at = egui::pos2(x, y);
        painter.galley(at, g.clone(), format.color);
        if bold {
            crate::memofont::paint_bold(painter, at, g.clone(), px);
        }
        y += g.size().y;
    }
    elided
}

/// A header's words as a file name: the characters Windows refuses taken out.
fn file_stem(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    let clean: String = line
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        .take(40)
        .collect();
    clean.trim().trim_end_matches('.').trim().to_string()
}

/// The cell after cell (`r`, `c`) in reading order: along its row, then the next row shown.
/// Cells hidden under joined cells and rows a filter hides are passed over.
fn cell_after(
    table: &crate::node::NoteTable,
    shown: &[usize],
    r: usize,
    c: usize,
) -> Option<[usize; 2]> {
    let cols = table.cols();
    let at = shown.iter().position(|&x| x == r)?;
    let mut col = c + table.merge_at(r, c).map_or(1, |m| m.c + m.cols - c);
    for &row in &shown[at..] {
        while col < cols {
            if !table.covered(row, col) {
                return Some([row, col]);
            }
            col += 1;
        }
        col = 0;
    }
    None
}

/// The cell before cell (`r`, `c`) in reading order.
fn cell_before(
    table: &crate::node::NoteTable,
    shown: &[usize],
    r: usize,
    c: usize,
) -> Option<[usize; 2]> {
    let cols = table.cols();
    let at = shown.iter().position(|&x| x == r)?;
    let mut col = Some(c);
    for &row in shown[..=at].iter().rev() {
        let mut next = col.unwrap_or(cols);
        while next > 0 {
            next -= 1;
            if !table.covered(row, next) {
                return Some([row, next]);
            }
        }
        col = None;
    }
    None
}

/// The cell under cell (`r`, `c`) in the next row shown (under joined cells, under all of
/// them), the cell that holds its words.
fn cell_below(
    table: &crate::node::NoteTable,
    shown: &[usize],
    r: usize,
    c: usize,
) -> Option<[usize; 2]> {
    let last = table.merge_at(r, c).map_or(r, |m| m.r + m.rows - 1);
    let row = shown.iter().copied().find(|&x| x > last)?;
    Some(table.anchor(row, c))
}

/// The cell over cell (`r`, `c`) in the row shown before it.
fn cell_above(
    table: &crate::node::NoteTable,
    shown: &[usize],
    r: usize,
    c: usize,
) -> Option<[usize; 2]> {
    let first = table.merge_at(r, c).map_or(r, |m| m.r);
    let row = shown.iter().rev().copied().find(|&x| x < first)?;
    Some(table.anchor(row, c))
}

/// What drawing needs of a table, worked out once for each state of it: over the rows of a
/// big one, every frame spent more on this than on drawing.
pub(crate) struct TableFacts {
    /// The table it is of (`SharedTable::mark`).
    of: std::sync::Weak<NoteTable>,
    /// The rows a filter leaves.
    shown: Vec<usize>,
    /// Where each of them starts, in parts of the height all rows have, and where the last
    /// one ends. Rows a filter hides take none, and the rows under them move up.
    starts: Vec<f64>,
    col_shares: Vec<f32>,
}

/// The total row's words, by column.
type SumWords = Vec<Option<String>>;

/// A table's total row. Of a big table it is worked out beside the window (2.6 million cells
/// took two seconds, at every letter typed), and what was last worked out is shown meanwhile.
struct Sums {
    words: Rc<SumWords>,
    kind: crate::node::TableTotal,
    /// The table they are of.
    of: std::sync::Weak<NoteTable>,
    coming: Option<ComingSums>,
}

struct ComingSums {
    of: std::sync::Weak<NoteTable>,
    from: std::sync::mpsc::Receiver<SumWords>,
}

impl Sums {
    /// Tables of no more cells than this are summed up at once.
    const AT_ONCE: usize = 20_000;

    /// Brings `sums` up to `table`, as far as they are known.
    fn follow(sums: &mut Option<Sums>, ctx: &egui::Context, table: &SharedTable) {
        let Some(kind) = table.total else {
            *sums = None;
            return;
        };
        let cols = table.cols();
        if sums
            .as_ref()
            .is_some_and(|s| s.kind != kind || s.words.len() != cols)
        {
            *sums = None;
        }
        if sums.as_ref().is_some_and(|s| table.is_marked(&s.of)) {
            return;
        }
        let now = |table: &NoteTable| Sums {
            words: Rc::new(table.totals().unwrap_or_default()),
            kind,
            of: std::sync::Weak::new(),
            coming: None,
        };
        if table.rows.len() * cols <= Self::AT_ONCE {
            *sums = Some(Sums {
                of: table.mark(),
                ..now(table)
            });
            return;
        }
        let s = sums.get_or_insert_with(|| Sums {
            words: Rc::new(vec![Some("…".to_string()); cols]),
            kind,
            of: std::sync::Weak::new(),
            coming: None,
        });
        if let Some(coming) = &s.coming {
            match coming.from.try_recv() {
                Ok(words) => {
                    s.words = Rc::new(words);
                    s.of = coming.of.clone();
                    s.coming = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => s.coming = None,
            }
        }
        // Changed while it was worked out, or not begun yet: once more, one at a time.
        if s.coming.is_none() && !table.is_marked(&s.of) {
            let (send, from) = std::sync::mpsc::channel();
            let (its, ctx) = (table.clone(), ctx.clone());
            let begun = crate::aside::spawn("table-totals", move || {
                let _ = send.send(its.totals().unwrap_or_default());
                ctx.request_repaint();
            });
            if begun {
                s.coming = Some(ComingSums {
                    of: table.mark(),
                    from,
                });
            } else {
                *s = Sums {
                    of: table.mark(),
                    ..now(table)
                };
            }
        }
    }
}

/// What is kept of a table note from frame to frame.
struct KeptTable {
    facts: Rc<TableFacts>,
    sums: Option<Sums>,
}

thread_local! {
    static KEPT: std::cell::RefCell<std::collections::HashMap<usize, KeptTable>> =
        Default::default();
}

/// The total row of note `id`'s table, when it is known as the table is now.
fn known_sums(id: usize, table: &SharedTable) -> Option<Rc<SumWords>> {
    KEPT.with_borrow(|kept| {
        let sums = kept.get(&id)?.sums.as_ref()?;
        (table.is_marked(&sums.of) && Some(sums.kind) == table.total)
            .then(|| Rc::clone(&sums.words))
    })
}

impl TableFacts {
    fn of(table: &SharedTable) -> TableFacts {
        let shown = table.shown_rows();
        let shares = table.row_shares();
        let mut starts = Vec::with_capacity(shown.len() + 1);
        let mut at = 0.0_f64;
        starts.push(at);
        for &r in &shown {
            at += f64::from(shares[r]);
            starts.push(at);
        }
        TableFacts {
            of: table.mark(),
            shown,
            starts,
            col_shares: table.shares(),
        }
    }

    /// The facts of note `id`'s table, kept from the last frame while it is the same, and its
    /// total row.
    fn kept(
        ctx: &egui::Context,
        id: usize,
        table: &SharedTable,
    ) -> (Rc<TableFacts>, Option<Rc<SumWords>>) {
        KEPT.with_borrow_mut(|kept| {
            // Tables of canvases long closed do not stay.
            if kept.len() >= 256 && !kept.contains_key(&id) {
                kept.clear();
            }
            let its = kept.entry(id).or_insert_with(|| KeptTable {
                facts: Rc::new(TableFacts::of(table)),
                sums: None,
            });
            if !table.is_marked(&its.facts.of) {
                its.facts = Rc::new(TableFacts::of(table));
            }
            Sums::follow(&mut its.sums, ctx, table);
            let sums = its.sums.as_ref().map(|s| Rc::clone(&s.words));
            (Rc::clone(&its.facts), sums)
        })
    }
}

#[cfg(test)]
thread_local! {
    /// The most cells a table drawn had in sight since a test set this to 0.
    pub(crate) static MOST_SEEN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Where a table note's cells are on the screen.
struct Grid<'a> {
    table: &'a NoteTable,
    shared: &'a SharedTable,
    facts: Rc<TableFacts>,
    sums: Option<Rc<SumWords>>,
    body: egui::Rect,
    rows: usize,
    cols: usize,
    /// The columns' edges, the table's own two with them.
    xs: Vec<f32>,
    rows_end: f32,
    /// The total row's height (0 without one).
    foot_h: f32,
    /// The height all rows share out, without the total row's.
    data_px: f32,
    /// The rows (by their place among those shown) and the columns in sight: only they are
    /// drawn and asked about, however many there are.
    seen: Range<usize>,
    seen_cols: Range<usize>,
    /// The joined cells that reach into them.
    near: Vec<CellMerge>,
    /// Where the header row is shown while its own place is above the view: its top and end.
    pinned: Option<(f32, f32)>,
}

impl<'a> Grid<'a> {
    fn new(
        shared: &'a SharedTable,
        (facts, sums): (Rc<TableFacts>, Option<Rc<SumWords>>),
        body: egui::Rect,
        clip: egui::Rect,
    ) -> Self {
        let table: &NoteTable = shared;
        let (rows, cols) = (table.rows.len(), table.cols());
        let total_row = table.total.is_some();
        // The rows' height; a total row under them is one average row more.
        let data_px = body.height() * rows as f32 / (rows + usize::from(total_row)) as f32;
        let foot_h = if total_row {
            data_px / rows as f32
        } else {
            0.0
        };
        let mut xs = Vec::with_capacity(cols + 1);
        let mut x = f64::from(body.min.x);
        xs.push(body.min.x);
        for s in &facts.col_shares {
            x += f64::from(*s) * f64::from(body.width());
            xs.push(x as f32);
        }
        xs[cols] = body.max.x;
        let mut g = Grid {
            table,
            shared,
            facts,
            sums,
            body,
            rows,
            cols,
            xs,
            rows_end: 0.0,
            foot_h,
            data_px,
            seen: 0..0,
            seen_cols: 0..0,
            near: Vec::new(),
            pinned: None,
        };
        let shown = g.facts.shown.len();
        g.rows_end = g.y(shown);
        // `clip` in sight: from the first row that ends in it to the last that starts in it.
        let from = g.facts.starts[1..].partition_point(|s| g.y_of(*s) < clip.min.y);
        let to = g.facts.starts[..shown].partition_point(|s| g.y_of(*s) <= clip.max.y);
        g.seen = from.min(to)..to;
        let from = g.xs[1..].partition_point(|x| *x < clip.min.x);
        let to = g.xs[..cols].partition_point(|x| *x <= clip.max.x);
        g.seen_cols = from.min(to)..to;
        if let (Some(&first), Some(&last)) = (
            g.facts.shown.get(g.seen.start),
            g.facts.shown[..g.seen.end].last(),
        ) {
            let cols = g.seen_cols.clone();
            let into = |m: &CellMerge| {
                m.r <= last && m.r + m.rows > first && m.c < cols.end && m.c + m.cols > cols.start
            };
            g.near = table.merges.iter().copied().filter(into).collect();
        }
        #[cfg(test)]
        MOST_SEEN.set(MOST_SEEN.get().max(g.seen.len() * g.seen_cols.len()));
        g
    }

    /// Keeps the header row at the top of `clip` while the rows under it are read.
    fn pin_header(&mut self, clip: egui::Rect) {
        let joined = || self.table.merges.iter().any(|m| m.r == 0 && m.rows > 1);
        if !self.table.header || self.shown().len() < 2 || joined() {
            return;
        }
        let high = self.y(1) - self.y(0);
        let top = clip.min.y;
        // Not where it would take most of the view, nor under the last row's end.
        if self.y(0) < top - 0.5 && high <= clip.height() * 0.4 && self.rows_end > top + high * 1.5
        {
            self.pinned = Some((top, top + high));
        }
    }

    /// Whether the header kept in sight is at `p`.
    fn on_pinned(&self, p: egui::Pos2) -> bool {
        self.pinned
            .is_some_and(|(top, end)| p.y >= top && p.y < end)
    }

    /// The header's cells in sight where it is kept: their columns and places.
    fn pinned_cells(&self) -> Vec<(usize, egui::Rect)> {
        let Some((top, end)) = self.pinned else {
            return Vec::new();
        };
        let mut cells: Vec<(usize, egui::Rect)> = Vec::new();
        for c in self.seen_cols.clone() {
            let (c, wide) = self.table.merge_at(0, c).map_or((c, 1), |m| (m.c, m.cols));
            if cells.last().is_none_or(|(last, _)| *last != c) {
                let x = egui::Rangef::new(self.xs[c], self.xs[c + wide]);
                cells.push((c, egui::Rect::from_x_y_ranges(x, top..=end)));
            }
        }
        cells
    }

    /// Where a part of the rows' height is: added up in f64, or the rows far down a long
    /// table stood unevenly.
    fn y_of(&self, part: f64) -> f32 {
        (f64::from(self.body.min.y) + part * f64::from(self.data_px)) as f32
    }

    /// Where the `at`th row shown starts.
    fn y(&self, at: usize) -> f32 {
        self.y_of(self.facts.starts[at])
    }

    /// Row `r`'s place among those shown.
    fn place(&self, r: usize) -> Option<usize> {
        if self.facts.shown.len() == self.rows {
            (r < self.rows).then_some(r)
        } else {
            self.facts.shown.binary_search(&r).ok()
        }
    }

    /// The rows shown.
    fn shown(&self) -> &[usize] {
        &self.facts.shown
    }

    /// The rows in sight.
    fn seen_rows(&self) -> &[usize] {
        &self.facts.shown[self.seen.clone()]
    }

    /// Whether cell (`r`, `c`) is in a row and a column in sight.
    fn sees(&self, r: usize, c: usize) -> bool {
        self.seen_cols.contains(&c) && self.place(r).is_some_and(|k| self.seen.contains(&k))
    }

    /// The cells in sight that hold words of their own: those of the rows and columns in
    /// sight, and the joined ones that reach into them from outside.
    fn seen_cells(&self) -> impl Iterator<Item = [usize; 2]> + '_ {
        let inside = self
            .seen_rows()
            .iter()
            .flat_map(|&r| self.seen_cols.clone().map(move |c| [r, c]))
            .filter(|&[r, c]| self.merge_at(r, c).is_none_or(|m| (m.r, m.c) == (r, c)));
        let from_outside = self
            .near
            .iter()
            .map(|m| [m.r, m.c])
            .filter(|&[r, c]| !self.sees(r, c));
        inside.chain(from_outside)
    }

    /// The joined cells cell (`r`, `c`) is part of. In sight, only the ones there are looked
    /// through.
    fn merge_at(&self, r: usize, c: usize) -> Option<CellMerge> {
        if self.table.merges.is_empty() {
            return None;
        }
        let near = self.near.iter().copied().find(|m| m.contains(r, c));
        near.or_else(|| {
            if self.sees(r, c) {
                None
            } else {
                self.table.merge_at(r, c)
            }
        })
    }

    /// The rows shown and the total row under them.
    fn all(&self) -> egui::Rect {
        egui::Rect::from_min_max(
            self.body.min,
            egui::pos2(self.body.max.x, self.rows_end + self.foot_h),
        )
    }

    fn height(&self, r: usize) -> f32 {
        self.place(r).map_or(0.0, |k| self.y(k + 1) - self.y(k))
    }

    fn cell_rect(&self, r: usize, c: usize) -> Option<egui::Rect> {
        let k = self.place(r)?;
        Some(egui::Rect::from_min_max(
            egui::pos2(self.xs[c], self.y(k)),
            egui::pos2(self.xs[c + 1], self.y(k + 1)),
        ))
    }

    /// A cell with the cells joined to it.
    fn span_rect(&self, r: usize, c: usize) -> Option<egui::Rect> {
        match self.merge_at(r, c) {
            Some(m) => {
                let a = self.cell_rect(m.r, m.c)?;
                let b = self.cell_rect(m.r + m.rows - 1, m.c + m.cols - 1)?;
                Some(a.union(b))
            }
            None => self.cell_rect(r, c),
        }
    }

    /// The cell at `p` (of joined cells, the one that holds their words).
    fn cell_at(&self, p: egui::Pos2) -> Option<[usize; 2]> {
        if !self.body.contains(p) || p.y >= self.rows_end {
            return None;
        }
        let last = self.shown().len().checked_sub(1)?;
        let k = self.facts.starts[1..].partition_point(|s| self.y_of(*s) <= p.y);
        let r = if self.on_pinned(p) {
            0
        } else {
            self.shown()[k.min(last)]
        };
        let c = self.xs[1..].partition_point(|edge| *edge <= p.x);
        Some(self.table.anchor(r, c.min(self.cols - 1)))
    }

    /// The cell at `p`, or the nearest one to it outside the cells.
    fn cell_near(&self, p: egui::Pos2) -> Option<[usize; 2]> {
        let (x0, x1) = (self.body.min.x, self.body.max.x);
        // Not the header kept over the rows: a drag up to it took all the rows out of sight.
        let y0 = self.pinned.map_or(self.body.min.y, |(_, end)| end);
        let y1 = self.rows_end.min(self.body.max.y);
        self.cell_at(egui::pos2(
            p.x.max(x0).min(x1 - 0.1),
            p.y.max(y0).min(y1 - 0.1),
        ))
    }

    /// The column whose right edge `p` is on: where a double click fits it to its words. The
    /// inner edges have grips that take the click; the table's own outer edges do not,
    /// so a click there does not open the cell either (its editor, taller than a short
    /// row, took the second click of the double click).
    fn col_edge(&self, p: egui::Pos2) -> Option<usize> {
        // Never more than a quarter of the column: zoomed out, one is a few pixels.
        let reach = |i: usize| EDGE_NEAR.min((self.xs[i] - self.xs[i - 1]) * 0.25);
        (self.seen_cols.start.max(1)..=self.seen_cols.end)
            .find(|&i| (p.x - self.xs[i]).abs() <= reach(i))
            .map(|i| i - 1)
    }

    /// The row whose lower edge `p` is on.
    fn row_edge(&self, p: egui::Pos2) -> Option<usize> {
        if self.on_pinned(p) {
            return None;
        }
        // The row over the first in sight too: its lower edge is at the top of the view.
        let from = self.seen.start.saturating_sub(1);
        (from..self.seen.end)
            .find(|&k| {
                let (top, end) = (self.y(k), self.y(k + 1));
                (p.y - end).abs() <= EDGE_NEAR.min((end - top) * 0.25)
            })
            .map(|k| self.shown()[k])
    }
}

/// Where it is kept that a drag is picking cells of table `id` (true: by the right button).
fn pick_drag_id(id: usize) -> Id {
    Id::unique(("note-table-pick", id))
}

/// The most lines of a column laid out to fit it to its words.
const FIT_MEASURED: usize = 200;

/// How near an edge a double click is on it.
const EDGE_NEAR: f32 = 4.0;

/// The blue of the cells picked, the cell typed in and the filter's mark: on the table's own
/// paper, whatever the theme.
const BLUE: Color32 = Color32::from_rgb(37, 99, 235);

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// A table note's paper and lines.
struct Paper {
    fill: Color32,
    edge: Color32,
    /// The header row: halfway between the paper and its lines; the total row a little.
    head: Color32,
    foot: Color32,
    /// The colours of the cells in sight that have their own.
    own: Rc<crate::node::FillMap>,
}

impl Paper {
    fn new(fill: Color32, edge: Color32, g: &Grid<'_>) -> Self {
        let outside: std::collections::HashSet<(usize, usize)> =
            g.near.iter().map(|m| (m.r, m.c)).collect();
        let wanted =
            |r, c| g.sees(r, c) || outside.contains(&(r, c)) || r == 0 && g.pinned.is_some();
        Paper {
            fill,
            edge,
            head: mix(fill, edge, 0.5),
            foot: mix(fill, edge, 0.3),
            own: Rc::new(g.table.fill_map(wanted)),
        }
    }

    fn of(&self, table: &NoteTable, r: usize, c: usize) -> Color32 {
        let plain = if table.is_head(r) {
            self.head
        } else {
            self.fill
        };
        self.own.get(r, c).map_or(plain, rgb)
    }
}

/// How a table note's words are written: its own font, in inks that read on its paper.
struct Words {
    style: MemoStyle,
    font: egui::FontId,
    /// The zoom they are laid out at.
    z: f32,
    /// Room between a cell's edge and its words.
    inset: f32,
    body: egui::TextFormat,
    head: egui::TextFormat,
    foot: egui::TextFormat,
    own: Rc<crate::node::FillMap>,
}

impl Words {
    fn of(&self, table: &NoteTable, r: usize, c: usize) -> egui::TextFormat {
        match self.own.get(r, c) {
            // On a cell's own colour, the words take an ink that reads on it.
            Some(own) => {
                crate::memofont::memo_format_on(&self.style, self.font.clone(), INK, rgb(own))
            }
            None if table.is_head(r) => self.head.clone(),
            None => self.body.clone(),
        }
    }
}

/// Where a table note is drawn, and which one it is.
#[derive(Clone, Copy)]
struct Place {
    idx: usize,
    id: usize,
    /// What may be drawn on, and what of it takes the pointer.
    clip: egui::Rect,
    hit: egui::Rect,
    z: f32,
}

impl Place {
    /// The zoom its words are laid out at.
    fn ui_z(&self) -> f32 {
        self.z.clamp(crate::node::LAYOUT_ZOOM_FLOOR, 2.5)
    }

    fn shows_text(&self) -> bool {
        self.z >= crate::node::LAYOUT_ZOOM_FLOOR
    }
}

/// What the pointer did to a table note's cells.
#[derive(Default)]
struct Pressed {
    /// The cell to type in.
    cell: Option<[usize; 2]>,
    /// The column and the row to fit to their words.
    fit_col: Option<usize>,
    fit_row: Option<usize>,
}

/// What a key pressed in the cell being typed in asks for.
#[derive(Default)]
struct CellKeys {
    go: Option<[usize; 2]>,
    /// Past the last cell: a new row.
    grow: bool,
    finish: bool,
    new_line: bool,
    paste: Option<String>,
}

/// The lines and colours of a table: the header row, the cells' own colours, the total row,
/// joined cells and the filter's mark.
fn paint_lines(p: &egui::Painter, g: &Grid<'_>, paper: &Paper, ui_z: f32) {
    let table = g.table;
    if table.header
        && let (Some(a), Some(b)) = (g.cell_rect(0, 0), g.cell_rect(0, g.cols - 1))
    {
        p.rect_filled(a.union(b), 0.0, paper.head);
    }
    if !table.fills.is_empty() {
        // Rows thinner than a pixel: one of those on the same pixel stands for them.
        let high = (g.y(g.seen.end) - g.y(g.seen.start)) / g.seen.len().max(1) as f32;
        let step = (1.0 / high.max(1e-3)).ceil() as usize;
        for k in g.seen.clone().step_by(step.max(1)) {
            let r = g.shown()[k];
            let (top, end) = (g.y(k), g.y((k + step).min(g.seen.end)));
            // Cells of one colour side by side are one piece.
            let mut run: Option<(egui::Rect, [u8; 3])> = None;
            for c in g.seen_cols.clone() {
                let rect = egui::Rect::from_min_max(
                    egui::pos2(g.xs[c], top),
                    egui::pos2(g.xs[c + 1], end),
                );
                let own = paper.own.get(r, c).map(|rgb| (rgb, rect));
                match (&mut run, own) {
                    (Some((all, of)), Some((rgb, rect))) if *of == rgb => *all = all.union(rect),
                    (_, own) => {
                        if let Some((all, of)) = run.take() {
                            p.rect_filled(all, 0.0, rgb(of));
                        }
                        run = own.map(|(rgb, rect)| (rect, rgb));
                    }
                }
            }
            if let Some((all, of)) = run {
                p.rect_filled(all, 0.0, rgb(of));
            }
        }
    }
    let line = egui::Stroke::new(1.0_f32, paper.edge);
    // Lines closer than this run into one grey: zoomed far out they are left off.
    let apart = |from: f32, to: f32, n: usize| n > 0 && (to - from) / n as f32 >= 2.0;
    if apart(g.y(g.seen.start), g.y(g.seen.end), g.seen.len()) {
        for k in g.seen.start.max(1)..g.seen.end {
            let y = g.y(k);
            p.line_segment(
                [egui::pos2(g.body.min.x, y), egui::pos2(g.body.max.x, y)],
                line,
            );
        }
    }
    if table.total.is_some() {
        let foot = egui::Rect::from_min_max(
            egui::pos2(g.body.min.x, g.rows_end),
            egui::pos2(g.body.max.x, g.rows_end + g.foot_h),
        );
        p.rect_filled(foot, 0.0, paper.foot);
        // Two lines over it, as a sum is ruled off on paper.
        for dy in [0.0, 2.0] {
            p.line_segment(
                [
                    egui::pos2(g.body.min.x, g.rows_end + dy),
                    egui::pos2(g.body.max.x, g.rows_end + dy),
                ],
                line,
            );
        }
    }
    let cols = g.seen_cols.clone();
    if apart(g.xs[cols.start], g.xs[cols.end], cols.len()) {
        for &x in &g.xs[cols.start.max(1)..cols.end.max(1)] {
            p.line_segment(
                [
                    egui::pos2(x, g.body.min.y),
                    egui::pos2(x, g.rows_end + g.foot_h),
                ],
                line,
            );
        }
    }
    // Joined cells are one cell: the lines inside them are covered.
    for m in &g.near {
        if let Some(rect) = g.span_rect(m.r, m.c) {
            p.rect_filled(rect.shrink(0.5), 0.0, paper.of(table, m.r, m.c));
        }
    }
    p.rect_stroke(g.all(), 0.0, line, egui::StrokeKind::Inside);
    // The column a filter is on: a small funnel in its header.
    if let Some(f) = &table.filter
        && let Some(head) = g.cell_rect(g.shown().first().copied().unwrap_or(0), f.col)
    {
        paint_funnel(p, head, ui_z);
    }
}

fn paint_funnel(p: &egui::Painter, head: egui::Rect, ui_z: f32) {
    let s = (5.0 * ui_z).max(3.0);
    let tip = egui::pos2(head.max.x - s * 1.6, head.center().y + s * 0.6);
    p.add(egui::Shape::convex_polygon(
        vec![
            egui::pos2(tip.x - s, tip.y - s * 1.2),
            egui::pos2(tip.x + s, tip.y - s * 1.2),
            tip,
        ],
        BLUE,
        egui::Stroke::NONE,
    ));
}

/// The header row over the rows read under it. Gives back the cells whose words did not fit.
fn paint_pinned(
    ui: &egui::Ui,
    g: &Grid<'_>,
    words: &Words,
    paper: &Paper,
    clip: egui::Rect,
) -> Vec<(egui::Rect, [usize; 2])> {
    let Some((top, end)) = g.pinned else {
        return Vec::new();
    };
    let table = g.table;
    let whole = egui::Rect::from_x_y_ranges(g.body.x_range(), top..=end);
    let p = ui
        .painter()
        .with_clip_rect(whole.expand(1.0).intersect(clip));
    let line = egui::Stroke::new(1.0_f32, paper.edge);
    p.rect_filled(whole, 0.0, paper.head);
    let mut cut_cells = Vec::new();
    for (c, rect) in g.pinned_cells() {
        if let Some(own) = paper.own.get(0, c) {
            p.rect_filled(rect, 0.0, rgb(own));
        }
        if c > 0 {
            p.vline(rect.min.x, rect.y_range(), line);
        }
        let text = &table.rows[0][c];
        let inner = p.with_clip_rect(rect.shrink(1.0).intersect(clip));
        if !text.is_empty()
            && paint_cell_text(
                ui,
                &inner,
                text,
                &words.of(table, 0, c),
                rect.shrink2(egui::vec2(words.inset, 1.0)),
                table.align(0, c, text),
                table.wrap,
                true,
                words.font.size,
            )
        {
            cut_cells.push((rect, [0, c]));
        }
        if table.filter.as_ref().is_some_and(|f| f.col == c) {
            paint_funnel(&p, rect, words.z);
        }
    }
    p.rect_stroke(whole, 0.0, line, egui::StrokeKind::Inside);
    p.hline(
        whole.x_range(),
        end - 0.5,
        egui::Stroke::new(2.0_f32, paper.edge),
    );
    cut_cells
}

/// The cells' words. Gives back the cells whose words did not all fit, for the tooltip.
fn paint_words(
    ui: &egui::Ui,
    g: &Grid<'_>,
    words: &Words,
    clip: egui::Rect,
    editing: Option<[usize; 2]>,
) -> Vec<(egui::Rect, [usize; 2])> {
    let table = g.table;
    let mut cut_cells = Vec::new();
    for [r, c] in g.seen_cells() {
        let text = &table.rows[r][c];
        if text.is_empty() || editing == Some([r, c]) {
            continue;
        }
        let Some(rect) = g.span_rect(r, c).filter(|rect| rect.intersects(clip)) else {
            continue;
        };
        let head = table.is_head(r);
        let f = words.of(table, r, c);
        let p = ui
            .painter()
            .with_clip_rect(rect.shrink(1.0).intersect(clip));
        let inner = rect.shrink2(egui::vec2(words.inset, 1.0));
        // The header row stands out; a bold table is bold throughout.
        if paint_cell_text(
            ui,
            &p,
            text,
            &f,
            inner,
            table.align(r, c, text),
            table.wrap,
            head || words.style.bold,
            words.font.size,
        ) {
            cut_cells.push((rect, [r, c]));
        }
    }
    cut_cells
}

/// The total row's words.
fn paint_totals(ui: &egui::Ui, lang: Lang, g: &Grid<'_>, words: &Words, clip: egui::Rect) {
    let table = g.table;
    if let Some(sums) = &g.sums {
        let label = t(
            lang,
            if table.total == Some(crate::node::TableTotal::Average) {
                "평균"
            } else {
                "합계"
            },
        );
        for (c, sum) in sums.iter().enumerate() {
            if !g.seen_cols.contains(&c) {
                continue;
            }
            let rect = egui::Rect::from_min_max(
                egui::pos2(g.xs[c], g.rows_end),
                egui::pos2(g.xs[c + 1], g.rows_end + g.foot_h),
            );
            // On the column's side, as the cells over it.
            let (text, auto) = match sum {
                Some(v) => (v.as_str(), CellAlign::Right),
                None if c == 0 => (label, CellAlign::Left),
                None => continue,
            };
            let align = match table.col_align(c) {
                CellAlign::Auto => auto,
                set => set,
            };
            let p = ui
                .painter()
                .with_clip_rect(rect.shrink(1.0).intersect(clip));
            paint_cell_text(
                ui,
                &p,
                text,
                &words.foot,
                rect.shrink2(egui::vec2(words.inset, 1.0)),
                align,
                false,
                true,
                words.font.size,
            );
        }
    }
}

/// How many rows the filter hides, said under the ones it leaves.
fn paint_hidden(ui: &egui::Ui, lang: Lang, g: &Grid<'_>, words: &Words, clip: egui::Rect) {
    let hidden = g.rows - g.shown().len();
    let px = words.font.size;
    if hidden > 0 && g.all().max.y + px < g.body.max.y {
        // One line, ended with "…" where a narrow table cuts it.
        let mut job = egui::text::LayoutJob::simple_singleline(
            t(lang, "{n}행 숨김 · 표 메뉴 «정렬·거르기»에서 해제")
                .replace("{n}", &hidden.to_string()),
            egui::FontId::proportional((px * 0.85).max(8.0)),
            INK_SUB,
        );
        job.wrap.max_width = (g.body.width() - 2.0 * words.inset).max(1.0);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter().with_clip_rect(g.body.intersect(clip)).galley(
            egui::pos2(g.body.min.x + words.inset, g.all().max.y + 3.0 * words.z),
            galley,
            INK_SUB,
        );
    }
}

/// The cells picked: tinted, in a blue frame.
fn paint_picked(painter: &egui::Painter, g: &Grid<'_>, [r0, c0, r1, c1]: [usize; 4]) {
    let first = (r0..=r1).find_map(|r| g.cell_rect(r, c0));
    let last = (r0..=r1).rev().find_map(|r| g.cell_rect(r, c1));
    if let (Some(a), Some(b)) = (first, last) {
        let rect = a.union(b);
        painter.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(37, 99, 235, 36));
        painter.rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(2.0_f32, BLUE),
            egui::StrokeKind::Inside,
        );
    }
}

/// For a screen reader: the painted words are no widgets, so each cell in view is told as a
/// cell of its row and column (only built while one is listening). Zoomed far out over a big
/// table, the first few thousand of them.
fn tell_cells(ctx: &egui::Context, id: usize, g: &Grid<'_>, clip: egui::Rect) {
    let pinned = g.pinned_cells();
    let under = g.seen_cells().filter(|[r, _]| pinned.is_empty() || *r > 0);
    let heads = pinned.iter().map(|(c, _)| [0, *c]);
    for [r, c] in heads.chain(under).take(5_000) {
        let kept = pinned.iter().find(|(at, _)| r == 0 && *at == c);
        let rect = kept.map(|(_, rect)| *rect).or_else(|| g.span_rect(r, c));
        let Some(rect) = rect.filter(|rc| rc.intersects(clip)) else {
            continue;
        };
        let text = &g.table.rows[r][c];
        ctx.accesskit_node_builder(Id::unique(("note-cell-a11y", id, r, c)), |node| {
            node.set_role(egui::accesskit::Role::Cell);
            node.set_label(text.as_str());
            node.set_row_index(r);
            node.set_column_index(c);
            node.set_bounds(egui::accesskit::Rect {
                x0: rect.min.x.into(),
                y0: rect.min.y.into(),
                x1: rect.max.x.into(),
                y1: rect.max.y.into(),
            });
        });
    }
}

/// The keys pressed in the cell being typed in that are the table's: to another cell, a line
/// break, a range pasted. Taken out of the frame, so the cell's text box does not see them.
fn cell_keys(ctx: &egui::Context, g: &Grid<'_>, [r, c]: [usize; 2], cell_id: Id) -> CellKeys {
    let mut k = CellKeys::default();
    let now = &g.table.rows[r][c];
    let lines = now.contains('\n');
    // In a cell of several lines the arrows go up and down its lines first.
    let (first_line, last_line) = if lines {
        let at = egui::text_edit::TextEditState::load(ctx, cell_id)
            .and_then(|s| s.cursor.char_range())
            .map_or(0, |range| range.primary.index.0);
        let before = now.chars().take(at).filter(|ch| *ch == '\n').count();
        (before == 0, before == now.matches('\n').count())
    } else {
        (true, true)
    };
    let filtered = g.table.filter.is_some();
    let of_lines = lines || g.table.wrap;
    ctx.input_mut(|i| {
        // A range copied from a spreadsheet fills the cells from here, not this one. One cell
        // of it, which comes with a line break of its own, goes in where the cursor is, as
        // words do: it took the place of what was typed there.
        if let Some(at) = i
            .events
            .iter()
            .position(|e| matches!(e, egui::Event::Paste(s) if s.contains(['\t', '\n', '\r'])))
            && let egui::Event::Paste(s) = i.events.remove(at)
        {
            let one = match crate::node::parse_tsv(&s).as_slice() {
                [row] if row.len() == 1 => Some(crate::node::clean_cell(&row[0])),
                _ => None,
            };
            match one.filter(|cell| of_lines || !cell.contains('\n')) {
                Some(cell) => i.events.insert(at, egui::Event::Paste(cell)),
                None => k.paste = Some(s),
            }
        }
        let none = egui::Modifiers::NONE;
        if take_key(i, egui::Modifiers::SHIFT, egui::Key::Tab) {
            k.go = cell_before(g.table, g.shown(), r, c);
        } else if take_key(i, none, egui::Key::Tab) {
            k.go = cell_after(g.table, g.shown(), r, c);
            // Past the last cell, as in a word processor: a new row.
            k.grow = k.go.is_none() && !filtered;
        } else if take_key(i, egui::Modifiers::ALT, egui::Key::Enter) {
            k.new_line = true;
        } else if take_key(i, egui::Modifiers::SHIFT, egui::Key::Enter) {
            k.go = cell_above(g.table, g.shown(), r, c);
        } else if take_key(i, none, egui::Key::Enter) {
            k.go = cell_below(g.table, g.shown(), r, c);
            k.finish = k.go.is_none();
        } else if first_line && take_key(i, none, egui::Key::ArrowUp) {
            k.go = cell_above(g.table, g.shown(), r, c);
        } else if last_line && take_key(i, none, egui::Key::ArrowDown) {
            k.go = cell_below(g.table, g.shown(), r, c);
        }
    });
    k
}

impl App {
    /// A table note's cells in `body`, drawn at zoom `z`: the cell being typed in as a text
    /// box. A click on another cell types in it (zoomed far out, in the lens), Shift+click
    /// or a drag with the right button, with Shift or while a cell is typed in picks cells, a
    /// right click opens the table menu for that cell, any other drag moves the table, a
    /// column's or row's edge is dragged to change its size and
    /// double-clicked to fit it to its words.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn note_table(
        &mut self,
        ui: &mut egui::Ui,
        idx: usize,
        body: egui::Rect,
        clip: egui::Rect,
        hit: egui::Rect,
        z: f32,
        fill: Color32,
        edge: Color32,
    ) -> TableOut {
        let lang = self.config.lang;
        let mut out = TableOut::default();
        let id = self.notes[idx].id;
        // Asked since the last frame: columns fitted to their words, rows grown to them. Only
        // drawing knows how wide the words are.
        if self.table_fit_cols.contains(&id) {
            self.table_fit_cols.retain(|x| *x != id);
            self.fit_table_cols(ui.ctx(), id, None, false);
            ui.ctx().request_repaint();
        }
        if self.table_fit.contains(&id) {
            self.table_fit.retain(|x| *x != id);
            self.fit_table_rows(ui.ctx(), id, None, false, false);
            ui.ctx().request_repaint();
        }
        // The one row typed in: all of a big table's took their time at every letter.
        for (tid, r) in std::mem::take(&mut self.table_fit_row) {
            if tid == id {
                self.fit_table_rows(ui.ctx(), id, Some(r), false, false);
                ui.ctx().request_repaint();
            } else {
                self.table_fit_row.push((tid, r));
            }
        }
        // The row typed in stays in sight whatever its cell says by now, until it is left. One
        // that was out of sight already is not brought back.
        let typed = self.note_cell.filter(|c| c.0 == id).map(|c| c.1);
        let shown = |r: &usize| (self.notes[idx].table.as_ref()).is_some_and(|t| t.shows_row(*r));
        let typed = typed.filter(shown);
        let filter = |n: &crate::node::CanvasNote| Some(n.table.as_ref()?.filter.as_ref()?.typed);
        if filter(&self.notes[idx]).is_some_and(|was| was != typed)
            && let Some(f) = (self.notes[idx].table.as_mut()).and_then(|t| t.filter.as_mut())
        {
            f.typed = typed;
        }
        // Shared, not copied; while it is held, what is written to the note's makes a new one.
        let Some(table) = self.notes[idx].table.clone() else {
            return out;
        };
        if table.rows.is_empty() || table.cols() == 0 || body.width() < 2.0 || body.height() < 2.0 {
            return out;
        }
        let facts = TableFacts::kept(ui.ctx(), id, &table);
        let mut g = Grid::new(&table, facts, body, clip);
        // Not over the header itself while it is typed in, nor in a picture of the canvas.
        let on_head = self
            .note_cell
            .is_some_and(|(cid, r, _)| (cid, r) == (id, 0));
        if z >= crate::node::LAYOUT_ZOOM_FLOOR && !on_head && !self.shooting {
            g.pin_header(clip);
        }
        let at = Place {
            idx,
            id,
            clip,
            hit,
            z,
        };
        // A row or column taken out, a filter or an undo may have taken the cell being typed
        // in; joined cells may have covered it.
        if let Some((cid, r, c)) = self.note_cell
            && cid == id
            && (c >= g.cols || g.place(r).is_none() || g.table.covered(r, c))
        {
            self.note_cell = None;
        }
        if self.table_sel.is_some_and(|s| {
            s.id == id && (s.a[0].max(s.b[0]) >= g.rows || s.a[1].max(s.b[1]) >= g.cols)
        }) {
            self.table_sel = None;
        }
        let picked_cells = self
            .table_sel
            .filter(|s| s.id == id)
            .map(|s| table.span(s.a, s.b));
        let editing = self
            .note_cell
            .filter(|(cid, ..)| *cid == id)
            .map(|(_, r, c)| [r, c]);
        let paper = Paper::new(fill, edge, &g);
        let painter = ui
            .painter()
            .with_clip_rect(g.all().expand(1.0).intersect(clip));
        paint_lines(&painter, &g, &paper, at.ui_z());
        let words = self.table_words(ui.ctx(), at, &paper);
        let mut cut_cells = Vec::new();
        if at.shows_text() {
            cut_cells = paint_words(ui, &g, &words, clip, editing);
            paint_totals(ui, lang, &g, &words, clip);
            paint_hidden(ui, lang, &g, &words, clip);
        }
        // Not in a picture of the canvas.
        if let Some(range) = picked_cells.filter(|_| !self.shooting) {
            paint_picked(&painter, &g, range);
        }
        cut_cells.extend(paint_pinned(ui, &g, &words, &paper, clip));
        // What of the rows is under the header kept in sight is not to be seen or grabbed.
        let under = match g.pinned {
            Some((_, end)) => {
                let below = |r: egui::Rect| r.with_min_y(r.min.y.max(end));
                Place {
                    clip: below(clip),
                    hit: below(hit),
                    ..at
                }
            }
            None => at,
        };
        tell_cells(ui.ctx(), id, &g, clip);
        let mut did = self.table_pointer(ui, at, &g, editing, picked_cells, &cut_cells, &mut out);
        self.table_col_edges(ui, at, &g, &mut did);
        self.table_row_edges(ui, under, &g, &mut did);
        if let Some(c) = did.fit_col {
            self.fit_table_cols(ui.ctx(), id, Some(c), true);
        }
        if let Some(r) = did.fit_row {
            self.fit_table_rows(ui.ctx(), id, Some(r), true, true);
        }
        if let Some(cell) = editing.filter(|_| at.shows_text()) {
            self.table_cell(ui, under, &g, cell, &words, &paper, did.cell);
        } else if let Some(to) = did.cell {
            self.pick_cell(ui.ctx(), id, to);
        }
        out
    }

    fn table_words(&mut self, ctx: &egui::Context, at: Place, paper: &Paper) -> Words {
        let style = self.notes[at.idx].style.clone();
        let ui_z = at.ui_z();
        let font = self
            .memo_fonts
            .font_id(ctx, &style, crate::node::NOTE_TEXT_SIZE * ui_z, ui_z);
        let on = |fill| crate::memofont::memo_format_on(&style, font.clone(), INK, fill);
        Words {
            inset: crate::node::TABLE_CELL_INSET * ui_z,
            body: on(paper.fill),
            head: on(paper.head),
            foot: on(paper.foot),
            z: ui_z,
            font,
            style,
            own: Rc::clone(&paper.own),
        }
    }

    /// The pointer on the cells: typing in one, picking several, the menu, moving the table.
    /// `picked_cells`: the ones picked as the frame began.
    #[allow(clippy::too_many_arguments)]
    fn table_pointer(
        &mut self,
        ui: &egui::Ui,
        at: Place,
        g: &Grid<'_>,
        editing: Option<[usize; 2]>,
        picked_cells: Option<[usize; 4]>,
        cut_cells: &[(egui::Rect, [usize; 2])],
        out: &mut TableOut,
    ) -> Pressed {
        let lang = self.config.lang;
        let id = at.id;
        let mut did = Pressed::default();
        let mut body_resp = ui.interact(
            g.body.intersect(at.hit),
            Id::unique(("note-table", id)),
            Sense::click_and_drag(),
        );
        body_resp.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Table,
                true,
                t(lang, "표 {r}행 × {c}열")
                    .replace("{r}", &g.rows.to_string())
                    .replace("{c}", &g.cols.to_string()),
            )
        });
        // A cell's words that did not fit: all of them, under the pointer.
        if let Some(p) = body_resp.hover_pos()
            && let Some((_, [r, c])) = (cut_cells.iter())
                .find(|(rect, [r, _])| rect.contains(p) && (*r == 0 || !g.on_pinned(p)))
        {
            let text = &g.table.rows[*r][*c];
            body_resp =
                body_resp.on_hover_text_at_pointer(text.chars().take(600).collect::<String>());
        }
        let shift = ui.input(|i| i.modifiers.shift);
        // A drag picks cells with the right button (its menu opens where it ends), with
        // Shift, or while the table is being worked in: a cell typed in, or cells picked. Any
        // other drag moves the table, and so does its header strip always.
        let pick_drag = pick_drag_id(id);
        let right = egui::PointerButton::Secondary;
        let by_right = body_resp.drag_started_by(right) && !self.right_click_spent;
        let working = editing.is_some() || picked_cells.is_some();
        if (by_right
            || body_resp.drag_started_by(egui::PointerButton::Primary) && (shift || working))
            && self.linking.is_none()
            && let Some(cell) = ui
                .input(|i| i.pointer.press_origin())
                .and_then(|p| g.cell_at(p))
        {
            ui.ctx().data_mut(|d| d.insert_temp(pick_drag, by_right));
            self.pick_range(id, [cell[0], cell[1], cell[0], cell[1]]);
        }
        // Held by the button, not by the cells' response: a drag that began in the box of the
        // cell typed in goes on after the box is gone.
        let picking = ui.ctx().data(|d| d.get_temp::<bool>(pick_drag));
        let mut menu_at = None;
        if let Some(by_right) = picking {
            let button = if by_right {
                right
            } else {
                egui::PointerButton::Primary
            };
            let (down, p) = ui.input(|i| (i.pointer.button_down(button), i.pointer.latest_pos()));
            if let Some(cell) = p.and_then(|p| g.cell_near(p))
                && let Some(s) = self.table_sel.as_mut().filter(|s| s.id == id)
            {
                s.b = cell;
                if !down && by_right {
                    menu_at = Some(cell);
                }
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::Cell);
            if !down {
                ui.ctx().data_mut(|d| d.remove::<bool>(pick_drag));
            }
        } else if body_resp.dragged_by(right) {
            // Not a move: a right press that only ended link mode.
        } else {
            if body_resp.left_dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            } else if body_resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            }
            out.drag_started = body_resp.left_drag_started();
            if body_resp.left_dragged() {
                out.drag = Some(body_resp.drag_delta());
            }
        }
        if body_resp.clicked()
            && let Some(cell) = body_resp.interact_pointer_pos().and_then(|p| g.cell_at(p))
        {
            if shift {
                // From the cells picked, or the cell being typed in, to this one.
                let from = self
                    .table_sel
                    .filter(|s| s.id == id)
                    .map(|s| s.a)
                    .or(editing)
                    .unwrap_or(cell);
                self.table_sel = Some(TableSel {
                    id,
                    a: from,
                    b: cell,
                });
                if editing.is_some() {
                    self.note_cell = None;
                }
            } else {
                if self.table_sel.is_some_and(|s| s.id == id) {
                    self.table_sel = None;
                }
                // The header kept in sight is no place to type in: its own is out of view.
                let elsewhere = body_resp.interact_pointer_pos().is_some_and(|p| {
                    g.col_edge(p).is_some() || g.row_edge(p).is_some() || g.on_pinned(p)
                });
                if !elsewhere {
                    did.cell = Some(cell);
                }
            }
        }
        // A press elsewhere lets the cells picked go (not one in this table's menu, nor on the
        // bar over it, whose buttons are about them).
        if picking.is_none()
            && self.table_sel.is_some_and(|s| s.id == id)
            && ui.input(|i| i.pointer.primary_pressed())
            && !body_resp.contains_pointer()
            && !egui::Popup::is_any_open(ui.ctx())
            && !(ui.ctx().pointer_interact_pos()).is_some_and(|p| self.on_note_bar(ui.ctx(), id, p))
        {
            self.table_sel = None;
        }
        // A column's or row's edge double-clicked: as wide or as high as its words.
        if body_resp.double_clicked()
            && let Some(p) = body_resp.interact_pointer_pos()
        {
            if let Some(c) = g.col_edge(p) {
                did.fit_col = Some(c);
            } else if let Some(r) = g.row_edge(p) {
                did.fit_row = Some(r);
            }
        }
        // The menu is about the cell it was opened on.
        let menu_key = Id::unique(("note-table-menu", id));
        // The box of the cell being typed in took the right click: the menu is the table's.
        let on_box = Id::unique(("note-table-box-menu", id));
        let box_cell = ui.ctx().data_mut(|d| d.remove_temp::<[usize; 2]>(on_box));
        menu_at = menu_at.or(box_cell);
        if let Some(cell) = menu_at {
            ui.ctx().data_mut(|d| d.insert_temp(menu_key, cell));
        } else if body_resp.secondary_clicked()
            && let Some(cell) = body_resp.interact_pointer_pos().and_then(|p| g.cell_at(p))
        {
            ui.ctx().data_mut(|d| d.insert_temp(menu_key, cell));
            // Opened outside the cells picked, it is about that cell alone.
            if let Some([r0, c0, r1, c1]) = picked_cells
                && !(cell[0] >= r0 && cell[0] <= r1 && cell[1] >= c0 && cell[1] <= c1)
            {
                self.table_sel = None;
            }
        }
        if !self.right_click_spent {
            let picked_now = self
                .table_sel
                .filter(|s| s.id == id)
                .map(|s| g.table.span(s.a, s.b));
            let card = self.one_selected_title();
            let mut menu = egui::Popup::context_menu(&body_resp);
            if menu_at.is_some() {
                menu = menu.open_memory(egui::SetOpenCommand::Bool(true));
            }
            menu.show(|ui| {
                let cell = ui
                    .ctx()
                    .data(|d| d.get_temp::<[usize; 2]>(menu_key))
                    .unwrap_or([0, 0]);
                let info = TableMenuInfo::of(g.shared, cell, picked_now, card.clone());
                // Longer than a low window, it scrolls: its last rows were out of reach.
                let high = (ui.ctx().content_rect().height() - 24.0).max(80.0);
                let pick = egui::ScrollArea::vertical()
                    .max_height(high)
                    // Not only the room under the pointer: the menu moves up to fit.
                    .min_scrolled_height(high)
                    .show(ui, |ui| table_menu(ui, lang, &info))
                    .inner;
                if let Some(pick) = pick {
                    out.picks.push((pick, Some(cell)));
                }
            });
        }
        did
    }

    /// The columns' edges, over the cells.
    fn table_col_edges(&mut self, ui: &egui::Ui, at: Place, g: &Grid<'_>, did: &mut Pressed) {
        // Column edges, over the cells: dragged, the columns on both sides share the room.
        // Those in sight, and the one being dragged wherever it is.
        let held_key = Id::unique(("note-col-edge-held", at.id));
        let held = ui.ctx().data(|d| d.get_temp::<usize>(held_key));
        let seen = g.seen_cols.start.max(1)..(g.seen_cols.end + 1).min(g.cols);
        let away = held.filter(|i| !seen.contains(i) && (1..g.cols).contains(i));
        for i in seen.chain(away) {
            let x = g.xs[i];
            let grip = egui::Rect::from_min_max(
                egui::pos2(x - 3.0, g.body.min.y),
                egui::pos2(x + 3.0, g.rows_end + g.foot_h),
            );
            // It takes clicks too: a double click on it fits the column to its words (the
            // cells under it did not get the click).
            let er = ui.interact(
                grip.intersect(at.hit),
                Id::unique(("note-col-edge", at.id, i)),
                Sense::click_and_drag(),
            );
            if er.hovered() || er.left_dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            if er.double_clicked() {
                did.fit_col = Some(i - 1);
            }
            if er.left_drag_started() {
                self.push_undo_gesture();
                ui.ctx().data_mut(|d| d.insert_temp(held_key, i));
            }
            let shares = &g.facts.col_shares;
            if er.left_dragged() && er.drag_delta().x != 0.0 {
                let (a, b) = (shares[i - 1], shares[i]);
                let least = (crate::node::TABLE_COL_MIN * at.z / g.body.width())
                    .min(a)
                    .min(b);
                let d = (er.drag_delta().x / g.body.width()).clamp(least - a, b - least);
                let mut widths = shares.clone();
                widths[i - 1] = a + d;
                widths[i] = b - d;
                if let Some(t) = self.notes[at.idx].table.as_mut() {
                    t.widths = widths;
                }
                self.dirty = true;
            }
            if er.left_drag_stopped() {
                ui.ctx().data_mut(|d| d.remove::<usize>(held_key));
                if g.table.wrap {
                    self.table_fit.push(at.id);
                }
            }
        }
    }

    /// The rows' edges, over the cells.
    fn table_row_edges(&mut self, ui: &egui::Ui, at: Place, g: &Grid<'_>, did: &mut Pressed) {
        // Row edges: dragged, the rows on both sides share the room, neither lower than a
        // line of its words.
        let row_least =
            crate::node::table_row_min(crate::tables::text_px(&self.notes[at.idx])) * at.z;
        // Those in sight (the edge at the top of the view with them), and the one dragged.
        let held_key = Id::unique(("note-row-edge-held", at.id));
        let held = ui.ctx().data(|d| d.get_temp::<usize>(held_key));
        let last = g.shown().len().saturating_sub(1);
        let seen = g.seen.start.saturating_sub(1)..g.seen.end.min(last);
        let away = held
            .and_then(|r| g.place(r))
            .filter(|k| !seen.contains(k) && *k < last);
        for k in seen.chain(away) {
            let (r, next) = (g.shown()[k], g.shown()[k + 1]);
            let joined_over = g.near.iter().any(|m| m.r <= r && m.r + m.rows > next);
            // Zoomed out (rows a few pixels high), the grips would cover the cells and take
            // the click that types in one: the lens, at a readable size, has them.
            let roomy = at.shows_text() && g.height(r) >= 12.0 && g.height(next) >= 12.0;
            if next != r + 1 || joined_over || !roomy {
                continue;
            }
            let y = g.y(k + 1);
            let grip = egui::Rect::from_min_max(
                egui::pos2(g.body.min.x, y - 3.0),
                egui::pos2(g.body.max.x, y + 3.0),
            );
            let er = ui.interact(
                grip.intersect(at.hit),
                Id::unique(("note-row-edge", at.id, r)),
                Sense::click_and_drag(),
            );
            if er.hovered() || er.left_dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
            if er.double_clicked() {
                did.fit_row = Some(r);
            }
            if er.left_drag_started() {
                self.push_undo_gesture();
                ui.ctx().data_mut(|d| d.insert_temp(held_key, r));
            }
            if er.left_drag_stopped() {
                ui.ctx().data_mut(|d| d.remove::<usize>(held_key));
            }
            if er.left_dragged() && er.drag_delta().y != 0.0 {
                let mut hs = g.table.row_shares();
                let (a, b) = (hs[r], hs[next]);
                let least = (row_least / g.data_px).min(a).min(b);
                let d = (er.drag_delta().y / g.data_px).clamp(least - a, b - least);
                hs[r] = a + d;
                hs[next] = b - d;
                if let Some(t) = self.notes[at.idx].table.as_mut() {
                    t.heights = hs;
                }
                self.dirty = true;
            }
        }
    }

    /// The cell being typed in, `[r, c]`. `picked`: the one a click asked for.
    #[allow(clippy::too_many_arguments)]
    fn table_cell(
        &mut self,
        ui: &mut egui::Ui,
        at: Place,
        g: &Grid<'_>,
        [r, c]: [usize; 2],
        words: &Words,
        paper: &Paper,
        picked: Option<[usize; 2]>,
    ) {
        // The cell being typed in (with the cells joined to it).
        let Some(cell) = g.span_rect(r, c) else {
            return;
        };
        let cell_id = Id::unique(("note-cell", at.id, r, c));
        // Put in this cell anew: rows and columns may have moved under the id, and Ctrl+Z
        // brought the words of the cell that was here before into it (12-22, N14).
        if self.note_cell_focus
            && let Some(mut state) = egui::text_edit::TextEditState::load(ui.ctx(), cell_id)
        {
            state.clear_undoer();
            state.store(ui.ctx(), cell_id);
        }
        let focused = ui.ctx().memory(|m| m.has_focus(cell_id));
        let now = &g.table.rows[r][c];
        let lines = now.contains('\n');
        let mut k = if focused {
            cell_keys(ui.ctx(), g, [r, c], cell_id)
        } else {
            CellKeys::default()
        };
        if k.new_line {
            self.table_cell_break(ui.ctx(), at, [r, c], cell_id);
        }
        ui.painter().with_clip_rect(at.clip).rect_filled(
            cell.shrink(0.5),
            0.0,
            paper.of(g.table, r, c),
        );
        let f = words.of(g.table, r, c);
        let ink = f.color;
        let wrap = g.table.wrap;
        let (align, side) = match g.table.align(r, c, now) {
            CellAlign::Right => (egui::Align2::RIGHT_CENTER, TextAlign::Right),
            CellAlign::Center => (egui::Align2::CENTER_CENTER, TextAlign::Center),
            _ => (egui::Align2::LEFT_CENTER, TextAlign::Left),
        };
        // The box moves its words as one piece: of several lines each is on its side by the
        // layout, or the shorter ones left it for as long as they were typed in.
        let side = if wrap || lines { side } else { TextAlign::Left };
        let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, width: f32| {
            let width = if wrap { width } else { f32::INFINITY };
            let job = crate::memofont::aligned_job(text.as_str(), f.clone(), width, side, true);
            ui.fonts_mut(|fonts| fonts.layout_job(job))
        };
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(cell));
        child.set_clip_rect(cell.intersect(at.clip).intersect(at.hit));
        child.visuals_mut().text_cursor.stroke.color = ink;
        // As in a memo (`compose_on_side`).
        child.visuals_mut().ime_composition.legacy_visuals |= !side.is_left();
        let resp = {
            // Typed in a copy, put back when it changed: lent to the box itself, the table
            // was another one every frame and all that is worked out from it made anew.
            let Some(was) = self.notes[at.idx]
                .table
                .as_ref()
                .and_then(|t| t.rows.get(r)?.get(c))
            else {
                return;
            };
            let mut text = was.clone();
            // One line scrolls sideways to keep the cursor in sight; several lines (or
            // words wrapped in the cell) are a box of lines. Same id: the cursor carries
            // over when a line break turns one into the other.
            let edit = if wrap || text.contains('\n') {
                egui::TextEdit::multiline(&mut text)
                    .return_key(None)
                    .desired_rows(1)
            } else {
                egui::TextEdit::singleline(&mut text)
            };
            let resp = edit
                .id(cell_id)
                .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(
                    words.inset.round().clamp(0.0, 40.0) as i8,
                    0,
                )))
                .font(words.font.clone())
                .text_color(ink)
                .layouter(&mut layouter)
                // Tab and the up and down arrows move between cells; Esc stops typing.
                .event_filter(egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: false,
                })
                .align(align)
                .desired_width(cell.width())
                .min_size(cell.size())
                .show(&mut child)
                .response;
            if text != *was
                && let Some(t) = self.notes[at.idx].table.as_mut()
            {
                t.rows[r][c] = text;
            }
            resp
        };
        ui.painter().with_clip_rect(at.clip).rect_stroke(
            cell,
            0.0,
            egui::Stroke::new(2.0_f32, BLUE),
            egui::StrokeKind::Inside,
        );
        if resp.secondary_clicked() {
            let key = Id::unique(("note-table-box-menu", at.id));
            ui.ctx().data_mut(|d| d.insert_temp(key, [r, c]));
            ui.ctx().request_repaint();
        }
        // A drag from the words on to another cell picks the cells, as in a spreadsheet.
        let button = [egui::PointerButton::Primary, egui::PointerButton::Secondary]
            .into_iter()
            .find(|b| resp.dragged_by(*b));
        if let Some(button) = button
            && let Some(to) = resp.interact_pointer_pos().and_then(|p| g.cell_near(p))
            && to != [r, c]
        {
            let by_right = button == egui::PointerButton::Secondary;
            ui.ctx()
                .data_mut(|d| d.insert_temp(pick_drag_id(at.id), by_right));
            self.table_sel = Some(TableSel {
                id: at.id,
                a: [r, c],
                b: to,
            });
            self.note_cell = None;
            ui.ctx().memory_mut(|m| m.surrender_focus(cell_id));
            return;
        }
        let asked = std::mem::take(&mut self.note_cell_focus);
        if asked {
            resp.request_focus();
        }
        // A press on the bar or for the header's menu takes the keyboard for something about
        // this cell: it stays the one worked in until a press elsewhere, Esc, or the bar goes.
        let waited = self.note_cell_waits && !resp.has_focus();
        if resp.gained_focus()
            || self.note_bar != Some(at.id)
            || ui.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.note_cell_waits = false;
        } else if ui.input(|i| i.pointer.any_pressed()) {
            self.note_cell_waits = self.press_for_cell(ui.ctx(), at, g, waited);
        }
        // Asked for on the bar, the keyboard had not left yet: what is typed next is a step of
        // its own all the same.
        let mut arm = asked || resp.gained_focus();
        if arm && std::mem::take(&mut self.table_typed) {
            arm = false;
        }
        self.settle_text_undo(arm, resp.changed());
        if resp.changed() {
            self.dirty = true;
            // A cell of several lines, or words wrapped, may need its row higher.
            if wrap || lines {
                self.table_fit_row.push((at.id, r));
            }
        }
        // Not from `focused`: as a click elsewhere ends, the cell still had the keyboard at
        // the frame's start, and the bar the press had put away came back.
        if resp.has_focus() {
            self.note_bar = Some(at.id);
            let memo = crate::memofont::MemoTarget::Note(at.id);
            crate::memofont::keep_selection(ui, memo, &resp);
        }
        if let Some(text) = k.paste.take() {
            self.table_cell_paste(ui.ctx(), at, [r, c], cell_id, &text);
        }
        if k.grow {
            self.table_op(at.id, [r, c], crate::state::TableOp::RowBelow);
            let now = self.notes[at.idx]
                .table
                .as_ref()
                .map_or(0, |t| t.rows.len());
            k.go = (now > g.rows).then_some([g.rows, 0]);
        }
        if let Some(to) = k.go.or(picked) {
            self.pick_cell(ui.ctx(), at.id, to);
            if k.go.is_some() {
                self.follow_cell(at.id, to);
            }
        } else if k.finish {
            // The cell stays the one worked in, as after Esc: with none, what the bar did next
            // was done to the whole table.
            self.note_cell = None;
            self.table_sel = Some(TableSel {
                id: at.id,
                a: [r, c],
                b: [r, c],
            });
            ui.ctx().memory_mut(|m| m.surrender_focus(cell_id));
        } else if (resp.lost_focus() || waited) && !self.note_cell_waits && !k.grow {
            self.note_cell = None;
            // Esc leaves the cell picked: Delete then empties it, Ctrl+C copies it.
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.table_sel = Some(TableSel {
                    id: at.id,
                    a: [r, c],
                    b: [r, c],
                });
            }
        }
    }

    /// Whether this frame's press leaves the cell typed in the one worked in, though its box
    /// loses the keyboard: on the note's bar, or by the right button on its header, it is for
    /// what is done to the cell next. `waited`: an earlier one did, and a list or a menu that
    /// is open may have this one.
    fn press_for_cell(&self, ctx: &egui::Context, at: Place, g: &Grid<'_>, waited: bool) -> bool {
        let (press, right) = ctx.input(|i| {
            let p = &i.pointer;
            let right = p.button_pressed(egui::PointerButton::Secondary);
            (p.press_origin().or(p.interact_pos()), right)
        });
        let Some(press) = press else {
            return false;
        };
        let (_, note) = self.note_on_screen(&self.notes[at.idx]);
        let on_header = note.contains(press) && press.y < g.body.min.y;
        self.on_note_bar(ctx, at.id, press)
            || right && on_header
            || waited && egui::Popup::is_any_open(ctx)
    }

    /// Alt+Enter: a line break in the cell, where the cursor is.
    fn table_cell_break(
        &mut self,
        ctx: &egui::Context,
        at: Place,
        [r, c]: [usize; 2],
        cell_id: Id,
    ) {
        let mut state = egui::text_edit::TextEditState::load(ctx, cell_id).unwrap_or_default();
        if let Some(text) = self.notes[at.idx]
            .table
            .as_mut()
            .and_then(|t| t.rows.get_mut(r))
            .and_then(|row| row.get_mut(c))
        {
            let len = text.chars().count();
            let range = state
                .cursor
                .char_range()
                .unwrap_or(egui::text::CCursorRange::one(egui::text::CCursor::new(len)));
            let (a, b) = (
                range.primary.index.0.min(range.secondary.index.0).min(len),
                range.primary.index.0.max(range.secondary.index.0).min(len),
            );
            let mut chars: Vec<char> = text.chars().collect();
            chars.splice(a..b, ['\n']);
            *text = chars.into_iter().collect();
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(a + 1),
                )));
            state.store(ctx, cell_id);
            self.settle_text_undo(false, true);
            self.dirty = true;
            self.table_fit_row.push((at.id, r));
        }
    }

    /// A range copied from a spreadsheet, into the cells from this one on.
    fn table_cell_paste(
        &mut self,
        ctx: &egui::Context,
        at: Place,
        [r, c]: [usize; 2],
        cell_id: Id,
        text: &str,
    ) {
        self.paste_into_table(at.id, r, c, text);
        // The cursor goes after the words pasted in this cell, as after any paste.
        let len = self.notes[at.idx]
            .table
            .as_ref()
            .and_then(|t| t.rows.get(r)?.get(c))
            .map_or(0, |s| s.chars().count());
        let mut state = egui::text_edit::TextEditState::load(ctx, cell_id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(len),
            )));
        state.store(ctx, cell_id);
        // Words typed next are a step of their own, not part of the paste.
        self.settle_text_undo(true, false);
    }

    /// Types in table cell `at` of note `id` from the next frame on.
    pub(crate) fn pick_cell(&mut self, ctx: &egui::Context, id: usize, at: [usize; 2]) {
        self.note_cell = Some((id, at[0], at[1]));
        self.note_cell_focus = true;
        // Rows and columns move under the ids: a cell's text history is not its own.
        ctx.data_mut(|d| {
            d.remove::<egui::text_edit::TextEditState>(Id::unique(("note-cell", id, at[0], at[1])))
        });
    }

    /// The title of the one card selected, if one is.
    pub(crate) fn one_selected_title(&self) -> Option<String> {
        if self.selected.len() != 1 {
            return None;
        }
        let id = *self.selected.iter().next()?;
        self.nodes
            .iter()
            .find(|n| n.id == id)
            .map(|n| n.title.clone())
    }

    /// Does what a table menu picked, on the cell it was opened on (from the header: the cells
    /// picked or the one typed in, else the last cell), or on the cells picked when it was
    /// opened on them.
    pub(crate) fn apply_table_pick(
        &mut self,
        ctx: &egui::Context,
        id: usize,
        pick: TablePick,
        cell: Option<[usize; 2]>,
    ) {
        use crate::state::TableOp as O;
        let lang = self.config.lang;
        let Some(table) = self.table_of(id) else {
            return;
        };
        let (rows, cols) = (table.rows.len().max(1), table.cols().max(1));
        // The last row in sight, not one a filter hides.
        let last = table.shown_rows().last().copied().unwrap_or(rows - 1);
        let at = cell
            .or_else(|| self.table_worked_in(id).map(|(_, first)| first))
            .unwrap_or([last, cols - 1]);
        let at = table.anchor(at[0].min(rows - 1), at[1].min(cols - 1));
        let picked = self
            .table_sel
            .filter(|s| s.id == id)
            .map(|s| table.span(s.a, s.b))
            .filter(|p| at[0] >= p[0] && at[0] <= p[2] && at[1] >= p[1] && at[1] <= p[3]);
        let range = picked.unwrap_or_else(|| table.span(at, at));
        let (n_rows, n_cols) = picked.map_or((1, 1), |p| {
            (table.shown_in(p).len().max(1), p[3] - p[1] + 1)
        });
        // The first of them in sight: on a table with no header the filter hides the first row
        // picked, and "delete rows" after picking everything took nothing out (12-24, u4).
        let first = table.shown_in(range).first().copied().unwrap_or(range[0]);
        match pick {
            TablePick::Op(op) => {
                let (from, n) = match op {
                    O::RowAbove => ([range[0], at[1]], n_rows),
                    O::DelRow => ([first, at[1]], n_rows),
                    O::RowBelow => ([range[2], at[1]], n_rows),
                    O::ColLeft | O::DelCol => ([at[0], range[1]], n_cols),
                    O::ColRight => ([at[0], range[3]], n_cols),
                };
                self.table_op_n(id, from, op, n);
            }
            TablePick::MoveRow(down) => self.table_move(id, at, true, down),
            TablePick::MoveCol(right) => self.table_move(id, at, false, right),
            TablePick::Merge => self.table_merge(id, range),
            TablePick::MergeRows => {
                let several = range[2] > range[0] || range[3] > range[1];
                let whole = [at[0], 0, at[0], cols - 1];
                let range = if picked.is_some() && several {
                    range
                } else {
                    whole
                };
                self.table_merge_rows(id, range);
            }
            TablePick::Unmerge => self.table_unmerge(id, range),
            TablePick::PickRow => self.pick_range(id, [range[0], 0, range[2], cols - 1]),
            TablePick::PickCol => self.pick_range(id, [0, range[1], rows - 1, range[3]]),
            TablePick::PickAll => self.pick_range(id, [0, 0, rows - 1, cols - 1]),
            TablePick::Side(a) => self.table_side(id, range, a),
            TablePick::Clear => self.table_clear(id, range),
            TablePick::Align(a) => self.table_align(id, [range[1], range[3]], a),
            TablePick::Fill(rgb) => self.table_fill(id, range, rgb),
            TablePick::Sort(desc) => self.table_sort(id, at[1], desc),
            TablePick::Filter => {
                let value = table.rows[at[0]][at[1]].clone();
                self.table_filter(id, at[1], value);
            }
            TablePick::FilterValue(value) => self.table_filter_tick(id, at[1], &value),
            TablePick::FilterAll(on) => self.table_filter_all(id, at[1], on),
            TablePick::Unfilter => self.table_unfilter(id),
            TablePick::Header => self.table_header(id),
            TablePick::Wrap => self.table_wrap(id),
            TablePick::Total(total) => self.table_total(id, total),
            TablePick::EqualWidths => self.table_equal_widths(id),
            TablePick::FitWidths => self.fit_table_cols(ctx, id, None, true),
            TablePick::CopyTsv => {
                ctx.copy_text(table.with_total(lang).to_tsv());
                self.status =
                    t(lang, "표를 복사했습니다. 엑셀에 붙여 넣을 수 있습니다.").to_string();
            }
            TablePick::CopyMarkdown => {
                ctx.copy_text(table.with_total(lang).to_markdown());
                self.status = t(lang, "표를 Markdown으로 복사했습니다.").to_string();
            }
            TablePick::SaveCsv | TablePick::SaveXlsx => {
                let (kind, ext) = if pick == TablePick::SaveCsv {
                    (crate::tables::TableFile::Csv, "csv")
                } else {
                    (crate::tables::TableFile::Xlsx, "xlsx")
                };
                let stem = table
                    .rows
                    .first()
                    .filter(|_| table.header)
                    .and_then(|r| r.iter().find(|c| !c.trim().is_empty()))
                    .map(|c| file_stem(c))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "symphony-table".to_string());
                self.file_dialogs
                    .ask(FileFor::SaveTable(id, kind, format!("{stem}.{ext}")), lang);
            }
            TablePick::ToNode => self.table_to_node(id),
            TablePick::IntoPrompt => {
                if self.selected.len() == 1
                    && let Some(card) = self.selected.iter().next().copied()
                {
                    self.table_into_prompt(id, card);
                }
            }
            TablePick::Format | TablePick::Duplicate | TablePick::Delete => {}
        }
        // The header's menu had the keyboard of the cell typed in: that goes on.
        if cell.is_none() && self.note_cell.is_some_and(|c| c.0 == id) {
            self.note_cell_focus = true;
        }
    }

    /// Makes column `col` (or every column) as wide as its widest words, within bounds. The
    /// table widens or narrows by the difference: the other columns keep their size.
    pub(crate) fn fit_table_cols(
        &mut self,
        ctx: &egui::Context,
        id: usize,
        col: Option<usize>,
        undo: bool,
    ) {
        use crate::node::{TABLE_CELL_INSET, TABLE_COL_FIT_MAX, TABLE_COL_MIN, TABLE_PAD};
        let Some(n) = self.notes.iter().find(|n| n.id == id && n.is_table()) else {
            return;
        };
        let Some(table) = n.table.clone() else {
            return;
        };
        let style = n.style.clone();
        let inner = crate::tables::inner_w(n.size[0]);
        let font = self
            .memo_fonts
            .font_id(ctx, &style, crate::node::NOTE_TEXT_SIZE, 1.0);
        let mut widths: Vec<f32> = table.shares().iter().map(|s| s * inner).collect();
        let sums =
            known_sums(id, &table).unwrap_or_else(|| Rc::new(table.totals().unwrap_or_default()));
        let cols: Vec<usize> = match col {
            Some(c) if c < table.cols() => vec![c],
            Some(_) => return,
            None => (0..table.cols()).collect(),
        };
        let joined = table.merge_map();
        // Past the widest a column gets, how much longer a line is does not matter.
        let enough = (TABLE_COL_FIT_MAX / font.size.max(1.0) * 150.0) as u32;
        for c in cols {
            // Words of cells joined across columns are not this column's alone.
            let alone = (0..table.rows.len())
                .filter(|&r| joined.at(r, c).is_none_or(|m| m.cols < 2))
                .map(|r| table.rows[r][c].as_str());
            let sum = sums.get(c).and_then(|s| s.as_deref());
            let mut lines: Vec<&str> = alone.chain(sum).flat_map(|t| t.split('\n')).collect();
            // Of many lines, only those that look the longest are laid out: each of 100,000
            // rows was, for seconds.
            if lines.len() > FIT_MEASURED {
                let mut by_look: Vec<(u32, &str)> = lines
                    .iter()
                    .map(|line| (about_wide(line, enough), *line))
                    .collect();
                by_look
                    .select_nth_unstable_by_key(FIT_MEASURED, |(wide, _)| std::cmp::Reverse(*wide));
                lines = by_look[..FIT_MEASURED].iter().map(|(_, l)| *l).collect();
            }
            let most = lines.into_iter().fold(0.0_f32, |most, line| {
                let (line, _) = within(line, TABLE_COL_FIT_MAX, font.size);
                let line = line.to_string();
                let laid = ctx.fonts_mut(|f| f.layout_no_wrap(line, font.clone(), Color32::BLACK));
                most.max(laid.size().x)
            });
            // Room for the bold header and the cell's margins.
            widths[c] =
                (most + 2.0 * TABLE_CELL_INSET + 3.0).clamp(TABLE_COL_MIN, TABLE_COL_FIT_MAX);
        }
        let total: f32 = widths.iter().sum();
        if (total - inner).abs() < 0.5
            && widths
                .iter()
                .zip(table.shares())
                .all(|(w, s)| (w / total - s).abs() < 1e-4)
        {
            return;
        }
        if undo {
            self.push_undo();
        }
        if let Some(n) = self.notes.iter_mut().find(|n| n.id == id)
            && let Some(t) = n.table.as_mut()
        {
            t.widths = widths;
            n.size[0] = total + 2.0 * TABLE_PAD;
        }
        self.mark_dirty();
    }

    /// Makes row `row` (or every row) high enough for its words: its lines, or with
    /// wrapping the lines its words take in the cell's width; never lower than one line.
    /// `exact` sets the height to that (a row edge double-clicked); otherwise rows only
    /// grow. The table grows by the difference: the other rows keep their size.
    pub(crate) fn fit_table_rows(
        &mut self,
        ctx: &egui::Context,
        id: usize,
        row: Option<usize>,
        exact: bool,
        undo: bool,
    ) {
        use crate::node::{TABLE_CELL_INSET, TABLE_CELL_PAD};
        let Some(n) = self.notes.iter().find(|n| n.id == id && n.is_table()) else {
            return;
        };
        let Some(table) = n.table.clone() else {
            return;
        };
        let style = n.style.clone();
        let px = crate::tables::text_px(n);
        let inner = crate::tables::inner_w(n.size[0]);
        let data = crate::tables::data_h(n);
        let font = self
            .memo_fonts
            .font_id(ctx, &style, crate::node::NOTE_TEXT_SIZE, 1.0);
        let line_h = ctx
            .fonts_mut(|f| f.row_height(&font))
            .max(crate::node::table_line_h(px));
        let shares = table.shares();
        let mut hs: Vec<f32> = table.row_shares().iter().map(|s| s * data).collect();
        let which: Vec<usize> = match row {
            Some(r) if r < table.rows.len() => vec![r],
            Some(_) => return,
            None => (0..table.rows.len()).collect(),
        };
        let mut changed = false;
        let joined = table.merge_map();
        for r in which {
            let mut lines = 1_usize;
            for c in 0..table.cols() {
                let text = &table.rows[r][c];
                if text.is_empty() || joined.covered(r, c) {
                    continue;
                }
                let span = joined.at(r, c);
                // Words in cells joined over several rows have those rows' room.
                if span.is_some_and(|m| m.rows > 1) {
                    continue;
                }
                let width: f32 = span.map_or(shares[c], |m| shares[m.c..m.c + m.cols].iter().sum())
                    * inner
                    - 2.0 * TABLE_CELL_INSET;
                // Words far shorter than the cell are one line without being laid out.
                let one_line = |t: &str| {
                    let about = about_wide(t, 100_000) as f32 / 100.0 * px;
                    t.len() < 400 && !t.contains('\n') && about * 2.0 < width
                };
                let count = if table.wrap && !one_line(text) {
                    let job = crate::memofont::memo_job(
                        text,
                        egui::TextFormat::simple(font.clone(), Color32::BLACK),
                        width.max(1.0),
                    );
                    ctx.fonts_mut(|f| f.layout_job(job)).rows.len()
                } else {
                    text.split('\n').count()
                };
                lines = lines.max(count);
            }
            let need =
                (lines as f32 * line_h + 2.0 * TABLE_CELL_PAD).max(crate::node::table_row_min(px));
            if exact && (hs[r] - need).abs() > 0.5 || !exact && hs[r] < need - 0.5 {
                hs[r] = need;
                changed = true;
            }
        }
        if !changed {
            return;
        }
        if undo {
            self.push_undo();
        }
        let sum = hs.iter().map(|h| f64::from(*h)).sum::<f64>() as f32;
        if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
            if let Some(t) = n.table.as_mut() {
                t.heights = hs;
            }
            crate::tables::set_data_h(n, sum);
        }
        self.mark_dirty();
    }
}
