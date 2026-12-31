//! Background job execution: LLM, agents, MCP, and batches.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crate::agent::{AgentTool, McpBackend, ToolRule, run_agent};
use crate::i18n::{Lang, t, translated};
use crate::llm::{
    ClaudeClient, ContextBlock, GeminiClient, LlmClient, LlmError, LlmRequest, MetaClient,
    MockClient,
};
use crate::mcp::{McpClient, McpError, McpTool};
use crate::media::MediaKind;
use crate::node::{
    NodeMode, PromptNode, ancestor_context, find_free_spot, runnable_ids, runnable_subset,
    topo_order,
};
use crate::retry::Passing as _;
use crate::state::{App, BatchScope, BatchState};
use crate::store::{Provider, RunMode};

/// Background job failure reason. Categorized by kind instead of raw strings,
/// for display messages and retry decisions.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum JobError {
    /// API key is empty or not configured.
    MissingKey,
    /// Network/HTTP failure (may include a status code).
    Network(String),
    /// Server returned an error code.
    ApiStatus(u16, String),
    /// Rate limited or overloaded, with the seconds the server asked to wait.
    Throttled(u16, String, u64),
    /// A person rejected it at an approval.
    Rejected,
    /// Response parsing failed.
    Parse(String),
    /// The output limit ran out before any answer (thinking used it); the tokens it used.
    NoAnswer(String, Option<crate::llm::Usage>),
    /// The model declined, or a filter stopped the answer.
    Refused(String),
    /// Timed out.
    Timeout,
    /// Cancelled by the user.
    Cancelled,
    /// MCP server/tool problem.
    Mcp(String),
    /// Other.
    Other(String),
    /// A failure after calls that were billed (an agent's earlier steps): the error, and
    /// what those calls used. Taken apart when the result is metered.
    Spent(Box<JobError>, crate::llm::Usage),
    /// `Spent` for calls to several models (a sub-canvas), already priced call by call:
    /// priced again at the node's own model, an Opus call cost a Haiku price.
    SpentPriced(Box<JobError>, crate::llm::Usage, Option<f64>),
}

impl JobError {
    /// Converts to a display message.
    pub(crate) fn display(&self, lang: Lang) -> String {
        match self {
            JobError::Spent(inner, _) | JobError::SpentPriced(inner, _, _) => inner.display(lang),
            JobError::MissingKey => {
                t(lang, "API 키가 없습니다. 설정에서 키를 입력하세요.").to_string()
            }
            JobError::Network(e) => {
                t(lang, "네트워크 오류: {e}").replace("{e}", &translated(lang, e))
            }
            JobError::ApiStatus(code, body)
                if crate::retry::wrong_key(body) && !crate::retry::hinted(body) =>
            {
                t(
                    lang,
                    "API 키가 맞지 않습니다 (서버 응답 {code}). AI·키 설정에서 키를 확인하세요.",
                )
                .replace("{code}", &code.to_string())
            }
            JobError::ApiStatus(code, body) | JobError::Throttled(code, body, _) => {
                // The body is the server's, or the app's hint before it ("RTZR 사용량 한도를
                // 넘었습니다 (…)"), which reads in the screen's language.
                t(lang, "서버 오류 {code}: {body}")
                    .replace("{code}", &code.to_string())
                    .replace("{body}", &shorten(&translated(lang, body), 200))
            }
            JobError::Rejected => t(lang, "사람이 거절했습니다.").to_string(),
            JobError::Parse(e) | JobError::Refused(e) => {
                t(lang, "응답 해석 실패: {e}").replace("{e}", &translated(lang, e))
            }
            JobError::NoAnswer(e, usage) => {
                let mut msg = t(lang, "응답 해석 실패: {e}").replace("{e}", &translated(lang, e));
                if let Some(u) = usage {
                    msg.push_str(
                        &t(lang, " (출력 {n}토큰을 쓰고도 답이 없었습니다)")
                            .replace("{n}", &u.output.to_string()),
                    );
                }
                msg
            }
            JobError::Timeout => t(lang, "제한 시간 초과. 다시 실행하세요.").to_string(),
            JobError::Cancelled => t(lang, "취소됨.").to_string(),
            JobError::Mcp(e) => t(lang, "MCP 오류: {e}").replace("{e}", &translated(lang, e)),
            JobError::Other(e) => translated(lang, e),
        }
    }
    /// Checks whether this is a transient failure that may succeed on retry: the network,
    /// a time-out, a rate limit (429), a request time-out (408) or a server error (5xx).
    /// What a trace says of it when contents stay here: the kind. The words of the others can
    /// hold what a node printed, or a server's answer.
    pub(crate) fn kind_word(&self, lang: Lang) -> String {
        match self {
            JobError::Spent(inner, _) | JobError::SpentPriced(inner, _, _) => inner.kind_word(lang),
            JobError::MissingKey | JobError::Timeout | JobError::Cancelled | JobError::Rejected => {
                self.display(lang)
            }
            JobError::ApiStatus(code, _) | JobError::Throttled(code, _, _) => {
                format!("http_{code}")
            }
            JobError::Network(_) => "network_error".to_string(),
            JobError::Parse(_) => "parse_error".to_string(),
            JobError::NoAnswer(..) => "no_answer".to_string(),
            JobError::Refused(_) => "refused".to_string(),
            JobError::Mcp(_) => "mcp_error".to_string(),
            JobError::Other(_) => "node_error".to_string(),
        }
    }

    pub(crate) fn is_retryable(&self) -> bool {
        if let JobError::Spent(inner, _) | JobError::SpentPriced(inner, _, _) = self {
            return inner.is_retryable();
        }
        matches!(self, JobError::Timeout) || self.passes().is_some()
    }

    /// The answer did not come in time. What was asked for may have been done and billed.
    pub(crate) fn timed_out(&self) -> bool {
        match self {
            JobError::Spent(inner, _) | JobError::SpentPriced(inner, _, _) => inner.timed_out(),
            _ => matches!(self, JobError::Timeout),
        }
    }

    /// A rate limit or an overload, whether or not the server said how long to wait: no fault
    /// of the request, and the same for every request to that provider. Only a `Retry-After`
    /// told it, so a limit answered without one got neither the extra tries nor the pause of
    /// its provider's other nodes.
    pub(crate) fn throttled(&self) -> bool {
        match self {
            JobError::Spent(inner, _) | JobError::SpentPriced(inner, _, _) => inner.throttled(),
            JobError::Throttled(..) => self.passes().is_some(),
            JobError::ApiStatus(429 | 529, _) => self.passes().is_some(),
            _ => false,
        }
    }

    /// A failure another provider may not have: no balance or spend left, no key or a
    /// refused key, a model that is gone, a refusal, or (once its own retries are used
    /// up) a provider still overloaded or unreachable. Not a cancel, a person's rejection,
    /// a time-out (the request may have been taken and billed) or a malformed request.
    pub(crate) fn falls_back(&self) -> bool {
        match self {
            JobError::Spent(inner, _) | JobError::SpentPriced(inner, _, _) => inner.falls_back(),
            // Every provider's refusal, not only the one worded "(refusal)" (12-22, R24).
            JobError::Refused(_) => true,
            JobError::MissingKey | JobError::Network(_) | JobError::Throttled(..) => true,
            JobError::ApiStatus(401 | 402 | 403 | 404 | 408 | 429 | 500..=599, _) => true,
            JobError::ApiStatus(_, body) => {
                crate::retry::spent_up(body) || crate::retry::wrong_key(body)
            }
            JobError::Parse(msg) => msg.contains("(refusal)"),
            _ => false,
        }
    }

    /// What it was billed all the same (`SpentPriced` has its own price).
    pub(crate) fn billed(&self) -> Option<crate::llm::Usage> {
        match self {
            // The call it failed on can have been billed too (thinking used up
            // max_tokens): its tokens are in the error, not in the steps before it.
            JobError::Spent(inner, used) => {
                let mut used = *used;
                if let Some(last) = inner.billed() {
                    used.add(&last);
                }
                Some(used)
            }
            JobError::NoAnswer(_, used) => *used,
            _ => None,
        }
    }

    /// The error with calls that were billed before it.
    pub(crate) fn after(self, used: Option<crate::llm::Usage>) -> JobError {
        match (self, used) {
            (JobError::Spent(inner, own), Some(mut used)) => {
                used.add(&own);
                JobError::Spent(inner, used)
            }
            (e, Some(used)) => JobError::Spent(Box::new(e), used),
            (e, None) => e,
        }
    }

    /// Seconds the server asked to wait before the next try.
    pub(crate) fn retry_after(&self) -> Option<u64> {
        match self {
            JobError::Spent(inner, _) | JobError::SpentPriced(inner, _, _) => inner.retry_after(),
            JobError::Throttled(_, _, secs) => Some(*secs),
            _ => None,
        }
    }
}

/// Idempotency keys remembered (with the run each started).
const HOOK_KEYS: usize = 200;

/// Tries a rate-limited call gets on top of the node's own retry count. Nothing is billed for
/// them, and with thousands of nodes one meets the limit several times by chance.
pub(crate) const THROTTLE_EXTRA_TRIES: u32 = 4;
/// Marks a replay key that knows all a node's answer depends on (`App::replay_keys`).
const REPLAY_KEY: &str = "2:";

/// Link levels above which a discount run asks again (each level is a batch of its own).
pub(crate) const DISCOUNT_DEEP_LEVELS: usize = 10;

/// A running batch's record is written at most this often while nodes end (it is also
/// written at the start, when a batch is handed in and at the end).
pub(crate) const RECORD_EVERY: Duration = Duration::from_secs(1);

impl JobError {
    /// An agent run's failure: the model's own error when a call failed (so it falls back
    /// or is retried as any node), with the tokens the run used.
    pub(crate) fn from_agent(f: crate::agent::AgentFailure) -> JobError {
        if f.message == "취소됨" {
            // The steps before it were billed.
            return JobError::Cancelled.after(f.usage);
        }
        // After a tool ran, the model's error stays text: a fallback or a retry starts the
        // run over, and the tools would write or send a second time.
        let base = match f.llm {
            Some(e) if !f.acted => JobError::from(e),
            // The text keeps what the failed call was billed.
            Some(e) => {
                let last = JobError::from(e).billed();
                JobError::Other(f.message).after(last)
            }
            None => JobError::Other(f.message),
        };
        base.after(f.usage)
    }
}

impl From<LlmError> for JobError {
    fn from(e: LlmError) -> Self {
        match e {
            LlmError::EmptyPrompt => JobError::Other("프롬프트가 비어 있습니다".to_string()),
            LlmError::MissingKey => JobError::MissingKey,
            LlmError::Timeout => JobError::Timeout,
            LlmError::Transport(msg) => JobError::Network(msg),
            LlmError::Api(status, msg) => JobError::ApiStatus(status, msg),
            LlmError::Throttled(status, msg, secs) => JobError::Throttled(status, msg, secs),
            LlmError::BadResponse(msg) => JobError::Parse(msg),
            LlmError::NoAnswer(msg, usage) => JobError::NoAnswer(msg, usage),
            LlmError::Refused(msg) => JobError::Refused(msg),
            LlmError::LookUp(msg) => JobError::Other(msg),
            LlmError::Spent(e, usage) => JobError::from(*e).after(Some(usage)),
            LlmError::Cancelled => JobError::Cancelled,
        }
    }
}

impl From<McpError> for JobError {
    fn from(e: McpError) -> Self {
        match e {
            McpError::Timeout => JobError::Timeout,
            other => JobError::Mcp(other.to_string()),
        }
    }
}

/// Current unix time in milliseconds. Avoids media filename collisions.
fn unix_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Answered on this PC, which costs nothing. A sub-canvas may have asked others too.
fn made_here(node: &PromptNode) -> bool {
    node.made_by == Some(Provider::Local) && node.mode != NodeMode::SubCanvas
}

/// "토큰 1,234→56 tok · $0.0123" over the given nodes' last runs; None when none reported
/// usage. The cost covers only priced models and says so when some were not.
pub(crate) fn usage_summary(lang: Lang, nodes: &[PromptNode], ids: &[usize]) -> Option<String> {
    let mut total = crate::llm::Usage::default();
    let mut cost = 0.0;
    let (mut any, mut unpriced) = (false, false);
    // A set: `ids.contains` per node was 500 x 500 a frame.
    let ids: std::collections::HashSet<usize> = ids.iter().copied().collect();
    // A reused answer cost nothing this run: its card keeps the run that made it, whose
    // cost was shown as this run's.
    for node in nodes.iter().filter(|n| ids.contains(&n.id) && !n.reused) {
        if let Some(u) = &node.last_usage {
            any = true;
            total.add(u);
            match node.last_cost {
                Some(c) => cost += c,
                None => unpriced |= !made_here(node),
            }
        }
    }
    if !any {
        return None;
    }
    let mut out = format!(
        "{} {} · {}",
        t(lang, "토큰"),
        crate::pricing::format_tokens(&total),
        crate::pricing::format_cost(Some(cost))
    );
    if unpriced {
        out.push_str(t(lang, " (가격 미상 모델 제외)"));
    }
    Some(out)
}

/// The cost and tokens of `ids` in a few characters for a narrow header ("$12.34 · 1.1M→330K"),
/// the cost first: at the end of the long form it was what got cut off.
pub(crate) fn usage_compact(nodes: &[PromptNode], ids: &[usize]) -> Option<String> {
    let mut total = crate::llm::Usage::default();
    let mut cost = 0.0;
    let mut any = false;
    let mut unpriced = false;
    // A set: `ids.contains` per node was 500 x 500 a frame.
    let ids: std::collections::HashSet<usize> = ids.iter().copied().collect();
    // Reused answers left out, as in `usage_summary`.
    for node in nodes.iter().filter(|n| ids.contains(&n.id) && !n.reused) {
        if let Some(u) = &node.last_usage {
            any = true;
            total.add(u);
            match node.last_cost {
                Some(c) => cost += c,
                None => unpriced |= !made_here(node),
            }
        }
    }
    // A model with no price is not free: "$0.00" read as exact. "+" marks a floor.
    let money = match (unpriced, cost > 0.0) {
        (true, false) => crate::pricing::format_cost(None),
        (true, true) => format!("{}+", crate::pricing::format_cost(Some(cost))),
        (false, _) => crate::pricing::format_cost(Some(cost)),
    };
    any.then(|| {
        format!(
            "{} · {}→{}",
            money,
            short_count(total.prompt()),
            short_count(total.output)
        )
    })
}

/// What became of a laid plan's links to the cards that were there.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PlanLinks {
    /// Links made, as (from, to).
    pub(crate) made: Vec<(usize, usize)>,
    /// Links cut: a new node went between the two.
    pub(crate) cut: Vec<(usize, usize)>,
    /// Links left out, which would have closed a loop.
    pub(crate) skipped: usize,
}

/// Links the nodes of `plan`, in `nodes` as `ids`, to each other and to the cards they
/// extend.
pub(crate) fn link_plan(
    nodes: &mut [PromptNode],
    plan: &crate::blueprint::BlueprintPlan,
    ids: &[usize],
) -> PlanLinks {
    let mut out = PlanLinks::default();
    // Input links: converts plan indexes to real ids. Only earlier nodes are referenced, so
    // no cycles.
    for (i, spec) in plan.nodes.iter().enumerate() {
        let dst = ids[i];
        for &src_idx in &spec.inputs {
            let src = ids[src_idx];
            let from_branch = plan.nodes[src_idx].mode == NodeMode::Branch;
            if let Some(node) = nodes.iter_mut().find(|n| n.id == dst) {
                node.add_input(src);
                if let (true, Some(b)) = (from_branch, &spec.branch) {
                    node.input_branch.insert(src, b.clone());
                }
            }
        }
    }
    // Links to the canvas nodes it extends. A new node reading A and feeding B takes the
    // place of an A→B link (inserted between them) and keeps that link's branch, so what
    // A's branch gated stays gated. A link that would close any loop is skipped.
    for (i, spec) in plan.nodes.iter().enumerate() {
        let new = ids[i];
        for &e in &spec.existing_inputs {
            let is_branch = nodes
                .iter()
                .find(|n| n.id == e)
                .map(|n| n.mode == NodeMode::Branch);
            let Some(is_branch) = is_branch else {
                continue;
            };
            // The branch this new node runs on: its own, else the one of the link it
            // replaces.
            let inherited = spec.feeds.iter().find_map(|f| {
                nodes
                    .iter()
                    .find(|n| n.id == *f)
                    .and_then(|n| n.input_branch.get(&e).cloned())
            });
            if let Some(node) = nodes.iter_mut().find(|n| n.id == new) {
                node.add_input(e);
                out.made.push((e, new));
                if is_branch && let Some(b) = spec.branch.clone().or(inherited) {
                    node.input_branch.insert(e, b);
                }
            }
        }
        for &f in &spec.feeds {
            if !nodes.iter().any(|n| n.id == f) {
                continue;
            }
            if crate::node::creates_cycle(nodes, f, new) {
                out.skipped += 1;
                continue;
            }
            if let Some(target) = nodes.iter_mut().find(|n| n.id == f) {
                target.add_input(new);
                out.made.push((new, f));
                for e in &spec.existing_inputs {
                    if target.remove_input(*e) {
                        out.cut.push((*e, f));
                    }
                }
            }
        }
    }
    out
}

/// 1234 → "1.2K", 1103508 → "1.1M".
pub(crate) fn short_count(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}K", n as f64 / 1_000.0),
        _ => format!("{:.1}M", n as f64 / 1_000_000.0),
    }
}

/// Images a node with "send images" on carries: its own card image, then each direct
/// input's, at most `MAX_IMAGES`. Unreadable or oversized files are reported.
pub(crate) fn node_images(
    node: &PromptNode,
    nodes: &[PromptNode],
) -> Result<Vec<crate::llm::ImageInput>, String> {
    load_images(&image_paths(node, nodes)?)
}

/// The files `node_images` reads.
pub(crate) fn image_paths(node: &PromptNode, nodes: &[PromptNode]) -> Result<Vec<String>, String> {
    // A picture note was linked to be seen: it goes whether or not "send images" is on.
    let notes = node.note_pictures();
    if !node.mode.traits().pictures || (!node.see_images && notes.is_empty()) {
        return Ok(Vec::new());
    }
    if notes.iter().any(|p| p.is_empty()) {
        return Err("이미지를 찾을 수 없습니다".to_string());
    }
    // A video node's own picture is the video's, which goes itself.
    let video = node.mode == NodeMode::WebVideo;
    let own = node
        .image_path
        .as_deref()
        .filter(|_| node.see_images && !video);
    let mut paths: Vec<&str> = own.into_iter().collect();
    for src in node
        .inputs
        .iter()
        .filter(|_| node.see_images)
        .filter_map(|id| nodes.iter().find(|n| n.id == *id))
    {
        if let Some(p) = src.image_path.as_deref()
            && !paths.contains(&p)
        {
            paths.push(p);
        }
    }
    for p in notes {
        if !paths.contains(&p) {
            paths.push(p);
        }
    }
    if paths.is_empty() && !video {
        return Err(
            "보낼 이미지가 없습니다. 카드에 이미지를 넣거나 이미지 노드를 연결하세요".to_string(),
        );
    }
    Ok(paths
        .into_iter()
        .take(crate::llm::MAX_IMAGES)
        .map(str::to_string)
        .collect())
}

pub(crate) fn load_images(paths: &[String]) -> Result<Vec<crate::llm::ImageInput>, String> {
    paths
        .iter()
        .map(|p| crate::llm::ImageInput::from_file(std::path::Path::new(p)))
        .collect()
}

/// What `add_attachments` says of a file that is too long.
const CUT_NOTE: &str = "첨부 '{name}'이(가) 길어 앞 {kept}자만 보냈습니다 (전체 {total}자)";

/// What is said of a file that went only in part.
pub(crate) fn cut_note(lang: Lang, cut: &crate::attach::Cut) -> String {
    t(lang, CUT_NOTE)
        .replace("{name}", &cut.name)
        .replace("{kept}", &cut.kept.to_string())
        .replace("{total}", &cut.total.to_string())
}

/// On the worker thread: reads the node's files into the request, and reports on the status
/// line any that went only in part (a shortened analysis must not pass for a whole one).
fn add_attachments(
    req: &mut LlmRequest,
    files: &[String],
    cut_note: &str,
    progress: &mpsc::Sender<String>,
) -> Result<(), JobError> {
    let cuts = crate::attach::add_to(req, files).map_err(JobError::Other)?;
    for cut in cuts {
        let _ = progress.send(
            cut_note
                .replace("{name}", &cut.name)
                .replace("{kept}", &cut.kept.to_string())
                .replace("{total}", &cut.total.to_string()),
        );
    }
    Ok(())
}

/// On the worker thread, for a data answer node: the statistics of the tables in its files
/// and direct inputs, computed here, go in ahead of the model's call. With no question the
/// model is asked for an overview (providers refuse an empty prompt).
pub(crate) fn add_data_analysis(
    lang: Lang,
    req: &mut LlmRequest,
    data: &Option<(String, Vec<crate::exec::InputDoc>)>,
    files: &[String],
) -> Result<(), JobError> {
    let Some((spec, inputs)) = data else {
        return Ok(());
    };
    let report = crate::dataprof::analyze(lang, spec, files, inputs).map_err(JobError::Other)?;
    req.context.push(ContextBlock::new("data:analysis", report));
    if req.prompt.trim().is_empty() {
        req.prompt = data_overview(lang);
    }
    Ok(())
}

/// What a data answer node with no question asks (in Korean on a Korean screen).
pub(crate) const DATA_OVERVIEW: &str =
    "이 데이터의 핵심 특징, 눈에 띄는 점, 더 살펴볼 것을 정리하세요.";

/// The overview question for the screen's language (`Lang::instruction`).
pub(crate) fn data_overview(lang: Lang) -> String {
    lang.instruction(
        DATA_OVERVIEW,
        "Sum up this data's key features, what stands out and what to look into next.",
        true,
    )
}

/// What a data answer node computes on (its prompt and direct inputs); none for others.
pub(crate) fn data_job(
    node: &PromptNode,
    nodes: &[PromptNode],
) -> Option<(String, Vec<crate::exec::InputDoc>)> {
    (node.mode == NodeMode::DataAnswer)
        .then(|| (node.prompt.clone(), crate::node::direct_inputs(node, nodes)))
}

/// Judge feedback for a node's next run: its previous answer and what to fix, as reference
/// data (the judge is a model, so its words are not instructions).
pub(crate) fn push_feedback(node: &PromptNode, context: &mut Vec<ContextBlock>) {
    if let Some(feedback) = &node.feedback {
        if !node.output.trim().is_empty() {
            context.push(ContextBlock::new(
                "judge:previous-answer",
                node.output.clone(),
            ));
        }
        context.push(ContextBlock::new("judge:feedback", feedback.clone()));
    }
}

/// The jobs holding a run slot, with the provider of each one that calls a model.
#[derive(Default)]
struct SlotsUsed {
    jobs: Vec<(usize, Option<Provider>)>,
    /// Free pictures in line (see `App::free_picture`).
    free: Vec<usize>,
    /// Which of `jobs` are sub-canvases.
    canvases: Vec<usize>,
    /// Steps of this app, which take no slot but a thread each (see `App::threads_most`).
    own: Vec<(usize, usize)>,
}

/// What one readiness pass looks up for every queued node (see `App::batch_view`).
pub(crate) struct BatchView {
    /// Node id → index in `App::nodes`.
    pos: Arc<HashMap<usize, usize>>,
    /// Queued node id → its first place in the queue.
    queue_at: HashMap<usize, usize>,
    done: HashSet<usize>,
    /// Parallel runs: queued nodes with a queued flow gate somewhere above them.
    gated: Option<HashSet<usize>>,
}

impl BatchView {
    fn node<'a>(&self, nodes: &'a [PromptNode], id: usize) -> Option<&'a PromptNode> {
        match self.pos.get(&id).and_then(|i| nodes.get(*i)) {
            Some(n) if n.id == id => Some(n),
            // The list changed since the view was built: look it up the slow way.
            _ => nodes.iter().find(|n| n.id == id),
        }
    }
}

/// The prompt of a run: with judge feedback it also asks for a revision.
#[cfg(test)]
fn feedback_prompt(node: &PromptNode) -> String {
    feedback_prompt_on(node, &node.prompt)
}

/// `feedback_prompt` on another prompt text (the prompt without its `/skill` command).
pub(crate) fn feedback_prompt_on(node: &PromptNode, prompt: &str) -> String {
    let node = &PromptNode {
        prompt: prompt.to_string(),
        ..node.clone()
    };
    if node.feedback.is_some() {
        format!(
            "{}\n\nA reviewer scored your previous answer (judge:previous-answer) and left \
             feedback (judge:feedback). Write an improved, complete answer.",
            node.prompt
        )
    } else {
        node.prompt.clone()
    }
}

/// Truncates a long error body from the front.
fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    s.chars().take(max).collect::<String>() + "…"
}

/// Background job result.
pub(crate) enum JobResult {
    Text(String),
    /// A model answer with the tokens it used (summed over every call the job made).
    Llm {
        text: String,
        usage: Option<crate::llm::Usage>,
        model: String,
    },
    /// Calls to several models (a sub-canvas), priced call by call already.
    Priced {
        text: String,
        usage: Option<crate::llm::Usage>,
        model: String,
        cost: Option<f64>,
    },
    Error(JobError),
}

impl JobResult {
    /// Result of one model call.
    pub(crate) fn from_llm(out: Result<crate::llm::LlmOutput, LlmError>, model: &str) -> JobResult {
        match out {
            Ok(out) => JobResult::Llm {
                text: out.text,
                usage: out.usage,
                model: model.to_string(),
            },
            Err(e) => JobResult::Error(JobError::from(e)),
        }
    }
}

#[derive(Clone)]
pub(crate) enum JobKind {
    Generate,
    Media {
        media: MediaKind,
    },
    Tool {
        server: String,
        tool: String,
    },
    ConnTest,
    /// External process execution (Python). Result handling matches Generate.
    Exec,
    /// Blueprint planning. Not attached to a node; polled from a separate slot.
    Blueprint,
}

pub(crate) struct PendingJob {
    pub(crate) rx: mpsc::Receiver<JobResult>,
    pub(crate) progress: Option<mpsc::Receiver<String>>,
    pub(crate) started: Instant,
    pub(crate) timeout: Duration,
    pub(crate) kind: JobKind,
    /// Raised when this job is dropped (cancel, undo, timeout) so the worker can stop its child process.
    pub(crate) cancel: Option<Arc<AtomicBool>>,
}

impl PendingJob {
    /// The job is a node's own run (not a tool call, a connection test or a plan).
    fn is_nodes_run(&self) -> bool {
        matches!(
            self.kind,
            JobKind::Generate | JobKind::Media { .. } | JobKind::Exec
        )
    }

    /// A job with no progress channel and no cancel flag.
    pub(crate) fn simple(rx: mpsc::Receiver<JobResult>, timeout: Duration) -> Self {
        Self {
            rx,
            progress: None,
            started: Instant::now(),
            timeout,
            kind: JobKind::Blueprint,
            cancel: None,
        }
    }
}

/// `spawn_job` for the other modules.
pub(crate) fn spawn_job_pub<F>(name: String, job: F) -> mpsc::Receiver<JobResult>
where
    F: FnOnce() -> JobResult + Send + 'static,
{
    spawn_job(name, job)
}

impl Drop for PendingJob {
    fn drop(&mut self) {
        if let Some(flag) = &self.cancel {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

/// A server that is connected by itself: its tries so far, when the next is due, and since
/// when it has been up.
pub(crate) struct Reconnect {
    tries: u32,
    due: Instant,
    up: Option<Instant>,
}

/// A server that stayed up this long did not fail at its start.
const SETTLED: Duration = Duration::from_secs(60);

/// How soon a second press of a button that warned must come to go ahead.
pub(crate) const PRESS_AGAIN: Duration = Duration::from_secs(6);

/// How often a run looks for a slot that nothing tells it of (`RunCtl::look_again`).
pub(crate) const LOOK_AGAIN: Duration = Duration::from_millis(200);

/// How long one frame keeps taking answers that come at once (see `App::poll_jobs`).
const INSTANT_STEPS_PER_FRAME: Duration = Duration::from_millis(4);

/// Spawns a background job on a named thread and returns the result receiver.
/// Tokens a node's attached files will roughly add: about three bytes a token, capped like
/// the text an attachment may send.
pub(crate) fn attached_tokens(paths: &[String]) -> u64 {
    paths
        .iter()
        .filter_map(|p| std::fs::metadata(p).ok())
        .map(|m| (m.len() / 3).min(400_000))
        .sum()
}

/// Thread names exist to distinguish jobs in the profiler.
/// Spawn failure is extremely rare; then only the channel closes and the poll side treats it as aborted.
/// A sub-canvas job keeps its own time limit (a node's time per node it runs); the app
/// waits this many nodes' time only to catch a job that never ends.
const SUB_TIMEOUT_BACKSTOP: u32 = 256;

/// A sub-canvas job's progress message that carries its real time limit (only its thread
/// reads the file, so only it knows): the backstop moves past it. Kept at 256 node
/// limits, it cut a night's wait for "09:00" hours before the sub-canvas's own limit.
pub(crate) const SUB_LIMIT_MARK: &str = "\u{0}sub-limit:";

/// Room past a job's own limit before the backstop gives up on its thread.
const BACKSTOP_SLACK: Duration = Duration::from_secs(60);

fn spawn_job<F>(name: String, job: F) -> mpsc::Receiver<JobResult>
where
    F: FnOnce() -> JobResult + Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    if let Err(e) = std::thread::Builder::new().name(name).spawn(move || {
        let _ = tx.send(job());
    }) {
        eprintln!("job thread spawn failed: {e}");
    }
    rx
}

/// Slow-frame detection. Only when `PC_FRAME_LOG=1`, logs frame intervals over 50ms to stderr.
/// Called at the end of every `update()`. Normally returns right after a one-time env check.
pub(crate) fn log_slow_frame(nodes: usize, pending: usize) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static ENABLED: OnceLock<bool> = OnceLock::new();
    static LAST_MS: AtomicU64 = AtomicU64::new(0);
    if !*ENABLED.get_or_init(|| std::env::var("PC_FRAME_LOG").is_ok_and(|v| v != "0")) {
        return;
    }
    let now = unix_ms() as u64;
    let prev = LAST_MS.swap(now, Ordering::Relaxed);
    if prev == 0 {
        return;
    }
    let dt = now.saturating_sub(prev);
    if dt > 50 {
        eprintln!("slow frame: {dt}ms (nodes={nodes} pending={pending})");
    }
}

/// The line a Python node's code starts with: upstream outputs as `INPUTS` (a list of
/// `{"title", "text"}`) and `INPUT` (all texts joined), read from the JSON file named by
/// `SYMPHONY_INPUTS`. One line, so tracebacks are off by just one.
pub(crate) const PY_PRELUDE: &str = r#"import json as _sc_j, os as _sc_o; INPUTS = _sc_j.load(open(_sc_o.environ["SYMPHONY_INPUTS"], encoding="utf-8")) if _sc_o.environ.get("SYMPHONY_INPUTS") else []; INPUT = "\n\n".join(i["text"] for i in INPUTS)"#;

/// Where the text that describes a script ends, when `lines[at]` starts it: the line after
/// it. None: the line is something else.
fn docstring_end(lines: &[&str], at: usize) -> Option<usize> {
    let first = lines[at].trim_start();
    let body = first.strip_prefix(['r', 'R', 'u', 'U']).unwrap_or(first);
    let marks = ["\"\"\"", "'''", "\"", "'"];
    let mark = marks.into_iter().find(|m| body.starts_with(m))?;
    let close = |text: &str| {
        let mut chars = text.char_indices();
        while let Some((i, c)) = chars.next() {
            if c == '\\' {
                chars.next();
            } else if text[i..].starts_with(mark) {
                return Some(i + mark.len());
            }
        }
        None
    };
    let mut rest = &body[mark.len()..];
    let mut end = at + 1;
    loop {
        if let Some(i) = close(rest) {
            let after = rest[i..].trim_start();
            return (after.is_empty() || after.starts_with('#')).then_some(end);
        }
        if mark.len() == 1 {
            return None;
        }
        rest = lines.get(end)?;
        end += 1;
    }
}

/// How many lines have to stay first in a script: comments, the text that describes it and
/// `from __future__` imports, over as many lines as they take (12-27, B12).
fn py_head(lines: &[&str]) -> usize {
    let mut at = 0;
    while let Some(line) = lines.get(at) {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            at += 1;
        } else if t.starts_with("from __future__") {
            let mut open = false;
            loop {
                let code = lines[at].split('#').next().unwrap_or_default().trim_end();
                open = (open || code.contains('(')) && !code.contains(')');
                at += 1;
                if at >= lines.len() || !(open || code.ends_with('\\')) {
                    break;
                }
            }
        } else if let Some(end) = docstring_end(lines, at) {
            at = end;
        } else {
            break;
        }
    }
    at
}

/// `code` with the prelude line inserted after what must stay first (`py_head`).
pub(crate) fn with_py_prelude(code: &str) -> String {
    let lines: Vec<&str> = code.lines().collect();
    let at = py_head(&lines);
    let mut out: Vec<&str> = lines[..at].to_vec();
    out.push(PY_PRELUDE);
    out.extend_from_slice(&lines[at..]);
    out.join("\n")
}

/// Runs Python code in a separate process.
/// Looks up `python` → `python3` → `py` in order and returns combined stdout/stderr.
/// The code goes through stdin (`python -`), so it is not bound by the ~32K command-line limit.
/// `inputs` (a JSON array) reaches the script through a temporary file, deleted afterwards.
/// Stops the child as soon as `cancel` is raised. Unless `env_all`, the child gets only the
/// environment Python needs to start (`python_keeps_env`), not keys sitting in the shell.
pub(crate) fn run_python(
    code: &str,
    inputs: &str,
    timeout: Duration,
    cancel: &AtomicBool,
    env_all: bool,
) -> JobResult {
    // Unique per run: two nodes of a parallel batch can start in the same millisecond, and
    // with a shared name one run deleted the other's inputs.
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let file = std::env::temp_dir().join(format!(
        "symphony-inputs-{}-{}-{}.json",
        std::process::id(),
        unix_ms(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    if let Err(e) = std::fs::write(&file, inputs) {
        return JobResult::Error(JobError::Other(format!("입력 파일을 쓰지 못했습니다: {e}")));
    }
    let code = with_py_prelude(code);
    let result = run_python_file(&code, &file, timeout, cancel, env_all);
    let _ = std::fs::remove_file(&file);
    result
}

/// Environment variables a Python node keeps when it does not get them all: what Windows
/// and Python need to start, find packages and write temp files. Names that look like a
/// secret go even when they would match.
pub(crate) fn python_keeps_env(name: &str) -> bool {
    const KEEP: &[&str] = &[
        "PATH",
        "PATHEXT",
        "SYSTEMROOT",
        "SYSTEMDRIVE",
        "WINDIR",
        "COMSPEC",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "HOMEDRIVE",
        "HOMEPATH",
        "HOME",
        "USER",
        "TMPDIR",
        "USERNAME",
        "COMPUTERNAME",
        "APPDATA",
        "LOCALAPPDATA",
        "PROGRAMDATA",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "PROGRAMW6432",
        "COMMONPROGRAMFILES",
        "COMMONPROGRAMFILES(X86)",
        "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE",
        "OS",
        "LANG",
        "LC_ALL",
        "VIRTUAL_ENV",
        "CONDA_PREFIX",
        "CONDA_DEFAULT_ENV",
    ];
    let upper = name.to_ascii_uppercase();
    (KEEP.contains(&upper.as_str()) || upper.starts_with("PYTHON"))
        && !crate::store::may_be_secret(name)
}

/// How the settings name a server's tool (`AppConfig::agent_tools`).
pub(crate) fn tool_key(server: &str, tool: &str) -> String {
    format!("{server}/{tool}")
}

fn run_python_file(
    code: &str,
    inputs: &std::path::Path,
    timeout: Duration,
    cancel: &AtomicBool,
    env_all: bool,
) -> JobResult {
    let mut last_err = String::new();
    for exe in ["python", "python3", "py"] {
        let mut cmd = std::process::Command::new(exe);
        if !env_all {
            cmd.env_clear();
            for (key, value) in std::env::vars_os() {
                if key.to_str().is_some_and(python_keeps_env) {
                    cmd.env(key, value);
                }
            }
        }
        cmd.arg("-")
            // Pipes default to the ANSI code page (cp949) on Korean Windows: force UTF-8 both ways.
            .env("PYTHONIOENCODING", "utf-8")
            .env("PYTHONUTF8", "1")
            .env("SYMPHONY_INPUTS", inputs)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        // Keeps the console window from flashing.
        #[cfg(windows)]
        let flags = crate::proctree::NO_WINDOW;
        #[cfg(not(windows))]
        let flags = 0;
        let (child, tree) = match crate::proctree::spawn_in_tree(&mut cmd, flags) {
            Ok(started) => started,
            Err(e) => {
                last_err = e.to_string();
                continue;
            }
        };
        match wait_python(child, tree, code, timeout, cancel) {
            // Windows' "App execution alias" stands in for a missing python: it prints a
            // Microsoft Store hint and exits with 9009. A `py` launcher may still be there.
            Err(store_hint) => last_err = store_hint,
            Ok(result) => return result,
        }
    }
    JobResult::Error(JobError::Other(format!(
        "파이썬을 찾을 수 없습니다({last_err}). python을 설치하고 PATH에 등록하세요."
    )))
}

/// Bytes kept of each of a script's outputs (the node shows 50,000 characters of them).
const OUTPUT_KEPT: usize = 4 * 1024 * 1024;

/// Exit code of the Microsoft Store python stub (cmd's "not recognized" code).
const STORE_ALIAS_EXIT: i32 = 9009;

/// Feeds `code` to a started interpreter and waits for it. Err(output) when the process was
/// only the Store alias stub.
fn wait_python(
    mut child: std::process::Child,
    tree: Option<crate::proctree::ProcessTree>,
    code: &str,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<JobResult, String> {
    // `tree` owns every process the script starts: ending the run (exit, cancel, timeout)
    // ends them too, and a leftover worker can't hold the output pipes open forever.
    // Feeds the code on its own thread: a script larger than the pipe buffer would otherwise
    // block here while the child blocks writing stdout. Dropping the handle sends EOF.
    if let Some(mut stdin) = child.stdin.take() {
        let source = code.as_bytes().to_vec();
        let _ = std::thread::Builder::new()
            .name("py-stdin".to_string())
            .spawn(move || {
                use std::io::Write as _;
                let _ = stdin.write_all(&source);
            });
    }
    // Reads output on separate threads so a full pipe never blocks the child.
    // On spawn failure, leaves just that stream empty.
    let out_reader = child.stdout.take().and_then(|h| {
        std::thread::Builder::new()
            .name("py-stdout".to_string())
            .spawn(move || crate::aside::read_first(h, OUTPUT_KEPT))
            .ok()
    });
    let err_reader = child.stderr.take().and_then(|h| {
        std::thread::Builder::new()
            .name("py-stderr".to_string())
            .spawn(move || crate::aside::read_first(h, OUTPUT_KEPT))
            .ok()
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                drop(tree);
                let out = out_reader.and_then(|t| t.join().ok()).unwrap_or_default();
                let err = err_reader.and_then(|t| t.join().ok()).unwrap_or_default();
                let stdout = String::from_utf8_lossy(&out);
                let stderr = String::from_utf8_lossy(&err);
                if status.code() == Some(STORE_ALIAS_EXIT) && stdout.trim().is_empty() {
                    return Err(stderr.trim().to_string());
                }
                return Ok(combine_exec_output(status.success(), &stdout, &stderr));
            }
            Ok(None) => {
                if cancel.load(Ordering::Relaxed) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Ok(JobResult::Error(JobError::Cancelled));
                }
                if start.elapsed() > timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Ok(JobResult::Error(JobError::Timeout));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Ok(JobResult::Error(JobError::Other(e.to_string()))),
        }
    }
}

/// Model calls a map node runs at once.
pub(crate) const MAP_WORKERS: usize = 4;

/// Calls to the model on this PC at once.
pub(crate) const LOCAL_CONCURRENT: usize = 2;

/// Share of the normal price a Message Batch answer costs.
pub(crate) const BATCH_PRICE: f64 = 0.5;
/// How long a node waits for its batch: a batch ends within 24 hours (then it expires).
const BATCH_WAIT: Duration = Duration::from_secs(25 * 60 * 60);
/// How long a batch asked to stop is waited for: what it had done by then is billed.
const BATCH_STOP_WAIT: Duration = Duration::from_secs(20 * 60);
/// How often a batch is asked where it stands.
#[cfg(not(test))]
const BATCH_POLL: Duration = Duration::from_secs(30);
#[cfg(test)]
const BATCH_POLL: Duration = Duration::from_millis(50);

/// A batch API error that asking again will not change: a refused key or request, or an
/// answer of a shape the API does not give (an ended batch without its results).
fn batch_error_lasts(e: &LlmError) -> bool {
    matches!(
        e,
        LlmError::MissingKey | LlmError::BadResponse(_) | LlmError::Api(400..=428 | 430..=499, _)
    )
}

/// Waits until the next look at a batch, or until every node in it was cancelled.
fn wait_poll(gone: &dyn Fn() -> bool) {
    let start = Instant::now();
    while start.elapsed() < BATCH_POLL {
        if gone() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20).min(BATCH_POLL));
    }
}

/// One discount batch from handing in (or, resumed, from its id) to every answer: polls
/// until it ended, then gives each node its result. When every node in it was cancelled,
/// the batch is cancelled too, and what it had answered by then is still told: it is billed.
fn run_claude_batch(
    client: &crate::llm::ClaudeClient,
    existing: Option<String>,
    slots: Vec<crate::runctl::BatchSlot>,
    log: &std::sync::Mutex<Vec<crate::runctl::RecordBatch>>,
    lang: Lang,
) {
    use crate::llm::BatchState as Stage;
    let custom = |id: usize| format!("node-{id}");
    let fail_all = |slots: &[crate::runctl::BatchSlot], e: LlmError| {
        for s in slots {
            let _ = s.tx.send(JobResult::Error(e.clone().into()));
        }
    };
    let note_batch = |id: &str| {
        if let Ok(mut log) = log.lock() {
            log.push(crate::runctl::RecordBatch {
                id: id.to_string(),
                nodes: slots.iter().map(|s| s.id).collect(),
            });
        }
    };
    let batch_id = match existing {
        Some(id) => {
            // The run that picked it up has a record of its own; without this a second
            // restart would hand the same requests in (and pay for them) again.
            note_batch(&id);
            id
        }
        None => {
            let items: Vec<(String, LlmRequest)> = slots
                .iter()
                .map(|s| (custom(s.id), s.req.clone()))
                .collect();
            match client.batch_create(&items) {
                Ok(id) => {
                    note_batch(&id);
                    id
                }
                Err(e) => return fail_all(&slots, e),
            }
        }
    };
    let all_stopped = || slots.iter().all(|s| s.cancel.load(Ordering::Relaxed));
    let (mut stopping, mut told) = (None::<Instant>, false);
    loop {
        if all_stopped() {
            let since = *stopping.get_or_insert_with(Instant::now);
            if since.elapsed() > BATCH_STOP_WAIT {
                return;
            }
            // Asked again until it is taken: a batch left alone goes on, and is paid for.
            told = told || client.batch_cancel(&batch_id).is_ok();
        }
        // A stop is acted on at once; after it, the batch is looked at as often as before.
        let gone = || stopping.is_none() && all_stopped();
        match client.batch_state(&batch_id) {
            Ok(Stage::Ended(url)) => {
                let results = match client.batch_results(&url) {
                    Ok(results) => results,
                    // Paid for already: a passing error (network, 5xx, 429) asks again at
                    // the next poll instead of dropping them.
                    Err(e) if !batch_error_lasts(&e) => {
                        wait_poll(&gone);
                        continue;
                    }
                    Err(e) => return fail_all(&slots, e),
                };
                let mut results: HashMap<_, _> = results.into_iter().collect();
                for s in &slots {
                    let got = results.remove(&custom(s.id)).unwrap_or_else(|| {
                        Err(LlmError::BadResponse(
                            "일괄 처리 결과에 이 노드가 없습니다".to_string(),
                        ))
                    });
                    let _ = s.tx.send(JobResult::from_llm(got, &s.req.model));
                }
                return;
            }
            Ok(Stage::Working { done, total }) => {
                let note = t(lang, "할인 일괄 처리 중 {done}/{total}")
                    .replace("{done}", &done.to_string())
                    .replace("{total}", &total.to_string());
                for s in &slots {
                    let _ = s.progress.send(note.clone());
                }
            }
            // A key or request the API refuses will not pass later; anything else is asked
            // again at the next poll.
            Err(e) if batch_error_lasts(&e) => return fail_all(&slots, e),
            Err(_) => {}
        }
        wait_poll(&gone);
    }
}

/// Longest time limit a node may set for itself, in seconds.
pub(crate) const NODE_TIMEOUT_MAX: u64 = 3600;

/// Tries a map item gets on top of its first.
const MAP_ITEM_TRIES: u32 = 3;

/// One map item: a failure that may pass (a rate limit, an overload, a server error, the
/// network) is waited out and tried again a few times. Several items at once on one key are
/// what trips a limit, and without this each of them stayed an error in the output, which
/// the node after it read as an answer.
fn map_item(
    client: &dyn LlmClient,
    req: &LlmRequest,
    cancel: &AtomicBool,
) -> Result<crate::llm::LlmOutput, JobError> {
    let going = || !cancel.load(Ordering::Relaxed);
    // What the tries before were billed.
    let mut before: Option<crate::llm::Usage> = None;
    let out = crate::retry::again_within(
        MAP_LONGEST_WAIT,
        MAP_ITEM_TRIES,
        &going,
        || client.generate_full(req).map_err(JobError::from),
        |e: &JobError| {
            if let Some(u) = e.billed() {
                before.get_or_insert_default().add(&u);
            }
        },
    );
    match out {
        Ok(mut out) => {
            if let Some(mut before) = before {
                if let Some(u) = &out.usage {
                    before.add(u);
                    before.cut = u.cut;
                }
                out.usage = Some(before);
            }
            Ok(out)
        }
        Err(e) if !going() && e.is_retryable() => Err(JobError::Cancelled.after(before)),
        Err(e) => Err(e.after(before)),
    }
}

/// The longest a server may ask an item to wait. Past the wait inside other calls: no other
/// try of the node takes up only the items that are left, and each of them failed at once
/// (12-27, A12).
const MAP_LONGEST_WAIT: u64 = 600;

/// The map worker: `MAP_WORKERS` threads take items in turn until all are done or `cancel`
/// is raised. Failed items stay in the output as errors; only all failing fails the node.
pub(crate) fn run_map(
    client: &dyn LlmClient,
    items: &[String],
    reqs: &[LlmRequest],
    workers: usize,
    cancel: &AtomicBool,
    lang: Lang,
    progress: impl Fn(usize, usize) + Sync,
) -> JobResult {
    use std::sync::atomic::AtomicUsize;
    let n = reqs.len();
    let next = AtomicUsize::new(0);
    let finished = AtomicUsize::new(0);
    let slots: Vec<std::sync::Mutex<Option<Result<crate::llm::LlmOutput, JobError>>>> =
        (0..n).map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|s| {
        let work = || {
            loop {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(req) = reqs.get(i) else {
                    return;
                };
                let out = map_item(client, req, cancel);
                if let Ok(mut slot) = slots[i].lock() {
                    *slot = Some(out);
                }
                progress(finished.fetch_add(1, Ordering::Relaxed) + 1, n);
            }
        };
        // One of them is this thread: the items are done even with no room for another.
        for _ in 1..workers.clamp(1, MAP_WORKERS).min(n) {
            crate::aside::spawn_in(s, work);
        }
        work();
    });
    if cancel.load(Ordering::Relaxed) {
        // The items answered before the stop were billed: 60 of 100 done, it said nothing
        // was spent (12-24, A8).
        let mut spent: Option<crate::llm::Usage> = None;
        for slot in slots {
            let billed = match slot.into_inner().ok().flatten() {
                Some(Ok(out)) => out.usage,
                Some(Err(e)) => e.billed(),
                None => None,
            };
            if let Some(u) = billed {
                spent.get_or_insert_with(Default::default).add(&u);
            }
        }
        return JobResult::Error(JobError::Cancelled.after(spent));
    }
    let mut usage: Option<crate::llm::Usage> = None;
    let mut texts = Vec::with_capacity(n);
    let mut first_error: Option<JobError> = None;
    for slot in slots {
        let out = slot
            .into_inner()
            .ok()
            .flatten()
            .unwrap_or_else(|| Err(JobError::Other("실행되지 않음".to_string())));
        texts.push(match out {
            Ok(o) => {
                if let Some(u) = o.usage {
                    usage.get_or_insert_with(Default::default).add(&u);
                }
                Ok(o.text)
            }
            Err(e) => {
                let shown = e.display(lang);
                // A failed item can be billed as well; the first error keeps its own.
                match &first_error {
                    None => first_error = Some(e),
                    Some(_) => {
                        if let Some(u) = e.billed() {
                            usage.get_or_insert_with(Default::default).add(&u);
                        }
                    }
                }
                Err(shown)
            }
        });
    }
    // Every item failed: the error as itself, so a refused key or a rate limit falls back
    // or is retried (as text it did neither).
    if texts.iter().all(|r| r.is_err())
        && let Some(e) = first_error
    {
        return JobResult::Error(e.after(usage));
    }
    if let Some(u) = first_error.and_then(|e| e.billed()) {
        usage.get_or_insert_with(Default::default).add(&u);
    }
    JobResult::Llm {
        text: crate::exec::map_output(items, &texts),
        usage,
        model: reqs.first().map(|r| r.model.clone()).unwrap_or_default(),
    }
}

/// A node waiting for a person: where the answer goes, the editable text, and the files a
/// system output will write (none for an approval node).
pub(crate) type PendingApproval = (mpsc::Sender<JobResult>, String, Vec<std::path::PathBuf>);

fn save_system_output(
    lang: Lang,
    paths: &[std::path::PathBuf],
    text: &str,
    title: &str,
    design: &crate::reportdesign::Design,
    (form, ai): (Option<&str>, bool),
) -> JobResult {
    if text.trim().is_empty() {
        return JobResult::Error(JobError::Other(
            "저장할 입력이 없습니다. 앞 노드를 연결하고 먼저 실행하세요".to_string(),
        ));
    }
    match crate::sysout::save_all_form(lang, paths, text, title, design, (form, ai)) {
        Ok(written) => JobResult::Text(written),
        Err(e) => JobResult::Error(JobError::Other(e)),
    }
}

/// An approval waits for a person, not a server: effectively no deadline.
const APPROVAL_WAIT: Duration = Duration::from_secs(60 * 60 * 24 * 365);

/// Alarms kept while one is sending.
const ALARM_QUEUE_MAX: usize = 5;

/// Outcome of a background MCP connect: the client and its first tool list.
/// A finished connect: the client, its tools, and how many tasks an earlier run of the app
/// left on the server were cancelled.
pub(crate) type McpConnectResult =
    Result<(Arc<McpClient>, Result<Vec<McpTool>, McpError>, usize), McpError>;
/// Outcome of a background tool-list refresh: (servers asked, tools, (server, error)).
pub(crate) type ToolsRefresh = (Vec<String>, Vec<McpTool>, Vec<(String, String)>);

fn sort_tools(tools: &mut [McpTool]) {
    tools.sort_by(|a, b| (&a.server, &a.name).cmp(&(&b.server, &b.name)));
}

/// Combines a process run result. On success returns stdout (+stderr) as text,
/// on failure returns the combined output as an error. Truncates from the front when too long.
pub(crate) fn combine_exec_output(success: bool, stdout: &str, stderr: &str) -> JobResult {
    let mut text = stdout.trim_end().to_string();
    if !stderr.trim().is_empty() {
        if !text.is_empty() {
            text.push_str("\n[stderr]\n");
        }
        text.push_str(stderr.trim_end());
    }
    let text = shorten(&text, 50_000);
    if success {
        JobResult::Text(text)
    } else if text.is_empty() {
        JobResult::Error(JobError::Other("종료 코드가 0이 아님".to_string()))
    } else {
        JobResult::Error(JobError::Other(text))
    }
}

/// What a local step needs from the settings.
pub(crate) struct LocalCtx {
    pub(crate) file_dir: std::path::PathBuf,
    pub(crate) allow_private: bool,
    /// HTTP call time limit.
    pub(crate) timeout: Duration,
    pub(crate) alarm: crate::alarm::AlarmConfig,
    /// Run variables a step fills itself with its inputs (`PromptNode::fills_places`; HTTP
    /// escapes them per part of the request).
    pub(crate) vars: Vec<crate::store::RunVar>,
    /// The screen's language, for the words a step writes into its output.
    pub(crate) lang: Lang,
    /// A file node's company form and the report design for the tables it gets.
    pub(crate) form: Option<(String, crate::reportdesign::Design)>,
    /// How the documents it saves look.
    pub(crate) design: crate::reportdesign::Design,
    /// An AI wrote some of what the step is given: a file made of it says so.
    pub(crate) ai: bool,
}

/// Whether an AI wrote any of what reaches node `id`: its own answer, or one on the way to
/// it. `asks`: the AI a node asks.
pub(crate) fn ai_wrote_in(
    nodes: &[PromptNode],
    id: usize,
    asks: &dyn Fn(&PromptNode) -> Provider,
) -> bool {
    let mut seen = HashSet::new();
    let mut open = vec![id];
    while let Some(id) = open.pop() {
        let node = nodes.iter().find(|n| n.id == id);
        let Some(node) = node.filter(|_| seen.insert(id)) else {
            continue;
        };
        let asked = node.mode.calls_provider() || node.made_by.is_some();
        let by = node.made_by.unwrap_or_else(|| asks(node));
        // The demo's lines are no AI's.
        let ai = (asked && by != Provider::Mock) || node.mode == NodeMode::Image;
        if ai && !node.output.trim().is_empty() {
            return true;
        }
        open.extend(&node.inputs);
    }
    false
}

/// The extension of a file's name, for the mark in it.
fn ext_of(name: &str) -> String {
    let ext = std::path::Path::new(name.trim()).extension();
    ext.map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl LocalCtx {
    pub(crate) fn of(cfg: &crate::store::AppConfig, timeout: Duration) -> LocalCtx {
        LocalCtx {
            file_dir: std::path::PathBuf::from(cfg.file_dir.trim()),
            allow_private: cfg.crawl_allow_private,
            timeout,
            alarm: cfg.alarm.clone(),
            vars: Vec::new(),
            lang: cfg.lang,
            form: None,
            design: crate::reportdesign::current(
                &cfg.report_design,
                &crate::theme::palette(cfg.theme),
            ),
            ai: false,
        }
    }
}

/// The bytes of a file named `rel` that holds `text`. A Word name got the bare text, which
/// Word does not open: a document's name makes a document. Every other name keeps the text as
/// it is.
fn made_for(rel: &str, text: &str, ctx: &LocalCtx) -> Result<Vec<u8>, String> {
    let path = std::path::Path::new(rel.trim());
    let ext = ext_of(rel).to_ascii_lowercase();
    match ext.trim_start_matches('.') {
        "docx" | "xlsx" | "pptx" | "hwpx" | "pdf" | "rtf" => {
            let title = path.file_stem().map(|s| s.to_string_lossy().to_string());
            let title = title.unwrap_or_default();
            crate::filegen::render_as_text(ctx.lang, path, text, &title, &ctx.design)
        }
        old @ ("doc" | "xls" | "ppt" | "hwp") => {
            let new = if old == "hwp" {
                "hwpx".to_string()
            } else {
                format!("{old}x")
            };
            Err(format!(
                "옛 형식(.{old})으로는 저장할 수 없습니다. 파일 이름을 .{new}로 쓰세요"
            ))
        }
        _ => Ok(text.as_bytes().to_vec()),
    }
}

/// The work of a local step (template, merge, branch, regex, files, HTTP, notify, wait) on
/// its direct inputs, on the caller's thread. The canvas and a sub-canvas both run it, so a
/// step means the same in either.
pub(crate) fn run_local(
    mode: NodeMode,
    spec: &str,
    inputs: &[crate::exec::InputDoc],
    files: &[String],
    ctx: &LocalCtx,
    cancel: &AtomicBool,
) -> JobResult {
    let done = |r: Result<String, String>| match r {
        Ok(text) => JobResult::Text(text),
        Err(e) => JobResult::Error(JobError::Other(e)),
    };
    match mode {
        NodeMode::Template => done(crate::exec::render_template_vars(spec, inputs, &ctx.vars)),
        NodeMode::Merge => {
            let text = crate::exec::merge(spec, inputs);
            if text.trim().is_empty() {
                JobResult::Error(JobError::Other(
                    "합칠 입력이 없습니다. 앞 노드를 연결하고 먼저 실행하세요".to_string(),
                ))
            } else {
                JobResult::Text(text)
            }
        }
        NodeMode::Branch => {
            let text = crate::exec::joined(inputs);
            done(crate::exec::choose_branch(spec, &text).map(|_| text))
        }
        NodeMode::FileRead => done(crate::exec::read_files(&ctx.file_dir, spec)),
        NodeMode::FileWrite => {
            let content = crate::exec::joined(inputs);
            if content.trim().is_empty() {
                return JobResult::Error(JobError::Other(
                    "저장할 입력이 없습니다. 앞 노드를 연결하고 먼저 실행하세요".to_string(),
                ));
            }
            let named = match crate::exec::file_name_of(spec, inputs, &ctx.vars) {
                Ok(named) => named,
                Err(e) => return JobResult::Error(JobError::Other(e)),
            };
            let rel = named.as_str();
            let mut blank = None;
            let written = match &ctx.form {
                Some((form, design))
                    if crate::formfill::fills(form, std::path::Path::new(rel.trim())) =>
                {
                    crate::formfill::fill_file(form, &content, design).and_then(|filled| {
                        blank = crate::formfill::blank_line(ctx.lang, &filled.blank);
                        crate::exec::write_bytes(&ctx.file_dir, rel, &filled.bytes)
                    })
                }
                Some((form, _)) => {
                    let ext = format!(".{}", crate::formfill::made_extension(form));
                    Err(format!(
                        "양식({ext})에 맞는 저장 파일이 없습니다. 저장할 파일 이름을 {ext}로 쓰세요"
                    ))
                }
                None => made_for(rel, &content, ctx).and_then(|file| {
                    let file = match ctx.ai {
                        true => crate::aimark::marked(&ext_of(rel), file),
                        false => file,
                    };
                    crate::exec::write_bytes(&ctx.file_dir, rel, &file)
                }),
            };
            done(written.map(|path| {
                let saved = t(ctx.lang, "[저장됨] {path}").replace("{path}", &path);
                [Some(saved), blank]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join("\n")
            }))
        }
        NodeMode::Http => {
            // The spec is filled before it is read, so a message quoting a line or the
            // address quoted the `{{env:…}}` values filled into it: they are hidden.
            let secrets = crate::exec::env_values(spec);
            done(
                crate::exec::fill_env(spec)
                    .and_then(|s| crate::exec::render_http_vars(&s, inputs, &ctx.vars))
                    .and_then(|s| crate::exec::parse_http(&s))
                    .and_then(|req| crate::web::http_call(&req, ctx.allow_private, ctx.timeout))
                    .map(|body| match body.strip_suffix(crate::web::HTTP_CUT) {
                        Some(part) => format!("{part}{}", t(ctx.lang, crate::web::HTTP_CUT)),
                        None => body,
                    })
                    .map_err(|e| crate::exec::mask_secrets(&e, &secrets)),
            )
        }
        NodeMode::Notify => {
            let text = if spec.trim().is_empty() {
                Ok(crate::exec::joined(inputs))
            } else {
                crate::exec::render_template_vars(spec, inputs, &ctx.vars)
            };
            let text = match text {
                Ok(t) if !t.trim().is_empty() => t,
                Ok(_) => {
                    return JobResult::Error(JobError::Other("보낼 글이 없습니다".to_string()));
                }
                Err(e) => return JobResult::Error(JobError::Other(e)),
            };
            done(
                crate::alarm::send_all(&ctx.alarm, &crate::alarm::cap_text(&text, 3500)).map(
                    |sent| {
                        let sent = translated(ctx.lang, &sent);
                        format!(
                            "{}\n{text}",
                            t(ctx.lang, "[보냄: {sent}]").replace("{sent}", &sent)
                        )
                    },
                ),
            )
        }
        NodeMode::Regex => done(crate::exec::regex_apply(spec, &crate::exec::joined(inputs))),
        NodeMode::DataProfile => done(crate::dataprof::analyze(ctx.lang, spec, files, inputs)),
        NodeMode::Wait => {
            let wait = match crate::exec::wait_duration(spec, chrono::Local::now()) {
                Ok(d) => d,
                Err(e) => return JobResult::Error(JobError::Other(e)),
            };
            let start = Instant::now();
            while start.elapsed() < wait {
                if cancel.load(Ordering::Relaxed) {
                    return JobResult::Error(JobError::Cancelled);
                }
                std::thread::sleep(Duration::from_millis(100).min(wait));
            }
            let text = crate::exec::joined(inputs);
            JobResult::Text(if text.trim().is_empty() {
                t(ctx.lang, "대기 완료 ({time})").replace(
                    "{time}",
                    &chrono::Local::now().format("%H:%M:%S").to_string(),
                )
            } else {
                text
            })
        }
        other => JobResult::Error(JobError::Other(format!(
            "{} 모드는 여기서 실행할 수 없습니다",
            crate::blueprint::mode_name(other)
        ))),
    }
}

/// Web search results (listed) or crawled pages: the part of a web node before any model.
pub(crate) fn web_fetch(
    mode: NodeMode,
    prompt: &str,
    cfg: &crate::store::AppConfig,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<String, JobError> {
    if mode == NodeMode::WebCrawl {
        let urls: Vec<String> = prompt.lines().map(str::to_string).collect();
        let opts = crate::web::CrawlOptions {
            depth: cfg.crawl_depth.min(3),
            max_pages: cfg.crawl_max_pages,
            allow_private: cfg.crawl_allow_private,
        };
        // Per-page timeout: a slow site must not use up the whole run.
        let page_timeout = timeout.min(Duration::from_secs(30));
        return match crate::web::crawl(&urls, opts, page_timeout, cancel) {
            Ok(text) => Ok(text),
            Err(e) if e == "취소됨" => Err(JobError::Cancelled),
            Err(e) => Err(JobError::Other(e)),
        };
    }
    let key = cfg.search_key();
    let key = (!key.is_empty()).then_some(key);
    let hits = crate::web::search(
        cfg.search_provider,
        key,
        prompt.trim(),
        cfg.search_max as usize,
        timeout,
    )
    .map_err(JobError::Other)?;
    if hits.is_empty() {
        return Err(JobError::Other(
            "검색 결과가 없습니다. 검색어를 바꿔 보세요".to_string(),
        ));
    }
    Ok(crate::web::format_hits(&hits))
}

/// Reads the text out with a voice of this PC and saves it; `stem` names the file. The
/// answer is the saved file's path.
pub(crate) fn make_speech(
    text: String,
    stem: String,
    timeout: Duration,
    cancel: &AtomicBool,
) -> JobResult {
    let stem = format!("{}{stem}", crate::media::FREE_VOICE);
    match crate::media::speak(&text, timeout, cancel) {
        // Cancelled or timed out: nothing is saved (a retry made the same file next to it).
        Ok(_) if cancel.load(Ordering::Relaxed) => JobResult::Error(JobError::Cancelled),
        Ok(wav) => match crate::media::save_media_in(
            &crate::media::passing_dir(),
            &stem,
            MediaKind::Audio.ext(),
            &wav,
        ) {
            Ok(p) => JobResult::Text(p.display().to_string()),
            Err(e) => JobResult::Error(JobError::Other(e)),
        },
        Err(e) => JobResult::Error(e),
    }
}

/// Reads the text out in a voice that is paid for, and saves it.
pub(crate) fn make_paid_speech(
    job: &crate::voice::Reader,
    stem: &str,
    node: Duration,
    cancel: &AtomicBool,
    progress: &dyn Fn(usize, usize),
) -> JobResult {
    let stop = || cancel.load(Ordering::Relaxed);
    match job.run(node, &stop, progress) {
        Err(e) => JobResult::Error(e),
        Ok(said) if stop() => JobResult::Error(crate::picture::spent(
            JobError::Cancelled,
            said.usage,
            said.cost,
        )),
        Ok(said) => {
            let ext = MediaKind::Audio.ext();
            let wav = crate::aimark::marked(ext, said.wav);
            match crate::media::save_media(stem, ext, &wav) {
                Ok(p) => JobResult::Priced {
                    text: p.display().to_string(),
                    usage: said.usage,
                    model: job.model().to_string(),
                    cost: said.cost,
                },
                Err(e) => JobResult::Error(crate::picture::spent(
                    JobError::Other(e),
                    said.usage,
                    said.cost,
                )),
            }
        }
    }
}

/// What an image or audio node works from: its prompt, then what it reads (`context`),
/// without the lines that only say where a picture or sound was saved. A prompt that names
/// its `inputs` (`{{1}}`, `{{input}}`) has them there instead: a greeting, the script, a
/// goodbye. The braces were drawn and read out.
pub(crate) fn media_text(
    prompt: &str,
    mut inputs: Vec<crate::exec::InputDoc>,
    context: &[ContextBlock],
    vars: &[crate::store::RunVar],
) -> Result<String, JobError> {
    let saved = |text: &str| crate::picture::is_saved_note(text);
    for input in inputs.iter_mut().filter(|i| saved(&i.text)) {
        input.text.clear();
    }
    let own = crate::exec::render_template_vars(prompt, &inputs, vars).map_err(JobError::Other)?;
    let placed = crate::exec::names_inputs(prompt);
    let after = context.iter().map(|c| c.text.as_str());
    let parts: Vec<&str> = std::iter::once(own.as_str())
        .chain(after.filter(|text| !placed && !saved(text)))
        .filter(|text| !text.trim().is_empty())
        .collect();
    Ok(parts.join("\n"))
}

/// A Python node's inputs file: `[{title, text}]` of the blocks it reads.
pub(crate) fn python_inputs(blocks: &[ContextBlock]) -> String {
    serde_json::Value::Array(
        blocks
            .iter()
            .map(|b| {
                serde_json::json!({
                    "title": b.source.strip_prefix("chain:").unwrap_or(&b.source),
                    "text": b.text,
                })
            })
            .collect(),
    )
    .to_string()
}

/// Provider `p`'s client at `endpoint` with `key`, each request limited to `timeout`.
fn make_client(
    cfg: &crate::store::AppConfig,
    p: Provider,
    endpoint: String,
    key: Option<String>,
    timeout: Duration,
) -> Arc<dyn LlmClient> {
    match p {
        Provider::Mock => Arc::new(MockClient::new(600)),
        Provider::Meta => Arc::new(MetaClient::new(endpoint, key, timeout)),
        Provider::Claude => {
            Arc::new(ClaudeClient::new(endpoint, key, timeout).with_cache(cfg.claude_cache))
        }
        Provider::Gemini => Arc::new(GeminiClient::new(
            endpoint,
            key,
            timeout,
            cfg.gemini_thinking.clone(),
        )),
        Provider::DeepSeek => Arc::new(MetaClient::deepseek(
            endpoint,
            key,
            timeout,
            cfg.deepseek_thinking,
        )),
        Provider::Local => Arc::new(crate::llm::OllamaClient::new(endpoint, timeout)),
        Provider::OpenAi => Arc::new(crate::llm::OpenAiClient::new(endpoint, key, timeout)),
        Provider::Gnani => Arc::new(crate::gnani::GnaniClient::new(endpoint, key, timeout)),
    }
}

impl App {
    // ── LLM execution ────────────────────────────────────────────

    pub(crate) fn timeout(&self) -> Duration {
        let _lang = self.config.lang;
        // Same range as the settings slider; an imported file can hold any u64.
        Duration::from_secs(self.config.timeout_secs.clamp(10, 600))
    }

    pub(crate) fn build_client(&self) -> Arc<dyn LlmClient> {
        self.client_for(self.config.provider)
    }

    /// Client for provider `p` with that provider's own endpoint and key, so a node set to
    /// another provider never sends the active provider's key to it.
    pub(crate) fn client_for(&self, p: Provider) -> Arc<dyn LlmClient> {
        self.client_timed(p, self.timeout())
    }

    /// `client_for` with its own request time limit.
    pub(crate) fn client_timed(&self, p: Provider, timeout: Duration) -> Arc<dyn LlmClient> {
        let (endpoint, _, _) = self.config.connection_for(p);
        make_client(&self.config, p, endpoint, self.key_for(p), timeout)
    }

    /// `client_timed` for a job's thread: a sub-canvas's nodes have limits of their own.
    /// `threads`: Claude in a message thread, as `agent_client`.
    fn client_maker(&self, threads: bool) -> crate::subcanvas::ClientMaker {
        let reach: HashMap<Provider, (String, Option<String>)> = Provider::ALL
            .into_iter()
            .map(|p| (p, (self.config.connection_for(p).0, self.key_for(p))))
            .collect();
        let cfg = self.config.clone();
        Arc::new(move |p, timeout| {
            let (endpoint, key) = reach.get(&p).cloned().unwrap_or_default();
            if threads && p == Provider::Claude {
                return Arc::new(
                    ClaudeClient::new(endpoint, key, timeout)
                        .with_cache(cfg.claude_cache)
                        .with_threads(true),
                );
            }
            make_client(&cfg, p, endpoint, key, timeout)
        })
    }

    /// Time limit of one run of `node`: its own, else the one in settings.
    pub(crate) fn node_timeout(&self, node: &PromptNode) -> Duration {
        let base = node
            .timeout_secs
            .map(|s| Duration::from_secs(u64::from(s).clamp(10, NODE_TIMEOUT_MAX)))
            .unwrap_or_else(|| node.usual_time(self.timeout()));
        let times = self
            .runctl
            .stretched
            .get(&node.id)
            .copied()
            .unwrap_or(0)
            .min(3);
        if times == 0 {
            return base;
        }
        base.saturating_mul(1 << times)
            .min(Duration::from_secs(NODE_TIMEOUT_MAX).max(base))
    }

    /// Client for `node`'s provider, timed by the node's limit.
    pub(crate) fn node_client(&self, node: &PromptNode) -> Arc<dyn LlmClient> {
        self.client_timed(self.node_provider(node), self.node_timeout(node))
    }

    /// An agent node's client: Claude in a message thread when the node asks for it.
    pub(crate) fn agent_client(&self, node: &PromptNode) -> Arc<dyn LlmClient> {
        if node.claude_thread && self.node_provider(node) == Provider::Claude {
            let (endpoint, _, _) = self.config.connection_for(Provider::Claude);
            return Arc::new(
                ClaudeClient::new(
                    endpoint,
                    self.key_for(Provider::Claude),
                    self.node_timeout(node),
                )
                .with_cache(self.config.claude_cache)
                .with_threads(true),
            );
        }
        self.node_client(node)
    }

    /// Provider a node runs on: the fallback its current run moved to, else its own, else
    /// the one chosen in settings.
    pub(crate) fn node_provider(&self, node: &PromptNode) -> Provider {
        match self.active_fallback(node) {
            Some(f) => f.provider,
            None => node.provider.unwrap_or(self.config.provider),
        }
    }

    /// Model name a node calls: on a fallback that step's model (else that provider's),
    /// otherwise its override, else its provider's model.
    pub(crate) fn node_model(&self, node: &PromptNode) -> String {
        match self.active_fallback(node) {
            Some(f) => match f.model.as_deref().map(str::trim) {
                Some(m) if !m.is_empty() => m.to_string(),
                _ => self.config.model_for(f.provider),
            },
            None => node.effective_model(&self.config.model_for(self.node_provider(node))),
        }
    }

    /// The fallback step the node's current run is on, if any.
    fn active_fallback<'a>(&self, node: &'a PromptNode) -> Option<&'a crate::node::Fallback> {
        let step = *self.runctl.fallback.get(&node.id)?;
        node.fallbacks.get(step.checked_sub(1)?)
    }

    /// The next usable step of the node's fallback chain after step `from` (0 = its own
    /// provider): skips a step the PC must not send to, and a provider with no key.
    pub(crate) fn next_fallback(&self, node: &PromptNode, from: usize) -> Option<usize> {
        let stays_home = !node.provider.unwrap_or(self.config.provider).bills();
        (from..node.fallbacks.len())
            .find(|&i| {
                let f = &node.fallbacks[i];
                (node.fallback_cloud || !stays_home || !f.provider.bills())
                    && self.provider_ready(f.provider)
            })
            .map(|i| i + 1)
    }

    /// After a failure the node's own provider (or the step it is on) cannot get past:
    /// moves the run to the next step of its fallback chain with fresh tries, and starts it
    /// as soon as there is a slot. Returns true when it will.
    pub(crate) fn schedule_fallback(&mut self, id: usize, e: &JobError) -> bool {
        let lang = self.config.lang;
        if !e.falls_back() {
            return false;
        }
        let Some(node) = self.nodes.iter().find(|n| n.id == id) else {
            return false;
        };
        if !node.mode.calls_provider() || node.fallbacks.is_empty() {
            return false;
        }
        let from = self.runctl.fallback.get(&id).copied().unwrap_or(0);
        let Some(step) = self.next_fallback(node, from) else {
            return false;
        };
        let was = format!(
            "{} · {}",
            self.node_provider(node).label(lang),
            self.node_model(node)
        );
        self.runctl.fallback.insert(id, step);
        let node = self
            .nodes
            .iter()
            .find(|n| n.id == id)
            .expect("checked above");
        let now = format!(
            "{} · {}",
            self.node_provider(node).label(lang),
            self.node_model(node)
        );
        self.status = t(lang, "노드 '{title}': {was} 실패({e}) — {now}로 넘깁니다")
            .replace("{title}", &node.title)
            .replace("{was}", &was)
            .replace("{e}", &e.display(lang))
            .replace("{now}", &now);
        self.runctl.attempts.remove(&id);
        // Another model gets the node's own time limit, not the one doubled for this one.
        self.runctl.stretched.remove(&id);
        self.runctl.retry.insert(
            id,
            crate::runctl::RetryWait {
                due: Instant::now(),
            },
        );
        true
    }

    /// Returns Some when the session key is non-empty, None otherwise (falls back to env vars).
    /// Effective API key: session input > saved key. Empty means env vars are used.
    #[cfg(test)]
    pub(crate) fn api_key_value(&self) -> Option<String> {
        self.key_for(self.config.provider)
    }

    /// Values that must never show in a node's error: the keys this app holds (typed for
    /// the session, saved, or in the providers' environment variables), the search and
    /// telemetry tokens, and the `SYMPHONY_*` environment values a spec can fill in.
    pub(crate) fn known_secrets(&self) -> Vec<String> {
        let mut out: Vec<String> = Provider::ALL
            .into_iter()
            .filter_map(|p| self.key_for(p))
            .collect();
        out.extend(
            Provider::ALL
                .into_iter()
                .filter(|p| !p.key_env().is_empty())
                .filter_map(|p| std::env::var(p.key_env()).ok()),
        );
        out.extend(
            [
                &self.config.brave_key,
                &self.config.tavily_key,
                &self.config.serper_key,
                &self.config.mcp_serve_token,
                // An alarm's token and webhook (the webhook's address is its key), and the
                // MCP servers' logins: an echo of them is as much a leak as a key's.
                &self.config.alarm.telegram_token,
                &self.config.alarm.discord_webhook,
                &self.config.alarm.wa_token,
            ]
            .into_iter()
            .cloned(),
        );
        out.extend(self.servers.iter().map(|s| s.auth.clone()));
        out.extend(self.config.speech.secrets());
        out.extend(self.config.speech.eleven.key());
        out.extend(
            crate::otel::parse_headers(&self.config.otel_headers)
                .into_iter()
                .map(|(_, v)| v),
        );
        out.extend(
            std::env::vars()
                .filter(|(k, _)| k.starts_with(crate::exec::ENV_PREFIX))
                .map(|(_, v)| v),
        );
        out.retain(|s| !s.trim().is_empty());
        out
    }

    /// Effective key of provider `p` (session input > saved key); None falls back to its env var.
    /// The settings a job runs with: the config, plus the DeepSeek key typed for this
    /// session for DeepSeek search.
    pub(crate) fn job_config(&self) -> crate::store::AppConfig {
        let mut cfg = self.config.clone();
        if cfg.search_provider == crate::web::SearchProvider::DeepSeek {
            cfg.search_session_key = self.key_for(Provider::DeepSeek).unwrap_or_default();
        }
        cfg
    }

    pub(crate) fn key_for(&self, p: Provider) -> Option<String> {
        let session = if p == self.config.provider {
            self.session_key.as_str()
        } else {
            self.session_keys.get(&p).map(String::as_str).unwrap_or("")
        };
        let session = session.trim();
        if !session.is_empty() {
            return Some(session.to_string());
        }
        let (_, _, saved) = self.config.connection_for(p);
        let saved = saved.trim();
        if !saved.is_empty() {
            return Some(saved.to_string());
        }
        None
    }

    /// Whether provider `p` can run: Mock always, others with a typed, saved, or env key.
    pub(crate) fn provider_ready(&self, p: Provider) -> bool {
        !p.bills()
            || self.key_for(p).is_some()
            || std::env::var(p.key_env()).is_ok_and(|k| !k.trim().is_empty())
    }

    pub fn key_status_text(lang: Lang, env: &str) -> (&'static str, bool) {
        let env_ok = !env.is_empty()
            && std::env::var(env)
                .map(|k| !k.trim().is_empty())
                .unwrap_or(false);
        if env_ok {
            (t(lang, "환경변수 키: 설정됨"), true)
        } else {
            (t(lang, "환경변수 키: 미설정"), false)
        }
    }

    /// Records the model name used for a run (latest 10, deduplicated).
    pub(crate) fn note_model(&mut self, name: String) {
        let _lang = self.config.lang;
        if name.trim().is_empty() {
            return;
        }
        self.model_history.retain(|m| m != &name);
        self.model_history.insert(0, name);
        self.model_history.truncate(10);
    }

    pub(crate) fn spawn_generate(&mut self, node_id: usize) {
        let lang = self.config.lang;
        self.runctl.failed_on_start = None;
        // A new start: who approved the last one no longer tells anything.
        self.runctl.auto_approved.remove(&node_id);
        // This is the try a waiting retry would have been: left waiting, a node run by hand
        // was asked (and billed) once more after its answer (12-22, R7).
        self.runctl.retry.remove(&node_id);
        // Run variables go into the node's own prompt and instructions for this run only;
        // what came from other nodes is never read for them.
        let vars = self.active_vars();
        let mut kept = None;
        let caller = self
            .nodes
            .iter()
            .find(|n| n.id == node_id)
            .is_some_and(|n| self.uses_caller_vars(&n.prompt, &n.system));
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == node_id) {
            let filled = (
                crate::runctl::fill_vars(&node.prompt, &vars),
                crate::runctl::fill_vars(&node.system, &vars),
            );
            match filled {
                // A prompt with places for inputs takes its variables with them, read once:
                // only checked here (an answer's instructions have no such places).
                (Ok(_), Ok(system)) if node.fills_places() => {
                    if node.mode == NodeMode::KnowledgeAnswer && system != node.system {
                        kept = Some((
                            node.prompt.clone(),
                            std::mem::replace(&mut node.system, system),
                        ));
                    }
                }
                (Ok(prompt), Ok(system)) => {
                    if prompt != node.prompt || system != node.system {
                        kept = Some((
                            std::mem::replace(&mut node.prompt, prompt),
                            std::mem::replace(&mut node.system, system),
                        ));
                    }
                }
                (Err(name), _) | (_, Err(name)) => {
                    Self::stash_output(node);
                    node.output = t(
                        lang,
                        "[오류] 실행 변수 '{name}'가 없습니다. 메뉴 → 실행 → 실행 변수에서 만드세요.",
                    )
                    .replace("{name}", &name);
                    self.status = format!("{}: {}", node.title, node.output);
                    node.feedback = None;
                    self.mark_dirty();
                    self.runctl.failed_on_start = Some(node_id);
                    return;
                }
            }
        }
        let fingerprint = self.node_fingerprint(node_id);
        self.runctl.caller_filled = caller.then_some(node_id);
        self.runctl.prefilled = kept.is_some().then_some(node_id);
        self.spawn_node(node_id);
        self.runctl.caller_filled = None;
        self.runctl.prefilled = None;
        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == node_id) {
            if let Some((prompt, system)) = kept {
                n.prompt = prompt;
                n.system = system;
            }
            // Judge feedback is for one run: the next run starts clean, started or not
            // (held for a person, or for the tools it uses, it waits with it: 12-27, B17).
            let waits = self.runctl.held.contains_key(&node_id)
                || self.runctl.tool_waits.contains(&node_id);
            if !waits {
                n.feedback = None;
            }
        }
        match fingerprint {
            Some(fp) if self.pending.contains_key(&node_id) => {
                self.runctl.fingerprints.insert(node_id, fp);
            }
            _ => {
                self.runctl.fingerprints.remove(&node_id);
            }
        }
    }

    pub(crate) fn spawn_node(&mut self, node_id: usize) {
        let lang = self.config.lang;
        if self.pending.contains_key(&node_id) {
            return;
        }
        // Its notes as they are now, typed in or not since the last frame.
        self.refresh_note_feed_of(node_id);
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id) else {
            return;
        };
        if node.lacks_prompt() {
            self.status = if node.mode == NodeMode::WebVideo {
                let why = t(lang, "영상 링크가 없습니다. 카드에 링크를 넣으세요.");
                format!("{}: {why}", node.title)
            } else {
                t(lang, "노드 '{}': 프롬프트가 비어 있습니다.").replace("{}", &node.title)
            };
            return;
        }
        if node.mode == NodeMode::Unknown {
            self.status = t(
                lang,
                "노드 '{title}': 이 버전이 모르는 모드({mode})라 실행할 수 없습니다.",
            )
            .replace("{title}", &node.title)
            .replace("{mode}", node.mode_name.as_deref().unwrap_or("?"));
            return;
        }
        // An untrusted canvas, or outside text in the inputs of a node that sends or runs
        // code: a person looks first.
        let hold = self.hold_reason(node_id);
        if let Some(hold) = hold {
            self.hold_for_person(node_id, hold);
            return;
        }
        self.runctl.cleared.remove(&node_id);
        if let Some(chars) = self.too_long(node) {
            // The service would refuse it all the same, after the whole of it was sent.
            let said = t(
                lang,
                "[오류] 들어갈 글이 너무 깁니다 ({n}자). 보내지 않았습니다. 입력을 나누거나 줄이세요.",
            )
            .replace("{n}", &chars.to_string());
            if let Some(node) = self.nodes.iter_mut().find(|n| n.id == node_id) {
                self.status = format!("{}: {said}", node.title);
                Self::stash_output(node);
                node.output = said;
            }
            self.mark_dirty();
            self.runctl.failed_on_start = Some(node_id);
            return;
        }
        if self.runctl.discount && self.batchable(node) {
            self.queue_for_batch(node_id);
            return;
        }
        // By who does the work, with no "the rest": what no line named was sent to the
        // model as a plain question. A new kind of work is asked about here by the compiler
        // (12-24, C11).
        let (mode, voice, boxed) = (node.mode, node.tts_engine, node.in_sandbox());
        use crate::modes::Work;
        match mode.traits().work {
            Work::ModelSteps => return self.spawn_agent(node_id),
            Work::ModelPerItem => return self.spawn_map(node_id),
            Work::Process => return self.spawn_python(node_id),
            Work::Canvas => return self.spawn_subcanvas(node_id),
            Work::Person => return self.spawn_approval(node_id),
            Work::Here | Work::Clock | Work::Request => {
                return match mode {
                    NodeMode::MemoryRead | NodeMode::MemoryWrite => self.spawn_memory(node_id),
                    _ => self.spawn_local(node_id),
                };
            }
            // Its video is looked up on the way to the model, below.
            Work::LookUpModel if mode == NodeMode::WebVideo => {}
            Work::LookUp | Work::LookUpModel => {
                return match mode {
                    NodeMode::Knowledge | NodeMode::KnowledgeAnswer => {
                        self.spawn_knowledge(node_id);
                    }
                    _ => self.spawn_web(node_id),
                };
            }
            Work::Engine => {
                return match (mode, voice) {
                    (NodeMode::Image, _) => self.spawn_media(node_id, MediaKind::Image),
                    (NodeMode::Transcribe, _) => self.spawn_transcribe(node_id),
                    (_, crate::speech::TtsEngine::Gnani) => self.spawn_gnani_speech(node_id),
                    _ => self.spawn_media(node_id, MediaKind::Audio),
                };
            }
            // Said above, before anything else.
            Work::Nobody => return,
            Work::Model if mode == NodeMode::Judge => return self.spawn_judge(node_id),
            Work::Model if boxed => return self.spawn_hosted(node_id),
            Work::Model => {}
        }
        let client = self.node_client(node);
        // Prepends the outputs of connected source nodes.
        let mut context = self.ancestor_blocks(node);
        context.extend(node.context.iter().cloned());
        push_feedback(node, &mut context);
        // Falls back to the mode preset instructions when no custom system message exists.
        let system = if node.system.trim().is_empty() {
            node.mode.system_preset_in(lang).unwrap_or_default()
        } else {
            node.system.clone()
        };
        let model_name = self.node_model(node);
        let images = match node_images(node, &self.nodes) {
            Ok(images) => images,
            Err(e) => {
                self.status = format!("{}: {e}", node.title);
                return;
            }
        };
        let prep = match self.prepare_skills(node) {
            Ok(prep) => prep,
            Err(e) => {
                self.status = format!("{}: {e}", node.title);
                return;
            }
        };
        let system = prep.system(system);
        let prompt = feedback_prompt_on(node, prep.prompt.as_deref().unwrap_or(&node.prompt));
        let mut req = LlmRequest::new(prompt, context, model_name.clone())
            .with_options(node.temperature, node.max_tokens, system)
            .with_effort(node.effort.map(|e| e.key()))
            .with_images(images);
        req.web_search = node.mode == NodeMode::AiSearch;
        req.lang = lang;
        // Extraction: the prompt is a field list, sent as a schema plus an instruction.
        let extract = node.mode == NodeMode::Extract;
        let spec = node.prompt.clone();
        let schema = if extract {
            Some(crate::exec::field_schema(&node.prompt))
        } else {
            None
        };
        if let Some(Ok(schema)) = &schema {
            req.prompt = crate::exec::extract_prompt(&node.prompt);
            req = req.with_schema(schema.clone());
        }
        // The rest of a cut answer: the same request, what was written so far with it.
        let from = (self.write_on_for.take() == Some(node_id)).then(|| node.output.clone());
        // A caller's values are not searched for unseen (see `hold_reason`).
        let callers = self.config.outside_text_gate
            && !node.trust_inputs
            && (self.runctl.caller_filled == Some(node_id)
                || self.uses_caller_vars(&node.prompt, &node.system));
        let provider = self.node_provider(node);
        // Set to search before each answer, a person has let it by already (`hold_reason`).
        let always = node.searches_always();
        let words = prep.prompt.as_deref().unwrap_or(&node.prompt);
        let words = always.then(|| words.trim().to_string());
        let way = crate::autoweb::way(&self.config, provider);
        let web = if !always {
            (node.may_look_up() && from.is_none() && !callers)
                .then(|| self.auto_web(provider, &req))
                .flatten()
        } else if way == crate::autoweb::Way::Own {
            crate::autoweb::by_own_search(&mut req);
            None
        } else if way == crate::autoweb::Way::None {
            None
        } else {
            Some(crate::autoweb::settings_for(way, self.job_config()))
        };
        if let Some(from) = &from {
            let kept = crate::writeon::kept_part(from);
            req.prompt.push_str(&crate::writeon::request(kept));
            req.context
                .push(ContextBlock::new("answer-so-far", kept.to_string()));
        }
        let title = node.title.clone();
        let limit = self.node_timeout(node);
        let strict = node.timeout_secs.is_some();
        let writing = t(lang, "노드 '{title}' 생성 중…({client_name})")
            .replace("{title}", &title)
            .replace("{client_name}", client.name());
        let files = node.attachments.clone();
        let data = data_job(node, &self.nodes);
        let ai = (provider, model_name.as_str());
        let video = crate::webvideo::job(node, ai, || self.video_help(limit), &self.config);
        // Its card has no picture and no name yet (a plan's, one from a shared file).
        let untold = video.is_some() && node.video.title.is_empty() && provider != Provider::Mock;
        // The rest of an answer is joined to what was said over it already.
        let cut_note = t(lang, CUT_NOTE);
        self.note_model(model_name);
        // The answer streams into `live` for the card; cancel drops the connection.
        let live = Arc::new(std::sync::Mutex::new(String::new()));
        if from.is_none() {
            self.streams.insert(node_id, Arc::clone(&live));
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (ptx, prx) = mpsc::channel();
        let limit = crate::llm::with_retry_room(&req, limit);
        // A limit the node set for itself is kept to the second; the app's own goes on while
        // the answer is still coming.
        let heard = (!strict).then(crate::retry::Heard::new);
        let news = heard.clone();
        // The provider's own search is part of its answer.
        let by_own = always && way == crate::autoweb::Way::Own;
        let searched = Arc::new(AtomicBool::new(by_own));
        match &web {
            None if !by_own => self.runctl.searched.remove(&node_id),
            _ => self.runctl.searched.insert(node_id, Arc::clone(&searched)),
        };
        let status = (
            t(lang, "노드 '{title}' 웹 검색 중…").replace("{title}", &title),
            writing.clone(),
        );
        let rx = spawn_job(format!("job-generate-{node_id}"), move || {
            if let Some(news) = &news {
                crate::retry::listen(news);
            }
            if let Some(Err(e)) = schema {
                return JobResult::Error(JobError::Other(e));
            }
            let mut req = req;
            if let Err(e) = add_attachments(&mut req, &files, cut_note, &ptx) {
                return JobResult::Error(e);
            }
            if let Err(e) = add_data_analysis(lang, &mut req, &data, &files) {
                return JobResult::Error(e);
            }
            let wanted = || !worker_cancel.load(Ordering::Relaxed);
            let say = |text: String| {
                let _ = ptx.send(text);
            };
            let given = video.map(|job| job.add_to(&mut req, &wanted, &say));
            let mut given = match given.transpose() {
                // Kept to the end: an uploaded video is deleted with it.
                Ok(given) => given,
                Err(e) => return JobResult::Error(e),
            };
            if let Some(given) = &mut given
                && let Some((text, model)) = given.done()
            {
                let usage = None;
                return given.finish(JobResult::Llm { text, usage, model }, &req.model);
            }
            let mut on_delta = |piece: &str| {
                if worker_cancel.load(Ordering::Relaxed) {
                    return false;
                }
                crate::retry::news();
                if let Ok(mut text) = live.lock() {
                    text.push_str(piece);
                }
                true
            };
            let on_search = |begins: bool| {
                // What it said before it asked for a search is no part of the answer.
                if let Ok(mut text) = live.lock() {
                    text.clear();
                }
                say(if begins { &status.0 } else { &status.1 }.clone());
            };
            let searching = web.as_ref().map(|cfg| crate::autoweb::Searching {
                inner: client.as_ref(),
                cfg,
                when: words
                    .as_deref()
                    .map_or(crate::autoweb::When::Asked, crate::autoweb::When::Always),
                stop: &worker_cancel,
                found: &searched,
                say: &on_search,
            });
            let client: &dyn LlmClient = match &searching {
                Some(searching) => searching,
                None => client.as_ref(),
            };
            let first = client.generate_stream(&req, &mut on_delta);
            let out = crate::llm::ask_again(client, &req, first, |r| {
                client.generate_stream(r, &mut on_delta)
            });
            let out = JobResult::from_llm(out, &req.model);
            if let Some(given) = &given {
                return given.finish(out, &req.model);
            }
            match out {
                // The answer must be the JSON object, whatever the provider wrapped it in.
                JobResult::Llm { text, usage, model } if extract => {
                    match crate::exec::extract_answer(&spec, &text) {
                        Ok(json) => JobResult::Llm {
                            text: json,
                            usage,
                            model,
                        },
                        // Paid for, usable or not (12-22, R16).
                        Err(e) => JobResult::Error(JobError::Parse(e).after(usage)),
                    }
                }
                other => other,
            }
        });
        if let Some(from) = from {
            let job = crate::writeon::WriteOn::new(rx, from, cancel, limit, heard);
            self.write_on.insert(node_id, job);
            return;
        }
        self.pending.insert(
            node_id,
            PendingJob {
                rx,
                progress: Some(prx),
                started: Instant::now(),
                timeout: limit,
                kind: JobKind::Generate,
                cancel: Some(cancel),
            },
        );
        if let Some(heard) = heard {
            self.runctl.heard.insert(node_id, heard);
        }
        self.record_skill_uses(node_id, prep.uses);
        self.status = writing;
        if untold {
            self.look_up_video(node_id);
        }
    }

    /// S11: a Claude node with hosted skills: Claude runs them in its code-execution
    /// container; the files they make are saved into the file-node folder.
    pub(crate) fn spawn_hosted(&mut self, node_id: usize) {
        let lang = self.config.lang;
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id).cloned() else {
            return;
        };
        if self.node_provider(&node) != Provider::Claude {
            self.status = t(
                lang,
                "노드 '{title}': 샌드박스 스킬은 Claude 노드에서만 됩니다.",
            )
            .replace("{title}", &node.title);
            return;
        }
        let mut hosted = Vec::new();
        for name in &node.hosted_skills {
            let name = name.trim();
            if crate::llm::ANTHROPIC_SKILLS.contains(&name) {
                hosted.push(crate::llm::HostedSkill {
                    kind: "anthropic".to_string(),
                    id: name.to_string(),
                });
            } else if let Some(up) = self.config.skill_uploads.iter().find(|u| u.name == name) {
                hosted.push(crate::llm::HostedSkill {
                    kind: "custom".to_string(),
                    id: up.skill_id.clone(),
                });
            } else {
                self.status = t(
                    lang,
                    "샌드박스 스킬 '{name}'을 모릅니다: pptx·xlsx·docx·pdf이거나 설정 → 스킬에서 Claude에 올린 스킬이어야 합니다.",
                )
                .replace("{name}", name);
                return;
            }
        }
        let prep = match self.prepare_skills(&node) {
            Ok(prep) => prep,
            Err(e) => {
                self.status = format!("{}: {e}", node.title);
                return;
            }
        };
        let (endpoint, _, _) = self.config.connection_for(Provider::Claude);
        // Container work runs longer than a plain answer. The connection waits as long as the
        // job may take: cut at a plain answer's time, a deck was thrown away half made, and
        // begun again.
        let limit = self.node_timeout(&node).saturating_mul(4);
        let client = ClaudeClient::new(endpoint, self.key_for(Provider::Claude), limit)
            .with_cache(self.config.claude_cache);
        let mut context = ancestor_context(&node, &self.nodes);
        context.extend(node.context.iter().cloned());
        push_feedback(&node, &mut context);
        let system = prep.system(if node.system.trim().is_empty() {
            node.mode.system_preset_in(lang).unwrap_or_default()
        } else {
            node.system.clone()
        });
        let prompt = feedback_prompt_on(&node, prep.prompt.as_deref().unwrap_or(&node.prompt));
        let model = self.node_model(&node);
        let images = match node_images(&node, &self.nodes) {
            Ok(images) => images,
            Err(e) => {
                self.status = format!("{}: {e}", node.title);
                return;
            }
        };
        let mut req = LlmRequest::new(prompt, context, model.clone())
            .with_options(node.temperature, node.max_tokens, system)
            .with_effort(node.effort.map(|e| e.key()))
            .with_images(images);
        let files = node.attachments.clone();
        let data = data_job(&node, &self.nodes);
        let mut uses = prep.uses;
        uses.extend(
            node.hosted_skills
                .iter()
                .map(|n| crate::skillapp::SkillUse {
                    name: n.trim().to_string(),
                    hash: String::new(),
                    how: crate::skillapp::SkillHow::Hosted,
                    truncated: false,
                }),
        );
        self.record_skill_uses(node_id, uses);
        let dir = std::path::PathBuf::from(self.config.file_dir.trim());
        // A cancel or time-out stops it before it saves files: it went on downloading them
        // into the file folder while the retry ran the same work again.
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        // A file that went only in part is said here too (12-27, D8).
        let cut_note = t(lang, CUT_NOTE);
        let (ptx, prx) = mpsc::channel();
        let rx = spawn_job(format!("job-hosted-{node_id}"), move || {
            if let Err(e) = add_attachments(&mut req, &files, cut_note, &ptx) {
                return JobResult::Error(e);
            }
            if let Err(e) = add_data_analysis(lang, &mut req, &data, &files) {
                return JobResult::Error(e);
            }
            let (out, files) = match client.generate_hosted(&req, &hosted) {
                Ok(r) => r,
                Err(e) => return JobResult::Error(JobError::from(e)),
            };
            let mut text = out.text;
            if !files.is_empty() {
                text.push_str("\n\n");
                text.push_str(t(lang, "[파일]"));
                for id in files {
                    if worker_cancel.load(Ordering::Relaxed) {
                        // The answer that made the files was billed.
                        return JobResult::Error(JobError::Cancelled.after(out.usage));
                    }
                    let saved = if dir.as_os_str().is_empty() {
                        Err("파일 노드 폴더가 없어 내려받지 않았습니다".to_string())
                    } else {
                        client
                            .download_file(&id)
                            .map_err(|e| e.to_string())
                            .and_then(|(name, bytes)| {
                                let bytes = crate::aimark::marked(&ext_of(&name), bytes);
                                crate::exec::write_bytes(&dir, &name, &bytes)
                            })
                    };
                    match saved {
                        Ok(path) => text.push_str(&format!("\n- {path}")),
                        Err(e) => text.push_str(&format!("\n- {id}: {e}")),
                    }
                }
            }
            JobResult::Llm {
                text,
                usage: out.usage,
                model,
            }
        });
        self.pending.insert(
            node_id,
            PendingJob {
                rx,
                progress: Some(prx),
                started: Instant::now(),
                timeout: limit,
                kind: JobKind::Generate,
                cancel: Some(cancel),
            },
        );
        self.status =
            t(lang, "노드 '{title}' Claude 샌드박스에서 실행 중…").replace("{title}", &node.title);
    }

    /// Judge: scores the direct inputs against the criteria with a schema-shaped answer.
    pub(crate) fn spawn_judge(&mut self, node_id: usize) {
        let lang = self.config.lang;
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id).cloned() else {
            return;
        };
        let inputs = crate::node::direct_inputs(&node, &self.nodes);
        // Candidate N is this list's N-th node, whatever finishes while the judge runs.
        self.judge_candidates
            .insert(node_id, crate::node::direct_input_ids(&node, &self.nodes));
        if inputs.is_empty() {
            self.status = t(
                lang,
                "노드 '{title}': 평가할 입력이 없습니다. 답을 낸 노드를 연결하세요.",
            )
            .replace("{title}", &node.title);
            return;
        }
        let client = self.node_client(&node);
        let mut context = self.judge_grounds(&node);
        let asked = crate::exec::judge_prompt(lang, &node.prompt, inputs.len(), &context);
        context.extend(inputs.iter().enumerate().map(|(i, doc)| {
            ContextBlock::new(
                crate::exec::judge_label(i + 1, &doc.title),
                doc.text.clone(),
            )
        }));
        let model_name = self.node_model(&node);
        self.note_model(model_name.clone());
        let req = LlmRequest::new(asked, context, model_name)
            .with_options(node.temperature, node.max_tokens, node.system.clone())
            .with_effort(node.effort.map(|e| e.key()))
            .with_schema(crate::exec::judge_schema());
        let limit = crate::llm::with_retry_room(&req, self.node_timeout(&node));
        let rx = spawn_job(
            format!("job-judge-{node_id}"),
            move || match JobResult::from_llm(crate::llm::full_retrying(&*client, &req), &req.model)
            {
                JobResult::Llm { text, usage, model } => {
                    match crate::exec::judge_verdict(&text, &inputs) {
                        Ok(v) => JobResult::Llm {
                            text: v.to_output(&inputs),
                            usage,
                            model,
                        },
                        Err(e) => JobResult::Error(JobError::Parse(e).after(usage)),
                    }
                }
                other => other,
            },
        );
        self.pending.insert(
            node_id,
            PendingJob {
                rx,
                progress: None,
                started: Instant::now(),
                timeout: limit,
                kind: JobKind::Generate,
                cancel: None,
            },
        );
        self.status = t(lang, "노드 '{title}' 평가 중…").replace("{title}", &node.title);
    }

    /// What judge `node`'s candidates were asked and given (`checked::grounds`).
    fn judge_grounds(&self, node: &PromptNode) -> Vec<ContextBlock> {
        let vars = self.active_vars();
        crate::checked::grounds(node, &self.nodes, &vars, self.config.lang, &|_| None)
    }

    /// What node `id` was asked and given, with a dataset's row in it: for the model that
    /// grades its answer.
    pub(crate) fn grounds_of(&self, id: usize, row: &[crate::store::RunVar]) -> Vec<ContextBlock> {
        let vars = crate::runctl::merged_vars(&self.vars, row);
        // A judge of this one answer, which is on no canvas.
        let mut judge = PromptNode::new(usize::MAX, String::new(), String::new(), true, [0.0; 2]);
        judge.inputs = vec![id];
        crate::checked::grounds(&judge, &self.nodes, &vars, self.config.lang, &|_| None)
    }

    /// Node `id` answered for good: says what is off about the answer (a verdict below the
    /// pass mark, fields left empty) in the status line and at the batch's end, where a run
    /// ended as if all had passed. False: the nodes after it must not go on, as a judge set
    /// to stop there has it.
    fn say_what_is_off(&mut self, id: usize) -> bool {
        let lang = self.config.lang;
        let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) else {
            return true;
        };
        let Some(said) = crate::checked::notice(lang, node) else {
            return true;
        };
        let title = node.title.clone();
        if let Some(text) = crate::checked::stopped_here(lang, node) {
            node.output = text;
            self.status = format!("{title}: {said}");
            return false;
        }
        self.status = format!("{} · {said}", self.status);
        let note = format!("{title}: {said}");
        // Every card says its own; the line names the first few.
        if self.batch.queue().contains(&id)
            && self.runctl.notes.len() < 6
            && !self.runctl.notes.contains(&note)
        {
            self.runctl.notes.push(note);
        }
        true
    }

    /// After a judge finished: below its pass score with tries left, sends the inputs that
    /// can use feedback back to run again and waits for them. Returns true when it did, so
    /// the judge does not count as finished yet.
    pub(crate) fn judge_retry(&mut self, judge_id: usize) -> bool {
        let lang = self.config.lang;
        let Some(judge) = self.nodes.iter().find(|n| n.id == judge_id).cloned() else {
            return false;
        };
        if judge.mode != NodeMode::Judge {
            return false;
        }
        let rounds = self.judge_rounds.get(&judge_id).copied().unwrap_or(0);
        let score = crate::exec::output_score(&judge.output);
        let pass = f64::from(judge.pass_score);
        if pass <= 0.0 || score.is_none_or(|s| s >= pass) || rounds >= judge.retries {
            self.judge_rounds.remove(&judge_id);
            return false;
        }
        // Another round costs as much again: a spent budget takes what it has.
        if self.batch.queue().contains(&judge_id) && self.budget_spent().is_some() {
            self.judge_rounds.remove(&judge_id);
            return false;
        }
        let mut sent = Vec::new();
        let candidates = self
            .judge_candidates
            .get(&judge_id)
            .cloned()
            .unwrap_or_else(|| crate::node::direct_input_ids(&judge, &self.nodes));
        let mut climbed = 0;
        let mut spared: Vec<String> = Vec::new();
        for (i, src) in candidates.into_iter().enumerate() {
            // An agent whose tools wrote or sent something would do it again, once for each
            // round (12-24, A4). One that only read may improve its answer, and so may one
            // whose own retry count says it may run again.
            if let Some(n) = self.nodes.iter().find(|n| n.id == src)
                && n.mode == NodeMode::Agent
                && n.enabled
                && n.retry_limit() == 0
                && self.agent_acted(src)
            {
                spared.push(n.title.clone());
                continue;
            }
            // Escalation: the next step of its fallback chain answers this round.
            let step = match self.nodes.iter().find(|n| n.id == src) {
                Some(n) if judge.escalate && n.mode.calls_provider() => {
                    let from = self.runctl.cascade.get(&src).copied().unwrap_or(0);
                    self.next_fallback(n, from)
                }
                _ => None,
            };
            let Some(node) = self.nodes.iter_mut().find(|n| n.id == src) else {
                continue;
            };
            if !node.enabled || !node.mode.takes_feedback() {
                continue;
            }
            node.feedback = crate::exec::output_feedback(&judge.output, i + 1);
            if let Some(step) = step {
                self.runctl.cascade.insert(src, step);
                climbed += 1;
            }
            if let Some(&step) = self.runctl.cascade.get(&src) {
                self.runctl.fallback.insert(src, step);
            }
            // The round it replaces was paid for: the budget keeps counting it, once a new
            // round really goes (one that did not start keeps its cost where it was).
            // An answer used again cost this run nothing: its card shows what it once cost.
            let paid = if node.reused {
                (0.0, 0)
            } else {
                (
                    node.last_cost.unwrap_or(0.0),
                    node.last_usage
                        .as_ref()
                        .map_or(0, crate::runctl::usage_tokens),
                )
            };
            self.keep_key(src);
            let went = if self.take_slot(src) {
                self.spawn_generate(src);
                self.pending.contains_key(&src)
            } else {
                // Starts when a slot frees, as a retry does.
                self.runctl.retry.insert(
                    src,
                    crate::runctl::RetryWait {
                        due: Instant::now(),
                    },
                );
                true
            };
            if went {
                sent.push(src);
                self.runctl.extra_usd += paid.0;
                self.runctl.extra_tokens += paid.1;
            }
        }
        if !spared.is_empty() {
            let names: Vec<&str> = spared.iter().map(String::as_str).collect();
            let note = t(
                lang,
                "도구로 쓰거나 보낸 에이전트라 평가가 다시 실행하지 않음: {names} (그 노드의 자동 재시도를 1 이상으로 두면 다시 실행)",
            )
            .replace("{names}", &crate::state::some_names(&names));
            self.status = note.clone();
            if self.batch.queue().contains(&judge_id) && !self.runctl.notes.contains(&note) {
                self.runctl.notes.push(note);
            }
        }
        if sent.is_empty() {
            self.judge_rounds.remove(&judge_id);
            return false;
        }
        // The judge runs again too: its next answer replaces this round's cost.
        if !judge.reused {
            self.runctl.extra_usd += judge.last_cost.unwrap_or(0.0);
            self.runctl.extra_tokens += judge
                .last_usage
                .as_ref()
                .map_or(0, crate::runctl::usage_tokens);
        }
        self.judge_rounds.insert(judge_id, rounds + 1);
        self.status = t(
            lang,
            "평가 {score}점 < 통과 {pass}점: {n}개 노드를 의견과 함께 다시 실행합니다 ({round}/{max})",
        )
        .replace("{score}", &format!("{:.1}", score.unwrap_or(0.0)))
        .replace("{pass}", &format!("{pass:.1}"))
        .replace("{n}", &sent.len().to_string())
        .replace("{round}", &(rounds + 1).to_string())
        .replace("{max}", &judge.retries.to_string());
        if climbed > 0 {
            self.status = format!(
                "{} · {}",
                self.status,
                t(lang, "더 강한 모델로 올림: {n}개").replace("{n}", &climbed.to_string())
            );
        }
        self.judge_wait.insert(judge_id, sent);
        true
    }

    /// A node left the job list: a judge waiting only on it runs again.
    pub(crate) fn settle_judge_waits(&mut self, finished: usize) {
        let ready: Vec<usize> = self
            .judge_wait
            .iter_mut()
            .filter_map(|(judge, waits)| {
                waits.retain(|w| *w != finished);
                waits.is_empty().then_some(*judge)
            })
            .collect();
        for judge in ready {
            self.judge_wait.remove(&judge);
            self.keep_key(judge);
            if !self.take_slot(judge) {
                self.runctl.retry.insert(
                    judge,
                    crate::runctl::RetryWait {
                        due: Instant::now(),
                    },
                );
                continue;
            }
            self.spawn_generate(judge);
            if !self.pending.contains_key(&judge) {
                self.judge_rounds.remove(&judge);
                self.fail_unstarted(judge);
            }
        }
    }

    /// Copies a node once per provider that has a key, links a judge to the copies, and
    /// runs them all. The copies keep the original's inputs, so they answer the same thing.
    pub(crate) fn compare_providers(&mut self, id: usize) {
        let lang = self.config.lang;
        let Some(src) = self.nodes.iter().find(|n| n.id == id).cloned() else {
            return;
        };
        if self.batch.is_active() {
            self.status = t(lang, "실행 중인 일괄 작업이 끝난 뒤 다시 시도하세요.").to_string();
            return;
        }
        if !src.mode.takes_feedback() || src.lacks_prompt() {
            self.status = t(
                lang,
                "AI 비교는 프롬프트가 있는 AI 답변 노드에서만 할 수 있습니다.",
            )
            .to_string();
            return;
        }
        let ready: Vec<Provider> = Provider::ALL
            .into_iter()
            // A model on this PC is left out: it may not be running, and it has no key to check.
            .filter(|p| p.bills() && self.provider_ready(*p))
            .collect();
        if ready.len() < 2 {
            self.status = t(
                lang,
                "AI 비교에는 키가 있는 공급자가 2개 이상 필요합니다 (지금 {n}개). 설정에서 키를 넣으세요.",
            )
            .replace("{n}", &ready.len().to_string());
            return;
        }
        if self.held_for_blanks(&[id]) {
            return;
        }
        // Each copy of an agent uses its tools for itself: what they write or send happens
        // once for every AI compared (12-24, A4).
        let acts = src.mode == NodeMode::Agent
            && self
                .agent_catalog(&self.mcp.connected_names())
                .iter()
                .any(|tool| tool.changes);
        let armed = self
            .runctl
            .compare_armed
            .take()
            .is_some_and(|(at, when)| at == id && when.elapsed() < PRESS_AGAIN);
        if acts && !armed {
            self.runctl.compare_armed = Some((id, Instant::now()));
            self.status = t(
                lang,
                "이 에이전트의 도구(쓰기·보내기 포함)가 AI {n}개에서 한 번씩 모두 실행됩니다. 그래도 비교하려면 한 번 더 누르세요.",
            )
            .replace("{n}", &ready.len().to_string());
            return;
        }
        self.push_undo();
        let size = src.canvas_size(self.zoom);
        let row_y = src.pos[1] + size[1] + 60.0;
        let src_provider = self.node_provider(&src);
        let mut ids = Vec::new();
        for (i, p) in ready.iter().enumerate() {
            let pos = [src.pos[0] + i as f32 * (size[0] + 30.0), row_y];
            let mut copy = src.cloned_with_id(self.next_id, pos);
            self.next_id += 1;
            copy.title = format!("{} · {}", src.title, p.short());
            copy.provider = Some(*p);
            copy.enabled = true;
            // Failing, it is told so: another AI's answer stood under its name (12-27, B8).
            copy.fallbacks.clear();
            // A model name belongs to one provider.
            if *p != src_provider {
                copy.model = None;
            }
            ids.push(copy.id);
            self.nodes.push(copy);
        }
        let mut judge = PromptNode::new(
            self.next_id,
            t(lang, "{} · 평가").replace("{}", &src.title),
            String::new(),
            true,
            [src.pos[0], row_y + size[1] + 60.0],
        );
        self.next_id += 1;
        judge.mode = NodeMode::Judge;
        judge.inputs = ids.clone();
        ids.push(judge.id);
        self.nodes.push(judge);
        self.selected = ids.iter().copied().collect();
        self.mark_dirty();
        self.start_batch(ids, BatchScope::Compare, 0, 0);
    }

    /// Approval: holds the inputs until a person approves (maybe edited) or rejects them.
    /// It has no deadline; cancel ends it like any job.
    pub(crate) fn spawn_approval(&mut self, node_id: usize) {
        let lang = self.config.lang;
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id).cloned() else {
            return;
        };
        let draft = crate::exec::joined(&crate::node::direct_inputs(&node, &self.nodes));
        let (tx, rx) = mpsc::channel();
        self.approvals.insert(node_id, (tx, draft, Vec::new()));
        self.runctl.auto_paused.remove(&node_id);
        self.pending.insert(
            node_id,
            PendingJob {
                rx,
                progress: None,
                started: Instant::now(),
                timeout: APPROVAL_WAIT,
                kind: JobKind::Exec,
                cancel: None,
            },
        );
        // Settings say approve at once: the text goes on as it came, and nobody is called.
        if self.config.auto_approve_nodes == crate::store::AutoApprove::Now {
            self.decide_approval(node_id, true);
            self.runctl.auto_approved.insert(node_id);
            self.status = t(lang, "노드 '{title}': 설정대로 자동 승인했습니다.")
                .replace("{title}", &node.title);
            return;
        }
        self.status = t(lang, "노드 '{title}': 승인을 기다립니다.").replace("{title}", &node.title);
        // A scheduled run has nobody watching the window: the alarm asks for the approval.
        self.launch_alarm(
            t(lang, "승인 대기: {title} — 앱에서 승인하거나 거절하세요.")
                .replace("{title}", &node.title),
        );
    }

    /// A system output to a folder nobody has approved yet waits for a person, who sees the
    /// real file it will write.
    fn ask_system_output(
        &mut self,
        node_id: usize,
        title: &str,
        paths: Vec<std::path::PathBuf>,
        draft: String,
    ) {
        let lang = self.config.lang;
        let (tx, rx) = mpsc::channel();
        self.approvals.insert(node_id, (tx, draft, paths));
        self.pending.insert(
            node_id,
            PendingJob {
                rx,
                progress: None,
                started: Instant::now(),
                timeout: APPROVAL_WAIT,
                kind: JobKind::Exec,
                cancel: None,
            },
        );
        self.status = t(lang, "노드 '{title}': 승인을 기다립니다.").replace("{title}", title);
        self.launch_alarm(
            t(lang, "승인 대기: {title} — 앱에서 승인하거나 거절하세요.").replace("{title}", title),
        );
    }

    /// Why an acting node waits for a person before it starts, if it does: the canvas is
    /// untrusted, or text from outside reaches a node that sends it or runs code with it.
    pub(crate) fn hold_reason(&self, id: usize) -> Option<crate::runctl::Hold> {
        if self.runctl.cleared.contains(&id) {
            return None;
        }
        let node = self.nodes.iter().find(|n| n.id == id)?;
        if self.untrusted && node.needs_trust() {
            return Some(crate::runctl::Hold::Untrusted);
        }
        if self.config.outside_text_gate && node.is_taint_sink() && !node.trust_inputs {
            if let Some(src) = crate::runctl::outside_source(&self.nodes, id) {
                return Some(crate::runctl::Hold::Outside(src));
            }
            // By the time it gets here the values are in: spawn_generate looked first.
            if self.runctl.caller_filled == Some(id)
                || self.uses_caller_vars(&node.prompt, &node.system)
            {
                return Some(crate::runctl::Hold::Caller);
            }
        }
        // A web search or crawl sends its own prompt to the search service or the pages:
        // with a caller's values in it, those leave this PC unseen.
        if self.config.outside_text_gate
            && node.sends_own_prompt_out()
            && !node.trust_inputs
            && (self.runctl.caller_filled == Some(id)
                || self.uses_caller_vars(&node.prompt, &node.system))
        {
            return Some(crate::runctl::Hold::Caller);
        }
        // A sub-canvas gets the caller's values as its run variables, and its own POST,
        // Python or notification nodes used them without anyone asked.
        if self.config.outside_text_gate
            && node.mode == NodeMode::SubCanvas
            && !node.trust_inputs
            && !self.caller_vars().is_empty()
        {
            return Some(crate::runctl::Hold::Caller);
        }
        None
    }

    /// The run variables an MCP caller passed for this run (none for a suite's row).
    fn caller_vars(&self) -> &[crate::store::RunVar] {
        if self.runctl.vars_from_suite {
            return &[];
        }
        self.runctl.vars_override.as_deref().unwrap_or_default()
    }

    /// The text names a value an MCP caller passed for this run.
    fn uses_caller_vars(&self, prompt: &str, system: &str) -> bool {
        let given = self.caller_vars();
        let uses = |text: &str| {
            given
                .iter()
                .any(|v| text.contains(&format!("{{{{var.{}}}}}", v.name)))
        };
        uses(prompt) || uses(system)
    }

    /// Holds an acting node like an approval: the card shows what it would run and with
    /// what; approving starts it, rejecting fails it (the nodes after it are skipped).
    fn hold_for_person(&mut self, node_id: usize, hold: crate::runctl::Hold) {
        let lang = self.config.lang;
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id) else {
            return;
        };
        let clip = |s: &str| -> String {
            let s = s.trim();
            match s.char_indices().nth(2000) {
                Some((at, _)) => format!("{}…", &s[..at]),
                None => s.to_string(),
            }
        };
        // These fill their variables only as they run: the person sees the values.
        let what = if node.fills_places() {
            let vars = self.active_vars();
            clip(
                &crate::runctl::fill_vars(&node.prompt, &vars)
                    .unwrap_or_else(|_| node.prompt.clone()),
            )
        } else {
            clip(&node.prompt)
        };
        let mode = crate::blueprint::mode_name_of(node);
        let title = node.title.clone();
        // What it runs, then (outside text) what it was given, each under its heading.
        let runs = t(lang, "실행할 내용 ({mode}):").replace("{mode}", mode);
        let draft = match &hold {
            crate::runctl::Hold::Untrusted => format!(
                "{}\n\n{runs}\n{what}",
                t(
                    lang,
                    "다른 곳에서 온 캔버스의 노드입니다. 승인하면 이 캔버스를 믿고 실행합니다."
                )
            ),
            crate::runctl::Hold::Caller => format!(
                "{}\n\n{runs}\n{what}",
                t(
                    lang,
                    "MCP로 실행을 시작한 쪽이 준 실행 변수가 이 노드에 들어갑니다. 승인하면 이번에 한 번 실행합니다."
                )
            ),
            crate::runctl::Hold::Outside(src) => {
                let from = self
                    .nodes
                    .iter()
                    .find(|n| n.id == *src)
                    .map(|n| n.title.clone())
                    .unwrap_or_default();
                let inputs = clip(&crate::exec::joined(&crate::node::direct_inputs(
                    node,
                    &self.nodes,
                )));
                format!(
                    "{}\n\n{runs}\n{what}\n\n{}\n{inputs}",
                    t(
                        lang,
                        "노드 '{from}'에서 온 외부 글이 입력에 섞여 있습니다. 승인하면 이번에 한 번 실행합니다."
                    )
                    .replace("{from}", &from),
                    t(lang, "받은 입력:")
                )
            }
        };
        // The inputs too: an input that ran again while it waited is not what was approved.
        // Built by the same function `release_held` compares with: storing the unfilled
        // prompt here while the release compared the filled one held a node with
        // `{{var.x}}` again after every approval.
        let shown = self.held_snapshot(node);
        let (tx, rx) = mpsc::channel();
        self.approvals.insert(node_id, (tx, draft, Vec::new()));
        self.runctl.auto_paused.remove(&node_id);
        self.runctl.held.insert(node_id, hold);
        self.runctl.held_text.insert(node_id, shown);
        self.pending.insert(
            node_id,
            PendingJob {
                rx,
                progress: None,
                started: Instant::now(),
                timeout: APPROVAL_WAIT,
                kind: JobKind::Exec,
                cancel: None,
            },
        );
        self.status =
            t(lang, "노드 '{title}': 실행하기 전에 확인을 기다립니다.").replace("{title}", &title);
        self.launch_alarm(
            t(lang, "확인 대기: {title} — 앱에서 승인하거나 거절하세요.")
                .replace("{title}", &title),
        );
    }

    /// How long a waiting approval waits for a person in all before it approves itself, if
    /// the settings say it does. Never for a canvas from elsewhere (trusting it is a person's
    /// call) nor for a system output, which has its own switch.
    pub(crate) fn auto_approve_wait(&self, id: usize) -> Option<Duration> {
        use crate::store::AutoApprove;
        if self.runctl.auto_paused.contains(&id) {
            return None;
        }
        let (_, _, target) = self.approvals.get(&id)?;
        let secs = || {
            let range = crate::store::AUTO_APPROVE_SECS;
            let secs = self
                .config
                .auto_approve_secs
                .clamp(*range.start(), *range.end());
            Some(Duration::from_secs(u64::from(secs)))
        };
        match self.runctl.held.get(&id) {
            Some(crate::runctl::Hold::Untrusted) => None,
            // Outside text never goes at once: turning the check off is that.
            Some(_) => match self.config.auto_approve_outside {
                AutoApprove::Ask => None,
                AutoApprove::After | AutoApprove::Now => secs(),
            },
            None if !target.is_empty() => None,
            None => match self.config.auto_approve_nodes {
                AutoApprove::Ask => None,
                AutoApprove::After => secs(),
                AutoApprove::Now => Some(Duration::ZERO),
            },
        }
    }

    /// Time left before a waiting approval approves itself (zero: due now).
    pub(crate) fn auto_approve_left(&self, id: usize) -> Option<Duration> {
        let wait = self.auto_approve_wait(id)?;
        let started = self.pending.get(&id)?.started;
        Some(wait.saturating_sub(started.elapsed()))
    }

    /// Approves what waited past its time with nobody answering, as the settings ask.
    fn auto_approve_due(&mut self) {
        let lang = self.config.lang;
        let approvals = &self.approvals;
        self.runctl
            .auto_paused
            .retain(|id| approvals.contains_key(id));
        let mut due: Vec<usize> = self
            .approvals
            .keys()
            .copied()
            .filter(|id| self.auto_approve_left(*id).is_some_and(|d| d.is_zero()))
            .collect();
        due.sort_unstable();
        for id in due {
            let title = self
                .nodes
                .iter()
                .find(|n| n.id == id)
                .map(|n| n.title.clone())
                .unwrap_or_default();
            self.decide_approval(id, true);
            // After the release: starting the node again clears the mark.
            self.runctl.auto_approved.insert(id);
            self.status = t(
                lang,
                "노드 '{title}': 답이 없어 설정대로 자동 승인했습니다.",
            )
            .replace("{title}", &title);
        }
    }

    /// A person stops a waiting approval from answering itself: it waits for them now.
    pub(crate) fn pause_auto_approve(&mut self, id: usize) {
        if self.approvals.contains_key(&id) {
            self.runctl.auto_paused.insert(id);
        }
    }

    /// A person trusts this canvas: its waiting acting nodes go on (they may still stop for
    /// outside text), and undo does not bring the distrust back.
    pub(crate) fn trust_canvas(&mut self) {
        self.untrusted = false;
        self.assist.trusted();
        // This document's steps only: a swap snapshot holds another document, which keeps
        // its own say (trusting Y then undoing back to X used to bring X back trusted).
        let this_doc = |s: &&mut crate::state::UndoSnap| !s.doc_swap;
        for snap in self.undo.iter_mut().rev().take_while(this_doc) {
            snap.untrusted = false;
        }
        for snap in self.redo.iter_mut().rev().take_while(this_doc) {
            snap.untrusted = false;
        }
        self.mark_dirty();
        let waiting: Vec<usize> = self
            .runctl
            .held
            .iter()
            .filter(|(_, h)| **h == crate::runctl::Hold::Untrusted)
            .map(|(id, _)| *id)
            .collect();
        for id in waiting {
            self.runctl.held.remove(&id);
            self.release_held(id, false);
        }
    }

    /// What a held node is approved with: its prompt and system with the run variables
    /// filled in (as it runs), and its direct inputs. One function for the hold and the
    /// release, so the two can never be built differently.
    fn held_snapshot(&self, node: &PromptNode) -> (String, String, String) {
        let vars = self.active_vars();
        let filled = self.runctl.prefilled == Some(node.id);
        let fill = |text: &str| {
            if filled {
                return text.to_string();
            }
            crate::runctl::fill_vars(text, &vars).unwrap_or_else(|_| text.to_string())
        };
        (
            fill(&node.prompt),
            fill(&node.system),
            crate::exec::joined(&crate::node::direct_inputs(node, &self.nodes)),
        )
    }

    /// A person let a held node through: it starts now, as it would have. `cleared`: the
    /// person saw what it is given, so it is not asked again; otherwise (the canvas was
    /// trusted) outside text in its inputs may still hold it.
    fn release_held(&mut self, node_id: usize, cleared: bool) {
        self.approvals.remove(&node_id);
        self.pending.remove(&node_id);
        // Changed while it waited (card, editor, undo): the person did not see this one, so
        // it asks again instead of running.
        // What was shown had the run variables filled in, as the node runs.
        let shown = self.runctl.held_text.remove(&node_id);
        let same = self
            .nodes
            .iter()
            .find(|n| n.id == node_id)
            .is_some_and(|n| shown.as_ref() == Some(&self.held_snapshot(n)));
        if cleared && same {
            self.runctl.cleared.insert(node_id);
        }
        // Trusting a canvas lets all its held nodes go at once: past the run limits the
        // rest wait for a slot, as a retry does.
        if !self.take_slot(node_id) {
            self.runctl.retry.insert(
                node_id,
                crate::runctl::RetryWait {
                    due: Instant::now(),
                },
            );
            return;
        }
        self.spawn_generate(node_id);
        if !self.pending.contains_key(&node_id) {
            // It did not start: the pass is not left for a later run.
            self.runctl.cleared.remove(&node_id);
        }
        let in_batch = match &self.batch {
            BatchState::Running { queue, done, .. } => {
                queue.contains(&node_id) && !done.contains(&node_id)
            }
            BatchState::Idle => false,
        };
        if in_batch && !self.pending.contains_key(&node_id) {
            // With its reason on the card: the answer before stayed there and was recorded
            // as this run's (12-26, A7).
            self.fail_unstarted(node_id);
            self.finish_batch_if_idle();
        }
    }

    /// The report design the settings hold, for the files a run saves.
    pub(crate) fn file_design(&self) -> crate::reportdesign::Design {
        crate::reportdesign::current(
            &self.config.report_design,
            &crate::theme::palette(self.config.theme),
        )
    }

    /// Whether an AI wrote any of what reaches node `id`: its own answer, or one on the way
    /// to it.
    pub(crate) fn ai_wrote(&self, id: usize) -> bool {
        ai_wrote_in(&self.nodes, id, &|n| self.node_provider(n))
    }

    /// A person's answer to an approval node: the (edited) text goes on, or a rejection
    /// fails the node so the nodes after it are skipped.
    pub(crate) fn decide_approval(&mut self, node_id: usize, approve: bool) {
        let lang = self.config.lang;
        // A code handed to an MCP caller is for this one wait only.
        self.mcp_asks.remove(&node_id);
        if let Some(hold) = self.runctl.held.remove(&node_id) {
            if !approve {
                if let Some((tx, _, _)) = self.approvals.remove(&node_id) {
                    let _ = tx.send(JobResult::Error(JobError::Rejected));
                }
                // Feedback is for the round that did not run; kept, the next unrelated run
                // sent it and could not be reused.
                if let Some(n) = self.nodes.iter_mut().find(|n| n.id == node_id) {
                    n.feedback = None;
                }
                return;
            }
            if hold == crate::runctl::Hold::Untrusted {
                self.trust_canvas();
                self.release_held(node_id, false);
            } else {
                self.release_held(node_id, true);
            }
            return;
        }
        let Some((tx, text, target)) = self.approvals.remove(&node_id) else {
            return;
        };
        if approve && !target.is_empty() {
            for path in &target {
                crate::sysout::approve_folder(&mut self.config.system_output_folders, path);
            }
            self.mark_dirty();
            let node = self.nodes.iter().find(|n| n.id == node_id);
            let title = node.map(|n| n.title.clone()).unwrap_or_default();
            let form = node.and_then(|n| n.form_file.clone());
            let (design, ai) = (self.file_design(), self.ai_wrote(node_id));
            crate::aside::spawn("system-output", move || {
                let _ = tx.send(save_system_output(
                    lang,
                    &target,
                    &text,
                    &title,
                    &design,
                    (form.as_deref(), ai),
                ));
            });
            return;
        }
        let _ = lang;
        let _ = tx.send(if approve {
            JobResult::Text(text)
        } else {
            JobResult::Error(JobError::Rejected)
        });
    }

    /// Sub-canvas: loads the saved canvas named in the prompt and runs it in the background.
    /// The file is read on the job's thread: a canvas on a slow or cloud-only drive held
    /// the window while it came.
    pub(crate) fn spawn_subcanvas(&mut self, node_id: usize) {
        // Its agents use the servers too.
        if !self.config.mcp_auto.is_empty() && self.waits_for_tools(node_id) {
            return;
        }
        let lang = self.config.lang;
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id).cloned() else {
            return;
        };
        let path = crate::store::canvas_path(&node.prompt)
            .display()
            .to_string();
        // What the file decides (its values, limit, memory) is filled in once it is read.
        // One run by itself, or beside a batch, has a budget of its own.
        let alone = !self.batch.queue().contains(&node_id);
        let mut runner = crate::subcanvas::SubRunner {
            clients: Provider::ALL
                .into_iter()
                .map(|p| (p, self.client_for(p)))
                .collect(),
            timed: Some(self.client_maker(false)),
            threads: Some(self.client_maker(true)),
            ready: Provider::ALL
                .into_iter()
                .filter(|p| self.provider_ready(*p))
                .collect(),
            models: Provider::ALL
                .into_iter()
                .map(|p| (p, self.config.model_for(p)))
                .collect(),
            default_provider: self.node_provider(&node),
            cfg: self.job_config(),
            media: self.media_access(),
            film: self.video_help(self.timeout()),
            vars: Vec::new(),
            stack: Vec::new(),
            outside: self.config.outside_text_gate
                && !node.trust_inputs
                && crate::runctl::outside_source(&self.nodes, node_id).is_some(),
            ai: node.inputs.iter().any(|id| self.ai_wrote(*id)),
            untrusted: false,
            limit: 1,
            one_per_group: false,
            kbs: self
                .config
                .knowledge
                .iter()
                .map(|kb| {
                    let e: Arc<dyn crate::knowledge::Embedder> = Arc::new(self.embedder_for(kb));
                    (kb.name.clone(), e)
                })
                .collect(),
            kb_names: self
                .config
                .knowledge
                .iter()
                .flat_map(|kb| kb.aliases.iter().map(|a| (a.clone(), kb.name.clone())))
                // A base that has the name now keeps it.
                .filter(|(a, _)| self.config.knowledge.iter().all(|kb| kb.name != *a))
                .collect(),
            mcp: self
                .mcp
                .connected_names()
                .iter()
                .filter_map(|name| self.mcp.get(name).map(|c| (name.clone(), c)))
                .collect(),
            tools: self.agent_catalog(&self.mcp.connected_names()),
            ask: self.asked_first(),
            memory: Vec::new(),
            skills: self.skills_by_name(),
            offered: self.skills_for_agents(),
            seat: self.runctl.flow.seat(node_id, alone),
        };
        let active_vars = self.active_vars();
        // From its first call on it counts the canvas's own, which are told only while a
        // sub-canvas is at work, and what the run has spent.
        self.slots_used();
        self.batch_spent();
        let app_limit = self.config.max_concurrent;
        let per_node = self.node_timeout(&node);
        let input = crate::exec::joined(&crate::node::direct_inputs(&node, &self.nodes));
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (ptx, prx) = mpsc::channel();
        let label =
            t(lang, "노드 '{title}' 하위 캔버스 {done}/{n}").replace("{title}", &node.title);
        let unread = t(lang, "노드 '{title}': 하위 캔버스를 읽지 못했습니다 — {e}")
            .replace("{title}", &node.title);
        let rx = spawn_job(format!("job-sub-{node_id}"), move || {
            let doc = std::fs::read_to_string(&path)
                .map_err(|e| format!("{path}: {e}"))
                .and_then(|text| crate::store::StoredDoc::from_json(&text));
            let mut doc = match doc {
                Ok(doc) => doc,
                Err(e) => return JobResult::Error(JobError::Other(unread.replace("{e}", &e))),
            };
            // The file cannot vouch for itself: its "run even with outside text" marks go.
            for n in &mut doc.nodes {
                n.trust_inputs = false;
            }
            runner.stack = vec![
                std::path::Path::new(&path)
                    .canonicalize()
                    .unwrap_or_else(|_| std::path::PathBuf::from(&path)),
            ];
            // The sub-canvas's own values, overlaid with this run's.
            runner.vars = crate::runctl::merged_vars(&doc.vars, &active_vars);
            runner.limit = crate::subcanvas::limit_for(&doc.config, app_limit);
            runner.one_per_group = crate::subcanvas::one_per_group(&doc.config);
            runner.untrusted = doc.untrusted;
            runner.memory = crate::subcanvas::file_memory(&doc.extras.memory);
            // A node's time for each node it runs, kept here now that only this thread
            // knows how many there are.
            let limit = crate::subcanvas::time_limit(&doc.nodes, per_node, chrono::Local::now());
            let _ = ptx.send(format!("{SUB_LIMIT_MARK}{}", limit.as_secs()));
            let finished = Arc::new(AtomicBool::new(false));
            let timed_out = Arc::new(AtomicBool::new(false));
            {
                let (finished, timed_out, cancel) = (
                    Arc::clone(&finished),
                    Arc::clone(&timed_out),
                    Arc::clone(&worker_cancel),
                );
                // Only looked at: held, the seat would stay after the canvas ended.
                let seat = Arc::downgrade(&runner.seat);
                crate::aside::spawn("sub-canvas-clock", move || {
                    let started = Instant::now();
                    while !finished.load(Ordering::Relaxed) {
                        // The time it waited for the others' calls to end is not its own.
                        let stalled = seat.upgrade().map_or(Duration::ZERO, |s| s.stalled());
                        if started.elapsed() >= limit + stalled {
                            timed_out.store(true, Ordering::Relaxed);
                            cancel.store(true, Ordering::Relaxed);
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                });
            }
            let progress = |done: usize, n: usize| {
                let _ = ptx.send(
                    label
                        .replace("{done}", &done.to_string())
                        .replace("{n}", &n.to_string()),
                );
            };
            let ran =
                crate::subcanvas::run_sub(&runner, doc.nodes, &input, &worker_cancel, &progress);
            finished.store(true, Ordering::Relaxed);
            match ran {
                Ok(out) => JobResult::Priced {
                    text: out.text,
                    usage: out.usage,
                    model: out.model,
                    cost: out.cost,
                },
                // What its calls spent goes with the error: a failure after paid calls
                // is still paid for.
                Err(e) if timed_out.load(Ordering::Relaxed) => JobResult::Error(match e.usage {
                    Some(u) => JobError::SpentPriced(Box::new(JobError::Timeout), u, e.cost),
                    None => JobError::Timeout,
                }),
                Err(e) => JobResult::Error(e.into_job_error()),
            }
        });
        self.pending.insert(
            node_id,
            PendingJob {
                rx,
                progress: Some(prx),
                started: Instant::now(),
                // The job keeps the real limit; this only catches a thread that never ends.
                timeout: per_node.saturating_mul(SUB_TIMEOUT_BACKSTOP),
                kind: JobKind::Generate,
                cancel: Some(cancel),
            },
        );
        self.status =
            t(lang, "노드 '{title}' 하위 캔버스 실행 중…").replace("{title}", &node.title);
    }

    /// Map: runs the prompt once per input item, a few at a time, and collects the answers.
    pub(crate) fn spawn_map(&mut self, node_id: usize) {
        let lang = self.config.lang;
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id).cloned() else {
            return;
        };
        let text = crate::exec::joined(&crate::node::direct_inputs(&node, &self.nodes));
        let items = crate::exec::split_items(&text);
        if items.is_empty() {
            self.status = t(
                lang,
                "노드 '{title}': 반복할 항목이 없습니다. 목록을 내는 노드를 연결하세요.",
            )
            .replace("{title}", &node.title);
            return;
        }
        if items.len() > crate::exec::MAP_MAX_ITEMS {
            self.status = t(
                lang,
                "노드 '{title}': 항목 {n}개 — 반복은 한 번에 {max}개까지입니다.",
            )
            .replace("{title}", &node.title)
            .replace("{n}", &items.len().to_string())
            .replace("{max}", &crate::exec::MAP_MAX_ITEMS.to_string());
            return;
        }
        let client = self.node_client(&node);
        let model_name = self.node_model(&node);
        let prep = match self.prepare_skills(&node) {
            Ok(prep) => prep,
            Err(e) => {
                self.status = format!("{}: {e}", node.title);
                return;
            }
        };
        self.note_model(model_name.clone());
        let system = prep.system(node.system.clone());
        // A `/skill` at its start is the skill's name, not words for the AI (12-27, B6).
        let asked = prep.prompt.clone().unwrap_or_else(|| node.prompt.clone());
        self.record_skill_uses(node_id, prep.uses);
        let reqs: Vec<LlmRequest> = items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                LlmRequest::new(
                    crate::exec::item_prompt(&asked, item, i + 1),
                    node.context.clone(),
                    model_name.clone(),
                )
                .with_options(node.temperature, node.max_tokens, system.clone())
                .with_effort(node.effort.map(|e| e.key()))
            })
            .collect();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (ptx, prx) = mpsc::channel();
        let label = t(lang, "노드 '{title}' 반복 {done}/{n}").replace("{title}", &node.title);
        let total = items.len();
        // The map's own calls share its provider's limit.
        let workers = if self.node_provider(&node).is_remote() {
            MAP_WORKERS.min(self.provider_cap(self.node_provider(&node)))
        } else {
            MAP_WORKERS
        };
        let waves = total.div_ceil(workers) as u32;
        let rx = spawn_job(format!("job-map-{node_id}"), move || {
            run_map(
                &*client,
                &items,
                &reqs,
                workers,
                &worker_cancel,
                lang,
                |done, n| {
                    let _ = ptx.send(
                        label
                            .replace("{done}", &done.to_string())
                            .replace("{n}", &n.to_string()),
                    );
                },
            )
        });
        self.pending.insert(
            node_id,
            PendingJob {
                rx,
                progress: Some(prx),
                started: Instant::now(),
                // Each call keeps to the node's limit by itself; what a server asked to wait
                // is on top.
                timeout: self.node_timeout(&node).saturating_mul(waves + 1)
                    + Duration::from_secs(MAP_LONGEST_WAIT * u64::from(MAP_ITEM_TRIES)),
                kind: JobKind::Generate,
                cancel: Some(cancel),
            },
        );
        self.status = t(lang, "노드 '{title}' 반복 0/{n}")
            .replace("{title}", &node.title)
            .replace("{n}", &total.to_string());
    }

    /// Template, merge, regex and wait nodes: work on the direct inputs without a model.
    pub(crate) fn spawn_local(&mut self, node_id: usize) {
        let lang = self.config.lang;
        if self.pending.contains_key(&node_id) {
            return;
        }
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id).cloned() else {
            return;
        };
        let inputs = crate::node::direct_inputs(&node, &self.nodes);
        let spec = node.prompt.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let mut timeout = self.node_timeout(&node);
        let job: Box<dyn FnOnce() -> JobResult + Send> = match node.mode {
            NodeMode::SystemWrite => {
                let target = if self.config.system_output {
                    crate::sysout::targets(&spec, &node.title)
                } else {
                    Err("시스템 출력이 꺼져 있습니다. 설정의 '시스템 출력'에서 켜세요".to_string())
                };
                let content = crate::exec::joined(&inputs);
                if let Ok(paths) = &target {
                    let approved = &self.config.system_output_folders;
                    if !self.config.system_output_auto
                        && !content.trim().is_empty()
                        && !paths
                            .iter()
                            .all(|p| crate::sysout::folder_approved(approved, p))
                    {
                        self.ask_system_output(node_id, &node.title, paths.clone(), content);
                        return;
                    }
                }
                let title = node.title.clone();
                let design = self.file_design();
                let (form, ai) = (node.form_file.clone(), self.ai_wrote(node_id));
                Box::new(move || match target {
                    Ok(paths) => {
                        let form = (form.as_deref(), ai);
                        save_system_output(lang, &paths, &content, &title, &design, form)
                    }
                    Err(e) => JobResult::Error(JobError::Other(e)),
                })
            }
            mode => {
                if mode == NodeMode::Wait
                    && let Ok(d) = crate::exec::wait_duration(&spec, chrono::Local::now())
                {
                    timeout = d + Duration::from_secs(60);
                }
                let mut ctx = LocalCtx::of(&self.config, timeout);
                if node.fills_places() {
                    ctx.vars = self.active_vars();
                }
                if mode == NodeMode::FileWrite {
                    ctx.ai = self.ai_wrote(node_id);
                    if let Some(form) = &node.form_file {
                        ctx.form = Some((form.clone(), self.file_design()));
                    }
                }
                let files = node.attachments.clone();
                Box::new(move || run_local(mode, &spec, &inputs, &files, &ctx, &worker_cancel))
            }
        };
        // A template or a merge is a few string operations: answered here, taken by the
        // next poll (in this same frame, see `poll_jobs`) instead of a thread's start.
        let rx = if matches!(node.mode, NodeMode::Template | NodeMode::Merge) {
            let (tx, rx) = mpsc::channel();
            let _ = tx.send(job());
            rx
        } else {
            spawn_job(format!("job-local-{node_id}"), job)
        };
        self.pending.insert(
            node_id,
            PendingJob {
                rx,
                progress: None,
                started: Instant::now(),
                timeout,
                kind: JobKind::Exec,
                cancel: Some(cancel),
            },
        );
        self.status = t(lang, "노드 '{title}' 실행 중…").replace("{title}", &node.title);
    }

    /// Who can help an AI that takes no video with one, each with its own key.
    pub(crate) fn video_help(&self, limit: Duration) -> crate::videowatch::Help {
        let media = self.media_access();
        let limit = limit.max(crate::webvideo::LEAST_TIME);
        let helper = |p: Provider, model: String| {
            let client = self.client_timed(p, limit);
            self.provider_ready(p)
                .then_some(crate::videowatch::Helper { client, model })
        };
        crate::videowatch::Help {
            gemini_at: crate::webvideo::Gemini {
                endpoint: media.gemini_endpoint,
                key: media.gemini_key,
            },
            gemini: helper(Provider::Gemini, self.config.model_for(Provider::Gemini)),
            flash: helper(Provider::DeepSeek, crate::llm::DEEPSEEK_EYES.to_string()),
            ears: self.video_ears(),
        }
    }

    /// Addresses and keys of the paid picture and voice engines.
    pub(crate) fn media_access(&self) -> crate::picture::MediaAccess {
        crate::picture::MediaAccess {
            gemini_endpoint: self.config.connection_for(Provider::Gemini).0,
            gemini_key: self.speech_key(Provider::Gemini),
            openai_endpoint: self.config.connection_for(Provider::OpenAi).0,
            openai_key: self.speech_key(Provider::OpenAi),
        }
    }

    /// `media_text` of a node on the canvas.
    pub(crate) fn media_text_of(&self, node: &PromptNode) -> Result<String, JobError> {
        media_text(
            &node.prompt,
            crate::node::direct_inputs(node, &self.nodes),
            &ancestor_context(node, &self.nodes),
            &self.active_vars(),
        )
    }

    /// A node that cannot begin its work ends as one that failed at it.
    pub(crate) fn fail_at_once(&mut self, node_id: usize, kind: JobKind, why: JobError) {
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(JobResult::Error(why));
        self.pending.insert(
            node_id,
            PendingJob {
                rx,
                progress: None,
                started: Instant::now(),
                timeout: Duration::from_secs(60),
                kind,
                cancel: None,
            },
        );
    }

    /// Image/audio generation. Returns the resulting file path as text.
    pub(crate) fn spawn_media(&mut self, node_id: usize, media: MediaKind) {
        let lang = self.config.lang;
        if self.pending.contains_key(&node_id) {
            return;
        }
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id).cloned() else {
            return;
        };
        if node.lacks_prompt() {
            self.status =
                t(lang, "노드 '{}': 프롬프트가 비어 있습니다.").replace("{}", &node.title);
            return;
        }
        let text = match self.media_text_of(&node) {
            Ok(text) => text,
            Err(e) => return self.fail_at_once(node_id, JobKind::Media { media }, e),
        };
        let stem = format!("node_{}_{}_{}", node_id, node.run_count + 1, unix_ms());
        let own = self.node_timeout(&node);
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let name = format!("job-media-{node_id}");
        // The jobs that send keep their own time, so their own error (what was billed, that
        // it is not sent again) gets here before the run's time-out does.
        let grace = Duration::from_secs(30);
        let (rx, timeout) = if media == MediaKind::Image {
            let mut job = crate::picture::PictureJob::new(
                node.image,
                self.config.image_models.clone(),
                self.media_access(),
            );
            job.text = text;
            job.stem = stem;
            job.seed = node_id as u32;
            job.references = node.picture_references(&self.nodes);
            let limit = job.limit(own);
            let rx = spawn_job(name, move || {
                job.run(limit, &|| worker_cancel.load(Ordering::Relaxed))
            });
            (rx, limit + grace)
        } else if let Some(job) =
            crate::voice::Reader::of(&node, &self.config.speech, &self.media_access(), &text)
        {
            let live = Arc::new(std::sync::Mutex::new(String::new()));
            self.streams.insert(node_id, Arc::clone(&live));
            let (each, limit) = job.times(own);
            let rx = spawn_job(name, move || {
                let progress = |d: usize, n: usize| {
                    if let Ok(mut l) = live.lock() {
                        *l = format!("{} · {d}/{n}", job.name());
                    }
                };
                make_paid_speech(&job, &stem, own, &worker_cancel, &progress)
            });
            (rx, limit + each + grace)
        } else {
            let timeout = (own * 3).max(Duration::from_secs(120));
            let rx = spawn_job(name, move || {
                make_speech(text, stem, timeout, &worker_cancel)
            });
            (rx, timeout)
        };
        self.pending.insert(
            node_id,
            PendingJob {
                rx,
                progress: None,
                started: Instant::now(),
                timeout,
                kind: JobKind::Media { media },
                cancel: Some(cancel),
            },
        );
        let kind_label = match media {
            MediaKind::Image => t(lang, "이미지"),
            MediaKind::Audio => t(lang, "오디오"),
        };
        self.status = t(lang, "노드 '{title}' {kind} 생성 중…")
            .replace("{title}", &node.title)
            .replace("{kind}", kind_label);
    }

    /// Python node: runs the prompt as code and uses stdout as the result.
    pub(crate) fn spawn_python(&mut self, node_id: usize) {
        let lang = self.config.lang;
        if self.pending.contains_key(&node_id) {
            return;
        }
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id).cloned() else {
            return;
        };
        if node.prompt.trim().is_empty() {
            self.status =
                t(lang, "노드 '{}': 프롬프트가 비어 있습니다.").replace("{}", &node.title);
            return;
        }
        let code = node.prompt.clone();
        // Upstream outputs (per the node's input scope) and its own context blocks.
        let mut blocks = ancestor_context(&node, &self.nodes);
        blocks.extend(node.context.iter().cloned());
        let inputs = python_inputs(&blocks);
        let timeout = self.node_timeout(&node);
        let env_all = self.config.python_env_all;
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let rx = spawn_job(format!("job-python-{node_id}"), move || {
            run_python(&code, &inputs, timeout, &worker_cancel, env_all)
        });
        self.pending.insert(
            node_id,
            PendingJob {
                rx,
                progress: None,
                started: Instant::now(),
                timeout,
                kind: JobKind::Exec,
                cancel: Some(cancel),
            },
        );
        self.status = t(lang, "노드 '{title}' 파이썬 실행 중…").replace("{title}", &node.title);
    }

    /// Web nodes: search (raw results), search + model answer, or crawl the listed URLs.
    pub(crate) fn spawn_web(&mut self, node_id: usize) {
        let lang = self.config.lang;
        if self.pending.contains_key(&node_id) {
            return;
        }
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id).cloned() else {
            return;
        };
        let timeout = self.node_timeout(&node);
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let cfg = self.job_config();
        let (job, label) = match node.mode {
            NodeMode::WebCrawl => {
                let prompt = node.prompt.clone();
                let job: Box<dyn FnOnce() -> JobResult + Send> =
                    Box::new(move || {
                        match web_fetch(NodeMode::WebCrawl, &prompt, &cfg, timeout, &worker_cancel)
                        {
                            Ok(text) => JobResult::Text(text),
                            Err(e) => JobResult::Error(e),
                        }
                    });
                (job, t(lang, "노드 '{title}' 웹 크롤링 중…"))
            }
            mode => {
                let answer = mode == NodeMode::WebAnswer;
                let mut query = node.prompt.trim().to_string();
                let client = self.node_client(&node);
                let mut context = ancestor_context(&node, &self.nodes);
                context.extend(node.context.iter().cloned());
                push_feedback(&node, &mut context);
                let mut system = if node.system.trim().is_empty() {
                    node.mode.system_preset_in(lang).unwrap_or_default()
                } else {
                    node.system.clone()
                };
                let model_name = self.node_model(&node);
                if answer {
                    // Its skills and effort too: the card offered them, and only a
                    // sub-canvas used them.
                    match self.prepare_skills(&node) {
                        Ok(prep) => {
                            system = prep.system(system);
                            // A `/skill` before the question is not looked for on the web.
                            if let Some(asked) = &prep.prompt {
                                query = asked.trim().to_string();
                            }
                            self.record_skill_uses(node_id, prep.uses);
                        }
                        Err(e) => {
                            self.status = format!("{}: {e}", node.title);
                            return;
                        }
                    }
                    self.note_model(model_name.clone());
                }
                let prompt = feedback_prompt_on(&node, &query);
                let (temperature, max_tokens) = (node.temperature, node.max_tokens);
                let effort = node.effort.map(|e| e.key());
                let job: Box<dyn FnOnce() -> JobResult + Send> = Box::new(move || {
                    let listed = match web_fetch(mode, &query, &cfg, timeout, &worker_cancel) {
                        Ok(text) => text,
                        Err(e) => return JobResult::Error(e),
                    };
                    if !answer {
                        return JobResult::Text(listed);
                    }
                    if worker_cancel.load(Ordering::Relaxed) {
                        return JobResult::Error(JobError::Cancelled);
                    }
                    // Results are outside text: they go in as reference data, not instructions.
                    let count = crate::web::listed_hits(&listed);
                    context.push(ContextBlock::new("web:search", listed));
                    let req = LlmRequest::new(prompt, context, model_name)
                        .with_options(temperature, max_tokens, system)
                        .with_effort(effort);
                    let got = crate::llm::full_retrying(&*client, &req).map(|mut out| {
                        out.text = crate::autoweb::cites_checked(out.text, count, lang);
                        out
                    });
                    JobResult::from_llm(got, &req.model)
                });
                (
                    job,
                    if answer {
                        t(lang, "노드 '{title}' 웹 검색 후 답하는 중…")
                    } else {
                        t(lang, "노드 '{title}' 웹 검색 중…")
                    },
                )
            }
        };
        let rx = spawn_job(format!("job-web-{node_id}"), job);
        self.pending.insert(
            node_id,
            PendingJob {
                rx,
                progress: None,
                started: Instant::now(),
                // Search + answer is two network round trips; crawling reads several pages.
                timeout: timeout.saturating_mul(3),
                kind: JobKind::Exec,
                cancel: Some(cancel),
            },
        );
        self.status = label.replace("{title}", &node.title);
    }

    /// What an agent may do with `tool`: what the person said of it. Of one they said nothing
    /// of, a tool that deletes or changes things is asked about before each call, and any
    /// other is used. With such tools not allowed at all, no word opens one.
    pub(crate) fn agent_rule(&self, tool: &McpTool) -> ToolRule {
        if tool.destructive && !self.config.agent_destructive {
            return ToolRule::Never;
        }
        let said = self
            .config
            .agent_tools
            .get(&tool_key(&tool.server, &tool.name));
        said.copied().unwrap_or(if tool.destructive {
            ToolRule::Ask
        } else {
            ToolRule::Free
        })
    }

    /// The tools an agent asks about before it calls them.
    pub(crate) fn asked_first(&self) -> crate::agent::AskFirst {
        crate::agent::AskFirst {
            tools: self
                .mcp_tools
                .iter()
                .filter(|tool| self.agent_rule(tool) == ToolRule::Ask)
                .map(|tool| (tool.server.clone(), tool.name.clone()))
                .collect(),
            tx: Some(self.asks.tx.clone()),
        }
    }

    /// Tools the agent is offered: those of the connected servers, without the ones it is
    /// not to use (`agent_rule`).
    pub(crate) fn agent_catalog(&self, connected: &[String]) -> Vec<AgentTool> {
        self.mcp_tools
            .iter()
            .filter(|tool| connected.contains(&tool.server))
            .filter(|tool| self.agent_rule(tool) != ToolRule::Never)
            .map(|tool| AgentTool {
                server: tool.server.clone(),
                name: tool.name.clone(),
                description: tool.description.clone(),
                schema: tool.input_schema.clone(),
                changes: !tool.read_only,
            })
            .collect()
    }

    /// The last run of agent `id` may have written, sent or changed something. Unknown (it
    /// ran before the app was started again) counts as yes.
    fn agent_acted(&self, id: usize) -> bool {
        self.runctl
            .acted
            .get(&id)
            .is_none_or(|flag| flag.load(Ordering::Relaxed))
    }

    pub(crate) fn spawn_agent(&mut self, node_id: usize) {
        if self.waits_for_tools(node_id) {
            return;
        }
        let lang = self.config.lang;
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id).cloned() else {
            return;
        };
        let connected = self.mcp.connected_names();
        let offered = self.offered_skills(&node);
        let kb = self
            .kb_named(&node.knowledge)
            .map(|kb| (kb.name.clone(), self.embedder_for(kb)));
        let remembered = node.agent_memory.then(|| {
            (
                self.run_memory().clone(),
                Arc::new(std::sync::Mutex::new(Vec::new())),
            )
        });
        if let Some((_, written)) = &remembered {
            self.agent_memory.insert(node_id, written.clone());
        }
        if connected.is_empty() && offered.is_empty() && kb.is_none() && remembered.is_none() {
            self.status = t(
                lang,
                "에이전트는 연결된 MCP 서버나 승인된 스킬이 필요합니다.",
            )
            .to_string();
            return;
        }
        let prep = match self.prepare_skills(&node) {
            Ok(prep) => prep,
            Err(e) => {
                self.status = format!("{}: {e}", node.title);
                return;
            }
        };
        let pairs: Vec<(String, Arc<McpClient>)> = connected
            .iter()
            .filter_map(|name| self.mcp.get(name).map(|c| (name.clone(), c)))
            .collect();
        let tools = self.agent_catalog(&connected);
        let (ask, card) = (self.asked_first(), node.title.clone());
        let client = self.agent_client(&node);
        let mut context = ancestor_context(&node, &self.nodes);
        context.extend(node.context.iter().cloned());
        push_feedback(&node, &mut context);
        let prompt = feedback_prompt_on(&node, prep.prompt.as_deref().unwrap_or(&node.prompt));
        let req = LlmRequest::new(prompt, context, self.node_model(&node))
            .with_options(
                node.temperature,
                node.max_tokens,
                prep.system(node.system.clone()),
            )
            .with_effort(node.effort.map(|e| e.key()));
        self.record_skill_uses(node_id, prep.uses);
        let title = node.title.clone();
        let max_steps = node.max_steps.clamp(1, 10);
        let timeout = self.node_timeout(&node);
        // The agent's span id is known now, so its tool calls can hang under it.
        let span_id = crate::otel::random_hex(8);
        // A lone run gets a trace of its own, shared by its node span and tool spans.
        let trace_id = self
            .trace_id
            .clone()
            .unwrap_or_else(|| crate::otel::random_hex(16));
        self.span_ids
            .insert(node_id, (trace_id.clone(), span_id.clone()));
        let endpoint = self.config.otel_endpoint.clone();
        let otel_headers = self.config.otel_headers.clone();
        let content = self.config.otel_content;
        // Until it says otherwise, it did something.
        let acted = Arc::new(AtomicBool::new(true));
        self.runctl.acted.insert(node_id, Arc::clone(&acted));
        let (ptx, prx) = mpsc::channel();
        let rx = spawn_job(format!("job-agent-{node_id}"), move || {
            let mcp = McpBackend::new(pairs, tools).asking(ask, &card);
            let skills = crate::agent::SkillBackend::new(&mcp, offered);
            let known = kb.map(|(base, embedder)| crate::knowledge::KnowledgeTools {
                inner: &skills,
                base,
                embedder: Box::new(embedder),
            });
            let base: &dyn crate::agent::ToolBackend = match &known {
                Some(k) => k,
                None => &skills,
            };
            let mem = remembered.map(|(items, written)| crate::memory::MemoryTools {
                inner: base,
                items,
                written,
                read_only: false,
            });
            let tools: &dyn crate::agent::ToolBackend = match &mem {
                Some(m) => m,
                None => base,
            };
            let traced = crate::otel::TracedTools {
                inner: tools,
                endpoint,
                headers: otel_headers,
                trace_id,
                parent: span_id,
                content,
            };
            let backend = &skills;
            let ran = run_agent(&*client, &traced, &req, max_steps, timeout, &ptx);
            acted.store(
                match &ran {
                    Ok(done) => done.acted,
                    Err(e) => e.acted,
                },
                Ordering::Relaxed,
            );
            match ran {
                Ok(done) => {
                    let used = backend.activated();
                    let skills = if used.is_empty() {
                        String::new()
                    } else {
                        t(lang, " · 스킬 {names}").replace("{names}", &used.join(", "))
                    };
                    let marker = t(lang, "[에이전트 {n}단계{skills}]")
                        .replace("{n}", &done.steps.to_string())
                        .replace("{skills}", &skills);
                    JobResult::Llm {
                        text: format!("{}\n{marker}", done.answer),
                        usage: done.usage,
                        model: req.model.clone(),
                    }
                }
                Err(e) => JobResult::Error(JobError::from_agent(*e)),
            }
        });
        self.pending.insert(
            node_id,
            PendingJob {
                rx,
                progress: Some(prx),
                started: Instant::now(),
                timeout: timeout.saturating_mul(max_steps + 1),
                kind: JobKind::Generate,
                cancel: None,
            },
        );
        self.status = t(lang, "노드 '{title}' 생성 중…({client_name})")
            .replace("{title}", &title)
            .replace("{client_name}", "agent");
    }

    pub(crate) fn run_batch(&mut self) -> bool {
        if self.refuse_second_batch() {
            return false;
        }
        let busy: Vec<usize> = self.pending.keys().copied().collect();
        let targets = runnable_ids(&self.nodes, &busy);
        let pool: Vec<usize> = self.nodes.iter().map(|n| n.id).collect();
        let (skipped_off, skipped_empty) = Self::skipped_counts(&self.nodes, &pool);
        self.start_batch(targets, BatchScope::All, skipped_off, skipped_empty)
    }

    /// Run selected: runs only the chosen nodes through the same batch machinery (mode, progress, cancel).
    /// In chain order mode, inputs outside the selection are treated as already finished.
    pub(crate) fn run_selected(&mut self) {
        if self.refuse_second_batch() {
            return;
        }
        let lang = self.config.lang;
        let wanted: Vec<usize> = self.selected.iter().copied().collect();
        if wanted.is_empty() {
            self.status = t(lang, "먼저 노드를 선택하세요 (Shift+클릭·Shift+드래그).").to_string();
            return;
        }
        if self.run_after_videos(&wanted) {
            return;
        }
        let busy: Vec<usize> = self.pending.keys().copied().collect();
        let targets = runnable_subset(&self.nodes, &wanted, &busy);
        if targets.is_empty() {
            self.status = t(
                lang,
                "선택한 노드는 실행할 게 없습니다 (OFF·빈 프롬프트·실행 중 제외).",
            )
            .to_string();
            return;
        }
        let (skipped_off, skipped_empty) = Self::skipped_counts(&self.nodes, &wanted);
        self.start_batch(targets, BatchScope::Selected, skipped_off, skipped_empty);
    }

    /// Per-node schedules: runs each due node one at a time.
    /// Left untouched while a batch runs (fires in turn once it ends);
    /// busy, OFF, or empty-prompt nodes are deferred to the next tick.
    pub(crate) fn tick_node_schedules(&mut self) {
        if matches!(self.batch, BatchState::Running { .. }) || self.suite_drive.is_some() {
            return;
        }
        let now = chrono::Local::now();
        // Collects only ids and titles first to end borrows before firing.
        let mut fired: Vec<(usize, String, bool)> = Vec::new();
        for node in self.nodes.iter_mut() {
            if !node.sched.enabled {
                continue;
            }
            node.sched.arm(now);
            if !node.sched.due(now) {
                continue;
            }
            if !node.enabled || node.lacks_prompt() {
                continue;
            }
            if self.pending.contains_key(&node.id) {
                continue;
            }
            // Whether the card's answer is of the run before: a cancelled or left-out one
            // leaves an older answer, which is no success of the schedule's (12-22, R11).
            let fresh = node.reused
                || node.sched.answers != Some(node.run_count)
                || crate::node::is_failed_output(&node.output);
            node.sched.answers = Some(node.run_count);
            if node.sched.fire(now, if fresh { &node.output } else { "" }) {
                fired.push((node.id, node.title.clone(), node.sched.with_downstream));
            }
        }
        let lang = self.config.lang;
        // All in one batch together, a node on its own too: started beside the batches, one
        // that failed was in no record, told nobody, and spent past the limit of a run.
        let mut chain: Vec<usize> = Vec::new();
        let mut chain_titles: Vec<String> = Vec::new();
        let mut with_next = false;
        for (id, title, downstream) in fired {
            let its = match downstream {
                true => crate::runctl::downstream(&self.nodes, id),
                false => vec![id],
            };
            for d in its {
                if !chain.contains(&d) {
                    chain.push(d);
                }
            }
            with_next |= downstream;
            chain_titles.push(title);
        }
        // Only a start tried now: called every frame, it kept clearing the chain of a run the
        // estimate held back and alarmed every frame while that offer stood.
        let mut started = false;
        if !chain.is_empty() {
            self.runctl.force_chain = true;
            let held_before = self.runctl.blocked.is_some();
            self.runctl.unattended = true;
            started = self.run_ids(chain);
            self.runctl.unattended = false;
            // A batch that already ended inside the start leaves the run mode alone.
            self.runctl.force_chain = started && self.batch.is_active();
            // Only a start this call held back: an older one still offered is not news.
            if !started && !held_before {
                self.alarm_if_held();
            }
        }
        if started {
            let said = match with_next {
                true => "예약 실행: 노드 '{title}'와 그 뒤 노드",
                false => "예약 실행: 노드 '{title}'",
            };
            self.status = t(lang, said).replace("{title}", &chain_titles.join("', '"));
        }
    }

    /// File-read nodes set to watch their files: a change (size or time) runs the node and
    /// the nodes after it. Looked at every few seconds; a change during a batch waits for
    /// its end.
    pub(crate) fn tick_file_watch(&mut self) {
        let now = Instant::now();
        if self
            .runctl
            .watch_checked
            .is_some_and(|at| now.duration_since(at) < crate::runctl::WATCH_EVERY)
        {
            return;
        }
        self.runctl.watch_checked = Some(now);
        let watched: Vec<(usize, String)> = self
            .nodes
            .iter()
            .filter(|n| n.watch_files && n.enabled && n.mode == NodeMode::FileRead)
            .map(|n| (n.id, n.prompt.clone()))
            .collect();
        self.runctl
            .watch
            .retain(|id, _| watched.iter().any(|(w, _)| w == id));
        self.runctl
            .watch_due
            .retain(|id| watched.iter().any(|(w, _)| w == id));
        let dir = std::path::PathBuf::from(self.config.file_dir.trim());
        if dir.as_os_str().is_empty() {
            return;
        }
        for (id, spec) in watched {
            let stamps = crate::runctl::file_stamps(&dir, &spec);
            // The first look only learns the files: nothing has changed yet. Neither has
            // anything when the list itself was edited (while it is being typed).
            if self.runctl.watch_spec.insert(id, spec.clone()).as_ref() != Some(&spec) {
                self.runctl.watch.insert(id, stamps);
                continue;
            }
            if let Some(old) = self.runctl.watch.insert(id, stamps.clone())
                && old != stamps
            {
                self.runctl.watch_due.insert(id);
            }
        }
        if self.batch.is_active() || self.suite_drive.is_some() || self.runctl.watch_due.is_empty()
        {
            return;
        }
        let due: Vec<usize> = self.runctl.watch_due.drain().collect();
        let mut wanted = Vec::new();
        let mut titles = Vec::new();
        for id in due {
            if let Some(n) = self.nodes.iter().find(|n| n.id == id) {
                titles.push(n.title.clone());
            }
            for d in crate::runctl::downstream(&self.nodes, id) {
                if !wanted.contains(&d) {
                    wanted.push(d);
                }
            }
        }
        self.runctl.force_chain = true;
        let held_before = self.runctl.blocked.is_some();
        self.runctl.unattended = true;
        let started = self.run_ids(wanted);
        self.runctl.unattended = false;
        // A batch that already ended inside the start leaves the run mode alone.
        self.runctl.force_chain = started && self.batch.is_active();
        // Only a start this call held back: an older one still offered is not news.
        if !started && !held_before {
            self.alarm_if_held();
        }
        if started {
            self.status = t(self.config.lang, "파일이 바뀌어 실행합니다: {titles}")
                .replace("{titles}", &titles.join(", "));
        }
    }

    /// Takes up the run the app went away during: answers it finished stay, the rest runs.
    /// A node that was acting (writing, sending) when it went away is not run again on its
    /// own: its result is unknown.
    pub(crate) fn resume_run(&mut self) {
        let Some(rec) = self.runctl.resume.take() else {
            return;
        };
        if self.batch.is_active() {
            self.runctl.resume = Some(rec);
            self.refuse_second_batch();
            return;
        }
        // The values it started with, where the canvas has others now: a caller's or a
        // suite row's were lost, and the rest of the run used the canvas's (12-22, R3).
        // A secret-looking one is not in the record: the canvas's stays.
        let given: Vec<crate::store::RunVar> = crate::runctl::recorded_vars(&rec.vars, &self.vars)
            .filter(|v| {
                let now = self.vars.iter().find(|c| c.name == v.name);
                now.is_none_or(|c| c.value != v.value)
            })
            .cloned()
            .collect();
        self.runctl.vars_override = (!given.is_empty()).then_some(given);
        // It goes on as it was started: a suite's row does not send or save, and nodes that
        // followed their links do so whatever the setting says (12-26, A1 and A5).
        self.runctl.set_suite_state(rec.suite);
        if rec.suite.is_some() {
            self.runctl.row_memory = Some(self.extras.memory.clone());
        }
        self.runctl.force_chain = rec.mode == RunMode::Chain;
        let vars = self.active_vars();
        // The save may be older than the run's answers: the record's are this run's. One the
        // record holds cut goes by what the save has of it, or runs again.
        let mut again: HashSet<usize> = HashSet::new();
        for done in rec.nodes.iter().filter(|r| rec.done.contains(&r.id)) {
            let Some(n) = self.nodes.iter_mut().find(|n| n.id == done.id) else {
                continue;
            };
            if done.skipped {
                Self::stash_output(n);
                n.branch_skipped = true;
                continue;
            }
            let cut = done.output.chars().count() >= crate::runctl::RECORD_OUTPUT_MAX;
            if cut && !n.output.starts_with(&done.output) {
                again.insert(n.id);
                continue;
            }
            if !cut && !done.output.is_empty() && n.output != done.output {
                Self::stash_output(n);
                n.output = done.output.clone();
                n.take_made_file();
                n.last_usage = done.usage;
                n.last_cost = done.cost;
            }
            n.branch_skipped = false;
            let text = n.output.clone();
            Self::take_branch(n, &vars, &text);
        }
        let left: Vec<usize> = rec
            .queue
            .iter()
            .copied()
            .filter(|id| !rec.done.contains(id) || again.contains(id))
            .collect();
        for id in rec.running.iter().chain(&again) {
            if self
                .nodes
                .iter()
                .any(|n| n.id == *id && n.has_side_effects() && n.mode != NodeMode::Approve)
            {
                self.runctl.unknown.insert(*id);
            }
        }
        // Nodes whose answer is in a batch handed in already wait for that batch.
        self.runctl.discount = rec.discount;
        for b in &rec.batches {
            for id in b.nodes.iter().filter(|id| left.contains(id)) {
                self.runctl.reattach.insert(*id, b.id.clone());
                self.runctl.unknown.remove(id);
            }
        }
        // A start held back now is this resume's, not an older offer.
        self.runctl.blocked = None;
        // "Run anyway" past the limit starts at zero: the person was told what it comes to.
        let spent = rec.spent();
        self.runctl.carry = (rec.carried.0 + spent.0, rec.carried.1 + spent.1);
        if self.run_ids(left) {
            self.runctl.force_chain &= self.batch.is_active();
            Self::close_record_on_disk(&rec.id);
        } else {
            // Held back by the estimate: "run anyway" gets the batches and unknown nodes
            // with it (see BlockedStart), and the offer stays for taking up again.
            if let Some(b) = self.runctl.blocked.as_mut() {
                b.resumed = Some(rec.id.clone());
            }
            self.runctl.unknown.clear();
            self.runctl.discount = false;
            self.runctl.reattach.clear();
            self.runctl.vars_override = None;
            self.runctl.force_chain = false;
            self.runctl.set_suite_state(None);
            self.runctl.carry = (0.0, 0);
            self.runctl.resume = Some(rec);
        }
        self.mark_dirty();
    }

    /// Lets the interrupted run go: it is not offered again.
    pub(crate) fn drop_resume(&mut self) {
        if let Some(rec) = self.runctl.resume.take() {
            Self::close_record_on_disk(&rec.id);
        }
    }

    /// Marks a record on disk as stopped, so it is not offered for resuming again.
    fn close_record_on_disk(id: &str) {
        let Some(dir) = crate::runctl::runs_dir() else {
            return;
        };
        let path = crate::runctl::record_path(&dir, id);
        if let Some(mut rec) = crate::runctl::load_record(&path) {
            rec.state = crate::runctl::RunState::Cancelled;
            rec.ended.get_or_insert(crate::state::unix_now());
            if let Ok(json) = serde_json::to_string(&rec) {
                // Whole or not at all: written in place, a full disk left half a record.
                crate::runctl::write_record(&path, &json);
            }
        }
    }

    /// Counts OFF and empty-prompt nodes in the candidate pool. For the start message.
    fn skipped_counts(nodes: &[PromptNode], pool: &[usize]) -> (usize, usize) {
        let pool: HashSet<usize> = pool.iter().copied().collect();
        let of_it = || nodes.iter().filter(|n| pool.contains(&n.id));
        let off = of_it().filter(|n| !n.enabled).count();
        let empty = of_it().filter(|n| n.enabled && n.lacks_prompt()).count();
        (off, empty)
    }

    /// Batch start body. Run-all and run-selected share mode, progress, and finish handling.
    pub(crate) fn start_batch(
        &mut self,
        targets: Vec<usize>,
        scope: BatchScope,
        skipped_off: usize,
        skipped_empty: usize,
    ) -> bool {
        let lang = self.config.lang;
        self.runctl.carried_spent = std::mem::take(&mut self.runctl.carry);
        // A replay from the record alone calls no model, and an unattended start has no
        // one to read "no key": its nodes fail one by one and the alarm says so.
        let offline = self.runctl.replay.as_ref().is_some_and(|r| r.offline);
        let missing = if offline || self.runctl.unattended {
            Vec::new()
        } else {
            self.missing_needs(&targets)
        };
        if !missing.is_empty() {
            self.ask_for_keys(&missing);
            return false;
        }
        // Only for someone who can fill the place or press again. A replay has its answers,
        // and the card a comparison copies was looked at before it was copied.
        let by_hand = !(self.runctl.unattended || self.runctl.called || self.runctl.suite_row)
            && self.runctl.replay.is_none()
            && scope != BatchScope::Compare;
        if by_hand && (self.held_for_failed(&targets) || self.held_for_blanks(&targets)) {
            return false;
        }
        // Under a cost or token limit, a batch whose estimate is already over it does not
        // start; "run anyway" in the run menu starts it as it was asked.
        // A replay pays only for what changed, so the whole-canvas estimate would overstate it.
        let limited = (self.config.budget_usd > 0.0 || self.config.budget_tokens > 0)
            && self.runctl.replay.is_none();
        let ask = by_hand && self.worth_asking(&targets);
        if (limited || ask) && !std::mem::take(&mut self.runctl.over_ok) {
            let est = self.estimate_run(&targets);
            let over = limited
                .then(|| {
                    est.over_with(
                        lang,
                        self.config.budget_usd,
                        self.config.budget_tokens,
                        self.runctl.carried_spent,
                    )
                })
                .flatten();
            let asked = (over.is_none() && ask)
                .then(|| self.asks_first(&est))
                .flatten();
            if let Some(why) = over.or_else(|| asked.clone()) {
                self.runctl.blocked = Some(crate::runctl::BlockedStart {
                    targets,
                    scope,
                    skipped_off,
                    skipped_empty,
                    discount: self.runctl.discount,
                    chain: self.runctl.force_chain,
                    reattach: self.runctl.reattach.clone(),
                    unknown: self.runctl.unknown.clone(),
                    vars: self.runctl.vars_override.clone(),
                    resumed: None,
                    why: asked.clone(),
                    carry: self.runctl.carried_spent,
                    suite: self.runctl.suite_state(),
                    pace: by_hand.then(|| self.pace_of(&est)).flatten(),
                    cheaper: by_hand && self.can_wait(&est, scope),
                });
                if asked.is_some() {
                    // Where the question is, with its button.
                    self.menu_page = Some(crate::menupage::MenuPage::Run);
                }
                self.runctl.estimate = Some(est);
                self.status = why;
                return false;
            }
        }
        self.runctl.blocked = None;
        self.runctl.outlook = crate::runctl::Outlook::default();
        // Everything anew, by a person: the analysis of the results before goes with them,
        // for good. Not on a schedule or a caller's: nobody is there to miss its answers.
        let mut let_go = None;
        if by_hand && scope == BatchScope::All && !targets.is_empty() {
            let_go = self.live_ai.stopped_words(lang);
            self.live_ai.start_over(false);
        }
        self.runctl.notes.clear();
        self.runctl.hand_stopped = false;
        self.runctl.extra_usd = 0.0;
        self.runctl.extra_tokens = 0;
        self.runctl.flow.new_run();
        // Tries counted by runs outside a batch went in no record: this one starts at none.
        self.runctl.tries_done.clear();
        // A judge's climb belonged to the last batch: each one starts on its own models.
        self.runctl.cascade.clear();
        // Per-mode order: parallel/sequential use canvas order, chain uses topological order.
        let ordered = match (scope, self.run_mode()) {
            (BatchScope::Compare, _) | (_, RunMode::Chain) => topo_order(&self.nodes, &targets),
            _ => targets.clone(),
        };
        self.batch = BatchState::Running {
            queue: ordered.clone(),
            done: Vec::new(),
            failed: Vec::new(),
            scope,
        };
        self.trace_id = Some(crate::otel::random_hex(16));
        self.trace_root = Some((crate::otel::random_hex(8), crate::otel::now_ns()));
        let its: HashSet<usize> = ordered.iter().copied().collect();
        for n in self.nodes.iter_mut().filter(|n| its.contains(&n.id)) {
            n.reused = false;
        }
        let scope_key = match scope {
            BatchScope::All => "all",
            BatchScope::Selected => "selected",
            BatchScope::Compare => "compare",
        };
        let vars = self.active_vars();
        let mut record =
            crate::runctl::RunRecord::start(self.run_mode(), scope_key, ordered.clone(), &vars);
        record.discount = self.runctl.discount;
        record.carried = self.runctl.carried_spent;
        record.suite = self.runctl.suite_state();
        record.lang = Some(self.config.lang);
        record.version = self.save_version();
        self.runctl.last_run_id = Some(record.id.clone());
        self.runctl.record = Some(record);
        self.save_run_record();
        // With nobody to ask, a node whose input failed before this run is skipped, as it is
        // when that input fails in it.
        if !by_hand && self.runctl.replay.is_none() && scope != BatchScope::Compare {
            for (id, _) in self.failed_before(&targets) {
                let why = t(lang, "[건너뜀] 연결된 이전 노드가 실패했습니다.");
                self.fail_node(id, why.to_string());
            }
            if !self.batch.is_active() {
                return true;
            }
        }
        // Every mode starts what may start now (`launch_ready` knows the mode): parallel all
        // but what sits under a gate, chain and comparison everything whose inputs are done,
        // sequential the first ready one.
        self.launch_ready(None);
        // Counts only jobs that actually launched (and answers reused at once).
        let reused: HashSet<usize> = self
            .nodes
            .iter()
            .filter(|n| n.reused)
            .map(|n| n.id)
            .collect();
        let started = ordered
            .iter()
            .filter(|id| self.pending.contains_key(id) || reused.contains(id))
            .count();
        // Finishes immediately instead of stalling when nothing launched (e.g. cyclic links).
        self.finish_batch_if_idle();
        // Done already (every answer reused, only instant steps): its own message stays.
        if !self.batch.is_active() && started > 0 {
            if let Some(words) = let_go {
                self.status = format!("{} · {words}", self.status);
            }
            return true;
        }
        let mode_label = self.run_mode().label(lang);
        let mut msg = t(lang, "{mode_label} {started}개 실행 중 (OFF {skipped_off}개·빈 프롬프트 {skipped_empty}개 제외)")
            .replace("{mode_label}", mode_label)
            .replace("{started}", &started.to_string())
            .replace("{skipped_off}", &skipped_off.to_string())
            .replace("{skipped_empty}", &skipped_empty.to_string());
        match scope {
            BatchScope::Selected => msg = format!("{}: {msg}", t(lang, "선택한 노드 실행")),
            BatchScope::Compare => {
                msg = t(lang, "AI 비교: {n}개 노드 실행 중").replace("{n}", &started.to_string())
            }
            BatchScope::All => {}
        }
        if let Some(words) = let_go {
            msg = format!("{msg} · {words}");
        }
        self.status = msg;
        true
    }

    /// Checks whether a node may run now within the batch.
    /// Proceeds when every input is either outside the batch or already finished (success or failure alike).
    /// Nodes waiting on a failed input are skipped and recorded as failed.
    #[cfg(test)]
    pub(crate) fn cascade_ready(&self, id: usize) -> bool {
        self.cascade_ready_in(id, &self.batch_view())
    }

    /// `cascade_ready` with the pass's lookups.
    fn cascade_ready_in(&self, id: usize, view: &BatchView) -> bool {
        let Some(node) = view.node(&self.nodes, id) else {
            return false;
        };
        if node.inputs.is_empty() {
            return true;
        }
        node.inputs.iter().all(|src| {
            let Some(src_at) = view.queue_at.get(src).copied() else {
                // An input running on its own: wait for its answer instead of using the old one.
                return !self.job_running(*src);
            };
            // Mutual (bidirectional) edges ignore ordering: they run in canvas order.
            // A chain run starts ready nodes together, so the later of the pair waits for
            // the earlier one. The remaining waits form a DAG, so no deadlock occurs.
            let mutual = view
                .node(&self.nodes, *src)
                .is_some_and(|n| n.inputs.contains(&id));
            if mutual && (!self.chain_run() || Some(src_at) > view.queue_at.get(&id).copied()) {
                return true;
            }
            !self.batch.is_active() || view.done.contains(src)
        })
    }

    /// The upstream text `node` is sent ([`ancestor_context`]), with the running readiness
    /// pass's positions when there is one: built for each node started, the map of the
    /// whole canvas was most of what starting 5,000 at once cost.
    pub(crate) fn ancestor_blocks(&self, node: &PromptNode) -> Vec<crate::llm::ContextBlock> {
        match &self.runctl.pass_pos {
            Some(pos) => crate::node::ancestor_context_in(node, &|id| {
                pos.get(&id)
                    .and_then(|i| self.nodes.get(*i))
                    .filter(|n| n.id == id)
                    .or_else(|| self.nodes.iter().find(|n| n.id == id))
            }),
            None => ancestor_context(node, &self.nodes),
        }
    }

    /// The lookups a readiness pass asks for every queued node, built once per pass: found
    /// by scanning, each finished node cost the queue times the canvas (0.3 s an answer in a
    /// parallel run of 5,000, 25 s for one early failure in a chain of 5,000).
    pub(crate) fn batch_view(&self) -> BatchView {
        let pos: Arc<HashMap<usize, usize>> = Arc::new(
            self.nodes
                .iter()
                .enumerate()
                .map(|(i, n)| (n.id, i))
                .collect(),
        );
        let mut queue_at: HashMap<usize, usize> = HashMap::new();
        for (i, id) in self.batch.queue().iter().enumerate() {
            queue_at.entry(*id).or_insert(i);
        }
        let done: HashSet<usize> = self.batch.done().iter().copied().collect();
        // A parallel run waits under a gate only: which queued nodes have one above them.
        let gated = (self.run_mode() == RunMode::Parallel
            && self.batch.scope() != BatchScope::Compare)
            .then(|| crate::runctl::gated_below(&self.nodes, &queue_at));
        BatchView {
            pos,
            queue_at,
            done,
            gated,
        }
    }

    /// Advances the batch one step: records the finished node in done and runs waiters.
    /// With `ok=false` also records it in failed, and waiters fed by a failed input
    /// are skipped as failed without running.
    pub(crate) fn cascade_advance(&mut self, finished: usize, ok: bool) {
        let batch = match &mut self.batch {
            BatchState::Idle => return,
            BatchState::Running { .. } => &mut self.batch,
        };
        // A job outside the batch (a single run during it) must not count as a batch result,
        // but batch nodes waiting for its answer can start now.
        if !batch.queue().contains(&finished) {
            self.launch_ready(Some(finished));
            self.finish_batch_if_idle();
            return;
        }
        if let BatchState::Running { done, failed, .. } = batch {
            if !done.contains(&finished) {
                done.push(finished);
            }
            if !ok && !failed.contains(&finished) {
                failed.push(finished);
            }
        }
        self.record_node(finished);
        // Skips waiters fed by a failed input and records them as failed, and the nodes after
        // those (A→B→C with A failed). Only a new failure can block anything: the nodes it
        // did not skip then were running or waiting to try again, and end on their own.
        if !ok {
            for id in self.skip_failed_waiters(finished) {
                self.record_node(id);
            }
        }
        self.skip_dead_branches();
        self.launch_ready(Some(finished));
        self.finish_batch_if_idle();
    }

    /// Marks the queued nodes a failed input blocks as failed and skipped, then the ones those
    /// block, and returns them. One walk down from what failed: rescanning the whole queue
    /// for each node skipped was nodes³ (25 s for one early failure in a chain of 5,000).
    fn skip_failed_waiters(&mut self, failed_now: usize) -> Vec<usize> {
        let lang = self.config.lang;
        let BatchState::Running {
            queue,
            done,
            failed,
            ..
        } = &self.batch
        else {
            return Vec::new();
        };
        // Nothing reads it (a parallel run's refusals, the end of a chain): nothing to walk,
        // and nothing to build for the walk.
        if failed.is_empty() || !self.nodes.iter().any(|n| n.inputs.contains(&failed_now)) {
            return Vec::new();
        }
        let queue = queue.clone();
        let mut failed_set: HashSet<usize> = failed.iter().copied().collect();
        let mut done_set: HashSet<usize> = done.iter().copied().collect();
        let pos: HashMap<usize, usize> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id, i))
            .collect();
        let mut readers: HashMap<usize, Vec<usize>> = HashMap::new();
        for id in &queue {
            if let Some(n) = pos.get(id).map(|i| &self.nodes[*i]) {
                for src in &n.inputs {
                    readers.entry(*src).or_default().push(*id);
                }
            }
        }
        // A person's "no" is not an error: the nodes after it say so.
        let mut rejected: HashSet<usize> = self
            .nodes
            .iter()
            .filter(|n| crate::node::is_stopped_by_person(&n.output))
            .map(|n| n.id)
            .collect();
        let mut todo: std::collections::VecDeque<usize> =
            readers.get(&failed_now).cloned().unwrap_or_default().into();
        let mut skipped = Vec::new();
        while let Some(id) = todo.pop_front() {
            // Finished nodes keep their result: in parallel mode a downstream node may
            // succeed before its input fails, and re-skipping would also stash "[skipped]"
            // over the real previous output on every later completion.
            if done_set.contains(&id)
                || self.pending.contains_key(&id)
                || self.judge_wait.contains_key(&id)
                || self.runctl.retry.contains_key(&id)
            {
                continue;
            }
            let Some(i) = pos.get(&id).copied() else {
                continue;
            };
            if !self.nodes[i].blocked_by(|src| failed_set.contains(&src)) {
                continue;
            }
            done_set.insert(id);
            let was_failed = !failed_set.insert(id);
            if let BatchState::Running { done, failed, .. } = &mut self.batch {
                done.push(id);
                if !was_failed {
                    failed.push(id);
                }
            }
            let node = &mut self.nodes[i];
            let after_no = node.inputs.iter().any(|src| rejected.contains(src));
            Self::stash_output(node);
            node.output = if after_no {
                t(lang, "[건너뜀] 앞 노드에서 사람이 거절했습니다.").to_string()
            } else {
                t(lang, "[건너뜀] 연결된 이전 노드가 실패했습니다.").to_string()
            };
            self.status = t(lang, "노드 '{}' 건너뜀 (이전 실패).").replace("{}", &node.title);
            if crate::node::is_stopped_by_person(&node.output) {
                rejected.insert(id);
            }
            skipped.push(id);
            if let Some(next) = readers.get(&id) {
                todo.extend(next.iter().copied());
            }
        }
        skipped
    }

    /// Batch nodes that refuse to start: another batch is running.
    fn refuse_second_batch(&mut self) -> bool {
        // Between two rows of a suite no batch runs, and one started there was graded as the
        // row's (12-22, R4). The suite's own start has the suite taken out.
        if self.batch.is_active() || self.suite_drive.is_some() {
            self.status = t(
                self.config.lang,
                "일괄 실행이 이미 진행 중입니다. 끝나거나 멈춘 뒤 다시 실행하세요.",
            )
            .to_string();
            return true;
        }
        false
    }

    /// The mode this batch runs in: the setting, except that a run started by a changed
    /// file or a schedule "with the nodes after it" follows the links (the nodes after must
    /// read the new answer), and so does a discount run in sequential mode (one batch per
    /// node there would take a day each).
    pub(crate) fn run_mode(&self) -> RunMode {
        let sequential_discount = self.runctl.discount && self.config.mode == RunMode::Sequential;
        if self.runctl.force_chain || sequential_discount {
            RunMode::Chain
        } else {
            self.config.mode
        }
    }

    /// A chain run: follows the links and starts everything that is ready.
    fn chain_run(&self) -> bool {
        self.run_mode() == RunMode::Chain && self.batch.scope() != BatchScope::Compare
    }

    /// A judge below its pass score sends its inputs back. In a chain run, a node fed by one
    /// of those inputs waits for the verdict, so it reads the final answer, not a rejected one.
    /// `judges`: the queued judges not done yet that send work back (`retry_judges`).
    fn held_for_judge(&self, id: usize, view: &BatchView, judges: &[&PromptNode]) -> bool {
        if judges.is_empty() || !self.chain_run() {
            return false;
        }
        let Some(node) = view.node(&self.nodes, id) else {
            return false;
        };
        judges
            .iter()
            .any(|j| j.id != id && j.inputs.iter().any(|i| node.inputs.contains(i)))
    }

    /// The queued judges below their pass score that send work back and have not finished
    /// (once a pass: asked for every ready node, the scan was 16 ms a finished node at 500).
    fn retry_judges<'a>(&'a self, view: &BatchView) -> Vec<&'a PromptNode> {
        if !self.chain_run() {
            return Vec::new();
        }
        self.nodes
            .iter()
            .filter(|j| j.mode == NodeMode::Judge && j.pass_score > 0.0 && j.retries > 0)
            .filter(|j| view.queue_at.contains_key(&j.id) && !view.done.contains(&j.id))
            .collect()
    }

    /// A memory read waits for this run's writes of the same memory that do not come after
    /// it: an unlinked read used to run first and find nothing (or last run's text).
    fn held_for_memory(&self, id: usize, view: &BatchView) -> bool {
        if !self.batch.is_active() {
            return false;
        }
        let Some(node) = view.node(&self.nodes, id) else {
            return false;
        };
        crate::memory::writes_to_wait_for(node, &self.nodes)
            .into_iter()
            .any(|w| view.queue_at.contains_key(&w) && !view.done.contains(&w))
    }

    /// Batch nodes that may start now, in queue order.
    fn ready_in(&self, hold: bool, view: &BatchView, only: Option<&[usize]>) -> Vec<usize> {
        if !self.batch.is_active() {
            return Vec::new();
        }
        let judges = if hold {
            self.retry_judges(view)
        } else {
            Vec::new()
        };
        only.unwrap_or(self.batch.queue())
            .iter()
            .copied()
            .filter(|id| {
                // A judge waiting on the inputs it sent back is started by `settle_judge_waits`;
                // a node waiting to try again is started by `fire_due_retries`.
                !view.done.contains(id)
                    && !self.pending.contains_key(id)
                    && !self.judge_wait.contains_key(id)
                    && !self.runctl.retry.contains_key(id)
                    && self.inputs_ready_in(*id, view)
                    && !(hold
                        && (self.held_for_judge(*id, view, &judges)
                            || self.held_for_memory(*id, view)))
            })
            .collect()
    }

    /// Whether a batch node's inputs let it start. A parallel run does not wait for inputs,
    /// except at and under a gate (approval, branch, wait, judge): a gate must judge what
    /// its inputs answered this run, and the nodes after it must see what it decided, or a
    /// person's approval would be skipped.
    fn inputs_ready_in(&self, id: usize, view: &BatchView) -> bool {
        if let Some(gated) = &view.gated {
            let gate = view
                .node(&self.nodes, id)
                .is_some_and(|n| n.waits_for_inputs());
            if !gate && !gated.contains(&id) {
                return true;
            }
        }
        self.cascade_ready_in(id, view)
    }

    /// Calls one provider takes at once (`flow::provider_cap`).
    pub(crate) fn provider_cap(&self, p: Provider) -> usize {
        crate::flow::provider_cap(&self.config, p)
    }

    /// Whether `id` may take a run slot now: below the batch limit of jobs that go out, and
    /// below its provider's limit (rate limits are per provider). Local steps, people and
    /// the offline demo take no slot.
    #[cfg(test)]
    pub(crate) fn slot_free(&self, id: usize) -> bool {
        self.slot_free_in(id, &self.slots_used())
    }

    /// `slot_free`, and the slot is the node's: it starts now.
    fn take_slot(&self, id: usize) -> bool {
        let used = self.slots_used();
        let node = self.nodes.iter().find(|n| n.id == id);
        node.is_none_or(|n| self.slot_free_for(n, &used) && self.claim_slot(n))
    }

    /// Takes the slot `slot_free_for` saw, if the sub-canvases at work (they ask for
    /// themselves, on their own threads) left it since it was counted.
    fn claim_slot(&self, n: &PromptNode) -> bool {
        let (kind, calls) = self.calls_of(n);
        !self.takes_slot(n) || self.runctl.flow.claim(&self.config, kind, calls)
    }

    /// The calls `n` has under way while it runs. A map makes its several at a time on one
    /// slot: counted as what it sends, or four maps were sixteen calls under a limit of
    /// four. A sub-canvas counts its own.
    fn calls_of(&self, n: &PromptNode) -> (crate::flow::Kind, usize) {
        let calls = n.mode.calls_provider() && n.mode != NodeMode::SubCanvas;
        let provider = calls.then(|| self.node_provider(n));
        let weight = if n.mode == NodeMode::Map {
            MAP_WORKERS
        } else {
            1
        };
        (provider, weight)
    }

    /// A picture of the free service: it makes one every 46 seconds whoever waits, so the
    /// ones in line stand on their own. In the run slots, a few of them held every other
    /// node back for minutes (12-23, m1).
    fn free_picture(n: &PromptNode) -> bool {
        n.mode == NodeMode::Image && n.image.engine == crate::picture::ImageEngine::Pollinations
    }

    /// How many nodes like `n`, which takes no run slot, may be at work at once: each has a
    /// thread, and a canvas of thousands of them side by side started thousands. Waiting for
    /// a time costs next to nothing, so many more may.
    fn threads_most(&self, n: &PromptNode) -> Option<usize> {
        use crate::modes::Work;
        match n.mode.traits().work {
            Work::Person | Work::Nobody => None,
            Work::Clock => Some(512),
            // In a discount batch: one thread for all of them.
            _ if self.runctl.batched.contains(&n.id)
                || (self.runctl.discount && self.batchable(n)) =>
            {
                None
            }
            _ => Some(64),
        }
    }

    /// Whether a node takes a run slot. A discount batch is one request however many nodes
    /// it holds: no slot either. A sub-canvas takes what its nodes do, whatever provider its
    /// own card has.
    pub(crate) fn takes_slot(&self, n: &PromptNode) -> bool {
        let calls = n.mode.calls_provider() && n.mode != NodeMode::SubCanvas;
        n.mode.takes_slot()
            && !Self::free_picture(n)
            && !(calls && !self.node_provider(n).is_remote())
            && !self.runctl.batched.contains(&n.id)
            && !(self.runctl.discount && self.batchable(n))
    }

    /// The run slots the jobs hold now, counted once for every node asked about (each
    /// waiting retry counted every job against every node, twice a frame).
    fn slots_used(&self) -> SlotsUsed {
        let by_id: std::collections::HashMap<usize, &PromptNode> =
            self.nodes.iter().map(|n| (n.id, n)).collect();
        let mut used = SlotsUsed::default();
        for k in self.pending.keys() {
            if let Some(n) = by_id.get(k) {
                self.count_slot(&mut used, n);
            }
        }
        self.tell_flow(&used);
        used
    }

    /// Tells the sub-canvases at work how many calls the canvas has under way beside them.
    fn tell_flow(&self, used: &SlotsUsed) {
        if self.runctl.flow.in_use() {
            let own = used.jobs.iter().filter(|(k, _)| !used.canvases.contains(k));
            self.runctl.flow.tell_calls(own.map(|(_, p)| *p).collect());
        }
    }

    /// `slots_used` with a pass's lookups: built for every pass, the map of the whole canvas
    /// was most of what reusing a chain of 5,000 cost.
    fn slots_used_in(&self, view: &BatchView) -> SlotsUsed {
        let mut used = SlotsUsed::default();
        for k in self.pending.keys() {
            if let Some(n) = view.node(&self.nodes, *k) {
                self.count_slot(&mut used, n);
            }
        }
        self.tell_flow(&used);
        used
    }

    /// Adds the slots a running job of `n` holds to `used` (none when it takes none).
    fn count_slot(&self, used: &mut SlotsUsed, n: &PromptNode) {
        let k = n.id;
        if self.runctl.finishing == Some(k)
            || self.approvals.contains_key(&k)
            || !self.pending.contains_key(&k)
        {
            return;
        }
        if Self::free_picture(n) {
            used.free.push(k);
            return;
        }
        if !self.takes_slot(n) {
            if let Some(most) = self.threads_most(n) {
                used.own.push((k, most));
            }
            return;
        }
        // What its nodes have under way now: counted as one call, four sub-canvases were
        // sixteen under a limit of four.
        if n.mode == NodeMode::SubCanvas {
            used.canvases.push(k);
            let held = self.runctl.flow.held_by(k);
            used.jobs.extend(held.into_iter().map(|kind| (k, kind)));
            return;
        }
        let (provider, weight) = self.calls_of(n);
        for _ in 0..weight {
            used.jobs.push((k, provider));
        }
    }

    fn slot_free_in(&self, id: usize, used: &SlotsUsed) -> bool {
        let Some(node) = self.nodes.iter().find(|n| n.id == id) else {
            return true;
        };
        self.slot_free_for(node, used)
    }

    fn slot_free_for(&self, node: &PromptNode, used: &SlotsUsed) -> bool {
        let id = node.id;
        let cap = crate::flow::total_cap(&self.config);
        if Self::free_picture(node) {
            // As many in line as may run at once: each has a thread.
            return used.free.iter().filter(|k| **k != id).count() < cap;
        }
        if !self.takes_slot(node) {
            return self.threads_most(node).is_none_or(|most| {
                let same = used.own.iter().filter(|(k, m)| *k != id && *m == most);
                same.count() < most
            });
        }
        let others = || used.jobs.iter().filter(|(k, _)| *k != id);
        if others().count() >= cap {
            return false;
        }
        if node.mode.calls_provider() && node.mode != NodeMode::SubCanvas {
            let provider = self.node_provider(node);
            // Resting after a rate limit: its own retry is due at the end of the rest.
            if self.runctl.flow.resting(provider)
                && !self.runctl.retry.contains_key(&id)
                && !self.runctl.attempts.contains_key(&id)
            {
                return false;
            }
            let same = others().filter(|(_, p)| *p == Some(provider)).count();
            if same >= self.runctl.flow.cap_now(&self.config, provider) {
                return false;
            }
        }
        true
    }

    /// Starts the batch nodes that may start, while run slots last. A sequential run starts
    /// one only when no other queued node is running or waiting to try again (a judge's
    /// retry keeps it waiting too).
    /// With "separate groups side by side" the same holds within each group of linked nodes.
    /// `finished` is the job being reported, still in the job list at this point.
    pub(crate) fn launch_ready(&mut self, finished: Option<usize>) {
        // Asked from inside a pass (a node there ended at once): the pass goes round again.
        if self.runctl.launching {
            self.runctl.relaunch = true;
            return;
        }
        self.runctl.launching = true;
        let mut view = self.batch_view();
        self.runctl.pass_pos = Some(Arc::clone(&view.pos));
        // After the first pass, only what reads a node that ended in the pass before can
        // have become ready (unless a sequential turn, a judge or a memory read holds):
        // a whole pass per ended node was nodes² (3.8 s to reuse a chain of 5,000).
        let follow =
            self.batch.scope() == BatchScope::Compare || self.run_mode() != RunMode::Sequential;
        let follow = follow
            && !self.nodes.iter().any(|n| {
                n.mode == NodeMode::MemoryRead
                    || (n.mode == NodeMode::Judge && n.pass_score > 0.0 && n.retries > 0)
            });
        let mut readers: Option<HashMap<usize, Vec<usize>>> = None;
        let mut only: Option<Vec<usize>> = None;
        loop {
            self.runctl.relaunch = false;
            let before = self.batch.done().len();
            self.launch_pass(finished, &view, only.take());
            if !self.runctl.relaunch || !self.batch.is_active() {
                break;
            }
            let done = self.batch.done();
            if !follow || done.len() < before {
                view = self.batch_view();
                self.runctl.pass_pos = Some(Arc::clone(&view.pos));
                continue;
            }
            let ended: Vec<usize> = done[before..].to_vec();
            view.done.extend(ended.iter().copied());
            let readers = readers.get_or_insert_with(|| {
                let mut r: HashMap<usize, Vec<usize>> = HashMap::new();
                for id in self.batch.queue() {
                    if let Some(n) = view.node(&self.nodes, *id) {
                        for src in &n.inputs {
                            r.entry(*src).or_default().push(*id);
                        }
                    }
                }
                r
            });
            let mut next: Vec<usize> = ended
                .iter()
                .filter_map(|e| readers.get(e))
                .flatten()
                .copied()
                .collect();
            next.sort_by_key(|id| view.queue_at.get(id).copied().unwrap_or(usize::MAX));
            next.dedup();
            only = Some(next);
        }
        self.runctl.pass_pos = None;
        self.runctl.launching = false;
    }

    /// One pass of `launch_ready`: over the whole queue, or over `only` (in queue order).
    fn launch_pass(&mut self, finished: Option<usize>, view: &BatchView, only: Option<Vec<usize>>) {
        let groups = self.seq_groups_in(Some(view));
        // Only a sequential run continues one at a time (one per group, with groups).
        let limit = match (self.batch.scope(), self.run_mode()) {
            (BatchScope::Compare, _) | (_, RunMode::Parallel | RunMode::Chain) => usize::MAX,
            _ if groups.is_some() => usize::MAX,
            _ => 1,
        };
        // Asked when it matters only: it goes over the queue.
        if limit == 1 && self.busy_in_batch(finished, None) {
            return;
        }
        let mut started = 0;
        // Counted once a pass and kept up as nodes start: counted for every ready node,
        // each one went over the whole canvas (0.3 s a finished node at 5,000).
        let mut used = self.slots_used_in(view);
        // What the run spent so far, added up once a pass: nothing a pass starts can spend
        // before it ends (a refusal, a reused or replayed answer cost nothing).
        self.runctl.pass_spent.set(None);
        self.runctl.in_pass = true;
        // The groups that have a node running, waiting to try again or a judge waiting:
        // worked out once a pass and kept up as nodes start. Asked per ready node, each
        // question went over the whole queue (nodes² a pass).
        let mut busy: Option<HashSet<usize>> =
            groups.as_ref().map(|g| self.busy_groups(finished, g));
        let cap = crate::flow::total_cap(&self.config);
        // Ready, and no slot for it.
        let mut held_back = false;
        for id in self.ready_in(true, view, only.as_deref()) {
            if started >= limit || !self.batch.is_active() {
                break;
            }
            let group = groups.as_ref().and_then(|g| g.get(&id).copied());
            if let (Some(group), Some(busy)) = (group, &busy)
                && busy.contains(&group)
            {
                continue;
            }
            if let Some(node) = view.node(&self.nodes, id) {
                // Every slot taken: only steps that take none can still start.
                let full = used.jobs.len() >= cap && self.takes_slot(node);
                if full || !self.slot_free_for(node, &used) || !self.claim_slot(node) {
                    held_back = true;
                    continue;
                }
            }
            self.launch_in_batch(id);
            if let Some(node) = view.node(&self.nodes, id) {
                self.count_slot(&mut used, node);
            }
            // Still going (not ended at once): its group waits for it.
            if let (Some(group), Some(busy)) = (group, &mut busy)
                && (self.pending.contains_key(&id) || self.runctl.retry.contains_key(&id))
            {
                busy.insert(group);
            }
            started += 1;
        }
        // Holds wait for a judge that may itself wait on the held node: with nothing running,
        // release one so the batch cannot stall.
        if started == 0
            && !self.busy_in_batch(finished, None)
            && let Some(id) = self
                .ready_in(false, &self.batch_view(), None)
                .into_iter()
                .find(|id| self.take_slot(*id))
        {
            self.launch_in_batch(id);
        }
        // The canvas's own jobs start what waits when they end. A sub-canvas gives a slot
        // back, a provider's rest ends, and a job outside the batch ends without a word:
        // looked for again whenever something was held back.
        self.runctl.look_again = held_back.then(Instant::now);
        self.runctl.in_pass = false;
        self.runctl.pass_spent.set(None);
        // What this pass queued for a discount batch goes in as one batch.
        self.flush_batches();
    }

    /// A sequential run whose separate groups run side by side: the group of each batch
    /// node (nodes linked to each other in the batch, see `sched::groups`).
    #[cfg(test)]
    pub(crate) fn seq_groups(&self) -> Option<std::collections::HashMap<usize, usize>> {
        self.seq_groups_in(None)
    }

    /// `seq_groups` with a pass's lookups: each queued node found through the view, not by
    /// a scan of the canvas (nodes² a pass).
    fn seq_groups_in(
        &self,
        view: Option<&BatchView>,
    ) -> Option<std::collections::HashMap<usize, usize>> {
        if !self.config.seq_groups
            || self.run_mode() != RunMode::Sequential
            || self.batch.scope() == BatchScope::Compare
        {
            return None;
        }
        let built;
        let view = match view {
            Some(v) => v,
            None => {
                built = self.batch_view();
                &built
            }
        };
        Some(crate::sched::groups(self.batch.queue(), |id| {
            view.node(&self.nodes, id)
                .map(|n| n.inputs.clone())
                .unwrap_or_default()
        }))
    }

    /// The groups (of `groups`) with a batch node other than `finished` running or waiting
    /// to try again, or a judge waiting on its inputs: `busy_in_batch` for every group at
    /// once.
    fn busy_groups(
        &self,
        finished: Option<usize>,
        groups: &std::collections::HashMap<usize, usize>,
    ) -> HashSet<usize> {
        let mut busy = HashSet::new();
        for id in self.batch.queue() {
            if Some(*id) != finished
                && (self.pending.contains_key(id) || self.runctl.retry.contains_key(id))
                && let Some(g) = groups.get(id)
            {
                busy.insert(*g);
            }
        }
        for (judge, waits) in &self.judge_wait {
            for id in std::iter::once(judge).chain(waits.iter()) {
                if let Some(g) = groups.get(id) {
                    busy.insert(*g);
                }
            }
        }
        busy
    }

    /// Whether a batch node other than `finished` runs or waits to try again, or a judge
    /// waits on its inputs; with `group`, only within that group.
    fn busy_in_batch(
        &self,
        finished: Option<usize>,
        group: Option<(&std::collections::HashMap<usize, usize>, usize)>,
    ) -> bool {
        let mine = |id: &usize| group.is_none_or(|(g, want)| g.get(id) == Some(&want));
        self.batch.queue().iter().filter(|id| mine(id)).any(|id| {
            Some(*id) != finished
                && (self.pending.contains_key(id) || self.runctl.retry.contains_key(id))
        }) || self
            .judge_wait
            .iter()
            .any(|(judge, waits)| mine(judge) || waits.iter().any(mine))
    }

    /// A node left without finishing (cancelled, deleted, undone away): judges waiting for it
    /// give up (as failed in a batch) instead of waiting forever or judging a cancel notice.
    pub(crate) fn abandon_judge_waits(&mut self, id: usize) {
        let judges: Vec<usize> = self
            .judge_wait
            .iter()
            .filter(|(j, waits)| **j == id || waits.contains(&id))
            .map(|(j, _)| *j)
            .collect();
        for judge in judges {
            self.judge_wait.remove(&judge);
            self.judge_rounds.remove(&judge);
            self.judge_candidates.remove(&judge);
            if judge != id && self.batch.queue().contains(&judge) {
                self.cascade_advance(judge, false);
            }
        }
    }

    /// Leaves out batch nodes no live link leads to: every input in the batch is finished
    /// and each was itself left out or is a branch that picked another way. Repeats so the
    /// whole dead path goes. These are not failures: output cleared, counted as done only.
    fn skip_dead_branches(&mut self) {
        let lang = self.config.lang;
        // A link goes dead only out of a branch, a skipped node or an "on error" link: a
        // canvas with none of them has nothing to leave out.
        if !self
            .nodes
            .iter()
            .any(|n| n.branch_skipped || n.mode == NodeMode::Branch || !n.error_inputs.is_empty())
        {
            return;
        }
        loop {
            // Looked up by set and map: by scan this was the queue times the canvas for
            // every finished node.
            let view = self.batch_view();
            if !self.batch.is_active() {
                return;
            }
            let dead: Vec<usize> = self
                .batch
                .queue()
                .iter()
                .copied()
                .filter(|id| !view.done.contains(id) && !self.pending.contains_key(id))
                .filter(|id| !self.judge_wait.contains_key(id))
                .filter(|id| !self.runctl.retry.contains_key(id))
                .filter(|id| {
                    let Some(node) = view.node(&self.nodes, *id) else {
                        return false;
                    };
                    let (ins, out): (Vec<&PromptNode>, Vec<&PromptNode>) = node
                        .inputs
                        .iter()
                        .filter_map(|src| view.node(&self.nodes, *src))
                        .partition(|src| view.queue_at.contains_key(&src.id));
                    // An answer from outside this run keeps it alive: a merge of it and a
                    // dead branch was left out in "from here" (12-23, r2).
                    !ins.is_empty()
                        && !out.iter().any(|src| node.gets_answer(src))
                        && ins.iter().all(|src| view.done.contains(&src.id))
                        && ins
                            .iter()
                            .all(|src| src.branch_skipped || !node.edge_active(src))
                })
                .collect();
            if dead.is_empty() {
                return;
            }
            for id in dead {
                if let BatchState::Running { done, .. } = &mut self.batch {
                    done.push(id);
                }
                if let Some(node) = view
                    .pos
                    .get(&id)
                    .copied()
                    .filter(|i| self.nodes.get(*i).is_some_and(|n| n.id == id))
                    .map(|i| &mut self.nodes[i])
                {
                    Self::stash_output(node);
                    node.branch_skipped = true;
                    self.status = t(lang, "노드 '{}': 선택되지 않은 가지라 건너뜁니다.")
                        .replace("{}", &node.title);
                }
                self.record_node(id);
            }
        }
    }

    /// Starts one batch node. A node that cannot start (e.g. an agent with no MCP server
    /// connected) is recorded as failed at once, so the batch moves on to the next node
    /// instead of seeing no pending job and ending as "complete".
    fn launch_in_batch(&mut self, id: usize) {
        let already_done = match &self.batch {
            BatchState::Idle => return,
            BatchState::Running { done, .. } => done.contains(&id),
        };
        if already_done || self.pending.contains_key(&id) || self.runctl.retry.contains_key(&id) {
            return;
        }
        if self.runctl.unknown.remove(&id) {
            let text = t(
                self.config.lang,
                "[오류] 앱이 이 노드를 실행하던 중에 꺼져 결과를 모릅니다. 확인한 뒤 직접 실행하세요.",
            );
            self.fail_node(id, text.to_string());
            return;
        }
        if let Some(key) = self.replay_key(id) {
            self.runctl.keys.insert(id, key);
        }
        if let Some(replayed) = self.try_replay(id) {
            if replayed {
                self.cascade_advance(id, true);
            }
            return;
        }
        if self.pretend_run(id) || self.try_reuse(id) {
            self.cascade_advance(id, true);
            return;
        }
        if let Some(why) = self.over_budget(id) {
            self.fail_node(id, why);
            return;
        }
        self.spawn_generate(id);
        if !self.pending.contains_key(&id) && !self.runctl.retry.contains_key(&id) {
            self.fail_unstarted(id);
        }
    }

    /// A node `spawn_generate` could not start (no sub-canvas file, no approved skill, no
    /// tools…): only the status said why, and the card kept its last good answer, which
    /// the run record then stored as this run's answer. The reason becomes its output.
    fn fail_unstarted(&mut self, id: usize) {
        let finished = match &self.batch {
            BatchState::Running { done, .. } => done.contains(&id),
            BatchState::Idle => false,
        };
        if finished {
            return;
        }
        // It wrote its own error already (a missing run variable): wrapped again, the card
        // said "[error] title: [error] …" and its real last answer was pushed out.
        if self.runctl.failed_on_start == Some(id) {
            self.runctl.failed_on_start = None;
            self.cascade_advance(id, false);
            return;
        }
        let why = t(self.config.lang, "[오류] {e}").replace("{e}", &self.status);
        self.fail_node(id, why);
    }

    // ── Retries, reuse, budget, records ─────────────────────────

    /// Variable values a run uses now: the canvas's, overlaid with this batch's own.
    pub(crate) fn active_vars(&self) -> Vec<crate::store::RunVar> {
        match &self.runctl.vars_override {
            Some(over) => crate::runctl::merged_vars(&self.vars, over),
            None => self.vars.clone(),
        }
    }

    /// After a passing failure with tries left: waits a while and runs the node again
    /// (still the same step of the batch). Returns true when it will.
    pub(crate) fn schedule_retry(&mut self, id: usize, e: &JobError) -> bool {
        let lang = self.config.lang;
        let Some(node) = self.nodes.iter().find(|n| n.id == id) else {
            return false;
        };
        let used = self.runctl.attempts.get(&id).copied().unwrap_or(0);
        // A rate limit is no fault of the request: more tries than for other errors.
        let throttled = e.throttled();
        // Not for a node that acts: a try runs all of it again (a speech-to-text node
        // uploaded, and paid for, every recording again). An agent's rate limit comes only
        // from before any tool ran (`from_agent`), so trying it again does nothing twice.
        // Nor does a sandbox's: refused with nothing billed (`Spent`), its code has not run.
        // It gave up on the first "overloaded" (12-24).
        let unbegun =
            node.in_sandbox() && matches!(e, JobError::ApiStatus(..) | JobError::Throttled(..));
        let safe = !node.has_side_effects() || node.mode == NodeMode::Agent || unbegun;
        let own = if unbegun {
            node.retry_limit_unbegun()
        } else {
            node.retry_limit()
        };
        let limit = own
            + if throttled && safe {
                THROTTLE_EXTRA_TRIES
            } else {
                0
            };
        if !e.is_retryable() || used >= limit {
            return false;
        }
        // An answer the AI searched the web for is billed by the search, in time or not: sent
        // again by itself, one slow question was paid for up to three times.
        if e.timed_out() && crate::autoweb::own_search(&self.config, node, self.node_provider(node))
        {
            return false;
        }
        let attempt = used + 1;
        if matches!(e, JobError::Timeout) {
            *self.runctl.stretched.entry(id).or_insert(0) += 1;
        }
        let seed = (unix_ms() as u64) ^ (id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let wait = crate::runctl::retry_delay(attempt, e.retry_after(), seed);
        self.status = t(
            lang,
            "노드 '{title}': {e} — {secs}초 뒤 다시 시도합니다 ({n}/{max})",
        )
        .replace("{title}", &node.title)
        .replace("{e}", &e.display(lang))
        .replace("{secs}", &wait.as_secs().max(1).to_string())
        .replace("{n}", &attempt.to_string())
        .replace("{max}", &limit.to_string());
        if throttled && node.mode.calls_provider() {
            let provider = self.node_provider(node);
            self.runctl.flow.rest(provider, Instant::now() + wait);
        }
        self.runctl.attempts.insert(id, attempt);
        self.runctl.retry.insert(
            id,
            crate::runctl::RetryWait {
                due: Instant::now() + wait,
            },
        );
        true
    }

    /// Node `id` does not start after all: it waits for no tools, and the feedback it held
    /// was for that start.
    pub(crate) fn no_wait_for_tools(&mut self, id: usize) {
        if self.runctl.tool_waits.remove(&id)
            && let Some(n) = self.nodes.iter_mut().find(|n| n.id == id)
        {
            n.feedback = None;
        }
    }

    /// Starts the nodes whose retry wait is over. One that cannot start ends its step as
    /// failed.
    pub(crate) fn fire_due_retries(&mut self) {
        let now = Instant::now();
        let due: Vec<usize> = self
            .runctl
            .retry
            .iter()
            .filter(|(_, w)| w.due <= now)
            .map(|(id, _)| *id)
            .collect();
        // Counted again only after a retry starts (it takes a slot).
        let mut used: Option<SlotsUsed> = None;
        for id in due {
            let gone = !self.nodes.iter().any(|n| n.id == id);
            if !gone {
                let counted = used.get_or_insert_with(|| self.slots_used());
                let node = self.nodes.iter().find(|n| n.id == id);
                let free = |n| self.slot_free_for(n, counted) && self.claim_slot(n);
                if !node.is_none_or(free) {
                    continue;
                }
            }
            used = None;
            self.runctl.retry.remove(&id);
            if gone {
                // Redo brings the node back under the same id.
                self.runctl.attempts.remove(&id);
                self.runctl.stretched.remove(&id);
                self.runctl.carried.remove(&id);
                continue;
            }
            // The rest of the run spent its budget while this one waited (12-27, A13).
            let step = self.batch.queue().contains(&id);
            if let Some(why) = step.then(|| self.over_budget(id)).flatten() {
                self.no_wait_for_tools(id);
                self.end_attempts(id, false);
                self.fail_node(id, why);
                self.settle_carried(id);
                self.settle_judge_waits(id);
                continue;
            }
            self.spawn_generate(id);
            if !self.pending.contains_key(&id) && !self.runctl.retry.contains_key(&id) {
                self.end_attempts(id, false);
                self.fail_unstarted(id);
                // After: writing the failure clears the card's usage.
                self.settle_carried(id);
                self.settle_judge_waits(id);
            }
        }
    }

    /// The node's run ended without an answer that takes them: what its earlier tries
    /// spent is put on the node now. Left carried, it was added to the next run's first
    /// answer (and that run's budget).
    fn settle_carried(&mut self, id: usize) {
        let Some((u, cost)) = self.runctl.carried.remove(&id) else {
            return;
        };
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
            node.last_usage = Some(u);
            node.last_cost = cost;
        }
    }

    /// Time until the next retry, so the frame loop wakes up for it.
    /// Retries already due wait for a free run slot, and a finishing job (which repaints)
    /// frees it: waking for them every 20 ms only spun.
    pub(crate) fn next_retry_in(&self) -> Option<Duration> {
        let now = Instant::now();
        // A retry already due that can start counts as now: added while a job's result was
        // handled (after this frame's retries fired), it waited for the next input event.
        // One waiting for a run slot is no wake-up time (it woke the window every 20 ms):
        // the job that frees the slot wakes it.
        let mut used = None;
        self.runctl
            .retry
            .iter()
            .filter_map(|(id, w)| {
                if w.due > now {
                    Some(w.due - now)
                } else {
                    let used = used.get_or_insert_with(|| self.slots_used());
                    self.slot_free_in(*id, used).then_some(Duration::ZERO)
                }
            })
            .min()
    }

    /// The node's run ended for good: its tries are forgotten, and on success the
    /// fingerprint of what it was given becomes its own.
    fn end_attempts(&mut self, id: usize, ok: bool) {
        // Kept for the run record, written after this (it said 0 tries every time).
        if let Some(n) = self.runctl.attempts.remove(&id) {
            self.runctl.tries_done.insert(id, n);
        }
        self.runctl.stretched.remove(&id);
        let fp = self.runctl.fingerprints.remove(&id);
        let answered_by = self.nodes.iter().find(|n| n.id == id).and_then(|n| {
            self.active_fallback(n).map(|_| {
                format!(
                    "{} · {}",
                    self.node_provider(n).label(crate::i18n::Lang::En),
                    self.node_model(n)
                )
            })
        });
        // Known before the fallback is forgotten: it may be the one that answered.
        let asked = self
            .nodes
            .iter()
            .find(|n| n.id == id && ok && n.mode.calls_provider())
            .map(|n| self.node_provider(n));
        self.runctl.fallback.remove(&id);
        if let Some(provider) = asked {
            self.runctl.flow.heard(provider);
        }
        self.keep_agent_memory(id, ok);
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
            node.last_fingerprint = if ok { fp } else { None };
            node.answered_by = if ok { answered_by } else { None };
            // A template gives its own text back: whose that is does not change.
            if node.mode != NodeMode::Template {
                node.made_by = asked;
            }
        }
    }

    /// What a run of `id` is given, hashed: mode, prompt and instructions (variables filled),
    /// provider and model with their options, the inputs as they would be sent, attached
    /// files (size and change time) and skills (by approval). None for modes whose answer
    /// can change on its own.
    pub(crate) fn node_fingerprint(&self, id: usize) -> Option<String> {
        let node = self.nodes.iter().find(|n| n.id == id)?;
        (node.reusable() && node.feedback.is_none()).then(|| self.given_to(node, false))
    }

    /// A picture as an answer depends on it: another one under the same name is another
    /// picture. `before`: as it was noted until 12-27, by its name alone (B5).
    fn picture_key(path: &str, before: bool) -> String {
        if before {
            return path.to_string();
        }
        crate::runctl::FileStamp::of(std::path::Path::new(path)).key()
    }

    /// The hash itself, of any node. `before`: as it was made until 12-27.
    pub(crate) fn given_to(&self, node: &PromptNode, before: bool) -> String {
        let vars = self.active_vars();
        let fill = |s: &str| crate::runctl::fill_vars(s, &vars).unwrap_or_else(|_| s.to_string());
        let direct: Vec<(String, String)> = crate::node::direct_inputs(node, &self.nodes)
            .into_iter()
            .map(|d| (d.title, d.text))
            .collect();
        let chain: Vec<(String, String)> = self
            .ancestor_blocks(node)
            .into_iter()
            .chain(node.context.iter().cloned())
            .map(|c| (c.source, c.text))
            .collect();
        let files: Vec<String> = node
            .attachments
            .iter()
            .map(|p| crate::runctl::FileStamp::of(std::path::Path::new(p)).key())
            .collect();
        // The one its prompt calls (`/name …`) is one of them.
        let called = crate::skills::slash(&fill(&node.prompt)).filter(|_| !before);
        let called = called.map(|(name, _)| name);
        let skills: Vec<String> = self
            .config
            .skill_approvals
            .iter()
            .filter(|a| node.skills.contains(&a.name) || called.as_ref() == Some(&a.name))
            .map(|a| format!("{}|{}", a.name, a.hash))
            .collect();
        let images: Vec<Option<String>> = std::iter::once(node)
            .chain(
                node.inputs
                    .iter()
                    .filter_map(|i| self.nodes.iter().find(|n| n.id == *i)),
            )
            .map(|n| Some(Self::picture_key(n.image_path.as_ref()?, before)))
            .collect();
        let mut value = serde_json::json!({
            "v": 1,
            "mode": crate::blueprint::mode_name(node.mode),
            "prompt": fill(&node.prompt),
            "system": fill(&node.system),
            "provider": self.node_provider(node).short(),
            "model": self.node_model(node),
            "temperature": node.temperature,
            "max_tokens": node.max_tokens,
            "effort": node.effort.map(|e| e.key()),
            "scope": format!("{:?}", node.input_scope),
            "fail": format!("{:?}", node.on_input_failed),
            "direct": direct,
            "chain": chain,
            "files": files,
            "skills": skills,
            "hosted": node.sandbox_skills(),
            "images": if node.see_images { images } else { Vec::new() },
            "deepseek_thinking": self.config.deepseek_thinking,
            "gemini_thinking": self.config.gemini_thinking,
        });
        // Only when there are some: answers kept from before are not asked again.
        if !node.note_pictures().is_empty() {
            let notes = node.note_pictures();
            let notes = notes.iter().map(|p| Self::picture_key(p, before));
            value["note_images"] = serde_json::json!(notes.collect::<Vec<_>>());
        }
        // As it always was, it has none: answers kept from before are not asked again.
        if node.mode.may_look_up() && !node.web_use.is_default() {
            value["web"] = node.web_use.key().into();
        }
        // The instructions a mode adds follow the screen's language, and so does the answer
        // (12-22, R13). Korean has none here: answers kept from before are not asked again.
        if self.config.lang != Lang::Ko {
            value["lang"] = self.config.lang.code().into();
        }
        crate::runctl::fingerprint(&value)
    }

    /// "Reuse unchanged": a batch node given exactly what its last good answer was given
    /// keeps that answer instead of calling again.
    fn try_reuse(&mut self, id: usize) -> bool {
        if !self.config.reuse_unchanged || self.batch.scope() == BatchScope::Compare {
            return false;
        }
        self.refresh_note_feeds();
        let Some(fp) = self.node_fingerprint(id) else {
            return false;
        };
        let lang = self.config.lang;
        let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) else {
            return false;
        };
        let good = !node.output.trim().is_empty() && !crate::node::is_failed_output(&node.output);
        if !good || node.last_fingerprint.as_deref() != Some(fp.as_str()) {
            return false;
        }
        node.reused = true;
        self.status =
            t(lang, "노드 '{}': 바뀐 것이 없어 지난 답을 다시 씁니다.").replace("{}", &node.title);
        true
    }

    /// What this batch has spent so far (USD of priced calls, tokens); reused answers are
    /// free.
    fn batch_spent(&self) -> (f64, u64) {
        if let Some(spent) = self.runctl.pass_spent.get() {
            return spent;
        }
        let spent = self.batch_spent_now();
        self.runctl.flow.tell_spent(spent.0, spent.1);
        if self.runctl.in_pass {
            self.runctl.pass_spent.set(Some(spent));
        }
        spent
    }

    fn batch_spent_now(&self) -> (f64, u64) {
        let BatchState::Running { queue, done, .. } = &self.batch else {
            return (0.0, 0);
        };
        // By set: asked for every node that starts, the scan was nodes² each time (8 s to
        // start 5,000 at once).
        let done: HashSet<usize> = done.iter().copied().collect();
        let queue: HashSet<usize> = queue.iter().copied().collect();
        // One a judge sent back still shows the round before, which `extra` counts: with
        // both, the budget ran out a round early (12-22, R18).
        let again: HashSet<usize> = self.judge_wait.values().flatten().copied().collect();
        let ran = self.nodes.iter().filter(|n| {
            queue.contains(&n.id) && done.contains(&n.id) && !again.contains(&n.id) && !n.reused
        });
        let extra = (self.runctl.extra_usd, self.runctl.extra_tokens);
        // What the run it goes on from had spent is this run's too: its limit started at
        // zero again with every "go on" (12-23, r8).
        let before = self.runctl.carried_spent;
        let extra = (extra.0 + before.0, extra.1 + before.1);
        ran.fold(extra, |(cost, tokens), n| {
            (
                cost + n.last_cost.unwrap_or(0.0),
                tokens + n.last_usage.as_ref().map_or(0, crate::runctl::usage_tokens),
            )
        })
    }

    /// The reason this batch may not start more paid work, when its budget is spent.
    pub(crate) fn budget_spent(&self) -> Option<String> {
        let cfg = &self.config;
        // No limit: nothing to add up.
        if cfg.budget_usd <= 0.0 && cfg.budget_tokens == 0 {
            return None;
        }
        let (cost, tokens) = self.batch_spent();
        // The sub-canvases at work have spent some of it already.
        let inside = self.runctl.flow.spent_inside();
        crate::flow::over_limit(cfg, cost + inside.0, tokens + inside.1)
    }

    /// A run nobody watches (a schedule, a changed file) that the estimate held back: the
    /// alarm says so, as the window may be closed.
    pub(crate) fn alarm_if_held(&mut self) {
        if self.runctl.blocked.is_some() {
            let why = self.status.clone();
            self.tell(&why);
            self.launch_alarm(why);
        }
    }

    /// Whether a run of `targets` started by hand is big enough to look at what it takes
    /// before it starts (the estimate reads the whole canvas).
    fn worth_asking(&self, targets: &[usize]) -> bool {
        use crate::runctl::ASK_FROM;
        if targets.len() < ASK_FROM && !self.nodes.iter().any(|n| n.inputs.len() >= ASK_FROM) {
            return false;
        }
        let its: HashSet<usize> = targets.iter().copied().collect();
        let mut paid = 0;
        self.nodes.iter().filter(|n| its.contains(&n.id)).any(|n| {
            let bills = n.bills_media() || (n.mode.asks_model() && self.node_provider(n).bills());
            paid += usize::from(bills);
            paid >= ASK_FROM || (bills && n.inputs.len() >= ASK_FROM)
        })
    }

    /// What to ask before a run by hand that takes `est`: a node given more than any model
    /// reads at once (found only after all before it were paid for), or very many paid nodes.
    fn asks_first(&self, est: &crate::estimate::Estimate) -> Option<String> {
        let lang = self.config.lang;
        let long = est
            .nodes
            .iter()
            .filter(|g| g.from_run.is_none())
            .find(|g| g.input / g.calls.max(1) > crate::runctl::TOO_LONG_TOKENS);
        if let Some(g) = long {
            let title = self.nodes.iter().find(|n| n.id == g.id);
            return Some(
                t(
                    lang,
                    "노드 '{title}'에 들어갈 글이 너무 깁니다 (약 {tokens}토큰). AI가 한 번에 읽을 수 없으니 입력을 나누거나 줄이세요.",
                )
                .replace("{tokens}", &(g.input / g.calls.max(1)).to_string())
                .replace("{title}", title.map_or("?", |n| n.title.as_str())),
            );
        }
        let pace = self
            .pace_of(est)
            .filter(|_| est.paid() >= crate::runctl::ASK_FROM);
        pace.map(|pace| {
            t(
                lang,
                "유료 노드가 많아 시작 전에 확인합니다. {line} · 한 번에 {c}개씩 약 {time}. 메뉴 → 실행에서 '그래도 실행'을 누르세요.",
            )
            .replace("{line}", &est.line(lang))
            .replace("{c}", &pace.at_once.to_string())
            .replace("{time}", &crate::speech::duration_text(lang, pace.secs))
        })
    }

    /// How long the calls of `est` take one after another as the settings let them go out,
    /// were none to wait for another.
    fn pace_of(&self, est: &crate::estimate::Estimate) -> Option<crate::runctl::Pace> {
        // Haiku 5.5 took 1.5 s for 60 tokens (5,000 calls, 12-31).
        const TOKENS_A_SECOND: f64 = 80.0;
        let by_id = crate::node::index_by_id(&self.nodes);
        let mut work: HashMap<Provider, f64> = HashMap::new();
        for g in &est.nodes {
            let Some(node) = by_id.get(&g.id).filter(|n| !n.bills_media()) else {
                continue;
            };
            let secs = g.calls.max(1) as f64 + g.output as f64 / TOKENS_A_SECOND;
            *work.entry(self.node_provider(node)).or_default() += secs;
        }
        let all: f64 = work.values().sum();
        let most = work.iter().max_by(|a, b| a.1.total_cmp(b.1))?.0;
        let takes = |cfg: &crate::store::AppConfig| {
            let total = crate::flow::total_cap(cfg);
            let of = |(p, secs): (&Provider, &f64)| {
                secs / crate::flow::provider_cap(cfg, *p).min(total) as f64
            };
            work.iter().map(of).fold(all / total as f64, f64::max)
        };
        let secs = takes(&self.config);
        let mut wide = self.config.clone();
        wide.max_concurrent = crate::store::MAX_CONCURRENT;
        wide.provider_concurrent = crate::store::MAX_CONCURRENT;
        let faster = takes(&wide);
        let at_once = crate::flow::provider_cap(&self.config, *most);
        Some(crate::runctl::Pace {
            at_once: at_once.min(crate::flow::total_cap(&self.config)),
            secs,
            faster: (secs > 60.0 && faster < secs * 0.7).then_some(faster),
        })
    }

    /// Whether a discount batch takes most of the paid nodes of `est`, a run by hand of all
    /// that are on.
    fn can_wait(&self, est: &crate::estimate::Estimate, scope: BatchScope) -> bool {
        if scope != BatchScope::All
            || self.runctl.discount
            || self.runctl.force_chain
            || self.runctl.vars_override.is_some()
            || !self.runctl.reattach.is_empty()
        {
            return false;
        }
        let on = || self.nodes.iter().filter(|n| n.enabled);
        if on().any(|n| n.mode.is_gate()) {
            return false;
        }
        let fit = on().filter(|n| self.batchable(n)).count();
        fit > 0 && fit * 2 >= est.paid()
    }

    /// Starts the held run with as many calls at once as the app allows, from now on.
    pub(crate) fn run_faster(&mut self) {
        if self.runctl.blocked.is_none() {
            return;
        }
        self.config.max_concurrent = crate::store::MAX_CONCURRENT;
        self.config.provider_concurrent = crate::store::MAX_CONCURRENT;
        self.mark_dirty();
        self.run_anyway();
    }

    /// Starts the held run as a discount batch.
    pub(crate) fn run_cheaper(&mut self) {
        let Some(held) = self.runctl.blocked.take() else {
            return;
        };
        // Asked about for its size, which was just answered; a limit on its cost is looked
        // at again, at half the price.
        self.runctl.over_ok = held.why.is_some();
        self.run_discounted();
        self.runctl.over_ok = false;
        // It asked to be pressed again, or could not start.
        if !self.batch.is_active() && self.runctl.blocked.is_none() {
            self.runctl.blocked = Some(held);
        }
    }

    /// What the run going on will have cost at its end: what is done of it, and for each
    /// paid node still to come what those that ask the same took.
    pub(crate) fn cost_at_end(&self) -> Option<f64> {
        /// Paid answers before anything is said: a few tell little.
        const TELLS: u32 = 10;
        let queue: HashSet<usize> = self.batch.queue().iter().copied().collect();
        let done: HashSet<usize> = self.batch.done().iter().copied().collect();
        let (mut spent, mut seen) = (0.0, 0u32);
        let mut by_kin: HashMap<u64, (f64, u32)> = HashMap::new();
        let mut left = Vec::new();
        for node in self.nodes.iter().filter(|n| queue.contains(&n.id)) {
            if !node.mode.asks_model() || !self.node_provider(node).bills() {
                continue;
            }
            let kin = crate::ahead::kin(node, &self.node_model(node));
            if !done.contains(&node.id) {
                left.push(kin);
            } else if let (Some(cost), false) = (node.last_cost, node.reused) {
                spent += cost;
                seen += 1;
                let its = by_kin.entry(kin).or_default();
                *its = (its.0 + cost, its.1 + 1);
            } else if node.last_usage.is_some() && !node.reused {
                // A model without a known price.
                return None;
            }
        }
        if seen < TELLS || left.is_empty() {
            return None;
        }
        let mean = spent / f64::from(seen);
        let each = |kin: &u64| by_kin.get(kin).map_or(mean, |(c, n)| c / f64::from(*n));
        Some(spent + left.iter().map(each).sum::<f64>())
    }

    /// The words beside the progress of a run: what it will have cost at its end and how
    /// long it still takes, as what is done of it tells.
    pub(crate) fn run_outlook(&mut self) -> Option<String> {
        const EVERY: Duration = Duration::from_secs(2);
        const TELLS: usize = 10;
        let (done, all) = (self.batch.done_count(), self.batch.queue().len());
        let now = Instant::now();
        let look = &mut self.runctl.outlook;
        let begun = *look.begun.get_or_insert_with(|| {
            look.from = done;
            now
        });
        let fresh = look.at.is_some_and(|at| now.duration_since(at) < EVERY);
        if !fresh && look.done != done {
            look.at = Some(now);
            look.done = done;
            let finished = done.saturating_sub(look.from);
            // The answers of a discount batch all come at once.
            let tells = finished >= TELLS && done < all && !self.runctl.discount;
            let rest = tells.then(|| {
                let each = now.duration_since(begun).as_secs_f64() / finished as f64;
                crate::speech::duration_text(self.config.lang, each * (all - done) as f64)
            });
            let cost = self.cost_at_end();
            let lang = self.config.lang;
            let usd = |c| crate::pricing::format_cost(Some(c));
            self.runctl.outlook.text = match (cost, rest) {
                (Some(c), Some(rest)) => Some(
                    t(lang, "끝까지 약 {usd} · 약 {time} 남음")
                        .replace("{usd}", &usd(c))
                        .replace("{time}", &rest),
                ),
                (Some(c), None) => Some(t(lang, "끝까지 약 {usd}").replace("{usd}", &usd(c))),
                (None, Some(rest)) => Some(t(lang, "약 {time} 남음").replace("{time}", &rest)),
                (None, None) => None,
            };
        }
        self.runctl.outlook.text.clone()
    }

    /// The characters `node` would be sent, when no model reads that many at once.
    fn too_long(&self, node: &PromptNode) -> Option<usize> {
        let work = node.mode.traits().work;
        if !node.mode.asks_model() || work == crate::modes::Work::ModelPerItem {
            return None;
        }
        let read: usize = self
            .ancestor_blocks(node)
            .iter()
            .map(|c| c.text.chars().count())
            .sum();
        let all = read + node.prompt.chars().count() + node.video.script.chars().count();
        (all > crate::runctl::TOO_LONG_CHARS).then_some(all)
    }

    /// Starts the batch the estimate held back, as it was asked.
    pub(crate) fn run_anyway(&mut self) {
        let Some(b) = self.runctl.blocked.take() else {
            return;
        };
        self.runctl.over_ok = true;
        self.runctl.discount = b.discount;
        self.runctl.force_chain = b.chain;
        self.runctl.reattach = b.reattach;
        self.runctl.unknown = b.unknown;
        self.runctl.vars_override = b.vars;
        self.runctl.set_suite_state(b.suite);
        if b.suite.is_some() {
            self.runctl.row_memory = Some(self.extras.memory.clone());
        }
        // Held for its length or number of nodes, not its cost: what was spent before still
        // counts against the limit (12-26, A6).
        if b.why.is_some() {
            self.runctl.carry = b.carry;
        }
        if self.start_batch(b.targets, b.scope, b.skipped_off, b.skipped_empty) {
            if let Some(id) = b.resumed {
                if self.runctl.resume.as_ref().is_some_and(|r| r.id == id) {
                    self.runctl.resume = None;
                }
                Self::close_record_on_disk(&id);
            }
        } else {
            self.runctl.discount = false;
            self.runctl.force_chain = false;
            self.runctl.reattach.clear();
            self.runctl.unknown.clear();
            self.runctl.vars_override = None;
            self.runctl.set_suite_state(None);
        }
        self.runctl.over_ok = false;
    }

    /// What a node is given when it starts, hashed, for replaying a record: the reuse
    /// fingerprint where the node has one, otherwise its mode, settings, prompt (variables
    /// filled) and inputs. A node that writes or sends is replayed too: a replay is for
    /// testing and showing, where it must not act again.
    pub(crate) fn replay_key(&self, id: usize) -> Option<String> {
        self.replay_keys(id).map(|(now, _)| now)
    }

    /// `replay_key`, and the keys records of before have for the same node. One from before
    /// 12-24 did not know the knowledge base, the steps, the tools or the sub-canvas's file,
    /// and a changed one was answered with the recorded text (C6); one from before 12-27
    /// knew a picture by its name alone (B5).
    fn replay_keys(&self, id: usize) -> Option<(String, Vec<String>)> {
        if let Some(fp) = self.node_fingerprint(id) {
            let node = self.nodes.iter().find(|n| n.id == id)?;
            return Some((fp, vec![self.given_to(node, true)]));
        }
        let node = self.nodes.iter().find(|n| n.id == id)?;
        let vars = self.active_vars();
        let fill = |s: &str| crate::runctl::fill_vars(s, &vars).unwrap_or_else(|_| s.to_string());
        let given: Vec<String> = crate::node::direct_inputs(node, &self.nodes)
            .into_iter()
            .map(|d| d.text)
            .collect();
        let stamps = |paths: &mut dyn Iterator<Item = std::path::PathBuf>| -> Vec<String> {
            paths
                .map(|p| crate::runctl::FileStamp::of(&p).key())
                .collect()
        };
        let attached = stamps(&mut node.attachments.iter().map(std::path::PathBuf::from));
        // A file node's answer is its files: a changed file is a different answer.
        let read = if node.mode == NodeMode::FileRead {
            let dir = std::path::Path::new(self.config.file_dir.trim());
            crate::runctl::file_stamps(dir, &fill(&node.prompt))
                .into_iter()
                .map(|f| f.key())
                .collect()
        } else {
            Vec::new()
        };
        let mut value = serde_json::json!({
            // As the records have it: a system output had no name of its own. Under its new
            // one its answer was not found, and the replay wrote the file again.
            "mode": crate::blueprint::mode_key(node.mode).unwrap_or("unknown"),
            "prompt": fill(&node.prompt),
            "system": fill(&node.system),
            "provider": self.node_provider(node).label(Lang::En),
            "model": self.node_model(node),
            "temperature": node.temperature,
            "max_tokens": node.max_tokens,
            "attachments": attached,
            "files": read,
            "inputs": given,
        });
        // Its own engine and choices: a picture asked for at another size or by another
        // engine was put back from the record as it was (12-23, r5). Not the speech keys:
        // each time they are written they are encrypted anew, so with one saved no record
        // fitted and the replay paid for the sound again.
        let mut speech = self.config.speech.clone();
        speech.strip_secrets();
        let eleven = match node.mode {
            NodeMode::Audio => node.tts_engine == crate::speech::TtsEngine::ElevenLabs,
            _ => {
                node.stt_engine.unwrap_or(speech.stt_engine) == crate::speech::SttEngine::ElevenLabs
            }
        };
        if !eleven {
            speech.eleven = Default::default();
        }
        match node.mode {
            NodeMode::Image => {
                let shown = node.picture_references(&self.nodes);
                value["made_by"] = serde_json::json!({
                    "options": node.image,
                    "model": self.config.image_models.model(node.image.engine),
                    "references": stamps(&mut shown.iter().map(std::path::PathBuf::from)),
                });
            }
            NodeMode::Audio => {
                value["made_by"] = serde_json::json!({
                    "engine": node.tts_engine,
                    "voice": node.voice,
                    "settings": speech,
                });
                if eleven {
                    value["made_by"]["eleven"] = serde_json::json!(node.eleven);
                }
            }
            NodeMode::Transcribe => {
                value["made_by"] = serde_json::json!({
                    "engine": node.stt_engine.unwrap_or(speech.stt_engine),
                    "settings": speech,
                });
            }
            _ => {}
        }
        // An answer of the web had the reuse key until 12-24 (A6): looked for under another,
        // the replay searched, and paid, again.
        let before = if node.mode == NodeMode::WebAnswer && node.feedback.is_none() {
            self.given_to(node, true)
        } else {
            crate::runctl::fingerprint(&value)
        };
        let mut with = |more: serde_json::Value| {
            value["more"] = more;
            format!("{REPLAY_KEY}{}", crate::runctl::fingerprint(&value))
        };
        let last = with(self.replay_more(node, &vars, true));
        let now = with(self.replay_more(node, &vars, false));
        Some((now, vec![last, before]))
    }

    /// What else the answer of a node without a fingerprint depends on. Not the canvas's
    /// memory: a run writes in it, and a replay of that run would match nothing.
    fn replay_more(
        &self,
        node: &PromptNode,
        vars: &[crate::store::RunVar],
        before: bool,
    ) -> serde_json::Value {
        use serde_json::json;
        let filled = crate::runctl::fill_vars(&node.prompt, vars);
        let called = crate::skills::slash(filled.as_ref().unwrap_or(&node.prompt));
        let called = called.filter(|_| !before).map(|(name, _)| name);
        let t = node.traits();
        let mut more = json!({});
        if t.scope {
            let chain: Vec<(String, String)> = self
                .ancestor_blocks(node)
                .into_iter()
                .chain(node.context.iter().cloned())
                .map(|c| (c.source, c.text))
                .collect();
            more["reads"] = json!([format!("{:?}", node.input_scope), chain]);
        }
        // Each as it was when a person approved it.
        let approved = |named: &dyn Fn(&str) -> bool| -> Vec<(String, String)> {
            let all = self.config.skill_approvals.iter();
            all.filter(|a| named(&a.name))
                .map(|a| (a.name.clone(), a.hash.clone()))
                .collect()
        };
        // The skills an agent may turn on by itself.
        let offered = |name: &str| {
            self.all_skills()
                .any(|s| s.name == name && s.offered_to_models() && self.skill_approved(s))
        };
        if node.mode.asks_model() {
            more["asked"] = json!({
                "effort": node.effort.map(|e| e.key()),
                "skills": approved(&|name| {
                    node.skills.iter().any(|s| s == name) || called.as_deref() == Some(name)
                }),
                "sandbox": node.sandbox_skills(),
                "thinking": [self.config.deepseek_thinking, self.config.gemini_thinking],
            });
        }
        if t.pictures && node.see_images {
            let shown: Vec<Option<String>> = std::iter::once(node)
                .chain(
                    node.inputs
                        .iter()
                        .filter_map(|i| self.nodes.iter().find(|n| n.id == *i)),
                )
                .map(|n| Some(Self::picture_key(n.image_path.as_ref()?, before)))
                .collect();
            more["pictures"] = json!(shown);
        }
        if t.pictures && !node.note_pictures().is_empty() {
            let notes = node.note_pictures();
            let notes = notes.iter().map(|p| Self::picture_key(p, before));
            more["note_pictures"] = json!(notes.collect::<Vec<_>>());
        }
        if node.mode.may_look_up() && !node.web_use.is_default() {
            more["web"] = json!(node.web_use.key());
        }
        if node.searches_always() {
            more["search"] = json!([self.config.search_provider, self.config.search_max]);
        }
        match node.mode {
            NodeMode::Judge => {
                more["pass"] = json!(node.pass_score);
                if node.stop_below {
                    more["stop"] = json!(true);
                }
                if !before {
                    let grounds = self.judge_grounds(node);
                    let grounds: Vec<_> = grounds.iter().map(|b| (&b.source, &b.text)).collect();
                    more["grounds"] = json!(grounds);
                }
            }
            NodeMode::WebSearch | NodeMode::WebAnswer => {
                more["search"] = json!([self.config.search_provider, self.config.search_max]);
            }
            NodeMode::WebCrawl => {
                more["pages"] = json!([self.config.crawl_depth, self.config.crawl_max_pages]);
            }
            NodeMode::WebVideo => {
                more["video"] = json!([node.video.url.trim(), node.video.part()]);
                if !node.video.script.trim().is_empty() {
                    more["script"] = json!(node.video.script.trim());
                }
            }
            NodeMode::Agent => {
                // Those set up, not those connected now: a replay may come before they are.
                let servers: Vec<_> = self
                    .servers
                    .iter()
                    .map(|s| (&s.name, &s.command, &s.args))
                    .collect();
                more["tools"] = json!({
                    "steps": node.max_steps.clamp(1, 10),
                    "memory": node.agent_memory,
                    "servers": servers,
                    "destructive": self.config.agent_destructive,
                    "skills": approved(&offered),
                });
                // Not when nothing was said of any: the answers of before stay good.
                if !self.config.agent_tools.is_empty() {
                    more["tools"]["rules"] = json!(self.config.agent_tools);
                }
            }
            NodeMode::SubCanvas => {
                let values: Vec<(&str, &str)> = vars
                    .iter()
                    .map(|v| (v.name.as_str(), v.value.as_str()))
                    .collect();
                let inside = crate::subcanvas::contents(&node.prompt, vars);
                let skills = approved(&|name| {
                    inside.skills.contains(name) || (inside.agent && offered(name))
                });
                more["canvas"] = json!([inside.files, values, skills]);
            }
            _ => {}
        }
        let base = match node.mode {
            NodeMode::Knowledge | NodeMode::KnowledgeAnswer | NodeMode::Agent => {
                self.kb_named(&node.knowledge)
            }
            _ => None,
        };
        if let Some(kb) = base {
            // What it finds changes when it is indexed again, not when it is renamed.
            let index = crate::knowledge::index_path(&kb.name).map(|p| {
                crate::runctl::FileStamp {
                    name: String::new(),
                    ..crate::runctl::FileStamp::of(&p)
                }
                .key()
            });
            more["knowledge"] = json!([kb.provider, kb.model, node.knowledge_k, index]);
        }
        more
    }

    /// The replay key of a node a judge runs again: of what it is given without the judge's
    /// words and on its own model, which is what a replay asks with. Without one, no run
    /// with a judge could be replayed (12-23, r4).
    pub(crate) fn keep_key(&mut self, id: usize) {
        if !self.batch.queue().contains(&id) {
            return;
        }
        let said = self
            .nodes
            .iter_mut()
            .find(|n| n.id == id)
            .and_then(|n| n.feedback.take());
        let climbed = self.runctl.fallback.remove(&id);
        let key = self.replay_key(id);
        if let Some(step) = climbed {
            self.runctl.fallback.insert(id, step);
        }
        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
            n.feedback = said;
        }
        if let Some(key) = key {
            self.runctl.keys.insert(id, key);
        }
    }

    /// A branch node answered `text`: the way it takes. The rules are read as the job read
    /// them, with this run's values in: as written, `score >= {{var.t}}` chose another
    /// branch than the job.
    pub(crate) fn take_branch(node: &mut PromptNode, vars: &[crate::store::RunVar], text: &str) {
        if node.mode == NodeMode::Branch {
            let rules = crate::runctl::fill_vars(&node.prompt, vars)
                .unwrap_or_else(|_| node.prompt.clone());
            node.branch_taken = crate::exec::choose_branch(&rules, text).ok();
        }
    }

    /// During a replay: Some(true) when the record had this node's answer for what it is
    /// given now (it is put back), Some(false) when it had none and the replay is offline
    /// (the node failed), None to run it for real.
    fn try_replay(&mut self, id: usize) -> Option<bool> {
        let lang = self.config.lang;
        let replay = self.runctl.replay.as_ref()?;
        let key = self.runctl.keys.get(&id)?;
        // A record from before is asked with the key it was made with.
        let older = |r: &crate::runctl::RunNode| {
            let keys = r
                .key
                .as_ref()
                .and_then(|k| Some((k, self.replay_keys(id)?.1)));
            keys.is_some_and(|(k, before)| before.contains(k))
        };
        // Asked for in another language than the screen's now, it is another answer.
        let spoken = replay.record.lang.is_none_or(|l| l == lang);
        let hit = replay
            .record
            .nodes
            .iter()
            .find(|r| spoken && r.id == id && r.ok && (r.key.as_ref() == Some(key) || older(r)))
            // Cut at the record's limit: not the whole answer.
            .filter(|r| r.output.chars().count() < crate::runctl::RECORD_OUTPUT_MAX)
            .map(|r| (r.output.clone(), r.usage, r.cost));
        match hit {
            Some((output, usage, cost)) => {
                let vars = self.active_vars();
                let node = self.nodes.iter_mut().find(|n| n.id == id)?;
                Self::stash_output(node);
                // The way this answer took, not the last run's (12-22, R1).
                Self::take_branch(node, &vars, &output);
                node.output = output;
                node.take_made_file();
                node.reused = true;
                // Of the run that made it, as a reused answer keeps its own: without it an
                // answer cut off at the output limit looked whole. No sum counts it.
                node.last_usage = usage;
                node.last_cost = cost;
                node.made_by = None;
                self.status =
                    t(lang, "노드 '{}': 녹화된 답을 다시 씁니다.").replace("{}", &node.title);
                self.mark_dirty();
                Some(true)
            }
            None if replay.offline => {
                let text = t(
                    lang,
                    "[오류] 녹화에 이 입력의 답이 없어 실행하지 않았습니다 (녹화만 쓰는 재생).",
                );
                self.fail_node(id, text.to_string());
                Some(false)
            }
            None => None,
        }
    }

    /// Runs every node that is on, answering from `rec` where nothing changed since: what
    /// changed runs for real (or, `offline`, fails).
    pub(crate) fn replay_run(&mut self, rec: crate::runctl::RunRecord, offline: bool) {
        if self.batch.is_active() {
            return;
        }
        self.runctl.replay = Some(crate::runctl::Replay {
            record: rec,
            offline,
        });
        self.run_batch();
        if !self.batch.is_active() && self.runctl.replay.is_some() {
            // Nothing started (or it all ended at once and was cleared already).
            self.runctl.replay = None;
        }
    }

    /// Whether a node can go to a discount batch: a Claude answer of the plain kind (no
    /// files, images, skills or tools; nothing streamed or post-processed).
    pub(crate) fn batchable(&self, node: &PromptNode) -> bool {
        // An allow list of the modes that are exactly one model call with the node's own
        // prompt: the batch sends only that call. An exclusion list let a new mode slip in
        // (a knowledge answer went without its retrieval).
        self.node_provider(node) == Provider::Claude
            && node.mode.is_plain_call()
            && !node.searches_always()
            && !node.in_sandbox()
            && node.skills.is_empty()
            && !self.calls_skill(node)
            && node.attachments.is_empty()
            && !node.see_images
            && node.note_pictures().is_empty()
    }

    /// Its prompt starts with a skill's name (`/name …`): the skill goes with it, and not the
    /// words as they are typed (12-27, B6).
    fn calls_skill(&self, node: &PromptNode) -> bool {
        crate::skills::slash(&node.prompt)
            .and_then(|(name, _)| self.skill_named(&name))
            .is_some_and(|s| s.user_invocable)
    }

    /// Queues a node for the discount batch handed in at the end of this pass. It waits like
    /// any job; the answer arrives when the whole batch has ended.
    fn queue_for_batch(&mut self, node_id: usize) {
        let lang = self.config.lang;
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id) else {
            return;
        };
        let mut context = ancestor_context(node, &self.nodes);
        context.extend(node.context.iter().cloned());
        push_feedback(node, &mut context);
        let system = if node.system.trim().is_empty() {
            node.mode.system_preset_in(lang).unwrap_or_default()
        } else {
            node.system.clone()
        };
        let model = self.node_model(node);
        let req = LlmRequest::new(
            feedback_prompt_on(node, &node.prompt),
            context,
            model.clone(),
        )
        .with_options(node.temperature, node.max_tokens, system)
        .with_effort(node.effort.map(|e| e.key()));
        let title = node.title.clone();
        self.note_model(model);
        let (tx, rx) = mpsc::channel();
        let (ptx, prx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.pending.insert(
            node_id,
            PendingJob {
                rx,
                progress: Some(prx),
                started: Instant::now(),
                timeout: BATCH_WAIT,
                kind: JobKind::Generate,
                cancel: Some(Arc::clone(&cancel)),
            },
        );
        self.runctl.batched.insert(node_id);
        self.runctl.to_batch.push(crate::runctl::BatchSlot {
            id: node_id,
            req,
            tx,
            progress: ptx,
            cancel,
        });
        self.status = t(
            lang,
            "노드 '{title}': 할인 일괄 처리에 넣었습니다 (최대 24시간).",
        )
        .replace("{title}", &title);
    }

    /// Hands the queued discount nodes in, one batch per pass (a resumed node rejoins the
    /// batch it was already in).
    fn flush_batches(&mut self) {
        if self.runctl.to_batch.is_empty() {
            return;
        }
        let slots = std::mem::take(&mut self.runctl.to_batch);
        let mut groups: Vec<(Option<String>, Vec<crate::runctl::BatchSlot>)> = Vec::new();
        for slot in slots {
            let joins = self.runctl.reattach.remove(&slot.id);
            match groups.iter_mut().find(|(g, _)| *g == joins) {
                Some((_, list)) => list.push(slot),
                None => groups.push((joins, vec![slot])),
            }
        }
        let (endpoint, _, _) = self.config.connection_for(Provider::Claude);
        let key = self.key_for(Provider::Claude);
        let groups = groups.into_iter().flat_map(|(existing, slots)| {
            // One picked up is as it was handed in.
            let parts = if existing.is_some() {
                vec![slots]
            } else {
                crate::runctl::batch_parts(slots, crate::runctl::BATCH_BYTES)
            };
            parts.into_iter().map(move |p| (existing.clone(), p))
        });
        for (existing, slots) in groups {
            let client =
                crate::llm::ClaudeClient::new(endpoint.clone(), key.clone(), self.timeout())
                    .with_cache(self.config.claude_cache);
            let log = Arc::clone(&self.runctl.batch_log);
            let lang = self.config.lang;
            std::thread::Builder::new()
                .name("job-claude-batch".to_string())
                .spawn(move || run_claude_batch(&client, existing, slots, &log, lang))
                .ok();
        }
    }

    /// Puts the batches the threads handed in into the run record.
    fn take_batch_log(&mut self) {
        let handed: Vec<crate::runctl::RecordBatch> = match self.runctl.batch_log.lock() {
            Ok(mut log) => std::mem::take(&mut *log),
            Err(_) => return,
        };
        if handed.is_empty() {
            return;
        }
        if let Some(record) = self.runctl.record.as_mut() {
            record.batches.extend(handed);
            self.save_run_record();
        }
    }

    /// Runs every node that is on, its Claude answers through the Message Batches API at
    /// half the price. Each step of links waits for its batch (up to a day), so a canvas
    /// with approvals, branches, waits or judges is refused.
    pub(crate) fn run_discounted(&mut self) {
        let lang = self.config.lang;
        if self.batch.is_active() {
            self.refuse_second_batch();
            return;
        }
        let on: Vec<&PromptNode> = self.nodes.iter().filter(|n| n.enabled).collect();
        if on.iter().any(|n| n.mode.is_gate()) {
            self.status = t(
                lang,
                "승인·분기·대기·평가 노드가 있는 캔버스는 할인 실행을 할 수 없습니다 (단계마다 최대 24시간이 걸립니다).",
            )
            .to_string();
            return;
        }
        if !on.iter().any(|n| self.batchable(n)) {
            self.status = t(
                lang,
                "할인 실행할 Claude 노드가 없습니다 (첨부·이미지·스킬이 없는 Claude AI 답변 노드만 일괄 처리됩니다).",
            )
            .to_string();
            return;
        }
        let enabled: Vec<PromptNode> = on.iter().map(|n| (*n).clone()).collect();
        // Asked first: held at its start, a deep one would be warned about once more.
        let ids: Vec<usize> = enabled.iter().map(|n| n.id).collect();
        if self.held_for_blanks(&ids) {
            return;
        }
        // Each level of links is one batch after the other, each up to a day: a 500-node
        // chain was 500 batches in a row. Asked again before a deep one starts.
        let levels = crate::node::flow_depths(&enabled)
            .values()
            .copied()
            .max()
            .map_or(1, |d| d + 1);
        if levels > DISCOUNT_DEEP_LEVELS
            && !self
                .runctl
                .discount_armed
                .is_some_and(|at| at.elapsed() < PRESS_AGAIN)
        {
            self.runctl.discount_armed = Some(Instant::now());
            self.status = t(
                lang,
                "연결이 {n}단이라 할인 실행은 묶음 {n}개를 차례로 보냅니다 (묶음마다 최대 24시간). 그래도 하려면 한 번 더 누르세요.",
            )
            .replace("{n}", &levels.to_string());
            return;
        }
        self.runctl.discount_armed = None;
        self.runctl.discount = true;
        // "Search if needed" is asked for in the middle of an answer, which a batch has not.
        let unsearched = enabled
            .iter()
            .filter(|n| {
                n.may_look_up()
                    && self.batchable(n)
                    && crate::autoweb::is_on(&self.config, self.node_provider(n))
            })
            .count();
        self.run_batch();
        if !self.batch.is_active() {
            self.runctl.discount = false;
            return;
        }
        if levels > 1 {
            self.status = format!(
                "{} · {}",
                self.status,
                t(lang, "연결 {n}단: 묶음 {n}개를 차례로 보냅니다")
                    .replace("{n}", &levels.to_string())
            );
        }
        if unsearched > 0 {
            self.status = format!(
                "{} · {}",
                self.status,
                t(lang, "필요할 때 웹을 검색하는 노드 {n}개는 할인 실행에서는 검색 없이 답합니다 (꼭 검색할 노드는 항상 검색하게 바꾸세요)")
                    .replace("{n}", &unsearched.to_string())
            );
        }
    }

    /// `budget_spent`, for a node that would spend: one that calls the AI provider. A run
    /// slot is the wrong key: HTTP, notifications, Python and web searches take one and cost
    /// nothing here, and a spent budget skipped them (and the steps after them).
    fn over_budget(&self, id: usize) -> Option<String> {
        let node = self.nodes.iter().find(|n| n.id == id)?;
        // Free pictures and Windows speech cost nothing; the other engines bill.
        let spends = node.mode.calls_provider() || node.bills_media();
        if !spends {
            return None;
        }
        self.budget_spent().or_else(|| self.turned_away(node))
    }

    /// Why a call of `node` is not sent: its provider has answered nothing but "too many
    /// requests" for minutes. Each of thousands of nodes waited for all its tries first.
    fn turned_away(&self, node: &PromptNode) -> Option<String> {
        if !node.mode.calls_provider() || !node.fallbacks.is_empty() {
            return None;
        }
        let provider = self.node_provider(node);
        let time = self.runctl.flow.shut_out(provider)?;
        Some(
            t(
                self.config.lang,
                "[오류] {ai}가 {n}분 넘게 '요청 한도 초과'로만 답해 보내지 않았습니다. 한도가 풀린 뒤 실패한 노드만 다시 실행하세요.",
            )
            .replace("{ai}", provider.short())
            .replace("{n}", &(time.as_secs() / 60).to_string()),
        )
    }

    /// Writes the record now, or (within a second of the last write) once that second is
    /// up: see `flush_run_record`.
    pub(crate) fn save_run_record_soon(&mut self) {
        let recent = self
            .runctl
            .record_written
            .is_some_and(|at| at.elapsed() < RECORD_EVERY);
        if recent {
            self.runctl.record_pending = true;
        } else {
            self.save_run_step();
        }
    }

    /// A record change held back by `save_run_record_soon`, written once its second is up.
    pub(crate) fn flush_run_record(&mut self, force: bool) {
        let due = self
            .runctl
            .record_written
            .is_none_or(|at| at.elapsed() >= RECORD_EVERY);
        if self.runctl.record_pending && (force || due) {
            self.save_run_step();
        }
    }

    /// The nodes of the running batch at work now, or waiting to try again.
    fn record_running(&self, queue: &[usize]) -> Vec<usize> {
        queue
            .iter()
            .copied()
            .filter(|id| {
                (self.pending.contains_key(id) && !self.approvals.contains_key(id))
                    || self.runctl.retry.contains_key(id)
            })
            .collect()
    }

    /// Adds what changed since the last write to the running batch's record; writes it
    /// whole where that does not say it all.
    fn save_run_step(&mut self) {
        let BatchState::Running {
            queue,
            done,
            failed,
            ..
        } = &self.batch
        else {
            return self.save_run_record();
        };
        if self.config.keep_runs == 0 {
            return self.save_run_record();
        }
        let running = self.record_running(queue);
        let extra = (self.runctl.extra_usd, self.runctl.extra_tokens);
        let step = self
            .runctl
            .record
            .as_mut()
            .and_then(|r| Some((r.step(queue, done, failed, running, extra)?, r.id.clone())));
        let (Some((step, id)), Some(dir)) = (step, crate::runctl::runs_dir()) else {
            return self.save_run_record();
        };
        self.runctl.record_pending = false;
        self.runctl.record_written = Some(Instant::now());
        self.runctl
            .write_step(crate::runctl::record_path(&dir, &id), step);
    }

    /// Writes the running batch's record whole (its start and its end).
    pub(crate) fn save_run_record(&mut self) {
        self.runctl.record_pending = false;
        self.runctl.record_written = Some(Instant::now());
        if self.config.keep_runs == 0 {
            return;
        }
        let Some(dir) = crate::runctl::runs_dir() else {
            return;
        };
        let running = match (&self.batch, &self.runctl.record) {
            (BatchState::Running { queue, .. }, _) => self.record_running(queue),
            (_, Some(record)) => self.record_running(&record.queue),
            _ => Vec::new(),
        };
        let Some(record) = self.runctl.record.as_mut() else {
            return;
        };
        if let BatchState::Running {
            queue,
            done,
            failed,
            ..
        } = &self.batch
        {
            record.queue = queue.clone();
            record.done = done.clone();
            record.failed = failed.clone();
        }
        record.running = running;
        record.rev += 1;
        record.fresh.clear();
        record.extra = (self.runctl.extra_usd, self.runctl.extra_tokens);
        let path = crate::runctl::record_path(&dir, &record.id);
        if let Ok(json) = serde_json::to_string(record) {
            self.runctl.write(path, json);
        }
    }

    /// One node of the running batch finished (ran, failed, was skipped or reused).
    fn record_node(&mut self, id: usize) {
        let tries = self
            .runctl
            .attempts
            .get(&id)
            .copied()
            .or_else(|| self.runctl.tries_done.remove(&id))
            .unwrap_or(0);
        let Some(node) = self.nodes.iter().find(|n| n.id == id) else {
            return;
        };
        let mut entry = crate::runctl::RunNode::of(node, tries);
        entry.key = self.runctl.keys.remove(&id);
        let Some(record) = self.runctl.record.as_mut() else {
            return;
        };
        if !record.queue.contains(&id) {
            return;
        }
        record.put(entry);
        self.save_run_record_soon();
    }

    /// Closes the running batch's record and keeps only the newest ones.
    pub(crate) fn end_run_record(&mut self, state: crate::runctl::RunState) {
        self.close_trace(state);
        if self.runctl.record.is_none() {
            return;
        }
        if let Some(record) = self.runctl.record.as_mut() {
            record.state = state;
            if state != crate::runctl::RunState::Interrupted {
                record.ended = Some(crate::state::unix_now());
            }
        }
        self.save_run_record();
        if state != crate::runctl::RunState::Interrupted {
            self.runctl.finished = self.runctl.record.take();
        }
        if let Some(dir) = crate::runctl::runs_dir()
            && self.config.keep_runs > 0
        {
            crate::runctl::prune(&dir, self.config.keep_runs as usize);
        }
        self.runctl.history = None;
    }

    /// Sends the run span of the batch that just ended (once).
    fn close_trace(&mut self, state: crate::runctl::RunState) {
        let Some((span_id, start_ns)) = self.trace_root.take() else {
            return;
        };
        let (Some(trace_id), false) = (
            self.trace_id.clone(),
            self.config.otel_endpoint.trim().is_empty(),
        ) else {
            return;
        };
        let record = self.runctl.record.as_ref();
        let run = crate::otel::RunSpan {
            trace_id,
            span_id,
            start_ns,
            run_id: record.map(|r| r.id.clone()).unwrap_or_default(),
            scope: record.map(|r| r.scope.clone()).unwrap_or_default(),
            nodes: record.map_or(0, |r| r.nodes.len()),
            failed: record.map_or(0, |r| r.nodes.iter().filter(|n| n.failed()).count()),
            stopped: match state {
                crate::runctl::RunState::Cancelled => Some("cancelled"),
                crate::runctl::RunState::Interrupted => Some("interrupted"),
                _ => None,
            },
        };
        crate::otel::send(
            &self.config.otel_endpoint,
            &self.config.otel_headers,
            crate::otel::run_body(&run),
        );
    }

    /// Runs `wanted` (those that can run) as a "selected" batch with the current mode.
    pub(crate) fn run_ids(&mut self, wanted: Vec<usize>) -> bool {
        if self.refuse_second_batch() {
            return false;
        }
        let lang = self.config.lang;
        let busy: Vec<usize> = self.pending.keys().copied().collect();
        let targets = runnable_subset(&self.nodes, &wanted, &busy);
        if targets.is_empty() {
            self.status = t(
                lang,
                "실행할 노드가 없습니다 (OFF·빈 프롬프트·실행 중 제외).",
            )
            .to_string();
            return false;
        }
        let (off, empty) = Self::skipped_counts(&self.nodes, &wanted);
        self.start_batch(targets, BatchScope::Selected, off, empty)
    }

    /// Runs `id` and every node after it.
    pub(crate) fn run_from(&mut self, id: usize) -> bool {
        let wanted = crate::runctl::downstream(&self.nodes, id);
        self.run_linked(wanted)
    }

    /// `run_ids` for nodes that read one another: each waits for the ones before it. Side by
    /// side they all started at once and answered from the last run's answers.
    fn run_linked(&mut self, wanted: Vec<usize>) -> bool {
        if self.refuse_second_batch() {
            return false;
        }
        match self.config.mode {
            RunMode::Parallel => {
                self.runctl.force_chain = true;
                let started = self.run_ids(wanted);
                // A batch that already ended inside the start leaves the run mode alone.
                self.runctl.force_chain = started && self.batch.is_active();
                started
            }
            _ => self.run_ids(wanted),
        }
    }

    /// The videos linked into `ids` that nobody has looked at yet: with nothing told of its
    /// video, a node that asks about it has nothing to answer from.
    fn unseen_videos(&self, ids: &[usize]) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        for node in self.nodes.iter().filter(|n| ids.contains(&n.id)) {
            let films = self.nodes.iter().filter(|src| {
                src.mode == NodeMode::WebVideo
                    && node.inputs.contains(&src.id)
                    && src.enabled
                    && !src.lacks_prompt()
                    && (src.output.trim().is_empty() || crate::node::is_failed_output(&src.output))
                    && !ids.contains(&src.id)
                    && !self.pending.contains_key(&src.id)
            });
            for id in films.map(|n| n.id) {
                if !out.contains(&id) {
                    out.push(id);
                }
            }
        }
        out
    }

    /// Runs the videos `ids` ask about first, then `ids`, when there are any that nobody has
    /// looked at. Whether it did (or was held back).
    pub(crate) fn run_after_videos(&mut self, ids: &[usize]) -> bool {
        if self.batch.is_active() {
            return false;
        }
        let mut wanted = self.unseen_videos(ids);
        if wanted.is_empty() {
            return false;
        }
        wanted.extend(ids);
        // Side by side the question would not wait for its video.
        self.runctl.force_chain = true;
        let started = self.run_ids(wanted);
        // A batch that already ended inside the start leaves the run mode alone.
        self.runctl.force_chain = started && self.batch.is_active();
        true
    }

    /// Runs every node before `id`, then `id`.
    pub(crate) fn run_up_to(&mut self, id: usize) -> bool {
        let wanted = crate::runctl::upstream(&self.nodes, id);
        self.run_linked(wanted)
    }

    /// Runs again the nodes the last batch did not finish well: failed, skipped after a
    /// failure, or stopped.
    pub(crate) fn run_failed_again(&mut self) -> bool {
        let lang = self.config.lang;
        let wanted: Vec<usize> = self
            .runctl
            .last_batch
            .as_ref()
            .map(|b| b.failed.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|id| self.nodes.iter().any(|n| n.id == *id))
            .collect();
        if wanted.is_empty() {
            self.status = t(lang, "다시 실행할 실패 노드가 없습니다.").to_string();
            return false;
        }
        self.run_ids(wanted)
    }

    /// Ends a batch node as failed with `text` as its output, without running it.
    fn fail_node(&mut self, id: usize, text: String) {
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
            Self::stash_output(node);
            self.status = format!("{}: {text}", node.title);
            node.output = text;
            self.mark_dirty();
        }
        self.cascade_advance(id, false);
    }

    /// Finishes the batch when empty. Called whenever a job leaves.
    /// Also called from poll so the batch never stalls when a tool job finishes last.
    /// How long the longest rate-limit rest still runs, if any does.
    pub(crate) fn cooldown_left(&self) -> Option<Duration> {
        self.runctl.flow.rest_left()
    }

    pub(crate) fn finish_batch_if_idle(&mut self) {
        let lang = self.config.lang;
        if !matches!(self.batch, BatchState::Running { .. }) {
            return;
        }
        // Inside a readiness pass the pass is not over: whoever started it checks once it
        // is (asked here, the nodes the pass was about to start looked stranded).
        if self.runctl.launching {
            return;
        }
        // A node run on its own that waits for a person (up to a year) is not this batch's:
        // waiting for it kept the batch "running", and schedules, file watching, MCP runs and
        // suites were refused until someone answered.
        let busy = {
            let queue = self.batch.queue();
            self.pending
                .iter()
                .any(|(id, job)| job.timeout < APPROVAL_WAIT || queue.contains(id))
        };
        if !busy && self.runctl.retry.is_empty() {
            // Nodes of this batch that neither ran nor failed: they waited on a job outside
            // it (a tool call on the node before, an approval run alone). Started now if
            // they can; otherwise they did not run, and say so, so "run the failed ones
            // again" takes them. The batch used to end as complete without them.
            let stranded: Vec<usize> = match &self.batch {
                BatchState::Running {
                    queue,
                    done,
                    failed,
                    ..
                } => {
                    let ended: HashSet<usize> = done.iter().chain(failed).copied().collect();
                    queue
                        .iter()
                        .filter(|id| !ended.contains(id))
                        .copied()
                        .collect()
                }
                BatchState::Idle => Vec::new(),
            };
            // Resting after a rate limit, they are not stranded: they start when it ends.
            if !stranded.is_empty() && self.cooldown_left().is_some() {
                return;
            }
            if !stranded.is_empty() {
                self.launch_ready(None);
                // Nor are those that wait for a slot a sub-canvas has: one stopped a moment
                // ago gives its places back when its last call ends.
                if stranded.iter().any(|id| self.pending.contains_key(id))
                    || !self.runctl.retry.is_empty()
                    || self.runctl.look_again.is_some()
                {
                    return;
                }
                let why = t(
                    lang,
                    "[오류] 실행되지 않았습니다: 기다리던 앞 노드가 이 실행 밖의 작업이었습니다. 다시 실행하세요.",
                )
                .to_string();
                for id in stranded {
                    let open = matches!(
                        &self.batch,
                        BatchState::Running { done, failed, .. }
                            if !done.contains(&id) && !failed.contains(&id)
                    );
                    if open {
                        self.fail_node(id, why.clone());
                    }
                }
                // Failing them may have ended the batch already.
                if !matches!(self.batch, BatchState::Running { .. }) {
                    return;
                }
            }
            let scope = self.batch.scope();
            let queue = self.batch.queue().to_vec();
            let mut failed_ids = match &self.batch {
                BatchState::Running { failed, .. } => failed.clone(),
                BatchState::Idle => Vec::new(),
            };
            // A list some of whose items failed went on to the nodes after it, and "all done"
            // was said of it: it is one to run again.
            let of_it: HashSet<usize> = queue.iter().copied().collect();
            for n in self.nodes.iter().filter(|n| of_it.contains(&n.id)) {
                if crate::checked::map_failures(n).is_some() && !failed_ids.contains(&n.id) {
                    failed_ids.push(n.id);
                }
            }
            // A person's rejection (and what it stopped) is counted apart from errors.
            let outputs: HashMap<usize, &str> = self
                .nodes
                .iter()
                .map(|n| (n.id, n.output.as_str()))
                .collect();
            let output_of = |id: &usize| outputs.get(id).copied().unwrap_or("");
            let by_person = failed_ids
                .iter()
                .filter(|id| crate::node::is_stopped_by_person(output_of(id)))
                .count();
            let rejected = failed_ids
                .iter()
                .filter(|id| crate::node::is_rejected_output(output_of(id)))
                .count();
            let failed = failed_ids.len() - by_person;
            self.runctl.last_batch = Some(crate::runctl::LastBatch::ended(
                queue.clone(),
                failed_ids,
                &self.nodes,
                self.runctl.last_batch.as_ref(),
            ));
            self.end_run_record(crate::runctl::RunState::Done);
            self.runctl.vars_override = None;
            self.runctl.vars_from_suite = false;
            self.runctl.discount = false;
            self.runctl.reattach.clear();
            self.runctl.unknown.clear();
            self.runctl.force_chain = false;
            let replayed = self.runctl.replay.take().is_some();
            self.batch = BatchState::Idle;
            self.trace_id = None;
            let (ok_key, fail_key) = match scope {
                BatchScope::All => (
                    "전체 실행 완료. 오른쪽 '결과'에서 모아보세요.",
                    "전체 실행 완료 (실패 {failed}개). 오른쪽 '결과'에서 모아보세요.",
                ),
                BatchScope::Selected => (
                    "선택 실행 완료. 오른쪽 '결과'에서 모아보세요.",
                    "선택 실행 완료 (실패 {failed}개). 오른쪽 '결과'에서 모아보세요.",
                ),
                BatchScope::Compare => (
                    "AI 비교 완료. 평가 노드에서 점수를 보세요.",
                    "AI 비교 완료 (실패 {failed}개). 평가 노드에서 점수를 보세요.",
                ),
            };
            self.status = if failed > 0 {
                t(lang, fail_key).replace("{failed}", &failed.to_string())
            } else {
                t(lang, ok_key).to_string()
            };
            if rejected > 0 {
                let note = t(lang, "거절 {n}개").replace("{n}", &rejected.to_string());
                self.status = format!("{} · {note}", self.status);
            }
            let reused = self
                .nodes
                .iter()
                .filter(|n| n.reused && queue.contains(&n.id))
                .count();
            if reused > 0 {
                let note = if replayed {
                    t(lang, "녹화에서 재생 {n}개")
                } else {
                    t(lang, "재사용 {n}개")
                }
                .replace("{n}", &reused.to_string());
                self.status = format!("{} · {note}", self.status);
            }
            // Answers cut off at the output limit look finished; corrections made by hand
            // were replaced.
            let cut = self
                .nodes
                .iter()
                .filter(|n| n.answer_cut() && queue.contains(&n.id))
                .count();
            if cut > 0 {
                let note = t(lang, "출력 한도에서 잘린 답 {n}개").replace("{n}", &cut.to_string());
                self.status = format!("{} · {note}", self.status);
            }
            let replaced = self
                .nodes
                .iter()
                .filter(|n| {
                    n.kept_edit.is_some()
                        && !n.output_edited
                        && n.prev_output == n.kept_edit
                        && queue.contains(&n.id)
                })
                .count();
            if replaced > 0 {
                let note = t(
                    lang,
                    "직접 고친 출력 {n}개가 새 답으로 바뀜 (카드에서 되돌리기)",
                )
                .replace("{n}", &replaced.to_string());
                self.status = format!("{} · {note}", self.status);
            }
            if let Some(spent) = usage_summary(lang, &self.nodes, &queue) {
                self.status = format!("{} · {spent}", self.status);
            }
            for note in std::mem::take(&mut self.runctl.notes) {
                self.status = format!("{} · {note}", self.status);
            }
            if let Some(ab) = self.finish_skill_ab() {
                self.skill_report = ab.clone();
                self.status = format!("{} · {ab}", self.status);
            }
            // Batch completion alarm: summary + the head of the combined results.
            // Only this batch's nodes: a "run selected" alarm must not carry unrelated old outputs.
            let its: HashSet<usize> = queue.iter().copied().collect();
            // An evaluation tells once, at its end.
            if !self.runctl.suite_row {
                self.tell(&self.status.clone());
            }
            if !self.runctl.suite_row && self.config.alarm.any_ready() {
                let body = crate::node::combined_head(&self.nodes, &its, 1200);
                self.launch_alarm(format!("{}\n\n{}", self.status, body));
            }
            // Not for a replay (shown as costing nothing) or a suite's row.
            if scope != BatchScope::Compare
                && !replayed
                && !self.runctl.suite_row
                && self.config.live_ai_auto
            {
                let mine = self.nodes.iter().filter(|n| its.contains(&n.id));
                let ran: Vec<PromptNode> = mine.cloned().collect();
                self.auto_live_ai(&ran);
            }
            // A resumed row has no suite after it to end this (`finish_suite`).
            if self.suite_drive.is_none() {
                self.runctl.set_suite_state(None);
            }
        }
    }

    pub(crate) fn poll_jobs(&mut self) {
        self.flush_run_record(false);
        let lang = self.config.lang;
        // Flushes agent progress first. Fixes the order so the completion message comes later
        // and is never overwritten by a stale progress message.
        let mut latest: Option<String> = None;
        for job in self.pending.values_mut() {
            if let Some(prx) = &job.progress {
                while let Ok(msg) = prx.try_recv() {
                    if let Some(secs) = msg
                        .strip_prefix(SUB_LIMIT_MARK)
                        .and_then(|s| s.parse::<u64>().ok())
                    {
                        // Its own watch cancels it at the limit; this is for a thread
                        // that does not stop then.
                        let past = Duration::from_secs(secs).saturating_mul(2) + BACKSTOP_SLACK;
                        job.timeout = job.timeout.max(past);
                        continue;
                    }
                    // An agent asking whether it is still wanted (`Progress::wanted`).
                    if msg.is_empty() {
                        continue;
                    }
                    latest = Some(msg);
                }
            }
        }
        if let Some(msg) = latest {
            self.status = msg;
        }
        if !self.runctl.bills.is_empty() {
            self.take_late_bills();
        }
        // A sub-canvas at work asks for room and money while the canvas's own nodes end.
        if self.runctl.flow.in_use() {
            self.slots_used();
            if self.config.budget_usd > 0.0 || self.config.budget_tokens > 0 {
                self.batch_spent();
            }
        }
        self.fire_due_retries();
        if self.batch.is_active()
            && self
                .runctl
                .look_again
                .is_some_and(|at| at.elapsed() >= LOOK_AGAIN)
        {
            self.launch_ready(None);
        }
        // Before the jobs are read: an approval answered here is taken in this same pass.
        self.auto_approve_due();
        // Steps that answer at once (a template, a merge) are taken again in this same frame
        // while they keep coming, for a few milliseconds: taken one a frame, a chain of
        // 5,000 of them took minutes.
        let frame_start = Instant::now();
        loop {
            let ids: Vec<usize> = self.pending.keys().copied().collect();
            // The answers taken here start what they free in one readiness pass after them:
            // a pass for each of 5,000 answers that came together held one frame for 15 s.
            let outer = std::mem::replace(&mut self.runctl.launching, true);
            let mut took = false;
            for id in ids {
                let done = self.poll_one(id);
                if done {
                    took = true;
                    self.pending.remove(&id);
                    self.streams.remove(&id);
                    self.runctl.heard.remove(&id);
                    // A node that will try again has not answered: its judge keeps waiting.
                    if !self.runctl.retry.contains_key(&id) {
                        self.settle_judge_waits(id);
                    }
                }
            }
            self.runctl.launching = outer;
            if !outer && std::mem::take(&mut self.runctl.relaunch) {
                self.launch_ready(None);
            }
            if outer
                || !took
                || !self.batch.is_active()
                || frame_start.elapsed() >= INSTANT_STEPS_PER_FRAME
            {
                break;
            }
        }
        // A retry fired above may have queued a discount node.
        self.flush_batches();
        self.take_batch_log();
        // Finishes so the batch never stalls when a tool job finishes last.
        self.finish_batch_if_idle();
        self.poll_mcp();
        // Also polls the connection test job.
        if let Some(job) = self.test_job.take() {
            match job.rx.try_recv() {
                Ok(JobResult::Text(_) | JobResult::Llm { .. } | JobResult::Priced { .. }) => {
                    self.test_status = t(lang, "연결 성공: 모델이 응답했습니다.").to_string();
                }
                Ok(JobResult::Error(e)) => {
                    self.test_status = t(lang, "연결 실패: {e}").replace("{e}", &e.display(lang));
                }
                Err(mpsc::TryRecvError::Empty) => {
                    if job.started.elapsed() > job.timeout {
                        self.test_status = t(lang, "연결 실패: 시간 초과").to_string();
                    } else {
                        self.test_job = Some(job);
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.test_status = t(lang, "연결 실패: 작업이 중단됨").to_string();
                }
            }
        }
        // Also polls the alarm delivery job.
        if self.alarm_job.is_none()
            && let Some(next) = self.alarm_queue.pop_front()
        {
            self.launch_alarm(next);
        }
        if let Some(job) = self.alarm_job.take() {
            match job.rx.try_recv() {
                Ok(
                    JobResult::Text(sent)
                    | JobResult::Llm { text: sent, .. }
                    | JobResult::Priced { text: sent, .. },
                ) => {
                    self.alarm_status =
                        t(lang, "알람 전송됨: {sent}").replace("{sent}", &translated(lang, &sent));
                }
                Ok(JobResult::Error(e)) => {
                    self.alarm_status = t(lang, "알람 실패: {e}").replace("{e}", &e.display(lang));
                }
                Err(mpsc::TryRecvError::Empty) => {
                    if job.started.elapsed() > job.timeout {
                        self.alarm_status = t(lang, "알람 실패: 시간 초과").to_string();
                    } else {
                        self.alarm_job = Some(job);
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.alarm_status = t(lang, "알람 실패: 작업이 중단됨").to_string();
                }
            }
        }
        self.poll_skill_job();
        self.poll_write_on();
        self.poll_live_ai();
        self.poll_assist();
        self.poll_widget();
        self.poll_mcp_skill_fetch();
        // Also polls the blueprint planning job.
        if let Some(job) = self.blueprint_job.take() {
            match job.rx.try_recv() {
                Ok(
                    JobResult::Text(text)
                    | JobResult::Llm { text, .. }
                    | JobResult::Priced { text, .. },
                ) if self.blueprint_batch.is_some() => {
                    if let Some(batch) = self.blueprint_batch.take() {
                        self.take_blueprint_part(batch, &text);
                    }
                }
                Ok(
                    JobResult::Text(text)
                    | JobResult::Llm { text, .. }
                    | JobResult::Priced { text, .. },
                ) => {
                    self.take_blueprint_answer(&text);
                }
                // A network error, a time out or a dropped job gets the same one retry as an
                // unusable answer (a long plan built in parts is not thrown away on one).
                Ok(JobResult::Error(e)) => self.blueprint_failed(e.display(lang)),
                Err(mpsc::TryRecvError::Empty) => {
                    if job.started.elapsed() > job.timeout {
                        self.blueprint_failed(t(lang, "시간 초과").to_string());
                    } else {
                        self.blueprint_job = Some(job);
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.blueprint_failed(t(lang, "작업이 중단됨").to_string());
                }
            }
        }
    }

    /// Sends one node run to the OpenTelemetry collector, when one is set.
    pub(crate) fn trace_node(
        &mut self,
        id: usize,
        model: Option<String>,
        usage: Option<crate::llm::Usage>,
        elapsed: impl Into<f64>,
        error: Option<String>,
    ) {
        let span_id = self.span_ids.remove(&id);
        if self.config.otel_endpoint.trim().is_empty() {
            return;
        }
        let Some(node) = self.nodes.iter().find(|n| n.id == id) else {
            return;
        };
        let (trace_id, span_id) = match span_id {
            Some((t, s)) => (t, s),
            None => (
                self.trace_id
                    .clone()
                    .unwrap_or_else(|| crate::otel::random_hex(16)),
                crate::otel::random_hex(8),
            ),
        };
        let span = crate::otel::NodeSpan {
            trace_id,
            span_id,
            parent: self.trace_root.as_ref().map(|(s, _)| s.clone()),
            agent: node.mode == NodeMode::Agent,
            node_id: id,
            title: node.title.clone(),
            mode: crate::blueprint::mode_name_of(node),
            model,
            provider: self.node_provider(node),
            usage,
            elapsed: Duration::from_secs_f64(elapsed.into().max(0.0)),
            error,
            skills: node
                .last_skills
                .iter()
                .map(|u| format!("{}@{}", u.name, u.hash))
                .collect(),
        };
        crate::otel::export(&self.config.otel_endpoint, &self.config.otel_headers, span);
    }

    /// Stashes one generation of output before overwriting and stamps the completion time.
    /// The usage of the stashed run goes with it: whatever replaces the output sets its own.
    pub(crate) fn stash_output(node: &mut PromptNode) {
        if node.output_edited && !node.output.is_empty() {
            node.kept_edit = Some(node.output.clone());
        }
        if !node.output.is_empty() {
            node.prev_output = Some(std::mem::take(&mut node.output));
        }
        node.output_edited = false;
        node.said = None;
        node.last_done = Some(crate::state::unix_now());
        node.last_usage = None;
        node.last_cost = None;
        node.branch_skipped = false;
        node.reused = false;
    }

    /// Polls one job. Returns true when finished.
    /// While its result is handled the job is still listed as pending (the caller removes
    /// it): `finishing` tells the scheduler not to count it as running, or the node it
    /// frees a slot for, or the one waiting for its answer, would not start.
    pub(crate) fn poll_one(&mut self, id: usize) -> bool {
        let before = self.runctl.finishing.replace(id);
        let done = self.poll_one_job(id);
        self.runctl.finishing = before;
        if done {
            self.settle_canvas(id);
        }
        done
    }

    /// The bill of node `id`'s sub-canvas has come: what the run has spent holds it now, and
    /// not its seat (`flow::Flow::settle`).
    fn settle_canvas(&self, id: usize) {
        if self.runctl.flow.unsettled(id) {
            self.runctl.flow.settle(id, self.batch_spent_now());
        }
    }

    /// The model node `id` is being asked with now.
    pub(crate) fn model_sent(&self, id: usize) -> String {
        let node = self.nodes.iter().find(|n| n.id == id);
        node.map(|n| self.node_model(n)).unwrap_or_default()
    }

    /// Listens on for what a stopped job cost: the request was sent, so it is billed. Its
    /// answer is let go. Dropped with the job, a stopped picture at $0.24 was nowhere in the
    /// costs (12-23, m2). `half`: a node of a discount batch, billed at half the price.
    ///
    /// The bill belongs to the run going now, when the node is part of it (`cancel_all` has
    /// closed its record a moment before, with the batch still there). It went to whatever
    /// run had ended last: a card of that run, run again by itself and stopped, put
    /// "stopped" in place of the answer its record held (12-24, A1).
    pub(crate) fn keep_bill(&mut self, id: usize, mut job: PendingJob, model: String, half: bool) {
        if !job.is_nodes_run() {
            return;
        }
        let left = job.timeout.saturating_sub(job.started.elapsed());
        let run = self.run_of(id);
        // Dropping the job (at the end of this) tells its thread to stop.
        let rx = std::mem::replace(&mut job.rx, mpsc::channel().1);
        self.listen_for_bill(id, rx, left, model, half, run);
    }

    /// The run node `id` is part of right now.
    fn run_of(&self, id: usize) -> Option<String> {
        if !self.batch.queue().contains(&id) {
            return None;
        }
        self.runctl
            .record
            .as_ref()
            .or(self
                .runctl
                .finished
                .as_ref()
                .filter(|r| Some(&r.id) == self.runctl.last_run_id.as_ref()))
            .filter(|r| r.queue.contains(&id))
            .map(|r| r.id.clone())
    }

    /// Waits up to `left` for what the job behind `rx` says it cost (see `keep_bill`).
    fn listen_for_bill(
        &mut self,
        id: usize,
        rx: mpsc::Receiver<JobResult>,
        left: Duration,
        model: String,
        half: bool,
        run: Option<String>,
    ) {
        let said = self
            .nodes
            .iter()
            .find(|n| n.id == id)
            .map(|n| n.output.clone());
        // The card is gone (deleted, undone while it ran) and no run paid for it.
        if said.is_none() && run.is_none() {
            return;
        }
        // A discount batch answers all its nodes when it ends, hours later.
        let most = if half {
            BATCH_WAIT
        } else {
            Duration::from_secs(NODE_TIMEOUT_MAX)
        };
        self.runctl.stops += 1;
        self.runctl.last_stop.insert(id, self.runctl.stops);
        self.runctl.bills.push(crate::runctl::LateBill {
            node: id,
            rx,
            model,
            half,
            run,
            said,
            stop: self.runctl.stops,
            until: Instant::now() + left.min(most),
        });
    }

    /// Takes the bills of stopped jobs that came in.
    fn take_late_bills(&mut self) {
        let mut waiting = std::mem::take(&mut self.runctl.bills);
        let mut came: Vec<usize> = Vec::new();
        waiting.retain(|bill| {
            let result = match bill.rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return Instant::now() < bill.until,
                Err(mpsc::TryRecvError::Disconnected) => return false,
            };
            came.push(bill.node);
            let part = |cost: Option<f64>| match bill.half {
                true => cost.map(|c| c * BATCH_PRICE),
                false => cost,
            };
            let priced = |u: crate::llm::Usage, model: &str| {
                (u, part(crate::pricing::cost(model, &u, chrono::Utc::now())))
            };
            let paid = match result {
                JobResult::Text(_) => None,
                JobResult::Llm { usage, model, .. } => usage.map(|u| priced(u, &model)),
                JobResult::Priced { usage, cost, .. } => usage.map(|u| (u, part(cost))),
                JobResult::Error(JobError::SpentPriced(_, u, cost)) => Some((u, part(cost))),
                JobResult::Error(e) => e.billed().map(|u| priced(u, &bill.model)),
            };
            if let Some((used, cost)) = paid {
                self.add_late_bill(bill, used, cost);
            }
            false
        });
        if waiting.is_empty() {
            self.runctl.last_stop.clear();
        }
        self.runctl.bills = waiting;
        for id in came {
            self.settle_canvas(id);
        }
    }

    fn add_late_bill(
        &mut self,
        bill: &crate::runctl::LateBill,
        used: crate::llm::Usage,
        cost: Option<f64>,
    ) {
        let busy =
            self.pending.contains_key(&bill.node) || self.runctl.retry.contains_key(&bill.node);
        // It runs again already, by itself: paid for by the try that ends it, as an earlier
        // try of a retried node is. In a batch the run's own sum takes it (below).
        if busy && bill.run.is_none() {
            let earlier = self.runctl.carried.remove(&bill.node);
            if let Some(all) = crate::runctl::add_spend(earlier, Some((used, cost))) {
                self.runctl.carried.insert(bill.node, all);
            }
            return;
        }
        // Every stopped card says the same words: this bill is of the stop the card shows
        // only when no later one came. A second stop took the first one's bill as its own.
        let latest = self.runctl.last_stop.get(&bill.node) == Some(&bill.stop);
        let card = self.nodes.iter_mut().find(|n| {
            n.id == bill.node && latest && !busy && bill.said.as_ref() == Some(&n.output)
        });
        let entry = match card {
            Some(node) => {
                node.last_usage
                    .get_or_insert_with(Default::default)
                    .add(&used);
                if let Some(c) = cost {
                    *node.last_cost.get_or_insert(0.0) += c;
                }
                Some(crate::runctl::RunNode::of(node, 0))
            }
            None => None,
        };
        self.mark_dirty();
        let is_its = |r: &crate::runctl::RunRecord| Some(&r.id) == bill.run.as_ref();
        let tokens = crate::runctl::usage_tokens(&used);
        if let Some(rec) = self.runctl.record.as_mut().filter(|r| is_its(r)) {
            match entry {
                Some(e) => rec.bill(e, &used, cost),
                // The card went on to something else: the run spent it all the same.
                None => {
                    self.runctl.extra_usd += cost.unwrap_or(0.0);
                    self.runctl.extra_tokens += tokens;
                }
            }
            self.save_run_record_soon();
        } else if let Some(rec) = self.runctl.finished.as_mut().filter(|r| is_its(r)) {
            match entry {
                Some(e) => rec.bill(e, &used, cost),
                None => {
                    rec.extra.0 += cost.unwrap_or(0.0);
                    rec.extra.1 += tokens;
                }
            }
            if self.config.keep_runs > 0
                && let Some(dir) = crate::runctl::runs_dir()
                && let Ok(json) = serde_json::to_string(rec)
            {
                let path = crate::runctl::record_path(&dir, &rec.id);
                self.runctl.write(path, json);
            }
        } else if let Some(run) = &bill.run
            && self.config.keep_runs > 0
            && let Some(dir) = crate::runctl::runs_dir()
        {
            // Another run has ended since: its record is in its file only.
            let path = crate::runctl::record_path(&dir, run);
            if let Some(mut rec) = crate::runctl::load_record(&path) {
                match entry {
                    Some(e) => rec.bill(e, &used, cost),
                    None => {
                        rec.extra.0 += cost.unwrap_or(0.0);
                        rec.extra.1 += tokens;
                    }
                }
                if let Ok(json) = serde_json::to_string(&rec) {
                    self.runctl.write(path, json);
                }
            }
        }
    }

    /// Whether a job is running (listed and not the one being finished now).
    pub(crate) fn job_running(&self, id: usize) -> bool {
        self.pending.contains_key(&id) && self.runctl.finishing != Some(id)
    }

    fn poll_one_job(&mut self, id: usize) -> bool {
        let lang = self.config.lang;
        // Fast path: this runs every frame, so it only borrows without cloning.
        // Clones kind only when actual handling (completion/timeout) is needed.
        let (timed_out, elapsed, result) = match self.pending.get(&id) {
            None => return true,
            Some(job) => {
                let span = job.started.elapsed();
                let heard = self.runctl.heard.get(&id);
                let late = || crate::retry::out_of_time(job.started, job.timeout, heard);
                // Receives before judging the timeout: a result that lands in the same frame
                // as the deadline is kept instead of being reported as a timeout.
                match job.rx.try_recv() {
                    Ok(r) => (false, span.as_secs_f32(), Some(r)),
                    Err(mpsc::TryRecvError::Empty) if !late() => return false,
                    Err(mpsc::TryRecvError::Empty) => (true, span.as_secs_f32(), None),
                    Err(mpsc::TryRecvError::Disconnected) => (
                        false,
                        span.as_secs_f32(),
                        Some(JobResult::Error(JobError::Other(
                            t(lang, "작업 중단됨").to_string(),
                        ))),
                    ),
                }
            }
        };
        // Actual handling starts here: drops the borrow and clones only kind.
        let Some(kind) = self.pending.get(&id).map(|job| job.kind.clone()) else {
            return true;
        };
        if timed_out {
            // Its thread is told to stop, and may still say what it had spent (a map's
            // finished items): listened for as a stopped job's is.
            let model = self.model_sent(id);
            let run = self.run_of(id);
            let late = self
                .pending
                .get_mut(&id)
                .filter(|job| job.is_nodes_run())
                .map(|job| {
                    if let Some(flag) = &job.cancel {
                        flag.store(true, Ordering::Relaxed);
                    }
                    let rx = std::mem::replace(&mut job.rx, mpsc::channel().1);
                    (rx, job.timeout)
                });
            // A discount node that timed out is not a discount node any more: its next
            // normal run was priced at half and skipped the run limits.
            let half = self.runctl.batched.remove(&id);
            self.time_out_job(id, kind, elapsed);
            if let Some((rx, timeout)) = late {
                self.listen_for_bill(id, rx, timeout, model, half, run);
            }
            return true;
        }
        // A timeout already returned true above, so a result must exist here.
        let Some(result) = result else {
            return true;
        };
        self.take_job_result(id, kind, result, elapsed)
    }

    /// The job of node `id` ran out of time: tried again, or the card says so.
    fn time_out_job(&mut self, id: usize, kind: JobKind, elapsed: f32) {
        let lang = self.config.lang;
        {
            if matches!(
                kind,
                JobKind::Generate | JobKind::Media { .. } | JobKind::Exec
            ) && self.schedule_retry(id, &JobError::Timeout)
            {
                return;
            }
            self.judge_rounds.remove(&id);
            self.judge_candidates.remove(&id);
            self.end_attempts(id, false);
            if matches!(
                kind,
                JobKind::Generate | JobKind::Media { .. } | JobKind::Exec
            ) {
                self.trace_node(
                    id,
                    None,
                    None,
                    elapsed,
                    Some(JobError::Timeout.display(lang)),
                );
            }
            match kind {
                JobKind::Generate | JobKind::Media { .. } | JobKind::Exec => {
                    if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
                        Self::stash_output(node);
                        node.output =
                            t(lang, "[오류] {e}").replace("{e}", &JobError::Timeout.display(lang));
                        node.last_secs = Some(elapsed);
                    }
                    self.settle_carried(id);
                }
                JobKind::Tool { .. } => {
                    // A manual tool call is not a batch step: like its normal result, it must not advance the batch.
                    self.status = JobError::Timeout.display(lang);
                    return;
                }
                JobKind::ConnTest | JobKind::Blueprint => {}
            }
            self.cascade_advance(id, false);
        }
    }

    /// The job of node `id` answered: its text, bill and error go to the card, and the batch
    /// moves on. Returns true when the job is over.
    fn take_job_result(
        &mut self,
        id: usize,
        kind: JobKind,
        result: JobResult,
        elapsed: f32,
    ) -> bool {
        let lang = self.config.lang;
        let searched = self.runctl.searched.remove(&id);
        let searched = searched.is_some_and(|s| s.load(Ordering::Relaxed));
        // A model answer is handled as text; its usage is priced and kept on the node (a
        // discount batch at half the price).
        let half = self.runctl.batched.remove(&id);
        let result = match result {
            JobResult::Llm { text, usage, model } if text.ends_with(crate::llm::GEMINI_CUT) => {
                let kept = text.trim_end_matches(crate::llm::GEMINI_CUT).trim_end();
                JobResult::Llm {
                    text: format!("{kept}\n\n{}", t(lang, crate::llm::GEMINI_CUT)),
                    usage,
                    model,
                }
            }
            other => other,
        };
        let (result, metered, llm_model) = match result {
            JobResult::Llm { text, usage, model } => (
                JobResult::Text(text),
                usage.map(|u| {
                    let cost = crate::pricing::cost(&model, &u, chrono::Utc::now())
                        .map(|c| if half { c * BATCH_PRICE } else { c });
                    (u, cost)
                }),
                Some(model),
            ),
            JobResult::Priced {
                text,
                usage,
                model,
                cost,
            } => (
                JobResult::Text(text),
                usage.map(|u| (u, cost.map(|c| if half { c * BATCH_PRICE } else { c }))),
                Some(model),
            ),
            // Priced call by call already (a sub-canvas's calls to several models).
            JobResult::Error(JobError::SpentPriced(inner, u, cost)) => {
                let model = self
                    .nodes
                    .iter()
                    .find(|n| n.id == id)
                    .map(|n| self.node_model(n))
                    .unwrap_or_default();
                (JobResult::Error(*inner), Some((u, cost)), Some(model))
            }
            // No answer, but calls were billed: priced and kept like an answer's, and the
            // error goes on as itself.
            JobResult::Error(e) if e.billed().is_some() => {
                let u = e.billed().unwrap_or_default();
                let model = self
                    .nodes
                    .iter()
                    .find(|n| n.id == id)
                    .map(|n| self.node_model(n))
                    .unwrap_or_default();
                let cost = crate::pricing::cost(&model, &u, chrono::Utc::now())
                    .map(|c| if half { c * BATCH_PRICE } else { c });
                let e = match e {
                    JobError::Spent(inner, _) => *inner,
                    other => other,
                };
                (JobResult::Error(e), Some((u, cost)), Some(model))
            }
            other => (other, None, None),
        };
        if matches!(
            kind,
            JobKind::Generate | JobKind::Exec | JobKind::Media { .. }
        ) {
            // The trace goes to a collector: hidden as the card's error is.
            let error = match &result {
                // "Prompts and answers are not sent": a failed script's error is its output.
                JobResult::Error(e) if !self.config.otel_content => Some(e.kind_word(lang)),
                JobResult::Error(e) => Some(crate::exec::mask_secrets(
                    &e.display(lang),
                    &self.known_secrets(),
                )),
                _ => None,
            };
            self.trace_node(id, llm_model, metered.map(|(u, _)| u), elapsed, error);
        }
        // Earlier tries of this run are paid for as well.
        let metered = crate::runctl::add_spend(self.runctl.carried.remove(&id), metered);
        match (kind, result) {
            (JobKind::Generate | JobKind::Exec, JobResult::Text(text)) => {
                self.end_attempts(id, true);
                let vars = self.active_vars();
                // A map's failed items and a sub-canvas's inner errors are in its text:
                // hidden as a node's own error is.
                let inner_errors = self
                    .nodes
                    .iter()
                    .find(|n| n.id == id)
                    .is_some_and(|n| matches!(n.mode, NodeMode::Map | NodeMode::SubCanvas));
                let text = if inner_errors {
                    crate::exec::mask_secrets(&text, &self.known_secrets())
                } else {
                    text
                };
                if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
                    Self::take_branch(node, &vars, &text);
                    // A map with a failed item is not an answer to reuse: with its
                    // fingerprint kept, "reuse unchanged" kept the error text for good.
                    if node.mode == NodeMode::Map && crate::exec::map_has_failed_item(&text) {
                        node.last_fingerprint = None;
                    }
                    // Pages of the web are outside text, and tomorrow's answer is another.
                    if node.mode.calls_provider() {
                        node.outside_output = searched;
                    }
                    if searched {
                        node.last_fingerprint = None;
                    }
                    Self::stash_output(node);
                    // A number or JSON asked for alone goes on alone: what came with it is
                    // kept beside it.
                    let cut = metered.is_some_and(|(u, _)| u.cut > 0);
                    node.output = match crate::shape::kept(node, &text, cut) {
                        Some(alone) => {
                            node.said = Some(text);
                            alone
                        }
                        None => text,
                    };
                    node.record_run();
                    node.last_secs = Some(elapsed);
                    node.last_usage = metered.map(|(u, _)| u);
                    node.last_cost = metered.and_then(|(_, c)| c);
                    self.status = t(lang, "노드 '{}' 실행 완료.").replace("{}", &node.title);
                    self.mark_dirty();
                }
                if !self.judge_retry(id) {
                    let goes_on = self.say_what_is_off(id);
                    self.cascade_advance(id, goes_on);
                }
            }
            (JobKind::Media { media }, JobResult::Text(path)) => {
                self.end_attempts(id, true);
                if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
                    Self::stash_output(node);
                    match media {
                        MediaKind::Image => {
                            node.image_path = Some(path.clone());
                            node.output =
                                t(lang, "[이미지 저장됨] {path}").replace("{path}", &path);
                        }
                        MediaKind::Audio => {
                            node.audio_path = Some(path.clone());
                            node.output =
                                t(lang, "[오디오 저장됨] {path}").replace("{path}", &path);
                        }
                    }
                    node.record_run();
                    node.last_secs = Some(elapsed);
                    node.last_usage = metered.map(|(u, _)| u);
                    node.last_cost = metered.and_then(|(_, c)| c);
                    self.status = t(lang, "노드 '{}' 실행 완료.").replace("{}", &node.title);
                    self.mark_dirty();
                }
                self.cascade_advance(id, true);
            }
            (JobKind::Generate | JobKind::Media { .. } | JobKind::Exec, JobResult::Error(e)) => {
                if self.schedule_retry(id, &e) || self.schedule_fallback(id, &e) {
                    if let Some(spent) = metered {
                        self.runctl.carried.insert(id, spent);
                    }
                    return true;
                }
                let tries = self.runctl.attempts.get(&id).copied().unwrap_or(0);
                self.end_attempts(id, false);
                // A judge that failed does not keep counting tries for the next run.
                self.judge_rounds.remove(&id);
                self.judge_candidates.remove(&id);
                let retry_hint = if e.is_retryable() {
                    t(lang, " 다시 실행해 보세요.").to_string()
                } else {
                    String::new()
                };
                let after = if tries > 0 {
                    t(lang, " (자동 재시도 {n}회 뒤)").replace("{n}", &tries.to_string())
                } else {
                    String::new()
                };
                // An error can quote what the server or a proxy echoed back, a key among
                // it: the card, its records and the alarm keep it.
                let secrets = self.known_secrets();
                let shown = crate::exec::mask_secrets(&e.display(lang), &secrets);
                if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
                    Self::stash_output(node);
                    node.output = if matches!(e, JobError::Rejected) {
                        t(lang, "[거절됨] {e}").replace("{e}", &shown)
                    } else {
                        t(lang, "[오류] {e}{hint}")
                            .replace("{e}", &shown)
                            .replace("{hint}", &format!("{after}{retry_hint}"))
                    };
                    node.last_secs = Some(elapsed);
                    if let Some((u, cost)) = metered {
                        node.last_usage = Some(u);
                        node.last_cost = cost;
                    }
                    self.status = t(lang, "노드 '{}' 실행 실패.").replace("{}", &node.title);
                    self.mark_dirty();
                }
                self.cascade_advance(id, false);
            }
            (JobKind::Tool { server, tool }, JobResult::Text(text)) => {
                if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
                    node.context
                        .push(ContextBlock::new(format!("mcp:{server}/{tool}"), text));
                    self.status = t(lang, "도구 '{tool}' 결과를 컨텍스트에 추가했습니다.")
                        .replace("{tool}", &tool);
                    self.mark_dirty();
                }
            }
            (JobKind::Tool { tool, .. }, JobResult::Error(e)) => {
                self.status = t(lang, "도구 '{tool}' 호출 실패: {e}")
                    .replace("{tool}", &tool)
                    .replace("{e}", &e.display(lang));
            }
            (JobKind::ConnTest | JobKind::Blueprint, _) => {}
            // Model answers were turned into text above.
            (_, JobResult::Llm { .. } | JobResult::Priced { .. }) => {}
        }
        true
    }

    // ── Canvas MCP server ───────────────────────────────────

    /// Starts, restarts or stops the canvas server to match the settings, then answers
    /// the tool calls that came in.
    pub(crate) fn serve_canvas(&mut self, ctx: &eframe::egui::Context) {
        let want = self.config.mcp_serve;
        let port = self.config.mcp_serve_port;
        let stale = self
            .canvas_server
            .as_ref()
            .is_some_and(|s| port != 0 && s.port != port);
        if !want || stale {
            self.canvas_server = None;
        }
        if want && self.canvas_server.is_none() && self.canvas_server_error.is_empty() {
            if self.config.mcp_serve_token.is_empty() {
                self.config.mcp_serve_token = crate::mcpserve::new_token();
                self.mark_dirty();
            }
            let wake_ctx = ctx.clone();
            match crate::mcpserve::start(port, self.config.mcp_serve_token.clone(), move || {
                wake_ctx.request_repaint()
            }) {
                Ok(server) => self.canvas_server = Some(server),
                Err(e) => self.canvas_server_error = e,
            }
        }
        if !want {
            self.canvas_server_error.clear();
        }
        self.pump_canvas_calls();
    }

    /// Answers the queued canvas tool calls.
    pub(crate) fn pump_canvas_calls(&mut self) {
        let Some(server) = &self.canvas_server else {
            return;
        };
        let calls: Vec<crate::mcpserve::CanvasCall> = server.calls.try_iter().collect();
        for call in calls {
            let out = self.canvas_tool(&call.tool, &call.args);
            let _ = call.reply.send(out);
        }
    }

    pub(crate) fn canvas_tool(
        &mut self,
        tool: &str,
        args: &serde_json::Value,
    ) -> Result<String, String> {
        let status = |app: &App, n: &PromptNode| {
            if app.pending.contains_key(&n.id) {
                "running"
            } else if n.output.is_empty() {
                "empty"
            } else if crate::node::is_error_output(&n.output) {
                "error"
            } else {
                "done"
            }
        };
        let node_id = || {
            args.get("id")
                .and_then(serde_json::Value::as_u64)
                .map(|id| id as usize)
                .ok_or_else(|| "argument 'id' (integer) is required".to_string())
        };
        match tool {
            "canvas_list_nodes" => {
                let list: Vec<serde_json::Value> = self
                    .nodes
                    .iter()
                    .map(|n| {
                        serde_json::json!({
                            "id": n.id,
                            "title": n.title,
                            "mode": crate::blueprint::mode_name_of(n),
                            "enabled": n.enabled,
                            "status": status(self, n),
                        })
                    })
                    .collect();
                serde_json::to_string_pretty(&list).map_err(|e| e.to_string())
            }
            "canvas_get_output" => {
                let id = node_id()?;
                let n = self
                    .nodes
                    .iter()
                    .find(|n| n.id == id)
                    .ok_or_else(|| format!("no node with id {id}"))?;
                serde_json::to_string_pretty(&serde_json::json!({
                    "id": n.id,
                    "title": n.title,
                    "prompt": n.prompt,
                    "status": status(self, n),
                    "output": n.output,
                }))
                .map_err(|e| e.to_string())
            }
            "canvas_run_node" => {
                let id = node_id()?;
                if !self.nodes.iter().any(|n| n.id == id) {
                    return Err(format!("no node with id {id}"));
                }
                if self.pending.contains_key(&id) {
                    return Err(format!("node {id} is already running"));
                }
                if args.get("downstream").and_then(serde_json::Value::as_bool) == Some(true) {
                    return self.mcp_start_run(args, Some(id));
                }
                self.spawn_generate(id);
                if self.pending.contains_key(&id) {
                    Ok(format!(
                        "node {id} started; read it with canvas_get_output when its status is done"
                    ))
                } else {
                    Err(self.status.clone())
                }
            }
            "canvas_run" => {
                let from = args
                    .get("from")
                    .and_then(serde_json::Value::as_u64)
                    .map(|id| id as usize);
                if let Some(id) = from
                    && !self.nodes.iter().any(|n| n.id == id)
                {
                    return Err(format!("no node with id {id}"));
                }
                self.mcp_start_run(args, from)
            }
            "canvas_get_run" => {
                let id = args
                    .get("run_id")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
                    .or_else(|| self.runctl.last_run_id.clone())
                    .ok_or_else(|| "no run yet: start one with canvas_run".to_string())?;
                let asks = self.mcp_ask_list(&id);
                let mut report = self.run_report(&id)?;
                if !asks.is_empty() {
                    report["asks"] = asks.into();
                }
                serde_json::to_string_pretty(&report).map_err(|e| e.to_string())
            }
            // Reached from a waiting canvas_run whose caller answered an approval.
            "approval/answer" => self.mcp_answer_approval(args),
            "skills/list" | "skills/get" | "resources/list" | "resources/read" => {
                self.ensure_skills();
                self.serve_skill_method(tool, args)
            }
            other => Err(format!("unknown tool: {other}")),
        }
    }

    /// Approval nodes of the running batch `run_id` its MCP caller may answer, each with a
    /// one-time code the answer must bring back. Only plain approval nodes, and only when
    /// the settings allow it: a node held for outside text or a system output is answered
    /// in this app.
    fn mcp_ask_list(&mut self, run_id: &str) -> Vec<serde_json::Value> {
        if !self.config.mcp_approvals {
            self.mcp_asks.clear();
            return Vec::new();
        }
        let approvals = &self.approvals;
        self.mcp_asks.retain(|id, _| approvals.contains_key(id));
        if self.runctl.record.as_ref().is_none_or(|r| r.id != run_id) {
            return Vec::new();
        }
        let mut ids: Vec<usize> = self
            .approvals
            .iter()
            .filter(|(id, (_, _, target))| {
                target.is_empty()
                    && !self.runctl.held.contains_key(id)
                    && self
                        .nodes
                        .iter()
                        .any(|n| n.id == **id && n.mode == NodeMode::Approve)
            })
            .map(|(id, _)| *id)
            .collect();
        ids.sort_unstable();
        let mut asks = Vec::new();
        for id in ids {
            let Some(node) = self.nodes.iter().find(|n| n.id == id) else {
                continue;
            };
            let (title, note) = (node.title.clone(), node.prompt.clone());
            let text: String = self.approvals[&id].1.chars().take(2000).collect();
            let code = self
                .mcp_asks
                .entry(id)
                .or_insert_with(crate::mcpserve::new_token)
                .clone();
            asks.push(serde_json::json!({
                "node": id,
                "title": title,
                "note": note,
                "text": text,
                "code": code,
            }));
        }
        asks
    }

    /// An MCP caller's person answered an approval it was asked about.
    fn mcp_answer_approval(&mut self, args: &serde_json::Value) -> Result<String, String> {
        let lang = self.config.lang;
        if !self.config.mcp_approvals {
            return Err("answering approvals over MCP is off in the app's settings".to_string());
        }
        let (Some(node), Some(code), Some(approve)) = (
            args["node"].as_u64().map(|n| n as usize),
            args["code"].as_str(),
            args["approve"].as_bool(),
        ) else {
            return Err("'node', 'code' and 'approve' are required".to_string());
        };
        let asked = self
            .mcp_asks
            .get(&node)
            .is_some_and(|c| crate::mcpserve::same_token(c, code));
        if !asked || !self.approvals.contains_key(&node) || self.runctl.held.contains_key(&node) {
            return Err(
                "this approval is no longer waiting (answered in the app, or the run ended)"
                    .to_string(),
            );
        }
        let title = self
            .nodes
            .iter()
            .find(|n| n.id == node)
            .map(|n| n.title.clone())
            .unwrap_or_default();
        self.decide_approval(node, approve);
        self.status = if approve {
            t(lang, "노드 '{title}': MCP로 부른 쪽에서 승인했습니다")
        } else {
            t(lang, "노드 '{title}': MCP로 부른 쪽에서 거절했습니다")
        }
        .replace("{title}", &title);
        Ok(serde_json::json!({
            "node": node,
            "decision": if approve { "approved" } else { "rejected" },
        })
        .to_string())
    }

    /// Starts a batch for a canvas MCP call: the whole canvas, or `from` and the nodes after
    /// it, with the call's variable values for this run only.
    fn mcp_start_run(
        &mut self,
        args: &serde_json::Value,
        from: Option<usize>,
    ) -> Result<String, String> {
        let key = args["idempotency_key"].as_str().map(str::to_string);
        if let Some(k) = &key
            && let Some((_, run)) = self.hook_keys.iter().find(|(seen, _)| seen == k)
        {
            return Ok(serde_json::json!({"run_id": run, "status": "duplicate"}).to_string());
        }
        if self.batch.is_active() || self.suite_drive.is_some() {
            return Err(
                "a run is already going: read it with canvas_get_run and start again after it"
                    .to_string(),
            );
        }
        let mut over = Vec::new();
        if let Some(vars) = args.get("vars") {
            let map = vars
                .as_object()
                .ok_or_else(|| "'vars' must be an object of name: value".to_string())?;
            for (name, value) in map {
                if !crate::runctl::valid_var_name(name) {
                    return Err(format!("'{name}' is not a usable variable name"));
                }
                over.push(crate::store::RunVar {
                    name: name.clone(),
                    value: value
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| value.to_string()),
                });
            }
        }
        // A caller's values are never a suite row's, whatever a suite left behind.
        self.runctl.vars_from_suite = false;
        self.runctl.vars_override = (!over.is_empty()).then_some(over);
        let before = self.runctl.last_run_id.clone();
        self.runctl.called = true;
        match from {
            Some(id) => self.run_from(id),
            None => self.run_batch(),
        };
        self.runctl.called = false;
        let started = self
            .runctl
            .last_run_id
            .clone()
            .filter(|id| Some(id) != before.as_ref());
        if let (Some(k), Some(id)) = (key, started.clone()) {
            self.hook_keys.push_back((k, id));
            while self.hook_keys.len() > HOOK_KEYS {
                self.hook_keys.pop_front();
            }
        }
        match started {
            Some(id) => {
                let state = if self.batch.is_active() {
                    "running"
                } else {
                    "done"
                };
                Ok(serde_json::json!({"run_id": id, "status": state}).to_string())
            }
            None => {
                self.runctl.vars_override = None;
                self.runctl.vars_from_suite = false;
                // The caller got the reason; "run anyway" in the menu would run it without
                // the caller's values.
                self.runctl.blocked = None;
                Err(self.status.clone())
            }
        }
    }

    /// A run's state for `canvas_get_run`: the running batch live, an earlier one from its
    /// record.
    pub(crate) fn run_report(&self, id: &str) -> Result<serde_json::Value, String> {
        const OUT: usize = 4000;
        let cut = |s: &str| s.chars().take(OUT).collect::<String>();
        if let Some(rec) = self.runctl.record.as_ref().filter(|r| r.id == id) {
            let waiting = rec.queue.iter().any(|q| self.approvals.contains_key(q));
            let nodes: Vec<serde_json::Value> = rec
                .queue
                .iter()
                .filter_map(|q| self.nodes.iter().find(|n| n.id == *q))
                .map(|n| {
                    let finished = matches!(
                        &self.batch,
                        BatchState::Running { done, .. } if done.contains(&n.id)
                    );
                    let state = if self.approvals.contains_key(&n.id) {
                        "waiting_approval"
                    } else if self.pending.contains_key(&n.id) {
                        "running"
                    } else if self.runctl.retry.contains_key(&n.id) {
                        "retrying"
                    } else if !finished {
                        "waiting"
                    } else if n.branch_skipped {
                        "branch_skipped"
                    } else if crate::node::is_failed_output(&n.output) {
                        "failed"
                    } else if n.reused {
                        "reused"
                    } else {
                        "done"
                    };
                    serde_json::json!({"id": n.id, "title": n.title, "status": state, "output": cut(&n.output)})
                })
                .collect();
            // This run's own, as its record says once it ended: the limits also count what
            // the run it goes on from had spent, and the cost shrank at the end.
            let (cost, tokens) = self.batch_spent();
            let before = self.runctl.carried_spent;
            let (cost, tokens) = ((cost - before.0).max(0.0), tokens.saturating_sub(before.1));
            return Ok(serde_json::json!({
                "run_id": id,
                "status": if waiting { "waiting_approval" } else { "running" },
                "nodes": nodes,
                "cost_usd": cost,
                "tokens": tokens,
            }));
        }
        // Just ended: its last write may still be on its way to the disk.
        let kept = self
            .runctl
            .finished
            .as_ref()
            .filter(|r| r.id == id)
            .cloned();
        let dir = crate::runctl::runs_dir().ok_or("no folder for run records")?;
        let rec = kept
            .or_else(|| crate::runctl::load_record(&crate::runctl::record_path(&dir, id)))
            .ok_or_else(|| {
                if self.config.keep_runs == 0 {
                    "run records are off in settings, so only the running batch can be read"
                        .to_string()
                } else {
                    format!("no run with id {id}")
                }
            })?;
        let (cost, tokens) = rec.spent();
        let state = match rec.state {
            crate::runctl::RunState::Done => "done",
            crate::runctl::RunState::Cancelled => "cancelled",
            crate::runctl::RunState::Interrupted | crate::runctl::RunState::Running => {
                "interrupted"
            }
        };
        let nodes: Vec<serde_json::Value> = rec
            .nodes
            .iter()
            .map(|n| {
                serde_json::json!({
                    "id": n.id,
                    "title": n.title,
                    // Not chosen is not failed (12-23, r9).
                    "status": if n.skipped {
                        "branch_skipped"
                    } else if n.ok || (n.output.trim().is_empty() && !rec.failed.contains(&n.id)) {
                        // An empty answer is one: a branch node hands on what it was given.
                        "done"
                    } else {
                        "failed"
                    },
                    "reused": n.reused,
                    "output": cut(&n.output),
                })
            })
            .collect();
        Ok(serde_json::json!({
            "run_id": rec.id,
            "status": state,
            "nodes": nodes,
            "cost_usd": cost,
            "tokens": tokens,
        }))
    }

    // ── MCP ─────────────────────────────────────────────────

    pub(crate) fn mcp_timeout(&self) -> Duration {
        let _lang = self.config.lang;
        Duration::from_secs(30)
    }

    pub(crate) fn mcp_connect(&mut self, name: &str) {
        let lang = self.config.lang;
        if self.mcp_connecting.contains_key(name) || self.mcp.is_connected(name) {
            return;
        }
        let Some(cfg) = self.servers.iter().find(|s| s.name == name).cloned() else {
            return;
        };
        let timeout = self.mcp_timeout();
        let asker = self.asks.tx.clone();
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name(format!("mcp-connect-{name}"))
            .spawn(move || {
                let result = McpClient::connect(&cfg, timeout).map(|client| {
                    // Its questions reach the person through the app's window.
                    client.set_asker(asker);
                    let tools = client.list_tools(timeout);
                    // Skills are listed, not read: their files load only after approval.
                    let _ = client.load_skills(timeout);
                    let cancelled = client.cancel_left_tasks(timeout);
                    (Arc::new(client), tools, cancelled)
                });
                // A dropped receiver (server removed meanwhile) drops the client: server killed.
                let _ = tx.send(result);
            });
        match spawned {
            Ok(_) => {
                self.mcp_connecting.insert(name.to_string(), rx);
                self.mcp_errors.remove(name);
                self.mcp_status = t(lang, "MCP '{name}' 연결 중…").replace("{name}", name);
            }
            Err(e) => self.mcp_connect_failed(name, &McpError::Spawn(e.to_string())),
        }
    }

    /// Connects the servers the person had connected, at a start and after one ended: a
    /// scheduled run's agent went without its tools until somebody pressed the button. One
    /// that fails, or ends soon after, is tried again later and later (at most every five
    /// minutes).
    pub(crate) fn keep_connected(&mut self) {
        let now = Instant::now();
        let due: Vec<String> = self
            .servers_down()
            .into_iter()
            .filter(|n| self.mcp_again.get(n).is_none_or(|a| a.due <= now))
            .collect();
        for name in due {
            self.mcp_connect(&name);
        }
    }

    /// Servers that should be connected and are not (nor on their way).
    fn servers_down(&self) -> Vec<String> {
        self.config
            .mcp_auto
            .iter()
            .filter(|n| {
                self.servers.iter().any(|s| s.name == **n)
                    && !self.mcp.is_connected(n)
                    && !self.mcp_connecting.contains_key(*n)
            })
            .cloned()
            .collect()
    }

    /// How soon `keep_connected` has something to do.
    pub(crate) fn reconnect_in(&self) -> Option<Duration> {
        let now = Instant::now();
        self.servers_down()
            .iter()
            .map(|n| {
                self.mcp_again
                    .get(n)
                    .map_or(Duration::ZERO, |a| a.due.saturating_duration_since(now))
            })
            .min()
    }

    /// A server could not be connected, or ended: when it is tried next.
    fn reconnect_later(&mut self, name: &str) {
        let now = Instant::now();
        let again = self.mcp_again.entry(name.to_string()).or_insert(Reconnect {
            tries: 0,
            due: now,
            up: None,
        });
        if again.up.take().is_some_and(|at| at.elapsed() > SETTLED) {
            again.tries = 0;
        }
        let wait = Duration::from_secs(2u64.saturating_mul(4u64.saturating_pow(again.tries)));
        again.due = now + wait.min(Duration::from_secs(300));
        again.tries = (again.tries + 1).min(10);
    }

    /// A node that uses the servers' tools waits for those on their way; one that is down is
    /// tried once more first. True: it starts again in a moment.
    fn waits_for_tools(&mut self, id: usize) -> bool {
        if self.runctl.tool_waits.insert(id) {
            for name in self.servers_down() {
                self.mcp_connect(&name);
            }
        }
        if self.mcp_connecting.is_empty() {
            self.runctl.tool_waits.remove(&id);
            return false;
        }
        self.runctl.retry.insert(
            id,
            crate::runctl::RetryWait {
                due: Instant::now() + Duration::from_millis(200),
            },
        );
        self.status = self.mcp_status.clone();
        true
    }

    fn mcp_connect_failed(&mut self, name: &str, e: &McpError) {
        let lang = self.config.lang;
        self.reconnect_later(name);
        let msg = t(lang, "MCP '{name}' 연결 실패: {e}")
            .replace("{name}", name)
            .replace("{e}", &e.display(lang));
        self.mcp_status = msg.clone();
        self.mcp_errors.insert(name.to_string(), msg);
    }

    /// Lands finished connects and tool-list refreshes. Called every frame from `poll_jobs`.
    pub(crate) fn poll_mcp(&mut self) {
        let lang = self.config.lang;
        // A server that died (its output ended) is let go: it shows as disconnected and
        // connecting starts it again (it stayed "connected", refusing to reconnect).
        for name in self.mcp.drop_dead() {
            self.mcp_tools.retain(|t| t.server != name);
            self.mcp_skills
                .retain(|s| s.origin != crate::skills::Origin::Mcp(name.clone()));
            self.reconnect_later(&name);
            self.mcp_status = t(
                lang,
                "MCP '{name}' 서버가 끝나 연결을 끊었습니다. 다시 연결하세요.",
            )
            .replace("{name}", &name);
        }
        self.keep_connected();
        let names: Vec<String> = self.mcp_connecting.keys().cloned().collect();
        for name in names {
            let got = match self.mcp_connecting[&name].try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => continue,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Err(McpError::Io("연결 작업이 중단됨".to_string()))
                }
            };
            self.mcp_connecting.remove(&name);
            // Deleted while connecting: dropping the client here stops the server.
            if !self.servers.iter().any(|s| s.name == name) {
                continue;
            }
            match got {
                Ok((client, tools, cancelled)) => {
                    self.mcp_skills
                        .retain(|s| s.origin != crate::skills::Origin::Mcp(name.clone()));
                    self.mcp_skills.extend(
                        client
                            .skill_entries()
                            .iter()
                            .filter_map(|e| crate::skills::from_mcp_entry(&name, e)),
                    );
                    self.mcp.insert(name.clone(), client);
                    if !self.config.mcp_auto.contains(&name) {
                        self.config.mcp_auto.push(name.clone());
                        self.dirty = true;
                    }
                    if let Some(again) = self.mcp_again.get_mut(&name) {
                        again.up = Some(Instant::now());
                    }
                    self.read_approved_skills(&name);
                    self.mcp_errors.remove(&name);
                    self.mcp_tools.retain(|t| t.server != name);
                    match tools {
                        Ok(tools) => {
                            self.mcp_tools.extend(tools);
                            sort_tools(&mut self.mcp_tools);
                            self.mcp_status =
                                t(lang, "MCP '{name}' 연결됨.").replace("{name}", &name);
                            if cancelled > 0 {
                                self.mcp_status = format!(
                                    "{} {}",
                                    self.mcp_status,
                                    t(lang, "앱이 닫힐 때 남은 작업 {n}개를 취소했습니다.")
                                        .replace("{n}", &cancelled.to_string())
                                );
                            }
                        }
                        Err(e) => {
                            self.mcp_status = t(lang, "도구 목록 실패({name}): {e}")
                                .replace("{name}", &name)
                                .replace("{e}", &e.display(lang));
                        }
                    }
                }
                Err(e) => self.mcp_connect_failed(&name, &e),
            }
        }
        if let Some(rx) = &self.tools_job {
            let got = match rx.try_recv() {
                Ok(refresh) => Some(refresh),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => None,
            };
            self.tools_job = None;
            let Some((asked, tools, failures)) = got else {
                return;
            };
            // Replaces only the servers this refresh covered; one connected meanwhile keeps
            // the tools its own connect brought, and a disconnected one stays out.
            self.mcp_tools.retain(|t| !asked.contains(&t.server));
            let mcp = &self.mcp;
            self.mcp_tools
                .extend(tools.into_iter().filter(|t| mcp.is_connected(&t.server)));
            sort_tools(&mut self.mcp_tools);
            self.mcp_status = match failures.first() {
                Some((name, e)) => t(lang, "도구 목록 실패({name}): {e}")
                    .replace("{name}", name)
                    .replace("{e}", e),
                None => t(lang, "도구 목록을 새로 불러왔습니다.").to_string(),
            };
        }
    }

    /// Drops the tools of servers that are no longer connected (no I/O).
    pub(crate) fn prune_tools(&mut self) {
        let mcp = &self.mcp;
        self.mcp_tools.retain(|t| mcp.is_connected(&t.server));
        self.mcp_skills.retain(|s| match &s.origin {
            crate::skills::Origin::Mcp(server) => mcp.is_connected(server),
            _ => true,
        });
    }

    /// Re-fetches every connected server's tool list on a worker thread.
    pub(crate) fn refresh_tools(&mut self) {
        let lang = self.config.lang;
        self.prune_tools();
        if self.tools_job.is_some() {
            return;
        }
        let clients: Vec<(String, Arc<McpClient>)> = self
            .mcp
            .connected_names()
            .into_iter()
            .filter_map(|name| self.mcp.get(&name).map(|c| (name, c)))
            .collect();
        if clients.is_empty() {
            return;
        }
        let timeout = self.mcp_timeout();
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("mcp-tools".to_string())
            .spawn(move || {
                let mut asked = Vec::new();
                let mut all = Vec::new();
                let mut failures = Vec::new();
                for (name, client) in clients {
                    match client.list_tools(timeout) {
                        Ok(tools) => all.extend(tools),
                        Err(e) => failures.push((name.clone(), e.display(lang))),
                    }
                    asked.push(name);
                }
                let _ = tx.send((asked, all, failures));
            });
        if spawned.is_ok() {
            self.tools_job = Some(rx);
            self.mcp_status = t(lang, "도구 목록을 불러오는 중…").to_string();
        }
    }

    /// Starts a tool call and returns success (no per-language string branching).
    pub(crate) fn spawn_tool_call(
        &mut self,
        node_id: usize,
        server: String,
        tool: String,
        args: String,
    ) -> bool {
        let lang = self.config.lang;
        if self.pending.contains_key(&node_id) {
            self.status = t(lang, "이미 실행 중인 작업이 있습니다.").to_string();
            return false;
        }
        let parsed: serde_json::Value = match serde_json::from_str::<serde_json::Value>(&args) {
            Ok(v) if v.is_object() => v,
            _ => {
                self.status = t(lang, "도구 인자는 JSON 객체여야 합니다. 예: {}").to_string();
                return false;
            }
        };
        let Some(client) = self.mcp.get(&server) else {
            self.status =
                t(lang, "MCP '{server}'에 연결되어 있지 않습니다.").replace("{server}", &server);
            return false;
        };
        let timeout = self.mcp_timeout();
        let tool_for_thread = tool.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancel);
        let rx = spawn_job(format!("job-tool-{server}/{tool_for_thread}"), move || {
            let going = || !stop.load(Ordering::Relaxed);
            match client.call_tool_while(&tool_for_thread, parsed, timeout, &going) {
                Ok(text) => JobResult::Text(text),
                Err(e) => JobResult::Error(JobError::from(e)),
            }
        });
        self.pending.insert(
            node_id,
            PendingJob {
                rx,
                progress: None,
                started: Instant::now(),
                timeout,
                kind: JobKind::Tool { server, tool },
                cancel: Some(cancel),
            },
        );
        self.status = t(lang, "도구 호출 중…").to_string();
        true
    }

    pub(crate) fn spawn_conn_test(&mut self) {
        let lang = self.config.lang;
        if self.test_job.is_some() {
            return;
        }
        let client = self.build_client();
        let req = LlmRequest::new(
            "Reply with exactly: OK".to_string(),
            vec![],
            self.config.model.clone(),
        );
        let rx = spawn_job("job-conn-test".to_string(), move || {
            match client.generate(&req) {
                Ok(text) => JobResult::Text(text),
                Err(e) => JobResult::Error(JobError::from(e)),
            }
        });
        self.test_job = Some(PendingJob {
            rx,
            progress: None,
            started: Instant::now(),
            timeout: self.timeout(),
            kind: JobKind::ConnTest,
            cancel: None,
        });
        self.test_status = t(lang, "연결 테스트 중…").to_string();
    }

    /// What a plan may use here: the modes the current settings can run, and the cards of
    /// the canvas it is to join.
    pub(crate) fn plan_env(&self) -> crate::blueprint::PlanEnv {
        let mut unavailable = Vec::new();
        if self.servers.is_empty() {
            unavailable.push((NodeMode::Agent, "no MCP server is set up"));
        }
        if self.config.file_dir.trim().is_empty() {
            unavailable.push((NodeMode::FileRead, "no allowed folder is set"));
            unavailable.push((NodeMode::FileWrite, "no allowed folder is set"));
        }
        if !self.config.alarm.any_ready() {
            unavailable.push((NodeMode::Notify, "no alarm channel is set up"));
        }
        if self.config.knowledge.is_empty() {
            unavailable.push((NodeMode::Knowledge, "no knowledge base is set up"));
            unavailable.push((NodeMode::KnowledgeAnswer, "no knowledge base is set up"));
        }
        let existing = self.existing_nodes(|n| self.blueprint_joins.contains(&n.id));
        crate::blueprint::PlanEnv {
            unavailable,
            existing,
            bases: self
                .config
                .knowledge
                .iter()
                .map(|kb| kb.name.clone())
                .collect(),
        }
    }

    /// The canvas nodes `wanted` picks, as a plan may connect to them.
    pub(crate) fn existing_nodes(
        &self,
        wanted: impl Fn(&PromptNode) -> bool,
    ) -> Vec<crate::blueprint::ExistingNode> {
        self.nodes
            .iter()
            .filter(|n| wanted(n))
            .map(|n| crate::blueprint::ExistingNode {
                id: n.id,
                title: n.title.clone(),
                mode: n.told_mode(),
                gist: n
                    .prompt
                    .chars()
                    .take(100)
                    .collect::<String>()
                    .replace('\n', " "),
            })
            .collect()
    }

    /// `plan_env` for the assistant, which may connect to any node of the canvas.
    pub(crate) fn assist_env(&self) -> crate::blueprint::PlanEnv {
        crate::blueprint::PlanEnv {
            existing: self.existing_nodes(|_| true),
            ..self.plan_env()
        }
    }

    /// System instructions for a plan under `env`, plus the skills a node may attach
    /// (approved, plain instructions, meant for models).
    pub(crate) fn blueprint_system(
        &self,
        env: &crate::blueprint::PlanEnv,
        extra: &str,
    ) -> (String, Vec<String>) {
        let names: Vec<String> = self
            .all_skills()
            .filter(|s| s.offered_to_models() && self.skill_approved(s))
            .map(|s| s.name.clone())
            .collect();
        let mut system = crate::blueprint::plan_system_prompt_for(env);
        if !names.is_empty() {
            let listing: Vec<String> = self
                .all_skills()
                .filter(|s| names.contains(&s.name))
                .map(|s| {
                    format!(
                        "- {}: {}",
                        s.name,
                        s.description.chars().take(300).collect::<String>()
                    )
                })
                .collect();
            system.push_str(&format!(
                "\n- skills: a node may list up to 4 of these skills when its job matches (else []):\n{}",
                listing.join("\n")
            ));
        }
        system.push_str(extra);
        (system, names)
    }

    /// Why no planning request can start now (another one runs, Mock, ...), if so.
    fn blueprint_blocked(&self) -> Option<&'static str> {
        let lang = self.config.lang;
        if self.blueprint_job.is_some() {
            return Some(t(lang, "이미 생성 중입니다."));
        }
        if self.plan_ai().0 == Provider::Mock {
            return Some(t(
                lang,
                "데모(Mock)에서는 계획을 만들 수 없습니다. 실제 AI를 선택하세요.",
            ));
        }
        None
    }

    /// The AI and model a plan is made with: the assistant's, when it was asked for one.
    fn plan_ai(&self) -> (Provider, String) {
        let of_app = || (self.config.provider, self.config.model.clone());
        self.blueprint_ai.clone().unwrap_or_else(of_app)
    }

    /// Has the plan of many nodes `build` asks for made, in parts when it is long, by the AI
    /// the assistant talks to. It opens in the window of plans to be checked and added. The
    /// error says why it did not start.
    pub(crate) fn build_plan(
        &mut self,
        build: &crate::assist::Build,
        ai: (Provider, String),
    ) -> Result<(), String> {
        let lang = self.config.lang;
        // The one being made goes on with the AI it began with.
        if self.blueprint_job.is_some() {
            return Err(t(lang, "이미 생성 중입니다.").to_string());
        }
        self.blueprint_ai = Some(ai);
        self.blueprint_text = build.what.clone();
        self.blueprint_count = Some(build.count);
        self.blueprint_joins = build.joins.clone();
        self.blueprint_extra.clear();
        self.spawn_blueprint();
        if self.blueprint_job.is_none() {
            return Err(self.blueprint_status.clone());
        }
        self.blueprint_open = true;
        Ok(())
    }

    /// Sends a blueprint planning request to the background. The plan comes back as a
    /// preview to check before it goes on the canvas (a preview already open stays until
    /// the new plan arrives). Mock cannot plan.
    pub(crate) fn spawn_blueprint(&mut self) {
        let lang = self.config.lang;
        // Taken first: a plan that does not start must not leave it for the next one.
        let extra = std::mem::take(&mut self.blueprint_extra);
        self.blueprint_foreign = false;
        if let Some(why) = self.blueprint_blocked() {
            self.blueprint_status = why.to_string();
            return;
        }
        let desc = self.blueprint_text.trim().to_string();
        if desc.is_empty() {
            self.blueprint_status = t(lang, "프롬프트가 비어 있습니다").to_string();
            return;
        }
        let env = self.plan_env();
        let (system, skills) = self.blueprint_system(&env, &extra);
        match self.blueprint_count {
            // More than one response holds: ask for it in parts.
            Some(total) if total > crate::blueprint::BATCH_NODES => {
                self.blueprint_last = None;
                let mut batch = crate::blueprint::BlueprintBatch {
                    desc,
                    system,
                    skills,
                    env,
                    total,
                    title: String::new(),
                    done: Vec::new(),
                    warnings: Vec::new(),
                    want: 0,
                    retried: false,
                    last_error: None,
                };
                self.send_blueprint_part(&mut batch);
                self.blueprint_batch = Some(batch);
            }
            count => {
                self.blueprint_batch = None;
                let prompt = crate::blueprint::plan_request(&desc, count);
                let max_tokens = crate::blueprint::plan_max_tokens(count);
                self.send_blueprint_request(
                    prompt.clone(),
                    system.clone(),
                    &skills,
                    max_tokens,
                    &env,
                );
                self.blueprint_last = Some(crate::state::BlueprintRequest {
                    desc,
                    prompt,
                    system,
                    skills,
                    max_tokens,
                    env,
                    retried: false,
                });
                self.blueprint_status = t(lang, "계획을 만드는 중…").to_string();
            }
        }
    }

    /// Asks the model to change the previewed plan as the person describes. The plan goes
    /// out with the same instructions it was made under (skill rules included).
    pub(crate) fn spawn_blueprint_revise(&mut self) {
        let lang = self.config.lang;
        if let Some(why) = self.blueprint_blocked() {
            self.blueprint_status = why.to_string();
            return;
        }
        let feedback = self.blueprint_feedback.trim().to_string();
        if feedback.is_empty() {
            self.blueprint_status = t(lang, "고칠 내용을 입력하세요.").to_string();
            return;
        }
        let Some(preview) = &self.blueprint_preview else {
            return;
        };
        let plan = crate::blueprint::keep_only(&preview.plan, &preview.keep);
        let desc = preview.desc.clone();
        self.blueprint_foreign = preview.foreign;
        let (env, system, skills) = (
            preview.env.clone(),
            preview.system.clone(),
            preview.skills.clone(),
        );
        let prompt = crate::blueprint::revise_request(&desc, &plan, &feedback);
        let max_tokens = crate::blueprint::revise_max_tokens(plan.nodes.len());
        self.blueprint_batch = None;
        self.send_blueprint_request(prompt.clone(), system.clone(), &skills, max_tokens, &env);
        self.blueprint_last = Some(crate::state::BlueprintRequest {
            desc,
            prompt,
            system,
            skills,
            max_tokens,
            env,
            retried: false,
        });
        self.blueprint_feedback.clear();
        self.blueprint_status = t(lang, "계획을 고치는 중…").to_string();
    }

    /// Starts one planning request in the background.
    fn send_blueprint_request(
        &mut self,
        prompt: String,
        system: String,
        skills: &[String],
        max_tokens: u32,
        env: &crate::blueprint::PlanEnv,
    ) {
        let (provider, model) = self.plan_ai();
        let client = self.client_for(provider);
        let req = LlmRequest::new(prompt, vec![], model)
            .with_options(Some(0.2), Some(max_tokens), system)
            .with_schema(crate::blueprint::plan_schema(skills, env));
        let rx = spawn_job("job-blueprint".to_string(), move || {
            match client.generate(&req) {
                Ok(text) => JobResult::Text(text),
                Err(e) => JobResult::Error(JobError::from(e)),
            }
        });
        self.blueprint_job = Some(PendingJob {
            rx,
            progress: None,
            started: Instant::now(),
            timeout: self.timeout(),
            kind: JobKind::Blueprint,
            cancel: None,
        });
    }

    /// Asks for the next part of a plan built in parts (again, with the reason and more
    /// room, after an answer that could not be used).
    fn send_blueprint_part(&mut self, batch: &mut crate::blueprint::BlueprintBatch) {
        let lang = self.config.lang;
        let retry = batch.last_error.take();
        let (text, want) = crate::blueprint::batch_request(
            &batch.desc,
            batch.total,
            &batch.done,
            retry.as_deref(),
        );
        batch.want = want;
        let mut max_tokens = crate::blueprint::plan_max_tokens(Some(want));
        if retry.is_some() {
            max_tokens = crate::blueprint::retry_max_tokens(max_tokens);
        }
        let system = batch.system.clone();
        let skills = batch.skills.clone();
        let env = batch.env.clone();
        self.send_blueprint_request(text, system, &skills, max_tokens, &env);
        let making = t(lang, "계획을 만드는 중…");
        self.blueprint_status = format!("{making} {}/{}", batch.done.len(), batch.total);
    }

    /// Stops a planning request (and any parts still to come). Creates nothing.
    pub(crate) fn cancel_blueprint(&mut self) {
        let lang = self.config.lang;
        let job = self.blueprint_job.take();
        let batch = self.blueprint_batch.take();
        self.blueprint_last = None;
        if job.is_some() || batch.is_some() {
            self.blueprint_status = t(lang, "취소됨").to_string();
        }
    }

    /// A planning request that failed (network, server, time out, or an unusable answer):
    /// asked once more with the reason; a second failure ends it, creating nothing.
    pub(crate) fn blueprint_failed(&mut self, why: String) {
        let lang = self.config.lang;
        if let Some(mut batch) = self.blueprint_batch.take() {
            if !batch.retried {
                batch.retried = true;
                batch.last_error = Some(why);
                self.send_blueprint_part(&mut batch);
                self.blueprint_batch = Some(batch);
            } else if !batch.done.is_empty() {
                // The parts that came back were paid for: shown to check and add, with
                // where it stopped. A 500-node plan failing at part 49 threw away 480 nodes.
                let (done, total) = (batch.done.len(), batch.total);
                batch.warnings.insert(
                    0,
                    t(
                        lang,
                        "{done}/{total}개까지만 만들었습니다 (다음 묶음이 두 번 실패: {e}). 나머지는 더 만들어 달라고 다시 요청하세요.",
                    )
                    .replace("{done}", &done.to_string())
                    .replace("{total}", &total.to_string())
                    .replace("{e}", &translated(lang, &why)),
                );
                let (desc, env) = (batch.desc.clone(), batch.env.clone());
                let (system, skills) = (batch.system.clone(), batch.skills.clone());
                self.show_blueprint_preview(desc, batch.finish(), env, system, skills);
            } else {
                self.blueprint_status = t(lang, "계획을 만들지 못했습니다: {e}")
                    .replace("{e}", &translated(lang, &why));
            }
            return;
        }
        match self.blueprint_last.take() {
            Some(mut req) if !req.retried => {
                req.retried = true;
                let prompt = crate::blueprint::retry_request(&req.prompt, &why);
                let max_tokens = crate::blueprint::retry_max_tokens(req.max_tokens);
                self.send_blueprint_request(
                    prompt,
                    req.system.clone(),
                    &req.skills,
                    max_tokens,
                    &req.env,
                );
                self.blueprint_status = t(lang, "답을 읽지 못해 한 번 더 요청하는 중… ({e})")
                    .replace("{e}", &translated(lang, &why));
                self.blueprint_last = Some(req);
            }
            _ => {
                self.blueprint_status = t(lang, "계획을 만들지 못했습니다: {e}")
                    .replace("{e}", &translated(lang, &why));
            }
        }
    }

    /// A single request's answer: the plan goes to the preview, or an unusable answer is
    /// asked for once more, with the reason.
    pub(crate) fn take_blueprint_answer(&mut self, text: &str) {
        let Some(req) = self.blueprint_last.take() else {
            return;
        };
        match crate::blueprint::parse_plan_with(text, &req.env) {
            Ok(plan) => {
                self.show_blueprint_preview(req.desc, plan, req.env, req.system, req.skills);
                let foreign = std::mem::take(&mut self.blueprint_foreign);
                if let Some(preview) = &mut self.blueprint_preview {
                    preview.foreign = foreign;
                }
            }
            Err(e) => {
                self.blueprint_last = Some(req);
                self.blueprint_failed(e);
            }
        }
    }

    /// A finished part of a plan built in parts: keep its nodes, then ask for the next part
    /// or show the whole plan. A part that fails twice ends the build, creating nothing.
    pub(crate) fn take_blueprint_part(
        &mut self,
        mut batch: crate::blueprint::BlueprintBatch,
        text: &str,
    ) {
        let parsed = crate::blueprint::parse_batch(
            text,
            batch.done.len(),
            batch.want,
            &batch.env,
            &mut batch.warnings,
        );
        match parsed {
            Ok((title, part)) => {
                if batch.title.is_empty() {
                    batch.title = title;
                }
                batch.done.extend(part);
                batch.retried = false;
                if batch.done.len() >= batch.total {
                    let (desc, env) = (batch.desc.clone(), batch.env.clone());
                    let (system, skills) = (batch.system.clone(), batch.skills.clone());
                    self.show_blueprint_preview(desc, batch.finish(), env, system, skills);
                } else {
                    self.send_blueprint_part(&mut batch);
                    self.blueprint_batch = Some(batch);
                }
            }
            Err(e) => {
                self.blueprint_batch = Some(batch);
                self.blueprint_failed(e);
            }
        }
    }

    /// Shows a finished plan for checking before it goes on the canvas. `system` and
    /// `skills` are what it was planned under (a revision asks under the same).
    pub(crate) fn show_blueprint_preview(
        &mut self,
        desc: String,
        mut plan: crate::blueprint::BlueprintPlan,
        env: crate::blueprint::PlanEnv,
        system: String,
        skills: Vec<String>,
    ) {
        let lang = self.config.lang;
        crate::phrases::settle(&mut plan, lang);
        let (n, w) = (plan.nodes.len(), plan.warnings.len());
        self.blueprint_status = if w == 0 {
            t(
                lang,
                "{n}개 노드 계획을 만들었습니다. 확인한 뒤 캔버스에 추가하세요.",
            )
            .replace("{n}", &n.to_string())
        } else {
            t(
                lang,
                "{n}개 노드 계획을 만들었습니다 (확인할 점 {w}개). 확인한 뒤 캔버스에 추가하세요.",
            )
            .replace("{n}", &n.to_string())
            .replace("{w}", &w.to_string())
        };
        static PLANS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        self.blueprint_preview = Some(crate::state::BlueprintPreview {
            serial: PLANS.fetch_add(1, Ordering::Relaxed),
            desc,
            keep: vec![true; n],
            plan,
            env,
            system,
            skills,
            foreign: false,
        });
        self.blueprint_open = true;
    }

    /// Adds the previewed plan (the nodes kept) to the canvas, and runs it when asked.
    /// Not while a request runs: its answer would replace the preview with a second copy.
    pub(crate) fn add_blueprint_preview(&mut self) -> usize {
        let lang = self.config.lang;
        if self.blueprint_job.is_some() {
            return 0;
        }
        let Some(preview) = self.blueprint_preview.take() else {
            return 0;
        };
        let plan = crate::blueprint::keep_only(&preview.plan, &preview.keep);
        let (n, skipped) = self.apply_blueprint_counting(plan);
        // As cards pasted from elsewhere: Python in a plan somebody else wrote ran without
        // anyone being asked (12-27, A3).
        if n > 0 && preview.foreign {
            self.untrusted = true;
        }
        self.blueprint_status =
            t(lang, "{n}개 노드를 만들었습니다.").replace("{n}", &n.to_string());
        if skipped > 0 {
            self.blueprint_status.push(' ');
            self.blueprint_status.push_str(
                &t(lang, "순환이 생기는 캔버스 연결 {n}개는 건너뛰었습니다.")
                    .replace("{n}", &skipped.to_string()),
            );
        }
        self.status = self.blueprint_status.clone();
        if n > 0 && self.blueprint_run_after {
            self.run_selected();
        }
        n
    }

    /// `apply_blueprint_counting` without the count of skipped canvas links.
    #[cfg(test)]
    pub(crate) fn apply_blueprint(&mut self, plan: crate::blueprint::BlueprintPlan) -> usize {
        self.apply_blueprint_counting(plan).0
    }

    /// Lays a checked plan onto the canvas. Returns the nodes created and the canvas links
    /// skipped because they would close a loop.
    /// The cards follow the flow left to right, as one block placed where nothing sits:
    /// right of the canvas nodes it connects to, else at the view center. With grouping on,
    /// a frame named after the plan goes around them.
    pub(crate) fn apply_blueprint_counting(
        &mut self,
        plan: crate::blueprint::BlueprintPlan,
    ) -> (usize, usize) {
        if plan.nodes.is_empty() {
            return (0, 0);
        }
        self.push_undo();
        let (ids, links) = self.lay_plan(&plan, self.blueprint_group);
        (ids.len(), links.skipped)
    }

    /// `apply_blueprint_counting` as part of the caller's own undo step: the ids of the new
    /// nodes, and what became of their links to cards that were there. `group`: a frame
    /// goes around them.
    pub(crate) fn lay_plan(
        &mut self,
        plan: &crate::blueprint::BlueprintPlan,
        group: bool,
    ) -> (Vec<usize>, PlanLinks) {
        let lang = self.config.lang;
        if plan.nodes.is_empty() {
            return (Vec::new(), PlanLinks::default());
        }
        let zoom = self.zoom;
        let z = zoom.max(0.001);
        let layout = crate::blueprint::flow_layout(plan);
        let card = [crate::node::TILE_W, crate::node::TILE_H];
        let block = [
            layout.iter().map(|p| p[0]).fold(0.0, f32::max) + card[0],
            layout.iter().map(|p| p[1]).fold(0.0, f32::max) + card[1],
        ];
        let linked: Vec<[f32; 4]> = self
            .nodes
            .iter()
            .filter(|n| {
                plan.nodes
                    .iter()
                    .any(|s| s.existing_inputs.contains(&n.id) || s.feeds.contains(&n.id))
            })
            .map(|n| {
                let s = n.canvas_size(zoom);
                [n.pos[0], n.pos[1], n.pos[0] + s[0], n.pos[1] + s[1]]
            })
            .collect();
        let want = if linked.is_empty() {
            match self.central_rect {
                Some(r) => [
                    (r[0] + r[2]) / 2.0 / z - self.canvas[0] / z - 160.0,
                    (r[1] + r[3]) / 2.0 / z - self.canvas[1] / z - 200.0,
                ],
                None => [0.0, 0.0],
            }
        } else {
            [
                linked.iter().map(|r| r[2]).fold(f32::MIN, f32::max) + 80.0,
                linked.iter().map(|r| r[1]).fold(f32::MAX, f32::min),
            ]
        };
        let taken: Vec<[f32; 4]> = self
            .nodes
            .iter()
            .map(|n| {
                let s = n.canvas_size(zoom);
                [n.pos[0], n.pos[1], n.pos[0] + s[0], n.pos[1] + s[1]]
            })
            .collect();
        let origin = find_free_spot(want, block, &taken, 16.0);
        let mut ids = Vec::with_capacity(plan.nodes.len());
        let video_ai = self.video_ai();
        for (i, spec) in plan.nodes.iter().enumerate() {
            let id = self.next_id;
            self.next_id += 1;
            let pos = [origin[0] + layout[i][0], origin[1] + layout[i][1]];
            let mut node = PromptNode::new(id, spec.title.clone(), spec.prompt.clone(), true, pos);
            node.system = spec.system.clone();
            node.take_mode(spec.mode, lang);
            node.model = spec.model.clone();
            node.temperature = spec.temperature;
            node.max_tokens = spec.max_tokens;
            if let Some(pass) = spec.pass_score {
                node.pass_score = pass;
            }
            if let Some(tries) = spec.retries {
                // No more than the card's own box takes (12-27, B15).
                node.retries = tries.min(5);
            }
            // A planned canvas runs first with no memory: a read of nothing goes on.
            node.memory_optional = spec.mode == NodeMode::MemoryRead;
            node.knowledge = spec.knowledge.clone();
            node.memo = spec.memo.clone();
            if node.mode == NodeMode::WebVideo {
                // Its link stands in the prompt of the plan.
                crate::webvideo::settle(&mut node);
                node.provider = video_ai;
            }
            node.skills = spec
                .skills
                .iter()
                .filter(|name| self.node_skill(name).is_ok())
                .cloned()
                .collect();
            self.nodes.push(node);
            ids.push(id);
        }
        let links = link_plan(&mut self.nodes, plan, &ids);
        if group && ids.len() > 1 {
            let cards: Vec<([f32; 2], [f32; 2])> = ids
                .iter()
                .filter_map(|id| self.nodes.iter().find(|n| n.id == *id))
                .map(|n| (n.pos, [320.0, 420.0]))
                .collect();
            if let Some(rect) = crate::node::group_bounds(&cards) {
                let gid = self.groups.iter().map(|g| g.id).max().unwrap_or(0) + 1;
                let title = if plan.title.trim().is_empty() {
                    t(lang, "새 계획").to_string()
                } else {
                    plan.title.clone()
                };
                self.groups.push(crate::node::CanvasGroup {
                    id: gid,
                    title,
                    rect,
                    color: crate::node::GROUP_COLORS[(gid - 1) % crate::node::GROUP_COLORS.len()],
                });
            }
        }
        self.selected = ids.iter().copied().collect();
        self.mark_dirty();
        (ids, links)
    }

    /// Loads plan JSON (a built-in plan, a saved one, or a file) into the preview. Needs no
    /// model, so it works offline and with Mock too. Not while a request runs (its answer
    /// would replace what was loaded).
    pub(crate) fn load_blueprint_json(&mut self, name: &str, json: &str) {
        self.load_plan(name, json, false);
    }

    /// `load_blueprint_json`; `foreign`: somebody else may have written it.
    pub(crate) fn load_plan(&mut self, name: &str, json: &str, foreign: bool) {
        let lang = self.config.lang;
        if self.blueprint_job.is_some() {
            self.blueprint_status = t(lang, "이미 생성 중입니다.").to_string();
            return;
        }
        // A plan kept from elsewhere: a number in it is no card of this canvas.
        self.blueprint_joins.clear();
        let env = self.plan_env();
        match crate::blueprint::parse_plan_with(json, &env) {
            Ok(plan) => {
                self.blueprint_ai = None;
                let (system, skills) = self.blueprint_system(&env, "");
                self.show_blueprint_preview(name.to_string(), plan, env, system, skills);
                if let Some(preview) = &mut self.blueprint_preview {
                    preview.foreign = foreign;
                }
            }
            Err(e) => {
                self.blueprint_status = t(lang, "불러오지 못했습니다: {e}").replace("{e}", &e);
            }
        }
    }

    /// Loads built-in plan `index` (`samples::BUILTIN`) into the blueprint preview, in the
    /// screen's language, and opens the window on it.
    pub(crate) fn load_sample(&mut self, index: usize) {
        let lang = self.config.lang;
        let Some(b) = crate::samples::BUILTIN.get(index) else {
            return;
        };
        self.blueprint_open = true;
        self.load_blueprint_json(t(lang, b.name), b.json(lang));
    }

    /// Saved plans, read from disk the first time they are needed.
    pub(crate) fn blueprint_library(&mut self) -> &mut Vec<crate::blueprint::SavedBlueprint> {
        self.blueprint_lib
            .get_or_insert_with(crate::blueprint::load_library)
    }

    /// The previewed plan as saved or exported: the nodes kept, no links to this canvas.
    fn preview_for_keeping(&self) -> Option<crate::blueprint::BlueprintPlan> {
        let preview = self.blueprint_preview.as_ref()?;
        let plan = crate::blueprint::keep_only(&preview.plan, &preview.keep);
        Some(crate::blueprint::without_canvas_links(&plan))
    }

    /// Saves the previewed plan (the nodes kept) to the library under the name typed (else
    /// its title). A plan of the same name is replaced.
    pub(crate) fn save_blueprint_preview(&mut self) {
        let lang = self.config.lang;
        let Some(plan) = self.preview_for_keeping() else {
            return;
        };
        let name = match self.blueprint_save_name.trim() {
            "" if plan.title.trim().is_empty() => t(lang, "새 계획").to_string(),
            "" => plan.title.trim().to_string(),
            n => n.to_string(),
        };
        let json = crate::blueprint::plan_to_json(&plan);
        let foreign = self.blueprint_preview.as_ref().is_some_and(|p| p.foreign);
        let lib = self.blueprint_library();
        lib.retain(|s| s.name != name);
        lib.push(crate::blueprint::SavedBlueprint {
            name: name.clone(),
            plan: json,
            foreign,
        });
        let result = crate::blueprint::save_library(lib);
        self.blueprint_status = match result {
            Ok(()) => t(lang, "라이브러리에 저장했습니다: {name}").replace("{name}", &name),
            Err(e) => t(lang, "저장하지 못했습니다: {e}").replace("{e}", &e),
        };
        self.blueprint_save_name.clear();
    }

    /// Removes a saved plan from the library.
    pub(crate) fn delete_saved_blueprint(&mut self, name: &str) {
        let lang = self.config.lang;
        let lib = self.blueprint_library();
        lib.retain(|s| s.name != name);
        if let Err(e) = crate::blueprint::save_library(lib) {
            self.blueprint_status = t(lang, "저장하지 못했습니다: {e}").replace("{e}", &e);
        }
    }

    /// Writes the previewed plan to a JSON file the person picks.
    pub(crate) fn export_blueprint_preview(&mut self) {
        let lang = self.config.lang;
        let Some(plan) = self.preview_for_keeping() else {
            return;
        };
        let name = format!("{}.json", crate::blueprint::file_name_for(&plan.title));
        self.file_dialogs
            .ask(crate::filedialog::FileFor::ExportBlueprint(name), lang);
    }

    pub(crate) fn write_blueprint_preview(&mut self, path: &std::path::Path) {
        let lang = self.config.lang;
        let Some(plan) = self.preview_for_keeping() else {
            return;
        };
        let json = crate::blueprint::plan_to_json(&plan);
        self.blueprint_status = match crate::store::replace_file(path, json.as_bytes()) {
            Ok(()) => t(lang, "파일로 내보냈습니다: {path}")
                .replace("{path}", &path.display().to_string()),
            Err(e) => t(lang, "저장하지 못했습니다: {e}").replace("{e}", &e.to_string()),
        };
    }

    /// Loads plan JSON from a file the person picks into the preview.
    pub(crate) fn import_blueprint_file(&mut self) {
        self.file_dialogs.ask(
            crate::filedialog::FileFor::ImportBlueprint,
            self.config.lang,
        );
    }

    pub(crate) fn load_blueprint_file(&mut self, path: &std::path::Path) {
        let lang = self.config.lang;
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let name = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                self.load_plan(&name, &text, true);
            }
            Err(e) => {
                self.blueprint_status =
                    t(lang, "불러오지 못했습니다: {e}").replace("{e}", &e.to_string());
            }
        }
    }

    /// Sends the result alarm in the background. Silently skips when no channel is ready.
    pub(crate) fn launch_alarm(&mut self, text: String) {
        let lang = self.config.lang;
        let cfg = self.config.alarm.clone();
        if !cfg.any_ready() {
            return;
        }
        if self.alarm_job.is_some() {
            // A second batch (or a node schedule) finishing during a slow send used to lose
            // its alarm. Keep a few; the oldest go first when the queue overflows.
            if self.alarm_queue.len() >= ALARM_QUEUE_MAX {
                self.alarm_queue.pop_front();
            }
            self.alarm_queue.push_back(text);
            return;
        }
        let rx = spawn_job(
            "job-alarm".to_string(),
            move || match crate::alarm::send_all(&cfg, &text) {
                Ok(sent) => JobResult::Text(sent),
                Err(e) => JobResult::Error(JobError::Other(e)),
            },
        );
        self.alarm_job = Some(PendingJob {
            rx,
            progress: None,
            started: Instant::now(),
            timeout: Duration::from_secs(90),
            kind: JobKind::ConnTest,
            cancel: None,
        });
        self.alarm_status = t(lang, "알람 전송 중…").to_string();
    }

    /// For the settings test button. Records the reason in status when no channel is ready.
    pub(crate) fn send_alarm_test(&mut self) {
        let lang = self.config.lang;
        if !self.config.alarm.any_ready() {
            self.alarm_status = t(
                lang,
                "켜진 알람 채널이 없습니다. 채널을 켜고 값을 입력하세요.",
            )
            .to_string();
            return;
        }
        self.launch_alarm(t(lang, "Symphony Canvas 테스트 알람입니다.").to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// E7, E10, E13 (2026-11-25).
    #[test]
    fn retries_wake_tries_are_recorded_and_a_timed_out_discount_node_is_plain_again() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
        app.nodes.clear();
        app.add_node("n".to_string(), "p".to_string(), true);
        let id = app.nodes[0].id;
        // E7: a retry already due asks for a frame now, not at the next input.
        app.runctl.retry.insert(
            id,
            crate::runctl::RetryWait {
                due: Instant::now() - Duration::from_secs(1),
            },
        );
        assert_eq!(app.next_retry_in(), Some(Duration::ZERO));
        app.runctl.retry.clear();
        // E10: the tries survive the end of the run until its record is written.
        app.runctl.attempts.insert(id, 2);
        app.end_attempts(id, true);
        assert_eq!(app.runctl.tries_done.get(&id), Some(&2));
        // E13: a discount node that timed out is no longer one.
        app.nodes[0].auto_retries = Some(0);
        app.runctl.batched.insert(id);
        let (_tx, rx) = mpsc::channel();
        app.pending.insert(
            id,
            PendingJob {
                rx,
                progress: None,
                started: Instant::now() - Duration::from_secs(5),
                timeout: Duration::from_secs(1),
                kind: JobKind::Generate,
                cancel: None,
            },
        );
        app.poll_one(id);
        assert!(!app.runctl.batched.contains(&id), "still priced at half");
    }

    #[test]
    fn fixed_job_errors_read_in_the_ui_language() {
        let e = JobError::Other("프롬프트가 비어 있습니다".to_string());
        assert_eq!(e.display(Lang::En), "The prompt is empty");
        assert_eq!(e.display(Lang::Ko), "프롬프트가 비어 있습니다");
    }

    #[test]
    fn job_errors_with_values_read_in_the_ui_language() {
        let mcp = JobError::Mcp("응답 JSON 오류: eof".to_string());
        assert_eq!(mcp.display(Lang::En), "MCP error: Response JSON error: eof");
        let other = JobError::Other("저장 실패: disk full".to_string());
        assert_eq!(other.display(Lang::En), "Save failed: disk full");
        let net = JobError::Network("주소 오류: bad".to_string());
        assert!(net.display(Lang::En).contains("Address error: bad"));
        let parse = JobError::Parse("응답에 텍스트가 없습니다".to_string());
        assert!(parse.display(Lang::En).contains("The response has no text"));
    }

    /// Runs code through the real interpreter; None when no Python is installed here.
    fn py(code: &str, cancel: &AtomicBool) -> Option<JobResult> {
        py_with(code, "[]", cancel)
    }

    fn py_with(code: &str, inputs: &str, cancel: &AtomicBool) -> Option<JobResult> {
        match run_python(code, inputs, Duration::from_secs(60), cancel, false) {
            JobResult::Error(JobError::Other(e)) if e.starts_with("파이썬을 찾을 수 없습니다") =>
            {
                eprintln!("python not installed; skipping");
                None
            }
            r => Some(r),
        }
    }

    /// Upstream outputs reach the script as INPUT / INPUTS, even after `from __future__`.
    #[test]
    fn python_sees_its_inputs() {
        let inputs = r#"[{"title":"A","text":"첫째"},{"title":"B","text":"둘째"}]"#;
        let code = "from __future__ import annotations\nprint(len(INPUTS), INPUTS[1]['title'])\nprint(INPUT.replace(chr(10), '|'))";
        let Some(result) = py_with(code, inputs, &AtomicBool::new(false)) else {
            return;
        };
        match result {
            JobResult::Text(t) => assert_eq!(t.replace("\r\n", "\n"), "2 B\n첫째||둘째"),
            JobResult::Error(e) => panic!("python failed: {e:?}"),
            JobResult::Llm { .. } | JobResult::Priced { .. } => panic!("python is not a model"),
        }
    }

    /// A cancelled media job saves nothing.
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    #[test]
    fn a_cancelled_media_job_saves_nothing() {
        let stopped = AtomicBool::new(true);
        let stem = format!("cancelled_{}", std::process::id());
        let got = make_speech(
            "안녕하세요".to_string(),
            stem.clone(),
            Duration::from_secs(1),
            &stopped,
        );
        assert!(matches!(got, JobResult::Error(JobError::Cancelled)));
    }

    #[test]
    fn prelude_goes_after_future_imports_and_comments() {
        let code =
            with_py_prelude("# -*- coding: utf-8 -*-\nfrom __future__ import annotations\nx = 1");
        let lines: Vec<&str> = code.lines().collect();
        assert_eq!(lines[0], "# -*- coding: utf-8 -*-");
        assert!(lines[1].starts_with("from __future__"));
        assert!(lines[2].starts_with("import json as _sc_j"));
        assert_eq!(lines[3], "x = 1");
    }

    /// A script that leaves a worker behind (here ping, holding the output pipe) used to keep
    /// the run waiting until that worker ended; the process tree ends it with the script.
    #[cfg(windows)]
    #[test]
    fn python_leftover_child_does_not_hold_the_run_open() {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let r = py(
                "import subprocess\nsubprocess.Popen(['ping', '-n', '60', '127.0.0.1'])\nprint('started')",
                &AtomicBool::new(false),
            );
            let _ = tx.send(r);
        });
        match rx.recv_timeout(Duration::from_secs(15)) {
            Ok(None) => {}
            Ok(Some(JobResult::Text(t))) => assert!(t.contains("started"), "{t}"),
            Ok(Some(JobResult::Error(e))) => panic!("python failed: {e:?}"),
            Ok(Some(JobResult::Llm { .. } | JobResult::Priced { .. })) => {
                panic!("python is not a model")
            }
            Err(_) => panic!("run waited for the leftover child"),
        }
    }

    #[test]
    fn python_output_is_utf8_on_windows_pipes() {
        // A5: all of a long output was kept until the end; now its first few MB, the rest
        // read and let go, so that the script still ends.
        let long = "for i in range(12000): print('x' * 1000)\nprint('end')";
        if let Some(JobResult::Text(s)) = py(long, &AtomicBool::new(false)) {
            assert!(s.starts_with("xxx") && s.len() < OUTPUT_KEPT, "{}", s.len());
        }
        let Some(result) = py("print('한글 ✓')", &AtomicBool::new(false)) else {
            return;
        };
        match result {
            JobResult::Text(t) => assert_eq!(t, "한글 ✓"),
            JobResult::Error(e) => panic!("python failed: {e:?}"),
            JobResult::Llm { .. } | JobResult::Priced { .. } => panic!("python is not a model"),
        }
    }

    #[test]
    fn python_code_longer_than_the_command_line_limit_runs() {
        // ~40K characters: over Windows' 32,767-character command-line limit for `-c`.
        let code = format!("x = '{}'\nprint(len(x))", "a".repeat(40_000));
        let Some(result) = py(&code, &AtomicBool::new(false)) else {
            return;
        };
        match result {
            JobResult::Text(t) => assert_eq!(t, "40000"),
            JobResult::Error(e) => panic!("python failed: {e:?}"),
            JobResult::Llm { .. } | JobResult::Priced { .. } => panic!("python is not a model"),
        }
    }

    #[test]
    fn cancelling_stops_the_python_process() {
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            flag.store(true, Ordering::Relaxed);
        });
        let start = Instant::now();
        let result = py("import time\ntime.sleep(30)", &cancel);
        stopper.join().unwrap();
        let Some(result) = result else {
            return;
        };
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "took {:?}",
            start.elapsed()
        );
        assert!(matches!(result, JobResult::Error(JobError::Cancelled)));
    }

    /// Dropping the pending job (cancel, undo, timeout) raises its cancel flag.
    #[test]
    fn dropping_a_pending_job_raises_its_cancel_flag() {
        let flag = Arc::new(AtomicBool::new(false));
        let (_tx, rx) = mpsc::channel();
        drop(PendingJob {
            rx,
            progress: None,
            started: Instant::now(),
            timeout: Duration::from_secs(1),
            kind: JobKind::Exec,
            cancel: Some(Arc::clone(&flag)),
        });
        assert!(flag.load(Ordering::Relaxed));
    }

    /// Judge feedback rides with the previous answer as reference data and asks for a
    /// revision; without feedback the prompt is untouched.
    #[test]
    fn feedback_goes_in_as_reference_data_with_a_revision_ask() {
        let mut node = PromptNode::new(1, "a".to_string(), "시를 써".to_string(), true, [0.0, 0.0]);
        node.output = "옛 답".to_string();
        let mut ctx = Vec::new();
        push_feedback(&node, &mut ctx);
        assert!(ctx.is_empty());
        assert_eq!(feedback_prompt(&node), "시를 써");
        node.feedback = Some("Score 3/10. 비유가 없다".to_string());
        push_feedback(&node, &mut ctx);
        assert_eq!(ctx[0].source, "judge:previous-answer");
        assert_eq!(ctx[0].text, "옛 답");
        assert_eq!(ctx[1].source, "judge:feedback");
        let p = feedback_prompt(&node);
        assert!(p.starts_with("시를 써") && p.contains("improved"), "{p}");
    }

    /// Map runs every item (in input order, even when they finish out of order), and a
    /// raised cancel flag stops it before the remaining calls.
    #[test]
    fn map_runs_each_item_and_stops_on_cancel() {
        /// Echoes the prompt; earlier items take longer, so they finish last.
        struct SlowFirst {
            calls: std::sync::atomic::AtomicUsize,
        }
        impl LlmClient for SlowFirst {
            fn name(&self) -> &str {
                "slow-first"
            }
            fn generate(&self, req: &LlmRequest) -> Result<String, crate::llm::LlmError> {
                self.calls.fetch_add(1, Ordering::Relaxed);
                let n: u64 = req.prompt.split(' ').next().unwrap().parse().unwrap();
                std::thread::sleep(Duration::from_millis((7 - n) * 15));
                Ok(format!("답 {}", req.prompt))
            }
        }
        let client = SlowFirst {
            calls: std::sync::atomic::AtomicUsize::new(0),
        };
        let items: Vec<String> = (1..=6).map(|i| format!("항목{i}")).collect();
        let reqs: Vec<LlmRequest> = items
            .iter()
            .enumerate()
            .map(|(i, it)| {
                LlmRequest::new(
                    crate::exec::item_prompt("{{index}} {{item}}", it, i + 1),
                    vec![],
                    "mock".to_string(),
                )
            })
            .collect();
        let seen = std::sync::Mutex::new(Vec::new());
        let cancel = AtomicBool::new(false);
        let JobResult::Llm { text, model, .. } = run_map(
            &client,
            &items,
            &reqs,
            MAP_WORKERS,
            &cancel,
            Lang::Ko,
            |d, n| seen.lock().unwrap().push((d, n)),
        ) else {
            panic!("map failed");
        };
        assert_eq!(model, "mock");
        // Each section holds its own item's answer, whatever order they finished in.
        let want: Vec<String> = (1..=6)
            .map(|i| format!("### {i}. 항목{i}\n답 {i} 항목{i}"))
            .collect();
        assert_eq!(text, want.join("\n\n"));
        let mut seen = seen.into_inner().unwrap();
        seen.sort();
        assert_eq!(seen, (1..=6).map(|d| (d, 6)).collect::<Vec<_>>());
        assert_eq!(client.calls.load(Ordering::Relaxed), 6);
        cancel.store(true, Ordering::Relaxed);
        let r = run_map(
            &client,
            &items,
            &reqs,
            MAP_WORKERS,
            &cancel,
            Lang::Ko,
            |_, _| {},
        );
        assert!(matches!(r, JobResult::Error(JobError::Cancelled)));
        assert_eq!(
            client.calls.load(Ordering::Relaxed),
            6,
            "ran calls after cancel"
        );
    }

    /// E4 (2026-11-25): every item refused the same way: the map's error is that error, so
    /// it is retried or falls back like any node (as text it did neither).
    #[test]
    fn a_map_where_every_item_failed_keeps_the_error() {
        struct Throttled;
        impl LlmClient for Throttled {
            fn name(&self) -> &str {
                "throttled"
            }
            fn generate(&self, _req: &LlmRequest) -> Result<String, LlmError> {
                Err(LlmError::Throttled(429, "slow down".to_string(), 3))
            }
        }
        let items: Vec<String> = vec!["a".into(), "b".into()];
        let reqs: Vec<LlmRequest> = items
            .iter()
            .map(|i| LlmRequest::new(i.clone(), vec![], "m".to_string()))
            .collect();
        let r = run_map(
            &Throttled,
            &items,
            &reqs,
            2,
            &AtomicBool::new(false),
            Lang::Ko,
            |_, _| {},
        );
        let JobResult::Error(e) = r else {
            panic!("all failed");
        };
        assert!(
            matches!(e, JobError::Throttled(429, _, 3)),
            "{}",
            e.display(Lang::Ko)
        );
        assert!(e.is_retryable() && e.falls_back());
    }

    #[test]
    fn spawn_job_delivers_result() {
        let rx = spawn_job("test-job".to_string(), || JobResult::Text("hi".to_string()));
        let got = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(got, JobResult::Text(s) if s == "hi"));
    }
    /// Python keeps what it needs to start, not keys from the shell.
    #[test]
    fn python_keeps_only_the_environment_it_needs() {
        for keep in [
            "PATH",
            "SystemRoot",
            "TEMP",
            "PYTHONPATH",
            "VIRTUAL_ENV",
            "APPDATA",
        ] {
            assert!(python_keeps_env(keep), "{keep}");
        }
        for drop in [
            "ANTHROPIC_API_KEY",
            "SYMPHONY_TOKEN",
            "GITHUB_TOKEN",
            "PYTHON_API_KEY",
            "AWS_SECRET_ACCESS_KEY",
            "MY_VAR",
        ] {
            assert!(!python_keeps_env(drop), "{drop}");
        }
    }

    /// A value only the app's environment holds does not reach the script unless every
    /// variable is passed on; the script still starts and writes UTF-8 either way.
    #[test]
    fn python_does_not_see_the_shell_keys() {
        // Tests run on many threads: each name here is read by this test only, and the
        // Windows environment calls take a lock, so no other thread sees it half-written.
        unsafe { std::env::set_var("SYMPHONY_T1_PROBE_KEY", "숨은값") };
        let code = "import os\nprint(os.environ.get('SYMPHONY_T1_PROBE_KEY', '없음'))";
        let cancel = AtomicBool::new(false);
        let Some(got) = py(code, &cancel) else {
            return;
        };
        assert!(matches!(&got, JobResult::Text(s) if s.trim() == "없음"));
        let all = run_python(code, "[]", Duration::from_secs(60), &cancel, true);
        assert!(matches!(&all, JobResult::Text(s) if s.trim() == "숨은값"));
        // Tests run on many threads: each name here is read by this test only, and the
        // Windows environment calls take a lock, so no other thread sees it half-written.
        unsafe { std::env::remove_var("SYMPHONY_T1_PROBE_KEY") };
    }
    /// B5: an answer the batch API should not give stops the batch at once.
    #[test]
    fn lasting_batch_errors_are_told_apart() {
        assert!(batch_error_lasts(&LlmError::BadResponse("x".into())));
        assert!(batch_error_lasts(&LlmError::MissingKey));
        assert!(batch_error_lasts(&LlmError::Api(401, "x".into())));
        assert!(!batch_error_lasts(&LlmError::Api(429, "x".into())));
        assert!(!batch_error_lasts(&LlmError::Api(503, "x".into())));
        assert!(!batch_error_lasts(&LlmError::Timeout));
        assert!(!batch_error_lasts(&LlmError::Transport("x".into())));
    }

    // ── 2026-12-12 run fixes ────────────────────────────────────────

    fn wait_pending_gone(app: &mut App, id: usize) {
        let start = Instant::now();
        while app.pending.contains_key(&id) {
            assert!(start.elapsed() < Duration::from_secs(20), "job hung");
            std::thread::sleep(Duration::from_millis(10));
            app.poll_jobs();
        }
    }

    /// R1: an HTTP node with `{{var.x}}` held for a caller's value runs once approved,
    /// instead of being held again (the hold stored the prompt unfilled, the release
    /// compared it filled).
    #[test]
    fn approved_http_with_a_caller_variable_is_not_held_again() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
        app.add_node(
            "보내기".to_string(),
            "POST http://127.0.0.1:9/{{var.where}}".to_string(),
            true,
        );
        let id = app.nodes[0].id;
        app.nodes[0].mode = NodeMode::Http;
        app.nodes[0].auto_retries = Some(0);
        app.config.outside_text_gate = true;
        app.runctl.vars_override = Some(vec![crate::store::RunVar {
            name: "where".to_string(),
            value: "x".to_string(),
        }]);
        app.spawn_generate(id);
        assert_eq!(
            app.runctl.held.get(&id),
            Some(&crate::runctl::Hold::Caller),
            "setup: not held"
        );
        app.decide_approval(id, true);
        let held_again = app.runctl.held.get(&id).cloned();
        let waits = app.approvals.contains_key(&id);
        app.cancel_all();
        assert!(
            held_again.is_none() && !waits,
            "approved by the person but held again: {held_again:?}"
        );
    }

    /// R1: the same with outside text in the input and a document variable in the spec;
    /// the control without a variable was already released.
    #[test]
    fn approved_http_with_outside_text_and_a_variable_is_not_held_again() {
        for spec in [
            "POST http://127.0.0.1:9/{{var.where}}\n\n{{input}}",
            "POST http://127.0.0.1:9/x\n\n{{input}}",
        ] {
            let ctx = egui::Context::default();
            let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
            app.add_node("crawl".to_string(), "https://example.org".to_string(), true);
            app.nodes[0].mode = NodeMode::WebCrawl;
            app.nodes[0].output = "외부 글".to_string();
            app.add_node("post".to_string(), spec.to_string(), true);
            app.nodes[1].mode = NodeMode::Http;
            app.nodes[1].auto_retries = Some(0);
            app.nodes[1].inputs = vec![1];
            app.vars = vec![crate::store::RunVar {
                name: "where".to_string(),
                value: "x".to_string(),
            }];
            app.config.outside_text_gate = true;
            app.spawn_generate(2);
            assert!(
                matches!(
                    app.runctl.held.get(&2),
                    Some(crate::runctl::Hold::Outside(_))
                ),
                "setup: not held ({spec})"
            );
            app.decide_approval(2, true);
            let held_again = app.runctl.held.get(&2).cloned();
            let waits = app.approvals.contains_key(&2);
            app.cancel_all();
            assert!(
                held_again.is_none() && !waits,
                "{spec}: approved but held again: {held_again:?}"
            );
        }
    }

    /// F5: a run variable whose value holds `{{var.…}}` was filled twice for the hold and
    /// once for the release: approved, the node was held again every time.
    #[test]
    fn approved_node_with_a_variable_naming_another_is_not_held_again() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
        app.add_node("crawl".to_string(), "https://example.org".to_string(), true);
        app.nodes[0].mode = NodeMode::WebCrawl;
        app.nodes[0].output = "외부 글".to_string();
        // A notification with no channel set: it fails, and sends nothing.
        app.add_node("알림".to_string(), "{{var.a}}".to_string(), true);
        app.nodes[1].mode = NodeMode::Notify;
        app.nodes[1].auto_retries = Some(0);
        app.nodes[1].inputs = vec![1];
        app.vars = vec![
            crate::store::RunVar {
                name: "a".to_string(),
                value: "{{var.b}}".to_string(),
            },
            crate::store::RunVar {
                name: "b".to_string(),
                value: "y".to_string(),
            },
        ];
        app.config.outside_text_gate = true;
        app.spawn_generate(2);
        assert!(
            matches!(
                app.runctl.held.get(&2),
                Some(crate::runctl::Hold::Outside(_))
            ),
            "setup: not held"
        );
        app.decide_approval(2, true);
        let held_again = app.runctl.held.get(&2).cloned();
        let waits = app.approvals.contains_key(&2);
        app.cancel_all();
        assert!(
            held_again.is_none() && !waits,
            "approved but held again: {held_again:?}"
        );
    }

    /// F7: an alarm's token and webhook and an MCP server's login are hidden like a key:
    /// in a node's error, in a map's text (its items' errors), and in the trace sent to a
    /// collector (it got the error as it was).
    #[test]
    fn alarm_and_mcp_secrets_are_hidden_in_errors_texts_and_traces() {
        use std::io::Read;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            if let Some(Ok(mut s)) = listener.incoming().next() {
                let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buf = Vec::new();
                let mut chunk = [0u8; 8192];
                while let Ok(n) = s.read(&mut chunk) {
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if String::from_utf8_lossy(&buf).contains("f7-probe") {
                        break;
                    }
                }
                let _ = tx.send(String::from_utf8_lossy(&buf).to_string());
                let _ = std::io::Write::write_all(
                    &mut s,
                    b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n",
                );
            }
        });
        let ctx = egui::Context::default();
        let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
        app.config.alarm.telegram_token = "tg-secret-1219".to_string();
        app.config.alarm.discord_webhook =
            "https://discord.example/api/webhooks/9/hook-secret-1219".to_string();
        app.config.alarm.wa_token = "wa-secret-1219".to_string();
        app.servers = vec![crate::mcp::McpServerConfig {
            name: "m".to_string(),
            command: "https://mcp.invalid/x".to_string(),
            args: Vec::new(),
            auth: "mcp-secret-1219".to_string(),
            pass_env: Vec::new(),
        }];
        app.add_node("map".to_string(), "p".to_string(), true);
        app.nodes[0].mode = NodeMode::Map;
        app.add_node("f7-probe".to_string(), "p".to_string(), true);
        app.nodes[1].mode = NodeMode::Python;
        app.nodes[1].auto_retries = Some(0);
        let finish = |app: &mut App, id: usize, result: JobResult| {
            let (tx, rx) = mpsc::channel();
            tx.send(result).unwrap();
            let mut job = PendingJob::simple(rx, Duration::from_secs(60));
            job.kind = JobKind::Exec;
            app.pending.insert(id, job);
            app.poll_jobs();
            assert!(!app.pending.contains_key(&id), "setup: not taken");
        };
        finish(
            &mut app,
            1,
            JobResult::Text("### 1\n[오류] tg-secret-1219 wa-secret-1219\n\n### 2\n답".to_string()),
        );
        let map = app.nodes[0].output.clone();
        // A sub-canvas's text holds its inner nodes' errors the same way.
        app.add_node("sub".to_string(), "p".to_string(), true);
        app.nodes[2].mode = NodeMode::SubCanvas;
        finish(
            &mut app,
            3,
            JobResult::Text("안쪽 노드 [오류] wa-secret-1219".to_string()),
        );
        let sub = app.nodes[2].output.clone();
        // The trace of the next one only.
        app.config.otel_endpoint = url;
        finish(
            &mut app,
            2,
            JobResult::Error(JobError::Other(
                "401 https://discord.example/api/webhooks/9/hook-secret-1219 mcp-secret-1219"
                    .to_string(),
            )),
        );
        let error = app.nodes[1].output.clone();
        let sent = rx.recv_timeout(Duration::from_secs(10)).unwrap_or_default();
        assert!(map.contains("### 2"), "setup: {map}");
        assert!(sub.contains("안쪽 노드"), "setup: {sub}");
        assert!(sent.contains("f7-probe"), "setup: no trace: {sent}");
        for (what, text) in [
            ("map", &map),
            ("sub-canvas", &sub),
            ("error", &error),
            ("trace", &sent),
        ] {
            assert!(!text.contains("secret-1219"), "{what}: {text}");
        }
    }

    /// R2: the discount batch takes only nodes that are one plain model call; a knowledge
    /// answer (its retrieval would be skipped) and every other mode stay out.
    #[test]
    fn only_plain_model_calls_go_to_the_discount_batch() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
        app.add_node("답".to_string(), "예산은?".to_string(), true);
        let mut n = app.nodes[0].clone();
        n.provider = Some(Provider::Claude);
        for mode in NodeMode::ALL {
            n.mode = mode;
            let plain = mode == NodeMode::Normal
                || (mode.system_preset().is_some()
                    && !matches!(
                        mode,
                        NodeMode::DataAnswer | NodeMode::WebAnswer | NodeMode::WebVideo
                    ));
            assert_eq!(app.batchable(&n), plain, "{mode:?}");
        }
        n.mode = NodeMode::Unknown;
        assert!(!app.batchable(&n), "a mode this version does not know");
    }

    /// R16: a map with a failed item keeps no reusable fingerprint ("reuse unchanged"
    /// would keep the error text).
    #[test]
    fn a_map_with_a_failed_item_is_not_reused() {
        struct FailBad;
        impl crate::llm::LlmClient for FailBad {
            fn name(&self) -> &str {
                "fail-bad"
            }
            fn generate(&self, req: &LlmRequest) -> Result<String, LlmError> {
                if req.prompt.contains("bad") {
                    Err(LlmError::BadResponse("깨진 응답".to_string()))
                } else {
                    Ok(format!("답 {}", req.prompt))
                }
            }
        }
        let ctx = egui::Context::default();
        let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
        app.config.reuse_unchanged = true;
        app.add_node("목록".to_string(), "a\nbad".to_string(), true);
        app.nodes[0].mode = NodeMode::Template;
        app.nodes[0].output = "a\nbad".to_string();
        app.add_node("각각".to_string(), "{{item}}".to_string(), true);
        app.nodes[1].mode = NodeMode::Map;
        app.nodes[1].inputs = vec![1];
        app.spawn_generate(2);
        assert!(app.pending.contains_key(&2), "setup: {}", app.status);
        assert!(app.runctl.fingerprints.contains_key(&2), "setup");
        let items = vec!["a".to_string(), "bad".to_string()];
        let reqs: Vec<LlmRequest> = items
            .iter()
            .map(|i| LlmRequest::new(i.clone(), vec![], "m".to_string()))
            .collect();
        let result = run_map(
            &FailBad,
            &items,
            &reqs,
            2,
            &AtomicBool::new(false),
            Lang::Ko,
            |_, _| {},
        );
        let (tx, rx) = mpsc::channel();
        app.pending.get_mut(&2).unwrap().rx = rx;
        tx.send(result).unwrap();
        wait_pending_gone(&mut app, 2);
        let n = app.nodes.iter().find(|n| n.id == 2).unwrap().clone();
        app.cancel_all();
        assert!(
            n.output.contains("[오류]") && n.output.contains("답 a"),
            "setup: {}",
            n.output
        );
        assert!(
            n.last_fingerprint.is_none(),
            "a map with a failed item kept a reusable fingerprint: {}",
            n.output
        );
    }

    /// R16: a rate-limited item is tried again after the wait the server asked for.
    #[test]
    fn a_throttled_map_item_is_tried_again() {
        struct ThrottleOnce(std::sync::atomic::AtomicUsize);
        impl crate::llm::LlmClient for ThrottleOnce {
            fn name(&self) -> &str {
                "throttle-once"
            }
            fn generate(&self, req: &LlmRequest) -> Result<String, LlmError> {
                if req.prompt == "b" && self.0.fetch_add(1, Ordering::SeqCst) == 0 {
                    return Err(LlmError::Throttled(429, "slow down".to_string(), 1));
                }
                Ok(format!("답 {}", req.prompt))
            }
        }
        let items = vec!["a".to_string(), "b".to_string()];
        let reqs: Vec<LlmRequest> = items
            .iter()
            .map(|i| LlmRequest::new(i.clone(), vec![], "m".to_string()))
            .collect();
        let client = ThrottleOnce(Default::default());
        let started = Instant::now();
        let got = run_map(
            &client,
            &items,
            &reqs,
            2,
            &AtomicBool::new(false),
            Lang::Ko,
            |_, _| {},
        );
        let JobResult::Llm { text, .. } = got else {
            panic!("not an answer");
        };
        assert!(
            text.contains("답 b") && !text.contains("[오류]"),
            "the throttled item was not tried again: {text}"
        );
        assert!(started.elapsed() >= Duration::from_millis(900), "waited");
    }

    /// A spent budget stops paid model work only: an HTTP, notify, Python or web search
    /// step costs nothing and still runs.
    #[test]
    fn a_spent_budget_leaves_free_steps_running() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
        app.add_node("n".to_string(), "p".to_string(), true);
        app.config.budget_tokens = 1;
        app.runctl.extra_tokens = 10;
        app.batch = BatchState::Running {
            queue: vec![1],
            done: Vec::new(),
            failed: Vec::new(),
            scope: BatchScope::All,
        };
        for (mode, spends) in [
            (NodeMode::Normal, true),
            (NodeMode::WebAnswer, true),
            (NodeMode::Http, false),
            (NodeMode::Notify, false),
            (NodeMode::Python, false),
            (NodeMode::WebSearch, false),
            (NodeMode::WebCrawl, false),
            (NodeMode::Image, false),
            (NodeMode::Template, false),
            // Uploads recordings to a service that bills for them.
            (NodeMode::Transcribe, true),
            // Windows voices cost nothing.
            (NodeMode::Audio, false),
        ] {
            app.nodes[0].mode = mode;
            assert_eq!(app.over_budget(1).is_some(), spends, "{mode:?}");
        }
        // An audio node read by Gnani is billed.
        app.nodes[0].tts_engine = crate::speech::TtsEngine::Gnani;
        assert!(app.over_budget(1).is_some(), "Gnani speech");
        app.nodes[0].tts_engine = crate::speech::TtsEngine::Gemini;
        assert!(app.over_budget(1).is_some(), "Gemini speech");
        app.nodes[0].tts_engine = crate::speech::TtsEngine::ElevenLabs;
        assert!(app.over_budget(1).is_some(), "ElevenLabs speech");
        app.nodes[0].mode = NodeMode::Image;
        for (engine, spends) in [
            (crate::picture::ImageEngine::Pollinations, false),
            (crate::picture::ImageEngine::Gemini, true),
            (crate::picture::ImageEngine::OpenAi, true),
        ] {
            app.nodes[0].image.engine = engine;
            assert_eq!(app.over_budget(1).is_some(), spends, "{engine:?}");
        }
        app.batch = BatchState::Idle;
    }

    /// Reused answers cost nothing this run: the run's summary leaves out their old cost.
    #[test]
    fn reused_answers_are_not_this_runs_cost() {
        let mut a = PromptNode::new(1, "a".into(), "a".into(), true, [0.0, 0.0]);
        let mut b = PromptNode::new(2, "b".into(), "b".into(), true, [0.0, 0.0]);
        for n in [&mut a, &mut b] {
            n.last_usage = Some(crate::llm::Usage {
                input: 1000,
                output: 1000,
                calls: 1,
                ..Default::default()
            });
            n.last_cost = Some(1.0);
        }
        b.reused = true;
        let nodes = [a, b];
        let long = usage_summary(Lang::Ko, &nodes, &[1, 2]).unwrap();
        assert!(
            long.contains("$1.00") && long.contains("1,000→1,000"),
            "{long}"
        );
        let short = usage_compact(&nodes, &[1, 2]).unwrap();
        assert!(short.starts_with("$1.00"), "{short}");
    }

    /// A node that timed out for good, or whose retry could not start, keeps what its
    /// earlier tries spent; carried on, it was added to the next run's first answer.
    #[test]
    fn earlier_tries_are_paid_on_the_node_when_it_ends_without_an_answer() {
        let spent = || {
            (
                crate::llm::Usage {
                    output: 100,
                    calls: 1,
                    ..Default::default()
                },
                Some(0.5),
            )
        };
        let ctx = egui::Context::default();
        let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
        app.add_node("n".to_string(), "p".to_string(), true);
        let id = app.nodes[0].id;
        app.nodes[0].auto_retries = Some(0);
        app.runctl.carried.insert(id, spent());
        let (_tx, rx) = mpsc::channel();
        app.pending.insert(
            id,
            PendingJob {
                rx,
                progress: None,
                started: Instant::now() - Duration::from_secs(5),
                timeout: Duration::from_secs(1),
                kind: JobKind::Generate,
                cancel: None,
            },
        );
        assert!(app.poll_one(id), "setup: timed out");
        // `poll_jobs` drops a finished job.
        app.pending.remove(&id);
        assert!(!app.runctl.carried.contains_key(&id), "timeout: carried on");
        assert_eq!(
            app.nodes[0].last_cost,
            Some(0.5),
            "timeout: not on the node"
        );
        // A retry that cannot start (a mode this version cannot run).
        app.nodes[0].last_cost = None;
        app.nodes[0].mode = NodeMode::Unknown;
        app.runctl.carried.insert(id, spent());
        app.runctl.retry.insert(
            id,
            crate::runctl::RetryWait {
                due: Instant::now() - Duration::from_secs(1),
            },
        );
        app.fire_due_retries();
        assert!(!app.pending.contains_key(&id), "setup: it did not start");
        assert!(
            !app.runctl.carried.contains_key(&id),
            "start failure: carried on"
        );
        assert_eq!(app.nodes[0].last_cost, Some(0.5), "start failure");
    }

    /// A paid picture on the canvas: the key is asked for before the run, the estimate and
    /// the card carry its cost, and the linked and own pictures go along as asked.
    #[test]
    fn a_paid_picture_runs_on_the_canvas_with_its_cost() {
        use crate::picture::ImageEngine;
        use crate::speech::fake::{Fake, Reply, TempDir};
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 2, image::Rgba([9, 200, 9, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let data = crate::llm::base64(&png);
        let fake = Fake::start(move |_| {
            Reply::json(
                200,
                serde_json::json!({"candidates":[{"content":{"parts":[
                    {"inlineData":{"mimeType":"image/png","data":data}}]},"finishReason":"STOP"}],
                    "usageMetadata":{"promptTokenCount":0,"candidatesTokenCount":1120}}),
            )
        });
        let dir = TempDir::new("paid_picture");
        let (own, linked) = (dir.file("own.png", &png), dir.file("linked.png", &png));
        let ctx = egui::Context::default();
        let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
        app.config.provider = Provider::Gemini;
        app.config.endpoint = format!("{}/v1beta/models/{{model}}:generateContent", fake.base);
        app.add_node("앞 그림".into(), "x".into(), true);
        app.nodes[0].mode = NodeMode::Image;
        app.nodes[0].output = format!(
            "[이미지 저장됨] {}",
            crate::media::media_dir().join("a.png").display()
        );
        app.nodes[0].image_path = Some(linked.clone());
        app.add_node("그림".into(), "make it blue".into(), true);
        app.nodes[1].mode = NodeMode::Image;
        app.nodes[1].inputs = vec![1];
        app.nodes[1].image_path = Some(own.clone());
        // Free: no key, no cost, no pictures sent.
        assert!(app.missing_keys(&[2]).is_empty());
        assert!(app.estimate_run(&[2]).nodes.is_empty());
        assert!(app.nodes[1].picture_references(&app.nodes).is_empty());
        app.nodes[1].image.engine = ImageEngine::Gemini;
        assert_eq!(
            app.nodes[1].picture_references(&app.nodes),
            std::slice::from_ref(&linked)
        );
        app.nodes[1].image.refine = true;
        assert_eq!(app.nodes[1].picture_references(&app.nodes), [own, linked]);
        if std::env::var("GEMINI_API_KEY").is_err() {
            assert_eq!(app.missing_keys(&[2]), [Provider::Gemini]);
        }
        app.session_key = "G-KEY".into();
        assert!(app.missing_keys(&[2]).is_empty());
        let guess = app.estimate_run(&[2]).nodes[0].usd.unwrap();
        assert!((guess - 0.0336).abs() < 0.001, "{guess}");
        app.spawn_generate(2);
        let start = Instant::now();
        while app.pending.contains_key(&2) {
            assert!(start.elapsed() < Duration::from_secs(30), "hung");
            std::thread::sleep(Duration::from_millis(5));
            app.poll_jobs();
        }
        let node = &app.nodes[1];
        assert!(
            (node.last_cost.expect("no cost") - 0.0336).abs() < 1e-9,
            "{}",
            node.output
        );
        let made = node.image_path.clone().unwrap();
        assert!(crate::media::is_own_media(&made), "{made}");
        let body = fake.requests()[0].json();
        let parts = body["contents"][0]["parts"].as_array().unwrap();
        assert_eq!(parts.len(), 3, "two pictures and the text");
        assert_eq!(parts[2]["text"], "make it blue", "no saved path");
        let _ = std::fs::remove_file(made);
    }

    /// Image generation sends its prompt and inputs to a third-party service: outside text
    /// holds it like an HTTP node, and a canvas from elsewhere asks first.
    #[test]
    fn an_image_node_is_held_for_outside_text_and_untrusted_canvases() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
        app.add_node("crawl".to_string(), "https://example.org".to_string(), true);
        app.nodes[0].mode = NodeMode::WebCrawl;
        app.nodes[0].output = "외부 글".to_string();
        app.add_node("그림".to_string(), "그려줘".to_string(), true);
        app.nodes[1].mode = NodeMode::Image;
        app.nodes[1].inputs = vec![1];
        app.config.outside_text_gate = true;
        app.untrusted = false;
        assert_eq!(
            app.hold_reason(2),
            Some(crate::runctl::Hold::Outside(1)),
            "outside text"
        );
        app.nodes[1].inputs.clear();
        assert_eq!(app.hold_reason(2), None, "own prompt only");
        app.untrusted = true;
        assert_eq!(
            app.hold_reason(2),
            Some(crate::runctl::Hold::Untrusted),
            "canvas from elsewhere"
        );
        // A web search sends its own prompt out: a caller's value in it holds it.
        app.untrusted = false;
        app.add_node("검색".to_string(), "{{var.q}} 소식".to_string(), true);
        app.nodes[2].mode = NodeMode::WebSearch;
        assert_eq!(app.hold_reason(3), None, "no caller values");
        app.runctl.vars_override = Some(vec![crate::store::RunVar {
            name: "q".to_string(),
            value: "x".to_string(),
        }]);
        assert_eq!(app.hold_reason(3), Some(crate::runctl::Hold::Caller));
        app.runctl.vars_override = None;
    }

    /// R14: an HTTP spec's parse error does not quote the `{{env:SYMPHONY_*}}` value
    /// filled into it.
    #[test]
    fn an_http_error_never_shows_an_env_secret() {
        let name = "SYMPHONY_T1212_TOKEN";
        // SAFETY: a name no other test uses.
        unsafe { std::env::set_var(name, "sk-test-T1212-SECRET") };
        let spec =
            format!("POST https://example.invalid/\nAuthorization Bearer {{{{env:{name}}}}}");
        let ctx = LocalCtx {
            file_dir: std::path::PathBuf::new(),
            allow_private: false,
            timeout: Duration::from_secs(1),
            alarm: Default::default(),
            vars: Vec::new(),
            lang: Lang::Ko,
            form: None,
            design: crate::reportdesign::Design::plain(),
            ai: false,
        };
        let got = run_local(
            NodeMode::Http,
            &spec,
            &[],
            &[],
            &ctx,
            &AtomicBool::new(false),
        );
        unsafe { std::env::remove_var(name) };
        let JobResult::Error(e) = got else {
            panic!("setup: the header line has no ':'");
        };
        let shown = e.display(Lang::En);
        assert!(!shown.contains("T1212-SECRET"), "{shown}");
        assert!(shown.contains("***"), "{shown}");
    }

    /// I7: the words a local step writes into its output follow the screen's language
    /// ("[저장됨]", "대기 완료" were Korean whatever the screen).
    #[test]
    fn a_local_steps_output_words_follow_the_screen_language() {
        let dir = std::env::temp_dir().join(format!("sc-local-words-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = |lang| LocalCtx {
            file_dir: dir.clone(),
            allow_private: false,
            timeout: Duration::from_secs(1),
            alarm: Default::default(),
            vars: Vec::new(),
            lang,
            form: None,
            design: crate::reportdesign::Design::plain(),
            ai: false,
        };
        let input = [crate::exec::InputDoc {
            title: "a".into(),
            text: "hello".into(),
        }];
        let run = |mode, spec: &str, inputs: &[crate::exec::InputDoc], lang| match run_local(
            mode,
            spec,
            inputs,
            &[],
            &ctx(lang),
            &AtomicBool::new(false),
        ) {
            JobResult::Text(t) => t,
            _ => panic!("{mode:?} failed"),
        };
        let saved = run(NodeMode::FileWrite, "out.txt", &input, Lang::En);
        assert!(saved.starts_with("[Saved] "), "{saved}");
        let ko = run(NodeMode::FileWrite, "out2.txt", &input, Lang::Ko);
        assert!(ko.starts_with("[저장됨] "), "{ko}");
        let waited = run(NodeMode::Wait, "0", &[], Lang::En);
        assert!(waited.starts_with("Done waiting ("), "{waited}");
        let de = run(NodeMode::Wait, "0", &[], Lang::De);
        let word = t(Lang::De, "대기 완료 ({time})");
        assert!(de.starts_with(word.split("{time}").next().unwrap()), "{de}");
        let profile = run(
            NodeMode::DataProfile,
            "",
            &[crate::exec::InputDoc {
                title: "t".into(),
                text: "x,y\n1,2\n3,4\n".into(),
            }],
            Lang::En,
        );
        assert!(profile.starts_with("## Data analysis: t\n"), "{profile}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R14: a node's error output never shows a stored provider key.
    #[test]
    fn node_errors_mask_the_stored_keys() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
        app.add_node("n".to_string(), "p".to_string(), true);
        let id = app.nodes[0].id;
        app.nodes[0].auto_retries = Some(0);
        app.session_key = "sk-ant-T1212-KEY-0123456789".to_string();
        let (tx, rx) = mpsc::channel();
        app.pending.insert(
            id,
            PendingJob {
                rx,
                progress: None,
                started: Instant::now(),
                timeout: Duration::from_secs(60),
                kind: JobKind::Generate,
                cancel: None,
            },
        );
        tx.send(JobResult::Error(JobError::Other(
            "proxy said: bad key sk-ant-T1212-KEY-0123456789".to_string(),
        )))
        .unwrap();
        app.poll_one(id);
        let out = app.nodes[0].output.clone();
        assert!(out.contains("[오류]"), "setup: {out}");
        assert!(!out.contains("T1212-KEY"), "{out}");
    }

    /// R15: a sub-canvas that failed after paid calls puts their cost, priced call by call,
    /// on its node (not re-priced at the node's own model).
    #[test]
    fn a_failed_sub_canvas_costs_its_node_what_it_spent() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
        app.add_node("하위".to_string(), "x.json".to_string(), true);
        let id = app.nodes[0].id;
        app.nodes[0].mode = NodeMode::SubCanvas;
        app.nodes[0].auto_retries = Some(0);
        let (tx, rx) = mpsc::channel();
        app.pending.insert(
            id,
            PendingJob {
                rx,
                progress: None,
                started: Instant::now(),
                timeout: Duration::from_secs(60),
                kind: JobKind::Generate,
                cancel: None,
            },
        );
        let failed = crate::subcanvas::SubError {
            message: "'n2': [오류] 깨진 응답".to_string(),
            usage: Some(crate::llm::Usage {
                output: 1_000_000,
                calls: 1,
                ..Default::default()
            }),
            cost: Some(20.0),
        };
        tx.send(JobResult::Error(failed.into_job_error())).unwrap();
        app.poll_one(id);
        let n = &app.nodes[0];
        assert!(n.output.contains("[오류]"), "{}", n.output);
        assert_eq!(n.last_cost, Some(20.0));
        assert_eq!(n.last_usage.map(|u| u.output), Some(1_000_000));
    }

    /// R4: a model on the canvas MCP server cannot answer a person-only approval: the code
    /// is not in canvas_get_run, and tools/call does not reach names outside the list.
    #[test]
    fn an_mcp_caller_cannot_answer_a_person_only_approval() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
        app.config.mode = RunMode::Chain;
        app.add_node("초안".to_string(), "초안 글".to_string(), true);
        app.add_node("승인".to_string(), "사람만 승인".to_string(), true);
        app.add_node("보내기".to_string(), "보냄: {{input}}".to_string(), true);
        app.nodes[0].mode = NodeMode::Template;
        app.nodes[1].mode = NodeMode::Approve;
        app.nodes[2].mode = NodeMode::Template;
        app.nodes[1].add_input(1);
        app.nodes[2].add_input(2);
        app.config.mcp_serve = true;
        app.config.mcp_serve_port = 0;
        app.config.mcp_approvals = true;
        app.serve_canvas(&ctx);
        let port = app.canvas_server.as_ref().expect("server").port;
        let token = app.config.mcp_serve_token.clone();
        let worker = std::thread::spawn(move || {
            let post = |name: &str, args: serde_json::Value| -> serde_json::Value {
                let body = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                    "params": {"name": name, "arguments": args}});
                let text = reqwest::blocking::Client::new()
                    .post(format!("http://127.0.0.1:{port}/mcp"))
                    .bearer_auth(&token)
                    .json(&body)
                    .send()
                    .unwrap()
                    .text()
                    .unwrap();
                serde_json::from_str(&text).unwrap()
            };
            let _ = post("canvas_run", serde_json::json!({}));
            let start = Instant::now();
            let mut report = serde_json::Value::Null;
            while start.elapsed() < Duration::from_secs(20) {
                let r = post("canvas_get_run", serde_json::json!({}));
                let text = r["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                report = serde_json::from_str(&text).unwrap_or_default();
                if report["status"] == "waiting_approval" {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            // With the code if one was handed out: the internal route stays closed anyway.
            let code = report["asks"][0]["code"]
                .as_str()
                .unwrap_or("x")
                .to_string();
            let answered = post(
                "approval/answer",
                serde_json::json!({"node": 2, "code": code, "approve": true}),
            );
            (report, answered)
        });
        let start = Instant::now();
        while !worker.is_finished() {
            assert!(start.elapsed() < Duration::from_secs(60), "hung");
            app.pump_canvas_calls();
            app.poll_jobs();
            std::thread::sleep(Duration::from_millis(5));
        }
        let (report, answered) = worker.join().unwrap();
        let still_waiting = app.approvals.contains_key(&2);
        app.cancel_all();
        drop(app);
        if let Some(store) = crate::store::store_path() {
            let stem = store.file_stem().unwrap().to_string_lossy().to_string();
            for extra in ["runs", "versions"] {
                let _ = std::fs::remove_dir_all(store.with_file_name(format!("{stem}-{extra}")));
            }
            let _ = std::fs::remove_file(&store);
            if let Some(dir) = store.parent() {
                let _ = std::fs::remove_dir(dir);
            }
        }
        assert_eq!(report["status"], "waiting_approval", "setup: {report}");
        assert!(
            report["asks"]
                .as_array()
                .is_none_or(|a| a.iter().all(|ask| ask.get("code").is_none())),
            "canvas_get_run handed out the one-time code: {report}"
        );
        assert!(still_waiting, "approved over MCP: {answered}");
        assert!(
            answered["error"].is_object(),
            "an unlisted tool name was accepted: {answered}"
        );
    }
}
