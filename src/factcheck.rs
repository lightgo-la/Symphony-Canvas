//! How the live results' AI is held to its sources. A fact check answers as data: a verdict
//! counts only when the sentence it quotes is in the source it names. An answer that had
//! nothing to check against says so itself, whatever the model wrote.

use crate::i18n::{Lang, t};
use crate::liveai::{Origin, Source};
use serde_json::{Value, json};

/// Characters of the result one call picks claims from.
const PART_CHARS: usize = 15_000;
/// Most calls that pick claims; with `PART_CHARS` they see all that is sent of a result.
const MAX_PARTS: usize = 4;
/// Most claims a fact check looks up, however long the result is.
const MOST_CLAIMS: usize = 12;

// ── The claims ──────────────────────────────────────────────────

/// The pieces of the result the claims are picked from, cut at a line's end. Only the first
/// 8,000 characters were read: of six claims planted further down, one was checked.
pub(crate) fn parts(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text.trim();
    while out.len() + 1 < MAX_PARTS {
        let Some((most, _)) = rest.char_indices().nth(PART_CHARS) else {
            break;
        };
        // Not far back for a line's end: a text of one line is cut where it is.
        let near = rest[..most]
            .char_indices()
            .rev()
            .nth(2_000)
            .map_or(0, |c| c.0);
        let cut = rest[near..most].rfind('\n').map_or(most, |i| near + i + 1);
        out.push(rest[..cut].trim_end().to_string());
        rest = rest[cut..].trim_start();
    }
    if out.is_empty() || !rest.is_empty() {
        out.push(rest.to_string());
    }
    out
}

/// A line written as a heading in whatever marks (`## X`, `**X:**`, `### ## X`, `**X:** words`):
/// the words in the marks, what follows them on the line, and whether it is a plain `## `.
fn as_heading(line: &str) -> Option<(&str, &str, bool)> {
    let line = line.trim();
    let (mut words, after) = match line.strip_prefix("**") {
        Some(rest) => rest.split_once("**")?,
        None if line.starts_with('#') => (line, ""),
        None => return None,
    };
    let proper = line.starts_with("## ") && !line[3..].trim_start().starts_with('#');
    loop {
        let bare = words.trim().trim_start_matches('#').trim_start();
        let bare = bare
            .strip_prefix("**")
            .and_then(|w| w.strip_suffix("**"))
            .unwrap_or(bare);
        if bare == words {
            return Some((words, after.trim(), proper));
        }
        words = bare;
    }
}

/// What a heading's words say after the title `name`: a gloss in brackets, and the text after
/// the colon. None when they are another title.
fn after_title<'a>(words: &'a str, name: &str) -> Option<(&'a str, &'a str)> {
    let rest = words.strip_prefix(name)?.trim_start();
    let (gloss, rest) = match rest.find(')') {
        Some(end) if rest.starts_with('(') => (&rest[..=end], rest[end + 1..].trim_start()),
        _ => ("", rest),
    };
    match rest.strip_prefix([':', '：']) {
        Some(said) => Some((gloss, said.trim())),
        None => rest.is_empty().then_some((gloss, "")),
    }
}

/// The asked-for title a line is headed with, the gloss after it, the line's words that go
/// under it (not the request's own), and whether it is a plain `## `.
fn asked_title<'a>(
    line: &'a str,
    asked: &[(&'a str, &'a str)],
) -> Option<(&'a str, &'a str, String, bool)> {
    let (words, after, proper) = as_heading(line)?;
    let (name, told, (gloss, said)) = asked
        .iter()
        .find_map(|(name, told)| Some((*name, *told, after_title(words, name)?)))?;
    let after = after.strip_prefix([':', '：']).unwrap_or(after).trim();
    let mut under = vec![said, after];
    under.retain(|s| !s.is_empty() && s.trim_end_matches('.') != told.trim_end_matches('.'));
    Some((name, gloss, under.join(" "), proper))
}

/// An answer under the headings the request asked for, each on a line of its own. Asked for
/// `## Summary: one or two sentences.`, a small model writes that whole line as its heading,
/// or puts the heading in bold or a level down, which the report view takes for no section.
/// It also writes the answer after the colon (`## Answer: 5,800 won.`): a heading with
/// nothing under it, which the view and the files left out, and the answer with it.
pub(crate) fn plain_headings(text: &str, asked: &str) -> String {
    // (the title, what the request says is to go under it)
    let asked: Vec<(&str, &str)> = asked
        .lines()
        .filter_map(|line| line.trim().strip_prefix("## ")?.split_once(": "))
        .collect();
    let title_of = |line| asked_title(line, &asked);
    // Whether each line is outside a code block.
    let mut fence = false;
    let lines: Vec<(&str, bool)> = text
        .split('\n')
        .map(|line| {
            let mark = crate::filegen::turns_code(fence, line);
            fence ^= mark;
            (line, !fence && !mark)
        })
        .collect();
    let mut there: Vec<&str> = lines
        .iter()
        .filter(|(_, open)| *open)
        .filter_map(|(line, _)| title_of(line).filter(|t| t.3))
        .map(|t| t.0)
        .collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    for (line, open) in lines {
        let its = title_of(line).filter(|(name, _, _, proper)| {
            // A label inside a section is no second heading of its name.
            open && (*proper || !there.contains(name))
        });
        let Some((name, gloss, under, proper)) = its else {
            // A heading in the marks of another one is the inner one.
            let inner = open.then(|| inner_heading(line)).flatten();
            out.push(inner.unwrap_or(line).to_string());
            continue;
        };
        if !proper {
            there.push(name);
        }
        out.push(format!("## {name} {gloss}").trim_end().to_string());
        if !under.is_empty() {
            out.push(under);
        }
    }
    out.join("\n")
}

/// The blocks of the request by names the reader knows. Told to say what each point rests on,
/// a model writes the name the block has in the request: `[app-findings]`, `(live:result)`.
pub(crate) fn plain_names(lang: Lang, text: &str) -> String {
    const NAMES: [(&str, &str); 4] = [
        ("app-math", "앱의 계산"),
        ("app-findings", "앱"),
        ("live:result", "결과"),
        ("web:search", "웹 검색"),
    ];
    let mut text = text.to_string();
    for (name, words) in NAMES {
        let words = t(lang, words);
        text = text.replace(&format!("context:{name}"), words);
        text = text.replace(name, words);
    }
    // What the rules have it write for "in the result", alone or beside another name:
    // `(result, 앱의 계산)`. In code (`print(result)`) it is the code's own word.
    static CITED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"(^|[^A-Za-z_])([(\[](?:[^()\[\]`\n]{0,40},\s*)?)[Rr]esult(\s*⚠?\s*[,)\]])",
        )
        .expect("cited")
    });
    if lang != Lang::En {
        let words = format!("${{1}}${{2}}{}${{3}}", t(lang, "결과"));
        text = CITED.replace_all(&text, words.as_str()).into_owned();
    }
    text
}

/// The heading inside `**## X**` or `### ## X`.
fn inner_heading(line: &str) -> Option<&str> {
    let line = line.trim();
    let inner = match line.strip_prefix("**") {
        Some(rest) => rest.strip_suffix("**")?,
        None => line.strip_prefix('#')?.trim_start_matches('#'),
    }
    .trim();
    let level = inner.chars().take_while(|c| *c == '#').count();
    ((1..=6).contains(&level) && inner[level..].starts_with(' ')).then_some(inner)
}

/// How many claims each of `parts` pieces is asked for.
pub(crate) fn claims_a_part(parts: usize) -> usize {
    match parts {
        0 | 1 => crate::liveground::MAX_CLAIMS,
        2 => 5,
        3 => 4,
        _ => MOST_CLAIMS / MAX_PARTS,
    }
}

/// How many claims a fact check of a text of `chars` characters looks up at most.
pub(crate) fn claims_of(chars: usize) -> usize {
    let parts = chars.div_ceil(PART_CHARS).clamp(1, MAX_PARTS);
    (parts * claims_a_part(parts)).min(MOST_CLAIMS)
}

/// The request that picks `n` claims.
pub(crate) fn claims_prompt(n: usize) -> String {
    format!(
        "List the most important checkable factual claims of the result below (numbers, \
         dates, names, prices, rules), {n} at most, taken from the whole of it and not only \
         its beginning. Each one says something the others do not: when the result makes \
         fewer claims, list fewer, never one again in other words. Write each in the \
         language of the result, as one sentence that can be checked on its own, with its \
         numbers and names, and with one web search query of at most 10 words that would \
         confirm or refute it. Answer only the JSON."
    )
}

/// The numbers of a text by their size: `1,200` is 1200, `3백만` and `300만` are 3,000,000.
fn numbers(text: &str) -> Vec<String> {
    let mut all: Vec<String> = (crate::figures::amounts(text).iter())
        .map(|a| format!("{:.4}", a.value.abs()))
        .collect();
    all.sort();
    all
}

/// A word without the Korean particle at its end (`건을` and `건의` are both `건`).
fn stem(word: &str) -> &str {
    const ENDS: &[&str] = &[
        "이었습니다",
        "이었다",
        "입니다",
        "이다",
        "에서",
        "으로",
        "은",
        "는",
        "이",
        "가",
        "을",
        "를",
        "의",
        "에",
        "로",
        "과",
        "와",
    ];
    ENDS.iter()
        .find_map(|end| word.strip_suffix(end))
        .filter(|rest| !rest.is_empty())
        .unwrap_or(word)
}

/// The words of a claim that are not numbers.
fn words(text: &str) -> Vec<Vec<char>> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !w.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .map(|w| stem(w).chars().collect())
        .collect()
}

/// Whether two words are one but for their ending, as Korean particles change it.
fn same_word(x: &[char], y: &[char]) -> bool {
    let common = x.iter().zip(y).take_while(|(a, b)| a == b).count();
    let least = if x[0].is_ascii() { 4 } else { 2 };
    x == y || common >= least.min(x.len().max(y.len()))
}

/// Whether two claims say the same: the same numbers, and the words of one all in the other.
pub(crate) fn same_claim(a: &str, b: &str) -> bool {
    let (wa, wb) = (words(a), words(b));
    let held = |these: &[Vec<char>], by: &[Vec<char>]| {
        these.iter().all(|w| by.iter().any(|o| same_word(w, o)))
    };
    numbers(a) == numbers(b) && (held(&wa, &wb) || held(&wb, &wa))
}

// ── The verdicts ────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    Right,
    Wrong,
    Unknown,
}

/// One claim as it stands after the app looked its quote up.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Check {
    pub(crate) claim: String,
    pub(crate) verdict: Verdict,
    /// The number of the source that holds the quote.
    pub(crate) source: Option<usize>,
    pub(crate) quote: String,
    pub(crate) reason: String,
    /// The model had a verdict, and the app took it back: its quote is in no source.
    pub(crate) lowered: bool,
}

/// JSON Schema of the verdicts. Schema-enforcing decoders write the keys in alphabetical
/// order: the quote and what it says come before the verdict they are for.
pub(crate) fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "checks": {"type": "array", "items": {
                "type": "object",
                "properties": {
                    "claim": {"type": "integer"},
                    "quote": {"type": "string"},
                    "reason": {"type": "string"},
                    "source": {"type": "integer"},
                    "verdict": {
                        "type": "string",
                        "enum": ["supported", "contradicted", "not_found"]
                    }
                },
                "required": ["claim", "quote", "reason", "source", "verdict"],
                "additionalProperties": false
            }},
            "overall": {"type": "string"}
        },
        "required": ["checks", "overall"],
        "additionalProperties": false
    })
}

/// The task that goes with [`schema`].
pub(crate) const TASK: &str = "Judge each claim listed in the claims block against the sources \
given for it (their numbers follow the claim). The result is what is being checked: it is no \
evidence for itself. Answer only with a JSON object.\n\
\"checks\" has exactly one entry per claim, in order: \"claim\", its number; \"quote\", the \
sentence of a source that settles it, copied character for character in the source's own \
language and at most 200 characters long (\"\" when there is none); \"reason\", one sentence on \
what the source says next to what the claim says; \"source\", the number of the source the quote \
is from (0 when there is none); \"verdict\", \"supported\" when the quote says the same with the \
same numbers, dates and names, \"contradicted\" when it says otherwise, \"not_found\" when no \
source settles it.\n\
\"overall\" is two or three sentences on how far the result can be trusted.\n\
Every quote is looked up in its source, and a verdict whose quote is not there does not count.";

/// Text as quotes are compared: small letters and digits alone, a point or a minus kept
/// where it is part of a number.
fn flat(text: &str) -> String {
    let chars: Vec<char> = text.to_lowercase().chars().collect();
    let digit = |i: Option<usize>| {
        i.and_then(|i| chars.get(i))
            .is_some_and(char::is_ascii_digit)
    };
    let mut out = String::with_capacity(text.len());
    for (i, &c) in chars.iter().enumerate() {
        let before = i.checked_sub(1);
        let kept = c.is_alphanumeric()
            || c == '%'
            || (c == '.' && digit(before) && digit(Some(i + 1)))
            || (matches!(c, '-' | '−')
                && digit(Some(i + 1))
                && !before.is_some_and(|b| chars[b].is_alphanumeric()));
        if kept {
            out.push(if c == '−' { '-' } else { c });
        }
    }
    out
}

/// Whether `piece` is in `text` (both flat) with no number of it cut: "5억" is not in "15억".
fn holds(text: &str, piece: &str) -> bool {
    let number = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit() || c == '.');
    let (first, last) = (piece.chars().next(), piece.chars().next_back());
    text.match_indices(piece).any(|(i, m)| {
        let before = text[..i].chars().next_back();
        let after = text[i + m.len()..].chars().next();
        !(number(first) && number(before)) && !(number(last) && number(after))
    })
}

/// Fewest letters of a quote that can be told from chance.
const LEAST_QUOTE: usize = 6;

/// Whether `source` holds the quoted words, a gap in them ("…") allowed.
pub(crate) fn quoted_in(quote: &str, source: &str) -> bool {
    let quote = quote.replace("...", "…").replace("[…]", "…");
    let pieces: Vec<String> = quote
        .split('…')
        .map(flat)
        .filter(|p| !p.is_empty())
        .collect();
    if pieces.iter().map(|p| p.chars().count()).sum::<usize>() < LEAST_QUOTE {
        return false;
    }
    let text = flat(source);
    pieces.iter().all(|p| holds(&text, p))
}

/// The verdicts of `answer` on `claims`, each held against the sources, and the model's
/// closing words. None when the answer is not of [`schema`]'s shape. A claim the model said
/// nothing of could not be checked; a quote found in another source than the one named is
/// that source's. The canvas's own notes are no evidence: it wrote them.
pub(crate) fn checks(
    answer: &str,
    claims: &[(String, String)],
    sources: &[Source],
) -> Option<(Vec<Check>, String)> {
    let v = crate::exec::json_value(answer)?;
    let said = v.get("checks")?.as_array()?;
    let words = |v: &Value| v.as_str().unwrap_or_default().trim().to_string();
    let checks = claims
        .iter()
        .enumerate()
        .map(|(i, (claim, _))| {
            let its = said
                .iter()
                .find(|c| c["claim"].as_u64() == Some(i as u64 + 1));
            let Some(its) = its else {
                return Check {
                    claim: claim.clone(),
                    verdict: Verdict::Unknown,
                    source: None,
                    quote: String::new(),
                    reason: String::new(),
                    lowered: false,
                };
            };
            let quote = words(&its["quote"]);
            let quote = quote
                .trim_matches(['"', '“', '”', '\'', '「', '」'])
                .to_string();
            let named = its["source"].as_u64().unwrap_or(0) as usize;
            let place = std::iter::once(named)
                .chain(1..=sources.len())
                .filter(|n| *n > 0)
                .find(|n| {
                    sources.get(n - 1).is_some_and(|s| {
                        s.origin != Origin::Memory && quoted_in(&quote, &s.excerpt)
                    })
                });
            let said = match words(&its["verdict"]).to_lowercase().as_str() {
                "supported" => Verdict::Right,
                "contradicted" => Verdict::Wrong,
                _ => Verdict::Unknown,
            };
            let lowered = said != Verdict::Unknown && place.is_none();
            Check {
                claim: claim.clone(),
                verdict: if lowered { Verdict::Unknown } else { said },
                source: place,
                quote,
                reason: words(&its["reason"]),
                lowered,
            }
        })
        .collect();
    Some((checks, words(&v["overall"])))
}

/// Whether two claims with one verdict on one sentence look like one claim in other words:
/// the same numbers and half of the shorter one's words (more of them without a number).
fn alike(a: &str, b: &str) -> bool {
    let (n, wa, wb) = (numbers(a), words(a), words(b));
    let (short, long) = if wa.len() <= wb.len() {
        (wa, wb)
    } else {
        (wb, wa)
    };
    let shared = short
        .iter()
        .filter(|w| long.iter().any(|o| same_word(w, o)))
        .count();
    let enough = if n.is_empty() {
        shared * 3 >= short.len() * 2
    } else {
        shared * 2 >= short.len()
    };
    n == numbers(b) && enough
}

/// The checks with a claim made twice in one row, so that it counts once. Small models fill
/// the list they are asked for by saying a claim again. Both wordings stay in the row: a
/// claim that only looked the same is not lost.
fn folded(checks: &[Check]) -> Vec<Check> {
    let mut out: Vec<(&str, Check)> = Vec::new();
    for c in checks {
        let twin = out.iter_mut().find(|(first, o)| {
            let one_basis = if c.verdict == Verdict::Unknown {
                !numbers(first).is_empty()
            } else {
                o.source == c.source && flat(&o.quote) == flat(&c.quote)
            };
            o.verdict == c.verdict && o.lowered == c.lowered && one_basis && alike(first, &c.claim)
        });
        match twin {
            Some((_, o)) => o.claim = format!("{} / {}", o.claim, c.claim),
            None => out.push((&c.claim, c.clone())),
        }
    }
    out.into_iter().map(|(_, c)| c).collect()
}

/// What a fact check read, for the lines above its table.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Scope {
    pub(crate) claims: usize,
    /// The model named no claims: the title was looked up.
    pub(crate) guessed: bool,
    /// Characters of the result, and how many of them were read.
    pub(crate) total: usize,
    pub(crate) read: usize,
    /// The result is part of longer ones.
    pub(crate) cut: Option<crate::liveai::Cut>,
    /// Claims left open because their search was not made.
    pub(crate) missed: usize,
}

/// Says of the claims left open whose search was not made that they were not looked for,
/// and how many they are. "Not in the sources" under a blocked search read as an answer.
pub(crate) fn not_searched(lang: Lang, checks: &mut [Check], missed: &[(usize, String)]) -> usize {
    let mut n = 0;
    for (i, why) in missed {
        // One another claim's source or the person's own document settled stands.
        let open = |c: &&mut Check| c.verdict == Verdict::Unknown && !c.lowered;
        if let Some(c) = checks.get_mut(*i).filter(open) {
            let words = t(lang, "검색하지 못해 찾아보지 않았습니다: {e}");
            c.reason = words.replace("{e}", &crate::i18n::translated(lang, why));
            n += 1;
        }
    }
    n
}

/// `60,000`.
pub(crate) fn thousands(n: usize) -> String {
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

/// The line that says only the beginning of a long text was read.
pub(crate) fn read_note(lang: Lang, read: usize, total: usize) -> Option<String> {
    (total > read).then(|| {
        let words = t(lang, "글이 길어 앞 {n}자만 보았습니다 (전체 {total}자).");
        words
            .replace("{n}", &thousands(read))
            .replace("{total}", &thousands(total))
    })
}

/// What a fact check covered, and what it did not.
pub(crate) fn scope_lines(lang: Lang, scope: &Scope) -> Vec<String> {
    let mut out = Vec::new();
    if scope.guessed {
        out.push(format!(
            "⚠ {}",
            t(
                lang,
                "AI가 주장을 고르지 못해 제목으로 찾은 출처와 견주었습니다."
            )
        ));
    } else {
        let words = t(
            lang,
            "중요한 주장 {n}개만 골라 확인했습니다. 나머지는 확인하지 않은 것입니다.",
        );
        out.push(words.replace("{n}", &scope.claims.to_string()));
    }
    if scope.missed > 0 {
        let words = t(
            lang,
            "주장 {n}개는 검색이 되지 않아 찾아보지 못했습니다. 출처에 없다는 뜻이 아닙니다.",
        );
        out.push(format!(
            "⚠ {}",
            words.replace("{n}", &scope.missed.to_string())
        ));
    }
    let read = match &scope.cut {
        Some(cut) => Some(cut.words(lang)),
        None => read_note(lang, scope.read, scope.total),
    };
    out.extend(read.map(|n| format!("⚠ {n}")));
    out
}

/// The fact check as the reader sees it: how many of each verdict, what was read, the table
/// with a row per claim, and the model's closing words.
pub(crate) fn report(lang: Lang, checks: &[Check], overall: &str, scope: &Scope) -> String {
    let checks = &folded(checks);
    let scope = &Scope {
        claims: checks.len(),
        ..*scope
    };
    let count = |v: Verdict| checks.iter().filter(|c| c.verdict == v).count().to_string();
    let counted = t(lang, "맞음 {a}개 · 다름 {b}개 · 확인 불가 {c}개")
        .replace("{a}", &count(Verdict::Right))
        .replace("{b}", &count(Verdict::Wrong))
        .replace("{c}", &count(Verdict::Unknown));
    let mut top = vec![format!("**{counted}**")];
    top.extend(scope_lines(lang, scope));
    let lowered = checks.iter().filter(|c| c.lowered).count();
    if lowered > 0 {
        let words = t(
            lang,
            "AI가 따온 문장이 출처에 없는 {n}개는 '확인 불가'로 바꿨습니다.",
        );
        top.push(format!("⚠ {}", words.replace("{n}", &lowered.to_string())));
    }
    // One cell on one line: a bar or a line break in it would make another cell or row.
    let cell = |s: &str| {
        let line = s.split_whitespace().collect::<Vec<_>>().join(" ");
        line.replace('|', "\\|")
    };
    let rows: Vec<String> = checks
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let verdict = match c.verdict {
                Verdict::Right => t(lang, "맞음"),
                Verdict::Wrong => t(lang, "다름 ⚠"),
                Verdict::Unknown => t(lang, "확인 불가"),
            };
            let mut basis = Vec::new();
            match c.source {
                Some(n) if c.verdict != Verdict::Unknown => {
                    basis.push(format!("“{}” [{n}]", cell(&c.quote)));
                }
                _ if c.lowered => basis.push(t(lang, "따온 문장이 출처에 없음").to_string()),
                _ => {}
            }
            if !c.reason.is_empty() {
                basis.push(cell(&c.reason));
            }
            if basis.is_empty() {
                basis.push("—".to_string());
            }
            format!(
                "| {} | {} | {verdict} | {} |",
                i + 1,
                cell(&c.claim),
                basis.join(" — ")
            )
        })
        .collect();
    let mut out = format!(
        "{}\n\n## {}\n| # | {} | {} | {} |\n|---|---|---|---|\n{}",
        top.join("\n\n"),
        t(lang, "사실 확인 표"),
        t(lang, "주장"),
        t(lang, "판정"),
        t(lang, "판단 근거"),
        rows.join("\n"),
    );
    if !overall.is_empty() {
        out.push_str(&format!("\n\n## {}\n{overall}", t(lang, "총평")));
    }
    out
}

// ── The other answers ───────────────────────────────────────────

/// The lines of `text`, each with whether it is in the section headed `heading` (the
/// heading line itself included).
fn in_section<'a>(text: &'a str, heading: &str) -> Vec<(&'a str, bool)> {
    let mut inside = None;
    let mut fence = false;
    text.lines()
        .map(|line| {
            if crate::filegen::turns_code(fence, line) {
                fence = !fence;
            }
            let level = line.chars().take_while(|c| *c == '#').count();
            if !fence && (1..=6).contains(&level) && line[level..].starts_with(' ') {
                let name = line[level..].trim().trim_matches(['*', ':', ' ']);
                // `사실 확인 (Fact Check)`: with the gloss a model adds, it is that section. A
                // whole report called `# 사실 확인: 배송 보고서` is not.
                let its = name.strip_prefix(heading).is_some_and(|rest| {
                    let gloss = rest.trim_start().starts_with(['(', '（', ':', '：']);
                    rest.is_empty() || (gloss && level > 1)
                });
                if its {
                    inside = Some(level);
                } else if inside.is_some_and(|l| level <= l) {
                    inside = None;
                }
            }
            (line, inside.is_some())
        })
        .collect()
}

/// An answer that had no sources, with the app's word on it in place of a fact check: asked
/// for one all the same, a model called claims of the result right by the result itself (7
/// of 18). `why` is how the web took part.
pub(crate) fn unchecked(text: &str, lang: Lang, why: &str) -> String {
    let heading = t(lang, "사실 확인");
    let kept: Vec<&str> = in_section(text, heading)
        .into_iter()
        .filter(|(_, inside)| !inside)
        .map(|(line, _)| line)
        .collect();
    format!(
        "{}\n\n## {heading}\n⚠ {}",
        kept.join("\n").trim_end(),
        t(lang, "확인하지 않음: 견줄 출처가 없습니다 ({why})").replace("{why}", why)
    )
}

/// `text` with every "right" of its fact section that names none of its `count` sources
/// made "could not be checked".
pub(crate) fn rights_need_a_source(text: &str, lang: Lang, count: usize) -> String {
    let right = t(lang, "맞음");
    let lines: Vec<String> = in_section(text, t(lang, "사실 확인"))
        .into_iter()
        .map(|(line, inside)| {
            let names_one = crate::liveai::check_cites(line, count).unused.len() < count;
            match word_at(line, right).filter(|_| inside && !names_one) {
                Some(at) => format!(
                    "{}{}{}",
                    &line[..at],
                    t(lang, "확인 불가"),
                    &line[at + right.len()..]
                ),
                None => line.to_string(),
            }
        })
        .collect();
    lines.join("\n")
}

/// Where `word` stands in `line` as a word of its own.
fn word_at(line: &str, word: &str) -> Option<usize> {
    line.match_indices(word).map(|(i, _)| i).find(|&i| {
        let edge = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
        edge(line[..i].chars().next_back()) && edge(line[i + word.len()..].chars().next())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(text: &str) -> Source {
        Source {
            title: "s".to_string(),
            url: "https://s.test/".to_string(),
            excerpt: text.to_string(),
            origin: Origin::Web,
            date: None,
            outside: true,
        }
    }

    fn claims(list: &[&str]) -> Vec<(String, String)> {
        list.iter()
            .map(|c| (c.to_string(), String::new()))
            .collect()
    }

    const ASKED: &str = "Add remarks.\n## 덧붙일 점: the points worth adding, each with its basis.\n\
                         ## 빠진 관점: viewpoints the result leaves out.\n## 답: the answer.\n\
                         ## 판단 근거: the basis, as [n] or (result).";

    /// Headings as gemma4:e4b wrote them: the report view knew none of these for a section.
    #[test]
    fn a_heading_is_known_in_any_marks() {
        for (said, plain) in [
            ("## 덧붙일 점", "## 덧붙일 점"),
            ("**덧붙일 점**", "## 덧붙일 점"),
            ("**덧붙일 점:**", "## 덧붙일 점"),
            ("**덧붙일 점**:", "## 덧붙일 점"),
            ("### 덧붙일 점", "## 덧붙일 점"),
            ("### **덧붙일 점**", "## 덧붙일 점"),
            (
                "### 덧붙일 점 (Expert's Remarks)",
                "## 덧붙일 점 (Expert's Remarks)",
            ),
            (
                "**## 덧붙일 점: the points worth adding, each with its basis.**",
                "## 덧붙일 점",
            ),
            ("### ## 덧붙일 점: 근거와 함께", "## 덧붙일 점\n근거와 함께"),
            ("**덧붙일 점: 계약 조건**", "## 덧붙일 점\n계약 조건"),
            // Another title in the marks of two headings: the inner one.
            ("**## 공통점**", "## 공통점"),
            ("### ## 공통점", "## 공통점"),
        ] {
            let got = plain_headings(&format!("앞글\n{said}\n- 하나"), ASKED);
            assert_eq!(got, format!("앞글\n{plain}\n- 하나"), "{said}");
        }
    }

    /// Asked for `## Answer: the answer.`, the model wrote the answer into the heading, where
    /// nothing was under it to show.
    #[test]
    fn words_after_a_heading_go_under_it() {
        let said = "## 답: 솔티드 라테의 가격은 5,800원입니다.\n## 판단 근거: (result) 및 [1].";
        assert_eq!(
            plain_headings(said, ASKED),
            "## 답\n솔티드 라테의 가격은 5,800원입니다.\n## 판단 근거\n(result) 및 [1]."
        );
        assert_eq!(
            plain_headings("**답:** 네, 맞습니다.", ASKED),
            "## 답\n네, 맞습니다."
        );
    }

    /// What only looks like a heading stays as it is.
    #[test]
    fn labels_code_and_other_titles_are_no_headings() {
        for same in [
            // The section is there: the bold label inside another one is a label.
            "## 덧붙일 점\n1. 하나\n**판단 근거:** 표 2\n## 판단 근거\n[1]",
            "## 덧붙일 점들\n**중요**: 먼저 볼 것\n- **답**: 하나",
            "```\n**덧붙일 점**\n### ## 답\n```",
            "## 답변 요약: 하나\n#해시태그\n**굵은 말** 뒤의 글",
        ] {
            assert_eq!(plain_headings(same, ASKED), same);
        }
    }

    /// 2026-12-30: nine diagnoses of ten showed such a name to the reader.
    #[test]
    fn the_requests_own_names_are_not_shown() {
        let text = "원인은 키입니다 [app-findings]. 합계는 303 (app-math), (live:result, app-findings), (result), [context:live:result].";
        assert_eq!(
            plain_names(Lang::Ko, text),
            "원인은 키입니다 [앱]. 합계는 303 (앱의 계산), (결과, 앱), (결과), [결과]."
        );
        for lang in Lang::ALL {
            let said = plain_names(lang, text);
            assert!(!said.contains("app-") && !said.contains("live:"), "{said}");
            assert!(!said.contains("context:"), "{said}");
            assert_eq!(said.contains("(result)"), lang == Lang::En, "{said}");
        }
        // 2026-12-31: beside another name it stayed English, and code lost its own word.
        for (from, to) in [
            (
                "77.4%입니다 (result, app-math).",
                "77.4%입니다 (결과, 앱의 계산).",
            ),
            (
                "[app-math, result] 다릅니다(result ⚠)",
                "[앱의 계산, 결과] 다릅니다(결과 ⚠)",
            ),
            ("(result, [1])과 [result, 2]", "(결과, [1])과 [결과, 2]"),
            (
                "`print(result)`와 `rows[result]`",
                "`print(result)`와 `rows[result]`",
            ),
            ("(the result of it)", "(the result of it)"),
        ] {
            assert_eq!(plain_names(Lang::Ko, from), to);
            assert_eq!(plain_names(Lang::En, "(result, x)"), "(result, x)");
        }
    }

    /// A claim whose search was not made says so, and is counted above the table; one that
    /// was looked for and not found, or settled by another claim's source, stays.
    #[test]
    fn a_claim_not_searched_is_told_apart() {
        let check = |claim: &str, verdict, reason: &str| Check {
            claim: claim.into(),
            verdict,
            source: None,
            quote: String::new(),
            reason: reason.into(),
            lowered: false,
        };
        let mut checks = vec![
            check("직원은 300명이다", Verdict::Unknown, "출처에 없다"),
            check("본사는 부산이다", Verdict::Unknown, "출처에 없다"),
            check("공장은 둘이다", Verdict::Right, "같다"),
        ];
        let why = "막힘".to_string();
        let missed = [(1, why.clone()), (2, why.clone()), (9, String::new())];
        let n = not_searched(Lang::Ko, &mut checks, &missed);
        assert_eq!(n, 1);
        // One a source was read for, its verdict lowered for want of a quote, was looked for.
        let mut lowered = [Check {
            lowered: true,
            ..check("창고는 하나다", Verdict::Unknown, "인용이 없다")
        }];
        assert_eq!(not_searched(Lang::Ko, &mut lowered, &[(0, why)]), 0);
        assert_eq!(lowered[0].reason, "인용이 없다");
        let scope = Scope {
            cut: None,
            claims: 3,
            guessed: false,
            total: 10,
            read: 10,
            missed: n,
        };
        let text = report(Lang::Ko, &checks, "", &scope);
        assert!(text.contains("⚠ 주장 1개는 검색이 되지 않아"), "{text}");
        assert!(
            text.contains("| 1 | 직원은 300명이다 | 확인 불가 | 출처에 없다 |"),
            "{text}"
        );
        assert!(
            text.contains(
                "| 2 | 본사는 부산이다 | 확인 불가 | 검색하지 못해 찾아보지 않았습니다: 막힘 |"
            ),
            "{text}"
        );
        assert!(
            text.contains("| 3 | 공장은 둘이다 | 맞음 | 같다 |"),
            "{text}"
        );
        let none = report(Lang::Ko, &checks, "", &Scope { missed: 0, ..scope });
        assert!(!none.contains("검색이 되지 않아"), "{none}");
    }

    /// A verdict counts only with a sentence that is in a source, and a source it names
    /// wrongly is put right.
    #[test]
    fn a_verdict_needs_a_sentence_that_is_in_a_source() {
        let sources = [
            source("2024년 매출은 1,200억 원이었다. 직원은 300명이다."),
            source("본사는 부산에 있다."),
        ];
        let answer = r#"{"checks":[
            {"claim":1,"quote":"2024년 매출은 1,200억 원이었다","reason":"같다","source":1,"verdict":"supported"},
            {"claim":2,"quote":"본사는 부산에 있다.","reason":"서울이 아니라 부산","source":1,"verdict":"Contradicted"},
            {"claim":3,"quote":"직원은 500명이다","reason":"같다","source":1,"verdict":"supported"},
            {"claim":4,"quote":"","reason":"없다","source":0,"verdict":"not_found"},
            {"claim":9,"quote":"본사는 부산에 있다","reason":"","source":2,"verdict":"supported"}
        ],"overall":"일부만 맞다"}"#;
        let list = claims(&[
            "매출 1,200억",
            "본사는 서울",
            "직원 500명",
            "창립 1990년",
            "말 없음",
        ]);
        let (got, overall) = checks(answer, &list, &sources).unwrap();
        use Verdict::*;
        let verdicts: Vec<Verdict> = got.iter().map(|c| c.verdict).collect();
        assert_eq!(verdicts, vec![Right, Wrong, Unknown, Unknown, Unknown]);
        assert_eq!(got[1].source, Some(2), "the source that holds the quote");
        let lowered: Vec<bool> = got.iter().map(|c| c.lowered).collect();
        assert_eq!(lowered, vec![false, false, true, false, false]);
        assert_eq!(overall, "일부만 맞다");
        let scope = Scope {
            cut: None,
            claims: 5,
            guessed: false,
            total: 70_000,
            read: 60_000,
            missed: 0,
        };
        let text = report(Lang::Ko, &got, &overall, &scope);
        assert!(
            text.starts_with("**맞음 1개 · 다름 1개 · 확인 불가 3개**"),
            "{text}"
        );
        assert!(text.contains("주장 5개만"), "{text}");
        assert!(text.contains("60,000") && text.contains("70,000"), "{text}");
        assert!(text.contains("없는 1개는"), "{text}");
        assert!(
            text.contains("| 2 | 본사는 서울 | 다름 ⚠ | “본사는 부산에 있다.” [2] — "),
            "{text}"
        );
        assert!(
            !text.contains("직원은 500명이다"),
            "no made-up quote: {text}"
        );
        assert_eq!(text.matches("\n| ").count(), 6, "a row per claim: {text}");
        assert!(checks("no json", &list, &sources).is_none());
        assert!(checks(r#"{"a":1}"#, &list, &sources).is_none());
        // The canvas's own notes are no evidence.
        let mut own = source("2024년 매출은 1,200억 원이었다");
        own.origin = Origin::Memory;
        let (got, _) = checks(answer, &list[..1], &[own]).unwrap();
        assert_eq!((got[0].verdict, got[0].lowered), (Unknown, true));
    }

    #[test]
    fn a_quote_is_compared_by_its_letters_and_whole_numbers() {
        let text = "The company, founded in 1998, earned $1.5 billion — up 12% (from −3%).";
        assert!(quoted_in("the company founded in 1998", text));
        assert!(quoted_in("The company … earned $1.5 billion", text));
        assert!(quoted_in("up 12% (from -3%)", text));
        assert!(!quoted_in("earned $15 billion", text));
        assert!(!quoted_in("(from 3%) up", text));
        assert!(!quoted_in("The company … lost money", text));
        // A number cut at either end is another number.
        assert!(!quoted_in("5억 원이었다", "매출은 15억 원이었다"));
        assert!(!quoted_in("매출은 총 15", "매출은 총 150억"));
        assert!(quoted_in("매출은 15억 원", "매출은 15억 원이었다"));
        // Too short to say anything.
        assert!(!quoted_in("매출", "매출은 15억"));
        assert!(!quoted_in("", "매출은 15억"));
    }

    #[test]
    fn a_long_result_is_read_in_parts_to_its_end() {
        assert_eq!(parts("짧은 글"), vec!["짧은 글"]);
        assert_eq!(claims_of(100), 8);
        let line = "이 줄은 스무 글자쯤 되는 문장입니다.\n";
        let long = line.repeat(60_000 / line.chars().count());
        let got = parts(&long);
        assert_eq!(got.len(), 4);
        assert!(
            got.iter().all(|p| p.ends_with("입니다.")),
            "cut at a line's end"
        );
        let back: usize = got.iter().map(|p| p.lines().count()).sum();
        assert_eq!(back, long.lines().count(), "nothing left out");
        assert_eq!(claims_a_part(4) * 4, claims_of(60_000));
        let one = "가".repeat(20_000);
        assert_eq!(parts(&one).concat().chars().count(), 20_000);
        assert_eq!(parts(""), vec![""]);
    }

    #[test]
    fn a_claim_said_twice_is_one_claim() {
        assert!(same_claim(
            "매출은 1,200억 원이었다",
            "매출이 1200억 원이다"
        ));
        assert!(same_claim("본사는 서울에 있다", "본사가 서울에 있다"));
        assert!(!same_claim("2023년 매출은 100억", "2024년 매출은 120억"));
        assert!(!same_claim("A사는 서울에 있다", "B사는 서울에 있다"));
        assert!(!same_claim("회사는 1998년에 세워졌다", "직원은 1998명이다"));
        assert!(same_claim("내려받기는 300만 건이다", "내려받기 3백만 건"));
        assert!(same_claim("장서는 12만 권이다", "장서 120,000권"));
        assert!(same_claim("방문객은 8만 6천 명이다", "방문객 86,000명"));
        assert!(!same_claim(
            "방문객은 8만 명, 6천 대",
            "방문객 86,000명, 대"
        ));
    }

    /// A claim in other words is one row and one in the count; another claim that rests on
    /// the same sentence, or has another verdict, keeps its own.
    #[test]
    fn a_claim_in_other_words_shares_its_row() {
        let check = |claim: &str, verdict: Verdict, quote: &str| Check {
            claim: claim.into(),
            verdict,
            source: (verdict != Verdict::Unknown).then_some(1),
            quote: quote.into(),
            reason: String::new(),
            lowered: false,
        };
        let scope = Scope {
            cut: None,
            claims: 9,
            guessed: false,
            total: 10,
            read: 10,
            missed: 0,
        };
        let loan = "대출은 한 사람당 7권, 14일입니다.";
        let count = "내려받기는 30만 건이다.";
        let all = [
            check(
                "온결의 다운로드 수는 300만 건을 넘었다",
                Verdict::Wrong,
                count,
            ),
            check("한 번에 7권을 빌릴 수 있다", Verdict::Right, loan),
            check(
                "온결은 현재 3백만 건의 다운로드를 기록했다",
                Verdict::Wrong,
                count,
            ),
            check("한 번 빌리는 기간은 14일이다", Verdict::Right, loan),
            check("하루 이용자는 2,300명이다", Verdict::Unknown, ""),
            check("이용자는 하루에 평균 2300명이다", Verdict::Unknown, "x"),
            check("가람은 방수가 된다", Verdict::Unknown, ""),
            check("나래는 방수가 된다", Verdict::Unknown, ""),
        ];
        let text = report(Lang::Ko, &all, "", &scope);
        assert!(
            text.starts_with("**맞음 2개 · 다름 1개 · 확인 불가 3개**"),
            "{text}"
        );
        assert!(text.contains("주장 6개만"), "{text}");
        assert!(
            text.contains("| 1 | 온결의 다운로드 수는 300만 건을 넘었다 / 온결은 현재 3백만 건의"),
            "{text}"
        );
        for c in &all {
            assert!(text.contains(&c.claim), "{}: {text}", c.claim);
        }
        // The same words with another verdict are two rows.
        let two = [all[0].clone(), check(&all[2].claim, Verdict::Unknown, "")];
        assert!(report(Lang::Ko, &two, "", &scope).contains("주장 2개만"));
    }

    /// With nothing to check against, the app says so and a verdict the model wrote goes.
    #[test]
    fn an_answer_without_sources_calls_nothing_right() {
        let text = "## 결론\n좋다\n\n## 사실 확인\n- 매출 100억: 맞음\n\n## 다음 단계\n1. 확인";
        let got = unchecked(text, Lang::Ko, "웹 근거 안 씀");
        assert!(!got.contains("맞음"), "{got}");
        assert!(
            got.contains("## 결론") && got.contains("## 다음 단계\n1. 확인"),
            "{got}"
        );
        assert!(
            got.ends_with("## 사실 확인\n⚠ 확인하지 않음: 견줄 출처가 없습니다 (웹 근거 안 씀)"),
            "{got}"
        );
        // With sources, a right that names none of them is not one.
        let text =
            "## 결론\n말은 맞음\n## 사실 확인\n- 매출: 맞음 [2]\n- 직원: 맞음\n- 본사: 맞음 [7]";
        let got = rights_need_a_source(text, Lang::Ko, 3);
        assert_eq!(
            got,
            "## 결론\n말은 맞음\n## 사실 확인\n- 매출: 맞음 [2]\n- 직원: 확인 불가\n- 본사: 확인 불가 [7]"
        );
    }

    #[test]
    fn the_verdict_comes_after_what_it_rests_on() {
        let keys = serde_json::to_string(&schema()["properties"]["checks"]["items"]["properties"]);
        let keys = keys.unwrap();
        let at = |k: &str| keys.find(&format!("\"{k}\"")).unwrap();
        assert!(
            at("quote") < at("verdict") && at("reason") < at("verdict"),
            "{keys}"
        );
    }

    #[test]
    fn a_heading_with_its_gloss_is_still_the_fact_section() {
        for heading in ["사실 확인", "사실 확인 (Fact Check)", "**사실 확인**:"] {
            let text = format!("## {heading}\n- 매장 24곳: 맞음");
            let got = rights_need_a_source(&text, crate::i18n::Lang::Ko, 2);
            assert!(got.contains("확인 불가"), "{heading}: {got}");
        }
        let report = "# 사실 확인: 배송 지연 보고서\n\n## 요약\n늦었습니다.";
        let got = unchecked(report, crate::i18n::Lang::Ko, "꺼짐");
        assert!(got.starts_with(report), "the report went: {got}");
        let other = "## 사실 확인 방법\n- 매장 24곳: 맞음";
        assert_eq!(rights_need_a_source(other, crate::i18n::Lang::Ko, 2), other);
    }
}
