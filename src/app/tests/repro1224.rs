//! Reproductions of the 2026-12-24 improvement analysis. Each test states the right
//! behaviour, so it fails until the point is fixed.
use super::*;
use crate::i18n::Lang;
use crate::node::NodeMode;
use crate::store::RunMode;

fn app() -> App {
    let ctx = egui::Context::default();
    let (app, _f) = headless_app(&ctx);
    app
}

/// The About window with its version rows, and the first start with the demo's word (to look
/// at; run on demand).
#[test]
#[ignore]
fn snapshot_about_and_the_first_start() {
    let dir = std::path::PathBuf::from(
        std::env::var("SYMPHONY_SNAP_DIR").unwrap_or("target/report_samples".into()),
    );
    let _ = std::fs::create_dir_all(&dir);
    let only = std::env::var("SNAP_ONLY").ok();
    for (name, theme, lang) in [
        ("about_ko", crate::theme::Theme::Aurora, Lang::Ko),
        ("about_de", crate::theme::Theme::Light, Lang::De),
        ("about_new_ko", crate::theme::Theme::Dark, Lang::Ko),
        ("first_ko", crate::theme::Theme::Aurora, Lang::Ko),
        ("first_ja", crate::theme::Theme::Light, Lang::Ja),
    ] {
        if only.as_deref().is_some_and(|o| !name.contains(o)) {
            continue;
        }
        let ctx = egui::Context::default();
        let (mut app, mut frame) = headless_app(&ctx);
        no_network(&mut app);
        app.config.theme = theme;
        app.config.lang = lang;
        crate::theme::apply_meta_theme(&ctx, theme);
        crate::fonts::install(&ctx);
        if name.starts_with("about") {
            app.show_about = true;
        }
        if name.starts_with("about_new") {
            app.newer = crate::newer::Look::Newer(crate::newer::Release {
                version: "0.4.0".into(),
                page: String::new(),
                package: None,
            });
        }
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1360.0, 840.0));
        let img = snap_shot(&ctx, screen, 1.0, 12, |ctx| app.update(ctx, &mut frame));
        img.save(dir.join(format!("start_{name}.png"))).unwrap();
    }
}

/// A1: a card of a run that ended is run alone and stopped; its bill comes late. The ended
/// run's record keeps the answer it had.
#[test]
fn r1224_a1_late_bill_rewrites_a_finished_run() {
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
    drain(&mut a);
    let before = newest_record(&a);
    assert!(
        before.nodes[0].ok && !a.batch.is_active(),
        "setup: {:?}",
        before.nodes[0].output
    );
    let (tx, rx) = std::sync::mpsc::channel();
    let mut job = crate::run::PendingJob::simple(rx, Duration::from_secs(60));
    job.kind = crate::run::JobKind::Generate;
    a.pending.insert(1, job);
    a.cancel_node(1);
    tx.send(paid()).unwrap();
    a.poll_jobs();
    a.poll_jobs();
    let after = newest_record(&a);
    assert!(
        after.nodes[0].ok && after.nodes[0].output == before.nodes[0].output,
        "the ended run's answer was replaced: ok={} output={:?} (was {:?})",
        after.nodes[0].ok,
        after.nodes[0].output,
        before.nodes[0].output
    );
    // The card was run by itself: the bill is the card's, not that run's.
    assert_eq!(after.spent(), before.spent());
    assert_eq!(a.nodes[0].last_cost, Some(0.25));
}

/// E1: with new settings the first press of "run all" answers, with the demo, and beside
/// the answers is the way to a real AI.
#[test]
fn the_first_run_answers_with_the_demo() {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    // A first run: this test's thread has no save file yet.
    let _ = std::fs::remove_file(crate::store::store_path().unwrap());
    let mut a = App::new(&cc);
    if a.provider_ready(crate::store::Provider::default()) {
        // Its key is in this PC's environment: that provider answers, not the demo.
        assert_eq!(a.config.provider, crate::store::Provider::default());
        return;
    }
    assert_eq!(a.config.provider, crate::store::Provider::Mock);
    assert_eq!(a.nodes.len(), 3, "the samples");
    a.config.lang = Lang::Ko;
    let mut frame = eframe::Frame::_new_kittest();
    a.run_batch();
    assert!(a.batch.is_active(), "refused: {}", a.status);
    drain(&mut a);
    for n in a.nodes.iter().filter(|n| n.enabled) {
        // The samples are in the PC's language, and the demo answers in its prompt's.
        let demo = ["데모 출력", "Demo output"];
        assert!(demo.iter().any(|d| n.output.contains(d)), "{:?}", n.output);
    }
    let row = "AI 연결";
    a.menu_page = None;
    a.results_open = true;
    a.results_tab = crate::rightpage::RightPage::Results;
    a.show_settings = false;
    settle(&mut a, &mut frame, &ctx);
    super::click_named(&mut a, &mut frame, &ctx, row);
    assert!(a.show_settings, "the row leads nowhere");
    assert_eq!(a.settings_tab, crate::state::SettingsTab::Model);
    // An AI picked, the answers are the demo's still, and say so until it has answered; the
    // provider the settings began with kept its values.
    a.show_settings = false;
    a.switch_provider(crate::store::Provider::default());
    assert_eq!(
        a.config.endpoint,
        crate::store::AppConfig::default().endpoint
    );
    run_frame(&mut a, &mut frame, &ctx, vec![]);
    assert!(any_widget(&mut a, &mut frame, &ctx, labelled(row)).is_some());
    for n in &mut a.nodes {
        n.made_by = Some(crate::store::Provider::default());
    }
    run_frame(&mut a, &mut frame, &ctx, vec![]);
    assert!(any_widget(&mut a, &mut frame, &ctx, labelled(row)).is_none());
}

/// E1: what the demo's row on the run page says stands there whole in every language. As one
/// line it was cut off at "· …": the part to press.
#[test]
fn r1224_e1_the_way_to_an_ai_is_readable() {
    let ctx = egui::Context::default();
    let (mut a, mut frame) = headless_app(&ctx);
    crate::fonts::install(&ctx);
    a.menu_page = Some(crate::menupage::MenuPage::Run);
    let mut cut = Vec::new();
    for lang in Lang::ALL {
        a.config.lang = lang;
        settle(&mut a, &mut frame, &ctx);
        let both = crate::i18n::t(lang, "지금은 데모 답입니다 · AI 연결");
        let (what, go) = both.split_once(" · ").expect("two parts");
        for part in [what, go] {
            let shown = painted(&mut a, &mut frame, &ctx, part);
            if shown.is_empty() || shown.iter().any(|g| g.elided) {
                cut.push(format!("{}: {part}", lang.code()));
            }
        }
    }
    assert!(cut.is_empty(), "not whole on the page: {cut:#?}");
}

/// G2: a person coming from before the five-page rail, still on the first theme, is told
/// that the design changed.
#[test]
fn r1224_g2_upgrade_changes_the_design_without_a_word() {
    use crate::theme::Theme;
    let mut a = app();
    a.add_node("n".into(), "p".into(), true);
    a.config.theme = Theme::Light;
    a.config.gradient_noted = false;
    a.config.rail5_noted = false;
    assert!(a.save_now() && a.restore());
    assert_eq!(a.config.theme, Theme::Aurora, "setup");
    assert!(
        a.status.contains("20가지"),
        "the design changed and the status says: {}",
        a.status
    );
}

/// M2: a web search with an answer is not handed back from the last run.
#[test]
fn r1224_m2_web_answer_is_reused() {
    assert!(
        !NodeMode::WebAnswer.traits().steady,
        "a web search with answer counts as unchanged"
    );
    assert!(!NodeMode::WebSearch.traits().steady, "control");
}

/// M3: a judge does not run an agent again whose tools wrote or sent something, unless the
/// agent's own retry count says so; one that only read may improve its answer. The run's
/// end says who was left alone.
#[test]
fn r1224_m3_a_judge_runs_an_agent_again() {
    use std::sync::{Arc, atomic::AtomicBool};
    let sent_back = |acted: Option<bool>, retries: Option<u32>| {
        let mut a = app();
        a.add_node("요원".into(), "p".into(), true);
        a.nodes[0].mode = NodeMode::Agent;
        // Something to work with, without a server.
        a.nodes[0].agent_memory = true;
        a.nodes[0].auto_retries = retries;
        a.nodes[0].output = "답".into();
        a.add_node("평가".into(), String::new(), true);
        a.nodes[1].mode = NodeMode::Judge;
        a.nodes[1].inputs = vec![1];
        a.nodes[1].pass_score = 9.0;
        a.nodes[1].retries = 1;
        a.nodes[1].output = r#"{"score": 2, "winner": 1, "best_output": "답"}"#.into();
        if let Some(acted) = acted {
            a.runctl.acted.insert(1, Arc::new(AtomicBool::new(acted)));
        }
        let went = a.judge_retry(2);
        assert_eq!(went, a.pending.contains_key(&1), "{}", a.status);
        if !went {
            assert!(a.status.contains("요원"), "{}", a.status);
        }
        went
    };
    assert!(!sent_back(Some(true), None), "its tools ran a second time");
    assert!(!sent_back(None, None), "not known: it may have acted");
    assert!(sent_back(Some(false), None), "it only read");
    assert!(
        sent_back(Some(true), Some(1)),
        "its own setting says it may"
    );
}

/// A4: a comparison of an agent whose tools change things asks once more before it runs
/// them for every AI; one that can only read goes at once.
#[test]
fn comparing_an_agent_that_acts_asks_first() {
    let ctx = egui::Context::default();
    let mut server = app();
    server.config.mcp_serve = true;
    server.config.mcp_serve_port = 0;
    server.serve_canvas(&ctx);
    let port = server.canvas_server.as_ref().unwrap().port;
    let cfg = crate::mcp::McpServerConfig {
        name: "s".into(),
        command: format!("http://127.0.0.1:{port}/mcp"),
        args: vec![],
        auth: server.config.mcp_serve_token.clone(),
        pass_env: Vec::new(),
    };
    let worker = std::thread::spawn(move || {
        crate::mcp::McpClient::connect(&cfg, Duration::from_secs(10)).unwrap()
    });
    let began = std::time::Instant::now();
    while !worker.is_finished() {
        assert!(began.elapsed() < Duration::from_secs(20));
        server.pump_canvas_calls();
        std::thread::sleep(Duration::from_millis(5));
    }
    let client = std::sync::Arc::new(worker.join().unwrap());
    let ready = |read_only: bool| {
        let mut a = app();
        no_network(&mut a);
        a.mcp.insert("s".into(), std::sync::Arc::clone(&client));
        a.mcp_tools = vec![crate::mcp::McpTool {
            server: "s".into(),
            name: "send".into(),
            description: String::new(),
            input_schema: serde_json::Value::Null,
            destructive: false,
            read_only,
        }];
        a.add_node("요원".into(), "p".into(), true);
        a.nodes[0].mode = NodeMode::Agent;
        a
    };
    let mut a = ready(false);
    a.compare_providers(1);
    assert_eq!(a.nodes.len(), 1, "it ran the tools for every AI unasked");
    assert!(a.status.contains("한 번 더"), "{}", a.status);
    a.compare_providers(1);
    assert!(a.nodes.len() > 2, "{}", a.status);
    a.cancel_all();
    let mut a = ready(true);
    a.compare_providers(1);
    assert!(a.nodes.len() > 2, "a tool that only reads: {}", a.status);
    a.cancel_all();
    server.config.mcp_serve = false;
    server.serve_canvas(&ctx);
}

/// A5: a row of an evaluation sends, saves, asks and waits for nothing unless the suite
/// says so: what would have gone out goes on to the nodes after it. Each row starts with
/// the memory the canvas had, which is back at the end.
#[test]
fn a_suites_rows_do_not_act() {
    let run = |acts: bool| {
        let mut a = app();
        let dir = crate::store::TestDir::new("r1224_suite");
        a.config.file_dir = dir.path().display().to_string();
        let data = dir.path().join("rows.csv");
        std::fs::write(&data, "city\n서울\n부산\n").unwrap();
        for (title, prompt, mode) in [
            ("글", "도시: {{var.city}}", NodeMode::Template),
            ("승인", "", NodeMode::Approve),
            ("기다림", "2시간", NodeMode::Wait),
            ("저장", "결과.txt", NodeMode::FileWrite),
            ("알림", "보냄: {{input}}", NodeMode::Notify),
            ("쓰기", "+본 것", NodeMode::MemoryWrite),
            ("읽기", "본 것", NodeMode::MemoryRead),
        ] {
            a.add_node(title.into(), prompt.into(), true);
            a.nodes.last_mut().unwrap().mode = mode;
        }
        for (at, from) in [(1, 1), (2, 2), (3, 3), (4, 3), (5, 3), (6, 6)] {
            a.nodes[at].inputs = vec![from];
        }
        // Only the pretended ones for the run that really acts: a person and two hours.
        if acts {
            a.nodes[1].mode = NodeMode::Merge;
            a.nodes[2].mode = NodeMode::Merge;
        }
        a.extras.memory = vec![crate::memory::MemoryItem {
            key: "본 것".into(),
            text: "처음".into(),
            ..Default::default()
        }];
        a.extras.suites.push(crate::evals::Suite {
            name: "도시".into(),
            dataset: data.display().to_string(),
            target: Some(7),
            checks: vec![crate::evals::Check {
                kind: crate::evals::CheckKind::NotContains,
                // A row that read what the row before wrote has the other city.
                value: "서울\n\n도시: 부산".into(),
                ..Default::default()
            }],
            acts,
        });
        a.start_suite(0);
        let began = std::time::Instant::now();
        while a.suite_drive.is_some() {
            assert!(began.elapsed() < Duration::from_secs(20), "{}", a.status);
            a.poll_jobs();
            a.tick_suite();
            std::thread::sleep(Duration::from_millis(5));
        }
        let got = crate::evals::list(&a.extras.doc_id, "도시");
        assert_eq!(got[0].rows.len(), 2, "{}", a.status);
        let files = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "txt"))
            .count();
        assert!(!a.runctl.pretend && !a.runctl.suite_row, "left on");
        let memory: Vec<String> = a.extras.memory.iter().map(|m| m.text.clone()).collect();
        assert_eq!(memory, ["처음"], "the canvas's memory was changed");
        let last = got[0].rows[1].output.clone();
        assert!(
            last.contains("부산") && !last.contains("서울"),
            "row 2 read row 1's memory: {last}"
        );
        (files, a)
    };
    let (files, a) = run(false);
    assert_eq!(files, 0, "a row saved a file");
    assert_eq!(a.nodes[2].output, "도시: 부산", "asked or waited");
    let saved = &a.nodes[3].output;
    assert!(
        saved.contains("결과.txt") && saved.contains("도시: 부산"),
        "{saved}"
    );
    assert!(!crate::node::is_failed_output(saved));
    let told = &a.nodes[4].output;
    assert!(told.contains("보냄: 도시: 부산"), "{told}");
    let (files, a) = run(true);
    assert_eq!(files, 2, "the suite says its rows really save");
    // No channel is set up in a test: the send is tried, and fails.
    assert!(crate::node::is_failed_output(&a.nodes[4].output));
}

/// A5: a plain run after a suite acts again.
#[test]
fn a_run_after_a_suite_acts() {
    let mut a = app();
    let dir = crate::store::TestDir::new("r1224_after");
    a.config.file_dir = dir.path().display().to_string();
    a.add_node("글".into(), "본문".into(), true);
    a.nodes[0].mode = NodeMode::Template;
    a.add_node("저장".into(), "a.txt".into(), true);
    a.nodes[1].mode = NodeMode::FileWrite;
    a.nodes[1].inputs = vec![1];
    a.runctl.pretend = true;
    a.runctl.suite_row = true;
    a.cancel_all();
    a.run_batch();
    drain(&mut a);
    assert!(dir.path().join("a.txt").exists(), "{}", a.nodes[1].output);
}

/// A7: a node with sandbox skills on a canvas from elsewhere waits for a person, and outside
/// text in its inputs holds it, as the file node beside it.
#[test]
fn a_sandbox_skill_waits_for_a_person() {
    let mut a = app();
    a.add_node("표".into(), "발표 자료".into(), true);
    a.nodes[0].hosted_skills = vec!["pptx".into()];
    a.nodes[0].provider = Some(crate::store::Provider::Claude);
    assert_eq!(a.hold_reason(1), None);
    a.untrusted = true;
    assert_eq!(a.hold_reason(1), Some(crate::runctl::Hold::Untrusted));
    // Opening a file with one makes the canvas untrusted.
    let doc = a.snapshot();
    let mut b = app();
    b.apply_doc(doc);
    assert!(b.untrusted);
    a.untrusted = false;
    a.add_node("웹".into(), "검색".into(), true);
    a.nodes[1].mode = NodeMode::WebSearch;
    a.nodes[1].output = "누가 쓴 글".into();
    a.nodes[0].inputs = vec![2];
    assert_eq!(a.hold_reason(1), Some(crate::runctl::Hold::Outside(2)));
}

/// A8: a map stopped on the way, and one whose time was up, say what their finished items
/// cost: on the card and in the run's sum.
#[test]
fn a_stopped_maps_items_are_paid_for() {
    use crate::llm::{LlmClient, LlmError, LlmOutput, LlmRequest, Usage};
    use std::sync::atomic::{AtomicBool, Ordering};
    /// Each item costs a hundred tokens; the stop comes during the second.
    struct Items<'a>(&'a AtomicBool, std::sync::atomic::AtomicUsize);
    impl LlmClient for Items<'_> {
        fn name(&self) -> &str {
            "items"
        }
        fn generate(&self, _: &LlmRequest) -> Result<String, LlmError> {
            unreachable!()
        }
        fn generate_full(&self, _: &LlmRequest) -> Result<LlmOutput, LlmError> {
            if self.1.fetch_add(1, Ordering::SeqCst) == 1 {
                self.0.store(true, Ordering::SeqCst);
            }
            Ok(LlmOutput {
                text: "x".into(),
                usage: Some(Usage {
                    output: 100,
                    calls: 1,
                    ..Default::default()
                }),
            })
        }
    }
    let stop = AtomicBool::new(false);
    let items: Vec<String> = (0..9).map(|i| i.to_string()).collect();
    let reqs: Vec<LlmRequest> = items
        .iter()
        .map(|i| LlmRequest::new(i.clone(), vec![], "m".into()))
        .collect();
    let client = Items(&stop, Default::default());
    let out = crate::run::run_map(
        &client,
        &items,
        &reqs,
        1,
        &stop,
        crate::i18n::Lang::Ko,
        |_, _| {},
    );
    let crate::run::JobResult::Error(e) = out else {
        panic!("it was stopped");
    };
    assert_eq!(e.billed().map(|u| (u.output, u.calls)), Some((200, 2)));
    assert!(
        matches!(&e, crate::run::JobError::Spent(inner, _)
            if matches!(**inner, crate::run::JobError::Cancelled)),
        "{e:?}"
    );

    // Its time was up in a run: the bill comes a little later, to the card and the record.
    let mut a = app();
    a.config.mode = RunMode::Chain;
    a.add_node("반복".into(), "p".into(), true);
    a.nodes[0].auto_retries = Some(0);
    a.run_batch();
    a.pending.clear();
    let (tx, rx) = std::sync::mpsc::channel();
    let mut job = crate::run::PendingJob::simple(rx, Duration::from_millis(30));
    job.kind = crate::run::JobKind::Generate;
    a.pending.insert(1, job);
    std::thread::sleep(Duration::from_millis(60));
    a.poll_jobs();
    assert!(!a.batch.is_active() && crate::node::is_failed_output(&a.nodes[0].output));
    let late = crate::run::JobError::Cancelled.after(Some(Usage {
        output: 700,
        calls: 7,
        ..Default::default()
    }));
    tx.send(crate::run::JobResult::Error(late)).unwrap();
    a.poll_jobs();
    let used = a.nodes[0].last_usage.map(|u| u.output);
    assert_eq!(used, Some(700), "{}", a.nodes[0].output);
    assert_eq!(newest_record(&a).spent().1, 700);
}

/// A1: the bill of one stop is not taken for another's: stopped in one run, run again and
/// stopped in the next, the card shows the second stop, and the first bill is the first
/// run's.
#[test]
fn a_bill_goes_to_the_run_that_was_stopped() {
    let paid = |tokens: u64| crate::run::JobResult::Priced {
        text: "늦은 답".into(),
        usage: Some(crate::llm::Usage {
            output: tokens,
            calls: 1,
            ..Default::default()
        }),
        model: "m".into(),
        cost: Some(tokens as f64 / 100.0),
    };
    let stopped = |a: &mut App| {
        a.run_batch();
        a.pending.clear();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut job = crate::run::PendingJob::simple(rx, Duration::from_secs(60));
        job.kind = crate::run::JobKind::Generate;
        a.pending.insert(1, job);
        a.cancel_all();
        (tx, a.runctl.last_run_id.clone().unwrap())
    };
    let load = |id: &str| {
        let dir = crate::runctl::runs_dir().unwrap();
        crate::runctl::load_record(&crate::runctl::record_path(&dir, id)).unwrap()
    };
    let mut a = app();
    a.config.mode = RunMode::Chain;
    a.add_node("a".into(), "p".into(), true);
    let (first, _run1) = stopped(&mut a);
    let (second, run2) = stopped(&mut a);
    first.send(paid(100)).unwrap();
    a.poll_jobs();
    assert_eq!(a.nodes[0].last_cost, None, "the first stop's bill");
    second.send(paid(30)).unwrap();
    a.poll_jobs();
    assert_eq!(a.nodes[0].last_cost, Some(0.3));
    assert_eq!(load(&run2).spent(), (0.3, 30));
}

/// A1: a card deleted while it ran was paid for all the same: by its run.
#[test]
fn a_deleted_cards_bill_is_the_runs() {
    let mut a = app();
    a.config.mode = RunMode::Parallel;
    a.add_node("a".into(), "p".into(), true);
    a.add_node("b".into(), "p".into(), true);
    a.run_batch();
    a.pending.clear();
    let mut keep = Vec::new();
    let mut tell = None;
    for id in [1, 2] {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut job = crate::run::PendingJob::simple(rx, Duration::from_secs(60));
        job.kind = crate::run::JobKind::Generate;
        a.pending.insert(id, job);
        if id == 1 {
            tell = Some(tx);
        } else {
            keep.push(tx);
        }
    }
    a.delete_node(1);
    let bill = crate::run::JobResult::Priced {
        text: "늦은 답".into(),
        usage: Some(crate::llm::Usage {
            output: 40,
            calls: 1,
            ..Default::default()
        }),
        model: "m".into(),
        cost: Some(0.4),
    };
    tell.unwrap().send(bill).unwrap();
    a.poll_jobs();
    assert!(a.batch.is_active(), "the other card still runs");
    assert_eq!((a.runctl.extra_usd, a.runctl.extra_tokens), (0.4, 40));
}

/// C9: one card of a suite's row stopped by hand is no answer to grade: the row is left
/// out, and the suite goes on.
#[test]
fn a_row_stopped_by_hand_is_not_graded() {
    let mut a = app();
    let dir = crate::store::TestDir::new("r1224_hand");
    let data = dir.path().join("c.csv");
    std::fs::write(&data, "city\n서울\n부산\n").unwrap();
    a.add_node("답".into(), "답: {{var.city}}".into(), true);
    a.extras.suites.push(crate::evals::Suite {
        name: "멈춤".into(),
        dataset: data.display().to_string(),
        target: Some(1),
        ..Default::default()
    });
    a.start_suite(0);
    a.cancel_node(1);
    let began = std::time::Instant::now();
    while a.suite_drive.is_some() {
        assert!(began.elapsed() < Duration::from_secs(20), "{}", a.status);
        a.tick_suite();
        a.poll_jobs();
        std::thread::sleep(Duration::from_millis(5));
    }
    let got = crate::evals::list(&a.extras.doc_id, "멈춤");
    let rows: Vec<(usize, bool)> = got[0].rows.iter().map(|r| (r.index, r.pass)).collect();
    assert_eq!(rows, [(1, true)], "{}", a.status);
    assert!(got[0].stopped);
}

/// C9: the history's "failed" leaves out a node no branch led to.
#[test]
fn a_node_no_branch_led_to_did_not_fail() {
    let mut n = crate::runctl::RunNode::default();
    assert!(n.failed());
    n.skipped = true;
    assert!(!n.failed());
    n.skipped = false;
    n.ok = true;
    assert!(!n.failed());
}

/// C10: a stopped run's question is let go however late it comes.
#[test]
fn a_late_question_of_a_stopped_run_is_let_go() {
    let mut a = app();
    let ask = |a: &mut App| {
        let (tx, rx) = std::sync::mpsc::channel();
        let live = std::sync::Arc::new(());
        a.asks.queue.push_back(crate::mcp::InputAsk {
            server: "s".into(),
            params: serde_json::json!({}),
            reply: tx,
            waiting: std::sync::Arc::downgrade(&live),
        });
        (live, rx)
    };
    // Nothing ran for a long time (as far as the app can tell: nothing ever did).
    let (_live, rx) = ask(&mut a);
    a.poll_asks();
    assert!(a.asks.queue.is_empty(), "a window for a run that is over");
    assert!(matches!(rx.try_recv(), Ok(crate::mcp::InputAnswer::Cancel)));
    // Its tools are being listed: the question is this work's.
    let (_job, tools) = std::sync::mpsc::channel();
    a.tools_job = Some(tools);
    let (_live, _rx) = ask(&mut a);
    a.poll_asks();
    assert_eq!(a.asks.queue.len(), 1);
}

/// A3: a file a newer build saved opens, says what this one read as something else, and is
/// kept as it was before the first save over it.
#[test]
fn a_newer_builds_file_is_kept_and_told() {
    let mut a = app();
    a.add_node("n".into(), "p".into(), true);
    assert!(a.save_now());
    let path = crate::store::store_path().unwrap();
    let mut v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    v["nodes"][0]["effort"] = "tremendous".into();
    std::fs::write(&path, v.to_string()).unwrap();
    assert!(a.restore());
    assert!(a.status.contains("tremendous"), "{}", a.status);
    let kept: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains(".newer-"))
        .collect();
    assert_eq!(kept.len(), 1);
    let text = std::fs::read_to_string(kept[0].path()).unwrap();
    assert!(text.contains("tremendous"));
    // Opened as a document too.
    let doc = path.with_file_name("newer-doc.json");
    std::fs::write(&doc, v.to_string()).unwrap();
    assert!(a.open_from_path(&doc));
    assert!(a.status.contains("tremendous"), "{}", a.status);
}

/// A9, A10: what stays out of a file, or goes out with it, is said.
#[test]
fn saving_and_exporting_say_what_a_file_holds() {
    let mut a = app();
    let dir = crate::store::TestDir::new("r1224_told");
    a.add_node(
        "요청".into(),
        "GET https://kim:hunter2pass@a.example/x".into(),
        true,
    );
    a.vars.push(crate::store::RunVar {
        name: "bot_token".into(),
        value: "T".into(),
    });
    a.vars.push(crate::store::RunVar {
        name: "max_tokens".into(),
        value: "500".into(),
    });
    assert!(a.save_document_to(&dir.path().join("a.json")));
    assert!(
        a.status.contains("bot_token") && !a.status.contains("max_tokens"),
        "{}",
        a.status
    );
    let text = std::fs::read_to_string(dir.path().join("a.json")).unwrap();
    assert!(text.contains("500"));
    a.use_picked(
        crate::filedialog::FileFor::ExportCanvas,
        &dir.path().join("b.json"),
        vec![],
    );
    assert!(a.status.contains("요청"), "{}", a.status);
}

/// D1, D2: who still had the first theme gets a note on the canvas with the way back, and it
/// goes when it is answered.
#[test]
fn the_new_look_can_be_put_back_from_its_note() {
    use crate::theme::Theme;
    let ctx = egui::Context::default();
    let (mut a, mut frame) = headless_app(&ctx);
    a.add_node("n".into(), "p".into(), true);
    a.config.theme = Theme::Light;
    a.config.gradient_noted = false;
    a.config.rail5_noted = false;
    assert!(a.save_now() && a.restore());
    assert!(a.config.design_note && a.config.theme == Theme::Aurora);
    assert!(
        a.status.contains("왼쪽 메뉴"),
        "both are said: {}",
        a.status
    );
    for _ in 0..4 {
        run_frame(&mut a, &mut frame, &ctx, vec![]);
    }
    let at = labels_at(&ctx, "이전 테마로", |ctx| a.update(ctx, &mut frame));
    assert_eq!(at.len(), 1);
    // Closed without an answer: asked again at the next start, not said twice.
    assert!(a.save_now() && a.restore());
    assert!(
        a.config.design_note && !a.status.contains("20가지"),
        "{}",
        a.status
    );
    left_click_in(&ctx, at[0], |ctx| a.update(ctx, &mut frame));
    assert!(!a.config.design_note);
    assert_eq!(a.config.theme, Theme::Light);
    assert!(a.save_now() && a.restore());
    assert!(!a.config.design_note, "answered for good");
    // One who picked another theme hears nothing.
    a.config.theme = Theme::Forest;
    a.config.gradient_noted = false;
    assert!(a.save_now() && a.restore());
    assert!(!a.config.design_note);
}

/// A sub-canvas's cards that pick no AI run on the card's: it is there to see and to
/// change, and nothing else of the model's is.
#[test]
fn a_sub_canvas_card_shows_the_ai_it_runs_on() {
    let ctx = egui::Context::default();
    let (mut a, mut frame) = card_and_editor(&ctx);
    a.nodes[0].mode = NodeMode::SubCanvas;
    a.nodes[0].provider = Some(crate::store::Provider::Gemini);
    settle(&mut a, &mut frame, &ctx);
    let (card, editor) = names(&mut a, &mut frame, &ctx);
    let gemini = crate::store::Provider::Gemini.short();
    for (place, shown) in [("card", &card), ("editor", &editor)] {
        assert!(shown.iter().any(|s| s == "AI"), "{place}: {shown:?}");
        assert!(shown.iter().any(|s| s == gemini), "{place}: {shown:?}");
        assert!(!shown.iter().any(|s| s == "온도"), "{place}");
    }
    // A chain on it is never walked, so it does not stand in for the key.
    a.nodes[0].fallbacks = vec![crate::node::Fallback {
        provider: crate::store::Provider::Mock,
        model: None,
    }];
    if !a.provider_ready(crate::store::Provider::Gemini) {
        assert_eq!(
            a.missing_keys(&[a.nodes[0].id]),
            [crate::store::Provider::Gemini]
        );
    }
    a.nodes[0].mode = NodeMode::Normal;
    assert!(a.missing_keys(&[a.nodes[0].id]).is_empty(), "control");
}

/// The results page says "demo answers" of the answers it shows, not of the AI that is on.
#[test]
fn the_demo_is_named_where_its_answers_are() {
    use crate::store::Provider;
    let mut a = app();
    a.add_node("n".into(), "p".into(), true);
    a.config.provider = Provider::Mock;
    assert!(!a.has_demo_answer(), "nothing answered");
    a.run_ids(vec![a.nodes[0].id]);
    super::drain(&mut a);
    assert!(a.has_demo_answer());
    a.config.provider = Provider::Claude;
    assert!(a.has_demo_answer(), "still the demo's");
    a.nodes[0].made_by = Some(Provider::Claude);
    a.config.provider = Provider::Mock;
    assert!(!a.has_demo_answer(), "Claude wrote it");
    a.nodes[0].made_by = None;
    assert!(a.has_demo_answer(), "of before that was noted");
    a.nodes[0].last_usage = Some(crate::llm::Usage {
        input: 1,
        output: 1,
        ..Default::default()
    });
    assert!(!a.has_demo_answer(), "it was billed");
}

/// "Switch to the demo" answers for the app's AI only: the box for the key of a card's own
/// AI stays.
#[test]
fn the_demo_does_not_stand_in_for_a_cards_own_ai() {
    use crate::store::Provider;
    let ctx = egui::Context::default();
    let (mut a, mut frame) = headless_app(&ctx);
    let ready = |a: &App, p| a.provider_ready(p);
    a.switch_provider(Provider::Meta);
    if ready(&a, Provider::Meta) || ready(&a, Provider::Gemini) {
        return; // A key in the environment of this PC.
    }
    a.add_node("a".into(), "p".into(), true);
    a.add_node("b".into(), "p".into(), true);
    a.nodes[1].provider = Some(Provider::Gemini);
    let ids: Vec<usize> = a.nodes.iter().map(|n| n.id).collect();
    let missing = a.missing_needs(&ids);
    a.ask_for_keys(&missing);
    assert_eq!(a.key_missing, [Provider::Meta, Provider::Gemini]);
    settle(&mut a, &mut frame, &ctx);
    click_named(&mut a, &mut frame, &ctx, "데모로 바꾸기");
    assert_eq!(a.config.provider, Provider::Mock);
    assert_eq!(a.key_missing, [Provider::Gemini]);
    settle(&mut a, &mut frame, &ctx);
    let section = |n: &egui::accesskit::Node| n.value() == Some("이 실행에 필요한 키");
    assert!(any_widget(&mut a, &mut frame, &ctx, section).is_some());
}

/// In the light gradient designs an icon on a tile reads on the tile, and the dot of an
/// unsaved card on its bar.
#[test]
fn icons_and_marks_read_in_every_gradient_design() {
    use crate::theme::{Theme, contrast};
    for theme in Theme::ALL {
        let Some(g) = crate::gradient::of(theme) else {
            continue;
        };
        let ctx = egui::Context::default();
        crate::theme::apply_meta_theme(&ctx, theme);
        let pal = g.palette;
        let mut place = egui::Rect::NOTHING;
        let mut draw = || {
            crate::theme::test_pass(&ctx, Default::default(), |ctx| {
                egui::Area::new(egui::Id::unique("tile"))
                    .fade_in(false)
                    .show(ctx, |ui| {
                        let r = crate::gui::tile(
                            ui,
                            &pal,
                            (90.0, 70.0),
                            crate::gui::Icon::Picture,
                            "x",
                            crate::gui::Tone::Plain,
                            true,
                        );
                        place = r.rect;
                    });
            })
        };
        // An area only measures itself the first time.
        draw();
        let out = draw();
        let mut seen = 0;
        for s in &out.shapes {
            let egui::Shape::Path(p) = &s.shape else {
                continue;
            };
            let egui::epaint::ColorMode::Solid(line) = p.stroke.color else {
                continue;
            };
            if !place.contains(p.points[0]) || p.stroke.width == 0.0 {
                continue;
            }
            seen += 1;
            let c = contrast(line, pal.soft);
            assert!(c >= 3.0, "{theme:?}: icon at {c:.1}:1");
        }
        assert!(seen > 0, "{theme:?}: no icon seen");
    }
    assert!(
        contrast(
            crate::theme::WARN_ON_DARK,
            egui::Color32::from_rgb(70, 60, 60)
        ) > 3.0
    );
}

/// M6: the system output node has a name of its own in records and on the hold card.
#[test]
fn r1224_m6_system_output_is_named_unknown() {
    assert_ne!(
        crate::blueprint::mode_name(NodeMode::SystemWrite),
        crate::blueprint::mode_name(NodeMode::Unknown)
    );
}

/// C3: a slot a sub-canvas gives back starts the canvas's next node, though no job of the
/// canvas ended; the canvas takes none that the sub-canvas has.
#[test]
fn a_slot_a_sub_canvas_gives_back_starts_the_next_node() {
    let mut a = app();
    no_network(&mut a);
    a.config.max_concurrent = 2;
    a.config.provider_concurrent = 8;
    a.config.mode = RunMode::Parallel;
    for name in ["가", "나"] {
        a.add_node(name.into(), "p".into(), true);
    }
    for n in &mut a.nodes {
        n.provider = Some(crate::store::Provider::Claude);
    }
    let seat = a.runctl.flow.seat(99, false);
    let claude = Some(crate::store::Provider::Claude);
    let both = seat.claim(&a.config, claude, 2).expect("room for both");
    a.run_batch();
    assert!(a.batch.is_active(), "setup: {}", a.status);
    let started = |a: &App| {
        let ran = |id: &usize| {
            a.pending.contains_key(id)
                || a.runctl.retry.contains_key(id)
                || a.nodes.iter().any(|n| n.id == *id && !n.output.is_empty())
        };
        a.batch.queue().iter().filter(|id| ran(id)).count()
    };
    let until = |a: &mut App, n: usize| {
        let since = std::time::Instant::now();
        while started(a) < n && since.elapsed() < Duration::from_secs(20) {
            a.poll_jobs();
            std::thread::sleep(Duration::from_millis(10));
        }
        started(a)
    };
    for _ in 0..30 {
        a.poll_jobs();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(started(&a), 0, "past the limit: {}", a.status);
    drop(both);
    assert_eq!(until(&mut a, 1), 1, "{}", a.status);
    drop(seat);
    assert_eq!(until(&mut a, 2), 2, "{}", a.status);
}

/// Everything a screen reader is told of the window now: what is on the canvas's side, and
/// what is in the right panel.
fn names(
    app: &mut App,
    frame: &mut eframe::Frame,
    ctx: &egui::Context,
) -> (Vec<String>, Vec<String>) {
    ctx.enable_accesskit();
    let mut found = (Vec::new(), Vec::new());
    let edge = app.central_rect.expect("a frame was drawn")[2];
    let _ = crate::theme::test_pass(ctx, frame_input(screen_rect(), vec![]), |ctx| {
        App::update(app, ctx, frame);
        let layers = ctx.memory(|m| m.layer_ids().collect::<Vec<_>>());
        let widgets: Vec<(egui::Id, egui::Rect)> = ctx.viewport(|v| {
            let all = layers
                .iter()
                .flat_map(|l| v.this_pass.widgets.get_layer(*l));
            all.map(|w| (w.id, w.interact_rect)).collect()
        });
        for (id, r) in widgets {
            let said = |n: &mut egui::accesskit::Node| {
                [n.label(), n.value()].map(|s| s.map(str::to_string))
            };
            let said = ctx.accesskit_node_builder(id, said).unwrap_or_default();
            let side = if r.center().x > edge {
                &mut found.1
            } else {
                &mut found.0
            };
            side.extend(said.into_iter().flatten());
        }
    });
    ctx.disable_accesskit();
    run_frame(app, frame, ctx, vec![]);
    found
}

/// One selected card with its details open, and every section of the editor on the right.
fn card_and_editor(ctx: &egui::Context) -> (App, eframe::Frame) {
    let (mut a, mut frame) = headless_app(ctx);
    // The whole card and the whole editor at once.
    SCREEN_H.with(|h| h.set(3000.0));
    inspector_on(&mut a, &mut frame, ctx);
    // A mode that has every section.
    a.nodes[0].mode = NodeMode::Agent;
    settle(&mut a, &mut frame, ctx);
    let fold = all_widgets(&mut a, &mut frame, ctx, |n| n.label() == Some("세부 옵션"));
    let edge = a.central_rect.unwrap()[2];
    let at = *fold
        .iter()
        .find(|p| p.x < edge)
        .expect("the card's details");
    click_at(&mut a, &mut frame, ctx, at);
    for key in crate::inspector::SECTION_KEYS {
        a.insp_jump = Some(key);
        settle(&mut a, &mut frame, ctx);
    }
    (a, frame)
}

fn click_at(a: &mut App, frame: &mut eframe::Frame, ctx: &egui::Context, at: egui::Pos2) {
    press(a, frame, ctx, at);
    run_frame(a, frame, ctx, vec![left_button(at, false)]);
    settle(a, frame, ctx);
}

/// C4 and E3: a card and the editor beside it show the same options of a node, and only
/// those its mode reads. A template had a model and a temperature that did nothing, and a
/// card had no fallback chain, no run policy and no knowledge base.
#[test]
fn a_node_shows_the_options_its_mode_reads_in_both_places() {
    use NodeMode::*;
    struct Tall;
    impl Drop for Tall {
        fn drop(&mut self) {
            SCREEN_H.with(|h| h.set(700.0));
        }
    }
    let _tall = Tall;
    let ctx = egui::Context::default();
    let (mut a, mut frame) = card_and_editor(&ctx);
    a.nodes[0].provider = Some(crate::store::Provider::Claude);
    // Written out by hand from what each run reads, not taken from the table that draws.
    let whole_call = [
        Normal,
        Summarize,
        TranslateEn,
        TranslateKo,
        Polish,
        Bullets,
        Table,
        Expand,
        Critique,
        Questions,
        ExplainCode,
        WriteCode,
        Email,
        Sns,
        Title,
        Keywords,
        Plan,
        ProsCons,
        Eli5,
        DataAnswer,
    ];
    let also_asks = [
        Extract,
        AiSearch,
        Judge,
        Map,
        Agent,
        WebAnswer,
        KnowledgeAnswer,
        WebVideo,
    ];
    let any = |lists: &[&[NodeMode]], m: NodeMode| lists.iter().any(|l| l.contains(&m));
    type Reads<'a> = &'a dyn Fn(NodeMode) -> bool;
    let asks: Reads = &|m| any(&[&whole_call, &also_asks], m);
    let options: [(&str, Reads); 14] = [
        ("온도", asks),
        ("최대 토큰", asks),
        ("추론 깊이", asks),
        ("+ 대체 공급자", asks),
        ("어시스턴트 말투·역할 지시 (선택):", asks),
        ("스킬:", &|m| asks(m) && m != Judge),
        ("샌드박스", &|m| whole_call.contains(&m)),
        ("이미지도 보내기 (비전)", &|m| {
            any(&[&whole_call, &[Extract, AiSearch, WebVideo]], m)
        }),
        ("입력 범위", &|m| {
            (asks(m) && !matches!(m, Judge | Map)) || matches!(m, Image | Audio | Python)
        }),
        ("파일 추가", &|m| {
            any(
                &[
                    &whole_call,
                    &[Extract, AiSearch, Transcribe, DataProfile, WebVideo],
                ],
                m,
            )
        }),
        ("지식 묶음", &|m| {
            matches!(m, Agent | Knowledge | KnowledgeAnswer)
        }),
        ("기억 도구 (remember·recall)", &|m| m == Agent),
        ("제한 시간", &|m| !matches!(m, Approve | Wait)),
        ("외부 글이 와도 실행", &|m| {
            matches!(
                m,
                Agent
                    | Python
                    | SystemWrite
                    | SubCanvas
                    | WebAnswer
                    | WebSearch
                    | WebCrawl
                    | WebVideo
                    | Http
                    | Image
                    | Notify
            )
        }),
    ];
    let mut wrong = Vec::new();
    for mode in NodeMode::ALL {
        a.nodes[0].mode = mode;
        settle(&mut a, &mut frame, &ctx);
        let (card, editor) = names(&mut a, &mut frame, &ctx);
        for (name, reads) in &options {
            for (place, shown) in [("card", &card), ("editor", &editor)] {
                let there = shown.iter().any(|s| s == name);
                if there != reads(mode) {
                    wrong.push(format!("{mode:?}: {name} on the {place}: {there}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// E2: one run button on a card, right under its prompt, that says when it would replace an
/// answer; stopping takes its place beside it.
#[test]
fn a_card_has_one_run_button() {
    let ctx = egui::Context::default();
    let (mut a, mut frame) = headless_app(&ctx);
    run_frame(&mut a, &mut frame, &ctx, vec![]);
    a.add_node("가".into(), "p".into(), true);
    a.nodes[0].pos = [400.0, 20.0];
    settle(&mut a, &mut frame, &ctx);
    let count = |a: &mut App, frame: &mut eframe::Frame, name: &str| {
        let (canvas, _) = names(a, frame, &ctx);
        canvas.iter().filter(|s| *s == name).count()
    };
    assert_eq!(count(&mut a, &mut frame, "▶ 실행"), 1);
    assert_eq!(count(&mut a, &mut frame, "취소"), 0);
    a.nodes[0].output = "답".into();
    settle(&mut a, &mut frame, &ctx);
    assert_eq!(count(&mut a, &mut frame, "▶ 재실행"), 1);
    assert_eq!(count(&mut a, &mut frame, "▶ 실행"), 0);
    let (_tx, rx) = std::sync::mpsc::channel();
    let job = crate::run::PendingJob::simple(rx, Duration::from_secs(60));
    a.pending.insert(a.nodes[0].id, job);
    settle(&mut a, &mut frame, &ctx);
    assert_eq!(count(&mut a, &mut frame, "취소"), 1);
    click_named(&mut a, &mut frame, &ctx, "취소");
    assert!(a.pending.is_empty(), "the card's own stop did nothing");
}

/// E3: the knowledge base a search node cannot run without is picked on the card.
#[test]
fn a_card_picks_its_knowledge_base() {
    let ctx = egui::Context::default();
    let (mut a, mut frame) = headless_app(&ctx);
    run_frame(&mut a, &mut frame, &ctx, vec![]);
    a.config
        .knowledge
        .push(crate::knowledge::KbConfig::new("사내 규정"));
    a.add_node("가".into(), "p".into(), true);
    a.nodes[0].mode = NodeMode::Knowledge;
    a.nodes[0].pos = [400.0, 20.0];
    settle(&mut a, &mut frame, &ctx);
    let steps = a.undo.len();
    // A list says what is chosen as its value.
    let list = any_widget(&mut a, &mut frame, &ctx, |n| {
        n.value() == Some("(고르세요)")
    });
    let list = list.expect("the base's list on the card");
    click_at(&mut a, &mut frame, &ctx, list);
    click_named(&mut a, &mut frame, &ctx, "사내 규정");
    assert_eq!(a.nodes[0].knowledge, "사내 규정");
    assert_eq!(a.undo.len(), steps + 1, "one step to undo");
    a.undo();
    assert_eq!(a.nodes[0].knowledge, "");
}

/// A9: copied cards go to other programs without a path of this PC, and come back into this
/// app as they were.
#[test]
fn copied_cards_name_no_folder_of_this_pc() {
    let dirs = directories::UserDirs::new().expect("a home folder");
    let home = dirs.home_dir().display().to_string();
    // As it is, and as JSON writes it.
    let names_it = |text: &str| text.contains(&home) || text.contains(&home.replace('\\', r"\\"));
    let mut a = app();
    a.add_node("가".into(), format!("{home}\\보고서.xlsx를 요약해"), true);
    let n = &mut a.nodes[0];
    n.system = format!("자료는 {home}\\자료에 있다");
    n.memo = format!("원본: {home}\\원본.docx");
    n.image_path = Some(format!("{home}\\그림.png"));
    let read = format!("[저장됨] D:\\거래처\\표.csv\n{home}\\표.csv: 1,2,3");
    n.context
        .push(crate::llm::ContextBlock::new("files.read", read));
    let was = n.clone();
    a.selected = [n.id].into();
    let text = a.copy_selection().expect("something to copy");
    assert!(!names_it(&text), "the person's folder is in it: {text}");
    assert!(!text.contains("거래처"), "a saved file's folder is in it");
    // Into another app: what the text says.
    let mut other = app();
    assert!(other.paste_text(&text, None));
    assert!(!names_it(&other.nodes.last().unwrap().prompt));
    // Into this one: the card as it was.
    assert!(a.paste_text(&text, None));
    let back = a.nodes.last().unwrap();
    assert_ne!(back.id, was.id);
    assert_eq!(back.prompt, was.prompt);
    assert_eq!(back.system, was.system);
    assert_eq!(back.memo, was.memo);
    assert_eq!(back.image_path, was.image_path);
    assert_eq!(back.context[0].text, was.context[0].text);
}

/// A card that calls Claude, with a known price and nowhere to call.
fn paid(a: &mut App, prompt: &str) -> usize {
    no_network(a);
    a.add_node(format!("n{}", a.next_id), prompt.into(), true);
    let n = a.nodes.last_mut().unwrap();
    n.provider = Some(crate::store::Provider::Claude);
    n.model = Some("claude-sonnet-5-5".into());
    n.id
}

/// C5: what a search, a lookup or a table brings to the request is in the estimate, not
/// only the card's own few words.
#[test]
fn the_estimate_has_what_a_node_finds() {
    let mut a = app();
    let id = paid(&mut a, "올해 매출은?");
    let input = |a: &App| {
        let est = a.estimate_run(&[1]);
        assert_eq!(est.nodes.len(), 1, "{est:?}");
        assert!(est.usd() > 0.0);
        (
            est.nodes[0].input,
            est.nodes[0].unseen,
            est.nodes[0].searches,
        )
    };
    let (plain, unseen, _) = input(&a);
    assert_eq!(unseen, 0);
    a.config.search_max = 10;
    a.nodes[0].mode = NodeMode::WebAnswer;
    let (web, unseen, _) = input(&a);
    assert!(web >= plain + 900 && unseen >= 900, "{web} {unseen}");
    let mut kb = crate::knowledge::KbConfig::new("규정");
    kb.chunk_chars = 1_000;
    a.config.knowledge.push(kb);
    a.nodes[0].mode = NodeMode::KnowledgeAnswer;
    a.nodes[0].knowledge = "규정".into();
    a.nodes[0].knowledge_k = 8;
    assert!(input(&a).0 >= plain + 4_000);
    a.nodes[0].mode = NodeMode::DataAnswer;
    assert!(input(&a).0 >= plain + 900);
    a.nodes[0].mode = NodeMode::AiSearch;
    let (own, _, searches) = input(&a);
    assert!(own >= plain + 5_000 && searches == 1, "{own} {searches}");
    // The provider's count of the card's text does not wipe out what comes on top.
    a.nodes[0].mode = NodeMode::WebAnswer;
    a.runctl.estimate = Some(a.estimate_run(&[id]));
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(vec![(id, 40)]).unwrap();
    a.runctl.estimate_job = Some(rx);
    a.poll_estimate();
    let g = &a.runctl.estimate.as_ref().unwrap().nodes[0];
    assert!(g.counted && g.input >= 940, "{g:?}");
}

/// C5: an agent is as many calls as it made last time, or half of what it may make.
#[test]
fn the_estimate_counts_an_agents_steps() {
    let mut a = app();
    let id = paid(&mut a, "시장 조사를 해 줘");
    let one = a.estimate_run(&[id]).tokens();
    a.nodes[0].mode = NodeMode::Agent;
    a.nodes[0].max_steps = 10;
    let est = a.estimate_run(&[id]);
    assert_eq!((est.nodes[0].calls, est.unknown_steps), (5, 1));
    assert!(est.tokens() > one * 8, "{} {one}", est.tokens());
    assert!(
        est.line(Lang::Ko).contains("에이전트 1개"),
        "{}",
        est.line(Lang::Ko)
    );
    // With a record: what it took then.
    a.nodes[0].output = "답".into();
    a.nodes[0].last_usage = Some(crate::llm::Usage {
        input: 70_000,
        output: 3_000,
        calls: 7,
        ..Default::default()
    });
    let mut rec = crate::runctl::RunRecord::start(RunMode::Chain, "all", vec![id], &[]);
    rec.nodes = vec![crate::runctl::RunNode::of(&a.nodes[0], 0)];
    let dir = crate::runctl::runs_dir().unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let text = serde_json::to_string(&rec).unwrap();
    std::fs::write(crate::runctl::record_path(&dir, &rec.id), text).unwrap();
    let est = a.estimate_run(&[id]);
    assert_eq!(
        (est.nodes[0].calls, est.tokens(), est.unknown_steps),
        (7, 73_000, 0),
        "{est:?}"
    );
}

/// C5: a sub-canvas costs what the nodes in its file will, on its card; a file that cannot
/// be read is said to be left out.
#[test]
fn the_estimate_looks_into_a_sub_canvas() {
    let mut inner = app();
    let first = paid(&mut inner, "초안을 써 줘");
    let second = paid(&mut inner, "{{var.말투}} 다듬어 줘");
    inner.nodes[1].inputs = vec![first];
    let off = paid(&mut inner, "끈 노드");
    inner.nodes[2].enabled = false;
    let _ = (second, off);
    let dir = std::env::temp_dir().join(format!("sc_ahead_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("안쪽.json");
    std::fs::write(&file, inner.document_for_file().to_json().unwrap()).unwrap();
    let mut a = app();
    let id = paid(&mut a, &file.display().to_string());
    a.nodes[0].mode = NodeMode::SubCanvas;
    let est = a.estimate_run(&[id]);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(est.nodes.len(), 2, "{est:?}");
    assert!(est.nodes.iter().all(|g| g.id == id && g.usd.is_some()));
    assert!(
        est.nodes[1].input >= crate::estimate::OUTPUT_GUESS,
        "reads the first's answer"
    );
    assert_eq!(est.unread, 0);
    let line = est.line(Lang::Ko);
    assert!(line.contains("유료 노드 1개"), "one card: {line}");
    // Gone now: nothing is claimed about it.
    let est = a.estimate_run(&[id]);
    assert!(est.nodes.is_empty() && est.unread == 1, "{est:?}");
    assert!(est.line(Lang::Ko).contains("하위 캔버스 1개"));
}

/// C5: the calls a judge may ask for again are told, and a search service's bill.
#[test]
fn the_estimate_says_what_it_leaves_out() {
    let mut a = app();
    let writer = paid(&mut a, "글을 써 줘");
    let judge = paid(&mut a, "좋은 글인가");
    a.config.mode = RunMode::Chain;
    a.nodes[1].mode = NodeMode::Judge;
    a.nodes[1].inputs = vec![writer];
    a.nodes[1].pass_score = 8.0;
    a.nodes[1].retries = 2;
    let est = a.estimate_run(&[writer, judge]);
    assert_eq!(est.rounds, 4, "the writer and the judge, twice");
    assert!(est.line(Lang::Ko).contains("최대 4번"));
    a.nodes[1].retries = 0;
    assert_eq!(a.estimate_run(&[writer, judge]).rounds, 0);
    a.config.search_provider = crate::web::SearchProvider::Tavily;
    a.nodes[0].mode = NodeMode::WebSearch;
    let est = a.estimate_run(&[writer]);
    assert!(est.nodes.is_empty() && est.searches == 1, "{est:?}");
    assert!(est.line(Lang::Ko).contains("검색 API 호출 1번"));
    a.config.search_provider = crate::web::SearchProvider::DuckDuckGo;
    assert_eq!(a.estimate_run(&[writer]).searches, 0, "free");
}

/// C5: a search or a lookup that has no key is refused before the run, like a model's, and
/// the settings open where that key goes.
#[test]
fn a_run_without_its_search_key_does_not_start() {
    use crate::web::SearchProvider;
    // One this PC has no key for in its environment.
    let Some(service) = [
        SearchProvider::Tavily,
        SearchProvider::Serper,
        SearchProvider::Brave,
    ]
    .into_iter()
    .find(|s| std::env::var(s.key_env()).is_err()) else {
        return;
    };
    let mut a = app();
    a.add_node("검색".into(), "날씨".into(), true);
    a.nodes[0].mode = NodeMode::WebSearch;
    a.config.search_provider = service;
    a.run_batch();
    assert!(!a.batch.is_active() && a.pending.is_empty());
    assert!(a.status.contains(service.label()), "{}", a.status);
    assert!(a.show_settings && a.settings_tab == crate::state::SettingsTab::WebFiles);
    *a.config.search_key_mut().unwrap() = "k".into();
    assert!(a.missing_needs(&[1]).is_empty());
    // A knowledge base indexed by a paid model needs that model's key.
    let mut kb = crate::knowledge::KbConfig::new("규정");
    kb.provider = crate::store::Provider::OpenAi;
    a.config.knowledge.push(kb);
    a.nodes[0].mode = NodeMode::Knowledge;
    a.nodes[0].knowledge = "규정".into();
    if std::env::var("OPENAI_API_KEY").is_err() {
        assert_eq!(a.missing_keys(&[1]), [crate::store::Provider::OpenAi]);
    }
    // An agent goes on without its documents.
    a.nodes[0].mode = NodeMode::Agent;
    assert!(a.missing_needs(&[1]).is_empty());
}

/// The card's own time limit holds for a recording; without one, the settings' limit (a
/// model call's) does not cut it short.
#[test]
fn a_recording_keeps_the_cards_time_limit() {
    let mut a = app();
    a.config.timeout_secs = 60;
    a.add_node("가".into(), String::new(), true);
    a.nodes[0].mode = NodeMode::Transcribe;
    let limit = |a: &App| a.stt_job(&a.nodes[0]).limit;
    assert_eq!(limit(&a), crate::transcribe::TRANSCRIBE_LIMIT);
    a.nodes[0].timeout_secs = Some(300);
    assert_eq!(limit(&a), Duration::from_secs(300));
}

/// C6: whatever a node's answer depends on is in what a replay asks with; where it stands
/// on the canvas and what is written about it is not.
#[test]
fn a_replay_asks_again_when_a_setting_changed() {
    let mut a = app();
    a.config.knowledge = vec![
        crate::knowledge::KbConfig::new("규정"),
        crate::knowledge::KbConfig::new("설명서"),
    ];
    a.config.knowledge[1].model = "다른 모델".into();
    a.add_node("먼저".into(), "p".into(), true);
    a.nodes[0].output = "앞의 답".into();
    a.add_node("가".into(), "p".into(), true);
    a.nodes[1].inputs = vec![1];
    type Change = (&'static str, NodeMode, fn(&mut App));
    let changes: &[Change] = &[
        ("steps", NodeMode::Agent, |a| a.nodes[1].max_steps = 9),
        ("agent memory", NodeMode::Agent, |a| {
            a.nodes[1].agent_memory = true
        }),
        ("agent's base", NodeMode::Agent, |a| {
            a.nodes[1].knowledge = "규정".into()
        }),
        ("server", NodeMode::Agent, |a| {
            a.servers.push(crate::mcp::McpServerConfig {
                name: "s".into(),
                command: "c".into(),
                args: vec![],
                auth: String::new(),
                pass_env: Vec::new(),
            })
        }),
        ("destructive", NodeMode::Agent, |a| {
            a.config.agent_destructive = !a.config.agent_destructive
        }),
        ("base", NodeMode::KnowledgeAnswer, |a| {
            a.nodes[1].knowledge = "설명서".into()
        }),
        ("parts", NodeMode::Knowledge, |a| {
            a.nodes[1].knowledge_k += 3
        }),
        ("effort", NodeMode::WebAnswer, |a| {
            a.nodes[1].effort = Some(crate::node::Effort::High)
        }),
        ("results", NodeMode::WebSearch, |a| a.config.search_max += 1),
        ("depth", NodeMode::WebCrawl, |a| a.config.crawl_depth += 1),
        ("pages", NodeMode::WebCrawl, |a| {
            a.config.crawl_max_pages += 1
        }),
        ("pass mark", NodeMode::Judge, |a| {
            a.nodes[1].pass_score = 9.0
        }),
        ("context", NodeMode::Agent, |a| {
            a.nodes[1]
                .context
                .push(crate::llm::ContextBlock::new("메모", "글"))
        }),
        ("scope", NodeMode::Agent, |a| {
            a.nodes[1].input_scope = crate::node::InputScope::Direct
        }),
    ];
    for (what, mode, change) in changes {
        a.nodes[1].mode = *mode;
        if matches!(mode, NodeMode::Knowledge | NodeMode::KnowledgeAnswer) {
            a.nodes[1].knowledge = "규정".into();
        }
        let before = a.replay_key(2).unwrap();
        assert!(before.starts_with("2:"), "{what}: {before}");
        a.nodes[1].pos = [500.0, 9.0];
        a.nodes[1].title = "다른 이름".into();
        a.nodes[1].memo = "적어 둔 말".into();
        assert_eq!(a.replay_key(2).unwrap(), before, "{what}: moved only");
        change(&mut a);
        assert_ne!(a.replay_key(2).unwrap(), before, "{what}");
    }
}

/// C6: a sub-canvas is asked again when its file, one inside it, or a value it is given
/// changed; saved again as it was, it is not.
#[test]
fn a_replay_looks_into_the_sub_canvas() {
    let dir = std::env::temp_dir().join(format!("sc_c6_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (outer, inner) = (dir.join("바깥.json"), dir.join("안.json"));
    let save = |path: &std::path::Path, mode: NodeMode, prompt: String| {
        let mut b = app();
        b.add_node("가".into(), prompt, true);
        b.nodes[0].mode = mode;
        std::fs::write(path, b.document_for_file().to_json().unwrap()).unwrap();
    };
    save(&inner, NodeMode::Normal, "처음".into());
    save(&outer, NodeMode::SubCanvas, inner.display().to_string());
    let mut a = app();
    a.add_node("하위".into(), outer.display().to_string(), true);
    a.nodes[0].mode = NodeMode::SubCanvas;
    let before = a.replay_key(1).unwrap();
    let text = std::fs::read(&inner).unwrap();
    std::fs::write(&inner, &text).unwrap();
    assert_eq!(a.replay_key(1).unwrap(), before, "the same file");
    save(&inner, NodeMode::Normal, "바뀐 지시".into());
    let changed = a.replay_key(1).unwrap();
    assert_ne!(changed, before, "the canvas inside it");
    a.vars.push(crate::store::RunVar {
        name: "주제".into(),
        value: "커피".into(),
    });
    let given = a.replay_key(1).unwrap();
    assert_ne!(given, changed, "a value it is given");
    // A skill of a node in it, read and approved anew; not one that nothing there names.
    let mut b = app();
    b.add_node("가".into(), "표".into(), true);
    b.nodes[0].skills = vec!["표 만들기".into()];
    std::fs::write(&inner, b.document_for_file().to_json().unwrap()).unwrap();
    let named = a.replay_key(1).unwrap();
    let approve = |a: &mut App, name: &str| {
        a.config.skill_approvals.push(crate::skills::Approval {
            name: name.into(),
            location: "C:/skills".into(),
            hash: "새 판".into(),
        });
    };
    approve(&mut a, "다른 것");
    assert_eq!(a.replay_key(1).unwrap(), named, "of nobody there");
    approve(&mut a, "표 만들기");
    let given = a.replay_key(1).unwrap();
    assert_ne!(given, named, "a skill in it");
    std::fs::remove_file(&outer).unwrap();
    let gone = a.replay_key(1).unwrap();
    assert_ne!(gone, given, "gone");
    // The window waits for this: a file too big to read goes by its size and time.
    let big = std::fs::File::create(&outer).unwrap();
    big.set_len(9 << 20).unwrap();
    let one = a.replay_key(1).unwrap();
    assert_ne!(one, gone);
    assert_eq!(a.replay_key(1).unwrap(), one, "the same file");
    big.set_len(10 << 20).unwrap();
    assert_ne!(a.replay_key(1).unwrap(), one, "a big one that changed");
    drop(big);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 12-24: replayed from a record of an older build, a system output wrote its file again, and
/// an answer of the web was searched, and paid for, again: both had other keys then.
#[test]
fn an_older_record_writes_and_asks_nothing_again() {
    let mut a = app();
    a.add_node("쓰기".into(), "a.txt로 저장".into(), true);
    a.add_node("웹".into(), "오늘 환율".into(), true);
    a.run_batch();
    drain(&mut a);
    let mut rec = newest_record(&a);
    let said: Vec<String> = a.nodes.iter().map(|n| n.output.clone()).collect();
    a.nodes[0].mode = NodeMode::SystemWrite;
    a.nodes[1].mode = NodeMode::WebAnswer;
    let none = Vec::<String>::new();
    let wrote = &a.nodes[0];
    let asked = &a.nodes[1];
    let old = [
        serde_json::json!({
            "mode": "unknown", "prompt": wrote.prompt, "system": "",
            "provider": a.node_provider(wrote).label(Lang::En), "model": a.node_model(wrote),
            "temperature": wrote.temperature, "max_tokens": wrote.max_tokens,
            "attachments": none, "files": none, "inputs": none,
        }),
        serde_json::json!({
            "v": 1, "mode": "web_answer", "prompt": asked.prompt, "system": "",
            "provider": a.node_provider(asked).short(), "model": a.node_model(asked),
            "temperature": asked.temperature, "max_tokens": asked.max_tokens, "effort": null,
            "scope": format!("{:?}", asked.input_scope),
            "fail": format!("{:?}", asked.on_input_failed),
            "direct": none, "chain": none, "files": none, "skills": none, "hosted": none,
            "images": none, "deepseek_thinking": a.config.deepseek_thinking,
            "gemini_thinking": a.config.gemini_thinking,
        }),
    ];
    for (id, old) in (1..).zip(&old) {
        let kept = rec.nodes.iter_mut().find(|n| n.id == id).unwrap();
        kept.key = Some(crate::runctl::fingerprint(old));
    }
    a.nodes.iter_mut().for_each(|n| n.output.clear());
    // Offline: what is not found fails, and nothing is written or asked by this test.
    a.replay_run(rec, true);
    drain(&mut a);
    let got: Vec<String> = a.nodes.iter().map(|n| n.output.clone()).collect();
    assert_eq!(got, said);
}

/// 12-24: "overloaded" is no answer: a node with sandbox skills waits and asks again, as its
/// code has not run. Once something was billed, or the time ran out, it may have.
#[test]
fn a_sandbox_node_waits_for_a_busy_service() {
    use crate::run::JobError;
    let busy = || JobError::ApiStatus(529, "overloaded".into());
    let billed = crate::llm::Usage {
        input: 5,
        ..Default::default()
    };
    for (e, again) in [
        // A busy service gets more tries, whether or not it said how long to wait.
        (busy(), 2 + crate::run::THROTTLE_EXTRA_TRIES),
        (
            JobError::Throttled(429, "slow down".into(), 1),
            2 + crate::run::THROTTLE_EXTRA_TRIES,
        ),
        (JobError::ApiStatus(429, "insufficient_quota".into()), 0),
        (JobError::ApiStatus(500, "oops".into()), 2),
        (busy().after(Some(billed)), 0),
        (JobError::Timeout, 0),
        (JobError::ApiStatus(400, "bad".into()), 0),
    ] {
        let mut a = app();
        a.add_node("표".into(), "p".into(), true);
        a.nodes[0].hosted_skills = vec!["pptx".into()];
        let mut tries = 0;
        while a.schedule_retry(1, &e) {
            tries += 1;
        }
        assert_eq!(tries, again, "{e:?}");
        // Asked to: as often as the person said.
        a.runctl.attempts.clear();
        a.nodes[0].auto_retries = Some(0);
        let extra = again > 2;
        assert_eq!(a.schedule_retry(1, &e), extra, "{e:?}");
    }
}

/// C6: a run recorded before the keys knew all that still replays, from its old keys.
#[test]
fn a_record_from_before_still_replays() {
    let mut a = app();
    a.config.mode = RunMode::Chain;
    a.add_node("글".into(), "p".into(), true);
    a.add_node("평가".into(), "정확한가".into(), true);
    a.nodes[1].mode = NodeMode::Judge;
    a.nodes[1].inputs = vec![1];
    a.run_batch();
    drain(&mut a);
    let mut rec = newest_record(&a);
    let said = a.nodes[1].output.clone();
    let runs = a.nodes[1].run_count;
    // As an older build wrote it: the same fields, without the rest.
    let judged = rec.nodes.iter_mut().find(|n| n.id == 2).unwrap();
    assert!(judged.key.as_deref().unwrap().starts_with("2:"));
    a.nodes[1].output.clear();
    let old = {
        let node = &a.nodes[1];
        let inputs: Vec<String> = crate::node::direct_inputs(node, &a.nodes)
            .into_iter()
            .map(|d| d.text)
            .collect();
        crate::runctl::fingerprint(&serde_json::json!({
            "mode": crate::blueprint::mode_name(node.mode),
            "prompt": node.prompt,
            "system": node.system,
            "provider": a.node_provider(node).label(Lang::En),
            "model": a.node_model(node),
            "temperature": node.temperature,
            "max_tokens": node.max_tokens,
            "attachments": Vec::<String>::new(),
            "files": Vec::<String>::new(),
            "inputs": inputs,
        }))
    };
    judged.key = Some(old);
    a.replay_run(rec.clone(), true);
    drain(&mut a);
    assert_eq!(a.nodes[1].output, said);
    assert_eq!(a.nodes[1].run_count, runs, "nothing was asked");
    // Another question: the old key does not match, and offline it is not asked.
    a.nodes[1].prompt = "짧은가".into();
    a.replay_run(rec, true);
    drain(&mut a);
    assert!(
        a.nodes[1].output.contains("녹화에"),
        "{}",
        a.nodes[1].output
    );
}

/// A table note with these first cells, one row each and no header.
fn plain_table(a: &mut App, first: &[&str]) -> usize {
    let id = a.add_table_note(Some([160.0, 140.0]), 2, first.len());
    let t = table(a, id);
    t.header = false;
    for (r, name) in first.iter().enumerate() {
        t.rows[r] = vec![name.to_string(), r.to_string()].into();
    }
    a.note_cell = None;
    a.note_cell_focus = false;
    id
}

fn table(a: &mut App, id: usize) -> &mut crate::node::NoteTable {
    let n = a.notes.iter_mut().find(|n| n.id == id).unwrap();
    n.table.as_mut().unwrap()
}

/// u4: with everything picked on a table that has no header, the filter hides the first row
/// picked. "Delete rows" takes out the ones in sight, and only those.
#[test]
fn rows_picked_over_a_filter_are_deleted() {
    let ctx = egui::Context::default();
    let mut a = app();
    let id = plain_table(&mut a, &["배", "사과", "배", "사과", "감"]);
    a.table_filter(id, 0, "사과".into());
    a.table_sel = Some(crate::state::TableSel {
        id,
        a: [0, 0],
        b: [4, 1],
    });
    let pick = crate::tableview::TablePick::Op(crate::state::TableOp::DelRow);
    a.apply_table_pick(&ctx, id, pick, Some([1, 0]));
    let left: Vec<String> = table(&mut a, id).rows.iter().map(|r| r.join(" ")).collect();
    assert_eq!(left, ["배 0", "배 2", "감 4"]);
}

/// u1: a cell that was to take the keyboard and is not drawn (a filter hides it, or its table
/// is out of the picture) gives the letters back to the shortcuts; one in sight gets it.
#[test]
fn a_cell_out_of_sight_does_not_hold_the_letters() {
    for case in ["hidden", "gone", "in sight"] {
        let ctx = egui::Context::default();
        let (mut a, mut f) = headless_app(&ctx);
        run_frame(&mut a, &mut f, &ctx, vec![]);
        a.add_node("a".into(), "p".into(), true);
        let id = plain_table(&mut a, &["배", "사과"]);
        match case {
            "hidden" => a.table_filter(id, 0, "사과".into()),
            "gone" => a.notes.iter_mut().find(|n| n.id == id).unwrap().pos = [9000.0, 9000.0],
            _ => {}
        }
        run_frame(&mut a, &mut f, &ctx, vec![]);
        ctx.memory_mut(|m| m.stop_text_input());
        a.selected = std::iter::once(a.nodes[0].id).collect();
        a.table_sel = None;
        a.note_cell = Some((id, 0, 0));
        a.note_cell_focus = true;
        for _ in 0..3 {
            run_frame(&mut a, &mut f, &ctx, vec![]);
        }
        assert!(!a.note_cell_focus, "{case}: still waited for");
        for pressed in [true, false] {
            let key = egui::Event::Key {
                key: egui::Key::E,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            run_frame(&mut a, &mut f, &ctx, vec![key]);
        }
        // "E" switches the picked card off, unless it is typed into the cell.
        assert_eq!(a.nodes[0].enabled, case == "in sight", "{case}");
    }
}

/// C7: a plan's knowledge node searches the base it names, the only one there is, or none
/// with a word to the person; the name is held to what is set up, and reaches the card.
#[test]
fn a_plan_names_the_base_a_knowledge_node_searches() {
    use crate::blueprint::{PlanEnv, parse_plan_with, plan_schema};
    let env = |names: &[&str]| PlanEnv {
        bases: names.iter().map(|s| s.to_string()).collect(),
        ..PlanEnv::default()
    };
    let two = env(&["규정집", "Manual"]);
    assert_eq!(two.base_named(" 규정집 ").as_deref(), Ok("규정집"));
    assert_eq!(two.base_named("manual").as_deref(), Ok("Manual"));
    assert!(two.base_named("").unwrap_err().contains("고르지 않았"));
    assert!(two.base_named("딴 것").unwrap_err().contains("'딴 것'"));
    assert_eq!(
        env(&["규정집"]).base_named("딴 것").as_deref(),
        Ok("규정집")
    );
    assert_eq!(env(&[]).base_named("딴 것").as_deref(), Ok(""));
    let names = |e: &PlanEnv| {
        plan_schema(&[], e)["properties"]["nodes"]["items"]["properties"]["knowledge"].clone()
    };
    assert_eq!(
        names(&two)["enum"],
        serde_json::json!(["", "규정집", "Manual"])
    );
    assert!(
        names(&env(&[])).get("enum").is_none(),
        "an empty list is refused"
    );
    let json = r#"{"title":"t","nodes":[
        {"title":"찾기","prompt":"휴가","mode":"knowledge_answer","knowledge":"manual"},
        {"title":"딴","prompt":"휴가","mode":"knowledge","knowledge":"없는 것"},
        {"title":"글","prompt":"p","mode":"normal","knowledge":"Manual"}]}"#;
    let plan = parse_plan_with(json, &two).unwrap();
    assert_eq!(
        plan.nodes
            .iter()
            .map(|n| n.knowledge.as_str())
            .collect::<Vec<_>>(),
        ["Manual", "", ""]
    );
    // The others say the cards stand alone.
    let told: Vec<&String> = plan
        .warnings
        .iter()
        .filter(|w| w.contains("묶음"))
        .collect();
    assert!(
        told.len() == 1 && told[0].contains("없는 것"),
        "{:?}",
        plan.warnings
    );
    let mut a = app();
    let (ids, _) = a.lay_plan(&plan, false);
    let card = a.nodes.iter().find(|n| n.id == ids[0]).unwrap();
    assert_eq!(
        (card.mode, card.knowledge.as_str()),
        (NodeMode::KnowledgeAnswer, "Manual")
    );
}
