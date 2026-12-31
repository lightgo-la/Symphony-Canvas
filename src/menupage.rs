//! The left side of the window: an icon rail of the app's five pages, settings at its foot,
//! and beside it the page of the one picked: a title, small headings and one row per action.
//! Pressing the open page's icon again folds the page away and gives the canvas its room.
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, Margin, Rect, RichText, Sense, Stroke, pos2, vec2};

use crate::ahead::Need;
use crate::cards::{MENU_PANEL_ID, MENU_WIDTH, SEARCH_ROWS};
use crate::commands::Cmd;
use crate::filedialog::FileFor;
use crate::gui::*;
use crate::i18n::{Lang, t};
use crate::state::{App, SettingsTab};
use crate::store::{CanvasBg, GridStyle, RunMode};
use crate::theme::*;

pub(crate) const RAIL_PANEL_ID: &str = "tool_rail";
/// The rail's width: an icon with a short name under it.
pub(crate) const RAIL_W: f32 = 56.0;
/// Where a test reads the open page's height and the room it had.
#[cfg(test)]
pub(crate) const MENU_FIT_ID: &str = "menu-page-fit";

/// One page of the left menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum MenuPage {
    File,
    Run,
    View,
    Node,
    Settings,
}

/// Height of the list of what the search finds; more of it scrolls.
const SEARCH_LIST_H: f32 = 240.0;

/// A search hit among notes: the table cell (note id, row, column) to type in, or none;
/// where the note is; what kind it is; the line found.
type NoteHit = (Option<(usize, usize, usize)>, [f32; 2], String, String);

/// A line found, as much of it as a row and its tooltip show.
fn shown_line(line: &str) -> String {
    line.trim().chars().take(400).collect()
}

impl MenuPage {
    /// The rail's order (Alt+1 to Alt+5). Making and editing are on the node page: their
    /// own pages held three actions each.
    pub(crate) const ALL: [MenuPage; 5] = [
        Self::Run,
        Self::File,
        Self::Node,
        Self::View,
        Self::Settings,
    ];

    /// A page by its place on the seven-page rail there was (a layout kept from then):
    /// making and editing are on the node page now.
    pub(crate) fn from_old_rail(i: u8) -> Option<MenuPage> {
        [
            Self::Run,
            Self::File,
            Self::Node,
            Self::Node,
            Self::Node,
            Self::View,
            Self::Settings,
        ]
        .get(i as usize)
        .copied()
    }

    pub(crate) fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::File => t(lang, "파일"),
            Self::Run => t(lang, "실행"),
            Self::View => t(lang, "화면"),
            Self::Node => t(lang, "노드"),
            Self::Settings => t(lang, "설정"),
        }
    }

    fn hint(self, lang: Lang) -> &'static str {
        match self {
            Self::File => t(lang, "문서 저장·열기·공유"),
            Self::Run => t(lang, "켜진 노드 실행·예약·비용"),
            Self::View => t(lang, "줌·패널·배경·격자"),
            Self::Node => t(lang, "노드 만들기·찾기·정렬·되돌리기"),
            Self::Settings => t(lang, "AI·키·연결과 앱 설정"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::File => Icon::Folder,
            Self::Run => Icon::Play,
            Self::View => Icon::Eye,
            Self::Node => Icon::Nodes,
            Self::Settings => Icon::Gear,
        }
    }
}

/// A settings tab's icon and one-line summary, for the settings page and window.
pub(crate) fn settings_tab_icon(tab: SettingsTab) -> Icon {
    match tab {
        SettingsTab::Model => Icon::Chip,
        SettingsTab::Run => Icon::Gauge,
        SettingsTab::Approvals => Icon::Check,
        SettingsTab::WebFiles => Icon::Globe,
        SettingsTab::Knowledge => Icon::Book,
        SettingsTab::Alerts => Icon::Bell,
        SettingsTab::Mcp => Icon::Plug,
        SettingsTab::View => Icon::Contrast,
    }
}

fn settings_tab_summary(tab: SettingsTab, lang: Lang) -> &'static str {
    match tab {
        SettingsTab::Model => t(lang, "제공자·모델·API 키·음성·프리셋"),
        SettingsTab::Run => t(lang, "동시 실행 한도·예산·재시도"),
        SettingsTab::Approvals => t(lang, "사람의 확인을 기다리는 노드와 자동 승인"),
        SettingsTab::WebFiles => t(lang, "웹 검색·크롤링·파일 폴더·시스템 출력"),
        SettingsTab::Knowledge => t(lang, "지식 베이스와 스킬"),
        SettingsTab::Alerts => t(lang, "결과 알림과 OpenTelemetry"),
        SettingsTab::Mcp => t(lang, "MCP 서버와 캔버스 서버"),
        SettingsTab::View => t(lang, "언어·테마·이미지 크기"),
    }
}

/// The settings window's tabs as icon chips that wrap onto as many rows as they need.
pub(crate) fn settings_tab_strip(
    ui: &mut egui::Ui,
    lang: Lang,
    theme: Theme,
    tab: &mut SettingsTab,
) {
    let pal = palette(theme);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for each in SettingsTab::ALL {
            let label = each.label(lang);
            let open = *tab == each;
            let g = egui::WidgetText::from(RichText::new(label).size(TEXT_SMALL + 1.0))
                .into_galley(
                    ui,
                    Some(egui::TextWrapMode::Extend),
                    f32::INFINITY,
                    egui::TextStyle::Body,
                );
            let size = vec2(g.size().x + 16.0 + 6.0 + 20.0, g.size().y.max(16.0) + 12.0);
            let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, open, label));
            if ui.is_rect_visible(rect) {
                let fill = if open {
                    pal.accent
                } else if resp.hovered() {
                    mix(pal.soft, pal.accent, 0.16)
                } else {
                    pal.soft
                };
                let ink = if open {
                    on_fill(pal.accent)
                } else {
                    legible_on(ui.visuals().text_color(), fill)
                };
                let painter = ui.painter();
                crate::gradient::fill_rect(painter, rect, 8, fill);
                let icon = Rect::from_center_size(
                    pos2(rect.left() + 10.0 + 8.0, rect.center().y),
                    vec2(16.0, 16.0),
                );
                paint_icon(painter, icon, settings_tab_icon(each), ink);
                painter.galley(
                    pos2(icon.right() + 6.0, rect.center().y - g.size().y / 2.0),
                    g,
                    ink,
                );
                focus_ring(ui, &resp, rect, 8);
            }
            if resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                *tab = each;
            }
        }
    });
}

impl App {
    /// The rail and the open page. Replaces the folding list the menu used to be.
    pub(crate) fn render_menu(&mut self, root: &mut egui::Ui) {
        let ctx = &root.ctx().clone();
        // Ctrl+F leads to the search box on the node page.
        if self.focus_search {
            self.menu_page = Some(MenuPage::Node);
        }
        let missing = self.menu_missing_keys();
        self.render_rail(root, !missing.1.is_empty() && missing.0);
        let Some(page) = self.menu_page else {
            return;
        };
        let pal = palette(self.config.theme);
        self.drag_menu_edge(ctx);
        // On a small window this page gives way first: the canvas keeps its room beside the
        // two rails and the right page (as wide as the person chose it: its width drawn
        // last frame let this page take the room back from it as the window grew).
        let results_w = if self.results_open {
            crate::rightpage::chosen_width(
                ctx,
                crate::cards::RESULTS_PANEL_ID,
                crate::cards::RESULTS_START_WIDTH,
            )
            .clamp(
                *crate::cards::RESULTS_WIDTH.start(),
                *crate::cards::RESULTS_WIDTH.end(),
            )
        } else {
            0.0
        };
        let (widest, _) = crate::rightpage::page_widths(ctx.content_rect().width(), 0.0, results_w);
        let least = *MENU_WIDTH.start();
        let chosen = crate::rightpage::fit_page(ctx, MENU_PANEL_ID, true, 224.0, least, widest);
        let menu = egui::Panel::left(MENU_PANEL_ID)
            .resizable(false)
            .default_size(chosen.clamp(least, widest.max(least)))
            .size_range(least..=widest)
            .frame(hud_panel_frame(pal.result, pal.faint))
            .show(root, |ui| {
                // A child does not grow its parent, so a row that needs more room can never
                // push the panel past the width that was dragged. Each page in a scope of its
                // own: they shared one scroll (the run page opened scrolled as far down as the
                // settings page was), and their widgets' ids, so a field focused on one page
                // was a row on the next (Enter after Ctrl+F and Alt+3 added a node).
                let room = ui.available_rect_before_wrap();
                let mut body = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(room)
                        .id_salt(("menu-page", page)),
                );
                ui.advance_cursor_after_rect(room);
                let _shown = egui::ScrollArea::vertical()
                    .id_salt(("tool-menu-scroll", page))
                    .auto_shrink([false, false])
                    .show(&mut body, |ui| {
                        self.page_header(ui, &pal, page);
                        match page {
                            MenuPage::File => self.page_file(ui, &pal),
                            MenuPage::Run => self.page_run(ui, &pal, &missing),
                            MenuPage::View => self.page_view(ui, &pal),
                            MenuPage::Node => self.page_node(ui, &pal),
                            MenuPage::Settings => self.page_settings(ui, &pal),
                        }
                    });
                // How tall and wide the page is against the room it has, for the tests that
                // every page fits a default window and the narrowest menu.
                #[cfg(test)]
                ui.ctx().data_mut(|d| {
                    d.insert_temp(
                        egui::Id::unique(MENU_FIT_ID),
                        (
                            _shown.content_size.y,
                            _shown.inner_rect.height(),
                            _shown.content_size.x,
                            _shown.inner_rect.width(),
                        ),
                    )
                });
            });
        crate::rightpage::keep_choice(ctx, MENU_PANEL_ID, chosen);
        self.menu_edge_grip(ctx, menu.response.rect);
    }

    /// Whether a key is needed at all, and the ones the ON nodes lack.
    fn menu_missing_keys(&self) -> (bool, Vec<Need>) {
        let on_ids: Vec<usize> = self
            .nodes
            .iter()
            .filter(|n| n.enabled)
            .map(|n| n.id)
            .collect();
        let mut missing = self.missing_needs(&on_ids);
        // The default provider answers the blueprint and the AI analysis too, with or
        // without ON nodes: no key for it is never "key OK".
        let default = Need::Ai(self.config.provider);
        if !self.has_key(default) && !missing.contains(&default) {
            missing.insert(0, default);
        }
        let needs_key = self.config.provider.bills() || self.needs_a_key();
        (needs_key, missing)
    }

    /// The icon rail: the logo, then one button per page.
    fn render_rail(&mut self, root: &mut egui::Ui, key_alert: bool) {
        let pal = palette(self.config.theme);
        let fill = mix(pal.menu, pal.accent, if pal.dark { 0.12 } else { 0.18 });
        let running = self.batch.is_active() || !self.pending.is_empty();
        let under = root.painter().add(egui::Shape::Noop);
        let (fill, grad) = match crate::gradient::here(root.ctx()) {
            Some(g) => (Color32::TRANSPARENT, Some(g)),
            None => (fill, None),
        };
        let rail = egui::Panel::left(RAIL_PANEL_ID)
            .resizable(false)
            .exact_size(RAIL_W)
            .frame(
                egui::Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(1.0, pal.faint))
                    .inner_margin(Margin::symmetric(5, 8)),
            )
            .show(root, |ui| {
                ui.vertical_centered(|ui| {
                    logo_plate(ui, pal.accent, "S");
                });
                ui.add_space(10.0);
                // The pages, then settings at the rail's foot (above it, a short window
                // scrolls the pages; settings stay in sight).
                let foot = 50.0 + ui.spacing().item_spacing.y;
                egui::ScrollArea::vertical()
                    .id_salt("tool-rail-scroll")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .max_height((ui.available_height() - foot).max(50.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for page in MenuPage::ALL {
                            if page != MenuPage::Settings {
                                self.rail_page(ui, &pal, fill, page, (running, key_alert));
                            }
                        }
                    });
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                    self.rail_page(ui, &pal, fill, MenuPage::Settings, (running, key_alert));
                });
            });
        if let Some(g) = grad {
            let shape = g.shape(rail.response.rect, 0.0, 0.0, 1.0);
            root.painter().set(under, shape);
        }
    }

    /// One page's button on the rail, with its dot, opening or folding the page.
    fn rail_page(
        &mut self,
        ui: &mut egui::Ui,
        pal: &Palette,
        fill: Color32,
        page: MenuPage,
        (running, key_alert): (bool, bool),
    ) {
        let badge = match page {
            // A run held by the cost cap, or a canvas to trust, waits on the run page for
            // an answer.
            MenuPage::Run if !self.run_alerts().is_empty() => Some(warn_ink(ui)),
            MenuPage::Run => running.then_some(pal.accent),
            MenuPage::Settings => key_alert.then(|| warn_ink(ui)),
            _ => None,
        };
        let open = self.menu_page == Some(page);
        if self.rail_item(ui, pal, fill, page, open, badge).clicked() {
            self.menu_page = if open { None } else { Some(page) };
        }
    }

    fn rail_item(
        &self,
        ui: &mut egui::Ui,
        pal: &Palette,
        rail: Color32,
        page: MenuPage,
        open: bool,
        badge: Option<Color32>,
    ) -> egui::Response {
        let lang = self.config.lang;
        let label = page.label(lang);
        let button = RailButton {
            icon: page.icon(),
            label,
            text: label,
            open,
            dim: false,
            badge,
        };
        let resp = button.show(ui, pal, rail);
        let mut tip = page.hint(lang).to_string();
        if let Some(key) = self.keys.map.keys_of(Cmd::Page(page)).first() {
            tip = format!("{tip} · {}", key.shown());
        }
        if page == MenuPage::Run {
            for alert in self.run_alerts() {
                tip = format!("{tip}\n{alert}");
            }
        }
        if open {
            tip = format!("{tip}\n{}", t(lang, "다시 누르면 페이지를 접습니다"));
        }
        resp.on_hover_text(tip)
            .on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    /// The page's title on one line, as on the right page. The document's name, the counts
    /// and the key are on the pages they belong to: above every page they took 150 to 200 px.
    fn page_header(&self, ui: &mut egui::Ui, pal: &Palette, page: MenuPage) {
        let lang = self.config.lang;
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
            crate::gradient::header_icon(ui, rect, page.icon(), pal.accent);
            // Cut with "…" (the whole on hover): a long name ran past the narrow page.
            ui.add(
                egui::Label::new(bold(
                    RichText::new(page.label(lang)).size(TEXT_SECTION + 2.0),
                ))
                .truncate(),
            );
        });
        hud_rule(ui, pal.accent);
    }

    /// The keys bound to a command, as a row's value.
    fn keys_of(&self, cmd: Cmd) -> String {
        crate::commands::chords_shown(self.keys.map.keys_of(cmd))
    }

    /// A hint that names the first key of `cmd`, with its others after it.
    fn with_other_keys(&self, hint: &str, cmd: Cmd) -> String {
        let others = self.keys.map.keys_of(cmd).get(1..).unwrap_or_default();
        others
            .iter()
            .fold(hint.to_string(), |s, c| format!("{s} · {}", c.shown()))
    }

    fn page_file(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        // The document being worked on.
        if self.config.doc_path.is_empty() {
            ui.add(egui::Label::new(subtle(t(lang, "저장하지 않은 새 문서"))).truncate());
        } else {
            let name = crate::state::doc_name(std::path::Path::new(&self.config.doc_path));
            let mark = if self.doc_dirty { "• " } else { "" };
            ui.add(egui::Label::new(bold(RichText::new(format!("{mark}{name}")))).truncate())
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
        menu_section(ui, t(lang, "문서"));
        let save = self.keys_of(Cmd::Save);
        if MenuRow::new(Icon::Save, t(lang, "저장"))
            .value(&save)
            .tip(t(
                lang,
                "문서 파일에 저장합니다 (처음이면 위치를 묻습니다) · Ctrl+S",
            ))
            .show(ui, pal)
            .clicked()
        {
            self.save_document();
        }
        let save_as = self.keys_of(Cmd::SaveAs);
        if MenuRow::new(Icon::SaveAs, t(lang, "다른 이름으로"))
            .value(&save_as)
            .tip(t(lang, "다른 파일로 저장 · Ctrl+Shift+S"))
            .show(ui, pal)
            .clicked()
        {
            self.ask_save_as();
        }
        let open = self.keys_of(Cmd::Open);
        if MenuRow::new(Icon::Open, t(lang, "열기"))
            .value(&open)
            .tip(t(lang, "저장된 파일 열기 · Ctrl+O"))
            .show(ui, pal)
            .clicked()
        {
            self.open_file_dialog();
        }
        if MenuRow::new(Icon::NewPage, t(lang, "새로 시작"))
            .tip(t(lang, "캔버스를 비우고 새로 시작합니다 (먼저 묻습니다)"))
            .warn()
            .show(ui, pal)
            .clicked()
        {
            self.new_confirm_open = true;
        }
        self.copy_rows(ui, pal);
        self.recent_rows(ui, pal);
        menu_section(ui, t(lang, "공유"));
        // "Import" was the same as "open" under another name.
        if MenuRow::new(Icon::Share, t(lang, "공유용 내보내기 (키 제외)"))
            .tip(t(
                lang,
                "다른 사람에게 줄 JSON 파일: 키·토큰·이 PC의 폴더·기억은 빼고 저장합니다. 지금 문서 파일은 바뀌지 않습니다",
            ))
            .show(ui, pal)
            .clicked()
        {
            self.file_dialogs.ask(FileFor::ExportCanvas, lang);
        }
        if MenuRow::new(Icon::Share, t(lang, "그림·첨부까지 묶어 내보내기 (.zip)"))
            .tip(t(
                lang,
                "캔버스와 거기 쓰인 그림·소리·첨부 파일을 한 파일로 묶습니다. 받은 사람은 열기에서 그 .zip을 고르면 됩니다. 키·토큰·기억은 빠집니다",
            ))
            .show(ui, pal)
            .clicked()
        {
            self.file_dialogs.ask(FileFor::ExportBundle, lang);
        }
        if MenuRow::new(Icon::Picture, t(lang, "캔버스 이미지 저장"))
            .tip(t(
                lang,
                "보이는 캔버스를 그대로 PNG로 · 확대 바·미니맵은 빼고",
            ))
            .show(ui, pal)
            .clicked()
        {
            self.ask_canvas_picture(false);
        }
        if MenuRow::new(Icon::Picture, t(lang, "전체 캔버스 이미지 저장"))
            .tip(t(
                lang,
                "노드·메모·표가 모두 보이게 맞춘 뒤 찍고, 보던 화면으로 돌아옵니다",
            ))
            .show(ui, pal)
            .clicked()
        {
            self.ask_canvas_picture(true);
        }
    }

    /// Whether an answer on the canvas is the demo's, whichever AI is on now.
    pub(crate) fn has_demo_answer(&self) -> bool {
        use crate::store::Provider::Mock;
        self.nodes.iter().any(|n| {
            !n.output.is_empty()
                && match n.made_by {
                    Some(by) => by == Mock,
                    // Answered before that was noted.
                    None => {
                        n.mode.asks_model()
                            && n.last_usage.is_none()
                            && self.node_provider(n) == Mock
                    }
                }
        })
    }

    /// While the demo answers: what that is, and the way to an AI (12-24, E1).
    pub(crate) fn demo_row(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        // Two lines: the page is too narrow for both, and what got cut off was the part to press.
        let both = t(lang, "지금은 데모 답입니다 · AI 연결");
        let (what, go) = both.split_once(" · ").unwrap_or(("", both));
        if !what.is_empty() {
            ui.label(subtle(what));
        }
        if MenuRow::new(Icon::Info, go)
            .value("›")
            .tip(t(
                lang,
                "데모는 키 없이 흐름만 보여 줍니다. 실제 답을 받으려면 Claude·Gemini·OpenAI 등의 키를 넣거나 이 PC의 Ollama를 고르세요.",
            ))
            .show(ui, pal)
            .clicked()
        {
            self.open_ai_settings();
            crate::winreg::Win::Settings.raise(ui.ctx());
        }
    }

    fn page_run(
        &mut self,
        ui: &mut egui::Ui,
        pal: &Palette,
        (needs_key, missing): &(bool, Vec<Need>),
    ) {
        let lang = self.config.lang;
        // What a run would use: how many cards, which AI, and whether it has its key.
        let on_count = self.nodes.iter().filter(|n| n.enabled).count();
        let total = self.nodes.len();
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
            ui.label(subtle(self.config.provider.label(lang)));
            if *needs_key && missing.is_empty() {
                ui.label(
                    RichText::new(t(lang, "● 키 OK"))
                        .size(TEXT_SMALL)
                        .color(legible_on(pal.accent, pal.result)),
                );
            }
        });
        // No key: one row at the top that opens the key box.
        if *needs_key && !missing.is_empty() {
            let names: Vec<&str> = missing.iter().map(|n| n.label(lang)).collect();
            let text = t(lang, "○ 키 없음: {names}").replace("{names}", &names.join(", "));
            if MenuRow::new(Icon::Warn, unmarked(&text))
                .value("›")
                .tip(t(lang, "API 키 설정 열기"))
                .warn()
                .show(ui, pal)
                .clicked()
            {
                self.open_settings_for(missing);
                crate::winreg::Win::Settings.raise(ui.ctx());
            }
        }
        if self.config.provider == crate::store::Provider::Mock {
            self.demo_row(ui, pal);
        }
        ui.add_space(4.0);
        // The one filled button. While anything runs it is the stop button, with the
        // progress right under it. A card running alone is not a batch: "run all" stays
        // (a batch may start beside it), with a stop for what is running under it.
        if self.batch.is_active() {
            let total = self.batch.queue().len();
            let done = self.batch.done_count().min(total);
            let label = t(lang, "■ 중지 ({done}/{total})")
                .replace("{done}", &done.to_string())
                .replace("{total}", &total.to_string());
            if hud_button(ui, &label, STOP_RED)
                .on_hover_text(t(lang, "실행 중인 노드를 모두 취소합니다 · Shift+Esc"))
                .clicked()
            {
                self.cancel_all();
            }
            if self.batch.is_active() {
                let total = self.batch.queue().len().max(1) as f32;
                let done = (self.batch.done_count().min(self.batch.queue().len())) as f32;
                ui.add(
                    egui::ProgressBar::new(done / total)
                        .show_percentage()
                        .animate(true),
                );
            }
        } else {
            if hud_button(ui, t(lang, "▶ ON 전체 실행"), pal.accent)
                .on_hover_text(
                    self.with_other_keys(
                        t(lang, "켜진 노드를 모두 실행 · Ctrl+Enter"),
                        Cmd::RunAll,
                    ),
                )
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
                    t(lang, "■ 중지 ({n}개 실행 중)").replace("{n}", &running.to_string())
                } else {
                    t(lang, "■ 중지 ({n}개 승인 대기)")
                        .replace("{n}", &self.pending.len().to_string())
                };
                if MenuRow::new(Icon::Close, unmarked(&label))
                    .tip(t(lang, "실행 중인 노드를 모두 취소합니다 · Shift+Esc"))
                    .warn()
                    .show(ui, pal)
                    .clicked()
                {
                    self.cancel_all();
                }
            }
        }
        // Run selection: only once there is a selection to run.
        let sel_count = self.selected.len();
        if sel_count > 0 {
            let label = t(lang, "▶ 선택 {n}개 실행").replace("{n}", &sel_count.to_string());
            let keys = self.keys_of(Cmd::RunSelected);
            let tip = if self.batch.is_active() {
                t(lang, "실행이 끝나거나 멈춘 뒤에 시작할 수 있습니다")
            } else {
                t(
                    lang,
                    "선택한 노드만 실행합니다 (Shift+클릭·Shift+드래그로 선택) · Shift+Enter",
                )
            };
            if MenuRow::new(Icon::Play, unmarked(&label))
                .value(&keys)
                .tip(tip)
                .enabled(!self.batch.is_active())
                .show(ui, pal)
                .clicked()
            {
                self.run_selected();
            }
        }
        // A run held by the cost cap, a canvas to trust: under the button they are about.
        self.run_alert_rows(ui);
        menu_section(ui, t(lang, "실행 모드"));
        let prev_mode = self.config.mode;
        let modes = [RunMode::Chain, RunMode::Parallel, RunMode::Sequential];
        let names = [t(lang, "연결 순서"), t(lang, "병렬"), t(lang, "순차")];
        let tips = modes.map(|m| m.hint(lang));
        let items: Vec<(RunMode, &str)> = modes.into_iter().zip(names).collect();
        segmented_with_tips(ui, pal, &mut self.config.mode, &items, &tips);
        if self.config.mode == RunMode::Sequential
            && switch_row(
                ui,
                pal,
                &mut self.config.seq_groups,
                t(lang, "따로 연결된 묶음은 동시에 실행"),
                t(
                    lang,
                    "서로 연결되지 않은 노드 묶음마다 하나씩 동시에 실행합니다. 한 묶음 안에서는 순서대로 하나씩 실행합니다 (실행 슬롯 한도는 그대로).",
                ),
            )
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
            self.status = t(lang, "실행 모드: {}").replace("{}", self.config.mode.label(lang));
            self.mark_dirty();
        }
        menu_section(ui, t(lang, "예약"));
        // Scheduling lives with the button it triggers: a one-line status (next run,
        // countdown) and the editor right below it.
        self.batch_schedule_ui(ui);
        self.run_menu_extras(ui);
    }

    /// The canvas's look. Zoom, the minimap and the results page are not here: the zoom
    /// bar and the right rail have them, and "100%, origin" is on the zoom bar's menu.
    fn page_view(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        menu_section(ui, t(lang, "배경·격자"));
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "배경:"));
            let mut custom_on = matches!(self.config.canvas_bg, CanvasBg::Custom(_));
            let mut custom = match self.config.canvas_bg {
                CanvasBg::Custom(c) => c,
                CanvasBg::Theme => [255, 255, 255],
            };
            let items = [(false, t(lang, "테마")), (true, t(lang, "직접"))];
            if segmented(ui, pal, &mut custom_on, &items) {
                self.config.canvas_bg = if custom_on {
                    CanvasBg::Custom(custom)
                } else {
                    CanvasBg::Theme
                };
                self.mark_dirty();
            }
            if custom_on && egui::color_picker::color_edit_button_srgb(ui, &mut custom).changed() {
                self.config.canvas_bg = CanvasBg::Custom(custom);
                self.mark_dirty();
            }
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "격자:"));
            let styles = [GridStyle::Dots, GridStyle::Lines, GridStyle::None];
            let items: Vec<(GridStyle, &str)> = styles.map(|s| (s, s.label(lang))).to_vec();
            if segmented(ui, pal, &mut self.config.grid, &items) {
                self.mark_dirty();
            }
        });
        if switch_row(
            ui,
            pal,
            &mut self.config.snap_grid,
            t(lang, "격자에 맞추기"),
            t(lang, "놓은 카드를 격자 칸에 맞춥니다"),
        )
        .changed()
        {
            self.mark_dirty();
        }
        menu_section(ui, t(lang, "맵"));
        // Map boundary (board): off by default; when on, cards stay inside it.
        if switch_row(
            ui,
            pal,
            &mut self.config.board_unlimited,
            t(lang, "맵 크기 제한 없음"),
            t(
                lang,
                "켜면 카드를 캔버스 어디에나 둘 수 있습니다. 끄면 아래 크기의 맵 안에 가둡니다.",
            ),
        )
        .changed()
        {
            self.mark_dirty();
        }
        ui.add_enabled_ui(!self.config.board_unlimited, |ui| {
            ui.horizontal_wrapped(|ui| {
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
            })
        });
        menu_section(ui, t(lang, "패널"));
        let widget = self.keys_of(Cmd::Widget);
        let mut tip = t(
            lang,
            "다른 프로그램 위에 떠 있는 작은 창에서 바로 묻거나 노드를 실행하고 결과를 봅니다",
        )
        .to_string();
        let anywhere = &self.config.widget.key;
        if cfg!(windows) && !anywhere.is_empty() && !self.widget.key_taken {
            tip = format!("{tip}\n{}: {anywhere}", t(lang, "어디서나 부르는 키"));
        }
        if MenuRow::new(Icon::Popout, t(lang, "바탕화면 위젯"))
            .value(&widget)
            .tip(&tip)
            .open(self.config.widget.open)
            .show(ui, pal)
            .clicked()
        {
            self.toggle_widget();
        }
    }

    /// Making, finding, arranging and undoing: the make and edit pages held three actions
    /// each, and every one of them is about the cards.
    fn page_node(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        self.make_rows(ui, pal);
        menu_section(ui, t(lang, "검색"));
        let field = ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .desired_width(f32::INFINITY)
                .hint_text(t(lang, "제목·프롬프트·메모·표 검색 (Ctrl+F)")),
        );
        if std::mem::take(&mut self.focus_search) {
            field.request_focus();
            field.scroll_to_me(Some(egui::Align::Center));
        }
        if !self.search.trim().is_empty() {
            self.search_hits_ui(ui);
        }
        menu_section(ui, t(lang, "정렬·접기"));
        let tile = self.keys_of(Cmd::Tile);
        if MenuRow::new(Icon::Grid, t(lang, "바둑판 정렬"))
            .value(&tile)
            .tip(t(lang, "노드를 격자로 가지런히 놓습니다"))
            .show(ui, pal)
            .clicked()
        {
            self.tile_nodes();
        }
        // Five ways to show every card, as icons on one line (their names on hover).
        ui.label(subtle(t(lang, "모든 카드를")));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let all = [
                (Icon::Collapse, t(lang, "모두 접기")),
                (Icon::Expand, t(lang, "모두 펼치기")),
                (Icon::TextFormat, t(lang, "모두 심플")),
                (Icon::Picture, t(lang, "모두 이미지로")),
                (Icon::Sparkle, t(lang, "모두 이미지만")),
            ];
            for (i, (icon, label)) in all.into_iter().enumerate() {
                if icon_button(ui, pal, icon, label).clicked() {
                    match i {
                        0 | 1 => self.fold_all(i == 0),
                        2 => self.run_command(Cmd::SimpleAll, true),
                        3 => self.run_command(Cmd::PictureAll, true),
                        _ => self.run_command(Cmd::ImageOnlyAll, true),
                    }
                }
            }
        });
        let label = format!("{}: {}", t(lang, "새 노드"), t(lang, "심플"));
        let tip = t(lang, "프롬프트만 보기 (심플)");
        if switch_row(ui, pal, &mut self.config.new_simple, &label, tip).changed() {
            self.mark_dirty();
        }
        if self.selected.len() >= 2 {
            ui.label(subtle(t(lang, "선택 정렬:")));
            self.align_buttons(ui);
        }
        self.edit_rows(ui, pal);
    }
    /// What can be put on the canvas: cards, pictures, texts, tables, many at once.
    fn make_rows(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        menu_section(ui, t(lang, "새로 만들기"));
        let new_node = self.keys_of(Cmd::NewNode);
        if MenuRow::new(Icon::AddBox, t(lang, "노드 추가"))
            .value(&new_node)
            .tip(t(lang, "보이는 곳에 새 노드 · Ctrl+N"))
            .show(ui, pal)
            .clicked()
        {
            self.add_node_in_view(self.next_prompt_title(), String::new());
            self.status = t(lang, "새 노드를 추가했습니다. 타이틀바로 이동하세요.").to_string();
        }
        if MenuRow::new(Icon::Picture, t(lang, "이미지 추가"))
            .tip(t(lang, "파일에서 고르기 · 캡처한 화면은 캔버스에서 Ctrl+V"))
            .show(ui, pal)
            .clicked()
        {
            self.file_dialogs
                .ask(crate::filedialog::FileFor::CanvasImage(None), lang);
        }
        if MenuRow::new(Icon::Mic, t(lang, "음성·동영상 파일 추가"))
            .tip(t(
                lang,
                "녹음 파일(wav·mp3·m4a 등)을 골라 받아 적습니다. 카드에 끌어다 놓아도 됩니다",
            ))
            .show(ui, pal)
            .clicked()
        {
            self.file_dialogs
                .ask(crate::filedialog::FileFor::CanvasVoice(None, true), lang);
        }
        if MenuRow::new(Icon::Play, t(lang, "웹 영상 추가"))
            .tip(t(
                lang,
                "유튜브 같은 영상 링크를 넣어 앱에서 보고, 프롬프트로 내용을 분석합니다",
            ))
            .show(ui, pal)
            .clicked()
        {
            self.add_video_node("", None);
        }
        if MenuRow::new(Icon::TextFormat, t(lang, "텍스트 추가"))
            .tip(t(lang, "보이는 곳에 바탕 없는 글 · 캔버스 우클릭으로도"))
            .show(ui, pal)
            .clicked()
        {
            self.add_text_box(None);
        }
        if MenuRow::new(Icon::Grid, t(lang, "표 추가"))
            .tip(t(
                lang,
                "보이는 곳에 3×3 표 · 크기는 캔버스 우클릭에서 고르기",
            ))
            .show(ui, pal)
            .clicked()
        {
            self.add_table_note(None, 3, 3);
        }
        let assist = self.keys_of(Cmd::Assist);
        if MenuRow::new(Icon::Chat, t(lang, "AI 어시스트"))
            .value(&assist)
            .tip(t(
                lang,
                "AI와 대화하면서 노드·프롬프트·연결·설정을 만들고 고칩니다",
            ))
            .open(self.assist.visible())
            .show(ui, pal)
            .clicked()
        {
            self.open_assist();
            crate::winreg::Win::Assist.raise(ui.ctx());
        }
        let samples = crate::samples::BUILTIN.len().to_string();
        if MenuRow::new(Icon::Layers, t(lang, "샘플·보관함"))
            .value(&samples)
            .tip(t(
                lang,
                "바로 쓰는 예시와 저장해 둔 계획, 녹음으로 문서 만들기",
            ))
            .open(self.blueprint_open)
            .show(ui, pal)
            .clicked()
        {
            self.open_library();
            crate::winreg::Win::Blueprint.raise(ui.ctx());
        }
    }

    /// Opens the window of samples and saved plans. What is said there of a plan being made
    /// stays.
    pub(crate) fn open_library(&mut self) {
        self.blueprint_open = true;
        if self.blueprint_job.is_none() {
            self.blueprint_status.clear();
        }
    }

    /// The three nodes that make a document of a recording, brought into view.
    pub(crate) fn lay_recording_doc(&mut self) {
        let [first, ..] = self.add_recording_doc_template(None);
        if let Some(pos) = self.nodes.iter().find(|n| n.id == first).map(|n| n.pos) {
            self.reveal(pos);
        }
    }

    /// Undo, redo, and clearing the outputs.
    fn edit_rows(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        menu_section(ui, t(lang, "기록"));
        // Full rows: side by side, half a page each, "다시 하기" was cut short.
        let (undo, redo) = (self.keys_of(Cmd::Undo), self.keys_of(Cmd::Redo));
        if MenuRow::new(Icon::Undo, t(lang, "되돌리기"))
            .value(&undo)
            .enabled(!self.undo.is_empty())
            .show(ui, pal)
            .clicked()
        {
            self.undo();
        }
        if MenuRow::new(Icon::Redo, t(lang, "다시 하기"))
            .value(&redo)
            .enabled(!self.redo.is_empty())
            .show(ui, pal)
            .clicked()
        {
            self.redo();
        }
        ui.label(subtle(
            t(lang, "되돌릴 수 있는 단계 {n}개").replace("{n}", &self.undo.len().to_string()),
        ));
        menu_section(ui, t(lang, "출력"));
        // Two-step confirmation for clearing outputs
        let clear_armed = self
            .confirm_clear
            .is_some_and(|at| at.elapsed() <= Duration::from_secs(4));
        let label = if clear_armed {
            t(lang, "지우기 확인")
        } else {
            t(lang, "출력 지우기")
        };
        if MenuRow::new(Icon::Trash, label)
            .tip(t(lang, "모든 노드의 출력을 지웁니다 (두 번 눌러 확인)"))
            .warn()
            .show(ui, pal)
            .clicked()
        {
            if clear_armed {
                self.push_undo();
                let had = self.has_results();
                for node in self.nodes.iter_mut() {
                    node.output.clear();
                }
                self.analysis_follows_results(had);
                self.confirm_clear = None;
                self.status = t(lang, "모든 출력을 지웠습니다.").to_string();
                self.mark_dirty();
            } else {
                self.confirm_clear = Some(Instant::now());
                self.status = t(lang, "한 번 더 누르면 지워집니다.").to_string();
            }
        }
    }

    /// The cards with `q` in their title or memo, then those with it in the prompt, then those
    /// with it in the result, each with what its row says. Looked for a few times a second at most on a big canvas: the
    /// prompts of 5,000 cards are a million letters.
    fn card_hits(&self, ctx: &egui::Context, q: &str) -> std::sync::Arc<Vec<(usize, String)>> {
        const EVERY: f64 = 0.3;
        type Kept = (String, usize, f64, std::sync::Arc<Vec<(usize, String)>>);
        let id = egui::Id::unique("menu-search-hits");
        let now = ctx.input(|i| i.time);
        if self.nodes.len() > 500
            && let Some((of, cards, at, hits)) = ctx.data(|d| d.get_temp::<Kept>(id))
            && of == q
            && cards == self.nodes.len()
            && now - at < EVERY
        {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(EVERY));
            return hits;
        }
        let has = |text: &str| crate::node::find_words(text, q).is_some();
        let around = |text: &str, at: usize| {
            let from = text[..at].rfind('\n').map_or(0, |i| i + 1);
            let line = text[from..].lines().next().unwrap_or("");
            // A long line is shown from a little before the word: its beginning alone looked
            // like no hit at all.
            let before = text[from..at].chars().count();
            let skip = if before > 40 { before - 20 } else { 0 };
            let shown: String = line.chars().skip(skip).take(200).collect();
            shown.trim().to_string()
        };
        let result = t(self.config.lang, "결과");
        let (mut hits, mut inside, mut answers) = (Vec::new(), Vec::new(), Vec::new());
        for n in &self.nodes {
            if has(&n.title) || has(&n.memo) {
                hits.push((n.id, n.title.clone()));
            } else if let Some(at) = crate::node::find_words(&n.prompt, q) {
                let line = around(&n.prompt, at.start);
                inside.push((n.id, format!("{}: {line}", n.title)));
            } else if let Some(at) = crate::node::find_words(&n.output, q) {
                let line = around(&n.output, at.start);
                answers.push((n.id, format!("{} · {result}: {line}", n.title)));
            }
        }
        hits.append(&mut inside);
        hits.append(&mut answers);
        let hits = std::sync::Arc::new(hits);
        let kept: Kept = (q.to_string(), self.nodes.len(), now, hits.clone());
        ctx.data_mut(|d| d.insert_temp(id, kept));
        hits
    }

    /// The notes and table cells with `q` in them: the first `SEARCH_ROWS`, and how many there
    /// are. A table's hits are its cells, each taken to; a note's, the line found. When that
    /// took long (tables and texts have no limit), it is not done again at every frame.
    fn note_hits(&self, ctx: &egui::Context, q: &str) -> std::sync::Arc<(Vec<NoteHit>, usize)> {
        /// Seconds: looking that takes less is done anew.
        const SLOW: f64 = 0.005;
        type Kept = (String, f64, std::sync::Arc<(Vec<NoteHit>, usize)>);
        let id = egui::Id::unique("menu-search-note-hits");
        let now = ctx.input(|i| i.time);
        if let Some((of, until, hits)) = ctx.data(|d| d.get_temp::<Kept>(id))
            && of == q
            && now < until
        {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(until - now));
            return hits;
        }
        let start = Instant::now();
        let lang = self.config.lang;
        let has = |text: &str| crate::node::find_words(text, q).is_some();
        let (mut hits, mut found) = (Vec::<NoteHit>::new(), 0);
        for n in &self.notes {
            if let Some(table) = n.table.as_ref().filter(|_| n.is_table()) {
                for (r, row) in table.rows.iter().enumerate() {
                    for (c, cell) in row.iter().enumerate().filter(|(_, cell)| has(cell)) {
                        found += 1;
                        if hits.len() < SEARCH_ROWS {
                            let line = cell.lines().find(|l| has(l)).unwrap_or(cell);
                            let kind = t(lang, "표:").to_string();
                            hits.push((Some((n.id, r, c)), n.pos, kind, shown_line(line)));
                        }
                    }
                }
                continue;
            }
            if let Some(line) = n.text.lines().find(|l| has(l)) {
                let kind = if n.is_text_box() {
                    "텍스트:"
                } else {
                    "메모:"
                };
                found += 1;
                if hits.len() < SEARCH_ROWS {
                    hits.push((None, n.pos, t(lang, kind).to_string(), shown_line(line)));
                }
            }
        }
        let hits = std::sync::Arc::new((hits, found));
        let took = start.elapsed().as_secs_f64();
        if took > SLOW {
            let kept: Kept = (q.to_string(), now + took * 20.0, hits.clone());
            ctx.data_mut(|d| d.insert_temp(id, kept));
        } else {
            ctx.data_mut(|d| d.remove::<Kept>(id));
        }
        hits
    }

    /// What the search box finds: cards by title, memo, prompt or result, then notes and table cells.
    fn search_hits_ui(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        let q = self.search.trim().to_lowercase();
        let hits = self.card_hits(ui.ctx(), &q);
        let (note_hits, in_notes) = &*self.note_hits(ui.ctx(), &q);
        let room = SEARCH_ROWS.saturating_sub(hits.len());
        egui::ScrollArea::vertical()
            .id_salt("menu-search-hits")
            .max_height(SEARCH_LIST_H)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (id, title) in hits.iter().take(SEARCH_ROWS) {
                    if ui
                        .add(egui::Button::new(title).truncate())
                        .on_hover_text(title)
                        .clicked()
                    {
                        self.focus_node(*id);
                    }
                }
                for (cell, pos, kind, line) in note_hits.iter().take(room) {
                    let label = format!("{kind} {}", line.trim());
                    if ui
                        .add(egui::Button::new(label).truncate())
                        .on_hover_text(line)
                        .clicked()
                    {
                        match cell {
                            Some((id, r, c)) => self.reveal_cell(*id, *r, *c),
                            None => self.reveal(*pos),
                        }
                    }
                }
            });
        let found = hits.len() + in_notes;
        if found == 0 {
            ui.label(subtle(t(lang, "일치하는 항목 없음")));
        } else if found > SEARCH_ROWS {
            ui.label(subtle(
                t(lang, "외 {n}개 — 검색어를 더 입력하세요")
                    .replace("{n}", &(found - SEARCH_ROWS).to_string()),
            ));
        }
    }

    fn page_settings(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        menu_section(ui, t(lang, "설정 열기"));
        for tab in SettingsTab::ALL {
            let open = self.show_settings && self.settings_tab == tab;
            if MenuRow::new(settings_tab_icon(tab), tab.label(lang))
                .value("›")
                .tip(settings_tab_summary(tab, lang))
                .open(open)
                .show(ui, pal)
                .clicked()
            {
                self.settings_tab = tab;
                self.show_settings = true;
                crate::winreg::Win::Settings.raise(ui.ctx());
            }
        }
        menu_section(ui, t(lang, "앱"));
        if MenuRow::new(Icon::Info, t(lang, "정보"))
            .value("›")
            .tip(t(lang, "버전·라이선스·오픈 소스 고지"))
            .open(self.show_about)
            .show(ui, pal)
            .clicked()
        {
            self.show_about = true;
            crate::winreg::Win::About.raise(ui.ctx());
        }
        for (icon, cmd, hint) in [
            (
                Icon::Sparkle,
                Cmd::Palette,
                t(lang, "명령이나 노드 이름을 입력하세요"),
            ),
            (
                Icon::Keyboard,
                Cmd::Shortcuts,
                t(lang, "키보드로 하는 모든 동작"),
            ),
        ] {
            let keys = self.keys_of(cmd);
            let open = cmd == Cmd::Shortcuts && self.shortcuts_open;
            if MenuRow::new(icon, &cmd.title(lang))
                .value(&keys)
                .tip(hint)
                .open(open)
                .show(ui, pal)
                .clicked()
            {
                // The shortcut list open behind another window comes forward; the
                // command alone shut it.
                if open {
                    crate::winreg::Win::Shortcuts.raise(ui.ctx());
                } else {
                    self.run_command(cmd, false);
                }
            }
        }
    }
}

/// A label without the mark it starts with ("▶ ", "■ ", "○ "): on a row the icon is the mark.
pub(crate) fn unmarked(label: &str) -> &str {
    label.trim_start_matches(['▶', '■', '○', '●']).trim_start()
}
