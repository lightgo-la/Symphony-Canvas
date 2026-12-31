//! What the live results' AI stands on, apart from the model calls: caches of searches and
//! pages, the source policy (blocked domains, two pages a domain, publication dates), the
//! canvas memory as a source, the claims of a fact check, what changed since the last run,
//! and the rule checks of an error diagnosis (facts the app knows without a model).

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::i18n::{Lang, t};
use crate::liveai::{Origin, Source};
use crate::node::{FailMark, NodeMode, PromptNode};
use crate::web::SearchHit;

/// How long a search answer or a page is reused.
pub(crate) const CACHE_TTL: Duration = Duration::from_secs(6 * 3600);
/// Entries kept per cache (the oldest go first).
const CACHE_MAX: usize = 300;
/// Pages kept from one domain among the sources.
pub(crate) const PER_DOMAIN: usize = 2;
/// Claims a fact check of a text of usual length checks.
pub(crate) const MAX_CLAIMS: usize = 8;

/// Values kept for a while by key; only successes are kept.
pub(crate) struct TtlCache<V: Clone> {
    ttl: Duration,
    items: HashMap<String, (Instant, V)>,
}

impl<V: Clone> TtlCache<V> {
    pub(crate) fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            items: HashMap::new(),
        }
    }

    pub(crate) fn get(&self, key: &str) -> Option<V> {
        self.items
            .get(key)
            .filter(|(at, _)| at.elapsed() < self.ttl)
            .map(|(_, v)| v.clone())
    }

    pub(crate) fn put(&mut self, key: String, value: V) {
        self.items.retain(|_, (at, _)| at.elapsed() < self.ttl);
        if self.items.len() >= CACHE_MAX
            && let Some(oldest) = self
                .items
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(k, _)| k.clone())
        {
            self.items.remove(&oldest);
        }
        self.items.insert(key, (Instant::now(), value));
    }
}

/// `get` from `cache`, else `make` (kept when it succeeds). The lock is not held while
/// `make` runs, so pages read in parallel do not wait for each other.
pub(crate) fn cached<V: Clone>(
    cache: &Mutex<TtlCache<V>>,
    key: &str,
    make: impl FnOnce() -> Result<V, String>,
) -> Result<V, String> {
    cached_if(cache, key, make, |_| true)
}

/// `cached`, keeping only what `keep` says is worth keeping (a search that found nothing
/// is asked again next time rather than kept for hours).
pub(crate) fn cached_if<V: Clone>(
    cache: &Mutex<TtlCache<V>>,
    key: &str,
    make: impl FnOnce() -> Result<V, String>,
    keep: impl FnOnce(&V) -> bool,
) -> Result<V, String> {
    if let Some(v) = cache.lock().ok().and_then(|c| c.get(key)) {
        return Ok(v);
    }
    let v = make()?;
    if keep(&v)
        && let Ok(mut c) = cache.lock()
    {
        c.put(key.to_string(), v.clone());
    }
    Ok(v)
}

/// Searches (by search API and query) and pages (by address) of this run of the app.
#[cfg_attr(test, allow(dead_code))]
pub(crate) static SEARCHES: LazyLock<Mutex<TtlCache<Vec<SearchHit>>>> =
    LazyLock::new(|| Mutex::new(TtlCache::new(CACHE_TTL)));
#[cfg_attr(test, allow(dead_code))]
pub(crate) static PAGES: LazyLock<Mutex<TtlCache<crate::liveai::LandedPage>>> =
    LazyLock::new(|| Mutex::new(TtlCache::new(CACHE_TTL)));

/// The host of `url`, lowercase, without `www.`.
pub(crate) fn domain(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host).to_ascii_lowercase();
    host.strip_prefix("www.").unwrap_or(&host).to_string()
}

/// Domains written in the settings: separated by commas, spaces or lines; `*.` and `www.`
/// are dropped, and of an address copied from a browser (`https://ads.net/a`) the domain is
/// taken: whole, it was no page's domain and blocked nothing.
pub(crate) fn parse_domains(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for d in text.split([',', ' ', '\n', '\r', '\t', ';']) {
        let d = domain(d.trim());
        let d = d.strip_prefix("*.").unwrap_or(&d);
        let d = d.strip_prefix("www.").unwrap_or(d).trim_matches('.');
        if !d.is_empty() && !out.iter().any(|o| o == d) {
            out.push(d.to_string());
        }
    }
    out
}

/// Whether `url` is on a blocked domain or one of its subdomains.
pub(crate) fn blocked(url: &str, block: &[String]) -> bool {
    let host = domain(url);
    block
        .iter()
        .any(|b| host == *b || host.ends_with(&format!(".{b}")))
}

/// The hits off blocked domains, at most `PER_DOMAIN` a domain, in their order.
pub(crate) fn sift(hits: Vec<SearchHit>, block: &[String]) -> Vec<SearchHit> {
    let mut per: HashMap<String, usize> = HashMap::new();
    hits.into_iter()
        .filter(|h| !blocked(&h.url, block))
        .filter(|h| {
            let n = per.entry(domain(&h.url)).or_default();
            *n += 1;
            *n <= PER_DOMAIN
        })
        .collect()
}

/// A source dated more than two years before `today` (both `YYYY-MM-DD`).
pub(crate) fn is_old(date: &str, today: &str) -> bool {
    let year = |d: &str| d.get(..4).and_then(|y| y.parse::<i32>().ok());
    match (year(date), year(today)) {
        (Some(y), Some(now)) => now - y > 2 || (now - y == 2 && date.get(4..) < today.get(4..)),
        _ => false,
    }
}

/// Character pairs inside words, lowercase: matches Korean without a morphology step
/// (the particles of "카페의" and "카페를" still share "카페").
pub(crate) fn grams(text: &str) -> HashSet<(char, char)> {
    let mut out = HashSet::new();
    for word in text.split(|c: char| !c.is_alphanumeric()) {
        let chars: Vec<char> = word.chars().flat_map(char::to_lowercase).collect();
        for pair in chars.windows(2) {
            out.insert((pair[0], pair[1]));
        }
    }
    out
}

/// Character pairs shared by most texts of a language, which say nothing of a topic.
const STOP_GRAMS: [(char, char); 44] = [
    ('t', 'h'),
    ('h', 'e'),
    ('i', 'n'),
    ('e', 'r'),
    ('a', 'n'),
    ('r', 'e'),
    ('o', 'n'),
    ('a', 't'),
    ('e', 'n'),
    ('n', 'd'),
    ('t', 'i'),
    ('e', 's'),
    ('o', 'r'),
    ('t', 'e'),
    ('o', 'f'),
    ('e', 'd'),
    ('i', 's'),
    ('i', 't'),
    ('a', 'l'),
    ('a', 'r'),
    ('s', 't'),
    ('t', 'o'),
    ('n', 't'),
    ('n', 'g'),
    ('s', 'e'),
    ('h', 'a'),
    ('a', 's'),
    ('o', 'u'),
    ('i', 'o'),
    ('l', 'e'),
    ('v', 'e'),
    ('m', 'e'),
    ('d', 'e'),
    ('h', 'i'),
    ('e', 'a'),
    ('니', '다'),
    ('습', '니'),
    ('합', '니'),
    ('입', '니'),
    ('있', '습'),
    ('하', '는'),
    ('에', '서'),
    ('으', '로'),
    ('하', '고'),
];
/// Topic pairs a memory item shares with the request at least.
const MIN_SHARED: usize = 2;

/// The memory items that can stand for a source on `result` (the text of `subject`): not
/// one the node being checked wrote itself, nor one that holds that text nearly word for
/// word. Either "confirmed" a result by itself in a fact check.
pub(crate) fn independent_memory(
    items: &[crate::memory::MemoryItem],
    subject: &str,
    result: &str,
) -> Vec<crate::memory::MemoryItem> {
    let subject = subject.trim();
    let result_grams = grams(result);
    items
        .iter()
        .filter(|item| {
            let by = item.by.trim();
            // The subject is the node's title, or it with what part was asked about.
            let own = !by.is_empty()
                && subject
                    .strip_prefix(by)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '(']));
            let g: HashSet<(char, char)> = grams(&item.text)
                .into_iter()
                .filter(|g| !STOP_GRAMS.contains(g))
                .collect();
            let copy = g.len() >= 4 && g.intersection(&result_grams).count() * 10 >= g.len() * 8;
            !own && !copy
        })
        .cloned()
        .collect()
}

/// The canvas memory items that share the most with `terms` (at most `k`), as sources.
/// Items holding outside text say so in their title.
pub(crate) fn memory_sources(
    items: &[crate::memory::MemoryItem],
    terms: &HashSet<(char, char)>,
    k: usize,
    lang: Lang,
) -> Vec<Source> {
    // Pairs every text has ("th", "he", "니다") do not make an item relevant: any share
    // of them put "weather sunny" under "what is the price" as a source.
    let wanted: HashSet<(char, char)> = terms
        .iter()
        .copied()
        .filter(|g| !STOP_GRAMS.contains(g))
        .collect();
    let mut scored: Vec<(f32, &crate::memory::MemoryItem)> = items
        .iter()
        .filter_map(|i| {
            let g: HashSet<(char, char)> = grams(&format!("{} {}", i.key, i.text))
                .into_iter()
                .filter(|g| !STOP_GRAMS.contains(g))
                .collect();
            let shared = g.intersection(&wanted).count();
            (shared >= MIN_SHARED).then(|| (shared as f32 / ((g.len() + 1) as f32).sqrt(), i))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    // Near the best only: a weak match beside a strong one is noise in the sources.
    let floor = scored.first().map_or(0.0, |b| b.0 * 0.3);
    scored
        .into_iter()
        .filter(|(s, _)| *s >= floor)
        .take(k)
        .map(|(_, i)| Source {
            title: if i.outside {
                t(lang, "기억: {key} (외부 글 포함)").replace("{key}", &i.key)
            } else {
                t(lang, "기억: {key}").replace("{key}", &i.key)
            },
            url: String::new(),
            excerpt: i.text.chars().take(1_500).collect(),
            origin: Origin::Memory,
            date: None,
            outside: i.outside,
        })
        .collect()
}

/// Whether `text` (what a live request asks about) holds a result, or a previous result,
/// of a node that brought in outside text: a web, HTTP, agent or sub-canvas node, or one
/// marked as carrying outside text. A part of it (a selection), the whole of it, or its
/// lines (all results, the changes) count. Lines this short say nothing about where they
/// came from.
pub(crate) fn holds_outside_text(text: &str, nodes: &[PromptNode]) -> bool {
    let wanted = text.trim();
    if wanted.is_empty() {
        return false;
    }
    let lines: HashSet<&str> = text
        .lines()
        .map(|l| {
            // A changed line as `changes_text` tells it, without its mark.
            let l = l.trim();
            ["- (removed) ", "+ (added) ", "- ", "+ "]
                .iter()
                .find_map(|mark| l.strip_prefix(mark))
                .unwrap_or(l)
                .trim()
        })
        .filter(|l| l.chars().count() >= 4)
        .collect();
    nodes
        .iter()
        .filter(|n| n.brings_outside_text() || n.outside_output)
        .any(|n| {
            [n.output.as_str(), n.prev_output.as_deref().unwrap_or("")]
                .iter()
                .filter(|out| !out.trim().is_empty())
                .any(|out| {
                    out.contains(wanted) || out.lines().map(str::trim).any(|l| lines.contains(l))
                })
        })
}

/// The claims a fact check looks up: (claim, search query), at most `MAX_CLAIMS`.
pub(crate) fn parse_claims(answer: &str) -> Vec<(String, String)> {
    let Some(v) = crate::exec::json_value(answer) else {
        return Vec::new();
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for c in v["claims"].as_array().into_iter().flatten() {
        let claim: String = c["claim"]
            .as_str()
            .unwrap_or("")
            .trim()
            .chars()
            .take(300)
            .collect();
        let query: String = c["query"]
            .as_str()
            .unwrap_or("")
            .trim()
            .chars()
            .take(120)
            .collect();
        if claim.is_empty()
            || out
                .iter()
                .any(|(o, _)| crate::factcheck::same_claim(o, &claim))
        {
            continue;
        }
        let query = if query.is_empty() {
            claim.chars().take(100).collect()
        } else {
            query
        };
        out.push((claim, query));
        if out.len() == MAX_CLAIMS {
            break;
        }
    }
    out
}

/// The lines that went (`- `) and came (`+ `), in order, at most `max` lines between them
/// and a last line saying how many more there were. The two kinds share `max`: taken in
/// turn, a result changed throughout sent only the lines that went, and the model read
/// the new text as deleted.
pub(crate) fn line_diff(before: &str, now: &str, max: usize) -> Vec<String> {
    let old: Vec<&str> = before
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect();
    let new: Vec<&str> = now
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect();
    // Counted, not as sets: a line written three times that is now there once went
    // twice (as sets, nothing changed). A line that only moved is not a change.
    let unmatched = |these: &[&str], against: &[&str]| -> Vec<String> {
        let mut left: HashMap<String, usize> = HashMap::new();
        for l in against {
            *left.entry((*l).to_string()).or_default() += 1;
        }
        these
            .iter()
            .filter(|l| match left.get_mut(**l) {
                Some(n) if *n > 0 => {
                    *n -= 1;
                    false
                }
                _ => true,
            })
            .map(|l| (*l).to_string())
            .collect()
    };
    let gone = unmatched(&old, &new);
    let came = unmatched(&new, &old);
    // Half each; what one side leaves unused goes to the other.
    let half = max / 2;
    let take_came = came.len().min(max - gone.len().min(half));
    let take_gone = gone.len().min(max - take_came);
    let mut out: Vec<String> = gone[..take_gone]
        .iter()
        .map(|l| format!("- {l}"))
        .chain(came[..take_came].iter().map(|l| format!("+ {l}")))
        .collect();
    let more = gone.len() - take_gone + came.len() - take_came;
    if more > 0 {
        out.push(format!(
            "… ({more} more changed lines: {} went, {} came)",
            gone.len() - take_gone,
            came.len() - take_came
        ));
    }
    out
}

/// Lines of a new card's result shown as what came.
const NEW_CARD_LINES: usize = 20;

/// What changed in each node's result since its previous run (`only`: one node), as the
/// model reads it. None when nothing changed or no node has a previous result.
///
/// All results with a last batch known: only the cards that batch ran (or that finished
/// on their own after it), so a card run alone days ago does not show its old change as
/// this run's; a card new since the batch before with its first result; and the cards
/// removed since then by name.
pub(crate) fn changes_text(
    nodes: &[PromptNode],
    only: Option<usize>,
    last: Option<&crate::runctl::LastBatch>,
) -> Option<String> {
    let last = last.filter(|_| only.is_none());
    // Said in words: a line that went, "- Not for pregnant women", reads as a bullet of the
    // text, and nine of twelve answers told it as added.
    let told = |lines: Vec<String>| {
        let line = |l: &String| match (l.strip_prefix("- "), l.strip_prefix("+ ")) {
            (Some(l), _) => format!("- (removed) {l}"),
            (_, Some(l)) => format!("+ (added) {l}"),
            _ => l.clone(),
        };
        lines.iter().map(line).collect::<Vec<_>>().join("\n")
    };
    let in_run = |n: &PromptNode| {
        last.is_none_or(|b| b.ids.contains(&n.id) || n.last_done.is_some_and(|d| d > b.ended))
    };
    let mut parts: Vec<String> = nodes
        .iter()
        .filter(|n| only.is_none_or(|id| n.id == id) && in_run(n))
        .filter_map(|n| {
            if let Some(before) = previous(n) {
                let lines = line_diff(before, &n.output, 60);
                return (!lines.is_empty()).then(|| format!("## {}\n{}", n.title, told(lines)));
            }
            // A card the batch before did not have, with its first result.
            let b = last?;
            let first = n.prev_output.as_deref().is_none_or(|p| p.trim().is_empty());
            let new = !b.earlier.is_empty() && !b.earlier.iter().any(|(id, _)| *id == n.id);
            if !(first && new) || n.output.trim().is_empty() {
                return None;
            }
            let lines: Vec<String> = line_diff("", &n.output, NEW_CARD_LINES);
            Some(format!("## {} (new card)\n{}", n.title, told(lines)))
        })
        .collect();
    if let Some(b) = last
        && !parts.is_empty()
    {
        // Which runs are compared: each card's result before its last run, in the run
        // that ended then.
        let ended = chrono::DateTime::from_timestamp(b.ended as i64, 0)
            .map(|t| {
                t.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        parts.insert(
            0,
            format!("(Each card's result before and after the run that ended {ended}.)"),
        );
    }
    if let Some(b) = last {
        let gone: Vec<&str> = b
            .earlier
            .iter()
            .filter(|(id, _)| !nodes.iter().any(|n| n.id == *id))
            .map(|(_, title)| title.as_str())
            .collect();
        if !gone.is_empty() {
            parts.push(format!(
                "## (cards removed since the previous run)\n{}",
                gone.iter()
                    .map(|t| format!("- {t}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            ));
        }
    }
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

/// Whether a node has a previous result that differs (the menu offers "what changed").
#[cfg(test)]
pub(crate) fn has_changes(nodes: &[PromptNode], only: Option<usize>) -> bool {
    changes_text(nodes, only, None).is_some()
}

/// A cheap `has_changes` for one node, asked every frame: a previous result that is not
/// the same text.
pub(crate) fn may_have_changes(node: &PromptNode) -> bool {
    let Some(prev) = node.prev_output.as_deref() else {
        return false;
    };
    if prev.len() != node.output.len() || prev.len() < SAME_CHECK_KEPT {
        return previous(node).is_some();
    }
    // Two long results of one length (a run that gave the same text again): comparing
    // them whole every frame was a full read of both per node. The answer is kept per
    // pair of texts, known by where each lives, its length and a sample of its bytes.
    let key = (text_key(prev), text_key(&node.output));
    SAME_CHECKS.with(|kept| {
        let mut kept = kept.borrow_mut();
        if let Some((k, differs)) = kept.get(&node.id)
            && *k == key
        {
            return *differs;
        }
        let differs = previous(node).is_some();
        if kept.len() > 4096 {
            kept.clear();
        }
        kept.insert(node.id, (key, differs));
        differs
    })
}

/// Texts shorter than this are compared every time (cheaper than keeping the answer).
const SAME_CHECK_KEPT: usize = 16 * 1024;

pub(crate) type TextKey = (usize, usize, u64);
/// Per node: the two texts last compared and whether they differ.
type SameChecks = std::collections::HashMap<usize, ((TextKey, TextKey), bool)>;

thread_local! {
    /// Per node: the two texts last compared and whether they differ.
    static SAME_CHECKS: std::cell::RefCell<SameChecks> =
        std::cell::RefCell::default();
}

/// A text known by where it lives, its length and a hash of 64 bytes spread over it
/// (head, tail and evenly between): a new text at a freed one's place with its length
/// still differs in the sample unless it is nearly the same text.
pub(crate) fn text_key(text: &str) -> TextKey {
    use std::hash::{Hash, Hasher};
    let b = text.as_bytes();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let n = b.len();
    b[..n.min(16)].hash(&mut h);
    b[n.saturating_sub(16)..].hash(&mut h);
    for i in 0..32 {
        b.get(n / 33 * (i + 1)).hash(&mut h);
    }
    (b.as_ptr() as usize, n, h.finish())
}

/// A node's previous result, when it has one that differs from the result now.
fn previous(node: &PromptNode) -> Option<&str> {
    node.prev_output
        .as_deref()
        .filter(|p| !p.trim().is_empty() && *p != node.output)
}

/// The marks a failed result starts with, in every UI language (`node::fail_mark`; a result
/// keeps the language it was written in).
const ERROR_MARKS: &[FailMark] = &[FailMark::Error];
const SKIP_MARKS: &[FailMark] = &[FailMark::Skipped];

fn starts_with_any(text: &str, marks: &[FailMark]) -> bool {
    crate::node::fail_mark(text.trim_start()).is_some_and(|m| marks.contains(&m))
}

/// Whether a result is an error or a skip notice (the menu offers a diagnosis).
pub(crate) fn is_error_output(text: &str) -> bool {
    starts_with_any(text, ERROR_MARKS) || starts_with_any(text, SKIP_MARKS)
}

/// Marks of a result a person stopped: rejected at an approval, or cancelled.
const STOP_MARKS: &[FailMark] = &[FailMark::Rejected, FailMark::Cancelled];

/// Ids up the inputs of `id` that ended it: an error, or a person's rejection or cancel,
/// nearest first. Only skipped nodes are walked through: a node that answered stands
/// between, so a failure an error path already handled above it is not this skip's cause
/// (walking through every node named it, with its rules).
fn failed_above(id: usize, nodes: &[PromptNode]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut todo = vec![id];
    while let Some(cur) = todo.pop() {
        let Some(n) = nodes.iter().find(|n| n.id == cur) else {
            continue;
        };
        for &i in &n.inputs {
            if !seen.insert(i) {
                continue;
            }
            match nodes.iter().find(|n| n.id == i) {
                Some(up)
                    if starts_with_any(&up.output, ERROR_MARKS)
                        || starts_with_any(&up.output, STOP_MARKS) =>
                {
                    out.push(i)
                }
                Some(up) if starts_with_any(&up.output, SKIP_MARKS) => todo.push(i),
                _ => {}
            }
        }
    }
    out
}

/// A skip the run's own spending or token limit caused (no node above failed).
fn limit_skip(text: &str) -> bool {
    let t = text.trim_start();
    starts_with_any(t, SKIP_MARKS)
        && (["비용 상한", "토큰 상한", "spending limit", "token limit"]
            .iter()
            .any(|w| t.contains(w))
            || says_app(
                t,
                &[
                    "[건너뜀] 이번 실행의 비용 상한(${cap})에 닿았습니다 (사용 ${spent}).",
                    "[건너뜀] 이번 실행의 토큰 상한({cap})에 닿았습니다 (사용 {spent}).",
                ],
            ))
}

/// Whether `out` holds one of the app's own messages (`keys`), in any UI language: an
/// error keeps the language the app was in when it was written, so rules that knew only
/// the Korean and English words never fired in the other 32. A message with holes is
/// known by its longest fixed piece.
fn says_app(out: &str, keys: &[&'static str]) -> bool {
    keys.iter().any(|&key| {
        Lang::ALL.iter().any(|&lang| {
            let piece = fixed_piece(t(lang, key));
            piece.chars().count() >= 2 && out.contains(piece)
        })
    })
}

/// The longest part of a message outside its `{holes}`.
fn fixed_piece(text: &str) -> &str {
    let mut best = "";
    for (i, part) in text.split('{').enumerate() {
        let fixed = match part.split_once('}') {
            Some((_, after)) if i > 0 => after,
            _ => part,
        };
        let fixed = fixed.trim_matches(|c: char| c.is_whitespace() || c == ':' || c == '：');
        if fixed.chars().count() > best.chars().count() {
            best = fixed;
        }
    }
    best
}

/// What the app can tell about a failed or skipped node without a model: the cause where a
/// rule knows it, the node's settings, and for a skip the nodes that failed above it.
/// `model` is the model the node runs on.
pub(crate) fn diagnose(id: usize, nodes: &[PromptNode], model: &str, lang: Lang) -> Vec<String> {
    let Some(node) = nodes.iter().find(|n| n.id == id) else {
        return Vec::new();
    };
    let mut facts = vec![
        t(
            lang,
            "노드 '{title}': 모드 {mode}, 모델 {model}, 최대 토큰 {max}",
        )
        .replace("{title}", &node.title)
        .replace("{mode}", t(lang, node.mode.label()))
        .replace("{model}", model)
        .replace(
            "{max}",
            &node
                .max_tokens
                .map(|m| m.to_string())
                .unwrap_or_else(|| t(lang, "지정 안 함 (Claude 기본 16000)").to_string()),
        ),
    ];
    let out = node.output.trim_start();
    if starts_with_any(out, SKIP_MARKS) {
        if limit_skip(out) {
            facts.push(
                t(
                    lang,
                    "이번 실행의 비용·토큰 상한에 닿아 건너뛰었습니다. 설정 > 실행의 상한을 올리거나 비우고 이 노드부터 다시 실행하세요.",
                )
                .to_string(),
            );
            return facts;
        }
        let roots = failed_above(id, nodes);
        if roots.is_empty() {
            facts.push(
                t(
                    lang,
                    "건너뛴 까닭이 된 앞 노드를 찾지 못했습니다(이미 다시 실행됐을 수 있습니다).",
                )
                .to_string(),
            );
        }
        for r in roots {
            let up = nodes.iter().find(|n| n.id == r).expect("found above");
            if starts_with_any(&up.output, STOP_MARKS) {
                facts.push(
                    t(
                        lang,
                        "앞 노드 '{title}'을(를) 사람이 거절하거나 취소해서 이 노드를 건너뛰었습니다: {why}",
                    )
                    .replace("{title}", &up.title)
                    .replace("{why}", &up.output.chars().take(300).collect::<String>()),
                );
                continue;
            }
            facts.push(
                t(
                    lang,
                    "앞 노드 '{title}'이(가) 실패해서 이 노드를 건너뛰었습니다: {error}",
                )
                .replace("{title}", &up.title)
                .replace("{error}", &up.output.chars().take(300).collect::<String>()),
            );
            facts.extend(known_or_not(up, nodes, lang));
        }
        return facts;
    }
    if starts_with_any(out, ERROR_MARKS) {
        facts.extend(known_or_not(node, nodes, lang));
    }
    facts
}

/// What the rules know of a failed node, or that they know nothing: with no word on it, a
/// guess of the model's stood under "what the app found".
fn known_or_not(node: &PromptNode, nodes: &[PromptNode], lang: Lang) -> Vec<String> {
    let facts = root_rules(node, nodes, lang);
    if !facts.is_empty() {
        return facts;
    }
    let unknown = "앱의 규칙에 없는 오류입니다. 아래 설명은 오류 글만 보고 짐작한 것입니다.";
    vec![t(lang, unknown).to_string()]
}

/// Errors told by the words in them, each with what to do. The English words are the
/// providers' and the system's; the Korean ones the app's own, looked for in every language.
const WORD_RULES: &[(&[&str], &[&str], &str)] = &[
    (
        &[
            "image exceeds",
            "image dimensions",
            "Could not process image",
            "image too large",
            "Image too large",
            "invalid_image",
            "Unsupported image",
            "unsupported image",
            "Unable to process input image",
        ],
        &[],
        "공급자가 그림을 받지 않았습니다: 크기나 용량을 줄이거나 PNG·JPEG로 바꾸세요.",
    ),
    (
        &[
            "Schema is too complex",
            "schema is too complex",
            "Invalid schema",
            "invalid_json_schema",
            "output_config.format",
            "response_json_schema",
            "too many states",
        ],
        &["JSON 스키마를 읽지 못했습니다: {e}"],
        "요청한 답의 틀(항목 목록·JSON 스키마)을 공급자가 받지 않았습니다: 항목 수를 줄이거나 더 단순하게 쓰세요.",
    ),
    (
        &["temperature"],
        &[],
        "이 모델이 받지 않는 온도 값입니다: 노드의 온도를 비우세요.",
    ),
    (
        &[
            "content_filter",
            "content management policy",
            "content_policy",
            "(refusal)",
            "SAFETY",
            "PROHIBITED_CONTENT",
            "BLOCKLIST",
            "RECITATION",
        ],
        &[
            "모델이 요청을 거절했습니다(refusal). 프롬프트를 바꿔 다시 시도하세요",
            "내용 필터가 답을 중간에 멈췄습니다",
        ],
        "공급자의 안전 필터나 모델이 답을 거절했습니다: 프롬프트나 입력의 표현을 바꾸거나 다른 모델을 쓰세요.",
    ),
    (
        &[],
        &[
            "답에 JSON 객체가 없습니다",
            "답의 JSON을 읽지 못했습니다: {e}",
            "평가 답에 JSON이 없습니다",
            "평가 답에 후보 점수가 없습니다",
        ],
        "답이 요청한 모양(JSON)이 아닙니다: 다시 실행하거나, 틀을 지키는 모델(Claude·OpenAI·Gemini)을 고르세요.",
    ),
    (
        &["regex parse error"],
        &["정규식 오류: {e}", "'{name}' 정규식 오류: {e}"],
        "정규식이 잘못됐습니다: 괄호의 짝과 역슬래시를 확인하세요.",
    ),
    (
        &[
            "os error 112",
            "os error 39)",
            "No space left",
            "not enough space on the disk",
        ],
        &[],
        "디스크에 빈 자리가 없습니다: 공간을 비운 뒤 다시 실행하세요.",
    ),
    (
        &[
            "os error 5)",
            "os error 32)",
            "os error 33)",
            "Access is denied",
            "Permission denied",
        ],
        &[],
        "파일을 쓸 권한이 없거나 다른 프로그램이 열어 두었습니다: 그 파일을 닫거나 다른 폴더를 고르세요.",
    ),
    (
        &[
            "os error 2)",
            "os error 3)",
            "No such file",
            "cannot find the file",
            "파일을 찾을 수 없습니다",
        ],
        &[],
        "파일이나 폴더가 그 자리에 없습니다: 경로를 확인하세요. 옮기거나 지웠을 수 있습니다.",
    ),
];

/// A model the provider does not have, by its status and words.
fn no_such_model(out: &str) -> bool {
    let lower = out.to_lowercase();
    let gone = [
        "model_not_found",
        "unknown model",
        "is not supported for generatecontent",
        "is not found for api version",
    ];
    gone.iter().any(|w| lower.contains(w))
        || (lower.contains("model")
            && (["does not exist", "not found", "not_found", "not exist"]
                .iter()
                .any(|w| lower.contains(w))))
}

/// The error says one of these (an error is stored in the language the app was in, so
/// a rule names both: Korean-only rules never fired in English).
fn says(out: &str, any: &[&str]) -> bool {
    any.iter().any(|s| out.contains(s))
}

/// An HTTP status as a number of its own: "401" inside "4013 tokens" or a date is not one.
fn status_code(out: &str, codes: &[&str]) -> bool {
    codes.iter().any(|code| {
        out.match_indices(code).any(|(i, _)| {
            let mut back = out[..i].chars().rev();
            let mut ahead = out[i + code.len()..].chars();
            let (before, before2) = (back.next(), back.next());
            let (after, after2) = (ahead.next(), ahead.next());
            // Part of a longer number ("1,401 토큰", "0.403초") is not a status code.
            let in_number = |sep: Option<char>, digit: Option<char>| {
                sep.is_some_and(|c| c == ',' || c == '.')
                    && digit.is_some_and(|c| c.is_ascii_digit())
            };
            !before.is_some_and(|c| c.is_ascii_alphanumeric())
                && !after.is_some_and(|c| c.is_ascii_alphanumeric())
                && !in_number(before, before2)
                && !in_number(after, after2)
        })
    })
}

/// Rules on a node's own error text.
fn root_rules(node: &PromptNode, nodes: &[PromptNode], lang: Lang) -> Vec<String> {
    let out = &node.output;
    let mut facts = Vec::new();
    if node.mode == NodeMode::MemoryRead
        && (says(
            out,
            &["기억에 그런 것이 없습니다", "Nothing like that in memory"],
        ) || says_app(out, &["기억에 그런 것이 없습니다: {spec}"]))
    {
        let key = node.prompt.trim();
        let writers: Vec<&PromptNode> = nodes
            .iter()
            .filter(|w| crate::memory::write_key(w) == Some(key))
            .collect();
        let waits = crate::memory::writes_to_wait_for(node, nodes);
        if writers.is_empty() {
            facts.push(
                t(lang, "이 캔버스에는 기억 '{key}'를 쓰는 노드가 없습니다. 기억 쓰기 노드를 만들거나 이름을 맞추세요.")
                    .replace("{key}", key),
            );
        } else {
            for w in writers {
                facts.push(if waits.contains(&w.id) {
                    t(lang, "기억 '{key}'는 '{title}'이(가) 씁니다. 그 노드가 끝나기 전에 읽었거나 그 노드가 실패·건너뜀이었습니다. 이제 실행은 쓰기를 기다립니다.")
                } else {
                    t(lang, "기억 '{key}'를 쓰는 '{title}'은(는) 이 노드 뒤에 있어서, 이 노드는 지난 실행의 기억을 읽습니다. 첫 실행에는 아직 없습니다.")
                }
                .replace("{key}", key)
                .replace("{title}", &w.title));
            }
        }
        facts.push(
            t(
                lang,
                "고치기: 노드의 '기억이 없으면 빈 채로 계속'을 켜면 첫 실행에도 멈추지 않습니다.",
            )
            .to_string(),
        );
    }
    // An answer that hit the limit, in the app's own words: raise it. Any other error that
    // names the setting is the provider refusing its value, each in words of its own ("valid
    // range", "at most", "exceed context limit"): "raise it" was the wrong way (12-23, n8).
    let hit = out.contains("출력 한도")
        || out.contains("(stop: max_tokens)")
        || says_app(
            out,
            &[
                "출력 한도에 닿아 도구 호출이 잘렸습니다. 최대 토큰을 늘리세요",
                "출력 한도에 닿아 답이 비었습니다. 최대 토큰을 늘리거나 추론을 끄세요",
                "출력 한도(max_tokens)에 닿아 답이 비었습니다. 최대 토큰을 늘리세요",
                "출력 한도에 닿아 답이 비었습니다. 추론도 한도를 씁니다 — 최대 토큰을 늘리거나 추론 강도를 낮추세요",
                "출력 한도에 닿아 답이 비었습니다. 추론도 한도를 씁니다 — 최대 토큰을 늘리거나 추론 깊이를 낮추세요",
                "출력 한도에 닿아 JSON이 완성되지 않았습니다. 최대 토큰을 늘리거나 추론 강도를 낮추세요",
            ],
        );
    let refused = !hit
        && says(
            out,
            &[
                "max_tokens",
                "max_output_tokens",
                "max_completion_tokens",
                "maxOutputTokens",
            ],
        );
    if refused && says(out, &["context limit", "context length", "context window"]) {
        facts.push(t(lang, "입력과 최대 토큰을 합한 양이 모델의 문맥 창을 넘습니다. 노드의 최대 토큰을 낮추거나, 넘기는 입력(앞 결과·파일·지식)을 줄이세요.").to_string());
    } else if refused {
        facts.push(t(lang, "최대 토큰이 이 모델이 낼 수 있는 양보다 큽니다. 노드의 최대 토큰을 오류에 적힌 최댓값 이하로 낮추거나 비우세요.").to_string());
    } else if hit {
        facts.push(t(lang, "출력 한도에 닿아 답이 비었습니다: 생각(추론)에 한도를 다 썼습니다. 최대 토큰을 늘리거나(예: 32000) 노력(effort)을 낮추세요. 앱은 이미 한 번 낮은 노력으로 다시 물었습니다.").to_string());
        if let Some(u) = node.last_usage {
            facts.push(
                t(lang, "이번 실패에 쓴 토큰: 입력 {input}, 출력 {output}")
                    .replace("{input}", &u.prompt().to_string())
                    .replace("{output}", &u.output.to_string()),
            );
        }
    }
    // Told apart from a wrong key before it: they come with the same statuses (403, 429),
    // and "check your key" and "try again shortly" helped with neither.
    let lower = out.to_lowercase();
    let spent = crate::retry::spent_up(out)
        || status_code(out, &["402"])
        || lower.contains("credit balance is too low")
        || lower.contains("insufficient balance");
    let abroad = [
        "unsupported_country",
        "country, region, or territory",
        "location is not supported",
        "in your country",
        "in your region",
        "unsupported region",
    ]
    .iter()
    .any(|w| lower.contains(w));
    if spent {
        facts.push(
            t(
                lang,
                "잔액이나 사용 한도를 다 썼습니다. 키는 맞고, 기다려도 풀리지 않습니다: 공급자 사이트에서 충전하거나 한도를 올리거나, 다른 공급자를 고르세요.",
            )
            .to_string(),
        );
    } else if abroad {
        facts.push(
            t(
                lang,
                "공급자가 이 지역에서는 서비스하지 않습니다. 키를 바꿔도 같습니다: 다른 공급자를 고르세요.",
            )
            .to_string(),
        );
    } else if no_such_model(out) {
        facts.push(
            t(
                lang,
                "공급자에 그런 모델이 없습니다: 노드와 설정의 모델 이름을 확인하거나 목록에서 다시 고르세요.",
            )
            .to_string(),
        );
    } else if says(out, &["API 키", "API key"])
        || says_app(
            out,
            &[
                "API 키가 없습니다. 설정에서 키를 입력하세요.",
                "API 키가 없습니다. 설정에서 키를 입력하거나 환경 변수를 지정하세요",
                "{} API 키가 없습니다. 설정 > AI에서 공급자 DeepSeek의 키를 입력하거나 {} 환경 변수를 지정하세요",
                "{} API 키가 없습니다. 설정 > 웹·파일에서 입력하거나 {} 환경 변수를 지정하세요",
            ],
        )
        || status_code(out, &["401", "403"])
    {
        facts.push(
            t(
                lang,
                "키 문제입니다: 설정 > AI에서 이 공급자의 키를 넣거나 확인하세요.",
            )
            .to_string(),
        );
    }
    let often = status_code(out, &["429"])
        || says(
            out,
            &[
                "요청 한도",
                "rate limit",
                "Rate limit",
                "rate_limit",
                "Too Many Requests",
            ],
        );
    if often && !spent {
        facts.push(
            t(
                lang,
                "요청 한도(429)입니다: 잠시 뒤 다시 실행하거나 설정의 동시 실행 수를 줄이세요.",
            )
            .to_string(),
        );
        // Gemini words its limit of a minute like a used-up plan: either may be meant.
        if lower.contains("quota") || lower.contains("billing") {
            facts.push(
                t(
                    lang,
                    "되풀이되면 공급자 사이트에서 남은 한도와 결제 상태를 확인하세요.",
                )
                .to_string(),
            );
        }
    }
    if says(out, &["파일 노드가 쓸 폴더", "file node folder"])
        || says_app(out, &["설정에서 파일 노드가 쓸 폴더를 먼저 고르세요"])
    {
        facts.push(t(lang, "설정 > 실행에서 파일 노드가 쓸 폴더를 고르세요.").to_string());
    }
    if says(out, &["시간 초과", "timed out", "Timed out"])
        || says_app(
            out,
            &[
                "제한 시간 초과. 다시 실행하세요.",
                "요청 시간이 초과되었습니다",
                "MCP 응답 시간 초과",
                "도구 호출 시간 초과.",
            ],
        )
    {
        facts.push(
            t(
                lang,
                "시간 초과입니다: 노드의 제한 시간이나 설정의 요청 시간을 늘리세요.",
            )
            .to_string(),
        );
    }
    // The causes the rules did not know: the network, the provider's own errors, a
    // request too long for the model.
    if says(
        out,
        &[
            "dns error",
            "failed to lookup",
            "No such host",
            "error trying to connect",
            "connection refused",
            "Connection refused",
            "연결할 수 없",
            "연결하지 못",
        ],
    ) {
        facts.push(
            t(
                lang,
                "네트워크 문제입니다: 인터넷 연결, 프록시·방화벽, 설정의 엔드포인트 주소를 확인하세요.",
            )
            .to_string(),
        );
    }
    if says(
        out,
        &[
            "certificate",
            "Certificate",
            "TLS",
            "tls handshake",
            "SSL",
            "인증서",
        ],
    ) {
        facts.push(
            t(
                lang,
                "보안 연결(TLS·인증서) 문제입니다: PC의 날짜·시간, 회사 프록시의 인증서, 엔드포인트 주소(https)를 확인하세요.",
            )
            .to_string(),
        );
    }
    if status_code(out, &["500", "502", "503", "504", "529"])
        || says(out, &["overloaded", "Overloaded", "Service Unavailable"])
    {
        facts.push(
            t(
                lang,
                "공급자 쪽 오류(5xx·과부하)입니다: 이 PC의 설정 문제가 아닙니다. 잠시 뒤 다시 실행하거나 대체 모델을 지정하세요.",
            )
            .to_string(),
        );
    }
    if says(
        out,
        &[
            "context length",
            "context_length",
            "maximum context",
            "prompt is too long",
            "too many tokens",
            "input is too long",
            "컨텍스트 길이",
        ],
    ) {
        facts.push(
            t(
                lang,
                "요청이 모델의 컨텍스트 길이를 넘었습니다: 앞 노드 결과·첨부·지식 묶음을 줄이거나, 더 긴 컨텍스트의 모델을 고르세요.",
            )
            .to_string(),
        );
    }
    for (words, own, what) in WORD_RULES {
        if says(out, words) || says_app(out, own) {
            facts.push(t(lang, what).to_string());
        }
    }
    if facts.is_empty()
        && says_app(
            out,
            &[
                "응답에 텍스트가 없습니다",
                "모델이 빈 답을 냈습니다 (stop: {}). 최대 토큰을 늘리거나 다시 실행하세요",
            ],
        )
    {
        facts.push(
            t(
                lang,
                "모델이 빈 답을 냈습니다: 다시 실행해 보고, 되풀이되면 프롬프트를 더 분명하게 쓰거나 다른 모델을 고르세요.",
            )
            .to_string(),
        );
    }
    if crate::checked::was_stopped(node) {
        facts.push(
            t(
                lang,
                "고장이 아니라 평가 점수가 통과 점수보다 낮아 멈춘 것입니다: 평가 의견을 보고 앞 노드의 프롬프트를 고치거나, 통과 점수·재시도를 바꾸세요.",
            )
            .to_string(),
        );
    }
    facts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(url: &str) -> SearchHit {
        SearchHit {
            title: url.to_string(),
            url: url.to_string(),
            snippet: String::new(),
        }
    }

    fn node(id: usize, mode: NodeMode, prompt: &str, inputs: &[usize], output: &str) -> PromptNode {
        let mut n = PromptNode::new(id, format!("n{id}"), prompt.to_string(), true, [0.0, 0.0]);
        n.mode = mode;
        n.inputs = inputs.to_vec();
        n.output = output.to_string();
        n
    }

    /// 2026-12-01 A3/G7: a result changed throughout sends lines that came as well as
    /// lines that went, says how many more there were, and counts repeated lines.
    #[test]
    fn a_long_change_keeps_both_sides_and_counts_repeats() {
        let before: String = (0..100).map(|i| format!("옛 {i}\n")).collect();
        let now: String = (0..100).map(|i| format!("새 {i}\n")).collect();
        let lines = line_diff(&before, &now, 60);
        assert_eq!(lines.iter().filter(|l| l.starts_with("- ")).count(), 30);
        assert_eq!(lines.iter().filter(|l| l.starts_with("+ ")).count(), 30);
        assert!(lines.last().unwrap().contains("140 more"), "{lines:?}");
        // One side short: the other takes what it leaves.
        let lines = line_diff("a\nb", &now, 60);
        assert_eq!(lines.iter().filter(|l| l.starts_with("+ ")).count(), 58);
        // A line there three times and now once went twice.
        assert_eq!(line_diff("가\n가\n가", "가", 60), vec!["- 가", "- 가"]);
        // A line that moved is not a change.
        assert!(line_diff("a\nb", "b\na", 60).is_empty());
    }

    /// 2026-12-01 A4/A9: a skip is put down to the failure that stopped it, not to one an
    /// error path handled above a node that answered; a person's rejection and the run's
    /// limit are causes too.
    #[test]
    fn a_skip_names_its_own_cause() {
        let nodes = vec![
            node(
                1,
                NodeMode::Normal,
                "",
                &[],
                "[오류] HTTP 401 키가 틀렸습니다",
            ),
            node(2, NodeMode::Normal, "", &[1], "오류를 처리했습니다"),
            node(3, NodeMode::Normal, "", &[], "[오류] 요청 시간 초과"),
            node(
                4,
                NodeMode::Normal,
                "",
                &[2, 3],
                "[건너뜀] 연결된 이전 노드가 실패했습니다.",
            ),
            node(5, NodeMode::Normal, "", &[], "[거절됨] 안 됩니다"),
            node(
                6,
                NodeMode::Normal,
                "",
                &[5],
                "[건너뜀] 앞 노드에서 사람이 거절했습니다.",
            ),
            node(
                7,
                NodeMode::Normal,
                "",
                &[1],
                "[건너뜀] 이번 실행의 비용 상한($1.00)에 닿았습니다 (사용 $1.2000).",
            ),
        ];
        let facts = diagnose(4, &nodes, "m", Lang::Ko).join("\n");
        assert!(facts.contains("'n3'"), "{facts}");
        assert!(!facts.contains("'n1'"), "handled above n2: {facts}");
        assert!(!facts.contains("키 문제"), "{facts}");
        let facts = diagnose(6, &nodes, "m", Lang::Ko).join("\n");
        assert!(facts.contains("사람이 거절하거나 취소"), "{facts}");
        assert!(!facts.contains("찾지 못했습니다"), "{facts}");
        let facts = diagnose(7, &nodes, "m", Lang::Ko).join("\n");
        assert!(facts.contains("상한에 닿아"), "{facts}");
        assert!(
            !facts.contains("'n1'"),
            "the limit, not the node above: {facts}"
        );
    }

    /// 2026-12-01 G6: the network, the provider's own errors and a request too long.
    #[test]
    fn network_server_and_context_errors_are_named() {
        let rules = |out: &str| {
            root_rules(&node(1, NodeMode::Normal, "", &[], out), &[], Lang::Ko).join("\n")
        };
        assert!(
            rules("[오류] error sending request: dns error: failed to lookup").contains("네트워크")
        );
        assert!(rules("[오류] invalid peer certificate").contains("인증서"));
        assert!(rules("[오류] HTTP 503 Service Unavailable").contains("공급자 쪽"));
        assert!(rules("[오류] prompt is too long: 250000 tokens").contains("컨텍스트"));
        assert!(
            rules("[오류] 1,503 토큰").is_empty(),
            "a number, not a status"
        );
    }

    #[test]
    fn r24_n8_wrong_advice() {
        let out = "[오류] API 오류 400: max_tokens: 200000 > 64000, which is the maximum allowed number of output tokens";
        let r = root_rules(&node(1, NodeMode::Normal, "", &[], out), &[], Lang::Ko).join("\n");
        assert!(!r.contains("늘리"), "{r}");
        // Each provider in its own words (12-24): none of them is helped by a larger one.
        for (out, way) in [
            (
                "Invalid max_tokens value, the valid range of max_tokens is [1, 8192]",
                "낮추거나 비우",
            ),
            (
                "Invalid 'max_output_tokens': integer above maximum value. Expected a value <= 128000, but got 200000 instead.",
                "낮추거나 비우",
            ),
            (
                "max_tokens is too large: 100000. This model supports at most 16384 completion tokens",
                "낮추거나 비우",
            ),
            (
                "Unable to submit request because it has a maxOutputTokens value of 100000 but the supported range is from 1 (inclusive) to 65537 (exclusive).",
                "낮추거나 비우",
            ),
            (
                "input length and `max_tokens` exceed context limit: 180000 + 32000 > 200000, decrease input length or `max_tokens` and try again",
                "문맥 창",
            ),
        ] {
            let said = format!("[오류] API 오류 400: {out}");
            let r =
                root_rules(&node(1, NodeMode::Normal, "", &[], &said), &[], Lang::Ko).join("\n");
            assert!(r.contains(way) && !r.contains("늘리"), "{out}: {r}");
        }
        // An answer that did hit the limit, in either language: raise it.
        for (lang, out) in [
            (Lang::Ko, "[오류] 모델이 빈 답을 냈습니다 (stop: max_tokens). 최대 토큰을 늘리거나 다시 실행하세요".to_string()),
            (Lang::En, format!("[Error] {}", crate::i18n::translated(Lang::En, "출력 한도(max_tokens)에 닿아 답이 비었습니다. 최대 토큰을 늘리세요"))),
        ] {
            let r = root_rules(&node(1, NodeMode::Normal, "", &[], &out), &[], Lang::Ko).join("\n");
            assert!(r.contains("늘리"), "{lang:?}: {r}");
        }
    }

    /// 2026-12-01 A8/G7: with the last batch known, only its cards count; a new card
    /// shows its first result and a removed one its name; the runs are named.
    #[test]
    fn changes_keep_to_the_last_run_and_name_new_and_removed_cards() {
        let mut ran = node(1, NodeMode::Normal, "", &[], "가격 4,500원");
        ran.prev_output = Some("가격 4,000원".into());
        let mut old = node(2, NodeMode::Normal, "", &[], "예전 변화 B");
        old.prev_output = Some("예전 변화 A".into());
        let added = node(3, NodeMode::Normal, "", &[], "새 카드의 첫 결과");
        let nodes = vec![ran, old, added];
        let batch = crate::runctl::LastBatch {
            ids: vec![1, 3],
            ended: 1_800_000_000,
            earlier: vec![(1, "n1".into()), (2, "n2".into()), (9, "지운 카드".into())],
            ..Default::default()
        };
        let text = changes_text(&nodes, None, Some(&batch)).unwrap();
        assert!(
            text.starts_with("(Each card's result before and after the run"),
            "{text}"
        );
        assert!(text.contains("+ (added) 가격 4,500원"), "{text}");
        assert!(!text.contains("예전 변화"), "n2 did not run: {text}");
        assert!(
            text.contains("## n3 (new card)\n+ (added) 새 카드의 첫 결과"),
            "{text}"
        );
        assert!(text.contains("- 지운 카드"), "{text}");
        // Without a batch (or for one card) every card with a change counts, as before.
        assert!(
            changes_text(&nodes, None, None)
                .unwrap()
                .contains("예전 변화")
        );
        assert!(changes_text(&nodes, Some(3), Some(&batch)).is_none());
    }

    /// 2026-12-01 A18/G8: a memory item that shares only the pairs every text has is no
    /// source; one near the best match is.
    #[test]
    fn memory_shares_a_topic_or_is_left_out() {
        let item = |key: &str, text: &str| crate::memory::MemoryItem {
            key: key.into(),
            text: text.into(),
            ..Default::default()
        };
        let items = vec![
            item("weather", "weather sunny"),
            item("price", "the price of coffee is 4 dollars"),
        ];
        let found = memory_sources(&items, &grams("What is the price of coffee"), 3, Lang::En);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].title.contains("price"));
        assert!(memory_sources(&items, &grams("the hen"), 3, Lang::En).is_empty());
    }

    /// The error texts of the 2026-12-29 analysis: three were sent the wrong way, and twelve
    /// had not a word said on them.
    #[test]
    fn a_diagnosis_tells_the_causes_apart() {
        let app = |ko: &'static str| t(Lang::En, ko).to_string();
        let empty = "응답에 텍스트가 없습니다";
        let cases = [
            (
                "API 오류(403): Your credit balance is too low to access the API",
                "충전",
            ),
            ("API 오류(400): Your credit balance is too low", "충전"),
            ("API 오류(402): Insufficient Balance", "충전"),
            (
                "API 오류(429): You exceeded your current quota (insufficient_quota)",
                "충전",
            ),
            (
                "API 오류(403): Country, region, or territory not supported (unsupported_country_region_territory)",
                "이 지역",
            ),
            (
                "API 오류(400): User location is not supported for the API use. FAILED_PRECONDITION",
                "이 지역",
            ),
            (
                "API 오류(403): Request not allowed in your region",
                "이 지역",
            ),
            ("내용 필터가 답을 중간에 멈췄습니다", "안전 필터"),
            (
                "API 오류(404): model: claude-9 not_found_error",
                "그런 모델이",
            ),
            (
                "API 오류(404): The model `gpt-99` does not exist",
                "그런 모델이",
            ),
            (
                "API 오류(404): models/gemini-9 is not found for API version v1beta",
                "그런 모델이",
            ),
            (
                "API 오류(400): messages.0.content.1.image: image exceeds 5 MB maximum",
                "그림을 받지",
            ),
            (
                "API 오류(400): Schema is too complex for compilation",
                "답의 틀",
            ),
            (
                "API 오류(400): temperature: Input should be less than or equal to 1",
                "온도",
            ),
            (
                "API 오류(400): blocked by the content management policy",
                "안전 필터",
            ),
            ("응답 해석 실패: 답에 JSON 객체가 없습니다", "모양(JSON)"),
            (
                "정규식 오류: regex parse error: unclosed group",
                "괄호의 짝",
            ),
            (
                "지정된 파일을 찾을 수 없습니다. (os error 2)",
                "그 자리에 없습니다",
            ),
            (
                "파일을 찾을 수 없습니다: C:/data/a.csv",
                "그 자리에 없습니다",
            ),
            ("디스크 공간이 부족합니다. (os error 112)", "빈 자리가 없"),
            ("액세스가 거부되었습니다. (os error 5)", "권한이 없거나"),
            (empty, "빈 답"),
            // As before.
            ("API 오류(401): invalid x-api-key", "키 문제"),
            ("API 오류(429): Too Many Requests", "요청 한도(429)"),
            (
                // Gemini's limit by the minute speaks of quota and billing too.
                "API 오류(429): You exceeded your current quota, please check your plan and billing details. Please retry in 20s. RESOURCE_EXHAUSTED",
                "요청 한도(429)",
            ),
            (
                "API 오류(400): prompt is too long: 210000 tokens > 200000 maximum",
                "컨텍스트",
            ),
        ];
        for (error, want) in cases {
            let out = format!("[오류] {error}");
            let facts = diagnose(
                1,
                &[node(1, NodeMode::Normal, "q", &[], &out)],
                "m",
                Lang::Ko,
            );
            let said = facts.join("\n");
            assert!(said.contains(want), "{error}\n{said}");
            assert!(!said.contains("앱의 규칙에 없는"), "{error}\n{said}");
            for other in ["키 문제", "요청 한도(429)", "충전"] {
                assert!(
                    want == other || !said.contains(other),
                    "{error}: {other}\n{said}"
                );
            }
        }
        // A limit worded as a plan's may be one: the plan is worth a look when it stays.
        for (error, plan) in [
            ("API 오류(429): You exceeded your current quota", true),
            ("API 오류(429): Too Many Requests", false),
        ] {
            let out = format!("[오류] {error}");
            let nodes = [node(1, NodeMode::Normal, "q", &[], &out)];
            let said = diagnose(1, &nodes, "m", Lang::Ko).join("\n");
            assert_eq!(said.contains("남은 한도와 결제"), plan, "{said}");
        }
        // The app's own words in the screen's language.
        let out = format!("[error] {}", app(empty));
        let facts = diagnose(
            1,
            &[node(1, NodeMode::Normal, "q", &[], &out)],
            "m",
            Lang::En,
        );
        assert!(
            !facts.is_empty() && !facts.join(" ").contains("app's rules"),
            "{facts:?}"
        );
        // Nothing known is said to be so, for the node and for one before it.
        let odd = "[오류] 알 수 없는 일이 일어났습니다";
        let facts = diagnose(
            1,
            &[node(1, NodeMode::Normal, "q", &[], odd)],
            "m",
            Lang::Ko,
        );
        assert!(facts.join("\n").contains("앱의 규칙에 없는"), "{facts:?}");
        let nodes = [
            node(1, NodeMode::Normal, "q", &[], odd),
            node(
                2,
                NodeMode::Normal,
                "q",
                &[1],
                "[건너뜀] 앞 노드가 실패했습니다",
            ),
        ];
        let facts = diagnose(2, &nodes, "m", Lang::Ko);
        assert_eq!(
            facts
                .iter()
                .filter(|f| f.contains("앱의 규칙에 없는"))
                .count(),
            1,
            "{facts:?}"
        );
        // An answer that is no error is not one the app does not know.
        let facts = diagnose(
            1,
            &[node(1, NodeMode::Normal, "q", &[], "잘 됐다")],
            "m",
            Lang::Ko,
        );
        assert!(!facts.join("\n").contains("앱의 규칙에 없는"), "{facts:?}");
    }

    /// A3, A4 (2026-11-25): the rules read an error in the language it was written in,
    /// and a status code only as a number of its own.
    #[test]
    fn diagnosis_reads_english_errors_and_whole_status_codes() {
        let has = |facts: &[String], part: &str| facts.iter().any(|f| f.contains(part));
        let en = Lang::En;
        let mem = format!(
            "[error] {}",
            t(en, "기억에 그런 것이 없습니다: {spec}").replace("{spec}", "plan")
        );
        let reader = node(2, NodeMode::MemoryRead, "plan", &[], &mem);
        let facts = diagnose(2, &[reader], "m", en);
        assert!(has(&facts, "memory"), "{facts:#?}");
        let key = format!(
            "[error] {}",
            t(en, "API 키가 없습니다. 설정에서 키를 입력하세요.")
        );
        let facts = diagnose(1, &[node(1, NodeMode::Normal, "q", &[], &key)], "m", en);
        assert!(has(&facts, "key"), "{facts:#?}");
        let folder = format!(
            "[error] {}",
            // A run-time message, translated as the run shows it.
            crate::i18n::translated(en, "설정에서 파일 노드가 쓸 폴더를 먼저 고르세요")
        );
        assert!(folder.contains("file node folder"), "{folder}");
        let facts = diagnose(1, &[node(1, NodeMode::Normal, "q", &[], &folder)], "m", en);
        assert!(has(&facts, "folder"), "{facts:#?}");
        // Whole numbers only; "generate" is no rate limit.
        let ko = Lang::Ko;
        let cases = [
            (
                "[오류] API 오류(404): models/x is not supported for generateContent",
                false,
                false,
            ),
            ("[오류] 입력 4013 토큰, 2026-04-03", false, false),
            ("[오류] API 오류(429): Too Many Requests", false, true),
            ("[오류] API 오류(401): invalid x-api-key", true, false),
            ("[error] rate limit reached", false, true),
        ];
        for (out, key, rate) in cases {
            let facts = diagnose(1, &[node(1, NodeMode::Normal, "q", &[], out)], "m", ko);
            assert_eq!(has(&facts, "키 문제"), key, "{out}: {facts:#?}");
            assert_eq!(has(&facts, "요청 한도(429)"), rate, "{out}: {facts:#?}");
        }
    }

    /// I5: an error written in any of the 34 languages (as the run writes it) is offered a
    /// diagnosis and gets its rule, whatever language the app reads it in now.
    #[test]
    fn diagnosis_reads_errors_written_in_every_language() {
        use crate::run::JobError;
        let has = |facts: &[String], part: &str| facts.iter().any(|f| f.contains(part));
        let ko = Lang::Ko;
        for lang in Lang::ALL {
            let error = |e: String| {
                t(lang, "[오류] {e}{hint}")
                    .replace("{e}", &e)
                    .replace("{hint}", "")
            };
            let cases: [(NodeMode, String, &str); 5] = [
                (
                    NodeMode::MemoryRead,
                    error(t(lang, "기억에 그런 것이 없습니다: {spec}").replace("{spec}", "plan")),
                    "기억이 없으면 빈 채로 계속",
                ),
                (
                    NodeMode::Normal,
                    error(JobError::MissingKey.display(lang)),
                    "키 문제",
                ),
                (
                    NodeMode::Normal,
                    error(crate::i18n::translated(
                        lang,
                        "설정에서 파일 노드가 쓸 폴더를 먼저 고르세요",
                    )),
                    "파일 노드가 쓸 폴더를 고르세요",
                ),
                (
                    NodeMode::Normal,
                    error(JobError::Timeout.display(lang)),
                    "시간 초과입니다",
                ),
                (
                    NodeMode::Normal,
                    error(crate::i18n::translated(
                        lang,
                        "출력 한도에 닿아 답이 비었습니다. 최대 토큰을 늘리거나 추론을 끄세요",
                    )),
                    "출력 한도에 닿아 답이 비었습니다: 생각",
                ),
            ];
            for (mode, out, rule) in cases {
                assert!(
                    is_error_output(&out),
                    "{}: no diagnosis offered: {out}",
                    lang.code()
                );
                let facts = diagnose(1, &[node(1, mode, "plan", &[], &out)], "m", ko);
                assert!(has(&facts, rule), "{}: {out}: {facts:#?}", lang.code());
            }
            let limit = t(
                lang,
                "[건너뜀] 이번 실행의 비용 상한(${cap})에 닿았습니다 (사용 ${spent}).",
            )
            .replace("{cap}", "1.00")
            .replace("{spent}", "1.20");
            let facts = diagnose(1, &[node(1, NodeMode::Normal, "q", &[], &limit)], "m", ko);
            assert!(
                has(&facts, "비용·토큰 상한에 닿아"),
                "{}: {limit}: {facts:#?}",
                lang.code()
            );
        }
    }

    #[test]
    fn a_cache_keeps_successes_for_a_while() {
        let cache = Mutex::new(TtlCache::new(Duration::from_secs(60)));
        let mut calls = 0;
        let mut make = |v: Result<u32, String>| {
            cached(&cache, "k", || {
                calls += 1;
                v
            })
        };
        assert!(make(Err("x".into())).is_err());
        assert_eq!(make(Ok(1)), Ok(1));
        assert_eq!(make(Ok(2)), Ok(1), "kept");
        assert_eq!(calls, 2, "the failure was not kept");
        let short = Mutex::new(TtlCache::new(Duration::ZERO));
        let _ = cached(&short, "k", || Ok(1));
        assert_eq!(cached(&short, "k", || Ok(2)), Ok(2), "expired");
    }

    /// A search that found nothing (a blocked moment, too) is asked again, not kept.
    #[test]
    fn an_empty_search_is_not_kept() {
        let cache: Mutex<TtlCache<Vec<u32>>> = Mutex::new(TtlCache::new(Duration::from_secs(60)));
        let search = |v: Vec<u32>| cached_if(&cache, "q", || Ok(v), |h| !h.is_empty());
        assert_eq!(search(vec![]), Ok(vec![]));
        assert_eq!(search(vec![7]), Ok(vec![7]), "asked again");
        assert_eq!(search(vec![8]), Ok(vec![7]), "now kept");
    }

    /// 12-31: an address copied from the browser blocks its site.
    #[test]
    fn an_address_blocks_its_site() {
        let block = parse_domains(
            "https://Ads.net/, http://www.b.test:8080/a?q=1\r\n*.c.test https://*.d.test/x\nwww.e.test/p, f.test.",
        );
        assert_eq!(
            block,
            ["ads.net", "b.test", "c.test", "d.test", "e.test", "f.test"]
        );
        assert!(blocked("https://www.ads.net/banner", &block));
        assert!(blocked("https://x.b.test/", &block));
        assert!(!blocked("https://loads.net/", &block));
    }

    #[test]
    fn domains_are_blocked_and_capped() {
        assert_eq!(domain("https://www.News.co.kr:443/a?b"), "news.co.kr");
        assert_eq!(domain("http://user@blog.x.com/p"), "blog.x.com");
        let block = parse_domains("*.spam.com, www.ads.net\nads.net");
        assert_eq!(block, vec!["spam.com", "ads.net"]);
        assert!(blocked("https://a.spam.com/x", &block));
        assert!(!blocked("https://notspam.com/x", &block));
        let kept = sift(
            vec![
                hit("https://a.com/1"),
                hit("https://spam.com/1"),
                hit("https://www.a.com/2"),
                hit("https://a.com/3"),
                hit("https://b.com/1"),
            ],
            &block,
        );
        let urls: Vec<&str> = kept.iter().map(|h| h.url.as_str()).collect();
        assert_eq!(
            urls,
            ["https://a.com/1", "https://www.a.com/2", "https://b.com/1"]
        );
    }

    #[test]
    fn old_sources_are_more_than_two_years_back() {
        assert!(is_old("2023-11-01", "2026-11-24"));
        assert!(is_old("2024-11-23", "2026-11-24"));
        assert!(!is_old("2024-11-25", "2026-11-24"));
        assert!(!is_old("2026-01-01", "2026-11-24"));
        assert!(!is_old("unknown", "2026-11-24"));
    }

    #[test]
    fn page_dates_come_from_the_usual_places() {
        assert_eq!(
            crate::web::page_date(
                r#"<meta property="article:published_time" content="2026-10-02T09:00:00+09:00">"#
            ),
            Some("2026-10-02".into())
        );
        assert_eq!(
            crate::web::page_date(r#"<meta content="2025-01-31" name="date">"#),
            Some("2025-01-31".into())
        );
        assert_eq!(
            crate::web::page_date(r#"{"@type":"NewsArticle","datePublished": "2024-05-06T00:00"}"#),
            Some("2024-05-06".into())
        );
        assert_eq!(
            crate::web::page_date(r#"<time class="d" datetime="2023-03-04">"#),
            Some("2023-03-04".into())
        );
        assert_eq!(crate::web::page_date("<p>2026-01-01</p>"), None);
    }

    #[test]
    fn memory_sources_are_the_items_that_match() {
        let mut items = Vec::new();
        crate::memory::write(
            &mut items,
            "가격 계획",
            "아메리카노 4,500원",
            false,
            true,
            "a",
        );
        crate::memory::write(&mut items, "날씨", "맑음", false, false, "a");
        let got = memory_sources(&items, &grams("아메리카노 가격"), 3, Lang::Ko);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].title, "기억: 가격 계획 (외부 글 포함)");
        assert_eq!(got[0].origin, Origin::Memory);
    }

    #[test]
    fn claims_are_parsed_and_capped() {
        let many: Vec<String> = (0..12)
            .map(|i| format!(r#"{{"claim":"주장 {i}번","query":"q{i}"}}"#))
            .collect();
        let got = parse_claims(&format!(r#"{{"claims":[{}]}}"#, many.join(",")));
        assert_eq!(got.len(), MAX_CLAIMS);
        assert_eq!(
            parse_claims(
                r#"{"claims":[{"claim":"원가율 28%","query":""},{"claim":"원가율 28%"},{"claim":""}]}"#
            ),
            vec![("원가율 28%".to_string(), "원가율 28%".to_string())]
        );
    }

    #[test]
    fn changes_list_the_lines_that_went_and_came() {
        let mut a = node(1, NodeMode::Normal, "p", &[], "가격 4,500원\n같은 줄");
        a.prev_output = Some("가격 4,000원\n같은 줄".to_string());
        let b = node(2, NodeMode::Normal, "p", &[], "그대로");
        let mut c = node(3, NodeMode::Normal, "p", &[], "같음");
        c.prev_output = Some("같음".to_string());
        let nodes = vec![a, b, c];
        assert_eq!(
            changes_text(&nodes, None, None).unwrap(),
            "## n1\n- (removed) 가격 4,000원\n+ (added) 가격 4,500원"
        );
        assert!(changes_text(&nodes, Some(3), None).is_none(), "unchanged");
        assert!(!has_changes(&nodes, Some(2)), "no previous result");
        // The menu asks this every frame: the same text again is no change.
        assert!(may_have_changes(&nodes[0]));
        assert!(!may_have_changes(&nodes[1]) && !may_have_changes(&nodes[2]));
    }

    /// Long results of one length: the kept answer follows a new text, a change in the
    /// middle included.
    #[test]
    fn long_results_of_one_length_are_compared_again_when_they_change() {
        let long = "가".repeat(20_000);
        let mut n = node(7, NodeMode::Normal, "p", &[], &long);
        n.prev_output = Some(long.clone());
        assert!(!may_have_changes(&n), "the same text");
        assert!(!may_have_changes(&n), "kept");
        let mut other = long.clone();
        let mid = other.len() / 2 + 1; // between sample points, on a char start
        let mid = (mid..).find(|i| other.is_char_boundary(*i)).unwrap();
        other.replace_range(mid..mid + 3, "나");
        assert_eq!(other.len(), long.len());
        n.output = other;
        assert!(may_have_changes(&n), "a new text in the middle");
        n.output = long.clone();
        assert!(!may_have_changes(&n), "back to the same");
    }

    #[test]
    fn a_skip_is_traced_to_the_failure_above_and_its_cause() {
        let nodes = vec![
            node(
                1,
                NodeMode::MemoryRead,
                "점검표",
                &[],
                "[오류] 기억에 그런 것이 없습니다: 점검표",
            ),
            node(
                2,
                NodeMode::Normal,
                "p",
                &[1],
                "[건너뜀] 연결된 이전 노드가 실패했습니다.",
            ),
            node(
                3,
                NodeMode::Normal,
                "p",
                &[2],
                "[건너뜀] 연결된 이전 노드가 실패했습니다.",
            ),
            node(
                4,
                NodeMode::MemoryWrite,
                "점검표",
                &[3],
                "[건너뜀] 연결된 이전 노드가 실패했습니다.",
            ),
        ];
        let facts = diagnose(3, &nodes, "m", Lang::Ko);
        assert!(facts[0].contains("노드 'n3'"), "{facts:?}");
        assert!(
            facts.iter().any(|f| f.contains("앞 노드 'n1'")),
            "{facts:?}"
        );
        // The writer comes after the read: the read sees last run's memory.
        assert!(
            facts.iter().any(|f| f.contains("'n4'은(는) 이 노드 뒤에")),
            "{facts:?}"
        );
        assert!(
            facts.iter().any(|f| f.contains("빈 채로 계속")),
            "{facts:?}"
        );
        let lost = vec![node(
            1,
            NodeMode::Normal,
            "p",
            &[],
            "[오류] 응답 해석 실패: 출력 한도(max_tokens)에 닿아 답이 비었습니다.",
        )];
        let facts = diagnose(1, &lost, "claude-haiku-5-5", Lang::Ko);
        assert!(facts.iter().any(|f| f.contains("effort")), "{facts:?}");
        assert!(facts[0].contains("16000"), "{facts:?}");
        assert!(is_error_output("[건너뜀] x") && is_error_output(" [오류] x"));
        assert!(!is_error_output("좋은 답"));
        // What English nodes actually write.
        assert!(is_error_output("[error] request timed out."));
        assert!(is_error_output("[skipped] a linked earlier node failed."));
        let english = vec![
            node(1, NodeMode::Normal, "p", &[], "[error] HTTP 401: bad key"),
            node(
                2,
                NodeMode::Normal,
                "p",
                &[1],
                "[skipped] a linked earlier node failed.",
            ),
        ];
        assert_eq!(failed_above(2, &english), vec![1]);
    }

    #[test]
    fn a_result_from_outside_is_known_in_what_is_asked() {
        let mut web = node(
            1,
            NodeMode::WebSearch,
            "q",
            &[],
            "검색 결과 첫 줄입니다\n둘째 줄",
        );
        web.prev_output = Some("예전 검색 결과 줄".to_string());
        let own = node(2, NodeMode::Normal, "p", &[], "내가 쓴 답입니다");
        let mut marked = node(3, NodeMode::Template, "t", &[], "표시된 외부 글");
        marked.outside_output = true;
        let nodes = vec![web, own, marked];
        let all = crate::node::combined_results(&nodes);
        assert!(holds_outside_text(&all, &nodes), "all results");
        assert!(holds_outside_text("첫 줄입니다", &nodes), "a selection");
        assert!(
            holds_outside_text("## n1\n- 예전 검색 결과 줄", &nodes),
            "changes"
        );
        let told = changes_text(&nodes, None, None).expect("the result changed");
        assert!(told.contains("검색 결과 첫 줄입니다"), "{told}");
        assert!(holds_outside_text(&told, &nodes), "changes as told: {told}");
        assert!(
            holds_outside_text("표시된 외부 글", &nodes),
            "a marked node"
        );
        assert!(
            !holds_outside_text("내가 쓴 답입니다", &nodes[1..2]),
            "own text"
        );
        assert!(!holds_outside_text("내가 쓴 답입니다", &nodes));
        assert!(!holds_outside_text("  ", &nodes));
    }

    /// W9 (2026-11-25 evening): a number with 401 in it is not a refused key.
    #[test]
    fn a_status_code_is_not_part_of_a_number() {
        assert!(status_code("HTTP 401 Unauthorized", &["401"]));
        assert!(status_code("오류 401.", &["401"]));
        assert!(!status_code("입력 1,401 토큰", &["401"]));
        assert!(!status_code("0.403초 걸림", &["403"]));
        assert!(!status_code("4013", &["401"]));
    }
}
