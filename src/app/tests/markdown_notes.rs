//! 12-29: a text box's words are shown as the Markdown they are written in, a click puts the
//! cursor where it was made, and neither they nor a table have a limit on their size.
use super::canvas_tables::{click_named, drag, right_click, spot, table, tap};
use super::*;
use crate::node::{NOTE_HEAD, TABLE_PAD};

/// A text box of `size` with `text` in it, not typed in.
fn text_box(app: &mut App, text: &str, size: [f32; 2]) -> usize {
    let id = app.add_text_box(Some(spot(app, 160.0, 120.0)));
    let n = app.notes.iter_mut().find(|n| n.id == id).unwrap();
    n.text = text.into();
    n.size = size;
    app.note_focus = None;
    id
}

fn note_rect(app: &App, id: usize) -> egui::Rect {
    let n = app.notes.iter().find(|n| n.id == id).unwrap();
    app.note_on_screen(n).1
}

/// All words painted, with where they are.
fn words(
    app: &mut App,
    frame: &mut eframe::Frame,
    ctx: &egui::Context,
) -> Vec<(String, egui::Rect)> {
    let out = crate::theme::test_pass(ctx, frame_input(screen_rect(), vec![]), |ctx| {
        app.update(ctx, frame);
    });
    fn all(shape: egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(t) => {
                out.push((
                    t.galley.text().to_string(),
                    t.galley.rect.translate(t.pos.to_vec2()),
                ));
            }
            egui::Shape::Vec(v) => v.into_iter().for_each(|s| all(s, out)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    for c in out.shapes {
        all(c.shape, &mut found);
    }
    found
}

fn place(words: &[(String, egui::Rect)], text: &str) -> egui::Rect {
    words
        .iter()
        .find(|w| w.0 == text)
        .unwrap_or_else(|| panic!("{text:?} is not painted"))
        .1
}

fn field(id: usize) -> egui::Id {
    egui::Id::unique(("note-text", id))
}

fn click(app: &mut App, frame: &mut eframe::Frame, ctx: &egui::Context, at: egui::Pos2) {
    left_click(app, frame, ctx, at);
    settle(app, frame, ctx);
}

/// Where the cursor of note `id`'s box is, in letters.
fn cursor(ctx: &egui::Context, id: usize) -> usize {
    let state = egui::TextEdit::load_state(ctx, field(id)).expect("a cursor");
    state.cursor.char_range().expect("a cursor").primary.index.0
}

#[test]
fn a_text_box_shows_markdown_and_a_click_types_where_it_was_made() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let text = "# 회의\n본문 **굵은** 글\n- 하나\n| 이름 | 값 |\n|---|---|\n| 사과 | 3 |";
    let id = text_box(&mut app, text, [360.0, 260.0]);
    settle(&mut app, &mut frame, &ctx);
    let shown = words(&mut app, &mut frame, &ctx);
    let head = place(&shown, "회의");
    let line = place(&shown, "본문 굵은 글");
    let cell = place(&shown, "사과");
    place(&shown, "하나");
    assert!(head.height() > line.height() * 1.4, "a heading is larger");
    assert!(
        shown
            .iter()
            .all(|w| !w.0.contains("**") && !w.0.contains("---"))
    );
    // Bold is the letters drawn twice.
    assert_eq!(shown.iter().filter(|w| w.0 == "본문 굵은 글").count(), 2);
    assert_eq!(shown.iter().filter(|w| w.0 == "하나").count(), 1);
    // In a cell: the cursor is in that cell's words, and the words are as they are typed.
    click(
        &mut app,
        &mut frame,
        &ctx,
        cell.left_center() + egui::vec2(1.0, 0.0),
    );
    assert!(ctx.memory(|m| m.has_focus(field(id))));
    let at = cursor(&ctx, id);
    let before: String = text.chars().take(at).collect();
    assert!(
        before.ends_with("| ") && text[before.len()..].starts_with("사과"),
        "{before:?}"
    );
    let shown = words(&mut app, &mut frame, &ctx);
    place(&shown, text);
    super::canvas_tables::type_in(&mut app, &mut frame, &ctx, "풋");
    assert!(app.notes[0].text.contains("| 풋사과 | 3 |"));
    // Out of it again: shown as Markdown.
    let away = egui::pos2(line.min.x, note_rect(&app, id).max.y + 60.0);
    click(&mut app, &mut frame, &ctx, away);
    place(&words(&mut app, &mut frame, &ctx), "풋사과");
    // After a line's last letter: past the marks that end it.
    let bold = "끝 **굵게**";
    app.notes[0].text = bold.into();
    settle(&mut app, &mut frame, &ctx);
    let r = place(&words(&mut app, &mut frame, &ctx), "끝 굵게");
    click(
        &mut app,
        &mut frame,
        &ctx,
        r.right_center() + egui::vec2(20.0, 0.0),
    );
    assert_eq!(cursor(&ctx, id), bold.chars().count());
}

/// Words with no Markdown in them stand where they stood in the box they are typed in.
#[test]
fn plain_words_do_not_move_when_they_are_typed_in() {
    for align in [
        crate::node::TextAlign::Left,
        crate::node::TextAlign::Center,
        crate::node::TextAlign::Right,
    ] {
        let ctx = egui::Context::default();
        let (mut app, mut frame) = headless_app(&ctx);
        run_frame(&mut app, &mut frame, &ctx, vec![]);
        let id = text_box(&mut app, "첫 줄 words\n\n  셋째 줄", [300.0, 160.0]);
        app.notes[0].style.align = align;
        settle(&mut app, &mut frame, &ctx);
        let shown = words(&mut app, &mut frame, &ctx);
        let (one, three) = (place(&shown, "첫 줄 words"), place(&shown, "  셋째 줄"));
        app.note_focus = Some(id);
        settle(&mut app, &mut frame, &ctx);
        let typed = place(
            &words(&mut app, &mut frame, &ctx),
            "첫 줄 words\n\n  셋째 줄",
        );
        assert!(
            (one.min.y - typed.min.y).abs() < 1.1,
            "{align:?} {one:?} {typed:?}"
        );
        assert!(
            (three.max.y - typed.max.y).abs() < 1.6,
            "{align:?} {three:?} {typed:?}"
        );
        let (a, b) = match align {
            crate::node::TextAlign::Left => (one.min.x, typed.min.x),
            crate::node::TextAlign::Center => (one.center().x, typed.center().x),
            crate::node::TextAlign::Right => (one.max.x, typed.max.x),
        };
        assert!((a - b).abs() < 1.1, "{align:?}: {one:?} {typed:?}");
    }
}

#[test]
fn a_box_is_ticked_and_a_link_opened_by_a_click() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let id = text_box(
        &mut app,
        "- [ ] 우유 [가게](https://shop.example/a)",
        [360.0, 120.0],
    );
    settle(&mut app, &mut frame, &ctx);
    let line = place(&words(&mut app, &mut frame, &ctx), "우유 가게");
    let steps = app.undo.len();
    let boxed = line.left_center() - egui::vec2(crate::node::TEXT_BOX_TEXT * 0.8, 0.0);
    click(&mut app, &mut frame, &ctx, boxed);
    assert!(
        app.notes[0].text.starts_with("- [x] 우유"),
        "{}",
        app.notes[0].text
    );
    assert_eq!(app.undo.len(), steps + 1);
    assert!(!ctx.memory(|m| m.has_focus(field(id))), "not typed in");
    app.undo();
    assert!(app.notes[0].text.starts_with("- [ ] 우유"));
    let _ = crate::gui::opened_in_test();
    click(
        &mut app,
        &mut frame,
        &ctx,
        line.right_center() - egui::vec2(6.0, 0.0),
    );
    assert_eq!(crate::gui::opened_in_test(), ["https://shop.example/a"]);
    assert!(!ctx.memory(|m| m.has_focus(field(id))));
    // Beside the link's words the click is the note's.
    click(
        &mut app,
        &mut frame,
        &ctx,
        line.right_center() + egui::vec2(30.0, 0.0),
    );
    assert!(crate::gui::opened_in_test().is_empty());
    assert!(ctx.memory(|m| m.has_focus(field(id))));
}

#[test]
fn a_drag_over_the_words_moves_the_note_and_the_keyboard_types_in_it() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let id = text_box(&mut app, "## 제목\n글", [260.0, 140.0]);
    settle(&mut app, &mut frame, &ctx);
    let was = app.notes[0].pos;
    let from = note_rect(&app, id).center();
    drag(
        &mut app,
        &mut frame,
        &ctx,
        from,
        from + egui::vec2(60.0, 40.0),
    );
    let now = app.notes[0].pos;
    assert!((now[0] - was[0] - 60.0).abs() < 8.0 && (now[1] - was[1] - 40.0).abs() < 8.0);
    assert_eq!(app.notes[0].text, "## 제목\n글");
    assert!(!ctx.memory(|m| m.has_focus(field(id))));
    app.undo();
    assert_eq!(app.notes[0].pos, was);
    // Reached with Tab, Enter types at its end.
    ctx.memory_mut(|m| m.request_focus(egui::Id::unique(("note-body", id))));
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::Enter,
        egui::Modifiers::NONE,
    );
    assert!(ctx.memory(|m| m.has_focus(field(id))));
    assert_eq!(app.notes[0].text, "## 제목\n글", "the Enter is not typed");
}

/// A memo is as typed until its menu says otherwise; a text box the other way round. The
/// choice is saved, and a file from before it reads as before.
#[test]
fn the_menu_turns_markdown_on_and_off() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let text = "# 제목";
    let id = text_box(&mut app, text, [260.0, 140.0]);
    app.add_note(Some(spot(&app, 160.0, 320.0)));
    app.notes[1].text = text.into();
    app.note_focus = None;
    settle(&mut app, &mut frame, &ctx);
    assert!(app.notes[0].shows_markdown() && !app.notes[1].shows_markdown());
    let json = app.snapshot().to_json().unwrap();
    assert!(
        !json.contains("\"markdown\""),
        "nothing written until it is chosen"
    );
    // On the words themselves: they have the note's menu.
    let at = note_rect(&app, id).center();
    right_click(&mut app, &mut frame, &ctx, at);
    click_named(&mut app, &mut frame, &ctx, "마크다운으로 보기");
    assert_eq!(app.notes[0].markdown, Some(false));
    place(&words(&mut app, &mut frame, &ctx), "# 제목");
    let memo = app.notes[1].id;
    let head = note_rect(&app, memo).min + egui::vec2(40.0, 6.0);
    right_click(&mut app, &mut frame, &ctx, head);
    click_named(&mut app, &mut frame, &ctx, "마크다운으로 보기");
    assert_eq!(app.notes[1].markdown, Some(true));
    place(&words(&mut app, &mut frame, &ctx), "제목");
    let back = crate::store::StoredDoc::from_json(&app.snapshot().to_json().unwrap()).unwrap();
    assert_eq!(back.notes[0].markdown, Some(false));
    assert_eq!(back.notes[1].markdown, Some(true));
    app.undo();
    app.undo();
    assert!(app.notes[0].shows_markdown() && !app.notes[1].shows_markdown());
    // What is copied is what was typed.
    let at = note_rect(&app, id).center();
    settle(&mut app, &mut frame, &ctx);
    right_click(&mut app, &mut frame, &ctx, at);
    assert_eq!(
        click_named(&mut app, &mut frame, &ctx, "글 복사"),
        ["# 제목"]
    );
}

/// A million letters: shown, scrolled and typed in; only the lines in sight are laid out.
#[test]
fn a_text_has_no_limit_on_its_length() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let text: String = (0..20_000)
        .map(|i| format!("- 줄 {i} **굵게** 이어지는 글이 조금 더 있습니다. 그리고 끝.\n"))
        .collect();
    let id = text_box(&mut app, &text, [420.0, 300.0]);
    settle(&mut app, &mut frame, &ctx);
    let shown = words(&mut app, &mut frame, &ctx);
    let lines = shown.iter().filter(|w| w.0.starts_with("줄 ")).count();
    assert!((8..80).contains(&lines), "{lines} pieces of text drawn");
    // Wheeled down, later lines come, and the view goes on from there.
    let mid = note_rect(&app, id).center();
    run_frame(
        &mut app,
        &mut frame,
        &ctx,
        vec![egui::Event::PointerMoved(mid)],
    );
    for _ in 0..10 {
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -400.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
            source: egui::MouseWheelSource::Unknown,
        };
        run_frame(&mut app, &mut frame, &ctx, vec![wheel]);
    }
    for _ in 0..30 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    let shown = words(&mut app, &mut frame, &ctx);
    let number = |w: &str| {
        w.strip_prefix("줄 ")?
            .split(' ')
            .next()?
            .parse::<usize>()
            .ok()
    };
    let first = shown.iter().filter_map(|w| number(&w.0)).min().unwrap();
    assert!(first > 20, "scrolled to line {first}");
    let kept = app.note_md[&id].laid_out();
    assert!((1..60).contains(&kept), "{kept} lines kept laid out");
    // A click there types in that line, which stays under the pointer.
    let (words_at, r) = shown
        .iter()
        .find(|w| number(&w.0).is_some() && w.1.center().y > mid.y)
        .unwrap()
        .clone();
    let line = number(&words_at).unwrap();
    click(
        &mut app,
        &mut frame,
        &ctx,
        r.left_center() + egui::vec2(2.0, 0.0),
    );
    super::canvas_tables::type_in(&mut app, &mut frame, &ctx, "새 ");
    let typed = app.notes[0].text.lines().nth(line).unwrap();
    assert!(typed.starts_with(&format!("- 새 줄 {line} ")), "{typed}");
    let state = egui::TextEdit::load_state(&ctx, field(id)).unwrap();
    assert!(state.cursor.char_range().is_some());
    assert_eq!(app.notes[0].text.chars().count(), text.chars().count() + 2);
}

/// The middle of cell (`r`, `c`) of a table drawn at zoom 1.
fn cell_at(app: &App, id: usize, r: usize, c: usize) -> egui::Pos2 {
    let rect = note_rect(app, id);
    let t = table(app, id);
    let x0 = rect.min.x + TABLE_PAD;
    let y0 = rect.min.y + NOTE_HEAD + TABLE_PAD * 0.5;
    let (w, h) = (rect.width() - TABLE_PAD * 2.0, rect.max.y - TABLE_PAD - y0);
    let (cols, rows) = (t.shares(), t.row_shares());
    let part = |s: &[f32], i: usize| -> f32 {
        let before: f64 = s[..i].iter().map(|v| f64::from(*v)).sum();
        (before + f64::from(s[i]) / 2.0) as f32
    };
    egui::pos2(x0 + part(&cols, c) * w, y0 + part(&rows, r) * h)
}

/// 100,000 rows and 300 columns: made from what was pasted, drawn a screen at a time, typed
/// in far down, and only the row typed in is copied for the undo step.
#[test]
fn a_table_has_no_limit_on_its_rows_and_columns() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let rows: Vec<Vec<String>> = (0..100_000)
        .map(|r| vec![format!("행 {r}"), r.to_string(), "값".into()])
        .collect();
    let id = app
        .add_table_from_rows(rows, None, "큰 표")
        .expect("a table");
    let t = table(&app, id);
    assert_eq!((t.rows.len(), t.cols()), (100_000, 3));
    settle(&mut app, &mut frame, &ctx);
    // Its first rows are in sight, not its middle.
    let shown = words(&mut app, &mut frame, &ctx);
    place(&shown, "행 0");
    assert!(shown.len() < 2_000, "{} texts drawn", shown.len());
    let seen = &crate::tableview::MOST_SEEN;
    assert!((1..2_000).contains(&seen.get()), "{} cells", seen.get());
    // Far down: the canvas moved there, a cell clicked and typed in.
    let far = 87_654;
    let mid = {
        let c = app.central_rect.unwrap();
        egui::pos2((c[0] + c[2]) / 2.0, (c[1] + c[3]) / 2.0)
    };
    let by = mid - cell_at(&app, id, far, 0);
    app.canvas = [app.canvas[0] + by.x, app.canvas[1] + by.y];
    settle(&mut app, &mut frame, &ctx);
    let cell = place(&words(&mut app, &mut frame, &ctx), "행 87654");
    let steps = app.undo.len();
    click(&mut app, &mut frame, &ctx, cell.center());
    super::canvas_tables::type_in(&mut app, &mut frame, &ctx, "!");
    assert!(table(&app, id).rows[far][0].contains('!'));
    assert_eq!(app.undo.len(), steps + 1);
    let before = app.undo.last().unwrap().notes[0].table.clone().unwrap();
    let now = app.notes[0].table.clone().unwrap();
    let copied = (0..100_000)
        .filter(|&r| !now.rows[r].is_same(&before.rows[r]))
        .count();
    assert_eq!(copied, 1, "only the row typed in is its own");
    app.undo();
    assert_eq!(table(&app, id).rows[far][0], "행 87654");
    // Wide: 300 columns, the last one reached.
    let wide: Vec<Vec<String>> = (0..50)
        .map(|r| (0..300).map(|c| format!("{r}·{c}")).collect())
        .collect();
    let id = app
        .add_table_from_rows(wide, None, "넓은 표")
        .expect("a table");
    assert_eq!(table(&app, id).cols(), 300);
    app.table_op(id, [0, 299], crate::state::TableOp::ColRight);
    app.table_op(id, [49, 0], crate::state::TableOp::RowBelow);
    let t = table(&app, id);
    assert_eq!((t.rows.len(), t.cols()), (51, 301));
    settle(&mut app, &mut frame, &ctx);
    let by = mid - cell_at(&app, id, 25, 299);
    app.canvas = [app.canvas[0] + by.x, app.canvas[1] + by.y];
    seen.set(0);
    settle(&mut app, &mut frame, &ctx);
    place(&words(&mut app, &mut frame, &ctx), "25·299");
    assert!((1..2_000).contains(&seen.get()), "{} cells", seen.get());
    // Cells joined from far to the left into what is in sight show their words there.
    let t = app.notes.iter_mut().find(|n| n.id == id).unwrap();
    let t = t.table.as_mut().unwrap();
    for c in 100..=200 {
        t.rows[25][c] = if c == 100 {
            "합친 칸".into()
        } else {
            String::new()
        };
    }
    assert!(t.merge([25, 100, 25, 200]));
    t.set_side([25, 100, 25, 200], crate::node::CellAlign::Center);
    let by = mid - cell_at(&app, id, 25, 150);
    app.canvas = [app.canvas[0] + by.x, app.canvas[1] + by.y];
    settle(&mut app, &mut frame, &ctx);
    let joined = place(&words(&mut app, &mut frame, &ctx), "합친 칸");
    assert!(
        (joined.center().x - mid.x).abs() < 60.0,
        "{joined:?} {mid:?}"
    );
}

/// Words that go on past a memo's edge fade into its paper, in a dark theme too, typed in or
/// not (they ended in a black band).
#[test]
fn long_words_fade_into_the_memos_paper() {
    fn meshes(shape: &egui::Shape, out: &mut Vec<std::sync::Arc<egui::Mesh>>) {
        match shape {
            egui::Shape::Vec(all) => all.iter().for_each(|s| meshes(s, out)),
            egui::Shape::Mesh(m) => out.push(m.clone()),
            _ => {}
        }
    }
    fn band_of(all: &[std::sync::Arc<egui::Mesh>], r: egui::Rect) -> Option<&egui::Mesh> {
        let band = all.iter().find(|m| {
            let b = m.calc_bounds();
            r.expand(1.0).contains_rect(b) && b.max.y > r.max.y - 12.0 && b.width() > 60.0
        });
        band.map(|m| &**m)
    }
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.config.theme = crate::theme::Theme::Dark;
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let id = app.add_note(Some(spot(&app, 60.0, 60.0)));
    app.notes[0].text = "줄\n".repeat(60);
    for (markdown, typed) in [(true, false), (false, false), (false, true)] {
        app.notes[0].markdown = Some(markdown);
        app.note_focus = typed.then_some(id);
        settle(&mut app, &mut frame, &ctx);
        let out = crate::theme::test_pass(&ctx, frame_input(screen_rect(), vec![]), |ctx| {
            app.update(ctx, &mut frame);
        });
        let mut all = Vec::new();
        out.shapes.iter().for_each(|s| meshes(&s.shape, &mut all));
        // The band at the memo's lower edge.
        let band = band_of(&all, note_rect(&app, id));
        let edge = band.expect("a fade").vertices.iter().map(|v| v.color);
        let edge = edge.max_by_key(|c| c.a()).unwrap();
        let [cr, cg, cb, a] = edge.to_array();
        let light = [cr, cg, cb]
            .iter()
            .all(|c| u32::from(*c) * 10 > u32::from(a) * 6);
        assert!(
            a > 0 && light,
            "markdown {markdown}, typed {typed}: {edge:?}"
        );
    }
    // A text box has no paper to fade into, and the canvas may have several colours.
    let id = app.add_text_box(Some(spot(&app, 400.0, 60.0)));
    app.notes[1].text = "줄\n".repeat(60);
    app.notes[1].size = [280.0, 160.0];
    for typed in [false, true] {
        app.note_focus = typed.then_some(id);
        settle(&mut app, &mut frame, &ctx);
        let out = crate::theme::test_pass(&ctx, frame_input(screen_rect(), vec![]), |ctx| {
            app.update(ctx, &mut frame);
        });
        let mut all = Vec::new();
        out.shapes.iter().for_each(|s| meshes(&s.shape, &mut all));
        assert!(
            band_of(&all, note_rect(&app, id)).is_none(),
            "typed {typed}"
        );
    }
}

/// Every word painted is read from the sheet of letters as it is now. egui empties it when it
/// is nearly full or fonts are added, and words kept from before came out as other letters.
#[test]
fn words_are_right_after_the_letters_are_drawn_anew() {
    fn texts(shape: &egui::Shape, out: &mut Vec<std::sync::Arc<egui::Galley>>) {
        match shape {
            egui::Shape::Vec(all) => all.iter().for_each(|s| texts(s, out)),
            egui::Shape::Text(t) => out.push(t.galley.clone()),
            _ => {}
        }
    }
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    text_box(
        &mut app,
        "# 제목\n**굵게** 그리고 `code`\n| 가 | 나 |\n|---|---|\n| 1 | 2 |",
        [300.0, 300.0],
    );
    let mut check = |what: &str| {
        for i in 0..3 {
            let mut painted = Vec::new();
            let out = crate::theme::test_pass(&ctx, frame_input(screen_rect(), vec![]), |ctx| {
                app.update(ctx, &mut frame);
                painted.clear();
            });
            out.shapes
                .iter()
                .for_each(|s| texts(&s.shape, &mut painted));
            assert!(painted.iter().any(|g| g.text().contains("제목")), "{what}");
            let mut at_most = 0;
            let _ = crate::theme::test_pass(&ctx, frame_input(screen_rect(), vec![]), |ctx| {
                for old in &painted {
                    let new = ctx.fonts_mut(|f| f.layout_job((*old.job).clone()));
                    let places = |g: &egui::Galley| -> Vec<_> {
                        let glyphs = g.rows.iter().flat_map(|r| r.glyphs.iter());
                        glyphs
                            .map(|g| (g.chr, g.uv_rect.min, g.uv_rect.max))
                            .collect()
                    };
                    assert_eq!(
                        places(old),
                        places(&new),
                        "{what}, frame {i}: {}",
                        old.text()
                    );
                    at_most += 1;
                }
            });
            assert!(at_most > 5, "{what}: only {at_most} words compared");
        }
    };
    check("as first drawn");
    crate::fonts::install(&ctx);
    check("after fonts were added");
}

/// The total row of a big table is worked out beside the window, and again when a cell
/// changes; what stands there at last is the table's own sum.
#[test]
fn a_big_tables_total_follows_its_cells() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let rows: Vec<Vec<String>> = (0..12_000)
        .map(|r| {
            vec![
                if r == 0 {
                    "수".into()
                } else {
                    "2".to_string()
                },
                "말".into(),
            ]
        })
        .collect();
    let id = app.add_table_from_rows(rows, None, "t").unwrap();
    app.notes[0].table.as_mut().unwrap().total = Some(crate::node::TableTotal::Sum);
    // Down to its last rows, where the total is.
    let c = app.central_rect.unwrap();
    let by = c[3] - 60.0 - note_rect(&app, id).max.y;
    app.canvas[1] += by;
    let wait_for = |app: &mut App, frame: &mut eframe::Frame, sum: &str| {
        let start = std::time::Instant::now();
        while start.elapsed().as_secs() < 30 {
            if words(app, frame, &ctx).iter().any(|w| w.0.contains(sum)) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("no {sum}: {:?}", words(app, frame, &ctx));
    };
    wait_for(&mut app, &mut frame, "23998");
    app.notes[0].table.as_mut().unwrap().rows[5][0] = "1002".into();
    wait_for(&mut app, &mut frame, "24998");
    // Changed again while the change before is being summed up.
    app.notes[0].table.as_mut().unwrap().rows[6][0] = "3002".into();
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    app.notes[0].table.as_mut().unwrap().rows[7][0] = "5002".into();
    wait_for(&mut app, &mut frame, "32998");
    // The width fitted counts the total as it is now, not the one last drawn.
    app.notes[0].table.as_mut().unwrap().rows[7][0] = "0.1234567".into();
    app.fit_table_cols(&ctx, id, Some(0), true);
    let at_once = app.notes[0].size[0] * app.notes[0].table.as_ref().unwrap().shares()[0];
    wait_for(&mut app, &mut frame, "27996.1234567");
    app.fit_table_cols(&ctx, id, Some(0), true);
    let later = app.notes[0].size[0] * app.notes[0].table.as_ref().unwrap().shares()[0];
    assert!((at_once - later).abs() < 1.0, "{at_once} then {later}");
    // Another kind of total: the old sum does not stand under its name.
    app.notes[0].table.as_mut().unwrap().total = Some(crate::node::TableTotal::Average);
    let first = words(&mut app, &mut frame, &ctx);
    assert!(first.iter().all(|w| !w.0.contains("27996")));
    wait_for(&mut app, &mut frame, "2.33");
    app.notes[0].table.as_mut().unwrap().total = None;
    let left = words(&mut app, &mut frame, &ctx);
    assert!(left.iter().all(|w| !w.0.contains("2.33")));
}

/// Past the grid's 8 by 8, a table of the size typed in the menu.
#[test]
fn the_menu_makes_a_table_of_any_size() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let c = app.central_rect.unwrap();
    let at = egui::pos2(c[0] + 120.0, c[1] + 90.0);
    right_click(&mut app, &mut frame, &ctx, at);
    let item = any_widget(&mut app, &mut frame, &ctx, |n| {
        n.label() == Some("여기에 표 추가")
    })
    .expect("the table item");
    for _ in 0..3 {
        let over = vec![egui::Event::PointerMoved(item)];
        run_frame(&mut app, &mut frame, &ctx, over);
    }
    let numbers = all_widgets(&mut app, &mut frame, &ctx, |n| {
        n.role() == egui::accesskit::Role::SpinButton
            && matches!(n.numeric_value(), Some(10.0 | 20.0))
    });
    assert_eq!(numbers.len(), 2, "columns and rows");
    let columns = if numbers[0].x < numbers[1].x { 0 } else { 1 };
    for (at, value) in [(numbers[columns], "30"), (numbers[1 - columns], "250")] {
        left_click(&mut app, &mut frame, &ctx, at);
        settle(&mut app, &mut frame, &ctx);
        super::canvas_tables::type_in(&mut app, &mut frame, &ctx, value);
        tap(
            &mut app,
            &mut frame,
            &ctx,
            egui::Key::Enter,
            egui::Modifiers::NONE,
        );
    }
    assert!(
        app.notes.is_empty(),
        "the menu stays up while they are typed"
    );
    click_named(&mut app, &mut frame, &ctx, "추가");
    let t = app.notes[0].table.as_ref().expect("a table");
    assert_eq!((t.cols(), t.rows.len()), (30, 250));
    assert!(!egui::Popup::is_any_open(&ctx), "the menu closed");
}

/// An empty box says what it is for, and marks with no words are shown as they are typed:
/// shown as Markdown there would be nothing to see.
#[test]
fn a_box_with_nothing_to_show_is_as_it_is_typed() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    app.add_note(Some(spot(&app, 160.0, 120.0)));
    app.notes[0].markdown = Some(true);
    app.note_focus = None;
    settle(&mut app, &mut frame, &ctx);
    place(&words(&mut app, &mut frame, &ctx), "메모를 입력하세요");
    app.notes[0].text = "# ".into();
    settle(&mut app, &mut frame, &ctx);
    place(&words(&mut app, &mut frame, &ctx), "# ");
    app.notes[0].text = "# 글".into();
    settle(&mut app, &mut frame, &ctx);
    place(&words(&mut app, &mut frame, &ctx), "글");
    // What is kept of its words goes with the note.
    assert!(app.note_md.contains_key(&app.notes[0].id));
    app.notes.clear();
    settle(&mut app, &mut frame, &ctx);
    assert!(app.note_md.is_empty());
}

/// All cells that hold the words are counted, though only the first are listed; and other
/// words typed right after are looked for at once, however long looking takes.
#[test]
fn the_search_counts_every_cell_and_follows_what_is_typed() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let rows: Vec<Vec<String>> = (0..40_000)
        .map(|r| {
            let first = if (1..=120).contains(&r) {
                "사과"
            } else {
                "x"
            };
            let second = if r == 9 { "포도" } else { "y" };
            vec![first.into(), second.into()]
        })
        .collect();
    app.add_table_from_rows(rows, None, "t").unwrap();
    open_page(&mut app, &mut frame, &ctx, crate::menupage::MenuPage::Node);
    app.search = "사과".into();
    settle(&mut app, &mut frame, &ctx);
    place(
        &words(&mut app, &mut frame, &ctx),
        "외 70개 — 검색어를 더 입력하세요",
    );
    app.search = "포도".into();
    let shown = words(&mut app, &mut frame, &ctx);
    place(&shown, "표: 포도");
    assert!(shown.iter().all(|w| w.0 != "표: 사과"));
}

/// How long frames of large notes take (run on demand, with optimizations):
/// `cargo test --profile fast measure_large_notes -- --ignored --nocapture`.
#[test]
#[ignore]
fn measure_large_notes() {
    use std::time::Instant;
    let ctx = egui::Context::default();
    let time = |what: &str, make: &dyn Fn(&mut App)| {
        let (mut app, mut frame) = headless_app(&ctx);
        run_frame(&mut app, &mut frame, &ctx, vec![]);
        let start = Instant::now();
        make(&mut app);
        let made = start.elapsed();
        let start = Instant::now();
        run_frame(&mut app, &mut frame, &ctx, vec![]);
        let first = start.elapsed();
        let mut run = |app: &mut App, n: usize, each: &mut dyn FnMut(&mut App, usize)| {
            let mut all: Vec<f64> = (0..n)
                .map(|i| {
                    each(app, i);
                    let start = Instant::now();
                    let out =
                        crate::theme::test_pass(&ctx, frame_input(screen_rect(), vec![]), |ctx| {
                            app.update(ctx, &mut frame);
                        });
                    let _ = ctx.tessellate(out.shapes, out.pixels_per_point);
                    start.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            all.sort_by(f64::total_cmp);
            (all[n / 2], all[n - 1])
        };
        // What is left of measuring the lines is done before the frames at rest are timed.
        let _ = run(&mut app, 60, &mut |_, _| {});
        let still = run(&mut app, 60, &mut |_, _| {});
        let home = app.canvas;
        let pan = run(&mut app, 60, &mut |a, i| {
            a.canvas[1] = home[1] - 2.0 * i as f32;
        });
        app.canvas = home;
        let zoom = run(&mut app, 60, &mut |a, i| {
            a.zoom = 1.0 - 0.007 * i as f32;
        });
        app.zoom = 0.02;
        let far = run(&mut app, 60, &mut |_, _| {});
        app.zoom = 1.0;
        let id = app.notes[0].id;
        let edit = if app.notes[0].is_table() {
            app.note_cell = Some((id, 3, 1));
            app.note_cell_focus = true;
            run(&mut app, 40, &mut |a, i| {
                let t = a.notes[0].table.as_mut().unwrap();
                t.rows[3][1] = i.to_string();
                a.dirty = true;
            })
        } else {
            app.note_focus = Some(id);
            let _ = run(&mut app, 3, &mut |_, _| {});
            run(&mut app, 40, &mut |a, _| {
                a.notes[0].text.insert(0, 'a');
                a.dirty = true;
            })
        };
        println!(
            "{what}: made {made:.0?}, first frame {first:.0?}; ms (median/worst): still {:.1}/{:.1}, pan {:.1}/{:.1}, zoom {:.1}/{:.1}, far out {:.1}/{:.1}, typing {:.1}/{:.1}",
            still.0, still.1, pan.0, pan.1, zoom.0, zoom.1, far.0, far.1, edit.0, edit.1
        );
    };
    let grid = |rows: usize, cols: usize| {
        move |a: &mut App| {
            let cells = (0..rows)
                .map(|r| (0..cols).map(|c| format!("{}", r * 7 + c)).collect())
                .collect();
            a.add_table_from_rows(cells, None, "t").unwrap();
        }
    };
    time("nothing", &|a| {
        a.add_note(None);
        a.note_focus = None;
    });
    {
        // What is done to a whole table at once.
        let (mut app, _frame) = headless_app(&ctx);
        grid(100_000, 26)(&mut app);
        let id = app.notes[0].id;
        let mut each = |what: &str, run: &mut dyn FnMut(&mut App)| {
            let start = Instant::now();
            run(&mut app);
            println!("100000x26 {what}: {:.0?}", start.elapsed());
        };
        use crate::state::TableOp as O;
        each("sort", &mut |a| {
            assert!(a.notes[0].table.as_mut().unwrap().sort(1, true));
        });
        each("row", &mut |a| a.table_op(id, [1, 1], O::RowBelow));
        each("column", &mut |a| a.table_op(id, [1, 1], O::ColRight));
        each("fit", &mut |a| a.fit_table_cols(&ctx, id, None, true));
        each("undo", &mut |a| a.undo());
        each("to text", &mut |a| {
            let _ = a.notes[0].table.as_ref().unwrap().to_tsv();
        });
        each("save", &mut |a| {
            let _ = a.snapshot().to_json().unwrap();
        });
        each("search", &mut |a| {
            let t = a.notes[0].table.as_ref().unwrap();
            let _ = t
                .rows
                .iter()
                .flatten()
                .filter(|c| crate::node::find_words(c, "zz").is_some())
                .count();
        });
    }
    time("table 200x26", &grid(200, 26));
    time("table 100000x26", &grid(100_000, 26));
    time("table 1000x1000", &grid(1_000, 1_000));
    time("table 100000x26, coloured, totals", &|a| {
        grid(100_000, 26)(a);
        let t = a.notes[0].table.as_mut().unwrap();
        t.total = Some(crate::node::TableTotal::Sum);
        t.set_fill([0, 0, 99_999, 3], Some([200, 230, 255]));
    });
    let long = |lines: usize| {
        let text: String = (0..lines)
            .map(|i| format!("- 줄 {i} **굵게** 이어지는 글이 조금 더 있습니다. 그리고 끝.\n"))
            .collect();
        move |a: &mut App| {
            text_box(a, &text, [420.0, 300.0]);
        }
    };
    time("text 100k letters", &long(2_500));
    time("text 1M letters", &long(25_000));
    time("text 1M letters in one line", &|a| {
        text_box(a, &"한 줄로 이어지는 글 ".repeat(90_000), [420.0, 300.0]);
    });
}

/// The notes painted to PNG files, to be looked at (run on demand with SYMPHONY_SNAP_DIR set).
#[test]
#[ignore]
fn snapshot_markdown_notes() {
    let dir = std::path::PathBuf::from(std::env::var("SYMPHONY_SNAP_DIR").unwrap());
    let text = "# 분기 회의 정리\n담당: **김하늘**, *박지우* · ~~연기~~ [회의록](https://example.com/a)\n\n## 할 일\n- [x] 견적서 보내기\n- [ ] `cargo test` 돌리기\n  - 긴 줄은 이렇게 다음 줄로 넘어가고, 넘어간 줄은 글머리표 오른쪽에 맞춰 섭니다\n    - 셋째 단계\n1. 첫째\n2. 둘째\n\n> 인용한 글은 왼쪽에 줄이 섭니다.\n> - 인용 안의 목록\n\n| 품목 | 수량 | 비고 |\n|---|--:|:-:|\n| 사과 | 1,200 | **신선** |\n| 배 | 35 | 다음 주에 들어옴 |\n---\n```rust\nfn main() {\n    println!(\"안녕\");\n}\n```\nhttps://example.com/b 에서 봅니다.";
    // Each on a context of its own: the glyph sheet is read from the frames drawn for it.
    let shoot = |name: &str, zoom: f32, ppp: f32, make: &dyn Fn(&mut App)| {
        let ctx = egui::Context::default();
        let (mut app, mut frame) = headless_app(&ctx);
        run_frame(&mut app, &mut frame, &ctx, vec![]);
        make(&mut app);
        // The first note's corner where it was, at that zoom.
        app.zoom = zoom;
        let (now, pos) = (spot(&app, 20.0, 110.0), app.notes[0].pos);
        for i in 0..2 {
            app.canvas[i] += (now[i] - pos[i]) * zoom;
        }
        crate::fonts::install(&ctx);
        let img = snap_shot(&ctx, screen_rect(), ppp, 12, |ctx| {
            app.update(ctx, &mut frame)
        });
        img.save(dir.join(format!("{name}.png"))).unwrap();
    };
    let words = |a: &mut App| {
        let id = text_box(a, text, [400.0, 560.0]);
        a.notes[0].pos = spot(a, 20.0, 20.0);
        a.add_note(Some(spot(a, 440.0, 20.0)));
        let memo = a.notes.last_mut().unwrap();
        memo.text = text.into();
        memo.size = [300.0, 260.0];
        memo.markdown = Some(true);
        a.add_text_box(Some(spot(a, 440.0, 300.0)));
        let mid = a.notes.last_mut().unwrap();
        mid.text = "## 가운데\n- 목록 하나\n2. 번호\n| a | b |\n|---|---|\n| 1 | 2 |\n글".into();
        mid.size = [300.0, 240.0];
        mid.style.align = crate::node::TextAlign::Center;
        a.note_focus = None;
        id
    };
    shoot("md-light", 1.0, 1.5, &|a| {
        words(a);
    });
    shoot("md-dark", 1.0, 1.5, &|a| {
        a.config.theme = crate::theme::Theme::Dark;
        words(a);
        // What comes under the lists: the table, the code and the bare address.
        a.notes[0].text = text[text.find("> 인용").unwrap()..].into();
    });
    shoot("md-zoom60", 0.6, 1.5, &|a| {
        words(a);
    });
    shoot("md-far", 0.3, 1.5, &|a| {
        words(a);
    });
    shoot("md-typed", 1.0, 1.5, &|a| {
        let id = words(a);
        a.note_focus = Some(id);
    });
    // A big table, near and far.
    let table = |a: &mut App| {
        let rows: Vec<Vec<String>> = (0..5_000)
            .map(|r| {
                let cell = |c: usize| match r {
                    0 => format!("열 {c}"),
                    _ => (r * c).to_string(),
                };
                (0..60).map(cell).collect()
            })
            .collect();
        a.add_table_from_rows(rows, None, "t").unwrap();
        let t = a.notes[0].table.as_mut().unwrap();
        t.set_fill([1, 1, 4_999, 2], Some([200, 230, 255]));
        t.total = Some(crate::node::TableTotal::Sum);
    };
    for (name, zoom) in [
        ("table-near", 1.0),
        ("table-half", 0.4),
        ("table-far", 0.03),
    ] {
        shoot(name, zoom, 1.25, &table);
    }
}
