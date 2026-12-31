//! 12-25: a table, a text, a memo and a picture on the canvas are sources of their own,
//! linked into a node by the dot at their side.
use super::*;
use crate::node::{NodeMode, NoteTable, out_port};
use crate::notelink::link_id;

fn port_of(app: &App, note: usize) -> egui::Pos2 {
    let n = app.notes.iter().find(|n| n.id == note).unwrap();
    let [x, y] = out_port(app.note_box(n));
    egui::pos2(x, y)
}

fn body_of(app: &App, node: usize) -> egui::Pos2 {
    let n = app.nodes.iter().find(|n| n.id == node).unwrap();
    let r = n.last_rect.unwrap();
    egui::pos2((r[0] + r[2]) / 2.0, r[1] + (r[3] - r[1]).min(40.0) / 2.0)
}

fn drag(
    app: &mut App,
    frame: &mut eframe::Frame,
    ctx: &egui::Context,
    from: egui::Pos2,
    to: egui::Pos2,
) {
    let mv = egui::Event::PointerMoved;
    run_frame(app, frame, ctx, vec![mv(from)]);
    run_frame(app, frame, ctx, vec![mv(from), left_button(from, true)]);
    for i in 1..=5 {
        let p = from + (to - from) * (i as f32 / 5.0);
        run_frame(app, frame, ctx, vec![mv(p)]);
    }
    run_frame(app, frame, ctx, vec![left_button(to, false)]);
    run_frame(app, frame, ctx, vec![]);
}

fn picture(tag: &str) -> crate::attach::tests::TestDir {
    let dir = crate::attach::tests::TestDir::new(tag);
    image::RgbImage::from_pixel(40, 30, image::Rgb([200, 30, 30]))
        .save(dir.0.join("사진.png"))
        .unwrap();
    dir
}

/// A table, a text box, a memo and a picture beside one prompt node (id 1).
fn board(app: &mut App, tag: &str) -> [usize; 4] {
    app.add_node("질문".into(), "정리해줘".into(), true);
    // Clear of the menu on the left.
    app.canvas = [290.0, 0.0];
    app.nodes[0].pos = [460.0, 60.0];
    let rows = [["품목", "수량"], ["사과", "3"]];
    let rows = rows.map(|r| r.map(String::from).to_vec()).to_vec();
    let table = app
        .add_table_from_rows(rows, Some([20.0, 20.0]), "표")
        .unwrap();
    let text = app.add_text_box(Some([20.0, 160.0]));
    let memo = app.add_note(Some([20.0, 260.0]));
    let dir = picture(tag);
    let image = app
        .add_image_note(&dir.0.join("사진.png"), Some([20.0, 440.0]))
        .unwrap();
    for (id, words) in [(text, "텍스트 상자의 글"), (memo, "메모의 글")] {
        app.notes.iter_mut().find(|n| n.id == id).unwrap().text = words.into();
    }
    app.note_focus = None;
    [table, text, memo, image]
}

/// Dragged from its dot onto a node, each kind of note is linked, neither note nor canvas
/// moves, and the node is given what each holds. One undo a link; a second link of the same
/// note is told.
fn linked_by_the_dot(zoom: f32) {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let ids = board(&mut app, "linkall");
    app.zoom = zoom;
    for _ in 0..4 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    let places: Vec<[f32; 2]> = app.notes.iter().map(|n| n.pos).collect();
    let canvas = app.canvas;
    for id in ids {
        let (from, to) = (port_of(&app, id), body_of(&app, 1));
        drag(&mut app, &mut frame, &ctx, from, to);
        assert!(
            app.nodes[0].note_inputs.contains(&id),
            "{id}: {}",
            app.status
        );
        assert_eq!(app.linking, None);
    }
    assert_eq!(app.nodes[0].note_inputs, ids);
    assert!(app.nodes[0].inputs.is_empty());
    let now: Vec<[f32; 2]> = app.notes.iter().map(|n| n.pos).collect();
    assert_eq!((now, app.canvas), (places, canvas), "something moved");
    let node = &app.nodes[0];
    let given = crate::node::ancestor_context(node, &app.nodes);
    let texts: Vec<&str> = given.iter().map(|b| b.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "| 품목 | 수량 |\n|---|---|\n| 사과 | 3 |",
            "텍스트 상자의 글",
            "메모의 글"
        ]
    );
    assert_eq!(given[0].source, format!("chain:표 {}", ids[0]));
    assert_eq!(crate::node::direct_inputs(node, &app.nodes).len(), 3);
    let pictures = crate::run::node_images(node, &app.nodes).unwrap();
    assert_eq!(pictures.len(), 1, "sent without the vision box ticked");
    let (from, to) = (port_of(&app, ids[0]), body_of(&app, 1));
    drag(&mut app, &mut frame, &ctx, from, to);
    assert_eq!(app.nodes[0].note_inputs.len(), 4, "linked twice");
    app.undo();
    assert_eq!(app.nodes[0].note_inputs, ids[..3]);
}

#[test]
fn every_kind_of_note_is_linked_by_its_dot() {
    linked_by_the_dot(1.0);
}

/// A test of its own: a second app in one test reads what the first one saved.
#[test]
fn every_kind_of_note_is_linked_zoomed_out() {
    linked_by_the_dot(0.4);
}

/// What is typed in the note later is what the next run gets, and the answer kept for the
/// old words is not used again.
#[test]
fn a_changed_note_changes_what_is_sent() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    let [table, _, memo, image] = board(&mut app, "linkedit");
    let bare = app.node_fingerprint(1).unwrap();
    app.link_note(memo, 1);
    let first = app.node_fingerprint(1).unwrap();
    assert_ne!(bare, first);
    app.notes.iter_mut().find(|n| n.id == memo).unwrap().text = "바뀐 글".into();
    app.refresh_note_feeds();
    let second = app.node_fingerprint(1).unwrap();
    assert_ne!(first, second);
    app.link_note(image, 1);
    let third = app.node_fingerprint(1).unwrap();
    assert_ne!(second, third, "a picture is part of what is asked");
    assert!(!app.batchable(&app.nodes[0]));
    // Its text goes to a template too, by its name.
    app.nodes[0].mode = NodeMode::Template;
    app.nodes[0].prompt = format!("<{{{{메모지 {memo}}}}}>");
    app.link_note(table, 1);
    let docs = crate::node::direct_inputs(&app.nodes[0], &app.nodes);
    let out = crate::exec::render_template(&app.nodes[0].prompt, &docs).unwrap();
    assert_eq!(out, "<바뀐 글>");
}

/// A picture goes only into a mode that looks at pictures.
#[test]
fn a_picture_is_refused_by_a_mode_that_takes_none() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    let [table, .., image] = board(&mut app, "linkmode");
    app.nodes[0].mode = NodeMode::Merge;
    app.link_note(image, 1);
    assert!(app.nodes[0].note_inputs.is_empty());
    assert!(
        app.status.contains("그림을 받지 않습니다"),
        "{}",
        app.status
    );
    app.link_note(table, 1);
    assert_eq!(app.nodes[0].note_inputs, [table]);
}

/// Deleting the note cuts its links, so the next note with its number is not linked; undo
/// brings both back. A click on the line cuts it, and so does "unlink all".
#[test]
fn links_go_with_their_note_and_are_cut_by_a_click() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let [table, text, memo, image] = board(&mut app, "linkcut");
    app.link_note(image, 1);
    app.push_undo();
    app.notes.retain(|n| n.id != image);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    assert!(app.nodes[0].note_inputs.is_empty());
    let again = app.add_note(Some([20.0, 440.0]));
    assert_ne!(again, image, "a deleted note's number is not used again");
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    assert!(app.nodes[0].note_inputs.is_empty());
    app.undo();
    app.undo();
    assert_eq!(app.nodes[0].note_inputs, [image]);
    assert!(app.notes.iter().any(|n| n.id == image && n.is_image()));
    app.nodes[0].note_inputs.clear();
    // The line's middle.
    app.link_note(table, 1);
    app.note_focus = None;
    for _ in 0..3 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    let note = app.notes.iter().find(|n| n.id == table).unwrap();
    let dst = app.nodes[0].last_rect.unwrap();
    let mid = crate::cards::link_geom(app.note_box(note), dst, 0, 1, 1.0).mid;
    let mv = || egui::Event::PointerMoved(mid);
    run_frame(&mut app, &mut frame, &ctx, vec![mv()]);
    run_frame(&mut app, &mut frame, &ctx, vec![mv()]);
    assert_eq!(app.hot_link, Some((link_id(table), 1, 0)));
    run_frame(&mut app, &mut frame, &ctx, vec![left_button(mid, true)]);
    run_frame(&mut app, &mut frame, &ctx, vec![left_button(mid, false)]);
    assert!(app.nodes[0].note_inputs.is_empty(), "{}", app.status);
    for id in [text, memo] {
        app.link_note(id, 1);
    }
    assert!(app.nodes[0].remove_input(link_id(text)));
    assert_eq!(app.nodes[0].note_inputs, [memo]);
    assert!(app.nodes[0].clear_inputs());
    assert_eq!(app.nodes[0].link_count(), 0);
}

/// Saved and read back the links are there with what they carry; a copy of the node keeps
/// them, a pasted one does not, and a link to no note is dropped.
#[test]
fn links_from_notes_are_saved() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    let [table, _, memo, _] = board(&mut app, "linksave");
    app.link_note(table, 1);
    app.link_note(memo, 1);
    let mut doc = app.snapshot();
    doc.nodes[0].note_inputs.push(77);
    let back = crate::store::StoredDoc::from_json(&doc.to_json().unwrap()).unwrap();
    assert_eq!(back.nodes[0].note_inputs, [table, memo]);
    assert_eq!(
        crate::node::direct_inputs(&back.nodes[0], &back.nodes).len(),
        2
    );
    let copy = app.nodes[0].cloned_with_id(9, [0.0, 0.0]);
    assert_eq!(copy.note_inputs, [table, memo]);
    // One linked to nothing is written as before.
    app.nodes[0].clear_inputs();
    let text = app.snapshot().to_json().unwrap();
    assert!(!text.contains("note_inputs"));
}

/// The whole way with the demo model: a node given only a table answers.
#[test]
fn a_node_with_only_a_table_runs() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let [table, ..] = board(&mut app, "linkrun");
    app.nodes[0].mode = NodeMode::Merge;
    app.nodes[0].prompt.clear();
    app.link_note(table, 1);
    app.run_card(1);
    for _ in 0..200 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
        if !app.pending.contains_key(&1) && !app.nodes[0].output.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let out = &app.nodes[0].output;
    assert!(out.contains("| 사과 | 3 |"), "{out} / {}", app.status);
}

/// Files dropped on the empty canvas: a small spreadsheet is a table, words are a note, a
/// picture is a picture, each ready to be linked. A spreadsheet past a table's size is
/// analyzed as before.
#[test]
fn dropped_files_become_one_note_each() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let dir = picture("linkdrop");
    let file = |name: &str| dir.0.join(name);
    let rows = vec![
        vec!["품목".to_string(), "값".into()],
        vec!["배".into(), "7".into()],
    ];
    let made = NoteTable::from_rows(rows);
    let design = app.file_design();
    let bytes = crate::filegen::xlsx_of_table(crate::i18n::Lang::Ko, &made, &design).unwrap();
    std::fs::write(file("표.xlsx"), bytes).unwrap();
    std::fs::write(file("글.txt"), "첫 줄\r\n둘째 줄").unwrap();
    let long: String = (0..500).map(|i| format!("{i},{i}\n")).collect();
    std::fs::write(file("긴.csv"), format!("a,b\n{long}")).unwrap();
    std::fs::write(file("큰.csv"), format!("a,b\n{}", "1,2\n".repeat(600_000))).unwrap();
    std::fs::write(file("글.md"), "# 제목").unwrap();
    let paths = ["표.xlsx", "글.txt", "사진.png"].map(file);
    let paths: Vec<&std::path::Path> = paths.iter().map(|p| p.as_path()).collect();
    drop_files(&mut app, &mut frame, &ctx, &paths);
    assert!(app.nodes.is_empty(), "{:?}", app.nodes.len());
    assert_eq!(app.notes.len(), 3, "{}", app.status);
    let table = app.notes.iter().find(|n| n.is_table()).unwrap();
    assert_eq!(table.table.as_ref().unwrap().rows[1], ["배", "7"]);
    assert!(app.notes.iter().any(|n| n.text == "첫 줄\n둘째 줄"));
    assert!(app.notes.iter().any(|n| n.is_image()));
    assert!(app.notes.iter().all(|n| !n.shows_markdown()));
    // However many rows it has it is a table; a file past 2 MB is for a node that reads it.
    drop_files(&mut app, &mut frame, &ctx, &[&file("긴.csv")]);
    let long = app.notes.last().unwrap().table.as_ref().unwrap();
    assert_eq!((long.rows.len(), long.cols()), (501, 2));
    drop_files(&mut app, &mut frame, &ctx, &[&file("글.md")]);
    assert!(app.notes.last().unwrap().shows_markdown());
    drop_files(&mut app, &mut frame, &ctx, &[&file("큰.csv")]);
    assert_eq!(app.notes.len(), 5);
    assert_eq!(app.nodes[0].mode, NodeMode::DataProfile);
    assert_eq!(app.nodes[0].attachments.len(), 1);
}

/// The linked canvas painted to PNG files (run on demand with SYMPHONY_SNAP_DIR set).
#[test]
#[ignore]
fn snapshot_linked_notes() {
    let dir = std::path::PathBuf::from(std::env::var("SYMPHONY_SNAP_DIR").unwrap());
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let ids = board(&mut app, "linksnap");
    for id in ids {
        app.link_note(id, 1);
    }
    crate::fonts::install(&ctx);
    let img = snap_shot(&ctx, screen_rect(), 1.25, 12, |ctx| {
        app.update(ctx, &mut frame)
    });
    img.save(dir.join("links.png")).unwrap();
}
