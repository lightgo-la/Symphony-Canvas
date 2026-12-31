//! Questions MCP servers ask the person in the middle of a tool call (elicitation): a form
//! built from the server's flat schema, or a page to open. Each question names the server
//! asking; the person can send, decline or cancel. Nothing is sent before they press a
//! button, and a page is opened only when they choose to.

use std::collections::VecDeque;
use std::sync::mpsc;

use eframe::egui;

use crate::agent::ToolRule;
use crate::gui::OwnUndo as _;
use crate::i18n::t;
use crate::mcp::{InputAnswer, InputAsk};
use crate::node::NodeMode;
use crate::state::App;
use crate::theme::subtle;

/// The questions waiting and the form being filled.
pub(crate) struct Asks {
    pub tx: mpsc::Sender<InputAsk>,
    rx: mpsc::Receiver<InputAsk>,
    pub queue: VecDeque<InputAsk>,
    /// When a waiting question was last seen: until it is answered the clock of the runs
    /// that may have asked stands still.
    seen: Option<std::time::Instant>,
    /// Values typed into the current form, by property.
    pub form: serde_json::Map<String, serde_json::Value>,
}

impl Default for Asks {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            queue: VecDeque::new(),
            seen: None,
            form: serde_json::Map::new(),
        }
    }
}

/// The values of a form, checked against its schema: required fields filled, numbers
/// that parse, values among the choices. Err names what is wrong.
pub(crate) fn form_content(
    schema: &serde_json::Value,
    form: &serde_json::Map<String, serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let mut out = serde_json::Map::new();
    let props = schema["properties"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    let required: Vec<&str> = schema["required"]
        .as_array()
        .map(|r| r.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();
    for (name, p) in &props {
        let kind = p["type"].as_str().unwrap_or("string");
        // The window puts Null in the form for a field nobody touched: no value. Sent on,
        // a required text field answered the string "null", and an untouched optional
        // choice or number blocked the send.
        let raw = form
            .get(name)
            .filter(|v| !v.is_null())
            .cloned()
            .or_else(|| p.get("default").cloned())
            .filter(|v| !v.is_null());
        // A checkbox nobody touched shows unchecked, and that is what it answers.
        let raw = match raw {
            None if kind == "boolean" && form.contains_key(name) => {
                Some(serde_json::Value::Bool(false))
            }
            raw => raw,
        };
        let value = match (kind, raw) {
            (_, None) => None,
            ("boolean", Some(v)) => Some(serde_json::Value::Bool(v.as_bool().unwrap_or(false))),
            ("number" | "integer", Some(v)) => {
                let text = v
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| v.to_string());
                if text.trim().is_empty() {
                    None
                } else {
                    let n: f64 = text
                        .trim()
                        .parse()
                        .map_err(|_| format!("'{name}': 숫자가 아닙니다"))?;
                    if p["type"] == "integer" && n.fract() != 0.0 {
                        return Err(format!("'{name}': 정수여야 합니다"));
                    }
                    if p["minimum"].as_f64().is_some_and(|m| n < m)
                        || p["maximum"].as_f64().is_some_and(|m| n > m)
                    {
                        return Err(format!("'{name}': 범위 밖입니다"));
                    }
                    Some(if p["type"] == "integer" {
                        serde_json::json!(n as i64)
                    } else {
                        serde_json::json!(n)
                    })
                }
            }
            ("array", Some(v)) => Some(v),
            (_, Some(v)) => {
                let s = v
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| v.to_string());
                (!s.is_empty()).then_some(serde_json::Value::String(s))
            }
        };
        if let Some(v) = &value
            && let Some(choices) = choices_of(p)
            && let Some(s) = v.as_str()
            && !choices.iter().any(|(c, _)| c == s)
        {
            return Err(format!("'{name}': 고를 수 있는 값이 아닙니다"));
        }
        match value {
            Some(v) => {
                out.insert(name.clone(), v);
            }
            None if required.contains(&name.as_str()) => {
                return Err(format!("'{name}'을(를) 채우세요"));
            }
            None => {}
        }
    }
    Ok(serde_json::Value::Object(out))
}

/// The choices of a single-select property: `enum`, or `oneOf` of `const`/`title`.
fn choices_of(p: &serde_json::Value) -> Option<Vec<(String, String)>> {
    if let Some(e) = p["enum"].as_array() {
        return Some(
            e.iter()
                .filter_map(|x| x.as_str())
                .map(|x| (x.to_string(), x.to_string()))
                .collect(),
        );
    }
    p["oneOf"].as_array().map(|o| {
        o.iter()
            .filter_map(|x| {
                let c = x["const"].as_str()?;
                Some((c.to_string(), x["title"].as_str().unwrap_or(c).to_string()))
            })
            .collect()
    })
}

impl App {
    /// Takes new questions off the channel (every frame).
    pub(crate) fn poll_asks(&mut self) {
        let lang = self.config.lang;
        while let Ok(ask) = self.asks.rx.try_recv() {
            if is_tool(&ask) {
                self.status = t(
                    lang,
                    "에이전트가 도구 '{tool}'을(를) 써도 되는지 묻습니다 — 창에서 답하세요.",
                )
                .replace("{tool}", ask.params["tool"].as_str().unwrap_or(""));
                // The person may have the app out of sight, and the run waits.
                self.tell(&self.status.clone());
            } else {
                self.status = t(lang, "MCP '{server}'가 묻습니다 — 창에서 답하세요.")
                    .replace("{server}", &ask.server);
            }
            self.asks.queue.push_back(ask);
        }
        // What was said of a tool meanwhile ("do not ask again") answers the calls that wait.
        if self.asks.queue.iter().any(is_tool) {
            for ask in std::mem::take(&mut self.asks.queue) {
                let rule = self
                    .mcp_tools
                    .iter()
                    .find(|m| {
                        m.server == ask.server
                            && Some(m.name.as_str()) == ask.params["tool"].as_str()
                    })
                    .filter(|_| is_tool(&ask))
                    .map(|m| self.agent_rule(m));
                let _ = match rule {
                    Some(ToolRule::Free) => {
                        ask.reply.send(InputAnswer::Accept(serde_json::Value::Null))
                    }
                    Some(ToolRule::Never) => ask.reply.send(InputAnswer::Decline),
                    _ => {
                        self.asks.queue.push_back(ask);
                        Ok(())
                    }
                };
            }
        }
        // A question outlived the call that asked it: answered, it went nowhere, and the
        // node had run out of time while the person was still reading it (12-22, N9).
        let front = |q: &VecDeque<InputAsk>| q.front().map(|a| a.waiting.clone());
        let before = front(&self.asks.queue);
        self.asks.queue.retain(|a| a.waiting.strong_count() > 0);
        let asking: Vec<usize> = self
            .pending
            .iter()
            .filter(|(id, job)| {
                matches!(job.kind, crate::run::JobKind::Tool { .. })
                    || self.nodes.iter().any(|n| {
                        n.id == **id && matches!(n.mode, NodeMode::Agent | NodeMode::SubCanvas)
                    })
            })
            .map(|(id, _)| *id)
            .collect();
        let now = std::time::Instant::now();
        // No job here can have asked: the run was stopped, and the server is told so, however
        // late the question comes (let through after two seconds, it stood there for up to
        // 15 minutes, and an answer set a stopped run's tool going; 12-24, C10). A server
        // that asks while it connects, lists its tools or hands over a skill has no job
        // here either: its question was answered "no" before anyone saw it, and it could
        // not be connected at all (12-23, n7).
        let other_work = self.tools_job.is_some() || !self.mcp_skill_fetch.is_empty();
        if asking.is_empty() && !other_work {
            let connecting = &self.mcp_connecting;
            self.asks.queue.retain(|ask| {
                let keep = connecting.contains_key(&ask.server);
                if !keep {
                    let _ = ask.reply.send(InputAnswer::Cancel);
                }
                keep
            });
        }
        if self.asks.queue.is_empty() {
            self.asks.seen = None;
        } else if let Some(seen) = self.asks.seen.replace(now) {
            for id in asking {
                if let Some(job) = self.pending.get_mut(&id) {
                    job.timeout += now - seen;
                }
            }
        }
        let same = match (before, front(&self.asks.queue)) {
            (Some(a), Some(b)) => a.ptr_eq(&b),
            _ => false,
        };
        if !same {
            self.asks.form.clear();
        }
    }

    fn answer_ask(&mut self, answer: InputAnswer) {
        if let Some(ask) = self.asks.queue.pop_front() {
            let _ = ask.reply.send(answer);
        }
        self.asks.form.clear();
    }

    /// The first waiting question, as a window.
    pub(crate) fn render_ask_window(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        let Some(ask) = self.asks.queue.front() else {
            return;
        };
        let server = ask.server.clone();
        let params = ask.params.clone();
        let tool_mode = is_tool(ask);
        let url_mode = params["mode"] == "url";
        let mut always = false;
        let mut answer = None;
        let mut problem = None;
        // Above the cards: hidden behind one, the server's tool call waited unseen.
        self.stage_modal_rect(ctx, "mcp-ask");
        let (title, asking) = if tool_mode {
            (
                t(lang, "에이전트가 도구를 쓰려고 합니다"),
                params["card"].as_str().unwrap_or("").to_string(),
            )
        } else {
            (
                t(lang, "MCP 서버의 질문"),
                t(lang, "'{server}' 서버가 묻습니다").replace("{server}", &server),
            )
        };
        // Waits for an answer: no close button (the form's own buttons answer).
        let mut open = true;
        crate::gui::Shell::new(
            "mcp-ask",
            crate::gui::Icon::Question,
            title,
            lang,
            self.config.theme,
        )
        .subtitle(&asking)
        .size(460.0, 360.0)
        .min_size(340.0, 200.0)
        .scroll()
        .no_close()
        .show(ctx, &mut open, |ui| {
                if let Some(m) = params["message"].as_str() {
                    ui.add(egui::Label::new(m).wrap());
                }
                if self.asks.queue.len() > 1 {
                    ui.label(subtle(
                        t(lang, "기다리는 질문 {n}개 더").replace("{n}", &(self.asks.queue.len() - 1).to_string()),
                    ));
                }
                ui.separator();
                if tool_mode {
                    let tool = params["tool"].as_str().unwrap_or("");
                    ui.label(egui::RichText::new(format!("{server}/{tool}")).strong());
                    ui.label(t(
                        lang,
                        "부르기 전에 묻도록 한 도구입니다. 넘기는 값을 확인하세요:",
                    ));
                    let args = &params["arguments"];
                    let args = serde_json::to_string_pretty(args).unwrap_or_default();
                    let (head, more) = crate::node::head(&args, ARGS_MOST);
                    let shown = if more { format!("{head}…") } else { args };
                    ui.add(egui::Label::new(egui::RichText::new(shown).monospace()).wrap());
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(t(lang, "이번만 허용")).clicked() {
                            answer = Some(InputAnswer::Accept(serde_json::Value::Null));
                        }
                        if ui
                            .button(t(lang, "이 도구는 앞으로 묻지 않기"))
                            .on_hover_text(t(
                                lang,
                                "MCP 설정의 도구 목록에서 언제든 다시 묻게 할 수 있습니다",
                            ))
                            .clicked()
                        {
                            always = true;
                            answer = Some(InputAnswer::Accept(serde_json::Value::Null));
                        }
                    });
                } else if url_mode {
                    let url = params["url"].as_str().unwrap_or("");
                    ui.label(t(lang, "이 페이지에서 진행하라고 합니다:"));
                    ui.add(egui::Label::new(egui::RichText::new(url).monospace()).wrap());
                    ui.horizontal(|ui| {
                        // Only a web page, and only when the person asks for it.
                        let web = url.starts_with("https://") || url.starts_with("http://");
                        if ui
                            .add_enabled(web, egui::Button::new(t(lang, "페이지 열기")))
                            .clicked()
                        {
                            crate::gui::open_external(url);
                        }
                        if ui.button(t(lang, "다 했습니다")).clicked() {
                            answer = Some(InputAnswer::Accept(serde_json::Value::Null));
                        }
                    });
                } else {
                    ui.label(subtle(t(
                        lang,
                        "비밀번호·API 키·카드 번호는 여기에 넣지 마세요 (서버는 그런 것을 이 양식으로 물으면 안 됩니다).",
                    )));
                    let schema = &params["requestedSchema"];
                    let props = schema["properties"].as_object().cloned().unwrap_or_default();
                    let required: Vec<String> = schema["required"]
                        .as_array()
                        .map(|r| r.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                        .unwrap_or_default();
                    for (name, p) in &props {
                        let title = p["title"].as_str().unwrap_or(name);
                        let star = if required.contains(name) { " *" } else { "" };
                        ui.horizontal(|ui| {
                            ui.label(format!("{title}{star}"));
                            let entry = self
                                .asks
                                .form
                                .entry(name.clone())
                                .or_insert_with(|| p.get("default").cloned().unwrap_or(serde_json::Value::Null));
                            if p["type"] == "boolean" {
                                let mut b = entry.as_bool().unwrap_or(false);
                                if ui.checkbox(&mut b, "").changed() {
                                    *entry = serde_json::Value::Bool(b);
                                }
                            } else if let Some(choices) = choices_of(p) {
                                let cur = entry.as_str().unwrap_or("").to_string();
                                let shown = choices
                                    .iter()
                                    .find(|(c, _)| *c == cur)
                                    .map(|(_, t)| t.clone())
                                    .unwrap_or_default();
                                egui::ComboBox::from_id_salt(("ask-choice", name.as_str()))
                                    .selected_text(shown)
                                    .show_ui(ui, |ui| {
                                        for (c, label) in &choices {
                                            if ui.selectable_label(cur == *c, label).clicked() {
                                                *entry = serde_json::Value::String(c.clone());
                                            }
                                        }
                                    });
                            } else {
                                let mut text = entry
                                    .as_str()
                                    .map(str::to_string)
                                    .unwrap_or_else(|| if entry.is_null() { String::new() } else { entry.to_string() });
                                if ui
                                    .add(egui::TextEdit::singleline(&mut text).desired_width(220.0)).own_undo()
                                    .changed()
                                {
                                    *entry = serde_json::Value::String(text);
                                }
                            }
                        });
                        if let Some(d) = p["description"].as_str() {
                            ui.label(subtle(d));
                        }
                    }
                    if ui.button(t(lang, "보내기")).clicked() {
                        match form_content(schema, &self.asks.form) {
                            Ok(v) => answer = Some(InputAnswer::Accept(v)),
                            Err(e) => problem = Some(e),
                        }
                    }
                }
                ui.horizontal(|ui| {
                    if ui.button(t(lang, "거절")).clicked() {
                        answer = Some(InputAnswer::Decline);
                    }
                    if !tool_mode && ui.button(t(lang, "취소")).clicked() {
                        answer = Some(InputAnswer::Cancel);
                    }
                });
            });
        if let Some(e) = problem {
            self.status = crate::i18n::translated(lang, &e);
        }
        if always && let Some(tool) = params["tool"].as_str() {
            let key = crate::run::tool_key(&server, tool);
            self.config.agent_tools.insert(key, ToolRule::Free);
            self.mark_dirty();
        }
        if let Some(a) = answer {
            self.answer_ask(a);
        }
    }
}

/// The most characters of a call's arguments shown to the person who is to allow it.
const ARGS_MOST: usize = 20_000;

/// Whether an agent asks for leave to call a tool, not a server something of its own.
fn is_tool(ask: &InputAsk) -> bool {
    ask.params["mode"] == "tool"
}

#[cfg(test)]
mod tests {
    /// The form's checks read in English too (they were Korean in the English window).
    #[test]
    fn the_form_checks_are_in_english_too() {
        use crate::i18n::{Lang, translated};
        for (ko, en) in [
            ("'나이': 숫자가 아닙니다", "'나이': not a number"),
            ("'n': 정수여야 합니다", "'n': must be a whole number"),
            ("'n': 범위 밖입니다", "'n': out of range"),
            (
                "'색': 고를 수 있는 값이 아닙니다",
                "'색': not one of the choices",
            ),
            ("'이름'을(를) 채우세요", "Fill in '이름'"),
        ] {
            assert_eq!(translated(Lang::En, ko), en);
        }
    }

    use super::*;

    /// Repro 2026-12-12 R8: what the window leaves in the form for a field nobody touched
    /// (Null) is no value: a required one asks to be filled (it was sent as "null"), an
    /// optional choice or number is left out (it blocked the send).
    #[test]
    fn repro_1212_08_untouched_form_fields_are_not_null_strings() {
        let only_name = serde_json::json!({
            "type": "object",
            "properties": {"name": {"type": "string"}},
            "required": ["name"],
        });
        let mut form = serde_json::Map::new();
        form.insert("name".into(), serde_json::Value::Null);
        let got = form_content(&only_name, &form);
        assert!(
            matches!(&got, Err(e) if e.contains("채우세요")),
            "required text field left untouched: {got:?}"
        );
        let with_color = serde_json::json!({
            "type": "object",
            "properties": {
                "name": {"type": "string"},
                "color": {"type": "string", "enum": ["red", "blue"]},
                "age": {"type": "integer"},
                "ok": {"type": "boolean"},
            },
            "required": ["name"],
        });
        let mut form = serde_json::Map::new();
        form.insert("name".into(), "루카".into());
        form.insert("color".into(), serde_json::Value::Null);
        form.insert("age".into(), serde_json::Value::Null);
        form.insert("ok".into(), serde_json::Value::Null);
        assert_eq!(
            form_content(&with_color, &form),
            Ok(serde_json::json!({"name": "루카", "ok": false})),
            "optional enum/integer left untouched are not sent; an unchecked box is false"
        );
    }

    #[test]
    fn forms_follow_the_flat_schema() {
        let schema = serde_json::json!({
            "type": "object",
            "properties": {
                "name": {"type": "string"},
                "age": {"type": "integer", "minimum": 0},
                "ok": {"type": "boolean", "default": true},
                "size": {"type": "string", "oneOf": [{"const": "s", "title": "작게"}, {"const": "l", "title": "크게"}]},
            },
            "required": ["name", "age"],
        });
        let mut form = serde_json::Map::new();
        assert!(
            form_content(&schema, &form)
                .unwrap_err()
                .contains("채우세요")
        );
        form.insert("name".into(), "루카".into());
        form.insert("age".into(), "3.5".into());
        assert!(form_content(&schema, &form).unwrap_err().contains("정수"));
        form.insert("age".into(), "-1".into());
        assert!(form_content(&schema, &form).unwrap_err().contains("범위"));
        form.insert("age".into(), "7".into());
        form.insert("size".into(), "x".into());
        assert!(form_content(&schema, &form).is_err(), "not a choice");
        form.insert("size".into(), "l".into());
        let v = form_content(&schema, &form).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"name": "루카", "age": 7, "ok": true, "size": "l"})
        );
    }
}
