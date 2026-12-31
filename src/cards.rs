//! Canvas, node card, port, and minimap rendering.

use std::collections::HashMap;
use std::time::Duration;

use eframe::egui::{self, Color32, Id, Sense};

use crate::filedialog::FileFor;
use crate::i18n::{Lang, t};
use crate::node::{
    NodeMode, PORT_HIT, UNLINK_HIT, blocked_cycle, clamp_board_step, clamp_panel_x_step,
    combined_results, declump, in_port, is_error_output, is_mutual_only, magnetic_snap, out_port,
    rects_overlap,
};
use crate::nodeimage::NodeImage;
use crate::run::JobError;
use crate::schedule::{SchedRepeat, WEEKDAY_LABELS};
use crate::state::{App, LinkMenuAction, LinkMenuRow};
use crate::store::GridStyle;
use crate::tableview::{TableMenuInfo, TablePick, table_menu};
use crate::theme::*;
use crate::zoom::{
    anchored_canvas, band_rect, clamp_zoom, point_in_rect, point_in_zones, select_in_rect,
    wheel_should_zoom, zoom_factor_for_wheel,
};

/// Drags with the left button: the middle one moves the view, the right one opens menus.
/// egui's own `dragged` is of any button, so a card moved along with both.
pub(crate) trait LeftDrag {
    fn left_dragged(&self) -> bool;
    fn left_drag_started(&self) -> bool;
    fn left_drag_stopped(&self) -> bool;
}

impl LeftDrag for egui::Response {
    fn left_dragged(&self) -> bool {
        self.dragged_by(egui::PointerButton::Primary)
    }
    fn left_drag_started(&self) -> bool {
        self.drag_started_by(egui::PointerButton::Primary)
    }
    /// Also when the drag ended without a release (the window lost the pointer).
    fn left_drag_stopped(&self) -> bool {
        self.drag_stopped()
            && !self.ctx.input(|i| {
                i.pointer.button_released(egui::PointerButton::Middle)
                    || i.pointer.button_released(egui::PointerButton::Secondary)
            })
    }
}

/// A card title in a results row, cut to fit: `reserve` px stay free for what follows it.
/// At full length a long title widened the whole scroll area, and with it the panel.
pub(crate) fn result_title(ui: &mut egui::Ui, title: &str, reserve: f32) {
    let width = (ui.available_width() - reserve).max(48.0);
    ui.scope(|ui| {
        ui.set_max_width(width);
        ui.add(egui::Label::new(egui::RichText::new(title).strong()).truncate());
    });
}

/// Text and fills for a card whose own color needs other text than the theme's: section
/// headers and checkboxes read these, and buttons and inputs must stay legible with them.
pub(crate) fn tint_widgets_for_card(v: &mut egui::Visuals, bg: Color32, ink: Color32) {
    if v.widgets.inactive.fg_stroke.color == ink
        || contrast(v.widgets.inactive.fg_stroke.color, bg) >= 4.5
    {
        return;
    }
    let shade = |amount: f32| mix(bg, ink, amount);
    v.extreme_bg_color = shade(0.08);
    for (w, amount) in [
        (&mut v.widgets.inactive, 0.14),
        (&mut v.widgets.hovered, 0.22),
        (&mut v.widgets.active, 0.30),
        (&mut v.widgets.open, 0.22),
    ] {
        w.fg_stroke.color = ink;
        w.bg_fill = shade(amount);
        w.weak_bg_fill = shade(amount);
    }
}

/// A multiline box capped at `max_rows`, scrolling inside instead of growing the card past
/// the screen. An overflowing box registers its wheel zone so the wheel scrolls it.
fn capped_text_box(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    max_rows: usize,
    node_id: usize,
    zones: &mut Vec<(usize, [f32; 4])>,
    add: impl FnOnce(&mut egui::Ui) -> egui::Response,
) -> egui::Response {
    let row = ui.text_style_height(&egui::TextStyle::Body);
    let scroll = egui::ScrollArea::vertical()
        .id_salt(salt)
        .max_height(max_rows as f32 * row + 8.0)
        .show(ui, add);
    if scroll.content_size.y > scroll.inner_rect.height() + 0.5 {
        let r = scroll.inner_rect;
        zones.push((node_id, [r.min.x, r.min.y, r.max.x, r.max.y]));
    }
    scroll.inner
}

/// The text a node waiting for a person passes on, in a box of its own where it is edited
/// before it is approved. A held node shows what it would run, not to be edited.
fn approval_draft(
    ui: &mut egui::Ui,
    node_id: usize,
    draft: &mut String,
    held: bool,
    width: f32,
    zones: &mut Vec<(usize, [f32; 4])>,
    lang: Lang,
) -> egui::Response {
    let shown = capped_text_box(
        ui,
        ("approval-draft-scroll", node_id),
        8,
        node_id,
        zones,
        |ui| {
            let text: &mut dyn egui::TextBuffer = if held { &mut draft.as_str() } else { draft };
            ui.add(
                egui::TextEdit::multiline(text)
                    .id(Id::unique(("approval-draft", node_id)))
                    .desired_rows(4)
                    .desired_width(width.max(1.0)),
            )
        },
    );
    shown.on_hover_text(t(
        lang,
        if held {
            "승인하면 이 노드가 실행되고, 거절하면 뒤 노드는 실행되지 않습니다"
        } else {
            "고친 글이 다음 노드로 갑니다"
        },
    ))
}

pub(crate) enum NodeAction {
    /// Asks for files to attach.
    PickFiles,
    /// Overview tile double-click: zoom back to 100% on this card.
    ZoomTo,
    /// Opens the assistant with this node as what is meant.
    AskAi,
    Run,
    Cancel,
    Clone,
    /// Runs the node on every provider with a key, plus a judge.
    Compare,
    /// Runs the node with and without its skills, plus a judge.
    CompareSkill,
    /// Drafts a skill from a judge's result.
    DraftSkill,
    /// Answers a waiting approval node (true = approve).
    Decide(bool),
    /// Stops a waiting approval from approving itself: it waits for the person.
    PauseAuto,
    Delete,
    OpenTools,
    Front,
    LinkFrom(usize),
    SetInputs(Vec<usize>),
    ArmLink,
    DisarmLink,
    Unlink(usize),
    UnlinkAll,
    OutputWindow,
    /// Opens the editor on its output.
    EditOutput,
    /// Opens the editor on the draft it waits with.
    EditDraft,
    /// Runs the nodes after it, not it.
    RunAfter,
    /// Reads back the file it saved.
    ReadBack,
    /// The hand-corrected output a run replaced goes back in.
    PutBackEdit,
    /// All the AI wrote goes back in, where only a number or JSON of it was kept.
    PutBackWhole,
    /// The rest of a cut answer: asked for, or no longer.
    WriteOn(bool),
    Video(crate::webvideo_ui::Act),
}

/// Per-item commit actions that must not run before the undo snapshot.
/// Cannot call `&mut self` methods inside the card render closure, so
/// they are deferred past the loop and applied after the snapshot.
pub(crate) enum LateBit {
    /// A change of the card's options, the same as in the editor.
    Edit(usize, crate::nodeopts::Edit),
    /// Saves the node's role instruction as a preset named after the node.
    SavePreset(usize),
    /// Saves its prompt as one.
    KeepPrompt(usize),
    ClearImage(usize),
    RemoveCtx(usize, usize),
}

/// The countdown of an approval that answers itself, with the button that stops it. True:
/// the person pressed it.
fn auto_approve_line(ui: &mut egui::Ui, lang: Lang, left: Option<Duration>) -> bool {
    let Some(left) = left else {
        return false;
    };
    let mut pressed = false;
    ui.horizontal_wrapped(|ui| {
        let secs = left.as_secs_f32().ceil() as u64;
        ui.label(subtle(
            t(lang, "{n}초 뒤 자동 승인").replace("{n}", &secs.to_string()),
        ))
        .on_hover_text(t(
            lang,
            "설정 → 사용자 승인에서 정한 대로, 그때까지 아무도 답하지 않으면 승인합니다",
        ));
        pressed = ui
            .small_button(t(lang, "자동 승인 멈춤"))
            .on_hover_text(t(lang, "이번 승인은 사람이 답할 때까지 기다립니다"))
            .clicked();
    });
    pressed
}

/// A recording length as "m:ss" or "h:mm:ss", the same in either language.
pub(crate) fn clock_text(ms: u64) -> String {
    let s = (ms + 500) / 1000;
    match (s / 3600, (s % 3600) / 60, s % 60) {
        (0, m, sec) => format!("{m}:{sec:02}"),
        (h, m, sec) => format!("{h}:{m:02}:{sec:02}"),
    }
}

/// Hover text for a card's usage: the token split and how the cost was estimated.
pub(crate) fn usage_detail(lang: crate::i18n::Lang, u: &crate::llm::Usage) -> String {
    t(
        lang,
        "입력 {input} (캐시 읽기 {read} · 캐시 쓰기 {write}) · 출력 {output} (추론 {reasoning})
비용은 {date} 기준 공개 단가로 낸 추정치입니다. 가격을 모르는 모델은 —로 표시합니다.",
    )
    .replace("{input}", &u.prompt().to_string())
    .replace("{read}", &u.cache_read.to_string())
    .replace("{write}", &u.cache_write.to_string())
    .replace("{output}", &u.output.to_string())
    .replace("{reasoning}", &u.reasoning.to_string())
    .replace("{date}", crate::pricing::CHECKED)
}

/// Badge color of a provider (fixed hues, readable on light and dark cards).
pub(crate) fn provider_color(p: crate::store::Provider) -> Color32 {
    use crate::store::Provider;
    match p {
        Provider::Mock => Color32::from_rgb(120, 120, 130),
        Provider::Meta => Color32::from_rgb(37, 99, 235),
        Provider::Claude => Color32::from_rgb(194, 101, 52),
        Provider::Gemini => Color32::from_rgb(124, 58, 237),
        Provider::DeepSeek => Color32::from_rgb(13, 148, 136),
        Provider::Local => Color32::from_rgb(101, 120, 50),
        Provider::OpenAi => Color32::from_rgb(64, 64, 64),
        Provider::Gnani => Color32::from_rgb(190, 24, 93),
    }
}

/// Per-node provider picker: "follow settings" plus every provider. Returns true on change.
pub(crate) fn provider_combo(
    ui: &mut egui::Ui,
    lang: crate::i18n::Lang,
    salt: (&str, usize),
    current: &mut Option<crate::store::Provider>,
    global: crate::store::Provider,
) -> bool {
    let follow = t(lang, "설정 따름 ({})").replace("{}", global.short());
    let shown = current.map_or(follow.clone(), |p| p.short().to_string());
    let mut changed = false;
    egui::ComboBox::from_id_salt(salt)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            changed |= ui.selectable_value(current, None, follow).changed();
            for p in crate::store::Provider::ALL {
                changed |= ui
                    .selectable_value(current, Some(p), p.label(lang))
                    .changed();
            }
        })
        .response
        .on_hover_text(t(
            lang,
            "이 노드만 다른 AI로 실행합니다. 키·주소는 설정에서 그 공급자에 넣은 값을 씁니다",
        ));
    changed
}

/// One-shot at `at` (rounded up to the next whole minute, the schedule's resolution).
fn set_once_at(sched: &mut crate::schedule::Schedule, at: chrono::DateTime<chrono::Local>) {
    use chrono::Timelike;
    let at = if at.second() > 0 || at.nanosecond() > 0 {
        at + chrono::TimeDelta::seconds(60 - at.second() as i64)
    } else {
        at
    };
    sched.enabled = true;
    sched.repeat = SchedRepeat::Once;
    sched.date = at.format("%Y-%m-%d").to_string();
    sched.time = at.format("%H:%M").to_string();
}

/// "11-03 (월) 14:30".
fn short_when(at: chrono::DateTime<chrono::Local>, lang: crate::i18n::Lang) -> String {
    use chrono::Datelike;
    let day = WEEKDAY_LABELS[at.weekday().num_days_from_monday() as usize];
    format!(
        "{} ({}) {}",
        at.format("%m-%d"),
        t(lang, day),
        at.format("%H:%M")
    )
}

/// "12분 후", "3시간 5분 후", "2일 4시간 후"; "곧" under a minute.
fn until_text(
    at: chrono::DateTime<chrono::Local>,
    now: chrono::DateTime<chrono::Local>,
    lang: crate::i18n::Lang,
) -> String {
    let mins = (at - now).num_seconds().max(0) / 60;
    if mins < 1 {
        return t(lang, "곧").to_string();
    }
    let (d, h, m) = (mins / 1440, (mins % 1440) / 60, mins % 60);
    if d > 0 {
        t(lang, "{d}일 {h}시간 후")
            .replace("{d}", &d.to_string())
            .replace("{h}", &h.to_string())
    } else if h > 0 {
        t(lang, "{h}시간 {m}분 후")
            .replace("{h}", &h.to_string())
            .replace("{m}", &m.to_string())
    } else {
        t(lang, "{m}분 후").replace("{m}", &m.to_string())
    }
}

fn idle_text(reason: Option<crate::schedule::SchedIdle>, lang: crate::i18n::Lang) -> &'static str {
    use crate::schedule::SchedIdle;
    match reason {
        Some(SchedIdle::BadTime) | None => t(lang, "날짜·시간 형식이 틀렸습니다."),
        Some(SchedIdle::NoDays) => t(lang, "켜진 요일이 없습니다."),
        Some(SchedIdle::LimitReached) => t(lang, "정한 횟수를 모두 실행했습니다."),
        Some(SchedIdle::Ended) => t(lang, "종료 날짜가 지났습니다."),
        Some(SchedIdle::Missed) => t(lang, "이미 지난 시각입니다. 시간을 다시 정하세요."),
    }
}

/// A choice made on a group frame's title bar.
#[derive(Clone, Copy)]
enum GroupAction {
    Rename,
    Color([u8; 3]),
    Select,
    Run,
    Remove,
}

/// What happened to an overview tile this frame.
pub(crate) enum TileInput {
    /// Clicked (with Shift: add to the selection).
    Select(bool),
    /// Double-clicked: zoom in on it.
    Open,
    /// A drag started on it (with Shift: keep the selection).
    DragStart(bool),
    /// Dragged by this screen delta.
    Drag(egui::Vec2),
}

/// A card's scales in words, the folded card's height when it is folded.
fn size_label(lang: Lang, node: &crate::node::PromptNode) -> String {
    let high = if node.title_only {
        node.fold_scale
    } else {
        node.height_scale
    };
    // A card shrunk past its boxes is not "0%" high.
    let percent = |scale: f32| format!("{:.0}", (scale * 100.0).max(1.0));
    t(lang, "너비 {w}% · 높이 {h}%")
        .replace("{w}", &percent(node.width_scale))
        .replace("{h}", &percent(high))
}

/// One step of a card's lower edge towards the pointer.
#[derive(Clone, Copy)]
struct HeightStep {
    /// The pointer's height on the screen.
    at: f32,
    /// How far the edge still was from it.
    off: f32,
    /// The least that was while the pointer stayed there, and the scales it was with.
    nearest: (f32, (f32, f32)),
    /// How often the edge went past the pointer.
    crossed: u8,
}

impl HeightStep {
    /// The edge going past the pointer this often is as near as it gets.
    const MOST: u8 = 4;
}

/// What a tile's resize edges did this frame.
#[derive(Default)]
struct TileResize {
    started: bool,
    changed: bool,
    stopped: bool,
}

/// A tile narrower (or shorter) than this has no resize edge that way: its thinnest edge
/// (3 px) and corner (6 px) would leave it next to no middle. It has a knob then, once it
/// is the one card selected (`tile_knob`).
const TILE_EDGES_FROM: f32 = 12.0;
/// The side of that knob, and how much of it lies over the tile's corner.
const TILE_KNOB: f32 = 12.0;
const TILE_KNOB_IN: f32 = 2.0;

/// Where a tile too small for edges is resized from: a knob outside its lower right corner.
/// At 3% zoom a card just added could not be resized at all, only moved (12-25).
pub(crate) fn tile_knob(r: [f32; 4]) -> Option<egui::Rect> {
    let small = r[2] - r[0] < TILE_EDGES_FROM || r[3] - r[1] < TILE_EDGES_FROM;
    small.then(|| {
        egui::Rect::from_min_size(
            egui::pos2(r[2] - TILE_KNOB_IN, r[3] - TILE_KNOB_IN),
            egui::Vec2::splat(TILE_KNOB),
        )
    })
}

/// A tile's right edge, bottom edge and corner resize its card, as on a full card. Inside
/// the tile: outside it the output port is grabbed. `picked`: the one card selected, which
/// has a knob outside it when it is too small for them.
fn tile_resize(
    ui: &mut egui::Ui,
    node: &mut crate::node::PromptNode,
    r: egui::Rect,
    zoom: f32,
    view: Option<[f32; 4]>,
    picked: bool,
    lang: Lang,
) -> TileResize {
    let mut out = TileResize::default();
    // Thinner on a small tile, so most of it still moves the card.
    let band = (r.width().min(r.height()) * 0.18).clamp(3.0, 8.0);
    let corner = (band * 2.0).min(14.0);
    let (x, y) = (r.right(), r.bottom());
    let area = |x0, y0, x1, y1| egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1));
    // A speck of a tile keeps its middle: with its edges over all of it, it could not be
    // moved, picked or opened, and a double click reset its size instead of opening it.
    let wide = r.width() >= TILE_EDGES_FROM;
    let tall = r.height() >= TILE_EDGES_FROM;
    // An edge with no corner beside it goes all the way.
    let (right_end, bottom_end) = if wide && tall {
        (y - corner, x - corner)
    } else {
        (y, x)
    };
    let knob = tile_knob([r.left(), r.top(), x, y]).filter(|_| picked);
    let corner_at = knob.unwrap_or(area(x - corner, y - corner, x, y));
    let handles = [
        (area(x - band, r.top(), x, right_end), true, false, wide),
        (area(r.left(), y - band, bottom_end, y), false, true, tall),
        (corner_at, true, true, wide && tall || knob.is_some()),
    ];
    let hit = view.map_or(egui::Rect::EVERYTHING, |c| area(c[0], c[1], c[2], c[3]));
    if let Some(k) = knob {
        let (ar, ag, ab) = node.accent.rgb();
        let painter = ui.painter().with_clip_rect(hit.intersect(ui.clip_rect()));
        let dot = egui::Rect::from_min_max(k.min + egui::Vec2::splat(TILE_KNOB_IN + 1.0), k.max)
            .shrink(1.0);
        painter.rect_filled(dot, 2.0, Color32::from_rgb(ar, ag, ab));
        let edge = egui::Stroke::new(1.0_f32, ui.visuals().window_fill);
        painter.rect_stroke(dot, 2.0, edge, egui::StrokeKind::Outside);
    }
    let start_key = Id::unique(("tile-resize-start", node.id));
    type Start = ([f32; 4], egui::Pos2);
    for (k, (rect, grow_w, grow_h, room)) in handles.into_iter().enumerate() {
        let rect = rect.intersect(hit);
        let id = Id::unique(("tile-resize", node.id, k));
        // Pushed out of view (or shrunk to a speck) while it is being dragged, it must still
        // see the release.
        if !(room && rect.is_positive()) && ui.ctx().dragged_id() != Some(id) {
            continue;
        }
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        if resp.hovered() || resp.left_dragged() {
            ui.ctx().set_cursor_icon(match (grow_w, grow_h) {
                (true, true) => egui::CursorIcon::ResizeNwSe,
                (true, false) => egui::CursorIcon::ResizeHorizontal,
                _ => egui::CursorIcon::ResizeVertical,
            });
            // Light up the grabbed edge so it's clear what will resize.
            let (ar, ag, ab) = node.accent.rgb();
            let stroke = egui::Stroke::new(2.5_f32, Color32::from_rgb(ar, ag, ab));
            let painter = ui.painter().with_clip_rect(hit.intersect(ui.clip_rect()));
            if grow_w {
                let ends = [
                    egui::pos2(x - 1.0, rect.top()),
                    egui::pos2(x - 1.0, rect.bottom()),
                ];
                painter.line_segment(ends, stroke);
            }
            if grow_h {
                let ends = [
                    egui::pos2(rect.left(), y - 1.0),
                    egui::pos2(rect.right(), y - 1.0),
                ];
                painter.line_segment(ends, stroke);
            }
        }
        if resp.left_drag_started() {
            out.started = true;
            let o = ui
                .input(|i| i.pointer.press_origin())
                .unwrap_or(rect.center());
            let start: Start = (node.tile_start(), o);
            ui.data_mut(|d| d.insert_temp(start_key, start));
        }
        if resp.left_dragged()
            && let Some((from, o)) = ui.data(|d| d.get_temp::<Start>(start_key))
            && let Some(p) = ui.ctx().pointer_interact_pos()
        {
            let z = zoom.max(crate::zoom::MIN_ZOOM);
            let by = [
                if grow_w { (p.x - o.x) / z } else { 0.0 },
                if grow_h { (p.y - o.y) / z } else { 0.0 },
            ];
            node.resize_tile(from, by);
            out.changed = true;
        }
        if resp.left_drag_stopped() {
            out.stopped = true;
            ui.data_mut(|d| d.remove::<Start>(start_key));
        }
        if resp.double_clicked() {
            node.reset_tile(grow_w, grow_h);
            out.changed = true;
        }
        resp.on_hover_text(t(
            lang,
            match (grow_w, grow_h) {
                (true, true) => "모서리 드래그: 크기 조절 · 더블클릭: 원래대로",
                (true, false) => "가장자리 드래그: 너비 조절 · 더블클릭: 원래대로",
                _ => "가장자리 드래그: 높이 조절 · 더블클릭: 원래대로",
            },
        ));
    }
    out
}

/// The card's prompt box, `height` px tall; longer text scrolls inside it. The second value
/// is where the wheel belongs to it, when there is something to scroll.
fn prompt_editor(
    ui: &mut egui::Ui,
    node: &mut crate::node::PromptNode,
    width: f32,
    height: f32,
    lang: Lang,
) -> (egui::Response, Option<[f32; 4]>) {
    let row_h = ui.text_style_height(&egui::TextStyle::Body);
    let rows = (((height - 8.0) / row_h + 0.01) as usize).max(1);
    // A resized box takes any height, not whole rows: the card's edge stays under the pointer.
    let simple = node.prompt_only && !node.picture_only;
    let least = if simple || node.height_scale != 1.0 {
        (height - 4.0).max(0.0)
    } else {
        0.0
    };
    // A bare multiline TextEdit grows with its text, so a long prompt had nothing to scroll:
    // the wheel neither scrolled it nor zoomed (blocked by the scroll zone).
    let out = egui::ScrollArea::vertical()
        .id_salt(("card-prompt-scroll", node.id))
        .max_height(height)
        // Not held to the card's size of last frame: the box could then never grow.
        .min_scrolled_height(height)
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut node.prompt)
                    .id(Id::unique(("card-prompt", node.id)))
                    .hint_text(t(lang, node.mode.prompt_hint_key()))
                    .desired_rows(rows)
                    .min_size(egui::vec2(0.0, least))
                    .desired_width(width),
            )
        });
    // Only register a scroll zone when content overflows: wheel over short text goes to zoom.
    // (Asked of the box as drawn: laid out once more to count its lines, a long prompt cost
    // twice.)
    let r = out.inner_rect;
    let zone =
        (out.content_size.y > r.height() + 1.0).then_some([r.min.x, r.min.y, r.max.x, r.max.y]);
    (out.inner, zone)
}

/// The most a whole card's content is learned to need (canvas units): a standard card's
/// width. An answer too wide to wrap does not shrink the whole card.
const NEED_MAX: f32 = 300.0;

/// The width a whole card's content needs, learned from a layout that came out `natural`
/// wide, wider than the card: a little more than the last guess `need` at least, so a layout
/// that keeps overflowing still settles, and never past `NEED_MAX`.
fn learned_need(natural: f32, need: f32) -> f32 {
    // Not `natural.clamp(need + 1.0, NEED_MAX)`: with `need` between 299 and 300 its bounds
    // cross, and `f32::clamp` panics then (the release build aborts: the app closed).
    natural.max(need + 1.0).min(NEED_MAX)
}

/// Where the width a card's content needs is learned (see `learned_need`). Its rows change
/// with the language, the mode and the card's state (off, running, waiting, how it ended), and
/// the width they need with them: learned once for any state, a state that needed more (a
/// card switched off) kept the card's text small after it ended, for the rest of the session.
pub(crate) fn need_key(
    node: &crate::node::PromptNode,
    lang: Lang,
    running: bool,
    waiting: bool,
) -> Id {
    let ended = match outcome(lang, &node.output) {
        Outcome::None => 0_u8,
        Outcome::Done => 1,
        Outcome::Error => 2,
        Outcome::NotRun(_) => 3,
    };
    let state = (node.enabled, running, waiting, ended);
    Id::unique(("card-need", node.id, lang, node.mode.label(), state))
}

/// Outline of a running card.
/// Running: violet, so it is not the blue of the default accent, the links and the
/// selection ring (in the Light theme the two read 1.00:1 apart).
pub(crate) const RUN_BLUE: Color32 = Color32::from_rgb(124, 58, 237);

/// What a node's last output says about its last run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// No output yet.
    None,
    Done,
    Error,
    /// Not run: skipped after a failed input, rejected by a person, or cancelled.
    NotRun(&'static str),
}

pub(crate) fn outcome(lang: Lang, output: &str) -> Outcome {
    if output.trim().is_empty() {
        return Outcome::None;
    }
    if is_error_output(output) {
        return Outcome::Error;
    }
    // The mark in any language: an output keeps the language it was written in. Each word
    // a literal `t` key, so the translation check sees it (a key passed as a variable
    // escapes it); the policy "Skip" is "건너뛰기", not this state.
    match crate::node::fail_mark(output) {
        Some(crate::node::FailMark::Skipped) => Outcome::NotRun(t(lang, "건너뜀")),
        Some(crate::node::FailMark::Rejected) => Outcome::NotRun(t(lang, "거절됨")),
        Some(crate::node::FailMark::Cancelled) => Outcome::NotRun(t(lang, "취소됨")),
        _ => Outcome::Done,
    }
}

/// Whether `node` did not end well: an error, a skip, a rejection, or a list some of whose
/// items failed (its other answers stand, and nothing told of the ones that do not).
pub(crate) fn went_wrong(lang: Lang, node: &crate::node::PromptNode) -> bool {
    matches!(
        outcome(lang, &node.output),
        Outcome::Error | Outcome::NotRun(_)
    ) || crate::checked::map_failures(node).is_some()
}

/// A group's title bar, painted after the links so no line runs through its name.
pub(crate) struct GroupBar {
    bar: egui::Rect,
    fill: Color32,
    title: Option<(std::sync::Arc<egui::Galley>, egui::Pos2, Color32)>,
}

/// Which rows the results list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ResultsFilter {
    #[default]
    All,
    /// Errors, skips, rejections and cancels: what did not end well.
    Failed,
    /// Running or waiting for a person.
    Running,
}

/// The approve button's fill (its label picks white or ink to read on it).
const APPROVE_GREEN: Color32 = Color32::from_rgb(21, 128, 61);

/// A card waiting for a person (approval, a check before running).
pub(crate) const WAIT_AMBER: Color32 = Color32::from_rgb(217, 119, 6);

/// "Done" in `accent`, unless that reads as the amber of "skipped" or the red of an error
/// (the Sunset theme, an orange or red card): then the theme's green.
pub(crate) fn done_color(accent: Color32) -> Color32 {
    let near = |c: Color32| {
        let d = |a: u8, b: u8| (i32::from(a) - i32::from(b)).pow(2);
        d(accent.r(), c.r()) + d(accent.g(), c.g()) + d(accent.b(), c.b()) < 80 * 80
    };
    if near(WAIT_AMBER) || near(crate::theme::err_ink()) || near(Color32::from_rgb(220, 38, 38)) {
        crate::theme::ok_ink()
    } else {
        accent
    }
}
/// Seconds one pass of the running sweep takes.
const RUN_SWEEP_SECS: f64 = 1.4;

/// The moving part of a card that hides its spinner (folded, or a zoomed-out tile): a pulsing
/// halo and a bar sweeping along the bottom edge. A sweep and not a percentage, since how long
/// a model will take is not known.
fn paint_running_sweep(p: &egui::Painter, r: egui::Rect, corner: f32, time: f64, run: Color32) {
    let phase = (time / RUN_SWEEP_SECS).fract() as f32;
    let pulse = 0.55 + 0.45 * (phase * std::f32::consts::TAU).sin();
    p.rect_stroke(
        r.expand(1.5),
        corner + 1.5,
        egui::Stroke::new(2.0_f32, run.gamma_multiply(pulse)),
        egui::StrokeKind::Outside,
    );
    let inset = corner.min(r.width() / 4.0);
    let h = (r.height() * 0.08).clamp(2.0, 4.0);
    let track = egui::Rect::from_min_max(
        egui::pos2(r.left() + inset, r.bottom() - h - 1.0),
        egui::pos2(r.right() - inset, r.bottom() - 1.0),
    );
    p.rect_filled(track, h / 2.0, run.gamma_multiply(0.2));
    // Enters at the left edge and leaves at the right.
    let len = track.width() * 0.35;
    let start = track.left() - len + phase * (track.width() + len);
    let bar = egui::Rect::from_min_max(
        egui::pos2(start.max(track.left()), track.top()),
        egui::pos2((start + len).min(track.right()), track.bottom()),
    );
    if bar.width() > 0.0 {
        p.rect_filled(bar, h / 2.0, run);
    }
}

/// Scale of link marks (arrows, dots, widths) with the zoom: full size from the card-layout
/// zoom up, down to 30% zoomed out, where fixed 10 px arrows were wider than the gap
/// between tiles and piled up at the ports.
pub(crate) fn link_scale(zoom: f32) -> f32 {
    (zoom / crate::node::LAYOUT_ZOOM_FLOOR).clamp(0.3, 1.0)
}

/// Whether a fill is dark (light text reads on it).
fn luminance_dark(c: Color32) -> bool {
    contrast(c, Color32::WHITE) > contrast(c, INK)
}

/// Where one link runs on screen.
pub(crate) struct LinkGeom {
    pub p0: egui::Pos2,
    pub p1: egui::Pos2,
    pub c1: egui::Pos2,
    pub c2: egui::Pos2,
    pub mid: egui::Pos2,
}

/// The link from the card at `sr` into input `index` of `count` of the card at `dr`.
/// A curve, not right angles: the links out of one column shared one vertical x and piled
/// into a solid bar, and a link going back left crossed the cards in between.
pub(crate) fn link_geom(
    sr: [f32; 4],
    dr: [f32; 4],
    index: usize,
    count: usize,
    k: f32,
) -> LinkGeom {
    let op = out_port(sr);
    let ip = in_port(dr);
    let spread = (index as f32 - (count as f32 - 1.0) / 2.0) * 10.0 * k;
    let p0 = egui::pos2(op[0], op[1]);
    let p1 = egui::pos2(ip[0], ip[1] + spread);
    let dx = (40.0 * k).max((p1.x - p0.x).abs() * 0.5);
    // Going back left, the curve dips under both cards instead of through them: its middle
    // (t = 0.5) sits a gap below the lower card's bottom edge.
    let dip = if p1.x < p0.x {
        let floor = sr[3].max(dr[3]) + 24.0 * k;
        ((floor - (p0.y + p1.y) / 2.0) * 8.0 / 6.0).max(0.0)
    } else {
        0.0
    };
    let c1 = p0 + egui::vec2(dx, dip);
    let c2 = p1 + egui::vec2(-dx, dip);
    LinkGeom {
        p0,
        p1,
        c1,
        c2,
        // The curve's own middle (t = 0.5).
        mid: egui::pos2(
            (p0.x + 3.0 * c1.x + 3.0 * c2.x + p1.x) / 8.0,
            (p0.y + 3.0 * c1.y + 3.0 * c2.y + p1.y) / 8.0,
        ),
    }
}

impl LinkGeom {
    /// The curve at `t` (0..=1).
    fn at(&self, t: f32) -> egui::Pos2 {
        let u = 1.0 - t;
        let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        let pts = [self.p0, self.c1, self.c2, self.p1];
        let mut x = 0.0;
        let mut y = 0.0;
        for (wi, p) in w.iter().zip(pts) {
            x += wi * p.x;
            y += wi * p.y;
        }
        egui::pos2(x, y)
    }

    /// How far `p` is from the drawn curve (over 32 straight pieces).
    pub(crate) fn distance(&self, p: egui::Pos2) -> f32 {
        let mut best = f32::INFINITY;
        let mut a = self.p0;
        for i in 1..=32 {
            let b = self.at(i as f32 / 32.0);
            let ab = b - a;
            let len2 = ab.length_sq();
            let t = if len2 > 0.0 {
                ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            best = best.min((a + ab * t - p).length());
            a = b;
        }
        best
    }
}

/// The mark on the link under the pointer: a click cuts it.
fn unlink_mark(painter: &egui::Painter, mid: egui::Pos2, k: f32) {
    let red = crate::theme::err_ink();
    let r = (9.0 * k).max(6.0);
    painter.circle_filled(mid, r, Color32::WHITE);
    painter.circle_stroke(mid, r, egui::Stroke::new(1.5_f32, red));
    let x = r * 0.55;
    let stroke = egui::Stroke::new(2.0_f32, red);
    for flip in [1.0, -1.0] {
        let d = egui::vec2(x, x * flip);
        painter.line_segment([mid - d, mid + d], stroke);
    }
}

/// Past this many cards the "＋" list of a card's inputs gets a search field.
pub(crate) const LINK_ADD_SEARCH_FROM: usize = 12;
/// Matches drawn as buttons in that list; the rest are counted.
pub(crate) const LINK_ADD_SHOWN: usize = 100;
/// The inputs a card lists, a row each: 5,000 of them took 30 ms of every frame.
pub(crate) const LINK_ROWS_SHOWN: usize = 50;

/// Draws one overview tile (zoomed far out): accent-edged block, title, output state.
#[allow(clippy::too_many_arguments)]
/// `ui` is on the canvas's own layer (see `render_cards`): a tile is a spot there that takes
/// the pointer, not an area of its own.
fn overview_tile(
    ui: &mut egui::Ui,
    node: &crate::node::PromptNode,
    // A picture card's picture; `Some(None)` is one without (its icon is drawn).
    cover: Option<Option<egui::TextureHandle>>,
    rect: egui::Rect,
    selected: bool,
    busy: bool,
    waiting: bool,
    clip: Option<[f32; 4]>,
    interactable: bool,
    pal: crate::theme::Palette,
    lines: crate::gradient::Lines,
    canvas: crate::gradient::Behind,
    lang: Lang,
) -> (Option<TileInput>, egui::Response) {
    let ctx = ui.ctx().clone();
    let ctx = &ctx;
    // The card's own color: a design's cards turned blue as they were zoomed out (12-24, D5).
    let accent = crate::gradient::node_accent(ctx, node.accent);
    let resp = {
        {
            let sense = if interactable {
                Sense::click_and_drag()
            } else {
                Sense::hover()
            };
            let r = rect;
            let resp = ui.interact(r, Id::unique(("overview-tile", node.id)), sense);
            // A name for screen readers and for the app's own right-click copy.
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &node.title));
            let clip_rect = clip.map_or(ui.clip_rect(), |c| {
                egui::Rect::from_min_max(egui::pos2(c[0], c[1]), egui::pos2(c[2], c[3]))
                    .intersect(ui.clip_rect())
            });
            let painter = ui.painter().with_clip_rect(clip_rect);
            let p = &painter;
            let fill = match node.card_bg {
                _ if !node.enabled => pal.faint,
                Some([r, g, b]) => Color32::from_rgb(r, g, b),
                None => pal.window,
            };
            let bare = node.is_bare();
            let ended = outcome(lang, &node.output);
            // A few pixels high, a tile is one box: no strip, words or dot fit in it. One that
            // failed is all red, so it is still found.
            let tiny = r.height() < 10.0 && cover.is_none() && !bare;
            let fill = match ended {
                Outcome::Error if tiny => crate::theme::err_ink(),
                _ => fill,
            };
            // Too low for a title, it has square corners and a square mark: round ones a few
            // pixels wide took ten times the points, for each of thousands of tiles.
            let plain = r.height() < TITLE_FROM && cover.is_none() && !bare;
            let round = match r.height() {
                _ if plain => 0,
                h if h < 60.0 => 2,
                _ => 4,
            };
            if !bare && !plain {
                p.rect_filled(r, egui::CornerRadius::same(round), fill);
            }
            if let Some(tex) = &cover {
                paint_cover(p, r, tex.as_ref(), node, fill, bare);
                // Under about 30 px wide the words would be far larger than the picture.
                if bare && r.width() >= 30.0 {
                    let z = r.width() / node.bare_size()[0].max(1.0);
                    let width = r.width().max(150.0 * z);
                    let (top, foot) = (r.center_top(), r.center_bottom());
                    let size = (NAME_TEXT * z).max(9.0);
                    paint_name(p, top, width, node, size, canvas.at(top));
                    let size = (SYMBOL_TEXT * z).max(9.0);
                    paint_symbol_text(p, foot, width, node, size, canvas.at(foot));
                }
            }
            let title_color = if cover.is_some() {
                Color32::WHITE
            } else if contrast(ui.visuals().text_color(), fill) < 4.5 {
                on_fill(fill)
            } else {
                ui.visuals().text_color()
            };
            // Waiting for a person is not running: amber, thicker, so it is found zoomed out.
            let stroke = if waiting {
                egui::Stroke::new(3.0_f32, WAIT_AMBER)
            } else if busy {
                egui::Stroke::new(2.0_f32, lines.run)
            } else if selected {
                egui::Stroke::new(2.0_f32, lines.accent)
            } else if resp.hovered() {
                // Hover answers before the click does.
                egui::Stroke::new(1.5_f32, lines.accent.gamma_multiply(0.7))
            } else if bare {
                egui::Stroke::NONE
            } else {
                egui::Stroke::new(1.0_f32, accent)
            };
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            if plain {
                p.rect(r, 0.0, fill, stroke, egui::StrokeKind::Inside);
            } else {
                p.rect_stroke(
                    r,
                    egui::CornerRadius::same(round),
                    stroke,
                    egui::StrokeKind::Inside,
                );
            }
            // Accent strip on top, then the title when there is room for it.
            let strip = egui::Rect::from_min_size(
                r.min,
                egui::vec2(r.width(), (r.height() * 0.12).clamp(2.0, 8.0)),
            );
            if !bare && !tiny {
                p.rect_filled(strip, egui::CornerRadius::same(round), accent);
            }
            // As many lines of the title as fit, ended with "…": one 8 px line cut it after
            // about five characters while the rest of the tile stayed empty.
            if !bare && r.height() >= TITLE_FROM && r.width() > 24.0 {
                let size = (r.height() * 0.16).clamp(10.0, 13.0);
                // Room under the strip, above the state dot.
                let room = r.max.y - strip.max.y - 12.0;
                // On a picture, one line at its foot.
                let rows = if cover.is_some() {
                    1
                } else {
                    ((room / (size * 1.3)).floor() as usize).max(1)
                };
                let words = if cover.is_some() && !node.symbol_text.is_empty() {
                    &node.symbol_text
                } else {
                    &node.title
                };
                let mut job = egui::text::LayoutJob::simple(
                    words.clone(),
                    egui::FontId::proportional(size),
                    title_color,
                    (r.width() - 8.0).max(8.0),
                );
                job.wrap.max_rows = rows;
                job.wrap.break_anywhere = true;
                job.wrap.overflow_character = Some('…');
                let galley = p.layout_job(job);
                let top = if cover.is_some() {
                    let top = r.max.y - galley.size().y - 5.0;
                    p.rect_filled(
                        egui::Rect::from_min_max(egui::pos2(r.min.x, top - 2.0), r.max),
                        egui::CornerRadius::same(4),
                        CAPTION_BACK,
                    );
                    top
                } else {
                    strip.max.y + 2.0
                };
                p.with_clip_rect(r.shrink(2.0)).galley(
                    egui::pos2(r.min.x + 4.0, top),
                    galley,
                    title_color,
                );
            }
            // Output state dot: none / done / error / not run (a skip is not a success).
            let dot = match ended {
                Outcome::None => None,
                _ if tiny => None,
                Outcome::Done if bare => None,
                Outcome::Done => Some(crate::theme::ok_ink()),
                Outcome::Error => Some(crate::theme::err_ink()),
                Outcome::NotRun(_) => Some(WAIT_AMBER),
            };
            if let Some(c) = dot {
                let at = egui::pos2(r.max.x - 6.0, r.max.y - 6.0);
                if plain {
                    p.rect_filled(
                        egui::Rect::from_center_size(at, egui::vec2(5.0, 5.0)),
                        0.0,
                        c,
                    );
                } else {
                    p.circle_filled(at, 3.0, c);
                }
            }
            // Waiting for a person is not running: no running sweep over the amber edge.
            if busy && !waiting {
                paint_running_sweep(p, r, 4.0, ctx.input(|i| i.time), lines.run);
            }
            // Made for the tile under the pointer only, not for each of thousands.
            resp.on_hover_ui(|ui| {
                ui.label(format!(
                    "{}\n{}",
                    node.title,
                    t(lang, "더블클릭: 열기 · 우클릭: 메뉴")
                ));
            })
        }
    };
    let shift = ctx.input(|i| i.modifiers.shift);
    let input = if resp.double_clicked() {
        Some(TileInput::Open)
    } else if resp.left_drag_started() {
        Some(TileInput::DragStart(shift))
    } else if resp.left_dragged() {
        Some(TileInput::Drag(resp.drag_delta()))
    } else if resp.clicked() {
        Some(TileInput::Select(shift))
    } else {
        None
    };
    (input, resp)
}

/// The canvas's dots, `step` apart from `from` over `rect`, as one mesh that is kept while
/// nothing about it changes: some 20,000 circles were made and tessellated at every frame,
/// 3 ms of an empty canvas.
fn canvas_dots(
    ctx: &egui::Context,
    rect: egui::Rect,
    from: egui::Pos2,
    step: f32,
    color: Color32,
) -> egui::Shape {
    const RADIUS: f32 = 1.5;
    type Key = (egui::Rect, egui::Pos2, f32, Color32, f32);
    #[derive(Clone)]
    struct Kept {
        key: Key,
        mesh: std::sync::Arc<egui::Mesh>,
        dot: egui::TextureHandle,
    }
    let scale = ctx.pixels_per_point();
    let key: Key = (rect, from, step, color, scale);
    let id = Id::unique("canvas-dots");
    let kept = ctx.data(|d| d.get_temp::<Kept>(id));
    if let Some(k) = kept.as_ref().filter(|k| k.key == key) {
        return egui::Shape::Mesh(k.mesh.clone());
    }
    // One dot, a texel to a pixel, with a soft edge.
    let r = RADIUS * scale;
    let side = 2 * (r.ceil() as usize + 1);
    let dot = match kept {
        Some(k) if k.key.4 == scale => k.dot,
        _ => {
            let mid = side as f32 / 2.0;
            let alpha = |i: usize| {
                let at = egui::vec2((i % side) as f32, (i / side) as f32);
                let far = (at + egui::vec2(0.5 - mid, 0.5 - mid)).length();
                Color32::from_white_alpha(((r + 0.5 - far).clamp(0.0, 1.0) * 255.0) as u8)
            };
            let image = egui::ColorImage::new([side, side], (0..side * side).map(alpha).collect());
            ctx.load_texture("canvas-dot", image, egui::TextureOptions::LINEAR)
        }
    };
    let box_size = egui::Vec2::splat(side as f32 / scale);
    let along = |from: f32, to: f32| {
        (0..)
            .map(move |i| from + i as f32 * step)
            .take_while(move |v| *v < to)
    };
    let mut mesh = egui::Mesh::with_texture(dot.id());
    let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    for x in along(from.x, rect.max.x) {
        for y in along(from.y, rect.max.y) {
            let at = egui::Rect::from_center_size(egui::pos2(x, y), box_size);
            mesh.add_rect_with_uv(at, whole, color);
        }
    }
    let mesh = std::sync::Arc::new(mesh);
    let shape = egui::Shape::Mesh(mesh.clone());
    ctx.data_mut(|d| d.insert_temp(id, Kept { key, mesh, dot }));
    shape
}

/// The height a tile shows its title from.
const TITLE_FROM: f32 = 22.0;

/// Behind white words on a picture.
const CAPTION_BACK: Color32 = Color32::from_black_alpha(175);

/// Behind the picture on a card with a frame.
fn cover_back(ctx: &egui::Context, node: &crate::node::PromptNode, behind: Color32) -> Color32 {
    behind.lerp_to_gamma(crate::gradient::node_accent(ctx, node.accent), 0.16)
}

/// Font size of the words under a symbol, at 100%.
const SYMBOL_TEXT: f32 = 15.0;

/// Font size of the name over a picture without a card, at 100%.
const NAME_TEXT: f32 = 14.0;

/// The words a person put under a node's picture, centered below `foot`.
fn paint_symbol_text(
    p: &egui::Painter,
    foot: egui::Pos2,
    width: f32,
    node: &crate::node::PromptNode,
    size: f32,
    canvas: Color32,
) {
    let (galley, ink) = loose_words(p, &node.symbol_text, width, node.enabled, size, canvas);
    paint_loose(
        p,
        foot + egui::vec2(0.0, size * 0.3),
        galley,
        size,
        canvas,
        ink,
    );
}

/// The node's name over its picture, centered, its last line just above `top`. It showed
/// under the picture, and only while that was pointed at or picked.
fn paint_name(
    p: &egui::Painter,
    top: egui::Pos2,
    width: f32,
    node: &crate::node::PromptNode,
    size: f32,
    canvas: Color32,
) {
    let (galley, ink) = loose_words(p, &node.title, width, node.enabled, size, canvas);
    let up = size * 0.3 + galley.size().y;
    paint_loose(p, top - egui::vec2(0.0, up), galley, size, canvas, ink);
}

/// Words beside a picture without a card, centered, two lines of them at most, and their ink.
fn loose_words(
    p: &egui::Painter,
    words: &str,
    width: f32,
    enabled: bool,
    size: f32,
    canvas: Color32,
) -> (std::sync::Arc<egui::Galley>, Color32) {
    let ink = on_fill(canvas).gamma_multiply(if enabled { 1.0 } else { 0.5 });
    let mut job = egui::text::LayoutJob::simple(
        words.trim().to_string(),
        egui::FontId::proportional(size),
        ink,
        width,
    );
    job.halign = egui::Align::Center;
    job.wrap.max_rows = 2;
    job.wrap.overflow_character = Some('…');
    (p.layout_job(job), ink)
}

/// Paints `loose_words` from `at` (the middle of their top) on a patch of the canvas's color:
/// links and the grid run there.
fn paint_loose(
    p: &egui::Painter,
    at: egui::Pos2,
    galley: std::sync::Arc<egui::Galley>,
    size: f32,
    canvas: Color32,
    ink: Color32,
) {
    // A galley of no words still has a line's height: its patch showed as a white sliver.
    if galley.text().is_empty() {
        return;
    }
    let around = galley
        .rect
        .translate(at.to_vec2())
        .expand2(egui::vec2(size * 0.3, size * 0.1));
    p.rect_filled(around, size * 0.3, canvas.gamma_multiply(0.85));
    p.galley(at, galley, ink);
}

/// The picture of a node: its own image, whole and in its shape, or its symbol. `bare`: with
/// no card, so nothing is painted around it.
fn paint_cover(
    p: &egui::Painter,
    r: egui::Rect,
    tex: Option<&egui::TextureHandle>,
    node: &crate::node::PromptNode,
    behind: Color32,
    bare: bool,
) {
    if !bare {
        let back = cover_back(p.ctx(), node, behind);
        p.rect_filled(r, egui::CornerRadius::same(6), back);
    }
    // Off: faded, as the card's other parts are.
    let dim = if node.enabled { 1.0 } else { 0.4 };
    match tex {
        Some(tex) => {
            let [w, h] = tex.size().map(|s| (s as f32).max(1.0));
            let fit = (r.width() / w).min(r.height() / h);
            let at = egui::Rect::from_center_size(r.center(), egui::vec2(w * fit, h * fit));
            let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            let round = if bare {
                (at.width().min(at.height()) * 0.06).clamp(2.0, 16.0)
            } else {
                4.0
            };
            p.add(
                egui::epaint::RectShape::filled(at, round, Color32::WHITE.gamma_multiply(dim))
                    .with_texture(tex.id(), whole),
            );
        }
        None => {
            let share = if bare { 1.0 } else { 0.62 };
            let at = egui::Rect::from_center_size(r.center(), r.size() * share);
            crate::symbols::paint(p, at, crate::symbols::of_node(node), dim);
        }
    }
}

/// On a picture without a card: how the last run ended when it did not end well.
fn bare_mark(p: &egui::Painter, r: egui::Rect, node: &crate::node::PromptNode, z: f32, lang: Lang) {
    let ended = match outcome(lang, &node.output) {
        Outcome::Error => Some(crate::theme::err_ink()),
        Outcome::NotRun(_) => Some(WAIT_AMBER),
        _ => None,
    };
    if let Some(color) = ended {
        let at = r.right_top() + egui::vec2(-9.0, 9.0) * z;
        p.circle(
            at,
            7.0 * z,
            color,
            egui::Stroke::new(1.5 * z, Color32::WHITE),
        );
        p.text(
            at,
            egui::Align2::CENTER_CENTER,
            "!",
            egui::FontId::proportional(11.0 * z),
            on_fill(color),
        );
    }
}

/// On a picture without a card, the automatic retry it waits for ("retry 5s"), at its top
/// left: a card shows it in its title bar, and the picture had nothing to say it would run
/// again by itself.
fn paint_retry_wait(p: &egui::Painter, r: egui::Rect, left: u64, z: f32, lang: Lang) {
    let words = t(lang, "재시도 {n}초").replace("{n}", &left.to_string());
    let galley = p.layout_no_wrap(words, egui::FontId::proportional(11.0 * z), Color32::WHITE);
    let chip = egui::Rect::from_min_size(
        r.left_top() + egui::vec2(4.0, 4.0) * z,
        galley.size() + egui::vec2(10.0, 4.0) * z,
    );
    p.rect_filled(chip, 6.0 * z, RUN_BLUE);
    p.galley(chip.center() - galley.size() / 2.0, galley, Color32::WHITE);
}

/// The first words of an answer, for the foot of a picture.
fn caption_of(output: &str) -> Option<String> {
    let line = output
        .lines()
        .map(|l| l.trim_matches(|c: char| c.is_whitespace() || "#*>-|`_".contains(c)))
        .find(|l| !l.is_empty())?;
    Some(line.chars().take(120).collect())
}

/// What was pressed on a picture card's picture.
#[derive(Clone, Copy, PartialEq)]
enum CoverPress {
    Run,
    Cancel,
    PickImage,
}

/// The words over a picture and its round run button.
fn cover_overlay(
    ui: &mut egui::Ui,
    r: egui::Rect,
    node: &crate::node::PromptNode,
    (busy, waiting, bare): (bool, bool, bool),
    z: f32,
    accent: Color32,
    lang: Lang,
) -> Option<CoverPress> {
    let mut pressed = None;
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    let side = (34.0 * z).min(r.height() * 0.6).min(r.width() * 0.4);
    let foot = side + 8.0 * z;
    let button = egui::Rect::from_min_size(
        egui::pos2(r.right() - side - 6.0 * z, r.bottom() - side - 4.0 * z),
        egui::vec2(side, side),
    );
    if bare {
        // The picture alone: no words on it.
    } else if let Some(text) = caption_of(&node.output) {
        let strip = egui::Rect::from_min_max(egui::pos2(r.left(), r.bottom() - foot), r.max);
        p.rect_filled(strip, egui::CornerRadius::same(6), CAPTION_BACK);
        let mut job = egui::text::LayoutJob::simple(
            text,
            egui::FontId::proportional(13.0 * z),
            Color32::WHITE,
            (button.left() - r.left() - 16.0 * z).max(8.0),
        );
        job.wrap.max_rows = 2;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');
        let galley = p.layout_job(job);
        let at = egui::pos2(r.left() + 8.0 * z, strip.center().y - galley.size().y / 2.0);
        p.galley(at, galley, Color32::WHITE);
    } else if node.image_path.is_none() && node.symbol.is_empty() {
        let at = egui::Rect::from_min_max(
            egui::pos2(r.left() + 8.0 * z, r.bottom() - foot),
            egui::pos2(button.left() - 4.0 * z, r.bottom()),
        );
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(at)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        if row.small_button(t(lang, "이미지 선택")).clicked() {
            pressed = Some(CoverPress::PickImage);
        }
    }
    let can = if busy { !waiting } else { node.enabled };
    let sense = if can { Sense::click() } else { Sense::hover() };
    let resp = ui.interact(button, Id::unique(("cover-run", node.id)), sense);
    let name = if busy {
        t(lang, "■ 실행 취소")
    } else {
        t(lang, "▶ 실행")
    };
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, can, name));
    let fill = if !can {
        Color32::from_gray(110)
    } else if resp.hovered() || resp.has_focus() {
        accent.lerp_to_gamma(Color32::BLACK, 0.2)
    } else {
        accent
    };
    let mark = on_fill(fill);
    let c = button.center();
    p.circle(
        c,
        side / 2.0,
        fill,
        egui::Stroke::new(1.5 * z, Color32::WHITE),
    );
    let s = side * 0.2;
    if busy {
        p.rect_filled(
            egui::Rect::from_center_size(c, egui::vec2(s * 1.8, s * 1.8)),
            2.0,
            mark,
        );
    } else {
        p.add(egui::Shape::convex_polygon(
            vec![
                egui::pos2(c.x - s * 0.8, c.y - s * 1.2),
                egui::pos2(c.x + s * 1.3, c.y),
                egui::pos2(c.x - s * 0.8, c.y + s * 1.2),
            ],
            mark,
            egui::Stroke::NONE,
        ));
    }
    // The second click of a double click must not stop, or repeat, what the first started.
    if resp.clicked() && !resp.double_clicked() {
        pressed = Some(if busy {
            CoverPress::Cancel
        } else {
            CoverPress::Run
        });
    }
    if busy {
        resp.on_hover_text(name);
    } else {
        resp.on_hover_text(run_hint(lang, node.enabled, waiting, busy));
    }
    pressed
}

/// One-click card background colors (soft tints that keep dark text readable, plus one dark).
pub(crate) const CARD_BG_PRESETS: [(&str, [u8; 3]); 6] = [
    ("노랑", [255, 244, 196]),
    ("초록", [214, 242, 222]),
    ("파랑", [214, 230, 252]),
    ("분홍", [252, 222, 232]),
    ("보라", [232, 222, 250]),
    ("어둡게", [40, 44, 52]),
];

/// Alignment choices (i18n keys), shared by the canvas and node menus.
const ALIGN_OPS: [(&str, crate::node::AlignOp); 6] = [
    ("왼쪽", crate::node::AlignOp::Left),
    ("오른쪽", crate::node::AlignOp::Right),
    ("위", crate::node::AlignOp::Top),
    ("아래", crate::node::AlignOp::Bottom),
    ("가로 간격", crate::node::AlignOp::SpreadX),
    ("세로 간격", crate::node::AlignOp::SpreadY),
];

/// What the node menu shows for the card it opened on (taken before the card is drawn).
#[derive(Clone, Copy)]
pub(crate) struct NodeMenuInfo {
    pub(crate) id: usize,
    pub(crate) enabled: bool,
    pub(crate) busy: bool,
    pub(crate) title_only: bool,
    pub(crate) view: crate::node::CardView,
    pub(crate) has_symbol: bool,
    pub(crate) has_inputs: bool,
    pub(crate) has_output: bool,
    /// Its output looks as if it holds a Markdown table.
    pub(crate) has_table: bool,
    pub(crate) has_bg: bool,
    /// Its prompt is words for an AI; there are some.
    pub(crate) phrases: bool,
    pub(crate) has_prompt: bool,
    /// When it searches the web, for a card that may.
    pub(crate) web: Option<crate::node::WebUse>,
    /// Its mode left the list, and a plain card does the same.
    pub(crate) unfolds: bool,
    /// Size of the selection the card belongs to (0: not selected).
    pub(crate) selection: usize,
}

impl NodeMenuInfo {
    fn of(
        node: &crate::node::PromptNode,
        busy: bool,
        selected: &std::collections::HashSet<usize>,
    ) -> Self {
        Self {
            id: node.id,
            enabled: node.enabled,
            busy,
            title_only: node.title_only,
            view: node.view(),
            has_symbol: !node.symbol.is_empty(),
            has_inputs: node.link_count() > 0,
            has_output: !node.output.trim().is_empty(),
            has_table: node.output.contains('|') && node.output.contains("---"),
            has_bg: node.card_bg.is_some(),
            phrases: node.mode.takes_phrases(),
            has_prompt: !node.prompt.trim().is_empty(),
            web: node.mode.may_look_up().then_some(node.web_use),
            unfolds: node.unfolds(),
            selection: if selected.contains(&node.id) {
                selected.len()
            } else {
                0
            },
        }
    }
}

/// A choice in a node's right-click menu, applied after the cards are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum NodeMenuPick {
    Run,
    Cancel,
    Toggle,
    Fold,
    Simple,
    Picture,
    ImageOnly,
    PickImage,
    /// One of `symbols::PICKS`, or back to the image or the kind's own.
    Symbol(Option<usize>),
    EditTitle,
    Clone,
    Link,
    UnlinkAll,
    CopyTitle,
    CopyOutput,
    OutputWindow,
    EditOutput,
    RunAfter,
    /// The first table of its output, as a table on the canvas.
    OutputTable,
    Memo,
    MemoFormat,
    Bg(Option<[u8; 3]>),
    /// A ready sentence for its prompt.
    Phrase(crate::phrases::Pick),
    /// When its answer rests on a web search.
    Web(crate::node::WebUse),
    /// A plain card in place of a mode that left the list.
    Unfold,
    ZoomTo,
    /// Opens the assistant with this node (or the selection it is in) as what is meant.
    AskAi,
    Delete,
    SelRun,
    SelToggle,
    SelAlign(crate::node::AlignOp),
    SelGroup,
    SelCopy,
    SelDelete,
}

/// A picture note's picture, whole and centered in `body`; while it loads, nothing; a file
/// that is gone, a picture sign and a line saying so.
fn paint_note_picture(
    ui: &egui::Ui,
    lang: Lang,
    picture: Option<&NodeImage>,
    body: egui::Rect,
    clip: egui::Rect,
) {
    let p = ui.painter().with_clip_rect(body.intersect(clip));
    match picture {
        Some(NodeImage::Ready(tex)) => {
            let [w, h] = tex.size();
            let (w, h) = (w.max(1) as f32, h.max(1) as f32);
            let k = (body.width() / w).min(body.height() / h);
            let shown = egui::Rect::from_center_size(body.center(), egui::vec2(w * k, h * k));
            p.image(
                tex.id(),
                shown,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        Some(NodeImage::Loading) => {}
        Some(NodeImage::Missing) | None => {
            let side = (body.height() * 0.3).min(body.width() * 0.3).min(40.0);
            if side >= 8.0 {
                let icon = egui::Rect::from_center_size(
                    body.center() - egui::vec2(0.0, side * 0.4),
                    egui::vec2(side, side),
                );
                crate::gui::paint_icon(&p, icon, crate::gui::Icon::Picture, INK_SUB);
            }
            let px = (side * 0.35).clamp(6.0, 13.0);
            p.text(
                body.center() + egui::vec2(0.0, side * 0.5 + 2.0),
                egui::Align2::CENTER_TOP,
                t(lang, "이미지를 찾을 수 없습니다"),
                egui::FontId::proportional(px),
                INK_SUB,
            );
        }
    }
}

/// Room for a note's words on its paper: where they go on past its edge they fade into that
/// colour (the window's own, dark on a light memo in a dark theme, was a black band). With no
/// paper they are cut there: a band of any one colour shows on a canvas that has several.
fn on_paper(ui: &mut egui::Ui, body: egui::Rect, paper: Option<Color32>) -> egui::Ui {
    let frame = egui::Frame::new().fill(paper.unwrap_or(Color32::TRANSPARENT));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body)
            .ui_stack_info(egui::UiStackInfo::default().with_frame(frame)),
    );
    if paper.is_none() {
        child.spacing_mut().scroll.fade.strength = 0.0;
    }
    child
}

/// A menu item that shows whether it is on.
pub(crate) fn menu_check(ui: &mut egui::Ui, on: bool, label: &str) -> bool {
    let clicked = ui.add(egui::Button::selectable(on, label)).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

/// The table sizes of the canvas menu, as a grid: the squares up to the pointer light up,
/// and a click picks that many columns and rows.
fn table_size_picker(ui: &mut egui::Ui, lang: Lang) -> Option<[usize; 2]> {
    let [cols, rows] = crate::node::TABLE_PICK;
    let (side, gap) = (18.0_f32, 3.0_f32);
    let grid_size = egui::vec2(
        cols as f32 * (side + gap) - gap,
        rows as f32 * (side + gap) - gap,
    );
    let (label, _) = ui.allocate_exact_size(egui::vec2(grid_size.x, 20.0), Sense::hover());
    let (grid, resp) = ui.allocate_exact_size(grid_size, Sense::click());
    let under = |p: egui::Pos2| {
        let c = ((p.x - grid.min.x) / (side + gap)).floor() as usize + 1;
        let r = ((p.y - grid.min.y) / (side + gap)).floor() as usize + 1;
        [c.clamp(1, cols), r.clamp(1, rows)]
    };
    let lit = resp.hover_pos().map(under);
    let accent = ui.visuals().selection.bg_fill;
    let line = ui.visuals().widgets.inactive.fg_stroke.color;
    for r in 0..rows {
        for c in 0..cols {
            let sq = egui::Rect::from_min_size(
                grid.min + egui::vec2(c as f32 * (side + gap), r as f32 * (side + gap)),
                egui::vec2(side, side),
            );
            let on = lit.is_some_and(|[lc, lr]| c < lc && r < lr);
            if on {
                ui.painter().rect_filled(sq, 2.0, accent);
            }
            ui.painter().rect_stroke(
                sq,
                2.0,
                egui::Stroke::new(1.0_f32, line),
                egui::StrokeKind::Inside,
            );
        }
    }
    let text = match lit {
        Some([c, r]) => t(lang, "표 {c}열 × {r}행")
            .replace("{c}", &c.to_string())
            .replace("{r}", &r.to_string()),
        None => t(lang, "크기를 고르세요").to_string(),
    };
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Grid, true, &text));
    ui.painter().text(
        label.left_center(),
        egui::Align2::LEFT_CENTER,
        text,
        egui::TextStyle::Body.resolve(ui.style()),
        ui.visuals().text_color(),
    );
    resp.clicked()
        .then(|| resp.interact_pointer_pos().map(under))
        .flatten()
}

/// Under the grid of sizes, any other size: columns and rows typed in.
fn table_size_typed(ui: &mut egui::Ui, lang: Lang) -> Option<[usize; 2]> {
    /// An empty table of more cells than this would only fill the disk.
    const MOST: usize = 5_000_000;
    let kept = Id::unique("table-size-typed");
    let mut size = ui
        .data(|d| d.get_temp::<[usize; 2]>(kept))
        .unwrap_or([10, 20]);
    let mut made = false;
    ui.horizontal(|ui| {
        for (i, what) in ["열", "행"].into_iter().enumerate() {
            let label = ui.label(t(lang, what));
            let most = MOST / size[1 - i].max(1);
            ui.add(
                egui::DragValue::new(&mut size[i])
                    .range(1..=most)
                    .speed(0.2),
            )
            .labelled_by(label.id);
        }
        made = ui.button(t(lang, "추가")).clicked();
    });
    ui.data_mut(|d| d.insert_temp(kept, size));
    made.then_some(size)
}

/// A menu button with its shortcut on the right. Closes the menu when clicked.
pub(crate) fn menu_item(
    ui: &mut egui::Ui,
    enabled: bool,
    label: impl Into<egui::WidgetText>,
    keys: &str,
) -> bool {
    let mut button = egui::Button::new(label);
    if !keys.is_empty() {
        let now = crate::commands::with_current_keys(keys);
        button = button.shortcut_text(now.as_deref().unwrap_or(keys));
    }
    let clicked = ui.add_enabled(enabled, button).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

/// A right click on an OS window's text copies it, as in the main window (where the
/// accessibility tree finds the text; these windows have one label to ask). The status line.
pub(crate) fn right_click_copied(label: &egui::Response, text: &str, lang: Lang) -> Option<String> {
    label.secondary_clicked().then(|| {
        label.ctx.copy_text(text.to_string());
        let preview: String = text.chars().take(40).collect();
        let more = if text.chars().count() > 40 { "…" } else { "" };
        t(lang, "복사했습니다: {text}").replace("{text}", &format!("{preview}{more}"))
    })
}

/// Why a card's run button is off, or what it does.
pub(crate) fn run_hint(lang: Lang, enabled: bool, waiting: bool, busy: bool) -> &'static str {
    if !enabled {
        t(lang, "OFF 상태입니다. 켜야 실행됩니다")
    } else if waiting {
        t(lang, "승인 대기 중")
    } else if busy {
        t(lang, "실행 중입니다")
    } else {
        t(lang, "이 노드만 실행합니다")
    }
}

/// How many search results the left menu lists.
pub(crate) const SEARCH_ROWS: usize = 50;

/// Marks a section's fold state as the person's layout: kept when a document resets widget
/// memory. Call from the `ui` the section's header is added to.
pub(crate) fn note_layout_fold(ui: &egui::Ui, salt: impl std::hash::Hash + std::fmt::Debug) {
    // The header adds itself inside a `ui.vertical` (a child scope salted `IdSalt("child")`)
    // and takes its id from that scope and its own salt, kept as an `IdSalt` too.
    let id = ui
        .scope_id()
        .with(egui::IdSalt::new("child"))
        .with(egui::IdSalt::new(salt));
    ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<std::collections::HashSet<Id>>(Id::unique("layout-folds"))
            .insert(id);
    });
}

/// The fold states marked by `note_layout_fold`.
pub(crate) fn layout_folds(ctx: &egui::Context) -> Vec<egui::collapsing_header::CollapsingState> {
    let ids: std::collections::HashSet<Id> =
        ctx.data(|d| d.get_temp(Id::unique("layout-folds")).unwrap_or_default());
    ids.into_iter()
        .filter_map(|id| egui::collapsing_header::CollapsingState::load(ctx, id))
        .collect()
}

fn rect_inside(inner: [f32; 4], outer: [f32; 4]) -> bool {
    inner[0] >= outer[0] && inner[1] >= outer[1] && inner[2] <= outer[2] && inner[3] <= outer[3]
}

/// A group's right or bottom edge after a resize step. Stops at the map's edge when it was
/// inside it, and never closer to the opposite edge than `least`.
fn grown_edge(edge: f32, step: f32, least: f32, limit: Option<f32>) -> f32 {
    let wanted = edge + step;
    match limit {
        Some(limit) if edge <= limit => wanted.min(limit).max(least),
        _ => wanted.max(least),
    }
}

/// The words under a node's symbol, edited in its menu.
struct SymbolTextEdit<'a> {
    text: &'a mut String,
    /// The box took the keyboard: the state before the typing is kept for undo.
    armed: bool,
    typed: bool,
}

/// The node menu's box for the words under the node's symbol.
pub(crate) fn symbol_text_id(node_id: usize) -> Id {
    Id::unique(("symbol-text", node_id))
}

/// A node's right-click menu (title bar, card body, or zoomed-out tile). Inside a selection
/// of several cards, the selection's actions come first.
fn node_menu_ui(
    ui: &mut egui::Ui,
    info: NodeMenuInfo,
    words: &mut SymbolTextEdit<'_>,
    cfg: &crate::store::AppConfig,
) -> Option<NodeMenuPick> {
    use NodeMenuPick as P;
    let lang = cfg.lang;
    let mut pick = None;
    if info.selection > 1 {
        ui.label(
            egui::RichText::new(
                t(lang, "선택한 노드 {n}개").replace("{n}", &info.selection.to_string()),
            )
            .strong(),
        );
        if menu_item(ui, true, t(lang, "선택 실행"), "") {
            pick = Some(P::SelRun);
        }
        if menu_item(ui, true, t(lang, "선택 켜기/끄기"), "") {
            pick = Some(P::SelToggle);
        }
        ui.menu_button(t(lang, "선택 정렬"), |ui| {
            for (key, op) in ALIGN_OPS {
                if menu_item(ui, true, t(lang, key), "") {
                    pick = Some(P::SelAlign(op));
                }
            }
        });
        if menu_item(ui, true, t(lang, "선택을 그룹으로 묶기"), "Ctrl+G") {
            pick = Some(P::SelGroup);
        }
        if menu_item(ui, true, t(lang, "선택 복사"), "Ctrl+C") {
            pick = Some(P::SelCopy);
        }
        if menu_item(ui, true, t(lang, "선택 삭제"), "Delete") {
            pick = Some(P::SelDelete);
        }
        ui.separator();
        ui.label(subtle(t(lang, "이 노드")));
    }
    if info.busy {
        if menu_item(ui, true, t(lang, "■ 실행 취소"), "") {
            pick = Some(P::Cancel);
        }
    } else if menu_item(ui, info.enabled, t(lang, "▶ 실행"), "") {
        pick = Some(P::Run);
    }
    if menu_item(ui, true, t(lang, "AI에게 부탁하기…"), "Ctrl+J") {
        pick = Some(P::AskAi);
    }
    // A simple card shows its title and its prompt: these are reached from here.
    if info.phrases {
        ui.menu_button(t(lang, "문구 넣기"), |ui| {
            if let Some(p) = crate::phrases::menu(ui, lang, &cfg.presets, info.has_prompt) {
                pick = Some(P::Phrase(p));
            }
        });
    }
    if let Some(now) = info.web {
        ui.menu_button(t(lang, "웹 검색"), |ui| {
            for web in crate::node::WebUse::ALL {
                if ui.selectable_label(web == now, web.label(lang)).clicked() {
                    pick = Some(P::Web(web));
                    ui.close();
                }
            }
        });
    }
    if info.unfolds && menu_item(ui, true, t(lang, "일반으로 바꾸기"), "") {
        pick = Some(P::Unfold);
    }
    let toggle = if info.enabled {
        t(lang, "끄기 (OFF)")
    } else {
        t(lang, "켜기 (ON)")
    };
    if menu_item(ui, true, toggle, "") {
        pick = Some(P::Toggle);
    }
    let fold = if info.title_only {
        t(lang, "펼치기")
    } else {
        t(lang, "제목만 보기")
    };
    if menu_item(ui, true, fold, "") {
        pick = Some(P::Fold);
    }
    let simple = if info.view == crate::node::CardView::Prompt {
        t(lang, "카드 전체 보기")
    } else {
        t(lang, "프롬프트만 보기 (심플)")
    };
    if menu_item(ui, true, simple, "S") {
        pick = Some(P::Simple);
    }
    let picture = if info.view == crate::node::CardView::Picture {
        t(lang, "카드 전체 보기")
    } else {
        t(lang, "이미지 카드로 보기")
    };
    if menu_item(ui, true, picture, "I") {
        pick = Some(P::Picture);
    }
    let image = if info.view == crate::node::CardView::Image {
        t(lang, "카드 전체 보기")
    } else {
        t(lang, "이미지만 보기")
    };
    if menu_item(ui, true, image, "O") {
        pick = Some(P::ImageOnly);
    }
    if menu_item(ui, true, t(lang, "이미지 선택"), "") {
        pick = Some(P::PickImage);
    }
    // It has a text box: a click in it must not close the menu.
    let stays = egui::containers::menu::MenuConfig::new()
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let symbols = egui::containers::menu::SubMenuButton::new(t(lang, "심볼 선택")).config(stays);
    symbols.ui(ui, |ui| {
        let label = ui.label(t(lang, "심볼 아래 텍스트"));
        let field = ui
            .add(
                egui::TextEdit::singleline(words.text)
                    // Its own box for each node: one box for all of them kept the last
                    // node's typing, which Ctrl+Z then put into the next node's words.
                    .id(symbol_text_id(info.id))
                    .char_limit(80)
                    .desired_width(230.0),
            )
            .labelled_by(label.id);
        words.armed |= field.gained_focus();
        words.typed |= field.changed();
        if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            ui.close();
        }
        ui.add_space(4.0);
        egui::Grid::new("symbol-picks")
            .spacing(egui::vec2(6.0, 6.0))
            .show(ui, |ui| {
                for (i, (_, symbol)) in crate::symbols::PICKS.iter().enumerate() {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(34.0, 34.0), Sense::click());
                    resp.widget_info(|| {
                        let name = format!("{} {}", t(lang, "심볼 선택"), i + 1);
                        egui::WidgetInfo::labeled(egui::Role::Button, true, name)
                    });
                    let at = if resp.hovered() || resp.has_focus() {
                        r
                    } else {
                        r.shrink(2.5)
                    };
                    crate::symbols::paint(ui.painter(), at, *symbol, 1.0);
                    if resp.clicked() {
                        pick = Some(P::Symbol(Some(i)));
                        ui.close();
                    }
                    if i % 6 == 5 {
                        ui.end_row();
                    }
                }
            });
        if menu_item(ui, info.has_symbol, t(lang, "기본값"), "") {
            pick = Some(P::Symbol(None));
        }
    });
    if menu_item(ui, true, t(lang, "제목 편집"), "F2") {
        pick = Some(P::EditTitle);
    }
    if menu_item(ui, true, t(lang, "복제"), "Ctrl+D") {
        pick = Some(P::Clone);
    }
    ui.separator();
    if menu_item(ui, true, t(lang, "→ 연결 시작"), "") {
        pick = Some(P::Link);
    }
    if menu_item(ui, info.has_inputs, t(lang, "입력 연결 모두 끊기"), "") {
        pick = Some(P::UnlinkAll);
    }
    ui.separator();
    if menu_item(ui, info.has_output, t(lang, "출력 복사"), "") {
        pick = Some(P::CopyOutput);
    }
    if menu_item(ui, info.has_output, t(lang, "출력 창으로 보기"), "") {
        pick = Some(P::OutputWindow);
    }
    if menu_item(ui, info.has_output, t(lang, "출력 편집"), "") {
        pick = Some(P::EditOutput);
    }
    if menu_item(ui, info.has_output, t(lang, "뒤 노드만 실행"), "") {
        pick = Some(P::RunAfter);
    }
    if info.has_table && menu_item(ui, true, t(lang, "출력의 표를 캔버스에 놓기"), "") {
        pick = Some(P::OutputTable);
    }
    if menu_item(ui, true, t(lang, "제목 복사"), "") {
        pick = Some(P::CopyTitle);
    }
    if menu_item(ui, true, t(lang, "메모 편집"), "") {
        pick = Some(P::Memo);
    }
    if menu_item(ui, true, t(lang, "글자 서식"), "") {
        pick = Some(P::MemoFormat);
    }
    ui.menu_button(t(lang, "배경색"), |ui| {
        ui.horizontal(|ui| {
            for (name, rgb) in CARD_BG_PRESETS {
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
                    pick = Some(P::Bg(Some(rgb)));
                    ui.close();
                }
            }
        });
        if menu_item(ui, info.has_bg, t(lang, "기본값"), "") {
            pick = Some(P::Bg(None));
        }
    });
    ui.separator();
    if menu_item(ui, true, t(lang, "이 노드 보기 (100%)"), "") {
        pick = Some(P::ZoomTo);
    }
    let delete = egui::RichText::new(t(lang, "삭제")).color(crate::theme::err_ink());
    if menu_item(ui, true, delete, "Delete") {
        pick = Some(P::Delete);
    }
    pick
}

/// Most memo lines and characters shown on the card face; hovering shows the whole memo.
const MEMO_LINES: usize = 3;
const MEMO_CHARS: usize = 200;

/// First lines of a memo for the card face, with "…" when there is more, and how many empty
/// lines above them are left out.
fn memo_preview(memo: &str) -> (String, bool, usize) {
    let above = memo.len() - memo.trim_start().len();
    let above = memo[..above].matches('\n').count();
    let memo = memo.trim();
    let mut lines = memo.lines();
    let mut shown = lines
        .by_ref()
        .take(MEMO_LINES)
        .collect::<Vec<_>>()
        .join("\n");
    let mut cut = lines.next().is_some();
    if shown.chars().count() > MEMO_CHARS {
        shown = shown.chars().take(MEMO_CHARS).collect();
        cut = true;
    }
    if cut {
        shown.push('…');
    }
    (shown, cut, above)
}

/// Lines of a memo being edited on the card face before it scrolls.
const MEMO_EDIT_LINES: f32 = 5.0;

/// The memo's paper.
const MEMO_PAPER: Color32 = Color32::from_rgb(255, 244, 196);

fn memo_frame() -> egui::Frame {
    egui::Frame::default()
        .fill(MEMO_PAPER)
        .stroke(egui::Stroke::new(1.0_f32, Color32::from_rgb(230, 200, 110)))
        .corner_radius(egui::CornerRadius::same(4))
        .inner_margin(egui::Margin::same(6))
}

/// The memo's text box on the card face: the note's look, capped so a long memo scrolls
/// instead of stretching the card. Also returns the box's rect when its text overflows.
fn memo_editor(
    ui: &mut egui::Ui,
    memo: &mut String,
    style: &mut crate::node::MemoStyle,
    font: egui::FontId,
    width: f32,
    field: Id,
    hint: &str,
) -> (egui::Response, Option<egui::Rect>) {
    let px = font.size;
    let row = ui.fonts_mut(|f| f.row_height(&font));
    let format = crate::memofont::memo_format_on(style, font.clone(), INK, MEMO_PAPER);
    let ink = format.color;
    let was = style.text_before(memo);
    memo_frame()
        .show(ui, |ui| {
            ui.visuals_mut().text_cursor.stroke.color = ink;
            crate::memofont::compose_on_side(ui.visuals_mut(), style);
            ui.set_width((width - 12.0).max(10.0));
            let scroll = egui::ScrollArea::vertical()
                .id_salt((field, "scroll"))
                .auto_shrink([false, true])
                .max_height(row * MEMO_EDIT_LINES + 4.0)
                .show(ui, |ui| {
                    let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap: f32| {
                        let (text, format) = (text.as_str(), format.clone());
                        crate::memofont::layout(ui, text, format, wrap, style, &was, true)
                    };
                    let output = egui::TextEdit::multiline(memo)
                        .id(field)
                        .frame(egui::Frame::NONE)
                        .align(crate::memofont::box_side(style))
                        .font(font)
                        .text_color(ink)
                        .layouter(&mut layouter)
                        .hint_text(hint)
                        .desired_rows(2)
                        .desired_width(ui.available_width())
                        .show(ui);
                    if style.bold {
                        crate::memofont::paint_bold(
                            ui.painter(),
                            crate::memofont::painted_at(&output),
                            output.galley.clone(),
                            px,
                        );
                    }
                    output.response.response
                });
            if scroll.inner.changed() {
                style.follow(&was, memo);
            }
            let overflow = (scroll.content_size.y > scroll.inner_rect.height() + 0.5)
                .then_some(scroll.inner_rect);
            (scroll.inner, overflow)
        })
        .inner
}

/// The memo as a sticky note on the card: soft yellow with dark ink, readable on every theme
/// and card background. Takes no clicks itself, so a right click still opens the card's menu.
fn memo_note(
    ui: &mut egui::Ui,
    memo: &str,
    style: &crate::node::MemoStyle,
    font: egui::FontId,
    width: f32,
    tip: &str,
) -> egui::Rect {
    let (shown, cut, above) = memo_preview(memo);
    let px = font.size;
    let format = crate::memofont::memo_format_on(style, font, INK, MEMO_PAPER);
    let mut style = style.clone();
    style.lines.drain(..above.min(style.lines.len()));
    let note = memo_frame()
        .show(ui, |ui| {
            ui.set_width((width - 12.0).max(10.0));
            let wrap = ui.available_width();
            let galley = crate::memofont::layout(ui, &shown, format, wrap, &style, &shown, false);
            let side = crate::memofont::box_side(&style);
            // A label takes its side from the layout it is in.
            let label = ui
                .with_layout(egui::Layout::top_down(side.x()), |ui| {
                    ui.add(egui::Label::new(galley.clone()))
                })
                .inner;
            if style.bold {
                let at = side.pos_in_rect(&label.rect);
                crate::memofont::paint_bold(ui.painter(), at, galley, px);
            }
        })
        .response;
    let rect = note.rect;
    let note = note.on_hover_cursor(egui::CursorIcon::Text);
    if cut {
        note.on_hover_text(format!("{}\n\n{tip}", memo.trim()));
    } else {
        note.on_hover_text(tip);
    }
    rect
}

/// egui clips a side panel to the dragged width, but lays the canvas out after the panel's full
/// content. When content can't shrink that far (or, while shrinking fast, is still a frame
/// behind), the strip between the two is painted by nothing and shows the window's near-black
/// clear color. Fill that strip. Nothing is remembered: egui fits the panel to its content once
/// the drag ends, and a remembered minimum only ever grew (a one-frame overflow while shrinking
/// raised it, and the panel then could no longer be made narrower).
pub(crate) fn patch_panel_overflow(
    ctx: &egui::Context,
    clip: Option<egui::Rect>,
    full: egui::Rect,
    frame: egui::Frame,
) {
    let (fill, edge, stroke) = (frame.fill, frame.stroke.color, frame.stroke.width);
    let Some(clip) = clip else {
        return;
    };
    let gap = egui::Rect::from_x_y_ranges(full.left()..=clip.left(), full.y_range());
    let edge_x = full.left() + 0.5;
    if gap.width() < 0.5 {
        return;
    }
    let painter = ctx.layer_painter(egui::LayerId::background());
    painter.rect_filled(gap, 0.0, fill);
    painter.vline(edge_x, full.y_range(), egui::Stroke::new(stroke, edge));
}

/// The left menu's panel id and the widths it can be dragged to. egui 0.37 no longer adds the
/// frame's border to the minimum (0.36 did, giving 190 from 188), so the range says 190 itself.
pub(crate) const MENU_PANEL_ID: &str = "tool_menu";
pub(crate) const RESULTS_PANEL_ID: &str = "results_panel";
pub(crate) const RESULTS_WIDTH: std::ops::RangeInclusive<f32> = 240.0..=460.0;
/// A node card at full size, plus the panel's own margins.
/// The id egui gives a panel shown on the window's root `Ui` (its scope, salted with the
/// panel's name): where the panel keeps its size between frames.
pub(crate) fn panel_id(ctx: &egui::Context, salt: &str) -> Id {
    ctx.viewport_id().root_ui_id().with(salt)
}

pub(crate) const RESULTS_START_WIDTH: f32 = 360.0;

pub(crate) fn results_grip_id() -> Id {
    Id::unique("results-edge-grip")
}
pub(crate) const MENU_WIDTH: std::ops::RangeInclusive<f32> = MENU_NARROWEST..=340.0;
pub(crate) const MENU_NARROWEST: f32 = 180.0;

/// Half the width of a panel's resize edge: egui's 3 px and the 2 px its hit test used to lend
/// the top layer. egui 0.37 gives a press to the card under the pointer instead, so a card
/// lying across the edge took a grab 4 px off the line.
fn edge_grip_half(ctx: &egui::Context) -> f32 {
    ctx.global_style().interaction.resize_grab_radius_side + 2.0
}

pub(crate) fn menu_grip_id() -> Id {
    Id::unique("menu-edge-grip")
}

/// Cards outside `moving` that overlap one of its cards (canvas rects). One pass with a set
/// and a bounding-box test: looking each moving card up in the list for every other card
/// took (n-k)*k*n steps, seconds on 5,000 cards with 1,000 selected.
pub(crate) fn overlapping_neighbours(rects: &[(usize, [f32; 4])], moving: &[usize]) -> Vec<usize> {
    let moving_set: std::collections::HashSet<usize> = moving.iter().copied().collect();
    let moving_rects: Vec<[f32; 4]> = rects
        .iter()
        .filter(|(id, _)| moving_set.contains(id))
        .map(|(_, r)| *r)
        .collect();
    let Some(bbox) = moving_rects.iter().copied().reduce(|a, b| {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    }) else {
        return Vec::new();
    };
    rects
        .iter()
        .filter(|(id, _)| !moving_set.contains(id))
        .filter(|(_, r)| rects_overlap(bbox, *r, 0.0))
        .filter(|(_, r)| moving_rects.iter().any(|m| rects_overlap(*m, *r, 0.0)))
        .map(|(id, _)| *id)
        .collect()
}

/// The step every card of a moving selection takes: `step` cut back on each axis to what
/// the most constrained card allows (`allowed` gives one card's clamped step). Clamped one
/// by one at a wall or the panel edge, the cards stopped at different places and the
/// selection lost its shape.
pub(crate) fn common_step(step: [f32; 2], allowed: impl Iterator<Item = [f32; 2]>) -> [f32; 2] {
    let mut out = step;
    for d in allowed {
        for a in 0..2 {
            out[a] = if step[a] >= 0.0 {
                out[a].min(d[a]).max(0.0)
            } else {
                out[a].max(d[a]).min(0.0)
            };
        }
    }
    out
}

/// The title bar's hover fill and the title's color (None: the theme's) on a card. On a
/// card color of its own the fill is that color shifted a little toward its ink: the
/// theme's light hover fill under a white title on a dark card read about 1.1:1. An OFF
/// card's dimmed title is made to read on the card's color, not only the theme's panels.
pub(crate) fn title_bar_colors(
    card_bg: Option<Color32>,
    card_ink: Option<Color32>,
    theme_soft: Color32,
    hot: bool,
    enabled: bool,
) -> (Color32, Option<Color32>) {
    let Some(bg) = card_bg else {
        let title = (!enabled).then(|| legible(INK_SUB));
        return (theme_soft, title);
    };
    let ink = card_ink.unwrap_or_else(|| on_fill(bg));
    let fill = crate::theme::mix(bg, ink, 0.12);
    let under = if hot { fill } else { bg };
    let title = reads_on(if enabled { ink } else { INK_SUB }, under);
    (fill, Some(title))
}

/// `pref` moved toward black or white, whichever stands out more on `under`, until it reads
/// (4.5:1). Always reachable: on any color one of the two gives at least 4.58:1 (white alone
/// gave 4.4:1 on a mid grey).
fn reads_on(pref: Color32, under: Color32) -> Color32 {
    let extreme = if contrast(Color32::WHITE, under) >= contrast(Color32::BLACK, under) {
        Color32::WHITE
    } else {
        Color32::BLACK
    };
    let mut t = 0.0_f32;
    loop {
        let c = crate::theme::mix(pref, extreme, t);
        if t >= 1.0 || contrast(c, under) >= 4.5 {
            return c;
        }
        t = (t + 0.05).min(1.0);
    }
}

/// All results joined (`combined_or_hint`), rebuilt only when an output changed: the
/// combined windows joined every output again on every frame.
pub(crate) fn cached_combined(
    ctx: &egui::Context,
    nodes: &[crate::node::PromptNode],
    lang: Lang,
) -> std::sync::Arc<String> {
    let key = (crate::node::outputs_signature(nodes), lang);
    let id = Id::unique("combined-results-cache");
    if let Some((k, text)) = ctx.data(|d| d.get_temp::<((u64, Lang), std::sync::Arc<String>)>(id))
        && k == key
    {
        return text;
    }
    let text = std::sync::Arc::new(crate::node::combined_or_hint(nodes, lang));
    ctx.data_mut(|d| d.insert_temp(id, (key, text.clone())));
    text
}

/// `text` as an output window shows it: at most `WINDOW_CHARS` of it, from its end when
/// `from_end` (a live view following new text), with a note when something was left out.
pub(crate) fn window_cut(lang: Lang, text: &str, from_end: bool) -> (&str, Option<String>) {
    let max = crate::node::WINDOW_CHARS;
    let (shown, cut) = if from_end {
        crate::node::tail(text, max)
    } else {
        crate::node::head(text, max)
    };
    let note = cut.then(|| {
        let key = if from_end {
            "(마지막 {n}자만 보입니다 — 전체는 복사하세요)"
        } else {
            "(처음 {n}자만 보입니다 — 전체는 복사하세요)"
        };
        t(lang, key).replace("{n}", &max.to_string())
    });
    (shown, note)
}

/// Where the canvas tips end on screen (frame memory, set while they show).
pub(crate) fn canvas_tips_bottom_id() -> Id {
    Id::unique("canvas-tips-bottom")
}

impl App {
    /// Applies a drag of the results panel's edge before the panel is laid out.
    pub(crate) fn drag_results_edge(&self, ctx: &egui::Context) {
        let Some(grip) = ctx.read_response(results_grip_id()) else {
            return;
        };
        if !grip.left_dragged() {
            return;
        }
        let Some(pointer) = grip.interact_pointer_pos() else {
            return;
        };
        let id = panel_id(ctx, RESULTS_PANEL_ID);
        let Some(mut state) = egui::containers::panel::PanelState::load(ctx, id) else {
            return;
        };
        state.outer_rect.min.x = pointer.x.min(state.outer_rect.max.x);
        ctx.data_mut(|d| d.insert_persisted(id, state));
    }

    /// The results panel's resize edge, above the cards like the menu's.
    pub(crate) fn results_edge_grip(&self, ctx: &egui::Context, panel: egui::Rect) {
        if self.modal_open() {
            return;
        }
        let radius = edge_grip_half(ctx);
        let edge = panel.left();
        let area = egui::Area::new(Id::unique("results-edge"))
            .order(egui::Order::Middle)
            .fixed_pos(egui::pos2(edge - radius, panel.top()))
            .constrain(false)
            .show(ctx, |ui| {
                let rect = egui::Rect::from_min_size(
                    ui.max_rect().min,
                    egui::vec2(radius * 2.0, panel.height()),
                );
                ui.expand_to_include_rect(rect);
                let grip = ui.interact(rect, results_grip_id(), Sense::drag());
                if grip.hovered() || grip.left_dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                    let widgets = &ui.visuals().widgets;
                    let stroke = if grip.left_dragged() {
                        widgets.active.fg_stroke
                    } else {
                        widgets.hovered.fg_stroke
                    };
                    ui.painter().vline(edge + 0.5, panel.y_range(), stroke);
                }
            });
        ctx.move_to_top(area.response.layer_id);
    }

    /// Applies a drag of the menu's edge before the panel is laid out, so it does not lag.
    pub(crate) fn drag_menu_edge(&self, ctx: &egui::Context) {
        let Some(grip) = ctx.read_response(menu_grip_id()) else {
            return;
        };
        if !grip.left_dragged() {
            return;
        }
        let Some(pointer) = grip.interact_pointer_pos() else {
            return;
        };
        let id = panel_id(ctx, MENU_PANEL_ID);
        let Some(mut state) = egui::containers::panel::PanelState::load(ctx, id) else {
            return;
        };
        state.outer_rect.max.x =
            state.outer_rect.min.x + (pointer.x - state.outer_rect.min.x).max(0.0);
        ctx.data_mut(|d| d.insert_persisted(id, state));
    }

    /// The menu's resize edge. Cards are areas above the panels, and egui gives a press to the
    /// top layer's nearest widget, so the panel's own edge lost to any card lying across it.
    /// This one is kept above the cards. Dialogs cover it, so none is offered behind them.
    pub(crate) fn menu_edge_grip(&self, ctx: &egui::Context, panel: egui::Rect) {
        if self.modal_open() {
            return;
        }
        let radius = edge_grip_half(ctx);
        let edge = panel.right();
        let area = egui::Area::new(Id::unique("menu-edge"))
            .order(egui::Order::Middle)
            .fixed_pos(egui::pos2(edge - radius, panel.top()))
            .constrain(false)
            .show(ctx, |ui| {
                let rect = egui::Rect::from_min_size(
                    ui.max_rect().min,
                    egui::vec2(radius * 2.0, panel.height()),
                );
                ui.expand_to_include_rect(rect);
                let grip = ui.interact(rect, menu_grip_id(), Sense::drag());
                if grip.hovered() || grip.left_dragged() {
                    let width = panel.width();
                    ui.ctx().set_cursor_icon(if width <= MENU_NARROWEST + 0.5 {
                        egui::CursorIcon::ResizeEast
                    } else if width >= MENU_WIDTH.end() - 0.5 {
                        egui::CursorIcon::ResizeWest
                    } else {
                        egui::CursorIcon::ResizeHorizontal
                    });
                    let widgets = &ui.visuals().widgets;
                    let stroke = if grip.left_dragged() {
                        widgets.active.fg_stroke
                    } else {
                        widgets.hovered.fg_stroke
                    };
                    ui.painter().vline(edge - 0.5, panel.y_range(), stroke);
                }
            });
        ctx.move_to_top(area.response.layer_id);
    }

    /// "Run all" schedule: status line, quick presets, repeat with weekdays / every N days /
    /// interval, and stop conditions (run count, end date), with the next runs listed.
    pub(crate) fn batch_schedule_ui(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        let now = chrono::Local::now();
        let mut changed = false;
        let pal = palette(self.config.theme);
        // One row: the schedule's state (the next run and how long to it), which opens the
        // editor under it.
        self.missed_row(ui, &pal);
        let sched = &self.config.schedule;
        let state = match (sched.enabled, sched.next_due(now)) {
            (true, Some(due)) => t(lang, "다음 {at} · {left}")
                .replace("{at}", &short_when(due, lang))
                .replace("{left}", &until_text(due, now, lang)),
            (true, None) => idle_text(sched.idle_reason(now), lang).to_string(),
            (false, _) => t(lang, "예약 꺼짐").to_string(),
        };
        let fold = if self.sched_open { "−" } else { "›" };
        if crate::gui::MenuRow::new(crate::gui::Icon::Clock, &state)
            .value(fold)
            .tip(t(
                lang,
                "전체 실행을 정한 시각·요일·간격에 자동으로 시작합니다",
            ))
            .open(self.sched_open)
            .show(ui, &pal)
            .clicked()
        {
            self.sched_open = !self.sched_open;
        }
        if !self.sched_open {
            return;
        }
        hud_card_frame(pal.window, pal.faint).show(ui, |ui| {
            let sched = &mut self.config.schedule;
            if ui
                .checkbox(&mut sched.enabled, t(lang, "예약 켜기"))
                .changed()
            {
                changed = true;
            }
            ui.label(subtle(t(lang, "빠른 예약:")));
            ui.horizontal_wrapped(|ui| {
                let presets: [(&str, i64); 3] =
                    [("10분 후", 10), ("30분 후", 30), ("1시간 후", 60)];
                for (key, mins) in presets {
                    if ui.small_button(t(lang, key)).clicked() {
                        set_once_at(sched, now + chrono::TimeDelta::minutes(mins));
                        changed = true;
                    }
                }
                if ui.small_button(t(lang, "내일 이 시각")).clicked() {
                    set_once_at(sched, now + chrono::TimeDelta::days(1));
                    changed = true;
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(t(lang, "날짜:"));
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut sched.date)
                            .desired_width(92.0)
                            .hint_text(t(lang, "YYYY-MM-DD")),
                    )
                    .changed();
                ui.label(t(lang, "시간:"));
                // While typing "10:30", "10:3" is a valid earlier time; any edit re-arms, so a
                // time already past counts as missed, not due.
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut sched.time)
                            .desired_width(52.0)
                            .hint_text(t(lang, "HH:MM")),
                    )
                    .changed();
            });
            ui.label(subtle(t(lang, "날짜를 비우면 오늘로 봅니다")));
            ui.horizontal(|ui| {
                ui.label(t(lang, "반복:"));
                let before = sched.repeat;
                // What is left of this row (`available_width` in a wrapping row is the whole
                // row), less the button's padding, which `width` leaves out.
                let room = ui.max_rect().right()
                    - ui.cursor().left()
                    - ui.spacing().button_padding.x * 2.0;
                egui::ComboBox::from_id_salt("sched-repeat")
                    .selected_text(t(lang, sched.repeat.label()))
                    .width(room.min(100.0))
                    .wrap_mode(egui::TextWrapMode::Truncate)
                    .show_ui(ui, |ui| {
                        for r in SchedRepeat::ALL {
                            ui.selectable_value(&mut sched.repeat, r, t(lang, r.label()));
                        }
                    });
                if sched.repeat != before {
                    changed = true;
                }
            });
            match sched.repeat {
                SchedRepeat::EveryDays => {
                    ui.horizontal_wrapped(|ui| {
                        let mut n = sched.every_days.max(1);
                        if ui
                            .add(egui::DragValue::new(&mut n).range(1.0..=365.0))
                            .changed()
                        {
                            sched.every_days = n.clamp(1, 365);
                            changed = true;
                        }
                        ui.label(t(lang, "일마다 (시작 날짜부터)"));
                    });
                }
                SchedRepeat::Interval => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t(lang, "간격:"));
                        let mut hours = sched.interval_hours;
                        if ui
                            .add(egui::DragValue::new(&mut hours).range(0.0..=72.0))
                            .changed()
                        {
                            sched.interval_hours = hours.min(72);
                            changed = true;
                        }
                        ui.label(t(lang, "시간"));
                        let mut mins = sched.interval_mins;
                        if ui
                            .add(egui::DragValue::new(&mut mins).range(0.0..=59.0))
                            .changed()
                        {
                            sched.interval_mins = mins.min(59);
                            changed = true;
                        }
                        ui.label(t(lang, "분"));
                        if sched.interval_hours == 0 && sched.interval_mins == 0 {
                            ui.label(
                                egui::RichText::new(t(lang, "간격이 0이면 실행되지 않습니다"))
                                    .color(warn_ink(ui)),
                            );
                        }
                    });
                }
                _ => {}
            }
            if sched.repeat.uses_weekdays() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(t(lang, "요일:"));
                    for (i, day) in WEEKDAY_LABELS.iter().enumerate() {
                        let on = sched.weekday_on(i);
                        if ui.selectable_label(on, t(lang, day)).clicked() {
                            sched.set_weekday(i, !on);
                            changed = true;
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    // Common picks in one click.
                    for (key, mask) in [("매일", 0u8), ("평일", 0b110_0000), ("주말", 0b001_1111)]
                    {
                        if ui.small_button(t(lang, key)).clicked() {
                            sched.skip_days = mask;
                            changed = true;
                        }
                    }
                });
            }
            egui::CollapsingHeader::new(t(lang, "고급: 종료 조건"))
                .id_salt("sched-advanced")
                .default_open(sched.max_runs > 0 || !sched.end_date.trim().is_empty())
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t(lang, "최대 횟수:"));
                        let mut max = sched.max_runs;
                        if ui
                            .add(egui::DragValue::new(&mut max).range(0.0..=9999.0))
                            .changed()
                        {
                            sched.max_runs = max.min(9999);
                            changed = true;
                        }
                        ui.label(subtle(if sched.max_runs == 0 {
                            t(lang, "0 = 무제한").to_string()
                        } else {
                            t(lang, "{done}/{max}회 실행함")
                                .replace("{done}", &sched.runs_done.to_string())
                                .replace("{max}", &sched.max_runs.to_string())
                        }));
                    });
                    ui.horizontal(|ui| {
                        ui.label(t(lang, "종료 날짜:"));
                        changed |= ui
                            .add(
                                egui::TextEdit::singleline(&mut sched.end_date)
                                    .desired_width(92.0)
                                    .hint_text(t(lang, "YYYY-MM-DD")),
                            )
                            .changed();
                    });
                    if sched.end_date_invalid() {
                        ui.label(
                            egui::RichText::new(t(
                                lang,
                                "날짜를 읽을 수 없어 실행하지 않습니다 (YYYY-MM-DD)",
                            ))
                            .color(warn_ink(ui)),
                        );
                    }
                    ui.label(subtle(t(lang, "비우면 끝없이 반복합니다")));
                    changed |= ui
                        .checkbox(
                            &mut sched.offpeak_only,
                            t(lang, "DeepSeek 할인 시간에만 실행"),
                        )
                        .on_hover_text(t(
                            lang,
                            "평일 10–13시·15–19시(한국 시간) 피크를 피해 반값 시간으로 미룹니다. 중국 공휴일은 반영하지 않습니다",
                        ))
                        .changed();
                });
            if sched.enabled {
                let next = sched.upcoming(now, 3);
                if next.is_empty() {
                    ui.label(subtle(idle_text(sched.idle_reason(now), lang)));
                } else {
                    ui.label(t(lang, "다음 실행 예정:"));
                    for due in next {
                        ui.label(format!(
                            "· {}  ({})",
                            short_when(due, lang),
                            until_text(due, now, lang)
                        ));
                    }
                }
            }
        });
        if changed {
            // Any edit is a new schedule: forget run history and re-arm from now.
            self.config.schedule.reset();
            self.mark_dirty();
        }
    }

    /// Group frames: tinted area, title bar (drag = move with its cards, double-click =
    /// rename, right-click = menu) and a resize corner.
    fn render_groups(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        // Last frame's bars never outlive their groups.
        self.group_bars.clear();
        if self.groups.is_empty() {
            return;
        }
        let z = self.zoom.max(crate::zoom::MIN_ZOOM);
        let canvas = self.canvas;
        let to_screen = |r: [f32; 4]| {
            egui::Rect::from_min_max(
                egui::pos2(canvas[0] + r[0] * z, canvas[1] + r[1] * z),
                egui::pos2(canvas[0] + r[2] * z, canvas[1] + r[3] * z),
            )
        };
        let title_h = (28.0 * z.clamp(crate::node::LAYOUT_ZOOM_FLOOR, 1.5)).max(14.0);
        // Zoomed out, the group's name is what one reads the canvas by, and the margin above
        // its first cards is a few pixels: the cards covered the bar and cut the name in half.
        // There it is a tab above the frame, at a size that stays readable.
        let overview = z < crate::node::LAYOUT_ZOOM_FLOOR;
        let tab_h = 22.0_f32;
        let bar_of = move |r: egui::Rect| {
            if overview {
                egui::Rect::from_min_size(
                    egui::pos2(r.min.x, r.min.y - tab_h),
                    egui::vec2(r.width(), tab_h),
                )
            } else {
                egui::Rect::from_min_size(r.min, egui::vec2(r.width(), title_h))
            }
        };
        let title_size = if overview {
            13.0
        } else {
            (title_h * 0.5).clamp(9.0, 16.0)
        };
        let mut bars: Vec<GroupBar> = Vec::new();
        let mut gesture_undo = false;
        let mut moves: Vec<(usize, egui::Vec2)> = Vec::new();
        let mut resizes: Vec<(usize, egui::Vec2)> = Vec::new();
        let mut menu: Option<(usize, GroupAction)> = None;
        let hit = self.canvas_hit_clip(ui.ctx(), ui.clip_rect());
        // Read on the person's own canvas color, not only on the theme's.
        let title_ink = {
            let bg = crate::gradient::under_words(self.config.theme, self.config.canvas_bg);
            let strong = ui.visuals().strong_text_color();
            if contrast(strong, bg) < 4.5 {
                on_fill(bg)
            } else {
                strong
            }
        };
        for g in &self.groups {
            let r = to_screen(g.rect);
            if !ui.clip_rect().intersects(r) {
                continue;
            }
            let [cr, cg, cb] = g.color;
            let col = Color32::from_rgb(cr, cg, cb);
            let p = ui.painter();
            p.rect_filled(
                r,
                egui::CornerRadius::same(10),
                Color32::from_rgba_unmultiplied(cr, cg, cb, 22),
            );
            p.rect_stroke(
                r,
                egui::CornerRadius::same(10),
                egui::Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(cr, cg, cb, 150)),
                egui::StrokeKind::Inside,
            );
            let bar = bar_of(r);
            let mut paint = GroupBar {
                bar,
                fill: Color32::from_rgba_unmultiplied(cr, cg, cb, if overview { 110 } else { 60 }),
                title: None,
            };
            if self.group_edit != Some(g.id) {
                // One line, ended with "…" when it does not fit.
                let mut job = egui::text::LayoutJob::simple_singleline(
                    g.title.clone(),
                    egui::FontId::proportional(title_size),
                    title_ink,
                );
                job.wrap.max_width = (bar.width() - 20.0).max(8.0);
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                job.wrap.overflow_character = Some('…');
                let galley = p.layout_job(job);
                let y = bar.center().y - galley.size().y / 2.0;
                paint.title = Some((galley, egui::pos2(bar.min.x + 10.0, y), title_ink));
                bars.push(paint);
            } else {
                // Being renamed: under its edit box, which a later fill would cover.
                p.rect_filled(
                    bar,
                    egui::CornerRadius {
                        nw: 10,
                        ne: 10,
                        sw: 0,
                        se: 0,
                    },
                    paint.fill,
                );
            }
            let bar_resp = ui
                .interact(
                    bar.intersect(hit),
                    Id::unique(("group-bar", g.id)),
                    Sense::click_and_drag(),
                )
                .on_hover_text(t(
                    lang,
                    "드래그: 그룹과 안의 노드 이동 · 더블클릭: 이름 바꾸기 · 우클릭: 메뉴",
                ));
            if bar_resp.left_drag_started() {
                gesture_undo = true;
                let members = self.group_members(g.id);
                let notes = self.group_notes(g.id);
                let nested: Vec<usize> = self
                    .groups
                    .iter()
                    .filter(|o| o.id != g.id && rect_inside(o.rect, g.rect))
                    .map(|o| o.id)
                    .collect();
                ui.ctx().data_mut(|d| {
                    d.insert_temp(Id::unique(("group-members", g.id)), members);
                    d.insert_temp(Id::unique(("group-notes", g.id)), notes);
                    d.insert_temp(Id::unique(("group-nested", g.id)), nested);
                });
            }
            if bar_resp.left_dragged() && self.linking.is_none() {
                moves.push((g.id, bar_resp.drag_delta()));
            }
            if bar_resp.double_clicked() {
                menu = Some((g.id, GroupAction::Rename));
            }
            if !self.right_click_spent {
                bar_resp.context_menu(|ui| {
                    if ui.button(t(lang, "이름 바꾸기")).clicked() {
                        menu = Some((g.id, GroupAction::Rename));
                        ui.close();
                    }
                    ui.horizontal(|ui| {
                        ui.label(t(lang, "색:"));
                        for c in crate::node::GROUP_COLORS {
                            let (sw, resp) =
                                ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::click());
                            ui.painter().circle_filled(
                                sw.center(),
                                7.0,
                                Color32::from_rgb(c[0], c[1], c[2]),
                            );
                            if resp.clicked() {
                                menu = Some((g.id, GroupAction::Color(c)));
                                ui.close();
                            }
                        }
                    });
                    if ui.button(t(lang, "안의 노드 선택")).clicked() {
                        menu = Some((g.id, GroupAction::Select));
                        ui.close();
                    }
                    if ui.button(t(lang, "안의 노드 실행")).clicked() {
                        menu = Some((g.id, GroupAction::Run));
                        ui.close();
                    }
                    if ui.button(t(lang, "그룹 해제")).clicked() {
                        menu = Some((g.id, GroupAction::Remove));
                        ui.close();
                    }
                });
            }
            // Resize corner (bottom-right). Never bigger than the space under the title bar:
            // zoomed out, a fixed 16 px covered the bar and took the drags that move the group.
            let side = 16.0_f32.min(r.width() / 3.0).min(r.height() - title_h);
            if side < 6.0 {
                continue;
            }
            let grip = egui::Rect::from_min_max(r.max - egui::vec2(side, side), r.max);
            let grip_resp = ui.interact(
                grip.intersect(hit),
                Id::unique(("group-grip", g.id)),
                Sense::drag(),
            );
            if grip_resp.hovered() || grip_resp.left_dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
            }
            if grip_resp.left_drag_started() {
                gesture_undo = true;
            }
            if grip_resp.left_dragged() {
                resizes.push((g.id, grip_resp.drag_delta()));
            }
            ui.painter().line_segment(
                [
                    grip.right_top() + egui::vec2(-3.0, 6.0),
                    grip.left_bottom() + egui::vec2(6.0, -3.0),
                ],
                egui::Stroke::new(1.5_f32, col),
            );
        }
        self.group_bars = bars;
        // Inline title editor.
        if let Some(gid) = self.group_edit {
            if let Some(idx) = self.groups.iter().position(|g| g.id == gid) {
                let r = to_screen(self.groups[idx].rect);
                let tab = bar_of(r);
                let bar = egui::Rect::from_min_size(
                    tab.min + egui::vec2(6.0, 2.0),
                    egui::vec2((r.width() - 12.0).max(60.0), tab.height() - 4.0),
                );
                let edit = ui.put(
                    bar,
                    egui::TextEdit::singleline(&mut self.groups[idx].title)
                        .id(Id::unique(("group-title-edit", gid))),
                );
                if !edit.has_focus() && !edit.lost_focus() {
                    edit.request_focus();
                }
                self.settle_text_undo(edit.gained_focus(), edit.changed());
                if edit.changed() {
                    self.dirty = true;
                }
                if edit.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    self.group_edit = None;
                }
            } else {
                self.group_edit = None;
            }
        }
        if gesture_undo {
            self.push_undo_gesture();
        }
        let board = self.config.board_limit();
        for (gid, d) in moves {
            let mut step = [d.x / z, d.y / z];
            let members: Vec<usize> = ui
                .ctx()
                .data(|m| m.get_temp(Id::unique(("group-members", gid))))
                .unwrap_or_default();
            let nested: Vec<usize> = ui
                .ctx()
                .data(|m| m.get_temp(Id::unique(("group-nested", gid))))
                .unwrap_or_default();
            // The frame stops at the map's edge, and everything in it stops with it.
            if let Some(g) = self.groups.iter().find(|g| g.id == gid) {
                let old = [g.rect[0], g.rect[1]];
                let size = [g.rect[2] - g.rect[0], g.rect[3] - g.rect[1]];
                let new = clamp_board_step(old, [old[0] + step[0], old[1] + step[1]], size, board);
                step = [new[0] - old[0], new[1] - old[1]];
            }
            for g in self
                .groups
                .iter_mut()
                .filter(|g| g.id == gid || nested.contains(&g.id))
            {
                g.rect = [
                    g.rect[0] + step[0],
                    g.rect[1] + step[1],
                    g.rect[2] + step[0],
                    g.rect[3] + step[1],
                ];
            }
            for n in self.nodes.iter_mut().filter(|n| members.contains(&n.id)) {
                n.pos[0] += step[0];
                n.pos[1] += step[1];
            }
            let notes: Vec<usize> = ui
                .ctx()
                .data(|m| m.get_temp(Id::unique(("group-notes", gid))))
                .unwrap_or_default();
            for n in self.notes.iter_mut().filter(|n| notes.contains(&n.id)) {
                n.pos[0] += step[0];
                n.pos[1] += step[1];
            }
            self.dirty = true;
        }
        for (gid, d) in resizes {
            if let Some(g) = self.groups.iter_mut().find(|g| g.id == gid) {
                g.rect[2] = grown_edge(g.rect[2], d.x / z, g.rect[0] + 160.0, board.map(|b| b[0]));
                g.rect[3] = grown_edge(g.rect[3], d.y / z, g.rect[1] + 100.0, board.map(|b| b[1]));
            }
            self.dirty = true;
        }
        if let Some((gid, action)) = menu {
            match action {
                GroupAction::Rename => self.group_edit = Some(gid),
                GroupAction::Color(c) => {
                    self.push_undo();
                    if let Some(g) = self.groups.iter_mut().find(|g| g.id == gid) {
                        g.color = c;
                    }
                    self.mark_dirty();
                }
                GroupAction::Select => {
                    self.selected = self.group_members(gid).into_iter().collect();
                }
                GroupAction::Run => {
                    self.selected = self.group_members(gid).into_iter().collect();
                    self.run_selected();
                }
                GroupAction::Remove => {
                    self.push_undo();
                    self.groups.retain(|g| g.id != gid);
                    self.status =
                        t(lang, "그룹을 해제했습니다. 노드는 그대로 남습니다.").to_string();
                    self.mark_dirty();
                }
            }
        }
    }

    /// Sticky notes: header strip (drag = move, right click = color, duplicate, copy,
    /// delete), editable text, resize corner. Above the canvas, under the cards.
    /// The notes on the canvas. `lens_only`: only the note in the lens (`note_on_screen`),
    /// drawn after the tiles (`render_note_lens`); else every other note.
    fn render_notes(&mut self, ui: &mut egui::Ui, lens_only: bool) {
        if !lens_only {
            self.note_zones.clear();
            self.note_lens = self.find_note_lens(ui.ctx());
        }
        // A new note may reuse the id of a deleted one: its text history must not come back.
        for id in std::mem::take(&mut self.note_forget) {
            ui.ctx().data_mut(|d| {
                d.remove::<egui::text_edit::TextEditState>(Id::unique(("note-text", id)))
            });
        }
        // The words of notes taken away are not kept.
        if self.note_md.len() > self.notes.len() {
            let there: std::collections::HashSet<usize> = self.notes.iter().map(|n| n.id).collect();
            self.note_md.retain(|id, _| there.contains(id));
        }
        if self.notes.is_empty() {
            return;
        }
        let lens_idx = self
            .note_lens
            .and_then(|id| self.notes.iter().position(|n| n.id == id));
        if lens_only && lens_idx.is_none() {
            return;
        }
        enum NoteAct {
            Color(usize, [u8; 3]),
            Duplicate(usize),
            Copy(usize),
            Delete(usize),
            Format(usize),
            /// Text and memos: the side their lines sit on.
            Align(usize, crate::node::TextAlign),
            /// Text and memos: shown as Markdown, or as typed.
            Markdown(usize, bool),
            /// A box in a note's words is ticked (where it is in the text).
            Tick(usize, usize),
            /// A picture note: pick another picture.
            Replace(usize),
            /// A picture note: its picture's shape again (the picture's pixels).
            Fit(usize, [usize; 2]),
            /// A table note's menu, by the cell it was opened on (None: its header's).
            Table(usize, TablePick, Option<[usize; 2]>),
        }
        // A table menu's picks: the ones every note has go the usual way.
        let table_act = |id: usize, pick: TablePick, cell: Option<[usize; 2]>| match pick {
            TablePick::Format => NoteAct::Format(id),
            TablePick::Duplicate => NoteAct::Duplicate(id),
            TablePick::Delete => NoteAct::Delete(id),
            other => NoteAct::Table(id, other, cell),
        };
        let bare = crate::gradient::under_words(self.config.theme, self.config.canvas_bg);
        let text_ink = ui.visuals().strong_text_color();
        let lang = self.config.lang;
        let z = self.zoom.max(crate::zoom::MIN_ZOOM);
        let clip = ui.clip_rect();
        let hit = self.canvas_hit_clip(ui.ctx(), clip);
        let mut undo = false;
        let mut moves: Vec<(usize, egui::Vec2)> = Vec::new();
        // New sizes (canvas units), tracked from where the drag started.
        let mut resizes: Vec<(usize, [f32; 2])> = Vec::new();
        let mut acts: Vec<NoteAct> = Vec::new();
        // The note picked as a whole this frame. A drag picks it too, but not while words
        // are typed: those go on.
        let mut pick: Option<usize> = None;
        let typing = crate::app::text_focused(ui.ctx());
        let order: Vec<usize> = if lens_only {
            lens_idx.into_iter().collect()
        } else {
            (0..self.notes.len())
                .filter(|&i| Some(i) != lens_idx)
                .collect()
        };
        for idx in order {
            let lensed = Some(idx) == lens_idx;
            let (id, size, color, image) = {
                let n = &self.notes[idx];
                (n.id, n.size, n.color, n.image.clone())
            };
            // The zoom this note is drawn at: the view's, or the lens's.
            let (z, r) = self.note_on_screen(&self.notes[idx]);
            let ui_z = z.clamp(crate::node::LAYOUT_ZOOM_FLOOR, 2.5);
            let is_image = image.is_some();
            let (is_table, is_text) = (self.notes[idx].is_table(), self.notes[idx].is_text_box());
            let table = self.notes[idx].table.clone().filter(|_| is_table);
            // Worked out while its menu is open: every table's was, every frame.
            let picked_in = self.table_sel;
            let worked_in = is_table.then(|| self.table_worked_in(id)).flatten();
            let one_title = is_table.then(|| self.one_selected_title()).flatten();
            let table_info = move || {
                let t = table.as_ref()?;
                // From the header: the cells picked or the one typed in, else the last cell.
                let cell = worked_in.map_or(
                    [t.rows.len().saturating_sub(1), t.cols().saturating_sub(1)],
                    |(_, first)| first,
                );
                let picked = picked_in.filter(|s| s.id == id).map(|s| t.span(s.a, s.b));
                Some(TableMenuInfo::of(t, cell, picked, one_title.clone()))
            };
            if !clip.intersects(r) {
                // Cells picked in a table that went off the screen are let go: Delete and
                // letters meant for what is on it went into them (12-22, L6).
                if self.table_sel.is_some_and(|s| s.id == id) {
                    self.table_sel = None;
                }
                // So is the note itself: Delete takes out only what is in sight.
                if self.note_sel == Some(id) {
                    self.drop_note_sel();
                }
                continue;
            }
            // A text box shows its frame and handle only while it is pointed at, typed in or
            // dragged: the rest of the time it is words on the canvas.
            let text_hot = is_text && {
                let ctx = ui.ctx();
                ctx.memory(|m| m.has_focus(Id::unique(("note-text", id))))
                    || ctx.is_being_dragged(Id::unique(("note-head", id)))
                    || ctx.is_being_dragged(Id::unique(("note-grip", id)))
                    || ctx
                        .pointer_hover_pos()
                        .is_some_and(|p| r.contains(p) && hit.contains(p))
            };
            let (fill, edge) = if is_text {
                (bare, Color32::from_rgba_unmultiplied(128, 128, 128, 110))
            } else {
                let shade = |v: u8| (v as f32 * 0.82) as u8;
                (
                    Color32::from_rgb(color[0], color[1], color[2]),
                    Color32::from_rgb(shade(color[0]), shade(color[1]), shade(color[2])),
                )
            };
            let p = ui.painter();
            // In the lens a text box is on paper of the canvas's colour: what it covers would
            // show through its words.
            if !is_text || lensed {
                p.rect_filled(
                    r.translate(egui::vec2(2.0, 3.0)),
                    6.0,
                    Color32::from_black_alpha(28),
                );
                p.rect_filled(r, 6.0, fill);
                p.rect_stroke(
                    r,
                    6.0,
                    egui::Stroke::new(1.0_f32, edge),
                    egui::StrokeKind::Inside,
                );
            } else if text_hot {
                p.rect_stroke(
                    r,
                    6.0,
                    egui::Stroke::new(1.0_f32, edge),
                    egui::StrokeKind::Inside,
                );
            }
            let head_h = (18.0 * ui_z).min(r.height() * 0.4).max(4.0);
            let head = egui::Rect::from_min_size(r.min, egui::vec2(r.width(), head_h));
            if !is_text || text_hot {
                p.rect_filled(
                    head,
                    egui::CornerRadius {
                        nw: 6,
                        ne: 6,
                        sw: 0,
                        se: 0,
                    },
                    edge,
                );
            }
            // A picture note moves by its picture too: it has no text to click into.
            let grab = if is_image { r } else { head };
            let head_resp = ui.interact(
                grab.intersect(hit),
                Id::unique(("note-head", id)),
                Sense::click_and_drag(),
            );
            // Over the picture itself the hint would keep covering it.
            let on_head = ui
                .ctx()
                .pointer_hover_pos()
                .is_some_and(|p| head.contains(p));
            let head_resp = if !is_image || on_head {
                head_resp.on_hover_text(t(
                    lang,
                    if is_text {
                        "드래그: 이동 · 우클릭: 서식·복제·삭제"
                    } else if is_table {
                        "드래그: 이동 · 우클릭: 행·열·복사·삭제"
                    } else {
                        "드래그: 이동 · 우클릭: 색·복제·삭제"
                    },
                ))
            } else {
                head_resp
            };
            // The picture, loading in the background (none for a note whose file was not kept).
            let picture = image.as_deref().filter(|p| !p.is_empty()).map(|p| {
                let large = r.width().max(r.height());
                self.note_textures.load_drawn(ui.ctx(), id, p, large)
            });
            let picture_px = match &picture {
                Some(NodeImage::Ready(tex)) => Some(tex.size()),
                _ => None,
            };
            if head_resp.left_dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            } else if head_resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            if head_resp.left_drag_started() {
                undo = true;
            }
            if self.linking.is_none()
                && (head_resp.clicked() || head_resp.left_drag_started() && !typing)
            {
                pick = Some(id);
                // Reached by Tab and picked with Enter: Delete is not for a focused widget.
                head_resp.surrender_focus();
            }
            if head_resp.left_dragged() && self.linking.is_none() {
                moves.push((id, head_resp.drag_delta()));
            }
            let pad = if is_image {
                crate::node::IMAGE_PAD * ui_z
            } else if is_table {
                crate::node::TABLE_PAD * ui_z
            } else {
                6.0 * ui_z
            };
            let body = egui::Rect::from_min_max(
                egui::pos2(r.min.x + pad, head.max.y + pad * 0.5),
                egui::pos2(r.max.x - pad, r.max.y - pad),
            );
            let roomy =
                z >= crate::node::LAYOUT_ZOOM_FLOOR && body.width() > 20.0 && body.height() > 10.0;
            // Words written in Markdown are shown as such until they are typed in (or their
            // format is being set: what is selected is seen).
            let field = Id::unique(("note-text", id));
            let typed_in = self.note_focus == Some(id)
                || self.note_bar == Some(id)
                || self.memo_format == Some(crate::memofont::MemoTarget::Note(id))
                || ui.memory(|m| m.has_focus(field));
            let mut words = None;
            if roomy && !typed_in && self.notes[idx].shows_markdown() {
                let mut shown = self.note_md.remove(&id).unwrap_or_default();
                shown.set(&self.notes[idx].text);
                if shown.is_blank() {
                    self.note_md.insert(id, shown);
                } else {
                    let resp = ui.interact(
                        body.intersect(hit),
                        Id::unique(("note-body", id)),
                        Sense::click_and_drag(),
                    );
                    resp.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Label, true, shown.plain())
                    });
                    words = Some((shown, resp));
                }
            }
            let as_markdown = self.notes[idx].shows_markdown();
            let whole = {
                let style = &self.notes[idx].style;
                style.lines.is_empty().then_some(style.align)
            };
            let align_row = |ui: &mut egui::Ui, acts: &mut Vec<NoteAct>| {
                ui.horizontal(|ui| {
                    let what = t(lang, "정렬");
                    ui.label(what);
                    if let Some(to) = crate::memofont::align_buttons(ui, lang, what, whole, "") {
                        acts.push(NoteAct::Align(id, to));
                        ui.close();
                    }
                });
            };
            let markdown_row = |ui: &mut egui::Ui, acts: &mut Vec<NoteAct>| {
                if menu_check(ui, as_markdown, t(lang, "마크다운으로 보기")) {
                    acts.push(NoteAct::Markdown(id, !as_markdown));
                }
            };
            if !self.right_click_spent {
                // Words shown as Markdown are no text field with a menu of its own.
                let menu_on = match &words {
                    Some((_, resp)) => head_resp.union(resp.clone()),
                    None => head_resp.clone(),
                };
                menu_on.context_menu(|ui| {
                    if is_text {
                        align_row(ui, &mut acts);
                        markdown_row(ui, &mut acts);
                        if menu_item(ui, true, t(lang, "글자 서식"), "") {
                            acts.push(NoteAct::Format(id));
                        }
                        if menu_item(ui, true, t(lang, "텍스트 복제"), "") {
                            acts.push(NoteAct::Duplicate(id));
                        }
                        if menu_item(ui, true, t(lang, "글 복사"), "") {
                            acts.push(NoteAct::Copy(id));
                        }
                        let red = egui::RichText::new(t(lang, "텍스트 삭제"))
                            .color(crate::theme::err_ink());
                        if menu_item(ui, true, red, "") {
                            acts.push(NoteAct::Delete(id));
                        }
                        return;
                    }
                    ui.horizontal(|ui| {
                        ui.label(t(lang, "색:"));
                        let frames = [crate::node::IMAGE_FRAME];
                        let extra: &[[u8; 3]] = if is_image || is_table { &frames } else { &[] };
                        for c in extra.iter().copied().chain(crate::node::NOTE_COLORS) {
                            let (sw, resp) =
                                ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::click());
                            ui.painter()
                                .rect_filled(sw, 3.0, Color32::from_rgb(c[0], c[1], c[2]));
                            ui.painter().rect_stroke(
                                sw,
                                3.0,
                                egui::Stroke::new(if c == color { 2.0_f32 } else { 1.0 }, INK_SUB),
                                egui::StrokeKind::Inside,
                            );
                            if resp.clicked() {
                                acts.push(NoteAct::Color(id, c));
                                ui.close();
                            }
                        }
                    });
                    if let Some(info) = table_info() {
                        if let Some(pick) = table_menu(ui, lang, &info) {
                            acts.push(table_act(id, pick, None));
                        }
                        return;
                    }
                    if is_image {
                        if menu_item(ui, true, t(lang, "이미지 바꾸기"), "") {
                            acts.push(NoteAct::Replace(id));
                        }
                        if menu_item(ui, picture_px.is_some(), t(lang, "원래 비율로"), "")
                            && let Some(px) = picture_px
                        {
                            acts.push(NoteAct::Fit(id, px));
                        }
                        if menu_item(ui, true, t(lang, "이미지 복제"), "") {
                            acts.push(NoteAct::Duplicate(id));
                        }
                        let red = egui::RichText::new(t(lang, "이미지 삭제"))
                            .color(crate::theme::err_ink());
                        if menu_item(ui, true, red, "") {
                            acts.push(NoteAct::Delete(id));
                        }
                        return;
                    }
                    align_row(ui, &mut acts);
                    markdown_row(ui, &mut acts);
                    if menu_item(ui, true, t(lang, "글자 서식"), "") {
                        acts.push(NoteAct::Format(id));
                    }
                    if menu_item(ui, true, t(lang, "메모지 복제"), "") {
                        acts.push(NoteAct::Duplicate(id));
                    }
                    if menu_item(ui, true, t(lang, "글 복사"), "") {
                        acts.push(NoteAct::Copy(id));
                    }
                    let red =
                        egui::RichText::new(t(lang, "메모지 삭제")).color(crate::theme::err_ink());
                    if menu_item(ui, true, red, "") {
                        acts.push(NoteAct::Delete(id));
                    }
                });
            }
            // "Aa" at the header's end opens the text format window.
            if !is_image && !is_text && head.width() >= 40.0 && head_h >= 12.0 {
                let aa = egui::Rect::from_min_max(
                    egui::pos2(head.max.x - head_h * 1.6, head.min.y),
                    head.max,
                );
                let aa_resp = ui
                    .interact(
                        aa.intersect(hit),
                        Id::unique(("note-aa", id)),
                        Sense::click(),
                    )
                    .on_hover_text(t(lang, "글자 서식"));
                if aa_resp.hovered() {
                    ui.painter()
                        .rect_filled(aa, 3.0, Color32::from_black_alpha(30));
                }
                ui.painter().text(
                    aa.center(),
                    egui::Align2::CENTER_CENTER,
                    "Aa",
                    egui::FontId::proportional(head_h * 0.65),
                    INK,
                );
                if aa_resp.clicked() {
                    acts.push(NoteAct::Format(id));
                }
            }
            if is_image {
                if body.width() > 1.0 && body.height() > 1.0 {
                    paint_note_picture(ui, lang, picture.as_ref(), body, clip);
                }
            } else if is_table {
                let out = self.note_table(ui, idx, body, clip, hit, z, fill, edge);
                for (pick, cell) in out.picks {
                    acts.push(table_act(id, pick, cell));
                }
                undo |= out.drag_started;
                if out.drag_started && !typing && self.linking.is_none() {
                    pick = Some(id);
                }
                if let Some(d) = out.drag
                    && self.linking.is_none()
                {
                    moves.push((id, d));
                }
            } else if let Some((mut shown, resp)) = words {
                let mut child = on_paper(ui, body, (!is_text).then_some(fill));
                child.set_clip_rect(body.intersect(clip).intersect(hit));
                let look = self.markdown_look(ui.ctx(), idx, ui_z, text_ink, fill);
                let over = resp.hovered() || resp.clicked();
                let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
                let scroll = egui::ScrollArea::vertical()
                    .id_salt(("note-scroll", id))
                    .auto_shrink([false, false])
                    .max_height(body.height())
                    // A drag moves the note.
                    .scroll_source(egui::scroll_area::ScrollSource {
                        drag: egui::scroll_area::DragScroll::Never,
                        ..Default::default()
                    })
                    .show_viewport(&mut child, |ui, view| {
                        let room = ui.available_width() - 8.0;
                        let look = crate::mdtext::Look {
                            width: room,
                            ..look
                        };
                        let out = shown.show(ui, view, &look, pointer.filter(|_| over));
                        if out.shift != 0.0 {
                            ui.scroll_with_delta_animation(
                                egui::vec2(0.0, -out.shift),
                                egui::style::ScrollAnimation::none(),
                            );
                        }
                        out.spot
                    });
                if scroll.content_size.y > scroll.inner_rect.height() + 0.5 {
                    let r = scroll.inner_rect;
                    self.note_zones.push([r.min.x, r.min.y, r.max.x, r.max.y]);
                }
                let spot = scroll.inner.unwrap_or_default();
                let mut cursor = egui::CursorIcon::Text;
                if spot.link.is_some() || spot.check.is_some() {
                    cursor = egui::CursorIcon::PointingHand;
                }
                if resp.left_dragged() {
                    cursor = egui::CursorIcon::Grabbing;
                }
                if resp.hovered() || resp.left_dragged() {
                    ui.ctx().set_cursor_icon(cursor);
                }
                if let Some(link) = &spot.link
                    && resp.hovered()
                {
                    resp.clone().on_hover_text_at_pointer(link.as_ref());
                }
                undo |= resp.left_drag_started();
                if resp.left_drag_started() && !typing && self.linking.is_none() {
                    pick = Some(id);
                }
                if resp.left_dragged() && self.linking.is_none() {
                    moves.push((id, resp.drag_delta()));
                }
                if resp.clicked() && self.linking.is_none() && ui.input(|i| i.modifiers.shift) {
                    pick = Some(id);
                } else if resp.clicked() && self.linking.is_none() {
                    let text = &self.notes[idx].text;
                    match (pointer.filter(|_| over), &spot.check, &spot.link) {
                        (Some(_), Some(at), _) => acts.push(NoteAct::Tick(id, *at)),
                        (Some(_), _, Some(link)) => {
                            crate::gui::open_external(link.as_ref());
                        }
                        (at, ..) => {
                            // With the keyboard, at the end, as in any box stepped into.
                            self.note_caret = at.map(|p| {
                                let to = spot.at.min(text.len());
                                (id, text[..to].chars().count(), p.y)
                            });
                            self.note_focus = Some(id);
                            self.note_focus_wait = 0;
                        }
                    }
                }
                self.note_md.insert(id, shown);
            } else if roomy {
                let mut child = on_paper(ui, body, (!is_text).then_some(fill));
                child.set_clip_rect(body.intersect(clip).intersect(hit));
                // A new note may reuse the id of a deleted one: its text history goes too.
                // Without it the cursor starts after the words (a note clicked zoomed out).
                let mut caret_y = None;
                if self.note_focus == Some(id) {
                    ui.ctx()
                        .data_mut(|d| d.remove::<egui::text_edit::TextEditState>(field));
                    // A click in words shown as Markdown: the cursor where it was made.
                    if let Some((_, at, y)) = self.note_caret.take().filter(|c| c.0 == id) {
                        let mut state = egui::text_edit::TextEditState::default();
                        let at = egui::text::CCursor::new(at);
                        let at = egui::text::CCursorRange::one(at);
                        state.cursor.set_char_range(Some(at));
                        state.store(ui.ctx(), field);
                        caret_y = Some((at, y));
                    }
                }
                let style = self.notes[idx].style.clone();
                let base = if is_text {
                    crate::node::TEXT_BOX_TEXT
                } else {
                    crate::node::NOTE_TEXT_SIZE
                };
                let font = self.memo_fonts.font_id(ui.ctx(), &style, base * ui_z, ui_z);
                let px = font.size;
                // A text box's words are on the canvas: they are read against it.
                let format = if is_text {
                    crate::memofont::memo_format_on(&style, font.clone(), text_ink, bare)
                } else {
                    crate::memofont::memo_format_on(&style, font.clone(), INK, fill)
                };
                let ink = format.color;
                let in_words = ui.memory(|m| m.has_focus(field));
                let was = style.text_before(&self.notes[idx].text);
                let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap: f32| {
                    let (text, format) = (text.as_str(), format.clone());
                    crate::memofont::layout(ui, text, format, wrap, &style, &was, in_words)
                };
                child.visuals_mut().text_cursor.stroke.color = ink;
                crate::memofont::compose_on_side(child.visuals_mut(), &style);
                let note_text = &mut self.notes[idx].text;
                let scroll = egui::ScrollArea::vertical()
                    .id_salt(("note-scroll", id))
                    .auto_shrink([false, false])
                    .max_height(body.height())
                    .show(&mut child, |ui| {
                        let output = egui::TextEdit::multiline(note_text)
                            .id(field)
                            // 0.37 drops the default padding with an explicit frame; without it
                            // the text touched the note's edge and wrapped 8 px wider.
                            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(4, 2)))
                            .align(crate::memofont::box_side(&style))
                            .font(font)
                            .text_color(ink)
                            .layouter(&mut layouter)
                            .hint_text(t(
                                lang,
                                if is_text {
                                    "텍스트를 입력하세요"
                                } else {
                                    "메모를 입력하세요"
                                },
                            ))
                            .desired_width(ui.available_width())
                            .min_size(egui::vec2(ui.available_width(), body.height()))
                            .show(ui);
                        if style.bold {
                            crate::memofont::paint_bold(
                                ui.painter(),
                                crate::memofont::painted_at(&output),
                                output.galley.clone(),
                                px,
                            );
                        }
                        // The line clicked stays under the pointer: headings and tables took
                        // more room than the words they are typed as.
                        if let Some((at, y)) = caret_y {
                            let line = output.galley.pos_from_cursor(at.primary);
                            let now = output.galley_pos.y + line.center().y;
                            ui.scroll_with_delta_animation(
                                egui::vec2(0.0, y - now),
                                egui::style::ScrollAnimation::none(),
                            );
                        }
                        output.response
                    });
                if scroll.content_size.y > scroll.inner_rect.height() + 0.5 {
                    let r = scroll.inner_rect;
                    self.note_zones.push([r.min.x, r.min.y, r.max.x, r.max.y]);
                }
                let edit = scroll.inner;
                if self.note_focus == Some(id) {
                    edit.request_focus();
                    self.note_focus = None;
                }
                // A note just added has nothing to keep: a step here would make the first undo
                // after adding a note do nothing visible. One that was there at the last step
                // has its own, empty or not: without it, one undo took back the words of two.
                let just_added = self.notes[idx].text.is_empty()
                    && (self.undo.last()).is_some_and(|s| s.notes.iter().all(|n| n.id != id));
                let armed = edit.gained_focus() && !just_added;
                self.settle_text_undo(armed, edit.changed());
                if edit.changed() {
                    let n = &mut self.notes[idx];
                    n.style.follow(&was, &n.text);
                    self.dirty = true;
                }
                crate::memofont::keep_selection(ui, crate::memofont::MemoTarget::Note(id), &edit);
                if edit.has_focus() {
                    self.note_bar = Some(id);
                }
                // Esc steps out of the words to the note, as from a table's cells.
                if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    pick = Some(id);
                }
            } else {
                // Zoomed far out: the first line only. A click types in the note, shown in the
                // lens at a size its words can be read (`note_on_screen`); a drag moves it.
                if body.height() > 4.0 {
                    let text = &self.notes[idx].text;
                    let first = if as_markdown {
                        crate::mdtext::first_line(text)
                    } else {
                        let line = text.lines().next().unwrap_or("");
                        line.chars().take(400).collect()
                    };
                    let ink = if is_text { text_ink } else { INK };
                    let p = ui.painter().with_clip_rect(body.intersect(clip));
                    let line = p.layout_no_wrap(first, egui::FontId::proportional(10.0), ink);
                    // A line too long for the note shows its start.
                    let side = if line.size().x > body.width() {
                        egui::Align2::LEFT_TOP
                    } else {
                        crate::memofont::side(self.notes[idx].style.line(0))
                    };
                    let at = side.align_size_within_rect(line.size(), body).min;
                    p.galley(at, line, ink);
                }
                let resp = ui.interact(
                    body.intersect(hit),
                    Id::unique(("note-body", id)),
                    Sense::click_and_drag(),
                );
                if resp.left_dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                } else if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
                }
                undo |= resp.left_drag_started();
                if resp.left_drag_started() && !typing && self.linking.is_none() {
                    pick = Some(id);
                }
                if resp.left_dragged() && self.linking.is_none() {
                    moves.push((id, resp.drag_delta()));
                }
                if resp.clicked() && ui.input(|i| i.modifiers.shift) {
                    pick = Some(id);
                } else if resp.clicked() {
                    self.note_focus = Some(id);
                    self.note_focus_wait = 0;
                }
            }
            // Resize corner (bottom-right): small notes get a small one, never over the header.
            let g = 14.0_f32.min(r.width() / 3.0).min(r.height() / 3.0).max(3.0);
            let grip = egui::Rect::from_min_max(
                egui::pos2(r.max.x - g, (r.max.y - g).max(head.max.y)),
                r.max,
            );
            let grip_resp = ui.interact(
                grip.intersect(hit),
                Id::unique(("note-grip", id)),
                Sense::drag(),
            );
            if grip_resp.hovered() || grip_resp.left_dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
            }
            let start_key = Id::unique(("note-grip-start", id));
            if grip_resp.left_drag_started() {
                undo = true;
                let o = ui
                    .ctx()
                    .input(|i| i.pointer.press_origin())
                    .unwrap_or(r.max);
                ui.ctx()
                    .data_mut(|d| d.insert_temp(start_key, [size[0], size[1], o.x, o.y]));
            }
            if grip_resp.left_dragged() {
                // From the press point: past the minimum and back, the corner stays under
                // the pointer.
                let start = ui.ctx().data(|d| d.get_temp::<[f32; 4]>(start_key));
                if let (Some(s), Some(p)) = (start, ui.ctx().pointer_interact_pos()) {
                    resizes.push((id, [s[0] + (p.x - s[2]) / z, s[1] + (p.y - s[3]) / z]));
                }
            }
            for off in [4.0_f32, 8.0].into_iter().filter(|_| !is_text || text_hot) {
                ui.painter().line_segment(
                    [
                        egui::pos2(r.max.x - off, r.max.y - 2.0),
                        egui::pos2(r.max.x - 2.0, r.max.y - off),
                    ],
                    egui::Stroke::new(1.5_f32, edge),
                );
            }
            // Not in a picture of the canvas.
            if (self.note_sel == Some(id) || self.picked.has(id)) && !self.shooting {
                ui.painter().rect_stroke(
                    r,
                    6.0,
                    egui::Stroke::new(2.5_f32, palette(self.config.theme).accent),
                    egui::StrokeKind::Outside,
                );
            }
        }
        if let Some(id) = pick {
            let (shift, held) = ui.input(|i| (i.modifiers.shift, i.pointer.primary_down()));
            if held && self.picked.has(id) {
                // Dragged with all that is picked beside it.
            } else if shift && !held {
                self.toggle_note(id);
            } else {
                self.select_note(id);
            }
            ui.ctx().request_repaint();
        }
        if undo {
            self.push_undo_gesture();
        }
        for (id, d) in moves {
            if self.picked.has(id) {
                self.move_picked([d.x / z, d.y / z]);
            } else if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                n.pos[0] += d.x / z;
                n.pos[1] += d.y / z;
            }
            self.dirty = true;
        }
        for (id, want) in resizes {
            if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                // A table keeps room for every column and row, a line of words high.
                let least = crate::tables::least_size(n);
                n.size[0] = want[0].max(least[0]);
                n.size[1] = want[1].max(least[1]);
            }
            self.dirty = true;
        }
        // A note box that does not appear soon (scrolled away, too small) does not keep its
        // claim on the keyboard.
        if !lens_only && self.note_focus.is_some() {
            self.note_focus_wait = self.note_focus_wait.saturating_add(1);
            if self.note_focus_wait > 30 {
                self.note_focus = None;
            }
        }
        for act in acts {
            match act {
                NoteAct::Format(id) => {
                    self.memo_format = Some(crate::memofont::MemoTarget::Note(id));
                }
                NoteAct::Align(id, align) => {
                    if let Some(n) = self.notes.iter().find(|n| n.id == id) {
                        let mut style = n.style.clone();
                        style.align_all(align);
                        let target = crate::memofont::MemoTarget::Note(id);
                        self.apply_memo_style(ui.ctx(), target, style);
                    }
                }
                NoteAct::Markdown(id, on) => {
                    self.push_undo();
                    if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                        n.markdown = Some(on);
                    }
                    self.mark_dirty();
                }
                NoteAct::Tick(id, at) => {
                    self.push_undo();
                    if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                        crate::mdtext::tick(&mut n.text, at);
                    }
                    self.mark_dirty();
                }
                NoteAct::Replace(id) => self.file_dialogs.ask(FileFor::NoteImage(id), lang),
                NoteAct::Fit(id, [w, h]) => {
                    self.fit_note_to_image(id, w as u32, h as u32);
                }
                NoteAct::Color(id, c) => {
                    self.push_undo();
                    if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                        n.color = c;
                    }
                    self.mark_dirty();
                }
                NoteAct::Duplicate(id) => {
                    if let Some(mut copy) = self.notes.iter().find(|n| n.id == id).cloned() {
                        self.push_undo();
                        copy.id = self.new_note_id();
                        copy.pos = [copy.pos[0] + 24.0, copy.pos[1] + 24.0];
                        self.notes.push(copy);
                        self.mark_dirty();
                    }
                }
                NoteAct::Copy(id) => {
                    if let Some(n) = self.notes.iter().find(|n| n.id == id) {
                        ui.ctx().copy_text(n.text.clone());
                        self.status = t(
                            lang,
                            if n.is_text_box() {
                                "텍스트를 복사했습니다."
                            } else {
                                "메모지 글을 복사했습니다."
                            },
                        )
                        .to_string();
                    }
                }
                NoteAct::Table(id, pick, cell) => {
                    self.apply_table_pick(ui.ctx(), id, pick, cell);
                }
                NoteAct::Delete(id) => self.delete_note(id),
            }
        }
    }

    /// How note `idx`'s words look as Markdown at `ui_z`, on `fill` (the canvas's colour for
    /// a text box). The room they have is the caller's to say.
    fn markdown_look(
        &mut self,
        ctx: &egui::Context,
        idx: usize,
        ui_z: f32,
        text_ink: Color32,
        fill: Color32,
    ) -> crate::mdtext::Look {
        let note = &self.notes[idx];
        let (base, ink) = if note.is_text_box() {
            (crate::node::TEXT_BOX_TEXT, text_ink)
        } else {
            (crate::node::NOTE_TEXT_SIZE, INK)
        };
        let style = &note.style;
        let font = self.memo_fonts.font_id(ctx, style, base * ui_z, ui_z);
        let link = palette(self.config.theme).accent;
        crate::mdtext::Look {
            format: crate::memofont::memo_format_on(style, font, ink, fill),
            bold: style.bold,
            link: crate::theme::readable_over(link, &[fill], 4.5),
            width: 0.0,
            align: style.align,
            lines: style.lines.clone(),
        }
    }

    /// Zoomed out past where a note's words can be read, the note being typed in (or about
    /// to be, or whose font bar is up) goes in the lens: the one, if any. Not in a picture of
    /// the canvas, which is the canvas without what is over it.
    fn find_note_lens(&self, ctx: &egui::Context) -> Option<usize> {
        if self.zoom >= crate::node::LAYOUT_ZOOM_FLOOR || self.shooting {
            return None;
        }
        let focused = ctx.memory(|m| m.focused());
        let typing = focused.and_then(|f| {
            self.notes
                .iter()
                .find(|n| Id::unique(("note-text", n.id)) == f)
                .map(|n| n.id)
        });
        [
            self.note_focus,
            self.note_cell.map(|c| c.0),
            typing,
            self.note_bar,
        ]
        .into_iter()
        .flatten()
        .find(|&id| self.notes.iter().any(|n| n.id == id && !n.is_image()))
    }

    /// Where note `n` is drawn: the zoom it is drawn at and its rect on screen. The note in
    /// the lens is drawn at up to 100% (less if that would not fit in the view, never below
    /// the zoom where words are laid out), its top left where the note is, kept in the view.
    pub(crate) fn note_on_screen(&self, n: &crate::node::CanvasNote) -> (f32, egui::Rect) {
        let z = self.zoom.max(crate::zoom::MIN_ZOOM);
        let at = egui::pos2(self.canvas[0] + n.pos[0] * z, self.canvas[1] + n.pos[1] * z);
        let small = egui::Rect::from_min_size(at, egui::vec2(n.size[0] * z, n.size[1] * z));
        let Some(c) = self.central_rect.filter(|_| self.note_lens == Some(n.id)) else {
            return (z, small);
        };
        let view =
            egui::Rect::from_min_max(egui::pos2(c[0], c[1]), egui::pos2(c[2], c[3])).shrink(12.0);
        let fit = (view.width() / n.size[0]).min(view.height() / n.size[1]);
        let lz = 1.0_f32.min(fit).max(crate::node::LAYOUT_ZOOM_FLOOR);
        let size = egui::vec2(n.size[0] * lz, n.size[1] * lz);
        let x = at.x.min(view.max.x - size.x).max(view.min.x);
        let y = at.y.min(view.max.y - size.y).max(view.min.y);
        (lz, egui::Rect::from_min_size(egui::pos2(x, y), size))
    }

    /// The note in the lens, after the cards drawn as tiles on the canvas's layer: painted
    /// over them, and it takes the pointer before them.
    pub(crate) fn render_note_lens(&mut self, ctx: &egui::Context) {
        if self.note_lens.is_some()
            && let Some((layer, clip)) = self.canvas_layer
        {
            let mut ui = egui::Ui::new(
                ctx.clone(),
                Id::unique("note-lens"),
                egui::UiBuilder::new().layer_id(layer).max_rect(clip),
            );
            ui.set_clip_rect(clip);
            self.render_notes(&mut ui, true);
        }
        // Every note is drawn now. A cell that was to take the keyboard in this frame and was
        // not drawn (a filter hides it, its table is off the screen) never will: the letters
        // that are shortcuts went on waiting for it (12-24, u1).
        if self.note_cell_focus && self.note_cell_due {
            self.note_cell_focus = false;
        }
        self.note_cell_due = self.note_cell_focus;
    }

    /// Where canvas widgets (notes, group bars, link buttons) may take the pointer: the view,
    /// less the side panels' resize grips. Those widgets come after the panels, so on a grip's
    /// canvas half they took the press and the panel edge could not be grabbed there.
    fn canvas_hit_clip(&self, ctx: &egui::Context, clip: egui::Rect) -> egui::Rect {
        let grip = ctx.global_style().interaction.resize_grab_radius_side;
        let right = if self.results_open { grip } else { 0.0 };
        egui::Rect::from_min_max(
            egui::pos2(clip.min.x + grip, clip.min.y),
            egui::pos2(clip.max.x - right, clip.max.y),
        )
    }

    /// Applies a node menu choice. Choices that are card actions come back as one.
    pub(crate) fn node_menu_pick(
        &mut self,
        ctx: &egui::Context,
        id: usize,
        pick: NodeMenuPick,
    ) -> Option<NodeAction> {
        use NodeMenuPick as P;
        let lang = self.config.lang;
        match pick {
            P::Run => return Some(NodeAction::Run),
            P::Cancel => return Some(NodeAction::Cancel),
            P::Clone => return Some(NodeAction::Clone),
            P::Delete => return Some(NodeAction::Delete),
            P::Link => return Some(NodeAction::ArmLink),
            P::UnlinkAll => return Some(NodeAction::UnlinkAll),
            P::OutputWindow => return Some(NodeAction::OutputWindow),
            P::EditOutput => return Some(NodeAction::EditOutput),
            P::RunAfter => return Some(NodeAction::RunAfter),
            P::ZoomTo => return Some(NodeAction::ZoomTo),
            P::AskAi => self.ask_about(id),
            P::PickImage => self.file_dialogs.ask(FileFor::CardImage(id), lang),
            P::Phrase(phrase) => self.pick_phrase(id, phrase),
            P::Web(_) | P::Unfold => {
                self.push_undo();
                if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
                    match pick {
                        P::Web(web) => n.web_use = web,
                        _ => n.unfold(lang),
                    }
                    self.touched.insert(id);
                }
                self.mark_dirty();
            }
            P::Toggle
            | P::Fold
            | P::Simple
            | P::Picture
            | P::ImageOnly
            | P::Symbol(_)
            | P::Bg(_) => {
                use crate::node::CardView;
                let other = |now: CardView, want: CardView| {
                    if now == want { CardView::Whole } else { want }
                };
                self.push_undo();
                if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
                    match pick {
                        P::Toggle => n.enabled = !n.enabled,
                        P::Fold => n.title_only = !n.title_only,
                        // Asked of a folded card, it opens to show the prompt.
                        P::Simple => {
                            n.set_view(other(n.view(), CardView::Prompt));
                        }
                        P::Picture => n.set_view(other(n.view(), CardView::Picture)),
                        P::ImageOnly => n.set_view(other(n.view(), CardView::Image)),
                        P::Symbol(which) => {
                            n.symbol = which
                                .and_then(|i| crate::symbols::PICKS.get(i))
                                .map_or(String::new(), |(name, _)| name.to_string());
                            // Picked on a card that shows no picture: it would change nothing.
                            if which.is_some() && (n.title_only || !n.picture_only) {
                                n.set_view(CardView::Image);
                            }
                        }
                        P::Bg(c) => n.card_bg = c,
                        _ => {}
                    }
                }
                self.mark_dirty();
            }
            // Both need the full card: from a zoomed-out tile, the view zooms to it first.
            P::EditTitle => {
                // The step is made by the first change (`settle_text_undo`): opening the box
                // alone took "redo" away.
                self.settle_text_undo(true, false);
                self.editing_title = Some(id);
                self.title_focus_pending = true;
                if self.zoom < crate::node::LAYOUT_ZOOM_FLOOR {
                    return Some(NodeAction::ZoomTo);
                }
            }
            P::Memo => {
                // The memo is on the full card only.
                if self
                    .nodes
                    .iter()
                    .any(|n| n.id == id && (n.title_only || n.prompt_only || n.picture_only))
                {
                    self.push_undo();
                    if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
                        n.set_view(crate::node::CardView::Whole);
                    }
                    self.mark_dirty();
                }
                self.memo_focus = Some(id);
                self.memo_focus_wait = 0;
                if self.zoom < crate::node::LAYOUT_ZOOM_FLOOR {
                    return Some(NodeAction::ZoomTo);
                }
            }
            P::MemoFormat => {
                self.memo_format = Some(crate::memofont::MemoTarget::Card(id));
            }
            P::CopyTitle | P::CopyOutput => {
                if let Some(n) = self.nodes.iter().find(|n| n.id == id) {
                    let text = if pick == P::CopyTitle {
                        n.title.clone()
                    } else {
                        n.output.clone()
                    };
                    let preview: String = text.chars().take(40).collect();
                    let more = if text.chars().count() > 40 { "…" } else { "" };
                    ctx.copy_text(text);
                    self.status = t(lang, "복사했습니다: {text}")
                        .replace("{text}", &format!("{preview}{more}"));
                }
            }
            P::OutputTable => self.table_from_output(id),
            P::SelRun => self.run_selected(),
            P::SelToggle => {
                self.push_undo();
                for n in self
                    .nodes
                    .iter_mut()
                    .filter(|n| self.selected.contains(&n.id))
                {
                    n.enabled = !n.enabled;
                }
                self.mark_dirty();
            }
            P::SelAlign(op) => self.align_selected(op),
            P::SelGroup => {
                self.group_selected();
            }
            P::SelCopy => {
                if let Some(text) = self.copy_selection() {
                    ctx.copy_text(text);
                }
            }
            // The menu click is deliberate (the Delete key asks twice); undo brings them back.
            P::SelDelete => {
                let ids: Vec<usize> = self.selected.iter().copied().collect();
                self.delete_picked(&ids, &self.notes_picked());
                self.selected.clear();
            }
        }
        None
    }

    /// Alignment buttons for the current selection (menu and canvas context menu).
    pub(crate) fn align_buttons(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        ui.horizontal_wrapped(|ui| {
            for (key, op) in ALIGN_OPS {
                if ui.small_button(t(lang, key)).clicked() {
                    self.align_selected(op);
                    // Not `close()`: in the side menu that folds the "Nodes" section.
                    ui.close_kind(egui::UiKind::Menu);
                }
            }
        });
    }

    /// Right-click menu on empty canvas.
    fn canvas_menu(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        let at = self.menu_at;
        if ui.button(t(lang, "여기에 노드 추가")).clicked() {
            let id = self.next_id;
            self.add_prompt_node(self.next_prompt_title(), String::new());
            if let (Some(p), Some(n)) = (at, self.nodes.iter_mut().find(|n| n.id == id)) {
                n.pos = p;
            }
            self.selected = [id].into_iter().collect();
            ui.close();
        }
        if menu_item(ui, true, t(lang, "AI와 대화로 만들기"), "Ctrl+J") {
            self.open_assist();
        }
        if menu_item(ui, true, t(lang, "여기에 메모지 추가"), "") {
            self.add_note(at);
        }
        if menu_item(ui, true, t(lang, "여기에 텍스트 추가"), "") {
            self.add_text_box(at);
        }
        // It has numbers to type: a click in one must not close the menu.
        let stays = egui::containers::menu::MenuConfig::new()
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let tables = egui::containers::menu::SubMenuButton::new(t(lang, "여기에 표 추가"));
        tables.config(stays).ui(ui, |ui| {
            let picked = table_size_picker(ui, lang);
            if let Some([cols, rows]) = picked.or(table_size_typed(ui, lang)) {
                self.add_table_note(at, cols, rows);
                ui.close();
            }
            ui.separator();
            if menu_item(ui, true, t(lang, "파일에서 표 가져오기 (CSV·엑셀)…"), "") {
                self.file_dialogs
                    .ask(crate::filedialog::FileFor::ImportTable(at), lang);
            }
        });
        ui.menu_button(t(lang, "캔버스를 이미지로 저장"), |ui| {
            if menu_item(ui, true, t(lang, "보이는 화면 그대로"), "") {
                self.ask_canvas_picture(false);
            }
            if menu_item(ui, true, t(lang, "전체가 보이게 맞춰서"), "") {
                self.ask_canvas_picture(true);
            }
        });
        if menu_item(ui, true, t(lang, "여기에 이미지 추가"), "") {
            self.file_dialogs
                .ask(crate::filedialog::FileFor::CanvasImage(at), lang);
        }
        if menu_item(ui, true, t(lang, "여기에 웹 영상 추가"), "") {
            self.add_video_node("", at);
        }
        ui.menu_button(t(lang, "음성·동영상 파일 추가"), |ui| {
            for (label, analyze) in [("분석 프롬프트와 함께…", true), ("파일만…", false)]
            {
                if menu_item(ui, true, t(lang, label), "") {
                    self.file_dialogs
                        .ask(crate::filedialog::FileFor::CanvasVoice(at, analyze), lang);
                }
            }
        });
        if ui.button(t(lang, "녹음으로 문서 만들기")).clicked() {
            self.add_recording_doc_template(at);
            ui.close();
        }
        let clip = self.clip.clone();
        if ui
            .add_enabled(clip.is_some(), egui::Button::new(t(lang, "붙여넣기")))
            .on_hover_text(t(lang, "Ctrl+V는 다른 문서에서 복사한 노드도 붙입니다"))
            .clicked()
        {
            if let Some(text) = clip {
                self.paste_text(&text, at);
            }
            ui.close();
        }
        ui.separator();
        if ui.button(t(lang, "모두 선택 (Ctrl+A)")).clicked() {
            self.select_all();
            ui.close();
        }
        let n = self.selected.len();
        let notes = self.notes_picked();
        if n + notes.len() > 0 && ui.button(t(lang, "선택 복사 (Ctrl+C)")).clicked() {
            if let Some(text) = self.copy_selection() {
                ui.ctx().copy_text(text);
            }
            ui.close();
        }
        if n == 0 && !notes.is_empty() && ui.button(t(lang, "선택 삭제")).clicked() {
            self.delete_picked(&[], &notes);
            ui.close();
        }
        if n > 0 {
            if ui.button(t(lang, "선택 실행")).clicked() {
                self.run_selected();
                ui.close();
            }
            if ui.button(t(lang, "선택 맞춰 보기 (F)")).clicked() {
                let ids: Vec<usize> = self.selected.iter().copied().collect();
                self.fit_nodes(&ids);
                ui.close();
            }
            if ui.button(t(lang, "선택 삭제")).clicked() {
                let ids: Vec<usize> = self.selected.iter().copied().collect();
                self.delete_picked(&ids, &notes);
                self.selected.clear();
                ui.close();
            }
            if n >= 2 {
                ui.menu_button(t(lang, "선택 정렬"), |ui| self.align_buttons(ui));
            }
            if ui
                .button(t(lang, "선택을 그룹으로 묶기 (Ctrl+G)"))
                .clicked()
            {
                self.group_selected();
                ui.close();
            }
        }
        ui.separator();
        if menu_item(ui, !self.undo.is_empty(), t(lang, "되돌리기"), "Ctrl+Z") {
            self.undo();
        }
        if menu_item(ui, !self.redo.is_empty(), t(lang, "다시 실행"), "Ctrl+Y") {
            self.redo();
        }
        ui.separator();
        if ui.button(t(lang, "전체 보기")).clicked() {
            self.fit_view();
            ui.close();
        }
        if menu_item(ui, true, t(lang, "100% 보기"), "Ctrl+0") {
            let center = self.zoom_center();
            self.canvas = anchored_canvas(self.canvas, center, self.zoom, 1.0);
            self.zoom = 1.0;
            self.mark_view_moved();
        }
        if ui
            .checkbox(&mut self.show_minimap, t(lang, "미니맵 보기"))
            .changed()
        {
            ui.close();
        }
        if ui.button(t(lang, "바둑판 정렬")).clicked() {
            self.tile_nodes();
            ui.close();
        }
    }

    /// The selected node's answer, open under its settings: the inspector said only
    /// "error" or "output N characters", and the answer itself was a long scroll away.
    pub(crate) fn selected_output(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        let ids: Vec<usize> = self.selected.iter().copied().collect();
        let [id] = ids.as_slice() else {
            return;
        };
        let Some(node) = self.nodes.iter().find(|n| n.id == *id) else {
            return;
        };
        let ctx = ui.ctx().clone();
        let state = outcome(lang, &node.output);
        ui.label(section_title(t(lang, "출력")));
        if state == Outcome::None {
            ui.label(subtle(if self.approvals.contains_key(id) {
                t(lang, "승인 대기 중")
            } else if self.pending.contains_key(id) {
                t(lang, "실행 중입니다. 답이 오면 여기에 보입니다.")
            } else {
                t(lang, "(출력 없음)")
            }));
            return;
        }
        // Only what is shown is copied each frame; the whole output only on "copy" (it was
        // cloned every frame, megabytes for a long answer).
        let (shown, cut) = crate::node::head(&node.output, 1500);
        let shown = shown.to_string();
        let color = match state {
            Outcome::Error => Some(crate::theme::err_ink()),
            _ => None,
        };
        output_frame(&ctx).show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("selected-output", *id))
                .max_height(320.0)
                .show(ui, |ui| {
                    let mut text = egui::RichText::new(shown);
                    if let Some(c) = color {
                        text = text.color(c);
                    }
                    ui.add(egui::Label::new(text).wrap().selectable(true));
                    if cut {
                        ui.label(subtle(t(lang, "(앞부분만 보입니다 — 전체는 크게 보기)")));
                    }
                });
        });
        crate::gui::suggestion_chips(ui, lang, &node.output);
        let mut open_big = false;
        let id = *id;
        ui.horizontal_wrapped(|ui| {
            if ui.button(t(lang, "복사")).clicked() {
                if let Some(n) = self.nodes.iter().find(|n| n.id == id) {
                    ctx.copy_text(n.output.clone());
                }
                self.status = t(lang, "출력을 복사했습니다.").to_string();
            }
            if ui
                .button(t(lang, "크게 보기"))
                .on_hover_text(t(lang, "이 노드의 출력을 창으로"))
                .clicked()
            {
                open_big = true;
            }
        });
        if open_big {
            self.open_output_window(id);
        }
    }

    /// Stops one node's job and lets the batch move on.
    pub(crate) fn cancel_node(&mut self, id: usize) {
        let lang = self.config.lang;
        // A node waiting to try again is still running, as far as a person is concerned.
        let was_waiting = self.runctl.retry.remove(&id).is_some();
        self.no_wait_for_tools(id);
        self.runctl.attempts.remove(&id);
        self.runctl.stretched.remove(&id);
        let spent = self.runctl.carried.remove(&id);
        let shared = self.runctl.batched.contains(&id);
        let model = self.model_sent(id);
        self.runctl.fingerprints.remove(&id);
        // The rest of this run's state for the node: left behind, the next run went on the
        // fallback model, ran outside the run slots at the discount price, or skipped the
        // approval its new outside text needs.
        self.runctl.fallback.remove(&id);
        self.runctl.batched.remove(&id);
        self.runctl.to_batch.retain(|slot| slot.id != id);
        self.runctl.cleared.remove(&id);
        self.runctl.held_text.remove(&id);
        let job = self.pending.remove(&id);
        let had_job = job.is_some() || was_waiting;
        if had_job && let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
            Self::stash_output(node);
            node.output =
                t(lang, "[취소됨] {e}").replace("{e}", &JobError::Cancelled.display(lang));
            // Its tries before the cancel were paid for.
            if let Some((u, cost)) = spent {
                node.last_usage = Some(u);
                node.last_cost = cost;
            }
            self.mark_dirty();
        }
        if let Some(job) = job {
            self.keep_bill(id, job, model, shared);
        }
        if self.batch.queue().contains(&id) {
            self.runctl.hand_stopped |= had_job;
            // Counts as an unfinished step: its waiters are skipped and the next
            // node starts (dropping it from the queue stalled sequential runs).
            self.cascade_advance(id, false);
        }
        // A judge waiting for this node gives up: it must not judge "[취소됨]".
        self.abandon_judge_waits(id);
        self.approvals.remove(&id);
        self.runctl.held.remove(&id);
        // A judge's feedback was for the round just cancelled.
        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
            n.feedback = None;
        }
        self.status = t(lang, "작업을 취소했습니다.").to_string();
    }

    /// The card egui draws on top at `p`.
    fn topmost_card_at(&self, ctx: &egui::Context, p: egui::Pos2) -> Option<usize> {
        let by_layer: HashMap<Id, usize> = self
            .nodes
            .iter()
            .filter(|n| n.last_rect.is_some_and(|r| point_in_rect([p.x, p.y], r)))
            .map(|n| (Id::unique(("prompt-node", n.id)), n.id))
            .collect();
        ctx.memory(|m| {
            let layers: Vec<egui::LayerId> = m.layer_ids().collect();
            layers
                .iter()
                .rev()
                .find_map(|l| by_layer.get(&l.id).copied())
        })
    }

    pub(crate) fn render_canvas(&mut self, root: &mut egui::Ui, press_on_port: bool) {
        let ctx = &root.ctx().clone();
        let lang = self.config.lang;
        let pal = palette(self.config.theme);
        // ── Canvas ───────────────────────────────────────────

        egui::CentralPanel::default()
            .frame(
                egui::Frame::default().fill(canvas_color(self.config.theme, self.config.canvas_bg)),
            )
            .show(root, |ui| {
                // Dot grid
                let rect = ui.max_rect();
                if self.config.canvas_bg == crate::store::CanvasBg::Theme
                    && let Some(g) = crate::gradient::here(ctx)
                {
                    ui.painter().add(g.canvas(rect));
                }
                self.central_rect = Some([rect.min.x, rect.min.y, rect.max.x, rect.max.y]);
                // Mouse wheel: zoom over the canvas (cursor-anchored). Only plain wheel here;
                // Ctrl+wheel and pinch go through the smooth-zoom path (app.rs).
                // Over in-card scroll areas, keep content scrolling alive;
                // never zoom over overlays such as modals or the minimap.
                let ctrl = crate::app::ctrl_or_cmd(ctx);
                let wheel = ui.input(crate::theme::raw_wheel_y);
                // An open combo list (e.g. the 23 node modes) scrolls with the wheel itself.
                if wheel != 0.0
                    && !ctrl
                    && !egui::Popup::is_any_open(ctx)
                    && let Some(mouse) = ctx.pointer_hover_pos()
                {
                    let mouse_xy = [mouse.x, mouse.y];
                    // A box on a card buried under another one gets no wheel.
                    let over_scroll = match self.topmost_card_at(ctx, mouse) {
                        Some(top) => self
                            .scroll_zones
                            .get(&top)
                            .is_some_and(|zones| point_in_zones(mouse_xy, zones)),
                        None => self
                            .scroll_zones
                            .values()
                            .any(|zones| point_in_zones(mouse_xy, zones)),
                    } || point_in_zones(mouse_xy, &self.note_zones);
                    let over_overlay = self
                        .overlay_rects
                        .iter()
                        .any(|&r| point_in_rect(mouse_xy, r));
                    let in_canvas = rect.contains(mouse);
                    if wheel_should_zoom(in_canvas, over_scroll, over_overlay) {
                        let floor = self.zoom_floor().min(self.zoom);
                        let new_zoom =
                            clamp_zoom(self.zoom * zoom_factor_for_wheel(wheel)).max(floor);
                        // Adjust panning so the point under the cursor stays fixed
                        self.canvas = anchored_canvas(self.canvas, mouse_xy, self.zoom, new_zoom);
                        self.zoom = new_zoom;
                        self.mark_view_moved();
                    }
                }
                // Map boundary board: lay a visible-bordered board over the infinite background.
                // An unlimited map has no board to draw.
                if !self.config.board_unlimited {
                    let bw = self.config.board_w.max(400.0);
                    let bh = self.config.board_h.max(400.0);
                    let z = self.zoom.max(0.001);
                    let board = egui::Rect::from_min_max(
                        egui::Pos2::new(self.canvas[0], self.canvas[1]),
                        egui::Pos2::new(self.canvas[0] + bw * z, self.canvas[1] + bh * z),
                    );
                    ui.painter().rect_filled(board, 0.0, pal.window);
                    let line = crate::gradient::lines(self.config.theme, self.config.canvas_bg);
                    ui.painter().rect_stroke(
                        board,
                        0.0,
                        egui::Stroke::new(2.0_f32, line.accent),
                        egui::StrokeKind::Middle,
                    );
                }
                // Adaptive grid: pick a step so on-screen spacing is ~30px.
                {
                    let bgc = canvas_color(self.config.theme, self.config.canvas_bg);
                    let gc = match crate::gradient::here(ctx) {
                        Some(g) if self.config.canvas_bg == crate::store::CanvasBg::Theme => {
                            g.dots()
                        }
                        _ => grid_color(bgc),
                    };
                    let zoom_now = self.zoom;
                    let cv = self.canvas;
                    if self.config.grid != GridStyle::None && zoom_now > 0.001 {
                        let raw = 30.0 / zoom_now;
                        let mag = 10_f32.powf(raw.log10().floor());
                        let mult = raw / mag;
                        let step = if mult >= 5.0 {
                            5.0 * mag
                        } else if mult >= 2.0 {
                            2.0 * mag
                        } else {
                            mag
                        };
                        let s = (step * zoom_now).max(4.0);
                        let x0 = rect.min.x - (rect.min.x - cv[0]).rem_euclid(s);
                        let y0 = rect.min.y - (rect.min.y - cv[1]).rem_euclid(s);
                        match self.config.grid {
                            GridStyle::Dots => {
                                let from = egui::pos2(x0, y0);
                                ui.painter().add(canvas_dots(ctx, rect, from, s, gc));
                            }
                            GridStyle::Lines => {
                                let mut x = x0;
                                while x < rect.max.x {
                                    ui.painter().line_segment(
                                        [
                                            egui::Pos2::new(x, rect.min.y),
                                            egui::Pos2::new(x, rect.max.y),
                                        ],
                                        egui::Stroke::new(1.0_f32, gc),
                                    );
                                    x += s;
                                }
                                let mut y = y0;
                                while y < rect.max.y {
                                    ui.painter().line_segment(
                                        [
                                            egui::Pos2::new(rect.min.x, y),
                                            egui::Pos2::new(rect.max.x, y),
                                        ],
                                        egui::Stroke::new(1.0_f32, gc),
                                    );
                                    y += s;
                                }
                            }
                            GridStyle::None => {}
                        }
                    }
                }
                // Drag empty space = move canvas. Shift+drag = box select.
                // Stay off the side panels' resize grips: the canvas, added later, took presses
                // on the canvas half of a grip, so only the panel half of the edge resized.
                let grip = ctx.global_style().interaction.resize_grab_radius_side;
                let right_grip = if self.results_open { grip } else { 0.0 };
                let bg_rect = egui::Rect::from_min_max(
                    egui::pos2(rect.min.x + grip, rect.min.y),
                    egui::pos2(rect.max.x - right_grip, rect.max.y),
                );
                let bg = ui.interact(bg_rect, Id::unique("canvas-bg"), Sense::click_and_drag());
                // Right-click on empty canvas: the usual node-editor menu, at the click point.
                if bg.secondary_clicked() {
                    self.menu_at = bg
                        .interact_pointer_pos()
                        .map(|p| self.to_canvas([p.x, p.y]));
                }
                if self.linking.is_none() && !self.right_click_spent {
                    bg.context_menu(|ui| self.canvas_menu(ui));
                }
                // Group frames: under the cards, their title bars above the canvas background.
                self.render_groups(ui);
                self.render_notes(ui, false);
                let shift = ctx.input(|i| i.modifiers.shift);
                if bg.left_drag_started() && shift && self.linking.is_none() {
                    // From the press point, not where the pointer is once the drag threshold is crossed.
                    if let Some(m) = ctx
                        .input(|i| i.pointer.press_origin())
                        .or(ctx.pointer_latest_pos())
                    {
                        self.band_start = Some([m.x, m.y]);
                        // Additive-ness is fixed at gesture start.
                        // Releasing Shift just before drop won't lose the selection.
                        self.band_additive = true;
                    }
                }
                // Drags starting on a port are for linking, so the canvas does not move.
                // press_on_port is true only on the press frame, so in-progress is tracked separately.
                // The canvas also stays put during box selection.
                let link_dragging = self.linking.is_some()
                    && self.press_pos.is_some()
                    && ctx.input(|i| i.pointer.primary_down());
                if bg.dragged_by(egui::PointerButton::Primary)
                    && !press_on_port
                    && !link_dragging
                    && self.band_start.is_none()
                {
                    let d = bg.drag_delta();
                    self.canvas[0] += d.x;
                    self.canvas[1] += d.y;
                    self.mark_view_moved();
                }
                // Box select: draw the band, and on release select overlapping nodes.
                if let Some(start) = self.band_start {
                    if let Some(m) = ctx.pointer_latest_pos() {
                        let band = band_rect(start, [m.x, m.y]);
                        let band_rect_egui = egui::Rect::from_min_max(
                            egui::Pos2::new(band[0], band[1]),
                            egui::Pos2::new(band[2], band[3]),
                        );
                        ui.painter().rect_filled(
                            band_rect_egui,
                            egui::CornerRadius::ZERO,
                            egui::Color32::from_rgba_unmultiplied(0, 100, 224, 24),
                        );
                        ui.painter().rect_stroke(
                            band_rect_egui,
                            egui::CornerRadius::ZERO,
                            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(0, 100, 224)),
                            egui::StrokeKind::Middle,
                        );
                        if bg.left_drag_stopped() {
                            let rects: Vec<(usize, [f32; 4])> = self
                                .nodes
                                .iter()
                                .filter_map(|n| n.last_rect.map(|r| (n.id, r)))
                                .collect();
                            let hit = select_in_rect(&rects, band);
                            if self.band_additive {
                                for id in hit {
                                    self.selected.insert(id);
                                }
                            } else {
                                self.selected = hit.into_iter().collect();
                            }
                            self.band_start = None;
                            let notes: Vec<(usize, [f32; 4])> =
                                self.notes.iter().map(|n| (n.id, self.note_box(n))).collect();
                            let hit = select_in_rect(&notes, band);
                            self.pick_notes(hit);
                            let notes = self.notes_picked().len();
                            if notes > 0 {
                                self.status =
                                    t(lang, "노드 {n}개와 메모·표·그림 {m}개를 선택했습니다.")
                                        .replace("{n}", &self.selected.len().to_string())
                                        .replace("{m}", &notes.to_string());
                            }
                        }
                    } else {
                        self.band_start = None;
                    }
                }
                // Click empty space = deselect. Shift+click toggles just that card.
                if bg.clicked() {
                    if shift {
                        self.picked.added = true;
                        if let Some(m) = ctx.pointer_latest_pos() {
                            let mouse_xy = [m.x, m.y];
                            // Test overlapping cards topmost-first (from the back of the vector).
                            if let Some(hit) =
                                self.nodes.iter().rev().find(|n| {
                                    n.last_rect.is_some_and(|r| point_in_rect(mouse_xy, r))
                                })
                            {
                                let id = hit.id;
                                if !self.selected.remove(&id) {
                                    self.selected.insert(id);
                                }
                            }
                        }
                    } else {
                        self.drop_notes();
                        self.selected.clear();
                    }
                }
                // Link hit areas: unlink on click, menu on right click. The lines themselves are
                // drawn after the cards (`paint_canvas_overlay`), from this frame's places.
                let mut link_actions: Vec<LinkMenuAction> = Vec::new();
                let link_hit = self.canvas_hit_clip(ctx, rect);
                let z = self.zoom;
                let k = link_scale(z);
                let note_rects: Vec<egui::Rect> = self
                    .notes
                    .iter()
                    .map(|n| {
                        egui::Rect::from_min_size(
                            egui::pos2(
                                self.canvas[0] + n.pos[0] * z,
                                self.canvas[1] + n.pos[1] * z,
                            ),
                            egui::vec2(n.size[0] * z, n.size[1] * z),
                        )
                    })
                    .collect();
                // One lookup a frame: each link searched every card for its source and again
                // for a link back (links × cards a frame).
                let by_id: HashMap<usize, &crate::node::PromptNode> =
                    self.nodes.iter().map(|n| (n.id, n)).collect();
                let mut hot_link = None;
                let popup_open = egui::Popup::is_any_open(ctx);
                for node in &self.nodes {
                    let Some(dst) = node.last_rect else {
                        continue;
                    };
                    let count = node.link_count();
                    for (k_idx, src_id) in node.inputs.iter().copied().enumerate() {
                        let Some(src) = by_id.get(&src_id).copied() else {
                            continue;
                        };
                        let Some(sr) = src.last_rect else {
                            continue;
                        };
                        // A link off the screen takes no pointer: not registered at all
                        // (5,000 a frame), unless a menu is open (it may be this link's).
                        let ends = egui::Rect::from_min_max(
                            egui::pos2(sr[0].min(dst[0]), sr[1].min(dst[1])),
                            egui::pos2(sr[2].max(dst[2]), sr[3].max(dst[3])),
                        );
                        let reach =
                            400.0 + 0.5 * (ends.width() + ends.height()) + 10.0 * count as f32;
                        if !popup_open && !ui.clip_rect().intersects(ends.expand(reach)) {
                            continue;
                        }
                        let geom = link_geom(sr, dst, k_idx, count, k);
                        let mid = geom.mid;
                        // Sized with the zoom: a fixed 28 px covered most of the gap between
                        // tiles zoomed out, and a click meant to deselect cut a link.
                        let side = (UNLINK_HIT * k).max(12.0);
                        let hit_rect = egui::Rect::from_center_size(mid, egui::vec2(side, side));
                        // Registered after the notes, so it would win clicks on them.
                        let under_note = note_rects.iter().any(|n| n.intersects(hit_rect));
                        // Only on the line itself: a click in the empty corner of the box
                        // (meant to deselect) cut the link.
                        // An open right-click menu keeps its link's area while the pointer
                        // goes to the menu.
                        let on_line = egui::Popup::is_any_open(ctx)
                            || ctx
                                .pointer_latest_pos()
                                .is_some_and(|p| hit_rect.contains(p) && geom.distance(p) <= 6.0);
                        let link_resp = ui.interact(
                            if under_note || !on_line {
                                egui::Rect::NOTHING
                            } else {
                                hit_rect.intersect(link_hit)
                            },
                            Id::unique(("canvas-unlink", src_id, node.id, k_idx)),
                            Sense::click(),
                        );
                        // Named by its ends for screen readers.
                        link_resp.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::Button,
                                true,
                                format!("{} → {}", src.title, node.title),
                            )
                        });
                        if link_resp.hovered() {
                            hot_link = Some((src_id, node.id, k_idx));
                            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if link_resp.clicked() {
                            link_actions.push(LinkMenuAction::Unlink {
                                src: src_id,
                                dst: node.id,
                            });
                        }
                        // Right-click menu: unlink, mutual toggle, run both ends. Built only
                        // while the menu is open (every link on screen asked for it each frame).
                        if !self.right_click_spent {
                            link_resp.context_menu(|ui| {
                                for row in &self.link_menu_items(src_id, node.id, lang) {
                                    match row {
                                        LinkMenuRow::Sep => {
                                            ui.separator();
                                        }
                                        LinkMenuRow::Item(it) => {
                                            let b = ui.add_enabled(
                                                it.enabled,
                                                egui::Button::new(&it.label),
                                            );
                                            let b = match &it.tip {
                                                Some(tip) => b.on_hover_text(tip),
                                                None => b,
                                            };
                                            if b.clicked() {
                                                link_actions.push(it.action);
                                            }
                                        }
                                    }
                                }
                            });
                        }
                        link_resp.on_hover_text(t(lang, "클릭: 연결 끊기 · 우클릭: 메뉴"));
                    }
                    // The links from notes: a click on one cuts it.
                    for (i, note_id) in node.note_inputs.iter().enumerate() {
                        let Some(note) = self.notes.iter().find(|n| n.id == *note_id) else {
                            continue;
                        };
                        let k_idx = node.inputs.len() + i;
                        let geom = link_geom(self.note_box(note), dst, k_idx, count, k);
                        let side = (UNLINK_HIT * k).max(12.0);
                        let area =
                            egui::Rect::from_center_size(geom.mid, egui::vec2(side, side));
                        let on_line = !note_rects.iter().any(|n| n.intersects(area))
                            && ctx
                                .pointer_latest_pos()
                                .is_some_and(|p| area.contains(p) && geom.distance(p) <= 6.0);
                        let src_id = crate::notelink::link_id(*note_id);
                        let resp = ui.interact(
                            if on_line && !popup_open {
                                area.intersect(link_hit)
                            } else {
                                egui::Rect::NOTHING
                            },
                            Id::unique(("canvas-unlink", src_id, node.id, k_idx)),
                            Sense::click(),
                        );
                        resp.widget_info(|| {
                            let from = node.note_feed.get(i).map_or("", |f| f.title.as_str());
                            egui::WidgetInfo::labeled(
                                egui::Role::Button,
                                true,
                                format!("{from} → {}", node.title),
                            )
                        });
                        if resp.hovered() {
                            hot_link = Some((src_id, node.id, k_idx));
                            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if resp.clicked() {
                            link_actions.push(LinkMenuAction::Unlink {
                                src: src_id,
                                dst: node.id,
                            });
                        }
                        resp.on_hover_text(t(lang, "연결 끊기"));
                    }
                }
                self.hot_link = hot_link;
                self.canvas_layer = Some((ui.layer_id(), ui.clip_rect()));
                for action in link_actions {
                    self.apply_link_menu(action, lang);
                }
                ui.style_mut().interaction.selectable_labels = false;
                // Onboarding tips: on a busy board they sat on top of the work (the same tips
                // are in the menu and in hover texts).
                // Tips sit on the canvas itself, which can be any color the person picked.
                let bare_canvas =
                    crate::gradient::under_words(self.config.theme, self.config.canvas_bg);
                let on_canvas = Some((bare_canvas, on_fill(bare_canvas)));
                // Not through the words of a memo or a table lying there.
                let tips = ctx.data(|d| d.get_temp::<egui::Vec2>(canvas_tips_bottom_id()));
                let tips = egui::Rect::from_min_size(ui.cursor().min, tips.unwrap_or_default());
                let on_tips = |n| self.note_on_screen(n).1.intersects(tips);
                let covered = tips.is_positive() && self.notes.iter().any(on_tips);
                if self.nodes.len() < 4 && !self.shooting && !covered {
                    let mut bottom = ui.cursor().top();
                    // Clear of the canvas's edge: its dotted line and the menu's grip ran
                    // over their first letters.
                    let room = egui::Margin {
                        left: 14,
                        right: 8,
                        top: 4,
                        bottom: 0,
                    };
                    let shown = egui::Frame::new().inner_margin(room).show(ui, |ui| {
                        crate::theme::with_subtle_on(on_canvas, || {
                            for tip in [
                                crate::panels::MADE_BY_AI,
                                "빈 곳 드래그: 캔버스 이동 · 설정에서 AI·MCP 연결",
                                "연결: 동그라미 드래그 · 카드의 → 연결 버튼 · L(선택 연결)",
                                "휠: 확대/축소 · 긴 글 위는 내용 스크롤",
                                "Shift+드래그: 박스 선택 · 선 ×·카드 ×: 연결 끊기 · Delete: 선택 삭제",
                            ] {
                                bottom = ui.label(subtle(t(lang, tip))).rect.bottom();
                            }
                        });
                    });
                    // The first-run cards are laid out below this (they covered the tips).
                    ctx.data_mut(|d| {
                        d.insert_temp(canvas_tips_bottom_id(), bottom);
                        d.insert_temp(canvas_tips_bottom_id(), shown.response.rect.size());
                    });
                }
                // Empty-canvas hint: nudge to add a node when there are none. Not over notes,
                // text or tables: on a canvas of those it covered them and took their clicks.
                if self.nodes.is_empty() && self.notes.is_empty() && !self.shooting {
                    // Beside the assistant's widget: in a small window it lay over the buttons.
                    let mut room = ui.available_rect_before_wrap();
                    if let Some(v) = self.clear_view() {
                        room.min.x = room.min.x.max(v[0]);
                        room.max.x = room.max.x.min(v[2]);
                    }
                    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(room));
                    ui.centered_and_justified(|ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(60.0);
                            ui.label(section_title(t(lang, "아직 노드가 없습니다")));
                            crate::theme::with_subtle_on(on_canvas, || {
                                ui.label(subtle(t(lang, "버튼을 눌러 첫 프롬프트를 만드세요")));
                            });
                            if theme_button(ui, t(lang, "＋ 첫 노드 만들기"), pal.accent).clicked()
                            {
                                self.add_prompt_node(self.next_prompt_title(), String::new());
                            }
                            ui.add_space(4.0);
                            if ui
                                .button(t(lang, "AI와 대화로 만들기"))
                                .on_hover_text(t(
                                    lang,
                                    "하고 싶은 일을 말로 적으면 노드와 프롬프트를 만들어 연결합니다 · Ctrl+J",
                                ))
                                .clicked()
                            {
                                self.open_assist();
                            }
                        });
                    });
                }
                // Canvas boundary guardrails: dotted lines left/right mark the area.
                let edge = ui.visuals().widgets.noninteractive.bg_stroke.color;
                dotted_vline(
                    ui.painter(),
                    rect.min.x + 3.0,
                    rect.min.y + 4.0,
                    rect.max.y - 4.0,
                    edge,
                );
                dotted_vline(
                    ui.painter(),
                    rect.max.x - 3.0,
                    rect.min.y + 4.0,
                    rect.max.y - 4.0,
                    edge,
                );
            });
    }

    /// Everything drawn on the canvas over its background and under the cards: links,
    /// ports, the link-mode and selection marks. Runs after the cards are laid out, so a
    /// link follows a dragged or zoomed card in the same frame instead of the next.
    /// Moves the overview tiles painted on the canvas layer (`render_cards`) above what was
    /// painted there after them: the links and ports, as when each tile was a layer of its
    /// own above the canvas.
    pub(crate) fn lift_tiles(&mut self, ctx: &egui::Context) {
        let Some((layer, from, to)) = self.tiles_painted.take() else {
            return;
        };
        ctx.graphics_mut(|g| {
            let list = g.entry(layer);
            let end = list.next_idx().0;
            if to > end || from >= to || to == end {
                return;
            }
            let tiles: Vec<egui::epaint::ClippedShape> = list
                .all_entries()
                .skip(from)
                .take(to - from)
                .cloned()
                .collect();
            for i in from..to {
                list.reset_shape(egui::layers::ShapeIdx(i));
            }
            for t in tiles {
                list.add(t.clip_rect, t.shape);
            }
        });
    }

    pub(crate) fn paint_canvas_overlay(&mut self, ctx: &egui::Context) {
        let Some((layer, clip)) = self.canvas_layer else {
            return;
        };
        let painter = egui::Painter::new(ctx.clone(), layer, clip);
        let lang = self.config.lang;
        let pal = palette(self.config.theme);
        let z = self.zoom;
        let k = link_scale(z);
        let overview = z < crate::node::LAYOUT_ZOOM_FLOOR;
        let bare = crate::gradient::under_words(self.config.theme, self.config.canvas_bg);
        let lines = crate::gradient::lines(self.config.theme, self.config.canvas_bg);
        // Links in a neutral ink that keeps 3:1 on the canvas; the accent is for the links
        // of the card under the pointer and the selected ones.
        let base = readable_over(
            mix(
                bare,
                if luminance_dark(bare) {
                    Color32::WHITE
                } else {
                    INK
                },
                0.45,
            ),
            &[bare],
            3.0,
        );
        let mouse = ctx.pointer_hover_pos();
        let hovered_card = mouse.and_then(|m| {
            self.nodes
                .iter()
                .rev()
                .find(|n| n.last_rect.is_some_and(|r| point_in_rect([m.x, m.y], r)))
                .map(|n| n.id)
        });
        let mut focus: std::collections::HashSet<usize> = self.selected.iter().copied().collect();
        focus.extend(hovered_card);
        let by_id: HashMap<usize, &crate::node::PromptNode> =
            self.nodes.iter().map(|n| (n.id, n)).collect();
        let mut feeds: std::collections::HashSet<usize> = std::collections::HashSet::new();
        // The short straight links of a zoomed-out canvas go in at one time, under the others.
        let straight_at = painter.add(egui::Shape::Noop);
        let mut straight = Vec::new();
        for node in &self.nodes {
            let Some(dst) = node.last_rect else {
                continue;
            };
            let count = node.link_count();
            for (i, note_id) in node.note_inputs.iter().enumerate() {
                let Some(note) = self.notes.iter().find(|n| n.id == *note_id) else {
                    continue;
                };
                let k_idx = node.inputs.len() + i;
                let g = link_geom(self.note_box(note), dst, k_idx, count, k);
                let hull = egui::Rect::from_points(&[g.p0, g.c1, g.c2, g.p1]).expand(24.0);
                if !painter.clip_rect().intersects(hull) {
                    continue;
                }
                let (color, width) = if focus.is_empty() {
                    (base, (2.0 * k).max(1.0))
                } else if focus.contains(&node.id) {
                    (lines.accent, (2.5 * k).max(1.5))
                } else {
                    (base.gamma_multiply(0.3), (1.5 * k).max(1.0))
                };
                painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                    [g.p0, g.c1, g.c2, g.p1],
                    false,
                    Color32::TRANSPARENT,
                    egui::Stroke::new(width, color),
                ));
                let (al, aw) = (10.0 * k, 5.0 * k);
                painter.add(egui::epaint::PathShape::convex_polygon(
                    vec![
                        g.p1,
                        egui::pos2(g.p1.x - al, g.p1.y - aw),
                        egui::pos2(g.p1.x - al, g.p1.y + aw),
                    ],
                    color,
                    egui::Stroke::NONE,
                ));
                let src_id = crate::notelink::link_id(*note_id);
                if self.hot_link == Some((src_id, node.id, k_idx)) {
                    unlink_mark(&painter, g.mid, k);
                }
            }
            for (k_idx, src_id) in node.inputs.iter().copied().enumerate() {
                let Some(src) = by_id.get(&src_id).copied() else {
                    continue;
                };
                let Some(sr) = src.last_rect else {
                    continue;
                };
                feeds.insert(src_id);
                // Far off the screen on both ends' bounds: not even shaped. A bend reaches at
                // most half the ends' span past them (`link_geom`: the control points sit
                // half the gap out, the dip under the lower card), plus the spread and labels.
                let ends = egui::Rect::from_min_max(
                    egui::pos2(sr[0].min(dst[0]), sr[1].min(dst[1])),
                    egui::pos2(sr[2].max(dst[2]), sr[3].max(dst[3])),
                );
                let reach = 400.0 + 0.5 * (ends.width() + ends.height()) + 10.0 * count as f32;
                if !painter.clip_rect().intersects(ends.expand(reach)) {
                    continue;
                }
                let g = link_geom(sr, dst, k_idx, count, k);
                // A curve stays inside its four points: one off the screen is not built at
                // all (5,000 links a frame cost 5 ms with almost all of them off it). The
                // margin keeps a label beside its middle.
                let hull = egui::Rect::from_points(&[g.p0, g.c1, g.c2, g.p1]).expand(240.0);
                if !painter.clip_rect().intersects(hull) {
                    continue;
                }
                let focused = focus.contains(&src_id) || focus.contains(&node.id);
                let (color, width) = if focus.is_empty() {
                    (base, (2.0 * k).max(1.0))
                } else if focused {
                    (lines.accent, (2.5 * k).max(1.5))
                } else {
                    (base.gamma_multiply(0.3), (1.5 * k).max(1.0))
                };
                // Zoomed out, a link a few dozen pixels across is drawn straight (a curve that
                // small looks the same) and without its start dot (about a pixel there): the
                // three shapes of each of 5,000 links were half of a zoomed-out frame.
                let small = overview && hull.width() < 520.0 && hull.height() < 520.0;
                if small {
                    let line = egui::Stroke::new(width, color);
                    straight.push(egui::Shape::line_segment([g.p0, g.p1], line));
                } else {
                    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                        [g.p0, g.c1, g.c2, g.p1],
                        false,
                        Color32::TRANSPARENT,
                        egui::Stroke::new(width, color),
                    ));
                }
                if !overview {
                    painter.circle_filled(g.p0, 4.0 * k, color);
                }
                // Tiles a few pixels tall: the arrowheads would be a pixel or two.
                if overview && dst[3] - dst[1] < 12.0 {
                    continue;
                }
                let (al, aw) = (10.0 * k, 5.0 * k);
                painter.add(egui::epaint::PathShape::convex_polygon(
                    vec![
                        g.p1,
                        egui::pos2(g.p1.x - al, g.p1.y - aw),
                        egui::pos2(g.p1.x - al, g.p1.y + aw),
                    ],
                    color,
                    egui::Stroke::NONE,
                ));
                // A two-way link also gets an arrowhead at the output port.
                if src.inputs.contains(&node.id) {
                    painter.add(egui::epaint::PathShape::convex_polygon(
                        vec![
                            g.p0,
                            egui::pos2(g.p0.x + al, g.p0.y - aw),
                            egui::pos2(g.p0.x + al, g.p0.y + aw),
                        ],
                        color,
                        egui::Stroke::NONE,
                    ));
                }
                let label_font = egui::FontId::proportional((12.0 * k).max(10.0));
                if node.error_link(src_id) {
                    let live = crate::node::is_failed_output(&src.output);
                    painter.text(
                        g.mid + egui::vec2(8.0, -10.0),
                        egui::Align2::LEFT_BOTTOM,
                        t(lang, "오류 시"),
                        label_font.clone(),
                        if live {
                            crate::theme::err_ink()
                        } else {
                            subtle_ink()
                        },
                    );
                }
                if let Some(b) = node.input_branch.get(&src_id) {
                    let live = src.branch_taken.is_none() || node.edge_active(src);
                    painter.text(
                        g.mid + egui::vec2(8.0, -10.0),
                        egui::Align2::LEFT_BOTTOM,
                        b,
                        label_font,
                        if live {
                            readable_over(color, &[bare], 4.5)
                        } else {
                            subtle_ink()
                        },
                    );
                }
                // The unlink mark, on the link under the pointer.
                if self.hot_link == Some((src_id, node.id, k_idx)) {
                    unlink_mark(&painter, g.mid, k);
                }
            }
        }
        painter.set(straight_at, egui::Shape::Vec(straight));
        // Link mode: mark only the cards a link can go to, and dim the rest. Marking every card
        // said a cycle or a link that is already there would be taken, and refused it on drop.
        // What the dragged link would close a loop with, worked out once a frame: asked for
        // every card, the walk up from the source was nodes³ a frame (33 s at the end of a
        // chain of 5,000).
        let loops = self
            .linking
            .map(|src| crate::node::LinkFrom::new(&self.nodes, src));
        let from_note = self.linking_note().cloned();
        let linkable = |dst: &crate::node::PromptNode, src_id: usize| {
            if let Some(note) = &from_note {
                return crate::notelink::takes_note(dst, note);
            }
            dst.id != src_id
                && !dst.inputs.contains(&src_id)
                && !match &loops {
                    Some(l) if l.src == src_id => l.blocked(dst.id),
                    _ => crate::node::blocked_cycle(&self.nodes, dst.id, src_id),
                }
        };
        if let Some(src_id) = self.linking {
            for node in &self.nodes {
                if node.id == src_id {
                    continue;
                }
                if let Some(r) = node.last_rect {
                    let rr = egui::Rect::from_min_max(
                        egui::Pos2::new(r[0] - 3.0, r[1] - 3.0),
                        egui::Pos2::new(r[2] + 3.0, r[3] + 3.0),
                    );
                    if linkable(node, src_id) {
                        painter.rect_stroke(
                            rr,
                            egui::CornerRadius::same(14),
                            egui::Stroke::new(2.0_f32, lines.accent),
                            egui::StrokeKind::Middle,
                        );
                    } else {
                        painter.rect_stroke(
                            rr,
                            egui::CornerRadius::same(14),
                            egui::Stroke::new(1.0_f32, subtle_ink().gamma_multiply(0.5)),
                            egui::StrokeKind::Middle,
                        );
                    }
                }
            }
        }
        // Selected-card marker: shows what is picked even with the results panel closed.
        // One pass over the cards (finding each selected one in the list was k*n a frame).
        for node in self.nodes.iter().filter(|n| self.selected.contains(&n.id)) {
            if let Some(r) = node.last_rect {
                let rr = egui::Rect::from_min_max(
                    egui::Pos2::new(r[0] - 3.0, r[1] - 3.0),
                    egui::Pos2::new(r[2] + 3.0, r[3] + 3.0),
                );
                // A soft halo under the ring, so selection reads apart from running (violet)
                // and from the accent-colored links.
                painter.rect_stroke(
                    rr.expand(2.0),
                    egui::CornerRadius::same(16),
                    egui::Stroke::new(4.0_f32, lines.accent.gamma_multiply(0.25)),
                    egui::StrokeKind::Middle,
                );
                // Not white: the Light theme's canvas is white too.
                painter.rect_stroke(
                    rr,
                    egui::CornerRadius::same(14),
                    egui::Stroke::new(2.5_f32, lines.accent),
                    egui::StrokeKind::Middle,
                );
            }
        }
        if let (Some(note), Some(mouse)) = (&from_note, ctx.pointer_latest_pos()) {
            let op = out_port(self.note_box(note));
            let p0 = egui::pos2(op[0], op[1]);
            painter.line_segment([p0, mouse], egui::Stroke::new(2.0_f32, lines.accent));
        }
        // Link-mode temp line: from the source port to the cursor
        if let Some(src_id) = self.linking
            && let (Some(src), Some(mouse)) = (
                self.nodes.iter().find(|n| n.id == src_id),
                ctx.pointer_latest_pos(),
            )
            && let Some(sr) = src.last_rect
        {
            let op = out_port(sr);
            let p0 = egui::Pos2::new(op[0], op[1]);
            painter.line_segment([p0, mouse], egui::Stroke::new(2.0_f32, lines.accent));
            painter.circle_filled(p0, 4.0, lines.accent);
        }
        // Group title bars over the lines: a link drawn across a group's name hid it.
        for g in std::mem::take(&mut self.group_bars) {
            painter.rect_filled(
                g.bar,
                egui::CornerRadius {
                    nw: 10,
                    ne: 10,
                    sw: 0,
                    se: 0,
                },
                g.fill,
            );
            if let Some((galley, at, ink)) = g.title {
                painter
                    .with_clip_rect(g.bar.shrink2(egui::vec2(4.0, 0.0)).intersect(clip))
                    .galley(at, galley, ink);
            }
        }
        // Node ports (circles): output = filled right, input = outlined left.
        // Zoomed out, only the ports that are in use (or wanted now) are drawn: a ring on
        // every tile with no input was a hundred circles of noise.
        let mut port_hot = false;
        let ps = (z / crate::node::LAYOUT_ZOOM_FLOOR).clamp(0.35, 1.0);
        // Ports of cards off the screen are not drawn: at 5,000 cards, 20,000 circles a frame
        // even at 100% with a few cards in view.
        let port_clip = painter.clip_rect().expand(24.0);
        // Looked up once: with the pointer on the canvas every card's ports are gone through,
        // those off the screen too.
        let grad = crate::gradient::here(ctx);
        for node in &self.nodes {
            let Some(r) = node.last_rect else {
                continue;
            };
            let on_screen = port_clip.intersects(egui::Rect::from_min_max(
                egui::pos2(r[0], r[1]),
                egui::pos2(r[2], r[3]),
            ));
            if !on_screen && mouse.is_none_or(|m| !port_clip.contains(m)) {
                continue;
            }
            let op = out_port(r);
            let ip = in_port(r);
            let out_c = egui::Pos2::new(op[0], op[1]);
            let in_c = egui::Pos2::new(ip[0], ip[1]);
            let accent = crate::gradient::accent_in(grad, node.accent);
            let in_target = self
                .linking
                .is_some_and(|s| s != node.id && linkable(node, s));
            let near_out = mouse.is_some_and(|m| m.distance(out_c) < PORT_HIT);
            let near_in = mouse.is_some_and(|m| m.distance(in_c) < PORT_HIT);
            if near_out || near_in {
                port_hot = true;
            }
            let this_card = hovered_card == Some(node.id);
            // A tile a few dozen pixels tall shows the ports in use only while they are
            // wanted (pointer, link mode): the links already say what is linked there.
            let tiny = overview && r[3] - r[1] < 28.0;
            let wanted = this_card || in_target || near_out || self.linking == Some(node.id);
            let show_in = on_screen
                && (!overview || (node.link_count() > 0 && !tiny) || in_target || this_card);
            let show_out =
                on_screen && (!overview || (feeds.contains(&node.id) && !tiny) || wanted);
            if show_in {
                let in_r = if in_target { 8.0 } else { 6.0 } * ps;
                // Fill and ring as one shape.
                painter.add(egui::epaint::CircleShape {
                    center: in_c,
                    radius: in_r,
                    fill: if in_target {
                        pal.accent
                    } else {
                        Color32::WHITE
                    },
                    stroke: egui::Stroke::new(
                        2.0_f32 * ps,
                        if in_target { Color32::WHITE } else { accent },
                    ),
                });
                // Drop-target highlight: enlarge when the cursor is over the input port
                if in_target && near_in {
                    let ring = egui::Stroke::new(2.0_f32, lines.accent);
                    painter.circle_stroke(in_c, in_r + 4.0, ring);
                }
            }
            if show_out {
                let out_r = if near_out { 8.0 } else { 6.5 } * ps;
                painter.add(egui::epaint::CircleShape {
                    center: out_c,
                    radius: out_r,
                    fill: accent,
                    stroke: egui::Stroke::new(2.0_f32 * ps, Color32::WHITE),
                });
            }
        }
        // The notes' ports: each can be linked into a node. Zoomed out, only of the note
        // under the pointer, and not in a picture of the canvas unless linked.
        for note in &self.notes {
            let r = self.note_box(note);
            let boxed = egui::Rect::from_min_max(egui::pos2(r[0], r[1]), egui::pos2(r[2], r[3]));
            if !port_clip.intersects(boxed) {
                continue;
            }
            let [x, y] = out_port(r);
            let at = egui::pos2(x, y);
            let near = mouse.is_some_and(|m| m.distance(at) < PORT_HIT);
            let over = mouse.is_some_and(|m| boxed.contains(m));
            let linked = self.nodes.iter().any(|n| n.note_inputs.contains(&note.id));
            port_hot |= near;
            if !(near || over || linked || !overview && !self.shooting) {
                continue;
            }
            painter.add(egui::epaint::CircleShape {
                center: at,
                radius: if near { 8.0 } else { 6.5 } * ps,
                fill: pal.accent,
                stroke: egui::Stroke::new(2.0_f32 * ps, Color32::WHITE),
            });
        }
        if port_hot {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }

    /// Nodes that are running, waiting for a person or failed but out of view: one chip on
    /// each edge of the canvas they lie beyond, with counts; a click brings the first into
    /// view. Only a waiting node used to be announced (in the status bar).
    pub(crate) fn render_offscreen_marks(&mut self, ctx: &egui::Context) {
        if self.shooting {
            return;
        }
        let Some(cr) = self.central_rect else {
            return;
        };
        if self.modal_open() {
            return;
        }
        let lang = self.config.lang;
        let boxed =
            |r: [f32; 4]| egui::Rect::from_min_max(egui::pos2(r[0], r[1]), egui::pos2(r[2], r[3]));
        let canvas = boxed(cr);
        // Beside the assistant: a card right behind it is as good as out of view, and a chip
        // on the edge it covers could not be seen.
        let view = boxed(self.clear_view().unwrap_or(cr));
        let widget = self.assist.over.map(boxed);
        // [left, right, top, bottom]: (waiting, failed, running, (rank, node to go to))
        type Side = (usize, usize, usize, Option<(u8, usize)>);
        let mut sides: [Side; 4] = [(0, 0, 0, None); 4];
        for n in &self.nodes {
            let Some(r) = n.last_rect else {
                continue;
            };
            let waiting = self.approvals.contains_key(&n.id);
            let running = !waiting && self.pending.contains_key(&n.id);
            let failed = !waiting && !running && outcome(lang, &n.output) == Outcome::Error;
            if !(waiting || running || failed) {
                continue;
            }
            let rect = boxed(r);
            let seen = canvas.intersect(rect);
            if canvas.intersects(rect) && !widget.is_some_and(|w| w.contains_rect(seen)) {
                continue;
            }
            let c = rect.center();
            let side = if c.x < view.min.x {
                0
            } else if c.x > view.max.x {
                1
            } else if c.y < view.min.y {
                2
            } else {
                3
            };
            let s = &mut sides[side];
            s.0 += usize::from(waiting);
            s.1 += usize::from(failed);
            s.2 += usize::from(running);
            // Waiting first, then failed, then running: a failed card used to never take
            // the place of a running one found before it, so a red chip led to a running card.
            let rank = if waiting {
                0
            } else if failed {
                1
            } else {
                2
            };
            if s.3.is_none_or(|(best, _)| rank < best) {
                s.3 = Some((rank, n.id));
            }
        }
        let mut go = None;
        for (side, (waiting, failed, running, first)) in sides.into_iter().enumerate() {
            let Some((_, first)) = first else {
                continue;
            };
            let (arrow, pivot, at) = match side {
                0 => (
                    "←",
                    egui::Align2::LEFT_CENTER,
                    egui::pos2(view.min.x + 8.0, view.center().y),
                ),
                1 => (
                    "→",
                    egui::Align2::RIGHT_CENTER,
                    egui::pos2(view.max.x - 8.0, view.center().y),
                ),
                2 => (
                    "↑",
                    egui::Align2::CENTER_TOP,
                    egui::pos2(view.center().x, view.min.y + 8.0),
                ),
                _ => (
                    "↓",
                    egui::Align2::CENTER_BOTTOM,
                    egui::pos2(view.center().x, view.max.y - 60.0),
                ),
            };
            let mut parts = Vec::new();
            if waiting > 0 {
                parts.push(t(lang, "승인 대기 {n}").replace("{n}", &waiting.to_string()));
            }
            if failed > 0 {
                parts.push(t(lang, "오류 {n}").replace("{n}", &failed.to_string()));
            }
            if running > 0 {
                parts.push(t(lang, "실행 중 {n}").replace("{n}", &running.to_string()));
            }
            let fill = if waiting > 0 {
                WAIT_AMBER
            } else if failed > 0 {
                STOP_RED
            } else {
                RUN_BLUE
            };
            let label = format!("{arrow} {}", parts.join(" · "));
            let shown = egui::Area::new(Id::unique(("offscreen-mark", side)))
                .order(egui::Order::Foreground)
                .pivot(pivot)
                .fixed_pos(at)
                .show(ctx, |ui| {
                    ui.add(
                        egui::Button::new(egui::RichText::new(label).color(on_fill(fill)).strong())
                            .fill(fill)
                            .corner_radius(12.0),
                    )
                    .on_hover_text(t(lang, "화면 밖 노드로 이동"))
                    .clicked()
                });
            if shown.inner {
                go = Some(first);
            }
        }
        if let Some(id) = go {
            self.focus_node(id);
        }
    }

    /// Keeps the canvas's own tools under the windows and menus. egui brings what appears, or
    /// is pressed, to the front of its order: the minimap and the zoom bar come with the first
    /// card, and lay over the assistant that had just made it, over the box one writes in.
    pub(crate) fn tools_under_windows(&self, ctx: &egui::Context) {
        let mut tools = vec![
            Id::unique("minimap"),
            Id::unique("zoom-bar"),
            Id::unique("assist-dot"),
        ];
        tools.extend((0..4_usize).map(|side| Id::unique(("offscreen-mark", side))));
        // What floats in front of the cards now, from the back.
        let floating: Vec<egui::LayerId> = ctx.memory(|m| {
            m.layer_ids()
                .filter(|l| l.order == egui::Order::Foreground && m.areas().is_visible(l))
                .collect()
        });
        let is_tool = |l: &egui::LayerId| tools.contains(&l.id);
        let lowest = floating.iter().position(|l| !is_tool(l));
        let highest = floating.iter().rposition(is_tool);
        if lowest.zip(highest).is_none_or(|(other, tool)| tool < other) {
            return;
        }
        // All of them, so that they keep their order among themselves.
        for l in floating.into_iter().filter(|l| !is_tool(l)) {
            ctx.move_to_top(l);
        }
        ctx.request_repaint();
    }

    /// Zoom controls on the canvas's bottom-left corner: they lived only in the menu's
    /// "view" section, below the fold.
    pub(crate) fn render_zoom_bar(&mut self, ctx: &egui::Context) {
        // Not in a picture of the canvas.
        if self.shooting {
            return;
        }
        let Some(cr) = self.central_rect else {
            return;
        };
        // Nothing to zoom on an empty canvas; and under a dialog the bar would sit on top.
        let has_content =
            !self.nodes.is_empty() || !self.notes.is_empty() || !self.groups.is_empty();
        if self.modal_open() || !has_content {
            return;
        }
        let lang = self.config.lang;
        let pal = palette(self.config.theme);
        let shown = egui::Area::new(Id::unique("zoom-bar"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(egui::pos2(cr[0] + 10.0, cr[3] - 10.0))
            .show(ctx, |ui| {
                egui::Frame::default()
                    .fill(pal.window)
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        ui.visuals().widgets.inactive.bg_stroke.color,
                    ))
                    .shadow(ui.visuals().popup_shadow)
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if ui
                                .small_button("－")
                                .on_hover_text(t(lang, "축소 · Ctrl+−"))
                                .clicked()
                            {
                                self.zoom_step(1.0 / 1.2);
                            }
                            let pct = format!("{}%", (self.zoom * 100.0).round() as i32);
                            let pct_resp = ui
                                .add(
                                    egui::Button::new(egui::RichText::new(pct).monospace())
                                        .frame(false)
                                        .min_size(egui::vec2(44.0, 0.0)),
                                )
                                .on_hover_text(t(lang, "100%로 · Ctrl+0"));
                            // The origin to the view's corner: the view page had it.
                            pct_resp.context_menu(|ui| {
                                if ui.button(t(lang, "100%·원점")).clicked() {
                                    self.zoom_home();
                                    ui.close();
                                }
                            });
                            if pct_resp.clicked() {
                                self.zoom_reset();
                            }
                            if ui
                                .small_button("＋")
                                .on_hover_text(t(lang, "확대 · Ctrl+＋"))
                                .clicked()
                            {
                                self.zoom_step(1.2);
                            }
                            ui.separator();
                            if ui
                                .small_button(t(lang, "전체 보기"))
                                .on_hover_text(t(lang, "모든 노드가 들어오게 맞춥니다 · F"))
                                .clicked()
                            {
                                self.fit_view();
                            }
                            if ui
                                .selectable_label(self.show_minimap, t(lang, "미니맵"))
                                .on_hover_text(t(lang, "오른쪽 아래 전체 지도 켜기·끄기"))
                                .clicked()
                            {
                                self.show_minimap = !self.show_minimap;
                            }
                        });
                    });
            });
        let r = shown.response.rect;
        // The wheel over the bar is the bar's, not the canvas's; canvas keys still work.
        let r = [r.min.x, r.min.y, r.max.x, r.max.y];
        self.overlay_staging.push(r);
        self.zoom_bar_staging = Some(r);
    }

    pub(crate) fn render_minimap(&mut self, ctx: &egui::Context) {
        if self.shooting {
            return;
        }
        let pal = palette(self.config.theme);
        // ── Minimap (bottom-right): all nodes + current view ──
        // Foreground (above the cards) would also put it above dialogs: hide it while one is open.
        let has_content =
            !self.nodes.is_empty() || !self.notes.is_empty() || !self.groups.is_empty();
        if self.show_minimap
            && has_content
            && !self.modal_open()
            && let Some(cr) = self.central_rect
            && let Some(corner) = self.minimap_corner()
        {
            let z = self.zoom.max(crate::zoom::MIN_ZOOM);
            let c = self.canvas;
            let (mut bx0, mut by0, mut bx1, mut by1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            let mut rects: Vec<[f32; 4]> = Vec::new();
            for n in &self.nodes {
                let r = match n.last_rect {
                    Some(r) => [
                        (r[0] - c[0]) / z,
                        (r[1] - c[1]) / z,
                        (r[2] - c[0]) / z,
                        (r[3] - c[1]) / z,
                    ],
                    None => [n.pos[0], n.pos[1], n.pos[0] + 300.0, n.pos[1] + 200.0],
                };
                rects.push(r);
                bx0 = bx0.min(r[0]);
                by0 = by0.min(r[1]);
                bx1 = bx1.max(r[2]);
                by1 = by1.max(r[3]);
            }
            let lines = crate::gradient::Lines::on(pal.accent, &[pal.window]);
            // Each node's state on the map: waiting, running, failed, selected.
            let states: Vec<Option<Color32>> = self
                .nodes
                .iter()
                .map(|n| {
                    if self.approvals.contains_key(&n.id) {
                        Some(WAIT_AMBER)
                    } else if self.pending.contains_key(&n.id) {
                        Some(lines.run)
                    } else if outcome(self.config.lang, &n.output) == Outcome::Error {
                        Some(crate::theme::err_ink())
                    } else if self.selected.contains(&n.id) {
                        Some(lines.accent)
                    } else {
                        None
                    }
                })
                .collect();
            let frames: Vec<[f32; 4]> = self.groups.iter().map(|g| g.rect).collect();
            let note_boxes: Vec<([f32; 4], Color32)> = self
                .notes
                .iter()
                .map(|n| {
                    let [r, g, b] = n.color;
                    (
                        [
                            n.pos[0],
                            n.pos[1],
                            n.pos[0] + n.size[0],
                            n.pos[1] + n.size[1],
                        ],
                        Color32::from_rgb(r, g, b),
                    )
                })
                .collect();
            for r in frames.iter().chain(note_boxes.iter().map(|(r, _)| r)) {
                bx0 = bx0.min(r[0]);
                by0 = by0.min(r[1]);
                bx1 = bx1.max(r[2]);
                by1 = by1.max(r[3]);
            }
            // Include the current view as well.
            let vx = [(cr[0] - c[0]) / z, (cr[2] - c[0]) / z];
            let vy = [(cr[1] - c[1]) / z, (cr[3] - c[1]) / z];
            bx0 = bx0.min(vx[0]);
            by0 = by0.min(vy[0]);
            bx1 = bx1.max(vx[1]);
            by1 = by1.max(vy[1]);
            let bw = (bx1 - bx0).max(1.0);
            let bh = (by1 - by0).max(1.0);
            let map_w = 150.0_f32;
            let map_h = 100.0_f32;
            let sc = (map_w / bw).min(map_h / bh);
            let ow = bw * sc;
            let oh = bh * sc;
            // The canvas corner, not the window's: anchored to the screen it sat on top of
            // the results panel and the status bar. Foreground keeps it above the cards.
            egui::Area::new(Id::unique("minimap"))
                .order(egui::Order::Foreground)
                .pivot(egui::Align2::RIGHT_BOTTOM)
                .fixed_pos(egui::Pos2::from(corner))
                .show(ctx, |ui| {
                    egui::Frame::default()
                        .fill(pal.window)
                        .stroke(egui::Stroke::new(
                            1.5_f32,
                            ui.visuals().widgets.inactive.bg_stroke.color,
                        ))
                        .shadow(ui.visuals().window_shadow)
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            let lang = self.config.lang;
                            // The header row must not widen the map: in an area a
                            // right-to-left row takes all the width it can get.
                            ui.set_max_width(map_w);
                            ui.horizontal(|ui| {
                                ui.set_max_width(map_w);
                                ui.label(subtle(t(lang, "미니맵")).small());
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .small_button("－")
                                            .on_hover_text(t(
                                                lang,
                                                "미니맵 숨기기 (캔버스 왼쪽 아래 도구 막대에서 다시 켬)",
                                            ))
                                            .clicked()
                                        {
                                            self.show_minimap = false;
                                        }
                                    },
                                );
                            });
                            let (mr, resp) = ui.allocate_exact_size(
                                egui::vec2(map_w, map_h),
                                Sense::click_and_drag(),
                            );
                            // A name for screen readers: it was an unnamed picture.
                            resp.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::Role::Image,
                                    true,
                                    t(lang, "미니맵 — 누르거나 끌어 그곳으로 갑니다"),
                                )
                            });
                            // Block canvas wheel zoom over the minimap.
                            self.overlay_staging
                                .push([mr.min.x, mr.min.y, mr.max.x, mr.max.y]);
                            self.minimap_staging = Some([mr.min.x, mr.min.y, mr.max.x, mr.max.y]);
                            let ox = mr.min.x + (map_w - ow) / 2.0;
                            let oy = mr.min.y + (map_h - oh) / 2.0;
                            let mp = |x: f32, y: f32| {
                                egui::Pos2::new(ox + (x - bx0) * sc, oy + (y - by0) * sc)
                            };
                            for r in &frames {
                                ui.painter().rect_stroke(
                                    egui::Rect::from_min_max(mp(r[0], r[1]), mp(r[2], r[3])),
                                    2.0,
                                    egui::Stroke::new(1.0_f32, pal.faint),
                                    egui::StrokeKind::Middle,
                                );
                            }
                            // Nodes in a tint that reads on the map (pal.faint was 1.2:1 on
                            // white), in their state's color; notes behind them, toned down.
                            for (r, color) in &note_boxes {
                                ui.painter().rect_filled(
                                    egui::Rect::from_min_max(mp(r[0], r[1]), mp(r[2], r[3])),
                                    1.0,
                                    color.gamma_multiply(0.5),
                                );
                            }
                            let node_tint = mix(pal.window, pal.accent, 0.45);
                            for (r, state) in rects.iter().zip(&states) {
                                ui.painter().rect_filled(
                                    egui::Rect::from_min_max(mp(r[0], r[1]), mp(r[2], r[3])),
                                    2.0,
                                    state.unwrap_or(node_tint),
                                );
                            }
                            ui.painter().rect_stroke(
                                egui::Rect::from_min_max(mp(vx[0], vy[0]), mp(vx[1], vy[1])),
                                2.0,
                                egui::Stroke::new(2.0_f32, lines.accent),
                                egui::StrokeKind::Middle,
                            );
                            // The bounds include the view rect, so moving the view rescales the map.
                            // A drag keeps the mapping from its first frame; mapping through the
                            // live one made the view run away while the pointer stood still.
                            let map_key = Id::unique("minimap-drag-map");
                            let live = [bx0, by0, sc, ox, oy];
                            if resp.left_drag_started() {
                                ui.data_mut(|d| d.insert_temp(map_key, live));
                            }
                            let [mx0, my0, msc, mox, moy] = if resp.left_dragged() {
                                ui.data(|d| d.get_temp::<[f32; 5]>(map_key)).unwrap_or(live)
                            } else {
                                live
                            };
                            if (resp.clicked() || resp.left_dragged())
                                && let Some(mpos) = resp.interact_pointer_pos()
                            {
                                let px = mx0 + (mpos.x - mox) / msc;
                                let py = my0 + (mpos.y - moy) / msc;
                                let cx = (cr[0] + cr[2]) / 2.0;
                                let cy = (cr[1] + cr[3]) / 2.0;
                                self.canvas[0] = cx - px * self.zoom;
                                self.canvas[1] = cy - py * self.zoom;
                                self.mark_view_moved();
                            }
                        });
                });
        }
    }

    /// Results-row click layer: receives row clicks above the cards (Foreground).
    /// Card widgets swallow panel-area clicks, so rows themselves never get them.
    /// Skip rows buried under a modal (previous-frame overlay).
    /// Live results standalone window content: running status + view options + results.
    /// Redrawn every frame as the OS window body, so it is always current.
    pub(crate) fn render_results_window(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        let pal = palette(self.config.theme);
        let line = if self.pending.is_empty() {
            t(lang, "실행되면 여기에 실시간으로 모입니다").to_string()
        } else {
            format!("{} ({})", t(lang, "실행 중"), self.pending.len())
        };
        crate::gui::window_header(
            ui,
            &pal,
            crate::gui::Icon::Pulse,
            t(lang, "라이브 결과"),
            &line,
            |_| {},
        );
        // Running status (live).
        if !self.pending.is_empty() {
            let mut running: Vec<(String, u64)> = self
                .pending
                .iter()
                .filter_map(|(id, job)| {
                    let node = self.nodes.iter().find(|n| n.id == *id)?;
                    Some((node.title.clone(), job.started.elapsed().as_secs()))
                })
                .collect();
            running.sort();
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    egui::RichText::new(format!("{} ({})", t(lang, "실행 중"), running.len()))
                        .strong(),
                );
            });
            for (title, secs) in running {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(&title);
                    ui.label(subtle(format!("{secs}{}", t(lang, "초"))));
                });
            }
            ui.separator();
        }
        // View options.
        let text_cfg_before = (self.config.text_size, self.config.text_mono);
        // Three groups, not one wrapped row: what is shown, which ones, and how it reads.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            use crate::state::{ResultsWinFilter as F, ResultsWinMode as M};
            crate::gui::segmented(
                ui,
                &pal,
                &mut self.results_win_mode,
                &[
                    (M::PerNode, t(lang, "노드별")),
                    (M::Combined, t(lang, "합침")),
                ],
            );
            crate::gui::segmented(
                ui,
                &pal,
                &mut self.results_win_filter,
                &[
                    (F::All, t(lang, "전체")),
                    (F::Running, t(lang, "실행 중")),
                    (F::Errors, t(lang, "오류만")),
                ],
            );
            ui.menu_button(t(lang, "보기 옵션"), |ui| {
                ui.checkbox(&mut self.results_win_follow, t(lang, "자동 스크롤"));
                ui.checkbox(&mut self.results_win_wrap, t(lang, "자동 줄바꿈"));
                ui.separator();
                ui.label(subtle(t(lang, "글자 크기")));
                ui.add(egui::Slider::new(&mut self.config.text_size, 10.0..=28.0).suffix("px"));
                ui.checkbox(&mut self.config.text_mono, t(lang, "고정폭"));
            });
        });
        if (self.config.text_size, self.config.text_mono) != text_cfg_before {
            self.mark_dirty();
        }
        ui.separator();
        let follow = self.results_win_follow;
        let wrap = self.results_win_wrap;
        let busy = self.live_ai.job.is_some();
        let mut settings_changed = false;
        crate::liveai::watch_selection(ctx);
        // What "all results" offers: what changed, when any node changed.
        let all_offer = crate::liveai::Offer {
            changes: self.nodes.iter().any(crate::liveground::may_have_changes),
            ..Default::default()
        };
        let offer_for = |node: &crate::node::PromptNode| crate::liveai::Offer {
            error: crate::liveground::is_error_output(&node.output),
            changes: crate::liveground::may_have_changes(node),
            shown: &[],
        };
        // (node id or None for all results, the choice) of a right-click menu or AI button.
        let mut menu_act: Option<(Option<usize>, crate::liveai::MenuAct)> = None;
        // Bottom first: the panels take their room before the results fill the rest.
        egui::Panel::bottom("live-buttons")
            .frame(egui::Frame::NONE)
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.separator();
                ui.horizontal(|ui| {
                    if theme_button(ui, t(lang, "전체 복사"), pal.accent).clicked() {
                        ctx.copy_text(combined_results(&self.nodes));
                        self.status = t(lang, "전체 결과를 복사했습니다.").to_string();
                    }
                    let (act, changed) =
                        crate::liveai::ai_button(ui, lang, &mut self.config, busy, all_offer);
                    settings_changed |= changed;
                    if let Some(act) = act {
                        menu_act = Some((None, act));
                    }
                    if ui.button(t(lang, "닫기")).clicked() {
                        self.show_results_window = false;
                    }
                });
            });
        if busy || !self.live_ai.answers.is_empty() {
            egui::Panel::bottom("live-ai")
                .frame(egui::Frame::NONE)
                .resizable(true)
                .default_size(240.0)
                .min_size(90.0)
                .show(ui, |ui| {
                    ui.add_space(4.0);
                    ui.label(section_title(t(lang, "AI 분석")));
                    self.render_live_ai_settings(ui);
                    self.render_live_ai(ctx, ui, f32::INFINITY, false);
                });
        }
        match self.results_win_mode {
            crate::state::ResultsWinMode::Combined => {
                // Joined once per change, and only its end laid out (it follows new text).
                let all = cached_combined(ctx, &self.nodes, lang);
                let (text, note) = window_cut(lang, &all, true);
                let body = output_text(text, self.config.text_size, self.config.text_mono);
                output_frame(ctx).show(ui, |ui| {
                    egui::ScrollArea::both()
                        .auto_shrink([false, false])
                        .scroll_source(text_scroll_source())
                        .stick_to_bottom(follow)
                        .show(ui, |ui| {
                            if let Some(note) = &note {
                                ui.label(subtle(note.as_str()));
                            }
                            let label = if wrap {
                                ui.add(egui::Label::new(body).wrap().selectable(true))
                            } else {
                                ui.add(egui::Label::new(body).selectable(true))
                            };
                            let (act, changed) = crate::liveai::result_menu(
                                &label,
                                lang,
                                &mut self.config,
                                busy,
                                all_offer,
                                text,
                            );
                            settings_changed |= changed;
                            if let Some(act) = act {
                                menu_act = Some((None, act));
                            }
                        });
                });
            }
            crate::state::ResultsWinMode::PerNode => {
                let ids = self.filter_result_nodes(self.results_win_filter);
                // Like the results panel: a row out of sight whose height is known takes its
                // space only (every row laid out its whole answer every frame).
                let heights_id = Id::unique("live-results-row-heights");
                let known: HashMap<usize, f32> =
                    ctx.data(|d| d.get_temp(heights_id)).unwrap_or_default();
                let mut heights: HashMap<usize, f32> = HashMap::with_capacity(ids.len());
                let at: HashMap<usize, usize> = self
                    .nodes
                    .iter()
                    .enumerate()
                    .map(|(i, n)| (n.id, i))
                    .collect();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .scroll_source(text_scroll_source())
                    .stick_to_bottom(follow)
                    .show(ui, |ui| {
                        let view = ui.clip_rect().expand(200.0);
                        let guess = crate::rightpage::guess_height(ids.len(), known.values());
                        for id in ids {
                            let Some(node) = at.get(&id).and_then(|&i| self.nodes.get(i)) else {
                                continue;
                            };
                            let top = ui.cursor().min.y;
                            let measured = known.get(&id).copied();
                            if let Some(h) = measured.or(guess)
                                && (top + h < view.min.y || top > view.max.y)
                            {
                                // Measured with the gap after it, which the space gets again.
                                let gap = ui.spacing().item_spacing.y;
                                let space = (h - gap).max(0.0);
                                ui.allocate_space(egui::vec2(ui.available_width(), space));
                                heights.extend(measured.map(|h| (id, h)));
                                continue;
                            }
                            ui.horizontal(|ui| {
                                let dot = if node.enabled { "●" } else { "○" };
                                // The same states as the results list: an error or a skip
                                // is not one more blue "done".
                                ui.label(egui::RichText::new(dot).color(
                                    match outcome(lang, &node.output) {
                                        _ if !node.enabled => INK_SUB,
                                        Outcome::Error => crate::theme::err_ink(),
                                        Outcome::NotRun(_) => WAIT_AMBER,
                                        _ => COBALT,
                                    },
                                ));
                                result_title(ui, &node.title, 170.0);
                                if self.approvals.contains_key(&node.id) {
                                    ui.label(
                                        egui::RichText::new(t(lang, "⏸ 승인 대기"))
                                            .color(WAIT_AMBER),
                                    );
                                } else if self.pending.contains_key(&node.id) {
                                    ui.spinner();
                                    ui.label(subtle(t(lang, "생성 중…")));
                                } else if node.answer_cut() {
                                    ui.label(
                                        egui::RichText::new(t(lang, "출력 한도에서 잘린 답"))
                                            .color(WAIT_AMBER),
                                    );
                                }
                                if ui.button(t(lang, "복사")).clicked() {
                                    ctx.copy_text(node.output.clone());
                                    self.status =
                                        t(lang, "출력을 클립보드에 복사했습니다.").to_string();
                                }
                                if !node.output.is_empty() {
                                    let (act, changed) = crate::liveai::ai_button(
                                        ui,
                                        lang,
                                        &mut self.config,
                                        busy,
                                        offer_for(node),
                                    );
                                    settings_changed |= changed;
                                    if let Some(act) = act {
                                        menu_act = Some((Some(node.id), act));
                                    }
                                }
                            });
                            if let Some(path) = node.image_path.clone()
                                && let NodeImage::Ready(tex) =
                                    self.node_textures.load(ctx, node.id, &path)
                            {
                                output_frame(ctx).show(ui, |ui| {
                                    ui.add(
                                        egui::Image::new(&tex)
                                            .max_width(ui.available_width())
                                            .max_height(self.config.image_h),
                                    );
                                });
                            }
                            if node.output.is_empty() {
                                ui.label(subtle(t(lang, "(출력 없음)")));
                            } else {
                                let (shown, note) = window_cut(lang, &node.output, false);
                                let body = output_text(
                                    shown,
                                    self.config.text_size,
                                    self.config.text_mono,
                                );
                                output_frame(ctx).show(ui, |ui| {
                                    let label = if wrap {
                                        ui.add(egui::Label::new(body).wrap().selectable(true))
                                    } else {
                                        ui.add(egui::Label::new(body).selectable(true))
                                    };
                                    if let Some(note) = &note {
                                        ui.label(subtle(note.as_str()));
                                    }
                                    let (act, changed) = crate::liveai::result_menu(
                                        &label,
                                        lang,
                                        &mut self.config,
                                        busy,
                                        offer_for(node),
                                        shown,
                                    );
                                    settings_changed |= changed;
                                    if let Some(act) = act {
                                        menu_act = Some((Some(node.id), act));
                                    }
                                });
                                crate::gui::suggestion_chips(ui, lang, &node.output);
                            }
                            ui.separator();
                            heights.insert(id, (ui.cursor().min.y - top).max(1.0));
                        }
                    });
                ctx.data_mut(|d| d.insert_temp(heights_id, heights));
            }
        }
        if settings_changed {
            self.mark_dirty();
        }
        if let Some((id, act)) = menu_act {
            self.live_menu_act(ctx, id, act);
        }
    }

    pub(crate) fn render_result_jump_layer(&mut self, ctx: &egui::Context) {
        if self.result_row_rects.is_empty() {
            return;
        }
        let lang = self.config.lang;
        let mut jump_to: Option<usize> = None;
        egui::Area::new(Id::unique("result-jump-layer"))
            .order(egui::Order::Foreground)
            .movable(false)
            .show(ctx, |ui| {
                for (&id, r) in &self.result_row_rects {
                    if self
                        .overlay_rects
                        .iter()
                        .any(|o| rects_overlap(*r, *o, 0.0))
                    {
                        continue;
                    }
                    let rect =
                        egui::Rect::from_min_max(egui::pos2(r[0], r[1]), egui::pos2(r[2], r[3]));
                    let jump = ui.interact(rect, Id::unique(("result-jump", id)), Sense::click());
                    if jump.hovered() {
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if jump.clicked() {
                        jump_to = Some(id);
                    }
                    jump.on_hover_text(t(lang, "클릭: 노드로 이동"));
                }
            });
        if let Some(id) = jump_to {
            self.selected.clear();
            self.selected.insert(id);
            self.focus_node(id);
        }
    }

    pub(crate) fn render_cards(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        let pal = palette(self.config.theme);
        let zoom = self.zoom;
        let canvas = self.canvas;
        let (theme, canvas_bg) = (self.config.theme, self.config.canvas_bg);
        let canvas_fill = crate::gradient::Behind::new(theme, canvas_bg, self.central_rect);
        let lines = crate::gradient::lines(theme, canvas_bg);
        // ── Node cards ────────────────────────────────────────
        // What the cards ask for, done after the last one.
        let mut wants = crate::cardparts::Wants::default();
        let video_aids = self.video_aids();
        // Right-click menu choices. Applied after the loop.
        let mut menu_picks: Vec<(usize, NodeMenuPick)> = Vec::new();
        // Multi-select move: (dragged card, its position before, its step) in canvas coords.
        // The others follow after the loop.
        let mut group_move: Option<(usize, [f32; 2], [f32; 2])> = None;
        // Card ids dropped this frame. Declumped after the loop.
        let mut released: Vec<usize> = Vec::new();
        // Changed size only: the snap on release is for cards that moved.
        let mut resized: Vec<usize> = Vec::new();
        // Where each card sits in the list: a card that is drawn takes its sources' titles
        // and first lines from here (see `peers` below).
        let node_at: HashMap<usize, usize> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id, i))
            .collect();
        let mcp_online = !self.mcp.connected_names().is_empty();

        // Neighbor-rect snapshot for magnetic snap (avoids borrow conflicts)
        let neighbor_rects: Vec<(usize, [f32; 4])> = self
            .nodes
            .iter()
            .filter_map(|n| n.last_rect.map(|r| (n.id, r)))
            .collect();
        // Canvas rects for declumping (gesture start and drop both use this frame)
        let canvas_rects: Vec<(usize, [f32; 4])> = self
            .nodes
            .iter()
            .map(|n| {
                let [w, h] = n.canvas_size(self.zoom);
                (n.id, [n.pos[0], n.pos[1], n.pos[0] + w, n.pos[1] + h])
            })
            .collect();
        // A card's own area widget isn't clipped like its contents: a card panned under the menu
        // or the results panel took their clicks and wheel. Off the canvas, cards take no input
        // (a drag that started on the canvas keeps going).
        let cards_interactable = {
            let off_canvas = match (ctx.pointer_hover_pos(), self.central_rect) {
                (Some(p), Some(c)) => p.x < c[0] || p.x > c[2] || p.y < c[1] || p.y > c[3],
                _ => false,
            };
            !off_canvas || ctx.dragged_id().is_some()
        };
        let pressed_now = ctx.input(|i| i.pointer.any_pressed());
        let last_id = self.nodes.last().map(|n| n.id);
        let mut shown_now: std::collections::HashSet<usize> = Default::default();
        // Below this zoom a card's text no longer shrinks, so it is drawn as a plain tile at
        // its exact scaled size (fast, and cards no longer overlap their neighbours).
        let overview = zoom < crate::node::LAYOUT_ZOOM_FLOOR;
        // Tiles have no title field: an edit left on would block Escape and later grab the
        // keyboard when zooming back in.
        if overview {
            self.editing_title = None;
        }
        // A memo box that does not appear soon (card scrolled away, view changed) does not
        // keep its claim on the keyboard.
        if self.memo_focus.is_some() {
            self.memo_focus_wait = self.memo_focus_wait.saturating_add(1);
            if self.memo_focus_wait > 30 {
                self.memo_focus = None;
            }
        }
        let shown_z = zoom.max(crate::node::LAYOUT_ZOOM_FLOOR);
        // Visible canvas plus a margin; cards outside it are not laid out at all.
        let cull = self.central_rect.map(|c| {
            egui::Rect::from_min_max(egui::pos2(c[0], c[1]), egui::pos2(c[2], c[3])).expand(80.0)
        });
        let mut tile_moves: Vec<(usize, egui::Vec2)> = Vec::new();
        // Zoomed out, the tiles are drawn on the canvas's own layer and only their spots
        // take the pointer: an area (a layer) for each tile made the frame grow faster than
        // the canvas (37 ms at 5,000). Painted there before the links, they are lifted above
        // them once the links are drawn (`lift_tiles`).
        let canvas_layer = self.canvas_layer;
        let mut tiles_ui: Option<egui::Ui> = None;
        let mut tiles_from: Option<(egui::LayerId, usize)> = None;
        for index in 0..self.nodes.len() {
            let node_id = self.nodes[index].id;

            // Unlimited map: node positions are not confined to the window.
            // Find far-away cards via minimap, fit (F), or search jump.
            let origin = egui::Pos2::new(
                self.nodes[index].pos[0] * zoom + self.canvas[0],
                self.nodes[index].pos[1] * zoom + self.canvas[1],
            );
            let busy = self.pending.contains_key(&node_id);
            // An approval node is pending too, but it waits for a person: shown as waiting,
            // never as running.
            let waiting = self.approvals.contains_key(&node_id);
            let running = busy && !waiting;
            {
                let node = &mut self.nodes[index];
                let size = node.estimated_size();
                let scale = if overview { zoom } else { shown_z };
                let est =
                    egui::Rect::from_min_size(origin, egui::vec2(size[0] * scale, size[1] * scale));
                // A running card out of view is not laid out either: each one laid out its
                // growing answer every frame. One waiting for approval still is (rare, and
                // its buttons are what the person is looking for).
                let keep = waiting
                    || self.editing_title == Some(node_id)
                    || self.linking == Some(node_id)
                    // One card: its editor may be open. Ctrl+A on a big canvas laid out every card.
                    || (self.selected.len() == 1 && self.selected.contains(&node_id) && !overview);
                let on_screen = cull.is_none_or(|c| c.intersects(est));
                if overview || (!on_screen && !keep) {
                    // Links, the minimap and hit tests read last_rect: keep it exact.
                    node.last_rect = Some([est.min.x, est.min.y, est.max.x, est.max.y]);
                    // Its size is the estimate it was drawn from. Derived back from a tile
                    // it came out at 0.4x, and fit view, groups and free spots used that.
                    if node.size.is_none() || node.is_bare() {
                        node.size = Some(size);
                    }
                    if overview && on_screen {
                        if tiles_ui.is_none()
                            && let Some((layer, clip)) = canvas_layer
                        {
                            let from = ctx.graphics_mut(|g| g.entry(layer).next_idx().0);
                            tiles_from = Some((layer, from));
                            let mut ui = egui::Ui::new(
                                ctx.clone(),
                                Id::unique("overview-tiles"),
                                egui::UiBuilder::new().layer_id(layer).max_rect(clip),
                            );
                            ui.set_clip_rect(clip);
                            tiles_ui = Some(ui);
                        }
                        let Some(tiles) = tiles_ui.as_mut() else {
                            continue;
                        };
                        let selected = self.selected.contains(&node_id);
                        let cover = (node.picture_only && !node.title_only).then(|| {
                            let path = node.cover_path()?;
                            self.node_textures.load_for_tile(ctx, node_id, path)
                        });
                        if let Some(Some(tex)) = &cover {
                            node.cover_aspect = Some(tex.aspect_ratio().recip());
                        }
                        let (input, tile) = overview_tile(
                            tiles,
                            node,
                            cover,
                            est,
                            selected,
                            busy,
                            self.approvals.contains_key(&node_id),
                            self.central_rect,
                            cards_interactable,
                            pal,
                            lines,
                            canvas_fill,
                            lang,
                        );
                        // The same menu as the full card.
                        let menu = tile.contains_pointer() || tile.context_menu_opened();
                        if menu && self.linking.is_none() && !self.right_click_spent {
                            let info = NodeMenuInfo::of(node, busy, &self.selected);
                            if tile.secondary_clicked() && !selected {
                                self.selected.clear();
                                self.selected.insert(node_id);
                            }
                            let mut words = SymbolTextEdit {
                                text: &mut node.symbol_text,
                                armed: false,
                                typed: false,
                            };
                            tile.context_menu(|ui| {
                                let cfg = &self.config;
                                if let Some(p) = node_menu_ui(ui, info, &mut words, cfg) {
                                    menu_picks.push((node_id, p));
                                }
                            });
                            let (armed, typed) = (words.armed, words.typed);
                            wants.armed |= armed;
                            if typed {
                                wants.typed = true;
                                node.show_symbol_text();
                                self.dirty = true;
                            }
                        }
                        // Its edges, for the tile at hand only: three more spots on each of
                        // 5,000 tiles would cost more than the tiles do.
                        let picked = selected && self.selected.len() == 1;
                        let at_hand = tile.contains_pointer()
                            || picked
                            || ctx.dragged_id().is_some_and(|d| {
                                (0..3).any(|k| d == Id::unique(("tile-resize", node_id, k)))
                            });
                        if at_hand && cards_interactable && self.linking.is_none() {
                            let node = &mut self.nodes[index];
                            let view = self.central_rect;
                            let did = tile_resize(tiles, node, est, zoom, view, picked, lang);
                            if did.started {
                                wants.undo = true;
                                // On drop, only push neighbors newly overlapped by the growth.
                                let overlapped = overlapping_neighbours(&canvas_rects, &[node_id]);
                                self.drop_baseline = Some((vec![node_id], overlapped));
                            }
                            if did.changed {
                                self.dirty = true;
                                self.status = size_label(lang, node);
                            }
                            if did.stopped {
                                released.push(node_id);
                                resized.push(node_id);
                            }
                        }
                        if let Some(r) = input {
                            match r {
                                TileInput::Select(add) => {
                                    // In link mode a tile is the only target at this zoom.
                                    if let Some(src) = self.linking.filter(|s| *s != node_id) {
                                        wants.actions.push((node_id, NodeAction::LinkFrom(src)));
                                    } else {
                                        if add {
                                            self.picked.added = true;
                                        } else {
                                            self.picked.clear();
                                            self.selected.clear();
                                        }
                                        self.selected.insert(node_id);
                                    }
                                }
                                TileInput::Open => {
                                    wants.actions.push((node_id, NodeAction::ZoomTo))
                                }
                                TileInput::DragStart(add) => {
                                    wants.undo = true;
                                    if !self.selected.contains(&node_id) {
                                        if add {
                                            self.picked.added = true;
                                        } else {
                                            self.picked.clear();
                                            self.selected.clear();
                                        }
                                        self.selected.insert(node_id);
                                    }
                                }
                                TileInput::Drag(d) => tile_moves.push((node_id, d)),
                            }
                        }
                    }
                    continue;
                }
            }
            let grad = crate::gradient::here(ctx);
            let accent = crate::gradient::node_accent(ctx, self.nodes[index].accent);
            let radius = self.nodes[index].radius.px();
            // Read before the card borrows its node.
            let auto_left = self.auto_approve_left(self.nodes[index].id);
            // The titles and first lines of what this card reads, and every other card's
            // title while its "＋" list is open: for the cards drawn only. Copied for every
            // card every frame, they were 5,000 titles and answer cuts a frame.
            let source = |id: &usize| {
                node_at
                    .get(id)
                    .and_then(|i| self.nodes.get(*i))
                    .filter(|n| n.id == *id)
            };
            let peers: Vec<(usize, String)> = if self.link_add_open.contains(&node_id) {
                self.nodes.iter().map(|n| (n.id, n.title.clone())).collect()
            } else {
                self.nodes[index]
                    .inputs
                    .iter()
                    .take(LINK_ROWS_SHOWN)
                    .filter_map(|id| source(id).map(|n| (n.id, n.title.clone())))
                    .collect()
            };
            let peer_preview: HashMap<usize, String> = self.nodes[index]
                .inputs
                .iter()
                .take(LINK_ROWS_SHOWN)
                .filter_map(|id| source(id).map(|n| (n.id, n.output.chars().take(150).collect())))
                .collect();
            let has_after = {
                let id = self.nodes[index].id;
                self.nodes.iter().any(|n| n.inputs.contains(&id))
            };
            let node = &mut self.nodes[index];
            // constrain(false): the egui default (true) drags off-screen cards into the viewport,
            // piling them up at the edges. On an unlimited map pos is the truth, and
            // clamp_board / clamp_panel_x own the bounds at interaction time.
            // Card render clip: never covers the menu panel regardless of pan/spawn path.
            let clip = self.central_rect;
            // Own background color: text on it (plain, bold, secondary) is picked to read on
            // it (a dark pick in a light theme, or the other way round). Inputs and buttons
            // keep their own fills.
            let card_bg = node.card_bg.map(|[r, g, b]| Color32::from_rgb(r, g, b));
            let card_ink = card_bg.map(|bg| {
                let text = ctx
                    .global_style()
                    .visuals
                    .widgets
                    .noninteractive
                    .fg_stroke
                    .color;
                if contrast(text, bg) < 4.5 {
                    on_fill(bg)
                } else {
                    text
                }
            });
            let area_resp = crate::theme::with_subtle_on(card_bg.zip(card_ink), || {
                egui::Area::new(Id::unique(("prompt-node", node_id)))
                .movable(false)
                .constrain(false)
                .interactable(cards_interactable)
                .current_pos(origin)
                .show(ctx, |ui| {
                    // Titles and hints are not text to select: a press on them should drag the
                    // card / open title editing. Outputs opt back in with `.selectable(true)`.
                    ui.style_mut().interaction.selectable_labels = false;
                    let menu_info = NodeMenuInfo::of(node, busy, &self.selected);
                    // A right click that only ended link mode opens no menu.
                    let menu_on = self.linking.is_none() && !self.right_click_spent;
                    if let (Some(ink), Some(bg)) = (card_ink, card_bg) {
                        ui.visuals_mut().widgets.noninteractive.fg_stroke.color = ink;
                        tint_widgets_for_card(ui.visuals_mut(), bg, ink);
                    }
                    // Don't draw or hit-test outside the central view.
                    if let Some(c) = clip {
                        ui.set_clip_rect(egui::Rect::from_min_max(
                            egui::pos2(c[0], c[1]),
                            egui::pos2(c[2], c[3]),
                        ));
                    }
                    // Highlight running cards with a blue border so they are easy to spot.
                    let mut frame = card_frame_styled(ctx, accent, radius);
                    if let Some(bg) = card_bg {
                        frame = frame.fill(bg);
                    }
                    // Waiting, running and failed each show on the edge of the card, where
                    // a failure used to show only in the last line of it.
                    if waiting {
                        frame = frame.stroke(egui::Stroke::new(3.0_f32, WAIT_AMBER));
                    } else if running {
                        frame = frame.stroke(egui::Stroke::new(2.5_f32, lines.run));
                    } else if outcome(lang, &node.output) == Outcome::Error {
                        frame = frame.stroke(egui::Stroke::new(2.0_f32, crate::theme::err_ink()));
                    }
                    // Only its title, its prompt or its picture: no body.
                    let simple = node.prompt_only || node.picture_only;
                    let compact = node.title_only || simple;
                    let as_picture = node.picture_only && !node.title_only;
                    // Waiting for approval it needs its buttons, and the card under them.
                    let bare = node.is_bare() && !waiting;
                    if bare {
                        frame = egui::Frame::NONE;
                    }
                    // Card width grows/shrinks with wheel zoom and the width scale.
                    // No upper bound.
                    // Only a minimum so it never drops to 0 or below.
                    let width_scale = node.width_scale.max(crate::node::MIN_SCALE);
                    let card_w = (300.0 * width_scale * zoom).max(4.0);
                    // Narrower than its buttons need, all of the card's content shrinks with
                    // it. How much a whole card needs depends on the language and the mode:
                    // learned from a layout that came out wider than asked (below).
                    let need_key = need_key(node, lang, running, waiting);
                    let need = ctx
                        .data(|d| d.get_temp::<f32>(need_key))
                        .filter(|_| !compact)
                        .unwrap_or(crate::node::FIT_W);
                    let wide_fit = if bare {
                        1.0
                    } else {
                        (card_w / (need * zoom)).clamp(crate::node::MIN_SCALE, 1.0)
                    };
                    // Made lower than its rows, it shrinks too.
                    let fit = if bare {
                        1.0
                    } else {
                        let high = if node.title_only {
                            node.fold_scale.clamp(crate::node::MIN_SCALE, 1.0)
                        } else {
                            crate::node::squeeze(node.height_scale)
                        };
                        wide_fit * high
                    };
                    let z_ui = zoom.clamp(crate::node::LAYOUT_ZOOM_FLOOR, 2.5) * fit;
                    // The margins beside it go by the width alone: a card made lower keeps its
                    // width.
                    let margin = if bare { 0.0 } else { (10.0 * wide_fit).round() };
                    let margin_y = if bare { 0.0 } else { (10.0 * fit).round() };
                    frame = frame.inner_margin(egui::Margin::symmetric(
                        margin as i8,
                        margin_y as i8,
                    ));
                    let pad = margin * 2.0;
                    // Height on screen that one unit of the height scale is worth.
                    let mut height_per = if as_picture {
                        crate::node::PICTURE_H
                    } else {
                        crate::node::SIMPLE_PROMPT_H
                    } * z_ui;
                    let card = frame.show(ui, |ui| {
                        // The card's background, under everything drawn next: a right click
                        // on empty card space or plain text opens the node menu (widgets on
                        // top keep their own clicks).
                        let body = node.last_rect.map(|r| {
                            ui.interact(
                                egui::Rect::from_min_max(
                                    egui::pos2(r[0], r[1]),
                                    egui::pos2(r[2], r[3]),
                                ),
                                Id::unique(("card-body", node_id)),
                                Sense::click(),
                            )
                        });
                        let h_scale = node.height_scale.max(crate::node::MIN_SCALE);
                        if !bare {
                            ui.set_min_width(card_w - pad);
                            ui.set_max_width(card_w);
                        }
                        // Scale text and spacing with zoom: the card truly looks bigger.
                        // Clamp the range so text doesn't explode at extreme zoom.
                        {
                            let style = ui.style_mut();
                            for font in style.text_styles.values_mut() {
                                font.size *= z_ui;
                            }
                            style.spacing.item_spacing *= z_ui;
                            style.spacing.button_padding *= z_ui;
                            style.spacing.indent *= z_ui;
                            style.spacing.interact_size *= z_ui;
                            // Widths egui gives to a list, a slider and the like.
                            style.spacing.combo_width *= fit;
                            style.spacing.slider_width *= fit;
                            style.spacing.text_edit_width *= fit;
                            style.spacing.icon_width *= fit;
                            style.spacing.icon_width_inner *= fit;
                            style.spacing.icon_spacing *= fit;
                        }

                        // Title bar: the whole bar is a drag handle.
                        // Title input etc. are drawn later, so they take priority.
                        // Without click_and_drag, clicks and double-clicks never register
                        // (selection, title editing, and link completion would all die).
                        // Without a card the picture is the bar; a bar shows over it, where
                        // its name stands, only while the title is edited.
                        let editing = self.editing_title == Some(node_id);
                        let (bar_rect, bar) = if bare {
                            let [w, h] = node.bare_size();
                            let (r, pic) = ui.allocate_exact_size(
                                egui::vec2(w * zoom, h * zoom),
                                Sense::click_and_drag(),
                            );
                            let over = egui::Rect::from_min_size(
                                r.left_top() - egui::vec2(0.0, 38.0 * z_ui),
                                egui::vec2(300.0 * z_ui, 32.0 * z_ui),
                            );
                            (over, pic)
                        } else {
                            // A folded card made higher is a higher bar. One shrunk by its
                            // height has no least height of its own.
                            let least = 20.0
                                * if node.title_only {
                                    node.fold_scale.min(1.0)
                                } else {
                                    crate::node::squeeze(node.height_scale)
                                };
                            // With the card's margins, as many times as high.
                            let grown = if node.title_only {
                                (node.fold_scale - 1.0).max(0.0) * 52.0 * z_ui
                            } else {
                                0.0
                            };
                            ui.allocate_exact_size(
                                egui::vec2(
                                    ui.available_width(),
                                    (32.0 * z_ui).max(least) + grown,
                                ),
                                Sense::click_and_drag(),
                            )
                        };
                        // Light up blue on hover to show it can be grabbed.
                        // Must be drawn before the contents so it doesn't cover the text.
                        let bar_hot = !bare && (bar.hovered() || bar.left_dragged());
                        let (bar_fill, title_ink) = title_bar_colors(
                            card_bg,
                            card_ink,
                            palette(self.config.theme).soft,
                            bar_hot,
                            node.enabled,
                        );
                        // A card with no color of its own wears the gradient on its title bar.
                        let bar_grad = grad.filter(|_| !bare && card_bg.is_none());
                        if let Some(g) = bar_grad {
                            let top = egui::Rect::from_min_max(
                                bar_rect.min - egui::vec2(margin, margin_y),
                                bar_rect.max + egui::vec2(margin, 0.0),
                            );
                            let g = if node.enabled { *g } else { g.faded() };
                            let round = f32::from(radius);
                            ui.painter().add(g.shape(top, round, 0.0, 1.0));
                            if bar_hot {
                                let dark = Color32::from_black_alpha(48);
                                ui.painter().rect_filled(bar_rect, 6.0, dark);
                            }
                        } else if bar_hot {
                            ui.painter().rect_filled(
                                bar_rect,
                                egui::CornerRadius::same(6),
                                bar_fill,
                            );
                        }
                        if bare && editing {
                            ui.painter().rect_filled(bar_rect, 6.0, ui.visuals().window_fill);
                        }
                        // Three dots mark the handle instead of a glyph missing from the font
                        let grip = bar_rect.left_center();
                        for dy in [-5.0_f32, 0.0, 5.0].into_iter().filter(|_| !bare) {
                            ui.painter().circle_filled(
                                egui::Pos2::new(grip.x + 8.0, grip.y + dy * z_ui),
                                1.8 * z_ui,
                                if bar_grad.is_some() { Color32::WHITE } else { accent },
                            );
                        }
                        let title_ink = bar_grad.map(|_| Color32::WHITE).or(title_ink);
                        let white = bar_grad.map(|_| crate::theme::WhiteSubtle::on());
                        if !bare || editing {
                            // The words in the middle of a bar made higher.
                            let line = (32.0 * z_ui).max(20.0).min(bar_rect.height());
                            let row_rect = egui::Rect::from_center_size(
                                bar_rect.center(),
                                egui::vec2(bar_rect.width(), line),
                            );
                            let mut row = ui.new_child(egui::UiBuilder::new().max_rect(row_rect));
                            row.horizontal(|ui| {
                                ui.add_space(20.0);
                                let dot = if waiting {
                                    "⏸"
                                } else if node.enabled {
                                    "●"
                                } else {
                                    "○"
                                };
                                let dot_color = if waiting {
                                    WAIT_AMBER
                                } else if !node.enabled {
                                    match card_bg {
                                        Some(bg) => reads_on(INK_SUB, bg),
                                        None => legible(INK_SUB),
                                    }
                                } else {
                                    match outcome(lang, &node.output) {
                                        Outcome::Error => crate::theme::err_ink(),
                                        Outcome::NotRun(_) => WAIT_AMBER,
                                        _ => done_color(accent),
                                    }
                                };
                                // Folded, the body's spinner is hidden: it moves up here.
                                if running && compact {
                                    ui.spinner();
                                } else {
                                    let dot_color =
                                        bar_grad.map_or(dot_color, |_| Color32::WHITE);
                                    ui.label(egui::RichText::new(dot).color(dot_color).strong());
                                }
                                // Title: normally a label (edit via bar double-click), dimmed
                                // when OFF.
                                if self.editing_title == Some(node_id) {
                                    let edit = ui.add(
                                        egui::TextEdit::singleline(&mut node.title)
                                            .id(Id::unique(("card-title", node_id)))
                                            .desired_width(
                                                (card_w - 120.0 * z_ui)
                                                    .clamp(60.0 * z_ui, 150.0 * z_ui),
                                            )
                                            .hint_text(t(lang, "제목")),
                                    );
                                    // Grab focus once right after entering edit mode.
                                    // Otherwise typing won't register even with the box open.
                                    if self.title_focus_pending {
                                        edit.request_focus();
                                        self.title_focus_pending = false;
                                    }
                                    let before = Id::unique(("card-title-before", node_id));
                                    if edit.gained_focus() {
                                        let title = node.title.clone();
                                        ui.data_mut(|d| d.insert_temp(before, title));
                                    }
                                    if edit.changed() {
                                        wants.typed = true;
                                        self.touched.insert(node_id);
                                        self.dirty = true;
                                    }
                                    let escaped = ui.input(|i| i.key_pressed(egui::Key::Escape));
                                    let done = edit.lost_focus()
                                        || (edit.has_focus()
                                            && (escaped
                                                || ui.input(|i| i.key_pressed(egui::Key::Enter))));
                                    if done {
                                        // Esc takes the edit back; a blank title is no title.
                                        if (escaped || node.title.trim().is_empty())
                                            && let Some(old) =
                                                ui.data(|d| d.get_temp::<String>(before))
                                            {
                                                node.title = old;
                                            }
                                        self.editing_title = None;
                                    }
                                } else {
                                    let full = node.title.clone();
                                    let mut rt = egui::RichText::new(full.clone()).strong();
                                    // Bold text reads the theme's bright color, not ink.
                                    if let Some(ink) = title_ink {
                                        rt = rt.color(ink);
                                    }
                                    // As much of the title as the bar has room for, with "…":
                                    // it was cut at 15 characters on a card of any width.
                                    // Room is kept for what follows on the bar.
                                    let roomy_bar = card_w >= 250.0 * z_ui;
                                    let reserve = (28.0
                                        + match (roomy_bar, simple) {
                                            (true, false) => 86.0,
                                            (true, true) => 112.0,
                                            (false, true) => 26.0,
                                            (false, false) => 0.0,
                                        }
                                        + if self.touched.contains(&node_id) { 16.0 } else { 0.0 }
                                        + if self.runctl.retry.contains_key(&node_id) {
                                            70.0
                                        } else {
                                            0.0
                                        })
                                        * z_ui;
                                    let room = (ui.available_width() - reserve).max(40.0 * z_ui);
                                    ui.scope(|ui| {
                                        ui.set_max_width(room);
                                        ui.add(egui::Label::new(rt).truncate())
                                            .on_hover_text(full)
                                            .on_hover_text(t(
                                                lang,
                                                "드래그: 이동 · 더블클릭: 제목 편집 (F2)",
                                            ));
                                    });
                                }
                                // Unsaved-changes marker
                                if self.touched.contains(&node_id) {
                                    let color = bar_grad.map_or_else(
                                        || crate::theme::warn_ink(ui),
                                        |_| crate::theme::WARN_ON_DARK,
                                    );
                                    ui.label(egui::RichText::new("●").color(color).strong())
                                    .on_hover_text(t(lang, "저장되지 않은 변경 있음"));
                                }
                                // A narrow card keeps only the fold button in its bar: the rest
                                // ran past the border (double-click still edits the title).
                                let roomy = card_w >= 250.0 * z_ui;
                                // Folded and running: the time so far, where the run count was.
                                let folded_job = self
                                    .pending
                                    .get(&node_id)
                                    .filter(|_| compact && !waiting);
                                if (roomy && !simple) || folded_job.is_some() {
                                    ui.label(subtle(match folded_job {
                                        Some(job) => format!(
                                            "{}{}",
                                            job.started.elapsed().as_secs(),
                                            t(lang, "초")
                                        ),
                                        None => t(lang, "{}회")
                                            .replace("{}", &node.run_count.to_string()),
                                    }));
                                }
                                // How it ended, in the title bar: the badge at the card's
                                // bottom was out of sight on a tall card.
                                if !busy {
                                    let ended = match outcome(lang, &node.output) {
                                        Outcome::Error => {
                                            Some((t(lang, "오류"), crate::theme::err_ink()))
                                        }
                                        Outcome::NotRun(label) => Some((label, WAIT_AMBER)),
                                        _ => None,
                                    };
                                    if let Some((word, color)) = ended {
                                        let color = bar_grad.map_or(color, |_| Color32::WHITE);
                                        ui.label(
                                            egui::RichText::new(word).color(color).small().strong(),
                                        );
                                    }
                                }
                                if let Some(wait) = self.runctl.retry.get(&node_id) {
                                    let left = wait
                                        .due
                                        .saturating_duration_since(std::time::Instant::now())
                                        .as_secs();
                                    ui.label(
                                        egui::RichText::new(
                                            t(lang, "재시도 {n}초").replace("{n}", &left.to_string()),
                                        )
                                        .color(bar_grad.map_or(RUN_BLUE, |_| Color32::WHITE))
                                        .small(),
                                    )
                                    .on_hover_text(t(
                                        lang,
                                        "일시적인 오류라 잠시 뒤 자동으로 다시 시도합니다",
                                    ));
                                } else if node.reused && roomy {
                                    ui.label(subtle("↺")).on_hover_text(t(
                                        lang,
                                        "바뀐 것이 없어 지난 답을 다시 썼습니다",
                                    ));
                                }
                                // The simple card has no other place for these two.
                                if simple {
                                    // A picture has its own, larger one.
                                    let run = (!as_picture).then(|| ui.add_enabled(
                                        node.enabled && !busy,
                                        egui::Button::new("▶").small(),
                                    ));
                                    let hint = run_hint(lang, node.enabled, waiting, busy);
                                    if run.is_some_and(|run| {
                                        run.on_hover_text(hint)
                                            .on_disabled_hover_text(hint)
                                            .clicked()
                                    }) {
                                        wants.actions.push((node_id, NodeAction::Run));
                                    }
                                    if roomy
                                        && ui
                                            .small_button(t(lang, "펼치기"))
                                            .on_hover_text(t(lang, "카드 전체 보기"))
                                            .clicked()
                                    {
                                        node.set_view(crate::node::CardView::Whole);
                                        self.dirty = true;
                                    }
                                }
                                // Title edit button (same action as bar double-click)
                                if roomy
                                    && !simple
                                    && ui
                                        .small_button(t(lang, "편집"))
                                        .on_hover_text(t(lang, "제목을 편집합니다"))
                                        .clicked()
                                {
                                    wants.armed = true;
                                    self.editing_title = Some(node_id);
                                    self.title_focus_pending = true;
                                }
                                // Title-only fold/unfold
                                let fold = if node.title_only { "+" } else { "-" };
                                if ui
                                    .small_button(fold)
                                    .on_hover_text(t(lang, "제목만 표시 전환"))
                                    .clicked()
                                {
                                    node.title_only = !node.title_only;
                                    self.dirty = true;
                                }
                            });
                        }
                        drop(white);
                        // The picture. All of it is a handle like the title bar: a click
                        // selects, a drag moves the card.
                        let mut opened_by_picture = false;
                        let bar = if as_picture {
                            let (r, pic) = if bare {
                                (bar.rect, bar.clone())
                            } else {
                                let height = crate::node::PICTURE_H * h_scale * z_ui;
                                ui.allocate_exact_size(
                                    egui::vec2(card_w, height),
                                    Sense::click_and_drag(),
                                )
                            };
                            let image = node
                                .cover_path()
                                .map(str::to_string)
                                .map(|path| self.node_textures.load(ctx, node_id, &path));
                            let tex = match &image {
                                Some(NodeImage::Ready(tex)) => Some(tex),
                                _ => None,
                            };
                            if let Some(tex) = tex {
                                node.cover_aspect = Some(tex.aspect_ratio().recip());
                            }
                            let behind = card_bg.unwrap_or(ui.visuals().window_fill);
                            // In a frame the words have a line of it, under the picture.
                            let words = !node.symbol_text.is_empty();
                            let whole = r;
                            let mut r = r;
                            if words && !bare {
                                let back = cover_back(ctx, node, behind);
                                ui.painter().rect_filled(whole, 6.0, back);
                                r.max.y -= (SYMBOL_TEXT * 1.8 * z_ui).min(r.height() * 0.5);
                                let ink = on_fill(back);
                                let mut job = egui::text::LayoutJob::simple(
                                    node.symbol_text.clone(),
                                    egui::FontId::proportional(SYMBOL_TEXT * z_ui),
                                    ink,
                                    (r.width() - 12.0 * z_ui).max(8.0),
                                );
                                job.wrap.max_rows = 1;
                                job.wrap.break_anywhere = true;
                                job.wrap.overflow_character = Some('…');
                                let galley = ui.painter().layout_job(job);
                                let line = egui::Rect::from_min_max(
                                    egui::pos2(whole.left(), r.bottom()),
                                    whole.max,
                                );
                                let at = line.center() - galley.size() / 2.0;
                                ui.painter().galley(at, galley, ink);
                            }
                            paint_cover(ui.painter(), r, tex, node, behind, bare);
                            let at_hand =
                                ui.rect_contains_pointer(r) || self.selected.contains(&node_id);
                            if bare {
                                let p = ui.painter();
                                let width = r.width().max(150.0 * z_ui);
                                let (top, foot) = (r.center_top(), r.center_bottom());
                                // The title's box comes there while it is edited.
                                if !editing {
                                    let (size, back) = (NAME_TEXT * z_ui, canvas_fill.at(top));
                                    paint_name(p, top, width, node, size, back);
                                }
                                let (size, back) = (SYMBOL_TEXT * z_ui, canvas_fill.at(foot));
                                paint_symbol_text(p, foot, width, node, size, back);
                                bare_mark(p, r, node, z_ui, lang);
                                // Its title bar, where the wait shows, is not drawn.
                                if let Some(wait) = self.runctl.retry.get(&node_id) {
                                    let left = wait
                                        .due
                                        .saturating_duration_since(std::time::Instant::now())
                                        .as_secs();
                                    paint_retry_wait(ui.painter(), r, left, z_ui, lang);
                                }
                            }
                            let note = match &image {
                                Some(NodeImage::Loading) => t(lang, "(이미지 불러오는 중…)"),
                                Some(NodeImage::Missing) => t(lang, "(이미지를 찾을 수 없음)"),
                                _ => "",
                            };
                            if !note.is_empty() {
                                let ink = ui.visuals().text_color();
                                ui.painter().with_clip_rect(r.intersect(ui.clip_rect())).text(
                                    r.center_top() + egui::vec2(0.0, 6.0 * z_ui),
                                    egui::Align2::CENTER_TOP,
                                    note,
                                    egui::FontId::proportional(12.0 * z_ui),
                                    ink,
                                );
                            }
                            // With no card its button comes when it is wanted.
                            let press = (!bare || at_hand || busy).then(|| {
                                let state = (busy, waiting, bare);
                                cover_overlay(ui, r, node, state, z_ui, pal.accent, lang)
                            });
                            match press.flatten() {
                                Some(CoverPress::Run) => {
                                    wants.actions.push((node_id, NodeAction::Run));
                                }
                                Some(CoverPress::Cancel) => {
                                    wants.actions.push((node_id, NodeAction::Cancel));
                                }
                                Some(CoverPress::PickImage) => {
                                    self.file_dialogs.ask(FileFor::CardImage(node_id), lang);
                                }
                                None => {}
                            }
                            opened_by_picture = pic.double_clicked();
                            if opened_by_picture
                                && self.linking.is_none()
                                && node.enabled
                                && !busy
                            {
                                wants.actions.push((node_id, NodeAction::Run));
                            }
                            let tip = t(lang, "더블클릭: 실행 · 드래그: 이동 · 우클릭: 메뉴");
                            let words: String = node.output.trim().chars().take(400).collect();
                            let tip = if words.is_empty() {
                                tip.to_string()
                            } else {
                                format!("{words}\n\n{tip}")
                            };
                            bar.union(pic.on_hover_text(tip))
                        } else {
                            bar
                        };
                        // Right click on the title bar or the card's background: node menu.
                        // A card outside the selection becomes the selection first.
                        if menu_on {
                            for resp in [Some(&bar), body.as_ref()].into_iter().flatten() {
                                if resp.secondary_clicked() && !self.selected.contains(&node_id) {
                                    self.selected.clear();
                                    self.selected.insert(node_id);
                                }
                                let mut words = SymbolTextEdit {
                                    text: &mut node.symbol_text,
                                    armed: false,
                                    typed: false,
                                };
                                resp.context_menu(|ui| {
                                    let cfg = &self.config;
                                    if let Some(p) = node_menu_ui(ui, menu_info, &mut words, cfg) {
                                        menu_picks.push((node_id, p));
                                    }
                                });
                                let (armed, typed) = (words.armed, words.typed);
                                wants.armed |= armed;
                                if typed {
                                    wants.typed = true;
                                    node.show_symbol_text();
                                    self.dirty = true;
                                }
                            }
                        }
                        // Bar double-click edits the title (doesn't conflict with drag)
                        if bar.double_clicked() && !opened_by_picture && self.linking.is_none() {
                            wants.armed = true;
                            self.editing_title = Some(node_id);
                            self.title_focus_pending = true;
                        }
                        if bar.left_dragged() {
                            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                            let d = bar.drag_delta();
                            let size = node.last_rect.map(|r| [r[2] - r[0], r[3] - r[1]]);

                            let pre = node.pos;
                            // Accumulates the pointer movement on the unsnapped position and snaps
                            // from that each frame. Adding this frame's movement to the already
                            // snapped position pulled the card back every frame (it stuck to edges).
                            let free_key = egui::Id::unique(("card-drag-free", node_id));
                            let mut free = if bar.left_drag_started() {
                                pre
                            } else {
                                ctx.data(|m| m.get_temp::<[f32; 2]>(free_key))
                                    .unwrap_or(pre)
                            };
                            free[0] += d.x / zoom;
                            free[1] += d.y / zoom;
                            node.pos = free;
                            // Magnetic snap to neighbor card corners (screen coordinates)
                            let size = size.unwrap_or([320.0, 420.0]);
                            let screen_origin = [
                                node.pos[0] * zoom + canvas[0],
                                node.pos[1] * zoom + canvas[1],
                            ];
                            // The cards of a dragged selection move with it: snapping to one
                            // pulled the card toward where its follower stood last frame.
                            let group = self.selected.contains(&node_id) && self.selected.len() > 1;
                            let others: Vec<[f32; 4]> = neighbor_rects
                                .iter()
                                .filter(|(id, _)| *id != node_id)
                                .filter(|(id, _)| !(group && self.selected.contains(id)))
                                .map(|(_, r)| *r)
                                .collect();
                            // Scale the threshold with zoom (else it jumps the moment you grab while zoomed out).
                            let snapped = magnetic_snap(screen_origin, size, &others, 10.0 * zoom);
                            node.pos = [
                                (snapped[0] - canvas[0]) / zoom,
                                (snapped[1] - canvas[1]) / zoom,
                            ];
                            let snapped_pos = node.pos;
                            // One-sided guard: a wall inside, free outside (must not snap in the moment you grab).
                            let board = self.config.board_limit();
                            node.pos = clamp_board_step(
                                pre,
                                node.pos,
                                [size[0] / zoom, size[1] / zoom],
                                board,
                            );
                            node.pos = clamp_panel_x_step(
                                pre,
                                node.pos,
                                size[0],
                                self.central_rect,
                                self.canvas,
                                zoom,
                            );
                            // A wall (board/panel) stops the free position too, so moving back
                            // responds at once instead of first unwinding the overshoot.
                            if node.pos != snapped_pos {
                                free = node.pos;
                            }
                            ctx.data_mut(|m| m.insert_temp(free_key, free));
                            // The others follow the card as it landed (after snapping and
                            // walls), or the selection's shape drifts.
                            if self.selected.contains(&node_id)
                                && (self.selected.len() > 1 || !self.picked.is_empty())
                            {
                                let step = [node.pos[0] - pre[0], node.pos[1] - pre[1]];
                                group_move = Some((node_id, pre, step));
                            }
                            self.status = t(lang, "'{}' 이동 중…").replace("{}", &node.title);
                        } else if bar.hovered() {
                            ctx.set_cursor_icon(egui::CursorIcon::Grab);
                        }
                        if bar.left_drag_started() {
                            // Gesture-start snapshot: taken once after the loop.
                            wants.undo = true;
                            // If the grabbed card is outside the selection, move the selection here.
                            if self.linking.is_none() && !self.selected.contains(&node_id) {
                                let shift = ctx.input(|i| i.modifiers.shift);
                                if shift {
                                    self.picked.added = true;
                                } else {
                                    self.picked.clear();
                                    self.selected.clear();
                                }
                                self.selected.insert(node_id);
                            }
                            // For drop declumping: record currently overlapping neighbors (only push new overlaps).
                            let sel_here: Vec<usize> =
                                if self.selected.len() > 1 && self.selected.contains(&node_id) {
                                    self.selected.iter().copied().collect()
                                } else {
                                    vec![node_id]
                                };
                            let overlapped = overlapping_neighbours(&canvas_rects, &sel_here);
                            self.drop_baseline = Some((sel_here, overlapped));
                            wants.actions.push((node_id, NodeAction::Front));
                        }
                        // No grid snap at drop: if the card jumped the moment you let go,
                        // interaction would feel stiff.
                        // Magnetic snap during drag already handles alignment.
                        if bar.left_drag_stopped() {
                            released.push(node_id);
                            self.dirty = true;
                        }
                        // Normal title-bar click = select node.
                        // Force-opening the results panel would jump the layout and
                        // break the editing flow, so select only and leave the panel alone.
                        // Shift+click toggles multi-select.
                        if self.linking.is_none() && bar.clicked() {
                            let shift = ctx.input(|i| i.modifiers.shift);
                            if shift {
                                self.picked.added = true;
                                if !self.selected.remove(&node_id) {
                                    self.selected.insert(node_id);
                                }
                            } else {
                                self.picked.clear();
                                if self.selected.len() != 1 || !self.selected.contains(&node_id) {
                                    self.selected.clear();
                                    self.selected.insert(node_id);
                                }
                            }
                        }
                        // Link mode: clicking this title bar makes it the link target.
                        if self.linking.is_some() && bar.clicked()
                            && let Some(src) = self.linking {
                                if src == node_id {
                                    wants.actions.push((node_id, NodeAction::DisarmLink));
                                } else {
                                    wants.actions.push((node_id, NodeAction::LinkFrom(src)));
                                }
                            }
                        // While a link is armed, show a prominent connect button.
                        // Same action as a title-bar click, so pressing anywhere connects.
                        if !bare
                            && self.linking.is_some_and(|s| s != node_id)
                            && ui
                                .add_sized(
                                    [ui.available_width(), 28.0 * z_ui],
                                    egui::Button::new(
                                        egui::RichText::new(t(lang, "← 이 노드에 연결")).strong(),
                                    ),
                                )
                                .on_hover_text(t(lang, "누르면 바로 연결됩니다"))
                                .clicked()
                            && let Some(src) = self.linking {
                                wants.actions.push((node_id, NodeAction::LinkFrom(src)));
                            }
                        // Representative-image thumbnail (also shown in title-only mode)
                        let video = node.mode == NodeMode::WebVideo
                            && !node.title_only
                            && !as_picture;
                        if video {
                            let image = node
                                .image_path
                                .as_ref()
                                .map(|path| self.node_textures.load(ctx, node_id, path));
                            let mut panel = crate::webvideo_ui::Panel {
                                at: "card",
                                scale: z_ui,
                                lang,
                                eyes: crate::webvideo_ui::eyes(node, &self.config, video_aids),
                                videos: &mut self.videos,
                            };
                            let width = card_w - pad;
                            let mut act = panel.picture(ui, node, image, width);
                            let link = panel.link(ui, node, width);
                            act = act.or(panel.reader(ui, node));
                            let part = if compact {
                                Default::default()
                            } else {
                                panel.part(ui, node)
                            };
                            wants.actions.extend(act.map(|a| (node_id, NodeAction::Video(a))));
                            wants.armed |= link.armed || part.armed;
                            if link.typed || part.typed {
                                wants.typed = true;
                                self.touched.insert(node_id);
                                self.dirty = true;
                            }
                        }
                        if let Some(path) = node
                            .image_path
                            .clone()
                            .filter(|_| (!simple || node.title_only) && !video)
                        {
                            match self.node_textures.load(ctx, node_id, &path) {
                                NodeImage::Ready(tex) => {
                                    // Cap the height so tall portrait images don't take over the card.
                                    ui.add(
                                        egui::Image::new(&tex)
                                            .max_width(card_w - pad)
                                            .max_height(180.0 * z_ui),
                                    );
                                }
                                NodeImage::Loading => {
                                    ui.label(subtle(t(lang, "(이미지 불러오는 중…)")));
                                }
                                NodeImage::Missing => {
                                    ui.label(subtle(t(lang, "(이미지를 찾을 수 없음)")));
                                }
                            }
                        }
                        if compact && self.approvals.contains_key(&node_id) {
                            let held = self.runctl.held.contains_key(&node_id);
                            if let Some((_, draft, paths)) = self.approvals.get_mut(&node_id) {
                                for path in paths.iter() {
                                    ui.label(
                                        t(lang, "저장 위치: {path}")
                                            .replace("{path}", &path.display().to_string()),
                                    );
                                }
                                // What is to be approved, as on the whole card: a simple or a
                                // picture card showed the two buttons alone, for a draft nobody
                                // could read. Folded to its title, a card stays one line.
                                if !node.title_only {
                                    let width = card_w - pad * 1.4;
                                    let shown = approval_draft(
                                        ui,
                                        node_id,
                                        draft,
                                        held,
                                        width,
                                        &mut wants.zones,
                                        lang,
                                    );
                                    if shown.changed() && auto_left.is_some() {
                                        wants.actions.push((node_id, NodeAction::PauseAuto));
                                    }
                                }
                            }
                            ui.horizontal_wrapped(|ui| {
                                let state = if held { "실행 전 확인" } else { "승인 대기 중" };
                                ui.label(
                                    egui::RichText::new(t(lang, state))
                                        .color(warn_ink(ui))
                                        .strong(),
                                );
                                if ui.small_button(t(lang, "승인")).clicked() {
                                    wants.actions.push((node_id, NodeAction::Decide(true)));
                                }
                                if ui.small_button(t(lang, "거절")).clicked() {
                                    wants.actions.push((node_id, NodeAction::Decide(false)));
                                }
                                if !held
                                    && ui
                                        .small_button(t(lang, "편집"))
                                        .on_hover_text(t(lang, "승인 전에 초안을 글·표로 고칩니다"))
                                        .clicked()
                                {
                                    wants.actions.push((node_id, NodeAction::EditDraft));
                                }
                            });
                            if auto_approve_line(ui, lang, auto_left) {
                                wants.actions.push((node_id, NodeAction::PauseAuto));
                            }
                        }
                        if node.prompt_only && !node.title_only && !as_picture {
                            let height = crate::node::SIMPLE_PROMPT_H * h_scale * z_ui;
                            let (resp, zone) =
                                prompt_editor(ui, node, card_w - pad, height, lang);
                            wants.zones.extend(zone.map(|r| (node_id, r)));
                            wants.armed |= resp.gained_focus();
                            if resp.changed() {
                                wants.typed = true;
                                self.touched.insert(node_id);
                                self.dirty = true;
                            }
                        }
                        if !compact {
                            ui.separator();
                            // Click the memo to edit it where it sits; leaving the box shows
                            // the note again.
                            let memo_field = Id::unique(("card-memo-face", node_id));
                            let memo_wanted = self.memo_focus == Some(node_id);
                            // Pressing the box's own scrollbar takes the focus; the editor
                            // must stay for the drag and get it back.
                            let memo_bar = memo_field.with("scroll-rect");
                            let held_on_bar = ui
                                .input(|i| {
                                    i.pointer
                                        .primary_down()
                                        .then(|| i.pointer.press_origin())
                                        .flatten()
                                })
                                .zip(
                                    ui.data(|d| d.get_temp::<Option<egui::Rect>>(memo_bar))
                                        .flatten(),
                                )
                                .is_some_and(|(at, r)| r.contains(at));
                            let memo_editing = memo_wanted
                                || held_on_bar
                                || ui.memory(|m| m.has_focus(memo_field));
                            // The bar's rect is the editor's: kept after it closed, a press
                            // at that old spot brought the editor back and took the keyboard.
                            if !memo_editing {
                                ui.data_mut(|d| d.remove::<Option<egui::Rect>>(memo_bar));
                            }
                            if memo_editing || !node.memo.trim().is_empty() {
                                let base = ui.style().text_styles[&egui::TextStyle::Body].size;
                                let font = self.memo_fonts.font_id(
                                    ui.ctx(),
                                    &node.memo_style,
                                    base,
                                    z_ui,
                                );
                                if memo_editing {
                                    let (resp, overflow) = memo_editor(
                                        ui,
                                        &mut node.memo,
                                        &mut node.memo_style,
                                        font,
                                        card_w - pad,
                                        memo_field,
                                        t(lang, "나만 보는 메모 (모델에 보내지 않음)"),
                                    );
                                    let memo = crate::memofont::MemoTarget::Card(node_id);
                                    crate::memofont::keep_selection(ui, memo, &resp);
                                    if memo_wanted || held_on_bar {
                                        resp.request_focus();
                                        self.memo_focus = None;
                                    }
                                    // Only the scroll bar's strip at the box's right edge: the
                                    // whole box matched presses on the text too.
                                    let strip = overflow.map(|r| {
                                        let s = &ui.spacing().scroll;
                                        let margins = s.bar_inner_margin + s.bar_outer_margin;
                                        let w = s.bar_width + margins;
                                        egui::Rect::from_min_max(
                                            egui::pos2(r.right() - w, r.top()),
                                            egui::pos2(r.right() + w, r.bottom()),
                                        )
                                    });
                                    ui.data_mut(|d| d.insert_temp(memo_bar, strip));
                                    if resp.gained_focus() {
                                        wants.armed = true;
                                    }
                                    if resp.changed() {
                                        wants.typed = true;
                                        self.touched.insert(node_id);
                                        self.dirty = true;
                                    }
                                    // Only an overflowing box keeps the wheel from zooming.
                                    if let Some(r) = overflow {
                                        wants.zones
                                            .push((node_id, [r.min.x, r.min.y, r.max.x, r.max.y]));
                                    }
                                } else {
                                    let note = memo_note(
                                        ui,
                                        &node.memo,
                                        &node.memo_style,
                                        font,
                                        card_w - pad,
                                        t(lang, "클릭해서 편집"),
                                    );
                                    let clicked = body.as_ref().is_some_and(|b| {
                                        b.clicked()
                                            && b.interact_pointer_pos()
                                                .is_some_and(|p| note.contains(p))
                                    });
                                    if clicked && self.linking.is_none() {
                                        self.memo_focus = Some(node_id);
                                        self.memo_focus_wait = 0;
                                        ui.ctx().request_repaint();
                                    }
                                }
                            }

                            // Data modes keep their file button on the card: files are what
                            // they work on.
                            let data_mode = matches!(
                                node.mode,
                                NodeMode::DataProfile | NodeMode::DataAnswer | NodeMode::Transcribe
                            );
                            if node.mode.takes_files()
                                && (data_mode || !node.attachments.is_empty())
                            {
                                let names: Vec<String> = node
                                    .attachments
                                    .iter()
                                    .map(|p| crate::attach::file_name(p))
                                    .collect();
                                ui.horizontal(|ui| {
                                    if names.is_empty() {
                                        ui.label(subtle(t(lang, "분석할 파일 없음")));
                                    } else {
                                        ui.label(subtle(
                                            t(lang, "첨부 {n}개")
                                                .replace("{n}", &names.len().to_string()),
                                        ))
                                        .on_hover_text(names.join("\n"));
                                    }
                                    let hint = if node.mode == NodeMode::Transcribe {
                                        t(
                                            lang,
                                            "녹음 파일(wav·mp3·m4a 등)을 골라 받아 적습니다. 카드에 끌어다 놓아도 됩니다",
                                        )
                                    } else {
                                        t(
                                            lang,
                                            "CSV·TSV·xlsx·JSON 파일을 골라 분석합니다. 파일을 카드에 끌어다 놓아도 됩니다",
                                        )
                                    };
                                    if data_mode
                                        && ui
                                            .small_button(t(lang, "파일 추가"))
                                            .on_hover_text(hint)
                                            .clicked()
                                    {
                                        self.file_dialogs.ask(FileFor::AttachFiles(node_id), lang);
                                    }
                                });
                            }

                            // ON/OFF + progress status
                            ui.horizontal(|ui| {
                                let toggle_text = if node.enabled { "● ON" } else { "○ OFF" };
                                let toggle_fill = if node.enabled {
                                    accent
                                } else {
                                    // White on it too, beside the gradient.
                                    grad.map_or(Color32::from_rgb(148, 163, 184), |_| {
                                        Color32::from_rgb(71, 85, 105)
                                    })
                                };
                                // White or ink, whichever reads on the fill (white on Arctic's
                                // accent and on the OFF grey was about 2:1).
                                let label = egui::RichText::new(toggle_text)
                                    .color(crate::theme::on_fill(toggle_fill))
                                    .strong();
                                let toggle =
                                    crate::gradient::button(ui, toggle_fill, |ui, fill| {
                                        ui.add(egui::Button::new(label).fill(fill))
                                    });
                                if toggle.clicked() {
                                    wants.late.push(LateBit::Edit(
                                        node_id,
                                        crate::nodeopts::Edit::Toggle,
                                    ));
                                }
                                if waiting {
                                    ui.label(
                                        egui::RichText::new(t(lang, "⏸ 승인 대기"))
                                            .color(WAIT_AMBER),
                                    );
                                } else if running {
                                    ui.spinner();
                                    ui.label(subtle(t(lang, "작업 중…")));
                                } else if !node.enabled {
                                    ui.label(subtle(t(lang, "OFF — 전체 실행 제외")));
                                }
                            });
                            let mut did = crate::nodeopts::Did::default();
                            crate::inspector::mode_fields(
                                ui,
                                &self.config,
                                node,
                                ("node-mode", node_id),
                                &mut did,
                                |ui, combo| {
                                    ui.horizontal(|ui| {
                                        ui.label(t(lang, "모드:"));
                                        combo(ui);
                                    });
                                },
                            );
                            // Saved settings: without this they were lost on exit.
                            if wants.take(node_id, did) {
                                self.dirty = true;
                            }
                            if matches!(
                                node.mode,
                                NodeMode::Knowledge | NodeMode::KnowledgeAnswer
                            ) {
                                crate::inspector::name_column(
                                    ui,
                                    lang,
                                    z_ui,
                                    ui.available_width() * 0.45,
                                );
                                let mut did = crate::nodeopts::Did::default();
                                let place = crate::nodeopts::Place {
                                    at: "card",
                                    id: node_id,
                                    scale: z_ui,
                                    cfg: &self.config,
                                    history: &[],
                                    skills: &Vec::new,
                                };
                                place.knowledge(ui, node, &mut did);
                                if did.changed {
                                    self.touched.insert(node_id);
                                    self.dirty = true;
                                }
                            }
                            if node.mode == NodeMode::Agent && !mcp_online {
                                ui.label(
                                    egui::RichText::new(t(lang, "MCP 연결 필요"))
                                        .color(warn_ink(ui))
                                        .strong(),
                                );
                            }
                            let held = self.runctl.held.contains_key(&node_id);
                            if let Some((_, draft, target)) = self.approvals.get_mut(&node_id) {
                                let amber = warn_ink(ui);
                                ui.label(
                                    egui::RichText::new(t(
                                        lang,
                                        if held { "실행 전 확인" } else { "승인 대기 중" },
                                    ))
                                    .color(amber)
                                    .strong(),
                                );
                                for path in target.iter() {
                                    ui.label(
                                        t(lang, "저장 위치: {path}")
                                            .replace("{path}", &path.display().to_string()),
                                    );
                                }
                                if !held && target.is_empty() && !node.prompt.trim().is_empty() {
                                    ui.label(node.prompt.trim());
                                }
                                let width = card_w - pad * 1.4;
                                let zones = &mut wants.zones;
                                let shown =
                                    approval_draft(ui, node_id, draft, held, width, zones, lang);
                                // Text being edited is not approved half-written.
                                if shown.changed() && auto_left.is_some() {
                                    wants.actions.push((node_id, NodeAction::PauseAuto));
                                }
                                ui.horizontal(|ui| {
                                    if ui
                                        .add(egui::Button::new(
                                            egui::RichText::new(t(lang, "승인"))
                                                .color(crate::theme::on_fill(APPROVE_GREEN))
                                                .strong(),
                                        )
                                        .fill(APPROVE_GREEN))
                                        .clicked()
                                    {
                                        wants.actions.push((node_id, NodeAction::Decide(true)));
                                    }
                                    if ui
                                        .button(t(lang, "거절"))
                                        .on_hover_text(t(lang, "거절하면 뒤 노드는 실행되지 않습니다"))
                                        .clicked()
                                    {
                                        wants.actions.push((node_id, NodeAction::Decide(false)));
                                    }
                                    if !held
                                        && ui
                                            .button(t(lang, "편집"))
                                            .on_hover_text(t(lang, "승인 전에 초안을 글·표로 고칩니다"))
                                            .clicked()
                                    {
                                        wants.actions.push((node_id, NodeAction::EditDraft));
                                    }
                                });
                                if auto_approve_line(ui, lang, auto_left) {
                                    wants.actions.push((node_id, NodeAction::PauseAuto));
                                }
                            } else if self.runctl.auto_approved.contains(&node_id) {
                                ui.label(subtle(t(lang, "자동 승인됨"))).on_hover_text(t(
                                    lang,
                                    "사람이 아니라 설정(설정 → 사용자 승인)이 이번 실행을 승인했습니다",
                                ));
                            }
                            if node.mode == NodeMode::Branch {
                                let names = crate::exec::branch_names(&node.prompt);
                                if !names.is_empty() {
                                    ui.label(subtle(
                                        t(lang, "가지: {names} — 연결선 우클릭으로 가지를 고르세요")
                                            .replace("{names}", &names.join(", ")),
                                    ));
                                }
                                if let Some(b) = &node.branch_taken {
                                    ui.label(
                                        egui::RichText::new(
                                            t(lang, "선택된 가지: {b}").replace("{b}", b),
                                        )
                                        .color(card_ink.unwrap_or_else(|| {
                                            ui.visuals().strong_text_color()
                                        }))
                                        .strong(),
                                    );
                                }
                            }
                            ui.separator();

                            ui.label(t(lang, node.mode.prompt_label_key()));
                            // Continuous: rounded to rows, the edge jumped and lagged the pointer.
                            let prompt_rows = 4.0 * h_scale;
                            let row_h = ui.text_style_height(&egui::TextStyle::Body);
                            height_per = 4.0 * row_h;
                            let (prompt_resp, zone) = prompt_editor(
                                ui,
                                node,
                                card_w - pad,
                                prompt_rows * row_h + 8.0,
                                lang,
                            );
                            wants.zones.extend(zone.map(|r| (node_id, r)));
                            wants.armed |= prompt_resp.gained_focus();
                            if prompt_resp.changed() {
                                wants.typed = true;
                                self.touched.insert(node_id);
                                self.dirty = true;
                            }
                            let state = crate::cardparts::Look {
                                lang,
                                pal,
                                z: z_ui,
                                busy,
                                waiting,
                            };
                            if crate::cardparts::run_row(
                                ui,
                                &state,
                                node,
                                mcp_online,
                                self.linking == Some(node_id),
                                &mut self.confirm_delete,
                                &mut wants,
                            ) {
                                self.dirty = true;
                            }
                            crate::cardparts::input_rows(
                                ui,
                                &state,
                                node,
                                &peers,
                                &peer_preview,
                                &mut self.link_add_open,
                                &mut self.link_add_query,
                                &mut wants,
                            );
                            // Representative image pick/clear
                            ui.horizontal(|ui| {
                                ui.label(t(lang, "이미지:"));
                                if ui.button(t(lang, "이미지 선택")).clicked() {
                                    self.file_dialogs.ask(FileFor::CardImage(node_id), lang);
                                }
                                if node.image_path.is_some()
                                    && ui.button(t(lang, "이미지 지우기")).clicked()
                                {
                                    wants.late.push(LateBit::ClearImage(node_id));
                                }
                            });

                            let place = crate::nodeopts::Place {
                                at: "card",
                                id: node_id,
                                scale: z_ui,
                                cfg: &self.config,
                                history: &self.model_history,
                                skills: &|| {
                                    crate::skills::for_nodes(
                                        &self.skills,
                                        &self.mcp_skills,
                                        &self.config.skill_approvals,
                                    )
                                },
                            };
                            if crate::cardparts::details(
                                ui,
                                &state,
                                node,
                                &place,
                                accent,
                                &mut self.memo_format,
                                &mut wants,
                            ) {
                                self.touched.insert(node_id);
                                self.dirty = true;
                            }
                            crate::cardparts::context_rows(
                                ui,
                                lang,
                                node,
                                &mut self.open_ctx,
                                &mut wants,
                            );

                            // Per-node scheduling: wait time, loops, and stop conditions set on this card.
                            egui::CollapsingHeader::new(t(lang, "예약 실행"))
                                .default_open(false)
                                .id_salt(("node-sched", node_id))
                                .show(ui, |ui| {
                                    if crate::inspector::schedule_fields(
                                        ui,
                                        lang,
                                        node,
                                        &mut wants.armed,
                                        &mut wants.typed,
                                    ) {
                                        self.dirty = true;
                                    }
                                });

                            ui.separator();
                            crate::cardparts::output_row(
                                ui,
                                &state,
                                node,
                                has_after,
                                &mut self.prev_open,
                                &mut wants,
                            );
                            crate::cardparts::output_stats(
                                ui,
                                &state,
                                node,
                                self.write_on.contains_key(&node_id),
                                &mut wants,
                            );
                            if crate::cardparts::output_boxes(
                                ui,
                                &state,
                                node,
                                self.streams.get(&node_id),
                                self.prev_open.contains(&node_id),
                                &mut wants,
                            ) {
                                // A full answer box grows with the card too.
                                height_per += 110.0 * z_ui;
                            }
                            // Resize handle (bottom): horizontal=width, vertical=height, double-click reset.
                            // Without click_and_drag, double-clicks never register.
                            ui.horizontal(|ui| {
                                ui.label(subtle(size_label(lang, node)));
                                // Confine the handle inside the card so it never outgrows the card at low zoom.
                                // Never narrower than the corner itself: at low zoom or a narrow card the
                                // handle shrank to 0 px and width could only come back through undo.
                                // The rest of the row, not a fixed card_w - 120: with the label
                                // (wider in English) that ran 50-75 px past the card's width,
                                // so cards laid on the 330 px grid overlapped from the start.
                                let grip_w = ui
                                    .available_width()
                                    .min(card_w - 120.0 * z_ui)
                                    .max(24.0 * z_ui);
                                let (grip_rect, _spacer) = ui.allocate_exact_size(
                                    egui::vec2(grip_w, (16.0 * z_ui).max(10.0)),
                                    Sense::hover(),
                                );
                                // Resize only from the bottom-right corner: the card's edge, not the
                                // grip's end, which moves with the label's width (and the font).
                                let hw = (30.0 * z_ui).min(grip_rect.width());
                                let right = ui.max_rect().right();
                                let corner_rect = egui::Rect::from_min_max(
                                    egui::pos2(right - hw, grip_rect.top()),
                                    egui::pos2(right, grip_rect.bottom()),
                                );
                                let corner = ui.interact(
                                    corner_rect,
                                    Id::unique(("corner-resize", node_id)),
                                    Sense::click_and_drag(),
                                );
                                if corner.hovered() || corner.left_dragged() {
                                    ctx.set_cursor_icon(egui::CursorIcon::ResizeNwSe);
                                }
                                // Three corner slashes (Windows-style resize affordance)
                                for (i, off) in [4.0_f32, 9.0, 14.0].iter().enumerate() {
                                    let o = off * z_ui;
                                    let a = egui::Pos2::new(
                                        corner_rect.right() - o,
                                        corner_rect.bottom() - 3.0 * z_ui,
                                    );
                                    let b = egui::Pos2::new(
                                        corner_rect.right() - 3.0 * z_ui,
                                        corner_rect.bottom() - o,
                                    );
                                    let alpha = if i == 2 { 140 } else { 200 };
                                    ui.painter().line_segment(
                                        [a, b],
                                        egui::Stroke::new(
                                            2.0 * z_ui,
                                            egui::Color32::from_rgba_unmultiplied(
                                                accent.r(),
                                                accent.g(),
                                                accent.b(),
                                                alpha,
                                            ),
                                        ),
                                    );
                                }
                                if corner.left_drag_started() {
                                    wants.undo = true;
                                    // On drop, only push neighbors newly overlapped by the growth.
                                    let overlapped =
                                        overlapping_neighbours(&canvas_rects, &[node_id]);
                                    self.drop_baseline = Some((vec![node_id], overlapped));
                                }
                                if corner.left_drag_stopped() {
                                    released.push(node_id);
                                    resized.push(node_id);
                                }
                                if corner.left_dragged() {
                                    let d = corner.drag_delta();
                                    // Divide by the zoom factor so resizing feels the same at any zoom.
                                    let z = zoom.max(crate::zoom::MIN_ZOOM);
                                    let least = crate::node::MIN_SCALE;
                                    node.width_scale =
                                        (node.width_scale + d.x / (300.0 * z)).max(least);
                                    if d.y != 0.0 {
                                        let high =
                                            node.last_rect.map_or(100.0, |r| r[3] - r[1]);
                                        node.resize_height(high, d.y, height_per);
                                    }
                                    self.dirty = true;
                                }
                                if corner.double_clicked() {
                                    node.width_scale = 1.0;
                                    node.height_scale = 1.0;
                                    self.dirty = true;
                                }
                                corner.on_hover_text(t(
                                    lang,
                                    "모서리 드래그: 크기 조절 · 더블클릭: 원래대로",
                                ));
                            });
                        } // if !compact
                    });
                    // Edge resize like a desktop window: right edge = width, bottom edge = height,
                    // bottom-right corner = both. The bands sit in the card's outer margin (plus a
                    // little outside), so they never cover its widgets; registered last, they win
                    // over the card body.
                    let cr = card.response.rect;
                    if !compact && cr.width() > card_w + pad + 4.0 && need < NEED_MAX {
                        let natural = (cr.width() - pad) / (zoom * fit);
                        let natural = learned_need(natural, need);
                        ctx.data_mut(|d| d.insert_temp(need_key, natural));
                        if fit < 1.0 || node.width_scale < 1.0 {
                            ctx.request_repaint();
                        }
                    }
                    if running && compact {
                        let time = ctx.input(|i| i.time);
                        paint_running_sweep(ui.painter(), cr, radius as f32, time, lines.run);
                    }
                    // A tiny card keeps a middle to move it by.
                    let side = cr.width().min(cr.height());
                    let band = 8.0_f32.min(side * 0.2);
                    let outer = 4.0_f32;
                    let corner_len = 18.0_f32.min(side * 0.35);
                    let folded = node.title_only;
                    // Named, not numbered: spots come and go with the size while one is dragged.
                    let spot = |name: &str| Id::unique(("edge-resize", node_id, name));
                    let mut handles: Vec<(Id, egui::Rect, bool, bool)> = Vec::new();
                    // Right edge, split around the output port so linking keeps working.
                    let port_y = cr.center().y;
                    let right_end = cr.bottom() - corner_len;
                    // A folded card is too short to leave room around the port, so its band
                    // runs past it, inside the card: the port is only grabbed from outside.
                    if folded {
                        handles.push((
                            spot("folded"),
                            egui::Rect::from_min_max(
                                egui::pos2(cr.right() - band, cr.top() + 4.0),
                                egui::pos2(cr.right(), right_end),
                            ),
                            true,
                            false,
                        ));
                    }
                    let unfolded_edge = if folded {
                        Vec::new()
                    } else {
                        vec![
                            (spot("upper"), cr.top() + 4.0, port_y - PORT_HIT),
                            (spot("lower"), port_y + PORT_HIT, right_end),
                        ]
                    };
                    for (id, y0, y1) in unfolded_edge {
                        if y1 - y0 >= 4.0 || ctx.dragged_id() == Some(id) {
                            handles.push((
 id,
                                egui::Rect::from_min_max(
                                    egui::pos2(cr.right() - band, y0),
                                    egui::pos2(cr.right() + outer, y1.max(y0)),
                                ),
                                true,
                                false,
                            ));
                        }
                    }
                    {
                        // Outside the card a press within the output port's reach starts a
                        // link: on a short card the strips outside its bottom edge and corner
                        // lay within it, and one press linked and resized at once. Those stay
                        // inside the card then.
                        let reach = |y: f32| if y - port_y < PORT_HIT { 0.0 } else { outer };
                        let below = reach(cr.bottom());
                        let corner_out = reach(cr.bottom() - corner_len);
                        handles.push((
 spot("bottom"),
                            egui::Rect::from_min_max(
                                egui::pos2(cr.left() + 4.0, cr.bottom() - band),
                                egui::pos2(cr.right() - corner_len, cr.bottom() + below),
                            ),
                            false,
                            true,
                        ));
                        handles.push((
 spot("corner"),
                            egui::Rect::from_min_max(
                                egui::pos2(cr.right() - corner_len, cr.bottom() - corner_len),
                                cr.right_bottom() + egui::vec2(corner_out, corner_out),
                            ),
                            true,
                            true,
                        ));
                    }
                    let start_key = Id::unique(("edge-resize-start", node_id));
                    for (id, rect, grow_w, grow_h) in handles {
                        let resp = ui.interact(
                            rect,
                            id,
                            Sense::click_and_drag(),
                        );
                        if resp.hovered() || resp.left_dragged() {
                            ctx.set_cursor_icon(match (grow_w, grow_h) {
                                (true, true) => egui::CursorIcon::ResizeNwSe,
                                (true, false) => egui::CursorIcon::ResizeHorizontal,
                                _ => egui::CursorIcon::ResizeVertical,
                            });
                            // Light up the grabbed edge so it's clear what will resize.
                            let stroke = egui::Stroke::new(3.0_f32, accent);
                            let x = cr.right() - 1.5;
                            let y = cr.bottom() - 1.5;
                            if grow_w {
                                ui.painter().line_segment(
                                    [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                                    stroke,
                                );
                            }
                            if grow_h {
                                ui.painter().line_segment(
                                    [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
                                    stroke,
                                );
                            }
                        }
                        if resp.left_drag_started() {
                            wants.undo = true;
                            // On drop, only push neighbors newly overlapped by the growth.
                            let overlapped = overlapping_neighbours(&canvas_rects, &[node_id]);
                            self.drop_baseline = Some((vec![node_id], overlapped));
                            // Track from the press point: the edge stays under the pointer
                            // instead of drifting as per-frame deltas get clamped.
                            let o = ctx
                                .input(|i| i.pointer.press_origin())
                                .unwrap_or(rect.center());
                            ctx.data_mut(|m| {
                                m.insert_temp(start_key, [node.width_scale, o.x, o.y, cr.bottom()])
                            });
                        }
                        if resp.left_dragged() {
                            let start = ctx.data(|m| m.get_temp::<[f32; 4]>(start_key));
                            if let (Some(s), Some(p)) = (start, ctx.pointer_interact_pos()) {
                                // Divide by the zoom factor so resizing feels the same at any zoom.
                                let z = zoom.max(crate::zoom::MIN_ZOOM);
                                if bare {
                                    let x = if grow_w { p.x - s[1] } else { 0.0 };
                                    let y = if grow_h { p.y - s[2] } else { 0.0 };
                                    node.resize_bare(s[0], [x / z, y / z]);
                                }
                                if grow_w && !bare {
                                    // Anywhere: over a panel it goes on under it.
                                    node.width_scale = (s[0] + (p.x - s[1]) / (300.0 * z))
                                        .max(crate::node::MIN_SCALE);
                                }
                                if grow_h && !bare {
                                    // By how far the edge is from where it was asked to be:
                                    // what else is on the card changes height on the way (an
                                    // answer stops filling its box, text shrinks to fit).
                                    let off = s[3] + (p.y - s[2]) - cr.bottom();
                                    let before = (node.height_scale, node.fold_scale);
                                    // Rows wrap and text sizes step as the card shrinks: past
                                    // the pointer on one side, then the other, it went to and
                                    // fro for as long as it was held. It stops at the nearer.
                                    let key = Id::unique(("edge-resize-last", node_id));
                                    let last = ctx
                                        .data(|m| m.get_temp::<HeightStep>(key))
                                        .filter(|l| l.at == p.y);
                                    let here = (off, before);
                                    let step = HeightStep {
                                        at: p.y,
                                        off,
                                        nearest: last
                                            .map(|l| l.nearest)
                                            .filter(|n| n.0.abs() <= off.abs())
                                            .unwrap_or(here),
                                        crossed: last.map_or(0, |l| {
                                            l.crossed.saturating_add(u8::from(l.off * off < 0.0))
                                        }),
                                    };
                                    ctx.data_mut(|m| m.insert_temp(key, step));
                                    if step.crossed >= HeightStep::MOST {
                                        (node.height_scale, node.fold_scale) = step.nearest.1;
                                    } else if off.abs() > 0.5 {
                                        node.resize_height(cr.height(), off, height_per);
                                    }
                                    if (node.height_scale, node.fold_scale) != before {
                                        ctx.request_repaint();
                                    }
                                }
                                self.dirty = true;
                                self.status = size_label(lang, node);
                            }
                        }
                        if resp.left_drag_stopped() {
                            released.push(node_id);
                            resized.push(node_id);
                            ctx.data_mut(|m| {
                                m.remove::<[f32; 4]>(start_key);
                                m.remove::<HeightStep>(Id::unique(("edge-resize-last", node_id)));
                            });
                        }
                        if resp.double_clicked() {
                            if grow_w || bare {
                                node.width_scale = 1.0;
                            }
                            if grow_h && folded {
                                node.fold_scale = 1.0;
                            } else if grow_h && !bare {
                                node.height_scale = 1.0;
                            }
                            self.dirty = true;
                        }
                        resp.on_hover_text(t(
                            lang,
                            match (grow_w, grow_h) {
                                (true, true) => "모서리 드래그: 크기 조절 · 더블클릭: 원래대로",
                                (true, false) => "가장자리 드래그: 너비 조절 · 더블클릭: 원래대로",
                                _ => "가장자리 드래그: 높이 조절 · 더블클릭: 원래대로",
                            },
                        ));
                    }
                })
            });
            shown_now.insert(node_id);
            let r = area_resp.response.rect;
            node.last_rect = Some([r.min.x, r.min.y, r.max.x, r.max.y]);
            node.size = Some(crate::node::canvas_size(node.last_rect, zoom));
            // egui raises a pressed area; keep the model order (used for "topmost card" picks
            // such as link drops) in step with what is on screen.
            if pressed_now
                && cards_interactable
                && last_id != Some(node_id)
                && area_resp.response.contains_pointer()
                && ctx.layer_id_at(ctx.pointer_hover_pos().unwrap_or_default())
                    == Some(area_resp.response.layer_id)
            {
                wants.actions.push((node_id, NodeAction::Front));
            }
        }
        // The tiles painted this frame, lifted over the links once those are drawn.
        self.tiles_painted = tiles_from.map(|(layer, from)| {
            let to = ctx.graphics_mut(|g| g.entry(layer).next_idx().0);
            (layer, from, to)
        });
        // Overview tiles: a drag moves the whole selection (or just the grabbed tile).
        for (grabbed, d) in tile_moves {
            let step = [
                d.x / zoom.max(crate::zoom::MIN_ZOOM),
                d.y / zoom.max(crate::zoom::MIN_ZOOM),
            ];
            // A set: `contains` on a list of 1,000 selected for each of 5,000 cards per frame.
            let ids: std::collections::HashSet<usize> = if self.selected.contains(&grabbed) {
                self.selected.iter().copied().collect()
            } else {
                [grabbed].into_iter().collect()
            };
            let board = self.config.board_limit();
            // One step for all, so the selection keeps its shape at the board's edge.
            let common = common_step(
                step,
                self.nodes.iter().filter(|n| ids.contains(&n.id)).map(|n| {
                    let wanted = [n.pos[0] + step[0], n.pos[1] + step[1]];
                    let at = clamp_board_step(n.pos, wanted, n.estimated_size(), board);
                    [at[0] - n.pos[0], at[1] - n.pos[1]]
                }),
            );
            for n in self.nodes.iter_mut().filter(|n| ids.contains(&n.id)) {
                n.pos = [n.pos[0] + common[0], n.pos[1] + common[1]];
            }
            if self.selected.contains(&grabbed) {
                self.move_picked_notes(common);
            }
            self.dirty = true;
        }
        // egui raises an area that reappears. Put the cards meant to be above it back on top.
        if let Some(first) = self
            .nodes
            .iter()
            .position(|n| shown_now.contains(&n.id) && !self.shown_cards.contains(&n.id))
        {
            for n in &self.nodes[first + 1..] {
                if shown_now.contains(&n.id) {
                    ctx.move_to_top(egui::LayerId::new(
                        egui::Order::Middle,
                        Id::unique(("prompt-node", n.id)),
                    ));
                }
            }
        }
        self.shown_cards = shown_now;
        // Replace the scroll zones wholesale with this frame's collection.
        // So stale rects from vanished nodes or closed areas don't linger.
        self.scroll_zones.clear();
        for (id, r) in wants.zones {
            self.scroll_zones.entry(id).or_default().push(r);
        }
        // Apply the multi-select move (the dragged card already moved inside the loop): one
        // step for the whole selection, cut back by its most constrained card.
        if let Some((lead, lead_pre, step)) = group_move {
            let z = self.zoom.max(0.001);
            let (board, central, canvas, zoom) = (
                self.config.board_limit(),
                self.central_rect,
                self.canvas,
                self.zoom,
            );
            let selected = &self.selected;
            let allowed = self
                .nodes
                .iter()
                .filter(|n| n.id != lead && selected.contains(&n.id))
                .map(|n| {
                    let size = n
                        .last_rect
                        .map(|r| [(r[2] - r[0]) / z, (r[3] - r[1]) / z])
                        .unwrap_or([320.0, 420.0]);
                    let wanted = [n.pos[0] + step[0], n.pos[1] + step[1]];
                    let at = clamp_board_step(n.pos, wanted, size, board);
                    let at = clamp_panel_x_step(n.pos, at, size[0] * z, central, canvas, zoom);
                    [at[0] - n.pos[0], at[1] - n.pos[1]]
                });
            let common = common_step(step, allowed);
            for n in self.nodes.iter_mut().filter(|n| selected.contains(&n.id)) {
                n.pos = if n.id == lead {
                    [lead_pre[0] + common[0], lead_pre[1] + common[1]]
                } else {
                    [n.pos[0] + common[0], n.pos[1] + common[1]]
                };
            }
            self.move_picked_notes(common);
            self.dirty = true;
        }
        // Of neighbors overlapping the dropped card, push only ones not overlapping at gesture start.
        // Leave existing piles alone. Must run before the snapshot so undo
        // restores the pre-drag state in one step.
        if !released.is_empty() {
            let fixed: Vec<usize> = if self.selected.len() > 1
                && released.iter().all(|id| self.selected.contains(id))
            {
                self.selected.iter().copied().collect()
            } else {
                released.clone()
            };
            if self.config.snap_grid {
                let fixed_set: std::collections::HashSet<usize> = fixed.iter().copied().collect();
                for n in self
                    .nodes
                    .iter_mut()
                    .filter(|n| fixed_set.contains(&n.id) && !resized.contains(&n.id))
                {
                    n.pos = crate::node::snap_to_grid(n.pos, crate::node::SNAP_STEP);
                }
            }
            // Only declump with a start record (without one, cards would fly away).
            if let Some((_, pre_overlapped)) = self.drop_baseline.take() {
                let moves = declump(&canvas_rects, &fixed, &pre_overlapped, 0.0);
                if !moves.is_empty() {
                    let at: HashMap<usize, usize> = self
                        .nodes
                        .iter()
                        .enumerate()
                        .map(|(i, n)| (n.id, i))
                        .collect();
                    for (id, pos) in moves {
                        if let Some(n) = at.get(&id).and_then(|&i| self.nodes.get_mut(i)) {
                            let pre = n.pos;
                            n.pos = pos;
                            let size = n.canvas_size(self.zoom);
                            n.pos = clamp_board_step(pre, n.pos, size, self.config.board_limit());
                            n.pos = clamp_panel_x_step(
                                pre,
                                n.pos,
                                size[0] * self.zoom.max(crate::node::LAYOUT_ZOOM_FLOOR),
                                self.central_rect,
                                self.canvas,
                                self.zoom,
                            );
                        }
                    }
                    // No snapshot here: the drag-start snapshot already covers the whole gesture,
                    // and one taken now would equal the current state (a no-op first Ctrl+Z).
                    self.dirty = true;
                }
            }
        }
        // Only a click (a release) counts: a drag or typing already has its own snapshot,
        // and diffing their every frame would add one undo step per frame.
        let released = ctx.input(|i| i.pointer.any_released());
        let clicked = self.take_press_changes(released);
        self.settle_text_undo(wants.armed, wants.typed);
        // Per-item commit actions: applied after the snapshot.
        if wants.undo || !wants.late.is_empty() || !clicked.is_empty() {
            self.push_undo_clicked(&clicked);
        }
        if !wants.late.is_empty() {
            for bit in wants.late {
                match bit {
                    LateBit::Edit(id, edit) => {
                        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
                            edit.apply(n);
                            self.touched.insert(id);
                        }
                    }
                    LateBit::SavePreset(id) => self.save_node_preset(id),
                    LateBit::KeepPrompt(id) => self.keep_prompt(id),
                    LateBit::ClearImage(id) => {
                        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
                            n.image_path = None;
                        }
                        self.node_textures.remove(&id);
                    }
                    LateBit::RemoveCtx(id, ci) => {
                        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id)
                            && ci < n.context.len()
                        {
                            n.context.remove(ci);
                            self.touched.insert(id);
                            // Open state is keyed by position: shift it with the blocks.
                            self.open_ctx = self
                                .open_ctx
                                .iter()
                                .filter(|&&(nid, i)| !(nid == id && i == ci))
                                .map(|&(nid, i)| {
                                    if nid == id && i > ci {
                                        (nid, i - 1)
                                    } else {
                                        (nid, i)
                                    }
                                })
                                .collect();
                        }
                    }
                }
            }
            self.dirty = true;
        }
        if let Some(msg) = wants.status {
            self.status = msg;
        }

        for (id, pick) in menu_picks {
            if let Some(action) = self.node_menu_pick(ctx, id, pick) {
                wants.actions.push((id, action));
            }
        }
        for (id, action) in wants.actions {
            match action {
                NodeAction::Run => self.run_card(id),
                NodeAction::Cancel => self.cancel_node(id),
                NodeAction::Clone => self.clone_node(id),
                NodeAction::Compare => self.compare_providers(id),
                NodeAction::CompareSkill => self.compare_skill(id),
                NodeAction::DraftSkill => self.spawn_skill_draft(id),
                NodeAction::Decide(approve) => self.decide_approval(id, approve),
                NodeAction::PauseAuto => self.pause_auto_approve(id),
                NodeAction::Delete => self.delete_node(id),
                NodeAction::OutputWindow => self.open_output_window(id),
                NodeAction::EditOutput => self.open_edit(crate::editwin::Target::Output(id)),
                NodeAction::EditDraft => self.open_edit(crate::editwin::Target::Draft(id)),
                NodeAction::RunAfter => {
                    self.run_after(id);
                }
                NodeAction::ReadBack => self.open_read_back(id),
                NodeAction::PutBackEdit => self.put_back_edit(id),
                NodeAction::PutBackWhole => self.put_back_whole(id),
                NodeAction::WriteOn(true) => self.write_on(id),
                NodeAction::WriteOn(false) => self.stop_write_on(id),
                NodeAction::Video(act) => self.video_act(id, act),
                NodeAction::OpenTools => {
                    self.tool_menu_for = Some(id);
                    self.tool_args = "{}".to_string();
                }
                NodeAction::PickFiles => self.file_dialogs.ask(FileFor::AttachFiles(id), lang),
                NodeAction::ZoomTo => self.zoom_to_card(id),
                NodeAction::AskAi => self.ask_about(id),
                NodeAction::Front => {
                    if let Some(i) = self.nodes.iter().position(|n| n.id == id) {
                        let node = self.nodes.remove(i);
                        self.nodes.push(node);
                        self.mark_dirty();
                    }
                }
                NodeAction::ArmLink => {
                    self.linking = Some(id);
                    self.status = t(
                        lang,
                        "연결할 노드의 타이틀바를 클릭하세요 (다시 누르면 취소).",
                    )
                    .to_string();
                }
                NodeAction::DisarmLink => {
                    self.linking = None;
                    self.status = t(lang, "연결 모드를 취소했습니다.").to_string();
                }
                NodeAction::LinkFrom(src) if crate::notelink::note_of(src).is_some() => {
                    self.complete_link(src, id, lang);
                }
                NodeAction::LinkFrom(src) => {
                    let ok = src != id
                        && self.nodes.iter().any(|n| n.id == src)
                        && self.nodes.iter().any(|n| n.id == id);
                    let dup = self
                        .nodes
                        .iter()
                        .any(|n| n.id == id && n.inputs.contains(&src));
                    if ok && blocked_cycle(&self.nodes, id, src) {
                        self.linking = None;
                        self.status = t(lang, "순환 연결은 만들 수 없습니다.").to_string();
                    } else if ok && dup {
                        self.linking = None;
                        self.status = t(lang, "이미 연결되어 있습니다.").to_string();
                    } else if ok {
                        let mutual = is_mutual_only(&self.nodes, id, src);
                        self.push_undo();
                        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
                            node.add_input(src);
                        }
                        self.linking = None;
                        self.status = if mutual {
                            t(lang, "양방향으로 연결했습니다.").to_string()
                        } else {
                            t(lang, "노드를 연결했습니다.").to_string()
                        };
                        self.mark_dirty();
                    } else {
                        self.linking = None;
                    }
                }
                NodeAction::Unlink(src) => {
                    self.push_undo();
                    if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
                        node.remove_input(src);
                    }
                    self.mark_dirty();
                    self.status = t(lang, "연결을 끊었습니다.").to_string();
                }
                NodeAction::UnlinkAll => {
                    let had = self.nodes.iter().any(|n| n.id == id && n.link_count() > 0);
                    if had {
                        self.push_undo();
                        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
                            node.clear_inputs();
                        }
                        self.mark_dirty();
                    }
                    self.status = t(lang, "입력 연결을 모두 끊었습니다.").to_string();
                }
                NodeAction::SetInputs(want) => {
                    // Cycle-check only newly added inputs; leave the rest as-is.
                    let Some(node) = self.nodes.iter().find(|n| n.id == id) else {
                        continue;
                    };
                    let current = node.inputs.clone();
                    let mut kept: Vec<usize> = Vec::new();
                    let mut blocked = false;
                    for s in &want {
                        if current.contains(s) || *s == id {
                            if current.contains(s) {
                                kept.push(*s);
                            }
                            continue;
                        }
                        if self.nodes.iter().any(|n| n.id == *s)
                            && !blocked_cycle(&self.nodes, id, *s)
                        {
                            kept.push(*s);
                        } else {
                            blocked = true;
                        }
                    }
                    if kept != current {
                        self.push_undo();
                        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
                            node.inputs = kept;
                        }
                        self.mark_dirty();
                    }
                    self.status = if blocked {
                        t(lang, "순환 연결은 만들 수 없습니다.").to_string()
                    } else {
                        t(lang, "노드를 연결했습니다.").to_string()
                    };
                }
            }
        }
    }
}

#[cfg(test)]
mod group_edge_tests {
    use super::{grown_edge, rect_inside};

    #[test]
    fn a_growing_edge_stops_at_the_map_only_if_it_was_inside() {
        assert_eq!(grown_edge(900.0, 300.0, 100.0, Some(1000.0)), 1000.0);
        assert_eq!(grown_edge(900.0, 300.0, 100.0, None), 1200.0);
        // Parked past the edge: still free to move.
        assert_eq!(grown_edge(1500.0, 20.0, 100.0, Some(1000.0)), 1520.0);
        assert_eq!(grown_edge(500.0, -900.0, 340.0, Some(1000.0)), 340.0);
    }

    #[test]
    fn nesting_needs_the_whole_rect_inside() {
        let outer = [0.0, 0.0, 100.0, 100.0];
        assert!(rect_inside([10.0, 10.0, 90.0, 90.0], outer));
        assert!(!rect_inside([10.0, 10.0, 110.0, 90.0], outer));
    }
}

#[cfg(test)]
mod card_color_tests {
    use super::*;

    /// On any card color, the title reads (4.5:1) on the bar as drawn: resting, hovered
    /// (white on the theme's light hover fill was ~1.1:1), and dimmed for an OFF card.
    #[test]
    fn a_card_title_reads_on_its_own_color_hovered_or_not() {
        let soft = Color32::from_rgb(219, 234, 254);
        for bg in [
            Color32::from_rgb(15, 23, 42),
            Color32::BLACK,
            Color32::WHITE,
            Color32::from_rgb(254, 243, 199),
            Color32::from_rgb(120, 120, 120),
            Color32::from_rgb(190, 24, 93),
            Color32::from_rgb(34, 197, 94),
        ] {
            let ink = if contrast(INK, bg) >= 4.5 {
                INK
            } else {
                on_fill(bg)
            };
            for (hot, enabled) in [(false, true), (true, true), (false, false), (true, false)] {
                let (fill, title) = title_bar_colors(Some(bg), Some(ink), soft, hot, enabled);
                let under = if hot { fill } else { bg };
                let title = title.expect("a color of its own");
                assert!(
                    contrast(title, under) >= 4.5,
                    "{bg:?} hot={hot} on={enabled}: {:.2}",
                    contrast(title, under)
                );
            }
        }
        // No color of its own: the theme's fill and title, as before.
        assert_eq!(title_bar_colors(None, None, soft, true, true), (soft, None));
    }

    /// Moving a selection: the one step every card can take.
    #[test]
    fn a_selection_takes_the_step_its_most_held_card_allows() {
        let all = common_step(
            [30.0, -20.0],
            [[30.0, -20.0], [12.0, -20.0], [30.0, -5.0]].into_iter(),
        );
        assert_eq!(all, [12.0, -5.0]);
        assert_eq!(common_step([30.0, 0.0], std::iter::empty()), [30.0, 0.0]);
        assert_eq!(
            common_step([-8.0, 4.0], [[0.0, 4.0]].into_iter()),
            [0.0, 4.0]
        );
    }

    /// The cards a moving selection overlaps, found without per-card list searches.
    #[test]
    fn neighbours_overlapping_a_selection() {
        let rects = vec![
            (1, [0.0, 0.0, 100.0, 100.0]),
            (2, [50.0, 50.0, 150.0, 150.0]),
            (3, [500.0, 500.0, 600.0, 600.0]),
            (4, [90.0, 0.0, 200.0, 40.0]),
        ];
        assert_eq!(overlapping_neighbours(&rects, &[1]), vec![2, 4]);
        assert_eq!(overlapping_neighbours(&rects, &[1, 2]), vec![4]);
        assert!(overlapping_neighbours(&rects, &[]).is_empty());
        assert!(overlapping_neighbours(&rects, &[3]).is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::{NEED_MAX, learned_need, memo_preview};

    /// C1: a learned width between 299 and 300 used to cross the bounds of a `clamp`, which
    /// panics (and the release build closes the app).
    #[test]
    fn a_learned_width_near_the_cap_does_not_panic() {
        for need in [299.0_f32, 299.000_03, 299.5, 299.999] {
            for natural in [10.0_f32, 299.2, 300.0, 400.0, f32::NAN] {
                assert_eq!(learned_need(natural, need), NEED_MAX, "{natural} {need}");
            }
        }
        // Below the cap: what the layout took, and at least a step more than before.
        assert_eq!(learned_need(220.0, 150.0), 220.0);
        assert_eq!(learned_need(120.0, 150.0), 151.0);
        assert_eq!(learned_need(f32::NAN, 150.0), 151.0);
    }

    #[test]
    fn short_memo_shows_whole() {
        assert_eq!(
            memo_preview("  출처 확인  "),
            ("출처 확인".to_string(), false, 0)
        );
    }

    #[test]
    fn long_memo_shows_first_lines() {
        let (shown, cut, _) = memo_preview("1\n2\n3\n4\n5");
        assert_eq!(shown, "1\n2\n3…");
        assert!(cut);
        let (shown, cut, _) = memo_preview(&"가".repeat(300));
        assert_eq!(shown.chars().count(), 201);
        assert!(shown.ends_with('…') && cut);
    }
}
