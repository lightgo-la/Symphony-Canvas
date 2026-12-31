//! What the analysis of 12-27 found: each test states the right behaviour.
use super::webvideo1226::Desk;
use super::*;
use crate::blueprint::{BlueprintNode, BlueprintPlan};
use crate::node::{CardView, NodeMode, NoteTable, TableTotal};
use crate::run::{JobError, JobResult};
use crate::runctl::Hold;
use crate::speech::fake::{Fake, Reply};
use crate::store::Provider;
use crate::webvideo;
use crate::webvideo_ui::Act;

const TUBE: &str = "https://youtu.be/aqz-KE-bpKQ";

fn app() -> App {
    headless_app(&egui::Context::default()).0
}

fn dir(tag: &str) -> crate::store::TestDir {
    crate::store::TestDir::new(&format!("sc_b1227_{tag}"))
}

fn used(input: u64) -> crate::llm::Usage {
    crate::llm::Usage {
        input,
        calls: 1,
        ..Default::default()
    }
}

// ── Web video ──

#[test]
fn b01_a_failed_last_call_keeps_what_was_paid_before_it() {
    let paid = crate::videowatch::Paid(Some((used(100), Some(0.5))));
    let out = paid.on(JobResult::Error(JobError::ApiStatus(400, "x".into())));
    assert!(matches!(
        out,
        JobResult::Error(JobError::SpentPriced(_, _, Some(_)))
    ));
}

#[cfg(windows)]
#[test]
fn b02_the_card_of_a_failed_run_says_what_it_paid() {
    let mut cost = Vec::new();
    for good in [true, false] {
        let mut d = Desk::with_ais(&[Provider::Claude, Provider::OpenAi]);
        if !good {
            let base = d.web.base.clone();
            for p in &mut d.app.config.profiles {
                if p.provider == Provider::Claude {
                    p.endpoint = format!("{base}/none");
                }
            }
        }
        let (n, sent) = d.ask(
            (Provider::Claude, "claude-haiku-5-5"),
            "{web}/real.mp4",
            "무엇?",
        );
        let heard = sent.iter().filter(|r| r.path.contains("audio")).count();
        let paid = n.last_cost.unwrap_or(0.0) + d.app.runctl.extra_usd;
        let later: f64 = d.app.runctl.carried.len() as f64;
        eprintln!(
            "B02 good={good} heard={heard} paid={paid} carried={later} {}",
            n.output
        );
        assert!(
            heard > 0,
            "setup: {:?}",
            sent.iter().map(|r| &r.path).collect::<Vec<_>>()
        );
        cost.push(paid);
    }
    assert!(cost[0] > 0.0, "setup");
    assert!(cost[1] > 0.0, "the transcription was paid for: {cost:?}");
}

#[test]
fn b03_a_video_in_a_sub_canvas_is_in_the_estimate() {
    let d = dir("est");
    let file = d.path().join("inner.json");
    let mut n =
        crate::node::PromptNode::new(1, "v".into(), "무엇을 말하나요?".into(), true, [0.0; 2]);
    n.mode = NodeMode::WebVideo;
    n.video.url = TUBE.into();
    n.provider = Some(Provider::Claude);
    let doc = crate::store::StoredDoc {
        nodes: vec![n.clone()],
        next_id: 2,
        ..Default::default()
    };
    std::fs::write(&file, doc.to_json().unwrap()).unwrap();
    let mut desk = Desk::with_ais(&[Provider::Claude, Provider::Gemini]);
    let tell = |app: &App, ids: &[usize]| -> Vec<String> {
        app.estimate_run(ids)
            .nodes
            .iter()
            .map(|n| format!("{n:?}"))
            .collect()
    };
    desk.app.nodes = vec![n];
    let here = tell(&desk.app, &[1]);
    let mut outer =
        crate::node::PromptNode::new(1, "sub".into(), file.display().to_string(), true, [0.0; 2]);
    outer.mode = NodeMode::SubCanvas;
    desk.app.nodes = vec![outer];
    let inside = tell(&desk.app, &[1]);
    let asks = |v: &[String]| v.iter().any(|g| g.contains("gemini"));
    assert!(asks(&here), "setup {here:?}");
    assert!(asks(&inside), "on the canvas {here:?}\ninside {inside:?}");
}

#[test]
fn b04_the_terms_are_not_asked_under_another_video() {
    let mut d = Desk::new();
    d.app.config.video_terms = false;
    let a = d.app.add_video_node("https://vimeo.com/76979871", None);
    let b = d.app.add_video_node(TUBE, None);
    d.told(a);
    d.told(b);
    d.app.video_act(a, Act::Play);
    d.idle();
    let first = d.app.videos.player.is_open() || !crate::player::told::done().is_empty();
    assert!(first, "setup");
    d.app.video_act(b, Act::Play);
    d.idle();
    let told = crate::player::told::done();
    eprintln!("B04 {told:?} open={}", d.app.videos.player.is_open());
    assert!(
        !d.app.videos.player.is_open(),
        "the old video lies over the question"
    );
}

#[test]
fn b05_a_files_t_is_no_time() {
    let at = |u: &str| webvideo::link(u).unwrap().at;
    assert_eq!(at("https://a.test/c.mp4?t=1735200000"), None);
}

#[test]
fn b05b_a_pages_start_is_no_time() {
    let at = |u: &str| webvideo::link(u).unwrap().at;
    assert_eq!(at("https://a.test/list?start=20"), None);
}

#[test]
fn b06_a_video_in_a_vimeo_showcase() {
    use webvideo::Site::Vimeo;
    let site = |u: &str| webvideo::link(u).unwrap().site;
    let want = Vimeo("76979871".into(), None);
    assert_eq!(
        site("https://vimeo.com/showcase/1234567/video/76979871"),
        want
    );
    assert_eq!(site("https://vimeo.com/groups/123/videos/76979871"), want);
}

#[test]
fn b07_another_address_of_the_same_video_keeps_its_transcript() {
    let mut d = Desk::new();
    let id = d.app.add_video_node(TUBE, None);
    d.told(id);
    let n = d.app.nodes.iter_mut().find(|n| n.id == id).unwrap();
    n.video.script = "붙여 넣은 대본".into();
    n.set_view(CardView::Whole);
    d.idle();
    let at = all_widgets(&mut d.app, &mut d.frame, &d.ctx, |n| {
        n.value().is_some_and(|v| v.contains("youtu.be"))
    });
    click_at(
        &mut d.app,
        &mut d.frame,
        &d.ctx,
        *at.first().expect("the link's box"),
    );
    let end = egui::Event::Key {
        key: egui::Key::End,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    run_frame(&mut d.app, &mut d.frame, &d.ctx, vec![end]);
    run_frame(
        &mut d.app,
        &mut d.frame,
        &d.ctx,
        vec![egui::Event::Text("?t=30".into())],
    );
    let n = d.node(id);
    assert!(n.video.url.ends_with("?t=30"), "setup {}", n.video.url);
    assert_eq!(n.video.script, "붙여 넣은 대본");
}

#[test]
fn b08_an_emptied_start_plays_from_the_start() {
    let mut n = crate::node::PromptNode::new(1, "v".into(), String::new(), true, [0.0; 2]);
    n.video.url = format!("{TUBE}?t=90");
    n.video.start = None;
    let Some(webvideo::Show::Page(html)) = webvideo::show(&n.video) else {
        panic!("setup")
    };
    assert!(!html.contains("start=90"), "{html}");
}

// ── The widget, marks ──

#[test]
fn b10_a_companys_answer_made_a_node_is_marked_in_files() {
    let mut a = app();
    a.config.provider = Provider::Claude;
    a.config.live_ai_web = false;
    let answer = serde_json::json!({"id":7,"subject":"s","text":"요약입니다","error":null,
        "sources":[],"model":"claude-opus-5-6","usage":null,"secs":1.0,"asked":"x","fp":1,
        "subject_outside":false});
    a.live_ai
        .answers
        .push(serde_json::from_value(answer).unwrap());
    a.live_answer_to_node(7);
    let from = a.nodes.last().unwrap().id;
    a.add_node("내보내기".into(), "바탕화면/x.docx".into(), true);
    let out = a.nodes.last_mut().unwrap();
    out.mode = NodeMode::SystemWrite;
    out.inputs = vec![from];
    let id = out.id;
    assert!(a.ai_wrote(id), "an AI wrote it");
}

fn asked_widget(d: &mut Desk, ai: Provider, ask: &str) -> u64 {
    d.app.config.widget.provider = Some(ai);
    d.app.run_command(crate::commands::Cmd::Widget, true);
    d.idle();
    d.app.widget.draft = ask.into();
    d.app.run_widget();
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while d.app.widget_asks() {
        assert!(std::time::Instant::now() < end);
        std::thread::sleep(Duration::from_millis(5));
        d.app.poll_widget();
    }
    d.app.widget.talks.last().expect("a talk").id
}

#[test]
fn b11_what_this_pcs_ai_said_in_the_widget_stays_here() {
    let mut d = Desk::with_ais(&[Provider::Claude]);
    d.app.config.provider = Provider::Local;
    d.app.config.endpoint = format!("{}/api/chat", d.web.base);
    d.app.config.model = "gemma4".into();
    let talk = asked_widget(&mut d, Provider::Local, "비밀?");
    d.app.keep_widget_talk(talk);
    let n = d.app.nodes.last().unwrap();
    assert!(!n.output.is_empty(), "setup");
    assert_eq!(n.made_by, Some(Provider::Local));
}

#[test]
fn b12_a_kept_answer_is_seen_on_its_card() {
    let mut d = Desk::with_ais(&[Provider::Claude]);
    let talk = asked_widget(&mut d, Provider::Claude, "무엇?");
    d.app.keep_widget_talk(talk);
    let n = d.app.nodes.last().unwrap();
    assert!(!n.output.is_empty(), "setup");
    assert_eq!(n.view(), CardView::Whole);
}

#[test]
fn b13_the_widget_keeps_to_the_token_budget() {
    let mut d = Desk::with_ais(&[Provider::Claude]);
    d.app.config.budget_usd = 0.0;
    d.app.config.budget_tokens = 1;
    d.app.config.widget.provider = Some(Provider::Claude);
    d.app.run_command(crate::commands::Cmd::Widget, true);
    d.idle();
    d.app.widget.draft = "긴 질문 ".repeat(500);
    d.app.run_widget();
    assert!(!d.app.widget_asks(), "asked past the budget");
}

#[test]
fn b14_words_typed_in_the_widget_after_a_canvas_step_are_a_step() {
    let mut d = Desk::with_ais(&[]);
    d.app.add_node("n".into(), "처음 ".into(), true);
    let id = d.app.nodes[0].id;
    d.app.run_command(crate::commands::Cmd::Widget, true);
    d.app.widget.card = Some((d.app.extras.doc_id.clone(), id));
    d.idle();
    let field = egui::Id::unique(("widget-input", Some(id)));
    d.ctx.memory_mut(|m| m.request_focus(field));
    d.idle();
    let text = |d: &mut Desk, t: &str| {
        run_frame(
            &mut d.app,
            &mut d.frame,
            &d.ctx,
            vec![egui::Event::Text(t.into())],
        );
        d.idle();
    };
    text(&mut d, "가");
    let one = d.app.nodes[0].prompt.clone();
    assert!(one.contains('가'), "setup {one:?}");
    // The card is moved on the canvas; the widget's box keeps its cursor (another window).
    d.app.push_undo();
    d.app.nodes[0].pos = [777.0, 0.0];
    text(&mut d, "나");
    assert!(d.app.nodes[0].prompt.contains('나'), "setup");
    d.app.undo();
    let n = &d.app.nodes[0];
    assert_eq!(
        (n.prompt.as_str(), n.pos[0]),
        (one.as_str(), 777.0),
        "one step back"
    );
}

#[test]
fn c01_its_own_key_closes_the_widget() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    let mut pressed = |key, modifiers, repeat| {
        let press = egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers,
        };
        let mut it = false;
        crate::theme::test_pass(&ctx, frame_input(screen_rect(), vec![press]), |c| {
            it = app.widget_key(c);
        });
        it
    };
    let none = egui::Modifiers::NONE;
    assert!(pressed(egui::Key::F9, none, false));
    assert!(!pressed(egui::Key::F9, none, true), "held down");
    assert!(!pressed(egui::Key::A, none, false));
    assert!(!pressed(egui::Key::F5, none, false));
}

#[test]
fn d06_another_ai_is_not_asked_for_the_last_ones_model() {
    let mut a = app();
    a.config.provider = Provider::Claude;
    a.add_node("n".into(), "p".into(), true);
    let n = &mut a.nodes[0];
    n.model = Some("claude-haiku-5-5".into());
    n.set_provider(Some(Provider::Claude), Provider::Claude);
    assert!(n.model.is_some(), "the same AI, by its name");
    n.set_provider(Some(Provider::Gemini), Provider::Claude);
    assert_eq!((n.provider, n.model.take()), (Some(Provider::Gemini), None));
    n.model = Some("gemini-3.8-flash".into());
    n.set_provider(None, Provider::Claude);
    assert_eq!((n.provider, n.model.take()), (None, None));
}

#[test]
fn d08_a_sandbox_run_says_what_it_cut_of_a_file() {
    let d = dir("cut");
    let long = d.path().join("긴 글.txt");
    std::fs::write(&long, "가".repeat(2_000_000)).unwrap();
    let mut a = app();
    a.config.provider = Provider::Claude;
    a.config.endpoint = "http://127.0.0.1:1/v1/messages".into();
    a.add_node("n".into(), "분석".into(), true);
    a.nodes[0].hosted_skills = vec!["pdf".into()];
    a.nodes[0].attachments = vec![long.display().to_string()];
    a.spawn_generate(1);
    let told = a.pending[&1].progress.as_ref().expect("a run that tells");
    let said = told.recv_timeout(std::time::Duration::from_secs(20));
    assert!(
        said.as_ref().is_ok_and(|s| s.contains("긴 글.txt")),
        "{said:?}"
    );
    until_done(&mut a, 1);
}

#[test]
fn d10_a_saved_plan_goes_at_the_second_press() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let _ = std::fs::remove_file(crate::blueprint::library_path().unwrap());
    app.blueprint_lib = None;
    app.load_sample(0);
    app.blueprint_save_name = "내 계획".into();
    app.save_blueprint_preview();
    app.blueprint_preview = None;
    app.blueprint_open = true;
    for _ in 0..15 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    // The saved ones come last, below the window's edge.
    let window = ctx.memory(|m| m.area_rect(egui::Id::unique("modal-blueprint")));
    let down = egui::Event::MouseWheel {
        source: egui::MouseWheelSource::Unknown,
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -9_000.0),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::NONE,
    };
    let over = egui::Event::PointerMoved(window.unwrap().center());
    run_frame(&mut app, &mut frame, &ctx, vec![over.clone()]);
    run_frame(&mut app, &mut frame, &ctx, vec![over, down]);
    for _ in 0..30 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    click_named(&mut app, &mut frame, &ctx, "삭제");
    assert_eq!(app.blueprint_library().len(), 1, "gone at one press");
    assert!(
        app.plan_armed.is_some(),
        "setup: the button was not reached"
    );
    settle(&mut app, &mut frame, &ctx);
    click_named(&mut app, &mut frame, &ctx, "정말 지우기");
    assert!(app.blueprint_library().is_empty());
}

#[test]
fn d11_a_plan_that_comes_back_changed_is_not_written_in_meanwhile() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.load_sample(0);
    app.blueprint_open = true;
    settle(&mut app, &mut frame, &ctx);
    let title = |app: &App| app.blueprint_preview.as_ref().unwrap().plan.title.clone();
    let was = title(&app);
    let mut write = |app: &mut App| {
        let field = |n: &egui::accesskit::Node| {
            n.role() == egui::accesskit::Role::TextInput && n.value() == Some(was.as_str())
        };
        let at = any_widget(app, &mut frame, &ctx, field).expect("the title's box");
        left_click(app, &mut frame, &ctx, at);
        let typed = vec![egui::Event::Text("쓴 말".into())];
        run_frame(app, &mut frame, &ctx, typed);
        settle(app, &mut frame, &ctx);
        app.blueprint_preview.as_ref().unwrap().plan.title.clone()
    };
    let (_asked, rx) = std::sync::mpsc::channel();
    app.blueprint_job = Some(crate::run::PendingJob {
        rx,
        progress: None,
        started: std::time::Instant::now(),
        timeout: std::time::Duration::from_secs(600),
        kind: crate::run::JobKind::Blueprint,
        cancel: None,
    });
    assert_eq!(write(&mut app), was, "gone with the answer");
    app.blueprint_job = None;
    assert!(
        write(&mut app).contains("쓴 말"),
        "setup: it can be written in"
    );
}

#[test]
fn b15_a_file_node_marks_what_an_ai_wrote() {
    let d = dir("fw");
    let mut a = app();
    a.config.file_dir = d.path().display().to_string();
    a.add_node("글".into(), "p".into(), true);
    a.nodes[0].output = "<h1>제목</h1>".into();
    a.nodes[0].made_by = Some(Provider::Claude);
    a.nodes[0].provider = Some(Provider::Claude);
    a.add_node("파일".into(), "report.html".into(), true);
    a.nodes[1].mode = NodeMode::FileWrite;
    a.nodes[1].inputs = vec![1];
    run_node_to_end(&mut a, 2);
    let made = std::fs::read(d.path().join("report.html"));
    let made = made.unwrap_or_else(|e| panic!("setup {e}: {}", a.nodes[1].output));
    assert!(crate::aimark::tests::says("html", &made));
}

// ── Saving, the end of the app ──

#[test]
fn b20_a_big_save_as_keeps_the_conversation() {
    let d = dir("talk");
    let mut a = app();
    a.add_node("n".into(), "p".into(), true);
    assert!(a.save_document_to(&d.path().join("a.json")));
    a.nodes[0].output = "긴 답 ".repeat(200_000);
    a.open_assist();
    a.assist_follow_doc();
    a.assist.turns.push(crate::assist::Turn {
        id: 1,
        ask: "물음".into(),
        answer: "답".into(),
        ..Default::default()
    });
    a.save_talk();
    a.save_document_aside(&d.path().join("b.json"));
    // A frame while it is being written.
    a.poll_assist();
    a.settle_doc_save();
    a.poll_assist();
    let n = a.assist.turns.len();
    assert!(a.config.doc_path.ends_with("b.json"), "setup {}", a.status);
    assert_eq!(n, 1, "the conversation is gone");
}

#[test]
fn b21_a_version_kept_during_a_big_save_as_keeps_the_history() {
    let d = dir("vers");
    let mut a = app();
    a.add_node("n".into(), "처음".into(), true);
    assert!(a.save_document_to(&d.path().join("a.json")));
    a.nodes[0].output = "긴 답 ".repeat(200_000);
    a.save_version();
    std::thread::sleep(Duration::from_millis(400));
    let old = crate::versions::list(&a.extras.doc_id).len();
    a.save_document_aside(&d.path().join("b.json"));
    a.nodes[0].prompt = "둘째".into();
    a.save_version();
    a.settle_doc_save();
    std::thread::sleep(Duration::from_millis(400));
    let new = crate::versions::list(&a.extras.doc_id).len();
    assert!(old >= 1, "setup");
    assert!(new > old, "{old} before, {new} in the new document");
}

#[test]
fn b22_a_save_that_failed_is_said_before_another_file_opens() {
    let d = dir("fail");
    let mut a = app();
    a.add_node("n".into(), "p".into(), true);
    let other = d.path().join("other.json");
    std::fs::write(&other, a.snapshot().to_json().unwrap()).unwrap();
    a.nodes[0].output = "긴 답 ".repeat(200_000);
    a.mark_dirty();
    // A folder of that name: it cannot be written.
    let bad = d.path().join("bad.json");
    std::fs::create_dir_all(bad.join("x")).unwrap();
    a.save_document_aside(&bad);
    let opened = a.open_from_path(&other);
    assert!(
        !opened || a.status.contains("저장 실패"),
        "opened={opened} {}",
        a.status
    );
}

struct Busy(std::sync::atomic::AtomicUsize);
impl crate::llm::LlmClient for Busy {
    fn name(&self) -> &str {
        "busy"
    }
    fn generate(&self, _: &crate::llm::LlmRequest) -> Result<String, crate::llm::LlmError> {
        unreachable!()
    }
    fn generate_full(
        &self,
        req: &crate::llm::LlmRequest,
    ) -> Result<crate::llm::LlmOutput, crate::llm::LlmError> {
        let n = self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if n >= 1 {
            return Err(crate::llm::LlmError::Throttled(
                429,
                "slow down".into(),
                150,
            ));
        }
        Ok(crate::llm::LlmOutput::text_only(format!(
            "답 {}",
            req.prompt
        )))
    }
}

#[test]
fn b24_sums_read_losses_with_the_currency_first() {
    let sum = |loss: &str| {
        let mut t = NoteTable::new(1, 4);
        for (r, v) in ["금액", "5,000", loss, "3,000"].into_iter().enumerate() {
            t.rows[r][0] = v.into();
        }
        t.total = Some(TableTotal::Sum);
        t.totals().unwrap()[0].clone()
    };
    let all: Vec<_> = [
        "$(1,000)",
        "₩(1,000)",
        "₩\u{2212}1,000",
        "₩△1,000",
        "（1,000）",
        "－1,000",
        "1,000-",
    ]
    .into_iter()
    .map(|l| (l, sum(l)))
    .collect();
    let wrong: Vec<_> = all
        .iter()
        .filter(|(_, s)| s.as_deref().is_some_and(|s| s.contains("8,000")))
        .collect();
    assert!(wrong.is_empty(), "the loss was left out: {wrong:?}");
}

#[cfg(windows)]
#[test]
fn b25_words_in_an_open_edit_window_are_worth_asking_about() {
    let d = dir("edit");
    let _ = d;
    let mut a = app();
    a.add_node("n".into(), "p".into(), true);
    let id = a.nodes[0].id;
    a.nodes[0].output = "답".into();
    assert!(a.save_now(), "setup {}", a.status);
    a.dirty = false;
    a.copy_behind = false;
    a.open_edit(crate::editwin::Target::Output(id));
    a.edit_win.as_mut().expect("setup").text = "고친 답".into();
    a.tend_draft();
    let marked = (a.dirty, a.copy_behind);
    let lock = held(&crate::store::store_path().unwrap());
    let closes = a.save_for_close();
    drop(lock);
    assert!(
        !closes,
        "closed without a word; dirty, behind = {marked:?}; {}",
        a.status
    );
}

// ── Runs ──

#[test]
fn b30_an_untrusted_sub_canvas_does_not_act() {
    let web = Fake::start(|_| Reply::json(200, serde_json::json!({"ok":1})));
    let d = dir("sub");
    let file = d.path().join("inner.json");
    let post = format!("POST {}/x\nContent-Type: text/plain\n\nhi", web.base);
    let mut inner = crate::node::PromptNode::new(1, "send".into(), post, true, [0.0; 2]);
    inner.mode = NodeMode::Http;
    let doc = crate::store::StoredDoc {
        nodes: vec![inner],
        next_id: 2,
        untrusted: true,
        ..Default::default()
    };
    std::fs::write(&file, doc.to_json().unwrap()).unwrap();
    let mut a = app();
    no_network(&mut a);
    a.config.crawl_allow_private = true;
    // Opened by itself it waits for a person.
    assert!(a.open_from_path(&file));
    assert!(a.untrusted, "setup");
    assert_eq!(a.hold_reason(1), Some(Hold::Untrusted), "setup");
    let mut a = app();
    no_network(&mut a);
    a.config.crawl_allow_private = true;
    a.add_node("sub".into(), file.display().to_string(), true);
    a.nodes[0].mode = NodeMode::SubCanvas;
    a.spawn_generate(1);
    drain_pending(&mut a);
    let sent = web.requests().iter().filter(|r| r.method == "POST").count();
    assert_eq!(sent, 0, "sent without asking: {}", a.nodes[0].output);
}

#[test]
fn b31_a_finished_analysis_is_kept() {
    let mut a = app();
    a.config.provider = Provider::Mock;
    a.config.live_ai_web = false;
    a.dirty = false;
    a.copy_behind = false;
    a.start_live_ai(crate::liveai::Kind::Summary, "s".into(), "결과 글".into());
    live_ai_to_end(&mut a);
    assert_eq!(a.live_ai.answers.len(), 1, "setup");
    assert!(
        a.dirty || a.copy_behind || a.doc_dirty,
        "nothing will save it"
    );
}

#[test]
fn b32_a_fenced_list_is_its_items() {
    let text = "```json\n[\n  \"사과\",\n  \"배\"\n]\n```";
    assert_eq!(crate::exec::split_items(text), ["사과", "배"]);
}

#[test]
fn b33_a_retry_waits_for_the_budget() {
    let mut a = app();
    no_network(&mut a);
    a.config.budget_usd = 1.0;
    a.config.mode = crate::store::RunMode::Parallel;
    for name in ["A", "B"] {
        a.add_node(name.into(), "p".into(), true);
    }
    for n in &mut a.nodes {
        n.provider = Some(Provider::Claude);
    }
    a.batch = crate::state::BatchState::Running {
        queue: vec![1, 2],
        done: vec![2],
        failed: vec![],
        scope: crate::state::BatchScope::All,
    };
    a.nodes[1].last_cost = Some(5.0);
    a.nodes[1].output = "끝".into();
    assert!(a.budget_spent().is_some(), "setup");
    a.runctl.retry.insert(
        1,
        crate::runctl::RetryWait {
            due: std::time::Instant::now(),
        },
    );
    a.fire_due_retries();
    assert!(!a.pending.contains_key(&1), "asked again past the budget");
}

#[test]
fn b35_a_question_about_an_outside_answer_is_outside_too() {
    let mut a = app();
    a.config.provider = Provider::Mock;
    a.config.live_ai_web = true;
    a.start_live_ai(crate::liveai::Kind::Summary, "s".into(), "결과 글".into());
    live_ai_to_end(&mut a);
    let first = a.live_ai.answers[0].clone();
    assert!(first.outside(), "setup");
    a.config.live_ai_web = false;
    a.ask_live_ai(crate::liveai::Ask {
        kind: crate::liveai::Kind::FollowUp,
        subject: "s".into(),
        text: first.asked.clone(),
        follow: Some(crate::liveai::Follow {
            earlier: first.text.clone(),
            question: "더?".into(),
            ..Default::default()
        }),
        ..Default::default()
    });
    live_ai_to_end(&mut a);
    let next = &a.live_ai.answers[0];
    assert!(next.follow.is_some(), "setup");
    assert!(next.outside());
}

#[test]
fn b36_a_picture_written_over_is_a_new_input() {
    let d = dir("pic");
    let file = d.path().join("a.png");
    image::RgbImage::from_pixel(4, 4, image::Rgb([1, 2, 3]))
        .save(&file)
        .unwrap();
    let mut a = app();
    a.add_node("그림".into(), "p".into(), true);
    a.add_node("보기".into(), "무엇?".into(), true);
    a.nodes[0].image_path = Some(file.display().to_string());
    a.nodes[1].inputs = vec![1];
    a.nodes[1].see_images = true;
    let before = a.node_fingerprint(2);
    image::RgbImage::from_pixel(64, 64, image::Rgb([200, 2, 3]))
        .save(&file)
        .unwrap();
    assert!(before.is_some(), "setup");
    assert_ne!(before, a.node_fingerprint(2));
}

#[test]
fn b37_python_with_a_docstring_first() {
    let code = "\"\"\"설명\"\"\"\nfrom __future__ import annotations\nprint(1)";
    let out = crate::run::with_py_prelude(code);
    let at = |s: &str| out.find(s).unwrap();
    assert!(at("from __future__") < at(crate::run::PY_PRELUDE), "{out}");
}

#[test]
fn b38_a_blank_line_with_a_space_ends_the_headers_everywhere() {
    let docs = [crate::exec::InputDoc {
        title: "t".into(),
        text: "그는 \"예\"라고".into(),
    }];
    let spec = "POST https://a.test/x\nContent-Type: application/json\n \n{\"t\":\"{{input}}\"}";
    let made = crate::exec::render_http_vars(spec, &docs, &[]).unwrap();
    let req = crate::exec::parse_http(&made).unwrap();
    let body = req.body;
    assert!(
        serde_json::from_str::<serde_json::Value>(&body).is_ok(),
        "{body}"
    );
}

#[test]
fn b39_a_comparison_asks_each_ai_itself() {
    let mut a = app();
    no_network(&mut a);
    a.config.provider = Provider::Mock;
    a.add_node("n".into(), "p".into(), true);
    a.nodes[0].fallbacks = vec![crate::node::Fallback {
        provider: Provider::Gemini,
        model: None,
    }];
    let had = a.nodes.len();
    a.compare_providers(1);
    let made: Vec<_> = a.nodes[had..]
        .iter()
        .filter(|n| n.mode == NodeMode::Normal)
        .collect();
    assert!(!made.is_empty(), "setup {}", a.status);
    assert!(made.iter().all(|n| n.fallbacks.is_empty()));
}

// ── Files, plans ──

fn zipped(files: &[(&str, &str)]) -> Vec<u8> {
    use std::io::Write as _;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, text) in files {
        z.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(text.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

#[test]
fn b40_two_tables_on_a_sheet_are_two() {
    let row = |r: u32, a: &str, b: &str| {
        format!(
            r#"<row r="{r}"><c r="A{r}" t="inlineStr"><is><t>{a}</t></is></c><c r="B{r}" t="inlineStr"><is><t>{b}</t></is></c></row>"#
        )
    };
    let rows = [
        row(1, "품목", "값"),
        row(2, "사과", "1"),
        row(3, "배", "2"),
        row(5, "지점", "매출"),
        row(6, "서울", "100"),
        row(7, "부산", "200"),
    ]
    .concat();
    let sheet = format!(r#"<worksheet xmlns="x"><sheetData>{rows}</sheetData></worksheet>"#);
    let book = zipped(&[
        (
            "xl/workbook.xml",
            r#"<workbook xmlns="x"><sheets><sheet name="S" sheetId="1"/></sheets></workbook>"#,
        ),
        ("xl/worksheets/sheet1.xml", &sheet),
    ]);
    let d = dir("two");
    let (x, c) = (d.path().join("a.xlsx"), d.path().join("a.csv"));
    std::fs::write(&x, book).unwrap();
    std::fs::write(
        &c,
        "품목,값\n사과,1\n배,2\n,\n지점,매출\n서울,100\n부산,200\n",
    )
    .unwrap();
    let of = |p: &std::path::Path| {
        let read = crate::tables::read_table_file(p).unwrap();
        let (rows, n) = (read.rows, read.tables);
        (rows.len(), n)
    };
    assert_eq!(of(&c), (3, 2), "setup: the same as CSV");
    assert_eq!(of(&x), (3, 2));
}

#[test]
fn b41_a_plan_from_a_file_waits_for_trust() {
    let d = dir("plan");
    let f = d.path().join("plan.json");
    std::fs::write(
        &f,
        r#"{"title":"t","nodes":[{"title":"p","mode":"python","prompt":"print(1)","inputs":[]}]}"#,
    )
    .unwrap();
    let mut a = app();
    a.load_blueprint_file(&f);
    assert!(
        a.blueprint_preview.is_some(),
        "setup {}",
        a.blueprint_status
    );
    a.blueprint_run_after = false;
    assert_eq!(a.add_blueprint_preview(), 1, "setup");
    let n = a.nodes.last().unwrap();
    assert_eq!(n.mode, NodeMode::Python, "setup");
    assert_eq!(a.hold_reason(n.id), Some(Hold::Untrusted));
}

fn step(inputs: Vec<usize>, existing: Vec<usize>, feeds: Vec<usize>) -> BlueprintNode {
    BlueprintNode {
        title: "t".into(),
        prompt: "p".into(),
        inputs,
        existing_inputs: existing,
        feeds,
        ..Default::default()
    }
}

#[test]
fn b42_a_left_out_step_passes_its_canvas_links_on() {
    let plan = BlueprintPlan {
        nodes: vec![
            step(vec![], vec![5], vec![]),
            step(vec![0], vec![], vec![9]),
        ],
        ..Default::default()
    };
    let first = crate::blueprint::keep_only(&plan, &[false, true]);
    let last = crate::blueprint::keep_only(&plan, &[true, false]);
    assert_eq!(
        first.nodes[0].existing_inputs,
        [5],
        "it reads what the left-out one read"
    );
    assert_eq!(last.nodes[0].feeds, [9]);
}

#[test]
fn b43_a_library_that_cannot_be_read_is_put_aside() {
    let path = crate::blueprint::library_path().unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"[{\"name\":\"\xff\xfe\"}]").unwrap();
    let lib = crate::blueprint::load_library();
    assert!(lib.is_empty());
    crate::blueprint::save_library(&lib).unwrap();
    let kept = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .flatten()
        .any(|e| {
            let stem = path.file_stem().unwrap().to_string_lossy().to_string();
            let name = e.file_name().to_string_lossy().to_string();
            name.starts_with(&stem) && name.contains("unreadable")
        });
    let _ = std::fs::remove_file(&path);
    assert!(kept, "what was in it is gone");
}

#[test]
fn b44_a_plans_rounds_are_what_the_box_allows() {
    let mut judge = step(vec![], vec![], vec![]);
    judge.mode = NodeMode::Judge;
    judge.pass_score = Some(8.0);
    judge.retries = Some(10);
    let mut a = app();
    a.apply_blueprint(BlueprintPlan {
        nodes: vec![
            step(vec![], vec![], vec![]),
            BlueprintNode {
                inputs: vec![0],
                ..judge
            },
        ],
        ..Default::default()
    });
    let r = a.nodes.last().unwrap().retries;
    assert!(r <= 5, "{r} rounds, and 5 once its box is seen");
}

#[test]
fn b23_a_long_wait_does_not_fail_the_items_left() {
    // Not waited out here: whether it gives up at once is what is asked.
    let client = Busy(Default::default());
    let items: Vec<String> = (0..3).map(|i| i.to_string()).collect();
    let reqs: Vec<_> = items
        .iter()
        .map(|i| crate::llm::LlmRequest::new(i.clone(), vec![], "m".into()))
        .collect();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let later = std::sync::Arc::clone(&stop);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        later.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let began = std::time::Instant::now();
    let _ = crate::run::run_map(
        &client,
        &items,
        &reqs,
        1,
        &stop,
        crate::i18n::Lang::Ko,
        |_, _| {},
    );
    assert!(
        began.elapsed() > Duration::from_secs(2),
        "every item left failed at once, after {} calls",
        client.0.load(std::sync::atomic::Ordering::Relaxed)
    );
}

/// The save file held open by somebody else.
#[cfg(windows)]
fn held(path: &std::path::Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt as _;
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path)
        .unwrap()
}

#[cfg(windows)]
fn ask_to_close(ctx: &egui::Context, app: &mut App) -> bool {
    let mut input = egui::RawInput::default();
    let root = input.viewports.entry(egui::ViewportId::ROOT).or_default();
    root.events.push(egui::ViewportEvent::Close);
    let out = ctx.run_logic(&input, |ctx| app.guard_close(ctx));
    out.viewport_commands
        .get(&egui::ViewportId::ROOT)
        .is_some_and(|c| c.contains(&egui::ViewportCommand::CancelClose))
}

#[cfg(windows)]
#[test]
fn b26_a_restart_called_off_is_not_done_later() {
    let ctx = egui::Context::default();
    let (mut a, mut frame) = headless_app(&ctx);
    a.add_node("n".into(), "p".into(), true);
    assert!(a.save_now());
    a.nodes[0].prompt = "고친 말".into();
    a.mark_dirty();
    a.update_restart = true;
    let lock = held(&crate::store::store_path().unwrap());
    let off = ask_to_close(&ctx, &mut a);
    drop(lock);
    assert!(off, "setup");
    assert!(
        !a.update_restart,
        "it starts again by itself at the next close"
    );
    // The question is answered with going on: it is that close, and starts again after it.
    settle(&mut a, &mut frame, &ctx);
    click_named(&mut a, &mut frame, &ctx, "다시 시도");
    assert!(a.update_restart && !a.restart_held);
}

#[cfg(windows)]
#[test]
fn b27_saved_to_a_file_is_saved_though_the_apps_copy_is_not() {
    let d = dir("closed");
    let mut a = app();
    a.add_node("n".into(), "p".into(), true);
    assert!(a.save_now());
    a.nodes[0].prompt = "고친 말".into();
    a.mark_dirty();
    let lock = held(&crate::store::store_path().unwrap());
    assert!(a.save_document_to(&d.path().join("a.json")), "setup");
    a.last_save = std::time::Instant::now() - Duration::from_secs(120);
    a.autosave(false);
    let unsaved = a.has_unsaved_work();
    a.autosaver.wait();
    drop(lock);
    assert!(!unsaved, "all of it is in the file");
}

#[test]
fn b28_the_last_change_marks_the_document() {
    let d = dir("mark");
    let mut a = app();
    a.add_node("n".into(), "p".into(), true);
    assert!(a.save_document_to(&d.path().join("a.json")));
    assert!(!a.doc_dirty, "setup");
    a.nodes[0].prompt = "마지막 프레임에 친 말".into();
    a.mark_dirty();
    assert!(a.save_for_close());
    let saved = crate::store::load_from(&crate::store::store_path().unwrap()).unwrap();
    assert_eq!(saved.nodes[0].prompt, "마지막 프레임에 친 말", "setup");
    assert!(
        saved.config.doc_dirty,
        "the file on the disk is older, and nothing says so"
    );
}

/// An address nobody answers at, as with a company's proxy at home. (One of those kept for
/// documents.) Windows gives up on it after 21 s and macOS after more than a minute: here the
/// client does, which reads the same.
#[test]
fn b29_a_connection_that_timed_out_is_no_lost_answer() {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(60))
        .connect_timeout(Duration::from_secs(2))
        .no_proxy()
        .build()
        .unwrap();
    let e = client.get("http://192.0.2.1:81/").send().unwrap_err();
    eprintln!(
        "B29 connect={} timeout={} {e:?}",
        e.is_connect(),
        e.is_timeout()
    );
    assert!(e.is_connect(), "setup {e:?}");
    let told = crate::llm::send_error(e);
    assert!(
        !matches!(told, crate::llm::LlmError::Timeout),
        "nothing was sent: {told:?}"
    );
}

#[test]
fn b50_an_agent_waiting_for_its_tools_keeps_the_feedback() {
    let mut a = app();
    no_network(&mut a);
    a.config.provider = Provider::Claude;
    a.session_key = "K".into();
    a.add_node("n".into(), "p".into(), true);
    a.nodes[0].mode = NodeMode::Agent;
    a.nodes[0].feedback = Some("더 짧게".into());
    let (_tx, rx) = std::sync::mpsc::channel();
    a.mcp_connecting.insert("x".into(), rx);
    a.spawn_generate(1);
    assert!(a.runctl.retry.contains_key(&1), "setup {}", a.status);
    assert_eq!(a.nodes[0].feedback.as_deref(), Some("더 짧게"));
}

#[test]
fn b51_a_card_started_early_does_not_stand_for_its_turn() {
    let mut a = app();
    a.config.mode = crate::store::RunMode::Chain;
    a.add_node("A".into(), "새 답".into(), true);
    a.add_node("B".into(), "[{{1}}]".into(), true);
    a.nodes[0].output = "옛 답".into();
    for n in &mut a.nodes {
        n.mode = NodeMode::Template;
    }
    a.nodes[1].inputs = vec![1];
    a.run_batch();
    let early = a.batch.is_active() && a.pending.contains_key(&1);
    a.run_card(2);
    batch_to_end(&mut a);
    drain_pending(&mut a);
    eprintln!("B51 early={early} {:?}", a.nodes[1].output);
    assert!(early, "setup");
    assert_eq!(a.nodes[1].output, "[새 답]");
}

#[test]
fn b52_gemini_still_watches_when_the_site_was_only_slow() {
    let mut d = Desk::new();
    let id = d.app.add_video_node("https://youtu.be/fail0000000", None);
    d.told(id);
    let n = d.app.nodes.iter_mut().find(|n| n.id == id).unwrap();
    n.prompt = "무엇?".into();
    n.video.script = "붙여 넣은 대본".into();
    run_node_to_end(&mut d.app, id);
    let sent = d.web.requests();
    let asked = sent
        .iter()
        .rfind(|r| r.path.contains("enerateContent"))
        .expect("setup");
    let watched = asked.json().to_string().contains("fail0000000\"")
        || asked.json().to_string().contains("fileUri")
        || asked.json().to_string().contains("file_uri");
    let out = d.node(id).output.clone();
    assert!(
        watched || out.starts_with('※'),
        "read from the transcript alone, unsaid: {out}"
    );
}

#[test]
fn b53_a_question_that_was_not_sent_stays() {
    let ctx = egui::Context::default();
    let (mut a, mut frame) = headless_app(&ctx);
    a.config.provider = Provider::Mock;
    a.config.live_ai_web = false;
    a.start_live_ai(crate::liveai::Kind::Summary, "s".into(), "결과 글".into());
    live_ai_to_end(&mut a);
    let id = a.live_ai.answers[0].id;
    // A model with no known price, under a budget: pressed once more it would go.
    no_network(&mut a);
    a.config.provider = Provider::Claude;
    a.session_key = "K".into();
    a.config.model = "claude-unheard-of".into();
    a.config.budget_usd = 1.0;
    a.live_ai.open_window();
    settle(&mut a, &mut frame, &ctx);
    a.live_ai.follow_open = Some(id);
    a.live_ai.follow_text = "왜 그런가요?".into();
    click_named(&mut a, &mut frame, &ctx, "보내기");
    settle(&mut a, &mut frame, &ctx);
    assert!(a.live_ai.job.is_none(), "setup");
    assert!(a.status.contains("한 번 더"), "setup {}", a.status);
    assert_eq!(
        a.live_ai.follow_text, "왜 그런가요?",
        "the question is gone"
    );
}
