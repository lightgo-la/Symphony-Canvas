//! The app side of canvas versions and evaluation suites: saving a version when a run
//! starts, driving a suite one row (one batch) at a time, and their two windows.

use std::time::Duration;

use eframe::egui;

use crate::evals::{self, Check, CheckKind, RowResult, Suite, SuiteRun};
use crate::gui::OwnUndo as _;
use crate::i18n::t;
use crate::state::App;
use crate::theme::{section_title, subtle};

/// A suite running: one batch per row, graded when the batch ends.
pub(crate) struct SuiteDrive {
    pub suite: Suite,
    pub rows: Vec<evals::Row>,
    /// Next row to start.
    pub next: usize,
    /// A row's batch is running.
    pub running: bool,
    pub target: usize,
    pub out: SuiteRun,
    pub stop: bool,
    /// Rows a person stopped a node of: not graded.
    pub cut: usize,
    /// The row whose answer a model is grading now.
    pub judging: Option<Judging>,
    /// Rows the model gave no verdict on, and the last reason: not graded either, or a lost
    /// connection read as a worse canvas.
    pub ungraded: (usize, String),
}

/// What the grading model answers, and the tokens of it.
type Graded = Result<crate::llm::LlmOutput, crate::llm::LlmError>;

/// A row whose other checks passed, with the model deciding on the rest.
pub(crate) struct Judging {
    row: RowResult,
    rules: Vec<String>,
    model: String,
    rx: std::sync::mpsc::Receiver<Graded>,
}

#[cfg(test)]
impl Judging {
    /// Waits on `rx` instead: a model that takes its time.
    pub(crate) fn wait_on(&mut self, rx: std::sync::mpsc::Receiver<Graded>) {
        self.rx = rx;
    }
}

/// Tokens of a grading's answer: a sentence and a verdict for a rule or two, and what the
/// model thinks first.
const GRADING_OUTPUT: u64 = 400;

impl crate::node::PromptNode {
    /// What an evaluation's row does not do: send, save, ask a person or wait. Code, tools,
    /// other canvases and models run: their answers are what is graded.
    pub(crate) fn is_pretended(&self) -> bool {
        use crate::modes::{Leaves, Work};
        let t = self.traits();
        match t.work {
            Work::Person | Work::Clock => true,
            Work::Here | Work::Request => matches!(t.leaves, Leaves::Files | Leaves::Sent),
            _ => false,
        }
    }

    /// Runs in every row of an evaluation, and may do more than answer.
    fn acts_every_row(&self) -> bool {
        self.has_side_effects() && !self.is_pretended()
    }
}

impl App {
    /// The document's id, made on first use.
    pub(crate) fn doc_id(&mut self) -> String {
        if self.extras.doc_id.is_empty() {
            self.extras.doc_id = crate::versions::new_doc_id();
            self.mark_dirty();
        }
        self.extras.doc_id.clone()
    }

    /// Saves the canvas as it is now as a version (once per distinct canvas) and returns
    /// its hash.
    pub(crate) fn save_version(&mut self) -> Option<String> {
        let doc = self.doc_id();
        let version = crate::versions::of(&self.nodes, &self.vars);
        crate::versions::save(&doc, &version).ok()?;
        Some(version.hash)
    }

    /// Puts an older version's nodes back (one undo step). A node still here keeps its
    /// current answer; the run variables come back too.
    pub(crate) fn restore_version(&mut self, hash: &str) {
        let lang = self.config.lang;
        if self.batch.is_active() || !self.pending.is_empty() {
            self.status = t(lang, "실행 중에는 판을 되돌릴 수 없습니다.").to_string();
            return;
        }
        let doc = self.doc_id();
        let Some(version) = crate::versions::load(&doc, hash) else {
            self.status = t(lang, "그 판을 찾지 못했습니다.").to_string();
            return;
        };
        self.push_undo();
        if let Some(step) = self.undo.last_mut() {
            step.with_vars = true;
        }
        let mut cards = version.cards_over(&self.nodes);
        for c in cards.iter_mut() {
            if let Some(now) = self.nodes.iter().find(|n| n.id == c.id) {
                // A version has no results: the card keeps all of its own, its image and
                // its outside-text mark among them (lost, a vision node had nothing to
                // send and a node fed outside text ran past its check).
                c.output = now.output.clone();
                c.prev_output = now.prev_output.clone();
                c.output_edited = now.output_edited;
                c.kept_edit = now.kept_edit.clone();
                c.said = now.said.clone();
                c.run_count = now.run_count;
                c.last_done = now.last_done;
                c.last_secs = now.last_secs;
                c.last_usage = now.last_usage;
                c.last_cost = now.last_cost;
                c.last_skills = now.last_skills.clone();
                c.image_path = now.image_path.clone();
                c.audio_path = now.audio_path.clone();
                c.outside_output = now.outside_output;
                c.branch_taken = now.branch_taken.clone();
                c.branch_skipped = now.branch_skipped;
                c.answered_by = now.answered_by.clone();
                c.made_by = now.made_by;
                c.reused = now.reused;
                c.last_fingerprint = now.last_fingerprint.clone();
                // When it runs on its own stays as it is now: a schedule that ended or
                // was turned off came back on and started paid runs again.
                c.sched = now.sched.clone();
                c.watch_files = now.watch_files;
                // What the person decided since stays: a "trust inputs" turned off came
                // back on (and outside text ran past its check), removed files came back
                // to be sent to the model.
                c.trust_inputs = now.trust_inputs;
                c.attachments = now.attachments.clone();
            } else {
                // A card the version brings back does not start running by itself, nor
                // runs past the outside-text check before someone looks at it again.
                c.sched.enabled = false;
                c.watch_files = false;
                c.trust_inputs = false;
            }
        }
        self.next_id = self
            .next_id
            .max(cards.iter().map(|c| c.id + 1).max().unwrap_or(1));
        self.nodes = cards;
        if !version.vars.is_empty() {
            // A secret-looking value was not kept: the current one stays.
            let now = std::mem::take(&mut self.vars);
            self.vars = version
                .vars
                .into_iter()
                .map(|mut v| {
                    if v.value.is_empty()
                        && let Some(cur) = now.iter().find(|c| c.name == v.name)
                    {
                        v.value = cur.value.clone();
                    }
                    v
                })
                .collect();
        }
        self.prune_stale_refs();
        self.status = t(lang, "판 {h}로 되돌렸습니다 (되돌리기로 취소).").replace("{h}", hash);
        self.mark_dirty();
    }

    /// The suite at `i` was renamed from `old` (its field was left): kept unique and not
    /// empty, and its results go with it.
    pub(crate) fn rename_suite(&mut self, i: usize, old: &str) {
        let lang = self.config.lang;
        let Some(typed) = self.extras.suites.get(i).map(|s| s.name.trim().to_string()) else {
            return;
        };
        if typed.is_empty() {
            self.extras.suites[i].name = old.to_string();
            return;
        }
        let taken = |n: &str, all: &[evals::Suite]| {
            all.iter().enumerate().any(|(j, s)| j != i && s.name == n)
        };
        let mut name = typed.clone();
        let mut n = 2;
        while taken(&name, &self.extras.suites) {
            name = format!("{typed} {n}");
            n += 1;
        }
        self.extras.suites[i].name = name.clone();
        if name == old {
            return;
        }
        // A run going now saves under the name it started with: it follows the rename.
        if let Some(drive) = self.suite_drive.as_mut()
            && drive.out.suite == old
        {
            drive.out.suite = name.clone();
            drive.suite.name = name.clone();
        }
        let doc = self.doc_id();
        if let Err(e) = evals::rename(&doc, old, &name) {
            self.status = t(lang, "결과를 새 이름으로 옮기지 못했습니다: {e}").replace("{e}", &e);
        }
        self.seen = Default::default();
        self.mark_dirty();
    }

    /// The node a suite grades by default: the last of the run order with no node after it.
    pub(crate) fn default_target(&self) -> Option<usize> {
        let ids: Vec<usize> = self
            .nodes
            .iter()
            .filter(|n| n.enabled)
            .map(|n| n.id)
            .collect();
        let order = crate::node::topo_order(&self.nodes, &ids);
        order
            .iter()
            .rev()
            .find(|id| !self.nodes.iter().any(|n| n.inputs.contains(id)))
            .or(order.last())
            .copied()
    }

    /// Starts suite `i` of the document: reads its dataset and checks the cost limit.
    pub(crate) fn start_suite(&mut self, i: usize) {
        let lang = self.config.lang;
        if self.suite_drive.is_some() || self.batch.is_active() {
            self.status = t(lang, "다른 실행이 끝난 뒤에 시작하세요.").to_string();
            return;
        }
        let Some(suite) = self.extras.suites.get(i).cloned() else {
            return;
        };
        let (rows, total) = match evals::load_rows(&suite.dataset) {
            Ok(loaded) => (loaded.rows, loaded.total),
            Err(e) => {
                self.status = crate::i18n::translated(lang, &e);
                return;
            }
        };
        let Some(target) = suite
            .target
            .filter(|id| self.nodes.iter().any(|n| n.id == *id))
            .or_else(|| self.default_target())
        else {
            self.status = t(lang, "평가할 노드가 없습니다.").to_string();
            return;
        };
        // One that does not run: its answer from before passed as every row's (12-22, R5).
        if let Some(n) = self.nodes.iter().find(|n| n.id == target)
            && (!n.enabled || n.lacks_prompt())
        {
            self.status = t(
                lang,
                "평가할 노드 '{title}'이(가) 꺼져 있거나 비어 있어 시작하지 않았습니다.",
            )
            .replace("{title}", &n.title);
            return;
        }
        let by_ai = suite
            .checks
            .iter()
            .any(|c| c.unknown.is_none() && c.kind == CheckKind::Ai && !c.value.trim().is_empty());
        if by_ai && !self.provider_ready(self.config.provider) {
            self.status = t(
                lang,
                "'AI 채점' 검사에는 AI가 필요합니다. 설정 > AI에서 키를 입력하세요.",
            )
            .to_string();
            return;
        }
        // The whole suite against the limits: one canvas run per row.
        let ids: Vec<usize> = crate::node::runnable_ids(&self.nodes, &[]);
        let est = self.estimate_run(&ids);
        let grading = (by_ai && self.config.provider.bills())
            .then(|| self.grading_guess(&suite, &rows[0], target));
        let grading_usd = grading.as_ref().and_then(|g| g.usd).unwrap_or(0.0);
        let total_usd = (est.usd() + grading_usd) * rows.len() as f64;
        let armed = self
            .suite_armed
            .take()
            .is_some_and(|(at, when)| at == i && when.elapsed() < crate::run::PRESS_AGAIN);
        if self.config.budget_usd > 0.0 || self.config.budget_tokens > 0 {
            let row_tokens = est.tokens() + grading.as_ref().map_or(0, |g| g.tokens());
            let total_tokens = row_tokens * rows.len() as u64;
            let over_usd = self.config.budget_usd > 0.0 && total_usd > self.config.budget_usd;
            let over_tok =
                self.config.budget_tokens > 0 && total_tokens > self.config.budget_tokens;
            if over_usd || over_tok {
                self.status = t(
                    lang,
                    "스위트 예상 ${usd} · {tok}토큰(행 {n}개)이 상한을 넘어 시작하지 않습니다.",
                )
                .replace("{usd}", &format!("{total_usd:.4}"))
                .replace("{tok}", &total_tokens.to_string())
                .replace("{n}", &rows.len().to_string());
                return;
            }
        }
        // As many paid calls as a run of the canvas asks about, limit or not.
        let calls = (est.paid() + usize::from(grading.is_some())) * rows.len();
        if calls >= crate::runctl::ASK_FROM && !armed {
            self.suite_armed = Some((i, std::time::Instant::now()));
            let priced = est.unpriced() < est.paid() || grading_usd > 0.0;
            let usd = priced.then_some(total_usd);
            self.status = crate::skillapp::paid_calls_ask(lang, calls as u64, usd);
            return;
        }
        let version = self.save_version().unwrap_or_default();
        self.suite_drive = Some(SuiteDrive {
            out: SuiteRun {
                suite: suite.name.clone(),
                // Milliseconds: it names the result file, and two runs can end in one second.
                started: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64),
                version,
                rows: Vec::new(),
                stopped: false,
                graded_by: evals::graded_by(&suite.checks),
            },
            suite,
            rows,
            next: 0,
            running: false,
            target,
            stop: false,
            cut: 0,
            judging: None,
            ungraded: (0, String::new()),
        });
        self.tick_suite();
        // Said after the first row's status, which would hide it.
        if total > evals::MAX_ROWS {
            let note = t(lang, "데이터셋 {total}행 중 앞 {n}행만 평가합니다.")
                .replace("{total}", &total.to_string())
                .replace("{n}", &evals::MAX_ROWS.to_string());
            self.status = format!("{} · {note}", self.status);
        }
    }

    /// What grading one row by AI comes to.
    fn grading_guess(
        &self,
        suite: &Suite,
        row: &evals::Row,
        target: usize,
    ) -> crate::estimate::NodeGuess {
        let model = self.config.model_for(self.config.provider);
        let rules = evals::ai_rules(&suite.checks, row);
        let given = self.grounds_of(target, &evals::row_vars(row));
        let answer = self.nodes.iter().find(|n| n.id == target);
        let answer = answer.map(|n| n.output.as_str()).unwrap_or_default();
        let ask = evals::ai_request(row, answer, &rules, given, model.clone(), self.config.lang);
        crate::estimate::NodeGuess {
            model,
            calls: 1,
            input: crate::estimate::rough_input(&ask),
            output: GRADING_OUTPUT,
            ..Default::default()
        }
        .priced(chrono::Utc::now())
    }

    /// Asks the AI of the settings about a row that passed its other checks.
    fn ask_grader(
        &self,
        row: &evals::Row,
        target: usize,
        output: &str,
        rules: Vec<String>,
        result: RowResult,
    ) -> Judging {
        let provider = self.config.provider;
        let model = self.config.model_for(provider);
        let given = self.grounds_of(target, &evals::row_vars(row));
        let ask = evals::ai_request(row, output, &rules, given, model.clone(), self.config.lang);
        let client = self.client_for(provider);
        let (tx, rx) = std::sync::mpsc::channel();
        // Not started, its end of the channel is gone and the row counts as not graded.
        crate::aside::spawn("suite-grading", move || {
            let _ = tx.send(client.generate_full(&ask));
        });
        Judging {
            row: result,
            rules,
            model,
            rx,
        }
    }

    /// Keeps a graded row, and the file with it: closed on the way, the rows graded (and paid
    /// for) were lost. The end writes over it.
    fn keep_row(&mut self, drive: &mut SuiteDrive, row: RowResult) {
        drive.out.rows.push(row);
        // As a run that was stopped, until it ends.
        drive.out.stopped = true;
        let doc = self.doc_id();
        let _ = evals::save(&doc, &drive.out);
    }

    /// The model's verdict on the row being graded, once it is there. False: still waiting.
    fn take_grading(&mut self, drive: &mut SuiteDrive) -> bool {
        use std::sync::mpsc::TryRecvError;
        let Some(mut judging) = drive.judging.take() else {
            return true;
        };
        let answer = match judging.rx.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) if !drive.stop => {
                drive.judging = Some(judging);
                return false;
            }
            Err(TryRecvError::Empty) => {
                drive.cut += 1;
                return true;
            }
            Err(TryRecvError::Disconnected) => Err(crate::llm::LlmError::BadResponse(
                "작업이 중단되었습니다".to_string(),
            )),
        };
        let used = match &answer {
            Ok(out) => out.usage,
            Err(e) => e.billed(),
        };
        if let Some(used) = used {
            let now = chrono::Utc::now();
            judging.row.tokens += used.prompt() + used.output;
            judging.row.usd += crate::pricing::cost(&judging.model, &used, now).unwrap_or(0.0);
        }
        let fails = match answer {
            Ok(out) => evals::ai_fails(&out.text, &judging.rules)
                .ok_or_else(|| "AI의 답에 판정이 없습니다".to_string()),
            Err(e) => Err(e.to_string()),
        };
        match fails {
            Ok(fails) => {
                judging.row.pass = fails.is_empty();
                judging.row.fails = fails;
                self.keep_row(drive, judging.row);
            }
            Err(e) => {
                drive.ungraded.0 += 1;
                drive.ungraded.1 = e;
            }
        }
        true
    }

    /// Called every frame: grades the row whose batch ended and starts the next.
    pub(crate) fn tick_suite(&mut self) {
        let lang = self.config.lang;
        let Some(mut drive) = self.suite_drive.take() else {
            return;
        };
        if self.batch.is_active() || !self.take_grading(&mut drive) {
            self.suite_drive = Some(drive);
            return;
        }
        // A row stopped on the way was not graded: it counted as a failed one, and the next
        // comparison said the canvas had got worse (12-23, r10).
        let cut = drive.running
            && drive.stop
            && self.runctl.finished.as_ref().is_some_and(|rec| {
                Some(&rec.id) == self.runctl.last_run_id.as_ref()
                    && rec.state == crate::runctl::RunState::Cancelled
            });
        if cut {
            drive.running = false;
        }
        // One card of it stopped by hand is no answer to grade either: the row counted as
        // failed (12-24, C9).
        if drive.running && self.runctl.hand_stopped {
            drive.running = false;
            drive.cut += 1;
        }
        if drive.running {
            drive.running = false;
            let index = drive.next - 1;
            // Only what this row's run answered: a node it did not reach still has the
            // answer of the row before.
            let ran = self.runctl.finished.as_ref().is_some_and(|rec| {
                Some(&rec.id) == self.runctl.last_run_id.as_ref()
                    && rec.nodes.iter().any(|n| n.id == drive.target && !n.skipped)
            });
            let node = self.nodes.iter().find(|n| ran && n.id == drive.target);
            let output = node.map(|n| n.output.clone()).unwrap_or_default();
            let failed = node.is_none_or(|n| {
                crate::node::is_failed_output(&n.output) || n.output.trim().is_empty()
            });
            let fails = evals::grade(&output, failed, &drive.rows[index], &drive.suite.checks);
            let mut row = RowResult::new(index, &output, fails);
            row.key = evals::row_key(&drive.rows[index]);
            if let Some(rec) = &self.runctl.finished {
                row.run_id = rec.id.clone();
                row.usd = rec.nodes.iter().filter_map(|n| n.cost).sum::<f64>() + rec.extra.0;
                row.tokens = rec
                    .nodes
                    .iter()
                    .filter_map(|n| n.usage.map(|u| u.prompt() + u.output))
                    .sum::<u64>()
                    + rec.extra.1;
                row.secs = rec
                    .ended
                    .map(|e| e.saturating_sub(rec.started) as f32)
                    .unwrap_or_default();
            }
            // The model is asked only about a row the other checks let through: its word could
            // not change the result of one that failed.
            let rules = evals::ai_rules(&drive.suite.checks, &drive.rows[index]);
            if row.pass && !rules.is_empty() {
                let of = &drive.rows[index];
                drive.judging = Some(self.ask_grader(of, drive.target, &output, rules, row));
                self.suite_drive = Some(drive);
                return;
            }
            self.keep_row(&mut drive, row);
        }
        if drive.stop || drive.next >= drive.rows.len() {
            let left = drive.cut + drive.ungraded.0;
            drive.out.stopped = cut || left > 0 || drive.next < drive.rows.len();
            self.finish_suite(drive);
            return;
        }
        // Each row starts with what the canvas remembers: one read what the rows before it
        // had written.
        self.runctl.row_memory = Some(self.extras.memory.clone());
        self.runctl.pretend = !drive.suite.acts;
        self.runctl.suite_row = true;
        self.runctl.vars_override = Some(evals::row_vars(&drive.rows[drive.next]));
        self.runctl.vars_from_suite = true;
        let before = self.runctl.last_run_id.clone();
        // In link order whatever the run mode: side by side, each node read what the row
        // before had left in its inputs (12-22, R6).
        self.runctl.force_chain = true;
        self.run_batch();
        let started = self.runctl.last_run_id != before;
        self.runctl.force_chain = started && self.batch.is_active();
        drive.next += 1;
        if !started {
            // Refused (a limit, an untrusted canvas, nothing to run): the suite ends here.
            self.runctl.vars_override = None;
            self.runctl.vars_from_suite = false;
            // "Run anyway" would run this one row, outside the suite.
            self.runctl.blocked = None;
            drive.out.stopped = true;
            let why = self.status.clone();
            self.finish_suite(drive);
            self.status = t(lang, "평가 스위트를 멈췄습니다: {e}").replace("{e}", &why);
            return;
        }
        drive.running = true;
        self.suite_drive = Some(drive);
    }

    fn finish_suite(&mut self, drive: SuiteDrive) {
        let lang = self.config.lang;
        self.runctl.pretend = false;
        self.runctl.suite_row = false;
        self.runctl.row_memory = None;
        self.mark_dirty();
        let run = drive.out;
        self.seen.suite_runs.clear();
        let doc = self.doc_id();
        let before = evals::list(&doc, &run.suite)
            .into_iter()
            .find(|r| r.started != run.started);
        let saved = evals::save(&doc, &run);
        let mut line = t(lang, "평가 '{name}': {p}/{n} 통과 · ${usd}")
            .replace("{name}", &run.suite)
            .replace("{p}", &run.passed().to_string())
            .replace("{n}", &run.rows.len().to_string())
            .replace("{usd}", &format!("{:.4}", run.usd()));
        if let Some(b) = before {
            let c = evals::compare(&b, &run);
            line.push_str(
                &t(lang, " · 지난번보다 좋아짐 {b} · 나빠짐 {w}")
                    .replace("{b}", &c.better.len().to_string())
                    .replace("{w}", &c.worse.len().to_string()),
            );
            for said in compare_notes(lang, &c) {
                line.push_str(" · ");
                line.push_str(&said);
            }
        }
        if drive.ungraded.0 > 0 {
            line.push_str(" · ");
            line.push_str(
                &t(lang, "AI가 채점하지 못한 {n}행은 뺌 ({e})")
                    .replace("{n}", &drive.ungraded.0.to_string())
                    .replace("{e}", &crate::i18n::translated(lang, &drive.ungraded.1)),
            );
        }
        if drive.cut > 0 {
            line.push_str(
                &t(lang, " · 중간에 멈춘 {n}행은 채점하지 않음")
                    .replace("{n}", &drive.cut.to_string()),
            );
        }
        if let Err(e) = saved {
            line.push_str(" · ");
            line.push_str(&t(lang, "저장 실패: {e}").replace("{e}", &e));
        }
        // Once, for the suite: every row ended with an alarm of its own.
        self.launch_alarm(line.clone());
        self.tell(&line);
        self.status = line;
    }

    /// A row of an evaluation comes to a node that sends, saves, asks or waits: it hands on
    /// what it would have sent or saved, or what it was given.
    pub(crate) fn pretend_run(&mut self, id: usize) -> bool {
        use crate::modes::Work;
        let lang = self.config.lang;
        let Some(node) = self.nodes.iter().find(|n| n.id == id) else {
            return false;
        };
        if !self.runctl.pretend || !node.is_pretended() {
            return false;
        }
        let inputs = crate::node::direct_inputs(node, &self.nodes);
        let given = crate::exec::joined(&inputs);
        let text = if matches!(node.traits().work, Work::Person | Work::Clock) {
            given
        } else {
            let vars = self.active_vars();
            // A message or a request with its inputs in it; a file by its name, then what
            // goes in.
            let file = node.mode == crate::node::NodeMode::FileWrite;
            let own = if !file && node.fills_places() && !node.prompt.trim().is_empty() {
                crate::exec::render_template_vars(&node.prompt, &inputs, &vars)
                    .unwrap_or_else(|_| node.prompt.clone())
            } else {
                let name = match file {
                    true => crate::exec::file_name_of(&node.prompt, &inputs, &vars),
                    false => crate::runctl::fill_vars(&node.prompt, &vars),
                };
                let name = name.unwrap_or_else(|_| node.prompt.clone());
                [name.trim(), given.trim()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n\n")
            };
            let head =
                t(lang, "[평가: 하지 않음] {what}").replace("{what}", t(lang, node.mode.label()));
            format!("{head}\n{own}")
        };
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
            Self::stash_output(node);
            node.output = text;
        }
        true
    }

    /// The suites window.
    pub(crate) fn render_suites_window(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        if !self.suites_open {
            return;
        }
        let mut open = true;
        let titles: Vec<(usize, String)> =
            self.nodes.iter().map(|n| (n.id, n.title.clone())).collect();
        let doc = self.extras.doc_id.clone();
        let running = self
            .suite_drive
            .as_ref()
            .map(|d| (d.suite.name.clone(), d.next, d.rows.len()));
        // What a row does besides answering, by the cards' titles.
        let named = |f: &dyn Fn(&crate::node::PromptNode) -> bool| -> String {
            let on: Vec<&str> = self
                .nodes
                .iter()
                .filter(|n| n.enabled && f(n))
                .map(|n| n.title.as_str())
                .collect();
            crate::state::some_names(&on)
        };
        let acts = RowActs {
            pretended: named(&|n| n.is_pretended()),
            real: named(&|n| n.acts_every_row()),
        };
        let mut start = None;
        let mut stop = false;
        let mut pick_for = None;
        let mut remove = None;
        let confirm = self.confirm_remove;
        let mut arm_remove = None;
        let mut name_event: Option<(usize, bool, String)> = None;
        let mut changed = false;
        let key = std::iter::once(doc.as_str())
            .chain(self.extras.suites.iter().map(|s| s.name.as_str()))
            .collect::<Vec<_>>()
            .join("\u{1f}");
        let names: Vec<String> = self.extras.suites.iter().map(|s| s.name.clone()).collect();
        // Every result file read and parsed: on a thread, or a suite of many rows held the
        // window every two seconds.
        let all_runs = self
            .seen
            .suite_runs
            .aside(&key, Duration::from_secs(5), ctx, move || {
                names.iter().map(|n| evals::list(&doc, n)).collect()
            });
        let all_runs = all_runs.unwrap_or_default();
        // Above the cards, and the canvas under it is not the canvas: as the history window.
        self.stage_modal_rect(ctx, "suites-window");
        let screen_h = ctx.content_rect().height();
        let pal = crate::theme::palette(self.config.theme);
        crate::gui::Shell::new(
            "suites-window",
            crate::gui::Icon::ListCheck,
            t(lang, "평가 스위트"),
            lang,
            self.config.theme,
        )
        .subtitle(t(lang, "데이터셋의 행마다 돌려 답을 검사하고 지난번과 비교합니다"))
        .size(560.0, 560.0)
        .min_size(380.0, 260.0)
        .show(ctx, &mut open, |ui| {
                ui.label(subtle(t(
                    lang,
                    "데이터셋(CSV·JSONL)의 행마다 캔버스를 한 번 돌리고, 고른 노드의 답을 검사합니다. 열은 실행 변수 {{var.열}}로 들어가고, 검사에서는 {{열}}로 씁니다.",
                )));
                if let Some((name, next, n)) = &running {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            t(lang, "'{name}' 실행 중: 행 {i}/{n}")
                                .replace("{name}", name)
                                .replace("{i}", &next.to_string())
                                .replace("{n}", &n.to_string()),
                        );
                        if ui.button(t(lang, "멈추기")).clicked() {
                            stop = true;
                        }
                    });
                }
                // Above the list: under a 560 px list it was past the bottom of the screen.
                if ui.button(t(lang, "+ 평가 스위트")).clicked() {
                    self.extras.suites.push(Suite {
                        name: format!("suite{}", self.extras.suites.len() + 1),
                        ..Suite::default()
                    });
                    changed = true;
                }
                // The list takes what height is left on the screen.
                let room = (screen_h - 220.0).clamp(160.0, 560.0);
                egui::ScrollArea::vertical().max_height(room).show(ui, |ui| {
                    for (i, s) in self.extras.suites.iter_mut().enumerate() {
                        egui::CollapsingHeader::new(&s.name)
                            .id_salt(("suite", i))
                            .default_open(true)
                            .show(ui, |ui| {
                                changed |= suite_editor(
                                    ui,
                                    lang,
                                    i,
                                    s,
                                    &titles,
                                    &acts,
                                    &mut pick_for,
                                    &mut name_event,
                                );
                                ui.horizontal(|ui| {
                                    if ui
                                        .add_enabled(running.is_none(), egui::Button::new(t(lang, "▶ 실행")))
                                        .clicked()
                                    {
                                        start = Some(i);
                                    }
                                    // Twice: its settings go with no undo.
                                    let armed = confirm == Some(("suite", i));
                                    let label =
                                        if armed { "정말 지우기" } else { "스위트 지우기" };
                                    if crate::gui::weighted_button(
                                        ui,
                                        &pal,
                                        t(lang, label),
                                        crate::gui::Weight::Danger,
                                        true,
                                    )
                                    .clicked()
                                    {
                                        if armed {
                                            remove = Some(i);
                                        } else {
                                            arm_remove = Some(i);
                                        }
                                    }
                                });
                                let runs = all_runs.get(i).map(Vec::as_slice).unwrap_or(&[]);
                                if let Some(last) = runs.first() {
                                    results_view(ui, lang, last, runs.get(1));
                                }
                            });
                    }
                });
            });
        if changed {
            self.mark_dirty();
        }
        // The name left this frame is settled first: a pick or a remove clicked in the
        // same frame works on the name as renamed.
        match name_event {
            Some((i, true, old)) => self.name_edit = Some(("suite", i, old)),
            Some((i, false, _)) => {
                if let Some(("suite", at, old)) = self.name_edit.take()
                    && at == i
                {
                    self.rename_suite(i, &old);
                }
            }
            None => {}
        }
        if let Some(name) = pick_for
            .and_then(|i| self.extras.suites.get(i))
            .map(|s| s.name.clone())
        {
            self.file_dialogs
                .ask(crate::filedialog::FileFor::SuiteData(name), lang);
        }
        if let Some(i) = arm_remove {
            self.confirm_remove = Some(("suite", i));
        }
        if let Some(i) = remove {
            self.extras.suites.remove(i);
            self.confirm_remove = None;
            self.name_edit = None;
            self.mark_dirty();
        }
        if stop && let Some(d) = self.suite_drive.as_mut() {
            d.stop = true;
        }
        if let Some(i) = start {
            self.start_suite(i);
        }
        if !open && matches!(self.confirm_remove, Some(("suite", _))) {
            self.confirm_remove = None;
        }
        self.suites_open = open;
    }

    /// The versions window: the document's versions, what changed since one, putting one back.
    pub(crate) fn render_versions_window(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        if !self.versions_open {
            return;
        }
        let doc = self.doc_id();
        let of = doc.clone();
        let versions = self
            .seen
            .versions
            .aside(&doc, Duration::from_secs(2), ctx, move || {
                crate::versions::list(&of)
            });
        let reading = versions.is_none();
        let versions = versions.unwrap_or_default();
        // Hashing serializes every card (94 ms at 5,000): made again when the canvas was
        // saved since, not once a second. Every change that is kept goes through the autosave.
        let key = format!("{doc}#{}", self.save_gen);
        let now = self
            .seen
            .version_now
            .get(&key, Duration::from_secs(3600), || {
                crate::versions::of(&self.nodes, &self.vars).hash
            });
        let now = now.as_str();
        let mut open = true;
        let mut pick = self.version_pick.clone();
        let mut restore = None;
        // Above the cards, and the canvas under it is not the canvas: as the history window.
        self.stage_modal_rect(ctx, "versions-window");
        let screen_h = ctx.content_rect().height();
        let pal = crate::theme::palette(self.config.theme);
        crate::gui::Shell::new(
            "versions-window",
            crate::gui::Icon::Layers,
            t(lang, "판 이력"),
            lang,
            self.config.theme,
        )
        .subtitle(t(lang, "실행할 때의 캔버스를 비교하고 되돌립니다"))
        .size(560.0, 520.0)
        .min_size(380.0, 260.0)
        .show(ctx, &mut open, |ui| {
                ui.label(subtle(t(
                    lang,
                    "실행을 시작할 때마다 캔버스(노드·연결·프롬프트·모델, 결과 제외)를 판으로 남깁니다. 판을 고르면 지금과 무엇이 다른지 보여 줍니다.",
                )));
                if reading {
                    ui.spinner();
                } else if versions.is_empty() {
                    ui.label(t(lang, "아직 남은 판이 없습니다. 한 번 실행하세요."));
                }
                egui::ScrollArea::vertical()
                    .id_salt("versions-list")
                    .max_height(200.0)
                    .show(ui, |ui| {
                        for v in versions.iter() {
                            let when = chrono::DateTime::from_timestamp(v.saved as i64, 0)
                                .map(|d| {
                                    d.with_timezone(&chrono::Local).format("%m-%d %H:%M").to_string()
                                })
                                .unwrap_or_default();
                            let mark = if v.hash == now { t(lang, " (지금)") } else { "" };
                            // What the version holds, not its hash (the hash on hover).
                            let title = format!("{when}{mark}");
                            let detail =
                                t(lang, "노드 {n}개").replace("{n}", &v.nodes.len().to_string());
                            if crate::gui::list_row(
                                ui,
                                &pal,
                                pick.as_deref() == Some(&v.hash),
                                &title,
                                &detail,
                            )
                            .on_hover_text(&v.hash)
                            .clicked()
                            {
                                pick = Some(v.hash.clone());
                            }
                            ui.add_space(2.0);
                        }
                    });
                if let Some(h) = &pick
                    && let Some(v) = versions.iter().find(|v| &v.hash == h)
                {
                    ui.separator();
                    ui.label(section_title(t(lang, "그 판 → 지금")));
                    let lines = self
                        .seen
                        .version_diff
                        .get(h, Duration::from_secs(1), || {
                            crate::versions::diff(&v.cards_over(&self.nodes), &self.nodes, lang)
                        });
                    // The action before the list: under sixty lines it fell off the screen.
                    if v.hash != now && ui.button(t(lang, "이 판으로 되돌리기")).clicked() {
                        restore = Some(v.hash.clone());
                    }
                    if lines.is_empty() {
                        ui.label(subtle(t(lang, "실행에 영향을 주는 차이가 없습니다.")));
                    }
                    let room = (screen_h - 420.0).clamp(120.0, 600.0);
                    egui::ScrollArea::vertical()
                        .id_salt("versions-diff")
                        .max_height(room)
                        .show(ui, |ui| {
                            for l in lines.iter() {
                                ui.label(egui::RichText::new(l).monospace());
                            }
                        });
                }
            });
        if let Some(h) = restore {
            self.restore_version(&h);
            self.seen.version_now.clear();
            self.seen.version_diff.clear();
        }
        self.version_pick = pick;
        self.versions_open = open;
        if !open {
            // A hundred versions of a big canvas are not kept for a window that is closed.
            self.seen.versions.clear();
            crate::versions::forget_read();
        }
    }
}

/// The cards that do more than answer when a row runs, by their titles.
struct RowActs {
    /// Left out unless the suite says so: sending, saving, asking, waiting.
    pretended: String,
    /// Run in every row whatever it says: code, tools, other canvases, uploads.
    real: String,
}

/// One suite's settings. True when something changed.
#[allow(clippy::too_many_arguments)]
fn suite_editor(
    ui: &mut egui::Ui,
    lang: crate::i18n::Lang,
    i: usize,
    s: &mut Suite,
    titles: &[(usize, String)],
    acts: &RowActs,
    pick_for: &mut Option<usize>,
    name_event: &mut Option<(usize, bool, String)>,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(t(lang, "이름"));
        let field = ui.add(
            egui::TextEdit::singleline(&mut s.name)
                .id(egui::Id::unique(("suite-name", i)))
                .desired_width(160.0),
        );
        changed |= field.changed();
        // The rename (and its results) is carried out when the field is left.
        if field.gained_focus() {
            *name_event = Some((i, true, s.name.clone()));
        } else if field.lost_focus() {
            *name_event = Some((i, false, s.name.clone()));
        }
    });
    ui.horizontal(|ui| {
        ui.label(t(lang, "데이터셋"));
        changed |= ui
            .add(
                egui::TextEdit::singleline(&mut s.dataset)
                    .desired_width(300.0)
                    .hint_text("C:\\data\\cases.csv"),
            )
            .own_undo()
            .changed();
        if ui
            .small_button("…")
            .on_hover_text(t(lang, "데이터셋 파일 고르기"))
            .clicked()
        {
            *pick_for = Some(i);
        }
    });
    ui.horizontal(|ui| {
        ui.label(t(lang, "검사할 노드"));
        let shown = s
            .target
            .and_then(|id| titles.iter().find(|(n, _)| *n == id))
            .map(|(_, t)| t.clone())
            .unwrap_or_else(|| t(lang, "마지막 노드").to_string());
        egui::ComboBox::from_id_salt(("suite-target", i))
            .selected_text(shown)
            .show_ui(ui, |ui| {
                changed |= ui
                    .selectable_value(&mut s.target, None, t(lang, "마지막 노드"))
                    .changed();
                for (id, title) in titles {
                    changed |= ui
                        .selectable_value(&mut s.target, Some(*id), title)
                        .changed();
                }
            });
    });
    let mut drop = None;
    for (ci, c) in s.checks.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            let shown = match &c.unknown {
                Some(name) => name.as_str(),
                None => t(lang, c.kind.label()),
            };
            egui::ComboBox::from_id_salt(("suite-check", i, ci))
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for k in CheckKind::ALL {
                        let on = c.unknown.is_none() && c.kind == k;
                        let mut choice = ui.selectable_label(on, t(lang, k.label()));
                        if let Some(about) = k.about() {
                            choice = choice.on_hover_text(t(lang, about));
                        }
                        if choice.clicked() && !on {
                            c.kind = k;
                            c.unknown = None;
                            changed = true;
                        }
                    }
                });
            if c.unknown.is_none() && c.kind.takes_value() {
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut c.value)
                            .desired_width(220.0)
                            .hint_text(t(lang, c.kind.hint())),
                    )
                    .own_undo()
                    .changed();
            }
            if ui
                .small_button("×")
                .on_hover_text(t(lang, "이 검사 지우기"))
                .clicked()
            {
                drop = Some(ci);
            }
        });
    }
    if let Some(ci) = drop {
        s.checks.remove(ci);
        changed = true;
    }
    if ui.small_button(t(lang, "+ 검사")).clicked() {
        s.checks.push(Check::default());
        changed = true;
    }
    if s.checks.is_empty() {
        ui.label(subtle(t(
            lang,
            "검사가 없으면 노드가 실패하지 않았는지만 봅니다.",
        )));
    }
    if !acts.pretended.is_empty() {
        changed |= ui
            .checkbox(&mut s.acts, t(lang, "행마다 실제로 보내고 저장하기"))
            .on_hover_text(t(
                lang,
                "끄면 알림·HTTP 전송·파일 저장은 하지 않고 보낼 글만 다음으로 넘기며, 승인과 대기는 그냥 지나갑니다",
            ))
            .changed();
        if s.acts {
            ui.colored_label(
                crate::theme::warn_ink(ui),
                t(lang, "행마다 실제로 함: {names}").replace("{names}", &acts.pretended),
            );
        } else {
            ui.label(subtle(
                t(lang, "평가 중에는 하지 않음: {names}").replace("{names}", &acts.pretended),
            ));
        }
    }
    if !acts.real.is_empty() {
        ui.label(subtle(
            t(lang, "행마다 다시 도는 도구·코드: {names}").replace("{names}", &acts.real),
        ));
    }
    changed
}

/// What to know before a comparison is believed.
fn compare_notes(lang: crate::i18n::Lang, c: &evals::Compare) -> Vec<String> {
    let mut out = Vec::new();
    if c.new > 0 {
        out.push(
            t(lang, "지난번에 없던 행 {n}개는 비교하지 않음").replace("{n}", &c.new.to_string()),
        );
    }
    if c.regraded {
        out.push(
            t(
                lang,
                "지난번과 검사가 달라, 차이가 답이 아니라 검사에서 왔을 수 있음",
            )
            .to_string(),
        );
    }
    out
}

/// A row's failed checks, in the screen's language.
fn shown_fails(lang: crate::i18n::Lang, fails: &[String]) -> String {
    fails
        .iter()
        .map(|f| evals::fail_text(lang, f))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The newest run of a suite, against the one before.
fn results_view(
    ui: &mut egui::Ui,
    lang: crate::i18n::Lang,
    run: &SuiteRun,
    before: Option<&SuiteRun>,
) {
    ui.label(
        t(
            lang,
            "최근: {p}/{n} 통과 · ${usd} · {tok}토큰 · 평균 {s}초 · 판 {v}",
        )
        .replace("{p}", &run.passed().to_string())
        .replace("{n}", &run.rows.len().to_string())
        .replace("{usd}", &format!("{:.4}", run.usd()))
        .replace("{tok}", &run.tokens().to_string())
        .replace("{s}", &format!("{:.1}", run.mean_secs()))
        .replace("{v}", run.version.get(..8).unwrap_or(&run.version)),
    );
    if run.stopped {
        ui.label(subtle(t(lang, "(끝까지 돌지 않고 멈춘 실행)")));
    }
    if let Some(b) = before {
        let c = evals::compare(b, run);
        ui.label(
            t(lang, "지난번 대비: 좋아짐 {b} · 나빠짐 {w} · 같음 {s}")
                .replace("{b}", &c.better.len().to_string())
                .replace("{w}", &c.worse.len().to_string())
                .replace("{s}", &c.same.to_string()),
        );
        for said in compare_notes(lang, &c) {
            ui.label(subtle(said));
        }
        for idx in &c.worse {
            if let Some(r) = run.rows.iter().find(|r| r.index == *idx) {
                ui.label(
                    egui::RichText::new(format!("× {} · {}", idx + 1, shown_fails(lang, &r.fails)))
                        .color(egui::Color32::from_rgb(200, 70, 70)),
                );
            }
        }
    }
    for r in run.rows.iter().filter(|r| !r.pass).take(10) {
        ui.label(subtle(format!(
            "{} · {} · {}",
            r.index + 1,
            shown_fails(lang, &r.fails),
            r.output.chars().take(80).collect::<String>()
        )));
    }
}
