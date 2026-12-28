//! 12-28: fewer modes and menu rows. Preset modes became sentences put in the prompt,
//! searching became a setting of a plain card, and many nodes at once are asked of the
//! assistant. What was made before runs as it did.
use super::autoweb1227::{SEARCHED, add, ask, desk};
use super::*;
use crate::assist::{Mark, Turn, read_reply};
use crate::i18n::Lang;
use crate::node::{NodeMode, WebUse};
use crate::speech::fake::{Fake, Reply};
use crate::store::Provider;
use crate::web::SearchProvider;

fn app() -> App {
    headless_app(&egui::Context::default()).0
}

fn node_json(title: &str, mode: &str) -> String {
    format!(r#"{{"title":"{title}","prompt":"{title} 하기","mode":"{mode}","inputs":[]}}"#)
}

/// Has the assistant say `json`, every card read whole.
fn told(app: &mut App, json: &str) -> u64 {
    app.assist_follow_doc();
    let sent = app.assist_context("", &[], &[], Provider::Claude).1;
    let id = 700 + app.assist.turns.len() as u64;
    app.assist.turns.push(Turn {
        id,
        ask: "부탁".into(),
        ..Turn::default()
    });
    app.take_reply(id, read_reply(json).unwrap(), sent);
    id
}

fn turn(app: &App, id: u64) -> &Turn {
    app.assist.turns.iter().find(|t| t.id == id).unwrap()
}

/// An AI that never answers in time: what is asked of it stays on its way.
fn online(app: &mut App) {
    app.config.provider = Provider::Meta;
    app.config.endpoint = "http://127.0.0.1:9/v1".into();
    app.config.model = "m".into();
    app.session_key = "test-key".into();
}

/// Set to always search, a card with a search API searches for its own short question and
/// answers in one call; for a longer one the AI is asked first what to look for.
#[test]
fn a_card_that_always_searches() {
    let mut d = desk();
    let id = add(&mut d, NodeMode::Normal, "벌은 무엇을 하나요?", &[]);
    d.app.nodes[0].web_use = WebUse::Always;
    run_node_to_end(&mut d.app, id);
    let sent = d.web.requests();
    let n = d.node(id).clone();
    assert_eq!(sent.len(), 1, "{}", n.output);
    assert!(sent[0].text().contains("시험 근거"));
    assert!(n.output.starts_with(SEARCHED) && n.output.contains("https://example.test/"));
    assert!(n.outside_output && n.last_fingerprint.is_none());

    d.app.nodes[0].prompt = "오늘 환율을 알려 줘.\n표로 정리하고 단위를 붙여 줘.".into();
    run_node_to_end(&mut d.app, id);
    let sent = d.web.requests();
    assert_eq!(sent.len(), 3, "{}", d.node(id).output);
    assert_eq!(d.node(id).last_usage.unwrap().calls, 2);
}

/// Off, nothing is said of a search, whatever is set up.
#[test]
fn a_card_that_never_searches() {
    let mut d = desk();
    let id = add(&mut d, NodeMode::Normal, "오늘 환율 알려줘", &[]);
    d.app.nodes[0].web_use = WebUse::Off;
    run_node_to_end(&mut d.app, id);
    let sent = d.web.requests();
    assert_eq!(sent.len(), 1);
    assert!(!sent[0].text().contains("Web search"));
    assert!(!d.node(id).outside_output);
}

/// Without a search API of its own: Claude's search is used, and DuckDuckGo for an AI that
/// has none.
#[test]
fn always_searching_needs_no_key() {
    if std::env::var("TAVILY_API_KEY").is_ok() {
        return;
    }
    let mut d = desk();
    d.app.config.tavily_key.clear();
    // With a search of its own the answer comes in one piece.
    d.web = Fake::start(|_| {
        let said = serde_json::json!({
            "content": [{"type": "text", "text": "벌은 꽃을 찾습니다."}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 10, "output_tokens": 5}
        });
        Reply::json(200, said)
    });
    let end = format!("{}/v1/messages", d.web.base);
    for p in &mut d.app.config.profiles {
        if p.provider == Provider::Claude {
            p.endpoint = end.clone();
        }
    }
    d.app.config.endpoint = end;
    let id = add(&mut d, NodeMode::Normal, "벌은 무엇을 하나요?", &[]);
    d.app.nodes[0].web_use = WebUse::Always;
    run_node_to_end(&mut d.app, id);
    let sent = d.web.requests();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].text().contains("web_search_2"), "its own search");
    let n = d.node(id);
    assert!(n.outside_output, "pages of the web are in it: {}", n.output);

    let cfg = &d.app.config;
    use crate::autoweb::{Way, settings_for, way};
    assert_eq!(way(cfg, Provider::Claude), Way::Own);
    assert_eq!(way(cfg, Provider::DeepSeek), Way::Free);
    assert_eq!(way(cfg, Provider::Mock), Way::None);
    let free = settings_for(Way::Free, cfg.clone());
    assert_eq!(free.search_provider, SearchProvider::DuckDuckGo);
}

/// A card set to rest on the web fails when the web cannot be searched: an answer without
/// it would pass for one with it.
#[test]
fn an_answer_that_must_be_searched_fails_without() {
    let mut d = desk();
    d.app.config.live_ai_block = "example.test".into();
    let id = add(&mut d, NodeMode::Normal, "벌은 무엇을 하나요?", &[]);
    d.app.nodes[0].web_use = WebUse::Always;
    run_node_to_end(&mut d.app, id);
    let out = &d.node(id).output;
    assert!(crate::node::is_failed_output(out), "{out}");
    assert!(out.contains("검색 결과가 없습니다"), "{out}");
    assert!(d.web.requests().is_empty(), "no answer was paid for");
}

/// It is asked before each of its answers, so none is reused or sent to the discount batch,
/// and its cost is guessed with the search.
#[test]
fn a_card_that_always_searches_is_counted_so() {
    let mut d = desk();
    let id = add(&mut d, NodeMode::Normal, "벌은 무엇을 하나요?", &[]);
    let plain = d.app.estimate_run(&[id]);
    assert!(d.app.nodes[0].reusable());
    d.app.nodes[0].web_use = WebUse::Always;
    let est = d.app.estimate_run(&[id]);
    assert!(!d.app.nodes[0].reusable() && d.app.nodes[0].brings_outside_text());
    assert_eq!((plain.searches, est.searches), (0, 1));
    assert!(est.nodes[0].usd > plain.nodes[0].usd);
}

/// Nor does the discount batch take it: nothing is searched there.
#[test]
fn a_card_that_always_searches_stays_out_of_the_discount_batch() {
    let mut d = desk();
    add(&mut d, NodeMode::Normal, "벌은 무엇을 하나요?", &[]);
    assert!(d.app.batchable(&d.app.nodes[0]), "control");
    d.app.nodes[0].web_use = WebUse::Always;
    assert!(!d.app.batchable(&d.app.nodes[0]));
}

/// The setting is part of what an answer was made from. Answers kept from before it existed
/// still count: without it a card's print is the one that 0.9.0 made.
#[test]
fn the_web_setting_is_in_the_fingerprint_when_it_is_set() {
    let mut a = app();
    a.config.provider = Provider::Claude;
    a.config.endpoint = "http://127.0.0.1:9/v1".into();
    a.config.model = "m".into();
    a.add_node("n".into(), "p".into(), true);
    let given = |a: &App| a.given_to(&a.nodes[0], false);
    let auto = given(&a);
    assert_eq!(
        auto,
        "992d9c930319e02a9f9215e40e5de1689c608014bd644671f43664eecc01492f"
    );
    a.nodes[0].web_use = WebUse::Off;
    assert_ne!(given(&a), auto);
}

/// Saved as before unless it is set, read back, and a word this version does not know is
/// the usual setting.
#[test]
fn the_web_setting_is_saved() {
    let mut a = app();
    a.add_node("n".into(), "p".into(), true);
    let text = serde_json::to_string(&a.nodes[0]).unwrap();
    assert!(!text.contains("web_use"));
    a.nodes[0].web_use = WebUse::Always;
    let text = serde_json::to_string(&a.nodes[0]).unwrap();
    let back: crate::node::PromptNode = serde_json::from_str(&text).unwrap();
    assert_eq!(back.web_use, WebUse::Always);
    let odd = text.replace("\"always\"", "\"sometimes\"");
    let back: crate::node::PromptNode = serde_json::from_str(&odd).unwrap();
    assert_eq!(back.web_use, WebUse::Auto);
}

/// A card of a mode that left the list runs as it did, sentence and all.
#[test]
fn an_old_card_runs_as_it_did() {
    let mut d = desk();
    let (n, sent) = ask(&mut d, NodeMode::Summarize, "긴 글");
    let preset = NodeMode::Summarize.system_preset_in(Lang::Ko).unwrap();
    let body: serde_json::Value = serde_json::from_str(&sent[0].text()).unwrap();
    assert!(
        body["system"]
            .to_string()
            .contains(&preset.chars().take(20).collect::<String>())
    );
    assert_eq!(n.mode, NodeMode::Summarize);
}

/// A plan that uses the old words (a saved one, or a model that knows them) makes plain
/// cards that do the same, and what is looked at first is what is made.
#[test]
fn a_plan_makes_cards_of_the_list() {
    let mut a = app();
    let nodes: Vec<String> = [("요약", "summarize"), ("조사", "web_answer")]
        .iter()
        .chain(&[("찾기", "ai_search"), ("그대로", "normal")])
        .map(|(title, mode)| node_json(title, mode))
        .collect();
    a.load_blueprint_json(
        "옛 계획",
        &format!(r#"{{"title":"t","nodes":[{}]}}"#, nodes.join(",")),
    );
    let short = NodeMode::Summarize.system_preset_in(Lang::Ko).unwrap();
    let shown = &a.blueprint_preview.as_ref().unwrap().plan.nodes;
    assert_eq!(shown[0].mode, NodeMode::Normal);
    assert_eq!(shown[0].prompt, format!("{short}\n\n요약 하기"));
    let before: Vec<String> = shown.iter().map(|n| n.prompt.clone()).collect();
    assert_eq!(a.add_blueprint_preview(), 4);
    let made: Vec<_> = a.nodes.iter().map(|n| (n.mode, n.web_use)).collect();
    assert_eq!(
        made,
        [
            (NodeMode::Normal, WebUse::Auto),
            (NodeMode::Normal, WebUse::Always),
            (NodeMode::Normal, WebUse::Always),
            (NodeMode::Normal, WebUse::Auto),
        ]
    );
    let after: Vec<String> = a.nodes.iter().map(|n| n.prompt.clone()).collect();
    assert_eq!(after, before);
}

/// The assistant's edits speak the same words: a mode that left the list becomes what it is
/// now, "normal" takes the search off, and the search can be set by itself.
#[test]
fn the_assistant_sets_the_search() {
    let mut a = app();
    a.add_node("조사".into(), "환율".into(), true);
    let edit = |field: &str, value: &str| {
        format!(
            r#"{{"answer":"a","edits":[{{"node":1,"field":"{field}","find":"","value":"{value}"}}]}}"#
        )
    };
    told(&mut a, &edit("mode", "web_answer"));
    assert_eq!(a.nodes[0].mode, NodeMode::Normal);
    assert_eq!(a.nodes[0].web_use, WebUse::Always);
    assert_eq!(crate::blueprint::mode_name_of(&a.nodes[0]), "web_answer");
    let listed = a.assist_context("", &[], &[], Provider::Claude).0;
    let listed: String = listed.iter().map(|b| b.text.as_str()).collect();
    assert!(listed.contains("| 조사 | web_answer |"), "{listed}");
    let id = told(&mut a, &edit("mode", "normal"));
    assert_eq!(a.nodes[0].web_use, WebUse::Auto);
    assert!(turn(&a, id).did[0].text.contains("웹 검색"));
    told(&mut a, &edit("web_search", "off"));
    assert_eq!(a.nodes[0].web_use, WebUse::Off);
    // An old card of the searching mode is a plain one when its search is set.
    a.nodes[0].mode = NodeMode::AiSearch;
    told(&mut a, &edit("web_search", "auto"));
    assert_eq!(a.nodes[0].mode, NodeMode::Normal);
    assert_eq!(a.nodes[0].web_use, WebUse::Auto);
    // One that makes no text for a prompt has no such setting.
    a.nodes[0].mode = NodeMode::Python;
    let id = told(&mut a, &edit("web_search", "always"));
    assert_eq!(a.nodes[0].web_use, WebUse::Auto);
    assert!(turn(&a, id).did.is_empty() && !turn(&a, id).notes.is_empty());
}

/// Every node an answer writes is made: the thirteenth was cut off.
#[test]
fn an_answer_with_many_nodes_is_made_whole() {
    let mut a = app();
    let nodes: Vec<String> = (0..20)
        .map(|i| node_json(&format!("단계{i}"), "normal"))
        .collect();
    let json = format!(r#"{{"answer":"a","nodes":[{}]}}"#, nodes.join(","));
    told(&mut a, &json);
    assert_eq!(a.nodes.len(), 20);
}

/// A plan of no more nodes than the answer writes itself is not made on top of them.
#[test]
fn a_plan_of_what_is_written_already_is_not_made() {
    let mut a = app();
    online(&mut a);
    let json = format!(
        r#"{{"answer":"a","nodes":[{},{}],"build":{{"count":2,"what":"둘"}}}}"#,
        node_json("하나", "normal"),
        node_json("둘", "normal")
    );
    told(&mut a, &json);
    assert!(a.blueprint_job.is_none());
    assert_eq!(a.nodes.len(), 2);
}

/// A card of an earlier mode, written once more around what an answer adds, is that card
/// also by the word that took its mode's place.
#[test]
fn an_old_card_is_known_by_its_new_mode() {
    for (mode, word) in [
        (NodeMode::Summarize, "normal"),
        (NodeMode::Summarize, "summarize"),
        (NodeMode::AiSearch, "web_answer"),
    ] {
        let mut a = app();
        a.add_node("앞".into(), "앞 하기".into(), true);
        a.nodes[0].mode = mode;
        let json = format!(
            r#"{{"answer":"a","nodes":[{},{{"title":"끝","prompt":"p","mode":"normal","inputs":[0]}}]}}"#,
            node_json("앞", word)
        );
        told(&mut a, &json);
        assert_eq!(a.nodes.len(), 2, "{word}");
        assert_eq!(a.nodes[1].inputs, [1], "{word}");
        assert_eq!(a.nodes[0].mode, mode);
    }
}

/// More than an answer holds is made as a plan, in parts, by the AI the assistant talks to.
/// The canvas is not touched before the person adds it.
#[test]
fn many_nodes_are_made_as_a_plan() {
    let mut a = app();
    online(&mut a);
    a.add_node("있던 것".into(), "p".into(), true);
    let json = r#"{"answer":"a","nodes":[{"title":"x","prompt":"p","mode":"normal","inputs":[]}],
        "build":{"count":40,"what":"한국사 40장"}}"#;
    let id = told(&mut a, json);
    let batch = a.blueprint_batch.as_ref().expect("made in parts");
    assert_eq!((batch.total, batch.desc.as_str()), (40, "한국사 40장"));
    assert_eq!(a.blueprint_ai, Some((Provider::Meta, "m".to_string())));
    assert!(a.blueprint_job.is_some() && a.blueprint_open);
    assert_eq!(a.nodes.len(), 1);
    let t = turn(&a, id);
    assert_eq!((t.did.len(), t.did[0].mark), (1, Mark::Added));
    assert!(t.did[0].text.contains("40") && t.notes[0].contains("샘플·보관함"));

    // A second one waits its turn, and says so.
    let id = told(
        &mut a,
        r#"{"answer":"a","build":{"count":30,"what":"다른 것"}}"#,
    );
    assert_eq!(a.blueprint_batch.as_ref().unwrap().total, 40);
    assert!(turn(&a, id).did.is_empty() && turn(&a, id).notes.len() == 1);
    // Nothing asked for is nothing made.
    a.cancel_blueprint();
    for empty in [r#"{"count":0,"what":""}"#, r#"{"count":5,"what":" "}"#] {
        told(&mut a, &format!(r#"{{"answer":"a","build":{empty}}}"#));
        assert!(a.blueprint_job.is_none());
    }
}

/// A plan joins the cards the assistant names and no other: told of the whole canvas, a
/// model tied every new node to a card that had nothing to do with them.
#[test]
fn a_plan_joins_only_the_cards_it_is_told_to() {
    let mut a = app();
    online(&mut a);
    for i in 0..3 {
        a.add_node(format!("카드{i}"), "p".into(), true);
    }
    a.selected = [1].into();
    for (joins, seen) in [("[]", vec![]), ("[2, 99]", vec![2])] {
        let json =
            format!(r#"{{"answer":"a","build":{{"count":40,"joins":{joins},"what":"많이"}}}}"#);
        told(&mut a, &json);
        let batch = a.blueprint_batch.as_ref().unwrap();
        let ids: Vec<usize> = batch.env.existing.iter().map(|e| e.id).collect();
        assert_eq!(ids, seen);
        assert_eq!(
            batch.system.contains("already has these nodes"),
            !seen.is_empty()
        );
        a.cancel_blueprint();
    }
}

/// A plan opened after one the assistant made does not join the cards by numbers it brings
/// along, nor goes on with the assistant's AI.
#[test]
fn an_opened_plan_stands_alone() {
    let mut a = app();
    online(&mut a);
    a.add_node("있던 것".into(), "p".into(), true);
    told(
        &mut a,
        r#"{"answer":"a","build":{"count":40,"joins":[1],"what":"많이"}}"#,
    );
    a.cancel_blueprint();
    a.load_blueprint_json(
        "옛 계획",
        r#"{"title":"t","nodes":[{"title":"n","prompt":"p","mode":"normal","inputs":[],"existing_inputs":[1]}]}"#,
    );
    let plan = &a.blueprint_preview.as_ref().unwrap().plan;
    assert!(plan.nodes[0].existing_inputs.is_empty());
    assert!(a.blueprint_ai.is_none());
}

/// A very long plan, and any with "apply at once" off, waits for the person's word.
#[test]
fn a_long_plan_waits_for_the_person() {
    for (count, apply) in [(100, true), (20, false)] {
        let mut a = app();
        online(&mut a);
        a.config.assist.apply = apply;
        let json = format!(r#"{{"answer":"a","build":{{"count":{count},"what":"많이"}}}}"#);
        let id = told(&mut a, &json);
        assert!(a.blueprint_job.is_none(), "{count}");
        let held = turn(&a, id).review.as_ref().expect("held");
        assert!(held.shown[0].text.contains(&count.to_string()));
        a.settle_review(id, true);
        assert_eq!(a.blueprint_batch.as_ref().unwrap().total, count);
    }
}

/// The demo makes no plan, and the assistant says why.
#[test]
fn the_demo_makes_no_plan() {
    let mut a = app();
    let id = told(
        &mut a,
        r#"{"answer":"a","build":{"count":20,"what":"많이"}}"#,
    );
    assert!(a.blueprint_job.is_none());
    assert!(turn(&a, id).notes[0].contains("데모(Mock)"));
}

/// New nodes that wait can be looked at as a plan, left out one by one, and added.
#[test]
fn held_nodes_open_as_a_plan() {
    let mut a = app();
    a.config.assist.apply = false;
    let json = format!(
        r#"{{"answer":"a","title":"흐름","nodes":[{},{}]}}"#,
        node_json("하나", "normal"),
        node_json("둘", "web_answer")
    );
    let id = told(&mut a, &json);
    assert!(turn(&a, id).review.as_ref().unwrap().reply.only_adds());
    a.review_as_plan(id);
    assert!(turn(&a, id).review.is_none() && a.nodes.is_empty());
    let preview = a.blueprint_preview.as_mut().expect("opened");
    assert_eq!(preview.plan.nodes.len(), 2);
    preview.keep[0] = false;
    assert_eq!(a.add_blueprint_preview(), 1);
    assert_eq!(a.nodes[0].title, "둘");
    assert_eq!(a.nodes[0].web_use, WebUse::Always);

    // With a change to a card as well it is no plan: that would be lost.
    let json = format!(
        r#"{{"answer":"a","nodes":[{}],"edits":[{{"node":1,"field":"title","find":"","value":"셋"}}]}}"#,
        node_json("넷", "normal")
    );
    let id = told(&mut a, &json);
    a.review_as_plan(id);
    assert!(turn(&a, id).review.is_some() && a.blueprint_preview.is_none());
}

/// A card's list of modes holds what it does, and no longer how one asks for it: the
/// sentence of a mode goes into the prompt from its own list, on the card.
#[test]
fn a_phrase_is_put_in_from_the_card() {
    let mut a = app();
    a.add_node("n".into(), "회의록".into(), true);
    let short = NodeMode::Summarize.system_preset_in(Lang::Ko).unwrap();
    a.pick_phrase(1, crate::phrases::Pick::Ready(NodeMode::Summarize));
    assert_eq!(a.nodes[0].prompt, format!("{short}\n\n회의록"));
    assert_eq!(a.nodes[0].mode, NodeMode::Normal);
    a.undo();
    assert_eq!(a.nodes[0].prompt, "회의록");
    // The person's own: kept from a prompt, and put in like the others.
    a.pick_phrase(1, crate::phrases::Pick::Keep);
    assert_eq!(a.config.presets.len(), 1);
    a.nodes[0].prompt = "다른 글".into();
    a.pick_phrase(1, crate::phrases::Pick::Mine(0));
    assert_eq!(a.nodes[0].prompt, "회의록\n\n다른 글");
}

/// The window has the samples, the saved plans and the two ways to make more, and no box to
/// describe a plan in.
#[test]
fn the_window_of_samples_and_plans() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.run_command(crate::commands::Cmd::Blueprint, false);
    assert!(app.blueprint_open);
    for _ in 0..5 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    let mut has = |app: &mut App, name: &str| {
        any_widget(app, &mut frame, &ctx, |n| n.label() == Some(name)).is_some()
    };
    assert!(has(&mut app, "AI와 대화로 만들기"));
    assert!(has(&mut app, "녹음으로 문서 만들기"));
    assert!(has(&mut app, crate::samples::BUILTIN[0].name));
    assert!(!has(&mut app, "계획 만들기"));
    // What is said of a plan on its way is not wiped by opening the window again.
    online(&mut app);
    let build = crate::assist::Build {
        count: 40,
        joins: Vec::new(),
        what: "많이".into(),
    };
    app.build_plan(&build, (Provider::Meta, "m".into()))
        .unwrap();
    let said = app.blueprint_status.clone();
    assert!(said.contains("0/40"), "{said}");
    app.open_library();
    assert_eq!(app.blueprint_status, said);
}

/// A plan of more nodes than one request holds, made to the end by a model of this PC and
/// put on the canvas: `SYMPHONY_LIVE_MODEL=gemma4:e4b`, with Ollama running.
#[test]
#[ignore = "asks a model of this PC"]
fn a_real_model_makes_many_nodes() {
    let model = std::env::var("SYMPHONY_LIVE_MODEL").expect("SYMPHONY_LIVE_MODEL");
    let mut a = app();
    a.add_node("머리말".into(), "한국사를 소개하는 글".into(), true);
    let ai = (Provider::Local, model);
    let build = crate::assist::Build {
        count: 14,
        joins: Vec::new(),
        what: "한국사를 시대 순서로 하나씩 설명하는 카드".into(),
    };
    a.build_plan(&build, ai).unwrap();
    let from = std::time::Instant::now();
    while a.blueprint_job.is_some() {
        assert!(from.elapsed().as_secs() < 500, "{}", a.blueprint_status);
        std::thread::sleep(std::time::Duration::from_millis(50));
        a.poll_jobs();
    }
    println!(
        "{:.0}s {}",
        from.elapsed().as_secs_f32(),
        a.blueprint_status
    );
    assert!(a.blueprint_preview.is_some(), "{}", a.blueprint_status);
    println!("added {}", a.add_blueprint_preview());
    for n in &a.nodes {
        let prompt = crate::assist::one_line(&n.prompt, 90);
        println!(
            "[{}] {} {:?} {:?}: {prompt}",
            n.id, n.title, n.mode, n.inputs
        );
        assert!(NodeMode::PICK.contains(&n.mode), "{:?}", n.mode);
    }
    assert_eq!(a.nodes.len(), 15);
    assert!(a.nodes[0].inputs.is_empty(), "the card that was there");
    assert!(a.nodes[1..].iter().all(|n| !n.inputs.contains(&1)));
}

/// Pictures of what changed, to look at: `SYMPHONY_SHOTS=folder`.
#[test]
#[ignore = "writes pictures"]
fn shots_of_fewer_modes() {
    let dir = std::path::PathBuf::from(std::env::var("SYMPHONY_SHOTS").expect("SYMPHONY_SHOTS"));
    use crate::theme::Theme::{Dark, Light};
    for (name, theme, lang) in [
        ("card", Light, Lang::Ko),
        ("card_de", Dark, Lang::De),
        ("phrases", Light, Lang::Ko),
        ("old", Dark, Lang::Ko),
        ("knowledge", Light, Lang::Ko),
        ("library", Light, Lang::Ko),
        ("held", Dark, Lang::Ko),
        ("menu", Light, Lang::Ko),
    ] {
        let ctx = egui::Context::default();
        let (mut app, mut frame) = headless_app(&ctx);
        app.config.theme = theme;
        app.config.lang = lang;
        app.add_node("조사".into(), "오늘 환율을 표로 정리해 줘.".into(), true);
        app.nodes[0].pos = [330.0, 90.0];
        app.selected = [1].into();
        app.results_open = true;
        app.results_tab = crate::rightpage::RightPage::Node;
        match name {
            "card_de" => app.nodes[0].web_use = WebUse::Always,
            "old" => app.nodes[0].mode = NodeMode::Summarize,
            "knowledge" => app.nodes[0].mode = NodeMode::KnowledgeAnswer,
            "library" => app.open_library(),
            "menu" => app.menu_page = Some(crate::menupage::MenuPage::Node),
            "held" => {
                app.config.assist.apply = false;
                app.open_assist();
                let json = format!(
                    r#"{{"answer":"노드 둘을 만듭니다.","title":"흐름","nodes":[{},{}]}}"#,
                    node_json("하나", "normal"),
                    node_json("둘", "web_answer")
                );
                told(&mut app, &json);
            }
            _ => {}
        }
        for _ in 0..6 {
            run_frame(&mut app, &mut frame, &ctx, vec![]);
        }
        if name == "phrases" {
            click_named(&mut app, &mut frame, &ctx, "+ 문구 넣기");
        }
        // Now and not before: the picture starts from a fresh atlas of letters.
        crate::theme::apply_meta_theme(&ctx, theme);
        crate::fonts::install(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1360.0, 860.0));
        let img = snap_shot(&ctx, screen, 1.0, 10, |ctx| app.update(ctx, &mut frame));
        img.save(dir.join(format!("merge_{name}.png"))).unwrap();
    }
}
