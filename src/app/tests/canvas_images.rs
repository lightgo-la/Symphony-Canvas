//! Pictures on the canvas (12-20): added like notes, moved and resized like them, kept as
//! the app's own copy, and pasted with Ctrl+V — through whole frames of the app.
use super::*;
use crate::commands::Cmd;
use crate::filedialog::FileFor;
use crate::menupage::MenuPage;

/// A picture file of this size, in a folder of its own (removed by `gone`).
fn picture(w: u32, h: u32) -> std::path::PathBuf {
    let dir =
        std::env::temp_dir().join(format!("pc_canvas_pic_{}", crate::media::unique_stem("t")));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("photo.png");
    image::RgbaImage::from_pixel(w, h, image::Rgba([30, 140, 90, 255]))
        .save(&path)
        .unwrap();
    path
}

fn gone(path: &std::path::Path) {
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// Where the note is on screen.
fn note_rect(app: &App, id: usize) -> egui::Rect {
    let n = app.notes.iter().find(|n| n.id == id).unwrap();
    egui::Rect::from_min_size(
        egui::pos2(
            app.canvas[0] + n.pos[0] * app.zoom,
            app.canvas[1] + n.pos[1] * app.zoom,
        ),
        egui::vec2(n.size[0] * app.zoom, n.size[1] * app.zoom),
    )
}

/// The picture's width over its height, from the note's size.
fn shape(n: &crate::node::CanvasNote) -> f32 {
    use crate::node::{IMAGE_PAD, NOTE_HEAD};
    (n.size[0] - 2.0 * IMAGE_PAD) / (n.size[1] - NOTE_HEAD - 1.5 * IMAGE_PAD)
}

/// A press at `from`, the pointer carried to `to` in steps, and the release.
fn drag(
    app: &mut App,
    frame: &mut eframe::Frame,
    ctx: &egui::Context,
    from: egui::Pos2,
    to: egui::Pos2,
) {
    press(app, frame, ctx, from);
    for i in 1..=6 {
        let p = from + (to - from) * (i as f32 / 6.0);
        run_frame(app, frame, ctx, vec![egui::Event::PointerMoved(p)]);
    }
    run_frame(app, frame, ctx, vec![left_button(to, false)]);
    run_frame(app, frame, ctx, vec![]);
}

/// Opens the note's menu with a right click at `at`.
fn right_click(app: &mut App, frame: &mut eframe::Frame, ctx: &egui::Context, at: egui::Pos2) {
    run_frame(app, frame, ctx, vec![egui::Event::PointerMoved(at)]);
    run_frame(app, frame, ctx, vec![egui::Event::PointerMoved(at)]);
    run_frame(app, frame, ctx, right_click_on(at));
    run_frame(app, frame, ctx, vec![]);
}

/// Clicks the named widget and stops in the frame of the release: the dialog a click asks
/// for is still waiting then (it is collected at the start of the next frame).
fn click_then_peek(app: &mut App, frame: &mut eframe::Frame, ctx: &egui::Context, name: &str) {
    let at = any_widget(app, frame, ctx, |n| n.label() == Some(name))
        .unwrap_or_else(|| panic!("no widget named {name}"));
    press(app, frame, ctx, at);
    run_frame(app, frame, ctx, vec![left_button(at, false)]);
}

#[test]
fn a_picture_note_shows_its_own_copy_in_the_picture_shape() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let src = picture(400, 200);
    let id = app.add_image_note(&src, Some([100.0, 80.0])).unwrap();
    // The file it came from goes: the canvas has its own copy.
    gone(&src);
    settle(&mut app, &mut frame, &ctx);
    let n = app.notes.iter().find(|n| n.id == id).unwrap();
    let kept = std::path::PathBuf::from(n.image.as_deref().unwrap());
    assert!(kept.starts_with(crate::canvasimage::images_dir().unwrap()));
    assert!(kept.is_file());
    assert!((shape(n) - 2.0).abs() < 0.01, "{:?}", n.size);
    assert!(n.size[0] <= crate::node::IMAGE_NOTE_MAX[0]);
    assert!(
        app.note_textures.contains_key(&id),
        "the picture was not drawn"
    );
    assert!(app.note_bar.is_none(), "a picture note has no text box");
    assert!(
        app.status.contains("이미지를 추가했습니다"),
        "{}",
        app.status
    );
}

#[test]
fn a_picture_note_is_one_undo_step_and_is_saved_with_the_canvas() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    let src = picture(64, 64);
    let undo_before = app.undo.len();
    app.add_image_note(&src, None).unwrap();
    assert_eq!(app.undo.len(), undo_before + 1);
    let image = app.notes[0].image.clone();
    let json = app.snapshot().to_json().unwrap();
    let back = crate::store::StoredDoc::from_json(&json).unwrap();
    assert_eq!(back.notes[0].image, image);
    app.undo();
    assert!(app.notes.is_empty());
    app.redo();
    assert_eq!(app.notes[0].image, image);
    // A text note writes no picture field: files of earlier versions stay as they were.
    app.add_note(None);
    let json = app.snapshot().to_json().unwrap();
    assert_eq!(json.matches("\"image\"").count(), 1, "{json}");
    gone(&src);
}

#[test]
fn what_is_not_a_picture_adds_nothing_and_says_why() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    let dir =
        std::env::temp_dir().join(format!("pc_canvas_pic_{}", crate::media::unique_stem("t")));
    std::fs::create_dir_all(&dir).unwrap();
    let text = dir.join("notes.png");
    std::fs::write(&text, "not a picture").unwrap();
    let undo_before = app.undo.len();
    assert!(app.add_image_note(&text, None).is_none());
    assert!(app.notes.is_empty());
    assert_eq!(app.undo.len(), undo_before);
    assert!(
        app.status.contains("그림 파일이 아닙니다"),
        "{}",
        app.status
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dragging_the_picture_moves_it_and_the_corner_resizes_it() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let src = picture(200, 100);
    let id = app.add_image_note(&src, Some([300.0, 200.0])).unwrap();
    settle(&mut app, &mut frame, &ctx);
    let before = app.notes[0].clone();
    // Anywhere on the picture, not only the header strip.
    let from = note_rect(&app, id).center();
    drag(
        &mut app,
        &mut frame,
        &ctx,
        from,
        from + egui::vec2(60.0, 40.0),
    );
    let moved = app.notes[0].clone();
    assert!(
        (moved.pos[0] - before.pos[0] - 60.0 / app.zoom).abs() < 2.0
            && (moved.pos[1] - before.pos[1] - 40.0 / app.zoom).abs() < 2.0,
        "{:?} -> {:?}",
        before.pos,
        moved.pos
    );
    assert_eq!(moved.size, before.size, "the move resized it");
    let corner = note_rect(&app, id).max - egui::vec2(3.0, 3.0);
    drag(
        &mut app,
        &mut frame,
        &ctx,
        corner,
        corner + egui::vec2(50.0, 20.0),
    );
    let resized = &app.notes[0];
    assert!(
        (resized.size[0] - before.size[0] - 50.0 / app.zoom).abs() < 2.0,
        "{:?} -> {:?}",
        before.size,
        resized.size
    );
    assert_eq!(resized.pos, moved.pos, "the corner moved it");
    gone(&src);
}

#[test]
fn the_picture_menu_fits_the_shape_and_deletes_in_one_step() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let src = picture(200, 100);
    let id = app.add_image_note(&src, Some([300.0, 200.0])).unwrap();
    // Stretched out of shape.
    app.notes[0].size = [300.0, 300.0];
    settle(&mut app, &mut frame, &ctx);
    let at = note_rect(&app, id).center();
    right_click(&mut app, &mut frame, &ctx, at);
    for name in ["이미지 바꾸기", "원래 비율로", "이미지 복제", "이미지 삭제"]
    {
        assert!(
            any_widget(&mut app, &mut frame, &ctx, |n| n.label() == Some(name)).is_some(),
            "{name} is missing"
        );
    }
    for name in ["글자 서식", "글 복사"] {
        assert!(
            any_widget(&mut app, &mut frame, &ctx, |n| n.label() == Some(name)).is_none(),
            "{name} is for text notes"
        );
    }
    click_named(&mut app, &mut frame, &ctx, "원래 비율로");
    assert_eq!(
        app.notes[0].size,
        crate::node::image_note_size(200, 100, Some(300.0))
    );
    assert!((shape(&app.notes[0]) - 2.0).abs() < 0.01);

    let undo_before = app.undo.len();
    let at = note_rect(&app, id).center();
    right_click(&mut app, &mut frame, &ctx, at);
    click_named(&mut app, &mut frame, &ctx, "이미지 삭제");
    assert!(app.notes.is_empty());
    assert_eq!(app.status, "이미지를 삭제했습니다.");
    assert_eq!(app.undo.len(), undo_before + 1);
    app.undo();
    assert_eq!(app.notes.len(), 1);
    gone(&src);
}

#[test]
fn a_pasted_screenshot_becomes_a_picture_note_at_the_pointer() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let c = app.central_rect.unwrap();
    let at = egui::pos2((c[0] + c[2]) / 2.0, (c[1] + c[3]) / 2.0);
    let img = egui::ColorImage::new([120, 60], vec![egui::Color32::from_rgb(9, 9, 9); 7200]);
    run_frame(
        &mut app,
        &mut frame,
        &ctx,
        vec![egui::Event::PointerMoved(at)],
    );
    run_frame(
        &mut app,
        &mut frame,
        &ctx,
        vec![
            egui::Event::PointerMoved(at),
            egui::Event::PasteImage(std::sync::Arc::new(img)),
        ],
    );
    assert_eq!(app.notes.len(), 1, "{}", app.status);
    let n = &app.notes[0];
    assert!(n.is_image());
    let want = app.to_canvas([at.x, at.y]);
    assert!((n.pos[0] - want[0]).abs() < 0.5 && (n.pos[1] - want[1]).abs() < 0.5);
    assert_eq!(n.size, crate::node::image_note_size(120, 60, None));
    assert!(std::path::Path::new(n.image.as_deref().unwrap()).is_file());
}

#[test]
fn a_picture_pasted_while_typing_stays_off_the_canvas() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    app.add_note(Some([300.0, 200.0]));
    settle(&mut app, &mut frame, &ctx);
    assert!(
        ctx.memory(|m| m.focused()).is_some(),
        "the note's box has the keyboard"
    );
    let img = egui::ColorImage::new([4, 4], vec![egui::Color32::WHITE; 16]);
    run_frame(
        &mut app,
        &mut frame,
        &ctx,
        vec![egui::Event::PasteImage(std::sync::Arc::new(img))],
    );
    assert_eq!(app.notes.len(), 1);
    assert!(!app.notes[0].is_image());
}

#[test]
fn the_canvas_menu_asks_for_a_picture_where_it_was_opened() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let c = app.central_rect.unwrap();
    let at = egui::pos2((c[0] + c[2]) / 2.0, (c[1] + c[3]) / 2.0);
    right_click(&mut app, &mut frame, &ctx, at);
    let menu_at = app.menu_at;
    assert!(menu_at.is_some(), "no canvas menu");
    click_then_peek(&mut app, &mut frame, &ctx, "여기에 이미지 추가");
    assert_eq!(
        app.file_dialogs.asked(),
        Some(&FileFor::CanvasImage(menu_at))
    );
}

#[test]
fn the_node_page_and_the_palette_ask_for_a_picture() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    open_page(&mut app, &mut frame, &ctx, MenuPage::Node);
    click_then_peek(&mut app, &mut frame, &ctx, "이미지 추가");
    assert_eq!(app.file_dialogs.asked(), Some(&FileFor::CanvasImage(None)));
    app.file_dialogs.forget();
    app.run_command(Cmd::Image, true);
    assert_eq!(app.file_dialogs.asked(), Some(&FileFor::CanvasImage(None)));
    assert_eq!(Cmd::Image.title(crate::i18n::Lang::En), "Add picture");
}

#[test]
fn a_network_picture_in_an_opened_file_is_not_followed() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    let mut doc = app.snapshot();
    doc.notes.push(crate::node::CanvasNote {
        rest: Default::default(),
        id: 1,
        text: String::new(),
        pos: [0.0, 0.0],
        size: [200.0, 150.0],
        color: crate::node::IMAGE_FRAME,
        style: Default::default(),
        image: Some(r"\\canvas-test.invalid\share\x.png".to_string()),
        text_box: false,
        table: None,
        markdown: None,
    });
    doc.notes.push(crate::node::CanvasNote {
        rest: Default::default(),
        id: 2,
        image: Some("//canvas-test.invalid/share/y.png".to_string()),
        ..doc.notes[0].clone()
    });
    let dir =
        std::env::temp_dir().join(format!("pc_canvas_pic_{}", crate::media::unique_stem("t")));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("from-elsewhere.json");
    std::fs::write(&file, doc.to_json().unwrap()).unwrap();
    // Checked before any frame: drawing would already have reached for the share.
    assert!(app.open_from_path(&file), "{}", app.status);
    assert_eq!(app.notes.len(), 2);
    for n in &app.notes {
        assert_eq!(n.image.as_deref(), Some(""), "kept {:?}", n.image);
        assert!(n.is_image(), "it is still a picture note");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
