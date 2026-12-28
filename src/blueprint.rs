//! Plans: many nodes designed at once from a description. The assistant asks for one when a
//! person wants more nodes than an answer holds, and the window of samples opens saved ones.
//!
//! Flow: description → LLM (JSON plan) → parse, repair, check → preview → place on canvas.
//! To rule out cyclic links at the source, inputs may only point at earlier nodes; a plan
//! that breaks a rule is repaired (with a warning) rather than thrown away.
//!
//! There is no cap on the node count. A plan of more than `BATCH_NODES` nodes is asked
//! for in parts: each request gets the nodes made so far and returns the next ones, so no
//! single answer grows past what one response can hold.

use crate::node::NodeMode;

/// Most nodes asked for in one request. Larger plans come in several requests.
pub(crate) const BATCH_NODES: usize = 10;

/// Response budget for a request asking for `nodes` nodes (`None`: the model decides).
pub(crate) fn plan_max_tokens(nodes: Option<usize>) -> u32 {
    match nodes {
        None => 8000,
        Some(n) => (1500 + 900 * n.min(BATCH_NODES) as u32).max(4000),
    }
}

/// Response budget for revising a plan of `nodes` nodes (it comes back whole, in one answer).
pub(crate) fn revise_max_tokens(nodes: usize) -> u32 {
    (1500 + 900 * nodes.min(16) as u32).clamp(4000, 16000)
}

/// Mode wire keys (same order as the combobox).
const MODE_KEYS: &[(&str, NodeMode)] = &[
    ("normal", NodeMode::Normal),
    ("agent", NodeMode::Agent),
    ("image", NodeMode::Image),
    ("audio", NodeMode::Audio),
    ("transcribe", NodeMode::Transcribe),
    ("python", NodeMode::Python),
    ("extract", NodeMode::Extract),
    ("data_profile", NodeMode::DataProfile),
    ("data_answer", NodeMode::DataAnswer),
    ("template", NodeMode::Template),
    ("merge", NodeMode::Merge),
    ("regex", NodeMode::Regex),
    ("file_read", NodeMode::FileRead),
    ("file_write", NodeMode::FileWrite),
    ("http", NodeMode::Http),
    ("notify", NodeMode::Notify),
    ("wait", NodeMode::Wait),
    ("judge", NodeMode::Judge),
    ("branch", NodeMode::Branch),
    ("approve", NodeMode::Approve),
    ("map", NodeMode::Map),
    ("sub_canvas", NodeMode::SubCanvas),
    ("summarize", NodeMode::Summarize),
    ("translate_en", NodeMode::TranslateEn),
    ("translate_ko", NodeMode::TranslateKo),
    ("polish", NodeMode::Polish),
    ("bullets", NodeMode::Bullets),
    ("table", NodeMode::Table),
    ("expand", NodeMode::Expand),
    ("critique", NodeMode::Critique),
    ("questions", NodeMode::Questions),
    ("explain_code", NodeMode::ExplainCode),
    ("write_code", NodeMode::WriteCode),
    ("email", NodeMode::Email),
    ("sns", NodeMode::Sns),
    ("title", NodeMode::Title),
    ("keywords", NodeMode::Keywords),
    ("plan", NodeMode::Plan),
    ("pros_cons", NodeMode::ProsCons),
    ("eli5", NodeMode::Eli5),
    ("web_search", NodeMode::WebSearch),
    ("web_answer", NodeMode::WebAnswer),
    ("web_crawl", NodeMode::WebCrawl),
    ("ai_search", NodeMode::AiSearch),
    ("web_video", NodeMode::WebVideo),
    ("knowledge", NodeMode::Knowledge),
    ("knowledge_answer", NodeMode::KnowledgeAnswer),
    ("memory_read", NodeMode::MemoryRead),
    ("memory_write", NodeMode::MemoryWrite),
];

/// Also accepts save-file style (lowercase, no separators) spellings.
const MODE_ALIASES: &[(&str, NodeMode)] = &[
    ("translateen", NodeMode::TranslateEn),
    ("translateko", NodeMode::TranslateKo),
    ("explaincode", NodeMode::ExplainCode),
    ("writecode", NodeMode::WriteCode),
    ("proscons", NodeMode::ProsCons),
    ("dataprofile", NodeMode::DataProfile),
    ("dataanswer", NodeMode::DataAnswer),
    ("webvideo", NodeMode::WebVideo),
];

/// What each mode does and what it needs, for the planner.
const MODE_GUIDE: &[(&str, &str)] = &[
    (
        "normal",
        "the model answers the prompt; inputs arrive as reference text. Summaries, translations, e-mails, tables, lists, code, reviews: all of it, asked for in the prompt",
    ),
    (
        "agent",
        "the model calls MCP tools step by step to get the job done",
    ),
    ("image", "makes an image from the prompt (and its inputs)"),
    (
        "audio",
        "says its prompt and then its inputs aloud, word for word, as speech audio; with inputs the prompt is \"\", or words to say around them (`Good morning. {{input}} Goodbye.`), never an instruction to read",
    ),
    (
        "transcribe",
        "turns the recordings a person attaches (and linked audio nodes) into a transcript; the prompt is \"\" or lists names and terms to expect, one a line",
    ),
    (
        "python",
        "runs the prompt as Python code; INPUT is the joined input text, INPUTS the list; print the result",
    ),
    (
        "extract",
        "pulls fields out of the inputs as JSON; prompt: one field per line `name: description` (add ` (number)` for numbers)",
    ),
    (
        "template",
        "fills placeholders without a model: {{1}} first input, {{input}} all inputs, {{Title}} the input with that title, {{Title.field}} a JSON field",
    ),
    (
        "merge",
        "joins its inputs under their titles as they are, without a model; the prompt is a short heading or \"\" (to have them written into one text, use normal)",
    ),
    (
        "regex",
        "first line: a regex run on the inputs (matches listed); optional second line `=> replacement`",
    ),
    (
        "file_read",
        "reads files, one relative path per line, from the allowed folder",
    ),
    (
        "file_write",
        "saves its input to the file named in the prompt (relative path in the allowed folder)",
    ),
    (
        "http",
        "HTTP request: `METHOD URL` line, header lines, blank line, body; {{input}} inserts the input",
    ),
    (
        "notify",
        "sends the prompt (or its input) to the alarm channels (Telegram/Discord/WhatsApp); {{input}} allowed",
    ),
    (
        "wait",
        "waits (`90`, `5m`, `2h`, or a clock time `14:30`) then passes its input on",
    ),
    (
        "judge",
        "scores two or more alternative inputs against the criteria in its prompt and outputs the best one; with pass_score (1-10) it may read a single draft: below the score the draft's node is run again with the judge's feedback, up to retries (1-3) times. Other nodes use pass_score 0 and retries 0",
    ),
    (
        "branch",
        "passes its input on and picks one branch by rules, one per line: `name: text it contains`, `name: /regex/`, `name: field >= 8` (JSON input), `name: *` (otherwise). A node reading a branch node sets \"branch\" to the branch name it belongs to; every other node uses \"\"",
    ),
    (
        "approve",
        "pauses until a person approves, edits or rejects its input; its prompt tells the person what to check",
    ),
    (
        "map",
        "splits its input into items (one per line, or a JSON array) and runs its prompt once per item; write {{item}} where the item goes",
    ),
    (
        "sub_canvas",
        "runs another saved canvas file; the prompt is that file's path (only when the user names one)",
    ),
    (
        "web_search",
        "searches the web for its prompt as it is and outputs the results: a few search words and nothing else (what it reads is not searched for)",
    ),
    (
        "web_answer",
        "like normal, and the web is searched before every answer, which cites its sources: for what needs current facts. The prompt says what to find out, and may go on about what it reads",
    ),
    (
        "web_crawl",
        "fetches the pages at the URLs in the prompt (one per line)",
    ),
    (
        "web_video",
        "watches one video of the web (YouTube or another public link, only when the user names one) and answers about it; prompt: the link alone on the first line, then what to find out",
    ),
    (
        "knowledge",
        "searches the person's own indexed documents for the prompt (or its input) and outputs the best passages with file names; \"knowledge\" names the base",
    ),
    (
        "knowledge_answer",
        "searches the person's own indexed documents and answers the question in the prompt from them, citing passages; \"knowledge\" names the base",
    ),
    (
        "memory_read",
        "gives back what this canvas remembered in earlier runs; the prompt is the key, * for all, or ?words to search",
    ),
    (
        "memory_write",
        "keeps its input in this canvas's memory for later runs; the prompt is the key (+key adds to it)",
    ),
    (
        "data_profile",
        "computes exact statistics of the tables in its attached files (CSV, TSV, xlsx, JSON) and inputs, no model; the prompt may say `묶기: column` for totals per value",
    ),
    (
        "data_answer",
        "computes the same statistics, then the model answers the prompt (a question about the data) from them",
    ),
];

/// A plan and the assistant may give this mode to a node. The others that have a word are
/// still read (saved plans, and models that remember them): `phrases::settle`.
fn offered(mode: NodeMode) -> bool {
    mode == NodeMode::WebAnswer || NodeMode::PICK.contains(&mode.picked_as())
}

/// A card's mode by the word a plan would use for it.
pub(crate) fn mode_name_of(node: &crate::node::PromptNode) -> &'static str {
    mode_name(node.told_mode())
}

/// A mode's wire name for outside readers (the canvas MCP server), records and messages.
pub(crate) fn mode_name(mode: NodeMode) -> &'static str {
    match mode_key(mode) {
        Some(key) => key,
        // Left out of what a plan may use, but it has a name: "unknown" said a person was
        // asked to let a mode this version does not know write a file (12-24, C8).
        None if mode == NodeMode::SystemWrite => "system_write",
        None => "unknown",
    }
}

/// The wire key of a mode (None for modes a plan cannot use).
pub(crate) fn mode_key(mode: NodeMode) -> Option<&'static str> {
    MODE_KEYS.iter().find(|(_, m)| *m == mode).map(|(k, _)| *k)
}

/// Converts a wire key to a mode. Ignores case and surrounding whitespace.
pub(crate) fn parse_mode_key(s: &str) -> Option<NodeMode> {
    let key = s.trim().to_lowercase();
    MODE_KEYS
        .iter()
        .chain(MODE_ALIASES.iter())
        .find(|(k, _)| *k == key)
        .map(|(_, m)| *m)
}

/// What a plan may use here: the modes the current settings can run, and the canvas nodes
/// it may connect to (extending the canvas).
#[derive(Clone, Debug, Default)]
pub(crate) struct PlanEnv {
    /// Modes that cannot run with the current settings, with the reason (English, for the
    /// planner; the warnings shown to people are Korean).
    pub(crate) unavailable: Vec<(NodeMode, &'static str)>,
    /// Existing canvas nodes the plan may read from and feed into.
    pub(crate) existing: Vec<ExistingNode>,
    /// The knowledge bases set up here, by name.
    pub(crate) bases: Vec<String>,
}

/// A canvas node offered to the planner when extending the canvas.
#[derive(Clone, Debug)]
pub(crate) struct ExistingNode {
    pub(crate) id: usize,
    pub(crate) title: String,
    pub(crate) mode: NodeMode,
    /// The start of its prompt.
    pub(crate) gist: String,
}

impl PlanEnv {
    fn unavailable_reason(&self, mode: NodeMode) -> Option<&'static str> {
        self.unavailable
            .iter()
            .find(|(m, _)| *m == mode)
            .map(|(_, why)| *why)
    }

    fn allowed_keys(&self) -> Vec<&'static str> {
        MODE_KEYS
            .iter()
            .filter(|(_, m)| offered(*m) && self.unavailable_reason(*m).is_none())
            .map(|(k, _)| *k)
            .collect()
    }

    fn has_existing(&self, id: usize) -> bool {
        self.existing.iter().any(|e| e.id == id)
    }

    /// The base a knowledge node searches, from what the plan wrote: that name, or the only
    /// base there is. A planned node named none and failed when it ran (12-24, C7). The
    /// error is the note for the person.
    pub(crate) fn base_named(&self, wrote: &str) -> Result<String, String> {
        let wrote = wrote.trim();
        if let Some(b) = self
            .bases
            .iter()
            .find(|b| b.as_str() == wrote)
            .or_else(|| self.bases.iter().find(|b| b.eq_ignore_ascii_case(wrote)))
        {
            return Ok(b.clone());
        }
        match (self.bases.as_slice(), wrote) {
            ([only], _) => Ok(only.clone()),
            ([], _) => Ok(String::new()),
            (_, "") => Err("지식 묶음을 고르지 않았습니다. 카드에서 고르세요.".to_string()),
            _ => Err(format!(
                "지식 묶음 '{wrote}'이 없습니다. 카드에서 고르세요."
            )),
        }
    }
}

/// The modes a plan may use under `env`, one line each, and the line naming those the
/// settings cannot run (empty: all can).
pub(crate) fn mode_lines(env: &PlanEnv) -> (String, String) {
    let modes: Vec<String> = MODE_GUIDE
        .iter()
        .filter(|(k, _)| parse_mode_key(k).is_some_and(|m| env.unavailable_reason(m).is_none()))
        .map(|(k, what)| format!("  - {k}: {what}"))
        .collect();
    let off: Vec<String> = env
        .unavailable
        .iter()
        .filter_map(|(m, why)| mode_key(*m).map(|k| format!("{k} ({why})")))
        .collect();
    let off = if off.is_empty() {
        String::new()
    } else {
        format!(
            "- Not available with the current settings, never use: {}.\n",
            off.join(", ")
        )
    };
    (modes.join("\n"), off)
}

/// The line naming the knowledge bases a node may search (empty: there is none).
fn base_line(env: &PlanEnv) -> String {
    if env.bases.is_empty() {
        return String::new();
    }
    format!(
        "- knowledge is \"\" except on knowledge and knowledge_answer nodes, which name one of \
         these bases exactly: {}.\n",
        env.bases.join(", ")
    )
}

/// JSON Schema of one planned node. Every field is required and nothing else is allowed:
/// the shape the providers' schema modes accept.
fn node_schema(
    modes: &[&str],
    skills: serde_json::Value,
    existing: serde_json::Value,
    knowledge: serde_json::Value,
) -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "title": {"type": "string"},
            "prompt": {"type": "string"},
            "mode": {"type": "string", "enum": modes},
            "inputs": {"type": "array", "items": {"type": "integer"}},
            "system": {"type": "string"},
            "pass_score": {"type": "number"},
            "retries": {"type": "integer"},
            "branch": {"type": "string"},
            "skills": skills,
            "memo": {"type": "string"},
            "knowledge": knowledge,
            "existing_inputs": existing.clone(),
            "feeds": existing
        },
        "required": ["title", "prompt", "mode", "inputs", "system", "pass_score",
                     "retries", "branch", "skills", "memo", "knowledge", "existing_inputs",
                     "feeds"],
        "additionalProperties": false
    })
}

/// `node_schema` with nothing of this canvas or these settings in it (no ids, no names, every
/// mode). A provider compiles a schema the first time it sees it: one that changed with
/// every card would be compiled for every message.
pub(crate) fn any_node_schema() -> serde_json::Value {
    let modes = PlanEnv::default().allowed_keys();
    let words = serde_json::json!({"type": "array", "items": {"type": "string"}});
    let ids = serde_json::json!({"type": "array", "items": {"type": "integer"}});
    let text = serde_json::json!({"type": "string"});
    let mut node = node_schema(&modes, words, ids, text.clone());
    // Who makes it. With no place for that, a model only said that the new node was read by
    // ElevenLabs (12-24, two local ones in three of three flows).
    node["properties"]["provider"] = text;
    if let Some(required) = node["required"].as_array_mut() {
        required.push("provider".into());
    }
    node
}

/// Nodes as a model wrote them (one JSON object each), read and repaired as a plan's are.
/// What was repaired goes to `warnings` (Korean, for the person).
pub(crate) fn nodes_from(
    values: &[serde_json::Value],
    env: &PlanEnv,
    warnings: &mut Vec<String>,
) -> Vec<BlueprintNode> {
    repair_nodes(values.iter().map(raw_node).collect(), 0, env, warnings)
}

/// JSON Schema of a plan, sent so providers that can enforce one (Claude, Gemini) return a
/// plan that parses. All fields required, nothing else allowed: the shape those schema
/// modes accept. `skills` names the skills a node may attach (an empty list allows none).
#[cfg(test)]
pub(crate) fn plan_schema_with(skills: &[String]) -> serde_json::Value {
    plan_schema(skills, &PlanEnv::default())
}

/// `plan_schema_with`, limited to the modes and canvas nodes of `env`.
///
/// No `maxItems`: Claude's structured outputs refuse array bounds other than
/// `minItems` 0/1 (HTTP 400). An empty list is left open here and held to [] by the
/// instructions and the repair (`known`, skills checked when applied).
pub(crate) fn plan_schema(skills: &[String], env: &PlanEnv) -> serde_json::Value {
    let skill_items = if skills.is_empty() {
        serde_json::json!({"type": "array", "items": {"type": "string"}})
    } else {
        serde_json::json!({"type": "array", "items": {"type": "string", "enum": skills}})
    };
    let existing_items = if env.existing.is_empty() {
        serde_json::json!({"type": "array", "items": {"type": "integer"}})
    } else {
        let ids: Vec<usize> = env.existing.iter().map(|e| e.id).collect();
        serde_json::json!({"type": "array", "items": {"type": "integer", "enum": ids}})
    };
    let knowledge = if env.bases.is_empty() {
        serde_json::json!({"type": "string"})
    } else {
        let names: Vec<&str> = std::iter::once("")
            .chain(env.bases.iter().map(String::as_str))
            .collect();
        serde_json::json!({"type": "string", "enum": names})
    };
    serde_json::json!({
        "type": "object",
        "properties": {
            "title": {"type": "string"},
            "nodes": {
                "type": "array",
                "items": node_schema(&env.allowed_keys(), skill_items, existing_items, knowledge)
            }
        },
        "required": ["title", "nodes"],
        "additionalProperties": false
    })
}

/// System instructions for plan requests, every mode available. Pins output to JSON only.
#[cfg(test)]
pub(crate) fn plan_system_prompt() -> String {
    plan_system_prompt_for(&PlanEnv::default())
}

/// System instructions for plan requests under `env`.
pub(crate) fn plan_system_prompt_for(env: &PlanEnv) -> String {
    let schema = r#"{"title":"pipeline name","nodes":[{"title":"short","prompt":"full runnable instruction","mode":"key","inputs":[0],"system":"","pass_score":0,"retries":0,"branch":"","skills":[],"memo":"one line: what this node does","knowledge":"","existing_inputs":[],"feeds":[]}]}"#;
    let (modes, off) = mode_lines(env);
    let bases = base_line(env);
    let existing = if env.existing.is_empty() {
        "- existing_inputs and feeds are always [].\n".to_string()
    } else {
        let list: Vec<String> = env
            .existing
            .iter()
            .map(|e| {
                format!(
                    "  - {}: {} ({}) — {}",
                    e.id,
                    e.title,
                    mode_name(e.mode),
                    e.gist
                )
            })
            .collect();
        format!(
            "- The canvas already has these nodes (id: title (mode) — prompt start):\n{}\n  \
             Extend them: a new node lists the ids it reads in existing_inputs and the ids that \
             should read it in feeds (to insert a step between A and B: existing_inputs [A], \
             feeds [B]). Use [] when it connects to none of them.\n",
            list.join("\n")
        )
    };
    format!(
        "You are a pipeline planner for a node-canvas app. Output ONLY a JSON object, no fences, no prose.\n\
         Schema: {schema}\n\
         Rules:\n\
         - As many nodes as the job needs (no upper limit), unless the request gives a count.\n\
         - Asked for one node per item (a chapter, a day, an era), each node is about one item: \
         its title and its prompt name the item. No steps that would only list, split or \
         collect the items, unless the request wants them.\n\
         - With more than {BATCH_NODES} nodes in the pipeline, keep each prompt under 600 chars.\n\
         - title (pipeline) <= 30 chars names the whole pipeline.\n\
         - inputs are 0-based indices this node reads; only SMALLER indices (first node: []).\n\
         - node title <= 20 chars; prompt is the complete instruction (<= 1500 chars); system is \"\" unless a role helps; memo is one short line telling a person what the node does.\n\
         - mode is one of:\n{modes}\n\
         {off}\
         {bases}\
         {existing}\
         - Write the titles, prompts and memos in the same language as the user description.",
    )
}

fn default_mode_key() -> String {
    "normal".to_string()
}

/// A planner answer as read, before repair. Written back out by `plan_to_json`.
#[derive(Debug, Default, serde::Serialize)]
struct RawPlan {
    title: String,
    nodes: Vec<RawNode>,
}

#[derive(Debug, Default, serde::Serialize)]
struct RawNode {
    title: String,
    prompt: String,
    mode: String,
    inputs: Vec<usize>,
    system: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    /// A judge's pass score and the rounds it may send its inputs back (0: none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pass_score: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retries: Option<u32>,
    branch: String,
    skills: Vec<String>,
    memo: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    knowledge: String,
    existing_inputs: Vec<usize>,
    feeds: Vec<usize>,
    /// What reading it dropped (Korean, numbered when the node's place is final).
    #[serde(skip)]
    issues: Vec<String>,
}

/// One checked plan. inputs are indices within the plan.
#[derive(Clone, Debug, Default)]
pub(crate) struct BlueprintPlan {
    /// Name of the whole pipeline (the group frame's title).
    pub(crate) title: String,
    pub(crate) nodes: Vec<BlueprintNode>,
    /// What was repaired, and what may not run as planned (Korean, shown to the person).
    pub(crate) warnings: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct BlueprintNode {
    pub(crate) title: String,
    pub(crate) prompt: String,
    pub(crate) mode: NodeMode,
    pub(crate) inputs: Vec<usize>,
    pub(crate) system: String,
    pub(crate) model: Option<String>,
    pub(crate) temperature: Option<f32>,
    pub(crate) max_tokens: Option<u32>,
    /// A judge's pass score (1–10): below it, its inputs run again with its feedback.
    pub(crate) pass_score: Option<f32>,
    /// How many times a judge with a pass score sends its inputs back (1–20).
    pub(crate) retries: Option<u32>,
    /// Branch name this node runs on when one of its inputs is a branch node.
    pub(crate) branch: Option<String>,
    /// Skills the plan attached (checked against the approved ones when applied).
    pub(crate) skills: Vec<String>,
    /// One line for the person: what the node does (goes to the node's memo).
    pub(crate) memo: String,
    /// The knowledge base a knowledge node searches (empty: none named).
    pub(crate) knowledge: String,
    /// Canvas nodes (ids) this node reads.
    pub(crate) existing_inputs: Vec<usize>,
    /// Canvas nodes (ids) that read this node.
    pub(crate) feeds: Vec<usize>,
    /// Its place in the list it was read from: `order_part` can move it.
    pub(crate) written: usize,
}

impl BlueprintNode {
    /// As `PromptNode::needs_prompt`: with a title for a prompt, an audio node said that
    /// before what it was to read.
    pub(crate) fn needs_prompt(&self) -> bool {
        let reads = !(self.inputs.is_empty() && self.existing_inputs.is_empty());
        self.mode.needs_prompt() && !(self.mode == NodeMode::Audio && reads)
    }
}

/// Request text for a one-request plan: exactly `count` nodes, or as many as the job needs.
pub(crate) fn plan_request(desc: &str, count: Option<usize>) -> String {
    match count {
        Some(n) => format!("{desc}\n\n[Make exactly {n} nodes.]"),
        None => desc.to_string(),
    }
}

/// Request text for revising `plan` as the person asks.
pub(crate) fn revise_request(desc: &str, plan: &BlueprintPlan, feedback: &str) -> String {
    format!(
        "{desc}\n\n[Current plan:\n{}\n\nChange request:\n{feedback}\n\nReturn the complete \
         revised plan (every node, not only the changed ones).]",
        plan_to_json(plan)
    )
}

/// Request text after an answer that could not be used: the same request plus the reason.
pub(crate) fn retry_request(prompt: &str, error: &str) -> String {
    format!(
        "{prompt}\n\n[Your previous answer could not be used: {error}. Return the whole plan \
         again as one valid JSON object.]"
    )
}

/// Response budget for a second try: more room, since a cut-off answer is the usual cause.
pub(crate) fn retry_max_tokens(first: u32) -> u32 {
    first.saturating_mul(2).clamp(first, 16000)
}

/// Nodes listed in full in a part's request; earlier ones by number and title only, so the
/// request stays short however long the plan gets.
const RECENT_IN_FULL: usize = 30;

/// Request text for the next part of a `total`-node plan, `done` being the nodes made so
/// far. Returns the text and how many nodes this part asks for. `retry` carries why the
/// last answer for this part could not be used.
pub(crate) fn batch_request(
    desc: &str,
    total: usize,
    done: &[BlueprintNode],
    retry: Option<&str>,
) -> (String, usize) {
    let start = done.len();
    let want = total.saturating_sub(start).clamp(1, BATCH_NODES);
    let end = start + want - 1;
    let made = if done.is_empty() {
        "none yet".to_string()
    } else {
        let full_from = done.len().saturating_sub(RECENT_IN_FULL);
        done.iter()
            .enumerate()
            .map(|(i, n)| {
                let title: String = n.title.chars().take(30).collect();
                if i < full_from {
                    format!("{i}. {title}")
                } else {
                    let gist: String = n.prompt.chars().take(80).collect();
                    format!(
                        "{i}. {title} ({}) inputs {:?}: {}",
                        mode_name(n.mode),
                        n.inputs,
                        gist.replace('\n', " ")
                    )
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let again = match retry {
        Some(e) => format!(
            "\n\nYour previous answer for this part could not be used: {e}. Return ONLY nodes \
             {start} to {end} again, as one valid JSON object."
        ),
        None => String::new(),
    };
    let text = format!(
        "{desc}\n\n[This pipeline has exactly {total} nodes, numbered 0 to {last}. It is built in \
         parts.\nNodes already made:\n{made}\n\nNow output ONLY nodes {start} to {end} ({want} \
         nodes) as {{\"title\":\"...\",\"nodes\":[...]}}. Their \"inputs\" use these global \
         numbers and may refer to any earlier node, including the ones above.{again}]",
        last = total.saturating_sub(1),
    );
    (text, want)
}

/// A plan being built in parts: what every part's request shares, and the nodes so far.
pub(crate) struct BlueprintBatch {
    pub(crate) desc: String,
    pub(crate) system: String,
    pub(crate) skills: Vec<String>,
    pub(crate) env: PlanEnv,
    pub(crate) total: usize,
    pub(crate) title: String,
    pub(crate) done: Vec<BlueprintNode>,
    pub(crate) warnings: Vec<String>,
    /// Nodes the request in flight asks for.
    pub(crate) want: usize,
    /// The part in flight is a second try (a part that fails twice ends the build).
    pub(crate) retried: bool,
    /// Why the last answer could not be used (sent along with the second try).
    pub(crate) last_error: Option<String>,
}

impl BlueprintBatch {
    /// The finished plan, checked as a whole.
    pub(crate) fn finish(self) -> BlueprintPlan {
        let mut plan = BlueprintPlan {
            title: self.title,
            nodes: self.done,
            warnings: self.warnings,
        };
        let lint = check_plan(&plan, &self.env);
        plan.warnings.extend(lint);
        plan
    }
}

/// Extracts JSON from the LLM response and builds a checked plan (every mode allowed).
#[cfg(test)]
pub(crate) fn parse_plan(text: &str) -> Result<BlueprintPlan, String> {
    parse_plan_with(text, &PlanEnv::default())
}

/// `parse_plan` under `env`. Only an answer with no usable JSON or no nodes fails; anything
/// else is repaired and noted in the plan's warnings.
pub(crate) fn parse_plan_with(text: &str, env: &PlanEnv) -> Result<BlueprintPlan, String> {
    let raw = parse_raw(text)?;
    let mut warnings = Vec::new();
    let nodes = repair_nodes(raw.nodes, 0, env, &mut warnings);
    let mut plan = BlueprintPlan {
        title: cap(raw.title.trim(), 40),
        nodes,
        warnings,
    };
    let lint = check_plan(&plan, env);
    plan.warnings.extend(lint);
    Ok(plan)
}

/// One part of a plan built in parts: the nodes numbered from `offset`, at most `want` of
/// them. Inputs use plan-wide numbers. An answer that repeats the whole plan so far (nodes
/// from 0) has its part cut out of it; extra nodes past the part are dropped. Returns the
/// part's pipeline title and its nodes; repairs go to `warnings`.
pub(crate) fn parse_batch(
    text: &str,
    offset: usize,
    want: usize,
    env: &PlanEnv,
    warnings: &mut Vec<String>,
) -> Result<(String, Vec<BlueprintNode>), String> {
    let mut raw = parse_raw(text)?;
    if offset > 0 && raw.nodes.len() >= offset + want {
        raw.nodes.drain(..offset);
    }
    raw.nodes.truncate(want);
    let nodes = repair_nodes(raw.nodes, offset, env, warnings);
    Ok((cap(raw.title.trim(), 40), nodes))
}

/// Text of a field: strings as they are, numbers and booleans written out, anything else
/// (missing, null, lists) empty.
pub(crate) fn text_of(v: Option<&serde_json::Value>) -> String {
    match v {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        Some(serde_json::Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// A node number or id: a non-negative whole number, also written as `3.0` or `"3"`.
pub(crate) fn index_of(v: &serde_json::Value) -> Option<usize> {
    match v {
        serde_json::Value::Number(n) => n.as_u64().map(|u| u as usize).or_else(|| {
            n.as_f64()
                .filter(|f| *f >= 0.0 && f.fract() == 0.0 && *f < 1e12)
                .map(|f| f as usize)
        }),
        serde_json::Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// A list of node numbers or ids; a lone number counts as a list of one. Entries that are
/// no number are dropped and counted in `bad`.
pub(crate) fn indices_of(v: Option<&serde_json::Value>, bad: &mut usize) -> Vec<usize> {
    match v {
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(|x| {
                let i = index_of(x);
                if i.is_none() {
                    *bad += 1;
                }
                i
            })
            .collect(),
        Some(serde_json::Value::Null) | None => Vec::new(),
        Some(x) => match index_of(x) {
            Some(i) => vec![i],
            None => {
                *bad += 1;
                Vec::new()
            }
        },
    }
}

fn number_of(v: Option<&serde_json::Value>) -> Option<f64> {
    match v? {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Reads one node leniently: models without schema enforcement send `null`, numbers as
/// text, `-1` and the like. What cannot be used is dropped and noted, never fatal.
fn raw_node(v: &serde_json::Value) -> RawNode {
    let mut issues = Vec::new();
    let Some(obj) = v.as_object() else {
        return RawNode {
            mode: default_mode_key(),
            issues: vec!["노드 형식이 아니라 빈 노드로 읽었습니다.".to_string()],
            ..Default::default()
        };
    };
    let mut bad = 0;
    let inputs = indices_of(obj.get("inputs"), &mut bad);
    if bad > 0 {
        issues.push(format!("숫자가 아닌 입력 {bad}개를 뺐습니다."));
    }
    let mut bad = 0;
    let existing_inputs = indices_of(obj.get("existing_inputs"), &mut bad);
    let feeds = indices_of(obj.get("feeds"), &mut bad);
    if bad > 0 {
        issues.push(format!("숫자가 아닌 캔버스 연결 {bad}개를 뺐습니다."));
    }
    let mode = match text_of(obj.get("mode")) {
        m if m.trim().is_empty() => default_mode_key(),
        m => m,
    };
    let skills = match obj.get("skills") {
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(|s| s.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    };
    let model = Some(text_of(obj.get("model"))).filter(|m| !m.trim().is_empty());
    RawNode {
        title: text_of(obj.get("title")),
        prompt: text_of(obj.get("prompt")),
        mode,
        inputs,
        system: text_of(obj.get("system")),
        model,
        temperature: number_of(obj.get("temperature")).map(|t| t as f32),
        max_tokens: number_of(obj.get("max_tokens"))
            .filter(|m| m.is_finite() && *m >= 0.0)
            .map(|m| m.min(u32::MAX as f64) as u32),
        pass_score: number_of(obj.get("pass_score"))
            .filter(|p| p.is_finite() && *p > 0.0)
            .map(|p| p.min(10.0) as f32),
        retries: number_of(obj.get("retries"))
            .filter(|r| r.is_finite() && *r >= 1.0)
            .map(|r| r.min(20.0) as u32),
        branch: text_of(obj.get("branch")),
        skills,
        memo: text_of(obj.get("memo")),
        knowledge: text_of(obj.get("knowledge")),
        existing_inputs,
        feeds,
        issues,
    }
}

fn parse_raw(text: &str) -> Result<RawPlan, String> {
    let json = extract_json(text)?;
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("설계 JSON을 읽지 못했습니다: {e}"))?;
    let nodes = match value.get("nodes") {
        Some(serde_json::Value::Array(items)) => items.iter().map(raw_node).collect::<Vec<_>>(),
        _ => return Err("설계 JSON에 nodes 목록이 없습니다.".to_string()),
    };
    if nodes.is_empty() {
        return Err("노드가 없습니다. 설명을 더 구체적으로 쓰세요.".to_string());
    }
    Ok(RawPlan {
        title: text_of(value.get("title")),
        nodes,
    })
}

/// Turns raw nodes numbered from `offset` into plan nodes, repairing what breaks a rule:
/// unknown modes become plain, links to itself or past the end are dropped, nodes reading
/// later ones are moved after them (a link closing a loop is dropped), out-of-range
/// settings are clamped, unknown canvas ids are dropped, a canvas node is not both read and
/// fed (that would be a loop), empty titles are numbered and empty prompts take the title.
/// Warnings name nodes by their final number.
fn repair_nodes(
    raw: Vec<RawNode>,
    offset: usize,
    env: &PlanEnv,
    warnings: &mut Vec<String>,
) -> Vec<BlueprintNode> {
    let total = offset + raw.len();
    // (index within the part before ordering, what happened)
    let mut notes: Vec<(usize, String)> = Vec::new();
    let mut nodes = Vec::with_capacity(raw.len());
    for (k, r) in raw.into_iter().enumerate() {
        let i = offset + k;
        notes.extend(r.issues.iter().map(|s| (k, s.clone())));
        let mode = parse_mode_key(&r.mode).unwrap_or_else(|| {
            notes.push((
                k,
                format!("모드 '{}'를 몰라 일반 모드로 바꿨습니다.", r.mode.trim()),
            ));
            NodeMode::Normal
        });
        let mut inputs = Vec::with_capacity(r.inputs.len());
        for src in r.inputs {
            if src == i {
                notes.push((k, "자기 자신을 가리키는 입력을 뺐습니다.".to_string()));
            } else if src >= total {
                notes.push((k, format!("범위를 벗어난 입력 {src}번을 뺐습니다.")));
            } else if !inputs.contains(&src) {
                inputs.push(src);
            }
        }
        let temperature = match r.temperature {
            Some(t) if !t.is_finite() => None,
            Some(t) if !(0.0..=2.0).contains(&t) => {
                notes.push((k, format!("온도 {t}를 0~2 안으로 맞췄습니다.")));
                Some(t.clamp(0.0, 2.0))
            }
            t => t,
        };
        let mut known = |ids: Vec<usize>, what: &str| -> Vec<usize> {
            let mut kept = Vec::new();
            for id in ids {
                if !env.has_existing(id) {
                    notes.push((k, format!("캔버스에 없는 노드 {id}번 {what}을 뺐습니다.")));
                } else if !kept.contains(&id) {
                    kept.push(id);
                }
            }
            kept
        };
        let existing_inputs = known(r.existing_inputs, "입력");
        let mut feeds = known(r.feeds, "연결");
        // Reading a canvas node and feeding it back would make a loop on the canvas.
        let before = feeds.len();
        feeds.retain(|f| !existing_inputs.contains(f));
        if feeds.len() != before {
            notes.push((
                k,
                "읽는 캔버스 노드로 다시 보내면 순환이 생겨 그 연결을 뺐습니다.".to_string(),
            ));
        }
        let knowledge = if matches!(mode, NodeMode::Knowledge | NodeMode::KnowledgeAnswer) {
            env.base_named(&r.knowledge).unwrap_or_else(|why| {
                notes.push((k, why));
                String::new()
            })
        } else {
            String::new()
        };
        nodes.push(BlueprintNode {
            title: cap(r.title.trim(), 60),
            prompt: cap(r.prompt.trim(), 8000),
            mode,
            inputs,
            system: cap(r.system.trim(), 4000),
            model: r.model.as_deref().map(str::trim).map(|s| cap(s, 120)),
            temperature,
            max_tokens: r.max_tokens.filter(|m| *m > 0),
            // Only a judge has a pass score; one without tries gets the app's default.
            pass_score: r.pass_score.filter(|_| mode == NodeMode::Judge),
            retries: r
                .retries
                .filter(|_| mode == NodeMode::Judge && r.pass_score.is_some()),
            branch: Some(r.branch.trim())
                .filter(|b| !b.is_empty())
                .map(|b| cap(b, 60)),
            skills: r.skills.into_iter().take(4).collect(),
            memo: cap(r.memo.trim(), 300),
            knowledge,
            existing_inputs,
            feeds,
            written: i,
        });
    }
    let Ordered {
        mut nodes,
        pos,
        notes: loop_notes,
        reordered,
    } = order_part(nodes, offset);
    notes.extend(loop_notes);
    // Final numbers: notes move with their nodes, then titles and prompts are filled in.
    let mut numbered: Vec<(usize, String)> = notes.into_iter().map(|(k, s)| (pos[k], s)).collect();
    for (k, node) in nodes.iter_mut().enumerate() {
        if node.title.is_empty() {
            node.title = format!("프롬프트 {}", offset + k + 1);
        }
        if node.prompt.is_empty() && node.needs_prompt() {
            numbered.push((k, "프롬프트가 비어 제목으로 채웠습니다.".to_string()));
            node.prompt = node.title.clone();
        }
    }
    numbered.sort_by_key(|(k, _)| *k);
    for (k, what) in numbered {
        warnings.push(format!(
            "{}번 노드 '{}': {what}",
            offset + k + 1,
            nodes[k].title
        ));
    }
    if reordered {
        warnings.push("뒤 노드를 입력으로 가리키는 노드가 있어 순서를 바꿨습니다.".to_string());
    }
    nodes
}

/// Puts the nodes of one part (numbered from `offset`) in an order where each reads only
/// earlier nodes, keeping the given order where it already does. A link that closes a loop
/// is dropped. Iterative, so a long imported plan cannot run out of stack.
///
/// Returns the nodes in order, `pos[old] = new` within the part, notes on dropped links
/// (by old index), and whether the order changed.
fn order_part(mut nodes: Vec<BlueprintNode>, offset: usize) -> Ordered {
    let n = nodes.len();
    // 0 = not seen, 1 = on the current path, 2 = placed.
    let mut state = vec![0u8; n];
    let mut order = Vec::with_capacity(n);
    let mut notes = Vec::new();
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for root in 0..n {
        if state[root] != 0 {
            continue;
        }
        state[root] = 1;
        stack.push((root, 0));
        while let Some(&(v, k)) = stack.last() {
            if k < nodes[v].inputs.len() {
                let src = nodes[v].inputs[k];
                let next = match src.checked_sub(offset).filter(|u| *u < n) {
                    // A node of an earlier part: already placed.
                    None => k + 1,
                    Some(u) => match state[u] {
                        1 => {
                            nodes[v].inputs.remove(k);
                            notes.push((v, "순환 연결을 끊었습니다.".to_string()));
                            k
                        }
                        0 => {
                            state[u] = 1;
                            if let Some(top) = stack.last_mut() {
                                top.1 = k + 1;
                            }
                            stack.push((u, 0));
                            continue;
                        }
                        _ => k + 1,
                    },
                };
                if let Some(top) = stack.last_mut() {
                    top.1 = next;
                }
            } else {
                state[v] = 2;
                order.push(v);
                stack.pop();
            }
        }
    }
    let reordered = order.iter().enumerate().any(|(k, v)| k != *v);
    let mut pos = vec![0usize; n];
    for (new, old) in order.iter().enumerate() {
        pos[*old] = new;
    }
    if !reordered {
        return Ordered {
            nodes,
            pos,
            notes,
            reordered: false,
        };
    }
    let mut slots: Vec<Option<BlueprintNode>> = nodes.into_iter().map(Some).collect();
    let ordered = order
        .iter()
        .map(|old| {
            let mut node = slots[*old].take().unwrap_or_default();
            for src in node.inputs.iter_mut() {
                if let Some(u) = src.checked_sub(offset).filter(|u| *u < n) {
                    *src = offset + pos[u];
                }
            }
            node
        })
        .collect();
    Ordered {
        nodes: ordered,
        pos,
        notes,
        reordered: true,
    }
}

/// What `order_part` returns.
struct Ordered {
    nodes: Vec<BlueprintNode>,
    /// `pos[old] = new` within the part.
    pos: Vec<usize>,
    /// Dropped links, by old index.
    notes: Vec<(usize, String)>,
    reordered: bool,
}

/// What may not run as planned (Korean, for the person): modes the settings cannot run,
/// judges with fewer than two inputs and no pass score, maps without {{item}}, branches
/// without rules, templates reading inputs without placeholders, branch labels no branch
/// has, unconnected nodes.
pub(crate) fn check_plan(plan: &BlueprintPlan, env: &PlanEnv) -> Vec<String> {
    let mut out = Vec::new();
    let n = plan.nodes.len();
    let mut read = vec![false; n];
    for node in &plan.nodes {
        for &src in &node.inputs {
            if let Some(r) = read.get_mut(src) {
                *r = true;
            }
        }
    }
    for (i, node) in plan.nodes.iter().enumerate() {
        let tag = format!("{}번 노드 '{}'", i + 1, node.title);
        if let Some(why) = env.unavailable_reason(node.mode) {
            out.push(format!(
                "{tag}: {} 모드는 지금 설정으로 실행할 수 없습니다 ({why}).",
                node.mode.label()
            ));
        }
        let ins = node.inputs.len() + node.existing_inputs.len();
        match node.mode {
            // With a pass score one input is enough: it is scored and sent back to rewrite.
            NodeMode::Judge if ins < 2 && node.pass_score.is_none() => out.push(format!(
                "{tag}: 평가는 입력이 둘 이상이어야 비교할 수 있습니다."
            )),
            NodeMode::Map if !node.prompt.contains("{{item}}") => {
                out.push(format!("{tag}: 반복 프롬프트에 {{{{item}}}}이 없습니다."))
            }
            NodeMode::Branch if crate::exec::branch_names(&node.prompt).is_empty() => {
                out.push(format!("{tag}: 가지 규칙이 없습니다."))
            }
            // A template with no input is a fixed text the plan starts from (an example).
            NodeMode::Template if ins > 0 && !node.prompt.contains("{{") => {
                out.push(format!("{tag}: 템플릿에 {{{{…}}}} 자리가 없습니다."))
            }
            _ => {}
        }
        if let Some(b) = &node.branch {
            let branches: Vec<&BlueprintNode> = node
                .inputs
                .iter()
                .filter_map(|s| plan.nodes.get(*s))
                .filter(|s| s.mode == NodeMode::Branch)
                .collect();
            // A branch node on the canvas: its rules are not here to check the name against.
            let canvas_branch = node.existing_inputs.iter().any(|id| {
                env.existing
                    .iter()
                    .any(|e| e.id == *id && e.mode == NodeMode::Branch)
            });
            if branches.is_empty() && !canvas_branch {
                out.push(format!(
                    "{tag}: 가지 '{b}'를 붙였지만 입력에 조건 분기 노드가 없습니다."
                ));
            } else if !branches.is_empty()
                && !canvas_branch
                && !branches
                    .iter()
                    .any(|s| crate::exec::branch_names(&s.prompt).contains(b))
            {
                out.push(format!("{tag}: 가지 '{b}'가 분기 규칙에 없습니다."));
            }
        }
        if n > 1 && ins == 0 && !read[i] && node.feeds.is_empty() {
            out.push(format!("{tag}: 다른 노드와 연결되지 않았습니다."));
        }
    }
    out
}

/// The plan as plan JSON (what the planner returns), for revising, saving and exporting.
pub(crate) fn plan_to_json(plan: &BlueprintPlan) -> String {
    let raw = RawPlan {
        title: plan.title.clone(),
        nodes: plan
            .nodes
            .iter()
            .map(|n| RawNode {
                title: n.title.clone(),
                prompt: n.prompt.clone(),
                mode: mode_key(n.mode).unwrap_or("normal").to_string(),
                inputs: n.inputs.clone(),
                system: n.system.clone(),
                model: n.model.clone(),
                temperature: n.temperature,
                max_tokens: n.max_tokens,
                pass_score: n.pass_score,
                retries: n.retries,
                branch: n.branch.clone().unwrap_or_default(),
                skills: n.skills.clone(),
                memo: n.memo.clone(),
                knowledge: n.knowledge.clone(),
                existing_inputs: n.existing_inputs.clone(),
                feeds: n.feeds.clone(),
                issues: Vec::new(),
            })
            .collect(),
    };
    serde_json::to_string_pretty(&raw).unwrap_or_default()
}

/// The plan without its links to canvas nodes: a saved or exported plan must not wire
/// itself to whatever nodes happen to have those ids on another canvas.
pub(crate) fn without_canvas_links(plan: &BlueprintPlan) -> BlueprintPlan {
    let mut plan = plan.clone();
    for node in &mut plan.nodes {
        node.existing_inputs.clear();
        node.feeds.clear();
    }
    plan
}

/// The plan without the nodes `keep` leaves out. A kept node that read a left-out node
/// reads what that node read instead, so the chain stays connected; a left-out node that
/// ran on a branch passes that branch name on, so what it gated stays gated. One pass
/// (inputs point only backwards), so any number of left-out nodes stays quick.
pub(crate) fn keep_only(plan: &BlueprintPlan, keep: &[bool]) -> BlueprintPlan {
    let n = plan.nodes.len();
    let kept = |i: usize| keep.get(i).copied().unwrap_or(true);
    let mut new_index = vec![None; n];
    let mut next = 0;
    for (i, slot) in new_index.iter_mut().enumerate() {
        if kept(i) {
            *slot = Some(next);
            next += 1;
        }
    }
    // What each node stands for when read: itself if kept, else what it read (resolved).
    let mut resolved: Vec<Vec<usize>> = vec![Vec::new(); n];
    // The branch a left-out node ran on (its own, or one passed on to it).
    let mut carried: Vec<Option<String>> = vec![None; n];
    // The canvas's nodes a left-out node read (its own, or passed on to it), and those it
    // fed: whoever stands for it does (12-27, B14).
    let mut read: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut fed: Vec<Vec<usize>> = vec![Vec::new(); n];
    let add = |to: &mut Vec<usize>, more: &[usize]| {
        for id in more {
            if !to.contains(id) {
                to.push(*id);
            }
        }
    };
    for i in 0..n {
        if kept(i) {
            resolved[i] = vec![i];
            continue;
        }
        let node = &plan.nodes[i];
        let mut srcs: Vec<usize> = Vec::new();
        for &s in node.inputs.iter().filter(|s| **s < i) {
            for &r in &resolved[s] {
                if !srcs.contains(&r) {
                    srcs.push(r);
                }
            }
        }
        read[i] = node.existing_inputs.clone();
        for &s in node.inputs.iter().filter(|s| **s < i && !kept(**s)) {
            let above = read[s].clone();
            add(&mut read[i], &above);
        }
        for &r in &srcs {
            add(&mut fed[r], &node.feeds);
        }
        resolved[i] = srcs;
        carried[i] = node.branch.clone().or_else(|| {
            node.inputs
                .iter()
                .filter(|s| **s < i)
                .find_map(|s| carried[*s].clone())
        });
    }
    let mut warnings = Vec::new();
    let mut nodes = Vec::with_capacity(next);
    for (i, node) in plan.nodes.iter().enumerate() {
        if !kept(i) {
            continue;
        }
        let mut node = node.clone();
        // A label on a branch node that is left out no longer names anything.
        if node
            .inputs
            .iter()
            .any(|s| !kept(*s) && plan.nodes[*s].mode == NodeMode::Branch)
        {
            node.branch = None;
        }
        for &s in node.inputs.iter().filter(|s| !kept(**s)) {
            if let Some(label) = &carried[s] {
                match &node.branch {
                    None => node.branch = Some(label.clone()),
                    Some(own) if own != label => warnings.push(format!(
                        "{}번 노드 '{}': 뺀 노드의 가지 '{label}' 대신 '{own}'을 씁니다.",
                        new_index[i].unwrap_or(0) + 1,
                        node.title
                    )),
                    _ => {}
                }
            }
        }
        let mut srcs: Vec<usize> = Vec::new();
        for &s in node.inputs.iter().filter(|s| **s < i) {
            for &r in &resolved[s] {
                if !srcs.contains(&r) {
                    srcs.push(r);
                }
            }
        }
        for &s in node.inputs.iter().filter(|s| **s < i && !kept(**s)) {
            add(&mut node.existing_inputs, &read[s]);
        }
        add(&mut node.feeds, &fed[i]);
        // Read and fed at once would be a loop.
        node.feeds.retain(|id| !node.existing_inputs.contains(id));
        node.inputs = srcs.into_iter().filter_map(|s| new_index[s]).collect();
        // What it was to read is left out.
        if node.prompt.is_empty() && node.needs_prompt() {
            node.prompt = node.title.clone();
        }
        nodes.push(node);
    }
    BlueprintPlan {
        title: plan.title.clone(),
        nodes,
        warnings,
    }
}

/// Card spacing of a laid-out plan (canvas units).
pub(crate) const COL_W: f32 = 380.0;
/// A fresh card's grid row: at 470 px the stacked cards of a column overlapped.
pub(crate) const ROW_H: f32 = crate::node::TILE_H;

/// Positions (relative to the plan's top-left) that follow the flow: each node one column
/// right of the furthest node it reads, stacked down within a column.
pub(crate) fn flow_layout(plan: &BlueprintPlan) -> Vec<[f32; 2]> {
    let mut depth = vec![0usize; plan.nodes.len()];
    let mut rows: Vec<usize> = Vec::new();
    let mut out = Vec::with_capacity(plan.nodes.len());
    for (i, node) in plan.nodes.iter().enumerate() {
        depth[i] = node
            .inputs
            .iter()
            .filter(|s| **s < i)
            .map(|s| depth[*s] + 1)
            .max()
            .unwrap_or(0);
        if rows.len() <= depth[i] {
            rows.resize(depth[i] + 1, 0);
        }
        out.push([depth[i] as f32 * COL_W, rows[depth[i]] as f32 * ROW_H]);
        rows[depth[i]] += 1;
    }
    out
}

/// A plan kept in the library.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct SavedBlueprint {
    pub(crate) name: String,
    /// Plan JSON (`plan_to_json`).
    pub(crate) plan: String,
    /// It came from a file: its nodes ask before they act.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) foreign: bool,
}

/// Where saved plans live: next to the canvas save file (`<save>.blueprints.json`, so each
/// test thread's own save file gets its own library too).
pub(crate) fn library_path() -> Option<std::path::PathBuf> {
    crate::store::store_path().map(|p| p.with_extension("blueprints.json"))
}

/// The saved plans. A missing file reads as none; an unreadable one is set aside first
/// (so the next save cannot overwrite the plans in it) and also reads as none.
pub(crate) fn load_library() -> Vec<SavedBlueprint> {
    let Some(path) = library_path() else {
        return Vec::new();
    };
    // A file that is there and cannot be read, or holds a broken letter, is no empty library:
    // the next save wrote over the plans in it (12-27, B20).
    let read = match std::fs::read(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(_) => None,
        Ok(bytes) => serde_json::from_slice(&bytes).ok(),
    };
    match read {
        Some(lib) => lib,
        None => {
            let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
            let _ = std::fs::rename(
                &path,
                path.with_extension(format!("unreadable-{stamp}.json")),
            );
            Vec::new()
        }
    }
}

/// Writes the library through a temporary file, so a failed write leaves the old one.
pub(crate) fn save_library(lib: &[SavedBlueprint]) -> Result<(), String> {
    let path = library_path().ok_or("저장 위치를 찾지 못했습니다")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(lib).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("blueprints.json.tmp");
    crate::runctl::write_through(&tmp, &json).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

/// A file name from a plan title: characters Windows refuses become '_'.
pub(crate) fn file_name_for(title: &str) -> String {
    let name: String = title
        .trim()
        .chars()
        .map(|c| {
            if c.is_control() || "\\/:*?\"<>|".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let name = name.trim_matches(['.', ' ']).to_string();
    if name.is_empty() {
        "blueprint".to_string()
    } else {
        name
    }
}

/// Cuts from the first `{` to the last `}` in the response. Tolerates fences and surrounding prose.
fn extract_json(text: &str) -> Result<&str, String> {
    let start = text
        .find('{')
        .ok_or_else(|| "JSON을 찾지 못했습니다. 다시 생성해 보세요.".to_string())?;
    let end = text
        .rfind('}')
        .ok_or_else(|| "JSON을 찾지 못했습니다. 다시 생성해 보세요.".to_string())?;
    if end < start {
        return Err("JSON을 찾지 못했습니다. 다시 생성해 보세요.".to_string());
    }
    Ok(&text[start..=end])
}

/// Truncates by character count (characters, not bytes).
fn cap(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    s.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO_CHAIN: &str = r#"{"nodes":[
        {"title":"요약","prompt":"핵심을 3줄로","mode":"summarize","inputs":[]},
        {"title":"번역","prompt":"영어로 번역","mode":"translate_en","inputs":[0],"temperature":0.3,"max_tokens":500}
    ]}"#;

    fn chain_json(range: std::ops::Range<usize>) -> String {
        let nodes: Vec<String> = range
            .map(|i| {
                let inputs = if i == 0 {
                    String::new()
                } else {
                    (i - 1).to_string()
                };
                format!(r#"{{"title":"t{i}","prompt":"p{i}","inputs":[{inputs}]}}"#)
            })
            .collect();
        format!(r#"{{"nodes":[{}]}}"#, nodes.join(","))
    }

    #[test]
    fn parses_chained_plan() {
        let plan = parse_plan(TWO_CHAIN).unwrap();
        assert_eq!(plan.nodes.len(), 2);
        assert_eq!(plan.nodes[0].mode, NodeMode::Summarize);
        assert_eq!(plan.nodes[1].mode, NodeMode::TranslateEn);
        assert_eq!(plan.nodes[1].inputs, vec![0]);
        assert_eq!(plan.nodes[1].temperature, Some(0.3));
        assert_eq!(plan.nodes[1].max_tokens, Some(500));
        assert!(plan.nodes[0].model.is_none());
        assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    }

    #[test]
    fn strips_fences_and_prose() {
        let wrapped = format!("물론이죠!\n```json\n{TWO_CHAIN}\n```\n위 설계를 쓰세요.");
        let plan = parse_plan(&wrapped).unwrap();
        assert_eq!(plan.nodes.len(), 2);
    }

    /// Only an answer without usable JSON or without nodes fails.
    #[test]
    fn unusable_answers_fail() {
        assert!(parse_plan("설계를 못 했습니다").is_err());
        assert!(parse_plan(r#"{"nodes":[]}"#).is_err());
        assert!(parse_plan(r#"{"nodes": oops}"#).is_err());
    }

    /// A broken rule is repaired and noted, not thrown away with the rest of the plan.
    #[test]
    fn repairs_instead_of_failing() {
        let bad = r#"{"nodes":[
            {"title":"a","prompt":"p","mode":"teleport","inputs":[0, 7]},
            {"title":"b","prompt":"","mode":"normal","inputs":[0],"temperature":5}
        ]}"#;
        let plan = parse_plan(bad).unwrap();
        assert_eq!(plan.nodes[0].mode, NodeMode::Normal);
        assert!(plan.nodes[0].inputs.is_empty());
        assert_eq!(plan.nodes[1].prompt, "b", "empty prompt takes the title");
        assert_eq!(plan.nodes[1].temperature, Some(2.0));
        let all = plan.warnings.join("\n");
        for word in ["teleport", "자기 자신", "범위", "프롬프트가 비어", "온도"] {
            assert!(all.contains(word), "{word} missing in {all}");
        }
    }

    /// A node reading a later one is moved after it; a loop loses the link closing it.
    #[test]
    fn reorders_forward_links_and_breaks_loops() {
        let fwd = r#"{"nodes":[
            {"title":"b","prompt":"q","inputs":[1]},
            {"title":"a","prompt":"p","inputs":[]}
        ]}"#;
        let plan = parse_plan(fwd).unwrap();
        assert_eq!(plan.nodes[0].title, "a");
        assert_eq!(plan.nodes[1].title, "b");
        assert_eq!(plan.nodes[1].inputs, vec![0]);
        assert!(plan.warnings.iter().any(|w| w.contains("순서")));
        let loop_ = r#"{"nodes":[
            {"title":"a","prompt":"p","inputs":[1]},
            {"title":"b","prompt":"q","inputs":[0]}
        ]}"#;
        let plan = parse_plan(loop_).unwrap();
        let links: usize = plan.nodes.iter().map(|n| n.inputs.len()).sum();
        assert_eq!(links, 1, "one link of the loop is kept");
        for (i, n) in plan.nodes.iter().enumerate() {
            assert!(n.inputs.iter().all(|s| *s < i));
        }
        assert!(plan.warnings.iter().any(|w| w.contains("순환")));
    }

    /// Checks: judge inputs, map {{item}}, branch rules and labels, templates, loose nodes,
    /// modes the settings cannot run.
    #[test]
    fn checks_what_may_not_run() {
        let plan = r#"{"nodes":[
            {"title":"분기","prompt":"","mode":"branch","inputs":[]},
            {"title":"평가","prompt":"기준","mode":"judge","inputs":[0],"branch":"없는가지"},
            {"title":"반복","prompt":"각 항목 요약","mode":"map","inputs":[1]},
            {"title":"틀","prompt":"그냥 글","mode":"template","inputs":[2]},
            {"title":"외톨이","prompt":"p","mode":"agent","inputs":[]}
        ]}"#;
        let env = PlanEnv {
            unavailable: vec![(NodeMode::Agent, "no MCP server")],
            ..Default::default()
        };
        let all = parse_plan_with(plan, &env).unwrap().warnings.join("\n");
        for word in [
            "가지 규칙이 없습니다",
            "둘 이상",
            "분기 규칙에 없습니다",
            "{{item}}",
            "{{…}}",
            "연결되지 않았습니다",
            "실행할 수 없습니다",
        ] {
            assert!(all.contains(word), "{word} missing in {all}");
        }
    }

    /// No upper limit on the node count.
    #[test]
    fn accepts_any_number_of_nodes() {
        let plan = parse_plan(&chain_json(0..40)).unwrap();
        assert_eq!(plan.nodes.len(), 40);
        assert_eq!(plan.nodes[39].inputs, vec![38]);
    }

    /// A later part numbers its nodes from where the plan got to, links back to any earlier
    /// node, and gets no more nodes than it asked for.
    #[test]
    fn batch_continues_numbering() {
        let mut warnings = Vec::new();
        let env = PlanEnv::default();
        let (_, part) = parse_batch(&chain_json(10..15), 10, 3, &env, &mut warnings).unwrap();
        assert_eq!(part.len(), 3, "extra nodes are dropped");
        assert_eq!(part[0].inputs, vec![9], "links back into the earlier part");
        assert_eq!(part[2].title, "t12");
        let fwd = r#"{"nodes":[{"title":"a","prompt":"p","inputs":[11]}]}"#;
        let (_, part) = parse_batch(fwd, 10, 5, &env, &mut warnings).unwrap();
        assert!(part[0].inputs.is_empty());
        assert!(warnings.iter().any(|w| w.contains("11번")));
    }

    /// Each part asks for at most `BATCH_NODES`, lists what exists, and the budget stays
    /// within one response.
    #[test]
    fn batch_requests_cover_the_plan() {
        let (text, want) = batch_request("기사 요약", 25, &[], None);
        assert_eq!(want, BATCH_NODES);
        assert!(text.contains("exactly 25 nodes") && text.contains("none yet"));
        let done = parse_plan(&chain_json(0..20)).unwrap().nodes;
        let (text, want) = batch_request("기사 요약", 25, &done, None);
        assert_eq!(want, 5);
        assert!(text.contains("nodes 20 to 24"), "{text}");
        assert!(text.contains("19. t19"));
        assert!(plan_max_tokens(Some(1000)) <= plan_max_tokens(Some(BATCH_NODES)));
        assert!(plan_request("x", Some(3)).contains("exactly 3 nodes"));
        assert_eq!(plan_request("x", None), "x");
        assert!(revise_max_tokens(500) <= 16000);
    }

    #[test]
    fn truncates_long_fields() {
        let long = "가".repeat(100);
        let json = format!(r#"{{"nodes":[{{"title":"{long}","prompt":"p","inputs":[]}}]}}"#);
        let plan = parse_plan(&json).unwrap();
        assert_eq!(plan.nodes[0].title.chars().count(), 60);
    }

    #[test]
    fn mode_aliases_parse() {
        assert_eq!(parse_mode_key("translateen"), Some(NodeMode::TranslateEn));
        assert_eq!(
            parse_mode_key(" translate_ko "),
            Some(NodeMode::TranslateKo)
        );
        assert_eq!(parse_mode_key("PROSCONS"), Some(NodeMode::ProsCons));
        assert_eq!(parse_mode_key("없음"), None);
    }

    /// Every mode has a word that is read. Those a card can be given are explained to the
    /// planner and are the only ones its answer may hold; the others are not spoken of.
    #[test]
    fn a_plan_may_use_the_modes_of_the_list() {
        let sys = plan_system_prompt();
        let schema = plan_schema(&[], &PlanEnv::default());
        let modes = &schema["properties"]["nodes"]["items"]["properties"]["mode"]["enum"];
        let modes: Vec<&str> = modes
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|m| m.as_str())
            .collect();
        assert_eq!(
            any_node_schema()["properties"]["mode"]["enum"],
            serde_json::json!(modes)
        );
        // A person places a system output node; a plan cannot name one.
        for mode in NodeMode::ALL
            .into_iter()
            .filter(|m| *m != NodeMode::SystemWrite)
        {
            let key = mode_key(mode).unwrap_or_else(|| panic!("{mode:?} 키 누락"));
            assert_eq!(parse_mode_key(key), Some(mode));
            let old = crate::phrases::now(mode) != mode;
            assert_eq!(modes.contains(&key), !old, "{key}");
            assert_eq!(sys.contains(&format!("  - {key}: ")), !old, "{key}");
            assert_eq!(MODE_GUIDE.iter().any(|(k, _)| *k == key), !old, "{key}");
        }
        // The 27 of the list a plan may name, and those that answer from what was found.
        assert_eq!(modes.len(), 27 + 3);
    }

    /// Modes the settings cannot run leave the schema and are named as off-limits; the
    /// canvas nodes offered for extending are listed and are the only ids allowed.
    #[test]
    fn env_limits_modes_and_offers_canvas_nodes() {
        let env = PlanEnv {
            unavailable: vec![(NodeMode::Agent, "no MCP server")],
            existing: vec![ExistingNode {
                id: 42,
                title: "기존 요약".to_string(),
                mode: NodeMode::Summarize,
                gist: "핵심만".to_string(),
            }],
            ..Default::default()
        };
        let schema = plan_schema(&[], &env);
        let modes = &schema["properties"]["nodes"]["items"]["properties"]["mode"]["enum"];
        assert!(!modes.as_array().unwrap().iter().any(|m| m == "agent"));
        assert_eq!(
            schema["properties"]["nodes"]["items"]["properties"]["feeds"]["items"]["enum"][0],
            42
        );
        let sys = plan_system_prompt_for(&env);
        assert!(sys.contains("never use: agent (no MCP server)"));
        assert!(sys.contains("42: 기존 요약"));
        let plan = parse_plan_with(
            r#"{"nodes":[{"title":"a","prompt":"p","existing_inputs":[42, 7],"feeds":[]}]}"#,
            &env,
        )
        .unwrap();
        assert_eq!(plan.nodes[0].existing_inputs, vec![42]);
        assert!(plan.warnings.iter().any(|w| w.contains("7번")));
    }

    /// Leaving a node out keeps the chain connected through it.
    #[test]
    fn keep_only_bridges_left_out_nodes() {
        let plan = parse_plan(&chain_json(0..4)).unwrap();
        let kept = keep_only(&plan, &[true, false, false, true]);
        assert_eq!(kept.nodes.len(), 2);
        assert_eq!(kept.nodes[1].title, "t3");
        assert_eq!(kept.nodes[1].inputs, vec![0], "t3 now reads t0");
    }

    /// An audio node says its prompt aloud: with something to read, its title is not put
    /// there. Without that (the node it read is left out) it is, as in any other node.
    #[test]
    fn an_audio_node_does_not_say_its_title() {
        let plan = parse_plan(
            r#"{"nodes":[
            {"title":"글","prompt":"p","inputs":[]},
            {"title":"읽기","prompt":"","mode":"audio","inputs":[0]},
            {"title":"혼자","prompt":"","mode":"audio","inputs":[]}
        ]}"#,
        )
        .unwrap();
        let prompts = |plan: &BlueprintPlan| -> Vec<String> {
            plan.nodes.iter().map(|n| n.prompt.clone()).collect()
        };
        assert_eq!(prompts(&plan), ["p", "", "혼자"]);
        let told = plan.warnings.iter().filter(|w| w.contains("제목으로"));
        assert_eq!(told.count(), 1, "{:?}", plan.warnings);
        let kept = keep_only(&plan, &[false, true, true]);
        assert_eq!(prompts(&kept), ["읽기", "혼자"]);
    }

    /// The layout follows the flow: readers sit right of what they read.
    #[test]
    fn flow_layout_goes_left_to_right() {
        let plan = parse_plan(
            r#"{"nodes":[
            {"title":"a","prompt":"p","inputs":[]},
            {"title":"b","prompt":"p","inputs":[]},
            {"title":"c","prompt":"p","inputs":[0,1]}
        ]}"#,
        )
        .unwrap();
        let pos = flow_layout(&plan);
        assert_eq!(pos[0], [0.0, 0.0]);
        assert_eq!(
            pos[1],
            [0.0, ROW_H],
            "two sources stack in the first column"
        );
        assert_eq!(pos[2], [COL_W, 0.0]);
    }

    /// A plan survives a round trip through its JSON (revising, saving, exporting).
    #[test]
    fn plan_json_round_trips() {
        let mut plan = parse_plan(TWO_CHAIN).unwrap();
        plan.title = "요약 번역".to_string();
        plan.nodes[1].memo = "영어로 옮김".to_string();
        let back = parse_plan(&plan_to_json(&plan)).unwrap();
        assert_eq!(back.title, "요약 번역");
        assert_eq!(back.nodes[1].memo, "영어로 옮김");
        assert_eq!(back.nodes[1].mode, NodeMode::TranslateEn);
        assert_eq!(back.nodes[1].inputs, vec![0]);
        assert!(revise_request("d", &plan, "검수 추가").contains("검수 추가"));
    }

    /// QA H1: Claude refuses array bounds other than minItems 0/1, so the schema has none.
    #[test]
    fn schema_has_no_array_bounds() {
        for env in [PlanEnv::default(), {
            let mut e = PlanEnv::default();
            e.existing.push(ExistingNode {
                id: 3,
                title: "a".into(),
                mode: NodeMode::Normal,
                gist: String::new(),
            });
            e
        }] {
            for skills in [vec![], vec!["brief".to_string()]] {
                let s = plan_schema(&skills, &env).to_string();
                assert!(!s.contains("maxItems") && !s.contains("minItems"), "{s}");
            }
        }
    }

    /// QA H2: a part's answer that repeats the whole plan has its part cut out of it, and a
    /// retry asks for the part only.
    #[test]
    fn batch_answer_repeating_the_plan_gives_the_part() {
        let mut warnings = Vec::new();
        let (_, part) = parse_batch(
            &chain_json(0..25),
            20,
            5,
            &PlanEnv::default(),
            &mut warnings,
        )
        .unwrap();
        let titles: Vec<&str> = part.iter().map(|n| n.title.as_str()).collect();
        assert_eq!(titles, ["t20", "t21", "t22", "t23", "t24"]);
        let done = parse_plan(&chain_json(0..20)).unwrap().nodes;
        let (text, _) = batch_request("d", 25, &done, Some("EOF"));
        assert!(text.contains("Return ONLY nodes 20 to 24 again"), "{text}");
        assert!(!text.contains("whole plan"));
    }

    /// QA H3: null, numbers as text, negative and fractional links are read leniently.
    #[test]
    fn off_schema_values_are_repaired() {
        let plan = parse_plan(
            r#"{"title":null,"nodes":[
            {"title":null,"prompt":"p","mode":null,"inputs":null,"branch":null,"system":null},
            {"title":7,"prompt":"q","inputs":[-1,"0",0.0,"x"],"temperature":"0.5","max_tokens":"300"}
        ]}"#,
        )
        .unwrap();
        assert_eq!(plan.nodes[0].mode, NodeMode::Normal);
        assert_eq!(plan.nodes[0].title, "프롬프트 1");
        assert_eq!(plan.nodes[1].title, "7");
        assert_eq!(
            plan.nodes[1].inputs,
            vec![0],
            "\"0\" and 0.0 are the same link"
        );
        assert_eq!(plan.nodes[1].temperature, Some(0.5));
        assert_eq!(plan.nodes[1].max_tokens, Some(300));
        assert!(
            plan.warnings
                .iter()
                .any(|w| w.contains("숫자가 아닌 입력 2개"))
        );
        assert!(parse_plan(r#"{"title":"x"}"#).is_err(), "no nodes list");
    }

    /// QA M1: leaving out a node that ran on a branch passes the branch on.
    #[test]
    fn keep_only_keeps_branch_gating() {
        let plan = parse_plan(
            r#"{"nodes":[
            {"title":"B","prompt":"yes: y\nno: *","mode":"branch","inputs":[]},
            {"title":"X","prompt":"x","inputs":[0],"branch":"yes"},
            {"title":"Y","prompt":"y","inputs":[1]}
        ]}"#,
        )
        .unwrap();
        let kept = keep_only(&plan, &[true, false, true]);
        assert_eq!(kept.nodes[1].inputs, vec![0]);
        assert_eq!(kept.nodes[1].branch.as_deref(), Some("yes"));
    }

    /// QA M3: reading a canvas node and feeding it back is a loop: the feed is dropped.
    #[test]
    fn read_and_fed_canvas_node_is_dropped() {
        let env = PlanEnv {
            unavailable: Vec::new(),
            existing: vec![ExistingNode {
                id: 5,
                title: "A".into(),
                mode: NodeMode::Normal,
                gist: String::new(),
            }],
            ..Default::default()
        };
        let plan = parse_plan_with(
            r#"{"nodes":[{"title":"n","prompt":"p","existing_inputs":[5],"feeds":[5]}]}"#,
            &env,
        )
        .unwrap();
        assert_eq!(plan.nodes[0].existing_inputs, vec![5]);
        assert!(plan.nodes[0].feeds.is_empty());
        assert!(plan.warnings.iter().any(|w| w.contains("순환")));
    }

    /// QA M4/M5: a long plan in reverse order loads on a small stack, and leaving most of a
    /// densely linked plan out stays quick.
    #[test]
    fn long_and_dense_plans_stay_safe() {
        let n = 5000;
        let nodes: Vec<String> = (0..n)
            .map(|i| {
                let inputs = if i + 1 < n {
                    (i + 1).to_string()
                } else {
                    String::new()
                };
                format!(r#"{{"title":"t{i}","prompt":"p","inputs":[{inputs}]}}"#)
            })
            .collect();
        let json = format!(r#"{{"nodes":[{}]}}"#, nodes.join(","));
        let handle = std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(move || parse_plan(&json).map(|p| p.nodes.len()))
            .unwrap();
        assert_eq!(handle.join().expect("no stack overflow").unwrap(), n);

        let dense: Vec<String> = (0..60)
            .map(|i| {
                let ins: Vec<String> = (0..i).map(|s| s.to_string()).collect();
                format!(
                    r#"{{"title":"t{i}","prompt":"p","inputs":[{}]}}"#,
                    ins.join(",")
                )
            })
            .collect();
        let plan = parse_plan(&format!(r#"{{"nodes":[{}]}}"#, dense.join(","))).unwrap();
        let mut keep = vec![false; 60];
        keep[0] = true;
        keep[59] = true;
        let started = std::time::Instant::now();
        let kept = keep_only(&plan, &keep);
        assert!(
            started.elapsed().as_secs_f32() < 1.0,
            "{:?}",
            started.elapsed()
        );
        assert_eq!(kept.nodes[1].inputs, vec![0]);
    }

    /// QA M7: warnings name nodes by the number they end up with.
    #[test]
    fn warnings_follow_the_final_order() {
        let plan = parse_plan(
            r#"{"nodes":[
            {"title":"b","prompt":"q","mode":"teleport","inputs":[1]},
            {"title":"a","prompt":"p","inputs":[]}
        ]}"#,
        )
        .unwrap();
        assert_eq!(plan.nodes[1].title, "b");
        assert!(
            plan.warnings
                .iter()
                .any(|w| w.starts_with("2번 노드 'b'") && w.contains("teleport")),
            "{:?}",
            plan.warnings
        );
    }

    /// QA M6: a long plan's part request lists early nodes by title only.
    #[test]
    fn part_requests_stay_short() {
        let done = parse_plan(&chain_json(0..200)).unwrap().nodes;
        let (text, _) = batch_request("d", 300, &done, None);
        assert!(text.contains("\n5. t5\n"), "early nodes by title");
        assert!(text.contains("199. t199 (normal)"), "recent ones in full");
        assert!(text.len() < 12_000, "{}", text.len());
    }

    /// QA L1/L3/export: each test thread has its own library; saved plans carry no canvas
    /// links; file names are safe on Windows.
    #[test]
    fn library_and_export_are_safe() {
        let here = library_path().unwrap();
        let there = std::thread::spawn(|| library_path().unwrap())
            .join()
            .unwrap();
        assert_ne!(here, there);
        assert!(here.to_string_lossy().ends_with(".blueprints.json"));
        let mut plan = parse_plan(TWO_CHAIN).unwrap();
        plan.nodes[0].existing_inputs = vec![3];
        plan.nodes[0].feeds = vec![4];
        let clean = without_canvas_links(&plan);
        assert!(clean.nodes[0].existing_inputs.is_empty() && clean.nodes[0].feeds.is_empty());
        assert_eq!(file_name_for("a/b:c*?\"<>| "), "a_b_c______");
        assert_eq!(file_name_for("  "), "blueprint");
    }

    /// The built-in plans load cleanly, with no warnings, in both languages.
    #[test]
    fn builtin_plans_are_clean() {
        for b in crate::samples::BUILTIN {
            for lang in [crate::i18n::Lang::Ko, crate::i18n::Lang::En] {
                let plan = parse_plan(b.json(lang)).unwrap_or_else(|e| panic!("{}: {e}", b.name));
                assert!(plan.warnings.is_empty(), "{}: {:?}", b.name, plan.warnings);
                assert!(!plan.title.is_empty() && plan.nodes.iter().all(|n| !n.memo.is_empty()));
            }
        }
    }

    /// A judge's pass score and tries come through reading, repair and writing back; a
    /// judge with a pass score may read one draft; a template that reads nothing is a fixed
    /// start text, not a template missing its places.
    #[test]
    fn pass_scores_and_start_texts_read_without_warnings() {
        let plan = parse_plan(
            r#"{"title":"t","nodes":[
            {"title":"예시","prompt":"고정 글","mode":"template","inputs":[]},
            {"title":"초안","prompt":"써라","inputs":[0]},
            {"title":"평가","prompt":"기준","mode":"judge","inputs":[1],"pass_score":"7","retries":2.0},
            {"title":"틀","prompt":"자리 없음","mode":"template","inputs":[1]},
            {"title":"x","prompt":"p","inputs":[0],"pass_score":9,"retries":3},
            {"title":"과함","prompt":"기준","mode":"judge","inputs":[1,4],"pass_score":42,"retries":99},
            {"title":"점수만","prompt":"기준","mode":"judge","inputs":[1,4],"pass_score":6}]}"#,
        )
        .unwrap();
        assert_eq!(
            (plan.nodes[2].pass_score, plan.nodes[2].retries),
            (Some(7.0), Some(2))
        );
        assert_eq!(
            plan.warnings,
            vec!["4번 노드 '틀': 템플릿에 {{…}} 자리가 없습니다.".to_string()],
            "the judge reading one draft and the start text are fine"
        );
        assert_eq!(
            (plan.nodes[4].pass_score, plan.nodes[4].retries),
            (None, None),
            "only a judge"
        );
        assert_eq!(
            (plan.nodes[5].pass_score, plan.nodes[5].retries),
            (Some(10.0), Some(20))
        );
        assert_eq!(plan.nodes[6].retries, None, "the app's own default");
        let back = parse_plan(&plan_to_json(&plan)).unwrap();
        assert_eq!(back.nodes[2].pass_score, Some(7.0));
        assert_eq!(back.nodes[2].retries, Some(2));
        assert!(!plan_to_json(&plan).contains("\"pass_score\": null"));
        // Without a pass score a judge still needs two inputs.
        let one = parse_plan(
            r#"{"title":"t","nodes":[{"title":"a","prompt":"p"},
            {"title":"j","prompt":"c","mode":"judge","inputs":[0]}]}"#,
        )
        .unwrap();
        assert!(
            one.warnings.iter().any(|w| w.contains("둘 이상")),
            "{:?}",
            one.warnings
        );
    }
}
