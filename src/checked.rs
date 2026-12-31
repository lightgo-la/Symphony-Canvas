//! What a card says about its own answer, and what a judge is given to judge by: the
//! question and the text the candidates answered from, a best score below the pass mark,
//! and the fields an extraction left empty.

use crate::i18n::{Lang, t};
use crate::llm::ContextBlock;
use crate::node::{NodeMode, PromptNode};
use crate::store::RunVar;

/// Most characters of a candidate's question a judge is sent.
const QUESTION_CHARS: usize = 8_000;
/// Most characters of what the candidates were given to answer from, all blocks together.
pub(crate) const GROUND_CHARS: usize = 30_000;
/// What stands where a block was cut.
const REST_LEFT_OUT: &str = "[… the rest is left out here]";

/// A card's answer longer than this is not looked at for a number or JSON alone.
const SHAPED_BYTES: usize = 20_000;
/// Characters of what the AI wrote that show over the line about what was kept of it.
const SAID_SHOWN: usize = 1_000;

const QUESTION: &str = "question";
const REFERENCE: &str = "reference";

fn head(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((cut, _)) => format!("{}\n{REST_LEFT_OUT}", &text[..cut]),
        None => text.to_string(),
    }
}

/// What a model node was asked: its standing instruction (its own, or its mode's) and its
/// prompt, with the run's variables filled in. None for a node that asks no model.
fn question_of(node: &PromptNode, vars: &[RunVar], lang: Lang) -> Option<String> {
    if !node.mode.calls_provider() {
        return None;
    }
    let fill = |s: &str| crate::runctl::fill_vars(s, vars).unwrap_or_else(|_| s.to_string());
    let system = match node.system.trim() {
        "" => node.mode.system_preset_in(lang).unwrap_or_default(),
        own => fill(own),
    };
    let prompt = match node.mode {
        NodeMode::Extract => crate::exec::extract_prompt(&node.prompt),
        _ => fill(&node.prompt),
    };
    let asked = format!("{}\n\n{}", system.trim(), prompt.trim());
    let asked = asked.trim();
    (!asked.is_empty()).then(|| head(asked, QUESTION_CHARS))
}

/// What a judge needs besides the candidates: what each was asked, and the text each was
/// given to answer from. Seeing only the answers, a judge passed 15 of 16 wrong ones.
/// `fed` is the text a node that starts a sub-canvas is given from outside.
pub(crate) fn grounds(
    judge: &PromptNode,
    nodes: &[PromptNode],
    vars: &[RunVar],
    lang: Lang,
    fed: &dyn Fn(&PromptNode) -> Option<String>,
) -> Vec<ContextBlock> {
    let ids = crate::node::direct_input_ids(judge, nodes);
    let candidates: Vec<(usize, &PromptNode)> = ids
        .iter()
        .enumerate()
        .filter_map(|(i, id)| Some((i + 1, nodes.iter().find(|n| n.id == *id)?)))
        .collect();
    let mut asked: Vec<(String, Vec<String>)> = Vec::new();
    let mut given: Vec<ContextBlock> = Vec::new();
    let mut unshown: Vec<String> = Vec::new();
    for (n, node) in &candidates {
        let Some(question) = question_of(node, vars, lang) else {
            continue;
        };
        match asked.iter_mut().find(|(q, _)| *q == question) {
            Some((_, who)) => who.push(n.to_string()),
            None => asked.push((question, vec![n.to_string()])),
        }
        let before = crate::node::ancestor_context(node, nodes);
        let fed = fed(node).map(|text| ContextBlock::new("input", text));
        for block in fed.into_iter().chain(before).chain(node.context.clone()) {
            let known = given.iter().any(|b| b.text == block.text)
                || candidates.iter().any(|(_, c)| c.output == block.text);
            if !known && !block.text.trim().is_empty() {
                let name = block.source.trim_start_matches("chain:");
                given.push(ContextBlock::new(
                    format!("{REFERENCE}: {name}"),
                    block.text,
                ));
            }
        }
        for file in &node.attachments {
            let name = std::path::Path::new(file)
                .file_name()
                .map_or_else(|| file.clone(), |n| n.to_string_lossy().into_owned());
            if !unshown.contains(&name) {
                unshown.push(name);
            }
        }
    }
    let shared = asked.len() == 1 && asked[0].1.len() == candidates.len();
    let mut out: Vec<ContextBlock> = asked
        .into_iter()
        .map(|(question, who)| {
            let label = if shared {
                QUESTION.to_string()
            } else {
                format!("{QUESTION} for candidate {}", who.join(", "))
            };
            ContextBlock::new(label, question)
        })
        .collect();
    // Each block an even share of what is left: a short one leaves its rest to the others.
    let mut left = GROUND_CHARS;
    let count = given.len();
    for (i, block) in given.into_iter().enumerate() {
        let share = left / (count - i);
        let text = head(&block.text, share);
        left -= block.text.chars().count().min(share);
        out.push(ContextBlock::new(block.source, text));
    }
    if !unshown.is_empty() {
        out.push(ContextBlock::new(
            format!("{REFERENCE}: files"),
            format!(
                "The candidates were also given these files, which are not shown here: {}",
                unshown.join(", ")
            ),
        ));
    }
    out
}

/// How a judge is to use the blocks of [`grounds`]; empty when there are none.
pub(crate) fn grounds_note(blocks: &[ContextBlock]) -> String {
    if !blocks.iter().any(|b| b.source.starts_with(QUESTION)) {
        return String::new();
    }
    let given = if blocks.iter().any(|b| b.source.starts_with(REFERENCE)) {
        "The \"reference: …\" blocks are the text they were given to answer from. Check every \
         fact and number of a candidate against them"
    } else {
        "First work out for yourself what a right answer has to say, then check every fact and \
         number of a candidate"
    };
    format!(
        "The \"question\" block is what the candidates were asked. {given}, and name in its \
         reason what is wrong or missing. A candidate that gets a fact wrong, says something \
         the reference does not, or does not answer the question scores 3 or less however well \
         it is written, unless the criteria say that facts do not matter.\n"
    )
}

/// The best score of the judge's answer `node` holds, when it is below the pass mark.
pub(crate) fn below_pass(node: &PromptNode) -> Option<f64> {
    if node.mode != NodeMode::Judge || node.pass_score <= 0.0 {
        return None;
    }
    crate::exec::output_score(&node.output).filter(|s| *s < f64::from(node.pass_score))
}

/// The message of a verdict below the pass mark (`key` holds `{score}` and `{pass}`).
pub(crate) fn score_words(lang: Lang, key: &'static str, score: f64, pass: f32) -> String {
    t(lang, key)
        .replace("{score}", &format!("{score:.1}"))
        .replace("{pass}", &format!("{pass:.1}"))
}

/// The words of a judge that ends the run where it stands: its best score is below the pass
/// mark, and it is set to let nothing after it go on. Its verdict stays under them.
pub(crate) fn stopped_here(lang: Lang, node: &PromptNode) -> Option<String> {
    let score = below_pass(node).filter(|_| node.stop_below)?;
    let why = score_words(
        lang,
        "[오류] 평가 {score}점이 통과 점수 {pass}점에 못 미쳐 여기서 멈췄습니다",
        score,
        node.pass_score,
    );
    Some(format!("{why}\n\n{}", node.output))
}

/// Whether `node` holds what [`stopped_here`] wrote: an error with the verdict under it.
pub(crate) fn was_stopped(node: &PromptNode) -> bool {
    node.mode == NodeMode::Judge
        && node.stop_below
        && crate::node::is_failed_output(&node.output)
        && node.output.find('{').is_some_and(|at| {
            crate::exec::output_score(&node.output[at..])
                .is_some_and(|score| score < f64::from(node.pass_score))
        })
}

/// The items of the list `node` went through, and how many of them failed, when some did.
pub(crate) fn map_failures(node: &PromptNode) -> Option<(usize, usize)> {
    if node.mode != NodeMode::Map || !node.output.contains(crate::exec::MAP_ITEM_ERROR.trim()) {
        return None;
    }
    let (items, failed) = crate::exec::map_items(&node.output);
    (failed > 0).then_some((items, failed))
}

/// What a finished card has to say about its answer besides the answer.
fn look(lang: Lang, node: &PromptNode) -> Option<String> {
    if node.output.trim().is_empty() || crate::node::is_failed_output(&node.output) {
        return None;
    }
    let listed = |key: &'static str, names: &[String]| {
        let shown: Vec<&str> = names.iter().map(String::as_str).collect();
        t(lang, key)
            .replace("{n}", &names.len().to_string())
            .replace("{names}", &crate::state::some_names(&shown))
    };
    let mut said = Vec::new();
    match node.mode {
        NodeMode::Judge => {
            if let Some(score) = below_pass(node) {
                let key = "평가 {score}점 — 통과 점수 {pass}점에 못 미침";
                said.push(score_words(lang, key, score, node.pass_score));
            }
            let left = crate::exec::unscored(&node.output);
            if !left.is_empty() {
                said.push(listed("점수를 받지 못한 후보 {n}개: {names}", &left));
            }
        }
        NodeMode::Extract => {
            let (empty, odd) = crate::exec::extract_gaps(&node.prompt, &node.output);
            if !empty.is_empty() {
                said.push(listed("빈 항목 {n}개: {names}", &empty));
            }
            if !odd.is_empty() {
                said.push(listed("형식이 다른 항목 {n}개: {names}", &odd));
            }
        }
        NodeMode::Map => {
            if let Some((items, failed)) = map_failures(node) {
                said.push(
                    t(lang, "목록 {n}개 중 {m}개 실패")
                        .replace("{n}", &items.to_string())
                        .replace("{m}", &failed.to_string()),
                );
            }
        }
        _ => {
            if let Some(only) = crate::shape::asked_of(node)
                && !node.whole_answer
                && !node.output_edited
                && !crate::shape::is_alone(only, &node.output)
            {
                said.push(
                    match only {
                        crate::shape::Only::Number => {
                            t(lang, "숫자만 달라고 했는데 다른 글이 섞여 있습니다")
                        }
                        crate::shape::Only::Json => {
                            t(lang, "JSON만 달라고 했는데 JSON으로 읽히지 않습니다")
                        }
                    }
                    .to_string(),
                );
            }
        }
    }
    (!said.is_empty()).then(|| said.join(" · "))
}

type NoticeKey = (crate::liveground::TextKey, u64, u32, Lang);

thread_local! {
    /// Per node: what its answer was looked over as, and what that gave. The cards ask for
    /// it at every frame, and an answer can be long.
    static NOTICES: std::cell::RefCell<std::collections::HashMap<usize, (NoticeKey, Option<String>)>> =
        std::cell::RefCell::default();
}

/// [`look`], kept until the answer or what it was asked for changes.
pub(crate) fn notice(lang: Lang, node: &PromptNode) -> Option<String> {
    use std::hash::{Hash, Hasher};
    // An answer asked for as a number or JSON alone is short: a long one is not looked at.
    let shaped = node.mode.is_plain_call() && node.output.len() <= SHAPED_BYTES;
    if !shaped
        && !matches!(
            node.mode,
            NodeMode::Judge | NodeMode::Extract | NodeMode::Map
        )
    {
        return None;
    }
    let mut asked = std::collections::hash_map::DefaultHasher::new();
    let edited = node.output_edited || node.whole_answer;
    (node.mode == NodeMode::Judge, &node.prompt, edited).hash(&mut asked);
    node.system.hash(&mut asked);
    let key = (
        crate::liveground::text_key(&node.output),
        asked.finish(),
        node.pass_score.to_bits(),
        lang,
    );
    NOTICES.with_borrow_mut(|kept| {
        if let Some((_, said)) = kept.get(&node.id).filter(|(k, _)| *k == key) {
            return said.clone();
        }
        // Cards that are gone: another canvas has other ids.
        if kept.len() > 5_000 {
            kept.clear();
        }
        let said = look(lang, node);
        kept.insert(node.id, (key, said.clone()));
        said
    })
}

/// The line under a card's answer that says what [`notice`] found.
pub(crate) fn notice_row(ui: &mut eframe::egui::Ui, lang: Lang, node: &PromptNode, busy: bool) {
    use eframe::egui;
    if busy {
        return;
    }
    if let Some(said) = notice(lang, node) {
        let said = egui::RichText::new(said).color(crate::theme::warn_ink(ui));
        ui.add(egui::Label::new(said).wrap());
    }
}

/// The line under an answer the app kept only a number or JSON of, with what the AI wrote.
/// True when the person wants that back.
pub(crate) fn tidied_row(
    ui: &mut eframe::egui::Ui,
    lang: Lang,
    node: &PromptNode,
    busy: bool,
) -> bool {
    use eframe::egui;
    let Some(whole) = node.said.as_ref().filter(|_| tidied(node) && !busy) else {
        return false;
    };
    let said = match crate::shape::asked_of(node) {
        Some(crate::shape::Only::Json) => "부탁한 대로 JSON만 남겼습니다",
        _ => "부탁한 대로 숫자만 남겼습니다",
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(crate::theme::subtle(t(lang, said)))
            .on_hover_text(whole.chars().take(SAID_SHOWN).collect::<String>());
        ui.add(egui::Button::new(t(lang, "AI가 쓴 그대로")).small())
            .on_hover_text(t(
                lang,
                "앞뒤에 있던 글까지 되돌리고, 이 노드의 답은 다음부터 정리하지 않습니다",
            ))
            .clicked()
    })
    .inner
}

/// Whether the answer there now is what was left of the one in `said`.
pub(crate) fn tidied(node: &PromptNode) -> bool {
    !node.output_edited
        && !node.output.is_empty()
        && node.said.as_ref().is_some_and(|s| s.contains(&node.output))
}

impl crate::state::App {
    /// Puts back all the AI wrote in place of what was kept of it, and leaves the node's
    /// answers as they are from now on.
    pub(crate) fn put_back_whole(&mut self, id: usize) {
        let there = self.nodes.iter().any(|n| n.id == id && tidied(n));
        if !there || self.pending.contains_key(&id) {
            return;
        }
        self.push_undo();
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id)
            && let Some(whole) = node.said.take()
        {
            node.output = whole;
            node.whole_answer = true;
        }
        self.mark_dirty();
        let said = "AI가 쓴 답으로 되돌렸습니다. 이 노드의 답은 이제 정리하지 않습니다.";
        self.status = t(self.config.lang, said).to_string();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: usize, mode: NodeMode, prompt: &str, inputs: &[usize], output: &str) -> PromptNode {
        let mut n = PromptNode::new(id, format!("n{id}"), prompt.to_string(), true, [0.0; 2]);
        n.mode = mode;
        n.inputs = inputs.to_vec();
        n.output = output.to_string();
        n
    }

    fn told(judge: usize, nodes: &[PromptNode]) -> Vec<(String, String)> {
        let judge = nodes.iter().find(|n| n.id == judge).unwrap();
        let vars = [RunVar {
            name: "city".to_string(),
            value: "부산".to_string(),
        }];
        grounds(judge, nodes, &vars, Lang::Ko, &|_| None)
            .into_iter()
            .map(|b| (b.source, b.text))
            .collect()
    }

    /// A judge is sent the question and the text its candidates answered from: seeing only
    /// the answers it passed 15 of 16 wrong ones.
    #[test]
    fn a_judge_is_told_what_was_asked_and_given() {
        let text = node(1, NodeMode::Template, "x", &[], "부산 인구는 325만 명이다.");
        let a = node(
            2,
            NodeMode::Normal,
            "{{var.city}} 인구는?",
            &[1],
            "340만 명",
        );
        let b = node(
            3,
            NodeMode::Normal,
            "{{var.city}} 인구는?",
            &[1],
            "325만 명",
        );
        let judge = node(4, NodeMode::Judge, "정확한가", &[2, 3], "");
        let nodes = [text, a, b, judge];
        let got = told(4, &nodes);
        assert_eq!(got.len(), 2, "{got:?}");
        assert_eq!(got[0].0, "question");
        assert!(got[0].1.ends_with("부산 인구는?"), "{got:?}");
        assert!(
            got[1].0.starts_with("reference: ") && got[1].1.contains("325만"),
            "{got:?}"
        );
        let note = grounds_note(&grounds(&nodes[3], &nodes, &[], Lang::Ko, &|_| None));
        assert!(
            note.contains("question") && note.contains("reference"),
            "{note}"
        );
        assert!(grounds_note(&[]).is_empty() || !grounds_note(&[]).contains("reference"));

        // Asked different things: each question names its candidates.
        let mut nodes = nodes;
        nodes[2].prompt = "인구를 표로".to_string();
        let names: Vec<String> = told(4, &nodes).into_iter().map(|b| b.0).collect();
        assert_eq!(
            names[..2],
            ["question for candidate 1", "question for candidate 2"]
        );

        // A node that asks no AI has no question, and a candidate is no ground of another:
        // only the text both come from is.
        nodes[1].mode = NodeMode::Template;
        nodes[2].inputs = vec![2];
        let got = told(4, &nodes);
        assert_eq!(
            (got.len(), got[0].0.as_str()),
            (2, "question for candidate 2"),
            "{got:?}"
        );
        assert!(!got.iter().any(|b| b.1 == "340만 명"), "{got:?}");

        // Files are named: the judge does not see them.
        nodes[2].attachments = vec!["C:/a/표.xlsx".to_string()];
        let got = told(4, &nodes);
        assert!(
            got.iter()
                .any(|b| b.0 == "reference: files" && b.1.contains("표.xlsx")),
            "{got:?}"
        );
    }

    /// A long text is cut to its share, and says so.
    #[test]
    fn long_grounds_share_the_room() {
        let long = node(1, NodeMode::Template, "x", &[], &"가".repeat(100_000));
        let short = node(2, NodeMode::Template, "x", &[], "짧은 근거");
        let answer = node(3, NodeMode::Normal, &"나".repeat(20_000), &[1, 2], "답");
        let judge = node(4, NodeMode::Judge, "", &[3], "");
        let got = told(4, &[long, short, answer, judge]);
        let size = |s: &str| s.chars().count();
        assert!(
            size(&got[0].1) <= QUESTION_CHARS + 60,
            "{}",
            size(&got[0].1)
        );
        let given: usize = got[1..].iter().map(|b| size(&b.1)).sum();
        assert!((14_000..=GROUND_CHARS + 60).contains(&given), "{given}");
        assert!(got.iter().any(|b| b.1 == "짧은 근거"), "whole");
        assert_eq!(
            got.iter().filter(|b| b.1.ends_with(REST_LEFT_OUT)).count(),
            2
        );
    }

    #[test]
    fn an_extraction_says_which_fields_came_empty() {
        let spec = "이름\n금액 (number)\n재방문 (boolean)";
        let of = |out: &str| notice(Lang::Ko, &node(1, NodeMode::Extract, spec, &[], out));
        let all = r#"{"이름":"김","금액":0,"재방문":false}"#;
        assert_eq!(of(all), None, "0 and no are values");
        let said = of(r#"{"이름":"","금액":null,"재방문":true}"#).unwrap();
        assert!(
            said.contains("빈 항목 2개") && said.contains("이름") && said.contains("금액"),
            "{said}"
        );
        let said = of(r#"{"이름":"김","금액":"많이","재방문":true}"#).unwrap();
        assert!(said.contains("형식이 다른 항목 1개: 금액"), "{said}");
        // Neither an error nor another kind of node has anything to say.
        assert_eq!(of("[오류] x"), None);
        let other = node(1, NodeMode::Normal, spec, &[], r#"{"이름":""}"#);
        assert_eq!(notice(Lang::Ko, &other), None);
    }
}
