//! The left side of the window: an icon rail of the app's functions, and beside it the page
//! of the one picked, laid out as cards and tiles. Pressing the open page's icon again folds
//! the page away and gives the canvas its room.
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Color32, CornerRadius, Margin, Rect, RichText, Sense, Stroke, pos2, vec2,
};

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

/// One page of the left menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum MenuPage {
    File,
    Run,
    Make,
    View,
    Node,
    Edit,
    Settings,
}

/// A search hit among notes: the table cell (note id, row, column) to type in, or none;
/// where the note is; what kind it is; the line found.
type NoteHit = (Option<(usize, usize, usize)>, [f32; 2], String, String);

impl MenuPage {
    pub(crate) const ALL: [MenuPage; 7] = [
        Self::Run,
        Self::File,
        Self::Make,
        Self::Node,
        Self::Edit,
        Self::View,
        Self::Settings,
    ];

    pub(crate) fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::File => t(lang, "파일"),
            Self::Run => t(lang, "실행"),
            Self::Make => t(lang, "만들기"),
            Self::View => t(lang, "화면"),
            Self::Node => t(lang, "노드"),
            Self::Edit => t(lang, "편집"),
            Self::Settings => t(lang, "설정"),
        }
    }

    fn hint(self, lang: Lang) -> &'static str {
        match self {
            Self::File => t(lang, "문서 저장·열기·공유"),
            Self::Run => t(lang, "켜진 노드 실행·예약·비용"),
            Self::Make => t(lang, "노드와 노드 묶음 만들기"),
            Self::View => t(lang, "줌·패널·배경·격자"),
            Self::Node => t(lang, "노드 찾기와 정렬"),
            Self::Edit => t(lang, "되돌리기와 출력 정리"),
            Self::Settings => t(lang, "AI·키·연결과 앱 설정"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::File => Icon::Folder,
            Self::Run => Icon::Play,
            Self::Make => Icon::AddBox,
            Self::View => Icon::Eye,
            Self::Node => Icon::Nodes,
            Self::Edit => Icon::Pencil,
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
                painter.rect_filled(rect, CornerRadius::same(8), fill);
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
            .frame(hud_panel_frame(pal.menu, pal.faint))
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
                egui::ScrollArea::vertical()
                    .id_salt(("tool-menu-scroll", page))
                    .auto_shrink([false, false])
                    .show(&mut body, |ui| {
                        self.page_header(ui, &pal, page, missing);
                        match page {
                            MenuPage::File => self.page_file(ui, &pal),
                            MenuPage::Run => self.page_run(ui, &pal),
                            MenuPage::Make => self.page_make(ui, &pal),
                            MenuPage::View => self.page_view(ui, &pal),
                            MenuPage::Node => self.page_node(ui, &pal),
                            MenuPage::Edit => self.page_edit(ui, &pal),
                            MenuPage::Settings => self.page_settings(ui, &pal),
                        }
                    });
            });
        crate::rightpage::keep_choice(ctx, MENU_PANEL_ID, chosen);
        self.menu_edge_grip(ctx, menu.response.rect);
    }

    /// Whether a key is needed at all, and the providers the ON nodes lack a key for.
    fn menu_missing_keys(&self) -> (bool, Vec<crate::store::Provider>) {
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
        (needs_key, missing)
    }

    /// The icon rail: the logo, then one button per page.
    fn render_rail(&mut self, root: &mut egui::Ui, key_alert: bool) {
        let pal = palette(self.config.theme);
        let fill = mix(pal.menu, pal.accent, if pal.dark { 0.12 } else { 0.18 });
        let running = self.batch.is_active() || !self.pending.is_empty();
        egui::Panel::left(RAIL_PANEL_ID)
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
                egui::ScrollArea::vertical()
                    .id_salt("tool-rail-scroll")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for page in MenuPage::ALL {
                            if page == MenuPage::Settings {
                                ui.add_space(6.0);
                            }
                            let badge = match page {
                                // A run held by the cost cap, or a canvas to trust, waits on
                                // the run page for an answer.
                                MenuPage::Run if !self.run_alerts().is_empty() => {
                                    Some(warn_ink(ui))
                                }
                                MenuPage::Run => running.then_some(pal.accent),
                                MenuPage::Settings => key_alert.then(|| warn_ink(ui)),
                                _ => None,
                            };
                            let open = self.menu_page == Some(page);
                            if self.rail_item(ui, &pal, fill, page, open, badge).clicked() {
                                self.menu_page = if open { None } else { Some(page) };
                            }
                        }
                    });
            });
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
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(vec2(w, 50.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, open, label));
        if ui.is_rect_visible(rect) {
            let fill = if open {
                pal.accent
            } else if resp.is_pointer_button_down_on() {
                mix(rail, pal.accent, 0.35)
            } else if resp.hovered() {
                mix(rail, pal.accent, 0.18)
            } else {
                rail
            };
            let ink = if open {
                on_fill(pal.accent)
            } else {
                legible_on(ui.visuals().text_color(), fill)
            };
            let painter = ui.painter();
            painter.rect_filled(rect, CornerRadius::same(10), fill);
            let icon =
                Rect::from_center_size(pos2(rect.center().x, rect.top() + 17.0), vec2(20.0, 20.0));
            paint_icon(painter, icon, page.icon(), ink);
            // Fitted to the rail: long words (Greek, German, Finnish) ran past it.
            let (text, size) = fit_text(painter, label, rect.width() - 4.0, TEXT_SMALL - 1.0);
            painter.text(
                pos2(rect.center().x, rect.bottom() - 9.0),
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(size),
                ink,
            );
            if let Some(dot) = badge {
                let at = pos2(icon.right() + 3.0, icon.top() + 1.0);
                painter.circle_filled(at, 5.0, if open { on_fill(pal.accent) } else { dot });
            }
            focus_ring(ui, &resp, rect, 10);
        }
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

    /// The page's title, the document's name and the status chips.
    fn page_header(
        &mut self,
        ui: &mut egui::Ui,
        pal: &Palette,
        page: MenuPage,
        (needs_key, missing): (bool, Vec<crate::store::Provider>),
    ) {
        let lang = self.config.lang;
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
            paint_icon(ui.painter(), rect, page.icon(), legible(pal.accent));
            // Cut with "…" (the whole on hover): a long name ran past the narrow page.
            ui.add(
                egui::Label::new(bold(RichText::new(page.label(lang)).size(TEXT_HEADING)))
                    .truncate(),
            );
        });
        ui.label(subtle(page.hint(lang)));
        ui.add_space(4.0);
        // The document being worked on, once it has a file.
        if self.config.doc_path.is_empty() {
            ui.label(brand_title("Symphony Canvas", pal.brand).size(TEXT_SMALL + 1.0));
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
            pill(
                ui,
                self.config.provider.label(lang).to_string(),
                pal.faint,
                legible_on(INK_SUB, pal.faint),
            );
            if ui
                .small_button(t(lang, "AI·키 설정"))
                .on_hover_text(t(lang, "제공자·모델·API 키·MCP 설정 열기"))
                .clicked()
            {
                self.show_settings = true;
                crate::winreg::Win::Settings.raise(ui.ctx());
            }
            // Looks like a button, so it is one: it opens the key box.
            let key_chip = if !needs_key {
                None
            } else if missing.is_empty() {
                Some((t(lang, "● 키 OK").to_string(), pal.accent))
            } else {
                let names: Vec<&str> = missing.iter().map(|p| p.label(lang)).collect();
                Some((
                    t(lang, "○ 키 없음: {names}").replace("{names}", &names.join(", ")),
                    warn_ink(ui),
                ))
            };
            if let Some((text, fill)) = key_chip {
                let chip =
                    egui::Button::new(RichText::new(text).size(TEXT_SMALL).color(on_fill(fill)))
                        .fill(fill)
                        .stroke(Stroke::new(1.0_f32, fill))
                        .corner_radius(10.0);
                if ui
                    .add(chip)
                    .on_hover_text(t(lang, "API 키 설정 열기"))
                    .clicked()
                {
                    self.key_missing = missing.clone();
                    self.open_key_settings();
                    crate::winreg::Win::Settings.raise(ui.ctx());
                }
            }
        });
        hud_rule(ui, pal.accent);
    }

    fn page_file(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        group(ui, pal, t(lang, "문서"), |ui| {
            let items = [
                (Icon::Save, t(lang, "저장"), Tone::Plain),
                (Icon::SaveAs, t(lang, "다른 이름으로"), Tone::Plain),
                (Icon::Open, t(lang, "열기"), Tone::Plain),
                (Icon::NewPage, t(lang, "새로 시작"), Tone::Warn),
            ];
            let labels: Vec<&str> = items.iter().map(|i| i.1).collect();
            tile_rows(ui, &labels, |ui, i, size| {
                let (icon, label, tone) = items[i];
                let resp = tile(ui, pal, size, icon, label, tone, true);
                match i {
                    0 => {
                        if resp
                            .on_hover_text(t(
                                lang,
                                "문서 파일에 저장합니다 (처음이면 위치를 묻습니다) · Ctrl+S",
                            ))
                            .clicked()
                        {
                            self.save_document();
                        }
                    }
                    1 => {
                        if resp
                            .on_hover_text(t(lang, "다른 파일로 저장 · Ctrl+Shift+S"))
                            .clicked()
                        {
                            self.ask_save_as();
                        }
                    }
                    2 => {
                        if resp
                            .on_hover_text(t(lang, "저장된 파일 열기 · Ctrl+O"))
                            .clicked()
                        {
                            self.open_file_dialog();
                        }
                    }
                    _ => {
                        if resp
                            .on_hover_text(t(
                                lang,
                                "캔버스를 비우고 새로 시작합니다 (먼저 묻습니다)",
                            ))
                            .clicked()
                        {
                            self.new_confirm_open = true;
                        }
                    }
                }
            });
        });
        group(ui, pal, t(lang, "공유"), |ui| {
            // "Import" was the same as "open" under another name.
            if action_row(
                ui,
                pal,
                Icon::Share,
                t(lang, "공유용 내보내기 (키 제외)"),
                t(
                    lang,
                    "다른 사람에게 줄 JSON 파일: 키·토큰·이 PC의 폴더·기억은 빼고 저장합니다. 지금 문서 파일은 바뀌지 않습니다",
                ),
                false,
            )
            .clicked()
            {
                self.file_dialogs.ask(FileFor::ExportCanvas, lang);
            }
            ui.add_space(4.0);
            if action_row(
                ui,
                pal,
                Icon::Picture,
                t(lang, "캔버스 이미지 저장"),
                t(lang, "보이는 캔버스를 그대로 PNG로 · 확대 바·미니맵은 빼고"),
                false,
            )
            .clicked()
            {
                self.ask_canvas_picture(false);
            }
            ui.add_space(4.0);
            if action_row(
                ui,
                pal,
                Icon::Picture,
                t(lang, "전체 캔버스 이미지 저장"),
                t(
                    lang,
                    "노드·메모·표가 모두 보이게 맞춘 뒤 찍고, 보던 화면으로 돌아옵니다",
                ),
                false,
            )
            .clicked()
            {
                self.ask_canvas_picture(true);
            }
        });
    }

    fn page_run(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        group(ui, pal, "", |ui| {
            // The one primary button. While anything runs it is the stop button, with the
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
                        t(lang, "■ 중지 ({n}개 실행 중)").replace("{n}", &running.to_string())
                    } else {
                        t(lang, "■ 중지 ({n}개 승인 대기)")
                            .replace("{n}", &self.pending.len().to_string())
                    };
                    if side_button(ui, true, label)
                        .on_hover_text(t(lang, "실행 중인 노드를 모두 취소합니다 · Shift+Esc"))
                        .clicked()
                    {
                        self.cancel_all();
                    }
                }
            }
            // Run selection: only once there is a selection to run.
            let sel_count = self.selected.len();
            if sel_count > 0 {
                let sel_label = t(lang, "▶ 선택 {n}개 실행").replace("{n}", &sel_count.to_string());
                if side_button(ui, !self.batch.is_active(), sel_label)
                    .on_hover_text(t(
                        lang,
                        "선택한 노드만 실행합니다 (Shift+클릭·Shift+드래그로 선택) · Shift+Enter",
                    ))
                    .on_disabled_hover_text(t(lang, "실행이 끝나거나 멈춘 뒤에 시작할 수 있습니다"))
                    .clicked()
                {
                    self.run_selected();
                }
            }
            // A run held by the cost cap, a canvas to trust: under the button they are about.
            self.run_alert_rows(ui);
        });
        group(ui, pal, t(lang, "실행 모드"), |ui| {
            let prev_mode = self.config.mode;
            for mode in [RunMode::Chain, RunMode::Parallel, RunMode::Sequential] {
                if choice_row(ui, pal, self.config.mode == mode, mode.label(lang))
                    .on_hover_text(mode.hint(lang))
                    .clicked()
                {
                    self.config.mode = mode;
                }
            }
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
                self.status = t(lang, "실행 모드: {}").replace("{}", self.config.mode.label(lang));
                self.mark_dirty();
            }
        });
        group(ui, pal, t(lang, "예약"), |ui| {
            // Scheduling lives with the button it triggers: a one-line status (next run,
            // countdown) and the editor right below it.
            self.batch_schedule_ui(ui);
        });
        group(ui, pal, t(lang, "비용·기록"), |ui| {
            self.run_menu_extras(ui);
        });
    }

    fn page_make(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        group(ui, pal, t(lang, "새로 만들기"), |ui| {
            if action_row(
                ui,
                pal,
                Icon::AddBox,
                t(lang, "노드 추가"),
                t(lang, "보이는 곳에 새 노드 · Ctrl+N"),
                false,
            )
            .clicked()
            {
                self.add_node_in_view(
                    t(lang, "프롬프트 {}").replace("{}", &self.next_id.to_string()),
                    String::new(),
                );
                self.status = t(lang, "새 노드를 추가했습니다. 타이틀바로 이동하세요.").to_string();
            }
            ui.add_space(4.0);
            if action_row(
                ui,
                pal,
                Icon::Picture,
                t(lang, "이미지 추가"),
                t(lang, "파일에서 고르기 · 캡처한 화면은 캔버스에서 Ctrl+V"),
                false,
            )
            .clicked()
            {
                self.file_dialogs
                    .ask(crate::filedialog::FileFor::CanvasImage(None), lang);
            }
            ui.add_space(4.0);
            if action_row(
                ui,
                pal,
                Icon::TextFormat,
                t(lang, "텍스트 추가"),
                t(lang, "보이는 곳에 바탕 없는 글 · 캔버스 우클릭으로도"),
                false,
            )
            .clicked()
            {
                self.add_text_box(None);
            }
            ui.add_space(4.0);
            if action_row(
                ui,
                pal,
                Icon::Grid,
                t(lang, "표 추가"),
                t(lang, "보이는 곳에 3×3 표 · 크기는 캔버스 우클릭에서 고르기"),
                false,
            )
            .clicked()
            {
                self.add_table_note(None, 3, 3);
            }
            ui.add_space(4.0);
            if action_row(
                ui,
                pal,
                Icon::Sparkle,
                t(lang, "블루프린트"),
                t(lang, "프롬프트로 노드 여러 개 만들기"),
                self.blueprint_open,
            )
            .clicked()
            {
                self.blueprint_open = true;
                self.blueprint_status.clear();
                crate::winreg::Win::Blueprint.raise(ui.ctx());
            }
            ui.add_space(4.0);
            if action_row(
                ui,
                pal,
                Icon::Mic,
                t(lang, "녹음으로 문서 만들기"),
                t(
                    lang,
                    "음성 → 텍스트 → 회의록 정리 → 워드 저장(문서 폴더) 노드 셋을 연결해 만듭니다",
                ),
                false,
            )
            .clicked()
            {
                let [first, ..] = self.add_recording_doc_template(None);
                if let Some(pos) = self.nodes.iter().find(|n| n.id == first).map(|n| n.pos) {
                    self.reveal(pos);
                }
            }
        });
        group(ui, pal, t(lang, "도움말"), |ui| {
            ui.label(subtle(t(lang, "빈 곳 드래그: 캔버스 이동")));
            ui.label(subtle(t(lang, "타이틀바 드래그: 노드 이동")));
            ui.label(subtle(t(
                lang,
                "노드 입력을 연결하면 출력이 다음 노드로 이어집니다",
            )));
        });
    }

    fn page_view(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        group(ui, pal, t(lang, "패널"), |ui| {
            ui.horizontal_wrapped(|ui| {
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
        });
        group(ui, pal, t(lang, "줌"), |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button("－")
                    .on_hover_text(t(lang, "축소 · Ctrl+−"))
                    .clicked()
                {
                    self.zoom_step(1.0 / 1.2);
                }
                ui.label(
                    RichText::new(format!("{}%", (self.zoom * 100.0).round() as i32))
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
            });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(t(lang, "100%·원점"))
                    .on_hover_text(t(lang, "줌 100%·원점으로 되돌립니다"))
                    .clicked()
                {
                    self.zoom = 1.0;
                    // The view's corner: window (0,0) is under the menu.
                    self.canvas = self.central_rect.map_or([0.0, 0.0], |r| [r[0], r[1]]);
                    self.mark_dirty();
                }
                if ui
                    .button(t(lang, "전체 보기"))
                    .on_hover_text(t(lang, "모든 노드가 들어오게 맞춥니다 · F"))
                    .clicked()
                {
                    self.fit_view();
                }
            });
        });
        group(ui, pal, t(lang, "배경·격자"), |ui| {
            // Canvas background: follow theme or custom color + grid style
            ui.horizontal_wrapped(|ui| {
                ui.label(t(lang, "배경:"));
                let mut bg_theme = matches!(self.config.canvas_bg, CanvasBg::Theme);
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
                    && egui::color_picker::color_edit_button_srgb(ui, &mut custom).changed()
                {
                    self.config.canvas_bg = CanvasBg::Custom(custom);
                    self.mark_dirty();
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(t(lang, "격자:"));
                for style in [GridStyle::Dots, GridStyle::Lines, GridStyle::None] {
                    if ui
                        .selectable_value(&mut self.config.grid, style, style.label(lang))
                        .clicked()
                    {
                        self.mark_dirty();
                    }
                }
            });
            if ui
                .checkbox(&mut self.config.snap_grid, t(lang, "격자에 맞추기"))
                .on_hover_text(t(lang, "놓은 카드를 격자 칸에 맞춥니다"))
                .changed()
            {
                self.mark_dirty();
            }
        });
        group(ui, pal, t(lang, "맵"), |ui| {
            // Map boundary (board): off by default; when on, cards stay inside it.
            if ui
                .checkbox(&mut self.config.board_unlimited, t(lang, "맵 크기 제한 없음"))
                .on_hover_text(t(
                    lang,
                    "켜면 카드를 캔버스 어디에나 둘 수 있습니다. 끄면 아래 크기의 맵 안에 가둡니다.",
                ))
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
        });
    }

    fn page_node(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        group(ui, pal, t(lang, "검색"), |ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .desired_width(f32::INFINITY)
                    .hint_text(t(lang, "제목·메모·표 검색 (Ctrl+F)")),
            );
            if std::mem::take(&mut self.focus_search) {
                field.request_focus();
                field.scroll_to_me(Some(egui::Align::Center));
            }
            if !self.search.trim().is_empty() {
                let q = self.search.trim().to_lowercase();
                let hits: Vec<(usize, String)> = self
                    .nodes
                    .iter()
                    .filter(|n| {
                        n.title.to_lowercase().contains(&q) || n.memo.to_lowercase().contains(&q)
                    })
                    .map(|n| (n.id, n.title.clone()))
                    .collect();
                // A table's hits are its cells, each taken to; a note's, the line found.
                let mut note_hits: Vec<NoteHit> = Vec::new();
                for n in &self.notes {
                    if let Some(table) = n.table.as_ref().filter(|_| n.is_table()) {
                        for (r, row) in table.rows.iter().enumerate() {
                            for (c, cell) in row.iter().enumerate() {
                                if cell.to_lowercase().contains(&q) {
                                    let line = cell
                                        .lines()
                                        .find(|l| l.to_lowercase().contains(&q))
                                        .unwrap_or(cell);
                                    note_hits.push((
                                        Some((n.id, r, c)),
                                        n.pos,
                                        t(lang, "표:").to_string(),
                                        line.to_string(),
                                    ));
                                }
                            }
                        }
                        continue;
                    }
                    let words = n.words();
                    if let Some(line) = words.lines().find(|l| l.to_lowercase().contains(&q)) {
                        let kind = if n.is_text_box() {
                            "텍스트:"
                        } else {
                            "메모:"
                        };
                        note_hits.push((None, n.pos, t(lang, kind).to_string(), line.to_string()));
                    }
                }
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
                let found = hits.len() + note_hits.len();
                if found == 0 {
                    ui.label(subtle(t(lang, "일치하는 항목 없음")));
                } else if found > SEARCH_ROWS {
                    ui.label(subtle(
                        t(lang, "외 {n}개 — 검색어를 더 입력하세요")
                            .replace("{n}", &(found - SEARCH_ROWS).to_string()),
                    ));
                }
            }
        });
        group(ui, pal, t(lang, "정렬·접기"), |ui| {
            let items = [
                (Icon::Grid, t(lang, "바둑판 정렬")),
                (Icon::Collapse, t(lang, "모두 접기")),
                (Icon::Expand, t(lang, "모두 펼치기")),
                (Icon::TextFormat, t(lang, "모두 심플")),
                (Icon::Picture, t(lang, "모두 이미지로")),
                (Icon::Sparkle, t(lang, "모두 이미지만")),
            ];
            let labels: Vec<&str> = items.iter().map(|i| i.1).collect();
            tile_rows(ui, &labels, |ui, i, size| {
                let (icon, label) = items[i];
                let resp = tile(ui, pal, size, icon, label, Tone::Plain, true);
                match i {
                    0 => {
                        if resp
                            .on_hover_text(t(lang, "노드를 격자로 가지런히 놓습니다"))
                            .clicked()
                        {
                            self.tile_nodes();
                        }
                    }
                    3 => {
                        let hint = t(lang, "프롬프트만 보기 (심플)");
                        if resp.on_hover_text(hint).clicked() {
                            self.run_command(Cmd::SimpleAll, true);
                        }
                    }
                    4 => {
                        if resp.on_hover_text(t(lang, "이미지 카드로 보기")).clicked() {
                            self.run_command(Cmd::PictureAll, true);
                        }
                    }
                    5 => {
                        if resp.on_hover_text(t(lang, "이미지만 보기")).clicked() {
                            self.run_command(Cmd::ImageOnlyAll, true);
                        }
                    }
                    _ => {
                        if resp.clicked() {
                            self.fold_all(i == 1);
                        }
                    }
                }
            });
            if self.selected.len() >= 2 {
                ui.label(subtle(t(lang, "선택 정렬:")));
                self.align_buttons(ui);
            }
        });
    }

    fn page_edit(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        group(ui, pal, t(lang, "기록"), |ui| {
            let items = [
                (Icon::Undo, t(lang, "되돌리기"), !self.undo.is_empty()),
                (Icon::Redo, t(lang, "다시 하기"), !self.redo.is_empty()),
            ];
            let labels: Vec<&str> = items.iter().map(|i| i.1).collect();
            tile_rows(ui, &labels, |ui, i, size| {
                let (icon, label, enabled) = items[i];
                let resp = tile(ui, pal, size, icon, label, Tone::Plain, enabled);
                if i == 0 {
                    if resp.on_hover_text(t(lang, "단축키: Ctrl+Z")).clicked() {
                        self.undo();
                    }
                } else if resp.on_hover_text(t(lang, "단축키: Ctrl+Y")).clicked() {
                    self.redo();
                }
            });
            ui.label(subtle(
                t(lang, "되돌릴 수 있는 단계 {n}개").replace("{n}", &self.undo.len().to_string()),
            ));
        });
        group(ui, pal, t(lang, "출력"), |ui| {
            // Two-step confirmation for clearing outputs
            let clear_armed = self
                .confirm_clear
                .is_some_and(|at| at.elapsed() <= Duration::from_secs(4));
            let label = if clear_armed {
                t(lang, "지우기 확인")
            } else {
                t(lang, "출력 지우기")
            };
            let mut clicked = false;
            tile_rows(ui, &[label], |ui, _, size| {
                clicked = tile(ui, pal, size, Icon::Trash, label, Tone::Warn, true)
                    .on_hover_text(t(lang, "모든 노드의 출력을 지웁니다 (두 번 눌러 확인)"))
                    .clicked();
            });
            if clicked {
                if clear_armed {
                    self.push_undo();
                    for node in self.nodes.iter_mut() {
                        node.output.clear();
                    }
                    self.confirm_clear = None;
                    self.status = t(lang, "모든 출력을 지웠습니다.").to_string();
                    self.mark_dirty();
                } else {
                    self.confirm_clear = Some(Instant::now());
                    self.status = t(lang, "한 번 더 누르면 지워집니다.").to_string();
                }
            }
        });
    }

    fn page_settings(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        group(ui, pal, t(lang, "설정 열기"), |ui| {
            for tab in SettingsTab::ALL {
                let open = self.show_settings && self.settings_tab == tab;
                if action_row(
                    ui,
                    pal,
                    settings_tab_icon(tab),
                    tab.label(lang),
                    settings_tab_summary(tab, lang),
                    open,
                )
                .clicked()
                {
                    self.settings_tab = tab;
                    self.show_settings = true;
                    crate::winreg::Win::Settings.raise(ui.ctx());
                }
                ui.add_space(3.0);
            }
        });
        group(ui, pal, t(lang, "앱"), |ui| {
            if action_row(
                ui,
                pal,
                Icon::Info,
                t(lang, "정보"),
                t(lang, "버전·라이선스·오픈 소스 고지"),
                self.show_about,
            )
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
                ui.add_space(3.0);
                let keys = crate::commands::chords_shown(self.keys.map.keys_of(cmd));
                let hint = if keys.is_empty() {
                    hint.to_string()
                } else {
                    format!("{hint} · {keys}")
                };
                if action_row(ui, pal, icon, &cmd.title(lang), &hint, false).clicked() {
                    // The shortcut list open behind another window comes forward; the
                    // command alone shut it.
                    if cmd == Cmd::Shortcuts && self.shortcuts_open {
                        crate::winreg::Win::Shortcuts.raise(ui.ctx());
                    } else {
                        self.run_command(cmd, false);
                    }
                }
            }
        });
    }
}
