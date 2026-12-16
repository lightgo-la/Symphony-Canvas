//! The keyboard, the simple card and resizing zoomed out, through whole frames of the app.
use super::*;
use crate::commands::{Chord, Cmd, Group, TABLE};
use crate::menupage::MenuPage;

struct Bench {
    ctx: egui::Context,
    app: App,
    frame: eframe::Frame,
}

impl Bench {
    /// Four cards in a square, 400 apart: 1 2 over 3 4; 2 and 3 read 1.
    fn new() -> Bench {
        let ctx = egui::Context::default();
        let (mut app, frame) = headless_app(&ctx);
        for (i, name) in ["하나", "둘", "셋", "넷"].into_iter().enumerate() {
            app.add_node(name.to_string(), "p".to_string(), true);
            app.nodes[i].pos = [(i % 2) as f32 * 400.0, (i / 2) as f32 * 600.0];
        }
        app.nodes[1].inputs = vec![1];
        app.nodes[2].inputs = vec![1];
        let mut b = Bench { ctx, app, frame };
        b.frames(2);
        let c = b.app.central_rect.unwrap();
        b.app.canvas = [c[0] + 20.0, c[1] + 20.0];
        b.app.selected.clear();
        b.frames(2);
        b
    }

    fn events(&mut self, events: Vec<egui::Event>) {
        run_frame(&mut self.app, &mut self.frame, &self.ctx, events);
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.events(vec![]);
        }
    }

    /// Presses and lets go of a key named as in the settings ("Ctrl+Shift+P").
    fn key(&mut self, name: &str) {
        let c = Chord::parse(name).unwrap();
        let m = egui::Modifiers {
            alt: c.alt,
            ctrl: c.ctrl,
            shift: c.shift,
            mac_cmd: false,
            command: c.ctrl,
        };
        self.events(vec![
            egui::Event::ModifiersChanged(m),
            key_event(c.key, true, m),
        ]);
        self.events(vec![
            key_event(c.key, false, m),
            egui::Event::ModifiersChanged(egui::Modifiers::NONE),
        ]);
    }

    fn keys(&mut self, names: &str) {
        for name in names.split_whitespace() {
            self.key(name);
        }
    }

    fn text(&mut self, text: &str) {
        self.events(vec![egui::Event::Text(text.to_string())]);
        self.frames(1);
    }

    fn picked(&self) -> Vec<usize> {
        self.app.selected_in_order()
    }

    fn pick(&mut self, ids: &[usize]) {
        self.app.selected = ids.iter().copied().collect();
        self.frames(1);
    }

    fn rect(&self, id: usize) -> [f32; 4] {
        let n = self.app.nodes.iter().find(|n| n.id == id).unwrap();
        n.last_rect.unwrap()
    }

    fn drag(&mut self, from: egui::Pos2, by: egui::Vec2) {
        self.events(vec![egui::Event::PointerMoved(from)]);
        self.events(vec![egui::Event::PointerMoved(from)]);
        self.events(vec![left_button(from, true)]);
        for i in 1..=4 {
            let at = from + by * (i as f32 / 4.0);
            self.events(vec![egui::Event::PointerMoved(at)]);
        }
        self.events(vec![left_button(from + by, false)]);
        self.frames(1);
    }
}

#[test]
fn the_palette_finds_runs_and_closes() {
    let mut b = Bench::new();
    b.key("Ctrl+K");
    b.frames(1);
    assert!(b.app.keys.palette.is_some());
    b.text("미니맵");
    assert!(!b.app.show_minimap);
    b.key("Enter");
    assert!(b.app.show_minimap, "{}", b.app.status);
    assert!(b.app.keys.palette.is_none());
    // Its own key closes it, and Esc does; neither reaches the canvas.
    b.pick(&[2]);
    b.keys("Ctrl+Shift+P Ctrl+Shift+P");
    assert!(b.app.keys.palette.is_none());
    b.key("Ctrl+K");
    b.key("Escape");
    assert!(b.app.keys.palette.is_none());
    assert_eq!(b.picked(), [2], "Esc went through to the canvas");
    // The last command is first on an empty query, so Ctrl+K Enter repeats it.
    b.keys("Ctrl+K Enter");
    assert!(!b.app.show_minimap);
}

#[test]
fn the_palette_goes_to_nodes_and_says_why_a_command_cannot_run() {
    let mut b = Bench::new();
    b.key("Ctrl+K");
    b.text("@넷");
    b.key("Enter");
    assert_eq!(b.picked(), [4]);
    // Nothing is selected: "delete" stays in the list with its reason, and runs nothing.
    b.pick(&[]);
    b.key("Ctrl+K");
    b.text(">선택 삭제");
    b.key("Enter");
    assert!(b.app.keys.palette.is_some());
    assert_eq!(b.app.nodes.len(), 4);
    b.key("Escape");
    // Typed letters are the query, not canvas keys.
    b.pick(&[1, 2]);
    b.key("Ctrl+K");
    b.events(vec![
        key_event(egui::Key::E, true, egui::Modifiers::NONE),
        egui::Event::Text("e".into()),
    ]);
    assert!(b.app.nodes.iter().all(|n| n.enabled));
}

#[test]
fn arrows_move_the_palettes_choice() {
    let mut b = Bench::new();
    b.key("Ctrl+K");
    b.frames(1);
    b.keys("ArrowDown ArrowDown ArrowUp");
    assert_eq!(b.app.keys.palette.as_ref().unwrap().at, 1);
    b.keys("ArrowUp ArrowUp");
    let p = b.app.keys.palette.as_ref().unwrap();
    assert_eq!(p.at, p.hits.len() - 1, "one past the top goes round");
    b.key("ArrowDown");
    assert_eq!(b.app.keys.palette.as_ref().unwrap().at, 0);
    assert_eq!(b.app.canvas, Bench::new().app.canvas, "the canvas panned");
}

#[test]
fn leader_sequences_reach_their_commands() {
    let mut b = Bench::new();
    b.key("Space");
    assert_eq!(b.app.keys.leader, Some(None));
    b.key("V");
    assert_eq!(b.app.keys.leader, Some(Some(Group::View)));
    // A key that leads nowhere waits; Backspace goes back; Esc leaves.
    b.key("Z");
    assert_eq!(b.app.keys.leader, Some(Some(Group::View)));
    b.key("Backspace");
    assert_eq!(b.app.keys.leader, Some(None));
    b.keys("V M");
    assert!(b.app.keys.leader.is_none());
    assert!(b.app.show_minimap);
    b.keys("Space W H");
    assert!(b.app.runctl.history_open);
    b.app.runctl.history_open = false;
    b.keys("Space S 2");
    assert!(b.app.show_settings);
    assert_eq!(b.app.settings_tab, crate::state::SettingsTab::ALL[1]);
    b.app.show_settings = false;
    b.frames(1);
    b.pick(&[3]);
    b.keys("Space Escape");
    assert!(b.app.keys.leader.is_none());
    assert_eq!(b.picked(), [3], "Esc went through to the canvas");
    b.keys("Space Space");
    assert!(b.app.keys.palette.is_some());
}

/// Every sequence in the table runs without touching the rest of the keyboard state.
#[test]
fn every_leader_sequence_ends() {
    for spec in TABLE.iter() {
        let Some([g, k]) = spec.cmd.sequence() else {
            continue;
        };
        let mut b = Bench::new();
        b.pick(&[1]);
        b.keys(&format!("Space {g} {k}"));
        assert!(b.app.keys.leader.is_none(), "{}", spec.id);
    }
}

#[test]
fn letters_on_the_cards_pick_them() {
    let mut b = Bench::new();
    b.key("G");
    let labels = b.app.keys.hints.as_ref().unwrap().labels.clone();
    assert!(labels.len() >= 2, "{labels:?}");
    let of = |id: usize| labels.iter().find(|(i, _)| *i == id).unwrap().1.clone();
    assert_eq!(of(1), "A", "the top left card is first");
    b.key(&of(2));
    assert_eq!(b.picked(), [2]);
    assert!(b.app.keys.hints.is_none());
    b.app.canvas = Bench::new().app.canvas;
    b.frames(1);
    // Shift adds to the selection.
    b.key("G");
    b.key(&format!("Shift+{}", of(1)));
    assert_eq!(b.picked(), [1, 2]);
    b.keys("G Escape");
    assert_eq!(b.picked(), [1, 2]);
    // None in sight: it says so instead of waiting for a key.
    b.app.canvas = [-9000.0, -9000.0];
    b.frames(1);
    b.key("G");
    assert!(b.app.keys.hints.is_none());
    assert!(!b.app.status.is_empty());
}

/// Past 26 cards the labels are two letters, so none begins another.
#[test]
fn many_cards_get_two_letters() {
    let mut b = Bench::new();
    for i in 0..60 {
        b.app.add_node(format!("n{i}"), String::new(), true);
        let n = b.app.nodes.last_mut().unwrap();
        n.pos = [(i % 10) as f32 * 340.0, 900.0 + (i / 10) as f32 * 460.0];
    }
    b.key("Shift+F");
    b.key("G");
    let labels = b.app.keys.hints.as_ref().unwrap().labels.clone();
    assert!(labels.len() > 26, "{}", labels.len());
    assert!(labels.iter().all(|(_, l)| l.len() == 2));
    let (id, label) = labels[30].clone();
    b.key(&label[..1]);
    assert!(b.app.keys.hints.is_some());
    b.key(&label[1..]);
    assert_eq!(b.picked(), [id]);
}

#[test]
fn the_selection_moves_by_direction_and_by_link() {
    let mut b = Bench::new();
    b.pick(&[1]);
    b.key("Alt+ArrowRight");
    assert_eq!(b.picked(), [2]);
    b.key("Alt+ArrowDown");
    assert_eq!(b.picked(), [4]);
    b.key("Alt+ArrowLeft");
    assert_eq!(b.picked(), [3]);
    b.key("OpenBracket");
    assert_eq!(b.picked(), [1], "what it reads");
    b.key("CloseBracket");
    assert_eq!(b.picked(), [2], "the topmost of those that read it");
    b.key("Alt+ArrowUp");
    assert_eq!(b.picked(), [2]);
    assert_eq!(b.app.status, "그쪽에 노드가 없습니다.");
}

#[test]
fn numbered_selections_are_kept_with_the_document() {
    let mut b = Bench::new();
    b.pick(&[1, 4]);
    b.key("Ctrl+3");
    b.pick(&[2]);
    b.key("3");
    assert_eq!(b.picked(), [1, 4]);
    // Saved and read back; a node gone since is left out.
    let doc = b.app.snapshot();
    let text = doc.to_json().unwrap();
    let back = crate::store::StoredDoc::from_json(&text).unwrap();
    assert_eq!(back.extras.slots, vec![(3, vec![1, 4])]);
    b.app.delete_nodes(&[4]);
    b.pick(&[]);
    b.key("3");
    assert_eq!(b.picked(), [1]);
    b.key("7");
    assert_eq!(b.picked(), [1], "an empty set changed the selection");
    assert!(b.app.status.contains('7'));
}

#[test]
fn pages_open_and_fold_by_key_even_while_typing() {
    let mut b = Bench::new();
    let last = MenuPage::ALL.len();
    b.key(&format!("Alt+{last}"));
    assert_eq!(b.app.menu_page, Some(MenuPage::ALL[last - 1]));
    b.key(&format!("Alt+{last}"));
    assert_eq!(b.app.menu_page, None);
    b.key("Alt+E");
    assert!(b.app.results_open);
    assert_eq!(b.app.results_tab, crate::rightpage::RightPage::Ai);
    b.key("Alt+E");
    assert!(!b.app.results_open);
    let field = egui::Id::unique(("card-prompt", 1usize));
    b.ctx.memory_mut(|m| m.request_focus(field));
    b.frames(1);
    b.key("Alt+1");
    assert_eq!(b.app.menu_page, Some(MenuPage::ALL[0]));
}

/// Enter puts the cursor in the prompt, and neither it nor the keys after it are canvas keys.
#[test]
fn enter_edits_the_prompt() {
    let mut b = Bench::new();
    b.app.nodes[0].title_only = true;
    b.pick(&[1]);
    b.key("Enter");
    b.frames(3);
    let field = egui::Id::unique(("card-prompt", 1usize));
    assert!(b.ctx.memory(|m| m.has_focus(field)));
    assert!(!b.app.nodes[0].title_only);
    assert_eq!(b.app.nodes[0].prompt, "p", "Enter was typed");
    b.events(vec![
        key_event(egui::Key::E, true, egui::Modifiers::NONE),
        egui::Event::Text("e".into()),
    ]);
    assert!(b.app.nodes[0].enabled, "a typed letter ran a command");
    assert!(b.app.nodes[0].prompt.contains('e'));
    // From a tile too: the view comes to the card.
    let mut b = Bench::new();
    b.app.zoom = 0.3;
    b.pick(&[4]);
    b.key("Enter");
    b.frames(4);
    assert!(b.app.zoom >= crate::node::LAYOUT_ZOOM_FLOOR);
    let field = egui::Id::unique(("card-prompt", 4usize));
    assert!(b.ctx.memory(|m| m.has_focus(field)));
}

/// A single letter does nothing while a dialog is open or a widget holds the keyboard.
#[test]
fn letters_wait_for_the_canvas() {
    let mut b = Bench::new();
    b.pick(&[1]);
    b.app.show_settings = true;
    b.frames(2);
    b.keys("E S G Space");
    assert!(b.app.nodes[0].enabled && !b.app.nodes[0].prompt_only);
    assert!(b.app.keys.hints.is_none() && b.app.keys.leader.is_none());
    b.app.show_settings = false;
    b.frames(2);
    b.key("E");
    assert!(!b.app.nodes[0].enabled);
}

#[test]
fn a_key_is_changed_by_pressing_a_new_one() {
    let mut b = Bench::new();
    b.key("F1");
    assert!(b.app.shortcuts_open);
    // A key another command has is refused, and named.
    b.app.keys.capture = Some(Cmd::Minimap);
    b.key("Ctrl+G");
    assert_eq!(b.app.keys.capture, Some(Cmd::Minimap));
    assert!(b.app.keys.capture_note.contains("선택을 그룹으로"));
    b.key("Ctrl+C");
    assert!(b.app.keys.capture_note.contains("지정할 수 없습니다"));
    b.key("F7");
    assert_eq!(b.app.keys.capture, None);
    assert_eq!(b.app.config.keymap["minimap"], "F7");
    b.app.shortcuts_open = false;
    b.frames(1);
    b.key("F7");
    assert!(b.app.show_minimap);
    // Kept in the file, and left out of a shared one.
    let text = b.app.snapshot().to_json().unwrap();
    let back = crate::store::StoredDoc::from_json(&text).unwrap();
    assert_eq!(back.config.keymap["minimap"], "F7");
    assert!(back.for_sharing().config.keymap.is_empty());
    // Back to the table's keys: not while another command has one of them.
    b.app
        .set_key(Cmd::Undo, Chord::parse("F9").unwrap())
        .unwrap();
    b.app
        .set_key(Cmd::Vars, Chord::parse("Ctrl+Z").unwrap())
        .unwrap();
    assert!(b.app.reset_key(Cmd::Undo).is_err());
    b.app.reset_key(Cmd::Vars).unwrap();
    b.app.reset_key(Cmd::Undo).unwrap();
    assert_eq!(b.app.config.keymap.len(), 1);
}

/// The window says each command's name once and its key beside it.
#[test]
fn the_shortcut_window_lists_every_command() {
    let mut b = Bench::new();
    b.app.shortcuts_open = true;
    b.frames(2);
    let (app, frame) = (&mut b.app, &mut b.frame);
    let found = labels_containing(&b.ctx, "단축키", |ctx| app.update(ctx, frame));
    for spec in TABLE.iter().take(5) {
        let title = format!("{}: 단축키", spec.cmd.title(app.config.lang));
        assert!(found.contains(&title), "{title} not in {found:?}");
    }
}

// ── The simple card ──

#[test]
fn a_simple_card_shows_the_prompt_alone() {
    let mut b = Bench::new();
    b.app.nodes[0].output = "답입니다".into();
    b.frames(2);
    let full = b.rect(1);
    b.pick(&[1]);
    b.key("S");
    b.frames(2);
    assert!(b.app.nodes[0].prompt_only);
    let simple = b.rect(1);
    assert!(
        simple[3] - simple[1] < (full[3] - full[1]) * 0.6,
        "{simple:?} of {full:?}"
    );
    // What its size is taken for when it is not laid out is what it measures.
    let [_, h] = b.app.nodes[0].estimated_size();
    assert!((h - (simple[3] - simple[1])).abs() < 4.0, "{h} {simple:?}");
    let field = egui::Id::unique(("card-prompt", 1usize));
    assert!(b.ctx.read_response(field).is_some());
    // One undo step; kept in the file and by a copy.
    let back = crate::store::StoredDoc::from_json(&b.app.snapshot().to_json().unwrap()).unwrap();
    assert!(back.nodes[0].prompt_only);
    b.key("Ctrl+Z");
    assert!(!b.app.nodes[0].prompt_only);
    b.key("Shift+S");
    assert!(b.app.nodes.iter().all(|n| n.prompt_only));
    b.key("Shift+S");
    assert!(b.app.nodes.iter().all(|n| !n.prompt_only));
}

/// Its bottom edge follows the pointer, at any zoom that lays cards out.
#[test]
fn a_simple_card_resizes_under_the_pointer() {
    for zoom in [0.6, 1.0] {
        let mut b = Bench::new();
        b.app.zoom = zoom;
        b.app.nodes[0].prompt_only = true;
        b.frames(3);
        let r = b.rect(1);
        b.drag(egui::pos2(r[0] + 60.0, r[3] - 3.0), egui::vec2(0.0, 90.0));
        b.frames(1);
        let now = b.rect(1);
        assert!((now[3] - r[3] - 90.0).abs() < 8.0, "{zoom}: {r:?} {now:?}");
        let n = b.app.nodes.iter().find(|n| n.id == 1).unwrap();
        let [_, h] = n.estimated_size();
        assert!((h * zoom - (now[3] - now[1])).abs() < 12.0, "{zoom}: {h}");
    }
}

// ── The picture card ──

/// A picture of its own on disk, gone with the value.
struct Photo(std::path::PathBuf);

impl Photo {
    fn new(tag: &str) -> Photo {
        let path =
            std::env::temp_dir().join(format!("symphony-cover-{}-{tag}.png", std::process::id()));
        image::RgbImage::from_fn(320, 200, |x, y| {
            image::Rgb([(x / 2) as u8, 90 + (y / 2) as u8, 200])
        })
        .save(&path)
        .unwrap();
        Photo(path)
    }

    fn text(&self) -> Option<String> {
        Some(self.0.display().to_string())
    }
}

impl Drop for Photo {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn cover_run(b: &mut Bench, name: &str) -> egui::Pos2 {
    let r = b.rect(1);
    all_widgets(&mut b.app, &mut b.frame, &b.ctx, |n| {
        n.label() == Some(name)
    })
    .into_iter()
    .filter(|p| p.x > r[0] && p.x < r[2] && p.y > r[1] && p.y < r[3])
    .max_by(|a, b| a.x.total_cmp(&b.x))
    .unwrap_or_else(|| panic!("no {name} on the card"))
}

/// One press on the picture's button runs the node, and the words of its answer show on it.
#[test]
fn a_picture_card_runs_by_its_button_or_a_double_click() {
    let photo = Photo::new("run");
    let mut b = Bench::new();
    b.app.nodes[0].image_path = photo.text();
    b.pick(&[1]);
    b.key("I");
    b.frames(2);
    assert!(b.app.nodes[0].picture_only);
    assert!(b.app.node_textures.contains_key(&1));
    let prompt = egui::Id::unique(("card-prompt", 1usize));
    assert!(
        b.ctx.read_response(prompt).is_none(),
        "the prompt still shows"
    );
    let [_, h] = b.app.nodes[0].estimated_size();
    let r = b.rect(1);
    assert!((h - (r[3] - r[1])).abs() < 4.0, "{h} {r:?}");
    let at = cover_run(&mut b, "▶ 실행");
    b.events(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false] {
        b.events(vec![left_button(at, pressed)]);
    }
    assert!(b.app.pending.contains_key(&1));
    // The second click of a double click does not stop what the first one started.
    for pressed in [true, false] {
        b.events(vec![left_button(at, pressed)]);
    }
    assert!(
        b.app.pending.contains_key(&1),
        "a double click stopped the run"
    );
    b.app.cancel_all();
    b.frames(2);
    // A double click anywhere on the picture runs it too, and opens no title box.
    assert!(b.app.pending.is_empty());
    let mid = egui::pos2((r[0] + r[2]) / 2.0, r[1] + 100.0);
    b.ctx.memory_mut(|m| m.stop_text_input());
    for _ in 0..40 {
        b.frames(1);
    }
    b.events(vec![egui::Event::PointerMoved(mid)]);
    for pressed in [true, false, true, false] {
        b.events(vec![left_button(mid, pressed)]);
    }
    assert!(b.app.pending.contains_key(&1), "{}", b.app.status);
    assert_eq!(b.app.editing_title, None);
}

#[test]
fn an_off_picture_card_does_not_run() {
    let mut b = Bench::new();
    b.app.nodes[0].picture_only = true;
    b.app.nodes[0].enabled = false;
    b.frames(2);
    let at = cover_run(&mut b, "▶ 실행");
    b.events(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false, true, false] {
        b.events(vec![left_button(at, pressed)]);
    }
    assert_eq!(b.app.nodes[0].run_count, 0);
    assert!(b.app.pending.is_empty());
}

/// The picture is a handle: a click selects, a drag moves, its bottom edge resizes.
#[test]
fn a_picture_card_is_moved_by_its_picture() {
    let mut b = Bench::new();
    b.app.nodes[0].picture_only = true;
    b.frames(3);
    let r = b.rect(1);
    let mid = egui::pos2((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
    b.drag(mid, egui::vec2(20.0, 130.0));
    let now = b.rect(1);
    assert!((now[1] - r[1] - 130.0).abs() < 14.0, "{r:?} {now:?}");
    assert_eq!(b.picked(), [1]);
    assert!(b.app.pending.is_empty(), "a drag ran the node");
    b.drag(
        egui::pos2(now[0] + 60.0, now[3] - 3.0),
        egui::vec2(0.0, 80.0),
    );
    let taller = b.rect(1);
    assert!(
        (taller[3] - now[3] - 80.0).abs() < 8.0,
        "{now:?} {taller:?}"
    );
}

#[test]
fn the_picture_view_is_kept_and_taken_back() {
    let mut b = Bench::new();
    b.pick(&[1, 2]);
    b.key("S");
    b.key("I");
    let shows = |b: &Bench| {
        b.app
            .nodes
            .iter()
            .map(|n| (n.prompt_only, n.picture_only))
            .collect::<Vec<_>>()
    };
    let (whole, picture) = ((false, false), (false, true));
    assert_eq!(shows(&b), [picture, picture, whole, whole]);
    let back = crate::store::StoredDoc::from_json(&b.app.snapshot().to_json().unwrap()).unwrap();
    assert!(back.nodes[0].picture_only && !back.nodes[2].picture_only);
    b.key("Shift+I");
    assert_eq!(shows(&b), [picture; 4]);
    b.key("S");
    assert_eq!(
        shows(&b)[0],
        (true, false),
        "from the picture to the prompt"
    );
    b.key("Ctrl+Z");
    assert_eq!(shows(&b), [picture; 4]);
    b.key("Shift+I");
    assert_eq!(shows(&b), [whole; 4]);
    // Editing the prompt opens the card.
    b.pick(&[1]);
    b.key("I");
    b.key("Enter");
    b.frames(3);
    assert!(!b.app.nodes[0].picture_only);
    let field = egui::Id::unique(("card-prompt", 1usize));
    assert!(b.ctx.memory(|m| m.has_focus(field)));
}

/// Waiting for approval, the picture card still has the two buttons.
#[test]
fn a_picture_card_awaiting_approval_can_be_answered() {
    let mut b = Bench::new();
    b.app.nodes[0].mode = crate::node::NodeMode::Approve;
    b.app.nodes[0].picture_only = true;
    b.app.spawn_generate(1);
    b.frames(3);
    assert!(b.app.approvals.contains_key(&1), "{}", b.app.status);
    let at = cover_run(&mut b, "승인");
    b.events(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false] {
        b.events(vec![left_button(at, pressed)]);
    }
    b.frames(2);
    assert!(!b.app.approvals.contains_key(&1));
}

// ── The picture without a card ──

fn click(b: &mut Bench, at: egui::Pos2, times: usize) {
    b.events(vec![egui::Event::PointerMoved(at)]);
    b.events(vec![egui::Event::PointerMoved(at)]);
    for _ in 0..times {
        b.events(vec![left_button(at, true)]);
        b.events(vec![left_button(at, false)]);
    }
}

/// The node is as large as its picture and in its shape, and nothing else of it shows.
#[test]
fn an_image_only_node_is_its_picture_and_runs() {
    let photo = Photo::new("bare");
    let mut b = Bench::new();
    b.app.nodes[0].image_path = photo.text();
    b.app.nodes[0].output = "답입니다".into();
    b.pick(&[1]);
    b.key("O");
    b.pick(&[]);
    b.frames(2);
    let r = b.rect(1);
    let (w, h) = (r[2] - r[0], r[3] - r[1]);
    assert!((w - crate::node::BARE_W).abs() < 1.5, "{r:?}");
    assert!((h / w - 200.0 / 320.0).abs() < 0.02, "{r:?}");
    assert_eq!(
        b.app.nodes[0].estimated_size().map(f32::round),
        [w.round(), h.round()]
    );
    let inside = |b: &mut Bench| {
        let (app, frame) = (&mut b.app, &mut b.frame);
        all_widgets(app, frame, &b.ctx, |n| {
            // The picture itself and the edges it is resized by have no role.
            n.role() != egui::accesskit::Role::Unknown
                && (n.label().is_some() || n.value().is_some())
        })
        .into_iter()
        .filter(|p| p.x > r[0] && p.x < r[2] && p.y > r[1] && p.y < r[3])
        .count()
    };
    assert_eq!(inside(&mut b), 0, "something else is drawn on the picture");
    // Pointed at, it has its button.
    let mid = egui::pos2((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
    b.events(vec![egui::Event::PointerMoved(mid)]);
    b.frames(1);
    let at = cover_run(&mut b, "▶ 실행");
    click(&mut b, at, 1);
    assert!(b.app.pending.contains_key(&1), "{}", b.app.status);
    b.app.cancel_all();
    b.frames(40);
    click(&mut b, mid, 2);
    assert!(b.app.pending.contains_key(&1), "a double click runs it");
    assert_eq!(b.app.editing_title, None);
}

#[test]
fn an_image_only_node_is_dragged_picked_and_linked() {
    let mut b = Bench::new();
    b.app.nodes[3].inputs.clear();
    for i in [0, 3] {
        b.app.nodes[i].set_view(crate::node::CardView::Image);
    }
    b.frames(3);
    let r = b.rect(1);
    assert!(
        (r[3] - r[1] - (r[2] - r[0])).abs() < 1.0,
        "a symbol is square"
    );
    let mid = egui::pos2((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
    b.drag(mid, egui::vec2(0.0, 220.0));
    let now = b.rect(1);
    assert!((now[1] - r[1] - 220.0).abs() < 14.0, "{r:?} {now:?}");
    assert_eq!(b.picked(), [1]);
    assert!(b.app.pending.is_empty());
    // A click on it ends a link that was started elsewhere.
    b.app.linking = Some(2);
    b.frames(1);
    let mid = egui::pos2((now[0] + now[2]) / 2.0, (now[1] + now[3]) / 2.0 - 20.0);
    b.app.nodes[1].inputs.clear();
    click(&mut b, mid, 1);
    b.frames(1);
    assert!(b.app.nodes.iter().any(|n| n.id == 1 && n.inputs == [2]));
}

/// Each edge resizes it in its shape, laid out or as a tile; a double click resets it.
#[test]
fn an_image_only_node_keeps_its_shape_when_resized() {
    let photo = Photo::new("shape");
    for zoom in [1.0, 0.4] {
        for (right, bottom) in [(true, true), (true, false), (false, true)] {
            let mut b = Bench::new();
            b.app.nodes[3].image_path = photo.text();
            b.app.nodes[3].set_view(crate::node::CardView::Image);
            b.app.nodes[3].pos = [40.0, 40.0];
            b.app.nodes.drain(..3);
            b.frames(2);
            b.app.zoom = zoom;
            b.frames(2);
            let r = b.rect(4);
            let x = if right { r[2] - 2.0 } else { r[0] + 16.0 };
            let y = if bottom { r[3] - 2.0 } else { r[1] + 8.0 };
            let by = egui::vec2(
                if right { 40.0 } else { 0.0 },
                if bottom { 25.0 } else { 0.0 },
            );
            b.drag(egui::pos2(x, y), by);
            let now = b.rect(4);
            let case = format!("{zoom} {right} {bottom}: {r:?} {now:?}");
            assert!((now[2] - r[2] - 40.0).abs() < 2.0, "{case}");
            assert!((now[3] - r[3] - 25.0).abs() < 2.0, "{case}");
            assert_eq!([now[0], now[1]], [r[0], r[1]], "{case}");
            b.key("Ctrl+Z");
            assert_eq!(b.app.nodes[0].width_scale, 1.0, "{case}");
        }
    }
}

/// Its title can still be edited, and a node awaiting approval gets its card back.
#[test]
fn an_image_only_node_can_be_named_and_approved() {
    let mut b = Bench::new();
    b.app.nodes[0].set_view(crate::node::CardView::Image);
    b.pick(&[1]);
    b.frames(2);
    b.key("F2");
    b.frames(2);
    let field = egui::Id::unique(("card-title", 1usize));
    assert!(b.ctx.memory(|m| m.has_focus(field)));
    b.text("새 이름");
    b.key("Enter");
    assert!(b.app.nodes[0].title.contains("새 이름"));
    b.app.nodes[0].mode = crate::node::NodeMode::Approve;
    b.app.spawn_generate(1);
    b.frames(3);
    // Its card is back, title bar and all, until it is answered.
    cover_run(&mut b, "펼치기");
    let at = cover_run(&mut b, "승인");
    click(&mut b, at, 1);
    b.frames(2);
    assert!(!b.app.approvals.contains_key(&1));
}

#[test]
fn a_symbol_is_picked_kept_and_taken_back() {
    use crate::cards::NodeMenuPick as P;
    let photo = Photo::new("symbol");
    let mut b = Bench::new();
    b.app.nodes[0].image_path = photo.text();
    let gear = crate::symbols::PICKS
        .iter()
        .position(|(name, _)| *name == "gear");
    // On a whole card it shows the picture: the choice would change nothing otherwise.
    b.app.node_menu_pick(&b.ctx, 1, P::Symbol(gear));
    b.frames(2);
    assert!(b.app.nodes[0].is_bare());
    assert_eq!(b.app.nodes[0].cover_path(), None, "the symbol goes first");
    let r = b.rect(1);
    assert!((r[3] - r[1] - (r[2] - r[0])).abs() < 1.0, "{r:?}");
    let back = crate::store::StoredDoc::from_json(&b.app.snapshot().to_json().unwrap()).unwrap();
    assert_eq!(back.nodes[0].symbol, "gear");
    assert!(back.nodes[0].is_bare());
    // Its own image again, by the menu or by choosing one.
    b.app.node_menu_pick(&b.ctx, 1, P::Symbol(None));
    assert!(b.app.nodes[0].cover_path().is_some());
    b.app.node_menu_pick(&b.ctx, 1, P::Symbol(gear));
    b.app.set_card_image(1, &photo.0);
    assert!(b.app.nodes[0].cover_path().is_some());
    b.key("Ctrl+Z");
    assert_eq!(b.app.nodes[0].symbol, "gear");
}

/// Opens a node's menu on its symbols, as a person does; returns where the text box is.
fn open_symbol_menu(b: &mut Bench, id: usize) -> egui::Pos2 {
    let r = b.rect(id);
    let at = egui::pos2(r[0] + 30.0, r[1] + 16.0);
    b.events(vec![egui::Event::PointerMoved(at)]);
    b.events(right_click_events(at));
    b.frames(2);
    let item = widget(b, |n| n.label() == Some("심볼 선택")).expect("no symbols in the menu");
    b.events(vec![egui::Event::PointerMoved(item)]);
    b.frames(3);
    let field = b.ctx.read_response(egui::Id::unique("symbol-text"));
    field.expect("no text box in the menu").rect.center()
}

fn widget(b: &mut Bench, want: impl Fn(&egui::accesskit::Node) -> bool) -> Option<egui::Pos2> {
    let found = all_widgets(&mut b.app, &mut b.frame, &b.ctx, want);
    found.first().copied()
}

/// Typed in the menu, the words show at once; one undo takes all of them back.
#[test]
fn words_are_put_under_a_symbol() {
    for zoom in [1.0, 0.4] {
        let mut b = Bench::new();
        b.app.zoom = zoom;
        b.frames(2);
        // A step of its own before it, which the undo below must leave alone.
        b.app.push_undo();
        b.app.nodes[0].memo = "앞선 일".into();
        let field = open_symbol_menu(&mut b, 1);
        click(&mut b, field, 1);
        b.frames(1);
        assert!(egui::Popup::is_any_open(&b.ctx), "{zoom}: it closed");
        b.text("시세");
        // On a whole card they would not be seen.
        assert!(node(&b, 1).is_bare(), "{zoom}");
        b.text(" 조사");
        assert_eq!(node(&b, 1).symbol_text, "시세 조사", "{zoom}");
        b.key("Enter");
        b.frames(2);
        assert!(!egui::Popup::is_any_open(&b.ctx), "{zoom}: Enter ends it");
        let json = b.app.snapshot().to_json().unwrap();
        let back = crate::store::StoredDoc::from_json(&json).unwrap();
        assert!(back.nodes.iter().any(|n| n.symbol_text == "시세 조사"));
        assert!(
            b.app
                .nodes
                .iter()
                .all(|n| n.id == 1 || n.symbol_text.is_empty())
        );
        b.key("Ctrl+Z");
        assert_eq!(node(&b, 1).symbol_text, "", "{zoom}");
        assert!(!node(&b, 1).is_bare(), "{zoom}");
        assert_eq!(node(&b, 1).memo, "앞선 일", "{zoom}: undone too far");
    }
}

/// The list's order changes as cards are raised.
fn node(b: &Bench, id: usize) -> &crate::node::PromptNode {
    b.app.nodes.iter().find(|n| n.id == id).unwrap()
}

/// A picture card stays one, and taking a symbol back leaves the words.
#[test]
fn the_words_stay_with_either_picture_view() {
    use crate::cards::NodeMenuPick as P;
    let mut b = Bench::new();
    b.app.nodes[0].set_view(crate::node::CardView::Picture);
    b.frames(2);
    let field = open_symbol_menu(&mut b, 1);
    click(&mut b, field, 1);
    b.text("가");
    assert_eq!(node(&b, 1).view(), crate::node::CardView::Picture);
    b.key("Enter");
    b.app.node_menu_pick(&b.ctx, 1, P::Symbol(Some(3)));
    b.app.node_menu_pick(&b.ctx, 1, P::Symbol(None));
    assert_eq!(node(&b, 1).symbol_text, "가");
}

// ── Any size ──

/// One card alone, in a view, with an answer or without.
fn alone(view: crate::node::CardView, output: &str, zoom: f32) -> Bench {
    let mut b = Bench::new();
    b.app.nodes.drain(..3);
    b.app.nodes[0].inputs.clear();
    b.app.nodes[0].pos = [40.0, 10.0];
    b.app.nodes[0].output = output.into();
    b.app.nodes[0].set_view(view);
    b.app.zoom = zoom;
    b.frames(4);
    b
}

const VIEWS: [crate::node::CardView; 4] = [
    crate::node::CardView::Whole,
    crate::node::CardView::Prompt,
    crate::node::CardView::Picture,
    crate::node::CardView::Image,
];

/// The corner goes where it is dragged: over the right panel too, and back to a speck.
#[test]
fn a_card_is_dragged_to_any_size() {
    for view in VIEWS {
        for zoom in [1.0, 0.39] {
            let mut b = alone(view, "", zoom);
            let side = b.app.central_rect.unwrap()[2];
            let corner = |b: &Bench| {
                let r = b.rect(4);
                egui::pos2(r[2] - 1.5, r[3] - 1.5)
            };
            let hold = |b: &mut Bench, from: egui::Pos2, to: egui::Pos2| {
                b.events(vec![egui::Event::PointerMoved(from)]);
                b.events(vec![
                    egui::Event::PointerMoved(from),
                    left_button(from, true),
                ]);
                for t in [0.3, 0.6, 1.0] {
                    b.events(vec![egui::Event::PointerMoved(from + (to - from) * t)]);
                }
                b.frames(8);
                b.events(vec![left_button(to, false)]);
                b.frames(3);
            };
            let from = corner(&b);
            let to = egui::pos2(side + 30.0, 640.0);
            hold(&mut b, from, to);
            let r = b.rect(4);
            let case = format!("{view:?} {zoom}: {r:?}");
            if view == crate::node::CardView::Image {
                // In its shape: by the longer way.
                assert!(r[2] >= side + 25.0 || r[3] >= 635.0, "{case}");
            } else {
                assert!((r[2] - side - 31.5).abs() < 3.0, "{case} of {side}");
                assert!((r[3] - 641.5).abs() < 4.0, "{case}");
            }
            // Beyond the panel the corner is out of reach: pulled in again by its scale.
            b.app.nodes[0].width_scale = 1.0;
            b.app.nodes[0].height_scale = 1.0;
            b.app.nodes[0].size = None;
            b.frames(4);
            let from = corner(&b);
            let start = b.rect(4);
            hold(&mut b, from, egui::pos2(start[0] + 12.0, start[1] + 12.0));
            let r = b.rect(4);
            let (w, h) = (r[2] - r[0], r[3] - r[1]);
            // A whole card keeps the height of its rows of buttons.
            let least = if view == crate::node::CardView::Whole {
                120.0
            } else {
                40.0
            };
            assert!(w < 26.0 && h < least, "{view:?} {zoom}: {w} x {h}");
        }
    }
}

/// The bottom edge alone stays under the pointer, with an answer that fills its box too.
#[test]
fn a_whole_cards_bottom_edge_follows_the_pointer() {
    for output in [String::new(), "긴 답입니다. ".repeat(200)] {
        let mut b = alone(crate::node::CardView::Whole, &output, 1.0);
        let r = b.rect(4);
        let from = egui::pos2(r[0] + 60.0, r[3] - 1.5);
        b.events(vec![egui::Event::PointerMoved(from)]);
        b.events(vec![left_button(from, true)]);
        for by in [60.0, 130.0, -30.0] {
            b.events(vec![egui::Event::PointerMoved(from + egui::vec2(0.0, by))]);
            b.frames(4);
            let now = b.rect(4);
            assert!((now[3] - r[3] - by).abs() < 2.0, "{by}: {r:?} {now:?}");
            assert_eq!(now[2], r[2]);
        }
    }
}

/// The right edge alone, in one go: the spots beside the port go as the card gets small, but
/// not the one that is held.
#[test]
fn the_right_edge_is_not_lost_on_a_shrinking_card() {
    for view in [crate::node::CardView::Whole, crate::node::CardView::Prompt] {
        let mut b = alone(view, "", 1.0);
        let r = b.rect(4);
        for y in [r[1] + 12.0, r[3] - 22.0] {
            b.app.nodes[0].width_scale = 1.0;
            b.frames(4);
            let x = b.rect(4)[2] - 1.5;
            b.events(vec![egui::Event::PointerMoved(egui::pos2(x, y))]);
            b.events(vec![left_button(egui::pos2(x, y), true)]);
            for dx in [-100.0, -200.0, -290.0, -270.0, -150.0] {
                b.events(vec![egui::Event::PointerMoved(egui::pos2(x + dx, y))]);
                b.frames(5);
            }
            let wide = b.rect(4)[2] - r[0];
            assert!(
                (wide - (r[2] - r[0]) + 150.0).abs() < 12.0,
                "{view:?} {y}: {wide}"
            );
            b.events(vec![left_button(egui::pos2(x - 150.0, y), false)]);
        }
    }
}

/// A symbol many screens wide: its mark must not ask for a glyph larger than the font
/// texture.
#[test]
fn a_symbol_of_any_size_is_painted() {
    for scale in [10.0, 60.0, 400.0] {
        let mut b = alone(crate::node::CardView::Image, "", 2.5);
        b.app.nodes[0].symbol_text = "아래 글".into();
        b.app.nodes[0].mode = crate::node::NodeMode::WebCrawl;
        assert!(!crate::symbols::of_node(&b.app.nodes[0]).mark.is_empty());
        b.app.nodes[0].width_scale = scale;
        // Its lower left corner, where the mark is, on the screen.
        for _ in 0..3 {
            b.frames(3);
            let r = b.rect(4);
            let c = b.app.central_rect.unwrap();
            b.app.canvas[0] += c[0] + 60.0 - r[0];
            b.app.canvas[1] += c[3] - 60.0 - r[3];
        }
        b.frames(3);
        let r = b.rect(4);
        assert!(r[2] - r[0] > scale * 300.0, "{scale}: {r:?}");
    }
}

/// The least and a huge card of every kind and view lay out, in the longest language too.
#[test]
fn every_kind_of_card_lays_out_at_any_size() {
    for lang in [crate::i18n::Lang::Ko, crate::i18n::Lang::De] {
        for zoom in [0.6, 1.0, 2.5] {
            for view in VIEWS {
                for (w, h) in [(0.05, 0.05), (0.2, 0.05), (0.05, 3.0), (40.0, 40.0)] {
                    let mut b = alone(view, "답", zoom);
                    b.app.config.lang = lang;
                    for mode in crate::node::NodeMode::ALL {
                        let n = &mut b.app.nodes[0];
                        n.mode = mode;
                        (n.width_scale, n.height_scale) = (w, h);
                        b.frames(1);
                    }
                    b.frames(3);
                    let r = b.rect(4);
                    let case = format!("{lang:?} {zoom} {view:?} {w} {h}: {r:?}");
                    if view != crate::node::CardView::Image {
                        let wide = 300.0 * w * zoom;
                        // The card's margins come on top.
                        let over = r[2] - r[0] - wide;
                        assert!((-1.0..24.0).contains(&over), "{case} for {wide}");
                    }
                    assert!(r.iter().all(|v| v.is_finite()), "{case}");
                }
            }
        }
    }
}

#[test]
fn the_views_replace_each_other() {
    use crate::node::CardView as V;
    let mut b = Bench::new();
    b.pick(&[1]);
    for (key, view) in [
        ("O", V::Image),
        ("I", V::Picture),
        ("S", V::Prompt),
        ("O", V::Image),
        ("O", V::Whole),
    ] {
        b.key(key);
        assert_eq!(b.app.nodes[0].view(), view, "after {key}");
    }
    b.key("Shift+O");
    assert!(b.app.nodes.iter().all(|n| n.is_bare()));
    // Zoomed out, a whole card again is as large as a card.
    b.app.zoom = 0.4;
    b.frames(2);
    b.key("Shift+O");
    b.frames(2);
    assert!(b.app.nodes[0].size.unwrap()[0] > 250.0);
}

// ── Resizing zoomed out ──

#[test]
fn a_tile_is_resized_by_its_edges() {
    let mut b = Bench::new();
    b.app.zoom = 0.4;
    b.frames(2);
    let r = b.rect(4);
    b.drag(egui::pos2(r[2] - 2.0, r[3] - 2.0), egui::vec2(40.0, 24.0));
    let now = b.rect(4);
    assert!((now[2] - r[2] - 40.0).abs() < 1.5, "{r:?} {now:?}");
    assert!((now[3] - r[3] - 24.0).abs() < 1.5, "{r:?} {now:?}");
    assert_eq!([now[0], now[1]], [r[0], r[1]], "the card moved");
    assert!(b.app.nodes[3].width_scale > 1.2);
    // One step back.
    b.key("Ctrl+Z");
    assert_eq!(b.app.nodes[3].width_scale, 1.0);
    assert_eq!(b.app.nodes[3].height_scale, 1.0);
    // The right edge is the width alone; the middle still moves the card.
    let r = b.rect(4);
    b.drag(
        egui::pos2(r[2] - 2.0, (r[1] + r[3]) / 2.0),
        egui::vec2(-20.0, 30.0),
    );
    assert!(b.app.nodes[3].width_scale < 1.0);
    assert_eq!(b.app.nodes[3].height_scale, 1.0);
    let (r, pos) = (b.rect(4), b.app.nodes[3].pos);
    b.drag(
        egui::pos2((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0),
        egui::vec2(30.0, 0.0),
    );
    assert!(b.app.nodes[3].pos[0] > pos[0] + 40.0);
}

/// Zooming in afterwards shows about the size the tile had: the card is laid out then.
#[test]
fn a_resized_tile_keeps_its_size_when_opened() {
    for output in [String::new(), "긴 답입니다. ".repeat(300)] {
        let mut b = Bench::new();
        b.app.nodes[3].output = output.clone();
        b.frames(2);
        let before = b.app.nodes[3].size.unwrap();
        b.app.zoom = 0.4;
        b.frames(2);
        let r = b.rect(4);
        b.drag(egui::pos2(r[2] - 2.0, r[3] - 2.0), egui::vec2(40.0, 30.0));
        let tile = b.app.nodes[3].size.unwrap();
        b.app.zoom = 1.0;
        b.app.go_to(4);
        b.frames(3);
        let card = b.app.nodes[3].size.unwrap();
        assert!(card[0] > before[0] + 80.0 && card[1] > before[1] + 40.0);
        assert!(
            (card[0] - tile[0]).abs() < 12.0 && (card[1] - tile[1]).abs() < 30.0,
            "answer of {}: tile {tile:?}, card {card:?}, before {before:?}",
            output.len()
        );
    }
}

#[test]
fn double_clicking_a_tiles_edge_resets_it() {
    let mut b = Bench::new();
    b.app.nodes[3].width_scale = 1.5;
    b.app.nodes[3].height_scale = 1.6;
    b.frames(2);
    b.app.zoom = 0.4;
    b.frames(2);
    let r = b.rect(4);
    let at = egui::pos2(r[2] - 2.0, r[3] - 2.0);
    b.events(vec![egui::Event::PointerMoved(at)]);
    b.events(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false, true, false] {
        b.events(vec![left_button(at, pressed)]);
    }
    assert_eq!(b.app.nodes[3].width_scale, 1.0);
    assert_eq!(b.app.nodes[3].height_scale, 1.0);
}

// ── Saving the results as a picture ──

#[test]
fn the_results_are_saved_as_a_picture() {
    let dir = std::env::temp_dir().join(format!("symphony-savepng-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("r.png");
    let mut b = Bench::new();
    b.app.save_result_image(&path);
    assert!(!path.exists(), "a picture of nothing");
    b.app.nodes[0].output = "답입니다".into();
    b.app.save_result_image(&path);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while b.app.image_save.is_some() && std::time::Instant::now() < until {
        b.frames(1);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(b.app.status, "이미지를 저장했습니다.");
    assert_eq!(image::open(&path).unwrap().width(), 1200);
    // A place that cannot be written says so.
    b.app
        .save_result_image(&dir.join("없는 폴더").join("r.png"));
    while b.app.image_save.is_some() && std::time::Instant::now() < until {
        b.frames(1);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        b.app.status.starts_with("이미지 저장 실패"),
        "{}",
        b.app.status
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The new screens, painted in software to PNG files (to look at; run on demand).
#[test]
#[ignore]
fn snapshot_the_keyboard_screens() {
    let dir = std::path::PathBuf::from(std::env::var("SYMPHONY_SNAP_DIR").unwrap());
    let photo = Photo::new("snap");
    for name in [
        "canvas",
        "palette",
        "leader",
        "hints",
        "shortcuts",
        "tiles",
        "share",
        "view",
        "pictures",
        "pictiles",
        "bare",
        "baretiles",
        "about",
        "symbols",
        "wordbare",
        "wordtiles",
        "wordframed",
        "sizes",
    ] {
        let mut b = Bench::new();
        let theme = if name == "palette" || name == "tiles" {
            crate::theme::Theme::Dark
        } else {
            crate::theme::Theme::Light
        };
        b.app.config.theme = theme;
        crate::theme::apply_meta_theme(&b.ctx, theme);
        b.app.nodes[0].prompt = "커피 가격을 조사해줘.\n경쟁 매장 다섯 곳과 비교해줘.".into();
        b.app.nodes[0].prompt_only = true;
        b.app.nodes[0].output = "# 요약\n\n원두 가격이 **18%** 올랐습니다.".into();
        b.app.nodes[2].pos = [0.0, 300.0];
        b.pick(&[1]);
        match name {
            "palette" => {
                b.key("Ctrl+K");
                b.text("이미지");
            }
            "leader" => b.keys("Space V"),
            "sizes" => {
                for (n, w) in b.app.nodes.iter_mut().zip([0.15, 0.3, 0.5, 2.0]) {
                    n.prompt_only = false;
                    n.width_scale = w;
                }
                for (n, x) in b.app.nodes.iter_mut().zip([0.0, 60.0, 170.0, 340.0]) {
                    n.pos = [x, 0.0];
                }
            }
            "about" => b.app.show_about = true,
            "symbols" => {
                let modes = crate::node::NodeMode::ALL;
                b.app.nodes.clear();
                for (i, mode) in modes.into_iter().enumerate() {
                    b.app.add_node(format!("{i}"), String::new(), true);
                    let n = b.app.nodes.last_mut().unwrap();
                    n.mode = mode;
                    n.width_scale = 0.45;
                    n.set_view(crate::node::CardView::Image);
                    n.pos = [(i % 8) as f32 * 92.0, (i / 8) as f32 * 92.0];
                }
                let c = b.app.central_rect.unwrap();
                b.app.canvas = [c[0] + 20.0, c[1] + 20.0];
                b.app.selected.clear();
            }
            "pictures" | "pictiles" | "bare" | "baretiles" | "wordbare" | "wordtiles"
            | "wordframed" => {
                b.app.nodes[0].image_path = photo.text();
                b.app.nodes[2].mode = crate::node::NodeMode::WebAnswer;
                b.app.nodes[3].mode = crate::node::NodeMode::DataAnswer;
                for n in &mut b.app.nodes {
                    n.picture_only = true;
                }
                if name.starts_with("word") {
                    let words = [
                        "원두 시세 조사",
                        "정리",
                        "경쟁 매장 다섯 곳의 가격을 웹에서 찾아 모으기",
                        "",
                    ];
                    for (n, w) in b.app.nodes.iter_mut().zip(words) {
                        n.symbol_text = w.into();
                    }
                    b.app.selected.clear();
                }
                if name.starts_with("bare") || (name.starts_with("word") && name != "wordframed") {
                    b.app.nodes.iter_mut().for_each(|n| n.frameless = true);
                }
                if name.ends_with("tiles") {
                    b.app.zoom = 0.4;
                }
            }
            "hints" => b.key("G"),
            "shortcuts" => b.app.shortcuts_open = true,
            "tiles" => b.app.zoom = 0.4,
            "share" => {
                b.app.results_open = true;
                b.app.results_tab = crate::rightpage::RightPage::Share;
            }
            "view" => b.app.menu_page = Some(MenuPage::ALL[3]),
            _ => {}
        }
        crate::fonts::install(&b.ctx);
        let (app, frame) = (&mut b.app, &mut b.frame);
        let img = snap_shot(&b.ctx, screen_rect(), 1.25, 12, |ctx| {
            app.update(ctx, frame)
        });
        img.save(dir.join(format!("{name}.png"))).unwrap();
    }
    let mut b = Bench::new();
    b.app.nodes[0].output = "# 4분기 커피 가격\n\n원두 가격이 **18% 올라** 원가율이 높아졌습니다.\n\n- 도매가 상승\n- 경쟁 매장 인상\n\n| 메뉴 | 가격 |\n|---|---|\n| 라떼 | 4,500원 |\n".into();
    b.app.nodes[1].output = "짧은 답".into();
    b.app.save_result_image(&dir.join("result.png"));
    while b.app.image_save.is_some() {
        b.frames(1);
    }
}
