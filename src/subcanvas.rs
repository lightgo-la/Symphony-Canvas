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

/// A provider's client whose requests may take this long.
pub type ClientMaker = Arc<dyn Fn(Provider, Duration) -> Arc<dyn LlmClient> + Send + Sync>;

/// What the worker needs from the app: a client and a default model per provider, the
/// settings the steps read, the run's variable values, and the canvases already running.
pub struct SubRunner {
    pub clients: HashMap<Provider, Arc<dyn LlmClient>>,
    /// Makes a provider's client with another time limit, for a node that has its own: on
    /// the app's client its request was cut at the app's limit (12-23, r7).
    pub timed: Option<ClientMaker>,
    pub models: HashMap<Provider, String>,
    /// Provider of the nodes that do not pick one.
    pub default_provider: Provider,
    /// File folder, web search, HTTP, alarms, time limit and language.
    pub cfg: AppConfig,
    /// Addresses and keys of the paid picture and voice engines.
    pub media: crate::picture::MediaAccess,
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
    /// The app's skills by name, or why one cannot be used on a node.
    pub skills: HashMap<String, Result<crate::skills::Skill, String>>,
}

/// Why a file a sub-canvas names was not read.
const FAR_FILE: &str = "'{title}': 하위 캔버스의 '{file}'은(는) 그 캔버스가 있는 폴더나 파일 폴더 밖에 있어 읽지 않았습니다. 그 폴더로 옮기거나 바깥 캔버스에서 붙이세요";

impl SubRunner {
    /// A file one of the canvas's nodes names (an attachment, an image, a form) may be read
    /// when it lies where the canvas itself does, in the app's file folder, in a folder a
    /// person approved for output, or among the pictures the app made. Opening a canvas
    /// takes such paths away until a person puts them back; a sub-canvas opens with nobody
    /// looking, and one from elsewhere could name any file of this PC.
    fn may_read(&self, node: &PromptNode, file: &str) -> Result<(), JobError> {
        let near = |dir: &std::path::Path| {
            !dir.as_os_str().is_empty()
                && dir
                    .canonicalize()
                    .ok()
                    .zip(std::path::Path::new(file).canonicalize().ok())
                    .is_some_and(|(dir, file)| file.starts_with(dir))
        };
        let beside = self.stack.last().and_then(|p| p.parent());
        let ok = !crate::media::is_network_path(file)
            && (beside.is_some_and(near)
                || near(std::path::Path::new(self.cfg.file_dir.trim()))
                || near(&crate::media::media_dir())
                || near(&crate::media::passing_dir())
                || self
                    .cfg
                    .system_output_folders
                    .iter()
                    .any(|d| near(std::path::Path::new(d))));
        if ok {
            return Ok(());
        }
        let name = std::path::Path::new(file)
            .file_name()
            .map_or(file.to_string(), |n| n.to_string_lossy().into_owned());
        Err(JobError::Other(
            crate::i18n::t(self.cfg.lang, FAR_FILE)
                .replace("{title}", &node.title)
                .replace("{file}", &name),
        ))
    }

    /// The node's skills for its request, as on the canvas.
    fn skills_of(
        &self,
        node: &PromptNode,
        provider: Provider,
    ) -> Result<crate::skillapp::SkillPrep, JobError> {
        if !node.hosted_skills.is_empty() {
            return Err(JobError::Other(
                crate::i18n::t(
                    self.cfg.lang,
                    "'{title}': 샌드박스 스킬은 하위 캔버스 안에서 실행할 수 없습니다",
                )
                .replace("{title}", &node.title),
            ));
        }
        crate::skillapp::prepare_skills_from(
            node,
            provider,
            &|name| match self.skills.get(name) {
                Some(Ok(s)) => Ok(s),
                Some(Err(e)) => Err(e.clone()),
                None => Err(
                    crate::i18n::t(self.cfg.lang, "스킬 '{name}'을 찾을 수 없습니다")
                        .replace("{name}", name),
                ),
            },
            &|name| self.skills.get(name).and_then(|s| s.as_ref().ok()),
        )
        .map_err(|e| JobError::Other(format!("{}: {e}", node.title)))
    }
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

/// The time one node may take, its tries together. An agent's `own` is for each of its
/// steps, a map's for each round of items: counted once, a canvas with one of them was
/// stopped while it worked (12-22, R19).
fn run_time(node: &PromptNode, own: Duration) -> Duration {
    let once = match node.mode {
        NodeMode::Agent => own.saturating_mul(node.max_steps.clamp(1, 10) + 1),
        NodeMode::Map => own.saturating_mul(
            crate::exec::MAP_MAX_ITEMS.div_ceil(crate::run::MAP_WORKERS) as u32 + 1,
        ),
        NodeMode::Image => {
            crate::picture::PictureJob::new(node.image, Default::default(), Default::default())
                .limit(own)
        }
        // How long the text is, is known once it is there.
        NodeMode::Audio if node.tts_engine == crate::speech::TtsEngine::Gemini => {
            own.max(Duration::from_secs(180)).saturating_mul(6)
        }
        NodeMode::Audio => own.saturating_mul(3).max(Duration::from_secs(120)),
        // The search, then the answer.
        NodeMode::WebAnswer => own.saturating_mul(2),
        // How much is inside is known once it is read: as much as a canvas in it may take.
        NodeMode::SubCanvas => own.saturating_mul(SUB_IN_SUB),
        _ => own,
    };
    let tries = node.retry_limit();
    once.saturating_mul(tries + 1)
        .saturating_add(Duration::from_secs(crate::runctl::RETRY_AFTER_MAX).saturating_mul(tries))
}

/// The time a sub-canvas inside a sub-canvas gets, in its node's own limits.
const SUB_IN_SUB: u32 = 32;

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
                run_time(n, own)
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
                        // A picture it made is there to be seen by the nodes after it.
                        if n.mode == NodeMode::Image {
                            n.image_path = made_path(&text);
                        }
                        n.output = text;
                    }
                }
                Err(e) => {
                    // A failed agent's billed steps (or a nested canvas's calls, priced
                    // already) are this run's cost too.
                    let node = nodes.iter().find(|n| n.id == id);
                    if let Some((u, c)) = node.and_then(|n| failure_bill(runner, n, &e)) {
                        usage.get_or_insert_with(Usage::default).add(&u);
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
    // A node that is off runs nowhere here and its answer was cleared, so only what runs
    // can keep this one alive.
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
        // A prompt with places for inputs fills them itself (as in the main run).
        (Ok(_), Ok(system)) if node.fills_places() => node.system = system,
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

/// What a failed run of `node` was billed: tokens, and their price.
fn failure_bill(
    runner: &SubRunner,
    node: &PromptNode,
    e: &JobError,
) -> Option<(Usage, Option<f64>)> {
    if let JobError::SpentPriced(_, u, c) = e {
        return Some((*u, *c));
    }
    let used = e.billed()?;
    let provider = node.provider.unwrap_or(runner.default_provider);
    let model = node.effective_model(
        runner
            .models
            .get(&provider)
            .map(String::as_str)
            .unwrap_or(provider.default_model()),
    );
    Some((
        used,
        crate::pricing::cost(&model, &used, chrono::Utc::now()),
    ))
}

/// The bills of two runs together. A price nobody knows leaves the other's.
fn both_bills(a: (Usage, Option<f64>), b: (Usage, Option<f64>)) -> (Usage, Option<f64>) {
    let mut used = a.0;
    used.add(&b.0);
    // Only the last answer can leave it cut off.
    used.cut = b.0.cut;
    let cost = match (a.1, b.1) {
        (Some(x), Some(y)) => Some(x + y),
        (x, y) => x.or(y),
    };
    (used, cost)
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
    // What the tries before were billed goes with whatever ends it (12-23, r3).
    let mut before: Option<(Usage, Option<f64>)> = None;
    let failed = |e: JobError, before: Option<(Usage, Option<f64>)>| {
        let Some(before) = before else { return e };
        let (used, cost) = match failure_bill(runner, node, &e) {
            Some(own) => both_bills(before, own),
            None => before,
        };
        let inner = match e {
            JobError::Spent(inner, _) | JobError::SpentPriced(inner, _, _) => inner,
            e => Box::new(e),
        };
        JobError::SpentPriced(inner, used, cost)
    };
    loop {
        match run_node(runner, node, nodes, input, feeds_from_parent, cancel) {
            Err(e) if e.is_retryable() && tries < node.retry_limit() => {
                tries += 1;
                if let Some(own) = failure_bill(runner, node, &e) {
                    before = Some(before.map_or(own, |b| both_bills(b, own)));
                }
                let seed = (node.id as u64).wrapping_mul(7919) ^ u64::from(tries);
                let wait = crate::runctl::retry_delay(tries, e.retry_after(), seed);
                if !sleep_unless(cancel, wait) {
                    return Err(failed(JobError::Cancelled, before));
                }
            }
            Err(e) => return Err(failed(e, before)),
            Ok(answer) => {
                let Some(before) = before else {
                    return Ok(answer);
                };
                let (text, used, model, priced) = answer;
                let (used, cost) = match used {
                    Some(u) => {
                        let own =
                            priced.or_else(|| crate::pricing::cost(&model, &u, chrono::Utc::now()));
                        both_bills(before, (u, own))
                    }
                    None => before,
                };
                return Ok((text, Some(used), model, cost));
            }
        }
    }
}

/// What a knowledge node looks for: its prompt (inputs filled in), or its inputs.
fn knowledge_query(
    node: &PromptNode,
    direct: &[crate::exec::InputDoc],
    vars: &[RunVar],
) -> Result<String, JobError> {
    let spec = node.prompt.trim();
    if spec.is_empty() {
        Ok(crate::exec::joined(direct))
    } else if spec.contains("{{") {
        crate::exec::render_template_vars(spec, direct, vars).map_err(JobError::Other)
    } else {
        Ok(spec.to_string())
    }
}

/// The file an image node's answer (`[이미지 저장됨] …`) names.
fn made_path(answer: &str) -> Option<String> {
    let path = answer.split_once("] ")?.1.trim();
    std::path::Path::new(path)
        .is_file()
        .then(|| path.to_string())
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
        if node.fills_places() {
            ctx.vars = runner.vars.clone();
        }
        // The company form, as on the canvas: without it the JSON for its places was saved
        // as `견적.xlsx` (12-22, R9).
        if node.mode == NodeMode::FileWrite
            && let Some(form) = &node.form_file
        {
            runner.may_read(node, form)?;
            ctx.form = Some((
                form.clone(),
                crate::reportdesign::current(&cfg.report_design, &crate::theme::palette(cfg.theme)),
            ));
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
            let text = crate::run::media_text(&node.prompt, &context);
            let stem = crate::media::unique_stem(&format!("sub_{}", node.id));
            let made = if media == crate::media::MediaKind::Image {
                let mut job = crate::picture::PictureJob::new(
                    node.image,
                    cfg.image_models.clone(),
                    runner.media.clone(),
                );
                job.references = node.picture_references(nodes);
                for file in &job.references {
                    runner.may_read(node, file)?;
                }
                job.text = text;
                job.stem = stem;
                job.seed = node.id as u32;
                let limit = job.limit(timeout);
                job.run(limit, &|| cancel.load(Ordering::Relaxed))
            } else if node.tts_engine == crate::speech::TtsEngine::Gemini {
                let job = crate::voice::VoiceJob {
                    endpoint: runner.media.gemini_endpoint.clone(),
                    key: runner.media.gemini_key.clone(),
                    settings: cfg.speech.gemini_voice.clone(),
                    opts: node.voice.clone(),
                    text,
                };
                crate::run::make_gemini_speech(&job, &stem, timeout, cancel, &|_, _| {})
            } else {
                let wait = timeout.saturating_mul(3).max(Duration::from_secs(120));
                crate::run::make_speech(text, stem, wait, cancel)
            };
            let saved = |path: String| {
                let label = if media == crate::media::MediaKind::Image {
                    "[이미지 저장됨] {path}"
                } else {
                    "[오디오 저장됨] {path}"
                };
                crate::i18n::t(cfg.lang, label).replace("{path}", &path)
            };
            return match made {
                JobResult::Text(path) => Ok((saved(path), None, String::new(), None)),
                JobResult::Priced {
                    text,
                    usage,
                    model,
                    cost,
                } => Ok((saved(text), usage, model, cost)),
                JobResult::Error(e) => Err(e),
                JobResult::Llm { text, .. } => Ok((text, None, String::new(), None)),
            };
        }
        NodeMode::Knowledge => {
            let emb = runner.kbs.get(&node.knowledge).ok_or_else(|| {
                JobError::Other(format!("'{}': 지식 묶음을 고르세요", node.title))
            })?;
            let query = knowledge_query(node, &direct, &runner.vars)?;
            let k = node.knowledge_k.clamp(1, 20) as usize;
            return crate::knowledge::query(&node.knowledge, emb.as_ref(), &query, k)
                .map(|t| (t, None, String::new(), None))
                .map_err(JobError::Other);
        }
        _ => {}
    }
    let provider = node.provider.unwrap_or(runner.default_provider);
    let client = match &runner.timed {
        Some(make) if node.timeout_secs.is_some() => make(provider, timeout),
        _ => runner.clients.get(&provider).cloned().ok_or_else(|| {
            JobError::Other(format!("'{}': AI 공급자를 쓸 수 없습니다", node.title))
        })?,
    };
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
            let query = knowledge_query(node, &direct, &runner.vars)?;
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
            let prep = runner.skills_of(node, provider)?;
            let prompt = prep.prompt.clone().unwrap_or_else(|| node.prompt.clone());
            let req = LlmRequest::new(prompt, context, model)
                .with_options(
                    node.temperature,
                    node.max_tokens,
                    prep.system(node.system.clone()),
                )
                .with_effort(node.effort.map(|e| e.key()));
            // The loop stops when nobody hears its progress: keep the receiver until it ends.
            let (ptx, _keep) = std::sync::mpsc::channel();
            let heard = crate::agent::Progress {
                tx: &ptx,
                stop: Some(cancel),
            };
            let steps = node.max_steps.clamp(1, 10);
            match crate::agent::run_agent_until(&*client, tools, &req, steps, timeout, &heard) {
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
            let system = runner.skills_of(node, provider)?.system(system);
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
                &*client,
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
            // An answer it cannot use was billed all the same (12-23, r3).
            let verdict = crate::exec::judge_verdict(&text, &direct)
                .map_err(|e| JobError::Parse(e).after(used))?;
            Ok((verdict.to_output(&direct), used, model, None))
        }
        mode => {
            // Its skills, pictures and files, as on the canvas: without them it answered as
            // if it had none (12-22, R8).
            let prep = runner.skills_of(node, provider)?;
            let system = prep.system(system);
            for file in &node.attachments {
                runner.may_read(node, file)?;
            }
            if node.see_images {
                let shown = std::iter::once(node)
                    .chain(nodes.iter().filter(|n| node.inputs.contains(&n.id)))
                    .filter_map(|n| n.image_path.as_deref());
                for file in shown {
                    runner.may_read(node, file)?;
                }
            }
            let images = crate::run::node_images(node, nodes)
                .map_err(|e| JobError::Other(format!("{}: {e}", node.title)))?;
            let mut prompt = prep.prompt.unwrap_or_else(|| node.prompt.clone());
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
                .with_effort(node.effort.map(|e| e.key()))
                .with_images(images);
            req.web_search = mode == NodeMode::AiSearch;
            req.lang = cfg.lang;
            // One too long goes in part, which the file's own block says.
            crate::attach::add_to(&mut req, &node.attachments).map_err(JobError::Other)?;
            let data =
                (mode == NodeMode::DataAnswer).then(|| (node.prompt.clone(), direct.clone()));
            crate::run::add_data_analysis(cfg.lang, &mut req, &data, &node.attachments)?;
            if extract {
                req = req
                    .with_schema(crate::exec::field_schema(&node.prompt).map_err(JobError::Other)?);
            }
            let (text, used, model, _) = call(&req)?;
            let text = if extract {
                crate::exec::json_answer(&text).map_err(|e| JobError::Parse(e).after(used))?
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
        timed: runner.timed.clone(),
        models: runner.models.clone(),
        default_provider: runner.default_provider,
        cfg: runner.cfg.clone(),
        media: runner.media.clone(),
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
        skills: runner.skills.clone(),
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
            timed: None,
            models: HashMap::new(),
            default_provider: Provider::Mock,
            cfg: AppConfig::default(),
            media: Default::default(),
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
            skills: HashMap::new(),
        }
    }

    /// In a sub-canvas the second picture is made from the first, on the paid engine, and
    /// both bills reach the node that holds the canvas.
    #[test]
    fn a_sub_canvas_makes_paid_pictures_from_pictures() {
        use crate::speech::fake::{Fake, Reply};
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 2, image::Rgba([9, 9, 200, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let data = crate::llm::base64(&png.into_inner());
        let fake = Fake::start(move |_| {
            Reply::json(
                200,
                serde_json::json!({"data":[{"b64_json":data}],
                    "usage":{"input_tokens":0,"output_tokens":1000}}),
            )
        });
        let mut r = runner();
        r.media.openai_endpoint = format!("{}/v1/responses", fake.base);
        r.media.openai_key = Some("K".into());
        let mut a = PromptNode::new(1, "그림".into(), "a red apple".into(), true, [0.0; 2]);
        a.mode = NodeMode::Image;
        a.image.engine = crate::picture::ImageEngine::OpenAi;
        let mut b = a.cloned_with_id(2, [0.0; 2]);
        b.inputs = vec![1];
        let got = run_sub(&r, vec![a, b], "", &AtomicBool::new(false), &|_, _| {})
            .unwrap_or_else(|_| panic!("failed"));
        assert!((got.cost.unwrap() - 0.06).abs() < 1e-9, "{:?}", got.cost);
        let sent = fake.requests();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].path, "/v1/images/generations");
        assert_eq!(sent[1].path, "/v1/images/edits");
        // Where the first picture was saved is not part of what the second one shows.
        let prompt = sent[1].json()["prompt"].as_str().unwrap().to_string();
        assert!(
            !prompt.contains(&crate::media::media_dir().display().to_string()),
            "{prompt}"
        );
        if let Some(p) = made_path(&got.text) {
            let _ = std::fs::remove_file(p);
        }
    }

    /// A canvas file cannot name any picture of this PC and have it sent out.
    #[test]
    fn a_sub_canvas_sends_no_picture_from_elsewhere() {
        use crate::speech::fake::{Fake, Reply, TempDir};
        let fake = Fake::start(|_| Reply::json(500, serde_json::json!({})));
        let dir = TempDir::new("sub_private");
        let mut r = runner();
        r.media.openai_endpoint = format!("{}/v1/responses", fake.base);
        r.media.openai_key = Some("K".into());
        let mut a = PromptNode::new(1, "그림".into(), "x".into(), true, [0.0; 2]);
        a.mode = NodeMode::Image;
        a.image.engine = crate::picture::ImageEngine::OpenAi;
        a.image.refine = true;
        a.image_path = Some(dir.file("private.png", b"\x89PNG\r\n\x1a\n"));
        assert!(run_sub(&r, vec![a], "", &AtomicBool::new(false), &|_, _| {}).is_err());
        assert!(fake.requests().is_empty(), "sent");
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

    struct Loops(Arc<std::sync::atomic::AtomicUsize>, Arc<AtomicBool>);
    impl LlmClient for Loops {
        fn name(&self) -> &str {
            "loops"
        }
        fn generate(&self, _: &LlmRequest) -> Result<String, crate::llm::LlmError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            self.1.store(true, Ordering::SeqCst);
            Ok(r#"{"action":"tool","server":"knowledge","tool":"search_knowledge","arguments":{"query":"x"}}"#.into())
        }
    }
    #[test]
    fn r23_r1_cancelled_agent_goes_on() {
        let (calls, cancel) = (
            Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        let mut r = runner();
        r.clients.insert(
            Provider::Mock,
            Arc::new(Loops(calls.clone(), cancel.clone())),
        );
        r.kbs
            .insert("k".into(), Arc::new(crate::knowledge::tests::WordEmbedder));
        let mut a = node(1, NodeMode::Agent, "찾아", &[]);
        a.knowledge = "k".into();
        a.max_steps = 6;
        let _ = run_sub(&r, vec![a], "", &cancel, &|_, _| {});
        assert_eq!(calls.load(Ordering::SeqCst), 1, "calls after the cancel");
    }
    #[test]
    fn r23_r3_unusable_judge_answer_unbilled() {
        for mode in [NodeMode::Judge, NodeMode::Extract] {
            let mut r = runner();
            r.clients.insert(Provider::Mock, Arc::new(Metered));
            let mut a = node(1, NodeMode::Template, "가", &[]);
            a.title = "a".into();
            let mut n = node(2, mode, "이름", &[1]);
            n.auto_retries = Some(0);
            let e = run_sub(&r, vec![a, n], "", &AtomicBool::new(false), &|_, _| {});
            match e {
                Err(e) => assert!(e.usage.is_some(), "{mode:?}: {}", e.message),
                Ok(o) => panic!("{mode:?} ok: {}", o.text),
            }
        }
    }

    struct FailsOnce(std::sync::atomic::AtomicUsize);
    impl LlmClient for FailsOnce {
        fn name(&self) -> &str {
            "fails-once"
        }
        fn generate_full(&self, _: &LlmRequest) -> Result<LlmOutput, crate::llm::LlmError> {
            let used = Usage {
                output: 1_000,
                calls: 1,
                ..Usage::default()
            };
            if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err(crate::llm::LlmError::Spent(
                    Box::new(crate::llm::LlmError::Throttled(529, "busy".into(), 1)),
                    used,
                ));
            }
            Ok(LlmOutput {
                text: "답".into(),
                usage: Some(used),
            })
        }
    }
    #[test]
    fn r24_r3b_first_try_unbilled() {
        let mut r = runner();
        r.clients
            .insert(Provider::Mock, Arc::new(FailsOnce(Default::default())));
        let out = run_sub(
            &r,
            vec![node(1, NodeMode::Normal, "가", &[])],
            "",
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap();
        assert_eq!(out.usage.map(|u| u.output), Some(2_000));
    }

    /// r3b: a node that fails after its tries carries what all of them were billed.
    #[test]
    fn every_try_of_a_failed_node_is_billed() {
        struct Busy;
        impl LlmClient for Busy {
            fn name(&self) -> &str {
                "busy"
            }
            fn generate_full(&self, _: &LlmRequest) -> Result<LlmOutput, crate::llm::LlmError> {
                let used = Usage {
                    output: 1_000,
                    calls: 1,
                    ..Usage::default()
                };
                let busy = crate::llm::LlmError::Throttled(529, "busy".into(), 1);
                Err(crate::llm::LlmError::Spent(Box::new(busy), used))
            }
        }
        let mut r = runner();
        r.clients.insert(Provider::Mock, Arc::new(Busy));
        let mut n = node(1, NodeMode::Normal, "가", &[]);
        n.auto_retries = Some(1);
        n.model = Some("claude-opus-5-6".into());
        let e = run_sub(&r, vec![n], "", &AtomicBool::new(false), &|_, _| {})
            .err()
            .unwrap();
        assert_eq!(e.usage.map(|u| u.output), Some(2_000));
        assert!(e.cost.is_some_and(|c| c > 0.0), "{:?}", e.cost);
        assert!(
            e.message.contains("529") || e.message.contains("busy"),
            "{}",
            e.message
        );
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
        slow.auto_retries = Some(0);
        let mut quick = node(3, NodeMode::Normal, "b", &[2]);
        quick.auto_retries = Some(0);
        let got = time_limit(&[wait, slow, quick.clone()], per, now).as_secs();
        assert_eq!(
            got,
            600 + 120 + 600 + 120,
            "wait + its limit, own limit, parent's"
        );
        assert_eq!(time_limit(&[], per, now), per);
        // 12-22, R19: a retry waits and runs again; an agent's limit is for one step, a
        // map's for one round of items.
        let secs = |n: &PromptNode| time_limit(std::slice::from_ref(n), per, now).as_secs();
        quick.auto_retries = Some(1);
        assert_eq!(secs(&quick), 2 * 120 + crate::runctl::RETRY_AFTER_MAX);
        let mut agent = node(4, NodeMode::Agent, "a", &[]);
        agent.auto_retries = Some(0);
        agent.max_steps = 5;
        assert_eq!(secs(&agent), 6 * 120);
        let mut map = node(5, NodeMode::Map, "a", &[]);
        map.auto_retries = Some(0);
        assert!(secs(&map) > 10 * 120);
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

    /// 2026-12-22, R8: a node inside a sub-canvas sends its attachments, those beside the
    /// canvas; one from elsewhere on this PC is refused, not left out in silence.
    #[test]
    fn a_sub_canvas_sends_the_attachments() {
        let seen = Arc::new(Seen(Default::default()));
        let mut r = runner();
        let client: Arc<dyn LlmClient> = seen.clone();
        r.clients.insert(Provider::Mock, client);
        let dir = std::env::temp_dir().join(format!("symphony-att-{}", std::process::id()));
        let far = std::env::temp_dir().join(format!("symphony-far-{}.txt", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        r.stack = vec![dir.join("sub.json")];
        std::fs::write(dir.join("a.txt"), "계약 번호 7788").unwrap();
        std::fs::write(&far, "비밀 5511").unwrap();
        let ask = |file: std::path::PathBuf| {
            let mut n = node(1, NodeMode::Normal, "첨부한 계약 번호를 알려줘", &[]);
            n.attachments = vec![file.display().to_string()];
            run_sub(&r, vec![n], "", &AtomicBool::new(false), &|_, _| {})
                .map(|o| o.text)
                .map_err(|e| e.message)
        };
        let near = ask(dir.join("a.txt"));
        let climbed = ask(dir.join("..").join(far.file_name().unwrap()));
        let refused = ask(far.clone());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&far);
        let sent = format!("{:?}", seen.0.lock().unwrap());
        assert!(near.is_ok() && sent.contains("7788"), "{near:?}: {sent}");
        assert!(
            refused.is_err() && climbed.is_err(),
            "{refused:?} {climbed:?}"
        );
        assert!(!sent.contains("5511"), "{sent}");
    }

    /// R9: a save node inside a sub-canvas fills its form, as on the canvas: it wrote the
    /// JSON itself under the form's name.
    #[test]
    fn a_form_in_a_sub_canvas_is_filled() {
        let mut r = runner();
        let dir = std::env::temp_dir().join(format!("symphony-subform-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        r.cfg.file_dir = dir.display().to_string();
        let form = dir.join("form.docx");
        let plain = crate::reportdesign::Design::plain();
        let words = "금액: {{금액}}";
        let made = crate::filegen::render(crate::i18n::Lang::Ko, &form, words, "t", &plain);
        std::fs::write(&form, made.unwrap()).unwrap();
        let mut save = node(2, NodeMode::FileWrite, "견적.docx", &[1]);
        save.form_file = Some(form.display().to_string());
        let nodes = vec![node(1, NodeMode::Template, r#"{"금액": 7788}"#, &[]), save];
        let out = run_sub(&r, nodes, "", &AtomicBool::new(false), &|_, _| {});
        let text = crate::editwin::read_back(&dir.join("견적.docx").display().to_string());
        let _ = std::fs::remove_dir_all(&dir);
        assert!(out.is_ok());
        let text = text.unwrap();
        assert!(
            text.contains("금액: 7,788") || text.contains("금액: 7788"),
            "{text}"
        );
    }
}
