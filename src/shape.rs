//! The shape a prompt asks its answer in: a number alone, JSON alone, one sentence. A model
//! asked for a number alone writes its working too (914 of 1,000 real answers, Haiku 5.5), and
//! puts ```` ```json ```` around JSON (164 of 1,000): the card after it, or a spreadsheet, wants
//! the value. The app keeps what was asked for where the answer leaves no doubt about it, and
//! leaves every other answer as it is.

use std::sync::LazyLock;

use regex::Regex;

use crate::node::PromptNode;

/// What an answer was asked to be, and nothing beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Only {
    Number,
    Json,
}

fn pattern(p: &str) -> Regex {
    Regex::new(p).expect("a pattern of the app")
}

/// Whether `re` is found in `text` with nothing after it that turns it round ("숫자만 빼고",
/// "JSON만 쓰지 마세요") nor a "not" before it.
fn asks(re: &Regex, text: &str) -> bool {
    static TURNED: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"^\s*(을|를)?\s*(\S{0,4}지\s*(마|말|않)|빼|제외|말고|아니라|바꾸|바꿔|고치|고쳐|굵게|지우|지워|삭제|있는|있으면|들어|된|되는|인\s|힌|는\s|하는)",
        )
    });
    static NOT: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"(?i)\b(not|don't|never|isn't|aren't)\s+(\w+\s+)?$"));
    re.find_iter(text)
        .any(|m| !TURNED.is_match(&text[m.end()..]) && !NOT.is_match(&text[..m.start()]))
}

/// What `prompt` asks its answer to be alone.
pub(crate) fn asked(prompt: &str) -> Option<Only> {
    static JSON: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?i)JSON\s*(형식|형태|객체|배열|코드)?\s*(으로|로)?\s*만|\b(only|just)\s+((valid|raw|the|a|one|single|with|in|as)\s+)*json\b|\bjson\s+only\b|JSON\s*(のみ|だけ)|(只|仅)(输出|返回|回答|写)\s*JSON|(solo|nur|uniquement|seulement)\s+(\w+\s+)?JSON",
        )
    });
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?i)(숫자|정수)\s*(로|하나|한\s*개|1개)?\s*만(으로)?\s*(답|대답|응답|쓰|써|적|출력|말|알려|반환|표시|주세요|주십|줘)|\b(only|just)\s+((the|a|one)\s+)?((single|final|resulting)\s+)?(number|integer)\b|\b(number|integer)\s+only\b|数字(だけ|のみ)|(只|仅)(输出|返回|回答|写)(一个)?数字|(solo|solamente)\s+el\s+número|nur\s+die\s+Zahl|(uniquement|seulement)\s+le\s+nombre",
        )
    });
    // Something kept out of a text, not the shape of the answer to it.
    let prompt = &ends(prompt);
    if asks(&JSON, prompt) {
        Some(Only::Json)
    } else if asks(&NUMBER, prompt) {
        Some(Only::Number)
    } else {
        None
    }
}

/// How an answer has to look is said at the beginning or the end of a prompt: a long text
/// pasted between them may say anything.
fn ends(prompt: &str) -> std::borrow::Cow<'_, str> {
    const HEAD: usize = 2_000;
    const TAIL: usize = 1_000;
    if prompt.len() <= HEAD + TAIL {
        return prompt.into();
    }
    let head = prompt
        .char_indices()
        .nth(HEAD)
        .map_or(prompt.len(), |c| c.0);
    let tail = prompt.char_indices().nth_back(TAIL).map_or(0, |c| c.0);
    if tail <= head {
        return prompt.into();
    }
    format!("{}\n{}", &prompt[..head], &prompt[tail..]).into()
}

/// What the answer of `node` was asked to be alone, by its prompt or its instructions. Only
/// for a plain question to an AI: the other kinds give their answer a shape of their own.
pub(crate) fn asked_of(node: &PromptNode) -> Option<Only> {
    if !node.mode.is_plain_call() {
        return None;
    }
    asked(&node.prompt).or_else(|| asked(&node.system))
}

/// What to keep of `answer`, the answer of `node`, when that is less than all of it. One
/// `cut` off at the output limit may end in the middle of its number.
pub(crate) fn kept(node: &PromptNode, answer: &str, cut: bool) -> Option<String> {
    if cut || node.whole_answer {
        return None;
    }
    asked_of(node).and_then(|only| tidy(only, answer))
}

/// Whether `answer` is what was asked for and nothing beside it.
pub(crate) fn is_alone(only: Only, answer: &str) -> bool {
    match only {
        Only::Json => is_json(answer.trim()),
        Only::Number => {
            let mut lines = answer.lines().filter(|l| !l.trim().is_empty());
            lines.all(|l| sole_number(l).is_some())
        }
    }
}

/// `answer` cut down to what was asked for alone. None: it is that already, or it leaves a
/// doubt about which part of it is meant.
pub(crate) fn tidy(only: Only, answer: &str) -> Option<String> {
    let kept = match only {
        Only::Json => json_alone(answer)?,
        Only::Number => number_alone(answer)?,
    };
    (kept != answer.trim()).then_some(kept)
}

fn is_json(text: &str) -> bool {
    text.starts_with(['{', '[']) && serde_json::from_str::<serde_json::Value>(text).is_ok()
}

fn json_alone(answer: &str) -> Option<String> {
    let answer = answer.trim();
    if is_json(answer) {
        return Some(answer.to_string());
    }
    // One block in a fence. Two are two answers: which is meant is not known.
    let mut fenced = Vec::new();
    let mut open: Option<Vec<&str>> = None;
    for line in answer.lines() {
        let fence = line.trim_start().starts_with("```");
        match (&mut open, fence) {
            (None, true) => open = Some(Vec::new()),
            (Some(lines), true) => {
                fenced.push(lines.join("\n").trim().to_string());
                open = None;
            }
            (Some(lines), false) => lines.push(line),
            (None, false) => {}
        }
    }
    if open.is_some() || fenced.len() > 1 {
        return None;
    }
    if let Some(block) = fenced.pop() {
        return is_json(&block).then_some(block);
    }
    // Words before or after it.
    let start = answer.find(['{', '['])?;
    let end = answer.rfind(['}', ']'])? + 1;
    let inner = answer.get(start..end)?;
    is_json(inner).then(|| inner.to_string())
}

/// The number a line holds and nothing else: marks of emphasis and a full stop aside.
fn sole_number(line: &str) -> Option<&str> {
    static SOLE: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"^[+\-−]?(\d{1,3}(,\d{3})+|\d+)(\.\d+)?$"));
    let bare = line
        .trim()
        .trim_start_matches(['#', '=', ' '])
        .trim_matches(['*', '_', '`', ' ']);
    let bare = bare.strip_suffix('.').unwrap_or(bare);
    SOLE.is_match(bare).then_some(bare)
}

fn number_alone(answer: &str) -> Option<String> {
    let lines: Vec<&str> = answer.lines().filter(|l| !l.trim().is_empty()).collect();
    let (last, before) = lines.split_last()?;
    let value = sole_number(last)?;
    // Several numbers of a line each are a list, and all of it is the answer.
    if before.iter().any(|l| sole_number(l).is_some()) {
        return None;
    }
    if !before.is_empty() {
        // The working came to it: a number the lines before do not hold is something else.
        static NUMBER: LazyLock<Regex> = LazyLock::new(|| pattern(r"\d[\d,]*(\.\d+)?"));
        let plain = |s: &str| {
            s.trim_start_matches(['+', '-', '−'])
                .replace(',', "")
                .trim_end_matches('.')
                .to_string()
        };
        let value = plain(value);
        let worked = before
            .iter()
            .flat_map(|l| NUMBER.find_iter(l))
            .any(|m| plain(m.as_str()) == value);
        if !worked {
            return None;
        }
    }
    Some(value.to_string())
}

/// Output tokens an answer to `prompt` will roughly take, where the prompt says how short it
/// is to be. `alone`: no other card feeds it, so the prompt shows how much there is to say.
/// On the high side: 1,000 real answers each came to 29 (a number), 45 (one sentence) and 54
/// (JSON) in the middle.
pub(crate) fn likely_tokens(prompt: &str, alone: bool) -> Option<u64> {
    static SENTENCE: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?i)(한|1)\s*(문장|줄)(으로|로)(만)?\s*(답|쓰|써|적|요약|정리|말|알려|설명|줄여|표현)|\b(in|as|with|write|give)\s+(me\s+)?(one|a\s+single)\s+(short\s+)?(sentence|line)\b",
        )
    });
    static WORD: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?i)한\s*단어로|(예|네)\s*(/|또는|나|,)\s*아니(오|요)\s*(로|만|중)|\b(in\s+)?one\s+word\b|\byes\s+or\s+no\b|\btrue\s+or\s+false\b",
        )
    });
    static WITHIN: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"(\d[\d,]*)\s*(자|글자)\s*(이내|이하|안|미만|내외|정도)"));
    let head = &ends(prompt);
    if let Some(m) = WITHIN.captures(head) {
        let most: u64 = m[1].replace(',', "").parse().ok()?;
        return Some((most * 5 / 4).max(30));
    }
    if asks(&WORD, head) {
        return Some(20);
    }
    match asked(prompt) {
        Some(Only::Number) => return Some(50),
        Some(Only::Json) if alone && prompt.chars().count() < 600 => {
            return Some(80 + crate::estimate::rough_tokens(prompt));
        }
        Some(Only::Json) => return None,
        None => {}
    }
    asks(&SENTENCE, head).then_some(90)
}

/// `prompt` with every run of digits alike: cards made from one list differ by their numbers.
pub(crate) fn alike(prompt: &str) -> String {
    let mut out = String::with_capacity(prompt.len());
    let mut digits = false;
    for c in prompt.trim().chars() {
        if c.is_ascii_digit() {
            if !digits {
                out.push('#');
            }
            digits = true;
        } else {
            digits = false;
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_says_what_its_answer_is_alone() {
        for p in [
            "12 × 7 + 3을 계산해 답 숫자만 쓰세요.",
            "합계를 숫자로만 답하세요",
            "몇 명인지 숫자 하나만 출력",
            "How many? Reply with only the number.",
            "Return a single integer. Number only.",
            "合計を数字だけで答えて",
            "只输出数字",
        ] {
            assert_eq!(asked(p), Some(Only::Number), "{p}");
        }
        for p in [
            "JSON만 쓰세요: {\"id\": 3}",
            "결과를 JSON 형식으로만 출력하세요",
            "Return only valid JSON.",
            "Respond with JSON only",
            "숫자만 쓴 JSON만 출력하세요",
        ] {
            assert_eq!(asked(p), Some(Only::Json), "{p}");
        }
        for p in [
            "숫자만 쓰지 말고 설명도 하세요",
            "표에서 숫자만 굵게 표시하세요",
            "숫자만 빼고 옮겨 쓰세요",
            "JSON만 말고 설명도 붙이세요",
            "Not only the number, explain it too.",
            "use only the numbers of the table and explain",
            "JSON이 무엇인지 설명하세요",
            "숫자가 들어간 문장을 쓰세요",
            "숫자만 출력하는 파이썬 함수를 만드세요",
            "숫자만 표시된 열을 설명하세요",
            "",
        ] {
            assert_eq!(asked(p), None, "{p}");
        }
    }

    #[test]
    fn a_number_is_kept_without_its_working() {
        let tidy = |a: &str| tidy(Only::Number, a);
        for (said, kept) in [
            ("65 × 7 = 455, 455 + 3 = 458\n\n458", "458"),
            ("1890 + 3 = 1893\n\n**1893**", "1893"),
            ("여기에 3을 더하면 16,278.\n\n16278", "16278"),
            ("**13268**", "13268"),
            ("3 - 5 = -2\n\n-2", "-2"),
            ("평균은 3.5입니다.\n\n`3.5`", "3.5"),
        ] {
            assert_eq!(tidy(said).as_deref(), Some(kept), "{said}");
        }
        for said in [
            "458",
            // A list, a total with its name, a unit, a number from nowhere: left alone.
            "3\n5\n7",
            "강남 120\n합계: 215",
            "합은 458원입니다",
            "강남 120, 부산 95\n\n300",
            "알 수 없습니다",
            "",
        ] {
            assert_eq!(tidy(said), None, "{said}");
        }
    }

    #[test]
    fn json_is_kept_without_what_is_around_it() {
        let tidy = |a: &str| tidy(Only::Json, a);
        let fenced = "```json\n{\"id\": 3, \"even\": false}\n```";
        assert_eq!(
            tidy(fenced).as_deref(),
            Some("{\"id\": 3, \"even\": false}")
        );
        let told = "결과입니다.\n\n```\n[1, 2]\n```\n참고하세요.";
        assert_eq!(tidy(told).as_deref(), Some("[1, 2]"));
        assert_eq!(tidy("답: {\"a\": 1} 입니다").as_deref(), Some("{\"a\": 1}"));
        for said in [
            "{\"a\": 1}",
            // Two answers, one cut short, one that is no JSON: left alone.
            "```json\n{\"a\": 1}\n```\n```json\n{\"a\": 2}\n```",
            "```json\n{\"a\": 1",
            "```json\n{a: 1}\n```",
            "만들 수 없습니다",
        ] {
            assert_eq!(tidy(said), None, "{said}");
        }
    }

    #[test]
    fn a_short_answer_is_expected_where_one_is_asked_for() {
        assert_eq!(
            likely_tokens("12 × 7을 계산해 답 숫자만 쓰세요.", true),
            Some(50)
        );
        assert_eq!(
            likely_tokens("안내문을 한 문장으로 쓰세요", false),
            Some(90)
        );
        assert_eq!(likely_tokens("400자 이내로 요약하세요", false), Some(500));
        assert_eq!(
            likely_tokens("긍정인지 한 단어로 답하세요", false),
            Some(20)
        );
        assert!(likely_tokens("JSON만 쓰세요: {\"id\": 1}", true).unwrap() < 120);
        // How much JSON a list makes is not known from the prompt.
        assert_eq!(likely_tokens("JSON만 쓰세요", false), None);
        assert_eq!(likely_tokens("보고서를 쓰세요", true), None);
        assert_eq!(likely_tokens("한 문장씩 설명을 붙이세요", true), None);
        assert_eq!(alike("주문 12의 3번"), alike("주문 7의 41번"));
        assert_ne!(alike("주문 12"), alike("배송 12"));
    }

    #[test]
    fn a_node_keeps_what_was_asked_for_alone() {
        let mut n = PromptNode::new(1, "n".into(), "답 숫자만 쓰세요".into(), true, [0.0; 2]);
        let said = "1890 + 3 = 1893\n\n**1893**";
        assert_eq!(kept(&n, said, false).as_deref(), Some("1893"));
        // Cut off, it may be half a number.
        assert_eq!(kept(&n, "1890 + 3 = 1893\n\n3", true), None);
        n.whole_answer = true;
        assert_eq!(kept(&n, said, false), None);
        n.whole_answer = false;
        n.mode = crate::node::NodeMode::Agent;
        assert_eq!(kept(&n, said, false), None);
        n.mode = crate::node::NodeMode::Normal;
        n.prompt = "합계를 구하세요".into();
        assert_eq!(kept(&n, said, false), None);
        n.system = "Reply with only the number.".into();
        assert_eq!(kept(&n, said, false).as_deref(), Some("1893"));
        // Said after a long text pasted before it, and not when the text says it.
        let text = "가나다라 마바사. ".repeat(900);
        assert_eq!(
            asked(&format!("{text}\nJSON만 출력하세요")),
            Some(Only::Json)
        );
        let within = format!("{text}숫자만 쓰세요. {text}");
        assert_eq!(asked(&within), None);
        assert!(is_alone(Only::Number, "3\n\n5\n") && !is_alone(Only::Number, "3개"));
        assert!(is_alone(Only::Json, " [1] ") && !is_alone(Only::Json, "[1"));
    }

    /// The answers a real model gave to 5,000 cards: `SHAPE_REAL` is the CSV of them.
    #[test]
    #[ignore = "reads the answers of a real run"]
    fn real_answers_come_out_as_they_were_asked_for() {
        let path = std::env::var("SHAPE_REAL").expect("SHAPE_REAL");
        let text = std::fs::read_to_string(path).unwrap();
        let rows = crate::evals::csv_records(&text);
        let (mut numbers, mut json, mut right) = (0, 0, 0);
        for row in rows.iter().skip(1) {
            let (id, said) = (row[0].parse::<u64>().unwrap(), row[7].as_str());
            match id % 5 {
                0 => {
                    let kept = tidy(Only::Number, said).unwrap_or_else(|| said.trim().into());
                    numbers += usize::from(sole_number(&kept) == Some(kept.as_str()));
                    right += usize::from(kept == (id * 7 + 3).to_string());
                }
                2 => {
                    let kept = tidy(Only::Json, said).unwrap_or_else(|| said.trim().into());
                    json += usize::from(is_json(&kept));
                }
                _ => {}
            }
        }
        println!("REAL numbers alone {numbers}, right {right}, JSON alone {json}");
        assert_eq!((numbers, right, json), (1_000, 999, 1_000));
    }
}
