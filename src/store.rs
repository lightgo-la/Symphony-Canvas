//! Autosave/restore. Saves nodes, settings, and the MCP server list as JSON.
//!
//! The session API key is never stored. The autosave holds the key only when
//! "save key on this PC" is on, plus the alarm tokens the user entered;
//! exports go through [`StoredDoc::for_sharing`], which strips both.

use crate::mcp::McpServerConfig;
use crate::node::{NodeMode, PromptNode};

/// LLM provider selection.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Mock,
    #[default]
    Meta,
    /// Anthropic Messages API.
    Claude,
    /// Google Gemini API (`generateContent`).
    Gemini,
    /// DeepSeek (OpenAI-compatible chat/completions).
    DeepSeek,
    /// A model on this PC through Ollama's own API (no key, no cost).
    Local,
    /// OpenAI through the Responses API.
    #[serde(rename = "openai")]
    OpenAi,
    /// Gnani.ai "Evon" (OpenAI-compatible chat/completions, `X-API-Key-ID`).
    Gnani,
}

std::thread_local! {
    /// The values the document being read on this thread holds and this build does not know.
    static UNREAD: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// `value` as a `T`, or None when this build cannot read it: noted, so the person is told
/// that saving loses it.
fn read_or_note<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> Option<T> {
    let shown = match &value {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    match serde_json::from_value(value) {
        Ok(v) => Some(v),
        Err(_) => {
            UNREAD.with(|u| u.borrow_mut().push(shown.chars().take(40).collect()));
            None
        }
    }
}

/// A value this build does not know (a newer build's provider, theme, effort …) loads as
/// the field's default instead of failing the whole document. Only `NodeMode` and an
/// evaluation's check keep the unknown name (see `StoredDoc::from_json`, `evals::Check`);
/// the others are settings with a safe default.
pub(crate) fn lenient<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    use serde::Deserialize as _;
    let value = serde_json::Value::deserialize(d)?;
    Ok(read_or_note(value).unwrap_or_default())
}

/// A list whose entries this build cannot all read (a fallback on an unknown provider)
/// keeps the ones it can.
pub(crate) fn lenient_vec<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    use serde::Deserialize as _;
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::Array(items) => items.into_iter().filter_map(read_or_note).collect(),
        _ => Vec::new(),
    })
}

/// The same for a list whose places mean something (a table's column alignments): an entry
/// this build cannot read is the default in its place.
pub(crate) fn lenient_each<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    use serde::Deserialize as _;
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::Array(items) => items
            .into_iter()
            .map(|v| read_or_note(v).unwrap_or_default())
            .collect(),
        _ => Vec::new(),
    })
}

/// Connection values of a provider that is not the active one, kept so switching back
/// restores them (and so one provider's key is never sent to another).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProviderProfile {
    pub provider: Provider,
    pub endpoint: String,
    pub model: String,
    #[serde(default, with = "crate::secret::serde_secret")]
    pub saved_key: String,
}

/// A skill uploaded to Claude's Skills API.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SkillUpload {
    pub name: String,
    /// Local manifest digest at upload time.
    pub hash: String,
    pub skill_id: String,
}

/// A role instruction saved under a name, to put on other nodes.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UserPreset {
    pub name: String,
    pub system: String,
}

/// Overall run mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunMode {
    /// Runs everything at once.
    Parallel,
    /// Runs one at a time in canvas order.
    Sequential,
    /// Follows the input links (A→B→C): every node whose inputs are done starts, so the
    /// nodes after a fork run at the same time.
    #[default]
    Chain,
}

impl RunMode {
    pub fn label(&self, lang: Lang) -> &'static str {
        match self {
            Self::Parallel => t(lang, "다중(병렬)"),
            Self::Sequential => t(lang, "순차"),
            Self::Chain => t(lang, "연결 순서(A→B→C)"),
        }
    }

    pub fn hint(&self, lang: Lang) -> &'static str {
        match self {
            Self::Parallel => t(
                lang,
                "켜진 노드를 전부 동시에 실행 (승인·분기·대기·평가와 그 뒤 노드는 입력을 기다림)",
            ),
            Self::Sequential => t(lang, "캔버스 순서대로 하나씩 실행"),
            Self::Chain => t(
                lang,
                "입력 연결을 따라 실행, 갈라진 노드는 동시에 실행, 앞 출력이 뒤 입력으로 전달",
            ),
        }
    }
}

impl Provider {
    pub const ALL: [Provider; 8] = [
        Provider::Mock,
        Provider::Meta,
        Provider::Claude,
        Provider::Gemini,
        Provider::DeepSeek,
        Provider::OpenAi,
        Provider::Gnani,
        Provider::Local,
    ];

    pub fn label(&self, lang: Lang) -> &'static str {
        match self {
            Self::Mock => t(lang, "Mock (데모)"),
            Self::Meta => "Meta Muse API",
            Self::Claude => "Anthropic Claude",
            Self::Gemini => "Google Gemini",
            Self::DeepSeek => "DeepSeek",
            Self::Local => t(lang, "Ollama (이 PC)"),
            Self::OpenAi => "OpenAI",
            Self::Gnani => "Gnani.ai",
        }
    }

    /// Short name for badges and compact pickers.
    pub fn short(&self) -> &'static str {
        match self {
            Self::Mock => "Mock",
            Self::Meta => "Meta",
            Self::Claude => "Claude",
            Self::Gemini => "Gemini",
            Self::DeepSeek => "DeepSeek",
            Self::Local => "Local",
            Self::OpenAi => "OpenAI",
            Self::Gnani => "Gnani",
        }
    }

    /// Whether runs go over the network (everything but the offline demo; a local server
    /// is reached over HTTP too).
    pub fn is_remote(&self) -> bool {
        *self != Self::Mock
    }

    /// A company's API: it needs a key and bills for tokens (not the demo or this PC).
    pub fn bills(&self) -> bool {
        !matches!(self, Self::Mock | Self::Local)
    }

    pub fn default_endpoint(&self) -> &'static str {
        match self {
            Self::Mock => "",
            Self::Meta => "https://api.meta.ai/v1/chat/completions",
            Self::Claude => "https://api.anthropic.com/v1/messages",
            Self::Gemini => {
                "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
            }
            Self::DeepSeek => "https://api.deepseek.com/chat/completions",
            Self::Local => "http://127.0.0.1:11434/api/chat",
            Self::OpenAi => "https://api.openai.com/v1/responses",
            Self::Gnani => "https://api.vachana.ai/v1/chat/completions",
        }
    }

    pub fn default_model(&self) -> &'static str {
        self.models()[0]
    }

    /// Current models offered in the picker, default first. Any other name can still be typed.
    pub fn models(&self) -> &'static [&'static str] {
        match self {
            Self::Mock => &["mock"],
            Self::Meta => &["muse-spark-1.3"],
            Self::Claude => &[
                "claude-opus-5-6",
                "claude-sonnet-5-6",
                "claude-haiku-5-5",
                "claude-fable-5-2",
                // For accounts that keep no data, which Opus 5.6 refuses.
                "claude-opus-5-5",
            ],
            Self::Gemini => &[
                "gemini-helium",
                "gemini-4-carbon",
                "gemini-4-neon",
                "gemini-3.5-flash-lite",
                "gemini-3.8-flash",
            ],
            Self::DeepSeek => &["deepseek-v4-pro", "deepseek-flash"],
            Self::Local => &["llama3.2:3b", "qwen3.5", "gemma4"],
            Self::OpenAi => &[
                "gpt-6.1-terra",
                "gpt-6.2-sol",
                "gpt-6-luna",
                "gpt-6.3-astra",
            ],
            Self::Gnani => &[crate::gnani::LLM_MODEL],
        }
    }

    /// Environment variable read when no key is entered.
    pub fn key_env(&self) -> &'static str {
        match self {
            Self::Mock => "",
            Self::Meta => "MODEL_API_KEY",
            Self::Claude => "ANTHROPIC_API_KEY",
            Self::Gemini => "GEMINI_API_KEY",
            Self::DeepSeek => "DEEPSEEK_API_KEY",
            Self::Local => "",
            Self::OpenAi => "OPENAI_API_KEY",
            Self::Gnani => crate::gnani::KEY_ENV,
        }
    }

    /// Best guess at whose connection values these are (only for configs saved before
    /// per-provider profiles existed, where Mock still held another provider's values).
    pub fn owning_endpoint(endpoint: &str) -> Provider {
        if endpoint.contains("anthropic.com") {
            Self::Claude
        } else if endpoint.contains("generativelanguage.googleapis.com") {
            Self::Gemini
        } else if endpoint.contains("deepseek.com") {
            Self::DeepSeek
        } else if endpoint.contains("openai.com") {
            Self::OpenAi
        } else if endpoint.contains("vachana.ai") {
            Self::Gnani
        } else if endpoint.contains(":11434") {
            Self::Local
        } else {
            Self::Meta
        }
    }
}

/// App settings persisted to disk. Note: no keys.
use crate::i18n::{Lang, t};
use crate::theme::Theme;

/// Canvas background mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CanvasBg {
    /// Follows the theme palette.
    #[default]
    Theme,
    /// Uses a directly chosen color.
    Custom([u8; 3]),
}

/// Canvas grid style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GridStyle {
    #[default]
    Dots,
    Lines,
    None,
}

/// How an approval is answered when nobody presses a button. A setting of this PC, never of
/// a canvas: a file from someone else must not be able to skip the question.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AutoApprove {
    /// Waits for a person, however long it takes.
    #[default]
    Ask,
    /// Shows the question, then approves it when nobody answered in time.
    After,
    /// Approves at once, without asking.
    Now,
}

impl GridStyle {
    pub fn label(&self, lang: Lang) -> &'static str {
        match self {
            Self::Dots => t(lang, "도트"),
            Self::Lines => t(lang, "선"),
            Self::None => t(lang, "없음"),
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct AppConfig {
    #[serde(default, deserialize_with = "lenient")]
    pub provider: Provider,
    #[serde(default = "default_endpoint")]
    pub endpoint: String,
    #[serde(default = "default_model")]
    pub model: String,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    #[serde(default, deserialize_with = "lenient")]
    pub mode: RunMode,
    /// Sequential mode: groups of nodes not linked to each other run side by side, one
    /// node at a time in each group.
    #[serde(default)]
    pub seq_groups: bool,
    #[serde(default, deserialize_with = "lenient")]
    pub lang: Lang,
    #[serde(default, deserialize_with = "lenient")]
    pub theme: Theme,
    /// Canvas background (default: theme).
    #[serde(default, deserialize_with = "lenient")]
    pub canvas_bg: CanvasBg,
    /// Grid style (default: dots).
    #[serde(default, deserialize_with = "lenient")]
    pub grid: GridStyle,
    /// Start schedule (default: off).
    #[serde(default, deserialize_with = "lenient")]
    pub schedule: crate::schedule::Schedule,
    /// Map boundary width/height (canvas coordinates).
    #[serde(default = "default_board_w")]
    pub board_w: f32,
    #[serde(default = "default_board_h")]
    pub board_h: f32,
    /// No map boundary: cards go anywhere on the infinite canvas (the default). Off, the
    /// board above confines them.
    #[serde(default = "default_true")]
    pub board_unlimited: bool,
    /// API key saved on this PC. Used only when `remember_key` is on. Encrypted for this
    /// Windows user (DPAPI) in the file.
    #[serde(default, with = "crate::secret::serde_secret")]
    pub saved_key: String,
    /// Saves the API key to the config file.
    #[serde(default)]
    pub remember_key: bool,
    /// Result alarm (Telegram/Discord/WhatsApp) settings.
    #[serde(default)]
    pub alarm: crate::alarm::AlarmConfig,
    /// Output image display height (px). Shared by the result panel, live window, and output window.
    #[serde(default = "default_image_h")]
    pub image_h: f32,
    /// Output font size (px). Shared by the live window and output window.
    #[serde(default = "default_text_size")]
    pub text_size: f32,
    /// Uses a monospace font for output.
    #[serde(default)]
    pub text_mono: bool,
    /// Dropped cards snap to the canvas grid.
    #[serde(default)]
    pub snap_grid: bool,
    /// A prompt card made by hand starts simple: its title bar and prompt (F7 opens it).
    #[serde(default = "default_true")]
    pub new_simple: bool,
    /// YouTube's terms were agreed to here, before its first video played in the app.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub video_terms: bool,
    /// Connection values of the providers that are not active right now.
    #[serde(default, deserialize_with = "lenient_vec")]
    pub profiles: Vec<ProviderProfile>,
    /// DeepSeek reasoning. Off by default: its reasoning tokens count against the output
    /// limit, and with it on a node's answer can come back empty.
    #[serde(default)]
    pub deepseek_thinking: bool,
    /// The size of the whole interface (egui's zoom factor), 0.8-1.6.
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    /// The document file this canvas was last opened from or saved to (empty: none yet).
    /// Ctrl+S writes there. This PC's path, so a shared file never carries it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub doc_path: String,
    /// Prices of models the app has none of, or an older one.
    #[serde(
        default,
        deserialize_with = "lenient_each",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub prices: Vec<crate::modelpick::ModelPrice>,
    /// The document files worked on last, the newest first. This PC's, as `doc_path`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_docs: Vec<String>,
    /// The canvas has changes the document file does not (survives a restart with the
    /// app's own copy). Never in the document itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub doc_dirty: bool,
    /// What opening the document switched off or dropped, written back when it is saved
    /// unless changed since. Never in the document itself.
    #[serde(default, skip_serializing_if = "DocHeld::is_empty")]
    pub doc_held: DocHeld,
    /// The document file as it was when this canvas last opened or saved it (modified
    /// time in ms, length): Ctrl+S asks before writing over a file changed since (another
    /// PC through a synced folder). Never in the document itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc_stamp: Option<[u64; 2]>,
    /// Document files this app wrote, as it left them (path, `doc_stamp`), newest first:
    /// opening one unchanged opens the person's own document, whose card pictures stay.
    /// This PC's paths, never in the document itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub own_docs: Vec<(String, [u64; 2])>,
    /// OTLP/HTTP traces endpoint (empty: no telemetry), e.g. `http://localhost:4318/v1/traces`.
    #[serde(default)]
    pub otel_endpoint: String,
    /// Headers the exporter sends (`key=value,key=value`, as OTEL_EXPORTER_OTLP_HEADERS):
    /// a hosted collector's auth. Saved like the other tokens; exports strip it.
    #[serde(default, with = "crate::secret::serde_secret")]
    pub otel_headers: String,
    /// Tool arguments and results go into the agent's tool spans.
    #[serde(default)]
    pub otel_content: bool,
    /// Knowledge bases: folders of documents nodes and agents can search.
    #[serde(default)]
    pub knowledge: Vec<crate::knowledge::KbConfig>,
    /// Skills the person approved (bound to every file's digest).
    #[serde(default)]
    pub skill_approvals: Vec<crate::skills::Approval>,
    /// Extra skill folders.
    #[serde(default)]
    pub skill_dirs: Vec<String>,
    /// Reads `~/.agents/skills` (the shared location).
    #[serde(default = "default_true")]
    pub skills_agents: bool,
    /// Reads `~/.claude/skills` too.
    #[serde(default)]
    pub skills_claude: bool,
    /// Skills uploaded to Claude (workspace-wide there): local digest -> `skill_01...`.
    #[serde(default)]
    pub skill_uploads: Vec<SkillUpload>,
    /// Saved role instructions ("my presets").
    #[serde(default)]
    pub presets: Vec<UserPreset>,
    /// Most jobs that go out (models, web, processes) a batch runs at once.
    #[serde(default = "default_max_concurrent")]
    pub max_concurrent: u32,
    /// Most of those on one AI provider at once (rate limits are per provider).
    #[serde(default = "default_provider_concurrent")]
    pub provider_concurrent: u32,
    /// A batch reuses the last answer of a node whose inputs and settings did not change.
    #[serde(default)]
    pub reuse_unchanged: bool,
    /// Most a batch may spend in USD before it stops starting nodes (0: no limit).
    #[serde(default)]
    pub budget_usd: f64,
    /// Most tokens a batch may use before it stops starting nodes (0: no limit).
    #[serde(default)]
    pub budget_tokens: u64,
    /// Run records kept next to the save file (0: none are written).
    #[serde(default = "default_keep_runs")]
    pub keep_runs: u32,
    /// Text from the web, HTTP or an agent in a node's inputs: HTTP, notification, Python,
    /// agent and system output nodes wait for a person before they run with it.
    #[serde(default = "default_true")]
    pub outside_text_gate: bool,
    /// Python nodes get every environment variable of the app (keys in the shell too);
    /// off: only what Python needs to start.
    #[serde(default)]
    pub python_env_all: bool,
    /// Folder the file nodes may read and write (empty: file nodes are off).
    #[serde(default)]
    pub file_dir: String,
    /// Lets system output nodes save outside the file node folder (off by default).
    #[serde(default)]
    pub system_output: bool,
    /// System output nodes save without asking. A setting of this PC, never of a canvas: a
    /// file from someone else must not be able to skip the question.
    #[serde(default)]
    pub system_output_auto: bool,
    /// Approval nodes: wait for a person, approve after a while, or approve at once.
    #[serde(default, deserialize_with = "lenient")]
    pub auto_approve_nodes: AutoApprove,
    /// Nodes held for outside text or a caller's values: wait for a person or approve after
    /// a while (never at once: turning the check off is that).
    #[serde(default, deserialize_with = "lenient")]
    pub auto_approve_outside: AutoApprove,
    /// Seconds an "after a while" approval waits for a person.
    #[serde(default = "default_auto_approve_secs")]
    pub auto_approve_secs: u32,
    /// Folders a person approved for system output nodes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub system_output_folders: Vec<String>,
    /// MCP servers the person connected and has not disconnected: connected again by itself
    /// at the next start, and when one ended.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mcp_auto: Vec<String>,
    /// Serves this canvas as an MCP server on 127.0.0.1 (off by default).
    #[serde(default)]
    pub mcp_serve: bool,
    #[serde(default = "default_serve_port")]
    pub mcp_serve_port: u16,
    /// Bearer token outside agents must send; made on first use.
    #[serde(default, with = "crate::secret::serde_secret")]
    pub mcp_serve_token: String,
    /// A `canvas_run` that waits may hand a plain approval node to its caller, which asks
    /// its own person (MCP `input_required`). Nodes held for outside text and system output
    /// are always answered in this app.
    #[serde(default)]
    pub mcp_approvals: bool,
    /// Lets the agent use MCP tools their server marks as destructive (`destructiveHint`).
    /// Off: such tools are left out of the agent's catalog and refused if called anyway.
    #[serde(default)]
    pub agent_destructive: bool,
    /// What an agent may do with a tool, where the person said so ("server/tool",
    /// `App::agent_rule`).
    #[serde(
        default,
        skip_serializing_if = "std::collections::BTreeMap::is_empty",
        deserialize_with = "lenient"
    )]
    pub agent_tools: std::collections::BTreeMap<String, crate::agent::ToolRule>,
    /// Claude automatic prompt caching (repeated context billed at the cache-read price).
    #[serde(default)]
    pub claude_cache: bool,
    /// Gemini `thinkingLevel` ("low" | "medium" | "high"); empty = the model's default.
    /// Gemini 3 and later cannot turn reasoning off.
    #[serde(default)]
    pub gemini_thinking: String,
    /// Web search API for the web nodes.
    #[serde(default, deserialize_with = "lenient")]
    pub search_provider: crate::web::SearchProvider,
    /// The DeepSeek key typed for this session, set on the copy a job runs with (never
    /// saved): DeepSeek search used to see only a saved key.
    #[serde(skip)]
    pub search_session_key: String,
    /// Search API keys, saved like the alarm tokens (exports strip them).
    #[serde(default, with = "crate::secret::serde_secret")]
    pub brave_key: String,
    #[serde(default, with = "crate::secret::serde_secret")]
    pub tavily_key: String,
    #[serde(default, with = "crate::secret::serde_secret")]
    pub serper_key: String,
    /// Results per search (1-20).
    #[serde(default = "default_search_max")]
    pub search_max: u32,
    /// Link hops the crawler follows from the listed pages (0-3).
    #[serde(default)]
    pub crawl_depth: u32,
    /// Pages the crawler reads per run (1-30).
    #[serde(default = "default_crawl_pages")]
    pub crawl_max_pages: u32,
    /// Lets the crawler read intranet / localhost pages. Off: internal addresses are refused.
    #[serde(default)]
    pub crawl_allow_private: bool,
    /// The live results' AI (summary, insight, remark, report) searches the web for sources.
    #[serde(default = "default_true")]
    pub live_ai_web: bool,
    /// An AI asked on a card or in the widget has the web searched when its answer needs it.
    /// Only with a search API that has a key (`autoweb::is_on`).
    #[serde(default = "default_true")]
    pub auto_web: bool,
    /// Claude and Gemini search the web themselves for it instead of the app.
    #[serde(default)]
    pub live_ai_native: bool,
    /// A report is read once more, for what it leaves out or has wrong, and put right.
    #[serde(default = "default_true")]
    pub live_ai_review: bool,
    /// Another provider's AI does that reading, when one is set up: the result goes to it.
    #[serde(default)]
    pub live_ai_review_other: bool,
    /// The second AI of a cross-check, and of a review by another one. None: the first that
    /// is set up.
    #[serde(default, deserialize_with = "lenient")]
    pub live_ai_second: Option<Provider>,
    /// The pictures among the results are looked at with them.
    #[serde(default = "default_true")]
    pub live_ai_pictures: bool,
    /// A summary of all results after each run.
    #[serde(default)]
    pub live_ai_auto: bool,
    /// Domains its sources never come from.
    #[serde(default)]
    pub live_ai_block: String,
    /// How the assistant works on this PC: which AI, and what it may do by itself.
    #[serde(default, deserialize_with = "lenient")]
    pub assist: crate::assist::Prefs,
    /// The desktop widget: open or not, where it is, and which AI answers in it.
    #[serde(default, deserialize_with = "lenient")]
    pub widget: crate::deskwidget::Prefs,
    /// The design of AI reports (window and files); None follows the app's theme.
    #[serde(default, deserialize_with = "lenient")]
    pub report_design: Option<crate::reportdesign::Design>,
    /// Designs the person named (settings, not the canvas).
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "lenient_vec"
    )]
    pub report_designs: Vec<crate::reportdesign::SavedDesign>,
    /// Keys the person gave to commands: command id -> "Ctrl+Shift+K" (several apart by a
    /// space, empty: none). Commands not in it have the table's keys (`commands.rs`).
    #[serde(
        default,
        skip_serializing_if = "std::collections::BTreeMap::is_empty",
        deserialize_with = "lenient"
    )]
    pub keymap: std::collections::BTreeMap<String, String>,
    /// Told that the left rail went from seven pages to five. Missing (a settings file of
    /// before) is false, so the person who knew the old rail hears it once; new settings
    /// start true.
    #[serde(default)]
    pub rail5_noted: bool,
    /// Whether the gradient designs were put on once: missing (settings of before) is
    /// false, and a person still on the first theme gets one at the next start.
    #[serde(default)]
    pub gradient_noted: bool,
    /// The note about that is still on the canvas, unanswered.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub design_note: bool,
    /// GitHub is asked for a newer version once a day (see `newer`); off, only when the
    /// person presses for it.
    #[serde(default)]
    pub look_for_new: bool,
    /// A newer version found is taken in as the app closes (see `selfupdate`).
    #[serde(default)]
    pub auto_update: bool,
    /// When it was asked last that way (Unix seconds).
    #[serde(default)]
    pub looked_for_new: u64,
    /// Speech to text engines and Gnani speech (credentials encrypted, never shared).
    #[serde(default)]
    pub speech: crate::speech::SpeechConfig,
    /// Models of the paid picture engines.
    #[serde(default)]
    pub image_models: crate::picture::ImageConfig,
}

fn default_true() -> bool {
    true
}

fn default_serve_port() -> u16 {
    crate::mcpserve::DEFAULT_PORT
}

fn default_board_w() -> f32 {
    2400.0
}

fn default_board_h() -> f32 {
    1600.0
}

fn default_endpoint() -> String {
    "https://api.meta.ai/v1/chat/completions".to_string()
}

fn default_model() -> String {
    "muse-spark-1.3".to_string()
}

fn default_search_max() -> u32 {
    5
}

fn default_crawl_pages() -> u32 {
    5
}

fn default_max_concurrent() -> u32 {
    6
}

fn default_provider_concurrent() -> u32 {
    4
}

fn default_keep_runs() -> u32 {
    30
}

/// Shortest and longest wait before an approval answers itself.
pub const AUTO_APPROVE_SECS: std::ops::RangeInclusive<u32> = 5..=86_400;

fn default_auto_approve_secs() -> u32 {
    60
}

/// Ceiling of the run-slot settings.
pub const MAX_CONCURRENT: u32 = 32;

fn default_timeout() -> u64 {
    120
}

fn default_zoom() -> f32 {
    1.0
}

fn default_image_h() -> f32 {
    220.0
}

fn default_text_size() -> f32 {
    14.0
}

impl AppConfig {
    /// Connection values of `p`: the active provider's live ones, another's from its profile,
    /// or its defaults when it was never set up. (endpoint, model, saved key)
    pub fn connection_for(&self, p: Provider) -> (String, String, String) {
        if p == self.provider {
            return (
                self.endpoint.clone(),
                self.model.clone(),
                self.saved_key.clone(),
            );
        }
        match self.profiles.iter().find(|pr| pr.provider == p) {
            Some(pr) => (pr.endpoint.clone(), pr.model.clone(), pr.saved_key.clone()),
            None => (
                p.default_endpoint().to_string(),
                p.default_model().to_string(),
                String::new(),
            ),
        }
    }

    /// Model a node on provider `p` uses when it has no model of its own.
    pub fn model_for(&self, p: Provider) -> String {
        let model = self.connection_for(p).1;
        if model.trim().is_empty() {
            p.default_model().to_string()
        } else {
            model
        }
    }

    /// The map boundary cards are kept inside, or None when the map is unlimited.
    pub fn board_limit(&self) -> Option<[f32; 2]> {
        (!self.board_unlimited).then_some([self.board_w, self.board_h])
    }

    /// Entered key for the selected search API (empty: fall back to its env var).
    pub fn search_key(&self) -> &str {
        match self.search_provider {
            crate::web::SearchProvider::DuckDuckGo => "",
            crate::web::SearchProvider::Brave => &self.brave_key,
            crate::web::SearchProvider::Tavily => &self.tavily_key,
            crate::web::SearchProvider::Serper => &self.serper_key,
            // The DeepSeek API key of the provider settings.
            crate::web::SearchProvider::DeepSeek => {
                if !self.search_session_key.trim().is_empty() {
                    &self.search_session_key
                } else if self.provider == Provider::DeepSeek {
                    &self.saved_key
                } else {
                    self.profiles
                        .iter()
                        .find(|p| p.provider == Provider::DeepSeek)
                        .map_or("", |p| p.saved_key.as_str())
                }
            }
        }
    }

    /// Whether the search API's key is there: typed, saved, or in its environment variable.
    pub fn has_search_key(&self) -> bool {
        !self.search_key().trim().is_empty()
            || std::env::var(self.search_provider.key_env()).is_ok_and(|k| !k.trim().is_empty())
    }

    pub fn search_key_mut(&mut self) -> Option<&mut String> {
        match self.search_provider {
            crate::web::SearchProvider::DuckDuckGo => None,
            crate::web::SearchProvider::Brave => Some(&mut self.brave_key),
            crate::web::SearchProvider::Tavily => Some(&mut self.tavily_key),
            crate::web::SearchProvider::Serper => Some(&mut self.serper_key),
            // Entered with the DeepSeek provider, not here.
            crate::web::SearchProvider::DeepSeek => None,
        }
    }

    /// Resets API-related values to first-run state.
    /// Connection values (provider, endpoint, model, timeout) go back to defaults; the saved key is cleared.
    /// The session key (memory) is cleared together in `App::reset_api_settings`.
    pub fn reset_api(&mut self) {
        self.provider = Provider::default();
        self.endpoint = default_endpoint();
        self.model = default_model();
        self.timeout_secs = default_timeout();
        self.saved_key.clear();
        self.remember_key = false;
        self.profiles.clear();
    }
}

fn default_ui_scale() -> f32 {
    1.0
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            provider: Provider::default(),
            endpoint: default_endpoint(),
            model: default_model(),
            timeout_secs: default_timeout(),
            mode: RunMode::default(),
            seq_groups: false,
            lang: Lang::default(),
            theme: Theme::default(),
            canvas_bg: CanvasBg::default(),
            grid: GridStyle::default(),
            schedule: crate::schedule::Schedule::default(),
            board_w: default_board_w(),
            board_h: default_board_h(),
            board_unlimited: true,
            saved_key: String::new(),
            remember_key: false,
            alarm: crate::alarm::AlarmConfig::default(),
            keymap: Default::default(),
            rail5_noted: true,
            gradient_noted: true,
            design_note: false,
            look_for_new: false,
            auto_update: false,
            looked_for_new: 0,
            image_h: default_image_h(),
            text_size: default_text_size(),
            text_mono: false,
            snap_grid: false,
            new_simple: true,
            video_terms: false,
            profiles: Vec::new(),
            deepseek_thinking: false,
            claude_cache: false,
            agent_destructive: false,
            agent_tools: Default::default(),
            max_concurrent: default_max_concurrent(),
            provider_concurrent: default_provider_concurrent(),
            reuse_unchanged: false,
            budget_usd: 0.0,
            budget_tokens: 0,
            keep_runs: default_keep_runs(),
            outside_text_gate: true,
            python_env_all: false,
            file_dir: String::new(),
            system_output: false,
            system_output_auto: false,
            auto_approve_nodes: AutoApprove::Ask,
            auto_approve_outside: AutoApprove::Ask,
            auto_approve_secs: default_auto_approve_secs(),
            system_output_folders: Vec::new(),
            presets: Vec::new(),
            skill_approvals: Vec::new(),
            skill_dirs: Vec::new(),
            skills_agents: true,
            skills_claude: false,
            skill_uploads: Vec::new(),
            doc_path: String::new(),
            prices: Vec::new(),
            recent_docs: Vec::new(),
            doc_dirty: false,
            doc_held: DocHeld::default(),
            doc_stamp: None,
            own_docs: Vec::new(),
            ui_scale: default_ui_scale(),
            otel_endpoint: String::new(),
            otel_headers: String::new(),
            otel_content: false,
            knowledge: Vec::new(),
            mcp_auto: Vec::new(),
            mcp_serve: false,
            mcp_serve_port: default_serve_port(),
            mcp_serve_token: String::new(),
            mcp_approvals: false,
            gemini_thinking: String::new(),
            search_provider: crate::web::SearchProvider::default(),
            search_session_key: String::new(),
            brave_key: String::new(),
            tavily_key: String::new(),
            serper_key: String::new(),
            search_max: default_search_max(),
            crawl_depth: 0,
            crawl_max_pages: default_crawl_pages(),
            crawl_allow_private: false,
            live_ai_web: true,
            auto_web: true,
            live_ai_native: false,
            live_ai_review: true,
            live_ai_review_other: false,
            live_ai_second: None,
            live_ai_pictures: true,
            live_ai_auto: false,
            live_ai_block: String::new(),
            assist: crate::assist::Prefs::default(),
            widget: crate::deskwidget::Prefs::default(),
            report_design: None,
            report_designs: Vec::new(),
            speech: crate::speech::SpeechConfig::default(),
            image_models: Default::default(),
        }
    }
}

/// The format of the files this version writes.
pub const DOC_VERSION: u32 = 1;

/// Whole save-file structure.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct StoredDoc {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub nodes: Vec<PromptNode>,
    #[serde(default)]
    pub next_id: usize,
    #[serde(default)]
    pub config: AppConfig,
    #[serde(default)]
    pub canvas: [f32; 2],
    #[serde(default = "default_zoom")]
    pub zoom: f32,
    #[serde(default)]
    pub mcp_servers: Vec<McpServerConfig>,
    /// Group frames on the canvas.
    #[serde(default)]
    pub groups: Vec<crate::node::CanvasGroup>,
    /// Sticky notes on the canvas.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<crate::node::CanvasNote>,
    /// Run variables (`{{var.name}}` in prompts), filled in when a run starts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vars: Vec<RunVar>,
    /// Came from a file, the clipboard or elsewhere and nobody on this PC has trusted it:
    /// acting nodes (code, sending, writing) ask before they run.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub untrusted: bool,
    /// The document's id and evaluation suites.
    #[serde(flatten, default)]
    pub extras: crate::versions::DocExtras,
    /// Values of the file this build does not know, read as their defaults: saving over the
    /// file loses them.
    #[serde(skip)]
    pub unread: Vec<String>,
}

/// One run variable of a canvas.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RunVar {
    pub name: String,
    #[serde(default)]
    pub value: String,
}

impl RunVar {
    /// Whether its value unlocks something, by its name or by what it is (`내 것` =
    /// `ghp_…`): it is left out of files and records.
    pub fn is_secret(&self) -> bool {
        looks_secret(&self.name) || is_credential(&self.value)
    }
}

impl StoredDoc {
    pub fn to_json(&self) -> Result<String, String> {
        // JSON has no NaN or infinity: serde writes them as `null`, which then fails the
        // whole file on load. Fixed on a copy, made only when one is there.
        let fixed;
        let doc = if all_finite(self) {
            self
        } else {
            let mut copy = self.clone();
            sanitize_floats(&mut copy);
            fixed = copy;
            &fixed
        };
        let mut value = serde_json::to_value(doc).map_err(|e| e.to_string())?;
        // A mode from a newer version goes back under its own name.
        for node in nodes_mut(&mut value) {
            if let Some(name) = node.remove("mode_name") {
                node.insert("mode".to_string(), name);
            }
        }
        serde_json::to_string_pretty(&value).map_err(|e| e.to_string())
    }

    /// Takes the canvas out and leaves the settings.
    pub fn empty_canvas(&mut self) {
        self.nodes.clear();
        self.notes.clear();
        self.groups.clear();
        self.vars.clear();
        self.next_id = self.next_id.max(1);
        self.untrusted = false;
        self.extras = Default::default();
        self.config.doc_path.clear();
        self.config.doc_dirty = false;
        self.config.doc_held = DocHeld::default();
        self.config.doc_stamp = None;
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        // Notepad and PowerShell save with a mark in front, which is no part of the JSON.
        let text = text.trim_start_matches('\u{feff}');
        let mut value: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        // A mode this version does not know would fail the whole file: it loads as
        // `Unknown` and keeps its name for the next save.
        for node in nodes_mut(&mut value) {
            let unknown = match node.get("mode") {
                Some(serde_json::Value::String(name)) => {
                    let known =
                        serde_json::from_value::<NodeMode>(serde_json::Value::String(name.clone()))
                            .is_ok_and(|m| m != NodeMode::Unknown);
                    (!known).then(|| name.clone())
                }
                _ => None,
            };
            if let Some(name) = unknown {
                node.insert("mode_name".to_string(), serde_json::Value::String(name));
            }
        }
        UNREAD.with(|u| u.borrow_mut().clear());
        let read = serde_json::from_value(value);
        let unread = UNREAD.with(|u| std::mem::take(&mut *u.borrow_mut()));
        let mut doc: Self = read.map_err(|e| e.to_string())?;
        doc.unread = unread;
        if doc.version > DOC_VERSION {
            doc.unread.push(format!("version {}", doc.version));
        }
        // Migrates the legacy single input of old saves to multiple inputs.
        for node in &mut doc.nodes {
            if node.inputs.is_empty() {
                if let Some(src) = node.input_legacy.take() {
                    node.inputs.push(src);
                }
            } else {
                node.input_legacy = None;
            }
        }
        sanitize_doc(&mut doc);
        let lang = doc.config.lang;
        crate::notelink::feed_notes(&mut doc.nodes, &doc.notes, lang);
        Ok(doc)
    }
}

/// The node objects of a document's JSON (none when the shape is unexpected).
fn nodes_mut(
    value: &mut serde_json::Value,
) -> impl Iterator<Item = &mut serde_json::Map<String, serde_json::Value>> {
    value
        .get_mut("nodes")
        .and_then(|n| n.as_array_mut())
        .into_iter()
        .flatten()
        .filter_map(|n| n.as_object_mut())
}

/// Repairs a loaded document: drops duplicate ids (keeping the first), restores next_id.
/// Dangling-input cleanup happens at the restore point (restore/apply_doc).
fn sanitize_doc(doc: &mut StoredDoc) {
    let mut seen = std::collections::HashSet::new();
    doc.nodes.retain(|n| seen.insert(n.id));
    bring_far_ids_near(doc);
    let max_id = doc.nodes.iter().map(|n| n.id).max().unwrap_or(0);
    doc.next_id = doc.next_id.max(max_id.saturating_add(1)).max(1);
    // A file can hold 1e39, which overflows f32 to infinity on load.
    sanitize_floats(doc);
}

/// Ids past this are no app's: one more than the largest number is no number, and the next
/// card made took an id that was there (12-22, N16).
const FAR_ID: usize = u32::MAX as usize;

/// Gives cards, groups and notes with ids near the largest number the ones after the rest,
/// their links with them.
fn bring_far_ids_near(doc: &mut StoredDoc) {
    fn renumber(ids: Vec<&mut usize>) -> std::collections::HashMap<usize, usize> {
        let mut next = ids.iter().map(|id| **id).filter(|id| *id < FAR_ID).max();
        let mut map = std::collections::HashMap::new();
        for id in ids.into_iter().filter(|id| **id >= FAR_ID) {
            let new = next.map_or(1, |n| n + 1);
            next = Some(new);
            map.insert(std::mem::replace(id, new), new);
        }
        map
    }
    let map = renumber(doc.nodes.iter_mut().map(|n| &mut n.id).collect());
    if !map.is_empty() {
        let to = |id: usize| map.get(&id).copied().unwrap_or(id);
        for n in &mut doc.nodes {
            n.inputs.iter_mut().for_each(|i| *i = to(*i));
            n.error_inputs = n.error_inputs.iter().map(|i| to(*i)).collect();
            n.input_branch = std::mem::take(&mut n.input_branch)
                .into_iter()
                .map(|(i, b)| (to(i), b))
                .collect();
        }
    }
    renumber(doc.groups.iter_mut().map(|g| &mut g.id).collect());
    let map = renumber(doc.notes.iter_mut().map(|n| &mut n.id).collect());
    for i in doc.nodes.iter_mut().flat_map(|n| &mut n.note_inputs) {
        *i = map.get(i).copied().unwrap_or(*i);
    }
    if doc.next_id >= FAR_ID {
        doc.next_id = 0;
    }
}

/// `v` when it is finite, else `default`.
fn finite_or(v: &mut f32, default: f32) {
    if !v.is_finite() {
        *v = default;
    }
}

/// A scale or size: finite and above zero, else `default`.
fn positive_or(v: &mut f32, default: f32) {
    if !v.is_finite() || *v <= 0.0 {
        *v = default;
    }
}

/// Largest card scale a file keeps: dragging has no limit now, but a card a thousand times
/// its width (300,000 points) is past any board, and a file's 3e38 overflowed the layout.
pub(crate) const MAX_CARD_SCALE: f32 = 1000.0;

/// One card's floats made finite (positions to 0, scales to 1, the rest to their default),
/// its scale within `MAX_CARD_SCALE` and its symbol words as long as their box allows.
pub(crate) fn sanitize_node_floats(n: &mut PromptNode) {
    for axis in n.pos.iter_mut() {
        finite_or(axis, 0.0);
    }
    positive_or(&mut n.width_scale, 1.0);
    positive_or(&mut n.height_scale, 1.0);
    positive_or(&mut n.fold_scale, 1.0);
    n.fold_scale = n.fold_scale.min(MAX_CARD_SCALE);
    n.width_scale = n.width_scale.min(MAX_CARD_SCALE);
    n.height_scale = n.height_scale.min(MAX_CARD_SCALE);
    finite_or(&mut n.pass_score, 0.0);
    n.temperature = n.temperature.filter(|t| t.is_finite());
    n.last_secs = n.last_secs.filter(|s| s.is_finite());
    n.last_cost = n.last_cost.filter(|c| c.is_finite());
    n.memo_style.size = n.memo_style.size.filter(|s| s.is_finite() && *s > 0.0);
    if let Some((cut, _)) = n
        .symbol_text
        .char_indices()
        .nth(crate::node::SYMBOL_TEXT_MAX)
    {
        n.symbol_text.truncate(cut);
    }
}

fn node_floats_ok(n: &PromptNode) -> bool {
    n.pos.iter().all(|v| v.is_finite())
        && n.width_scale.is_finite()
        && n.width_scale > 0.0
        && n.width_scale <= MAX_CARD_SCALE
        && n.height_scale.is_finite()
        && n.height_scale > 0.0
        && n.height_scale <= MAX_CARD_SCALE
        && n.fold_scale.is_finite()
        && n.fold_scale > 0.0
        && n.fold_scale <= MAX_CARD_SCALE
        && n.symbol_text
            .chars()
            .nth(crate::node::SYMBOL_TEXT_MAX)
            .is_none()
        && n.pass_score.is_finite()
        && n.temperature.is_none_or(f32::is_finite)
        && n.last_secs.is_none_or(f32::is_finite)
        && n.last_cost.is_none_or(f64::is_finite)
        && n.memo_style.size.is_none_or(|s| s.is_finite() && s > 0.0)
}

/// Every float a document holds outside the cards.
fn doc_floats_ok(doc: &StoredDoc) -> bool {
    let c = &doc.config;
    doc.zoom.is_finite()
        && doc.zoom > 0.0
        && doc.canvas.iter().all(|v| v.is_finite())
        && [c.board_w, c.board_h, c.image_h, c.text_size, c.ui_scale]
            .iter()
            .all(|v| v.is_finite())
        && c.budget_usd.is_finite()
        && c.speech.gnani.tts_speed.is_finite()
        && c.speech.gnani.tts_speed > 0.0
        && c.report_design.iter().all(design_sizes_ok)
        && c.report_designs.iter().all(|d| design_sizes_ok(&d.design))
        && doc
            .groups
            .iter()
            .all(|g| g.rect.iter().all(|v| v.is_finite()))
        && doc.notes.iter().all(|n| {
            n.pos.iter().chain(n.size.iter()).all(|v| v.is_finite())
                && n.style.size.is_none_or(f32::is_finite)
                && n.table
                    .as_ref()
                    .is_none_or(|t| t.widths.iter().chain(&t.heights).all(|w| w.is_finite()))
        })
        && doc.extras.ai_answers.iter().all(|a| a.secs.is_finite())
}

/// A report design's sizes: written as `null`, one failed every later save (the read-back
/// refused it) and the next start.
fn design_sizes_ok(d: &crate::reportdesign::Design) -> bool {
    d.title_pt.is_finite()
        && d.title_pt > 0.0
        && d.body_pt.is_finite()
        && d.body_pt > 0.0
        && d.pad.is_finite()
}

fn sanitize_design_sizes(d: &mut crate::reportdesign::Design) {
    positive_or(&mut d.title_pt, crate::reportdesign::default_title());
    positive_or(&mut d.body_pt, crate::reportdesign::default_body());
    finite_or(&mut d.pad, crate::reportdesign::default_pad());
}

fn all_finite(doc: &StoredDoc) -> bool {
    doc_floats_ok(doc) && doc.nodes.iter().all(node_floats_ok)
}

/// Makes every float of `doc` finite: written as JSON `null` (no NaN or infinity there),
/// one failed the whole file on load.
pub(crate) fn sanitize_floats(doc: &mut StoredDoc) {
    positive_or(&mut doc.zoom, default_zoom());
    for axis in doc.canvas.iter_mut() {
        finite_or(axis, 0.0);
    }
    let c = &mut doc.config;
    finite_or(&mut c.board_w, default_board_w());
    finite_or(&mut c.board_h, default_board_h());
    finite_or(&mut c.image_h, default_image_h());
    finite_or(&mut c.text_size, default_text_size());
    finite_or(&mut c.ui_scale, default_ui_scale());
    if !c.budget_usd.is_finite() {
        c.budget_usd = 0.0;
    }
    positive_or(
        &mut c.speech.gnani.tts_speed,
        crate::speech::GnaniSpeech::default().tts_speed,
    );
    for d in c.report_design.iter_mut() {
        sanitize_design_sizes(d);
    }
    for d in c.report_designs.iter_mut() {
        sanitize_design_sizes(&mut d.design);
    }
    for n in doc.nodes.iter_mut() {
        sanitize_node_floats(n);
    }
    for g in doc.groups.iter_mut() {
        for v in g.rect.iter_mut() {
            finite_or(v, 0.0);
        }
    }
    doc.notes.iter_mut().for_each(sanitize_note_floats);
    for a in doc.extras.ai_answers.iter_mut() {
        finite_or(&mut a.secs, 0.0);
    }
}

/// Numbers of a note no file can hold (`null` in it), put right.
pub(crate) fn sanitize_note_floats(n: &mut crate::node::CanvasNote) {
    for v in n.pos.iter_mut() {
        finite_or(v, 0.0);
    }
    finite_or(&mut n.size[0], 220.0);
    finite_or(&mut n.size[1], 150.0);
    n.style.size = n.style.size.filter(|s| s.is_finite() && *s > 0.0);
    if let Some(t) = n.table.as_mut() {
        if !t.widths.iter().all(|w| w.is_finite()) {
            t.widths.clear();
        }
        if !t.heights.iter().all(|h| h.is_finite()) {
            t.heights.clear();
        }
    }
}

/// Save-file path. `None` means the OS could not provide a path.
#[cfg(not(test))]
pub fn store_path() -> Option<std::path::PathBuf> {
    directories::ProjectDirs::from("com", "PromptCanvas", "prompt_canvas_gui")
        .map(|dirs| dirs.config_dir().join("prompt_canvas_gui.json"))
}

/// Tests get a per-thread temp file so they never read or overwrite the user's real save
/// (`directories` uses the Windows Known Folder API, so `APPDATA` overrides don't isolate it).
/// The folder is removed when the test process exits (it was left in %TEMP% after every
/// run). Per process, not per thread: a job thread of a test reads the same folder.
#[cfg(test)]
pub fn store_path() -> Option<std::path::PathBuf> {
    static CLEANUP: std::sync::Once = std::sync::Once::new();
    CLEANUP.call_once(|| {
        unsafe extern "C" {
            fn atexit(cb: extern "C" fn()) -> std::ffi::c_int;
        }
        extern "C" fn remove_test_store() {
            let _ = std::fs::remove_dir_all(test_store_dir());
        }
        // SAFETY: registers a plain function with the C runtime, called once at exit.
        unsafe {
            atexit(remove_test_store);
        }
    });
    let thread = format!("{:?}", std::thread::current().id())
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>();
    Some(test_store_dir().join(format!("{thread}.json")))
}

#[cfg(test)]
fn test_store_dir() -> std::path::PathBuf {
    static SWEEP: std::sync::Once = std::sync::Once::new();
    SWEEP.call_once(|| sweep_ended_runs_in(&std::env::temp_dir()));
    std::env::temp_dir().join(format!("pc_store_test_{}", std::process::id()))
}

/// Removes, from `dir`, the folders earlier test runs of this app left: the per-process
/// ones (the test store, the stand-in Desktop, …) stay until the process's last test, so
/// none of them was ever removed and %TEMP% gained a few at every run. Only folders named
/// as a test of this app names them, whose process has ended.
#[cfg(test)]
fn sweep_ended_runs_in(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(pid) = test_folder_pid(&name) else {
            continue;
        };
        if pid == std::process::id() || crate::instance::process_alive(pid) {
            continue;
        }
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// The process id in the name of a folder this app's tests make, if `name` is one:
/// `pc_store_test_<pid>`, `pc_sysout_<pid>`, `pc_img_win_<pid>_<tag>`, `pc_pdf_<pid>_<n>`,
/// `dataprof-en-<pid>` and `symphony-kb-<tag>-<pid>-<nanos>` (whose last number is a time,
/// not a process).
#[cfg(test)]
fn test_folder_pid(name: &str) -> Option<u32> {
    fn leading(rest: &str) -> Option<u32> {
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        let after = &rest[digits..];
        let ends = after.is_empty() || after.starts_with('_');
        (digits > 0 && ends).then(|| rest[..digits].parse().ok())?
    }
    for prefix in ["pc_store_test_", "pc_sysout_", "pc_img_win_", "pc_pdf_"] {
        if let Some(rest) = name.strip_prefix(prefix) {
            return leading(rest);
        }
    }
    if let Some(rest) = name.strip_prefix("dataprof-en-") {
        return (!rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
            .then(|| rest.parse().ok())?;
    }
    let rest = name.strip_prefix("symphony-kb-")?;
    let mut parts = rest.rsplitn(3, '-');
    let (nanos, pid, tag) = (parts.next()?, parts.next()?, parts.next()?);
    let number = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    (number(nanos) && number(pid) && !tag.is_empty()).then(|| pid.parse().ok())?
}

/// A temp folder for one test, removed when it goes out of scope (a failing assert
/// included): fixed per-process names were left behind in %TEMP%.
#[cfg(test)]
pub(crate) struct TestDir(std::path::PathBuf);

#[cfg(test)]
impl TestDir {
    pub(crate) fn new(tag: &str) -> TestDir {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("{tag}_{}_{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        TestDir(dir)
    }

    pub(crate) fn path(&self) -> &std::path::Path {
        &self.0
    }
}

#[cfg(test)]
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Moves an unreadable save file aside so seeding sample nodes and the next autosave
/// cannot overwrite it (e.g. a file written by a newer build with unknown values).
/// Returns where it went.
pub fn quarantine(path: &std::path::Path) -> Option<std::path::PathBuf> {
    keep_aside(path, "unreadable")
}

/// A copy of a save file of a newer build, before this one saves over it without what it
/// did not know (`StoredDoc::unread`). Returns where it went.
pub fn keep_newer(path: &std::path::Path) -> Option<std::path::PathBuf> {
    keep_aside(path, "newer")
}

/// A copy of the save file whose canvas ended the app twice as it opened, before a start
/// with an empty one. Returns where it went.
pub fn keep_crashing(path: &std::path::Path) -> Option<std::path::PathBuf> {
    keep_aside(path, "crashing")
}

fn keep_aside(path: &std::path::Path, why: &str) -> Option<std::path::PathBuf> {
    if !path.exists() {
        return None;
    }
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let aside = path.with_extension(format!("{why}-{stamp}.json"));
    std::fs::copy(path, &aside).ok()?;
    let bak = backup_path(path);
    if bak.exists() {
        let _ = std::fs::copy(&bak, aside.with_extension("json.bak"));
    }
    Some(aside)
}

impl StoredDoc {
    /// Copy for sharing (export): strips the saved API key and alarm tokens/webhooks.
    /// The document as written to a file of its own (Ctrl+S, "save as"): everything but
    /// what unlocks something. Opening a file never takes keys or tokens from it, so they
    /// would only travel with the file.
    pub fn without_secrets(&self) -> StoredDoc {
        self.clone().strip_secrets()
    }

    /// `without_secrets` of a document that is not needed as it is any more.
    pub fn strip_secrets(self) -> StoredDoc {
        let mut doc = self;
        doc.config.doc_path.clear();
        doc.config.recent_docs.clear();
        doc.config.prices.clear();
        doc.config.doc_dirty = false;
        doc.config.doc_held = DocHeld::default();
        doc.config.doc_stamp = None;
        doc.config.own_docs.clear();
        // A variable named like a secret keeps its name, not its value: this is the file
        // that gets passed around.
        for var in doc.vars.iter_mut().filter(|v| v.is_secret()) {
            var.value.clear();
        }
        doc.config.saved_key.clear();
        doc.config.remember_key = false;
        for profile in &mut doc.config.profiles {
            profile.saved_key.clear();
        }
        doc.config.alarm = crate::alarm::AlarmConfig::default();
        doc.config.brave_key.clear();
        doc.config.tavily_key.clear();
        doc.config.serper_key.clear();
        doc.config.otel_headers.clear();
        for server in &mut doc.mcp_servers {
            server.auth.clear();
            redact_server(server);
        }
        doc.config.mcp_serve = false;
        doc.config.mcp_serve_token.clear();
        doc.config.mcp_auto.clear();
        doc.config.speech.strip_secrets();
        doc
    }

    pub fn for_sharing(&self) -> StoredDoc {
        let mut doc = self.without_secrets();
        doc.config.saved_key.clear();
        doc.config.remember_key = false;
        for profile in &mut doc.config.profiles {
            profile.saved_key.clear();
        }
        doc.config.alarm = crate::alarm::AlarmConfig::default();
        // Whether this PC's person heard the rail went to five pages: not the next PC's.
        doc.config.rail5_noted = true;
        doc.config.gradient_noted = true;
        doc.config.design_note = false;
        doc.config.new_simple = true;
        doc.config.video_terms = false;
        doc.config.look_for_new = false;
        doc.config.auto_update = false;
        doc.config.looked_for_new = 0;
        doc.config.brave_key.clear();
        doc.config.tavily_key.clear();
        doc.config.serper_key.clear();
        // Programs of this PC, by paths that name the person. Opening a file never takes
        // servers from it: in a shared one they only told where things are (12-24, A9).
        doc.mcp_servers.clear();
        doc.config.mcp_serve = false;
        doc.config.mcp_serve_token.clear();
        // A folder on this PC means nothing (or the wrong thing) on another.
        doc.config.file_dir.clear();
        doc.config.system_output = false;
        doc.config.system_output_auto = false;
        doc.config.system_output_folders.clear();
        // Nobody on the next PC agreed to have their questions answered for them.
        doc.config.auto_approve_nodes = AutoApprove::Ask;
        doc.config.auto_approve_outside = AutoApprove::Ask;
        doc.config.auto_approve_secs = default_auto_approve_secs();
        doc.config.otel_endpoint.clear();
        doc.config.otel_headers.clear();
        doc.config.otel_content = false;
        // A dataset path is this PC's.
        for s in doc.extras.suites.iter_mut() {
            s.dataset.clear();
        }
        // What the canvas remembered is the person's, not part of the shared canvas.
        doc.extras.memory.clear();
        // Folders of this PC: the bases keep their names and settings, not where to read.
        for kb in doc.config.knowledge.iter_mut() {
            kb.folders.clear();
        }
        // Safety switches of this PC.
        doc.config.outside_text_gate = true;
        doc.config.python_env_all = false;
        // Trust is per PC: the next one decides for itself.
        doc.untrusted = false;
        for node in &mut doc.nodes {
            node.trust_inputs = false;
        }
        // Approvals and folders describe this PC; uploads point at one Claude workspace.
        doc.config.skill_approvals.clear();
        doc.config.skill_dirs.clear();
        doc.config.skill_uploads.clear();
        // Paths on this PC, which also show the user's folders (a card's picture and audio
        // too: `C:\Users\<name>\…`; the next PC drops any that are not its own media anyway).
        for node in &mut doc.nodes {
            node.attachments.clear();
            node.image_path = None;
            node.audio_path = None;
            node.form_file = None;
            // The answers say where files were saved too (12-23, s2).
            for text in [
                Some(&mut node.output),
                node.prev_output.as_mut(),
                node.kept_edit.as_mut(),
                node.said.as_mut(),
            ]
            .into_iter()
            .flatten()
            .chain(node.context.iter_mut().map(|c| &mut c.text))
            {
                *text = without_paths(text);
            }
            // The person's own words are theirs to share, but for the folder that has their
            // name: a sub-canvas's or a system output's path is of no use elsewhere.
            for text in [&mut node.prompt, &mut node.system, &mut node.memo] {
                *text = without_home(text);
            }
        }
        for var in &mut doc.vars {
            var.value = without_home(&var.value);
        }
        // What was asked about too: the results it holds say where files were saved.
        for a in &mut doc.extras.ai_answers {
            a.each_text(&|text| *text = without_paths(text));
            // The passages of the person's own documents and of the canvas memory it was
            // written with: the memory itself is not shared either.
            for s in &mut a.sources {
                s.excerpt.clear();
            }
        }
        // A picture note's copy sits in this PC's app folder, under the user's name: the
        // note stays a picture note, shown as missing on the next PC.
        for note in &mut doc.notes {
            if note.image.is_some() {
                note.image = Some(String::new());
            }
            note.text = without_home(&note.text);
            for cell in note.table.iter_mut().flat_map(|t| &mut t.rows).flatten() {
                *cell = without_home(cell);
            }
        }
        // This PC's speech settings: engines, languages and service addresses (a company's
        // own endpoint). Opening a file never takes them from it: in a shared file they
        // only gave this PC's setup away.
        doc.config.speech = crate::speech::SpeechConfig::default();
        doc.config.image_models = Default::default();
        // The person's own lists, not the canvas: their saved instructions and report
        // designs.
        doc.config.presets.clear();
        doc.config.report_designs.clear();
        doc.config.keymap.clear();
        doc.config.assist = crate::assist::Prefs::default();
        doc.config.widget = crate::deskwidget::Prefs::default();
        // Switches that loosen this PC's safety: the next one decides for itself.
        doc.config.mcp_approvals = false;
        doc.config.agent_destructive = false;
        doc.config.agent_tools.clear();
        doc.config.crawl_allow_private = false;
        // A key put in an endpoint's query (`?key=…`) or login goes with the file otherwise.
        doc.config.endpoint = redact_url(&doc.config.endpoint);
        for profile in &mut doc.config.profiles {
            profile.endpoint = redact_url(&profile.endpoint);
        }
        doc
    }
}

/// What looks like a key or a login in someone's own words.
pub(crate) static CREDENTIAL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(concat!(
        // Keys by their makers' marks.
        r"\b(?:sk-[A-Za-z0-9_-]{16,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}",
        r"|xox[abprs]-[A-Za-z0-9-]{10,}|AIza[A-Za-z0-9_-]{30,}|AKIA[A-Z0-9]{16}\b)",
        // A login typed into a header or an address, not `{{env:…}}`.
        r"|(?i:(?:authorization|api[_-]?key|token|password)\s*[:=]\s*(?:bearer\s+|basic\s+)?)[A-Za-z0-9+/_.~-]{12,}",
        r"|://[^/\s:@]+:[^/\s@{]+@",
    ))
    .unwrap()
});

/// Whether `value` is a key or a login and nothing else, as its maker writes them.
fn is_credential(value: &str) -> bool {
    let one = value.trim();
    let one = one
        .strip_prefix("Bearer ")
        .or_else(|| one.strip_prefix("Basic "))
        .unwrap_or(one);
    !one.contains(char::is_whitespace) && CREDENTIAL.is_match(one)
}

/// The nodes of a canvas to hand on whose own words hold what looks like a key or a login
/// (an HTTP node's header typed in, a token in a prompt), and its variables that do. The
/// words are the person's, so they are left as they are, and the person is told.
pub fn holds_credentials(doc: &StoredDoc) -> Vec<String> {
    let nodes = doc
        .nodes
        .iter()
        .filter(|n| CREDENTIAL.is_match(&n.prompt) || CREDENTIAL.is_match(&n.system))
        .map(|n| n.title.clone());
    let vars = doc
        .vars
        .iter()
        .filter(|v| CREDENTIAL.is_match(&v.value))
        .map(|v| format!("{{{{var.{}}}}}", v.name));
    nodes.chain(vars).collect()
}

/// `url` without its login and without query values whose names look like secrets.
/// Anything that is not a URL (a `{model}` template still parses) is left as it is.
fn redact_url(url: &str) -> String {
    let Ok(mut parsed) = reqwest::Url::parse(url.trim()) else {
        return url.to_string();
    };
    let secret_query = parsed.query_pairs().any(|(k, _)| may_be_secret(&k));
    if !secret_query && parsed.username().is_empty() && parsed.password().is_none() {
        return url.to_string();
    }
    let _ = parsed.set_username("");
    let _ = parsed.set_password(None);
    if secret_query {
        let kept: Vec<(String, String)> = parsed
            .query_pairs()
            .filter(|(k, _)| !may_be_secret(k))
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        if kept.is_empty() {
            parsed.set_query(None);
        } else {
            parsed.query_pairs_mut().clear().extend_pairs(kept);
        }
    }
    // The template's braces come back percent-encoded from the parser.
    parsed.to_string().replace("%7B", "{").replace("%7D", "}")
}

/// One node's settings as the opened file had them, where opening changed them.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HeldNode {
    pub id: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sched_enabled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub watch_files: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trust_inputs: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form_file: Option<String>,
}

/// What opening a document switched off or dropped so nothing in it runs or reads this
/// PC's files unasked. Saving the same document puts each back unless it was changed
/// since: reopening and saving one's own file used to strip it for good.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DocHeld {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<HeldNode>,
    /// Memory items (key, text) the file had as approved, marked outside on opening.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub memory: Vec<(String, String)>,
}

impl DocHeld {
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.memory.is_empty()
    }

    /// What `opened` has that opening it takes away. `kept_audio`/`kept_image`: whether
    /// a path stays, `kept_forms`: whether forms do (the same tests the opening applies).
    pub fn of(
        opened: &StoredDoc,
        kept_audio: impl Fn(&str) -> bool,
        kept_image: impl Fn(&str) -> bool,
        kept_forms: bool,
    ) -> DocHeld {
        let nodes = opened
            .nodes
            .iter()
            .map(|n| HeldNode {
                id: n.id,
                attachments: n.attachments.clone(),
                sched_enabled: n.sched.enabled,
                watch_files: n.watch_files,
                trust_inputs: n.trust_inputs,
                audio_path: n.audio_path.clone().filter(|p| !kept_audio(p)),
                image_path: n.image_path.clone().filter(|p| !kept_image(p)),
                form_file: n.form_file.clone().filter(|_| !kept_forms),
            })
            .filter(|h| {
                *h != HeldNode {
                    id: h.id,
                    ..HeldNode::default()
                }
            })
            .collect();
        let memory = opened
            .extras
            .memory
            .iter()
            .filter(|i| !i.outside)
            .map(|i| (i.key.clone(), i.text.clone()))
            .collect();
        DocHeld { nodes, memory }
    }

    /// Puts back into `doc` each held value whose field still has what opening left there.
    pub fn restore_into(&self, doc: &mut StoredDoc) {
        for held in &self.nodes {
            let Some(node) = doc.nodes.iter_mut().find(|n| n.id == held.id) else {
                continue;
            };
            if node.attachments.is_empty() {
                node.attachments = held.attachments.clone();
            }
            if !node.sched.enabled && held.sched_enabled {
                node.sched.enabled = true;
            }
            if !node.watch_files && held.watch_files {
                node.watch_files = true;
            }
            if !node.trust_inputs && held.trust_inputs {
                node.trust_inputs = true;
            }
            if node.audio_path.is_none() {
                node.audio_path = held.audio_path.clone();
            }
            if node.image_path.is_none() {
                node.image_path = held.image_path.clone();
            }
            if node.form_file.is_none() {
                node.form_file = held.form_file.clone();
            }
        }
        for item in doc.extras.memory.iter_mut().filter(|i| i.outside) {
            if self
                .memory
                .iter()
                .any(|(k, text)| *k == item.key && *text == item.text)
            {
                item.outside = false;
            }
        }
    }
}

/// The words of a name, in small letters: `max_tokens`, `maxTokens`, `API-KEY2`.
fn name_words(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut out = vec![String::new()];
    for (i, c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            out.push(String::new());
            continue;
        }
        let before = i.checked_sub(1).map(|p| chars[p]);
        let after = chars.get(i + 1);
        let hump = c.is_uppercase()
            && before.is_some_and(|b| {
                b.is_lowercase() || (b.is_uppercase() && after.is_some_and(|a| a.is_lowercase()))
            });
        let digits =
            before.is_some_and(|b| b.is_alphanumeric() && b.is_ascii_digit() != c.is_ascii_digit());
        if hump || digits {
            out.push(String::new());
        }
        if let Some(word) = out.last_mut() {
            word.extend(c.to_lowercase());
        }
    }
    out.retain(|w| !w.is_empty());
    out
}

/// Everyday words that end in `key`.
const PLAIN_KEYS: &[&str] = &[
    "monkey", "donkey", "turkey", "hockey", "jockey", "whiskey", "hotkey", "mickey", "turnkey",
    "lackey", "flunkey", "malarkey", "pokey", "smokey",
];

/// What a `key` is of when it opens nothing: a table's, a map's, a keyboard's.
const PLAIN_KEY_OF: &[&str] = &[
    "primary",
    "foreign",
    "public",
    "sort",
    "partition",
    "group",
    "map",
    "json",
    "dict",
    "cache",
    "object",
    "row",
    "column",
    "col",
    "item",
    "index",
    "lookup",
    "join",
    "hot",
    "answer",
    "shortcut",
    "composite",
    "unique",
    "natural",
    "message",
    "field",
];

/// What `key` stands before when it means the main one.
const MAIN_THING: &[&str] = &[
    "point", "message", "takeaway", "feature", "metric", "idea", "finding", "insight", "result",
    "fact", "figure", "term", "word", "phrase", "question", "issue", "risk", "player", "account",
    "person",
];

/// Whose keys and tokens people keep: `KEY_OPENAI`, `slack_tokens`.
const SERVICES: &[&str] = &[
    "github",
    "gitlab",
    "slack",
    "discord",
    "telegram",
    "notion",
    "stripe",
    "twilio",
    "jira",
    "figma",
    "npm",
    "naver",
    "kakao",
    "aws",
    "azure",
    "google",
    "supabase",
    "firebase",
    "vercel",
    "cloudflare",
    "ssh",
];

/// Those whose `tokens` are counted: `KEY_CLAUDE` opens something, `claude_tokens` do not.
const MODEL_MAKERS: &[&str] = &[
    "openai",
    "anthropic",
    "claude",
    "gemini",
    "deepseek",
    "meta",
    "mistral",
    "cohere",
    "groq",
    "openrouter",
    "huggingface",
    "hf",
    "brave",
    "tavily",
    "serper",
];

/// What stands before `tokens` that open something.
const OPENING: &[&str] = &[
    "api", "access", "refresh", "bot", "bearer", "secret", "private", "personal", "deploy",
    "service",
];

/// What stands before `token` when it is a number of them.
const COUNT_OF: &[&str] = &[
    "max",
    "maximum",
    "min",
    "minimum",
    "num",
    "number",
    "total",
    "sum",
    "average",
    "avg",
    "per",
    "used",
    "remaining",
    "context",
];

/// What stands after `token` when it is a number of them, or a setting of one.
const TOKENS_WHAT: &[&str] = &[
    "count",
    "counts",
    "counter",
    "limit",
    "limits",
    "budget",
    "total",
    "sum",
    "used",
    "usage",
    "price",
    "cost",
    "costs",
    "size",
    "length",
    "len",
    "rate",
    "left",
    "remaining",
    "window",
    "per",
    "num",
    "number",
    "max",
    "min",
    "type",
    "kind",
    "format",
    "name",
    "symbol",
    "address",
    "id",
    "url",
    "uri",
    "expiry",
    "expires",
    "ttl",
];

/// What stands after `auth` when the two name a setting, not a login.
const AUTH_SETTING: &[&str] = &[
    "type", "method", "mode", "url", "uri", "server", "provider", "enabled", "required", "scheme",
    "domain", "level", "flow", "status",
];

/// Whether a variable, an option or a setting of this name holds something that unlocks:
/// its value is left out of files and records. Told by the words of the name and what the
/// name is of: `bot_token` and `api_key` are, `max_tokens`, `token_count`, `key_points` and
/// `primary_key` are not. Told by any part of it, those were saved empty (12-24, A10).
pub fn looks_secret(name: &str) -> bool {
    let flat = name.to_lowercase().replace([' ', '_', '-'], "");
    if [
        "비밀번호",
        "비번",
        "암호",
        "인증키",
        "비밀키",
        "api키",
        "인증토큰",
        "접근토큰",
    ]
    .iter()
    .any(|w| flat.contains(w))
    {
        return true;
    }
    let words = name_words(name);
    let opens = |w: &String| {
        [
            "password",
            "passwd",
            "passphrase",
            "credential",
            "bearer",
            "apikey",
        ]
        .iter()
        .any(|s| w.contains(s))
            || w == "pwd"
            || (w.contains("secret")
                && !["secretar", "secreti", "secrete"]
                    .iter()
                    .any(|s| w.starts_with(s)))
    };
    if words.iter().any(opens) {
        return true;
    }
    let login = |i: usize| {
        (words[i].ends_with("auth")
            || words[i].starts_with("authoriz")
            || words[i].starts_with("authoris")
            || words[i].starts_with("authenticat"))
            // `authorized_users`, `authenticated`: who may, not what opens.
            && !words[i].ends_with("ed")
            && words.get(i + 1).is_none_or(|w| !AUTH_SETTING.contains(&w.as_str()))
    };
    if (0..words.len()).any(login) {
        return true;
    }
    // `access_key_id`: a key's kind right before it.
    let of_a_lock = |w: &String| {
        [
            "api",
            "access",
            "secret",
            "private",
            "signing",
            "encryption",
            "master",
        ]
        .contains(&w.as_str())
    };
    if words
        .windows(2)
        .any(|w| of_a_lock(&w[0]) && (w[1] == "key" || w[1] == "keys"))
    {
        return true;
    }
    // Whose it is may stand after it: `TOKEN_GITHUB`, `github_token_work`, `KEY_OPENAI`,
    // `access_tokens`. Told by the last word only, their values were saved (12-24).
    let is = |i: Option<usize>, lists: &[&[&str]]| {
        let word = i.and_then(|i| words.get(i));
        word.is_some_and(|w| lists.iter().any(|l| l.contains(&w.as_str())))
    };
    let whose = |i: usize| {
        let (before, after) = (i.checked_sub(1), Some(i + 1));
        match words[i].as_str() {
            "tokens" => is(before, &[OPENING, SERVICES]) && !is(after, &[TOKENS_WHAT]),
            "key" | "keys" => {
                let main = words
                    .get(i + 1)
                    .is_some_and(|w| MAIN_THING.contains(&w.trim_end_matches('s')));
                is(after, &[SERVICES, MODEL_MAKERS])
                    || (is(before, &[SERVICES, MODEL_MAKERS]) && !main)
            }
            w => {
                (w.ends_with("token") || w == "토큰")
                    && !is(before, &[COUNT_OF])
                    && !is(after, &[TOKENS_WHAT])
            }
        }
    };
    if (0..words.len()).any(whose) {
        return true;
    }
    // What the name is of: its last word, but for a number or the place it is for.
    let place = |w: &String| {
        w.chars().all(|c| c.is_ascii_digit())
            || [
                "prod", "dev", "test", "live", "staging", "old", "new", "value",
            ]
            .contains(&w.as_str())
    };
    let Some(at) = words.iter().rposition(|w| !place(w)) else {
        return false;
    };
    let word = words[at].as_str();
    if word == "keys" {
        return at == 0;
    }
    word.ends_with("key")
        && !PLAIN_KEYS.contains(&word)
        && (at == 0 || !PLAIN_KEY_OF.contains(&words[at - 1].as_str()))
}

/// The wide net, for where a miss costs more than a false alarm: an environment variable
/// handed to a script, a value in an address.
pub fn may_be_secret(name: &str) -> bool {
    let n = name.trim_start_matches('-').to_ascii_lowercase();
    looks_secret(name)
        || [
            "token",
            "key",
            "secret",
            "passw",
            "auth",
            "bearer",
            "credential",
            "signature",
        ]
        .iter()
        .any(|w| n.contains(w))
}

/// `text` without where its files are on this PC: a line the app wrote to say where it saved
/// something (`[이미지 저장됨] C:\…\a.png`, in any language) or that lists a file keeps the
/// file's name, and the person's own folder, whose name is theirs, is `~`.
///
/// Only those lines: any bracketed word before a slash was taken for one, and
/// `[TIP] /clear …` lost its slash (12-24, A9).
pub(crate) fn without_paths(text: &str) -> String {
    static SAVED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        let marks: Vec<String> = [
            "[저장됨] {path}",
            "[이미지 저장됨] {path}",
            "[오디오 저장됨] {path}",
        ]
        .into_iter()
        .flat_map(crate::i18n::in_every_language)
        .filter_map(|text| text.strip_suffix("{path}"))
        .map(|mark| regex::escape(mark.trim()))
        .collect();
        regex::Regex::new(&format!(
            r"(?m)^(\s*(?:{})\s*)(?:[A-Za-z]:[\\/]|\\\\|/)(?:[^\n]*[\\/])?([^\\/\n]+)$",
            marks.join("|")
        ))
        .unwrap()
    });
    static LISTED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?m)^(\s*- )(?:[A-Za-z]:[\\/]|\\\\)(?:[^\n]*[\\/])?([^\\/\n]+)$")
            .unwrap()
    });
    // Off Windows a path begins as `- /clear` does: only one in the person's folder is listed.
    static LISTED_HOME: std::sync::LazyLock<Option<regex::Regex>> =
        std::sync::LazyLock::new(|| {
            let dirs = directories::UserDirs::new()?;
            listed_in(&dirs.home_dir().display().to_string())
        });
    let text = SAVED.replace_all(text, "$1$2");
    let text = LISTED.replace_all(&text, "$1$2");
    match &*LISTED_HOME {
        Some(listed) => without_home(&listed.replace_all(&text, "$1$2")),
        None => without_home(&text),
    }
}

/// Finds a line that lists a file in folder `home` (`- /home/kim/a/b.png`).
fn listed_in(home: &str) -> Option<regex::Regex> {
    let home = home.trim_end_matches('/');
    if !home.starts_with('/') {
        return None;
    }
    let home = regex::escape(home);
    regex::Regex::new(&format!(r"(?m)^(\s*- ){home}/(?:[^\n]*/)?([^/\n]+)$")).ok()
}

/// `text` with the person's own folder, whose name is theirs, as `~`.
pub(crate) fn without_home(text: &str) -> String {
    static HOME: std::sync::LazyLock<Option<regex::Regex>> = std::sync::LazyLock::new(|| {
        let home = directories::UserDirs::new()?
            .home_dir()
            .display()
            .to_string();
        home_pattern(&home)
    });
    match &*HOME {
        Some(home) => home.replace_all(text, "~$1").into_owned(),
        None => text.to_string(),
    }
}

/// The canvas file a sub-canvas card names. With `~` for the person's own folder, as a
/// copied card and a shared canvas have it (`without_home`): pasted into the app after a
/// restart, the card named a file that is not there (12-24).
pub(crate) fn canvas_path(spec: &str) -> std::path::PathBuf {
    let spec = spec.trim().trim_matches('"');
    let inside = spec
        .strip_prefix('~')
        .filter(|rest| rest.starts_with(['/', '\\']))
        .map(|rest| rest.trim_start_matches(['/', '\\']));
    match inside.zip(directories::UserDirs::new()) {
        Some((rest, dirs)) if cfg!(windows) => dirs.home_dir().join(rest),
        Some((rest, dirs)) => dirs.home_dir().join(rest.replace('\\', "/")),
        None => spec.into(),
    }
}

/// Finds folder `home`, with either slash and as JSON writes it (`C:\\Users\\…`).
fn home_pattern(home: &str) -> Option<regex::Regex> {
    let parts: Vec<String> = home
        .split(['\\', '/'])
        .filter(|p| !p.is_empty())
        .map(regex::escape)
        .collect();
    if parts.len() < 2 {
        return None;
    }
    let lead = if home.starts_with('/') { "/" } else { "" };
    // To the end of the name: `C:\Users\kim` is not the start of `C:\Users\kimberly`.
    let all = parts.join(r"(?:\\{1,2}|/)");
    regex::Regex::new(&format!(r#"(?i){lead}{all}([\\/\s"'`)\],;:]|$)"#)).ok()
}

/// Removes secrets an MCP server definition may carry: the query and `user:pass@` of a
/// remote URL, `--token X` / `--api-key=X` / `API_KEY=X` style arguments.
pub fn redact_server(server: &mut McpServerConfig) {
    if server.is_http()
        && let Ok(mut url) = reqwest::Url::parse(server.command.trim())
        && (url.query().is_some() || !url.username().is_empty() || url.password().is_some())
    {
        url.set_query(None);
        let _ = url.set_username("");
        let _ = url.set_password(None);
        server.command = url.to_string();
    }
    let mut redact_next = false;
    for arg in &mut server.args {
        if redact_next {
            *arg = "<redacted>".to_string();
            redact_next = false;
            continue;
        }
        if let Some((name, _)) = arg.split_once('=') {
            if looks_secret(name) {
                *arg = format!("{name}=<redacted>");
            }
        } else if arg.starts_with('-') && looks_secret(arg) {
            redact_next = true;
        }
    }
}

/// Writes `bytes` to a file a person picked, whole or not at all: beside it first, then in
/// its place. Written straight into it, a full disk took the file that was there with it
/// (12-23, s5).
pub(crate) fn replace_file(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let name = path
        .file_name()
        .map_or_else(Default::default, |n| n.to_string_lossy().into_owned());
    let tmp = path.with_file_name(format!("{name}.{}.tmp", crate::media::unique_stem("w")));
    let made = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp);
    let mut file = match made {
        Ok(file) => file,
        // A folder that takes no new files, with this one in it to write to.
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && path.is_file() => {
            return std::fs::write(path, bytes);
        }
        Err(e) => return Err(e),
    };
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    written
        .and_then(|()| std::fs::rename(&tmp, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
}

/// How old the `.bak` copy gets before a save refreshes it.
pub const BACKUP_EVERY: std::time::Duration = std::time::Duration::from_secs(300);

pub fn save_to(path: &std::path::Path, doc: &StoredDoc) -> Result<(), String> {
    save_text_to(path, &doc.to_json()?)
}

/// `save_to` for a file to hand on: no `.bak` next to it, which held what an earlier export
/// had and went along with the folder (12-22, N15).
pub fn export_to(path: &std::path::Path, doc: &StoredDoc) -> Result<(), String> {
    write_doc(path, &doc.to_json()?, false)
}

/// Writes a document's text to `path` (temp file, flush, rename). Text that does not read
/// back as a document never replaces the file: the old one stays and the error says why.
pub fn save_text_to(path: &std::path::Path, text: &str) -> Result<(), String> {
    write_doc(path, text, true)
}

fn write_doc(path: &std::path::Path, text: &str, keep_old: bool) -> Result<(), String> {
    // Read back the way a start reads it: a file that saves but does not load lost
    // everything at the next start (a NaN written as `null` did).
    if let Err(e) = serde_json::from_str::<StoredDoc>(text) {
        return Err(format!(
            "저장할 내용을 다시 읽을 수 없어 이전 파일을 그대로 두었습니다 ({e})"
        ));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // One write at a time, in the order asked: a Ctrl+S that gave up waiting for a slow
    // autosave wrote the same temp file at once, and the two came out interleaved.
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let _turn = WRITING.lock().unwrap_or_else(|p| p.into_inner());
    // First writes to a temp file in the same folder and flushes it to disk.
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.{}-{seq}.tmp", std::process::id()));
    let written = (|| {
        use std::io::Write as _;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()
    })();
    if let Err(e) = written {
        // A full disk left one temp file per retry, every half second.
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    // Copies the existing file as a previous-generation backup (a copy, not a move,
    // so the window where the main file could vanish on power loss is narrower).
    if keep_old && path.exists() {
        let bak = backup_path(path);
        // The previous generation, not every save's: copying a 20 MB file at each autosave
        // doubled what a run wrote. A backup a few minutes old is as good to come back to.
        let stale = std::fs::metadata(&bak)
            .and_then(|m| m.modified())
            .map_or(true, |at| {
                at.elapsed().map_or(true, |age| age >= BACKUP_EVERY)
            });
        if stale {
            let _ = std::fs::copy(path, &bak);
        }
        // No removing first: `rename` replaces the file on Windows too (MoveFileEx with
        // REPLACE_EXISTING), and in between there was no main file at all.
    }
    // Moves the temp file into place. Restores from backup on failure.
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        if keep_old && !path.exists() {
            let bak = backup_path(path);
            let _ = std::fs::rename(&bak, path);
        }
        e.to_string()
    })
}

/// Writes the autosave file on its own thread. Flushing a 2 MB canvas to disk took from 12 to
/// over 150 ms, a visible stall every half second while editing.
#[derive(Default)]
pub struct AutosaveWorker {
    running: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    /// When the running write started, and how long the last one took.
    started: Option<std::time::Instant>,
    last_took: std::time::Duration,
}

impl AutosaveWorker {
    #[cfg(test)]
    pub fn start(&mut self, path: std::path::PathBuf, doc: StoredDoc) {
        self.start_with(path, move || doc);
    }

    /// Writes the document `doc` makes, made on the writing thread.
    pub fn start_with(
        &mut self,
        path: std::path::PathBuf,
        doc: impl FnOnce() -> StoredDoc + Send + 'static,
    ) {
        let (tx, rx) = std::sync::mpsc::channel();
        crate::aside::spawn("autosave", move || {
            let _ = tx.send(save_to(&path, &doc()));
        });
        self.running = Some(rx);
        self.started = Some(std::time::Instant::now());
    }

    /// How long the last finished write took (zero before the first).
    pub fn last_took(&self) -> std::time::Duration {
        self.last_took
    }

    pub fn busy(&self) -> bool {
        self.running.is_some()
    }

    /// As if the last write had taken `took`.
    #[cfg(test)]
    pub fn pretend_took(&mut self, took: std::time::Duration) {
        self.last_took = took;
    }

    /// A write that only ends when the returned sender says so.
    #[cfg(test)]
    pub fn pretend_running(&mut self) -> std::sync::mpsc::Sender<Result<(), String>> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.running = Some(rx);
        tx
    }

    /// The result of a write that has ended since the last call.
    pub fn finished(&mut self) -> Option<Result<(), String>> {
        use std::sync::mpsc::TryRecvError;
        let result = match self.running.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("save thread stopped".to_string()),
        };
        self.running = None;
        if let Some(at) = self.started.take() {
            self.last_took = at.elapsed();
        }
        Some(result)
    }

    /// Blocks until a running write has ended: the file is then safe to write or to exit on.
    pub fn wait(&mut self) -> Option<Result<(), String>> {
        let result = self
            .running
            .take()?
            .recv_timeout(std::time::Duration::from_secs(if cfg!(test) {
                120
            } else {
                10
            }))
            .map_err(|e| e.to_string())
            .and_then(|r| r);
        if let Some(at) = self.started.take() {
            self.last_took = at.elapsed();
        }
        Some(result)
    }
}

/// Canvases replaced by opening a file or starting new, kept on disk.
pub const KEEP_REPLACED: usize = 5;

/// Folder of the replaced canvases, next to the save file (`…/prompt_canvas_gui-replaced`).
pub fn replaced_dir() -> Option<std::path::PathBuf> {
    let store = store_path()?;
    let stem = store.file_stem()?.to_string_lossy().to_string();
    Some(store.with_file_name(format!("{stem}-replaced")))
}

/// Writes the canvas about to be replaced into `dir` and keeps the newest `KEEP_REPLACED`.
/// Undo only reaches back 50 steps in memory (and not the AI answers): after a restart an
/// unsaved canvas that was opened over was gone.
pub fn keep_replaced(dir: &std::path::Path, doc: &StoredDoc) -> Result<std::path::PathBuf, String> {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S%.3f");
    let path = dir.join(format!("replaced-{stamp}-{seq:04}.json"));
    save_to(&path, doc)?;
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("replaced-") && n.ends_with(".json"))
                })
                .collect()
        })
        .unwrap_or_default();
    // One opened from here and saved again (it has a backup beside it) is a document the
    // person works in: it was deleted with the rest (12-26, A2).
    files.retain(|p| !backup_path(p).exists());
    // The names sort by time.
    files.sort();
    let extra = files.len().saturating_sub(KEEP_REPLACED);
    for old in files.into_iter().take(extra) {
        let _ = std::fs::remove_file(&old);
    }
    Ok(path)
}

/// Previous-generation backup path ("...json" → "...json.bak").
pub fn backup_path(path: &std::path::Path) -> std::path::PathBuf {
    // One of the app's own type has a backup of its own beside that of a `.json` of its name.
    let own = path
        .extension()
        .is_some_and(|e| e == crate::recent::EXTENSION);
    path.with_extension(if own { "symphony.bak" } else { "json.bak" })
}

pub fn load_from(path: &std::path::Path) -> Result<StoredDoc, String> {
    load_checked(path).map(|loaded| loaded.doc)
}

/// A loaded document and, when it came from the `.bak` copy, why the main file was not
/// used (missing or unreadable).
pub struct Loaded {
    pub doc: StoredDoc,
    pub main_failed: Option<String>,
    /// It came with its files (`bundle`).
    pub bundled: bool,
}

/// Said of a JSON file that is something else than a canvas.
pub const NOT_A_CANVAS: &str = "캔버스 파일이 아닌 JSON입니다. 표로 쓰려면 창에 끌어다 놓으세요";

/// Whether `text`, read as a document, is one. Any JSON object reads as an empty canvas, and
/// Ctrl+S then wrote that over the person's data.
fn is_document(text: &str, doc: &StoredDoc) -> bool {
    if !doc.nodes.is_empty() || !doc.notes.is_empty() || !doc.groups.is_empty() {
        return true;
    }
    // An empty canvas of this app: every file it writes has these.
    let head: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default();
    head.is_empty()
        || ["nodes", "config", "canvas"]
            .iter()
            .any(|key| head.contains_key(*key))
}

/// `load_from` that says when it fell back to the backup: done quietly, the unreadable
/// newer file was rotated away by the next saves and nobody knew a step was lost.
pub fn load_checked(path: &std::path::Path) -> Result<Loaded, String> {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
    {
        return crate::bundle::load(path);
    }
    let main = std::fs::read_to_string(path)
        .map_err(|e| e.to_string())
        .and_then(|text| {
            let doc = StoredDoc::from_json(&text)?;
            if is_document(&text, &doc) {
                Ok(doc)
            } else {
                Err(NOT_A_CANVAS.to_string())
            }
        });
    match main {
        Ok(doc) => Ok(Loaded {
            doc,
            main_failed: None,
            bundled: false,
        }),
        Err(first) => {
            let bak = backup_path(path);
            let btext = std::fs::read_to_string(&bak).map_err(|_| first.clone())?;
            Ok(Loaded {
                doc: StoredDoc::from_json(&btext)?,
                main_failed: Some(first),
                bundled: false,
            })
        }
    }
}

/// Removes temp files earlier saves of `path` left behind (a crash or a full disk between
/// writing and renaming). Only another process's, and only one no longer running: this
/// one's may be being written right now.
pub fn remove_stale_tmp(path: &std::path::Path) -> usize {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return 0;
    };
    let prefix = format!("{}.", name.to_string_lossy());
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for e in entries.flatten() {
        let file = e.file_name().to_string_lossy().into_owned();
        // `<name>.<pid>-<seq>.tmp`
        let Some(pid) = file
            .strip_prefix(&prefix)
            .and_then(|rest| rest.strip_suffix(".tmp"))
            .and_then(|mid| mid.split_once('-'))
            .and_then(|(pid, seq)| {
                seq.parse::<u64>().ok()?;
                pid.parse::<u32>().ok()
            })
        else {
            continue;
        };
        if pid != std::process::id()
            && !crate::instance::process_alive(pid)
            && std::fs::remove_file(e.path()).is_ok()
        {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::ContextBlock;

    /// P8: a test run removes the folders earlier runs left whose process has ended, and
    /// nothing else: its own, other programs', and a name whose last number is a time.
    #[test]
    fn a_test_run_sweeps_the_folders_of_ended_runs() {
        assert_eq!(test_folder_pid("pc_store_test_123"), Some(123));
        assert_eq!(test_folder_pid("pc_img_win_77_output"), Some(77));
        assert_eq!(test_folder_pid("pc_pdf_9_0"), Some(9));
        assert_eq!(test_folder_pid("dataprof-en-31"), Some(31));
        assert_eq!(
            test_folder_pid("symphony-kb-suite-stop-4242-1766000000000000000"),
            Some(4242)
        );
        for not_ours in [
            "symphony-kb-x-1766000000000000000",
            "pc_store_test_12abc",
            "pc_sysout_full.txt",
            "praatio-studio-review 3",
            "pc_store_test_",
        ] {
            assert_eq!(test_folder_pid(not_ours), None, "{not_ours}");
        }
        let root = TestDir::new("sweep");
        let dead = 4_294_967_290_u32;
        let me = std::process::id();
        let names = [
            format!("pc_store_test_{dead}"),
            format!("symphony-kb-paid-{dead}-1766000000000000000"),
            format!("pc_store_test_{me}"),
            "praatio-studio-review 3".to_string(),
            format!("symphony-kb-x-{dead}"),
        ];
        for n in &names {
            std::fs::create_dir_all(root.path().join(n).join("inside")).unwrap();
        }
        sweep_ended_runs_in(root.path());
        let left: Vec<bool> = names.iter().map(|n| root.path().join(n).exists()).collect();
        assert_eq!(left, [false, false, true, true, true], "{names:?}");
    }

    #[test]
    fn roundtrip_preserves_opt_in_key() {
        let mut node = PromptNode::new(1, "t".to_string(), "p".to_string(), true, [5.0, 6.0]);
        node.context.push(ContextBlock::new("srv", "ctx"));
        let cfg = AppConfig {
            saved_key: "EEE".to_string(),
            mcp_auto: vec!["files".to_string()],
            mcp_serve: true,
            mcp_serve_token: "SERVE-TOKEN".to_string(),
            remember_key: true,
            ..AppConfig::default()
        };
        let doc = StoredDoc {
            version: 1,
            nodes: vec![node],
            next_id: 2,
            config: cfg,
            canvas: [1.0, 2.0],
            zoom: 1.5,
            mcp_servers: vec![McpServerConfig {
                name: "s".to_string(),
                command: "npx".to_string(),
                args: vec!["-y".to_string()],
                auth: "MCP-TOKEN".to_string(),
                pass_env: Vec::new(),
            }],
            groups: Vec::new(),
            notes: Vec::new(),
            vars: Vec::new(),
            untrusted: false,
            extras: Default::default(),
            ..Default::default()
        };
        let json = doc.to_json().unwrap();
        let back = StoredDoc::from_json(&json).unwrap();
        assert_eq!(back.config.saved_key, "EEE");
        assert!(back.config.remember_key);
        assert_eq!(back.nodes.len(), 1);
        assert_eq!(back.nodes[0].pos, [5.0, 6.0]);
        assert_eq!(back.nodes[0].context.len(), 1);
        assert_eq!(back.zoom, 1.5);
        assert_eq!(back.mcp_servers.len(), 1);
        assert_eq!(back.mcp_servers[0].auth, "MCP-TOKEN");
        assert!(back.without_secrets().mcp_servers[0].auth.is_empty());
        assert!(
            back.for_sharing().mcp_servers.is_empty(),
            "this PC's programs"
        );
        let mut remote = McpServerConfig {
            name: "r".to_string(),
            command: "https://me:pw@mcp.example/s?api_key=SECRET".to_string(),
            args: vec![
                "--token".into(),
                "T0K".into(),
                "API_KEY=K1".into(),
                "--port".into(),
                "8".into(),
            ],
            auth: String::new(),
            pass_env: Vec::new(),
        };
        redact_server(&mut remote);
        assert_eq!(remote.command, "https://mcp.example/s");
        assert_eq!(
            remote.args,
            vec!["--token", "<redacted>", "API_KEY=<redacted>", "--port", "8"]
        );
        assert_eq!(back.config.mcp_serve_token, "SERVE-TOKEN");
        let shared = back.for_sharing().config;
        assert!(!shared.mcp_serve && shared.mcp_serve_token.is_empty());
        assert_eq!(back.canvas, [1.0, 2.0]);
        // Defaults are empty key + remember-off, so old saves gain no key either.
        assert!(AppConfig::default().saved_key.is_empty());
        assert!(!AppConfig::default().remember_key);
    }

    /// Every saved secret is encrypted in the file (none appears in plain text) and comes
    /// back intact; a settings file from before encryption still loads its plain keys.
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    #[test]
    fn saved_secrets_are_not_plain_text_in_the_file() {
        let mut cfg = AppConfig {
            saved_key: "KEY-ACTIVE".to_string(),
            remember_key: true,
            brave_key: "KEY-BRAVE".to_string(),
            tavily_key: "KEY-TAVILY".to_string(),
            serper_key: "KEY-SERPER".to_string(),
            ..AppConfig::default()
        };
        cfg.profiles.push(ProviderProfile {
            provider: Provider::Claude,
            endpoint: "e".to_string(),
            model: "m".to_string(),
            saved_key: "KEY-PROFILE".to_string(),
        });
        cfg.alarm.telegram_token = "KEY-TELEGRAM".to_string();
        cfg.alarm.discord_webhook = "https://discord.example/KEY-HOOK".to_string();
        cfg.alarm.wa_token = "KEY-WA".to_string();
        let json = serde_json::to_string(&cfg).unwrap();
        assert!(!json.contains("KEY-"), "a secret is in plain text: {json}");
        let back: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back.saved_key, "KEY-ACTIVE");
        assert_eq!(back.profiles[0].saved_key, "KEY-PROFILE");
        assert_eq!(
            (
                back.brave_key.as_str(),
                back.tavily_key.as_str(),
                back.serper_key.as_str()
            ),
            ("KEY-BRAVE", "KEY-TAVILY", "KEY-SERPER")
        );
        assert_eq!(back.alarm.telegram_token, "KEY-TELEGRAM");
        assert_eq!(
            back.alarm.discord_webhook,
            "https://discord.example/KEY-HOOK"
        );
        assert_eq!(back.alarm.wa_token, "KEY-WA");
        let legacy: AppConfig =
            serde_json::from_str(r#"{"saved_key": "OLD-PLAIN", "brave_key": "OLD-B"}"#).unwrap();
        assert_eq!(
            (legacy.saved_key.as_str(), legacy.brave_key.as_str()),
            ("OLD-PLAIN", "OLD-B")
        );
    }

    /// The OpenTelemetry exporter's auth headers are kept like the other tokens: encrypted
    /// in the settings file, never in a saved or shared document.
    #[test]
    fn otel_headers_are_a_secret() {
        let doc = StoredDoc {
            config: AppConfig {
                otel_endpoint: "https://otlp.example/v1/traces".to_string(),
                otel_headers: "authorization=Bearer OTEL-KEY-1".to_string(),
                ..AppConfig::default()
            },
            ..Default::default()
        };
        #[cfg(windows)]
        {
            let json = serde_json::to_string(&doc.config).unwrap();
            assert!(!json.contains("OTEL-KEY-1"), "{json}");
            let back: AppConfig = serde_json::from_str(&json).unwrap();
            assert_eq!(back.otel_headers, "authorization=Bearer OTEL-KEY-1");
        }
        assert!(doc.without_secrets().config.otel_headers.is_empty());
        assert!(doc.for_sharing().config.otel_headers.is_empty());
    }

    #[test]
    fn save_is_atomic_and_leaves_no_tmp() {
        let guard = TestDir::new("pc_save_test");
        let dir = guard.path().to_path_buf();
        let path = dir.join("doc.json");
        let mut doc = StoredDoc {
            next_id: 7,
            ..Default::default()
        };
        // Saving twice leaves no temp file and the latest content is read.
        save_to(&path, &doc).unwrap();
        doc.next_id = 8;
        save_to(&path, &doc).unwrap();
        let back = load_from(&path).unwrap();
        assert_eq!(back.next_id, 8);
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().is_some_and(|x| x == "tmp"))
            .collect();
        assert!(leftovers.is_empty(), "임시 파일이 남음: {leftovers:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_single_input_migrates_to_inputs() {
        let doc = StoredDoc::from_json(
            r#"{"nodes":[{"id":1,"title":"a","prompt":"p","output":"","enabled":true,"run_count":0,"pos":[0.0,0.0],"input":7}],"next_id":2}"#,
        )
        .unwrap();
        assert_eq!(doc.nodes[0].inputs, vec![7]);
        assert!(doc.nodes[0].input_legacy.is_none());
    }

    #[test]
    fn backup_keeps_previous_generation() {
        let guard = TestDir::new("pc_bak_test");
        let dir = guard.path().to_path_buf();
        let path = dir.join("doc.json");
        let mut first = StoredDoc {
            next_id: 1,
            ..Default::default()
        };
        save_to(&path, &first).unwrap();
        first.next_id = 2;
        save_to(&path, &first).unwrap();
        // The main file is the latest; the backup is the previous generation.
        assert_eq!(load_from(&path).unwrap().next_id, 2);
        let bak = backup_path(&path);
        let bak_doc = load_from(&bak).unwrap();
        assert_eq!(bak_doc.next_id, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_main_falls_back_to_backup() {
        let guard = TestDir::new("pc_corrupt_test");
        let dir = guard.path().to_path_buf();
        let path = dir.join("doc.json");
        let doc = StoredDoc {
            next_id: 9,
            ..Default::default()
        };
        save_to(&path, &doc).unwrap();
        save_to(&path, &doc).unwrap();
        // Corrupting the main file recovers from the backup.
        std::fs::write(&path, "{깨짐").unwrap();
        assert_eq!(load_from(&path).unwrap().next_id, 9);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_mode_is_chain_and_roundtrips() {
        assert_eq!(AppConfig::default().mode, RunMode::Chain);
        let cfg = AppConfig {
            mode: RunMode::Sequential,
            ..AppConfig::default()
        };
        let json = serde_json::to_string(&cfg).unwrap();
        assert!(json.contains("sequential"));
        let back: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back.mode, RunMode::Sequential);
    }

    #[test]
    fn old_or_empty_files_fall_back_to_defaults() {
        let doc = StoredDoc::from_json("{}").unwrap();
        assert!(doc.nodes.is_empty());
        assert_eq!(doc.config.model, "muse-spark-1.3");
        // A mode from a newer version loads as Unknown and saves back under its own name.
        let newer = StoredDoc::from_json(
            r#"{"nodes":[{"id":1,"title":"t","prompt":"p","output":"","enabled":true,"run_count":0,"pos":[0,0],"mode":"hologram"}]}"#,
        )
        .unwrap();
        assert_eq!(newer.nodes[0].mode, NodeMode::Unknown);
        assert_eq!(newer.nodes[0].mode_name.as_deref(), Some("hologram"));
        let saved = newer.to_json().unwrap();
        assert!(saved.contains(r#""mode": "hologram""#), "{saved}");
        assert!(!saved.contains("mode_name"));
        let again = StoredDoc::from_json(&saved).unwrap();
        assert_eq!(again.nodes[0].mode_name.as_deref(), Some("hologram"));
        // Known modes are untouched.
        let known = StoredDoc::from_json(&saved.replace("hologram", "summarize")).unwrap();
        assert_eq!(known.nodes[0].mode, NodeMode::Summarize);
        assert!(known.nodes[0].mode_name.is_none());
        // Files saved before the setting existed get the unlimited map.
        let old: StoredDoc =
            StoredDoc::from_json(r#"{"config":{"board_w":600.0,"board_h":600.0}}"#).unwrap();
        // A report's review is on, and by the AI that wrote it: nothing goes to another
        // company's unasked, in an old file or a new one.
        for config in [&old.config, &AppConfig::default()] {
            assert!(config.live_ai_review && !config.live_ai_review_other);
        }
        assert!(old.config.board_unlimited);
        assert_eq!(old.config.board_limit(), None);
        assert_eq!(
            doc.config.endpoint,
            "https://api.meta.ai/v1/chat/completions"
        );
    }

    #[test]
    fn missing_main_falls_back_to_backup() {
        let guard = TestDir::new("pc_missing_test");
        let dir = guard.path().to_path_buf();
        let path = dir.join("doc.json");
        let doc = StoredDoc {
            next_id: 4,
            ..Default::default()
        };
        save_to(&path, &doc).unwrap();
        save_to(&path, &doc).unwrap();
        // Even a wholly missing main file recovers from the backup.
        std::fs::remove_file(&path).unwrap();
        assert_eq!(load_from(&path).unwrap().next_id, 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitize_repairs_duplicate_ids_and_next_id() {
        let doc = StoredDoc::from_json(
            r#"{"nodes":[
                {"id":1,"title":"a","prompt":"p","output":"","enabled":true,"run_count":0,"pos":[0.0,0.0]},
                {"id":1,"title":"dup","prompt":"q","output":"","enabled":true,"run_count":0,"pos":[9.0,9.0]},
                {"id":5,"title":"b","prompt":"r","output":"","enabled":true,"run_count":0,"pos":[1.0,1.0]}
            ],"next_id":2}"#,
        )
        .unwrap();
        // Duplicates keep only the first; next_id is restored to max id+1 or more.
        assert_eq!(doc.nodes.len(), 2);
        assert_eq!(doc.nodes[0].title, "a");
        assert_eq!(doc.next_id, 6);
    }

    #[test]
    fn canvas_bg_and_grid_roundtrip() {
        let cfg = AppConfig {
            canvas_bg: CanvasBg::Custom([10, 20, 30]),
            grid: GridStyle::Lines,
            ..AppConfig::default()
        };
        let json = serde_json::to_string(&cfg).unwrap();
        let back: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back.canvas_bg, CanvasBg::Custom([10, 20, 30]));
        assert_eq!(back.grid, GridStyle::Lines);
        // Old saves lack both fields, so they load as defaults.
        let old: AppConfig = serde_json::from_str("{\"mode\":\"chain\"}").unwrap();
        assert_eq!(old.canvas_bg, CanvasBg::Theme);
        assert_eq!(old.grid, GridStyle::Dots);
    }

    #[test]
    fn reset_api_restores_first_run_values() {
        let mut cfg = AppConfig {
            provider: Provider::Mock,
            endpoint: "http://localhost:1".to_string(),
            model: "custom".to_string(),
            timeout_secs: 33,
            saved_key: "KEEP-ME-NOT".to_string(),
            remember_key: true,
            ..AppConfig::default()
        };
        cfg.reset_api();
        let fresh = AppConfig::default();
        assert_eq!(cfg.provider, fresh.provider);
        assert_eq!(cfg.endpoint, fresh.endpoint);
        assert_eq!(cfg.model, fresh.model);
        assert_eq!(cfg.timeout_secs, fresh.timeout_secs);
        assert!(cfg.saved_key.is_empty());
        assert!(!cfg.remember_key);
        // Values outside the API are untouched.
        assert_eq!(cfg.mode, fresh.mode);
    }

    /// The document file (Ctrl+S) carries a secret-named variable's name, not its value,
    /// and never this PC's document state.
    #[test]
    fn a_document_file_drops_secret_variable_values() {
        let mut doc = StoredDoc {
            vars: vec![
                RunVar {
                    name: "GITHUB_TOKEN".to_string(),
                    value: "ghp_secret".to_string(),
                },
                RunVar {
                    name: "city".to_string(),
                    value: "Seoul".to_string(),
                },
            ],
            ..Default::default()
        };
        doc.config.doc_dirty = true;
        doc.config
            .doc_held
            .memory
            .push(("k".to_string(), "t".to_string()));
        let file = doc.without_secrets();
        assert_eq!(file.vars[0].value, "");
        assert_eq!(file.vars[1].value, "Seoul");
        assert!(!file.config.doc_dirty && file.config.doc_held.is_empty());
    }

    /// What opening switched off goes back on save unless changed since.
    #[test]
    fn held_values_go_back_only_where_unchanged() {
        let mut opened = StoredDoc::default();
        let mut a = PromptNode::new(1, "a".to_string(), String::new(), true, [0.0, 0.0]);
        a.attachments = vec!["C:/data/a.csv".to_string()];
        a.sched.enabled = true;
        a.trust_inputs = true;
        let mut b = PromptNode::new(2, "b".to_string(), String::new(), true, [0.0, 0.0]);
        b.attachments = vec!["C:/data/b.csv".to_string()];
        b.watch_files = true;
        b.form_file = Some("C:/forms/b.xlsx".to_string());
        opened.nodes = vec![a, b];
        let held = DocHeld::of(&opened, |_| true, |_| true, false);
        assert_eq!(held.nodes.len(), 2);
        // As the canvas has it after opening, with b's attachment changed since.
        let mut now = opened.clone();
        for n in now.nodes.iter_mut() {
            n.attachments.clear();
            n.sched.enabled = false;
            n.trust_inputs = false;
            n.watch_files = false;
            n.form_file = None;
        }
        now.nodes[1].attachments = vec!["C:/new.csv".to_string()];
        held.restore_into(&mut now);
        assert_eq!(now.nodes[1].form_file.as_deref(), Some("C:/forms/b.xlsx"));
        assert_eq!(now.nodes[0].attachments, ["C:/data/a.csv"]);
        assert!(now.nodes[0].sched.enabled && now.nodes[0].trust_inputs);
        assert_eq!(
            now.nodes[1].attachments,
            ["C:/new.csv"],
            "a change was overwritten"
        );
        assert!(now.nodes[1].watch_files);
    }

    /// Text that does not read back as a document never replaces the file, and a write
    /// that fails leaves no temp file; temp files of an ended process are cleared.
    #[test]
    fn a_bad_save_keeps_the_old_file_and_no_temp_files() {
        let dir = TestDir::new("pc_save_guard");
        let path = dir.path().join("doc.json");
        let doc = StoredDoc {
            next_id: 5,
            ..Default::default()
        };
        save_to(&path, &doc).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();
        let err = save_text_to(&path, r#"{"zoom": null}"#).unwrap_err();
        assert!(err.contains("이전 파일"), "{err}");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            before,
            "overwritten"
        );
        // A write that cannot land (the target is a folder) cleans up after itself.
        let folder = dir.path().join("folder.json");
        std::fs::create_dir_all(&folder).unwrap();
        assert!(save_to(&folder, &doc).is_err());
        let tmps = |d: &std::path::Path| {
            std::fs::read_dir(d)
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
                .count()
        };
        assert_eq!(tmps(dir.path()), 0, "a temp file was left");
        // Left by a process that is gone (pid 0 never is one), and a stranger's file.
        std::fs::write(dir.path().join("doc.json.4000000000-3.tmp"), "x").unwrap();
        std::fs::write(dir.path().join("other.json.4000000000-3.tmp"), "x").unwrap();
        let mine = dir
            .path()
            .join(format!("doc.json.{}-9.tmp", std::process::id()));
        std::fs::write(&mine, "x").unwrap();
        assert_eq!(remove_stale_tmp(&path), 1);
        assert!(mine.exists(), "this process's own temp file was removed");
        assert!(dir.path().join("other.json.4000000000-3.tmp").exists());
    }

    /// Falling back to the backup is reported, with why the main file was not used.
    #[test]
    fn loading_says_when_the_backup_was_used() {
        let dir = TestDir::new("pc_load_checked");
        let path = dir.path().join("doc.json");
        let doc = StoredDoc {
            next_id: 3,
            ..Default::default()
        };
        save_to(&path, &doc).unwrap();
        save_to(&path, &doc).unwrap();
        assert!(load_checked(&path).unwrap().main_failed.is_none());
        std::fs::write(&path, "{broken").unwrap();
        let loaded = load_checked(&path).unwrap();
        assert_eq!(loaded.doc.next_id, 3);
        assert!(loaded.main_failed.is_some(), "the backup was used silently");
    }

    /// Replaced canvases are kept on disk, the newest five.
    #[test]
    fn replaced_canvases_keep_the_newest_five() {
        let dir = TestDir::new("pc_replaced");
        let mut last = None;
        for i in 0..7 {
            let doc = StoredDoc {
                next_id: i + 1,
                ..Default::default()
            };
            last = Some(keep_replaced(dir.path(), &doc).unwrap());
        }
        let files: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().collect();
        assert_eq!(files.len(), KEEP_REPLACED, "{files:?}");
        assert_eq!(load_from(&last.unwrap()).unwrap().next_id, 7);
    }

    fn card(id: usize) -> PromptNode {
        PromptNode::new(id, "A".to_string(), "a".to_string(), true, [0.0, 0.0])
    }

    /// A NaN or infinite float (zoom, positions, sizes) used to be written as `null`, and
    /// the whole file then failed to load. Every one goes in and comes back finite.
    #[test]
    fn non_finite_floats_round_trip() {
        let mut problems = Vec::new();
        let base = || StoredDoc {
            zoom: 1.0,
            nodes: vec![card(1)],
            next_id: 2,
            ..Default::default()
        };
        let cases: Vec<(&str, StoredDoc)> = vec![
            ("zoom NaN", {
                let mut d = base();
                d.zoom = f32::NAN;
                d
            }),
            ("node pos NaN", {
                let mut d = base();
                d.nodes[0].pos = [f32::NAN, 0.0];
                d
            }),
            ("node pos +inf", {
                let mut d = base();
                d.nodes[0].pos = [f32::INFINITY, 0.0];
                d
            }),
            ("node sizes", {
                let mut d = base();
                d.nodes[0].width_scale = f32::NAN;
                d.nodes[0].height_scale = f32::NEG_INFINITY;
                d.nodes[0].pass_score = f32::NAN;
                d
            }),
            ("canvas", {
                let mut d = base();
                d.canvas = [f32::NAN, f32::INFINITY];
                d
            }),
            ("group and note", {
                let mut d = base();
                d.groups.push(crate::node::CanvasGroup {
                    id: 1,
                    title: "g".to_string(),
                    rect: [0.0, f32::NAN, 10.0, f32::INFINITY],
                    color: [0, 0, 0],
                });
                d.notes.push(crate::node::CanvasNote {
                    rest: Default::default(),
                    id: 1,
                    text: "n".to_string(),
                    pos: [f32::NAN, 1.0],
                    size: [f32::INFINITY, 2.0],
                    color: [0, 0, 0],
                    style: Default::default(),
                    image: None,
                    text_box: false,
                    // Column widths dragged to nothing were written as `null`.
                    table: Some(
                        crate::node::NoteTable {
                            rows: vec![vec!["a".into(), "b".into()].into()],
                            widths: vec![f32::NAN, 0.5],
                            ..Default::default()
                        }
                        .into(),
                    ),
                    markdown: None,
                });
                d
            }),
            // Injection T17 (12-20): with only a table's width not a number, nothing else
            // made the save fix it, and the file would not load.
            ("table width only", {
                let mut d = base();
                d.notes.push(crate::node::CanvasNote {
                    rest: Default::default(),
                    id: 1,
                    text: String::new(),
                    pos: [0.0, 0.0],
                    size: [200.0, 100.0],
                    color: [255, 255, 255],
                    style: Default::default(),
                    image: None,
                    text_box: false,
                    table: Some(
                        crate::node::NoteTable {
                            rows: vec![vec!["a".into(), "b".into()].into()],
                            widths: vec![0.5, f32::INFINITY],
                            heights: vec![f32::NAN],
                            ..Default::default()
                        }
                        .into(),
                    ),
                    markdown: None,
                });
                d
            }),
            ("config", {
                let mut d = base();
                d.config.board_w = f32::NAN;
                d.config.board_h = f32::INFINITY;
                d.config.image_h = f32::NAN;
                d.config.text_size = f32::NAN;
                d.config.ui_scale = f32::NAN;
                d.config.budget_usd = f64::NAN;
                d
            }),
            ("speech and report sizes", {
                let mut d = base();
                d.config.speech.gnani.tts_speed = f32::INFINITY;
                d.config.speech.eleven.speed = Some(f32::NAN);
                d.config.speech.eleven.stability = Some(f32::INFINITY);
                let mut design = crate::reportdesign::Preset::default().design();
                design.title_pt = f32::NAN;
                design.pad = f32::INFINITY;
                d.config.report_design = Some(design.clone());
                design.body_pt = f32::NEG_INFINITY;
                d.config
                    .report_designs
                    .push(crate::reportdesign::SavedDesign {
                        name: "x".to_string(),
                        design,
                    });
                d
            }),
        ];
        for (what, doc) in cases {
            match doc.to_json() {
                Err(e) => problems.push(format!("{what}: to_json failed: {e}")),
                Ok(json) => match StoredDoc::from_json(&json) {
                    Err(e) => problems.push(format!("{what}: saved file does not load: {e}")),
                    Ok(back) => {
                        let mut floats = vec![back.zoom, back.canvas[0], back.canvas[1]];
                        for n in &back.nodes {
                            floats.extend(n.pos);
                            floats.extend([
                                n.width_scale,
                                n.height_scale,
                                n.fold_scale,
                                n.pass_score,
                            ]);
                        }
                        for g in &back.groups {
                            floats.extend(g.rect);
                        }
                        for n in &back.notes {
                            floats.extend(n.pos);
                            floats.extend(n.size);
                            floats.extend(n.table.iter().flat_map(|t| t.widths.iter().copied()));
                            floats.extend(n.table.iter().flat_map(|t| t.heights.iter().copied()));
                        }
                        let c = &back.config;
                        floats.extend([c.board_w, c.board_h, c.image_h, c.text_size, c.ui_scale]);
                        floats.push(c.speech.gnani.tts_speed);
                        floats.extend(c.speech.eleven.speed);
                        floats.extend(c.speech.eleven.stability);
                        for d in c
                            .report_design
                            .iter()
                            .chain(c.report_designs.iter().map(|s| &s.design))
                        {
                            floats.extend([d.title_pt, d.body_pt, d.pad]);
                            if d.title_pt <= 0.0 || d.body_pt <= 0.0 {
                                problems.push(format!("{what}: a type size came back as zero"));
                            }
                        }
                        if c.speech.gnani.tts_speed <= 0.0 {
                            problems.push(format!("{what}: the voice speed came back as zero"));
                        }
                        if floats.iter().any(|f| !f.is_finite()) || !c.budget_usd.is_finite() {
                            problems.push(format!("{what}: came back non-finite"));
                        }
                        if back.zoom <= 0.0 || back.nodes[0].width_scale <= 0.0 {
                            problems.push(format!("{what}: a scale came back as zero"));
                        }
                    }
                },
            }
        }
        // 1e39 in a file overflows f32: it loads, and its next save loads too.
        let good = base();
        let mut good = good;
        good.nodes[0].pos = [12345.0, 0.0];
        let json = good.to_json().unwrap().replacen("12345.0", "1e39", 1);
        match StoredDoc::from_json(&json) {
            Err(e) => problems.push(format!("pos 1e39: does not load: {e}")),
            Ok(loaded) => {
                let again = loaded.to_json().unwrap();
                if let Err(e) = StoredDoc::from_json(&again) {
                    problems.push(format!("pos 1e39: its next save does not load: {e}"));
                }
            }
        }
        assert!(problems.is_empty(), "{problems:#?}");
    }

    /// C12: a file's card scale past any board (3e38 overflowed the layout) and symbol
    /// words longer than their box takes are held to the app's own limits, on open and on
    /// save.
    #[test]
    fn a_files_scale_and_symbol_words_are_held_to_the_apps_limits() {
        let mut d = StoredDoc {
            zoom: 1.0,
            nodes: vec![card(1)],
            next_id: 2,
            ..Default::default()
        };
        d.nodes[0].width_scale = 3e38;
        d.nodes[0].height_scale = 2000.0;
        d.nodes[0].symbol_text = "가".repeat(500);
        let check = |n: &PromptNode, how: &str| {
            assert_eq!(n.width_scale, MAX_CARD_SCALE, "{how}");
            assert_eq!(n.height_scale, MAX_CARD_SCALE, "{how}");
            assert_eq!(
                n.symbol_text.chars().count(),
                crate::node::SYMBOL_TEXT_MAX,
                "{how}"
            );
        };
        // As another program wrote it.
        let raw = serde_json::to_string(&d).unwrap();
        check(&StoredDoc::from_json(&raw).unwrap().nodes[0], "opened");
        // As this app saves it.
        let saved: StoredDoc = serde_json::from_str(&d.to_json().unwrap()).unwrap();
        check(&saved.nodes[0], "saved");
        // What the app makes itself stays as it is.
        let mut fine = card(1);
        fine.width_scale = 12.5;
        fine.symbol_text = "짧은 글".to_string();
        let mut n = fine.clone();
        sanitize_node_floats(&mut n);
        assert_eq!(n.width_scale, 12.5);
        assert_eq!(n.symbol_text, fine.symbol_text);
    }

    /// A value a newer build wrote (a provider, theme, search API, effort …) loads as the
    /// default instead of failing the whole document.
    #[test]
    fn unknown_enum_values_load_as_defaults() {
        let doc = StoredDoc::from_json(
            r#"{"next_id":3,
                "config":{"provider":"newco","theme":"neon","search_provider":"bing",
                          "lang":"fr","mode":"swarm","grid":"hex","canvas_bg":"plaid",
                          "auto_approve_nodes":"maybe","auto_approve_outside":"maybe",
                          "profiles":[{"provider":"newco","endpoint":"e","model":"m"},
                                      {"provider":"claude","endpoint":"c","model":"m"}]},
                "nodes":[{"id":1,"title":"t","prompt":"p","output":"","enabled":true,
                          "run_count":0,"pos":[0,0],"provider":"newco","effort":"ultra",
                          "on_input_failed":"retry_forever","input_scope":"cousins",
                          "accent":"plaid","radius":"blob",
                          "fallbacks":[{"provider":"newco"},{"provider":"claude"}]},
                         {"id":2,"title":"u","prompt":"q","output":"","enabled":true,
                          "run_count":0,"pos":[0,0],"provider":"gemini","effort":"high"}]}"#,
        )
        .expect("a newer build's values failed the whole document");
        let c = &doc.config;
        assert_eq!(c.provider, Provider::default());
        assert_eq!(c.theme, Theme::default());
        assert_eq!(c.search_provider, crate::web::SearchProvider::default());
        assert_eq!(c.profiles.len(), 1, "the readable profile is kept");
        assert_eq!(c.profiles[0].provider, Provider::Claude);
        let n = &doc.nodes[0];
        assert_eq!(n.provider, None, "an unknown provider follows the settings");
        assert_eq!(n.effort, None);
        assert_eq!(n.on_input_failed, crate::node::FailPolicy::default());
        assert_eq!(n.fallbacks.len(), 1);
        assert_eq!(n.fallbacks[0].provider, Provider::Claude);
        // Known values are untouched.
        assert_eq!(doc.nodes[1].provider, Some(Provider::Gemini));
        assert_eq!(doc.nodes[1].effort, Some(crate::node::Effort::High));
    }

    /// Settings with every field away from its default, so that every one is in the file.
    pub(super) fn every_setting() -> AppConfig {
        let mut cfg = AppConfig {
            saved_key: "k".into(),
            remember_key: true,
            doc_path: "C:/me/doc.json".into(),
            prices: vec![crate::modelpick::ModelPrice {
                model: "my-model".into(),
                input: 1.0,
                output: 2.0,
            }],
            recent_docs: vec!["C:/me/doc.json".into()],
            doc_dirty: true,
            doc_stamp: Some([1, 2]),
            own_docs: vec![("C:/me/doc.json".into(), [1, 2])],
            otel_endpoint: "http://otel".into(),
            otel_content: true,
            skill_dirs: vec!["C:/me/skills".into()],
            presets: vec![UserPreset {
                name: "mine".into(),
                system: "s".into(),
            }],
            outside_text_gate: false,
            python_env_all: true,
            file_dir: "C:/me".into(),
            system_output: true,
            system_output_auto: true,
            auto_approve_nodes: AutoApprove::Now,
            auto_approve_outside: AutoApprove::After,
            auto_approve_secs: 9,
            system_output_folders: vec!["C:/me/out".into()],
            mcp_auto: vec!["files".to_string()],
            mcp_serve: true,
            mcp_serve_token: "t".into(),
            mcp_approvals: true,
            agent_destructive: true,
            agent_tools: [("s/t".to_string(), crate::agent::ToolRule::Free)].into(),
            brave_key: "b".into(),
            tavily_key: "t".into(),
            serper_key: "s".into(),
            crawl_allow_private: true,
            report_designs: vec![crate::reportdesign::SavedDesign {
                name: "mine".into(),
                design: crate::reportdesign::Preset::Forest.design(),
            }],
            rail5_noted: false,
            gradient_noted: false,
            design_note: true,
            new_simple: false,
            video_terms: true,
            look_for_new: true,
            auto_update: true,
            looked_for_new: 9,
            ..AppConfig::default()
        };
        cfg.keymap.insert("save".into(), "F5".into());
        cfg.widget = crate::deskwidget::Prefs {
            open: true,
            on_top: false,
            at: Some([10.0, 20.0]),
            at_px: Some([15, 30]),
            size: Some([400.0, 500.0]),
            provider: Some(Provider::Local),
            key: String::new(),
            clip: false,
            notify: false,
            keep: false,
        };
        cfg.assist = crate::assist::Prefs {
            provider: Some(Provider::Local),
            apply: false,
            auto_run: true,
            ..Default::default()
        };
        // Every part of the speech settings away from its default: left at the default,
        // the check below passed whatever sharing did with them.
        cfg.speech.stt_engine = crate::speech::SttEngine::Gnani;
        cfg.speech.stt_language = "en".into();
        cfg.speech.stt_diarize = true;
        cfg.speech.openai_model = "my-model".into();
        cfg.speech.gemini_model = "my-gemini".into();
        cfg.speech.gemini_voice.voice = "Puck".into();
        cfg.image_models.gemini_model = "my-pictures".into();
        cfg.speech.rtzr.base_url = "https://stt.my-company.example".into();
        cfg.speech.rtzr.model = "my-rtzr".into();
        cfg.speech.gnani.base_url = "https://gnani.my-company.example".into();
        cfg.speech.gnani.stt_language = "ta-IN".into();
        cfg.speech.clova.language = "ja".into();
        cfg.speech.eleven.base_url = "https://voice.my-company.example".into();
        cfg.speech.eleven.voices = vec![crate::eleven::Voice {
            name: "My own voice".into(),
            ..Default::default()
        }];
        assert_ne!(
            serde_json::to_value(&cfg.speech).unwrap(),
            serde_json::to_value(crate::speech::SpeechConfig::default()).unwrap(),
            "setup: the speech settings are their defaults"
        );
        cfg.doc_held.memory.push(("k".into(), "v".into()));
        cfg.alarm.telegram_token = "tg".into();
        cfg.skill_approvals.push(crate::skills::Approval {
            name: "n".into(),
            location: "l".into(),
            hash: "h".into(),
        });
        cfg.skill_uploads.push(SkillUpload {
            name: "n".into(),
            hash: "h".into(),
            skill_id: "s".into(),
        });
        cfg
    }

    /// An exported canvas carries no setting of this PC: every config field is either
    /// part of the shared canvas or reset by `for_sharing`. A new field fails here until
    /// it is put in one list or the other.
    #[test]
    fn sharing_classifies_every_config_field() {
        // Part of the canvas: travels with it.
        const SHARED: &[&str] = &[
            "provider",
            "endpoint",
            "model",
            "timeout_secs",
            "mode",
            "seq_groups",
            "lang",
            "theme",
            "canvas_bg",
            "grid",
            "schedule",
            "board_w",
            "board_h",
            "board_unlimited",
            "image_h",
            "text_size",
            "text_mono",
            "snap_grid",
            "profiles",
            "deepseek_thinking",
            "ui_scale",
            "knowledge",
            "skills_agents",
            "skills_claude",
            "max_concurrent",
            "provider_concurrent",
            "reuse_unchanged",
            "budget_usd",
            "budget_tokens",
            "keep_runs",
            "mcp_serve_port",
            "claude_cache",
            "gemini_thinking",
            "search_provider",
            "search_max",
            "crawl_depth",
            "crawl_max_pages",
            "live_ai_web",
            "auto_web",
            "live_ai_native",
            "live_ai_review",
            "live_ai_review_other",
            "live_ai_second",
            "live_ai_pictures",
            "live_ai_auto",
            "live_ai_block",
            "report_design",
        ];
        // This PC's: reset to the default on export.
        const LOCAL: &[&str] = &[
            "saved_key",
            "remember_key",
            "alarm",
            "doc_path",
            "recent_docs",
            "prices",
            "doc_dirty",
            "doc_held",
            "doc_stamp",
            "own_docs",
            "otel_endpoint",
            "otel_headers",
            "otel_content",
            "speech",
            "image_models",
            "skill_approvals",
            "skill_dirs",
            "skill_uploads",
            "presets",
            "outside_text_gate",
            "python_env_all",
            "file_dir",
            "system_output",
            "system_output_auto",
            "auto_approve_nodes",
            "auto_approve_outside",
            "auto_approve_secs",
            "system_output_folders",
            "mcp_auto",
            "mcp_serve",
            "mcp_serve_token",
            "mcp_approvals",
            "agent_destructive",
            "agent_tools",
            "brave_key",
            "tavily_key",
            "serper_key",
            "crawl_allow_private",
            "report_designs",
            "assist",
            "widget",
            "keymap",
            "rail5_noted",
            "gradient_noted",
            "design_note",
            "new_simple",
            "video_terms",
            "look_for_new",
            "auto_update",
            "looked_for_new",
        ];
        let cfg = every_setting();
        let keys: std::collections::BTreeSet<String> = serde_json::to_value(&cfg)
            .unwrap()
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        let listed: std::collections::BTreeSet<String> =
            SHARED.iter().chain(LOCAL).map(|s| s.to_string()).collect();
        assert_eq!(
            keys.difference(&listed).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "config fields nobody classified for sharing"
        );
        assert_eq!(
            listed.difference(&keys).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "listed fields that are not in the file (or were left empty here)"
        );
        let doc = StoredDoc {
            config: cfg,
            ..Default::default()
        };
        let shared = serde_json::to_value(doc.for_sharing().config).unwrap();
        let fresh = serde_json::to_value(AppConfig::default()).unwrap();
        for key in LOCAL {
            assert_eq!(
                shared.get(*key),
                fresh.get(*key),
                "'{key}' went out with the shared canvas"
            );
        }
        // An endpoint's secret query and login go, the rest of it stays.
        let mut doc = StoredDoc::default();
        doc.config.endpoint = "https://me:pw@llm.example/v1/chat?key=SECRET&v=2".into();
        doc.config.profiles.push(ProviderProfile {
            provider: Provider::Gemini,
            endpoint: "https://g.example/x?api_key=SECRET2".into(),
            model: "m".into(),
            saved_key: String::new(),
        });
        let shared = doc.for_sharing().config;
        assert!(!shared.endpoint.contains("SECRET") && !shared.endpoint.contains("pw"));
        assert!(shared.endpoint.contains("v=2"), "{}", shared.endpoint);
        assert!(!shared.profiles[0].endpoint.contains("SECRET2"));
    }

    /// C13: a shared canvas names no file of this PC. Its attachments were dropped, but a
    /// card's picture and audio went out as `C:\Users\<name>\…` paths; the symbol, which is
    /// no path, stays.
    #[test]
    fn a_shared_canvas_carries_no_picture_or_audio_path() {
        let mut node =
            crate::node::PromptNode::new(1, "n".to_string(), "p".to_string(), true, [0.0, 0.0]);
        node.image_path = Some(r"C:\Users\me\Pictures\cat.png".into());
        node.audio_path = Some(r"C:\Users\me\AppData\Local\Temp\prompt_canvas_media\a.wav".into());
        node.symbol = "gear".into();
        node.attachments = vec![r"C:\Users\me\notes.txt".into()];
        let doc = StoredDoc {
            nodes: vec![node],
            notes: vec![crate::node::CanvasNote {
                rest: Default::default(),
                id: 1,
                text: String::new(),
                pos: [0.0, 0.0],
                size: [200.0, 150.0],
                color: crate::node::IMAGE_FRAME,
                style: Default::default(),
                image: Some(r"C:\Users\me\AppData\Roaming\canvas-images\ab.png".into()),
                text_box: false,
                table: None,
                markdown: None,
            }],
            ..Default::default()
        };
        let shared = doc.for_sharing();
        assert_eq!(shared.notes[0].image.as_deref(), Some(""));
        assert_eq!(shared.nodes[0].image_path, None);
        assert_eq!(shared.nodes[0].audio_path, None);
        assert_eq!(shared.nodes[0].symbol, "gear");
        let json = shared.to_json().unwrap();
        assert!(!json.contains("Users"), "{json}");
        // The person's own file keeps them.
        assert!(doc.without_secrets().nodes[0].image_path.is_some());
    }

    /// 2026-12-22, N15: a shared copy leaves no `.bak` of the file it takes the place of.
    #[test]
    fn a_shared_copy_leaves_no_backup() {
        let dir = std::env::temp_dir().join(format!("symphony-share-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("shared.json");
        let doc = StoredDoc::default();
        export_to(&path, &doc).unwrap();
        export_to(&path, &doc).unwrap();
        let shared = backup_path(&path).exists();
        save_text_to(&path, &doc.to_json().unwrap()).unwrap();
        let saved = backup_path(&path).exists();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!shared, "the older one was left beside it");
        assert!(saved, "a save of the document keeps one");
    }
}

#[cfg(test)]
mod repro1223 {
    use super::*;
    fn n() -> crate::node::PromptNode {
        crate::node::PromptNode::new(1, "n".into(), "p".into(), true, [0.0, 0.0])
    }
    #[test]
    fn r23_s2_share_leaks_path() {
        let mut node = n();
        node.output =
            r"[이미지 저장됨] C:\Users\me\AppData\Local\Temp\prompt_canvas_media\a.png".into();
        let doc = StoredDoc {
            nodes: vec![node],
            ..Default::default()
        };
        let j = doc.for_sharing().to_json().unwrap();
        assert!(
            !j.contains("Users"),
            "{}",
            doc.for_sharing().nodes[0].output
        );
    }
    /// 12-23, s3: a value this build does not know leaves the document readable. Each case
    /// first writes a value it does know, and that must be read: two of them wrote keys the
    /// file does not have, and passed whatever the code did (12-24, F3).
    #[test]
    fn r23_s3_unknown_values() {
        use serde_json::{Value, json};
        type Write = fn(&mut Value, &str);
        let cases: [(&str, &str, Write); 6] = [
            ("node.stt_engine", "gnani", |v, x| {
                v["nodes"][0]["stt_engine"] = x.into()
            }),
            ("speech.stt_engine", "clova", |v, x| {
                v["config"]["speech"] = json!({"stt_engine": x})
            }),
            (
                "kb.provider",
                "gemini",
                |v, x| {
                    v["config"]["knowledge"] =
                        json!([{"name": "k", "folders": [], "provider": x, "model": "m"}])
                },
            ),
            ("node.tts_engine", "gnani", |v, x| {
                v["nodes"][0]["tts_engine"] = x.into()
            }),
            (
                "suite.check.kind",
                "max_chars",
                |v, x| {
                    v["suites"] =
                        json!([{"name": "s", "dataset": "d", "checks": [{"kind": x, "value": ""}]}])
                },
            ),
            ("skill.how", "slash", |v, x| {
                v["nodes"][0]["last_skills"] = json!([{"name": "s", "hash": "h", "how": x}])
            }),
        ];
        let doc = StoredDoc {
            nodes: vec![n()],
            ..Default::default()
        };
        let base: Value = serde_json::from_str(&doc.to_json().unwrap()).unwrap();
        let read = |v: &Value| StoredDoc::from_json(&v.to_string()).map(|d| d.to_json().unwrap());
        let count = |text: &str, word: &str| text.matches(&format!("\"{word}\"")).count();
        let mut bad = Vec::new();
        for (name, known, write) in cases {
            let mut v = base.clone();
            write(&mut v, known);
            let got = read(&v).unwrap();
            let before = count(&read(&base).unwrap(), known);
            assert!(
                count(&got, known) > before,
                "{name}: written where nothing reads it"
            );
            write(&mut v, "future");
            if let Err(e) = read(&v) {
                bad.push(format!("{name}: {e}"));
            }
        }
        assert!(bad.is_empty(), "{bad:#?}");
    }
    /// 2026-12-24, A3: a newer build's value anywhere in the file, one at a time, leaves the
    /// rest readable. Every text of a document with everything in it is tried, and every
    /// name of a one-name object (`{"Used": 3}`), so an enum added later without a lenient
    /// reading fails here.
    #[test]
    fn a_value_of_a_newer_build_never_fails_the_document() {
        use crate::node::{self, NodeMode};
        use serde_json::Value;

        let mut full = n();
        full.mode = NodeMode::Agent;
        full.provider = Some(Provider::Gemini);
        full.fallbacks = vec![node::Fallback {
            provider: Provider::Claude,
            model: Some("m".into()),
        }];
        full.effort = Some(node::Effort::High);
        full.input_scope = node::InputScope::Direct;
        full.on_input_failed = node::FailPolicy::Available;
        full.accent = node::NodeAccent::Custom([1, 2, 3]);
        full.radius = node::NodeRadius::Soft;
        full.last_skills = vec![crate::skillapp::SkillUse {
            name: "s".into(),
            hash: "h".into(),
            how: crate::skillapp::SkillHow::Slash,
            truncated: false,
        }];
        full.stt_engine = Some(crate::speech::SttEngine::Gnani);
        full.tts_engine = crate::speech::TtsEngine::Gemini;
        full.image.engine = crate::picture::ImageEngine::Gemini;
        full.voice.voice = "Puck".into();
        full.output = "답".into();
        full.prev_output = Some("전".into());
        let mut plain = full.clone();
        plain.id = 2;
        plain.accent = node::NodeAccent::Green;
        plain.inputs = vec![1];
        plain.input_branch.insert(1, "예".into());
        let answer = |id: u64, web: crate::liveai::WebUse| crate::liveai::Answer {
            id,
            kind: crate::liveai::Kind::Report,
            subject: "s".into(),
            text: "t".into(),
            error: None,
            sources: vec![crate::liveai::Source {
                title: "t".into(),
                url: "https://a.example".into(),
                excerpt: "e".into(),
                origin: crate::liveai::Origin::Knowledge,
                date: None,
                outside: false,
            }],
            web,
            model: "m".into(),
            usage: None,
            secs: 1.0,
            asked: "a".into(),
            fp: 1,
            subject_outside: false,
            pinned: false,
            follow: None,
            before: None,
            draft: None,
            made: None,
            cites: Default::default(),
            here: false,
            by: None,
            basis: Some(crate::liveai::Basis {
                of: crate::liveai::Of::Part,
                ids: vec![1],
                mark: "m".into(),
                cut: Some(crate::liveai::Cut {
                    used: 1,
                    total: 2,
                    sent: 3,
                    whole: 4,
                    parts: 5,
                    unread: 1,
                }),
            }),
        };
        let table = node::NoteTable {
            rows: vec![
                vec!["가".into(), "1".into()].into(),
                vec!["나".into(), "2".into()].into(),
            ],
            aligns: vec![node::CellAlign::Left, node::CellAlign::Right],
            total: Some(node::TableTotal::Sum),
            ..Default::default()
        };
        let doc = StoredDoc {
            nodes: vec![full, plain],
            config: super::tests::every_setting(),
            mcp_servers: vec![McpServerConfig {
                name: "s".into(),
                command: "npx".into(),
                args: vec!["-y".into()],
                auth: String::new(),
                pass_env: Vec::new(),
            }],
            notes: vec![node::CanvasNote {
                rest: Default::default(),
                id: 1,
                text: "x".into(),
                pos: [0.0, 0.0],
                size: [200.0, 150.0],
                color: node::IMAGE_FRAME,
                style: Default::default(),
                image: None,
                text_box: false,
                table: Some(table.into()),
                markdown: None,
            }],
            extras: crate::versions::DocExtras {
                doc_id: "d".into(),
                suites: vec![crate::evals::Suite {
                    name: "s".into(),
                    checks: vec![crate::evals::Check {
                        kind: crate::evals::CheckKind::Regex,
                        value: "v".into(),
                        unknown: None,
                    }],
                    ..Default::default()
                }],
                ai_answers: vec![
                    answer(1, crate::liveai::WebUse::Used(3)),
                    answer(2, crate::liveai::WebUse::Off),
                    answer(3, crate::liveai::WebUse::Failed("x".into())),
                ],
                ..Default::default()
            },
            ..Default::default()
        };
        let base: Value = serde_json::from_str(&doc.to_json().unwrap()).unwrap();

        /// Every text, and every object of one name, by its way down from the top.
        fn places(v: &Value, way: &mut Vec<String>, out: &mut Vec<(Vec<String>, bool)>) {
            match v {
                Value::String(_) => out.push((way.clone(), false)),
                Value::Array(items) => {
                    for (i, item) in items.iter().enumerate() {
                        way.push(i.to_string());
                        places(item, way, out);
                        way.pop();
                    }
                }
                Value::Object(map) => {
                    // Not a map by node ids (`input_branch`): its key is no name.
                    if map.len() == 1 && map.keys().all(|k| k.parse::<usize>().is_err()) {
                        out.push((way.clone(), true));
                    }
                    for (key, item) in map {
                        way.push(key.clone());
                        places(item, way, out);
                        way.pop();
                    }
                }
                _ => {}
            }
        }
        fn at<'a>(v: &'a mut Value, way: &[String]) -> &'a mut Value {
            way.iter().fold(v, |v, step| match v {
                Value::Array(items) => &mut items[step.parse::<usize>().unwrap()],
                v => &mut v[step.as_str()],
            })
        }
        let mut found = Vec::new();
        places(&base, &mut Vec::new(), &mut found);
        assert!(found.len() > 150, "only {} places", found.len());
        let mut bad = Vec::new();
        let mut noted = 0;
        for (way, renamed) in &found {
            let mut v = base.clone();
            let spot = at(&mut v, way);
            if *renamed {
                let inner = std::mem::take(spot.as_object_mut().unwrap())
                    .into_iter()
                    .next()
                    .unwrap()
                    .1;
                spot["zz-future"] = inner;
            } else {
                *spot = "zz-future".into();
            }
            match StoredDoc::from_json(&v.to_string()) {
                Err(e) => bad.push(format!("{}: {e}", way.join("."))),
                Ok(back) => {
                    // The rest is all there, and what was not known is told.
                    let kept = (back.nodes.len(), back.extras.ai_answers.len());
                    if kept != (2, 3) || back.config.keep_runs != doc.config.keep_runs {
                        bad.push(format!("{}: {kept:?} left", way.join(".")));
                    }
                    noted += usize::from(!back.unread.is_empty());
                }
            }
        }
        assert!(bad.is_empty(), "{} of {}: {bad:#?}", bad.len(), found.len());
        assert!(noted > 20, "only {noted} of {} were told", found.len());
        assert!(
            StoredDoc::from_json(&base.to_string())
                .unwrap()
                .unread
                .is_empty()
        );
    }

    /// 2026-12-24, A3: a check only a newer build knows fails its rows, by its name, and
    /// goes back into the file as it was.
    #[test]
    fn a_check_of_a_newer_build_is_kept() {
        let json = r#"{"nodes":[],"suites":[{"name":"s","checks":[{"kind":"sentiment","value":"좋음"}]}]}"#;
        let doc = StoredDoc::from_json(json).unwrap();
        let check = &doc.extras.suites[0].checks[0];
        assert_eq!(check.unknown.as_deref(), Some("sentiment"));
        let fails = crate::evals::grade(
            "좋음",
            false,
            &Default::default(),
            &doc.extras.suites[0].checks,
        );
        assert_eq!(fails, ["이 버전이 모르는 검사: sentiment"]);
        assert_eq!(
            crate::evals::fail_text(crate::i18n::Lang::Ko, &fails[0]),
            fails[0]
        );
        let back = doc.to_json().unwrap();
        assert!(back.contains(r#""kind": "sentiment""#), "{back}");
    }

    /// 2026-12-24, A9: a shared canvas names no folder of the person's: not in what an AI
    /// answer was asked about, nor in a prompt, a note, a table or a variable; the servers
    /// of this PC stay here. Lines that only look like a path are as they were.
    #[test]
    fn a_shared_canvas_names_no_folder_of_the_person() {
        let home = directories::UserDirs::new()
            .unwrap()
            .home_dir()
            .display()
            .to_string();
        let sep = std::path::MAIN_SEPARATOR;
        let inside = format!("{home}{sep}일{sep}a.png");
        let mut node = n();
        node.prompt = format!("{home}{sep}일{sep}요약.json");
        node.memo = format!("원본: {inside}");
        node.output = "[TIP] /clear 명령으로 초기화\n[a] / [b] 비율은 3/4 입니다".into();
        let mut answer: crate::liveai::Answer = serde_json::from_value(serde_json::json!({
            "id": 1, "kind": "Report", "subject": "s", "text": "t", "error": null,
            "sources": [], "web": "Off", "model": "m", "usage": null, "secs": 1.0,
            "asked": format!("[이미지 저장됨] {inside}\n- {inside}"),
            "fp": 1, "subject_outside": false
        }))
        .unwrap();
        answer.follow = Some(crate::liveai::Follow {
            earlier: format!("[Saved] {inside}"),
            question: format!("{inside} 는?"),
            outside: false,
        });
        let doc = StoredDoc {
            nodes: vec![node],
            vars: vec![RunVar {
                name: "폴더".into(),
                value: inside.clone(),
            }],
            mcp_servers: vec![McpServerConfig {
                name: "s".into(),
                command: inside.clone(),
                args: vec![inside.clone()],
                auth: String::new(),
                pass_env: Vec::new(),
            }],
            extras: crate::versions::DocExtras {
                ai_answers: vec![answer],
                ..Default::default()
            },
            ..Default::default()
        };
        let shared = doc.for_sharing();
        let json = shared.to_json().unwrap();
        let written = serde_json::to_string(&home).unwrap();
        assert!(!json.contains(written.trim_matches('"')), "{json}");
        assert!(shared.mcp_servers.is_empty());
        assert_eq!(shared.nodes[0].output, doc.nodes[0].output, "no path in it");
        assert_eq!(shared.nodes[0].prompt, format!("~{sep}일{sep}요약.json"));
        assert_eq!(
            shared.extras.ai_answers[0].asked,
            "[이미지 저장됨] a.png\n- a.png"
        );
        // The person's own file keeps them all.
        assert_eq!(doc.without_secrets().nodes[0].prompt, doc.nodes[0].prompt);
    }

    /// 2026-12-24, A9: the cards whose own words hold a key or a login are named before the
    /// file goes out; a place for one (`{{env:…}}`) and plain words are not.
    #[test]
    fn typed_in_keys_are_told_before_sharing() {
        let said = |prompt: &str| {
            let mut node = n();
            node.prompt = prompt.into();
            !holds_credentials(&StoredDoc {
                nodes: vec![node],
                ..Default::default()
            })
            .is_empty()
        };
        for held in [
            "POST https://a.example\nAuthorization: Bearer abcDEF123456789xyz",
            "GET https://kim:hunter2pass@a.example/x",
            "키는 sk-ant-api03-abcdefghijklmnop 이야",
            "x-api-key: 9f8e7d6c5b4a3f2e1d0c",
            "ghp_abcdefghijklmnopqrstuvwxyz012345",
        ] {
            assert!(said(held), "{held}");
        }
        for plain in [
            "POST https://a.example\nAuthorization: Bearer {{env:SYMPHONY_TOKEN}}",
            "토큰 수를 세어 줘. token: 3개",
            "비밀번호는 무엇이 좋을까?",
            "GET https://a.example/x?page=2",
            "",
        ] {
            assert!(!said(plain), "{plain}");
        }
    }

    /// What copying writes as `~` is read as the folder it stood for.
    #[test]
    fn a_path_from_the_home_folder_is_found_again() {
        let dirs = directories::UserDirs::new().unwrap();
        let file = dirs.home_dir().join("일").join("요약.json");
        let written = without_home(&file.display().to_string());
        assert!(written.starts_with('~'), "setup: {written}");
        assert_eq!(canvas_path(&written), file);
        assert_eq!(canvas_path(&format!(" \"{written}\" ")), file);
        assert_eq!(canvas_path("~/일/요약.json"), file);
        for other in ["~", "~kim/a.json", "a~/b.json", "a.json"] {
            assert_eq!(canvas_path(other), std::path::Path::new(other));
        }
    }

    /// 2026-12-24, P2: sharing leaves alone a line that names no file.
    #[test]
    fn r1224_p2_sharing_rewrites_lines_that_name_no_file() {
        for line in [
            "[TIP] /clear 명령으로 초기화",
            "[참고] /api/v1/users 엔드포인트를 부릅니다",
        ] {
            assert_eq!(without_paths(line), line);
        }
    }
    /// 2026-12-24, P5: plain names that hold a secret word are not emptied.
    #[test]
    fn r1224_p5_plain_names_read_as_secrets() {
        assert!(looks_secret("api_key") && looks_secret("token"), "control");
        let taken: Vec<&str> = ["max_tokens", "key_points", "token_count", "primary_key"]
            .into_iter()
            .filter(|n| looks_secret(n))
            .collect();
        assert!(taken.is_empty(), "{taken:?}");
    }
    #[test]
    fn secret_names_are_still_told_from_words() {
        for name in [
            "api_key",
            "APIKEY2",
            "keys",
            "auth",
            "Authorization",
            "authToken",
            "--api-key",
            "author_token",
            "authentication",
            "client-secret",
            "keyword_key",
            "x-goog-api-key",
            "OPENAI_API_KEY",
            "openaiKey",
            "bot_token",
            "accesstoken",
            "aws_access_key_id",
            "token_2",
            "API_TOKEN_PROD",
            "db_password_old",
            "passphrase",
            "pwd",
            "비밀번호",
            "API 키",
            "auth_header",
            "TOKEN_GITHUB",
            "KEY_OPENAI",
            "github_token_work",
            "slack_token_team",
            "openai_key_work",
            "access_tokens",
            "slack_tokens",
            "id_token",
        ] {
            assert!(looks_secret(name), "{name}");
        }
        for name in [
            "Keywords",
            "authors",
            "monkey",
            "co_author",
            "키워드",
            "hotkeys",
            "maxTokens",
            "MAX-TOKENS",
            "tokenizer",
            "key_message",
            "keypoint",
            "public_key",
            "secretary",
            "Mickey",
            "turnkey",
            "authorized_users",
            "auth_type",
            "키",
            "총토큰",
            "max_token",
            "token_limit",
            "token_symbol",
            "claude_tokens",
            "api_tokens_used",
            "tokens_per_day",
            "google_key_metrics",
            "slack_key_message",
            "top_key_points",
        ] {
            assert!(!looks_secret(name), "{name}");
        }
        // A key under any name is one, alone or as a header writes it; words around one are
        // the person's, who is told before the file goes out.
        let var = |value: &str| RunVar {
            name: "내 것".into(),
            value: value.into(),
        };
        let key = format!("ghp_{}", "a1B2".repeat(8));
        for held in [
            key.clone(),
            format!(" Bearer {key} "),
            "https://kim:pw12@h.kr/x".into(),
        ] {
            assert!(var(&held).is_secret(), "{held}");
        }
        for plain in [
            "",
            "서울",
            "https://h.kr/x?page=2",
            "sk-짧은 것",
            &format!("메모: {key}"),
        ] {
            assert!(!var(plain).is_secret(), "{plain}");
        }
        let doc = StoredDoc {
            vars: vec![var(&key), var(&format!("메모: {key}"))],
            ..Default::default()
        };
        let saved = doc.without_secrets();
        assert_eq!(saved.vars[0].value, "");
        assert_eq!(saved.vars[1], doc.vars[1]);
        assert_eq!(holds_credentials(&saved), ["{{var.내 것}}"]);
        // Where a miss costs more, the wide net: a script's environment, an address.
        for name in ["MY_KEYRING", "TOKENS", "X-Amz-Signature", "api_key"] {
            assert!(may_be_secret(name), "{name}");
        }
        assert!(!may_be_secret("PATH") && !may_be_secret("page"));
    }

    /// Where files are on this PC is taken out of the answers a shared canvas has; other
    /// text is as it was.
    #[test]
    fn shared_answers_do_not_name_folders() {
        assert_eq!(
            without_paths("[저장됨] C:\\a b\\보고.docx\n[Saved] /home/kim/x.pdf\n[1] 가/나"),
            "[저장됨] 보고.docx\n[Saved] x.pdf\n[1] 가/나"
        );
        let listed = listed_in("/home/kim").unwrap();
        assert_eq!(
            listed.replace_all(
                "- /home/kim/일/a.png\n- /home/kim/b.png\n- /clear\n- /home/kimchi/c.png",
                "$1$2"
            ),
            "- a.png\n- b.png\n- /clear\n- /home/kimchi/c.png"
        );
        assert!(listed_in("/").is_none() && listed_in(r"C:\Users\kim").is_none());
        let home = home_pattern(r"C:\Users\Kim Lee").unwrap();
        let hid = |t: &str| home.replace_all(t, "~$1").into_owned();
        assert_eq!(hid(r"c:\users\kim lee\a.txt"), r"~\a.txt");
        assert_eq!(hid(r#"{"p":"C:\\Users\\Kim Lee"}"#), r#"{"p":"~"}"#);
        assert_eq!(hid("C:/Users/Kim Lee/a"), "~/a");
        assert_eq!(hid(r"C:\Users\Kim Leeds\a"), r"C:\Users\Kim Leeds\a");
        assert!(home_pattern("/").is_none());
    }
    #[test]
    fn r23_s4_plain_vars_emptied() {
        let doc = StoredDoc {
            vars: vec![
                RunVar {
                    name: "keyword".into(),
                    value: "커피".into(),
                },
                RunVar {
                    name: "author".into(),
                    value: "Kim".into(),
                },
                RunVar {
                    name: "monkey".into(),
                    value: "x".into(),
                },
            ],
            ..Default::default()
        };
        let v: Vec<_> = doc
            .without_secrets()
            .vars
            .iter()
            .map(|v| format!("{}={}", v.name, v.value))
            .collect();
        assert_eq!(v, ["keyword=커피", "author=Kim", "monkey=x"]);
    }
}
