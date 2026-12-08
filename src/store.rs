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
    pub const ALL: [Provider; 7] = [
        Provider::Mock,
        Provider::Meta,
        Provider::Claude,
        Provider::Gemini,
        Provider::DeepSeek,
        Provider::OpenAi,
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
                "claude-opus-5-5",
                "claude-sonnet-5-5",
                "claude-haiku-5-5",
                "claude-fable-5-2",
                "claude-fable-5-1",
            ],
            Self::Gemini => &[
                "gemini-3.8-flash",
                "gemini-4-argon",
                "gemini-3.6-flash",
                "gemini-3.5-flash-lite",
                "gemini-3.1-pro-preview",
            ],
            Self::DeepSeek => &["deepseek-v4-pro", "deepseek-flash"],
            Self::Local => &["llama3.2:3b", "qwen3.5", "gemma4"],
            Self::OpenAi => &["gpt-6.1-terra", "gpt-6.1-sol", "gpt-6-luna", "gpt-6-astra"],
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
    #[serde(default)]
    pub provider: Provider,
    #[serde(default = "default_endpoint")]
    pub endpoint: String,
    #[serde(default = "default_model")]
    pub model: String,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    #[serde(default)]
    pub mode: RunMode,
    /// Sequential mode: groups of nodes not linked to each other run side by side, one
    /// node at a time in each group.
    #[serde(default)]
    pub seq_groups: bool,
    #[serde(default)]
    pub lang: Lang,
    #[serde(default)]
    pub theme: Theme,
    /// Canvas background (default: theme).
    #[serde(default)]
    pub canvas_bg: CanvasBg,
    /// Grid style (default: dots).
    #[serde(default)]
    pub grid: GridStyle,
    /// Start schedule (default: off).
    #[serde(default)]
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
    /// Connection values of the providers that are not active right now.
    #[serde(default)]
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
    /// The canvas has changes the document file does not (survives a restart with the
    /// app's own copy). Never in the document itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub doc_dirty: bool,
    /// What opening the document switched off or dropped, written back when it is saved
    /// unless changed since. Never in the document itself.
    #[serde(default, skip_serializing_if = "DocHeld::is_empty")]
    pub doc_held: DocHeld,
    /// OTLP/HTTP traces endpoint (empty: no telemetry), e.g. `http://localhost:4318/v1/traces`.
    #[serde(default)]
    pub otel_endpoint: String,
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
    #[serde(default)]
    pub auto_approve_nodes: AutoApprove,
    /// Nodes held for outside text or a caller's values: wait for a person or approve after
    /// a while (never at once: turning the check off is that).
    #[serde(default)]
    pub auto_approve_outside: AutoApprove,
    /// Seconds an "after a while" approval waits for a person.
    #[serde(default = "default_auto_approve_secs")]
    pub auto_approve_secs: u32,
    /// Folders a person approved for system output nodes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub system_output_folders: Vec<String>,
    /// Recent blueprint descriptions, newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blueprint_history: Vec<String>,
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
    /// Claude automatic prompt caching (repeated context billed at the cache-read price).
    #[serde(default)]
    pub claude_cache: bool,
    /// Gemini `thinkingLevel` ("low" | "medium" | "high"); empty = the model's default.
    /// Gemini 3 and later cannot turn reasoning off.
    #[serde(default)]
    pub gemini_thinking: String,
    /// Web search API for the web nodes.
    #[serde(default)]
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
    /// Claude and Gemini search the web themselves for it instead of the app.
    #[serde(default)]
    pub live_ai_native: bool,
    /// A summary of all results after each run.
    #[serde(default)]
    pub live_ai_auto: bool,
    /// Domains its sources never come from.
    #[serde(default)]
    pub live_ai_block: String,
    /// The design of AI reports (window and files); None follows the app's theme.
    #[serde(default)]
    pub report_design: Option<crate::reportdesign::Design>,
    /// Designs the person named (settings, not the canvas).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub report_designs: Vec<crate::reportdesign::SavedDesign>,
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
            image_h: default_image_h(),
            text_size: default_text_size(),
            text_mono: false,
            snap_grid: false,
            profiles: Vec::new(),
            deepseek_thinking: false,
            claude_cache: false,
            agent_destructive: false,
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
            blueprint_history: Vec::new(),
            presets: Vec::new(),
            skill_approvals: Vec::new(),
            skill_dirs: Vec::new(),
            skills_agents: true,
            skills_claude: false,
            skill_uploads: Vec::new(),
            doc_path: String::new(),
            doc_dirty: false,
            doc_held: DocHeld::default(),
            ui_scale: default_ui_scale(),
            otel_endpoint: String::new(),
            otel_content: false,
            knowledge: Vec::new(),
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
            live_ai_native: false,
            live_ai_auto: false,
            live_ai_block: String::new(),
            report_design: None,
            report_designs: Vec::new(),
        }
    }
}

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
}

/// One run variable of a canvas.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RunVar {
    pub name: String,
    #[serde(default)]
    pub value: String,
}

impl StoredDoc {
    pub fn to_json(&self) -> Result<String, String> {
        let mut value = serde_json::to_value(self).map_err(|e| e.to_string())?;
        // A mode from a newer version goes back under its own name.
        for node in nodes_mut(&mut value) {
            if let Some(name) = node.remove("mode_name") {
                node.insert("mode".to_string(), name);
            }
        }
        serde_json::to_string_pretty(&value).map_err(|e| e.to_string())
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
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
        let mut doc: Self = serde_json::from_value(value).map_err(|e| e.to_string())?;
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
    let max_id = doc.nodes.iter().map(|n| n.id).max().unwrap_or(0);
    doc.next_id = doc.next_id.max(max_id.saturating_add(1)).max(1);
    if !doc.zoom.is_finite() {
        doc.zoom = default_zoom();
    }
    for axis in doc.canvas.iter_mut() {
        if !axis.is_finite() {
            *axis = 0.0;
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
#[cfg(test)]
pub fn store_path() -> Option<std::path::PathBuf> {
    let thread = format!("{:?}", std::thread::current().id())
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>();
    Some(
        std::env::temp_dir()
            .join(format!("pc_store_test_{}", std::process::id()))
            .join(format!("{thread}.json")),
    )
}

/// Moves an unreadable save file aside so seeding sample nodes and the next autosave
/// cannot overwrite it (e.g. a file written by a newer build with unknown values).
/// Returns where it went.
pub fn quarantine(path: &std::path::Path) -> Option<std::path::PathBuf> {
    if !path.exists() {
        return None;
    }
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let aside = path.with_extension(format!("unreadable-{stamp}.json"));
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
        let mut doc = self.clone();
        doc.config.doc_path.clear();
        doc.config.doc_dirty = false;
        doc.config.doc_held = DocHeld::default();
        // A variable named like a secret keeps its name, not its value: this is the file
        // that gets passed around.
        for var in &mut doc.vars {
            if looks_secret(&var.name) {
                var.value.clear();
            }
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
        for server in &mut doc.mcp_servers {
            server.auth.clear();
            redact_server(server);
        }
        doc.config.mcp_serve = false;
        doc.config.mcp_serve_token.clear();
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
        doc.config.brave_key.clear();
        doc.config.tavily_key.clear();
        doc.config.serper_key.clear();
        for server in &mut doc.mcp_servers {
            server.auth.clear();
            redact_server(server);
        }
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
        // Paths on this PC, which also show the user's folders.
        for node in &mut doc.nodes {
            node.attachments.clear();
        }
        doc
    }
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
    /// a path stays (the same tests the opening applies).
    pub fn of(
        opened: &StoredDoc,
        kept_audio: impl Fn(&str) -> bool,
        kept_image: impl Fn(&str) -> bool,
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

/// Argument names that usually precede a secret value.
const SECRET_FLAGS: &[&str] = &[
    "token",
    "key",
    "secret",
    "password",
    "passwd",
    "auth",
    "bearer",
    "credential",
];

pub fn looks_secret(name: &str) -> bool {
    let n = name.trim_start_matches('-').to_ascii_lowercase();
    SECRET_FLAGS.iter().any(|w| n.contains(w))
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

/// How old the `.bak` copy gets before a save refreshes it.
pub const BACKUP_EVERY: std::time::Duration = std::time::Duration::from_secs(300);

pub fn save_to(path: &std::path::Path, doc: &StoredDoc) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = doc.to_json()?;
    // One write at a time, in the order asked: a Ctrl+S that gave up waiting for a slow
    // autosave wrote the same temp file at once, and the two came out interleaved.
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let _turn = WRITING.lock().unwrap_or_else(|p| p.into_inner());
    // First writes to a temp file in the same folder and flushes it to disk.
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.{}-{seq}.tmp", std::process::id()));
    {
        use std::io::Write as _;
        let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    // Copies the existing file as a previous-generation backup (a copy, not a move,
    // so the window where the main file could vanish on power loss is narrower).
    if path.exists() {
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
        if !path.exists() {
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
        std::thread::spawn(move || {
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
            .recv_timeout(std::time::Duration::from_secs(10))
            .map_err(|e| e.to_string())
            .and_then(|r| r);
        if let Some(at) = self.started.take() {
            self.last_took = at.elapsed();
        }
        Some(result)
    }
}

/// Previous-generation backup path ("...json" → "...json.bak").
pub fn backup_path(path: &std::path::Path) -> std::path::PathBuf {
    path.with_extension("json.bak")
}

pub fn load_from(path: &std::path::Path) -> Result<StoredDoc, String> {
    // Falls back to the previous backup when the main file is missing or corrupt.
    let main = std::fs::read_to_string(path)
        .map_err(|e| e.to_string())
        .and_then(|text| StoredDoc::from_json(&text));
    match main {
        Ok(doc) => Ok(doc),
        Err(first) => {
            let bak = backup_path(path);
            let btext = std::fs::read_to_string(&bak).map_err(|_| first)?;
            StoredDoc::from_json(&btext)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::ContextBlock;

    #[test]
    fn roundtrip_preserves_opt_in_key() {
        let mut node = PromptNode::new(1, "t".to_string(), "p".to_string(), true, [5.0, 6.0]);
        node.context.push(ContextBlock::new("srv", "ctx"));
        let cfg = AppConfig {
            saved_key: "EEE".to_string(),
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
            }],
            groups: Vec::new(),
            notes: Vec::new(),
            vars: Vec::new(),
            untrusted: false,
            extras: Default::default(),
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
        assert!(back.for_sharing().mcp_servers[0].auth.is_empty());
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

    #[test]
    fn save_is_atomic_and_leaves_no_tmp() {
        let dir = std::env::temp_dir().join(format!("pc_save_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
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
        let dir = std::env::temp_dir().join(format!("pc_bak_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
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
        let dir = std::env::temp_dir().join(format!("pc_corrupt_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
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
        assert!(old.config.board_unlimited);
        assert_eq!(old.config.board_limit(), None);
        assert_eq!(
            doc.config.endpoint,
            "https://api.meta.ai/v1/chat/completions"
        );
    }

    #[test]
    fn missing_main_falls_back_to_backup() {
        let dir = std::env::temp_dir().join(format!("pc_missing_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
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
        opened.nodes = vec![a, b];
        let held = DocHeld::of(&opened, |_| true, |_| true);
        assert_eq!(held.nodes.len(), 2);
        // As the canvas has it after opening, with b's attachment changed since.
        let mut now = opened.clone();
        for n in now.nodes.iter_mut() {
            n.attachments.clear();
            n.sched.enabled = false;
            n.trust_inputs = false;
            n.watch_files = false;
        }
        now.nodes[1].attachments = vec!["C:/new.csv".to_string()];
        held.restore_into(&mut now);
        assert_eq!(now.nodes[0].attachments, ["C:/data/a.csv"]);
        assert!(now.nodes[0].sched.enabled && now.nodes[0].trust_inputs);
        assert_eq!(
            now.nodes[1].attachments,
            ["C:/new.csv"],
            "a change was overwritten"
        );
        assert!(now.nodes[1].watch_files);
    }
}
