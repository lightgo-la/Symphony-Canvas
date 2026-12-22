//! "Write on": an answer the model stopped writing at its output limit, gone on with from
//! where it stops and joined to what was kept. It runs beside the node's own job: the kept
//! part stays on the card until the whole answer is there.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::i18n::{Lang, t};
use crate::node::{NodeMode, PromptNode};
use crate::run::JobResult;
use crate::state::App;

/// One answer being gone on with. Dropped (stopped, the document closed), it stops reading.
pub(crate) struct WriteOn {
    rx: mpsc::Receiver<JobResult>,
    /// The output it goes on from: replaced meanwhile, the rest is thrown away.
    from: String,
    stop: Arc<AtomicBool>,
    started: Instant,
    limit: Duration,
}

impl WriteOn {
    pub(crate) fn new(
        rx: mpsc::Receiver<JobResult>,
        from: String,
        stop: Arc<AtomicBool>,
        limit: Duration,
    ) -> Self {
        Self {
            rx,
            from,
            stop,
            started: Instant::now(),
            limit,
        }
    }
}

impl Drop for WriteOn {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The answer without the note Gemini's own cut adds to it.
pub(crate) fn kept_part(output: &str) -> &str {
    for lang in Lang::ALL {
        if let Some(kept) = output
            .trim_end()
            .strip_suffix(t(lang, crate::llm::GEMINI_CUT))
        {
            return kept.trim_end();
        }
    }
    output.trim_end()
}

/// The last words of `kept`, which the rest is asked to begin with: where the two meet is
/// found by them (the APIs' texts lose the space or line break they were cut at).
pub(crate) fn last_words(kept: &str) -> &str {
    let line = kept.rsplit('\n').next().unwrap_or(kept);
    let line = if line.trim().chars().count() < 8 {
        kept
    } else {
        line
    };
    let n = line.chars().count();
    let from = line
        .char_indices()
        .nth(n.saturating_sub(60))
        .map_or(0, |(i, _)| i);
    line[from..].trim_start()
}

/// What is added to the node's prompt for the rest of the answer.
pub(crate) fn request(kept: &str) -> String {
    format!(
        "\n\n---\nYour answer to the request above was cut off at the output limit. \
         The reference text `answer-so-far` is what you wrote. Finish it: first repeat its \
         last words exactly as they are —\n{}\n— and go straight on from there. Do not start \
         over, do not repeat anything earlier, do not mention the cut, and put no code fence \
         around the text.",
        last_words(kept)
    )
}

/// The kept part and the rest as one text: joined at the words both have, else set apart
/// the way the rest begins (a heading, list or table row on its own line).
pub(crate) fn join(kept: &str, rest: &str) -> String {
    let kept = kept.trim_end();
    let rest = rest.trim();
    // The longest start of the rest the kept text ends with (after an "…" or a quote mark).
    let lead = rest.len()
        - rest
            .trim_start_matches(|c: char| !c.is_alphanumeric())
            .len();
    for from in [0, lead] {
        let longest = rest[from..]
            .char_indices()
            .map(|(i, c)| from + i + c.len_utf8())
            .take(2_000)
            .enumerate()
            .filter(|(n, end)| *n >= 3 && kept.ends_with(&rest[from..*end]))
            .last();
        if let Some((_, end)) = longest {
            return format!("{kept}{}", &rest[end..]);
        }
    }
    // The last words after a word or two of lead-in. Further on, the same words are the
    // rest's own, and what is before them too.
    let words = last_words(kept);
    let total = words.chars().count();
    for n in [total, 24, 12] {
        if n < 6 || n > total {
            continue;
        }
        let from = words.char_indices().nth(total - n).map_or(0, |(i, _)| i);
        let anchor = &words[from..];
        if let Some(at) = rest.find(anchor)
            && rest[..at].chars().count() <= 10
        {
            return format!("{kept}{}", &rest[at + anchor.len()..]);
        }
    }
    let first = rest.split_whitespace().next().unwrap_or("");
    let numbered = first
        .strip_suffix(['.', ')'])
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    let block = first.starts_with('#') || first.starts_with("```");
    let row = first.starts_with('|') || matches!(first, "-" | "*" | "+" | ">") || numbered;
    let between = if block {
        "\n\n"
    } else if row {
        "\n"
    } else if kept.ends_with(['.', '!', '?', ':', ',', ';', '。', '！', '？', '、', '，']) {
        " "
    } else {
        ""
    };
    format!("{kept}{between}{rest}")
}

impl NodeMode {
    /// One answer in prose from one call, which can be gone on with when it was cut.
    /// (An extraction is JSON, a search answer ends in its sources, the others call the
    /// model several times.)
    pub(crate) fn writes_on(self) -> bool {
        self.calls_provider()
            && !matches!(
                self,
                NodeMode::Agent
                    | NodeMode::Image
                    | NodeMode::Audio
                    | NodeMode::Extract
                    | NodeMode::Judge
                    | NodeMode::Map
                    | NodeMode::SubCanvas
                    | NodeMode::WebAnswer
                    | NodeMode::KnowledgeAnswer
                    | NodeMode::AiSearch
            )
    }
}

impl App {
    /// Whether a cut answer can be gone on with: what the card's button needs to know.
    pub(crate) fn can_write_on(node: &PromptNode) -> bool {
        node.answer_cut() && node.mode.writes_on() && node.hosted_skills.is_empty()
    }

    /// Asks the node's AI for the rest of its cut answer.
    pub(crate) fn write_on(&mut self, id: usize) {
        let lang = self.config.lang;
        let Some(node) = self.nodes.iter().find(|n| n.id == id) else {
            return;
        };
        if !Self::can_write_on(node)
            || self.write_on.contains_key(&id)
            || self.pending.contains_key(&id)
        {
            return;
        }
        if self.batch.is_active() || self.hold_reason(id).is_some() {
            self.status = t(lang, "다른 실행이 끝난 뒤에 시작하세요.").to_string();
            return;
        }
        let provider = self.node_provider(node);
        let model = self.node_model(node);
        let sent = crate::estimate::rough_tokens(&node.prompt)
            + crate::estimate::rough_tokens(&node.output);
        let answer = crate::estimate::rough_tokens(&node.output);
        if let Some(over) = self.call_over_limit(provider, &model, sent, answer) {
            self.status = over;
            return;
        }
        self.write_on_for = Some(id);
        self.spawn_generate(id);
        self.write_on_for = None;
    }

    /// Stops asking for the rest of an answer.
    pub(crate) fn stop_write_on(&mut self, id: usize) {
        self.write_on.remove(&id);
        self.status.clear();
    }

    /// Why one call of about `input` and `output` tokens should not go out under the limits
    /// for a run, if it should not.
    pub(crate) fn call_over_limit(
        &self,
        provider: crate::store::Provider,
        model: &str,
        input: u64,
        output: u64,
    ) -> Option<String> {
        if !provider.bills() {
            return None;
        }
        let guess = crate::estimate::NodeGuess {
            id: 0,
            model: model.to_string(),
            calls: 1,
            input,
            output,
            counted: false,
            from_records: false,
            usd: None,
        }
        .priced(chrono::Utc::now());
        let guess = crate::estimate::Estimate {
            nodes: vec![guess],
            unknown_items: 0,
        };
        let (usd, tokens) = (self.config.budget_usd, self.config.budget_tokens);
        guess.over(self.config.lang, usd, tokens)?;
        Some(
            t(
                self.config.lang,
                "보내지 않았습니다: 예상 비용(약 {usd}, 약 {tokens}토큰)이 실행당 상한을 넘습니다.",
            )
            .replace("{usd}", &crate::pricing::format_cost(Some(guess.usd())))
            .replace("{tokens}", &guess.tokens().to_string()),
        )
    }

    /// Adds what a call beside the node's own run cost to the node's.
    pub(crate) fn add_node_spend(
        &mut self,
        id: usize,
        usage: crate::llm::Usage,
        cost: Option<f64>,
    ) {
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
            let before = node.last_usage.map(|u| (u, node.last_cost));
            if let Some((u, c)) = crate::runctl::add_spend(before, Some((usage, cost))) {
                node.last_usage = Some(u);
                node.last_cost = c;
            }
            self.mark_dirty();
        }
    }

    /// Takes the rests that have come.
    pub(crate) fn poll_write_on(&mut self) {
        let mut done: Vec<(usize, JobResult)> = Vec::new();
        for (id, job) in &self.write_on {
            match job.rx.try_recv() {
                Ok(got) => done.push((*id, got)),
                Err(mpsc::TryRecvError::Empty) if job.started.elapsed() <= job.limit => {}
                Err(mpsc::TryRecvError::Empty) => {
                    done.push((*id, JobResult::Error(crate::run::JobError::Timeout)));
                }
                Err(mpsc::TryRecvError::Disconnected) => done.push((
                    *id,
                    JobResult::Error(crate::run::JobError::Other("작업이 중단됨".to_string())),
                )),
            }
        }
        for (id, got) in done {
            if let Some(job) = self.write_on.remove(&id) {
                self.take_rest(id, &job.from, got);
            }
        }
    }

    fn take_rest(&mut self, id: usize, from: &str, got: JobResult) {
        let lang = self.config.lang;
        let Some(at) = self.nodes.iter().position(|n| n.id == id) else {
            return;
        };
        let title = self.nodes[at].title.clone();
        let price = |app: &App, model: &str, u: &crate::llm::Usage| {
            let model = if model.is_empty() {
                app.node_model(&app.nodes[at])
            } else {
                model.to_string()
            };
            crate::pricing::cost(&model, u, chrono::Utc::now())
        };
        match got {
            JobResult::Llm { text, usage, model } if !text.trim().is_empty() => {
                // The node ran again or was corrected meanwhile: that output stays.
                let same = self.nodes[at].output == from;
                if same {
                    let node = &mut self.nodes[at];
                    node.output = join(kept_part(from), &text);
                    node.last_done = Some(crate::state::unix_now());
                    if let Some(u) = node.last_usage.as_mut() {
                        // What it was cut at is written now; the rest may be cut again.
                        u.cut = 0;
                    }
                    self.status =
                        t(lang, "'{title}'의 답을 이어 받았습니다.").replace("{title}", &title);
                }
                if let Some(mut u) = usage {
                    if !same {
                        u.cut = 0;
                    }
                    let cost = price(self, &model, &u);
                    self.add_node_spend(id, u, cost);
                }
                self.mark_dirty();
            }
            JobResult::Error(e) => {
                self.status = t(lang, "이어 받지 못했습니다: {e}").replace(
                    "{e}",
                    &crate::exec::mask_secrets(&e.display(lang), &self.known_secrets()),
                );
                if let crate::run::JobError::NoAnswer(_, Some(u)) = e {
                    let cost = price(self, "", &u);
                    self.add_node_spend(id, u, cost);
                }
            }
            _ => {
                self.status =
                    t(lang, "이어 받지 못했습니다: {e}").replace("{e}", t(lang, "빈 응답"));
            }
        }
    }
}

/// The line under an answer that was cut: what happened, and going on with it. Returns what
/// was pressed (true: go on, false: stop).
pub(crate) fn cut_row(
    ui: &mut eframe::egui::Ui,
    lang: Lang,
    node: &PromptNode,
    going: bool,
    busy: bool,
) -> Option<bool> {
    use eframe::egui;
    if !node.answer_cut() || busy {
        return None;
    }
    let mut pressed = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(
            egui::RichText::new(t(lang, "출력 한도에서 잘린 답"))
                .strong()
                .color(crate::theme::warn_ink(ui)),
        )
        .on_hover_text(t(
            lang,
            "모델이 최대 토큰에 닿아 글을 끝내지 못했습니다. 노드의 최대 토큰을 늘려 다시 실행하면 한 번에 받습니다.",
        ));
        if going {
            ui.spinner();
            if ui.button(t(lang, "중지")).clicked() {
                pressed = Some(false);
            }
        } else if App::can_write_on(node)
            && ui
                .button(t(lang, "이어서 받기"))
                .on_hover_text(t(lang, "끊긴 곳부터 나머지를 받아 붙입니다"))
                .clicked()
        {
            pressed = Some(true);
        }
    });
    pressed
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rest is joined where it repeats the last words, whatever came before them in it,
    /// with the space or line break the cut had.
    #[test]
    fn the_rest_joins_at_the_words_both_have() {
        let kept = "# 계약\n\n1조. 갑은 을에게 물건을 공급한다. 2조의 앞부";
        assert_eq!(
            join(kept, "2조의 앞부분은 대금이다.\n\n3조. 끝."),
            "# 계약\n\n1조. 갑은 을에게 물건을 공급한다. 2조의 앞부분은 대금이다.\n\n3조. 끝."
        );
        let kept = "첫 문단입니다. 여기까지 썼습니다.";
        assert_eq!(
            join(kept, "여기까지 썼습니다.\n\n## 둘째\n\n글"),
            "첫 문단입니다. 여기까지 썼습니다.\n\n## 둘째\n\n글"
        );
        // Fewer of the last words, or a lead-in before them.
        let kept = "the committee agreed that the budget for the coming year would be raised";
        assert_eq!(
            join(kept, "…coming year would be raised by five percent."),
            format!("{kept} by five percent.")
        );
        // The same words further on are the rest's own.
        let kept = "첫째 조항은 공급한다. 끝난 문장입니다.";
        let rest = "둘째 조항은 대금을 다룬다. 그리고 끝난 문장입니다. 셋째.";
        assert_eq!(join(kept, rest), format!("{kept} {rest}"));
        // The whole last line again, longer than what was asked for.
        let kept = format!("앞.\n{}", "긴 줄의 낱말 ".repeat(12).trim_end());
        let rest = format!("{} 다음", "긴 줄의 낱말 ".repeat(12).trim_end());
        assert_eq!(join(&kept, &rest), format!("{kept} 다음"));
        // Nothing in common: a heading, a row or an item starts its own line.
        assert_eq!(join("글입니다.", "## 다음"), "글입니다.\n\n## 다음");
        assert_eq!(
            join("| a | b |\n|---|---|\n| 1 | 2 |", "| 3 | 4 |"),
            "| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |"
        );
        assert_eq!(join("1. 하나", "2. 둘"), "1. 하나\n2. 둘");
        assert_eq!(join("끝났습니다.", "다음 문장."), "끝났습니다. 다음 문장.");
        assert_eq!(join("잘린 낱", "말입니다"), "잘린 낱말입니다");
    }

    #[test]
    fn the_last_words_are_short_and_whole_characters() {
        let long = "가나다라 ".repeat(100);
        let words = last_words(long.trim_end());
        assert!(words.chars().count() <= 60 && long.trim_end().ends_with(words));
        // A last line too short to tell takes the lines before it too.
        assert_eq!(last_words("앞줄이 있습니다\n끝"), "앞줄이 있습니다\n끝");
        assert_eq!(last_words(""), "");
        for lang in [Lang::Ko, Lang::En] {
            let out = format!("앞부분\n\n{}", t(lang, crate::llm::GEMINI_CUT));
            assert_eq!(kept_part(&out), "앞부분");
        }
        assert_eq!(kept_part("그대로 \n"), "그대로");
    }

    /// A chat endpoint that answers request N with `answers[N]`: its text and why it
    /// stopped. What it was sent comes out of the receiver.
    fn cut_chat(answers: Vec<(&'static str, &'static str)>) -> (String, mpsc::Receiver<String>) {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/chat/completions", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for (text, finish) in answers {
                let Ok((mut s, _)) = listener.accept() else {
                    return;
                };
                let (mut data, mut buf) = (Vec::new(), [0u8; 16384]);
                loop {
                    let n = s.read(&mut buf).unwrap_or(0);
                    data.extend_from_slice(&buf[..n]);
                    let sent = String::from_utf8_lossy(&data).to_string();
                    let whole = sent.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                        head.lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .and_then(|v| v.trim().parse::<usize>().ok())
                            })
                            .is_none_or(|len| body.len() >= len)
                    });
                    if whole || n == 0 {
                        let _ = tx.send(sent);
                        break;
                    }
                }
                let body = serde_json::json!({
                    "choices": [{"message": {"content": text}, "finish_reason": finish}],
                    "usage": {"prompt_tokens": 100, "completion_tokens": 10}
                })
                .to_string();
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        (url, rx)
    }

    fn wait(app: &mut App, done: impl Fn(&App) -> bool) {
        let start = Instant::now();
        while !done(app) {
            assert!(start.elapsed().as_secs() < 20, "hung: {}", app.status);
            std::thread::sleep(Duration::from_millis(5));
            app.poll_jobs();
        }
    }

    /// From the run to the joined answer: a cut answer says so on the node and in the run's
    /// closing line; the rest is asked with what was written, joined, and paid for on the
    /// node; the kept part stays on the card if it fails, and an answer made meanwhile is
    /// not touched.
    #[test]
    fn a_cut_answer_is_gone_on_with() {
        let ctx = eframe::egui::Context::default();
        let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
        let (url, sent) = cut_chat(vec![
            ("# 계약\n\n1조. 공급한다. 2조의 앞부", "length"),
            ("2조의 앞부분은 대금이다. 3조의", "length"),
            ("3조의 끝.", "stop"),
        ]);
        app.config.provider = crate::store::Provider::DeepSeek;
        app.config.endpoint = url;
        app.config.model = "deepseek-flash".to_string();
        app.session_key = "test-key".to_string();
        app.add_node("계약서".to_string(), "계약서를 써".to_string(), true);
        let id = app.nodes[0].id;
        app.run_batch();
        wait(&mut app, |a| !a.batch.is_active());
        assert!(app.nodes[0].answer_cut());
        assert!(app.status.contains("잘린 답 1개"), "{}", app.status);
        let _ = sent.recv().unwrap();

        app.write_on(id);
        assert!(app.write_on.contains_key(&id) && app.pending.is_empty());
        assert!(
            app.nodes[0].output.ends_with("2조의 앞부"),
            "kept meanwhile"
        );
        wait(&mut app, |a| a.write_on.is_empty());
        let asked = sent.recv().unwrap();
        assert!(
            asked.contains("answer-so-far") && asked.contains("계약서를 써"),
            "{asked}"
        );
        let node = &app.nodes[0];
        assert_eq!(
            node.output,
            "# 계약\n\n1조. 공급한다. 2조의 앞부분은 대금이다. 3조의"
        );
        assert!(node.answer_cut(), "the rest was cut too");
        assert_eq!(node.last_usage.unwrap().calls, 2);

        app.write_on(id);
        wait(&mut app, |a| a.write_on.is_empty());
        let node = &app.nodes[0];
        assert!(node.output.ends_with("3조의 끝."), "{}", node.output);
        assert!(!node.answer_cut());
        assert_eq!(node.last_usage.unwrap().calls, 3);
        assert!(app.status.contains("이어 받았습니다"), "{}", app.status);
        app.write_on(id);
        assert!(
            app.write_on.is_empty(),
            "a whole answer is not gone on with"
        );

        // It failed: the kept part stays.
        app.nodes[0].last_usage.as_mut().unwrap().cut = 1;
        let kept = app.nodes[0].output.clone();
        app.take_rest(
            id,
            &kept,
            JobResult::Error(crate::run::JobError::Other("끊김".to_string())),
        );
        assert_eq!(app.nodes[0].output, kept);
        assert!(app.nodes[0].answer_cut() && app.status.contains("끊김"));
        // Another answer is there by now: only the cost is added.
        app.take_rest(
            id,
            "예전 답",
            JobResult::Llm {
                text: "나머지".to_string(),
                usage: Some(crate::llm::Usage {
                    calls: 1,
                    cut: 1,
                    ..Default::default()
                }),
                model: String::new(),
            },
        );
        assert_eq!(app.nodes[0].output, kept);
        assert_eq!(app.nodes[0].last_usage.unwrap().calls, 4);
        assert_eq!(
            app.nodes[0].last_usage.unwrap().cut,
            1,
            "the answer there is as it was"
        );
        // Not over the limit for a run.
        app.config.budget_tokens = 1;
        app.write_on(id);
        assert!(
            app.write_on.is_empty() && app.status.contains("상한"),
            "{}",
            app.status
        );
    }

    /// The line under a cut answer offers the rest, and stopping it; nothing under a whole one.
    #[test]
    fn a_cut_answer_shows_its_line() {
        let ctx = eframe::egui::Context::default();
        let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
        app.add_node("A".to_string(), "a".to_string(), true);
        app.nodes[0].output = "반쪽".to_string();
        let shown = |app: &App| {
            let mut height = 0.0;
            crate::theme::test_pass(&ctx, Default::default(), |ctx| {
                crate::theme::central(ctx, |ui| {
                    let top = ui.cursor().min.y;
                    assert_eq!(cut_row(ui, Lang::Ko, &app.nodes[0], false, false), None);
                    height = ui.cursor().min.y - top;
                });
            });
            height > 0.0
        };
        assert!(!shown(&app));
        app.nodes[0].last_usage = Some(crate::llm::Usage {
            cut: 1,
            ..Default::default()
        });
        assert!(shown(&app));
        app.nodes[0].output_edited = true;
        assert!(!shown(&app), "corrected by hand: the person's own");
    }

    #[test]
    fn only_single_answers_in_prose_can_be_gone_on_with() {
        for mode in [NodeMode::Normal, NodeMode::Summarize, NodeMode::DataAnswer] {
            assert!(mode.writes_on(), "{mode:?}");
        }
        for mode in [
            NodeMode::Agent,
            NodeMode::Extract,
            NodeMode::Map,
            NodeMode::AiSearch,
            NodeMode::Template,
            NodeMode::Python,
            NodeMode::Judge,
        ] {
            assert!(!mode.writes_on(), "{mode:?}");
        }
    }
}
