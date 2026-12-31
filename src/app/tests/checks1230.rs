//! What the app says and does about an AI's own check (2026-12-30): each was a wrong or
//! unchecked result that looked like a checked one.
use super::*;
use crate::evals::{Check, CheckKind, Suite};
use crate::node::{NodeMode, PromptNode};
use crate::store::RunMode;

fn app() -> App {
    let ctx = egui::Context::default();
    headless_app(&ctx).0
}

fn dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("sc-c1230-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// An answer, its judge (the demo AI gives 5 points) and a node after the judge.
fn judged(pass: f32, stop: bool) -> App {
    let mut a = app();
    batch_scene(
        &mut a,
        RunMode::Chain,
        &[
            (NodeMode::Template, "답"),
            (NodeMode::Judge, "정확한가"),
            (NodeMode::Template, "뒤: {{input}}"),
        ],
        &[(1, 2), (2, 3)],
    );
    a.nodes[1].pass_score = pass;
    a.nodes[1].stop_below = stop;
    a.run_batch();
    batch_to_end(&mut a);
    a
}

/// A verdict below the pass mark is said on the card and at the end of the run; the nodes
/// after it ran as if it had passed, with not a word.
#[test]
fn a_verdict_below_the_mark_is_said_and_may_stop_the_run() {
    let a = judged(8.0, false);
    let said = "평가 5.0점 — 통과 점수 8.0점에 못 미침";
    let note = crate::checked::notice(a.config.lang, &a.nodes[1]).unwrap();
    assert!(note.contains(said), "{note}");
    assert!(a.status.contains(said), "{}", a.status);
    assert!(
        a.nodes[2].output.starts_with("뒤:"),
        "{}",
        a.nodes[2].output
    );

    let a = judged(8.0, true);
    let verdict = &a.nodes[1].output;
    assert!(crate::node::is_failed_output(verdict), "{verdict}");
    assert!(verdict.contains("5.0점이 통과 점수 8.0점에"), "{verdict}");
    assert!(
        verdict.contains("\"score\""),
        "the verdict is kept: {verdict}"
    );
    assert!(
        !a.nodes[2].output.starts_with("뒤:"),
        "{}",
        a.nodes[2].output
    );
    let why = crate::liveground::diagnose(2, &a.nodes, "m", a.config.lang).join("\n");
    assert!(why.contains("고장이 아니라"), "{why}");

    // Passed, or no mark set: nothing to say.
    for a in [judged(5.0, true), judged(0.0, true)] {
        let note = crate::checked::notice(a.config.lang, &a.nodes[1]);
        assert!(note.is_none_or(|n| !n.contains("못 미침")), "{}", a.status);
        assert!(a.nodes[2].output.starts_with("뒤:"));
    }
}

/// The same inside a sub-canvas: the judge set to stop ends it, and the node says why.
#[test]
fn a_judge_set_to_stop_ends_a_sub_canvas() {
    let d = dir("sub");
    for (stop, ends) in [(true, true), (false, false)] {
        let mut inner = app();
        batch_scene(
            &mut inner,
            RunMode::Chain,
            &[
                (NodeMode::Template, "답 {{input}}"),
                (NodeMode::Judge, "정확한가"),
                (NodeMode::Template, "뒤: {{input}}"),
            ],
            &[(1, 2), (2, 3)],
        );
        inner.nodes[1].pass_score = 8.0;
        inner.nodes[1].stop_below = stop;
        let file = d.join("inner.json");
        std::fs::write(&file, inner.snapshot().to_json().unwrap()).unwrap();
        let mut a = app();
        a.add_node("글".into(), "값".into(), true);
        a.nodes[0].mode = NodeMode::Template;
        a.add_node("안".into(), file.display().to_string(), true);
        a.nodes[1].mode = NodeMode::SubCanvas;
        a.nodes[1].add_input(1);
        a.config.mode = RunMode::Chain;
        a.run_batch();
        batch_to_end(&mut a);
        let out = &a.nodes[1].output;
        assert_eq!(crate::node::is_failed_output(out), ends, "{out}");
        assert_eq!(out.contains("뒤:"), !ends, "{out}");
        assert_eq!(out.contains("통과 점수 8.0점"), ends, "{out}");
    }
    let _ = std::fs::remove_dir_all(d);
}

fn suite(checks: Vec<Check>, data: &std::path::Path) -> App {
    let mut a = app();
    a.add_node("답".into(), "답: {{var.city}}".into(), true);
    a.nodes[0].mode = NodeMode::Template;
    a.extras.suites.push(Suite {
        name: "채점".into(),
        dataset: data.display().to_string(),
        checks,
        ..Suite::default()
    });
    a
}

fn check(kind: CheckKind, value: &str) -> Check {
    Check {
        kind,
        value: value.into(),
        ..Check::default()
    }
}

fn forget(a: &App) {
    if let Some(d) = crate::evals::dir(&a.extras.doc_id, "채점") {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// "By AI" asks the model about a row the other checks let through, and a row it gave no
/// verdict on is not counted as a failed one.
#[test]
fn a_suite_grades_by_ai_after_the_other_checks() {
    let d = dir("suite");
    let data = d.join("cases.csv");
    std::fs::write(&data, "city,expected\n서울,서울\n부산,부산\n대구,광주\n").unwrap();
    // The demo AI passes its first rule and says nothing of a second one.
    let rule = check(CheckKind::Ai, "{{expected}}이라고 답한다");
    let mut a = suite(
        vec![check(CheckKind::Contains, "{{expected}}"), rule.clone()],
        &data,
    );
    a.start_suite(0);
    assert!(a.suite_drive.is_some(), "{}", a.status);
    let mut waited = false;
    let start = std::time::Instant::now();
    while a.suite_drive.is_some() {
        assert!(start.elapsed() < std::time::Duration::from_secs(30), "hung");
        a.poll_jobs();
        a.tick_suite();
        if a.suite_drive.as_ref().is_some_and(|s| s.judging.is_some()) && !waited {
            waited = true;
            assert!(!a.run_batch(), "no run between a row and its grading");
        }
    }
    assert!(waited, "a model was asked");
    let runs = crate::evals::list(&a.extras.doc_id, "채점");
    let rows = &runs[0].rows;
    assert_eq!(
        rows.iter().map(|r| r.pass).collect::<Vec<_>>(),
        [true, true, false]
    );
    assert_eq!(
        rows[2].fails,
        ["포함 광주"],
        "the model is not asked about a failed row"
    );
    assert!(!runs[0].stopped && rows.iter().all(|r| r.key.len() == 16));

    // The same checks again: nothing to warn of. Another check: said.
    a.start_suite(0);
    suite_to_end(&mut a);
    assert!(!a.status.contains("검사가 달라"), "{}", a.status);
    a.extras.suites[0].checks.push(rule);
    a.start_suite(0);
    suite_to_end(&mut a);
    let runs = crate::evals::list(&a.extras.doc_id, "채점");
    assert_eq!(
        runs[0].rows.len(),
        1,
        "only the row that failed before it: {:?}",
        runs[0].rows
    );
    assert!(runs[0].stopped);
    assert!(a.status.contains("채점하지 못한 2행"), "{}", a.status);
    assert!(a.status.contains("검사가 달라"), "{}", a.status);
    forget(&a);
    let _ = std::fs::remove_dir_all(d);
}

/// Stopped while the model is grading: the row is left out, and the suite ends at once.
#[test]
fn a_suite_stopped_while_grading_leaves_the_row_out() {
    let d = dir("stop");
    let data = d.join("cases.csv");
    std::fs::write(&data, "city\n서울\n부산\n").unwrap();
    let mut a = suite(vec![check(CheckKind::Ai, "도시 이름이다")], &data);
    a.start_suite(0);
    let start = std::time::Instant::now();
    while a.suite_drive.as_ref().is_some_and(|s| s.judging.is_none()) {
        assert!(start.elapsed() < std::time::Duration::from_secs(30), "hung");
        a.poll_jobs();
        a.tick_suite();
    }
    // One whose answer never comes.
    let (_keep, never) = std::sync::mpsc::channel();
    a.suite_drive
        .as_mut()
        .unwrap()
        .judging
        .as_mut()
        .unwrap()
        .wait_on(never);
    a.tick_suite();
    assert!(a.suite_drive.is_some(), "waits for the verdict");
    a.cancel_all();
    a.tick_suite();
    assert!(a.suite_drive.is_none(), "{}", a.status);
    assert!(a.status.contains("0/0"), "{}", a.status);
    forget(&a);
    let _ = std::fs::remove_dir_all(d);
}

/// A provider that needs a key and has none: the suite says so and does not start.
#[test]
fn a_suite_by_ai_needs_an_ai() {
    let d = dir("nokey");
    let data = d.join("cases.csv");
    std::fs::write(&data, "city\n서울\n").unwrap();
    let mut a = suite(vec![check(CheckKind::Ai, "도시 이름이다")], &data);
    a.config.provider = crate::store::Provider::Claude;
    if a.provider_ready(a.config.provider) {
        return; // A key in this PC's environment: nothing may be sent with it.
    }
    a.start_suite(0);
    assert!(a.suite_drive.is_none());
    assert!(a.status.contains("AI 채점"), "{}", a.status);
    // An empty rule asks no one.
    a.extras.suites[0].checks[0].value = " ".into();
    a.start_suite(0);
    suite_to_end(&mut a);
    assert!(a.status.contains("0/1"), "{}", a.status);
    forget(&a);
    let _ = std::fs::remove_dir_all(d);
}

/// The estimate of a judge has the questions and the texts its candidates were given.
#[test]
fn a_judges_estimate_has_what_it_is_sent() {
    let mut a = app();
    a.add_node("글".into(), "x".into(), true);
    a.nodes[0].mode = NodeMode::Template;
    a.nodes[0].output = "가".repeat(3_000);
    a.add_node("답".into(), "나".repeat(500), true);
    a.nodes[1].add_input(1);
    a.nodes[1].output = "짧은 답".into();
    a.add_node("평가".into(), "정확한가".into(), true);
    a.nodes[2].mode = NodeMode::Judge;
    a.nodes[2].add_input(2);
    a.config.provider = crate::store::Provider::Claude;
    let guess = |a: &App| a.estimate_run(&[3]).nodes[0].input;
    let with = guess(&a);
    assert!((3_400..5_000).contains(&with), "{with}");
    // No more than what is sent of a long one.
    a.nodes[0].output = "가".repeat(200_000);
    let long = guess(&a);
    assert!((30_000..34_000).contains(&long), "{long}");
}

/// A form filled with nothing in some places says which, before and after it is saved.
#[test]
fn a_blank_place_in_a_form_is_named() {
    let blank: Vec<String> = ["위약금", "항목.수량"].map(String::from).to_vec();
    let line = crate::formfill::blank_line(crate::i18n::Lang::Ko, &blank).unwrap();
    assert_eq!(line, "빈 자리 2개: 위약금, 항목.수량");
    assert_eq!(
        crate::formfill::blank_line(crate::i18n::Lang::Ko, &[]),
        None
    );
    // After the saved file's line, which is still read as one.
    let out = format!("[저장됨] C:\\a\\b.docx\n{line}");
    assert_eq!(crate::editwin::saved_files(&out), ["C:\\a\\b.docx"]);
    let form = |blank: Vec<String>| {
        let seen = crate::formcheck::Seen {
            places: vec![],
            filled: Some(Ok(blank)),
        };
        seen.filled.unwrap().unwrap().len()
    };
    assert_eq!(form(blank), 2);
}

/// What the grading model is told of a row's answer: the question with the row in it.
#[test]
fn the_grader_sees_the_question_with_the_row_in_it() {
    let mut a = app();
    let mut n = PromptNode::new(
        1,
        "답".into(),
        "{{var.city}}의 인구는?".into(),
        true,
        [0.0; 2],
    );
    n.output = "모름".into();
    a.nodes.push(n);
    let row = [crate::store::RunVar {
        name: "city".into(),
        value: "부산".into(),
    }];
    let told = a.grounds_of(1, &row);
    assert!(
        told.iter()
            .any(|b| b.source == "question" && b.text.contains("부산의 인구는?")),
        "{told:?}"
    );
}

/// A local AI that gives `answers` in turn (the last one from then on) and keeps what it
/// was sent.
fn local_ai(answers: Vec<&'static str>) -> (String, std::sync::mpsc::Receiver<String>) {
    use std::io::{Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/chat/completions", listener.local_addr().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for (i, mut s) in listener.incoming().flatten().enumerate() {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            let sent = loop {
                let n = s.read(&mut chunk).unwrap_or(0);
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    assert!(n > 0, "a request with no head");
                    continue;
                };
                let long = head.lines().find_map(|l| {
                    let (name, value) = l.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())?
                });
                if n == 0 || long.is_none_or(|long| body.len() >= long) {
                    break body.to_string();
                }
            };
            let said = answers[i.min(answers.len() - 1)];
            let body = serde_json::json!({"choices": [{
                "message": {"role": "assistant", "content": said}, "finish_reason": "stop"
            }]})
            .to_string();
            let _ = tx.send(sent);
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (url, rx)
}

/// What goes out for a judge on the canvas: the question and the text its candidate had.
#[test]
fn a_judge_on_the_canvas_is_sent_the_question_and_the_text() {
    let verdict =
        r#"{"analysis":"","scores":[{"candidate":1,"reason":"틀림","score":2}],"winner":1}"#;
    let (url, sent) = local_ai(vec!["340만 명", verdict]);
    let mut a = app();
    batch_scene(
        &mut a,
        RunMode::Chain,
        &[
            (NodeMode::Template, "부산에는 325만 명이 산다."),
            (NodeMode::Normal, "부산 사람은 몇 명인가?"),
            (NodeMode::Judge, "정확한가"),
        ],
        &[(1, 2), (2, 3)],
    );
    a.config.provider = crate::store::Provider::DeepSeek;
    a.config.endpoint = url;
    a.config.model = "m".to_string();
    a.session_key = "test-key".to_string();
    a.run_batch();
    batch_to_end(&mut a);
    let sent: Vec<String> = sent.try_iter().collect();
    assert_eq!(sent.len(), 2, "{}", a.nodes[2].output);
    for words in [
        "부산 사람은 몇 명인가?",
        "325만 명이 산다",
        "340만 명",
        "reference",
    ] {
        assert!(sent[1].contains(words), "{words}: {}", sent[1]);
    }
    assert_eq!(crate::exec::output_score(&a.nodes[2].output), Some(2.0));
}

/// The same inside a sub-canvas, whose first node answers from what the canvas was given.
#[test]
fn a_judge_in_a_sub_canvas_is_sent_what_the_canvas_was_given() {
    let d = dir("sub-sent");
    let verdict =
        r#"{"analysis":"","scores":[{"candidate":1,"reason":"틀림","score":2}],"winner":1}"#;
    let (url, sent) = local_ai(vec!["340만 명", verdict]);
    let mut inner = app();
    batch_scene(
        &mut inner,
        RunMode::Chain,
        &[
            (NodeMode::Normal, "부산 사람은 몇 명인가?"),
            (NodeMode::Judge, "정확한가"),
        ],
        &[(1, 2)],
    );
    let file = d.join("inner.json");
    std::fs::write(&file, inner.snapshot().to_json().unwrap()).unwrap();
    let mut a = app();
    a.add_node("글".into(), "부산에는 325만 명이 산다.".into(), true);
    a.nodes[0].mode = NodeMode::Template;
    a.add_node("안".into(), file.display().to_string(), true);
    a.nodes[1].mode = NodeMode::SubCanvas;
    a.nodes[1].add_input(1);
    a.config.mode = RunMode::Chain;
    a.config.provider = crate::store::Provider::DeepSeek;
    a.config.endpoint = url;
    a.config.model = "m".to_string();
    a.session_key = "test-key".to_string();
    a.run_batch();
    batch_to_end(&mut a);
    let sent: Vec<String> = sent.try_iter().collect();
    assert_eq!(sent.len(), 2, "{}", a.nodes[1].output);
    for words in ["부산 사람은 몇 명인가?", "325만 명이 산다", "340만 명"] {
        assert!(sent[1].contains(words), "{words}: {}", sent[1]);
    }
    let _ = std::fs::remove_dir_all(d);
}

/// What goes out to grade a row: its case, the question it was asked and the answer. Its
/// cost counts against the limits before the first row.
#[test]
fn a_rows_grader_is_sent_the_question_and_counted_in_the_limits() {
    let d = dir("suite-sent");
    let data = d.join("cases.csv");
    std::fs::write(&data, "city\n부산\n").unwrap();
    let verdict = r#"{"checks":[{"number":1,"reason":"틀림","verdict":"fail"}]}"#;
    let (url, sent) = local_ai(vec!["340만 명", "340만 명", verdict]);
    let mut a = suite(vec![check(CheckKind::Ai, "인구가 맞다")], &data);
    a.nodes[0].mode = NodeMode::Normal;
    a.nodes[0].prompt = "{{var.city}}의 인구는 몇 명인가?".into();
    a.config.provider = crate::store::Provider::DeepSeek;
    a.config.endpoint = url;
    a.config.model = "m".to_string();
    a.session_key = "test-key".to_string();
    let row = a.estimate_run(&[a.nodes[0].id]).tokens();
    // Room for the row's own answer and none for its grading.
    a.config.budget_tokens = row + 1;
    a.start_suite(0);
    assert!(
        a.suite_drive.is_none() && a.status.contains("상한"),
        "{}",
        a.status
    );
    let by_ai = std::mem::replace(
        &mut a.extras.suites[0].checks,
        vec![check(CheckKind::Contains, "명")],
    );
    a.start_suite(0);
    assert!(a.suite_drive.is_some(), "{}", a.status);
    suite_to_end(&mut a);
    assert!(a.status.contains("1/1"), "{}", a.status);
    a.extras.suites[0].checks = by_ai;
    a.config.budget_tokens = 0;
    a.start_suite(0);
    suite_to_end(&mut a);
    assert!(a.status.contains("0/1"), "{}", a.status);
    let sent: Vec<String> = sent.try_iter().collect();
    assert_eq!(sent.len(), 3);
    for words in ["부산의 인구는 몇 명인가?", "340만 명", "인구가 맞다"] {
        assert!(sent[2].contains(words), "{words}: {}", sent[2]);
    }
    forget(&a);
    let _ = std::fs::remove_dir_all(d);
}
