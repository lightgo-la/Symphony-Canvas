//! Run control for batches: automatic retries, reuse fingerprints, run records (history and
//! resume), run variables and file watching. The pure parts live here; `run.rs` drives them.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use sha2::{Digest, Sha256};

use crate::llm::Usage;
use crate::node::PromptNode;
use crate::store::{RunMode, RunVar};

/// Longest wait a server's `Retry-After` may ask for before the next try.
pub const RETRY_AFTER_MAX: u64 = 120;

/// Longest output kept per node in a run record.
pub const RECORD_OUTPUT_MAX: usize = 20_000;

/// How often watched files are looked at.
pub const WATCH_EVERY: Duration = Duration::from_secs(3);

/// A node waiting to try again after a passing failure.
pub(crate) struct RetryWait {
    pub(crate) due: Instant,
}

/// What the last finished (or stopped) batch ran, for "run the failed ones again".
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LastBatch {
    pub(crate) ids: Vec<usize>,
    /// Failed, skipped after a failure, or never finished.
    pub(crate) failed: Vec<usize>,
    /// When it ended (unix seconds): a node finished after it ran since, on its own.
    pub(crate) ended: u64,
    /// Every card (id, title) when it ended, and when the batch before it ended: "what
    /// changed" names the cards added and removed between the two.
    pub(crate) titles: Vec<(usize, String)>,
    pub(crate) earlier: Vec<(usize, String)>,
}

impl LastBatch {
    /// The batch that just ended, after `before` (the one that ended before it).
    pub(crate) fn ended(
        ids: Vec<usize>,
        failed: Vec<usize>,
        nodes: &[crate::node::PromptNode],
        before: Option<&LastBatch>,
    ) -> Self {
        Self {
            ids,
            failed,
            ended: crate::state::unix_now(),
            titles: nodes.iter().map(|n| (n.id, n.title.clone())).collect(),
            earlier: before.map(|b| b.titles.clone()).unwrap_or_default(),
        }
    }
}

/// Why an acting node waits for a person before it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Hold {
    /// The canvas came from a file, the clipboard or elsewhere and nobody here trusts it yet.
    Untrusted,
    /// Text from outside reached its inputs through this node (id).
    Outside(usize),
    /// Run variables given by whoever started the run over MCP fill its prompt.
    Caller,
}

/// A node waiting in a discount batch: its request, and where its answer goes.
pub(crate) struct BatchSlot {
    pub(crate) id: usize,
    pub(crate) req: crate::llm::LlmRequest,
    pub(crate) tx: std::sync::mpsc::Sender<crate::run::JobResult>,
    pub(crate) progress: std::sync::mpsc::Sender<String>,
    pub(crate) cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// Bytes of text handed in as one batch: the API takes 256 MB at most, and past it refused
/// all of them (5,000 nodes with 48 KB of earlier answers each).
pub(crate) const BATCH_BYTES: usize = 150 << 20;

/// `slots` in batches of `most` bytes; one longer than that goes alone.
pub(crate) fn batch_parts(slots: Vec<BatchSlot>, most: usize) -> Vec<Vec<BatchSlot>> {
    let mut parts: Vec<Vec<BatchSlot>> = Vec::new();
    let mut used = 0;
    for slot in slots {
        let req = &slot.req;
        let size = req.prompt.len()
            + req.system.len()
            + req.context.iter().map(|c| c.text.len()).sum::<usize>()
            + req.images.iter().map(|i| i.data.len()).sum::<usize>();
        match parts.last_mut() {
            Some(part) if used + size <= most => {
                used += size;
                part.push(slot);
            }
            _ => {
                used = size;
                parts.push(vec![slot]);
            }
        }
    }
    parts
}

/// A batch that answers from a recorded run where nothing changed.
#[derive(Clone, Debug)]
pub(crate) struct Replay {
    pub(crate) record: RunRecord,
    /// A node the record has no answer for fails instead of running for real.
    pub(crate) offline: bool,
}

/// The record opened in the history window with every node's output, and the one before it:
/// read aside, and no other (30 runs of 5,000 answers were gigabytes read at once).
pub(crate) struct WholeRun {
    pub(crate) id: String,
    pub(crate) rx: Option<std::sync::mpsc::Receiver<WholePair>>,
    pub(crate) got: WholePair,
}

type WholePair = (Option<RunRecord>, Option<RunRecord>);

/// How long a run held at its start will roughly take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pace {
    /// Calls the settings let go out at once.
    pub(crate) at_once: usize,
    pub(crate) secs: f64,
    /// With as many at once as the app allows, when that is a good deal less.
    pub(crate) faster: Option<f64>,
}

/// What the run going on will have cost at its end, and how long it still takes: worked out
/// from what is done of it, now and then.
#[derive(Clone, Debug, Default)]
pub(crate) struct Outlook {
    pub(crate) begun: Option<std::time::Instant>,
    /// Nodes done when it was first looked at (a resumed run's).
    pub(crate) from: usize,
    pub(crate) done: usize,
    pub(crate) at: Option<std::time::Instant>,
    pub(crate) text: Option<String>,
}

/// A batch the cost estimate held back, kept so "run anyway" can start it as asked.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BlockedStart {
    pub(crate) targets: Vec<usize>,
    pub(crate) scope: crate::state::BatchScope,
    pub(crate) skipped_off: usize,
    pub(crate) skipped_empty: usize,
    /// It was a discount run.
    pub(crate) discount: bool,
    /// It runs in link order whatever the run mode (a file-watch or "with the nodes after
    /// it" run): lost, "run anyway" started the nodes after on old outputs.
    pub(crate) chain: bool,
    /// A resumed run: the batches its nodes already wait for and the nodes whose result is
    /// unknown. Lost, "run anyway" handed paid batches in again and re-ran side effects.
    pub(crate) reattach: HashMap<usize, String>,
    pub(crate) unknown: HashSet<usize>,
    /// The values the run was started with (a resumed run's, a caller's).
    pub(crate) vars: Option<Vec<RunVar>>,
    /// The record of the resumed run, closed once the run starts.
    pub(crate) resumed: Option<String>,
    /// What it was held for, when that is not the limit on its cost.
    pub(crate) why: Option<String>,
    /// What the run it goes on from had spent (`RunCtl::carry`).
    pub(crate) carry: (f64, u64),
    /// It is a row of an evaluation suite: whether it only pretends to send and save.
    pub(crate) suite: Option<bool>,
    pub(crate) pace: Option<Pace>,
    /// Half the price is offered for it: most of it can wait for a discount batch.
    pub(crate) cheaper: bool,
}

/// Paid nodes in one run started by hand from which it is asked about first: with no limit
/// set, one press started 5,000 paid calls (12-25).
pub(crate) const ASK_FROM: usize = 200;
/// Tokens no model reads at once.
pub(crate) const TOO_LONG_TOKENS: u64 = 1_000_000;
/// Characters no model reads at once, whatever the language.
pub(crate) const TOO_LONG_CHARS: usize = 4_000_000;

/// A stopped job that may still say what it cost: the provider bills what was sent.
pub(crate) struct LateBill {
    pub(crate) node: usize,
    pub(crate) rx: std::sync::mpsc::Receiver<crate::run::JobResult>,
    /// The model of the node as it was sent.
    pub(crate) model: String,
    /// A discount batch's node: billed at half the price.
    pub(crate) half: bool,
    /// The run it was part of.
    pub(crate) run: Option<String>,
    /// The stopped card's text: anything else there is a newer run's. None: the card is gone.
    pub(crate) said: Option<String>,
    /// Which stop it is of (see `RunCtl::last_stop`).
    pub(crate) stop: u64,
    pub(crate) until: std::time::Instant,
}

/// Batch-run state that is not the batch itself. Memory-only.
#[derive(Default)]
pub(crate) struct RunCtl {
    /// A deep discount run was warned about: a second press soon after starts it.
    pub(crate) discount_armed: Option<std::time::Instant>,
    /// What the canvas and the sub-canvases running in it have under way and have spent, and
    /// the providers that rest after a rate limit: no new call to one starts before the rest
    /// is over (a node waiting to retry gave its slot to the next, which went into the same
    /// limit).
    pub(crate) flow: crate::flow::Flow,
    /// When the last readiness pass left a node waiting for a slot that a sub-canvas has, or
    /// for a provider's rest to end: neither says when it is free.
    pub(crate) look_again: Option<std::time::Instant>,
    /// When the running batch's record was last written, and whether it changed since:
    /// a node's end is written at most once a second (each write serializes the whole
    /// record on the UI thread; at 500 nodes that froze a frame for seconds).
    pub(crate) record_written: Option<std::time::Instant>,
    pub(crate) record_pending: bool,
    /// A readiness pass is under way. A node that ends at once inside it (a reused answer,
    /// a budget refusal, a replay) asks for another pass instead of starting one itself:
    /// started from inside, each such node was a call level deeper, and about 900 of
    /// them overflowed the window thread's 1 MB stack and ended the app.
    pub(crate) launching: bool,
    pub(crate) relaunch: bool,
    /// What the batch had spent when the running readiness pass first asked (see
    /// `App::batch_spent`).
    pub(crate) pass_spent: std::cell::Cell<Option<(f64, u64)>>,
    pub(crate) in_pass: bool,
    /// Node id → index in the canvas, while a readiness pass runs (`App::ancestor_blocks`).
    pub(crate) pass_pos: Option<std::sync::Arc<HashMap<usize, usize>>>,
    /// Nodes waiting to try again, by id.
    pub(crate) retry: HashMap<usize, RetryWait>,
    /// Tries already used by the node's current run.
    pub(crate) attempts: HashMap<usize, u32>,
    /// Times the node's current run timed out and is tried again: each doubles its time
    /// limit. Tried again with the same limit, an answer that takes longer than it (a
    /// call that waits for the whole answer) was cut at the same point and paid each time.
    pub(crate) stretched: HashMap<usize, u32>,
    /// Nodes waiting for their tools' servers (see `App::waits_for_tools`).
    pub(crate) tool_waits: HashSet<usize>,
    /// When a running node's answer last said anything (see `retry::out_of_time`).
    pub(crate) heard: HashMap<usize, std::sync::Arc<crate::retry::Heard>>,
    /// Nodes whose AI may have the web searched, and whether it did (`autoweb`).
    pub(crate) searched: HashMap<usize, std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// What the node's earlier tries of its current run used (a failed agent's steps, an
    /// answer lost to thinking): added to the try that ends it. Set on the card by the
    /// try that ended it alone, a retry or a fallback took the cost of the others out of
    /// the node, the run record and the budget.
    pub(crate) carried: HashMap<usize, (crate::llm::Usage, Option<f64>)>,
    /// Tries a node's run used, kept from its end until its run record is written.
    pub(crate) tries_done: HashMap<usize, u32>,
    /// The node whose start just failed with its own error on the card.
    pub(crate) failed_on_start: Option<usize>,
    /// Step of its fallback chain a node's current run is on (1 = its first fallback).
    pub(crate) fallback: HashMap<usize, usize>,
    /// Step of its fallback chain a judge sent a node to (escalation); its next round
    /// starts there, and a further low score climbs on from it.
    pub(crate) cascade: HashMap<usize, usize>,
    /// Fingerprint of what a running job was given; becomes the node's on success.
    pub(crate) fingerprints: HashMap<usize, String>,
    pub(crate) last_batch: Option<LastBatch>,
    /// Record of the batch now running.
    pub(crate) record: Option<RunRecord>,
    /// Id of the newest batch started (for `canvas_get_run` without an id).
    pub(crate) last_run_id: Option<String>,
    /// Variable values for this batch only (a run started over MCP with its own values).
    pub(crate) vars_override: Option<Vec<RunVar>>,
    /// `vars_override` holds an evaluation suite's row, the person's own data, not values
    /// an MCP caller passed: nothing waits for approval over them.
    pub(crate) vars_from_suite: bool,
    /// The batch is a row of an evaluation suite, one that does not send, save, ask or wait
    /// (see `App::pretend_run`), and one of its nodes was stopped by hand.
    pub(crate) suite_row: bool,
    /// What such a row remembers: a copy of the canvas's memory as it is when the row
    /// starts. The canvas's own is left alone: put in its place and back again after, it was
    /// what another document opened meanwhile got, what an undo step held, and what the
    /// person had corrected in the window was lost (12-24).
    pub(crate) row_memory: Option<Vec<crate::memory::MemoryItem>>,
    pub(crate) pretend: bool,
    pub(crate) hand_stopped: bool,
    /// Last seen state of each watched node's files.
    pub(crate) watch: HashMap<usize, Vec<FileStamp>>,
    pub(crate) watch_checked: Option<Instant>,
    /// Watched nodes whose files changed while a batch was running: they start after it.
    pub(crate) watch_due: HashSet<usize>,
    /// A run the app was closed (or crashed) during, offered on start.
    pub(crate) resume: Option<RunRecord>,
    /// Resumed run: nodes that were acting when the app went away. Their result is unknown,
    /// so they are not started again on their own.
    pub(crate) unknown: HashSet<usize>,
    /// History window: the records listed and the one opened.
    pub(crate) history: Option<Vec<std::sync::Arc<RunRecord>>>,
    pub(crate) history_pick: Option<String>,
    /// The list being read, and the opened record with its outputs.
    pub(crate) history_job: Option<std::sync::mpsc::Receiver<Vec<std::sync::Arc<RunRecord>>>>,
    pub(crate) history_whole: Option<WholeRun>,
    pub(crate) history_open: bool,
    /// What is looked for in the list, and whether only runs with a failure are listed.
    pub(crate) history_find: String,
    pub(crate) history_failed: bool,
    pub(crate) history_hits: Option<HistoryHits>,
    /// The rows of the opened run that fit both, for that run and that search.
    pub(crate) history_rows: Option<(HistoryRowsOf, Vec<usize>)>,
    /// The runs ticked in the list, by id.
    pub(crate) history_marked: HashSet<String>,
    /// "Delete" pressed once, for all of them or the ticked ones, and when: a second press
    /// within a few seconds deletes them.
    pub(crate) history_armed: Option<(bool, Instant)>,
    /// Records being deleted: how many went and how many could not.
    pub(crate) history_gone: Option<std::sync::mpsc::Receiver<(usize, usize)>>,
    /// Run variable editor window.
    pub(crate) vars_open: bool,
    /// The node `spawn_generate` filled with values an MCP caller passed: its prompt no
    /// longer shows the `{{var.NAME}}` that `hold_reason` looks for.
    pub(crate) caller_filled: Option<usize>,
    /// The node `spawn_generate` starts with its run variables already filled into its
    /// prompt: what it is approved with is that prompt as it is, not filled again (a value
    /// holding `{{var.…}}` came out twice filled, and every approval held it again).
    pub(crate) prefilled: Option<usize>,
    /// Acting nodes waiting for a person (shown like an approval), and why.
    pub(crate) held: HashMap<usize, Hold>,
    /// Nodes a person let through: the next start of each goes ahead without asking.
    pub(crate) cleared: HashSet<usize>,
    /// What a held node showed the person (prompt, instructions): approving runs it only
    /// if it is still that.
    pub(crate) held_text: HashMap<usize, (String, String, String)>,
    /// Waiting approvals a person stopped from answering themselves (they want to look
    /// first, or started editing the text).
    pub(crate) auto_paused: HashSet<usize>,
    /// Nodes whose last start was approved by the settings, not by a person: the card says
    /// so until the node starts again.
    pub(crate) auto_approved: HashSet<usize>,
    /// The record of the batch that ended last, kept for `canvas_get_run` until its file is
    /// surely on disk.
    pub(crate) finished: Option<RunRecord>,
    /// This batch sends its Claude nodes to the Message Batches API.
    pub(crate) discount: bool,
    /// Discount nodes queued this frame, handed in together.
    pub(crate) to_batch: Vec<BatchSlot>,
    /// Nodes whose job is a discount batch (priced at half, no run slot).
    pub(crate) batched: HashSet<usize>,
    /// Batches handed in, for the run record (filled by the batch threads).
    pub(crate) batch_log: std::sync::Arc<std::sync::Mutex<Vec<RecordBatch>>>,
    /// A resumed run: nodes whose answer is in a batch already handed in.
    pub(crate) reattach: HashMap<usize, String>,
    /// This batch follows the links whatever the run mode (started by a changed file or a
    /// schedule with the nodes after it).
    pub(crate) force_chain: bool,
    /// Started by a schedule or a changed file, with nobody at the screen: a missing key
    /// fails the nodes (and sends the end-of-run alarm) instead of refusing the start.
    pub(crate) unattended: bool,
    /// Spent by judge rounds that later rounds replaced (USD, tokens): still this batch's.
    pub(crate) extra_usd: f64,
    pub(crate) extra_tokens: u64,
    /// What the run this one goes on from had spent (USD, tokens): counted against the
    /// limits, not in this run's own cost.
    pub(crate) carried_spent: (f64, u64),
    /// The same, for the next start.
    pub(crate) carry: (f64, u64),
    /// Jobs a person stopped whose bill may still come (see `App::keep_bill`).
    pub(crate) bills: Vec<LateBill>,
    /// Stops counted so far, and the last one of each node whose bill may still come.
    pub(crate) stops: u64,
    pub(crate) last_stop: HashMap<usize, u64>,
    /// The file list each watched node had at the last look.
    pub(crate) watch_spec: HashMap<usize, String>,
    /// Whether the last run of each agent called a tool that may have changed something.
    pub(crate) acted: HashMap<usize, std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// What the running batch has to say at its end besides how it went.
    pub(crate) notes: Vec<String>,
    /// "Compare AIs" on an agent whose tools change things was warned about: a second press
    /// soon after on the same card starts it.
    pub(crate) compare_armed: Option<(usize, std::time::Instant)>,
    /// Places for a text of the person's that a start was held for (card, place), and when
    /// it was last pressed (`App::held_for_blanks`).
    pub(crate) blanks_held: Option<(std::time::Instant, Vec<(usize, String)>)>,
    /// Cards held because an input of theirs failed, each with that input.
    pub(crate) failed_held: Option<(std::time::Instant, Vec<(usize, usize)>)>,
    /// Those that were run as they are: not asked about again.
    pub(crate) blanks_ok: HashSet<(usize, String)>,
    /// Another program starts the run (`canvas_run`): there is no one to press again.
    pub(crate) called: bool,
    /// The job whose result is being handled right now (still listed as pending).
    pub(crate) finishing: Option<usize>,
    /// What each node of the batch was given when it started (`RunNode::key`).
    pub(crate) keys: HashMap<usize, String>,
    /// The running batch replays this record.
    pub(crate) replay: Option<Replay>,
    /// The history window's "replay offline" choice.
    pub(crate) replay_offline: bool,
    /// A batch whose estimate was over the limits, waiting for "run anyway".
    pub(crate) blocked: Option<BlockedStart>,
    pub(crate) outlook: Outlook,
    /// The next batch starts whatever its estimate ("run anyway").
    pub(crate) over_ok: bool,
    /// The last estimate shown in the run menu, and the provider count still coming in
    /// (node id, counted input tokens).
    pub(crate) estimate: Option<crate::estimate::Estimate>,
    pub(crate) estimate_job: Option<std::sync::mpsc::Receiver<Vec<(usize, u64)>>>,
    writer: Option<RecordWriter>,
}

/// The record writer thread and the way to hand it writes.
type RecordWriter = (
    std::sync::mpsc::Sender<RecordWrite>,
    std::thread::JoinHandle<()>,
);

/// The values a record holds, but for those it was not given because they are secret: the
/// canvas's own, `now`, stand. Taken as they are in it, they were empty.
pub(crate) fn recorded_vars<'a>(
    rec: &'a [RunVar],
    now: &'a [RunVar],
) -> impl Iterator<Item = &'a RunVar> {
    rec.iter().filter(move |v| {
        !crate::store::looks_secret(&v.name)
            && !(v.value.is_empty() && now.iter().any(|c| c.name == v.name && c.is_secret()))
    })
}

impl RunCtl {
    /// Whether the batch is a row of an evaluation suite, and one that only pretends.
    pub(crate) fn suite_state(&self) -> Option<bool> {
        self.suite_row.then_some(self.pretend)
    }

    /// Makes the next batch a suite's row again (`suite_state`), or no row.
    pub(crate) fn set_suite_state(&mut self, suite: Option<bool>) {
        self.suite_row = suite.is_some();
        self.pretend = suite == Some(true);
        self.vars_from_suite = suite.is_some();
        if suite.is_none() {
            self.row_memory = None;
        }
    }

    /// Drops everything tied to running jobs (cancel all, document swap).
    pub(crate) fn clear_jobs(&mut self) {
        self.retry.clear();
        self.attempts.clear();
        self.stretched.clear();
        self.carried.clear();
        self.tries_done.clear();
        self.fallback.clear();
        self.cascade.clear();
        self.fingerprints.clear();
        self.vars_override = None;
        self.vars_from_suite = false;
        self.suite_row = false;
        self.row_memory = None;
        self.pretend = false;
        self.unknown.clear();
        self.held.clear();
        self.cleared.clear();
        self.held_text.clear();
        self.auto_paused.clear();
        self.auto_approved.clear();
        self.keys.clear();
        self.replay = None;
        self.discount = false;
        self.force_chain = false;
        self.to_batch.clear();
        self.batched.clear();
        self.reattach.clear();
        self.notes.clear();
    }

    /// The nodes something of a run waits for or is kept for.
    pub(crate) fn waiting_nodes(&self) -> Vec<usize> {
        let mut ids: Vec<usize> = self.retry.keys().copied().collect();
        ids.extend(self.attempts.keys());
        ids.extend(self.held.keys());
        ids.extend(self.cleared.iter());
        ids.extend(self.held_text.keys());
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    /// Drops what the run keeps for a card that was deleted: a retry left waiting ran the
    /// card, paid, as soon as undo brought it back (12-23, u3).
    pub(crate) fn forget_node(&mut self, id: usize) {
        self.retry.remove(&id);
        self.attempts.remove(&id);
        self.stretched.remove(&id);
        self.carried.remove(&id);
        self.fallback.remove(&id);
        self.cascade.remove(&id);
        self.fingerprints.remove(&id);
        self.keys.remove(&id);
        self.held.remove(&id);
        self.cleared.remove(&id);
        self.held_text.remove(&id);
        // Brought back by undo, a card deleted while its discount batch ran cost half and
        // took no run slot in its next, ordinary run.
        self.batched.remove(&id);
        self.to_batch.retain(|slot| slot.id != id);
        self.acted.remove(&id);
    }

    /// Drops what belongs to the outgoing canvas. Node ids restart per document, so the
    /// last batch, a resume offer or watched files would land on unrelated cards.
    pub(crate) fn forget_document(&mut self) {
        self.clear_jobs();
        self.last_batch = None;
        self.record = None;
        self.resume = None;
        self.bills.clear();
        self.last_stop.clear();
        self.acted.clear();
        self.compare_armed = None;
        self.blanks_held = None;
        self.blanks_ok.clear();
        self.carried_spent = (0.0, 0);
        self.watch.clear();
        self.watch_spec.clear();
        self.watch_due.clear();
        self.history_pick = None;
        self.history_marked.clear();
        self.history_armed = None;
        self.blocked = None;
        self.estimate = None;
        self.estimate_job = None;
    }

    /// Writes a record without holding up the frame: one writer thread keeps the order.
    /// Tests write at once so they can read it back.
    pub(crate) fn write(&mut self, path: PathBuf, json: String) {
        self.hand(RecordWrite::Whole(path, json));
    }

    /// Adds a step to the record at `path`.
    pub(crate) fn write_step(&mut self, path: PathBuf, step: RunStep) {
        self.hand(RecordWrite::Step(path, step));
    }

    /// Deletes records from `dir`, after the writes handed in before: the ones named, or
    /// (None) all but `keep`, the runs going on. The answer: how many went, and how many
    /// could not.
    pub(crate) fn delete(
        &mut self,
        dir: PathBuf,
        ids: Option<Vec<String>>,
        keep: Vec<String>,
    ) -> std::sync::mpsc::Receiver<(usize, usize)> {
        // A bill that comes late for the run just ended wrote its file again.
        let gone = |id: &String| match &ids {
            Some(ids) => ids.contains(id),
            None => !keep.contains(id),
        };
        if self.finished.as_ref().is_some_and(|r| gone(&r.id)) {
            self.finished = None;
        }
        if self.resume.as_ref().is_some_and(|r| gone(&r.id)) {
            self.resume = None;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.hand(RecordWrite::Delete { dir, ids, keep, tx });
        rx
    }

    fn hand(&mut self, write: RecordWrite) {
        #[cfg(test)]
        if !ASIDE.load(std::sync::atomic::Ordering::Relaxed) {
            write.run();
            return;
        }
        // Sent, not copied: a failed send hands it back.
        let write = match &self.writer {
            Some((tx, _)) => match tx.send(write) {
                Ok(()) => return,
                Err(std::sync::mpsc::SendError(back)) => back,
            },
            None => write,
        };
        let (tx, rx) = std::sync::mpsc::channel::<RecordWrite>();
        let spawned = std::thread::Builder::new()
            .name("run-records".to_string())
            .spawn(move || {
                while let Ok(write) = rx.recv() {
                    write.run();
                }
            });
        match spawned {
            Ok(handle) => match tx.send(write) {
                Ok(()) => self.writer = Some((tx, handle)),
                Err(std::sync::mpsc::SendError(write)) => write.run(),
            },
            Err(_) => write.run(),
        }
    }

    /// Waits for the queued record writes (on exit, before the process ends).
    pub(crate) fn flush(&mut self) {
        if let Some((tx, handle)) = self.writer.take() {
            drop(tx);
            let _ = handle.join();
        }
    }
}

/// Tests write in the frame that asks, to read it back; one that measures frames writes as
/// the app does.
#[cfg(test)]
pub(crate) static ASIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// One write for the record thread.
enum RecordWrite {
    Whole(PathBuf, String),
    Step(PathBuf, RunStep),
    Delete {
        dir: PathBuf,
        ids: Option<Vec<String>>,
        keep: Vec<String>,
        tx: std::sync::mpsc::Sender<(usize, usize)>,
    },
}

impl RecordWrite {
    fn run(self) {
        match self {
            Self::Whole(path, json) => write_record(&path, &json),
            Self::Step(path, step) => {
                use std::io::Write;
                let Ok(line) = serde_json::to_string(&step) else {
                    return;
                };
                // A line of its own whatever the one before it was cut to.
                let _ = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(steps_path(&path))
                    .and_then(|mut f| f.write_all(format!("\n{line}\n").as_bytes()));
            }
            Self::Delete { dir, ids, keep, tx } => {
                let _ = tx.send(delete_records(&dir, ids.as_deref(), &keep));
            }
        }
    }
}

/// Deletes the records of `ids` in `dir`, or (None) every one but `keep`, with their steps.
/// How many went and how many could not (held open by another program).
fn delete_records(dir: &Path, ids: Option<&[String]>, keep: &[String]) -> (usize, usize) {
    let paths =
        |ids: &[String]| -> Vec<PathBuf> { ids.iter().map(|id| record_path(dir, id)).collect() };
    let files = match ids {
        Some(ids) => paths(ids),
        None => {
            let keep = paths(keep);
            let mut files = record_files(dir);
            files.retain(|p| !keep.contains(p));
            files
        }
    };
    let (mut went, mut left) = (0, 0);
    for file in files {
        match std::fs::remove_file(&file) {
            Ok(()) => went += 1,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => {
                left += 1;
                continue;
            }
        }
        let _ = std::fs::remove_file(steps_path(&file));
    }
    (went, left)
}

/// Writes a record whole; the steps after the one before it are in it.
pub(crate) fn write_record(path: &Path, json: &str) {
    if write_file(path, json) {
        let _ = std::fs::remove_file(steps_path(path));
    }
}

/// Writes `text` to `path` and waits until the disk has it: renamed over the old file before
/// that, a power cut left an empty one.
pub(crate) fn write_through(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut file = std::fs::File::create(path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

/// Writes a file of the app's own folder, whole or not at all.
pub(crate) fn write_file(path: &Path, json: &str) -> bool {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Whole or nothing: a reader (resume on the next start) never sees half a file.
    let tmp = path.with_extension("json.tmp");
    let done = write_through(&tmp, json).is_ok() && std::fs::rename(&tmp, path).is_ok();
    if !done {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

// ── Retries ─────────────────────────────────────────────────────

/// Wait before try `attempt` (1 = the first retry): the server's `Retry-After` when it gave
/// one, else 2, 4, 8 … seconds (at most a minute) with ±25% jitter from `seed`, so nodes
/// that failed together do not all come back in the same instant.
pub fn retry_delay(attempt: u32, retry_after: Option<u64>, seed: u64) -> Duration {
    if let Some(secs) = retry_after {
        // The server's wait and up to a quarter more: nodes told "20" came back in the
        // same millisecond and hit the limit together again.
        let base = secs.clamp(1, RETRY_AFTER_MAX) * 1000;
        return Duration::from_millis(base + seed % (base / 4 + 1));
    }
    let ms = 1000u64
        .saturating_mul(2u64.saturating_pow(attempt.clamp(1, 6)))
        .min(60_000) as i64;
    let jitter = (seed % 501) as i64 - 250;
    Duration::from_millis((ms + ms * jitter / 1000).max(500) as u64)
}

// ── Reuse ───────────────────────────────────────────────────────

/// SHA-256 of what a run is given. `serde_json` writes object keys sorted, so equal values
/// give equal text.
pub fn fingerprint(value: &serde_json::Value) -> String {
    hex(&Sha256::digest(value.to_string().as_bytes()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Size and change time of a file a node reads, for its fingerprint and file watching.
#[derive(Clone, Debug, PartialEq)]
pub struct FileStamp {
    pub name: String,
    pub len: Option<u64>,
    pub modified: Option<SystemTime>,
}

impl FileStamp {
    pub fn of(path: &Path) -> FileStamp {
        let meta = std::fs::metadata(path).ok();
        FileStamp {
            name: path.display().to_string(),
            len: meta.as_ref().map(std::fs::Metadata::len),
            modified: meta.and_then(|m| m.modified().ok()),
        }
    }

    pub fn key(&self) -> String {
        let at = self
            .modified
            .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_millis());
        format!("{}|{:?}|{at}", self.name, self.len)
    }
}

/// The files a file-read node names (inside `dir`), as they are now. A name that escapes
/// the folder is left out; a missing file is listed without size.
pub fn file_stamps(dir: &Path, spec: &str) -> Vec<FileStamp> {
    spec.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .filter_map(|name| crate::exec::safe_path(dir, name).ok())
        .map(|path| FileStamp::of(&path))
        .collect()
}

// ── Run variables ───────────────────────────────────────────────

/// The day and the time, under the names no variable has to be made for.
pub(crate) fn of_the_moment(name: &str) -> Option<String> {
    let form = match name.trim() {
        "오늘" | "today" => "%Y-%m-%d",
        "지금" | "now" => "%Y-%m-%d %H:%M",
        "시각" | "time" => "%H-%M",
        _ => return None,
    };
    Some(chrono::Local::now().format(form).to_string())
}

/// Fills every `{{var.name}}` with its value. Values go in as written and are not read
/// again, so a value cannot name another variable. Err(name) for one that does not exist.
pub fn fill_vars(text: &str, vars: &[RunVar]) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("{{var.") {
        out.push_str(&rest[..at]);
        let after = &rest[at + "{{var.".len()..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[at..]);
            return Ok(out);
        };
        let name = after[..end].trim();
        match vars.iter().find(|v| v.name.trim() == name) {
            Some(var) => out.push_str(&var.value),
            None => out.push_str(&of_the_moment(name).ok_or_else(|| name.to_string())?),
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

/// A usable variable name: letters, digits, `_`, `-`, `.` (Korean included), no spaces.
pub fn valid_var_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// `base` values overlaid with `over` (by name).
pub fn merged_vars(base: &[RunVar], over: &[RunVar]) -> Vec<RunVar> {
    let mut out = base.to_vec();
    for v in over {
        match out.iter_mut().find(|b| b.name == v.name) {
            Some(b) => b.value = v.value.clone(),
            None => out.push(v.clone()),
        }
    }
    out
}

// ── Graph ───────────────────────────────────────────────────────

/// `id` and every node after it (following links forward), `id` first.
pub fn downstream(nodes: &[PromptNode], id: usize) -> Vec<usize> {
    let mut out = vec![id];
    let mut i = 0;
    while i < out.len() {
        let cur = out[i];
        for n in nodes {
            if n.inputs.contains(&cur) && !out.contains(&n.id) {
                out.push(n.id);
            }
        }
        i += 1;
    }
    out
}

/// Every node before `id` (following links back) and `id` itself, `id` last.
pub fn upstream(nodes: &[PromptNode], id: usize) -> Vec<usize> {
    // By map and set: found by scanning, one walk was nodes² and a parallel batch's
    // readiness pass (a walk per node) nodes³ on the window's thread.
    let by_id: std::collections::HashMap<usize, &PromptNode> =
        nodes.iter().map(|n| (n.id, n)).collect();
    let mut seen: HashSet<usize> = HashSet::from([id]);
    let mut out = vec![id];
    let mut i = 0;
    while i < out.len() {
        if let Some(n) = by_id.get(&out[i]) {
            for src in &n.inputs {
                if by_id.contains_key(src) && seen.insert(*src) {
                    out.push(*src);
                }
            }
        }
        i += 1;
    }
    out.remove(0);
    out.push(id);
    out
}

/// Whether a flow gate (approval, branch, wait, judge) among `within` lies somewhere before
/// `id`.
#[cfg(test)]
pub fn gate_above(nodes: &[PromptNode], id: usize, within: &[usize]) -> bool {
    let gates: HashSet<usize> = nodes
        .iter()
        .filter(|n| n.waits_for_inputs())
        .map(|n| n.id)
        .collect();
    if gates.is_empty() {
        return false;
    }
    upstream(nodes, id)
        .into_iter()
        .any(|a| a != id && gates.contains(&a) && within.contains(&a))
}

/// `gate_above` for every node at once: the nodes with a flow gate among `within` somewhere
/// before them (a gate itself only when another one is above it). One walk down from each
/// gate instead of a walk up from every node, which was nodes² for each readiness pass.
pub fn gated_below(nodes: &[PromptNode], within: &HashMap<usize, usize>) -> HashSet<usize> {
    let gates: Vec<usize> = nodes
        .iter()
        .filter(|n| n.waits_for_inputs() && within.contains_key(&n.id))
        .map(|n| n.id)
        .collect();
    let mut out = HashSet::new();
    if gates.is_empty() {
        return out;
    }
    // Who reads each node: links point back (`inputs`), the walk goes forward.
    let mut readers: HashMap<usize, Vec<usize>> = HashMap::new();
    for n in nodes {
        for src in &n.inputs {
            readers.entry(*src).or_default().push(n.id);
        }
    }
    for gate in gates {
        let mut seen: HashSet<usize> = HashSet::from([gate]);
        let mut todo: Vec<usize> = readers.get(&gate).cloned().unwrap_or_default();
        while let Some(id) = todo.pop() {
            if !seen.insert(id) {
                continue;
            }
            out.insert(id);
            if let Some(next) = readers.get(&id) {
                todo.extend(next.iter().copied());
            }
        }
    }
    out
}

/// The node whose outside text reaches `id`: any node before it that brings in text from
/// outside, unless a person approved the text on the way (an approval node stops the walk)
/// or the source answered nothing. Follows every link back, as the context does.
pub fn outside_source(nodes: &[PromptNode], id: usize) -> Option<usize> {
    let start = nodes.iter().find(|n| n.id == id)?;
    let mut seen = vec![id];
    let mut stack: Vec<usize> = start.inputs.clone();
    while let Some(cur) = stack.pop() {
        if seen.contains(&cur) {
            continue;
        }
        seen.push(cur);
        let Some(src) = nodes.iter().find(|n| n.id == cur) else {
            continue;
        };
        if src.mode == crate::node::NodeMode::Approve {
            continue;
        }
        if (src.brings_outside_text() || src.outside_output) && !src.output.trim().is_empty() {
            return Some(src.id);
        }
        stack.extend(src.inputs.iter().copied());
    }
    None
}

// ── Run records ─────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunState {
    /// Still going (on disk: the app went away without saying, e.g. a crash).
    #[default]
    Running,
    Done,
    Cancelled,
    /// The app was closed while it ran.
    Interrupted,
}

/// One batch run: what ran, how it ended, what each node answered.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct RunRecord {
    pub id: String,
    pub started: u64,
    #[serde(default)]
    pub ended: Option<u64>,
    #[serde(default)]
    pub state: RunState,
    #[serde(default)]
    pub mode: RunMode,
    /// "all", "selected" or "compare".
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub queue: Vec<usize>,
    #[serde(default)]
    pub done: Vec<usize>,
    #[serde(default)]
    pub failed: Vec<usize>,
    /// Nodes that were running when this was written.
    #[serde(default)]
    pub running: Vec<usize>,
    #[serde(default)]
    pub nodes: Vec<RunNode>,
    /// Variable values the run used (a value named like a secret is left out).
    #[serde(default)]
    pub vars: Vec<RunVar>,
    /// The screen's language, which the answers follow (none in a record from before).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<crate::i18n::Lang>,
    /// Claude nodes went to the Message Batches API (half price, up to a day).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discount: bool,
    /// The batches handed in, so a resumed run picks their answers up instead of asking
    /// (and paying) again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub batches: Vec<RecordBatch>,
    /// Spent by judge rounds a later round replaced (USD, tokens).
    #[serde(default)]
    pub extra: (f64, u64),
    /// Spent by the interrupted runs this one goes on from (USD, tokens): against the
    /// limits only, their own records hold it.
    #[serde(default)]
    pub carried: (f64, u64),
    /// Version of the canvas the run started from (see `versions`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The process that made the run (0: a record from before this was kept). While that
    /// process still runs, the run is its, not one to resume: a second copy of the app
    /// offered it and ran every node again, paid twice.
    #[serde(default)]
    pub pid: u32,
    /// It was a row of an evaluation suite: whether it only pretended to send and save.
    /// Not kept, a resumed row sent its mails and wrote its files (12-26, A1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suite: Option<bool>,
    /// Counts the whole writes: the steps beside the file (see `RunStep`) go with the
    /// write they came after, and with no other.
    #[serde(default)]
    pub rev: u64,
    /// Where each node's entry is in `nodes` (memory only, see `put`).
    #[serde(skip)]
    pub at: HashMap<usize, usize>,
    /// Nodes whose entry changed since the last write (memory only).
    #[serde(skip)]
    pub fresh: Vec<usize>,
}

/// What changed in a running record since its last write: a line in the file beside it.
/// Written whole each second, the record of 5,000 long answers was 97 MB a second, 70 ms of
/// it on the window's thread, and hundreds of gigabytes over the run (12-25).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct RunStep {
    rev: u64,
    nodes: Vec<RunNode>,
    done: Vec<usize>,
    failed: Vec<usize>,
    running: Vec<usize>,
    extra: (f64, u64),
}

/// One Message Batch of a run and the nodes it answers.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RecordBatch {
    pub id: String,
    pub nodes: Vec<usize>,
}

/// One finished node of a run.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RunNode {
    pub id: usize,
    pub title: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub secs: Option<f32>,
    #[serde(default)]
    pub usage: Option<Usage>,
    #[serde(default)]
    pub cost: Option<f64>,
    /// The last answer was reused instead of calling again.
    #[serde(default)]
    pub reused: bool,
    /// Left out: no branch led to it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skipped: bool,
    /// Automatic retries it took.
    #[serde(default)]
    pub tries: u32,
    /// Who answered when it was not the node's own provider (a fallback).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_by: Option<String>,
    /// What it was given when it started (settings, prompt, inputs), hashed: a replay hands
    /// this answer back only to a node given the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

impl RunNode {
    /// It ran and did not come through. One that no branch led to did not run: the history
    /// and the trace counted it as failed, as the MCP report did (12-23, r9; 12-24, C9).
    pub fn failed(&self) -> bool {
        !self.ok && !self.skipped
    }

    pub fn of(node: &PromptNode, tries: u32) -> RunNode {
        RunNode {
            id: node.id,
            title: node.title.clone(),
            mode: crate::blueprint::mode_name_of(node).to_string(),
            ok: !node.output.trim().is_empty() && !crate::node::is_failed_output(&node.output),
            output: node.output.chars().take(RECORD_OUTPUT_MAX).collect(),
            secs: node.last_secs,
            usage: (!node.reused).then_some(node.last_usage).flatten(),
            cost: (!node.reused).then_some(node.last_cost).flatten(),
            reused: node.reused,
            skipped: node.branch_skipped,
            tries,
            answered_by: node.answered_by.clone(),
            key: None,
        }
    }
}

impl RunRecord {
    /// A new record for a batch starting now.
    pub fn start(mode: RunMode, scope: &str, queue: Vec<usize>, vars: &[RunVar]) -> RunRecord {
        RunRecord {
            id: new_run_id(),
            started: crate::state::unix_now(),
            mode,
            scope: scope.to_string(),
            queue,
            pid: std::process::id(),
            vars: vars
                .iter()
                .map(|v| RunVar {
                    name: v.name.clone(),
                    value: if v.is_secret() {
                        String::new()
                    } else {
                        v.value.clone()
                    },
                })
                .collect(),
            ..Default::default()
        }
    }

    /// The changes since the last write, taking the batch's lists as they are now. None when
    /// they are not the written ones with more at the end (a judge sent work back, a card
    /// was deleted): the whole record is written then.
    pub fn step(
        &mut self,
        queue: &[usize],
        done: &[usize],
        failed: &[usize],
        running: Vec<usize>,
        extra: (f64, u64),
    ) -> Option<RunStep> {
        if self.rev == 0
            || self.queue != queue
            || !done.starts_with(&self.done)
            || !failed.starts_with(&self.failed)
        {
            return None;
        }
        let changed: HashSet<usize> = self.fresh.drain(..).collect();
        let step = RunStep {
            rev: self.rev,
            nodes: self
                .nodes
                .iter()
                .filter(|n| changed.contains(&n.id))
                .cloned()
                .collect(),
            done: done[self.done.len()..].to_vec(),
            failed: failed[self.failed.len()..].to_vec(),
            running,
            extra,
        };
        self.done.extend(&step.done);
        self.failed.extend(&step.failed);
        self.running.clone_from(&step.running);
        self.extra = extra;
        Some(step)
    }

    /// Puts a step written after this record into it.
    fn take_step(&mut self, step: RunStep) {
        if step.rev != self.rev {
            return;
        }
        for n in step.nodes {
            self.put(n);
        }
        self.done.extend(step.done);
        self.failed.extend(step.failed);
        self.running = step.running;
        self.extra = step.extra;
    }

    /// Records (or replaces) one node's result.
    pub fn put(&mut self, node: RunNode) {
        self.fresh.push(node.id);
        // Found by id: a scan of every entry for each finished node was nodes² over a run.
        if self.at.len() != self.nodes.len() {
            self.at = self
                .nodes
                .iter()
                .enumerate()
                .map(|(i, n)| (n.id, i))
                .collect();
        }
        match self.at.get(&node.id).copied() {
            Some(i) if self.nodes.get(i).is_some_and(|n| n.id == node.id) => self.nodes[i] = node,
            Some(_) => {
                // The list changed under the index: look it up the slow way, start again.
                self.at.clear();
                match self.nodes.iter_mut().find(|n| n.id == node.id) {
                    Some(old) => *old = node,
                    None => self.nodes.push(node),
                }
            }
            None => {
                self.at.insert(node.id, self.nodes.len());
                self.nodes.push(node);
            }
        }
    }

    /// What a stopped node turned out to have cost, added to its entry. `card` is the node as
    /// it is now, for a run that was closed before the node had an entry (everything
    /// stopped at once): an entry that is there keeps its answer, key and tries.
    pub fn bill(&mut self, card: RunNode, used: &Usage, cost: Option<f64>) {
        match self.nodes.iter_mut().find(|n| n.id == card.id) {
            Some(entry) => {
                entry.usage.get_or_insert_with(Default::default).add(used);
                if let Some(c) = cost {
                    *entry.cost.get_or_insert(0.0) += c;
                }
                self.fresh.push(card.id);
            }
            None => self.put(card),
        }
    }

    /// Spent USD (only priced calls) and tokens; reused answers cost nothing.
    pub fn spent(&self) -> (f64, u64) {
        let cost = self.extra.0 + self.nodes.iter().filter_map(|n| n.cost).sum::<f64>();
        let tokens = self.extra.1
            + self
                .nodes
                .iter()
                .filter_map(|n| n.usage.as_ref())
                .map(usage_tokens)
                .sum::<u64>();
        (cost, tokens)
    }

    /// The nodes it ran are still on this canvas under the same titles, so resuming it
    /// lands on the right cards.
    pub fn matches(&self, nodes: &[PromptNode]) -> bool {
        let titles: HashMap<usize, &str> = nodes.iter().map(|n| (n.id, n.title.as_str())).collect();
        !self.queue.is_empty()
            && self.queue.iter().all(|id| titles.contains_key(id))
            && self
                .nodes
                .iter()
                .all(|r| titles.get(&r.id).is_some_and(|title| *title == r.title))
    }

    /// It stopped without ending: offer to go on.
    pub fn resumable(&self) -> bool {
        matches!(self.state, RunState::Running | RunState::Interrupted)
            && self.done.len() < self.queue.len()
    }
}

/// Every token a call used: fresh and cached input, cache writes, output.
pub fn usage_tokens(u: &Usage) -> u64 {
    u.input + u.cache_read + u.cache_write + u.output
}

/// Sortable and unique enough: UTC time plus a few random hex digits. Local time sorted
/// wrong across a change to or from summer time (an hour repeats) or a move to another
/// zone, and the newest record was taken for one that was not.
pub fn new_run_id() -> String {
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ");
    let salt = crate::otel::random_hex(2);
    format!("{stamp}-{salt}")
}

/// When a record file's run started, as UTC seconds, from its name: `YYYYMMDDTHHMMSSZ`
/// (UTC), or the older `YYYYMMDD-HHMMSS` (this PC's local time then, read as local now).
/// None for a name that says neither.
fn record_started(path: &Path) -> Option<i64> {
    use chrono::{NaiveDateTime, TimeZone};
    let name = path.file_name()?.to_str()?;
    let id = name.strip_prefix("run-")?.strip_suffix(".json")?;
    if let Some(stamp) = id.get(..16).filter(|s| s.ends_with('Z')) {
        let at = NaiveDateTime::parse_from_str(&stamp[..15], "%Y%m%dT%H%M%S").ok()?;
        return Some(at.and_utc().timestamp());
    }
    let at = NaiveDateTime::parse_from_str(id.get(..15)?, "%Y%m%d-%H%M%S").ok()?;
    chrono::Local
        .from_local_datetime(&at)
        .earliest()
        .map(|t| t.timestamp())
}

/// Folder of the run records, next to the save file (`…/prompt_canvas_gui-runs`).
pub fn runs_dir() -> Option<PathBuf> {
    let store = crate::store::store_path()?;
    let stem = store.file_stem()?.to_string_lossy().to_string();
    Some(store.with_file_name(format!("{stem}-runs")))
}

pub fn record_path(dir: &Path, id: &str) -> PathBuf {
    let safe: String = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    dir.join(format!("run-{safe}.json"))
}

/// Record files, newest first by the start time in their names (a name that says none
/// counts as oldest).
fn record_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("run-") && n.ends_with(".json"))
                })
                .collect()
        })
        .unwrap_or_default();
    // The time read once per file, then the name to break ties.
    let mut keyed: Vec<(Option<i64>, PathBuf)> =
        files.drain(..).map(|p| (record_started(&p), p)).collect();
    keyed.sort();
    keyed.reverse();
    keyed.into_iter().map(|(_, p)| p).collect()
}

/// The file of a running record's steps, beside it.
pub fn steps_path(path: &Path) -> PathBuf {
    path.with_extension("steps")
}

/// A record with the steps written after it.
pub fn load_record(path: &Path) -> Option<RunRecord> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut rec: RunRecord = serde_json::from_str(&text).ok()?;
    if let Ok(bytes) = std::fs::read(steps_path(path)) {
        // Line by line: the last one may be half a line (the power went), and the node it
        // was of runs again.
        for line in bytes.split(|b| *b == b'\n') {
            if let Ok(step) = serde_json::from_slice::<RunStep>(line) {
                rec.take_step(step);
            }
        }
        rec.fresh.clear();
    }
    Some(rec)
}

/// When a record was last written and how long it is, its steps included.
fn record_stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let of = |p: &Path| {
        let m = std::fs::metadata(p).ok()?;
        Some((m.modified().ok()?, m.len()))
    };
    let (at, len) = of(path)?;
    Some(match of(&steps_path(path)) {
        Some((later, more)) => (at.max(later), len + more),
        None => (at, len),
    })
}

/// Up to `max` records, newest first. Unreadable files are skipped.
#[cfg(test)]
pub fn list_records(dir: &Path, max: usize) -> Vec<RunRecord> {
    record_files(dir)
        .into_iter()
        .filter_map(|p| load_record(&p))
        .take(max)
        .collect()
}

/// Records already read, by file, with the file's (modified, length) when read.
type KeptRecords = std::sync::Mutex<HashMap<PathBuf, (SystemTime, u64, std::sync::Arc<RunRecord>)>>;

/// Records without their outputs, for estimates and the history's list (small, so kept).
static KEPT_HEADS: std::sync::LazyLock<KeptRecords> = std::sync::LazyLock::new(Default::default);

/// `list_records` through `kept`: a file not written since it was read is not read again.
/// Reading them all was each batch start under a budget (30 records) and each refresh of
/// the history window after a batch, on the window's thread.
fn kept_records(
    kept: &KeptRecords,
    dir: &Path,
    max: usize,
    strip: bool,
) -> Vec<std::sync::Arc<RunRecord>> {
    let files = record_files(dir);
    let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Vec::new();
    let mut listed: HashSet<PathBuf> = HashSet::new();
    for p in files {
        if out.len() >= max {
            break;
        }
        let Some(stamp) = record_stamp(&p) else {
            continue;
        };
        listed.insert(p.clone());
        if let Some((at, len, rec)) = kept.get(&p)
            && (*at, *len) == stamp
        {
            out.push(rec.clone());
            continue;
        }
        let Some(mut rec) = load_record(&p) else {
            kept.remove(&p);
            continue;
        };
        if strip {
            for n in &mut rec.nodes {
                n.output = String::new();
            }
        }
        let rec = std::sync::Arc::new(rec);
        kept.insert(p, (stamp.0, stamp.1, rec.clone()));
        out.push(rec);
    }
    // Files gone (pruned) or past `max` are let go.
    kept.retain(|p, _| listed.contains(p));
    out
}

/// The run, the words looked for and whether only failures are shown.
pub(crate) type HistoryRowsOf = (String, String, bool);

/// The runs that hold the words looked for in the history.
pub(crate) struct HistoryHits {
    /// In small letters.
    pub(crate) text: String,
    /// The list it is of: how many, and the newest.
    pub(crate) of: (usize, Option<String>),
    pub(crate) ids: HashSet<String>,
    pub(crate) since: Instant,
    /// The answers, read aside from their files one run after another: None for one without.
    pub(crate) rx: Option<std::sync::mpsc::Receiver<Option<String>>>,
    pub(crate) begun: bool,
}

/// Up to `max` records, newest first, each node's output left out, read again only when
/// written since.
pub fn list_record_heads(dir: &Path, max: usize) -> Vec<std::sync::Arc<RunRecord>> {
    kept_records(&KEPT_HEADS, dir, max, true)
}

/// Most the records may take on the disk together, as a document's versions: 30 runs of
/// 5,000 long answers were 3 GB.
pub const RECORDS_BYTES: u64 = 1 << 30;

/// Keeps the newest `keep` record files, within `RECORDS_BYTES` (the newest always).
pub fn prune(dir: &Path, keep: usize) {
    prune_to(dir, keep, RECORDS_BYTES);
}

fn prune_to(dir: &Path, keep: usize, bytes: u64) {
    let mut used = 0u64;
    for (i, file) in record_files(dir).into_iter().enumerate() {
        used = used.saturating_add(record_stamp(&file).map_or(0, |s| s.1));
        if i >= keep || (i > 0 && used > bytes) {
            let _ = std::fs::remove_file(steps_path(&file));
            let _ = std::fs::remove_file(file);
        }
    }
}

/// The newest record, when it is a run that never ended and still fits this canvas.
pub fn interrupted_run(dir: &Path, nodes: &[PromptNode]) -> Option<RunRecord> {
    let newest = record_files(dir).into_iter().next()?;
    load_record(&newest)
        .filter(|r| r.resumable() && r.matches(nodes) && !crate::instance::is_running_copy(r.pid))
}

/// Usage and cost of two tries together (a cost nobody priced stays out).
pub(crate) fn add_spend(
    a: Option<(crate::llm::Usage, Option<f64>)>,
    b: Option<(crate::llm::Usage, Option<f64>)>,
) -> Option<(crate::llm::Usage, Option<f64>)> {
    match (a, b) {
        (Some((mut u, c)), Some((v, d))) => {
            u.add(&v);
            let cost = match (c, d) {
                (Some(c), Some(d)) => Some(c + d),
                (c, d) => c.or(d),
            };
            Some((u, cost))
        }
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The walk up a diamond and a two-way link lists each node once and ends; a gate
    /// counts only when one is there.
    #[test]
    fn the_upstream_walk_lists_each_node_once() {
        let n = |id: usize, inputs: &[usize]| {
            let mut n = PromptNode::new(id, format!("n{id}"), "p".to_string(), true, [0.0, 0.0]);
            n.inputs = inputs.to_vec();
            n
        };
        // 1 → 2, 1 → 3, 2 → 4, 3 → 4, and 2 ↔ 3 both ways.
        let nodes = vec![n(1, &[]), n(2, &[1, 3]), n(3, &[1, 2]), n(4, &[2, 3])];
        let mut up = upstream(&nodes, 4);
        assert_eq!(up.pop(), Some(4));
        up.sort_unstable();
        assert_eq!(up, vec![1, 2, 3]);
        let all = [1, 2, 3, 4];
        assert!(!gate_above(&nodes, 4, &all), "no gate above");
        let mut gated = nodes.clone();
        gated[0].mode = crate::node::NodeMode::Approve;
        assert!(gate_above(&gated, 4, &all));
        assert!(
            !gate_above(&gated, 4, &[2, 3, 4]),
            "only gates in the batch count"
        );
    }

    fn var(name: &str, value: &str) -> RunVar {
        RunVar {
            name: name.to_string(),
            value: value.to_string(),
        }
    }

    #[test]
    fn variables_fill_once_and_unknown_ones_are_named() {
        let vars = [var("topic", "{{var.secret}}"), var("lang", "ko")];
        assert_eq!(
            fill_vars("주제: {{var.topic}} / {{ var.lang }}", &vars).as_deref(),
            Ok("주제: {{var.secret}} / {{ var.lang }}"),
            "a value is not read again, and the space keeps the second as text"
        );
        assert_eq!(fill_vars("{{var.lang}}!", &vars).as_deref(), Ok("ko!"));
        assert_eq!(fill_vars("{{var.없음}}", &vars), Err("없음".to_string()));
        assert_eq!(
            fill_vars("끝 {{var.lang", &vars).as_deref(),
            Ok("끝 {{var.lang")
        );
        assert!(valid_var_name("주제_1") && !valid_var_name("a b") && !valid_var_name(""));
    }

    #[test]
    fn retry_waits_grow_and_follow_the_server() {
        assert_eq!(retry_delay(1, Some(7), 0), Duration::from_secs(7));
        assert_eq!(
            retry_delay(1, Some(9999), 0),
            Duration::from_secs(RETRY_AFTER_MAX)
        );
        let mid = |a| retry_delay(a, None, 250);
        assert_eq!(mid(1), Duration::from_secs(2));
        assert_eq!(mid(2), Duration::from_secs(4));
        assert_eq!(mid(9), Duration::from_secs(60), "capped at a minute");
        assert_eq!(retry_delay(1, None, 0), Duration::from_millis(1500));
        assert_eq!(retry_delay(1, None, 500), Duration::from_millis(2500));
    }

    #[test]
    fn graph_walks_both_ways() {
        let mut a = PromptNode::new(1, "a".into(), "x".into(), true, [0.0, 0.0]);
        let mut b = PromptNode::new(2, "b".into(), "x".into(), true, [0.0, 0.0]);
        let mut c = PromptNode::new(3, "c".into(), "x".into(), true, [0.0, 0.0]);
        b.inputs = vec![1];
        c.inputs = vec![2];
        a.inputs = vec![];
        let nodes = vec![a, b, c];
        assert_eq!(downstream(&nodes, 2), vec![2, 3]);
        assert_eq!(upstream(&nodes, 2), vec![1, 2]);
        assert_eq!(upstream(&nodes, 3), vec![2, 1, 3]);
        let mut gated = nodes.clone();
        gated[1].mode = crate::node::NodeMode::Approve;
        assert!(gate_above(&gated, 3, &[1, 2, 3]));
        assert!(
            !gate_above(&gated, 3, &[1, 3]),
            "only gates in this run count"
        );
        assert!(
            !gate_above(&gated, 2, &[1, 2, 3]),
            "a gate is not above itself"
        );
    }

    /// A record not written since it was read is handed back as it was; one written again
    /// is read again; heads leave the outputs out; a pruned file is let go.
    #[test]
    fn kept_records_are_read_again_only_when_written() {
        let dir = std::env::temp_dir().join(format!("symphony-kept-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let write = |id: &str, out: &str| {
            let rec = RunRecord {
                id: id.to_string(),
                nodes: vec![RunNode {
                    id: 1,
                    title: "a".into(),
                    output: out.into(),
                    ..Default::default()
                }],
                ..Default::default()
            };
            write_file(
                &record_path(&dir, id),
                &serde_json::to_string(&rec).unwrap(),
            );
        };
        write("20260101-000000-aa", "첫 답");
        write("20260102-000000-aa", "둘째 답");
        let cache = KeptRecords::default();
        let list_records_kept = |dir: &Path, max| kept_records(&cache, dir, max, false);
        let first = list_records_kept(&dir, 10);
        assert_eq!(first.len(), 2);
        let again = list_records_kept(&dir, 10);
        let kept = |i: usize| {
            let (a, b) = (list_records_kept(&dir, 10), list_records_kept(&dir, 10));
            std::sync::Arc::ptr_eq(&a[i], &b[i])
        };
        assert!(kept(0), "not read again");
        assert_eq!(again[0].nodes[0].output, "둘째 답");
        // Written again (another length, so the stamp differs even on a coarse clock).
        write("20260102-000000-aa", "둘째 답, 고침");
        let after = list_records_kept(&dir, 10);
        assert_eq!(after[0].nodes[0].output, "둘째 답, 고침");
        assert!(kept(1), "the other kept");
        let heads = list_record_heads(&dir, 10);
        assert_eq!(heads.len(), 2);
        assert!(heads.iter().all(|r| r.nodes[0].output.is_empty()));
        assert_eq!(heads[0].nodes[0].title, "a");
        prune(&dir, 1);
        let left = list_records_kept(&dir, 10);
        assert_eq!(left.len(), 1);
        assert!(
            !cache
                .lock()
                .unwrap()
                .contains_key(&record_path(&dir, "20260101-000000-aa")),
            "a pruned file is let go"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Together they take no more than their share of the disk; the newest always stays.
    #[test]
    fn records_are_pruned_by_size_too() {
        let dir = std::env::temp_dir().join(format!("symphony-size-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for i in 0..4 {
            let path = record_path(&dir, &format!("2026010{i}-000000-aa"));
            write_file(&path, &"x".repeat(100));
            std::fs::write(steps_path(&path), "y".repeat(50)).unwrap();
        }
        prune_to(&dir, 10, 320);
        assert_eq!(record_files(&dir).len(), 2);
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            4,
            "steps left behind"
        );
        prune_to(&dir, 10, 10);
        assert_eq!(record_files(&dir).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A discount batch is handed in by parts the service takes.
    #[test]
    fn a_batch_is_split_by_size() {
        let slot = |id: usize, len: usize| BatchSlot {
            id,
            req: crate::llm::LlmRequest::new("x".repeat(len), Vec::new(), "m".into()),
            tx: std::sync::mpsc::channel().0,
            progress: std::sync::mpsc::channel().0,
            cancel: Default::default(),
        };
        let slots = vec![
            slot(1, 40),
            slot(2, 40),
            slot(3, 40),
            slot(4, 500),
            slot(5, 10),
        ];
        let parts: Vec<Vec<usize>> = batch_parts(slots, 100)
            .iter()
            .map(|p| p.iter().map(|s| s.id).collect())
            .collect();
        assert_eq!(parts, [vec![1, 2], vec![3], vec![4], vec![5]]);
        assert!(batch_parts(Vec::new(), 100).is_empty());
    }

    #[test]
    fn records_round_trip_and_prune_oldest() {
        let dir = std::env::temp_dir().join(format!("symphony-runs-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for i in 0..4 {
            let rec = RunRecord {
                id: format!("2026010{i}-000000-aa"),
                queue: vec![1],
                ..Default::default()
            };
            write_file(
                &record_path(&dir, &rec.id),
                &serde_json::to_string(&rec).unwrap(),
            );
        }
        prune(&dir, 2);
        let left = list_records(&dir, 10);
        assert_eq!(
            left.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            vec!["20260103-000000-aa", "20260102-000000-aa"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_record_fits_only_the_canvas_it_ran_on() {
        let node = PromptNode::new(1, "요약".into(), "x".into(), true, [0.0, 0.0]);
        let mut rec = RunRecord {
            queue: vec![1],
            nodes: vec![RunNode::of(&node, 0)],
            ..Default::default()
        };
        assert!(rec.matches(std::slice::from_ref(&node)) && rec.resumable());
        let mut renamed = node.clone();
        renamed.title = "다른 노드".into();
        assert!(!rec.matches(&[renamed]));
        rec.done = vec![1];
        assert!(!rec.resumable(), "nothing left to run");
    }

    /// A run another copy of the app is still making is not offered to resume (it ran
    /// every node again, paid twice); once that copy has ended it is.
    #[cfg(windows)]
    #[test]
    fn a_run_of_a_live_copy_is_not_offered() {
        let dir = crate::store::TestDir::new("symphony-resume-pid");
        let node = PromptNode::new(1, "요약".into(), "x".into(), true, [0.0, 0.0]);
        // Another copy of this program, kept waiting until killed.
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "runctl::tests::wait_as_another_copy",
                "--exact",
                "--ignored",
                "--test-threads=1",
            ])
            .env("SC_TEST_WAIT_AS_COPY", "1")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let rec = RunRecord {
            id: "20260101-000000-aa".into(),
            queue: vec![1],
            nodes: vec![RunNode::of(&node, 0)],
            pid: child.id(),
            ..Default::default()
        };
        write_file(
            &record_path(dir.path(), &rec.id),
            &serde_json::to_string(&rec).unwrap(),
        );
        let offered = interrupted_run(dir.path(), std::slice::from_ref(&node)).is_some();
        let _ = child.kill();
        let _ = child.wait();
        assert!(!offered, "a live copy's run was offered");
        assert!(
            interrupted_run(dir.path(), std::slice::from_ref(&node)).is_some(),
            "the ended copy's run was not offered"
        );
    }

    /// The other copy of `a_run_of_a_live_copy_is_not_offered`: waits for its input to close
    /// (at most 60 s). Does nothing when run on its own.
    #[test]
    #[ignore]
    fn wait_as_another_copy() {
        if std::env::var_os("SC_TEST_WAIT_AS_COPY").is_none() {
            return;
        }
        let started = std::time::Instant::now();
        let mut buf = String::new();
        while started.elapsed() < std::time::Duration::from_secs(60) {
            match std::io::stdin().read_line(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    }
    /// The walk back finds outside text through other steps, stops at an approval, and
    /// ignores a source that answered nothing.
    #[test]
    fn outside_text_is_traced_back() {
        use crate::node::NodeMode;
        let mk = |id: usize, mode: NodeMode, out: &str, inputs: &[usize]| {
            let mut n = PromptNode::new(id, format!("n{id}"), String::new(), true, [0.0, 0.0]);
            n.mode = mode;
            n.output = out.to_string();
            n.inputs = inputs.to_vec();
            n
        };
        let nodes = vec![
            mk(1, NodeMode::WebSearch, "결과", &[]),
            mk(2, NodeMode::Summarize, "요약", &[1]),
            mk(3, NodeMode::Http, "", &[2]),
            mk(4, NodeMode::Approve, "본 글", &[2]),
            mk(5, NodeMode::Http, "", &[4]),
            mk(6, NodeMode::WebCrawl, "", &[]),
            mk(7, NodeMode::Http, "", &[6]),
            mk(8, NodeMode::Normal, "내 글", &[]),
            mk(9, NodeMode::Python, "", &[8]),
        ];
        assert_eq!(outside_source(&nodes, 3), Some(1));
        assert_eq!(outside_source(&nodes, 5), None, "a person approved it");
        assert_eq!(outside_source(&nodes, 7), None, "nothing came in");
        assert_eq!(outside_source(&nodes, 9), None, "own text");
    }

    /// Nodes told the same Retry-After come back spread over up to a quarter more.
    #[test]
    fn retry_after_waits_are_spread() {
        let waits: Vec<Duration> = (0..20u64)
            .map(|seed| retry_delay(1, Some(20), seed.wrapping_mul(7919)))
            .collect();
        assert!(
            waits
                .iter()
                .all(|w| *w >= Duration::from_secs(20) && *w <= Duration::from_secs(25))
        );
        let distinct: std::collections::HashSet<_> = waits.iter().collect();
        assert!(distinct.len() > 10, "{waits:?}");
    }

    /// A node recorded again (a retry, a judge's round) replaces its entry: one entry a
    /// node, the newest, whatever order the nodes came in.
    #[test]
    fn a_record_keeps_one_entry_a_node() {
        let mut rec = RunRecord::default();
        let node = |id: usize, out: &str| {
            let mut n = PromptNode::new(id, format!("n{id}"), "p".to_string(), true, [0.0, 0.0]);
            n.output = out.to_string();
            RunNode::of(&n, 1)
        };
        for id in [3, 1, 2] {
            rec.put(node(id, "첫 답"));
        }
        rec.put(node(1, "둘째 답"));
        rec.put(node(3, "셋째 답"));
        // Changed behind the index's back (as a loaded record is): still one entry a node.
        rec.nodes.swap(0, 2);
        rec.put(node(2, "넷째 답"));
        rec.put(node(4, "새 노드"));
        let mut ids: Vec<usize> = rec.nodes.iter().map(|n| n.id).collect();
        ids.sort_unstable();
        assert_eq!(ids, vec![1, 2, 3, 4]);
        let out = |id| {
            rec.nodes
                .iter()
                .find(|n| n.id == id)
                .unwrap()
                .output
                .clone()
        };
        assert_eq!(
            (out(1), out(2), out(3)),
            (
                "둘째 답".to_string(),
                "넷째 답".to_string(),
                "셋째 답".to_string()
            )
        );
    }

    /// Worked out for all nodes at once, the gates above each node are what `gate_above`
    /// finds for it, loops and gates under gates included.
    #[test]
    fn gated_below_matches_gate_above() {
        let mut seed: u64 = 7;
        let mut next = move |m: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % m
        };
        for _ in 0..300 {
            let n = 2 + next(9) as usize;
            let nodes: Vec<PromptNode> = (1..=n)
                .map(|id| {
                    let mut node =
                        PromptNode::new(id, String::new(), "p".to_string(), true, [0.0; 2]);
                    if next(3) == 0 {
                        node.mode = crate::node::NodeMode::Approve;
                    }
                    for _ in 0..next(4) {
                        node.add_input(1 + next(n as u64 + 1) as usize);
                    }
                    node
                })
                .collect();
            let within: Vec<usize> = (1..=n).filter(|_| next(4) != 0).collect();
            let at: HashMap<usize, usize> =
                within.iter().enumerate().map(|(i, id)| (*id, i)).collect();
            let all = gated_below(&nodes, &at);
            for id in 1..=n {
                assert_eq!(
                    all.contains(&id),
                    gate_above(&nodes, id, &within),
                    "node {id}"
                );
            }
        }
    }

    /// Run records are named in UTC, so the newest is the newest across a time change or a
    /// move to another zone; files named the old way (local time) still sort by when they
    /// started.
    #[test]
    fn run_records_sort_by_their_utc_start() {
        let id = new_run_id();
        let stamp = chrono::Utc::now().format("%Y%m%dT%H").to_string();
        assert!(id.starts_with(&stamp) && id.contains('Z'), "{id}");
        let dir = std::env::temp_dir().join(format!("symphony-runs-utc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 15:00 local on the 12th is after 00:00 UTC on the 12th in every zone (+-14 h).
        let old_local = dir.join("run-20261212-150000-aa.json");
        let new_utc = dir.join("run-20261212T000000Z-bb.json");
        let newer_utc = dir.join("run-20261213T060000Z-cc.json");
        for p in [&old_local, &new_utc, &newer_utc] {
            std::fs::write(p, "{}").unwrap();
        }
        let files = record_files(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(files, vec![newer_utc, old_local, new_utc]);
    }
}
