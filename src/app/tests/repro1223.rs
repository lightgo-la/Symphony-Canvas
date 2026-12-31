use super::*;
use crate::node::NodeMode;
use crate::picture::{ImageEngine, ImageSize};
use crate::store::RunMode;

fn app() -> App {
    let ctx = egui::Context::default();
    let (app, _f) = headless_app(&ctx);
    app
}

#[test]
fn r23_r2_merge_left_out() {
    let mut a = app();
    a.config.mode = RunMode::Chain;
    for (t, p, m) in [
        ("A", "가 답", NodeMode::Template),
        ("B", "예: *\n아니오: 없음", NodeMode::Branch),
        ("X", "엑스", NodeMode::Template),
        ("M", "", NodeMode::Merge),
    ] {
        a.add_node(t.into(), p.into(), true);
        a.nodes.last_mut().unwrap().mode = m;
    }
    a.nodes[1].inputs = vec![1];
    a.nodes[2].inputs = vec![2];
    a.nodes[2].input_branch.insert(2, "아니오".into());
    a.nodes[3].inputs = vec![1, 3];
    a.run_batch();
    drain(&mut a);
    assert!(
        a.nodes[3].output.contains("가 답"),
        "setup: full run {:?}",
        a.nodes[3].output
    );
    assert!(a.run_from(2));
    drain(&mut a);
    assert!(
        a.nodes[3].output.contains("가 답"),
        "skipped {} output {:?}",
        a.nodes[3].branch_skipped,
        a.nodes[3].output
    );
}

#[test]
fn r23_r4_judged_run_has_no_key() {
    let mut a = app();
    a.config.mode = RunMode::Chain;
    a.add_node("초안".into(), "짧은 시".into(), true);
    a.add_node("평가".into(), String::new(), true);
    a.nodes[1].mode = NodeMode::Judge;
    a.nodes[1].inputs = vec![1];
    a.nodes[1].pass_score = 10.0;
    a.nodes[1].retries = 1;
    a.run_batch();
    drain(&mut a);
    let rec = newest_record(&a);
    assert!(
        a.nodes[0].run_count >= 2,
        "setup: sent back, runs {} {:?}",
        a.nodes[0].run_count,
        a.nodes[1].output
    );
    let none: Vec<_> = rec
        .nodes
        .iter()
        .filter(|n| n.key.is_none())
        .map(|n| n.title.clone())
        .collect();
    assert!(none.is_empty(), "no key: {none:?}");
}

#[test]
fn r23_r5_replay_ignores_picture_settings() {
    let mut a = app();
    a.add_node("그림".into(), "사과".into(), true);
    a.nodes[0].mode = NodeMode::Image;
    a.nodes[0].image.engine = ImageEngine::Gemini;
    let k = a.replay_key(1);
    a.nodes[0].image.size = ImageSize::K4;
    assert_ne!(a.replay_key(1), k);
}

#[test]
fn r23_r6_resume_keeps_old_picture() {
    let mut a = app();
    a.config.mode = RunMode::Chain;
    a.add_node("그림".into(), "p".into(), true);
    a.add_node("b".into(), "p".into(), true);
    a.nodes[1].inputs = vec![1];
    a.run_batch();
    a.pending.clear();
    answer(
        &mut a,
        1,
        crate::run::JobResult::Text("[이미지 저장됨] C:/new.png".into()),
    );
    a.flush_run_record(true);
    let rec = a.runctl.record.clone().unwrap();
    a.pending.clear();
    a.batch = crate::state::BatchState::Idle;
    a.runctl.record = None;
    a.nodes[0].mode = NodeMode::Image;
    a.nodes[0].output = "[이미지 저장됨] C:/old.png".into();
    a.nodes[0].image_path = Some("C:/old.png".into());
    a.runctl.resume = Some(rec);
    a.resume_run();
    assert!(
        a.nodes[0].output.contains("new.png"),
        "setup {}",
        a.nodes[0].output
    );
    assert_eq!(a.nodes[0].image_path.as_deref(), Some("C:/new.png"));
}

#[test]
fn r23_r8_resume_budget_zero() {
    let mut a = app();
    a.config.mode = RunMode::Chain;
    a.add_node("a".into(), "p".into(), true);
    a.add_node("b".into(), "p".into(), true);
    a.nodes[1].inputs = vec![1];
    a.run_batch();
    a.pending.clear();
    answer(
        &mut a,
        1,
        crate::run::JobResult::Priced {
            text: "답".into(),
            usage: Some(crate::llm::Usage {
                output: 100,
                calls: 1,
                ..Default::default()
            }),
            model: "m".into(),
            cost: Some(0.9),
        },
    );
    a.flush_run_record(true);
    let rec = a.runctl.record.clone().unwrap();
    assert!(rec.nodes.iter().any(|n| n.cost == Some(0.9)), "setup");
    a.pending.clear();
    a.batch = crate::state::BatchState::Idle;
    a.runctl.record = None;
    a.runctl.resume = Some(rec);
    a.config.budget_usd = 0.5;
    a.resume_run();
    drain(&mut a);
    assert!(
        a.nodes[1].output.starts_with("[건너뜀]") && a.nodes[1].output.contains("0.9"),
        "it went on as if nothing was spent: {}",
        a.nodes[1].output
    );
}

#[test]
fn r23_r9_skipped_reported_failed() {
    let mut a = app();
    a.config.mode = RunMode::Chain;
    a.add_node("갈래".into(), "예: *\n아니오: 없음".into(), true);
    a.add_node("아니오쪽".into(), "x".into(), true);
    a.nodes[0].mode = NodeMode::Branch;
    a.nodes[1].mode = NodeMode::Template;
    a.nodes[1].inputs = vec![1];
    a.nodes[1].input_branch.insert(1, "아니오".into());
    a.run_batch();
    drain(&mut a);
    assert!(a.nodes[1].branch_skipped, "setup");
    let rep = a
        .run_report(&a.runctl.last_run_id.clone().unwrap())
        .unwrap()
        .to_string();
    assert!(!rep.contains("failed"), "{rep}");
}

#[test]
fn r23_r10_stopped_suite_row_fails() {
    let mut a = app();
    let dir = crate::knowledge::tests::temp_dir("r23suite");
    let data = dir.join("c.csv");
    std::fs::write(&data, "city\n서울\n부산\n").unwrap();
    a.add_node("답".into(), "답: {{var.city}}".into(), true);
    a.extras.suites.push(crate::evals::Suite {
        name: "멈춤".into(),
        dataset: data.display().to_string(),
        target: Some(1),
        checks: vec![crate::evals::Check {
            kind: crate::evals::CheckKind::Contains,
            value: "{{city}}".into(),
            ..Default::default()
        }],
        ..Default::default()
    });
    a.start_suite(0);
    assert!(a.batch.is_active(), "setup {}", a.status);
    a.cancel_all();
    a.tick_suite();
    let got = crate::evals::list(&a.extras.doc_id, "멈춤");
    let rows: Vec<_> = got
        .iter()
        .map(|r| serde_json::to_string(r).unwrap())
        .collect();
    assert!(
        got.iter().all(|r| r.rows.is_empty()),
        "driving {} {rows:?}",
        a.suite_drive.is_some()
    );
}

#[test]
fn r23_m1_waiting_free_pictures_hold_the_slots() {
    let mut a = app();
    a.config.max_concurrent = 2;
    for t in ["그림1", "그림2", "글"] {
        a.add_node(t.into(), "p".into(), true);
    }
    a.config.provider = crate::store::Provider::Claude;
    for i in 0..2 {
        a.nodes[i].mode = NodeMode::Image;
        let (tx, rx) = std::sync::mpsc::channel();
        std::mem::forget(tx);
        a.pending.insert(
            i + 1,
            crate::run::PendingJob {
                rx,
                progress: None,
                started: std::time::Instant::now(),
                timeout: Duration::from_secs(60),
                kind: crate::run::JobKind::Generate,
                cancel: None,
            },
        );
    }
    assert!(
        a.slot_free(3),
        "a text node waits for two free pictures in line"
    );
}

#[test]
fn r23_m2_cancelled_paid_picture_cost_lost() {
    use crate::speech::fake::{Fake, Reply};
    let fake = Fake::start(|_| {
        std::thread::sleep(Duration::from_millis(700));
        Reply::json(
            200,
            serde_json::json!({"candidates":[{"content":{"parts":[{"inlineData":{"mimeType":"image/png","data":"iVBORw0KGgo="}}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":5,"candidatesTokenCount":1120}}),
        )
    });
    let mut a = app();
    a.config.provider = crate::store::Provider::Gemini;
    a.config.endpoint = format!("{}/v1beta/models/{{model}}:generateContent", fake.base);
    a.session_key = "K".into();
    a.add_node("그림".into(), "p".into(), true);
    a.nodes[0].mode = NodeMode::Image;
    a.nodes[0].image.engine = ImageEngine::Gemini;
    a.spawn_generate(1);
    // Cancelled once the server has the request: on a busy PC it had not left after 0.3 s, and
    // what is cancelled before that is neither sent nor paid for.
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while fake.requests().is_empty() && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
    a.cancel_node(1);
    // The bill comes when the server has answered: later on a busy PC.
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while a.nodes[0].last_cost.is_none() && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
        a.poll_jobs();
    }
    assert_eq!(fake.requests().len(), 1, "setup");
    assert!(a.nodes[0].last_cost.is_some(), "{}", a.nodes[0].output);
}

fn kev(key: egui::Key, m: egui::Modifiers, pressed: bool) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: m,
    }
}

#[test]
fn r23_u1_typing_in_a_picked_cell_fires_shortcuts() {
    let ctx = egui::Context::default();
    let (mut a, mut f) = headless_app(&ctx);
    run_frame(&mut a, &mut f, &ctx, vec![]);
    a.add_node("a".into(), "p".into(), true);
    let at = super::canvas_tables::spot(&a, 160.0, 140.0);
    let id = a.add_table_note(Some(at), 2, 2);
    a.note_cell = None;
    a.note_cell_focus = false;
    for _ in 0..4 {
        run_frame(&mut a, &mut f, &ctx, vec![]);
    }
    a.selected.insert(1);
    a.table_sel = Some(crate::state::TableSel {
        id,
        a: [1, 0],
        b: [1, 0],
    });
    run_frame(&mut a, &mut f, &ctx, vec![]);
    let m = egui::Modifiers::NONE;
    run_frame(
        &mut a,
        &mut f,
        &ctx,
        vec![kev(egui::Key::E, m, true), egui::Event::Text("e".into())],
    );
    run_frame(&mut a, &mut f, &ctx, vec![kev(egui::Key::E, m, false)]);
    let cell = a
        .notes
        .iter()
        .find(|n| n.id == id)
        .unwrap()
        .table
        .as_ref()
        .unwrap()
        .rows[1][0]
        .clone();
    assert_eq!(cell, "e", "setup: typed into the cell");
    assert!(a.nodes[0].enabled, "the card was switched off");
}

#[test]
fn r23_u2_undo_with_a_focused_widget() {
    let ctx = egui::Context::default();
    let (mut a, mut f) = headless_app(&ctx);
    a.add_node("a".into(), "p".into(), true);
    run_frame(&mut a, &mut f, &ctx, vec![]);
    a.push_undo();
    a.nodes[0].timeout_secs = Some(300);
    let w = egui::Id::unique("a button");
    for _ in 0..2 {
        ctx.memory_mut(|m| m.request_focus(w));
        run_frame(&mut a, &mut f, &ctx, vec![]);
    }
    let steps = a.undo.len();
    ctx.memory_mut(|m| m.request_focus(w));
    let m = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    run_frame(
        &mut a,
        &mut f,
        &ctx,
        vec![egui::Event::ModifiersChanged(m), kev(egui::Key::Z, m, true)],
    );
    assert_eq!(a.nodes[0].timeout_secs, None, "setup: undone");
    assert_eq!((a.undo.len(), a.redo.len()), (steps - 1, 1), "undo, redo");
}

#[test]
fn r23_u3_deleted_card_retries_after_undo() {
    let mut a = app();
    a.add_node("a".into(), "p".into(), true);
    a.runctl.retry.insert(
        1,
        crate::runctl::RetryWait {
            due: std::time::Instant::now() + Duration::from_millis(100),
        },
    );
    a.delete_nodes(&[1]);
    a.undo();
    assert_eq!(a.nodes.len(), 1, "setup");
    std::thread::sleep(Duration::from_millis(200));
    a.poll_jobs();
    assert!(!a.pending.contains_key(&1), "started by itself");
}

#[test]
fn r23_u4_menu_on_a_hidden_row() {
    let mut a = app();
    let id = a.add_table_note(Some([0.0, 0.0]), 2, 3);
    let t = a
        .notes
        .iter_mut()
        .find(|n| n.id == id)
        .unwrap()
        .table
        .as_mut()
        .unwrap();
    t.rows = vec![
        vec!["품".into(), "값".into()].into(),
        vec!["가".into(), "1".into()].into(),
        vec!["나".into(), "2".into()].into(),
    ];
    t.filter = Some(crate::node::TableFilter {
        typed: None,
        col: 0,
        values: ["가".into()].into(),
    });
    let n = a.undo.len();
    a.table_op_n(id, [2, 0], crate::state::TableOp::DelRow, 1);
    let rows = a
        .notes
        .iter()
        .find(|n| n.id == id)
        .unwrap()
        .table
        .as_ref()
        .unwrap()
        .rows
        .len();
    assert!(
        rows < 3 || a.undo.len() == n,
        "nothing removed, undo step added"
    );
}

#[test]
fn r23_n7_ask_while_connecting_is_cancelled() {
    let mut a = app();
    let (tx, rx) = std::sync::mpsc::channel();
    let live = std::sync::Arc::new(());
    a.asks.queue.push_back(crate::mcp::InputAsk {
        server: "s".into(),
        params: serde_json::json!({}),
        reply: tx,
        waiting: std::sync::Arc::downgrade(&live),
    });
    let (_connecting, job) = std::sync::mpsc::channel();
    a.mcp_connecting.insert("s".into(), job);
    a.poll_asks();
    assert_eq!(a.asks.queue.len(), 1, "answered {}", rx.try_recv().is_ok());
}

#[test]
fn r24_r7_sub_node_limit_ignored() {
    use crate::speech::fake::{Fake, Reply};
    let fake = Fake::start(|_| {
        std::thread::sleep(Duration::from_millis(11_500));
        Reply::json(
            200,
            serde_json::json!({"candidates":[{"content":{"parts":[{"text":"늦은 답"}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":5,"candidatesTokenCount":5}}),
        )
    });
    let dir = crate::store::TestDir::new("r24_sub");
    let mut a = app();
    a.add_node("안".into(), "p".into(), true);
    a.nodes[0].timeout_secs = Some(40);
    a.nodes[0].auto_retries = Some(0);
    let f = dir.path().join("sub.json");
    crate::store::save_to(&f, &a.snapshot()).unwrap();
    let mut a = app();
    a.config.provider = crate::store::Provider::Gemini;
    a.config.endpoint = format!("{}/v1beta/models/{{model}}:generateContent", fake.base);
    a.config.timeout_secs = 10;
    a.config.outside_text_gate = false;
    a.session_key = "K".into();
    a.add_node("하위".into(), f.display().to_string(), true);
    a.nodes[0].mode = NodeMode::SubCanvas;
    a.nodes[0].auto_retries = Some(0);
    a.spawn_generate(1);
    let t = std::time::Instant::now();
    while a.pending.contains_key(&1) && t.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(50));
        a.poll_jobs();
    }
    assert!(
        a.nodes[0].output.contains("늦은 답"),
        "{:?} after {:?}: {}",
        a.status,
        t.elapsed(),
        a.nodes[0].output
    );
}

#[test]
fn r24_r11_undo_forgets_the_schedule_answers() {
    let mut a = app();
    a.add_node("a".into(), "p".into(), true);
    a.push_undo();
    a.nodes[0].sched.answers = Some(3);
    a.nodes[0].sched.runs_done = 2;
    a.undo();
    assert_eq!(a.nodes[0].sched.runs_done, 2, "setup: kept");
    assert_eq!(a.nodes[0].sched.answers, Some(3));
}

#[test]
fn r24_u5_ime_text_undo() {
    let ctx = egui::Context::default();
    let (mut a, mut f) = headless_app(&ctx);
    a.add_node("a".into(), "p".into(), true);
    let w = egui::Id::unique("style box");
    ctx.memory_mut(|m| m.request_focus(w));
    run_frame(&mut a, &mut f, &ctx, vec![]);
    let n = a.undo.len();
    a.nodes[0].voice.style = "차분하게".into();
    ctx.memory_mut(|m| m.request_focus(w));
    run_frame(
        &mut a,
        &mut f,
        &ctx,
        vec![egui::Event::Ime(egui::ImeEvent::Commit("차분하게".into()))],
    );
    assert_eq!(a.undo.len(), n + 1);
}

/// r4: a run whose judge sent an answer back is played again from its record alone.
#[test]
fn a_judged_run_replays_from_its_record() {
    let mut a = app();
    a.config.mode = RunMode::Chain;
    a.add_node("초안".into(), "짧은 시".into(), true);
    a.add_node("평가".into(), String::new(), true);
    a.nodes[1].mode = NodeMode::Judge;
    a.nodes[1].inputs = vec![1];
    a.nodes[1].pass_score = 10.0;
    a.nodes[1].retries = 1;
    a.run_batch();
    drain(&mut a);
    let runs = a.nodes[0].run_count;
    assert!(runs >= 2, "sent back");
    let said = [a.nodes[0].output.clone(), a.nodes[1].output.clone()];
    let rec = newest_record(&a);
    a.replay_run(rec, true);
    drain(&mut a);
    assert_eq!(
        [&a.nodes[0].output, &a.nodes[1].output],
        [&said[0], &said[1]]
    );
    assert_eq!(a.nodes[0].run_count, runs, "nothing was asked again");
}

/// r4: the key is of the question without the judge's words, which the card keeps for the
/// round they are for.
#[test]
fn a_judges_words_stay_on_the_card() {
    let mut a = app();
    a.add_node("a".into(), "p".into(), true);
    let plain = a.replay_key(1);
    a.batch = crate::state::BatchState::Running {
        queue: vec![1],
        done: vec![],
        failed: vec![],
        scope: crate::state::BatchScope::All,
    };
    a.nodes[0].feedback = Some("더 짧게".into());
    a.keep_key(1);
    assert_eq!(a.nodes[0].feedback.as_deref(), Some("더 짧게"));
    assert!(plain.is_some() && a.runctl.keys.get(&1) == plain.as_ref());
}

/// u4: from the table's own menu the last row in sight goes, not one a filter hides.
#[test]
fn the_table_menu_takes_the_last_row_in_sight() {
    let ctx = egui::Context::default();
    let mut a = app();
    let id = a.add_table_note(Some([0.0, 0.0]), 2, 3);
    a.note_cell = None;
    let t = a.notes.iter_mut().find(|n| n.id == id).unwrap();
    let t = t.table.as_mut().unwrap();
    t.rows = [["품", "값"], ["가", "1"], ["나", "2"]]
        .map(|r| r.map(String::from).to_vec().into())
        .to_vec();
    t.filter = Some(crate::node::TableFilter {
        typed: None,
        col: 0,
        values: ["가".into()].into(),
    });
    let pick = crate::tableview::TablePick::Op(crate::state::TableOp::DelRow);
    a.apply_table_pick(&ctx, id, pick, None);
    let table = a.notes.iter().find(|n| n.id == id).unwrap().table.clone();
    let rows = &table.as_ref().unwrap().rows;
    let left: Vec<&str> = rows.iter().map(|r| r[0].as_str()).collect();
    assert_eq!(left, ["품", "나"]);
}

/// m1: free pictures stand in line apart from the run slots, no more of them than may run.
#[test]
fn free_pictures_have_a_line_of_their_own() {
    let mut a = app();
    a.config.max_concurrent = 2;
    a.config.provider = crate::store::Provider::Claude;
    for t in ["그림1", "그림2", "그림3", "유료"] {
        a.add_node(t.into(), "p".into(), true);
    }
    for n in &mut a.nodes {
        n.mode = NodeMode::Image;
    }
    a.nodes[3].image.engine = ImageEngine::Gemini;
    for id in [1, 2] {
        let (tx, rx) = std::sync::mpsc::channel();
        std::mem::forget(tx);
        let job = crate::run::PendingJob::simple(rx, Duration::from_secs(60));
        a.pending.insert(id, job);
    }
    assert!(!a.takes_slot(&a.nodes[2]) && a.takes_slot(&a.nodes[3]));
    assert!(!a.slot_free(3), "the line is as long as it may be");
    assert!(a.slot_free(4), "a paid picture does not stand in it");
}

/// m2: what "stop everything" stopped is billed all the same: on the card and in the record
/// of the run, once.
#[test]
fn stopping_everything_keeps_the_bill() {
    let paid = || crate::run::JobResult::Priced {
        text: "늦은 답".into(),
        usage: Some(crate::llm::Usage {
            output: 100,
            calls: 1,
            ..Default::default()
        }),
        model: "m".into(),
        cost: Some(0.25),
    };
    let mut a = app();
    a.config.mode = RunMode::Chain;
    a.add_node("a".into(), "p".into(), true);
    a.run_batch();
    a.pending.clear();
    let (tx, rx) = std::sync::mpsc::channel();
    let mut job = crate::run::PendingJob::simple(rx, Duration::from_secs(60));
    job.kind = crate::run::JobKind::Generate;
    a.pending.insert(1, job);
    a.cancel_all();
    tx.send(paid()).unwrap();
    a.poll_jobs();
    a.poll_jobs();
    assert_eq!(a.nodes[0].last_cost, Some(0.25));
    assert!(
        a.nodes[0].output.starts_with("[취소됨]"),
        "{}",
        a.nodes[0].output
    );
    assert_eq!(newest_record(&a).spent(), (0.25, 100));
    // The card was run again before the bill came: its new answer keeps its own cost.
    let (tx, rx) = std::sync::mpsc::channel();
    let mut job = crate::run::PendingJob::simple(rx, Duration::from_secs(60));
    job.kind = crate::run::JobKind::Generate;
    a.pending.insert(1, job);
    a.cancel_node(1);
    a.nodes[0].output = "새 답".into();
    a.nodes[0].last_cost = Some(0.1);
    tx.send(paid()).unwrap();
    a.poll_jobs();
    assert_eq!(a.nodes[0].last_cost, Some(0.1));
}

/// n7: a question of a run that was stopped is still answered "cancel".
#[test]
fn a_stopped_runs_question_is_let_go() {
    let mut a = app();
    a.add_node("a".into(), "p".into(), true);
    a.nodes[0].mode = NodeMode::Agent;
    let (tx, rx) = std::sync::mpsc::channel();
    let live = std::sync::Arc::new(());
    let (_keep, job) = std::sync::mpsc::channel();
    let job = crate::run::PendingJob::simple(job, Duration::from_secs(60));
    a.pending.insert(1, job);
    a.asks.queue.push_back(crate::mcp::InputAsk {
        server: "s".into(),
        params: serde_json::json!({}),
        reply: tx,
        waiting: std::sync::Arc::downgrade(&live),
    });
    a.poll_asks();
    assert_eq!(a.asks.queue.len(), 1);
    a.pending.clear();
    a.poll_asks();
    assert!(a.asks.queue.is_empty());
    assert!(matches!(rx.try_recv(), Ok(crate::mcp::InputAnswer::Cancel)));
}

/// r6: a replayed picture is the record's, on the card too.
#[test]
fn a_restored_picture_is_the_records() {
    let mut a = app();
    a.add_node("그림".into(), "p".into(), true);
    a.nodes[0].mode = NodeMode::Image;
    a.nodes[0].output = "[이미지 저장됨] C:/new.png".into();
    let rec = crate::runctl::RunRecord {
        nodes: vec![crate::runctl::RunNode::of(&a.nodes[0], 0)],
        ..Default::default()
    };
    a.nodes[0].output = "[이미지 저장됨] C:/old.png".into();
    a.nodes[0].image_path = Some("C:/old.png".into());
    a.restore_run_outputs(&rec);
    assert_eq!(a.nodes[0].image_path.as_deref(), Some("C:/new.png"));
}

/// n1: scripts and styles go whole wherever they are.
#[test]
fn scripts_and_styles_are_no_words() {
    let page = "<html><head><title>t</title><script>if(a<b)x('<body>')</script></head><body>\
        <nav><script>1<2</script>메뉴</nav><style>a<b{}</style><p>본문</p><script>x<y</script></body>";
    let text = crate::web::html_to_text(page).0;
    assert_eq!(text.trim(), "본문");
}

/// s6: a picture given its place in the media folder at the start is named so in the save
/// file: a canvas only looked at went on naming the temp folder's, until that was cleared.
#[test]
fn a_picture_moved_at_the_start_is_saved() {
    use crate::media::{passing_dir, save_media_in, unique_stem};
    let old = save_media_in(&passing_dir(), &unique_stem("start"), "png", b"p").unwrap();
    let mut a = app();
    a.add_node("그림".into(), "p".into(), true);
    a.nodes[0].image_path = Some(old.display().to_string());
    assert!(a.save_now());
    a.dirty = false;
    assert!(a.restore());
    assert!(a.dirty, "not saved");
    assert!(a.save_now());
    std::fs::remove_file(&old).unwrap();
    a.dirty = false;
    assert!(a.restore());
    let now = a.nodes[0].image_path.clone().unwrap();
    assert_eq!(std::fs::read(&now).unwrap(), b"p");
    assert!(!a.dirty, "nothing more to save");
}

/// The gradient design comes once, to a person still on the first theme; one who picked
/// another keeps it, and one who goes back to "light" is left there.
#[test]
fn the_gradient_design_comes_once() {
    use crate::theme::Theme;
    let mut a = app();
    a.add_node("n".into(), "p".into(), true);
    for (had, gets) in [
        (Theme::Light, Theme::Aurora),
        (Theme::Forest, Theme::Forest),
    ] {
        a.config.theme = had;
        a.config.gradient_noted = false;
        assert!(a.save_now() && a.restore());
        assert_eq!(a.config.theme, gets);
        assert_eq!(
            a.status.contains("20가지"),
            had == Theme::Light,
            "{}",
            a.status
        );
        assert!(a.dirty, "told once");
    }
    a.config.theme = Theme::Light;
    assert!(a.save_now() && a.restore());
    assert_eq!(a.config.theme, Theme::Light);
}
