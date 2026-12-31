//! The defects of docs/BUG_ANALYSIS_2026-12-22.md that show in the app: each test failed
//! before its fix.
use super::canvas_tables::{cell_focused, spot, type_in};
use super::*;
use crate::state::TableSel;

fn tbl(app: &mut App, frame: &mut eframe::Frame, ctx: &egui::Context, cells: &[&[&str]]) -> usize {
    run_frame(app, frame, ctx, vec![]);
    let id = app.add_table_note(Some([100.0, 100.0]), cells[0].len(), cells.len());
    let t = app
        .notes
        .iter_mut()
        .find(|n| n.id == id)
        .unwrap()
        .table
        .as_mut()
        .unwrap();
    for (r, row) in cells.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            t.rows[r][c] = cell.to_string();
        }
    }
    app.note_cell = None;
    app.note_cell_focus = false;
    for _ in 0..4 {
        run_frame(app, frame, ctx, vec![]);
    }
    id
}
fn press(app: &mut App, frame: &mut eframe::Frame, ctx: &egui::Context, key: egui::Key) {
    for pressed in [true, false] {
        run_frame(
            app,
            frame,
            ctx,
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
}
fn rows(app: &App, id: usize) -> Vec<Vec<String>> {
    app.notes
        .iter()
        .find(|n| n.id == id)
        .unwrap()
        .table
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .map(|r| r.to_vec())
        .collect()
}

#[test]
fn arrow_in_a_table_whose_filter_hides_all() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = tbl(
        &mut app,
        &mut frame,
        &ctx,
        &[&["콜라", "1"], &["사이다", "2"], &["물", "3"]],
    );
    app.notes
        .iter_mut()
        .find(|n| n.id == id)
        .unwrap()
        .table
        .as_mut()
        .unwrap()
        .header = false;
    app.table_filter(id, 0, "콜라".into());
    app.table_sel = Some(TableSel {
        id,
        a: [0, 0],
        b: [0, 0],
    });
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    press(&mut app, &mut frame, &ctx, egui::Key::Delete);
    press(&mut app, &mut frame, &ctx, egui::Key::ArrowDown);
}

#[test]
fn delete_in_a_filtered_table_spares_hidden_rows() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = tbl(
        &mut app,
        &mut frame,
        &ctx,
        &[
            &["과일", "수"],
            &["사과", "10"],
            &["배", "9"],
            &["사과", "7"],
        ],
    );
    app.table_filter(id, 0, "사과".into());
    app.table_sel = Some(TableSel {
        id,
        a: [1, 1],
        b: [3, 1],
    });
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    press(&mut app, &mut frame, &ctx, egui::Key::Delete);
    assert_eq!(rows(&app, id)[2], vec!["배", "9"], "status: {}", app.status);
}

#[test]
fn an_unreadable_document_is_not_opened_as_its_backup_in_silence() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    let dir = crate::knowledge::tests::temp_dir("bugsopen");
    let path = dir.join("work.json");
    app.add_node("옛 제목".into(), "p".into(), true);
    let old = serde_json::to_string(&app.snapshot()).unwrap();
    std::fs::write(crate::store::backup_path(&path), &old).unwrap();
    // The newer file, saved again by Notepad with a BOM.
    let new = old.replace("옛 제목", "새 제목");
    std::fs::write(&path, format!("\u{feff}{new}")).unwrap();
    let ok = app.open_from_path(&path);
    let title = app
        .nodes
        .first()
        .map(|n| n.title.clone())
        .unwrap_or_default();
    let status = app.status.clone();
    let stamp = format!("{:?}", app.config.doc_path);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        !ok || title == "새 제목",
        "opened {title:?}, status {status:?}, doc {stamp}"
    );
}

#[test]
fn a_restored_version_keeps_the_correction_marks() {
    let mut n = crate::node::PromptNode::new(1, "A".into(), "p".into(), true, [0.0, 0.0]);
    n.output = "고친 글".into();
    n.output_edited = true;
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    app.nodes.push(n);
    app.next_id = 2;
    app.run_batch();
    drain(&mut app);
    let kept = app.nodes[0].kept_edit.clone();
    let v = crate::versions::list(&app.extras.doc_id);
    assert!(kept.is_some(), "setup: {:?}", app.nodes[0].output);
    app.nodes[0].prompt = "q".into();
    app.restore_version(&v[0].hash);
    assert_eq!(app.nodes[0].kept_edit, kept, "{}", app.status);
}

#[test]
fn putting_back_a_runs_answers_skips_errors_and_cuts() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    app.config.mode = crate::store::RunMode::Chain;
    app.add_node("A".into(), "p".into(), true);
    let long = "가".repeat(30_000);
    app.run_batch();
    app.pending.clear();
    answer(&mut app, 1, crate::run::JobResult::Text(long.clone()));
    drain(&mut app);
    assert_eq!(app.nodes[0].output, long, "setup");
    let rec = newest_record(&app);
    app.restore_run_outputs(&rec);
    let n = app.nodes[0].output.chars().count();
    let mut bad = rec.clone();
    bad.nodes[0].ok = false;
    bad.nodes[0].output = "[오류] 한도".into();
    app.nodes[0].output = "좋은 답".into();
    app.restore_run_outputs(&bad);
    assert!(
        n == 30_000 && app.nodes[0].output == "좋은 답",
        "an unchanged 30,000 answer is now {n}; a good answer is now {:?}; {}",
        app.nodes[0].output,
        app.status
    );
}

#[test]
fn apply_with_nothing_changed_keeps_the_new_answer() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    app.add_node("A".into(), "p".into(), true);
    app.nodes[0].output = "옛 답".into();
    app.open_edit(crate::editwin::Target::Output(1));
    app.nodes[0].output = "새 답".into();
    app.apply_edit();
    assert_eq!(app.nodes[0].output, "새 답", "{}", app.status);
}

#[test]
fn replay_takes_the_recorded_branch() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    app.config.mode = crate::store::RunMode::Chain;
    app.add_node("글".into(), "좋음".into(), true);
    app.add_node("갈래".into(), "예: \"좋음\"\n아니오: *".into(), true);
    app.add_node("예쪽".into(), "예 결과".into(), true);
    app.add_node("아니오쪽".into(), "아니오 결과".into(), true);
    for i in [0, 2, 3] {
        app.nodes[i].mode = NodeMode::Template;
    }
    app.nodes[1].mode = NodeMode::Branch;
    app.nodes[1].inputs = vec![1];
    for (i, b) in [(2, "예"), (3, "아니오")] {
        app.nodes[i].inputs = vec![2];
        app.nodes[i].input_branch.insert(2, b.to_string());
    }
    app.run_batch();
    drain(&mut app);
    let rec = newest_record(&app);
    let took = |a: &App| {
        (
            a.nodes[1].branch_taken.clone(),
            a.nodes[2].output.clone(),
            a.nodes[3].output.clone(),
        )
    };
    let first = took(&app);
    app.nodes[0].prompt = "나쁨".into();
    app.run_batch();
    drain(&mut app);
    let second = took(&app);
    app.nodes[0].prompt = "좋음".into();
    app.replay_run(rec, false);
    drain(&mut app);
    assert_eq!(took(&app), first, "second run {second:?}");
}

#[test]
fn resume_puts_back_the_finished_answer() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    app.config.mode = crate::store::RunMode::Chain;
    app.add_node("a".into(), "p".into(), true);
    app.add_node("b".into(), "p".into(), true);
    app.nodes[1].inputs = vec![1];
    app.nodes[0].output = "지난번 답".into();
    app.run_batch();
    app.pending.clear();
    answer(&mut app, 1, crate::run::JobResult::Text("새 답".into()));
    app.flush_run_record(true);
    let rec = app.runctl.record.clone().expect("a record");
    // Killed before the canvas was saved: the file still has the answer of the run before.
    app.pending.clear();
    app.batch = crate::state::BatchState::Idle;
    app.runctl.record = None;
    app.nodes[0].output = "지난번 답".into();
    app.runctl.resume = Some(rec);
    app.resume_run();
    assert_eq!(app.nodes[0].output, "새 답");
}

#[test]
fn a_suite_does_not_grade_a_target_it_did_not_run() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    let dir = crate::knowledge::tests::temp_dir("bugssuite");
    let data = dir.join("cases.csv");
    std::fs::write(&data, "city\n서울\n부산\n").unwrap();
    app.add_node("답".into(), "답: {{var.city}}".into(), true);
    app.add_node("다른".into(), "x".into(), true);
    app.nodes[0].mode = NodeMode::Template;
    app.nodes[1].mode = NodeMode::Template;
    app.nodes[0].enabled = false;
    app.nodes[0].output = "지난 답: 서울 부산".into();
    app.extras.suites.push(crate::evals::Suite {
        name: "꺼짐".into(),
        dataset: data.display().to_string(),
        target: Some(1),
        checks: vec![crate::evals::Check {
            kind: crate::evals::CheckKind::Contains,
            value: "{{city}}".into(),
            ..Default::default()
        }],
        ..Default::default()
    });
    app.start_suite(0);
    let started = app.suite_drive.is_some();
    suite_to_end(&mut app);
    let doc = app.extras.doc_id.clone();
    let runs = crate::evals::list(&doc, "꺼짐");
    let got = runs.first().map(|r| (r.passed(), r.rows.len()));
    if let Some(d) = crate::evals::dir(&doc, "꺼짐") {
        let _ = std::fs::remove_dir_all(d);
    }
    let _ = std::fs::remove_dir_all(dir);
    assert!(
        !started || got.is_none_or(|g| g.0 == 0),
        "passed {got:?} on an answer from before; {}",
        app.status
    );
}

#[test]
fn a_suite_row_reads_its_own_inputs_in_parallel_mode() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    app.config.mode = crate::store::RunMode::Parallel;
    let dir = crate::knowledge::tests::temp_dir("bugsparallel");
    let data = dir.join("cases.csv");
    std::fs::write(&data, "city\n서울\n부산\n대구\n").unwrap();
    app.add_node("앞".into(), "{{var.city}}".into(), true);
    app.add_node("뒤".into(), "받음 {{1}}".into(), true);
    app.nodes[0].mode = NodeMode::Template;
    app.nodes[1].mode = NodeMode::Template;
    app.nodes[1].inputs = vec![1];
    app.extras.suites.push(crate::evals::Suite {
        name: "병렬".into(),
        dataset: data.display().to_string(),
        target: Some(2),
        checks: vec![crate::evals::Check {
            kind: crate::evals::CheckKind::Contains,
            value: "{{city}}".into(),
            ..Default::default()
        }],
        ..Default::default()
    });
    app.start_suite(0);
    suite_to_end(&mut app);
    let doc = app.extras.doc_id.clone();
    let runs = crate::evals::list(&doc, "병렬");
    let out: Vec<String> = runs[0].rows.iter().map(|r| r.output.clone()).collect();
    if let Some(d) = crate::evals::dir(&doc, "병렬") {
        let _ = std::fs::remove_dir_all(d);
    }
    let _ = std::fs::remove_dir_all(dir);
    assert_eq!(out, ["받음 서울", "받음 부산", "받음 대구"]);
}

#[test]
fn a_node_run_by_hand_drops_its_waiting_retry() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    app.config.mode = crate::store::RunMode::Chain;
    app.add_node("a".into(), "p".into(), true);
    app.nodes[0].auto_retries = Some(2);
    app.run_batch();
    app.pending.clear();
    answer(
        &mut app,
        1,
        crate::run::JobResult::Error(crate::run::JobError::Throttled(429, "busy".into(), 90)),
    );
    assert!(
        app.runctl.retry.contains_key(&1),
        "setup: {:?}",
        app.nodes[0].output
    );
    app.spawn_generate(1);
    app.pending.clear();
    answer(
        &mut app,
        1,
        crate::run::JobResult::Text("손으로 받은 답".into()),
    );
    let waiting = app.runctl.retry.contains_key(&1);
    if let Some(w) = app.runctl.retry.get_mut(&1) {
        w.due = std::time::Instant::now();
    }
    app.fire_due_retries();
    assert!(
        !app.pending.contains_key(&1),
        "asked (and billed) again; still waiting after the answer: {waiting}, output {:?}",
        app.nodes[0].output
    );
}

#[test]
fn a_language_change_is_not_an_unchanged_node() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    app.config.mode = crate::store::RunMode::Chain;
    app.config.reuse_unchanged = true;
    app.add_node("요약".into(), "이 글".into(), true);
    app.nodes[0].mode = NodeMode::Summarize;
    app.run_batch();
    drain(&mut app);
    app.config.lang = crate::i18n::Lang::En;
    app.run_batch();
    let reused = app.nodes[0].reused;
    drain(&mut app);
    assert!(!reused, "the Korean answer is kept on the English screen");
}

#[test]
fn paste_far_away_ends() {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let ctx = egui::Context::default();
        let (mut app, _f) = headless_app(&ctx);
        let mut a = crate::node::PromptNode::new(1, "A".into(), "p".into(), true, [0.0, 0.0]);
        a.pos = [1e30, 1e30];
        let mut b = a.clone();
        b.id = 2;
        b.pos = [0.0, 0.0];
        app.add_node("x".into(), "p".into(), true);
        app.nodes[0] = a;
        app.nodes.push(b);
        app.next_id = 3;
        app.selected = [1, 2].into_iter().collect();
        let text = app.copy_selection().unwrap();
        for _ in 0..2 {
            app.paste_text(&text, Some([0.0, 0.0]));
        }
        let _ = tx.send(());
    });
    assert!(
        rx.recv_timeout(Duration::from_secs(8)).is_ok(),
        "pasting never ends"
    );
}

#[test]
fn a_schedule_waits_for_a_running_suite() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let dir = crate::knowledge::tests::temp_dir("bugssched");
    let data = dir.join("cases.csv");
    std::fs::write(&data, "city\n서울\n부산\n").unwrap();
    app.add_node("답".into(), "답: {{var.city}}".into(), true);
    app.nodes[0].mode = NodeMode::Template;
    app.vars.push(crate::store::RunVar {
        name: "city".into(),
        value: "캔버스 값".into(),
    });
    app.extras.suites.push(crate::evals::Suite {
        name: "예약".into(),
        dataset: data.display().to_string(),
        target: Some(1),
        checks: vec![],
        ..Default::default()
    });
    app.start_suite(0);
    // The canvas's own schedule comes due once, while the first row runs.
    while !app.batch.is_active() {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    let ago = |m| Some(chrono::Local::now() - chrono::Duration::minutes(m));
    app.config.schedule.enabled = true;
    app.config.schedule.repeat = crate::schedule::SchedRepeat::Interval;
    app.config.schedule.time = "00:00".into();
    app.config.schedule.interval_hours = 0;
    app.config.schedule.interval_mins = 5;
    app.config.schedule.armed_at = ago(10);
    app.config.schedule.last_run = ago(5);
    let start = std::time::Instant::now();
    while app.suite_drive.is_some() && start.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(5));
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    let doc = app.extras.doc_id.clone();
    let runs = crate::evals::list(&doc, "예약");
    let out: Vec<String> = runs
        .first()
        .map(|r| r.rows.iter().map(|r| r.output.clone()).collect())
        .unwrap_or_default();
    if let Some(d) = crate::evals::dir(&doc, "예약") {
        let _ = std::fs::remove_dir_all(d);
    }
    let _ = std::fs::remove_dir_all(dir);
    assert_eq!(
        out,
        ["답: 서울", "답: 부산"],
        "scheduled runs {}",
        app.config.schedule.runs_done
    );
}

#[test]
fn typing_300_in_the_time_limit() {
    let ctx = egui::Context::default();
    let mut node = crate::node::PromptNode::new(1, "A".into(), "p".into(), true, [0.0, 0.0]);
    node.timeout_secs = Some(60);
    let mut at = None;
    let pass = |events: Vec<egui::Event>,
                node: &mut crate::node::PromptNode,
                at: &mut Option<egui::Pos2>| {
        ctx.enable_accesskit();
        let _ = crate::theme::test_pass(&ctx, frame_input(screen_rect(), events), |ctx| {
            egui::Area::new(egui::Id::unique("bugs"))
                .fixed_pos([40.0, 40.0])
                .show(ctx, |ui| {
                    ui.set_width(300.0);
                    crate::runui::run_policy_fields(ui, crate::i18n::Lang::Ko, node, 0);
                });
            let ws: Vec<(egui::Id, egui::Rect)> = ctx.viewport(|v| {
                v.this_pass
                    .widgets
                    .layers()
                    .flat_map(|(_, l)| l.iter())
                    .map(|w| (w.id, w.interact_rect))
                    .collect()
            });
            for (id, r) in ws {
                if ctx
                    .accesskit_node_builder(id, |n| n.numeric_value() == Some(60.0))
                    .unwrap_or(false)
                {
                    *at = Some(r.center());
                }
            }
        });
    };
    pass(vec![], &mut node, &mut at);
    pass(vec![], &mut node, &mut at);
    let p = at.expect("the field");
    pass(vec![egui::Event::PointerMoved(p)], &mut node, &mut at);
    pass(vec![left_button(p, true)], &mut node, &mut at);
    pass(vec![left_button(p, false)], &mut node, &mut at);
    pass(vec![], &mut node, &mut at);
    let mut steps = vec![];
    for k in ["3", "0", "0"] {
        pass(vec![egui::Event::Text(k.into())], &mut node, &mut at);
        steps.push(node.timeout_secs);
        pass(vec![], &mut node, &mut at);
    }
    pass(
        vec![key_event(egui::Key::Enter, true, egui::Modifiers::NONE)],
        &mut node,
        &mut at,
    );
    pass(vec![], &mut node, &mut at);
    assert_eq!(node.timeout_secs, Some(300), "after each key {steps:?}");
}

#[test]
fn a_pick_in_a_table_off_screen_takes_no_keys() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = tbl(&mut app, &mut frame, &ctx, &[&["가", "나"], &["1", "2"]]);
    app.table_sel = Some(TableSel {
        id,
        a: [1, 0],
        b: [1, 1],
    });
    app.canvas = [-9000.0, -9000.0];
    app.add_node("카드".into(), "p".into(), true);
    app.nodes[0].pos = [9400.0, 9200.0];
    for _ in 0..3 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    let r = app.nodes[0].last_rect.expect("the card is drawn");
    let mut picked = false;
    for dy in [4.0, 10.0, 16.0, 24.0, 40.0] {
        left_click(
            &mut app,
            &mut frame,
            &ctx,
            egui::pos2(r[0] + r[2].min(120.0), r[1] + dy),
        );
        picked = app.selected.contains(&1);
        if picked {
            break;
        }
    }
    press(&mut app, &mut frame, &ctx, egui::Key::Delete);
    assert_eq!(
        rows(&app, id)[1],
        vec!["1", "2"],
        "card picked {picked}; {}",
        app.status
    );
}

#[test]
fn f2_renaming_is_one_undo_step() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.add_node("옛 이름".into(), "p".into(), true);
    app.nodes[0].pos = [300.0, 200.0];
    app.selected.insert(1);
    for _ in 0..3 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    app.push_undo();
    app.nodes[0].pos = [340.0, 200.0];
    let moved = app.nodes[0].pos;
    press(&mut app, &mut frame, &ctx, egui::Key::F2);
    for _ in 0..3 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    let editing = app.editing_title;
    run_frame(
        &mut app,
        &mut frame,
        &ctx,
        vec![egui::Event::Text("새".into())],
    );
    press(&mut app, &mut frame, &ctx, egui::Key::Enter);
    for _ in 0..2 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    let named = app.nodes[0].title.clone();
    app.undo();
    assert!(
        editing == Some(1) && named != "옛 이름",
        "setup {editing:?} {named}"
    );
    assert_eq!(
        app.nodes[0].pos, moved,
        "the move before was undone too; title {}",
        app.nodes[0].title
    );
}

#[test]
fn alt_and_a_digit_do_not_type_in_a_picked_cell() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = tbl(&mut app, &mut frame, &ctx, &[&["가", "나"], &["10", "2"]]);
    app.table_sel = Some(TableSel {
        id,
        a: [1, 0],
        b: [1, 0],
    });
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let alt = egui::Modifiers::ALT;
    run_frame(
        &mut app,
        &mut frame,
        &ctx,
        vec![
            egui::Event::ModifiersChanged(alt),
            key_event(egui::Key::Num1, true, alt),
            egui::Event::Text("1".into()),
        ],
    );
    run_frame(
        &mut app,
        &mut frame,
        &ctx,
        vec![key_event(egui::Key::Num1, false, alt)],
    );
    assert_eq!(rows(&app, id)[1][0], "10");
}

#[test]
fn a_resumed_run_keeps_its_values() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    app.config.mode = crate::store::RunMode::Chain;
    app.add_node("a".into(), "p".into(), true);
    app.add_node("b".into(), "도시 {{var.city}}".into(), true);
    app.nodes[1].inputs = vec![1];
    app.nodes[1].mode = NodeMode::Template;
    app.vars.push(crate::store::RunVar {
        name: "city".into(),
        value: "캔버스 값".into(),
    });
    app.runctl.vars_override = Some(vec![crate::store::RunVar {
        name: "city".into(),
        value: "부른 쪽 값".into(),
    }]);
    app.run_batch();
    let rec = app.runctl.record.clone().expect("a record");
    app.pending.clear();
    app.batch = crate::state::BatchState::Idle;
    app.runctl.record = None;
    app.runctl.vars_override = None;
    let vars = format!(
        "{:?}",
        rec.vars.iter().map(|v| v.value.clone()).collect::<Vec<_>>()
    );
    app.runctl.resume = Some(rec);
    app.resume_run();
    app.pending.clear();
    answer(&mut app, 1, crate::run::JobResult::Text("a 답".into()));
    drain(&mut app);
    assert_eq!(
        app.nodes[1].output, "도시 부른 쪽 값",
        "the record holds {vars}"
    );
}

#[test]
fn undo_in_the_editor_after_enter() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    app.add_node("A".into(), "a".into(), true);
    app.nodes[0].output = "| 메뉴 | 가격 |\n|---|---|\n| 가 | 1 |\n| 나 | 2 |\n| 다 | 3 |\n".into();
    app.open_edit(crate::editwin::Target::Output(1));
    app.edit_win
        .as_mut()
        .unwrap()
        .show_tab(crate::editwin::Tab::Table);
    let pass = |app: &mut App, events: Vec<egui::Event>| {
        let _ = crate::theme::test_pass(&ctx, frame_input(screen_rect(), events), |ctx| {
            crate::theme::central(ctx, |ui| app.render_edit_window(ctx, ui));
        });
    };
    pass(&mut app, vec![]);
    pass(&mut app, vec![]);
    let id = crate::editwin::cell_id(1, 1);
    ctx.memory_mut(|m| m.request_focus(id));
    pass(&mut app, vec![]);
    pass(&mut app, vec![]);
    for t in ["a", "b", "c"] {
        pass(&mut app, vec![egui::Event::Text(t.into())]);
        pass(
            &mut app,
            vec![key_event(egui::Key::Enter, true, egui::Modifiers::NONE)],
        );
        pass(
            &mut app,
            vec![key_event(egui::Key::Enter, false, egui::Modifiers::NONE)],
        );
        pass(&mut app, vec![]);
    }
    ctx.memory_mut(|m| {
        if let Some(f) = m.focused() {
            m.surrender_focus(f)
        }
    });
    pass(&mut app, vec![]);
    pass(&mut app, vec![]);
    let g = app.edit_win.as_mut().unwrap().grid.as_mut().unwrap();
    let col = |g: &crate::editwin::Grid| {
        g.rows
            .iter()
            .skip(1)
            .map(|r| r[1].clone())
            .collect::<Vec<_>>()
    };
    let typed = col(g);
    g.undo();
    let after = col(g);
    assert_eq!(
        after,
        vec![typed[0].clone(), typed[1].clone(), "3".to_string()],
        "typed {typed:?}, the first undo gives {after:?}"
    );
}

#[test]
fn a_value_is_not_read_again_as_a_place() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    app.config.mode = crate::store::RunMode::Chain;
    app.add_node("비밀 메모".into(), "x".into(), true);
    app.nodes[0].mode = NodeMode::Template;
    app.nodes[0].prompt = "내부 단가 1200".into();
    app.add_node("b".into(), "고객 이름: {{var.name}}".into(), true);
    app.nodes[1].mode = NodeMode::Template;
    app.nodes[1].inputs = vec![1];
    app.vars.push(crate::store::RunVar {
        name: "name".into(),
        value: "{{1}}".into(),
    });
    app.run_batch();
    drain(&mut app);
    assert_eq!(app.nodes[1].output, "고객 이름: {{1}}");
}

#[test]
fn copied_cards_carry_no_paths_of_this_pc() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    app.add_node("a".into(), "p".into(), true);
    app.nodes[0].attachments = vec!["C:/Users/someone/secret/plan.docx".into()];
    app.nodes[0].form_file = Some("C:/Users/someone/forms/a.xlsx".into());
    app.selected.insert(1);
    let text = app.copy_selection().unwrap();
    assert!(!text.contains("someone"), "{text}");
}

#[test]
fn closing_the_app_keeps_an_open_correction() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    app.add_node("a".into(), "p".into(), true);
    app.nodes[0].output = "모델 답".into();
    app.open_edit(crate::editwin::Target::Output(1));
    app.edit_win.as_mut().unwrap().text = "사람이 고친 글".into();
    eframe::App::on_exit(&mut app, None);
    let kept = app.nodes[0].output == "사람이 고친 글" || app.nodes[0].kept_edit.is_some();
    assert!(kept, "output {:?}", app.nodes[0].output);
}

/// R11: a schedule that ends at the first good answer. The run in between was cancelled, so
/// the card still holds the answer from before it.
#[test]
fn a_cancelled_run_is_no_success_for_the_nodes_own_schedule() {
    let went_on = |answers: Option<u32>| {
        let ctx = egui::Context::default();
        let (mut app, _f) = headless_app(&ctx);
        app.add_node("a".into(), "p".into(), true);
        app.nodes[0].output = "지난번 답".into();
        app.nodes[0].run_count = 3;
        let s = &mut app.nodes[0].sched;
        s.enabled = true;
        s.stop_on_success = true;
        s.loop_count = 5;
        s.runs_done = 1;
        s.answers = answers;
        s.next_due = Some(chrono::Local::now() - chrono::Duration::seconds(1));
        app.tick_node_schedules();
        app.pending.contains_key(&1)
    };
    assert!(went_on(Some(3)), "stopped as if it had succeeded");
    assert!(!went_on(Some(2)), "an answer since the last start is one");
    assert!(!went_on(None), "a file saved before this was kept");
}

/// R2: what a killed run had finished comes back as that run left it: a node no branch led
/// to is still left out, and an answer the record holds cut is asked for again when the
/// saved canvas has another.
#[test]
fn a_resumed_run_knows_what_was_left_out_and_what_is_cut() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    app.config.mode = crate::store::RunMode::Chain;
    for t in ["긴 답", "건너뜀", "아직"] {
        app.add_node(t.into(), "p".into(), true);
    }
    app.nodes[2].inputs = vec![1];
    app.run_batch();
    app.pending.clear();
    let long = "가".repeat(crate::runctl::RECORD_OUTPUT_MAX + 50);
    answer(&mut app, 1, crate::run::JobResult::Text(long.clone()));
    app.nodes[1].branch_skipped = true;
    app.nodes[1].output.clear();
    let mut rec = app.runctl.record.clone().expect("a record");
    let skipped = crate::runctl::RunNode::of(&app.nodes[1], 0);
    assert!(skipped.skipped);
    rec.nodes.retain(|n| n.id != 2);
    rec.nodes.push(skipped);
    rec.done = vec![1, 2];
    rec.queue = vec![1, 2, 3];
    let resumed = |own: &str| {
        let (mut app, _f) = headless_app(&ctx);
        app.config.mode = crate::store::RunMode::Chain;
        for t in ["긴 답", "건너뜀", "아직"] {
            app.add_node(t.into(), "p".into(), true);
        }
        app.nodes[2].inputs = vec![1];
        app.nodes[0].output = own.into();
        app.nodes[1].output = "지난번 답".into();
        app.runctl.resume = Some(rec.clone());
        app.resume_run();
        (
            app.pending.contains_key(&1),
            app.nodes[1].branch_skipped,
            app.batch.queue().to_vec(),
        )
    };
    let (asked, out, queue) = resumed("지난번 답");
    assert!(asked && out, "asked again {asked}, left out {out}");
    assert!(!queue.contains(&2), "{queue:?}");
    let (asked, _, queue) = resumed(&long);
    assert!(!asked, "the canvas has the whole of it");
    assert!(!queue.contains(&1), "{queue:?}");
}

/// R5: a row whose run never reached the target has no answer, whatever the card holds.
#[test]
fn a_suite_row_that_missed_the_target_fails() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    let dir = crate::knowledge::tests::temp_dir("bugssuitemiss");
    let data = dir.join("cases.csv");
    std::fs::write(&data, "city\n서울\n부산\n").unwrap();
    app.add_node("도시".into(), "{{var.city}}".into(), true);
    app.add_node("갈래".into(), "예: \"서울\"\n아니오: *".into(), true);
    app.add_node("답".into(), "서울 부산".into(), true);
    app.nodes[0].mode = NodeMode::Template;
    app.nodes[1].mode = NodeMode::Branch;
    app.nodes[2].mode = NodeMode::Template;
    app.nodes[1].inputs = vec![1];
    app.nodes[2].inputs = vec![2];
    app.nodes[2].input_branch.insert(2, "예".into());
    app.extras.suites.push(crate::evals::Suite {
        name: "못 닿음".into(),
        dataset: data.display().to_string(),
        target: Some(3),
        checks: vec![crate::evals::Check {
            kind: crate::evals::CheckKind::Contains,
            value: "{{city}}".into(),
            ..Default::default()
        }],
        ..Default::default()
    });
    app.start_suite(0);
    suite_to_end(&mut app);
    let doc = app.extras.doc_id.clone();
    let runs = crate::evals::list(&doc, "못 닿음");
    let out: Vec<String> = runs[0].rows.iter().map(|r| r.output.clone()).collect();
    let passed = runs[0].passed();
    if let Some(d) = crate::evals::dir(&doc, "못 닿음") {
        let _ = std::fs::remove_dir_all(d);
    }
    let _ = std::fs::remove_dir_all(dir);
    assert_eq!((out[0].as_str(), out[1].as_str()), ("서울 부산", ""));
    assert_eq!(passed, 1);
}

/// R4: nothing else starts a run while a suite goes from row to row.
#[test]
fn no_other_run_starts_during_a_suite() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    let dir = crate::knowledge::tests::temp_dir("bugssuitebusy");
    let data = dir.join("cases.csv");
    std::fs::write(&data, "city\n서울\n").unwrap();
    app.add_node("답".into(), "{{var.city}}".into(), true);
    app.nodes[0].mode = NodeMode::Template;
    app.extras.suites.push(crate::evals::Suite {
        name: "바쁨".into(),
        dataset: data.display().to_string(),
        target: Some(1),
        checks: vec![],
        ..Default::default()
    });
    app.start_suite(0);
    assert!(app.suite_drive.is_some(), "{}", app.status);
    // Between two rows: the row's batch has ended, the next has not begun.
    app.pending.clear();
    app.batch = crate::state::BatchState::Idle;
    app.run_batch();
    assert!(!app.batch.is_active(), "a run began: {}", app.status);
    let asked = app.canvas_tool("canvas_run", &serde_json::json!({}));
    assert!(asked.is_err_and(|e| e.contains("already going")));
    app.suite_drive = None;
    let _ = std::fs::remove_dir_all(dir);
}

/// R18: the round a judge sent back is counted once, not also on the card that still shows it.
#[test]
fn a_round_sent_back_is_not_counted_twice() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    app.add_node("답".into(), "p".into(), true);
    app.nodes[0].last_cost = Some(0.5);
    app.run_batch();
    app.pending.clear();
    if let crate::state::BatchState::Running { done, .. } = &mut app.batch {
        done.push(1);
    }
    app.runctl.extra_usd = 0.5;
    app.config.budget_usd = 0.8;
    app.runctl.pass_spent.set(None);
    assert!(app.budget_spent().is_some(), "setup: both counted");
    app.judge_wait.insert(9, vec![1]);
    app.runctl.pass_spent.set(None);
    assert_eq!(app.budget_spent(), None);
}

/// N9: a server's question goes when the call that asked it does, and the clock of the run
/// stands still while the person reads it.
#[test]
fn a_question_goes_with_its_call_and_stops_the_clock() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    let ask = |app: &App| {
        let (reply, answer) = std::sync::mpsc::channel();
        let waiting = std::sync::Arc::new(());
        app.asks
            .tx
            .send(crate::mcp::InputAsk {
                server: "예약".into(),
                params: serde_json::json!({"mode": "form"}),
                reply,
                waiting: std::sync::Arc::downgrade(&waiting),
            })
            .unwrap();
        (answer, waiting)
    };
    let job = |app: &mut App| {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut job = crate::run::PendingJob::simple(rx, Duration::from_secs(30));
        job.kind = crate::run::JobKind::Tool {
            server: "예약".into(),
            tool: "book".into(),
        };
        app.pending.insert(7, job);
        tx
    };
    let _tx = job(&mut app);
    let (_answer, waiting) = ask(&app);
    app.poll_asks();
    assert_eq!(app.asks.queue.len(), 1);
    std::thread::sleep(Duration::from_millis(60));
    app.poll_asks();
    let limit = app.pending[&7].timeout;
    assert!(limit >= Duration::from_millis(30_050), "{limit:?}");
    // The call gave up.
    app.asks.form.insert("name".into(), "반쯤".into());
    drop(waiting);
    app.poll_asks();
    assert!(app.asks.queue.is_empty() && app.asks.form.is_empty());
    // The run was stopped: the server hears so at once.
    let (answer, _waiting) = ask(&app);
    app.pending.clear();
    app.poll_asks();
    assert!(app.asks.queue.is_empty());
    assert_eq!(answer.try_recv(), Ok(crate::mcp::InputAnswer::Cancel));
}

/// N7: a new token starts the server again at once, on the same port.
#[test]
fn a_new_token_keeps_the_canvas_server_going() {
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    app.config.mcp_serve_port = free.local_addr().unwrap().port();
    drop(free);
    app.config.mcp_serve = true;
    app.serve_canvas(&ctx);
    assert!(app.canvas_server.is_some(), "{}", app.canvas_server_error);
    for _ in 0..5 {
        app.config.mcp_serve_token = crate::mcpserve::new_token();
        app.canvas_server = None;
        app.serve_canvas(&ctx);
        assert!(app.canvas_server.is_some(), "{}", app.canvas_server_error);
    }
}

/// N14: Ctrl+Z in a cell that moved does not bring back the words of the cell that was
/// there before.
#[test]
fn undo_in_a_moved_cell_stays_with_its_words() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let id = app.add_table_note(Some(spot(&app, 160.0, 140.0)), 2, 3);
    let words = ["가", "나", "다"];
    let table = app.notes[0].table.as_mut().unwrap();
    for (row, word) in table.rows.iter_mut().zip(words) {
        row[0] = word.into();
    }
    for (at, word) in [([1, 0], "Y"), ([0, 0], "X")] {
        app.pick_cell(&ctx, id, at);
        settle(&mut app, &mut frame, &ctx);
        assert!(cell_focused(&ctx, id, at[0], at[1]), "setup {at:?}");
        type_in(&mut app, &mut frame, &ctx, word);
    }
    let before = rows(&app, id);
    assert!(
        before[0][0].contains('X') && before[1][0].contains('Y'),
        "setup {before:?}"
    );
    app.table_move(id, [0, 0], true, true);
    settle(&mut app, &mut frame, &ctx);
    let moved = rows(&app, id);
    assert!(moved[1][0].contains('X'), "setup {moved:?}");
    for pressed in [true, false] {
        let undo = key_event(egui::Key::Z, pressed, egui::Modifiers::COMMAND);
        run_frame(&mut app, &mut frame, &ctx, vec![undo]);
    }
    let now = rows(&app, id);
    let of = |word: char| now.iter().filter(|r| r[0].contains(word)).count();
    assert!(
        words.iter().all(|w| of(w.chars().next().unwrap()) == 1),
        "{moved:?} became {now:?}"
    );
}

/// N12: a middle-button drag that began on a window over the canvas is not the canvas's.
#[test]
fn a_middle_drag_on_a_window_leaves_the_canvas() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.add_node("a".into(), "p".into(), true);
    app.nodes[0].output = "답".into();
    for _ in 0..3 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    let drag = |app: &mut App, frame: &mut eframe::Frame, at: egui::Pos2| {
        let was = app.canvas;
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Middle,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run_frame(app, frame, &ctx, vec![egui::Event::PointerMoved(at)]);
        run_frame(app, frame, &ctx, vec![press(true)]);
        let to = at + egui::vec2(40.0, 30.0);
        run_frame(app, frame, &ctx, vec![egui::Event::PointerMoved(to)]);
        run_frame(app, frame, &ctx, vec![press(false)]);
        run_frame(app, frame, &ctx, vec![]);
        app.canvas != was
    };
    let middle = screen_rect().center();
    assert!(drag(&mut app, &mut frame, middle), "the canvas pans");
    app.notices_open = true;
    for _ in 0..4 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    let on_window = app
        .overlay_rects
        .iter()
        .find(|r| Some(**r) != app.minimap_rect && Some(**r) != app.zoom_bar_rect);
    let on_window = on_window.map(|r| egui::pos2((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0));
    let at = on_window.expect("a window is up");
    assert!(
        !drag(&mut app, &mut frame, at),
        "the canvas moved behind the window"
    );
}

/// L16: a number typed in a card's settings is one step to undo, of its own.
#[test]
fn a_typed_setting_is_one_undo_step() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.add_node("a".into(), "p".into(), true);
    app.push_undo();
    app.nodes[0].pos = [777.0, 0.0];
    // Whole frames, so the calls the frame makes are tested too. The box is no widget here:
    // it is given the keyboard again before each frame.
    let field = egui::Id::unique("a settings box");
    ctx.memory_mut(|m| m.request_focus(field));
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    for typed in [3, 30, 300] {
        app.nodes[0].timeout_secs = Some(typed);
        ctx.memory_mut(|m| m.request_focus(field));
        press(&mut app, &mut frame, &ctx, egui::Key::F20);
    }
    app.undo();
    assert_eq!(
        app.nodes[0].timeout_secs, None,
        "all three keys in one step"
    );
    assert_eq!(app.nodes[0].pos, [777.0, 0.0], "and the move before stays");
    app.undo();
    assert_ne!(app.nodes[0].pos, [777.0, 0.0]);
}

/// N13: F2 on a card too small to show its name brings it near first.
#[test]
fn f2_works_when_zoomed_far_out() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.add_node("옛 이름".into(), "p".into(), true);
    app.nodes[0].pos = [3000.0, 2000.0];
    app.selected.insert(1);
    app.zoom = crate::zoom::MIN_ZOOM;
    for _ in 0..3 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    press(&mut app, &mut frame, &ctx, egui::Key::F2);
    for _ in 0..4 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    let typed = vec![egui::Event::Text("새".into())];
    run_frame(&mut app, &mut frame, &ctx, typed);
    press(&mut app, &mut frame, &ctx, egui::Key::Enter);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    assert_ne!(app.nodes[0].title, "옛 이름", "zoom {}", app.zoom);
}

/// R24: an answer the model declined is asked of the fallback model. R16: what a call used
/// before it failed is on the card.
#[test]
fn a_declined_answer_falls_back_and_its_tokens_count() {
    let used = crate::llm::Usage {
        input: 100,
        output: 20,
        calls: 1,
        ..Default::default()
    };
    let refused = crate::llm::LlmError::Refused("filter".into()).with_usage(Some(used));
    let err = crate::run::JobError::from(refused);
    assert!(err.falls_back(), "{err:?}");
    assert!(!err.is_retryable(), "the same model declines again");
    let more = err.after(Some(used)).billed().expect("counted");
    assert_eq!((more.input, more.output), (200, 40));
    let ctx = egui::Context::default();
    let (mut app, _f) = headless_app(&ctx);
    app.add_node("a".into(), "p".into(), true);
    app.nodes[0].auto_retries = Some(0);
    app.run_batch();
    app.pending.clear();
    let bad = crate::run::JobError::Parse("JSON".into()).after(Some(used));
    answer(&mut app, 1, crate::run::JobResult::Error(bad));
    assert_eq!(app.nodes[0].last_usage.map(|u| u.input), Some(100));
}
