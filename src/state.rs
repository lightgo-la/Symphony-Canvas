//! App state, persistence, undo, node operations, and view helpers.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use eframe::egui;

use crate::i18n::{Lang, t};
use crate::mcp::{McpManager, McpServerConfig, McpTool};
use crate::node::{
    PORT_HIT, PromptNode, blocked_cycle, cascade_pos, clamp_board_step, clamp_panel_x,
    find_free_spot, is_error_output, is_mutual_only, out_port, restore_results, short_title,
    view_spawn_pos,
};
use crate::run::PendingJob;
use crate::store::{AppConfig, StoredDoc, load_from, save_to, store_path};
use crate::zoom::{clamp_zoom, point_in_rect};

/// How far each paste onto the same spot moves from the one before.
const PASTE_STEP: f32 = 30.0;
/// Most cards one paste brings (text from elsewhere may hold any number).
const PASTE_MAX: usize = 20_000;
/// Cards from which a canvas just opened is written to the app's copy aside.
const BIG_CANVAS: usize = 1_000;
/// Bytes from which a canvas file is read aside.
const OPEN_ASIDE_FROM: u64 = 4 << 20;
/// A dropped text file being read: its name, where its note goes, its words.
type TextDrop = (
    String,
    Option<[f32; 2]>,
    std::sync::mpsc::Receiver<Result<String, String>>,
);
/// A canvas file being read, and what comes of it.
type Opening = (
    std::path::PathBuf,
    std::sync::mpsc::Receiver<Result<crate::store::Loaded, String>>,
);

use crate::winreg::{Kind as WinKind, Win};

/// Clipboard payload for copied nodes. The tag keeps random JSON from being taken for nodes.
#[derive(serde::Serialize, serde::Deserialize)]
struct CanvasClip {
    #[serde(default)]
    symphony_canvas: u32,
    #[serde(default)]
    nodes: Vec<PromptNode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    notes: Vec<crate::node::CanvasNote>,
}

pub(crate) use crate::node::AlignOp;

/// A canvas picture being written: its file name and size in pixels, or the error.
pub(crate) type CanvasSave = std::sync::mpsc::Receiver<Result<(String, [u32; 2]), String>>;

/// The right-click menu of a text field: which field, where, and what it allows.
/// A value worked out from disk or from the whole canvas, kept for a moment. The windows
/// that show one (versions, suites, knowledge bases) read and parsed it every frame: up to
/// a hundred version files, or a whole index, at 30 frames a second while a run went on.
pub(crate) struct Recent<T> {
    got: Option<(Instant, String, std::sync::Arc<T>)>,
    /// On its way from a thread, and what for (see `aside`).
    making: Option<(String, std::sync::mpsc::Receiver<T>)>,
}

impl<T> Default for Recent<T> {
    fn default() -> Self {
        Self {
            got: None,
            making: None,
        }
    }
}

impl<T> Recent<T> {
    /// The kept value while it is younger than `ttl` and made for `key`; else made again.
    pub(crate) fn get(
        &mut self,
        key: &str,
        ttl: Duration,
        make: impl FnOnce() -> T,
    ) -> std::sync::Arc<T> {
        match &self.got {
            Some((at, k, v)) if k == key && at.elapsed() < ttl => v.clone(),
            _ => {
                let v = std::sync::Arc::new(make());
                self.got = Some((Instant::now(), key.to_string(), v.clone()));
                v
            }
        }
    }

    /// `get` for what takes long to make: made on a thread, the window showing what it had
    /// for `key` until then (None: nothing yet).
    pub(crate) fn aside(
        &mut self,
        key: &str,
        ttl: Duration,
        ctx: &egui::Context,
        make: impl FnOnce() -> T + Send + 'static,
    ) -> Option<std::sync::Arc<T>>
    where
        T: Send + 'static,
    {
        if cfg!(test) {
            return Some(self.get(key, ttl, make));
        }
        if let Some((k, rx)) = &self.making {
            match rx.try_recv() {
                Ok(v) => {
                    self.got = Some((Instant::now(), k.clone(), std::sync::Arc::new(v)));
                    self.making = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.making = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        let had = self.got.as_ref().filter(|(_, k, _)| k == key);
        let fresh = had.is_some_and(|(at, ..)| at.elapsed() < ttl);
        if !fresh && self.making.is_none() {
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = ctx.clone();
            crate::aside::spawn("side-window", move || {
                let _ = tx.send(make());
                ctx.request_repaint();
            });
            self.making = Some((key.to_string(), rx));
        }
        had.map(|(_, _, v)| v.clone())
    }

    /// What is kept now, however old.
    #[cfg(test)]
    pub(crate) fn peek(&self) -> Option<&T> {
        self.got.as_ref().map(|g| &*g.2)
    }

    /// Made again on the next look (what it came from just changed).
    pub(crate) fn clear(&mut self) {
        self.got = None;
        self.making = None;
    }
}

/// The values the side windows keep for a moment (see `Recent`).
#[derive(Default)]
pub(crate) struct Seen {
    pub(crate) versions: Recent<Vec<std::sync::Arc<crate::versions::Version>>>,
    pub(crate) version_now: Recent<String>,
    pub(crate) version_diff: Recent<Vec<String>>,
    pub(crate) suite_runs: Recent<Vec<Vec<crate::evals::SuiteRun>>>,
    /// Per knowledge base: (files, chunks, model) of its index, if it has one.
    pub(crate) kb_counts: Recent<Vec<crate::knowledge::Counts>>,
}

#[derive(Clone, Debug)]
pub(crate) struct TextMenu {
    pub(crate) field: egui::Id,
    pub(crate) at: egui::Pos2,
    /// The field's whole text (copied when nothing is selected).
    pub(crate) text: String,
    /// Password fields allow only paste and select-all.
    pub(crate) secret: bool,
    /// The selection to act on (kept from before the right press).
    pub(crate) sel: Option<egui::text::CCursorRange>,
    /// Frame it opened in: the press that opened it must not close it.
    pub(crate) opened: u64,
}

/// A blueprint request in flight, kept to send it again once when its answer is unusable.
pub(crate) struct BlueprintRequest {
    pub(crate) desc: String,
    pub(crate) prompt: String,
    pub(crate) system: String,
    pub(crate) skills: Vec<String>,
    pub(crate) max_tokens: u32,
    pub(crate) env: crate::blueprint::PlanEnv,
    pub(crate) retried: bool,
}

/// A plan shown before it goes on the canvas: nodes can be left out and edited.
pub(crate) struct BlueprintPreview {
    /// One for each plan: its boxes are its own. A revised plan that came while the keyboard
    /// was in one got the plan before back with Ctrl+Z.
    pub(crate) serial: u64,
    /// The description it was made from (sent again with a revision request).
    pub(crate) desc: String,
    pub(crate) plan: crate::blueprint::BlueprintPlan,
    pub(crate) keep: Vec<bool>,
    pub(crate) env: crate::blueprint::PlanEnv,
    /// The instructions and skills it was planned under (a revision asks under the same).
    pub(crate) system: String,
    pub(crate) skills: Vec<String>,
    /// It came from a file, or changes one that did: somebody else may have written it.
    pub(crate) foreign: bool,
}

/// How often the autosave writes while a batch runs.
pub(crate) const AUTOSAVE_IN_RUN: Duration = Duration::from_secs(5);
/// The longest it waits for a canvas whose writes are slow.
pub(crate) const AUTOSAVE_IN_RUN_MAX: Duration = Duration::from_secs(60);
/// The same outside a run, for a change and for a move of the view alone.
const AUTOSAVE_EDIT: Duration = Duration::from_millis(500);
const AUTOSAVE_EDIT_MAX: Duration = Duration::from_secs(15);
const AUTOSAVE_VIEW: Duration = Duration::from_secs(3);

/// Bytes of text from which "save" writes the document on a thread of its own.
const SAVE_ASIDE_FROM: usize = 1 << 20;

/// Most undo steps, how much text they may hold together, and the steps kept whatever
/// they hold.
const UNDO_STEPS: usize = 50;
const UNDO_BYTES: usize = 200 << 20;
const UNDO_KEPT: usize = 5;

/// What writing a document file came to: where a newer build's file was kept.
type DocWritten = Result<Option<std::path::PathBuf>, String>;

/// A document file being written, and what to put back should it fail.
pub(crate) struct DocSave {
    path: std::path::PathBuf,
    /// The file the document had before.
    before: String,
    /// The id the document goes on under once it is written. Taken on before, the
    /// conversation was looked for under it while the file was being written, and a version
    /// kept meanwhile left the history behind (12-27, A7).
    new_id: Option<String>,
    /// All of it is this app's own (see `writes_back_held_files`).
    own: bool,
    /// The app's copy had changes to write too.
    was_dirty: bool,
    done: Option<std::sync::mpsc::Receiver<DocWritten>>,
    /// Asked for once more meanwhile.
    again: bool,
}

/// Snapshot for undoing structural changes (excludes text typing).
#[derive(Clone)]
pub(crate) struct UndoSnap {
    pub(crate) nodes: SnapNodes,
    pub(crate) next_id: usize,
    pub(crate) groups: Vec<crate::node::CanvasGroup>,
    pub(crate) notes: Vec<crate::node::CanvasNote>,
    /// Run variables, put back only when undoing a document swap (editing them is not an
    /// undo step).
    pub(crate) vars: Vec<crate::store::RunVar>,
    /// Whether that canvas was untrusted (put back with the variables).
    pub(crate) untrusted: bool,
    /// The document's id and suites (put back with the variables).
    pub(crate) extras: std::sync::Arc<crate::versions::DocExtras>,
    /// Taken right before another document replaced this one. Node ids restart per document,
    /// so nothing live may be matched against this snapshot by id.
    pub(crate) doc_swap: bool,
    /// The step changed the run variables too (a version put back): undo and redo put
    /// them back. Otherwise Ctrl+Z gave back the old cards and left the version's values.
    pub(crate) with_vars: bool,
    /// With a document swap: which file the replaced canvas was, so undoing an "open"
    /// does not leave Ctrl+S writing the old canvas into the newly opened file.
    pub(crate) doc_file: Option<DocFile>,
}

/// The document file a canvas belongs to: where Ctrl+S writes, whether the file lags the
/// canvas, and what opening it took away.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct DocFile {
    pub(crate) path: String,
    pub(crate) dirty: bool,
    pub(crate) held: crate::store::DocHeld,
    /// The file as last read or written (see `AppConfig::doc_stamp`).
    pub(crate) stamp: Option<[u64; 2]>,
}

/// The cards of an undo step. Outputs are kept apart and shared with the step before when
/// they did not change: with 50 steps, each long answer used to be copied 50 times. A card
/// that did not change at all is shared with the step before too: copied whole for every
/// step, 50 steps of 5,000 cards with 2 KB prompts took 760 MB.
#[derive(Clone)]
pub(crate) struct SnapNodes {
    /// The cards with `output` and `prev_output` emptied.
    nodes: Vec<std::sync::Arc<PromptNode>>,
    /// Per card, in order: output and earlier output.
    texts: Vec<(std::sync::Arc<str>, Option<std::sync::Arc<str>>)>,
    /// Bytes of text in them that the undo step before does not share (`App::undo_add`).
    alone: usize,
}

impl SnapNodes {
    /// A step of `nodes`, reusing the cards and texts of `prev` (same card id, same
    /// content). The texts are taken out of the cards while each is compared, and put back.
    pub(crate) fn of(nodes: &mut [PromptNode], prev: Option<&SnapNodes>) -> SnapNodes {
        use std::sync::Arc;
        let share = |text: &str, old: Option<&Arc<str>>| -> Arc<str> {
            match old {
                Some(old) if &**old == text => Arc::clone(old),
                _ => Arc::from(text),
            }
        };
        // Found by id: by scan, every step was cards² (12 million looks at 5,000).
        let prev_at: std::collections::HashMap<usize, usize> = prev
            .map(|p| {
                let mut at = std::collections::HashMap::with_capacity(p.nodes.len());
                for (i, n) in p.nodes.iter().enumerate() {
                    at.entry(n.id).or_insert(i);
                }
                at
            })
            .unwrap_or_default();
        let mut kept = Vec::with_capacity(nodes.len());
        let mut texts = Vec::with_capacity(nodes.len());
        for node in nodes.iter_mut() {
            let at = prev_at.get(&node.id).copied();
            let before = at.and_then(|i| prev.map(|p| &p.texts[i]));
            let output = share(&node.output, before.map(|b| &b.0));
            // After a run the earlier answer is the step before's answer: shared with it,
            // not stored a second time.
            let earlier = node.prev_output.as_deref().map(|t| match before {
                Some(b) if &*b.0 == t => Arc::clone(&b.0),
                _ => share(t, before.and_then(|b| b.1.as_ref())),
            });
            texts.push((output, earlier));
            let out = std::mem::take(&mut node.output);
            let prev_out = node.prev_output.take();
            let card = match at.and_then(|i| prev.map(|p| &p.nodes[i])) {
                Some(old) if **old == *node => Arc::clone(old),
                _ => Arc::new(node.clone()),
            };
            node.output = out;
            node.prev_output = prev_out;
            kept.push(card);
        }
        SnapNodes {
            nodes: kept,
            texts,
            alone: 0,
        }
    }

    /// Bytes of text these cards hold that `prev`'s do not hold already.
    fn bytes_beside(&self, prev: Option<&SnapNodes>) -> usize {
        use std::sync::Arc;
        // Mostly the same cards in the same places; looked up only where they are not.
        let mut by_id: Option<HashMap<usize, usize>> = None;
        let mut total = 0;
        for (i, (card, (output, earlier))) in self.nodes.iter().zip(&self.texts).enumerate() {
            let at = prev.and_then(|p| match p.nodes.get(i) {
                Some(n) if n.id == card.id => Some(i),
                _ => by_id
                    .get_or_insert_with(|| {
                        p.nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect()
                    })
                    .get(&card.id)
                    .copied(),
            });
            let old = at.zip(prev).map(|(i, p)| (&p.nodes[i], &p.texts[i]));
            let held = |text: &Arc<str>| {
                old.is_some_and(|(_, (o, e))| {
                    Arc::ptr_eq(o, text) || e.as_ref().is_some_and(|e| Arc::ptr_eq(e, text))
                })
            };
            if !held(output) {
                total += output.len();
            }
            if let Some(e) = earlier.as_ref().filter(|e| !held(e)) {
                total += e.len();
            }
            if !old.is_some_and(|(n, _)| Arc::ptr_eq(n, card)) {
                total += std::mem::size_of::<PromptNode>() + card.prompt.len();
            }
        }
        total
    }

    /// Whether `nodes` are these cards, outputs and all.
    pub(crate) fn same_cards(&self, nodes: &mut [PromptNode]) -> bool {
        if self.nodes.len() != nodes.len() {
            return false;
        }
        let cards = self.nodes.iter().zip(&self.texts);
        cards
            .zip(nodes.iter_mut())
            .all(|((old, (output, earlier)), node)| {
                if node.output != **output || node.prev_output.as_deref() != earlier.as_deref() {
                    return false;
                }
                let out = std::mem::take(&mut node.output);
                let prev_out = node.prev_output.take();
                let same = **old == *node;
                node.output = out;
                node.prev_output = prev_out;
                same
            })
    }

    /// What may name a made picture or sound in these cards: their answers and their
    /// pictures' paths. A text shared with a step read before (`seen`) is not given again.
    pub(crate) fn texts_into(
        &self,
        seen: &mut std::collections::HashSet<*const u8>,
        out: &mut Vec<std::sync::Arc<str>>,
    ) {
        let answers = self
            .texts
            .iter()
            .flat_map(|(o, p)| std::iter::once(o).chain(p));
        for text in answers.filter(|t| !t.is_empty()) {
            if seen.insert(text.as_ptr()) {
                out.push(text.clone());
            }
        }
        for n in &self.nodes {
            let files = [&n.image_path, &n.audio_path, &n.form_file];
            for path in files.into_iter().flatten().chain(&n.attachments) {
                out.push(path.as_str().into());
            }
        }
    }

    /// The cards as they were, texts back in place.
    pub(crate) fn into_nodes(self) -> Vec<PromptNode> {
        self.nodes
            .into_iter()
            .zip(self.texts)
            .map(|(n, (output, earlier))| {
                let mut n = std::sync::Arc::try_unwrap(n).unwrap_or_else(|a| (*a).clone());
                n.output = output.to_string();
                n.prev_output = earlier.map(|t| t.to_string());
                n
            })
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn text_of(&self, id: usize) -> Option<&std::sync::Arc<str>> {
        let i = self.nodes.iter().position(|n| n.id == id)?;
        Some(&self.texts[i].0)
    }

    #[cfg(test)]
    pub(crate) fn card(&self, id: usize) -> Option<&std::sync::Arc<PromptNode>> {
        self.nodes.iter().find(|n| n.id == id)
    }
}

/// Batch run state machine. Tracks the start-progress-finish flow of the whole run
/// in one place, regardless of individual job success or failure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum BatchScope {
    /// All ON nodes.
    All,
    /// Only the selected nodes.
    Selected,
    /// One prompt on several providers plus the judge that scores them: every node whose
    /// inputs are done starts at once.
    Compare,
}

/// The tabs of the settings window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SettingsTab {
    /// Provider, model, API key, presets.
    Model,
    /// Batch limits, budget, safety.
    Run,
    /// What waits for a person, and what may answer itself.
    Approvals,
    /// Web search, crawling, file folders, system output.
    WebFiles,
    /// Knowledge bases and skills.
    Knowledge,
    /// Result alarms and OpenTelemetry.
    Alerts,
    /// MCP servers and the canvas server.
    Mcp,
    /// Language, theme, image size.
    View,
}

impl SettingsTab {
    pub(crate) const ALL: [SettingsTab; 8] = [
        Self::Model,
        Self::Run,
        Self::Approvals,
        Self::WebFiles,
        Self::Knowledge,
        Self::Alerts,
        Self::Mcp,
        Self::View,
    ];

    pub(crate) fn label(self, lang: crate::i18n::Lang) -> &'static str {
        use crate::i18n::t;
        match self {
            Self::Model => t(lang, "모델·키"),
            Self::Run => t(lang, "실행·예산"),
            Self::Approvals => t(lang, "사용자 승인"),
            Self::WebFiles => t(lang, "웹·파일"),
            Self::Knowledge => t(lang, "지식·스킬"),
            Self::Alerts => t(lang, "알림·연동"),
            Self::Mcp => t(lang, "MCP 연결"),
            Self::View => t(lang, "화면"),
        }
    }
}

/// One context-menu action on a link. Relative to the src→dst edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LinkMenuAction {
    /// Unlinks this edge.
    Unlink { src: usize, dst: usize },
    /// Links the reverse direction to make it bidirectional.
    MakeMutual { src: usize, dst: usize },
    /// Unlinks the reverse direction to restore one-way.
    MakeSingle { src: usize, dst: usize },
    /// Runs the node at one end.
    Run(usize),
    /// Labels the link with one of the source branch node's branches (None: always).
    SetBranch {
        src: usize,
        dst: usize,
        branch: Option<usize>,
    },
    /// Makes the link an error path (delivers only when the source failed), or a plain one.
    SetErrorPath { src: usize, dst: usize, on: bool },
}

/// One menu item row. The view renders it; `apply_link_menu` executes it.
#[derive(Clone, Debug)]
pub(crate) struct LinkMenuItem {
    pub(crate) label: String,
    pub(crate) enabled: bool,
    pub(crate) tip: Option<String>,
    pub(crate) action: LinkMenuAction,
}

/// Menu row: item or separator.
#[derive(Clone, Debug)]
pub(crate) enum LinkMenuRow {
    Item(LinkMenuItem),
    Sep,
}

#[derive(Clone, PartialEq)]
pub(crate) enum BatchState {
    /// Not running.
    Idle,
    /// Running. queue=all targets, done=finished (success+failure), failed=failed ones.
    Running {
        queue: Vec<usize>,
        done: Vec<usize>,
        failed: Vec<usize>,
        scope: BatchScope,
    },
}

impl BatchState {
    pub(crate) fn is_active(&self) -> bool {
        matches!(self, BatchState::Running { .. })
    }
    pub(crate) fn queue(&self) -> &[usize] {
        match self {
            BatchState::Idle => &[],
            BatchState::Running { queue, .. } => queue,
        }
    }
    /// Nodes this batch already finished (success or failure).
    pub(crate) fn done(&self) -> &[usize] {
        match self {
            BatchState::Idle => &[],
            BatchState::Running { done, .. } => done,
        }
    }
    pub(crate) fn done_count(&self) -> usize {
        match self {
            BatchState::Idle => 0,
            BatchState::Running { done, .. } => done.len(),
        }
    }
    #[cfg(test)]
    pub(crate) fn failed_count(&self) -> usize {
        match self {
            BatchState::Idle => 0,
            BatchState::Running { failed, .. } => failed.len(),
        }
    }
    pub(crate) fn scope(&self) -> BatchScope {
        match self {
            BatchState::Idle => BatchScope::All,
            BatchState::Running { scope, .. } => *scope,
        }
    }
}

/// `want` (or `want (2)`, `want (3)`, …) not yet used by a preset.
pub(crate) fn unique_preset_name(presets: &[crate::store::UserPreset], want: &str) -> String {
    let base = if want.trim().is_empty() {
        "프리셋"
    } else {
        want.trim()
    };
    let mut name = base.to_string();
    let mut n = 2;
    while presets.iter().any(|p| p.name == name) {
        name = format!("{base} ({n})");
        n += 1;
    }
    name
}

/// Current unix time in seconds. For timestamp records.
pub(crate) fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// View mode of the standalone live-results window.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum ResultsWinMode {
    /// Per-node output list.
    #[default]
    PerNode,
    /// Combined full output.
    Combined,
}

/// Per-node filter of the standalone live-results window.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum ResultsWinFilter {
    /// All.
    #[default]
    All,
    /// Only running ones.
    Running,
    /// Only errors.
    Errors,
}

/// An MCP skill's SKILL.md read after approval: ((name, server), whether it was approved
/// before and is only read again, text or error).
pub(crate) type SkillFetch = ((String, String), bool, Result<String, String>);

pub struct App {
    pub(crate) nodes: Vec<PromptNode>,
    pub(crate) next_id: usize,
    pub(crate) status: String,
    pub(crate) canvas: [f32; 2],
    pub(crate) config: AppConfig,
    /// The web videos asked about, and the one that plays.
    pub(crate) videos: crate::webvideo_ui::Videos,
    /// Session key. Kept in memory only. Never save or serialize it.
    pub(crate) session_key: String,
    /// Session keys of the providers that are not active (memory only, like `session_key`).
    pub(crate) session_keys: HashMap<crate::store::Provider, String>,
    /// Providers the last refused start had no key for: the key tab offers a box for each.
    pub(crate) key_missing: Vec<crate::store::Provider>,
    pub(crate) show_settings: bool,
    pub(crate) settings_tab: SettingsTab,
    /// The next settings frame puts the cursor in the API key box.
    pub(crate) focus_key_field: bool,
    pub(crate) pending: HashMap<usize, PendingJob>,
    pub(crate) linking: Option<usize>,
    pub(crate) was_down: bool,
    /// The main window had the keyboard last frame (see the canvas clipboard).
    pub(crate) window_focused: bool,
    /// Point pressed on a port (for drag detection).
    pub(crate) press_pos: Option<egui::Pos2>,
    /// Two-step delete confirm: (node id, first-click time).
    pub(crate) confirm_delete: Option<(usize, Instant)>,
    /// Id of the node whose title is being edited.
    pub(crate) editing_title: Option<usize>,
    /// Requests focus once right after entering title edit.
    pub(crate) title_focus_pending: bool,
    /// Set of node ids with unsaved changes.
    pub(crate) touched: std::collections::HashSet<usize>,
    /// The cards the last autosave wrote, while a batch runs (see `autosave`).
    pub(crate) autosave_cards: Option<SnapNodes>,
    /// Autosaves started: what was kept changed since a number was seen.
    pub(crate) save_gen: u64,
    /// The cards as last taken for an undo step or a save, the texts of which the next one
    /// shares: a press on the canvas right after opening a document or a run copied every
    /// answer (54 ms at 5,000 cards), and the next press did again.
    last_cards: Option<SnapNodes>,
    /// The app's own copy lacks something that is no change to the canvas: where the view
    /// is, which file it is in, the words of an open edit window.
    pub(crate) copy_behind: bool,
    /// The app's own copy could not be written, though the document's file has all of the
    /// canvas: tried again, and asked about before the app closes.
    pub(crate) copy_owed: bool,
    /// The document file being written aside, and the one this session wrote last (as it
    /// was then: nobody else's words are in it).
    doc_save: Option<DocSave>,
    doc_wrote: Option<(std::path::PathBuf, [u64; 2])>,
    /// Closing was called off: why the canvas could not be saved. And: close all the same.
    pub(crate) close_failed: Option<String>,
    pub(crate) close_anyway: bool,
    /// Canvases another took the place of, being written aside.
    pub(crate) keeping: Vec<std::thread::JoinHandle<Result<(), String>>>,
    /// The open edit window's words as last kept (see `App::tend_draft`).
    pub(crate) draft: Option<crate::closing::Draft>,
    /// Node thumbnail texture cache: id -> (path, handle).
    pub(crate) node_textures: crate::nodeimage::NodeImages,
    /// Picture notes' textures, by note id (decoded sharper than a card's).
    pub(crate) note_textures: crate::nodeimage::NodeImages,
    /// Expanded context blocks: (node id, block idx).
    pub(crate) open_ctx: std::collections::HashSet<(usize, usize)>,
    /// Set of node ids showing their previous output.
    pub(crate) prev_open: std::collections::HashSet<usize>,
    /// Two-step output-clear confirm time.
    pub(crate) confirm_clear: Option<Instant>,
    /// Two-step API-reset confirm time.
    pub(crate) confirm_api_reset: Option<Instant>,
    /// Structural-change undo/redo stacks.
    pub(crate) undo: Vec<UndoSnap>,
    pub(crate) redo: Vec<UndoSnap>,
    /// Node search query.
    pub(crate) search: String,
    /// Shows the about window.
    pub(crate) show_about: bool,
    /// Shows the minimap.
    pub(crate) show_minimap: bool,
    /// Last error per MCP server.
    pub(crate) mcp_errors: HashMap<String, String>,
    /// When a server to connect by itself is tried next, by name (see `App::keep_connected`).
    pub(crate) mcp_again: HashMap<String, crate::run::Reconnect>,
    /// Screen rect of the central canvas. Refreshed every frame to keep nodes inside.
    pub(crate) central_rect: Option<[f32; 4]>,
    /// Canvas zoom factor + pan offset (screen px).
    pub(crate) zoom: f32,
    /// Screen rects of in-card scroll areas (prompt input/output fields): node id -> rect list.
    /// Based on the previous frame, so it lags one frame like `last_rect`.
    /// Used for wheel-zoom hit testing; excluded from save/undo.
    pub(crate) scroll_zones: HashMap<usize, Vec<[f32; 4]>>,
    /// Screen rects of per-node output rows in the results window: node id -> rect. For click-to-jump.
    /// Based on the previous frame, so it lags one frame like `last_rect`.
    pub(crate) result_row_rects: HashMap<usize, [f32; 4]>,
    /// Batch run state machine (Idle=waiting, Running=running).
    pub(crate) batch: BatchState,
    pub(crate) results_open: bool,
    /// Fresh-start confirm modal.
    pub(crate) new_confirm_open: bool,
    /// A picked file waiting for "replace this canvas?".
    pub(crate) pending_open: Option<std::path::PathBuf>,
    /// Ctrl+S found the document file changed since this canvas read or wrote it: asks
    /// before writing over it.
    pub(crate) overwrite_confirm: Option<std::path::PathBuf>,
    /// The app's own save file could not be read nor set aside: nothing is written over
    /// it until the person has looked (the reason, for the status line).
    pub(crate) autosave_blocked: Option<String>,
    /// The canvas changed since it was last opened from or saved to `config.doc_path`.
    pub(crate) doc_dirty: bool,
    /// When a plain Esc during a run asked for a second one to cancel it.
    pub(crate) esc_armed: Option<Instant>,
    /// The shortcut list (F1).
    pub(crate) shortcuts_open: bool,
    /// The results being saved as a picture: whether its end was cut, or the error.
    pub(crate) image_save: Option<std::sync::mpsc::Receiver<Result<bool, String>>>,
    /// The canvas being pictured for a file (`canvasshot`), and the picture being written:
    /// the file's name and size, or the error.
    pub(crate) canvas_shot: Option<crate::canvasshot::CanvasShot>,
    pub(crate) canvas_save: Option<CanvasSave>,
    /// This frame is the one pictured: the canvas's overlays are left out of it.
    pub(crate) shooting: bool,
    /// Zoomed far out, the note being typed in, drawn large enough to read (`note_on_screen`).
    pub(crate) note_lens: Option<usize>,
    /// Cells picked in a table (Shift+click or Shift+drag, or the cell left with Esc):
    /// Delete empties them, Ctrl+C and Ctrl+X copy them, Ctrl+V pastes there.
    pub(crate) table_sel: Option<TableSel>,
    /// Tables whose rows grow to their words the next frame they are drawn (a font made
    /// bigger, a line added, a paste): only drawing knows how wide the words are.
    pub(crate) table_fit: Vec<usize>,
    /// Notes' words as they are shown as Markdown, by note.
    pub(crate) note_md: std::collections::HashMap<usize, crate::mdtext::Shown>,
    /// Where a click in words shown so puts the cursor once their box is up: the note, the
    /// place in its text (letters) and where on the screen the click was.
    pub(crate) note_caret: Option<(usize, usize, f32)>,
    /// The same for one row (note, row): the one typed in.
    pub(crate) table_fit_row: Vec<(usize, usize)>,
    /// Tables whose columns are made as wide as their words the next frame they are drawn
    /// (a table from a file or an AI answer).
    pub(crate) table_fit_cols: Vec<usize>,
    /// A letter typed on picked cells began the cell being typed in: the words typed on
    /// in it are the same undo step, not one of their own.
    pub(crate) table_typed: bool,
    /// The keys in force and the keyboard's own screens (palette, leader key, card letters).
    pub(crate) keys: crate::keyui::KeyUi,
    /// Third-party open-source and embedded font notices window.
    pub(crate) notices_open: bool,
    /// It shows the notes on use and privacy, not the licenses.
    pub(crate) notices_use: bool,
    pub(crate) notices_filter: String,
    /// The status message as last drawn, and since when: it fades once old.
    pub(crate) status_seen: String,
    pub(crate) status_at: Instant,
    /// The page of the right side: results, the selected node, AI analysis or sharing.
    pub(crate) results_tab: crate::rightpage::RightPage,
    /// Where the right rail starts (its left edge), as last drawn.
    pub(crate) right_rail_left: f32,
    /// The node the tab was last switched for, so a new pick opens its own tab once.
    pub(crate) results_tab_for: Option<usize>,
    /// The node row the results list scrolls to on its next frame.
    pub(crate) scroll_results_to: Option<usize>,
    /// The right page drawn last frame (`None`: folded), to tell when the results come back.
    pub(crate) right_page_shown: Option<crate::rightpage::RightPage>,
    /// Something was selected last frame: letting go of it leaves the node page.
    pub(crate) right_had_selection: bool,
    /// AI answers with an id below this were seen (on the AI page or in its window).
    pub(crate) ai_seen_upto: u64,
    /// Which rows the results list shows (all, failed, running).
    pub(crate) results_filter: crate::cards::ResultsFilter,
    /// Each result row's height last drawn: a row out of sight takes its space without
    /// being laid out (500 rows of answers were laid out every frame).
    pub(crate) result_heights: HashMap<usize, f32>,
    /// The words looked for in the results, and the nodes that have them.
    pub(crate) results_search: String,
    pub(crate) results_found: Option<crate::rightpage::ResultsFound>,
    /// What is being written to the developer in the About window, and whether its field is
    /// open. Kept until the app closes: a mail program that never came up lost nothing.
    pub(crate) feedback: String,
    pub(crate) feedback_open: bool,
    /// A file being read aside, to be opened when it is there.
    pub(crate) opening: Option<Opening>,
    /// Text files dropped on the canvas, being read (see `App::drop_text_file`).
    pub(crate) text_drops: Vec<TextDrop>,
    /// Heights of the blueprint preview's rows last drawn, by row (see
    /// `blueprint_preview_ui`).
    pub(crate) blueprint_row_heights: HashMap<usize, f32>,
    /// The next menu frame opens the node section and puts the cursor in its search box.
    pub(crate) focus_search: bool,
    /// The page open beside the menu's icon rail; `None` folds it away.
    pub(crate) menu_page: Option<crate::menupage::MenuPage>,
    /// The inspector section a chip led to, opened and scrolled to on the next frame.
    pub(crate) insp_jump: Option<&'static str>,
    /// The language the installed fonts were chosen for: a change reinstalls them.
    pub(crate) fonts_lang: Option<crate::i18n::Lang>,
    /// The link under the pointer (source, target, input index): where the unlink mark goes.
    pub(crate) hot_link: Option<(usize, usize, usize)>,
    /// The canvas background's layer and clip, for drawing links and ports after the cards.
    pub(crate) canvas_layer: Option<(eframe::egui::LayerId, eframe::egui::Rect)>,
    /// Group title bars of this frame, painted over the links (fill, lines, then names).
    pub(crate) group_bars: Vec<crate::cards::GroupBar>,
    /// Overview tiles painted this frame on the canvas layer: (layer, first shape, end).
    pub(crate) tiles_painted: Option<(eframe::egui::LayerId, usize, usize)>,
    /// The window title last sent, so it is sent again only when it changes.
    pub(crate) shown_title: String,
    pub(crate) file_dialogs: crate::filedialog::FileDialogs,
    /// The selected save node's form, as last looked at.
    pub(crate) form_seen: crate::formcheck::FormLook,
    pub(crate) autosaver: crate::store::AutosaveWorker,
    /// Click-edited settings as they were when the pointer went down.
    pub(crate) press_fields: Vec<(usize, crate::node::NodeFields)>,
    /// The box the keyboard is in and the cards' settings when it went there, until a step
    /// is made: a number typed in a settings box makes one too.
    pub(crate) key_fields: Option<(egui::Id, Vec<(usize, crate::node::NodeFields)>)>,
    pub(crate) raise_output_window: bool,
    pub(crate) raise_results_window: bool,
    /// State from when a text field got focus; becomes an undo step on the first change.
    pub(crate) focus_snap: Option<UndoSnap>,
    /// Card to center again after this many more frames (its size changes with the zoom).
    pub(crate) refocus: Option<(usize, u8)>,
    /// A knowledge base or suite name being typed ("kb"/"suite", its place, the name it
    /// had): the rename is carried out once, when the field is left.
    pub(crate) name_edit: Option<(&'static str, usize, String)>,
    /// A remove button pressed once ("kb"/"suite", its place): the next press removes.
    pub(crate) confirm_remove: Option<(&'static str, usize)>,
    /// Overflowing sticky notes this frame, for wheel handling.
    pub(crate) note_zones: Vec<[f32; 4]>,
    /// Cards laid out last frame, to tell which ones just came back on screen.
    pub(crate) shown_cards: HashSet<usize>,
    /// Full-text window for the combined results.
    pub(crate) show_combined_zoom: bool,
    /// Standalone live-results window (OS window).
    pub(crate) show_results_window: bool,
    /// View mode of the standalone window.
    pub(crate) results_win_mode: ResultsWinMode,
    /// Per-node filter of the standalone window.
    pub(crate) results_win_filter: ResultsWinFilter,
    /// Auto-scroll of the standalone window.
    pub(crate) results_win_follow: bool,
    /// Word wrap of the standalone window.
    pub(crate) results_win_wrap: bool,
    /// Node id shown in the node-output standalone window (OS window).
    pub(crate) output_window: Option<usize>,
    /// The window an output or a draft is corrected in (OS window).
    pub(crate) edit_win: Option<crate::editwin::EditWin>,
    /// Drag/resize gesture start: (pinned ids, already-overlapping neighbor ids).
    /// Kept in memory only so drop resolves just the newly created overlaps.
    pub(crate) drop_baseline: Option<(Vec<usize>, Vec<usize>)>,
    /// Selected nodes shown in the right detail panel. View state, excluded from save/undo.
    pub(crate) selected: HashSet<usize>,
    /// Screen rects of overlays (modals, minimap) that block wheel zoom. Previous-frame basis.
    pub(crate) overlay_rects: Vec<[f32; 4]>,
    /// Overlay rects collected this frame. Moved to overlay_rects at frame end.
    pub(crate) overlay_staging: Vec<[f32; 4]>,
    /// The minimap's rect among the overlays (last frame, and this frame's so far): it
    /// keeps the wheel from the canvas, but it is no window, and keys over it are the
    /// canvas's.
    pub(crate) minimap_rect: Option<[f32; 4]>,
    pub(crate) minimap_staging: Option<[f32; 4]>,
    /// The zoom bar's rect, staged like the minimap's: it takes the wheel, not the keys.
    pub(crate) zoom_bar_rect: Option<[f32; 4]>,
    pub(crate) zoom_bar_staging: Option<[f32; 4]>,
    /// Box-selection start point (screen coords). Some only during Shift+drag.
    pub(crate) band_start: Option<[f32; 2]>,
    /// Whether Shift was held when box selection started. Used for additivity on release.
    pub(crate) band_additive: bool,
    /// Two-step multi-delete confirm: (selected id list, first Delete time).
    pub(crate) confirm_multi_delete: Option<(Vec<usize>, Instant)>,
    pub(crate) test_job: Option<PendingJob>,
    pub(crate) test_status: String,
    /// Blueprint (prompt-to-nodes) input + job status. Not saved.
    pub(crate) blueprint_open: bool,
    pub(crate) blueprint_text: String,
    pub(crate) blueprint_job: Option<PendingJob>,
    pub(crate) blueprint_status: String,
    /// Nodes to make: None lets the model decide, Some(n) asks for exactly n (no upper limit).
    pub(crate) blueprint_count: Option<usize>,
    /// A plan of more than `blueprint::BATCH_NODES` nodes, built over several requests.
    pub(crate) blueprint_batch: Option<crate::blueprint::BlueprintBatch>,
    /// The single request in flight: sent again once, with the reason, if its answer fails.
    pub(crate) blueprint_last: Option<BlueprintRequest>,
    /// A finished plan waiting to be checked, edited and added to the canvas.
    pub(crate) blueprint_preview: Option<BlueprintPreview>,
    /// What to change in the plan (revision request).
    pub(crate) blueprint_feedback: String,
    /// Wrap the created nodes in a group frame.
    pub(crate) blueprint_group: bool,
    /// Run the created nodes right after adding them.
    pub(crate) blueprint_run_after: bool,
    /// The cards of the canvas that the new nodes may read and feed into.
    pub(crate) blueprint_joins: Vec<usize>,
    /// The AI and model the plan is made with. None: the app's own.
    pub(crate) blueprint_ai: Option<(crate::store::Provider, String)>,
    /// Saved plans (loaded when the window opens) and the name for the next save.
    pub(crate) blueprint_lib: Option<Vec<crate::blueprint::SavedBlueprint>>,
    pub(crate) blueprint_save_name: String,
    /// Alarm delivery job + last result. View state, not saved.
    pub(crate) alarm_job: Option<PendingJob>,
    pub(crate) alarm_status: String,
    /// Alarms raised while one was still sending; sent in order afterwards.
    pub(crate) alarm_queue: std::collections::VecDeque<String>,
    pub(crate) mcp: McpManager,
    pub(crate) servers: Vec<McpServerConfig>,
    pub(crate) mcp_tools: Vec<McpTool>,
    /// The environment variables of this PC with keys in them (`mcp::keys_in_env`), looked up
    /// once: they do not change while the app runs.
    pub(crate) env_keys: std::cell::OnceCell<Vec<String>>,
    pub(crate) mcp_status: String,
    /// Connects in flight, by server name. Spawning and the handshake can take up to the
    /// MCP timeout, so they run on a worker instead of freezing the window.
    pub(crate) mcp_connecting: HashMap<String, mpsc::Receiver<crate::run::McpConnectResult>>,
    /// Tool-list refresh in flight: (servers asked, tools, failures).
    pub(crate) tools_job: Option<mpsc::Receiver<crate::run::ToolsRefresh>>,
    pub(crate) new_srv_name: String,
    pub(crate) new_srv_cmd: String,
    pub(crate) new_srv_args: String,
    /// Bearer token typed for a new remote MCP server.
    pub(crate) new_srv_auth: String,
    pub(crate) tool_menu_for: Option<usize>,
    pub(crate) tool_server: String,
    pub(crate) tool_name: String,
    pub(crate) tool_args: String,
    /// Set of node ids with the input-link "＋ 추가" list expanded. View state, not saved.
    pub(crate) link_add_open: HashSet<usize>,
    /// What the open "＋" lists are narrowed to (by title), per card. View state.
    pub(crate) link_add_query: HashMap<usize, String>,
    /// Model names used for runs (latest 10). Session-only.
    pub(crate) model_history: Vec<String>,
    pub(crate) dirty: bool,
    pub(crate) last_save: Instant,
    /// Theme last pushed into egui's style. `update` re-applies when the config differs
    /// (after restore, import, or a settings change).
    pub(crate) applied_theme: Option<crate::theme::Theme>,
    /// Whether a text field had keyboard focus at the end of the previous frame.
    /// egui drops focus on Esc before `update` runs, so this frame alone can't tell.
    pub(crate) typing_prev: bool,
    /// Whether a widget was being dragged at the end of the previous frame.
    pub(crate) dragging_prev: bool,
    /// A right click waiting to copy the text under it (see `copytext`).
    pub(crate) copy_probe: Option<crate::copytext::CopyProbe>,
    /// Set when the document is replaced; `update` clears egui's per-widget memory once.
    pub(crate) reset_ui_memory: bool,
    /// After seeding samples: put the canvas origin at the visible canvas corner once the
    /// canvas rect is known.
    pub(crate) frame_view_pending: bool,
    /// "Run all" schedule editor expanded under the button. View state, not saved.
    pub(crate) sched_open: bool,
    /// Last copied nodes (JSON), for the canvas menu's "paste" (the OS clipboard is read
    /// only through Ctrl+V).
    pub(crate) clip: Option<String>,
    /// The copied cards came from an untrusted canvas: pasting them is not "my own copy".
    pub(crate) clip_untrusted: bool,
    /// The copied cards with the paths their text leaves out: a paste into this app has them.
    pub(crate) clip_nodes: Vec<PromptNode>,
    pub(crate) clip_notes: Vec<crate::node::CanvasNote>,
    /// Canvas point where the canvas context menu was opened.
    pub(crate) menu_at: Option<[f32; 2]>,
    /// Group frames (saved with the document, part of undo).
    pub(crate) groups: Vec<crate::node::CanvasGroup>,
    /// Group whose title is being edited.
    pub(crate) group_edit: Option<usize>,
    /// This frame's right click already did its job (ended link mode, or closed a menu):
    /// it opens no menu and changes no selection.
    pub(crate) right_click_spent: bool,
    /// Node whose memo box opens and takes the keyboard (node menu "edit memo"), and how
    /// many frames it has waited (a box that never appears does not keep the request).
    pub(crate) memo_focus: Option<usize>,
    pub(crate) memo_focus_wait: u8,
    pub(crate) note_focus_wait: u8,
    /// Sticky notes on the canvas (saved with the document, part of undo).
    pub(crate) notes: Vec<crate::node::CanvasNote>,
    /// Run variables of this canvas (`{{var.name}}`).
    pub(crate) vars: Vec<crate::store::RunVar>,
    /// This canvas came from elsewhere and nobody here trusted it yet: acting nodes ask
    /// once before they run (saved with the document).
    pub(crate) untrusted: bool,
    /// The document's id (whose versions are whose) and evaluation suites.
    pub(crate) extras: crate::versions::DocExtras,
    /// A suite running row by row, and the windows of suites and versions.
    pub(crate) suite_drive: Option<crate::suiteapp::SuiteDrive>,
    pub(crate) suites_open: bool,
    pub(crate) versions_open: bool,
    /// Files and copies to go back to, and what was missed.
    pub(crate) ways: crate::recent::Ways,
    pub(crate) version_pick: Option<String>,
    pub(crate) seen: Seen,
    /// Retries, reuse, run records, resume and file watching around the batch.
    pub(crate) runctl: crate::runctl::RunCtl,
    /// A just-added note whose text takes the keyboard.
    pub(crate) note_focus: Option<usize>,
    /// The note picked as a whole (its header, or a picture): what Delete pressed twice
    /// takes out. Never at the same time as picked cards (`settle_note_sel`).
    pub(crate) note_sel: Option<usize>,
    /// Notes picked along with cards, or several of them.
    pub(crate) picked: crate::picked::PickedNotes,
    /// Two-step delete of that note: (note id, first press).
    pub(crate) confirm_note_delete: Option<(usize, Instant)>,
    /// Notes deleted since the last frame: a later note may get their number, and must not
    /// get their text history.
    pub(crate) note_forget: Vec<usize>,
    /// The table cell being typed in: note id, row, column.
    pub(crate) note_cell: Option<(usize, usize, usize)>,
    /// The cell above takes the keyboard on its next frame (just picked, or moved to).
    pub(crate) note_cell_focus: bool,
    /// It was so at the end of the last frame: this one gives it the keyboard, or none will.
    pub(crate) note_cell_due: bool,
    /// The cell above is still the one worked in though its box lost the keyboard: to the
    /// note's bar, or to the menu on its header.
    pub(crate) note_cell_waits: bool,
    /// The note whose font and size bar is showing (it was being typed in).
    pub(crate) note_bar: Option<usize>,
    /// The memo the "text format" window edits, when it is open.
    pub(crate) memo_format: Option<crate::memofont::MemoTarget>,
    pub(crate) memo_fonts: crate::memofont::MemoFonts,
    /// Open right-click menu of a text field, and the field's selection before the click
    /// (a right press moves the cursor, so it is kept from the frame before).
    pub(crate) text_menu: Option<TextMenu>,
    pub(crate) text_sel: Option<(egui::Id, egui::text::CCursorRange)>,
    /// Pre-frame undo snapshot (see `capture_frame_snap`). Cleared every frame.
    pub(crate) frame_snap: Option<UndoSnap>,
    /// Judges waiting for the inputs they sent back: judge id -> inputs still running.
    pub(crate) judge_wait: HashMap<usize, Vec<usize>>,
    /// Tries a judge has sent back so far in its current run.
    pub(crate) judge_rounds: HashMap<usize, u32>,
    /// The input ids a running judge numbered as its candidates.
    pub(crate) judge_candidates: HashMap<usize, Vec<usize>>,
    /// Skills found in the skill folders, and notes from the last scan.
    pub(crate) skills: Vec<crate::skills::Skill>,
    pub(crate) skill_notes: Vec<String>,
    pub(crate) skills_loaded: bool,
    /// Extra blueprint instructions for the next plan (spreading a skill into nodes).
    pub(crate) blueprint_extra: String,
    /// The plan being asked for changes one that came from a file.
    pub(crate) blueprint_foreign: bool,
    /// The window's size and place as last written down (`winkeep`).
    pub(crate) window_kept: Option<String>,
    /// Skill A/B comparisons running: (judge, without-skill node, with-skill node, skill).
    pub(crate) skill_ab: Vec<(usize, usize, usize, String)>,
    /// A background skill job (draft, trigger evaluation, upload) and what it is.
    pub(crate) skill_job: Option<(crate::run::PendingJob, crate::skillapp::SkillJob)>,
    /// Cut answers being gone on with, and the node whose next job is one.
    pub(crate) write_on: HashMap<usize, crate::writeon::WriteOn>,
    pub(crate) write_on_for: Option<usize>,
    /// AI summary / insight / remark / report on the live results (web-grounded).
    pub(crate) live_ai: crate::liveai::LiveAi,
    /// The assistant: its widget and the conversation about this document.
    pub(crate) assist: crate::assist::Assist,
    /// The small window on the desktop that asks and runs with this one out of the way.
    pub(crate) widget: crate::deskwidget::Widget,
    /// Settings' part about the size of made pictures and sounds, and clearing them out.
    pub(crate) tidy: crate::tidy::Tidy,
    /// What the About window knows of the newest release.
    pub(crate) newer: crate::newer::Look,
    /// That release on its way in, and whether the app starts again once it is.
    pub(crate) update: crate::selfupdate::Update,
    pub(crate) update_restart: bool,
    /// It was, and the close it came with waits for an answer.
    pub(crate) restart_held: bool,
    /// The person pressed "get it": it goes in though the switch is off.
    pub(crate) update_asked: bool,
    /// A suite with very many paid calls, or a skill's trigger check, asked for once: a
    /// second press starts it.
    pub(crate) suite_armed: Option<(usize, std::time::Instant)>,
    /// A saved plan whose "delete" was pressed once: a second press does it.
    pub(crate) plan_armed: Option<(String, std::time::Instant)>,
    pub(crate) trigger_armed: Option<(String, std::time::Instant)>,
    /// The exe a test lets it change.
    #[cfg(test)]
    pub(crate) update_exe: Option<std::path::PathBuf>,
    /// The ElevenLabs account's voices being asked for.
    pub(crate) voice_list: crate::speech_ui::VoiceList,
    /// The server a test asks for it.
    #[cfg(test)]
    pub(crate) newer_from: Option<String>,
    /// Goes up with every undo step made, taken or put back: whether a step made earlier is
    /// still the last thing that happened to the canvas.
    pub(crate) undo_serial: u64,
    /// MCP server skills whose SKILL.md is being read after approval.
    pub(crate) mcp_skill_fetch: Vec<std::sync::mpsc::Receiver<SkillFetch>>,
    /// Skill upload waiting for its second click (name, when armed).
    pub(crate) upload_armed: Option<(String, std::time::Instant)>,
    /// Title typed for "save as skill".
    pub(crate) skill_export_title: String,
    /// Result of the last skill evaluation, shown in the skill settings.
    pub(crate) skill_report: String,
    /// Skills offered by connected MCP servers (Skills extension).
    pub(crate) mcp_skills: Vec<crate::skills::Skill>,
    /// Trace the running batch's spans share (OpenTelemetry).
    pub(crate) trace_id: Option<String>,
    /// A knowledge base being counted or built.
    pub(crate) kb_job: Option<crate::kbapp::KbJob>,
    /// Questions MCP servers ask the person mid-call.
    pub(crate) asks: crate::askui::Asks,
    /// What running agents asked to remember, kept when they succeed.
    pub(crate) agent_memory: std::collections::HashMap<usize, crate::memory::Written>,
    pub(crate) memory_open: bool,
    /// Idempotency keys of webhook and MCP runs, with the run each started.
    pub(crate) hook_keys: std::collections::VecDeque<(String, String)>,
    /// Approval nodes an MCP caller was asked about, with the one-time code its answer must
    /// carry back (only plain approval nodes, only when the settings allow it).
    pub(crate) mcp_asks: std::collections::HashMap<usize, String>,
    /// A paid build's count, waiting for the person to start it.
    pub(crate) kb_plan_shown: Option<(String, crate::knowledge::Plan)>,
    /// The running batch's run span: its id and start (Unix ns).
    pub(crate) trace_root: Option<(String, u128)>,
    /// Trace and span ids given to agent jobs at start, so their tool calls can name
    /// their parent.
    pub(crate) span_ids: std::collections::HashMap<usize, (String, String)>,
    /// The canvas MCP server while it is on.
    pub(crate) canvas_server: Option<crate::mcpserve::CanvasServer>,
    /// Why the canvas server could not start (port taken, ...).
    pub(crate) canvas_server_error: String,
    /// Text a running node has streamed so far (shown on its card until it finishes).
    pub(crate) streams: HashMap<usize, std::sync::Arc<std::sync::Mutex<String>>>,
    /// Approval nodes waiting for a person: node id -> (answer channel, editable text).
    pub(crate) approvals: HashMap<usize, crate::run::PendingApproval>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let lang = Lang::default();
        let mut app = Self {
            nodes: Vec::new(),
            next_id: 1,
            status: String::from(t(lang, "노드를 추가하고 실행을 눌러보세요.")),
            canvas: [0.0, 0.0],
            config: AppConfig::default(),
            session_key: String::new(),
            session_keys: HashMap::new(),
            key_missing: Vec::new(),
            show_settings: false,
            settings_tab: SettingsTab::Model,
            focus_key_field: false,
            pending: HashMap::new(),
            linking: None,
            was_down: false,
            window_focused: true,
            press_pos: None,
            confirm_delete: None,
            editing_title: None,
            title_focus_pending: false,
            touched: std::collections::HashSet::new(),
            autosave_cards: None,
            save_gen: 0,
            last_cards: None,
            copy_behind: false,
            copy_owed: false,
            doc_save: None,
            doc_wrote: None,
            close_failed: None,
            close_anyway: false,
            keeping: Vec::new(),
            draft: None,
            node_textures: Default::default(),
            note_textures: crate::nodeimage::NodeImages::with_side(crate::nodeimage::CANVAS_SIDE),
            open_ctx: std::collections::HashSet::new(),
            prev_open: std::collections::HashSet::new(),
            confirm_clear: None,
            confirm_api_reset: None,
            undo: Vec::new(),
            redo: Vec::new(),
            search: String::new(),
            show_about: false,
            show_minimap: true,
            mcp_errors: HashMap::new(),
            mcp_again: HashMap::new(),
            central_rect: None,
            zoom: 1.0,
            scroll_zones: HashMap::new(),
            result_row_rects: HashMap::new(),
            batch: BatchState::Idle,
            results_open: true,
            new_confirm_open: false,
            pending_open: None,
            overwrite_confirm: None,
            autosave_blocked: None,
            doc_dirty: false,
            esc_armed: None,
            hot_link: None,
            shortcuts_open: false,
            image_save: None,
            canvas_shot: None,
            canvas_save: None,
            shooting: false,
            note_lens: None,
            table_sel: None,
            table_fit: Vec::new(),
            note_md: Default::default(),
            note_caret: None,
            table_fit_row: Vec::new(),
            table_fit_cols: Vec::new(),
            table_typed: false,
            keys: crate::keyui::KeyUi::default(),
            notices_open: false,
            notices_use: false,
            notices_filter: String::new(),
            status_seen: String::new(),
            status_at: Instant::now(),
            results_tab: crate::rightpage::RightPage::Results,
            right_rail_left: f32::INFINITY,
            results_tab_for: None,
            scroll_results_to: None,
            right_page_shown: None,
            right_had_selection: false,
            ai_seen_upto: 0,
            results_filter: crate::cards::ResultsFilter::All,
            result_heights: HashMap::new(),
            results_search: String::new(),
            results_found: None,
            feedback: String::new(),
            feedback_open: false,
            opening: None,
            text_drops: Vec::new(),
            blueprint_row_heights: HashMap::new(),
            focus_search: false,
            menu_page: Some(crate::menupage::MenuPage::Run),
            insp_jump: None,
            fonts_lang: None,
            canvas_layer: None,
            group_bars: Vec::new(),
            tiles_painted: None,
            shown_title: String::new(),
            file_dialogs: Default::default(),
            videos: Default::default(),
            form_seen: Default::default(),
            autosaver: Default::default(),
            press_fields: Vec::new(),
            key_fields: None,
            raise_output_window: false,
            raise_results_window: false,
            focus_snap: None,
            refocus: None,
            name_edit: None,
            confirm_remove: None,
            note_zones: Vec::new(),
            shown_cards: HashSet::new(),
            show_combined_zoom: false,
            show_results_window: false,
            results_win_mode: ResultsWinMode::default(),
            results_win_filter: ResultsWinFilter::default(),
            results_win_follow: true,
            results_win_wrap: true,
            output_window: None,
            edit_win: None,
            drop_baseline: None,
            selected: HashSet::new(),
            overlay_rects: Vec::new(),
            overlay_staging: Vec::new(),
            minimap_rect: None,
            minimap_staging: None,
            zoom_bar_rect: None,
            zoom_bar_staging: None,
            band_start: None,
            band_additive: false,
            confirm_multi_delete: None,
            test_job: None,
            test_status: String::new(),
            blueprint_open: false,
            blueprint_text: String::new(),
            blueprint_job: None,
            blueprint_status: String::new(),
            blueprint_count: None,
            blueprint_batch: None,
            blueprint_last: None,
            blueprint_preview: None,
            blueprint_feedback: String::new(),
            blueprint_group: true,
            blueprint_run_after: false,
            blueprint_joins: Vec::new(),
            blueprint_ai: None,
            blueprint_lib: None,
            blueprint_save_name: String::new(),
            alarm_job: None,
            alarm_status: String::new(),
            alarm_queue: std::collections::VecDeque::new(),
            mcp: McpManager::default(),
            servers: Vec::new(),
            mcp_tools: Vec::new(),
            env_keys: Default::default(),
            mcp_status: String::new(),
            mcp_connecting: HashMap::new(),
            tools_job: None,
            new_srv_name: String::new(),
            new_srv_cmd: String::new(),
            new_srv_args: String::new(),
            new_srv_auth: String::new(),
            tool_menu_for: None,
            tool_server: String::new(),
            tool_name: String::new(),
            tool_args: String::from("{}"),
            link_add_open: HashSet::new(),
            link_add_query: HashMap::new(),
            model_history: Vec::new(),
            dirty: false,
            last_save: Instant::now(),
            applied_theme: None,
            typing_prev: false,
            dragging_prev: false,
            copy_probe: None,
            reset_ui_memory: false,
            frame_view_pending: false,
            sched_open: false,
            clip: None,
            clip_untrusted: false,
            clip_nodes: Vec::new(),
            clip_notes: Vec::new(),
            picked: Default::default(),
            menu_at: None,
            groups: Vec::new(),
            group_edit: None,
            right_click_spent: false,
            memo_focus: None,
            memo_focus_wait: 0,
            note_focus_wait: 0,
            notes: Vec::new(),
            vars: Vec::new(),
            untrusted: false,
            extras: crate::versions::DocExtras {
                doc_id: crate::versions::new_doc_id(),
                ..Default::default()
            },
            suite_drive: None,
            suites_open: false,
            versions_open: false,
            ways: Default::default(),
            version_pick: None,
            seen: Seen::default(),
            runctl: Default::default(),
            note_focus: None,
            note_sel: None,
            confirm_note_delete: None,
            note_forget: Vec::new(),
            note_cell: None,
            note_cell_focus: false,
            note_cell_due: false,
            note_cell_waits: false,
            note_bar: None,
            memo_format: None,
            memo_fonts: Default::default(),
            text_menu: None,
            text_sel: None,
            frame_snap: None,
            judge_wait: HashMap::new(),
            judge_rounds: HashMap::new(),
            judge_candidates: HashMap::new(),
            approvals: HashMap::new(),
            streams: HashMap::new(),
            canvas_server: None,
            trace_id: None,
            trace_root: None,
            kb_job: None,
            tidy: Default::default(),
            newer: Default::default(),
            update: Default::default(),
            update_restart: false,
            restart_held: false,
            update_asked: false,
            suite_armed: None,
            plan_armed: None,
            trigger_armed: None,
            #[cfg(test)]
            update_exe: None,
            voice_list: Default::default(),
            #[cfg(test)]
            newer_from: None,
            asks: Default::default(),
            agent_memory: Default::default(),
            memory_open: false,
            hook_keys: Default::default(),
            mcp_asks: Default::default(),
            kb_plan_shown: None,
            span_ids: Default::default(),
            skills: Vec::new(),
            skill_notes: Vec::new(),
            skills_loaded: false,
            mcp_skills: Vec::new(),
            blueprint_extra: String::new(),
            blueprint_foreign: false,
            window_kept: crate::winkeep::last(cc.storage),
            skill_ab: Vec::new(),
            skill_job: None,
            write_on: Default::default(),
            write_on_for: None,
            live_ai: Default::default(),
            assist: Default::default(),
            widget: Default::default(),
            undo_serial: 0,
            skill_report: String::new(),
            mcp_skill_fetch: Vec::new(),
            upload_armed: None,
            skill_export_title: String::new(),
            canvas_server_error: String::new(),
        };
        // First run (nothing saved yet): the system's language, before the samples are made
        // in it. A saved configuration keeps the language it has.
        if store_path().is_none_or(|p| !p.exists()) {
            app.config.lang = crate::i18n::Lang::of_system();
            app.config.theme = crate::theme::Theme::Aurora;
            app.start_on_demo();
        }
        // Samples (and their autosave) only where they replace nothing: with the save file
        // unreadable and not set aside, the empty canvas waits for the person.
        let seen = store_path().and_then(|p| std::fs::metadata(p).ok()?.modified().ok());
        if !app.restore() && app.autosave_blocked.is_none() {
            app.seed_sample_nodes();
            app.dirty = true;
        }
        app.look_for_missed(seen);
        // Version and evaluation folders of documents long gone, past a total size.
        // Thirty-two languages, unpacked for the first card with an answer.
        crate::aside::spawn("fail-marks", || {
            crate::node::fail_mark("[");
        });
        crate::aside::spawn("tidy-at-start", {
            let current = app.extras.doc_id.clone();
            let sounds = app.nodes.iter().filter_map(|n| n.audio_path.as_deref());
            let sounds = sounds.map(std::path::PathBuf::from).collect();
            move || {
                // The first run under a budget read thirty records on the window's thread.
                if let Some(dir) = crate::runctl::runs_dir() {
                    crate::runctl::list_record_heads(&dir, 30);
                }
                crate::versions::prune_old_documents(&current);
                crate::media::prune_free_speech(&sounds);
                #[cfg(not(test))]
                crate::media::prune_left_videos();
            }
        });
        // A run the app went away during (closed or crashed) is offered again.
        if app.config.keep_runs > 0 {
            app.runctl.resume = crate::runctl::runs_dir()
                .and_then(|dir| crate::runctl::interrupted_run(&dir, &app.nodes));
        }
        // egui keeps a separate style per OS theme and switches to the light one when Windows is
        // in light mode, dropping every visual and font size set here. The app themes itself
        // (light and dark palettes alike), so pin egui to one style.
        cc.egui_ctx.set_theme(egui::ThemePreference::Dark);
        // After restore: the saved theme must style egui's widgets too, not only the custom-painted parts.
        crate::theme::apply_meta_theme(&cc.egui_ctx, app.config.theme);
        app.applied_theme = Some(app.config.theme);
        // The pages as the person left them; the answers already there count as seen.
        app.restore_side_layout(&cc.egui_ctx);
        app.ai_seen_upto = app.ai_newest();
        app
    }
    // ── Persistence ──────────────────────────────────────────────

    pub(crate) fn snapshot(&self) -> StoredDoc {
        StoredDoc {
            nodes: self.nodes.clone(),
            ..self.snapshot_without_nodes()
        }
    }

    /// `snapshot` with its cards left out (see `autosave`).
    pub(crate) fn snapshot_without_nodes(&self) -> StoredDoc {
        StoredDoc {
            version: crate::store::DOC_VERSION,
            nodes: Vec::new(),
            next_id: self.next_id,
            config: crate::store::AppConfig {
                doc_dirty: self.doc_dirty,
                ..self.config.clone()
            },
            canvas: self.canvas,
            zoom: self.zoom,
            mcp_servers: self.servers.clone(),
            groups: self.groups.clone(),
            notes: self.notes.clone(),
            vars: self.vars.clone(),
            untrusted: self.untrusted,
            extras: crate::versions::DocExtras {
                ai_answers: self.live_ai.saved(),
                ..self.extras.clone()
            },
            unread: Vec::new(),
        }
    }

    pub(crate) fn restore(&mut self) -> bool {
        self.restore_after(crate::closing::last_end())
    }

    /// `restore` for a start that found the one before it ended as `last` says.
    pub(crate) fn restore_after(&mut self, last: crate::closing::LastEnd) -> bool {
        let Some(path) = store_path() else {
            return false;
        };
        // Half-written temp files of earlier saves (a crash, a full disk).
        crate::store::remove_stale_tmp(&path);
        let lang = self.config.lang;
        // Reading the file may itself be what ends the app: it is kept, and not read.
        if last.leaves_file_unread()
            && let Some(aside) = crate::store::quarantine(&path)
        {
            self.config.lang = crate::i18n::Lang::of_system();
            self.status = crashing_note(self.config.lang, &aside);
            return false;
        }
        let (mut doc, from_backup) = match crate::store::load_checked(&path) {
            Ok(loaded) => (loaded.doc, loaded.main_failed),
            Err(e) => {
                // No saved configuration to keep: the system's language, as on a first run
                // (a damaged file started an English Windows in Korean).
                self.config.lang = crate::i18n::Lang::of_system();
                let lang = self.config.lang;
                // Unreadable (not just missing): set it aside before the samples' autosave replaces it.
                if let Some(aside) = crate::store::quarantine(&path) {
                    self.status = t(
                        lang,
                        "저장 파일을 읽지 못해 따로 보관했습니다: {path} ({e})",
                    )
                    .replace("{path}", &aside.display().to_string())
                    .replace("{e}", &e);
                } else if path.exists() {
                    self.block_autosave(&path, &e);
                }
                return false;
            }
        };
        // The backup was used: the newer file is kept aside and the person told, or the
        // next saves rotated it away and a step was lost without a word.
        let mut backup_note = None;
        if let Some(why) = from_backup
            && path.exists()
        {
            match crate::store::quarantine(&path) {
                Some(aside) => {
                    backup_note = Some(
                        t(
                            lang,
                            "저장 파일을 읽지 못해 백업에서 불러왔습니다. 읽지 못한 파일은 따로 보관했습니다: {path} ({e})",
                        )
                        .replace("{path}", &aside.display().to_string())
                        .replace("{e}", &why),
                    );
                }
                None => self.block_autosave(&path, &why),
            }
        }
        if doc.nodes.is_empty() && doc.next_id == 0 {
            return false;
        }
        // The app ended twice right after it opened this canvas: opened a third time, there
        // was no way out of it.
        let mut set_aside = None;
        if last.sets_canvas_aside()
            && !(doc.nodes.is_empty() && doc.notes.is_empty())
            && let Some(aside) = crate::store::keep_crashing(&path)
        {
            doc.empty_canvas();
            self.dirty = true;
            set_aside = Some(crashing_note(doc.config.lang, &aside));
        }
        // A newer build's file: the next save writes it without what this one did not know,
        // so it is kept as it is first, and the person is told (12-24, A3).
        let unread =
            unread_note(lang, &doc.unread).map(|note| match crate::store::keep_newer(&path) {
                Some(aside) => format!("{note} · {}", aside.display()),
                None => note,
            });
        self.nodes = doc.nodes;
        let moved = crate::media::keep_old_media(&mut self.nodes);
        self.zoom = clamp_zoom(doc.zoom);
        self.next_id = doc.next_id.max(1);
        self.groups = doc.groups.clone();
        self.notes = doc.notes.clone();
        crate::node::clean_note_images(&mut self.notes);
        crate::node::clean_note_tables(&mut self.notes);
        self.note_cell = None;
        self.table_sel = None;
        self.drop_notes();
        self.vars = doc.vars.clone();
        self.untrusted = doc.untrusted;
        self.extras = doc.extras;
        let answers = std::mem::take(&mut self.extras.ai_answers);
        // A start is a new one: only what was pinned comes back. The app's copy is written
        // without the others soon after; the document does not count as changed by it.
        let before = answers.len();
        let answers = crate::liveai::LiveAi::kept_for_a_start(answers);
        self.copy_behind |= answers.len() < before;
        // The app's own copy: the answers a file brought were made outside text when it
        // was opened. Made so again at every start, the canvas's own answers on a canvas
        // not yet trusted lost their fingerprint and question each time.
        self.live_ai.load(answers, false);
        if crate::versions::safe_id(&self.extras.doc_id).is_none() {
            self.extras.doc_id = crate::versions::new_doc_id();
        }
        self.config = doc.config;
        crate::pricing::set_own(&self.config.prices);
        crate::commands::adopt_old_page_keys(&mut self.config.keymap);
        self.doc_dirty = self.config.doc_dirty;
        let names: Vec<&str> = self
            .config
            .knowledge
            .iter()
            .map(|k| k.name.as_str())
            .collect();
        crate::knowledge::adopt_legacy(&names);
        crate::knowledge::keep_former_model(&mut self.config.knowledge);
        // Once, for who never picked a theme: the gradients would else go unseen.
        let mut dressed = false;
        if !self.config.gradient_noted {
            self.config.gradient_noted = true;
            self.dirty = true;
            if self.config.theme == crate::theme::Theme::Light {
                self.config.theme = crate::theme::Theme::Aurora;
                dressed = true;
                self.config.design_note = true;
            }
        }
        self.canvas = doc.canvas;
        self.servers = doc.mcp_servers;
        self.prune_stale_refs();
        // Saved, or the file went on naming the temp folder's copy until that was cleared.
        self.dirty |= moved;
        // Language comes from the file just loaded, not the pre-restore default. All there is
        // to say, in one line: with one note standing for all, who came from before the
        // five-page rail heard of the rail and not of the new look (12-24, D1).
        let lang = self.config.lang;
        let ended = match set_aside {
            Some(note) => Some(note),
            None if last.crashed => Some(self.last_end_note(last)),
            None => None,
        };
        let mut news: Vec<String> = ended.into_iter().chain(backup_note).chain(unread).collect();
        if self.autosave_blocked.is_none() && news.is_empty() {
            if !self.config.rail5_noted {
                // Once, for who knew the seven-page rail: where its make and edit pages went.
                self.config.rail5_noted = true;
                self.dirty = true;
                news.push(
                    t(
                        lang,
                        "왼쪽 메뉴를 다섯 칸으로 줄였습니다. {make}·{edit}은 이제 {node} 페이지에 있고, Alt+숫자도 새 순서를 따릅니다.",
                    )
                    .replace("{make}", t(lang, "만들기"))
                    .replace("{edit}", t(lang, "편집"))
                    .replace("{node}", crate::menupage::MenuPage::Node.label(lang)),
                );
            }
            if dressed {
                news.push(t(lang, DESIGN_NOTE).to_string());
            }
            if news.is_empty() {
                news.push(t(lang, "이전 작업을 불러왔습니다.").to_string());
            }
        }
        if !news.is_empty() {
            self.status = news.join(" ");
        }
        true
    }

    /// The save file at `path` is unreadable and could not be set aside: stops writing
    /// over it (the person can still save the canvas to a file of their own).
    fn block_autosave(&mut self, path: &std::path::Path, why: &str) {
        let lang = self.config.lang;
        let msg = t(
            lang,
            "저장 파일을 읽지 못했고 따로 보관하지도 못해 자동 저장을 멈췄습니다: {path} ({e})",
        )
        .replace("{path}", &path.display().to_string())
        .replace("{e}", why);
        self.status = msg.clone();
        self.autosave_blocked = Some(msg);
    }

    pub(crate) fn autosave(&mut self, pointer_down: bool) {
        let lang = self.config.lang;
        // Saves with a 0.5s debounce only when there are changes.
        // Never touches the disk when clean.
        if let Some(Err(e)) = self.autosaver.finished() {
            self.status = t(lang, "자동 저장 실패: {e}").replace("{e}", &e);
            self.copy_not_written();
        }
        if self.dirty {
            self.doc_dirty = true;
        }
        let blocked = self.autosave_blocked.is_some() || self.doc_save.is_some();
        if !(self.dirty || self.copy_behind) || self.autosaver.busy() || blocked {
            return;
        }
        if self.last_save.elapsed() < self.autosave_every() {
            return;
        }
        // Writing the whole document stutters a pan or drag; wait for it to end (not forever).
        if pointer_down && self.last_save.elapsed() < Duration::from_secs(5) {
            return;
        }
        self.start_autosave();
    }

    /// How far apart autosaves are. During a batch every finished node changes the canvas:
    /// saving the whole file at each (0.5 s apart) wrote gigabytes over a 500-node run.
    /// Every few seconds then; at the end the usual half second. A big canvas waits longer,
    /// eight times what its last write took: 5,000 long answers made a 200 MB file that took
    /// 2.4 s to write, every 5 s for the whole run, and zooming about for 15 s wrote a 54 MB
    /// one eight times. Where the view is can wait longest.
    pub(crate) fn autosave_every(&self) -> Duration {
        let took = self.autosaver.last_took();
        if self.batch.is_active() {
            (took * 8).clamp(AUTOSAVE_IN_RUN, AUTOSAVE_IN_RUN_MAX)
        } else if self.dirty || self.copy_owed {
            (took * 8).clamp(AUTOSAVE_EDIT, AUTOSAVE_EDIT_MAX)
        } else {
            (took * 20).clamp(AUTOSAVE_VIEW, AUTOSAVE_IN_RUN_MAX)
        }
    }

    /// `save_now` for a canvas just put there: the app's copy is written aside, as an
    /// autosave is (a canvas of 5,000 cards held the window for the whole write).
    fn save_aside(&mut self) {
        if cfg!(test) || self.nodes.len() < BIG_CANVAS || self.autosave_blocked.is_some() {
            self.save_now();
            return;
        }
        self.autosaver.wait();
        self.start_autosave();
    }

    fn start_autosave(&mut self) {
        if let Some(path) = store_path() {
            // The cards go to the writing thread shared with the newest undo step where they
            // did not change; only that thread copies them out. Copied here, 5,000 cards
            // with long answers held the window 70 ms at every save.
            // During a run the answers change after every undo step: shared with the last
            // save's cards instead, kept while the run goes on (they hold one copy of the
            // texts until it ends).
            let cards = if self.batch.is_active() {
                let prev = self.autosave_cards.as_ref().or(self.last_cards.as_ref());
                let prev = prev.or_else(|| self.undo.last().map(|s| &s.nodes));
                let cards = SnapNodes::of(&mut self.nodes, prev);
                self.autosave_cards = Some(cards.clone());
                cards
            } else {
                // What the last save of a run wrote is nearest to what is there now.
                if let Some(cards) = self.autosave_cards.take() {
                    self.last_cards = Some(cards);
                }
                self.share_cards()
            };
            self.save_gen = self.save_gen.wrapping_add(1);
            let doc = self.snapshot_without_nodes();
            self.autosaver.start_with(path, move || StoredDoc {
                nodes: cards.into_nodes(),
                ..doc
            });
            self.dirty = false;
            (self.copy_behind, self.copy_owed) = (false, false);
            self.touched.clear();
            // Updates the timestamp even on failure so retries never hammer the disk every frame.
            self.last_save = Instant::now();
        }
    }

    /// The cards as they are now, sharing every text that did not change since they were
    /// last taken.
    fn share_cards(&mut self) -> SnapNodes {
        let prev = self.last_cards.as_ref();
        let prev = prev.or_else(|| self.undo.last().map(|s| &s.nodes));
        let cards = SnapNodes::of(&mut self.nodes, prev);
        self.last_cards = Some(cards.clone());
        cards
    }

    /// The app's own copy could not be written. What the canvas has is then in no file, or in
    /// the document's alone: that one is not behind for it (12-27, B23).
    pub(crate) fn copy_not_written(&mut self) {
        if self.has_unsaved_work() {
            self.dirty = true;
        } else {
            (self.copy_behind, self.copy_owed) = (true, true);
        }
    }

    /// Only the view moved (a pan, a zoom): worth keeping, not worth writing the whole
    /// document over and over for.
    pub(crate) fn mark_view_moved(&mut self) {
        self.copy_behind = true;
        self.doc_dirty = true;
    }

    /// A setting of the app itself changed (where the widget stands, the list of recent
    /// files): its own copy is behind, the document's file is not. Opening the widget said
    /// "not saved to the document" of a document nobody had touched.
    pub(crate) fn mark_app_changed(&mut self) {
        (self.copy_behind, self.copy_owed) = (true, true);
    }

    pub(crate) fn mark_dirty(&mut self) {
        let _lang = self.config.lang;
        self.dirty = true;
    }

    /// New settings start on a provider that has no key yet, so the first press of "run all"
    /// was refused. The demo answers without one, and says beside its answers how to get
    /// real ones (12-24, E1). With the key in the environment, that provider it is.
    fn start_on_demo(&mut self) {
        if !self.provider_ready(self.config.provider) {
            self.switch_provider(crate::store::Provider::Mock);
        }
    }

    /// Resets API settings to the first-run state. Clears connection values, saved key, and session key,
    /// and marks for autosave. Not an undo target.
    pub(crate) fn reset_api_settings(&mut self) {
        self.config.reset_api();
        self.session_key.clear();
        self.session_keys.clear();
        self.test_status.clear();
        self.start_on_demo();
        self.mark_dirty();
    }

    /// Switches the active provider. Endpoint, model and keys move with their provider: the
    /// outgoing ones are kept aside and the incoming provider's come back (or its defaults),
    /// so a key typed for one company is never sent to another.
    pub(crate) fn switch_provider(&mut self, to: crate::store::Provider) {
        use crate::store::{Provider, ProviderProfile};
        let from = self.config.provider;
        if from == to {
            return;
        }
        let endpoint = std::mem::take(&mut self.config.endpoint);
        let model = std::mem::take(&mut self.config.model);
        let saved_key = std::mem::take(&mut self.config.saved_key);
        let session_key = std::mem::take(&mut self.session_key);
        // Mock has no connection of its own; a config saved before profiles existed can still
        // hold another provider's values under Mock.
        let owner = if from == Provider::Mock {
            Provider::owning_endpoint(&endpoint)
        } else {
            from
        };
        let has_values = from != Provider::Mock
            || !endpoint.is_empty()
            || !saved_key.is_empty()
            || !session_key.is_empty();
        if has_values && from == Provider::Mock && owner == to {
            // Legacy Mock values belong to the provider being chosen: hand them straight back.
            self.config.endpoint = endpoint;
            self.config.model = model;
            self.config.saved_key = saved_key;
            self.session_key = session_key;
        } else {
            if has_values
                && (from != Provider::Mock
                    || !self.config.profiles.iter().any(|p| p.provider == owner))
            {
                self.config.profiles.retain(|p| p.provider != owner);
                self.config.profiles.push(ProviderProfile {
                    provider: owner,
                    endpoint,
                    model,
                    saved_key,
                });
                if !session_key.is_empty() {
                    self.session_keys.insert(owner, session_key);
                }
            }
            match self.config.profiles.iter().position(|p| p.provider == to) {
                Some(i) => {
                    let profile = self.config.profiles.remove(i);
                    self.config.endpoint = profile.endpoint;
                    self.config.model = profile.model;
                    self.config.saved_key = profile.saved_key;
                }
                None => {
                    self.config.endpoint = to.default_endpoint().to_string();
                    self.config.model = to.default_model().to_string();
                }
            }
            self.session_key = self.session_keys.remove(&to).unwrap_or_default();
        }
        self.config.provider = to;
        self.test_status.clear();
        self.mark_dirty();
    }

    /// Jobs replacing the canvas would stop: running ones and those waiting to try again
    /// (a retry backoff), and whether a batch is going (between its nodes, or on a
    /// provider's cooldown, it has no job at all).
    pub(crate) fn work_to_stop(&self) -> (usize, bool) {
        let waiting = self
            .runctl
            .retry
            .keys()
            .filter(|id| !self.pending.contains_key(id))
            .count();
        (self.pending.len() + waiting, self.batch.is_active())
    }

    /// The canvas has work no file holds: never saved to a document, or changed since.
    pub(crate) fn has_unsaved_work(&self) -> bool {
        self.config.doc_path.is_empty() || self.doc_dirty
    }

    /// Whether a dialog window is open (settings, about, blueprint, tool call, ...).
    pub(crate) fn modal_open(&self) -> bool {
        Win::ALL
            .iter()
            .any(|w| w.kind() == WinKind::Dialog && w.is_open(self))
    }

    pub(crate) fn close_modals(&mut self) {
        for w in Win::ALL {
            if w.kind() == WinKind::Dialog {
                w.close(self);
            }
        }
    }

    /// Esc: closes the dialog drawn in front, not every open one.
    pub(crate) fn close_front_modal(&mut self, ctx: &egui::Context) {
        match Win::front(self, ctx, WinKind::Dialog, false) {
            Some(w) => w.close(self),
            None => self.close_modals(),
        }
    }

    /// Windows that float beside the canvas (not modal: the canvas still works). Esc closes
    /// the one in front instead of reaching the canvas, where it cancelled the whole run.
    /// A side window Esc closes is open. A question from an MCP server and the offer to
    /// resume a run are answered with their own buttons: with one of them open, Esc did
    /// nothing at all, and could not cancel the run the question was holding up.
    pub(crate) fn closable_side_window_open(&self) -> bool {
        Win::ALL
            .iter()
            .any(|w| w.kind() == WinKind::Side && w.esc_closes() && w.is_open(self))
    }

    /// Esc on the side windows: closes the one in front of those it closes (see
    /// `closable_side_window_open`).
    pub(crate) fn close_front_side_window(&mut self, ctx: &egui::Context) {
        let front = Win::front(self, ctx, WinKind::Side, true).or_else(|| {
            Win::ALL
                .into_iter()
                .find(|w| w.kind() == WinKind::Side && w.esc_closes() && w.is_open(self))
        });
        if let Some(w) = front {
            w.close(self);
        }
    }

    /// The pointer is over a window drawn above the canvas: keys belong to the window.
    pub(crate) fn pointer_over_window(&self, ctx: &egui::Context) -> bool {
        ctx.pointer_hover_pos().is_some_and(|p| {
            self.overlay_rects
                .iter()
                .filter(|&&r| {
                    Some(r) != self.minimap_rect
                        && Some(r) != self.zoom_bar_rect
                        && Some(r) != self.assist.dot_rect
                })
                .any(|&r| point_in_rect([p.x, p.y], r))
        })
    }

    /// Saves right now (Ctrl+S).
    /// Syncs the saved key with the remember setting. The settings view calls this every frame.
    pub(crate) fn sync_saved_key(&mut self) {
        if self.config.remember_key {
            let session = self.session_key.trim().to_string();
            if !session.is_empty() && self.config.saved_key != session {
                self.config.saved_key = session;
            }
        } else if !self.config.saved_key.is_empty()
            || self.config.profiles.iter().any(|p| !p.saved_key.is_empty())
        {
            // "Save key on this PC" off means no provider's key stays on disk.
            self.config.saved_key.clear();
            for profile in &mut self.config.profiles {
                profile.saved_key.clear();
            }
        }
    }

    /// Deletes the current provider's saved key, and its session copy that "save key" would
    /// write back; the other providers' keys stay.
    pub(crate) fn forget_saved_key(&mut self) {
        self.config.saved_key.clear();
        self.session_key.clear();
        self.status = t(self.config.lang, "이 제공자의 저장된 키를 지웠습니다.").to_string();
        self.mark_dirty();
    }

    /// Returns node ids matching the standalone results-window filter, in canvas order.
    /// By node order (id), not the drawing order a click changes.
    pub(crate) fn filter_result_nodes(&self, filter: ResultsWinFilter) -> Vec<usize> {
        let mut ids: Vec<usize> = self
            .nodes
            .iter()
            .filter(|n| match filter {
                ResultsWinFilter::All => true,
                ResultsWinFilter::Running => self.pending.contains_key(&n.id),
                ResultsWinFilter::Errors => is_error_output(&n.output),
            })
            .map(|n| n.id)
            .collect();
        ids.sort_unstable();
        ids
    }

    pub(crate) fn save_now(&mut self) -> bool {
        let resumed = self.retry_blocked_save();
        if let Some(why) = &self.autosave_blocked {
            self.status = why.clone();
            return false;
        }
        match store_path() {
            Some(path) => {
                let saved = self.save_now_to(&path);
                if saved && let Some(note) = resumed {
                    self.status = note;
                }
                saved
            }
            None => true,
        }
    }

    /// Autosave stopped over a save file it could neither read nor set aside: on a save
    /// or an open (not every autosave: setting aside copies the whole file) it tries again.
    /// Once the file is set aside, or gone, the app's copy is written again; nothing undid
    /// the stop before, and every change of the session was lost on exit. Returns what to
    /// tell when it went on.
    fn retry_blocked_save(&mut self) -> Option<String> {
        self.autosave_blocked.as_ref()?;
        let path = store_path()?;
        if !path.exists() {
            self.autosave_blocked = None;
            return None;
        }
        let aside = crate::store::quarantine(&path)?;
        self.autosave_blocked = None;
        Some(
            t(
                self.config.lang,
                "읽지 못했던 저장 파일을 따로 보관하고 자동 저장을 다시 켰습니다: {path}",
            )
            .replace("{path}", &aside.display().to_string()),
        )
    }

    /// The canvas as its document file gets it: no keys or tokens, and what opening the
    /// file switched off put back where it was not changed since.
    #[cfg(test)]
    pub(crate) fn document_for_file(&self) -> StoredDoc {
        for_file(self.snapshot(), &self.config.doc_held)
    }

    pub(crate) fn doc_file(&self) -> DocFile {
        DocFile {
            path: self.config.doc_path.clone(),
            dirty: self.doc_dirty,
            held: self.config.doc_held.clone(),
            stamp: self.config.doc_stamp,
        }
    }

    pub(crate) fn set_doc_file(&mut self, file: DocFile) {
        self.config.doc_path = file.path;
        self.doc_dirty = file.dirty;
        self.config.doc_held = file.held;
        self.config.doc_stamp = file.stamp;
    }

    /// Saves to the given path. Returns true on success. Modals/tests pick the path.
    pub(crate) fn save_now_to(&mut self, path: &std::path::Path) -> bool {
        let lang = self.config.lang;
        // An autosave still writing could land after this and put older content back.
        self.autosaver.wait();
        match save_to(path, &self.snapshot()) {
            Ok(()) => {
                self.last_save = Instant::now();
                self.dirty = false;
                (self.copy_behind, self.copy_owed) = (false, false);
                self.touched.clear();
                self.status = t(lang, "저장했습니다.").to_string();
                true
            }
            Err(e) => {
                self.status = t(lang, "자동 저장 실패: {e}").replace("{e}", &e.to_string());
                false
            }
        }
    }

    /// Ctrl+S and the menu's "save": into the document file it came from, or asks where
    /// the first time.
    pub(crate) fn save_document(&mut self) {
        // Pressed again while the file is being written: once more after that, without the
        // window waiting for it (2 s for a document of 100 MB).
        if let Some(save) = &mut self.doc_save {
            save.again = true;
            return;
        }
        if self.config.doc_path.is_empty() {
            self.ask_save_as();
        } else {
            let path = std::path::PathBuf::from(&self.config.doc_path);
            if !self.ask_overwrite(&path) {
                self.save_document_aside(&path);
            }
        }
    }

    /// Writes the document back to its own file, unless that file changed since this
    /// canvas read or wrote it (another PC through a synced folder): then asks first.
    pub(crate) fn save_document_checked(&mut self, path: &std::path::Path) -> bool {
        self.settle_doc_save();
        !self.ask_overwrite(path) && self.save_document_to(path)
    }

    /// Asks before the file is written over, when it changed elsewhere.
    fn ask_overwrite(&mut self, path: &std::path::Path) -> bool {
        let changed = self.doc_changed_elsewhere(path);
        if changed {
            self.overwrite_confirm = Some(path.to_path_buf());
            self.status = t(
                self.config.lang,
                "문서 파일이 다른 곳에서 바뀌었습니다. 덮어쓸지 골라 주세요.",
            )
            .to_string();
        }
        changed
    }

    /// The document file's (modified ms, length) now, None when it cannot be read.
    pub(crate) fn file_stamp(path: &std::path::Path) -> Option<[u64; 2]> {
        let meta = std::fs::metadata(path).ok()?;
        let ms = meta
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_millis() as u64;
        Some([ms, meta.len()])
    }

    /// Document files remembered as this app's own.
    const OWN_DOCS_KEPT: usize = 50;

    /// `path` is a document file this app wrote, unchanged since (same time and length).
    pub(crate) fn is_own_doc(&self, path: &std::path::Path) -> bool {
        let name = path.display().to_string();
        Self::file_stamp(path).is_some_and(|now| {
            self.config
                .own_docs
                .iter()
                .any(|(p, stamp)| *p == name && *stamp == now)
        })
    }

    /// Remembers the document file just written at `path` as this app's own (`own`), or
    /// forgets it (it holds what another file brought).
    fn note_own_doc(&mut self, path: &std::path::Path, own: bool) {
        let name = path.display().to_string();
        self.config.own_docs.retain(|(p, _)| *p != name);
        if let (true, Some(stamp)) = (own, self.config.doc_stamp) {
            self.config.own_docs.insert(0, (name, stamp));
            self.config.own_docs.truncate(Self::OWN_DOCS_KEPT);
        }
    }

    /// Saving the document file puts back a card picture or a company form that opening it
    /// dropped (a path the opened file named, not one picked here). A form was not counted:
    /// saved and opened again, the file someone else named was read (12-23, s1).
    fn writes_back_held_files(&self) -> bool {
        self.config.doc_held.nodes.iter().any(|h| {
            self.nodes.iter().any(|n| {
                n.id == h.id
                    && ((h.image_path.is_some() && n.image_path.is_none())
                        || (h.form_file.is_some() && n.form_file.is_none()))
            })
        })
    }

    /// The canvas's document file is not as this canvas last read or wrote it. A file
    /// that is gone is not "changed": saving puts it back.
    pub(crate) fn doc_changed_elsewhere(&self, path: &std::path::Path) -> bool {
        let same_doc = std::path::Path::new(&self.config.doc_path) == path;
        match (same_doc, self.config.doc_stamp, Self::file_stamp(path)) {
            (true, Some(known), Some(now)) => known != now,
            _ => false,
        }
    }

    /// Settings at the model and key tab, the cursor in the key box: where "no key" leads.
    pub(crate) fn open_key_settings(&mut self) {
        self.show_settings = true;
        self.settings_tab = SettingsTab::Model;
        self.focus_key_field = true;
    }

    /// "Save as": always asks.
    pub(crate) fn ask_save_as(&mut self) {
        let name = if self.config.doc_path.is_empty() {
            self.new_doc_name()
        } else {
            doc_name(std::path::Path::new(&self.config.doc_path))
        };
        self.file_dialogs
            .ask(crate::filedialog::FileFor::SaveAs(name), self.config.lang);
    }

    /// Writes the document (no keys or tokens) to `path`, which becomes the document's
    /// file. The app's own copy is saved too, so a restart comes back to the same file.
    pub(crate) fn save_document_to(&mut self, path: &std::path::Path) -> bool {
        self.settle_doc_save();
        let save = self.begin_doc_save(path);
        let written = self.doc_writer(path, save.new_id.as_deref())();
        self.end_doc_save(save, written, false)
    }

    /// `save_document_to` for who does not wait for it: a big document is written on a
    /// thread of its own (one of 100 MB held the window for up to 6 s).
    pub(crate) fn save_document_aside(&mut self, path: &std::path::Path) {
        if self.text_bytes() < SAVE_ASIDE_FROM {
            self.save_document_to(path);
            return;
        }
        self.settle_doc_save();
        let mut save = self.begin_doc_save(path);
        let write = self.doc_writer(path, save.new_id.as_deref());
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("save".to_string())
            .spawn(move || {
                let _ = tx.send(write());
            });
        if spawned.is_err() {
            let written = self.doc_writer(path, save.new_id.as_deref())();
            self.end_doc_save(save, written, false);
            return;
        }
        save.done = Some(rx);
        self.doc_save = Some(save);
        self.dirty = false;
        self.doc_dirty = false;
        self.status = t(self.config.lang, "저장하는 중…").to_string();
    }

    /// Roughly how much text the canvas holds.
    fn text_bytes(&self) -> usize {
        self.nodes
            .iter()
            .map(|n| {
                n.output.len() + n.prompt.len() + n.prev_output.as_ref().map_or(0, String::len)
            })
            .sum()
    }

    /// Takes in a document file written aside once it is there.
    pub(crate) fn poll_doc_save(&mut self, ctx: &egui::Context) {
        use std::sync::mpsc::TryRecvError;
        let Some(rx) = self.doc_save.as_ref().and_then(|s| s.done.as_ref()) else {
            return;
        };
        let written = match rx.try_recv() {
            Ok(written) => written,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(50));
                return;
            }
            Err(TryRecvError::Disconnected) => Err("save thread stopped".to_string()),
        };
        if let Some(save) = self.doc_save.take() {
            let again = save.again;
            let saved = self.end_doc_save(save, written, true);
            if again && saved && (self.dirty || self.doc_dirty) {
                self.save_document();
            }
        }
    }

    /// Waits for a document file being written aside: another is about to be written, or
    /// another canvas to take this one's place. False when it could not be written: the
    /// status says why.
    pub(crate) fn settle_doc_save(&mut self) -> bool {
        if let Some(mut save) = self.doc_save.take()
            && let Some(rx) = save.done.take()
        {
            let written = rx.recv().unwrap_or_else(|e| Err(e.to_string()));
            let (again, path) = (save.again, save.path.clone());
            let saved = self.end_doc_save(save, written, true);
            // What the second press asked for is not left out.
            if again && saved && (self.dirty || self.doc_dirty) {
                return self.save_document_to(&path);
            }
            return saved;
        }
        true
    }

    /// Writes the document as it is now to `path`, wherever it is called; under `id` when it
    /// becomes a document of its own.
    fn doc_writer(
        &mut self,
        path: &std::path::Path,
        id: Option<&str>,
    ) -> impl FnOnce() -> DocWritten + Send + use<> {
        let cards = self.share_cards();
        let mut doc = self.snapshot_without_nodes();
        if let Some(id) = id {
            doc.extras.doc_id = id.to_string();
        }
        let held = self.config.doc_held.clone();
        let lang = self.config.lang;
        // The file as this session wrote it has nothing this build does not know.
        let mine = self
            .doc_wrote
            .as_ref()
            .is_some_and(|(p, stamp)| p == path && Self::file_stamp(path) == Some(*stamp));
        let path = path.to_path_buf();
        move || {
            // A newer build's file, about to be written without what this one does not know:
            // kept as it is first, as the app's own copy is.
            let kept = (!mine)
                .then(|| std::fs::read_to_string(&path).ok())
                .flatten()
                .and_then(|text| StoredDoc::from_json(&text).ok())
                .and_then(|doc| unread_note(lang, &doc.unread))
                .and_then(|_| crate::store::keep_newer(&path));
            let nodes = cards.into_nodes();
            save_to(&path, &for_file(StoredDoc { nodes, ..doc }, &held))?;
            Ok(kept)
        }
    }

    /// `path` becomes the document's file, before it is written.
    fn begin_doc_save(&mut self, path: &std::path::Path) -> DocSave {
        let before = std::mem::replace(&mut self.config.doc_path, path.display().to_string());
        // "Save as" to another file makes a second document: it gets an id of its own, so
        // the two do not share (and prune) one version and evaluation history. The new
        // one starts with a copy of the history so far.
        let forked = !before.is_empty() && std::path::Path::new(&before) != path;
        // A picture or form opening dropped goes back into the file as it was: such a file
        // is not all this app's own.
        DocSave {
            path: path.to_path_buf(),
            before,
            new_id: forked.then(crate::versions::new_doc_id),
            own: !self.writes_back_held_files(),
            was_dirty: self.dirty,
            done: None,
            again: false,
        }
    }

    /// The document file was written, or not. `aside`: while the canvas could change, and
    /// the app's copy is written the same way.
    fn end_doc_save(&mut self, save: DocSave, written: DocWritten, aside: bool) -> bool {
        let lang = self.config.lang;
        let DocSave {
            path,
            before,
            new_id,
            own,
            was_dirty,
            ..
        } = save;
        let path = path.as_path();
        match written {
            Ok(kept) => {
                if let Some(new_id) = new_id {
                    let old_id = std::mem::replace(&mut self.extras.doc_id, new_id);
                    if !old_id.is_empty() {
                        crate::versions::fork_history(&old_id, &self.extras.doc_id);
                        self.assist.renamed(&old_id, &self.extras.doc_id);
                    }
                }
                crate::versions::note_file(&self.extras.doc_id, path);
                self.config.doc_stamp = Self::file_stamp(path);
                self.doc_wrote = self.config.doc_stamp.map(|s| (path.to_path_buf(), s));
                self.note_own_doc(path, own);
                self.note_recent(path);
                self.overwrite_confirm = None;
                // Written aside, the canvas may have changed since it was taken.
                self.doc_dirty = aside && (self.dirty || self.doc_dirty);
                let mut saved = t(lang, "저장했습니다: {name}").replace("{name}", &doc_name(path));
                if let Some(kept) = kept {
                    let old =
                        t(lang, "[저장됨] {path}").replace("{path}", &kept.display().to_string());
                    saved = format!("{saved} · {old}");
                }
                // Told, or the empty value came as a surprise on the next PC (12-24, A10).
                let left_out: Vec<&str> = self
                    .vars
                    .iter()
                    .filter(|v| !v.value.is_empty() && v.is_secret())
                    .map(|v| v.name.as_str())
                    .collect();
                if !left_out.is_empty() {
                    let note = t(lang, "비밀로 보이는 변수의 값은 넣지 않음: {names}")
                        .replace("{names}", &some_names(&left_out));
                    saved = format!("{saved} · {note}");
                }
                let blocked = self.autosave_blocked.is_some();
                if aside && !blocked {
                    self.status = saved;
                    if self.autosaver.busy() {
                        self.copy_behind = true;
                    } else {
                        self.start_autosave();
                    }
                } else if self.save_now() {
                    self.status = if blocked {
                        // The note that autosave is back on.
                        format!("{saved} · {}", self.status)
                    } else {
                        saved
                    };
                } else {
                    // The document is written; the app's own copy is not (it keeps the file
                    // to come back to): say both, and let the autosave try again.
                    self.status = format!("{saved} · {}", self.status);
                    if !aside {
                        self.dirty = false;
                    }
                    self.copy_not_written();
                }
                true
            }
            Err(e) => {
                self.config.doc_path = before;
                if aside {
                    self.doc_dirty = true;
                    self.dirty |= was_dirty;
                    self.copy_behind = true;
                }
                self.status = t(lang, "저장 실패: {e}").replace("{e}", &e);
                false
            }
        }
    }

    /// What the title bar says: the document's file name, marked while it has changes.
    pub(crate) fn window_title(&self) -> String {
        if self.config.doc_path.is_empty() {
            return "Symphony Canvas".to_string();
        }
        let name = doc_name(std::path::Path::new(&self.config.doc_path));
        let mark = if self.doc_dirty { "• " } else { "" };
        format!("{mark}{name} — Symphony Canvas")
    }

    /// Opens the save file at the given path into the canvas. Returns true on success.
    /// The file-menu button, Ctrl+O, and tests pick the path.
    pub(crate) fn open_from_path(&mut self, path: &std::path::Path) -> bool {
        self.open_loaded(path, crate::store::load_checked(path))
    }

    /// Opens a file the person picked; a big one is read aside first (100 MB held the window
    /// 2.4 s), and the canvas stays as it is until it is there.
    pub(crate) fn open_picked(&mut self, path: &std::path::Path) {
        self.opening = None;
        if std::fs::metadata(path).map_or(0, |m| m.len()) < OPEN_ASIDE_FROM {
            self.open_from_path(path);
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let file = path.to_path_buf();
        crate::aside::spawn("open-canvas", move || {
            let _ = tx.send(crate::store::load_checked(&file));
        });
        self.opening = Some((path.to_path_buf(), rx));
        self.status = t(self.config.lang, "파일을 여는 중…").to_string();
    }

    /// Puts the words of dropped files on the canvas once they are read.
    pub(crate) fn poll_text_drops(&mut self, ctx: &egui::Context) {
        use std::sync::mpsc::TryRecvError;
        if self.text_drops.is_empty() {
            return;
        }
        for (name, at, rx) in std::mem::take(&mut self.text_drops) {
            match rx.try_recv() {
                Ok(read) => self.note_from_file(&name, read, at),
                Err(TryRecvError::Empty) => self.text_drops.push((name, at, rx)),
                Err(TryRecvError::Disconnected) => {
                    self.note_from_file(&name, Err("작업이 중단됨".to_string()), at);
                }
            }
        }
        if !self.text_drops.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    /// Puts a file read aside on the canvas once it is there.
    pub(crate) fn poll_opening(&mut self, ctx: &egui::Context) {
        use std::sync::mpsc::TryRecvError;
        let Some((_, rx)) = &self.opening else {
            return;
        };
        let read = match rx.try_recv() {
            Ok(read) => read,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(30));
                return;
            }
            Err(TryRecvError::Disconnected) => Err("reading stopped".to_string()),
        };
        if let Some((path, _)) = self.opening.take() {
            self.open_loaded(&path, read);
        }
    }

    fn open_loaded(
        &mut self,
        path: &std::path::Path,
        read: Result<crate::store::Loaded, String>,
    ) -> bool {
        // The canvas could not be saved: that is said, and it stays (12-27, A8). Asked for
        // once more, the file opens.
        if !self.settle_doc_save() {
            return false;
        }
        // A file this app wrote and nobody changed since: the person's own document.
        // So is a copy the app keeps of one; what the canvas is trusted with is in it.
        let copy = crate::recent::is_copy(path);
        let own = copy || self.is_own_doc(path);
        match read {
            Ok(crate::store::Loaded {
                doc,
                main_failed,
                bundled,
            }) => {
                // The files that came with it are this app's now; opening takes no others.
                let files: Vec<_> = (doc.nodes.iter())
                    .filter(|_| bundled)
                    .map(|n| (n.id, n.attachments.clone(), n.form_file.clone()))
                    .collect();
                let held = crate::store::DocHeld::of(
                    &doc,
                    crate::media::is_own_media,
                    |p| own || crate::media::is_own_media(p),
                    own,
                );
                self.keep_replaced_canvas();
                let unread = unread_note(self.config.lang, &doc.unread);
                self.apply_doc_as(doc, own);
                for (id, attachments, form) in files {
                    if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
                        n.attachments = attachments;
                        n.form_file = form;
                    }
                }
                // The file itself could not be read and its `.bak`, an older save, was used:
                // said, and not tied to the file, or Ctrl+S wrote the older canvas over it
                // (12-22, L4). It is a canvas not saved yet.
                if let Some(why) = main_failed {
                    // Its history goes on under an id of its own: saved under a new name, it
                    // shared (and pruned) the one of the file that is still there (12-23, s8).
                    let old =
                        std::mem::replace(&mut self.extras.doc_id, crate::versions::new_doc_id());
                    crate::versions::fork_history(&old, &self.extras.doc_id);
                    self.set_doc_file(DocFile {
                        path: String::new(),
                        dirty: true,
                        held,
                        stamp: None,
                    });
                    self.save_now();
                    let lang = self.config.lang;
                    self.status = t(
                        lang,
                        "파일을 읽지 못해 이전 저장본(.bak)을 열었습니다. 원래 파일은 그대로 있고, 저장하면 새 이름을 묻습니다: {e}",
                    )
                    .replace("{e}", &why);
                    return true;
                }
                // A copy the app kept: a canvas with no file yet, and a history of its own.
                if copy || bundled {
                    let held = if bundled { Default::default() } else { held };
                    let old =
                        std::mem::replace(&mut self.extras.doc_id, crate::versions::new_doc_id());
                    crate::versions::fork_history(&old, &self.extras.doc_id);
                    self.set_doc_file(DocFile {
                        path: String::new(),
                        dirty: true,
                        held,
                        stamp: None,
                    });
                    self.save_now();
                    let opened = t(
                        self.config.lang,
                        if bundled {
                            "묶음을 새 문서로 열었습니다. 저장하면 이름을 묻습니다."
                        } else {
                            "사본을 새 문서로 열었습니다. 저장하면 이름을 묻습니다."
                        },
                    );
                    self.status = match unread {
                        Some(note) => format!("{opened} · {note}"),
                        None => opened.to_string(),
                    };
                    return true;
                }
                crate::versions::note_file(&self.extras.doc_id, path);
                self.note_recent(path);
                // Ctrl+S now writes back to this file. The app's copy is saved right away so
                // the change mark starts clean.
                self.set_doc_file(DocFile {
                    path: path.display().to_string(),
                    dirty: false,
                    held,
                    stamp: Self::file_stamp(path),
                });
                let blocked = self.autosave_blocked.is_some();
                self.save_aside();
                let lang = self.config.lang;
                let opened = t(lang, "저장된 파일을 열었습니다.");
                self.status = if blocked && self.autosave_blocked.is_none() {
                    // The note that autosave is back on.
                    format!("{opened} · {}", self.status)
                } else {
                    opened.to_string()
                };
                if let Some(note) = unread {
                    self.status = format!("{opened} · {note}");
                }
                true
            }
            Err(e) => {
                let lang = self.config.lang;
                self.status = t(lang, "가져오기 실패: {e}")
                    .replace("{e}", &crate::i18n::translated(lang, &e));
                false
            }
        }
    }

    /// Writes the canvas about to be replaced (opening a file, starting new) next to the
    /// save file, the newest five kept: undo is in memory only, 50 steps, without the AI
    /// answers, so an unsaved canvas opened over was gone after a restart. Written on its
    /// own thread, which the app waits for before it ends (`keeping`).
    pub(crate) fn keep_replaced_canvas(&mut self) {
        self.settle_doc_save();
        if self.nodes.is_empty() && self.notes.is_empty() {
            return;
        }
        self.keep_open_edit();
        let Some(dir) = crate::store::replaced_dir() else {
            return;
        };
        let cards = self.share_cards();
        let doc = self.snapshot_without_nodes();
        // The kept file is where the document is now: its history is not of a document gone.
        let history = crate::versions::dir(&doc.extras.doc_id);
        let keep = move || {
            let nodes = cards.into_nodes();
            let kept = crate::store::keep_replaced(&dir, &StoredDoc { nodes, ..doc })?;
            if let Some(history) = history {
                crate::versions::note_file_at(&history, &kept);
            }
            Ok(())
        };
        match std::thread::Builder::new()
            .name("keep".to_string())
            .spawn(keep)
        {
            Ok(job) => self.keeping.push(job),
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Opens a JSON file picked from the file dialog. Cancel does nothing.
    pub(crate) fn open_file_dialog(&mut self) {
        self.file_dialogs
            .ask(crate::filedialog::FileFor::OpenCanvas, self.config.lang);
    }

    /// Opens a picked (or dropped) file, asking first when that would replace cards on the canvas.
    pub(crate) fn request_open(&mut self, path: std::path::PathBuf) {
        if self.nodes.is_empty() && self.notes.is_empty() {
            self.open_picked(&path);
        } else {
            self.pending_open = Some(path);
        }
    }

    /// Reports the font installed at startup in the status bar, only when it is the
    /// fallback (Korean may not show): the usual font every start was noise that stayed.
    pub fn note_font(&mut self, name: &str) {
        if name != "기본" {
            return;
        }
        let lang = self.config.lang;
        let label = match name {
            "기본" => t(lang, "기본"),
            "맑은고딕" => t(lang, "맑은고딕"),
            other => other,
        };
        self.status = t(lang, "{} · 폰트: {name}")
            .replace("{}", &self.status)
            .replace("{name}", label);
    }

    // ── Node operations ───────────────────────────────────────────

    /// Three sample nodes for the first screen of the first run.
    pub(crate) fn seed_sample_nodes(&mut self) {
        let lang = self.config.lang;
        self.add_node(
            t(lang, "아이디어 1").to_string(),
            t(lang, "신상품 네이밍 아이디어 5개를 짧게 제안해줘.").to_string(),
            true,
        );
        self.add_node(
            t(lang, "아이디어 2").to_string(),
            t(lang, "출근길 10분 운동 루틴을 요일별로 짜줘.").to_string(),
            true,
        );
        self.add_node(
            t(lang, "끄기 예시").to_string(),
            t(lang, "이 노드는 OFF라서 전체 실행에서 제외됩니다.").to_string(),
            false,
        );
        // A tidy row from the canvas origin (free-spot search scattered them, one at x=-140),
        // and the first frame pans the origin to the visible corner (it sat under the menu).
        let n = self.nodes.len();
        for (node, pos) in self.nodes[n - 3..]
            .iter_mut()
            .zip(crate::node::tile_positions(3, [24.0, 24.0]))
        {
            node.pos = pos;
        }
        self.frame_view_pending = true;
    }

    /// First frame after seeding: the samples go below the canvas tips (they covered them)
    /// and inside the visible canvas `c` (screen rect, the menu and an open results panel
    /// already left out), zoomed out just enough when one row at full size does not fit.
    /// The 3rd card sat under the results panel at a 1360 px window.
    pub(crate) fn fit_samples_to_view(&mut self, c: [f32; 4], tips_bottom: Option<f32>) {
        use crate::node::{TILE_H, TILE_W};
        let count = self.nodes.len();
        if count == 0 {
            self.canvas = [c[0], c[1]];
            return;
        }
        let floor = crate::node::LAYOUT_ZOOM_FLOOR;
        let margin = 24.0_f32;
        // The grid's gaps, as `tile_positions_sized` leaves them: cards drawn a few px wider
        // than TILE_W (332-334 at about 70%) overlapped their neighbours with none, and
        // Linux's Noto CJK draws a card up to 57 px taller than TILE_H, zoomed out.
        let (gap_x, gap_y) = (16.0_f32, 64.0_f32);
        let top = tips_bottom.map_or(margin, |b| (b - c[1]).max(0.0) + 12.0);
        let (avail_w, avail_h) = ((c[2] - c[0]).max(1.0), (c[3] - c[1]).max(1.0));
        // The column count that keeps the cards largest; full size whenever it fits.
        let fit = |cols: usize| {
            let rows = count.div_ceil(cols) as f32;
            // The margins are as wide at any zoom: counted as shrinking with the cards, they
            // left the third one 8 px past the edge of a 584 px canvas.
            let need_w = cols as f32 * (TILE_W + gap_x) - gap_x;
            // The last row grows past TILE_H as the others do: with no room kept for it, its
            // card ended a pixel below the canvas on Ubuntu. The margin takes the rest.
            let need_h = rows * (TILE_H + gap_y) - 16.0;
            ((avail_w - 2.0 * margin).max(1.0) / need_w)
                .min((avail_h - top - margin).max(1.0) / need_h)
                .min(1.0)
        };
        let cols = (1..=count.min(3))
            .max_by(|a, b| fit(*a).total_cmp(&fit(*b)).then(a.cmp(b)))
            .unwrap_or(1);
        // All in one row at the smallest size, closer to the sides, comes before a second row
        // at that size: its card ended below the canvas on Ubuntu. (Cards are drawn some
        // 340 px wide there.)
        let thin = margin / 2.0;
        let row = ((count - 1) as f32 * (TILE_W + gap_x) + 340.0) * floor;
        let thin_row = count <= 3 && fit(cols) <= floor && thin + row <= avail_w;
        let (cols, side) = if thin_row {
            (count, thin)
        } else {
            (cols, margin)
        };
        // Never down to tiles: a small window shows the first cards and pans to the rest.
        let zoom = crate::zoom::clamp_zoom(fit(cols).max(floor));
        self.zoom = zoom;
        self.canvas = [c[0], c[1]];
        for (k, node) in self.nodes.iter_mut().enumerate() {
            node.pos = [
                side / zoom + (k % cols) as f32 * (TILE_W + gap_x),
                top / zoom + (k / cols) as f32 * (TILE_H + gap_y),
            ];
        }
    }

    /// Empties the board: the next card is number 1 again and the results list has no rows.
    /// (It put the three samples back: the next card was "prompt 4" and the results listed
    /// theirs, 12-25.) Keeps settings, connections, and the session key.
    /// Keeps one pre-reset snapshot so undo can restore it.
    pub(crate) fn reset_workspace(&mut self) {
        let lang = self.config.lang;
        if !self.settle_doc_save() {
            return;
        }
        self.keep_replaced_canvas();
        self.reset_ui_memory = true;
        self.push_undo();
        let file = self.doc_file();
        let extras = self.extras_with_answers();
        let safety = self.undo.pop().map(|snap| UndoSnap {
            doc_swap: true,
            with_vars: false,
            doc_file: Some(file),
            extras,
            ..snap
        });
        self.forget_document_state();
        self.set_doc_file(DocFile::default());
        self.nodes.clear();
        self.groups.clear();
        self.notes.clear();
        self.note_cell = None;
        self.table_sel = None;
        self.drop_notes();
        self.vars.clear();
        self.untrusted = false;
        self.extras = crate::versions::DocExtras {
            doc_id: crate::versions::new_doc_id(),
            ..Default::default()
        };
        self.note_bar = None;
        self.memo_format = None;
        self.next_id = 1;
        self.selected.clear();
        self.touched.clear();
        self.pending.clear();
        self.batch = BatchState::Idle;
        self.clear_runtime_maps();
        self.test_job = None;
        self.test_status.clear();
        self.alarm_job = None;
        self.alarm_status.clear();
        self.canvas = [0.0, 0.0];
        self.zoom = 1.0;
        self.scroll_zones.clear();
        self.result_row_rects.clear();
        self.overlay_rects.clear();
        self.overlay_staging.clear();
        self.drop_baseline = None;
        self.band_start = None;
        self.band_additive = false;
        self.linking = None;
        self.press_pos = None;
        self.was_down = false;
        self.confirm_delete = None;
        self.confirm_multi_delete = None;
        self.confirm_clear = None;
        self.editing_title = None;
        self.title_focus_pending = false;
        self.open_ctx.clear();
        self.prev_open.clear();
        self.node_textures.clear();
        self.note_textures.clear();
        self.search.clear();
        self.link_add_open.clear();
        self.tool_menu_for = None;
        self.tool_server.clear();
        self.tool_name.clear();
        self.tool_args = String::from("{}");
        self.mcp_errors.clear();
        self.show_settings = false;
        self.settings_tab = SettingsTab::Model;
        self.show_about = false;
        self.show_minimap = true;
        self.results_open = true;
        self.results_tab = crate::rightpage::RightPage::Results;
        self.new_confirm_open = false;
        self.show_combined_zoom = false;
        self.show_results_window = false;
        self.results_win_mode = ResultsWinMode::default();
        self.results_win_filter = ResultsWinFilter::default();
        self.results_win_follow = true;
        self.results_win_wrap = true;
        self.output_window = None;
        self.edit_win = None;
        // The canvas's corner goes to the corner in sight, not under the menu.
        self.frame_view_pending = true;
        self.undo.clear();
        if let Some(s) = safety {
            self.undo.push(s);
        }
        self.redo.clear();
        self.dirty = true;
        self.last_save = Instant::now();
        self.status = t(lang, "새로 시작했습니다.").to_string();
    }

    pub(crate) fn add_node(&mut self, title: String, prompt: String, enabled: bool) {
        let _lang = self.config.lang;
        self.push_undo();
        // Infinite map: spawns at the current view center even after panning far away.
        // Falls back to a near-origin cascade when no view info exists yet (first run).
        let pos = match self.central_rect {
            Some(r) => {
                let z = self.zoom.max(0.001);
                let center = [
                    ((r[0] + r[2]) / 2.0 - self.canvas[0]) / z,
                    ((r[1] + r[3]) / 2.0 - self.canvas[1]) / z,
                ];
                view_spawn_pos(center, self.next_id)
            }
            None => cascade_pos(self.next_id),
        };
        // Moves the new card to a free spot so it never lands on an existing stack.
        let taken: Vec<[f32; 4]> = self
            .nodes
            .iter()
            .map(|n| {
                let [w, h] = n.canvas_size(self.zoom);
                [n.pos[0], n.pos[1], n.pos[0] + w, n.pos[1] + h]
            })
            .collect();
        // Skips the board clamp: spawning at a far-panned spot is normal,
        // and the board is a soft boundary at drag time.
        // The size a fresh card paints (the grid cell less its gap; the margin adds it back).
        let card = [crate::node::TILE_W - 8.0, crate::node::TILE_H - 16.0];
        let pos = find_free_spot(pos, card, &taken, 16.0);
        // Skips the panel clamp: pulling inward would stack onto existing cards.
        // Card-area clipping prevents menu overlap.
        self.nodes
            .push(PromptNode::new(self.next_id, title, prompt, enabled, pos));
        self.next_id += 1;
        self.mark_dirty();
    }

    /// "Prompt 4": the name of the next card made by hand. Counted from the cards on the
    /// canvas, not from `next_id`, which never goes back: with every card deleted the next
    /// one is "Prompt 1" again.
    pub(crate) fn next_prompt_title(&self) -> String {
        let form = t(self.config.lang, "프롬프트 {}");
        let (before, after) = form.split_once("{}").unwrap_or((form, ""));
        let number = |title: &str| -> Option<usize> {
            let n = title.strip_prefix(before)?.strip_suffix(after)?;
            n.parse().ok()
        };
        let used = self.nodes.iter().filter_map(|n| number(&n.title)).max();
        let n = used.unwrap_or(0).max(self.nodes.len()).saturating_add(1);
        form.replace("{}", &n.to_string())
    }

    /// A prompt card made by hand, simple unless that is turned off. Cards made for a file,
    /// a skill or an answer stay whole: the simple card has no place for what they hold.
    pub(crate) fn add_prompt_node(&mut self, title: String, prompt: String) {
        self.add_node(title, prompt, true);
        if self.config.new_simple
            && let Some(n) = self.nodes.last_mut()
        {
            n.set_view(crate::node::CardView::Prompt);
        }
    }

    /// "Add node" from the UI: adds and brings the new card into view.
    pub(crate) fn add_node_in_view(&mut self, title: String, prompt: String) {
        self.add_prompt_node(title, prompt);
        if let Some((id, pos)) = self.nodes.last().map(|n| (n.id, n.pos)) {
            // Zoomed out a new card is a speck among specks: picked, it is found, and it has
            // its resize knob.
            if self.zoom < crate::node::LAYOUT_ZOOM_FLOOR {
                self.selected.clear();
                self.selected.insert(id);
            }
            self.reveal(pos);
        }
    }

    /// Pans so a card at canvas `pos` is on screen. The free-spot search can place a new card
    /// beyond the visible canvas, and "added a node" with nothing new in view read as broken.
    pub(crate) fn reveal(&mut self, pos: [f32; 2]) {
        let Some(c) = self.central_rect else {
            return;
        };
        let z = self.zoom.max(crate::zoom::MIN_ZOOM);
        let (sx, sy) = (self.canvas[0] + pos[0] * z, self.canvas[1] + pos[1] * z);
        let w = (crate::node::TILE_W * z).min(c[2] - c[0]);
        let title_h = 120.0 * z.max(crate::node::LAYOUT_ZOOM_FLOOR);
        if sx < c[0] || sy < c[1] || sx + w > c[2] || sy + title_h > c[3] {
            self.canvas = [
                (c[0] + c[2]) / 2.0 - (pos[0] + 165.0) * z,
                c[1] + 24.0 - pos[1] * z,
            ];
        }
    }

    /// The cards for an undo step, sharing unchanged texts with the step before.
    /// The document extras for an undo step, shared with the step before when unchanged:
    /// every step copied the memory items (up to megabytes) that only a document swap uses.
    fn snap_extras(&self) -> std::sync::Arc<crate::versions::DocExtras> {
        match self.undo.last() {
            Some(s) if *s.extras == self.extras => std::sync::Arc::clone(&s.extras),
            _ => std::sync::Arc::new(self.extras.clone()),
        }
    }

    /// The document's extras with its AI answers, for the step before another document takes
    /// its place. Without them, undoing an "open" and saving wrote the first document's file
    /// with no answers, paid for as they were (12-26, A3).
    fn extras_with_answers(&self) -> std::sync::Arc<crate::versions::DocExtras> {
        std::sync::Arc::new(crate::versions::DocExtras {
            ai_answers: self.live_ai.saved(),
            ..self.extras.clone()
        })
    }

    /// Puts back the document extras of a step (`extras_with_answers`).
    fn take_back_extras(&mut self, extras: std::sync::Arc<crate::versions::DocExtras>) {
        self.extras = std::sync::Arc::unwrap_or_clone(extras);
        let answers = std::mem::take(&mut self.extras.ai_answers);
        self.live_ai.load(answers, false);
        self.ai_seen_upto = self.ai_newest();
    }

    /// The canvas as it is now, as an undo step.
    pub(crate) fn snap_here(&mut self) -> UndoSnap {
        UndoSnap {
            nodes: self.share_cards(),
            next_id: self.next_id,
            groups: self.groups.clone(),
            notes: self.notes.clone(),
            vars: self.vars.clone(),
            untrusted: self.untrusted,
            extras: self.snap_extras(),
            doc_swap: false,
            with_vars: false,
            doc_file: None,
        }
    }

    /// Snapshots before a structural change (max 50).
    pub(crate) fn push_undo(&mut self) {
        let snap = self.snap_here();
        self.push_snap(snap);
    }

    /// The steps made since `undo_serial` was `serial` become one, taken back together.
    pub(crate) fn merge_steps_since(&mut self, serial: u64) {
        let made = usize::try_from(self.undo_serial.saturating_sub(serial)).unwrap_or(usize::MAX);
        if made > 1 {
            let first = self.undo.len().saturating_sub(made);
            self.undo.truncate(first + 1);
        }
    }

    /// Undo for a text field: focusing it only remembers the state, and the first real change
    /// makes the step. Stepping on focus left empty undo steps and wiped redo on a mere click.
    pub(crate) fn settle_text_undo(&mut self, armed: bool, typed: bool) {
        if armed {
            self.focus_snap = Some(self.snap_here());
        } else if typed && let Some(snap) = self.focus_snap.take() {
            self.push_snap(snap);
        }
    }

    pub(crate) fn push_snap(&mut self, snap: UndoSnap) {
        // This step already covers the gesture: the release must not make another.
        self.press_fields.clear();
        if let Some((_, before)) = &mut self.key_fields {
            before.clear();
        }
        self.focus_snap = None;
        self.undo_serial += 1;
        self.undo_add(snap);
        self.redo.clear();
    }

    /// Puts a step on the undo list, and lets go of the oldest ones past its size: fifty
    /// runs of 2,000 cards with long answers held 827 MB.
    fn undo_add(&mut self, mut snap: UndoSnap) {
        let before = self.undo.last().map(|s| &s.nodes);
        let notes_before = self.undo.last().map(|s| s.notes.as_slice());
        snap.nodes.alone = snap.nodes.bytes_beside(before) + notes_bytes(&snap.notes, notes_before);
        self.undo.push(snap);
        let over = self.undo.len().saturating_sub(UNDO_STEPS);
        self.undo.drain(..over);
        self.trim_undo(UNDO_BYTES);
    }

    /// Lets go of the oldest steps while they hold more than `limit` together. What the
    /// first of them holds counts whole; each one after it, what it does not share.
    fn trim_undo(&mut self, limit: usize) {
        let mut later: usize = self.undo.iter().skip(1).map(|s| s.nodes.alone).sum();
        let mut from = 0;
        while self.undo.len() - from > UNDO_KEPT {
            let first = &self.undo[from];
            // Rows the canvas itself still has cost the list nothing.
            let whole =
                first.nodes.bytes_beside(None) + notes_bytes(&first.notes, Some(&self.notes));
            if whole + later <= limit {
                break;
            }
            from += 1;
            later -= self.undo[from].nodes.alone;
        }
        self.undo.drain(..from);
    }

    /// Keeps the state from before the press while a gesture may start (button held, nothing
    /// dragged yet). A slider or a resize corner changes its value in the very frame its drag
    /// starts, so a snapshot taken after the widgets already holds the new value. Taken once,
    /// on the press: taken every held frame, it copied the whole canvas 30 times a second.
    pub(crate) fn capture_frame_snap(&mut self, pressed: bool, pointer_down: bool) {
        if !pointer_down || self.dragging_prev {
            self.frame_snap = None;
            return;
        }
        if !pressed {
            // Held since the press: the press's snapshot (or none, once a gesture used it).
            return;
        }
        self.frame_snap = Some(self.snap_here());
    }

    /// Cards whose click-edited settings differ from when the pointer went down, on the frame
    /// it comes back up. Taken, so the side panel and the cards don't both make the step.
    pub(crate) fn take_press_changes(
        &mut self,
        released: bool,
    ) -> Vec<(usize, crate::node::NodeFields)> {
        if !released {
            return Vec::new();
        }
        let changed = self.changed_since(&self.press_fields);
        if !changed.is_empty() {
            self.press_fields.clear();
        }
        changed
    }

    /// Remembers the cards' settings when the keyboard goes to another box.
    pub(crate) fn capture_key_fields(&mut self, focused: Option<egui::Id>) {
        if self.key_fields.as_ref().map(|k| k.0) != focused {
            self.key_fields = focused.map(|id| {
                let fields = self
                    .nodes
                    .iter()
                    .map(|n| (n.id, crate::node::NodeFields::of(n)));
                (id, fields.collect())
            });
        }
    }

    /// A setting changed from the keyboard is one step to undo, however many keys it took:
    /// only dragging a number made one, so Ctrl+Z took back the step before (12-22, L16).
    pub(crate) fn settle_keyed_undo(&mut self) {
        let Some((_, before)) = &self.key_fields else {
            return;
        };
        let changed = self.changed_since(before);
        if !changed.is_empty() {
            self.push_undo_clicked(&changed);
        }
    }

    /// Those of `before` whose card has other settings now. The cards by their number: each
    /// looked for in the whole list, a click on a canvas of 5,000 took cards² steps.
    pub(crate) fn changed_since(
        &self,
        before: &[(usize, crate::node::NodeFields)],
    ) -> Vec<(usize, crate::node::NodeFields)> {
        if before.is_empty() {
            return Vec::new();
        }
        let now: std::collections::HashMap<usize, &PromptNode> =
            self.nodes.iter().map(|n| (n.id, n)).collect();
        before
            .iter()
            .filter(|(id, was)| {
                now.get(id)
                    .is_some_and(|n| crate::node::NodeFields::of(n) != *was)
            })
            .cloned()
            .collect()
    }

    /// Undo point for a gesture detected this frame: the pre-frame state when there is one.
    pub(crate) fn push_undo_gesture(&mut self) {
        self.push_undo_clicked(&[]);
    }

    /// Like `push_undo_gesture`, for a frame where clicks already changed some cards'
    /// settings: without a pre-press snapshot, the step gets those settings as they were.
    pub(crate) fn push_undo_clicked(&mut self, before: &[(usize, crate::node::NodeFields)]) {
        match self.frame_snap.take() {
            Some(snap) => self.push_snap(snap),
            None if before.is_empty() => self.push_undo(),
            None => {
                let mut nodes = self.nodes.clone();
                for (id, fields) in before {
                    if let Some(n) = nodes.iter_mut().find(|n| n.id == *id) {
                        fields.apply(n);
                    }
                }
                let prev = self.last_cards.as_ref();
                let prev = prev.or_else(|| self.undo.last().map(|s| &s.nodes));
                self.push_snap(UndoSnap {
                    nodes: SnapNodes::of(&mut nodes, prev),
                    next_id: self.next_id,
                    groups: self.groups.clone(),
                    notes: self.notes.clone(),
                    vars: self.vars.clone(),
                    untrusted: self.untrusted,
                    extras: self.snap_extras(),
                    doc_swap: false,
                    with_vars: false,
                    doc_file: None,
                });
            }
        }
    }

    pub(crate) fn undo(&mut self) {
        let lang = self.config.lang;
        self.focus_snap = None;
        // A step that would put back what is already there is passed over: typing in a table
        // cell left one behind when the cell's own Ctrl+Z took the words back, and the next
        // Ctrl+Z said "undone" and changed nothing.
        while let Some(top) = self.undo.last() {
            let same = !top.doc_swap
                && top.notes == self.notes
                && top.groups == self.groups
                && (!top.with_vars || top.vars == self.vars)
                && top.untrusted == self.untrusted;
            let same = same && top.nodes.same_cards(&mut self.nodes);
            if !same {
                break;
            }
            self.undo.pop();
        }
        if let Some(snap) = self.undo.pop() {
            self.undo_serial += 1;
            // The document this one takes the place of could not be saved: said after.
            let unsaved = (snap.doc_swap && !self.settle_doc_save()).then(|| self.status.clone());
            let extras = if snap.doc_swap {
                self.extras_with_answers()
            } else {
                self.snap_extras()
            };
            let nodes = self.share_cards();
            self.redo.push(UndoSnap {
                nodes,
                next_id: self.next_id,
                groups: self.groups.clone(),
                notes: self.notes.clone(),
                vars: self.vars.clone(),
                untrusted: self.untrusted,
                extras,
                doc_swap: snap.doc_swap,
                with_vars: snap.with_vars,
                doc_file: snap.doc_swap.then(|| self.doc_file()),
            });
            let live = std::mem::replace(&mut self.nodes, snap.nodes.into_nodes());
            if snap.doc_swap {
                // Same ids, unrelated cards: nothing carries over between documents.
                self.forget_document_state();
            } else {
                // Restores only the structure, keeping just-received outputs.
                restore_results(&live, &mut self.nodes);
                let had = live.iter().any(|n| !n.output.trim().is_empty());
                self.analysis_follows_results(had);
            }
            self.prune_stale_refs();
            // Never back within a document: a new card would inherit a removed card's id,
            // and with it that card's widget state.
            self.next_id = if snap.doc_swap {
                snap.next_id
            } else {
                self.next_id.max(snap.next_id)
            };
            self.groups = snap.groups;
            self.notes = snap.notes;
            if snap.doc_swap {
                self.vars = snap.vars;
                self.take_back_extras(snap.extras);
                if let Some(file) = snap.doc_file {
                    self.set_doc_file(file);
                }
            } else if snap.with_vars {
                self.vars = snap.vars;
            }
            // Undoing a foreign paste takes its distrust away too (trusting clears every step).
            self.untrusted = snap.untrusted;
            self.keep_live_jobs();
            // What came back is not a change made from the keyboard: with a widget focused
            // it became a step of its own and took the redo steps away (12-23, u2).
            self.key_fields = None;
            self.status = unsaved.unwrap_or_else(|| t(lang, "되돌렸습니다.").to_string());
            self.mark_dirty();
        }
    }

    pub(crate) fn redo(&mut self) {
        let lang = self.config.lang;
        self.focus_snap = None;
        if let Some(snap) = self.redo.pop() {
            self.undo_serial += 1;
            let unsaved = (snap.doc_swap && !self.settle_doc_save()).then(|| self.status.clone());
            let nodes = self.share_cards();
            let extras = if snap.doc_swap {
                self.extras_with_answers()
            } else {
                self.snap_extras()
            };
            self.undo_add(UndoSnap {
                nodes,
                next_id: self.next_id,
                groups: self.groups.clone(),
                notes: self.notes.clone(),
                vars: self.vars.clone(),
                untrusted: self.untrusted,
                extras,
                doc_swap: snap.doc_swap,
                with_vars: snap.with_vars,
                doc_file: snap.doc_swap.then(|| self.doc_file()),
            });
            let live = std::mem::replace(&mut self.nodes, snap.nodes.into_nodes());
            if snap.doc_swap {
                self.forget_document_state();
            } else {
                restore_results(&live, &mut self.nodes);
                let had = live.iter().any(|n| !n.output.trim().is_empty());
                self.analysis_follows_results(had);
            }
            self.prune_stale_refs();
            // Never back within a document: a new card would inherit a removed card's id,
            // and with it that card's widget state.
            self.next_id = if snap.doc_swap {
                snap.next_id
            } else {
                self.next_id.max(snap.next_id)
            };
            self.groups = snap.groups;
            self.notes = snap.notes;
            if snap.doc_swap {
                self.vars = snap.vars;
                self.take_back_extras(snap.extras);
                if let Some(file) = snap.doc_file {
                    self.set_doc_file(file);
                }
            } else if snap.with_vars {
                self.vars = snap.vars;
            }
            // Undoing a foreign paste takes its distrust away too (trusting clears every step).
            self.untrusted = snap.untrusted;
            self.keep_live_jobs();
            self.key_fields = None;
            self.status = unsaved.unwrap_or_else(|| t(lang, "다시 적용했습니다.").to_string());
            self.mark_dirty();
        }
    }

    /// After undo/redo: keeps running jobs (and their batch) for nodes that still exist,
    /// so undoing a card move no longer silently abandons a batch.
    fn keep_live_jobs(&mut self) {
        let live: HashSet<usize> = self.nodes.iter().map(|n| n.id).collect();
        let dropped: Vec<usize> = self
            .pending
            .keys()
            .copied()
            .filter(|id| !live.contains(id))
            .collect();
        for id in dropped {
            // Its run paid for what was sent, though no card is left to show it.
            if let Some(job) = self.pending.remove(&id) {
                let half = self.runctl.batched.contains(&id);
                self.keep_bill(id, job, String::new(), half);
            }
        }
        let gone: Vec<usize> = self
            .batch
            .queue()
            .iter()
            .copied()
            .filter(|id| !live.contains(id))
            .collect();
        for id in gone.iter().copied() {
            self.batch_drop(id);
        }
        let dead: Vec<usize> = self
            .judge_wait
            .iter()
            .filter(|(j, waits)| !live.contains(j) || waits.iter().any(|w| !live.contains(w)))
            .map(|(j, _)| *j)
            .collect();
        for id in dead {
            self.abandon_judge_waits(id);
        }
        self.approvals.retain(|id, _| live.contains(id));
        self.runctl.held.retain(|id, _| live.contains(id));
        self.runctl.cleared.retain(|id| live.contains(id));
        self.runctl.held_text.retain(|id, _| live.contains(id));
        self.streams.retain(|id, _| live.contains(id));
        if self.batch.queue().is_empty() {
            self.end_emptied_batch();
        } else if !gone.is_empty() {
            // Nodes that waited for a removed one go on.
            self.launch_ready(None);
            self.finish_batch_if_idle();
        }
    }

    /// Per-node run state that only makes sense while its jobs run (node ids restart at 1
    /// in a new document, so none of it may outlive one).
    pub(crate) fn clear_runtime_maps(&mut self) {
        self.judge_wait.clear();
        self.judge_rounds.clear();
        self.judge_candidates.clear();
        self.approvals.clear();
        self.mcp_asks.clear();
        self.streams.clear();
        self.write_on.clear();
        self.skill_ab.clear();
        self.runctl.clear_jobs();
    }

    /// Everything keyed by a node id or tied to the outgoing document. Ids restart per
    /// document, so selection, link mode, jobs or an open output window would otherwise
    /// land on an unrelated card that happens to share the number.
    pub(crate) fn forget_document_state(&mut self) {
        if self.batch.is_active() {
            self.end_run_record(crate::runctl::RunState::Cancelled);
        }
        self.reset_ui_memory = true;
        self.file_dialogs.forget();
        self.pending.clear();
        self.batch = BatchState::Idle;
        self.clear_runtime_maps();
        self.runctl.forget_document();
        self.blueprint_job = None;
        // A "really remove" or a name edit was armed by index on the outgoing document's
        // list: kept, one click removed the next document's entry at that place.
        self.confirm_remove = None;
        self.text_drops.clear();
        self.name_edit = None;
        // The answers speak of the outgoing document's results.
        self.live_ai.clear();
        // A run to be checked when it ends was the outgoing document's: kept, the next
        // document's run (or none) sent a paid message about its nodes (12-24).
        self.assist.follow = None;
        // An evaluation suite grades a node id of the outgoing document and runs its rows
        // there: on the new canvas it graded an unrelated card and ran paid rows on it.
        self.suite_drive = None;
        self.seen = Seen::default();
        self.blueprint_batch = None;
        self.blueprint_count = None;
        self.blueprint_ai = None;
        self.blueprint_joins.clear();
        self.blueprint_preview = None;
        self.blueprint_extra.clear();
        self.focus_snap = None;
        // Its cards have the same numbers as the next document's.
        self.last_cards = None;
        self.autosave_cards = None;
        self.selected.clear();
        self.touched.clear();
        self.linking = None;
        self.press_pos = None;
        self.band_start = None;
        self.confirm_delete = None;
        self.confirm_multi_delete = None;
        self.editing_title = None;
        self.title_focus_pending = false;
        self.tool_menu_for = None;
        self.output_window = None;
        self.edit_win = None;
        self.open_ctx.clear();
        self.prev_open.clear();
        self.link_add_open.clear();
        self.note_bar = None;
        self.memo_format = None;
        self.node_textures.clear();
        self.note_textures.clear();
        // The results list's filter, row heights and row to scroll to were the outgoing
        // document's: "failed only" stayed on for the next one.
        self.results_filter = crate::cards::ResultsFilter::All;
        self.result_heights.clear();
        self.results_search.clear();
        self.results_found = None;
        self.scroll_results_to = None;
        self.opening = None;
    }

    /// The card whose output port a press at `p` grabs. Ports are drawn under cards and notes,
    /// so a press on any of those belongs to what is visible there, not to the port beneath.
    pub(crate) fn port_press_target(&self, p: egui::Pos2) -> Option<usize> {
        let at = [p.x, p.y];
        let z = self.zoom;
        let covered = self
            .nodes
            .iter()
            .filter_map(|n| n.last_rect)
            .any(|r| point_in_rect(at, r))
            // A speck of a card has its resize knob outside it, by the port.
            || (z < crate::node::LAYOUT_ZOOM_FLOOR
                && self.selected.len() == 1
                && self
                    .nodes
                    .iter()
                    .filter(|n| self.selected.contains(&n.id))
                    .filter_map(|n| crate::cards::tile_knob(n.last_rect?))
                    .any(|k| k.contains(p)))
            || self.notes.iter().any(|n| {
                let x = self.canvas[0] + n.pos[0] * z;
                let y = self.canvas[1] + n.pos[1] * z;
                point_in_rect(at, [x, y, x + n.size[0] * z, y + n.size[1] * z])
            });
        if covered {
            return None;
        }
        self.nodes
            .iter()
            .rev()
            .find_map(|n| {
                let port = out_port(n.last_rect?);
                (p.distance(egui::pos2(port[0], port[1])) < PORT_HIT).then_some(n.id)
            })
            .or_else(|| self.note_port_at(p))
    }

    /// Stops all running jobs.
    pub(crate) fn cancel_all(&mut self) {
        let lang = self.config.lang;
        // Stopped by hand: its results are not what the person wanted looked at.
        self.assist.follow = None;
        let n = self.pending.len() + self.runctl.retry.len();
        if let BatchState::Running {
            queue,
            done,
            failed,
            ..
        } = &self.batch
        {
            // "Run the failed ones again" also takes what never finished.
            let mut again = failed.clone();
            again.extend(queue.iter().filter(|id| !done.contains(id)));
            self.runctl.last_batch = Some(crate::runctl::LastBatch::ended(
                queue.clone(),
                again,
                &self.nodes,
                self.runctl.last_batch.as_ref(),
            ));
        }
        self.end_run_record(crate::runctl::RunState::Cancelled);
        // What was running says it was stopped, as a single cancel does: it kept the last
        // run's answer and the green "done" of a run that never ended.
        let stopped: Vec<usize> = self
            .pending
            .keys()
            .chain(self.runctl.retry.keys())
            .copied()
            .collect();
        for id in stopped {
            let spent = self.runctl.carried.remove(&id);
            if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
                Self::stash_output(node);
                node.output = t(lang, "[취소됨] {e}")
                    .replace("{e}", &crate::run::JobError::Cancelled.display(lang));
                if let Some((u, cost)) = spent {
                    node.last_usage = Some(u);
                    node.last_cost = cost;
                }
            }
        }
        if n > 0 {
            self.mark_dirty();
        }
        for (id, job) in std::mem::take(&mut self.pending) {
            let model = self.model_sent(id);
            let half = self.runctl.batched.contains(&id);
            self.keep_bill(id, job, model, half);
        }
        self.batch = BatchState::Idle;
        self.clear_runtime_maps();
        // "Stop everything" stops a running suite too, not just its current row.
        if let Some(drive) = self.suite_drive.as_mut() {
            drive.stop = true;
        }
        // Judge feedback belongs to rounds that will not run now.
        for n in self.nodes.iter_mut() {
            n.feedback = None;
        }
        self.status = if n > 0 {
            t(lang, "전체 {n}개 작업을 멈췄습니다.").replace("{n}", &n.to_string())
        } else {
            t(lang, "진행 중인 작업이 없습니다.").to_string()
        };
    }

    /// Drops one node from the batch queue (for individual cancel).
    pub(crate) fn batch_drop(&mut self, id: usize) {
        if let BatchState::Running {
            queue,
            done,
            failed,
            ..
        } = &mut self.batch
        {
            queue.retain(|c| *c != id);
            done.retain(|c| *c != id);
            failed.retain(|c| *c != id);
        }
    }

    /// Cleans up residue after a document swap: dangling id refs, selection, open states.
    pub(crate) fn prune_stale_refs(&mut self) {
        let live: std::collections::HashSet<usize> = self.nodes.iter().map(|n| n.id).collect();
        for n in self.nodes.iter_mut() {
            n.inputs.retain(|c| *c != n.id && live.contains(c));
            n.prune_branches();
        }
        self.selected.retain(|id| live.contains(id));
        self.open_ctx.retain(|(nid, _)| live.contains(nid));
        self.prev_open.retain(|id| live.contains(id));
        if let Some(id) = self.tool_menu_for
            && !live.contains(&id)
        {
            self.tool_menu_for = None;
        }
        if let Some(id) = self.editing_title
            && !live.contains(&id)
        {
            self.editing_title = None;
        }
        if let Some(id) = self.linking
            && !live.contains(&id)
            && self.linking_note().is_none()
        {
            self.linking = None;
        }
        self.confirm_delete = self.confirm_delete.filter(|(cid, _)| live.contains(cid));
        self.confirm_multi_delete = None;
        self.band_start = None;
        self.link_add_open.retain(|id| live.contains(id));
        // Runtime maps keyed by a node that is gone (an undo can remove a running node).
        self.judge_wait.retain(|id, _| live.contains(id));
        self.judge_rounds.retain(|id, _| live.contains(id));
        self.judge_candidates.retain(|id, _| live.contains(id));
        self.streams.retain(|id, _| live.contains(id));
        self.approvals.retain(|id, _| live.contains(id));
        for id in self.runctl.waiting_nodes() {
            if !live.contains(&id) {
                self.runctl.forget_node(id);
            }
        }
        self.skill_ab
            .retain(|(a, b, ..)| live.contains(a) && live.contains(b));
        if self.output_window.is_some_and(|id| !live.contains(&id)) {
            self.output_window = None;
        }
        self.purge_stale_textures();
    }

    /// Replaces the canvas with an opened/imported document.
    /// A file may come from someone else, so only the canvas and display settings are taken.
    /// Everything that can send data or run code stays local: provider, endpoint, model, keys,
    /// alarm webhooks, the start schedule, and MCP server commands. Imported node schedules
    /// are switched off and media paths outside this app's media folder are dropped,
    /// so nothing in the file runs or opens without a click. Tests open a file this way, as
    /// someone else's; the app through `open_from_path`.
    #[cfg(test)]
    pub(crate) fn apply_doc(&mut self, doc: StoredDoc) {
        self.apply_doc_as(doc, false);
    }

    /// `apply_doc`; `own`: the file is one this app wrote, unchanged since (`is_own_doc`),
    /// so the card pictures the person picked stay (dropped, every reopening lost them).
    pub(crate) fn apply_doc_as(&mut self, doc: StoredDoc, own: bool) {
        self.push_undo();
        let file = self.doc_file();
        let extras = self.extras_with_answers();
        if let Some(snap) = self.undo.last_mut() {
            snap.doc_swap = true;
            snap.doc_file = Some(file);
            snap.extras = extras;
        }
        let mut nodes = doc.nodes;
        for node in nodes.iter_mut() {
            node.sched.enabled = false;
            node.sched.next_due = None;
            node.sched.runs_done = 0;
            node.watch_files = false;
            // The file cannot vouch for itself.
            node.trust_inputs = false;
            // A file from elsewhere must not name what gets sent to the model from this PC.
            node.attachments.clear();
            if node
                .audio_path
                .as_deref()
                .is_some_and(|p| !crate::media::is_own_media(p))
            {
                node.audio_path = None;
            }
            // As audio: with "see images" a picture is sent to the model, so a path the file
            // names on this PC (or a share) is not kept; the app's own media is, and the
            // pictures of a document this app wrote.
            if !own
                && node
                    .image_path
                    .as_deref()
                    .is_some_and(|p| !crate::media::is_own_media(p))
            {
                node.image_path = None;
            }
            // A form names a file on this PC, read into what the node saves.
            if !own {
                node.form_file = None;
            }
            crate::store::sanitize_node_floats(node);
        }
        crate::media::keep_old_media(&mut nodes);
        self.nodes = nodes;
        self.next_id = doc.next_id.max(1);
        self.groups = doc.groups.clone();
        self.notes = doc.notes.clone();
        crate::node::clean_note_images(&mut self.notes);
        crate::node::clean_note_tables(&mut self.notes);
        self.note_cell = None;
        self.table_sel = None;
        self.drop_notes();
        self.vars = doc.vars.clone();
        // The file's lineage: its versions and suites go on under the same id.
        self.extras = doc.extras.clone();
        let answers = std::mem::take(&mut self.extras.ai_answers);
        // Its memory cannot vouch for itself either.
        for item in self.extras.memory.iter_mut() {
            item.outside = true;
        }
        // An id with nothing to name a folder by had no history to go on with.
        if crate::versions::safe_id(&self.extras.doc_id).is_none() {
            self.extras.doc_id = crate::versions::new_doc_id();
        }
        // Listed by what the file may set, so a setting added later stays local by default.
        // Trust is not among them: whoever wrote the file, nobody here has looked at it.
        // Not the language: it is how this PC reads the app, and someone else's canvas
        // switched it (and Ctrl+Z did not switch it back).
        let file = doc.config;
        self.config.mode = file.mode;
        // Not the design either, for the same reason: opened, a canvas saved in another one
        // took off the design picked here (12-24, D6).
        self.config.canvas_bg = file.canvas_bg;
        self.config.grid = file.grid;
        self.config.board_w = file.board_w;
        self.config.board_h = file.board_h;
        self.config.board_unlimited = file.board_unlimited;
        self.config.image_h = file.image_h;
        self.config.text_size = file.text_size;
        self.config.text_mono = file.text_mono;
        self.config.snap_grid = file.snap_grid;
        self.canvas = doc.canvas;
        self.zoom = clamp_zoom(doc.zoom);
        // A wholesale document swap invalidates previous selection, open, link and job states.
        self.forget_document_state();
        // Its answers came from elsewhere too: they count as outside text.
        self.live_ai.load(answers, true);
        // Somebody else's words, in whatever kind of card: the assistant reads them all, and
        // was told by them what to do (12-24). Runs ask only for the cards that act.
        self.untrusted = doc.untrusted
            || (!own && !self.nodes.is_empty())
            || self.nodes.iter().any(|n| n.needs_trust());
        self.prune_stale_refs();
        self.status = t(self.config.lang, "캔버스를 가져왔습니다.").to_string();
        self.mark_dirty();
    }

    /// Drops thumbnail caches for missing nodes. Handles are held by egui,
    /// so removing them from the map releases them from the GPU next frame.
    pub(crate) fn purge_stale_textures(&mut self) {
        let live: std::collections::HashSet<usize> = self.nodes.iter().map(|n| n.id).collect();
        self.node_textures.retain_ids(|id| live.contains(id));
        let notes: std::collections::HashSet<usize> = self.notes.iter().map(|n| n.id).collect();
        self.note_textures.retain_ids(|id| notes.contains(id));
    }

    /// Converts unix seconds into a relative time like "N minutes ago".
    pub(crate) fn ago_text(lang: Lang, done: u64) -> String {
        let d = unix_now().saturating_sub(done);
        if d < 60 {
            t(lang, "{}초 전").replace("{}", &d.to_string())
        } else if d < 3600 {
            t(lang, "{}분 전").replace("{}", &(d / 60).to_string())
        } else if d < 86400 {
            t(lang, "{}시간 전").replace("{}", &(d / 3600).to_string())
        } else {
            t(lang, "{}일 전").replace("{}", &(d / 86400).to_string())
        }
    }

    /// Viewport center. Used as the anchor for button/shortcut zoom.
    pub(crate) fn zoom_center(&self) -> [f32; 2] {
        match self.central_rect {
            Some(r) => [(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0],
            None => [550.0, 350.0],
        }
    }

    /// Brings a node to the view center (for search jump).
    /// Every node of the running batch was removed: the run ends as cancelled, with its
    /// record closed and its run-only settings dropped. Set idle directly, `canvas_get_run`
    /// kept saying "running" and the next run inherited its values and discount.
    pub(crate) fn end_emptied_batch(&mut self) {
        if self.batch.is_active() {
            self.end_run_record(crate::runctl::RunState::Cancelled);
        }
        self.runctl.vars_override = None;
        self.runctl.vars_from_suite = false;
        if self.suite_drive.is_none() {
            self.runctl.set_suite_state(None);
        }
        self.runctl.discount = false;
        self.runctl.force_chain = false;
        // A replay's recording and a resume's leftovers were this run's too: kept, the
        // next normal run replayed and every node failed with "no answer recorded".
        self.runctl.replay = None;
        self.runctl.reattach.clear();
        self.runctl.unknown.clear();
        self.trace_id = None;
        self.batch = BatchState::Idle;
    }

    /// Nodes waiting for a person (an approval, a check before running), in canvas order.
    pub(crate) fn waiting_for_person(&self) -> Vec<usize> {
        self.nodes
            .iter()
            .map(|n| n.id)
            .filter(|id| self.approvals.contains_key(id))
            .collect()
    }

    /// Brings a waiting node into view at a zoom where its card shows its buttons, and
    /// selects it.
    pub(crate) fn show_waiting_node(&mut self, id: usize) {
        if !self.nodes.iter().any(|n| n.id == id) {
            return;
        }
        if self.zoom < crate::node::LAYOUT_ZOOM_FLOOR {
            self.zoom = 1.0;
        }
        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
            // A size measured at the old zoom would center it wrong.
            n.last_rect = None;
        }
        self.selected.clear();
        self.selected.insert(id);
        self.focus_node(id);
        // Again once the card is laid out at this zoom.
        self.refocus = Some((id, 1));
    }

    /// The nodes that failed or were skipped, in id order.
    pub(crate) fn failed_nodes(&self) -> Vec<usize> {
        let lang = self.config.lang;
        let mut failed: Vec<usize> = self
            .nodes
            .iter()
            .filter(|n| crate::cards::went_wrong(lang, n))
            .map(|n| n.id)
            .collect();
        failed.sort_unstable();
        failed
    }

    /// Selects and shows the next failed (or skipped) node after the selected one, round
    /// the canvas in id order. Says so when there is none.
    pub(crate) fn focus_next_failed(&mut self) {
        let lang = self.config.lang;
        let failed = self.failed_nodes();
        let after = self.selected.iter().copied().max().unwrap_or(0);
        let Some(next) = failed
            .iter()
            .copied()
            .find(|id| *id > after)
            .or_else(|| failed.first().copied())
        else {
            self.status = t(lang, "실패한 노드가 없습니다.").to_string();
            return;
        };
        let place = failed.iter().position(|id| *id == next).unwrap_or(0) + 1;
        self.selected.clear();
        self.selected.insert(next);
        self.focus_node(next);
        self.scroll_results_to = Some(next);
        self.status = t(lang, "실패 {i}/{n}")
            .replace("{i}", &place.to_string())
            .replace("{n}", &failed.len().to_string());
    }

    /// Full size, with card `id` in the middle.
    pub(crate) fn zoom_to_card(&mut self, id: usize) {
        let center = self.zoom_center();
        let (canvas, zoom) = crate::zoom::step_zoom_at_point(
            self.canvas,
            self.zoom,
            1.0 / self.zoom.max(crate::zoom::MIN_ZOOM),
            center,
        );
        self.canvas = canvas;
        self.zoom = zoom;
        self.focus_node(id);
        // The card's rect is still the old zoom's: center again on the real one.
        self.refocus = Some((id, 1));
    }

    pub(crate) fn focus_node(&mut self, id: usize) {
        let lang = self.config.lang;
        let Some(node) = self.nodes.iter().find(|n| n.id == id) else {
            return;
        };
        let (cx, cy) = match self.clear_view() {
            Some(r) => ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0),
            None => (550.0, 350.0),
        };
        // Centers on the real card size when known, otherwise uses the existing estimate.
        let (hw, hh) = match node.last_rect {
            Some(r) => ((r[2] - r[0]) / 2.0, (r[3] - r[1]) / 2.0),
            None => (150.0 * self.zoom, 60.0 * self.zoom),
        };
        self.canvas = [
            cx - node.pos[0] * self.zoom - hw,
            cy - node.pos[1] * self.zoom - hh,
        ];
        self.status = t(lang, "'{}'로 이동했습니다.").replace("{}", &node.title);
        self.mark_dirty();
    }

    /// Fits zoom and position so all nodes are visible.
    pub(crate) fn fit_view(&mut self) {
        let lang = self.config.lang;
        let ids: Vec<usize> = self.nodes.iter().map(|n| n.id).collect();
        // Notes and group frames are part of the work too.
        let around: Vec<[f32; 4]> = self
            .notes
            .iter()
            .map(|n| {
                [
                    n.pos[0],
                    n.pos[1],
                    n.pos[0] + n.size[0],
                    n.pos[1] + n.size[1],
                ]
            })
            .chain(self.groups.iter().map(|g| g.rect))
            .collect();
        if self.fit_area(&ids, &around) {
            self.status = t(lang, "전체 보기로 맞췄습니다.").to_string();
        }
    }

    /// Fits zoom and position so the given nodes fill the visible canvas. False when none.
    pub(crate) fn fit_nodes(&mut self, ids: &[usize]) -> bool {
        self.fit_area(ids, &[])
    }

    /// The part of the canvas that can be seen: beside the assistant's widget when that is
    /// open over it and leaves a card's width, else all of it.
    pub(crate) fn clear_view(&self) -> Option<[f32; 4]> {
        let c = self.central_rect?;
        let Some(w) = self.assist.over else {
            return Some(c);
        };
        let (left, right) = (w[0].min(c[2]) - c[0], c[2] - w[2].max(c[0]));
        if left.max(right) < 300.0 {
            return Some(c);
        }
        Some(if left >= right {
            [c[0], c[1], w[0].min(c[2]), c[3]]
        } else {
            [w[2].max(c[0]), c[1], c[2], c[3]]
        })
    }

    /// Where the minimap's bottom right corner goes: the canvas's own, or beside the
    /// assistant's widget when that is over it there. All that could be seen of the map was
    /// an edge of its frame (12-24, on a real window). None when that leaves no room for it.
    pub(crate) fn minimap_corner(&self) -> Option<[f32; 2]> {
        let c = self.central_rect?;
        let hits = |at: [f32; 2], r: Option<[f32; 4]>| {
            r.is_some_and(|r| {
                let (left, top) = (at[0] - MINIMAP_ROOM[0], at[1] - MINIMAP_ROOM[1]);
                r[0] < at[0] && left < r[2] && r[1] < at[1] && top < r[3]
            })
        };
        let own = [c[2] - 10.0, c[3] - 10.0];
        if !hits(own, self.assist.over) {
            return Some(own);
        }
        let v = self.clear_view()?;
        let beside = [v[2] - 10.0, v[3] - 10.0];
        let taken = hits(beside, self.assist.over) || hits(beside, self.zoom_bar_rect);
        (!taken).then_some(beside)
    }

    fn fit_area(&mut self, ids: &[usize], around: &[[f32; 4]]) -> bool {
        // The minimap's corner, when that is in the part that can be seen.
        let map = self.show_minimap
            && match (self.clear_view(), self.minimap_corner()) {
                (Some(v), Some(at)) => v[0] < at[0] && at[0] <= v[2],
                (Some(_), None) => false,
                _ => true,
            };
        let (ox, oy, w, h) = match self.clear_view() {
            Some(r) => (r[0], r[1], r[2] - r[0], r[3] - r[1]),
            None => (0.0, 0.0, 1100.0, 700.0),
        };
        if self.nodes.is_empty() && around.is_empty() {
            self.zoom = 1.0;
            self.canvas = [0.0, 0.0];
            return false;
        }
        // Normalizes per-node bounds to canvas coords (last_rect is in screen coords).
        let (mut bx0, mut by0, mut bx1, mut by1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let mut any = false;
        for n in self.nodes.iter().filter(|n| ids.contains(&n.id)) {
            any = true;
            // pos is the canvas truth; the size comes from the last frame (zoom-floored).
            let [w, h] = n.canvas_size(self.zoom);
            let (nx0, ny0, nx1, ny1) = (n.pos[0], n.pos[1], n.pos[0] + w, n.pos[1] + h);
            bx0 = bx0.min(nx0);
            by0 = by0.min(ny0);
            bx1 = bx1.max(nx1);
            by1 = by1.max(ny1);
        }
        for r in around {
            any = true;
            bx0 = bx0.min(r[0]);
            by0 = by0.min(r[1]);
            bx1 = bx1.max(r[2]);
            by1 = by1.max(r[3]);
        }
        if !any {
            return false;
        }
        let bw = (bx1 - bx0).max(1.0);
        let bh = (by1 - by0).max(1.0);
        // The minimap covers the bottom-right corner: leave its width or its height free,
        // whichever costs less zoom, so the fitted cards are not under it.
        let fit = |w: f32, h: f32| ((w - 80.0) / bw).min((h - 80.0) / bh);
        let (w, h) = if map {
            let beside = fit(w - MINIMAP_ROOM[0], h);
            let above = fit(w, h - MINIMAP_ROOM[1]);
            if beside >= above {
                (w - MINIMAP_ROOM[0], h)
            } else {
                (w, h - MINIMAP_ROOM[1])
            }
        } else {
            (w, h)
        };
        // Never zoom in past 100% just because the selection is small.
        let zoom = clamp_zoom(fit(w, h).min(1.0));
        self.zoom = zoom;
        // Centered in the visible canvas. It was placed at screen x=40, under the left menu.
        self.canvas = [
            ox + (w - bw * zoom) / 2.0 - bx0 * zoom,
            oy + (h - bh * zoom) / 2.0 - by0 * zoom,
        ];
        self.mark_dirty();
        true
    }

    /// One zoom step around the middle of the view (`factor` > 1 zooms in).
    pub(crate) fn zoom_step(&mut self, factor: f32) {
        let center = self.zoom_center();
        let target = (self.zoom * factor).max(self.zoom_floor().min(self.zoom));
        let (canvas, zoom) = crate::zoom::step_zoom_at_point(
            self.canvas,
            self.zoom,
            target / self.zoom.max(crate::zoom::MIN_ZOOM),
            center,
        );
        self.canvas = canvas;
        self.zoom = zoom;
        self.mark_dirty();
    }

    /// How far zooming out goes: half the zoom that fits everything, and never past 5%
    /// unless the canvas is that big. At 0.1% the canvas was a dot and lost.
    pub(crate) fn zoom_floor(&self) -> f32 {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let mut grow = |r: [f32; 4]| {
            x0 = x0.min(r[0]);
            y0 = y0.min(r[1]);
            x1 = x1.max(r[2]);
            y1 = y1.max(r[3]);
        };
        for n in &self.nodes {
            let [w, h] = n.canvas_size(self.zoom);
            grow([n.pos[0], n.pos[1], n.pos[0] + w, n.pos[1] + h]);
        }
        for g in &self.groups {
            grow(g.rect);
        }
        for n in &self.notes {
            grow([
                n.pos[0],
                n.pos[1],
                n.pos[0] + n.size[0],
                n.pos[1] + n.size[1],
            ]);
        }
        let (vw, vh) = self
            .central_rect
            .map_or((1100.0, 700.0), |r| (r[2] - r[0], r[3] - r[1]));
        if x1 <= x0 || y1 <= y0 {
            return 0.05;
        }
        let fit = (vw / (x1 - x0)).min(vh / (y1 - y0));
        (fit * 0.5).clamp(crate::zoom::MIN_ZOOM, 0.05)
    }

    /// 100%, keeping the middle of the view where it is.
    pub(crate) fn zoom_reset(&mut self) {
        let center = self.zoom_center();
        self.canvas = crate::zoom::anchored_canvas(self.canvas, center, self.zoom, 1.0);
        self.zoom = 1.0;
        self.mark_dirty();
    }

    /// 100%, with the canvas's origin at the view's corner (window (0,0) is under the menu).
    pub(crate) fn zoom_home(&mut self) {
        self.zoom = 1.0;
        self.canvas = self.central_rect.map_or([0.0, 0.0], |r| [r[0], r[1]]);
        self.mark_dirty();
    }

    /// Screen point to canvas coordinates.
    pub(crate) fn to_canvas(&self, p: [f32; 2]) -> [f32; 2] {
        let z = self.zoom.max(crate::zoom::MIN_ZOOM);
        [(p[0] - self.canvas[0]) / z, (p[1] - self.canvas[1]) / z]
    }

    pub(crate) fn select_all(&mut self) {
        let lang = self.config.lang;
        self.drop_notes();
        self.selected = self.nodes.iter().map(|n| n.id).collect();
        let notes: Vec<usize> = self.notes.iter().map(|n| n.id).collect();
        let said = if notes.is_empty() {
            "노드 {n}개를 모두 선택했습니다."
        } else {
            "노드 {n}개와 메모·표·그림 {m}개를 모두 선택했습니다."
        };
        self.status = t(lang, said)
            .replace("{n}", &self.selected.len().to_string())
            .replace("{m}", &notes.len().to_string());
        self.pick_notes(notes);
    }

    /// The selected nodes and notes as clipboard text (JSON), links between them kept.
    pub(crate) fn copy_selection(&mut self) -> Option<String> {
        let lang = self.config.lang;
        let (own_notes, notes) = self.notes_to_copy();
        let picked: Vec<PromptNode> = self
            .nodes
            .iter()
            .filter(|n| self.selected.contains(&n.id))
            .cloned()
            .map(|mut n| {
                n.inputs.retain(|src| self.selected.contains(src));
                n.note_inputs.retain(|id| notes.iter().any(|n| n.id == *id));
                n.prune_branches();
                n.last_rect = None;
                n
            })
            .collect();
        if picked.is_empty() && notes.is_empty() {
            return None;
        }
        // No answers: a paste leaves them out anyway.
        let mut picked = picked;
        for n in &mut picked {
            n.attachments.clear();
            n.form_file = None;
            n.output.clear();
            n.prev_output = None;
            n.kept_edit = None;
            n.said = None;
        }
        // The text goes wherever it is pasted, a chat too: no path of this PC's files, whose
        // folders name the person (12-22, N5; in tool results and prompts too, 12-24, A9).
        // The app's own pictures go by name. The cards as they are stay here, for a paste
        // into this app.
        self.clip_nodes.clone_from(&picked);
        self.clip_notes = own_notes;
        let by_name = |path: &mut Option<String>| {
            *path = path
                .take()
                .filter(|p| crate::media::is_own_media(p))
                .and_then(|p| crate::media::file_name(&p));
        };
        for n in &mut picked {
            by_name(&mut n.image_path);
            by_name(&mut n.audio_path);
            for block in &mut n.context {
                block.text = crate::store::without_paths(&block.text);
            }
            for text in [&mut n.prompt, &mut n.system, &mut n.memo] {
                *text = crate::store::without_home(text);
            }
        }
        let clip = CanvasClip {
            symphony_canvas: 1,
            nodes: picked,
            notes,
        };
        let text = serde_json::to_string(&clip).ok()?;
        self.clip = Some(text.clone());
        self.clip_untrusted = self.untrusted;
        let said = if clip.notes.is_empty() {
            "노드 {n}개를 복사했습니다."
        } else {
            "노드 {n}개와 메모·표·그림 {m}개를 복사했습니다."
        };
        self.status = t(lang, said)
            .replace("{n}", &clip.nodes.len().to_string())
            .replace("{m}", &clip.notes.len().to_string());
        Some(text)
    }

    /// Pastes clipboard text at canvas `at` (top-left of the pasted group). Copied nodes come
    /// back with new ids and their links; any other text becomes a new node's prompt.
    /// The first step down and right from `spot` where no card sits yet. Counted from the
    /// cards there now, not from the pastes before: those may have been deleted, and the
    /// next copy then went ever further away from the pointer.
    fn free_paste_step(&self, spot: [f32; 2]) -> u32 {
        // Each card stands in the way of one step at most. Not without an end: at 1e30 a
        // step changes nothing, and the search never ended (12-22, Z2).
        (0..=(self.nodes.len() + self.notes.len()) as u32)
            .find(|&k| {
                let shift = PASTE_STEP * k as f32;
                let at = [spot[0] + shift, spot[1] + shift];
                !self.nodes.iter().any(|n| n.pos == at) && !self.notes.iter().any(|n| n.pos == at)
            })
            .unwrap_or(0)
    }

    pub(crate) fn paste_text(&mut self, text: &str, at: Option<[f32; 2]>) -> bool {
        let lang = self.config.lang;
        // Before it is trimmed: a range's first and last cells are often empty.
        let whole = text;
        let text = text.trim();
        if text.is_empty() {
            return false;
        }
        let clip = serde_json::from_str::<CanvasClip>(text);
        // Any other object is read as one with nothing in it.
        let tagged = clip
            .as_ref()
            .is_ok_and(|c| c.symphony_canvas != 0 || !c.nodes.is_empty())
            || serde_json::from_str::<serde_json::Value>(text)
                .is_ok_and(|v| v.get("symphony_canvas").is_some());
        if tagged {
            // Copied cards that do not load (another version, cut short, too many) are not
            // pasted as one huge prompt made of their JSON.
            let Some(mut clip) = clip
                .ok()
                .filter(|c| c.symphony_canvas != 0 && !(c.nodes.is_empty() && c.notes.is_empty()))
            else {
                self.status = t(lang, "복사한 노드를 읽지 못했습니다.").to_string();
                return false;
            };
            if clip.nodes.len().max(clip.notes.len()) > PASTE_MAX {
                self.status = t(
                    lang,
                    "복사한 노드가 너무 많습니다: {n}개 (한 번에 {max}개까지)",
                )
                .replace("{n}", &clip.nodes.len().max(clip.notes.len()).to_string())
                .replace("{max}", &PASTE_MAX.to_string());
                return false;
            }
            // Someone else's JSON can hold numbers past f32 (1e39): they load as infinity,
            // and the next save wrote them as `null`.
            for n in clip.nodes.iter_mut() {
                crate::store::sanitize_node_floats(n);
            }
            clip.notes
                .iter_mut()
                .for_each(crate::store::sanitize_note_floats);
            self.push_undo();
            // Cards this app copied come back as they were; anything else was written by
            // someone else.
            let own_text = self.clip.as_deref() == Some(text);
            let foreign = !own_text || self.clip_untrusted;
            if own_text {
                clip.nodes.clone_from(&self.clip_nodes);
                clip.notes.clone_from(&self.clip_notes);
            }
            // The app's own pictures and sounds are written by name (see `copy_selection`).
            for n in &mut clip.nodes {
                for path in [&mut n.image_path, &mut n.audio_path] {
                    if let Some(name) = path
                        && !name.contains(['/', '\\', ':'])
                    {
                        *name = crate::media::own_media_named(name).display().to_string();
                    }
                }
            }
            let cards = clip.nodes.iter().map(|n| n.pos);
            let spots: Vec<[f32; 2]> = cards.chain(clip.notes.iter().map(|n| n.pos)).collect();
            let x0 = spots.iter().map(|p| p[0]).fold(f32::MAX, f32::min);
            let y0 = spots.iter().map(|p| p[1]).fold(f32::MAX, f32::min);
            // Pasting again on the same spot (twice, or Ctrl+V held: every repeat is a
            // paste) steps each copy down and right, not hidden under the one before.
            let base = at.unwrap_or([x0 + 40.0, y0 + 40.0]);
            let first = spots[0];
            let step = self.free_paste_step([base[0] + first[0] - x0, base[1] + first[1] - y0]);
            let shift = PASTE_STEP * step as f32;
            let origin = [base[0] + shift, base[1] + shift];
            let notes = std::mem::take(&mut clip.notes);
            let made = self.paste_notes(notes, [origin[0] - x0, origin[1] - y0], foreign);
            // Every pasted card gets an id of its own, even when the clipboard (written by
            // hand or another program) lists one id twice: mapped by id alone, both got the
            // same new id. Links to a repeated id go to its first card.
            let new_ids: Vec<usize> = clip
                .nodes
                .iter()
                .map(|_| {
                    let id = self.next_id;
                    self.next_id += 1;
                    id
                })
                .collect();
            let mut map = HashMap::new();
            for (n, id) in clip.nodes.iter().zip(&new_ids) {
                map.entry(n.id).or_insert(*id);
            }
            let mut added = Vec::new();
            for (n, &new_id) in clip.nodes.iter().zip(&new_ids) {
                let pos = [origin[0] + n.pos[0] - x0, origin[1] + n.pos[1] - y0];
                let mut copy = n.cloned_with_id(new_id, pos);
                copy.title = n.title.clone();
                let remap = |s: &usize| map.get(s).copied().filter(|id| *id != new_id);
                let mut seen = std::collections::HashSet::new();
                copy.inputs = n
                    .inputs
                    .iter()
                    .filter_map(remap)
                    .filter(|id| seen.insert(*id))
                    .collect();
                copy.input_branch = n
                    .input_branch
                    .iter()
                    .filter_map(|(s, b)| remap(s).map(|id| (id, b.clone())))
                    .collect();
                // Error-only links too: left out, they came back as normal links.
                copy.error_inputs = n.error_inputs.iter().filter_map(remap).collect();
                copy.prune_branches();
                // Not its links to notes that were not copied with it.
                copy.note_inputs = (n.note_inputs.iter())
                    .filter_map(|id| made.get(id).copied())
                    .collect();
                // Clipboard text is outside data, like an imported file.
                copy.attachments.clear();
                copy.form_file = None;
                if foreign {
                    copy.trust_inputs = false;
                    self.untrusted = true;
                }
                if copy
                    .audio_path
                    .as_deref()
                    .is_some_and(|p| !crate::media::is_own_media(p))
                {
                    copy.audio_path = None;
                }
                // As on import: a picture is sent to the model with "see images".
                if foreign
                    && copy
                        .image_path
                        .as_deref()
                        .is_some_and(|p| !crate::media::is_own_media(p))
                {
                    copy.image_path = None;
                }
                if copy
                    .image_path
                    .as_deref()
                    .is_some_and(crate::media::is_network_path)
                {
                    copy.image_path = None;
                }
                added.push(copy.id);
                self.nodes.push(copy);
            }
            self.drop_notes();
            self.selected = added.iter().copied().collect();
            let said = if made.is_empty() {
                "노드 {n}개를 붙여 넣었습니다."
            } else {
                "노드 {n}개와 메모·표·그림 {m}개를 붙여 넣었습니다."
            };
            self.status = t(lang, said)
                .replace("{n}", &added.len().to_string())
                .replace("{m}", &made.len().to_string());
            self.refresh_note_feeds();
            self.pick_notes(made.into_values());
            self.mark_dirty();
            return true;
        }
        // The address of a video: a node that shows it, and can be asked about it.
        if crate::webvideo::link(text).is_some_and(|l| l.is_video()) {
            let at = at.map(|pos| {
                let shift = PASTE_STEP * self.free_paste_step(pos) as f32;
                [pos[0] + shift, pos[1] + shift]
            });
            self.add_video_node(text, at);
            return true;
        }
        if self.paste_cells(whole, at) {
            return true;
        }
        // Plain text: a new node with it as the prompt, titled by its first line.
        let first: String = text.lines().next().unwrap_or("").chars().take(24).collect();
        let id = self.next_id;
        self.add_prompt_node(first, text.to_string());
        if let Some(pos) = at {
            let step = self.free_paste_step(pos);
            let shift = PASTE_STEP * step as f32;
            if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
                n.pos = [pos[0] + shift, pos[1] + shift];
            }
        }
        self.selected = [id].into_iter().collect();
        self.status = t(lang, "붙여 넣은 글로 노드를 만들었습니다.").to_string();
        true
    }

    /// Wraps the selected cards in a new group frame.
    pub(crate) fn group_selected(&mut self) -> bool {
        let lang = self.config.lang;
        let zoom = self.zoom;
        let notes = self.notes.iter().filter(|n| self.picked.has(n.id));
        let cards: Vec<([f32; 2], [f32; 2])> = self
            .nodes
            .iter()
            .filter(|n| self.selected.contains(&n.id))
            .map(|n| n.spot(zoom))
            .chain(notes.map(|n| (n.pos, n.size)))
            .collect();
        let Some(rect) = crate::node::group_bounds(&cards) else {
            return false;
        };
        self.push_undo();
        let id = self.groups.iter().map(|g| g.id).max().unwrap_or(0) + 1;
        self.groups.push(crate::node::CanvasGroup {
            id,
            title: t(lang, "그룹 {n}").replace("{n}", &id.to_string()),
            rect,
            color: crate::node::GROUP_COLORS[(id - 1) % crate::node::GROUP_COLORS.len()],
        });
        self.status = t(lang, "그룹을 만들었습니다. 제목을 끌면 함께 움직입니다.").to_string();
        self.mark_dirty();
        true
    }

    /// The number of the next note. Never a deleted one's: a version put back links its cards
    /// by number, and a card read a note it was never linked to (12-26, A10).
    pub(crate) fn new_note_id(&mut self) -> usize {
        let linked = self.nodes.iter().flat_map(|n| &n.note_inputs);
        let used = self.notes.iter().map(|n| &n.id).chain(linked).max();
        // A file can name any number: one past `u32` is not this app's.
        let next = self.extras.next_note.min(u32::MAX as usize);
        let id = next.max(used.map_or(1, |n| n.saturating_add(1)));
        self.extras.next_note = id.saturating_add(1);
        id
    }

    /// Adds a sticky note at canvas point `at` (else the view center), ready for typing.
    pub(crate) fn add_note(&mut self, at: Option<[f32; 2]>) -> usize {
        let lang = self.config.lang;
        self.push_undo();
        let id = self.new_note_id();
        let pos = at.unwrap_or_else(|| self.beside_notes(self.to_canvas(self.zoom_center())));
        let colors = crate::node::NOTE_COLORS;
        self.notes.push(crate::node::CanvasNote {
            rest: Default::default(),
            id,
            text: String::new(),
            pos,
            size: [220.0, 150.0],
            color: colors[(id - 1) % colors.len()],
            style: Default::default(),
            image: None,
            text_box: false,
            table: None,
            markdown: None,
        });
        // Zoomed far out it is typed in in the lens (`note_on_screen`).
        self.note_focus = Some(id);
        self.note_focus_wait = 0;
        self.status = t(lang, "메모지를 추가했습니다. 바로 입력하세요.").to_string();
        self.mark_dirty();
        id
    }

    /// Adds a text box at canvas point `at` (else the view center), ready for typing: words
    /// on the canvas itself, larger than a note's.
    pub(crate) fn add_text_box(&mut self, at: Option<[f32; 2]>) -> usize {
        let lang = self.config.lang;
        self.push_undo();
        let id = self.new_note_id();
        let pos = at.unwrap_or_else(|| self.beside_notes(self.to_canvas(self.zoom_center())));
        self.notes.push(crate::node::CanvasNote {
            rest: Default::default(),
            id,
            text: String::new(),
            pos,
            size: crate::node::TEXT_BOX_SIZE,
            color: crate::node::NOTE_COLORS[0],
            style: crate::node::MemoStyle {
                size: Some(crate::node::TEXT_BOX_TEXT),
                ..Default::default()
            },
            image: None,
            text_box: true,
            table: None,
            markdown: None,
        });
        self.note_focus = Some(id);
        self.note_focus_wait = 0;
        self.status = t(lang, "텍스트를 추가했습니다. 바로 입력하세요.").to_string();
        self.mark_dirty();
        id
    }

    /// `pos`, or a little further down and right while a note is there already: two added one
    /// after the other lay one on the other, and looked like one.
    fn beside_notes(&self, mut pos: [f32; 2]) -> [f32; 2] {
        let taken = |p: [f32; 2]| {
            let near = |a: f32, b: f32| (a - b).abs() < 12.0;
            (self.notes.iter()).any(|n| near(n.pos[0], p[0]) && near(n.pos[1], p[1]))
        };
        for _ in 0..100 {
            if !taken(pos) {
                break;
            }
            pos = [pos[0] + 28.0, pos[1] + 28.0];
        }
        pos
    }

    /// Where a table of `size` goes with no place given: the middle of the view, and one
    /// larger than the view with its top left in sight (its middle showed rows from nowhere).
    pub(crate) fn place_in_view(&self, size: [f32; 2]) -> [f32; 2] {
        let mid = self.to_canvas(self.zoom_center());
        let half = self.central_rect.map(|r| {
            let z = self.zoom.max(crate::zoom::MIN_ZOOM);
            [(r[2] - r[0]) / z / 2.0, (r[3] - r[1]) / z / 2.0]
        });
        let along = |i: usize| {
            let from = mid[i] - size[i] / 2.0;
            half.map_or(from, |h| from.max(mid[i] - h[i] + 24.0))
        };
        [along(0), along(1)]
    }

    /// Adds an empty table, `cols` by `rows`, its top left at canvas point `at` (else
    /// centered in the view), its first cell ready for typing.
    pub(crate) fn add_table_note(
        &mut self,
        at: Option<[f32; 2]>,
        cols: usize,
        rows: usize,
    ) -> usize {
        use crate::node::{NOTE_HEAD, NOTE_MIN, NoteTable, TABLE_PAD, TABLE_ROW_H};
        let lang = self.config.lang;
        self.push_undo();
        let id = self.new_note_id();
        let table = NoteTable::new(cols, rows);
        let (cols, rows) = (table.cols(), table.rows.len());
        let size = [
            (cols as f32 * 96.0 + 2.0 * TABLE_PAD).max(NOTE_MIN[0]),
            (NOTE_HEAD + rows as f32 * TABLE_ROW_H + 1.5 * TABLE_PAD).max(NOTE_MIN[1]),
        ];
        let pos = at.unwrap_or_else(|| self.beside_notes(self.place_in_view(size)));
        self.notes.push(crate::node::CanvasNote {
            rest: Default::default(),
            id,
            text: String::new(),
            pos,
            size,
            color: crate::node::IMAGE_FRAME,
            style: Default::default(),
            image: None,
            text_box: false,
            table: Some(table.into()),
            markdown: None,
        });
        self.note_cell = Some((id, 0, 0));
        self.note_cell_focus = true;
        self.status = t(
            lang,
            "표를 추가했습니다. 칸을 눌러 입력하고, Tab으로 다음 칸으로 갑니다.",
        )
        .to_string();
        self.mark_dirty();
        id
    }

    /// Adds a picture note from a picture file: its top left at canvas point `at`, else
    /// centered in the view. The app keeps its own copy (`canvasimage`).
    pub(crate) fn add_image_note(
        &mut self,
        src: &std::path::Path,
        at: Option<[f32; 2]>,
    ) -> Option<usize> {
        let kept = crate::canvasimage::keep_file(src);
        self.place_image_note(kept, at)
    }

    /// A picture pasted with Ctrl+V (a screenshot), its top left at `at`.
    pub(crate) fn paste_image_note(
        &mut self,
        img: &egui::ColorImage,
        at: Option<[f32; 2]>,
    ) -> Option<usize> {
        let kept = crate::canvasimage::keep_pixels(img);
        self.place_image_note(kept, at)
    }

    fn place_image_note(
        &mut self,
        kept: Result<crate::canvasimage::Kept, crate::canvasimage::KeepError>,
        at: Option<[f32; 2]>,
    ) -> Option<usize> {
        let lang = self.config.lang;
        let kept = match kept {
            Ok(kept) => kept,
            Err(e) => {
                self.status = e.message(lang);
                return None;
            }
        };
        self.push_undo();
        let id = self.new_note_id();
        let size = crate::node::image_note_size(kept.w, kept.h, None);
        let pos = at.unwrap_or_else(|| {
            let c = self.to_canvas(self.zoom_center());
            self.beside_notes([c[0] - size[0] / 2.0, c[1] - size[1] / 2.0])
        });
        self.notes.push(crate::node::CanvasNote {
            rest: Default::default(),
            id,
            text: String::new(),
            pos,
            size,
            color: crate::node::IMAGE_FRAME,
            style: Default::default(),
            image: Some(kept.path.display().to_string()),
            text_box: false,
            table: None,
            markdown: None,
        });
        // A deleted note's picture under the same id is not this one.
        self.note_textures.remove(&id);
        self.status = t(
            lang,
            "이미지를 추가했습니다. 끌어서 옮기고, 모서리를 끌어 크기를 바꾸세요.",
        )
        .to_string();
        self.mark_dirty();
        Some(id)
    }

    /// Replaces a picture note's picture. The width stays; the height follows the new
    /// picture's shape.
    pub(crate) fn set_note_image(&mut self, id: usize, src: &std::path::Path) {
        let lang = self.config.lang;
        // Deleted while the dialog was open.
        if !self.notes.iter().any(|n| n.id == id && n.is_image()) {
            return;
        }
        let kept = match crate::canvasimage::keep_file(src) {
            Ok(kept) => kept,
            Err(e) => {
                self.status = e.message(lang);
                return;
            }
        };
        self.push_undo();
        if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
            n.image = Some(kept.path.display().to_string());
            n.size = crate::node::image_note_size(kept.w, kept.h, Some(n.size[0]));
        }
        self.note_textures.remove(&id);
        self.status = t(lang, "이미지를 바꿨습니다.").to_string();
        self.mark_dirty();
    }

    /// Gives a picture note its picture's shape again (`w`×`h` pixels), keeping its width.
    pub(crate) fn fit_note_to_image(&mut self, id: usize, w: u32, h: u32) {
        let Some(size) = self
            .notes
            .iter()
            .find(|n| n.id == id)
            .map(|n| crate::node::image_note_size(w, h, Some(n.size[0])))
        else {
            return;
        };
        if self.notes.iter().any(|n| n.id == id && n.size == size) {
            return;
        }
        self.push_undo();
        if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
            n.size = size;
        }
        self.mark_dirty();
    }

    /// Node ids whose card sits inside the group frame.
    pub(crate) fn group_members(&self, gid: usize) -> Vec<usize> {
        let Some(g) = self.groups.iter().find(|g| g.id == gid) else {
            return Vec::new();
        };
        self.nodes
            .iter()
            .filter(|n| g.contains(n.pos, n.canvas_size(self.zoom)))
            .map(|n| n.id)
            .collect()
    }

    /// Aligns / distributes the selected cards (two or more).
    pub(crate) fn align_selected(&mut self, how: AlignOp) {
        let lang = self.config.lang;
        let zoom = self.zoom;
        let mut items: Vec<(usize, [f32; 2], [f32; 2])> = self
            .nodes
            .iter()
            .filter(|n| self.selected.contains(&n.id))
            .map(|n| (n.id, n.pos, n.canvas_size(zoom)))
            .collect();
        if items.len() < 2 {
            return;
        }
        self.push_undo();
        let new_pos = crate::node::align_positions(&mut items, how);
        for (id, pos) in new_pos {
            if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
                n.pos = pos;
            }
        }
        self.status = t(lang, "선택한 노드를 정렬했습니다.").to_string();
        self.mark_dirty();
    }

    pub(crate) fn clone_node(&mut self, id: usize) {
        self.push_undo();
        self.clone_node_quiet(id);
    }

    /// Ctrl+D on a selection: one undo step, however many cards.
    pub(crate) fn clone_nodes(&mut self, ids: &[usize]) {
        self.push_undo();
        for id in ids {
            self.clone_node_quiet(*id);
        }
    }

    fn clone_node_quiet(&mut self, id: usize) {
        let lang = self.config.lang;
        let Some(src) = self.nodes.iter().find(|n| n.id == id).cloned() else {
            return;
        };
        // Spawns below-right of the original. Not a trailing cascade.
        // Clamps inside the map bounds, then also avoids going under the panel.
        let pos = [src.pos[0] + 40.0, src.pos[1] + 40.0];
        let size = src.canvas_size(self.zoom);
        // Same rule as dragging: a copy of a card inside the board stays inside, a copy of a
        // card parked outside it stays next to the original instead of jumping onto the board.
        let pos = clamp_board_step(src.pos, pos, size, self.config.board_limit());
        let pos = clamp_panel_x(
            pos,
            size[0] * self.zoom.max(crate::node::LAYOUT_ZOOM_FLOOR),
            self.central_rect,
            self.canvas,
            self.zoom,
        );
        let mut copy = src.cloned_with_id(self.next_id, pos);
        // The suffix was Korean in every UI language.
        copy.title = t(lang, "{} 복사").replace("{}", &src.title);
        self.next_id += 1;
        self.nodes.push(copy);
        self.status = t(lang, "노드를 복제했습니다.").to_string();
        self.mark_dirty();
    }

    pub(crate) fn delete_node(&mut self, id: usize) {
        self.delete_nodes(&[id]);
    }

    /// Deletes several nodes in a single undo step.
    pub(crate) fn delete_nodes(&mut self, ids: &[usize]) {
        let lang = self.config.lang;
        let gone: HashSet<usize> = ids.iter().copied().collect();
        if gone
            .iter()
            .all(|id| !self.nodes.iter().any(|n| n.id == *id))
        {
            return;
        }
        self.push_undo();
        let had_results = self.has_results();
        let mut removed_count = 0usize;
        let mut removed_title = String::new();
        let mut models: HashMap<usize, String> = gone
            .iter()
            .filter(|id| self.pending.contains_key(id))
            .map(|id| (*id, self.model_sent(*id)))
            .collect();
        // In one pass: taken out one by one, 5,000 cards held the window 0.4 s.
        self.nodes.retain_mut(|n| {
            if !gone.contains(&n.id) {
                return true;
            }
            removed_title = std::mem::take(&mut n.title);
            removed_count += 1;
            false
        });
        for id in &gone {
            let model = models.remove(id).unwrap_or_default();
            // Its run paid for what was sent, though no card is left to show it.
            if let Some(job) = self.pending.remove(id) {
                let half = self.runctl.batched.contains(id);
                self.keep_bill(*id, job, model, half);
            }
            self.approvals.remove(id);
            self.runctl.forget_node(*id);
            self.streams.remove(id);
            self.node_textures.remove(id);
            self.touched.remove(id);
            self.open_ctx.retain(|(nid, _)| nid != id);
            if self.tool_menu_for == Some(*id) {
                self.tool_menu_for = None;
            }
            if self.editing_title == Some(*id) {
                self.editing_title = None;
            }
            self.selected.remove(id);
            if self.confirm_delete.is_some_and(|(cid, _)| cid == *id) {
                self.confirm_delete = None;
            }
            if self.linking == Some(*id) {
                self.linking = None;
            }
        }
        // Drops them from the batch queue so nothing lingers after finishing.
        if let BatchState::Running {
            queue,
            done,
            failed,
            ..
        } = &mut self.batch
        {
            for list in [queue, done, failed] {
                list.retain(|c| !gone.contains(c));
            }
        }
        // Cleans up all severed input links.
        for n in self.nodes.iter_mut() {
            n.inputs.retain(|c| !gone.contains(c));
            n.prune_branches();
        }
        self.prev_open.retain(|id| !gone.contains(id));
        for id in &gone {
            self.abandon_judge_waits(*id);
        }
        // A batch that waited for a deleted node goes on with the rest.
        if self.batch.is_active() {
            if self.batch.queue().is_empty() {
                self.end_emptied_batch();
            } else {
                self.launch_ready(None);
                self.finish_batch_if_idle();
            }
        }
        self.link_add_open.retain(|id| !gone.contains(id));
        if self.output_window.is_some_and(|id| gone.contains(&id)) {
            self.output_window = None;
        }
        self.confirm_multi_delete = None;
        self.band_start = None;
        self.status = if removed_count == 1 {
            t(lang, "노드 '{}' 삭제됨.").replace("{}", &removed_title)
        } else {
            t(lang, "{n}개 노드 삭제됨.").replace("{n}", &removed_count.to_string())
        };
        self.analysis_follows_results(had_results);
        self.mark_dirty();
    }

    /// One context-menu action on a link. Opened over the src→dst edge.
    /// The view only renders the `link_menu_items` list; execution happens here.
    pub(crate) fn apply_link_menu(&mut self, action: LinkMenuAction, lang: Lang) {
        match action {
            LinkMenuAction::Unlink { src, dst } => {
                self.push_undo();
                if let Some(n) = self.nodes.iter_mut().find(|n| n.id == dst) {
                    n.remove_input(src);
                }
                self.mark_dirty();
                self.status = t(lang, "연결을 끊었습니다.").to_string();
            }
            LinkMenuAction::MakeMutual { src, dst } => {
                self.complete_link(dst, src, lang);
            }
            LinkMenuAction::MakeSingle { src, dst } => {
                self.push_undo();
                if let Some(n) = self.nodes.iter_mut().find(|n| n.id == src) {
                    n.remove_input(dst);
                }
                self.mark_dirty();
                self.status = t(lang, "단방향으로 되돌렸습니다.").to_string();
            }
            LinkMenuAction::Run(id) => self.run_card(id),
            LinkMenuAction::SetBranch { src, dst, branch } => {
                let names = self
                    .nodes
                    .iter()
                    .find(|n| n.id == src)
                    .map(|n| crate::exec::branch_names(&n.prompt))
                    .unwrap_or_default();
                let name = branch.and_then(|i| names.get(i).cloned());
                self.push_undo();
                if let Some(n) = self.nodes.iter_mut().find(|n| n.id == dst) {
                    match &name {
                        Some(b) => {
                            n.input_branch.insert(src, b.clone());
                        }
                        None => {
                            n.input_branch.remove(&src);
                        }
                    }
                }
                self.mark_dirty();
                self.status = match name {
                    Some(b) => {
                        t(lang, "이 연결은 '{b}' 가지일 때만 전달합니다.").replace("{b}", &b)
                    }
                    None => t(lang, "이 연결은 가지와 상관없이 전달합니다.").to_string(),
                };
            }
            LinkMenuAction::SetErrorPath { src, dst, on } => {
                self.push_undo();
                if let Some(n) = self.nodes.iter_mut().find(|n| n.id == dst) {
                    n.error_inputs.retain(|e| *e != src);
                    if on && n.inputs.contains(&src) {
                        n.error_inputs.push(src);
                    }
                }
                self.mark_dirty();
                self.status = if on {
                    t(
                        lang,
                        "이 연결은 앞 노드가 실패했을 때만 전달합니다 (오류 처리 경로).",
                    )
                } else {
                    t(lang, "이 연결은 다시 보통 연결입니다.")
                }
                .to_string();
            }
        }
    }

    /// Context-menu items for the src→dst link. Unlink, mutual toggle, run either end.
    /// Disables the mutual item when the reverse direction would close a long cycle.
    pub(crate) fn link_menu_items(&self, src: usize, dst: usize, lang: Lang) -> Vec<LinkMenuRow> {
        let mut rows = vec![LinkMenuRow::Item(LinkMenuItem {
            label: t(lang, "연결선 끊기").to_string(),
            enabled: true,
            tip: None,
            action: LinkMenuAction::Unlink { src, dst },
        })];
        let mutual = self
            .nodes
            .iter()
            .any(|n| n.id == src && n.inputs.contains(&dst));
        if mutual {
            rows.push(LinkMenuRow::Item(LinkMenuItem {
                label: t(lang, "단방향으로 되돌리기").to_string(),
                enabled: true,
                tip: None,
                action: LinkMenuAction::MakeSingle { src, dst },
            }));
        } else {
            let blocked = blocked_cycle(&self.nodes, src, dst);
            rows.push(LinkMenuRow::Item(LinkMenuItem {
                label: t(lang, "양방향으로 만들기").to_string(),
                enabled: !blocked,
                tip: blocked.then(|| t(lang, "순환 연결은 만들 수 없습니다.").to_string()),
                action: LinkMenuAction::MakeMutual { src, dst },
            }));
        }
        if let Some(branch_node) = self
            .nodes
            .iter()
            .find(|n| n.id == src && n.mode == crate::node::NodeMode::Branch)
        {
            let current = self
                .nodes
                .iter()
                .find(|n| n.id == dst)
                .and_then(|n| n.input_branch.get(&src).cloned());
            rows.push(LinkMenuRow::Sep);
            let mark = |on: bool| if on { "● " } else { "○ " };
            rows.push(LinkMenuRow::Item(LinkMenuItem {
                label: format!("{}{}", mark(current.is_none()), t(lang, "가지: 항상 전달")),
                enabled: true,
                tip: None,
                action: LinkMenuAction::SetBranch {
                    src,
                    dst,
                    branch: None,
                },
            }));
            for (i, name) in crate::exec::branch_names(&branch_node.prompt)
                .into_iter()
                .enumerate()
            {
                rows.push(LinkMenuRow::Item(LinkMenuItem {
                    label: format!(
                        "{}{}",
                        mark(current.as_deref() == Some(name.as_str())),
                        t(lang, "가지: {b}").replace("{b}", &name)
                    ),
                    enabled: true,
                    tip: Some(t(lang, "이 가지가 선택될 때만 대상 노드가 실행됩니다").to_string()),
                    action: LinkMenuAction::SetBranch {
                        src,
                        dst,
                        branch: Some(i),
                    },
                }));
            }
        }
        let error_path = self.nodes.iter().any(|n| n.id == dst && n.error_link(src));
        rows.push(LinkMenuRow::Sep);
        rows.push(LinkMenuRow::Item(LinkMenuItem {
            label: format!(
                "{}{}",
                if error_path { "● " } else { "○ " },
                t(lang, "실패했을 때만 전달 (오류 처리)")
            ),
            enabled: true,
            tip: Some(
                t(
                    lang,
                    "앞 노드가 실패하면 이 연결로 오류 내용을 넘기고 대상 노드를 실행합니다. 성공하면 대상은 건너뜁니다",
                )
                .to_string(),
            ),
            action: LinkMenuAction::SetErrorPath {
                src,
                dst,
                on: !error_path,
            },
        }));
        rows.push(LinkMenuRow::Sep);
        for (id, key) in [(src, "원본 실행: {t}"), (dst, "대상 실행: {t}")] {
            let node = self.nodes.iter().find(|n| n.id == id);
            let title = node.map(|n| short_title(&n.title)).unwrap_or_default();
            let on = node.is_some_and(|n| n.enabled);
            let busy = self.pending.contains_key(&id);
            let tip = if !on {
                t(lang, "OFF 상태입니다. 켜야 실행됩니다").to_string()
            } else if busy {
                t(lang, "실행 중입니다").to_string()
            } else {
                t(lang, "이 노드만 실행합니다").to_string()
            };
            rows.push(LinkMenuRow::Item(LinkMenuItem {
                label: t(lang, key).replace("{t}", &title),
                enabled: on && !busy,
                tip: Some(tip),
                action: LinkMenuAction::Run(id),
            }));
        }
        rows
    }

    /// Completes a link in one place. Blocks cyclic/duplicate links, connects otherwise.
    /// Duplicate links change nothing, so no snapshot is taken.
    pub(crate) fn complete_link(&mut self, src_id: usize, dst: usize, lang: Lang) {
        if let Some(note) = crate::notelink::note_of(src_id) {
            self.link_note(note, dst);
            return;
        }
        let dup = self
            .nodes
            .iter()
            .any(|n| n.id == dst && n.inputs.contains(&src_id));
        if blocked_cycle(&self.nodes, dst, src_id) {
            self.status = t(lang, "순환 연결은 만들 수 없습니다.").to_string();
        } else if dup {
            self.status = t(lang, "이미 연결되어 있습니다.").to_string();
        } else {
            let mutual = is_mutual_only(&self.nodes, dst, src_id);
            self.push_undo();
            if let Some(node) = self.nodes.iter_mut().find(|n| n.id == dst) {
                node.add_input(src_id);
            }
            self.status = if mutual {
                t(lang, "양방향으로 연결했습니다.").to_string()
            } else {
                t(lang, "노드를 연결했습니다.").to_string()
            };
            self.mark_dirty();
        }
        self.linking = None;
    }

    /// Picks a note as a whole; the picked cards and cells are let go, so that Delete can
    /// only mean one thing.
    pub(crate) fn select_note(&mut self, id: usize) {
        if self.note_sel != Some(id) {
            self.confirm_note_delete = None;
        }
        self.note_sel = Some(id);
        self.picked.clear();
        self.selected.clear();
        self.note_cell = None;
        self.table_sel = None;
    }

    pub(crate) fn drop_note_sel(&mut self) {
        self.note_sel = None;
        self.confirm_note_delete = None;
    }

    /// Lets the picked note go once something else is picked or typed in, or it is gone.
    pub(crate) fn settle_note_sel(&mut self, ctx: &egui::Context) {
        self.settle_picked_notes();
        let Some(id) = self.note_sel else {
            return;
        };
        if !self.selected.is_empty()
            || self.table_sel.is_some()
            || self.note_cell.is_some()
            || self.note_focus.is_some()
            || crate::app::text_focused(ctx)
            || !self.notes.iter().any(|n| n.id == id)
        {
            self.drop_note_sel();
        }
    }

    /// Takes a note off the canvas (one undo step).
    pub(crate) fn delete_note(&mut self, id: usize) {
        let Some(n) = self.notes.iter().find(|n| n.id == id) else {
            return;
        };
        let said = if n.is_image() {
            "이미지를 삭제했습니다."
        } else if n.is_table() {
            "표를 삭제했습니다."
        } else if n.is_text_box() {
            "텍스트를 삭제했습니다."
        } else {
            "메모지를 삭제했습니다."
        };
        self.push_undo();
        self.take_notes_off(&[id]);
        self.status = t(self.config.lang, said).to_string();
    }

    /// Takes notes off the canvas, without an undo step of its own.
    pub(crate) fn take_notes_off(&mut self, ids: &[usize]) {
        let gone: HashSet<usize> = ids.iter().copied().collect();
        self.notes.retain(|n| !gone.contains(&n.id));
        // Their links go with them: the next note may get the number.
        self.refresh_note_feeds();
        for id in &gone {
            self.note_textures.remove(id);
        }
        if self.note_cell.is_some_and(|c| gone.contains(&c.0)) {
            self.note_cell = None;
        }
        if self.table_sel.is_some_and(|s| gone.contains(&s.id)) {
            self.table_sel = None;
        }
        if self.note_sel.is_some_and(|id| gone.contains(&id)) {
            self.drop_note_sel();
        }
        self.note_forget.extend(gone);
        self.mark_dirty();
    }

    /// Delete key: deletes the selection (two-step confirm).
    pub(crate) fn delete_selected(&mut self, lang: Lang) {
        if let Some(id) = self.note_sel.filter(|_| self.selected.is_empty()) {
            let armed = matches!(self.confirm_note_delete,
                Some((cid, at)) if cid == id && at.elapsed() <= Duration::from_secs(4));
            if armed {
                self.delete_note(id);
            } else {
                self.confirm_note_delete = Some((id, Instant::now()));
                self.status = t(lang, "한 번 더 누르면 삭제됩니다.").to_string();
            }
        } else if self.selected.len() == 1 && self.picked.is_empty() {
            let id = *self.selected.iter().next().unwrap();
            let armed = matches!(self.confirm_delete,
                Some((cid, at)) if cid == id && at.elapsed() <= Duration::from_secs(4));
            if armed {
                self.delete_node(id);
                self.confirm_delete = None;
            } else {
                self.confirm_delete = Some((id, Instant::now()));
                self.status = t(lang, "한 번 더 누르면 삭제됩니다.").to_string();
            }
        } else if !self.selected.is_empty() || !self.picked.is_empty() {
            let mut cards: Vec<usize> = self.selected.iter().copied().collect();
            cards.sort_unstable();
            let notes = self.notes_picked();
            let mut ids = cards.clone();
            ids.extend(notes.iter().map(|id| crate::notelink::link_id(*id)));
            let armed = matches!(&self.confirm_multi_delete,
                Some((v, at)) if *v == ids && at.elapsed() <= Duration::from_secs(4));
            if armed {
                self.delete_picked(&cards, &notes);
                self.confirm_multi_delete = None;
            } else {
                let n = ids.len();
                self.confirm_multi_delete = Some((ids, Instant::now()));
                // The key it has now, which may not be Delete any more.
                let key = self.key_name_of(crate::commands::Cmd::Delete);
                self.status = t(lang, "선택 {n}개를 지우려면 Delete를 한 번 더 누르세요.")
                    .replace("{n}", &n.to_string())
                    .replace("Delete", key.as_deref().unwrap_or("Delete"));
            }
        }
    }

    pub(crate) fn tile_nodes(&mut self) {
        let lang = self.config.lang;
        if self.nodes.is_empty() {
            return;
        }
        self.push_undo();
        // Tiles starting from the top-left of the current view.
        let origin = match self.central_rect {
            Some(r) => {
                let z = self.zoom.max(0.001);
                [
                    (r[0] - self.canvas[0]) / z + 24.0,
                    (r[1] - self.canvas[1]) / z + 24.0,
                ]
            }
            None => [24.0, 24.0],
        };
        // In flow order (where a chain starts comes first), not the drawing order a click
        // changes, and about the shape of the view.
        let aspect = self
            .central_rect
            .map_or(1.6, |r| (r[2] - r[0]) / (r[3] - r[1]).max(1.0));
        let cols = crate::node::tile_columns(self.nodes.len(), aspect);
        let depths = crate::node::flow_depths(&self.nodes);
        let mut order: Vec<usize> = (0..self.nodes.len()).collect();
        order.sort_by_key(|&i| {
            let id = self.nodes[i].id;
            (depths.get(&id).copied().unwrap_or(0), id)
        });
        // Cards in a group stay in it: each group is tiled on its own and its frame fitted
        // around them, the cards in none after them. Tiled as one grid, a group's cards
        // went all over the canvas and the frames stayed where they were.
        let zoom = self.zoom;
        let group_of: Vec<Option<usize>> = self
            .nodes
            .iter()
            .map(|n| {
                self.groups
                    .iter()
                    .position(|g| g.contains(n.pos, n.canvas_size(zoom)))
            })
            .collect();
        if group_of.iter().any(Option::is_some) {
            let mut blocks: Vec<(Vec<usize>, bool)> = vec![(Vec::new(), true); self.groups.len()];
            let mut loose = Vec::new();
            for &i in &order {
                match group_of[i] {
                    Some(g) => blocks[g].0.push(self.nodes[i].id),
                    None => loose.push(self.nodes[i].id),
                }
            }
            blocks.push((loose, false));
            let wrap = self
                .central_rect
                .map_or(4000.0, |r| (r[2] - r[0]) / zoom.max(0.001))
                .max(crate::node::TILE_W * 3.0);
            let at = crate::node::tile_blocks(&blocks, origin, wrap);
            for n in self.nodes.iter_mut() {
                if let Some(p) = at.get(&n.id) {
                    n.pos = *p;
                }
            }
            for (g, (ids, _)) in self.groups.iter_mut().zip(&blocks) {
                let ids: HashSet<usize> = ids.iter().copied().collect();
                let cards: Vec<([f32; 2], [f32; 2])> = self
                    .nodes
                    .iter()
                    .filter(|n| ids.contains(&n.id))
                    .map(|n| n.spot(zoom))
                    .collect();
                if let Some(r) = crate::node::group_bounds(&cards) {
                    g.rect = r;
                }
            }
        } else {
            let sizes: Vec<[f32; 2]> = order
                .iter()
                .map(|&i| self.nodes[i].canvas_size(zoom))
                .collect();
            let tiles = crate::node::tile_positions_sized(&sizes, origin, cols);
            for (i, pos) in order.into_iter().zip(tiles) {
                self.nodes[i].pos = pos;
            }
        }
        self.status = t(lang, "노드를 바둑판으로 정렬했습니다.").to_string();
        self.mark_dirty();
    }
}

/// Room the minimap takes in the canvas's bottom-right corner (with its margin).
pub(crate) const MINIMAP_ROOM: [f32; 2] = [180.0, 150.0];

/// Whether `path` is a canvas the app saved (a .json that reads as a document with cards,
/// notes or groups), not a JSON data file: a dropped canvas opens, data is analysed.
pub(crate) fn is_canvas_file(path: &str) -> bool {
    let lower = path.to_lowercase();
    if lower.ends_with(".zip") {
        return crate::bundle::is_bundle(std::path::Path::new(path));
    }
    (lower.ends_with(".json") || lower.ends_with(".symphony"))
        && load_from(std::path::Path::new(path))
            .is_ok_and(|d| !d.nodes.is_empty() || !d.notes.is_empty() || !d.groups.is_empty())
}

/// Said when the first theme gave way to a gradient one.
pub(crate) const DESIGN_NOTE: &str = "그라디언트 디자인을 입혔습니다. 설정 › 화면에서 20가지 중에 고르거나 이전 테마로 되돌릴 수 있습니다.";

/// The first few of `names` in a line, and how many there are when that is not all.
pub(crate) fn some_names(names: &[&str]) -> String {
    const SHOWN: usize = 5;
    let shown = names
        .iter()
        .take(SHOWN)
        .copied()
        .collect::<Vec<_>>()
        .join(", ");
    if names.len() > SHOWN {
        format!("{shown} … ({})", names.len())
    } else {
        shown
    }
}

/// The document `doc` as its file gets it (see `App::document_for_file`). Somebody else's
/// canvas is still theirs once saved here: opened again as this app's own file, it was
/// trusted unasked (12-26, A4). Any other PC distrusts it anyway.
fn for_file(doc: StoredDoc, held: &crate::store::DocHeld) -> StoredDoc {
    let untrusted = doc.untrusted;
    let mut doc = doc.strip_secrets();
    held.restore_into(&mut doc);
    doc.untrusted = untrusted;
    doc
}

/// Bytes of text in the notes of an undo step that `beside` does not hold too: a table's rows
/// are shared between the steps until they are changed.
fn notes_bytes(
    notes: &[crate::node::CanvasNote],
    beside: Option<&[crate::node::CanvasNote]>,
) -> usize {
    use crate::node::{SharedTable, TableRow};
    let cells = |row: &TableRow| -> usize {
        let cell = std::mem::size_of::<String>();
        row.iter().map(|c| c.len() + cell).sum()
    };
    let table = |t: &SharedTable, id: usize| -> usize {
        let other = beside.and_then(|b| b.iter().find(|n| n.id == id)?.table.as_ref());
        let Some(other) = other else {
            return t.rows.iter().map(cells).sum();
        };
        if t.is_same(other) {
            return 0;
        }
        let same = |(a, b): &(&TableRow, &TableRow)| a.is_same(b);
        let head = t.rows.iter().zip(&other.rows).take_while(same).count();
        let (mine, theirs) = (&t.rows[head..], &other.rows[head..]);
        let ends = mine.iter().rev().zip(theirs.iter().rev());
        let tail = ends.take_while(same).count();
        // Rows sorted or moved are the same ones in other places.
        let held: std::collections::HashSet<usize> = theirs[..theirs.len() - tail]
            .iter()
            .map(TableRow::place)
            .collect();
        let new = mine[..mine.len() - tail]
            .iter()
            .filter(|r| !held.contains(&r.place()));
        std::mem::size_of_val(t.rows.as_slice()) + new.map(cells).sum::<usize>()
    };
    notes
        .iter()
        .map(|n| {
            let cells = n.table.as_ref().map_or(0, |t| table(t, n.id));
            std::mem::size_of_val(n) + n.text.len() + cells
        })
        .sum()
}

/// Said of a start with an empty canvas, the one before it being in the file `aside`.
fn crashing_note(lang: crate::i18n::Lang, aside: &std::path::Path) -> String {
    t(
        lang,
        "앱이 켜지자마자 꺼지는 일이 이어져 빈 캔버스로 시작했습니다. 이전 캔버스는 여기에 그대로 있습니다: {path}",
    )
    .replace("{path}", &aside.display().to_string())
}

/// Said of a file some of whose values this build does not know (`StoredDoc::unread`).
fn unread_note(lang: crate::i18n::Lang, unread: &[String]) -> Option<String> {
    let names: Vec<&str> = unread.iter().map(String::as_str).collect();
    (!names.is_empty()).then(|| {
        t(
            lang,
            "이 버전이 모르는 값 {n}개({names})를 기본값으로 읽었습니다. 저장하면 원래 값이 사라집니다.",
        )
        .replace("{n}", &names.len().to_string())
        .replace("{names}", &some_names(&names))
    })
}

/// A document file's name as shown in the title bar and status line.
pub(crate) fn doc_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Cells picked in table note `id`: from corner `a` (where the pick began) to `b`, as
/// (row, column).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TableSel {
    pub(crate) id: usize,
    pub(crate) a: [usize; 2],
    pub(crate) b: [usize; 2],
}

/// A row or column a table note's menu adds or takes out, by the cell it was opened on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TableOp {
    RowAbove,
    RowBelow,
    ColLeft,
    ColRight,
    DelRow,
    DelCol,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::headless_app;

    /// Pasted cards keep their error-only links (remapped like the plain ones), and a
    /// clipboard that lists one id twice gives each card its own new id.
    #[test]
    fn paste_keeps_error_links_and_never_shares_an_id() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".to_string(), "a".to_string(), true);
        app.add_node("B".to_string(), "b".to_string(), true);
        app.nodes[1].add_input(1);
        app.nodes[1].error_inputs = vec![1];
        app.selected = [1, 2].into_iter().collect();
        let text = app.copy_selection().expect("copied");
        assert!(app.paste_text(&text, None), "pasted");
        assert_eq!(app.nodes.len(), 4);
        let b2 = app.nodes.iter().find(|n| n.id == 4).unwrap().clone();
        assert_eq!(b2.inputs, vec![3], "setup: the link was remapped");
        assert_eq!(b2.error_inputs, vec![3], "the error-only link was lost");

        // Someone else's clipboard JSON with a repeated id.
        let mut clip: serde_json::Value = serde_json::from_str(&text).unwrap();
        let first = clip["nodes"][0].clone();
        clip["nodes"].as_array_mut().unwrap().push(first);
        assert!(app.paste_text(&clip.to_string(), None));
        let mut ids: Vec<usize> = app.nodes.iter().map(|n| n.id).collect();
        let total = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), total, "two cards share an id: {ids:?}");
        assert!(app.next_id > *ids.last().unwrap());
    }

    /// Language is this PC's setting: opening someone's canvas keeps the app's.
    #[test]
    fn opening_a_document_keeps_the_app_language() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".to_string(), "a".to_string(), true);
        let mut doc = app.snapshot();
        doc.config.lang = Lang::Ko;
        app.config.lang = Lang::En;
        app.apply_doc(doc);
        assert_eq!(app.config.lang, Lang::En, "the file switched the language");
    }

    /// An image path from another PC's file is sent to the model by "see images": only
    /// the app's own media survives an import, as with audio.
    #[test]
    fn an_imported_canvas_keeps_only_its_own_media_images() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".to_string(), "a".to_string(), true);
        app.add_node("B".to_string(), "b".to_string(), true);
        let mut doc = app.snapshot();
        doc.nodes[0].image_path = Some("C:/Users/someone/Documents/secret.png".to_string());
        doc.nodes[0].see_images = true;
        let own = std::env::temp_dir()
            .join("prompt_canvas_media")
            .join("card.png")
            .display()
            .to_string();
        assert!(
            crate::media::is_own_media(&own),
            "setup: the app's media folder"
        );
        doc.nodes[1].image_path = Some(own.clone());
        app.apply_doc(doc.clone());
        assert_eq!(
            app.nodes[0].image_path, None,
            "a local file stayed on the card"
        );
        assert_eq!(app.nodes[1].image_path.as_deref(), Some(own.as_str()));
        // Pasted cards are outside data the same way.
        let clip = serde_json::json!({"symphony_canvas": 1, "nodes": [doc.nodes[0]]});
        assert!(app.paste_text(&clip.to_string(), None));
        assert_eq!(app.nodes.last().unwrap().image_path, None);
        // F1: through the file menu, a document file this app wrote keeps its pictures
        // (repro_1219_f1); one changed elsewhere since is someone else's again, and so is
        // one saved with a picture opening dropped put back into it.
        let dir = crate::store::TestDir::new("pc_own_doc_pictures");
        let file = dir.path().join("doc.json");
        let picture = dir.path().join("logo.png");
        std::fs::write(&picture, b"png").unwrap();
        let picture = picture.display().to_string();
        app.nodes[0].image_path = Some(picture.clone());
        assert!(app.save_document_to(&file), "{}", app.status);
        assert!(app.open_from_path(&file), "{}", app.status);
        assert_eq!(app.nodes[0].image_path.as_deref(), Some(picture.as_str()));
        let mut other = crate::store::load_from(&file).unwrap();
        other.nodes[0].title = "changed elsewhere".to_string();
        crate::store::save_to(&file, &other).unwrap();
        assert!(app.open_from_path(&file), "{}", app.status);
        assert_eq!(
            app.nodes[0].image_path, None,
            "a file changed elsewhere kept a picture path"
        );
        assert!(app.save_document_to(&file), "{}", app.status);
        assert!(
            crate::store::load_from(&file).unwrap().nodes[0]
                .image_path
                .is_some(),
            "setup: the dropped picture is written back"
        );
        assert!(app.open_from_path(&file), "{}", app.status);
        assert_eq!(
            app.nodes[0].image_path, None,
            "saving made another file's picture path the app's own"
        );
    }

    #[test]
    fn r23_s1_form_trusted_after_save() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".into(), "a.xlsx".into(), true);
        app.nodes[0].mode = crate::node::NodeMode::FileWrite;
        let dir = crate::store::TestDir::new("r23_form");
        let secret = dir.path().join("salary.xlsx");
        std::fs::write(&secret, b"x").unwrap();
        let mut doc = app.snapshot();
        doc.nodes[0].form_file = Some(secret.display().to_string());
        let f = dir.path().join("got.json");
        crate::store::save_to(&f, &doc).unwrap();
        assert!(app.open_from_path(&f), "{}", app.status);
        assert_eq!(app.nodes[0].form_file, None, "setup: dropped on opening");
        assert!(app.save_document_to(&f), "{}", app.status);
        assert!(app.open_from_path(&f), "{}", app.status);
        assert_eq!(app.nodes[0].form_file, None, "trusted now");
    }
    #[test]
    fn r23_s8_bak_id_shared() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".into(), "a".into(), true);
        let dir = crate::store::TestDir::new("r23_bak");
        let (a, b) = (dir.path().join("A.json"), dir.path().join("B.json"));
        assert!(app.save_document_to(&a));
        let id = crate::store::load_from(&a).unwrap().extras.doc_id;
        std::fs::copy(&a, dir.path().join("A.json.bak")).unwrap();
        std::fs::write(&a, "{garbage").unwrap();
        let (mut app, _frame) = headless_app(&ctx);
        assert!(app.open_from_path(&a), "{}", app.status);
        assert!(app.save_document_to(&b), "{}", app.status);
        assert_ne!(crate::store::load_from(&b).unwrap().extras.doc_id, id);
    }

    /// F4: saving and opening a document note its file in the document's history folder,
    /// so start-up pruning keeps the history of a document whose file is still there.
    #[test]
    fn saving_and_opening_note_the_documents_file() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".to_string(), "a".to_string(), true);
        let dir = crate::store::TestDir::new("pc_noted_files");
        let (a, b) = (dir.path().join("a.json"), dir.path().join("b.json"));
        assert!(app.save_document_to(&a), "{}", app.status);
        std::fs::copy(&a, &b).unwrap();
        // Opened by a copy with an empty canvas: no replaced canvas is kept meanwhile.
        let (mut other, _frame) = headless_app(&ctx);
        assert!(other.nodes.is_empty() && other.notes.is_empty(), "setup");
        assert!(other.open_from_path(&b), "{}", other.status);
        assert_eq!(
            other.extras.doc_id, app.extras.doc_id,
            "setup: one document"
        );
        let noted = std::fs::read_to_string(
            crate::versions::dir(&app.extras.doc_id)
                .unwrap()
                .join("files.txt"),
        )
        .unwrap_or_default();
        for f in [&a, &b] {
            assert!(noted.contains(&f.display().to_string()), "{f:?}: {noted}");
        }
    }

    /// F15: autosave stopped over a save file it could neither read nor set aside starts
    /// again at the next save once the file can be set aside (nothing undid the stop, and
    /// the session's changes were lost on exit); while it still cannot, it stays stopped.
    #[test]
    fn a_save_turns_a_stopped_autosave_back_on() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".to_string(), "a".to_string(), true);
        let store = crate::store::store_path().unwrap();
        std::fs::create_dir_all(store.parent().unwrap()).unwrap();
        std::fs::write(&store, b"{ not a save file").unwrap();
        app.autosave_blocked = Some("blocked".to_string());
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Not to be read by anyone else: it cannot be set aside.
            let held = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&store)
                .unwrap();
            assert!(!app.save_now(), "saved over a file it could not set aside");
            assert!(app.autosave_blocked.is_some());
            drop(held);
        }
        assert!(app.save_now(), "{}", app.status);
        assert!(app.autosave_blocked.is_none(), "{}", app.status);
        let back = crate::store::load_from(&store).expect("the app's copy was not written");
        assert_eq!(back.nodes.len(), 1);
        let stem = store.file_stem().unwrap().to_string_lossy().to_string();
        let aside = std::fs::read_dir(store.parent().unwrap())
            .unwrap()
            .flatten()
            .find(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(&format!("{stem}.unreadable-"))
            })
            .expect("the unreadable file was not kept");
        assert_eq!(std::fs::read(aside.path()).unwrap(), b"{ not a save file");
    }

    /// F13: the app's own AI answers on a canvas not yet trusted keep their fingerprint
    /// and question over a restart: a file's answers are made outside text when it is
    /// opened, and were made so again at every start.
    #[test]
    fn a_restart_keeps_the_answers_of_an_untrusted_canvas() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".to_string(), "a".to_string(), true);
        app.untrusted = true;
        let answer = crate::liveai::Answer {
            id: 1,
            kind: crate::liveai::Kind::Summary,
            subject: "A".to_string(),
            text: "답".to_string(),
            error: None,
            sources: Vec::new(),
            web: crate::liveai::WebUse::Off,
            model: "m".to_string(),
            usage: None,
            secs: 1.0,
            asked: "질문".to_string(),
            fp: 42,
            subject_outside: false,
            // Only a pinned answer is there after a start.
            pinned: true,
            follow: Some(crate::liveai::Follow {
                earlier: "앞 답".to_string(),
                question: "왜?".to_string(),
                outside: false,
            }),
            here: false,
            by: None,
            basis: None,
            before: None,
            draft: None,
            made: None,
            cites: Default::default(),
        };
        app.live_ai.load(vec![answer], false);
        assert!(app.save_now(), "{}", app.status);
        let (mut back, _frame) = headless_app(&ctx);
        assert!(back.restore(), "{}", back.status);
        assert!(back.untrusted, "setup: the canvas is still not trusted");
        let a = &back.live_ai.saved()[0];
        assert_eq!(a.fp, 42, "the fingerprint was dropped");
        assert_eq!(a.asked, "질문");
        assert!(a.follow.is_some(), "the follow-up question was dropped");
    }

    /// F10: a version saved before 12-12 left error paths out; put back, its links came
    /// back as normal ones. It keeps the error paths the canvas has now.
    #[test]
    fn restoring_an_old_version_keeps_the_error_paths() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".to_string(), "a".to_string(), true);
        app.add_node("B".to_string(), "b".to_string(), true);
        app.nodes[1].inputs = vec![1];
        app.nodes[1].error_inputs = vec![1];
        let hash = app.save_version().expect("version saved");
        // The file as it was written before 12-12.
        let path = crate::versions::dir(&app.doc_id())
            .unwrap()
            .join(format!("{hash}.json"));
        let mut v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        v.as_object_mut().unwrap().remove("error_paths");
        for n in v["nodes"].as_array_mut().unwrap() {
            n.as_object_mut().unwrap().remove("error_inputs");
        }
        std::fs::write(&path, v.to_string()).unwrap();
        app.nodes[1].prompt = "changed".to_string();
        app.restore_version(&hash);
        assert_eq!(app.nodes[1].prompt, "b", "setup: the version came back");
        assert_eq!(app.nodes[1].inputs, vec![1]);
        assert_eq!(
            app.nodes[1].error_inputs,
            vec![1],
            "the error path became a link"
        );
    }

    /// Putting a version back keeps what the person decided since: a "trust inputs" they
    /// turned off and the attachments they have now.
    #[test]
    fn restoring_a_version_keeps_current_trust_and_attachments() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".to_string(), "a".to_string(), true);
        app.nodes[0].trust_inputs = true;
        app.nodes[0].attachments = vec!["C:/old.csv".to_string()];
        let hash = app.save_version().expect("version saved");
        app.nodes[0].trust_inputs = false;
        app.nodes[0].attachments.clear();
        app.nodes[0].prompt = "changed".to_string();
        app.restore_version(&hash);
        assert_eq!(app.nodes[0].prompt, "a", "setup: the version came back");
        assert!(!app.nodes[0].trust_inputs, "trust came back on");
        assert!(app.nodes[0].attachments.is_empty(), "attachments came back");
        if let Some(dir) = crate::versions::dir(&app.extras.doc_id) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Opening a file over a canvas keeps that canvas (with its AI answers) on disk, so it
    /// survives a restart, unlike undo.
    #[test]
    fn opening_a_file_keeps_the_replaced_canvas_on_disk() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("before".to_string(), "p".to_string(), true);
        let dir = crate::store::TestDir::new("pc_open_replaced");
        let file = dir.path().join("other.json");
        let mut doc = app.snapshot();
        doc.nodes[0].title = "opened".to_string();
        crate::store::save_to(&file, &doc).unwrap();
        assert!(app.open_from_path(&file));
        assert_eq!(app.nodes[0].title, "opened");
        let kept = crate::store::replaced_dir().unwrap();
        // Written on a thread of its own.
        let started = Instant::now();
        let first = loop {
            let found = std::fs::read_dir(&kept).ok().and_then(|rd| {
                rd.flatten()
                    .find(|e| e.path().extension().is_some_and(|x| x == "json"))
            });
            match found {
                Some(e) => break e,
                None if started.elapsed() < Duration::from_secs(10) => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                None => panic!("the replaced canvas was not kept"),
            }
        };
        // The rename has landed once the file reads.
        let read = || crate::store::load_from(&first.path());
        while read().is_err() && started.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let back = read().unwrap();
        assert_eq!(back.nodes[0].title, "before");
        let _ = std::fs::remove_dir_all(kept);
    }

    /// The app's save file unreadable but its backup fine: the backup loads, the newer
    /// file is set aside, and the status says so.
    #[test]
    fn a_backup_load_sets_the_unreadable_file_aside_and_says_so() {
        let path = crate::store::store_path().unwrap();
        let mut doc = StoredDoc {
            next_id: 3,
            ..Default::default()
        };
        doc.nodes.push(PromptNode::new(
            1,
            "kept".into(),
            "p".into(),
            true,
            [0.0, 0.0],
        ));
        crate::store::save_to(&path, &doc).unwrap();
        crate::store::save_to(&path, &doc).unwrap();
        std::fs::write(&path, "{newer but broken").unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let app = App::new(&cc);
        assert_eq!(app.nodes.len(), 1, "the backup was not loaded");
        assert!(app.status.contains("백업"), "said nothing: {}", app.status);
        // This thread's files only: the folder is shared, and the other tests' files set
        // aside were taken away under them.
        let stem = path.file_stem().unwrap().to_string_lossy().to_string();
        let aside: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(&format!("{stem}.unreadable-"))
            })
            .collect();
        assert!(!aside.is_empty(), "the unreadable file was not set aside");
        for e in aside {
            let _ = std::fs::remove_file(e.path());
        }
    }

    /// Ctrl+S asks before writing over a document file changed since it was opened.
    #[test]
    fn saving_asks_before_overwriting_a_file_changed_elsewhere() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".to_string(), "p".to_string(), true);
        let dir = crate::store::TestDir::new("pc_doc_changed");
        let file = dir.path().join("doc.json");
        crate::store::save_to(&file, &app.snapshot()).unwrap();
        assert!(app.open_from_path(&file));
        app.save_document();
        assert!(app.overwrite_confirm.is_none(), "an unchanged file asked");
        // Another PC wrote it meanwhile.
        let mut theirs = app.snapshot();
        theirs.nodes[0].title = "their change, longer".to_string();
        crate::store::save_to(&file, &theirs).unwrap();
        app.nodes[0].prompt = "mine".to_string();
        app.save_document();
        assert_eq!(app.overwrite_confirm.as_deref(), Some(file.as_path()));
        let on_disk = crate::store::load_from(&file).unwrap();
        assert_eq!(
            on_disk.nodes[0].title, "their change, longer",
            "overwritten"
        );
        // Overwriting on purpose.
        assert!(app.save_document_to(&file));
        assert_eq!(
            crate::store::load_from(&file).unwrap().nodes[0].prompt,
            "mine"
        );
        app.save_document();
        assert!(
            app.overwrite_confirm.is_none(),
            "its own write counted as a change"
        );
    }

    /// "Save as" to another file makes a document of its own id.
    #[test]
    fn save_as_gives_the_new_file_its_own_id() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".to_string(), "p".to_string(), true);
        let dir = crate::store::TestDir::new("pc_save_as_id");
        let (one, two) = (dir.path().join("one.json"), dir.path().join("two.json"));
        assert!(app.save_document_to(&one));
        let first = app.extras.doc_id.clone();
        assert!(!first.is_empty());
        assert!(app.save_document_to(&one));
        assert_eq!(
            app.extras.doc_id, first,
            "saving the same file changed the id"
        );
        assert!(app.save_document_to(&two));
        assert_ne!(app.extras.doc_id, first, "two documents share one history");
        let a = crate::store::load_from(&one).unwrap().extras.doc_id;
        let b = crate::store::load_from(&two).unwrap().extras.doc_id;
        assert_ne!(a, b);
    }

    struct NoStorage;
    impl eframe::Storage for NoStorage {
        fn get_string(&self, _key: &str) -> Option<String> {
            None
        }
        fn set_string(&mut self, _key: &str, _value: String) {}
        fn remove_string(&mut self, _key: &str) {}
        fn flush(&mut self) {}
    }

    /// eframe's 30-second hook only starts the background autosave: no "saved" over the
    /// status line, no wait on the UI thread.
    #[test]
    fn the_periodic_save_hook_leaves_the_status_alone() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".to_string(), "p".to_string(), true);
        app.status = "working".to_string();
        app.last_save = Instant::now() - Duration::from_secs(5);
        eframe::App::save(&mut app, &mut NoStorage);
        assert_eq!(app.status, "working");
        assert!(
            app.autosaver.busy(),
            "nothing was started in the background"
        );
        let _ = app.autosaver.wait();
    }

    /// A node waiting to try again, or a batch between nodes, counts as work that stops.
    #[test]
    fn work_to_stop_counts_retries_and_batches() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        assert_eq!(app.work_to_stop(), (0, false));
        app.runctl.retry.insert(
            7,
            crate::runctl::RetryWait {
                due: Instant::now(),
            },
        );
        assert_eq!(app.work_to_stop(), (1, false));
        app.batch = BatchState::Running {
            queue: vec![1],
            done: Vec::new(),
            failed: Vec::new(),
            scope: BatchScope::All,
        };
        assert_eq!(app.work_to_stop(), (1, true));
    }

    /// A kept value is made once while young and for the same key; a new key, its age or
    /// a clear makes it again.
    #[test]
    fn a_recent_value_is_made_once_while_it_is_young() {
        let mut r: Recent<usize> = Recent::default();
        let mut made = 0;
        let ttl = Duration::from_secs(60);
        for _ in 0..5 {
            r.get("a", ttl, || {
                made += 1;
                made
            });
        }
        assert_eq!(made, 1);
        assert_eq!(*r.get("b", ttl, || 7), 7, "another key");
        r.clear();
        assert_eq!(*r.get("b", ttl, || 8), 8, "cleared");
        assert_eq!(*r.get("b", Duration::ZERO, || 9), 9, "too old");
    }

    /// After a run the earlier answer is the step before's answer: one text, not two.
    #[test]
    fn an_undo_step_shares_the_earlier_answer_with_the_step_before() {
        let mut node = PromptNode::new(1, "n".to_string(), "p".to_string(), true, [0.0, 0.0]);
        node.output = "first answer ".repeat(100);
        let one = SnapNodes::of(std::slice::from_mut(&mut node), None);
        node.prev_output = Some(std::mem::take(&mut node.output));
        node.output = "second answer".to_string();
        let two = SnapNodes::of(std::slice::from_mut(&mut node), Some(&one));
        let earlier = two.texts[0].1.as_ref().expect("earlier kept");
        assert!(
            std::sync::Arc::ptr_eq(earlier, &one.texts[0].0),
            "stored twice"
        );
    }

    /// A card that did not change between two steps is one card in memory, not two; the
    /// changed one is its own; both come back whole.
    #[test]
    fn an_undo_step_shares_the_cards_that_did_not_change() {
        let mut nodes: Vec<PromptNode> = (1..=3)
            .map(|id| {
                let mut n = PromptNode::new(
                    id,
                    format!("n{id}"),
                    "긴 프롬프트 ".repeat(200),
                    true,
                    [0.0; 2],
                );
                n.output = format!("answer {id}");
                n
            })
            .collect();
        let one = SnapNodes::of(&mut nodes, None);
        nodes[1].prompt.push_str(" changed");
        nodes[2].output = "a new answer".to_string();
        let two = SnapNodes::of(&mut nodes, Some(&one));
        let same = |id| std::sync::Arc::ptr_eq(one.card(id).unwrap(), two.card(id).unwrap());
        assert!(same(1), "an unchanged card was copied");
        assert!(!same(2), "a changed prompt was shared");
        assert!(same(3), "a new answer is not a new card");
        assert_eq!(
            nodes[0].output, "answer 1",
            "the texts went back on the cards"
        );
        let back = two.into_nodes();
        assert!(back[1].prompt.ends_with(" changed"));
        assert_eq!(back[2].output, "a new answer");
        assert_eq!(back[0].output, "answer 1");
    }
}
