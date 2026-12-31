//! What a run needs and what it will cost, looked at before it starts: the keys without
//! which a node is sure to fail, the texts only the person has, and what its paid calls will
//! take (`estimate` adds it up).
//!
//! A card's text is only a part of what its calls send. A web answer reads the results it
//! found, an agent sends its whole conversation again with every step, a sub-canvas has
//! nodes of its own. Counted as one call with the card's text each, a run was let start
//! that its limit then stopped halfway (12-24, C5).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::autoweb::Way;
use crate::estimate::{Estimate, NodeGuess, OUTPUT_GUESS, Past, rough_tokens};
use crate::i18n::{Lang, t};
use crate::llm::LlmRequest;
use crate::modes::{CardFiles, Work};
use crate::node::{NodeMode, PromptNode, ancestor_context, topo_order};
use crate::run::BATCH_PRICE;
use crate::speech::{SttEngine, TtsEngine};
use crate::state::{App, SettingsTab};
use crate::store::{Provider, RunVar};
use crate::web::SearchProvider;

/// Tokens of one search result: its title, its address and a few lines.
const HIT: u64 = 90;
/// Tokens of one page of a crawl, whose text is cut at 8,000 characters.
const PAGE: u64 = 2_000;
/// Tokens of the figures a data step works out for one table.
const FIGURES: u64 = 900;
/// Tokens of one picture sent along.
const PICTURE: u64 = 1_500;
/// Tokens of a scene of a video (a small picture), of a second of talk written down, and of
/// the record an AI writes of a video.
const SCENE: u64 = 500;
const TALK: u64 = 4;
const RECORD: u64 = 1_500;
/// Tokens a provider's own web search adds to the request it is made in.
const OWN_SEARCH: u64 = 6_000;
/// Tokens a tool's answer adds to an agent's conversation, and the call that asked for it.
const TOOL_ANSWER: u64 = 800;
const TOOL_CALL: u64 = 120;
/// Nodes whose text Claude is asked to count, one request each: at 5,000 the counts took
/// longer than the run.
const COUNTED: usize = 100;
/// Biggest canvas file read while the window waits (`read_at_once`).
const CANVAS_FILE: u64 = 8 * 1024 * 1024;

/// How long "press again" stands after a start was held for a text: the person looks for
/// its place first.
const BLANKS_AGAIN: Duration = Duration::from_secs(30);
/// A press this soon after the last one is the same one (a double click).
const SAME_PRESS: Duration = Duration::from_millis(700);

/// A key a run cannot do without.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Need {
    /// Of an AI provider: its models, voices, pictures or embeddings.
    Ai(Provider),
    /// Of the web search chosen in the settings.
    Search(SearchProvider),
    /// Of a speech service that is no AI provider here (ElevenLabs' for its voices too).
    Speech(SttEngine),
}

impl Need {
    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            Need::Ai(p) => p.label(lang),
            Need::Search(s) => s.label(),
            Need::Speech(e) => e.label(),
        }
    }

    /// Where it is typed.
    pub fn tab(self) -> SettingsTab {
        match self {
            Need::Ai(_) | Need::Speech(_) => SettingsTab::Model,
            Need::Search(_) => SettingsTab::WebFiles,
        }
    }

    pub fn provider(self) -> Option<Provider> {
        match self {
            Need::Ai(p) => Some(p),
            Need::Search(_) | Need::Speech(_) => None,
        }
    }
}

/// A canvas whose run is looked at: the app's own, or one that a sub-canvas node runs.
struct Canvas<'a> {
    nodes: &'a [PromptNode],
    ids: &'a [usize],
    vars: Vec<RunVar>,
    /// None: the app's own canvas.
    inside: Option<Inside>,
}

struct Inside {
    /// The app's node it runs for: what it costs is that node's.
    node: usize,
    /// Provider of its nodes that pick none.
    provider: Provider,
    /// Tokens its first nodes are given.
    given: u64,
    /// The canvas files being run, outermost first.
    stack: Vec<PathBuf>,
}

impl App {
    // ── Keys ────────────────────────────────────────────────────────

    /// Tells `each` the keys `node` cannot run without, there or not. A provider with a
    /// fallback that is `ready` is none of them.
    fn needs_of(
        &self,
        node: &PromptNode,
        ready: &dyn Fn(Provider) -> bool,
        each: &mut dyn FnMut(Need),
    ) {
        if let Some(engine) = node.media_provider() {
            each(Need::Ai(engine));
        }
        if node.mode.asks_model() || node.mode == NodeMode::SubCanvas {
            let own = node.provider.unwrap_or(self.config.provider);
            let covered =
                node.mode.asks_model() && node.fallbacks.iter().any(|f| ready(f.provider));
            if !covered {
                each(Need::Ai(own));
            }
        }
        match node.mode {
            NodeMode::Audio if node.tts_engine == TtsEngine::ElevenLabs => {
                each(Need::Speech(SttEngine::ElevenLabs));
            }
            NodeMode::WebSearch | NodeMode::WebAnswer => {
                let search = self.config.search_provider;
                // DeepSeek searches with the key of its models.
                if search == SearchProvider::DeepSeek {
                    each(Need::Ai(Provider::DeepSeek));
                } else if search.needs_key() {
                    each(Need::Search(search));
                }
            }
            NodeMode::Transcribe => {
                match node.stt_engine.unwrap_or(self.config.speech.stt_engine) {
                    SttEngine::OpenAi => each(Need::Ai(Provider::OpenAi)),
                    SttEngine::Gemini => each(Need::Ai(Provider::Gemini)),
                    SttEngine::Gnani => each(Need::Ai(Provider::Gnani)),
                    own @ (SttEngine::Rtzr | SttEngine::Clova | SttEngine::ElevenLabs) => {
                        each(Need::Speech(own));
                    }
                }
            }
            // An agent goes on without its documents, and is told why.
            NodeMode::Knowledge | NodeMode::KnowledgeAnswer => {
                if let Some(kb) = self.kb_named(&node.knowledge) {
                    each(Need::Ai(kb.provider));
                }
            }
            _ => {}
        }
    }

    /// Who searches the web for `node` before each of its answers, if it is set so.
    fn way_of(&self, node: &PromptNode) -> crate::autoweb::Way {
        if !node.searches_always() {
            return Way::None;
        }
        crate::autoweb::way(&self.config, self.node_provider(node))
    }

    /// Whether the key is there: typed, saved, or in its environment variable.
    pub(crate) fn has_key(&self, need: Need) -> bool {
        match need {
            Need::Ai(p) => self.provider_ready(p),
            Need::Speech(e) => self.stt_ready(e),
            Need::Search(_) => self.config.has_search_key(),
        }
    }

    /// A key that `node`, which may be on no canvas, cannot run without and that is not there.
    pub(crate) fn lacks_key(&self, node: &PromptNode) -> Option<Need> {
        let mut lacking = None;
        self.needs_of(node, &|p| self.provider_ready(p), &mut |need| {
            if lacking.is_none() && !self.has_key(need) {
                lacking = Some(need);
            }
        });
        lacking
    }

    /// The keys the nodes among `targets` lack. Asked before a run starts, so a run with no
    /// key does not pile up one "no API key" error per node.
    pub(crate) fn missing_needs(&self, targets: &[usize]) -> Vec<Need> {
        // The left menu asks every frame for all ON cards: a set of targets, and each key
        // looked for (an environment read) once, not per card.
        let targets: std::collections::HashSet<usize> = targets.iter().copied().collect();
        let ready: Vec<(Provider, bool)> = Provider::ALL
            .into_iter()
            .map(|p| (p, self.provider_ready(p)))
            .collect();
        let is_ready = |p: Provider| {
            ready
                .iter()
                .find(|(q, _)| *q == p)
                .map_or_else(|| self.provider_ready(p), |(_, ok)| *ok)
        };
        let mut asked: Vec<(Need, bool)> = Vec::new();
        for node in self.nodes.iter().filter(|n| targets.contains(&n.id)) {
            self.needs_of(node, &is_ready, &mut |need| {
                if !asked.iter().any(|(n, _)| *n == need) {
                    let there = need.provider().map_or_else(|| self.has_key(need), is_ready);
                    asked.push((need, there));
                }
            });
        }
        asked.retain(|(_, there)| !there);
        asked.into_iter().map(|(need, _)| need).collect()
    }

    /// `missing_needs`, the AI providers' only.
    #[cfg(test)]
    pub(crate) fn missing_keys(&self, targets: &[usize]) -> Vec<Provider> {
        let missing = self.missing_needs(targets).into_iter();
        missing.filter_map(Need::provider).collect()
    }

    /// Whether any node that is on needs a key at all.
    pub(crate) fn needs_a_key(&self) -> bool {
        let mut any = false;
        for node in self.nodes.iter().filter(|n| n.enabled) {
            self.needs_of(node, &|_| false, &mut |need| {
                any |= need.provider().is_none_or(|p| p.bills());
            });
            if any {
                return true;
            }
        }
        false
    }

    /// Opens the settings where the missing keys go, the cursor in the first one's box.
    pub(crate) fn open_settings_for(&mut self, missing: &[Need]) {
        self.key_missing = missing.iter().filter_map(|n| n.provider()).collect();
        if self.key_missing.is_empty() {
            // Its part is folded, further down than the others.
            self.voice_list.wanted = missing.contains(&Need::Speech(SttEngine::ElevenLabs));
            self.show_settings = true;
            if let Some(need) = missing.first() {
                self.settings_tab = need.tab();
            }
        } else {
            self.open_key_settings();
        }
    }

    /// Says which keys are missing and opens the settings where they go.
    pub(crate) fn ask_for_keys(&mut self, missing: &[Need]) {
        let lang = self.config.lang;
        let names: Vec<&str> = missing.iter().map(|n| n.label(lang)).collect();
        let mut tabs: Vec<SettingsTab> = Vec::new();
        for need in missing {
            if !tabs.contains(&need.tab()) {
                tabs.push(need.tab());
            }
        }
        let places: Vec<String> = tabs
            .iter()
            .map(|tab| format!("{} → {}", t(lang, "설정"), tab.label(lang)))
            .collect();
        self.status = t(
            lang,
            "API 키가 없어 실행하지 않았습니다: {names}. {where}에서 키를 넣으세요.",
        )
        .replace("{names}", &names.join(", "))
        .replace("{where}", &places.join(" · "));
        self.open_settings_for(missing);
    }

    // ── Texts the person brings ─────────────────────────────────────

    /// The places in `targets` that still wait for a text of the person's: those an answer of
    /// the assistant asks for, and those that say to paste one. A card that reads other nodes
    /// or files has its text from there.
    fn blanks_in(&self, targets: &[usize]) -> Vec<(usize, String)> {
        let mut out: Vec<(usize, String)> = Vec::new();
        let its: std::collections::HashSet<usize> = targets.iter().copied().collect();
        for n in self.nodes.iter().filter(|n| its.contains(&n.id)) {
            if !(n.inputs.is_empty() && n.attachments.is_empty() && n.context.is_empty()) {
                continue;
            }
            let asked = self.assist.turns.iter().flat_map(|turn| &turn.fill);
            let mut places: Vec<&str> = asked
                .filter(|(id, place)| *id == n.id && n.prompt.contains(place.as_str()))
                .map(|(_, place)| place.as_str())
                .collect();
            // In code or in an address such words are something else.
            if n.mode.asks_model() {
                places.extend(crate::assist::left_to_paste(self.config.lang, &n.prompt));
            }
            for place in places {
                if !out.iter().any(|(id, p)| *id == n.id && p == place) {
                    out.push((n.id, place.to_string()));
                }
            }
        }
        out
    }

    /// Holds a start by hand while a card of it waits for a text of the person's, and shows
    /// where that goes. In a real run three cards answered, each for money, that no text had
    /// been given (12-24). Pressed again it starts as it is, and those places are not asked
    /// about any more.
    pub(crate) fn held_for_blanks(&mut self, targets: &[usize]) -> bool {
        self.held_under(targets, None)
    }

    /// `held_for_blanks`, for the run button under the assistant's answer `turn`.
    pub(crate) fn held_under(&mut self, targets: &[usize], turn: Option<u64>) -> bool {
        // The widget may not have been opened yet: what its answers left is on disk.
        self.assist_follow_doc();
        let mut open = self.blanks_in(targets);
        open.retain(|one| !self.runctl.blanks_ok.contains(one));
        if open.is_empty() {
            return false;
        }
        let again = self.runctl.blanks_held.as_ref().filter(|(_, told)| {
            open.iter().all(|one| told.contains(one)) && self.none_is_filled(told)
        });
        let since = again.map(|(last, _)| last.elapsed());
        if since.is_some_and(|since| since < SAME_PRESS) {
            self.runctl.blanks_held = Some((Instant::now(), open));
            return true;
        }
        if since.is_some_and(|since| since < BLANKS_AGAIN) {
            self.runctl.blanks_held = None;
            self.runctl.blanks_ok.extend(open);
            return false;
        }
        self.show_blanks(&open, turn);
        self.runctl.blanks_held = Some((Instant::now(), open));
        true
    }

    /// Whether the places the person was told of are all as they were. With one of two filled
    /// the next press means "now run it", not "run it as it is": the card went to the AI
    /// without the other text (12-24, in a real window).
    fn none_is_filled(&self, told: &[(usize, String)]) -> bool {
        told.iter().all(|(id, place)| {
            let card = self.nodes.iter().find(|n| n.id == *id);
            card.is_some_and(|n| n.prompt.contains(place.as_str()))
        })
    }

    /// Says which places wait, and brings the first in sight: the box for it under the
    /// assistant's last answer, or the card it is in.
    fn show_blanks(&mut self, open: &[(usize, String)], turn: Option<u64>) {
        let lang = self.config.lang;
        let mut places: Vec<&str> = Vec::new();
        for (_, place) in open {
            if !places.contains(&place.as_str()) {
                places.push(place);
            }
        }
        let cards: Vec<usize> = open.iter().map(|(id, _)| *id).collect();
        let told = format!(
            "{} · {}",
            self.blank_note(&places.join(", "), &cards),
            t(lang, "그래도 실행하려면 한 번 더 누르세요.")
        );
        if !self.show_boxes(open, turn) {
            // The selection stays: "run selected" is pressed again for the same cards.
            self.bring_in_sight(cards[0]);
        }
        self.status = told;
    }

    /// Moves the view to a card that is not all in it.
    fn bring_in_sight(&mut self, id: usize) {
        let card = self.nodes.iter().find(|n| n.id == id);
        let seen = card.and_then(|n| n.last_rect).zip(self.clear_view());
        if !seen.is_some_and(|(r, v)| v[0] <= r[0] && v[1] <= r[1] && r[2] <= v[2] && r[3] <= v[3])
        {
            self.focus_node(id);
        }
    }

    /// One of `cards` was held for a text that is still missing, and starts when pressed again.
    pub(crate) fn starts_when_pressed_again(&self, cards: &[usize]) -> bool {
        let Some((at, open)) = &self.runctl.blanks_held else {
            return false;
        };
        at.elapsed() < BLANKS_AGAIN
            && open.iter().any(|(id, _)| cards.contains(id))
            && self.none_is_filled(open)
    }

    /// Runs one card for the person who pressed its button.
    pub(crate) fn run_card(&mut self, id: usize) {
        if self.waits_its_turn(id) {
            self.status = t(
                self.config.lang,
                "실행 중인 일괄 작업이 끝난 뒤 다시 시도하세요.",
            )
            .to_string();
            return;
        }
        if !self.held_for_failed(&[id])
            && !self.held_for_blanks(&[id])
            && !self.run_after_videos(&[id])
        {
            self.spawn_generate(id);
        }
    }

    /// The cards of `ids` set to be skipped when an input fails, each with an input that
    /// failed before and is not run with them.
    pub(crate) fn failed_before(&self, ids: &[usize]) -> Vec<(usize, usize)> {
        let its: std::collections::HashSet<usize> = ids.iter().copied().collect();
        let failed: std::collections::HashSet<usize> = self
            .nodes
            .iter()
            .filter(|n| !its.contains(&n.id) && !self.pending.contains_key(&n.id))
            .filter(|n| crate::node::is_failed_output(&n.output))
            .map(|n| n.id)
            .collect();
        if failed.is_empty() {
            return Vec::new();
        }
        let waits = |n: &&crate::node::PromptNode| {
            its.contains(&n.id) && n.on_input_failed == crate::node::FailPolicy::Skip
        };
        self.nodes
            .iter()
            .filter(waits)
            .filter_map(|n| {
                let bad = |src: &&usize| failed.contains(src) && !n.error_link(**src);
                Some((n.id, *n.inputs.iter().find(bad)?))
            })
            .collect()
    }

    /// Holds a start by hand while an input of its cards has a failure to give and no answer:
    /// the card took the words of the error for its text. Pressed again it starts without.
    pub(crate) fn held_for_failed(&mut self, ids: &[usize]) -> bool {
        let bad = self.failed_before(ids);
        let Some((card, src)) = bad.first().copied() else {
            self.runctl.failed_held = None;
            return false;
        };
        let again = self.runctl.failed_held.take();
        let since = again.filter(|(_, was)| *was == bad).map(|(at, _)| at);
        if since.is_some_and(|at| at.elapsed() >= SAME_PRESS && at.elapsed() < BLANKS_AGAIN) {
            return false;
        }
        self.runctl.failed_held = Some((since.unwrap_or_else(Instant::now), bad));
        let lang = self.config.lang;
        let title = self.nodes.iter().find(|n| n.id == src);
        let title = title.map(|n| n.title.clone()).unwrap_or_default();
        self.bring_in_sight(card);
        self.status = format!(
            "{} · {}",
            t(
                lang,
                "앞 노드 '{title}'이(가) 실패해 넘겨받을 답이 없습니다."
            )
            .replace("{title}", &title),
            t(lang, "그래도 실행하려면 한 번 더 누르세요.")
        );
        true
    }

    /// The run that is going on comes to node `id` later. Started before that it read the
    /// answers of the run before, and that stood for its turn (12-27, B18). Side by side no
    /// card waits for another's answer.
    fn waits_its_turn(&self, id: usize) -> bool {
        self.batch.is_active()
            && self.run_mode() != crate::store::RunMode::Parallel
            && self.batch.queue().contains(&id)
            && !self.batch.done().contains(&id)
            && !self.pending.contains_key(&id)
            && !self.runctl.retry.contains_key(&id)
            && !self.runctl.held.contains_key(&id)
    }

    // ── Cost ────────────────────────────────────────────────────────

    /// What running `ids` now would roughly take, per paid node.
    pub(crate) fn estimate_run(&self, ids: &[usize]) -> Estimate {
        let records = crate::runctl::runs_dir()
            .map(|d| crate::runctl::list_record_heads(&d, 30))
            .unwrap_or_default();
        let known = Known {
            past: Past::of(&records),
            tools: std::cell::OnceCell::new(),
            alike: std::cell::OnceCell::new(),
        };
        let mut est = Estimate::default();
        let canvas = Canvas {
            nodes: &self.nodes,
            ids,
            vars: self.active_vars(),
            inside: None,
        };
        self.guess_canvas(&canvas, &known, &mut est);
        est
    }

    /// Adds what a run of `canvas` takes to `est`, and tells how many tokens it answers.
    fn guess_canvas(&self, canvas: &Canvas<'_>, known: &Known<'_>, est: &mut Estimate) -> u64 {
        let past = &known.past;
        let now = chrono::Utc::now();
        // Tokens each node hands on: what a paid one is expected to answer, what the others
        // hold now (a local step passes its inputs on).
        let mut hands_on: HashMap<usize, u64> = HashMap::new();
        // Found by id: scanned, every step of every node's walk up its ancestors went over
        // the canvas (3.4 s at 5,000, on the window's thread).
        let by_id = crate::node::index_by_id(canvas.nodes);
        for id in topo_order(canvas.nodes, canvas.ids) {
            let Some(node) = by_id.get(&id).copied() else {
                continue;
            };
            let sent = self.sent_to(canvas, node, &by_id, &hands_on);
            let answers = match (&canvas.inside, self.costs_nothing(canvas, node)) {
                (_, true) => {
                    let passes = if node.mode.is_local() { sent.direct } else { 0 };
                    let holds = match rough_tokens(&node.output) {
                        0 => self.looks_up(node),
                        holds => holds,
                    };
                    holds.max(passes)
                }
                (_, false) if node.bills_media() => {
                    let guess = if node.mode == NodeMode::Transcribe {
                        self.speech_guess(node, past.output(id, &node.title))
                    } else {
                        // What it says: its own words and what it reads, which is not there
                        // before its first run. It comes in the language it was asked for in.
                        let reads = node.inputs.iter().filter_map(|src| by_id.get(src));
                        let texts = reads.map(|n| match n.output.trim() {
                            "" => n.prompt.as_str(),
                            said => said,
                        });
                        let texts = std::iter::once(node.prompt.as_str()).chain(texts);
                        let letters = crate::estimate::chars_a_token(texts);
                        self.media_guess(node, rough_tokens(&node.prompt) + sent.all, letters)
                    };
                    // A picture or sound hands on its file, not the tokens it was made of.
                    let text = if node.mode == NodeMode::Transcribe {
                        guess.output
                    } else {
                        0
                    };
                    est.add(guess, canvas.node_of(id));
                    rough_tokens(&node.output).max(text)
                }
                (_, false) if node.mode == NodeMode::SubCanvas => {
                    self.guess_sub_canvas(canvas, node, &sent, known, est)
                }
                (inside, false) => {
                    let own = inside.is_none();
                    let mut guess = self
                        .guess_calls(canvas, node, &sent, known, est)
                        .priced(now);
                    if own && self.runctl.discount && self.batchable(node) {
                        guess.usd = guess.usd.map(|c| c * BATCH_PRICE);
                    }
                    let answers = match node.mode.traits().work {
                        // The last step's words, not the calls before them.
                        Work::ModelSteps => rough_tokens(&node.output).max(OUTPUT_GUESS),
                        _ => guess.output,
                    };
                    est.add(guess, canvas.node_of(id));
                    answers
                }
            };
            if self.searches_paid(node) {
                est.searches += 1;
            }
            if let Some(guess) = self.guess_embedding(node, &sent) {
                est.add(guess, canvas.node_of(id));
            }
            for guess in self.guess_video(node) {
                est.add(guess, canvas.node_of(id));
            }
            hands_on.insert(id, answers);
        }
        self.count_rounds(canvas, est);
        // A canvas answers with what its last nodes answered.
        let read: std::collections::HashSet<usize> = canvas
            .ids
            .iter()
            .filter_map(|id| by_id.get(id))
            .flat_map(|n| n.inputs.iter().copied())
            .collect();
        let last = canvas.ids.iter().filter(|id| !read.contains(id));
        last.filter_map(|id| hands_on.get(id)).sum()
    }

    /// Whether `node` takes no paid call of its own: it runs here or for free, or its answer
    /// is there already.
    fn costs_nothing(&self, canvas: &Canvas<'_>, node: &PromptNode) -> bool {
        let provider = self.provider_in(canvas, node);
        // A sub-canvas's nodes have providers of their own.
        let paid = node.bills_media()
            || node.mode == NodeMode::SubCanvas
            || (node.mode.asks_model() && provider.bills());
        if !paid {
            return true;
        }
        if canvas.inside.is_some() {
            return false;
        }
        // Answered already: a resumed node in a batch handed in, or one "run only what
        // changed" will reuse.
        self.runctl.reattach.contains_key(&node.id)
            || (self.config.reuse_unchanged
                && node.reusable()
                && !node.output.trim().is_empty()
                && !crate::node::is_failed_output(&node.output)
                && node.last_fingerprint.is_some()
                && node.last_fingerprint == self.node_fingerprint(node.id))
    }

    /// The provider `node` calls in this canvas.
    fn provider_in(&self, canvas: &Canvas<'_>, node: &PromptNode) -> Provider {
        match &canvas.inside {
            None => self.node_provider(node),
            Some(inside) => node.provider.unwrap_or(inside.provider),
        }
    }

    fn model_in(&self, canvas: &Canvas<'_>, node: &PromptNode) -> String {
        match &canvas.inside {
            None => self.node_model(node),
            Some(_) => node.effective_model(&self.config.model_for(self.provider_in(canvas, node))),
        }
    }

    /// What the nodes before `node` hand it.
    fn sent_to(
        &self,
        canvas: &Canvas<'_>,
        node: &PromptNode,
        by_id: &HashMap<usize, &PromptNode>,
        hands_on: &HashMap<usize, u64>,
    ) -> Sent {
        let holds = |src: &PromptNode| {
            hands_on
                .get(&src.id)
                .copied()
                .unwrap_or_else(|| rough_tokens(&src.output))
        };
        let sources = node.inputs.iter().filter_map(|src| by_id.get(src).copied());
        let notes: u64 = node.note_docs().map(|d| rough_tokens(&d.text)).sum();
        let direct: u64 = sources.map(holds).sum::<u64>() + notes;
        // A sub-canvas's first nodes read what the canvas is given.
        let given = match &canvas.inside {
            Some(inside) if node.inputs.is_empty() => inside.given,
            _ => 0,
        };
        let mut sent = Sent {
            direct: direct + given,
            all: direct + given,
            there: 0,
        };
        // Its upstream text as the request builds it (up to 16 earlier answers in a chain),
        // not only the direct inputs. A 500-node chain was estimated 18-72 times too low
        // and the budget stopped it halfway.
        if node.mode.traits().scope {
            let before =
                crate::node::context_sources_in(node, &|id| by_id.get(&id).copied(), &|n| {
                    hands_on.get(&n.id).is_some_and(|t| *t > 0) || !n.output.trim().is_empty()
                });
            let all: u64 = before.iter().map(|n| holds(n)).sum::<u64>() + notes;
            sent.all = all.max(direct) + given;
            sent.there = before.iter().map(|n| rough_tokens(&n.output)).sum::<u64>() + notes;
        }
        // A judge is also sent what each candidate was asked and given (`checked::grounds`).
        if node.mode == NodeMode::Judge {
            let candidates = node.inputs.iter().filter_map(|src| by_id.get(src).copied());
            let mut asked = 0;
            let mut given: HashMap<usize, u64> = HashMap::new();
            for c in candidates {
                if c.mode.calls_provider() {
                    asked += rough_tokens(&c.prompt) + rough_tokens(&c.system);
                    let before =
                        crate::node::context_sources_in(c, &|id| by_id.get(&id).copied(), &|n| {
                            hands_on.get(&n.id).is_some_and(|t| *t > 0)
                                || !n.output.trim().is_empty()
                        });
                    given.extend(before.iter().map(|n| (n.id, holds(n))));
                }
            }
            sent.all += asked
                + given
                    .values()
                    .sum::<u64>()
                    .min(crate::checked::GROUND_CHARS as u64);
        }
        sent
    }

    /// The calls a node makes to its AI.
    fn guess_calls(
        &self,
        canvas: &Canvas<'_>,
        node: &PromptNode,
        sent: &Sent,
        known: &Known<'_>,
        est: &mut Estimate,
    ) -> NodeGuess {
        // Records are of the app's own nodes: a file's may have the same ids.
        let past = canvas.inside.is_none().then_some(&known.past);
        let traits = node.mode.traits();
        let mut guess = NodeGuess {
            id: node.id,
            model: self.model_in(canvas, node),
            calls: 1,
            ..Default::default()
        };
        let context: u64 = node.context.iter().map(|b| rough_tokens(&b.text)).sum();
        let text = rough_tokens(&node.prompt) + rough_tokens(&node.system) + context;
        let own = text + self.sent_along(canvas, node);
        let whole = past.and_then(|p| p.run(node.id, &node.title));
        let answer = past.and_then(|p| p.output(node.id, &node.title));
        guess.from_records = answer.is_some();
        let answer = answer.or_else(|| {
            let (tokens, seen) = self.answer_ahead(canvas, node, &guess.model, known)?;
            guess.from_records = seen;
            guess.from_prompt = !seen;
            Some(tokens)
        });
        // What its calls sent before is known only from a run: nothing on the card says how
        // many steps an agent takes, or how much a search finds.
        if let (Work::ModelSteps, Some((used, _))) = (traits.work, &whole) {
            return guess.used(*used);
        }
        let shown = text + sent.there;
        match traits.work {
            Work::ModelSteps => {
                est.unknown_steps += 1;
                // Every step sends the conversation so far again.
                let steps = u64::from(node.max_steps.max(1)).div_ceil(2);
                let tools = *known.tools.get_or_init(|| {
                    let tools = self.agent_catalog(&self.mcp.connected_names());
                    let told = tools.iter().map(|tool| {
                        rough_tokens(&tool.description) + rough_tokens(&tool.schema.to_string())
                    });
                    told.sum()
                });
                guess.calls = steps;
                guess.input = steps * (own + sent.all + tools)
                    + steps * (steps - 1) / 2 * (TOOL_ANSWER + TOOL_CALL);
                guess.output = (steps - 1) * TOOL_CALL + OUTPUT_GUESS;
            }
            Work::ModelPerItem => {
                if node.inputs.iter().any(|src| canvas.ids.contains(src)) || canvas.inside.is_some()
                {
                    est.unknown_items += 1;
                } else {
                    let items = crate::exec::split_items(&crate::exec::joined(
                        &crate::node::direct_inputs(node, canvas.nodes),
                    ));
                    guess.calls = (items.len() as u64).max(1);
                }
                guess.input = own * guess.calls + sent.all;
                guess.output = answer.unwrap_or(OUTPUT_GUESS) * guess.calls;
            }
            _ => {
                let given = own + sent.all;
                let finds = traits.work == Work::LookUpModel
                    || node.mode == NodeMode::AiSearch
                    || node.searches_always();
                guess.input = match whole {
                    // What it found came to this last time.
                    Some((used, _)) if finds => {
                        guess.searches = used.searches;
                        used.prompt().max(given)
                    }
                    _ if node.mode == NodeMode::AiSearch || self.way_of(node) == Way::Own => {
                        guess.searches = 1;
                        given + OWN_SEARCH
                    }
                    // Asked first what to look for, then with what was found.
                    _ if matches!(self.way_of(node), Way::Api | Way::Free) => {
                        guess.calls = 2;
                        given * 2 + crate::autoweb::SOURCES_TOKENS
                    }
                    _ => given + self.looks_up(node),
                };
                guess.output = answer.unwrap_or(OUTPUT_GUESS);
            }
        }
        guess.unseen = guess.input.saturating_sub(shown);
        guess
    }

    /// Tokens `node` will roughly answer with when no run of its own tells: what nodes that
    /// ask the same of something else took (and true), or what an answer as short as its
    /// prompt asks for takes.
    fn answer_ahead(
        &self,
        canvas: &Canvas<'_>,
        node: &PromptNode,
        model: &str,
        known: &Known<'_>,
    ) -> Option<(u64, bool)> {
        // An agent's or a list's tokens are of many calls.
        if !matches!(node.mode.traits().work, Work::Model | Work::LookUpModel) {
            return None;
        }
        if canvas.inside.is_none() {
            let alike = known.alike.get_or_init(|| self.answers_alike());
            if let Some(tokens) = alike.get(&kin(node, model)) {
                return Some((*tokens, true));
            }
        }
        // One that thinks first is billed for its thoughts, whatever it answers with.
        let thinks = node.effort.is_some_and(|e| e.key() != "low");
        if thinks || !node.mode.is_plain_call() {
            return None;
        }
        let alone = node.inputs.is_empty();
        let tokens = crate::shape::likely_tokens(&node.prompt, alone)
            .or_else(|| crate::shape::likely_tokens(&node.system, false))?;
        let most = node.max_tokens.map_or(u64::MAX, u64::from);
        Some((tokens.min(most), false))
    }

    /// The middle of what the answered nodes took to answer, for each kind of question.
    fn answers_alike(&self) -> HashMap<u64, u64> {
        let mut by_kin: HashMap<u64, Vec<u64>> = HashMap::new();
        for node in self.nodes.iter().filter(|n| n.mode.asks_model()) {
            let Some(used) = node.last_usage.filter(|u| u.output > 0) else {
                continue;
            };
            if node.output.trim().is_empty() || crate::node::is_failed_output(&node.output) {
                continue;
            }
            let each = used.output / used.calls.max(1);
            let its = by_kin.entry(kin(node, &self.node_model(node)));
            its.or_default().push(each);
        }
        let middle = |mut seen: Vec<u64>| {
            seen.sort_unstable();
            seen[seen.len() / 2]
        };
        by_kin
            .into_iter()
            .map(|(k, seen)| (k, middle(seen)))
            .collect()
    }

    /// What goes with a node's text that is not on the card: its files, pictures, skills.
    fn sent_along(&self, canvas: &Canvas<'_>, node: &PromptNode) -> u64 {
        let traits = node.mode.traits();
        let files = match traits.files {
            CardFiles::ToModel => crate::run::attached_tokens(&node.attachments),
            CardFiles::None | CardFiles::Read => 0,
        };
        let pictures =
            crate::run::image_paths(node, canvas.nodes).map_or(0, |paths| paths.len() as u64);
        let skilled = !node.skills.is_empty() || node.prompt.trim_start().starts_with('/');
        let skills = if traits.skills && skilled {
            self.prepare_skills(node)
                .map_or(0, |prep| rough_tokens(&prep.system(String::new())))
        } else {
            0
        };
        files + pictures * PICTURE + skills
    }

    /// Tokens a node's own search or figures bring, whether a model of its own reads them or
    /// the nodes after it do.
    fn looks_up(&self, node: &PromptNode) -> u64 {
        let cfg = &self.config;
        match node.mode {
            NodeMode::WebSearch | NodeMode::WebAnswer => u64::from(cfg.search_max) * HIT,
            NodeMode::WebCrawl => u64::from(cfg.crawl_max_pages) * PAGE,
            NodeMode::WebVideo => {
                use crate::webvideo::Gets;
                let eyes = self.eyes_of(node, self.aids_for_video());
                let script = rough_tokens(&node.video.script);
                match crate::webvideo::gets(node, &eyes) {
                    Some(Gets::Video) => node.video.tokens() + script,
                    Some(Gets::Words) => PAGE,
                    Some(Gets::Script) => script,
                    Some(Gets::Told(_)) => RECORD,
                    Some(Gets::Scenes) => self.scene_tokens(node, &eyes),
                    Some(Gets::Speech) => node.video.likely_seconds() * TALK,
                    _ => 0,
                }
            }
            // Passages end at a paragraph: about half of what they may hold.
            NodeMode::Knowledge | NodeMode::KnowledgeAnswer => {
                let size = self
                    .kb_named(&node.knowledge)
                    .map_or(0, |kb| kb.chunk_chars);
                u64::from(node.knowledge_k) * u64::from(size) / 2
            }
            NodeMode::DataProfile | NodeMode::DataAnswer => {
                let tables = node.attachments.len().max(1) as u64;
                tables.min(10) * FIGURES
            }
            _ => 0,
        }
    }

    /// Tokens a video's scenes come to, with what is said in it.
    fn scene_tokens(&self, node: &PromptNode, eyes: &crate::videowatch::Eyes) -> u64 {
        let seconds = node.video.likely_seconds();
        let scenes = crate::videowatch::scene_count(seconds as f64, eyes.scenes()) as u64;
        let talk = match (rough_tokens(&node.video.script), eyes.hears) {
            (0, true) => seconds * TALK,
            (script, _) => script,
        };
        scenes * SCENE + talk
    }

    /// What is paid on the way to a video node's own AI: the one that watches it for it, and
    /// the speech engine.
    fn guess_video(&self, node: &PromptNode) -> Vec<NodeGuess> {
        use crate::webvideo::{Eye, Gets};
        let mut out = Vec::new();
        if node.mode != NodeMode::WebVideo {
            return out;
        }
        let eyes = self.eyes_of(node, self.aids_for_video());
        let gets = crate::webvideo::gets(node, &eyes);
        let guess = NodeGuess {
            id: node.id,
            calls: 1,
            from_records: true,
            ..Default::default()
        };
        if let Some(Gets::Told(eye)) = gets {
            let (model, input) = match eye {
                Eye::Gemini => (self.config.model_for(Provider::Gemini), node.video.tokens()),
                Eye::Flash => (
                    crate::llm::DEEPSEEK_EYES.to_string(),
                    self.scene_tokens(node, &eyes),
                ),
            };
            let told = NodeGuess {
                model,
                input,
                output: RECORD,
                ..guess.clone()
            };
            out.push(told.priced(chrono::Utc::now()));
        }
        let listens = matches!(
            gets,
            Some(Gets::Scenes | Gets::Speech | Gets::Told(Eye::Flash))
        );
        if listens
            && eyes.hears
            && node.video.script.trim().is_empty()
            && let Some(ears) = self.video_ears()
        {
            let long = node.video.known_seconds().map(|s| s as f64);
            out.push(ears.guess(guess, long, None, &ears.gemini_model));
        }
        out
    }

    /// Whether the node asks a search service that bills by the search (its price is the
    /// person's plan: not known here).
    fn searches_paid(&self, node: &PromptNode) -> bool {
        let mode = matches!(node.mode, NodeMode::WebSearch | NodeMode::WebAnswer);
        (mode && self.config.search_provider.needs_key()) || self.way_of(node) == Way::Api
    }

    /// The question a knowledge search sends to a paid embedding model.
    fn guess_embedding(&self, node: &PromptNode, sent: &Sent) -> Option<NodeGuess> {
        if !matches!(node.mode, NodeMode::Knowledge | NodeMode::KnowledgeAnswer) {
            return None;
        }
        let kb = self.kb_named(&node.knowledge)?;
        if !kb.provider.bills() {
            return None;
        }
        let asked = match rough_tokens(&node.prompt) {
            0 => sent.direct,
            asked => asked,
        };
        let model = kb.model();
        let usd = crate::knowledge::price_per_mtok(kb.provider, &model)
            .map(|price| price * asked as f64 / 1e6);
        Some(NodeGuess {
            id: node.id,
            model,
            calls: 1,
            input: asked,
            // It answers with numbers: no output is guessed.
            from_records: true,
            usd,
            ..Default::default()
        })
    }

    /// A sub-canvas: what its last run took, else what the nodes in its file will.
    fn guess_sub_canvas(
        &self,
        canvas: &Canvas<'_>,
        node: &PromptNode,
        sent: &Sent,
        known: &Known<'_>,
        est: &mut Estimate,
    ) -> u64 {
        let before = rough_tokens(&node.output).max(OUTPUT_GUESS);
        let (outer, mut stack) = match &canvas.inside {
            None => (node.id, Vec::new()),
            Some(inside) => (inside.node, inside.stack.clone()),
        };
        if canvas.inside.is_none()
            && let Some((used, cost)) = known.past.run(node.id, &node.title)
        {
            let guess = NodeGuess {
                id: node.id,
                from_records: true,
                usd: cost,
                ..Default::default()
            };
            est.add(guess.used(used), outer);
            return before;
        }
        let read = crate::runctl::fill_vars(&node.prompt, &canvas.vars)
            .ok()
            .and_then(|spec| {
                let path = crate::store::canvas_path(&spec);
                let known = path.canonicalize().unwrap_or_else(|_| path.clone());
                let goes_on = stack.len() < crate::subcanvas::MAX_DEPTH && !stack.contains(&known);
                let doc = goes_on.then(|| read_canvas(&path)).flatten()?;
                stack.push(known);
                Some(doc)
            });
        let Some(doc) = read else {
            est.unread += 1;
            return before;
        };
        let ids: Vec<usize> = doc
            .nodes
            .iter()
            .filter(|n| crate::subcanvas::takes_part(n))
            .map(|n| n.id)
            .collect();
        let inner = Canvas {
            nodes: &doc.nodes,
            ids: &ids,
            vars: crate::runctl::merged_vars(&doc.vars, &canvas.vars),
            inside: Some(Inside {
                node: outer,
                provider: self.provider_in(canvas, node),
                given: sent.direct,
                stack,
            }),
        };
        self.guess_canvas(&inner, known, est)
    }

    /// The calls a judge may ask for again: how good the answers are is not known before.
    fn count_rounds(&self, canvas: &Canvas<'_>, est: &mut Estimate) {
        let again = canvas.inside.is_some() || self.run_mode() == crate::store::RunMode::Chain;
        if !again {
            return;
        }
        for judge in canvas
            .nodes
            .iter()
            .filter(|n| n.mode == NodeMode::Judge && n.pass_score > 0.0 && n.retries > 0)
            .filter(|n| canvas.ids.contains(&n.id))
        {
            let paid = |id: &usize| {
                let its = canvas.nodes.iter().find(|n| n.id == *id);
                its.is_some_and(|n| n.mode.takes_feedback() && !self.costs_nothing(canvas, n))
            };
            let tries = judge.inputs.iter().filter(|id| paid(id)).count();
            let itself = usize::from(!self.costs_nothing(canvas, judge));
            if tries > 0 {
                est.rounds += u64::from(judge.retries) * (tries + itself) as u64;
            }
        }
    }

    /// The run menu's estimate for every node that is on: shown at once from the text, then
    /// Claude nodes' input is counted by Claude itself (free) in the background.
    pub(crate) fn spawn_estimate(&mut self) {
        let ids: Vec<usize> = self
            .nodes
            .iter()
            .filter(|n| n.enabled)
            .map(|n| n.id)
            .collect();
        let est = self.estimate_run(&ids);
        let mut asks = Vec::new();
        for guess in est
            .nodes
            .iter()
            .filter(|g| g.calls == 1 && g.from_run.is_none())
        {
            let Some(node) = self.nodes.iter().find(|n| n.id == guess.id) else {
                continue;
            };
            // Only a call with the card's own text can be counted from the card: not a
            // recording's, nor one that a sub-canvas makes.
            if node.bills_media()
                || !node.mode.asks_model()
                || self.node_provider(node) != Provider::Claude
            {
                continue;
            }
            let mut context = if node.mode.traits().scope {
                ancestor_context(node, &self.nodes)
            } else {
                Vec::new()
            };
            context.extend(node.context.iter().cloned());
            let system = if node.system.trim().is_empty() {
                node.mode
                    .system_preset_in(self.config.lang)
                    .unwrap_or_default()
            } else {
                node.system.clone()
            };
            let req = LlmRequest::new(node.prompt.clone(), context, guess.model.clone())
                .with_options(node.temperature, node.max_tokens, system);
            asks.push((guess.id, self.node_client(node), req));
        }
        self.runctl.estimate = Some(est);
        self.runctl.estimate_job = None;
        if asks.is_empty() || asks.len() > COUNTED {
            return;
        }
        let (tx, rx) = mpsc::channel();
        crate::aside::spawn("count-tokens", move || {
            let counted: Vec<(usize, u64)> = asks
                .into_iter()
                .filter_map(|(id, client, req)| match client.count_tokens(&req) {
                    Some(Ok(n)) => Some((id, n)),
                    _ => None,
                })
                .collect();
            let _ = tx.send(counted);
        });
        self.runctl.estimate_job = Some(rx);
    }

    /// Takes in the provider's counts once they came. It counted the text that is there now:
    /// what the card does not show (files, what a search finds, answers still to come) is
    /// kept on top.
    pub(crate) fn poll_estimate(&mut self) {
        let Some(rx) = &self.runctl.estimate_job else {
            return;
        };
        let counted = match rx.try_recv() {
            Ok(counted) => counted,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Vec::new(),
        };
        self.runctl.estimate_job = None;
        let now = chrono::Utc::now();
        for (id, n) in counted {
            let discounted = self.runctl.discount
                && self
                    .nodes
                    .iter()
                    .find(|node| node.id == id)
                    .is_some_and(|node| self.batchable(node));
            let Some(est) = self.runctl.estimate.as_mut() else {
                return;
            };
            if let Some(g) = est.nodes.iter_mut().find(|g| g.id == id) {
                g.input = n + g.unseen;
                g.counted = true;
                *g = g.clone().priced(now);
                if discounted {
                    g.usd = g.usd.map(|c| c * BATCH_PRICE);
                }
            }
        }
    }
}

/// What a whole estimate looks things up in.
struct Known<'a> {
    past: Past<'a>,
    /// Tokens the descriptions of an agent's tools take, in every step it makes.
    tools: std::cell::OnceCell<u64>,
    /// What answered nodes of the canvas took to answer, by what they were asked (`kin`).
    alike: std::cell::OnceCell<HashMap<u64, u64>>,
}

/// Nodes that ask one model the same thing of something else: cards made from one list
/// differ by a number, and their answers are as long as each other.
pub(crate) fn kin(node: &PromptNode, model: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let begins: String = node.prompt.chars().take(400).collect();
    let mode = std::mem::discriminant(&node.mode);
    (model, mode, node.effort.map(|e| e.key()), node.max_tokens).hash(&mut h);
    crate::shape::alike(&begins).hash(&mut h);
    h.finish()
}

/// Tokens a node is handed by the ones before it.
struct Sent {
    /// By those linked to it.
    direct: u64,
    /// By all its request takes in.
    all: u64,
    /// The part of `all` that is there already (none for a step that builds its request of
    /// its direct inputs alone).
    there: u64,
}

impl Canvas<'_> {
    /// The app's node that node `id` of this canvas costs for.
    fn node_of(&self, id: usize) -> usize {
        self.inside.as_ref().map_or(id, |inside| inside.node)
    }
}

/// The canvas in `path`, if it can be read at once.
fn read_canvas(path: &std::path::Path) -> Option<crate::store::StoredDoc> {
    crate::store::StoredDoc::from_json(&read_at_once(path)?).ok()
}

/// The text of a canvas file the window waits for: not of a big one, nor of one that is only
/// in the cloud and would be fetched first.
pub(crate) fn read_at_once(path: &std::path::Path) -> Option<String> {
    let about = std::fs::metadata(path).ok()?;
    if !about.is_file() || about.len() > CANVAS_FILE || only_in_the_cloud(&about) {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

#[cfg(windows)]
fn only_in_the_cloud(about: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    // FILE_ATTRIBUTE_OFFLINE, _RECALL_ON_OPEN, _RECALL_ON_DATA_ACCESS.
    about.file_attributes() & (0x1000 | 0x4_0000 | 0x40_0000) != 0
}

#[cfg(not(windows))]
fn only_in_the_cloud(_about: &std::fs::Metadata) -> bool {
    false
}
