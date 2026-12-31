//! Sub-canvas: another saved canvas run as one node.
//!
//! The parent node's input goes to the sub-canvas's first nodes as reference data; the
//! nodes run in link order under the main run's rules — the same `PromptNode` checks for
//! failed inputs, error paths and branches, the same local steps (`run::run_local`),
//! automatic retries, fallback chains, a judge's rounds — and the output is the last
//! node's (several end nodes come back under their titles). A node starts as soon as its
//! inputs ended (`sched::Sched`), a few at a time, within the limits the whole run shares
//! (`flow::Seat`: calls at once, its budget, resting providers); a canvas saved in
//! sequential mode runs one at a time. Agents (with the app's connected MCP servers and
//! approved skills), images, audio, knowledge search and memory reads run here too. What
//! needs a person (approvals, system output, uploads of recordings) or would be lost
//! (memory writes) is refused before anything starts, so a sub-canvas never does more than
//! it shows. Sub-canvases nest up to `MAX_DEPTH` deep and may not run themselves.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::flow::Place;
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
#[derive(Clone)]
pub struct SubRunner {
    pub clients: HashMap<Provider, Arc<dyn LlmClient>>,
    /// Makes a provider's client with another time limit, for a node that has its own: on
    /// the app's client its request was cut at the app's limit (12-23, r7).
    pub timed: Option<ClientMaker>,
    /// `timed` for an agent that keeps a message thread with Claude.
    pub threads: Option<ClientMaker>,
    /// Providers that can be called (a key is there, or none is needed): a fallback goes to
    /// no other.
    pub ready: HashSet<Provider>,
    pub models: HashMap<Provider, String>,
    /// Provider of the nodes that do not pick one.
    pub default_provider: Provider,
    /// File folder, web search, HTTP, alarms, time limit and language.
    pub cfg: AppConfig,
    /// Addresses and keys of the paid picture and voice engines.
    pub media: crate::picture::MediaAccess,
    /// Who helps with a video an AI cannot watch.
    pub film: crate::videowatch::Help,
    /// Run variable values (`{{var.name}}`).
    pub vars: Vec<RunVar>,
    /// Canvas files being run, outermost first.
    pub stack: Vec<PathBuf>,
    /// What the canvas is given holds text from outside (the web, HTTP, an agent): its
    /// sending and code nodes do not run with it, as nobody is there to approve.
    pub outside: bool,
    /// An AI wrote some of what the canvas is given: the files made of it say so.
    pub ai: bool,
    /// The file is of a canvas nobody here trusts yet: what acts in it does not run.
    pub untrusted: bool,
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
    /// Those of them the person is asked about first.
    pub ask: crate::agent::AskFirst,
    /// The sub-canvas file's memory (read only; marked as outside, the file cannot vouch).
    pub memory: Vec<crate::memory::MemoryItem>,
    /// The app's skills by name, or why one cannot be used on a node.
    pub skills: HashMap<String, Result<crate::skills::Skill, String>>,
    /// The approved skills an agent may turn on.
    pub offered: Vec<crate::skills::Skill>,
    /// Its place in the counts of the run: calls at once, what was spent, resting providers.
    pub seat: Arc<crate::flow::Seat>,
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
        if node.in_sandbox() {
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
pub const OUTSIDE_REFUSED: &str = "외부 글(웹·HTTP·에이전트)이 섞인 입력이라 하위 캔버스의 이 노드를 실행하지 않았습니다. 이 노드를 바깥 캔버스로 옮겨 승인을 거치게 하세요. 바깥에서 들어온 글이면 바깥 하위 캔버스 노드의 '외부 글이 와도 실행'을 켜도 됩니다";

/// Why a node that acts did not run: opened by itself, its canvas would have asked first.
pub const UNTRUSTED_REFUSED: &str = "아직 믿지 않은 캔버스 파일이라 이 노드를 실행하지 않았습니다. 그 파일을 열어 내용을 확인하고, 메뉴 → 실행의 '이 캔버스 믿기'를 누른 뒤 저장하세요";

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

/// One node's answer.
#[derive(Default)]
struct Answer {
    text: String,
    usage: Option<Usage>,
    model: String,
    /// Set when the answer was priced already (a nested sub-canvas prices its calls one by
    /// one; priced again at its last model, an Opus call before a local one cost nothing).
    cost: Option<f64>,
    /// An agent whose tools may have changed something (`agent::AgentResult::acted`).
    acted: bool,
    /// It stands on pages of the web its AI had searched (`autoweb`).
    searched: bool,
}

/// What a node is given when it starts, read off the canvas by the loop that runs it: its
/// thread needs nothing of the canvas while others end.
#[derive(Clone)]
struct Given {
    /// Direct inputs, the parent's input first when the node starts the sub-canvas.
    direct: Vec<crate::exec::InputDoc>,
    context: Vec<ContextBlock>,
    /// What a judge's candidates were asked and given.
    grounds: Vec<ContextBlock>,
    /// The pictures it looks at, or why there are none to look at.
    pictures: Result<Vec<String>, String>,
    /// The pictures an image node works from.
    references: Vec<String>,
    /// Text from outside is somewhere above it.
    outside: bool,
    /// So is an AI's.
    ai: bool,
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

/// A node's own time limit, else `usual`.
fn own_limit(node: &PromptNode, usual: Duration) -> Duration {
    node.timeout_secs
        .map(|s| Duration::from_secs(u64::from(s).clamp(10, crate::run::NODE_TIMEOUT_MAX)))
        .unwrap_or_else(|| node.usual_time(usual))
}

/// `own` doubled for each of the `times` tries before that ran out of time, as on the canvas:
/// tried again with the same limit, a long answer was cut at the same place and paid again.
fn stretched(own: Duration, times: u32) -> Duration {
    own.saturating_mul(1 << times.min(3))
        .min(Duration::from_secs(crate::run::NODE_TIMEOUT_MAX).max(own))
}

/// The time one node may take, its tries and fallbacks together. An agent's `own` is for
/// each of its steps, a map's for each round of items: counted once, a canvas with one of
/// them was stopped while it worked (12-22, R19).
fn run_time(node: &PromptNode, own: Duration) -> Duration {
    use crate::modes::Work;
    let tries = node.retry_limit();
    let one_try = |own: Duration| match node.mode.traits().work {
        Work::ModelSteps => own.saturating_mul(node.max_steps.clamp(1, 10) + 1),
        Work::ModelPerItem => own.saturating_mul(
            crate::exec::MAP_MAX_ITEMS.div_ceil(crate::run::MAP_WORKERS) as u32 + 1,
        ),
        // The search, then the answer, asked twice when the first is lost to thinking.
        Work::LookUpModel => own.saturating_mul(3),
        Work::Model => own.saturating_mul(2),
        // How much is inside is known once it is read: as much as a canvas in it may take.
        Work::Canvas => own.saturating_mul(SUB_IN_SUB),
        Work::Engine if node.mode == NodeMode::Image => {
            crate::picture::PictureJob::new(node.image, Default::default(), Default::default())
                .limit(own)
        }
        // How long the text is, is known once it is there.
        Work::Engine
            if matches!(
                node.tts_engine,
                crate::speech::TtsEngine::Gemini | crate::speech::TtsEngine::ElevenLabs
            ) =>
        {
            crate::voice::piece_time(node.tts_engine, own).saturating_mul(6)
        }
        Work::Engine => own.saturating_mul(3).max(Duration::from_secs(120)),
        Work::Here
        | Work::Clock
        | Work::Request
        | Work::LookUp
        | Work::Process
        | Work::Person
        | Work::Nobody => own,
    };
    let calls = node.mode.calls_provider() && node.mode != NodeMode::SubCanvas;
    // A rate limit gets tries on top, each a refusal that came at once and a wait.
    let waits = tries
        + if calls {
            crate::run::THROTTLE_EXTRA_TRIES
        } else {
            0
        };
    let all = (0..=tries)
        .map(|n| one_try(stretched(own, n)))
        .fold(Duration::ZERO, |sum, d| sum.saturating_add(d))
        .saturating_add(Duration::from_secs(crate::runctl::RETRY_AFTER_MAX).saturating_mul(waits));
    let ways = if calls {
        node.fallbacks.len() as u32 + 1
    } else {
        1
    };
    all.saturating_mul(ways)
}

/// The time a sub-canvas inside a sub-canvas gets, in its node's own limits.
const SUB_IN_SUB: u32 = 32;

/// The time a whole sub-canvas gets: each node's own limit (the parent's when it has
/// none), a wait node's wait on top, and the rounds a judge may ask for. "The parent's
/// limit times the nodes" gave a canvas with a 10-minute wait 6 minutes, and it timed out
/// every time.
pub(crate) fn time_limit(
    nodes: &[PromptNode],
    per_node: Duration,
    now: chrono::DateTime<chrono::Local>,
) -> Duration {
    let of = |n: &PromptNode| {
        let own = own_limit(n, per_node);
        if n.mode == NodeMode::Wait {
            crate::exec::wait_duration(&n.prompt, now).map_or(own, |w| w + own)
        } else {
            run_time(n, own)
        }
    };
    let total = nodes
        .iter()
        .filter(|n| n.enabled)
        .map(|n| {
            let rounds = if sends_back(n) { n.retries } else { 0 };
            let round = nodes
                .iter()
                .filter(|src| n.inputs.contains(&src.id) && src.mode.takes_feedback())
                .map(of)
                .fold(of(n), |sum, d| sum.saturating_add(d));
            of(n).saturating_add(round.saturating_mul(rounds))
        })
        .fold(Duration::ZERO, |sum, d| sum.saturating_add(d));
    total.max(per_node)
}

/// A judge that sends its inputs back when they score below its pass mark.
fn sends_back(node: &PromptNode) -> bool {
    node.mode == NodeMode::Judge && node.pass_score > 0.0 && node.retries > 0
}

/// Why `node` cannot run in a sub-canvas, if it cannot.
fn refusal(node: &PromptNode, lang: crate::i18n::Lang) -> Option<String> {
    let title = &node.title;
    if node.mode == NodeMode::Transcribe {
        // It needs this PC's speech keys and an upload a person approved for this canvas.
        return Some(format!(
            "'{title}': 음성 → 텍스트 노드는 하위 캔버스 안에서 실행할 수 없습니다"
        ));
    }
    if !node.mode.traits().nested {
        return Some(format!(
            "하위 캔버스의 '{title}' 노드는 {} 모드라 여기서 실행할 수 없습니다 (승인·시스템 출력은 사람이 필요하고, 기억 쓰기는 저장되지 않습니다)",
            crate::blueprint::mode_name(node.mode)
        ));
    }
    if node.mode == NodeMode::Audio && node.tts_engine == crate::speech::TtsEngine::Gnani {
        return Some(format!(
            "'{title}': Gnani 음성은 하위 캔버스 안에서 쓸 수 없습니다 — Windows 음성으로 바꾸세요"
        ));
    }
    if node.in_sandbox() {
        return Some(
            crate::i18n::t(
                lang,
                "'{title}': 샌드박스 스킬은 하위 캔버스 안에서 실행할 수 없습니다",
            )
            .replace("{title}", title),
        );
    }
    None
}

/// What a sub-canvas's answer depends on: what a recorded run compares.
#[derive(Default)]
pub(crate) struct Contents {
    /// Its file and those of the canvases inside it, by their content (as a hash). The
    /// window waits for this: a big one, or one only in the cloud, goes by its size and
    /// time, and so does one that is not there.
    pub files: Vec<String>,
    /// The skills its nodes name.
    pub skills: HashSet<String>,
    /// An agent is among them, which may turn on others.
    pub agent: bool,
}

pub(crate) fn contents(spec: &str, vars: &[RunVar]) -> Contents {
    fn add(spec: &str, vars: &[RunVar], depth: usize, out: &mut Contents) {
        let path = crate::runctl::fill_vars(spec, vars).unwrap_or_else(|_| spec.to_string());
        let path = crate::store::canvas_path(&path);
        let Some(text) = crate::ahead::read_at_once(&path) else {
            let stamp = crate::runctl::FileStamp::of(&path);
            return out.files.push(stamp.key());
        };
        let doc = crate::store::StoredDoc::from_json(&text).ok();
        out.files.push(crate::runctl::fingerprint(&text.into()));
        let Some(doc) = doc else {
            return;
        };
        let vars = crate::runctl::merged_vars(&doc.vars, vars);
        for n in doc.nodes.iter().filter(|n| takes_part(n)) {
            out.skills.extend(n.skills.iter().cloned());
            out.agent |= n.mode == NodeMode::Agent;
            // Enough to tell a change: a wide tree of canvases is not read to its end.
            if n.mode == NodeMode::SubCanvas && depth < MAX_DEPTH && out.files.len() < 100 {
                add(&n.prompt, &vars, depth + 1, out);
            }
        }
    }
    let mut out = Contents::default();
    add(spec, vars, 1, &mut out);
    out
}

/// As on the canvas: a card that is off or has nothing to run is left out.
pub(crate) fn takes_part(node: &PromptNode) -> bool {
    node.enabled && !node.lacks_prompt()
}

/// Why the canvas cannot run here, looked for in it and in the canvases it runs before
/// anything starts. Found at the node's turn, the calls before it were paid for and the
/// messages before it were sent (12-24, C2).
fn refused(
    nodes: &[PromptNode],
    vars: &[RunVar],
    lang: crate::i18n::Lang,
    depth: usize,
) -> Option<String> {
    let on = || nodes.iter().filter(|n| takes_part(n));
    if let Some(why) = on().find_map(|n| refusal(n, lang)) {
        return Some(why);
    }
    if depth >= MAX_DEPTH {
        return None;
    }
    on().filter(|n| n.mode == NodeMode::SubCanvas)
        .find_map(|n| {
            let spec = crate::runctl::fill_vars(&n.prompt, vars).ok()?;
            let path = crate::store::canvas_path(&spec);
            // One that cannot be read says so at its turn: a branch may never lead to it.
            let text = std::fs::read_to_string(path).ok()?;
            let doc = crate::store::StoredDoc::from_json(&text).ok()?;
            let vars = crate::runctl::merged_vars(&doc.vars, vars);
            refused(&doc.nodes, &vars, lang, depth + 1)
        })
}

/// Runs a canvas's nodes and gives back what its last ones answered.
pub fn run_sub(
    runner: &SubRunner,
    mut nodes: Vec<PromptNode>,
    input: &str,
    cancel: &AtomicBool,
    progress: &dyn Fn(usize, usize),
) -> Result<SubResult, SubError> {
    for n in &mut nodes {
        if let Some(now) = runner.kb_names.get(&n.knowledge) {
            n.knowledge = now.clone();
        }
    }
    let ids: Vec<usize> = nodes
        .iter()
        .filter(|n| takes_part(n))
        .map(|n| n.id)
        .collect();
    if ids.is_empty() {
        return Err("하위 캔버스에 켜진 노드가 없습니다".into());
    }
    let depth = runner.stack.len();
    if let Some(why) = refused(&nodes, &runner.vars, runner.cfg.lang, depth) {
        return Err(why.into());
    }
    for n in &mut nodes {
        n.output.clear();
        n.feedback = None;
        n.branch_skipped = false;
        n.branch_taken = None;
    }
    // Said once, by the outermost canvas: with nothing that goes out, the run's canvas keeps
    // no place for it.
    if depth <= 1 {
        let goes_out = |n: &PromptNode| n.mode == NodeMode::SubCanvas || load(runner, n).1 > 0;
        let quiet = !nodes.iter().any(|n| takes_part(n) && goes_out(n));
        runner.seat.quiet(quiet);
    }
    let mut run = Run::new(runner, nodes, ids, input);
    let ran = std::thread::scope(|s| run.go(s, cancel, progress));
    runner.seat.wait_for(run.key, HashSet::new());
    ran?;
    run.result()
}

/// A judge's rounds so far.
#[derive(Default)]
struct Rounds {
    done: u32,
    /// Its candidates, in the order of the numbers it knows them by.
    candidates: Vec<usize>,
    /// The candidates that run again before it does.
    waits: HashSet<usize>,
    /// One of them gave a new answer in this round.
    better: bool,
}

/// A sub-canvas on its way. One loop keeps the canvas: it starts nodes on threads of their
/// own as soon as their inputs ended (the scheduler says which), takes in what they answer,
/// and starts what that frees. In waves, one picture that waits 46 seconds for its turn held
/// back everything after its neighbours (12-24, C3).
struct Run<'env> {
    runner: &'env SubRunner,
    input: &'env str,
    nodes: Vec<PromptNode>,
    ids: Vec<usize>,
    order: Vec<usize>,
    sched: crate::sched::Sched,
    failed: Vec<usize>,
    usage: Option<Usage>,
    cost: Option<f64>,
    last_model: String,
    /// The nodes on a thread now. True: one that stands in a line of its own.
    at_work: HashMap<usize, bool>,
    /// What it waits under for a place (`flow::Seat::wait_for`).
    key: u64,
    judges: HashMap<usize, Rounds>,
    /// Nodes a judge sent back, and judges whose nodes answered: to run again.
    again: VecDeque<usize>,
    /// Of those, the ones started.
    redone: HashSet<usize>,
    /// The step of its fallback chain a judge sent a node to.
    steps: HashMap<usize, usize>,
    /// Agents whose tools may have changed something.
    acted: HashSet<usize>,
}

/// What a node's thread says at its end: what came of it, and what it was billed.
type Ended = (usize, Result<Answer, JobError>, Option<Bill>);
type Sender = std::sync::mpsc::Sender<Ended>;

impl<'env> Run<'env> {
    fn new(
        runner: &'env SubRunner,
        nodes: Vec<PromptNode>,
        ids: Vec<usize>,
        input: &'env str,
    ) -> Self {
        let order = crate::node::topo_order(&nodes, &ids);
        let waits_for = waits(&nodes, &order);
        let mut sched =
            crate::sched::Sched::new(&order, |id| waits_for.get(&id).cloned().unwrap_or_default());
        if runner.one_per_group {
            sched = sched.one_per_group();
        }
        Run {
            runner,
            input,
            nodes,
            ids,
            order,
            sched,
            failed: Vec::new(),
            usage: None,
            cost: None,
            last_model: String::new(),
            at_work: HashMap::new(),
            key: runner.seat.key(),
            judges: HashMap::new(),
            again: VecDeque::new(),
            redone: HashSet::new(),
            steps: HashMap::new(),
            acted: HashSet::new(),
        }
    }

    fn node(&self, id: usize) -> Option<&PromptNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// An error with what the calls spent: every way out after a call keeps it (a cancel or
    /// a time-out too, as the calls before it were billed).
    fn stop(&self, message: impl Into<String>) -> SubError {
        SubError {
            message: message.into(),
            usage: self.usage,
            cost: self.cost,
        }
    }

    fn go<'s>(
        &mut self,
        s: &'s std::thread::Scope<'s, 'env>,
        cancel: &'env AtomicBool,
        progress: &dyn Fn(usize, usize),
    ) -> Result<(), SubError> {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut begun = 0;
        loop {
            let stopped = cancel.load(Ordering::Relaxed);
            // One that ends without a thread (left out, a memory read) frees others at once.
            while !stopped && let Some((id, again, place)) = self.next() {
                if again {
                    self.redone.insert(id);
                } else {
                    self.sched.start(id);
                    begun += 1;
                    progress(begun, self.order.len());
                }
                if !self.begin(s, id, place, &tx, cancel) {
                    self.settle(id);
                }
            }
            if self.at_work.is_empty() {
                if stopped {
                    return Err(self.stop(CANCELLED));
                }
                if self.sched.done() {
                    return Ok(());
                }
                if self.again.is_empty() && self.sched.ready().is_empty() {
                    return Err(self.stop("하위 캔버스의 연결이 서로를 기다립니다 (순환)"));
                }
            }
            // Looked up now and then for a stop, or for room others made.
            let since = Instant::now();
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok((id, got, bill)) => self.ended(id, got, bill),
                Err(_) if self.at_work.is_empty() => self.runner.seat.stall(since.elapsed()),
                Err(_) => {}
            }
        }
    }

    /// The node to start next, if one may, whether it runs again, and the place of its calls.
    fn next(&mut self) -> Option<(usize, bool, Place)> {
        let runner = self.runner;
        let at_work = |apart| self.at_work.values().filter(|w| **w == apart).count();
        let room = at_work(false) < runner.limit;
        // As many in line as may run at once: each has a thread.
        let line = at_work(true) < crate::flow::total_cap(&runner.cfg);
        // One at a time is one, in line or not: pictures of the free service ran beside.
        let alone = runner.limit > 1 || self.at_work.is_empty();
        // The kinds of call that have to wait: the canvas leaves a place to them.
        let mut waits: HashSet<crate::flow::Kind> = HashSet::new();
        let mut place = None;
        let mut may = |node: &PromptNode| {
            if !alone || !(if stands_apart(node) { line } else { room }) {
                return false;
            }
            let step = self.steps.get(&node.id).copied().unwrap_or(0);
            let (kind, calls) = load(runner, &on_step(node, step));
            place = runner.seat.claim(&runner.cfg, kind, calls);
            if place.is_none() {
                waits.insert(kind);
            }
            place.is_some()
        };
        // With separate groups side by side, one of those that run again at a time.
        let one = !self.runner.one_per_group || self.redone.is_empty();
        let again = self.again.iter().position(|id| {
            one && !self.at_work.contains_key(id) && self.node(*id).is_some_and(&mut may)
        });
        let first = match again {
            Some(_) => None,
            None => self
                .sched
                .ready()
                .into_iter()
                .find(|id| self.node(*id).is_some_and(&mut may)),
        };
        runner.seat.wait_for(self.key, waits);
        let place = place?;
        match again {
            Some(at) => self.again.remove(at).map(|id| (id, true, place)),
            None => first.map(|id| (id, false, place)),
        }
    }

    /// Starts node `id` on a thread, which has the place of its calls. False: it ended here
    /// (its output says why).
    fn begin<'s>(
        &mut self,
        s: &'s std::thread::Scope<'s, 'env>,
        id: usize,
        mut place: Place,
        tx: &Sender,
        cancel: &'env AtomicBool,
    ) -> bool {
        let runner = self.runner;
        let ready = prepare(runner, &mut self.nodes, id, &self.ids, &mut self.failed);
        let Some((node, feeds)) = ready else {
            return false;
        };
        let spends =
            (node.mode.calls_provider() && node.mode != NodeMode::SubCanvas) || node.bills_media();
        if spends && let Some(why) = runner.seat.over(&runner.cfg) {
            // Sent back by a judge, it keeps the answer it had (and the judge its verdict).
            if !self.redone.contains(&id) {
                set_output(&mut self.nodes, id, why);
                self.failed.push(id);
            }
            return false;
        }
        if sends_back(&node) {
            self.judges.entry(id).or_default().candidates =
                crate::node::direct_input_ids(&node, &self.nodes);
        }
        let given = self.given(&node, feeds);
        self.at_work.insert(id, stands_apart(&node));
        let step = self.steps.get(&id).copied().unwrap_or(0);
        let tx = tx.clone();
        let refused = tx.clone();
        let started = crate::aside::spawn_in(s, move || {
            let work = std::panic::AssertUnwindSafe(|| {
                run_through(runner, &node, &given, step, &mut place, cancel)
            });
            let got = std::panic::catch_unwind(work)
                .unwrap_or_else(|_| Err(JobError::Other("노드 실행이 멈췄습니다".to_string())));
            let bill = match &got {
                Ok(answer) => bill_of(answer),
                Err(e) => failure_bill(runner, &node, e),
            };
            // A canvas inside paid for its calls one by one.
            if let Some((used, cost)) = &bill
                && node.mode != NodeMode::SubCanvas
            {
                runner.seat.pay(used, *cost);
            }
            // Paid for, then given back, then told: another that takes the place sees what is
            // left to spend, and the loop looks for room as soon as it hears.
            drop(place);
            let _ = tx.send((id, got, bill));
        });
        if started.is_none() {
            let why = JobError::Other("노드 실행이 멈췄습니다".to_string());
            let _ = refused.send((id, Err(why), None));
        }
        true
    }

    fn given(&self, node: &PromptNode, feeds: bool) -> Given {
        let mut direct = crate::node::direct_inputs(node, &self.nodes);
        let mut context = Vec::new();
        if feeds && !self.input.trim().is_empty() {
            let input = self.input.to_string();
            context.push(ContextBlock::new("parent:input", input.clone()));
            direct.insert(
                0,
                crate::exec::InputDoc {
                    title: "input".to_string(),
                    text: input,
                },
            );
        }
        context.extend(crate::node::ancestor_context(node, &self.nodes));
        context.extend(node.context.iter().cloned());
        crate::run::push_feedback(node, &mut context);
        let grounds = if node.mode == NodeMode::Judge {
            // A node with nothing before it was given what the canvas was given.
            let fed = |n: &PromptNode| {
                (n.inputs.is_empty() && !self.input.trim().is_empty())
                    .then(|| self.input.to_string())
            };
            let lang = self.runner.cfg.lang;
            crate::checked::grounds(node, &self.nodes, &self.runner.vars, lang, &fed)
        } else {
            Vec::new()
        };
        Given {
            direct,
            context,
            grounds,
            pictures: crate::run::image_paths(node, &self.nodes),
            references: node.picture_references(&self.nodes),
            outside: self.runner.outside
                || crate::runctl::outside_source(&self.nodes, node.id).is_some(),
            ai: self.runner.ai || {
                let asks = |n: &PromptNode| n.provider.unwrap_or(self.runner.default_provider);
                let of = |id: &usize| crate::run::ai_wrote_in(&self.nodes, *id, &asks);
                node.inputs.iter().any(of)
            },
        }
    }

    /// Takes in what node `id` answered.
    fn ended(&mut self, id: usize, got: Result<Answer, JobError>, bill: Option<Bill>) {
        self.at_work.remove(&id);
        // A failed agent's billed steps (or a nested canvas's calls, priced already) are this
        // run's cost too.
        if let Some((used, cost)) = bill {
            self.usage.get_or_insert_with(Usage::default).add(&used);
            if let Some(c) = cost {
                *self.cost.get_or_insert(0.0) += c;
            }
        }
        let Some(node) = self.node(id).cloned() else {
            return;
        };
        match got {
            Ok(answer) => {
                if !answer.model.is_empty() {
                    self.last_model = answer.model;
                }
                if answer.acted {
                    self.acted.insert(id);
                }
                self.put(id, answer.text);
                // A step after it that runs code or sends it out looks at this.
                if node.mode.calls_provider()
                    && let Some(n) = self.nodes.iter_mut().find(|n| n.id == id)
                {
                    n.outside_output = answer.searched;
                }
                if let Some(rounds) = self.judging(id) {
                    rounds.better = true;
                }
                // Its verdict sends its inputs back: it is not done yet.
                if self.send_back(id) {
                    self.redone.remove(&id);
                    return;
                }
                let stopped = self
                    .node(id)
                    .and_then(|n| crate::checked::stopped_here(self.runner.cfg.lang, n));
                if let Some(text) = stopped {
                    set_output(&mut self.nodes, id, text);
                    self.failed.push(id);
                }
            }
            Err(e) => {
                // Sent back by a judge, it keeps the answer it had.
                if !self.redone.contains(&id) || node.mode == NodeMode::Judge {
                    let text = format!("[오류] {}", e.display(self.runner.cfg.lang));
                    set_output(&mut self.nodes, id, text);
                    self.failed.push(id);
                }
            }
        }
        self.settle(id);
    }

    /// Node `id` has ended this turn: the nodes after it may start, or the judge that waits
    /// for it runs again.
    fn settle(&mut self, id: usize) {
        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
            n.feedback = None;
        }
        self.redone.remove(&id);
        let judge = self
            .judges
            .iter()
            .find(|(_, r)| r.waits.contains(&id))
            .map(|(judge, _)| *judge);
        let Some(judge) = judge else {
            self.sched.finish(id);
            return;
        };
        let Some(rounds) = self.judges.get_mut(&judge) else {
            return;
        };
        rounds.waits.remove(&id);
        if !rounds.waits.is_empty() {
            return;
        }
        if std::mem::take(&mut rounds.better) {
            self.again.push_back(judge);
        } else {
            // Nothing new to judge: its last verdict stands.
            self.sched.finish(judge);
        }
    }

    /// The judge whose round node `id` runs again for.
    fn judging(&mut self, id: usize) -> Option<&mut Rounds> {
        self.judges.values_mut().find(|r| r.waits.contains(&id))
    }

    fn put(&mut self, id: usize, text: String) {
        let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) else {
            return;
        };
        if n.mode == NodeMode::Branch {
            let rules = crate::runctl::fill_vars(&n.prompt, &self.runner.vars)
                .unwrap_or_else(|_| n.prompt.clone());
            n.branch_taken = crate::exec::choose_branch(&rules, &text).ok();
        }
        // Whose the text in the file was says nothing of this one's.
        if n.mode.calls_provider() {
            n.made_by = None;
        }
        // A picture it made is there to be seen by the nodes after it.
        if n.mode == NodeMode::Image {
            n.image_path = made_path(&text);
        }
        n.output = text;
    }

    /// Judge `id` answered: below its pass mark with rounds left, the inputs its words can
    /// improve run again, and then it does (the main run's rule, `App::judge_retry`; a
    /// sub-canvas only took the verdict, 12-24, C1). False: the verdict stands.
    fn send_back(&mut self, id: usize) -> bool {
        let Some(judge) = self.node(id).filter(|n| sends_back(n)).cloned() else {
            return false;
        };
        let Some(rounds) = self.judges.get(&id) else {
            return false;
        };
        let score = crate::exec::output_score(&judge.output);
        let low = score.is_some_and(|s| s < f64::from(judge.pass_score));
        let runner = self.runner;
        if !low || rounds.done >= judge.retries || runner.seat.over(&runner.cfg).is_some() {
            return false;
        }
        let mut waits = HashSet::new();
        for (i, src) in rounds.candidates.clone().into_iter().enumerate() {
            let acted = self.acted.contains(&src);
            let from = self.steps.get(&src).copied().unwrap_or(0);
            let Some(node) = self.nodes.iter_mut().find(|n| n.id == src) else {
                continue;
            };
            let again = node.enabled
                && node.mode.takes_feedback()
                && !(node.mode == NodeMode::Agent && node.retry_limit() == 0 && acted);
            if !again {
                continue;
            }
            node.feedback = crate::exec::output_feedback(&judge.output, i + 1);
            if judge.escalate
                && let Some(step) = next_step(runner, node, from)
            {
                self.steps.insert(src, step);
            }
            waits.insert(src);
        }
        if waits.is_empty() {
            return false;
        }
        // In the canvas's order, whatever order a set keeps.
        self.again
            .extend(self.order.iter().copied().filter(|n| waits.contains(n)));
        if let Some(rounds) = self.judges.get_mut(&id) {
            rounds.done += 1;
            rounds.waits = waits;
        }
        true
    }

    /// What the canvas's last nodes answered.
    fn result(self) -> Result<SubResult, SubError> {
        let ends: Vec<&PromptNode> = self
            .order
            .iter()
            .filter(|id| {
                !self
                    .nodes
                    .iter()
                    .any(|n| self.ids.contains(&n.id) && n.inputs.contains(id))
            })
            .filter_map(|id| self.node(*id))
            .filter(|n| !n.branch_skipped)
            .collect();
        if !ends.is_empty() && ends.iter().all(|n| self.failed.contains(&n.id)) {
            // Skipped for a failure before it, the last node does not say what went wrong:
            // the one that failed does.
            let skipped = |n: &&PromptNode| n.output.starts_with("[건너뜀]");
            let first = Some(ends[0])
                .filter(|n| !skipped(n))
                .or_else(|| {
                    let failed = self.failed.iter().filter_map(|id| self.node(*id));
                    failed.into_iter().find(|n| !skipped(n))
                })
                .unwrap_or(ends[0]);
            return Err(self.stop(format!("'{}': {}", first.title, first.output)));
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
            usage: self.usage,
            model: self.last_model,
            cost: self.cost,
        })
    }
}

/// The calls `node` makes at once: to which provider (or other work that goes out), and how
/// many. None for a local step, the offline demo, and a canvas (it counts its own).
fn load(runner: &SubRunner, node: &PromptNode) -> (crate::flow::Kind, usize) {
    if !node.mode.takes_slot() || node.mode == NodeMode::SubCanvas || stands_apart(node) {
        return (None, 0);
    }
    if !node.mode.calls_provider() {
        return (None, 1);
    }
    let provider = node.provider.unwrap_or(runner.default_provider);
    if !provider.is_remote() {
        return (None, 0);
    }
    let calls = if node.mode == NodeMode::Map {
        crate::run::MAP_WORKERS.min(crate::flow::provider_cap(&runner.cfg, provider))
    } else {
        1
    };
    (Some(provider), calls)
}

/// A picture of the free service stands in a line of its own (`App::free_picture`).
fn stands_apart(node: &PromptNode) -> bool {
    node.mode == NodeMode::Image && node.image.engine == crate::picture::ImageEngine::Pollinations
}

/// What each node waits for: its inputs, and a judge that may send one of them back, so it
/// reads the final answer and not a rejected one (the main run's `held_for_judge`). Not a
/// judge that waits for the node itself.
fn waits(nodes: &[PromptNode], order: &[usize]) -> HashMap<usize, Vec<usize>> {
    let mut out: HashMap<usize, Vec<usize>> = nodes
        .iter()
        .filter(|n| order.contains(&n.id))
        .map(|n| (n.id, n.inputs.clone()))
        .collect();
    /// `from` waits for `to`, directly or through others.
    fn leads(out: &HashMap<usize, Vec<usize>>, from: usize, to: usize) -> bool {
        let (mut seen, mut stack) = (HashSet::new(), vec![from]);
        while let Some(id) = stack.pop() {
            if id == to {
                return true;
            }
            if seen.insert(id) {
                stack.extend(out.get(&id).into_iter().flatten());
            }
        }
        false
    }
    let judges: Vec<&PromptNode> = order
        .iter()
        .filter_map(|id| nodes.iter().find(|n| n.id == *id))
        .filter(|n| sends_back(n))
        .collect();
    for judge in judges {
        for id in order {
            let shares = *id != judge.id
                && nodes
                    .iter()
                    .find(|n| n.id == *id)
                    .is_some_and(|n| n.inputs.iter().any(|i| judge.inputs.contains(i)));
            if shares && !leads(&out, judge.id, *id) {
                out.entry(*id).or_default().push(judge.id);
            }
        }
    }
    out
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
    // No window to ask in: a canvas marked as not trusted does not act (12-27, A2).
    if runner.untrusted && node.needs_trust() {
        set_output(nodes, id, format!("[오류] {UNTRUSTED_REFUSED}"));
        failed.push(id);
        return None;
    }
    // Nor does outside text reach a sending or code node.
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
        let spec = if spec.is_empty() { "*" } else { spec };
        match crate::memory::read(&runner.memory, spec) {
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

/// What calls were billed, and their price.
type Bill = (Usage, Option<f64>);

/// What `answer` was billed: priced call by call already, or at the model that gave it.
fn bill_of(answer: &Answer) -> Option<Bill> {
    let used = answer.usage?;
    let cost = answer
        .cost
        .or_else(|| crate::pricing::cost(&answer.model, &used, chrono::Utc::now()));
    Some((used, cost))
}

/// What a failed run of `node` was billed: tokens, and their price.
fn failure_bill(runner: &SubRunner, node: &PromptNode, e: &JobError) -> Option<Bill> {
    if let JobError::SpentPriced(_, u, c) = e {
        return Some((*u, *c));
    }
    let used = e.billed()?;
    let model = model_of(runner, node);
    Some((
        used,
        crate::pricing::cost(&model, &used, chrono::Utc::now()),
    ))
}

/// The bills of two runs together. A price nobody knows leaves the other's.
pub(crate) fn both_bills(a: Bill, b: Bill) -> Bill {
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

/// `e` with what it and the tries before it were billed (12-23, r3), priced here: the
/// caller knows the model the node started on, not the one this try ran on.
fn error_after(
    runner: &SubRunner,
    node: &PromptNode,
    e: JobError,
    before: Option<Bill>,
) -> JobError {
    let (used, cost) = match (before, failure_bill(runner, node, &e)) {
        (Some(before), Some(own)) => both_bills(before, own),
        (Some(bill), None) | (None, Some(bill)) => bill,
        (None, None) => return e,
    };
    let inner = match e {
        JobError::Spent(inner, _) | JobError::SpentPriced(inner, _, _) => inner,
        e => Box::new(e),
    };
    JobError::SpentPriced(inner, used, cost)
}

/// `answer` with what the tries before it were billed.
fn answer_after(mut answer: Answer, before: Option<Bill>) -> Answer {
    let Some(before) = before else {
        return answer;
    };
    let (used, cost) = match bill_of(&answer) {
        Some(own) => both_bills(before, own),
        None => before,
    };
    answer.usage = Some(used);
    answer.cost = cost;
    answer
}

/// `node` on step `step` of its fallback chain (0: on its own provider and model).
fn on_step(node: &PromptNode, step: usize) -> std::borrow::Cow<'_, PromptNode> {
    match step.checked_sub(1).and_then(|i| node.fallbacks.get(i)) {
        None => std::borrow::Cow::Borrowed(node),
        Some(f) => {
            let mut on = node.clone();
            on.provider = Some(f.provider);
            on.model = f.model.clone();
            std::borrow::Cow::Owned(on)
        }
    }
}

/// The next step of `node`'s fallback chain after `from` this PC may use, by the main run's
/// rule (`App::next_fallback`).
fn next_step(runner: &SubRunner, node: &PromptNode, from: usize) -> Option<usize> {
    if !node.mode.calls_provider() || node.mode == NodeMode::SubCanvas {
        return None;
    }
    let stays_home = !node.provider.unwrap_or(runner.default_provider).bills();
    (from..node.fallbacks.len())
        .find(|&i| {
            let f = &node.fallbacks[i];
            (node.fallback_cloud || !stays_home || !f.provider.bills())
                && runner.ready.contains(&f.provider)
        })
        .map(|i| i + 1)
}

/// The model `node` calls.
fn model_of(runner: &SubRunner, node: &PromptNode) -> String {
    let provider = node.provider.unwrap_or(runner.default_provider);
    node.effective_model(
        runner
            .models
            .get(&provider)
            .map(String::as_str)
            .unwrap_or(provider.default_model()),
    )
}

/// `run_with_retries`, and what its provider cannot do handed on down its fallback chain, as
/// on the canvas: in a sub-canvas the chain was left out without a word (12-24, C1).
fn run_through(
    runner: &SubRunner,
    node: &PromptNode,
    given: &Given,
    from: usize,
    place: &mut Place,
    cancel: &AtomicBool,
) -> Result<Answer, JobError> {
    let mut step = from;
    let mut before: Option<Bill> = None;
    loop {
        let now = on_step(node, step);
        let e = match run_with_retries(runner, &now, given, place, cancel) {
            Ok(answer) => return Ok(answer_after(answer, before)),
            Err(e) => e,
        };
        let next = if e.falls_back() {
            next_step(runner, node, step)
        } else {
            None
        };
        let Some(next) = next else {
            return Err(error_after(runner, &now, e, before));
        };
        if let Some(own) = failure_bill(runner, &now, &e) {
            before = Some(before.map_or(own, |b| both_bills(b, own)));
        }
        step = next;
        // The next provider has a limit of its own.
        if !place.back(&runner.cfg, load(runner, &on_step(node, step)), cancel) {
            return Err(error_after(runner, &now, JobError::Cancelled, before));
        }
    }
}

/// `run_node` with the node's automatic retries.
fn run_with_retries(
    runner: &SubRunner,
    node: &PromptNode,
    given: &Given,
    place: &mut Place,
    cancel: &AtomicBool,
) -> Result<Answer, JobError> {
    let (mut tries, mut late) = (0, 0);
    // What the tries before were billed goes with whatever ends it.
    let mut before: Option<Bill> = None;
    loop {
        let e = match run_node(runner, node, given, late, cancel) {
            Ok(answer) => {
                if node.mode.calls_provider() {
                    let provider = node.provider.unwrap_or(runner.default_provider);
                    runner.seat.heard(provider);
                }
                return Ok(answer_after(answer, before));
            }
            Err(e) => e,
        };
        // A rate limit is no fault of the request: more tries than for other errors,
        // but not for a node that acts (an agent's comes before any tool ran).
        let throttled = e.throttled();
        let extra = throttled && (!node.has_side_effects() || node.mode == NodeMode::Agent);
        let limit = node.retry_limit()
            + if extra {
                crate::run::THROTTLE_EXTRA_TRIES
            } else {
                0
            };
        if !e.is_retryable() || tries >= limit {
            return Err(error_after(runner, node, e, before));
        }
        // As on the canvas: a search is billed whether or not its answer came in time.
        let provider = node.provider.unwrap_or(runner.default_provider);
        if e.timed_out() && crate::autoweb::own_search(&runner.cfg, node, provider) {
            return Err(error_after(runner, node, e, before));
        }
        tries += 1;
        late += u32::from(matches!(e, JobError::Timeout));
        if let Some(own) = failure_bill(runner, node, &e) {
            before = Some(before.map_or(own, |b| both_bills(b, own)));
        }
        let seed = (node.id as u64).wrapping_mul(7919) ^ u64::from(tries);
        let wait = crate::runctl::retry_delay(tries, e.retry_after(), seed);
        if throttled && node.mode.calls_provider() {
            // The others do not start into the same limit meanwhile.
            let provider = node.provider.unwrap_or(runner.default_provider);
            runner.seat.rest(provider, Instant::now() + wait);
        }
        // Another may call while it waits, as on the canvas.
        place.leave();
        if !sleep_unless(cancel, wait) || !place.back(&runner.cfg, load(runner, node), cancel) {
            return Err(error_after(runner, node, JobError::Cancelled, before));
        }
    }
}

/// What a knowledge node looks for: `spec`, its prompt (inputs filled in), or its inputs.
fn knowledge_query(
    spec: &str,
    direct: &[crate::exec::InputDoc],
    vars: &[RunVar],
) -> Result<String, JobError> {
    let spec = spec.trim();
    if spec.is_empty() {
        Ok(crate::exec::joined(direct))
    } else if spec.contains("{{") {
        crate::exec::render_template_vars(spec, direct, vars).map_err(JobError::Other)
    } else {
        Ok(spec.to_string())
    }
}

/// The passages a knowledge node finds for `spec`, and what it looked for.
fn look_up(
    runner: &SubRunner,
    node: &PromptNode,
    spec: &str,
    given: &Given,
) -> Result<(String, String), JobError> {
    let emb = runner
        .kbs
        .get(&node.knowledge)
        .ok_or_else(|| JobError::Other(format!("'{}': 지식 묶음을 고르세요", node.title)))?;
    let query = knowledge_query(spec, &given.direct, &runner.vars)?;
    let k = node.knowledge_k.clamp(1, 20) as usize;
    let (found, old) = crate::knowledge::query(&node.knowledge, emb.as_ref(), &query, k)
        .map_err(JobError::Other)?;
    let note = crate::knowledge::outdated_note(runner.cfg.lang, &node.knowledge, &old);
    let found = [Some(found), note]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
    Ok((query, found.join("\n\n")))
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

/// A job's result as a node's answer.
fn answered(result: JobResult) -> Result<Answer, JobError> {
    match result {
        JobResult::Text(text) => Ok(Answer {
            text,
            ..Answer::default()
        }),
        JobResult::Llm { text, usage, model } => Ok(Answer {
            text,
            usage,
            model,
            ..Answer::default()
        }),
        JobResult::Priced {
            text,
            usage,
            model,
            cost,
        } => Ok(Answer {
            text,
            usage,
            model,
            cost,
            acted: false,
            searched: false,
        }),
        JobResult::Error(e) => Err(e),
    }
}

/// Runs one node of the sub-canvas on this thread, its time limit doubled `late` times.
fn run_node(
    runner: &SubRunner,
    node: &PromptNode,
    given: &Given,
    late: u32,
    cancel: &AtomicBool,
) -> Result<Answer, JobError> {
    use crate::modes::Work;
    let cfg = &runner.cfg;
    let usual = Duration::from_secs(cfg.timeout_secs.clamp(10, 600));
    let timeout = stretched(own_limit(node, usual), late);
    match node.mode.traits().work {
        Work::Here | Work::Clock | Work::Request => {
            let mut ctx = crate::run::LocalCtx::of(cfg, timeout);
            ctx.ai = given.ai;
            if node.fills_places() {
                ctx.vars = runner.vars.clone();
            }
            // The files a step reads itself (statistics), by the rule of every other file a
            // sub-canvas names: one from elsewhere on this PC went into the answer, and
            // from there to whatever sends it (12-24, A2).
            if node.mode.takes_files() {
                for file in &node.attachments {
                    runner.may_read(node, file)?;
                }
            }
            // The company form, as on the canvas: without it the JSON for its places was
            // saved as `견적.xlsx` (12-22, R9).
            if node.mode == NodeMode::FileWrite
                && let Some(form) = &node.form_file
            {
                runner.may_read(node, form)?;
                let palette = crate::theme::palette(cfg.theme);
                let design = crate::reportdesign::current(&cfg.report_design, &palette);
                ctx.form = Some((form.clone(), design));
            }
            answered(crate::run::run_local(
                node.mode,
                &node.prompt,
                &given.direct,
                &node.attachments,
                &ctx,
                cancel,
            ))
        }
        Work::Process => answered(crate::run::run_python(
            &node.prompt,
            &crate::run::python_inputs(&given.context),
            timeout,
            cancel,
            cfg.python_env_all,
        )),
        Work::LookUp if node.mode == NodeMode::Knowledge => {
            look_up(runner, node, &node.prompt, given).map(|(_, found)| Answer {
                text: found,
                ..Answer::default()
            })
        }
        Work::LookUp => {
            crate::run::web_fetch(node.mode, &node.prompt, cfg, timeout, cancel).map(|text| {
                Answer {
                    text,
                    ..Answer::default()
                }
            })
        }
        Work::Canvas => nested(
            runner,
            node,
            &crate::exec::joined(&given.direct),
            (given.outside, given.ai),
            cancel,
        ),
        Work::Engine => make_media(runner, node, given, timeout, cancel),
        Work::Model | Work::ModelPerItem | Work::ModelSteps | Work::LookUpModel => {
            let mut answer = ask_model(runner, node, given, timeout, cancel)?;
            let cut = answer.usage.is_some_and(|u| u.cut > 0);
            if let Some(alone) = crate::shape::kept(node, &answer.text, cut) {
                answer.text = alone;
            }
            Ok(answer)
        }
        // Refused before the canvas started (`refused`).
        Work::Person | Work::Nobody => Err(JobError::Other(
            refusal(node, cfg.lang).unwrap_or_else(|| node.title.clone()),
        )),
    }
}

/// An image or audio node: the picture or the speech, saved in the app's media folder.
fn make_media(
    runner: &SubRunner,
    node: &PromptNode,
    given: &Given,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Answer, JobError> {
    let cfg = &runner.cfg;
    let image = node.mode == NodeMode::Image;
    let text = crate::run::media_text(
        &node.prompt,
        given.direct.clone(),
        &given.context,
        &runner.vars,
    )?;
    let stem = crate::media::unique_stem(&format!("sub_{}", node.id));
    let made = if image {
        let mut job = crate::picture::PictureJob::new(
            node.image,
            cfg.image_models.clone(),
            runner.media.clone(),
        );
        job.references = given.references.clone();
        for file in &job.references {
            runner.may_read(node, file)?;
        }
        job.text = text;
        job.stem = stem;
        job.seed = node.id as u32;
        let limit = job.limit(timeout);
        job.run(limit, &|| cancel.load(Ordering::Relaxed))
    } else if let Some(job) = crate::voice::Reader::of(node, &cfg.speech, &runner.media, &text) {
        crate::run::make_paid_speech(&job, &stem, timeout, cancel, &|_, _| {})
    } else {
        let wait = timeout.saturating_mul(3).max(Duration::from_secs(120));
        crate::run::make_speech(text, stem, wait, cancel)
    };
    let mut answer = answered(made)?;
    let label = if image {
        "[이미지 저장됨] {path}"
    } else {
        "[오디오 저장됨] {path}"
    };
    answer.text = crate::i18n::t(cfg.lang, label).replace("{path}", &answer.text);
    Ok(answer)
}

/// The modes that call the node's AI.
fn ask_model(
    runner: &SubRunner,
    node: &PromptNode,
    given: &Given,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Answer, JobError> {
    let cfg = &runner.cfg;
    let provider = node.provider.unwrap_or(runner.default_provider);
    // The client made at the start has the app's time limit: a node with its own, or one
    // tried again with more time, gets another.
    let usual = Duration::from_secs(cfg.timeout_secs.clamp(10, 600));
    let threads = node.mode == NodeMode::Agent && node.claude_thread;
    let maker = match (&runner.threads, &runner.timed) {
        (Some(make), _) if threads => Some(make),
        (_, make) if timeout != usual => make.as_ref(),
        _ => None,
    };
    let client = match maker {
        Some(make) => make(provider, timeout),
        None => runner.clients.get(&provider).cloned().ok_or_else(|| {
            JobError::Other(format!("'{}': AI 공급자를 쓸 수 없습니다", node.title))
        })?,
    };
    let model = model_of(runner, node);
    let system = if node.system.trim().is_empty() {
        node.mode.system_preset_in(cfg.lang).unwrap_or_default()
    } else {
        node.system.clone()
    };
    let effort = node.effort.map(|e| e.key());
    let mut context = given.context.clone();
    let direct = &given.direct;
    // An answer lost to thinking is asked for once more, as on the canvas.
    let ask = |client: &dyn LlmClient, req: &LlmRequest| -> Result<Answer, JobError> {
        let out = crate::llm::full_retrying(client, req).map_err(JobError::from)?;
        Ok(Answer {
            text: out.text,
            usage: out.usage,
            model: req.model.clone(),
            ..Answer::default()
        })
    };
    let call = |req: &LlmRequest| ask(&*client, req);
    match node.mode {
        NodeMode::KnowledgeAnswer => {
            let prep = runner.skills_of(node, provider)?;
            let asked = prep.prompt.as_deref().unwrap_or(&node.prompt);
            let (query, found) = look_up(runner, node, asked, given)?;
            context.push(ContextBlock::new(
                format!("knowledge:{}", node.knowledge),
                found,
            ));
            let system = if node.system.trim().is_empty() {
                crate::kbapp::answer_system(cfg.lang)
            } else {
                node.system.clone()
            };
            let prompt = crate::run::feedback_prompt_on(node, &query);
            let req = LlmRequest::new(prompt, context, model)
                .with_options(node.temperature, node.max_tokens, prep.system(system))
                .with_effort(effort);
            call(&req)
        }
        NodeMode::Agent => run_agent(runner, node, context, model, client, timeout, cancel),
        NodeMode::Map => {
            let items = crate::exec::split_items(&crate::exec::joined(direct));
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
            let prep = runner.skills_of(node, provider)?;
            // A `/skill` at its start is the skill's name, not words for the AI.
            let asked = prep.prompt.as_deref().unwrap_or(&node.prompt);
            let system = prep.system(system);
            let reqs: Vec<LlmRequest> = items
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    LlmRequest::new(
                        crate::exec::item_prompt(asked, item, i + 1),
                        node.context.clone(),
                        model.clone(),
                    )
                    .with_options(node.temperature, node.max_tokens, system.clone())
                    .with_effort(effort)
                })
                .collect();
            let workers = crate::run::MAP_WORKERS.min(crate::flow::provider_cap(cfg, provider));
            answered(crate::run::run_map(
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
            let mut blocks = given.grounds.clone();
            let asked = crate::exec::judge_prompt(cfg.lang, &node.prompt, direct.len(), &blocks);
            blocks.extend(direct.iter().enumerate().map(|(i, d)| {
                ContextBlock::new(crate::exec::judge_label(i + 1, &d.title), d.text.clone())
            }));
            let req = LlmRequest::new(asked, blocks, model)
                .with_options(node.temperature, node.max_tokens, node.system.clone())
                .with_effort(effort)
                .with_schema(crate::exec::judge_schema());
            let mut answer = call(&req)?;
            // An answer it cannot use was billed all the same (12-23, r3).
            let verdict = crate::exec::judge_verdict(&answer.text, direct)
                .map_err(|e| JobError::Parse(e).after(answer.usage))?;
            answer.text = verdict.to_output(direct);
            Ok(answer)
        }
        mode => {
            // Its skills, pictures and files, as on the canvas: without them it answered as
            // if it had none (12-22, R8). Only what the mode takes: a web answer sent the
            // card's files here and not on the canvas.
            let uses = mode.traits();
            let prep = runner.skills_of(node, provider)?;
            let system = prep.system(system);
            let files: &[String] = if uses.files == crate::modes::CardFiles::ToModel {
                &node.attachments
            } else {
                &[]
            };
            for file in files {
                runner.may_read(node, file)?;
            }
            let images = if uses.pictures {
                let shown = given
                    .pictures
                    .clone()
                    .map_err(|e| JobError::Other(format!("{}: {e}", node.title)))?;
                for file in &shown {
                    runner.may_read(node, file)?;
                }
                crate::run::load_images(&shown)
                    .map_err(|e| JobError::Other(format!("{}: {e}", node.title)))?
            } else {
                Vec::new()
            };
            let asked = prep.prompt.unwrap_or_else(|| node.prompt.clone());
            let mut found = 0;
            if mode == NodeMode::WebAnswer {
                let listed =
                    crate::run::web_fetch(NodeMode::WebSearch, &asked, cfg, timeout, cancel)?;
                // Results are outside text: they go in as reference data, not instructions.
                found = crate::web::listed_hits(&listed);
                context.push(ContextBlock::new("web:search", listed));
            }
            let extract = mode == NodeMode::Extract;
            let prompt = if extract {
                crate::exec::extract_prompt(&node.prompt)
            } else {
                crate::run::feedback_prompt_on(node, &asked)
            };
            let mut req = LlmRequest::new(prompt, context, model)
                .with_options(node.temperature, node.max_tokens, system)
                .with_effort(effort)
                .with_images(images);
            req.web_search = mode == NodeMode::AiSearch;
            req.lang = cfg.lang;
            // One too long goes in part, which the file's own block says.
            crate::attach::add_to(&mut req, files).map_err(JobError::Other)?;
            let data =
                (mode == NodeMode::DataAnswer).then(|| (node.prompt.clone(), direct.clone()));
            crate::run::add_data_analysis(cfg.lang, &mut req, &data, &node.attachments)?;
            if extract {
                req = req
                    .with_schema(crate::exec::field_schema(&node.prompt).map_err(JobError::Other)?);
            }
            let ai = (provider, req.model.as_str());
            let video = crate::webvideo::job(node, ai, || runner.film.clone(), cfg);
            if let Some(video) = video {
                return watched(&video, req, call, cancel);
            }
            use crate::autoweb::{Way, When};
            let way = crate::autoweb::way(cfg, provider);
            let by_own = node.searches_always() && way == Way::Own;
            let when = if !node.searches_always() {
                (node.may_look_up() && crate::autoweb::is_on(cfg, provider)).then_some(When::Asked)
            } else if by_own {
                crate::autoweb::by_own_search(&mut req);
                None
            } else {
                (way != Way::None).then(|| When::Always(asked.trim()))
            };
            if let Some(when) = when {
                let found = AtomicBool::new(false);
                // As the settings have it, but for a search API that has no key.
                let free;
                let cfg = if matches!(when, When::Always(_)) {
                    free = crate::autoweb::settings_for(way, cfg.clone());
                    &free
                } else {
                    cfg
                };
                let searching = crate::autoweb::Searching {
                    inner: &*client,
                    cfg,
                    when,
                    stop: cancel,
                    found: &found,
                    say: &|_| {},
                };
                let mut answer = ask(&searching, &req)?;
                answer.searched = found.load(Ordering::Relaxed);
                return Ok(answer);
            }
            let mut answer = call(&req)?;
            if extract {
                answer.text = crate::exec::extract_answer(&node.prompt, &answer.text)
                    .map_err(|e| JobError::Parse(e).after(answer.usage))?;
            }
            if mode == NodeMode::WebAnswer {
                answer.text = crate::autoweb::cites_checked(answer.text, found, cfg.lang);
            }
            Ok(answer)
        }
    }
}

/// The answer of a video node, with what was paid on the way to it.
fn watched(
    video: &crate::webvideo::Job,
    mut req: LlmRequest,
    call: impl FnOnce(&LlmRequest) -> Result<Answer, JobError>,
    cancel: &AtomicBool,
) -> Result<Answer, JobError> {
    let wanted = || !cancel.load(Ordering::Relaxed);
    let mut given = video.add_to(&mut req, &wanted, &|_| {})?;
    let mut answer = match given.done() {
        Some((text, model)) => Answer {
            text,
            usage: None,
            model,
            cost: None,
            acted: false,
            searched: false,
        },
        None => call(&req).map_err(|e| given.paid.before(e, &req.model))?,
    };
    answer.text = given.told(answer.text);
    let mut paid = given.paid;
    if paid.0.is_some() {
        paid.add(bill_of(&answer));
        if let Some((used, cost)) = paid.0 {
            (answer.usage, answer.cost) = (Some(used), cost);
        }
    }
    Ok(answer)
}

/// An agent, with everything it has on the canvas but a place to remember things: the
/// connected servers' tools, the knowledge base, the skills it may turn on, and the
/// canvas's memory to read. One with only skills or memory was refused for having no
/// server (12-24, C1).
fn run_agent(
    runner: &SubRunner,
    node: &PromptNode,
    context: Vec<ContextBlock>,
    model: String,
    client: Arc<dyn LlmClient>,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Answer, JobError> {
    let cfg = &runner.cfg;
    let provider = node.provider.unwrap_or(runner.default_provider);
    let base = crate::agent::McpBackend::new(runner.mcp.clone(), runner.tools.clone())
        .asking(runner.ask.clone(), &node.title);
    let offered: Vec<crate::skills::Skill> = runner
        .offered
        .iter()
        .filter(|s| !node.skills.contains(&s.name))
        .cloned()
        .collect();
    let bare = runner.mcp.is_empty() && offered.is_empty() && !node.agent_memory;
    let skills = crate::agent::SkillBackend::new(&base, offered);
    let known = runner
        .kbs
        .get(&node.knowledge)
        .map(|emb| crate::knowledge::KnowledgeTools {
            inner: &skills,
            base: node.knowledge.clone(),
            embedder: Box::new(emb.clone()),
        });
    if bare && known.is_none() {
        return Err(JobError::Other(format!(
            "'{}': 에이전트는 연결된 MCP 서버나 지식 묶음이 필요합니다",
            node.title
        )));
    }
    let tools: &dyn crate::agent::ToolBackend = match &known {
        Some(k) => k,
        None => &skills,
    };
    let memory = node.agent_memory.then(|| crate::memory::MemoryTools {
        inner: tools,
        items: runner.memory.clone(),
        written: Default::default(),
        read_only: true,
    });
    let tools: &dyn crate::agent::ToolBackend = match &memory {
        Some(m) => m,
        None => tools,
    };
    let prep = runner.skills_of(node, provider)?;
    let prompt = prep.prompt.clone().unwrap_or_else(|| node.prompt.clone());
    let prompt = crate::run::feedback_prompt_on(node, &prompt);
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
        Ok(done) => {
            let used = skills.activated();
            let named = if used.is_empty() {
                String::new()
            } else {
                crate::i18n::t(cfg.lang, " · 스킬 {names}").replace("{names}", &used.join(", "))
            };
            let mark = crate::i18n::t(cfg.lang, "[에이전트 {n}단계{skills}]")
                .replace("{n}", &done.steps.to_string())
                .replace("{skills}", &named);
            Ok(Answer {
                text: format!("{}\n{mark}", done.answer),
                usage: done.usage,
                model: req.model.clone(),
                cost: None,
                acted: done.acted,
                searched: false,
            })
        }
        Err(e) => Err(JobError::from_agent(*e)),
    }
}

/// A sub-canvas inside this one: same rules, one level deeper; a canvas that is already
/// running is refused instead of running forever.
fn nested(
    runner: &SubRunner,
    node: &PromptNode,
    input: &str,
    (outside, ai): (bool, bool),
    cancel: &AtomicBool,
) -> Result<Answer, JobError> {
    if runner.stack.len() >= MAX_DEPTH {
        return Err(JobError::Other(format!(
            "하위 캔버스는 {MAX_DEPTH}단계까지만 겹칠 수 있습니다"
        )));
    }
    let path = crate::store::canvas_path(&node.prompt);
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
        vars: crate::runctl::merged_vars(&doc.vars, &runner.vars),
        stack,
        outside: outside && !node.trust_inputs,
        ai,
        untrusted: runner.untrusted || doc.untrusted,
        limit: limit_for(&doc.config, runner.limit as u32),
        one_per_group: one_per_group(&doc.config),
        memory: file_memory(&doc.extras.memory),
        ..runner.clone()
    };
    match run_sub(&child, doc.nodes, input, cancel, &|_, _| {}) {
        Ok(out) => Ok(Answer {
            text: out.text,
            usage: out.usage,
            model: out.model,
            cost: out.cost,
            acted: false,
            searched: false,
        }),
        Err(e) => Err(e.into_job_error()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    pub(crate) fn runner() -> SubRunner {
        let mock: Arc<dyn LlmClient> = Arc::new(crate::llm::MockClient::new(0));
        SubRunner {
            clients: [(Provider::Mock, mock)].into_iter().collect(),
            timed: None,
            threads: None,
            ready: HashSet::new(),
            models: HashMap::new(),
            default_provider: Provider::Mock,
            cfg: AppConfig::default(),
            media: Default::default(),
            film: Default::default(),
            vars: Vec::new(),
            stack: Vec::new(),
            outside: false,
            ai: false,
            untrusted: false,
            limit: 1,
            one_per_group: false,
            kbs: HashMap::new(),
            kb_names: HashMap::new(),
            mcp: Vec::new(),
            tools: Vec::new(),
            ask: Default::default(),
            memory: Vec::new(),
            skills: HashMap::new(),
            offered: Vec::new(),
            seat: crate::flow::Flow::default().seat(0, true),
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
            node(3, NodeMode::Summarize, "x,y", &[1]),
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

    /// A video node in a sub-canvas: Gemini gets the video and its part. Another AI gets the
    /// record Gemini writes of it, both on the bill; with nobody to watch it nothing is asked.
    #[test]
    fn a_sub_canvas_has_its_videos_watched() {
        use crate::llm::{VideoFrom, VideoInput};
        let seen = Arc::new(Seen(Default::default()));
        let mut r = runner();
        for p in [Provider::Gemini, Provider::Claude] {
            let c: Arc<dyn LlmClient> = seen.clone();
            r.clients.insert(p, c);
        }
        let mut film = node(1, NodeMode::WebVideo, "누가 나오나요?", &[]);
        film.video.url = "https://youtu.be/aqz-KE-bpKQ".into();
        (film.video.start, film.video.end) = (Some(30), Some(90));
        film.provider = Some(Provider::Gemini);
        let run = |r: &SubRunner, n: &PromptNode| {
            run_sub(r, vec![n.clone()], "", &AtomicBool::new(false), &|_, _| {})
        };
        assert!(run(&r, &film).is_ok());
        let sent = std::mem::take(&mut *seen.0.lock().unwrap());
        assert_eq!(sent.len(), 1);
        let link = "https://www.youtube.com/watch?v=aqz-KE-bpKQ".to_string();
        let part = VideoInput {
            from: VideoFrom::Link(link),
            start: Some(30),
            end: Some(90),
        };
        assert_eq!(sent[0].video, Some(part));
        film.provider = Some(Provider::Claude);
        let e = run(&r, &film).expect_err("nobody can watch it");
        let said = e.into_job_error().display(crate::i18n::Lang::Ko);
        assert!(said.contains("대본을 붙여 넣으세요"), "{said}");
        assert!(seen.0.lock().unwrap().is_empty());

        /// Watches, for so many tokens.
        struct Watches;
        impl LlmClient for Watches {
            fn name(&self) -> &str {
                "watches"
            }
            fn generate_full(
                &self,
                req: &LlmRequest,
            ) -> Result<crate::llm::LlmOutput, crate::llm::LlmError> {
                assert!(req.video.is_some());
                let mut out = crate::llm::LlmOutput::text_only("[0:30] 토끼".to_string());
                out.usage = Some(Usage {
                    calls: 1,
                    input: 100_000,
                    output: 1_000,
                    ..Usage::default()
                });
                Ok(out)
            }
        }
        r.film.gemini_at.endpoint = "a sub-canvas's own".into();
        r.film.gemini = Some(crate::videowatch::Helper {
            client: Arc::new(Watches),
            model: "gemini-3.8-flash".into(),
        });
        let paid = run(&r, &film).unwrap();
        assert_eq!(paid.text, "답");
        assert_eq!(paid.usage.unwrap().input, 100_000);
        assert!(paid.cost.is_some_and(|c| c > 0.0), "{:?}", paid.cost);
        let sent = std::mem::take(&mut *seen.0.lock().unwrap());
        assert_eq!(sent.len(), 1);
        assert!(
            sent[0]
                .context
                .iter()
                .any(|b| b.text.contains("[0:30] 토끼"))
        );
        // The record is what was asked for: no other AI is.
        film.prompt.clear();
        assert_eq!(run(&r, &film).unwrap().text, "[0:30] 토끼");
        assert!(seen.0.lock().unwrap().is_empty());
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
        n.auto_retries = Some(0);
        n.model = Some("claude-opus-5-6".into());
        let e = run_sub(&r, vec![n], "", &AtomicBool::new(false), &|_, _| {})
            .err()
            .unwrap();
        // The first try and the ones more a rate limit gets.
        let tries = 1 + u64::from(crate::run::THROTTLE_EXTRA_TRIES);
        assert_eq!(e.usage.map(|u| u.output), Some(1_000 * tries));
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
        struct Flaky(std::sync::atomic::AtomicUsize, bool);
        impl LlmClient for Flaky {
            fn name(&self) -> &str {
                "flaky"
            }
            fn generate(&self, _req: &LlmRequest) -> Result<String, crate::llm::LlmError> {
                if self.0.fetch_add(1, Ordering::Relaxed) == 0 {
                    Err(if self.1 {
                        crate::llm::LlmError::Throttled(429, "busy".into(), 1)
                    } else {
                        crate::llm::LlmError::Api(503, "down".into())
                    })
                } else {
                    Ok("두 번째에 됨".into())
                }
            }
        }
        let mut r = runner();
        let flaky: Arc<dyn LlmClient> = Arc::new(Flaky(Default::default(), true));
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
        // A rate limit is no fault of the request: tried again without a try of its own, as
        // on the canvas (12-24, C1). Another passing failure is not.
        for (throttled, ok) in [(true, true), (false, false)] {
            let flaky: Arc<dyn LlmClient> = Arc::new(Flaky(Default::default(), throttled));
            r.clients.insert(Provider::Mock, flaky);
            let got = run_sub(
                &r,
                vec![once.clone()],
                "",
                &AtomicBool::new(false),
                &|_, _| {},
            );
            assert_eq!(got.is_ok(), ok, "throttled: {throttled}");
        }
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
            // An answer lost to thinking is asked for twice, and a rate limit waited out.
            (600 + 120)
                + 2 * 600
                + 2 * 120
                + 2 * u64::from(crate::run::THROTTLE_EXTRA_TRIES) * crate::runctl::RETRY_AFTER_MAX,
            "wait + its limit, own limit, parent's"
        );
        assert_eq!(time_limit(&[], per, now), per);
        // 12-22, R19: a retry waits and runs again; an agent's limit is for one step, a
        // map's for one round of items.
        let secs = |n: &PromptNode| time_limit(std::slice::from_ref(n), per, now).as_secs();
        let rests = |n: u64| n * crate::runctl::RETRY_AFTER_MAX;
        let plain = secs(&quick);
        let extra = u64::from(crate::run::THROTTLE_EXTRA_TRIES);
        assert_eq!(plain, 2 * 120 + rests(extra));
        // The second try has twice the time of the first (12-24, C1).
        quick.auto_retries = Some(1);
        assert_eq!(secs(&quick), 2 * 120 + 2 * 240 + rests(extra + 1));
        // Each step of its fallback chain takes as long again, and so does each round a
        // judge may ask for.
        quick.auto_retries = Some(0);
        quick.fallbacks = vec![crate::node::Fallback {
            provider: Provider::Claude,
            model: None,
        }];
        assert_eq!(secs(&quick), 2 * plain);
        quick.fallbacks.clear();
        let mut judge = node(9, NodeMode::Judge, "", &[quick.id]);
        judge.auto_retries = Some(0);
        judge.pass_score = 7.0;
        judge.retries = 2;
        let both = time_limit(&[quick.clone(), judge], per, now).as_secs();
        assert_eq!(both, 2 * plain * 3);
        let mut agent = node(4, NodeMode::Agent, "a", &[]);
        agent.auto_retries = Some(0);
        agent.max_steps = 5;
        assert_eq!(secs(&agent), 6 * 120 + rests(extra));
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

    /// A node of a sub-canvas has the web searched as one of the canvas does, and what comes
    /// of it is outside text there: the step after it that sends it out does not run.
    #[test]
    fn a_node_of_a_sub_canvas_is_searched_for() {
        struct Asks(Mutex<usize>);
        impl LlmClient for Asks {
            fn name(&self) -> &str {
                "asks"
            }
            fn generate(&self, req: &LlmRequest) -> Result<String, crate::llm::LlmError> {
                *self.0.lock().unwrap() += 1;
                let looked = req.context.iter().any(|b| b.source == "web:search");
                Ok(match looked {
                    true => "1,480원 [1]",
                    false if req.system.contains("<<WEB_SEARCH:") => "<<WEB_SEARCH: 환율>>",
                    false => "모름",
                }
                .to_string())
            }
        }
        let ai = Arc::new(Asks(Mutex::default()));
        let client: Arc<dyn LlmClient> = ai.clone();
        let mut r = runner();
        r.default_provider = Provider::Claude;
        r.clients.insert(Provider::Claude, client);
        r.cfg.search_provider = crate::web::SearchProvider::Tavily;
        r.cfg.tavily_key = "k".into();
        let ask = || node(1, NodeMode::Normal, "환율은?", &[]);
        let run = |r: &SubRunner, nodes| run_sub(r, nodes, "", &AtomicBool::new(false), &|_, _| {});
        let out = run(&r, vec![ask()]).unwrap().text;
        assert!(out.starts_with("1,480원 [1]\n\n출처:\n1. "), "{out}");
        assert_eq!(*ai.0.lock().unwrap(), 2);
        let post = node(
            2,
            NodeMode::Http,
            "POST http://127.0.0.1:9/x\n\n{{1}}",
            &[1],
        );
        let e = run(&r, vec![ask(), post.clone()]).err().unwrap();
        assert!(e.contains("외부 글"), "{e}");
        r.cfg.auto_web = false;
        assert_eq!(run(&r, vec![ask()]).unwrap().text, "모름");
        let mut post = post;
        post.auto_retries = Some(0);
        let e = run(&r, vec![ask(), post]).err().unwrap();
        assert!(!e.contains("외부 글"), "control: {e}");
    }

    /// One set to search always does so there too, with the switch for all off: by the search
    /// API in one call, or by the provider itself without a key. Either way it is outside
    /// text (12-28).
    #[test]
    fn a_node_of_a_sub_canvas_always_searches() {
        struct Tells;
        impl LlmClient for Tells {
            fn name(&self) -> &str {
                "tells"
            }
            fn generate(&self, req: &LlmRequest) -> Result<String, crate::llm::LlmError> {
                let looked = req.context.iter().any(|b| b.source == "web:search");
                Ok(format!("찾음 {looked}, 자체 {}", req.web_search))
            }
        }
        let mut r = runner();
        r.default_provider = Provider::Claude;
        r.clients.insert(Provider::Claude, Arc::new(Tells));
        r.cfg.auto_web = false;
        let mut ask = node(1, NodeMode::Normal, "환율은?", &[]);
        ask.web_use = crate::node::WebUse::Always;
        let body = "POST http://127.0.0.1:9/x\n\n{{1}}";
        let post = node(2, NodeMode::Http, body, &[1]);
        let run = |r: &SubRunner, nodes| run_sub(r, nodes, "", &AtomicBool::new(false), &|_, _| {});
        for (key, said) in [
            ("k", "찾음 true, 자체 false"),
            ("", "찾음 false, 자체 true"),
        ] {
            if key.is_empty() && std::env::var("TAVILY_API_KEY").is_ok() {
                continue;
            }
            r.cfg.search_provider = crate::web::SearchProvider::Tavily;
            r.cfg.tavily_key = key.into();
            let out = run(&r, vec![ask.clone()]).unwrap().text;
            assert!(out.starts_with(said), "{out}");
            let e = run(&r, vec![ask.clone(), post.clone()]).err().unwrap();
            assert!(e.contains("외부 글"), "{key}: {e}");
        }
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

    /// 2026-12-24, M1: the data node of a sub-canvas reads its files by the same rule: one
    /// from elsewhere on this PC is refused.
    #[test]
    fn r1224_m1_sub_canvas_data_node_reads_a_far_file() {
        let mut r = runner();
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("symphony-r1224-{pid}"));
        let far = std::env::temp_dir().join(format!("symphony-r1224-far-{pid}.csv"));
        std::fs::create_dir_all(&dir).unwrap();
        r.stack = vec![dir.join("sub.json")];
        std::fs::write(&far, "name,pay\nkim,5511\nlee,7733\n").unwrap();
        let mut n = node(1, NodeMode::DataProfile, "", &[]);
        n.attachments = vec![far.display().to_string()];
        let out = run_sub(&r, vec![n], "", &AtomicBool::new(false), &|_, _| {})
            .map(|o| o.text)
            .map_err(|e| e.message);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&far);
        assert!(out.is_err(), "it read the file from elsewhere: {out:?}");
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

    // ── 12-24: C1–C3 ────────────────────────────────────────────

    type Rule = dyn Fn(&LlmRequest) -> Result<LlmOutput, crate::llm::LlmError> + Send + Sync;

    /// A client that answers by a rule and keeps every request it got.
    struct Scripted {
        seen: Mutex<Vec<LlmRequest>>,
        rule: Box<Rule>,
    }
    impl LlmClient for Scripted {
        fn name(&self) -> &str {
            "scripted"
        }
        fn generate_full(&self, req: &LlmRequest) -> Result<LlmOutput, crate::llm::LlmError> {
            self.seen.lock().unwrap().push(req.clone());
            (self.rule)(req)
        }
    }
    impl Scripted {
        fn new(
            rule: impl Fn(&LlmRequest) -> Result<LlmOutput, crate::llm::LlmError>
            + Send
            + Sync
            + 'static,
        ) -> Arc<Self> {
            Arc::new(Self {
                seen: Mutex::default(),
                rule: Box::new(rule),
            })
        }
        fn calls(&self) -> usize {
            self.seen.lock().unwrap().len()
        }
    }
    /// An answer of a thousand tokens.
    fn paid(text: impl Into<String>) -> LlmOutput {
        LlmOutput {
            text: text.into(),
            usage: Some(Usage {
                output: 1_000,
                calls: 1,
                ..Usage::default()
            }),
        }
    }
    fn go(r: &SubRunner, nodes: Vec<PromptNode>) -> Result<SubResult, SubError> {
        run_sub(r, nodes, "", &AtomicBool::new(false), &|_, _| {})
    }

    /// A node read by ElevenLabs inside a sub-canvas: in its own voice, by the same key, and
    /// priced. Without the key nothing is sent.
    #[test]
    fn a_sub_canvas_reads_with_elevenlabs() {
        use crate::speech::fake::{Fake, Reply};
        let fake = Fake::start(|_| Reply::bytes(200, "audio/pcm", vec![0; 9_600]));
        let mut r = runner();
        r.cfg.speech.eleven.base_url = fake.base.clone();
        r.cfg.speech.eleven.voice = "AnnaID".into();
        let mut reads = node(1, NodeMode::Audio, "안녕하세요", &[]);
        reads.tts_engine = crate::speech::TtsEngine::ElevenLabs;
        let refused = go(&r, vec![reads.clone()]).expect_err("no key").message;
        assert!(refused.contains("API 키가 없습니다"), "{refused}");
        assert!(fake.requests().is_empty());
        r.cfg.speech.eleven.api_key = "K-1".into();
        let got = go(&r, vec![reads]).unwrap();
        assert_eq!(
            fake.paths(),
            ["POST /v1/text-to-speech/AnnaID?output_format=pcm_24000"]
        );
        assert!((got.cost.unwrap() - 0.08 * 5.0 / 1000.0).abs() < 1e-9);
        let gone = |text: &str| {
            let file = text.rsplit("] ").next().unwrap().trim().to_string();
            assert!(std::path::Path::new(&file).is_file(), "{text}");
            let _ = std::fs::remove_file(file);
        };
        gone(&got.text);
        // What it reads, where its words say.
        let script = node(1, NodeMode::Template, "오늘의 소식", &[]);
        let mut reads = node(2, NodeMode::Audio, "안녕. {{1}} 끝.", &[1]);
        reads.tts_engine = crate::speech::TtsEngine::ElevenLabs;
        gone(&go(&r, vec![script.clone(), reads.clone()]).unwrap().text);
        assert_eq!(fake.requests()[1].json()["text"], "안녕. 오늘의 소식 끝.");
        reads.prompt = "{{3}}".into();
        let refused = go(&r, vec![script, reads]).expect_err("no such input");
        assert!(refused.message.contains("{{3}}"), "{}", refused.message);
        assert_eq!(fake.requests().len(), 2);
    }

    /// C1: what its own provider cannot do goes on down the node's fallback chain, past the
    /// steps this PC has no key for, and is billed at the model that answered.
    #[test]
    fn a_sub_canvas_goes_down_the_fallback_chain() {
        use crate::node::Fallback;
        let refuses = || {
            Scripted::new(|_| {
                Err(crate::llm::LlmError::Spent(
                    Box::new(crate::llm::LlmError::Api(403, "no access".into())),
                    paid("").usage.unwrap(),
                ))
            })
        };
        let (claude, gemini) = (refuses(), Scripted::new(|_| Ok(paid("대신한 답"))));
        let mut r = runner();
        r.clients.insert(Provider::Claude, claude.clone());
        r.clients.insert(Provider::Gemini, gemini.clone());
        r.ready = [Provider::Claude, Provider::Gemini].into();
        let step = |provider, model: &str| Fallback {
            provider,
            model: Some(model.into()),
        };
        let mut n = node(1, NodeMode::Normal, "질문", &[]);
        n.provider = Some(Provider::Claude);
        n.model = Some("claude-opus-5-6".into());
        n.fallbacks = vec![
            step(Provider::OpenAi, "gpt-x"),
            step(Provider::Gemini, "gemini-3.5-flash-lite"),
        ];
        let out = go(&r, vec![n.clone()]).unwrap();
        assert_eq!(out.text, "대신한 답");
        assert_eq!(out.model, "gemini-3.5-flash-lite");
        assert_eq!(
            gemini.seen.lock().unwrap()[0].model,
            "gemini-3.5-flash-lite"
        );
        let price = |model: &str| {
            crate::pricing::cost(model, &paid("").usage.unwrap(), chrono::Utc::now()).unwrap()
        };
        let want = price("claude-opus-5-6") + price("gemini-3.5-flash-lite");
        assert!((out.cost.unwrap() - want).abs() < 1e-9, "{:?}", out.cost);

        // Every step refuses: the bill of each, at its own price.
        r.clients.insert(Provider::Gemini, refuses());
        let e = go(&r, vec![n.clone()]).err().unwrap();
        assert!((e.cost.unwrap() - want).abs() < 1e-9, "{:?}", e.cost);
        assert_eq!(e.usage.unwrap().output, 2_000);

        // A node that stays on this PC does not go out by itself.
        n.provider = Some(Provider::Local);
        r.clients.insert(Provider::Local, refuses());
        r.clients.insert(Provider::Gemini, gemini.clone());
        let before = gemini.calls();
        assert!(go(&r, vec![n.clone()]).is_err());
        assert_eq!(gemini.calls(), before);
        n.fallback_cloud = true;
        assert!(go(&r, vec![n]).is_ok());
    }

    /// A judge's answer for as many candidates as it was shown, all with `score`.
    fn graded(req: &LlmRequest, score: f64) -> String {
        let n = req.context.len();
        let scores: Vec<_> = (1..=n)
            .map(|i| serde_json::json!({"candidate": i, "reason": "더 짧게", "score": score}))
            .collect();
        serde_json::json!({"analysis": "길다", "scores": scores, "winner": 1}).to_string()
    }

    /// C1: a judge below its pass mark sends its input back with its words, once for each
    /// of its rounds, and what reads the same input waits for the last answer.
    #[test]
    fn a_judge_in_a_sub_canvas_sends_its_inputs_back() {
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = asked.clone();
        // Marks 3 the first time and 9 the second.
        let client = Scripted::new(move |req| {
            Ok(paid(if req.json_schema.is_some() {
                let first = count.fetch_add(1, Ordering::SeqCst) == 0;
                graded(req, if first { 3.0 } else { 9.0 })
            } else if req.context.iter().any(|b| b.source == "judge:feedback") {
                "고친 답".into()
            } else {
                "첫 답".to_string()
            }))
        });
        let mut r = runner();
        r.limit = 4;
        r.clients.insert(Provider::Mock, client.clone());
        let mut judge = node(2, NodeMode::Judge, "짧은가", &[1]);
        judge.pass_score = 8.0;
        judge.retries = 2;
        let nodes = vec![
            node(1, NodeMode::Normal, "써", &[]),
            judge.clone(),
            node(3, NodeMode::Template, "읽음: {{1}}", &[1]),
        ];
        let out = go(&r, nodes.clone()).unwrap();
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        assert_eq!(client.calls(), 4, "two answers and two verdicts");
        assert_eq!(out.usage.unwrap().output, 4_000, "every round is billed");
        assert!(out.text.contains("읽음: 고친 답"), "{}", out.text);
        let second = client.seen.lock().unwrap()[2].clone();
        assert!(second.prompt.contains("improved, complete answer"));
        let heard = |what: &str| {
            let block = second.context.iter().find(|b| b.source == what).unwrap();
            block.text.clone()
        };
        assert_eq!(heard("judge:previous-answer"), "첫 답");
        assert!(heard("judge:feedback").contains("더 짧게"));

        // Never good enough: as many rounds as it has, and the canvas still ends.
        let strict = Scripted::new(|req| {
            Ok(paid(if req.json_schema.is_some() {
                graded(req, 1.0)
            } else {
                "답".into()
            }))
        });
        r.clients.insert(Provider::Mock, strict.clone());
        let out = go(&r, nodes.clone()).unwrap();
        assert_eq!(strict.calls(), 6, "three rounds of two calls");
        assert!(out.text.contains("읽음: 답"), "{}", out.text);

        // Two judges of one answer, one node at a time: both have their rounds.
        r.limit = 1;
        r.one_per_group = true;
        let strict = Scripted::new(|req| {
            Ok(paid(if req.json_schema.is_some() {
                graded(req, 1.0)
            } else {
                "답".into()
            }))
        });
        r.clients.insert(Provider::Mock, strict.clone());
        let mut other = judge.clone();
        (judge.retries, other.retries) = (1, 1);
        other.id = 4;
        other.title = "n4".into();
        let nodes = vec![nodes[0].clone(), judge, other, nodes[2].clone()];
        assert!(go(&r, nodes).is_ok());
        assert_eq!(
            strict.calls(),
            3 + 4,
            "an answer and its redos, two verdicts each"
        );
    }

    /// A4 in a sub-canvas: a judge does not send back an agent whose tools may have changed
    /// something, unless the agent's own retries say it may. One that only read goes again.
    #[test]
    fn a_judge_in_a_sub_canvas_leaves_an_agent_that_acted() {
        let runs = |tool: &'static str, retries: Option<u32>| {
            let steps = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let n = steps.clone();
            let client = Scripted::new(move |req| {
                Ok(paid(if req.json_schema.is_some() {
                    graded(req, 1.0)
                } else if n.fetch_add(1, Ordering::SeqCst).is_multiple_of(2) {
                    // `remember` is not offered here: what it would do is not known.
                    serde_json::json!({"action": "tool", "server": "memory", "tool": tool,
                        "arguments": {"what": "*"}})
                    .to_string()
                } else {
                    r#"{"action":"done","answer":"끝"}"#.to_string()
                }))
            });
            let mut r = runner();
            r.clients.insert(Provider::Mock, client);
            r.memory = file_memory(&[crate::memory::MemoryItem {
                key: "선호".into(),
                text: "짧게 쓴다".into(),
                ..Default::default()
            }]);
            let mut agent = node(1, NodeMode::Agent, "해", &[]);
            agent.agent_memory = true;
            agent.auto_retries = retries;
            let mut judge = node(2, NodeMode::Judge, "", &[1]);
            judge.pass_score = 8.0;
            judge.retries = 1;
            go(&r, vec![agent, judge]).unwrap();
            steps.load(Ordering::SeqCst) / 2
        };
        assert_eq!(runs("recall", None), 2, "it only read");
        assert_eq!(runs("remember", None), 1, "its tools ran a second time");
        assert_eq!(runs("remember", Some(1)), 2, "its own setting says it may");
    }

    /// C1: with "raise the model" the next step of the chain answers the second round, and a
    /// second round that fails leaves the first answer and its verdict.
    #[test]
    fn a_judge_in_a_sub_canvas_raises_the_model() {
        let first = Scripted::new(|req| {
            Ok(paid(if req.json_schema.is_some() {
                let better = req.context[0].text.contains("큰 모델");
                graded(req, if better { 9.0 } else { 2.0 })
            } else {
                "작은 모델".into()
            }))
        });
        let mut r = runner();
        r.clients.insert(Provider::Mock, first.clone());
        r.clients
            .insert(Provider::Claude, Scripted::new(|_| Ok(paid("큰 모델"))));
        r.ready = [Provider::Claude].into();
        let mut a = node(1, NodeMode::Normal, "써", &[]);
        a.fallback_cloud = true;
        a.auto_retries = Some(0);
        a.fallbacks = vec![crate::node::Fallback {
            provider: Provider::Claude,
            model: Some("claude-opus-5-6".into()),
        }];
        let mut judge = node(2, NodeMode::Judge, "", &[1]);
        judge.pass_score = 8.0;
        judge.retries = 1;
        judge.escalate = true;
        let end = node(3, NodeMode::Template, "{{1}}", &[1]);
        let nodes = vec![a, judge, end];
        assert!(
            go(&r, nodes.clone())
                .unwrap()
                .text
                .contains("## n3\n큰 모델")
        );
        r.clients.insert(
            Provider::Claude,
            Scripted::new(|_| Err(crate::llm::LlmError::Api(400, "bad".into()))),
        );
        let out = go(&r, nodes).unwrap();
        assert!(out.text.contains("## n3\n작은 모델"), "{}", out.text);
        assert!(out.text.contains("\"score\": 2"), "{}", out.text);
    }

    /// C1: an agent with only skills, or only the canvas's memory, has something to work
    /// with; its memory can be read and not written.
    #[test]
    fn an_agent_in_a_sub_canvas_has_its_skills_and_memory() {
        let step = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let n = step.clone();
        let client = Scripted::new(move |_| {
            let call = |server: &str, tool: &str, args: serde_json::Value| {
                serde_json::json!({"action": "tool", "server": server, "tool": tool,
                    "arguments": args})
                .to_string()
            };
            Ok(paid(match n.fetch_add(1, Ordering::SeqCst) {
                0 => call("memory", "recall", serde_json::json!({"what": "*"})),
                1 => call(
                    "skills",
                    "activate_skill",
                    serde_json::json!({"name": "brief"}),
                ),
                2 => call(
                    "memory",
                    "remember",
                    serde_json::json!({"key": "k", "text": "t"}),
                ),
                _ => r#"{"action":"done","answer":"끝"}"#.to_string(),
            }))
        });
        let mut r = runner();
        r.clients.insert(Provider::Mock, client.clone());
        let mut a = node(1, NodeMode::Agent, "해", &[]);
        a.max_steps = 6;
        assert!(go(&r, vec![a.clone()]).is_err(), "nothing to work with");
        assert_eq!(client.calls(), 0);
        a.agent_memory = true;
        r.memory = file_memory(&[crate::memory::MemoryItem {
            key: "선호".into(),
            text: "짧게 쓴다".into(),
            ..Default::default()
        }]);
        let dir = crate::store::TestDir::new("sub_skill");
        let folder = dir.path().join("brief");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("SKILL.md"),
            "---\nname: brief\ndescription: short notes\n---\nWrite three lines.",
        )
        .unwrap();
        r.offered = vec![crate::skills::load_skill(
            &folder,
            crate::skills::Origin::App,
        )];
        let out = go(&r, vec![a]).unwrap();
        assert!(
            out.text.contains("끝") && out.text.contains("brief"),
            "{}",
            out.text
        );
        let seen = client.seen.lock().unwrap();
        let all = |i: usize| format!("{:?}", seen[i]);
        assert!(
            all(0).contains("recall") && !all(0).contains("remember"),
            "{}",
            all(0)
        );
        assert!(all(1).contains("짧게 쓴다"), "{}", all(1));
        assert!(all(2).contains("Write three lines."), "{}", all(2));
        assert!(
            all(3).contains("not available") || all(3).contains("only be read"),
            "{}",
            all(3)
        );
    }

    /// C1: a call that ran out of time is tried again with twice the time, as on the canvas.
    #[test]
    fn a_timed_out_call_in_a_sub_canvas_gets_more_time() {
        let limits = Arc::new(Mutex::new(Vec::new()));
        let kept = limits.clone();
        let client: Arc<dyn LlmClient> = Scripted::new(|req| {
            if req.model == "slow" {
                return Err(crate::llm::LlmError::Timeout);
            }
            Ok(paid("답"))
        });
        let mut r = runner();
        r.cfg.timeout_secs = 40;
        r.clients.insert(Provider::Mock, client.clone());
        r.timed = Some(Arc::new(move |_, limit| {
            kept.lock().unwrap().push(limit.as_secs());
            client.clone()
        }));
        let mut n = node(1, NodeMode::Normal, "써", &[]);
        n.model = Some("slow".into());
        n.auto_retries = Some(1);
        assert!(go(&r, vec![n.clone()]).is_err());
        assert_eq!(
            *limits.lock().unwrap(),
            [80],
            "the first ran with the usual 40"
        );
        limits.lock().unwrap().clear();
        n.timeout_secs = Some(25);
        assert!(go(&r, vec![n]).is_err());
        assert_eq!(*limits.lock().unwrap(), [25, 50]);
    }

    /// C2: what cannot run here is told before anything runs, in the canvases inside too; a
    /// card with nothing to run is left out, as on the canvas.
    #[test]
    fn a_sub_canvas_refuses_before_it_pays() {
        let client = Scripted::new(|_| Ok(paid("답")));
        let mut r = runner();
        r.clients.insert(Provider::Mock, client.clone());
        let first = node(1, NodeMode::Normal, "써", &[]);
        let mut gnani = node(2, NodeMode::Audio, "읽어", &[1]);
        gnani.tts_engine = crate::speech::TtsEngine::Gnani;
        let mut boxed = node(2, NodeMode::Normal, "표", &[1]);
        boxed.hosted_skills = vec!["pptx".into()];
        let dir = crate::store::TestDir::new("sub_refuse");
        let inner = dir.path().join("inner.json");
        let doc = crate::store::StoredDoc {
            nodes: vec![node(1, NodeMode::Approve, "", &[])],
            next_id: 2,
            ..Default::default()
        };
        std::fs::write(&inner, doc.to_json().unwrap()).unwrap();
        let mut nested = node(2, NodeMode::SubCanvas, "{{var.where}}", &[1]);
        r.vars = vec![RunVar {
            name: "where".into(),
            value: inner.display().to_string(),
        }];
        for last in [
            node(2, NodeMode::Transcribe, "", &[1]),
            gnani,
            boxed,
            nested.clone(),
        ] {
            let mode = last.mode;
            let e = go(&r, vec![first.clone(), last]).err().unwrap();
            assert_eq!(client.calls(), 0, "{mode:?} was found after a call: {e}");
            assert!(e.usage.is_none());
        }
        // Off, or with nothing to run, it is no part of the canvas.
        nested.enabled = false;
        assert!(go(&r, vec![first.clone(), nested]).is_ok());
        let empty = node(2, NodeMode::Normal, " ", &[1]);
        assert_eq!(go(&r, vec![first, empty]).unwrap().text, "답");
    }

    /// C3: a node starts when its own inputs end, not when everything beside them does.
    #[test]
    fn a_slow_node_holds_back_only_what_reads_it() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let ended = order.clone();
        let client = Scripted::new(move |req| {
            let slow = req.prompt == "느림";
            std::thread::sleep(Duration::from_millis(if slow { 700 } else { 10 }));
            ended.lock().unwrap().push(req.prompt.clone());
            Ok(paid("답"))
        });
        let mut r = runner();
        r.limit = 2;
        r.clients.insert(Provider::Mock, client);
        let nodes = vec![
            node(1, NodeMode::Normal, "느림", &[]),
            node(2, NodeMode::Normal, "a", &[]),
            node(3, NodeMode::Normal, "b", &[2]),
            node(4, NodeMode::Normal, "c", &[3]),
        ];
        go(&r, nodes).unwrap();
        assert_eq!(*order.lock().unwrap(), ["a", "b", "c", "느림"]);
    }

    /// C3: free pictures stand in their own line: they take no place of the others, and no
    /// more of them wait than may run at once.
    #[test]
    fn free_pictures_take_no_place_in_a_sub_canvas() {
        let mut nodes: Vec<PromptNode> = (1..=5)
            .map(|id| node(id, NodeMode::Image, "그림", &[]))
            .collect();
        assert!(
            nodes.iter().all(stands_apart),
            "the free service by default"
        );
        nodes.extend((6..=8).map(|id| node(id, NodeMode::Normal, "글", &[])));
        // Saved to run one at a time, nothing runs beside a picture, nor a picture beside.
        for (limit, want) in [(2, &[1, 2, 3, 6, 7][..]), (1, &[1])] {
            let mut r = runner();
            r.cfg.max_concurrent = 3;
            r.limit = limit;
            let mut run = Run::new(&r, nodes.clone(), (1..=8).collect(), "");
            let mut started = Vec::new();
            while let Some((id, _, _)) = run.next() {
                run.sched.start(id);
                let apart = stands_apart(run.node(id).unwrap());
                run.at_work.insert(id, apart);
                started.push(id);
            }
            assert_eq!(started, want, "limit {limit}");
        }
    }

    /// 12-24: sandbox skills left over on a node whose mode leaves them out stop nothing, at
    /// the start or at its turn.
    #[test]
    fn leftover_sandbox_skills_stop_no_sub_canvas() {
        let mut r = runner();
        r.clients
            .insert(Provider::Mock, Scripted::new(|_| Ok(paid("답"))));
        let mut each = node(2, NodeMode::Map, "{{item}}", &[1]);
        each.hosted_skills = vec!["pptx".into()];
        let list = node(1, NodeMode::Template, "가\n나", &[]);
        let out = go(&r, vec![list, each]).unwrap();
        assert!(out.text.contains("답"), "{}", out.text);
    }

    /// C3: a canvas with nothing that goes out keeps no place of the run; one that does, or
    /// that runs another canvas, keeps one while it works.
    #[test]
    fn a_canvas_of_local_steps_keeps_no_place() {
        let flow = crate::flow::Flow::default();
        let local = node(1, NodeMode::Template, "글", &[]);
        let mut cloud = node(1, NodeMode::Normal, "써", &[]);
        cloud.provider = Some(Provider::Claude);
        let mut off = cloud.clone();
        (off.id, off.enabled) = (2, false);
        let inner = node(1, NodeMode::SubCanvas, "C:/no/such.json", &[]);
        for (nodes, held) in [
            (vec![local.clone()], 0),
            (vec![local.clone(), off], 0),
            (vec![cloud], 1),
            (vec![inner], 1),
        ] {
            let mut r = runner();
            r.seat = flow.seat(5, false);
            r.clients
                .insert(Provider::Claude, Scripted::new(|_| Ok(paid("답"))));
            let mode = nodes[0].mode;
            let _ = go(&r, nodes);
            assert_eq!(flow.held_by(5).len(), held, "{mode:?}");
        }
    }

    /// C3: sub-canvases that run side by side share the run's limits, and so does the canvas
    /// they are on; the money too.
    #[test]
    fn sub_canvases_share_the_limits_of_the_run() {
        let flow = crate::flow::Flow::default();
        let (now, most) = (Arc::new(Mutex::new(0usize)), Arc::new(Mutex::new(0usize)));
        let (n, m) = (now.clone(), most.clone());
        let client = Scripted::new(move |_| {
            {
                let mut now = n.lock().unwrap();
                *now += 1;
                let mut most = m.lock().unwrap();
                *most = (*most).max(*now);
            }
            std::thread::sleep(Duration::from_millis(30));
            *n.lock().unwrap() -= 1;
            Ok(paid("답"))
        });
        let mut base = runner();
        base.limit = 4;
        base.default_provider = Provider::Claude;
        base.cfg.max_concurrent = 3;
        base.cfg.provider_concurrent = 8;
        base.clients.insert(Provider::Claude, client.clone());
        let nodes: Vec<PromptNode> = (1..=5)
            .map(|id| node(id, NodeMode::Normal, "써", &[]))
            .collect();
        let both = |flow: &crate::flow::Flow, base: &SubRunner| {
            // Both have their places before either starts: the canvas starts a sub-canvas
            // only when there is one for it.
            let runners: Vec<SubRunner> = (1..=2)
                .map(|at| SubRunner {
                    seat: flow.seat(at, false),
                    ..base.clone()
                })
                .collect();
            std::thread::scope(|s| {
                for r in runners {
                    let nodes = nodes.clone();
                    s.spawn(move || go(&r, nodes).map(|_| ()).ok());
                }
            });
        };
        both(&flow, &base);
        assert_eq!(client.calls(), 10);
        assert_eq!(
            *most.lock().unwrap(),
            3,
            "more at once than the run may have"
        );
        assert!(!flow.in_use());

        // One call at a time to the provider.
        *most.lock().unwrap() = 0;
        base.cfg.provider_concurrent = 1;
        both(&flow, &base);
        assert_eq!(*most.lock().unwrap(), 1);

        // 2,000 of the run's 3,000 tokens are left, and a call takes a thousand: two calls
        // over both, though one of them ends before the other.
        base.cfg.budget_tokens = 3_000;
        flow.new_run();
        flow.tell_spent(0.0, 1_000);
        let before = client.calls();
        both(&flow, &base);
        assert_eq!(client.calls() - before, 2);
        let mut r = base.clone();
        r.seat = flow.seat(3, false);
        flow.tell_spent(0.0, 3_000);
        let e = go(&r, nodes.clone()).err().unwrap();
        assert!(e.contains("토큰 상한"), "{e}");
    }
}
