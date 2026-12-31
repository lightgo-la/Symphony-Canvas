//! Canvas memory: notes a canvas keeps from one run to the next (what was already
//! reported, a preference, why the last run failed). Saved with the document.
//!
//! A "memory write" node puts its inputs under a key (`+key` adds to what is there); a
//! "memory read" node gives back one key, `*` for all, or `?words` for the items that hold
//! them. An agent with memory gets `remember` and `recall`. Text that came from outside
//! (the web, HTTP, an agent) keeps that mark in memory, and a read that returns it marks
//! its output the same way, so a page read once cannot steer later runs unchecked.

use crate::gui::OwnUndo as _;
use crate::i18n::t;
use crate::state::App;

/// Items kept per canvas, and characters per item.
pub const MAX_ITEMS: usize = 200;
pub const MAX_CHARS: usize = 20_000;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MemoryItem {
    pub key: String,
    pub text: String,
    /// Came from outside text (or an agent) without a person's approval on the way.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outside: bool,
    /// The node that wrote it.
    #[serde(default)]
    pub by: String,
    #[serde(default)]
    pub updated: u64,
}

/// Puts `text` under `key` (`append`: after what is there). Keeps the newest items and the
/// end of a long text: what was added last. Says how many letters at its front were let go.
pub fn write(
    items: &mut Vec<MemoryItem>,
    key: &str,
    text: &str,
    append: bool,
    outside: bool,
    by: &str,
) -> usize {
    let mut gone = 0;
    let key = key.trim().to_string();
    let its = key.clone();
    let now = crate::state::unix_now();
    match items.iter_mut().find(|i| i.key == key) {
        Some(item) => {
            if append && !item.text.is_empty() {
                item.text.push_str("\n\n");
                item.text.push_str(text);
            } else {
                item.text = text.to_string();
            }
            // Once outside text is in, the item stays marked.
            item.outside = (append && item.outside) || outside;
            item.by = by.to_string();
            item.updated = now;
        }
        None => items.push(MemoryItem {
            key,
            text: text.to_string(),
            outside,
            by: by.to_string(),
            updated: now,
        }),
    }
    for item in items.iter_mut() {
        if item.text.chars().count() > MAX_CHARS {
            let skip = item.text.chars().count() - MAX_CHARS;
            item.text = item.text.chars().skip(skip).collect();
            if item.key == its {
                gone = skip;
            }
        }
    }
    if items.len() > MAX_ITEMS {
        items.sort_by_key(|i| std::cmp::Reverse(i.updated));
        items.truncate(MAX_ITEMS);
    }
    gone
}

/// What to say when the front of a memory was let go.
fn cut_words(lang: crate::i18n::Lang, gone: usize) -> Option<String> {
    (gone > 0).then(|| {
        t(
            lang,
            "[기억 하나에는 {most}자까지 들어갑니다. 앞의 {n}자는 버리고 뒤만 남겼습니다.]",
        )
        .replace("{most}", &crate::factcheck::thousands(MAX_CHARS))
        .replace("{n}", &crate::factcheck::thousands(gone))
    })
}

/// What a read asks for: `key`, `*` (everything) or `?words` (items holding them all).
/// Returns the text and whether any of it came from outside.
pub fn read(items: &[MemoryItem], spec: &str) -> Option<(String, bool)> {
    let spec = spec.trim();
    let picked: Vec<&MemoryItem> = if spec == "*" {
        items.iter().collect()
    } else if let Some(words) = spec.strip_prefix('?') {
        let words: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
        items
            .iter()
            .filter(|i| {
                let hay = format!("{} {}", i.key, i.text).to_lowercase();
                words.iter().all(|w| hay.contains(w))
            })
            .collect()
    } else {
        return items
            .iter()
            .find(|i| i.key == spec)
            .map(|i| (i.text.clone(), i.outside));
    };
    if picked.is_empty() {
        return None;
    }
    let outside = picked.iter().any(|i| i.outside);
    let text = picked
        .iter()
        .map(|i| format!("[{}]\n{}", i.key, i.text))
        .collect::<Vec<_>>()
        .join("\n\n");
    Some((text, outside))
}

/// The memory name a write node writes (its prompt, without the `+` of appending).
pub fn write_key(node: &crate::node::PromptNode) -> Option<&str> {
    if node.mode != crate::node::NodeMode::MemoryWrite {
        return None;
    }
    let spec = node.prompt.trim();
    let key = spec.strip_prefix('+').unwrap_or(spec).trim();
    (!key.is_empty()).then_some(key)
}

/// The write nodes a read node waits for in a run: those writing the memory it reads (any
/// memory for `*` and `?words`), except a write that comes after the read (fed by it,
/// directly or not): that read is meant to see the last run's memory.
pub fn writes_to_wait_for(
    read: &crate::node::PromptNode,
    nodes: &[crate::node::PromptNode],
) -> Vec<usize> {
    if read.mode != crate::node::NodeMode::MemoryRead {
        return Vec::new();
    }
    let spec = read.prompt.trim();
    let every = spec.is_empty() || spec == "*" || spec.starts_with('?');
    // Whether `from` is reached going up the inputs from `start`.
    let above = |start: usize, from: usize| -> bool {
        let mut seen = std::collections::HashSet::new();
        let mut todo = vec![start];
        while let Some(id) = todo.pop() {
            if !seen.insert(id) {
                continue;
            }
            if let Some(n) = nodes.iter().find(|n| n.id == id) {
                for &i in &n.inputs {
                    if i == from {
                        return true;
                    }
                    todo.push(i);
                }
            }
        }
        false
    };
    nodes
        .iter()
        .filter(|w| w.id != read.id && w.enabled)
        .filter(|w| write_key(w).is_some_and(|k| every || k == spec))
        .filter(|w| !above(w.id, read.id))
        .map(|w| w.id)
        .collect()
}

/// Notes an agent asked to keep: (key, text).
pub type Written = std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>;

/// `remember` and `recall` for an agent, on top of its other tools. Reads a copy of the
/// memory taken at start; writes are collected and kept when the run succeeds (always
/// marked as outside: an agent's text is).
pub struct MemoryTools<'a> {
    pub inner: &'a dyn crate::agent::ToolBackend,
    pub items: Vec<MemoryItem>,
    pub written: Written,
    /// Nothing written would be kept (a sub-canvas): `remember` is not offered.
    pub read_only: bool,
}

pub const MEMORY_SERVER: &str = "memory";

impl crate::agent::ToolBackend for MemoryTools<'_> {
    fn catalog(&self) -> Vec<crate::agent::AgentTool> {
        let mut tools = self.inner.catalog();
        if !self.read_only {
            tools.push(crate::agent::AgentTool {
                // The same key again replaces the note, and only a run that succeeds keeps it.
                changes: false,
                server: MEMORY_SERVER.to_string(),
                name: "remember".to_string(),
                description: "Keeps a note in this canvas's memory for later runs (replaces the note under the same key).".to_string(),
                schema: serde_json::json!({"type": "object", "properties": {
                    "key": {"type": "string"}, "text": {"type": "string"}}, "required": ["key", "text"]}),
            });
        }
        tools.push(crate::agent::AgentTool {
            changes: false,
            server: MEMORY_SERVER.to_string(),
            name: "recall".to_string(),
            description:
                "Reads this canvas's memory: a key, '*' for everything, or '?words' to search."
                    .to_string(),
            schema: serde_json::json!({"type": "object", "properties": {
                "what": {"type": "string"}}, "required": ["what"]}),
        });
        tools
    }

    fn call_while(
        &self,
        server: &str,
        tool: &str,
        args: serde_json::Value,
        timeout: std::time::Duration,
        going: &dyn Fn() -> bool,
    ) -> Result<String, String> {
        if !(server.is_empty() || server == MEMORY_SERVER) || !matches!(tool, "remember" | "recall")
        {
            return self.inner.call_while(server, tool, args, timeout, going);
        }
        if tool == "recall" {
            let what = args["what"].as_str().unwrap_or("*");
            return Ok(read(&self.items, what)
                .map(|(t, _)| t)
                .unwrap_or_else(|| "(nothing remembered under that)".to_string()));
        }
        if self.read_only {
            return Err("this memory can only be read here".to_string());
        }
        let key = args["key"].as_str().unwrap_or("").trim();
        if key.is_empty() {
            return Err("remember needs a key".to_string());
        }
        let text = args["text"].as_str().unwrap_or("");
        if let Ok(mut w) = self.written.lock() {
            w.push((key.to_string(), text.to_string()));
        }
        let over = text.chars().count().saturating_sub(MAX_CHARS);
        if over > 0 {
            return Ok(format!(
                "remembered under '{key}', but only its last {MAX_CHARS} characters: a note holds \
                 no more, and the first {over} were dropped. Keep a shorter note if they matter."
            ));
        }
        Ok(format!("remembered under '{key}'"))
    }
}

impl App {
    /// What a run reads and writes: the canvas's memory, or an evaluation row's own copy.
    pub(crate) fn run_memory(&mut self) -> &mut Vec<MemoryItem> {
        match &mut self.runctl.row_memory {
            Some(row) => row,
            None => &mut self.extras.memory,
        }
    }

    /// Memory nodes: done at once, on this thread (memory belongs to the document).
    pub(crate) fn spawn_memory(&mut self, node_id: usize) {
        let lang = self.config.lang;
        if self.pending.contains_key(&node_id) {
            return;
        }
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id).cloned() else {
            return;
        };
        let spec = node.prompt.trim().to_string();
        let result = if node.mode == crate::node::NodeMode::MemoryWrite {
            let (key, append) = match spec.strip_prefix('+') {
                Some(k) => (k.trim().to_string(), true),
                None => (spec.clone(), false),
            };
            let inputs = crate::node::direct_inputs(&node, &self.nodes);
            let text = crate::exec::joined(&inputs);
            if key.is_empty() || key == "*" || key.starts_with('?') {
                Err(t(lang, "기억할 이름(키)을 프롬프트 첫 줄에 쓰세요").to_string())
            } else if text.trim().is_empty() {
                Err(t(lang, "기억할 입력이 비어 있습니다").to_string())
            } else {
                let outside = crate::runctl::outside_source(&self.nodes, node_id).is_some();
                let gone = write(self.run_memory(), &key, &text, append, outside, &node.title);
                self.mark_dirty();
                let said = t(lang, "[기억함] {key} ({n}자)")
                    .replace("{key}", &key)
                    .replace("{n}", &text.chars().count().to_string());
                let said = [Some(said), cut_words(lang, gone)];
                Ok((
                    said.into_iter().flatten().collect::<Vec<_>>().join("\n"),
                    false,
                ))
            }
        } else {
            // No key: everything the canvas remembers.
            let spec = if spec.is_empty() { "*" } else { &spec };
            match read(self.run_memory(), spec) {
                Some(found) => Ok(found),
                None if node.memory_optional => Ok((
                    t(lang, "(기억 없음: {spec})").replace("{spec}", spec),
                    false,
                )),
                None => Err(t(lang, "기억에 그런 것이 없습니다: {spec}").replace("{spec}", spec)),
            }
        };
        let outside = matches!(result, Ok((_, true)));
        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == node_id) {
            n.outside_output = outside;
        }
        let job = move || match result {
            Ok((text, _)) => crate::run::JobResult::Text(text),
            Err(e) => crate::run::JobResult::Error(crate::run::JobError::Other(e)),
        };
        let rx = crate::run::spawn_job_pub(format!("job-memory-{node_id}"), job);
        self.pending.insert(
            node_id,
            crate::run::PendingJob {
                rx,
                progress: None,
                started: std::time::Instant::now(),
                timeout: std::time::Duration::from_secs(30),
                kind: crate::run::JobKind::Exec,
                cancel: None,
            },
        );
    }

    /// Keeps what an agent remembered, once its run succeeded.
    pub(crate) fn keep_agent_memory(&mut self, node_id: usize, ok: bool) {
        let Some(written) = self.agent_memory.remove(&node_id) else {
            return;
        };
        if !ok {
            return;
        }
        let title = self
            .nodes
            .iter()
            .find(|n| n.id == node_id)
            .map(|n| n.title.clone())
            .unwrap_or_default();
        let items: Vec<(String, String)> = written.lock().map(|w| w.clone()).unwrap_or_default();
        for (key, text) in items {
            write(self.run_memory(), &key, &text, false, true, &title);
        }
        self.mark_dirty();
    }

    /// The memory window: every item, editable, with where it came from.
    pub(crate) fn render_memory_window(&mut self, ctx: &eframe::egui::Context) {
        use eframe::egui;
        let lang = self.config.lang;
        if !self.memory_open {
            return;
        }
        let mut open = true;
        let mut drop = None;
        let mut clear = false;
        let mut changed = false;
        // Above the cards, and the canvas under it is not the canvas: as the history window.
        self.stage_modal_rect(ctx, "memory-window");
        let pal = crate::theme::palette(self.config.theme);
        crate::gui::Shell::new(
            "memory-window",
            crate::gui::Icon::Bookmark,
            t(lang, "캔버스 기억"),
            lang,
            self.config.theme,
        )
        .subtitle(t(lang, "캔버스가 실행 사이에 남긴 것을 보고 고칩니다"))
        .size(500.0, 520.0)
        .min_size(340.0, 240.0)
        .show(ctx, &mut open, |ui| {
                ui.label(crate::theme::subtle(t(
                    lang,
                    "'기억 쓰기' 노드와 에이전트가 남긴 것입니다. 다음 실행에서 '기억 읽기' 노드가 꺼내 씁니다. 경고 표시는 웹·HTTP·에이전트 글에서 온 것이라, 그것을 읽은 노드 뒤의 전송·실행 노드는 승인을 기다립니다.",
                )));
                if self.extras.memory.is_empty() {
                    ui.label(t(lang, "아직 기억이 없습니다."));
                }
                // A memory is gone for good once dropped (no undo step): the × asks once more.
                let armed_id = egui::Id::unique("memory-drop-armed");
                let armed: Option<String> = ui.data(|d| d.get_temp(armed_id));
                // What the window has left below the list's "clear all" (it was a fixed
                // 480 px, past the bottom of a 500 px window).
                let room = (ui.available_height() - 44.0).max(80.0);
                egui::ScrollArea::vertical().max_height(room).show(ui, |ui| {
                    for (i, item) in self.extras.memory.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            if item.outside {
                                let (r, resp) = ui.allocate_exact_size(
                                    egui::vec2(18.0, 18.0),
                                    egui::Sense::hover(),
                                );
                                crate::gui::paint_icon(
                                    ui.painter(),
                                    r.shrink(1.0),
                                    crate::gui::Icon::Warn,
                                    crate::theme::warn_ink(ui),
                                );
                                resp.on_hover_text(t(lang, "웹·HTTP·에이전트 글에서 온 기억"));
                            }
                            ui.label(egui::RichText::new(&item.key).strong());
                            ui.label(crate::theme::subtle(&item.by));
                            if armed.as_deref() == Some(item.key.as_str()) {
                                let sure = egui::RichText::new(crate::i18n::t(lang, "지울까요?"))
                                    .color(crate::theme::err_ink());
                                if ui.small_button(sure).clicked() {
                                    drop = Some(i);
                                    ui.data_mut(|d| d.remove::<String>(armed_id));
                                }
                            } else if crate::gui::icon_button(
                                ui,
                                &pal,
                                crate::gui::Icon::Close,
                                crate::i18n::t(lang, "이 기억 지우기"),
                            )
                            .clicked()
                            {
                                let key = item.key.clone();
                                ui.data_mut(|d| d.insert_temp(armed_id, key));
                            }
                        });
                        if ui
                            .add(egui::TextEdit::multiline(&mut item.text).desired_rows(2).desired_width(f32::INFINITY))
                            .own_undo()
                            .changed()
                        {
                            changed = true;
                        }
                        if item.outside
                            && ui
                                .small_button(t(lang, "확인했음 (외부 표시 지우기)"))
                                .clicked()
                        {
                            item.outside = false;
                            changed = true;
                        }
                        ui.separator();
                    }
                });
                // Twice, as one by one: they go for good.
                let all = "\u{0}all";
                let sure = armed.as_deref() == Some(all);
                let label = if sure { "정말 지우기" } else { "모두 지우기" };
                if !self.extras.memory.is_empty()
                    && crate::gui::weighted_button(
                        ui,
                        &pal,
                        t(lang, label),
                        crate::gui::Weight::Danger,
                        true,
                    )
                    .clicked()
                {
                    clear = sure;
                    ui.data_mut(|d| {
                        if sure {
                            d.remove::<String>(armed_id);
                        } else {
                            d.insert_temp(armed_id, all.to_string());
                        }
                    });
                }
            });
        if let Some(i) = drop {
            self.extras.memory.remove(i);
            changed = true;
        }
        if clear {
            self.extras.memory.clear();
            changed = true;
        }
        if changed {
            self.mark_dirty();
        }
        self.memory_open = open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::{NodeMode, PromptNode};

    fn mem(id: usize, mode: NodeMode, prompt: &str, inputs: &[usize]) -> PromptNode {
        let mut n = PromptNode::new(id, format!("n{id}"), prompt.to_string(), true, [0.0, 0.0]);
        n.mode = mode;
        n.inputs = inputs.to_vec();
        n
    }

    /// A read waits for the writes of its memory, not for writes it feeds (directly or
    /// further down), nor for switched-off ones; `*` and `?words` wait for every write.
    #[test]
    fn reads_wait_for_the_writes_of_their_memory() {
        let nodes = vec![
            mem(1, NodeMode::MemoryRead, " 가격 ", &[]),
            mem(2, NodeMode::MemoryWrite, "가격", &[9]),
            mem(3, NodeMode::MemoryWrite, "+ 가격", &[]),
            mem(4, NodeMode::MemoryWrite, "다른 것", &[]),
            mem(5, NodeMode::Normal, "p", &[1]),
            mem(6, NodeMode::MemoryWrite, "가격", &[5]),
            mem(7, NodeMode::MemoryRead, "*", &[]),
            mem(8, NodeMode::Normal, "가격", &[]),
        ];
        let mut nodes = nodes;
        nodes.push({
            let mut off = mem(10, NodeMode::MemoryWrite, "가격", &[]);
            off.enabled = false;
            off
        });
        assert_eq!(writes_to_wait_for(&nodes[0], &nodes), vec![2, 3]);
        assert_eq!(writes_to_wait_for(&nodes[6], &nodes), vec![2, 3, 4, 6]);
        assert!(
            writes_to_wait_for(&nodes[7], &nodes).is_empty(),
            "not a read"
        );
        assert_eq!(write_key(&nodes[2]), Some("가격"));
        assert_eq!(write_key(&mem(11, NodeMode::MemoryWrite, " + ", &[])), None);
    }

    #[test]
    fn writes_replace_or_append_and_keep_the_outside_mark() {
        let mut m = Vec::new();
        write(&mut m, "보고", "월요일 뉴스", false, false, "A");
        write(&mut m, "보고", "화요일 뉴스", true, true, "B");
        assert_eq!(m[0].text, "월요일 뉴스\n\n화요일 뉴스");
        assert!(m[0].outside);
        write(&mut m, "보고", "사람이 덧붙임", true, false, "C");
        assert!(m[0].outside, "adding the person's text keeps the mark");
        write(&mut m, "보고", "새로", false, false, "C");
        assert!(!m[0].outside, "replaced by the person's own text");
        write(&mut m, "선호", "짧게", false, false, "D");
        assert_eq!(read(&m, "선호"), Some(("짧게".to_string(), false)));
        assert!(read(&m, "없음").is_none());
        let (all, _) = read(&m, "*").unwrap();
        assert!(all.contains("[보고]") && all.contains("[선호]"));
        assert_eq!(read(&m, "?짧").unwrap().0, "[선호]\n짧게");
        write(&mut m, "웹", "주입", false, true, "E");
        assert!(read(&m, "*").unwrap().1, "one outside item marks the read");
    }

    #[test]
    fn limits_keep_the_newest_and_the_end() {
        let mut m = Vec::new();
        for i in 0..(MAX_ITEMS + 5) {
            write(&mut m, &format!("k{i}"), "x", false, false, "");
            m.last_mut().unwrap().updated = i as u64;
        }
        assert_eq!(m.len(), MAX_ITEMS);
        assert!(m.iter().all(|i| i.key != "k0"), "the oldest went");
        write(
            &mut m,
            "long",
            &"가".repeat(MAX_CHARS + 10),
            false,
            false,
            "",
        );
        let long = m.iter().find(|i| i.key == "long").unwrap();
        assert_eq!(long.text.chars().count(), MAX_CHARS);
    }

    /// 12-31: what a memory has no room for is said, on the card and to an agent.
    #[test]
    fn a_memory_says_what_it_let_go() {
        let mut m = Vec::new();
        assert_eq!(
            write(
                &mut m,
                "일지",
                &"가".repeat(MAX_CHARS - 2),
                false,
                false,
                ""
            ),
            0
        );
        // "\n\n" and five letters more.
        assert_eq!(write(&mut m, "일지", "새 소식", true, false, ""), 4);
        assert!(m[0].text.ends_with("새 소식"));
        assert_eq!(
            write(&mut m, "다른", "짧게", false, false, ""),
            0,
            "said for another"
        );

        let ctx = eframe::egui::Context::default();
        let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
        app.add_node("글".into(), "가".repeat(MAX_CHARS + 1_234), true);
        app.add_node("기억".into(), "보고".into(), true);
        app.nodes[0].output = "가".repeat(MAX_CHARS + 1_234);
        app.nodes[1].mode = crate::node::NodeMode::MemoryWrite;
        app.nodes[1].inputs = vec![1];
        app.spawn_memory(2);
        let said = match app.pending[&2].rx.recv().unwrap() {
            crate::run::JobResult::Text(text) => text,
            _ => panic!("not remembered"),
        };
        assert!(
            said.starts_with("[기억함] 보고") && said.contains("1,234"),
            "{said}"
        );

        struct Bare;
        impl crate::agent::ToolBackend for Bare {
            fn catalog(&self) -> Vec<crate::agent::AgentTool> {
                Vec::new()
            }
            fn call_while(
                &self,
                _: &str,
                _: &str,
                _: serde_json::Value,
                _: std::time::Duration,
                _: &dyn Fn() -> bool,
            ) -> Result<String, String> {
                Err("no tool".into())
            }
        }
        let tools = MemoryTools {
            inner: &Bare,
            items: Vec::new(),
            written: Written::default(),
            read_only: false,
        };
        let keep = |text: String| {
            use crate::agent::ToolBackend as _;
            let args = serde_json::json!({"key": "k", "text": text});
            let time = std::time::Duration::from_secs(1);
            tools
                .call_while(MEMORY_SERVER, "remember", args, time, &|| true)
                .unwrap()
        };
        assert_eq!(keep("짧게".into()), "remembered under 'k'");
        assert!(keep("a".repeat(MAX_CHARS + 7)).contains("first 7"));
    }
}
