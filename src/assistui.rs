//! The assistant's widget (`assist.rs`): a round button on the canvas, and the conversation
//! in a window over the canvas or in one of its own that stays above other programs.

use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{
    self, Color32, CornerRadius, Key, Margin, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2,
};

use crate::assist::{Did, Job, Mark, Turn, Why, nodes_so_far, words_so_far};
use crate::gui::{
    Icon, Weight, focus_ring, icon_button, paint_icon, switch_row, toggle_chip, weighted_button,
};
use crate::i18n::t;
use crate::state::App;
use crate::store::Provider;
use crate::theme::{
    Palette, TEXT_SMALL, bold, err_ink, legible_on, mix, ok_ink, on_fill, palette, subtle,
    subtle_ink, warn_ink,
};

/// The size of the words in the conversation.
const TEXT: f32 = 14.0;
/// The round button's width.
const DOT: f32 = 46.0;
/// The widget's first size.
const SIZE: [f32; 2] = [392.0, 580.0];
/// The smallest it can be made.
const MIN: [f32; 2] = [320.0, 320.0];
/// How long "press again" stays armed.
const ARMED: Duration = Duration::from_secs(4);

/// What was pressed in the conversation, done once it is drawn.
enum Act {
    Go(usize),
    Settle(u64, bool),
    /// Look at a held answer's new nodes in the window of plans.
    Plan(u64),
    Delete(u64, bool),
    /// The person's text for a place in the turn's cards.
    Fill(u64, String, String),
    Run(u64, bool),
    Back(u64),
    Copy(String),
    Retry(u64),
    Say(String),
    /// Puts the words in the message box, to be finished by the person.
    Write(String),
    Connect,
    Send,
    Stop,
    /// Stops the run on the canvas.
    StopRun,
    Deselect,
    Clear,
    Move,
    /// The person knows this canvas from elsewhere.
    Trust,
}

/// What was picked in a menu of AIs.
pub(crate) enum AiPick {
    /// None: the app's own.
    Ai(Option<Provider>),
    Settings,
}

/// Enter by itself was pressed: it sends, where Shift+Enter makes a new line.
pub(crate) fn plain_enter(i: &egui::InputState) -> bool {
    i.events.iter().any(|e| {
        matches!(
            e,
            egui::Event::Key {
                key: Key::Enter,
                pressed: true,
                modifiers,
                ..
            } if !modifiers.any()
        )
    })
}

/// What a press on a suggestion does: on an empty canvas it is a beginning to be filled in
/// (its topic, whose minutes), else it says all there is to say.
fn idea_act(text: &str, empty_canvas: bool) -> Act {
    if empty_canvas {
        Act::Write(text.to_string())
    } else {
        Act::Say(text.to_string())
    }
}

impl App {
    /// Esc with the pointer on the widget closes it; anywhere else Esc is the canvas's.
    pub(crate) fn assist_takes_esc(&self, ctx: &egui::Context) -> bool {
        self.assist.open
            && !self.assist.window
            && !self.modal_open()
            && ctx.pointer_hover_pos().is_some_and(|p| {
                ctx.layer_id_at(p)
                    .is_some_and(|l| l.id == egui::Id::unique(crate::winreg::Win::Assist.id()))
            })
    }

    /// The round button at the canvas's bottom right, above the minimap: opens the widget,
    /// shows that an answer is being written, and that one came.
    pub(crate) fn render_assist_dot(&mut self, ctx: &egui::Context) {
        if self.shooting || !self.config.assist.button || self.assist.visible() || self.modal_open()
        {
            return;
        }
        let Some(cr) = self.central_rect.filter(|c| c[2] - c[0] > 160.0) else {
            return;
        };
        let lang = self.config.lang;
        let pal = palette(self.config.theme);
        // `minimap_rect` is the map alone; its frame and title go above that.
        let map = self
            .minimap_rect
            .and_then(|_| ctx.memory(|m| m.area_rect(egui::Id::unique("minimap"))));
        let bottom = map.map_or(cr[3] - 14.0, |m| m.top() - 10.0);
        let at = pos2(cr[2] - 14.0 - DOT, (bottom - DOT).max(cr[1] + 8.0));
        let busy = self.assist.job.as_ref().map(|j| j.started.elapsed());
        let unread = self.assist.unread;
        let shown = egui::Area::new(egui::Id::unique("assist-dot"))
            .order(egui::Order::Foreground)
            .fixed_pos(at)
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(vec2(DOT, DOT), Sense::click());
                resp.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, t(lang, "AI 어시스트"))
                });
                let p = ui.painter();
                let grow = if resp.hovered() { 1.5 } else { 0.0 };
                let body = rect.shrink(3.0 - grow);
                let round = CornerRadius::same((body.width() / 2.0) as u8);
                p.add(ui.visuals().popup_shadow.as_shape(body, round));
                crate::gradient::fill_rect(p, body, (body.width() / 2.0) as u8, pal.accent);
                p.circle_stroke(
                    body.center(),
                    body.width() / 2.0,
                    Stroke::new(1.0, mix(pal.accent, pal.window, 0.35)),
                );
                let icon = Rect::from_center_size(body.center(), vec2(21.0, 21.0));
                paint_icon(p, icon, Icon::Chat, on_fill(pal.accent));
                if let Some(t) = busy {
                    turning(p, body.center(), body.width() / 2.0 + 1.5, t, line(&pal));
                }
                if unread {
                    let c = pos2(body.right() - 5.0, body.top() + 5.0);
                    p.circle_filled(c, 6.5, pal.window);
                    p.circle_filled(c, 4.5, err_ink());
                }
                focus_ring(ui, &resp, body, (body.width() / 2.0) as u8);
                resp.on_hover_text(format!(
                    "{} · Ctrl+J\n{}",
                    t(lang, "AI 어시스트"),
                    t(
                        lang,
                        "AI와 대화하면서 노드·프롬프트·연결·설정을 만들고 고칩니다"
                    )
                ))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            });
        let r = shown.response.rect;
        let r = [r.min.x, r.min.y, r.max.x, r.max.y];
        self.overlay_staging.push(r);
        self.assist.dot_staging = Some(r);
        if shown.inner {
            self.open_assist();
        }
    }

    /// Where the cursor is at the end of a frame. The box it left when the widget opened
    /// gets it back when the widget closes on it: the letters typed on were shortcuts for
    /// the selected card (12-24).
    pub(crate) fn assist_cursor(&mut self, ctx: &egui::Context) {
        let mine = egui::Id::unique("assist-input");
        let focused = ctx.memory(|m| m.focused());
        let here = ctx.input(|i| i.focused) && crate::app::text_focused(ctx);
        self.assist.writing_in = focused.filter(|id| *id != mine && here);
        let was_in = std::mem::replace(&mut self.assist.in_box, focused == Some(mine));
        if !self.assist.visible()
            && let Some(id) = self.assist.back_to.take()
            && (was_in || self.assist.in_box)
        {
            ctx.memory_mut(|m| m.request_focus(id));
        }
    }

    /// The widget over the canvas.
    pub(crate) fn render_assist(&mut self, ctx: &egui::Context) {
        let id = crate::winreg::Win::Assist.id();
        let shown = self.assist.open && !self.assist.window && !self.shooting;
        let over = ctx
            .memory(|m| m.area_rect(egui::Id::unique(id)))
            .filter(|_| shown)
            .map(|r| [r.min.x, r.min.y, r.max.x, r.max.y]);
        // What makes way for it, as the minimap does, was drawn before it.
        if over != self.assist.over {
            self.assist.over = over;
            ctx.request_repaint();
        }
        if !shown {
            return;
        }
        let lang = self.config.lang;
        self.stage_modal_rect(ctx, id);
        // At the canvas's bottom right, where its button was; then where it was left.
        let c = self.central_rect.unwrap_or([0.0, 0.0, 1100.0, 700.0]);
        // Taller on a tall one: what an answer did and what it waits for are seen at once.
        let high = c[3] - c[1];
        let h = (high * 0.6).clamp(SIZE[1], 780.0).min(high - 24.0);
        // Narrower on a narrow canvas, so that a card's width is left beside it
        // (`App::clear_view`): on a small screen what it made stood behind it.
        let w = (c[2] - c[0] - 14.0 - 320.0).clamp(MIN[0], SIZE[0]);
        let at = pos2(
            (c[2] - w - 14.0).max(c[0] + 8.0),
            (c[3] - h - 14.0).max(c[1] + 8.0),
        );
        let mut open = true;
        self.assist.on_canvas = true;
        crate::gui::Shell::new(
            "assist-window",
            Icon::Chat,
            t(lang, "AI 어시스트"),
            lang,
            self.config.theme,
        )
        .subtitle(t(lang, "말로 캔버스를 만들고 고칩니다"))
        .size(w, h)
        .min_size(MIN[0], MIN[1])
        .at(at)
        .show(ctx, &mut open, |ui| self.assist_body(ui));
        if !open {
            self.assist.open = false;
        }
    }

    /// The widget in a window of its own: beside other programs, above them when wanted.
    pub(crate) fn render_assist_window(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.assist.on_canvas) || !self.assist.window {
            return;
        }
        let lang = self.config.lang;
        let level = if self.config.assist.on_top {
            egui::WindowLevel::AlwaysOnTop
        } else {
            egui::WindowLevel::Normal
        };
        crate::gui::own_window(
            ctx,
            egui::ViewportId(egui::Id::unique("assist_os_window")),
            egui::ViewportBuilder::default()
                .with_title(t(lang, "AI 어시스트"))
                .with_inner_size([SIZE[0] + 28.0, SIZE[1] + 28.0])
                .with_min_inner_size([340.0, 360.0])
                .with_window_level(level),
            palette(self.config.theme).window,
            |vui, _class| {
                let vctx = &vui.ctx().clone();
                let pal = palette(self.config.theme);
                let inner = crate::liveai::esc_is_inner(vctx);
                egui::CentralPanel::default()
                    .frame(crate::gui::os_frame(pal.window))
                    .show(vui, |ui| self.assist_body(ui));
                if std::mem::take(&mut self.assist.raise) {
                    vctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                let (close, esc) = vctx.input(|i| {
                    (
                        i.viewport().close_requested(),
                        i.key_pressed(egui::Key::Escape),
                    )
                });
                if close || (esc && !inner) {
                    self.assist.window = false;
                }
            },
        );
    }

    /// The conversation and the message box, filling what the window has.
    fn assist_body(&mut self, ui: &mut egui::Ui) {
        let pal = palette(self.config.theme);
        self.assist_follow_doc();
        self.assist.unread = false;
        let mut acts: Vec<Act> = Vec::new();
        // All the room there is, taken at once: a line more under the message box is drawn
        // at the talk's cost, and never makes the window bigger.
        let all = ui.available_rect_before_wrap();
        ui.advance_cursor_after_rect(all);
        let ui = &mut ui.new_child(
            egui::UiBuilder::new()
                .max_rect(all)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        ui.shrink_clip_rect(all.expand(3.0));
        self.assist_toolbar(ui, &pal, &mut acts);
        ui.add_space(4.0);
        // The message box's height as last drawn: the talk takes what is left above it.
        let id = egui::Id::unique("assist-foot");
        let foot: f32 = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(132.0);
        let room = (ui.available_height() - foot).floor().max(48.0);
        self.assist_talk(ui, &pal, room, &mut acts);
        let top = ui.cursor().top();
        self.assist_foot(ui, &pal, &mut acts);
        let used = (ui.min_rect().bottom() - top + ui.spacing().item_spacing.y).ceil();
        if (used - foot).abs() > 0.5 {
            ui.ctx().data_mut(|d| d.insert_temp(id, used));
            ui.ctx().request_discard("assistant's message box measured");
            // The talk moves up by that much on the frame after.
            ui.ctx().request_repaint();
        }
        for act in acts {
            self.assist_do(ui.ctx(), act);
        }
    }

    /// Which AI answers, a new conversation, the widget's place, its switches.
    fn assist_toolbar(&mut self, ui: &mut egui::Ui, pal: &Palette, acts: &mut Vec<Act>) {
        let lang = self.config.lang;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let icons = 3.0 * (28.0 + 2.0) + 6.0;
            let p = self.assist_provider();
            let name = if self.assist_offline() {
                t(lang, "AI 고르기").to_string()
            } else {
                format!("{} · {}", p.short(), self.config.model_for(p))
            };
            let font = egui::FontId::proportional(TEXT_SMALL);
            let w = (ui.available_width() - icons - 34.0).max(60.0);
            let name = crate::gui::cut_text(ui.painter(), &name, w, &font);
            let pick = ui.menu_button(RichText::new(format!("{name} ⏷")).size(TEXT_SMALL), |ui| {
                self.assist_ai_menu(ui);
            });
            pick.response.on_hover_text(t(
                lang,
                "대화에 답할 AI를 고릅니다. 노드가 쓰는 AI는 바뀌지 않습니다.",
            ));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let gear = icon_button(ui, pal, Icon::Gear, t(lang, "어시스트 설정"));
                egui::Popup::menu(&gear)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| self.assist_switches(ui, pal));
                let (icon, label) = if self.assist.window {
                    (Icon::Collapse, t(lang, "캔버스 위로 되돌리기"))
                } else {
                    (Icon::Popout, t(lang, "별도 창으로 (다른 프로그램 위에)"))
                };
                if icon_button(ui, pal, icon, label).clicked() {
                    acts.push(Act::Move);
                }
                if !self.assist.turns.is_empty() {
                    let armed = self
                        .assist
                        .clear_armed
                        .is_some_and(|at| at.elapsed() < ARMED);
                    if armed {
                        let sure = ui.small_button(
                            RichText::new(t(lang, "대화 지우기")).color(warn_ink(ui)),
                        );
                        if sure
                            .on_hover_text(t(lang, "한 번 더 누르면 이 문서의 대화를 지웁니다"))
                            .clicked()
                        {
                            acts.push(Act::Clear);
                        }
                        ui.ctx().request_repaint_after(ARMED);
                    } else if icon_button(ui, pal, Icon::NewPage, t(lang, "새 대화")).clicked() {
                        self.assist.clear_armed = Some(std::time::Instant::now());
                    }
                }
            });
        });
    }

    /// The AIs that can answer.
    fn assist_ai_menu(&mut self, ui: &mut egui::Ui) {
        match self.ai_menu(ui, self.config.assist.provider) {
            Some(AiPick::Ai(to)) => {
                self.config.assist.provider = to;
                self.mark_dirty();
            }
            Some(AiPick::Settings) => self.open_ai_settings(),
            None => {}
        }
    }

    /// The AIs to choose from, `picked` marked (None: the app's own); closes when one is.
    pub(crate) fn ai_menu(&self, ui: &mut egui::Ui, picked: Option<Provider>) -> Option<AiPick> {
        let lang = self.config.lang;
        ui.set_min_width(230.0);
        let own = t(lang, "앱 설정과 같게 ({ai})").replace("{ai}", self.config.provider.short());
        let mut to = None;
        if ui.selectable_label(picked.is_none(), own).clicked() {
            to = Some(AiPick::Ai(None));
        }
        ui.separator();
        for p in Provider::ALL.into_iter().filter(|p| *p != Provider::Mock) {
            let ready = self.provider_ready(p);
            let label = format!("{} · {}", p.short(), self.config.model_for(p));
            let row = ui.add_enabled(ready, egui::Button::selectable(picked == Some(p), label));
            let row = if p == Provider::Local {
                row.on_hover_text(t(
                    lang,
                    "이 PC의 Ollama가 답합니다. 캔버스가 밖으로 나가지 않습니다.",
                ))
            } else {
                row
            };
            if row
                .on_disabled_hover_text(t(
                    lang,
                    "키가 없습니다. 설정에서 키를 넣으면 쓸 수 있습니다.",
                ))
                .clicked()
            {
                to = Some(AiPick::Ai(Some(p)));
            }
        }
        ui.separator();
        if ui.button(t(lang, "AI·모델·키 설정…")).clicked() {
            to = Some(AiPick::Settings);
        }
        if to.is_some() {
            ui.close();
        }
        to
    }

    fn assist_switches(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        ui.set_width(290.0);
        let own_window = self.assist.window;
        let prefs = &mut self.config.assist;
        let mut changed = switch_row(
            ui,
            pal,
            &mut prefs.apply,
            t(lang, "바꾸는 것을 바로 적용"),
            t(
                lang,
                "답이 오면 캔버스를 바로 바꿉니다(되돌리기 한 번으로 취소). 끄면 바꿀 것을 먼저 보여 줍니다. 웹·도구 글을 읽은 답은 켜져 있어도 먼저 보여 줍니다.",
            ),
        )
        .changed();
        changed |= switch_row(
            ui,
            pal,
            &mut prefs.results,
            t(lang, "실행 결과도 함께 보내기"),
            t(
                lang,
                "선택했거나 말에 나온 노드의 최근 결과를 함께 보냅니다. 이 PC의 AI(Ollama)로 만든 결과는 회사 AI로 보내지 않습니다.",
            ),
        )
        .changed();
        changed |= switch_row(
            ui,
            pal,
            &mut prefs.auto_run,
            t(lang, "실행은 묻지 않고 시작"),
            t(
                lang,
                "부탁한 실행을 바로 시작합니다. 파일 저장·전송·코드 실행 노드가 있으면 켜져 있어도 묻습니다. 삭제는 늘 묻습니다.",
            ),
        )
        .changed();
        changed |= switch_row(
            ui,
            pal,
            &mut prefs.button,
            t(lang, "캔버스에 단추 두기"),
            t(lang, "꺼도 Ctrl+J로 열 수 있습니다"),
        )
        .changed();
        if own_window {
            changed |= switch_row(
                ui,
                pal,
                &mut prefs.on_top,
                t(lang, "다른 프로그램 위에 두기"),
                "",
            )
            .changed();
        }
        if changed {
            self.mark_dirty();
        }
    }

    /// The conversation, newest at the bottom.
    fn assist_talk(&mut self, ui: &mut egui::Ui, pal: &Palette, room: f32, acts: &mut Vec<Act>) {
        let to_end = std::mem::take(&mut self.assist.to_end);
        // Taken out while they are drawn: a turn asks the app about its nodes.
        let turns = std::mem::take(&mut self.assist.turns);
        let mut heights = std::mem::take(&mut self.assist.heights);
        let mut read = std::mem::take(&mut self.assist.read);
        let mut area = egui::ScrollArea::vertical()
            .id_salt("assist-talk")
            .max_height(room)
            .min_scrolled_height(room)
            .auto_shrink([false, false])
            .stick_to_bottom(true);
        // A pixel past it: held to the end, it stays there while the answer grows.
        let end = (self.assist.talk - room + 1.0).max(0.0);
        if to_end {
            area = area.vertical_scroll_offset(end);
        }
        let out = area.show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            if turns.is_empty() {
                self.assist_hello(ui, pal, acts);
                return;
            }
            let w = ui.available_width();
            let last = turns.last().map(|t| t.id);
            for turn in &turns {
                let job = self.assist.job.as_ref().filter(|j| j.turn == turn.id);
                // One out of sight takes its room and is not laid out.
                let key = (turn.id, w as u32);
                if let (None, Some(h)) = (job, heights.get(&key)) {
                    let there = Rect::from_min_size(ui.cursor().min, vec2(w, *h));
                    if !ui.is_rect_visible(there) {
                        ui.allocate_space(vec2(w, *h));
                        continue;
                    }
                }
                let blocks = read
                    .entry(turn.id)
                    .or_insert_with(|| Arc::new(crate::filegen::blocks(&turn.answer)))
                    .clone();
                let last = last == Some(turn.id);
                let drawn = ui
                    .scope(|ui| {
                        ui.push_id(turn.id, |ui| {
                            self.turn_ui(ui, pal, turn, &blocks, job, last, acts);
                        });
                    })
                    .response;
                if job.is_none() {
                    heights.insert(key, drawn.rect.height());
                }
            }
        });
        self.assist.talk = out.content_size.y;
        // The answer, and the rows that come with it under the talk, are measured as they are
        // drawn: one try ended a line short, with "undo" under those rows (12-24, on a real
        // window).
        if to_end {
            let at = out.state.clamped_offset().y;
            let short = out.content_size.y - out.inner_rect.height() - at;
            self.assist.to_end = short > 0.5;
            if short > 0.5 || (at - end).abs() > 1.5 {
                ui.ctx().request_discard("the talk goes to its end");
                ui.ctx().request_repaint();
            }
        }
        // An open fold or a longer text changes a height the moment it is drawn again, so
        // only sizes for this width are worth keeping.
        self.assist.heights = heights;
        self.assist.read = read;
        self.assist.turns = turns;
    }

    /// What it is for, before the first message.
    fn assist_hello(&self, ui: &mut egui::Ui, pal: &Palette, acts: &mut Vec<Act>) {
        let lang = self.config.lang;
        ui.add_space(6.0);
        ui.label(bold(RichText::new(t(lang, "무엇을 만들까요?")).size(17.0)));
        ui.add(
            egui::Label::new(subtle(t(
                lang,
                "하고 싶은 일을 말로 적으면 노드와 프롬프트를 만들어 연결합니다. 이미 있는 것을 고치거나, 실패한 까닭을 찾거나, 결과를 요약해 달라고 해도 됩니다.",
            )))
            .wrap(),
        );
        ui.add_space(6.0);
        if self.assist_offline() {
            self.connect_box(ui, pal, acts);
            return;
        }
        for idea in self.assist_ideas() {
            if idea_row(ui, pal, idea).clicked() {
                acts.push(idea_act(idea, self.nodes.is_empty()));
            }
        }
    }

    /// No AI to talk to yet: why, and the way to one.
    fn connect_box(&self, ui: &mut egui::Ui, pal: &Palette, acts: &mut Vec<Act>) {
        let lang = self.config.lang;
        panel(ui, mix(pal.window, pal.accent, 0.08), |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(t(
                        lang,
                        "대화하려면 AI가 필요합니다. 설정에서 Claude·Gemini·OpenAI 등의 키를 넣거나, 이 PC의 Ollama를 고르세요.",
                    ))
                    .size(TEXT),
                )
                .wrap(),
            );
            if weighted_button(ui, pal, t(lang, "AI 연결하기"), Weight::Primary, true).clicked()
            {
                acts.push(Act::Connect);
            }
        });
    }

    /// One message, its answer, what the answer did and what waits for a press.
    #[allow(clippy::too_many_arguments)]
    fn turn_ui(
        &self,
        ui: &mut egui::Ui,
        pal: &Palette,
        turn: &Turn,
        blocks: &[crate::filegen::Block],
        job: Option<&Job>,
        last: bool,
        acts: &mut Vec<Act>,
    ) {
        let lang = self.config.lang;
        asked_bubble(ui, pal, &turn.ask);
        if let Some(job) = job {
            self.writing_ui(ui, pal, job);
            return;
        }
        if !turn.answer.is_empty() {
            crate::reportview::words(ui, pal, TEXT, blocks);
        }
        if let Some(e) = &turn.error {
            mark_line(ui, Icon::Warn, err_ink(), e);
            ui.horizontal(|ui| {
                if last && ui.small_button(t(lang, "다시 시도")).clicked() {
                    acts.push(Act::Retry(turn.id));
                }
                if ui.small_button(t(lang, "AI 설정 열기")).clicked() {
                    acts.push(Act::Connect);
                }
            });
        }
        if !turn.did.is_empty() {
            panel(ui, mix(pal.window, pal.accent, 0.06), |ui| {
                for (i, d) in turn.did.iter().enumerate() {
                    self.did_ui(ui, pal, d, i, acts);
                }
            });
        }
        for note in &turn.notes {
            mark_line(ui, Icon::Info, subtle_ink(), note);
        }
        if let Some(held) = &turn.review {
            panel(ui, mix(pal.window, pal.accent, 0.1), |ui| {
                let why = match held.why {
                    Why::Asked => t(lang, "이렇게 바꿀까요?"),
                    Why::Outside => t(
                        lang,
                        "웹이나 도구에서 온 글을 읽고 낸 제안입니다. 확인하고 적용하세요.",
                    ),
                    Why::Untrusted => t(
                        lang,
                        "다른 곳에서 온 캔버스라 바로 바꾸지 않았습니다. 확인하고 적용하세요.",
                    ),
                };
                ui.add(egui::Label::new(bold(RichText::new(why).size(TEXT))).wrap());
                for (i, d) in held.shown.iter().enumerate() {
                    self.did_ui(ui, pal, d, i, acts);
                }
                ui.horizontal(|ui| {
                    if weighted_button(ui, pal, t(lang, "적용"), Weight::Primary, true).clicked()
                    {
                        acts.push(Act::Settle(turn.id, true));
                    }
                    if weighted_button(ui, pal, t(lang, "버리기"), Weight::Plain, true).clicked()
                    {
                        acts.push(Act::Settle(turn.id, false));
                    }
                    if held.reply.only_adds()
                        && weighted_button(
                            ui,
                            pal,
                            t(lang, "계획 미리보기"),
                            Weight::Plain,
                            self.blueprint_job.is_none(),
                        )
                        .on_hover_text(t(lang, "하나씩 고치거나 뺀 뒤에 추가합니다"))
                        .clicked()
                    {
                        acts.push(Act::Plan(turn.id));
                    }
                    // Said here, where it is in the way: a canvas of plain cards has no line
                    // for it on the run page.
                    if held.why == Why::Untrusted
                        && self.untrusted
                        && weighted_button(ui, pal, t(lang, "이 캔버스 믿기"), Weight::Plain, true)
                            .on_hover_text(t(lang, "노드의 코드와 주소를 확인한 뒤에 누르세요"))
                            .clicked()
                    {
                        acts.push(Act::Trust);
                    }
                });
            });
        }
        let to_fill = self.waiting_ui(ui, pal, turn, acts);
        self.turn_foot(ui, pal, turn, acts);
        // One thing at a time: with these under it, the box for the text was out of sight.
        if last && !to_fill {
            for next in &turn.next {
                if idea_row(ui, pal, next).clicked() {
                    acts.push(Act::Say(next.clone()));
                }
            }
        }
    }

    /// The answer as it is being written.
    fn writing_ui(&self, ui: &mut egui::Ui, pal: &Palette, job: &Job) {
        let lang = self.config.lang;
        let partial = job.partial.lock().map(|p| p.clone()).unwrap_or_default();
        let words = self.told_by_title(&words_so_far(&partial), &job.sent.cards);
        if !words.is_empty() {
            crate::reportview::words(ui, pal, TEXT, &crate::filegen::blocks(&words));
        }
        let made = nodes_so_far(&partial);
        let stage = if made > 0 {
            t(lang, "노드 {n}개째 쓰는 중").replace("{n}", &made.to_string())
        } else if !words.is_empty() {
            t(lang, "답을 쓰는 중").to_string()
        } else if job.looks > 0 {
            t(lang, "노드 전문을 읽는 중").to_string()
        } else {
            t(lang, "캔버스를 읽고 생각하는 중").to_string()
        };
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            let spent = job.started.elapsed();
            turning(ui.painter(), rect.center(), 6.0, spent, line(pal));
            ui.label(subtle(format!(
                "{stage} · {}{}",
                spent.as_secs(),
                t(lang, "초")
            )));
        });
    }

    /// One thing done (or proposed): a press goes to its card; a changed prompt unfolds.
    fn did_ui(&self, ui: &mut egui::Ui, pal: &Palette, d: &Did, i: usize, acts: &mut Vec<Act>) {
        let lang = self.config.lang;
        let icon = match d.mark {
            Mark::Added => Icon::AddBox,
            Mark::Changed => Icon::Pencil,
            Mark::Linked => Icon::Nodes,
            Mark::Removed => Icon::Trash,
            Mark::Opened => Icon::Open,
            Mark::Runs => Icon::Play,
        };
        let there = d.node.filter(|id| self.nodes.iter().any(|n| n.id == *id));
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
            let r = Rect::from_center_size(r.center(), vec2(14.0, 14.0));
            paint_icon(ui.painter(), r, icon, line(pal));
            let text = RichText::new(&d.text).size(TEXT - 1.0);
            match there {
                Some(id) => {
                    let row = egui::Button::new(text)
                        .frame(false)
                        .wrap()
                        .min_size(vec2(0.0, 18.0));
                    if ui
                        .add(row)
                        .on_hover_text(t(lang, "캔버스에서 이 노드 보기"))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        acts.push(Act::Go(id));
                    }
                }
                None => {
                    ui.add(egui::Label::new(text).wrap());
                }
            }
        });
        if !d.lines.is_empty() {
            egui::CollapsingHeader::new(
                subtle(t(lang, "바뀐 줄 보기 ({n})").replace("{n}", &d.lines.len().to_string()))
                    .size(TEXT_SMALL),
            )
            .id_salt(("assist-lines", i))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for l in &d.lines {
                    let ink = if l.starts_with("- ") {
                        err_ink()
                    } else {
                        ok_ink()
                    };
                    ui.add(egui::Label::new(RichText::new(l).size(TEXT_SMALL).color(ink)).wrap());
                }
            });
        }
    }

    /// A box for each place in the answer's cards that waits for a text of the person's own:
    /// what is pasted there goes into the prompt, with no looking for the place on the card.
    /// Whether there is one.
    fn fill_ui(&self, ui: &mut egui::Ui, pal: &Palette, turn: &Turn, acts: &mut Vec<Act>) -> bool {
        let lang = self.config.lang;
        let blanks = self.blanks(&turn.fill);
        for (i, (place, cards)) in blanks.iter().enumerate() {
            let id = fill_box(turn.id, place);
            let kept: Option<String> = ui.data(|d| d.get_temp(id));
            let mut text = kept.unwrap_or_else(|| {
                // The text they gave stands in the first box of a card, not in each.
                let again = blanks[..i].iter().any(|(_, c)| c == cards);
                let given = match again {
                    true => String::new(),
                    false => self.given_for(turn, cards),
                };
                ui.data_mut(|d| d.insert_temp(id, given.clone()));
                given
            });
            panel(ui, mix(pal.window, pal.accent, 0.1), |ui| {
                let note = RichText::new(self.blank_note(place, cards)).size(TEXT);
                let note = ui.add(egui::Label::new(note).wrap());
                let typed = egui::ScrollArea::vertical()
                    .id_salt(id)
                    .max_height(112.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut text)
                                .id(id)
                                .font(egui::FontId::proportional(TEXT))
                                .hint_text(place.trim_matches(['[', ']']))
                                .desired_rows(2)
                                .desired_width(f32::INFINITY),
                        )
                        .labelled_by(note.id)
                    })
                    .inner;
                let ready = !text.trim().is_empty();
                let put = weighted_button(ui, pal, t(lang, "적용"), Weight::Primary, ready);
                if put.clicked() {
                    ui.data_mut(|d| d.remove::<String>(id));
                    acts.push(Act::Fill(turn.id, place.clone(), text));
                } else if typed.changed() {
                    ui.data_mut(|d| d.insert_temp(id, text));
                }
            });
        }
        !blanks.is_empty()
    }

    /// What the answer left to the person: a text of theirs, deleting, and running. Whether
    /// it waits for a text.
    fn waiting_ui(
        &self,
        ui: &mut egui::Ui,
        pal: &Palette,
        turn: &Turn,
        acts: &mut Vec<Act>,
    ) -> bool {
        let lang = self.config.lang;
        let to_fill = self.fill_ui(ui, pal, turn, acts);
        if !turn.delete.is_empty() {
            let names: Vec<&str> = self
                .nodes
                .iter()
                .filter(|n| turn.delete.contains(&n.id))
                .map(|n| n.title.as_str())
                .collect();
            if !names.is_empty() {
                panel(ui, mix(pal.window, warn_ink(ui), 0.1), |ui| {
                    let ask = t(lang, "노드 {n}개를 삭제할까요? {names}")
                        .replace("{n}", &names.len().to_string())
                        .replace("{names}", &crate::state::some_names(&names));
                    ui.add(egui::Label::new(RichText::new(ask).size(TEXT)).wrap());
                    ui.horizontal(|ui| {
                        if weighted_button(ui, pal, t(lang, "삭제"), Weight::Danger, true).clicked()
                        {
                            acts.push(Act::Delete(turn.id, true));
                        }
                        if weighted_button(ui, pal, t(lang, "그대로 두기"), Weight::Plain, true)
                            .clicked()
                        {
                            acts.push(Act::Delete(turn.id, false));
                        }
                    });
                });
            }
        }
        if !turn.run.is_empty() && turn.review.is_none() {
            panel(ui, mix(pal.window, pal.accent, 0.1), |ui| {
                let busy = self.batch.is_active();
                let n = turn.run.len();
                let run = if self.starts_when_pressed_again(&turn.run) {
                    t(lang, "그래도 실행").to_string()
                } else {
                    t(lang, "▶ 실행 ({n}개)").replace("{n}", &n.to_string())
                };
                let check = t(lang, "실행하고 결과 확인");
                let names: Vec<&str> = self
                    .nodes
                    .iter()
                    .filter(|n| turn.run.contains(&n.id))
                    .map(|n| n.title.as_str())
                    .collect();
                // One thing at a time stands out: the text first.
                let weight = if to_fill {
                    Weight::Plain
                } else {
                    Weight::Primary
                };
                ui.horizontal_wrapped(|ui| {
                    if weighted_button(ui, pal, &run, weight, !busy)
                        .on_hover_text(crate::state::some_names(&names))
                        .clicked()
                    {
                        acts.push(Act::Run(turn.id, false));
                    }
                    if weighted_button(ui, pal, check, Weight::Plain, !busy)
                        .on_hover_text(t(
                            lang,
                            "실행이 끝나면 결과를 AI에게 보내 확인하고, 문제가 있으면 고치게 합니다",
                        ))
                        .clicked()
                    {
                        acts.push(Act::Run(turn.id, true));
                    }
                });
                if !turn.run_cost.is_empty() {
                    ui.add(egui::Label::new(subtle(turn.run_cost.clone()).size(TEXT_SMALL)).wrap());
                }
            });
        }
        to_fill
    }

    /// Take back, copy, and what it cost.
    fn turn_foot(&self, ui: &mut egui::Ui, pal: &Palette, turn: &Turn, acts: &mut Vec<Act>) {
        let lang = self.config.lang;
        let back = self.can_take_back(turn);
        if !back && turn.answer.is_empty() && turn.usage.is_none() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if back
                && small_icon(ui, pal, Icon::Undo, t(lang, "되돌리기"))
                    .on_hover_text(t(lang, "이 답이 바꾼 것을 한 번에 되돌립니다"))
                    .clicked()
            {
                acts.push(Act::Back(turn.id));
            }
            if !turn.answer.is_empty()
                && small_icon(ui, pal, Icon::Copy, t(lang, "답 복사")).clicked()
            {
                acts.push(Act::Copy(turn.answer.clone()));
            }
            if let Some(used) = &turn.usage {
                let about = if turn.estimated { "≈ " } else { "" };
                let line = format!(
                    "{about}{} · {}",
                    crate::pricing::format_tokens(used),
                    crate::pricing::format_cost(turn.cost)
                );
                ui.label(subtle(line).size(TEXT_SMALL))
                    .on_hover_text(&turn.model);
            }
        });
    }

    /// The run that is going on: how far it is, and what happens when it ends.
    fn run_strip(&self, ui: &mut egui::Ui, pal: &Palette, acts: &mut Vec<Act>) {
        let follow = self.assist.follow.is_some();
        let more = follow.then(|| t(self.config.lang, "끝나면 결과를 확인합니다"));
        if self.run_progress(ui, pal, more) {
            acts.push(Act::StopRun);
        }
    }

    /// The whole run that is going on: how far it is (`more` is said after it) and its stop.
    /// True when that is pressed.
    pub(crate) fn run_progress(
        &self,
        ui: &mut egui::Ui,
        pal: &Palette,
        more: Option<&str>,
    ) -> bool {
        let crate::state::BatchState::Running {
            queue,
            done,
            failed,
            ..
        } = &self.batch
        else {
            return false;
        };
        let lang = self.config.lang;
        let (done, all) = (done.len(), queue.len().max(1));
        let mut text = t(lang, "실행 중 {done}/{all}")
            .replace("{done}", &done.to_string())
            .replace("{all}", &all.to_string());
        let counts = [
            (failed.len(), "실패 {n}개"),
            (self.waiting_for_person().len(), "승인 대기 {n}개"),
        ];
        for (n, key) in counts.into_iter().filter(|(n, _)| *n > 0) {
            text = format!("{text} · {}", t(lang, key).replace("{n}", &n.to_string()));
        }
        if let Some(more) = more {
            text = format!("{text} · {more}");
        }
        let stop = ui.horizontal(|ui| {
            let stop = ui.small_button(t(lang, "실행 중지")).clicked();
            ui.add(egui::Label::new(subtle(text).size(TEXT_SMALL)).truncate());
            stop
        });
        ui.add(
            egui::ProgressBar::new(done as f32 / all as f32)
                .fill(pal.accent)
                .desired_height(4.0),
        );
        stop.inner
    }

    /// The nodes "this" means in a message: the ones selected on the canvas.
    fn selection_line(&self, ui: &mut egui::Ui, pal: &Palette, acts: &mut Vec<Act>) {
        let ids = self.selected_in_order();
        let names: Vec<&str> = ids
            .iter()
            .filter_map(|id| self.nodes.iter().find(|n| n.id == *id))
            .map(|n| n.title.as_str())
            .collect();
        if names.is_empty() {
            return;
        }
        let lang = self.config.lang;
        let text = t(lang, "선택: {names}").replace("{names}", &crate::state::some_names(&names));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
            let r = Rect::from_center_size(r.center(), vec2(13.0, 13.0));
            paint_icon(ui.painter(), r, Icon::Nodes, line(pal));
            let w = (ui.available_width() - 26.0).max(40.0);
            let font = egui::FontId::proportional(TEXT_SMALL);
            let text = crate::gui::cut_text(ui.painter(), &text, w, &font);
            ui.label(subtle(text).size(TEXT_SMALL)).on_hover_text(t(
                lang,
                "'이 노드'라고 말하면 지금 선택한 노드를 가리킵니다",
            ));
            let clear = ui.add(egui::Button::new(subtle("×")).frame(false));
            clear.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, t(lang, "선택 해제"))
            });
            if clear.on_hover_text(t(lang, "선택 해제")).clicked() {
                acts.push(Act::Deselect);
            }
        });
    }

    /// The run going on, suggestions for this moment, the message box, and a line on what
    /// goes along.
    fn assist_foot(&mut self, ui: &mut egui::Ui, pal: &Palette, acts: &mut Vec<Act>) {
        let lang = self.config.lang;
        let busy = self.assist.job.is_some();
        let offline = self.assist_offline();
        self.run_strip(ui, pal, acts);
        // Suggestions beside the conversation: one row, for what is selected now. Not under
        // those the last answer made itself.
        let said = |t: &Turn| t.error.is_none() && !t.next.is_empty();
        if !self.assist.turns.is_empty() && !busy && !self.assist.turns.last().is_some_and(said) {
            if offline {
                self.connect_box(ui, pal, acts);
            } else if self.assist.input.is_empty() {
                egui::ScrollArea::horizontal()
                    .id_salt("assist-ideas")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            for idea in self.assist_ideas().into_iter().take(3) {
                                if toggle_chip(ui, pal, false, Icon::Sparkle, idea).clicked() {
                                    acts.push(idea_act(idea, self.nodes.is_empty()));
                                }
                            }
                        });
                    });
            }
        }
        self.selection_line(ui, pal, acts);
        if let Some(why) = &self.assist.refused {
            mark_line(ui, Icon::Warn, err_ink(), why);
        }
        let due = std::mem::take(&mut self.assist.send_due);
        let id = egui::Id::unique("assist-input");
        let focused = ui.memory(|m| m.has_focus(id));
        let edge = if focused {
            line(pal)
        } else {
            mix(pal.window, ui.visuals().text_color(), 0.28)
        };
        let fill = ui.visuals().extreme_bg_color;
        egui::Frame::new()
            .fill(fill)
            .stroke(Stroke::new(if focused { 1.6 } else { 1.0 }, edge))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin {
                left: 10,
                right: 6,
                top: 7,
                bottom: 6,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let resp = egui::ScrollArea::vertical()
                    .id_salt("assist-input-scroll")
                    .max_height(112.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.assist.input)
                                .id(id)
                                .frame(egui::Frame::NONE)
                                .font(egui::FontId::proportional(TEXT))
                                .hint_text(t(lang, "만들거나 바꿀 것을 말해 보세요"))
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                // Enter sends; a new line is Shift+Enter.
                                .return_key(egui::KeyboardShortcut::new(
                                    egui::Modifiers::SHIFT,
                                    Key::Enter,
                                )),
                        )
                    })
                    .inner;
                if self.assist.focus > 0 {
                    self.assist.focus -= 1;
                    match self.assist.focus_on {
                        Some(id) => ui.memory_mut(|m| m.request_focus(id)),
                        None => resp.request_focus(),
                    }
                    if self.assist.focus == 0 {
                        self.assist.focus_on = None;
                    }
                    ui.ctx().request_repaint();
                }
                let enter = resp.has_focus() && ui.input(plain_enter);
                if enter && !busy {
                    self.assist.send_due = true;
                    ui.ctx().request_repaint();
                }
                // Up in an empty box brings the last message back, to be sent changed.
                let up = resp.has_focus()
                    && self.assist.input.is_empty()
                    && ui.input(|i| i.key_pressed(Key::ArrowUp));
                if up && let Some(last) = self.assist.turns.last() {
                    self.assist.input = last.ask.clone();
                }
                if due {
                    acts.push(Act::Send);
                }
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Label::new(
                            subtle(t(lang, "Enter 보내기 · Shift+Enter 줄 바꿈")).size(TEXT_SMALL),
                        )
                        .truncate(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if busy {
                            if send_button(ui, pal, Icon::Stop, t(lang, "중지"), true).clicked() {
                                acts.push(Act::Stop);
                            }
                        } else {
                            let ready = !self.assist.input.trim().is_empty() && !offline;
                            if send_button(ui, pal, Icon::Send, t(lang, "보내기"), ready).clicked()
                            {
                                acts.push(Act::Send);
                            }
                        }
                    });
                });
            });
        self.sent_line(ui);
    }

    /// Who gets what with a message, and what the conversation has cost.
    fn sent_line(&self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        if self.assist_offline() {
            return;
        }
        let p = self.assist_provider();
        let what = if p == Provider::Local {
            t(lang, "이 PC의 Ollama가 답합니다").to_string()
        } else if self.config.assist.results {
            t(lang, "{ai}에 보냄: 노드 목록, 관련 노드의 글과 결과").replace("{ai}", p.short())
        } else {
            t(lang, "{ai}에 보냄: 노드 목록, 관련 노드의 글").replace("{ai}", p.short())
        };
        let (sum, unknown) = self.assist.spent();
        let row = vec2(ui.available_width(), 18.0);
        let right = egui::Layout::right_to_left(egui::Align::Center);
        ui.allocate_ui_with_layout(row, right, |ui| {
            // What it cost first, in its corner: the words beside it give way, not the sum.
            if sum > 0.0 {
                let more = if unknown { "+" } else { "" };
                let sum = format!("{}{more}", crate::pricing::format_cost(Some(sum)));
                ui.label(subtle(sum).size(TEXT_SMALL))
                    .on_hover_text(t(lang, "이 대화에 든 금액"));
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(subtle(what).size(TEXT_SMALL)).truncate())
                    .on_hover_text(t(
                        lang,
                        "키와 비밀로 보이는 값은 가려서 보냅니다. 대화는 이 PC에만 저장하고 캔버스 파일에는 넣지 않습니다.",
                    ));
            });
        });
    }

    fn assist_do(&mut self, ctx: &egui::Context, act: Act) {
        let lang = self.config.lang;
        match act {
            Act::Go(id) => {
                self.selected = [id].into_iter().collect();
                self.focus_node(id);
            }
            Act::Settle(id, make) => self.settle_review(id, make),
            Act::Plan(id) => self.review_as_plan(id),
            Act::Delete(id, go) => self.assist_delete(id, go),
            Act::Fill(id, place, text) => self.assist_fill(id, &place, &text),
            Act::Run(id, check) => self.assist_run(id, check),
            Act::Back(id) => self.assist_take_back(id),
            Act::Copy(text) => {
                ctx.copy_text(text);
                self.status = t(lang, "답을 복사했습니다.").to_string();
            }
            Act::Retry(id) => self.assist_retry(id),
            Act::Say(text) => {
                self.assist_say(&text);
            }
            Act::Write(text) => {
                // Under what is being written; another suggestion takes the place of one.
                let now = self.assist.input.trim_end();
                self.assist.input = if now.is_empty() || self.assist_ideas().contains(&now) {
                    text
                } else {
                    format!("{now}\n{text}")
                };
                self.assist.focus = 2;
            }
            Act::Connect => self.open_ai_settings(),
            Act::Send => {
                self.assist_send_input();
                self.assist.focus = 2;
            }
            Act::Stop => {
                self.stop_assist();
                self.assist.focus = 2;
            }
            Act::StopRun => self.cancel_all(),
            Act::Trust => self.trust_canvas(),
            Act::Deselect => self.selected.clear(),
            Act::Clear => self.clear_talk(),
            Act::Move => {
                self.assist.window = !self.assist.window;
                self.assist.open = !self.assist.window;
                self.assist.to_end = true;
                self.assist.focus = 3;
            }
        }
    }

    /// The settings at the AI tab, in front.
    pub(crate) fn open_ai_settings(&mut self) {
        self.show_settings = true;
        self.settings_tab = crate::state::SettingsTab::Model;
    }
}

/// The accent as a line or a small picture on the widget: a gradient's own is a fill, and
/// was hard to see as either.
pub(crate) fn line(pal: &Palette) -> Color32 {
    crate::gradient::Lines::on(pal.accent, &[pal.window]).accent
}

/// An arc going round: something is on its way.
pub(crate) fn turning(p: &egui::Painter, c: egui::Pos2, r: f32, spent: Duration, ink: Color32) {
    let from = spent.as_secs_f32() * 4.2;
    let pts: Vec<egui::Pos2> = (0..=18)
        .map(|i| {
            let a = from + i as f32 / 18.0 * 4.4;
            pos2(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(2.0, ink)));
}

/// What the person said, at the right.
fn asked_bubble(ui: &mut egui::Ui, pal: &Palette, text: &str) {
    let fill = mix(pal.window, pal.accent, 0.17);
    let ink = legible_on(ui.visuals().text_color(), fill);
    let room = ui.available_width();
    let galley = egui::WidgetText::from(RichText::new(text).size(TEXT).color(ink)).into_galley(
        ui,
        Some(egui::TextWrapMode::Wrap),
        (room * 0.86 - 22.0).max(80.0),
        egui::TextStyle::Body,
    );
    let w = galley.size().x + 22.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space((room - w).max(0.0));
        egui::Frame::new()
            .fill(fill)
            .corner_radius(CornerRadius {
                nw: 12,
                ne: 12,
                sw: 12,
                se: 3,
            })
            .inner_margin(Margin::symmetric(11, 7))
            .show(ui, |ui| {
                ui.add(egui::Label::new(galley).selectable(true));
            });
    });
}

/// The box for the text that goes in `place`, under the answer of `turn`.
pub(crate) fn fill_box(turn: u64, place: &str) -> egui::Id {
    egui::Id::unique(("assist-fill", turn, place))
}

/// A tinted box in the conversation, as wide as it.
fn panel(ui: &mut egui::Ui, fill: Color32, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            add(ui);
        });
}

/// A small icon and a wrapped line in its colour.
pub(crate) fn mark_line(ui: &mut egui::Ui, icon: Icon, ink: Color32, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (r, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
        let r = Rect::from_center_size(r.center(), vec2(13.0, 13.0));
        paint_icon(ui.painter(), r, icon, ink);
        ui.add(egui::Label::new(RichText::new(text).size(TEXT - 1.0).color(ink)).wrap());
    });
}

/// Something the person may want to say, as a full-width row.
fn idea_row(ui: &mut egui::Ui, pal: &Palette, text: &str) -> egui::Response {
    let w = ui.available_width();
    let galley = egui::WidgetText::from(RichText::new(text).size(TEXT - 0.5)).into_galley(
        ui,
        Some(egui::TextWrapMode::Wrap),
        (w - 42.0).max(60.0),
        egui::TextStyle::Body,
    );
    let (rect, resp) =
        ui.allocate_exact_size(vec2(w, galley.size().y.max(16.0) + 14.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    if ui.is_rect_visible(rect) {
        let fill = if resp.is_pointer_button_down_on() {
            mix(pal.window, pal.accent, 0.24)
        } else if resp.hovered() {
            mix(pal.window, pal.accent, 0.15)
        } else {
            mix(pal.window, pal.accent, 0.05)
        };
        let p = ui.painter();
        p.rect(
            rect,
            CornerRadius::same(9),
            fill,
            Stroke::new(1.0, mix(pal.window, pal.accent, 0.3)),
            StrokeKind::Inside,
        );
        let icon =
            Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(14.0, 14.0));
        paint_icon(p, icon, Icon::Sparkle, line(pal));
        p.galley(
            pos2(rect.left() + 33.0, rect.center().y - galley.size().y / 2.0),
            galley,
            legible_on(ui.visuals().text_color(), fill),
        );
        focus_ring(ui, &resp, rect, 9);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A quiet button of an icon and a word.
fn small_icon(ui: &mut egui::Ui, pal: &Palette, icon: Icon, label: &str) -> egui::Response {
    let galley = egui::WidgetText::from(RichText::new(label).size(TEXT_SMALL)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 26.0, 22.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if ui.is_rect_visible(rect) {
        let fill = if resp.hovered() {
            mix(pal.window, pal.accent, 0.16)
        } else {
            pal.window
        };
        let ink = legible_on(ui.visuals().text_color(), fill);
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(7), fill);
        let at =
            Rect::from_center_size(pos2(rect.left() + 11.0, rect.center().y), vec2(12.0, 12.0));
        paint_icon(p, at, icon, ink);
        p.galley(
            pos2(rect.left() + 21.0, rect.center().y - galley.size().y / 2.0),
            galley,
            ink,
        );
        focus_ring(ui, &resp, rect, 7);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The round send (or stop) button in the message box.
pub(crate) fn send_button(
    ui: &mut egui::Ui,
    pal: &Palette,
    icon: Icon,
    label: &str,
    enabled: bool,
) -> egui::Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(30.0, 30.0), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let (fill, ink) = if enabled {
            let fill = if resp.hovered() {
                mix(pal.accent, on_fill(pal.accent), 0.14)
            } else {
                pal.accent
            };
            (fill, on_fill(pal.accent))
        } else {
            let fill = mix(pal.window, ui.visuals().text_color(), 0.12);
            (fill, mix(fill, ui.visuals().text_color(), 0.45))
        };
        crate::gradient::fill_rect(p, rect, 15, fill);
        paint_icon(p, rect.shrink(8.5), icon, ink);
        focus_ring(ui, &resp, rect, 15);
    }
    let resp = resp.on_hover_text(label);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}
