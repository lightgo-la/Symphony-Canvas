//! Prompt node data. Pure logic only, with no egui dependency.

use crate::llm::ContextBlock;
use crate::schedule::NodeSched;
pub use crate::tabledata::{MergeMap, SharedTable, TableRow};
use std::collections::HashMap;

/// The fields of a saved thing this version does not know, by name.
pub type Rest = std::collections::BTreeMap<String, serde_json::Value>;

/// One prompt node on the canvas. `pos` is in canvas coordinates (persisted).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PromptNode {
    /// What a newer version wrote that this one does not know: kept, and written back.
    #[serde(flatten)]
    pub rest: Rest,
    pub id: usize,
    pub title: String,
    pub prompt: String,
    pub output: String,
    pub enabled: bool,
    pub run_count: u32,
    pub pos: [f32; 2],
    #[serde(default)]
    pub context: Vec<ContextBlock>,
    /// Source node ids feeding this node's input. Used for multi-link connections.
    #[serde(default)]
    pub inputs: Vec<usize>,
    /// Legacy single input from old saves. Migrated into `inputs` on load, never saved.
    #[serde(default, rename = "input", skip_serializing)]
    pub input_legacy: Option<usize>,
    /// Per-node model override. Falls back to the global model when None or empty.
    #[serde(default)]
    pub model: Option<String>,
    /// Skills attached to this node (names; each must be approved).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<String>,
    /// Claude-hosted skills run in a code-execution container (`anthropic:pptx`, `custom:skill_01…`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosted_skills: Vec<String>,
    /// Skills the last run used.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub last_skills: Vec<crate::skillapp::SkillUse>,
    /// Sends the card's image and the input nodes' images with the prompt (vision).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub see_images: bool,
    /// Notes on the canvas linked into it (a table, a text, a picture), by their own numbers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub note_inputs: Vec<usize>,
    /// What those notes hold now (`notelink::feed_notes`). Memory-only.
    #[serde(skip)]
    pub note_feed: std::sync::Arc<Vec<crate::notelink::NoteFeed>>,
    /// Files on this PC sent with the prompt for the model to analyze.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
    /// Web video nodes: the link, and what its site said about it.
    #[serde(
        default,
        skip_serializing_if = "crate::webvideo::WebVideo::is_empty",
        deserialize_with = "crate::store::lenient"
    )]
    pub video: crate::webvideo::WebVideo,
    /// How hard the model thinks (Claude `effort`, Gemini `thinkingLevel`). None = default.
    /// A newer build's value loads as None (see `store::lenient`), not as a failed file.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::store::lenient"
    )]
    pub effort: Option<Effort>,
    /// Per-node provider. None follows the provider chosen in settings (also for a
    /// provider a newer build wrote).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::store::lenient"
    )]
    pub provider: Option<crate::store::Provider>,
    /// Detail options: uses defaults when None.
    #[serde(default)]
    pub temperature: Option<f32>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    #[serde(default)]
    pub system: String,
    /// A note for people, shown on the card. Never sent to the model.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub memo: String,
    #[serde(default, skip_serializing_if = "MemoStyle::is_default")]
    pub memo_style: MemoStyle,
    /// Appearance settings.
    #[serde(default, deserialize_with = "crate::store::lenient")]
    pub accent: NodeAccent,
    #[serde(default, deserialize_with = "crate::store::lenient")]
    pub radius: NodeRadius,
    /// Card background color. None follows the theme.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_bg: Option<[u8; 3]>,
    /// Run mode plus agent max steps.
    #[serde(default)]
    pub mode: NodeMode,
    #[serde(default = "default_max_steps")]
    pub max_steps: u32,
    /// Judge: a best score below this (0-10) sends the inputs back for another try. 0 = off.
    #[serde(default)]
    pub pass_score: f32,
    /// Judge: most tries it sends back before taking what it has.
    #[serde(default = "default_retries")]
    pub retries: u32,
    /// Judge: an input it sends back also moves one step down that input's fallback chain
    /// (list the stronger models there), so a low score is answered by a better model.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub escalate: bool,
    /// Judge: with its best score still below the pass mark once its tries are spent, it
    /// ends as failed, so nothing after it goes on with an answer that did not pass.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stop_below: bool,
    /// A memory read that finds nothing goes on with an empty note instead of failing
    /// (a first run has no memory yet).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub memory_optional: bool,
    /// Judge feedback for this node's next run. Memory-only, taken by that run.
    #[serde(skip)]
    pub feedback: Option<String>,
    /// Branch an input link carries: input id -> branch name of that (branch-mode) input.
    /// A link without a name always delivers.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub input_branch: std::collections::BTreeMap<usize, String>,
    /// Branch mode: the branch its last run picked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_taken: Option<String>,
    /// Left out of the last batch because no live branch led to it (not a failure).
    #[serde(skip)]
    pub branch_skipped: bool,
    /// Which upstream outputs this node receives.
    #[serde(default, deserialize_with = "crate::store::lenient")]
    pub input_scope: InputScope,
    /// The scope it had when it became an audio node (`set_mode`).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::store::lenient"
    )]
    pub scope_before: Option<InputScope>,
    /// When its answer may rest on a web search (`NodeMode::may_look_up`).
    #[serde(
        default,
        skip_serializing_if = "WebUse::is_default",
        deserialize_with = "crate::store::lenient"
    )]
    pub web_use: WebUse,
    /// What it does when one of its inputs failed.
    #[serde(
        default,
        skip_serializing_if = "FailPolicy::is_default",
        deserialize_with = "crate::store::lenient"
    )]
    pub on_input_failed: FailPolicy,
    /// Inputs linked as error paths: such a link delivers only when that input failed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub error_inputs: Vec<usize>,
    /// Tries again after a passing failure (rate limit, server error, network, time-out).
    /// None: the mode's default ([`PromptNode::retry_limit`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_retries: Option<u32>,
    /// Own time limit in seconds. None: the one in settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u32>,
    /// What the last successful run was given (mode, prompt, model, inputs …), hashed.
    /// Equal next time: the answer can be reused instead of calling again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_fingerprint: Option<String>,
    /// The last batch reused the previous answer. Memory-only.
    #[serde(skip)]
    pub reused: bool,
    /// File-read nodes: runs, with the nodes after it, when one of its files changes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub watch_files: bool,
    /// Runs even when text from the web, HTTP or an agent reached its inputs (a person said
    /// so for this node). Off again when the canvas comes from a file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trust_inputs: bool,
    /// Providers (and models) tried in order when this node's own one cannot answer: no
    /// balance, no key, a model that is gone, a refusal, or still overloaded after retries.
    /// A step on a provider this build does not know is left out, not a failed file.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::store::lenient_vec"
    )]
    pub fallbacks: Vec<Fallback>,
    /// A fallback may leave this PC (a node on Ollama falling back to a paid cloud
    /// provider). Off: such fallbacks are skipped.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fallback_cloud: bool,
    /// The last output carries text that came from outside (a memory read that returned
    /// such an item): the nodes after it treat it like web text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outside_output: bool,
    /// A Claude agent goes on in a message thread (only new turns sent; not ZDR).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub claude_thread: bool,
    /// An agent gets `remember` and `recall` on the canvas's memory.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent_memory: bool,
    /// Knowledge base the node searches (knowledge modes) or offers an agent.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub knowledge: String,
    /// Passages a knowledge search returns.
    #[serde(default = "default_knowledge_k")]
    pub knowledge_k: u32,
    /// Who answered the last run when it was not the node's own provider, e.g.
    /// "DeepSeek · deepseek-flash".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_by: Option<String>,
    /// The AI that wrote the output there is now: the card may be on another one since.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::store::lenient"
    )]
    pub made_by: Option<crate::store::Provider>,
    /// Original name of a mode this version does not know (`mode` is then `Unknown`).
    /// Filled and written back by `StoredDoc::from_json` / `to_json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode_name: Option<String>,
    /// Show title only (collapsed).
    #[serde(default)]
    pub title_only: bool,
    /// Simple view: the title bar and the prompt, nothing else.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prompt_only: bool,
    /// Picture view: the title bar and the node's picture (or its mode's icon) with a run
    /// button on it, nothing else. Comes before `prompt_only`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub picture_only: bool,
    /// With `picture_only`: the picture alone, with no card around it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub frameless: bool,
    /// The symbol picked for the picture view (see `symbols::PICKS`), in place of the
    /// node's own image. Empty: the image, or its kind's symbol.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub symbol: String,
    /// The person's words under the picture or symbol. Empty: none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub symbol_text: String,
    /// Representative image file path. None when absent.
    #[serde(default)]
    pub image_path: Option<String>,
    /// Generated audio file path. None when absent.
    #[serde(default)]
    pub audio_path: Option<String>,
    /// Audio nodes: who reads the text out (a Windows voice unless set).
    #[serde(
        default,
        deserialize_with = "crate::store::lenient",
        skip_serializing_if = "crate::speech::TtsEngine::is_default"
    )]
    pub tts_engine: crate::speech::TtsEngine,
    /// Audio nodes read by Gemini: voice, style and second speaker.
    #[serde(default, skip_serializing_if = "crate::voice::VoiceOpts::is_default")]
    pub voice: crate::voice::VoiceOpts,
    /// Audio nodes read by ElevenLabs: the voices.
    #[serde(default, skip_serializing_if = "crate::eleven::ElevenOpts::is_default")]
    pub eleven: crate::eleven::ElevenOpts,
    /// Image nodes: who makes the picture, and how.
    #[serde(default, skip_serializing_if = "crate::picture::ImageOpts::is_default")]
    pub image: crate::picture::ImageOpts,
    /// Speech-to-text nodes: their engine; None follows the settings.
    #[serde(
        default,
        deserialize_with = "crate::store::lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub stt_engine: Option<crate::speech::SttEngine>,
    /// Last run duration in seconds. None before the first run.
    #[serde(default)]
    pub last_secs: Option<f32>,
    /// Tokens the last run used (None: not a model call, failed, or not reported).
    #[serde(default)]
    pub last_usage: Option<crate::llm::Usage>,
    /// Estimated USD cost of the last run (None: no known price for the model).
    #[serde(default)]
    pub last_cost: Option<f64>,
    /// Keeps one generation of pre-overwrite output.
    #[serde(default)]
    pub prev_output: Option<String>,
    /// The output was corrected by hand (the AI's answer is the previous output) until the
    /// node runs again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub output_edited: bool,
    /// The output last corrected by hand, once a run took its place: the next run pushes it
    /// out of `prev_output` too, and hours of corrections were gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_edit: Option<String>,
    /// The answer as the AI wrote it, when the app kept only the number or the JSON it was
    /// asked for (`shape`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    /// The answer stays as the AI writes it, whatever shape the prompt asks for.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole_answer: bool,
    /// A save node's company form (Word or Excel, `formfill`): the file it saves is the
    /// form filled in. A path on this PC: never shared, nor taken from a file from elsewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form_file: Option<String>,
    /// Last completion time (unix seconds).
    #[serde(default)]
    pub last_done: Option<u64>,
    /// Card width scale (bottom-handle resize, min 0.05, no max).
    #[serde(default = "default_width_scale")]
    pub width_scale: f32,
    /// Card height scale (bottom-handle vertical drag, min `MIN_HEIGHT_SCALE`, no max).
    /// Under `MIN_SCALE` the boxes are at their least and all of the card shrinks (`squeeze`).
    #[serde(default = "default_height_scale")]
    pub height_scale: f32,
    /// Height scale of the card folded to its title: apart from the opened card's.
    #[serde(default = "default_height_scale", skip_serializing_if = "is_one")]
    pub fold_scale: f32,
    /// Per-node scheduled runs. Does nothing when disabled. One a newer build wrote that
    /// this one cannot read comes back off.
    #[serde(default, deserialize_with = "crate::store::lenient")]
    pub sched: NodeSched,
    /// Previous frame's screen rect. Memory-only, for drawing links.
    #[serde(skip)]
    pub last_rect: Option<[f32; 4]>,
    /// Canvas-space size measured the last time the full card was laid out. Lets culled and
    /// overview-tile cards keep exact rects without laying the card out. Memory-only.
    #[serde(skip)]
    pub size: Option<[f32; 2]>,
    /// Height over width of the picture as last shown. Memory-only: a picture without a
    /// card takes its shape from it.
    #[serde(skip)]
    pub cover_aspect: Option<f32>,
}

fn default_max_steps() -> u32 {
    5
}

fn default_retries() -> u32 {
    2
}

fn default_width_scale() -> f32 {
    1.0
}

fn default_height_scale() -> f32 {
    1.0
}

fn is_one(scale: &f32) -> bool {
    *scale == 1.0
}

/// How much of its size a card's content keeps at height scale `hs`: all of it down to
/// `MIN_SCALE`, where its boxes are at their least, and less under that.
pub fn squeeze(hs: f32) -> f32 {
    (hs / MIN_SCALE).clamp(MIN_SCALE, 1.0)
}

impl PromptNode {
    pub fn new(id: usize, title: String, prompt: String, enabled: bool, pos: [f32; 2]) -> Self {
        Self {
            id,
            title,
            prompt,
            output: String::new(),
            enabled,
            run_count: 0,
            pos,
            context: Vec::new(),
            inputs: Vec::new(),
            rest: Rest::new(),
            input_legacy: None,
            model: None,
            skills: Vec::new(),
            hosted_skills: Vec::new(),
            last_skills: Vec::new(),
            see_images: false,
            note_inputs: Vec::new(),
            note_feed: Default::default(),
            attachments: Vec::new(),
            video: Default::default(),
            effort: None,
            provider: None,
            temperature: None,
            max_tokens: None,
            system: String::new(),
            memo: String::new(),
            memo_style: MemoStyle::default(),
            accent: NodeAccent::default(),
            radius: NodeRadius::default(),
            card_bg: None,
            mode: NodeMode::default(),
            max_steps: default_max_steps(),
            pass_score: 0.0,
            retries: default_retries(),
            escalate: false,
            stop_below: false,
            memory_optional: false,
            feedback: None,
            input_branch: Default::default(),
            branch_taken: None,
            branch_skipped: false,
            mode_name: None,
            input_scope: InputScope::default(),
            scope_before: None,
            web_use: WebUse::default(),
            on_input_failed: FailPolicy::default(),
            error_inputs: Vec::new(),
            auto_retries: None,
            timeout_secs: None,
            last_fingerprint: None,
            reused: false,
            watch_files: false,
            trust_inputs: false,
            fallbacks: Vec::new(),
            fallback_cloud: false,
            outside_output: false,
            claude_thread: false,
            agent_memory: false,
            knowledge: String::new(),
            knowledge_k: default_knowledge_k(),
            answered_by: None,
            made_by: None,
            title_only: false,
            prompt_only: false,
            picture_only: false,
            frameless: false,
            symbol: String::new(),
            symbol_text: String::new(),
            image_path: None,
            audio_path: None,
            tts_engine: Default::default(),
            voice: Default::default(),
            eleven: Default::default(),
            image: Default::default(),
            stt_engine: None,
            last_secs: None,
            last_usage: None,
            last_cost: None,
            prev_output: None,
            output_edited: false,
            kept_edit: None,
            said: None,
            whole_answer: false,
            form_file: None,
            last_done: None,
            width_scale: default_width_scale(),
            height_scale: default_height_scale(),
            fold_scale: default_height_scale(),
            sched: NodeSched::default(),
            last_rect: None,
            size: None,
            cover_aspect: None,
        }
    }

    /// Clone: takes a new id, resets output and run count. Keeps input links.
    pub fn cloned_with_id(&self, new_id: usize, pos: [f32; 2]) -> Self {
        Self {
            id: new_id,
            title: format!("{} 복사", self.title),
            prompt: self.prompt.clone(),
            output: String::new(),
            enabled: self.enabled,
            run_count: 0,
            pos,
            context: self.context.clone(),
            inputs: self.inputs.clone(),
            rest: Rest::new(),
            input_legacy: None,
            model: self.model.clone(),
            skills: self.skills.clone(),
            hosted_skills: self.hosted_skills.clone(),
            last_skills: Vec::new(),
            see_images: self.see_images,
            note_inputs: self.note_inputs.clone(),
            note_feed: self.note_feed.clone(),
            attachments: self.attachments.clone(),
            video: self.video.clone(),
            effort: self.effort,
            provider: self.provider,
            temperature: self.temperature,
            max_tokens: self.max_tokens,
            system: self.system.clone(),
            memo: self.memo.clone(),
            memo_style: self.memo_style.clone(),
            accent: self.accent,
            radius: self.radius,
            card_bg: self.card_bg,
            mode: self.mode,
            max_steps: self.max_steps,
            pass_score: self.pass_score,
            retries: self.retries,
            escalate: self.escalate,
            stop_below: self.stop_below,
            memory_optional: self.memory_optional,
            feedback: None,
            input_branch: self.input_branch.clone(),
            branch_taken: None,
            branch_skipped: false,
            mode_name: self.mode_name.clone(),
            input_scope: self.input_scope,
            scope_before: self.scope_before,
            web_use: self.web_use,
            on_input_failed: self.on_input_failed,
            error_inputs: self.error_inputs.clone(),
            auto_retries: self.auto_retries,
            timeout_secs: self.timeout_secs,
            last_fingerprint: None,
            reused: false,
            // Off like the schedule: the copy must not fire on the original's files.
            watch_files: false,
            trust_inputs: self.trust_inputs,
            fallbacks: self.fallbacks.clone(),
            fallback_cloud: self.fallback_cloud,
            outside_output: false,
            claude_thread: self.claude_thread,
            agent_memory: self.agent_memory,
            knowledge: self.knowledge.clone(),
            knowledge_k: self.knowledge_k,
            answered_by: None,
            made_by: None,
            title_only: self.title_only,
            prompt_only: self.prompt_only,
            picture_only: self.picture_only,
            frameless: self.frameless,
            symbol: self.symbol.clone(),
            symbol_text: self.symbol_text.clone(),
            image_path: self.image_path.clone(),
            audio_path: self.audio_path.clone(),
            tts_engine: self.tts_engine,
            voice: self.voice.clone(),
            eleven: self.eleven.clone(),
            image: self.image,
            stt_engine: self.stt_engine,
            last_secs: None,
            last_usage: None,
            last_cost: None,
            prev_output: None,
            output_edited: false,
            kept_edit: None,
            said: None,
            whole_answer: self.whole_answer,
            // A copy on this canvas saves into the same form; pasted text drops it.
            form_file: self.form_file.clone(),
            last_done: None,
            width_scale: self.width_scale.max(MIN_SCALE),
            height_scale: self.height_scale.max(MIN_HEIGHT_SCALE),
            fold_scale: self.fold_scale.max(MIN_SCALE),
            // Start with the schedule off so the copy does not fire on the original's schedule.
            sched: NodeSched::default(),
            last_rect: None,
            size: self.size,
            cover_aspect: self.cover_aspect,
        }
    }

    /// How the card shows when it is not folded to its title.
    pub fn view(&self) -> CardView {
        match (self.picture_only, self.frameless, self.prompt_only) {
            (true, true, _) => CardView::Image,
            (true, false, _) => CardView::Picture,
            (false, _, true) => CardView::Prompt,
            (false, _, false) => CardView::Whole,
        }
    }

    /// Opens the card and shows it that way.
    pub fn set_view(&mut self, view: CardView) {
        if (self.view() == CardView::Image) != (view == CardView::Image) {
            // Far apart in size: the old one must not stand in until the next layout.
            self.size = None;
        } else if view == CardView::Whole
            && self.view() != CardView::Whole
            && let Some([w, _]) = self.size
        {
            // Measured as a shorter view. Zoomed out nothing measures the card again, and
            // its tile kept the simple card's height: until the next layout it is estimated
            // as a whole card never laid out.
            let extra = (self.height_scale.max(MIN_SCALE) - 1.0) * PROMPT_BOX_H;
            let fit = fit_of(w) * squeeze(self.height_scale);
            self.size = Some([w, (WHOLE_CARD_H + extra) * fit]);
        }
        self.title_only = false;
        self.prompt_only = view == CardView::Prompt;
        self.picture_only = matches!(view, CardView::Picture | CardView::Image);
        self.frameless = view == CardView::Image;
    }

    /// Words were typed for under the symbol: on a card that shows no picture they would not
    /// be seen.
    pub fn show_symbol_text(&mut self) {
        if self.title_only || !self.picture_only {
            self.set_view(CardView::Image);
        }
    }

    /// Drawn as its picture with no card around it.
    pub fn is_bare(&self) -> bool {
        !self.title_only && self.view() == CardView::Image
    }

    /// The image of the picture view: none when a symbol was picked instead.
    pub fn cover_path(&self) -> Option<&str> {
        self.image_path
            .as_deref()
            .filter(|_| self.symbol.is_empty())
    }

    /// Canvas size without a card: the picture's shape.
    pub fn bare_size(&self) -> [f32; 2] {
        let w = (BARE_W * self.width_scale).max(MIN_BARE_W);
        // A symbol is square. A strip of a picture still leaves something to hold.
        let aspect = self.cover_path().and(self.cover_aspect).unwrap_or(1.0);
        [w, w * aspect.clamp(0.25, 4.0)]
    }

    /// Resizes a picture without a card, keeping its shape: by what the pointer moved from
    /// a width scale of `from`, the larger of its two ways.
    pub fn resize_bare(&mut self, from: f32, by: [f32; 2]) {
        let [w, h] = self.bare_size();
        let along = by[1] * w / h.max(1.0);
        let d = if along.abs() > by[0].abs() {
            along
        } else {
            by[0]
        };
        self.width_scale = (from + d / BARE_W).max(MIN_BARE_W / BARE_W);
        self.size = Some(self.bare_size());
    }

    /// Canvas-space size: the measured one, else derived from the last screen rect.
    pub fn canvas_size(&self, zoom: f32) -> [f32; 2] {
        self.size
            .unwrap_or_else(|| canvas_size(self.last_rect, zoom))
    }

    /// Where it is on the canvas and how large, with the name that stands over a picture
    /// without a card.
    pub fn spot(&self, zoom: f32) -> ([f32; 2], [f32; 2]) {
        let [w, h] = self.canvas_size(zoom);
        let over = if self.is_bare() { NAME_ROOM } else { 0.0 };
        ([self.pos[0], self.pos[1] - over], [w, h + over])
    }

    /// Canvas size when drawn without being laid out. A card folded from its tile, or never
    /// laid out since it was loaded, has no measurement of the folded height.
    pub fn estimated_size(&self) -> [f32; 2] {
        if self.is_bare() {
            return self.bare_size();
        }
        let [w, h] = self.size.unwrap_or([320.0, WHOLE_CARD_H]);
        [
            w,
            if self.title_only {
                let folded = FOLDED_CARD_H * fit_of(w) * self.fold_scale.max(MIN_SCALE);
                if self.fold_scale == 1.0 {
                    h.min(folded)
                } else {
                    folded
                }
            } else if self.picture_only || self.prompt_only {
                let box_h = self.height_per_scale() * self.height_scale.max(MIN_SCALE);
                let video = self.mode == NodeMode::WebVideo && !self.picture_only;
                let box_h = box_h + if video { VIDEO_H } else { 0.0 };
                (SIMPLE_CARD_H + box_h) * fit_of(w) * squeeze(self.height_scale)
            } else {
                h
            },
        ]
    }

    /// Canvas height one unit of `height_scale` is worth on the card as it is now: the
    /// prompt box's four rows, and the answer's box once the answer fills it.
    fn height_per_scale(&self) -> f32 {
        if self.picture_only {
            return PICTURE_H;
        }
        if self.prompt_only {
            return SIMPLE_PROMPT_H;
        }
        let per_row = (270.0 * self.width_scale / 10.0).max(4.0);
        let rows: f32 = self
            .output
            .lines()
            .take(200)
            .map(|l| {
                let chars = l.chars().take(crate::node::PREVIEW_CHARS).count();
                (chars as f32 / per_row).ceil().max(1.0)
            })
            .sum();
        if rows * 18.0 > OUTPUT_BOX_H * self.height_scale {
            PROMPT_BOX_H + OUTPUT_BOX_H
        } else {
            PROMPT_BOX_H
        }
    }

    /// Gives a card drawn as a tile new scales. A tile is not laid out, so its size moves
    /// by what the scales come to; the next layout measures the real one. `from`:
    /// `[width_scale, height_scale, width, height]` before.
    fn scale_tile(&mut self, from: [f32; 4], width_scale: f32, height_scale: f32) {
        let [ws, hs, w, h] = from;
        self.width_scale = width_scale.max(MIN_SCALE);
        let width = (w + (self.width_scale - ws) * CARD_W).max(1.0);
        if self.title_only {
            // The height of the opened card is kept for when it opens.
            self.fold_scale = height_scale.max(MIN_SCALE);
            self.size = Some([width, self.size.map_or(h, |s| s[1])]);
            return;
        }
        let per = self.height_per_scale();
        self.height_scale = height_scale.max(MIN_HEIGHT_SCALE);
        let least = least_height(h / fit_of(w), hs, per);
        let tall = least + (self.height_scale.max(MIN_SCALE) - MIN_SCALE) * per;
        let fit = fit_of(width) * squeeze(self.height_scale);
        self.size = Some([width, (tall * fit).max(1.0)]);
    }

    /// What a resize of a tile starts from (see `resize_tile`).
    pub fn tile_start(&self) -> [f32; 4] {
        let [w, h] = self.estimated_size();
        let high = if self.title_only {
            self.fold_scale
        } else {
            self.height_scale
        };
        [self.width_scale, high, w, h]
    }

    /// Moves the lower edge of a card laid out `high` tall on screen by `off`; `per` is what
    /// one unit of the height scale is worth there. Past the least height of its boxes the
    /// whole card shrinks. A step of the way: the next layout says how far is left.
    pub fn resize_height(&mut self, high: f32, off: f32, per: f32) {
        let ratio = ((high + off) / high.max(1.0)).max(MIN_SCALE);
        if self.title_only {
            self.fold_scale = (self.fold_scale * ratio).max(MIN_SCALE);
            return;
        }
        let now = self.height_scale;
        let shrunk = now < MIN_SCALE || (now <= MIN_SCALE && off < 0.0);
        self.height_scale = if shrunk {
            // Back at its full size, the next step gives the boxes room again.
            MIN_SCALE * squeeze(now * ratio)
        } else {
            (now + off / per.max(0.1)).max(MIN_SCALE)
        };
    }

    /// Resizes a card drawn as a tile by canvas units from how it was at the press.
    pub fn resize_tile(&mut self, from: [f32; 4], by: [f32; 2]) {
        let [ws, hs, w, h] = from;
        if self.is_bare() {
            return self.resize_bare(ws, by);
        }
        let width_scale = (ws + by[0] / CARD_W).max(MIN_SCALE);
        // Pulled by the right edge alone, only the width was asked for.
        let height_scale = if by[1] == 0.0 {
            hs
        } else {
            let width = (w + (width_scale - ws) * CARD_W).max(1.0);
            let want = (h + by[1]) / fit_of(width);
            if self.title_only {
                want / FOLDED_CARD_H
            } else {
                let per = self.height_per_scale();
                let least = least_height(h / fit_of(w), hs, per);
                if want >= least {
                    MIN_SCALE + (want - least) / per
                } else {
                    MIN_SCALE * squeeze(MIN_SCALE * want / least)
                }
            }
        };
        self.scale_tile(from, width_scale, height_scale);
    }

    /// Back to the standard width, height or both.
    pub fn reset_tile(&mut self, width: bool, height: bool) {
        if self.is_bare() {
            return self.resize_bare(1.0, [0.0, 0.0]);
        }
        let from = self.tile_start();
        let pick = |reset: bool, now: f32| if reset { 1.0 } else { now };
        self.scale_tile(from, pick(width, from[0]), pick(height, from[1]));
    }

    pub fn record_run(&mut self) {
        self.run_count = self.run_count.saturating_add(1);
    }

    /// Links one input source. Returns false on self-reference or duplicate.
    pub fn add_input(&mut self, src: usize) -> bool {
        if src == self.id || self.inputs.contains(&src) {
            return false;
        }
        self.inputs.push(src);
        true
    }

    /// Unlinks an input source. Returns true if it existed.
    pub fn remove_input(&mut self, src: usize) -> bool {
        if let Some(note) = crate::notelink::note_of(src) {
            let before = self.note_inputs.len();
            self.note_inputs.retain(|n| *n != note);
            return self.note_inputs.len() != before;
        }
        let before = self.inputs.len();
        self.inputs.retain(|c| *c != src);
        self.input_branch.remove(&src);
        self.error_inputs.retain(|c| *c != src);
        self.inputs.len() != before
    }

    /// Unlinks all input sources. Returns true if any were removed.
    pub fn clear_inputs(&mut self) -> bool {
        if self.link_count() == 0 {
            return false;
        }
        self.note_inputs.clear();
        self.inputs.clear();
        self.input_branch.clear();
        self.error_inputs.clear();
        true
    }

    /// Drops branch labels and error marks of links that no longer exist.
    pub fn prune_branches(&mut self) {
        let inputs = &self.inputs;
        self.input_branch.retain(|src, _| inputs.contains(src));
        self.error_inputs.retain(|src| inputs.contains(src));
    }

    /// Whether `src`'s output reaches this node: the link is live, and a node that runs on
    /// what its inputs answered does not get a failure notice (unless by an error path).
    pub fn delivers(&self, src: &PromptNode) -> bool {
        self.edge_active(src)
            && !(self.drops_failed() && !self.error_link(src.id) && is_failed_output(&src.output))
    }

    /// An answer put back from a record: the picture or sound it names is the card's now,
    /// not the one of the last run (12-23, r6).
    pub fn take_made_file(&mut self) {
        let made = || {
            let (note, path) = self.output.split_once("] ")?;
            (note.starts_with('[') && !is_failed_output(&self.output))
                .then(|| path.trim().to_string())
        };
        match self.mode {
            NodeMode::Image => self.image_path = made(),
            NodeMode::Audio => self.audio_path = made(),
            _ => {}
        }
    }

    /// Whether `src`, which is not part of this run, has an answer this node reads.
    pub fn gets_answer(&self, src: &PromptNode) -> bool {
        self.delivers(src) && !src.branch_skipped && !src.output.trim().is_empty()
    }

    /// Failure notices are left out of what it reads, unless it is set to be given them. One
    /// that waits for its inputs to do well is not started after a failure; run by itself, it
    /// took the notice for the text it was to work on.
    pub fn drops_failed(&self) -> bool {
        self.on_input_failed != FailPolicy::Always
    }

    /// Whether failed inputs keep this node from running (`failed` tells which inputs
    /// failed in this run). An error path is never a reason; one that fired lets it run.
    pub fn blocked_by(&self, failed: impl Fn(usize) -> bool) -> bool {
        let normal: Vec<usize> = self
            .inputs
            .iter()
            .copied()
            .filter(|src| !self.error_link(*src))
            .collect();
        let bad = normal.iter().filter(|src| failed(**src)).count();
        match self.on_input_failed {
            FailPolicy::Skip => bad > 0,
            FailPolicy::Available => {
                bad > 0 && bad == normal.len() && !self.error_inputs.iter().any(|e| failed(*e))
            }
            FailPolicy::Always => false,
        }
    }

    /// Whether the link from `src` is an error path (delivers only when `src` failed).
    pub fn error_link(&self, src: usize) -> bool {
        self.error_inputs.contains(&src)
    }

    /// Automatic retries after a passing failure: the node's own number, else 2 for work
    /// that can safely run twice and 0 for anything that writes, sends or acts.
    pub fn retry_limit(&self) -> u32 {
        if self.auto_retries.is_none() && self.has_side_effects() {
            0
        } else {
            self.retry_limit_unbegun()
        }
    }

    /// The same after a failure that came before the node did anything.
    pub fn retry_limit_unbegun(&self) -> u32 {
        self.auto_retries.unwrap_or(2).min(MAX_AUTO_RETRIES)
    }

    /// Must see what came before it in every run mode: a flow gate (its decision steers what
    /// follows), or a node on an error-only link (it runs only if that input failed, which
    /// the last run's output cannot tell).
    pub fn waits_for_inputs(&self) -> bool {
        self.mode.is_gate() || !self.error_inputs.is_empty()
    }

    /// Whether the link from `src` delivers: an error path only when `src` failed; otherwise
    /// always, unless `src` is a branch node and this link is labelled with a branch it did
    /// not take.
    pub fn edge_active(&self, src: &PromptNode) -> bool {
        if self.error_link(src.id) {
            return is_failed_output(&src.output);
        }
        if src.mode != NodeMode::Branch {
            return true;
        }
        match self.input_branch.get(&src.id) {
            None => true,
            Some(b) => src.branch_taken.as_deref() == Some(b.as_str()),
        }
    }

    /// Gives the card another mode. An audio node says what it reads, so it begins with what
    /// is linked to it: after a search and a script, the pages found were said before the
    /// script, and a paid voice is paid by the letter (12-24). Another mode gets back the
    /// scope it had.
    pub fn set_mode(&mut self, mode: NodeMode) {
        if std::mem::replace(&mut self.mode, mode) == mode {
            return;
        }
        if mode == NodeMode::Audio {
            let before = std::mem::replace(&mut self.input_scope, InputScope::Direct);
            self.scope_before = Some(before);
        } else if let Some(before) = self.scope_before.take() {
            self.input_scope = before;
        }
    }

    /// The time limit of a node that has none of its own, from the app's.
    pub fn usual_time(&self, app: std::time::Duration) -> std::time::Duration {
        if self.mode == NodeMode::WebVideo {
            app.max(crate::webvideo::LEAST_TIME)
        } else {
            app
        }
    }

    /// Has nothing to run: its mode needs a prompt and it is empty.
    pub fn lacks_prompt(&self) -> bool {
        if self.mode == NodeMode::WebVideo {
            return crate::webvideo::link_of(self).is_none();
        }
        self.needs_prompt() && self.prompt.trim().is_empty()
    }

    /// Whether it cannot do without a prompt. An audio node reads its inputs.
    pub fn needs_prompt(&self) -> bool {
        self.mode.needs_prompt() && !(self.mode == NodeMode::Audio && !self.inputs.is_empty())
    }

    /// Another AI for it; None: the one of the settings (`global`). A model belongs to its
    /// provider, and goes with the last one: the new one was asked for a model it does not
    /// have (12-27, D6).
    pub fn set_provider(
        &mut self,
        to: Option<crate::store::Provider>,
        global: crate::store::Provider,
    ) {
        if to.unwrap_or(global) != self.provider.unwrap_or(global) {
            self.model = None;
        }
        self.provider = to;
    }

    /// Model name for the actual call. Falls back to global when the node override is empty.
    pub fn effective_model(&self, global: &str) -> String {
        match self.model.as_deref().map(str::trim) {
            Some(s) if !s.is_empty() => s.to_string(),
            _ => global.to_string(),
        }
    }
}

fn default_knowledge_k() -> u32 {
    5
}

/// One step of a node's fallback chain.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Fallback {
    pub provider: crate::store::Provider,
    /// Model to call there. None uses that provider's model from settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// The small settings a card edits with a click (combos, checkboxes, steppers). Compared
/// before and after drawing the cards, so a click becomes one undo step with the value it
/// had before (a click's frame has no pre-press snapshot).
#[derive(Clone, Debug, PartialEq)]
pub struct NodeFields {
    mode: NodeMode,
    max_steps: u32,
    // Bits, so a NaN compares equal to itself (no undo step every frame).
    temperature: Option<u32>,
    max_tokens: Option<u32>,
    pass_score: u32,
    retries: u32,
    provider: Option<crate::store::Provider>,
    effort: Option<Effort>,
    skills: Vec<String>,
    see_images: bool,
    input_scope: InputScope,
    web_use: WebUse,
    accent: NodeAccent,
    radius: NodeRadius,
    card_bg: Option<[u8; 3]>,
    title_only: bool,
    prompt_only: bool,
    picture_only: bool,
    frameless: bool,
    symbol: String,
    symbol_text: String,
    model: Option<String>,
    /// Enabled, hours, minutes, loops, stop on success, stop text. Not the running counters.
    sched: (bool, u32, u32, u32, bool, String),
    /// The run settings of the inspector and the run panel. Left out, a click on one made
    /// no undo step, and undoing an earlier step put the old value back without a word
    /// ("run even with outside text" came back on).
    trust_inputs: bool,
    on_input_failed: FailPolicy,
    auto_retries: Option<u32>,
    timeout_secs: Option<u32>,
    claude_thread: bool,
    agent_memory: bool,
    knowledge: String,
    knowledge_k: u32,
    memory_optional: bool,
    with_downstream: bool,
    /// Also settings a click changes; left out, they made no undo step and an earlier
    /// step's undo put them back without a word.
    escalate: bool,
    stop_below: bool,
    fallbacks: Vec<Fallback>,
    fallback_cloud: bool,
    watch_files: bool,
    whole_answer: bool,
    /// Picture and speech engines (image, audio and speech-to-text nodes).
    engines: Engines,
    /// Bits, as the pass score.
    scale: (u32, u32, u32),
}

/// Who makes a node's sound, transcript or picture, and how.
pub type Engines = (
    crate::speech::TtsEngine,
    Option<crate::speech::SttEngine>,
    crate::voice::VoiceOpts,
    crate::eleven::ElevenOpts,
    crate::picture::ImageOpts,
);

impl PromptNode {
    pub fn engines(&self) -> Engines {
        (
            self.tts_engine,
            self.stt_engine,
            self.voice.clone(),
            self.eleven.clone(),
            self.image,
        )
    }
}

impl NodeFields {
    pub fn of(n: &PromptNode) -> Self {
        Self {
            mode: n.mode,
            max_steps: n.max_steps,
            temperature: n.temperature.map(f32::to_bits),
            max_tokens: n.max_tokens,
            pass_score: n.pass_score.to_bits(),
            retries: n.retries,
            provider: n.provider,
            effort: n.effort,
            skills: n.skills.clone(),
            see_images: n.see_images,
            input_scope: n.input_scope,
            web_use: n.web_use,
            accent: n.accent,
            radius: n.radius,
            card_bg: n.card_bg,
            title_only: n.title_only,
            prompt_only: n.prompt_only,
            picture_only: n.picture_only,
            frameless: n.frameless,
            symbol: n.symbol.clone(),
            symbol_text: n.symbol_text.clone(),
            model: n.model.clone(),
            sched: (
                n.sched.enabled,
                n.sched.wait_hours,
                n.sched.wait_mins,
                n.sched.loop_count,
                n.sched.stop_on_success,
                n.sched.stop_when_contains.clone(),
            ),
            trust_inputs: n.trust_inputs,
            on_input_failed: n.on_input_failed,
            auto_retries: n.auto_retries,
            timeout_secs: n.timeout_secs,
            claude_thread: n.claude_thread,
            agent_memory: n.agent_memory,
            knowledge: n.knowledge.clone(),
            knowledge_k: n.knowledge_k,
            memory_optional: n.memory_optional,
            with_downstream: n.sched.with_downstream,
            escalate: n.escalate,
            stop_below: n.stop_below,
            fallbacks: n.fallbacks.clone(),
            fallback_cloud: n.fallback_cloud,
            watch_files: n.watch_files,
            whole_answer: n.whole_answer,
            engines: n.engines(),
            scale: (
                n.width_scale.to_bits(),
                n.height_scale.to_bits(),
                n.fold_scale.to_bits(),
            ),
        }
    }

    pub fn apply(&self, n: &mut PromptNode) {
        n.mode = self.mode;
        n.max_steps = self.max_steps;
        n.temperature = self.temperature.map(f32::from_bits);
        n.max_tokens = self.max_tokens;
        n.pass_score = f32::from_bits(self.pass_score);
        n.retries = self.retries;
        n.provider = self.provider;
        n.effort = self.effort;
        n.skills = self.skills.clone();
        n.see_images = self.see_images;
        n.input_scope = self.input_scope;
        n.web_use = self.web_use;
        n.accent = self.accent;
        n.radius = self.radius;
        n.card_bg = self.card_bg;
        n.title_only = self.title_only;
        n.prompt_only = self.prompt_only;
        n.picture_only = self.picture_only;
        n.frameless = self.frameless;
        n.symbol.clone_from(&self.symbol);
        n.symbol_text.clone_from(&self.symbol_text);
        n.model = self.model.clone();
        (
            n.sched.enabled,
            n.sched.wait_hours,
            n.sched.wait_mins,
            n.sched.loop_count,
            n.sched.stop_on_success,
            n.sched.stop_when_contains,
        ) = self.sched.clone();
        n.sched.next_due = None;
        n.trust_inputs = self.trust_inputs;
        n.on_input_failed = self.on_input_failed;
        n.auto_retries = self.auto_retries;
        n.timeout_secs = self.timeout_secs;
        n.claude_thread = self.claude_thread;
        n.agent_memory = self.agent_memory;
        n.knowledge = self.knowledge.clone();
        n.knowledge_k = self.knowledge_k;
        n.memory_optional = self.memory_optional;
        n.sched.with_downstream = self.with_downstream;
        n.escalate = self.escalate;
        n.stop_below = self.stop_below;
        n.fallbacks = self.fallbacks.clone();
        n.fallback_cloud = self.fallback_cloud;
        n.watch_files = self.watch_files;
        n.whole_answer = self.whole_answer;
        (n.tts_engine, n.stt_engine, n.voice, n.eleven, n.image) = self.engines.clone();
        n.width_scale = f32::from_bits(self.scale.0);
        n.height_scale = f32::from_bits(self.scale.1);
        n.fold_scale = f32::from_bits(self.scale.2);
    }
}

/// How an open card shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardView {
    /// All of it.
    Whole,
    /// The title bar and the prompt.
    Prompt,
    /// The title bar and the picture, in the card's frame.
    Picture,
    /// The picture alone.
    Image,
}

/// Canvas height of a folded card, title bar only.
const FOLDED_CARD_H: f32 = 48.0;
/// Canvas height a whole card is taken to have before it is laid out.
const WHOLE_CARD_H: f32 = 420.0;
/// Canvas width one unit of `width_scale` is worth.
const CARD_W: f32 = 300.0;
/// The least scale of a card, either way: still large enough to see and to take hold of.
/// There is no largest one to drag to (a file keeps `store::MAX_CARD_SCALE` at most).
pub const MIN_SCALE: f32 = 0.05;
/// The least height scale: the boxes at their least, and the card shrunk as far as a narrow
/// one is.
pub const MIN_HEIGHT_SCALE: f32 = MIN_SCALE * MIN_SCALE;
/// Longest symbol words: what the symbol text box takes (`char_limit` in cards.rs). A file
/// keeps no more.
pub const SYMBOL_TEXT_MAX: usize = 80;
/// Narrower than this (canvas units) a card's text and buttons shrink along with it: they
/// used to hold it at the width they need. A whole card's may need more; see `render_cards`.
pub const FIT_W: f32 = 150.0;

/// How much of its size the content of a card that wide keeps.
fn fit_of(width: f32) -> f32 {
    (width / FIT_W).clamp(MIN_SCALE, 1.0)
}

/// The height a card `tall` high at height scale `hs` has with its boxes at their least,
/// before it is shrunk any further.
fn least_height(tall: f32, hs: f32, per: f32) -> f32 {
    (tall / squeeze(hs) - (hs.max(MIN_SCALE) - MIN_SCALE) * per).max(1.0)
}

/// The simple card's prompt box at a height scale of 1, and all the rest of that card.
pub const SIMPLE_PROMPT_H: f32 = 110.0;
const SIMPLE_CARD_H: f32 = 56.0;
/// The picture of a video on its card, its link and who watches it, at 100%.
const VIDEO_H: f32 = 206.0;
/// Canvas width of a picture without a card at 100%, and the least it is made.
pub(crate) const BARE_W: f32 = 160.0;
const MIN_BARE_W: f32 = BARE_W * MIN_SCALE;
/// Canvas height a line of the name takes over a picture without a card.
const NAME_ROOM: f32 = 24.0;
/// Height of the picture on a picture card at 100%.
pub(crate) const PICTURE_H: f32 = 190.0;
/// What one unit of `height_scale` adds to a full card: four rows of the prompt, and the
/// answer's box when the answer is long enough to fill it.
const PROMPT_BOX_H: f32 = 74.0;
const OUTPUT_BOX_H: f32 = 110.0;

/// Most upstream outputs a node receives.
const MAX_ANCESTORS: usize = 16;
/// Bytes of earlier answers (beyond the direct inputs) a node is sent at most, nearest first.
pub(crate) const ANCESTOR_CHARS: usize = 48_000;
/// Most nodes walked to find them (a huge graph stays cheap).
const MAX_ANCESTOR_VISITS: usize = 400;

/// For click-to-complete: finds the nearest node input port in screen coordinates.
/// Excludes itself. rect is a screen-space [x0, y0, x1, y1].
pub fn input_port_target(nodes: &[PromptNode], src_id: usize, p: [f32; 2]) -> Option<usize> {
    let rad = PORT_HIT + 6.0;
    nodes
        .iter()
        .enumerate()
        .filter(|(i, n)| n.id != src_id && !port_hidden(nodes, *i, p))
        .map(|(_, n)| n)
        .filter_map(|n| {
            n.last_rect.map(|r| {
                let ip = in_port(r);
                let dx = p[0] - ip[0];
                let dy = p[1] - ip[1];
                (n.id, dx * dx + dy * dy)
            })
        })
        .filter(|(_, d2)| *d2 < rad * rad)
        .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(id, _)| id)
}

/// Whether `p`, at the input port of `nodes[at]`, is covered by a card drawn above it
/// (later in the list). A link dropped there landed on a port nobody could see; pressing
/// an output port already checks the same.
pub fn port_hidden(nodes: &[PromptNode], at: usize, p: [f32; 2]) -> bool {
    nodes
        .iter()
        .skip(at + 1)
        .filter_map(|n| n.last_rect)
        .any(|r| p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3])
}

/// For L-key batch linking: builds neighbor pairs in ascending id order.
pub fn chain_pairs(mut ids: Vec<usize>) -> Vec<(usize, usize)> {
    ids.sort_unstable();
    ids.windows(2).map(|w| (w[0], w[1])).collect()
}

/// Reasoning depth asked of the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
    Max,
}

impl Effort {
    pub const ALL: [Effort; 4] = [Effort::Low, Effort::Medium, Effort::High, Effort::Max];

    /// Wire value (Claude `output_config.effort`).
    pub fn key(&self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::Max => "max",
        }
    }
}

/// Which upstream outputs a node receives.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InputScope {
    /// Every node upstream, oldest first (a long chain carries its first text to the end).
    #[default]
    All,
    /// Only the directly linked nodes, in link order.
    Direct,
}

impl InputScope {
    pub fn label(&self, lang: crate::i18n::Lang) -> &'static str {
        use crate::i18n::t;
        match self {
            Self::All => t(lang, "모든 앞 노드"),
            Self::Direct => t(lang, "바로 앞 노드만"),
        }
    }
}

/// When an answer may rest on a web search.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WebUse {
    /// When its AI finds that it needs one (`autoweb`).
    #[default]
    Auto,
    /// Before every answer.
    Always,
    Off,
}

impl WebUse {
    pub const ALL: [WebUse; 3] = [WebUse::Auto, WebUse::Always, WebUse::Off];

    /// The one a word names, as a model writes it (on and off as well).
    pub fn parse(word: &str) -> Option<Self> {
        match word.trim().to_lowercase().as_str() {
            "auto" | "" | "default" => Some(Self::Auto),
            "always" | "on" | "true" => Some(Self::Always),
            "off" | "never" | "false" | "none" => Some(Self::Off),
            _ => None,
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Self::Auto
    }

    pub fn label(&self, lang: crate::i18n::Lang) -> &'static str {
        use crate::i18n::t;
        match self {
            Self::Auto => t(lang, "필요하면"),
            Self::Always => t(lang, "항상"),
            Self::Off => t(lang, "안 함"),
        }
    }

    /// Its word for an AI that reads or writes a card.
    pub fn key(&self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Always => "always",
            Self::Off => "off",
        }
    }
}

/// Node accent color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeAccent {
    #[default]
    Blue,
    Green,
    Orange,
    Gray,
    /// User-picked custom color.
    Custom([u8; 3]),
}

impl NodeAccent {
    pub fn rgb(&self) -> (u8, u8, u8) {
        match self {
            Self::Blue => (0, 100, 224),
            Self::Green => (14, 148, 96),
            Self::Orange => (212, 108, 0),
            Self::Gray => (110, 118, 128),
            Self::Custom([r, g, b]) => (*r, *g, *b),
        }
    }

    pub fn label(&self, lang: crate::i18n::Lang) -> &'static str {
        use crate::i18n::t;
        match self {
            Self::Blue => t(lang, "파랑"),
            Self::Green => t(lang, "초록"),
            Self::Orange => t(lang, "주황"),
            Self::Gray => t(lang, "회색"),
            Self::Custom(_) => t(lang, "직접"),
        }
    }
}

/// Node corner radius.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeRadius {
    #[default]
    Round,
    Soft,
    Sharp,
}

impl NodeRadius {
    pub fn px(&self) -> u8 {
        match self {
            Self::Round => 12,
            Self::Soft => 6,
            Self::Sharp => 0,
        }
    }

    pub fn label(&self, lang: crate::i18n::Lang) -> &'static str {
        use crate::i18n::t;
        match self {
            Self::Round => t(lang, "둥글게"),
            Self::Soft => t(lang, "약간"),
            Self::Sharp => t(lang, "각지게"),
        }
    }
}

/// Node run mode. Agent mode hops across MCP tools on its own to build an answer.
/// Image/audio modes generate media from the prompt and attach it to the result,
/// and the rest are instruction presets prepended to the prompt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeMode {
    #[default]
    Normal,
    Agent,
    Image,
    Audio,
    /// Turns its recordings (and linked audio nodes' audio) into a transcript through a
    /// speech-to-text service.
    Transcribe,
    Python,
    /// Pulls named fields out of the inputs as a JSON object (schema-enforced where offered).
    Extract,
    /// Computes statistics of the tables in its files and inputs on this PC (CSV, TSV,
    /// xlsx, JSON). No model call.
    DataProfile,
    /// The same statistics, then the model answers the prompt from them.
    DataAnswer,
    /// Fills `{{…}}` placeholders from the inputs. No model call.
    Template,
    /// Puts the inputs one after another under their titles. No model call.
    Merge,
    /// Lists or replaces regex matches in the inputs. No model call.
    Regex,
    /// Waits a while, or until a clock time, then passes its inputs on.
    Wait,
    /// Scores its inputs against criteria and picks the best; below the pass score it sends
    /// the inputs back with feedback, up to `retries` times.
    Judge,
    /// Passes its input on and picks one named branch by rules; links labelled with
    /// another branch do not run.
    Branch,
    /// Stops until a person approves (optionally after editing) or rejects the input.
    Approve,
    /// Splits the input into items (lines or a JSON array) and runs the prompt per item.
    Map,
    /// Reads text files from the allowed folder.
    FileRead,
    /// Saves its input to a file in the allowed folder (never overwrites).
    FileWrite,
    /// Saves its input anywhere on this PC, once a person has approved the folder (or with
    /// this PC's auto-approval on).
    SystemWrite,
    /// Sends an HTTP request (the inputs can go into it) and outputs the response.
    Http,
    /// Sends its input (or the prompt filled with it) through the alarm channels.
    Notify,
    /// Runs another saved canvas as one node: input in, its last output out.
    SubCanvas,
    Summarize,
    TranslateEn,
    TranslateKo,
    Polish,
    Bullets,
    Table,
    Expand,
    Critique,
    Questions,
    ExplainCode,
    WriteCode,
    Email,
    Sns,
    Title,
    Keywords,
    Plan,
    ProsCons,
    Eli5,
    /// Web search: the prompt is the query; output is the result list.
    WebSearch,
    /// Web search, then the model answers the prompt from the results with sources.
    WebAnswer,
    /// Fetches the URLs in the prompt (one per line) and keeps their readable text.
    WebCrawl,
    /// The model answers using its provider's own web search (Claude, Gemini), with sources.
    AiSearch,
    /// Watches a video of the web (YouTube, a video file, a page with one) and answers about
    /// it (`webvideo`).
    WebVideo,
    /// Searches a knowledge base (the person's documents) and lists the best passages.
    Knowledge,
    /// Searches a knowledge base, then the model answers from the passages with sources.
    #[serde(rename = "knowledgeanswer")]
    KnowledgeAnswer,
    /// Gives back what the canvas remembered under a key (`*` all, `?words` search).
    #[serde(rename = "memoryread")]
    MemoryRead,
    /// Keeps its inputs in the canvas's memory under a key (`+key` adds to it).
    #[serde(rename = "memorywrite")]
    MemoryWrite,
    /// A mode this version does not know (saved by a newer one). Its name is kept in
    /// `PromptNode::mode_name` and written back on save; the node does not run.
    #[serde(other)]
    Unknown,
}

impl NodeMode {
    /// The modes to pick from, in the order of the list. The rest of `ALL` are on cards of
    /// before: a sentence in front of the prompt is one of `phrases` now, and what answers
    /// after a look-up is a setting of the mode that looks up (12-28).
    pub const PICK: [NodeMode; 28] = [
        NodeMode::Normal,
        NodeMode::Agent,
        NodeMode::Image,
        NodeMode::Audio,
        NodeMode::Transcribe,
        NodeMode::Python,
        NodeMode::Extract,
        NodeMode::DataProfile,
        NodeMode::Template,
        NodeMode::Merge,
        NodeMode::Regex,
        NodeMode::FileRead,
        NodeMode::FileWrite,
        NodeMode::SystemWrite,
        NodeMode::Http,
        NodeMode::Notify,
        NodeMode::MemoryRead,
        NodeMode::MemoryWrite,
        NodeMode::Wait,
        NodeMode::Judge,
        NodeMode::Branch,
        NodeMode::Approve,
        NodeMode::Map,
        NodeMode::SubCanvas,
        NodeMode::WebSearch,
        NodeMode::WebCrawl,
        NodeMode::WebVideo,
        NodeMode::Knowledge,
    ];

    /// Every mode this version runs (`Unknown` is none of them).
    pub const ALL: [NodeMode; 50] = [
        NodeMode::Normal,
        NodeMode::Agent,
        NodeMode::Image,
        NodeMode::Audio,
        NodeMode::Transcribe,
        NodeMode::Python,
        NodeMode::Extract,
        NodeMode::DataProfile,
        NodeMode::DataAnswer,
        NodeMode::Template,
        NodeMode::Merge,
        NodeMode::Regex,
        NodeMode::FileRead,
        NodeMode::FileWrite,
        NodeMode::SystemWrite,
        NodeMode::Http,
        NodeMode::Notify,
        NodeMode::Wait,
        NodeMode::Judge,
        NodeMode::Branch,
        NodeMode::Approve,
        NodeMode::Map,
        NodeMode::SubCanvas,
        NodeMode::Summarize,
        NodeMode::TranslateEn,
        NodeMode::TranslateKo,
        NodeMode::Polish,
        NodeMode::Bullets,
        NodeMode::Table,
        NodeMode::Expand,
        NodeMode::Critique,
        NodeMode::Questions,
        NodeMode::ExplainCode,
        NodeMode::WriteCode,
        NodeMode::Email,
        NodeMode::Sns,
        NodeMode::Title,
        NodeMode::Keywords,
        NodeMode::Plan,
        NodeMode::ProsCons,
        NodeMode::Eli5,
        NodeMode::WebSearch,
        NodeMode::WebAnswer,
        NodeMode::WebCrawl,
        NodeMode::AiSearch,
        NodeMode::WebVideo,
        NodeMode::Knowledge,
        NodeMode::KnowledgeAnswer,
        NodeMode::MemoryRead,
        NodeMode::MemoryWrite,
    ];

    /// Canonical Korean label. Wrap with t() for display.
    pub fn label(&self) -> &'static str {
        match self {
            NodeMode::Normal => "일반",
            NodeMode::Agent => "에이전트",
            NodeMode::Image => "이미지",
            NodeMode::Audio => "오디오",
            NodeMode::Transcribe => "음성 → 텍스트",
            NodeMode::Python => "파이썬",
            NodeMode::Extract => "JSON 추출",
            NodeMode::DataProfile => "데이터 분석",
            NodeMode::DataAnswer => "데이터 분석 + 답변",
            NodeMode::Template => "템플릿",
            NodeMode::Merge => "합치기",
            NodeMode::Regex => "정규식",
            NodeMode::Wait => "대기",
            NodeMode::Judge => "평가",
            NodeMode::Branch => "조건 분기",
            NodeMode::Approve => "사람 승인",
            NodeMode::Map => "반복",
            NodeMode::FileRead => "파일 읽기",
            NodeMode::FileWrite => "파일 저장",
            NodeMode::SystemWrite => "시스템 출력",
            NodeMode::Http => "HTTP 요청",
            NodeMode::Notify => "알림 보내기",
            NodeMode::SubCanvas => "하위 캔버스",
            NodeMode::Summarize => "요약",
            NodeMode::TranslateEn => "영어로 번역",
            NodeMode::TranslateKo => "한국어로 번역",
            NodeMode::Polish => "문장 다듬기",
            NodeMode::Bullets => "불릿 정리",
            NodeMode::Table => "표로 정리",
            NodeMode::Expand => "아이디어 확장",
            NodeMode::Critique => "반박·비판",
            NodeMode::Questions => "질문 만들기",
            NodeMode::ExplainCode => "코드 설명",
            NodeMode::WriteCode => "코드 작성",
            NodeMode::Email => "이메일 작성",
            NodeMode::Sns => "SNS 문구",
            NodeMode::Title => "제목 짓기",
            NodeMode::Keywords => "키워드 추출",
            NodeMode::Plan => "실행 계획",
            NodeMode::ProsCons => "장단점 분석",
            NodeMode::Eli5 => "쉽게 설명",
            NodeMode::WebSearch => "웹 검색",
            NodeMode::WebAnswer => "웹 검색 + 답변",
            NodeMode::WebCrawl => "웹 크롤링",
            NodeMode::AiSearch => "AI 내장 검색",
            NodeMode::WebVideo => "웹 영상",
            NodeMode::Knowledge => "지식 검색",
            NodeMode::KnowledgeAnswer => "지식 검색 + 답변",
            NodeMode::MemoryRead => "기억 읽기",
            NodeMode::MemoryWrite => "기억 쓰기",
            NodeMode::Unknown => "알 수 없는 모드",
        }
    }

    /// Prompt input label key. Python mode labels it as code input.
    pub fn prompt_label_key(&self) -> &'static str {
        match self {
            NodeMode::Python => "파이썬 코드:",
            NodeMode::Audio => "소리로 읽을 글 (쓴 그대로 읽음 · 입력이 있으면 선택):",
            NodeMode::Transcribe => "인식을 도울 낱말 (선택, 한 줄에 하나):",
            NodeMode::Extract => "추출할 필드 (한 줄에 하나 — 이름: 설명):",
            NodeMode::DataProfile => "분석 옵션 (선택 — 묶기: 열 · 열: 열1, 열2):",
            NodeMode::DataAnswer => "질문 (계산한 통계로 답합니다 · 묶기: 열):",
            NodeMode::Template => "템플릿 ({{1}}·{{제목}}·{{input}}·{{제목.필드}}):",
            NodeMode::Merge => "머리말 (선택 — 비우면 입력만 이어 붙임):",
            NodeMode::Regex => "정규식 (둘째 줄에 => 바꿀 글):",
            NodeMode::Wait => "대기 (90 · 5m · 2h · 14:30 · 할인):",
            NodeMode::Judge => "평가 기준 (비우면 정확성·완성도·명료성):",
            NodeMode::Branch => "가지 규칙 (한 줄에 하나 — 이름: 조건):",
            NodeMode::Approve => "승인하는 사람에게 보일 안내 (선택):",
            NodeMode::Map => "항목마다 실행할 프롬프트 ({{item}}·{{index}}):",
            NodeMode::FileRead => "읽을 파일 (허용 폴더 안, 한 줄에 하나):",
            NodeMode::FileWrite => "저장할 파일 이름 (허용 폴더 안):",
            NodeMode::SystemWrite => "저장할 파일 (문장이나 경로, 한 줄에 하나):",
            NodeMode::Http => "요청 (메서드 주소 · 헤더 · 빈 줄 · 본문):",
            NodeMode::Notify => "알림 글 (비우면 입력 그대로, {{input}} 사용 가능):",
            NodeMode::SubCanvas => "캔버스 파일 경로 (.json):",
            NodeMode::WebSearch => "검색어:",
            NodeMode::WebAnswer => "질문 (웹에서 찾아 답합니다):",
            NodeMode::WebCrawl => "URL (한 줄에 하나):",
            NodeMode::AiSearch => "질문 (AI 공급자의 웹 검색으로 답합니다):",
            NodeMode::WebVideo => "영상에서 알고 싶은 것 (비우면 요약):",
            NodeMode::Knowledge => "찾을 내용 (비우면 입력 그대로, {{input}} 사용 가능):",
            NodeMode::KnowledgeAnswer => "질문 (내 문서에서 찾아 답합니다, {{input}} 사용 가능):",
            NodeMode::MemoryRead => "읽을 기억 (이름 · * 전부 · ?낱말 찾기):",
            NodeMode::MemoryWrite => "기억할 이름 (+이름이면 덧붙임, 입력이 내용):",
            _ => "프롬프트 입력:",
        }
    }

    /// Prompt input hint key.
    pub fn prompt_hint_key(&self) -> &'static str {
        match self {
            NodeMode::Python => "파이썬 코드… 앞 노드 출력은 INPUT(합친 글)·INPUTS(목록)",
            NodeMode::Audio => "예: 안녕하세요, 오늘의 소식입니다. {{input}}",
            NodeMode::Transcribe => "예: 회의록\n분기 실적",
            NodeMode::Extract => "예: 회사명: 계약 상대 회사\n금액 (number): 계약 총액",
            NodeMode::DataProfile => "예: 묶기: 지역\n열: 매출, 수량",
            NodeMode::DataAnswer => "예: 지역별 매출에서 눈에 띄는 점은?\n묶기: 지역",
            NodeMode::Template => "예: {{요약}}을 바탕으로 {{1.회사명}}에 보낼 메일",
            NodeMode::Merge => "예: 세 가지 초안",
            NodeMode::Regex => "예: [\\w.]+@[\\w.]+",
            NodeMode::Wait => "예: 5m",
            NodeMode::Judge => "예: 사실 정확성, 근거 제시, 읽기 쉬움",
            NodeMode::Branch => "예: 긍정: 좋아\n오류: /error|실패/\n높음: score >= 8\n기타: *",
            NodeMode::Approve => "예: 고객에게 보내기 전에 금액을 확인하세요",
            NodeMode::Map => "예: {{item}}을 한 문장으로 소개하세요",
            NodeMode::FileRead => "예: 보고서/초안.md",
            NodeMode::FileWrite => "예: 결과/요약.md",
            NodeMode::SystemWrite => "예: 바탕화면에 회의록을 워드와 PDF로 저장해줘",
            NodeMode::Http => {
                "예: POST https://hooks.example.com/x\nAuthorization: Bearer {{env:SYMPHONY_TOKEN}}\n\n{\"text\": \"{{input}}\"}"
            }
            NodeMode::Notify => "예: 오늘 요약: {{input}}",
            NodeMode::SubCanvas => "예: C:\\작업\\요약 파이프라인.json",
            NodeMode::WebSearch => "예: 2026 생성형 AI 트렌드",
            NodeMode::WebAnswer => "예: 올해 출시된 오픈소스 LLM 중 한국어가 강한 것은?",
            NodeMode::WebCrawl => "예: https://example.com",
            NodeMode::WebVideo => "예: 핵심 주장과 근거를 시각과 함께 정리해 주세요",
            NodeMode::Knowledge => "예: ACME 계약의 납기 조건",
            NodeMode::KnowledgeAnswer => "예: 지난 분기 회의에서 정한 예산은?",
            NodeMode::MemoryRead => "예: 보낸 소식",
            NodeMode::MemoryWrite => "예: +보낸 소식",
            _ => "여기에 프롬프트를 입력하세요…",
        }
    }

    /// The two modes of one look-up: what it finds, and an AI's answer from that.
    pub fn answer_pair(self) -> Option<(NodeMode, NodeMode)> {
        match self {
            NodeMode::Knowledge | NodeMode::KnowledgeAnswer => {
                Some((NodeMode::Knowledge, NodeMode::KnowledgeAnswer))
            }
            NodeMode::DataProfile | NodeMode::DataAnswer => {
                Some((NodeMode::DataProfile, NodeMode::DataAnswer))
            }
            _ => None,
        }
    }

    /// The entry of the list it stands under: itself, or the look-up it answers from.
    pub fn picked_as(self) -> NodeMode {
        self.answer_pair().map_or(self, |(finds, _)| finds)
    }

    /// Menu group: the mode picker separates the groups.
    pub fn group(&self) -> ModeGroup {
        match self {
            NodeMode::Normal
            | NodeMode::Agent
            | NodeMode::Image
            | NodeMode::Audio
            | NodeMode::Transcribe
            | NodeMode::Python
            | NodeMode::Unknown => ModeGroup::Run,
            NodeMode::Extract
            | NodeMode::DataProfile
            | NodeMode::DataAnswer
            | NodeMode::Template
            | NodeMode::Merge
            | NodeMode::Regex
            | NodeMode::FileRead
            | NodeMode::FileWrite
            | NodeMode::SystemWrite
            | NodeMode::Http
            | NodeMode::Notify
            | NodeMode::MemoryRead
            | NodeMode::MemoryWrite => ModeGroup::Data,
            NodeMode::Wait
            | NodeMode::Judge
            | NodeMode::Branch
            | NodeMode::Approve
            | NodeMode::Map
            | NodeMode::SubCanvas => ModeGroup::Flow,
            NodeMode::WebSearch
            | NodeMode::WebAnswer
            | NodeMode::WebCrawl
            | NodeMode::AiSearch
            | NodeMode::WebVideo
            | NodeMode::Knowledge
            | NodeMode::KnowledgeAnswer => ModeGroup::Web,
            NodeMode::Summarize
            | NodeMode::TranslateEn
            | NodeMode::TranslateKo
            | NodeMode::Polish
            | NodeMode::Bullets
            | NodeMode::Table
            | NodeMode::Expand
            | NodeMode::Critique
            | NodeMode::Questions
            | NodeMode::ExplainCode
            | NodeMode::WriteCode
            | NodeMode::Email
            | NodeMode::Sns
            | NodeMode::Title
            | NodeMode::Keywords
            | NodeMode::Plan
            | NodeMode::ProsCons
            | NodeMode::Eli5 => ModeGroup::Preset,
        }
    }

    /// Instruction prepended to the prompt. A handwritten system message wins over it.
    pub fn system_preset(&self) -> Option<&'static str> {
        match self {
            NodeMode::Summarize => Some("다음 글을 핵심만 3줄로 요약하세요."),
            NodeMode::TranslateEn => {
                Some("다음 글을 자연스러운 영어로 번역하세요. 번역문만 출력하세요.")
            }
            NodeMode::TranslateKo => {
                Some("다음 글을 자연스러운 한국어로 번역하세요. 번역문만 출력하세요.")
            }
            NodeMode::Polish => Some("다음 글의 맞춤법과 문장을 다듬으세요. 의미는 바꾸지 마세요."),
            NodeMode::Bullets => Some("다음 내용을 불릿 5개로 정리하세요."),
            NodeMode::Table => Some("다음 내용을 마크다운 표로 정리하세요."),
            NodeMode::Expand => Some("다음 아이디어를 10가지로 변형·확장하세요."),
            NodeMode::Critique => Some("다음 주장의 약점 3가지와 개선안을 말하세요."),
            NodeMode::Questions => Some("다음 내용을 이해했는지 확인할 질문 5개를 만드세요."),
            NodeMode::ExplainCode => Some("다음 코드를 한 줄씩 쉽게 설명하세요."),
            NodeMode::WriteCode => {
                Some("다음 요구사항을 만족하는 코드를 작성하세요. 코드와 짧은 설명만 출력하세요.")
            }
            NodeMode::Email => {
                Some("다음 내용을 정중한 이메일로 작성하세요. 제목과 본문을 출력하세요.")
            }
            NodeMode::Sns => Some("다음 내용을 인스타그램·스레드용 짧은 문구 3개로 만드세요."),
            NodeMode::Title => Some("다음 글의 제목을 5개 지으세요."),
            NodeMode::Keywords => Some("다음 글의 핵심 키워드 10개를 쉼표로 나열하세요."),
            NodeMode::Plan => Some("다음 목표의 단계별 실행 계획을 세우세요."),
            NodeMode::ProsCons => Some("다음 안의 장점과 단점을 각각 3개씩 말하세요."),
            NodeMode::Eli5 => Some("다음 내용을 중학생도 이해하게 쉽게 설명하세요."),
            NodeMode::DataAnswer => Some(
                "함께 온 '데이터 분석' 블록의 숫자는 이 PC가 데이터 전체로 정확히 계산한 값입니다. 숫자는 그 블록에서 가져오고 직접 세거나 어림하지 마세요. 질문에 답하면서 근거가 된 통계를 밝히고, 데이터로 알 수 없는 것은 모른다고 말하세요. 질문이 없으면 데이터의 핵심 특징, 눈에 띄는 점, 더 살펴볼 것을 정리하세요.",
            ),
            NodeMode::WebAnswer => Some(
                "함께 온 웹 검색 결과만 근거로 질문에 답하세요. 문장마다 근거가 된 결과 번호를 [1]처럼 붙이고, 결과에 없는 내용은 모른다고 말하세요. 마지막에 참고한 링크를 나열하세요.",
            ),
            NodeMode::WebVideo => Some(
                "함께 온 영상이나 장면 그림과 web:video 블록의 글만 근거로 답하세요. 장면이나 말을 들 때는 시각을 [분:초]로 붙이고, 거기서 알 수 없는 것은 모른다고 말하세요.",
            ),
            _ => None,
        }
    }

    /// The preset a run sends, for the screen's language (`Lang::instruction`): the Korean
    /// above on a Korean screen, else English with the language to answer in (a translation
    /// has its own target, polishing keeps the text's language). Added at run time, so no
    /// saved node holds a copy.
    pub fn system_preset_in(&self, lang: crate::i18n::Lang) -> Option<String> {
        let ko = self.system_preset()?;
        let (en, prose) = match self {
            NodeMode::Summarize => (
                "Summarize the following text in three lines, keeping only the key points.",
                true,
            ),
            NodeMode::TranslateEn => (
                "Translate the following text into natural English. Output only the translation.",
                false,
            ),
            NodeMode::TranslateKo => (
                "Translate the following text into natural Korean. Output only the translation.",
                false,
            ),
            NodeMode::Polish => (
                "Correct the spelling and polish the sentences of the following text, in its own language. Do not change the meaning.",
                false,
            ),
            NodeMode::Bullets => ("Sum up the following in five bullet points.", true),
            NodeMode::Table => ("Arrange the following as a Markdown table.", true),
            NodeMode::Expand => (
                "Vary and expand the following idea into ten versions.",
                true,
            ),
            NodeMode::Critique => (
                "Name three weaknesses of the following argument and how to improve it.",
                true,
            ),
            NodeMode::Questions => (
                "Write five questions that check whether the following was understood.",
                true,
            ),
            NodeMode::ExplainCode => (
                "Explain the following code line by line, in plain words.",
                true,
            ),
            NodeMode::WriteCode => (
                "Write code that meets the following requirements. Output only the code and a short explanation.",
                true,
            ),
            NodeMode::Email => (
                "Write the following as a polite email. Output a subject and a body.",
                true,
            ),
            NodeMode::Sns => (
                "Turn the following into three short posts for Instagram or Threads.",
                true,
            ),
            NodeMode::Title => ("Suggest five titles for the following text.", true),
            NodeMode::Keywords => (
                "List the ten key keywords of the following text, separated by commas.",
                true,
            ),
            NodeMode::Plan => (
                "Make a step-by-step plan to reach the following goal.",
                true,
            ),
            NodeMode::ProsCons => (
                "Give three pros and three cons of the following proposal.",
                true,
            ),
            NodeMode::Eli5 => (
                "Explain the following simply enough for a middle-school student.",
                true,
            ),
            NodeMode::DataAnswer => (
                "The numbers in the accompanying data analysis block (data:analysis) were computed exactly by this PC over the whole data. Take the numbers from that block; do not count or estimate them yourself. Answer the question naming the statistics it rests on, and say so when the data cannot tell. With no question, sum up the data's key features, what stands out and what to look into next.",
                true,
            ),
            NodeMode::WebAnswer => (
                "Answer the question only from the accompanying web search results. Mark each sentence with the number of the result it rests on, like [1], and say so when the results do not hold the answer. List the links you used at the end.",
                true,
            ),
            NodeMode::WebVideo => (
                "Answer only from the accompanying video, or the pictures of its scenes, and the text of the web:video block. Give the time of a scene or a statement as [minutes:seconds], and say so when it does not tell.",
                true,
            ),
            _ => return None,
        };
        Some(lang.instruction(ko, en, prose))
    }
}

/// Groups of the mode picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeGroup {
    Run,
    Data,
    Flow,
    Preset,
    Web,
}

/// The direct inputs' outputs, in link order (empty outputs left out).
pub fn direct_inputs(node: &PromptNode, nodes: &[PromptNode]) -> Vec<crate::exec::InputDoc> {
    direct_input_ids(node, nodes)
        .into_iter()
        .filter_map(|id| nodes.iter().find(|n| n.id == id))
        .map(|src| crate::exec::InputDoc {
            title: src.title.clone(),
            text: src.output.clone(),
        })
        // The notes linked in come after the nodes.
        .chain(node.note_docs())
        .collect()
}

/// Ids behind `direct_inputs`, same order: a judge's candidate N is the N-th of these (the
/// notes after them have none).
pub fn direct_input_ids(node: &PromptNode, nodes: &[PromptNode]) -> Vec<usize> {
    node.inputs
        .iter()
        .filter(|id| **id != node.id)
        .filter_map(|id| nodes.iter().find(|n| n.id == *id))
        // A branch link labelled with a branch that was not taken delivers nothing.
        .filter(|src| node.delivers(src))
        .filter(|src| !src.output.trim().is_empty())
        .map(|src| src.id)
        .collect()
}

/// Tests whether two rects overlap. Inflates by margin so gaps count as overlap.
pub fn rects_overlap(a: [f32; 4], b: [f32; 4], margin: f32) -> bool {
    let m = margin.max(0.0);
    a[0] < b[2] + m && b[0] < a[2] + m && a[1] < b[3] + m && b[1] < a[3] + m
}

/// Pushes `cur` out of `hit` by the minimum shift plus margin.
fn push_out_rect(cur: [f32; 4], hit: [f32; 4], margin: f32) -> [f32; 4] {
    let m = margin.max(0.0);
    let push_left = cur[2] + m - hit[0];
    let push_right = hit[2] + m - cur[0];
    let push_up = cur[3] + m - hit[1];
    let push_down = hit[3] + m - cur[1];
    let w = cur[2] - cur[0];
    let h = cur[3] - cur[1];
    let min = push_left.min(push_right).min(push_up).min(push_down);
    if min == push_left {
        [hit[0] - m - w, cur[1], hit[0] - m, cur[3]]
    } else if min == push_right {
        [hit[2] + m, cur[1], hit[2] + m + w, cur[3]]
    } else if min == push_up {
        [cur[0], hit[1] - m - h, cur[2], hit[1] - m]
    } else {
        [cur[0], hit[3] + m, cur[2], hit[3] + m + h]
    }
}

/// Among neighbors overlapping the placed card (`fixed`), pushes aside by minimum
/// shift only those that did not overlap at gesture start. Leaves existing piles
/// (`pre_overlapped`) untouched. Returns only changed (id, pos); ignores sub-0.5px slivers.
pub fn declump(
    rects: &[(usize, [f32; 4])],
    fixed: &[usize],
    pre_overlapped: &[usize],
    margin: f32,
) -> Vec<(usize, [f32; 2])> {
    // Sets and a bounding box: a drop of 1,000 selected cards on 5,000 searched the lists
    // for every card.
    let fixed_set: std::collections::HashSet<usize> = fixed.iter().copied().collect();
    let pre_set: std::collections::HashSet<usize> = pre_overlapped.iter().copied().collect();
    let fixed_rects: Vec<[f32; 4]> = rects
        .iter()
        .filter(|(id, _)| fixed_set.contains(id))
        .map(|(_, r)| *r)
        .collect();
    let Some(bbox) = fixed_rects.iter().copied().reduce(|a, b| {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (id, r) in rects {
        if fixed_set.contains(id) || pre_set.contains(id) || !rects_overlap(*r, bbox, margin) {
            continue;
        }
        let mut cur = *r;
        for _ in 0..10 {
            let Some(hit) = fixed_rects.iter().find(|p| rects_overlap(cur, **p, margin)) else {
                break;
            };
            cur = push_out_rect(cur, *hit, margin);
        }
        if (cur[0] - r[0]).abs() > 0.5 || (cur[1] - r[1]).abs() > 0.5 {
            out.push((*id, [cur[0], cur[1]]));
        }
    }
    out
}

/// Searches outward in a spiral from `want` for a free spot. Returns `want` if none.
/// Below this zoom card text and spacing stop shrinking (see `render_cards`), so a card's
/// screen rect no longer scales with zoom.
/// Below it the canvas shows tiles: at 0.4 a card's 12.5 px text was 5 px, laid out in full
/// and unreadable, where a tile shows its title at 10-13 px.
pub const LAYOUT_ZOOM_FLOOR: f32 = 0.55;

/// A titled frame grouping cards on the canvas. `rect` is canvas-space [x0, y0, x1, y1].
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CanvasGroup {
    pub id: usize,
    pub title: String,
    pub rect: [f32; 4],
    #[serde(default = "default_group_color")]
    pub color: [u8; 3],
}

fn default_group_color() -> [u8; 3] {
    [0, 100, 224]
}

/// Frame colors offered in the group menu.
pub const GROUP_COLORS: [[u8; 3]; 5] = [
    [0, 100, 224],
    [22, 163, 74],
    [217, 119, 6],
    [190, 24, 93],
    [100, 116, 139],
];

/// A sticky note on the canvas: free text for people, never run. `pos` and `size` are in
/// canvas units.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CanvasNote {
    /// As a node's.
    #[serde(flatten)]
    pub rest: Rest,
    pub id: usize,
    #[serde(default)]
    pub text: String,
    pub pos: [f32; 2],
    #[serde(default = "default_note_size")]
    pub size: [f32; 2],
    #[serde(default = "default_note_color")]
    pub color: [u8; 3],
    #[serde(default, skip_serializing_if = "MemoStyle::is_default")]
    pub style: MemoStyle,
    /// A picture note: the app's own copy of the picture (`canvasimage`), shown in place of
    /// the text. `Some("")` is a picture note whose file was not kept (a network path in a
    /// file from elsewhere): it shows as missing instead of turning into an empty text note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// A text box: words straight on the canvas, with no paper behind them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub text_box: bool,
    /// A table note: its cells take the place of the text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<SharedTable>,
    /// Whether its words are shown as the Markdown they are written in. None: as its kind
    /// is, a text box shown so and a memo as typed.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::store::lenient"
    )]
    pub markdown: Option<bool>,
}

impl CanvasNote {
    pub fn is_image(&self) -> bool {
        self.image.is_some()
    }

    /// A table note (a picture note stays a picture note whatever else a file says).
    pub fn is_table(&self) -> bool {
        self.image.is_none() && self.table.is_some()
    }

    /// A text box: no paper, its words on the canvas itself.
    pub fn is_text_box(&self) -> bool {
        self.text_box && self.image.is_none() && self.table.is_none()
    }

    /// Whether its words are shown as the Markdown they are written in.
    pub fn shows_markdown(&self) -> bool {
        self.image.is_none() && self.table.is_none() && self.markdown.unwrap_or(self.text_box)
    }

    /// The words in it: its text, or every cell of its table.
    #[cfg(test)]
    pub fn words(&self) -> String {
        match &self.table {
            Some(t) if self.image.is_none() => t
                .rows
                .iter()
                .map(|r| r.join(" "))
                .collect::<Vec<_>>()
                .join("\n"),
            _ => self.text.clone(),
        }
    }
}

/// The colours of a table's cells by their place (see `NoteTable::fill_map`).
#[derive(Clone, Debug, Default)]
pub struct FillMap(std::collections::HashMap<(usize, usize), [u8; 3]>);

impl FillMap {
    pub fn get(&self, r: usize, c: usize) -> Option<[u8; 3]> {
        self.0.get(&(r, c)).copied()
    }
}

/// A table on the canvas: rows of cells, the first row its header (unless turned off).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NoteTable {
    #[serde(default)]
    pub rows: Vec<TableRow>,
    /// Each column's share of the table's width. Empty, or the wrong length: equal shares.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub widths: Vec<f32>,
    /// Each row's share of the cells' height. Empty, or the wrong length: equal shares.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub heights: Vec<f32>,
    /// Each column's alignment; the columns past its end are `Auto`.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::store::lenient_each"
    )]
    pub aligns: Vec<CellAlign>,
    /// The first row is the header: shaded, bold, and kept on top in a sort.
    #[serde(default = "table_header_default", skip_serializing_if = "Clone::clone")]
    pub header: bool,
    /// Words go on to the next line in their cell (the row grows to hold them); otherwise
    /// each line is cut at the cell's edge with "…".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wrap: bool,
    /// A row under the cells, worked out and never typed: each column's sum or average.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::store::lenient"
    )]
    pub total: Option<TableTotal>,
    /// Cells joined into one; its words are the top-left cell's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub merges: Vec<CellMerge>,
    /// Cells with a colour of their own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fills: Vec<CellFill>,
    /// Cells whose words sit elsewhere than their column's, in reading order.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::store::lenient_each"
    )]
    pub sides: Vec<CellSide>,
    /// Only the rows whose cell in one column holds one value are shown. Not saved: a filter
    /// left on in a file hid rows from the next person to open it, who could not tell.
    #[serde(skip)]
    pub filter: Option<TableFilter>,
}

fn table_header_default() -> bool {
    true
}

impl Default for NoteTable {
    fn default() -> Self {
        NoteTable {
            rows: Vec::new(),
            widths: Vec::new(),
            heights: Vec::new(),
            aligns: Vec::new(),
            header: true,
            wrap: false,
            total: None,
            merges: Vec::new(),
            fills: Vec::new(),
            sides: Vec::new(),
            filter: None,
        }
    }
}

/// Where a column's words sit in their cells. `Auto`: numbers on the right, words on the left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CellAlign {
    #[default]
    Auto,
    Left,
    Center,
    Right,
}

/// What a table's worked-out row under its cells shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TableTotal {
    Sum,
    Average,
}

/// Cells joined into one: from row `r`, column `c`, `rows` by `cols` cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CellMerge {
    pub r: usize,
    pub c: usize,
    pub rows: usize,
    pub cols: usize,
}

impl CellMerge {
    pub fn contains(&self, r: usize, c: usize) -> bool {
        r >= self.r && r < self.r + self.rows && c >= self.c && c < self.c + self.cols
    }

    /// Rows and columns, first and last: `[r0, c0, r1, c1]`.
    pub fn range(&self) -> [usize; 4] {
        [
            self.r,
            self.c,
            self.r + self.rows - 1,
            self.c + self.cols - 1,
        ]
    }
}

/// A cell's own colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CellFill {
    pub r: usize,
    pub c: usize,
    pub rgb: [u8; 3],
}

/// Where one cell's words sit, when not where its column's do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CellSide {
    pub r: usize,
    pub c: usize,
    pub align: CellAlign,
}

/// The order a column's cells are sorted in: numbers by their value, empty ones last.
fn cell_order(x: &str, y: &str, desc: bool) -> std::cmp::Ordering {
    let (x, y) = (x.trim(), y.trim());
    match (x.is_empty(), y.is_empty()) {
        (true, true) => return std::cmp::Ordering::Equal,
        (true, false) => return std::cmp::Ordering::Greater,
        (false, true) => return std::cmp::Ordering::Less,
        _ => {}
    }
    let by = crate::dataprof::by_value(x, y)
        .unwrap_or_else(|| x.to_lowercase().cmp(&y.to_lowercase()).then(x.cmp(y)));
    if desc { by.reverse() } else { by }
}

/// The rows a filtered table shows: those whose cell in column `col` is one of `values`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableFilter {
    pub col: usize,
    pub values: std::collections::BTreeSet<String>,
    /// The row typed in: shown until it is left, whatever its cell says by then. Hidden at
    /// the first letter, it took the text box with it, and the next letters were shortcuts.
    pub typed: Option<usize>,
}

impl TableFilter {
    /// What a row added to the filtered table says in the column, to be among those shown.
    pub fn new_value(&self) -> String {
        self.values.first().cloned().unwrap_or_default()
    }
}

/// The table sizes the canvas menu offers: columns by rows.
pub const TABLE_PICK: [usize; 2] = [8, 8];
/// A new table row's height, and the margin around a table (canvas units).
pub const TABLE_ROW_H: f32 = 26.0;
pub const TABLE_PAD: f32 = 4.0;
/// The space above and below a cell's words, and beside them (canvas units).
pub const TABLE_CELL_PAD: f32 = 3.0;
pub const TABLE_CELL_INSET: f32 = 4.0;
/// The narrowest a column gets when its edge is dragged (canvas units).
pub const TABLE_COL_MIN: f32 = 24.0;
/// The widest a column is made to fit its words (canvas units).
pub const TABLE_COL_FIT_MAX: f32 = 480.0;
/// A text box's size and text size when it is added (canvas units).
pub const TEXT_BOX_SIZE: [f32; 2] = [280.0, 70.0];
pub const TEXT_BOX_TEXT: f32 = 22.0;

/// One line of words `px` high takes this much of a row (canvas units): egui's row height
/// for the app's fonts is about 1.3 times the size.
pub fn table_line_h(px: f32) -> f32 {
    px * 1.3
}

/// The least height of a table row with one line of words `px` high (canvas units): a row
/// squeezed below it drew its words over the next row's (analysis 12-20, 2.1).
pub fn table_row_min(px: f32) -> f32 {
    (table_line_h(px) + 2.0 * TABLE_CELL_PAD).max(TABLE_ROW_H / 2.0)
}

/// A rectangle of cells `[r0, c0, r1, c1]` from any two corners.
pub fn cell_range(a: [usize; 2], b: [usize; 2]) -> [usize; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[0].max(b[0]),
        a[1].max(b[1]),
    ]
}

pub(crate) fn ranges_meet(a: [usize; 4], b: [usize; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

fn range_holds(outer: [usize; 4], inner: [usize; 4]) -> bool {
    outer[0] <= inner[0] && outer[1] <= inner[1] && inner[2] <= outer[2] && inner[3] <= outer[3]
}

impl NoteTable {
    /// An empty table, `cols` by `rows` (one of each at least).
    pub fn new(cols: usize, rows: usize) -> NoteTable {
        NoteTable {
            rows: vec![TableRow::empty(cols.max(1)); rows.max(1)],
            ..NoteTable::default()
        }
    }

    /// A table of these cells (a file's, an AI answer's), made whole.
    pub fn from_rows(rows: Vec<Vec<String>>) -> NoteTable {
        let mut t = NoteTable {
            rows: rows.into_iter().map(TableRow::from).collect(),
            ..NoteTable::default()
        };
        t.clean();
        t
    }

    pub fn cols(&self) -> usize {
        self.rows.first().map_or(0, |row| row.len())
    }

    /// Made whole whatever a file holds: one row and column at least, rows of one length,
    /// cells without control characters, widths and heights that can be drawn, joined cells
    /// inside the table and apart from each other.
    pub fn clean(&mut self) {
        let cols = self.rows.iter().map(|r| r.len()).max().unwrap_or(0).max(1);
        if self.rows.is_empty() {
            self.rows.push(TableRow::default());
        }
        for row in &mut self.rows {
            if row.len() != cols {
                row.resize(cols, String::new());
            }
            // A row that is as it should be stays shared, and is not written anew.
            if !row.iter().all(|c| is_clean_cell(c)) {
                for cell in row.iter_mut() {
                    *cell = clean_cell(cell);
                }
            }
        }
        let rows = self.rows.len();
        if self.widths.len() != cols || !self.widths.iter().all(|w| w.is_finite() && *w > 0.0) {
            self.widths.clear();
        }
        if self.heights.len() != rows || !self.heights.iter().all(|h| h.is_finite() && *h > 0.0) {
            self.heights.clear();
        }
        self.aligns.truncate(cols);
        if self.aligns.iter().all(|a| *a == CellAlign::Auto) {
            self.aligns.clear();
        }
        let (joined, kept) = MergeMap::of(&self.merges, rows, cols);
        self.merges = kept;
        // Of two colours a file gives one cell, the later.
        let mut seen = std::collections::HashSet::new();
        let mut fills: Vec<CellFill> = std::mem::take(&mut self.fills)
            .into_iter()
            .rev()
            .filter(|f| f.r < rows && f.c < cols && !joined.covered(f.r, f.c))
            .filter(|f| seen.insert((f.r, f.c)))
            .collect();
        fills.reverse();
        self.fills = fills;
        let mut sides: Vec<CellSide> = std::mem::take(&mut self.sides)
            .into_iter()
            .filter(|s| s.r < rows && s.c < cols && !joined.covered(s.r, s.c))
            .filter(|s| s.align != self.col_align(s.c))
            .collect();
        sides.sort_by_key(|s| (s.r, s.c));
        sides.dedup_by_key(|s| (s.r, s.c));
        self.sides = sides;
        if self.filter.as_ref().is_some_and(|f| f.col >= cols) {
            self.filter = None;
        }
    }

    /// Each column's share of the width, adding up to one.
    pub fn shares(&self) -> Vec<f32> {
        let cols = self.cols().max(1);
        let sum: f64 = self.widths.iter().map(|w| f64::from(*w)).sum();
        if self.widths.len() == cols && sum.is_finite() && sum > 0.0 {
            let share = |w: &f32| (f64::from(*w) / sum) as f32;
            self.widths.iter().map(share).collect()
        } else {
            vec![(1.0 / cols as f64) as f32; cols]
        }
    }

    /// Each row's share of the cells' height, adding up to one.
    pub fn row_shares(&self) -> Vec<f32> {
        let rows = self.rows.len().max(1);
        // In f64: added up in f32, the rows of a long table came out a thousandth short.
        let sum: f64 = self.heights.iter().map(|h| f64::from(*h)).sum();
        if self.heights.len() == rows && sum.is_finite() && sum > 0.0 {
            let share = |h: &f32| (f64::from(*h) / sum) as f32;
            self.heights.iter().map(share).collect()
        } else {
            vec![(1.0 / rows as f64) as f32; rows]
        }
    }

    /// Whether row `r` is the header row.
    pub fn is_head(&self, r: usize) -> bool {
        self.header && r == 0
    }

    /// Column `c`'s alignment as set.
    pub fn col_align(&self, c: usize) -> CellAlign {
        self.aligns.get(c).copied().unwrap_or_default()
    }

    /// Cell (`r`, `c`)'s alignment as set: its own, or its column's.
    pub fn side_of(&self, r: usize, c: usize) -> CellAlign {
        self.sides
            .binary_search_by_key(&(r, c), |s| (s.r, s.c))
            .map_or_else(|_| self.col_align(c), |i| self.sides[i].align)
    }

    /// Changes where every cell's own colour and alignment are kept (`false`: gone).
    fn move_marks(&mut self, mut to: impl FnMut(&mut usize, &mut usize) -> bool) {
        self.fills.retain_mut(|f| to(&mut f.r, &mut f.c));
        self.sides.retain_mut(|s| to(&mut s.r, &mut s.c));
        self.sides.sort_by_key(|s| (s.r, s.c));
    }

    /// Where `text` in cell (`r`, `c`) sits: as set, or for `Auto` the right for a number
    /// and the left for words.
    pub fn align(&self, r: usize, c: usize, text: &str) -> CellAlign {
        match self.side_of(r, c) {
            // No number is this long: long words are not read through for one.
            CellAlign::Auto if text.len() < 400 && crate::dataprof::number(text).is_some() => {
                CellAlign::Right
            }
            CellAlign::Auto => CellAlign::Left,
            set => set,
        }
    }

    /// The joined cells cell (`r`, `c`) is part of.
    pub fn merge_at(&self, r: usize, c: usize) -> Option<CellMerge> {
        self.merges.iter().copied().find(|m| m.contains(r, c))
    }

    /// The cell that holds cell (`r`, `c`)'s words: its joined cells' top left, or itself.
    pub fn anchor(&self, r: usize, c: usize) -> [usize; 2] {
        self.merge_at(r, c).map_or([r, c], |m| [m.r, m.c])
    }

    /// A cell hidden under joined cells (not their top left).
    pub fn covered(&self, r: usize, c: usize) -> bool {
        self.merge_at(r, c).is_some_and(|m| (m.r, m.c) != (r, c))
    }

    /// The cells from `a` to `b`, grown until no joined cells stick out of it, within the
    /// table.
    pub fn span(&self, a: [usize; 2], b: [usize; 2]) -> [usize; 4] {
        let (rows, cols) = (self.rows.len().max(1), self.cols().max(1));
        let mut range = cell_range(a, b);
        range[2] = range[2].min(rows - 1);
        range[3] = range[3].min(cols - 1);
        range[0] = range[0].min(range[2]);
        range[1] = range[1].min(range[3]);
        loop {
            let mut grown = range;
            for m in &self.merges {
                let mr = m.range();
                if ranges_meet(grown, mr) {
                    grown = [
                        grown[0].min(mr[0]),
                        grown[1].min(mr[1]),
                        grown[2].max(mr[2]),
                        grown[3].max(mr[3]),
                    ];
                }
            }
            if grown == range {
                return range;
            }
            range = grown;
        }
    }

    /// The colours of the cells `wanted` picks, to look many of them up: found one by one in
    /// the list, a table of 5,000 coloured cells took 8 ms a frame.
    pub fn fill_map(&self, wanted: impl Fn(usize, usize) -> bool) -> FillMap {
        let mut map = FillMap::default();
        for f in self.fills.iter().filter(|f| wanted(f.r, f.c)) {
            // The first one counts, as in `fill_of`.
            map.0.entry((f.r, f.c)).or_insert(f.rgb);
        }
        map
    }

    /// The table's joined cells, to look many cells up in.
    pub fn merge_map(&self) -> MergeMap {
        MergeMap::of(&self.merges, self.rows.len(), self.cols()).0
    }

    /// A cell's own colour.
    #[cfg(test)]
    pub fn fill_of(&self, r: usize, c: usize) -> Option<[u8; 3]> {
        self.fills
            .iter()
            .find(|f| (f.r, f.c) == (r, c))
            .map(|f| f.rgb)
    }

    /// Whether filter `f` shows row `r`: the header, the row typed in and the ones it is for.
    fn keeps(&self, f: &TableFilter, r: usize) -> bool {
        let picked = || {
            self.rows[r]
                .get(f.col)
                .is_some_and(|v| f.values.contains(v))
        };
        self.is_head(r) || f.typed == Some(r) || picked()
    }

    /// The different values of column `col`, in the order a sort puts them, and whether there
    /// are more than the `most` asked for.
    pub fn column_values(&self, col: usize, most: usize) -> (Vec<&str>, bool) {
        let mut found = std::collections::BTreeSet::new();
        for row in &self.rows[usize::from(self.header).min(self.rows.len())..] {
            found.insert(row.get(col).map_or("", String::as_str));
            if found.len() > most {
                break;
            }
        }
        let more = found.len() > most;
        let mut values: Vec<&str> = found.into_iter().collect();
        values.sort_by(|a, b| cell_order(a, b, false));
        values.truncate(most);
        (values, more)
    }

    /// Whether row `r` is there and shown.
    pub fn shows_row(&self, r: usize) -> bool {
        r < self.rows.len() && self.filter.as_ref().is_none_or(|f| self.keeps(f, r))
    }

    /// The rows shown: all of them, or with a filter the header and the rows it keeps.
    pub fn shown_rows(&self) -> Vec<usize> {
        match &self.filter {
            None => (0..self.rows.len()).collect(),
            Some(f) => (0..self.rows.len()).filter(|&r| self.keeps(f, r)).collect(),
        }
    }

    /// The rows of `range` that are shown: what is done to the cells picked is done to
    /// these, as in a spreadsheet. A filter's hidden rows lie between them, and Delete,
    /// Cut and a colour reached those too (12-22, L5).
    pub fn shown_in(&self, range: [usize; 4]) -> Vec<usize> {
        let picked = range[0]..range[2].saturating_add(1).min(self.rows.len());
        match &self.filter {
            None => picked.collect(),
            Some(f) => picked.filter(|&r| self.keeps(f, r)).collect(),
        }
    }

    /// Whether joined cells reach over more than one row: rows can then not be sorted,
    /// filtered or moved one by one.
    pub fn joins_rows(&self) -> bool {
        self.merges.iter().any(|m| m.rows > 1)
    }

    /// A row of empty cells before row `at`, as high as the rows are on average.
    #[cfg(test)]
    pub fn insert_row(&mut self, at: usize) {
        self.insert_rows(at, 1);
    }

    /// `count` rows of empty cells before row `at`, as high as the rows are on average.
    pub fn insert_rows(&mut self, at: usize, count: usize) {
        let cols = self.cols().max(1);
        let at = at.min(self.rows.len());
        if !self.heights.is_empty() {
            let sum: f64 = self.heights.iter().map(|h| f64::from(*h)).sum();
            let mean = (sum / self.heights.len() as f64) as f32;
            let at = at.min(self.heights.len());
            self.heights
                .splice(at..at, std::iter::repeat_n(mean, count));
        }
        self.rows
            .splice(at..at, std::iter::repeat_n(TableRow::empty(cols), count));
        for m in &mut self.merges {
            if at <= m.r {
                m.r += count;
            } else if at < m.r + m.rows {
                m.rows += count;
            }
        }
        self.move_marks(|r, _| {
            *r += if *r >= at { count } else { 0 };
            true
        });
    }

    /// A column of empty cells before column `at`, as wide as an equal share.
    #[cfg(test)]
    pub fn insert_col(&mut self, at: usize) {
        self.insert_cols(at, 1);
    }

    /// `count` columns of empty cells before column `at`, each as wide as an equal share.
    pub fn insert_cols(&mut self, at: usize, count: usize) {
        if count == 0 {
            return;
        }
        let cols = self.cols();
        let at = at.min(cols);
        let mut shares = self.shares();
        for row in &mut self.rows {
            row.splice(at..at, std::iter::repeat_n(String::new(), count));
        }
        // The new columns take an equal share; the others give it up in proportion.
        let new = 1.0 / (cols + count) as f32;
        for s in &mut shares {
            *s *= cols as f32 * new;
        }
        shares.splice(at..at, std::iter::repeat_n(new, count));
        self.widths = shares;
        if let Some(f) = self.filter.as_mut().filter(|f| f.col >= at) {
            f.col += count;
        }
        if at < self.aligns.len() {
            self.aligns
                .splice(at..at, std::iter::repeat_n(CellAlign::Auto, count));
        }
        for m in &mut self.merges {
            if at <= m.c {
                m.c += count;
            } else if at < m.c + m.cols {
                m.cols += count;
            }
        }
        self.move_marks(|_, c| {
            *c += if *c >= at { count } else { 0 };
            true
        });
    }

    /// Takes row `at` out. False when it is the last row.
    #[cfg(test)]
    pub fn remove_row(&mut self, at: usize) -> bool {
        self.remove_rows(&[at])
    }

    /// Takes the rows `gone` (in order, each once) out. False, and nothing changed, when one
    /// of them is not there or none would be left.
    pub fn remove_rows(&mut self, gone: &[usize]) -> bool {
        let rows = self.rows.len();
        if gone.is_empty() || gone.len() >= rows || gone.last().is_some_and(|r| *r >= rows) {
            return false;
        }
        // The words of a joined cell are in its first row: they go on to the first one left.
        let mut firsts = std::collections::HashMap::new();
        for m in &mut self.merges {
            let Some((first, left)) = what_is_left(gone, m.r, m.rows) else {
                m.rows = 0;
                continue;
            };
            if first != m.r {
                firsts.insert((m.r, m.c), first);
                let words = std::mem::take(&mut self.rows[m.r][m.c]);
                self.rows[first][m.c] = words;
            }
            m.r = first - before(gone, first);
            m.rows = left;
        }
        self.merges
            .retain(|m| m.rows > 1 || m.rows == 1 && m.cols > 1);
        take_out(&mut self.rows, gone);
        if self.heights.len() == rows {
            take_out(&mut self.heights, gone);
        }
        self.move_marks(|r, c| {
            if gone.binary_search(r).is_ok() {
                match firsts.get(&(*r, *c)) {
                    Some(first) => *r = *first,
                    None => return false,
                }
            }
            *r -= before(gone, *r);
            true
        });
        true
    }

    /// Takes column `at` out. False when it is the last column.
    #[cfg(test)]
    pub fn remove_col(&mut self, at: usize) -> bool {
        self.remove_cols(at, 1)
    }

    /// Takes `count` columns from column `at` on out. False, and nothing changed, when they
    /// are not all there or none would be left.
    pub fn remove_cols(&mut self, at: usize, count: usize) -> bool {
        let cols = self.cols();
        if count == 0 || count >= cols || at + count > cols {
            return false;
        }
        let gone: Vec<usize> = (at..at + count).collect();
        let mut shares = self.shares();
        let mut firsts = std::collections::HashMap::new();
        for m in &mut self.merges {
            let Some((first, left)) = what_is_left(&gone, m.c, m.cols) else {
                m.cols = 0;
                continue;
            };
            if first != m.c {
                firsts.insert((m.r, m.c), first);
                let row = &mut self.rows[m.r];
                row[first] = std::mem::take(&mut row[m.c]);
            }
            m.c = first - before(&gone, first);
            m.cols = left;
        }
        self.merges
            .retain(|m| m.cols > 1 || m.cols == 1 && m.rows > 1);
        for row in &mut self.rows {
            row.drain(at..at + count);
        }
        shares.drain(at..at + count);
        self.widths = shares;
        // The filter goes with its column.
        self.filter = self
            .filter
            .take()
            .filter(|f| gone.binary_search(&f.col).is_err())
            .map(|mut f| {
                f.col -= before(&gone, f.col);
                f
            });
        let end = (at + count).min(self.aligns.len());
        if at < end {
            self.aligns.drain(at..end);
        }
        self.move_marks(|r, c| {
            if gone.binary_search(c).is_ok() {
                match firsts.get(&(*r, *c)) {
                    Some(first) => *c = *first,
                    None => return false,
                }
            }
            *c -= before(&gone, *c);
            true
        });
        true
    }

    /// Swaps row `r` with the one below it (`down`) or above it, with their heights and
    /// colours. False at the edge, or when joined cells reach over either row.
    pub fn move_row(&mut self, r: usize, down: bool) -> bool {
        let other = if down { r + 1 } else { r.wrapping_sub(1) };
        if r >= self.rows.len() || other >= self.rows.len() {
            return false;
        }
        if self
            .merges
            .iter()
            .any(|m| m.rows > 1 && (m.contains(r, m.c) || m.contains(other, m.c)))
        {
            return false;
        }
        self.rows.swap(r, other);
        if self.heights.len() == self.rows.len() {
            self.heights.swap(r, other);
        }
        let swap = |x: &mut usize| {
            if *x == r {
                *x = other;
            } else if *x == other {
                *x = r;
            }
        };
        for m in &mut self.merges {
            swap(&mut m.r);
        }
        self.move_marks(|r, _| {
            swap(r);
            true
        });
        true
    }

    /// Swaps column `c` with the one on its right (`right`) or left, with their widths,
    /// alignments and colours. False at the edge, or when joined cells reach over either.
    pub fn move_col(&mut self, c: usize, right: bool) -> bool {
        let cols = self.cols();
        let other = if right { c + 1 } else { c.wrapping_sub(1) };
        if c >= cols || other >= cols {
            return false;
        }
        if self
            .merges
            .iter()
            .any(|m| m.cols > 1 && (m.contains(m.r, c) || m.contains(m.r, other)))
        {
            return false;
        }
        for row in &mut self.rows {
            row.swap(c, other);
        }
        let mut shares = self.shares();
        shares.swap(c, other);
        self.widths = shares;
        if self.aligns.len() <= c.max(other) {
            self.aligns.resize(c.max(other) + 1, CellAlign::Auto);
        }
        self.aligns.swap(c, other);
        if self.aligns.iter().all(|a| *a == CellAlign::Auto) {
            self.aligns.clear();
        }
        let swap = |x: &mut usize| {
            if *x == c {
                *x = other;
            } else if *x == other {
                *x = c;
            }
        };
        for m in &mut self.merges {
            swap(&mut m.c);
        }
        self.move_marks(|_, c| {
            swap(c);
            true
        });
        if let Some(f) = &mut self.filter {
            swap(&mut f.col);
        }
        true
    }

    /// Puts the rows under the header in order of column `col` (numbers by value, words as
    /// written, empty cells last), largest first with `desc`. A row keeps its height and
    /// colours. False when joined cells reach into those rows.
    pub fn sort(&mut self, col: usize, desc: bool) -> bool {
        let start = usize::from(self.header);
        if col >= self.cols() || self.merges.iter().any(|m| m.r + m.rows > start) {
            return false;
        }
        let mut order: Vec<usize> = (start..self.rows.len()).collect();
        order.sort_by(|&a, &b| cell_order(&self.rows[a][col], &self.rows[b][col], desc));
        let mut new_at = vec![0; self.rows.len()];
        for (i, &old) in order.iter().enumerate() {
            new_at[old] = start + i;
        }
        for (r, at) in new_at.iter_mut().enumerate().take(start) {
            *at = r;
        }
        let old_rows = std::mem::take(&mut self.rows);
        let mut rows = vec![TableRow::default(); old_rows.len()];
        for (old, row) in old_rows.into_iter().enumerate() {
            rows[new_at[old]] = row;
        }
        self.rows = rows;
        if self.heights.len() == self.rows.len() {
            let old = std::mem::take(&mut self.heights);
            let mut heights = vec![0.0; old.len()];
            for (r, h) in old.into_iter().enumerate() {
                heights[new_at[r]] = h;
            }
            self.heights = heights;
        }
        self.move_marks(|r, _| {
            *r = new_at[*r];
            true
        });
        true
    }

    /// Joins the cells of `range` into one, their words kept in its top-left cell. False
    /// when it is one cell, or joined cells stick out of it.
    pub fn merge(&mut self, range: [usize; 4]) -> bool {
        let [r0, c0, r1, c1] = range;
        if r1 >= self.rows.len() || c1 >= self.cols() || (r0 == r1 && c0 == c1) {
            return false;
        }
        if self
            .merges
            .iter()
            .any(|m| ranges_meet(m.range(), range) && !range_holds(range, m.range()))
        {
            return false;
        }
        self.merges.retain(|m| !range_holds(range, m.range()));
        self.join_words(range);
        self.move_marks(|r, c| (*r, *c) == (r0, c0) || !range_holds(range, [*r, *c, *r, *c]));
        self.merges.push(CellMerge {
            r: r0,
            c: c0,
            rows: r1 - r0 + 1,
            cols: c1 - c0 + 1,
        });
        true
    }

    /// Joins the cells of each of `ranges` (a sheet's, read with these rows); those that meet
    /// another or go past the table are left as they are.
    pub(crate) fn join_cells(&mut self, ranges: Vec<[usize; 4]>) {
        let (rows, cols) = (self.rows.len(), self.cols());
        for [r0, c0, r1, c1] in ranges {
            let (r1, c1) = (r1.min(rows.max(1) - 1), c1.min(cols.max(1) - 1));
            if r0 > r1 || c0 > c1 || (r0 == r1 && c0 == c1) {
                continue;
            }
            self.merges.push(CellMerge {
                r: r0,
                c: c0,
                rows: r1 - r0 + 1,
                cols: c1 - c0 + 1,
            });
        }
        self.clean();
    }

    /// The words of the cells of `range`, all in its top-left cell.
    fn join_words(&mut self, [r0, c0, r1, c1]: [usize; 4]) {
        let mut words = Vec::new();
        for row in &mut self.rows[r0..=r1] {
            for c in c0..=c1 {
                if !row[c].is_empty() {
                    words.push(std::mem::take(&mut row[c]));
                }
            }
        }
        if !words.is_empty() {
            self.rows[r0][c0] = clean_cell(&words.join(" "));
        }
    }

    /// Joins the cells of `range` row by row: one joined cell in each row. False (and
    /// nothing changed) when it is one column, or joined cells reach over several rows.
    pub fn merge_rows(&mut self, range: [usize; 4]) -> bool {
        let [r0, c0, r1, c1] = range;
        let in_a_row = |m: &CellMerge| m.rows == 1 && range_holds(range, m.range());
        if r1 >= self.rows.len()
            || c1 >= self.cols()
            || c0 == c1
            || self
                .merges
                .iter()
                .any(|m| ranges_meet(m.range(), range) && !in_a_row(m))
        {
            return false;
        }
        self.merges.retain(|m| !in_a_row(m));
        self.move_marks(|r, c| *c == c0 || !range_holds(range, [*r, *c, *r, *c]));
        for r in r0..=r1 {
            self.join_words([r, c0, r, c1]);
            self.merges.push(CellMerge {
                r,
                c: c0,
                rows: 1,
                cols: c1 - c0 + 1,
            });
        }
        true
    }

    /// Splits every joined cell that reaches into `range`; how many there were.
    pub fn unmerge(&mut self, range: [usize; 4]) -> usize {
        let before = self.merges.len();
        self.merges.retain(|m| !ranges_meet(m.range(), range));
        before - self.merges.len()
    }

    /// Sets where the words of the cells of `range` that are shown sit. A whole column's is
    /// the column's own, which Markdown can tell too.
    pub fn set_side(&mut self, range: [usize; 4], align: CellAlign) {
        let shown = self.shown_in(range);
        let joined = self.merge_map();
        for c in range[1]..=range[3].min(self.cols().saturating_sub(1)) {
            if shown.len() == self.rows.len() {
                self.set_col_align(c, align);
                continue;
            }
            self.sides
                .retain(|s| s.c != c || shown.binary_search(&s.r).is_err());
            if align == self.col_align(c) {
                continue;
            }
            for &r in &shown {
                if !joined.covered(r, c) {
                    self.sides.push(CellSide { r, c, align });
                }
            }
        }
        self.sides.sort_by_key(|s| (s.r, s.c));
    }

    /// Sets column `c`'s alignment, its cells' own with it.
    pub fn set_col_align(&mut self, c: usize, align: CellAlign) {
        if c >= self.cols() {
            return;
        }
        self.sides.retain(|s| s.c != c);
        self.aligns.resize(self.cols(), CellAlign::Auto);
        self.aligns[c] = align;
        if self.aligns.iter().all(|a| *a == CellAlign::Auto) {
            self.aligns.clear();
        }
    }

    /// Gives the cells of `range` a colour of their own, or takes it away (`None`).
    pub fn set_fill(&mut self, range: [usize; 4], rgb: Option<[u8; 3]>) {
        let shown = self.shown_in(range);
        self.fills.retain(|f| {
            !(range_holds(range, [f.r, f.c, f.r, f.c]) && shown.binary_search(&f.r).is_ok())
        });
        if let Some(rgb) = rgb {
            let joined = self.merge_map();
            for r in shown {
                for c in range[1]..=range[3].min(self.cols().saturating_sub(1)) {
                    if !joined.covered(r, c) {
                        self.fills.push(CellFill { r, c, rgb });
                    }
                }
            }
        }
    }

    /// Empties the cells of `range` that are shown; how many had words.
    pub fn clear(&mut self, range: [usize; 4]) -> usize {
        let mut n = 0;
        for r in self.shown_in(range) {
            let picked = |row: &TableRow| {
                let mut cells = row.iter().take(range[3] + 1).skip(range[1]);
                cells.any(|c| !c.is_empty())
            };
            // A row with nothing to empty stays shared.
            if !picked(&self.rows[r]) {
                continue;
            }
            for cell in self.rows[r].iter_mut().take(range[3] + 1).skip(range[1]) {
                if !cell.is_empty() {
                    cell.clear();
                    n += 1;
                }
            }
        }
        n
    }

    /// Puts `cells` in from row `r`, column `c` (as a spreadsheet pastes a range), adding
    /// rows and columns as needed. Joined cells the paste reaches are split, so no words go
    /// under them. With a filter on, the rows go in the rows shown, then in new ones: they
    /// went over the hidden rows.
    pub fn paste(&mut self, r: usize, c: usize, cells: &[Vec<String>]) {
        let want_cols = c + cells.iter().map(Vec::len).max().unwrap_or(0);
        self.insert_cols(self.cols(), want_cols.saturating_sub(self.cols()));
        let mut into: Vec<usize> = self.shown_rows().into_iter().filter(|x| *x >= r).collect();
        let (old, new) = (self.rows.len(), cells.len().saturating_sub(into.len()));
        if new > 0 {
            self.insert_rows(old, new);
            into.extend(old..old + new);
            // Shown by the filter like the rows they were pasted with.
            if let Some(f) = &self.filter {
                for row in &mut self.rows[old..] {
                    row[f.col] = f.new_value();
                }
            }
        }
        let cols = self.cols();
        for (line, at) in cells.iter().zip(&into) {
            let Some(row) = self.rows.get_mut(*at) else {
                break;
            };
            for (j, cell) in line.iter().enumerate() {
                if let Some(slot) = row.get_mut(c + j) {
                    *slot = clean_cell(cell);
                }
            }
        }
        if !cells.is_empty() && want_cols > c {
            let reach = [
                r,
                c,
                into.get(cells.len() - 1)
                    .or(into.last())
                    .copied()
                    .unwrap_or(r),
                (want_cols - 1).min(cols - 1),
            ];
            self.merges.retain(|m| !ranges_meet(m.range(), reach));
        }
    }

    /// Each column's sum or average over the rows shown (not the header), as its cells
    /// write numbers (`1,500`, `₩3,000`, `7.5%`, `4,000원`): `None` where a column has no
    /// numbers, or is mostly words. `None` with no total row.
    pub fn totals(&self) -> Option<Vec<Option<String>>> {
        let kind = self.total?;
        let body: Vec<usize> = self
            .shown_rows()
            .into_iter()
            .filter(|r| !self.is_head(*r))
            .collect();
        Some(
            (0..self.cols())
                .map(|c| {
                    let filled: Vec<&str> = body
                        .iter()
                        .map(|r| self.rows[*r][c].trim())
                        .filter(|s| !s.is_empty())
                        .collect();
                    let nums: Vec<NumberLook> =
                        filled.iter().filter_map(|s| NumberLook::of(s)).collect();
                    if nums.is_empty() || nums.len() * 2 < filled.len() {
                        return None;
                    }
                    // `▲1,000` and `(500)` were left out of the sum without a word, and △ is
                    // a rise where ▽ stands for the falls: no sum rather than a wrong one.
                    let falls = filled.iter().any(|s| s.starts_with(['▽', '▼']));
                    if falls || filled.iter().any(|s| crate::dataprof::unsure_sign(s)) {
                        return None;
                    }
                    let sum: f64 = nums.iter().map(|n| n.value).sum();
                    let value = match kind {
                        TableTotal::Sum => sum,
                        TableTotal::Average => sum / nums.len() as f64,
                    };
                    Some(NumberLook::write(&nums, value, kind))
                })
                .collect(),
        )
    }

    /// The table with its total row as a row like the others, for a file, the clipboard or a
    /// model: worked out and never typed, it was in none of them. Over every row, as all of
    /// them go there, a filter on or not. Its name goes in the first column without a total.
    pub(crate) fn with_total(&self, lang: crate::i18n::Lang) -> std::borrow::Cow<'_, NoteTable> {
        let Some(kind) = self.total else {
            return std::borrow::Cow::Borrowed(self);
        };
        let mut whole = self.clone();
        whole.filter = None;
        let Some(sums) = whole.totals().filter(|s| s.iter().any(Option::is_some)) else {
            return std::borrow::Cow::Borrowed(self);
        };
        let name = match kind {
            TableTotal::Sum => "합계",
            TableTotal::Average => "평균",
        };
        let at = sums.iter().position(Option::is_none);
        let row: Vec<String> = (sums.into_iter().enumerate())
            .map(|(c, sum)| match sum {
                Some(sum) => sum,
                None if at == Some(c) => crate::i18n::t(lang, name).to_string(),
                None => String::new(),
            })
            .collect();
        whole.total = None;
        whole.rows.push(TableRow::from(row));
        whole.clean();
        std::borrow::Cow::Owned(whole)
    }

    /// The table as a spreadsheet takes it from the clipboard: tab-separated rows, each
    /// ended by a line break as a spreadsheet's own copy is (without it, a last row of empty
    /// cells in one column was lost when pasted back: QC 12-20). A cell that starts like a
    /// formula is written as text, as every table the app writes.
    pub fn to_tsv(&self) -> String {
        self.tsv_of(0..self.rows.len(), [0, self.cols().saturating_sub(1)])
    }

    /// The cells of `range` that are shown, as `to_tsv` writes them.
    pub fn range_tsv(&self, range: [usize; 4]) -> String {
        self.tsv_of(self.shown_in(range), [range[1], range[3]])
    }

    fn tsv_of(&self, rows: impl IntoIterator<Item = usize>, range: [usize; 2]) -> String {
        rows.into_iter()
            .map(|r| {
                self.rows[r]
                    .iter()
                    .take(range[1] + 1)
                    .skip(range[0])
                    .map(|cell| quoted(&crate::filegen::safe_cell(cell), &['\t', '"', '\n']))
                    .collect::<Vec<_>>()
                    .join("\t")
                    + "\r\n"
            })
            .collect()
    }

    /// The table as a CSV file a spreadsheet opens as it is: UTF-8 with its mark (without
    /// it Excel reads Korean as another encoding), commas, rows ended by CRLF.
    pub fn to_csv(&self) -> String {
        let body: String = self
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|cell| quoted(&crate::filegen::safe_cell(cell), &[',', '"', '\n']))
                    .collect::<Vec<_>>()
                    .join(",")
                    + "\r\n"
            })
            .collect();
        format!("\u{feff}{body}")
    }

    /// The table as a Markdown table, for a prompt or a document: the header row (an empty
    /// one when the table has none, as Markdown needs one), alignments in the rule, line
    /// breaks in a cell as `<br>`.
    pub fn to_markdown(&self) -> String {
        let line = |row: &[String]| {
            let cells: Vec<String> = row
                .iter()
                .map(|c| {
                    let c = c.replace('|', "\\|").replace('\n', "<br>");
                    if c.is_empty() { " ".to_string() } else { c }
                })
                .collect();
            format!("| {} |", cells.join(" | "))
        };
        let cols = self.cols().max(1);
        let mut out = Vec::new();
        let blank = vec![String::new(); cols];
        let (head, body) = match self.rows.split_first() {
            Some((head, rest)) if self.header => (head.as_slice(), rest),
            _ => (blank.as_slice(), self.rows.as_slice()),
        };
        out.push(line(head));
        let rule: Vec<&str> = (0..cols)
            .map(|c| match self.aligns.get(c).copied().unwrap_or_default() {
                CellAlign::Auto => "---",
                CellAlign::Left => ":---",
                CellAlign::Center => ":---:",
                CellAlign::Right => "---:",
            })
            .collect();
        out.push(format!("|{}|", rule.join("|")));
        out.extend(body.iter().map(|r| line(r)));
        out.join("\n")
    }
}

/// `cell` in quotes (inner quotes doubled) when it holds any of `special`, else as it is.
fn quoted(cell: &str, special: &[char]) -> String {
    if cell.contains(special) || cell.contains('\r') {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_string()
    }
}

/// A number as a cell writes it: its value and how it looks (a currency sign before it, a
/// unit after it, decimals, thousands commas), so a total is written the same way.
#[derive(Clone, Debug, PartialEq)]
struct NumberLook {
    value: f64,
    prefix: &'static str,
    suffix: &'static str,
    decimals: usize,
    grouped: bool,
}

impl NumberLook {
    fn of(cell: &str) -> Option<NumberLook> {
        let value = crate::dataprof::number(cell)?;
        let t = cell.trim();
        let (money, t) = crate::dataprof::accounting_minus(t).unwrap_or(("", t));
        let prefix = ["₩", "$", "€", "£", "¥"]
            .into_iter()
            .find(|p| money == *p || t.trim_start_matches(['+', '-']).starts_with(p))
            .unwrap_or("");
        let suffix = ["원", "%"]
            .into_iter()
            .find(|s| t.ends_with(s))
            .unwrap_or("");
        let core = t.trim_end_matches(suffix);
        let decimals = core.split_once('.').map_or(0, |(_, d)| {
            d.chars().take_while(char::is_ascii_digit).count()
        });
        Some(NumberLook {
            value,
            prefix,
            suffix,
            decimals,
            grouped: core.contains(','),
        })
    }

    /// `value` written as the cells it came from: their sign and unit when all share one,
    /// their most decimals (an average two more, up to four), commas when any had them.
    fn write(looks: &[NumberLook], value: f64, kind: TableTotal) -> String {
        let first = &looks[0];
        let same = |f: fn(&NumberLook) -> &'static str| looks.iter().all(|l| f(l) == f(first));
        let prefix = if same(|l| l.prefix) { first.prefix } else { "" };
        let suffix = if same(|l| l.suffix) { first.suffix } else { "" };
        let most = looks.iter().map(|l| l.decimals).max().unwrap_or(0);
        let decimals = match kind {
            TableTotal::Sum => most,
            TableTotal::Average if (value * 10f64.powi(most as i32)).fract().abs() > 1e-9 => {
                (most + 2).min(4)
            }
            TableTotal::Average => most,
        };
        let digits = format!("{:.*}", decimals, value.abs());
        let digits = if looks.iter().any(|l| l.grouped) {
            group_thousands(&digits)
        } else {
            digits
        };
        let sign = if value < 0.0 && digits.chars().any(|c| c.is_ascii_digit() && c != '0') {
            "-"
        } else {
            ""
        };
        format!("{sign}{prefix}{digits}{suffix}")
    }
}

/// `1234567.5` as `1,234,567.5`.
fn group_thousands(digits: &str) -> String {
    let (int, frac) = digits
        .split_once('.')
        .map_or((digits, None), |(i, f)| (i, Some(f)));
    let mut out = String::new();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if let Some(f) = frac {
        out.push('.');
        out.push_str(f);
    }
    out
}

/// How many of `gone` (in order) come before `at`.
fn before(gone: &[usize], at: usize) -> usize {
    gone.partition_point(|g| *g < at)
}

/// Of the `len` rows or columns from `first` on, the first left once `gone` (in order) are
/// taken out, by its number before that, and how many are; None when none is.
fn what_is_left(gone: &[usize], first: usize, len: usize) -> Option<(usize, usize)> {
    let (from, to) = (before(gone, first), before(gone, first + len));
    let left = len - (to - from);
    // The rows taken out from the first on, one after the other.
    let run = gone[from..to]
        .iter()
        .enumerate()
        .take_while(|(i, g)| **g == first + i)
        .count();
    (left > 0).then_some((first + run, left))
}

/// Takes the items `gone` (in order) out of `list`.
fn take_out<T>(list: &mut Vec<T>, gone: &[usize]) {
    let (mut at, mut next) = (0, gone.iter().peekable());
    list.retain(|_| {
        let out = next.next_if(|g| **g == at).is_some();
        at += 1;
        !out
    });
}

/// Whether a cell is as `clean_cell` leaves it.
fn is_clean_cell(cell: &str) -> bool {
    !cell.chars().any(|c| c.is_control() && c != '\n')
        && !cell.ends_with('\n')
        && cell.split('\n').all(|l| l.trim_end().len() == l.len())
}

/// A cell as the table keeps it: its lines (a tab is a space, a CR a line break), no control
/// characters, no spaces at a line's end or empty lines at its end.
pub fn clean_cell(cell: &str) -> String {
    let kept: String = cell
        .replace("\r\n", "\n")
        .chars()
        .map(|c| match c {
            '\t' => ' ',
            '\r' => '\n',
            c => c,
        })
        .filter(|c| *c == '\n' || !c.is_control())
        .collect();
    let lines: Vec<&str> = kept.split('\n').map(str::trim_end).collect();
    lines.join("\n").trim_end_matches('\n').to_string()
}

/// Cells from text copied out of a spreadsheet (tab-separated rows; a quoted cell may hold
/// tabs, line breaks and doubled quotes). A last empty line is not a row.
pub fn parse_tsv(text: &str) -> Vec<Vec<String>> {
    parse_delimited(text, '\t')
}

/// Cells from rows split by `delim` (RFC 4180 quotes: a quoted cell may hold `delim`, line
/// breaks and doubled quotes). A last empty line is not a row.
pub fn parse_delimited(text: &str, delim: char) -> Vec<Vec<String>> {
    parse_delimited_at(text, delim)
        .into_iter()
        .map(|(_, row)| row)
        .collect()
}

/// `parse_delimited`, each row with the lines of the text it stands on.
pub fn parse_delimited_at(text: &str, delim: char) -> Vec<(std::ops::Range<usize>, Vec<String>)> {
    let mut rows: Vec<(std::ops::Range<usize>, Vec<String>)> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    let mut at_start = true;
    // The line the reading is on, and the one the row began on.
    let (mut line, mut first) = (0, 0);
    while let Some(ch) = chars.next() {
        if quoted {
            line += usize::from(ch == '\n');
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    quoted = false;
                }
            } else {
                cell.push(ch);
            }
            continue;
        }
        match ch {
            '"' if at_start => {
                quoted = true;
                at_start = false;
            }
            c if c == delim => {
                row.push(std::mem::take(&mut cell));
                at_start = true;
            }
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                row.push(std::mem::take(&mut cell));
                rows.push((first..line + 1, std::mem::take(&mut row)));
                line += usize::from(ch == '\n');
                first = line;
                at_start = true;
            }
            _ => {
                cell.push(ch);
                at_start = false;
            }
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push((first..line + 1, row));
    }
    for (_, row) in &mut rows {
        row.iter_mut().for_each(crate::dataprof::unmark);
    }
    rows
}

/// Tables a file holds are made whole (`NoteTable::clean`): a hand-edited file could hold
/// ragged rows, or widths that cannot be drawn.
pub fn clean_note_tables(notes: &mut [CanvasNote]) {
    for n in notes {
        if let Some(t) = n.table.as_mut() {
            t.clean();
        }
    }
}

/// A picture note's header strip and the margin around its picture (canvas units).
pub const NOTE_HEAD: f32 = 18.0;
pub const IMAGE_PAD: f32 = 4.0;
/// A new picture note fits in this box (canvas units), keeping the picture's shape.
pub const IMAGE_NOTE_MAX: [f32; 2] = [360.0, 300.0];
/// A picture note's frame when none is picked: a print's white border.
pub const IMAGE_FRAME: [u8; 3] = [255, 255, 255];

/// The note size that shows a `w`×`h` picture whole at `width` canvas units wide (None:
/// as large as `IMAGE_NOTE_MAX` allows), never under `NOTE_MIN`.
pub fn image_note_size(w: u32, h: u32, width: Option<f32>) -> [f32; 2] {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let inner_w = match width {
        Some(width) if width.is_finite() => width - 2.0 * IMAGE_PAD,
        _ => {
            let room_w = IMAGE_NOTE_MAX[0] - 2.0 * IMAGE_PAD;
            let room_h = IMAGE_NOTE_MAX[1] - NOTE_HEAD - 1.5 * IMAGE_PAD;
            // A small picture is not blown up past its own size.
            w.min(room_w).min(room_h * w / h)
        }
    };
    let inner_w = inner_w.max(1.0);
    [
        (inner_w + 2.0 * IMAGE_PAD).max(NOTE_MIN[0]),
        (inner_w * h / w + NOTE_HEAD + 1.5 * IMAGE_PAD).max(NOTE_MIN[1]),
    ]
}

/// A picture path a file names is not followed onto the network: opening `\\host\share`
/// makes Windows sign in to that host. The note stays a picture note, shown as missing.
pub fn clean_note_images(notes: &mut [CanvasNote]) {
    for n in notes {
        if n.image
            .as_deref()
            .is_some_and(crate::media::is_network_path)
        {
            n.image = Some(String::new());
        }
    }
}

/// How a memo's text is drawn, for the whole memo. The default draws it as it always was.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct MemoStyle {
    /// English family name of an installed font; "" is the app's font.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub font: String,
    /// Canvas units; None is the memo's usual size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    /// None is the memo's usual ink.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// A table note's cells have sides of their own (`NoteTable::sides`) and do not read this.
    #[serde(
        skip_serializing_if = "TextAlign::is_left",
        deserialize_with = "crate::store::lenient"
    )]
    pub align: TextAlign,
    /// Lines on a side of their own: line `i` (a line ends at Enter, not where it wraps) is on
    /// `lines[i]`, those past its end on `align`. Empty when all are on one side.
    #[serde(
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::store::lenient_each"
    )]
    pub lines: Vec<TextAlign>,
}

/// Where a memo's lines sit between its edges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

impl TextAlign {
    pub fn is_left(&self) -> bool {
        *self == Self::Left
    }
}

impl From<TextAlign> for CellAlign {
    fn from(align: TextAlign) -> Self {
        match align {
            TextAlign::Left => Self::Left,
            TextAlign::Center => Self::Center,
            TextAlign::Right => Self::Right,
        }
    }
}

impl MemoStyle {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The side line `i` is on.
    pub fn line(&self, i: usize) -> TextAlign {
        self.lines.get(i).copied().unwrap_or(self.align)
    }

    /// The side lines `at` (first and last) are all on, if it is one.
    pub fn side_of(&self, at: [usize; 2]) -> Option<TextAlign> {
        let side = self.line(at[0]);
        (at[0]..=at[1])
            .all(|i| self.line(i) == side)
            .then_some(side)
    }

    /// Puts lines `at` (first and last) of a memo of `count` lines on a side.
    pub fn align_lines(&mut self, at: [usize; 2], count: usize, to: TextAlign) {
        let side = |i| {
            if (at[0]..=at[1]).contains(&i) {
                to
            } else {
                self.line(i)
            }
        };
        self.set_lines((0..count).map(side).collect());
    }

    /// Puts the whole memo on a side.
    pub fn align_all(&mut self, to: TextAlign) {
        self.align = to;
        self.lines.clear();
    }

    fn set_lines(&mut self, mut all: Vec<TextAlign>) {
        if let Some(&side) = all.first()
            && all.iter().all(|a| *a == side)
        {
            self.align = side;
        }
        while all.last() == Some(&self.align) {
            all.pop();
        }
        self.lines = all;
    }

    /// Keeps every line on its side as the words change from `before` to `after`: a line
    /// made with Enter is on the side of the one it came from, a line pasted in on that of
    /// the one above.
    pub fn follow(&mut self, before: &str, after: &str) {
        if self.lines.is_empty() || before == after {
            return;
        }
        let old: Vec<&str> = before.split('\n').collect();
        let new: Vec<&str> = after.split('\n').collect();
        let top = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let end = (old[top..].iter().rev())
            .zip(new[top..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let changed = old.len() - end - top;
        let side = |i: usize| {
            self.line(if i < top {
                i
            } else if i + end >= new.len() {
                i + old.len() - new.len()
            } else if changed > 0 {
                top + (i - top).min(changed - 1)
            } else {
                top.saturating_sub(1)
            })
        };
        self.set_lines((0..new.len()).map(side).collect());
    }

    /// `text` before a text box changes it, for `follow`: nothing when no line has a side
    /// of its own.
    pub fn text_before(&self, text: &str) -> String {
        if self.lines.is_empty() {
            String::new()
        } else {
            text.to_string()
        }
    }

    /// The size in range. A file can hold anything, and egui panics on a size it cannot use.
    pub fn clean_size(&self) -> Option<f32> {
        self.size
            .filter(|s| s.is_finite())
            .map(|s| s.clamp(MEMO_SIZE_MIN, MEMO_SIZE_MAX))
    }
}

pub const MEMO_SIZE_MIN: f32 = 8.0;
pub const MEMO_SIZE_MAX: f32 = 72.0;
/// A sticky note's text size when none is set (canvas units).
pub const NOTE_TEXT_SIZE: f32 = 13.0;

fn default_note_size() -> [f32; 2] {
    [220.0, 150.0]
}

fn default_note_color() -> [u8; 3] {
    NOTE_COLORS[0]
}

/// Note colors offered in a note's menu (soft, so dark text reads on all of them).
pub const NOTE_COLORS: [[u8; 3]; 5] = [
    [255, 240, 170],
    [200, 240, 205],
    [205, 225, 255],
    [255, 212, 225],
    [228, 214, 252],
];

/// Smallest note (canvas units).
pub const NOTE_MIN: [f32; 2] = [120.0, 70.0];

impl CanvasGroup {
    /// Whether a card (canvas pos + size) belongs to the frame: its center lies inside.
    pub fn contains(&self, pos: [f32; 2], size: [f32; 2]) -> bool {
        let c = [pos[0] + size[0] / 2.0, pos[1] + size[1] / 2.0];
        c[0] >= self.rect[0] && c[0] <= self.rect[2] && c[1] >= self.rect[1] && c[1] <= self.rect[3]
    }
}

/// Lays blocks of cards out side by side, each block a grid of its own (`blocks`: the ids
/// of each block in order; `framed`: whether the block has a group frame, which needs room
/// for its title bar). Blocks wrap to a new shelf past `wrap` canvas units. Returns each
/// card's position.
pub fn tile_blocks(
    blocks: &[(Vec<usize>, bool)],
    origin: [f32; 2],
    wrap: f32,
) -> HashMap<usize, [f32; 2]> {
    let mut out = HashMap::new();
    let (mut x, mut y, mut shelf_h) = (origin[0], origin[1], 0.0_f32);
    for (ids, framed) in blocks {
        if ids.is_empty() {
            continue;
        }
        let cols = tile_columns(ids.len(), 1.6);
        let rows = ids.len().div_ceil(cols);
        let pad = if *framed { [32.0, 56.0] } else { [0.0, 0.0] };
        let w = cols as f32 * TILE_W + 2.0 * pad[0];
        let h = rows as f32 * TILE_H + pad[1] + pad[0];
        if x > origin[0] && x + w > origin[0] + wrap {
            x = origin[0];
            y += shelf_h + 48.0;
            shelf_h = 0.0;
        }
        let tiles = tile_positions_in(ids.len(), [x + pad[0], y + pad[1]], cols);
        for (id, pos) in ids.iter().zip(tiles) {
            out.insert(*id, pos);
        }
        x += w + 48.0;
        shelf_h = shelf_h.max(h);
    }
    out
}

/// Frame around cards (`(pos, size)`), with room for the title bar.
pub fn group_bounds(cards: &[([f32; 2], [f32; 2])]) -> Option<[f32; 4]> {
    if cards.is_empty() {
        return None;
    }
    let x0 = cards.iter().map(|c| c.0[0]).fold(f32::MAX, f32::min);
    let y0 = cards.iter().map(|c| c.0[1]).fold(f32::MAX, f32::min);
    let x1 = cards
        .iter()
        .map(|c| c.0[0] + c.1[0])
        .fold(f32::MIN, f32::max);
    let y1 = cards
        .iter()
        .map(|c| c.0[1] + c.1[1])
        .fold(f32::MIN, f32::max);
    Some([x0 - 24.0, y0 - 48.0, x1 + 24.0, y1 + 24.0])
}

/// How to line up selected cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignOp {
    Left,
    Top,
    Right,
    Bottom,
    /// Even horizontal gaps, left to right.
    SpreadX,
    /// Even vertical gaps, top to bottom.
    SpreadY,
}

/// New positions for `(id, pos, size)` cards. Spreading keeps the first card in place.
pub fn align_positions(
    items: &mut [(usize, [f32; 2], [f32; 2])],
    how: AlignOp,
) -> Vec<(usize, [f32; 2])> {
    let left = items.iter().map(|i| i.1[0]).fold(f32::MAX, f32::min);
    let top = items.iter().map(|i| i.1[1]).fold(f32::MAX, f32::min);
    let right = items
        .iter()
        .map(|i| i.1[0] + i.2[0])
        .fold(f32::MIN, f32::max);
    let bottom = items
        .iter()
        .map(|i| i.1[1] + i.2[1])
        .fold(f32::MIN, f32::max);
    match how {
        AlignOp::Left => items.iter().map(|i| (i.0, [left, i.1[1]])).collect(),
        AlignOp::Top => items.iter().map(|i| (i.0, [i.1[0], top])).collect(),
        AlignOp::Right => items
            .iter()
            .map(|i| (i.0, [right - i.2[0], i.1[1]]))
            .collect(),
        AlignOp::Bottom => items
            .iter()
            .map(|i| (i.0, [i.1[0], bottom - i.2[1]]))
            .collect(),
        AlignOp::SpreadX | AlignOp::SpreadY => {
            let ax = usize::from(how == AlignOp::SpreadY);
            items.sort_by(|a, b| a.1[ax].total_cmp(&b.1[ax]));
            let span = if ax == 0 { right - left } else { bottom - top };
            let used: f32 = items.iter().map(|i| i.2[ax]).sum();
            // Never closer than 16 units: spreading overlapping cards pulls them apart.
            let gap = ((span - used) / (items.len() - 1) as f32).max(16.0);
            let mut at = if ax == 0 { left } else { top };
            items
                .iter()
                .map(|i| {
                    let mut p = i.1;
                    p[ax] = at;
                    at += i.2[ax] + gap;
                    (i.0, p)
                })
                .collect()
        }
    }
}

/// Snaps a canvas position to the `step` grid.
pub fn snap_to_grid(p: [f32; 2], step: f32) -> [f32; 2] {
    [(p[0] / step).round() * step, (p[1] / step).round() * step]
}

/// Canvas grid step that dropped cards snap to (when grid snapping is on).
pub const SNAP_STEP: f32 = 24.0;

/// Canvas-space size of a card from its last screen rect. Dividing by the real zoom inflated
/// it up to 10x when zoomed far out (the content had stopped shrinking at 0.4), and declump,
/// fit-view and new-card placement then pushed cards far apart.
pub fn canvas_size(last_rect: Option<[f32; 4]>, zoom: f32) -> [f32; 2] {
    // Below the floor the canvas shows tiles drawn at exactly size x zoom, so the real zoom
    // gives the size back; a card's content stops shrinking only above it.
    let z = zoom.max(crate::zoom::MIN_ZOOM);
    last_rect
        .map(|r| [(r[2] - r[0]) / z, (r[3] - r[1]) / z])
        .unwrap_or([320.0, 420.0])
}

pub fn find_free_spot(want: [f32; 2], size: [f32; 2], taken: &[[f32; 4]], margin: f32) -> [f32; 2] {
    let at = |p: [f32; 2]| [p[0], p[1], p[0] + size[0], p[1] + size[1]];
    if taken.iter().all(|t| !rects_overlap(at(want), *t, margin)) {
        return want;
    }
    for ring in 1..=30 {
        let d = ring as f32 * 40.0;
        // Right and down first: new cards appear where the eye reads on, not above the view.
        let pts = [
            [d, 0.0],
            [0.0, d],
            [d, d],
            [-d, d],
            [-d, 0.0],
            [d, -d],
            [0.0, -d],
            [-d, -d],
        ];
        for [dx, dy] in pts {
            let p = [want[0] + dx, want[1] + dy];
            if taken.iter().all(|t| !rects_overlap(at(p), *t, margin)) {
                return p;
            }
        }
    }
    // Cards all around, as in the middle of a big tiled board: beside all of them, on the
    // side nearest to `want` (it was laid over four of them).
    let bounds = taken
        .iter()
        .fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, t| {
            [
                b[0].min(t[0]),
                b[1].min(t[1]),
                b[2].max(t[2]),
                b[3].max(t[3]),
            ]
        });
    let gap = margin + 1.0;
    let sides = [
        [bounds[2] + gap, want[1]],
        [want[0], bounds[3] + gap],
        [bounds[0] - gap - size[0], want[1]],
        [want[0], bounds[1] - gap - size[1]],
    ];
    let far = |p: &[f32; 2]| (p[0] - want[0]).abs() + (p[1] - want[1]).abs();
    sides
        .into_iter()
        .filter(|p| p[0].is_finite() && p[1].is_finite())
        .min_by(|a, b| far(a).total_cmp(&far(b)))
        .unwrap_or(want)
}

/// Where `query` (lower case) is in `text`, whatever the case of the letters there.
pub fn find_words(text: &str, query: &str) -> Option<std::ops::Range<usize>> {
    let first = query.chars().next()?;
    // Letters without case (Korean, digits): as they are.
    if query.chars().all(|c| c.to_lowercase().eq(c.to_uppercase())) {
        return text.find(query).map(|at| at..at + query.len());
    }
    let same = |c: char, q: char| c == q || (c != q && c.to_lowercase().next() == Some(q));
    text.char_indices().find_map(|(at, c)| {
        if !same(c, first) {
            return None;
        }
        let mut here = text[at..].char_indices();
        let mut end = at;
        for q in query.chars() {
            let (i, c) = here.next().filter(|(_, c)| same(*c, q))?;
            end = at + i + c.len_utf8();
        }
        Some(at..end)
    })
}

/// Snaps the dragged card to neighbor card edges like a magnet.
/// In screen coordinates; picks the nearest alignment within the threshold.
pub fn magnetic_snap(
    origin: [f32; 2],
    size: [f32; 2],
    others: &[[f32; 4]],
    threshold: f32,
) -> [f32; 2] {
    let (w, h) = (size[0], size[1]);
    let mut ox = origin[0];
    let mut oy = origin[1];
    let mut best_dx = threshold;
    let mut best_dy = threshold;
    // Every candidate is measured from where the card is, not from the last one taken:
    // that chained 0 → 9 → 12 past a threshold of 10.
    for r in others {
        // Vertical edges: left-left, left-right, right-left, right-right
        for cand in [r[0], r[2] - w, r[0] - w, r[2]] {
            let d = (origin[0] - cand).abs();
            if d < best_dx {
                best_dx = d;
                ox = cand;
            }
        }
        // Horizontal edges: top-top, top-bottom, bottom-top, bottom-bottom
        for cand in [r[1], r[3] - h, r[1] - h, r[3]] {
            let d = (origin[1] - cand).abs();
            if d < best_dy {
                best_dy = d;
                oy = cand;
            }
        }
    }
    [ox, oy]
}

impl PromptNode {
    /// Whether the answer it holds stopped at the model's output limit: it looks finished
    /// and is not. One corrected by hand since is the person's.
    pub fn answer_cut(&self) -> bool {
        !self.output_edited && !self.output.is_empty() && self.last_usage.is_some_and(|u| u.cut > 0)
    }
}

/// Preserves run artifacts. Undo/redo restores structure only and
/// matches by id so fresh output, counts, and timestamps survive.
/// Only results from runs that finished after the snapshot are carried over: undoing
/// "clear outputs" must bring the cleared outputs back, not keep the empty live ones.
pub fn restore_results(current: &[PromptNode], restored: &mut [PromptNode]) {
    for node in restored.iter_mut() {
        if let Some(live) = current.iter().find(|n| n.id == node.id) {
            let ran_since = live.last_done != node.last_done || live.run_count != node.run_count;
            if ran_since {
                node.output = live.output.clone();
                node.prev_output = live.prev_output.clone();
                node.output_edited = live.output_edited;
                node.kept_edit = live.kept_edit.clone();
                node.said = live.said.clone();
                node.run_count = live.run_count;
                node.last_secs = live.last_secs;
                node.last_done = live.last_done;
                // A media run's file belongs to the result, like its "[saved] path" output.
                node.image_path = live.image_path.clone();
                node.audio_path = live.audio_path.clone();
                // The rest of that run's result (branch, cost, skills) goes with its output.
                node.branch_taken = live.branch_taken.clone();
                node.last_usage = live.last_usage;
                node.last_cost = live.last_cost;
                node.last_skills = live.last_skills.clone();
                // What the kept output was made from: with the older fingerprint, "reuse
                // what did not change" served this answer for the undone prompt.
                node.last_fingerprint = live.last_fingerprint.clone();
                node.branch_skipped = live.branch_skipped;
                node.outside_output = live.outside_output;
                node.answered_by = live.answered_by.clone();
                node.made_by = live.made_by;
                node.reused = live.reused;
            }
            // Schedule progress (next due time, run count) is an artifact too, so preserve it.
            node.sched.next_due = live.sched.next_due;
            node.sched.runs_done = live.sched.runs_done;
            node.sched.answers = live.sched.answers;
        }
    }
}

/// Port (dot) centers relative to the card screen rect. Output on the right, input on the left.
pub const PORT_GAP: f32 = 10.0;
/// Port hit radius (px).
pub const PORT_HIT: f32 = 17.0;
/// Side length (px) of the unlink button hit area. Always shown mid-link.
pub const UNLINK_HIT: f32 = 28.0;

/// How far a port sits from its card: `PORT_GAP` for a card at full size, less for a small
/// one. Zoomed out, a fixed 10 px was more than the gap between tiles, and an output port
/// landed inside the next tile.
pub fn port_gap(rect: [f32; 4]) -> f32 {
    ((rect[2] - rect[0]) * 0.035).clamp(3.0, PORT_GAP)
}

pub fn out_port(rect: [f32; 4]) -> [f32; 2] {
    [rect[2] + port_gap(rect), (rect[1] + rect[3]) / 2.0]
}

pub fn in_port(rect: [f32; 4]) -> [f32; 2] {
    [rect[0] - port_gap(rect), (rect[1] + rect[3]) / 2.0]
}

/// The mark a node's output starts with when its last run gave no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailMark {
    /// `[오류] ` / `[error] `.
    Error,
    /// `[건너뜀] ` / `[skipped] `: after a failed or rejected input, or a run's limit.
    Skipped,
    /// `[거절됨] ` / `[rejected] `: a person said no at an approval.
    Rejected,
    /// `[취소됨] ` / `[cancelled] `.
    Cancelled,
}

/// The failure marks in every UI language. An output keeps the language the app was in
/// when it was written (`[Fehler] …`), and a document is opened in any language: knowing
/// only Korean and English, a failed node in 32 languages counted as answered.
struct FailMarks {
    /// The bracketed word, lowercased (`[fehler]`), and what it marks.
    words: HashMap<String, FailMark>,
    /// The skip after a person's rejection, in every language.
    stopped: Vec<&'static str>,
}

fn fail_marks() -> &'static FailMarks {
    static MARKS: std::sync::LazyLock<FailMarks> = std::sync::LazyLock::new(|| {
        use crate::i18n::{Lang, keys_starting_with, t};
        let mut words = HashMap::new();
        for (ko, mark) in [
            ("[오류]", FailMark::Error),
            ("[건너뜀]", FailMark::Skipped),
            ("[거절됨]", FailMark::Rejected),
            ("[취소됨]", FailMark::Cancelled),
        ] {
            // Every message the app writes with the mark, so one translated with another
            // word still counts.
            for key in keys_starting_with(ko) {
                for lang in Lang::ALL {
                    if let Some(word) = bracket_word(t(lang, key)) {
                        words.entry(word.to_lowercase()).or_insert(mark);
                    }
                }
            }
        }
        let stopped = Lang::ALL
            .iter()
            .map(|&lang| t(lang, "[건너뜀] 앞 노드에서 사람이 거절했습니다."))
            .collect();
        FailMarks { words, stopped }
    });
    &MARKS
}

/// The `[…]` a text starts with, brackets included (a short word, not a JSON array).
fn bracket_word(s: &str) -> Option<&str> {
    if !s.starts_with('[') {
        return None;
    }
    let (end, _) = s.char_indices().take(40).find(|&(_, c)| c == ']')?;
    Some(&s[..end + 1])
}

/// What a node's output marks it as, in any UI language: `[Fehler] …` is an error whatever
/// language the app is in now. None for an answer.
pub fn fail_mark(s: &str) -> Option<FailMark> {
    let word = bracket_word(s)?;
    if !s[word.len()..].starts_with(' ') {
        return None;
    }
    fail_marks().words.get(&word.to_lowercase()).copied()
}

/// Detects whether output text is an error, in any UI language.
pub fn is_error_output(s: &str) -> bool {
    fail_mark(s) == Some(FailMark::Error)
}

/// Output of a node that did not produce an answer in its last run: an error, a skip after
/// a failed input, a person's rejection, a cancel.
pub fn is_failed_output(s: &str) -> bool {
    fail_mark(s).is_some()
}

/// Output of a node a person rejected at an approval.
pub fn is_rejected_output(s: &str) -> bool {
    fail_mark(s) == Some(FailMark::Rejected)
}

/// Output of a node stopped by a person: rejected, or skipped after a rejection.
pub fn is_stopped_by_person(s: &str) -> bool {
    is_rejected_output(s) || fail_marks().stopped.iter().any(|m| s.starts_with(m))
}

/// Most automatic retries a node can ask for.
pub const MAX_AUTO_RETRIES: u32 = 5;

/// What a node does when one of its inputs failed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FailPolicy {
    /// Skipped, and the nodes after it too.
    #[default]
    Skip,
    /// Runs with the inputs that did answer (nothing at all: skipped).
    Available,
    /// Runs anyway, the failure notices included (to report or handle them).
    Always,
}

impl FailPolicy {
    pub const ALL: [FailPolicy; 3] = [FailPolicy::Skip, FailPolicy::Available, FailPolicy::Always];

    pub fn is_default(&self) -> bool {
        *self == FailPolicy::Skip
    }

    pub fn label(&self, lang: crate::i18n::Lang) -> &'static str {
        use crate::i18n::t;
        match self {
            Self::Skip => t(lang, "건너뛰기"),
            Self::Available => t(lang, "답한 입력만으로 실행"),
            Self::Always => t(lang, "실패 내용까지 받아 실행"),
        }
    }
}

/// Short title for header display. Truncates over 16 chars to 15 chars + "…".
pub fn short_title(s: &str) -> String {
    if s.chars().count() > 16 {
        format!("{}…", s.chars().take(15).collect::<String>())
    } else {
        s.to_string()
    }
}

/// Clamps node X so it never slides fully under a panel. Y is unlimited.
/// `pos` and `canvas` are in canvas coordinates; `central` and `card_w` in screen coordinates.
/// A card slightly under a panel stays put while its 60px grab area remains visible.
/// A tight clamp would snap the card to the wall on grab, making it unmovable.
pub fn clamp_panel_x(
    pos: [f32; 2],
    card_w: f32,
    central: Option<[f32; 4]>,
    canvas: [f32; 2],
    zoom: f32,
) -> [f32; 2] {
    let Some(r) = central else {
        return pos;
    };
    let zoom = zoom.max(0.001);
    let w = card_w.max(80.0);
    let ox = pos[0] * zoom + canvas[0];
    let (lo, hi) = (r[0] - w + 60.0, r[2] - 60.0);
    let cx = ox.clamp(lo.min(hi), lo.max(hi));
    [(cx - canvas[0]) / zoom, pos[1]]
}

/// Clamps the node top-left inside the map bounds. Canvas coordinates.
/// When the card exceeds the board, leaves only the 60x40 grab area visible.
/// The app uses [`clamp_board_step`] (cards parked outside stay free); this is the reference rule its tests pin down.
#[cfg(test)]
pub fn clamp_board(pos: [f32; 2], size: [f32; 2], board: [f32; 2]) -> [f32; 2] {
    let (w, h) = (size[0].max(80.0), size[1].max(80.0));
    let (bw, bh) = (board[0].max(400.0), board[1].max(400.0));
    let x = if w <= bw {
        pos[0].clamp(0.0, bw - w)
    } else {
        pos[0].clamp(bw - w, bw - 60.0)
    };
    let y = if h <= bh {
        pos[1].clamp(0.0, bh - h)
    } else {
        pos[1].clamp(bh - h, bh - 40.0)
    };
    [x, y]
}

/// One-sided guard: blocks only exits from inside, leaves outside cards alone.
/// Pulling an outside card inward would look like teleporting.
pub fn block_exit(old: f32, new: f32, lo: f32, hi: f32) -> f32 {
    if old < lo || old > hi {
        new
    } else {
        new.clamp(lo, hi)
    }
}

/// Board guard for moves. Cards inside cannot cross the boundary,
/// while cards outside move freely (entering is not blocked either).
/// `None` is the unlimited map: every move goes through.
pub fn clamp_board_step(
    old: [f32; 2],
    new: [f32; 2],
    size: [f32; 2],
    board: Option<[f32; 2]>,
) -> [f32; 2] {
    let Some(board) = board else {
        return new;
    };
    let (w, h) = (size[0].max(80.0), size[1].max(80.0));
    let (bw, bh) = (board[0].max(400.0), board[1].max(400.0));
    let (xlo, xhi) = if w <= bw {
        (0.0, bw - w)
    } else {
        (bw - w, bw - 60.0)
    };
    let (ylo, yhi) = if h <= bh {
        (0.0, bh - h)
    } else {
        (bh - h, bh - 40.0)
    };
    [
        block_exit(old[0], new[0], xlo, xhi),
        block_exit(old[1], new[1], ylo, yhi),
    ]
}

/// Panel guard for moves. `old`, `new`, and `canvas` are in canvas coordinates;
/// `central` and `card_w` are in screen coordinates. Outside cards stay free.
pub fn clamp_panel_x_step(
    old: [f32; 2],
    new: [f32; 2],
    card_w: f32,
    central: Option<[f32; 4]>,
    canvas: [f32; 2],
    zoom: f32,
) -> [f32; 2] {
    let Some(r) = central else {
        return new;
    };
    let zoom = zoom.max(0.001);
    let w = card_w.max(80.0);
    let oox = old[0] * zoom + canvas[0];
    let onx = new[0] * zoom + canvas[0];
    let (lo, hi) = (r[0] - w + 60.0, r[2] - 60.0);
    let cx = block_exit(oox, onx, lo.min(hi), lo.max(hi));
    [(cx - canvas[0]) / zoom, new[1]]
}

/// Builds diagonally offset placement coordinates so nodes do not overlap.
pub fn cascade_pos(seed: usize) -> [f32; 2] {
    let k = seed as f32;
    [40.0 + (k * 60.0) % 500.0, 60.0 + (k * 40.0) % 300.0]
}

/// Builds grid coordinates for `count` nodes starting at `origin`, like a go board.
/// Pure function, so it is testable.
pub fn tile_positions(count: usize, origin: [f32; 2]) -> Vec<[f32; 2]> {
    tile_positions_in(count, origin, 3)
}

/// Grid cell of one card in [`tile_positions`]: a fresh card (322 px wide, 492-519 px tall
/// by language) plus a gap. At 470 px rows the cards of a tiled board overlapped.
pub const TILE_W: f32 = 330.0;
pub const TILE_H: f32 = 540.0;

/// [`tile_positions_in`] for cards of known canvas `sizes`: each column as wide as its widest
/// card and each row as tall as its tallest (never less than a grid cell), so cards that grew
/// with an answer or a resize do not overlap their neighbours.
pub fn tile_positions_sized(sizes: &[[f32; 2]], origin: [f32; 2], cols: usize) -> Vec<[f32; 2]> {
    // The grid's own gaps: 8 px between columns, at least 16 px between rows.
    const GAP: [f32; 2] = [8.0, 16.0];
    let cols = cols.max(1);
    let rows = sizes.len().div_ceil(cols);
    let mut col_w = vec![TILE_W; cols];
    let mut row_h = vec![TILE_H; rows];
    for (i, s) in sizes.iter().enumerate() {
        let (w, h) = (s[0].max(0.0), s[1].max(0.0));
        if w.is_finite() {
            col_w[i % cols] = col_w[i % cols].max(w + GAP[0]);
        }
        if h.is_finite() {
            row_h[i / cols] = row_h[i / cols].max(h + GAP[1]);
        }
    }
    let x_at: Vec<f32> = col_w
        .iter()
        .scan(origin[0], |x, w| {
            let at = *x;
            *x += w;
            Some(at)
        })
        .collect();
    let y_at: Vec<f32> = row_h
        .iter()
        .scan(origin[1], |y, h| {
            let at = *y;
            *y += h;
            Some(at)
        })
        .collect();
    (0..sizes.len())
        .map(|i| [x_at[i % cols], y_at[i / cols]])
        .collect()
}

/// [`tile_positions`] with `cols` columns.
pub fn tile_positions_in(count: usize, origin: [f32; 2], cols: usize) -> Vec<[f32; 2]> {
    let cols = cols.max(1);
    (0..count)
        .map(|i| {
            let col = (i % cols) as f32;
            let row = (i / cols) as f32;
            [origin[0] + col * TILE_W, origin[1] + row * TILE_H]
        })
        .collect()
}

/// Columns for `count` cards in a view of `aspect` (width / height): three for a few, then
/// what makes the grid about the view's shape. Three columns made 500 cards a tower 167
/// rows tall, unreadable at the zoom that shows them all.
pub fn tile_columns(count: usize, aspect: f32) -> usize {
    if count <= 9 {
        return 3;
    }
    let aspect = if aspect.is_finite() && aspect > 0.1 {
        aspect
    } else {
        1.6
    };
    let cols = (count as f32 * aspect * TILE_H / TILE_W).sqrt().round() as usize;
    cols.clamp(3, count)
}

/// How deep each node sits in the flow (0: no inputs on the canvas).
pub fn flow_depths(nodes: &[PromptNode]) -> HashMap<usize, usize> {
    // Walked by hand: recursive, a long chain met in the wrong order went one call deeper
    // per link (up to 10,000) on the window's 1 MB stack.
    let by_id = index_by_id(nodes);
    let mut memo: HashMap<usize, usize> = HashMap::new();
    let mut on_stack: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for n in nodes {
        if memo.contains_key(&n.id) {
            continue;
        }
        on_stack.insert(n.id);
        // (node, its next input to look at, deepest input + 1 so far)
        let mut stack: Vec<(usize, usize, usize)> = vec![(n.id, 0, 0)];
        while let Some(&(id, k, best)) = stack.last() {
            let depth_now = stack.len();
            let Some(top) = stack.last_mut() else {
                break;
            };
            match by_id.get(&id).and_then(|x| x.inputs.get(k)).copied() {
                Some(i) => {
                    top.1 += 1;
                    if !by_id.contains_key(&i) {
                        continue;
                    }
                    if let Some(d) = memo.get(&i) {
                        top.2 = best.max(d + 1);
                    } else if on_stack.contains(&i) || depth_now > 10_000 {
                        // A loop (or past the cap) counts as depth 0 there.
                        top.2 = best.max(1);
                    } else {
                        on_stack.insert(i);
                        stack.push((i, 0, 0));
                    }
                }
                None => {
                    stack.pop();
                    on_stack.remove(&id);
                    memo.insert(id, best);
                    if let Some(parent) = stack.last_mut() {
                        parent.2 = parent.2.max(best + 1);
                    }
                }
            }
        }
    }
    memo
}

/// Spawn position for a new node in the current view (`center`: canvas-space center).
/// Shifts by half width so the card lands centered, and offsets by seed to avoid overlap.
pub fn view_spawn_pos(center: [f32; 2], seed: usize) -> [f32; 2] {
    let k = seed as f32;
    let dx = (k * 37.0) % 160.0 - 80.0;
    let dy = (k * 53.0) % 120.0 - 60.0;
    [center[0] - 160.0 + dx, center[1] - 200.0 + dy]
}

/// Selects batch-run target ids only: enabled, not busy, and with a non-empty prompt.
pub fn runnable_ids(nodes: &[PromptNode], busy: &[usize]) -> Vec<usize> {
    nodes
        .iter()
        .filter(|n| n.enabled && !busy.contains(&n.id) && !n.lacks_prompt())
        .map(|n| n.id)
        .collect()
}

/// For run-selection: picks runnable ids in `wanted`, in canvas order.
/// Follows screen order rather than selection (HashSet) order for stable results.
pub fn runnable_subset(nodes: &[PromptNode], wanted: &[usize], busy: &[usize]) -> Vec<usize> {
    nodes
        .iter()
        .filter(|n| {
            wanted.contains(&n.id) && n.enabled && !busy.contains(&n.id) && !n.lacks_prompt()
        })
        .map(|n| n.id)
        .collect()
}

/// Builds context blocks from upstream outputs, oldest first: every ancestor, or only the
/// direct inputs with [`InputScope::Direct`].
/// Walks multi-inputs in depth-first post-order; cuts cycles and missing sources.
pub fn ancestor_context(node: &PromptNode, nodes: &[PromptNode]) -> Vec<ContextBlock> {
    let by_id = index_by_id(nodes);
    ancestor_context_in(node, &|id| by_id.get(&id).copied())
}

/// The nodes whose text `node` is sent, oldest first, as [`ancestor_context`] picks them.
/// `has_text`: whether a node will have text to send (the estimate counts the answers a run
/// is about to give, not only what is there now).
#[cfg(test)]
pub fn context_sources<'a>(
    node: &PromptNode,
    nodes: &'a [PromptNode],
    has_text: &dyn Fn(&PromptNode) -> bool,
) -> Vec<&'a PromptNode> {
    let by_id = index_by_id(nodes);
    context_sources_in(node, &|id| by_id.get(&id).copied(), has_text)
}

/// The nodes by id, found the way the caller has at hand (a map, a pass's positions).
pub type Lookup<'l, 'a> = dyn Fn(usize) -> Option<&'a PromptNode> + 'l;

/// [`ancestor_context`] with the nodes found through `by_id`.
pub fn ancestor_context_in(node: &PromptNode, by_id: &Lookup<'_, '_>) -> Vec<ContextBlock> {
    context_sources_in(node, by_id, &|n: &PromptNode| !n.output.trim().is_empty())
        .into_iter()
        .map(|src| ContextBlock::new(format!("chain:{}", src.title), src.output.clone()))
        .chain(
            node.note_docs()
                .map(|d| ContextBlock::new(format!("chain:{}", d.title), d.text)),
        )
        .collect()
}

/// [`context_sources`] with the nodes already indexed by id: the estimate asks it for every
/// node, and each walk scanned the canvas at every step (3.4 s at 5,000).
pub fn context_sources_in<'a>(
    node: &PromptNode,
    by_id: &Lookup<'_, 'a>,
    has_text: &dyn Fn(&PromptNode) -> bool,
) -> Vec<&'a PromptNode> {
    type Index<'l, 'a> = Lookup<'l, 'a>;
    if node.input_scope == InputScope::Direct {
        return node
            .inputs
            .iter()
            .filter(|id| **id != node.id)
            .filter_map(|id| by_id(*id))
            .filter(|src| node.delivers(src))
            .filter(|src| has_text(src))
            .collect();
    }
    fn visit<'a>(
        id: usize,
        by_id: &Index<'_, 'a>,
        seen: &mut std::collections::HashSet<usize>,
        out: &mut Vec<&'a PromptNode>,
    ) {
        if seen.contains(&id) || seen.len() > MAX_ANCESTOR_VISITS {
            return;
        }
        seen.insert(id);
        if let Some(src) = by_id(id) {
            expand(src, by_id, seen, out);
        }
    }
    // A node's own ancestors, then the node.
    fn expand<'a>(
        src: &'a PromptNode,
        by_id: &Index<'_, 'a>,
        seen: &mut std::collections::HashSet<usize>,
        out: &mut Vec<&'a PromptNode>,
    ) {
        for inp in &src.inputs {
            // Through an inactive branch link nothing flows, ancestors included.
            if by_id(*inp).is_some_and(|i| src.edge_active(i)) {
                visit(*inp, by_id, seen, out);
            }
        }
        out.push(src);
    }
    // The direct inputs are marked first and always kept: walked one by one under the visit
    // cap, a deep chain behind the first inputs used it up and the later inputs were
    // dropped without a word (an aggregator of 50 columns got 40).
    let direct: Vec<&PromptNode> = node
        .inputs
        .iter()
        .filter_map(|id| by_id(*id))
        .filter(|i| i.id != node.id && node.edge_active(i))
        .collect();
    let mut seen: std::collections::HashSet<usize> = std::collections::HashSet::from([node.id]);
    seen.extend(direct.iter().map(|d| d.id));
    let mut chain: Vec<&PromptNode> = Vec::new();
    for src in direct {
        expand(src, by_id, &mut seen, &mut chain);
    }
    let chain: Vec<&PromptNode> = chain
        .into_iter()
        .filter(|src| has_text(src))
        .filter(|src| {
            !node.drops_failed() || node.error_link(src.id) || !is_failed_output(&src.output)
        })
        .collect();
    // At most MAX_ANCESTORS blocks: the direct inputs always, then the nearest others
    // (a deep chain on one input must not push out another direct input).
    let keep: Vec<bool> = if chain.len() <= MAX_ANCESTORS {
        vec![true; chain.len()]
    } else {
        let direct = chain.iter().filter(|s| node.inputs.contains(&s.id)).count();
        let mut room = MAX_ANCESTORS.saturating_sub(direct);
        let mut keep = vec![false; chain.len()];
        for (i, src) in chain.iter().enumerate().rev() {
            if node.inputs.contains(&src.id) {
                keep[i] = true;
            } else if room > 0 {
                keep[i] = true;
                room -= 1;
            }
        }
        keep
    };
    // And at most ANCESTOR_CHARS of the earlier ones (the direct inputs always): 16 long
    // answers went to every node of a long chain, past a model's context.
    let mut keep = keep;
    let mut chars: usize = chain
        .iter()
        .zip(&keep)
        .filter(|(s, k)| **k && node.inputs.contains(&s.id))
        .map(|(s, _)| s.output.len())
        .sum();
    for (i, src) in chain.iter().enumerate().rev() {
        if keep[i] && !node.inputs.contains(&src.id) {
            if chars + src.output.len() > ANCESTOR_CHARS {
                keep[i] = false;
            } else {
                chars += src.output.len();
            }
        }
    }
    chain
        .into_iter()
        .zip(keep)
        .filter(|(_, k)| *k)
        .map(|(src, _)| src)
        .collect()
}

/// Checks whether adding `src` to `dst` inputs would create a cycle.
/// Follows all multi-inputs to block it early so chain runs never stall.
pub fn creates_cycle(nodes: &[PromptNode], dst: usize, src: usize) -> bool {
    if dst == src {
        return true;
    }
    let mut seen = vec![src];
    let mut stack = vec![src];
    while let Some(id) = stack.pop() {
        if id == dst {
            return true;
        }
        let Some(node) = nodes.iter().find(|n| n.id == id) else {
            continue;
        };
        for inp in &node.inputs {
            if !seen.contains(inp) {
                seen.push(*inp);
                stack.push(*inp);
            }
        }
    }
    false
}

/// Checks whether linking src→dst creates only a direct pair (2-cycle).
/// The reverse edge (dst→src) must exist, and src must be unreachable once it is removed.
/// Returns false when a longer cycle forms too.
pub fn is_mutual_only(nodes: &[PromptNode], dst: usize, src: usize) -> bool {
    if dst == src {
        return false;
    }
    let Some(s) = nodes.iter().find(|n| n.id == src) else {
        return false;
    };
    if !s.inputs.contains(&dst) {
        return false;
    }
    // Ignoring the reverse edge, reaching dst from src ancestors means a long cycle.
    let mut seen = vec![src];
    let mut stack: Vec<usize> = s.inputs.iter().filter(|i| **i != dst).copied().collect();
    while let Some(id) = stack.pop() {
        if id == dst {
            return false;
        }
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        if let Some(node) = nodes.iter().find(|n| n.id == id) {
            stack.extend(node.inputs.iter().copied());
        }
    }
    true
}

/// [`blocked_cycle`] for one source and every target: the source's ancestors walked once.
pub struct LinkFrom {
    pub src: usize,
    upstream: std::collections::HashSet<usize>,
    /// Direct inputs of the source a link back to would only make a two-way pair.
    mutual: std::collections::HashSet<usize>,
}

impl LinkFrom {
    pub fn new(nodes: &[PromptNode], src: usize) -> Self {
        let by_id = index_by_id(nodes);
        let mut upstream = std::collections::HashSet::new();
        let mut stack = vec![src];
        while let Some(id) = stack.pop() {
            if let Some(n) = by_id.get(&id) {
                for i in &n.inputs {
                    if upstream.insert(*i) {
                        stack.push(*i);
                    }
                }
            }
        }
        let mutual = by_id
            .get(&src)
            .map(|s| {
                s.inputs
                    .iter()
                    .copied()
                    .filter(|d| upstream.contains(d) && is_mutual_only(nodes, *d, src))
                    .collect()
            })
            .unwrap_or_default();
        Self {
            src,
            upstream,
            mutual,
        }
    }

    /// Whether a link from the source into `dst` is refused as a loop.
    pub fn blocked(&self, dst: usize) -> bool {
        dst == self.src || (self.upstream.contains(&dst) && !self.mutual.contains(&dst))
    }
}

/// Nodes by id (the first one of an id, as a scan finds it).
pub fn index_by_id(nodes: &[PromptNode]) -> HashMap<usize, &PromptNode> {
    let mut by_id = HashMap::with_capacity(nodes.len());
    for n in nodes {
        by_id.entry(n.id).or_insert(n);
    }
    by_id
}

/// Checks whether an src→dst link forms a cycle that must be blocked.
/// Allows direct (bidirectional) pairs; blocks self-links and long cycles.
pub fn blocked_cycle(nodes: &[PromptNode], dst: usize, src: usize) -> bool {
    creates_cycle(nodes, dst, src) && !is_mutual_only(nodes, dst, src)
}

/// Determines run order: topological sort with sources first. Cuts cycles and proceeds.
pub fn topo_order(nodes: &[PromptNode], targets: &[usize]) -> Vec<usize> {
    // Depth first by hand, inputs before the node: recursive, a chain of thousands went
    // one call deeper per link on the window's 1 MB stack, and the lists searched were
    // nodes² besides.
    let by_id = index_by_id(nodes);
    let wanted: std::collections::HashSet<usize> = targets.iter().copied().collect();
    let mut ordered = Vec::with_capacity(targets.len());
    let mut placed: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let mut visiting: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for &root in targets {
        if placed.contains(&root) || visiting.contains(&root) {
            continue;
        }
        visiting.insert(root);
        // (node, its next input to look at)
        let mut stack: Vec<(usize, usize)> = vec![(root, 0)];
        while let Some(top) = stack.last_mut() {
            let (id, k) = *top;
            match by_id.get(&id).and_then(|n| n.inputs.get(k)).copied() {
                Some(src) => {
                    top.1 += 1;
                    if wanted.contains(&src) && !placed.contains(&src) && visiting.insert(src) {
                        stack.push((src, 0));
                    }
                }
                None => {
                    stack.pop();
                    visiting.remove(&id);
                    placed.insert(id);
                    ordered.push(id);
                }
            }
        }
    }
    ordered
}

/// Results brought within the length an analysis reads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fitted {
    pub text: String,
    /// How many of how many results are in it.
    pub used: usize,
    pub total: usize,
    /// Characters of the results in it, and of all of them.
    pub sent: usize,
    pub whole: usize,
}

impl Fitted {
    /// Some of the results is not in it.
    pub fn cut(&self) -> bool {
        self.sent < self.whole
    }
}

/// The words of a failure without what is another each time (a request's id, an address, a
/// large number), to tell which are the same one.
fn failure_kind(text: &str) -> String {
    let own = |w: &str| w.len() > 3 && w.bytes().any(|b| b.is_ascii_digit());
    text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
        .filter(|w| !w.is_empty())
        .map(|w| if own(w) { "#" } else { w })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The results for an AI analysis within `budget` characters. When all fit, it is
/// `combined_results`. Otherwise the failed ones go first and every result gets the same room
/// (its start), what a short one leaves going to the longer ones: cutting the joined text at
/// the budget sent the first 40 of 500 and none of the failures after them, and an even share
/// sent 14,000 characters of a long result beside four short ones, with 45,000 to spare.
pub fn fitted_results<'n>(
    nodes: impl IntoIterator<Item = &'n PromptNode>,
    budget: usize,
) -> Fitted {
    const MIN_SHARE: usize = 300;
    /// Room for the names of the results left out.
    const NAMES: usize = 1_000;
    let mut with: Vec<(&PromptNode, &str, usize)> = nodes
        .into_iter()
        .map(|n| (n, n.output.trim()))
        .filter(|(_, text)| !text.is_empty())
        .map(|(n, text)| (n, text, text.chars().count()))
        .collect();
    with.sort_by_key(|(n, _, _)| n.id);
    let total = with.len();
    let mut whole: usize = with.iter().map(|(_, _, len)| len).sum();
    // "## " and a line break around the title, "…" after a cut text, two breaks between.
    let around = |n: &PromptNode| n.title.chars().count() + 7;
    let framed: usize = with.iter().map(|(n, _, _)| around(n)).sum();
    if framed + whole <= budget {
        let text = joined_results(with.iter().map(|(n, _, _)| *n));
        // Not with a screenful of blanks around a result, which is no more to read.
        if text.chars().count() <= budget {
            return Fitted {
                text,
                used: total,
                total,
                sent: whole,
                whole,
            };
        }
    }
    with.sort_by_key(|(n, _, _)| (!is_failed_output(&n.output), n.id));
    // One failure on many cards is read once, with the names of the others: 892 times "too
    // many requests" left room for 312 of 5,000 results (12-31).
    let mut first: HashMap<String, usize> = HashMap::new();
    let mut same: HashMap<usize, (usize, Vec<&str>)> = HashMap::new();
    with.retain(|(n, text, len)| {
        let failed = is_failed_output(&n.output);
        let of = failed.then(|| *first.entry(failure_kind(text)).or_insert(n.id));
        let Some(of) = of.filter(|of| *of != n.id) else {
            return true;
        };
        let its = same.entry(of).or_default();
        its.0 += len;
        its.1.push(n.title.as_str());
        false
    });
    let others: HashMap<usize, String> = same
        .iter()
        .map(|(id, (_, titles))| {
            let names = titles
                .iter()
                .take(20)
                .copied()
                .collect::<Vec<_>>()
                .join(", ");
            let (names, cut) = head(&names, 200);
            let more = if cut || titles.len() > 20 { "…" } else { "" };
            let n = titles.len();
            (
                *id,
                format!("\n(the same failure on {n} more: {names}{more})"),
            )
        })
        .collect();
    let around =
        |n: &PromptNode| around(n) + others.get(&n.id).map_or(0, |line| line.chars().count());
    // Those that get at least a beginning, in their order.
    let least = |n: &PromptNode, len: usize| around(n) + len.min(MIN_SHARE);
    let all: usize = with.iter().map(|(n, _, len)| least(n, *len)).sum();
    let room = if all <= budget {
        budget
    } else {
        budget.saturating_sub(NAMES)
    };
    let mut taken = 0;
    let (mut inside, mut left_out) = (Vec::new(), Vec::new());
    for r in with {
        let its = least(r.0, r.2);
        if taken + its <= room {
            taken += its;
            inside.push(r);
        } else {
            left_out.push(r.0.title.as_str());
        }
    }
    // The room each one has: a text shorter than its share leaves the rest to the others.
    let frames: usize = inside.iter().map(|(n, _, _)| around(n)).sum();
    let mut left = room.saturating_sub(frames);
    let mut lengths: Vec<usize> = inside.iter().map(|(_, _, len)| *len).collect();
    lengths.sort_unstable();
    let mut share = usize::MAX;
    for (i, len) in lengths.iter().enumerate() {
        let each = left / (lengths.len() - i);
        if *len > each {
            share = each;
            break;
        }
        left -= len;
    }
    let mut out = String::new();
    let mut sent = 0;
    let mut used = inside.len();
    for (n, text, len) in &inside {
        let (text, cut) = head(text, share);
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&format!("## {}\n{text}", n.title));
        if cut {
            out.push('…');
        }
        sent += share.min(*len);
        if let (Some(line), Some((chars, titles))) = (others.get(&n.id), same.get(&n.id)) {
            out.push_str(line);
            // Read with the first of them: no more of it to read.
            whole -= chars;
            used += titles.len();
        }
    }
    if !left_out.is_empty() {
        let names = left_out.iter().take(50).copied().collect::<Vec<_>>();
        let names = names.join(", ");
        let start = format!("\n\n(not included, {} more results: ", left_out.len());
        let (names, cut) = head(&names, NAMES.saturating_sub(start.chars().count() + 2));
        out.push_str(&format!("{start}{names}{})", if cut { "…" } else { "" }));
    }
    Fitted {
        text: out,
        used,
        total,
        sent,
        whole,
    }
}

/// Some of the results, short enough to be read at once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ResultPart {
    pub text: String,
    /// Results that begin in it, and those of them that failed.
    pub results: usize,
    pub failed: usize,
    /// Characters of the results' own text in it.
    pub chars: usize,
}

/// All the results in parts of at most `room` characters, the failed ones first: a result
/// stays whole where it fits, and one longer than a part goes on in the next. The same failure
/// on many cards is there once, with the names of the others.
pub fn result_parts<'n>(
    nodes: impl IntoIterator<Item = &'n PromptNode>,
    room: usize,
) -> Vec<ResultPart> {
    let mut with: Vec<(&PromptNode, &str)> = nodes
        .into_iter()
        .map(|n| (n, n.output.trim()))
        .filter(|(_, text)| !text.is_empty())
        .collect();
    with.sort_by_key(|(n, _)| (!is_failed_output(&n.output), n.id));
    let mut same: HashMap<String, (usize, Vec<&str>)> = HashMap::new();
    with.retain(|(n, text)| {
        if !is_failed_output(&n.output) {
            return true;
        }
        let its = same
            .entry(failure_kind(text))
            .or_insert_with(|| (n.id, Vec::new()));
        its.1.push(n.title.as_str());
        its.0 == n.id
    });
    let others: HashMap<usize, Vec<&str>> = same.into_values().collect();
    let mut parts: Vec<ResultPart> = Vec::new();
    let mut now = ResultPart::default();
    let mut used = 0;
    for (n, text) in with {
        let mut whole = format!("## {}\n{text}", n.title);
        let mut results = 1;
        let mut failed = 0;
        if let Some(titles) = others.get(&n.id) {
            (results, failed) = (titles.len(), titles.len());
            if titles.len() > 1 {
                let names = titles[1..].join(", ");
                let (names, cut) = head(&names, 400);
                let more = titles.len() - 1;
                let end = if cut { "…" } else { "" };
                whole.push_str(&format!(
                    "\n(the same failure on {more} more: {names}{end})"
                ));
            }
        }
        let long = whole.chars().count();
        if used > 0 && used + long + 2 > room {
            parts.push(std::mem::take(&mut now));
            used = 0;
        }
        now.results += results;
        now.failed += failed;
        let mut rest = whole.as_str();
        while !rest.is_empty() {
            let (piece, cut) = first_lines(rest, room - used.min(room / 2));
            if !now.text.is_empty() {
                now.text.push_str("\n\n");
            }
            now.text.push_str(piece);
            let chars = piece.chars().count();
            now.chars += chars;
            used += chars + 2;
            rest = rest[piece.len()..].trim_start_matches('\n');
            if cut {
                parts.push(std::mem::take(&mut now));
                now.text = format!("## {} (goes on)", n.title);
                used = now.text.chars().count() + 2;
            }
        }
    }
    if used > 0 {
        parts.push(now);
    }
    parts
}

/// The beginning of `text` of at most `max` characters, ended at a line break when there is
/// one in its second half, and whether anything is after it.
fn first_lines(text: &str, max: usize) -> (&str, bool) {
    let Some((end, _)) = text.char_indices().nth(max.max(1)) else {
        return (text, false);
    };
    let at = text[..end].rfind('\n').filter(|at| *at > end / 2);
    (&text[..at.unwrap_or(end)], true)
}

/// Combined results text: joins executed nodes' title+output in canvas order.
/// In node order (by id): the canvas list is also the drawing order, and a click on a card
/// moves it to the end, which reshuffled every "all results" text.
pub fn combined_results(nodes: &[PromptNode]) -> String {
    let mut ordered: Vec<&PromptNode> = nodes.iter().collect();
    ordered.sort_by_key(|n| n.id);
    joined_results(ordered.into_iter())
}

fn joined_results<'n>(ordered: impl Iterator<Item = &'n PromptNode>) -> String {
    let mut out = String::new();
    for node in ordered.filter(|n| !n.output.trim().is_empty()) {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&format!("## {}\n{}", node.title, node.output));
    }
    out
}

/// The first `max` characters of the `combined_results` of the nodes in `its`, "…" after
/// them when that cut anything. Only as much is copied.
pub fn combined_head(
    nodes: &[PromptNode],
    its: &std::collections::HashSet<usize>,
    max: usize,
) -> String {
    let mut ordered: Vec<&PromptNode> = nodes
        .iter()
        .filter(|n| its.contains(&n.id) && !n.output.trim().is_empty())
        .collect();
    ordered.sort_by_key(|n| n.id);
    let mut out = String::new();
    let mut left = max;
    for (i, node) in ordered.into_iter().enumerate() {
        let gap = if i > 0 { "\n\n" } else { "" };
        for part in [gap, "## ", &node.title, "\n", &node.output] {
            let (kept, cut) = head(part, left);
            out.push_str(kept);
            left -= kept.chars().count();
            if cut {
                out.push('…');
                return out;
            }
        }
    }
    out
}

/// `combined_results`, or a hint in the UI language when nothing has run yet.
pub fn combined_or_hint(nodes: &[PromptNode], lang: crate::i18n::Lang) -> String {
    let out = combined_results(nodes);
    if out.is_empty() {
        crate::i18n::t(lang, "아직 출력이 없습니다. 노드를 실행하세요.").to_string()
    } else {
        out
    }
}

/// The most of the combined text the results panel lays out. Streaming re-lays the whole box
/// out on every token; 1.2 MB of output cost about 15 ms a frame.
const COMBINED_PREVIEW_MAX: usize = 64 * 1024;

/// The most of one result a card or the panel's list lays out. A label copies, hashes and
/// lays out all of its text each frame; 30 results of 300 KB cost 4 ms a frame on the
/// canvas and 8 ms with the panel open (over a 144 Hz frame).
pub const PREVIEW_CHARS: usize = 4_000;

/// The first `max` characters of `text`, and whether that cut anything.
pub fn head(text: &str, max: usize) -> (&str, bool) {
    match text.char_indices().nth(max) {
        Some((at, _)) => (&text[..at], true),
        None => (text, false),
    }
}

/// The most of one text an output window lays out each frame. A label copies, hashes and
/// lays out all of its text every frame: megabytes of answers made the window crawl.
/// "Copy" still takes the whole text.
pub const WINDOW_CHARS: usize = 200_000;

/// Changes whenever any card's title or output does (cheap: lengths, buffer addresses and
/// last bytes, no full hash). Keys caches of text built from all the outputs.
pub fn outputs_signature(nodes: &[PromptNode]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for n in nodes {
        n.id.hash(&mut h);
        n.title.hash(&mut h);
        n.output.len().hash(&mut h);
        (n.output.as_ptr() as usize).hash(&mut h);
        n.output.as_bytes()[n.output.len().saturating_sub(32)..].hash(&mut h);
    }
    h.finish()
}

/// The last `max` characters of `text` (on a character boundary), and whether that cut
/// anything. Looks only at the end: a streaming answer grows every frame.
pub fn tail(text: &str, max: usize) -> (&str, bool) {
    if max == 0 {
        return ("", !text.is_empty());
    }
    match text.char_indices().rev().nth(max - 1) {
        Some((at, _)) if at > 0 => (&text[at..], true),
        _ => (text, false),
    }
}

/// `combined_or_hint` for the panel's small box: the end of the text when it is long.
/// Only the results at the end are joined: joining them all first cost the whole text
/// every frame.
pub fn combined_preview(nodes: &[PromptNode], lang: crate::i18n::Lang) -> String {
    let total: usize = nodes
        .iter()
        .filter(|n| !n.output.trim().is_empty())
        .map(|n| n.output.len() + n.title.len() + 5)
        .sum();
    if total <= COMBINED_PREVIEW_MAX {
        return combined_or_hint(nodes, lang);
    }
    let mut tail: Vec<&PromptNode> = Vec::new();
    let mut kept = 0;
    let mut ordered: Vec<&PromptNode> = nodes.iter().collect();
    ordered.sort_by_key(|n| n.id);
    for n in ordered
        .into_iter()
        .rev()
        .filter(|n| !n.output.trim().is_empty())
    {
        tail.push(n);
        kept += n.output.len() + n.title.len() + 5;
        if kept > COMBINED_PREVIEW_MAX {
            break;
        }
    }
    tail.reverse();
    // `combined_results`' own form, for the results at the end only.
    let out = tail
        .iter()
        .map(|n| {
            // A single long result: only its end can show.
            let mut cut = n.output.len().saturating_sub(COMBINED_PREVIEW_MAX);
            while !n.output.is_char_boundary(cut) {
                cut += 1;
            }
            format!("## {}\n{}", n.title, &n.output[cut..])
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let mut start = out.len().saturating_sub(COMBINED_PREVIEW_MAX);
    while !out.is_char_boundary(start) {
        start += 1;
    }
    // Cut inside an answer: say whose it is. It began mid-sentence with no title.
    let whose = if out[start..].starts_with("## ") {
        String::new()
    } else {
        let at = out[..start].rfind("## ").map_or(0, |h| h + 3);
        let title = out[at..].lines().next().unwrap_or("");
        format!("## {title} {}\n…", crate::i18n::t(lang, "(이어짐)"))
    };
    format!(
        "{}\n\n{whose}{}",
        crate::i18n::t(lang, "(앞부분 생략 — 전체는 새창으로 보거나 복사하세요)"),
        &out[start..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every result is in one part, whole where it fits, and the same failure once.
    #[test]
    fn all_the_results_are_in_the_parts() {
        let of = |id: usize, out: String| {
            let mut n = PromptNode::new(id, format!("t{id}"), String::new(), true, [0.0; 2]);
            n.output = out;
            n
        };
        let mut nodes: Vec<PromptNode> = (1..=50)
            .map(|id| of(id, format!("답{id} {}", "가".repeat(80))))
            .collect();
        nodes[40].output = "[오류] 요청이 너무 많습니다 (429)".into();
        nodes[41].output = "[오류] 요청이 너무 많습니다 (429)".into();
        nodes[42].output = String::new();
        nodes[9].output = (0..300).map(|i| format!("줄 {i}\n")).collect();
        let parts = result_parts(&nodes, 1_000);
        assert!(parts.iter().all(|p| p.text.chars().count() <= 1_000));
        assert_eq!(parts.iter().map(|p| p.results).sum::<usize>(), 49);
        assert_eq!((parts[0].failed, parts[0].results > 2), (2, true));
        assert!(
            parts[0].text.starts_with("## t41\n[오류]"),
            "{}",
            parts[0].text
        );
        assert!(parts[0].text.contains("(the same failure on 1 more: t42)"));
        let all: String = parts
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        for n in nodes.iter().filter(|n| !matches!(n.id, 10 | 42 | 43)) {
            assert!(all.contains(&n.output), "{}", n.id);
        }
        // The long one goes on where it was cut, at the end of a line.
        assert!(all.contains("## t10 (goes on)"));
        assert!((0..300).all(|i| all.contains(&format!("줄 {i}\n"))));
        assert!(result_parts(&[of(1, " ".into())], 1_000).is_empty());
        let one = of(1, "가".repeat(2_500));
        let parts = result_parts(&[one], 1_000);
        assert_eq!(
            parts
                .iter()
                .map(|p| p.text.matches('가').count())
                .sum::<usize>(),
            2_500
        );
        assert_eq!(parts.iter().map(|p| p.results).sum::<usize>(), 1);
    }

    #[test]
    fn a_folded_card_is_estimated_at_its_folded_height() {
        let mut node = PromptNode::new(1, "n".to_string(), "p".to_string(), true, [0.0, 0.0]);
        assert_eq!(node.estimated_size(), [320.0, 420.0]);
        node.size = Some([300.0, 500.0]);
        assert_eq!(node.estimated_size(), [300.0, 500.0]);
        node.title_only = true;
        assert_eq!(node.estimated_size(), [300.0, FOLDED_CARD_H]);
        node.size = Some([300.0, 40.0]);
        assert_eq!(node.estimated_size(), [300.0, 40.0], "measured wins");
    }

    /// All results go in node order, whatever the drawing order (a click moves a card to
    /// the end of the list).
    #[test]
    fn results_follow_node_order_not_drawing_order() {
        let mut a = PromptNode::new(1, "첫째".to_string(), "p".to_string(), true, [0.0, 0.0]);
        a.output = "하나".to_string();
        let mut b = PromptNode::new(2, "둘째".to_string(), "p".to_string(), true, [0.0, 0.0]);
        b.output = "둘".to_string();
        let drawn = vec![b, a];
        assert_eq!(combined_results(&drawn), "## 첫째\n하나\n\n## 둘째\n둘");
    }

    /// Built from the last results only, the preview still ends like the whole text and
    /// says the start is left out; a card shows the head of its result.
    #[test]
    fn the_preview_joins_only_the_last_results() {
        use crate::i18n::Lang;
        let nodes: Vec<PromptNode> = (0..40)
            .map(|i| {
                let mut n = PromptNode::new(i, format!("n{i}"), "p".to_string(), true, [0.0, 0.0]);
                n.output = format!("{i}번 결과 ").repeat(800);
                n
            })
            .collect();
        let full = combined_results(&nodes);
        let shown = combined_preview(&nodes, Lang::Ko);
        assert!(shown.starts_with("(앞부분 생략"), "{}", &shown[..40]);
        let end: String = full.chars().rev().take(20_000).collect();
        let got: String = shown.chars().rev().take(20_000).collect();
        assert_eq!(end, got);
        assert!(shown.len() < COMBINED_PREVIEW_MAX + 200);
        let (h, cut) = head("가나다라", 2);
        assert_eq!((h, cut), ("가나", true));
        assert_eq!(head("가나", 2), ("가나", false));
    }

    #[test]
    fn long_combined_text_keeps_its_end_in_the_preview() {
        use crate::i18n::Lang;
        let mut node = PromptNode::new(1, "n".to_string(), "p".to_string(), true, [0.0, 0.0]);
        node.output = "짧은 글".to_string();
        let nodes = vec![node];
        assert_eq!(combined_preview(&nodes, Lang::Ko), combined_results(&nodes));

        let mut nodes = nodes;
        // Multi-byte text, so a byte cut could land inside a character.
        nodes[0].output = format!("처음{}끝", "가".repeat(COMBINED_PREVIEW_MAX));
        let shown = combined_preview(&nodes, Lang::Ko);
        assert!(shown.ends_with('끝'));
        assert!(!shown.contains("처음"));
        assert!(shown.starts_with("(앞부분 생략"), "{}", &shown[..40]);
        assert!(shown.len() < COMBINED_PREVIEW_MAX + 200);
        // Cut inside the answer, it is named.
        let second = shown.lines().nth(2).unwrap_or("");
        assert!(second.starts_with("## n (이어짐)"), "{second}");
    }

    fn node(id: usize, enabled: bool, prompt: &str) -> PromptNode {
        PromptNode::new(
            id,
            format!("n{id}"),
            prompt.to_string(),
            enabled,
            [0.0, 0.0],
        )
    }

    #[test]
    fn zoom_scaled_snap_keeps_small_lowzoom_offset() {
        // Half-zoom scene: node 1 dragged 6px to overlap its neighbor by 6px.
        // Larger than the 10.0*0.5=5px threshold, so it must not snap back.
        let others = [[552.0, 100.0, 724.0, 300.0]];
        let got = magnetic_snap([386.0, 100.0], [172.0, 200.0], &others, 10.0 * 0.5);
        assert_eq!(got, [386.0, 100.0]);
        // With the old fixed 10px threshold, the 6px gap would snap back to 380 and look jumpy.
        let old = magnetic_snap([386.0, 100.0], [172.0, 200.0], &others, 10.0);
        assert_eq!(old, [380.0, 100.0]);
    }

    #[test]
    fn all_modes_have_labels_and_presets() {
        // Every selectable mode but system output (which only a person places) has a blueprint
        // key, and Unknown is never selectable.
        for m in NodeMode::ALL
            .into_iter()
            .filter(|m| *m != NodeMode::SystemWrite)
        {
            assert!(
                crate::blueprint::mode_key(m).is_some(),
                "{m:?} has no blueprint key"
            );
        }
        assert!(!NodeMode::ALL.contains(&NodeMode::Unknown));
        // Web modes: search/crawl are tools (no preset); search + answer instructs the model.
        assert!(NodeMode::WebSearch.system_preset().is_none());
        assert!(NodeMode::WebCrawl.system_preset().is_none());
        assert!(NodeMode::WebAnswer.system_preset().is_some());
        let web: NodeMode = serde_json::from_str("\"webcrawl\"").unwrap();
        assert_eq!(web, NodeMode::WebCrawl);
        for m in NodeMode::ALL {
            assert!(!m.label().is_empty());
        }
        // Text presets carry an instruction; run modes carry none.
        assert!(NodeMode::Summarize.system_preset().is_some());
        assert!(NodeMode::Eli5.system_preset().is_some());
        assert!(NodeMode::Normal.system_preset().is_none());
        assert!(NodeMode::Agent.system_preset().is_none());
        assert!(NodeMode::Image.system_preset().is_none());
        assert!(NodeMode::Audio.system_preset().is_none());
        assert!(NodeMode::Python.system_preset().is_none());
        assert_eq!(NodeMode::Python.label(), "파이썬");
        // Old saves (lowercase) still load as-is.
        let old: NodeMode = serde_json::from_str("\"agent\"").unwrap();
        assert_eq!(old, NodeMode::Agent);
        let img: NodeMode = serde_json::from_str("\"image\"").unwrap();
        assert_eq!(img, NodeMode::Image);
    }

    /// I3: a preset goes to the model in Korean on a Korean screen and in English on every
    /// other, naming the language to answer in (a translation has its target, polishing
    /// keeps the text's language). Every preset went in Korean whatever the screen.
    #[test]
    fn presets_follow_the_screen_language() {
        use crate::i18n::Lang;
        let with_preset: Vec<NodeMode> = NodeMode::ALL
            .into_iter()
            .filter(|m| m.system_preset().is_some())
            .collect();
        assert!(with_preset.len() >= 20, "{with_preset:?}");
        for mode in &with_preset {
            assert_eq!(
                mode.system_preset_in(Lang::Ko).as_deref(),
                mode.system_preset()
            );
            let own_target = matches!(
                mode,
                NodeMode::TranslateEn | NodeMode::TranslateKo | NodeMode::Polish
            );
            for lang in Lang::ALL.into_iter().filter(|l| *l != Lang::Ko) {
                let p = mode.system_preset_in(lang).unwrap();
                assert!(
                    !p.chars().any(|c| ('가'..='힣').contains(&c)),
                    "{mode:?} {lang:?}: {p}"
                );
                let answer_in = format!(" Answer in {}.", lang.english_name());
                assert_eq!(
                    p.ends_with(&answer_in),
                    !own_target,
                    "{mode:?} {lang:?}: {p}"
                );
            }
        }
        assert!(NodeMode::Normal.system_preset_in(Lang::En).is_none());
        assert!(!NodeMode::WebAnswer.system_preset().unwrap().contains("  "));
    }

    #[test]
    fn multi_inputs_add_remove() {
        let mut n = node(1, true, "p");
        assert!(n.add_input(2));
        assert!(n.add_input(3));
        assert!(!n.add_input(2));
        assert!(!n.add_input(1));
        assert_eq!(n.inputs, vec![2, 3]);
        assert!(n.remove_input(2));
        assert!(!n.remove_input(2));
        assert_eq!(n.inputs, vec![3]);
    }

    #[test]
    fn effective_model_prefers_node_then_global() {
        let mut n = node(1, true, "p");
        assert_eq!(n.effective_model("g"), "g");
        n.model = Some("   ".to_string());
        assert_eq!(n.effective_model("g"), "g");
        n.model = Some("muse-spark-1.3".to_string());
        assert_eq!(n.effective_model("g"), "muse-spark-1.3");
    }

    #[test]
    fn runnable_skips_off_busy_and_empty() {
        let nodes = vec![
            node(1, true, "실행"),
            node(2, false, "꺼짐"),
            node(3, true, "   "),
            node(4, true, "바쁨"),
        ];
        assert_eq!(runnable_ids(&nodes, &[4]), vec![1]);
    }

    /// 12-31: one failure on many cards is read once, and the good results have the room.
    #[test]
    fn the_same_failure_is_read_once() {
        let mut nodes: Vec<PromptNode> = (1..=1_000).map(|i| node(i, true, "p")).collect();
        for n in &mut nodes {
            n.title = format!("카드 {}", n.id);
            n.output = match n.id {
                1..=600 => format!(
                    "[오류] 서버 오류 429: too many requests (request_id req_{:08}) 자세한 설명이 여기에 있습니다",
                    n.id * 7_919
                ),
                601 => "[오류] 서버 오류 404: too many requests (request_id req_1) 자세한 설명이 여기에 있습니다".into(),
                _ => format!("{}의 답", n.id),
            };
        }
        let fit = fitted_results(&nodes, 12_000);
        assert!(fit.text.chars().count() <= 12_000);
        assert_eq!(fit.text.matches("429").count(), 1);
        assert_eq!(
            fit.text.matches("404").count(),
            1,
            "another failure is told apart"
        );
        assert!(
            fit.text
                .contains("(the same failure on 599 more: 카드 2, 카드 3,"),
            "{}",
            head(&fit.text, 400).0
        );
        assert!(fit.text.contains("## 카드 1000\n1000의 답"));
        assert_eq!((fit.used, fit.total, fit.cut()), (1_000, 1_000, false));
        // Good answers that are alike are each a result.
        for n in &mut nodes {
            n.output = "같은 답".into();
        }
        assert!(
            !fitted_results(&nodes, 12_000)
                .text
                .contains("the same failure")
        );
    }

    #[test]
    fn runnable_subset_keeps_canvas_order_and_filters() {
        let nodes = vec![
            node(1, true, "a"),
            node(2, false, "b"),
            node(3, true, "   "),
            node(4, true, "d"),
            node(5, true, "e"),
        ];
        // Shuffled selection order still yields canvas order. Excludes OFF, empty-prompt, and busy nodes.
        assert_eq!(runnable_subset(&nodes, &[5, 4, 3, 2, 1], &[4]), vec![1, 5]);
        assert!(runnable_subset(&nodes, &[], &[]).is_empty());
        assert!(runnable_subset(&nodes, &[99], &[]).is_empty());
    }

    #[test]
    fn clear_inputs_reports_change() {
        let mut n = node(1, true, "p");
        assert!(!n.clear_inputs());
        n.add_input(2);
        n.add_input(3);
        assert!(n.clear_inputs());
        assert!(n.inputs.is_empty());
        assert!(!n.clear_inputs());
    }

    #[test]
    fn clone_resets_output_and_count_but_keeps_prompt() {
        let mut src = node(1, true, "원본");
        src.output = "이전 출력".to_string();
        src.run_count = 5;
        let copy = src.cloned_with_id(2, [10.0, 20.0]);
        assert_eq!(copy.id, 2);
        assert_eq!(copy.prompt, "원본");
        assert!(copy.output.is_empty());
        assert_eq!(copy.run_count, 0);
        assert_eq!(copy.pos, [10.0, 20.0]);
    }

    #[test]
    fn tiles_do_not_overlap_and_grow_downward() {
        let tiles = tile_positions(7, [24.0, 24.0]);
        assert_eq!(tiles.len(), 7);
        let mut seen = std::collections::HashSet::new();
        for [x, y] in &tiles {
            let key = (*x as i32, *y as i32);
            assert!(seen.insert(key), "겹치는 타일 좌표");
        }
        // The 4th tile (second row) sits below the first row.
        assert!(tiles[3][1] > tiles[0][1]);
        assert!(tiles[3][0] == tiles[0][0]);
    }

    /// Deterministic PRNG (no external crates). For stress tests.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x.max(1);
            self.0
        }

        fn below(&mut self, n: usize) -> usize {
            (self.next() % (n as u64).max(1)) as usize
        }
    }

    fn random_nodes(rng: &mut Rng, n: usize) -> Vec<PromptNode> {
        let mut nodes = Vec::with_capacity(n);
        for id in 1..=n {
            let mut node = PromptNode::new(
                id,
                format!("n{id}"),
                if rng.below(4) == 0 {
                    String::new()
                } else {
                    format!("prompt {id}")
                },
                rng.below(3) != 0,
                [0.0, 0.0],
            );
            if rng.below(2) == 0 {
                node.output = format!("out-{id}");
            }
            // Random multi-input links, including self-references and cycles
            if n > 0 {
                for _ in 0..rng.below(3) {
                    node.add_input(rng.below(n) + 1);
                }
            }
            nodes.push(node);
        }
        nodes
    }

    /// QC 10,000 runs: pure functions must never break on random graphs.
    #[test]
    fn qc_ten_thousand_random_graphs() {
        let mut rng = Rng(0x1234_5678_9ABC_DEF1);
        for _ in 0..10_000 {
            let n = rng.below(6) + 1;
            let nodes = random_nodes(&mut rng, n);
            let busy: Vec<usize> = (1..=n).filter(|_| rng.below(5) == 0).collect();
            let runnable = runnable_ids(&nodes, &busy);
            // Run targets are enabled, have a prompt, and are not busy.
            for id in &runnable {
                let node = nodes.iter().find(|x| x.id == *id).unwrap();
                assert!(node.enabled && !node.prompt.trim().is_empty());
                assert!(!busy.contains(id));
            }
            // Topo order is a permutation of the targets (terminates even with cycles).
            let order = topo_order(&nodes, &runnable);
            let mut a = order.clone();
            let mut b = runnable.clone();
            a.sort_unstable();
            b.sort_unstable();
            assert_eq!(a, b);
            // Ancestor search always terminates, and the combined result is non-empty.
            for node in &nodes {
                let _ = ancestor_context(node, &nodes);
            }
            let text = combined_or_hint(&nodes, crate::i18n::Lang::Ko);
            assert!(!text.is_empty());
            // Tile coordinates never overlap each other.
            let tiles = tile_positions(n, [24.0, 24.0]);
            let mut seen = std::collections::HashSet::new();
            for [x, y] in &tiles {
                assert!(seen.insert((*x as i32, *y as i32)));
            }
            // serde round-trip
            let idx = rng.below(n);
            let json = serde_json::to_string(&nodes[idx]).unwrap();
            let back: PromptNode = serde_json::from_str(&json).unwrap();
            assert_eq!(back.id, nodes[idx].id);
            assert_eq!(back.title, nodes[idx].title);
            assert_eq!(back.inputs, nodes[idx].inputs);
        }
    }

    /// QA 1,000 runs: drives batch scenarios to completion with no deadlock or omission.
    #[test]
    fn qa_one_thousand_batch_scenarios() {
        let mut rng = Rng(0x0BAD_F00D_CAFE_1234);
        for _ in 0..1_000 {
            let n = rng.below(5) + 1;
            let nodes = random_nodes(&mut rng, n);
            let targets = runnable_ids(&nodes, &[]);
            let ordered = topo_order(&nodes, &targets);
            // Cascade simulation: from ready nodes through completion
            let mut done: Vec<usize> = Vec::new();
            let mut guard = 0usize;
            loop {
                let mut progressed = false;
                for id in &ordered {
                    if done.contains(id) {
                        continue;
                    }
                    let node = nodes.iter().find(|x| x.id == *id).unwrap();
                    let ready = node
                        .inputs
                        .iter()
                        .all(|src| !targets.contains(src) || done.contains(src));
                    if ready {
                        done.push(*id);
                        progressed = true;
                    }
                }
                guard += 1;
                if !progressed || guard > 10_000 {
                    break;
                }
            }
            assert!(guard <= 10_000, "cascade stalled");
            // Only cycle-stuck nodes remain; everything else finishes.
            for id in &ordered {
                if !done.contains(id) {
                    let node = nodes.iter().find(|x| x.id == *id).unwrap();
                    assert!(!node.inputs.is_empty(), "unfinished node without input");
                }
            }
        }
    }

    #[test]
    fn magnetic_snap_aligns_to_neighbor_edges() {
        let others = [[500.0, 100.0, 800.0, 500.0]];
        // Snaps when the left edge is 6px off the neighbor's left side.
        let p = magnetic_snap([506.0, 200.0], [300.0, 400.0], &others, 10.0);
        assert_eq!(p[0], 500.0);
        assert_eq!(p[1], 200.0);
        // Aligns the right edge to the neighbor's right side: ox = 800 - 300.
        let p = magnetic_snap([495.0, 200.0], [300.0, 400.0], &others, 10.0);
        assert_eq!(p[0], 500.0);
        // Leaves the position alone outside the threshold.
        let p = magnetic_snap([100.0, 200.0], [300.0, 400.0], &others, 10.0);
        assert_eq!(p, [100.0, 200.0]);
        // Each candidate from where the card is: 9 away wins over 12, which is past the threshold.
        let chain = [[9.0, 1000.0, 50.0, 1100.0], [12.0, 2000.0, 60.0, 2100.0]];
        let p = magnetic_snap([0.0, 0.0], [100.0, 50.0], &chain, 10.0);
        assert_eq!(p, [9.0, 0.0]);
    }

    #[test]
    fn declump_pushes_overlap_out_on_min_axis() {
        // Neighbor overlapping by 100px: pushed right to x=300+margin 16.
        let rects = vec![
            (1, [0.0, 0.0, 300.0, 400.0]),
            (2, [200.0, 0.0, 500.0, 400.0]),
        ];
        let moves = declump(&rects, &[1], &[], 16.0);
        assert_eq!(moves, vec![(2, [316.0, 0.0])]);
    }

    #[test]
    fn declump_leaves_fixed_and_clear_alone() {
        let rects = vec![
            (1, [0.0, 0.0, 300.0, 400.0]),
            (2, [500.0, 0.0, 800.0, 400.0]),
        ];
        assert!(declump(&rects, &[1], &[], 16.0).is_empty());
    }

    #[test]
    fn declump_clears_fixed_only_and_keeps_prepile() {
        let rects = vec![
            (1, [0.0, 0.0, 300.0, 400.0]),
            (2, [0.0, 0.0, 300.0, 400.0]),
            (3, [0.0, 0.0, 300.0, 400.0]),
        ];
        // Leaves piles that already overlapped before the gesture untouched.
        assert!(declump(&rects, &[1], &[2, 3], 16.0).is_empty());
        // Pushes only newly overlapped cards off the fixed one (mutual overlap allowed).
        let moves = declump(&rects, &[1], &[], 16.0);
        assert_eq!(moves.len(), 2);
        for (id, pos) in &moves {
            let r = [pos[0], pos[1], pos[0] + 300.0, pos[1] + 400.0];
            assert!(
                !rects_overlap(r, rects[0].1, 16.0),
                "node {id} must clear fixed: {r:?}"
            );
        }
    }

    #[test]
    fn free_spot_returns_want_when_clear_steps_out_when_taken() {
        let taken = [[0.0, 0.0, 300.0, 400.0]];
        assert_eq!(
            find_free_spot([500.0, 0.0], [300.0, 400.0], &taken, 16.0),
            [500.0, 0.0]
        );
        // When `want` is blocked, searches from the top of the first ring: y=-40.
        let p = find_free_spot([0.0, 0.0], [300.0, 400.0], &taken, 16.0);
        assert!(!rects_overlap(
            [p[0], p[1], p[0] + 300.0, p[1] + 400.0],
            taken[0],
            16.0
        ));
    }

    #[test]
    fn view_spawn_stays_near_center_and_varies_by_seed() {
        // Spawns near the screen center, offset per seed.
        let a = view_spawn_pos([1000.0, 800.0], 1);
        let b = view_spawn_pos([1000.0, 800.0], 2);
        for p in [a, b] {
            assert!((p[0] - (1000.0 - 160.0)).abs() <= 80.0);
            assert!((p[1] - (800.0 - 200.0)).abs() <= 60.0);
        }
        assert_ne!(a, b);
        assert_eq!(view_spawn_pos([0.0, 0.0], 0), [-240.0, -260.0]);
    }

    #[test]
    fn clamp_panel_x_keeps_grip_visible() {
        let central = Some([100.0, 100.0, 900.0, 700.0]);
        // Under the left panel, stops with only the 60px grip visible. Y untouched.
        assert_eq!(
            clamp_panel_x([-500.0, 50.0], 300.0, central, [0.0, 0.0], 1.0),
            [-140.0, 50.0]
        );
        // Inside stays as-is (even when Y is off-screen).
        assert_eq!(
            clamp_panel_x([200.0, -9999.0], 300.0, central, [0.0, 0.0], 1.0),
            [200.0, -9999.0]
        );
        // Stays as-is at the right boundary while the grip remains visible.
        assert_eq!(
            clamp_panel_x([800.0, 600.0], 300.0, central, [0.0, 0.0], 1.0),
            [800.0, 600.0]
        );
        // Leaves the position alone when rect info is missing.
        assert_eq!(
            clamp_panel_x([-500.0, 1.0], 300.0, None, [0.0, 0.0], 1.0),
            [-500.0, 1.0]
        );
        // The 60px grip rule holds even when the card is wider than the window.
        assert_eq!(
            clamp_panel_x([-2000.0, 5.0], 1200.0, central, [0.0, 0.0], 1.0),
            [-1040.0, 5.0]
        );
    }

    #[test]
    fn step_clamps_block_exit_but_never_force_entry() {
        let board = [2400.0, 1400.0];
        // Inside: blocks only exits.
        assert_eq!(
            clamp_board_step([100.0, 100.0], [-50.0, 100.0], [300.0, 300.0], Some(board)),
            [0.0, 100.0]
        );
        // Outside: never pulls inward.
        assert_eq!(
            clamp_board_step(
                [5000.0, 3000.0],
                [5030.0, 3000.0],
                [300.0, 300.0],
                Some(board)
            ),
            [5030.0, 3000.0]
        );
        // Does not block outside cards from entering either.
        assert_eq!(
            clamp_board_step(
                [5000.0, 100.0],
                [2000.0, 100.0],
                [300.0, 300.0],
                Some(board)
            ),
            [2000.0, 100.0]
        );
        let central = Some([100.0, 100.0, 900.0, 700.0]);
        // Same for panels: a wall inside, free outside.
        assert_eq!(
            clamp_panel_x_step([200.0, 0.0], [-500.0, 0.0], 300.0, central, [0.0, 0.0], 1.0),
            [-140.0, 0.0]
        );
        assert_eq!(
            clamp_panel_x_step(
                [-500.0, 0.0],
                [-470.0, 0.0],
                300.0,
                central,
                [0.0, 0.0],
                1.0
            ),
            [-470.0, 0.0]
        );
    }

    #[test]
    fn clamp_board_keeps_nodes_on_board() {
        let board = [2400.0, 1600.0];
        // Leaves inside positions alone.
        assert_eq!(
            clamp_board([100.0, 100.0], [300.0, 400.0], board),
            [100.0, 100.0]
        );
        // Pulls left/top overflow back to 0.
        assert_eq!(
            clamp_board([-50.0, -30.0], [300.0, 400.0], board),
            [0.0, 0.0]
        );
        // Pulls right/bottom overflow in so the card fits.
        assert_eq!(
            clamp_board([2300.0, 1500.0], [300.0, 400.0], board),
            [2100.0, 1200.0]
        );
        // For cards larger than the board, leaves only the grab area.
        assert_eq!(
            clamp_board([-5000.0, -5000.0], [3000.0, 2000.0], board),
            [-600.0, -400.0]
        );
    }

    #[test]
    fn tiles_start_at_given_origin() {
        let tiles = tile_positions(4, [500.0, 300.0]);
        assert_eq!(tiles[0], [500.0, 300.0]);
        assert_eq!(tiles[1], [830.0, 300.0]);
        assert_eq!(tiles[3], [500.0, 300.0 + TILE_H]);
    }

    #[test]
    fn tail_keeps_the_last_characters() {
        assert_eq!(tail("abcdef", 3), ("def", true));
        assert_eq!(tail("가나다라", 2), ("다라", true));
        assert_eq!(tail("abc", 3), ("abc", false));
        assert_eq!(tail("abc", 10), ("abc", false));
        assert_eq!(tail("", 3), ("", false));
        assert_eq!(tail("abc", 0), ("", true));
    }

    /// Cards that grew (an answer, a resize) widen their column and deepen their row;
    /// fresh ones keep the grid cell.
    #[test]
    fn sized_tiles_make_room_for_grown_cards() {
        let fresh = [TILE_W - 8.0, TILE_H - 20.0];
        let sizes = [fresh, [600.0, 300.0], fresh, fresh, fresh, [300.0, 900.0]];
        let at = tile_positions_sized(&sizes, [0.0, 0.0], 3);
        assert_eq!(at[0], [0.0, 0.0]);
        assert_eq!(at[1], [TILE_W, 0.0]);
        assert_eq!(at[2], [TILE_W + 608.0, 0.0], "past the wide card and a gap");
        assert_eq!(at[3], [0.0, TILE_H]);
        assert_eq!(at[5], [TILE_W + 608.0, TILE_H]);
        // The tall card deepens its row for the cards below it.
        let below = tile_positions_sized(&[fresh, fresh, [300.0, 900.0], fresh], [0.0, 0.0], 3);
        assert_eq!(below[3], [0.0, 916.0]);
        let all_fresh = tile_positions_sized(&[fresh; 4], [500.0, 300.0], 3);
        assert_eq!(all_fresh, tile_positions(4, [500.0, 300.0]));
        assert!(tile_positions_sized(&[], [0.0, 0.0], 3).is_empty());
    }

    #[test]
    fn undo_keeps_fresh_outputs() {
        // Restores structure while preserving run artifacts.
        let mut live = PromptNode::new(1, "a".to_string(), "p".to_string(), true, [10.0, 10.0]);
        live.output = "새 출력".to_string();
        live.prev_output = Some("옛 출력".to_string());
        live.run_count = 3;
        live.last_secs = Some(1.5);
        live.last_done = Some(99);
        let current = vec![live];
        let mut restored = vec![PromptNode::new(
            1,
            "a".to_string(),
            "p".to_string(),
            true,
            [500.0, 500.0],
        )];
        let mut current = current;
        current[0].branch_taken = Some("yes".to_string());
        current[0].last_cost = Some(0.25);
        restore_results(&current, &mut restored);
        // The run's branch and cost go with its output.
        assert_eq!(restored[0].branch_taken.as_deref(), Some("yes"));
        assert_eq!(restored[0].last_cost, Some(0.25));
        assert_eq!(restored[0].output, "새 출력");
        assert_eq!(restored[0].prev_output.as_deref(), Some("옛 출력"));
        assert_eq!(restored[0].run_count, 3);
        // Keeps the restored value for structure (position).
        assert_eq!(restored[0].pos, [500.0, 500.0]);
    }

    #[test]
    fn click_completes_link_on_input_port() {
        // Clicking the output port then the input port completes the link.
        let mut a = PromptNode::new(1, "a".into(), "p".into(), true, [0.0, 0.0]);
        let mut b = PromptNode::new(2, "b".into(), "p".into(), true, [400.0, 0.0]);
        a.last_rect = Some([0.0, 0.0, 300.0, 200.0]);
        b.last_rect = Some([400.0, 0.0, 700.0, 200.0]);
        let nodes = vec![a, b];
        // Input port center of b: [390, 100].
        assert_eq!(input_port_target(&nodes, 1, [390.0, 100.0]), Some(2));
        // Excludes itself.
        assert_eq!(input_port_target(&nodes, 2, [390.0, 100.0]), None);
        // Far-away points match nothing.
        assert_eq!(input_port_target(&nodes, 1, [0.0, 600.0]), None);
        // Within overlapping radii, distance wins over order.
        let mut c = PromptNode::new(3, "c".into(), "p".into(), true, [400.0, 16.0]);
        c.last_rect = Some([400.0, 16.0, 700.0, 216.0]);
        let nodes3 = vec![nodes[0].clone(), nodes[1].clone(), c];
        // 10 to b port [390,100], 6 to c port [390,116] → c.
        assert_eq!(input_port_target(&nodes3, 1, [390.0, 110.0]), Some(3));
    }

    /// A port under a card drawn above its own is not a target: the drop is on that card.
    #[test]
    fn a_port_under_a_card_above_is_no_target() {
        let mut a = PromptNode::new(1, "a".into(), "p".into(), true, [0.0, 0.0]);
        a.last_rect = Some([0.0, 0.0, 300.0, 200.0]);
        let mut b = PromptNode::new(2, "b".into(), "p".into(), true, [400.0, 0.0]);
        b.last_rect = Some([400.0, 0.0, 700.0, 200.0]);
        // c lies over b's input port ([390, 100]) and is drawn after b.
        let mut c = PromptNode::new(3, "c".into(), "p".into(), true, [200.0, 50.0]);
        c.last_rect = Some([200.0, 50.0, 395.0, 300.0]);
        let covered = vec![a.clone(), b.clone(), c.clone()];
        assert!(port_hidden(&covered, 1, [390.0, 100.0]));
        assert_eq!(input_port_target(&covered, 1, [390.0, 100.0]), None);
        // Drawn under b instead, c does not hide the port.
        let under = vec![a, c, b];
        assert!(!port_hidden(&under, 2, [390.0, 100.0]));
        assert_eq!(input_port_target(&under, 1, [390.0, 100.0]), Some(2));
    }

    #[test]
    fn link_key_chains_selection_in_id_order() {
        assert_eq!(chain_pairs(vec![3, 1, 2]), vec![(1, 2), (2, 3)]);
        assert_eq!(chain_pairs(vec![5]), vec![]);
        assert_eq!(chain_pairs(vec![]), vec![]);
    }

    #[test]
    fn run_count_saturates_at_max() {
        let mut n = node(1, true, "x");
        n.run_count = u32::MAX;
        n.record_run();
        assert_eq!(n.run_count, u32::MAX);
    }

    fn chained() -> Vec<PromptNode> {
        let mut a = node(1, true, "pA");
        a.title = "A".to_string();
        a.output = "out-A".to_string();
        let mut b = node(2, true, "pB");
        b.title = "B".to_string();
        b.output = "out-B".to_string();
        b.add_input(1);
        let mut c = node(3, true, "pC");
        c.title = "C".to_string();
        c.add_input(2);
        vec![a, b, c]
    }

    #[test]
    fn ancestors_come_oldest_first() {
        let nodes = chained();
        let ctx = ancestor_context(&nodes[2], &nodes);
        assert_eq!(ctx.len(), 2);
        assert!(ctx[0].source.contains('A'));
        assert_eq!(ctx[0].text, "out-A");
        assert!(ctx[1].source.contains('B'));
    }

    /// Direct scope: only the linked node, not the one before it.
    #[test]
    fn direct_scope_takes_only_linked_outputs() {
        let mut nodes = chained();
        nodes[2].input_scope = InputScope::Direct;
        let ctx = ancestor_context(&nodes[2], &nodes);
        assert_eq!(ctx.len(), 1);
        assert_eq!(ctx[0].text, "out-B");
        nodes[1].output.clear();
        assert!(ancestor_context(&nodes[2], &nodes).is_empty());
    }

    #[test]
    fn ancestors_skip_empty_and_missing() {
        let mut nodes = chained();
        nodes[0].output.clear();
        nodes[2].inputs = vec![99];
        let ctx = ancestor_context(&nodes[2], &nodes);
        assert!(ctx.is_empty());
    }

    #[test]
    fn ancestors_survive_cycles_and_self_loops() {
        let mut nodes = chained();
        nodes[0].add_input(3); // A→C→B→A cycle
        let ctx = ancestor_context(&nodes[2], &nodes);
        assert!(ctx.len() <= 3);
        let mut solo = node(7, true, "S");
        solo.inputs = vec![7];
        let pool = vec![solo.clone()];
        assert!(ancestor_context(&solo, &pool).is_empty());
    }

    /// A deep chain on one input must not push another direct input out of the 16.
    #[test]
    fn ancestor_cap_keeps_every_direct_input() {
        let mut nodes: Vec<PromptNode> = (1..=20)
            .map(|i| {
                let mut n = node(i, true, "p");
                n.output = format!("out-{i}");
                if i > 1 {
                    n.add_input(i - 1);
                }
                n
            })
            .collect();
        let mut side = node(30, true, "p");
        side.output = "out-side".to_string();
        nodes.push(side);
        let mut sink = node(40, true, "p");
        sink.add_input(20);
        sink.add_input(30);
        let ctx = ancestor_context(&sink, &nodes);
        assert_eq!(ctx.len(), 16);
        let texts: Vec<&str> = ctx.iter().map(|c| c.text.as_str()).collect();
        assert!(texts.contains(&"out-side"), "{texts:?}");
        assert!(
            texts.contains(&"out-20") && texts.contains(&"out-19"),
            "{texts:?}"
        );
        // The farthest ancestors are the ones dropped, and order stays oldest first.
        assert!(!texts.contains(&"out-1"));
        let pos = |t: &str| texts.iter().position(|x| *x == t).unwrap();
        assert!(pos("out-19") < pos("out-20"));
    }

    /// A link labelled with the branch not taken gives nothing, ancestors included.
    #[test]
    fn inactive_branch_links_deliver_nothing() {
        let mut root = node(1, true, "p");
        root.output = "out-root".to_string();
        let mut br = node(2, true, "p");
        br.mode = NodeMode::Branch;
        br.output = "out-branch".to_string();
        br.branch_taken = Some("yes".to_string());
        br.add_input(1);
        let mut other = node(3, true, "p");
        other.output = "out-other".to_string();
        let mut sink = node(4, true, "p");
        sink.add_input(2);
        sink.add_input(3);
        sink.input_branch.insert(2, "no".to_string());
        let nodes = vec![root, br, other, sink.clone()];
        assert_eq!(direct_input_ids(&sink, &nodes), vec![3]);
        let texts: Vec<String> = ancestor_context(&sink, &nodes)
            .into_iter()
            .map(|c| c.text)
            .collect();
        assert_eq!(texts, vec!["out-other".to_string()]);
        sink.input_scope = InputScope::Direct;
        assert_eq!(ancestor_context(&sink, &nodes).len(), 1);
        sink.input_branch.insert(2, "yes".to_string());
        sink.input_scope = InputScope::default();
        let nodes = vec![
            nodes[0].clone(),
            nodes[1].clone(),
            nodes[2].clone(),
            sink.clone(),
        ];
        assert_eq!(ancestor_context(&sink, &nodes).len(), 3);
        // The inactive link one step further up: the middle node's output still comes, the
        // branch and what is behind it do not.
        let mut mid = node(5, true, "p");
        mid.output = "out-mid".to_string();
        mid.add_input(2);
        mid.input_branch.insert(2, "no".to_string());
        let mut far = node(6, true, "p");
        far.add_input(5);
        let pool = vec![nodes[0].clone(), nodes[1].clone(), mid, far.clone()];
        let texts: Vec<String> = ancestor_context(&far, &pool)
            .into_iter()
            .map(|c| c.text)
            .collect();
        assert_eq!(texts, vec!["out-mid".to_string()]);
    }

    /// The click-edit snapshot puts back exactly what it took, and a NaN score is no change.
    #[test]
    fn node_fields_round_trip() {
        let mut n = node(1, true, "p");
        let before = NodeFields::of(&n);
        n.provider = Some(crate::store::Provider::Claude);
        n.see_images = !n.see_images;
        n.skills.push("brief".to_string());
        assert_ne!(NodeFields::of(&n), before);
        before.apply(&mut n);
        assert_eq!(NodeFields::of(&n), before);
        n.pass_score = f32::NAN;
        assert_eq!(NodeFields::of(&n), NodeFields::of(&n));
        // The run settings are click edits too: each one is a change, and comes back.
        let start = NodeFields::of(&n);
        let edits: [fn(&mut PromptNode); 23] = [
            |n| n.frameless = !n.frameless,
            |n| n.symbol = "gear".into(),
            |n| n.symbol_text = "words".into(),
            |n| n.prompt_only = !n.prompt_only,
            |n| n.picture_only = !n.picture_only,
            // U5 (2026-11-25): these made no undo step.
            |n| n.escalate = !n.escalate,
            |n| n.stop_below = !n.stop_below,
            |n| {
                n.fallbacks.push(Fallback {
                    provider: crate::store::Provider::OpenAi,
                    model: None,
                })
            },
            |n| n.fallback_cloud = !n.fallback_cloud,
            |n| n.watch_files = !n.watch_files,
            |n| n.width_scale = 1.7,
            |n| n.height_scale = 0.6,
            |n| n.fold_scale = 2.5,
            |n| n.trust_inputs = !n.trust_inputs,
            |n| n.on_input_failed = FailPolicy::Always,
            |n| n.auto_retries = Some(4),
            |n| n.timeout_secs = Some(77),
            |n| n.claude_thread = !n.claude_thread,
            |n| n.agent_memory = !n.agent_memory,
            |n| n.knowledge = "문서".into(),
            |n| n.knowledge_k = 9,
            |n| n.memory_optional = !n.memory_optional,
            |n| n.sched.with_downstream = !n.sched.with_downstream,
        ];
        for (i, edit) in edits.iter().enumerate() {
            edit(&mut n);
            assert_ne!(NodeFields::of(&n), start, "edit {i}");
            start.apply(&mut n);
            assert_eq!(NodeFields::of(&n), start, "edit {i} undone");
        }
    }

    #[test]
    fn topo_runs_sources_first() {
        let nodes = chained();
        let order = topo_order(&nodes, &[3, 2, 1]);
        assert_eq!(order, vec![1, 2, 3]);
    }

    #[test]
    fn topo_ignores_inputs_outside_targets() {
        let nodes = chained();
        let order = topo_order(&nodes, &[3]);
        assert_eq!(order, vec![3]);
    }

    #[test]
    fn align_and_spread_line_cards_up() {
        let mut items = vec![
            (1, [0.0, 0.0], [100.0, 50.0]),
            (2, [300.0, 40.0], [100.0, 80.0]),
            (3, [130.0, 90.0], [100.0, 50.0]),
        ];
        let left = align_positions(&mut items.clone(), AlignOp::Left);
        assert!(left.iter().all(|(_, p)| p[0] == 0.0));
        let bottom = align_positions(&mut items.clone(), AlignOp::Bottom);
        // Bottom edges line up at the lowest card's bottom (y 90 + 50 = 140).
        for ((_, p), it) in bottom.iter().zip(&items) {
            assert_eq!(p[1] + it.2[1], 140.0);
        }
        let spread = align_positions(&mut items, AlignOp::SpreadX);
        // Span 0..400 holds 300 of card width: two equal 50 gaps.
        let xs: Vec<f32> = spread.iter().map(|(_, p)| p[0]).collect();
        assert_eq!(xs, vec![0.0, 150.0, 300.0]);
        assert_eq!(snap_to_grid([13.0, 35.0], 24.0), [24.0, 24.0]);
    }

    #[test]
    fn card_size_is_not_inflated_when_zoomed_far_out() {
        // At zoom 0.1 a card is a tile drawn at its size x 0.1.
        let screen = Some([0.0, 0.0, 32.5, 42.5]);
        let [w, h] = canvas_size(screen, 0.1);
        assert!(
            (w - 325.0).abs() < 0.1 && (h - 425.0).abs() < 0.1,
            "{w}x{h}"
        );
        // Unchanged at normal zoom.
        assert_eq!(
            canvas_size(Some([0.0, 0.0, 320.0, 400.0]), 1.0),
            [320.0, 400.0]
        );
    }

    #[test]
    fn free_spot_goes_right_before_up() {
        // A small card next to a big one: the first ring already has a free spot both above
        // and lower-left, so the search order decides.
        let taken = [[0.0, 0.0, 330.0, 470.0]];
        let p = find_free_spot([0.0, 0.0], [10.0, 10.0], &taken, 16.0);
        assert!(p[1] >= 0.0, "new card placed above the view: {p:?}");
    }

    #[test]
    fn combined_joins_outputs_in_canvas_order() {
        let nodes = chained();
        let text = combined_results(&nodes);
        assert!(text.contains("## A"));
        assert!(text.contains("out-B"));
        assert!(text.find("## A").unwrap() < text.find("## B").unwrap());
    }

    #[test]
    fn ports_sit_outside_card_edges() {
        let r = [100.0, 50.0, 300.0, 250.0];
        let o = out_port(r);
        let i = in_port(r);
        assert!(o[0] > r[2]);
        assert!(i[0] < r[0]);
        assert!((o[1] - 150.0).abs() < f32::EPSILON);
        assert!((i[1] - 150.0).abs() < f32::EPSILON);
    }

    #[test]
    fn error_prefix_detected_in_both_langs() {
        assert!(is_error_output("[오류] 터짐"));
        assert!(is_error_output("[error] boom"));
        assert!(!is_error_output("정상 출력"));
        assert!(!is_error_output(""));
    }

    /// I1: every message the app writes with a failure mark is that failure in every UI
    /// language, and no language's word for one mark is another language's word for a
    /// different one.
    #[test]
    fn failure_marks_are_known_in_every_language() {
        use crate::i18n::{Lang, keys_starting_with, t};
        let mut seen: HashMap<String, (FailMark, &str)> = HashMap::new();
        let mut keys = 0;
        for (ko, mark) in [
            ("[오류]", FailMark::Error),
            ("[건너뜀]", FailMark::Skipped),
            ("[거절됨]", FailMark::Rejected),
            ("[취소됨]", FailMark::Cancelled),
        ] {
            for key in keys_starting_with(ko) {
                keys += 1;
                for lang in Lang::ALL {
                    let text = t(lang, key);
                    let word = bracket_word(text)
                        .unwrap_or_else(|| panic!("{}: no mark in {text:?}", lang.code()));
                    let before = seen.insert(word.to_lowercase(), (mark, lang.code()));
                    if let Some((other, code)) = before {
                        assert_eq!(other, mark, "{word} is {other:?} in {code}");
                    }
                    // As written: holes filled, and the bare mark the live AI shows.
                    let out = if text.ends_with(']') {
                        format!("{text} x")
                    } else {
                        text.replace("{e}", "x").replace("{hint}", "")
                    };
                    assert_eq!(fail_mark(&out), Some(mark), "{}: {out}", lang.code());
                }
            }
        }
        assert!(keys >= 10, "only {keys} keys with a mark");
        assert!(is_stopped_by_person(t(
            Lang::Ja,
            "[건너뜀] 앞 노드에서 사람이 거절했습니다."
        )));
        assert!(!is_stopped_by_person(t(
            Lang::Ja,
            "[건너뜀] 연결된 이전 노드가 실패했습니다."
        )));
        assert!(is_rejected_output("[abgelehnt] nein") && !is_rejected_output("[Fehler] x"));
        // Answers that start with brackets are answers.
        for answer in [
            "[1] first",
            "[ ] todo",
            "[note] x",
            "[Fehler]x",
            "[",
            "[]",
            "정상",
        ] {
            assert_eq!(fail_mark(answer), None, "{answer}");
        }
    }

    /// I1: a document written in one language and opened in another still knows its failed
    /// nodes: an error path from a node that failed in German fires.
    #[test]
    fn a_failure_written_in_another_language_fires_the_error_path() {
        let mut src = PromptNode::new(1, "a".into(), "p".into(), true, [0.0, 0.0]);
        src.output = "[Fehler] Zeitüberschreitung der Anfrage.".into();
        let mut dst = PromptNode::new(2, "b".into(), "p".into(), true, [0.0, 0.0]);
        dst.inputs = vec![1];
        dst.error_inputs = vec![1];
        assert!(dst.edge_active(&src));
        src.output = "Antwort".into();
        assert!(!dst.edge_active(&src));
    }

    #[test]
    fn new_node_defaults_fold_image_secs() {
        let n = PromptNode::new(1, "t".into(), "p".into(), true, [0.0, 0.0]);
        assert!(!n.title_only);
        assert!(n.image_path.is_none());
        assert!(n.last_secs.is_none());
        assert!((n.width_scale - 1.0).abs() < f32::EPSILON);
        assert!((n.height_scale - 1.0).abs() < f32::EPSILON);
        let c = n.cloned_with_id(2, [0.0, 0.0]);
        assert!(!c.title_only);
        assert!(c.last_secs.is_none());
        assert!((c.width_scale - 1.0).abs() < f32::EPSILON);
        assert!((c.height_scale - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn cycle_links_are_detected() {
        // 1 <- 2 <- 3 chain: linking 3 as a source of 1 or 2 forms a cycle.
        let mut ns: Vec<PromptNode> = (1..=3)
            .map(|i| PromptNode::new(i, format!("N{i}"), "p".into(), true, [0.0, 0.0]))
            .collect();
        ns[1].add_input(1);
        ns[2].add_input(2);
        assert!(creates_cycle(&ns, 1, 3));
        assert!(creates_cycle(&ns, 2, 3));
        assert!(!creates_cycle(&ns, 3, 1));
        assert!(!creates_cycle(&ns, 3, 2));
        assert!(creates_cycle(&ns, 1, 1));
        assert!(!creates_cycle(&ns, 3, 99));
    }

    #[test]
    fn mutual_only_allows_direct_pair_and_blocks_longer() {
        // After A→B, B→A is a direct pair and thus allowed.
        let mut ns = vec![node(1, true, "a"), node(2, true, "b"), node(3, true, "c")];
        ns[1].add_input(1);
        assert!(is_mutual_only(&ns, 1, 2));
        assert!(!blocked_cycle(&ns, 1, 2));
        // With X→Y and X→Z→Y present, Y→X is blocked by the long cycle involved.
        let mut ms = vec![node(1, true, "x"), node(2, true, "y"), node(3, true, "z")];
        ms[1].add_input(1);
        ms[1].add_input(3);
        ms[2].add_input(1);
        assert!(!is_mutual_only(&ms, 1, 2));
        assert!(blocked_cycle(&ms, 1, 2));
        // Cycles without a reverse edge and self-links are blocked.
        assert!(!is_mutual_only(&ns, 1, 1));
        assert!(blocked_cycle(&ns, 1, 1));
        // Blocks nothing when there is no cycle.
        assert!(!blocked_cycle(&ns, 3, 1));
    }

    #[test]
    fn custom_accent_roundtrips() {
        let a = NodeAccent::Custom([10, 20, 30]);
        assert_eq!(a.rgb(), (10, 20, 30));
        let s = serde_json::to_string(&a).unwrap();
        let back: NodeAccent = serde_json::from_str(&s).unwrap();
        assert_eq!(back, a);
        // Old saves (string form) still load as-is.
        let old: NodeAccent = serde_json::from_str("\"blue\"").unwrap();
        assert_eq!(old, NodeAccent::Blue);
    }

    /// Memo: absent from saves until written, survives a save and a clone, and old saves
    /// (without it) load with an empty one.
    #[test]
    fn memo_saves_and_clones() {
        let mut n = PromptNode::new(1, "a".into(), "p".into(), true, [0.0, 0.0]);
        assert!(n.memo.is_empty());
        assert!(!serde_json::to_string(&n).unwrap().contains("memo"));
        n.memo = "확인할 것:\n- 출처".to_string();
        let back: PromptNode = serde_json::from_str(&serde_json::to_string(&n).unwrap()).unwrap();
        assert_eq!(back.memo, n.memo);
        assert_eq!(n.cloned_with_id(2, [0.0, 0.0]).memo, n.memo);
        let old: PromptNode = serde_json::from_str(
            r#"{"id":7,"title":"old","prompt":"p","output":"","enabled":true,"run_count":0,"pos":[0.0,0.0]}"#,
        )
        .unwrap();
        assert!(old.memo.is_empty());
    }

    /// Card background: absent from saves until set, survives a save and a clone.
    #[test]
    fn card_bg_saves_and_clones() {
        let mut n = PromptNode::new(1, "a".into(), "p".into(), true, [0.0, 0.0]);
        assert_eq!(n.card_bg, None);
        assert!(!serde_json::to_string(&n).unwrap().contains("card_bg"));
        n.card_bg = Some([40, 44, 52]);
        let back: PromptNode = serde_json::from_str(&serde_json::to_string(&n).unwrap()).unwrap();
        assert_eq!(back.card_bg, Some([40, 44, 52]));
        assert_eq!(n.cloned_with_id(2, [0.0, 0.0]).card_bg, Some([40, 44, 52]));
        // A click that changed it is one undo step back to the old value.
        let before = NodeFields::of(&n);
        n.card_bg = None;
        assert_ne!(NodeFields::of(&n), before);
        before.apply(&mut n);
        assert_eq!(n.card_bg, Some([40, 44, 52]));
    }

    #[test]
    fn old_save_without_new_fields_loads() {
        let json = r#"{"id":7,"title":"old","prompt":"p","output":"","enabled":true,"run_count":0,"pos":[0.0,0.0]}"#;
        let n: PromptNode = serde_json::from_str(json).unwrap();
        assert!(!n.title_only);
        assert!(n.image_path.is_none());
    }

    /// An aggregator of 50 columns 10 deep gets all 50 direct inputs (the visit cap used to
    /// stop before the later ones).
    #[test]
    fn every_direct_input_reaches_an_aggregator() {
        let mut nodes = Vec::new();
        let mut id = 0;
        let mut tops = Vec::new();
        for _ in 0..50 {
            let mut prev = None;
            for _ in 0..10 {
                id += 1;
                let mut n =
                    PromptNode::new(id, format!("n{id}"), "p".to_string(), true, [0.0, 0.0]);
                n.output = format!("answer {id}");
                if let Some(p) = prev {
                    n.inputs.push(p);
                }
                prev = Some(id);
                nodes.push(n);
            }
            tops.push(prev.unwrap());
        }
        let mut agg = PromptNode::new(
            10_000,
            "모음".to_string(),
            "p".to_string(),
            true,
            [0.0, 0.0],
        );
        agg.inputs = tops.clone();
        nodes.push(agg.clone());
        let got: Vec<usize> = context_sources(&agg, &nodes, &|n| !n.output.is_empty())
            .iter()
            .map(|n| n.id)
            .collect();
        for t in &tops {
            assert!(got.contains(t), "direct input {t} dropped");
        }
    }

    /// Earlier answers beyond the direct inputs stop at ANCESTOR_CHARS, nearest kept.
    #[test]
    fn earlier_answers_are_capped_by_size() {
        let mut nodes = Vec::new();
        for id in 1..=20usize {
            let mut n = PromptNode::new(id, format!("n{id}"), "p".to_string(), true, [0.0, 0.0]);
            n.output = "x".repeat(10_000);
            if id > 1 {
                n.inputs.push(id - 1);
            }
            nodes.push(n);
        }
        let last = nodes.last().unwrap().clone();
        let got = context_sources(&last, &nodes, &|n| !n.output.is_empty());
        let earlier: usize = got
            .iter()
            .filter(|n| !last.inputs.contains(&n.id))
            .map(|n| n.output.len())
            .sum();
        assert!(earlier <= ANCESTOR_CHARS, "{earlier}");
        assert!(got.iter().any(|n| n.id == 19), "direct input kept");
        assert!(got.iter().any(|n| n.id == 18), "the nearest earlier kept");
        assert!(!got.iter().any(|n| n.id == 2), "the oldest dropped");
    }

    /// A big grid follows the view's shape and the flow order.
    #[test]
    fn a_big_grid_follows_the_view_and_the_flow() {
        assert_eq!(tile_columns(5, 1.6), 3);
        let cols = tile_columns(500, 1.6);
        assert!((30..=38).contains(&cols), "{cols}");
        let mut a = PromptNode::new(1, "a".to_string(), "p".to_string(), true, [0.0, 0.0]);
        let b = PromptNode::new(2, "b".to_string(), "p".to_string(), true, [0.0, 0.0]);
        a.inputs.push(2);
        let d = flow_depths(&[a, b]);
        assert_eq!((d[&2], d[&1]), (0, 1));
    }

    /// Graphs with forks, joins, missing sources and loops, the same for every run.
    fn random_graphs() -> Vec<Vec<PromptNode>> {
        let mut seed: u64 = 0x5eed;
        let mut next = move |m: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % m
        };
        (0..200)
            .map(|_| {
                let n = 2 + next(9) as usize;
                let mut ids: Vec<usize> = (1..=n).collect();
                // Canvas order is not id order: clicking a card moves it to the end.
                for i in (1..ids.len()).rev() {
                    ids.swap(i, next(i as u64 + 1) as usize);
                }
                ids.into_iter()
                    .map(|id| {
                        let mut node =
                            PromptNode::new(id, format!("n{id}"), "p".to_string(), true, [0.0; 2]);
                        for _ in 0..next(4) {
                            // n + 1 is a source that is not on the canvas.
                            node.add_input(1 + next(n as u64 + 1) as usize);
                        }
                        node
                    })
                    .collect()
            })
            .collect()
    }

    /// The recursive walk `topo_order` was before.
    fn topo_order_recursive(nodes: &[PromptNode], targets: &[usize]) -> Vec<usize> {
        fn visit(
            id: usize,
            nodes: &[PromptNode],
            targets: &[usize],
            ordered: &mut Vec<usize>,
            visiting: &mut Vec<usize>,
        ) {
            if ordered.contains(&id) || visiting.contains(&id) {
                return;
            }
            visiting.push(id);
            if let Some(node) = nodes.iter().find(|n| n.id == id) {
                for src in node.inputs.clone() {
                    if targets.contains(&src) {
                        visit(src, nodes, targets, ordered, visiting);
                    }
                }
            }
            visiting.retain(|v| *v != id);
            ordered.push(id);
        }
        let mut ordered = Vec::new();
        for id in targets {
            visit(*id, nodes, targets, &mut ordered, &mut Vec::new());
        }
        ordered
    }

    /// The recursive walk `flow_depths` was before.
    fn flow_depths_recursive(nodes: &[PromptNode]) -> HashMap<usize, usize> {
        fn depth(
            id: usize,
            nodes: &HashMap<usize, &PromptNode>,
            memo: &mut HashMap<usize, usize>,
            stack: &mut Vec<usize>,
        ) -> usize {
            if let Some(d) = memo.get(&id) {
                return *d;
            }
            if stack.contains(&id) {
                return 0;
            }
            stack.push(id);
            let d = nodes.get(&id).map_or(0, |n| {
                n.inputs
                    .iter()
                    .filter(|i| nodes.contains_key(*i))
                    .map(|i| depth(*i, nodes, memo, stack) + 1)
                    .max()
                    .unwrap_or(0)
            });
            stack.pop();
            memo.insert(id, d);
            d
        }
        let by_id: HashMap<usize, &PromptNode> = nodes.iter().map(|n| (n.id, n)).collect();
        let mut memo = HashMap::new();
        for n in nodes {
            depth(n.id, &by_id, &mut memo, &mut Vec::new());
        }
        memo
    }

    /// Walked by hand now, the order and the depths are what the recursive walks gave.
    #[test]
    fn hand_walks_match_the_recursive_ones() {
        for nodes in random_graphs() {
            let mut targets: Vec<usize> = nodes.iter().map(|n| n.id).collect();
            assert_eq!(
                topo_order(&nodes, &targets),
                topo_order_recursive(&nodes, &targets)
            );
            targets.truncate(targets.len() / 2 + 1);
            targets.push(targets[0]);
            assert_eq!(
                topo_order(&nodes, &targets),
                topo_order_recursive(&nodes, &targets)
            );
            assert_eq!(flow_depths(&nodes), flow_depths_recursive(&nodes));
        }
    }

    /// A chain of 20,000 met from its far end, on a stack the size of the window thread's.
    #[test]
    fn long_chains_walk_on_a_small_stack() {
        let h = std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(|| {
                let n = 20_000;
                let nodes: Vec<PromptNode> = (1..=n)
                    .rev()
                    .map(|id| {
                        let mut node =
                            PromptNode::new(id, String::new(), "p".to_string(), true, [0.0; 2]);
                        if id > 1 {
                            node.add_input(id - 1);
                        }
                        node
                    })
                    .collect();
                let ids: Vec<usize> = nodes.iter().map(|n| n.id).collect();
                let order = topo_order(&nodes, &ids);
                let depths = flow_depths(&nodes);
                (order[0], order[n - 1], depths[&n])
            })
            .unwrap();
        assert_eq!(h.join().unwrap(), (1, 20_000, 10_001));
    }

    /// One walk for a dragged link answers what `blocked_cycle` answers for every target.
    #[test]
    fn link_from_matches_blocked_cycle() {
        for mut nodes in random_graphs() {
            // Two-way pairs too.
            if nodes.len() > 2 {
                let (a, b) = (nodes[0].id, nodes[1].id);
                nodes[0].add_input(b);
                nodes[1].add_input(a);
            }
            for src in nodes.iter().map(|n| n.id) {
                let from = LinkFrom::new(&nodes, src);
                for dst in nodes.iter().map(|n| n.id) {
                    assert_eq!(
                        from.blocked(dst),
                        blocked_cycle(&nodes, dst, src),
                        "{src} -> {dst}"
                    );
                }
            }
        }
    }

    #[test]
    fn spreadsheet_text_is_read_as_cells() {
        // Excel's clipboard: tabs between cells, CRLF after rows, quotes around odd cells.
        let rows = parse_tsv("이름\t금액\r\n\"a\tb\"\t\"say \"\"hi\"\"\"\r\n\"two\nlines\"\t3\r\n");
        assert_eq!(
            rows,
            vec![
                vec!["이름".to_string(), "금액".to_string()],
                vec!["a\tb".to_string(), "say \"hi\"".to_string()],
                vec!["two\nlines".to_string(), "3".to_string()],
            ]
        );
        assert_eq!(parse_tsv("one"), vec![vec!["one".to_string()]]);
        assert_eq!(
            parse_tsv("a\t\n"),
            vec![vec!["a".to_string(), String::new()]]
        );
        assert!(parse_tsv("").is_empty());
    }

    #[test]
    fn a_paste_keeps_every_word_of_a_cell() {
        let mut t = NoteTable::new(2, 1);
        // A space at the end, a bell, a line break in a cell: kept tidy (the line break
        // kept, 12-20), nothing cut.
        t.paste(
            0,
            0,
            &[vec!["값 ".into(), "a\u{7}b".into()], vec!["두\n줄".into()]],
        );
        assert_eq!(t.rows, vec![vec!["값", "ab"], vec!["두\n줄", ""]]);
        // However long, a cell keeps all of its words.
        t.paste(0, 0, &[vec!["가".repeat(100_000)]]);
        assert_eq!(t.rows[0][0].chars().count(), 100_000);
        t.clean();
        assert_eq!(t.rows[0][0].chars().count(), 100_000);
    }

    #[test]
    fn a_table_is_written_for_a_spreadsheet_and_for_markdown() {
        let t = NoteTable {
            rows: vec![
                vec!["항목".into(), "금액".into()].into(),
                vec!["=HYPERLINK(1)".into(), "-1,234".into()].into(),
                vec!["a|b".into(), "say \"hi\"".into()].into(),
                vec![String::new(), "x".into()].into(),
            ],
            widths: Vec::new(),
            ..NoteTable::default()
        };
        assert_eq!(
            t.to_tsv(),
            "항목\t금액\r\n'=HYPERLINK(1)\t-1,234\r\na|b\t\"say \"\"hi\"\"\"\r\n\tx\r\n"
        );
        // What the app writes, read back the way a spreadsheet reads it.
        let back = parse_tsv(&t.to_tsv());
        assert_eq!(back[2], *t.rows[2]);
        assert_eq!(back.len(), 4);
        // One column whose last cells are empty: every row comes back (QC 12-20).
        for rows in [vec![""], vec!["a", ""], vec!["", "", ""]] {
            let t = NoteTable {
                rows: rows.iter().map(|c| vec![c.to_string()].into()).collect(),
                widths: Vec::new(),
                ..NoteTable::default()
            };
            assert!(t.rows.iter().eq(&parse_tsv(&t.to_tsv())), "{rows:?}");
        }
        assert_eq!(
            t.to_markdown(),
            "| 항목 | 금액 |\n|---|---|\n| =HYPERLINK(1) | -1,234 |\n| a\\|b | say \"hi\" |\n|   | x |"
        );
    }

    #[test]
    fn columns_put_in_and_taken_out_keep_the_others_widths() {
        let mut t = NoteTable::new(2, 1);
        t.widths = vec![3.0, 1.0];
        t.insert_col(1);
        let s = t.shares();
        assert_eq!(s.len(), 3);
        assert!((s[1] - 1.0 / 3.0).abs() < 1e-5, "{s:?}");
        // The first column stays three times the last.
        assert!((s[0] / s[2] - 3.0).abs() < 1e-4, "{s:?}");
        assert!((s.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        assert!(t.remove_col(1));
        let s = t.shares();
        assert!(
            (s[0] - 0.75).abs() < 1e-5 && (s[1] - 0.25).abs() < 1e-5,
            "{s:?}"
        );
        assert!(t.remove_col(0));
        assert!(!t.remove_col(0), "the last column stays");
        assert!(!t.remove_row(0), "the last row stays");
    }

    #[test]
    fn a_pasted_range_grows_the_table() {
        let mut t = NoteTable::new(2, 2);
        t.paste(1, 1, &parse_tsv("a\tb\tc\nd\te\tf"));
        assert_eq!((t.rows.len(), t.cols()), (3, 4));
        assert_eq!(t.rows[1], vec!["", "a", "b", "c"]);
        assert_eq!(t.rows[2], vec!["", "d", "e", "f"]);
        // However wide and long the range is, all of it comes.
        t.paste(0, 0, &vec![vec!["x".to_string(); 300]; 5_000]);
        assert_eq!((t.rows.len(), t.cols()), (5_000, 300));
        assert!(t.rows.iter().flatten().all(|c| c == "x"));
        t.paste(0, 0, &[vec!["long\r\nline \r".to_string()]]);
        assert_eq!(t.rows[0][0], "long\nline");
    }

    #[test]
    fn a_table_from_a_file_is_made_whole() {
        let mut notes = vec![CanvasNote {
            rest: Default::default(),
            id: 1,
            text: String::new(),
            pos: [0.0, 0.0],
            size: [200.0, 100.0],
            color: NOTE_COLORS[0],
            style: Default::default(),
            image: None,
            text_box: false,
            table: Some(
                NoteTable {
                    rows: vec![
                        vec!["a".into()].into(),
                        vec!["b\u{7}".into(), "c".into(), "d".into()].into(),
                    ],
                    widths: vec![1.0, f32::NAN, 2.0],
                    ..NoteTable::default()
                }
                .into(),
            ),
            markdown: None,
        }];
        clean_note_tables(&mut notes);
        let t = notes[0].table.as_ref().unwrap();
        assert_eq!(t.rows, vec![vec!["a", "", ""], vec!["b", "c", "d"]]);
        assert!(t.widths.is_empty());
        assert_eq!(notes[0].words(), "a  \nb c d");
        let mut empty = NoteTable {
            rows: Vec::new(),
            widths: Vec::new(),
            ..NoteTable::default()
        };
        empty.clean();
        assert_eq!((empty.rows.len(), empty.cols()), (1, 1));
    }

    fn grid(rows: &[&[&str]]) -> NoteTable {
        NoteTable::from_rows(
            rows.iter()
                .map(|r| r.iter().map(|c| c.to_string()).collect())
                .collect(),
        )
    }

    /// 12-20 (4.2-6): numbers as people write them stand to the right, words to the left,
    /// unless the column was set otherwise.
    #[test]
    fn numbers_stand_right_unless_a_column_is_set() {
        let mut t = grid(&[&["품목", "수량"], &["사과", "1,234"], &["배", "₩3,000"]]);
        assert_eq!(t.align(1, 1, "1,234"), CellAlign::Right);
        assert_eq!(t.align(1, 1, "₩3,000"), CellAlign::Right);
        assert_eq!(t.align(1, 0, "사과"), CellAlign::Left);
        t.aligns = vec![CellAlign::Auto, CellAlign::Center];
        assert_eq!(t.align(1, 1, "1,234"), CellAlign::Center);
        t.clean();
        assert_eq!(t.aligns.len(), 2);
    }

    /// 4.3-14: sorting keeps the header, puts numbers by value (not as words: 9 before 10)
    /// and empty cells last either way; the rows' heights and colours go with them.
    #[test]
    fn sorting_keeps_the_header_and_orders_numbers_by_value() {
        let mut t = grid(&[
            &["이름", "점수"],
            &["가", "10"],
            &["나", ""],
            &["다", "9"],
            &["라", "1,000"],
        ]);
        t.heights = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        t.set_fill([1, 0, 1, 0], Some([1, 2, 3]));
        assert!(t.sort(1, false));
        let col: Vec<&str> = t.rows.iter().map(|r| r[1].as_str()).collect();
        assert_eq!(col, vec!["점수", "9", "10", "1,000", ""]);
        assert_eq!(t.heights, vec![1.0, 4.0, 2.0, 5.0, 3.0]);
        assert_eq!(t.fill_of(2, 0), Some([1, 2, 3]), "가's colour went with it");
        assert!(t.sort(1, true));
        let col: Vec<&str> = t.rows.iter().map(|r| r[1].as_str()).collect();
        assert_eq!(col, vec!["점수", "1,000", "10", "9", ""]);
        // Joined cells over the body rows: not sorted.
        assert!(t.merge([1, 0, 2, 0]));
        assert!(!t.sort(1, false));
    }

    /// 4.3-13: the total row adds up each column as its cells write numbers, over the rows
    /// a filter shows; a column of words has none.
    #[test]
    fn totals_add_up_columns_as_written_over_the_rows_shown() {
        let mut t = grid(&[
            &["품목", "수량", "금액", "비고"],
            &["사과", "1,200", "4,000원", "맛있음"],
            &["배", "800", "2,500원", "x"],
            &["귤", "2", "500원", ""],
        ]);
        assert_eq!(t.totals(), None, "no total row");
        t.total = Some(TableTotal::Sum);
        let sums = t.totals().unwrap();
        assert_eq!(
            sums,
            vec![None, Some("2,002".into()), Some("7,000원".into()), None]
        );
        t.total = Some(TableTotal::Average);
        let avg = t.totals().unwrap();
        assert_eq!(avg[2].as_deref(), Some("2,333.33원"));
        t.total = Some(TableTotal::Sum);
        t.filter = Some(TableFilter {
            typed: None,
            col: 0,
            values: ["배".into()].into(),
        });
        assert_eq!(t.shown_rows(), vec![0, 2]);
        assert_eq!(t.totals().unwrap()[1].as_deref(), Some("800"));
    }

    /// 4.3-15: joined cells are one cell: their words in the top left, the rest covered;
    /// a pick that touches them grows over all of them; rows and columns added inside
    /// them make them bigger, taken out make them smaller.
    #[test]
    fn joined_cells_are_one_cell_and_follow_rows_and_columns() {
        let mut t = grid(&[&["a", "b", "c"], &["d", "e", "f"], &["g", "h", "i"]]);
        assert!(t.merge([0, 0, 1, 1]));
        assert_eq!(t.rows[0][0], "a b d e");
        assert_eq!((t.rows[0][1].as_str(), t.rows[1][1].as_str()), ("", ""));
        assert!(t.covered(1, 1) && !t.covered(0, 0));
        assert_eq!(t.anchor(1, 1), [0, 0]);
        assert_eq!(t.span([1, 1], [2, 2]), [0, 0, 2, 2]);
        assert!(!t.merge([1, 1, 2, 2]), "over other joined cells");
        t.insert_row(1);
        assert_eq!(t.merges[0].range(), [0, 0, 2, 1]);
        assert!(t.remove_col(0));
        assert_eq!(t.merges[0].range(), [0, 0, 2, 0]);
        assert_eq!(t.unmerge([2, 0, 2, 0]), 1);
        assert!(t.merges.is_empty());
        // One cell is nothing to join.
        assert!(!t.merge([0, 0, 0, 0]));
    }

    /// Several rows or columns put in at once move what is under or beside them by as many.
    #[test]
    fn rows_and_columns_put_in_together_move_joins_and_colours() {
        let mut t = grid(&[&["a", "b", "c"], &["d", "e", "f"], &["g", "h", "i"]]);
        assert!(t.merge([1, 1, 2, 2]));
        let rgb = [1, 2, 3];
        t.fills = vec![CellFill { r: 0, c: 0, rgb }, CellFill { r: 1, c: 1, rgb }];
        t.insert_rows(1, 3);
        t.insert_cols(1, 2);
        assert_eq!((t.rows.len(), t.cols()), (6, 5));
        assert_eq!(t.merges[0].range(), [4, 3, 5, 4]);
        let at: Vec<_> = t.fills.iter().map(|f| (f.r, f.c)).collect();
        assert_eq!(at, [(0, 0), (4, 3)]);
        assert_eq!(t.rows[4][3], "e f h i");
        // Inside the joined cells they make them bigger.
        t.insert_rows(5, 4);
        t.insert_cols(4, 2);
        assert_eq!(t.merges[0].range(), [4, 3, 9, 6]);
    }

    /// 4.3-12: cells hold lines; a range copies them quoted as a spreadsheet does, and a
    /// range copied from one comes back the same.
    #[test]
    fn cells_keep_lines_through_the_clipboard() {
        let t = grid(&[&["주소", "메모"], &["서울\n강남", "a\tb"]]);
        assert_eq!(t.rows[1][1], "a b", "a tab is a space");
        let tsv = t.range_tsv([1, 0, 1, 1]);
        assert_eq!(tsv, "\"서울\n강남\"\ta b\r\n");
        assert_eq!(
            parse_tsv(&tsv),
            vec![vec!["서울\n강남".to_string(), "a b".into()]]
        );
        assert_eq!(clean_cell("끝 \r\n둘\r\r"), "끝\n둘");
    }

    /// 4.3-16: CSV for Excel: a BOM, commas, CRLF, quotes where needed, formulas as text.
    #[test]
    fn csv_is_written_for_excel() {
        let t = grid(&[
            &["이름", "메모"],
            &["김, 철수", "=1+1"],
            &["따옴\"표", "두\n줄"],
        ]);
        let csv = t.to_csv();
        assert!(csv.starts_with('\u{feff}'));
        let body = csv.trim_start_matches('\u{feff}');
        assert_eq!(
            body,
            "이름,메모\r\n\"김, 철수\",'=1+1\r\n\"따옴\"\"표\",\"두\n줄\"\r\n"
        );
        // The mark it writes is not read back as a word of the cell (12-24, B2).
        assert_eq!(
            parse_delimited(body, ','),
            vec![
                vec!["이름".to_string(), "메모".into()],
                vec!["김, 철수".into(), "=1+1".into()],
                vec!["따옴\"표".into(), "두\n줄".into()],
            ]
        );
    }

    /// 4.2-7: without a header row the Markdown table's header is blank, so the first row
    /// is read as data; columns keep their alignment.
    #[test]
    fn markdown_follows_the_header_and_alignment() {
        let mut t = grid(&[&["a", "1"], &["b", "2"]]);
        t.aligns = vec![CellAlign::Center, CellAlign::Right];
        assert_eq!(t.to_markdown(), "| a | 1 |\n|:---:|---:|\n| b | 2 |");
        t.header = false;
        assert!(!t.is_head(0));
        assert_eq!(
            t.to_markdown(),
            "|   |   |\n|:---:|---:|\n| a | 1 |\n| b | 2 |"
        );
    }

    /// 4.3-14 and moves: a row or column moves past its neighbour with its heights,
    /// colours and alignment; never past the header row's edge it does not have.
    #[test]
    fn rows_and_columns_move_with_what_belongs_to_them() {
        let mut t = grid(&[&["h1", "h2"], &["a", "1"], &["b", "2"]]);
        t.heights = vec![1.0, 2.0, 3.0];
        t.aligns = vec![CellAlign::Left, CellAlign::Right];
        t.set_fill([1, 1, 1, 1], Some([9, 9, 9]));
        assert!(t.move_row(1, true));
        assert_eq!(t.rows[2], vec!["a", "1"]);
        assert_eq!(t.heights, vec![1.0, 3.0, 2.0]);
        assert_eq!(t.fill_of(2, 1), Some([9, 9, 9]));
        assert!(!t.move_row(2, true), "past the end");
        assert!(t.move_col(0, true));
        assert_eq!(t.rows[0], vec!["h2", "h1"]);
        assert_eq!(t.aligns, vec![CellAlign::Right, CellAlign::Left]);
        assert_eq!(t.fill_of(2, 0), Some([9, 9, 9]));
    }

    /// A saved table with broken parts is mended on load: no row weights of NaN, no joined
    /// cells outside it or over each other, no colours outside it.
    #[test]
    fn clean_mends_heights_joins_and_colours() {
        let mut t = grid(&[&["a", "b"], &["c", "d"]]);
        t.heights = vec![f32::NAN, 1.0];
        t.merges = vec![
            CellMerge {
                r: 0,
                c: 0,
                rows: 2,
                cols: 1,
            },
            CellMerge {
                r: 1,
                c: 0,
                rows: 1,
                cols: 2,
            },
            CellMerge {
                r: 5,
                c: 0,
                rows: 2,
                cols: 2,
            },
        ];
        t.fills = vec![CellFill {
            r: 9,
            c: 0,
            rgb: [0, 0, 0],
        }];
        t.clean();
        assert!(t.heights.is_empty());
        assert_eq!(t.merges.len(), 1);
        assert!(t.fills.is_empty());
        let once = t.clone();
        t.clean();
        assert_eq!(t, once);
    }

    /// Picture and voice choices are saved, copied and undone with the card, left out of
    /// the file while they are the defaults, and an engine of a newer build reads as the
    /// free one.
    #[test]
    fn picture_and_voice_choices_travel_with_the_card() {
        let mut n = PromptNode::new(1, "a".into(), "b".into(), true, [0.0; 2]);
        let plain = serde_json::to_value(&n).unwrap();
        assert!(plain.get("image").is_none() && plain.get("voice").is_none());
        assert!(plain.get("eleven").is_none());
        let before = NodeFields::of(&n);
        n.image.engine = crate::picture::ImageEngine::OpenAi;
        n.image.refine = true;
        n.voice.second = "Puck".into();
        n.eleven.voice = "AnnaID".into();
        n.eleven.second = "BobID".into();
        n.tts_engine = crate::speech::TtsEngine::Gemini;
        let mut saved = serde_json::to_value(&n).unwrap();
        let back: PromptNode = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(back.engines(), n.engines());
        assert_eq!(n.cloned_with_id(2, [0.0; 2]).engines(), n.engines());
        assert!(NodeFields::of(&n) != before, "an undo step");
        saved["image"]["engine"] = "future".into();
        saved["tts_engine"] = "future".into();
        let back: PromptNode = serde_json::from_value(saved).unwrap();
        assert_eq!(back.image.engine, crate::picture::ImageEngine::Pollinations);
        assert_eq!(back.tts_engine, crate::speech::TtsEngine::Windows);
        assert_eq!(back.voice.second, "Puck");
        assert_eq!(back.eleven, n.eleven);
    }
}
