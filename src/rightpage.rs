//! The right side of the window, built like the left: an icon rail at the edge and the page
//! picked on it beside the canvas: results, the selected node, AI analysis, sharing.
//! Pressing the open page's icon again folds the page away (as Ctrl+R).
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Sense, Stroke, vec2};
use std::collections::HashSet;
use std::sync::Arc;

use crate::cards::{
    Outcome, RESULTS_PANEL_ID, RESULTS_START_WIDTH, RESULTS_WIDTH, ResultsFilter, WAIT_AMBER,
    done_color, outcome, panel_id, result_title,
};
use crate::filedialog::FileFor;
use crate::gui::*;
use crate::i18n::{Lang, t};
use crate::node::combined_results;
use crate::nodeimage::NodeImage;
use crate::share;
use crate::state::App;
use crate::theme::*;

pub(crate) const RIGHT_RAIL_ID: &str = "results_rail";
/// The right rail's width: as the left one.
pub(crate) const RIGHT_RAIL_W: f32 = 56.0;
/// The least canvas width the two pages leave between them.
pub(crate) const CANVAS_ROOM: f32 = 200.0;

/// One page of the right side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RightPage {
    Results,
    Node,
    Ai,
    Share,
}

/// Each analysis's picture on the AI page: six rows with one picture were told apart only
/// by reading them.
fn analysis_icon(kind: crate::liveai::Kind) -> Icon {
    use crate::liveai::Kind;
    match kind {
        Kind::Report => Icon::Doc,
        Kind::Summary => Icon::Collapse,
        Kind::Insight => Icon::Sparkle,
        Kind::Remark => Icon::Pencil,
        Kind::FactCheck => Icon::ListCheck,
        Kind::CrossCheck => Icon::Layers,
        Kind::Changes => Icon::Clock,
        _ => Icon::Chart,
    }
}

impl RightPage {
    pub(crate) const ALL: [RightPage; 4] = [
        RightPage::Results,
        RightPage::Node,
        RightPage::Ai,
        RightPage::Share,
    ];

    /// Names unlike the buttons on the pages ("공유 ▼", "AI 보고서"): a test that clicks a
    /// button by its name must not land on the rail.
    pub(crate) fn label(self, lang: Lang) -> &'static str {
        match self {
            RightPage::Results => t(lang, "결과"),
            RightPage::Node => t(lang, "선택 노드"),
            RightPage::Ai => t(lang, "AI 분석"),
            RightPage::Share => t(lang, "공유"),
        }
    }

    /// What the rail paints under the icon: short enough for its width ("선택 노드" ran
    /// past it). The full name stays the button's accessible name.
    fn rail_text(self, lang: Lang) -> &'static str {
        match self {
            RightPage::Results => t(lang, "결과"),
            // Not "노드": the left rail has that one, for making and finding nodes.
            RightPage::Node => t(lang, "속성"),
            RightPage::Ai => "AI",
            RightPage::Share => t(lang, "공유"),
        }
    }

    fn hint(self, lang: Lang) -> &'static str {
        match self {
            RightPage::Results => t(lang, "노드별 결과와 실행 상태"),
            RightPage::Node => t(lang, "선택한 노드의 설정과 출력"),
            RightPage::Ai => t(lang, "모든 결과를 AI로 정리·확인"),
            RightPage::Share => t(lang, "결과 복사·보내기·저장"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            RightPage::Results => Icon::ListCheck,
            RightPage::Node => Icon::Pencil,
            RightPage::Ai => Icon::Chart,
            RightPage::Share => Icon::Share,
        }
    }
}

/// Where the side pages' layout is kept: the menu page is counted in the five-page rail's
/// order ("side-layout" counted in the seven-page one's).
const SIDE_LAYOUT_ID: &str = "side-layout-rail5";

/// The widest each page may be this frame so the canvas keeps `CANVAS_ROOM`: the left page
/// gives way first (down to its least), then the right one (down to its least).
pub(crate) fn page_widths(screen_w: f32, left_now: f32, right_now: f32) -> (f32, f32) {
    let room = screen_w - crate::menupage::RAIL_W - RIGHT_RAIL_W - CANVAS_ROOM;
    let (l_min, l_max) = (
        *crate::cards::MENU_WIDTH.start(),
        *crate::cards::MENU_WIDTH.end(),
    );
    let (r_min, r_max) = (*RESULTS_WIDTH.start(), *RESULTS_WIDTH.end());
    let left = (room - right_now).clamp(l_min, l_max);
    let right = (room - left_now.min(left)).clamp(r_min, r_max);
    (left, right)
}

/// The width a panel was last drawn at, if open.
pub(crate) fn panel_width(ctx: &egui::Context, salt: &str) -> Option<f32> {
    egui::containers::panel::PanelState::load(ctx, panel_id(ctx, salt))
        .map(|s| s.outer_rect.width())
}

/// Where a side page keeps the width the person chose and the width it was drawn at, beside
/// egui's own panel state (persisted with it).
pub(crate) fn chosen_width_id(ctx: &egui::Context, salt: &str) -> egui::Id {
    panel_id(ctx, salt).with("chosen")
}

/// The width the person chose for a side page (`start` before any), whether drawn or not.
pub(crate) fn chosen_width(ctx: &egui::Context, salt: &str, start: f32) -> f32 {
    let key = chosen_width_id(ctx, salt);
    let kept: Option<[f32; 2]> = ctx.data_mut(|d| d.get_persisted(key));
    kept.map(|[chosen, _]| chosen)
        .or_else(|| panel_width(ctx, salt))
        .unwrap_or(start)
}

/// Sets the width a side page is drawn at this frame where egui reads it, and returns the
/// person's choice: what its edge was dragged to, or less while it gives way (`least` to
/// `widest`). egui keeps only the drawn width, so a page squeezed on a small window stayed
/// squeezed after the window grew again (340 came back as 180). A drawn width that changed
/// since last frame (a drag of the edge) becomes the choice.
pub(crate) fn fit_page(
    ctx: &egui::Context,
    salt: &str,
    left: bool,
    start: f32,
    least: f32,
    widest: f32,
) -> f32 {
    let id = panel_id(ctx, salt);
    let key = chosen_width_id(ctx, salt);
    let state = egui::containers::panel::PanelState::load(ctx, id);
    let kept: Option<[f32; 2]> = ctx.data_mut(|d| d.get_persisted(key));
    let widest = widest.max(least);
    let chosen = match (state.map(|s| s.outer_rect.width()), kept) {
        (Some(w), Some([chosen, drawn])) if (w - drawn).abs() < 0.5 => chosen,
        (Some(w), _) => w.clamp(least, widest),
        (None, Some([chosen, _])) => chosen,
        (None, None) => start,
    };
    let width = chosen.clamp(least, widest);
    if let Some(mut s) = state
        && (s.outer_rect.width() - width).abs() >= 0.5
    {
        if left {
            s.outer_rect.max.x = s.outer_rect.min.x + width;
        } else {
            s.outer_rect.min.x = s.outer_rect.max.x - width;
        }
        ctx.data_mut(|d| d.insert_persisted(id, s));
    }
    chosen
}

/// Remembers the choice beside the width the page was drawn at this frame (see `fit_page`).
pub(crate) fn keep_choice(ctx: &egui::Context, salt: &str, chosen: f32) {
    let key = chosen_width_id(ctx, salt);
    if let Some(drawn) = panel_width(ctx, salt) {
        ctx.data_mut(|d| d.insert_persisted(key, [chosen, drawn]));
    }
}

/// The least window, in points: room for the two rails, both pages at their least and
/// `CANVAS_ROOM` between them.
pub(crate) const MIN_WINDOW: egui::Vec2 = egui::vec2(800.0, 500.0);

/// Keeps the window's least size in points as the interface size changes. The least size is
/// set once in pixels, and points grow with the size setting: at 160% the 800 px window was
/// 500 points, less than the two rails and pages (the canvas was 0 to 1 point wide). Never
/// below the 800×500 pixels it starts with, nor past the screen.
pub(crate) fn keep_min_window(ctx: &egui::Context) {
    let zoom = ctx.zoom_factor();
    let id = egui::Id::unique("min-window-zoom");
    if ctx.data(|d| d.get_temp::<f32>(id)) == Some(zoom) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(id, zoom));
    let mut least = MIN_WINDOW / zoom.min(1.0);
    if let Some(screen) = ctx.input(|i| i.viewport().monitor_size) {
        least = least.min(screen * 0.9);
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(least));
}

/// What the results' search found last (see `results_search_row`).
pub(crate) struct ResultsFound {
    words: String,
    stamp: u64,
    at: f64,
    ids: Arc<HashSet<usize>>,
}

/// The height a row of a long list not laid out yet is taken for: that of the rows known.
/// None for a short list, whose rows are all laid out (5,000 of them held the first frame
/// 70 ms).
pub(crate) fn guess_height<'a>(
    rows: usize,
    known: impl ExactSizeIterator<Item = &'a f32>,
) -> Option<f32> {
    let n = known.len();
    (rows > 200).then(|| {
        if n == 0 {
            110.0
        } else {
            known.sum::<f32>() / n as f32
        }
    })
}

/// The part of an answer its row shows, and whether that is not all of it: the start, or
/// from a little before the words looked for when they come later.
fn shown_part<'a>(output: &'a str, words: Option<&str>) -> (&'a str, bool) {
    let max = crate::node::PREVIEW_CHARS;
    let (start, cut) = crate::node::head(output, max);
    let at = words.and_then(|q| crate::node::find_words(output, q));
    match at.filter(|at| at.end > start.len()) {
        Some(at) => {
            let (before, _) = crate::node::tail(&output[..at.start], 80);
            let from = at.start - before.len();
            (crate::node::head(&output[from..], max).0, true)
        }
        None => (start, cut),
    }
}

/// `text` with every place of `words` in it marked.
fn marked(ui: &egui::Ui, text: &str, words: Option<&str>) -> egui::WidgetText {
    let Some(q) = words else {
        return text.into();
    };
    let font = egui::TextStyle::Body.resolve(ui.style());
    let plain = egui::TextFormat::simple(font, ui.visuals().text_color());
    let mark = egui::TextFormat {
        background: ui.visuals().selection.bg_fill,
        color: ui.visuals().selection.stroke.color,
        ..plain.clone()
    };
    let mut job = egui::text::LayoutJob::default();
    let mut rest = text;
    while let Some(at) = crate::node::find_words(rest, q) {
        job.append(&rest[..at.start], 0.0, plain.clone());
        job.append(&rest[at.clone()], 0.0, mark.clone());
        rest = &rest[at.end..];
    }
    job.append(rest, 0.0, plain);
    job.into()
}

impl App {
    /// The right rail and the open page.
    pub(crate) fn render_results(&mut self, root: &mut egui::Ui) {
        let ctx = &root.ctx().clone();
        let pal = palette(self.config.theme);
        keep_min_window(ctx);
        self.keep_side_layout(ctx);
        self.follow_selection();
        self.render_right_rail(root);
        let shown = self.results_open.then_some(self.results_tab);
        // Back on the results with one node picked, the list opens at its row (as the old
        // "all results" tab did). A row asked for while the list was not drawn (F8 on the
        // node page) is let go: kept, the list jumped there whenever it came back.
        if shown == Some(RightPage::Results) && self.right_page_shown != shown {
            self.scroll_results_to = (self.selected.len() == 1)
                .then(|| self.selected.iter().next().copied())
                .flatten();
        } else if shown != Some(RightPage::Results) {
            self.scroll_results_to = None;
        }
        self.right_page_shown = shown;
        if shown == Some(RightPage::Ai) || self.live_ai.window {
            self.ai_seen_upto = self.ai_seen_upto.max(self.ai_newest());
        }
        if !self.results_open {
            // A folded page leaves no click targets on top of the cards.
            self.result_row_rects.clear();
            return;
        }
        let left_now = if self.menu_page.is_some() {
            panel_width(ctx, crate::cards::MENU_PANEL_ID).unwrap_or(224.0)
        } else {
            0.0
        };
        let (_, widest) = page_widths(ctx.content_rect().width(), left_now, 0.0);
        let mut results_clip = None;
        self.drag_results_edge(ctx);
        let least = *RESULTS_WIDTH.start();
        let chosen = fit_page(
            ctx,
            RESULTS_PANEL_ID,
            false,
            RESULTS_START_WIDTH,
            least,
            widest,
        );
        let results = egui::Panel::right(RESULTS_PANEL_ID)
            .resizable(false)
            .default_size(chosen.clamp(least, widest.max(least)))
            .size_range(least..=widest)
            .frame(hud_panel_frame(pal.result, pal.faint))
            .show(root, |ui| {
                // A child does not grow its parent: a wide row (an agent's tools, a running
                // node's buttons) used to push the panel wider on a click.
                let room = ui.available_rect_before_wrap();
                let mut body = ui.new_child(egui::UiBuilder::new().max_rect(room));
                ui.advance_cursor_after_rect(room);
                let ui = &mut body;
                results_clip = Some(ui.clip_rect());
                let page = self.results_tab;
                self.right_header(ui, &pal, page);
                match page {
                    RightPage::Results => self.results_page(ui, &pal),
                    RightPage::Node => self.node_page(ui, &pal),
                    RightPage::Ai => self.ai_page(ui, &pal),
                    RightPage::Share => self.share_page(ui, &pal),
                }
            });
        keep_choice(ctx, RESULTS_PANEL_ID, chosen);
        if self.results_tab != RightPage::Results {
            self.result_row_rects.clear();
        }
        crate::cards::patch_panel_overflow(
            ctx,
            results_clip,
            results.response.rect,
            hud_panel_frame(pal.result, pal.faint),
        );
        self.results_edge_grip(ctx, results.response.rect);
    }

    /// A newly picked node opens its page once; no selection leaves the node page. Only
    /// between results and the node: an AI or share page being read is not taken away.
    fn follow_selection(&mut self) {
        let picked = (self.selected.len() == 1)
            .then(|| self.selected.iter().next().copied())
            .flatten();
        let between = matches!(self.results_tab, RightPage::Results | RightPage::Node);
        if picked.is_some() && picked != self.results_tab_for && between {
            self.results_tab = RightPage::Node;
        }
        self.results_tab_for = picked;
        // Letting go of the selection leaves the node page. Opened on the rail with nothing
        // selected, it stays and says how to pick one (it turned back to the results at once).
        if self.selected.is_empty()
            && self.right_had_selection
            && self.results_tab == RightPage::Node
        {
            self.results_tab = RightPage::Results;
        }
        self.right_had_selection = !self.selected.is_empty();
    }

    /// The id after the newest AI answer: answers below it have been seen.
    pub(crate) fn ai_newest(&self) -> u64 {
        self.live_ai
            .answers
            .iter()
            .map(|a| a.id + 1)
            .max()
            .unwrap_or(0)
    }

    /// The left and right pages as the person left them, kept across starts with the panel
    /// widths (the menu page was the person's layout, but a start always opened "run").
    pub(crate) fn keep_side_layout(&self, ctx: &egui::Context) {
        let menu = self
            .menu_page
            .and_then(|p| crate::menupage::MenuPage::ALL.iter().position(|q| *q == p))
            .map_or(u8::MAX, |i| i as u8);
        let right = RightPage::ALL
            .iter()
            .position(|p| *p == self.results_tab)
            .unwrap_or(0) as u8;
        let layout = [menu, u8::from(self.results_open), right];
        let id = egui::Id::unique(SIDE_LAYOUT_ID);
        if ctx.data_mut(|d| d.get_persisted::<[u8; 3]>(id)) != Some(layout) {
            ctx.data_mut(|d| d.insert_persisted(id, layout));
        }
    }

    /// Takes up the layout `keep_side_layout` kept (at start).
    pub(crate) fn restore_side_layout(&mut self, ctx: &egui::Context) {
        let kept = |id: &str| ctx.data_mut(|d| d.get_persisted::<[u8; 3]>(egui::Id::unique(id)));
        // A layout kept by the seven-page rail counts its pages in that rail's order.
        let (layout, old_rail) = match kept(SIDE_LAYOUT_ID) {
            Some(layout) => (layout, false),
            None => match kept("side-layout") {
                Some(layout) => (layout, true),
                None => return,
            },
        };
        let [menu, open, right] = layout;
        self.menu_page = if old_rail {
            crate::menupage::MenuPage::from_old_rail(menu)
        } else {
            crate::menupage::MenuPage::ALL.get(menu as usize).copied()
        };
        self.results_open = open != 0;
        if let Some(page) = RightPage::ALL.get(right as usize) {
            self.results_tab = *page;
        }
    }

    fn render_right_rail(&mut self, root: &mut egui::Ui) {
        let lang = self.config.lang;
        let pal = palette(self.config.theme);
        let fill = mix(pal.menu, pal.accent, if pal.dark { 0.12 } else { 0.18 });
        let failed = self.nodes.iter().any(|n| {
            matches!(
                outcome(lang, &n.output),
                Outcome::Error | Outcome::NotRun(_)
            )
        });
        let running = !self.pending.is_empty();
        let ai_busy = self.live_ai.job.is_some();
        // An answer that came while neither the AI page nor its window was open.
        let ai_new = self.ai_newest() > self.ai_seen_upto;
        let under = root.painter().add(egui::Shape::Noop);
        let (fill, grad) = match crate::gradient::here(root.ctx()) {
            Some(g) => (Color32::TRANSPARENT, Some(g)),
            None => (fill, None),
        };
        let rail = egui::Panel::right(RIGHT_RAIL_ID)
            .resizable(false)
            .exact_size(RIGHT_RAIL_W)
            .frame(
                egui::Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(1.0, pal.faint))
                    .inner_margin(Margin::symmetric(5, 8)),
            )
            .show(root, |ui| {
                ui.add_space(46.0);
                for page in RightPage::ALL {
                    let badge = match page {
                        RightPage::Results if failed => Some(err_ink()),
                        RightPage::Results if running => Some(pal.accent),
                        RightPage::Ai if ai_busy || ai_new => Some(pal.accent),
                        _ => None,
                    };
                    let dim = page == RightPage::Node && self.selected.is_empty();
                    let open = self.results_open && self.results_tab == page;
                    if self
                        .right_rail_item(ui, &pal, fill, page, open, badge, dim)
                        .clicked()
                    {
                        if open {
                            self.results_open = false;
                        } else {
                            self.results_open = true;
                            self.results_tab = page;
                            if page == RightPage::Node {
                                // Picked on the rail: the selection does not move it again.
                                self.results_tab_for = (self.selected.len() == 1)
                                    .then(|| self.selected.iter().next().copied())
                                    .flatten();
                            }
                        }
                    }
                }
            });
        if let Some(g) = grad {
            let shape = g.shape(rail.response.rect, 0.0, 0.0, 1.0);
            root.painter().set(under, shape);
        }
        self.right_rail_left = rail.response.rect.left();
    }

    #[allow(clippy::too_many_arguments)]
    fn right_rail_item(
        &self,
        ui: &mut egui::Ui,
        pal: &Palette,
        rail: Color32,
        page: RightPage,
        open: bool,
        badge: Option<Color32>,
        dim: bool,
    ) -> egui::Response {
        let lang = self.config.lang;
        let button = RailButton {
            icon: page.icon(),
            label: page.label(lang),
            text: page.rail_text(lang),
            open,
            dim,
            badge,
        };
        let resp = button.show(ui, pal, rail);
        let mut tip = page.hint(lang).to_string();
        let keys = self.keys.map.keys_of(crate::commands::Cmd::Right(page));
        if let Some(key) = keys.first() {
            tip = format!("{tip} · {}", key.shown());
        }
        if page == RightPage::Ai && !self.live_ai.answers.is_empty() {
            let n = self.live_ai.answers.len().to_string();
            tip = format!("{tip}\n{}", t(lang, "AI 답 {n}개").replace("{n}", &n));
        }
        if open {
            let fold = t(lang, "다시 누르면 페이지를 접습니다 (Ctrl+R)");
            tip = format!("{tip}\n{fold}");
        } else if dim {
            tip = format!("{tip}\n{}", t(lang, "캔버스에서 노드를 고르세요"));
        }
        resp.on_hover_text(tip)
            .on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    /// The page's icon and name, the run's progress and what it cost.
    fn right_header(&mut self, ui: &mut egui::Ui, pal: &Palette, page: RightPage) {
        let lang = self.config.lang;
        let all: Vec<usize> = self.nodes.iter().map(|n| n.id).collect();
        let done = self
            .nodes
            .iter()
            .filter(|n| outcome(lang, &n.output) == Outcome::Done)
            .count();
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
            crate::gradient::header_icon(ui, rect, page.icon(), pal.accent);
            ui.label(bold(
                RichText::new(page.label(lang)).size(TEXT_SECTION + 2.0),
            ));
            // Done well, and what did not: errors and skips counted as done made 7
            // failures read "500/500".
            pill(
                ui,
                format!("{done}/{}", self.nodes.len()),
                pal.faint,
                legible_on(INK_SUB, pal.faint),
            );
        });
        // Cost and tokens of the outputs on the canvas now, short; the long form on hover.
        if let Some(short) = crate::run::usage_compact(&self.nodes, &all) {
            let long = crate::run::usage_summary(lang, &self.nodes, &all).unwrap_or_default();
            ui.add(egui::Label::new(subtle(short)).truncate())
                .on_hover_text(long);
        }
        hud_rule(ui, pal.accent);
    }

    /// Every node's output: counts that are also the filter, then a card per node.
    fn results_page(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        let ctx = ui.ctx().clone();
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
        // Three counts, each a filter: the pill, the "failed" button and the filter row they
        // replace said the same three times.
        let gap = 6.0;
        let w = ((ui.available_width() - 2.0 * gap) / 3.0).floor().max(40.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (f, count, name, label, ink) in [
                (
                    ResultsFilter::All,
                    self.nodes.len(),
                    t(lang, "전체"),
                    t(lang, "전체 {n}").replace("{n}", &self.nodes.len().to_string()),
                    None,
                ),
                (
                    ResultsFilter::Failed,
                    failed_n,
                    t(lang, "실패"),
                    t(lang, "실패 {n}").replace("{n}", &failed_n.to_string()),
                    (failed_n > 0).then(err_ink),
                ),
                (
                    ResultsFilter::Running,
                    running_n,
                    t(lang, "실행 중"),
                    t(lang, "실행 중 {n}").replace("{n}", &running_n.to_string()),
                    (running_n > 0).then_some(pal.accent),
                ),
            ] {
                let on = self.results_filter == f;
                let tile = stat_tile(ui, pal, w, &count.to_string(), name, &label, ink, on);
                let tile = if f == ResultsFilter::Failed {
                    tile.on_hover_text(t(lang, "실패·건너뜀만 봅니다 · F8: 다음 실패로"))
                } else {
                    tile
                };
                if tile.clicked() {
                    self.results_filter = f;
                }
            }
        });
        // The AI's answers on the first page too, as the old panel had them: they came with
        // no word anywhere but the AI page.
        let ai_busy = self.live_ai.job.is_some();
        if ai_busy || !self.live_ai.answers.is_empty() {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ai_busy {
                    ui.spinner();
                    ui.label(subtle(t(lang, "AI 분석 중…")));
                } else {
                    let n = self.live_ai.answers.len().to_string();
                    ui.label(subtle(t(lang, "AI 답 {n}개").replace("{n}", &n)));
                }
                let label = if self.live_ai.window {
                    t(lang, "AI 결과 창 앞으로")
                } else {
                    t(lang, "AI 결과 창 열기")
                };
                if ui.small_button(label).clicked() {
                    self.live_ai.open_window();
                }
            });
        }
        if self.has_demo_answer() {
            self.demo_row(ui, pal);
        }
        ui.add_space(6.0);
        let search = self.results_search_row(ui);
        let filter = self.results_filter;
        let mut row_rects: Vec<(usize, [f32; 4])> = Vec::new();
        let mut heights: Vec<(usize, f32)> = Vec::new();
        let mut target_listed = false;
        let mut write_on: Option<(usize, bool)> = None;
        let mut put_back: Option<usize> = None;
        let mut zoom_to: Option<usize> = None;
        egui::ScrollArea::vertical()
            .id_salt("results-panel-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // By node order, not the drawing order a click changes.
                let mut listed: Vec<&crate::node::PromptNode> = self
                    .nodes
                    .iter()
                    .filter(|n| match filter {
                        ResultsFilter::All => true,
                        ResultsFilter::Failed => crate::cards::went_wrong(lang, n),
                        ResultsFilter::Running => self.pending.contains_key(&n.id),
                    })
                    .filter(|n| search.as_ref().is_none_or(|(_, ids)| ids.contains(&n.id)))
                    .collect();
                listed.sort_by_key(|n| n.id);
                if listed.is_empty() {
                    ui.add_space(16.0);
                    ui.vertical_centered(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                        paint_icon(ui.painter(), r, Icon::ListCheck, subtle_ink());
                        ui.label(subtle(if search.is_some() {
                            t(lang, "일치하는 항목 없음")
                        } else if filter == ResultsFilter::All {
                            t(lang, "실행되면 여기에 실시간으로 모입니다")
                        } else {
                            t(lang, "해당하는 노드가 없습니다.")
                        }));
                    });
                }
                let view = ui.clip_rect().expand(200.0);
                let gap = ui.spacing().item_spacing.y;
                let guess = guess_height(listed.len(), self.result_heights.values());
                for node in listed {
                    target_listed |= self.scroll_results_to == Some(node.id);
                    // Out of sight with a known height: its space only. The row to scroll to
                    // is always laid out.
                    let top = ui.cursor().min.y;
                    if self.scroll_results_to != Some(node.id)
                        && let Some(h) = self.result_heights.get(&node.id).copied().or(guess)
                        && (top + h < view.min.y || top > view.max.y)
                    {
                        // The height measured includes the gap the space is given after
                        // it: allocated whole, each row skipped was a gap taller and the
                        // list shifted while scrolling.
                        ui.allocate_space(vec2(ui.available_width(), (h - gap).max(0.0)));
                        continue;
                    }
                    let waiting = self.approvals.contains_key(&node.id);
                    let busy = self.pending.contains_key(&node.id) && !waiting;
                    let state = outcome(lang, &node.output);
                    egui::Frame::new()
                        .fill(pal.window)
                        .stroke(Stroke::new(1.0, mix(pal.faint, pal.accent, 0.15)))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let row = ui.horizontal(|ui| {
                                // The state as a painted mark: ●/○ and ⏸ were glyphs.
                                let (mark, ink) = match state {
                                    _ if waiting => (Icon::Clock, WAIT_AMBER),
                                    _ if !node.enabled => (Icon::Close, legible(INK_SUB)),
                                    Outcome::Error => (Icon::Warn, err_ink()),
                                    Outcome::NotRun(_) => (Icon::Warn, WAIT_AMBER),
                                    Outcome::Done => (Icon::Check, done_color(pal.accent)),
                                    Outcome::None => (Icon::Clock, legible(INK_SUB)),
                                };
                                if busy {
                                    ui.spinner();
                                } else {
                                    let (r, _) =
                                        ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                                    paint_icon(ui.painter(), r, mark, ink);
                                }
                                result_title(ui, &node.title, 170.0);
                                if waiting {
                                    ui.label(RichText::new(t(lang, "승인 대기")).color(WAIT_AMBER));
                                } else if busy {
                                    ui.label(subtle(t(lang, "생성 중…")));
                                } else {
                                    ui.label(
                                        RichText::new(
                                            t(lang, "{}회")
                                                .replace("{}", &node.run_count.to_string()),
                                        )
                                        .monospace()
                                        .color(legible(INK_SUB)),
                                    );
                                }
                            });
                            let going = self.write_on.contains_key(&node.id);
                            if let Some(on) =
                                crate::writeon::cut_row(ui, lang, node, going, busy || waiting)
                            {
                                write_on = Some((node.id, on));
                            }
                            crate::checked::notice_row(ui, lang, node, busy || waiting);
                            if crate::checked::tidied_row(ui, lang, node, busy || waiting) {
                                put_back = Some(node.id);
                            }
                            // The picked node's row comes into view.
                            if self.scroll_results_to == Some(node.id) {
                                row.response.scroll_to_me(Some(egui::Align::TOP));
                                self.scroll_results_to = None;
                            }
                            // Only the part visible in the scroll view: a row scrolled out of
                            // sight must not catch clicks meant for the panel's buttons.
                            let rr = row.response.rect.intersect(ui.clip_rect());
                            if rr.is_positive() {
                                row_rects.push((node.id, [rr.min.x, rr.min.y, rr.max.x, rr.max.y]));
                            }
                            // Generated/attached images also show as thumbnails in results.
                            if let Some(path) = node.image_path.clone() {
                                match self.node_textures.load(&ctx, node.id, &path) {
                                    NodeImage::Ready(tex) => {
                                        output_frame(&ctx).show(ui, |ui| {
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
                                        ui.label(subtle(t(lang, "(이미지를 찾을 수 없음)")));
                                    }
                                }
                            }
                            if node.output.is_empty() {
                                ui.label(subtle(t(lang, "(출력 없음)")));
                            } else {
                                let words = search.as_ref().map(|(q, _)| q.as_str());
                                let boxed = output_frame(&ctx).show(ui, |ui| {
                                    let (shown, cut) = shown_part(&node.output, words);
                                    let text = marked(ui, shown, words);
                                    ui.add(egui::Label::new(text).wrap().selectable(true));
                                    if cut {
                                        ui.label(subtle(t(
                                            lang,
                                            "… (여기는 앞부분만 — 전체는 라이브 결과·출력 창에서 보거나 복사하세요)",
                                        )));
                                    }
                                });
                                // Twice on the answer: the whole of it in its own window.
                                let twice = ui.input(|i| {
                                    i.pointer.button_double_clicked(egui::PointerButton::Primary)
                                });
                                if twice && ui.rect_contains_pointer(boxed.response.rect) {
                                    zoom_to = Some(node.id);
                                }
                                crate::gui::suggestion_chips(ui, lang, &node.output);
                            }
                        });
                    ui.add_space(6.0);
                    heights.push((node.id, (ui.cursor().min.y - top).max(1.0)));
                }
            });
        if let Some(id) = put_back {
            self.put_back_whole(id);
        }
        match write_on {
            Some((id, true)) => self.write_on(id),
            Some((id, false)) => self.stop_write_on(id),
            None => {}
        }
        if let Some(id) = zoom_to {
            self.open_output_window(id);
        }
        // Rows the filter hides keep their height: cleared, "all" after "failed" laid out
        // every row in one frame. Only rows of nodes gone are dropped.
        self.result_heights.extend(heights);
        if self.result_heights.len() > self.nodes.len() {
            let ids: std::collections::HashSet<usize> = self.nodes.iter().map(|n| n.id).collect();
            self.result_heights.retain(|id, _| ids.contains(id));
        }
        // A row the list does not show cannot be scrolled to: kept, the list jumped there
        // once the filter showed it.
        if !target_listed {
            self.scroll_results_to = None;
        }
        self.result_row_rects.clear();
        self.result_row_rects.extend(row_rects);
    }

    /// The search field over the results. The words looked for (lower case) and the nodes
    /// with them in their title or answer; None while it is empty.
    fn results_search_row(&mut self, ui: &mut egui::Ui) -> Option<(String, Arc<HashSet<usize>>)> {
        let lang = self.config.lang;
        ui.horizontal(|ui| {
            let clear = !self.results_search.is_empty();
            let room = if clear { 26.0 } else { 0.0 };
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.results_search)
                    .id_salt("results-search")
                    .hint_text(t(lang, "결과 검색 (제목·출력)"))
                    .desired_width((ui.available_width() - room).max(60.0)),
            );
            let mut changed = field.changed();
            if clear
                && ui
                    .small_button("×")
                    .on_hover_text(t(lang, "지우기"))
                    .clicked()
            {
                self.results_search.clear();
                changed = true;
            }
            if changed {
                // A row shows another part of its answer now.
                self.result_heights.clear();
            }
        });
        ui.add_space(4.0);
        let q = self.results_search.trim().to_lowercase();
        if q.is_empty() {
            self.results_found = None;
            return None;
        }
        let stamp = crate::node::outputs_signature(&self.nodes);
        let now = ui.input(|i| i.time);
        // During a run the answers change every frame: looked through again a few times a
        // second only on a big canvas (15 MB of answers).
        const EVERY: f64 = 0.3;
        if let Some(f) = self.results_found.as_ref().filter(|f| f.words == q) {
            if f.stamp == stamp {
                return Some((q, f.ids.clone()));
            }
            if self.nodes.len() > 500 && now - f.at < EVERY {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(EVERY));
                return Some((q, f.ids.clone()));
            }
        }
        let has = |text: &str| crate::node::find_words(text, &q).is_some();
        let ids: Arc<HashSet<usize>> = Arc::new(
            self.nodes
                .iter()
                .filter(|n| has(&n.title) || has(&n.output))
                .map(|n| n.id)
                .collect(),
        );
        self.results_found = Some(ResultsFound {
            words: q.clone(),
            stamp,
            at: now,
            ids: ids.clone(),
        });
        Some((q, ids))
    }

    /// The selected node's settings and its output; a hint while nothing is selected.
    fn node_page(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        // Its own scroll, one per node: it shared the results list's, so a node picked after
        // scrolling the list opened far down its editor, and the list lost its place.
        let one = (self.selected.len() == 1)
            .then(|| self.selected.iter().next().copied())
            .flatten();
        egui::ScrollArea::vertical()
            .id_salt(("right-node-scroll", one))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.selected.is_empty() {
                    ui.add_space(24.0);
                    ui.vertical_centered(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                        paint_icon(ui.painter(), r, Icon::Pencil, subtle_ink());
                        ui.label(subtle(t(
                            lang,
                            "캔버스에서 노드를 고르면 여기서 편집합니다",
                        )));
                    });
                    return;
                }
                self.render_inspector(ui);
                // One node's output; several selected have none to show (an empty box was
                // left under the shared editor).
                if one.is_some() {
                    egui::Frame::new()
                        .fill(pal.window)
                        .stroke(Stroke::new(1.0, mix(pal.faint, pal.accent, 0.15)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            self.selected_output(ui);
                        });
                }
            });
    }

    /// The AI analyses of all results, each a row, with what is running and the settings.
    fn ai_page(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        let busy = self.live_ai.job.is_some();
        let mut start: Option<crate::liveai::Kind> = None;
        egui::ScrollArea::vertical()
            .id_salt("right-ai-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // What is going on first: the answers open in the AI window.
                if busy || !self.live_ai.answers.is_empty() {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if busy {
                            ui.spinner();
                            ui.label(subtle(t(lang, "AI 분석 중…")));
                        } else {
                            ui.label(subtle(
                                t(lang, "AI 답 {n}개")
                                    .replace("{n}", &self.live_ai.answers.len().to_string()),
                            ));
                        }
                    });
                    let label = if self.live_ai.window {
                        t(lang, "AI 결과 창 앞으로")
                    } else {
                        t(lang, "AI 결과 창 열기")
                    };
                    if hud_button(ui, label, pal.accent)
                        .on_hover_text(t(
                            lang,
                            "보고서·요약 결과를 새 창에서 보고 Word·텍스트로 저장합니다.",
                        ))
                        .clicked()
                    {
                        self.live_ai.open_window();
                    }
                }

                let changes = self.nodes.iter().any(crate::liveground::may_have_changes);
                let mut kinds = vec![
                    crate::liveai::Kind::Report,
                    crate::liveai::Kind::Summary,
                    crate::liveai::Kind::Insight,
                    crate::liveai::Kind::Remark,
                    crate::liveai::Kind::FactCheck,
                    crate::liveai::Kind::CrossCheck,
                ];
                if changes {
                    kinds.push(crate::liveai::Kind::Changes);
                }
                menu_section(ui, t(lang, "모든 결과로"));
                for kind in kinds {
                    // While one runs, the tip says why the rows do nothing.
                    let tip = if busy {
                        t(lang, "다른 AI 분석이 진행 중입니다.")
                    } else {
                        t(lang, kind.hint())
                    };
                    let row = MenuRow::new(analysis_icon(kind), t(lang, kind.label()))
                        .tip(tip)
                        .enabled(!busy)
                        .show(ui, pal);
                    if row.clicked() {
                        start = Some(kind);
                    }
                }
                menu_section(ui, t(lang, "AI 분석 설정"));
                if crate::liveai::ai_settings(ui, lang, &mut self.config) {
                    self.mark_dirty();
                }
            });
        // What starts here opens in the AI window (an OS window of its own), where the
        // answer has room and its saves.
        if let Some(kind) = start {
            self.live_ai.to_window = true;
            self.start_live_ai_all(kind);
            self.live_ai.to_window = false;
        }
    }

    /// Copying, sending and saving the results, and the combined text.
    fn share_page(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        let ctx = ui.ctx().clone();
        // Only whether it passes the hint: joining every result to count it cost the whole
        // text each frame.
        let combined_chars = {
            let mut n = 0usize;
            for node in self.nodes.iter().filter(|n| !n.output.trim().is_empty()) {
                n += node.title.chars().count() + node.output.chars().count() + 5;
                if n > share::SHARE_HINT_CHARS {
                    break;
                }
            }
            n
        };
        egui::ScrollArea::vertical()
            .id_salt("right-share-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                menu_section(ui, t(lang, "보기·복사"));
                if MenuRow::new(Icon::Copy, t(lang, "전체 복사"))
                    .tip(t(lang, "모든 노드의 출력을 제목과 함께 복사"))
                    .show(ui, pal)
                    .clicked()
                {
                    ctx.copy_text(combined_results(&self.nodes));
                    self.status = t(lang, "전체 결과를 복사했습니다.").to_string();
                }
                if MenuRow::new(Icon::Doc, t(lang, "새 창"))
                    .tip(t(lang, "합친 결과를 큰 창으로"))
                    .open(self.show_combined_zoom)
                    .show(ui, pal)
                    .clicked()
                {
                    self.show_combined_zoom = true;
                    crate::winreg::Win::CombinedZoom.raise(&ctx);
                }
                if MenuRow::new(Icon::Pulse, t(lang, "라이브 결과창"))
                    .tip(t(lang, "노드별 결과를 따로 띄운 창 (실행 중 실시간)"))
                    .open(self.show_results_window)
                    .show(ui, pal)
                    .clicked()
                {
                    self.raise_results_window = self.show_results_window;
                    self.show_results_window = true;
                }
                menu_section(ui, t(lang, "보내기"));
                if combined_chars > share::SHARE_HINT_CHARS {
                    ui.label(subtle(
                        t(lang, "메일·Threads에는 앞 {n}자쯤만 들어갑니다")
                            .replace("{n}", &share::SHARE_HINT_CHARS.to_string()),
                    ));
                }
                if MenuRow::new(Icon::Mail, t(lang, "메일"))
                    .tip(t(lang, "메일 앱에 결과를 담아 엽니다"))
                    .show(ui, pal)
                    .clicked()
                {
                    let url = share::mailto_url(
                        t(lang, "Symphony Canvas 결과"),
                        &combined_results(&self.nodes),
                    );
                    self.status = if crate::gui::open_external(&url) {
                        t(lang, "메일 앱을 열었습니다.")
                    } else {
                        t(lang, "메일 앱을 열지 못했습니다.")
                    }
                    .to_string();
                }
                // (name, what it does, copies the text too, its page, the status line)
                const PICK_CHAT: &str =
                    "{name}에서 받을 대화를 고릅니다. 긴 글은 앞부분만 담기고 전체는 복사됩니다";
                const CHAT_OPENED: &str =
                    "{name} 창을 열었습니다. 글이 잘렸으면 붙여넣으세요 (전체 글은 복사됨).";
                type Site = (&'static str, &'static str, bool, fn(&str) -> String, &'static str);
                let sites: [Site; 8] = [
                    (
                        "X",
                        t(lang, "X 작성 창에 앞부분을 담아 엽니다 (한글 약 140자)"),
                        false,
                        share::x_url,
                        t(lang, "X 작성 창을 열었습니다."),
                    ),
                    (
                        "LinkedIn",
                        t(lang, "글을 복사하고 LinkedIn 작성 창을 엽니다"),
                        true,
                        share::linkedin_url,
                        t(
                            lang,
                            "LinkedIn 작성 창을 열었습니다. 비어 있으면 붙여넣으세요 (글은 복사됨).",
                        ),
                    ),
                    (
                        "Threads",
                        t(lang, "Threads 작성 창에 결과를 담아 엽니다"),
                        false,
                        share::threads_url,
                        t(lang, "Threads 작성 창을 열었습니다."),
                    ),
                    // No prefilled-text support: the caption is copied, the home page opens.
                    (
                        "Facebook",
                        t(lang, "캡션을 복사하고 페이스북을 엽니다"),
                        true,
                        |_| share::facebook_url().to_string(),
                        t(lang, "캡션을 복사했습니다. 페이스북에 붙여넣으세요."),
                    ),
                    (
                        "Instagram",
                        t(lang, "캡션을 복사하고 인스타그램을 엽니다"),
                        true,
                        |_| share::instagram_url().to_string(),
                        t(lang, "캡션을 복사했습니다. 인스타그램에 붙여넣으세요."),
                    ),
                    // Messengers: a link takes the start of the text, so all of it is copied.
                    (
                        t(lang, "텔레그램"),
                        t(lang, PICK_CHAT),
                        true,
                        share::telegram_url,
                        t(lang, CHAT_OPENED),
                    ),
                    (
                        t(lang, "왓츠앱"),
                        t(lang, PICK_CHAT),
                        true,
                        share::whatsapp_url,
                        t(lang, CHAT_OPENED),
                    ),
                    (
                        t(lang, "디스코드"),
                        t(lang, "글을 복사하고 {name} 창을 엽니다"),
                        true,
                        |_| share::discord_url().to_string(),
                        t(lang, "글을 복사했습니다. {name} 대화에 붙여넣으세요."),
                    ),
                ];
                // One row for them all: each with the same picture filled the page.
                let names = sites.map(|s| s.0).join(" · ");
                let row = MenuRow::new(Icon::Share, t(lang, "SNS에 올리기"))
                    .tip(&names)
                    .show(ui, pal);
                egui::Popup::menu(&row).show(|ui| {
                    for (name, hint, copies, url, done) in sites {
                        if !ui.button(name).on_hover_text(hint.replace("{name}", name)).clicked() {
                            continue;
                        }
                        let text = combined_results(&self.nodes);
                        self.status = if crate::gui::open_external(url(&text)) {
                            done
                        } else {
                            t(lang, "브라우저를 열지 못했습니다.")
                        }
                        .replace("{name}", name);
                        if copies {
                            ctx.copy_text(text);
                        }
                        ui.close();
                    }
                });
                menu_section(ui, t(lang, "파일"));
                if MenuRow::new(Icon::Save, t(lang, "문서 저장"))
                    .tip(t(
                        lang,
                        "Markdown·텍스트, 또는 표(CSV·JSON: id·상태·모델·토큰·비용·답)",
                    ))
                    .show(ui, pal)
                    .clicked()
                {
                    self.file_dialogs.ask(FileFor::SaveResults, lang);
                }
                if MenuRow::new(Icon::Eye, t(lang, "이미지 저장"))
                    .tip(t(lang, "제목과 답을 그림 한 장(PNG)으로 저장합니다"))
                    .show(ui, pal)
                    .clicked()
                {
                    self.file_dialogs.ask(FileFor::SaveResultImage, lang);
                }
                // The few that failed among many, as a table to paste.
                if MenuRow::new(Icon::Warn, t(lang, "실패만 복사 (CSV)"))
                    .tip(t(lang, "실패·건너뜀 결과를 표로 복사합니다"))
                    .show(ui, pal)
                    .clicked()
                {
                    ctx.copy_text(share::results_table(&self.nodes, false, true));
                    self.status = t(lang, "실패·건너뜀 결과를 표로 복사했습니다.").to_string();
                }
                menu_section(ui, t(lang, "합친 결과 미리보기"));
                output_frame(&ctx).show(ui, |ui| {
                    // The page's width, as the group around it gave it.
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt("combined-preview")
                        .max_height(220.0)
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(crate::node::combined_preview(&self.nodes, lang))
                                    .wrap()
                                    .selectable(true),
                            );
                        });
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No two analyses look the same on the AI page, and the two rails share no name.
    #[test]
    fn rows_and_rails_are_told_apart() {
        use crate::liveai::Kind;
        let kinds = [
            Kind::Report,
            Kind::Summary,
            Kind::Insight,
            Kind::Remark,
            Kind::FactCheck,
            Kind::CrossCheck,
            Kind::Changes,
        ];
        for (i, a) in kinds.iter().enumerate() {
            for b in &kinds[i + 1..] {
                assert_ne!(analysis_icon(*a), analysis_icon(*b), "{a:?} {b:?}");
            }
        }
        for right in RightPage::ALL {
            for left in crate::menupage::MenuPage::ALL {
                for lang in Lang::ALL {
                    assert_ne!(right.rail_text(lang), left.label(lang), "{lang:?}");
                }
            }
        }
    }

    /// The left page gives way first, then the right one; the canvas keeps its room.
    #[test]
    fn the_pages_give_way_left_first() {
        let rails = crate::menupage::RAIL_W + RIGHT_RAIL_W;
        // A wide window: both as wide as they were.
        assert_eq!(page_widths(1360.0, 224.0, 360.0), (340.0, 460.0));
        // The smallest window: the left at its least, the right fills what is left.
        let (l, r) = page_widths(800.0, 224.0, 360.0);
        assert_eq!(l, 180.0);
        assert!(800.0 - rails - l - r >= CANVAS_ROOM - 0.5, "{l} {r}");
        assert!(r >= 240.0);
    }
}
