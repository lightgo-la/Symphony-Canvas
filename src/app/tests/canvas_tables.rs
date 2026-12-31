//! Text and tables on the canvas (12-20): added from the canvas menu like notes, typed in
//! cell by cell as in a spreadsheet, and saved with the canvas — through whole frames.
use super::*;
use crate::commands::Cmd;
use crate::node::{NOTE_HEAD, NoteTable, TABLE_PAD, TABLE_ROW_H};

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

pub(super) fn table(app: &App, id: usize) -> &NoteTable {
    app.notes
        .iter()
        .find(|n| n.id == id)
        .and_then(|n| n.table.as_ref())
        .expect("a table note")
}

/// The cells' area of a table note on screen (at zoom 1).
fn cells_rect(app: &App, id: usize) -> egui::Rect {
    let r = note_rect(app, id);
    let z = app.zoom;
    egui::Rect::from_min_max(
        egui::pos2(
            r.min.x + TABLE_PAD * z,
            r.min.y + (NOTE_HEAD + TABLE_PAD * 0.5) * z,
        ),
        egui::pos2(r.max.x - TABLE_PAD * z, r.max.y - TABLE_PAD * z),
    )
}

/// The middle of cell (`row`, `col`) on screen.
fn cell_at(app: &App, id: usize, row: usize, col: usize) -> egui::Pos2 {
    let body = cells_rect(app, id);
    let t = table(app, id);
    let shares = t.shares();
    let x0: f32 = shares[..col].iter().sum::<f32>() * body.width();
    let w = shares[col] * body.width();
    let h = body.height() / t.rows.len() as f32;
    egui::pos2(
        body.min.x + x0 + w / 2.0,
        body.min.y + h * (row as f32 + 0.5),
    )
}

pub(super) fn cell_focused(ctx: &egui::Context, id: usize, row: usize, col: usize) -> bool {
    ctx.memory(|m| m.has_focus(egui::Id::unique(("note-cell", id, row, col))))
}

pub(super) fn tap(
    app: &mut App,
    frame: &mut eframe::Frame,
    ctx: &egui::Context,
    key: egui::Key,
    mods: egui::Modifiers,
) {
    run_frame(app, frame, ctx, vec![key_event(key, true, mods)]);
    run_frame(app, frame, ctx, vec![key_event(key, false, mods)]);
    settle(app, frame, ctx);
}

pub(super) fn type_in(app: &mut App, frame: &mut eframe::Frame, ctx: &egui::Context, text: &str) {
    run_frame(app, frame, ctx, vec![egui::Event::Text(text.to_string())]);
    run_frame(app, frame, ctx, vec![]);
}

/// A press at `from`, the pointer carried to `to` in steps, and the release.
pub(super) fn drag(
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

/// A right click at `at`, which opens the menu there.
pub(super) fn right_click(
    app: &mut App,
    frame: &mut eframe::Frame,
    ctx: &egui::Context,
    at: egui::Pos2,
) {
    run_frame(app, frame, ctx, vec![egui::Event::PointerMoved(at)]);
    run_frame(app, frame, ctx, vec![egui::Event::PointerMoved(at)]);
    run_frame(app, frame, ctx, right_click_on(at));
    run_frame(app, frame, ctx, vec![]);
}

/// Clicks the named widget; what the app copied meanwhile.
pub(super) fn click_named(
    app: &mut App,
    frame: &mut eframe::Frame,
    ctx: &egui::Context,
    name: &str,
) -> Vec<String> {
    let at = any_widget(app, frame, ctx, |n| n.label() == Some(name))
        .unwrap_or_else(|| panic!("no widget named {name}"));
    press(app, frame, ctx, at);
    let mut copied = Vec::new();
    for events in [vec![left_button(at, false)], vec![]] {
        let out = crate::theme::test_pass(ctx, frame_input(screen_rect(), events), |ctx| {
            app.update(ctx, frame)
        });
        for c in out.platform_output.commands {
            if let egui::OutputCommand::CopyText(s) = c {
                copied.push(s);
            }
        }
    }
    settle(app, frame, ctx);
    copied
}

fn named(app: &mut App, frame: &mut eframe::Frame, ctx: &egui::Context, name: &str) -> bool {
    any_widget(app, frame, ctx, |n| n.label() == Some(name)).is_some()
}

/// A canvas point `dx`, `dy` in from the view's top left (clear of the side panels).
pub(super) fn spot(app: &App, dx: f32, dy: f32) -> [f32; 2] {
    let c = app.central_rect.unwrap();
    app.to_canvas([c[0] + dx, c[1] + dy])
}

fn view_middle(app: &App) -> egui::Pos2 {
    let c = app.central_rect.unwrap();
    egui::pos2((c[0] + c[2]) / 2.0, (c[1] + c[3]) / 2.0)
}

#[test]
fn the_canvas_menu_adds_text_where_it_was_opened_ready_to_type() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let at = view_middle(&app);
    right_click(&mut app, &mut frame, &ctx, at);
    let menu_at = app.menu_at;
    assert!(menu_at.is_some(), "the canvas menu");
    click_named(&mut app, &mut frame, &ctx, "여기에 텍스트 추가");
    assert_eq!(app.notes.len(), 1, "{}", app.status);
    let id = app.notes[0].id;
    assert!(app.notes[0].is_text_box());
    assert_eq!(Some(app.notes[0].pos), menu_at);
    assert!(
        ctx.memory(|m| m.has_focus(egui::Id::unique(("note-text", id)))),
        "the new text has the keyboard"
    );
    type_in(&mut app, &mut frame, &ctx, "제목");
    assert_eq!(app.notes[0].text, "제목");
    // As with a note: an empty box has nothing to keep, so one undo takes it and its words.
    app.undo();
    assert!(app.notes.is_empty());
    app.redo();
    assert_eq!(app.notes[0].text, "제목");
}

#[test]
fn a_text_boxs_menu_has_no_paper_colours_and_deletes_it() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let id = app.add_text_box(Some(spot(&app, 200.0, 150.0)));
    app.notes[0].text = "글".into();
    settle(&mut app, &mut frame, &ctx);
    let head = note_rect(&app, id).min + egui::vec2(40.0, 6.0);
    right_click(&mut app, &mut frame, &ctx, head);
    assert!(named(&mut app, &mut frame, &ctx, "텍스트 삭제"));
    assert!(!named(&mut app, &mut frame, &ctx, "메모지 삭제"));
    assert!(!named(&mut app, &mut frame, &ctx, "표 복사 (엑셀용)"));
    let copied = click_named(&mut app, &mut frame, &ctx, "글 복사");
    assert_eq!(copied, vec!["글".to_string()]);
    assert_eq!(app.status, "텍스트를 복사했습니다.");
    right_click(&mut app, &mut frame, &ctx, head);
    click_named(&mut app, &mut frame, &ctx, "텍스트 삭제");
    assert!(app.notes.is_empty());
    assert_eq!(app.status, "텍스트를 삭제했습니다.");
}

#[test]
fn the_size_picker_makes_the_table_pointed_at() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let at = view_middle(&app) - egui::vec2(250.0, 150.0);
    right_click(&mut app, &mut frame, &ctx, at);
    let menu_at = app.menu_at;
    assert!(menu_at.is_some(), "the canvas menu");
    let item = any_widget(&mut app, &mut frame, &ctx, |n| {
        n.label() == Some("여기에 표 추가")
    })
    .expect("the table item");
    for _ in 0..3 {
        run_frame(
            &mut app,
            &mut frame,
            &ctx,
            vec![egui::Event::PointerMoved(item)],
        );
    }
    let grid = any_widget(&mut app, &mut frame, &ctx, |n| {
        n.label() == Some("크기를 고르세요")
    })
    .expect("the size picker");
    // 8 squares of 18 px, 3 px apart: the square of column 4, row 3.
    let span = 8.0 * 21.0 - 3.0;
    let min = grid - egui::vec2(span, span) / 2.0;
    let pick = min + egui::vec2(3.0 * 21.0 + 9.0, 2.0 * 21.0 + 9.0);
    for _ in 0..3 {
        run_frame(
            &mut app,
            &mut frame,
            &ctx,
            vec![egui::Event::PointerMoved(pick)],
        );
    }
    assert!(named(&mut app, &mut frame, &ctx, "표 4열 × 3행"));
    run_frame(&mut app, &mut frame, &ctx, vec![left_button(pick, true)]);
    run_frame(&mut app, &mut frame, &ctx, vec![left_button(pick, false)]);
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.notes.len(), 1, "{}", app.status);
    let id = app.notes[0].id;
    let t = table(&app, id);
    assert_eq!((t.cols(), t.rows.len()), (4, 3));
    assert_eq!(Some(app.notes[0].pos), menu_at);
    assert_eq!(
        app.notes[0].size[1],
        NOTE_HEAD + 3.0 * TABLE_ROW_H + 1.5 * TABLE_PAD
    );
    assert!(
        !named(&mut app, &mut frame, &ctx, "여기에 표 추가"),
        "the menu closed"
    );
    assert!(
        cell_focused(&ctx, id, 0, 0),
        "the first cell has the keyboard"
    );
}

#[test]
fn tab_and_enter_move_between_cells_and_tab_past_the_end_adds_a_row() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let id = app.add_table_note(Some(spot(&app, 160.0, 140.0)), 2, 2);
    settle(&mut app, &mut frame, &ctx);
    let none = egui::Modifiers::NONE;
    type_in(&mut app, &mut frame, &ctx, "품목");
    tap(&mut app, &mut frame, &ctx, egui::Key::Tab, none);
    assert_eq!(app.note_cell, Some((id, 0, 1)));
    assert!(cell_focused(&ctx, id, 0, 1));
    type_in(&mut app, &mut frame, &ctx, "금액");
    tap(&mut app, &mut frame, &ctx, egui::Key::Tab, none);
    assert_eq!(app.note_cell, Some((id, 1, 0)), "Tab wraps to the next row");
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::Tab,
        egui::Modifiers::SHIFT,
    );
    assert_eq!(app.note_cell, Some((id, 0, 1)), "Shift+Tab goes back");
    tap(&mut app, &mut frame, &ctx, egui::Key::Enter, none);
    assert_eq!(app.note_cell, Some((id, 1, 1)), "Enter goes down");
    type_in(&mut app, &mut frame, &ctx, "3,000");
    tap(&mut app, &mut frame, &ctx, egui::Key::ArrowUp, none);
    assert_eq!(app.note_cell, Some((id, 0, 1)));
    tap(&mut app, &mut frame, &ctx, egui::Key::ArrowDown, none);
    let h = app.notes[0].size[1];
    tap(&mut app, &mut frame, &ctx, egui::Key::Tab, none);
    assert_eq!(
        table(&app, id).rows.len(),
        3,
        "Tab in the last cell adds a row"
    );
    assert_eq!(app.note_cell, Some((id, 2, 0)));
    assert!(cell_focused(&ctx, id, 2, 0));
    assert!((app.notes[0].size[1] - h - TABLE_ROW_H).abs() < 0.01);
    assert_eq!(
        table(&app, id).rows,
        vec![vec!["품목", "금액"], vec!["", "3,000"], vec!["", ""]]
    );
    // Enter in the last row ends typing.
    tap(&mut app, &mut frame, &ctx, egui::Key::Enter, none);
    assert_eq!(app.note_cell, None);
    assert!(!cell_focused(&ctx, id, 2, 0));
}

#[test]
fn a_range_pasted_in_a_cell_fills_the_cells_from_there_as_one_step() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let id = app.add_table_note(Some(spot(&app, 160.0, 140.0)), 2, 2);
    app.note_cell = Some((id, 1, 1));
    app.note_cell_focus = true;
    settle(&mut app, &mut frame, &ctx);
    assert!(cell_focused(&ctx, id, 1, 1));
    let before = app.notes[0].clone();
    let col_w = |n: &crate::node::CanvasNote, c: usize| {
        n.table.as_ref().unwrap().shares()[c] * (n.size[0] - 2.0 * TABLE_PAD)
    };
    let undo = app.undo.len();
    run_frame(
        &mut app,
        &mut frame,
        &ctx,
        vec![egui::Event::Paste("a\tb\tc\r\nd\te\tf\r\n".into())],
    );
    settle(&mut app, &mut frame, &ctx);
    let t = table(&app, id);
    assert_eq!((t.rows.len(), t.cols()), (3, 4));
    assert_eq!(t.rows[1], vec!["", "a", "b", "c"]);
    assert_eq!(t.rows[2], vec!["", "d", "e", "f"]);
    assert_eq!(app.status, "붙여 넣었습니다: 2행 × 3열");
    assert_eq!(app.undo.len(), undo + 1);
    // The cells there before keep their size.
    let n = app.notes[0].clone();
    assert!((col_w(&n, 0) - col_w(&before, 0)).abs() < 0.5);
    assert!((n.size[1] - before.size[1] - TABLE_ROW_H).abs() < 0.01);
    // Words without tabs or line breaks go in the cell itself.
    run_frame(
        &mut app,
        &mut frame,
        &ctx,
        vec![egui::Event::Paste("x".into())],
    );
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(table(&app, id).rows[1][1], "ax");
    app.undo();
    app.undo();
    assert_eq!(table(&app, id), &**before.table.as_ref().unwrap());
    assert_eq!(app.notes[0].size, before.size);
}

#[test]
fn the_cell_menu_adds_and_takes_out_rows_and_columns_beside_the_cell() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let id = app.add_table_note(Some(spot(&app, 160.0, 140.0)), 3, 3);
    let words: Vec<Vec<String>> = (0..3)
        .map(|r| (0..3).map(|c| format!("{r}{c}")).collect())
        .collect();
    app.notes[0].table.as_mut().unwrap().rows = words.iter().cloned().map(Into::into).collect();
    app.note_cell = None;
    settle(&mut app, &mut frame, &ctx);
    let start = app.notes[0].clone();
    let cell_w = |app: &App| {
        let n = &app.notes[0];
        n.table.as_ref().unwrap().shares()[0] * (n.size[0] - 2.0 * TABLE_PAD)
    };
    let w0 = cell_w(&app);

    let at = cell_at(&app, id, 1, 1);
    right_click(&mut app, &mut frame, &ctx, at);
    click_named(&mut app, &mut frame, &ctx, "아래에 행 추가");
    let t = table(&app, id);
    assert_eq!(t.rows.len(), 4);
    assert_eq!(t.rows[2], vec!["", "", ""]);
    assert_eq!(t.rows[3][0], "20");
    assert!((app.notes[0].size[1] - start.size[1] - TABLE_ROW_H).abs() < 0.01);

    let at = cell_at(&app, id, 1, 1);
    right_click(&mut app, &mut frame, &ctx, at);
    click_named(&mut app, &mut frame, &ctx, "왼쪽에 열 추가");
    let t = table(&app, id);
    assert_eq!(t.cols(), 4);
    assert_eq!(t.rows[1], vec!["10", "", "11", "12"]);
    assert!(
        (cell_w(&app) - w0).abs() < 0.5,
        "the other columns kept their width"
    );

    let at = cell_at(&app, id, 1, 1);
    right_click(&mut app, &mut frame, &ctx, at);
    click_named(&mut app, &mut frame, &ctx, "열 삭제");
    let at = cell_at(&app, id, 2, 0);
    right_click(&mut app, &mut frame, &ctx, at);
    click_named(&mut app, &mut frame, &ctx, "행 삭제");
    assert_eq!(table(&app, id).rows, words);
    assert!((app.notes[0].size[0] - start.size[0]).abs() < 0.01);
    assert!((app.notes[0].size[1] - start.size[1]).abs() < 0.01);
    // Each was a step of its own.
    for _ in 0..4 {
        app.undo();
    }
    assert_eq!(table(&app, id).rows, words);
    app.redo();
    assert_eq!(table(&app, id).rows.len(), 4);
}

#[test]
fn the_table_is_copied_for_a_spreadsheet_and_as_markdown() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let id = app.add_table_note(Some(spot(&app, 160.0, 140.0)), 2, 2);
    app.notes[0].table.as_mut().unwrap().rows = vec![
        vec!["항목".into(), "금액".into()].into(),
        vec!["=1+1".into(), "1,500".into()].into(),
    ];
    app.note_cell = None;
    settle(&mut app, &mut frame, &ctx);
    let head = note_rect(&app, id).min + egui::vec2(60.0, 6.0);
    right_click(&mut app, &mut frame, &ctx, head);
    let copied = click_named(&mut app, &mut frame, &ctx, "표 복사 (엑셀용)");
    assert_eq!(copied, vec!["항목\t금액\r\n'=1+1\t1,500\r\n".to_string()]);
    assert_eq!(
        app.status,
        "표를 복사했습니다. 엑셀에 붙여 넣을 수 있습니다."
    );
    let at = cell_at(&app, id, 1, 0);
    right_click(&mut app, &mut frame, &ctx, at);
    let copied = click_named(&mut app, &mut frame, &ctx, "Markdown 표로 복사");
    assert_eq!(
        copied,
        vec!["| 항목 | 금액 |\n|---|---|\n| =1+1 | 1,500 |".to_string()]
    );
    right_click(&mut app, &mut frame, &ctx, head);
    click_named(&mut app, &mut frame, &ctx, "표 삭제");
    assert!(app.notes.is_empty());
    assert_eq!(app.status, "표를 삭제했습니다.");
}

#[test]
fn text_and_tables_are_saved_and_a_memo_writes_neither_field() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    app.add_note(None);
    let json = app.snapshot().to_json().unwrap();
    assert!(
        !json.contains("\"text_box\"") && !json.contains("\"table\""),
        "{json}"
    );
    app.add_text_box(Some([10.0, 10.0]));
    let id = app.add_table_note(Some([50.0, 50.0]), 2, 1);
    app.notes[2].table.as_mut().unwrap().rows[0][1] = "값".into();
    let json = app.snapshot().to_json().unwrap();
    let back = crate::store::StoredDoc::from_json(&json).unwrap();
    assert!(back.notes[1].is_text_box());
    assert_eq!(back.notes[2].table, app.notes[2].table);
    // A hand-edited file with ragged rows is made whole when it is opened.
    let mut doc = app.snapshot();
    let ragged = NoteTable {
        rows: vec![vec!["a".into()].into(), vec!["b".into(), "c".into()].into()],
        widths: vec![1.0],
        ..NoteTable::default()
    };
    doc.notes[2].table = Some(ragged.into());
    app.note_cell = Some((id, 5, 5));
    app.apply_doc(doc);
    let t = table(&app, id);
    assert_eq!(t.rows, vec![vec!["a", ""], vec!["b", "c"]]);
    assert!(t.widths.is_empty());
    assert_eq!(app.note_cell, None);
}

#[test]
fn a_column_edge_is_dragged_to_change_its_width() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let id = app.add_table_note(Some(spot(&app, 160.0, 140.0)), 2, 2);
    app.note_cell = None;
    settle(&mut app, &mut frame, &ctx);
    let size = app.notes[0].size;
    let body = cells_rect(&app, id);
    let edge = egui::pos2(body.center().x, body.min.y + body.height() * 0.75);
    let undo = app.undo.len();
    drag(
        &mut app,
        &mut frame,
        &ctx,
        edge,
        edge + egui::vec2(40.0, 0.0),
    );
    let s = table(&app, id).shares();
    assert!(
        (s[0] * body.width() - (body.width() / 2.0 + 40.0)).abs() < 2.0,
        "{s:?}"
    );
    assert_eq!(app.notes[0].size, size, "the table kept its size");
    assert_eq!(
        app.notes[0].pos,
        spot(&app, 160.0, 140.0),
        "the table did not move"
    );
    assert_eq!(app.undo.len(), undo + 1);
    // No narrower than its least width.
    let from = cell_edge(&app, id);
    drag(&mut app, &mut frame, &ctx, from, body.left_center());
    let s = table(&app, id).shares();
    assert!(
        s[0] * body.width() >= crate::node::TABLE_COL_MIN - 0.5,
        "{s:?}"
    );
    app.undo();
    app.undo();
    assert_eq!(table(&app, id).shares(), vec![0.5, 0.5]);
}

/// Between the first two columns, low in the table.
fn cell_edge(app: &App, id: usize) -> egui::Pos2 {
    let body = cells_rect(app, id);
    let s = table(app, id).shares();
    egui::pos2(
        body.min.x + s[0] * body.width(),
        body.min.y + body.height() * 0.75,
    )
}

#[test]
fn the_table_is_moved_by_its_cells_and_a_click_picks_a_cell() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let id = app.add_table_note(Some(spot(&app, 160.0, 140.0)), 3, 2);
    settle(&mut app, &mut frame, &ctx);
    let at = cell_at(&app, id, 1, 2);
    left_click(&mut app, &mut frame, &ctx, at);
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.note_cell, Some((id, 1, 2)));
    assert!(cell_focused(&ctx, id, 1, 2));
    type_in(&mut app, &mut frame, &ctx, "끝");
    assert_eq!(table(&app, id).rows[1][2], "끝");
    // While it is typed in, a drag picks cells (12-25): it is let go first.
    app.note_cell = None;
    settle(&mut app, &mut frame, &ctx);
    let undo = app.undo.len();
    let from = cell_at(&app, id, 1, 0);
    drag(
        &mut app,
        &mut frame,
        &ctx,
        from,
        from + egui::vec2(60.0, 30.0),
    );
    let (pos, start) = (app.notes[0].pos, spot(&app, 160.0, 140.0));
    assert!(
        (pos[0] - start[0] - 60.0).abs() < 2.0 && (pos[1] - start[1] - 30.0).abs() < 2.0,
        "{start:?} -> {pos:?}"
    );
    assert_eq!(app.undo.len(), undo + 1, "the move is one step");
    app.undo();
    assert_eq!(app.notes[0].pos, start);
}

#[test]
fn esc_or_a_click_on_the_canvas_stops_typing_in_a_cell() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let id = app.add_table_note(Some(spot(&app, 160.0, 140.0)), 2, 2);
    settle(&mut app, &mut frame, &ctx);
    assert!(cell_focused(&ctx, id, 0, 0));
    assert_eq!(
        app.note_bar,
        Some(id),
        "the font bar is there for the table"
    );
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::Escape,
        egui::Modifiers::NONE,
    );
    assert_eq!(app.note_cell, None);
    assert!(!cell_focused(&ctx, id, 0, 0));
    assert_eq!(app.notes.len(), 1, "Esc took nothing away");
    let at = cell_at(&app, id, 0, 1);
    left_click(&mut app, &mut frame, &ctx, at);
    settle(&mut app, &mut frame, &ctx);
    assert!(cell_focused(&ctx, id, 0, 1));
    let away = note_rect(&app, id).right_bottom() + egui::vec2(120.0, 80.0);
    left_click(&mut app, &mut frame, &ctx, away);
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.note_cell, None);
    // 12-20: the cell still had the keyboard as the click ended, and the bar came back.
    assert_eq!(app.note_bar, None, "the font bar goes with the typing");
}

#[test]
fn a_row_taken_out_under_the_cell_being_typed_in_is_not_typed_in() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let id = app.add_table_note(Some(spot(&app, 160.0, 140.0)), 2, 3);
    app.note_cell = Some((id, 2, 1));
    app.note_cell_focus = true;
    settle(&mut app, &mut frame, &ctx);
    app.table_op(id, [2, 1], crate::state::TableOp::DelRow);
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.note_cell, Some((id, 1, 1)), "the nearest cell");
    assert!(cell_focused(&ctx, id, 1, 1));
    // A cell no longer there (an undo can take a row away too) is not typed in.
    app.note_cell = Some((id, 2, 1));
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.note_cell, None);
    assert_eq!(table(&app, id).rows.len(), 2);
}

#[test]
fn text_and_tables_come_from_the_palette_and_the_search() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    app.run_command(Cmd::Text, true);
    assert!(app.notes.last().unwrap().is_text_box());
    app.run_command(Cmd::Table, true);
    let id = app.notes.last().unwrap().id;
    assert_eq!((table(&app, id).cols(), table(&app, id).rows.len()), (3, 3));
    open_page(&mut app, &mut frame, &ctx, crate::menupage::MenuPage::Node);
    let count = app.notes.len();
    click_named(&mut app, &mut frame, &ctx, "텍스트 추가");
    click_named(&mut app, &mut frame, &ctx, "표 추가");
    assert_eq!(app.notes.len(), count + 2, "{}", app.status);
    assert!(app.notes[count].is_text_box() && app.notes[count + 1].is_table());
    assert_eq!(Cmd::Text.title(crate::i18n::Lang::En), "Add text");
    assert_eq!(Cmd::Table.title(crate::i18n::Lang::En), "Add table");
    let id_is = |n: &crate::node::CanvasNote| n.id == id;
    app.notes
        .iter_mut()
        .find(|n| id_is(n))
        .unwrap()
        .table
        .as_mut()
        .unwrap()
        .rows[2][1] = "분기 매출".into();
    assert!(
        app.notes
            .iter()
            .find(|n| id_is(n))
            .unwrap()
            .words()
            .contains("분기 매출")
    );
}

#[test]
fn a_table_is_not_made_smaller_than_its_cells() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let id = app.add_table_note(Some(spot(&app, 160.0, 140.0)), 6, 6);
    app.note_cell = None;
    settle(&mut app, &mut frame, &ctx);
    let corner = note_rect(&app, id).max - egui::vec2(3.0, 3.0);
    let to = note_rect(&app, id).min + egui::vec2(5.0, 5.0);
    drag(&mut app, &mut frame, &ctx, corner, to);
    let size = app.notes[0].size;
    assert!(
        size[0] >= 6.0 * crate::node::TABLE_COL_MIN + 2.0 * TABLE_PAD - 0.01,
        "{size:?}"
    );
    assert!(
        size[1] >= NOTE_HEAD + 6.0 * TABLE_ROW_H / 2.0 + 1.5 * TABLE_PAD - 0.01,
        "{size:?}"
    );
}

/// QA 12-20: a pasted range is said to be cut only when it was, and by which limit.
#[test]
fn a_paste_says_which_limit_cut_it_and_a_tidy_one_is_not_cut() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    let id = app.add_table_note(Some([0.0, 0.0]), 2, 2);
    // Cells ending in a space, with a line break: tidied, nothing cut.
    app.paste_into_table(id, 0, 0, "값 \t\"두\n줄\"\r\n");
    assert_eq!(app.status, "붙여 넣었습니다: 1행 × 2열");
    assert_eq!(table(&app, id).rows[0], vec!["값", "두\n줄"]);
    // However long a cell is, and however many rows and columns come, all of it is kept.
    let long = "가".repeat(20_000);
    app.paste_into_table(id, 1, 1, &long);
    assert_eq!(app.status, "붙여 넣었습니다: 1행 × 1열");
    assert_eq!(table(&app, id).rows[1][1], long);
    let wide = vec![vec!["x"; 40].join("\t"); 1_500].join("\n");
    app.paste_into_table(id, 0, 0, &wide);
    assert_eq!(app.status, "붙여 넣었습니다: 1500행 × 40열");
    let t = table(&app, id);
    assert_eq!((t.rows.len(), t.cols()), (1_500, 40));
    assert!(t.rows.iter().flatten().all(|c| c == "x"));
}

/// Injection T7 (12-20): a ragged table in the saved file (edited by hand) is made whole
/// when the app starts with it, as when a file is opened.
#[test]
fn a_ragged_table_in_the_saved_file_is_made_whole_at_start() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    let id = app.add_table_note(Some([0.0, 0.0]), 2, 2);
    let ragged = NoteTable {
        rows: vec![
            vec!["a".into()].into(),
            vec!["b".into(), "c".into(), "d".into()].into(),
        ],
        widths: vec![1.0],
        ..NoteTable::default()
    };
    app.notes.iter_mut().find(|n| n.id == id).unwrap().table = Some(ragged.into());
    assert!(app.save_now(), "{}", app.status);
    let (mut back, _frame) = headless_app(&ctx);
    back.note_cell = Some((id, 5, 5));
    assert!(back.restore(), "{}", back.status);
    let t = table(&back, id);
    assert_eq!(t.rows, vec![vec!["a", "", ""], vec!["b", "c", "d"]]);
    assert!(t.widths.is_empty());
    assert_eq!(back.note_cell, None);
}

/// Snapshot 12-20: on a canvas of notes and tables with no node, the empty-canvas hint and
/// its button were drawn over them.
#[test]
fn the_empty_canvas_hint_is_not_drawn_over_notes_and_tables() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.nodes.clear();
    app.notes.clear();
    settle(&mut app, &mut frame, &ctx);
    let button = |n: &egui::accesskit::Node| n.label() == Some("＋ 첫 노드 만들기");
    assert!(
        any_widget(&mut app, &mut frame, &ctx, button).is_some(),
        "setup: an empty canvas shows the hint"
    );
    app.add_table_note(Some(spot(&app, 160.0, 140.0)), 3, 3);
    app.note_cell = None;
    settle(&mut app, &mut frame, &ctx);
    assert!(any_widget(&mut app, &mut frame, &ctx, button).is_none());
}

/// The note's text area or cells on screen, as drawn now: in the lens when it is there.
pub(super) fn body_on_screen(app: &App, id: usize) -> egui::Rect {
    let n = app.notes.iter().find(|n| n.id == id).unwrap();
    let (z, r) = app.note_on_screen(n);
    let ui_z = z.clamp(crate::node::LAYOUT_ZOOM_FLOOR, 2.5);
    let head = (NOTE_HEAD * ui_z).min(r.height() * 0.4).max(4.0);
    let pad = if n.is_table() { TABLE_PAD } else { 6.0 } * ui_z;
    egui::Rect::from_min_max(
        egui::pos2(r.min.x + pad, r.min.y + head + pad * 0.5),
        egui::pos2(r.max.x - pad, r.max.y - pad),
    )
}

/// The middle of cell (`row`, `col`) as drawn now.
fn cell_on_screen(app: &App, id: usize, row: usize, col: usize) -> egui::Pos2 {
    let body = body_on_screen(app, id);
    let t = table(app, id);
    let shares = t.shares();
    let x0: f32 = shares[..col].iter().sum::<f32>() * body.width();
    let h = body.height() / t.rows.len() as f32;
    egui::pos2(
        body.min.x + x0 + shares[col] * body.width() / 2.0,
        body.min.y + h * (row as f32 + 0.5),
    )
}

fn text_of(app: &App, id: usize) -> &str {
    &app.notes.iter().find(|n| n.id == id).unwrap().text
}

/// Zoomed out a note, a text box and a table are shown as the canvas is; added at 0.3.
fn zoomed_out_items(
    app: &mut App,
    frame: &mut eframe::Frame,
    ctx: &egui::Context,
) -> (usize, usize, usize) {
    settle(app, frame, ctx);
    app.zoom = 0.3;
    settle(app, frame, ctx);
    let memo = app.add_note(Some(spot(app, 60.0, 60.0)));
    app.notes.last_mut().unwrap().text = "메모".into();
    let text = app.add_text_box(Some(spot(app, 60.0, 200.0)));
    app.notes.last_mut().unwrap().text = "제목".into();
    let table = app.add_table_note(Some(spot(app, 240.0, 60.0)), 3, 3);
    app.note_focus = None;
    app.note_cell = None;
    app.note_cell_focus = false;
    settle(app, frame, ctx);
    assert_eq!(app.note_lens, None, "setup: nothing being typed in");
    (memo, text, table)
}

/// Asked 12-20: zoomed out, notes, text and tables can be typed in too. A click shows the
/// note in the lens, at a size its words can be read, and typing goes on after its words;
/// a click elsewhere or Esc puts it back. A drag still moves it.
#[test]
fn zoomed_out_a_click_types_in_a_note_a_text_and_a_table() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let (memo, text, grid) = zoomed_out_items(&mut app, &mut frame, &ctx);
    let small = app
        .note_on_screen(app.notes.iter().find(|n| n.id == memo).unwrap())
        .1;
    let away = {
        let c = app.central_rect.unwrap();
        egui::pos2(c[2] - 60.0, c[3] - 60.0)
    };

    let at = body_on_screen(&app, memo).center();
    left_click(&mut app, &mut frame, &ctx, at);
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.note_lens, Some(memo));
    let (lz, big) = app.note_on_screen(app.notes.iter().find(|n| n.id == memo).unwrap());
    assert!(lz >= crate::node::LAYOUT_ZOOM_FLOOR && big.width() > small.width() * 1.8);
    type_in(&mut app, &mut frame, &ctx, "!");
    assert_eq!(text_of(&app, memo), "메모!");
    left_click(&mut app, &mut frame, &ctx, away);
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.note_lens, None, "a click elsewhere");

    let at = body_on_screen(&app, text).center();
    left_click(&mut app, &mut frame, &ctx, at);
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.note_lens, Some(text));
    type_in(&mut app, &mut frame, &ctx, "?");
    assert_eq!(text_of(&app, text), "제목?");
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::Escape,
        egui::Modifiers::NONE,
    );
    assert_eq!(app.note_lens, None, "Esc");

    let at = cell_on_screen(&app, grid, 1, 1);
    left_click(&mut app, &mut frame, &ctx, at);
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.note_cell, Some((grid, 1, 1)));
    assert_eq!(app.note_lens, Some(grid));
    assert!(cell_focused(&ctx, grid, 1, 1));
    type_in(&mut app, &mut frame, &ctx, "12");
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::Tab,
        egui::Modifiers::NONE,
    );
    type_in(&mut app, &mut frame, &ctx, "x");
    assert_eq!(table(&app, grid).rows[1][1], "12");
    assert_eq!(table(&app, grid).rows[1][2], "x");
    // Another cell of the table in the lens.
    let at = cell_on_screen(&app, grid, 2, 0);
    left_click(&mut app, &mut frame, &ctx, at);
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.note_cell, Some((grid, 2, 0)));
    left_click(&mut app, &mut frame, &ctx, away);
    settle(&mut app, &mut frame, &ctx);
    assert_eq!((app.note_lens, app.note_cell), (None, None));

    // Still zoomed out, a drag on the note moves it.
    let before = app.notes.iter().find(|n| n.id == memo).unwrap().pos;
    let from = body_on_screen(&app, memo).center();
    drag(
        &mut app,
        &mut frame,
        &ctx,
        from,
        from + egui::vec2(30.0, 15.0),
    );
    let after = app.notes.iter().find(|n| n.id == memo).unwrap().pos;
    // Carried 30 by 15 px at 0.3: 100 by 50 on the canvas, less the steps before egui
    // calls it a drag.
    let (dx, dy) = (after[0] - before[0], after[1] - before[1]);
    assert!(
        (70.0..=101.0).contains(&dx) && (35.0..=51.0).contains(&dy),
        "{before:?} {after:?}"
    );
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.note_lens, None, "a drag is not a click");
}

/// The lens is over the cards drawn as tiles, and a click in it is the note's, not the
/// tile's under it.
#[test]
fn the_lens_is_over_a_card_tile_and_takes_its_clicks() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let (memo, ..) = zoomed_out_items(&mut app, &mut frame, &ctx);
    app.add_node("카드".into(), String::new(), true);
    let at = app.notes.iter().find(|n| n.id == memo).unwrap().pos;
    app.nodes.last_mut().unwrap().pos = [at[0] + 40.0, at[1] + 60.0];
    app.selected.clear();
    app.note_focus = Some(memo);
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.note_lens, Some(memo));
    let tile = app.nodes[0]
        .last_rect
        .map(|r| egui::Rect::from_min_max(egui::pos2(r[0], r[1]), egui::pos2(r[2], r[3])))
        .unwrap();
    let body = body_on_screen(&app, memo);
    assert!(
        body.contains(tile.center()),
        "setup: the tile is under the lens {tile:?} {body:?}"
    );
    left_click(&mut app, &mut frame, &ctx, tile.center());
    settle(&mut app, &mut frame, &ctx);
    assert!(app.selected.is_empty(), "the tile took the click");
    assert_eq!(app.note_lens, Some(memo));
    type_in(&mut app, &mut frame, &ctx, "!");
    assert_eq!(text_of(&app, memo), "메모!");
}

/// In the lens a text box is on paper: the canvas's colour over what it covers, so its
/// words are not read against a card or another note under it.
#[test]
fn a_text_box_in_the_lens_is_on_paper() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let (_, text, _) = zoomed_out_items(&mut app, &mut frame, &ctx);
    app.note_focus = Some(text);
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.note_lens, Some(text));
    let (_, lens) = app.note_on_screen(app.notes.iter().find(|n| n.id == text).unwrap());
    let out = crate::theme::test_pass(&ctx, frame_input(screen_rect(), vec![]), |ctx| {
        app.update(ctx, &mut frame)
    });
    fn papers(shape: &egui::Shape, lens: egui::Rect, found: &mut bool) {
        match shape {
            egui::Shape::Rect(r) => {
                *found |= r.fill.a() == 255
                    && (r.rect.min - lens.min).length() < 0.5
                    && (r.rect.max - lens.max).length() < 0.5;
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| papers(s, lens, found)),
            _ => {}
        }
    }
    let mut found = false;
    for c in &out.shapes {
        papers(&c.shape, lens, &mut found);
    }
    assert!(found, "no paper under the text box in the lens {lens:?}");
}
