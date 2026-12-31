//! 12-31, the points a run of 5,000 paid cards left: a cost guessed three times too high, a
//! number that came with its working, an analysis of the first third of the results, and a
//! start that did not say how long four at a time would take.
use super::*;
use crate::llm::Usage;
use crate::store::Provider;

fn app() -> App {
    let mut app = headless_app(&egui::Context::default()).0;
    no_network(&mut app);
    app.switch_provider(Provider::Claude);
    app
}

/// `n` cards that ask Haiku the same of another number.
fn asking(app: &mut App, n: usize, prompt: impl Fn(usize) -> String) {
    many_nodes(app, n, false);
    for (i, node) in app.nodes.iter_mut().enumerate() {
        node.prompt = prompt(i);
        node.output.clear();
        node.provider = Some(Provider::Claude);
        node.model = Some("claude-haiku-5-5".into());
        node.web_use = crate::node::WebUse::Off;
    }
}

fn answer(app: &mut App, id: usize, text: &str, usage: Usage) {
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(JobResult::Llm {
        text: text.into(),
        usage: Some(usage),
        model: "claude-haiku-5-5".into(),
    })
    .unwrap();
    app.pending.insert(
        id,
        PendingJob {
            rx,
            progress: None,
            started: std::time::Instant::now(),
            timeout: Duration::from_secs(60),
            kind: JobKind::Generate,
            cancel: None,
        },
    );
    app.poll_jobs();
}

fn used(output: u64) -> Usage {
    Usage {
        input: 40,
        output,
        calls: 1,
        ..Usage::default()
    }
}

/// A short answer asked for is guessed short; a card that asks what others asked is guessed
/// by what they took; the rest stay at the fixed guess, and each says so.
#[test]
fn the_cost_is_guessed_from_the_prompt_and_from_like_cards() {
    let mut app = app();
    asking(&mut app, 6, |i| match i {
        0 | 1 => format!("{i} × 7을 계산해 답 숫자만 쓰세요."),
        2..=4 => format!("상품 {i}의 소개글을 쓰세요"),
        _ => "보고서를 쓰세요".into(),
    });
    let est = app.estimate_run(&[1, 2, 3, 4, 5, 6]);
    let out: Vec<u64> = est.nodes.iter().map(|n| n.output).collect();
    assert_eq!(out, [50, 50, 500, 500, 500, 500]);
    let line = est.line(app.config.lang);
    assert!(line.contains("출력 2개는 짧은 답을 부탁해"), "{line}");
    assert!(line.contains("출력 4개는 지난 기록이 없어"), "{line}");
    // One of the three has answered: the other two take about as much.
    app.nodes[2].output = "소개글".into();
    app.nodes[2].last_usage = Some(used(130));
    let est = app.estimate_run(&[4, 5, 6]);
    let out: Vec<u64> = est.nodes.iter().map(|n| n.output).collect();
    assert_eq!(out, [130, 130, 500]);
    // A failed one tells nothing, nor does another model's.
    app.nodes[2].output = "[오류] 끊김".into();
    assert_eq!(app.estimate_run(&[4]).nodes[0].output, 500);
    app.nodes[2].output = "소개글".into();
    app.nodes[3].model = Some("claude-sonnet-5-5".into());
    assert_eq!(app.estimate_run(&[4]).nodes[0].output, 500);
    // Told to think first, it is billed for its thoughts, whatever it answers with.
    app.nodes[0].effort = Some(crate::node::Effort::High);
    assert_eq!(app.estimate_run(&[1]).nodes[0].output, 500);
}

/// The number asked for goes on alone; what the AI wrote is kept, and comes back for good at
/// a press.
#[test]
fn a_number_asked_for_alone_goes_on_alone() {
    let mut app = app();
    asking(&mut app, 2, |i| {
        format!("{i} × 7 + 3을 계산해 답 숫자만 쓰세요.")
    });
    let said = "270 × 7 = 1890\n1890 + 3 = 1893\n\n**1893**";
    answer(&mut app, 1, said, used(54));
    assert_eq!(app.nodes[0].output, "1893");
    assert_eq!(app.nodes[0].said.as_deref(), Some(said));
    assert!(crate::checked::notice(app.config.lang, &app.nodes[0]).is_none());
    // Kept with the canvas, and not part of what a version is told apart by.
    let kept: crate::node::PromptNode =
        serde_json::from_str(&serde_json::to_string(&app.nodes[0]).unwrap()).unwrap();
    assert_eq!(kept.said.as_deref(), Some(said));
    app.put_back_whole(1);
    assert_eq!(app.nodes[0].output, said);
    assert!(app.nodes[0].said.is_none() && app.nodes[0].whole_answer);
    app.undo();
    assert_eq!(app.nodes[0].output, "1893");
    app.put_back_whole(1);
    answer(&mut app, 1, said, used(54));
    assert_eq!(app.nodes[0].output, said, "left as it is from then on");
    // Where the answer is not clear it stays, and the card says so.
    answer(&mut app, 2, "강남 120\n부산 95", used(20));
    assert_eq!(app.nodes[1].output, "강남 120\n부산 95");
    let notice = crate::checked::notice(app.config.lang, &app.nodes[1]);
    assert!(notice.is_some_and(|n| n.contains("숫자만")));
    // The next answer forgets what the one before was taken from.
    app.nodes[0].whole_answer = false;
    answer(&mut app, 1, said, used(54));
    answer(&mut app, 1, "1893", used(3));
    assert!(app.nodes[0].said.is_none());
}

/// A press on the card brings all the AI wrote back.
#[test]
fn the_card_shows_what_was_left_out_and_gives_it_back() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.add_node("셈".into(), "답 숫자만 쓰세요".into(), true);
    app.nodes[0].output = "7".into();
    app.nodes[0].said = Some("3 + 4 = 7\n\n7".into());
    // Clear of the menu, which lies over the canvas's left side.
    app.nodes[0].pos = [420.0, 100.0];
    settle(&mut app, &mut frame, &ctx);
    let of = all_widgets(&mut app, &mut frame, &ctx, |n| {
        n.label() == Some("AI가 쓴 그대로")
    });
    assert_eq!(of.len(), 1);
    click_named(&mut app, &mut frame, &ctx, "AI가 쓴 그대로");
    assert_eq!(app.nodes[0].output, "3 + 4 = 7\n\n7");
    let gone = any_widget(&mut app, &mut frame, &ctx, |n| {
        n.label() == Some("AI가 쓴 그대로")
    });
    assert!(gone.is_none());
}

/// A big paid run says how long it takes as the settings are, and starts with more at once,
/// or as a discount batch, at one press.
#[test]
fn a_big_run_offers_more_at_once_and_half_the_price() {
    let mut app = app();
    no_network(&mut app);
    asking(&mut app, 1_000, |i| format!("상품 {i}의 소개글을 쓰세요"));
    app.config.max_concurrent = 8;
    app.config.provider_concurrent = 4;
    app.run_batch();
    let held = app.runctl.blocked.clone().expect("asked");
    let pace = held.pace.expect("how long");
    assert_eq!(pace.at_once, 4);
    let faster = pace.faster.expect("32 at once is faster");
    assert!((pace.secs / faster - 8.0).abs() < 0.01, "{pace:?}");
    let why = held.why.unwrap();
    assert!(why.contains("한 번에 4개씩 약"), "{why}");
    assert!(held.cheaper);
    // Half the price: the same cards, as a discount run.
    app.run_cheaper();
    assert!(
        app.batch.is_active() && app.runctl.discount,
        "{}",
        app.status
    );
    app.cancel_all();
    app.batch = crate::state::BatchState::Idle;
    app.pending.clear();
    app.runctl.discount = false;
    app.run_batch();
    assert!(app.runctl.blocked.is_some());
    app.run_faster();
    let cfg = &app.config;
    assert_eq!((cfg.max_concurrent, cfg.provider_concurrent), (32, 32));
    assert!(app.batch.is_active() && !app.runctl.discount);
    app.cancel_all();
    app.batch = crate::state::BatchState::Idle;
    app.pending.clear();
    // At the most already: nothing faster to offer. A canvas with a gate cannot wait a day.
    app.nodes[0].mode = NodeMode::Approve;
    app.run_batch();
    let held = app.runctl.blocked.clone().expect("asked");
    assert!(held.pace.is_some_and(|p| p.faster.is_none()) && !held.cheaper);
}

/// The buttons are there on the run page, and one starts it.
#[test]
fn the_held_run_has_its_buttons() {
    let ctx = egui::Context::default();
    let (mut a, mut frame) = headless_app(&ctx);
    no_network(&mut a);
    asking(&mut a, 300, |i| format!("상품 {i}의 소개글을 쓰세요"));
    a.config.max_concurrent = 4;
    a.config.provider_concurrent = 4;
    a.run_batch();
    let secs = a
        .runctl
        .blocked
        .as_ref()
        .unwrap()
        .pace
        .unwrap()
        .faster
        .unwrap();
    let time = crate::speech::duration_text(a.config.lang, secs);
    let more = format!("한 번에 32개로 올리고 실행 (약 {time})");
    settle(&mut a, &mut frame, &ctx);
    let half = any_widget(&mut a, &mut frame, &ctx, |n| {
        n.label() == Some("할인 실행 (절반 요금, 최대 하루)")
    });
    assert!(half.is_some());
    click_named(&mut a, &mut frame, &ctx, &more);
    assert!(a.runctl.blocked.is_none());
    assert_eq!(a.config.provider_concurrent, 32);
    a.cancel_all();
}

/// While it runs: what it will have cost at its end, by what the cards that ask the same took.
#[test]
fn a_run_going_on_says_what_it_will_cost() {
    let mut app = app();
    asking(&mut app, 40, |i| match i % 2 {
        0 => format!("상품 {i}의 소개글을 쓰세요"),
        _ => format!("주문 {i}의 안내 한 줄"),
    });
    let ids: Vec<usize> = (1..=40).collect();
    let set = |app: &mut App, done: usize| {
        for (i, n) in app.nodes[..done].iter_mut().enumerate() {
            n.output = "답".into();
            n.last_usage = Some(used(100));
            n.last_cost = Some(if i % 2 == 0 { 0.03 } else { 0.01 });
        }
        app.batch = crate::state::BatchState::Running {
            scope: crate::state::BatchScope::All,
            queue: ids.clone(),
            done: ids[..done].to_vec(),
            failed: Vec::new(),
        };
    };
    set(&mut app, 8);
    assert_eq!(app.cost_at_end(), None, "too few to tell");
    // Ten dear ones and nothing of the others would be a guess of twice the cost.
    set(&mut app, 12);
    let whole = app.cost_at_end().unwrap();
    assert!(
        (whole - (20.0 * 0.03 + 20.0 * 0.01)).abs() < 1e-9,
        "{whole}"
    );
    app.runctl.outlook = crate::runctl::Outlook {
        begun: std::time::Instant::now().checked_sub(Duration::from_secs(60)),
        ..Default::default()
    };
    let words = app.run_outlook().unwrap();
    assert!(words.contains("$0.80") && words.contains("남음"), "{words}");
    // A model without a known price says how long, and no amount.
    app.nodes[3].last_cost = None;
    assert_eq!(app.cost_at_end(), None);
    app.batch = crate::state::BatchState::Idle;
}

/// Too many results for one request: the answer offers to read all of them, and does, part by
/// part. "Make again" after they changed reads all of them again.
#[test]
fn an_analysis_reads_all_the_results_when_asked() {
    let ctx = egui::Context::default();
    let (mut a, _frame) = headless_app(&ctx);
    a.config.provider = Provider::Mock;
    a.config.live_ai_web = false;
    a.config.live_ai_auto = false;
    many_nodes(&mut a, 700, false);
    for (i, n) in a.nodes.iter_mut().enumerate() {
        n.output = format!("결과 {i}: {}", "가나다라 ".repeat(40));
    }
    a.nodes[600].output = "[오류] 끊김".into();
    a.start_live_ai_all(crate::liveai::Kind::Summary);
    live_ai_to_end(&mut a);
    let first = a.live_ai.answers[0].clone();
    assert!(first.basis.as_ref().unwrap().cut.unwrap().used < 700);
    assert!(a.ask_live_ai_whole(first), "{}", a.status);
    live_ai_to_end(&mut a);
    let all = a.live_ai.answers[0].clone();
    assert!(all.error.is_none(), "{:?}", all.error);
    let cut = all.basis.as_ref().unwrap().cut.unwrap();
    assert!(cut.read_all() && cut.parts >= 3, "{cut:?}");
    assert_eq!((cut.used, cut.total), (700, 700));
    let said = format!("결과 700개를 {}묶음으로 나눠 모두 읽었습니다", cut.parts);
    assert_eq!(all.text.matches(&said).count(), 1, "{}", all.text);
    assert!(!all.text.contains("앞부분만"), "{}", all.text);
    assert!(
        all.asked.starts_with("## Notes on part 1 of"),
        "{}",
        all.asked
    );
    assert!(all.asked.chars().count() <= 60_000);
    // One question a part, and the answer.
    assert!(all.usage.is_none_or(|u| u.calls > cut.parts as u64));
    a.nodes[5].output = "다른 결과".into();
    assert!(a.ask_live_ai_again(all));
    live_ai_to_end(&mut a);
    let again = a.live_ai.answers[0].basis.as_ref().unwrap().cut.unwrap();
    assert!(again.read_all() && again.parts >= 3, "{again:?}");
}

/// The second AI is the one chosen: when it cannot be asked, nothing goes to another company
/// in its place.
#[test]
fn the_second_ai_is_the_one_chosen() {
    let mut a = app();
    no_network(&mut a);
    a.config.live_ai_web = false;
    a.add_node("n".into(), "p".into(), true);
    a.nodes[0].output = "결과".into();
    let gemini = |p: &&mut crate::store::ProviderProfile| p.provider == Provider::Gemini;
    a.config
        .profiles
        .iter_mut()
        .find(gemini)
        .unwrap()
        .saved_key
        .clear();
    a.config.live_ai_second = Some(Provider::Gemini);
    a.start_live_ai_all(crate::liveai::Kind::CrossCheck);
    assert!(a.live_ai.job.is_none(), "{}", a.status);
    assert!(
        a.status.contains("고른 두 번째 AI(Google Gemini)"),
        "{}",
        a.status
    );
}

/// The pictures of the cards an analysis is of, and none when they are not to be looked at.
#[test]
fn an_analysis_is_given_the_pictures_of_its_cards() {
    let dir = std::env::temp_dir().join(format!("symphony-pics-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.png");
    image::RgbImage::from_pixel(4, 4, image::Rgb([200, 30, 30]))
        .save(&file)
        .unwrap();
    let mut a = app();
    for title in ["그림", "글", "실패"] {
        a.add_node(title.into(), "p".into(), true);
    }
    for (i, out) in ["[이미지 저장됨] a.png", "글", "[오류] 끊김"]
        .iter()
        .enumerate()
    {
        a.nodes[i].output = out.to_string();
        if i != 1 {
            a.nodes[i].mode = NodeMode::Image;
            a.nodes[i].image_path = Some(file.display().to_string());
        }
    }
    a.config.provider = Provider::Mock;
    a.config.live_ai_web = false;
    a.start_live_ai_all(crate::liveai::Kind::Summary);
    live_ai_to_end(&mut a);
    let text = a.live_ai.answers[0].text.clone();
    // The stand-in AI takes no pictures: it says that it saw none of the one there is.
    let seen = text.contains("그림 1장도 보고") || text.contains("그림 1장은 보지 않았습니다");
    assert!(seen, "{text}");
    a.config.live_ai_pictures = false;
    a.start_live_ai_all(crate::liveai::Kind::Summary);
    live_ai_to_end(&mut a);
    assert!(!a.live_ai.answers[0].text.contains("그림 1장"));
    let _ = std::fs::remove_dir_all(dir);
}
