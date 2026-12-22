//! The selected-node editor at the top of the results panel, plus the option fields it shares
//! with the card's detail section.

use eframe::egui::{self, Color32, Id, Sense};

use crate::cards::{CARD_BG_PRESETS, RUN_BLUE, provider_combo};
use crate::i18n::{Lang, t};
use crate::node::{
    Effort, InputScope, NodeAccent, NodeMode, NodeRadius, PromptNode, is_error_output,
};
use crate::schedule::fmt_when;
use crate::state::App;
use crate::theme::*;

/// Width of the name column, so every control starts on the same line.
const LABEL_W: f32 = 74.0;
/// The English names are longer ("Knowledge bases", "Temperature"): at 74 px they read
/// "Temperat…" and "Max toke…".
const LABEL_W_EN: f32 = 112.0;

fn label_w_id() -> Id {
    Id::unique("insp-label-w")
}

/// The names of the inspector's rows (`prop_row`), for the width of its name column.
const ROW_NAMES: [&str; 18] = [
    "지식 묶음",
    "대체 {n}",
    "모드",
    "AI",
    "모델",
    "온도",
    "최대 토큰",
    "추론 깊이",
    "입력 범위",
    "샌드박스",
    "AI 일괄",
    "정렬",
    "실행 횟수",
    "출력",
    "걸린 시간",
    "토큰",
    "비용",
    "마지막 실행",
];
/// The name column takes no more than this, so the controls keep their room; a longer
/// name is cut ("…").
const LABEL_W_MAX: f32 = 160.0;

/// Width of the name column: Korean keeps its column; another language gets its widest
/// row name, at least the English column ("Maximale Tokens", "Максимум токенов" read
/// "Maximale Toke…" at 112 px).
fn label_w(ui: &egui::Ui, lang: Lang) -> f32 {
    if lang == Lang::Ko {
        return LABEL_W;
    }
    ROW_NAMES
        .iter()
        .map(|key| {
            let name = t(lang, key).replace("{n}", "9");
            egui::WidgetText::from(subtle(name))
                .into_galley(
                    ui,
                    Some(egui::TextWrapMode::Extend),
                    f32::INFINITY,
                    egui::TextStyle::Body,
                )
                .size()
                .x
                .ceil()
        })
        .fold(LABEL_W_EN, f32::max)
        .min(LABEL_W_MAX)
}

/// Edits that need an undo step first and `&mut self`, applied after the panel is drawn.
/// What a company form is and how its places are named (`formfill`).
pub(crate) const FORM_HELP: &str = "회사의 워드·엑셀 양식에 {{이름}} 자리를 두면, 저장할 글의 값으로 채운 새 파일을 만듭니다. {{input}}은 글 전체, {{본문}}은 JSON을 뺀 글, {{고객.이름}}은 글 속 JSON의 값, {{표}}는 글의 표이고, 표 한 행에 {{#항목}}…{{/항목}}을 쓰면 항목마다 그 행을 만듭니다. 양식 파일은 바뀌지 않습니다.";

enum Bit {
    Toggle,
    ResetTemp,
    ResetTokens,
    ResetModel,
    Unlink(usize),
    RemoveFile(usize),
    RemoveForm,
    ApplyPreset(usize),
    RemoveSkill(usize),
    AddSkill(String),
}

/// Commands from the action bar. None of them is an edit of the node's fields.
enum Act {
    Run,
    Cancel,
    Clone,
    Focus,
    OutputWindow,
    Delete,
    Deselect,
    SavePreset,
    RunFrom,
    RunUpTo,
    FormAgain,
    FormExtraction,
}

/// A name in the fixed left column and the control filling the rest of the row.
/// Which knowledge base the node searches (or offers its agent), and how many passages.
fn knowledge_row(
    ui: &mut egui::Ui,
    lang: crate::i18n::Lang,
    sel: usize,
    node: &mut crate::node::PromptNode,
    bases: &[String],
) -> bool {
    let mut changed = false;
    prop_row(ui, t(lang, "지식 묶음"), |ui| {
        let none = if node.mode == NodeMode::Agent {
            t(lang, "(쓰지 않음)")
        } else {
            t(lang, "(고르세요)")
        };
        let shown = if node.knowledge.is_empty() {
            none.to_string()
        } else {
            node.knowledge.clone()
        };
        egui::ComboBox::from_id_salt(("insp-kb", sel))
            .selected_text(shown)
            .show_ui(ui, |ui| {
                changed |= ui
                    .selectable_value(&mut node.knowledge, String::new(), none)
                    .changed();
                for b in bases {
                    changed |= ui
                        .selectable_value(&mut node.knowledge, b.clone(), b.as_str())
                        .changed();
                }
            })
            .response
            .on_hover_text(t(lang, "설정 → 지식 묶음에서 폴더를 색인해 두세요"));
        if node.mode != NodeMode::Agent {
            let mut k = node.knowledge_k;
            if ui
                .add(
                    egui::DragValue::new(&mut k)
                        .range(1..=20)
                        .suffix(t(lang, "개")),
                )
                .on_hover_text(t(lang, "가져올 조각 수"))
                .changed()
            {
                node.knowledge_k = k.clamp(1, 20);
                changed = true;
            }
        }
    });
    changed
}

/// The node's fallback chain: a provider and model per step, in order, plus whether a
/// fallback may leave this PC. Returns true when something changed.
fn fallback_rows(
    ui: &mut egui::Ui,
    lang: crate::i18n::Lang,
    sel: usize,
    node: &mut crate::node::PromptNode,
    global: crate::store::Provider,
    armed: &mut bool,
    typed: &mut bool,
) -> bool {
    let mut changed = false;
    let mut drop = None;
    for (i, f) in node.fallbacks.iter_mut().enumerate() {
        let name = t(lang, "대체 {n}").replace("{n}", &(i + 1).to_string());
        prop_row(ui, &name, |ui| {
            egui::ComboBox::from_id_salt(("insp-fallback", sel, i))
                .selected_text(f.provider.short())
                .width(82.0)
                .show_ui(ui, |ui| {
                    for p in crate::store::Provider::ALL {
                        changed |= ui
                            .selectable_value(&mut f.provider, p, p.label(lang))
                            .changed();
                    }
                });
            let mut m = f.model.clone().unwrap_or_default();
            let field = ui.add(
                egui::TextEdit::singleline(&mut m)
                    .id(Id::unique(("insp-fallback-model", sel, i)))
                    .desired_width((ui.available_width() - 28.0).max(40.0))
                    .hint_text(t(lang, "설정의 모델")),
            );
            // Typing is one undo step, as in the other fields (it made none).
            *armed |= field.gained_focus();
            *typed |= field.changed();
            if field.changed() {
                let m = m.trim().to_string();
                f.model = (!m.is_empty()).then_some(m);
                changed = true;
            }
            if ui
                .small_button("×")
                .on_hover_text(t(lang, "이 대체 빼기"))
                .clicked()
            {
                drop = Some(i);
            }
        });
    }
    if let Some(i) = drop {
        node.fallbacks.remove(i);
        changed = true;
    }
    ui.horizontal_wrapped(|ui| {
        if node.fallbacks.len() < 4
            && ui
                .small_button(t(lang, "+ 대체 공급자"))
                .on_hover_text(t(
                    lang,
                    "이 노드의 AI가 답하지 못하면(잔액·키·없는 모델·거절, 재시도 뒤에도 과부하) 다음 공급자로 넘깁니다",
                ))
                .clicked()
        {
            let own = node.provider.unwrap_or(global);
            let next = crate::store::Provider::ALL
                .into_iter()
                .find(|p| *p != own && *p != crate::store::Provider::Mock)
                .unwrap_or(crate::store::Provider::Mock);
            node.fallbacks.push(crate::node::Fallback {
                provider: next,
                model: None,
            });
            changed = true;
        }
        let home = !node.provider.unwrap_or(global).bills();
        if home && node.fallbacks.iter().any(|f| f.provider.bills()) {
            changed |= ui
                .checkbox(&mut node.fallback_cloud, t(lang, "이 PC 밖으로 보내도 됨"))
                .on_hover_text(t(
                    lang,
                    "이 노드는 이 PC의 모델로 돕니다. 끄면 유료 클라우드 대체는 건너뜁니다",
                ))
                .changed();
        }
    });
    if let Some(by) = &node.answered_by {
        ui.label(subtle(
            t(lang, "지난 실행은 {who}가 대신 답했습니다").replace("{who}", by),
        ));
    }
    changed
}

pub(crate) fn prop_row<R>(
    ui: &mut egui::Ui,
    name: &str,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    // The inspector sets the column for its language each frame.
    let label_w = ui
        .data(|d| d.get_temp::<f32>(label_w_id()))
        .unwrap_or(LABEL_W);
    ui.horizontal(|ui| {
        let height = ui.spacing().interact_size.y;
        ui.allocate_ui_with_layout(
            egui::vec2(label_w, height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(label_w);
                ui.add(egui::Label::new(subtle(name)).truncate());
            },
        );
        ui.spacing_mut().combo_width = ui.available_width();
        // A longer choice is cut short; it pushed the card's right side out of the panel.
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        add(ui)
    })
    .inner
}

/// The sections, in order, for the chips that lead to them.
pub(crate) const SECTION_KEYS: [&str; 8] = [
    "프롬프트",
    "모델",
    "입력",
    "실행 정책",
    "역할·스킬",
    "메모·모양",
    "예약 실행",
    "실행 정보",
];

/// A small chip that leads to a section. Its accessible name says where it goes, so a
/// test looking for the section by its name finds the section, not the chip.
fn jump_chip(ui: &mut egui::Ui, pal: &crate::theme::Palette, name: &str) -> egui::Response {
    let g = egui::WidgetText::from(egui::RichText::new(name).size(crate::theme::TEXT_SMALL))
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Body,
        );
    let size = egui::vec2(g.size().x + 14.0, g.size().y + 6.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let label = format!("{name} ↓");
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, &label));
    if ui.is_rect_visible(rect) {
        let fill = if resp.hovered() {
            crate::theme::mix(pal.soft, pal.accent, 0.18)
        } else {
            pal.soft
        };
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(9), fill);
        let ink = crate::theme::legible_on(ui.visuals().text_color(), fill);
        let gs = g.size();
        ui.painter().galley(rect.center() - gs / 2.0, g, ink);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A folding group. Its open state is per section, not per node, so it stays put while the
/// selection moves from card to card. `jump` names the section a chip leads to: it opens
/// and comes into view.
fn section(
    ui: &mut egui::Ui,
    lang: Lang,
    key: &'static str,
    open: bool,
    jump: Option<&str>,
    add: impl FnOnce(&mut egui::Ui),
) {
    let jumping = jump == Some(key);
    let shown = egui::CollapsingHeader::new(egui::RichText::new(t(lang, key)).strong())
        .id_salt(("insp-section", key))
        .default_open(open)
        .open(jumping.then_some(true))
        .show(ui, add);
    if jumping {
        shown.header_response.scroll_to_me(Some(egui::Align::TOP));
    }
    crate::cards::note_layout_fold(ui, ("insp-section", key));
}

/// Said on an image node (`run::make_media` sends them): no key and no setting names the
/// service.
pub(crate) const SENT_OUT: &str = "프롬프트와 입력 글의 앞 500자가 그림을 만드는 외부 서비스 Pollinations.ai로 나갑니다. 개인정보나 비밀은 넣지 마세요.";

/// Mode, plus the numbers that only some modes have. True when anything changed.
pub(crate) fn mode_fields(
    ui: &mut egui::Ui,
    lang: Lang,
    node: &mut PromptNode,
    salt: (&str, usize),
    combo_row: impl FnOnce(&mut egui::Ui, &mut dyn FnMut(&mut egui::Ui)),
) -> bool {
    let before = (
        node.mode,
        node.max_steps,
        node.pass_score,
        node.retries,
        node.escalate,
        node.memory_optional,
    );
    let engines = (node.tts_engine, node.stt_engine);
    combo_row(ui, &mut |ui: &mut egui::Ui| {
        if node.mode == NodeMode::Agent {
            // The steps box shares the row: a list filling all of it pushed the box past
            // the edge (and the right panel wider).
            let room = ui.available_width() - 64.0 - ui.spacing().item_spacing.x;
            let spacing = ui.spacing_mut();
            spacing.combo_width = spacing.combo_width.min(room.max(60.0));
        }
        egui::ComboBox::from_id_salt(salt)
            .selected_text(t(lang, node.mode.label()))
            .show_ui(ui, |ui| {
                // Groups (run styles, data, flow, presets, web) are separated
                // so each stays findable in the long list.
                for (i, m) in NodeMode::ALL.iter().enumerate() {
                    if i > 0 && NodeMode::ALL[i - 1].group() != m.group() {
                        ui.separator();
                    }
                    ui.selectable_value(&mut node.mode, *m, t(lang, m.label()));
                }
            });
        if node.mode == NodeMode::Agent {
            let mut steps = node.max_steps;
            ui.add(
                egui::DragValue::new(&mut steps)
                    .range(1.0..=10.0)
                    .suffix(t(lang, "단계")),
            );
            node.max_steps = steps.clamp(1, 10);
        }
    });
    if node.mode == NodeMode::Judge {
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "통과 점수:"));
            ui.add(
                egui::DragValue::new(&mut node.pass_score)
                    .range(0.0..=10.0)
                    .speed(0.1)
                    .max_decimals(1),
            )
            .on_hover_text(t(
                lang,
                "최고 점수가 이보다 낮으면 입력 노드를 평가 의견과 함께 다시 실행합니다. 0이면 끔",
            ));
            ui.label(t(lang, "재시도:"));
            let mut r = node.retries;
            ui.add(egui::DragValue::new(&mut r).range(0.0..=5.0));
            node.retries = r.min(5);
        });
        ui.checkbox(&mut node.escalate, t(lang, "점수가 낮으면 더 강한 모델로"))
            .on_hover_text(t(
                lang,
                "다시 실행하는 입력 노드가 자기 대체 사슬의 다음 공급자·모델로 답합니다. 입력 노드의 대체 사슬에 더 강한 모델을 순서대로 넣어 두세요",
            ));
    }
    if node.mode == NodeMode::MemoryRead {
        ui.checkbox(
            &mut node.memory_optional,
            t(lang, "기억이 없으면 빈 채로 계속"),
        )
        .on_hover_text(t(
            lang,
            "첫 실행처럼 아직 기억이 없을 때 실패하지 않고 '(기억 없음)'을 다음 노드에 넘깁니다. 이번 실행에서 같은 이름을 쓰는 노드가 있으면 그 노드가 끝날 때까지 기다립니다",
        ));
    }
    crate::speech_ui::engine_fields(ui, lang, node, salt);
    if node.mode == NodeMode::Image {
        ui.label(subtle(t(lang, SENT_OUT)));
    }
    engines != (node.tts_engine, node.stt_engine)
        || (
            node.mode,
            node.max_steps,
            node.pass_score,
            node.retries,
            node.escalate,
            node.memory_optional,
        ) != before
}

/// Reasoning depth. True when it changed.
pub(crate) fn effort_combo(
    ui: &mut egui::Ui,
    lang: Lang,
    effort: &mut Option<Effort>,
    salt: (&str, usize),
) -> bool {
    let shown = effort.map_or(t(lang, "기본"), |e| e.key());
    let mut changed = false;
    egui::ComboBox::from_id_salt(salt)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            changed |= ui.selectable_value(effort, None, t(lang, "기본")).changed();
            for e in Effort::ALL {
                changed |= ui.selectable_value(effort, Some(e), e.key()).changed();
            }
        })
        .response
        .on_hover_text(t(
            lang,
            "Claude effort·Gemini 추론 수준·OpenAI reasoning.effort. 낮추면 빠르고 싸며, 다른 AI는 무시합니다",
        ));
    changed
}

/// Skills a Claude sandbox runs, as a comma-separated box. Rebuilt from the list only while
/// not typing: the join dropped a trailing comma on every frame.
pub(crate) fn hosted_skills_field(
    ui: &mut egui::Ui,
    lang: Lang,
    skills: &mut Vec<String>,
    field: Id,
    width: f32,
) -> egui::Response {
    let draft = field.with("draft");
    let typing = ui.memory(|m| m.has_focus(field));
    let mut text = ui
        .data(|d| d.get_temp::<String>(draft))
        .filter(|_| typing)
        .unwrap_or_else(|| skills.join(", "));
    let resp = ui
        .add(
            egui::TextEdit::singleline(&mut text)
                .id(field)
                .desired_width(width)
                .hint_text("pptx, xlsx"),
        )
        .on_hover_text(t(
            lang,
            "Claude가 코드 실행 샌드박스에서 돌리는 스킬(pptx·xlsx·docx·pdf 또는 올린 스킬). 만든 파일은 파일 노드 폴더에 저장됩니다",
        ));
    if resp.changed() {
        *skills = text
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        ui.data_mut(|d| d.insert_temp(draft, text));
    }
    resp
}

/// Accent color, corners and card background. True when anything changed.
pub(crate) fn look_fields(
    ui: &mut egui::Ui,
    lang: Lang,
    node: &mut PromptNode,
    ring: Color32,
    salt: usize,
) -> bool {
    let mut dirty = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(t(lang, "모양"));
        egui::ComboBox::from_id_salt(("node-accent", salt))
            .selected_text(node.accent.label(lang))
            .show_ui(ui, |ui| {
                for accent in [
                    NodeAccent::Blue,
                    NodeAccent::Green,
                    NodeAccent::Orange,
                    NodeAccent::Gray,
                ] {
                    dirty |= ui
                        .selectable_value(&mut node.accent, accent, accent.label(lang))
                        .clicked();
                }
                // Save the current color as the custom color
                let (cr, cg, cb) = node.accent.rgb();
                dirty |= ui
                    .selectable_value(
                        &mut node.accent,
                        NodeAccent::Custom([cr, cg, cb]),
                        t(lang, "직접"),
                    )
                    .clicked();
            });
        // Palette button: picking a color applies it to the node immediately
        let (pr, pg, pb) = node.accent.rgb();
        let mut picked = [pr, pg, pb];
        if egui::color_picker::color_edit_button_srgb(ui, &mut picked).changed() {
            node.accent = NodeAccent::Custom(picked);
            dirty = true;
        }
        egui::ComboBox::from_id_salt(("node-radius", salt))
            .selected_text(node.radius.label(lang))
            .show_ui(ui, |ui| {
                for radius in [NodeRadius::Round, NodeRadius::Soft, NodeRadius::Sharp] {
                    dirty |= ui
                        .selectable_value(&mut node.radius, radius, radius.label(lang))
                        .changed();
                }
            });
    });
    // Card background: palette button applies at once; default
    // goes back to the theme's color.
    ui.horizontal_wrapped(|ui| {
        ui.label(t(lang, "배경:"));
        let theme_fill = ui.visuals().window_fill;
        let mut picked = node
            .card_bg
            .unwrap_or([theme_fill.r(), theme_fill.g(), theme_fill.b()]);
        if egui::color_picker::color_edit_button_srgb(ui, &mut picked)
            .on_hover_text(t(lang, "카드 배경 색상"))
            .changed()
        {
            node.card_bg = Some(picked);
            dirty = true;
        }
        for (name, rgb) in CARD_BG_PRESETS {
            let c = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
            let on = node.card_bg == Some(rgb);
            let (r, resp) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::click());
            ui.painter().rect_filled(r, 3.0, c);
            ui.painter().rect_stroke(
                r,
                3.0,
                egui::Stroke::new(
                    if on { 2.0_f32 } else { 1.0 },
                    if on { ring } else { INK_SUB },
                ),
                egui::StrokeKind::Inside,
            );
            if resp.on_hover_text(t(lang, name)).clicked() {
                node.card_bg = Some(rgb);
                dirty = true;
            }
        }
        if node.card_bg.is_some() && ui.small_button(t(lang, "기본값")).clicked() {
            node.card_bg = None;
            dirty = true;
        }
    });
    dirty
}

/// Per-node scheduling: wait time, loops, and stop conditions. True when anything changed.
pub(crate) fn schedule_fields(
    ui: &mut egui::Ui,
    lang: Lang,
    node: &mut PromptNode,
    armed: &mut bool,
    typed: &mut bool,
) -> bool {
    let mut dirty = false;
    if ui
        .checkbox(&mut node.sched.enabled, t(lang, "이 노드 예약 켜기"))
        .changed()
    {
        node.sched.next_due = None;
        node.sched.runs_done = 0;
        dirty = true;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(t(lang, "대기:"));
        let mut hours = node.sched.wait_hours;
        if ui
            .add(egui::DragValue::new(&mut hours).range(0.0..=72.0))
            .changed()
        {
            node.sched.wait_hours = hours.min(72);
            node.sched.next_due = None;
            dirty = true;
        }
        ui.label(t(lang, "시간"));
        let mut mins = node.sched.wait_mins;
        if ui
            .add(egui::DragValue::new(&mut mins).range(0.0..=59.0))
            .changed()
        {
            node.sched.wait_mins = mins.min(59);
            node.sched.next_due = None;
            dirty = true;
        }
        ui.label(t(lang, "분"));
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(t(lang, "루프 횟수 (1=한 번만):"));
        let mut loops = node.sched.loop_count.max(1);
        if ui
            .add(egui::DragValue::new(&mut loops).range(1.0..=999.0))
            .changed()
        {
            node.sched.loop_count = loops.clamp(1, 999);
            dirty = true;
        }
    });
    dirty |= ui
        .checkbox(&mut node.sched.stop_on_success, t(lang, "성공하면 중단"))
        .on_hover_text(t(lang, "에러가 아닌 출력이 나오면 루프를 멈춥니다"))
        .changed();
    dirty |= ui
        .checkbox(&mut node.sched.with_downstream, t(lang, "뒤 노드까지 실행"))
        .on_hover_text(t(
            lang,
            "예약 시각마다 이 노드와 그 뒤에 연결된 노드를 함께 실행합니다",
        ))
        .changed();
    ui.horizontal_wrapped(|ui| {
        ui.label(t(lang, "출력에 포함되면 중단:"));
        let stop_text = ui.add(
            egui::TextEdit::singleline(&mut node.sched.stop_when_contains).desired_width(120.0),
        );
        *armed |= stop_text.gained_focus();
        *typed |= stop_text.changed();
        dirty |= stop_text.changed();
    });
    // Re-arm the time on render so the next run shows immediately.
    node.sched.arm(chrono::Local::now());
    if node.sched.enabled {
        match node.sched.next_due {
            Some(due) => {
                ui.label(t(lang, "다음 실행: {at}").replace("{at}", &fmt_when(due)));
                if node.sched.runs_done > 0 {
                    ui.label(subtle(
                        t(lang, "{n}회 실행").replace("{n}", &node.sched.runs_done.to_string()),
                    ));
                }
            }
            None => {
                ui.label(subtle(t(lang, "예약이 꺼져 있습니다.")));
            }
        }
    }
    dirty
}

/// A multiline field with a height limit, so one long text does not take the whole editor.
fn long_text(
    ui: &mut egui::Ui,
    field: Id,
    text: &mut String,
    hint: &str,
    max_rows: usize,
) -> egui::Response {
    let row = ui.text_style_height(&egui::TextStyle::Body);
    egui::ScrollArea::vertical()
        .id_salt(field.with("scroll"))
        .max_height(max_rows as f32 * row + 8.0)
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(text)
                    .id(field)
                    .desired_rows(3)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY),
            )
        })
        .inner
}

/// (status text, its color) for the node's last known state.
fn run_state(lang: Lang, node: &PromptNode, busy: bool, retrying: bool) -> (&'static str, Color32) {
    let (key, color) = if busy {
        ("실행 중…", RUN_BLUE)
    } else if retrying {
        ("재시도 대기", RUN_BLUE)
    } else if node.branch_skipped {
        ("분기 제외", INK_SUB)
    } else if node.reused {
        ("재사용됨", Color32::from_rgb(14, 148, 96))
    } else if node.output.is_empty() {
        ("대기 중", INK_SUB)
    } else if is_error_output(&node.output) {
        ("오류", Color32::from_rgb(220, 38, 38))
    } else {
        ("완료", Color32::from_rgb(14, 148, 96))
    };
    (t(lang, key), color)
}

impl App {
    /// Saves the node's assistant instructions as a preset the user can pick on other nodes.
    pub(crate) fn save_node_preset(&mut self, id: usize) {
        let lang = self.config.lang;
        if let Some(n) = self.nodes.iter().find(|n| n.id == id) {
            let name = crate::state::unique_preset_name(&self.config.presets, &n.title);
            self.config.presets.push(crate::store::UserPreset {
                name: name.clone(),
                system: n.system.trim().to_string(),
            });
            self.status = t(lang, "프리셋 '{name}'을 저장했습니다.").replace("{name}", &name);
            self.dirty = true;
        }
    }

    /// Editor for the selection, at its full height: the panel scrolls, so the share buttons
    /// and per-node outputs are below it.
    pub(crate) fn render_inspector(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        let pal = palette(self.config.theme);
        let name_w = label_w(ui, lang);
        ui.data_mut(|d| d.insert_temp(label_w_id(), name_w));
        // Drop vanished node ids from the selection: one set of ids, not a search of every
        // card for each selected one (k*n a frame).
        if !self.selected.is_empty() {
            let ids: std::collections::HashSet<usize> = self.nodes.iter().map(|n| n.id).collect();
            self.selected.retain(|id| ids.contains(id));
        }
        if self.selected.is_empty() {
            return;
        }
        let mut bits: Vec<Bit> = Vec::new();
        let mut acts: Vec<Act> = Vec::new();
        let (mut armed, mut typed, mut gesture) = (false, false, false);
        // A section a chip led to last frame: it opens and comes into view now.
        let jump = self.insp_jump.take();
        ui.scope(|ui| {
            if self.selected.len() > 1 {
                self.multi_select_card(ui);
                ui.add_space(6.0);
                return;
            }
            let sel = *self.selected.iter().next().unwrap();
            // Only the titles of this node's inputs: every title of a 5,000-card board was
            // copied each frame.
            let inputs: std::collections::HashSet<usize> = self
                .nodes
                .iter()
                .find(|n| n.id == sel)
                .map(|n| n.inputs.iter().copied().collect())
                .unwrap_or_default();
            let names: Vec<(usize, String)> = self
                .nodes
                .iter()
                .filter(|n| inputs.contains(&n.id))
                .map(|n| (n.id, n.title.clone()))
                .collect();
            let delete_armed = matches!(self.confirm_delete,
                Some((id, at)) if id == sel && at.elapsed().as_secs() < 4);
            let busy = self.pending.contains_key(&sel);
            let retrying = self.runctl.retry.contains_key(&sel);
            let global_provider = self.config.provider;
            let skill_choices: Vec<String> = self
                .skills
                .iter()
                .chain(self.mcp_skills.iter())
                .filter(|s| s.usable_in_node())
                .filter(|s| crate::skills::is_approved(&self.config.skill_approvals, s))
                .map(|s| s.name.clone())
                .collect();
            let form_seen = self.form_look(ui.ctx(), sel);
            let model_hint_for = |p| self.config.model_for(p).to_string();
            let bases: Vec<String> = self.config.knowledge.iter().map(|k| k.name.clone()).collect();
            let has_extraction = self
                .nodes
                .iter()
                .any(|n| inputs.contains(&n.id) && n.mode == crate::node::NodeMode::Extract);
            let Some(node) = self.nodes.iter_mut().find(|n| n.id == sel) else {
                return;
            };
            let (cr, cg, cb) = node.accent.rgb();
            let accent = Color32::from_rgb(cr, cg, cb);
            let model_hint = model_hint_for(node.provider.unwrap_or(global_provider));
            hud_card_frame(pal.window, pal.faint).show(ui, |ui| {
                // ── Which node, and what state it is in ──
                ui.horizontal(|ui| {
                    // The node's own colour and its state, as a chip.
                    let (state, color) = run_state(lang, node, busy, retrying);
                    let text = egui::WidgetText::from(
                        egui::RichText::new(state).color(color).strong(),
                    )
                    .into_galley(
                        ui,
                        Some(egui::TextWrapMode::Truncate),
                        (ui.available_width() - 60.0).max(40.0),
                        egui::TextStyle::Body,
                    );
                    let size = egui::vec2(text.size().x + 30.0, text.size().y + 8.0);
                    let (chip, _) = ui.allocate_exact_size(size, Sense::hover());
                    let fill = crate::theme::mix(pal.window, color, 0.12);
                    ui.painter()
                        .rect_filled(chip, egui::CornerRadius::same(10), fill);
                    ui.painter()
                        .circle_filled(egui::pos2(chip.left() + 12.0, chip.center().y), 4.5, accent);
                    let ts = text.size();
                    ui.painter().galley(
                        egui::pos2(chip.left() + 22.0, chip.center().y - ts.y / 2.0),
                        text,
                        color,
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if crate::gui::icon_button(
                            ui,
                            &pal,
                            crate::gui::Icon::Close,
                            t(lang, "선택 해제"),
                        )
                        .clicked()
                        {
                            acts.push(Act::Deselect);
                        }
                    });
                });
                let title = ui.add(
                    egui::TextEdit::singleline(&mut node.title)
                        .id(Id::unique(("insp-title", sel)))
                        .hint_text(t(lang, "제목"))
                        .desired_width(f32::INFINITY),
                );
                armed |= title.gained_focus();
                if title.changed() {
                    typed = true;
                    self.touched.insert(sel);
                    self.dirty = true;
                }
                ui.horizontal(|ui| {
                    let mut on = node.enabled;
                    if ui
                        .checkbox(&mut on, t(lang, "실행에 포함"))
                        .on_hover_text(t(lang, "끄면 전체 실행에서 이 노드를 건너뜁니다"))
                        .changed()
                    {
                        bits.push(Bit::Toggle);
                    }
                });

                // ── Commands ──
                if busy || retrying {
                    if hud_button(ui, t(lang, "실행 중지"), INK_SUB).clicked() {
                        acts.push(Act::Cancel);
                    }
                } else {
                    let fill = pal.accent;
                    let run = ui
                        .add_enabled_ui(node.enabled, |ui| {
                            hud_button(ui, t(lang, "▶ 실행"), fill)
                        })
                        .inner
                        .on_disabled_hover_text(t(lang, "OFF 상태입니다. 켜야 실행됩니다"));
                    if run.clicked() {
                        acts.push(Act::Run);
                    }
                }
                // The two partial runs, side by side and of one width.
                let free = node.enabled && !busy && !retrying;
                ui.columns(2, |cols| {
                    for (col, (label, hint, act)) in cols.iter_mut().zip([
                        (
                            t(lang, "▶ 여기부터 아래로"),
                            t(lang, "이 노드와 그 뒤 노드를 실행합니다"),
                            Act::RunFrom,
                        ),
                        (
                            t(lang, "▶ 여기까지"),
                            t(lang, "앞 노드들부터 이 노드까지 실행합니다"),
                            Act::RunUpTo,
                        ),
                    ]) {
                        let w = col.available_width();
                        if col
                            .add_enabled_ui(free, |ui| {
                                ui.add_sized(
                                    [w, 26.0],
                                    egui::Button::new(label)
                                        .wrap_mode(egui::TextWrapMode::Truncate),
                                )
                            })
                            .inner
                            .on_hover_text(hint)
                            .clicked()
                        {
                            acts.push(act);
                        }
                    }
                });
                ui.add_space(4.0);
                // What else can be done to it, as tiles: four small text buttons in a row.
                let delete_label = if delete_armed {
                    t(lang, "한 번 더 눌러 삭제")
                } else {
                    t(lang, "삭제")
                };
                let tiles = [
                    (crate::gui::Icon::Copy, t(lang, "복제"), crate::gui::Tone::Plain, true),
                    (crate::gui::Icon::Eye, t(lang, "화면에서 찾기"), crate::gui::Tone::Plain, true),
                    (
                        crate::gui::Icon::Doc,
                        t(lang, "크게 보기"),
                        crate::gui::Tone::Plain,
                        !node.output.is_empty(),
                    ),
                    (crate::gui::Icon::Trash, delete_label, crate::gui::Tone::Warn, true),
                ];
                let labels: Vec<&str> = tiles.iter().map(|t| t.1).collect();
                crate::gui::tile_rows(ui, &labels, |ui, i, size| {
                    let (icon, label, tone, enabled) = tiles[i];
                    let resp = crate::gui::tile(ui, &pal, size, icon, label, tone, enabled);
                    let resp = if i == 1 {
                        resp.on_hover_text(t(lang, "캔버스를 이 노드로 옮깁니다"))
                    } else {
                        resp
                    };
                    if resp.clicked() {
                        acts.push(match i {
                            0 => Act::Clone,
                            1 => Act::Focus,
                            2 => Act::OutputWindow,
                            _ => Act::Delete,
                        });
                    }
                });
                // A way to each section: eight folded sections ran several screens long.
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                    for key in SECTION_KEYS {
                        if jump_chip(ui, &pal, t(lang, key)).clicked() {
                            self.insp_jump = Some(key);
                        }
                    }
                });
                ui.add_space(4.0);

                // ── Prompt ──
                section(ui, lang, "프롬프트", true, jump, |ui| {
                    if mode_fields(ui, lang, node, ("insp-mode", sel), |ui, combo| {
                        prop_row(ui, t(lang, "모드"), |ui| combo(ui));
                    }) {
                        self.touched.insert(sel);
                        self.dirty = true;
                    }
                    if matches!(
                        node.mode,
                        NodeMode::Knowledge | NodeMode::KnowledgeAnswer | NodeMode::Agent
                    ) && knowledge_row(ui, lang, sel, node, &bases)
                    {
                        self.touched.insert(sel);
                        self.dirty = true;
                    }
                    if node.mode == NodeMode::Agent
                        && node.provider.unwrap_or(global_provider) == crate::store::Provider::Claude
                        && ui
                            .checkbox(&mut node.claude_thread, t(lang, "Claude 대화 스레드"))
                            .on_hover_text(t(
                                lang,
                                "둘째 턴부터 새 턴만 보내 긴 에이전트 루프의 첫 응답이 빨라집니다. 값은 같고, 대화가 Anthropic 서버에 최대 1시간 남아 ZDR·HIPAA 대상이 아닙니다",
                            ))
                            .changed()
                    {
                        self.touched.insert(sel);
                        self.dirty = true;
                    }
                    if node.mode == NodeMode::Agent
                        && ui
                            .checkbox(&mut node.agent_memory, t(lang, "기억 도구 (remember·recall)"))
                            .on_hover_text(t(
                                lang,
                                "에이전트가 캔버스 기억을 읽고 남깁니다. 에이전트가 남긴 것은 외부 글로 표시됩니다",
                            ))
                            .changed()
                    {
                        self.touched.insert(sel);
                        self.dirty = true;
                    }
                    let prompt = long_text(
                        ui,
                        Id::unique(("insp-prompt", sel)),
                        &mut node.prompt,
                        t(lang, node.mode.prompt_hint_key()),
                        10,
                    );
                    armed |= prompt.gained_focus();
                    if prompt.changed() {
                        typed = true;
                        self.touched.insert(sel);
                        self.dirty = true;
                    }
                    ui.label(subtle(
                        t(lang, "{}자").replace("{}", &node.prompt.chars().count().to_string()),
                    ));
                });

                // ── Model ──
                section(ui, lang, "모델", true, jump, |ui| {
                    prop_row(ui, t(lang, "AI"), |ui| {
                        if provider_combo(
                            ui,
                            lang,
                            ("insp-provider", sel),
                            &mut node.provider,
                            global_provider,
                        ) {
                            self.touched.insert(sel);
                            self.dirty = true;
                        }
                    });
                    prop_row(ui, t(lang, "모델"), |ui| {
                        let history = self.model_history.clone();
                        // Room for the history button as its label measures: a fixed 52 px
                        // fit "기록" but pushed "History" past the panel's edge.
                        let reserve = if history.is_empty() {
                            0.0
                        } else {
                            let label = egui::WidgetText::from(t(lang, "기록")).into_galley(
                                ui,
                                Some(egui::TextWrapMode::Extend),
                                f32::INFINITY,
                                egui::TextStyle::Button,
                            );
                            label.size().x
                                + 2.0 * ui.spacing().button_padding.x
                                + ui.spacing().item_spacing.x
                                + 2.0
                        };
                        let mut m = node.model.clone().unwrap_or_default();
                        let field = ui.add(
                            egui::TextEdit::singleline(&mut m)
                                .id(Id::unique(("insp-model", sel)))
                                .desired_width((ui.available_width() - reserve).max(50.0))
                                .hint_text(model_hint.as_str()),
                        );
                        armed |= field.gained_focus();
                        if field.changed() {
                            typed = true;
                            let trimmed = m.trim().to_string();
                            node.model = (!trimmed.is_empty()).then_some(trimmed);
                            self.touched.insert(sel);
                            self.dirty = true;
                        }
                        if !history.is_empty() {
                            ui.menu_button(t(lang, "기록"), |ui| {
                                for h in &history {
                                    if ui.selectable_label(false, h).clicked() {
                                        node.model = Some(h.clone());
                                        self.touched.insert(sel);
                                        self.dirty = true;
                                        ui.close();
                                    }
                                }
                            })
                            .response
                            .on_hover_text(t(lang, "최근 쓴 모델"));
                        }
                    });
                    if node.model.is_some() && ui.small_button(t(lang, "기본 모델로")).clicked()
                    {
                        bits.push(Bit::ResetModel);
                    }
                    // A sub-canvas is many nodes with their own providers: one fallback for
                    // all of them was shown but never used.
                    if node.mode.calls_provider()
                        && node.mode != NodeMode::SubCanvas
                        && fallback_rows(
                            ui,
                            lang,
                            sel,
                            node,
                            global_provider,
                            &mut armed,
                            &mut typed,
                        )
                    {
                        self.touched.insert(sel);
                        self.dirty = true;
                    }
                    prop_row(ui, t(lang, "온도"), |ui| {
                        let custom = node.temperature.is_some();
                        ui.spacing_mut().slider_width = (ui.available_width() - 100.0).max(40.0);
                        let mut tmp = node.temperature.unwrap_or(1.0);
                        let slider = ui.add(egui::Slider::new(&mut tmp, 0.0..=2.0));
                        gesture |= slider.drag_started();
                        if slider.changed() {
                            node.temperature = Some(tmp.clamp(0.0, 2.0));
                            self.touched.insert(sel);
                            self.dirty = true;
                        }
                        if ui
                            .add_enabled(custom, egui::Button::new("↺").small())
                            .on_hover_text(t(lang, "기본값"))
                            .clicked()
                        {
                            bits.push(Bit::ResetTemp);
                        }
                    });
                    prop_row(ui, t(lang, "최대 토큰"), |ui| {
                        let custom = node.max_tokens.is_some();
                        let mut mt = node.max_tokens.unwrap_or(0);
                        let auto = crate::gui::field_words(ui, t(lang, "기본"));
                        let drag = ui.add(
                            egui::DragValue::new(&mut mt)
                                .range(0.0..=32768.0)
                                .custom_formatter(move |v, _| {
                                    if v == 0.0 {
                                        auto.clone()
                                    } else {
                                        format!("{v:.0}")
                                    }
                                }),
                        );
                        gesture |= drag.drag_started();
                        if drag.changed() {
                            node.max_tokens = (mt != 0).then_some(mt);
                            self.touched.insert(sel);
                            self.dirty = true;
                        }
                        // Nothing to put back while it is the default, whose name is long in
                        // some languages: the button after it ran out of the card.
                        if custom
                            && ui
                                .small_button("↺")
                                .on_hover_text(t(lang, "기본값"))
                                .clicked()
                        {
                            bits.push(Bit::ResetTokens);
                        }
                    });
                    prop_row(ui, t(lang, "추론 깊이"), |ui| {
                        if effort_combo(ui, lang, &mut node.effort, ("insp-effort", sel)) {
                            self.touched.insert(sel);
                            self.dirty = true;
                        }
                    });
                });

                // ── What goes in ──
                section(ui, lang, "입력", false, jump, |ui| {
                    if node.inputs.is_empty() {
                        ui.label(subtle(t(lang, "연결된 입력이 없습니다")));
                    }
                    for src in node.inputs.clone() {
                        let name = names
                            .iter()
                            .find(|(id, _)| *id == src)
                            .map_or("?", |(_, n)| n.as_str());
                        ui.horizontal(|ui| {
                            if ui
                                .small_button("×")
                                .on_hover_text(t(lang, "연결 끊기"))
                                .clicked()
                            {
                                bits.push(Bit::Unlink(src));
                            }
                            let tag = if node.error_link(src) {
                                format!("← {name} ({})", t(lang, "오류 시"))
                            } else {
                                format!("← {name}")
                            };
                            ui.add(egui::Label::new(tag).truncate());
                        });
                    }
                    prop_row(ui, t(lang, "입력 범위"), |ui| {
                        let combo = egui::ComboBox::from_id_salt(("insp-scope", sel))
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
                                        self.touched.insert(sel);
                                        self.dirty = true;
                                    }
                                }
                            });
                        combo.response.on_hover_text(t(
                            lang,
                            "이 노드가 받을 앞 노드 출력: 모든 앞 노드는 긴 체인의 첫 글까지 따라옵니다",
                        ));
                    });
                    if ui
                        .checkbox(&mut node.see_images, t(lang, "이미지도 보내기 (비전)"))
                        .changed()
                    {
                        self.touched.insert(sel);
                        self.dirty = true;
                    }
                    if node.mode.takes_files() {
                        ui.horizontal(|ui| {
                            ui.label(subtle(
                                t(lang, "첨부 파일 {n}개")
                                    .replace("{n}", &node.attachments.len().to_string()),
                            ));
                            if ui.small_button(t(lang, "파일 추가")).clicked() {
                                self.file_dialogs
                                    .ask(crate::filedialog::FileFor::AttachFiles(sel), lang);
                            }
                        });
                        for (i, path) in node.attachments.iter().enumerate() {
                            ui.horizontal(|ui| {
                                if ui
                                    .small_button("×")
                                    .on_hover_text(t(lang, "첨부 빼기"))
                                    .clicked()
                                {
                                    bits.push(Bit::RemoveFile(i));
                                }
                                ui.add(
                                    egui::Label::new(crate::attach::file_name(path)).truncate(),
                                )
                                .on_hover_text(path);
                            });
                        }
                    }
                    if matches!(
                        node.mode,
                        crate::node::NodeMode::SystemWrite | crate::node::NodeMode::FileWrite
                    ) {
                        // The button first, at the right: a file's name takes what is left.
                        egui::Sides::new().shrink_left().truncate().show(
                            ui,
                            |ui| {
                                ui.label(subtle(t(lang, "양식 파일")));
                                match &node.form_file {
                                    Some(path) => {
                                        if ui
                                            .small_button("×")
                                            .on_hover_text(t(lang, "양식 빼기"))
                                            .clicked()
                                        {
                                            bits.push(Bit::RemoveForm);
                                        }
                                        ui.label(crate::attach::file_name(path)).on_hover_text(path);
                                    }
                                    None => {
                                        ui.label(subtle(t(lang, "없음")));
                                    }
                                }
                            },
                            |ui| {
                                if ui
                                    .small_button(t(lang, "양식 고르기"))
                                    .on_hover_text(t(lang, FORM_HELP))
                                    .clicked()
                                {
                                    self.file_dialogs
                                        .ask(crate::filedialog::FileFor::FormFile(sel), lang);
                                }
                            },
                        );
                        if node.form_file.is_some() {
                            let found = form_seen.as_deref();
                            match crate::formcheck::form_ui(ui, lang, found, has_extraction) {
                                Some(crate::formcheck::Asked::Again) => acts.push(Act::FormAgain),
                                Some(crate::formcheck::Asked::Extraction) => {
                                    acts.push(Act::FormExtraction);
                                }
                                None => {}
                            }
                        }
                    }
                });

                // ── How it runs ──
                section(ui, lang, "실행 정책", false, jump, |ui| {
                    if crate::runui::run_policy_fields(ui, lang, node, sel) {
                        self.touched.insert(sel);
                        self.dirty = true;
                    }
                });

                // ── Instructions and skills ──
                section(ui, lang, "역할·스킬", false, jump, |ui| {
                    let system = long_text(
                        ui,
                        Id::unique(("insp-system", sel)),
                        &mut node.system,
                        t(lang, "어시스턴트 말투·역할 지시 (선택):"),
                        6,
                    );
                    armed |= system.gained_focus();
                    if system.changed() {
                        typed = true;
                        self.touched.insert(sel);
                        self.dirty = true;
                    }
                    ui.horizontal_wrapped(|ui| {
                        if !self.config.presets.is_empty() {
                            egui::ComboBox::from_id_salt(("insp-preset", sel))
                                .width(110.0)
                                .selected_text(t(lang, "내 프리셋"))
                                .show_ui(ui, |ui| {
                                    for (i, p) in self.config.presets.iter().enumerate() {
                                        if ui
                                            .selectable_label(false, &p.name)
                                            .on_hover_text(&p.system)
                                            .clicked()
                                        {
                                            bits.push(Bit::ApplyPreset(i));
                                        }
                                    }
                                });
                        }
                        if ui
                            .add_enabled(
                                !node.system.trim().is_empty(),
                                egui::Button::new(t(lang, "프리셋으로 저장")).small(),
                            )
                            .clicked()
                        {
                            acts.push(Act::SavePreset);
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(subtle(t(lang, "스킬:")));
                        for (i, name) in node.skills.iter().enumerate() {
                            if ui
                                .small_button(format!("{name} ×"))
                                .on_hover_text(t(lang, "누르면 이 노드에서 뺍니다"))
                                .clicked()
                            {
                                bits.push(Bit::RemoveSkill(i));
                            }
                        }
                        let choices: Vec<&String> = skill_choices
                            .iter()
                            .filter(|s| !node.skills.contains(s))
                            .collect();
                        if !choices.is_empty() {
                            egui::ComboBox::from_id_salt(("insp-skill-add", sel))
                                .width(90.0)
                                .selected_text(t(lang, "+ 스킬"))
                                .show_ui(ui, |ui| {
                                    for c in choices {
                                        if ui.selectable_label(false, c).clicked() {
                                            bits.push(Bit::AddSkill(c.clone()));
                                        }
                                    }
                                });
                        } else if node.skills.is_empty() {
                            ui.label(subtle(t(lang, "설정 → MCP 연결 → 스킬에서 승인하세요")));
                        }
                    });
                    prop_row(ui, t(lang, "샌드박스"), |ui| {
                        let width = ui.available_width();
                        let hosted = hosted_skills_field(
                            ui,
                            lang,
                            &mut node.hosted_skills,
                            Id::unique(("insp-hosted", sel)),
                            width,
                        );
                        armed |= hosted.gained_focus();
                        if hosted.changed() {
                            typed = true;
                            self.touched.insert(sel);
                            self.dirty = true;
                        }
                    });
                });

                // ── Notes and looks ──
                section(ui, lang, "메모·모양", false, jump, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(subtle(t(lang, "메모:")));
                        if ui
                            .small_button("Aa")
                            .on_hover_text(t(lang, "글자 서식"))
                            .clicked()
                        {
                            self.memo_format = Some(crate::memofont::MemoTarget::Card(sel));
                        }
                    });
                    let memo = long_text(
                        ui,
                        Id::unique(("insp-memo", sel)),
                        &mut node.memo,
                        t(lang, "나만 보는 메모 (모델에 보내지 않음)"),
                        6,
                    );
                    armed |= memo.gained_focus();
                    if memo.changed() {
                        typed = true;
                        self.touched.insert(sel);
                        self.dirty = true;
                    }
                    if look_fields(ui, lang, node, accent, sel) {
                        self.touched.insert(sel);
                        self.dirty = true;
                    }
                });

                // ── When it runs ──
                section(ui, lang, "예약 실행", false, jump, |ui| {
                    if schedule_fields(ui, lang, node, &mut armed, &mut typed) {
                        self.dirty = true;
                    }
                });

                // ── What the last run did ──
                section(ui, lang, "실행 정보", false, jump, |ui| {
                    let info = |ui: &mut egui::Ui, name: &str, value: String| {
                        prop_row(ui, name, |ui| {
                            ui.add(egui::Label::new(value).truncate());
                        });
                    };
                    info(ui, t(lang, "실행 횟수"), node.run_count.to_string());
                    info(
                        ui,
                        t(lang, "출력"),
                        t(lang, "{}자").replace("{}", &node.output.chars().count().to_string()),
                    );
                    if let Some(s) = node.last_secs {
                        info(ui, t(lang, "걸린 시간"), format!("{s:.1}{}", t(lang, "초")));
                    }
                    if let Some(u) = &node.last_usage {
                        info(ui, t(lang, "토큰"), crate::pricing::format_tokens(u));
                        info(
                            ui,
                            t(lang, "비용"),
                            crate::pricing::format_cost(node.last_cost),
                        );
                    }
                    if let Some(done) = node.last_done {
                        info(ui, t(lang, "마지막 실행"), Self::ago_text(lang, done));
                    }
                });
            });
            ui.add_space(6.0);
        });

        // Snapshot first, then the edits that were held back.
        let sel = self.selected.iter().next().copied();
        let released = ui.ctx().input(|i| i.pointer.any_released());
        let clicked = self.take_press_changes(released);
        self.settle_text_undo(armed, typed);
        if gesture || !bits.is_empty() || !clicked.is_empty() {
            self.push_undo_clicked(&clicked);
        }
        if let Some(sel) = sel {
            let had_bits = !bits.is_empty();
            for bit in bits {
                self.apply_inspector_bit(sel, bit);
            }
            if had_bits {
                self.touched.insert(sel);
                self.dirty = true;
            }
            for act in acts {
                match act {
                    Act::Run => self.spawn_generate(sel),
                    Act::Cancel => self.cancel_node(sel),
                    Act::Clone => self.clone_node(sel),
                    Act::Focus => self.focus_node(sel),
                    Act::OutputWindow => self.open_output_window(sel),
                    Act::Delete => self.delete_selected(lang),
                    Act::Deselect => self.selected.clear(),
                    Act::SavePreset => self.save_node_preset(sel),
                    Act::FormAgain => self.look_at_form_again(),
                    Act::FormExtraction => self.add_form_extraction(sel),
                    Act::RunFrom => {
                        self.run_from(sel);
                    }
                    Act::RunUpTo => {
                        self.run_up_to(sel);
                    }
                }
            }
        }
    }

    fn apply_inspector_bit(&mut self, sel: usize, bit: Bit) {
        let preset = match &bit {
            Bit::ApplyPreset(i) => self.config.presets.get(*i).map(|p| p.system.clone()),
            _ => None,
        };
        let Some(n) = self.nodes.iter_mut().find(|n| n.id == sel) else {
            return;
        };
        match bit {
            Bit::Toggle => n.enabled = !n.enabled,
            Bit::ResetTemp => n.temperature = None,
            Bit::ResetTokens => n.max_tokens = None,
            Bit::ResetModel => n.model = None,
            Bit::Unlink(src) => {
                n.remove_input(src);
            }
            Bit::RemoveFile(i) => {
                if i < n.attachments.len() {
                    n.attachments.remove(i);
                }
            }
            Bit::RemoveForm => n.form_file = None,
            Bit::ApplyPreset(_) => {
                if let Some(system) = preset {
                    n.system = system;
                }
            }
            Bit::RemoveSkill(i) => {
                if i < n.skills.len() {
                    n.skills.remove(i);
                }
            }
            Bit::AddSkill(name) => n.skills.push(name),
        }
    }

    /// Batch edits for several selected cards.
    fn multi_select_card(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        let pal = palette(self.config.theme);
        let n = self.selected.len();
        hud_card_frame(pal.window, pal.faint).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(section_title(t(lang, "선택 노드")));
                pill(
                    ui,
                    t(lang, "{n}개 선택됨").replace("{n}", &n.to_string()),
                    pal.faint,
                    INK_SUB,
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button("×")
                        .on_hover_text(t(lang, "선택 해제"))
                        .clicked()
                    {
                        self.selected.clear();
                    }
                });
            });
            if hud_button(ui, t(lang, "▶ 선택 실행"), pal.accent).clicked() {
                self.run_selected();
            }
            ui.horizontal_wrapped(|ui| {
                if ui.small_button(t(lang, "모두 켜기")).clicked() {
                    self.edit_selected(|n| n.enabled = true);
                }
                if ui.small_button(t(lang, "모두 끄기")).clicked() {
                    self.edit_selected(|n| n.enabled = false);
                }
                if ui.small_button(t(lang, "모두 접기")).clicked() {
                    self.edit_selected(|n| n.title_only = true);
                }
                if ui.small_button(t(lang, "모두 펼치기")).clicked() {
                    self.edit_selected(|n| n.title_only = false);
                }
                if ui
                    .small_button(t(lang, "심플"))
                    .on_hover_text(t(lang, "프롬프트만 보기 (심플)"))
                    .clicked()
                {
                    self.run_command(crate::commands::Cmd::Simple, true);
                }
                if ui.small_button(t(lang, "이미지 카드로 보기")).clicked() {
                    self.run_command(crate::commands::Cmd::Picture, true);
                }
                if ui.small_button(t(lang, "이미지만 보기")).clicked() {
                    self.run_command(crate::commands::Cmd::ImageOnly, true);
                }
            });
            let global = self.config.provider;
            prop_row(ui, t(lang, "AI 일괄"), |ui| {
                let follow = t(lang, "설정 따름 ({})").replace("{}", global.short());
                egui::ComboBox::from_id_salt("insp-multi-provider")
                    .selected_text(t(lang, "바꿀 AI 선택"))
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(false, follow).clicked() {
                            self.edit_selected(|n| n.provider = None);
                        }
                        for p in crate::store::Provider::ALL {
                            if ui.selectable_label(false, p.label(lang)).clicked() {
                                self.edit_selected(|n| n.provider = Some(p));
                            }
                        }
                    });
            });
            prop_row(ui, t(lang, "정렬"), |ui| {
                // These go on to the next line.
                ui.style_mut().wrap_mode = None;
                ui.vertical(|ui| self.align_buttons(ui));
            });
            ui.horizontal_wrapped(|ui| {
                if ui.small_button(t(lang, "선택을 그룹으로")).clicked() {
                    self.group_selected();
                }
                if ui.small_button(t(lang, "모두 삭제")).clicked() {
                    self.delete_selected(lang);
                }
            });
        });
    }

    /// One undo step, then the same change on every selected card.
    fn edit_selected(&mut self, edit: impl Fn(&mut PromptNode)) {
        self.push_undo();
        for node in self.nodes.iter_mut() {
            if self.selected.contains(&node.id) {
                edit(node);
            }
        }
        self.dirty = true;
    }
}
