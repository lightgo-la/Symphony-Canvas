//! The parts of a card's body, a function each.
//!
//! `render_cards` drew them all itself: 3,195 lines, up to fifteen levels deep, where the
//! formatter gave up on some lines, and the run button was there twice, written differently
//! each time (12-24, E2, F1, F2).

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32};

use crate::cards::{
    LINK_ADD_SEARCH_FROM, LINK_ADD_SHOWN, LINK_ROWS_SHOWN, LateBit, NodeAction, Outcome,
    clock_text, outcome, provider_color, usage_detail,
};
use crate::i18n::{Lang, t};
use crate::node::{NodeMode, PromptNode, is_error_output, short_title};
use crate::nodeopts::{Did, Place, long_text};
use crate::share;
use crate::state::App;
use crate::theme::*;

/// What the cards drawn this frame ask for. Done after the last one, when no node is
/// borrowed any more.
#[derive(Default)]
pub(crate) struct Wants {
    pub actions: Vec<(usize, NodeAction)>,
    /// Changes that need the step to undo taken first.
    pub late: Vec<LateBit>,
    /// Boxes in a card that take the wheel: (card, [x0, y0, x1, y1]) on the screen.
    pub zones: Vec<(usize, [f32; 4])>,
    /// A line for the status bar.
    pub status: Option<String>,
    /// Something is about to change: one step to undo after the loop.
    pub undo: bool,
    /// A text box took the keyboard; was typed in.
    pub armed: bool,
    pub typed: bool,
}

impl Wants {
    /// Takes over what the options of card `id` came to. True when the card changed.
    pub(crate) fn take(&mut self, id: usize, did: Did) -> bool {
        self.armed |= did.armed;
        self.typed |= did.typed;
        self.undo |= did.grabbed;
        self.zones.extend(did.zones.into_iter().map(|z| (id, z)));
        self.late
            .extend(did.edits.into_iter().map(|e| LateBit::Edit(id, e)));
        if did.save_preset {
            self.late.push(LateBit::SavePreset(id));
        }
        if did.keep_prompt {
            self.late.push(LateBit::KeepPrompt(id));
        }
        if did.pick_files {
            self.actions.push((id, NodeAction::PickFiles));
        }
        did.changed
    }

    /// The box's wheel is its own when it holds more than it shows.
    fn wheel_zone<R>(&mut self, id: usize, out: &egui::scroll_area::ScrollAreaOutput<R>) {
        if out.content_size.y > out.inner_rect.height() + 1.0 {
            self.zone(id, out.inner_rect);
        }
    }

    pub fn zone(&mut self, id: usize, r: egui::Rect) {
        self.zones.push((id, [r.min.x, r.min.y, r.max.x, r.max.y]));
    }
}

/// How one card is drawn this frame.
#[derive(Clone, Copy)]
pub(crate) struct Look {
    pub lang: Lang,
    pub pal: Palette,
    /// The zoom its text and boxes are drawn at.
    pub z: f32,
    /// It has a job, which may be a person's answer it waits for.
    pub busy: bool,
    pub waiting: bool,
}

impl Look {
    pub fn running(&self) -> bool {
        self.busy && !self.waiting
    }
}

/// Run, stop, and what else can be asked of a card, in one row right under its prompt: no
/// need to scroll down. True when the card changed.
pub(crate) fn run_row(
    ui: &mut egui::Ui,
    look: &Look,
    node: &mut PromptNode,
    mcp_online: bool,
    linking: bool,
    confirm_delete: &mut Option<(usize, Instant)>,
    wants: &mut Wants,
) -> bool {
    let lang = look.lang;
    let id = node.id;
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        let hint = crate::cards::run_hint(lang, node.enabled, look.waiting, look.busy);
        // "Again" when there is an answer it would replace.
        let label = if node.output.is_empty() {
            t(lang, "▶ 실행")
        } else {
            t(lang, "▶ 재실행")
        };
        let label = egui::RichText::new(label)
            .color(on_fill(look.pal.accent))
            .strong();
        let run = crate::gradient::button(ui, look.pal.accent, |ui, fill| {
            let button = egui::Button::new(label).fill(fill);
            ui.add_enabled(node.enabled && !look.busy, button)
        });
        if run
            .on_hover_text(hint)
            .on_disabled_hover_text(hint)
            .clicked()
        {
            wants.actions.push((id, NodeAction::Run));
        }
        if look.busy
            && ui
                .button(t(lang, "취소"))
                .on_hover_text(t(lang, "진행 중인 작업을 멈춥니다"))
                .clicked()
        {
            wants.actions.push((id, NodeAction::Cancel));
        }
        if !look.running()
            && ui
                .button(t(lang, "심플"))
                .on_hover_text(t(lang, "프롬프트만 보기 (심플)"))
                .clicked()
        {
            node.prompt_only = true;
            changed = true;
        }
        // Off while no MCP server is connected, and says why.
        if ui
            .add_enabled(mcp_online, egui::Button::new(t(lang, "＋ 컨텍스트")))
            .on_hover_text(t(lang, "MCP 도구 결과를 붙입니다"))
            .on_disabled_hover_text(t(lang, "설정에서 MCP 서버를 먼저 연결하세요"))
            .clicked()
        {
            wants.actions.push((id, NodeAction::OpenTools));
        }
        // The rest in one menu: nine buttons of one weight under the run button, all of
        // them also in the right-click menu.
        // It stays open on a press: "delete" asks for a second one, and its other lines close
        // it themselves.
        let stays = egui::containers::menu::MenuConfig::new()
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        egui::containers::menu::MenuButton::new("…")
            .config(stays)
            .ui(ui, |ui| {
                more_menu(ui, lang, node, linking, confirm_delete, wants);
            })
            .0
            .on_hover_text(t(lang, "복제·비교·연결·삭제"));
    });
    changed
}

/// Copy, compare, link and delete.
fn more_menu(
    ui: &mut egui::Ui,
    lang: Lang,
    node: &PromptNode,
    linking: bool,
    confirm_delete: &mut Option<(usize, Instant)>,
    wants: &mut Wants,
) {
    let id = node.id;
    let mut item = |ui: &mut egui::Ui, name: &str, about: &str, action: NodeAction| {
        if ui.button(name).on_hover_text(about).clicked() {
            ui.close();
            wants.actions.push((id, action));
        }
    };
    item(
        ui,
        t(lang, "AI에게 부탁하기…"),
        t(
            lang,
            "이 노드를 고치거나 설명해 달라고 AI 어시스트에 말합니다 · Ctrl+J",
        ),
        NodeAction::AskAi,
    );
    item(
        ui,
        t(lang, "복제"),
        t(lang, "같은 설정으로 복사합니다 · Ctrl+D"),
        NodeAction::Clone,
    );
    if node.mode.takes_feedback() {
        item(
            ui,
            t(lang, "AI 비교"),
            t(
                lang,
                "키가 있는 AI마다 복사해 함께 실행하고, 평가 노드가 점수를 매깁니다",
            ),
            NodeAction::Compare,
        );
    }
    if !node.skills.is_empty() && node.mode.traits().skills {
        item(
            ui,
            t(lang, "스킬 A/B"),
            t(
                lang,
                "스킬 있음/없음으로 함께 실행하고 평가 노드가 점수를 매깁니다 (결과는 benchmark.json)",
            ),
            NodeAction::CompareSkill,
        );
    }
    if node.mode == NodeMode::Judge && !node.output.is_empty() {
        item(
            ui,
            t(lang, "스킬 초안"),
            t(
                lang,
                "우승 답과 평가 기준으로 SKILL.md 초안을 만듭니다 (승인 전에는 쓰이지 않음)",
            ),
            NodeAction::DraftSkill,
        );
    }
    let (name, action) = if linking {
        (t(lang, "연결 취소"), NodeAction::DisarmLink)
    } else {
        (t(lang, "→ 연결"), NodeAction::ArmLink)
    };
    item(
        ui,
        name,
        t(lang, "출력 포트에서 드래그해도 연결됩니다"),
        action,
    );
    ui.separator();
    // Pressed twice within 4 s: one press on the wrong line of a menu deleted a card.
    let armed = matches!(*confirm_delete,
        Some((at_id, at)) if at_id == id && at.elapsed() <= Duration::from_secs(4));
    let delete = if armed {
        let text = egui::RichText::new(t(lang, "삭제 확인"))
            .color(on_fill(STOP_RED))
            .strong();
        egui::Button::new(text).fill(STOP_RED)
    } else {
        egui::Button::new(egui::RichText::new(t(lang, "삭제")).color(err_ink()))
    };
    if ui
        .add(delete)
        .on_hover_text(t(lang, "두 번 누르면 삭제됩니다"))
        .clicked()
    {
        if armed {
            ui.close();
            wants.actions.push((id, NodeAction::Delete));
            *confirm_delete = None;
        } else {
            *confirm_delete = Some((id, Instant::now()));
            wants.status = Some(t(lang, "한 번 더 누르면 삭제됩니다.").to_string());
        }
    }
}

/// The cards this one reads. Linked ones only; another is picked from a list, so a canvas
/// of many nodes does not flood the card with check boxes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn input_rows(
    ui: &mut egui::Ui,
    look: &Look,
    node: &PromptNode,
    peers: &[(usize, String)],
    previews: &HashMap<usize, String>,
    open: &mut HashSet<usize>,
    queries: &mut HashMap<usize, String>,
    wants: &mut Wants,
) {
    let lang = look.lang;
    let id = node.id;
    ui.horizontal(|ui| {
        ui.label(t(lang, "입력 ←"));
        ui.label(subtle(
            t(lang, "연결 {n}개").replace("{n}", &node.link_count().to_string()),
        ));
        let adding = open.contains(&id);
        let label = if adding {
            t(lang, "＋ 추가 닫기")
        } else {
            t(lang, "＋ 추가")
        };
        if ui
            .small_button(label)
            .on_hover_text(t(lang, "연결할 노드를 골라 잇습니다"))
            .clicked()
        {
            if adding {
                open.remove(&id);
            } else {
                open.insert(id);
            }
        }
        if node.link_count() > 0
            && ui
                .small_button(t(lang, "전체 끊기"))
                .on_hover_text(t(lang, "입력 연결을 모두 끊습니다"))
                .clicked()
        {
            wants.actions.push((id, NodeAction::UnlinkAll));
        }
    });
    // Per source: unlink, its title, the start of its answer. Each on one line: long text
    // never stretches the card sideways.
    for src in node.inputs.iter().take(LINK_ROWS_SHOWN) {
        let title = peers
            .iter()
            .find(|(pid, _)| pid == src)
            .map_or_else(|| format!("#{src}"), |(_, title)| title.clone());
        ui.horizontal(|ui| {
            if ui
                .small_button(t(lang, "× 끊기"))
                .on_hover_text(t(lang, "'{title}' 연결을 끊습니다.").replace("{title}", &title))
                .clicked()
            {
                wants.actions.push((id, NodeAction::Unlink(*src)));
            }
            let name = subtle(format!("← {}", short_title(&title)));
            ui.add(egui::Label::new(name).truncate());
            let first = previews
                .get(src)
                .and_then(|p| p.lines().next())
                .unwrap_or("")
                .trim();
            if !first.is_empty() {
                let answer = subtle(format!("→ {}", short_title(first)));
                ui.add(egui::Label::new(answer).truncate());
            }
        });
    }
    more_rows(ui, lang, node.inputs.len());
    for note in node.note_feed.iter() {
        ui.horizontal(|ui| {
            if ui
                .small_button(t(lang, "× 끊기"))
                .on_hover_text(
                    t(lang, "'{title}' 연결을 끊습니다.").replace("{title}", &note.title),
                )
                .clicked()
            {
                let src = crate::notelink::link_id(note.id);
                wants.actions.push((id, NodeAction::Unlink(src)));
            }
            ui.add(egui::Label::new(subtle(format!("← {}", note.title))).truncate());
        });
    }
    if open.contains(&id) {
        add_list(ui, look, node, peers, queries.entry(id).or_default(), wants);
    }
}

/// Says how many of `all` inputs have no row of their own.
pub(crate) fn more_rows(ui: &mut egui::Ui, lang: crate::i18n::Lang, all: usize) {
    if all > LINK_ROWS_SHOWN {
        let more = (all - LINK_ROWS_SHOWN).to_string();
        ui.label(subtle(t(lang, "외 {n}개").replace("{n}", &more)));
    }
}

/// The nodes not linked yet, a button each. A canvas of thousands: narrowed by title, and
/// only the first `LINK_ADD_SHOWN` matches are buttons (4,999 were drawn).
fn add_list(
    ui: &mut egui::Ui,
    look: &Look,
    node: &PromptNode,
    peers: &[(usize, String)],
    query: &mut String,
    wants: &mut Wants,
) {
    let lang = look.lang;
    if peers.len() > LINK_ADD_SEARCH_FROM {
        ui.add(
            egui::TextEdit::singleline(query)
                .hint_text(t(lang, "제목으로 찾기"))
                .desired_width(f32::INFINITY),
        );
    }
    let wanted = query.trim().to_lowercase();
    let linked: HashSet<usize> = node.inputs.iter().copied().collect();
    let free: Vec<&(usize, String)> = peers
        .iter()
        .filter(|(pid, _)| *pid != node.id && !linked.contains(pid))
        .collect();
    let found: Vec<&(usize, String)> = free
        .iter()
        .copied()
        .filter(|(_, title)| wanted.is_empty() || title.to_lowercase().contains(&wanted))
        .collect();
    let list = egui::ScrollArea::vertical()
        .max_height(120.0 * look.z)
        .id_salt(("link-add", node.id))
        .show(ui, |ui| {
            for (pid, title) in found.iter().take(LINK_ADD_SHOWN) {
                if ui
                    .small_button(format!("＋ {}", short_title(title)))
                    .on_hover_text(title)
                    .clicked()
                {
                    let mut all = node.inputs.clone();
                    all.push(*pid);
                    wants.actions.push((node.id, NodeAction::SetInputs(all)));
                }
            }
            if found.len() > LINK_ADD_SHOWN {
                let more = found.len() - LINK_ADD_SHOWN;
                ui.label(subtle(
                    t(lang, "{n}개 더 있습니다. 제목으로 찾아 좁히세요.")
                        .replace("{n}", &more.to_string()),
                ));
            }
            if free.is_empty() {
                ui.label(subtle(t(lang, "더 이을 노드가 없습니다")));
            } else if found.is_empty() {
                ui.label(subtle(t(lang, "맞는 노드가 없습니다")));
            }
        });
    wants.wheel_zone(node.id, &list);
}

/// The fold with everything that can be set on the card. True when the card changed.
pub(crate) fn details(
    ui: &mut egui::Ui,
    look: &Look,
    node: &mut PromptNode,
    place: &Place<'_>,
    accent: Color32,
    memo_format: &mut Option<crate::memofont::MemoTarget>,
    wants: &mut Wants,
) -> bool {
    let lang = look.lang;
    let id = node.id;
    let shown = egui::CollapsingHeader::new(t(lang, "세부 옵션"))
        .id_salt(("node-opts", id))
        .show(ui, |ui| {
            let mut did = Did::default();
            // The names' column: of the card's zoom, and less than half of a narrow card.
            crate::inspector::name_column(ui, lang, look.z, ui.available_width() * 0.45);
            place.files(ui, node, &mut did);
            // Memo: a note for people, shown on the card. Never sent to the model.
            ui.horizontal(|ui| {
                ui.label(t(lang, "메모:"));
                if ui
                    .small_button("Aa")
                    .on_hover_text(t(lang, "글자 서식"))
                    .clicked()
                {
                    *memo_format = Some(crate::memofont::MemoTarget::Card(id));
                }
            });
            let was = node.memo_style.text_before(&node.memo);
            let (memo, zone) = long_text(
                ui,
                place.field("memo"),
                &mut node.memo,
                t(lang, "나만 보는 메모 (모델에 보내지 않음)"),
                6,
            );
            crate::memofont::keep_selection(ui, crate::memofont::MemoTarget::Card(id), &memo);
            if memo.changed() {
                node.memo_style.follow(&was, &node.memo);
            }
            did.armed |= memo.gained_focus();
            did.typed |= memo.changed();
            did.changed |= memo.changed();
            did.zones.extend(zone);
            // Look: accent color, corners, card background
            did.changed |= crate::inspector::look_fields(ui, lang, node, accent, id);
            ui.separator();
            place.agent(ui, node, &mut did);
            place.model(ui, node, &mut did);
            place.inputs(ui, node, &mut did);
            did.changed |= crate::runui::run_policy_fields(ui, lang, node, id);
            if Place::has_role(node) {
                ui.separator();
                place.role(ui, node, &mut did);
            }
            did
        });
    shown.body_returned.is_some_and(|did| wants.take(id, did))
}

/// What was put on the card for it to read (tool results and the like), a line each.
pub(crate) fn context_rows(
    ui: &mut egui::Ui,
    lang: Lang,
    node: &PromptNode,
    open: &mut HashSet<(usize, usize)>,
    wants: &mut Wants,
) {
    // The last first: taking one away moves up those after it.
    let mut gone = Vec::new();
    for (i, block) in node.context.iter().enumerate() {
        let key = (node.id, i);
        let shown = open.contains(&key);
        ui.horizontal(|ui| {
            let name = subtle(format!("[{}]", short_title(&block.source)));
            ui.add(egui::Label::new(name).truncate());
            ui.label(subtle(
                t(lang, "{}자").replace("{}", &block.text.chars().count().to_string()),
            ));
            let label = if shown {
                t(lang, "닫기")
            } else {
                t(lang, "보기")
            };
            if ui.small_button(label).clicked() {
                if shown {
                    open.remove(&key);
                } else {
                    open.insert(key);
                }
            }
            if ui
                .small_button("×")
                .on_hover_text(t(lang, "이 컨텍스트를 지웁니다"))
                .clicked()
            {
                gone.push(i);
            }
        });
        if open.contains(&key) {
            let start = subtle(share::truncate_chars(&block.text, 400));
            ui.add(egui::Label::new(start).wrap().selectable(true));
        }
    }
    for i in gone.into_iter().rev() {
        wants.late.push(LateBit::RemoveCtx(node.id, i));
    }
}

/// How the last run ended, as a badge.
fn status_badge(ui: &mut egui::Ui, look: &Look, node: &PromptNode) {
    let lang = look.lang;
    let strong = |ui: &mut egui::Ui, text: &str, color: Color32| {
        ui.label(egui::RichText::new(text).color(color).strong());
    };
    if look.waiting {
        let color = warn_ink(ui);
        strong(ui, t(lang, "⏸ 승인 대기"), color);
    } else if look.busy {
        ui.spinner();
        ui.label(subtle(t(lang, "실행 중…")));
    } else if node.branch_skipped {
        ui.label(subtle(t(lang, "분기 제외"))).on_hover_text(t(
            lang,
            "앞 조건 분기가 다른 가지를 골라 실행하지 않았습니다 (실패 아님)",
        ));
    } else {
        match outcome(lang, &node.output) {
            Outcome::None => {
                ui.label(subtle(t(lang, "대기 중")));
            }
            Outcome::Error => strong(ui, t(lang, "오류"), err_ink()),
            Outcome::NotRun(label) => {
                let color = warn_ink(ui);
                strong(ui, label, color);
            }
            Outcome::Done => strong(ui, t(lang, "완료"), ok_ink()),
        }
    }
}

/// The answer's own row: how it ended, and what can be done with it. Wraps: in one fixed
/// row the stats and buttons stretched a 300 px card to 500 px the moment it had its first
/// output.
pub(crate) fn output_row(
    ui: &mut egui::Ui,
    look: &Look,
    node: &PromptNode,
    has_after: bool,
    prev_open: &mut HashSet<usize>,
    wants: &mut Wants,
) {
    let lang = look.lang;
    let id = node.id;
    let answered = !node.output.is_empty();
    ui.horizontal_wrapped(|ui| {
        ui.label(t(lang, "개별 출력:"));
        status_badge(ui, look, node);
        if let Some(p) = node.provider.filter(|_| node.mode.calls_provider()) {
            let name = egui::RichText::new(p.short())
                .small()
                .color(legible(provider_color(p)));
            ui.label(name)
                .on_hover_text(t(lang, "이 노드만 쓰는 AI 공급자"));
        }
        if node.output_edited && answered {
            let color = warn_ink(ui);
            let mark = egui::RichText::new(t(lang, "고침")).small().strong();
            ui.label(mark.color(color)).on_hover_text(t(
                lang,
                "손으로 고친 출력입니다. AI 답은 '이전 출력'에 있고, 다시 실행하면 고친 출력이 '이전 출력'으로 옮겨집니다.",
            ));
        }
        if node.prev_output.as_ref().is_some_and(|p| !p.is_empty()) {
            let open = prev_open.contains(&id);
            let label = if open {
                t(lang, "이전 닫기")
            } else {
                t(lang, "이전 출력")
            };
            if ui
                .small_button(label)
                .on_hover_text(t(lang, "덮어쓰기 전 출력을 봅니다"))
                .clicked()
            {
                if open {
                    prev_open.remove(&id);
                } else {
                    prev_open.insert(id);
                }
            }
        }
        if node.kept_edit.is_some()
            && !look.busy
            && ui
                .small_button(t(lang, "고친 글 되돌리기"))
                .on_hover_text(t(
                    lang,
                    "실행으로 바뀐 출력 대신, 직접 고쳤던 글을 다시 넣습니다",
                ))
                .clicked()
        {
            wants.actions.push((id, NodeAction::PutBackEdit));
        }
        if ui
            .add_enabled(answered, egui::Button::new(t(lang, "출력 복사")))
            .clicked()
        {
            ui.ctx().copy_text(node.output.clone());
            wants.status = Some(t(lang, "출력을 클립보드에 복사했습니다.").to_string());
        }
        // Long output opens in a window of its own (same as the live results window).
        if ui
            .add_enabled(answered, egui::Button::new(t(lang, "크게 보기")))
            .on_hover_text(t(lang, "출력을 큰 창으로 봅니다"))
            .clicked()
        {
            wants.actions.push((id, NodeAction::OutputWindow));
        }
        if ui
            .add_enabled(answered && !look.busy, egui::Button::new(t(lang, "편집")))
            .on_hover_text(t(lang, "출력을 글·표로 고칩니다"))
            .clicked()
        {
            wants.actions.push((id, NodeAction::EditOutput));
        }
        if node.output_edited
            && !look.busy
            && has_after
            && ui
                .button(t(lang, "뒤 노드만 실행"))
                .on_hover_text(t(
                    lang,
                    "이 노드는 다시 실행하지 않고, 고친 출력으로 뒤 노드만 실행합니다",
                ))
                .clicked()
        {
            wants.actions.push((id, NodeAction::RunAfter));
        }
        if !look.busy
            && matches!(node.mode, NodeMode::FileWrite | NodeMode::SystemWrite)
            && crate::editwin::readable_file(&node.output).is_some()
            && ui
                .button(t(lang, "파일 다시 읽기"))
                .on_hover_text(t(
                    lang,
                    "엑셀·워드에서 고친 저장 파일을 다시 읽어 이 노드의 출력으로 넣습니다",
                ))
                .clicked()
        {
            wants.actions.push((id, NodeAction::ReadBack));
        }
        // Generated audio plays in the default player.
        if let Some(path) = &node.audio_path
            && ui.button(t(lang, "▶ 재생")).clicked()
        {
            wants.status = Some(if crate::gui::open_external(path) {
                t(lang, "오디오를 재생합니다.").to_string()
            } else {
                t(lang, "오디오를 열 수 없습니다: {path}").replace("{path}", path)
            });
        }
    });
}

/// Length, time, tokens, cost and age of the answer, and the way on from one cut short.
pub(crate) fn output_stats(
    ui: &mut egui::Ui,
    look: &Look,
    node: &PromptNode,
    going_on: bool,
    wants: &mut Wants,
) {
    if node.output.is_empty() {
        return;
    }
    let lang = look.lang;
    let mut stat = t(lang, "{}자").replace("{}", &node.output.chars().count().to_string());
    if let Some(s) = node.last_secs {
        stat.push_str(&format!(" · {s:.1}{}", t(lang, "초")));
    }
    if let Some(u) = &node.last_usage {
        let cost = crate::pricing::format_cost(node.last_cost);
        if u.audio_ms > 0 {
            // A speech service billed per hour: the length heard.
            stat.push_str(
                &t(lang, " · 녹음 {d} · {cost}")
                    .replace("{d}", &clock_text(u.audio_ms))
                    .replace("{cost}", &cost),
            );
        } else {
            stat.push_str(&format!(" · {} · {cost}", crate::pricing::format_tokens(u)));
        }
    }
    if let Some(done) = node.last_done {
        stat.push_str(&format!(" · {}", App::ago_text(lang, done)));
    }
    let shown = ui.add(egui::Label::new(subtle(stat)).wrap());
    if let Some(u) = &node.last_usage {
        shown.on_hover_text(usage_detail(lang, u));
    }
    if let Some(on) = crate::writeon::cut_row(ui, lang, node, going_on, look.busy) {
        wants.actions.push((node.id, NodeAction::WriteOn(on)));
    }
    crate::checked::notice_row(ui, lang, node, look.busy);
    if crate::checked::tidied_row(ui, lang, node, look.busy) {
        wants.actions.push((node.id, NodeAction::PutBackWhole));
    }
}

/// The answer in its box, with what is coming in while it runs above it and the one before
/// below it. True when the box holds more than it shows: it grows with the card then.
pub(crate) fn output_boxes(
    ui: &mut egui::Ui,
    look: &Look,
    node: &PromptNode,
    live: Option<&std::sync::Arc<std::sync::Mutex<String>>>,
    show_prev: bool,
    wants: &mut Wants,
) -> bool {
    let lang = look.lang;
    let ctx = &ui.ctx().clone();
    // While it runs, the answer so far (streaming providers send it in pieces). Its end
    // only: the whole buffer was copied and laid out every frame, growing with each token.
    let live = live
        .filter(|_| look.busy)
        .and_then(|s| s.lock().ok())
        .map(|text| {
            crate::node::tail(&text, crate::node::PREVIEW_CHARS)
                .0
                .to_string()
        })
        .filter(|text| !text.is_empty());
    if let Some(live) = live {
        let shown = egui::ScrollArea::vertical()
            .id_salt(("live-stream", node.id))
            .max_height(160.0 * look.z)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.label(subtle(live));
            });
        // Without a zone the wheel scrolled it and zoomed too.
        wants.wheel_zone(node.id, &shown);
    }
    let height = 110.0 * node.height_scale.max(crate::node::MIN_SCALE) * look.z;
    let framed = output_frame(ctx).show(ui, |ui| {
        let out = egui::ScrollArea::vertical()
            .id_salt(("card-out", node.id))
            .max_height(height)
            // Not held to the card's size of last frame.
            .min_scrolled_height(height)
            .show(ui, |ui| answer_text(ui, lang, &node.output));
        out.content_size.y > out.inner_rect.height() + 1.0
    });
    if framed.inner {
        wants.zone(node.id, framed.response.rect);
    }
    crate::gui::suggestion_chips(ui, lang, &node.output);
    if let Some(prev) = node.prev_output.as_deref().filter(|_| show_prev) {
        ui.label(subtle(t(lang, "이전 출력:")));
        let framed = output_frame(ctx).show(ui, |ui| {
            let out = egui::ScrollArea::vertical()
                .id_salt(("card-prev", node.id))
                .max_height(80.0 * look.z)
                .show(ui, |ui| {
                    ui.add(egui::Label::new(prev).wrap().selectable(true));
                });
            out.content_size.y > out.inner_rect.height() + 1.0
        });
        if framed.inner {
            wants.zone(node.id, framed.response.rect);
        }
    }
    framed.inner
}

/// The start of an answer as the card shows it.
fn answer_text(ui: &mut egui::Ui, lang: Lang, output: &str) {
    if output.is_empty() {
        ui.label(subtle(t(lang, "실행을 누르면 여기 출력이 표시됩니다.")));
        return;
    }
    let (shown, cut) = crate::node::head(output, crate::node::PREVIEW_CHARS);
    let mut text = egui::RichText::new(shown);
    if is_error_output(output) {
        text = text.color(err_ink());
    }
    ui.add(egui::Label::new(text).wrap().selectable(true));
    if cut {
        ui.label(subtle(t(
            lang,
            "… (여기는 앞부분만 — 전체는 라이브 결과·출력 창에서 보거나 복사하세요)",
        )));
    }
}
