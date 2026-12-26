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

    /// Presses and lets go of a key named as in the settings ("Ctrl+Shift+P"), sent as
    /// egui-winit sends it: Ctrl+C, X and V (and Shift+Delete) as clipboard events in place of
    /// the key, and a key that types, without Ctrl, followed by its text.
    fn key(&mut self, name: &str) {
        let c = Chord::parse(name).unwrap();
        let m = egui::Modifiers {
            alt: c.alt,
            ctrl: c.ctrl,
            shift: c.shift,
            mac_cmd: false,
            command: c.ctrl,
        };
        let clipboard = match c.key {
            egui::Key::C if m.command_only() => Some(egui::Event::Copy),
            egui::Key::X if m.command_only() => Some(egui::Event::Cut),
            egui::Key::V if m.command_only() => Some(egui::Event::Paste("붙인 글".into())),
            egui::Key::Delete if m.shift && !m.ctrl => Some(egui::Event::Cut),
            _ => None,
        };
        let mut press = vec![egui::Event::ModifiersChanged(m)];
        match clipboard {
            Some(event) => press.push(event),
            None => {
                press.push(key_event(c.key, true, m));
                press.extend(
                    typed_text(c.key, c.shift)
                        .filter(|_| !c.ctrl)
                        .map(egui::Event::Text),
                );
            }
        }
        self.events(press);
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

/// The text a key types on a US layout, as egui-winit sends it after the key.
fn typed_text(key: egui::Key, shift: bool) -> Option<String> {
    use egui::Key as K;
    match key {
        K::ArrowDown | K::ArrowLeft | K::ArrowRight | K::ArrowUp => None,
        K::Space => Some(" ".into()),
        K::Minus => Some("-".into()),
        _ => {
            let mut chars = key.symbol_or_name().chars();
            let c = chars.next()?;
            chars.next().is_none().then(|| {
                if shift {
                    c.to_string()
                } else {
                    c.to_lowercase().to_string()
                }
            })
        }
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

/// Starts picking a new key for `cmd` as a person does: a click on its key in the shortcut
/// window (open), which must be in sight.
fn press_key_button(b: &mut Bench, cmd: Cmd) {
    let label = format!("{}: 단축키", cmd.title(b.app.config.lang));
    let at = widget(b, |n| n.label() == Some(label.as_str()))
        .unwrap_or_else(|| panic!("no button {label}"));
    click(b, at, 1);
    b.frames(1);
    assert_eq!(
        b.app.keys.capture,
        Some(cmd),
        "the click did not start picking"
    );
}

#[test]
fn a_key_is_changed_by_pressing_a_new_one() {
    let mut b = Bench::new();
    b.key("F1");
    assert!(b.app.shortcuts_open);
    // A key another command has is refused, and named.
    press_key_button(&mut b, Cmd::NewDoc);
    b.key("Ctrl+G");
    assert_eq!(b.app.keys.capture, Some(Cmd::NewDoc));
    assert!(b.app.keys.capture_note.contains("선택을 그룹으로"));
    // Ctrl+C comes as a copy, not as a key: refused all the same.
    b.key("Ctrl+C");
    assert!(b.app.keys.capture_note.contains("지정할 수 없습니다"));
    b.key("F10");
    assert_eq!(b.app.keys.capture, None);
    assert_eq!(b.app.config.keymap["new-document"], "F10");
    b.key("F1");
    assert!(!b.app.shortcuts_open);
    b.key("F10");
    assert!(b.app.new_confirm_open);
    b.app.new_confirm_open = false;
    b.frames(1);
    // Kept in the file, and left out of a shared one.
    let text = b.app.snapshot().to_json().unwrap();
    let back = crate::store::StoredDoc::from_json(&text).unwrap();
    assert_eq!(back.config.keymap["new-document"], "F10");
    assert!(back.for_sharing().config.keymap.is_empty());
    // Back to the table's keys: not while another command has one of them.
    b.app
        .set_key(Cmd::Undo, Chord::parse("F12").unwrap())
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
    for spec in TABLE.iter() {
        let title = format!("{}: 단축키", spec.cmd.title(app.config.lang));
        let times = found.iter().filter(|l| **l == title).count();
        assert_eq!(times, 1, "{title} in {found:?}");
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
    let field = b.ctx.read_response(crate::cards::symbol_text_id(id));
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

// ── 12-19 cards ──

/// Text of every galley one real frame draws.
fn drawn(b: &mut Bench) -> Vec<String> {
    let out = crate::theme::test_pass(&b.ctx, frame_input(screen_rect(), vec![]), |ctx| {
        b.app.update(ctx, &mut b.frame);
    });
    drawn_texts(&out)
}

/// C1 as it happens: a narrow English card that starts running. Its rows want more than a
/// standard card, the learned width came to 299.46, and the next `f32::clamp` panicked
/// (min 300.46 > max 300): the release build closed the app.
#[test]
fn a_narrow_running_card_lays_out() {
    use crate::i18n::Lang;
    let mut ran = 0;
    for lang in [Lang::En, Lang::De, Lang::Ko, Lang::Fr, Lang::Ru] {
        for w in [0.3_f32, 0.4, 0.5] {
            let mut b = alone(crate::node::CardView::Whole, "답", 1.0);
            b.app.config.lang = lang;
            b.app.nodes[0].width_scale = w;
            b.app.nodes[0].prompt = "p".into();
            let id = b.app.nodes[0].id;
            b.app.spawn_generate(id);
            for _ in 0..6 {
                b.frames(1);
                ran += usize::from(b.app.pending.contains_key(&id));
            }
        }
    }
    assert!(ran > 0, "setup: no card ever ran");
}

/// C2: a tile of a few pixels is moved and opened like any tile. Its resize edges covered
/// all of it, and a double click reset its size instead of opening it.
#[test]
fn a_speck_of_a_tile_is_moved_and_opened() {
    let mut b = Bench::new();
    b.app.nodes[3].width_scale = 0.05;
    b.app.nodes[3].size = Some([15.0, 15.0]);
    b.app.zoom = 0.4;
    b.frames(2);
    let mid = |b: &Bench| {
        let r = b.rect(4);
        egui::pos2((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0)
    };
    let r = b.rect(4);
    assert!(r[2] - r[0] < 7.0 && r[3] - r[1] < 7.0, "setup: {r:?}");
    let pos = b.app.nodes[3].pos;
    b.drag(mid(&b), egui::vec2(30.0, 0.0));
    assert!(
        node(&b, 4).pos[0] > pos[0] + 40.0,
        "not moved: {pos:?} {:?}",
        node(&b, 4).pos
    );
    assert_eq!(node(&b, 4).width_scale, 0.05, "resized instead");
    let at = mid(&b);
    click(&mut b, at, 2);
    b.frames(2);
    assert_eq!(
        node(&b, 4).width_scale,
        0.05,
        "the double click reset its size"
    );
    assert!(b.app.zoom > 0.9, "not opened: zoom {}", b.app.zoom);
}

/// C4: a simple or picture card waiting for approval shows the draft to approve, as the
/// whole card does: the two buttons alone asked for a yes to text nobody could read.
#[test]
fn a_simple_or_picture_card_shows_the_draft_it_asks_about() {
    use crate::node::CardView as V;
    for view in [V::Prompt, V::Picture] {
        let mut b = Bench::new();
        b.app.nodes[0].mode = crate::node::NodeMode::Approve;
        b.app.nodes[0].set_view(view);
        b.app.spawn_generate(1);
        b.frames(3);
        let Some((_, draft, _)) = b.app.approvals.get_mut(&1) else {
            panic!("{view:?}: not waiting: {}", b.app.status);
        };
        *draft = "검토할 초안 한 줄".into();
        b.frames(2);
        let box_id = egui::Id::unique(("approval-draft", 1usize));
        assert!(
            b.ctx.read_response(box_id).is_some(),
            "{view:?}: no draft box"
        );
        assert!(
            drawn(&mut b)
                .iter()
                .any(|t| t.contains("검토할 초안 한 줄")),
            "{view:?}: the draft is not shown"
        );
        // Edited there, it is what goes on.
        let r = b.ctx.read_response(box_id).unwrap().rect;
        click(&mut b, r.center(), 1);
        b.text(" 고침");
        assert!(b.app.approvals[&1].1.contains("고침"), "{view:?}");
        // Folded to its title, the card stays a line. (A click raised it: it is no longer
        // first in the list.)
        b.app
            .nodes
            .iter_mut()
            .find(|n| n.id == 1)
            .unwrap()
            .title_only = true;
        b.frames(2);
        let texts = drawn(&mut b);
        let shown: Vec<_> = texts.iter().filter(|t| t.contains("검토할 초안")).collect();
        assert!(shown.is_empty(), "{view:?}: {shown:?}");
    }
}

/// C5: Ctrl+Z in the words under one node's symbol does not bring another node's words.
/// One text box for every node kept the last node's typing in its undo.
#[test]
fn undo_in_a_symbols_words_stays_with_its_node() {
    let mut b = Bench::new();
    let field = open_symbol_menu(&mut b, 1);
    click(&mut b, field, 1);
    b.text("가나");
    // Typing that stays a while is a step of the box's own undo.
    b.frames(80);
    b.key("Enter");
    b.frames(2);
    assert_eq!(node(&b, 1).symbol_text, "가나", "setup");
    let field = open_symbol_menu(&mut b, 2);
    click(&mut b, field, 1);
    b.frames(2);
    b.key("Ctrl+Z");
    b.frames(2);
    assert_eq!(
        node(&b, 2).symbol_text,
        "",
        "node 1's words came into node 2"
    );
}

/// C6: zoomed out, a simple or picture card shown whole again is a tile of a whole card's
/// size, not of the shorter view it was last measured in.
#[test]
fn a_tile_shown_whole_again_is_as_tall_as_a_whole_card() {
    use crate::node::CardView as V;
    for (view, key) in [(V::Prompt, "S"), (V::Picture, "I")] {
        let mut b = Bench::new();
        b.app.nodes[0].set_view(view);
        b.frames(3);
        let short = b.app.nodes[0].size.unwrap()[1];
        b.app.zoom = 0.4;
        b.frames(2);
        b.pick(&[1]);
        b.key(key);
        b.frames(2);
        assert_eq!(node(&b, 1).view(), V::Whole, "{key}");
        let r = b.rect(1);
        let tall = (r[3] - r[1]) / 0.4;
        assert!(
            tall > short + 100.0,
            "{view:?}: tile {tall} as the short card {short}"
        );
        // Laid out again, it measures what it is.
        b.app.zoom = 1.0;
        b.frames(3);
        assert!(node(&b, 1).size.unwrap()[1] > short + 50.0, "{view:?}");
    }
}

/// C7: a narrow card's text is back to its size once a state that needed more width ends
/// (switched off and on again). The width learned only grew, for the rest of the session.
#[test]
fn a_narrow_cards_text_comes_back_after_it_was_off() {
    let mut b = alone(crate::node::CardView::Whole, "답", 1.0);
    b.app.config.lang = crate::i18n::Lang::En;
    b.app.nodes[0].width_scale = 0.4;
    b.frames(6);
    let id = b.app.nodes[0].id;
    let tall = |b: &Bench| {
        let r = b.rect(id);
        r[3] - r[1]
    };
    let before = tall(&b);
    b.app.nodes[0].enabled = false;
    b.frames(6);
    let off = tall(&b);
    assert!(
        off < before - 2.0,
        "setup: off needed no more width ({before} → {off})"
    );
    b.app.nodes[0].enabled = true;
    b.frames(6);
    let after = tall(&b);
    assert!(
        (after - before).abs() < 1.0,
        "{before} → off {off} → on {after}"
    );
}

/// C8: on a card shorter than the output port reaches, a press around its bottom right
/// corner resizes it or starts a link, never both at once.
#[test]
fn a_short_cards_corner_does_not_link_and_resize_at_once() {
    let mut b = alone(crate::node::CardView::Prompt, "", 1.0);
    let id = b.app.nodes[0].id;
    let scales = (0.2, 0.05);
    let mut both = Vec::new();
    let mut resized = 0;
    for dy in [-8.0_f32, -4.0, -2.0, 1.0, 2.5, 3.5] {
        for dx in [-8.0_f32, -4.0, -2.0, 1.0, 2.5, 3.5] {
            (b.app.nodes[0].width_scale, b.app.nodes[0].height_scale) = scales;
            b.app.linking = None;
            b.frames(3);
            let r = b.rect(id);
            assert!(r[3] - r[1] < 2.0 * crate::node::PORT_HIT, "setup: {r:?}");
            let at = egui::pos2(r[2] + dx, r[3] + dy);
            b.events(vec![egui::Event::PointerMoved(at)]);
            b.events(vec![egui::Event::PointerMoved(at)]);
            b.events(vec![left_button(at, true)]);
            let linking = b.app.linking.is_some();
            for i in 1..=3 {
                let p = at + egui::vec2(8.0, 6.0) * (i as f32 / 3.0);
                b.events(vec![egui::Event::PointerMoved(p)]);
            }
            b.events(vec![left_button(at + egui::vec2(8.0, 6.0), false)]);
            b.frames(1);
            let n = &b.app.nodes[0];
            let grew = (n.width_scale, n.height_scale) != scales;
            resized += usize::from(grew);
            if linking && grew {
                both.push((dx, dy));
            }
        }
    }
    assert!(resized > 0, "setup: no press resized the card");
    assert!(both.is_empty(), "linked and resized at once from {both:?}");
}

/// C9: a picture without a card that waits to try again says so: the wait showed only in
/// the title bar, which it does not have.
#[test]
fn an_image_only_node_shows_its_retry_wait() {
    let mut b = alone(crate::node::CardView::Image, "", 1.0);
    let id = b.app.nodes[0].id;
    b.app.runctl.retry.insert(
        id,
        crate::runctl::RetryWait {
            due: std::time::Instant::now() + std::time::Duration::from_secs(30),
        },
    );
    b.frames(2);
    let texts = drawn(&mut b);
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("재시도 ") && t.ends_with('초')),
        "{texts:?}"
    );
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

// ── Regression tests from the 2026-12-19 analysis ──
// Each failed before its fix (docs/FULL_ANALYSIS_2026-12-19.md).

/// K2: with the leader waiting, Ctrl+S is not the leader's "S".
#[test]
fn repro_1219_k2_ctrl_key_is_not_a_leader_letter() {
    let mut b = Bench::new();
    b.key("Space");
    assert_eq!(b.app.keys.leader, Some(None), "setup: leader not waiting");
    b.key("Ctrl+S");
    assert!(
        !matches!(b.app.keys.leader, Some(Some(_))),
        "Ctrl+S was read as the leader's S: {:?}",
        b.app.keys.leader
    );
}

/// K2b: with card letters showing, Ctrl+<letter> does not pick that card.
#[test]
fn repro_1219_k2b_ctrl_key_is_not_a_hint_letter() {
    let mut b = Bench::new();
    b.key("G");
    let labels = b
        .app
        .keys
        .hints
        .as_ref()
        .expect("setup: no hints")
        .labels
        .clone();
    let (label, id) = labels
        .iter()
        .map(|(id, l)| (l.clone(), *id))
        .next()
        .expect("setup: no label");
    assert_eq!(label.chars().count(), 1, "setup: label {label:?}");
    b.key(&format!("Ctrl+{}", label.to_uppercase()));
    // Ctrl+A ends the letters and is its own command (select all), not card A's letter.
    assert!(b.app.keys.hints.is_none(), "the letters still wait");
    assert_ne!(
        b.picked(),
        [id],
        "Ctrl+{label} picked card {id}: {:?}",
        b.picked()
    );
}

/// K3: a letter as the palette's key does not close the palette when typed in its search.
#[test]
fn repro_1219_k3_palette_letter_key_can_be_typed() {
    let mut b = Bench::new();
    b.app
        .set_key(Cmd::Palette, Chord::parse("P").unwrap())
        .unwrap();
    b.key("P");
    b.frames(2);
    assert!(b.app.keys.palette.is_some(), "setup: palette not open");
    b.events(vec![
        key_event(egui::Key::P, true, egui::Modifiers::NONE),
        egui::Event::Text("p".into()),
    ]);
    b.events(vec![key_event(egui::Key::P, false, egui::Modifiers::NONE)]);
    b.frames(1);
    assert!(b.app.keys.palette.is_some(), "typing p closed the palette");
}

/// R10: a new document starts with every result showing.
#[test]
fn repro_1219_r10_new_document_forgets_the_filter() {
    let mut b = Bench::new();
    b.app.results_filter = crate::cards::ResultsFilter::Failed;
    b.app.reset_workspace();
    assert!(
        b.app.results_filter == crate::cards::ResultsFilter::All,
        "the failed-only filter outlived the document"
    );
}

/// L2: Esc closes the window in front (the shortcuts opened over the settings).
#[test]
fn repro_1219_l2_esc_closes_the_front_window() {
    let mut b = Bench::new();
    b.app.show_settings = true;
    b.frames(3);
    b.key("F1");
    b.frames(3);
    assert!(
        b.app.shortcuts_open && b.app.show_settings,
        "setup: shortcuts {} settings {}",
        b.app.shortcuts_open,
        b.app.show_settings
    );
    b.events(vec![key_event(
        egui::Key::Escape,
        true,
        egui::Modifiers::NONE,
    )]);
    b.events(vec![key_event(
        egui::Key::Escape,
        false,
        egui::Modifiers::NONE,
    )]);
    b.frames(1);
    assert!(
        !b.app.shortcuts_open && b.app.show_settings,
        "Esc: shortcuts open {} · settings open {}",
        b.app.shortcuts_open,
        b.app.show_settings
    );
}

/// I1: what a failed, skipped, rejected or cancelled node shows is known as a failure in
/// every UI language.
#[test]
fn repro_1219_i1_failures_are_known_in_every_language() {
    let keys: [&'static str; 6] = [
        "[오류] {e}",
        "[오류] {e}{hint}",
        "[취소됨] {e}",
        "[거절됨] {e}",
        "[건너뜀] 연결된 이전 노드가 실패했습니다.",
        "[건너뜀] 앞 노드에서 사람이 거절했습니다.",
    ];
    let mut missed: Vec<String> = Vec::new();
    let mut langs = std::collections::BTreeSet::new();
    for lang in crate::i18n::Lang::ALL {
        for key in keys {
            let out = crate::i18n::t(lang, key)
                .replace("{e}", "x")
                .replace("{hint}", "");
            if !crate::node::is_failed_output(&out) {
                missed.push(format!("{}:{out}", lang.code()));
                langs.insert(lang.code());
            }
        }
    }
    assert!(
        missed.is_empty(),
        "{} outputs in {} languages are not failures: {:?} … {:?}",
        missed.len(),
        langs.len(),
        langs,
        &missed[..missed.len().min(8)]
    );
}

/// I1b: the whole path. A node that fails in a German UI is a failed node.
#[test]
fn repro_1219_i1b_a_failed_node_is_failed_in_german() {
    let mut b = Bench::new();
    b.app.config.lang = crate::i18n::Lang::De;
    b.app.nodes[0].mode = crate::node::NodeMode::FileRead;
    b.app.nodes[0].prompt = "no-such-file-1219.txt".into();
    b.app.spawn_node(1);
    for _ in 0..400 {
        b.app.poll_jobs();
        if b.app.pending.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let out = b.app.nodes[0].output.clone();
    assert!(!out.is_empty(), "setup: no output");
    assert!(
        crate::node::is_failed_output(&out),
        "not seen as a failure: {out:?}"
    );
}

/// I2: the example the system output node shows is a sentence it understands, in every
/// language (as typed after the "e.g." that leads it).
#[test]
fn repro_1219_i2_the_system_output_example_works_in_every_language() {
    let key: &'static str = "예: 바탕화면에 회의록을 워드와 PDF로 저장해줘";
    let mut bad: Vec<String> = Vec::new();
    for lang in crate::i18n::Lang::ALL {
        let hint = crate::i18n::t(lang, key);
        let words: Vec<&str> = hint.split_whitespace().collect();
        // The example without its lead-in of up to three words ("e.g.", "z. B.", "p. ej.").
        let ok = (0..words.len().min(4)).any(|skip| {
            let typed = words[skip..].join(" ");
            let typed = typed.trim_start_matches([':', '：', ' ']).to_string();
            crate::sysout::locations(&typed, "회의록")
                .iter()
                .filter(|l| {
                    let l = l.to_lowercase();
                    l.ends_with(".docx") || l.ends_with(".pdf")
                })
                .count()
                == 2
        });
        if !ok {
            bad.push(format!("{}:{hint}", lang.code()));
        }
    }
    assert!(
        bad.is_empty(),
        "{} languages show an example that is not understood: {:?}",
        bad.len(),
        &bad[..bad.len().min(6)]
    );
}

/// F1: a card's own picture is still there after its document is saved and opened again.
#[test]
fn repro_1219_f1_reopening_keeps_a_cards_picture() {
    let mut b = Bench::new();
    let dir = std::env::temp_dir().join(format!("repro1219-f1-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let picture = dir.join("logo.png");
    std::fs::write(&picture, b"not a real png").unwrap();
    b.app.nodes[0].image_path = Some(picture.display().to_string());
    let doc = dir.join("mine.json");
    assert!(
        b.app.save_document_to(&doc),
        "setup: save failed: {}",
        b.app.status
    );
    assert!(
        b.app.open_from_path(&doc),
        "setup: open failed: {}",
        b.app.status
    );
    let kept = b
        .app
        .nodes
        .iter()
        .find(|n| n.id == 1)
        .unwrap()
        .image_path
        .clone();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(kept, Some(picture.display().to_string()));
}

fn c1_case(
    lang: crate::i18n::Lang,
    mode: crate::node::NodeMode,
    w: f32,
    zoom: f32,
    seed: Option<f32>,
) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut b = alone(crate::node::CardView::Whole, "답", zoom);
        b.app.config.lang = lang;
        {
            let n = &mut b.app.nodes[0];
            n.mode = mode;
            n.width_scale = w;
        }
        b.frames(3);
        if let Some(seed) = seed {
            let n = &b.app.nodes[0];
            let key = crate::cards::need_key(n, lang, false, false);
            b.ctx.data_mut(|d| d.insert_temp(key, seed));
        }
        b.frames(2);
        // Wider rows: a long answer without a break, a long title, the card switched off.
        b.app.nodes[0].output = "W".repeat(300);
        b.frames(3);
        b.app.nodes[0].title = "T".repeat(120);
        b.frames(3);
        b.app.nodes[0].enabled = false;
        b.frames(3);
        b.app.zoom = (zoom * 1.7).min(4.0);
        b.frames(3);
        b.app.zoom = zoom;
        b.app.nodes[0].width_scale = w * 0.6;
        b.frames(3);
    }))
    .is_err()
}

/// K1 (again, with the page already open folding instead): Alt+1 while typing must not
/// type "1" into the prompt.
#[test]
fn repro_1219_k1b_alt_digit_is_not_typed() {
    let mut b = Bench::new();
    b.app.nodes[0].title_only = true;
    b.pick(&[1]);
    b.key("Enter");
    b.frames(3);
    let field = egui::Id::unique(("card-prompt", 1usize));
    assert!(
        b.ctx.memory(|m| m.has_focus(field)),
        "setup: prompt not in focus"
    );
    let before = b.app.menu_page;
    let m = egui::Modifiers {
        alt: true,
        ..Default::default()
    };
    b.events(vec![
        egui::Event::ModifiersChanged(m),
        key_event(egui::Key::Num1, true, m),
        egui::Event::Text("1".into()),
    ]);
    b.events(vec![
        key_event(egui::Key::Num1, false, m),
        egui::Event::ModifiersChanged(egui::Modifiers::NONE),
    ]);
    b.frames(1);
    assert_ne!(b.app.menu_page, before, "setup: the page key did nothing");
    assert_eq!(
        b.app.nodes[0].prompt, "p",
        "Alt+1 was typed into the prompt"
    );
}

fn files_named(
    root: &std::path::Path,
    name: &str,
    depth: u32,
    found: &mut Vec<std::path::PathBuf>,
) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() && depth > 0 {
            files_named(&p, name, depth - 1, found);
        } else if p.file_name().is_some_and(|n| n == name) {
            found.push(p);
        }
    }
}

/// F3: "save as" on a document from a file copies that document's history, not a folder
/// the file's `doc_id` names.
#[test]
fn repro_1219_f3_save_as_copies_no_folder_the_file_names() {
    let mut b = Bench::new();
    let dir = std::env::temp_dir().join(format!("repro1219-f3-{}", std::process::id()));
    let outside = dir.join("outside");
    std::fs::create_dir_all(outside.join("sub")).unwrap();
    std::fs::write(outside.join("secret-1219.txt"), b"mine").unwrap();
    std::fs::write(outside.join("sub").join("secret-1219.txt"), b"mine too").unwrap();
    // A file from elsewhere whose document id is a folder of this PC.
    b.app.extras.doc_id = outside.display().to_string();
    let one = dir.join("one.json");
    assert!(b.app.save_document_to(&one), "setup: {}", b.app.status);
    b.app.reset_workspace();
    assert!(b.app.open_from_path(&one), "setup: {}", b.app.status);
    let id_from_file = b.app.extras.doc_id.clone();
    let two = dir.join("two.json");
    assert!(b.app.save_document_to(&two), "setup: {}", b.app.status);
    let store = crate::store::store_path().expect("setup: no store path");
    let mut found = Vec::new();
    files_named(store.parent().unwrap(), "secret-1219.txt", 6, &mut found);
    let _ = std::fs::remove_dir_all(&dir);
    for f in &found {
        let _ = std::fs::remove_file(f);
    }
    assert!(
        found.is_empty(),
        "doc_id from the file was {id_from_file:?}; copied into the app's folders: {found:?}"
    );
}

/// C1, the short way: a card whose learned width is between 299 and 300, then a row
/// wider than the card.
#[test]
fn repro_1219_c1b_seeded_need() {
    // The panic hook stays as it is: a silent one is process-wide and hid the failure
    // messages of every test running beside this one.
    let mut seeded: Vec<String> = Vec::new();
    let mut cases = 0;
    for lang in [crate::i18n::Lang::Ko, crate::i18n::Lang::De] {
        for w in [0.5_f32, 0.9] {
            for zoom in [1.0_f32, 1.6] {
                cases += 1;
                if c1_case(lang, crate::node::NodeMode::ALL[0], w, zoom, Some(299.5)) {
                    seeded.push(format!("{} w{w} z{zoom}", lang.code()));
                }
            }
        }
    }
    let mut natural: Vec<String> = Vec::new();
    let mut n_cases = 0;
    for lang in [crate::i18n::Lang::De, crate::i18n::Lang::Ru] {
        for mode in crate::node::NodeMode::ALL {
            n_cases += 1;
            if c1_case(lang, mode, 0.5, 1.0, None) {
                natural.push(format!("{} {}", lang.code(), mode.label()));
            }
        }
    }
    assert!(
        seeded.is_empty() && natural.is_empty(),
        "seeded(299.5) panics {}/{cases}: {seeded:?} · natural panics {}/{n_cases}: {:?}",
        seeded.len(),
        natural.len(),
        &natural[..natural.len().min(8)]
    );
}

// ── 12-19 keys: the fixes of docs/FULL_ANALYSIS_2026-12-19.md §2.2 and L1, L2, L9 ──

/// A run that goes on until it is cancelled: node 1 waits on a job that never answers.
/// Keep the sender: dropped, the job counts as ended.
fn start_endless_run(b: &mut Bench) -> std::sync::mpsc::Sender<JobResult> {
    let (tx, rx) = std::sync::mpsc::channel();
    b.app.pending.insert(1, pending_tool_job(rx, 600));
    b.app.batch = running_batch(vec![1], Vec::new());
    tx
}

fn running(b: &Bench) -> bool {
    b.app.batch.is_active() && b.app.pending.contains_key(&1)
}

/// A document file of its own in the temp folder, gone with the value.
struct DocFile(std::path::PathBuf);

impl DocFile {
    fn new(tag: &str) -> DocFile {
        DocFile(
            std::env::temp_dir().join(format!("symphony-keys-{}-{tag}.json", std::process::id())),
        )
    }
}

impl Drop for DocFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn focus_prompt(b: &mut Bench, id: usize) -> egui::Id {
    b.app
        .nodes
        .iter_mut()
        .find(|n| n.id == id)
        .unwrap()
        .title_only = true;
    b.pick(&[id]);
    b.key("Enter");
    b.frames(3);
    let field = egui::Id::unique(("card-prompt", id));
    assert!(
        b.ctx.memory(|m| m.has_focus(field)),
        "setup: prompt not in focus"
    );
    field
}

/// K1: a key given to a command that works while typing (Alt+M on "save") runs it and types
/// nothing into the prompt that has the cursor.
#[test]
fn a_command_key_types_nothing_into_the_prompt() {
    let doc = DocFile::new("k1");
    let mut b = Bench::new();
    b.app
        .set_key(Cmd::Save, Chord::parse("Alt+M").unwrap())
        .unwrap();
    b.app.config.doc_path = doc.0.display().to_string();
    focus_prompt(&mut b, 1);
    b.key("Alt+M");
    assert!(doc.0.exists(), "Alt+M did not save: {}", b.app.status);
    assert_eq!(
        b.app.nodes[0].prompt, "p",
        "Alt+M was typed into the prompt"
    );
    // A plain letter is still typed.
    b.key("Q");
    assert_eq!(b.app.nodes[0].prompt, "pq");
}

/// K2: a key with Ctrl, Alt or an F key ends the leader's wait and is its own command.
#[test]
fn a_ctrl_key_ends_the_leaders_wait_and_runs() {
    let doc = DocFile::new("k2");
    let mut b = Bench::new();
    b.app.config.doc_path = doc.0.display().to_string();
    b.key("Space");
    b.key("Ctrl+S");
    assert!(b.app.keys.leader.is_none(), "still waiting");
    assert!(doc.0.exists(), "Ctrl+S did not save: {}", b.app.status);
    // An F key too, with the leader or the letters waiting.
    b.key("Space");
    b.key("F1");
    assert!(b.app.keys.leader.is_none() && b.app.shortcuts_open);
    b.key("F1");
    b.key("G");
    assert!(b.app.keys.hints.is_some(), "setup");
    b.pick(&[2]);
    b.key("Alt+ArrowLeft");
    assert!(b.app.keys.hints.is_none());
    assert_eq!(b.picked(), [1], "Alt+← went to the card on the left");
}

/// K2: letters no card in sight wears can no longer be pressed, so they stop waiting.
#[test]
fn letters_with_no_card_in_sight_stop_waiting() {
    let mut b = Bench::new();
    b.key("G");
    assert!(b.app.keys.hints.is_some(), "setup");
    b.app.canvas = [-9000.0, -9000.0];
    b.frames(1);
    assert!(
        b.app.keys.hints.is_none(),
        "the letters wait for cards out of sight"
    );
    assert!(!b.app.status.is_empty());
    // With some still in sight they wait.
    b.app.canvas = Bench::new().app.canvas;
    b.frames(1);
    b.key("G");
    b.app.nodes.retain(|n| n.id != 1);
    b.frames(1);
    assert!(b.app.keys.hints.is_some());
}

/// K4: "letters on the cards" picked in the palette letters the cards under the palette too.
#[test]
fn letters_from_the_palette_reach_the_cards_under_it() {
    let mut b = Bench::new();
    // Card 4 under the middle of the screen, where the palette is.
    b.app.nodes[3].pos = [380.0, 240.0];
    b.frames(2);
    b.key("G");
    let by_key = b.app.keys.hints.as_ref().unwrap().labels.len();
    b.key("Escape");
    b.key("Ctrl+K");
    b.frames(2);
    let palette = b
        .ctx
        .memory(|m| m.area_rect(egui::Id::unique("modal-palette")))
        .expect("setup: no palette");
    let corner = b.rect(4);
    assert!(
        palette.contains(egui::pos2(corner[0] + 2.0, corner[1] + 2.0)),
        "setup: card 4 {corner:?} is not under the palette {palette:?}"
    );
    b.text(&Cmd::Hint.title(b.app.config.lang));
    b.key("Enter");
    let hints = b.app.keys.hints.as_ref().expect("no letters");
    assert_eq!(hints.labels.len(), by_key, "{:?}", hints.labels);
    assert!(hints.labels.iter().any(|(id, _)| *id == 4));
}

/// K5: a click outside the shortcut window stops picking a key; keys after it are the
/// canvas's again.
#[test]
fn a_click_elsewhere_stops_picking_a_key() {
    let mut b = Bench::new();
    b.key("F1");
    press_key_button(&mut b, Cmd::NewDoc);
    let c = b.app.central_rect.unwrap();
    click(&mut b, egui::pos2(c[2] - 30.0, c[3] - 30.0), 1);
    assert_eq!(
        b.app.keys.capture, None,
        "still picking after a click on the canvas"
    );
    b.key("F10");
    assert!(b.app.config.keymap.is_empty(), "{:?}", b.app.config.keymap);
    // A click in the window itself keeps it.
    press_key_button(&mut b, Cmd::NewDoc);
    let window = b
        .ctx
        .memory(|m| m.area_rect(egui::Id::unique("shortcuts-window")))
        .unwrap();
    click(&mut b, window.left_bottom() + egui::vec2(20.0, -8.0), 1);
    assert_eq!(b.app.keys.capture, Some(Cmd::NewDoc));
}

/// K6: Ctrl+X while a key is picked says it cannot be used, and cuts no card, even with the
/// pointer on the canvas.
#[test]
fn ctrl_x_while_picking_a_key_cuts_nothing() {
    let mut b = Bench::new();
    b.key("F1");
    press_key_button(&mut b, Cmd::NewDoc);
    b.app.selected = [1].into_iter().collect();
    let c = b.app.central_rect.unwrap();
    let on_canvas = egui::pos2(c[2] - 30.0, c[3] - 30.0);
    b.events(vec![egui::Event::PointerMoved(on_canvas)]);
    b.frames(1);
    assert!(
        !b.app.pointer_over_window(&b.ctx),
        "setup: pointer on a window"
    );
    b.key("Ctrl+X");
    assert_eq!(b.app.nodes.len(), 4, "the selected card was cut");
    assert!(
        b.app.keys.capture_note.contains("Ctrl+X"),
        "{}",
        b.app.keys.capture_note
    );
    assert_eq!(b.app.keys.capture, Some(Cmd::NewDoc));
    b.key("Ctrl+V");
    assert_eq!(b.app.nodes.len(), 4, "the clipboard was pasted");
    assert!(b.app.keys.capture_note.contains("Ctrl+V"));
}

/// K9: with the leader key or the delete key changed, the shortcut window and the status line
/// name the keys there are now.
#[test]
fn hints_name_the_leader_and_delete_keys_there_are_now() {
    let mut b = Bench::new();
    b.app
        .set_key(Cmd::Leader, Chord::parse("F11").unwrap())
        .unwrap();
    b.app.shortcuts_open = true;
    b.frames(2);
    let (app, frame) = (&mut b.app, &mut b.frame);
    let rows = labels_containing(&b.ctx, "Space", |ctx| app.update(ctx, frame));
    assert!(rows.iter().any(|l| l == "F11 Space"), "{rows:?}");
    assert!(!rows.iter().any(|l| l == "Space Space"), "{rows:?}");
    b.app.shortcuts_open = false;
    b.app
        .set_key(Cmd::Delete, Chord::parse("Ctrl+Delete").unwrap())
        .unwrap();
    b.frames(1);
    b.pick(&[1, 2]);
    b.key("Ctrl+Delete");
    assert!(b.app.status.contains("Ctrl+Delete"), "{}", b.app.status);
    assert_eq!(b.app.nodes.len(), 4);
    // No key at all: the sequence that reaches it.
    b.app.config.keymap.insert("delete".into(), String::new());
    b.frames(1);
    b.app.confirm_multi_delete = None;
    b.keys("F11 N X");
    assert!(b.app.status.contains("F11 N X"), "{}", b.app.status);
}

/// K10: a text box clicked while the palette is open takes the cursor (the palette closes),
/// instead of the palette taking it back every frame.
#[test]
fn a_text_box_clicked_takes_the_cursor_from_the_palette() {
    let mut b = Bench::new();
    b.key("Ctrl+K");
    b.frames(2);
    assert!(b.app.keys.palette.is_some(), "setup");
    // Card 2's prompt, at its right end, beside the palette.
    let field = egui::Id::unique(("card-prompt", 2usize));
    let r = b.ctx.read_response(field).expect("setup: no prompt").rect;
    let at = egui::pos2(r.right() - 8.0, r.center().y);
    let palette = b
        .ctx
        .memory(|m| m.area_rect(egui::Id::unique("modal-palette")))
        .unwrap();
    assert!(
        !palette.contains(at),
        "setup: {at:?} is on the palette {palette:?}"
    );
    click(&mut b, at, 1);
    b.frames(2);
    assert!(
        b.ctx.memory(|m| m.has_focus(field)),
        "the palette took the cursor back"
    );
    assert!(b.app.keys.palette.is_none());
    b.text("x");
    assert!(node(&b, 2).prompt.contains('x'), "{}", node(&b, 2).prompt);
    // Opened from a prompt with the cursor, it takes the cursor and stays.
    b.key("Escape");
    focus_prompt(&mut b, 1);
    b.key("Ctrl+K");
    b.frames(2);
    assert!(
        b.app.keys.palette.is_some(),
        "opened from a prompt, it closed"
    );
    let search = egui::Id::unique("palette-query");
    assert!(b.ctx.memory(|m| m.has_focus(search)));
}

/// K11: Enter held after it opened the prompt types no new lines there.
#[test]
fn enter_held_types_no_new_lines() {
    let mut b = Bench::new();
    b.app.nodes[0].title_only = true;
    b.pick(&[1]);
    let none = egui::Modifiers::NONE;
    b.events(vec![key_event(egui::Key::Enter, true, none)]);
    b.frames(3);
    let field = egui::Id::unique(("card-prompt", 1usize));
    assert!(
        b.ctx.memory(|m| m.has_focus(field)),
        "setup: prompt not in focus"
    );
    // The key's auto-repeat: presses with no release between.
    for _ in 0..3 {
        b.events(vec![key_event(egui::Key::Enter, true, none)]);
    }
    assert_eq!(b.app.nodes[0].prompt, "p", "the held Enter was typed");
    b.events(vec![key_event(egui::Key::Enter, false, none)]);
    b.key("Enter");
    assert_eq!(
        b.app.nodes[0].prompt.matches('\n').count(),
        1,
        "a new press is typed"
    );
}

/// K12: Esc while a batch runs leaves the palette, the leader, the letters and a window,
/// each in one press; only two plain presses with nothing else to leave stop the run.
#[test]
fn esc_while_a_batch_runs_leaves_one_thing_at_a_time() {
    let mut b = Bench::new();
    let _job = start_endless_run(&mut b);
    b.frames(1);
    assert!(running(&b), "setup");
    for (open, what) in [
        ("Ctrl+K", "palette"),
        ("Space", "leader"),
        ("G", "letters"),
        ("F1", "window"),
    ] {
        b.key(open);
        b.key("Escape");
        let left = b.app.keys.palette.is_none()
            && b.app.keys.leader.is_none()
            && b.app.keys.hints.is_none()
            && !b.app.shortcuts_open;
        assert!(left, "Esc did not leave the {what}");
        assert!(running(&b), "Esc on the {what} stopped the run");
    }
    b.key("Escape");
    assert!(running(&b), "one Esc stopped the run");
    b.key("Escape");
    assert!(!running(&b), "two did not");
}

/// L1: Shift+Esc stops the run whatever window is open, and leaves the window; a plain Esc
/// closes the window and leaves the run.
#[test]
fn shift_esc_stops_the_run_with_any_window_open() {
    use crate::winreg::Win;
    for win in [Win::Settings, Win::History, Win::Palette] {
        let mut b = Bench::new();
        let _job = start_endless_run(&mut b);
        win.open_for_test(&mut b.app);
        b.frames(2);
        b.key("Escape");
        assert!(!win.is_open(&b.app), "{win:?}: Esc did not close it");
        assert!(running(&b), "{win:?}: Esc stopped the run");
        win.open_for_test(&mut b.app);
        b.frames(2);
        b.key("Shift+Escape");
        assert!(!running(&b), "{win:?}: Shift+Esc did not stop the run");
        assert!(win.is_open(&b.app), "{win:?}: Shift+Esc closed it");
    }
}

/// L9: Esc on the run history lets its records go, as its close button does.
#[test]
fn esc_on_the_run_history_lets_its_records_go() {
    let mut b = Bench::new();
    b.key("Space");
    b.keys("W H");
    b.frames(1);
    assert!(
        b.app.runctl.history_open && b.app.runctl.history.is_some(),
        "setup"
    );
    b.key("Escape");
    assert!(!b.app.runctl.history_open);
    assert!(b.app.runctl.history.is_none(), "the records stay in memory");
}

/// F5, F6 and F7 (run all, run the selection, simple) work while a prompt is typed in, where
/// Ctrl+Enter, Shift+Enter and S are the box's; F6 and F7 are of the card typed in. The keys
/// from before still work on the canvas, and none works behind a dialog.
#[test]
fn run_and_simple_keys_work_while_typing() {
    let typing_in = |id: usize, picked: &[usize]| {
        let mut b = Bench::new();
        b.app.config.provider = crate::store::Provider::Mock;
        b.pick(picked);
        let field = egui::Id::unique(("card-prompt", id));
        b.ctx.memory_mut(|m| m.request_focus(field));
        b.frames(2);
        assert!(crate::app::text_focused(&b.ctx), "setup: not typing");
        b.key("End");
        b.text("새 글");
        assert!(node(&b, id).prompt.contains("새 글"), "setup: not typed");
        b
    };
    let queue = |b: &Bench| {
        let mut q = b.app.batch.queue().to_vec();
        q.sort_unstable();
        q
    };
    let mut b = typing_in(1, &[]);
    b.key("F5");
    assert_eq!(queue(&b), [1, 2, 3, 4], "{}", b.app.status);
    // Another card is the selection: the one typed in is run, not that one.
    let mut b = typing_in(1, &[4]);
    b.key("F6");
    assert_eq!((queue(&b), b.picked()), (vec![1], vec![1]));
    // It is one of the selection: all of it is run.
    let mut b = typing_in(1, &[1, 4]);
    b.key("F6");
    assert_eq!(queue(&b), [1, 4]);
    let mut b = typing_in(1, &[]);
    b.key("F7");
    assert!(node(&b, 1).prompt_only && !node(&b, 2).prompt_only);
    b.key("F7");
    assert!(!node(&b, 1).prompt_only, "again for the whole card");
    // On the canvas, both keys of each.
    for (key, ids) in [
        ("Ctrl+Enter", vec![1, 2, 3, 4]),
        ("F5", vec![1, 2, 3, 4]),
        ("Shift+Enter", vec![2]),
        ("F6", vec![2]),
    ] {
        let mut b = Bench::new();
        b.app.config.provider = crate::store::Provider::Mock;
        b.pick(&[2]);
        b.key(key);
        assert_eq!(queue(&b), ids, "{key}: {}", b.app.status);
    }
    for key in ["S", "F7"] {
        let mut b = Bench::new();
        b.pick(&[2]);
        b.key(key);
        assert!(node(&b, 2).prompt_only, "{key}");
    }
    let mut b = Bench::new();
    b.pick(&[2]);
    b.app.show_settings = true;
    b.frames(2);
    b.keys("F5 F6 F7");
    assert!(!b.app.batch.is_active() && !node(&b, 2).prompt_only);
}
