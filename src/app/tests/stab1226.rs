//! The findings of docs/STABILITY_PERF_2026-12-26.md that show in the app: each test states
//! the right behaviour, and failed before its fix.
use super::*;
use crate::closing::LastEnd;
use crate::state::BatchState;

fn app() -> (egui::Context, App, eframe::Frame) {
    let ctx = egui::Context::default();
    let (app, frame) = headless_app(&ctx);
    (ctx, app, frame)
}

/// What the app's own copy has now.
fn saved() -> crate::store::StoredDoc {
    crate::store::load_from(&crate::store::store_path().unwrap()).unwrap()
}

/// The save file held open by somebody else, as a backup program or an editor does it.
#[cfg(windows)]
fn held(path: &std::path::Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt as _;
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path)
        .unwrap()
}

/// A frame's logic in which the window was asked to close, and whether that was called off.
#[cfg(windows)]
fn ask_to_close(ctx: &egui::Context, app: &mut App) -> bool {
    let mut input = egui::RawInput::default();
    input
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    let out = ctx.run_logic(&input, |ctx| app.guard_close(ctx));
    out.viewport_commands
        .get(&egui::ViewportId::ROOT)
        .is_some_and(|c| c.contains(&egui::ViewportCommand::CancelClose))
}

/// A1: a close saves first, and is called off when that fails.
#[cfg(windows)]
#[test]
fn a_close_that_cannot_save_is_called_off() {
    let (ctx, mut app, _frame) = app();
    app.add_node("n".into(), "처음".into(), true);
    assert!(app.save_now());
    app.nodes[0].prompt = "마지막에 고친 말".into();
    app.mark_dirty();
    let lock = held(&crate::store::store_path().unwrap());
    assert!(ask_to_close(&ctx, &mut app), "closed with nothing saved");
    let why = app.close_failed.clone().expect("nothing was asked");
    assert!(!why.is_empty());
    // Closed all the same, when told to.
    app.close_anyway = true;
    assert!(!ask_to_close(&ctx, &mut app));
    app.close_anyway = false;
    // The file is free again: the next try saves and closes.
    drop(lock);
    assert!(!ask_to_close(&ctx, &mut app));
    assert!(app.close_failed.is_none());
    assert_eq!(saved().nodes[0].prompt, "마지막에 고친 말");
}

/// A1: an answer that comes in with the closing frame is no less worth saving (12-26, in a
/// real window: the close was let through before the answer was looked at).
#[cfg(windows)]
#[test]
fn an_answer_in_the_last_frame_is_not_lost() {
    let (ctx, mut app, mut frame) = app();
    app.add_node("n".into(), "p".into(), true);
    assert!(app.save_now());
    let (tx, rx) = std::sync::mpsc::channel();
    app.pending.insert(
        1,
        crate::run::PendingJob {
            rx,
            progress: None,
            started: std::time::Instant::now(),
            timeout: Duration::from_secs(60),
            kind: crate::run::JobKind::Generate,
            cancel: None,
        },
    );
    tx.send(crate::run::JobResult::Text("늦게 온 답".into()))
        .unwrap();
    let lock = held(&crate::store::store_path().unwrap());
    let mut raw = frame_input(screen_rect(), vec![]);
    let window = raw.viewports.entry(egui::ViewportId::ROOT).or_default();
    window.events.push(egui::ViewportEvent::Close);
    let out = crate::theme::test_pass(&ctx, raw, |ctx| app.update(ctx, &mut frame));
    assert_eq!(
        app.nodes[0].output, "늦게 온 답",
        "setup: the answer came in"
    );
    let said = &out.viewport_output[&egui::ViewportId::ROOT].commands;
    assert!(
        said.contains(&egui::ViewportCommand::CancelClose),
        "closed with the answer nowhere: {said:?}"
    );
    drop(lock);
    assert!(app.save_now());
    assert_eq!(saved().nodes[0].output, "늦게 온 답");
}

/// A1: only the view moved, and that cannot be saved: not worth a question.
#[cfg(windows)]
#[test]
fn a_close_with_only_the_view_moved_asks_nothing() {
    let (ctx, mut app, _frame) = app();
    app.add_node("n".into(), "p".into(), true);
    assert!(app.save_now());
    app.canvas[0] += 40.0;
    app.mark_view_moved();
    let lock = held(&crate::store::store_path().unwrap());
    assert!(!ask_to_close(&ctx, &mut app));
    drop(lock);
}

/// A2: the words in an open edit window are kept every few seconds, and the card has back
/// what it kept before once the window is done with.
#[test]
fn words_being_edited_are_kept_with_their_card() {
    use crate::editwin::{EditWin, Target};
    let (_ctx, mut app, _frame) = app();
    app.add_node("n".into(), "p".into(), true);
    let id = app.nodes[0].id;
    app.nodes[0].output = "첫 답".into();
    app.edit_win = Some(EditWin::new(Target::Output(id), "첫 답".into()));
    app.tend_draft();
    assert_eq!(app.nodes[0].kept_edit, None, "nothing was changed");
    app.edit_win.as_mut().unwrap().text = "첫 답 고치는 중".into();
    app.tend_draft();
    assert_eq!(app.nodes[0].kept_edit.as_deref(), Some("첫 답 고치는 중"));
    assert!(app.copy_behind, "kept in memory only");
    // Not at every frame.
    app.edit_win.as_mut().unwrap().text = "첫 답 고치는 중 더".into();
    app.tend_draft();
    assert_eq!(app.nodes[0].kept_edit.as_deref(), Some("첫 답 고치는 중"));
    app.draft.as_mut().unwrap().at -= Duration::from_secs(6);
    app.tend_draft();
    assert_eq!(
        app.nodes[0].kept_edit.as_deref(),
        Some("첫 답 고치는 중 더")
    );
    // Let go of: the card offers nothing it did not offer before.
    app.edit_win = None;
    app.tend_draft();
    assert_eq!(app.nodes[0].kept_edit, None);
}

/// B14: after two starts that ended at once, the canvas is set aside, not opened again; the
/// settings stay. After a third not even the file is read.
#[test]
fn a_canvas_that_ends_the_app_is_set_aside() {
    let (_ctx, mut app, _frame) = app();
    app.add_node("위험".into(), "p".into(), true);
    app.config.model = "내 모델".into();
    assert!(app.save_now());
    let path = crate::store::store_path().unwrap();
    let kept = |why: &str| {
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                name.starts_with(&stem) && name.contains(why)
            })
    };
    let ended = |quick| LastEnd {
        crashed: true,
        quick,
        logged: false,
    };
    // Once: it is opened, and said.
    assert!(app.restore_after(ended(1)));
    assert_eq!(app.nodes.len(), 1);
    assert!(app.status.contains("꺼졌습니다") || app.status.contains("closed"));
    // Twice: the settings without the canvas, which is in a file of its own.
    assert!(app.restore_after(ended(2)));
    assert!(app.nodes.is_empty() && app.config.model == "내 모델");
    let aside = kept("crashing").expect("the canvas is nowhere");
    assert_eq!(
        crate::store::load_from(&aside).unwrap().nodes[0].title,
        "위험"
    );
    assert!(
        app.status.contains(&aside.display().to_string()),
        "{}",
        app.status
    );
    // Three times: the file is moved out of the way unread.
    std::fs::write(&path, "{\"nodes\": 읽으면 꺼지는 파일").unwrap();
    assert!(!app.restore_after(ended(3)));
    let unread = kept("unreadable").expect("the file is nowhere");
    assert!(std::fs::read_to_string(unread).unwrap().contains("꺼지는"));
}

/// B16: the canvas another took the place of is on the disk when the app is gone.
#[test]
fn a_replaced_canvas_is_written_before_the_app_ends() {
    let (_ctx, mut app, _frame) = app();
    app.add_node("n".into(), "바뀌기 전".into(), true);
    let dir = crate::store::replaced_dir().unwrap();
    app.reset_workspace();
    app.wait_for_files();
    assert!(app.keeping.is_empty());
    let there = std::fs::read_dir(&dir).unwrap().flatten().any(|e| {
        crate::store::load_from(&e.path())
            .is_ok_and(|d| d.nodes.iter().any(|n| n.prompt == "바뀌기 전"))
    });
    assert!(there);
}

/// C1: a big document is written aside: what is typed meanwhile is a change to it, and the
/// app's copy follows.
#[test]
fn a_big_document_is_saved_aside() {
    let (ctx, mut app, _frame) = app();
    let dir = crate::store::TestDir::new("sc_aside");
    let path = dir.path().join("big.json");
    app.add_node("n".into(), "p".into(), true);
    app.nodes[0].output = "긴 답 ".repeat(200_000);
    app.mark_dirty();
    app.save_document_aside(&path);
    assert!(!app.doc_dirty && !path.exists() || app.status.contains("중"));
    app.nodes[0].prompt = "저장하는 동안 친 말".into();
    app.mark_dirty();
    app.settle_doc_save();
    assert!(app.doc_dirty, "typed after the save, and not marked");
    assert_eq!(app.config.doc_path, path.display().to_string());
    let doc = crate::store::load_from(&path).unwrap();
    assert_eq!(
        (doc.nodes[0].prompt.as_str(), doc.nodes[0].output.len()),
        ("p", app.nodes[0].output.len())
    );
    assert_eq!(app.autosaver.wait(), Some(Ok(())));
    assert_eq!(saved().config.doc_path, path.display().to_string());
    // Its own file, unchanged since: Ctrl+S goes straight into it.
    app.save_document();
    app.settle_doc_save();
    assert!(
        !app.doc_dirty && app.overwrite_confirm.is_none(),
        "{}",
        app.status
    );
    app.poll_doc_save(&ctx);
    let doc = crate::store::load_from(&path).unwrap();
    assert_eq!(doc.nodes[0].prompt, "저장하는 동안 친 말");
}

/// C1: a second Ctrl+S during the first neither waits for it nor is forgotten.
#[test]
fn a_second_save_comes_after_the_first() {
    let (ctx, mut app, _frame) = app();
    let dir = crate::store::TestDir::new("sc_again");
    app.add_node("n".into(), "p".into(), true);
    app.nodes[0].output = "긴 답 ".repeat(200_000);
    for by_itself in [true, false] {
        let path = dir.path().join(format!("{by_itself}.json"));
        app.save_document_aside(&path);
        app.nodes[0].prompt = format!("두 번째에 담길 말 {by_itself}");
        app.mark_dirty();
        app.save_document();
        assert!(app.dirty, "waited for the first one");
        let start = std::time::Instant::now();
        while by_itself && (app.dirty || app.status.contains("중")) {
            assert!(start.elapsed() < Duration::from_secs(30), "{}", app.status);
            app.poll_doc_save(&ctx);
        }
        // Or something that has to have it written first.
        app.settle_doc_save();
        let doc = crate::store::load_from(&path).unwrap();
        assert_eq!(doc.nodes[0].prompt, app.nodes[0].prompt);
        assert!(!app.doc_dirty, "{}", app.status);
    }
}

/// C1: a save aside that fails leaves the document as it was, and changed.
#[test]
fn a_save_aside_that_fails_puts_the_file_back() {
    let (_ctx, mut app, _frame) = app();
    let dir = crate::store::TestDir::new("sc_aside_bad");
    app.add_node("n".into(), "p".into(), true);
    app.nodes[0].output = "긴 답 ".repeat(200_000);
    let id = app.extras.doc_id.clone();
    // A file where the folder would be.
    std::fs::write(dir.path().join("file"), "x").unwrap();
    app.save_document_aside(&dir.path().join("file").join("big.json"));
    app.settle_doc_save();
    assert!(app.config.doc_path.is_empty() && app.extras.doc_id == id);
    assert!(app.doc_dirty && app.copy_behind);
}

/// C2: a big canvas is not written over and over while the view moves or words are typed.
#[test]
fn a_big_canvas_is_saved_less_often() {
    let (_ctx, mut app, _frame) = app();
    app.add_node("n".into(), "p".into(), true);
    let ago = |ms| std::time::Instant::now() - Duration::from_millis(ms);
    let saves = |app: &mut App, ms| {
        app.last_save = ago(ms);
        let before = app.save_gen;
        app.autosave(false);
        let _ = app.autosaver.wait();
        app.save_gen != before
    };
    app.dirty = false;
    app.mark_view_moved();
    assert!(!saves(&mut app, 1_000), "a pan was written after a second");
    assert!(saves(&mut app, 3_100));
    // Half a second still, for a change to a canvas that writes fast.
    app.mark_dirty();
    app.autosaver.pretend_took(Duration::from_millis(5));
    assert!(saves(&mut app, 600));
    app.mark_dirty();
    app.autosaver.pretend_took(Duration::from_secs(1));
    assert!(!saves(&mut app, 7_000));
    assert!(saves(&mut app, 8_100));
    app.mark_dirty();
    app.autosaver.pretend_took(Duration::from_secs(9));
    assert!(saves(&mut app, 15_100), "typed words waited too long");
    app.mark_view_moved();
    app.autosaver.pretend_took(Duration::from_secs(1));
    assert!(!saves(&mut app, 19_000));
    assert!(saves(&mut app, 20_100));
}

/// C3: the undo list holds so much text and no more, and always its last few steps.
#[test]
fn the_undo_list_has_a_size() {
    let (_ctx, mut app, _frame) = app();
    for i in 0..20 {
        app.add_node(format!("n{i}"), "p".into(), true);
    }
    app.undo.clear();
    // 40 runs, each with new answers: 12 MB a step.
    for run in 0..40 {
        for n in &mut app.nodes {
            n.output = format!("{run} ").repeat(300_000);
        }
        app.push_undo();
    }
    let kept = app.undo.len();
    assert!((5..40).contains(&kept), "{kept} steps");
    // Steps that share their answers do not count them again.
    app.undo.clear();
    for i in 0..60 {
        app.nodes[0].prompt = format!("{i}");
        app.push_undo();
    }
    assert_eq!(app.undo.len(), 50);
    // The newest step is the one taken back.
    app.nodes[0].prompt = "지금".into();
    app.undo();
    assert_eq!(app.nodes[0].prompt, "59");
}

/// C4: a press on the canvas shares the answers with the press before, also with no undo
/// step yet and right after a run.
#[test]
fn a_press_does_not_copy_every_answer() {
    let (_ctx, mut app, _frame) = app();
    app.add_node("n".into(), "p".into(), true);
    let id = app.nodes[0].id;
    app.undo.clear();
    app.nodes[0].output = "긴 답".repeat(1000);
    let press = |app: &mut App| {
        app.capture_frame_snap(true, true);
        let text = app
            .frame_snap
            .as_ref()
            .unwrap()
            .nodes
            .text_of(id)
            .unwrap()
            .clone();
        app.capture_frame_snap(false, false);
        text
    };
    let first = press(&mut app);
    assert!(
        std::sync::Arc::ptr_eq(&first, &press(&mut app)),
        "copied again"
    );
    // After a run, what its last save took is what the next press shares.
    app.batch = BatchState::Running {
        queue: vec![],
        done: vec![],
        failed: vec![],
        scope: crate::state::BatchScope::All,
    };
    app.nodes[0].output = "새 답".repeat(1000);
    app.mark_dirty();
    app.last_save = std::time::Instant::now() - Duration::from_secs(61);
    app.autosave(false);
    let _ = app.autosaver.wait();
    let ran = app
        .autosave_cards
        .as_ref()
        .unwrap()
        .text_of(id)
        .unwrap()
        .clone();
    app.batch = BatchState::Idle;
    app.mark_dirty();
    app.last_save = std::time::Instant::now() - Duration::from_secs(61);
    app.autosave(false);
    let _ = app.autosaver.wait();
    assert!(std::sync::Arc::ptr_eq(&ran, &press(&mut app)));
    // Another document's cards have the same numbers and nothing to do with these.
    app.reset_workspace();
    app.add_node("other".into(), "p".into(), true);
    assert_eq!(&*press(&mut app), "");
}

/// B15: steps of the app itself have a thread each, so thousands side by side wait for one
/// another, and all of them still run.
#[test]
fn local_steps_do_not_all_start_at_once() {
    let (_ctx, mut app, _frame) = app();
    for i in 0..300 {
        app.add_node(format!("n{i}"), "글".into(), true);
    }
    app.config.mode = crate::store::RunMode::Parallel;
    app.run_batch();
    let mut most = app.pending.len();
    let start = std::time::Instant::now();
    while app.batch.is_active() {
        assert!(start.elapsed() < Duration::from_secs(60), "hung");
        app.poll_jobs();
        most = most.max(app.pending.len());
    }
    assert!((2..=64).contains(&most), "{most} at once");
    assert!(app.nodes.iter().all(|n| !n.output.is_empty()));
}

/// C10: the alarm's text is the head of the run's answers, in the cards' order.
#[test]
fn the_head_of_the_answers_is_theirs() {
    let (_ctx, mut app, _frame) = app();
    for (i, out) in ["하나", "", "셋셋셋", "넷"].iter().enumerate() {
        app.add_node(format!("n{i}"), "p".into(), true);
        app.nodes[i].output = out.to_string();
    }
    let its = [1, 2, 3].into();
    let whole = crate::node::combined_results(&app.nodes[..3]);
    assert_eq!(crate::node::combined_head(&app.nodes, &its, 1200), whole);
    let some = crate::node::combined_head(&app.nodes, &its, 14);
    assert_eq!(some, crate::alarm::cap_text(&whole, 14));
}

/// C11: a linked table is read again when it changed, and only then says something new.
#[test]
fn a_linked_table_is_told_as_it_is_now() {
    let (_ctx, mut app, _frame) = app();
    app.add_node("n".into(), "p".into(), true);
    let rows = vec![
        vec!["a".to_string(), "b".into()],
        vec!["1".into(), "2".into()],
    ];
    let note = app.add_table_from_rows(rows, None, "t").unwrap();
    app.nodes[0].note_inputs = vec![note];
    app.refresh_note_feeds();
    assert!(app.nodes[0].note_feed[0].text.contains("| 1 | 2 |"));
    let table = app.notes.iter_mut().find(|n| n.id == note).unwrap();
    table.table.as_mut().unwrap().rows[1][1] = "바뀜".into();
    app.refresh_note_feed_of(1);
    assert!(app.nodes[0].note_feed[0].text.contains("바뀜"));
}

/// A server for the tests below: answers everything, and ends when told `bye`.
fn tool_server(name: &str) -> crate::mcp::McpServerConfig {
    const SERVER: &str = r#"
import json, sys
for line in sys.stdin:
    msg = json.loads(line)
    if "id" not in msg:
        continue
    if msg["method"] == "initialize":
        result = {"protocolVersion": "2024-11-05", "capabilities": {}}
    elif msg["method"] == "tools/list":
        result = {"tools": [{"name": "echo", "description": "d"}]}
    elif msg["method"] == "tools/call":
        sys.exit(0)
    else:
        result = {}
    print(json.dumps({"jsonrpc": "2.0", "id": msg["id"], "result": result}), flush=True)
"#;
    crate::mcp::McpServerConfig {
        name: name.to_string(),
        command: "python".to_string(),
        args: vec!["-u".to_string(), "-c".to_string(), SERVER.to_string()],
        auth: String::new(),
        pass_env: Vec::new(),
    }
}

/// Polls until `done`, or fails after 30 seconds.
fn until(app: &mut App, done: impl Fn(&App) -> bool) {
    let start = std::time::Instant::now();
    while !done(app) {
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "{}",
            app.mcp_status
        );
        std::thread::sleep(Duration::from_millis(20));
        app.poll_jobs();
    }
}

/// B8: a server the person connected is connected again at the next start and after it
/// ended; one never connected here, or disconnected, is left alone.
#[test]
fn a_server_that_was_connected_comes_back() {
    if std::process::Command::new("python")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("python not available");
        return;
    }
    let (_ctx, mut app, _frame) = app();
    app.servers = vec![tool_server("mine"), tool_server("never")];
    app.poll_jobs();
    assert!(app.mcp_connecting.is_empty(), "started unasked");
    app.mcp_connect("mine");
    until(&mut app, |a| a.mcp_connecting.is_empty());
    assert!(app.mcp_errors.is_empty(), "{:?}", app.mcp_errors);
    assert_eq!(app.config.mcp_auto, ["mine"]);
    // It ends: connected again by itself, a little later.
    let old = app.mcp.get("mine").unwrap();
    let _ = old.call_tool("bye", serde_json::json!({}), Duration::from_secs(5));
    until(&mut app, |a| !a.mcp.is_connected("mine"));
    assert!(app.reconnect_in().is_some());
    until(&mut app, |a| a.mcp.is_connected("mine"));
    // The next start: the settings remember it.
    let (_ctx, mut next, _frame) = self::app();
    next.servers = app.servers.clone();
    next.config.mcp_auto = app.config.mcp_auto.clone();
    // An agent waits for it rather than starting without tools.
    next.add_node("a".into(), "p".into(), true);
    next.nodes[0].mode = NodeMode::Agent;
    next.run_batch();
    assert!(
        next.pending.is_empty() && next.runctl.retry.contains_key(&1),
        "started without"
    );
    until(&mut next, |a| !a.batch.is_active());
    assert!(next.mcp.is_connected("mine") && !next.mcp.is_connected("never"));
    let said = &next.nodes[0].output;
    assert!(!said.is_empty() && !said.contains("MCP"), "{said}");
}

/// A8: a document file never says which servers to start.
#[test]
fn a_shared_file_does_not_name_servers_to_start() {
    let (_ctx, mut app, _frame) = app();
    app.config.mcp_auto = vec!["mine".into()];
    let doc = app.snapshot();
    assert_eq!(doc.config.mcp_auto, ["mine"]);
    assert!(doc.for_sharing().config.mcp_auto.is_empty());
    assert!(doc.without_secrets().config.mcp_auto.is_empty());
    let mut theirs = app.snapshot();
    theirs.config.mcp_auto = vec!["theirs".into()];
    app.apply_doc(theirs);
    assert_eq!(app.config.mcp_auto, ["mine"]);
}

/// C7: the colours looked up in the map are the ones found one by one.
#[test]
fn the_colour_map_says_what_the_list_says() {
    let mut t = crate::node::NoteTable::new(4, 6);
    t.set_fill([0, 0, 0, 3], Some([1, 2, 3]));
    t.set_fill([2, 1, 4, 2], Some([9, 9, 9]));
    t.set_fill([3, 1, 3, 1], None);
    let map = t.fill_map(|_, _| true);
    let mut coloured = 0;
    for r in 0..t.rows.len() + 1 {
        for c in 0..t.cols() + 1 {
            assert_eq!(map.get(r, c), t.fill_of(r, c), "{r}, {c}");
            coloured += usize::from(map.get(r, c).is_some());
        }
    }
    assert_eq!(coloured, 4 + 5);
    // Only the cells asked for are in it.
    let some = t.fill_map(|r, _| r == 0);
    assert!(some.get(0, 0).is_some() && some.get(2, 1).is_none());
}

/// B13: "clear all" takes two presses, as each memory does.
#[test]
fn all_memories_go_at_the_second_press() {
    let (ctx, mut app, mut frame) = app();
    app.extras.memory = vec![
        serde_json::from_value(serde_json::json!({"key": "a", "text": "하나"})).unwrap(),
        serde_json::from_value(serde_json::json!({"key": "b", "text": "둘"})).unwrap(),
    ];
    app.memory_open = true;
    let mut press = |app: &mut App, label: &str| {
        let mut at = None;
        for _ in 0..5 {
            let raw = frame_input(screen_rect(), vec![]);
            let out = crate::theme::test_pass(&ctx, raw, |ctx| app.update(ctx, &mut frame));
            at = out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            });
        }
        let at = at.unwrap_or_else(|| panic!("no button {label}"));
        left_click(app, &mut frame, &ctx, at);
    };
    press(&mut app, "모두 지우기");
    assert_eq!(app.extras.memory.len(), 2, "gone at the first press");
    press(&mut app, "정말 지우기");
    assert!(app.extras.memory.is_empty());
}
