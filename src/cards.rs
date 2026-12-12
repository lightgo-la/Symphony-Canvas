//! Canvas, node card, port, and minimap rendering.

use std::collections::HashMap;
use std::time::{Duration, Instant};

#[cfg(test)]
use crate::teststubs::open;
use eframe::egui::{self, Color32, Id, Sense};

use crate::filedialog::FileFor;
use crate::i18n::{Lang, t};
use crate::node::{
    InputScope, NodeMode, PORT_HIT, UNLINK_HIT, blocked_cycle, clamp_board_step,
    clamp_panel_x_step, combined_results, declump, in_port, is_error_output, is_mutual_only,
    magnetic_snap, out_port, rects_overlap, short_title,
};
use crate::nodeimage::NodeImage;
use crate::run::JobError;
use crate::schedule::{SchedRepeat, WEEKDAY_LABELS};
use crate::share;
use crate::state::{App, LinkMenuAction, LinkMenuRow, ResultsTab};
use crate::store::{CanvasBg, GridStyle, RunMode};
use crate::theme::*;
use crate::zoom::{
    anchored_canvas, band_rect, clamp_zoom, point_in_rect, point_in_zones, select_in_rect,
    wheel_should_zoom, zoom_factor_for_wheel,
};

/// A card title in a results row, cut to fit: `reserve` px stay free for what follows it.
/// At full length a long title widened the whole scroll area, and with it the panel.
fn result_title(ui: &mut egui::Ui, title: &str, reserve: f32) {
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

pub(crate) enum NodeAction {
    /// Overview tile double-click: zoom back to 100% on this card.
    ZoomTo,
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
}

/// Per-item commit action for the inspector (results panel). Applied when show ends.
/// Per-item commit actions that must not run before the undo snapshot.
/// Cannot call `&mut self` methods inside the card render closure, so
/// they are deferred past the loop and applied after the snapshot.
enum LateBit {
    ToggleEnabled(usize),
    ResetTemp(usize),
    ResetTokens(usize),
    ResetModel(usize),
    /// Saves the node's role instruction as a preset named after the node.
    SavePreset(usize),
    /// Puts preset `.1` on node `.0`.
    ApplyPreset(usize, usize),
    ClearImage(usize),
    RemoveFile(usize, usize),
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
fn clock_text(ms: u64) -> String {
    let s = (ms + 500) / 1000;
    match (s / 3600, (s % 3600) / 60, s % 60) {
        (0, m, sec) => format!("{m}:{sec:02}"),
        (h, m, sec) => format!("{h}:{m:02}:{sec:02}"),
    }
}

/// Hover text for a card's usage: the token split and how the cost was estimated.
fn usage_detail(lang: crate::i18n::Lang, u: &crate::llm::Usage) -> String {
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
fn provider_color(p: crate::store::Provider) -> Color32 {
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

/// Measures with a galley whether multi-line text overflows its box (visible_rows lines).
/// If it does not overflow, wheel zoom is not blocked.
fn text_overflows(ui: &egui::Ui, text: &str, wrap_width: f32, visible_rows: usize) -> bool {
    if text.trim().is_empty() {
        return false;
    }
    let font = egui::TextStyle::Body.resolve(ui.style());
    let galley = ui.painter().layout(
        text.to_string(),
        font,
        egui::Color32::WHITE,
        wrap_width.max(20.0),
    );
    galley.rows.len() > visible_rows.max(1)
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
    // The words in place, not through `t`: a key passed as a variable escapes the
    // translation check ("거절됨" had no English), and "건너뜀" there is the verb "Skip".
    for (prefixes, ko, en) in [
        (["[건너뜀] ", "[skipped] "], "건너뜀", "Skipped"),
        (["[거절됨] ", "[rejected] "], "거절됨", "Rejected"),
        (["[취소됨] ", "[cancelled] "], "취소됨", "Cancelled"),
    ] {
        if prefixes.iter().any(|p| output.starts_with(p)) {
            return Outcome::NotRun(match lang {
                Lang::Ko => ko,
                Lang::En => en,
            });
        }
    }
    Outcome::Done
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
fn paint_running_sweep(p: &egui::Painter, r: egui::Rect, corner: f32, time: f64) {
    let phase = (time / RUN_SWEEP_SECS).fract() as f32;
    let pulse = 0.55 + 0.45 * (phase * std::f32::consts::TAU).sin();
    p.rect_stroke(
        r.expand(1.5),
        corner + 1.5,
        egui::Stroke::new(2.0_f32, RUN_BLUE.gamma_multiply(pulse)),
        egui::StrokeKind::Outside,
    );
    let inset = corner.min(r.width() / 4.0);
    let h = (r.height() * 0.08).clamp(2.0, 4.0);
    let track = egui::Rect::from_min_max(
        egui::pos2(r.left() + inset, r.bottom() - h - 1.0),
        egui::pos2(r.right() - inset, r.bottom() - 1.0),
    );
    p.rect_filled(track, h / 2.0, RUN_BLUE.gamma_multiply(0.2));
    // Enters at the left edge and leaves at the right.
    let len = track.width() * 0.35;
    let start = track.left() - len + phase * (track.width() + len);
    let bar = egui::Rect::from_min_max(
        egui::pos2(start.max(track.left()), track.top()),
        egui::pos2((start + len).min(track.right()), track.bottom()),
    );
    if bar.width() > 0.0 {
        p.rect_filled(bar, h / 2.0, RUN_BLUE);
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

/// Past this many cards the "＋" list of a card's inputs gets a search field.
pub(crate) const LINK_ADD_SEARCH_FROM: usize = 12;
/// Matches drawn as buttons in that list; the rest are counted.
pub(crate) const LINK_ADD_SHOWN: usize = 100;

/// Draws one overview tile (zoomed far out): accent-edged block, title, output state.
#[allow(clippy::too_many_arguments)]
/// `ui` is on the canvas's own layer (see `render_cards`): a tile is a spot there that takes
/// the pointer, not an area of its own.
fn overview_tile(
    ui: &mut egui::Ui,
    node: &crate::node::PromptNode,
    rect: egui::Rect,
    selected: bool,
    busy: bool,
    waiting: bool,
    clip: Option<[f32; 4]>,
    interactable: bool,
    pal: crate::theme::Palette,
    lang: Lang,
) -> (Option<TileInput>, egui::Response) {
    let ctx = ui.ctx().clone();
    let ctx = &ctx;
    let (ar, ag, ab) = node.accent.rgb();
    let accent = Color32::from_rgb(ar, ag, ab);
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
            p.rect_filled(r, egui::CornerRadius::same(4), fill);
            let title_color = if contrast(ui.visuals().text_color(), fill) < 4.5 {
                on_fill(fill)
            } else {
                ui.visuals().text_color()
            };
            // Waiting for a person is not running: amber, thicker, so it is found zoomed out.
            let stroke = if waiting {
                egui::Stroke::new(3.0_f32, WAIT_AMBER)
            } else if busy {
                egui::Stroke::new(2.0_f32, RUN_BLUE)
            } else if selected {
                egui::Stroke::new(2.0_f32, pal.accent)
            } else if resp.hovered() {
                // Hover answers before the click does.
                egui::Stroke::new(1.5_f32, pal.accent.gamma_multiply(0.7))
            } else {
                egui::Stroke::new(1.0_f32, accent)
            };
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            p.rect_stroke(
                r,
                egui::CornerRadius::same(4),
                stroke,
                egui::StrokeKind::Inside,
            );
            // Accent strip on top, then the title when there is room for it.
            let strip = egui::Rect::from_min_size(
                r.min,
                egui::vec2(r.width(), (r.height() * 0.12).clamp(2.0, 8.0)),
            );
            p.rect_filled(strip, egui::CornerRadius::same(4), accent);
            // As many lines of the title as fit, ended with "…": one 8 px line cut it after
            // about five characters while the rest of the tile stayed empty.
            if r.height() >= 22.0 && r.width() > 24.0 {
                let size = (r.height() * 0.16).clamp(10.0, 13.0);
                // Room under the strip, above the state dot.
                let room = r.max.y - strip.max.y - 12.0;
                let rows = ((room / (size * 1.3)).floor() as usize).max(1);
                let mut job = egui::text::LayoutJob::simple(
                    node.title.clone(),
                    egui::FontId::proportional(size),
                    title_color,
                    (r.width() - 8.0).max(8.0),
                );
                job.wrap.max_rows = rows;
                job.wrap.break_anywhere = true;
                job.wrap.overflow_character = Some('…');
                let galley = p.layout_job(job);
                p.with_clip_rect(r.shrink(2.0)).galley(
                    egui::pos2(r.min.x + 4.0, strip.max.y + 2.0),
                    galley,
                    title_color,
                );
            }
            // Output state dot: none / done / error / not run (a skip is not a success).
            let dot = match outcome(lang, &node.output) {
                Outcome::None => None,
                Outcome::Done => Some(crate::theme::ok_ink()),
                Outcome::Error => Some(crate::theme::err_ink()),
                Outcome::NotRun(_) => Some(WAIT_AMBER),
            };
            if let Some(c) = dot {
                p.circle_filled(egui::pos2(r.max.x - 6.0, r.max.y - 6.0), 3.0, c);
            }
            // Waiting for a person is not running: no running sweep over the amber edge.
            if busy && !waiting {
                paint_running_sweep(p, r, 4.0, ctx.input(|i| i.time));
            }
            resp.on_hover_text(format!(
                "{}\n{}",
                node.title,
                t(lang, "더블클릭: 열기 · 우클릭: 메뉴")
            ))
        }
    };
    let shift = ctx.input(|i| i.modifiers.shift);
    let input = if resp.double_clicked() {
        Some(TileInput::Open)
    } else if resp.drag_started() {
        Some(TileInput::DragStart(shift))
    } else if resp.dragged() {
        Some(TileInput::Drag(resp.drag_delta()))
    } else if resp.clicked() {
        Some(TileInput::Select(shift))
    } else {
        None
    };
    (input, resp)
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
    pub(crate) enabled: bool,
    pub(crate) busy: bool,
    pub(crate) title_only: bool,
    pub(crate) has_inputs: bool,
    pub(crate) has_output: bool,
    pub(crate) has_bg: bool,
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
            enabled: node.enabled,
            busy,
            title_only: node.title_only,
            has_inputs: !node.inputs.is_empty(),
            has_output: !node.output.trim().is_empty(),
            has_bg: node.card_bg.is_some(),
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
    EditTitle,
    Clone,
    Link,
    UnlinkAll,
    CopyTitle,
    CopyOutput,
    OutputWindow,
    Memo,
    MemoFormat,
    Bg(Option<[u8; 3]>),
    ZoomTo,
    Delete,
    SelRun,
    SelToggle,
    SelAlign(crate::node::AlignOp),
    SelGroup,
    SelCopy,
    SelDelete,
}

/// A menu button with its shortcut on the right. Closes the menu when clicked.
fn menu_item(
    ui: &mut egui::Ui,
    enabled: bool,
    label: impl Into<egui::WidgetText>,
    keys: &str,
) -> bool {
    let mut button = egui::Button::new(label);
    if !keys.is_empty() {
        button = button.shortcut_text(keys);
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

/// How many search results the left menu lists.
const SEARCH_ROWS: usize = 8;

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

/// A node's right-click menu (title bar, card body, or zoomed-out tile). Inside a selection
/// of several cards, the selection's actions come first.
fn node_menu_ui(ui: &mut egui::Ui, info: NodeMenuInfo, lang: Lang) -> Option<NodeMenuPick> {
    use NodeMenuPick as P;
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
        if menu_item(ui, true, t(lang, "선택 삭제"), "Del") {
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
    if menu_item(ui, true, delete, "Del") {
        pick = Some(P::Delete);
    }
    pick
}

/// Most memo lines and characters shown on the card face; hovering shows the whole memo.
const MEMO_LINES: usize = 3;
const MEMO_CHARS: usize = 200;

/// First lines of a memo for the card face, with "…" when there is more.
fn memo_preview(memo: &str) -> (String, bool) {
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
    (shown, cut)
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
    style: &crate::node::MemoStyle,
    font: egui::FontId,
    width: f32,
    field: Id,
    hint: &str,
) -> (egui::Response, Option<egui::Rect>) {
    let px = font.size;
    let row = ui.fonts_mut(|f| f.row_height(&font));
    let format = crate::memofont::memo_format_on(style, font.clone(), INK, MEMO_PAPER);
    let ink = format.color;
    memo_frame()
        .show(ui, |ui| {
            ui.visuals_mut().text_cursor.stroke.color = ink;
            ui.set_width((width - 12.0).max(10.0));
            let scroll = egui::ScrollArea::vertical()
                .id_salt((field, "scroll"))
                .auto_shrink([false, true])
                .max_height(row * MEMO_EDIT_LINES + 4.0)
                .show(ui, |ui| {
                    let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap: f32| {
                        let job = crate::memofont::memo_job(text.as_str(), format.clone(), wrap);
                        ui.fonts_mut(|f| f.layout_job(job))
                    };
                    let output = egui::TextEdit::multiline(memo)
                        .id(field)
                        .frame(egui::Frame::NONE)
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
                            output.galley_pos,
                            output.galley.clone(),
                            px,
                        );
                    }
                    output.response.response
                });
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
    let (shown, cut) = memo_preview(memo);
    let px = font.size;
    let format = crate::memofont::memo_format_on(style, font, INK, MEMO_PAPER);
    let note = memo_frame()
        .show(ui, |ui| {
            ui.set_width((width - 12.0).max(10.0));
            let job = crate::memofont::memo_job(&shown, format, ui.available_width());
            let label = ui.add(egui::Label::new(job.clone()).wrap());
            if style.bold {
                let galley = ui.fonts_mut(|f| f.layout_job(job));
                crate::memofont::paint_bold(ui.painter(), label.rect.min, galley, px);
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
fn patch_panel_overflow(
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
const RESULTS_WIDTH: std::ops::RangeInclusive<f32> = 240.0..=460.0;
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
const MENU_WIDTH: std::ops::RangeInclusive<f32> = MENU_NARROWEST..=340.0;
const MENU_NARROWEST: f32 = 190.0;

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
    let key = (crate::node::outputs_signature(nodes), lang == Lang::En);
    let id = Id::unique("combined-results-cache");
    if let Some((k, text)) = ctx.data(|d| d.get_temp::<((u64, bool), std::sync::Arc<String>)>(id))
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
    pub(crate) fn render_menu(&mut self, root: &mut egui::Ui) {
        let ctx = &root.ctx().clone();
        let lang = self.config.lang;
        let pal = palette(self.config.theme);
        // ── Left function menu ───────────────────────────────────
        let on_count = self.nodes.iter().filter(|n| n.enabled).count();
        let total = self.nodes.len();
        let provider_label = self.config.provider.label(lang).to_string();
        // Keys for what the ON nodes call, not only the default provider: a Claude node on a
        // Gemini canvas with no Claude key used to show "key OK".
        let on_ids: Vec<usize> = self
            .nodes
            .iter()
            .filter(|n| n.enabled)
            .map(|n| n.id)
            .collect();
        let mut missing = self.missing_keys(&on_ids);
        // The default provider answers the blueprint and the AI analysis too, with or
        // without ON nodes: no key for it is never "key OK".
        let default = self.config.provider;
        if default.bills() && !self.provider_ready(default) && !missing.contains(&default) {
            missing.insert(0, default);
        }
        let needs_key = self.config.provider.bills()
            || self
                .nodes
                .iter()
                .any(|n| n.enabled && n.mode.calls_provider() && self.node_provider(n).bills());
        // Bounded width: rows used to widen the panel to fit themselves (384-410 px), which left
        // the canvas ~100 px at the 800x500 minimum window.
        self.drag_menu_edge(ctx);
        let menu = egui::Panel::left(MENU_PANEL_ID)
            .resizable(false)
            .default_size(224.0)
            .size_range(MENU_WIDTH)
            .frame(hud_panel_frame(pal.menu, pal.faint))
            .show(root, |ui| {
                // A child does not grow its parent, so a row that needs more room can never
                // push the panel past the width that was dragged.
                let room = ui.available_rect_before_wrap();
                let mut body = ui.new_child(egui::UiBuilder::new().max_rect(room));
                ui.advance_cursor_after_rect(room);
                egui::ScrollArea::vertical()
                    .id_salt("tool-menu-scroll")
                    .auto_shrink([false, false])
                    .show(&mut body, |ui| {
                        // Console header: logo plate + wordmark + status pills.
                        ui.horizontal(|ui| {
                            // The letter of the window icon, so the two read as one app.
                            logo_plate(ui, pal.accent, "L");
                            ui.vertical(|ui| {
                                ui.label(brand_title("Symphony Canvas", pal.brand));
                                // The document being worked on, once it has a file.
                                if self.config.doc_path.is_empty() {
                                    ui.label(subtle(t(lang, "노드형 멀티 프롬프트")));
                                } else {
                                    let name = crate::state::doc_name(std::path::Path::new(
                                        &self.config.doc_path,
                                    ));
                                    let mark = if self.doc_dirty { "• " } else { "" };
                                    ui.add(
                                        egui::Label::new(subtle(format!("{mark}{name}")))
                                            .truncate(),
                                    )
                                    .on_hover_text(if self.doc_dirty {
                                        format!(
                                            "{}\n{}",
                                            self.config.doc_path,
                                            t(lang, "저장하지 않은 변경이 있습니다 (Ctrl+S)")
                                        )
                                    } else {
                                        self.config.doc_path.clone()
                                    });
                                }
                            });
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let fg = ui.visuals().widgets.noninteractive.fg_stroke.color;
                            pill(
                                ui,
                                t(lang, "전체 {total} · ON {on_count}")
                                    .replace("{total}", &total.to_string())
                                    .replace("{on_count}", &on_count.to_string()),
                                pal.faint,
                                legible_on(fg, pal.faint),
                            );
                            pill(ui, provider_label, pal.faint, legible_on(INK_SUB, pal.faint));
                            // Settings (provider, key) one click from the top: the menu's own
                            // "설정" button sits below the fold and shares its name with the section.
                            if ui
                                .small_button(t(lang, "AI·키 설정"))
                                .on_hover_text(t(lang, "제공자·모델·API 키·MCP 설정 열기"))
                                .clicked()
                            {
                                self.show_settings = true;
                            }
                            // Looks like a button, so it is one: it opens the key box.
                            let key_chip = if !needs_key {
                                None
                            } else if missing.is_empty() {
                                Some((t(lang, "● 키 OK").to_string(), pal.accent))
                            } else {
                                let names: Vec<&str> =
                                    missing.iter().map(|p| p.label(lang)).collect();
                                Some((
                                    t(lang, "○ 키 없음: {names}")
                                        .replace("{names}", &names.join(", ")),
                                    crate::theme::warn_ink(ui),
                                ))
                            };
                            if let Some((text, fill)) = key_chip {
                                let chip = egui::Button::new(
                                    egui::RichText::new(text)
                                        .size(crate::theme::TEXT_SMALL)
                                        .color(on_fill(fill)),
                                )
                                .fill(fill)
                                .stroke(egui::Stroke::new(1.0_f32, fill))
                                .corner_radius(10.0);
                                if ui
                                    .add(chip)
                                    .on_hover_text(t(lang, "API 키 설정 열기"))
                                    .clicked()
                                {
                                    self.key_missing = missing.clone();
                                    self.open_key_settings();
                                }
                            }
                        });
                        hud_rule(ui, pal.accent);
                        ui.label(section_title(t(lang, "기능")));
                        for salt in [
                            "cat-file", "cat-run", "cat-make", "cat-view", "cat-node", "cat-edit",
                            "cat-save", "cat-config",
                        ] {
                            note_layout_fold(ui, salt);
                        }
                        egui::CollapsingHeader::new(t(lang, "파일"))
                            .default_open(true)
                            .id_salt("cat-file")
                            .show(ui, |ui| {
                                // Chips, not primary buttons: the one primary action of the
                                // menu is running. "New" loses work, so it says so in color.
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .button(t(lang, "저장"))
                                        .on_hover_text(t(
                                            lang,
                                            "문서 파일에 저장합니다 (처음이면 위치를 묻습니다) · Ctrl+S",
                                        ))
                                        .clicked()
                                    {
                                        self.save_document();
                                    }
                                    if ui
                                        .button(t(lang, "다른 이름으로"))
                                        .on_hover_text(t(lang, "다른 파일로 저장 · Ctrl+Shift+S"))
                                        .clicked()
                                    {
                                        self.ask_save_as();
                                    }
                                    if ui
                                        .button(t(lang, "열기"))
                                        .on_hover_text(t(lang, "저장된 파일 열기 · Ctrl+O"))
                                        .clicked()
                                    {
                                        self.open_file_dialog();
                                    }
                                    if ui
                                        .button(
                                            egui::RichText::new(t(lang, "새로 시작"))
                                                .color(crate::theme::warn_ink(ui)),
                                        )
                                        .on_hover_text(t(lang, "캔버스를 비우고 새로 시작합니다 (먼저 묻습니다)"))
                                        .clicked()
                                    {
                                        self.new_confirm_open = true;
                                    }
                                });
                            });
                        egui::CollapsingHeader::new(t(lang, "실행"))
                            .default_open(true)
                            .id_salt("cat-run")
                            .show(ui, |ui| {
                                let prev_mode = self.config.mode;
                                // The mode's explanation on hover: it took four lines here.
                                let mode_hint = self.config.mode.hint(lang);
                                // The label wraps below the list when the menu is narrow: as
                                // the ComboBox's own label it got the leftover few pixels and
                                // broke into one letter per line.
                                ui.horizontal_wrapped(|ui| {
                                    let list = egui::ComboBox::from_id_salt("run-mode")
                                        .selected_text(self.config.mode.label(lang))
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(
                                                &mut self.config.mode,
                                                RunMode::Parallel,
                                                RunMode::Parallel.label(lang),
                                            );
                                            ui.selectable_value(
                                                &mut self.config.mode,
                                                RunMode::Sequential,
                                                RunMode::Sequential.label(lang),
                                            );
                                            ui.selectable_value(
                                                &mut self.config.mode,
                                                RunMode::Chain,
                                                RunMode::Chain.label(lang),
                                            );
                                        })
                                        .response
                                        .on_hover_text(mode_hint);
                                    let name = ui.label(t(lang, "실행 모드"));
                                    list.labelled_by(name.id);
                                });
                                if self.config.mode == RunMode::Sequential
                                    && ui
                                        .checkbox(
                                            &mut self.config.seq_groups,
                                            t(lang, "따로 연결된 묶음은 동시에 실행"),
                                        )
                                        .on_hover_text(t(
                                            lang,
                                            "서로 연결되지 않은 노드 묶음마다 하나씩 동시에 실행합니다. 한 묶음 안에서는 순서대로 하나씩 실행합니다 (실행 슬롯 한도는 그대로).",
                                        ))
                                        .changed()
                                {
                                    self.status = if self.config.seq_groups {
                                        t(lang, "순차: 따로 연결된 묶음을 동시에 실행합니다.")
                                    } else {
                                        t(lang, "순차: 전부 하나씩 실행합니다.")
                                    }
                                    .to_string();
                                    self.mark_dirty();
                                }
                                if self.config.mode != prev_mode {
                                    self.status = t(lang, "실행 모드: {}")
                                        .replace("{}", self.config.mode.label(lang));
                                    self.mark_dirty();
                                }
                                // The one primary button. While anything runs it is the stop
                                // button, with the progress right under it: both used to sit
                                // at the end of this section, below the fold of a 700 px window.
                                // A card running alone is not a batch: "run all" stays (a batch
                                // may start beside it), with a stop for what is running under it.
                                if self.batch.is_active() {
                                    let label = {
                                        let total = self.batch.queue().len();
                                        let done = self.batch.done_count().min(total);
                                        t(lang, "■ 중지 ({done}/{total})")
                                            .replace("{done}", &done.to_string())
                                            .replace("{total}", &total.to_string())
                                    };
                                    if hud_button(ui, &label, STOP_RED)
                                        .on_hover_text(t(
                                            lang,
                                            "실행 중인 노드를 모두 취소합니다 · Shift+Esc",
                                        ))
                                        .clicked()
                                    {
                                        self.cancel_all();
                                    }
                                    if self.batch.is_active() {
                                        let total = self.batch.queue().len().max(1) as f32;
                                        let done = (self
                                            .batch
                                            .done_count()
                                            .min(self.batch.queue().len()))
                                            as f32;
                                        ui.add(
                                            egui::ProgressBar::new(done / total)
                                                .show_percentage()
                                                .animate(true),
                                        );
                                    }
                                } else {
                                    if hud_button(ui, t(lang, "▶ ON 전체 실행"), pal.accent)
                                        .on_hover_text(t(lang, "켜진 노드를 모두 실행 · Ctrl+Enter"))
                                        .clicked()
                                    {
                                        self.run_batch();
                                    }
                                    // Waiting for a person is not running: its own count.
                                    let running = self
                                        .pending
                                        .keys()
                                        .filter(|id| !self.approvals.contains_key(id))
                                        .count();
                                    if !self.pending.is_empty() {
                                        let label = if running > 0 {
                                            t(lang, "■ 중지 ({n}개 실행 중)")
                                                .replace("{n}", &running.to_string())
                                        } else {
                                            t(lang, "■ 중지 ({n}개 승인 대기)").replace(
                                                "{n}",
                                                &self.pending.len().to_string(),
                                            )
                                        };
                                        if side_button(ui, true, label)
                                            .on_hover_text(t(
                                                lang,
                                                "실행 중인 노드를 모두 취소합니다 · Shift+Esc",
                                            ))
                                            .clicked()
                                        {
                                            self.cancel_all();
                                        }
                                    }
                                }
                                // Scheduling lives with the button it triggers: a one-line status
                                // (next run, countdown) and the editor right below it.
                                self.batch_schedule_ui(ui);
                                // Run selection: only once there is a selection to run.
                                let sel_count = self.selected.len();
                                if sel_count > 0 {
                                    let sel_label = t(lang, "▶ 선택 {n}개 실행")
                                        .replace("{n}", &sel_count.to_string());
                                    if side_button(ui, !self.batch.is_active(), sel_label)
                                        .on_hover_text(t(
                                            lang,
                                            "선택한 노드만 실행합니다 (Shift+클릭·Shift+드래그로 선택) · Shift+Enter",
                                        ))
                                        .on_disabled_hover_text(t(
                                            lang,
                                            "실행이 끝나거나 멈춘 뒤에 시작할 수 있습니다",
                                        ))
                                        .clicked()
                                    {
                                        self.run_selected();
                                    }
                                }
                                self.run_menu_extras(ui);
                            });
                        egui::CollapsingHeader::new(t(lang, "만들기"))
                            .default_open(true)
                            .id_salt("cat-make")
                            .show(ui, |ui| {
                                if side_button(ui, true, t(lang, "＋ 노드 추가"))
                                    .on_hover_text(t(lang, "보이는 곳에 새 노드 · Ctrl+N"))
                                    .clicked()
                                {
                                    self.add_node_in_view(
                                        t(lang, "프롬프트 {}")
                                            .replace("{}", &self.next_id.to_string()),
                                        String::new(),
                                    );
                                    self.status =
                                        t(lang, "새 노드를 추가했습니다. 타이틀바로 이동하세요.")
                                            .to_string();
                                }
                                if side_button(ui, true, t(lang, "✨ 블루프린트"))
                                    .on_hover_text(t(lang, "프롬프트로 노드 여러 개 만들기"))
                                    .clicked()
                                {
                                    self.blueprint_open = true;
                                    self.blueprint_status.clear();
                                }
                                if side_button(ui, true, t(lang, "녹음으로 문서 만들기"))
                                    .on_hover_text(t(
                                        lang,
                                        "음성 → 텍스트 → 회의록 정리 → 워드 저장(문서 폴더) 노드 셋을 연결해 만듭니다",
                                    ))
                                    .clicked()
                                {
                                    let [first, ..] = self.add_recording_doc_template(None);
                                    if let Some(pos) =
                                        self.nodes.iter().find(|n| n.id == first).map(|n| n.pos)
                                    {
                                        self.reveal(pos);
                                    }
                                }
                            });
                        egui::CollapsingHeader::new(t(lang, "화면"))
                            .default_open(true)
                            .id_salt("cat-view")
                            .show(ui, |ui| {
                                if ui
                                    .button(if self.results_open {
                                        t(lang, "결과 패널 닫기")
                                    } else {
                                        t(lang, "전체 결과 보기")
                                    })
                                    .clicked()
                                {
                                    self.results_open = !self.results_open;
                                }
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(t(lang, "줌:"));
                                    if ui
                                        .button("－")
                                        .on_hover_text(t(lang, "축소 · Ctrl+−"))
                                        .clicked()
                                    {
                                        self.zoom_step(1.0 / 1.2);
                                    }
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{}%",
                                            (self.zoom * 100.0).round() as i32
                                        ))
                                        .monospace()
                                        .strong(),
                                    );
                                    if ui
                                        .button("＋")
                                        .on_hover_text(t(lang, "확대 · Ctrl+＋"))
                                        .clicked()
                                    {
                                        self.zoom_step(1.2);
                                    }
                                    if ui
                                        .button(t(lang, "100%·원점"))
                                        .on_hover_text(t(lang, "줌 100%·원점으로 되돌립니다"))
                                        .clicked()
                                    {
                                        self.zoom = 1.0;
                                        // The view's corner: window (0,0) is under the menu.
                                        self.canvas =
                                            self.central_rect.map_or([0.0, 0.0], |r| [r[0], r[1]]);
                                        self.mark_dirty();
                                    }
                                    if ui
                                        .button(t(lang, "전체 보기"))
                                        .on_hover_text(t(lang, "모든 노드가 들어오게 맞춥니다 · F"))
                                        .clicked()
                                    {
                                        self.fit_view();
                                    }
                                    if ui
                                        .button(if self.show_minimap {
                                            t(lang, "미니맵 끄기")
                                        } else {
                                            t(lang, "미니맵 켜기")
                                        })
                                        .on_hover_text(t(lang, "우하단 전체 지도 표시 전환"))
                                        .clicked()
                                    {
                                        self.show_minimap = !self.show_minimap;
                                    }
                                });
                                // Canvas background: follow theme or custom color + grid style
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(t(lang, "배경:"));
                                    let mut bg_theme =
                                        matches!(self.config.canvas_bg, CanvasBg::Theme);
                                    if ui
                                        .selectable_value(&mut bg_theme, true, t(lang, "테마"))
                                        .clicked()
                                    {
                                        self.config.canvas_bg = CanvasBg::Theme;
                                        self.mark_dirty();
                                    }
                                    let mut custom = match self.config.canvas_bg {
                                        CanvasBg::Custom(c) => c,
                                        CanvasBg::Theme => [255, 255, 255],
                                    };
                                    if ui
                                        .selectable_value(&mut bg_theme, false, t(lang, "직접"))
                                        .clicked()
                                    {
                                        self.config.canvas_bg = CanvasBg::Custom(custom);
                                        self.mark_dirty();
                                    }
                                    if !bg_theme
                                        && egui::color_picker::color_edit_button_srgb(
                                            ui,
                                            &mut custom,
                                        )
                                        .changed()
                                    {
                                        self.config.canvas_bg = CanvasBg::Custom(custom);
                                        self.mark_dirty();
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(t(lang, "격자:"));
                                    for style in
                                        [GridStyle::Dots, GridStyle::Lines, GridStyle::None]
                                    {
                                        if ui
                                            .selectable_value(
                                                &mut self.config.grid,
                                                style,
                                                style.label(lang),
                                            )
                                            .clicked()
                                        {
                                            self.mark_dirty();
                                        }
                                    }
                                });
                                // Map boundary (board): off by default; when on, cards stay inside it.
                                if ui
                                    .checkbox(&mut self.config.snap_grid, t(lang, "격자에 맞추기"))
                                    .on_hover_text(t(lang, "놓은 카드를 격자 칸에 맞춥니다"))
                                    .changed()
                                {
                                    self.mark_dirty();
                                }
                                if ui
                                    .checkbox(
                                        &mut self.config.board_unlimited,
                                        t(lang, "맵 크기 제한 없음"),
                                    )
                                    .on_hover_text(t(
                                        lang,
                                        "켜면 카드를 캔버스 어디에나 둘 수 있습니다. 끄면 아래 크기의 맵 안에 가둡니다.",
                                    ))
                                    .changed()
                                {
                                    self.mark_dirty();
                                }
                                ui.add_enabled_ui(!self.config.board_unlimited, |ui| ui.horizontal_wrapped(|ui| {
                                    ui.label(t(lang, "맵 크기:"));
                                    let mut w = self.config.board_w;
                                    let mut h = self.config.board_h;
                                    let rw = ui.add(
                                        egui::DragValue::new(&mut w)
                                            .range(400.0..=20000.0)
                                            .speed(20.0),
                                    );
                                    ui.label("×");
                                    let rh = ui.add(
                                        egui::DragValue::new(&mut h)
                                            .range(400.0..=20000.0)
                                            .speed(20.0),
                                    );
                                    if rw.changed() || rh.changed() {
                                        self.config.board_w = w.clamp(400.0, 20000.0);
                                        self.config.board_h = h.clamp(400.0, 20000.0);
                                        self.mark_dirty();
                                    }
                                }));
                            });
                        egui::CollapsingHeader::new(t(lang, "노드"))
                            .default_open(true)
                            // Ctrl+F opens it to reach the search box.
                            .open(self.focus_search.then_some(true))
                            .id_salt("cat-node")
                            .show(ui, |ui| {
                                if ui
                                    .button(t(lang, "바둑판 정렬"))
                                    .on_hover_text(t(lang, "노드를 격자로 가지런히 놓습니다"))
                                    .clicked()
                                {
                                    self.tile_nodes();
                                }
                                if self.selected.len() >= 2 {
                                    ui.label(subtle(t(lang, "선택 정렬:")));
                                    self.align_buttons(ui);
                                }
                                // Wraps: "Collapse all · Expand all" ran past the narrowest menu.
                                ui.horizontal_wrapped(|ui| {
                                    if ui.button(t(lang, "모두 접기")).clicked() {
                                        self.push_undo();
                                        for n in self.nodes.iter_mut() {
                                            n.title_only = true;
                                        }
                                        self.mark_dirty();
                                        self.status =
                                            t(lang, "모든 노드를 접었습니다.").to_string();
                                    }
                                    if ui.button(t(lang, "모두 펼치기")).clicked() {
                                        self.push_undo();
                                        for n in self.nodes.iter_mut() {
                                            n.title_only = false;
                                        }
                                        self.mark_dirty();
                                        self.status =
                                            t(lang, "모든 노드를 펼쳤습니다.").to_string();
                                    }
                                });
                                // Node search + jump
                                ui.horizontal(|ui| {
                                    ui.label(t(lang, "검색:"));
                                    let field = ui.add(
                                        egui::TextEdit::singleline(&mut self.search)
                                            .desired_width(120.0)
                                            .hint_text(t(lang, "제목·메모 검색 (Ctrl+F)")),
                                    );
                                    if std::mem::take(&mut self.focus_search) {
                                        field.request_focus();
                                        field.scroll_to_me(Some(egui::Align::Center));
                                    }
                                });
                                if !self.search.trim().is_empty() {
                                    let q = self.search.trim().to_lowercase();
                                    let hits: Vec<(usize, String)> = self
                                        .nodes
                                        .iter()
                                        .filter(|n| {
                                            n.title.to_lowercase().contains(&q)
                                                || n.memo.to_lowercase().contains(&q)
                                        })
                                        .map(|n| (n.id, n.title.clone()))
                                        .collect();
                                    let note_hits: Vec<([f32; 2], String)> = self
                                        .notes
                                        .iter()
                                        .filter(|n| n.text.to_lowercase().contains(&q))
                                        .map(|n| {
                                            let first = n.text.lines().next().unwrap_or_default();
                                            (n.pos, first.to_string())
                                        })
                                        .collect();
                                    for (id, title) in hits.iter().take(SEARCH_ROWS) {
                                        if ui
                                            .add(egui::Button::new(title).truncate())
                                            .on_hover_text(title)
                                            .clicked()
                                        {
                                            self.focus_node(*id);
                                        }
                                    }
                                    let room = SEARCH_ROWS.saturating_sub(hits.len());
                                    for (pos, line) in note_hits.iter().take(room) {
                                        let label = format!("{} {line}", t(lang, "메모:"));
                                        if ui
                                            .add(egui::Button::new(label).truncate())
                                            .on_hover_text(line)
                                            .clicked()
                                        {
                                            self.reveal(*pos);
                                        }
                                    }
                                    let found = hits.len() + note_hits.len();
                                    if found == 0 {
                                        ui.label(subtle(t(lang, "일치하는 노드 없음")));
                                    } else if found > SEARCH_ROWS {
                                        ui.label(subtle(
                                            t(lang, "외 {n}개 — 검색어를 더 입력하세요")
                                                .replace("{n}", &(found - SEARCH_ROWS).to_string()),
                                        ));
                                    }
                                }
                            });
                        egui::CollapsingHeader::new(t(lang, "편집"))
                            .default_open(true)
                            .id_salt("cat-edit")
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add_enabled_ui(!self.undo.is_empty(), |ui| {
                                        if ui
                                            .button(t(lang, "되돌리기"))
                                            .on_hover_text(t(lang, "단축키: Ctrl+Z"))
                                            .clicked()
                                        {
                                            self.undo();
                                        }
                                    });
                                    ui.add_enabled_ui(!self.redo.is_empty(), |ui| {
                                        if ui
                                            .button(t(lang, "다시 하기"))
                                            .on_hover_text(t(lang, "단축키: Ctrl+Y"))
                                            .clicked()
                                        {
                                            self.redo();
                                        }
                                    });
                                });
                                // Two-step confirmation for clearing outputs
                                let clear_armed = self
                                    .confirm_clear
                                    .is_some_and(|at| at.elapsed() <= Duration::from_secs(4));
                                if ui
                                    .button(if clear_armed {
                                        t(lang, "지우기 확인")
                                    } else {
                                        t(lang, "출력 지우기")
                                    })
                                    .clicked()
                                {
                                    if clear_armed {
                                        self.push_undo();
                                        for node in self.nodes.iter_mut() {
                                            node.output.clear();
                                        }
                                        self.confirm_clear = None;
                                        self.status =
                                            t(lang, "모든 출력을 지웠습니다.").to_string();
                                        self.mark_dirty();
                                    } else {
                                        self.confirm_clear = Some(Instant::now());
                                        self.status =
                                            t(lang, "한 번 더 누르면 지워집니다.").to_string();
                                    }
                                }
                            });
                        egui::CollapsingHeader::new(t(lang, "저장"))
                            .default_open(true)
                            .id_salt("cat-save")
                            .show(ui, |ui| {
                                // "Import" was the same as "open" under another name.
                                if ui
                                    .button(t(lang, "공유용 내보내기 (키 제외)"))
                                    .on_hover_text(t(
                                        lang,
                                        "다른 사람에게 줄 JSON 파일: 키·토큰·이 PC의 폴더·기억은 빼고 저장합니다. 지금 문서 파일은 바뀌지 않습니다",
                                    ))
                                    .clicked()
                                {
                                    self.file_dialogs.ask(FileFor::ExportCanvas, lang);
                                }
                            });
                        egui::CollapsingHeader::new(t(lang, "설정"))
                            .default_open(true)
                            .id_salt("cat-config")
                            .show(ui, |ui| {
                                if ui.button(t(lang, "설정 열기")).clicked() {
                                    self.show_settings = true;
                                }
                                if ui.button(t(lang, "정보")).clicked() {
                                    self.show_about = true;
                                }
                            });
                        hud_rule(ui, pal.accent);
                        ui.label(subtle(t(lang, "빈 곳 드래그: 캔버스 이동")));
                        ui.label(subtle(t(lang, "타이틀바 드래그: 노드 이동")));
                        ui.label(subtle(t(
                            lang,
                            "노드 입력을 연결하면 출력이 다음 노드로 이어집니다",
                        )));
                    });
            });
        self.menu_edge_grip(ctx, menu.response.rect);
    }

    /// Applies a drag of the results panel's edge before the panel is laid out.
    fn drag_results_edge(&self, ctx: &egui::Context) {
        let Some(grip) = ctx.read_response(results_grip_id()) else {
            return;
        };
        if !grip.dragged() {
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
    fn results_edge_grip(&self, ctx: &egui::Context, panel: egui::Rect) {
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
                if grip.hovered() || grip.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                    let widgets = &ui.visuals().widgets;
                    let stroke = if grip.dragged() {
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
    fn drag_menu_edge(&self, ctx: &egui::Context) {
        let Some(grip) = ctx.read_response(menu_grip_id()) else {
            return;
        };
        if !grip.dragged() {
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
    fn menu_edge_grip(&self, ctx: &egui::Context, panel: egui::Rect) {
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
                if grip.hovered() || grip.dragged() {
                    let width = panel.width();
                    ui.ctx().set_cursor_icon(if width <= MENU_NARROWEST + 0.5 {
                        egui::CursorIcon::ResizeEast
                    } else if width >= MENU_WIDTH.end() - 0.5 {
                        egui::CursorIcon::ResizeWest
                    } else {
                        egui::CursorIcon::ResizeHorizontal
                    });
                    let widgets = &ui.visuals().widgets;
                    let stroke = if grip.dragged() {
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
    fn batch_schedule_ui(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        let now = chrono::Local::now();
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            let label = if self.sched_open {
                t(lang, "예약 닫기")
            } else {
                t(lang, "예약 설정")
            };
            if ui
                .selectable_label(self.sched_open, label)
                .on_hover_text(t(
                    lang,
                    "전체 실행을 정한 시각·요일·간격에 자동으로 시작합니다",
                ))
                .clicked()
            {
                self.sched_open = !self.sched_open;
            }
            let sched = &self.config.schedule;
            if sched.enabled {
                match sched.next_due(now) {
                    Some(due) => {
                        ui.label(
                            egui::RichText::new(
                                t(lang, "다음 {at} · {left}")
                                    .replace("{at}", &short_when(due, lang))
                                    .replace("{left}", &until_text(due, now, lang)),
                            )
                            .strong(),
                        );
                    }
                    None => {
                        ui.label(subtle(idle_text(sched.idle_reason(now), lang)));
                    }
                }
            } else {
                ui.label(subtle(t(lang, "예약 꺼짐")));
            }
        });
        if !self.sched_open {
            return;
        }
        let pal = palette(self.config.theme);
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
            let bg = canvas_color(self.config.theme, self.config.canvas_bg);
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
            if bar_resp.drag_started() {
                gesture_undo = true;
                let members = self.group_members(g.id);
                let nested: Vec<usize> = self
                    .groups
                    .iter()
                    .filter(|o| o.id != g.id && rect_inside(o.rect, g.rect))
                    .map(|o| o.id)
                    .collect();
                ui.ctx().data_mut(|d| {
                    d.insert_temp(Id::unique(("group-members", g.id)), members);
                    d.insert_temp(Id::unique(("group-nested", g.id)), nested);
                });
            }
            if bar_resp.dragged() && self.linking.is_none() {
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
            if grip_resp.hovered() || grip_resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
            }
            if grip_resp.drag_started() {
                gesture_undo = true;
            }
            if grip_resp.dragged() {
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
    fn render_notes(&mut self, ui: &mut egui::Ui) {
        self.note_zones.clear();
        if self.notes.is_empty() {
            return;
        }
        enum NoteAct {
            Color(usize, [u8; 3]),
            Duplicate(usize),
            Copy(usize),
            Delete(usize),
            Format(usize),
        }
        let lang = self.config.lang;
        let z = self.zoom.max(crate::zoom::MIN_ZOOM);
        let ui_z = z.clamp(crate::node::LAYOUT_ZOOM_FLOOR, 2.5);
        let canvas = self.canvas;
        let clip = ui.clip_rect();
        let hit = self.canvas_hit_clip(ui.ctx(), clip);
        let mut undo = false;
        let mut moves: Vec<(usize, egui::Vec2)> = Vec::new();
        // New sizes (canvas units), tracked from where the drag started.
        let mut resizes: Vec<(usize, [f32; 2])> = Vec::new();
        let mut acts: Vec<NoteAct> = Vec::new();
        for idx in 0..self.notes.len() {
            let (id, pos, size, color) = {
                let n = &self.notes[idx];
                (n.id, n.pos, n.size, n.color)
            };
            let r = egui::Rect::from_min_size(
                egui::pos2(canvas[0] + pos[0] * z, canvas[1] + pos[1] * z),
                egui::vec2(size[0] * z, size[1] * z),
            );
            if !clip.intersects(r) {
                continue;
            }
            let fill = Color32::from_rgb(color[0], color[1], color[2]);
            let shade = |v: u8| (v as f32 * 0.82) as u8;
            let edge = Color32::from_rgb(shade(color[0]), shade(color[1]), shade(color[2]));
            let p = ui.painter();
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
            let head_h = (18.0 * ui_z).min(r.height() * 0.4).max(4.0);
            let head = egui::Rect::from_min_size(r.min, egui::vec2(r.width(), head_h));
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
            let head_resp = ui
                .interact(
                    head.intersect(hit),
                    Id::unique(("note-head", id)),
                    Sense::click_and_drag(),
                )
                .on_hover_text(t(lang, "드래그: 이동 · 우클릭: 색·복제·삭제"));
            if head_resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            } else if head_resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            if head_resp.drag_started() {
                undo = true;
            }
            if head_resp.dragged() && self.linking.is_none() {
                moves.push((id, head_resp.drag_delta()));
            }
            if !self.right_click_spent {
                head_resp.context_menu(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(t(lang, "색:"));
                        for c in crate::node::NOTE_COLORS {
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
            if head.width() >= 40.0 && head_h >= 12.0 {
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
            let pad = 6.0 * ui_z;
            let body = egui::Rect::from_min_max(
                egui::pos2(r.min.x + pad, head.max.y + pad * 0.5),
                egui::pos2(r.max.x - pad, r.max.y - pad),
            );
            if self.zoom >= crate::node::LAYOUT_ZOOM_FLOOR
                && body.width() > 20.0
                && body.height() > 10.0
            {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
                child.set_clip_rect(body.intersect(clip).intersect(hit));
                // A new note may reuse the id of a deleted one: its text history goes too.
                if self.note_focus == Some(id) {
                    ui.ctx().data_mut(|d| {
                        d.remove::<egui::text_edit::TextEditState>(Id::unique(("note-text", id)))
                    });
                }
                let style = self.notes[idx].style.clone();
                let font = self.memo_fonts.font_id(
                    ui.ctx(),
                    &style,
                    crate::node::NOTE_TEXT_SIZE * ui_z,
                    ui_z,
                );
                let px = font.size;
                let [nr, ng, nb] = self.notes[idx].color;
                let format = crate::memofont::memo_format_on(
                    &style,
                    font.clone(),
                    INK,
                    Color32::from_rgb(nr, ng, nb),
                );
                let ink = format.color;
                let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap: f32| {
                    let job = crate::memofont::memo_job(text.as_str(), format.clone(), wrap);
                    ui.fonts_mut(|f| f.layout_job(job))
                };
                child.visuals_mut().text_cursor.stroke.color = ink;
                let note_text = &mut self.notes[idx].text;
                let scroll = egui::ScrollArea::vertical()
                    .id_salt(("note-scroll", id))
                    .auto_shrink([false, false])
                    .max_height(body.height())
                    .show(&mut child, |ui| {
                        let output = egui::TextEdit::multiline(note_text)
                            .id(Id::unique(("note-text", id)))
                            // 0.37 drops the default padding with an explicit frame; without it
                            // the text touched the note's edge and wrapped 8 px wider.
                            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(4, 2)))
                            .font(font)
                            .text_color(ink)
                            .layouter(&mut layouter)
                            .hint_text(t(lang, "메모를 입력하세요"))
                            .desired_width(ui.available_width())
                            .min_size(egui::vec2(ui.available_width(), body.height()))
                            .show(ui);
                        if style.bold {
                            crate::memofont::paint_bold(
                                ui.painter(),
                                output.galley_pos,
                                output.galley.clone(),
                                px,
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
                // An empty note has nothing to keep: a step here would make the first undo
                // after adding a note do nothing visible.
                let armed = edit.gained_focus() && !self.notes[idx].text.is_empty();
                self.settle_text_undo(armed, edit.changed());
                if edit.changed() {
                    self.dirty = true;
                }
                if edit.has_focus() {
                    self.note_bar = Some(id);
                }
            } else if body.height() > 4.0 {
                // Zoomed far out: the first line only.
                let first = self.notes[idx]
                    .text
                    .lines()
                    .next()
                    .unwrap_or("")
                    .to_string();
                ui.painter().with_clip_rect(body.intersect(clip)).text(
                    body.min,
                    egui::Align2::LEFT_TOP,
                    first,
                    egui::FontId::proportional(10.0),
                    INK,
                );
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
            if grip_resp.hovered() || grip_resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
            }
            let start_key = Id::unique(("note-grip-start", id));
            if grip_resp.drag_started() {
                undo = true;
                let o = ui
                    .ctx()
                    .input(|i| i.pointer.press_origin())
                    .unwrap_or(r.max);
                ui.ctx()
                    .data_mut(|d| d.insert_temp(start_key, [size[0], size[1], o.x, o.y]));
            }
            if grip_resp.dragged() {
                // From the press point: past the minimum and back, the corner stays under
                // the pointer.
                let start = ui.ctx().data(|d| d.get_temp::<[f32; 4]>(start_key));
                if let (Some(s), Some(p)) = (start, ui.ctx().pointer_interact_pos()) {
                    resizes.push((id, [s[0] + (p.x - s[2]) / z, s[1] + (p.y - s[3]) / z]));
                }
            }
            for off in [4.0_f32, 8.0] {
                ui.painter().line_segment(
                    [
                        egui::pos2(r.max.x - off, r.max.y - 2.0),
                        egui::pos2(r.max.x - 2.0, r.max.y - off),
                    ],
                    egui::Stroke::new(1.5_f32, edge),
                );
            }
        }
        if undo {
            self.push_undo_gesture();
        }
        for (id, d) in moves {
            if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                n.pos[0] += d.x / z;
                n.pos[1] += d.y / z;
            }
            self.dirty = true;
        }
        for (id, want) in resizes {
            if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                n.size[0] = want[0].max(crate::node::NOTE_MIN[0]);
                n.size[1] = want[1].max(crate::node::NOTE_MIN[1]);
            }
            self.dirty = true;
        }
        // A note box that does not appear soon (zoomed far out, scrolled away) does not keep
        // its claim on the keyboard.
        if self.note_focus.is_some() {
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
                        copy.id = self.notes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
                        copy.pos = [copy.pos[0] + 24.0, copy.pos[1] + 24.0];
                        self.notes.push(copy);
                        self.mark_dirty();
                    }
                }
                NoteAct::Copy(id) => {
                    if let Some(n) = self.notes.iter().find(|n| n.id == id) {
                        ui.ctx().copy_text(n.text.clone());
                        self.status = t(lang, "메모지 글을 복사했습니다.").to_string();
                    }
                }
                NoteAct::Delete(id) => {
                    self.push_undo();
                    self.notes.retain(|n| n.id != id);
                    // Its text history must not come back in a later note with this id.
                    ui.ctx().data_mut(|d| {
                        d.remove::<egui::text_edit::TextEditState>(Id::unique(("note-text", id)))
                    });
                    self.status = t(lang, "메모지를 삭제했습니다.").to_string();
                    self.mark_dirty();
                }
            }
        }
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
            P::ZoomTo => return Some(NodeAction::ZoomTo),
            P::Toggle | P::Fold | P::Bg(_) => {
                self.push_undo();
                if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
                    match pick {
                        P::Toggle => n.enabled = !n.enabled,
                        P::Fold => n.title_only = !n.title_only,
                        P::Bg(c) => n.card_bg = c,
                        _ => {}
                    }
                }
                self.mark_dirty();
            }
            // Both need the full card: from a zoomed-out tile, the view zooms to it first.
            P::EditTitle => {
                self.push_undo();
                self.editing_title = Some(id);
                self.title_focus_pending = true;
                if self.zoom < crate::node::LAYOUT_ZOOM_FLOOR {
                    return Some(NodeAction::ZoomTo);
                }
            }
            P::Memo => {
                if self.nodes.iter().any(|n| n.id == id && n.title_only) {
                    self.push_undo();
                    if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
                        n.title_only = false;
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
                self.delete_nodes(&ids);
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
            self.add_node(
                t(lang, "프롬프트 {}").replace("{}", &id.to_string()),
                String::new(),
                true,
            );
            if let (Some(p), Some(n)) = (at, self.nodes.iter_mut().find(|n| n.id == id)) {
                n.pos = p;
            }
            self.selected = [id].into_iter().collect();
            ui.close();
        }
        if menu_item(ui, true, t(lang, "여기에 메모지 추가"), "") {
            self.add_note(at);
        }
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
        if n > 0 {
            if ui.button(t(lang, "선택 복사 (Ctrl+C)")).clicked() {
                if let Some(text) = self.copy_selection() {
                    ui.ctx().copy_text(text);
                }
                ui.close();
            }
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
                self.delete_nodes(&ids);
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
            self.mark_dirty();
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
    fn selected_output(&mut self, ui: &mut egui::Ui) {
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

    pub(crate) fn render_results(&mut self, root: &mut egui::Ui) {
        let ctx = &root.ctx().clone();
        let lang = self.config.lang;
        let pal = palette(self.config.theme);
        // ── Right live results ─────────────────────────────────
        if self.results_open {
            let mut results_clip = None;
            self.drag_results_edge(ctx);
            let results = egui::Panel::right(RESULTS_PANEL_ID)
                .resizable(false)
                .default_size(RESULTS_START_WIDTH)
                .size_range(RESULTS_WIDTH)
                .frame(hud_panel_frame(pal.result, pal.faint))
                .show(root, |ui| {
                    // A child does not grow its parent: a wide row (an agent's tools, a
                    // running node's buttons) used to push the panel wider on a click.
                    let room = ui.available_rect_before_wrap();
                    let mut body = ui.new_child(egui::UiBuilder::new().max_rect(room));
                    ui.advance_cursor_after_rect(room);
                    let ui = &mut body;
                    results_clip = Some(ui.clip_rect());
                    // A newly picked node opens on its own tab.
                    let picked = (self.selected.len() == 1)
                        .then(|| self.selected.iter().next().copied())
                        .flatten();
                    if picked.is_some() && picked != self.results_tab_for {
                        self.results_tab = ResultsTab::Selected;
                    }
                    self.results_tab_for = picked;
                    if self.selected.is_empty() {
                        self.results_tab = ResultsTab::All;
                    }
                    // "Close" first, from the right: laid out after a label that took the
                    // rest of the row, it covered the end of the token count.
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(t(lang, "닫기")).on_hover_text("Ctrl+R").clicked() {
                                self.results_open = false;
                            }
                            let all: Vec<usize> = self.nodes.iter().map(|n| n.id).collect();
                            // Done well, and what did not: errors and skips counted as done
                            // made 7 failures read "500/500".
                            let (done, failed) = self.nodes.iter().fold((0, 0), |(d, f), n| {
                                match outcome(lang, &n.output) {
                                    Outcome::Done => (d + 1, f),
                                    Outcome::Error | Outcome::NotRun(_) => (d, f + 1),
                                    Outcome::None => (d, f),
                                }
                            });
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                if self.selected.is_empty() {
                                    ui.label(section_title(t(lang, "전체 결과")));
                                } else {
                                    ui.selectable_value(
                                        &mut self.results_tab,
                                        ResultsTab::Selected,
                                        bold(egui::RichText::new(t(lang, "선택 노드"))),
                                    );
                                    if ui
                                        .selectable_value(
                                            &mut self.results_tab,
                                            ResultsTab::All,
                                            bold(egui::RichText::new(t(lang, "전체 결과"))),
                                        )
                                        .clicked()
                                    {
                                        // The list opens at the picked node's row.
                                        self.scroll_results_to = picked;
                                    }
                                }
                                pill(
                                    ui,
                                    format!("{done}/{}", self.nodes.len()),
                                    pal.faint,
                                    legible_on(INK_SUB, pal.faint),
                                );
                                if failed > 0
                                    && ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(
                                                    t(lang, "실패 {n}")
                                                        .replace("{n}", &failed.to_string()),
                                                )
                                                .color(crate::theme::err_ink())
                                                .strong(),
                                            )
                                            .small(),
                                        )
                                        .on_hover_text(t(
                                            lang,
                                            "실패·건너뜀만 봅니다 · F8: 다음 실패로",
                                        ))
                                        .clicked()
                                {
                                    self.results_tab = ResultsTab::All;
                                    self.results_filter = ResultsFilter::Failed;
                                }
                                // Cost and tokens of the outputs on the canvas now, short; the
                                // long form on hover.
                                if let Some(short) = crate::run::usage_compact(&self.nodes, &all) {
                                    let long = crate::run::usage_summary(lang, &self.nodes, &all)
                                        .unwrap_or_default();
                                    ui.add(egui::Label::new(subtle(short)).truncate())
                                        .on_hover_text(long);
                                }
                            });
                        });
                    });
                    hud_rule(ui, pal.accent);
                    // On a short window everything above pushed the node list out of view.
                    egui::ScrollArea::vertical()
                        .id_salt("results-panel-scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            // ── The selected node: its settings, then what it answered ──
                            if self.results_tab == ResultsTab::Selected {
                                self.render_inspector(ui);
                                self.selected_output(ui);
                                return;
                            }
                            // The combined output, folded: the node list below shows each
                            // answer under its title, and the new window shows all of it.
                            egui::CollapsingHeader::new(t(lang, "합친 결과 미리보기"))
                                .id_salt("combined-preview")
                                .default_open(false)
                                .show(ui, |ui| {
                                    output_frame(ctx).show(ui, |ui| {
                                        egui::ScrollArea::vertical()
                                            .max_height(220.0)
                                            .stick_to_bottom(true)
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        crate::node::combined_preview(
                                                            &self.nodes,
                                                            lang,
                                                        ),
                                                    )
                                                    .wrap()
                                                    .selectable(true),
                                                );
                                            });
                                    });
                                });
                            // One row of chips, not three full-width buttons.
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .button(t(lang, "전체 복사"))
                                    .on_hover_text(t(lang, "모든 노드의 출력을 제목과 함께 복사"))
                                    .clicked()
                                {
                                    ctx.copy_text(combined_results(&self.nodes));
                                    self.status = t(lang, "전체 결과를 복사했습니다.").to_string();
                                }
                                if ui
                                    .button(t(lang, "새 창"))
                                    .on_hover_text(t(lang, "합친 결과를 큰 창으로"))
                                    .clicked()
                                {
                                    self.show_combined_zoom = true;
                                }
                                if ui
                                    .button(t(lang, "라이브 결과창"))
                                    .on_hover_text(t(lang, "노드별 결과를 따로 띄운 창 (실행 중 실시간)"))
                                    .clicked()
                                {
                                    self.raise_results_window = self.show_results_window;
                                    self.show_results_window = true;
                                }
                            });
                            // Share: one menu. It sat at the weight of the AI actions.
                            // Only whether it passes the hint: joining every result to count
                            // it cost the whole text each frame.
                            let combined_chars = {
                                let mut n = 0usize;
                                for node in self.nodes.iter().filter(|n| !n.output.trim().is_empty()) {
                                    n += node.title.chars().count() + node.output.chars().count() + 5;
                                    if n > crate::share::SHARE_HINT_CHARS {
                                        break;
                                    }
                                }
                                n
                            };
                            ui.menu_button(t(lang, "공유 ▼"), |ui| {
                                if combined_chars > crate::share::SHARE_HINT_CHARS {
                                    ui.label(subtle(
                                        t(lang, "메일·Threads에는 앞 {n}자쯤만 들어갑니다")
                                            .replace(
                                                "{n}",
                                                &crate::share::SHARE_HINT_CHARS.to_string(),
                                            ),
                                    ));
                                }
                                if ui.button(t(lang, "메일")).clicked() {
                                    ui.close();
                                    let url = share::mailto_url(
                                        t(lang, "Symphony Canvas 결과"),
                                        &combined_results(&self.nodes),
                                    );
                                    if open::that(&url).is_ok() {
                                        self.status = t(lang, "메일 앱을 열었습니다.").to_string();
                                    } else {
                                        self.status =
                                            t(lang, "메일 앱을 열지 못했습니다.").to_string();
                                    }
                                }
                                if ui.button("Facebook").clicked() {
                                    ui.close();
                                    // No prefilled-text support, so copy the caption and open the home page.
                                    ctx.copy_text(combined_results(&self.nodes));
                                    let _ = open::that(share::facebook_url());
                                    self.status =
                                        t(lang, "캡션을 복사했습니다. 페이스북에 붙여넣으세요.")
                                            .to_string();
                                }
                                if ui.button("Threads").clicked() {
                                    ui.close();
                                    let url = share::threads_url(&combined_results(&self.nodes));
                                    let _ = open::that(&url);
                                    self.status =
                                        t(lang, "Threads 작성 창을 열었습니다.").to_string();
                                }
                                if ui.button("Instagram").clicked() {
                                    ui.close();
                                    ctx.copy_text(combined_results(&self.nodes));
                                    let _ = open::that(share::instagram_url());
                                    self.status =
                                        t(lang, "캡션을 복사했습니다. 인스타그램에 붙여넣으세요.")
                                            .to_string();
                                }
                                if ui
                                    .button(t(lang, "문서 저장"))
                                    .on_hover_text(t(
                                        lang,
                                        "Markdown·텍스트, 또는 표(CSV·JSON: id·상태·모델·토큰·비용·답)",
                                    ))
                                    .clicked()
                                {
                                    ui.close();
                                    self.file_dialogs.ask(FileFor::SaveResults, lang);
                                }
                                // The few that failed among many, as a table to paste.
                                if ui.button(t(lang, "실패만 복사 (CSV)")).clicked() {
                                    ui.close();
                                    ctx.copy_text(crate::share::results_table(
                                        &self.nodes,
                                        false,
                                        true,
                                    ));
                                    self.status = t(lang, "실패·건너뜀 결과를 표로 복사했습니다.")
                                        .to_string();
                                }
                            });
                            // AI on all the results: written here, then shared from its row.
                            let busy = self.live_ai.job.is_some();
                            let mut start: Option<crate::liveai::Kind> = None;
                            ui.horizontal_wrapped(|ui| {
                                ui.label(subtle(t(lang, "AI:")));
                                for kind in [
                                    crate::liveai::Kind::Report,
                                    crate::liveai::Kind::Summary,
                                    crate::liveai::Kind::Insight,
                                ] {
                                    if ui
                                        .add_enabled(
                                            !busy,
                                            egui::Button::new(t(lang, kind.label())),
                                        )
                                        .on_hover_text(t(lang, kind.hint()))
                                        .on_disabled_hover_text(t(
                                            lang,
                                            "다른 AI 분석이 진행 중입니다.",
                                        ))
                                        .clicked()
                                    {
                                        start = Some(kind);
                                    }
                                }
                                // The other choices (fact check, two AIs, what changed) and
                                // the settings (web sources, provider search, after each run).
                                let offer = crate::liveai::Offer {
                                    changes: self
                                        .nodes
                                        .iter()
                                        .any(crate::liveground::may_have_changes),
                                    shown: &[
                                        crate::liveai::Kind::Report,
                                        crate::liveai::Kind::Summary,
                                        crate::liveai::Kind::Insight,
                                    ],
                                    ..Default::default()
                                };
                                let (act, changed) = crate::liveai::ai_button(
                                    ui,
                                    lang,
                                    &mut self.config,
                                    busy,
                                    offer,
                                );
                                if changed {
                                    self.mark_dirty();
                                }
                                if let Some(crate::liveai::MenuAct::Ai(kind)) = act {
                                    start = Some(kind);
                                }
                            });
                            // What starts here opens in the AI window (an OS window of
                            // its own), where the answer has room and its saves.
                            if let Some(kind) = start {
                                self.live_ai.to_window = true;
                                self.start_live_ai_all(kind);
                                self.live_ai.to_window = false;
                            }
                            let busy = self.live_ai.job.is_some();
                            if busy || !self.live_ai.answers.is_empty() {
                                ui.horizontal_wrapped(|ui| {
                                    if busy {
                                        ui.spinner();
                                        ui.label(subtle(t(lang, "AI 분석 중…")));
                                    } else {
                                        ui.label(subtle(
                                            t(lang, "AI 답 {n}개")
                                                .replace(
                                                    "{n}",
                                                    &self.live_ai.answers.len().to_string(),
                                                ),
                                        ));
                                    }
                                    let label = if self.live_ai.window {
                                        t(lang, "AI 결과 창 앞으로")
                                    } else {
                                        t(lang, "AI 결과 창 열기")
                                    };
                                    if ui
                                        .button(label)
                                        .on_hover_text(t(
                                            lang,
                                            "보고서·요약 결과를 새 창에서 보고 Word·텍스트로 저장합니다.",
                                        ))
                                        .clicked()
                                    {
                                        self.live_ai.open_window();
                                    }
                                });
                            }
                            ui.separator();
                            ui.label(section_title(t(lang, "노드별 출력")));
                            ui.label(subtle(t(lang, "실행되면 여기에 실시간으로 모입니다")));
                            let failed_n = self
                                .nodes
                                .iter()
                                .filter(|n| {
                                    matches!(
                                        outcome(lang, &n.output),
                                        Outcome::Error | Outcome::NotRun(_)
                                    )
                                })
                                .count();
                            let running_n = self.pending.len();
                            ui.horizontal_wrapped(|ui| {
                                for (f, label) in [
                                    (
                                        ResultsFilter::All,
                                        t(lang, "전체 {n}")
                                            .replace("{n}", &self.nodes.len().to_string()),
                                    ),
                                    (
                                        ResultsFilter::Failed,
                                        t(lang, "실패 {n}").replace("{n}", &failed_n.to_string()),
                                    ),
                                    (
                                        ResultsFilter::Running,
                                        t(lang, "실행 중 {n}")
                                            .replace("{n}", &running_n.to_string()),
                                    ),
                                ] {
                                    ui.selectable_value(&mut self.results_filter, f, label);
                                }
                            });
                            let filter = self.results_filter;
                            let mut row_rects: Vec<(usize, [f32; 4])> = Vec::new();
                            let mut heights: Vec<(usize, f32)> = Vec::new();
                            egui::ScrollArea::vertical().show(ui, |ui| {
                                // By node order, not the drawing order a click changes.
                                let mut listed: Vec<&crate::node::PromptNode> = self
                                    .nodes
                                    .iter()
                                    .filter(|n| match filter {
                                        ResultsFilter::All => true,
                                        ResultsFilter::Failed => matches!(
                                            outcome(lang, &n.output),
                                            Outcome::Error | Outcome::NotRun(_)
                                        ),
                                        ResultsFilter::Running => self.pending.contains_key(&n.id),
                                    })
                                    .collect();
                                listed.sort_by_key(|n| n.id);
                                if listed.is_empty() && filter != ResultsFilter::All {
                                    ui.label(subtle(t(lang, "해당하는 노드가 없습니다.")));
                                }
                                let view = ui.clip_rect().expand(200.0);
                                for node in listed {
                                    // Out of sight with a known height: its space only. The
                                    // row to scroll to is always laid out.
                                    let top = ui.cursor().min.y;
                                    if self.scroll_results_to != Some(node.id)
                                        && let Some(h) = self.result_heights.get(&node.id).copied()
                                        && (top + h < view.min.y || top > view.max.y)
                                    {
                                        ui.allocate_space(egui::vec2(ui.available_width(), h));
                                        heights.push((node.id, h));
                                        continue;
                                    }
                                    let waiting = self.approvals.contains_key(&node.id);
                                    let busy = self.pending.contains_key(&node.id) && !waiting;
                                    let row =
                                        ui.horizontal(|ui| {
                                            let dot = if node.enabled { "●" } else { "○" };
                                            ui.label(egui::RichText::new(dot).color(
                                                match outcome(lang, &node.output) {
                                                    _ if !node.enabled => legible(INK_SUB),
                                                    Outcome::Error => crate::theme::err_ink(),
                                                    Outcome::NotRun(_) => WAIT_AMBER,
                                                    _ => done_color(pal.accent),
                                                },
                                            ));
                                            result_title(ui, &node.title, 170.0);
                                            if waiting {
                                                ui.label(
                                                    egui::RichText::new(t(lang, "⏸ 승인 대기"))
                                                        .color(WAIT_AMBER),
                                                );
                                            } else if busy {
                                                ui.spinner();
                                                ui.label(subtle(t(lang, "생성 중…")));
                                            } else {
                                                ui.label(
                                                    egui::RichText::new(t(lang, "{}회").replace(
                                                        "{}",
                                                        &node.run_count.to_string(),
                                                    ))
                                                    .monospace()
                                                    .color(legible(INK_SUB)),
                                                );
                                            }
                                        });
                                    // The picked node's row comes into view.
                                    if self.scroll_results_to == Some(node.id) {
                                        row.response.scroll_to_me(Some(egui::Align::TOP));
                                        self.scroll_results_to = None;
                                    }
                                    // Only the part visible in the scroll view: a row scrolled out of
                                    // sight must not catch clicks meant for the panel's buttons.
                                    let rr = row.response.rect.intersect(ui.clip_rect());
                                    if rr.is_positive() {
                                        row_rects.push((
                                            node.id,
                                            [rr.min.x, rr.min.y, rr.max.x, rr.max.y],
                                        ));
                                    }
                                    // Generated/attached images also show as thumbnails in results.
                                    if let Some(path) = node.image_path.clone() {
                                        match self.node_textures.load(ctx, node.id, &path) {
                                            NodeImage::Ready(tex) => {
                                                output_frame(ctx).show(ui, |ui| {
                                                    ui.add(
                                                        egui::Image::new(&tex)
                                                            .max_width(ui.available_width())
                                                            .max_height(self.config.image_h),
                                                    );
                                                });
                                            }
                                            NodeImage::Loading => {
                                                ui.label(subtle(t(lang, "(이미지 불러오는 중…)")));
                                            }
                                            NodeImage::Missing => {
                                                ui.label(subtle(t(
                                                    lang,
                                                    "(이미지를 찾을 수 없음)",
                                                )));
                                            }
                                        }
                                    }
                                    if node.output.is_empty() {
                                        ui.label(subtle(t(lang, "(출력 없음)")));
                                    } else {
                                        output_frame(ctx).show(ui, |ui| {
                                            let (shown, cut) = crate::node::head(
                                                &node.output,
                                                crate::node::PREVIEW_CHARS,
                                            );
                                            ui.add(egui::Label::new(shown).wrap().selectable(true));
                                            if cut {
                                                ui.label(subtle(t(
                                                    lang,
                                                    "… (여기는 앞부분만 — 전체는 라이브 결과·출력 창에서 보거나 복사하세요)",
                                                )));
                                            }
                                        });
                                    }
                                    ui.separator();
                                    heights.push((node.id, (ui.cursor().min.y - top).max(1.0)));
                                }
                            });
                            self.result_heights.clear();
                            self.result_heights.extend(heights);
                            self.result_row_rects.clear();
                            self.result_row_rects.extend(row_rects);
                        });
                });
            patch_panel_overflow(
                ctx,
                results_clip,
                results.response.rect,
                hud_panel_frame(pal.result, pal.faint),
            );
            self.results_edge_grip(ctx, results.response.rect);
        } else {
            // A closed panel leaves no click targets on top of the cards.
            self.result_row_rects.clear();
        }
    }

    /// Stops one node's job and lets the batch move on.
    pub(crate) fn cancel_node(&mut self, id: usize) {
        let lang = self.config.lang;
        // A node waiting to try again is still running, as far as a person is concerned.
        let was_waiting = self.runctl.retry.remove(&id).is_some();
        self.runctl.attempts.remove(&id);
        self.runctl.stretched.remove(&id);
        let spent = self.runctl.carried.remove(&id);
        self.runctl.fingerprints.remove(&id);
        // The rest of this run's state for the node: left behind, the next run went on the
        // fallback model, ran outside the run slots at the discount price, or skipped the
        // approval its new outside text needs.
        self.runctl.fallback.remove(&id);
        self.runctl.batched.remove(&id);
        self.runctl.to_batch.retain(|slot| slot.id != id);
        self.runctl.cleared.remove(&id);
        self.runctl.held_text.remove(&id);
        let had_job = self.pending.remove(&id).is_some() || was_waiting;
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
        if self.batch.queue().contains(&id) {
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
                        self.mark_dirty();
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
                    ui.painter().rect_stroke(
                        board,
                        0.0,
                        egui::Stroke::new(2.0_f32, pal.accent),
                        egui::StrokeKind::Middle,
                    );
                }
                // Adaptive grid: pick a step so on-screen spacing is ~30px.
                {
                    let bgc = canvas_color(self.config.theme, self.config.canvas_bg);
                    let gc = grid_color(bgc);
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
                                let mut x = x0;
                                while x < rect.max.x {
                                    let mut y = y0;
                                    while y < rect.max.y {
                                        ui.painter().circle_filled(egui::Pos2::new(x, y), 1.5, gc);
                                        y += s;
                                    }
                                    x += s;
                                }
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
                self.render_notes(ui);
                let shift = ctx.input(|i| i.modifiers.shift);
                if bg.drag_started() && shift && self.linking.is_none() {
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
                    self.mark_dirty();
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
                        if bg.drag_stopped() {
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
                        }
                    } else {
                        self.band_start = None;
                    }
                }
                // Click empty space = deselect. Shift+click toggles just that card.
                if bg.clicked() {
                    if shift {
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
                    let count = node.inputs.len();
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
                let bare_canvas = canvas_color(self.config.theme, self.config.canvas_bg);
                let on_canvas = Some((bare_canvas, on_fill(bare_canvas)));
                if self.nodes.len() < 4 {
                    let mut bottom = ui.cursor().top();
                    crate::theme::with_subtle_on(on_canvas, || {
                        for tip in [
                            "빈 곳 드래그: 캔버스 이동 · 설정에서 AI·MCP 연결",
                            "연결: 동그라미 드래그 · 카드의 → 연결 버튼 · L(선택 연결)",
                            "휠: 확대/축소 · 긴 글 위는 내용 스크롤",
                            "Shift+드래그: 박스 선택 · 선 ×·카드 ×: 연결 끊기 · Delete: 선택 삭제",
                        ] {
                            bottom = ui.label(subtle(t(lang, tip))).rect.bottom();
                        }
                    });
                    // The first-run cards are laid out below this (they covered the tips).
                    ctx.data_mut(|d| d.insert_temp(canvas_tips_bottom_id(), bottom));
                }
                // Empty-canvas hint: nudge to add a node when there are none
                if self.nodes.is_empty() {
                    ui.centered_and_justified(|ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(60.0);
                            ui.label(section_title(t(lang, "아직 노드가 없습니다")));
                            crate::theme::with_subtle_on(on_canvas, || {
                                ui.label(subtle(t(lang, "버튼을 눌러 첫 프롬프트를 만드세요")));
                            });
                            if theme_button(ui, t(lang, "＋ 첫 노드 만들기"), pal.accent).clicked()
                            {
                                self.add_node(
                                    t(lang, "프롬프트 {}").replace("{}", &self.next_id.to_string()),
                                    String::new(),
                                    true,
                                );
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
        let bare = canvas_color(self.config.theme, self.config.canvas_bg);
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
        for node in &self.nodes {
            let Some(dst) = node.last_rect else {
                continue;
            };
            let count = node.inputs.len();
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
                    (pal.accent, (2.5 * k).max(1.5))
                } else {
                    (base.gamma_multiply(0.3), (1.5 * k).max(1.0))
                };
                // Zoomed out, a link a few dozen pixels across is drawn straight (a curve that
                // small looks the same) and without its start dot (about a pixel there): the
                // three shapes of each of 5,000 links were half of a zoomed-out frame.
                let small = overview && hull.width() < 520.0 && hull.height() < 520.0;
                if small {
                    painter.line_segment([g.p0, g.p1], egui::Stroke::new(width, color));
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
                    let red = crate::theme::err_ink();
                    let r = (9.0 * k).max(6.0);
                    painter.circle_filled(g.mid, r, Color32::WHITE);
                    painter.circle_stroke(g.mid, r, egui::Stroke::new(1.5_f32, red));
                    let x = r * 0.55;
                    let x_stroke = egui::Stroke::new(2.0_f32, red);
                    painter.line_segment(
                        [g.mid + egui::vec2(-x, -x), g.mid + egui::vec2(x, x)],
                        x_stroke,
                    );
                    painter.line_segment(
                        [g.mid + egui::vec2(-x, x), g.mid + egui::vec2(x, -x)],
                        x_stroke,
                    );
                }
            }
        }
        // Link mode: mark only the cards a link can go to, and dim the rest. Marking every card
        // said a cycle or a link that is already there would be taken, and refused it on drop.
        // What the dragged link would close a loop with, worked out once a frame: asked for
        // every card, the walk up from the source was nodes³ a frame (33 s at the end of a
        // chain of 5,000).
        let loops = self
            .linking
            .map(|src| crate::node::LinkFrom::new(&self.nodes, src));
        let linkable = |dst: &crate::node::PromptNode, src_id: usize| {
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
                            egui::Stroke::new(2.0_f32, pal.accent),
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
                    egui::Stroke::new(4.0_f32, pal.accent.gamma_multiply(0.25)),
                    egui::StrokeKind::Middle,
                );
                // Not white: the Light theme's canvas is white too.
                painter.rect_stroke(
                    rr,
                    egui::CornerRadius::same(14),
                    egui::Stroke::new(2.5_f32, pal.accent),
                    egui::StrokeKind::Middle,
                );
            }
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
            painter.line_segment([p0, mouse], egui::Stroke::new(2.0_f32, pal.accent));
            painter.circle_filled(p0, 4.0, pal.accent);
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
            let (ar, ag, ab) = node.accent.rgb();
            let accent = egui::Color32::from_rgb(ar, ag, ab);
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
                && (!overview || (!node.inputs.is_empty() && !tiny) || in_target || this_card);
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
                    painter.circle_stroke(in_c, in_r + 4.0, egui::Stroke::new(2.0_f32, pal.accent));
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
        if port_hot {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }

    /// Nodes that are running, waiting for a person or failed but out of view: one chip on
    /// each edge of the canvas they lie beyond, with counts; a click brings the first into
    /// view. Only a waiting node used to be announced (in the status bar).
    pub(crate) fn render_offscreen_marks(&mut self, ctx: &egui::Context) {
        let Some(cr) = self.central_rect else {
            return;
        };
        if self.modal_open() {
            return;
        }
        let lang = self.config.lang;
        let view = egui::Rect::from_min_max(egui::pos2(cr[0], cr[1]), egui::pos2(cr[2], cr[3]));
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
            let rect = egui::Rect::from_min_max(egui::pos2(r[0], r[1]), egui::pos2(r[2], r[3]));
            if view.intersects(rect) {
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

    /// Zoom controls on the canvas's bottom-left corner: they lived only in the menu's
    /// "view" section, below the fold.
    pub(crate) fn render_zoom_bar(&mut self, ctx: &egui::Context) {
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
                            if ui
                                .add(
                                    egui::Button::new(egui::RichText::new(pct).monospace())
                                        .frame(false)
                                        .min_size(egui::vec2(44.0, 0.0)),
                                )
                                .on_hover_text(t(lang, "100%로 · Ctrl+0"))
                                .clicked()
                            {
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
        let pal = palette(self.config.theme);
        // ── Minimap (bottom-right): all nodes + current view ──
        // Foreground (above the cards) would also put it above dialogs: hide it while one is open.
        let has_content =
            !self.nodes.is_empty() || !self.notes.is_empty() || !self.groups.is_empty();
        if self.show_minimap
            && has_content
            && !self.modal_open()
            && let Some(cr) = self.central_rect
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
            // Each node's state on the map: waiting, running, failed, selected.
            let states: Vec<Option<Color32>> = self
                .nodes
                .iter()
                .map(|n| {
                    if self.approvals.contains_key(&n.id) {
                        Some(WAIT_AMBER)
                    } else if self.pending.contains_key(&n.id) {
                        Some(RUN_BLUE)
                    } else if outcome(self.config.lang, &n.output) == Outcome::Error {
                        Some(crate::theme::err_ink())
                    } else if self.selected.contains(&n.id) {
                        Some(pal.accent)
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
                .fixed_pos(egui::pos2(cr[2] - 10.0, cr[3] - 10.0))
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
                                egui::Stroke::new(2.0_f32, pal.accent),
                                egui::StrokeKind::Middle,
                            );
                            // The bounds include the view rect, so moving the view rescales the map.
                            // A drag keeps the mapping from its first frame; mapping through the
                            // live one made the view run away while the pointer stood still.
                            let map_key = Id::unique("minimap-drag-map");
                            let live = [bx0, by0, sc, ox, oy];
                            if resp.drag_started() {
                                ui.data_mut(|d| d.insert_temp(map_key, live));
                            }
                            let [mx0, my0, msc, mox, moy] = if resp.dragged() {
                                ui.data(|d| d.get_temp::<[f32; 5]>(map_key)).unwrap_or(live)
                            } else {
                                live
                            };
                            if (resp.clicked() || resp.dragged())
                                && let Some(mpos) = resp.interact_pointer_pos()
                            {
                                let px = mx0 + (mpos.x - mox) / msc;
                                let py = my0 + (mpos.y - moy) / msc;
                                let cx = (cr[0] + cr[2]) / 2.0;
                                let cy = (cr[1] + cr[3]) / 2.0;
                                self.canvas[0] = cx - px * self.zoom;
                                self.canvas[1] = cy - py * self.zoom;
                                self.mark_dirty();
                            }
                        });
                });
        }
    }

    pub(crate) fn render_result_tab(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        let pal = palette(self.config.theme);
        // ── Results open tab (right edge when closed) ──
        if !self.results_open && !self.modal_open() {
            egui::Area::new(Id::unique("results-tab"))
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::RIGHT_CENTER, egui::vec2(-4.0, 0.0))
                .show(ctx, |ui| {
                    if theme_button(ui, t(lang, "◀ 결과"), pal.accent)
                        .on_hover_text(t(lang, "결과 패널 열기 (Ctrl+R)"))
                        .clicked()
                    {
                        self.results_open = true;
                    }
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
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("●").color(pal.accent).size(14.0));
            ui.label(section_title(t(lang, "라이브 결과")));
        });
        hud_rule(ui, pal.accent);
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
        ui.horizontal_wrapped(|ui| {
            ui.label(subtle(t(lang, "보기:")));
            ui.selectable_value(
                &mut self.results_win_mode,
                crate::state::ResultsWinMode::PerNode,
                t(lang, "노드별"),
            );
            ui.selectable_value(
                &mut self.results_win_mode,
                crate::state::ResultsWinMode::Combined,
                t(lang, "합침"),
            );
            ui.separator();
            ui.label(subtle(t(lang, "필터:")));
            ui.selectable_value(
                &mut self.results_win_filter,
                crate::state::ResultsWinFilter::All,
                t(lang, "전체"),
            );
            ui.selectable_value(
                &mut self.results_win_filter,
                crate::state::ResultsWinFilter::Running,
                t(lang, "실행 중"),
            );
            ui.selectable_value(
                &mut self.results_win_filter,
                crate::state::ResultsWinFilter::Errors,
                t(lang, "오류만"),
            );
            ui.separator();
            ui.checkbox(&mut self.results_win_follow, t(lang, "자동 스크롤"));
            ui.checkbox(&mut self.results_win_wrap, t(lang, "자동 줄바꿈"));
            ui.separator();
            ui.label(subtle(t(lang, "글자 크기")));
            ui.add(egui::Slider::new(&mut self.config.text_size, 10.0..=28.0).suffix("px"));
            ui.checkbox(&mut self.config.text_mono, t(lang, "고정폭"));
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
                        for id in ids {
                            let Some(node) = at.get(&id).and_then(|&i| self.nodes.get(i)) else {
                                continue;
                            };
                            let top = ui.cursor().min.y;
                            if let Some(h) = known.get(&id).copied()
                                && (top + h < view.min.y || top > view.max.y)
                            {
                                ui.allocate_space(egui::vec2(ui.available_width(), h));
                                heights.insert(id, h);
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
                                        _ => META_BLUE,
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
        // ── Node cards ────────────────────────────────────────
        let mut actions: Vec<(usize, NodeAction)> = Vec::new();
        // Right-click menu choices. Applied after the loop.
        let mut menu_picks: Vec<(usize, NodeMenuPick)> = Vec::new();
        // Collect in-card scroll-area screen rects: (node id, [x0, y0, x1, y1]).
        // Moved into self.scroll_zones at frame end (for wheel-zoom checks).
        let mut scroll_rects: Vec<(usize, [f32; 4])> = Vec::new();
        // Multi-select move: (dragged card, its position before, its step) in canvas coords.
        // The others follow after the loop.
        let mut group_move: Option<(usize, [f32; 2], [f32; 2])> = None;
        // Card ids dropped this frame. Declumped after the loop.
        let mut released: Vec<usize> = Vec::new();
        // Changed size only: the snap on release is for cards that moved.
        let mut resized: Vec<usize> = Vec::new();
        // Gesture-start / focus-entered flag. One snapshot is taken after the loop.
        let mut need_undo = false;
        let (mut text_armed, mut text_typed) = (false, false);
        // Per-item commit actions. Applied after the snapshot.
        let mut late_bits: Vec<LateBit> = Vec::new();
        let mut status_msg: Option<String> = None;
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
                    if node.size.is_none() {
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
                        let info = NodeMenuInfo::of(node, busy, &self.selected);
                        let (input, tile) = overview_tile(
                            tiles,
                            node,
                            est,
                            selected,
                            busy,
                            self.approvals.contains_key(&node_id),
                            self.central_rect,
                            cards_interactable,
                            pal,
                            lang,
                        );
                        // The same menu as the full card.
                        if self.linking.is_none() && !self.right_click_spent {
                            if tile.secondary_clicked() && !selected {
                                self.selected.clear();
                                self.selected.insert(node_id);
                            }
                            tile.context_menu(|ui| {
                                if let Some(p) = node_menu_ui(ui, info, lang) {
                                    menu_picks.push((node_id, p));
                                }
                            });
                        }
                        if let Some(r) = input {
                            match r {
                                TileInput::Select(add) => {
                                    // In link mode a tile is the only target at this zoom.
                                    if let Some(src) = self.linking.filter(|s| *s != node_id) {
                                        actions.push((node_id, NodeAction::LinkFrom(src)));
                                    } else {
                                        if !add {
                                            self.selected.clear();
                                        }
                                        self.selected.insert(node_id);
                                    }
                                }
                                TileInput::Open => actions.push((node_id, NodeAction::ZoomTo)),
                                TileInput::DragStart(add) => {
                                    need_undo = true;
                                    if !self.selected.contains(&node_id) {
                                        if !add {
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
            let (ar, ag, ab) = self.nodes[index].accent.rgb();
            let accent = Color32::from_rgb(ar, ag, ab);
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
                    .filter_map(|id| source(id).map(|n| (n.id, n.title.clone())))
                    .collect()
            };
            let peer_preview: HashMap<usize, String> = self.nodes[index]
                .inputs
                .iter()
                .filter_map(|id| source(id).map(|n| (n.id, n.output.chars().take(150).collect())))
                .collect();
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
                        frame = frame.stroke(egui::Stroke::new(2.5_f32, RUN_BLUE));
                    } else if outcome(lang, &node.output) == Outcome::Error {
                        frame = frame.stroke(egui::Stroke::new(2.0_f32, crate::theme::err_ink()));
                    }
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
                        // Card width grows/shrinks with wheel zoom and the width scale.
                        // No upper bound.
                        // Only a minimum so it never drops to 0 or below.
                        let card_w = (300.0 * node.width_scale.max(0.05) * zoom).max(4.0);
                        let h_scale = node.height_scale.max(0.3);
                        ui.set_min_width(card_w - 20.0);
                        ui.set_max_width(card_w);
                        // Scale text and spacing with zoom: the card truly looks bigger.
                        // Clamp the range so text doesn't explode at extreme zoom.
                        let z_ui = zoom.clamp(crate::node::LAYOUT_ZOOM_FLOOR, 2.5);
                        {
                            let style = ui.style_mut();
                            for font in style.text_styles.values_mut() {
                                font.size *= z_ui;
                            }
                            style.spacing.item_spacing *= z_ui;
                            style.spacing.button_padding *= z_ui;
                            style.spacing.indent *= z_ui;
                            style.spacing.interact_size *= z_ui;
                        }

                        // Title bar: the whole bar is a drag handle.
                        // Title input etc. are drawn later, so they take priority.
                        // Without click_and_drag, clicks and double-clicks never register
                        // (selection, title editing, and link completion would all die).
                        let (bar_rect, bar) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), (32.0 * z_ui).max(20.0)),
                            Sense::click_and_drag(),
                        );
                        // Light up blue on hover to show it can be grabbed.
                        // Must be drawn before the contents so it doesn't cover the text.
                        let bar_hot = bar.hovered() || bar.dragged();
                        let (bar_fill, title_ink) = title_bar_colors(
                            card_bg,
                            card_ink,
                            palette(self.config.theme).soft,
                            bar_hot,
                            node.enabled,
                        );
                        if bar_hot {
                            ui.painter().rect_filled(
                                bar_rect,
                                egui::CornerRadius::same(6),
                                bar_fill,
                            );
                        }
                        // Three dots mark the handle instead of a glyph missing from the font
                        let grip = bar_rect.left_center();
                        for dy in [-5.0_f32, 0.0, 5.0] {
                            ui.painter().circle_filled(
                                egui::Pos2::new(grip.x + 8.0, grip.y + dy * z_ui),
                                1.8 * z_ui,
                                accent,
                            );
                        }
                        {
                            let mut row = ui.new_child(egui::UiBuilder::new().max_rect(bar_rect));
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
                                    card_bg.map_or_else(|| legible(INK_SUB), |bg| reads_on(INK_SUB, bg))
                                } else {
                                    match outcome(lang, &node.output) {
                                        Outcome::Error => crate::theme::err_ink(),
                                        Outcome::NotRun(_) => WAIT_AMBER,
                                        _ => done_color(accent),
                                    }
                                };
                                // Folded, the body's spinner is hidden: it moves up here.
                                if running && node.title_only {
                                    ui.spinner();
                                } else {
                                    ui.label(egui::RichText::new(dot).color(dot_color).strong());
                                }
                                // Title: normally a label (edit via bar double-click), dimmed when OFF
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
                                        + if roomy_bar { 86.0 } else { 0.0 }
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
                                    ui.label(
                                        egui::RichText::new("●")
                                            .color(crate::theme::warn_ink(ui))
                                            .strong(),
                                    )
                                    .on_hover_text(t(lang, "저장되지 않은 변경 있음"));
                                }
                                // A narrow card keeps only the fold button in its bar: the rest
                                // ran past the border (double-click still edits the title).
                                let roomy = card_w >= 250.0 * z_ui;
                                // Folded and running: the time so far, where the run count was.
                                let folded_job = self
                                    .pending
                                    .get(&node_id)
                                    .filter(|_| node.title_only && !waiting);
                                if roomy || folded_job.is_some() {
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
                                        .color(RUN_BLUE)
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
                                // Title edit button (same action as bar double-click)
                                if roomy
                                    && ui
                                        .small_button(t(lang, "편집"))
                                        .on_hover_text(t(lang, "제목을 편집합니다"))
                                        .clicked()
                                {
                                    need_undo = true;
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
                        // Right click on the title bar or the card's background: node menu.
                        // A card outside the selection becomes the selection first.
                        if menu_on {
                            for resp in [Some(&bar), body.as_ref()].into_iter().flatten() {
                                if resp.secondary_clicked() && !self.selected.contains(&node_id) {
                                    self.selected.clear();
                                    self.selected.insert(node_id);
                                }
                                resp.context_menu(|ui| {
                                    if let Some(p) = node_menu_ui(ui, menu_info, lang) {
                                        menu_picks.push((node_id, p));
                                    }
                                });
                            }
                        }
                        // Bar double-click edits the title (doesn't conflict with drag)
                        if bar.double_clicked() && self.linking.is_none() {
                            need_undo = true;
                            self.editing_title = Some(node_id);
                            self.title_focus_pending = true;
                        }
                        if bar.dragged() {
                            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                            let d = bar.drag_delta();
                            let size = node.last_rect.map(|r| [r[2] - r[0], r[3] - r[1]]);

                            let pre = node.pos;
                            // Accumulates the pointer movement on the unsnapped position and snaps
                            // from that each frame. Adding this frame's movement to the already
                            // snapped position pulled the card back every frame (it stuck to edges).
                            let free_key = egui::Id::unique(("card-drag-free", node_id));
                            let mut free = if bar.drag_started() {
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
                            if self.selected.contains(&node_id) && self.selected.len() > 1 {
                                let step = [node.pos[0] - pre[0], node.pos[1] - pre[1]];
                                group_move = Some((node_id, pre, step));
                            }
                            self.status = t(lang, "'{}' 이동 중…").replace("{}", &node.title);
                        } else if bar.hovered() {
                            ctx.set_cursor_icon(egui::CursorIcon::Grab);
                        }
                        if bar.drag_started() {
                            // Gesture-start snapshot: taken once after the loop.
                            need_undo = true;
                            // If the grabbed card is outside the selection, move the selection here.
                            if self.linking.is_none() && !self.selected.contains(&node_id) {
                                let shift = ctx.input(|i| i.modifiers.shift);
                                if !shift {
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
                            actions.push((node_id, NodeAction::Front));
                        }
                        // No grid snap at drop: if the card jumped the moment you let go,
                        // interaction would feel stiff.
                        // Magnetic snap during drag already handles alignment.
                        if bar.drag_stopped() {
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
                                if !self.selected.remove(&node_id) {
                                    self.selected.insert(node_id);
                                }
                            } else if self.selected.len() != 1 || !self.selected.contains(&node_id)
                            {
                                self.selected.clear();
                                self.selected.insert(node_id);
                            }
                        }
                        // Link mode: clicking this title bar makes it the link target.
                        if self.linking.is_some() && bar.clicked()
                            && let Some(src) = self.linking {
                                if src == node_id {
                                    actions.push((node_id, NodeAction::DisarmLink));
                                } else {
                                    actions.push((node_id, NodeAction::LinkFrom(src)));
                                }
                            }
                        // While a link is armed, show a prominent connect button.
                        // Same action as a title-bar click, so pressing anywhere connects.
                        if self.linking.is_some_and(|s| s != node_id)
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
                                actions.push((node_id, NodeAction::LinkFrom(src)));
                            }
                        // Representative-image thumbnail (also shown in title-only mode)
                        if let Some(path) = node.image_path.clone() {
                            match self.node_textures.load(ctx, node_id, &path) {
                                NodeImage::Ready(tex) => {
                                    // Cap the height so tall portrait images don't take over the card.
                                    ui.add(
                                        egui::Image::new(&tex)
                                            .max_width(card_w - 20.0)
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
                        if node.title_only && self.approvals.contains_key(&node_id) {
                            if let Some((_, _, paths)) = self.approvals.get(&node_id) {
                                for path in paths {
                                    ui.label(
                                        t(lang, "저장 위치: {path}")
                                            .replace("{path}", &path.display().to_string()),
                                    );
                                }
                            }
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    egui::RichText::new(t(lang, "승인 대기 중"))
                                        .color(warn_ink(ui))
                                        .strong(),
                                );
                                if ui.small_button(t(lang, "승인")).clicked() {
                                    actions.push((node_id, NodeAction::Decide(true)));
                                }
                                if ui.small_button(t(lang, "거절")).clicked() {
                                    actions.push((node_id, NodeAction::Decide(false)));
                                }
                            });
                            if auto_approve_line(ui, lang, auto_left) {
                                actions.push((node_id, NodeAction::PauseAuto));
                            }
                        }
                        if !node.title_only {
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
                                .zip(ui.data(|d| d.get_temp::<Option<egui::Rect>>(memo_bar)).flatten())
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
                                        &node.memo_style,
                                        font,
                                        card_w - 20.0,
                                        memo_field,
                                        t(lang, "나만 보는 메모 (모델에 보내지 않음)"),
                                    );
                                    if memo_wanted || held_on_bar {
                                        resp.request_focus();
                                        self.memo_focus = None;
                                    }
                                    // Only the scroll bar's strip at the box's right edge: the
                                    // whole box matched presses on the text too.
                                    let strip = overflow.map(|r| {
                                        let s = &ui.spacing().scroll;
                                        let w = s.bar_width + s.bar_inner_margin + s.bar_outer_margin;
                                        egui::Rect::from_min_max(
                                            egui::pos2(r.right() - w, r.top()),
                                            egui::pos2(r.right() + w, r.bottom()),
                                        )
                                    });
                                    ui.data_mut(|d| d.insert_temp(memo_bar, strip));
                                    if resp.gained_focus() {
                                        text_armed = true;
                                    }
                                    if resp.changed() {
                                        text_typed = true;
                                        self.touched.insert(node_id);
                                        self.dirty = true;
                                    }
                                    // Only an overflowing box keeps the wheel from zooming.
                                    if let Some(r) = overflow {
                                        scroll_rects
                                            .push((node_id, [r.min.x, r.min.y, r.max.x, r.max.y]));
                                    }
                                } else {
                                    let note = memo_note(
                                        ui,
                                        &node.memo,
                                        &node.memo_style,
                                        font,
                                        card_w - 20.0,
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
                            if node.mode.takes_files() && (data_mode || !node.attachments.is_empty())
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
                                    Color32::from_rgb(148, 163, 184)
                                };
                                // White or ink, whichever reads on the fill (white on Arctic's
                                // accent and on the OFF grey was about 2:1).
                                let toggle = egui::Button::new(
                                    egui::RichText::new(toggle_text)
                                        .color(crate::theme::on_fill(toggle_fill))
                                        .strong(),
                                )
                                .fill(toggle_fill);
                                if ui.add(toggle).clicked() {
                                    late_bits.push(LateBit::ToggleEnabled(node_id));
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
                            // Per-node mode (22 kinds)
                            // Mode and agent steps are saved settings: without this they were lost on exit.
                            if crate::inspector::mode_fields(
                                ui,
                                lang,
                                node,
                                ("node-mode", node_id),
                                |ui, combo| {
                                    ui.horizontal(|ui| {
                                        ui.label(t(lang, "모드:"));
                                        combo(ui);
                                    });
                                },
                            ) {
                                self.dirty = true;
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
                                let shown = capped_text_box(
                                    ui,
                                    ("approval-draft-scroll", node_id),
                                    8,
                                    node_id,
                                    &mut scroll_rects,
                                    |ui| {
                                        // What a held node would run is shown, not edited.
                                        let text: &mut dyn egui::TextBuffer = if held {
                                            &mut draft.as_str()
                                        } else {
                                            draft
                                        };
                                        ui.add(
                                            egui::TextEdit::multiline(text)
                                                .id(Id::unique(("approval-draft", node_id)))
                                                .desired_rows(4)
                                                .desired_width(card_w - 28.0),
                                        )
                                    },
                                );
                                // Text being edited is not approved half-written.
                                if shown.changed() && auto_left.is_some() {
                                    actions.push((node_id, NodeAction::PauseAuto));
                                }
                                shown.on_hover_text(t(
                                    lang,
                                    if held {
                                        "승인하면 이 노드가 실행되고, 거절하면 뒤 노드는 실행되지 않습니다"
                                    } else {
                                        "고친 글이 다음 노드로 갑니다"
                                    },
                                ));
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
                                        actions.push((node_id, NodeAction::Decide(true)));
                                    }
                                    if ui
                                        .button(t(lang, "거절"))
                                        .on_hover_text(t(lang, "거절하면 뒤 노드는 실행되지 않습니다"))
                                        .clicked()
                                    {
                                        actions.push((node_id, NodeAction::Decide(false)));
                                    }
                                });
                                if auto_approve_line(ui, lang, auto_left) {
                                    actions.push((node_id, NodeAction::PauseAuto));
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
                            let prompt_rows = (4.0 * h_scale).max(1.0).round() as usize;
                            // A bare multiline TextEdit grows with its text, so a long prompt had
                            // nothing to scroll: the wheel neither scrolled it nor zoomed (blocked
                            // by the scroll zone). Cap it at the visible rows inside a ScrollArea.
                            let row_h = ui.text_style_height(&egui::TextStyle::Body);
                            let prompt_scroll = egui::ScrollArea::vertical()
                                .id_salt(("card-prompt-scroll", node_id))
                                .max_height(prompt_rows as f32 * row_h + 8.0)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::multiline(&mut node.prompt)
                                            .id(Id::unique(("card-prompt", node_id)))
                                            .hint_text(t(lang, node.mode.prompt_hint_key()))
                                            .desired_rows(prompt_rows)
                                            .desired_width(card_w - 20.0),
                                    )
                                });
                            let prompt_resp = prompt_scroll.inner;
                            {
                                // Only register a scroll zone when content overflows.
                                // Wheel over short text goes to zoom.
                                let pr = prompt_scroll.inner_rect;
                                if text_overflows(ui, &node.prompt, card_w - 28.0, prompt_rows) {
                                    scroll_rects
                                        .push((node_id, [pr.min.x, pr.min.y, pr.max.x, pr.max.y]));
                                }
                            }
                            if prompt_resp.gained_focus() {
                                text_armed = true;
                            }
                            if prompt_resp.changed() {
                                text_typed = true;
                                self.touched.insert(node_id);
                                self.dirty = true;
                            }
                            // Hover explains why running is unavailable (shared by top/bottom run buttons).
                            let run_hint = if !node.enabled {
                                t(lang, "OFF 상태입니다. 켜야 실행됩니다")
                            } else if waiting {
                                t(lang, "승인 대기 중")
                            } else if busy {
                                t(lang, "실행 중입니다")
                            } else {
                                t(lang, "이 노드만 실행합니다")
                            };
                            // Run button right under the prompt: no need to scroll down.
                            ui.horizontal(|ui| {
                                let quick = ui.add_enabled(
                                    node.enabled && !busy,
                                    egui::Button::new(
                                        egui::RichText::new(t(lang, "▶ 실행"))
                                            .color(on_fill(pal.accent))
                                            .strong(),
                                    )
                                    .fill(pal.accent),
                                );
                                if quick
                                    .on_hover_text(run_hint)
                                    .on_disabled_hover_text(run_hint)
                                    .clicked()
                                {
                                    actions.push((node_id, NodeAction::Run));
                                }
                                if running {
                                    ui.spinner();
                                    ui.label(subtle(t(lang, "작업 중…")));
                                }
                            });

                            // Input links: only linked ones show; additions are picked from the list.
                            // The card won't flood with checkboxes even with many nodes.
                            ui.horizontal(|ui| {
                                ui.label(t(lang, "입력 ←"));
                                ui.label(subtle(
                                    t(lang, "연결 {n}개")
                                        .replace("{n}", &node.inputs.len().to_string()),
                                ));
                                let add_open = self.link_add_open.contains(&node_id);
                                if ui
                                    .small_button(if add_open {
                                        t(lang, "＋ 추가 닫기")
                                    } else {
                                        t(lang, "＋ 추가")
                                    })
                                    .on_hover_text(t(lang, "연결할 노드를 골라 잇습니다"))
                                    .clicked()
                                {
                                    if add_open {
                                        self.link_add_open.remove(&node_id);
                                    } else {
                                        self.link_add_open.insert(node_id);
                                    }
                                }
                                if !node.inputs.is_empty()
                                    && ui
                                        .small_button(t(lang, "전체 끊기"))
                                        .on_hover_text(t(lang, "입력 연결을 모두 끊습니다"))
                                        .clicked()
                                {
                                    actions.push((node_id, NodeAction::UnlinkAll));
                                }
                            });
                            // Per linked source: × unlink + title + output preview.
                            // Long text is trimmed to one line: never stretches the card sideways.
                            for src_id in node.inputs.clone() {
                                let src_title = peers
                                    .iter()
                                    .find_map(|(pid, title)| {
                                        (*pid == src_id).then(|| title.clone())
                                    })
                                    .unwrap_or_else(|| format!("#{src_id}"));
                                ui.horizontal(|ui| {
                                    if ui
                                        .small_button(t(lang, "× 끊기"))
                                        .on_hover_text(
                                            t(lang, "'{title}' 연결을 끊습니다.")
                                                .replace("{title}", &src_title),
                                        )
                                        .clicked()
                                    {
                                        actions.push((node_id, NodeAction::Unlink(src_id)));
                                    }
                                    ui.add(
                                        egui::Label::new(subtle(format!(
                                            "← {}",
                                            short_title(&src_title)
                                        )))
                                        .truncate(),
                                    );
                                    if let Some(prev) = peer_preview.get(&src_id) {
                                        let first = prev.lines().next().unwrap_or("").trim();
                                        if !first.is_empty() {
                                            ui.add(
                                                egui::Label::new(subtle(format!(
                                                    "→ {}",
                                                    short_title(first)
                                                )))
                                                .truncate(),
                                            );
                                        }
                                    }
                                });
                            }
                            // ＋ add list: only not-yet-linked nodes appear as buttons.
                            // Only register a scroll zone when it overflows.
                            if self.link_add_open.contains(&node_id) {
                                // A canvas of thousands: narrowed by title, and only the first
                                // LINK_ADD_SHOWN matches are buttons (4,999 were drawn).
                                let query = self.link_add_query.entry(node_id).or_default();
                                if peers.len() > LINK_ADD_SEARCH_FROM {
                                    ui.add(
                                        egui::TextEdit::singleline(query)
                                            .hint_text(t(lang, "제목으로 찾기"))
                                            .desired_width(f32::INFINITY),
                                    );
                                }
                                let wanted = query.trim().to_lowercase();
                                let add_list = egui::ScrollArea::vertical()
                                    .max_height(120.0 * z_ui)
                                    .id_salt(("link-add", node_id))
                                    .show(ui, |ui| {
                                        let mut added: Option<usize> = None;
                                        let mut shown = 0usize;
                                        let mut more = 0usize;
                                        for (pid, title) in &peers {
                                            if *pid == node_id || node.inputs.contains(pid) {
                                                continue;
                                            }
                                            if !wanted.is_empty()
                                                && !title.to_lowercase().contains(&wanted)
                                            {
                                                continue;
                                            }
                                            if shown >= LINK_ADD_SHOWN {
                                                more += 1;
                                                continue;
                                            }
                                            shown += 1;
                                            if ui
                                                .small_button(format!("＋ {}", short_title(title)))
                                                .on_hover_text(title)
                                                .clicked()
                                            {
                                                added = Some(*pid);
                                            }
                                        }
                                        if more > 0 {
                                            ui.label(subtle(
                                                t(lang, "{n}개 더 있습니다. 제목으로 찾아 좁히세요.")
                                                    .replace("{n}", &more.to_string()),
                                            ));
                                        }
                                        if shown == 0 && !wanted.is_empty() {
                                            ui.label(subtle(t(lang, "맞는 노드가 없습니다")));
                                        } else if peers.iter().all(|(pid, _)| {
                                            *pid == node_id || node.inputs.contains(pid)
                                        }) {
                                            ui.label(subtle(t(lang, "더 이을 노드가 없습니다")));
                                        }
                                        if let Some(pid) = added {
                                            let mut want = node.inputs.clone();
                                            want.push(pid);
                                            actions.push((node_id, NodeAction::SetInputs(want)));
                                        }
                                    });
                                if add_list.content_size.y > add_list.inner_rect.height() + 1.0 {
                                    let lr = add_list.inner_rect;
                                    scroll_rects
                                        .push((node_id, [lr.min.x, lr.min.y, lr.max.x, lr.max.y]));
                                }
                            }
                            // Representative image pick/clear
                            ui.horizontal(|ui| {
                                ui.label(t(lang, "이미지:"));
                                if ui.button(t(lang, "이미지 선택")).clicked() {
                                    self.file_dialogs.ask(FileFor::CardImage(node_id), lang);
                                }
                                if node.image_path.is_some()
                                    && ui.button(t(lang, "이미지 지우기")).clicked()
                                {
                                    late_bits.push(LateBit::ClearImage(node_id));
                                }
                            });

                            // Detail options (fold/unfold)
                            egui::CollapsingHeader::new(t(lang, "세부 옵션"))
                                .id_salt(("node-opts", node_id))
                                .show(ui, |ui| {
                                    // Files the model analyzes along with the prompt (or the
                                    // data analysis computes on).
                                    if node.mode.takes_files() {
                                        ui.horizontal(|ui| {
                                            ui.label(t(lang, "첨부 파일:"));
                                            if ui
                                                .button(t(lang, "파일 추가"))
                                                .on_hover_text(t(
                                                    lang,
                                                    "실행할 때 AI에게 함께 보내 분석하게 합니다. 글·CSV·코드·docx·xlsx·pptx·hwpx·이미지(최대 10개), PDF는 Claude·Gemini",
                                                ))
                                                .clicked()
                                            {
                                                self.file_dialogs
                                                    .ask(FileFor::AttachFiles(node_id), lang);
                                            }
                                        });
                                        for (i, path) in node.attachments.iter().enumerate() {
                                            ui.horizontal(|ui| {
                                                if ui
                                                    .small_button("×")
                                                    .on_hover_text(t(lang, "첨부 빼기"))
                                                    .clicked()
                                                {
                                                    late_bits.push(LateBit::RemoveFile(node_id, i));
                                                }
                                                ui.add(
                                                    egui::Label::new(crate::attach::file_name(path))
                                                        .truncate(),
                                                )
                                                .on_hover_text(path);
                                            });
                                        }
                                    }
                                    // Memo: a note for people, shown on the card. Never sent
                                    // to the model.
                                    ui.horizontal(|ui| {
                                        ui.label(t(lang, "메모:"));
                                        if ui
                                            .small_button("Aa")
                                            .on_hover_text(t(lang, "글자 서식"))
                                            .clicked()
                                        {
                                            self.memo_format =
                                                Some(crate::memofont::MemoTarget::Card(node_id));
                                        }
                                    });
                                    let memo_resp = capped_text_box(
                                        ui,
                                        ("card-memo-scroll", node_id),
                                        6,
                                        node_id,
                                        &mut scroll_rects,
                                        |ui| {
                                            ui.add(
                                                egui::TextEdit::multiline(&mut node.memo)
                                                    .id(Id::unique(("card-memo", node_id)))
                                                    .desired_rows(2)
                                                    .desired_width(card_w - 28.0)
                                                    .hint_text(t(
                                                        lang,
                                                        "나만 보는 메모 (모델에 보내지 않음)",
                                                    )),
                                            )
                                        },
                                    );
                                    if memo_resp.gained_focus() {
                                        text_armed = true;
                                    }
                                    if memo_resp.changed() {
                                        text_typed = true;
                                        self.touched.insert(node_id);
                                        self.dirty = true;
                                    }
                                    // Look: accent color, corners, card background
                                    if crate::inspector::look_fields(ui, lang, node, accent, node_id) {
                                        self.dirty = true;
                                    }
                                    // Temperature: single-slider control. The value shows right on the slider.
                                    ui.horizontal(|ui| {
                                        ui.label(t(lang, "온도:"));
                                        let mut tmp = node.temperature.unwrap_or(1.0);
                                        let temp_slider =
                                            ui.add(egui::Slider::new(&mut tmp, 0.0..=2.0));
                                        if temp_slider.drag_started() {
                                            need_undo = true;
                                        }
                                        if temp_slider.changed() {
                                            node.temperature = Some(tmp.clamp(0.0, 2.0));
                                            self.dirty = true;
                                        }
                                        if ui.button(t(lang, "기본값")).clicked() {
                                            late_bits.push(LateBit::ResetTemp(node_id));
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label(t(lang, "최대 토큰:"));
                                        let mut mt = node.max_tokens.unwrap_or(0);
                                        let tokens_drag = ui.add(
                                            egui::DragValue::new(&mut mt).range(0.0..=32768.0),
                                        );
                                        if tokens_drag.drag_started() {
                                            need_undo = true;
                                        }
                                        if tokens_drag.changed() {
                                            node.max_tokens = if mt == 0 { None } else { Some(mt) };
                                            self.dirty = true;
                                        }
                                        if ui.button(t(lang, "기본값")).clicked() {
                                            late_bits.push(LateBit::ResetTokens(node_id));
                                        }
                                    });
                                    ui.label(subtle(t(lang, "0이면 기본값 사용")));
                                    ui.horizontal(|ui| {
                                        ui.label(t(lang, "입력 범위:"));
                                        egui::ComboBox::from_id_salt(("node-scope", node_id))
                                            .selected_text(node.input_scope.label(lang))
                                            .show_ui(ui, |ui| {
                                                for scope in [InputScope::All, InputScope::Direct] {
                                                    if ui
                                                        .selectable_value(
                                                            &mut node.input_scope,
                                                            scope,
                                                            scope.label(lang),
                                                        )
                                                        .changed()
                                                    {
                                                        need_undo = true;
                                                        self.dirty = true;
                                                    }
                                                }
                                            })
                                            .response
                                            .on_hover_text(t(
                                                lang,
                                                "이 노드가 받을 앞 노드 출력: 모든 앞 노드는 긴 체인의 첫 글까지 따라옵니다",
                                            ));
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label(t(lang, "AI:"));
                                        if provider_combo(
                                            ui,
                                            lang,
                                            ("card-provider", node_id),
                                            &mut node.provider,
                                            self.config.provider,
                                        ) {
                                            need_undo = true;
                                            self.touched.insert(node_id);
                                            self.dirty = true;
                                        }
                                    });
                                    let model_hint = self.config.model_for(
                                        node.provider.unwrap_or(self.config.provider),
                                    );
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(t(lang, "모델:"));
                                        let mut m = node.model.clone().unwrap_or_default();
                                        let model_resp = ui.add(
                                            egui::TextEdit::singleline(&mut m)
                                                .id(Id::unique(("card-model", node_id)))
                                                .desired_width((card_w - 190.0 * z_ui).max(60.0 * z_ui))
                                                .hint_text(model_hint),
                                        );
                                        if model_resp.gained_focus() {
                                            text_armed = true;
                                        }
                                        if model_resp.changed() {
                                            text_typed = true;
                                            let trimmed = m.trim().to_string();
                                            node.model = if trimmed.is_empty() {
                                                None
                                            } else {
                                                Some(trimmed)
                                            };
                                            self.touched.insert(node_id);
                                            self.dirty = true;
                                        }
                                        // Recently used model history: pick one to apply it directly.
                                        let history = self.model_history.clone();
                                        if !history.is_empty() {
                                            egui::ComboBox::from_id_salt((
                                                "node-model-hist",
                                                node_id,
                                            ))
                                            .selected_text(t(lang, "기록"))
                                            .show_ui(
                                                ui,
                                                |ui| {
                                                    for h in &history {
                                                        if ui.selectable_label(false, h).clicked() {
                                                            node.model = Some(h.clone());
                                                            self.touched.insert(node_id);
                                                            self.dirty = true;
                                                        }
                                                    }
                                                },
                                            );
                                        }
                                        if ui.button(t(lang, "기본값")).clicked() {
                                            late_bits.push(LateBit::ResetModel(node_id));
                                        }
                                    });
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(t(lang, "스킬:"));
                                        let mut drop: Option<usize> = None;
                                        for (i, name) in node.skills.iter().enumerate() {
                                            if ui
                                                .small_button(format!("{name} ×"))
                                                .on_hover_text(t(lang, "누르면 이 노드에서 뺍니다"))
                                                .clicked()
                                            {
                                                drop = Some(i);
                                            }
                                        }
                                        if let Some(i) = drop {
                                            node.skills.remove(i);
                                            need_undo = true;
                                            self.touched.insert(node_id);
                                            self.dirty = true;
                                        }
                                        let choices: Vec<String> = self
                                            .skills
                                            .iter()
                                            .chain(self.mcp_skills.iter())
                                            .filter(|s| s.usable_in_node())
                                            .filter(|s| crate::skills::is_approved(&self.config.skill_approvals, s))
                                            .filter(|s| !node.skills.contains(&s.name))
                                            .map(|s| s.name.clone())
                                            .collect();
                                        if !choices.is_empty() {
                                            egui::ComboBox::from_id_salt(("node-skill-add", node_id))
                                                .selected_text(t(lang, "+ 스킬"))
                                                .show_ui(ui, |ui| {
                                                    for c in &choices {
                                                        if ui.selectable_label(false, c).clicked() {
                                                            node.skills.push(c.clone());
                                                            need_undo = true;
                                                            self.touched.insert(node_id);
                                                            self.dirty = true;
                                                        }
                                                    }
                                                });
                                        } else if node.skills.is_empty() {
                                            ui.label(subtle(t(lang, "설정 → MCP 연결 → 스킬에서 승인하세요")));
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label(t(lang, "Claude 샌드박스 스킬:"));
                                        let width = (card_w - 200.0 * z_ui).max(60.0 * z_ui);
                                        let resp = crate::inspector::hosted_skills_field(
                                            ui,
                                            lang,
                                            &mut node.hosted_skills,
                                            Id::unique(("card-hosted", node_id)),
                                            width,
                                        );
                                        if resp.gained_focus() {
                                            text_armed = true;
                                        }
                                        if resp.changed() {
                                            text_typed = true;
                                            self.touched.insert(node_id);
                                            self.dirty = true;
                                        }
                                    });
                                    if ui
                                        .checkbox(&mut node.see_images, t(lang, "이미지도 보내기 (비전)"))
                                        .on_hover_text(t(
                                            lang,
                                            "카드 이미지와 연결된 노드의 이미지를 함께 보냅니다 (최대 4장·5MB) — Claude·Gemini·deepseek-flash",
                                        ))
                                        .changed()
                                    {
                                        need_undo = true;
                                        self.touched.insert(node_id);
                                        self.dirty = true;
                                    }
                                    ui.horizontal(|ui| {
                                        ui.label(t(lang, "추론 깊이:"));
                                        if crate::inspector::effort_combo(
                                            ui,
                                            lang,
                                            &mut node.effort,
                                            ("node-effort", node_id),
                                        ) {
                                            need_undo = true;
                                            self.touched.insert(node_id);
                                            self.dirty = true;
                                        }
                                    });
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(t(lang, "어시스턴트 말투·역할 지시 (선택):"));
                                        if !self.config.presets.is_empty() {
                                            egui::ComboBox::from_id_salt(("node-preset", node_id))
                                                .selected_text(t(lang, "내 프리셋"))
                                                .show_ui(ui, |ui| {
                                                    for (i, p) in self.config.presets.iter().enumerate() {
                                                        if ui
                                                            .selectable_label(false, &p.name)
                                                            .on_hover_text(&p.system)
                                                            .clicked()
                                                        {
                                                            late_bits.push(LateBit::ApplyPreset(node_id, i));
                                                        }
                                                    }
                                                });
                                        }
                                        if ui
                                            .add_enabled(
                                                !node.system.trim().is_empty(),
                                                egui::Button::new(t(lang, "프리셋으로 저장")).small(),
                                            )
                                            .on_hover_text(t(lang, "이 지시를 노드 제목으로 저장해 다른 노드에 씁니다"))
                                            .clicked()
                                        {
                                            late_bits.push(LateBit::SavePreset(node_id));
                                        }
                                    });
                                    let system_resp = capped_text_box(
                                        ui,
                                        ("card-system-scroll", node_id),
                                        6,
                                        node_id,
                                        &mut scroll_rects,
                                        |ui| {
                                            ui.add(
                                                egui::TextEdit::multiline(&mut node.system)
                                                    .id(Id::unique(("card-system", node_id)))
                                                    .desired_rows(2)
                                                    .desired_width(card_w - 28.0)
                                                    .hint_text(t(
                                                        lang,
                                                        "예: 너는 친절한 한국어 튜터야.",
                                                    )),
                                            )
                                        },
                                    );
                                    if system_resp.gained_focus() {
                                        text_armed = true;
                                    }
                                    if system_resp.changed() {
                                        text_typed = true;
                                        self.touched.insert(node_id);
                                        self.dirty = true;
                                    }
                                });

                            // Context blocks (MCP tool results etc.)
                            let mut remove_ctx: Vec<usize> = Vec::new();
                            for (ci, block) in node.context.iter().enumerate() {
                                let key = (node_id, ci);
                                let is_open = self.open_ctx.contains(&key);
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::Label::new(subtle(format!(
                                            "[{}]",
                                            short_title(&block.source)
                                        )))
                                        .truncate(),
                                    );
                                    ui.label(subtle(
                                        t(lang, "{}자")
                                            .replace("{}", &block.text.chars().count().to_string()),
                                    ));
                                    if ui
                                        .small_button(if is_open {
                                            t(lang, "닫기")
                                        } else {
                                            t(lang, "보기")
                                        })
                                        .clicked()
                                    {
                                        if is_open {
                                            self.open_ctx.remove(&key);
                                        } else {
                                            self.open_ctx.insert(key);
                                        }
                                    }
                                    if ui
                                        .small_button("×")
                                        .on_hover_text(t(lang, "이 컨텍스트를 지웁니다"))
                                        .clicked()
                                    {
                                        remove_ctx.push(ci);
                                    }
                                });
                                if self.open_ctx.contains(&key) {
                                    ui.add(
                                        egui::Label::new(subtle(share::truncate_chars(
                                            &block.text,
                                            400,
                                        )))
                                        .wrap()
                                        .selectable(true),
                                    );
                                }
                            }
                            // Removals must apply after the snapshot so undo works.
                            for ci in remove_ctx.into_iter().rev() {
                                late_bits.push(LateBit::RemoveCtx(node_id, ci));
                            }

                            ui.horizontal(|ui| {
                                // Show re-run when there is already output
                                let run_text = if node.output.is_empty() {
                                    t(lang, "▶ 실행")
                                } else {
                                    t(lang, "▶ 재실행")
                                };
                                let run = ui.add_enabled(
                                    node.enabled && !busy,
                                    egui::Button::new(
                                        egui::RichText::new(run_text)
                                            .color(on_fill(pal.accent))
                                            .strong(),
                                    )
                                    .fill(pal.accent),
                                );
                                if run
                                    .on_hover_text(run_hint)
                                    .on_disabled_hover_text(run_hint)
                                    .clicked()
                                {
                                    actions.push((node_id, NodeAction::Run));
                                }
                                if busy
                                    && ui
                                        .button(t(lang, "취소"))
                                        .on_hover_text(t(lang, "진행 중인 작업을 멈춥니다"))
                                        .clicked()
                                {
                                    actions.push((node_id, NodeAction::Cancel));
                                }
                                // Disable when MCP is disconnected and explain why.
                                let ctx_btn = ui.add_enabled(
                                    mcp_online,
                                    egui::Button::new(t(lang, "＋ 컨텍스트")),
                                );
                                if ctx_btn
                                    .on_hover_text(t(lang, "MCP 도구 결과를 붙입니다"))
                                    .on_disabled_hover_text(t(
                                        lang,
                                        "설정에서 MCP 서버를 먼저 연결하세요",
                                    ))
                                    .clicked()
                                {
                                    actions.push((node_id, NodeAction::OpenTools));
                                }
                            // The rest in one menu: nine buttons of one weight under the run
                            // button, all of them also in the right-click menu.
                            ui.menu_button("…", |ui| {
                                if ui
                                    .button(t(lang, "복제"))
                                    .on_hover_text(t(lang, "같은 설정으로 복사합니다 · Ctrl+D"))
                                    .clicked()
                                {
                                    ui.close();
                                    actions.push((node_id, NodeAction::Clone));
                                }
                                if node.mode.takes_feedback()
                                    && ui
                                        .button(t(lang, "AI 비교"))
                                        .on_hover_text(t(
                                            lang,
                                            "키가 있는 AI마다 복사해 함께 실행하고, 평가 노드가 점수를 매깁니다",
                                        ))
                                        .clicked()
                                {
                                    ui.close();
                                    actions.push((node_id, NodeAction::Compare));
                                }
                                if !node.skills.is_empty()
                                    && ui
                                        .button(t(lang, "스킬 A/B"))
                                        .on_hover_text(t(
                                            lang,
                                            "스킬 있음/없음으로 함께 실행하고 평가 노드가 점수를 매깁니다 (결과는 benchmark.json)",
                                        ))
                                        .clicked()
                                {
                                    ui.close();
                                    actions.push((node_id, NodeAction::CompareSkill));
                                }
                                if node.mode == NodeMode::Judge
                                    && !node.output.is_empty()
                                    && ui
                                        .button(t(lang, "스킬 초안"))
                                        .on_hover_text(t(
                                            lang,
                                            "우승 답과 평가 기준으로 SKILL.md 초안을 만듭니다 (승인 전에는 쓰이지 않음)",
                                        ))
                                        .clicked()
                                {
                                    ui.close();
                                    actions.push((node_id, NodeAction::DraftSkill));
                                }
                                let armed_here = self.linking == Some(node_id);
                                let link_label = if armed_here {
                                    t(lang, "연결 취소")
                                } else {
                                    t(lang, "→ 연결")
                                };
                                if ui
                                    .button(link_label)
                                    .on_hover_text(t(lang, "출력 포트에서 드래그해도 연결됩니다"))
                                    .clicked()
                                {
                                    ui.close();
                                    actions.push((
                                        node_id,
                                        if armed_here {
                                            NodeAction::DisarmLink
                                        } else {
                                            NodeAction::ArmLink
                                        },
                                    ));
                                }
                                ui.separator();
                                // Delete uses two-step confirmation (press again within 4s)
                                let armed = matches!(self.confirm_delete,
                                Some((id, at)) if id == node_id
                                    && at.elapsed() <= Duration::from_secs(4));
                                let del_text = if armed {
                                    t(lang, "삭제 확인")
                                } else {
                                    t(lang, "삭제")
                                };
                                let del_btn = if armed {
                                    egui::Button::new(
                                        egui::RichText::new(del_text)
                                            .color(on_fill(STOP_RED))
                                            .strong(),
                                    )
                                    .fill(STOP_RED)
                                } else {
                                    egui::Button::new(
                                        egui::RichText::new(del_text)
                                            .color(crate::theme::err_ink()),
                                    )
                                };
                                if ui
                                    .add(del_btn)
                                    .on_hover_text(t(lang, "두 번 누르면 삭제됩니다"))
                                    .clicked()
                                {
                                    if armed {
                                        ui.close();
                                        actions.push((node_id, NodeAction::Delete));
                                        self.confirm_delete = None;
                                    } else {
                                        self.confirm_delete = Some((node_id, Instant::now()));
                                        status_msg = Some(
                                            t(lang, "한 번 더 누르면 삭제됩니다.").to_string(),
                                        );
                                    }
                                }
                            })
                            .response
                            .on_hover_text(t(lang, "복제·비교·연결·삭제"));
                            });

                            // Per-node scheduling: wait time, loops, and stop conditions set on this card.
                            egui::CollapsingHeader::new(t(lang, "예약 실행"))
                                .default_open(false)
                                .id_salt(("node-sched", node_id))
                                .show(ui, |ui| {
                                    if crate::inspector::schedule_fields(
                                        ui,
                                        lang,
                                        node,
                                        &mut text_armed,
                                        &mut text_typed,
                                    ) {
                                        self.dirty = true;
                                    }
                                });

                            ui.separator();
                            // Wraps: in one fixed row the stats and buttons stretched a 300 px
                            // card to 500 px the moment it had its first output.
                            ui.horizontal_wrapped(|ui| {
                                ui.label(t(lang, "개별 출력:"));
                                // Status badge: waiting / running / skipped / error / not run / done
                                if waiting {
                                    ui.label(
                                        egui::RichText::new(t(lang, "⏸ 승인 대기"))
                                            .color(crate::theme::warn_ink(ui))
                                            .strong(),
                                    );
                                } else if busy {
                                    ui.spinner();
                                    ui.label(subtle(t(lang, "실행 중…")));
                                } else if node.branch_skipped {
                                    ui.label(subtle(t(lang, "분기 제외")))
                                        .on_hover_text(t(
                                            lang,
                                            "앞 조건 분기가 다른 가지를 골라 실행하지 않았습니다 (실패 아님)",
                                        ));
                                } else {
                                    match outcome(lang, &node.output) {
                                        Outcome::None => {
                                            ui.label(subtle(t(lang, "대기 중")));
                                        }
                                        Outcome::Error => {
                                            ui.label(
                                                egui::RichText::new(t(lang, "오류"))
                                                    .color(crate::theme::err_ink())
                                                    .strong(),
                                            );
                                        }
                                        Outcome::NotRun(label) => {
                                            ui.label(
                                                egui::RichText::new(label)
                                                    .color(crate::theme::warn_ink(ui))
                                                    .strong(),
                                            );
                                        }
                                        Outcome::Done => {
                                            ui.label(
                                                egui::RichText::new(t(lang, "완료"))
                                                    .color(crate::theme::ok_ink())
                                                    .strong(),
                                            );
                                        }
                                    }
                                }
                                if let Some(p) = node.provider {
                                    ui.label(
                                        egui::RichText::new(p.short())
                                            .small()
                                            .color(legible(provider_color(p))),
                                    )
                                    .on_hover_text(t(lang, "이 노드만 쓰는 AI 공급자"));
                                }
                                if node.prev_output.as_ref().is_some_and(|p| !p.is_empty()) {
                                    let open = self.prev_open.contains(&node_id);
                                    if ui
                                        .small_button(if open {
                                            t(lang, "이전 닫기")
                                        } else {
                                            t(lang, "이전 출력")
                                        })
                                        .on_hover_text(t(lang, "덮어쓰기 전 출력을 봅니다"))
                                        .clicked()
                                    {
                                        if open {
                                            self.prev_open.remove(&node_id);
                                        } else {
                                            self.prev_open.insert(node_id);
                                        }
                                    }
                                }
                                // Disable the copy button for empty output.
                                let copy_btn = ui.add_enabled(
                                    !node.output.is_empty(),
                                    egui::Button::new(t(lang, "출력 복사")),
                                );
                                if copy_btn.clicked() {
                                    ctx.copy_text(node.output.clone());
                                    status_msg = Some(
                                        t(lang, "출력을 클립보드에 복사했습니다.").to_string(),
                                    );
                                }
                                // Long output opens in a standalone OS window (same as the live results window).
                                let zoom_btn = ui.add_enabled(
                                    !node.output.is_empty(),
                                    egui::Button::new(t(lang, "크게 보기")),
                                );
                                if zoom_btn
                                    .on_hover_text(t(lang, "출력을 큰 창으로 봅니다"))
                                    .clicked()
                                {
                                    actions.push((node_id, NodeAction::OutputWindow));
                                }
                                // Generated audio plays in the default player.
                                if let Some(apath) = node.audio_path.clone()
                                    && ui.button(t(lang, "▶ 재생")).clicked() {
                                        if open::that(&apath).is_ok() {
                                            status_msg =
                                                Some(t(lang, "오디오를 재생합니다.").to_string());
                                        } else {
                                            status_msg = Some(
                                                t(lang, "오디오를 열 수 없습니다: {path}")
                                                    .replace("{path}", &apath),
                                            );
                                        }
                                    }
                            });
                            if !node.output.is_empty() {
                                let mut stat = t(lang, "{}자")
                                    .replace("{}", &node.output.chars().count().to_string());
                                if let Some(s) = node.last_secs {
                                    stat.push_str(&format!(" · {:.1}{}", s, t(lang, "초")));
                                }
                                if let Some(u) = &node.last_usage {
                                    if u.audio_ms > 0 {
                                        // A speech service billed per hour: the length heard.
                                        stat.push_str(&t(lang, " · 녹음 {d} · {cost}")
                                            .replace("{d}", &clock_text(u.audio_ms))
                                            .replace(
                                                "{cost}",
                                                &crate::pricing::format_cost(node.last_cost),
                                            ));
                                    } else {
                                        stat.push_str(&format!(
                                            " · {} · {}",
                                            crate::pricing::format_tokens(u),
                                            crate::pricing::format_cost(node.last_cost)
                                        ));
                                    }
                                }
                                if let Some(done) = node.last_done {
                                    stat.push_str(&format!(" · {}", Self::ago_text(lang, done)));
                                }
                                let stat_resp = ui.add(egui::Label::new(subtle(stat)).wrap());
                                if let Some(u) = &node.last_usage {
                                    stat_resp.on_hover_text(usage_detail(lang, u));
                                }
                            }
                            // While it runs, the answer so far (streaming providers send it in pieces).
                            if busy {
                                // Its end only: the whole buffer was copied and laid out every
                                // frame, growing with each token.
                                let live = self
                                    .streams
                                    .get(&node_id)
                                    .and_then(|s| {
                                        s.lock().ok().map(|t| {
                                            crate::node::tail(&t, crate::node::PREVIEW_CHARS)
                                                .0
                                                .to_string()
                                        })
                                    })
                                    .unwrap_or_default();
                                if !live.is_empty() {
                                    let live_box = egui::ScrollArea::vertical()
                                        .id_salt(("live-stream", node_id))
                                        .max_height(160.0 * z_ui)
                                        .stick_to_bottom(true)
                                        .show(ui, |ui| {
                                            ui.label(subtle(live));
                                        });
                                    // Without a zone the wheel scrolled it and zoomed too.
                                    if live_box.content_size.y > live_box.inner_rect.height() {
                                        let r = live_box.inner_rect;
                                        scroll_rects
                                            .push((node_id, [r.min.x, r.min.y, r.max.x, r.max.y]));
                                    }
                                }
                            }
                            // Output: only register a scroll zone when it overflows.
                            let mut out_overflows = false;
                            let out_frame = output_frame(ctx).show(ui, |ui| {
                                let out = egui::ScrollArea::vertical()
                                    .id_salt(("card-out", node_id))
                                    .max_height(110.0 * h_scale * z_ui)
                                    .show(ui, |ui| {
                                        let (shown, cut) = crate::node::head(
                                            &node.output,
                                            crate::node::PREVIEW_CHARS,
                                        );
                                        if node.output.is_empty() {
                                            ui.label(subtle(t(
                                                lang,
                                                "실행을 누르면 여기 출력이 표시됩니다.",
                                            )));
                                        } else if is_error_output(&node.output) {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(shown)
                                                        .color(crate::theme::err_ink()),
                                                )
                                                .wrap()
                                                .selectable(true),
                                            );
                                        } else {
                                            ui.add(egui::Label::new(shown).wrap().selectable(true));
                                        }
                                        if cut {
                                            ui.label(subtle(t(
                                                lang,
                                                "… (여기는 앞부분만 — 전체는 라이브 결과·출력 창에서 보거나 복사하세요)",
                                            )));
                                        }
                                    });
                                out_overflows = out.content_size.y > out.inner_rect.height() + 1.0;
                            });
                            if out_overflows {
                                let or_ = out_frame.response.rect;
                                scroll_rects
                                    .push((node_id, [or_.min.x, or_.min.y, or_.max.x, or_.max.y]));
                            }
                            // Previous-generation output view
                            if self.prev_open.contains(&node_id)
                                && let Some(prev) = node.prev_output.clone() {
                                    ui.label(subtle(t(lang, "이전 출력:")));
                                    let mut prev_overflows = false;
                                    let prev_frame = output_frame(ctx).show(ui, |ui| {
                                        let out = egui::ScrollArea::vertical()
                                            .id_salt(("card-prev", node_id))
                                            .max_height(80.0 * z_ui)
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::Label::new(prev).wrap().selectable(true),
                                                );
                                            });
                                        prev_overflows =
                                            out.content_size.y > out.inner_rect.height() + 1.0;
                                    });
                                    if prev_overflows {
                                        let pr_ = prev_frame.response.rect;
                                        scroll_rects.push((
                                            node_id,
                                            [pr_.min.x, pr_.min.y, pr_.max.x, pr_.max.y],
                                        ));
                                    }
                                }
                            // Resize handle (bottom): horizontal=width, vertical=height, double-click reset.
                            // Without click_and_drag, double-clicks never register.
                            ui.horizontal(|ui| {
                                ui.label(subtle(
                                    t(lang, "너비 {w}% · 높이 {h}%")
                                        .replace("{w}", &format!("{:.0}", node.width_scale * 100.0))
                                        .replace(
                                            "{h}",
                                            &format!("{:.0}", node.height_scale * 100.0),
                                        ),
                                ));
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
                                if corner.hovered() || corner.dragged() {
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
                                if corner.drag_started() {
                                    need_undo = true;
                                    // On drop, only push neighbors newly overlapped by the growth.
                                    let self_rect = canvas_rects
                                        .iter()
                                        .find(|(i, _)| *i == node_id)
                                        .map(|(_, r)| *r);
                                    let overlapped: Vec<usize> = match self_rect {
                                        Some(sr) => canvas_rects
                                            .iter()
                                            .filter(|(id, _)| *id != node_id)
                                            .filter(|(_, r)| rects_overlap(sr, *r, 0.0))
                                            .map(|(id, _)| *id)
                                            .collect(),
                                        None => Vec::new(),
                                    };
                                    self.drop_baseline = Some((vec![node_id], overlapped));
                                }
                                if corner.drag_stopped() {
                                    released.push(node_id);
                                    resized.push(node_id);
                                }
                                if corner.dragged() {
                                    let d = corner.drag_delta();
                                    // Divide by the zoom factor so resizing feels the same at any zoom.
                                    let z = zoom.max(crate::zoom::MIN_ZOOM);
                                    // Width stops at the right-panel boundary (based on the previous screen rect).
                                    let dx = match (node.last_rect, self.central_rect) {
                                        (Some(r), Some(c)) if d.x > 0.0 => {
                                            d.x.min((c[2] - r[2]).max(0.0))
                                        }
                                        _ => d.x,
                                    };
                                    node.width_scale =
                                        (node.width_scale + dx / (300.0 * z)).max(0.05);
                                    node.height_scale =
                                        (node.height_scale + d.y / (200.0 * z)).max(0.3);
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
                        } // if !title_only
                    });
                    // Edge resize like a desktop window: right edge = width, bottom edge = height,
                    // bottom-right corner = both. The bands sit in the card's outer margin (plus a
                    // little outside), so they never cover its widgets; registered last, they win
                    // over the card body.
                    let cr = card.response.rect;
                    if running && node.title_only {
                        paint_running_sweep(ui.painter(), cr, radius as f32, ctx.input(|i| i.time));
                    }
                    let band = 8.0_f32;
                    let outer = 4.0_f32;
                    let corner_len = 18.0_f32;
                    let folded = node.title_only;
                    let mut handles: Vec<(egui::Rect, bool, bool)> = Vec::new();
                    // Right edge, split around the output port so linking keeps working.
                    let port_y = cr.center().y;
                    let right_end = cr.bottom() - corner_len;
                    // A folded card is too short to leave room around the port, so its band
                    // runs past it, inside the card: the port is only grabbed from outside.
                    if folded {
                        handles.push((
                            egui::Rect::from_min_max(
                                egui::pos2(cr.right() - band, cr.top() + 4.0),
                                egui::pos2(cr.right(), cr.bottom() - 4.0),
                            ),
                            true,
                            false,
                        ));
                    }
                    let unfolded_edge = if folded {
                        Vec::new()
                    } else {
                        vec![
                            (cr.top() + 4.0, port_y - PORT_HIT),
                            (port_y + PORT_HIT, right_end),
                        ]
                    };
                    for (y0, y1) in unfolded_edge {
                        if y1 - y0 >= 4.0 {
                            handles.push((
                                egui::Rect::from_min_max(
                                    egui::pos2(cr.right() - band, y0),
                                    egui::pos2(cr.right() + outer, y1),
                                ),
                                true,
                                false,
                            ));
                        }
                    }
                    if !folded {
                        handles.push((
                            egui::Rect::from_min_max(
                                egui::pos2(cr.left() + 4.0, cr.bottom() - band),
                                egui::pos2(cr.right() - corner_len, cr.bottom() + outer),
                            ),
                            false,
                            true,
                        ));
                        handles.push((
                            egui::Rect::from_min_max(
                                egui::pos2(cr.right() - corner_len, cr.bottom() - corner_len),
                                cr.right_bottom() + egui::vec2(outer, outer),
                            ),
                            true,
                            true,
                        ));
                    }
                    let start_key = Id::unique(("edge-resize-start", node_id));
                    for (k, (rect, grow_w, grow_h)) in handles.into_iter().enumerate() {
                        let resp = ui.interact(
                            rect,
                            Id::unique(("edge-resize", node_id, k)),
                            Sense::click_and_drag(),
                        );
                        if resp.hovered() || resp.dragged() {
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
                        if resp.drag_started() {
                            need_undo = true;
                            // On drop, only push neighbors newly overlapped by the growth.
                            let overlapped: Vec<usize> = match canvas_rects
                                .iter()
                                .find(|(i, _)| *i == node_id)
                                .map(|(_, r)| *r)
                            {
                                Some(sr) => canvas_rects
                                    .iter()
                                    .filter(|(id, _)| *id != node_id)
                                    .filter(|(_, r)| rects_overlap(sr, *r, 0.0))
                                    .map(|(id, _)| *id)
                                    .collect(),
                                None => Vec::new(),
                            };
                            self.drop_baseline = Some((vec![node_id], overlapped));
                            // Track from the press point: the edge stays under the pointer
                            // instead of drifting as per-frame deltas get clamped.
                            let o = ctx
                                .input(|i| i.pointer.press_origin())
                                .unwrap_or(rect.center());
                            ctx.data_mut(|m| {
                                m.insert_temp(
                                    start_key,
                                    [node.width_scale, node.height_scale, o.x, o.y, cr.right()],
                                )
                            });
                        }
                        if resp.dragged() {
                            let start = ctx.data(|m| m.get_temp::<[f32; 5]>(start_key));
                            if let (Some(s), Some(p)) = (start, ctx.pointer_interact_pos()) {
                                // Divide by the zoom factor so resizing feels the same at any zoom.
                                let z = zoom.max(crate::zoom::MIN_ZOOM);
                                if grow_w {
                                    // Width stops at the right-panel boundary.
                                    let mut dx = p.x - s[2];
                                    if let Some(c) = self.central_rect {
                                        dx = dx.min((c[2] - s[4]).max(0.0));
                                    }
                                    let wanted = (s[0] + dx / (300.0 * z)).max(0.05);
                                    // Content already holds the card wider than asked: going
                                    // lower only builds a stretch that does nothing on the way back.
                                    let held = node.last_rect.is_some_and(|r| {
                                        r[2] - r[0] > 300.0 * node.width_scale * z + 1.0
                                    });
                                    if !held || wanted > node.width_scale {
                                        node.width_scale = wanted;
                                    }
                                }
                                if grow_h {
                                    // The output box is what grows: 110 px per unit of scale.
                                    node.height_scale =
                                        (s[1] + (p.y - s[3]) / (110.0 * z)).max(0.3);
                                }
                                self.dirty = true;
                                self.status = t(lang, "너비 {w}% · 높이 {h}%")
                                    .replace("{w}", &format!("{:.0}", node.width_scale * 100.0))
                                    .replace("{h}", &format!("{:.0}", node.height_scale * 100.0));
                            }
                        }
                        if resp.drag_stopped() {
                            released.push(node_id);
                            resized.push(node_id);
                            ctx.data_mut(|m| m.remove::<[f32; 5]>(start_key));
                        }
                        if resp.double_clicked() {
                            if grow_w {
                                node.width_scale = 1.0;
                            }
                            if grow_h {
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
                actions.push((node_id, NodeAction::Front));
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
        for (id, r) in scroll_rects {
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
        self.settle_text_undo(text_armed, text_typed);
        // Per-item commit actions: applied after the snapshot.
        if need_undo || !late_bits.is_empty() || !clicked.is_empty() {
            self.push_undo_clicked(&clicked);
        }
        if !late_bits.is_empty() {
            for bit in late_bits {
                match bit {
                    LateBit::ToggleEnabled(id) => {
                        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
                            n.enabled = !n.enabled;
                        }
                    }
                    LateBit::ResetTemp(id) => {
                        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
                            n.temperature = None;
                        }
                    }
                    LateBit::ResetTokens(id) => {
                        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
                            n.max_tokens = None;
                        }
                    }
                    LateBit::ResetModel(id) => {
                        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
                            n.model = None;
                        }
                    }
                    LateBit::SavePreset(id) => self.save_node_preset(id),
                    LateBit::ApplyPreset(id, i) => {
                        let system = self.config.presets.get(i).map(|p| p.system.clone());
                        if let (Some(system), Some(n)) =
                            (system, self.nodes.iter_mut().find(|n| n.id == id))
                        {
                            n.system = system;
                            self.touched.insert(id);
                        }
                    }
                    LateBit::RemoveFile(id, i) => {
                        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id)
                            && i < n.attachments.len()
                        {
                            n.attachments.remove(i);
                        }
                        self.touched.insert(id);
                        self.dirty = true;
                    }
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
        if let Some(msg) = status_msg {
            self.status = msg;
        }

        for (id, pick) in menu_picks {
            if let Some(action) = self.node_menu_pick(ctx, id, pick) {
                actions.push((id, action));
            }
        }
        for (id, action) in actions {
            match action {
                NodeAction::Run => self.spawn_generate(id),
                NodeAction::Cancel => self.cancel_node(id),
                NodeAction::Clone => self.clone_node(id),
                NodeAction::Compare => self.compare_providers(id),
                NodeAction::CompareSkill => self.compare_skill(id),
                NodeAction::DraftSkill => self.spawn_skill_draft(id),
                NodeAction::Decide(approve) => self.decide_approval(id, approve),
                NodeAction::PauseAuto => self.pause_auto_approve(id),
                NodeAction::Delete => self.delete_node(id),
                NodeAction::OutputWindow => self.open_output_window(id),
                NodeAction::OpenTools => {
                    self.tool_menu_for = Some(id);
                    self.tool_args = "{}".to_string();
                }
                NodeAction::ZoomTo => {
                    let center = self.zoom_center();
                    let (canvas, zoom) = crate::zoom::step_zoom_at_point(
                        self.canvas,
                        self.zoom,
                        1.0 / self.zoom.max(crate::zoom::MIN_ZOOM),
                        center,
                    );
                    self.canvas = canvas;
                    self.zoom = zoom;
                    self.focus_node(id);
                    // The rect above is still the old zoom's: center again on the real one.
                    self.refocus = Some((id, 1));
                }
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
                    let had = self
                        .nodes
                        .iter()
                        .any(|n| n.id == id && !n.inputs.is_empty());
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
    use super::memo_preview;

    #[test]
    fn short_memo_shows_whole() {
        assert_eq!(
            memo_preview("  출처 확인  "),
            ("출처 확인".to_string(), false)
        );
    }

    #[test]
    fn long_memo_shows_first_lines() {
        let (shown, cut) = memo_preview("1\n2\n3\n4\n5");
        assert_eq!(shown, "1\n2\n3…");
        assert!(cut);
        let (shown, cut) = memo_preview(&"가".repeat(300));
        assert_eq!(shown.chars().count(), 201);
        assert!(shown.ends_with('…') && cut);
    }
}
