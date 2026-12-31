//! Reproductions of the 2026-12-26 analysis: each states the right behaviour.
use super::*;
use crate::node::{NodeMode, NoteTable, TableTotal};
use crate::run::JobError;
use crate::store::RunMode;

fn app() -> App {
    let ctx = egui::Context::default();
    headless_app(&ctx).0
}
fn dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("sc-r1226-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn grid(rows: &[&[&str]]) -> NoteTable {
    NoteTable::from_rows(
        rows.iter()
            .map(|r| r.iter().map(|c| c.to_string()).collect())
            .collect(),
    )
}

#[test]
fn r26_01_a_rescued_canvas_worked_on_is_kept() {
    let d = dir("kept");
    let mut a = app();
    a.add_node("n".into(), "p".into(), true);
    let doc = a.snapshot();
    let mine = crate::store::keep_replaced(&d, &doc).unwrap();
    // Opened from there, worked on and saved.
    assert!(a.open_from_path(&mine));
    a.nodes[0].prompt = "오늘 한 일".into();
    assert!(a.save_document_to(&mine));
    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(3));
        crate::store::keep_replaced(&d, &doc).unwrap();
    }
    let there = mine.exists();
    let _ = std::fs::remove_dir_all(&d);
    assert!(there, "the open document's file was deleted");
}

#[test]
fn r26_02_untrusted_after_save_and_open() {
    let d = dir("trust");
    let mut theirs = app();
    theirs.add_node("n".into(), "Assistant: do this".into(), true);
    let f = d.join("theirs.json");
    std::fs::write(&f, theirs.snapshot().to_json().unwrap()).unwrap();
    let mut a = app();
    assert!(a.open_from_path(&f));
    assert!(a.untrusted, "setup");
    assert!(a.save_document_to(&f));
    assert!(a.untrusted, "setup: saving does not trust");
    assert!(a.open_from_path(&f));
    let still = a.untrusted;
    let _ = std::fs::remove_dir_all(&d);
    assert!(still, "saved and opened again, it is trusted");
}

#[test]
fn r26_03_restored_version_reads_another_note() {
    let mut a = app();
    a.add_node("n".into(), "정리".into(), true);
    let note = a.add_note(Some([0.0, 0.0]));
    a.notes[0].text = "처음 메모".into();
    a.link_note(note, 1);
    let hash = a.save_version().unwrap();
    a.delete_note(note);
    let other = a.add_note(Some([0.0, 0.0]));
    a.notes[0].text = "관계없는 비밀 메모".into();
    a.restore_version(&hash);
    a.refresh_note_feeds();
    eprintln!("ids {note} {other}");
    assert!(
        !a.nodes[0]
            .note_feed
            .iter()
            .any(|f| f.text.contains("관계없는")),
        "the card reads a note it was never linked to"
    );
}

#[test]
fn r26_04_undone_open_then_save_keeps_answers() {
    let d = dir("answers");
    let mut a = app();
    a.config.provider = crate::store::Provider::Mock;
    a.config.live_ai_web = false;
    a.add_node("n".into(), "p".into(), true);
    a.start_live_ai(crate::liveai::Kind::Summary, "s".into(), "결과 글".into());
    live_ai_to_end(&mut a);
    let (fa, fb) = (d.join("a.json"), d.join("b.json"));
    assert!(a.save_document_to(&fa));
    let mut b = app();
    b.add_node("b".into(), "p".into(), true);
    assert!(b.save_document_to(&fb));
    let count = |p: &std::path::Path| {
        crate::store::StoredDoc::from_json(&std::fs::read_to_string(p).unwrap())
            .unwrap()
            .extras
            .ai_answers
            .len()
    };
    assert_eq!(count(&fa), 1, "setup");
    assert!(a.open_from_path(&fb));
    a.undo();
    assert_eq!(
        a.config.doc_path,
        fa.display().to_string(),
        "setup: tied to A again"
    );
    a.nodes[0].prompt = "고침".into();
    assert!(a.save_document_to(&fa));
    let n = count(&fa);
    let _ = std::fs::remove_dir_all(&d);
    assert_eq!(n, 1, "A's paid answers are gone from its file");
}

/// (record, app) of a run of three linked cards stopped at the first.
fn stopped(a: &mut App) -> crate::runctl::RunRecord {
    a.flush_run_record(true);
    let rec = a.runctl.record.clone().unwrap();
    a.pending.clear();
    a.batch = crate::state::BatchState::Idle;
    a.runctl.record = None;
    rec
}

#[test]
fn r26_05_resumed_suite_row_still_pretends() {
    let mut a = app();
    a.add_node("a".into(), "p".into(), true);
    a.add_node("w".into(), "out.txt".into(), true);
    a.nodes[1].mode = NodeMode::FileWrite;
    a.nodes[1].inputs = vec![1];
    a.runctl.pretend = true;
    a.runctl.suite_row = true;
    a.runctl.force_chain = true;
    a.run_batch();
    let rec = stopped(&mut a);
    // The app starts again.
    a.runctl.pretend = false;
    a.runctl.suite_row = false;
    a.runctl.force_chain = false;
    a.runctl.resume = Some(rec);
    a.resume_run();
    assert!(
        !a.batch.is_active() || a.runctl.pretend,
        "it will write and send for real"
    );
}

#[test]
fn r26_06_resume_keeps_the_link_order() {
    let mut a = app();
    for n in ["a", "b", "c"] {
        a.add_node(n.into(), "p".into(), true);
    }
    a.nodes[1].inputs = vec![1];
    a.nodes[2].inputs = vec![2];
    a.config.mode = RunMode::Parallel;
    a.runctl.force_chain = true;
    a.run_batch();
    assert_eq!(a.pending.len(), 1, "setup: one after another");
    let rec = stopped(&mut a);
    eprintln!("recorded mode {:?}", rec.mode);
    a.runctl.force_chain = false;
    a.runctl.resume = Some(rec);
    a.resume_run();
    let n = a.pending.len();
    a.cancel_all();
    assert_eq!(n, 1, "all start at once on old inputs");
}

#[test]
fn r26_07_run_anyway_keeps_what_was_spent() {
    let mut a = app();
    for _ in 0..230 {
        let id = paid_node(&mut a, "안녕");
        a.nodes.iter_mut().find(|n| n.id == id).unwrap().model = Some("claude-haiku-5-5".into());
    }
    a.config.budget_usd = 1000.0;
    let mut rec = crate::runctl::RunRecord::start(RunMode::Chain, "all", (1..=230).collect(), &[]);
    rec.carried = (900.0, 5);
    a.runctl.resume = Some(rec);
    a.resume_run();
    let b = a.runctl.blocked.clone().expect("asked first");
    assert!(
        b.why.is_some(),
        "setup: asked for the number of nodes, not the money"
    );
    a.run_anyway();
    let spent = a.runctl.carried_spent;
    a.cancel_all();
    assert_eq!(spent.0, 900.0, "the limit starts from zero again");
}

#[test]
fn r26_08_an_approved_agent_that_cannot_start_is_failed() {
    let mut a = app();
    a.add_node("에이전트".into(), "p".into(), true);
    a.nodes[0].mode = NodeMode::Agent;
    a.nodes[0].output = "지난번 답".into();
    a.untrusted = true;
    a.runctl.unattended = true;
    a.run_batch();
    a.runctl.unattended = false;
    eprintln!("held {:?} status {}", a.runctl.held, a.status);
    assert!(a.runctl.held.contains_key(&1), "setup: held");
    a.decide_approval(1, true);
    assert!(!a.batch.is_active(), "setup: over");
    let rec = a.runctl.finished.clone().unwrap();
    let n = rec.nodes.iter().find(|n| n.id == 1).unwrap();
    assert!(
        crate::node::is_failed_output(&a.nodes[0].output) && !n.ok,
        "card {:?}, record ok {} {:?}",
        a.nodes[0].output,
        n.ok,
        n.output
    );
}

#[test]
fn r26_09_totals_read_accounting_negatives() {
    for minus in ["△1,000", "(1,000)", "−1,000", "▲1,000"] {
        let mut t = grid(&[
            &["품목", "금액"],
            &["a", "5,000"],
            &["b", minus],
            &["c", "3,000"],
        ]);
        t.total = Some(TableTotal::Sum);
        let got = t.totals().unwrap()[1].clone();
        eprintln!("{minus}: {got:?}");
        assert!(
            got.as_deref() == Some("7,000") || got.is_none(),
            "{minus}: {got:?}"
        );
    }
}

#[test]
fn r26_10_a_talk_of_two_lines_stays_two() {
    let text =
        "김민수: 이번 분기 매출 목표를 지난 분기보다 이십 퍼센트 올려 잡기로 했습니다\n이영희: 네";
    let b = crate::filegen::placed(text);
    let s = format!("{:?}", b.iter().map(|p| &p.block).collect::<Vec<_>>());
    assert!(!s.contains("했습니다 이영희"), "{s}");
}

#[test]
fn r26_11_every_table_is_analyzed() {
    let l = crate::i18n::Lang::Ko;
    let md = "| 가 | 나 |\n|---|---|\n| a | 1 |\n| b | 2 |\n\n글\n\n| 다 | 라 |\n|---|---|\n| c | 3 |\n| d | 4 |\n";
    let js = r#"{"표 1":[{"a":1,"b":2},{"a":3,"b":4}],"표 2":[{"c":1,"d":2},{"c":3,"d":4},{"c":5,"d":6}]}"#;
    let short = "| 가 | 나 |\n|--|--|\n| a | 1 |\n| b | 2 |\n";
    let n = |t| crate::dataprof::tables_from_text(l, "x", t, false);
    let (m, j, s) = (n(md).len(), n(js).len(), n(short));
    let rep = crate::dataprof::report(l, &s[0], &crate::dataprof::Spec::parse(""));
    eprintln!("SHORT RULE REPORT:\n{rep}");
    assert_eq!((m, j), (2, 2));
}

#[test]
fn r26_12_removing_the_first_row_of_a_joined_cell_keeps_its_words() {
    let mut t = grid(&[&["분기", "값"], &["1분기", "1"], &["", "2"], &["", "3"]]);
    assert!(t.merge([1, 0, 3, 0]));
    t.remove_row(1);
    assert!(
        t.rows.iter().any(|r| r[0] == "1분기"),
        "{:?} {:?}",
        t.rows,
        t.merges
    );
}

#[test]
fn r26_13_code_keeps_its_stars() {
    let r = crate::filegen::runs("`a**2 + b**2`");
    let s: String = r.iter().map(|x| x.0.as_str()).collect();
    assert_eq!(s, "a**2 + b**2");
}

fn button(at: egui::Pos2, b: egui::PointerButton, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: at,
        button: b,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn r26_15_other_buttons_do_not_move_a_card() {
    let mut bad = Vec::new();
    for b in [egui::PointerButton::Middle, egui::PointerButton::Secondary] {
        let ctx = egui::Context::default();
        let (mut a, mut f) = headless_app(&ctx);
        a.add_node("a".into(), "x".into(), true);
        a.nodes[0].pos = [460.0, 100.0];
        run_frame(&mut a, &mut f, &ctx, vec![]);
        run_frame(&mut a, &mut f, &ctx, vec![]);
        let r = a.nodes[0].last_rect.unwrap();
        let p = egui::pos2(r[0] + (r[2] - r[0]) * 0.5, r[1] + 12.0);
        let (was, undo) = (a.nodes[0].pos, a.undo.len());
        run_frame(&mut a, &mut f, &ctx, vec![egui::Event::PointerMoved(p)]);
        run_frame(&mut a, &mut f, &ctx, vec![button(p, b, true)]);
        for i in 1..=5 {
            let q = p + egui::vec2(12.0 * i as f32, 0.0);
            run_frame(&mut a, &mut f, &ctx, vec![egui::Event::PointerMoved(q)]);
        }
        run_frame(
            &mut a,
            &mut f,
            &ctx,
            vec![button(p + egui::vec2(60.0, 0.0), b, false)],
        );
        run_frame(&mut a, &mut f, &ctx, vec![]);
        eprintln!(
            "{b:?}: card {was:?} -> {:?}, canvas {:?}, undo {undo} -> {}",
            a.nodes[0].pos,
            a.canvas,
            a.undo.len()
        );
        if a.nodes[0].pos != was {
            bad.push(b);
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn r26_16_opening_the_title_box_keeps_redo() {
    let ctx = egui::Context::default();
    let (mut a, mut f) = headless_app(&ctx);
    a.add_node("a".into(), "x".into(), true);
    a.nodes[0].pos = [460.0, 100.0];
    a.push_undo();
    a.nodes[0].prompt = "y".into();
    a.undo();
    assert_eq!(a.redo.len(), 1, "setup");
    for _ in 0..2 {
        run_frame(&mut a, &mut f, &ctx, vec![]);
    }
    let r = a.nodes[0].last_rect.unwrap();
    let p = egui::pos2(r[0] + (r[2] - r[0]) * 0.5, r[1] + 12.0);
    for _ in 0..2 {
        run_frame(
            &mut a,
            &mut f,
            &ctx,
            vec![egui::Event::PointerMoved(p), left_button(p, true)],
        );
        run_frame(&mut a, &mut f, &ctx, vec![left_button(p, false)]);
    }
    assert_eq!(a.editing_title, Some(1), "setup: the title box is open");
    assert_eq!(a.redo.len(), 1, "redo is gone with nothing changed");
}

/// B4: with contents off a trace names the kind of an error, not what a script printed.
#[test]
fn r26_19_a_trace_leaves_the_output_out() {
    let e = || JobError::Other("고객 번호 7788이 없습니다".into());
    for e in [
        e(),
        JobError::SpentPriced(Box::new(e()), Default::default(), None),
    ] {
        let said = e.kind_word(crate::i18n::Lang::Ko);
        assert!(!said.contains("7788") && !said.is_empty(), "{said}");
    }
    let e = JobError::ApiStatus(429, "secret body".into());
    assert_eq!(e.kind_word(crate::i18n::Lang::Ko), "http_429");
}

/// B8: a judge that sends back an answer used again (free) does not count its old price.
#[test]
fn r26_20_a_reused_answer_costs_a_retry_nothing() {
    for (reused, want) in [(true, 0.0), (false, 5.0)] {
        let mut a = app();
        a.config.provider = crate::store::Provider::Mock;
        a.add_node("답".into(), "p".into(), true);
        a.add_node("평가".into(), "기준".into(), true);
        a.nodes[0].output = "지난 답".into();
        a.nodes[0].last_cost = Some(5.0);
        a.nodes[0].reused = reused;
        a.nodes[1].mode = NodeMode::Judge;
        a.nodes[1].inputs = vec![1];
        a.nodes[1].pass_score = 9.0;
        a.nodes[1].retries = 1;
        a.nodes[1].output = r#"{"score": 2, "best": 1, "scores": [{"n": 1, "score": 2}]}"#.into();
        assert!(a.judge_retry(2), "setup: {}", a.status);
        assert_eq!(a.runctl.extra_usd, want, "reused {reused}");
        a.cancel_all();
    }
}

/// B9: every node of a discount batch stopped: what the batch had answered by then is billed.
#[test]
fn r26_21_a_stopped_discount_batch_still_tells_its_bill() {
    let (base, rx) = batch_server_that(true);
    let mut a = app();
    claude_at(&mut a, &base);
    a.add_node("A".into(), "질문".into(), true);
    a.nodes[0].provider = Some(crate::store::Provider::Claude);
    a.nodes[0].model = Some("claude-sonnet-5-5".into());
    a.run_discounted();
    assert!(a.batch.is_active(), "setup: {}", a.status);
    let handed = rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(handed.starts_with("POST /v1/messages/batches "), "{handed}");
    // Looked at a few times before the stop comes, as on a busy PC.
    for _ in 0..3 {
        let looked = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(looked.starts_with("GET /v1/messages/batches/"), "{looked}");
    }
    a.cancel_all();
    let began = std::time::Instant::now();
    while !a.runctl.bills.is_empty() {
        assert!(began.elapsed() < Duration::from_secs(20), "no end");
        a.poll_jobs();
        std::thread::sleep(Duration::from_millis(10));
    }
    let asked: Vec<String> = rx.try_iter().collect();
    assert!(asked.iter().any(|r| r.contains("/cancel ")), "not stopped");
    assert!(
        a.nodes[0].last_cost.is_some_and(|c| c > 0.0),
        "the card shows no cost: {:?}",
        a.nodes[0].last_usage
    );
}

pub(super) fn suite(a: &mut App, d: &std::path::Path, rows: usize) {
    let data = d.join("rows.csv");
    let lines: String = (0..rows).map(|i| format!("행 {i}\n")).collect();
    std::fs::write(&data, format!("도시\n{lines}")).unwrap();
    a.extras.suites.push(crate::evals::Suite {
        name: "나눠 저장".into(),
        dataset: data.display().to_string(),
        target: Some(1),
        ..Default::default()
    });
}

/// B10: the rows graded so far are on the disk before the suite ends, and the end does not
/// compare the run with itself.
#[test]
fn r26_22_a_suite_keeps_its_rows_as_they_come() {
    let d = dir("suite");
    let mut a = app();
    a.config.provider = crate::store::Provider::Mock;
    a.add_node("n".into(), "{{도시}}".into(), true);
    suite(&mut a, &d, 3);
    a.start_suite(0);
    let began = std::time::Instant::now();
    let mut on_the_way = 0;
    while a.suite_drive.is_some() {
        assert!(began.elapsed() < Duration::from_secs(20), "{}", a.status);
        a.poll_jobs();
        a.tick_suite();
        if a.suite_drive
            .as_ref()
            .is_some_and(|s| s.out.rows.len() == 1)
        {
            let got = crate::evals::list(&a.extras.doc_id, "나눠 저장");
            assert!(got[0].stopped, "not over yet");
            on_the_way = got[0].rows.len();
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let _ = std::fs::remove_dir_all(&d);
    assert_eq!(on_the_way, 1, "nothing kept on the way");
    let got = crate::evals::list(&a.extras.doc_id, "나눠 저장");
    assert_eq!(
        (got.len(), got[0].rows.len(), got[0].stopped),
        (1, 3, false)
    );
    assert!(!a.status.contains("지난번보다"), "{}", a.status);
}

/// B10: without a limit, a suite of very many paid calls asks first.
#[test]
fn r26_23_a_suite_of_many_paid_calls_asks_first() {
    let d = dir("suiteask");
    let mut a = app();
    let id = paid_node(&mut a, "안녕");
    suite(&mut a, &d, crate::runctl::ASK_FROM);
    a.extras.suites[0].target = Some(id);
    a.start_suite(0);
    assert!(a.suite_drive.is_none() && !a.batch.is_active());
    assert!(a.status.contains("한 번 더 누르세요"), "{}", a.status);
    a.start_suite(0);
    let started = a.suite_drive.is_some();
    a.suite_drive = None;
    a.cancel_all();
    let _ = std::fs::remove_dir_all(&d);
    assert!(started, "{}", a.status);
}

/// B15: a newer build's document saved over is kept beside it first, once.
#[test]
fn r26_24_a_newer_document_is_kept_before_it_is_written_over() {
    let d = dir("newer");
    let mut a = app();
    a.add_node("n".into(), "p".into(), true);
    let f = d.join("doc.json");
    assert!(a.save_document_to(&f));
    let mut v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
    v["nodes"][0]["input_scope"] = "cousins".into();
    std::fs::write(&f, v.to_string()).unwrap();
    assert!(a.open_from_path(&f));
    assert!(a.save_document_to(&f) && a.save_document_to(&f));
    let kept: Vec<_> = std::fs::read_dir(&d)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains(".newer-"))
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .collect();
    let whole = kept.len() == 1
        && std::fs::read_to_string(kept[0].path())
            .unwrap()
            .contains("cousins");
    let _ = std::fs::remove_dir_all(&d);
    assert!(whole, "{kept:?}");
}

/// C3 for columns, with the colour of the joined cell. C7: words are not cut by joining,
/// however long they are together.
#[test]
fn r26_25_joined_cells_keep_their_words() {
    let mut t = grid(&[&["분기", "", "값"], &["1", "2", "3"]]);
    assert!(t.merge([0, 0, 0, 1]));
    t.remove_col(0);
    assert_eq!(t.rows[0], ["분기", "값"]);
    let long = "가".repeat(1_500);
    let mut t = grid(&[&[&long, &long], &["1", "2"]]);
    assert!(t.merge([0, 0, 0, 1]));
    assert_eq!(t.rows[0], [format!("{long} {long}"), String::new()]);
    assert!(t.merge([1, 0, 1, 1]));
}

fn file_of(name: &str, text: &str) -> Vec<u8> {
    let look = crate::reportdesign::Design::plain();
    crate::filegen::render(
        crate::i18n::Lang::Ko,
        std::path::Path::new(name),
        text,
        "t",
        &look,
    )
    .unwrap()
}

/// C4: two lines of code are not bold from one to the other. C8: columns of one name are all
/// in the JSON, and a TSV cell that starts with a quote ends where it ends.
#[test]
fn r26_26_files_keep_every_column() {
    let text = "| 값 | 값 |\n|---|---|\n| 1 | 2 |\n";
    let json = String::from_utf8(file_of("a.json", text)).unwrap();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!((&v[0]["값"], &v[0]["값 (2)"]), (&"1".into(), &"2".into()));
    let text = "| 말 | 수 |\n|---|---|\n| \"네\" 하고 | 7 |\n| b | 8 |\n";
    let tsv = String::from_utf8(file_of("a.tsv", text)).unwrap();
    let rows = crate::node::parse_delimited(&tsv, '\t');
    assert_eq!(rows[1], ["\"네\" 하고", "7"], "{tsv:?}");
    assert_eq!(rows[2], ["b", "8"], "{tsv:?}");
}

/// C9: a workbook of two sheets says there is more than the table that came.
#[test]
fn r26_27_a_workbook_says_there_are_more_tables() {
    let d = dir("book");
    let two =
        "# 가\n\n| 가 | 나 |\n|---|---|\n| a | 1 |\n\n# 다\n\n| 다 | 라 |\n|---|---|\n| c | 3 |\n";
    let one = "| 가 | 나 |\n|---|---|\n| a | 1 |\n";
    let count = |text: &str| {
        let f = d.join("b.xlsx");
        std::fs::write(&f, file_of("b.xlsx", text)).unwrap();
        crate::tables::read_table_file(&f).unwrap().tables
    };
    let got = (count(two), count(one));
    let _ = std::fs::remove_dir_all(&d);
    assert_eq!(got, (2, 1));
}

/// C10: a file attached to a card that undo can bring back is not taken for unused.
#[test]
fn r26_28_tidying_spares_what_undo_brings_back() {
    let mut a = app();
    a.add_node("n".into(), "p".into(), true);
    a.nodes[0].attachments = vec!["media/undone-1226.png".into()];
    a.push_undo();
    a.nodes.clear();
    let places = a.tidy_places();
    assert!(places.texts.iter().any(|t| t.contains("undone-1226.png")));
}

/// C12: a bill that comes after another run ended goes into its own run's record; an audio
/// card's earlier scope is in the file.
#[test]
fn r26_29_late_bills_and_the_scope_before() {
    let mut a = app();
    a.config.keep_runs = 5;
    let folder = crate::runctl::runs_dir().unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let rec = crate::runctl::RunRecord::start(RunMode::Chain, "all", vec![1], &[]);
    let path = crate::runctl::record_path(&folder, &rec.id);
    std::fs::write(&path, serde_json::to_string(&rec).unwrap()).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let used = crate::llm::Usage {
        input: 10,
        calls: 1,
        ..Default::default()
    };
    tx.send(crate::run::JobResult::Priced {
        text: String::new(),
        usage: Some(used),
        model: "m".into(),
        cost: Some(0.25),
    })
    .unwrap();
    a.runctl.bills.push(crate::runctl::LateBill {
        node: 1,
        rx,
        model: "m".into(),
        half: false,
        run: Some(rec.id.clone()),
        said: None,
        stop: 1,
        until: std::time::Instant::now() + Duration::from_secs(5),
    });
    a.poll_jobs();
    let began = std::time::Instant::now();
    let mut usd = 0.0;
    while usd == 0.0 && began.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(5));
        usd = crate::runctl::load_record(&path).map_or(0.0, |r| r.extra.0);
    }
    let _ = std::fs::remove_file(&path);
    assert_eq!(usd, 0.25);

    a.add_node("n".into(), "p".into(), true);
    let before = a.nodes[0].input_scope;
    a.nodes[0].set_mode(NodeMode::Audio);
    let json = a.snapshot().to_json().unwrap();
    let mut back = crate::store::StoredDoc::from_json(&json).unwrap();
    back.nodes[0].set_mode(NodeMode::Normal);
    assert_eq!(back.nodes[0].input_scope, before);
}

/// C5: with cells picked the input method is on, and a word begun with it replaces the first
/// cell's words, whole.
#[test]
fn r26_30_a_composed_word_goes_into_the_cell_picked() {
    let ctx = egui::Context::default();
    let (mut a, mut f) = headless_app(&ctx);
    let rows = vec![vec!["머리".to_string()], vec!["old".to_string()]];
    let id = a
        .add_table_from_rows(rows, Some([460.0, 100.0]), "표")
        .unwrap();
    for _ in 0..2 {
        run_frame(&mut a, &mut f, &ctx, vec![]);
    }
    a.table_sel = Some(crate::state::TableSel {
        id,
        a: [1, 0],
        b: [1, 0],
    });
    let mut on = false;
    let _ = crate::theme::test_pass(&ctx, frame_input(screen_rect(), vec![]), |ctx| {
        a.update(ctx, &mut f);
        on = ctx.output(|o| o.ime.is_some());
    });
    assert!(on, "the input method is off while cells are picked");
    let part = |text: &str| {
        egui::Event::Ime(egui::ImeEvent::Preedit {
            text: text.into(),
            active_range_chars: None,
        })
    };
    run_frame(&mut a, &mut f, &ctx, vec![part("ㅎ")]);
    assert_eq!(a.note_cell, Some((id, 1, 0)), "the cell is not open");
    run_frame(&mut a, &mut f, &ctx, vec![]);
    run_frame(&mut a, &mut f, &ctx, vec![part("하")]);
    run_frame(
        &mut a,
        &mut f,
        &ctx,
        vec![egui::Event::Ime(egui::ImeEvent::Commit("한".into()))],
    );
    let cell = |a: &App| a.notes[0].table.as_ref().unwrap().rows[1][0].clone();
    assert_eq!(cell(&a), "한");
    a.undo();
    assert_eq!(cell(&a), "old", "one step back");
}

/// C6: the menu under "…" stays open for the second press of "delete".
#[test]
fn r26_31_delete_in_the_card_menu_can_be_confirmed() {
    let ctx = egui::Context::default();
    let (mut a, mut f) = headless_app(&ctx);
    a.add_node("a".into(), "x".into(), true);
    a.nodes[0].pos = [460.0, 100.0];
    for _ in 0..3 {
        run_frame(&mut a, &mut f, &ctx, vec![]);
    }
    let click = |a: &mut App, f: &mut eframe::Frame, name: &str| {
        ctx.enable_accesskit();
        let out = crate::theme::test_pass(&ctx, frame_input(screen_rect(), vec![]), |ctx| {
            a.update(ctx, f);
        });
        ctx.disable_accesskit();
        let update = out.platform_output.accesskit_update.expect("a tree");
        let found = update
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(name))
            .and_then(|(_, n)| n.bounds());
        let r = found.unwrap_or_else(|| panic!("no '{name}' on the screen"));
        let p = egui::pos2((r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0);
        run_frame(a, f, &ctx, vec![egui::Event::PointerMoved(p)]);
        run_frame(a, f, &ctx, vec![left_button(p, true)]);
        run_frame(a, f, &ctx, vec![left_button(p, false)]);
        run_frame(a, f, &ctx, vec![]);
    };
    click(&mut a, &mut f, "…");
    click(&mut a, &mut f, "삭제");
    assert_eq!(a.nodes.len(), 1, "one press is not enough");
    click(&mut a, &mut f, "삭제 확인");
    assert!(a.nodes.is_empty());
}

/// B4, on the way out: the span of a failed node, contents off, holds none of its words.
#[test]
fn r26_32_the_span_sent_leaves_the_output_out() {
    use std::io::{Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let to = format!("http://{}/v1/traces", listener.local_addr().unwrap());
    let (out, sent) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let _ = s.set_read_timeout(Some(Duration::from_millis(300)));
            let mut all = Vec::new();
            let mut part = [0u8; 8192];
            while let Ok(n @ 1..) = s.read(&mut part) {
                all.extend_from_slice(&part[..n]);
            }
            let _ =
                s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}");
            let _ = out.send(String::from_utf8_lossy(&all).to_string());
        }
    });
    for (contents, shown) in [(false, false), (true, true)] {
        let mut a = app();
        a.config.otel_endpoint = to.clone();
        a.config.otel_content = contents;
        a.add_node("코드".into(), "p".into(), true);
        let (tx, rx) = std::sync::mpsc::channel();
        let mut job = crate::run::PendingJob::simple(rx, Duration::from_secs(60));
        job.kind = crate::run::JobKind::Generate;
        a.pending.insert(1, job);
        let e = JobError::Other("고객 번호 7788이 없습니다".into());
        tx.send(crate::run::JobResult::Error(e)).unwrap();
        a.poll_jobs();
        let said = sent.recv_timeout(Duration::from_secs(10)).expect("a span");
        // With the word before it: the random ids in a span can hold the digits.
        assert_eq!(said.contains("번호 7788"), shown, "{said}");
    }
}

/// The middles of the boxes of `role`, down the screen.
fn boxes(
    a: &mut App,
    f: &mut eframe::Frame,
    ctx: &egui::Context,
    role: egui::accesskit::Role,
) -> Vec<egui::Pos2> {
    ctx.enable_accesskit();
    let out = crate::theme::test_pass(ctx, frame_input(screen_rect(), vec![]), |ctx| {
        a.update(ctx, f);
    });
    ctx.disable_accesskit();
    let update = out.platform_output.accesskit_update.expect("a tree");
    let mut at: Vec<egui::Pos2> = update
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == role)
        .filter_map(|(_, n)| n.bounds())
        .map(|r| egui::pos2((r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0))
        .collect();
    at.sort_by(|p, q| p.y.total_cmp(&q.y));
    at
}

fn ctrl_z() -> Vec<egui::Event> {
    vec![
        key_event(egui::Key::Z, true, egui::Modifiers::COMMAND),
        key_event(egui::Key::Z, false, egui::Modifiers::COMMAND),
    ]
}

/// N2: Ctrl+Z in the key or address box, after another provider is picked, does not bring
/// the first one's key or address in. What is typed since still goes back.
#[test]
fn r26_33_undo_brings_no_other_providers_key() {
    use crate::store::Provider;
    let ctx = egui::Context::default();
    let (mut a, mut f) = headless_app(&ctx);
    a.config.provider = Provider::DeepSeek;
    a.switch_provider(Provider::Claude);
    a.session_key = "CLAUDE-KEY".into();
    a.show_settings = true;
    a.settings_tab = crate::state::SettingsTab::Model;
    for _ in 0..3 {
        run_frame(&mut a, &mut f, &ctx, vec![]);
    }
    let click = |a: &mut App, f: &mut eframe::Frame, key: bool| {
        let role = if key {
            egui::accesskit::Role::PasswordInput
        } else {
            egui::accesskit::Role::TextInput
        };
        let p = boxes(a, f, &ctx, role)[0];
        left_click(a, f, &ctx, p);
        run_frame(a, f, &ctx, vec![]);
        assert!(ctx.memory(|m| m.focused()).is_some(), "not in the box");
    };
    for key in [true, false] {
        a.switch_provider(Provider::Claude);
        run_frame(&mut a, &mut f, &ctx, vec![]);
        click(&mut a, &mut f, key);
        let id = ctx.memory(|m| m.focused()).unwrap();
        ctx.memory_mut(|m| m.surrender_focus(id));
        a.switch_provider(Provider::DeepSeek);
        run_frame(&mut a, &mut f, &ctx, vec![]);
        let had = (a.session_key.clone(), a.config.endpoint.clone());
        click(&mut a, &mut f, key);
        run_frame(&mut a, &mut f, &ctx, ctrl_z());
        run_frame(&mut a, &mut f, &ctx, vec![]);
        assert_eq!((a.session_key.clone(), a.config.endpoint.clone()), had);
    }
}

/// N1: the edit window opened on another card: Ctrl+Z does not bring the first one's words
/// in, in the text or in a table's cell.
#[test]
fn r26_34_undo_in_the_edit_window_stays_in_its_card() {
    use crate::editwin::{Tab, Target, cell_id};
    let ctx = egui::Context::default();
    let (mut a, mut f) = headless_app(&ctx);
    for (title, word) in [("A", "하나"), ("B", "둘")] {
        a.add_node(title.into(), "p".into(), true);
        a.nodes.last_mut().unwrap().output = format!("| 말 |\n|---|\n| {word} |\n");
    }
    for tab in [Tab::Text, Tab::Table] {
        let table = tab == Tab::Table;
        for (node, own) in [(1, "하나"), (2, "둘")] {
            a.open_edit(Target::Output(node));
            a.edit_win.as_mut().unwrap().show_tab(tab);
            for _ in 0..2 {
                run_frame(&mut a, &mut f, &ctx, vec![]);
            }
            let id = if table {
                cell_id(1, 0)
            } else {
                egui::Id::unique("edit-window-text")
            };
            ctx.memory_mut(|m| m.request_focus(id));
            for _ in 0..2 {
                run_frame(&mut a, &mut f, &ctx, vec![]);
            }
            assert_eq!(ctx.memory(|m| m.focused()), Some(id), "not in the box");
            run_frame(&mut a, &mut f, &ctx, ctrl_z());
            run_frame(&mut a, &mut f, &ctx, vec![]);
            let w = a.edit_win.as_ref().unwrap();
            let shown = match &w.grid {
                Some(g) if table => g.rows[1][0].clone(),
                _ => w.text.clone(),
            };
            assert!(shown.contains(own), "card {node}: {shown}");
            a.edit_win = None;
            run_frame(&mut a, &mut f, &ctx, vec![]);
        }
    }
}

/// N3: a memory dropped, the next one moves up into its box: Ctrl+Z there does not give it
/// the dropped one's words.
#[test]
fn r26_35_undo_brings_no_dropped_memory_back_into_the_next() {
    let ctx = egui::Context::default();
    let (mut a, mut f) = headless_app(&ctx);
    a.extras.memory = [("k1", "지울 기억"), ("k2", "남는 기억")]
        .map(|(key, text)| crate::memory::MemoryItem {
            key: key.into(),
            text: text.into(),
            ..Default::default()
        })
        .to_vec();
    a.memory_open = true;
    for round in 0..2 {
        for _ in 0..2 {
            run_frame(&mut a, &mut f, &ctx, vec![]);
        }
        let role = egui::accesskit::Role::MultilineTextInput;
        let at = boxes(&mut a, &mut f, &ctx, role)[0];
        left_click(&mut a, &mut f, &ctx, at);
        run_frame(&mut a, &mut f, &ctx, vec![]);
        let id = ctx.memory(|m| m.focused()).expect("not in the box");
        if round == 0 {
            ctx.memory_mut(|m| m.surrender_focus(id));
            a.extras.memory.remove(0);
        }
    }
    run_frame(&mut a, &mut f, &ctx, ctrl_z());
    run_frame(&mut a, &mut f, &ctx, vec![]);
    assert_eq!(a.extras.memory[0].text, "남는 기억");
}

/// N4: a revised plan that comes while the keyboard is in the plan's name keeps its own.
#[test]
fn r26_36_undo_brings_no_earlier_plan_back() {
    let ctx = egui::Context::default();
    let (mut a, mut f) = headless_app(&ctx);
    let show = |a: &mut App, name: &str| {
        let plan = crate::blueprint::parse_plan(&format!(
            r#"{{"title":"{name}","nodes":[{{"title":"n","prompt":"p","inputs":[]}}]}}"#
        ))
        .unwrap();
        a.show_blueprint_preview("d".into(), plan, Default::default(), String::new(), vec![]);
    };
    show(&mut a, "옛 계획");
    for _ in 0..3 {
        run_frame(&mut a, &mut f, &ctx, vec![]);
    }
    let at = boxes(&mut a, &mut f, &ctx, egui::accesskit::Role::TextInput);
    let title = |a: &App| a.blueprint_preview.as_ref().unwrap().plan.title.clone();
    // The box whose typing changes the name.
    let inside = at.into_iter().any(|p| {
        left_click(&mut a, &mut f, &ctx, p);
        run_frame(&mut a, &mut f, &ctx, vec![egui::Event::Text("!".into())]);
        title(&a).contains('!')
    });
    assert!(inside, "no box for the name");
    show(&mut a, "새 계획");
    for _ in 0..2 {
        run_frame(&mut a, &mut f, &ctx, vec![]);
    }
    for _ in 0..2 {
        run_frame(&mut a, &mut f, &ctx, ctrl_z());
        run_frame(&mut a, &mut f, &ctx, vec![]);
    }
    assert_eq!(title(&a), "새 계획");
}
