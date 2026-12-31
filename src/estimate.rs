//! What a batch will roughly cost before it starts: input tokens from the text each paid
//! node will be sent, output tokens from what the same node answered in earlier runs (a
//! fixed guess when there is no record), prices from `pricing`. A model without a known
//! price adds tokens but no money, and the result says so instead of pretending. `ahead`
//! works out what each node sends.

use std::collections::HashMap;

use crate::llm::Usage;
use crate::runctl::{RunNode, RunRecord};

/// Output tokens assumed for a call nobody has a record of.
pub const OUTPUT_GUESS: u64 = 500;

/// Tokens a text will roughly take: about four characters per token for ASCII, about one
/// per character for Korean and the like (both lean high rather than low).
pub fn rough_tokens(text: &str) -> u64 {
    let (ascii, other) = text.chars().fold((0u64, 0u64), |(a, o), c| {
        if c.is_ascii() { (a + 1, o) } else { (a, o + 1) }
    });
    ascii.div_ceil(4) + other
}

/// Tokens a request will roughly be sent as.
pub fn rough_input(req: &crate::llm::LlmRequest) -> u64 {
    rough_tokens(&req.system)
        + rough_tokens(&req.prompt)
        + req
            .context
            .iter()
            .map(|b| rough_tokens(&b.text))
            .sum::<u64>()
}

/// Characters a token of `rough_tokens` stands for in these texts.
pub fn chars_a_token<'a>(texts: impl Iterator<Item = &'a str>) -> f64 {
    let (chars, tokens) = texts.fold((0, 0), |(chars, tokens), text| {
        (chars + text.chars().count(), tokens + rough_tokens(text))
    });
    if tokens == 0 {
        1.0
    } else {
        chars as f64 / tokens as f64
    }
}

/// What the nodes used in earlier runs, by node: read through once for a whole canvas.
#[derive(Default)]
pub struct Past<'a>(HashMap<usize, Vec<&'a RunNode>>);

impl<'a> Past<'a> {
    pub fn of<R: std::borrow::Borrow<RunRecord>>(records: &'a [R]) -> Past<'a> {
        let mut by_id: HashMap<usize, Vec<&RunNode>> = HashMap::new();
        for n in records.iter().flat_map(|r| r.borrow().nodes.iter()) {
            if n.ok && !n.reused && n.usage.is_some() {
                by_id.entry(n.id).or_default().push(n);
            }
        }
        Past(by_id)
    }

    /// The runs of the node: the same id and title.
    fn runs(&self, id: usize, title: &str) -> impl Iterator<Item = (Usage, Option<f64>)> {
        let its = self.0.get(&id).map_or(&[][..], Vec::as_slice);
        its.iter()
            .filter(move |n| n.title == title)
            .filter_map(|n| n.usage.map(|u| (u, n.cost)))
    }

    /// The middle of what the node answered, per call.
    pub fn output(&self, id: usize, title: &str) -> Option<u64> {
        let mut seen: Vec<u64> = self
            .runs(id, title)
            .map(|(u, _)| u.output / u.calls.max(1))
            .filter(|o| *o > 0)
            .collect();
        seen.sort_unstable();
        seen.get(seen.len() / 2).copied()
    }

    /// What the middle one of the node's runs used in all, and what it cost.
    pub fn run(&self, id: usize, title: &str) -> Option<(Usage, Option<f64>)> {
        let mut seen: Vec<(Usage, Option<f64>)> = self
            .runs(id, title)
            .filter(|(u, _)| u.prompt() + u.output > 0)
            .collect();
        seen.sort_by_key(|(u, _)| u.prompt() + u.output);
        seen.get(seen.len() / 2).copied()
    }
}

/// One paid node's share.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeGuess {
    pub id: usize,
    pub model: String,
    /// Calls it makes (a map node: one per item).
    pub calls: u64,
    pub input: u64,
    pub output: u64,
    /// The part of `input` that the text there now does not show: files, what a search
    /// finds, answers still to come.
    pub unseen: u64,
    /// Web searches of the provider's own, billed apart.
    pub searches: u64,
    /// Input tokens counted by the provider rather than guessed.
    pub counted: bool,
    /// Output taken from earlier runs rather than the fixed guess.
    pub from_records: bool,
    /// Output guessed from how short an answer the prompt asks for.
    pub from_prompt: bool,
    /// All of it as an earlier run of the node used it: priced by the parts, as a cache
    /// read costs a fraction of a new token.
    pub from_run: Option<Usage>,
    pub usd: Option<f64>,
}

impl NodeGuess {
    pub fn tokens(&self) -> u64 {
        self.input + self.output
    }

    /// Prices it from the model's rate at `at` (None: no known price).
    pub fn priced(mut self, at: chrono::DateTime<chrono::Utc>) -> Self {
        let usage = self.from_run.unwrap_or(Usage {
            input: self.input,
            output: self.output,
            calls: self.calls.max(1),
            searches: self.searches,
            ..Default::default()
        });
        self.usd = crate::pricing::cost(&self.model, &usage, at);
        self
    }

    /// What it took in an earlier run.
    pub fn used(mut self, usage: Usage) -> Self {
        self.calls = usage.calls.max(1);
        self.input = usage.prompt();
        self.output = usage.output;
        self.searches = usage.searches;
        self.from_records = true;
        self.from_run = Some(usage);
        self
    }
}

/// The batch's total.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Estimate {
    pub nodes: Vec<NodeGuess>,
    /// Map nodes whose item count is not known yet (their input is not there): counted once.
    pub unknown_items: usize,
    /// Agents nobody has a record of: counted as half the steps they may take.
    pub unknown_steps: usize,
    /// Searches of a service that bills by the search: its price is the person's plan.
    pub searches: usize,
    /// Calls that judges may ask for again.
    pub rounds: u64,
    /// Sub-canvases whose file could not be looked into.
    pub unread: usize,
}

impl Estimate {
    /// Adds a call that canvas node `node` costs for.
    pub fn add(&mut self, mut guess: NodeGuess, node: usize) {
        guess.id = node;
        self.nodes.push(guess);
    }

    /// How many of the canvas's nodes cost something: one may make calls of several kinds.
    pub fn paid(&self) -> usize {
        let ids: std::collections::HashSet<usize> = self.nodes.iter().map(|n| n.id).collect();
        ids.len()
    }

    pub fn usd(&self) -> f64 {
        self.nodes.iter().filter_map(|n| n.usd).sum()
    }

    pub fn tokens(&self) -> u64 {
        self.nodes.iter().map(NodeGuess::tokens).sum()
    }

    /// Paid nodes on a model without a known price.
    pub fn unpriced(&self) -> usize {
        self.nodes.iter().filter(|n| n.usd.is_none()).count()
    }

    /// One line for the menu: "about $0.12 · about 34,000 tokens (3 nodes …)".
    pub fn line(&self, lang: crate::i18n::Lang) -> String {
        use crate::i18n::t;
        if self.nodes.is_empty() && self.searches == 0 && self.unread == 0 {
            return t(lang, "유료 AI 노드가 없어 비용이 들지 않습니다").to_string();
        }
        // No price is known: "about $0.0000" read as free.
        let priceless = !self.nodes.is_empty() && self.unpriced() == self.nodes.len();
        let line = if priceless {
            t(lang, "예상: 금액 모름 · 약 {tokens}토큰 (유료 노드 {n}개)")
        } else {
            t(lang, "예상: 약 {usd} · 약 {tokens}토큰 (유료 노드 {n}개)")
        };
        let mut out = line
            .replace("{usd}", &crate::pricing::format_cost(Some(self.usd())))
            .replace("{tokens}", &group(self.tokens()))
            .replace("{n}", &self.paid().to_string());
        let counted = self.nodes.iter().filter(|n| n.counted).count();
        if counted > 0 {
            out.push_str(
                &t(lang, " · 입력 {n}개는 공급자가 셈").replace("{n}", &counted.to_string()),
            );
        }
        let known = |n: &&NodeGuess| n.from_records || n.from_prompt;
        let short = self.nodes.iter().filter(|n| n.from_prompt).count();
        if short > 0 {
            out.push_str(
                &t(lang, " · 출력 {n}개는 짧은 답을 부탁해 그만큼으로 가정")
                    .replace("{n}", &short.to_string()),
            );
        }
        let guessed = self.nodes.len() - self.nodes.iter().filter(known).count();
        if guessed > 0 {
            out.push_str(
                &t(
                    lang,
                    " · 출력 {n}개는 지난 기록이 없어 {guess}토큰으로 가정",
                )
                .replace("{n}", &guessed.to_string())
                .replace("{guess}", &OUTPUT_GUESS.to_string()),
            );
        }
        if self.unpriced() > 0 && !priceless {
            out.push_str(
                &t(lang, " · {n}개는 가격을 몰라 금액에 없음")
                    .replace("{n}", &self.unpriced().to_string()),
            );
        }
        if self.unknown_items > 0 {
            out.push_str(
                &t(lang, " · 반복 {n}개는 항목 수를 몰라 1회로 셈")
                    .replace("{n}", &self.unknown_items.to_string()),
            );
        }
        let notes = [
            (
                self.unknown_steps as u64,
                t(
                    lang,
                    " · 에이전트 {n}개는 기록이 없어 최대 단계의 절반으로 셈",
                ),
            ),
            (
                self.searches as u64,
                t(lang, " · 검색 API 호출 {n}번의 요금은 금액에 없음"),
            ),
            (
                self.unread as u64,
                t(lang, " · 하위 캔버스 {n}개는 안을 읽지 못해 금액에 없음"),
            ),
            (
                self.rounds,
                t(
                    lang,
                    " · 평가가 다시 시키면 최대 {n}번 더 부름 (금액에 없음)",
                ),
            ),
        ];
        for (n, text) in notes.into_iter().filter(|(n, _)| *n > 0) {
            out.push_str(&text.replace("{n}", &n.to_string()));
        }
        out
    }

    /// Why the batch should not start under the limits, if it should not.
    pub fn over(
        &self,
        lang: crate::i18n::Lang,
        budget_usd: f64,
        budget_tokens: u64,
    ) -> Option<String> {
        self.over_with(lang, budget_usd, budget_tokens, (0.0, 0))
    }

    /// `over`, for a run that goes on from one that had `spent` already.
    pub fn over_with(
        &self,
        lang: crate::i18n::Lang,
        budget_usd: f64,
        budget_tokens: u64,
        spent: (f64, u64),
    ) -> Option<String> {
        use crate::i18n::t;
        // Nothing paid is left: what was spent stops nothing.
        if self.usd() <= 0.0 && self.tokens() == 0 {
            return None;
        }
        let usd = self.usd() + spent.0;
        let tokens = self.tokens() + spent.1;
        let over_usd = budget_usd > 0.0 && usd > budget_usd;
        let over_tokens = budget_tokens > 0 && tokens > budget_tokens;
        if !over_usd && !over_tokens {
            return None;
        }
        let limit = if over_usd {
            crate::pricing::format_cost(Some(budget_usd))
        } else {
            t(lang, "{n}토큰").replace("{n}", &group(budget_tokens))
        };
        Some(
            t(
                lang,
                "예상 비용(약 {usd}, 약 {tokens}토큰)이 실행당 상한 {limit}을 넘어 시작하지 않았습니다. 메뉴 → 실행에서 '그래도 실행'을 누르거나 상한을 올리세요.",
            )
            .replace("{usd}", &crate::pricing::format_cost(Some(usd)))
            .replace("{tokens}", &group(tokens))
            .replace("{limit}", &limit),
        )
    }
}

fn group(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;

    fn at() -> chrono::DateTime<chrono::Utc> {
        chrono::TimeZone::with_ymd_and_hms(&chrono::Utc, 2026, 11, 11, 0, 0, 0).unwrap()
    }

    fn guess(model: &str, input: u64, output: u64) -> NodeGuess {
        NodeGuess {
            id: 1,
            model: model.to_string(),
            calls: 1,
            input,
            output,
            ..Default::default()
        }
        .priced(at())
    }

    #[test]
    fn tokens_are_guessed_from_the_text() {
        assert_eq!(rough_tokens(""), 0);
        assert_eq!(rough_tokens("abcd"), 1);
        assert_eq!(rough_tokens("abcde"), 2);
        assert_eq!(rough_tokens("안녕하세요"), 5);
        assert_eq!(rough_tokens("ab 안녕"), 3);
    }

    #[test]
    fn past_answers_give_the_middle() {
        let node = |id: usize, title: &str, output: u64, ok: bool| crate::runctl::RunNode {
            id,
            title: title.to_string(),
            ok,
            usage: Some(Usage {
                output,
                ..Default::default()
            }),
            ..Default::default()
        };
        let rec = |nodes| RunRecord {
            nodes,
            ..Default::default()
        };
        let records = vec![
            rec(vec![node(1, "a", 100, true), node(2, "b", 9, true)]),
            rec(vec![node(1, "a", 300, true)]),
            rec(vec![
                node(1, "a", 200, true),
                node(1, "renamed", 9000, true),
            ]),
            rec(vec![node(1, "a", 99_999, false)]),
        ];
        let past = Past::of(&records);
        assert_eq!(past.output(1, "a"), Some(200));
        assert_eq!(past.output(3, "a"), None);
        assert_eq!(past.run(1, "a").map(|(u, _)| u.output), Some(200));
    }

    #[test]
    fn prices_and_limits() {
        // Sonnet 5.5: $2 in / $10 out per million.
        let est = Estimate {
            nodes: vec![
                guess("claude-sonnet-5-5", 100_000, 10_000),
                guess("unknown-m", 50, 50),
            ],
            ..Default::default()
        };
        assert!((est.usd() - 0.30).abs() < 1e-9, "{}", est.usd());
        assert_eq!(est.tokens(), 110_100);
        assert_eq!(est.unpriced(), 1);
        assert!(est.over(Lang::Ko, 1.0, 0).is_none());
        assert!(est.over(Lang::Ko, 0.25, 0).unwrap().contains("상한"));
        assert!(est.over(Lang::Ko, 0.0, 100_000).is_some());
        // A run gone on with: what was spent before counts, unless nothing paid is left.
        assert!(est.over_with(Lang::Ko, 1.0, 0, (0.9, 0)).is_some());
        let free = Estimate::default();
        assert!(free.over_with(Lang::Ko, 1.0, 0, (5.0, 9)).is_none());
        assert!(est.over(Lang::Ko, 0.0, 0).is_none(), "no limits");
        let line = est.line(Lang::Ko);
        assert!(line.contains("가격을 몰라"), "{line}");
        assert!(line.contains("가정"), "{line}");
        assert!(
            Estimate::default()
                .line(Lang::Ko)
                .contains("비용이 들지 않습니다")
        );
    }
}
