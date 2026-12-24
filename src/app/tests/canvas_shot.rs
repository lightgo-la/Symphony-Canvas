//! The canvas saved as a picture (12-20): taken in a frame without the canvas's overlays,
//! cut to the canvas, and the view fitted for a whole-canvas picture given back.
use super::*;
use crate::commands::Cmd;
use crate::filedialog::FileFor;
use crate::menupage::MenuPage;

fn frame_out(
    app: &mut App,
    frame: &mut eframe::Frame,
    ctx: &egui::Context,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    crate::theme::test_pass(ctx, frame_input(screen_rect(), events), |ctx| {
        app.update(ctx, frame)
    })
}

/// The window picture the frame asked for, if it did.
fn asked(out: &egui::FullOutput) -> Option<egui::ScreenshotCallback> {
    out.viewport_output
        .values()
        .flat_map(|v| v.commands.iter())
        .find_map(|c| match c {
            egui::ViewportCommand::Screenshot(cb) => Some(cb.clone()),
            _ => None,
        })
}

/// Every word painted in the frame.
fn painted(out: &egui::FullOutput) -> String {
    fn walk(shape: &egui::Shape, into: &mut String) {
        match shape {
            egui::Shape::Text(t) => {
                into.push_str(t.galley.text());
                into.push('\n');
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, into)),
            _ => {}
        }
    }
    let mut all = String::new();
    for c in &out.shapes {
        walk(&c.shape, &mut all);
    }
    all
}

/// The window as the painter would read it: red, the canvas blue.
fn window_picture(app: &App, ppp: f32) -> egui::ColorImage {
    let s = screen_rect();
    let [w, h] = [(s.width() * ppp) as usize, (s.height() * ppp) as usize];
    let mut image = egui::ColorImage::filled([w, h], egui::Color32::RED);
    let c = app.central_rect.unwrap();
    for y in (c[1] * ppp).round() as usize..(c[3] * ppp).round() as usize {
        for x in (c[0] * ppp).round() as usize..(c[2] * ppp).round() as usize {
            image.pixels[y * w + x] = egui::Color32::BLUE;
        }
    }
    image
}

/// Frames until the picture is written (on its thread).
fn until_saved(app: &mut App, frame: &mut eframe::Frame, ctx: &egui::Context) {
    for _ in 0..400 {
        run_frame(app, frame, ctx, vec![]);
        if app.canvas_save.is_none() && app.canvas_shot.is_none() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("not saved: {}", app.status);
}

#[test]
fn the_canvas_is_saved_as_shown_without_its_overlays() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.show_minimap = true;
    app.add_note(Some([300.0, 200.0]));
    app.notes[0].text = "회의 메모".into();
    app.note_focus = None;
    settle(&mut app, &mut frame, &ctx);
    let before = frame_out(&mut app, &mut frame, &ctx, vec![]);
    assert!(app.zoom_bar_rect.is_some() && app.minimap_rect.is_some());
    assert!(
        painted(&before).contains("빈 곳 드래그"),
        "the tips are on the canvas"
    );
    let dir = crate::store::TestDir::new("canvas-shot-view");
    let path = dir.path().join("canvas.png");
    let view = (app.canvas, app.zoom);
    app.shoot_canvas(&path, false);
    let out = frame_out(&mut app, &mut frame, &ctx, vec![]);
    let cb = asked(&out).expect("the window's picture was asked for");
    // The pictured frame: the work, not the canvas's own controls and tips.
    assert!(
        app.zoom_bar_rect.is_none(),
        "the zoom bar was in the picture"
    );
    assert!(app.minimap_rect.is_none(), "the minimap was in the picture");
    let words = painted(&out);
    assert!(
        !words.contains("빈 곳 드래그"),
        "the tips were in the picture"
    );
    assert!(
        words.contains("회의 메모"),
        "the note was not in the picture"
    );
    // eframe reads the window after the next frame is drawn: that one is bare too.
    let next = frame_out(&mut app, &mut frame, &ctx, vec![]);
    assert!(asked(&next).is_none(), "asked again");
    assert!(app.zoom_bar_rect.is_none() && app.minimap_rect.is_none());
    assert!(!painted(&next).contains("빈 곳 드래그"));
    let ppp = ctx.pixels_per_point();
    cb.complete(std::sync::Arc::new(window_picture(&app, ppp)));
    until_saved(&mut app, &mut frame, &ctx);
    let saved = image::open(&path).unwrap().to_rgb8();
    let c = app.central_rect.unwrap();
    let want = (
        ((c[2] - c[0]) * ppp).round() as u32,
        ((c[3] - c[1]) * ppp).round() as u32,
    );
    assert_eq!(saved.dimensions(), want);
    assert!(
        saved.pixels().all(|p| p.0 == [0, 0, 255]),
        "more than the canvas"
    );
    assert!(
        app.status
            .starts_with("캔버스 이미지를 저장했습니다: canvas.png"),
        "{}",
        app.status
    );
    assert_eq!((app.canvas, app.zoom), view, "the view moved");
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    assert!(app.zoom_bar_rect.is_some(), "the zoom bar came back");
}

#[test]
fn the_whole_canvas_is_fitted_for_the_picture_and_the_view_comes_back() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.add_note(Some([0.0, 0.0]));
    app.add_note(Some([4000.0, 2500.0]));
    app.note_focus = None;
    settle(&mut app, &mut frame, &ctx);
    let view = (app.canvas, app.zoom);
    let dir = crate::store::TestDir::new("canvas-shot-whole");
    let path = dir.path().join("whole.jpg");
    app.shoot_canvas(&path, true);
    let mut cb = None;
    for _ in 0..5 {
        let out = frame_out(&mut app, &mut frame, &ctx, vec![]);
        if let Some(c) = asked(&out) {
            cb = Some(c);
            break;
        }
    }
    let cb = cb.expect("never asked for the picture");
    assert!(app.zoom < view.1, "not fitted: {} vs {}", app.zoom, view.1);
    // Both notes are in the pictured view.
    let c = app.central_rect.unwrap();
    for n in &app.notes {
        let x = app.canvas[0] + n.pos[0] * app.zoom;
        let y = app.canvas[1] + n.pos[1] * app.zoom;
        assert!(
            x >= c[0] - 1.0 && y >= c[1] - 1.0 && x <= c[2] && y <= c[3],
            "{x},{y} {c:?}"
        );
    }
    cb.complete(std::sync::Arc::new(window_picture(
        &app,
        ctx.pixels_per_point(),
    )));
    until_saved(&mut app, &mut frame, &ctx);
    assert_eq!(
        (app.canvas, app.zoom),
        view,
        "the person's view did not come back"
    );
    assert_eq!(
        &std::fs::read(&path).unwrap()[..2],
        &[0xFF, 0xD8],
        "not a JPEG"
    );
}

/// 12-24, E4: the view fitted to the whole canvas brings in pictures that were out of it.
/// The file waits for them; they were left blank in it.
#[test]
fn the_canvas_is_taken_with_its_pictures_loaded() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let dir = crate::store::TestDir::new("canvas-shot-pictures");
    let photo = dir.path().join("photo.png");
    // Large enough to take a while to read.
    image::RgbImage::from_pixel(2600, 2600, image::Rgb([10, 200, 40]))
        .save(&photo)
        .unwrap();
    app.add_note(Some([0.0, 0.0]));
    app.add_note(Some([6000.0, 4000.0]));
    app.notes[1].image = Some(photo.display().to_string());
    app.note_focus = None;
    app.note_textures.on_threads();
    settle(&mut app, &mut frame, &ctx);
    let id = app.notes[1].id;
    assert!(!app.note_textures.contains_key(&id), "not in view yet");
    app.shoot_canvas(&dir.path().join("all.png"), true);
    let started = std::time::Instant::now();
    loop {
        let out = frame_out(&mut app, &mut frame, &ctx, vec![]);
        if asked(&out).is_some() {
            break;
        }
        assert!(
            started.elapsed().as_secs() < 14,
            "never asked for the picture"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        app.note_textures.contains_key(&id),
        "taken before the picture was read"
    );
}

#[test]
fn a_picture_that_never_comes_is_said_and_the_view_comes_back() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.add_note(Some([0.0, 0.0]));
    app.add_note(Some([3000.0, 2000.0]));
    app.note_focus = None;
    settle(&mut app, &mut frame, &ctx);
    let view = (app.canvas, app.zoom);
    let dir = crate::store::TestDir::new("canvas-shot-none");
    app.shoot_canvas(&dir.path().join("x.png"), true);
    // A second one while the first is on its way waits for it.
    app.shoot_canvas(&dir.path().join("y.png"), false);
    assert_eq!(app.status, "캔버스 이미지를 이미 저장하는 중입니다.");
    let mut held = Vec::new();
    for _ in 0..400 {
        let out = frame_out(&mut app, &mut frame, &ctx, vec![]);
        // Kept, never answered: as a minimized window that is not drawn.
        held.extend(asked(&out));
        if app.canvas_shot.is_none() {
            break;
        }
    }
    assert_eq!(held.len(), 1, "asked more than once");
    assert!(app.canvas_shot.is_none(), "still waiting");
    assert!(app.status.contains("찍지 못했습니다"), "{}", app.status);
    assert_eq!((app.canvas, app.zoom), view);
    assert!(!dir.path().join("x.png").exists());
    // A picture dropped by the painter (its answer gone) is said at once.
    app.shoot_canvas(&dir.path().join("z.png"), false);
    let out = frame_out(&mut app, &mut frame, &ctx, vec![]);
    drop(asked(&out));
    drop(out);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    assert!(app.canvas_shot.is_none());
    assert!(app.status.contains("찍지 못했습니다"), "{}", app.status);
}

#[test]
fn the_canvas_menu_the_file_page_and_the_palette_ask_where_to_save() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let whole = |app: &App| match app.file_dialogs.asked() {
        Some(FileFor::SaveCanvasImage(w, name)) => {
            assert!(
                name.starts_with("symphony-canvas-") && name.ends_with(".png"),
                "{name}"
            );
            Some(*w)
        }
        _ => None,
    };
    let c = app.central_rect.unwrap();
    let at = egui::pos2((c[0] + c[2]) / 2.0, (c[1] + c[3]) / 2.0);
    for _ in 0..2 {
        run_frame(
            &mut app,
            &mut frame,
            &ctx,
            vec![egui::Event::PointerMoved(at)],
        );
    }
    run_frame(&mut app, &mut frame, &ctx, right_click_on(at));
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let item = any_widget(&mut app, &mut frame, &ctx, |n| {
        n.label() == Some("캔버스를 이미지로 저장")
    })
    .expect("the canvas menu item");
    for _ in 0..3 {
        run_frame(
            &mut app,
            &mut frame,
            &ctx,
            vec![egui::Event::PointerMoved(item)],
        );
    }
    let pick = any_widget(&mut app, &mut frame, &ctx, |n| {
        n.label() == Some("보이는 화면 그대로")
    })
    .expect("the submenu");
    for _ in 0..2 {
        run_frame(
            &mut app,
            &mut frame,
            &ctx,
            vec![egui::Event::PointerMoved(pick)],
        );
    }
    run_frame(&mut app, &mut frame, &ctx, vec![left_button(pick, true)]);
    run_frame(&mut app, &mut frame, &ctx, vec![left_button(pick, false)]);
    assert_eq!(whole(&app), Some(false));
    app.file_dialogs.forget();
    open_page(&mut app, &mut frame, &ctx, MenuPage::File);
    let row = any_widget(&mut app, &mut frame, &ctx, |n| {
        n.label() == Some("전체 캔버스 이미지 저장")
    })
    .expect("the File page row");
    press(&mut app, &mut frame, &ctx, row);
    run_frame(&mut app, &mut frame, &ctx, vec![left_button(row, false)]);
    assert_eq!(whole(&app), Some(true));
    app.file_dialogs.forget();
    app.run_command(Cmd::SaveCanvas, true);
    assert_eq!(whole(&app), Some(false));
    app.file_dialogs.forget();
    app.run_command(Cmd::SaveCanvasWhole, true);
    assert_eq!(whole(&app), Some(true));
    assert_eq!(
        Cmd::SaveCanvas.title(crate::i18n::Lang::En),
        "Save canvas picture"
    );
}

/// Zoomed far out, the note being typed in is shown large over the canvas (the lens): the
/// picture is the canvas as it is, with the note at its size there.
#[test]
fn the_note_being_typed_in_far_out_is_pictured_at_its_size() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    settle(&mut app, &mut frame, &ctx);
    app.zoom = 0.3;
    let at = app.to_canvas(app.zoom_center());
    let id = app.add_note(Some(at));
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.note_lens, Some(id), "setup: in the lens");
    let dir = crate::store::TestDir::new("canvas-shot-lens");
    app.shoot_canvas(&dir.path().join("canvas.png"), false);
    let out = frame_out(&mut app, &mut frame, &ctx, vec![]);
    let cb = asked(&out).expect("the window's picture was asked for");
    assert_eq!(app.note_lens, None, "the lens was in the picture");
    let next = frame_out(&mut app, &mut frame, &ctx, vec![]);
    assert!(asked(&next).is_none());
    assert_eq!(app.note_lens, None, "the lens was in the frame read");
    cb.complete(std::sync::Arc::new(window_picture(
        &app,
        ctx.pixels_per_point(),
    )));
    until_saved(&mut app, &mut frame, &ctx);
}

/// A picture that cannot be put in its place leaves nothing half-written beside it.
#[test]
fn a_picture_that_cannot_be_saved_leaves_no_piece() {
    let dir = std::env::temp_dir().join(format!("shot_whole_{}", std::process::id()));
    // A folder with the file's name: the picture can be written, but not moved there.
    let taken = dir.join("a.png");
    std::fs::create_dir_all(taken.join("kept")).unwrap();
    let image = egui::ColorImage::filled([4, 4], egui::Color32::RED);
    assert!(crate::canvasshot::write_picture(&image, &taken).is_err());
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        1,
        "a piece was left"
    );
    let ok = dir.join("b.png");
    crate::canvasshot::write_picture(&image, &ok).unwrap();
    assert_eq!(image::image_dimensions(&ok).unwrap(), (4, 4));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}
