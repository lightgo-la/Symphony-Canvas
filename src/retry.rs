//! One rule for what is tried again, and for how long something that still answers may take.
//!
//! The model calls, the agent, the map node, the speech services, the web and the knowledge
//! base each had a rule of their own (or none): a 503 in the seventh step of an agent threw
//! away six paid steps, and one 429 ended the indexing of a whole folder.

use crate::llm::LlmError;
use crate::run::JobError;
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// A server that asks to wait longer than this is not waited for inside a call: the node's own
/// retry, which lets others run meanwhile, takes over.
const LONGEST_WAIT: u64 = 120;

/// Error codes of a spent balance or limit (Anthropic answers a limit the person set with
/// 400, and the month's cap of its tier with 429 as others do): waiting does not bring them
/// back.
pub(crate) const SPENT_CODES: &[&str] = &[
    "billing_error",
    "credit_balance_exhausted",
    "enforced_spend_limit_reached",
    "insufficient_quota",
    "spend_limit_exceeded",
    "usage_limit_exceeded",
    "reached your API usage limits",
    "reached your specified API usage limits",
    "reached your specified workspace API usage limits",
    "Insufficient Balance",
];

/// Whether the body of an error says the balance or the spend limit is used up.
pub(crate) fn spent_up(body: &str) -> bool {
    SPENT_CODES.iter().any(|c| body.contains(c))
}

/// What the servers say of a key that is wrong or has run out. Google answers one with 400,
/// as it does a malformed request.
const WRONG_KEY: &[&str] = &[
    "API_KEY_INVALID",
    "API key not valid",
    "API key expired",
    "invalid_api_key",
    "invalid x-api-key",
];

/// Whether the body of an error says the key is wrong.
pub(crate) fn wrong_key(body: &str) -> bool {
    WRONG_KEY.iter().any(|c| body.contains(c))
}

/// Whether the app put its own hint before the server's words ("ElevenLabs가 … (…)").
pub(crate) fn hinted(body: &str) -> bool {
    let first = body.split(" (").next().unwrap_or("");
    first.chars().any(|c| ('가'..='힣').contains(&c))
}

/// Whether a status may pass by itself: too many requests, the server's own time-out, or its
/// own error.
pub(crate) fn passing_status(code: u16, body: &str) -> bool {
    match code {
        429 => !spent_up(body),
        408 | 500..=599 => true,
        _ => false,
    }
}

/// An error that knows whether it may pass.
pub(crate) trait Passing {
    /// `Some` when the same request may go through later, with the seconds the server said to
    /// wait. Not a time-out: the request may have been taken, and billed.
    fn passes(&self) -> Option<Option<u64>>;
}

impl Passing for LlmError {
    fn passes(&self) -> Option<Option<u64>> {
        match self {
            LlmError::Transport(_) => Some(None),
            LlmError::Throttled(code, body, secs) => {
                passing_status(*code, body).then_some(Some(*secs))
            }
            LlmError::Api(code, body) => passing_status(*code, body).then_some(None),
            LlmError::Spent(inner, _) => inner.passes(),
            _ => None,
        }
    }
}

impl Passing for JobError {
    fn passes(&self) -> Option<Option<u64>> {
        match self {
            JobError::Network(_) => Some(None),
            JobError::Throttled(code, body, secs) => {
                passing_status(*code, body).then_some(Some(*secs))
            }
            JobError::ApiStatus(code, body) => passing_status(*code, body).then_some(None),
            JobError::Spent(inner, _) | JobError::SpentPriced(inner, _, _) => inner.passes(),
            _ => None,
        }
    }
}

/// `call`, made again up to `more` times after a failure that may pass, while `going` says
/// somebody still wants it. `lost` sees each failure that was tried again (what it was billed
/// is in it).
pub(crate) fn again<T, E: Passing>(
    more: u32,
    going: &dyn Fn() -> bool,
    call: impl FnMut() -> Result<T, E>,
    lost: impl FnMut(&E),
) -> Result<T, E> {
    again_within(LONGEST_WAIT, more, going, call, lost)
}

/// `again`, for work that has nobody else to take it up later: a wait of up to `longest`
/// seconds is sat out.
pub(crate) fn again_within<T, E: Passing>(
    longest: u64,
    more: u32,
    going: &dyn Fn() -> bool,
    mut call: impl FnMut() -> Result<T, E>,
    mut lost: impl FnMut(&E),
) -> Result<T, E> {
    let mut tries = 0;
    loop {
        let e = match call() {
            Ok(v) => return Ok(v),
            Err(e) => e,
        };
        let Some(asked) = e.passes() else {
            return Err(e);
        };
        tries += 1;
        if tries > more || asked.is_some_and(|s| s > longest) {
            return Err(e);
        }
        // `wait_before` never waits longer than a node's own retry: the rest is added.
        let rest = asked.unwrap_or(0).saturating_sub(LONGEST_WAIT);
        if !wait(wait_before(tries, asked) + Duration::from_secs(rest), going) {
            return Err(e);
        }
        lost(&e);
    }
}

/// The wait before the `n`th try in a row (1 = the first): what the server asked, or 2, 4, 8 …
/// seconds, spread a little so that calls that failed together do not come back together.
pub(crate) fn wait_before(n: u32, asked: Option<u64>) -> Duration {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::from(d.subsec_nanos()));
    let wait = crate::runctl::retry_delay(n, asked, seed);
    // Tests do not sit through the waits nobody asked for, but where a provider is measured.
    #[cfg(test)]
    if asked.is_none() && crate::flow::MOST.load(Ordering::Relaxed) == 0 {
        return wait / 50;
    }
    wait
}

/// Sleeps `wait` in short steps; false as soon as nobody wants it any more.
pub(crate) fn wait(wait: Duration, going: &dyn Fn() -> bool) -> bool {
    let until = Instant::now() + wait;
    loop {
        if !going() {
            return false;
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return true;
        }
        std::thread::sleep(left.min(Duration::from_millis(50)));
    }
}

/// Seconds an error's body says to wait when no `Retry-After` header did: Gemini's
/// `RetryInfo` (`"retryDelay": "34s"`), OpenAI's "Please try again in 1.2s".
pub(crate) fn wait_in_body(raw: &str) -> Option<u64> {
    let v: serde_json::Value = serde_json::from_str(raw).ok()?;
    let err = if v.is_array() {
        &v[0]["error"]
    } else {
        &v["error"]
    };
    let told = err["details"]
        .as_array()
        .and_then(|d| d.iter().find_map(|d| d["retryDelay"].as_str()));
    if let Some(told) = told {
        return seconds_of(told);
    }
    let msg = err["message"].as_str()?;
    let at = msg.to_ascii_lowercase().find("try again in ")? + "try again in ".len();
    seconds_of(msg.get(at..)?)
}

/// The seconds of "34s", "1.2s", "350ms", "6m0s" or "20 seconds" at the start of `text`,
/// rounded up, at least one.
fn seconds_of(text: &str) -> Option<u64> {
    let mut rest = text;
    let mut secs = 0.0;
    let mut any = false;
    loop {
        let t = rest.trim_start();
        let digits = t
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(t.len());
        let Ok(n) = t[..digits].parse::<f64>() else {
            break;
        };
        let t = t[digits..].trim_start();
        let word = t
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(t.len());
        let unit = match t[..word].to_ascii_lowercase().as_str() {
            "ms" | "millisecond" | "milliseconds" => 0.001,
            "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
            "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
            "h" | "hour" | "hours" => 3600.0,
            _ => break,
        };
        secs += n * unit;
        any = true;
        rest = &t[word..];
    }
    any.then(|| (secs.ceil() as u64).max(1))
}

// ── How long a job that still answers may take ──────────────────────

/// When a job's answer last said anything (a piece of text, or only that it is thinking).
#[derive(Default)]
pub(crate) struct Heard(AtomicU64);

/// The most a job that keeps answering may take: five times its limit, at least 20 minutes and
/// at most an hour.
const STILL_TALKING: u32 = 5;
const TALK_LEAST: Duration = Duration::from_secs(20 * 60);
const TALK_MOST: Duration = Duration::from_secs(60 * 60);

fn since_start() -> u64 {
    static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
    START.elapsed().as_millis() as u64 + 1
}

impl Heard {
    pub(crate) fn new() -> Arc<Heard> {
        Arc::default()
    }

    fn note(&self) {
        self.0.store(since_start(), Ordering::Relaxed);
    }

    /// How long it has been silent; None when it has not said anything yet.
    fn silent(&self) -> Option<Duration> {
        match self.0.load(Ordering::Relaxed) {
            0 => None,
            at => Some(Duration::from_millis(since_start().saturating_sub(at))),
        }
    }
}

thread_local! {
    /// Where this thread's news goes.
    static NEWS: RefCell<Option<Arc<Heard>>> = const { RefCell::new(None) };
}

/// From here on, `news` on this thread is `heard`'s.
pub(crate) fn listen(heard: &Arc<Heard>) {
    NEWS.with(|n| *n.borrow_mut() = Some(Arc::clone(heard)));
}

/// Where this thread's news goes: for the threads that do a part of its work.
pub(crate) fn heard() -> Option<Arc<Heard>> {
    NEWS.with(|n| n.borrow().clone())
}

/// A piece of an answer came in on this thread.
pub(crate) fn news() {
    NEWS.with(|n| {
        if let Some(h) = n.borrow().as_ref() {
            h.note();
        }
    });
}

/// Whether a job started at `started` is out of its time: `limit` from its start, or, when it
/// answers in pieces, `limit` since the last one. Counted from the start, an answer that was
/// still being written after four minutes was cut off, thrown away and paid for again.
pub(crate) fn out_of_time(started: Instant, limit: Duration, heard: Option<&Arc<Heard>>) -> bool {
    let span = started.elapsed();
    if span <= limit {
        return false;
    }
    match heard.and_then(|h| h.silent()) {
        Some(silent) => {
            let most = (limit * STILL_TALKING)
                .clamp(TALK_LEAST, TALK_MOST)
                .max(limit);
            silent > limit || span > most
        }
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_are_read_from_error_bodies() {
        let gemini = r#"{"error":{"code":429,"message":"Quota","details":[
            {"@type":"type.googleapis.com/google.rpc.Help"},
            {"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"34.07s"}]}}"#;
        assert_eq!(wait_in_body(gemini), Some(35));
        assert_eq!(wait_in_body(&format!("[{gemini}]")), Some(35));
        for (said, secs) in [
            ("Rate limit reached. Please try again in 1.2s. Visit", 2),
            ("Please try again in 350ms.", 1),
            ("Please try again in 6m0s.", 360),
            ("please Try Again In 20 seconds", 20),
            ("Please try again in 1h2m3s", 3723),
        ] {
            let body = serde_json::json!({"error": {"message": said}}).to_string();
            assert_eq!(wait_in_body(&body), Some(secs), "{said}");
        }
        for body in [
            "",
            "<html>",
            r#"{"error":{"message":"Please try again later"}}"#,
        ] {
            assert_eq!(wait_in_body(body), None, "{body}");
        }
    }

    #[test]
    fn only_what_may_pass_is_tried_again() {
        let tried = |e: LlmError, more| {
            let mut calls = 0;
            let mut lost = 0;
            let out: Result<(), LlmError> = again(
                more,
                &|| true,
                || {
                    calls += 1;
                    Err(e.clone())
                },
                |_| lost += 1,
            );
            assert_eq!(out, Err(e.clone()));
            assert_eq!(lost, calls - 1, "a failure is counted once");
            calls
        };
        let used = crate::llm::Usage::default();
        assert_eq!(tried(LlmError::Api(503, "busy".into()), 2), 3);
        assert_eq!(tried(LlmError::Transport("cut".into()), 1), 2);
        assert_eq!(tried(LlmError::Throttled(429, "slow".into(), 1), 2), 3);
        let billed = LlmError::Spent(Box::new(LlmError::Api(500, "x".into())), used);
        assert_eq!(tried(billed, 2), 3);
        // Not worth another call: spent, refused, perhaps billed already, or a long wait.
        for e in [
            LlmError::Api(429, "insufficient_quota".into()),
            // The month's cap of the key's tier, as documented: a rate limit by its type.
            LlmError::Api(
                429,
                r#"{"type":"error","error":{"type":"rate_limit_error","message":"You have reached your API usage limits: your organization has crossed its monthly API usage threshold.","details":{"error_code":"enforced_spend_limit_reached"}}}"#.into(),
            ),
            LlmError::Api(
                429,
                "You have reached your specified workspace API usage limits.".into(),
            ),
            LlmError::Api(400, "bad".into()),
            LlmError::Timeout,
            LlmError::Refused("no".into()),
            LlmError::Throttled(429, "slow".into(), 3600),
        ] {
            assert_eq!(tried(e.clone(), 2), 1, "{e:?}");
        }
    }

    /// 12-31: a wrong Google key is a 400: it read "server error 400: {…" and no fallback
    /// took over.
    #[test]
    fn a_wrong_key_is_said_and_another_provider_takes_over() {
        let body = r#"{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT","details":[{"reason":"API_KEY_INVALID"}]}}"#;
        for e in [
            JobError::ApiStatus(400, body.into()),
            JobError::ApiStatus(401, "invalid x-api-key".into()),
        ] {
            assert!(e.falls_back() && e.passes().is_none() && !e.is_retryable());
            let said = e.display(crate::i18n::Lang::Ko);
            assert!(said.starts_with("API 키가 맞지 않습니다"), "{said}");
        }
        // A hint of the app's own says more, with the server's words.
        let own = JobError::ApiStatus(401, "RTZR 키를 확인하세요 (invalid_api_key: no)".into());
        let said = own.display(crate::i18n::Lang::Ko);
        assert!(
            said.contains("RTZR 키를") && said.contains("invalid_api_key"),
            "{said}"
        );
        let other = JobError::ApiStatus(400, "messages: too long".into());
        assert!(!other.falls_back());
        assert!(other.display(crate::i18n::Lang::Ko).contains("400"));
    }

    #[test]
    fn a_wait_ends_when_nobody_wants_it() {
        let start = Instant::now();
        assert!(!wait(Duration::from_secs(30), &|| start.elapsed()
            < Duration::from_millis(60)));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    /// A8: a job that still answers is not out of time; a silent one is, and so is one that
    /// would talk for ever.
    #[test]
    fn an_answer_still_coming_is_not_out_of_time() {
        let ago = |s| Instant::now().checked_sub(Duration::from_secs(s)).unwrap();
        let limit = Duration::from_secs(1);
        let heard = Heard::new();
        assert!(!out_of_time(ago(0), limit, Some(&heard)));
        assert!(out_of_time(ago(5), limit, None));
        assert!(out_of_time(ago(5), limit, Some(&heard)), "nothing came");
        listen(&heard);
        news();
        assert!(!out_of_time(ago(5), limit, Some(&heard)));
        assert!(out_of_time(ago(1300), limit, Some(&heard)), "past the most");
        std::thread::sleep(Duration::from_millis(30));
        assert!(out_of_time(ago(5), Duration::from_millis(10), Some(&heard)));
    }
}
