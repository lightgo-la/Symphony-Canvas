//! 12-26: a prompt card made by hand starts simple, and the first one on an empty canvas is
//! "Prompt 1" whatever was there before.
use super::canvas_tables::{click_named, right_click};
use super::*;
use crate::commands::Cmd;
use crate::node::CardView::{Prompt, Whole};

struct Desk {
    app: App,
    frame: eframe::Frame,
    ctx: egui::Context,
}

impl Desk {
    fn new() -> Self {
        let ctx = egui::Context::default();
        let (mut app, frame) = headless_app(&ctx);
        app.nodes.clear();
        let mut d = Self { app, frame, ctx };
        d.idle();
        d
    }

    fn idle(&mut self) {
        settle(&mut self.app, &mut self.frame, &self.ctx);
    }

    fn named(&mut self, name: &str) {
        click_named(&mut self.app, &mut self.frame, &self.ctx, name);
    }

    fn titles(&self) -> Vec<&str> {
        self.app.nodes.iter().map(|n| n.title.as_str()).collect()
    }

    fn new_card(&mut self) {
        self.app.run_command(Cmd::NewNode, true);
        self.idle();
    }

    fn delete_all(&mut self) {
        let ids: Vec<usize> = self.app.nodes.iter().map(|n| n.id).collect();
        self.app.delete_nodes(&ids);
        self.idle();
    }
}

/// The empty canvas's button, the key, the canvas's menu, pasted words and a table's: all of
/// them simple, or all whole with the switch off.
#[test]
fn a_card_made_by_hand_starts_simple() {
    for (on, view) in [(true, Prompt), (false, Whole)] {
        let mut d = Desk::new();
        assert!(d.app.config.new_simple, "on to begin with");
        d.app.config.new_simple = on;
        d.named("＋ 첫 노드 만들기");
        d.new_card();
        right_click(&mut d.app, &mut d.frame, &d.ctx, egui::pos2(700.0, 640.0));
        d.named("여기에 노드 추가");
        assert!(d.app.paste_text("붙인 글\n둘째 줄", None));
        let rows = vec![vec!["품목".to_string()], vec!["사과".into()]];
        let t = d
            .app
            .add_table_from_rows(rows, Some([0.0, 900.0]), "표")
            .unwrap();
        d.app.table_to_node(t);
        assert_eq!(d.app.nodes.len(), 5);
        for n in &d.app.nodes {
            assert_eq!(n.view(), view, "{}", n.title);
            assert!(!n.title_only);
        }
    }
}

/// One undo takes the card away, and it is typed in and opened like any simple card.
#[test]
fn a_new_simple_card_is_ready_for_its_prompt() {
    let mut d = Desk::new();
    let steps = d.app.undo.len();
    d.new_card();
    assert_eq!(d.app.undo.len(), steps + 1);
    let id = d.app.nodes[0].id;
    let field = any_widget(&mut d.app, &mut d.frame, &d.ctx, |n| {
        n.role() == egui::accesskit::Role::MultilineTextInput
    })
    .expect("the prompt's box");
    left_click(&mut d.app, &mut d.frame, &d.ctx, field);
    let words = egui::Event::Text("요약해줘".into());
    run_frame(&mut d.app, &mut d.frame, &d.ctx, vec![words]);
    assert_eq!(d.app.nodes[0].prompt, "요약해줘");
    d.app.selected = [id].into_iter().collect();
    d.app.run_command(Cmd::Simple, true);
    assert_eq!(d.app.nodes[0].view(), Whole, "the key opens it");
}

/// Cards that hold a file or an answer stay whole: a simple one has no place for them.
#[test]
fn cards_made_for_a_file_stay_whole() {
    let mut d = Desk::new();
    d.app.add_recording_doc_template(None);
    assert_eq!(d.app.nodes.len(), 3);
    assert!(d.app.nodes.iter().all(|n| n.view() == Whole));
    let dir = crate::attach::tests::TestDir::new("newnode-csv");
    let csv = dir.0.join("판매.csv");
    std::fs::write(&csv, "품목,수량\n사과,3\n").unwrap();
    let csv = csv.display().to_string();
    d.app.drop_data_files(vec![csv], None, Some([900.0, 0.0]));
    assert_eq!(d.app.nodes.len(), 4);
    assert_eq!(d.app.nodes[3].view(), Whole);
}

/// The switch on the node page turns it off, and the document keeps that. A file from before
/// it has it on; one from elsewhere does not change what was picked here.
#[test]
fn the_switch_is_kept_and_is_this_pcs() {
    let mut d = Desk::new();
    d.app.menu_page = Some(crate::menupage::MenuPage::Node);
    d.idle();
    d.app.dirty = false;
    // Not saved by itself meanwhile, however slow the PC is.
    d.app.last_save = std::time::Instant::now() + std::time::Duration::from_secs(600);
    d.named("새 노드: 심플");
    assert!(!d.app.config.new_simple);
    assert!(d.app.dirty, "saved");
    let mut json = serde_json::to_value(&d.app.config).unwrap();
    assert_eq!(json["new_simple"], false);
    json.as_object_mut().unwrap().remove("new_simple");
    let old: crate::store::AppConfig = serde_json::from_value(json).unwrap();
    assert!(old.new_simple);
}

/// With every card deleted the next one is "Prompt 1"; its id is a new one all the same, and
/// the deleted cards come back by undo as they were.
#[test]
fn an_emptied_canvas_starts_at_one_again() {
    let mut d = Desk::new();
    for _ in 0..3 {
        d.new_card();
    }
    assert_eq!(d.titles(), ["프롬프트 1", "프롬프트 2", "프롬프트 3"]);
    let last = d.app.nodes[2].id;
    d.delete_all();
    d.named("＋ 첫 노드 만들기");
    d.new_card();
    assert_eq!(d.titles(), ["프롬프트 1", "프롬프트 2"]);
    assert!(d.app.nodes.iter().all(|n| n.id > last), "ids go on");
    for _ in 0..3 {
        d.app.undo();
    }
    assert_eq!(d.titles(), ["프롬프트 1", "프롬프트 2", "프롬프트 3"]);
    assert_eq!(d.app.nodes[2].id, last);
}

/// Never a name that is on the canvas already, and cards named otherwise count as before.
#[test]
fn the_next_name_is_not_one_in_use() {
    let mut d = Desk::new();
    for _ in 0..3 {
        d.new_card();
    }
    let first = d.app.nodes[0].id;
    d.app.delete_nodes(&[first]);
    d.new_card();
    assert_eq!(d.titles(), ["프롬프트 2", "프롬프트 3", "프롬프트 4"]);
    d.app.nodes[0].title = "요약".into();
    d.app.nodes[2].title = "프롬프트 셋".into();
    assert_eq!(d.app.next_prompt_title(), "프롬프트 4");
    d.app.nodes[1].title = format!("프롬프트 {}", usize::MAX);
    assert_eq!(
        d.app.next_prompt_title(),
        format!("프롬프트 {}", usize::MAX)
    );
    d.app.nodes[1].title = "프롬프트 99999999999999999999999".into();
    assert_eq!(d.app.next_prompt_title(), "프롬프트 4");
    d.app.config.lang = crate::i18n::Lang::En;
    d.delete_all();
    d.new_card();
    d.new_card();
    assert_eq!(d.titles(), ["Prompt 1", "Prompt 2"]);
}

/// The name reads back in every language: the second card made is never the first's double.
#[test]
fn names_count_in_every_language() {
    for lang in crate::i18n::Lang::ALL {
        let mut d = Desk::new();
        d.app.config.lang = lang;
        for title in ["7", "8"] {
            let made = d.app.next_prompt_title();
            assert!(!d.titles().contains(&made.as_str()), "{lang:?}: {made}");
            assert!(title == "7" || made.contains('8'), "{lang:?}: {made}");
            let form = crate::i18n::t(lang, "프롬프트 {}");
            d.app.nodes.clear();
            d.app
                .add_node(form.replace("{}", title), String::new(), true);
        }
    }
}
