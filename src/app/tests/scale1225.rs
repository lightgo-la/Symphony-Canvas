//! What 5,000 prompts on one canvas brought out (12-25), and the results page's search and
//! double click.
use super::*;
use crate::rightpage::RightPage;
use crate::run::JobResult;

fn node(app: &App, id: usize) -> &crate::node::PromptNode {
    app.nodes.iter().find(|n| n.id == id).unwrap()
}

/// A running record takes a line for what ended, not all of it again, and reads back whole.
#[test]
fn a_running_record_grows_by_its_steps() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    let dir = crate::runctl::runs_dir().unwrap();
    many_nodes(&mut app, 4, true);
    app.config.keep_runs = 5;
    app.run_batch();
    let id = app.runctl.record.as_ref().unwrap().id.clone();
    let path = crate::runctl::record_path(&dir, &id);
    let steps = crate::runctl::steps_path(&path);
    let whole = std::fs::read(&path).unwrap();
    for n in 1..=2 {
        app.pending.clear();
        answer(&mut app, n, JobResult::Text(format!("답 {n}")));
        app.flush_run_record(true);
    }
    assert_eq!(std::fs::read(&path).unwrap(), whole, "written whole again");
    assert!(steps.exists());
    let rec = crate::runctl::load_record(&path).unwrap();
    assert_eq!(rec.done, vec![1, 2]);
    assert_eq!(rec.running, vec![3]);
    let said: Vec<&str> = rec.nodes.iter().map(|n| n.output.as_str()).collect();
    assert_eq!(said, ["답 1", "답 2"]);
    // The power went in the middle of a line: what came before it stands.
    let mut cut = std::fs::read(&steps).unwrap();
    cut.extend_from_slice(b"\n{\"rev\":1,\"nodes\":[{\"id\":3,\"out");
    std::fs::write(&steps, &cut).unwrap();
    assert_eq!(crate::runctl::load_record(&path).unwrap().done, vec![1, 2]);
    let left = crate::runctl::interrupted_run(&dir, &app.nodes).expect("offered");
    assert_eq!(left.done, vec![1, 2]);
    // Its end writes it whole, and the steps go.
    app.pending.clear();
    app.end_run_record(crate::runctl::RunState::Interrupted);
    assert!(!steps.exists());
    let rec = crate::runctl::load_record(&path).unwrap();
    assert_eq!((rec.done.len(), rec.nodes.len()), (2, 2));
    app.batch = crate::state::BatchState::Idle;
}

/// More than 500 copied cards come back; far too many are named as that.
#[test]
fn a_big_copy_pastes() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    many_nodes(&mut app, 700, true);
    let mut text = serde_json::json!({"symphony_canvas": 1, "nodes": app.nodes});
    assert!(app.paste_text(&text.to_string(), Some([0.0, 0.0])));
    assert_eq!(app.nodes.len(), 1_400, "{}", app.status);
    let one = text["nodes"][0].clone();
    text["nodes"] = serde_json::Value::Array(vec![one; 20_001]);
    assert!(!app.paste_text(&text.to_string(), Some([0.0, 0.0])));
    assert!(app.status.contains("20001"), "{}", app.status);
}

/// A new card in the middle of a big tiled board lies on no other.
#[test]
fn a_card_added_to_a_full_board_lies_on_none() {
    let taken: Vec<[f32; 4]> = (0..60 * 60)
        .map(|i| {
            let (x, y) = ((i % 60) as f32 * 340.0, (i / 60) as f32 * 480.0);
            [x, y, x + 330.0, y + 470.0]
        })
        .collect();
    for want in [
        [10_000.0, 14_000.0],
        [600.0, 14_000.0],
        [10_000.0, 28_000.0],
    ] {
        let p = crate::node::find_free_spot(want, [330.0, 470.0], &taken, 16.0);
        let r = [p[0], p[1], p[0] + 330.0, p[1] + 470.0];
        assert!(
            taken
                .iter()
                .all(|t| !crate::node::rects_overlap(r, *t, 0.0)),
            "{want:?} -> {p:?}"
        );
    }
}

/// Very many paid nodes started by hand are asked about once, and "run anyway" starts them;
/// free ones and a start nobody watches are not.
#[test]
fn a_very_big_paid_run_is_asked_about_first() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    no_network(&mut app);
    many_nodes(&mut app, crate::runctl::ASK_FROM, false);
    app.run_batch();
    assert!(app.runctl.blocked.is_none(), "free");
    app.cancel_all();
    app.batch = crate::state::BatchState::Idle;
    app.pending.clear();
    for n in &mut app.nodes {
        n.provider = Some(crate::store::Provider::Claude);
        n.model = Some("claude-sonnet-5-5".to_string());
    }
    app.nodes[0].enabled = false;
    app.run_batch();
    assert!(app.runctl.blocked.is_none(), "one below the number");
    app.cancel_all();
    app.batch = crate::state::BatchState::Idle;
    app.pending.clear();
    app.nodes[0].enabled = true;
    app.menu_page = None;
    app.run_batch();
    let held = app.runctl.blocked.clone().expect("asked");
    assert!(
        held.why.as_ref().is_some_and(|w| w.contains("200")),
        "{held:?}"
    );
    assert!(app.pending.is_empty() && !app.batch.is_active());
    assert_eq!(app.menu_page, Some(crate::menupage::MenuPage::Run));
    assert_eq!(app.run_alerts().len(), 1);
    app.run_anyway();
    assert!(app.runctl.blocked.is_none() && app.batch.is_active());
    app.cancel_all();
}

/// A node given more than any model reads: asked about before the rest is paid for, and not
/// sent when it is started all the same.
#[test]
fn a_text_no_model_reads_is_not_sent() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    no_network(&mut app);
    many_nodes(&mut app, 301, false);
    let last = app.nodes.len() - 1;
    app.nodes[last].inputs = (1..=300).collect();
    app.nodes[last].provider = Some(crate::store::Provider::Claude);
    app.nodes[last].model = Some("claude-sonnet-5-5".to_string());
    for n in &mut app.nodes[..300] {
        n.output = "가나다라마".repeat(3_000);
    }
    app.selected = [301].into();
    app.run_selected();
    let why = app.runctl.blocked.clone().expect("asked").why.unwrap();
    assert!(why.contains("단계 300"), "{why}");
    app.runctl.blocked = None;
    app.spawn_generate(301);
    assert!(!app.pending.contains_key(&301), "sent");
    assert!(crate::node::is_error_output(&node(&app, 301).output));
    // Half of it goes.
    for n in &mut app.nodes[..300] {
        n.output = "가나다라마".repeat(1_000);
    }
    app.spawn_generate(301);
    assert!(app.pending.contains_key(&301), "{}", app.status);
    app.cancel_all();
}

/// Deleting many takes them, their links and their places in the run in one go.
#[test]
fn many_cards_go_at_once() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    many_nodes(&mut app, 10, true);
    app.run_batch();
    let gone: Vec<usize> = (1..=8).collect();
    app.delete_nodes(&gone);
    assert_eq!(app.nodes.iter().map(|n| n.id).collect::<Vec<_>>(), [9, 10]);
    assert!(node(&app, 9).inputs.is_empty() && node(&app, 10).inputs == [9]);
    assert!(app.batch.queue().iter().all(|id| *id >= 9));
    app.cancel_all();
    app.undo();
    assert_eq!(app.nodes.len(), 10);
}

/// A card of very many inputs lists the first of them and says how many more there are.
#[test]
fn a_card_lists_the_first_of_its_many_inputs() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    many_nodes(&mut app, 121, false);
    for n in &mut app.nodes {
        n.pos = [-9000.0, -9000.0];
    }
    app.nodes[120].inputs = (1..=120).collect();
    app.selected = [121].into();
    app.results_open = true;
    app.results_tab = RightPage::Node;
    settle(&mut app, &mut frame, &ctx);
    let more = any_widget(&mut app, &mut frame, &ctx, |n| {
        [n.label(), n.value()].contains(&Some("외 70개"))
    });
    assert!(more.is_some());
}

/// The menu's search finds words of the prompt too, after the titles.
#[test]
fn the_search_reads_the_prompts() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.add_node("요약".into(), "첫 줄\n  Quarterly 매출을 정리".into(), true);
    app.search = "quarterly 매".into();
    app.menu_page = Some(crate::menupage::MenuPage::Node);
    let hit = any_widget(&mut app, &mut frame, &ctx, |n| {
        n.label() == Some("요약: Quarterly 매출을 정리")
    });
    assert!(hit.is_some());
}

/// With everything selected the assistant is told how many, not each of 5,000 ids.
#[test]
fn the_assistant_list_has_an_end() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    many_nodes(&mut app, 5_000, true);
    app.selected = (1..=5_000).collect();
    let (blocks, _) = app.assist_context("정리해 줘", &[], &[], crate::store::Provider::Claude);
    let list = &blocks.iter().find(|b| b.source == "canvas").unwrap().text;
    assert!(list.chars().count() < 52_000, "{}", list.chars().count());
    assert!(list.contains("and 4900 more"), "{}", &list[..300]);
    assert!(list.contains("more nodes are not listed"));
}

/// The history lists runs without their answers and reads the picked one whole.
#[test]
fn the_history_reads_the_picked_run_whole() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    many_nodes(&mut app, 1, false);
    app.run_batch();
    app.pending.clear();
    answer(&mut app, 1, JobResult::Text("기록된 답".into()));
    let id = app.runctl.last_run_id.clone().unwrap();
    app.runctl.history_open = true;
    app.runctl.history_pick = Some(id.clone());
    settle(&mut app, &mut frame, &ctx);
    let listed = app.runctl.history.as_ref().unwrap();
    let head = listed.iter().find(|r| r.id == id).unwrap();
    assert!(head.nodes[0].output.is_empty());
    let whole = app.runctl.history_whole.as_ref().unwrap();
    assert_eq!(whole.got.0.as_ref().unwrap().nodes[0].output, "기록된 답");
    app.runctl.history_open = false;
}

/// A big file is read aside and opens a moment later; a new canvas meanwhile drops it.
#[test]
fn a_big_file_opens_from_aside() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    many_nodes(&mut app, 3, false);
    app.nodes[0].output = "가".repeat(2 << 20);
    let path = std::env::temp_dir().join(format!("symphony-big-{}.json", std::process::id()));
    crate::store::save_to(&path, &app.snapshot()).unwrap();
    app.nodes.truncate(1);
    app.open_picked(&path);
    assert!(app.opening.is_some() && app.nodes.len() == 1);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while app.opening.is_some() && std::time::Instant::now() < until {
        app.poll_opening(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(app.nodes.len(), 3, "{}", app.status);
    app.open_picked(&path);
    app.reset_workspace();
    assert!(app.opening.is_none() && app.nodes.is_empty());
    let _ = std::fs::remove_file(&path);
}

/// The results page with three answers on it.
fn results(app: &mut App, frame: &mut eframe::Frame, ctx: &egui::Context) {
    many_nodes(app, 3, false);
    for (n, text) in app
        .nodes
        .iter_mut()
        .zip(["사과 하나", "Banana 둘", "포도 셋"])
    {
        n.pos = [-9000.0, -9000.0];
        n.output = text.to_string();
    }
    app.results_open = true;
    app.results_tab = RightPage::Results;
    settle(app, frame, ctx);
}

fn shown(app: &mut App, frame: &mut eframe::Frame, ctx: &egui::Context, text: &str) -> bool {
    any_widget(app, frame, ctx, |n| {
        [n.label(), n.value()].contains(&Some(text))
    })
    .is_some()
}

/// The results' search keeps the nodes with the words in their title or answer.
#[test]
fn the_results_are_searched() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    results(&mut app, &mut frame, &ctx);
    for (words, left) in [
        ("banana", vec![2]),
        ("단계 2", vec![3]),
        ("없는 말", vec![]),
        ("", vec![1, 2, 3]),
    ] {
        app.results_search = words.to_string();
        settle(&mut app, &mut frame, &ctx);
        let mut rows: Vec<usize> = app.result_row_rects.keys().copied().collect();
        rows.sort_unstable();
        assert_eq!(rows, left, "{words}");
    }
    app.results_search = "없는 말".into();
    assert!(shown(&mut app, &mut frame, &ctx, "일치하는 항목 없음"));
    // A new answer is found while the words stay.
    app.nodes[0].output = "이제 없는 말이 있다".into();
    settle(&mut app, &mut frame, &ctx);
    assert!(app.result_row_rects.contains_key(&1));
    // Far into a long answer: the row shows the place.
    app.nodes[0].output = format!("{}찾는 곳", "가".repeat(crate::node::PREVIEW_CHARS * 3));
    app.results_search = "찾는 곳".into();
    let there = any_widget(&mut app, &mut frame, &ctx, |n| {
        [n.label(), n.value()]
            .iter()
            .flatten()
            .any(|t| t.starts_with('가') && t.ends_with("찾는 곳"))
    });
    assert!(there.is_some());
    app.reset_workspace();
    assert!(app.results_search.is_empty());
}

/// Twice on an answer opens the output window; once does not.
#[test]
fn a_double_click_on_a_result_opens_its_output() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    results(&mut app, &mut frame, &ctx);
    let text = any_widget(&mut app, &mut frame, &ctx, |n| {
        [n.label(), n.value()].contains(&Some("Banana 둘"))
    })
    .expect("the answer");
    left_click(&mut app, &mut frame, &ctx, text);
    assert_eq!(app.output_window, None, "one click");
    settle(&mut app, &mut frame, &ctx);
    let twice = |app: &mut App, frame: &mut eframe::Frame, at: egui::Pos2| {
        run_frame(app, frame, &ctx, vec![egui::Event::PointerMoved(at)]);
        for down in [true, false, true, false] {
            run_frame(app, frame, &ctx, vec![left_button(at, down)]);
        }
    };
    twice(&mut app, &mut frame, text);
    assert_eq!(app.output_window, Some(2));
}

/// Settings → About: words for the developer go to their address, in the mail program or in
/// Gmail; long ones whole to the clipboard, with a note in the mail.
#[test]
fn words_for_the_developer_go_by_mail() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.show_about = true;
    app.feedback_open = true;
    settle(&mut app, &mut frame, &ctx);
    crate::gui::opened_in_test();
    let press = |app: &mut App, frame: &mut eframe::Frame, name: &str| {
        let at = any_widget(app, frame, &ctx, |n| n.label() == Some(name)).expect("button");
        left_click(app, frame, &ctx, at);
        crate::gui::opened_in_test()
    };
    assert!(
        press(&mut app, &mut frame, "메일 앱으로 보내기").is_empty(),
        "nothing written"
    );
    app.feedback = "글꼴을 키워 주세요 & 고마워요".into();
    let to = press(&mut app, &mut frame, "메일 앱으로 보내기");
    assert_eq!(to.len(), 1);
    assert!(
        to[0].starts_with("mailto:lightgo1230@gmail.com?subject="),
        "{to:?}"
    );
    assert!(to[0].contains(&crate::share::percent_encode(
        "글꼴을 키워 주세요 & 고마워요"
    )));
    assert!(to[0].contains(env!("CARGO_PKG_VERSION")));
    assert_eq!(app.feedback, "글꼴을 키워 주세요 & 고마워요", "kept");
    let web = press(&mut app, &mut frame, "Gmail로 보내기");
    assert!(
        web[0].starts_with("https://mail.google.com/mail/?"),
        "{web:?}"
    );
    assert!(web[0].contains("to=lightgo1230%40gmail.com"), "{web:?}");
    app.feedback = "길다 ".repeat(500);
    settle(&mut app, &mut frame, &ctx);
    let long = press(&mut app, &mut frame, "Gmail로 보내기");
    assert!(long[0].len() < 2_100, "{}", long[0].len());
    assert!(app.status.contains("클립보드"), "{}", app.status);
}
