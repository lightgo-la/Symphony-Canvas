//! 12-31: what the AI analysis left unsaid: an answer whose results changed since, a question
//! no one could see, a summary that did not start, an analysis a run stopped, a save the
//! close cut off.
use super::fresh1227::add_card;
use super::*;
use crate::liveai::{Ask, Changed, Follow, Kind, MenuAct, Of};

struct Desk {
    app: App,
    frame: eframe::Frame,
    ctx: egui::Context,
}

impl Desk {
    /// Cards that have answered, and an AI that makes its answers up at once.
    fn with(outputs: &[&str]) -> Self {
        let ctx = egui::Context::default();
        let (mut app, frame) = headless_app(&ctx);
        app.nodes.clear();
        app.config.provider = crate::store::Provider::Mock;
        app.config.live_ai_web = false;
        app.config.live_ai_auto = false;
        for (i, out) in outputs.iter().enumerate() {
            add_card(&mut app, &format!("카드 {i}"));
            app.nodes[i].output = out.to_string();
        }
        let mut d = Self { app, frame, ctx };
        d.idle();
        d
    }

    fn idle(&mut self) {
        settle(&mut self.app, &mut self.frame, &self.ctx);
    }

    fn menu(&mut self, id: Option<usize>, act: MenuAct) {
        self.app.live_menu_act(&self.ctx, id, act);
        live_ai_to_end(&mut self.app);
    }

    fn changed(&mut self) -> Option<Changed> {
        self.app.live_ai.look_again();
        self.app.look_for_changes(&self.ctx);
        let id = self.app.live_ai.answers[0].id;
        self.app.live_ai.changed.get(&id).copied()
    }

    /// "Make again" on the newest answer: what the new one was asked about.
    fn again(&mut self) -> String {
        let a = self.app.live_ai.answers[0].clone();
        assert!(self.app.ask_live_ai_again(a), "{}", self.app.status);
        live_ai_to_end(&mut self.app);
        self.app.live_ai.answers[0].asked.clone()
    }

    /// Every word painted in the AI window.
    fn window_words(&mut self, plain: bool) -> String {
        self.app.live_ai.plain_view = plain;
        let mut words = String::new();
        for _ in 0..3 {
            let input = frame_input(screen_rect(), vec![]);
            let out = crate::theme::test_pass(&self.ctx, input, |ctx| {
                crate::theme::central(ctx, |ui| self.app.render_live_ai_window(ctx, ui));
            });
            words.clear();
            for c in out.shapes {
                if let egui::Shape::Text(s) = c.shape {
                    words.push_str(s.galley.text());
                    words.push('\n');
                }
            }
        }
        words
    }
}

/// An answer about results that are others now says so, and "make again" reads them as they
/// are: it sent the old ones, and paid for them.
#[test]
fn an_answer_older_than_its_results_says_so_and_is_made_again_from_them() {
    let mut d = Desk::with(&["매출 100", "비용 40"]);
    let id = d.app.nodes[0].id;
    for of in [Some(id), None] {
        d.app.nodes[0].output = "매출 100".into();
        d.menu(of, MenuAct::Ai(Kind::Summary));
        assert_eq!(d.changed(), None, "{of:?}");
        // The other card's: only an answer about all of them is older now.
        d.app.nodes[1].output = "비용 41".into();
        assert_eq!(d.changed().is_some(), of.is_none());
        d.app.nodes[1].output = "비용 40".into();
        assert_eq!(d.changed(), None, "as it was");
        // The same length, one figure apart, in the middle.
        d.app.nodes[0].output = "매출 200".into();
        assert_eq!(d.changed(), Some(Changed::Results));
        let asked = d.again();
        assert!(asked.contains("매출 200") && !asked.contains("매출 100"));
        assert_eq!(asked.contains("비용 40"), of.is_none(), "{asked}");
        assert_eq!(d.changed(), None, "the new one is of the results now");
    }
}

/// Unchanged results are asked about with the same words; and one that failed is asked again
/// about what is there now.
#[test]
fn made_again_without_a_change_it_asks_the_same() {
    let mut d = Desk::with(&["매출 100"]);
    let id = d.app.nodes[0].id;
    d.menu(Some(id), MenuAct::Ai(Kind::Summary));
    assert_eq!(d.again(), "매출 100");
    d.app.live_ai.answers[0].error = Some("시간 초과".into());
    d.app.nodes[0].output = "매출 300".into();
    assert_eq!(d.again(), "매출 300");
}

/// A part picked by hand is older once it is in no result; its own words are all there is to
/// ask about again.
#[test]
fn a_picked_part_is_older_once_it_is_gone() {
    let mut d = Desk::with(&["첫 문장. 둘째 문장."]);
    let id = d.app.nodes[0].id;
    d.menu(
        Some(id),
        MenuAct::AiSelected(Kind::Summary, "둘째 문장.".into()),
    );
    d.app.nodes[0].output = "바뀐 첫 문장. 둘째 문장.".into();
    assert_eq!(d.changed(), None, "it is still there");
    d.app.nodes[0].output = "다른 글.".into();
    assert_eq!(d.changed(), Some(Changed::PartGone));
    assert_eq!(d.again(), "둘째 문장.");
}

/// A diagnosis is made again of the failure there is now, and a card that is gone leaves the
/// old words.
#[test]
fn a_diagnosis_is_made_again_of_the_failure_now() {
    let mut d = Desk::with(&["[오류] 서버 오류 500: 가", "다른 글"]);
    let id = d.app.nodes[0].id;
    d.menu(Some(id), MenuAct::Ai(Kind::Diagnose));
    assert_eq!(
        d.app.live_ai.answers[0].basis.as_ref().unwrap().of,
        Of::Diagnosis
    );
    d.app.nodes[0].output = "[오류] 서버 오류 401: 나".into();
    let asked = d.again();
    assert!(
        asked.contains("401") && asked.contains("[app findings]"),
        "{asked}"
    );
    d.app.nodes.remove(0);
    assert_eq!(d.changed(), Some(Changed::Results));
    assert_eq!(d.again(), asked);
}

/// The words are on the screen, in both views.
#[test]
fn the_window_shows_the_question_and_that_results_changed() {
    let mut d = Desk::with(&["매출 100"]);
    let id = d.app.nodes[0].id;
    d.menu(Some(id), MenuAct::Ai(Kind::Summary));
    let first = d.app.live_ai.answers[0].clone();
    assert!(d.app.ask_live_ai(Ask {
        kind: Kind::FollowUp,
        subject: "이어".into(),
        text: first.asked.clone(),
        follow: Some(Follow {
            earlier: first.text.clone(),
            question: "왜 그런가요?".into(),
            outside: false,
        }),
        basis: first.basis.clone(),
        ..Ask::default()
    }));
    live_ai_to_end(&mut d.app);
    let lang = d.app.config.lang;
    let copied = d.app.live_ai.answers[0].copy_text(lang);
    assert!(copied.contains("질문: 왜 그런가요?"), "{copied}");
    let old = "이 답을 만든 뒤에 결과가 바뀌었습니다";
    for plain in [true, false] {
        d.app.live_ai.look_again();
        let words = d.window_words(plain);
        assert!(words.contains("질문: 왜 그런가요?"), "{plain}: {words}");
        assert!(!words.contains(old), "{plain}");
    }
    d.app.nodes[0].output = "매출 200".into();
    for plain in [true, false] {
        d.app.live_ai.look_again();
        let words = d.window_words(plain);
        assert_eq!(words.matches(old).count(), 2, "{plain}: both answers");
    }
}

/// What an answer was made from is kept with it.
#[test]
fn an_answer_still_knows_its_results_after_a_restart() {
    let mut d = Desk::with(&["매출 100"]);
    let id = d.app.nodes[0].id;
    d.menu(Some(id), MenuAct::Ai(Kind::Summary));
    let kept = serde_json::to_string(&d.app.live_ai.saved()).unwrap();
    d.app
        .live_ai
        .load(serde_json::from_str(&kept).unwrap(), false);
    assert_eq!(d.changed(), None);
    d.app.nodes[0].output = "매출 200".into();
    assert_eq!(d.changed(), Some(Changed::Results));
    // One of before this was noted says nothing.
    d.app.live_ai.answers[0].basis = None;
    assert_eq!(d.changed(), None);
}

/// Long results: the answer itself says how much of them it read.
#[test]
fn an_answer_says_how_much_of_long_results_it_read() {
    let long = "가 나 다 라. ".repeat(25_000);
    let mut d = Desk::with(&[&long, "짧은 글"]);
    d.app.start_live_ai_all(Kind::Summary);
    let words = "결과가 길어 2개 중 2개를 읽었고, 긴 것은 앞부분만 읽었습니다 (전체 ";
    assert!(d.app.status.contains(words), "{}", d.app.status);
    live_ai_to_end(&mut d.app);
    let a = d.app.live_ai.answers[0].clone();
    assert!(a.text.contains(words), "{}", a.text);
    assert!(!a.text.contains("글이 길어 앞"), "once: {}", a.text);
    assert!(a.asked.chars().count() > 59_000 && a.asked.contains("## 카드 1\n짧은 글"));
    // A follow-up reads the same part of them, and says so too.
    let mut next = a.clone();
    next.kind = Kind::Insight;
    assert!(d.app.ask_live_ai_again(next));
    live_ai_to_end(&mut d.app);
    assert!(d.app.live_ai.answers[0].text.contains(words));
}

/// The automatic summary is not paid again because a "memory write" card wrote the same words
/// at another time, and says when another analysis keeps it from starting.
#[test]
fn the_automatic_summary_is_made_once_and_says_when_it_is_not() {
    let mut d = Desk::with(&["매출 100"]);
    d.app.config.live_ai_auto = true;
    let ran = d.app.nodes.clone();
    let write = |d: &mut Desk, text: &str| {
        let memory = &mut d.app.extras.memory;
        crate::memory::write(memory, "보고", text, false, false, "카드");
        memory[0].updated += 100 * memory.len() as u64;
    };
    write(&mut d, "매출 100");
    d.app.auto_live_ai(&ran);
    live_ai_to_end(&mut d.app);
    assert_eq!(d.app.live_ai.answers.len(), 1);
    d.app.extras.memory[0].updated += 3_600;
    d.app.extras.memory[0].by = "다른 카드".into();
    d.app.auto_live_ai(&ran);
    assert!(d.app.live_ai.job.is_none(), "paid twice for one result");
    // Other words in the memory are another request.
    write(&mut d, "매출 90");
    d.app.status = "실행 완료".into();
    d.app.auto_live_ai(&ran);
    assert!(d.app.live_ai.job.is_some());
    d.app.status = "실행 완료".into();
    d.app.auto_live_ai(&ran);
    assert!(d.app.status.starts_with("실행 완료 · "), "{}", d.app.status);
    assert!(
        d.app
            .status
            .contains("AI 요약을 시작하지 않았습니다: 다른 AI 분석이 진행 중입니다."),
        "{}",
        d.app.status
    );
    live_ai_to_end(&mut d.app);
}

/// A run that stops an analysis says so: what it had sent is billed.
#[test]
fn a_run_says_that_it_stopped_an_analysis() {
    let stopped = "진행 중이던 AI 분석을 멈췄습니다";
    for (with, instant) in [(true, false), (false, false), (true, true)] {
        let mut d = Desk::with(&["매출 100"]);
        if instant {
            // Over within its start: a template asks no AI.
            d.app.nodes[0].mode = crate::node::NodeMode::Template;
        }
        if with {
            d.app.start_live_ai_all(Kind::Summary);
            assert!(d.app.live_ai.job.is_some());
        }
        assert!(d.app.run_batch(), "{}", d.app.status);
        assert_eq!(
            d.app.status.contains(stopped),
            with,
            "{instant}: {}",
            d.app.status
        );
        assert!(d.app.live_ai.job.is_none());
    }
}

/// A save that ended without a word (it broke off) gives the save button back and says so; a
/// close waits for one still at work.
#[test]
fn a_save_that_broke_off_is_said_and_a_close_waits_for_one() {
    let mut d = Desk::with(&["매출 100"]);
    let tx = d.app.live_ai.hold_saving();
    d.app.poll_live_ai();
    assert!(d.app.live_ai.saves(), "still at work");
    drop(tx);
    d.app.poll_live_ai();
    assert!(!d.app.live_ai.saves());
    assert!(d.app.status.contains("문서 저장 실패"), "{}", d.app.status);
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let tx = d.app.live_ai.hold_saving();
    let its = done.clone();
    let writer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        its.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = tx.send(Ok("a.pdf".into()));
    });
    d.app.wait_for_files();
    assert!(
        done.load(std::sync::atomic::Ordering::SeqCst),
        "closed in the middle"
    );
    writer.join().unwrap();
}
