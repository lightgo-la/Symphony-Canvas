//! Token prices (USD per million tokens) for the cost estimates on cards and run summaries.
//!
//! Prices change, so this is a dated table, not a bill: it was checked against the
//! providers' pricing pages on [`CHECKED`]. A model without an entry (Meta Muse, a model
//! on this PC, anything typed by hand) shows its tokens and "—" for cost, never a guess.

use chrono::{DateTime, Datelike, TimeZone, Timelike, Utc, Weekday};

use crate::llm::Usage;

/// The date the table below was checked.
pub const CHECKED: &str = "2026-12-23";

/// Price of one model, USD per million tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rate {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
}

impl Rate {
    /// Claude-style rate: cache writes cost 1.25x input, reads `read_share` of input.
    fn claude(input: f64, output: f64, read_share: f64) -> Self {
        Self {
            input,
            output,
            cache_read: input * read_share,
            cache_write: input * 1.25,
        }
    }

    /// OpenAI-style rate: cached input at its own price, a cache write (the default 30-minute
    /// lifetime) at 1.25 times the input; a prompt over 272K tokens costs twice the input and
    /// cache prices and 1.5 times the output for the whole request.
    fn openai(input: f64, output: f64, cached: f64, prompt_tokens: u64) -> Self {
        let long = prompt_tokens > 272_000;
        let (i, o) = if long { (2.0, 1.5) } else { (1.0, 1.0) };
        Self {
            input: input * i,
            output: output * o,
            cache_read: cached * i,
            cache_write: input * 1.25 * i,
        }
    }

    /// Gemini 4 rate: cached input at a twentieth of the input price. From 2027-01-12 what
    /// it writes to its cache costs 1.25 times the input. The answer does not say how much
    /// that was, so all input not read from the cache counts as written (the expensive side).
    fn gemini4(input: f64, output: f64, at: DateTime<Utc>) -> Self {
        let written = if at >= utc(2027, 1, 12) { 1.25 } else { 1.0 };
        Self {
            input: input * written,
            output,
            cache_read: input * 0.05,
            cache_write: input * written,
        }
    }

    /// Gemini-style rate: cached input at a tenth of the input price, no write charge.
    fn gemini(input: f64, output: f64) -> Self {
        Self {
            input,
            output,
            cache_read: input * 0.10,
            cache_write: input,
        }
    }
}

type Own = std::collections::HashMap<String, Rate>;

#[cfg(not(test))]
static OWN: std::sync::RwLock<Option<Own>> = std::sync::RwLock::new(None);
// The tests run side by side: each has prices of its own.
#[cfg(test)]
thread_local! {
    static OWN: std::cell::RefCell<Option<Own>> = const { std::cell::RefCell::new(None) };
}

/// Takes the prices the person typed in, which come before the table's. One left at nothing
/// for both is not filled in yet: a budget would have let such a model spend without end.
pub(crate) fn set_own(prices: &[crate::modelpick::ModelPrice]) {
    let filled = (prices.iter()).filter(|p| p.input > 0.0 || p.output > 0.0);
    let own: Own = filled
        .map(|p| {
            let rate = Rate {
                input: p.input,
                output: p.output,
                cache_read: p.input,
                cache_write: p.input,
            };
            (p.model.trim().to_string(), rate)
        })
        .collect();
    #[cfg(not(test))]
    if let Ok(mut now) = OWN.write() {
        *now = Some(own);
    }
    #[cfg(test)]
    OWN.with(|now| *now.borrow_mut() = Some(own));
}

fn own(model: &str) -> Option<Rate> {
    #[cfg(not(test))]
    let rate = OWN.read().ok()?.as_ref()?.get(model).copied();
    #[cfg(test)]
    let rate = OWN.with(|now| now.borrow().as_ref()?.get(model).copied());
    rate
}

/// Rate of `model` for a call made at `at` whose prompt had `prompt_tokens` tokens. A
/// prompt-size threshold here must be one of `llm::LONG_PROMPT` (summed usage keeps its
/// calls apart only at those sizes).
pub fn rate(model: &str, prompt_tokens: u64, at: DateTime<Utc>) -> Option<Rate> {
    let model = model.trim();
    if let Some(own) = own(model) {
        return Some(own);
    }
    Some(match model {
        // Claude (platform.claude.com pricing). Cache reads: 2.5% on Fable/Mythos 5.1 and
        // 5.2, 5% on Opus/Sonnet 5.5 and 5.6, 10% elsewhere.
        "claude-fable-5-2" | "claude-mythos-5-2" => Rate::claude(8.0, 40.0, 0.025),
        "claude-fable-5-1" | "claude-mythos-5-1" => Rate::claude(10.0, 50.0, 0.025),
        "claude-fable-5" | "claude-mythos-5" => Rate::claude(10.0, 50.0, 0.10),
        "claude-opus-5-6" | "claude-opus-5-5" => Rate::claude(4.0, 20.0, 0.05),
        "claude-sonnet-5-6" | "claude-sonnet-5-5" => Rate::claude(2.0, 10.0, 0.05),
        // Haiku 5.5 is priced by prompt size: over 100K tokens costs five times as much.
        "claude-haiku-5-5" if prompt_tokens > 100_000 => Rate::claude(0.50, 2.50, 0.10),
        "claude-haiku-5-5" => Rate::claude(0.10, 0.50, 0.10),
        "claude-opus-5" | "claude-opus-4-8" | "claude-opus-4-7" | "claude-opus-4-6"
        | "claude-opus-4-5" => Rate::claude(5.0, 25.0, 0.10),
        "claude-sonnet-5" => Rate::claude(2.0, 10.0, 0.10),
        // Sonnet 4.5 left the API on 2026-11-30 (kept for the records of older runs).
        "claude-sonnet-4-6" | "claude-sonnet-4-5" => Rate::claude(3.0, 15.0, 0.10),
        "claude-haiku-4-5" => Rate::claude(1.0, 5.0, 0.10),
        // DeepSeek (api-docs.deepseek.com pricing): half price off-peak. The retired
        // `deepseek-v4-flash*` names are still served and billed as deepseek-flash.
        "deepseek-flash" | "deepseek-v4-flash" | "deepseek-v4-flash-vision-exp" => {
            let half = if deepseek_peak(at) { 1.0 } else { 0.5 };
            Rate {
                input: 0.30 * half,
                output: 1.20 * half,
                cache_read: 0.006 * half,
                cache_write: 0.30 * half,
            }
        }
        "deepseek-v4-pro" => {
            let half = if deepseek_peak(at) { 1.0 } else { 0.5 };
            Rate {
                input: 1.32 * half,
                output: 3.96 * half,
                cache_read: 0.044 * half,
                cache_write: 1.32 * half,
            }
        }
        // OpenAI (developers.openai.com pricing, standard tier).
        "gpt-6.3-astra" | "gpt-6.2-astra" => Rate::openai(8.0, 40.0, 0.40, prompt_tokens),
        "gpt-6-astra" => Rate::openai(10.0, 50.0, 1.0, prompt_tokens),
        "gpt-6.2-sol" | "gpt-6.1-sol" => Rate::openai(2.0, 10.0, 0.10, prompt_tokens),
        "gpt-6-sol" => Rate::openai(2.0, 10.0, 0.20, prompt_tokens),
        "gpt-6.1-terra" => Rate::openai(1.0, 5.0, 0.05, prompt_tokens),
        "gpt-6-luna" => Rate::openai(0.10, 0.50, 0.01, prompt_tokens),
        // Gemini (aistudio.google.com pricing, standard tier). 4 Argon and 4 Carbon doubled on
        // 2026-12-01, and Carbon answers for Argon since 2026-12-15; Gemini 3 has cached input
        // at a tenth and no write charge, and 3.6/3.8 Flash double on 2027-01-01.
        "gemini-4-argon" if at < utc(2026, 12, 1) => Rate::gemini(2.0, 10.0),
        "gemini-4-carbon" if at < utc(2026, 12, 1) => Rate::gemini4(2.0, 10.0, at),
        "gemini-4-carbon" | "gemini-4-argon" => Rate::gemini4(4.0, 20.0, at),
        "gemini-4-neon" => Rate::gemini4(3.0, 15.0, at),
        "gemini-helium" | "gemini-4-hydrogen" => Rate::gemini4(1.50, 7.50, at),
        "gemini-3.8-flash" | "gemini-3.6-flash" => {
            if at >= utc(2027, 1, 1) {
                Rate::gemini(1.50, 7.50)
            } else {
                Rate::gemini(0.75, 3.75)
            }
        }
        "gemini-3.5-flash-lite" => Rate::gemini(0.30, 2.50),
        "gemini-3.1-flash-lite" => Rate::gemini(0.25, 1.50),
        // Speech: text in, audio out. Twice the price from 2027.
        "gemini-3.8-flash-lite-tts" if at < utc(2027, 1, 1) => Rate::gemini(0.50, 6.0),
        "gemini-3.8-flash-lite-tts" => Rate::gemini(1.0, 12.0),
        "gemini-3.8-flash-tts" if at < utc(2027, 1, 1) => Rate::gemini(0.50, 9.0),
        "gemini-3.8-flash-tts" => Rate::gemini(1.0, 18.0),
        // Transcripts: audio in, text out.
        "gemini-transcribe-1" => Rate::gemini(1.25, 7.50),
        // 3.1 Pro (preview) is priced by prompt size: over 200K tokens costs more.
        "gemini-3.1-pro-preview" if prompt_tokens > 200_000 => Rate::gemini(4.0, 18.0),
        "gemini-3.1-pro-preview" => Rate::gemini(2.0, 12.0),
        _ => return None,
    })
}

/// Estimated USD cost of `usage` on `model`, or None when the model has no known price.
pub fn cost(model: &str, usage: &Usage, at: DateTime<Utc>) -> Option<f64> {
    // An unknown model has no price, used or not.
    rate(model, 0, at)?;
    // A prompt-size tier is decided per request: each range of prompt sizes the calls
    // fell in (`Usage::tier_parts`) at its own rate. Within one range every call is priced
    // alike, so its average stands for each of them.
    let mut per_million = 0.0;
    for part in usage.tier_parts() {
        let r = rate(model, part.prompt() / part.calls.max(1), at)?;
        per_million += part.input as f64 * r.input
            + part.cache_read as f64 * r.cache_read
            + part.cache_write as f64 * r.cache_write
            + part.output as f64 * r.output;
    }
    Some(per_million / 1_000_000.0 + usage.searches as f64 * search_fee(model))
}

/// USD per million audio input tokens, for a model whose pricing page gives audio its own
/// input price (checked 2026-12-23; Gemini 4, 3.8/3.6 Flash, 3.5 Flash-Lite and 3.1 Pro
/// price audio as text). None: audio costs what text costs.
pub fn audio_input(model: &str, _at: DateTime<Utc>) -> Option<f64> {
    match model.trim() {
        "gemini-3.1-flash-lite" => Some(0.50),
        _ => None,
    }
}

/// `cost`, with `audio` of the input tokens not served from a cache at the model's audio
/// price where it has one (a transcript priced audio as text: half of 3.1 Flash-Lite's).
pub fn cost_with_audio(model: &str, usage: &Usage, audio: u64, at: DateTime<Utc>) -> Option<f64> {
    let base = cost(model, usage, at)?;
    let Some(per_million) = audio_input(model, at) else {
        return Some(base);
    };
    let text = rate(model, usage.prompt() / usage.calls.max(1), at)?.input;
    Some(base + audio.min(usage.input) as f64 * (per_million - text) / 1_000_000.0)
}

/// USD for one web search the provider runs itself: Claude's web search tool $10 per
/// 1,000 searches; Gemini 3 grounding with Google Search $14 per 1,000 queries (its monthly
/// free allowance is not counted, so this errs on the expensive side). Left out, a cheap
/// model's search node showed a fraction of its bill.
pub fn search_fee(model: &str) -> f64 {
    if model.starts_with("claude-") {
        10.0 / 1000.0
    } else if model.starts_with("gemini-") {
        14.0 / 1000.0
    } else {
        0.0
    }
}

/// DeepSeek's peak hours: weekdays 01:00-04:00 and 06:00-10:00 UTC (Chinese public holidays
/// are off-peak too, which this does not know about, so it errs on the expensive side).
pub fn deepseek_peak(at: DateTime<Utc>) -> bool {
    let weekday = !matches!(at.weekday(), Weekday::Sat | Weekday::Sun);
    let h = at.hour();
    weekday && ((1..4).contains(&h) || (6..10).contains(&h))
}

fn utc(y: i32, m: u32, d: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(y, m, d, 0, 0, 0)
        .single()
        .unwrap_or_default()
}

/// "1,234→567 tok" (input including cache → output).
pub fn format_tokens(usage: &Usage) -> String {
    format!(
        "{}→{} tok",
        group_digits(usage.prompt()),
        group_digits(usage.output)
    )
}

/// "$0.0123", "<$0.0001", or "—" without a price.
pub fn format_cost(cost: Option<f64>) -> String {
    match cost {
        None => "—".to_string(),
        Some(c) if c > 0.0 && c < 0.0001 => "<$0.0001".to_string(),
        // The sum of nothing is -0.0, and was written so.
        Some(0.0) => "$0.0000".to_string(),
        Some(c) if c < 1.0 => format!("${c:.4}"),
        Some(c) => format!("${c:.2}"),
    }
}

fn group_digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i32, m: u32, d: u32, h: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, m, d, h, 0, 0).single().unwrap()
    }

    fn usage(input: u64, output: u64) -> Usage {
        Usage {
            input,
            output,
            ..Usage::default()
        }
    }

    /// L7 (2026-11-25): searches a provider ran itself are on the bill.
    #[test]
    fn built_in_searches_are_billed() {
        let at = at(2026, 11, 3, 0);
        let plain = Usage {
            output: 1_000,
            calls: 1,
            ..Usage::default()
        };
        let searched = Usage {
            searches: 5,
            ..plain
        };
        let fee = |m: &str| cost(m, &searched, at).unwrap() - cost(m, &plain, at).unwrap();
        assert!((fee("claude-haiku-5-5") - 0.05).abs() < 1e-9);
        assert!((fee("gemini-3.1-flash-lite") - 0.07).abs() < 1e-9);
        let mut sum = Usage::default();
        sum.add(&searched);
        sum.add(&searched);
        assert_eq!(sum.searches, 10);
    }

    #[test]
    fn claude_cost_counts_cache_reads_and_writes_apart() {
        let u = Usage {
            input: 1_000_000,
            cache_read: 1_000_000,
            cache_write: 1_000_000,
            output: 1_000_000,
            reasoning: 0,
            calls: 1,
            searches: 0,
            long: Default::default(),
            audio_ms: 0,
            cut: 0,
        };
        // Opus 5.5: 4 + 0.20 (5% read) + 5 (1.25x write) + 20.
        let c = cost("claude-opus-5-5", &u, at(2026, 11, 3, 0)).unwrap();
        assert!((c - 29.2).abs() < 1e-9, "{c}");
    }

    #[test]
    fn haiku_55_long_prompts_cost_five_times() {
        let short = cost("claude-haiku-5-5", &usage(100_000, 0), at(2026, 11, 3, 0)).unwrap();
        let long = cost("claude-haiku-5-5", &usage(100_001, 0), at(2026, 11, 3, 0)).unwrap();
        assert!((short - 0.01).abs() < 1e-9);
        assert!(long > short * 4.9);
    }

    /// Peak is weekdays 01-04 and 06-10 UTC; everything else, weekends included, is half.
    #[test]
    fn deepseek_is_half_price_off_peak() {
        let tue_peak = at(2026, 11, 3, 2);
        let tue_off = at(2026, 11, 3, 5);
        let sat = at(2026, 11, 7, 2);
        assert!(deepseek_peak(tue_peak));
        assert!(!deepseek_peak(tue_off));
        assert!(!deepseek_peak(sat));
        assert!(deepseek_peak(at(2026, 11, 3, 9)) && !deepseek_peak(at(2026, 11, 3, 10)));
        let u = usage(1_000_000, 1_000_000);
        assert!((cost("deepseek-flash", &u, tue_peak).unwrap() - 1.50).abs() < 1e-9);
        assert!((cost("deepseek-flash", &u, sat).unwrap() - 0.75).abs() < 1e-9);
    }

    #[test]
    fn gemini_prices_change_on_their_dates() {
        let u = usage(1_000_000, 0);
        assert_eq!(cost("gemini-4-argon", &u, at(2026, 11, 30, 23)), Some(2.0));
        assert_eq!(cost("gemini-4-argon", &u, at(2026, 12, 1, 0)), Some(4.0));
        assert_eq!(
            cost("gemini-3.8-flash", &u, at(2026, 12, 31, 23)),
            Some(0.75)
        );
        assert_eq!(cost("gemini-3.8-flash", &u, at(2027, 1, 1, 0)), Some(1.50));
        // Cached input at a tenth; 3.1 Pro by prompt size.
        let cached = Usage {
            cache_read: 1_000_000,
            ..Default::default()
        };
        let read = cost("gemini-3.8-flash", &cached, at(2026, 11, 12, 0)).unwrap();
        assert!((read - 0.075).abs() < 1e-12, "{read}");
        assert_eq!(
            cost("gemini-3.5-flash-lite", &u, at(2026, 11, 12, 0)),
            Some(0.30)
        );
        assert_eq!(
            cost("gemini-3.1-pro-preview", &u, at(2026, 11, 12, 0)),
            Some(4.0)
        );
        assert_eq!(
            cost(
                "gemini-3.1-pro-preview",
                &usage(100_000, 0),
                at(2026, 11, 12, 0)
            ),
            Some(0.2)
        );
        // OpenAI: cached input apart, and the long-prompt tier past 272K tokens.
        let terra = Usage {
            input: 900_000,
            cache_read: 100_000,
            output: 1_000_000,
            calls: 1,
            ..Default::default()
        };
        let long = cost("gpt-6.1-terra", &terra, at(2026, 11, 12, 0)).unwrap();
        assert!(
            (long - (0.9 * 2.0 + 0.1 * 0.10 + 1.0 * 7.5)).abs() < 1e-9,
            "{long}"
        );
        let short = cost(
            "gpt-6.1-terra",
            &usage(100_000, 100_000),
            at(2026, 11, 12, 0),
        )
        .unwrap();
        assert!((short - (0.1 * 1.0 + 0.1 * 5.0)).abs() < 1e-9, "{short}");
        // A cache write (the default 30 minutes) at 1.25 times the input.
        let written = Usage {
            cache_write: 100_000,
            calls: 1,
            ..Default::default()
        };
        let w = cost("gpt-6.1-terra", &written, at(2026, 11, 12, 0)).unwrap();
        assert!((w - 0.125).abs() < 1e-9, "{w}");
        // Claude Fable 5.2 (new) and the 4.5 models still served.
        assert_eq!(cost("claude-fable-5-2", &u, at(2026, 11, 12, 0)), Some(8.0));
        assert_eq!(
            cost("claude-sonnet-4-5", &u, at(2026, 11, 12, 0)),
            Some(3.0)
        );
    }

    /// Every model a picker offers has a price, but Meta's, Gnani's and this PC's.
    #[test]
    fn every_model_offered_has_a_price() {
        use crate::store::Provider;
        for p in [
            Provider::Claude,
            Provider::Gemini,
            Provider::OpenAi,
            Provider::DeepSeek,
        ] {
            for m in p.models() {
                assert!(rate(m, 0, at(2026, 12, 23, 0)).is_some(), "{m}");
            }
        }
    }

    /// The models of December 2026, from the providers' pricing pages.
    #[test]
    fn december_models_at_their_prices() {
        let now = at(2026, 12, 23, 0);
        for (model, input, output, read) in [
            ("claude-opus-5-6", 4.0, 20.0, 0.20),
            ("claude-sonnet-5-6", 2.0, 10.0, 0.10),
            ("claude-mythos-5-2", 8.0, 40.0, 0.20),
            ("gpt-6.3-astra", 8.0, 40.0, 0.40),
            ("gpt-6.2-sol", 2.0, 10.0, 0.10),
            ("gemini-4-carbon", 4.0, 20.0, 0.20),
            ("gemini-4-neon", 3.0, 15.0, 0.15),
            ("gemini-helium", 1.5, 7.5, 0.075),
        ] {
            let r = rate(model, 1_000, now).unwrap();
            assert!((r.input - input).abs() < 1e-9, "{model} {r:?}");
            assert!((r.output - output).abs() < 1e-9, "{model} {r:?}");
            assert!((r.cache_read - read).abs() < 1e-9, "{model} {r:?}");
        }
        // Gemini 4's cache writes are billed from 2027-01-12; its reads stay as they are.
        let r = rate("gemini-helium", 1_000, at(2027, 1, 12, 0)).unwrap();
        assert!((r.input - 1.875).abs() < 1e-9 && (r.cache_read - 0.075).abs() < 1e-9);
        let before = rate("gemini-helium", 1_000, at(2027, 1, 11, 23)).unwrap();
        assert!((before.input - 1.5).abs() < 1e-9);
    }

    /// What the person typed in comes before the table; a price not filled in is none.
    #[test]
    fn prices_typed_in_are_used_first() {
        let price = |model: &str, input, output| crate::modelpick::ModelPrice {
            model: model.into(),
            input,
            output,
        };
        let u = usage(1_000_000, 1_000_000);
        let now = at(2026, 12, 23, 0);
        set_own(&[
            price(" muse-spark-1.3 ", 1.0, 3.0),
            price("claude-sonnet-5-6", 1.0, 1.0),
            price("my-proxy-model", 0.0, 0.0),
        ]);
        assert_eq!(cost("muse-spark-1.3", &u, now), Some(4.0));
        assert_eq!(cost("claude-sonnet-5-6", &u, now), Some(2.0));
        assert_eq!(cost("my-proxy-model", &u, now), None);
        set_own(&[]);
        assert_eq!(cost("muse-spark-1.3", &u, now), None);
        assert_eq!(cost("claude-sonnet-5-6", &u, now), Some(12.0));
    }

    /// No entry, no number: unknown models never get an invented price.
    #[test]
    fn unknown_models_have_no_cost() {
        let u = usage(10, 10);
        for model in ["muse-spark-1.3", "llama3.2:3b", "my-proxy-model", ""] {
            assert_eq!(cost(model, &u, at(2026, 11, 3, 0)), None, "{model}");
        }
        assert_eq!(format_cost(None), "—");
    }

    #[test]
    fn formats_are_readable() {
        assert_eq!(
            format_tokens(&Usage {
                input: 1000,
                cache_read: 234,
                output: 56,
                ..Usage::default()
            }),
            "1,234→56 tok"
        );
        assert_eq!(format_cost(Some(0.00001)), "<$0.0001");
        assert_eq!(format_cost(Some(0.01234)), "$0.0123");
        assert_eq!(format_cost(Some(12.345)), "$12.35");
        assert_eq!(format_cost(Some(0.0)), "$0.0000");
    }
}
