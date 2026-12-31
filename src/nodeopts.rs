//! The options of a node, drawn by one set of functions for the two places that show them:
//! "detail options" on the card and the editor on the right.
//!
//! Each place drew its own copy, and the copies had drifted apart: the card had no knowledge
//! base, no fallback chain and no run policy (12-24, E3), and both showed options that the
//! node's mode does not read (C4). What a mode reads is its line of the table in `modes`.

use eframe::egui::{self, Id};

use crate::cards::provider_combo;
use crate::i18n::{Lang, t};
use crate::inspector::prop_row;
use crate::node::{Effort, InputScope, NodeMode, PromptNode};
use crate::store::{AppConfig, Provider};
use crate::theme::subtle;

/// Where the options are drawn, and what their lists are made of.
pub(crate) struct Place<'a> {
    /// The first word of every id here: the card and the editor show one node at once.
    pub at: &'static str,
    pub id: usize,
    /// The zoom widths are drawn at (1.0 off the canvas).
    pub scale: f32,
    pub cfg: &'a AppConfig,
    /// Models called lately, the last one first.
    pub history: &'a [String],
    /// The skills a node may carry. Asked for only where the list shows.
    pub skills: &'a dyn Fn() -> Vec<String>,
}

/// What came of drawing the options.
#[derive(Default)]
pub(crate) struct Did {
    /// The node was changed.
    pub changed: bool,
    /// A text box took the keyboard; was typed in. The typing is one step to undo.
    pub armed: bool,
    pub typed: bool,
    /// A slider or a number was taken hold of: the step to undo starts here.
    pub grabbed: bool,
    /// The role instruction is to be kept as a preset.
    pub save_preset: bool,
    /// The prompt is.
    pub keep_prompt: bool,
    /// Files are to be picked for the node.
    pub pick_files: bool,
    pub edits: Vec<Edit>,
    /// Boxes with more in them than they show: the wheel is theirs, not the canvas's.
    pub zones: Vec<[f32; 4]>,
}

impl Did {
    fn text(&mut self, field: &egui::Response) {
        self.armed |= field.gained_focus();
        if field.changed() {
            self.typed = true;
            self.changed = true;
        }
    }
}

/// A change made once the step to undo is taken.
pub(crate) enum Edit {
    Toggle,
    NoTemperature,
    NoTokens,
    NoModel,
    Unlink(usize),
    DropFile(usize),
    DropForm,
    Role(String),
    DropSkill(usize),
    AddSkill(String),
    /// A sentence at the head of the prompt (`phrases`).
    Phrase(String, Lang),
    /// A plain card in place of a mode that left the list.
    Unfold(Lang),
}

impl Edit {
    pub fn apply(self, n: &mut PromptNode) {
        fn drop_at<T>(list: &mut Vec<T>, i: usize) {
            if i < list.len() {
                list.remove(i);
            }
        }
        match self {
            Edit::Toggle => n.enabled = !n.enabled,
            Edit::NoTemperature => n.temperature = None,
            Edit::NoTokens => n.max_tokens = None,
            Edit::NoModel => n.model = None,
            Edit::Unlink(src) => {
                n.remove_input(src);
            }
            Edit::DropFile(i) => drop_at(&mut n.attachments, i),
            Edit::DropForm => n.form_file = None,
            Edit::Role(system) => n.system = system,
            Edit::DropSkill(i) => drop_at(&mut n.skills, i),
            Edit::AddSkill(name) => {
                if !n.skills.contains(&name) {
                    n.skills.push(name);
                }
            }
            Edit::Phrase(sentence, lang) => {
                n.prompt = crate::phrases::put(&n.prompt, &sentence, lang);
            }
            Edit::Unfold(lang) => n.unfold(lang),
        }
    }
}

impl Place<'_> {
    /// The id of one of its text boxes.
    pub fn field(&self, name: &str) -> Id {
        Id::unique((format!("{}-{name}", self.at), self.id))
    }

    fn lang(&self) -> Lang {
        self.cfg.lang
    }

    /// Whether the mode reads any option of `model`.
    pub fn has_model(node: &PromptNode) -> bool {
        node.mode.calls_provider()
    }

    /// Whether the mode reads any option of `role`.
    pub fn has_role(node: &PromptNode) -> bool {
        let t = node.traits();
        node.mode.asks_model() || t.skills || t.sandbox
    }

    /// The AI and the model, what answers in their place, and the numbers of the call.
    pub fn model(&self, ui: &mut egui::Ui, node: &mut PromptNode, did: &mut Did) {
        if !Self::has_model(node) {
            return;
        }
        let lang = self.lang();
        let global = self.cfg.provider;
        prop_row(ui, t(lang, "AI"), |ui| {
            let salt = (self.at, self.id);
            let mut to = node.provider;
            if provider_combo(ui, lang, salt, &mut to, global) {
                node.set_provider(to, global);
                did.changed = true;
            }
        });
        // A sub-canvas hands on its AI alone, to the cards in it that pick none.
        if !node.mode.asks_model() {
            return;
        }
        let hint = self.cfg.model_for(node.provider.unwrap_or(global));
        prop_row(ui, t(lang, "모델"), |ui| {
            // Room for the history button as its label measures: a fixed 52 px fit "기록"
            // but pushed "History" past the panel's edge.
            let history = (!self.history.is_empty()).then(|| t(lang, "기록"));
            let reserve = history.map_or(0.0, |label| button_width(ui, label));
            let mut m = node.model.clone().unwrap_or_default();
            let field = ui.add(
                egui::TextEdit::singleline(&mut m)
                    .id(self.field("model"))
                    .desired_width((ui.available_width() - reserve).max(50.0 * self.scale))
                    .hint_text(hint),
            );
            did.text(&field);
            if field.changed() {
                let trimmed = m.trim().to_string();
                node.model = (!trimmed.is_empty()).then_some(trimmed);
            }
            if let Some(label) = history {
                ui.menu_button(label, |ui| {
                    for h in self.history {
                        if ui.selectable_label(false, h).clicked() {
                            node.model = Some(h.clone());
                            did.changed = true;
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text(t(lang, "최근 쓴 모델"));
            }
        });
        if node.model.is_some() && ui.small_button(t(lang, "기본 모델로")).clicked() {
            did.edits.push(Edit::NoModel);
        }
        self.fallbacks(ui, node, did);
        prop_row(ui, t(lang, "온도"), |ui| {
            let room = ui.available_width() - 100.0 * self.scale;
            ui.spacing_mut().slider_width = room.max(40.0 * self.scale);
            let mut value = node.temperature.unwrap_or(1.0);
            let slider = ui.add(egui::Slider::new(&mut value, 0.0..=2.0));
            did.grabbed |= slider.drag_started();
            if slider.changed() {
                node.temperature = Some(value.clamp(0.0, 2.0));
                did.changed = true;
            }
            if ui
                .add_enabled(node.temperature.is_some(), egui::Button::new("↺").small())
                .on_hover_text(t(lang, "기본값"))
                .clicked()
            {
                did.edits.push(Edit::NoTemperature);
            }
        });
        prop_row(ui, t(lang, "최대 토큰"), |ui| {
            let mut most = node.max_tokens.unwrap_or(0);
            let auto = crate::gui::field_words(ui, t(lang, "기본"));
            let drag = ui.add(
                egui::DragValue::new(&mut most)
                    .range(0.0..=32768.0)
                    .custom_formatter(move |v, _| {
                        if v == 0.0 {
                            auto.clone()
                        } else {
                            format!("{v:.0}")
                        }
                    }),
            );
            did.grabbed |= drag.drag_started();
            if drag.changed() {
                node.max_tokens = (most != 0).then_some(most);
                did.changed = true;
            }
            // Nothing to put back while it is the default, whose name is long in some
            // languages: the button after it ran out of the card.
            if node.max_tokens.is_some()
                && ui
                    .small_button("↺")
                    .on_hover_text(t(lang, "기본값"))
                    .clicked()
            {
                did.edits.push(Edit::NoTokens);
            }
        });
        prop_row(ui, t(lang, "추론 깊이"), |ui| {
            did.changed |= effort_combo(ui, lang, &mut node.effort, (self.at, self.id));
        });
        if crate::shape::asked_of(node).is_some() {
            let mut alone = !node.whole_answer;
            let shown = ui
                .checkbox(&mut alone, t(lang, "답에서 숫자·JSON만 남기기"))
                .on_hover_text(t(
                    lang,
                    "프롬프트가 숫자만 또는 JSON만 달라고 할 때, AI가 앞뒤에 덧붙인 풀이나 ``` 표시를 앱이 떼어 냅니다. 어느 것이 답인지 분명하지 않으면 그대로 둡니다",
                ));
            if shown.changed() {
                node.whole_answer = !alone;
                did.changed = true;
            }
        }
    }

    /// The node's fallback chain: a provider and model per step, in order, plus whether a
    /// fallback may leave this PC.
    fn fallbacks(&self, ui: &mut egui::Ui, node: &mut PromptNode, did: &mut Did) {
        let lang = self.lang();
        let mut drop = None;
        for (i, f) in node.fallbacks.iter_mut().enumerate() {
            let name = t(lang, "대체 {n}").replace("{n}", &(i + 1).to_string());
            prop_row(ui, &name, |ui| {
                egui::ComboBox::from_id_salt(("fallback", self.at, self.id, i))
                    .selected_text(f.provider.short())
                    .width(82.0 * self.scale)
                    .show_ui(ui, |ui| {
                        for p in Provider::ALL {
                            did.changed |= ui
                                .selectable_value(&mut f.provider, p, p.label(lang))
                                .changed();
                        }
                    });
                let mut m = f.model.clone().unwrap_or_default();
                let field = ui.add(
                    egui::TextEdit::singleline(&mut m)
                        .id(self.field("fallback-model").with(i))
                        .desired_width(
                            (ui.available_width() - 28.0 * self.scale).max(40.0 * self.scale),
                        )
                        .hint_text(t(lang, "설정의 모델")),
                );
                // Typing is one undo step, as in the other fields (it made none).
                did.text(&field);
                if field.changed() {
                    let m = m.trim().to_string();
                    f.model = (!m.is_empty()).then_some(m);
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
            did.changed = true;
        }
        let own = node.provider.unwrap_or(self.cfg.provider);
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
                let next = Provider::ALL
                    .into_iter()
                    .find(|p| *p != own && *p != Provider::Mock)
                    .unwrap_or(Provider::Mock);
                node.fallbacks.push(crate::node::Fallback {
                    provider: next,
                    model: None,
                });
                did.changed = true;
            }
            if !own.bills() && node.fallbacks.iter().any(|f| f.provider.bills()) {
                did.changed |= ui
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
    }

    /// The knowledge base a search node cannot run without. On the card itself: "pick a
    /// knowledge base" was the only word a card had for it, and the box was in the editor on
    /// the right alone.
    pub fn knowledge(&self, ui: &mut egui::Ui, node: &mut PromptNode, did: &mut Did) {
        let agent = node.mode == NodeMode::Agent;
        if !agent && !matches!(node.mode, NodeMode::Knowledge | NodeMode::KnowledgeAnswer) {
            return;
        }
        let lang = self.lang();
        prop_row(ui, t(lang, "지식 묶음"), |ui| {
            let none = if agent {
                t(lang, "(쓰지 않음)")
            } else {
                t(lang, "(고르세요)")
            };
            let shown = if node.knowledge.is_empty() {
                none
            } else {
                node.knowledge.as_str()
            };
            // The count beside it keeps its room.
            if !agent {
                let room = ui.available_width() - 52.0 * self.scale;
                ui.spacing_mut().combo_width = room.max(40.0 * self.scale);
            }
            egui::ComboBox::from_id_salt(("knowledge", self.at, self.id))
                .selected_text(shown.to_string())
                .show_ui(ui, |ui| {
                    let mut pick = |ui: &mut egui::Ui, name: &str, shown: &str| {
                        did.changed |= ui
                            .selectable_value(&mut node.knowledge, name.to_string(), shown)
                            .changed();
                    };
                    pick(ui, "", none);
                    for kb in &self.cfg.knowledge {
                        pick(ui, &kb.name, &kb.name);
                    }
                })
                .response
                .on_hover_text(t(lang, "설정 → 지식 묶음에서 폴더를 색인해 두세요"));
            if !agent {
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
                    did.changed = true;
                }
            }
        });
    }

    /// What only an agent has: a base to search, a thread of its own, the canvas's memory.
    pub fn agent(&self, ui: &mut egui::Ui, node: &mut PromptNode, did: &mut Did) {
        if node.mode != NodeMode::Agent {
            return;
        }
        let lang = self.lang();
        self.knowledge(ui, node, did);
        if node.provider.unwrap_or(self.cfg.provider) == Provider::Claude {
            did.changed |= ui
                .checkbox(&mut node.claude_thread, t(lang, "Claude 대화 스레드"))
                .on_hover_text(t(
                    lang,
                    "둘째 턴부터 새 턴만 보내 긴 에이전트 루프의 첫 응답이 빨라집니다. 값은 같고, 대화가 Anthropic 서버에 최대 1시간 남아 ZDR·HIPAA 대상이 아닙니다",
                ))
                .changed();
        }
        did.changed |= ui
            .checkbox(
                &mut node.agent_memory,
                t(lang, "기억 도구 (remember·recall)"),
            )
            .on_hover_text(t(
                lang,
                "에이전트가 캔버스 기억을 읽고 남깁니다. 에이전트가 남긴 것은 외부 글로 표시됩니다",
            ))
            .changed();
    }

    /// How much of what comes before it the node is given.
    pub fn inputs(&self, ui: &mut egui::Ui, node: &mut PromptNode, did: &mut Did) {
        let lang = self.lang();
        let traits = node.mode.traits();
        if traits.scope {
            prop_row(ui, t(lang, "입력 범위"), |ui| {
                egui::ComboBox::from_id_salt(("scope", self.at, self.id))
                    .selected_text(node.input_scope.label(lang))
                    .show_ui(ui, |ui| {
                        for scope in [InputScope::All, InputScope::Direct] {
                            did.changed |= ui
                                .selectable_value(&mut node.input_scope, scope, scope.label(lang))
                                .changed();
                        }
                    })
                    .response
                    .on_hover_text(t(
                        lang,
                        "이 노드가 받을 앞 노드 출력: 모든 앞 노드는 긴 체인의 첫 글까지 따라옵니다",
                    ));
            });
        }
        if traits.pictures {
            did.changed |= ui
                .checkbox(&mut node.see_images, t(lang, "이미지도 보내기 (비전)"))
                .on_hover_text(t(
                    lang,
                    "카드 이미지와 연결된 노드의 이미지를 함께 보냅니다 (최대 4장, 5MB가 넘으면 줄여서) — Claude·Gemini·deepseek-flash",
                ))
                .changed();
        }
    }

    /// The files the model analyzes along with the prompt (or the step itself reads).
    pub fn files(&self, ui: &mut egui::Ui, node: &PromptNode, did: &mut Did) {
        if !node.mode.takes_files() {
            return;
        }
        let lang = self.lang();
        ui.horizontal(|ui| {
            ui.label(subtle(
                t(lang, "첨부 파일 {n}개").replace("{n}", &node.attachments.len().to_string()),
            ));
            if ui
                .small_button(t(lang, "파일 추가"))
                .on_hover_text(t(
                    lang,
                    "실행할 때 AI에게 함께 보내 분석하게 합니다. 글·CSV·코드·docx·xlsx·pptx·hwpx·PDF·이미지, 최대 10개입니다. PDF는 Claude와 Gemini가 그대로 읽고, 다른 AI에는 글자만 뽑아 보냅니다",
                ))
                .clicked()
            {
                did.pick_files = true;
            }
        });
        for (i, path) in node.attachments.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui
                    .small_button("×")
                    .on_hover_text(t(lang, "첨부 빼기"))
                    .clicked()
                {
                    did.edits.push(Edit::DropFile(i));
                }
                ui.add(egui::Label::new(crate::attach::file_name(path)).truncate())
                    .on_hover_text(path);
            });
        }
    }

    /// The role instruction with the person's presets, and the skills.
    pub fn role(&self, ui: &mut egui::Ui, node: &mut PromptNode, did: &mut Did) {
        let lang = self.lang();
        let traits = node.traits();
        if node.mode.asks_model() {
            ui.label(subtle(t(lang, "어시스턴트 말투·역할 지시 (선택):")));
            let (field, zone) = long_text(
                ui,
                self.field("system"),
                &mut node.system,
                t(lang, "예: 너는 친절한 한국어 튜터야."),
                6,
            );
            did.text(&field);
            did.zones.extend(zone);
            ui.horizontal_wrapped(|ui| {
                if !self.cfg.presets.is_empty() {
                    egui::ComboBox::from_id_salt(("preset", self.at, self.id))
                        .width(110.0 * self.scale)
                        .selected_text(t(lang, "내 프리셋"))
                        .show_ui(ui, |ui| {
                            for p in &self.cfg.presets {
                                if ui
                                    .selectable_label(false, &p.name)
                                    .on_hover_text(&p.system)
                                    .clicked()
                                {
                                    did.edits.push(Edit::Role(p.system.clone()));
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
                    did.save_preset = true;
                }
            });
        }
        if traits.skills {
            ui.horizontal_wrapped(|ui| {
                ui.label(subtle(t(lang, "스킬:")));
                for (i, name) in node.skills.iter().enumerate() {
                    if ui
                        .small_button(format!("{name} ×"))
                        .on_hover_text(t(lang, "누르면 이 노드에서 뺍니다"))
                        .clicked()
                    {
                        did.edits.push(Edit::DropSkill(i));
                    }
                }
                let choices: Vec<String> = (self.skills)()
                    .into_iter()
                    .filter(|s| !node.skills.contains(s))
                    .collect();
                if !choices.is_empty() {
                    egui::ComboBox::from_id_salt(("skill-add", self.at, self.id))
                        .width(90.0 * self.scale)
                        .selected_text(t(lang, "+ 스킬"))
                        .show_ui(ui, |ui| {
                            for c in choices {
                                if ui.selectable_label(false, &c).clicked() {
                                    did.edits.push(Edit::AddSkill(c));
                                }
                            }
                        });
                } else if node.skills.is_empty() {
                    ui.label(subtle(t(lang, "설정 → MCP 연결 → 스킬에서 승인하세요")));
                }
            });
        }
        if traits.sandbox {
            prop_row(ui, t(lang, "샌드박스"), |ui| {
                let field = self.field("hosted");
                let hosted = hosted_skills_field(ui, lang, &mut node.hosted_skills, field);
                did.text(&hosted);
            });
        }
    }
}

/// How wide a button named `label` is, with the gap before it.
fn button_width(ui: &egui::Ui, label: &str) -> f32 {
    let text = egui::WidgetText::from(label).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    text.size().x + 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x + 2.0
}

/// Reasoning depth. True when it changed.
fn effort_combo(
    ui: &mut egui::Ui,
    lang: Lang,
    effort: &mut Option<Effort>,
    salt: (&str, usize),
) -> bool {
    let shown = effort.map_or(t(lang, "기본"), |e| e.key());
    let mut changed = false;
    egui::ComboBox::from_id_salt(("effort", salt))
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
            "AI가 답하기 전에 얼마나 깊이 생각할지 정합니다. 낮추면 빠르고 싸지만 얕아집니다. low에서 DeepSeek과 이 PC의 AI(Ollama)는 생각하지 않고 바로 답합니다. Meta는 이 설정을 쓰지 않습니다",
        ));
    changed
}

/// Skills a Claude sandbox runs, as a comma-separated box. Rebuilt from the list only while
/// not typing: the join dropped a trailing comma on every frame.
fn hosted_skills_field(
    ui: &mut egui::Ui,
    lang: Lang,
    skills: &mut Vec<String>,
    field: Id,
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
                .desired_width(ui.available_width())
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

/// A multiline box with a height limit, so one long text does not take the whole editor.
/// With it, where the wheel scrolls the box, when it holds more than it shows.
pub(crate) fn long_text(
    ui: &mut egui::Ui,
    field: Id,
    text: &mut String,
    hint: &str,
    max_rows: usize,
) -> (egui::Response, Option<[f32; 4]>) {
    let row = ui.text_style_height(&egui::TextStyle::Body);
    let scroll = egui::ScrollArea::vertical()
        .id_salt(field.with("scroll"))
        .max_height(max_rows as f32 * row + 8.0)
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(text)
                    .id(field)
                    .desired_rows(max_rows.min(3))
                    .hint_text(hint)
                    .desired_width(f32::INFINITY),
            )
        });
    let r = scroll.inner_rect;
    let zone =
        (scroll.content_size.y > r.height() + 0.5).then_some([r.min.x, r.min.y, r.max.x, r.max.y]);
    (scroll.inner, zone)
}
