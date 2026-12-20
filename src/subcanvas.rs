//! Sub-canvas: another saved canvas run as one node.
//!
//! The parent node's input goes to the sub-canvas's first nodes as reference data; the
//! nodes run in link order under the main run's rules — the same `PromptNode` checks for
//! failed inputs, error paths and branches, the same local steps (`run::run_local`),
//! automatic retries — and the output is the last node's (several end nodes come back
//! under their titles). Nodes whose inputs have ended run together, a few at a time
//! (`sched::Sched`); a canvas saved in sequential mode runs one at a time. Agents (with
//! the app's connected MCP servers), images, audio, knowledge search and memory reads run
//! here too; nodes that need a person — approvals, system output — and memory writes
//! (nothing here is saved) stop the run with a message, so a sub-canvas never does more
//! than it shows. Sub-canvases nest up to `MAX_DEPTH` deep and may not run themselves.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[cfg(test)]
use crate::llm::LlmOutput;
use crate::llm::{ContextBlock, LlmClient, LlmRequest, Usage};
use crate::node::{NodeMode, PromptNode};
use crate::run::{JobError, JobResult};
use crate::store::{AppConfig, Provider, RunVar};

/// Most sub-canvases inside one another.
pub const MAX_DEPTH: usize = 3;

/// What the worker needs from the app: a client and a default model per provider, the
/// settings the steps read, the run's variable values, and the canvases already running.
pub struct SubRunner {
    pub clients: HashMap<Provider, Arc<dyn LlmClient>>,
    pub models: HashMap<Provider, String>,
    /// Provider of the nodes that do not pick one.
    pub default_provider: Provider,
    /// File folder, web search, HTTP, alarms, time limit and language.
    pub cfg: AppConfig,
    /// Run variable values (`{{var.name}}`).
    pub vars: Vec<RunVar>,
    /// Canvas files being run, outermost first.
    pub stack: Vec<PathBuf>,
    /// What the canvas is given holds text from outside (the web, HTTP, an agent): its
    /// sending and code nodes do not run with it, as nobody is there to approve.
    pub outside: bool,
    /// Nodes run at once (1: one at a time, as saved in sequential mode).
    pub limit: usize,
    /// Saved in sequential mode with separate groups side by side: one node at a time in
    /// each group of linked nodes.
    pub one_per_group: bool,
    /// Knowledge bases of the app, by name.
    pub kbs: HashMap<String, Arc<dyn crate::knowledge::Embedder>>,
    /// A base's earlier names, to the name it has now (the file was saved before a rename).
    pub kb_names: HashMap<String, String>,
    /// The app's connected MCP servers and the tools agents may use.
    pub mcp: Vec<(String, Arc<crate::mcp::McpClient>)>,
    pub tools: Vec<crate::agent::AgentTool>,
    /// The sub-canvas file's memory (read only; marked as outside, the file cannot vouch).
    pub memory: Vec<crate::memory::MemoryItem>,
}

/// Nodes of a sub-canvas run at once at most.
pub const SUB_LIMIT: usize = 4;

/// Nodes at once for a canvas saved with `cfg` (its run mode).
pub fn limit_for(cfg: &AppConfig, app_limit: u32) -> usize {
    if cfg.mode == crate::store::RunMode::Sequential && !cfg.seq_groups {
        1
    } else {
        SUB_LIMIT.min(app_limit.max(1) as usize)
    }
}

/// A canvas saved in sequential mode whose separate groups run side by side.
pub fn one_per_group(cfg: &AppConfig) -> bool {
    cfg.mode == crate::store::RunMode::Sequential && cfg.seq_groups
}

/// A sub-canvas file's memory, every item marked as outside.
pub fn file_memory(items: &[crate::memory::MemoryItem]) -> Vec<crate::memory::MemoryItem> {
    items
        .iter()
        .cloned()
        .map(|mut m| {
            m.outside = true;
            m
        })
        .collect()
}

/// Why a sending or code node of a sub-canvas did not run.
pub const OUTSIDE_REFUSED: &str = "외부 글(웹·HTTP·에이전트)이 섞인 입력이라 하위 캔버스의 이 노드를 실행하지 않았습니다. 바깥 캔버스에서 승인 노드를 거치게 하거나 이 노드의 '외부 글이 와도 실행'을 켜세요";

/// The finished run: output text and the tokens all its model calls used.
#[derive(Debug)]
pub struct SubResult {
    pub text: String,
    pub usage: Option<Usage>,
    pub model: String,
    /// Each node's tokens priced at its own model. The sum priced at the last model made
    /// an Opus node cost a Haiku price, and nothing when the last one ran locally.
    pub cost: Option<f64>,
}

/// Why a sub-canvas failed, and what its model calls spent before it did: a failure after
/// paid calls is still paid for (as a bare text the parent's card, run and budget saw
/// nothing of it).
#[derive(Debug)]
pub struct SubError {
    pub message: String,
    pub usage: Option<Usage>,
    /// Priced call by call, as a finished run's.
    pub cost: Option<f64>,
}

/// The message a cancelled sub-canvas ends with.
const CANCELLED: &str = "취소됨";

impl SubError {
    /// The parent node's error: the message, with what was spent when anything was.
    pub(crate) fn into_job_error(self) -> JobError {
        let base = if self.message == CANCELLED {
            JobError::Cancelled
        } else {
            JobError::Other(self.message)
        };
        match self.usage {
            Some(u) => JobError::SpentPriced(Box::new(base), u, self.cost),
            None => base,
        }
    }
}

impl From<String> for SubError {
    fn from(message: String) -> Self {
        SubError {
            message,
            usage: None,
            cost: None,
        }
    }
}

impl From<&str> for SubError {
    fn from(message: &str) -> Self {
        SubError::from(message.to_string())
    }
}

impl std::ops::Deref for SubError {
    type Target = str;
    fn deref(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for SubError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl PartialEq<&str> for SubError {
    fn eq(&self, other: &&str) -> bool {
        self.message == *other
    }
}

/// One node's answer: text, tokens, model.
/// Text, tokens, model, and the cost when the answer was priced already (a nested
/// sub-canvas prices its calls one by one; priced again at its last model, an Opus call
/// before a local one cost nothing).
type Answer = (String, Option<Usage>, String, Option<f64>);

fn supported(mode: NodeMode) -> bool {
    !matches!(
        mode,
        NodeMode::Approve | NodeMode::SystemWrite | NodeMode::MemoryWrite | NodeMode::Unknown
    )
}

/// Sleeps `wait`, or returns false as soon as `cancel` is raised.
fn sleep_unless(cancel: &AtomicBool, wait: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < wait {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50).min(wait));
    }
    !cancel.load(Ordering::Relaxed)
}

/// The time a whole sub-canvas gets: each node's own limit (the parent's when it has
/// none), a wait node's wait on top. "The parent's limit times the nodes" gave a canvas
/// with a 10-minute wait 6 minutes, and it timed out every time.
pub(crate) fn time_limit(
    nodes: &[PromptNode],
    per_node: Duration,
    now: chrono::DateTime<chrono::Local>,
) -> Duration {
    let total = nodes
        .iter()
        .filter(|n| n.enabled)
        .map(|n| {
            let own = n
                .timeout_secs
                .map(|s| Duration::from_secs(u64::from(s).clamp(10, crate::run::NODE_TIMEOUT_MAX)))
                .unwrap_or(per_node);
            if n.mode == NodeMode::Wait {
                crate::exec::wait_duration(&n.prompt, now).map_or(own, |w| w + own)
            } else {
                own
            }
        })
        .fold(Duration::ZERO, |sum, d| sum.saturating_add(d));
    total.max(per_node)
}

pub fn run_sub(
    runner: &SubRunner,
    mut nodes: Vec<PromptNode>,
    input: &str,
    cancel: &AtomicBool,
    progress: &dyn Fn(usize, usize),
) -> Result<SubResult, SubError> {
    let lang = runner.cfg.lang;
    for n in &mut nodes {
        if let Some(now) = runner.kb_names.get(&n.knowledge) {
            n.knowledge = now.clone();
        }
    }
    let ids: Vec<usize> = nodes.iter().filter(|n| n.enabled).map(|n| n.id).collect();
    if ids.is_empty() {
        return Err("하위 캔버스에 켜진 노드가 없습니다".into());
    }
    if let Some(bad) = nodes.iter().find(|n| n.enabled && !supported(n.mode)) {
        return Err(format!(
            "하위 캔버스의 '{}' 노드는 {} 모드라 여기서 실행할 수 없습니다 (승인·시스템 출력은 사람이 필요하고, 기억 쓰기는 저장되지 않습니다)",
            bad.title,
            crate::blueprint::mode_name(bad.mode)
        )
        .into());
    }
    for n in &mut nodes {
        n.output.clear();
        n.branch_skipped = false;
        n.branch_taken = None;
    }
    let order = crate::node::topo_order(&nodes, &ids);
    let mut sched = crate::sched::Sched::new(
        &order,
        |id| {
            nodes
                .iter()
                .find(|n| n.id == id)
                .map(|n| n.inputs.clone())
                .unwrap_or_default()
        },
        runner.limit,
    );
    if runner.one_per_group {
        sched = sched.one_per_group();
    }
    let mut failed: Vec<usize> = Vec::new();
    let mut usage: Option<Usage> = None;
    let mut cost: Option<f64> = None;
    let mut last_model = String::new();
    let mut begun = 0;
    // Every way out after a call keeps what the calls spent (a cancel or a time-out too:
    // the calls before it were billed).
    let spent = |message: String, usage: Option<Usage>, cost: Option<f64>| SubError {
        message,
        usage,
        cost,
    };
    // Waves: every node whose inputs ended starts (up to the limit), on threads of its own;
    // what they answer is put on the canvas before the next wave is chosen.
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(spent(CANCELLED.to_string(), usage, cost));
        }
        if sched.done() {
            break;
        }
        if sched.stuck() {
            return Err(spent(
                "하위 캔버스의 연결이 서로를 기다립니다 (순환)".to_string(),
                usage,
                cost,
            ));
        }
        let mut runs: Vec<(usize, PromptNode, bool)> = Vec::new();
        for id in sched.ready() {
            sched.start(id);
            begun += 1;
            progress(begun, order.len());
            match prepare(runner, &mut nodes, id, &ids, &mut failed) {
                Some((node, feeds)) => runs.push((id, node, feeds)),
                None => sched.finish(id),
            }
        }
        let shared = &nodes;
        let results: Vec<(usize, Result<Answer, JobError>)> = std::thread::scope(|s| {
            let handles: Vec<_> = runs
                .iter()
                .map(|(id, node, feeds)| {
                    s.spawn(move || {
                        (
                            *id,
                            run_with_retries(runner, node, shared, input, *feeds, cancel),
                        )
                    })
                })
                .collect();
            handles
                .into_iter()
                .zip(runs.iter())
                .map(|(h, (id, _, _))| {
                    h.join().unwrap_or_else(|_| {
                        (
                            *id,
                            Err(JobError::Other("노드 실행이 멈췄습니다".to_string())),
                        )
                    })
                })
                .collect()
        });
        for (id, got) in results {
            sched.finish(id);
            match got {
                Ok((text, used, model, priced)) => {
                    if let Some(u) = used {
                        usage.get_or_insert_with(Usage::default).add(&u);
                        let c =
                            priced.or_else(|| crate::pricing::cost(&model, &u, chrono::Utc::now()));
                        if let Some(c) = c {
                            *cost.get_or_insert(0.0) += c;
                        }
                    }
                    if !model.is_empty() {
                        last_model = model;
                    }
                    if let Some(n) = nodes.iter_mut().find(|n| n.id == id) {
                        if n.mode == NodeMode::Branch {
                            let rules = crate::runctl::fill_vars(&n.prompt, &runner.vars)
                                .unwrap_or_else(|_| n.prompt.clone());
                            n.branch_taken = crate::exec::choose_branch(&rules, &text).ok();
                        }
                        n.output = text;
                    }
                }
                Err(e) => {
                    // A failed agent's billed steps (or a nested canvas's calls, priced
                    // already) are this run's cost too.
                    let (paid, priced) = match &e {
                        JobError::Spent(_, u) => (Some(*u), None),
                        JobError::SpentPriced(_, u, c) => (Some(*u), *c),
                        JobError::NoAnswer(_, Some(u)) => (Some(*u), None),
                        _ => (None, None),
                    };
                    if let Some(u) = paid {
                        usage.get_or_insert_with(Usage::default).add(&u);
                        let c = priced.or_else(|| {
                            let n = nodes.iter().find(|n| n.id == id)?;
                            let provider = n.provider.unwrap_or(runner.default_provider);
                            let model = n.effective_model(
                                runner
                                    .models
                                    .get(&provider)
                                    .map(String::as_str)
                                    .unwrap_or(provider.default_model()),
                            );
                            crate::pricing::cost(&model, &u, chrono::Utc::now())
                        });
                        if let Some(c) = c {
                            *cost.get_or_insert(0.0) += c;
                        }
                    }
                    let cancelled = match &e {
                        JobError::Spent(inner, _) | JobError::SpentPriced(inner, _, _) => {
                            matches!(**inner, JobError::Cancelled)
                        }
                        other => matches!(other, JobError::Cancelled),
                    };
                    if cancelled {
                        return Err(spent(CANCELLED.to_string(), usage, cost));
                    }
                    set_output(&mut nodes, id, format!("[오류] {}", e.display(lang)));
                    failed.push(id);
                }
            }
        }
    }
    let ends: Vec<&PromptNode> = order
        .iter()
        .filter(|id| {
            !nodes
                .iter()
                .any(|n| ids.contains(&n.id) && n.inputs.contains(id))
        })
        .filter_map(|id| nodes.iter().find(|n| n.id == *id))
        .filter(|n| !n.branch_skipped)
        .collect();
    if !ends.is_empty() && ends.iter().all(|n| failed.contains(&n.id)) {
        let first = ends[0];
        return Err(spent(
            format!("'{}': {}", first.title, first.output),
            usage,
            cost,
        ));
    }
    let text = match ends.as_slice() {
        [one] => one.output.clone(),
        many => many
            .iter()
            .map(|n| format!("## {}\n{}", n.title, n.output.trim_end()))
            .collect::<Vec<_>>()
            .join("\n\n"),
    };
    Ok(SubResult {
        text,
        usage,
        model: last_model,
        cost,
    })
}

/// The main run's rules before a node runs, in its order: failed inputs, dead branches,
/// variables, outside text. A memory read is done here. None: the node ended here (its
/// output says why); otherwise the node to run (variables filled) and whether it starts
/// the sub-canvas.
fn prepare(
    runner: &SubRunner,
    nodes: &mut [PromptNode],
    id: usize,
    ids: &[usize],
    failed: &mut Vec<usize>,
) -> Option<(PromptNode, bool)> {
    let mut node = nodes.iter().find(|n| n.id == id).cloned()?;
    if node.blocked_by(|src| failed.contains(&src)) {
        set_output(
            nodes,
            id,
            "[건너뜀] 연결된 이전 노드가 실패했습니다.".to_string(),
        );
        failed.push(id);
        return None;
    }
    let ins: Vec<&PromptNode> = node
        .inputs
        .iter()
        .filter(|src| ids.contains(src))
        .filter_map(|src| nodes.iter().find(|n| n.id == *src))
        .collect();
    let dead = !ins.is_empty()
        && ins
            .iter()
            .all(|src| src.branch_skipped || !node.edge_active(src));
    if dead {
        if let Some(n) = nodes.iter_mut().find(|n| n.id == id) {
            n.branch_skipped = true;
        }
        return None;
    }
    // Variables fill the node's own prompt and instructions, as in the main run.
    match (
        crate::runctl::fill_vars(&node.prompt, &runner.vars),
        crate::runctl::fill_vars(&node.system, &runner.vars),
    ) {
        // An HTTP spec fills them itself, escaped (as in the main run).
        (Ok(_), Ok(_)) if node.mode == crate::node::NodeMode::Http => {}
        (Ok(prompt), Ok(system)) => {
            node.prompt = prompt;
            node.system = system;
        }
        (Err(name), _) | (_, Err(name)) => {
            set_output(nodes, id, format!("[오류] 실행 변수 '{name}'가 없습니다."));
            failed.push(id);
            return None;
        }
    }
    let feeds_from_parent = !node.inputs.iter().any(|src| ids.contains(src));
    // No window to ask in: outside text does not reach a sending or code node.
    if node.is_taint_sink()
        && !node.trust_inputs
        && runner.cfg.outside_text_gate
        && (runner.outside || crate::runctl::outside_source(nodes, id).is_some())
    {
        set_output(nodes, id, format!("[오류] {OUTSIDE_REFUSED}"));
        failed.push(id);
        return None;
    }
    if node.mode == NodeMode::MemoryRead {
        let spec = node.prompt.trim();
        match crate::memory::read(&runner.memory, if spec.is_empty() { "*" } else { spec }) {
            Some((text, outside)) => {
                if let Some(n) = nodes.iter_mut().find(|n| n.id == id) {
                    n.output = text;
                    n.outside_output = outside;
                }
            }
            // As on the canvas: a read of nothing may go on.
            None if node.memory_optional => {
                set_output(nodes, id, format!("(기억 없음: {spec})"));
            }
            None => {
                set_output(
                    nodes,
                    id,
                    format!("[오류] 기억에 그런 것이 없습니다: {spec}"),
                );
                failed.push(id);
            }
        }
        return None;
    }
    Some((node, feeds_from_parent))
}

/// `run_node` with the node's automatic retries.
fn run_with_retries(
    runner: &SubRunner,
    node: &PromptNode,
    nodes: &[PromptNode],
    input: &str,
    feeds_from_parent: bool,
    cancel: &AtomicBool,
) -> Result<Answer, JobError> {
    let mut tries = 0;
    loop {
        match run_node(runner, node, nodes, input, feeds_from_parent, cancel) {
            Err(e) if e.is_retryable() && tries < node.retry_limit() => {
                tries += 1;
                let seed = (node.id as u64).wrapping_mul(7919) ^ u64::from(tries);
                let wait = crate::runctl::retry_delay(tries, e.retry_after(), seed);
                if !sleep_unless(cancel, wait) {
                    return Err(JobError::Cancelled);
                }
            }
            other => return other,
        }
    }
}

/// What a knowledge node looks for: its prompt (inputs filled in), or its inputs.
fn knowledge_query(
    node: &PromptNode,
    direct: &[crate::exec::InputDoc],
) -> Result<String, JobError> {
    let spec = node.prompt.trim();
    if spec.is_empty() {
        Ok(crate::exec::joined(direct))
    } else if spec.contains("{{") {
        crate::exec::render_template(spec, direct).map_err(JobError::Other)
    } else {
        Ok(spec.to_string())
    }
}

fn set_output(nodes: &mut [PromptNode], id: usize, text: String) {
    if let Some(n) = nodes.iter_mut().find(|n| n.id == id) {
        n.output = text;
    }
}

/// Runs one node of the sub-canvas on this thread.
fn run_node(
    runner: &SubRunner,
    node: &PromptNode,
    nodes: &[PromptNode],
    input: &str,
    feeds_from_parent: bool,
    cancel: &AtomicBool,
) -> Result<Answer, JobError> {
    let cfg = &runner.cfg;
    let timeout = node
        .timeout_secs
        .map(|s| Duration::from_secs(u64::from(s).clamp(10, crate::run::NODE_TIMEOUT_MAX)))
        .unwrap_or_else(|| Duration::from_secs(cfg.timeout_secs.clamp(10, 600)));
    let parent = feeds_from_parent && !input.trim().is_empty();
    // Direct inputs, the parent's input first when this node starts the sub-canvas.
    let mut direct = crate::node::direct_inputs(node, nodes);
    if parent {
        direct.insert(
            0,
            crate::exec::InputDoc {
                title: "input".to_string(),
                text: input.to_string(),
            },
        );
    }
    let text_only = |r: JobResult| match r {
        JobResult::Text(text) => Ok((text, None, String::new(), None)),
        JobResult::Llm { text, usage, model } => Ok((text, usage, model, None)),
        JobResult::Priced {
            text,
            usage,
            model,
            cost,
        } => Ok((text, usage, model, cost)),
        JobResult::Error(e) => Err(e),
    };
    if node.mode.is_local() {
        let mut ctx = crate::run::LocalCtx::of(cfg, timeout);
        if node.mode == crate::node::NodeMode::Http {
            ctx.vars = runner.vars.clone();
        }
        return text_only(crate::run::run_local(
            node.mode,
            &node.prompt,
            &direct,
            &node.attachments,
            &ctx,
            cancel,
        ));
    }
    let mut context = Vec::new();
    if parent {
        context.push(ContextBlock::new("parent:input", input.to_string()));
    }
    context.extend(crate::node::ancestor_context(node, nodes));
    context.extend(node.context.iter().cloned());
    match node.mode {
        NodeMode::Python => {
            let inputs = crate::run::python_inputs(&context);
            return text_only(crate::run::run_python(
                &node.prompt,
                &inputs,
                timeout,
                cancel,
                cfg.python_env_all,
            ));
        }
        NodeMode::WebSearch | NodeMode::WebCrawl => {
            return crate::run::web_fetch(node.mode, &node.prompt, cfg, timeout, cancel)
                .map(|t| (t, None, String::new(), None));
        }
        NodeMode::SubCanvas => {
            let outside = runner.outside || crate::runctl::outside_source(nodes, node.id).is_some();
            return nested(runner, node, &crate::exec::joined(&direct), outside, cancel);
        }
        // These need this PC's speech keys and an upload a person approved for this canvas.
        NodeMode::Transcribe => {
            return Err(JobError::Other(format!(
                "'{}': 음성 → 텍스트 노드는 하위 캔버스 안에서 실행할 수 없습니다",
                node.title
            )));
        }
        NodeMode::Audio if node.tts_engine == crate::speech::TtsEngine::Gnani => {
            return Err(JobError::Other(format!(
                "'{}': Gnani 음성은 하위 캔버스 안에서 쓸 수 없습니다 — Windows 음성으로 바꾸세요",
                node.title
            )));
        }
        NodeMode::Image | NodeMode::Audio => {
            let media = if node.mode == NodeMode::Image {
                crate::media::MediaKind::Image
            } else {
                crate::media::MediaKind::Audio
            };
            let mut parts = vec![node.prompt.clone()];
            parts.extend(context.iter().map(|c| c.text.clone()));
            let stem = crate::media::unique_stem(&format!("sub_{}", node.id));
            let wait = timeout.saturating_mul(3).max(Duration::from_secs(120));
            return match crate::run::make_media(
                media,
                parts.join("\n"),
                stem,
                node.id,
                wait,
                cancel,
            ) {
                JobResult::Text(path) => {
                    let label = if media == crate::media::MediaKind::Image {
                        "[이미지 저장됨] {path}"
                    } else {
                        "[오디오 저장됨] {path}"
                    };
                    Ok((
                        crate::i18n::t(cfg.lang, label).replace("{path}", &path),
                        None,
                        String::new(),
                        None,
                    ))
                }
                JobResult::Error(e) => Err(e),
                JobResult::Llm { text, .. } | JobResult::Priced { text, .. } => {
                    Ok((text, None, String::new(), None))
                }
            };
        }
        NodeMode::Knowledge => {
            let emb = runner.kbs.get(&node.knowledge).ok_or_else(|| {
                JobError::Other(format!("'{}': 지식 묶음을 고르세요", node.title))
            })?;
            let query = knowledge_query(node, &direct)?;
            let k = node.knowledge_k.clamp(1, 20) as usize;
            return crate::knowledge::query(&node.knowledge, emb.as_ref(), &query, k)
                .map(|t| (t, None, String::new(), None))
                .map_err(JobError::Other);
        }
        _ => {}
    }
    let provider = node.provider.unwrap_or(runner.default_provider);
    let client = runner
        .clients
        .get(&provider)
        .ok_or_else(|| JobError::Other(format!("'{}': AI 공급자를 쓸 수 없습니다", node.title)))?;
    let model = node.effective_model(
        runner
            .models
            .get(&provider)
            .map(String::as_str)
            .unwrap_or(provider.default_model()),
    );
    let system = if node.system.trim().is_empty() {
        node.mode.system_preset_in(cfg.lang).unwrap_or_default()
    } else {
        node.system.clone()
    };
    let call = |req: &LlmRequest| -> Result<Answer, JobError> {
        let out = client.generate_full(req).map_err(JobError::from)?;
        Ok((out.text, out.usage, req.model.clone(), None))
    };
    match node.mode {
        NodeMode::KnowledgeAnswer => {
            let emb = runner.kbs.get(&node.knowledge).ok_or_else(|| {
                JobError::Other(format!("'{}': 지식 묶음을 고르세요", node.title))
            })?;
            let query = knowledge_query(node, &direct)?;
            let k = node.knowledge_k.clamp(1, 20) as usize;
            let found = crate::knowledge::query(&node.knowledge, emb.as_ref(), &query, k)
                .map_err(JobError::Other)?;
            context.push(ContextBlock::new(
                format!("knowledge:{}", node.knowledge),
                found,
            ));
            let system = if node.system.trim().is_empty() {
                crate::kbapp::answer_system(cfg.lang)
            } else {
                node.system.clone()
            };
            let req = LlmRequest::new(query, context, model).with_options(
                node.temperature,
                node.max_tokens,
                system,
            );
            call(&req)
        }
        NodeMode::Agent => {
            let base = crate::agent::McpBackend::new(runner.mcp.clone(), runner.tools.clone());
            let known =
                runner
                    .kbs
                    .get(&node.knowledge)
                    .map(|emb| crate::knowledge::KnowledgeTools {
                        inner: &base,
                        base: node.knowledge.clone(),
                        embedder: Box::new(emb.clone()),
                    });
            if runner.mcp.is_empty() && known.is_none() {
                return Err(JobError::Other(format!(
                    "'{}': 에이전트는 연결된 MCP 서버나 지식 묶음이 필요합니다",
                    node.title
                )));
            }
            let tools: &dyn crate::agent::ToolBackend = match &known {
                Some(k) => k,
                None => &base,
            };
            let req = LlmRequest::new(node.prompt.clone(), context, model)
                .with_options(node.temperature, node.max_tokens, node.system.clone())
                .with_effort(node.effort.map(|e| e.key()));
            // The loop stops when nobody hears its progress: keep the receiver until it ends.
            let (ptx, _keep) = std::sync::mpsc::channel();
            let steps = node.max_steps.clamp(1, 10);
            match crate::agent::run_agent(&**client, tools, &req, steps, timeout, &ptx) {
                Ok(done) => Ok((
                    format!(
                        "{}\n{}",
                        done.answer,
                        crate::i18n::t(cfg.lang, "[에이전트 {n}단계{skills}]")
                            .replace("{n}", &done.steps.to_string())
                            .replace("{skills}", "")
                    ),
                    done.usage,
                    req.model.clone(),
                    None,
                )),
                Err(e) => Err(JobError::from_agent(*e)),
            }
        }
        NodeMode::Map => {
            let items = crate::exec::split_items(&crate::exec::joined(&direct));
            if items.is_empty() {
                return Err(JobError::Other(format!(
                    "'{}': 반복할 항목이 없습니다",
                    node.title
                )));
            }
            if items.len() > crate::exec::MAP_MAX_ITEMS {
                return Err(JobError::Other(format!(
                    "'{}': 항목 {}개 — 반복은 한 번에 {}개까지입니다",
                    node.title,
                    items.len(),
                    crate::exec::MAP_MAX_ITEMS
                )));
            }
            let reqs: Vec<LlmRequest> = items
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    LlmRequest::new(
                        crate::exec::item_prompt(&node.prompt, item, i + 1),
                        node.context.clone(),
                        model.clone(),
                    )
                    .with_options(
                        node.temperature,
                        node.max_tokens,
                        system.clone(),
                    )
                })
                .collect();
            let workers = crate::run::MAP_WORKERS.min(cfg.provider_concurrent.max(1) as usize);
            text_only(crate::run::run_map(
                &**client,
                &items,
                &reqs,
                workers,
                cancel,
                cfg.lang,
                |_, _| {},
            ))
        }
        NodeMode::Judge => {
            if direct.is_empty() {
                return Err(JobError::Other(format!(
                    "'{}': 평가할 입력이 없습니다",
                    node.title
                )));
            }
            let blocks = direct
                .iter()
                .enumerate()
                .map(|(i, d)| {
                    ContextBlock::new(crate::exec::judge_label(i + 1, &d.title), d.text.clone())
                })
                .collect();
            let req = LlmRequest::new(
                crate::exec::judge_prompt(cfg.lang, &node.prompt, direct.len()),
                blocks,
                model,
            )
            .with_options(node.temperature, node.max_tokens, node.system.clone())
            .with_schema(crate::exec::judge_schema());
            let (text, used, model, _) = call(&req)?;
            let verdict = crate::exec::judge_verdict(&text, &direct).map_err(JobError::Parse)?;
            Ok((verdict.to_output(&direct), used, model, None))
        }
        mode => {
            let mut prompt = node.prompt.clone();
            if mode == NodeMode::WebAnswer {
                let listed =
                    crate::run::web_fetch(NodeMode::WebSearch, &node.prompt, cfg, timeout, cancel)?;
                // Results are outside text: they go in as reference data, not instructions.
                context.push(ContextBlock::new("web:search", listed));
            }
            let extract = mode == NodeMode::Extract;
            if extract {
                prompt = crate::exec::extract_prompt(&node.prompt);
            }
            let mut req = LlmRequest::new(prompt, context, model)
                .with_options(node.temperature, node.max_tokens, system)
                .with_effort(node.effort.map(|e| e.key()));
            req.web_search = mode == NodeMode::AiSearch;
            req.lang = cfg.lang;
            let data =
                (mode == NodeMode::DataAnswer).then(|| (node.prompt.clone(), direct.clone()));
            crate::run::add_data_analysis(cfg.lang, &mut req, &data, &node.attachments)?;
            if extract {
                req = req
                    .with_schema(crate::exec::field_schema(&node.prompt).map_err(JobError::Other)?);
            }
            let (text, used, model, _) = call(&req)?;
            let text = if extract {
                crate::exec::json_answer(&text).map_err(JobError::Parse)?
            } else {
                text
            };
            Ok((text, used, model, None))
        }
    }
}

/// A sub-canvas inside this one: same rules, one level deeper; a canvas that is already
/// running is refused instead of running forever.
fn nested(
    runner: &SubRunner,
    node: &PromptNode,
    input: &str,
    outside: bool,
    cancel: &AtomicBool,
) -> Result<Answer, JobError> {
    if runner.stack.len() >= MAX_DEPTH {
        return Err(JobError::Other(format!(
            "하위 캔버스는 {MAX_DEPTH}단계까지만 겹칠 수 있습니다"
        )));
    }
    let path = PathBuf::from(node.prompt.trim().trim_matches('"'));
    let key = path.canonicalize().unwrap_or_else(|_| path.clone());
    if runner.stack.contains(&key) {
        return Err(JobError::Other(format!(
            "하위 캔버스가 자기 자신을 다시 부릅니다: {}",
            path.display()
        )));
    }
    let mut doc = std::fs::read_to_string(&path)
        .map_err(|e| format!("{}: {e}", path.display()))
        .and_then(|text| crate::store::StoredDoc::from_json(&text))
        .map_err(JobError::Other)?;
    // A file cannot vouch for its own nodes.
    for n in &mut doc.nodes {
        n.trust_inputs = false;
    }
    let mut stack = runner.stack.clone();
    stack.push(key);
    let child = SubRunner {
        clients: runner.clients.clone(),
        models: runner.models.clone(),
        default_provider: runner.default_provider,
        cfg: runner.cfg.clone(),
        vars: crate::runctl::merged_vars(&doc.vars, &runner.vars),
        stack,
        outside: outside && !node.trust_inputs,
        limit: limit_for(&doc.config, runner.limit as u32),
        one_per_group: one_per_group(&doc.config),
        kbs: runner.kbs.clone(),
        kb_names: runner.kb_names.clone(),
        mcp: runner.mcp.clone(),
        tools: runner.tools.clone(),
        memory: file_memory(&doc.extras.memory),
    };
    match run_sub(&child, doc.nodes, input, cancel, &|_, _| {}) {
        Ok(out) => Ok((out.text, out.usage, out.model, out.cost)),
        Err(e) => Err(e.into_job_error()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runner() -> SubRunner {
        let mock: Arc<dyn LlmClient> = Arc::new(crate::llm::MockClient::new(0));
        SubRunner {
            clients: [(Provider::Mock, mock)].into_iter().collect(),
            models: HashMap::new(),
            default_provider: Provider::Mock,
            cfg: AppConfig::default(),
            vars: Vec::new(),
            stack: Vec::new(),
            outside: false,
            limit: 1,
            one_per_group: false,
            kbs: HashMap::new(),
            kb_names: HashMap::new(),
            mcp: Vec::new(),
            tools: Vec::new(),
            memory: Vec::new(),
        }
    }

    /// A provider that answers after a while and counts how many calls overlap.
    struct Overlap {
        now: std::sync::atomic::AtomicUsize,
        most: std::sync::atomic::AtomicUsize,
    }

    impl LlmClient for Overlap {
        fn name(&self) -> &str {
            "overlap"
        }
        fn generate(&self, req: &LlmRequest) -> Result<String, crate::llm::LlmError> {
            let n = self.now.fetch_add(1, Ordering::SeqCst) + 1;
            self.most.fetch_max(n, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(150));
            self.now.fetch_sub(1, Ordering::SeqCst);
            Ok(format!("답:{}", req.prompt))
        }
    }

    /// Answers in turn from a list (an agent's script).
    struct Script(std::sync::Mutex<std::collections::VecDeque<String>>);

    impl LlmClient for Script {
        fn name(&self) -> &str {
            "script"
        }
        fn generate(&self, _: &LlmRequest) -> Result<String, crate::llm::LlmError> {
            Ok(self.0.lock().unwrap().pop_front().unwrap_or_default())
        }
    }

    /// Answers with a million output tokens a call, so each model's price shows.
    struct Metered;

    impl LlmClient for Metered {
        fn name(&self) -> &str {
            "metered"
        }
        fn generate_full(&self, _: &LlmRequest) -> Result<LlmOutput, crate::llm::LlmError> {
            Ok(LlmOutput {
                text: "답".into(),
                usage: Some(Usage {
                    output: 1_000_000,
                    calls: 1,
                    ..Usage::default()
                }),
            })
        }
    }

    /// A million output tokens a call: a tool call for an agent, an answer for the rest.
    struct MeteredTools;

    impl LlmClient for MeteredTools {
        fn name(&self) -> &str {
            "metered-tools"
        }
        fn generate_full(&self, req: &LlmRequest) -> Result<LlmOutput, crate::llm::LlmError> {
            let text = if req.prompt == "찾아" {
                r#"{"action":"tool","server":"knowledge","tool":"search_knowledge","arguments":{"query":"x"}}"#
            } else {
                "답"
            };
            Ok(LlmOutput {
                text: text.into(),
                usage: Some(Usage {
                    output: 1_000_000,
                    calls: 1,
                    ..Usage::default()
                }),
            })
        }
    }

    /// N4: an agent that fails after billed steps adds them to the sub-canvas's tokens and
    /// cost, priced at its own model.
    #[test]
    fn a_failed_agents_steps_are_the_sub_canvas_cost() {
        let mut r = runner();
        let c: Arc<dyn LlmClient> = Arc::new(MeteredTools);
        r.clients.insert(Provider::Mock, c);
        let base = format!("n4-{}", std::process::id());
        let emb: Arc<dyn crate::knowledge::Embedder> =
            Arc::new(crate::knowledge::tests::WordEmbedder);
        r.kbs.insert(base.clone(), emb);
        let mut agent = node(1, NodeMode::Agent, "찾아", &[]);
        agent.knowledge = base;
        agent.max_steps = 2;
        agent.model = Some("claude-opus-5-5".into());
        let mut other = node(2, NodeMode::Normal, "가", &[]);
        other.model = Some("claude-haiku-5-5".into());
        let out = run_sub(
            &r,
            vec![agent, other],
            "",
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap();
        assert_eq!(out.usage.map(|u| u.output), Some(3_000_000));
        let now = chrono::Utc::now();
        let step = Usage {
            output: 1_000_000,
            calls: 1,
            ..Usage::default()
        };
        let two = Usage {
            output: 2_000_000,
            calls: 2,
            ..Usage::default()
        };
        let want = crate::pricing::cost("claude-opus-5-5", &two, now).unwrap()
            + crate::pricing::cost("claude-haiku-5-5", &step, now).unwrap();
        let got = out.cost.unwrap();
        assert!((got - want).abs() < 1e-9, "{got} vs {want}");
    }

    /// Each node's tokens are priced at its own model: an Opus node and then a Haiku one
    /// cost both prices, not twice Haiku's.
    #[test]
    fn a_sub_canvas_prices_each_node_at_its_own_model() {
        let mut r = runner();
        let c: Arc<dyn LlmClient> = Arc::new(Metered);
        r.clients.insert(Provider::Mock, c);
        let mut big = node(1, NodeMode::Normal, "가", &[]);
        big.model = Some("claude-opus-5-5".into());
        let mut small = node(2, NodeMode::Normal, "나", &[1]);
        small.model = Some("claude-haiku-5-5".into());
        let out = run_sub(
            &r,
            vec![big, small],
            "",
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap();
        let u = Usage {
            output: 1_000_000,
            calls: 1,
            ..Usage::default()
        };
        let now = chrono::Utc::now();
        let want = crate::pricing::cost("claude-opus-5-5", &u, now).unwrap()
            + crate::pricing::cost("claude-haiku-5-5", &u, now).unwrap();
        let got = out.cost.unwrap();
        assert!((got - want).abs() < 1e-9, "{got} vs {want}");
        assert_eq!(out.usage.map(|u| u.output), Some(2_000_000));

        // E5 (2026-11-25): one level down the same canvas costs the same, not its sum
        // priced at the last model (Haiku twice).
        let dir = std::env::temp_dir().join(format!("symphony-nest-cost-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let inner = dir.join("inner.json");
        let mut big = node(1, NodeMode::Normal, "가", &[]);
        big.model = Some("claude-opus-5-5".into());
        let mut small = node(2, NodeMode::Normal, "나", &[1]);
        small.model = Some("claude-haiku-5-5".into());
        let doc = crate::store::StoredDoc {
            nodes: vec![big, small],
            next_id: 3,
            ..Default::default()
        };
        std::fs::write(&inner, doc.to_json().unwrap()).unwrap();
        let outer = node(1, NodeMode::SubCanvas, &inner.display().to_string(), &[]);
        let out = run_sub(&r, vec![outer], "", &AtomicBool::new(false), &|_, _| {}).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let got = out.cost.unwrap();
        assert!((got - want).abs() < 1e-9, "nested: {got} vs {want}");
    }

    /// X10: nodes whose inputs ended run together up to the limit, and the one after them
    /// waits for both; a canvas in sequential mode (limit 1) runs one at a time.
    #[test]
    fn independent_nodes_run_together_within_the_limit() {
        for (limit, want) in [(4, 2), (1, 1)] {
            let client = Arc::new(Overlap {
                now: Default::default(),
                most: Default::default(),
            });
            let mut r = runner();
            r.limit = limit;
            let c: Arc<dyn LlmClient> = client.clone();
            r.clients.insert(Provider::Mock, c);
            let nodes = vec![
                node(1, NodeMode::Normal, "가", &[]),
                node(2, NodeMode::Normal, "나", &[]),
                node(3, NodeMode::Template, "{{1}}+{{2}}", &[1, 2]),
            ];
            let out = run_sub(&r, nodes, "", &AtomicBool::new(false), &|_, _| {}).unwrap();
            assert_eq!(out.text, "답:가+답:나", "limit {limit}");
            assert_eq!(client.most.load(Ordering::SeqCst), want, "limit {limit}");
        }
        let saved = |mode, seq_groups| AppConfig {
            mode,
            seq_groups,
            ..AppConfig::default()
        };
        use crate::store::RunMode;
        assert_eq!(limit_for(&saved(RunMode::Sequential, false), 6), 1);
        assert_eq!(limit_for(&saved(RunMode::Sequential, true), 6), SUB_LIMIT);
        assert_eq!(limit_for(&saved(RunMode::Chain, false), 6), SUB_LIMIT);
        assert_eq!(limit_for(&saved(RunMode::Chain, false), 2), 2);
        assert!(one_per_group(&saved(RunMode::Sequential, true)));
        assert!(!one_per_group(&saved(RunMode::Chain, true)));
    }

    /// A canvas saved in sequential mode with separate groups side by side: two unlinked
    /// lines (1→2, 3→4) run side by side, while a fork inside one group (5→6, 5→7) still
    /// runs one node at a time.
    #[test]
    fn sequential_groups_run_side_by_side_in_a_sub_canvas() {
        for (nodes, want) in [
            (
                vec![
                    node(1, NodeMode::Normal, "가", &[]),
                    node(2, NodeMode::Normal, "{{1}}", &[1]),
                    node(3, NodeMode::Normal, "나", &[]),
                    node(4, NodeMode::Normal, "{{1}}", &[3]),
                ],
                2,
            ),
            (
                vec![
                    node(5, NodeMode::Normal, "가", &[]),
                    node(6, NodeMode::Normal, "{{1}}", &[5]),
                    node(7, NodeMode::Normal, "{{1}}", &[5]),
                ],
                1,
            ),
        ] {
            let client = Arc::new(Overlap {
                now: Default::default(),
                most: Default::default(),
            });
            let mut r = runner();
            r.limit = SUB_LIMIT;
            r.one_per_group = true;
            let c: Arc<dyn LlmClient> = client.clone();
            r.clients.insert(Provider::Mock, c);
            run_sub(&r, nodes, "", &AtomicBool::new(false), &|_, _| {}).unwrap();
            assert_eq!(client.most.load(Ordering::SeqCst), want);
        }
    }

    /// Keeps the requests it is sent.
    struct Seen(std::sync::Mutex<Vec<LlmRequest>>);

    impl LlmClient for Seen {
        fn name(&self) -> &str {
            "seen"
        }
        fn generate(&self, req: &LlmRequest) -> Result<String, crate::llm::LlmError> {
            self.0.lock().unwrap().push(req.clone());
            Ok("답".to_string())
        }
    }

    /// The data modes in a sub-canvas: the analysis computes on the table its input holds,
    /// and the answer node hands the model those statistics, with an overview question
    /// when it has none.
    #[test]
    fn sub_canvas_data_nodes_compute_on_their_inputs() {
        let seen = Arc::new(Seen(Default::default()));
        let mut r = runner();
        let c: Arc<dyn LlmClient> = seen.clone();
        r.clients.insert(Provider::Mock, c);
        let table = "x,y\n1,10\n2,20\n3,30\n";
        let out = run_sub(
            &r,
            vec![
                node(1, NodeMode::Template, table, &[]),
                node(2, NodeMode::DataProfile, "", &[1]),
            ],
            "",
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap();
        assert!(
            out.text
                .contains("| y | 3 | 0 | 3 | 10 | 30 | 60 | 20 | 20 |"),
            "{}",
            out.text
        );
        assert!(out.text.contains("x ↔ y: r = 1.000"), "{}", out.text);
        assert!(
            seen.0.lock().unwrap().is_empty(),
            "the analysis calls no model"
        );
        run_sub(
            &r,
            vec![
                node(1, NodeMode::Template, table, &[]),
                node(2, NodeMode::DataAnswer, "", &[1]),
            ],
            "",
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap();
        let reqs = seen.0.lock().unwrap();
        assert_eq!(reqs.len(), 1);
        let block = reqs[0]
            .context
            .iter()
            .find(|b| b.source == "data:analysis")
            .expect("statistics go to the model");
        assert!(block.text.contains("| x | 3 |"), "{}", block.text);
        assert_eq!(reqs[0].prompt, crate::run::DATA_OVERVIEW);
        assert!(
            reqs[0].system.contains("데이터 분석"),
            "the preset tells it to use them"
        );
    }

    /// I3/I7: on an English screen what goes to the model is English and names the language
    /// to answer in (presets, the data overview, the judge's defaults), the statistics are
    /// in English, and a web search request carries the language of its sources heading.
    /// They went in Korean whatever the screen.
    #[test]
    fn an_english_sub_canvas_asks_the_model_in_english() {
        let seen = Arc::new(Seen(Default::default()));
        let mut r = runner();
        r.cfg.lang = crate::i18n::Lang::En;
        let c: Arc<dyn LlmClient> = seen.clone();
        r.clients.insert(Provider::Mock, c);
        let has_korean = |s: &str| s.chars().any(|c| ('가'..='힣').contains(&c));
        let table = "x,y\n1,10\n2,20\n3,30\n";
        let nodes = vec![
            node(1, NodeMode::Template, table, &[]),
            node(2, NodeMode::DataAnswer, "", &[1]),
            node(3, NodeMode::Summarize, "", &[1]),
            node(4, NodeMode::AiSearch, "news", &[]),
        ];
        run_sub(&r, nodes, "", &AtomicBool::new(false), &|_, _| {}).unwrap();
        let reqs = seen.0.lock().unwrap().clone();
        assert_eq!(reqs.len(), 3);
        let data = reqs
            .iter()
            .find(|q| q.context.iter().any(|b| b.source == "data:analysis"))
            .unwrap();
        assert_eq!(
            data.prompt,
            crate::run::data_overview(crate::i18n::Lang::En)
        );
        assert!(
            data.prompt.ends_with("Answer in English."),
            "{}",
            data.prompt
        );
        assert!(!has_korean(&data.system), "{}", data.system);
        let stats = &data
            .context
            .iter()
            .find(|b| b.source == "data:analysis")
            .unwrap()
            .text;
        assert!(stats.starts_with("## Data analysis: "), "{stats}");
        assert!(stats.contains("| Column | Count | Blank |"), "{stats}");
        assert!(!has_korean(stats), "{stats}");
        let summary = reqs
            .iter()
            .find(|q| q.system.starts_with("Summarize the following text"))
            .expect("the summary preset in English");
        assert!(summary.system.ends_with("Answer in English."));
        let search = reqs.iter().find(|q| q.web_search).unwrap();
        assert_eq!(search.lang, crate::i18n::Lang::En);
        // A judge with no criteria of its own: the defaults and reasons in the screen's.
        seen.0.lock().unwrap().clear();
        let nodes = vec![
            node(1, NodeMode::Template, "a", &[]),
            node(2, NodeMode::Template, "b", &[]),
            node(3, NodeMode::Judge, "", &[1, 2]),
        ];
        let _ = run_sub(&r, nodes, "", &AtomicBool::new(false), &|_, _| {});
        let reqs = seen.0.lock().unwrap();
        assert_eq!(reqs.len(), 1);
        assert!(
            reqs[0].prompt.contains("accuracy, completeness, clarity")
                && reqs[0].prompt.contains("reasons in English."),
            "{}",
            reqs[0].prompt
        );
        assert!(!has_korean(&reqs[0].prompt), "{}", reqs[0].prompt);
    }

    /// X10: a memory read gives the file's memory, marked as outside, so a sending node
    /// after it does not run; a memory write is refused (nothing here is saved).
    #[test]
    fn sub_canvases_read_memory_marked_and_refuse_writes() {
        let mut r = runner();
        r.memory = file_memory(&[crate::memory::MemoryItem {
            key: "선호".into(),
            text: "짧게".into(),
            ..Default::default()
        }]);
        let out = run_sub(
            &r,
            vec![
                node(1, NodeMode::MemoryRead, "선호", &[]),
                node(2, NodeMode::Template, "{{input}}!", &[1]),
            ],
            "",
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap();
        assert_eq!(out.text, "짧게!");
        // A read of nothing goes on when the node says so, and fails otherwise.
        let mut missing = node(1, NodeMode::MemoryRead, "없는 것", &[]);
        missing.memory_optional = true;
        let out = run_sub(
            &r,
            vec![
                missing.clone(),
                node(2, NodeMode::Template, "{{input}}!", &[1]),
            ],
            "",
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap();
        assert_eq!(out.text, "(기억 없음: 없는 것)!");
        missing.memory_optional = false;
        assert!(
            run_sub(&r, vec![missing], "", &AtomicBool::new(false), &|_, _| {}).is_err(),
            "fails without the option"
        );
        let err = run_sub(
            &r,
            vec![
                node(1, NodeMode::MemoryRead, "선호", &[]),
                node(
                    2,
                    NodeMode::Http,
                    "POST https://example.org/x\n\n{{input}}",
                    &[1],
                ),
            ],
            "",
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap_err();
        assert!(err.contains("외부 글"), "{err}");
        let refused = run_sub(
            &r,
            vec![node(1, NodeMode::MemoryWrite, "x", &[])],
            "",
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap_err();
        assert!(refused.contains("기억 쓰기"), "{refused}");
    }

    /// X10: knowledge search, and an agent with only a knowledge base, run in a sub-canvas.
    #[test]
    fn sub_canvases_search_knowledge_and_run_agents() {
        let dir = crate::knowledge::tests::temp_dir("sub");
        std::fs::write(dir.join("메모.md"), "납기는 12월 말").unwrap();
        let name = format!("sub{}", std::process::id());
        let mut kb = crate::knowledge::KbConfig::new(&name);
        kb.folders = vec![dir.display().to_string()];
        crate::knowledge::build(
            &kb,
            &crate::knowledge::tests::WordEmbedder,
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap();
        let mut r = runner();
        let emb: Arc<dyn crate::knowledge::Embedder> =
            Arc::new(crate::knowledge::tests::WordEmbedder);
        r.kbs.insert(name.clone(), emb);
        let mut find = node(1, NodeMode::Knowledge, "납기", &[]);
        find.knowledge = name.clone();
        let out = run_sub(&r, vec![find], "", &AtomicBool::new(false), &|_, _| {}).unwrap();
        assert!(out.text.starts_with("[1] 메모.md"), "{}", out.text);
        let script: Arc<dyn LlmClient> = Arc::new(Script(std::sync::Mutex::new(
            [
                r#"{"action":"tool","server":"knowledge","tool":"search_knowledge","arguments":{"query":"납기"}}"#.to_string(),
                r#"{"action":"done","answer":"12월 말"}"#.to_string(),
            ]
            .into(),
        )));
        r.clients.insert(Provider::Mock, script);
        let mut agent = node(1, NodeMode::Agent, "납기 언제?", &[]);
        agent.knowledge = name.clone();
        let out = run_sub(&r, vec![agent], "", &AtomicBool::new(false), &|_, _| {}).unwrap();
        assert!(
            out.text.contains("12월 말") && out.text.contains("2단계"),
            "{}",
            out.text
        );
        // I3/I7: on an English screen the knowledge answer is asked in English (it went
        // translated while the presets went in Korean), and the agent's marker is English.
        r.cfg.lang = crate::i18n::Lang::En;
        let seen = Arc::new(Seen(Default::default()));
        let c: Arc<dyn LlmClient> = seen.clone();
        r.clients.insert(Provider::Mock, c);
        let mut ask = node(1, NodeMode::KnowledgeAnswer, "납기 언제?", &[]);
        ask.knowledge = name.clone();
        run_sub(&r, vec![ask], "", &AtomicBool::new(false), &|_, _| {}).unwrap();
        let system = seen.0.lock().unwrap()[0].system.clone();
        assert_eq!(system, crate::kbapp::answer_system(crate::i18n::Lang::En));
        assert!(system.ends_with("Answer in English."), "{system}");
        let script: Arc<dyn LlmClient> = Arc::new(Script(std::sync::Mutex::new(
            [
                r#"{"action":"tool","server":"knowledge","tool":"search_knowledge","arguments":{"query":"납기"}}"#.to_string(),
                r#"{"action":"done","answer":"12월 말"}"#.to_string(),
            ]
            .into(),
        )));
        r.clients.insert(Provider::Mock, script);
        let mut agent = node(1, NodeMode::Agent, "납기 언제?", &[]);
        agent.knowledge = name.clone();
        let out = run_sub(&r, vec![agent], "", &AtomicBool::new(false), &|_, _| {}).unwrap();
        assert!(
            out.text.ends_with("12월 말\n[Agent: 2 steps]"),
            "{}",
            out.text
        );
        // With neither MCP nor a base, an agent says what it needs.
        let lone = run_sub(
            &runner(),
            vec![node(1, NodeMode::Agent, "x", &[])],
            "",
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap_err();
        assert!(lone.contains("MCP"), "{lone}");
        let _ = std::fs::remove_dir_all(dir);
        if let Some(p) = crate::knowledge::index_path(&name) {
            let _ = std::fs::remove_file(p.with_extension("vec"));
            let _ = std::fs::remove_file(p);
        }
    }

    fn node(id: usize, mode: NodeMode, prompt: &str, inputs: &[usize]) -> PromptNode {
        let mut n = PromptNode::new(id, format!("n{id}"), prompt.to_string(), true, [0.0, 0.0]);
        n.mode = mode;
        n.inputs = inputs.to_vec();
        n
    }

    fn run(nodes: Vec<PromptNode>, input: &str) -> Result<SubResult, SubError> {
        run_sub(&runner(), nodes, input, &AtomicBool::new(false), &|_, _| {})
    }

    #[test]
    fn sub_canvas_runs_in_link_order_from_the_parent_input() {
        let nodes = vec![
            node(2, NodeMode::Template, "둘째: {{1}}", &[1]),
            node(1, NodeMode::Template, "첫째: {{1}}", &[]),
            node(3, NodeMode::Normal, "요약해", &[2]),
        ];
        let seen = std::sync::Mutex::new(Vec::new());
        let out = run_sub(
            &runner(),
            nodes.clone(),
            "부모 글",
            &AtomicBool::new(false),
            &|d, n| seen.lock().unwrap().push((d, n)),
        )
        .unwrap();
        assert_eq!(out.text, crate::llm::mock_generate("요약해"));
        assert_eq!(*seen.lock().unwrap(), vec![(1, 3), (2, 3), (3, 3)]);
        let two = vec![
            node(1, NodeMode::Template, "{{1}}!", &[]),
            node(2, NodeMode::Template, "A {{1}}", &[1]),
            node(3, NodeMode::Template, "B {{1}}", &[1]),
        ];
        let out = run(two, "x").unwrap();
        assert_eq!(out.text, "## n2\nA x!\n\n## n3\nB x!");
    }

    #[test]
    fn sub_canvas_refuses_what_needs_the_window() {
        // A person is needed, or nothing would be saved.
        for mode in [
            NodeMode::SystemWrite,
            NodeMode::Approve,
            NodeMode::MemoryWrite,
        ] {
            let err = run(vec![node(1, mode, "p", &[])], "").err().unwrap();
            assert!(err.contains("실행할 수 없습니다"), "{mode:?}: {err}");
        }
        let mut off = node(1, NodeMode::Agent, "p", &[]);
        off.enabled = false;
        assert!(run(vec![off], "").err().unwrap().contains("켜진 노드"));
        let cancelled = run_sub(
            &runner(),
            vec![node(1, NodeMode::Template, "x", &[])],
            "",
            &AtomicBool::new(true),
            &|_, _| {},
        );
        assert_eq!(cancelled.err().unwrap(), "취소됨");
    }

    /// The main run's rules hold inside: a failed node skips what needs it while another
    /// end still answers, an error path fires, and a branch leaves its other arm out.
    #[test]
    fn sub_canvas_follows_the_failure_and_branch_rules() {
        let mut onerr = node(4, NodeMode::Template, "처리: {{1}}", &[2]);
        onerr.error_inputs = vec![2];
        let nodes = vec![
            node(1, NodeMode::Template, "{{1}}", &[]),
            node(2, NodeMode::Template, "{{없는입력}}", &[1]),
            node(3, NodeMode::Template, "뒤: {{1}}", &[2]),
            onerr,
            node(5, NodeMode::Template, "다른 끝: {{1}}", &[1]),
        ];
        let out = run(nodes, "x").unwrap();
        assert!(out.text.contains("## n3\n[건너뜀]"), "{}", out.text);
        assert!(out.text.contains("## n4\n처리: [오류]"), "{}", out.text);
        assert!(out.text.contains("## n5\n다른 끝: x"), "{}", out.text);
        // Every end failing fails the node.
        let all_bad = vec![node(1, NodeMode::Template, "{{없음}}", &[])];
        assert!(run(all_bad, "x").is_err());
        // Branch: only the arm taken runs and only it is the output.
        let mut yes = node(3, NodeMode::Template, "예: {{1}}", &[2]);
        yes.input_branch.insert(2, "예".to_string());
        let mut no = node(4, NodeMode::Template, "아니오: {{1}}", &[2]);
        no.input_branch.insert(2, "아니오".to_string());
        let nodes = vec![
            node(1, NodeMode::Template, "{{1}}", &[]),
            node(2, NodeMode::Branch, "예: \"좋음\"\n아니오: *", &[1]),
            yes,
            no,
        ];
        assert_eq!(run(nodes, "좋음").unwrap().text, "예: 좋음");
    }

    /// Variables from the parent run fill the sub-canvas's prompts.
    #[test]
    fn sub_canvas_fills_run_variables() {
        let mut r = runner();
        r.vars = vec![RunVar {
            name: "who".into(),
            value: "세계".into(),
        }];
        let out = run_sub(
            &r,
            vec![node(1, NodeMode::Template, "안녕 {{var.who}}", &[])],
            "",
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap();
        assert_eq!(out.text, "안녕 세계");
        let missing = run(vec![node(1, NodeMode::Template, "{{var.who}}", &[])], "");
        assert!(missing.err().unwrap().contains("실행 변수 'who'"));
    }

    /// A passing failure inside is tried again, like in the main run.
    #[test]
    fn sub_canvas_retries_a_passing_failure() {
        struct Flaky(std::sync::atomic::AtomicUsize);
        impl LlmClient for Flaky {
            fn name(&self) -> &str {
                "flaky"
            }
            fn generate(&self, _req: &LlmRequest) -> Result<String, crate::llm::LlmError> {
                if self.0.fetch_add(1, Ordering::Relaxed) == 0 {
                    Err(crate::llm::LlmError::Throttled(429, "busy".into(), 1))
                } else {
                    Ok("두 번째에 됨".into())
                }
            }
        }
        let mut r = runner();
        let flaky: Arc<dyn LlmClient> = Arc::new(Flaky(Default::default()));
        r.clients.insert(Provider::Mock, flaky);
        let out = run_sub(
            &r,
            vec![node(1, NodeMode::Normal, "p", &[])],
            "",
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap();
        assert_eq!(out.text, "두 번째에 됨");
        let mut once = node(1, NodeMode::Normal, "p", &[]);
        once.auto_retries = Some(0);
        let flaky: Arc<dyn LlmClient> = Arc::new(Flaky(Default::default()));
        r.clients.insert(Provider::Mock, flaky);
        assert!(run_sub(&r, vec![once], "", &AtomicBool::new(false), &|_, _| {}).is_err());
    }

    /// Nested sub-canvases run, but not inside themselves and not too deep.
    /// E9 (2026-11-25): a wait inside a sub-canvas adds its time to the limit.
    #[test]
    fn a_sub_canvas_gets_the_time_its_waits_take() {
        let per = Duration::from_secs(120);
        let now = chrono::Local::now();
        let mut wait = node(1, NodeMode::Wait, "10m", &[]);
        wait.timeout_secs = None;
        let mut slow = node(2, NodeMode::Normal, "a", &[1]);
        slow.timeout_secs = Some(600);
        let quick = node(3, NodeMode::Normal, "b", &[2]);
        let got = time_limit(&[wait, slow, quick], per, now).as_secs();
        assert_eq!(
            got,
            600 + 120 + 600 + 120,
            "wait + its limit, own limit, parent's"
        );
        assert_eq!(time_limit(&[], per, now), per);
    }

    #[test]
    fn nested_sub_canvases_are_bounded() {
        let dir = std::env::temp_dir().join(format!("symphony-nest-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let inner = dir.join("inner.json");
        let doc = crate::store::StoredDoc {
            nodes: vec![node(1, NodeMode::Template, "안쪽: {{1}}", &[])],
            next_id: 2,
            ..Default::default()
        };
        std::fs::write(&inner, doc.to_json().unwrap()).unwrap();
        let outer = vec![node(
            1,
            NodeMode::SubCanvas,
            &inner.display().to_string(),
            &[],
        )];
        assert_eq!(run(outer.clone(), "값").unwrap().text, "안쪽: 값");
        let me = dir.join("me.json");
        let selfish = crate::store::StoredDoc {
            nodes: vec![node(1, NodeMode::SubCanvas, &me.display().to_string(), &[])],
            next_id: 2,
            ..Default::default()
        };
        std::fs::write(&me, selfish.to_json().unwrap()).unwrap();
        let mut r = runner();
        r.stack = vec![me.canonicalize().unwrap()];
        let looped = run_sub(
            &r,
            vec![node(1, NodeMode::SubCanvas, &me.display().to_string(), &[])],
            "",
            &AtomicBool::new(false),
            &|_, _| {},
        );
        assert!(looped.err().unwrap().contains("자기 자신"));
        let mut deep = runner();
        deep.stack = vec![PathBuf::from("a"), PathBuf::from("b"), PathBuf::from("c")];
        let too_deep = run_sub(&deep, outer, "", &AtomicBool::new(false), &|_, _| {});
        assert!(too_deep.err().unwrap().contains("단계까지만"));
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// Outside text given to the sub-canvas, or brought in by its own web node, does not
    /// reach its sending nodes (there is nobody to approve); trusting the node lets it go.
    #[test]
    fn sub_canvas_keeps_outside_text_from_sending() {
        let mut r = runner();
        r.outside = true;
        let send = || {
            let mut n = node(
                1,
                NodeMode::Http,
                "POST http://127.0.0.1:9/x\n\n{{input}}",
                &[],
            );
            n.auto_retries = Some(0);
            n
        };
        let out = run_sub(&r, vec![send()], "글", &AtomicBool::new(false), &|_, _| {});
        let e = out.err().unwrap();
        assert!(e.contains("외부 글"), "{e}");
        // Local steps still run on it.
        let out = run_sub(
            &r,
            vec![node(1, NodeMode::Template, "받음: {{1}}", &[])],
            "글",
            &AtomicBool::new(false),
            &|_, _| {},
        );
        assert_eq!(out.unwrap().text, "받음: 글");
        // Trusted: it goes out (and fails on the closed port, not on the check).
        let mut trusted = send();
        trusted.trust_inputs = true;
        let e = run_sub(&r, vec![trusted], "글", &AtomicBool::new(false), &|_, _| {})
            .err()
            .unwrap();
        assert!(!e.contains("외부 글"), "{e}");
        // The check off: as before.
        r.cfg.outside_text_gate = false;
        let e = run_sub(&r, vec![send()], "글", &AtomicBool::new(false), &|_, _| {})
            .err()
            .unwrap();
        assert!(!e.contains("외부 글"), "{e}");
    }

    /// R15: a sub-canvas that fails after a paid call still says what that call used and
    /// cost (the error was a bare text: the parent's card, run and budget saw nothing).
    #[test]
    fn a_failed_sub_canvas_keeps_what_its_calls_spent() {
        struct PaidThenFail;
        impl LlmClient for PaidThenFail {
            fn name(&self) -> &str {
                "paid-then-fail"
            }
            fn generate_full(&self, req: &LlmRequest) -> Result<LlmOutput, crate::llm::LlmError> {
                if req.prompt.contains("실패") {
                    return Err(crate::llm::LlmError::BadResponse("깨진 응답".to_string()));
                }
                Ok(LlmOutput {
                    text: "답".into(),
                    usage: Some(Usage {
                        output: 1_000_000,
                        calls: 1,
                        ..Usage::default()
                    }),
                })
            }
        }
        let client: Arc<dyn LlmClient> = Arc::new(PaidThenFail);
        let mut r = runner();
        r.clients = [(Provider::Mock, client)].into_iter().collect();
        r.default_provider = Provider::Mock;
        r.limit = 1;
        let mut paid = node(1, NodeMode::Normal, "가", &[]);
        paid.model = Some("claude-opus-5-5".into());
        let mut fails = node(2, NodeMode::Normal, "실패", &[1]);
        fails.auto_retries = Some(0);
        let e = run_sub(
            &r,
            vec![paid, fails],
            "",
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .expect_err("setup: the sub-canvas fails");
        assert!(
            e.usage.is_some_and(|u| u.output == 1_000_000),
            "the paid call's tokens were dropped: {e}"
        );
        // 1M output tokens on Opus 5.5 at $20 per million.
        assert!(
            e.cost.is_some_and(|c| (c - 20.0).abs() < 1e-6),
            "{:?}",
            e.cost
        );
        // The node's error carries them on to the parent run.
        let job = e.into_job_error();
        assert!(
            matches!(&job, JobError::SpentPriced(_, u, Some(c)) if u.output == 1_000_000 && (*c - 20.0).abs() < 1e-6),
            "{job:?}"
        );
    }
}
