//! Screens around batch runs: the run settings, the run menu's extra buttons, a node's run
//! policy, and the windows for run variables, run records and taking up an interrupted run.

use eframe::egui;

use crate::gui::OwnUndo as _;
use crate::i18n::{Lang, t};
use crate::menupage::unmarked;
use crate::node::{FailPolicy, MAX_AUTO_RETRIES, NodeMode, PromptNode};
use crate::runctl::{RunRecord, RunState};
use crate::state::App;
use crate::theme::*;

/// How long the first press of "delete" in the run history holds.
const DELETE_AGAIN: std::time::Duration = std::time::Duration::from_secs(4);

/// Local time of a unix second, for lists.
fn when(secs: u64) -> String {
    chrono::DateTime::from_timestamp(secs as i64, 0)
        .map(|d| crate::schedule::fmt_when(d.with_timezone(&chrono::Local)))
        .unwrap_or_default()
}

fn state_label(lang: Lang, state: RunState) -> &'static str {
    match state {
        RunState::Done => t(lang, "완료"),
        RunState::Cancelled => t(lang, "취소"),
        RunState::Interrupted | RunState::Running => t(lang, "중단됨"),
    }
}

/// "$0.0123 · 1,234 tok", the parts that are known.
fn spent_text(record: &RunRecord) -> String {
    let (cost, tokens) = record.spent();
    let mut parts = Vec::new();
    if cost > 0.0 {
        parts.push(format!("${cost:.4}"));
    }
    if tokens > 0 {
        parts.push(format!("{tokens} tok"));
    }
    parts.join(" · ")
}

/// A node's run policy: what it does when an input failed, automatic retries, its own time
/// limit, and (file reading) running on file changes. True when anything changed.
pub(crate) fn run_policy_fields(
    ui: &mut egui::Ui,
    lang: Lang,
    node: &mut PromptNode,
    salt: usize,
) -> bool {
    use crate::inspector::prop_row as row;
    let mut changed = false;
    changed |= row(ui, t(lang, "입력 실패"), |ui| {
        let mut hit = false;
        egui::ComboBox::from_id_salt(("run-policy-fail", salt))
            .selected_text(node.on_input_failed.label(lang))
            .show_ui(ui, |ui| {
                for p in FailPolicy::ALL {
                    hit |= ui
                        .selectable_value(&mut node.on_input_failed, p, p.label(lang))
                        .changed();
                }
            })
            .response
            .on_hover_text(t(
                lang,
                "입력 노드가 실패했을 때: 건너뜀(기본) · 답한 입력만으로 실행 · 실패 내용까지 받아 실행",
            ));
        hit
    });
    changed |= row(ui, t(lang, "재시도"), |ui| {
        let default = node.retry_limit();
        let mut n = node.auto_retries.unwrap_or(default);
        let mut hit = false;
        let drag = ui.add(
            egui::DragValue::new(&mut n)
                .range(0.0..=f64::from(MAX_AUTO_RETRIES))
                .suffix(t(lang, "회")),
        );
        if drag.changed() {
            node.auto_retries = Some(n.min(MAX_AUTO_RETRIES));
            hit = true;
        }
        drag.on_hover_text(t(
            lang,
            "요청 한도(429)·서버 오류·네트워크·시간 초과일 때 잠시 기다렸다가 다시 시도합니다. 파일 쓰기·전송·POST처럼 두 번 하면 안 되는 노드는 기본 0회",
        ));
        if ui
            .add_enabled(node.auto_retries.is_some(), egui::Button::new("↺").small())
            .on_hover_text(t(lang, "기본값"))
            .clicked()
        {
            node.auto_retries = None;
            hit = true;
        }
        hit
    });
    let timed = node.mode.takes_time_limit();
    changed |= timed
        && row(ui, t(lang, "제한 시간"), |ui| {
            let mut secs = node.timeout_secs.unwrap_or(0);
            let follow = crate::gui::field_words(ui, t(lang, "설정 따름"));
            let drag = ui.add(
                egui::DragValue::new(&mut secs)
                    .range(0.0..=crate::run::NODE_TIMEOUT_MAX as f64)
                    .speed(5.0)
                    .custom_formatter(move |v, _| {
                        if v == 0.0 {
                            follow.clone()
                        } else {
                            format!("{v:.0}s")
                        }
                    }),
            );
            let hit = drag.changed();
            if hit {
                node.timeout_secs = (secs > 0).then_some(secs);
            }
            // The least is put in when the typing ends: put in at each key, "300" became 10
            // at its "3" and stayed there (12-22, N1).
            if !drag.has_focus()
                && let Some(short @ 1..=9) = &mut node.timeout_secs
            {
                *short = 10;
            }
            drag.on_hover_text(t(
                lang,
                "이 노드만의 제한 시간(초). 0이면 설정의 값을 씁니다",
            ));
            hit
        });
    // A web node is held too, for the values another program put in its prompt.
    if node.is_taint_sink() || node.mode == NodeMode::SubCanvas || node.sends_own_prompt_out() {
        changed |= ui
            .checkbox(&mut node.trust_inputs, t(lang, "외부 글이 와도 실행"))
            .on_hover_text(t(
                lang,
                "웹·HTTP·에이전트에서 온 글이 입력에 섞여도 묻지 않고 실행합니다 (그 글을 쓴 사람이 이 노드를 조종할 수 있음)",
            ))
            .changed();
    }
    if node.mode == NodeMode::FileRead {
        changed |= ui
            .checkbox(&mut node.watch_files, t(lang, "파일이 바뀌면 실행 (뒤 노드까지)"))
            .on_hover_text(t(
                lang,
                "읽는 파일의 크기나 수정 시각이 바뀌면 이 노드와 그 뒤 노드를 실행합니다 (몇 초마다 확인)",
            ))
            .changed();
    }
    changed
}

/// The rows of a run to show: those that say `text`, all of them when it is the run that does
/// (its day, its variables), and with `failed` those that failed.
fn rows_that_fit(rec: &RunRecord, text: &str, failed: bool) -> Vec<usize> {
    let mut rows: Vec<usize> = (0..rec.nodes.len()).collect();
    if failed {
        rows.retain(|i| rec.nodes[*i].failed());
    }
    if !text.is_empty() {
        let says = |i: &usize| {
            let n = &rec.nodes[*i];
            n.title.to_lowercase().contains(text) || n.output.to_lowercase().contains(text)
        };
        let some: Vec<usize> = rows.iter().copied().filter(says).collect();
        if !some.is_empty() {
            rows = some;
        }
    }
    rows
}

impl App {
    /// Settings → AI: how batches run (slots, reuse, budget, records).
    pub(crate) fn settings_run(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        ui.label(section_title(t(lang, "일괄 실행")));
        let before = (
            self.config.max_concurrent,
            self.config.provider_concurrent,
            self.config.reuse_unchanged,
            self.config.budget_usd,
            self.config.budget_tokens,
            self.config.keep_runs,
        );
        let before_safety = self.config.python_env_all;
        let max = f64::from(crate::store::MAX_CONCURRENT);
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "동시 실행 상한"));
            ui.add(egui::DragValue::new(&mut self.config.max_concurrent).range(1.0..=max))
                .on_hover_text(t(
                    lang,
                    "모델·웹·프로세스처럼 밖으로 나가는 작업을 한 번에 몇 개까지 돌릴지 (템플릿 같은 로컬 단계와 데모는 세지 않음)",
                ));
            ui.label(t(lang, "AI 공급자별"));
            ui.add(egui::DragValue::new(&mut self.config.provider_concurrent).range(1.0..=max))
                .on_hover_text(t(lang, "공급자 하나에 동시에 보내는 요청 수 (요청 한도 429를 피함)"));
        });
        ui.checkbox(
            &mut self.config.reuse_unchanged,
            t(lang, "바뀐 것만 실행 (같은 입력이면 지난 답 재사용)"),
        )
        .on_hover_text(t(
            lang,
            "프롬프트·모델·입력·첨부가 지난 성공 실행과 같으면 다시 부르지 않습니다. 웹·파일·에이전트·전송 노드는 항상 실행하고, 노드를 직접 실행하면 항상 새로 부릅니다",
        ));
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "실행당 비용 상한 $"));
            ui.add(
                egui::DragValue::new(&mut self.config.budget_usd)
                    .range(0.0..=10_000.0)
                    .speed(0.05)
                    .max_decimals(2),
            );
            ui.label(t(lang, "토큰 상한"));
            ui.add(
                egui::DragValue::new(&mut self.config.budget_tokens)
                    .range(0.0..=1e10)
                    .speed(1000.0),
            );
        });
        ui.label(subtle(t(
            lang,
            "0이면 제한 없음. 상한에 닿으면 남은 유료 노드를 건너뜁니다 (가격을 모르는 모델은 토큰 상한으로만 막힘).",
        )));
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "실행 기록 보관"));
            ui.add(egui::DragValue::new(&mut self.config.keep_runs).range(0.0..=500.0))
                .on_hover_text(t(
                    lang,
                    "최근 실행을 몇 개까지 남길지. 0이면 기록하지 않고, 앱이 꺼진 실행도 이어서 할 수 없습니다",
                ));
            ui.label(subtle(t(lang, "개 (0 = 끔)")));
        });
        ui.checkbox(
            &mut self.config.python_env_all,
            t(lang, "파이썬에 환경 변수 전부 넘기기"),
        )
        .on_hover_text(t(
            lang,
            "끄면 파이썬은 실행에 필요한 것(PATH·TEMP·PYTHON… 등)만 받고, 셸에 있는 API 키 같은 값은 받지 않습니다",
        ));
        let after = (
            self.config.max_concurrent,
            self.config.provider_concurrent,
            self.config.reuse_unchanged,
            self.config.budget_usd,
            self.config.budget_tokens,
            self.config.keep_runs,
        );
        let after_safety = self.config.python_env_all;
        if before != after || before_safety != after_safety {
            self.config.budget_usd = self.config.budget_usd.max(0.0);
            self.mark_dirty();
        }
    }

    /// Settings › Approvals: what waits for a person, and which waits may answer themselves.
    pub(crate) fn settings_approvals(&mut self, ui: &mut egui::Ui) {
        use crate::store::AutoApprove;
        let lang = self.config.lang;
        ui.label(section_title(t(lang, "사용자 승인")));
        ui.label(subtle(t(
            lang,
            "승인 노드와 실행 전 확인은 사람이 답할 때까지 기다립니다. 예약 실행처럼 아무도 화면을 보지 않을 때는 여기서 자동 승인을 켤 수 있습니다.",
        )));
        ui.checkbox(
            &mut self.config.outside_text_gate,
            t(lang, "외부 글이 섞이면 실행 전에 묻기"),
        )
        .on_hover_text(t(
            lang,
            "웹·HTTP·에이전트에서 온 글이 입력에 있으면 HTTP·알림·파이썬·에이전트·시스템 출력 노드가 승인을 기다립니다 (승인 노드를 거친 글은 묻지 않음)",
        ));
        ui.add_space(6.0);
        ui.label(egui::RichText::new(t(lang, "자동 승인")).strong());
        let secs = self.config.auto_approve_secs;
        let after = t(lang, "{n}초 뒤 자동 승인").replace("{n}", &secs.to_string());
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "승인 노드"));
            ui.radio_value(
                &mut self.config.auto_approve_nodes,
                AutoApprove::Ask,
                t(lang, "묻기"),
            )
            .on_hover_text(t(lang, "사람이 승인하거나 거절할 때까지 기다립니다"));
            ui.radio_value(
                &mut self.config.auto_approve_nodes,
                AutoApprove::After,
                after.as_str(),
            )
            .on_hover_text(t(
                lang,
                "승인 카드를 보여 주고 알림도 보냅니다. 그 시간 안에 아무도 답하지 않으면 받은 글을 그대로 넘깁니다",
            ));
            ui.radio_value(
                &mut self.config.auto_approve_nodes,
                AutoApprove::Now,
                t(lang, "바로 자동 승인"),
            )
            .on_hover_text(t(
                lang,
                "묻지 않고 받은 글을 그대로 다음 노드로 넘깁니다. 승인 노드가 없는 것과 같습니다",
            ));
        });
        let gate = self.config.outside_text_gate;
        ui.add_enabled_ui(gate, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(t(lang, "외부 글 확인"));
                // "At once" would be the check turned off, which the box above already is.
                if self.config.auto_approve_outside == AutoApprove::Now {
                    self.config.auto_approve_outside = AutoApprove::After;
                }
                ui.radio_value(
                    &mut self.config.auto_approve_outside,
                    AutoApprove::Ask,
                    t(lang, "묻기"),
                )
                .on_hover_text(t(lang, "사람이 승인하거나 거절할 때까지 기다립니다"));
                ui.radio_value(
                    &mut self.config.auto_approve_outside,
                    AutoApprove::After,
                    after.as_str(),
                )
                .on_hover_text(t(
                    lang,
                    "외부 글이나 MCP로 받은 실행 변수가 들어간 HTTP·알림·파이썬·에이전트 노드를, 그 시간 안에 아무도 거절하지 않으면 실행합니다",
                ));
            });
        })
        .response
        .on_disabled_hover_text(t(
            lang,
            "위의 '외부 글이 섞이면 실행 전에 묻기'가 꺼져 있어 묻지 않고 실행합니다",
        ));
        let range = crate::store::AUTO_APPROVE_SECS;
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "기다리는 시간"));
            ui.add(
                egui::DragValue::new(&mut self.config.auto_approve_secs)
                    .range(*range.start()..=*range.end())
                    .speed(1.0),
            )
            .on_hover_text(t(
                lang,
                "'초 뒤 자동 승인'이 사람의 답을 기다리는 시간 (5초 ~ 24시간)",
            ));
            ui.label(subtle(t(lang, "초")));
        });
        if self.config.auto_approve_nodes != AutoApprove::Ask
            || (gate && self.config.auto_approve_outside != AutoApprove::Ask)
        {
            ui.label(
                egui::RichText::new(t(
                    lang,
                    "다른 사람이 만든 캔버스를 실행할 때는 꺼 두세요. 기다리는 동안 카드의 '자동 승인 멈춤'으로 그 한 번은 사람이 답하게 할 수 있습니다.",
                ))
                .color(crate::theme::warn_ink(ui)),
            );
        }
        ui.label(subtle(t(
            lang,
            "다른 곳에서 온 캔버스의 확인은 자동 승인하지 않습니다 (실행 메뉴의 '이 캔버스 믿기'로 직접). 시스템 출력 폴더의 자동 승인은 웹·파일 탭에 있습니다. 이 설정은 이 PC에만 저장되고 캔버스 파일로 옮겨 가지 않습니다.",
        )));
    }

    /// What waits on the run page for an answer: a run the cost cap held back, a canvas from
    /// elsewhere to trust. The rail marks the page while there is any.
    pub(crate) fn run_alerts(&self) -> Vec<&'static str> {
        let lang = self.config.lang;
        let mut alerts = Vec::new();
        if let Some(b) = &self.runctl.blocked {
            alerts.push(t(
                lang,
                if b.why.is_some() {
                    "시작 전 확인을 기다리는 실행이 있습니다"
                } else {
                    "예상 비용이 상한을 넘어 멈춘 실행이 있습니다"
                },
            ));
        }
        if self.asks_trust() {
            alerts.push(t(lang, "다른 곳에서 온 캔버스"));
        }
        alerts
    }

    /// The canvas came from elsewhere and has cards that act: a run of them would ask.
    fn asks_trust(&self) -> bool {
        self.untrusted && self.nodes.iter().any(|n| n.needs_trust())
    }

    /// The questions of `run_alerts`, with their buttons, at the top of the run page: at its
    /// foot they were out of sight below the schedule.
    pub(crate) fn run_alert_rows(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        if let Some(b) = &self.runctl.blocked {
            let (pace, cheaper) = (b.pace, b.cheaper);
            let mut start: Option<fn(&mut App)> = None;
            let why = b
                .why
                .as_deref()
                .unwrap_or_else(|| t(lang, "예상 비용이 상한을 넘어 멈춘 실행이 있습니다"));
            ui.label(egui::RichText::new(why).color(crate::theme::warn_ink(ui)));
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(t(lang, "그래도 실행"))
                    .on_hover_text(t(
                        lang,
                        "멈춘 실행을 시작합니다. 실행 중에 상한에 닿으면 남은 유료 노드는 여전히 건너뜁니다",
                    ))
                    .clicked()
                {
                    start = Some(App::run_anyway);
                }
                if let Some(secs) = pace.and_then(|p| p.faster) {
                    let most = crate::store::MAX_CONCURRENT.to_string();
                    let time = crate::speech::duration_text(lang, secs);
                    let label = t(lang, "한 번에 {n}개로 올리고 실행 (약 {time})")
                        .replace("{n}", &most)
                        .replace("{time}", &time);
                    if ui
                        .button(label)
                        .on_hover_text(
                            t(
                                lang,
                                "설정 → AI의 동시 실행 상한과 AI 공급자별 수를 {n}개로 바꾸고 시작합니다. 요청 한도에 걸리면 앱이 한 번에 보내는 수를 저절로 줄입니다",
                            )
                            .replace("{n}", &most),
                        )
                        .clicked()
                    {
                        start = Some(App::run_faster);
                    }
                }
                if cheaper
                    && ui
                        .button(t(lang, "할인 실행 (절반 요금, 최대 하루)"))
                        .on_hover_text(t(
                            lang,
                            "켜진 노드를 실행하되 Claude 노드는 Message Batches로 반값에 보냅니다. 연결 단계마다 답이 오기까지 최대 24시간 걸리고, 앱을 닫았다 열어도 이어서 받습니다",
                        ))
                        .clicked()
                {
                    start = Some(App::run_cheaper);
                }
                if ui.button(t(lang, "취소")).clicked() {
                    self.runctl.blocked = None;
                }
            });
            if let Some(start) = start {
                start(self);
            }
        }
        if self.asks_trust() {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(t(lang, "다른 곳에서 온 캔버스"))
                        .color(crate::theme::warn_ink(ui))
                        .strong(),
                )
                .on_hover_text(t(
                    lang,
                    "파이썬·HTTP·파일 쓰기·알림·에이전트·하위 캔버스 노드는 처음 실행할 때 묻습니다",
                ));
                if ui
                    .small_button(t(lang, "이 캔버스 믿기"))
                    .on_hover_text(t(lang, "노드의 코드와 주소를 확인한 뒤에 누르세요"))
                    .clicked()
                {
                    self.trust_canvas();
                }
            });
        }
    }

    /// The run page's foot: run the failed ones again, the discounted run and the cost,
    /// then the windows of runs and evaluation, as rows.
    pub(crate) fn run_menu_extras(&mut self, ui: &mut egui::Ui) {
        use crate::gui::{Icon, MenuRow, menu_section};
        let lang = self.config.lang;
        let pal = palette(self.config.theme);
        let failed = self.runctl.last_batch.as_ref().map_or(0, |b| {
            b.failed
                .iter()
                .filter(|id| self.nodes.iter().any(|n| n.id == **id))
                .count()
        });
        let running = self.batch.is_active();
        let busy_reason = t(lang, "실행이 끝나거나 멈춘 뒤에 시작할 수 있습니다");
        let busy_or = |tip: &'static str| if running { busy_reason } else { tip };
        menu_section(ui, t(lang, "비용"));
        // Shown only when there is something to run again.
        if failed > 0 {
            let label = t(lang, "▶ 실패한 것만 다시 ({n})").replace("{n}", &failed.to_string());
            if MenuRow::new(Icon::Play, unmarked(&label))
                .tip(busy_or(t(
                    lang,
                    "직전 실행에서 실패·건너뜀·중단된 노드만 다시 실행합니다 (성공한 앞 노드의 답을 그대로 씀)",
                )))
                .enabled(!running)
                .show(ui, &pal)
                .clicked()
            {
                self.run_failed_again();
            }
        }
        self.poll_estimate();
        if MenuRow::new(Icon::Play, unmarked(t(lang, "▶ 할인 실행 −50%")))
            .tip(busy_or(t(
                lang,
                "켜진 노드를 실행하되 Claude 노드는 Message Batches로 반값에 보냅니다. 연결 단계마다 답이 오기까지 최대 24시간 걸리고, 앱을 닫았다 열어도 이어서 받습니다",
            )))
            .enabled(!running)
            .show(ui, &pal)
            .clicked()
        {
            self.run_discounted();
        }
        let working = if self.runctl.estimate_job.is_some() {
            "…"
        } else {
            ""
        };
        if MenuRow::new(Icon::Chart, t(lang, "예상 비용"))
            .value(working)
            .tip(t(
                lang,
                "켜진 노드를 지금 실행하면 대략 얼마가 드는지 (Claude 노드의 입력은 Claude가 무료로 셈)",
            ))
            .show(ui, &pal)
            .clicked()
        {
            self.spawn_estimate();
        }
        if let Some(est) = &self.runctl.estimate {
            ui.add(egui::Label::new(subtle(est.line(lang))).wrap());
        }
        // The five windows of runs and evaluation, as rows: behind a drop-down menu they
        // were out of sight. Memory and variables show their count at the right.
        menu_section(ui, t(lang, "기록·평가"));
        let mem = self.extras.memory.len().to_string();
        let vars = self.vars.len().to_string();
        let rows: [(Icon, &str, &str, &str, bool); 5] = [
            (
                Icon::Clock,
                t(lang, "실행 기록"),
                "",
                t(lang, "지난 실행의 결과·비용을 보고 되돌립니다"),
                self.runctl.history_open,
            ),
            (
                Icon::Layers,
                t(lang, "판 이력"),
                "",
                t(lang, "실행할 때의 캔버스를 비교하고 되돌립니다"),
                self.versions_open,
            ),
            (
                Icon::Bookmark,
                t(lang, "기억"),
                &mem,
                t(lang, "캔버스가 실행 사이에 남긴 것을 보고 고칩니다"),
                self.memory_open,
            ),
            (
                Icon::ListCheck,
                t(lang, "평가 스위트"),
                "",
                t(
                    lang,
                    "데이터셋의 행마다 돌려 답을 검사하고 지난번과 비교합니다",
                ),
                self.suites_open,
            ),
            (
                Icon::Braces,
                t(lang, "실행 변수"),
                &vars,
                t(lang, "프롬프트의 {{var.이름}}을 실행할 때 채웁니다"),
                self.runctl.vars_open,
            ),
        ];
        let mut hit = None;
        for (i, (icon, label, value, tip, open)) in rows.into_iter().enumerate() {
            if MenuRow::new(icon, label)
                .value(value)
                .tip(tip)
                .open(open)
                .show(ui, &pal)
                .clicked()
            {
                hit = Some(i);
            }
        }
        match hit {
            Some(0) => {
                self.runctl.history_open = !self.runctl.history_open;
                self.runctl.history = None;
                self.runctl.history_whole = None;
            }
            Some(1) => self.versions_open = !self.versions_open,
            Some(2) => self.memory_open = !self.memory_open,
            Some(3) => self.suites_open = !self.suites_open,
            Some(4) => self.runctl.vars_open = !self.runctl.vars_open,
            _ => {}
        }
    }

    /// The windows of this module, when open.
    pub(crate) fn render_run_windows(&mut self, ctx: &egui::Context) {
        self.render_resume_offer(ctx);
        self.render_vars_window(ctx);
        self.render_history_window(ctx);
        self.render_suites_window(ctx);
        self.render_versions_window(ctx);
        self.render_ask_window(ctx);
        self.render_memory_window(ctx);
    }

    /// Offers to take up the run the app went away during.
    fn render_resume_offer(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        let Some(rec) = &self.runctl.resume else {
            return;
        };
        let info = t(
            lang,
            "{when}에 시작한 실행이 끝나지 않았습니다 ({done}/{n} 완료).",
        )
        .replace("{when}", &when(rec.started))
        .replace("{done}", &rec.done.len().to_string())
        .replace("{n}", &rec.queue.len().to_string());
        self.stage_modal_rect(ctx, "modal-resume");
        let mut pick = None;
        let pal = crate::theme::palette(self.config.theme);
        // Waits for an answer: no close button, and Esc leaves it (see `esc_closes`).
        let mut open = true;
        crate::gui::Shell::new(
            "modal-resume",
            crate::gui::Icon::Clock,
            t(lang, "중단된 실행"),
            lang,
            self.config.theme,
        )
        .size(460.0, 200.0)
        .confirm()
        .no_close()
        .show(ctx, &mut open, |ui| {
            ui.label(info);
            ui.label(subtle(t(
                lang,
                "이어서 하면 끝난 노드의 답은 두고 나머지만 실행합니다. 꺼질 때 파일을 쓰거나 보내던 노드는 다시 하지 않고 '결과 모름'으로 남깁니다.",
            )));
            use crate::gui::Weight::{Danger, Primary};
            match crate::gui::footer(
                ui,
                &pal,
                &[(t(lang, "이어서 실행"), Primary), (t(lang, "버리기"), Danger)],
            ) {
                Some(0) => pick = Some(true),
                Some(_) => pick = Some(false),
                None => {}
            }
        });
        match pick {
            Some(true) => self.resume_run(),
            Some(false) => self.drop_resume(),
            None => {}
        }
    }

    /// Edits the canvas's run variables.
    fn render_vars_window(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        if !self.runctl.vars_open {
            return;
        }
        self.stage_modal_rect(ctx, "modal-vars");
        let mut open = true;
        let mut changed = false;
        let mut remove = None;
        let pal = crate::theme::palette(self.config.theme);
        crate::gui::Shell::new(
            "modal-vars",
            crate::gui::Icon::Braces,
            t(lang, "실행 변수"),
            lang,
            self.config.theme,
        )
        .subtitle(t(lang, "프롬프트의 {{var.이름}}을 실행할 때 채웁니다"))
        .size(460.0, 320.0)
        .min_size(340.0, 220.0)
        // Many variables grew it past the screen, "add" and its other buttons below.
        .scroll()
        .show(ctx, &mut open, |ui| {
                ui.label(subtle(t(
                    lang,
                    "프롬프트·역할 지시에 {{var.이름}}으로 쓰면 실행할 때 값이 들어갑니다. 앞 노드의 출력 안에 있는 {{var.…}}은 채우지 않습니다.",
                )));
                ui.label(subtle(t(
                    lang,
                    "날짜는 변수를 만들지 않아도 됩니다: {{var.오늘}} 2026-12-31 · {{var.지금}} 날짜와 시각 · {{var.시각}} 14-05. 파일 이름에도 쓸 수 있습니다: 보고서 {{var.오늘}}.md",
                )));
                ui.label(subtle(t(
                    lang,
                    "변수는 캔버스와 함께 저장됩니다. 이름에 key·token·secret이 들어가면 내보낼 때 값을 지웁니다.",
                )));
                ui.add_space(4.0);
                // The fields share the window's width: fixed 130 + 220 px ran past a narrow one.
                let height = ui.spacing().interact_size.y;
                let row_w = ui.available_width() - 28.0 - 2.0 * ui.spacing().item_spacing.x;
                let name_w = (row_w * 0.38).max(80.0);
                let value_w = (row_w - name_w).max(80.0);
                for (i, var) in self.vars.iter_mut().enumerate() {
                    let ok = crate::runctl::valid_var_name(&var.name);
                    ui.horizontal(|ui| {
                        let name = ui.add_sized(
                            [name_w, height],
                            egui::TextEdit::singleline(&mut var.name)
                                .hint_text(t(lang, "이름"))
                                .text_color_opt((!ok).then_some(crate::theme::err_ink())),
                        ).own_undo();
                        let secret = var.is_secret();
                        let value = ui.add_sized(
                            [value_w, height],
                            egui::TextEdit::singleline(&mut var.value)
                                .password(secret)
                                .hint_text(t(lang, "값")),
                        ).own_undo();
                        changed |= name.changed() || value.changed();
                        if crate::gui::icon_button(ui, &pal, crate::gui::Icon::Close, t(lang, "삭제"))
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    });
                }
                if ui.button(t(lang, "＋ 변수 추가")).clicked() {
                    let n = self.vars.len() + 1;
                    self.vars.push(crate::store::RunVar {
                        name: format!("var{n}"),
                        value: String::new(),
                    });
                    changed = true;
                }
                if self
                    .vars
                    .iter()
                    .any(|v| !crate::runctl::valid_var_name(&v.name))
                {
                    ui.label(
                        egui::RichText::new(t(
                            lang,
                            "빨간 이름은 쓸 수 없습니다 (글자·숫자·_·-·. 만, 띄어쓰기 없이).",
                        ))
                        .color(crate::theme::err_ink()),
                    );
                }
            });
        if let Some(i) = remove {
            self.vars.remove(i);
            changed = true;
        }
        if changed {
            self.mark_dirty();
        }
        self.runctl.vars_open = open;
    }

    /// Past runs: what each node answered and cost, and putting a run's answers back.
    fn render_history_window(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        self.poll_deleted_records(ctx);
        if !self.runctl.history_open {
            return;
        }
        self.read_history(ctx);
        self.stage_modal_rect(ctx, "modal-history");
        let reading = self.runctl.history.is_none();
        // Let go for the frame, as the list below; put back at its end.
        let whole = self.runctl.history_whole.take();
        // Borrowed for the frame, not copied: each record holds every node's output, and
        // this copied all of them every frame the window was open.
        let records = self.runctl.history.take().unwrap_or_default();
        self.find_in_history(ctx, &records);
        let hits = self.runctl.history_hits.as_ref();
        let sought = hits.map(|h| h.text.clone()).unwrap_or_default();
        let looking = hits.is_some_and(|h| h.rx.is_some());
        let failed_only = self.runctl.history_failed;
        let listed: Vec<&std::sync::Arc<RunRecord>> = (records.iter())
            .filter(|r| hits.is_none_or(|h| h.ids.contains(&r.id)))
            .filter(|r| !failed_only || r.nodes.iter().any(|n| n.failed()))
            .collect();
        let narrowed = failed_only || !sought.is_empty();
        let mut open = true;
        let mut pick = self.runctl.history_pick.clone();
        let mut restore: Option<RunRecord> = None;
        let mut replay: Option<RunRecord> = None;
        let mut refresh = false;
        let going = self.runs_going(&records);
        let mut marked = std::mem::take(&mut self.runctl.history_marked);
        // One that is not listed any more is not deleted with the others.
        marked.retain(|id| !going.contains(id) && listed.iter().any(|r| r.id == *id));
        let armed = self
            .runctl
            .history_armed
            .filter(|(all, at)| at.elapsed() < DELETE_AGAIN && (*all || !marked.is_empty()))
            .map(|(all, _)| all);
        let mut delete: Option<bool> = None;
        let pal = crate::theme::palette(self.config.theme);
        crate::gui::Shell::new(
            "modal-history",
            crate::gui::Icon::Clock,
            t(lang, "실행 기록"),
            lang,
            self.config.theme,
        )
        .subtitle(t(lang, "지난 실행의 결과·비용을 보고 되돌립니다"))
        .size(680.0, 460.0)
        .min_size(420.0, 260.0)
        .show(ctx, &mut open, |ui| {
                if self.config.keep_runs == 0 {
                    ui.label(subtle(t(lang, "설정에서 실행 기록 보관이 꺼져 있습니다.")));
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(subtle(t(lang, "{n}개").replace("{n}", &records.len().to_string())));
                    if ui.small_button(t(lang, "새로 고침")).clicked() {
                        refresh = true;
                    }
                    let free = || listed.iter().filter(|r| !going.contains(&r.id));
                    let count = free().count();
                    if count == 0 {
                        return;
                    }
                    ui.separator();
                    let every = marked.len() == count;
                    let tick = if every { "선택 해제" } else { "전체 선택" };
                    if ui.small_button(t(lang, tick)).clicked() {
                        marked.clear();
                        if !every {
                            marked.extend(free().map(|r| r.id.clone()));
                        }
                        // What a second press would delete is not what it was.
                        self.runctl.history_armed = None;
                    }
                    let mut press = |all: bool, label: String, on: bool| {
                        let label = if armed == Some(all) {
                            t(lang, "정말 지우기").to_string()
                        } else {
                            label
                        };
                        let ink = if on { crate::theme::err_ink() } else { subtle_ink() };
                        let button = egui::Button::new(egui::RichText::new(label).color(ink));
                        if ui.add_enabled(on, button.small()).clicked() {
                            delete = Some(all);
                        }
                    };
                    let mut label = t(lang, "선택 삭제").to_string();
                    if !marked.is_empty() {
                        label = format!("{label} ({})", marked.len());
                    }
                    press(false, label, !marked.is_empty());
                    // "All" is said of those listed: with some left out it is not offered.
                    if !narrowed {
                        press(true, t(lang, "전체 삭제").to_string(), true);
                    }
                });
                ui.horizontal(|ui| {
                    let hint = t(lang, "찾기: 노드 이름·답·변수·날짜");
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut self.runctl.history_find)
                            .hint_text(hint)
                            .desired_width(240.0),
                    );
                    field.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::TextInput, true, hint)
                    });
                    ui.checkbox(&mut self.runctl.history_failed, t(lang, "실패만"))
                        .on_hover_text(t(lang, "실패한 노드가 있는 실행과 그 노드만 보입니다"));
                    if narrowed {
                        ui.label(subtle(
                            t(lang, "{n}개 중 {m}개")
                                .replace("{n}", &records.len().to_string())
                                .replace("{m}", &listed.len().to_string()),
                        ));
                    }
                    if looking {
                        ui.spinner();
                    }
                });
                if reading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(subtle(t(lang, "기록을 읽는 중…")));
                    });
                    return;
                }
                if records.is_empty() {
                    ui.add_space(20.0);
                    ui.vertical_centered(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::hover());
                        crate::gui::paint_icon(ui.painter(), r, crate::gui::Icon::Clock, subtle_ink());
                        ui.label(subtle(t(lang, "아직 기록된 실행이 없습니다.")));
                    });
                    return;
                }
                ui.columns(2, |cols| {
                    egui::ScrollArea::vertical()
                        .id_salt("history-list")
                        .show(&mut cols[0], |ui| {
                            if listed.is_empty() && !looking {
                                ui.label(subtle(t(lang, "찾는 실행이 없습니다.")));
                            }
                            for rec in listed.iter().copied() {
                                let failed = rec.nodes.iter().filter(|n| n.failed()).count();
                                let title = format!(
                                    "{} · {}",
                                    when(rec.started),
                                    state_label(lang, rec.state)
                                );
                                let mut line = format!("{}/{}", rec.nodes.len(), rec.queue.len());
                                if failed > 0 {
                                    line.push_str(
                                        &t(lang, " · 실패 {n}").replace("{n}", &failed.to_string()),
                                    );
                                }
                                let spent = spent_text(rec);
                                if !spent.is_empty() {
                                    line.push_str(&format!(" · {spent}"));
                                }
                                let on = pick.as_deref() == Some(rec.id.as_str());
                                ui.horizontal(|ui| {
                                    let mut tick = marked.contains(&rec.id);
                                    let free = !going.contains(&rec.id);
                                    let tick_box = egui::Checkbox::without_text(&mut tick);
                                    // Beside the title, the row's first line.
                                    let resp = ui
                                        .vertical(|ui| {
                                            ui.add_space(5.0);
                                            ui.add_enabled(free, tick_box)
                                        })
                                        .inner;
                                    resp.widget_info(|| {
                                        let role = egui::Role::CheckBox;
                                        egui::WidgetInfo::selected(role, free, tick, &title)
                                    });
                                    if resp.changed() {
                                        self.runctl.history_armed = None;
                                        if tick {
                                            marked.insert(rec.id.clone());
                                        } else {
                                            marked.remove(&rec.id);
                                        }
                                    }
                                    if crate::gui::list_row(ui, &pal, on, &title, &line).clicked()
                                    {
                                        pick = Some(rec.id.clone());
                                    }
                                });
                                ui.add_space(2.0);
                            }
                        });
                    let ui = &mut cols[1];
                    let Some(i) = pick
                        .as_ref()
                        .and_then(|id| records.iter().position(|r| &r.id == id))
                    else {
                        ui.label(subtle(t(lang, "왼쪽에서 실행을 고르세요.")));
                        return;
                    };
                    let rec = &records[i];
                    let whole = whole.as_ref().filter(|w| w.id == rec.id);
                    // With its answers, and the run before it to show what changed.
                    let (rec, older) = match whole.map(|w| (&w.got.0, &w.got.1)) {
                        Some((Some(rec), older)) => (rec, older.as_ref()),
                        _ => {
                            ui.label(section_title(&when(rec.started)));
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(subtle(t(lang, "기록을 읽는 중…")));
                            });
                            return;
                        }
                    };
                    ui.label(section_title(&when(rec.started)));
                    ui.label(subtle(format!(
                        "{} · {}",
                        rec.mode.label(lang),
                        state_label(lang, rec.state)
                    )));
                    if !rec.vars.is_empty() {
                        let vars: Vec<String> = rec
                            .vars
                            .iter()
                            .map(|v| format!("{}={}", v.name, v.value))
                            .collect();
                        ui.label(subtle(vars.join(", ")));
                    }
                    if ui
                        .button(t(lang, "이 실행의 답으로 되돌리기"))
                        .on_hover_text(t(
                            lang,
                            "같은 노드(번호·제목)에 이 실행의 출력을 다시 넣습니다. Ctrl+Z로 취소할 수 있습니다",
                        ))
                        .clicked()
                    {
                        restore = Some(rec.clone());
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(
                                !self.batch.is_active(),
                                egui::Button::new(t(lang, "이 기록으로 재생 실행")),
                            )
                            .on_hover_text(t(
                                lang,
                                "켜진 노드를 실행하되, 받은 것이 이 기록 때와 같은 노드는 기록된 답을 씁니다 (호출·전송·파일 쓰기 없음). 바뀐 노드만 실제로 실행합니다",
                            ))
                            .clicked()
                        {
                            replay = Some(rec.clone());
                        }
                        ui.checkbox(
                            &mut self.runctl.replay_offline,
                            t(lang, "녹화만 쓰기"),
                        )
                        .on_hover_text(t(
                            lang,
                            "켜면 기록에 없는 노드도 실제로 실행하지 않고 실패로 남깁니다 (돈이 들지 않는 시연·시험)",
                        ));
                    });
                    egui::ScrollArea::vertical()
                        .id_salt("history-detail")
                        .show(ui, |ui| {
                            let before: std::collections::HashMap<usize, &str> = older
                                .map(|o| o.nodes.iter().map(|m| (m.id, m.output.as_str())))
                                .into_iter()
                                .flatten()
                                .collect();
                            // Thousands of rows: a folded one out of sight takes its space
                            // only.
                            let view = ui.clip_rect().expand(100.0);
                            let mut folded_h: Option<f32> = None;
                            let of = (rec.id.clone(), sought.clone(), failed_only);
                            let kept = &mut self.runctl.history_rows;
                            if kept.as_ref().is_none_or(|(was, _)| *was != of) {
                                let rows = rows_that_fit(rec, &sought, failed_only);
                                *kept = Some((of, rows));
                            }
                            let rows = kept.as_ref().map_or(&[][..], |(_, rows)| rows);
                            for n in rows.iter().filter_map(|i| rec.nodes.get(*i)) {
                                let salt = ("history-node", &rec.id, n.id);
                                let top = ui.cursor().min.y;
                                let folded = !egui::collapsing_header::CollapsingState::load(
                                    ui.ctx(),
                                    ui.make_persistent_id(salt),
                                )
                                .is_some_and(|s| s.is_open());
                                if let Some(h) = folded_h.filter(|_| folded)
                                    && (top + h < view.min.y || top > view.max.y)
                                {
                                    ui.allocate_space(egui::vec2(1.0, h));
                                    continue;
                                }
                                let mark = if n.reused {
                                    t(lang, "재사용")
                                } else if n.ok {
                                    t(lang, "완료")
                                } else if n.skipped {
                                    t(lang, "건너뜀")
                                } else {
                                    t(lang, "실패")
                                };
                                let mut head = format!("{} · {mark}", n.title);
                                if n.tries > 0 {
                                    head.push_str(
                                        &t(lang, " · 재시도 {n}").replace("{n}", &n.tries.to_string()),
                                    );
                                }
                                if let Some(s) = n.secs {
                                    head.push_str(&format!(" · {s:.1}s"));
                                }
                                if let Some(c) = n.cost {
                                    head.push_str(&format!(" · ${c:.4}"));
                                }
                                let changed = before.get(&n.id).is_some_and(|m| *m != n.output);
                                if changed {
                                    head.push_str(t(lang, " · 지난 실행과 다름"));
                                }
                                let row = egui::CollapsingHeader::new(head)
                                    .id_salt(salt)
                                    .show(ui, |ui| {
                                        let preview: String = n.output.chars().take(3000).collect();
                                        ui.add(egui::Label::new(preview).wrap());
                                    });
                                if folded && row.body_returned.is_none() {
                                    folded_h = Some(row.header_response.rect.height());
                                }
                            }
                        });
                });
            });
        drop(listed);
        if refresh {
            self.runctl.history_rows = None;
        }
        self.runctl.history = (!refresh && !reading).then_some(records);
        self.runctl.history_whole = whole.filter(|_| !refresh);
        self.runctl.history_marked = marked;
        if let Some(all) = delete {
            if armed == Some(all) {
                self.delete_records(all, going);
                pick = pick.filter(|id| {
                    let left = self.runctl.history.as_deref().unwrap_or_default();
                    left.iter().any(|r| r.id == *id)
                });
            } else {
                self.runctl.history_armed = Some((all, std::time::Instant::now()));
                // The button takes its name back when the time is over.
                ctx.request_repaint_after(DELETE_AGAIN);
                let n = if all {
                    let listed = self.runctl.history.as_deref().unwrap_or_default();
                    listed.iter().filter(|r| !going.contains(&r.id)).count()
                } else {
                    self.runctl.history_marked.len()
                };
                self.status = t(
                    lang,
                    "실행 기록 {n}개를 지웁니다. 되돌릴 수 없습니다. 지우려면 한 번 더 누르세요.",
                )
                .replace("{n}", &n.to_string());
            }
        }
        if let Some(rec) = restore {
            self.restore_run_outputs(&rec);
        }
        if let Some(rec) = replay {
            let offline = self.runctl.replay_offline;
            self.replay_run(rec, offline);
        }
        if self.runctl.history_pick != pick {
            self.runctl.history_pick = pick;
            ctx.request_repaint();
        }
        if !open {
            self.runctl.history = None;
            self.runctl.history_job = None;
            self.runctl.history_whole = None;
            self.runctl.history_marked.clear();
            self.runctl.history_armed = None;
            self.runctl.history_find.clear();
            self.runctl.history_failed = false;
            self.runctl.history_hits = None;
            self.runctl.history_rows = None;
        }
        self.runctl.history_open = open;
    }

    /// Looks for the words typed over the history: in what is listed at once, in the answers
    /// as their files are read.
    fn find_in_history(&mut self, ctx: &egui::Context, records: &[std::sync::Arc<RunRecord>]) {
        const TYPED: std::time::Duration = std::time::Duration::from_millis(300);
        let text = self.runctl.history_find.trim().to_lowercase();
        if text.is_empty() {
            self.runctl.history_hits = None;
            return;
        }
        let of = (records.len(), records.first().map(|r| r.id.clone()));
        let kept = self.runctl.history_hits.take();
        let mut hits = kept
            .filter(|h| h.text == text && h.of == of)
            .unwrap_or_else(|| {
                let says = |r: &&std::sync::Arc<RunRecord>| {
                    let has = |s: &str| s.to_lowercase().contains(&text);
                    has(&when(r.started))
                        || (r.vars.iter()).any(|v| has(&format!("{}={}", v.name, v.value)))
                        || r.nodes.iter().any(|n| has(&n.title))
                };
                crate::runctl::HistoryHits {
                    ids: records.iter().filter(says).map(|r| r.id.clone()).collect(),
                    text: text.clone(),
                    of,
                    since: std::time::Instant::now(),
                    rx: None,
                    begun: false,
                }
            });
        if !hits.begun && (cfg!(test) || hits.since.elapsed() >= TYPED) {
            hits.begun = true;
            let left = records.iter().filter(|r| !hits.ids.contains(&r.id));
            let left: Vec<String> = left.map(|r| r.id.clone()).collect();
            if let Some(dir) = crate::runctl::runs_dir() {
                let (tx, rx) = std::sync::mpsc::channel();
                let (text, ctx) = (text.clone(), ctx.clone());
                let work = move || {
                    for id in left {
                        let path = crate::runctl::record_path(&dir, &id);
                        let found = crate::runctl::load_record(&path).is_some_and(|r| {
                            let says = |s: &str| s.to_lowercase().contains(&text);
                            r.nodes.iter().any(|n| says(&n.output))
                        });
                        // Other words are looked for by now.
                        if tx.send(found.then_some(id)).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                };
                if cfg!(test) {
                    work();
                } else {
                    crate::aside::spawn("run-search", work);
                }
                hits.rx = Some(rx);
            }
        } else if !hits.begun {
            ctx.request_repaint_after(TYPED);
        }
        if let Some(rx) = &hits.rx {
            loop {
                match rx.try_recv() {
                    Ok(id) => hits.ids.extend(id),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        hits.rx = None;
                        ctx.request_repaint();
                        break;
                    }
                }
            }
        }
        self.runctl.history_hits = Some(hits);
    }

    /// The runs of `records` still going, here or in a second copy of the app: they write
    /// their records as they go, so those are not deleted.
    fn runs_going(&self, records: &[std::sync::Arc<RunRecord>]) -> Vec<String> {
        let own = self.runctl.record.iter().map(|r| r.id.clone());
        let others = records
            .iter()
            .filter(|r| r.state == RunState::Running && crate::instance::is_running_copy(r.pid))
            .map(|r| r.id.clone());
        own.chain(others).collect()
    }

    /// Deletes the runs ticked in the history, or `all` of them but the ones going on
    /// (`keep`), and takes them off the list.
    fn delete_records(&mut self, all: bool, keep: Vec<String>) {
        self.runctl.history_armed = None;
        let marked = std::mem::take(&mut self.runctl.history_marked);
        let Some(dir) = crate::runctl::runs_dir() else {
            return;
        };
        if let Some(list) = self.runctl.history.as_mut() {
            list.retain(|r| {
                if all {
                    keep.contains(&r.id)
                } else {
                    !marked.contains(&r.id)
                }
            });
        }
        // The next one down is compared with another run now, or with none.
        self.runctl.history_whole = None;
        let ids = (!all).then(|| marked.into_iter().collect());
        self.runctl.history_gone = Some(self.runctl.delete(dir, ids, keep));
    }

    /// Says what came of deleting records, once it is done.
    fn poll_deleted_records(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.runctl.history_gone else {
            return;
        };
        let (went, left) = match rx.try_recv() {
            Ok(done) => done,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => (0, 0),
        };
        self.runctl.history_gone = None;
        let lang = self.config.lang;
        self.status = t(lang, "실행 기록 {n}개를 지웠습니다.").replace("{n}", &went.to_string());
        if left > 0 {
            // They are still there: listed again.
            self.runctl.history = None;
            self.status = format!(
                "{} {}",
                self.status,
                t(
                    lang,
                    "{n}개는 지우지 못했습니다. 다른 프로그램이 그 파일을 쓰고 있을 수 있습니다.",
                )
                .replace("{n}", &left.to_string())
            );
        }
    }

    /// Reads what the history window shows, aside: the runs without their answers, then the
    /// picked one with them. (Tests read at once.)
    fn read_history(&mut self, ctx: &egui::Context) {
        fn aside<T: Send + 'static>(
            ctx: &egui::Context,
            read: impl FnOnce() -> T + Send + 'static,
        ) -> std::sync::mpsc::Receiver<T> {
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = ctx.clone();
            let work = move || {
                let _ = tx.send(read());
                ctx.request_repaint();
            };
            if cfg!(test) {
                work();
            } else {
                crate::aside::spawn("run-history", work);
            }
            rx
        }
        use std::sync::mpsc::TryRecvError;
        let Some(dir) = crate::runctl::runs_dir() else {
            self.runctl.history = Some(Vec::new());
            return;
        };
        if self.runctl.history.is_none() {
            let max = self.config.keep_runs.max(1) as usize;
            let job = self.runctl.history_job.get_or_insert_with(|| {
                self.runctl.history_whole = None;
                let dir = dir.clone();
                aside(ctx, move || crate::runctl::list_record_heads(&dir, max))
            });
            match job.try_recv() {
                Ok(list) => self.runctl.history = Some(list),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.runctl.history = Some(Vec::new()),
            }
            self.runctl.history_job = None;
        }
        let records = self.runctl.history.as_deref().unwrap_or_default();
        let picked = self.runctl.history_pick.as_ref();
        let Some(i) = picked.and_then(|id| records.iter().position(|r| &r.id == id)) else {
            return;
        };
        let id = records[i].id.clone();
        if self
            .runctl
            .history_whole
            .as_ref()
            .is_none_or(|w| w.id != id)
        {
            let path = |r: &RunRecord| crate::runctl::record_path(&dir, &r.id);
            let (this, older) = (path(&records[i]), records.get(i + 1).map(|r| path(r)));
            self.runctl.history_whole = Some(crate::runctl::WholeRun {
                id,
                rx: Some(aside(ctx, move || {
                    let read = |p: &std::path::Path| crate::runctl::load_record(p);
                    (read(&this), older.as_deref().and_then(read))
                })),
                got: (None, None),
            });
        }
        if let Some(whole) = self.runctl.history_whole.as_mut()
            && let Some(got) = whole.rx.as_ref().and_then(|rx| rx.try_recv().ok())
        {
            whole.got = got;
            whole.rx = None;
        }
    }

    /// Puts a recorded run's answers back on the nodes it ran (same id and title).
    pub(crate) fn restore_run_outputs(&mut self, rec: &RunRecord) {
        let lang = self.config.lang;
        self.push_undo();
        let (mut n, mut left) = (0, 0);
        let kept: Vec<crate::store::RunVar> = crate::runctl::recorded_vars(&rec.vars, &self.vars)
            .cloned()
            .collect();
        let vars = crate::runctl::merged_vars(&self.vars, &kept);
        for r in rec.nodes.iter().filter(|r| !r.skipped) {
            // A failure's words are no answer, and a record keeps the first part of a long
            // one only: neither takes the place of what the card holds (12-22, L10).
            if !r.ok || r.output.chars().count() >= crate::runctl::RECORD_OUTPUT_MAX {
                left += 1;
                continue;
            }
            if let Some(node) = self
                .nodes
                .iter_mut()
                .find(|x| x.id == r.id && x.title == r.title)
                && node.output != r.output
            {
                // Not `stash_output`: it stamps the card as just run, and undo keeps the
                // output of a card that ran since its step, so Ctrl+Z (as offered) could
                // not take the old answers back out.
                let when = node.last_done;
                Self::stash_output(node);
                node.last_done = when;
                node.output = r.output.clone();
                node.take_made_file();
                Self::take_branch(node, &vars, &r.output);
                node.last_fingerprint = None;
                n += 1;
            }
        }
        self.mark_dirty();
        self.status =
            t(lang, "실행 기록에서 노드 {n}개의 답을 되돌렸습니다.").replace("{n}", &n.to_string());
        if left > 0 {
            self.status.push(' ');
            self.status.push_str(
                &t(
                    lang,
                    "실패했거나 너무 길어 잘린 답 {n}개는 그대로 두었습니다.",
                )
                .replace("{n}", &left.to_string()),
            );
        }
    }
}
