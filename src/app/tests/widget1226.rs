//! 12-26: the desktop widget. In a test its window lies inside the app's own; what it asks
//! goes to the server that stands for every AI.
use super::webvideo1226::Desk;
use super::*;
use crate::commands::Cmd;
use crate::deskwidget::End;
use crate::i18n::Lang;
use crate::node::NodeMode;
use crate::store::Provider;

impl Desk {
    /// Opens the widget with the cursor in its box, a question of its own to `ai`.
    pub(super) fn widget(ai: Provider) -> Self {
        let keys = if ai == Provider::Mock {
            vec![]
        } else {
            vec![ai]
        };
        let mut d = Self::with_ais(&keys);
        d.app.config.widget.provider = Some(ai);
        d.app.run_command(Cmd::Widget, true);
        d.idle();
        d
    }

    pub(super) fn names(&mut self) -> Vec<String> {
        let names = std::cell::RefCell::new(Vec::new());
        all_widgets(&mut self.app, &mut self.frame, &self.ctx, |n| {
            let name = n.label().or(n.value()).unwrap_or_default();
            names.borrow_mut().push(format!("{:?} {name}", n.role()));
            false
        });
        names.into_inner()
    }

    pub(super) fn events(&mut self, events: Vec<egui::Event>) {
        run_frame(&mut self.app, &mut self.frame, &self.ctx, events);
    }

    pub(super) fn write(&mut self, text: &str) {
        self.events(vec![egui::Event::Text(text.into())]);
    }

    pub(super) fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        let press = |pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        self.events(vec![press(true), press(false)]);
    }

    /// Enter: it is sent a frame later.
    pub(super) fn enter(&mut self) {
        self.key(egui::Key::Enter, egui::Modifiers::NONE);
        self.events(vec![]);
    }

    pub(super) fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        let end = std::time::Instant::now() + Duration::from_secs(20);
        while !done(&self.app) {
            assert!(std::time::Instant::now() < end, "never {what}");
            std::thread::sleep(Duration::from_millis(5));
            self.events(vec![]);
        }
        self.idle();
    }

    pub(super) fn asked(&mut self, text: &str) {
        let before = self.app.widget.talks.last().map(|talk| talk.id);
        self.write(text);
        self.enter();
        // One that cannot even be sent has ended by now.
        let after = self.app.widget.talks.last().map(|talk| talk.id);
        assert_ne!(before, after, "{}", self.app.widget.note);
        self.until("answered", |app| !app.widget_asks());
    }
}

/// F9, the menu and its own ✕ open and close it; a canvas given to others does not carry it.
#[test]
fn the_widget_opens_and_closes() {
    let mut d = Desk::with_ais(&[]);
    assert!(!d.app.config.widget.open && !d.shows("위젯 닫기"));
    d.key(egui::Key::F9, egui::Modifiers::NONE);
    d.idle();
    assert!(d.app.config.widget.open && d.shows("위젯 닫기"));
    let id = egui::Id::unique(("widget-input", None::<usize>));
    assert_eq!(d.ctx.memory(|m| m.focused()), Some(id));
    d.press("위젯 닫기");
    assert!(!d.app.config.widget.open && !d.shows("위젯 닫기"));
    d.app.run_command(Cmd::Widget, false);
    d.app.run_command(Cmd::Widget, false);
    assert!(d.app.config.widget.open, "asked for by name it stays");
    d.app.run_command(Cmd::Widget, true);
    assert!(!d.app.config.widget.open);

    // It is as it was left the next time; to others it does not go.
    d.app.config.widget.open = true;
    d.app.config.widget.at = Some([40.0, 50.0]);
    let text = serde_json::to_string(&d.app.config).unwrap();
    let back: crate::store::AppConfig = serde_json::from_str(&text).unwrap();
    assert_eq!(back.widget, d.app.config.widget);
    let odd = r#"{"widget":{"open":true,"at":"left","size":[1],"provider":"nobody"}}"#;
    let odd: crate::store::AppConfig = serde_json::from_str(odd).unwrap();
    assert!(odd.widget.open && odd.widget.on_top);
    assert_eq!((odd.widget.at, odd.widget.size), (None, None));
}

/// A question, its answer and what it cost; then another, and back to the first. An answer
/// becomes a card of the canvas, and one step takes that back.
#[test]
fn a_question_is_answered_in_the_widget() {
    let mut d = Desk::widget(Provider::Claude);
    d.write("벌은 왜");
    d.key(egui::Key::Enter, egui::Modifiers::SHIFT);
    d.write("사라지나요?");
    assert!(!d.app.widget_asks(), "Shift+Enter is a new line");
    d.enter();
    d.until("answered", |app| !app.widget_asks());
    let sent = d.web.requests();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].path, "/v1/messages");
    let body = sent[0].json();
    assert_eq!(
        body["messages"][0]["content"], "벌은 왜\n사라지나요?",
        "{body}"
    );
    let talk = d.app.widget.talks[0].clone();
    assert_eq!(talk.end, End::Told);
    assert_eq!(talk.answer, "세 가지 까닭입니다.");
    assert!(talk.usage.is_some() && talk.cost.is_some_and(|c| c > 0.0));
    assert!(d.shows("세 가지 까닭입니다."));
    assert!(d.app.widget.draft.is_empty() && d.app.nodes.is_empty());

    d.asked("또 있나요?");
    assert_eq!(d.app.widget.talks.len(), 2);
    assert!(d.shows("또 있나요?") && d.shows("2/2"));
    d.press("이전 답");
    assert!(d.shows("벌은 왜 사라지나요?") && d.shows("1/2"));

    d.press("질문과 답을 캔버스에 노드로 넣기");
    let n = d.app.nodes[0].clone();
    assert_eq!(n.prompt, "벌은 왜\n사라지나요?");
    assert_eq!(n.output, "세 가지 까닭입니다.");
    assert_eq!(n.provider, Some(Provider::Claude));
    assert_eq!((n.last_usage, n.last_cost), (talk.usage, talk.cost));
    assert!(
        !d.shows("질문과 답을 캔버스에 노드로 넣기"),
        "once is enough"
    );
    d.app.undo();
    assert!(d.app.nodes.is_empty());

    // The last question again, to be asked changed.
    d.ctx.memory_mut(|m| {
        m.request_focus(egui::Id::unique(("widget-input", None::<usize>)));
    });
    d.key(egui::Key::ArrowUp, egui::Modifiers::NONE);
    assert_eq!(d.app.widget.draft, "또 있나요?");
}

/// Stopped, what was written so far stays, and what it used is on it a moment later.
#[test]
fn a_stopped_question_keeps_what_came() {
    let mut d = Desk::widget(Provider::Mock);
    d.write("길게 설명해 주세요");
    d.enter();
    assert!(d.app.widget_asks());
    assert_eq!(d.app.job_wake(), Some(Duration::from_millis(33)));
    let before = d.app.widget.talks.len();
    d.enter();
    assert_eq!(d.app.widget.talks.len(), before, "one at a time");
    d.press("중지");
    assert!(!d.app.widget_asks());
    assert_eq!(d.app.widget.talks[0].end, End::Stopped);
    assert!(d.shows("중지했습니다"));
    assert_eq!(d.app.widget.draft, "길게 설명해 주세요");
    d.until("let go", |app| !app.widget_waits());
    assert!(
        d.app.widget.talks[0].usage.is_some(),
        "it is paid for all the same"
    );
    // The widget closed with a question on its way: the answer is there when it is opened.
    d.enter();
    d.app.close_widget();
    d.until("answered", |app| !app.widget_asks());
    assert_eq!(d.app.widget.talks[1].end, End::Told);
    assert!(!d.app.widget.talks[1].answer.is_empty());
}

/// An answer that never comes is not waited for past the time a run may take.
#[test]
fn a_question_without_an_answer_ends() {
    let mut d = Desk::widget(Provider::Mock);
    d.write("길게 설명해 주세요");
    d.enter();
    d.app.age_widget_job();
    d.app.poll_widget();
    assert!(!d.app.widget_asks());
    let End::Failed(why) = d.app.widget.talks[0].end.clone() else {
        panic!("{:?}", d.app.widget.talks[0]);
    };
    d.idle();
    assert!(d.shows(&why), "{why}");
    // What it used is on its bill once it is told.
    d.until("let go", |app| !app.widget_waits());
    assert!(d.app.widget.talks[0].usage.is_some());
}

/// What cannot be asked is said in the widget itself: the big window may be put away.
#[test]
fn why_nothing_came_is_said_in_the_widget() {
    let mut d = Desk::widget(Provider::Claude);
    d.app.config.widget.provider = Some(Provider::OpenAi);
    d.write("벌은 왜 사라지나요?");
    d.enter();
    d.idle();
    assert!(!d.app.widget_asks() && d.web.requests().is_empty());
    assert!(d.shows("키가 없습니다. 설정에서 키를 넣으면 쓸 수 있습니다."));

    d.app.config.widget.provider = Some(Provider::Claude);
    d.app.config.budget_usd = 0.000_001;
    d.enter();
    d.idle();
    assert!(d.web.requests().is_empty());
    assert!(
        d.app.widget.note.contains("실행 예산"),
        "{}",
        d.app.widget.note
    );

    d.app.config.budget_usd = 0.0;
    let claude = |p: &&mut crate::store::ProviderProfile| p.provider == Provider::Claude;
    let profile = d.app.config.profiles.iter_mut().find(claude).unwrap();
    profile.endpoint = format!("{}/nothing", d.web.base);
    d.enter();
    d.until("failed", |app| !app.widget_asks());
    assert!(d.app.widget.note.is_empty());
    let End::Failed(why) = &d.app.widget.talks[0].end else {
        panic!("{:?}", d.app.widget.talks[0]);
    };
    let why = why.clone();
    assert!(why.contains("404"), "{why}");
    assert!(d.shows(&why));
    assert_eq!(
        d.app.widget.draft, "벌은 왜 사라지나요?",
        "to be asked again"
    );
}

/// A card of the canvas: its prompt is changed and run from the widget, its answer read
/// there, and the change is one step to undo.
#[test]
fn a_card_is_run_from_the_widget() {
    let mut d = Desk::widget(Provider::Claude);
    d.app.add_prompt_node("벌 이야기".into(), "벌은".into());
    d.app.add_prompt_node("빈 노드".into(), String::new());
    let (id, empty) = (d.app.nodes[0].id, d.app.nodes[1].id);
    d.app.nodes[0].provider = Some(Provider::Claude);
    d.idle();
    let pick = |d: &mut Desk, title: &str| {
        let what = if d.app.widget_card().is_none() {
            "빠른 질문 ⏷"
        } else {
            "벌 이야기 ⏷"
        };
        d.press(what);
        let at = all_widgets(&mut d.app, &mut d.frame, &d.ctx, |n| {
            n.role() == egui::accesskit::Role::Button && n.label() == Some(title)
        });
        let Some(at) = at.last().copied() else {
            panic!("{title}: {:?}", d.names());
        };
        press(&mut d.app, &mut d.frame, &d.ctx, at);
        d.events(vec![left_button(at, false)]);
        d.idle();
    };
    pick(&mut d, "벌 이야기");
    assert_eq!(d.app.widget_card(), Some(id));
    assert!(d.shows("실행하면 결과가 여기에 나옵니다"));
    d.key(egui::Key::End, egui::Modifiers::NONE);
    d.write(" 왜 사라지나요?");
    assert_eq!(d.app.nodes[0].prompt, "벌은 왜 사라지나요?");
    d.enter();
    assert!(d.app.widget_busy(), "{}", d.app.widget.note);
    d.until("run", |app| !app.widget_busy());
    assert_eq!(d.app.nodes[0].output, "세 가지 까닭입니다.");
    assert!(d.app.widget.talks.is_empty());
    let sent = d.web.requests();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].text().contains("벌은 왜 사라지나요?"));
    d.app.undo();
    assert_eq!(d.app.nodes[0].prompt, "벌은");
    assert_eq!(d.app.nodes.len(), 2, "only the words were taken back");

    // One that cannot run says why here.
    pick(&mut d, "빈 노드");
    assert_eq!(d.app.widget_card(), Some(empty));
    d.app.run_widget();
    d.idle();
    assert!(d.app.widget.note.contains("프롬프트가 비어 있습니다"));
    let note = d.app.widget.note.clone();
    assert!(d.shows(&note));

    // The card gone, or another document in its place: a question of its own again.
    d.app.nodes.retain(|n| n.id != empty);
    d.idle();
    assert_eq!(d.app.widget_card(), None);
    d.app.widget.card = Some((d.app.extras.doc_id.clone(), id));
    assert_eq!(d.app.widget_card(), Some(id));
    d.app.extras.doc_id = "another".into();
    assert_eq!(d.app.widget_card(), None);
}

/// What only the big window can show is said here too: a text a card still waits for, and
/// what a person has to approve.
#[test]
fn what_a_card_waits_for_is_said_in_the_widget() {
    let mut d = Desk::widget(Provider::Claude);
    d.app
        .add_prompt_node("벌 이야기".into(), "요약: [여기에 메일 붙여넣기]".into());
    let id = d.app.nodes[0].id;
    d.app.nodes[0].provider = Some(Provider::Claude);
    d.app.widget.card = Some((d.app.extras.doc_id.clone(), id));
    d.app.run_widget();
    assert!(!d.app.widget_busy() && d.web.requests().is_empty());
    let note = d.app.widget.note.clone();
    assert!(note.contains("여기에 메일 붙여넣기"), "{note}");
    assert!(d.shows(&note));

    let (tx, _rx) = std::sync::mpsc::channel();
    let waits = (tx, "초안".to_string(), Vec::new());
    d.app.approvals.insert(id, waits);
    d.idle();
    let said = |d: &mut Desk| {
        let names = d.names();
        names.iter().filter(|n| n.ends_with("승인 대기 중")).count()
    };
    let both = said(&mut d);
    // The card on the canvas says it as well.
    d.app.close_widget();
    d.idle();
    assert_eq!(said(&mut d) + 1, both);
}

/// Pictures of the widget for a person to look at: `SYMPHONY_SHOTS=folder`.
#[test]
#[ignore = "writes pictures"]
fn shots_of_the_widget() {
    let dir = std::path::PathBuf::from(std::env::var("SYMPHONY_SHOTS").expect("SYMPHONY_SHOTS"));
    let only = std::env::var("SYMPHONY_SHOT").ok();
    use crate::theme::Theme::{Dark, Light};
    for (name, theme, lang) in [
        ("told_dark_ko", Dark, Lang::Ko),
        ("told_light_de", Light, Lang::De),
        ("card_light_ko", Light, Lang::Ko),
        ("empty_dark_ko", Dark, Lang::Ko),
    ] {
        if only.as_deref().is_some_and(|o| o != name) {
            continue;
        }
        let mut d = Desk::widget(Provider::Claude);
        d.app.config.theme = theme;
        d.app.config.lang = lang;
        if name.starts_with("told") {
            d.asked("벌이 사라지는 까닭은?");
            d.app.widget.talks[0].answer = "## 세 가지 까닭\n\n1. **살충제** — 신경을 다치게 합니다\n2. 서식지가 줄어듭니다\n3. 진드기와 바이러스\n\n| 까닭 | 비중 |\n|---|---|\n| 살충제 | 40% |\n| 서식지 | 35% |".into();
            d.asked("한 줄로 줄이면?");
            d.press(crate::i18n::t(lang, "이전 답"));
        }
        if name.starts_with("card") {
            d.app.add_prompt_node(
                "벌 이야기 요약".into(),
                "벌이 사라지는 까닭을 세 줄로 요약해 주세요".into(),
            );
            let n = &mut d.app.nodes[0];
            n.provider = Some(Provider::Claude);
            n.mode = NodeMode::Summarize;
            let id = n.id;
            d.app.widget.card = Some((d.app.extras.doc_id.clone(), id));
            run_node_to_end(&mut d.app, id);
        }
        d.app.status.clear();
        crate::theme::apply_meta_theme(&d.ctx, theme);
        crate::fonts::install(&d.ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1360.0, 860.0));
        let Desk {
            ctx, app, frame, ..
        } = &mut d;
        let img = snap_shot(ctx, screen, 1.0, 14, |ctx| app.update(ctx, frame));
        img.save(dir.join(format!("widget_{name}.png"))).unwrap();
    }
}
