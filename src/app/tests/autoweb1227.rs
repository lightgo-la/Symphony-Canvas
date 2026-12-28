//! 12-27: a prompt whose answer needs the web has it searched by itself, once a search API
//! with a key is set up; and Ctrl+Enter in the desktop widget. The AI is a server that asks
//! for a search when "환율" is asked for and has not been searched yet.
use super::webvideo1226::Desk;
use super::*;
use crate::i18n::Lang;
use crate::node::{NodeMode, PromptNode};
use crate::speech::fake::{Fake, Reply, Req};
use crate::store::Provider;
use crate::web::SearchProvider;
use serde_json::json;

pub(super) const SEARCHED: &str = "1달러는 1,480원입니다 [1].";
const KNOWN: &str = "벌은 꽃을 찾습니다.";

fn claude_says(pieces: &[&str]) -> Reply {
    let mut events = vec![
        json!({"type":"message_start","message":{"usage":{"input_tokens":100,"output_tokens":1}}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
    ];
    events.extend(pieces.iter().map(
        |p| json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":p}}),
    ));
    events.extend([
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":10}}),
        json!({"type":"message_stop"}),
    ]);
    let events: Vec<String> = events.iter().map(ToString::to_string).collect();
    Reply::sse(&events.iter().map(String::as_str).collect::<Vec<_>>())
}

fn ai() -> Fake {
    Fake::start(|r| {
        let body = r.text();
        if body.contains("시험 근거") {
            claude_says(&[SEARCHED])
        } else if body.contains("환율") && body.contains("<<WEB_SEARCH:") {
            claude_says(&["<<WEB", "_SEARCH: 원 달러 환율 | USD KRW ", "today>>"])
        } else {
            claude_says(&[KNOWN])
        }
    })
}

/// An app on Claude with a Tavily key.
pub(super) fn desk() -> Desk {
    let mut d = Desk::with_ais(&[Provider::Claude]);
    d.web = ai();
    let end = format!("{}/v1/messages", d.web.base);
    for p in &mut d.app.config.profiles {
        if p.provider == Provider::Claude {
            p.endpoint = end.clone();
        }
    }
    d.app.config.provider = Provider::Claude;
    d.app.config.endpoint = end;
    d.app.config.model = "claude-haiku-5-5".into();
    d.app.session_key = "K".into();
    d.app.config.search_provider = SearchProvider::Tavily;
    d.app.config.tavily_key = "tvly-test".into();
    d.app.config.widget.provider = Some(Provider::Claude);
    d
}

pub(super) fn add(d: &mut Desk, mode: NodeMode, prompt: &str, inputs: &[usize]) -> usize {
    d.app.add_node("물음".into(), prompt.into(), false);
    let n = d.app.nodes.last_mut().unwrap();
    n.mode = mode;
    n.inputs = inputs.to_vec();
    n.id
}

pub(super) fn ask(d: &mut Desk, mode: NodeMode, prompt: &str) -> (PromptNode, Vec<Req>) {
    let id = add(d, mode, prompt, &[]);
    let before = d.web.requests().len();
    run_node_to_end(&mut d.app, id);
    (d.node(id).clone(), d.web.requests().split_off(before))
}

/// What needs the web is searched for and answered with its sources; both calls are on the
/// bill, and the answer counts as outside text. What does not is one call, as before.
#[test]
fn a_prompt_that_needs_the_web_is_searched() {
    let mut d = desk();
    let (n, sent) = ask(&mut d, NodeMode::Normal, "오늘 환율 알려줘");
    assert_eq!(sent.len(), 2, "{}", n.output);
    // "원 달러 환율" and "USD KRW today", each with its made-up page.
    assert_eq!(
        n.output,
        format!("{SEARCHED}\n\n출처:\n1. 시험 출처 — https://example.test/17")
    );
    let first = sent[0].text();
    let day = chrono::Local::now().format("%Y-%m-%d").to_string();
    assert!(first.contains(&day), "it is told the day");
    assert!(!first.contains("시험 근거"));
    let again = sent[1].text();
    assert!(again.contains("USD KRW today 시험 근거") && again.contains("오늘 환율 알려줘"));
    let used = n.last_usage.unwrap();
    assert_eq!((used.input, used.output, used.calls), (200, 20, 2));
    assert!(n.outside_output && n.last_fingerprint.is_none());

    let (n, sent) = ask(&mut d, NodeMode::Normal, "벌은 무엇을 하나요?");
    assert_eq!((sent.len(), n.output.as_str()), (1, KNOWN));
    assert!(!n.outside_output && n.last_fingerprint.is_some());
}

/// Nothing is said of a search without a key, with the free page reader, switched off, or in
/// a mode that only works on the text it is given.
#[test]
fn without_a_search_api_nothing_changes() {
    type Set = fn(&mut App);
    let set: [(&str, Set); 3] = [
        ("off", |a| a.config.auto_web = false),
        ("no key", |a| a.config.tavily_key.clear()),
        ("free", |a| {
            a.config.search_provider = SearchProvider::DuckDuckGo
        }),
    ];
    for (what, set) in set {
        let mut d = desk();
        set(&mut d.app);
        if what == "no key" && std::env::var("TAVILY_API_KEY").is_ok() {
            continue;
        }
        let (n, sent) = ask(&mut d, NodeMode::Normal, "오늘 환율 알려줘");
        assert_eq!((sent.len(), n.output.as_str()), (1, KNOWN), "{what}");
        assert!(!sent[0].text().contains("Web search"), "{what}");
    }
    let mut d = desk();
    for mode in [NodeMode::Summarize, NodeMode::TranslateEn, NodeMode::Title] {
        let (_, sent) = ask(&mut d, mode, "오늘 환율 알려줘");
        assert_eq!(sent.len(), 1, "{mode:?}");
        assert!(!sent[0].text().contains("Web search"), "{mode:?}");
    }
    let (_, sent) = ask(&mut d, NodeMode::Table, "오늘 환율 알려줘");
    assert_eq!(sent.len(), 2, "a table of today's rates");
}

/// A search that finds nothing does not lose the answer: it is given without one, and says so.
#[test]
fn a_failed_search_is_told() {
    let mut d = desk();
    d.app.config.live_ai_block = "example.test".into();
    let (n, sent) = ask(&mut d, NodeMode::Normal, "오늘 환율 알려줘");
    assert_eq!(sent.len(), 2);
    assert!(sent[1].text().contains("web search was tried"));
    assert_eq!(
        n.output,
        format!("{KNOWN}\n\n⚠ 웹 검색을 하지 못해 검색 없이 답했습니다: 검색 결과가 없습니다")
    );
    assert!(!n.outside_output);
    assert_eq!(n.last_usage.unwrap().calls, 2);
}

/// Pages of the web are outside text: a step after them that sends or runs something waits
/// for a person. An answer that was not searched is not held, nor one asked again without.
#[test]
fn a_searched_answer_is_outside_text() {
    let mut d = desk();
    let id = add(&mut d, NodeMode::Normal, "오늘 환율 알려줘", &[]);
    let code = add(&mut d, NodeMode::Python, "print(1)", &[id]);
    run_node_to_end(&mut d.app, id);
    assert!(matches!(
        d.app.hold_reason(code),
        Some(crate::runctl::Hold::Outside(_))
    ));
    d.app.nodes[0].prompt = "벌은 무엇을 하나요?".into();
    run_node_to_end(&mut d.app, id);
    assert!(d.app.hold_reason(code).is_none());
}

/// An unchanged prompt is answered again when its answer stood on the web of that moment.
#[test]
fn a_searched_answer_is_not_reused() {
    let mut d = desk();
    d.app.config.reuse_unchanged = true;
    let web = add(&mut d, NodeMode::Normal, "오늘 환율 알려줘", &[]);
    let plain = add(&mut d, NodeMode::Normal, "벌은 무엇을 하나요?", &[]);
    for n in &mut d.app.nodes {
        n.enabled = true;
    }
    let mut sent = Vec::new();
    for _ in 0..2 {
        let before = d.web.requests().len();
        d.app.run_command(crate::commands::Cmd::RunAll, false);
        let end = std::time::Instant::now() + Duration::from_secs(60);
        while d.app.batch.is_active() || !d.app.pending.is_empty() {
            assert!(std::time::Instant::now() < end, "it hangs");
            std::thread::sleep(Duration::from_millis(10));
            d.app.poll_jobs();
        }
        sent.push(d.web.requests().len() - before);
    }
    assert_eq!(sent, [3, 2]);
    assert!(!d.node(web).reused && d.node(plain).reused);
}

/// A run whose budget has no room for a second call is answered as before.
#[test]
fn a_small_budget_leaves_the_search_out() {
    let mut d = desk();
    d.app.config.budget_tokens = 4_000;
    let (n, sent) = ask(&mut d, NodeMode::Normal, "오늘 환율 알려줘");
    assert_eq!((sent.len(), n.output.as_str()), (1, KNOWN));
    d.app.config.budget_tokens = 40_000;
    let (_, sent) = ask(&mut d, NodeMode::Normal, "오늘 환율 알려줘");
    assert_eq!(sent.len(), 2);
}

/// A value from outside (a webhook, an MCP caller) in the prompt would go to the search
/// service unseen, so such a prompt is answered without a search, until the person trusts
/// what comes into the node.
#[test]
fn a_callers_values_are_not_searched_for() {
    let mut d = desk();
    let id = add(&mut d, NodeMode::Normal, "오늘 {{var.what}} 알려줘", &[]);
    d.app.runctl.vars_override = Some(vec![crate::store::RunVar {
        name: "what".into(),
        value: "환율".into(),
    }]);
    let sent = |d: &mut Desk| {
        let before = d.web.requests().len();
        run_node_to_end(&mut d.app, id);
        d.web.requests().split_off(before)
    };
    let one = sent(&mut d);
    assert_eq!((one.len(), d.node(id).output.as_str()), (1, KNOWN));
    assert!(one[0].text().contains("오늘 환율 알려줘") && !one[0].text().contains("Web search"));
    d.app.nodes[0].trust_inputs = true;
    assert_eq!(sent(&mut d).len(), 2, "trusted");
    d.app.nodes[0].trust_inputs = false;
    d.app.config.outside_text_gate = false;
    assert_eq!(sent(&mut d).len(), 2, "the gate is off");
}

/// The rest of a cut answer is the rest of that answer: no search in the middle of it.
#[test]
fn the_rest_of_an_answer_is_not_searched_for() {
    let mut d = desk();
    let id = add(&mut d, NodeMode::Normal, "오늘 환율 알려줘", &[]);
    d.app.nodes[0].output = "오늘 환율은 이렇습니다. 먼저".into();
    d.app.nodes[0].last_usage = Some(crate::llm::Usage {
        cut: 1,
        ..Default::default()
    });
    d.app.write_on(id);
    assert!(d.app.write_on.contains_key(&id), "{}", d.app.status);
    d.until("written on", |app| app.write_on.is_empty());
    let sent = d.web.requests();
    assert_eq!(sent.len(), 1);
    assert!(!sent[0].text().contains("Web search"));
    let text = &d.node(id).output;
    assert!(
        text.starts_with("오늘 환율은") && text.ends_with(KNOWN),
        "{text}"
    );
}

/// The widget searches as a card does, and a card made of its answer carries the mark.
#[test]
fn the_widget_searches_too() {
    let mut d = desk();
    d.app.run_command(crate::commands::Cmd::Widget, true);
    d.idle();
    d.asked("오늘 환율 알려줘");
    let talk = d.app.widget.talks[0].clone();
    assert!(talk.answer.starts_with(SEARCHED), "{}", talk.answer);
    assert!(talk.answer.contains("https://example.test/"));
    assert_eq!(talk.usage.unwrap().calls, 2);
    d.app.keep_widget_talk(talk.id);
    assert!(d.app.nodes.last().unwrap().outside_output);
    // What goes on from it rests on the web too, asked about with a press or in words.
    d.app.config.auto_web = false;
    d.asked("그래서요?");
    let talk = d.app.widget.talks[1].clone();
    d.app.keep_widget_talk(talk.id);
    assert!(d.app.nodes.last().unwrap().outside_output);
    d.app.new_widget_talk();
    d.app.widget.shown = 0;
    let eli5 = crate::phrases::Pick::Ready(NodeMode::Eli5);
    d.app.quick_widget(crate::widgettalk::Quick::Phrase(eli5));
    d.until("answered", |app| !app.widget_asks());
    let talk = d.app.widget.talks[2].clone();
    assert!(
        !talk.answer.contains("출처"),
        "not searched: {}",
        talk.answer
    );
    d.app.keep_widget_talk(talk.id);
    assert!(d.app.nodes.last().unwrap().outside_output);

    d.app.config.auto_web = true;
    d.app.new_widget_talk();
    d.asked("벌은 무엇을 하나요?");
    let talk = d.app.widget.talks[3].clone();
    assert_eq!(talk.answer, KNOWN);
    d.app.keep_widget_talk(talk.id);
    assert!(!d.app.nodes.last().unwrap().outside_output);
}

/// Its switch is in the settings with the search API, usable once one with a key is picked.
#[test]
fn the_switch_is_in_the_settings() {
    let mut d = desk();
    let name = "답에 최신 정보가 필요하면 자동으로 웹 검색";
    d.app
        .open_settings_for(&[crate::ahead::Need::Search(SearchProvider::Tavily)]);
    d.idle();
    assert!(d.app.config.auto_web && d.shows(name));
    d.press(name);
    assert!(!d.app.config.auto_web);
    d.app.config.search_provider = SearchProvider::DuckDuckGo;
    d.idle();
    d.press(name);
    assert!(!d.app.config.auto_web, "nothing to switch without a key");
    // Settings written before it had one: on.
    let old: crate::store::AppConfig = serde_json::from_str("{}").unwrap();
    assert!(old.auto_web);
}

/// Ctrl+Enter runs what is in the widget's box, as Enter does; with Shift it is neither.
#[test]
fn ctrl_enter_runs_the_widget() {
    let mut d = desk();
    d.app.run_command(crate::commands::Cmd::Widget, true);
    d.idle();
    d.write("벌은 무엇을 하나요?");
    let ctrl_shift = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
    d.key(egui::Key::Enter, ctrl_shift);
    d.idle();
    assert!(!d.app.widget_asks());
    d.key(egui::Key::Enter, egui::Modifiers::COMMAND);
    d.key(egui::Key::A, egui::Modifiers::NONE);
    assert!(d.app.widget_asks(), "{}", d.app.widget.note);
    d.until("answered", |app| !app.widget_asks());
    assert_eq!(d.app.widget.talks.len(), 1);
    assert_eq!(d.app.widget.talks[0].ask, "벌은 무엇을 하나요?");
    assert!(d.app.widget.draft.is_empty() && !d.app.batch.is_active());
    // Nothing in the box: nothing is asked.
    d.key(egui::Key::Enter, egui::Modifiers::COMMAND);
    d.idle();
    assert!(!d.app.widget_asks() && d.app.widget.talks.len() == 1);

    // A card picked there runs with it too.
    let id = add(&mut d, NodeMode::Normal, "벌은 무엇을 하나요?", &[]);
    d.app.widget.card = Some((d.app.extras.doc_id.clone(), id));
    d.idle();
    let field = egui::Id::unique(("widget-input", Some(id)));
    d.ctx.memory_mut(|m| m.request_focus(field));
    d.idle();
    d.key(egui::Key::Enter, egui::Modifiers::COMMAND);
    d.key(egui::Key::A, egui::Modifiers::NONE);
    assert!(d.app.pending.contains_key(&id), "{}", d.app.status);
    d.until("answered", |app| app.pending.is_empty());
    assert_eq!(d.node(id).output, KNOWN);
}

/// The widget names its own keys: the canvas's of the same name are the person's to change.
#[test]
fn the_widget_names_its_own_keys() {
    let mut d = desk();
    d.app.run_command(crate::commands::Cmd::Widget, true);
    d.idle();
    let hint = "Enter·Ctrl+Enter 실행 · Shift+Enter 줄 바꿈";
    assert!(d.shows(hint), "{:?}", d.names());
    d.app.config.keymap.insert("run-all".into(), "F2".into());
    d.app
        .config
        .keymap
        .insert("run-selected".into(), "F3".into());
    d.idle();
    assert_eq!(
        crate::i18n::t(Lang::Ko, "단축키: Ctrl+Enter"),
        "단축키: F2",
        "control"
    );
    assert!(d.shows(hint), "{:?}", d.names());
}

/// Pictures of a searched answer and of the settings to look at: `SYMPHONY_SHOTS=folder`.
#[test]
#[ignore = "writes pictures"]
fn shots_of_the_search() {
    let dir = std::path::PathBuf::from(std::env::var("SYMPHONY_SHOTS").expect("SYMPHONY_SHOTS"));
    use crate::theme::Theme::{Dark, Light};
    for (name, theme, lang) in [
        ("widget_ko", Dark, Lang::Ko),
        ("settings_ko", Light, Lang::Ko),
        ("settings_de", Dark, Lang::De),
    ] {
        let mut d = desk();
        d.app.config.theme = theme;
        d.app.config.lang = lang;
        if name.starts_with("widget") {
            d.app.run_command(crate::commands::Cmd::Widget, true);
            d.idle();
            d.asked("오늘 환율 알려줘");
        } else {
            let need = crate::ahead::Need::Search(SearchProvider::Tavily);
            d.app.open_settings_for(&[need]);
            d.idle();
        }
        d.app.status.clear();
        crate::theme::apply_meta_theme(&d.ctx, theme);
        crate::fonts::install(&d.ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1360.0, 860.0));
        let Desk {
            ctx, app, frame, ..
        } = &mut d;
        let img = snap_shot(ctx, screen, 1.0, 14, |ctx| app.update(ctx, frame));
        img.save(dir.join(format!("autoweb_{name}.png"))).unwrap();
    }
}
