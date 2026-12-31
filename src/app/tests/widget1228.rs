//! 12-28: what was added to the desktop widget: questions that go on from the last, what was
//! copied or attached, ready questions, how a run is going, notifications, and the questions
//! kept for the next start.
use super::webvideo1226::Desk;
use super::*;
use crate::deskwidget::End;
use crate::hotkey::{Clip, Heard, Hotkey};
use crate::i18n::Lang;
use crate::node::NodeMode;
use crate::phrases::Pick;
use crate::state::{BatchScope, BatchState};
use crate::store::Provider;
use crate::widgettalk::{Quick, What};

const BEFORE: &str = "earlier in this conversation";

impl Desk {
    /// What the last question sent, as text.
    fn sent(&self) -> String {
        self.web.requests().last().expect("a request").text()
    }

    /// The key that opens the widget, in the test's hand.
    fn key_in_hand(&mut self) -> std::sync::mpsc::Sender<Heard> {
        let (key, tx) = Hotkey::pretend();
        self.app.widget.hotkey = Some(key);
        tx
    }

    /// A frame with `window` in front of the person (`None`: another program).
    fn looked_at(&mut self, window: Option<egui::ViewportId>) {
        let mut raw = frame_input(screen_rect(), vec![]);
        for id in raw.viewports.values_mut() {
            id.focused = Some(false);
        }
        if let Some(window) = window {
            raw.viewports.entry(window).or_default().focused = Some(true);
        }
        run_frame_with(&mut self.app, &mut self.frame, &self.ctx, raw);
    }

    fn names_of_given(&self) -> Vec<String> {
        let given = self.app.widget.given.iter();
        given.map(|g| g.what.name(Lang::Ko)).collect()
    }

    /// Until what was asked with a press is answered (it may be by now).
    fn answer(&mut self) {
        self.until("answered", |app| !app.widget_asks());
        let last = self.app.widget.talks.last().expect("a question");
        assert_eq!(last.end, End::Told);
    }
}

fn picture(w: usize, h: usize) -> egui::ColorImage {
    egui::ColorImage::filled([w, h], egui::Color32::from_rgb(200, 30, 30))
}

/// A question goes on from those before it, up to a new conversation or a long pause.
#[test]
fn a_question_goes_on_from_the_last() {
    let mut d = Desk::widget(Provider::Claude);
    // The big window's assistant has one of its own.
    let new = |d: &mut Desk| {
        let names = d.names();
        names.iter().filter(|n| *n == "Button 새 대화").count()
    };
    let none = new(&mut d);
    assert_eq!(d.app.widget_hint(), "무엇이든 물어보세요");
    d.asked("벌은 왜 사라지나요?");
    assert!(!d.sent().contains(BEFORE));
    assert_eq!(d.app.widget_hint(), "이어서 물어보세요");
    assert_eq!(new(&mut d), none + 1);

    d.asked("한 줄로 줄이면?");
    let sent = d.sent();
    assert!(
        sent.contains("[context:earlier in this conversation]"),
        "{sent}"
    );
    assert!(sent.contains("Person: 벌은 왜 사라지나요?\\nYou: 세 가지 까닭입니다."));
    assert!(
        sent.contains("goes on from there"),
        "the AI is told what it is"
    );
    assert_eq!(sent.matches("한 줄로 줄이면?").count(), 1);

    d.press("새 대화");
    assert_ne!(d.app.widget_hint(), "이어서 물어보세요");
    d.asked("고래는 왜 노래하나요?");
    assert!(!d.sent().contains(BEFORE));
    d.asked("언제요?");
    let sent = d.sent();
    assert!(sent.contains("고래는 왜 노래하나요?") && !sent.contains("벌은 왜"));

    // An hour later it is another matter.
    d.app.widget.talks.last_mut().unwrap().at -= 3_600;
    assert!(d.app.widget_past().is_empty());
    d.asked("오늘 할 일은?");
    assert!(!d.sent().contains(BEFORE));

    // Only the last of a long one go along; one with no answer says nothing.
    for i in 0..8 {
        d.app.widget.draft = format!("질문 {i}번");
        d.app.run_widget();
        d.answer();
    }
    let failed = d.app.widget.talks.len() - 2;
    d.app.widget.talks[failed].end = End::Failed("x".into());
    assert!(!d.app.widget.talks[failed].answer.is_empty());
    d.app.widget.talks[failed - 1].end = End::Stopped;
    d.app.widget.talks[failed - 2].end = End::Stopped;
    d.app.widget.talks[failed - 2].answer.clear();
    let past: Vec<_> = d.app.widget_past().iter().map(|t| t.ask.clone()).collect();
    assert_eq!(past, [0, 1, 2, 3, 5, 7].map(|i| format!("질문 {i}번")));
}

/// What an AI on this PC was asked stays on this PC.
#[test]
fn what_was_said_to_an_ai_here_does_not_leave() {
    let mut d = Desk::widget(Provider::Claude);
    d.asked("비밀 이야기");
    d.app.widget.talks[0].provider = Provider::Local;
    assert!(d.app.widget_past().is_empty());
    d.asked("그 다음은?");
    assert!(!d.sent().contains("비밀 이야기"));
    // Nor by a ready question about it.
    d.app.widget.talks.truncate(1);
    d.app.widget.shown = 0;
    d.app
        .quick_widget(Quick::Phrase(Pick::Ready(NodeMode::Summarize)));
    assert!(!d.app.widget_asks() && d.app.widget.given.is_empty());

    // To the same AI it goes, and so does what a company's AI said.
    d.app.config.widget.provider = Some(Provider::Local);
    d.app.widget.draft.clear();
    assert_eq!(d.app.widget_past().len(), 1);
    d.app.widget.talks[0].provider = Provider::Claude;
    assert_eq!(d.app.widget_past().len(), 1);
}

/// Pressed in another program, the key opens the widget with what was copied there. Nothing
/// is sent until the person does so.
#[test]
fn the_key_brings_what_was_copied() {
    let mut d = Desk::widget(Provider::Claude);
    d.asked("벌은 왜 사라지나요?");
    d.app.close_widget();
    let key = d.key_in_hand();
    let copied = |text: &str| Heard::Pressed(Some(Clip::Text(text.into())));
    key.send(copied("  Bees are dying.\n")).unwrap();
    d.idle();
    assert!(d.app.config.widget.open);
    assert_eq!(d.names_of_given(), ["복사한 글 · 15자"]);
    assert!(d.shows("복사한 글 · 15자"));
    assert_eq!(
        d.app.widget_hint(),
        "무엇을 할지 적거나 아래 단추를 누르세요"
    );
    assert!(d.app.widget_past().is_empty(), "it is about something else");
    assert_eq!(d.web.requests().len(), 1);
    let id = egui::Id::unique(("widget-input", None::<usize>));
    assert_eq!(d.ctx.memory(|m| m.focused()), Some(id));

    // Taken out, the talk before it goes on; copied anew, it takes the place of the last.
    d.press("첨부 빼기");
    assert!(d.app.widget.given.is_empty());
    assert_eq!(d.app.widget_past().len(), 1);
    key.send(copied("first")).unwrap();
    d.idle();
    key.send(copied("Bees are dying.")).unwrap();
    d.idle();
    assert_eq!(d.names_of_given(), ["복사한 글 · 15자"]);
    d.press("첨부 빼기");
    assert_eq!(d.app.widget_past().len(), 1, "past both");

    key.send(copied("Bees are dying.")).unwrap();
    d.idle();
    d.press("번역");
    d.answer();
    let sent = d.sent();
    assert!(sent.contains("[context:copied text]") && sent.contains("Bees are dying."));
    assert!(sent.contains("한국어로 번역하세요") && !sent.contains(BEFORE));
    let talk = d.app.widget.talks.last().unwrap().clone();
    assert_eq!(talk.with, ["복사한 글 · 15자"]);
    assert!(d.app.widget.given.is_empty() && d.shows("＋ 복사한 글 · 15자"));
    // A question after it is still about it.
    d.asked("누가 쓴 글인가요?");
    let sent = d.sent();
    assert!(sent.contains("Bees are dying.") && sent.contains(BEFORE));

    // With nothing written to it, it is the question itself.
    key.send(copied("고래는 왜 노래하나요?")).unwrap();
    d.idle();
    d.enter();
    d.answer();
    assert_eq!(
        d.app.widget.talks.last().unwrap().ask,
        "고래는 왜 노래하나요?"
    );
    assert!(!d.sent().contains("[context:copied text]"));

    // The answer copied here is no news.
    d.press("답 복사");
    key.send(copied("세 가지 까닭입니다.")).unwrap();
    d.idle();
    assert!(d.app.widget.given.is_empty() && !d.app.widget_past().is_empty());
}

/// It goes with its key only when it is what the person has in front of them.
#[test]
fn the_key_puts_the_widget_away() {
    let mut d = Desk::widget(Provider::Claude);
    let key = d.key_in_hand();
    let widget = egui::ViewportId(egui::Id::unique("widget_os_window"));
    let press = |d: &mut Desk, front| {
        key.send(Heard::Pressed(None)).unwrap();
        d.looked_at(front);
        d.app.config.widget.open
    };
    assert!(press(&mut d, None), "under another window it is brought up");
    assert!(press(&mut d, Some(egui::ViewportId::ROOT)));
    assert!(!press(&mut d, Some(widget)));
    assert!(press(&mut d, None));
    assert!(d.app.widget.given.is_empty());

    key.send(Heard::Taken).unwrap();
    d.idle();
    assert!(d.app.widget.key_taken);
    d.press("위젯 설정");
    // Such a key is had on Windows alone.
    let told = d.shows("다른 프로그램이 쓰고 있는 키입니다");
    assert_eq!(told, cfg!(windows));
    if !told {
        return;
    }
    assert!(d.app.config.widget.key == "Alt+Shift+Space");
    d.press("Ctrl+Shift+F9");
    assert_eq!(d.app.config.widget.key, "Ctrl+Shift+F9");
    d.press("끔");
    assert!(d.app.config.widget.key.is_empty());
}

/// A picture pasted or copied goes along, no bigger than it has to be, and again with the
/// questions that go on from it.
#[test]
fn a_picture_goes_along() {
    let mut d = Desk::widget(Provider::Claude);
    let pasted = std::sync::Arc::new(picture(64, 36));
    d.events(vec![egui::Event::PasteImage(pasted)]);
    d.idle();
    assert_eq!(d.names_of_given(), ["그림 64×36"]);
    assert!(d.shows("그림 64×36") && d.app.widget.given[0].thumb.is_some());
    d.enter();
    assert!(!d.app.widget_asks(), "a picture alone asks nothing");
    d.press("첨부 빼기");
    let key = d.key_in_hand();
    let copied = Some(Clip::Picture(picture(64, 36)));
    key.send(Heard::Pressed(copied)).unwrap();
    d.idle();
    assert_eq!(d.names_of_given(), ["그림 64×36"]);
    d.asked("무슨 색인가요?");
    let pictures = |d: &Desk| {
        let sent = d.web.requests().last().unwrap().json();
        let parts = sent["messages"][0]["content"].as_array().unwrap().clone();
        let of = |p: &serde_json::Value| p["source"]["data"].as_str().map(str::to_string);
        parts.iter().filter_map(of).collect::<Vec<_>>()
    };
    let sent = pictures(&d);
    assert_eq!(sent.len(), 1);
    assert!(sent[0].starts_with("iVBOR"), "a PNG");
    assert!(d.sent().contains("image/png"));
    d.asked("밝은가요?");
    assert_eq!(pictures(&d), sent);

    // The AIs take four: the first of the talk give way.
    for side in [10, 11, 12, 13] {
        d.app.give_widget(What::picture(&picture(side, side)));
    }
    d.asked("이것들은요?");
    let now = pictures(&d);
    assert!(now.len() == 4 && !now.contains(&sent[0]));

    d.press("새 대화");
    d.asked("고래는?");
    assert!(!d.sent().contains("image/png"));
    let kept = d.app.widget.talks.iter().flat_map(|t| &t.given).count();
    assert_eq!(kept, 0, "no question can need them any more");

    let What::Picture(img) = What::picture(&picture(3_000, 1_500)) else {
        panic!("no picture");
    };
    assert_eq!(img.size, [2_000, 1_000]);
    assert_eq!(img.pixels[0], egui::Color32::from_rgb(200, 30, 30));
}

/// A picture too big as it is goes as a photograph.
#[test]
fn a_noisy_picture_goes_as_a_photograph() {
    let mut seed = 7_u32;
    let mut img = picture(1_500, 1_200);
    for px in &mut img.pixels {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [r, g, b, _] = seed.to_le_bytes();
        *px = egui::Color32::from_rgb(r, g, b);
    }
    let mut req = crate::llm::LlmRequest::new("?".into(), vec![], "m".into());
    let given = [std::sync::Arc::new(What::picture(&img))];
    crate::widgettalk::load_into(&mut req, &given).unwrap();
    assert_eq!(req.images[0].media_type, "image/jpeg");
    assert!(req.images[0].data.len() as u64 * 3 / 4 < crate::llm::MAX_IMAGE_BYTES);
}

/// Files go along; one that cannot be read says why, before and after.
#[test]
fn a_file_goes_along() {
    let mut d = Desk::widget(Provider::Claude);
    let dir = std::env::temp_dir().join(format!("pc_widget_file_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name: &str| dir.join(name).display().to_string();
    let bees = path("벌.txt");
    std::fs::write(&bees, "벌집이 42개 줄었다").unwrap();
    let give = |d: &mut Desk, path: String| {
        let path = std::path::PathBuf::from(path);
        let what = crate::filedialog::FileFor::WidgetFiles;
        d.app.use_picked(what, &path, vec![path.clone()]);
    };
    give(&mut d, bees.clone());
    give(&mut d, bees.clone());
    assert_eq!(d.names_of_given(), ["벌.txt"], "once");
    give(&mut d, path("말.mp3"));
    assert_eq!(d.app.widget.given.len(), 1);
    assert!(
        d.app.widget.note.contains("말.mp3"),
        "{}",
        d.app.widget.note
    );
    d.asked("몇 개 줄었나요?");
    assert!(d.sent().contains("벌집이 42개 줄었다"));
    assert_eq!(d.app.widget.talks[0].with, ["벌.txt"]);

    // Kept as a card, it asks for the same thing.
    d.app.give_widget(What::copied("덧붙인 글"));
    give(&mut d, bees.clone());
    d.asked("다시 세어 주세요");
    // Attached again, it goes once with what was said before.
    assert_eq!(d.sent().matches("벌집이 42개 줄었다").count(), 1);
    d.app.keep_widget_talk(2);
    let n = d.app.nodes.last().unwrap();
    assert_eq!(n.prompt, "다시 세어 주세요\n\n덧붙인 글");
    assert_eq!(n.attachments, [bees.as_str()]);

    std::fs::remove_file(&bees).unwrap();
    // Its new card lies over the widget, which is no window of its own in a test.
    d.app.new_widget_talk();
    d.app.give_widget(What::File(bees.clone()));
    d.idle();
    let id = egui::Id::unique(("widget-input", None::<usize>));
    assert_eq!(d.ctx.memory(|m| m.focused()), Some(id));
    d.asked("있나요?");
    let talk = d.app.widget.talks.last().unwrap();
    assert!(matches!(&talk.end, End::Failed(why) if why.contains("벌.txt")));
    assert_eq!(d.names_of_given(), ["벌.txt"], "to be tried again");
    assert_eq!(d.app.widget.draft, "있나요?");

    // A big one is held to the budget as well.
    let big = path("큰.txt");
    std::fs::write(&big, "가나다라 ".repeat(20_000)).unwrap();
    d.app.widget.given.clear();
    d.app.new_widget_talk();
    d.app.config.budget_tokens = 20_000;
    let before = d.web.requests().len();
    d.app.widget.draft = "요약".into();
    d.app.give_widget(What::File(big));
    d.app.run_widget();
    assert!(!d.app.widget_asks() && !d.app.widget.note.is_empty());
    assert_eq!(d.web.requests().len(), before);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Asked with one press: about what is there, else about the answer on show, else it is
/// written in the box.
#[test]
fn a_ready_question_takes_one_press() {
    let mut d = Desk::widget(Provider::Claude);
    d.press("요약");
    assert!(!d.app.widget_asks() && d.web.requests().is_empty());
    let sentence = "다음 글을 핵심만 3줄로 요약하세요.";
    assert_eq!(d.app.widget.draft.trim(), sentence);
    d.write(" 벌 이야기");
    assert!(d.app.widget.draft.ends_with(" 벌 이야기"), "typed after it");

    d.app.widget.draft = "벌이 줄고 있다".into();
    d.press("요약");
    d.answer();
    let ask = d.app.widget.talks[0].ask.clone();
    assert!(
        ask.contains(sentence) && ask.contains("벌이 줄고 있다"),
        "{ask}"
    );

    d.press("쉽게 설명");
    d.answer();
    let sent = d.sent();
    assert!(sent.contains("[context:the answer asked about]"), "{sent}");
    assert!(sent.contains("세 가지 까닭입니다.") && !sent.contains(BEFORE));
    assert_eq!(d.app.widget.talks[1].with, ["앞의 답 · 11자"]);
    d.asked("더 쉽게요");
    assert!(d.sent().contains(BEFORE), "a question goes on from it");

    // One's own is there too, and what is written can become one.
    d.app.config.presets.push(crate::store::UserPreset {
        name: "우리 회의록".into(),
        system: "회의록으로 정리하세요.".into(),
    });
    d.app.widget.draft = "오늘 만났다".into();
    d.press("⏷");
    d.press("문장 다듬기");
    d.answer();
    assert!(d.sent().contains("맞춤법과 문장을 다듬으세요"));
    d.app.widget.draft = "오늘 만났다".into();
    d.app.quick_widget(Quick::Phrase(Pick::Mine(0)));
    d.answer();
    assert!(d.sent().contains("회의록으로 정리하세요."));
    d.app.widget.draft = "늘 이렇게 써 주세요".into();
    d.app.quick_widget(Quick::Phrase(Pick::Keep));
    assert_eq!(d.app.config.presets[1].system, "늘 이렇게 써 주세요");
    assert!(!d.app.widget.note.is_empty() && !d.app.widget_asks());
}

/// A translation goes into the person's language, and out of Korean for a Korean reader.
#[test]
fn a_translation_finds_its_direction() {
    let mut d = Desk::widget(Provider::Claude);
    let mut asks = |lang: Lang, text: &str| {
        d.app.config.lang = lang;
        d.app.new_widget_talk();
        d.app.widget.draft = text.into();
        d.app.quick_widget(Quick::Translate);
        d.answer();
        d.app.widget.talks.last().unwrap().ask.clone()
    };
    assert!(asks(Lang::Ko, "Bees are dying").contains("한국어로"));
    assert!(asks(Lang::Ko, "벌이 줄고 있다 (CCD)").contains("영어로"));
    assert!(asks(Lang::Ko, "The word 벌 means bee").contains("한국어로"));
    assert!(asks(Lang::En, "벌이 줄고 있다").contains("English"));
    assert!(asks(Lang::De, "Bees are dying").contains("natural German"));
}

/// How far a run is, how many failed, and its stop.
#[test]
fn a_run_is_followed_and_stopped_in_the_widget() {
    let mut d = Desk::widget(Provider::Claude);
    let (tx, _rx) = std::sync::mpsc::channel();
    for i in 0..4 {
        d.app.add_prompt_node(format!("노드 {i}"), "벌".into());
    }
    let ids: Vec<usize> = d.app.nodes.iter().map(|n| n.id).collect();
    d.app.batch = BatchState::Running {
        queue: ids.clone(),
        done: ids[..2].to_vec(),
        failed: ids[..1].to_vec(),
        scope: BatchScope::All,
    };
    d.app.runctl.launching = true;
    d.app
        .approvals
        .insert(ids[3], (tx, "초안".into(), Vec::new()));
    d.events(vec![]);
    let said = "실행 중 2/4 · 실패 1개 · 승인 대기 1개";
    assert!(d.shows(said), "{:?}", d.names());
    d.app.runctl.launching = false;
    let at = labels_at(&d.ctx.clone(), "실행 중지", |ctx| {
        d.app.update(ctx, &mut d.frame);
    });
    assert!(!at.is_empty());
    d.press("실행 중지");
    assert!(!d.app.batch.is_active());
    assert!(!d.app.widget.note.is_empty() && !d.shows(said));
}

/// A person who is not looking is told that a run ended, or that a node waits for them.
#[test]
fn who_is_not_looking_is_told() {
    let mut d = Desk::widget(Provider::Claude);
    crate::toast::told();
    d.app.add_prompt_node("벌".into(), "벌 이야기".into());
    let id = d.app.nodes[0].id;
    d.app.nodes[0].provider = Some(Provider::Claude);
    let run = |d: &mut Desk, front| {
        d.app.run_batch();
        let end = std::time::Instant::now() + Duration::from_secs(20);
        while d.app.batch.is_active() {
            assert!(std::time::Instant::now() < end, "it hangs");
            std::thread::sleep(Duration::from_millis(5));
            d.looked_at(front);
        }
        d.looked_at(front);
        crate::toast::told()
    };
    let told = run(&mut d, None);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("전체 실행 완료"), "{told:?}");
    assert!(d.app.widget.note.contains("전체 실행 완료"));
    assert!(run(&mut d, Some(egui::ViewportId::ROOT)).is_empty());
    d.app.config.widget.notify = false;
    assert!(run(&mut d, None).is_empty());
    d.app.config.widget.notify = true;

    // A card run from the widget alone.
    d.app.widget.card = Some((d.app.extras.doc_id.clone(), id));
    d.app.run_widget();
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while d.app.widget_busy() {
        assert!(std::time::Instant::now() < end, "it hangs");
        std::thread::sleep(Duration::from_millis(5));
        d.looked_at(None);
    }
    d.looked_at(None);
    assert_eq!(crate::toast::told(), ["벌: 완료"]);

    // A node that waits is told once; pressed, it is shown.
    let (tx, _rx) = std::sync::mpsc::channel();
    d.app.approvals.insert(id, (tx, "초안".into(), Vec::new()));
    d.app.selected.clear();
    d.looked_at(None);
    d.looked_at(None);
    assert_eq!(crate::toast::told(), ["승인 대기 중: 벌"]);
    crate::toast::click();
    d.looked_at(None);
    assert!(d.app.selected.contains(&id));
}

/// A window asked for while none can be made is drawn soon, though nothing else moves.
#[test]
fn a_window_made_after_the_frame_is_drawn_in_the_next() {
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(false);
    let id = egui::ViewportId::from_hash_of("one");
    let delay = |asks: bool| {
        let mut raw = frame_input(screen_rect(), vec![]);
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .minimized = Some(true);
        let out = crate::theme::test_pass(&ctx, raw, |ctx| {
            if asks {
                let (window, fill) = (Default::default(), egui::Color32::BLACK);
                crate::gui::own_window(ctx, id, window, fill, |_, _| unreachable!());
            }
        });
        out.viewport_output[&egui::ViewportId::ROOT].repaint_delay
    };
    while delay(false) < Duration::from_secs(60) {}
    assert_eq!(delay(true), Duration::ZERO);
}

/// With the main window put away no window can be made within a frame (eframe 0.37), and egui
/// panicked on one that was new: the key that calls the widget ended the app. It is made after
/// that frame, and drawn from the next on.
#[test]
fn windows_open_with_the_main_one_put_away() {
    use std::cell::RefCell;
    thread_local! {
        static MADE: RefCell<Vec<egui::ViewportId>> = const { RefCell::new(Vec::new()) };
        static DRAWN: RefCell<Vec<egui::ViewportId>> = const { RefCell::new(Vec::new()) };
    }
    // As eframe does it: what is in a window that could not be made is never drawn.
    egui::Context::set_immediate_viewport_renderer(|ctx, mut window| {
        let id = window.ids.this;
        if !MADE.with_borrow(|made| made.contains(&id)) {
            return;
        }
        let mut raw = frame_input(screen_rect(), vec![]);
        raw.viewport_id = id;
        raw.viewports.insert(id, Default::default());
        let mut out = ctx.run_ui(raw, |ui| (window.viewport_ui_cb)(ui));
        out.textures_delta.clear();
        DRAWN.with_borrow_mut(|drawn| drawn.push(id));
    });
    let mut d = Desk::widget(Provider::Mock);
    d.app.close_widget();
    d.app.add_prompt_node("벌".into(), "벌 이야기".into());
    let id = d.app.nodes[0].id;
    d.app.nodes[0].output = "답".into();
    d.idle();
    d.ctx.set_embed_viewports(false);
    d.app.show_results_window = true;
    d.app.output_window = Some(id);
    d.app.open_edit(crate::editwin::Target::Output(id));
    d.app.live_ai.window = true;
    d.app.assist.window = true;
    let tx = d.key_in_hand();
    tx.send(Heard::Pressed(None)).unwrap();
    let frame = |d: &mut Desk| {
        let mut raw = frame_input(screen_rect(), vec![]);
        let root = raw.viewports.entry(egui::ViewportId::ROOT).or_default();
        root.minimized = Some(true);
        for id in MADE.with_borrow(|made| made.clone()) {
            raw.viewports.insert(id, Default::default());
        }
        let (app, frame) = (&mut d.app, &mut d.frame);
        let out = crate::theme::test_pass(&d.ctx, raw, |ctx| app.update(ctx, frame));
        out.viewport_output
    };
    let out = frame(&mut d);
    let new = |(id, port): (&egui::ViewportId, &egui::ViewportOutput)| {
        let later = port.class == egui::ViewportClass::Deferred;
        assert_eq!(later, *id != egui::ViewportId::ROOT);
        later.then_some(*id)
    };
    let new: Vec<_> = out.iter().filter_map(new).collect();
    assert_eq!(new.len(), 6, "every window of its own");
    let soon = out[&egui::ViewportId::ROOT].repaint_delay;
    assert!(soon < Duration::from_millis(50), "the next frame: {soon:?}");
    MADE.with_borrow_mut(|made| made.extend(&new));
    let out = frame(&mut d);
    assert!(DRAWN.with_borrow(|drawn| new.iter().all(|id| drawn.contains(id))));
    let later = out.values().filter(|port| port.viewport_ui_cb.is_some());
    assert_eq!(
        (out.len(), later.count()),
        (7, 0),
        "drawn with the main window now"
    );
}

/// An evaluation is told once, at its end, and not for each of its rows. So is a run nobody
/// watches that the estimate held back.
#[test]
fn an_evaluation_is_told_once() {
    let dir = std::env::temp_dir().join(format!("pc_widget_suite_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut d = Desk::with_ais(&[]);
    d.app.add_node("벌".into(), "{{도시}}".into(), true);
    super::repro1226::suite(&mut d.app, &dir, 3);
    crate::toast::told();
    d.app.start_suite(0);
    let end = std::time::Instant::now() + Duration::from_secs(20);
    let mut told = Vec::new();
    while d.app.suite_drive.is_some() {
        assert!(std::time::Instant::now() < end, "{}", d.app.status);
        std::thread::sleep(Duration::from_millis(2));
        d.looked_at(None);
        told.extend(crate::toast::told());
    }
    d.looked_at(None);
    told.extend(crate::toast::told());
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("나눠 저장"), "{told:?}");
    assert!(d.app.widget.note.is_empty(), "the widget is not open");

    d.app.runctl.blocked = Some(crate::runctl::BlockedStart {
        targets: vec![1],
        scope: BatchScope::All,
        skipped_off: 0,
        skipped_empty: 0,
        discount: false,
        chain: false,
        reattach: Default::default(),
        unknown: Default::default(),
        vars: None,
        resumed: None,
        why: None,
        carry: (0.0, 0),
        suite: None,
        pace: None,
        cheaper: false,
    });
    d.app.status = "예상 비용이 예산을 넘습니다".into();
    d.app.alarm_if_held();
    d.looked_at(None);
    assert_eq!(crate::toast::told(), ["예상 비용이 예산을 넘습니다"]);
}

/// The questions are there again after the next start, on this PC, and go when they are not
/// to be kept.
#[test]
fn the_questions_are_kept() {
    let path = crate::widgettalk::talks_path().unwrap();
    let mut d = Desk::widget(Provider::Claude);
    d.app.give_widget(What::copied("비밀번호 1234"));
    d.asked("벌은 왜 사라지나요?");
    d.asked("또 있나요?");
    let file = std::fs::read_to_string(&path).unwrap();
    assert!(file.contains("또 있나요?") && !file.contains("1234"));

    let restart = |d: &mut Desk| {
        d.app.widget = Default::default();
        d.app.open_widget();
        d.idle();
    };
    restart(&mut d);
    assert!(d.shows("2/2") && d.shows("세 가지 까닭입니다."));
    let talk = d.app.widget.talks[0].clone();
    assert_eq!((talk.end, talk.kept), (End::Told, false));
    assert_eq!(talk.with, ["복사한 글 · 9자"]);
    assert!(d.app.widget_past().is_empty(), "none goes on from them");
    d.asked("오늘 할 일은?");
    assert!(!d.sent().contains(BEFORE));
    let ids: Vec<u64> = d.app.widget.talks.iter().map(|t| t.id).collect();
    assert_eq!(ids, [1, 2, 3]);

    // Asked before the widget was looked at since the start, it goes behind them.
    d.app.widget = Default::default();
    d.app.widget.draft = "먼저 묻기".into();
    d.app.run_widget();
    d.answer();
    d.app.close_widget();
    restart(&mut d);
    assert_eq!(d.app.widget.talks.len(), 4);
    d.app.widget.talks.truncate(3);
    d.app.save_widget_talks();
    restart(&mut d);

    // All of them, the newest first.
    d.press("3/3");
    assert!(d.shows("또 있나요?"));
    d.press("벌은 왜 사라지나요?");
    assert_eq!(d.app.widget.shown, 0);

    // Ended while one was on its way, and one of another build.
    let mut all: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    all[2]["end"] = "Asked".into();
    all[1]["end"] = "Dreamt".into();
    std::fs::write(&path, serde_json::to_string(&all).unwrap()).unwrap();
    restart(&mut d);
    assert_eq!(d.app.widget.talks.len(), 2);
    assert_eq!(d.app.widget.talks[1].end, End::Stopped);

    // Cleared on the second press, here and on the disk.
    d.press("위젯 설정");
    d.press("질문 기록 지우기");
    assert_eq!(d.app.widget.talks.len(), 2);
    d.press("한 번 더 누르면 기록을 지웁니다");
    assert!(d.app.widget.talks.is_empty() && !path.exists());

    d.app.keep_widget_talks(false);
    d.asked("몰래 묻기");
    assert!(!path.exists());
    d.app.keep_widget_talks(true);
    assert!(path.exists());
    d.app.keep_widget_talks(false);
    assert!(!path.exists());

    // What is no list is put aside, not written over.
    d.app.config.widget.keep = true;
    std::fs::write(&path, "{ broken").unwrap();
    restart(&mut d);
    assert!(d.app.widget.talks.is_empty() && !path.exists());
    let aside = std::fs::read_dir(path.parent().unwrap()).unwrap();
    let stem = path.file_stem().unwrap().to_string_lossy().to_string();
    let aside: Vec<_> = aside
        .flatten()
        .filter(|f| f.file_name().to_string_lossy().starts_with(&stem))
        .collect();
    assert_eq!(aside.len(), 1);
    std::fs::remove_file(aside[0].path()).unwrap();
}

/// Settings of a build before these, and a canvas given to others.
#[test]
fn older_settings_get_the_new_ones() {
    let old = r#"{"widget":{"open":true,"on_top":false}}"#;
    let old: crate::store::AppConfig = serde_json::from_str(old).unwrap();
    let w = &old.widget;
    assert!(w.open && !w.on_top && w.clip && w.notify && w.keep);
    assert_eq!(w.key, crate::hotkey::KEYS[0]);
}

/// The widget as its own window shows it, after a press on `named` in it.
fn shot(d: &mut Desk, dir: &std::path::Path, name: &str, named: &str) {
    let ctx = egui::Context::default();
    crate::theme::apply_meta_theme(&ctx, d.app.config.theme);
    crate::fonts::install(&ctx);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(360.0, 440.0));
    if !named.is_empty() {
        let mut pass = |events| {
            crate::theme::test_pass(&ctx, frame_input(screen, events), |ctx| {
                ctx.root_ui(|root| d.app.draw_widget_alone(root));
            })
        };
        ctx.enable_accesskit();
        pass(vec![]);
        let out = pass(vec![]).platform_output.accesskit_update.unwrap();
        let of = |n: &egui::accesskit::Node| n.label() == Some(named);
        let node = out.nodes.iter().find(|(_, n)| of(n)).expect(named);
        let b = node.1.bounds().unwrap();
        let at = egui::pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
        ctx.disable_accesskit();
        pass(vec![egui::Event::PointerMoved(at)]);
        pass(vec![left_button(at, true)]);
        pass(vec![left_button(at, false)]);
        pass(vec![egui::Event::PointerGone]);
        // The letters drawn so far were not kept: all of them anew.
        crate::fonts::install(&ctx);
    }
    let img = snap_shot(&ctx, screen, 1.5, 14, |ctx| {
        ctx.root_ui(|root| d.app.draw_widget_alone(root));
    });
    img.save(dir.join(format!("widget28_{name}.png"))).unwrap();
}

/// Pictures of the widget for a person to look at: `SYMPHONY_SHOTS=folder`.
#[test]
#[ignore = "writes pictures"]
fn shots_of_the_new_widget() {
    let dir = std::path::PathBuf::from(std::env::var("SYMPHONY_SHOTS").expect("SYMPHONY_SHOTS"));
    use crate::theme::Theme::{Dark, Light};
    for (name, theme, lang) in [
        ("given_dark_ko", Dark, Lang::Ko),
        ("run_light_ko", Light, Lang::Ko),
        ("settings_dark_ko", Dark, Lang::Ko),
        ("settings_light_de", Light, Lang::De),
        ("follow_light_de", Light, Lang::De),
        ("talks_dark_ko", Dark, Lang::Ko),
        ("phrases_light_ko", Light, Lang::Ko),
    ] {
        let mut d = Desk::widget(Provider::Claude);
        d.app.config.theme = theme;
        d.app.config.lang = lang;
        let say = |key: &'static str| crate::i18n::t(lang, key);
        let mut named = "";
        match name.split('_').next().unwrap() {
            "given" => {
                d.app
                    .give_widget(What::copied(&"Bees are dying. ".repeat(40)));
                d.app.give_widget(What::picture(&picture(640, 360)));
                d.app.give_widget(What::File(
                    "C:/work/2026년 4분기 판매 실적 정리 최종.xlsx".into(),
                ));
            }
            "run" => {
                for i in 0..40 {
                    d.app.add_prompt_node(format!("노드 {i}"), "벌".into());
                }
                let ids: Vec<usize> = d.app.nodes.iter().map(|n| n.id).collect();
                d.app.batch = BatchState::Running {
                    queue: ids.clone(),
                    done: ids[..12].to_vec(),
                    failed: ids[..1].to_vec(),
                    scope: BatchScope::All,
                };
                d.app.runctl.launching = true;
            }
            "settings" => {
                d.app.widget.key_taken = true;
                d.asked("벌은 왜 사라지나요?");
                named = say("위젯 설정");
            }
            "phrases" => named = "⏷",
            _ => {
                d.app.give_widget(What::copied("Bees are dying."));
                d.idle();
                d.asked("벌이 사라지는 까닭은?");
                d.asked("한 줄로 줄이면?");
                if name.starts_with("talks") {
                    named = "2/2";
                }
            }
        }
        shot(&mut d, &dir, name, named);
    }
}

/// A real model on this PC is asked in the widget, at no cost, and what came of it is printed
/// to be read (by hand, with Ollama running: `SYMPHONY_OLLAMA_MODEL=gemma4:e4b cargo t
/// live_widget_on_ollama -- --ignored --nocapture`).
#[test]
#[ignore]
fn live_widget_on_ollama() {
    let mut d = Desk::widget(Provider::Mock);
    d.app.config.widget.provider = Some(Provider::Local);
    d.app.config.provider = Provider::Local;
    d.app.config.endpoint = "http://127.0.0.1:11434/api/chat".to_string();
    d.app.config.model = std::env::var("SYMPHONY_OLLAMA_MODEL").unwrap_or("gemma4:e4b".into());
    d.app.config.auto_web = false;
    let told = |d: &mut Desk| {
        let end = std::time::Instant::now() + Duration::from_secs(240);
        while d.app.widget_asks() {
            assert!(std::time::Instant::now() < end, "no end");
            std::thread::sleep(Duration::from_millis(50));
            d.idle();
        }
        let talk = d.app.widget.talks.last().expect("a question");
        eprintln!(
            "\n[{} +{}] {}\n  with {:?} {:?} {:?}\n  {}",
            talk.id,
            d.app.widget.talks.len(),
            talk.ask,
            talk.with,
            talk.end,
            talk.usage,
            talk.answer.trim().replace('\n', "\n  ")
        );
        talk.answer.clone()
    };
    let ask = |d: &mut Desk, text: &str| {
        d.app.widget.draft = text.to_string();
        d.app.run_widget();
        told(d)
    };
    ask(&mut d, "꿀벌이 꽃을 찾는 방법 두 가지만 짧게 알려 주세요.");
    ask(&mut d, "두 번째 것을 한 문장으로 더 설명해 주세요.");
    ask(&mut d, "제가 처음에 물어본 동물이 뭐였죠?");
    d.app.new_widget_talk();
    ask(&mut d, "제가 방금 어떤 동물을 물어봤나요?");
    let mail = "Hi team, the Friday review moves to Monday 3 pm because the venue is closed. \
                Please bring the updated budget. Minji will send the new link by Thursday.";
    for quick in crate::widgettalk::QUICK {
        d.app.new_widget_talk();
        d.app.give_widget(What::copied(mail));
        d.app.quick_widget(quick);
        told(&mut d);
    }
    // Of the answer shown, with nothing written.
    d.app.quick_widget(Quick::Translate);
    told(&mut d);
    d.app.new_widget_talk();
    d.app
        .give_widget(What::copied("프랑스의 수도는 어디인가요?"));
    ask(&mut d, "");
    d.app.new_widget_talk();
    d.app.give_widget(What::picture(&picture(320, 200)));
    ask(&mut d, "이 그림은 무슨 색인가요?");
    ask(&mut d, "그 색 과일 하나만 말해 주세요.");
}
