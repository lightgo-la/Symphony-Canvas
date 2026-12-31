//! What a run has under way and has spent, counted for the canvas and the sub-canvases in it
//! together. Each counted for itself: four sub-canvases made sixteen calls under a limit of
//! four, each spent what was left of the run's limit once more, and a provider that had
//! answered "too many requests" to one of them was called by the others (12-24, C3).
//!
//! The canvas says what it has under way and what its ended nodes cost (`tell_calls`,
//! `tell_spent`), and claims a place for each call it starts. A sub-canvas has a `Seat`: a
//! `Place` there for each call, and the bill after it. Asking for room and taking it is one
//! step: asked first and taken after, two threads had the last place. A place goes with the
//! thread that has it and the seat with the sub-canvas's, whatever ends them.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::llm::Usage;
use crate::store::{AppConfig, Provider};

/// A call to an AI provider, or (None) other work that goes out: a page, a process, a
/// picture.
pub type Kind = Option<Provider>;

/// How often a place is asked for again.
const LOOK: Duration = Duration::from_millis(50);

/// The counts of one run at a time, shared by the threads that work for it.
#[derive(Clone, Default)]
pub struct Flow(Arc<Mutex<Tally>>);

#[derive(Default)]
struct Tally {
    /// The canvas's own calls under way.
    calls: Vec<Kind>,
    /// What its ended nodes cost.
    usd: f64,
    tokens: u64,
    /// Providers that answered "too many requests": no new call to one before this.
    rests: HashMap<Provider, Instant>,
    /// The same ones, given fewer calls at once for a while after.
    eased: HashMap<Provider, Eased>,
    /// The sub-canvases at work, by seat.
    parts: HashMap<u64, Part>,
    /// What those that ended had spent, by node, until the canvas has their bill: gone with
    /// the seat, it was nowhere for a moment and the others spent it again.
    ended: Vec<(usize, f64, u64)>,
    next: u64,
}

/// A provider that turned calls away gets half as many at once after its rest, and a little
/// more each moment. All of them again at once, most were turned away once more: with a limit
/// of 300 a minute two calls were refused for each one answered, and a node that met it four
/// times in a row had failed (12-31).
struct Eased {
    /// The part of the setting's calls it begins with after the last refusal.
    share: f64,
    /// The end of its rest: the share grows from then on.
    from: Instant,
    /// Since when it has answered nothing else, and how often.
    shut: Option<(Instant, u32)>,
}

/// From none of its calls at once to all of them.
const BACK_IN: Duration = Duration::from_secs(60);
/// The least part it is cut to.
const LEAST: f64 = 1.0 / 8.0;
/// So long and so often nothing but refusals: the calls that are left are not sent.
const SHUT_AFTER: Duration = Duration::from_secs(5 * 60);
const SHUT_FROM: u32 = 20;

impl Eased {
    fn share_at(&self, now: Instant) -> f64 {
        let grown = now.saturating_duration_since(self.from).as_secs_f64() / BACK_IN.as_secs_f64();
        (self.share + grown).min(1.0)
    }

    /// Of `most` calls at once, those it gets now.
    fn of(&self, most: usize, now: Instant) -> usize {
        ((most as f64 * self.share_at(now)).ceil() as usize).clamp(1, most.max(1))
    }

    /// It turned a call away at `now` and rests until `until`. `resting`: it did so already;
    /// the refusals of one burst are one.
    fn refused(&mut self, now: Instant, until: Instant, resting: bool) {
        if !resting {
            self.share = (self.share_at(now) / 2.0).max(LEAST);
        }
        self.from = self.from.max(until);
        let (_, n) = self.shut.get_or_insert((now, 0));
        *n += 1;
    }
}

/// One sub-canvas at work, the ones inside it included.
struct Part {
    /// The canvas's node it runs for.
    node: usize,
    calls: Vec<Kind>,
    /// Calls that are ready and have no room, by who waits (a canvas in it, a node before
    /// its next try): the run's canvas leaves the next place to them.
    waits: HashMap<u64, HashSet<Kind>>,
    /// Nothing in it goes out: it needs no place kept.
    quiet: bool,
    /// How long all it had left waited for a place, and until when that is counted.
    stalled: Duration,
    stalled_to: Option<Instant>,
    usd: f64,
    tokens: u64,
    /// Not part of the canvas's run (a node run by itself, or one of a run stopped before):
    /// what it spends is its own.
    alone: bool,
}

impl Part {
    /// The places it holds: its calls, those it waits to make, and at least one while
    /// anything in it goes out.
    fn held(&self) -> Vec<Kind> {
        let mut held = self.calls.clone();
        for kind in self.waits.values().flatten() {
            if !held.contains(kind) {
                held.push(*kind);
            }
        }
        if held.is_empty() && !self.quiet {
            held.push(None);
        }
        held
    }
}

impl Flow {
    fn tally(&self) -> MutexGuard<'_, Tally> {
        // A thread that went down while it counted leaves numbers, not a broken state.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A run starts: what was spent before it is not its own.
    pub fn new_run(&self) {
        let mut t = self.tally();
        (t.usd, t.tokens) = (0.0, 0);
        t.ended.clear();
        // Started anew by someone who knows: it is asked again.
        for e in t.eased.values_mut() {
            e.shut = None;
        }
        for part in t.parts.values_mut() {
            part.alone = true;
        }
    }

    /// The canvas's own calls under way, without its sub-canvases'.
    pub fn tell_calls(&self, calls: Vec<Kind>) {
        self.tally().calls = calls;
    }

    /// What the canvas's run has spent on the nodes that ended.
    pub fn tell_spent(&self, usd: f64, tokens: u64) {
        let mut t = self.tally();
        (t.usd, t.tokens) = (usd, tokens);
    }

    /// Whether a sub-canvas is at work.
    pub fn in_use(&self) -> bool {
        !self.tally().parts.is_empty()
    }

    /// The places node `node`'s sub-canvas holds.
    pub fn held_by(&self, node: usize) -> Vec<Kind> {
        let t = self.tally();
        let mut its = t.parts.values().filter(|p| p.node == node).peekable();
        if its.peek().is_none() {
            return vec![None];
        }
        its.flat_map(Part::held).collect()
    }

    /// The canvas starts `n` calls of `kind`. False: the sub-canvases at work have had the
    /// place since it counted (`held_by`). It asks about resting providers itself: a node's
    /// own next try goes to one.
    pub fn claim(&self, cfg: &AppConfig, kind: Kind, n: usize) -> bool {
        let mut t = self.tally();
        if t.parts.is_empty() {
            return true;
        }
        let held: Vec<Kind> = t.parts.values().flat_map(Part::held).collect();
        let all = t.calls.len() + held.len();
        let same = t.calls.iter().chain(&held).filter(|k| **k == kind).count();
        if all >= total_cap(cfg) || kind.is_some_and(|p| same >= t.cap_now(cfg, p)) {
            return false;
        }
        t.calls.extend(std::iter::repeat_n(kind, n));
        true
    }

    /// Whether node `node`'s sub-canvas ended and the canvas does not have its bill yet.
    pub fn unsettled(&self, node: usize) -> bool {
        self.tally().ended.iter().any(|(n, _, _)| *n == node)
    }

    /// The canvas has it: from now on it is in `spent`, what the canvas's run has spent.
    pub fn settle(&self, node: usize, spent: (f64, u64)) {
        let mut t = self.tally();
        t.ended.retain(|(n, _, _)| *n != node);
        (t.usd, t.tokens) = spent;
    }

    /// What the run's sub-canvases have spent that the canvas has no bill of yet.
    pub fn spent_inside(&self) -> (f64, u64) {
        self.tally().inside()
    }

    /// Provider `p` rests until `until` after a rate limit (the later end counts).
    pub fn rest(&self, p: Provider, until: Instant) {
        let mut t = self.tally();
        let (now, resting) = (Instant::now(), t.resting(p));
        let eased = t.eased.entry(p).or_insert(Eased {
            share: 1.0,
            from: now,
            shut: None,
        });
        eased.refused(now, until, resting);
        let at = t.rests.entry(p).or_insert(until);
        *at = (*at).max(until);
    }

    /// Provider `p` answered.
    pub fn heard(&self, p: Provider) {
        if let Some(e) = self.tally().eased.get_mut(&p) {
            e.shut = None;
        }
    }

    /// How long provider `p` has answered nothing but refusals, once that is long.
    pub fn shut_out(&self, p: Provider) -> Option<Duration> {
        let (since, n) = self.tally().eased.get(&p)?.shut?;
        let time = since.elapsed();
        (n >= SHUT_FROM && time >= SHUT_AFTER).then_some(time)
    }

    /// Calls provider `p` takes at once now: its limit (`provider_cap`), or less for a while
    /// after it turned some away.
    pub fn cap_now(&self, cfg: &AppConfig, p: Provider) -> usize {
        self.tally().cap_now(cfg, p)
    }

    pub fn resting(&self, p: Provider) -> bool {
        self.tally().resting(p)
    }

    /// How long the longest rest still lasts, if any does.
    pub fn rest_left(&self) -> Option<Duration> {
        let now = Instant::now();
        self.tally()
            .rests
            .values()
            .filter_map(|until| until.checked_duration_since(now))
            .filter(|left| !left.is_zero())
            .max()
    }

    /// A seat for the sub-canvas node `node` runs.
    pub fn seat(&self, node: usize, alone: bool) -> Arc<Seat> {
        let mut t = self.tally();
        let id = t.next;
        t.next += 1;
        t.parts.insert(
            id,
            Part {
                node,
                calls: Vec::new(),
                waits: HashMap::new(),
                quiet: false,
                stalled: Duration::ZERO,
                stalled_to: None,
                usd: 0.0,
                tokens: 0,
                alone,
            },
        );
        drop(t);
        Arc::new(Seat {
            flow: self.clone(),
            id,
        })
    }
}

impl Tally {
    fn cap_now(&self, cfg: &AppConfig, p: Provider) -> usize {
        let most = provider_cap(cfg, p);
        let eased = self.eased.get(&p);
        eased.map_or(most, |e| e.of(most, Instant::now()))
    }

    fn resting(&self, p: Provider) -> bool {
        self.rests
            .get(&p)
            .is_some_and(|until| *until > Instant::now())
    }

    fn inside(&self) -> (f64, u64) {
        let at_work = self.parts.values().filter(|p| !p.alone);
        at_work
            .map(|p| (p.usd, p.tokens))
            .chain(self.ended.iter().map(|(_, usd, tokens)| (*usd, *tokens)))
            .fold((0.0, 0), |all, one| (all.0 + one.0, all.1 + one.1))
    }
}

/// A sub-canvas's part of the counts, given up when its last holder goes.
pub struct Seat {
    flow: Flow,
    id: u64,
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut t = self.flow.tally();
        if let Some(part) = t.parts.remove(&self.id)
            && !part.alone
            && (part.usd > 0.0 || part.tokens > 0)
        {
            t.ended.push((part.node, part.usd, part.tokens));
        }
    }
}

impl Seat {
    fn with<T>(&self, f: impl FnOnce(&mut Part) -> T) -> Option<T> {
        self.flow.tally().parts.get_mut(&self.id).map(f)
    }

    /// Nothing in the canvas goes out.
    pub fn quiet(&self, quiet: bool) {
        self.with(|p| p.quiet = quiet);
    }

    /// A place for `n` calls of `kind`, if the limits of `cfg` leave one over everything
    /// under way. The sub-canvas's first call always has one (the canvas keeps it for the
    /// node), but no call goes past its provider's own limit or to a provider that rests.
    pub fn claim(self: &Arc<Self>, cfg: &AppConfig, kind: Kind, n: usize) -> Option<Place> {
        self.take(cfg, kind, n, false).then(|| Place {
            seat: Arc::clone(self),
            kind,
            n,
            held: true,
        })
    }

    /// `again`: a try after its own wait, which a rest does not hold back.
    fn take(&self, cfg: &AppConfig, kind: Kind, n: usize, again: bool) -> bool {
        if n == 0 {
            return true;
        }
        let mut t = self.flow.tally();
        let Some(me) = t.parts.get(&self.id) else {
            return true;
        };
        if let Some(p) = kind {
            let same = t
                .calls
                .iter()
                .chain(t.parts.values().flat_map(|p| &p.calls))
                .filter(|k| **k == kind)
                .count();
            if (t.resting(p) && !again) || same >= t.cap_now(cfg, p) {
                return false;
            }
        }
        // The others that have nothing under way keep a place too.
        let others: usize = t
            .parts
            .iter()
            .filter(|(id, _)| **id != self.id)
            .map(|(_, p)| p.calls.len().max(usize::from(!p.quiet)))
            .sum();
        let room = me.calls.is_empty() || t.calls.len() + others + me.calls.len() < total_cap(cfg);
        if room && let Some(me) = t.parts.get_mut(&self.id) {
            me.calls.extend(std::iter::repeat_n(kind, n));
        }
        room
    }

    /// `n` calls of `kind` ended.
    fn give(&self, kind: Kind, n: usize) {
        self.with(|p| {
            for _ in 0..n {
                if let Some(at) = p.calls.iter().position(|k| *k == kind) {
                    p.calls.swap_remove(at);
                }
            }
        });
    }

    /// A number to wait under (`wait_for`).
    pub fn key(&self) -> u64 {
        let mut t = self.flow.tally();
        t.next += 1;
        t.next
    }

    /// The calls that are ready under `key` and have no room.
    pub fn wait_for(&self, key: u64, kinds: HashSet<Kind>) {
        self.with(|p| {
            if kinds.is_empty() {
                p.waits.remove(&key);
            } else {
                p.waits.insert(key, kinds);
            }
        });
    }

    /// All it had left waited `time` for a place, until now. Several that wait at once wait
    /// the same time: five of them gave its nodes five times as much more.
    pub fn stall(&self, time: Duration) {
        let now = Instant::now();
        self.with(|p| {
            let since = p
                .stalled_to
                .map_or(time, |to| now.saturating_duration_since(to));
            p.stalled += time.min(since);
            p.stalled_to = Some(now);
        });
    }

    /// How long that was in all: no part of the time its nodes get.
    pub fn stalled(&self) -> Duration {
        self.with(|p| p.stalled).unwrap_or_default()
    }

    /// A call's bill.
    pub fn pay(&self, used: &Usage, cost: Option<f64>) {
        self.with(|p| {
            p.usd += cost.unwrap_or(0.0);
            p.tokens += crate::runctl::usage_tokens(used);
        });
    }

    /// Why no more paid work starts, once a limit of `cfg` is reached.
    pub fn over(&self, cfg: &AppConfig) -> Option<String> {
        let (usd, tokens) = {
            let t = self.flow.tally();
            let me = t.parts.get(&self.id)?;
            if me.alone {
                (me.usd, me.tokens)
            } else {
                let inside = t.inside();
                (t.usd + inside.0, t.tokens + inside.1)
            }
        };
        over_limit(cfg, usd, tokens)
    }

    pub fn rest(&self, p: Provider, until: Instant) {
        self.flow.rest(p, until);
    }

    pub fn heard(&self, p: Provider) {
        self.flow.heard(p);
    }
}

/// The place of a node's calls in a sub-canvas, given back when the node's thread ends.
pub struct Place {
    seat: Arc<Seat>,
    kind: Kind,
    n: usize,
    held: bool,
}

impl Drop for Place {
    fn drop(&mut self) {
        self.leave();
    }
}

impl Place {
    /// The node waits before its next try: another may call meanwhile.
    pub fn leave(&mut self) {
        if std::mem::take(&mut self.held) {
            self.seat.give(self.kind, self.n);
        }
    }

    /// Takes a place for the next try, `n` calls of `kind` (its own, or those of the
    /// provider it goes on with), as soon as there is one. False: `stop` came first.
    pub fn back(&mut self, cfg: &AppConfig, (kind, n): (Kind, usize), stop: &AtomicBool) -> bool {
        self.leave();
        let key = self.seat.key();
        let got = loop {
            if self.seat.take(cfg, kind, n, true) {
                break true;
            }
            if stop.load(Ordering::Relaxed) {
                break false;
            }
            self.seat.wait_for(key, [kind].into());
            std::thread::sleep(LOOK);
            self.seat.stall(LOOK);
        };
        self.seat.wait_for(key, HashSet::new());
        (self.kind, self.n, self.held) = (kind, n, got);
        got
    }
}

/// More calls at once than the app allows (0: no more), to measure what they do.
#[cfg(test)]
pub(crate) static MOST: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The most a setting may ask for.
fn most() -> u32 {
    #[cfg(test)]
    return MOST
        .load(Ordering::Relaxed)
        .max(crate::store::MAX_CONCURRENT);
    #[cfg(not(test))]
    crate::store::MAX_CONCURRENT
}

/// Everything at once at most.
pub fn total_cap(cfg: &AppConfig) -> usize {
    cfg.max_concurrent.clamp(1, most()) as usize
}

/// Calls one provider takes at once: the setting, and at most `LOCAL_CONCURRENT` on this PC
/// (one GPU answers one request after another anyway).
pub fn provider_cap(cfg: &AppConfig, p: Provider) -> usize {
    let per = cfg.provider_concurrent.clamp(1, most()) as usize;
    match p {
        Provider::Local => per.min(crate::run::LOCAL_CONCURRENT),
        // Its plans allow one request at once per key.
        Provider::Gnani => 1,
        _ => per,
    }
}

/// Why a run that has spent this much may not start more paid work, when a limit of `cfg`
/// is reached.
pub fn over_limit(cfg: &AppConfig, usd: f64, tokens: u64) -> Option<String> {
    if cfg.budget_usd > 0.0 && usd >= cfg.budget_usd {
        return Some(
            crate::i18n::t(
                cfg.lang,
                "[건너뜀] 이번 실행의 비용 상한(${cap})에 닿았습니다 (사용 ${spent}).",
            )
            .replace("{cap}", &format!("{:.2}", cfg.budget_usd))
            .replace("{spent}", &format!("{usd:.4}")),
        );
    }
    if cfg.budget_tokens > 0 && tokens >= cfg.budget_tokens {
        return Some(
            crate::i18n::t(
                cfg.lang,
                "[건너뜀] 이번 실행의 토큰 상한({cap})에 닿았습니다 (사용 {spent}).",
            )
            .replace("{cap}", &cfg.budget_tokens.to_string())
            .replace("{spent}", &tokens.to_string()),
        );
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(all: u32, each: u32) -> AppConfig {
        AppConfig {
            max_concurrent: all,
            provider_concurrent: each,
            ..AppConfig::default()
        }
    }

    const CLAUDE: Kind = Some(Provider::Claude);
    const GEMINI: Kind = Some(Provider::Gemini);

    /// Four sub-canvases and the canvas share one limit; each always gets one call.
    #[test]
    fn the_limit_is_over_everything_under_way() {
        let (flow, cfg) = (Flow::default(), cfg(4, 4));
        let seats: Vec<_> = (1..=4).map(|n| flow.seat(n, false)).collect();
        let mut places: Vec<Place> = seats
            .iter()
            .map(|s| s.claim(&cfg, CLAUDE, 1).expect("its first call"))
            .collect();
        for s in &seats {
            assert!(s.claim(&cfg, CLAUDE, 1).is_none(), "a fifth");
            assert!(s.claim(&cfg, None, 1).is_none(), "a fifth");
            assert!(s.claim(&cfg, None, 0).is_some(), "a step that stays here");
        }
        assert!(!flow.claim(&cfg, GEMINI, 1), "the canvas had a fifth");
        // One ended: its sub-canvas keeps the place while it is at work.
        places.pop();
        assert!(!flow.claim(&cfg, GEMINI, 1));
        drop((places, seats));
        assert!(!flow.in_use(), "a seat outlived its sub-canvas");
        // The canvas has two under way: two are left.
        let s = flow.seat(9, false);
        flow.tell_calls(vec![CLAUDE, None]);
        let two: Vec<_> = (0..2).map(|_| s.claim(&cfg, None, 1).unwrap()).collect();
        assert!(s.claim(&cfg, None, 1).is_none() && !flow.claim(&cfg, None, 1));
        drop(two);
        // What the canvas claims counts at once, before it tells of it.
        assert!(flow.claim(&cfg, None, 1));
        assert!(!flow.claim(&cfg, None, 1), "the sub-canvas keeps one");
        let _one = s.claim(&cfg, None, 1).unwrap();
        assert!(s.claim(&cfg, None, 1).is_none());
        flow.tell_calls(vec![]);
        assert!(s.claim(&cfg, None, 1).is_some());
    }

    /// A sub-canvas that has yet to ask keeps its place from one that is at work, unless
    /// nothing in it goes out.
    /// 12-31: after a refusal half the calls at once, then slowly more, whatever the burst.
    #[test]
    fn a_provider_that_turned_calls_away_gets_fewer_for_a_while() {
        let (flow, cfg) = (Flow::default(), cfg(32, 32));
        let p = Provider::Claude;
        assert_eq!(flow.cap_now(&cfg, p), 32);
        let now = Instant::now();
        for _ in 0..20 {
            flow.rest(p, now + Duration::from_millis(400));
        }
        assert_eq!(flow.cap_now(&cfg, p), 16, "one burst is one refusal");
        assert_eq!(flow.cap_now(&cfg, Provider::Gemini), 32);
        let s = flow.seat(1, false);
        let got: Vec<_> = (0..20).filter_map(|_| s.claim(&cfg, None, 1)).collect();
        assert_eq!(got.len(), 20, "work that asks no provider goes on");
        drop(got);

        let mut e = Eased {
            share: 1.0,
            from: now,
            shut: None,
        };
        let at = |s: u64| now + Duration::from_secs(s);
        e.refused(at(0), at(2), false);
        assert_eq!([2, 17, 32, 90].map(|s| e.of(32, at(s))), [16, 24, 32, 32]);
        e.refused(at(17), at(18), false);
        assert_eq!(e.of(32, at(18)), 12);
        for s in 0..9 {
            e.refused(at(20 + s), at(20 + s), false);
        }
        assert_eq!(e.of(32, at(28)), 4, "never none");
        assert_eq!(e.of(4, at(28)), 1);
        assert_eq!(e.of(1, at(28)), 1);
    }

    /// 12-31: minutes of nothing but refusals are told; an answer or a new run ends that.
    #[test]
    fn a_provider_that_only_refuses_is_told() {
        let flow = Flow::default();
        let p = Provider::Claude;
        let refuse = |times: u32| (0..times).for_each(|_| flow.rest(p, Instant::now()));
        let age = || {
            let long_ago = Instant::now().checked_sub(SHUT_AFTER).unwrap();
            if let Some((since, _)) = &mut flow.tally().eased.get_mut(&p).unwrap().shut {
                *since = long_ago;
            }
        };
        refuse(SHUT_FROM);
        assert_eq!(flow.shut_out(p), None, "not long yet");
        age();
        assert!(flow.shut_out(p).is_some_and(|t| t >= SHUT_AFTER));
        assert_eq!(flow.shut_out(Provider::Gemini), None);
        flow.heard(p);
        assert_eq!(flow.shut_out(p), None);
        refuse(SHUT_FROM - 1);
        age();
        assert_eq!(flow.shut_out(p), None, "not often yet");
        refuse(1);
        assert!(flow.shut_out(p).is_some());
        flow.new_run();
        assert_eq!(flow.shut_out(p), None);
    }

    #[test]
    fn a_place_is_kept_for_the_one_that_has_yet_to_ask() {
        let (flow, cfg) = (Flow::default(), cfg(2, 2));
        let (a, b) = (flow.seat(1, false), flow.seat(2, false));
        let _first = a.claim(&cfg, CLAUDE, 1).unwrap();
        assert!(a.claim(&cfg, CLAUDE, 1).is_none(), "the other one's");
        b.quiet(true);
        assert!(a.claim(&cfg, CLAUDE, 1).is_some());
        b.quiet(false);
        let _its_own = b.claim(&cfg, CLAUDE, 1).unwrap();
    }

    /// Asked for by many at once, the last place goes to one.
    #[test]
    fn two_threads_do_not_get_one_place() {
        let (flow, cfg) = (Flow::default(), cfg(8, 1));
        for round in 0..200 {
            let seats: Vec<_> = (1..=4).map(|n| flow.seat(n, false)).collect();
            let gate = std::sync::Barrier::new(seats.len());
            let got: Vec<Option<Place>> = std::thread::scope(|s| {
                let asked: Vec<_> = seats
                    .iter()
                    .map(|seat| {
                        s.spawn(|| {
                            gate.wait();
                            seat.claim(&cfg, CLAUDE, 1)
                        })
                    })
                    .collect();
                asked.into_iter().map(|t| t.join().unwrap()).collect()
            });
            assert_eq!(got.iter().flatten().count(), 1, "round {round}");
        }
    }

    /// A provider's own limit holds for the first call too, and so does its rest, but not
    /// for a try whose own wait is over.
    #[test]
    fn a_providers_limit_has_no_exception() {
        let (flow, cfg) = (Flow::default(), cfg(8, 2));
        let s = flow.seat(1, false);
        flow.tell_calls(vec![CLAUDE, CLAUDE]);
        assert!(s.claim(&cfg, CLAUDE, 1).is_none());
        assert!(!flow.claim(&cfg, CLAUDE, 1));
        let mut place = s.claim(&cfg, GEMINI, 1).unwrap();
        flow.rest(Provider::Gemini, Instant::now() + Duration::from_secs(30));
        assert!(s.claim(&cfg, GEMINI, 1).is_none() && flow.resting(Provider::Gemini));
        assert!(flow.rest_left().is_some());
        let stop = AtomicBool::new(false);
        assert!(place.back(&cfg, (GEMINI, 1), &stop));
        // A shorter rest does not cut a longer one short.
        flow.rest(Provider::Gemini, Instant::now());
        assert!(flow.resting(Provider::Gemini));
    }

    /// A node before its next try leaves its place to others, and has one of the provider
    /// it goes on with; one that is stopped while it waits holds none.
    #[test]
    fn a_waiting_node_leaves_its_place() {
        let (flow, cfg) = (Flow::default(), cfg(8, 1));
        let (a, b) = (flow.seat(1, false), flow.seat(2, false));
        let mut mine = a.claim(&cfg, CLAUDE, 1).unwrap();
        assert!(b.claim(&cfg, CLAUDE, 1).is_none());
        mine.leave();
        let theirs = b.claim(&cfg, CLAUDE, 1).unwrap();
        let stop = AtomicBool::new(true);
        assert!(!mine.back(&cfg, (CLAUDE, 1), &stop));
        assert_eq!(
            flow.held_by(1),
            [None],
            "it holds nothing and waits for nothing"
        );
        stop.store(false, Ordering::Relaxed);
        assert!(mine.back(&cfg, (GEMINI, 1), &stop));
        assert_eq!(flow.held_by(1), [GEMINI]);
        std::thread::scope(|s| {
            let back = s.spawn(|| mine.back(&cfg, (CLAUDE, 1), &stop));
            while flow.held_by(1) != [CLAUDE] {
                std::thread::yield_now();
            }
            assert!(!back.is_finished(), "past the provider's limit");
            drop(theirs);
            assert!(back.join().unwrap());
        });
        assert_eq!(flow.held_by(1), [CLAUDE]);
        assert!(a.stalled() >= LOOK, "{:?}", a.stalled());
        drop(mine);
        assert_eq!(flow.held_by(1), [None]);
    }

    /// The time several nodes wait at once is counted once.
    #[test]
    fn waits_side_by_side_are_one_wait() {
        let flow = Flow::default();
        let s = flow.seat(1, false);
        let wait = Duration::from_secs(10);
        let began = Instant::now();
        for _ in 0..5 {
            s.stall(wait);
        }
        let all = s.stalled();
        assert!(all >= wait && all <= wait + began.elapsed(), "{all:?}");
        // One after the other each counts.
        let t = flow.seat(2, false);
        for _ in 0..3 {
            std::thread::sleep(LOOK);
            t.stall(LOOK);
        }
        assert_eq!(t.stalled(), LOOK * 3);
    }

    /// What a node's sub-canvas holds: its calls, the ones it waits for, one place at least,
    /// and none when nothing in it goes out.
    #[test]
    fn a_sub_canvas_holds_what_it_uses() {
        let (flow, cfg) = (Flow::default(), cfg(4, 4));
        let s = flow.seat(7, false);
        assert_eq!(flow.held_by(7), [None]);
        let place = s.claim(&cfg, CLAUDE, 2);
        let (outer, inner) = (s.key(), s.key());
        s.wait_for(inner, [CLAUDE, GEMINI].into());
        // The canvas around the one that waits has nothing to wait for.
        s.wait_for(outer, HashSet::new());
        assert_eq!(flow.held_by(7), [CLAUDE, CLAUDE, GEMINI]);
        s.wait_for(inner, HashSet::new());
        s.quiet(true);
        assert_eq!(
            flow.held_by(7),
            [CLAUDE, CLAUDE],
            "a call it makes all the same"
        );
        drop(place);
        assert!(flow.held_by(7).is_empty());
        assert_eq!(flow.held_by(8), [None], "not at work yet");
    }

    /// The run's limit is over what the canvas and every sub-canvas spent; one run by
    /// itself, or left from a run before, counts for itself.
    #[test]
    fn the_budget_is_shared() {
        let flow = Flow::default();
        let mut cfg = cfg(4, 4);
        cfg.budget_usd = 1.0;
        let used = Usage {
            output: 10,
            calls: 1,
            ..Usage::default()
        };
        let (a, b, lone) = (flow.seat(1, false), flow.seat(2, false), flow.seat(3, true));
        a.pay(&used, Some(0.4));
        lone.pay(&used, Some(0.9));
        flow.tell_spent(0.3, 5);
        assert_eq!(b.over(&cfg), None);
        assert_eq!(flow.spent_inside(), (0.4, 10));
        b.pay(&used, Some(0.4));
        assert!(a.over(&cfg).is_some() && b.over(&cfg).is_some());
        assert_eq!(lone.over(&cfg), None, "0.9 of its own");
        // One that ended has spent it all the same, once the canvas has its bill too.
        drop((a, lone));
        assert!(flow.unsettled(1) && !flow.unsettled(3));
        assert!(b.over(&cfg).is_some(), "gone with its seat");
        flow.settle(1, (0.7, 15));
        assert_eq!(flow.spent_inside(), (0.4, 10));
        assert!(b.over(&cfg).is_some() && !flow.unsettled(1));
        let a = flow.seat(1, false);
        flow.new_run();
        assert_eq!(flow.spent_inside(), (0.0, 0), "the run before");
        assert_eq!(a.over(&cfg), None);
        cfg.budget_usd = 0.0;
        cfg.budget_tokens = 10;
        assert!(b.over(&cfg).is_some_and(|w| w.contains("10")), "its own 10");
    }
}
