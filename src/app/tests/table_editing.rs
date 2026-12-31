//! Editing tables on the canvas (the analysis of 12-20, docs/TABLE_EDITING_2026-12-20.md
//! §4): what a long cell shows, keys, undo, picking cells, columns and rows, totals,
//! sorting and filtering, joined cells, files and AI answers — through whole frames.
use super::canvas_tables::{
    body_on_screen, cell_focused, click_named, drag, right_click, spot, table, tap, type_in,
};
use super::*;
use crate::node::{CellAlign, NOTE_HEAD, TableTotal};
use crate::state::TableSel;

/// A table of these cells, nothing typed in.
fn new_table(
    app: &mut App,
    frame: &mut eframe::Frame,
    ctx: &egui::Context,
    cells: &[&[&str]],
) -> usize {
    run_frame(app, frame, ctx, vec![]);
    let id = app.add_table_note(Some(spot(app, 160.0, 140.0)), cells[0].len(), cells.len());
    let t = table_mut(app, id);
    for (r, row) in cells.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            t.rows[r][c] = cell.to_string();
        }
    }
    app.note_cell = None;
    app.note_cell_focus = false;
    settle(app, frame, ctx);
    id
}

fn table_mut(app: &mut App, id: usize) -> &mut crate::node::NoteTable {
    app.notes
        .iter_mut()
        .find(|n| n.id == id)
        .and_then(|n| n.table.as_mut())
        .expect("a table note")
}

fn note(app: &App, id: usize) -> &crate::node::CanvasNote {
    app.notes.iter().find(|n| n.id == id).unwrap()
}

/// Cell (`r`, `c`) on screen as drawn: rows of their own heights, a filter's rows left
/// out, a total row under them.
fn cell_rect(app: &App, id: usize, r: usize, c: usize) -> egui::Rect {
    let body = body_on_screen(app, id);
    let t = table(app, id);
    let rows = t.rows.len();
    let data = body.height() * rows as f32 / (rows + usize::from(t.total.is_some())) as f32;
    let hs = t.row_shares();
    let mut y = body.min.y;
    for x in t.shown_rows() {
        if x == r {
            break;
        }
        y += hs[x] * data;
    }
    let shares = t.shares();
    let x0: f32 = shares[..c].iter().sum::<f32>() * body.width();
    egui::Rect::from_min_size(
        egui::pos2(body.min.x + x0, y),
        egui::vec2(shares[c] * body.width(), hs[r] * data),
    )
}

fn cell_px(app: &App, id: usize, r: usize, c: usize) -> egui::Pos2 {
    cell_rect(app, id, r, c).center()
}

fn click(app: &mut App, frame: &mut eframe::Frame, ctx: &egui::Context, at: egui::Pos2) {
    left_click(app, frame, ctx, at);
    settle(app, frame, ctx);
}

/// A frame with these modifiers held.
fn run_mods(
    app: &mut App,
    frame: &mut eframe::Frame,
    ctx: &egui::Context,
    mods: egui::Modifiers,
    events: Vec<egui::Event>,
) {
    let mut events = events;
    events.insert(0, egui::Event::ModifiersChanged(mods));
    run_frame_with(app, frame, ctx, frame_input(screen_rect(), events));
}

fn shift_click(app: &mut App, frame: &mut eframe::Frame, ctx: &egui::Context, at: egui::Pos2) {
    let s = egui::Modifiers::SHIFT;
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: s,
    };
    run_mods(app, frame, ctx, s, vec![egui::Event::PointerMoved(at)]);
    run_mods(app, frame, ctx, s, vec![button(true)]);
    run_mods(app, frame, ctx, s, vec![button(false)]);
    run_mods(app, frame, ctx, egui::Modifiers::NONE, vec![]);
    settle(app, frame, ctx);
}

/// What the app copied in a frame of these events.
fn copied_by(
    app: &mut App,
    frame: &mut eframe::Frame,
    ctx: &egui::Context,
    events: Vec<egui::Event>,
) -> Vec<String> {
    let mut copied = Vec::new();
    for events in [events, vec![]] {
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

/// The words painted this frame: each laid-out text and where.
fn painted_texts(
    app: &mut App,
    frame: &mut eframe::Frame,
    ctx: &egui::Context,
) -> Vec<(egui::Pos2, std::sync::Arc<egui::Galley>)> {
    fn walk(s: &egui::Shape, out: &mut Vec<(egui::Pos2, std::sync::Arc<egui::Galley>)>) {
        match s {
            egui::Shape::Text(t) => out.push((t.pos, t.galley.clone())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let out = crate::theme::test_pass(ctx, frame_input(screen_rect(), vec![]), |ctx| {
        app.update(ctx, frame)
    });
    let mut texts = Vec::new();
    for clipped in &out.shapes {
        walk(&clipped.shape, &mut texts);
    }
    texts
}

/// The characters a galley shows (its text, as cut).
fn shown_of(g: &egui::Galley) -> String {
    g.rows
        .iter()
        .flat_map(|r| r.glyphs.iter().map(|gl| gl.chr))
        .collect()
}

fn ctrl() -> egui::Modifiers {
    egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    }
}

/// Opens the submenu `menu` of the menu that is open and clicks `item` in it.
fn submenu_click(
    app: &mut App,
    frame: &mut eframe::Frame,
    ctx: &egui::Context,
    menu: &str,
    item: &str,
) {
    let at = any_widget(app, frame, ctx, |n| n.label() == Some(menu))
        .unwrap_or_else(|| panic!("no menu {menu}"));
    for _ in 0..3 {
        run_frame(app, frame, ctx, vec![egui::Event::PointerMoved(at)]);
    }
    click_named(app, frame, ctx, item);
}

/// 4.1-1: a long cell shows one line cut at its edge with "…" (laid out in full, 2,000
/// characters made 1.7 million vertices), a word cut short does not read as another
/// ("수량" was drawn as "수링"), and the whole is shown under the pointer.
#[test]
fn a_long_cell_is_cut_with_an_ellipsis_and_shown_whole_on_hover() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let long = "가나다라마바사아자차카타파하 ".repeat(130);
    let id = new_table(
        &mut app,
        &mut frame,
        &ctx,
        &[&["품목", "수량"], &[&long, "3"]],
    );
    table_mut(&mut app, id).widths = vec![0.92, 0.08];
    settle(&mut app, &mut frame, &ctx);
    let texts = painted_texts(&mut app, &mut frame, &ctx);
    let long_cell = cell_rect(&app, id, 1, 0);
    let in_long: Vec<_> = texts
        .iter()
        .filter(|(p, _)| long_cell.contains(*p + egui::vec2(1.0, 1.0)))
        .collect();
    assert_eq!(in_long.len(), 1, "one line");
    let g = &in_long[0].1;
    assert!(g.elided, "cut with …");
    assert!(shown_of(g).ends_with('…'), "{}", shown_of(g));
    let vertices: usize = g.rows.iter().map(|r| r.visuals.mesh.vertices.len()).sum();
    assert!(vertices < 2_000, "{vertices} vertices");
    // The narrow column's header: what is shown is how it starts, then "…".
    let head = cell_rect(&app, id, 0, 1);
    let shown: Vec<String> = texts
        .iter()
        .filter(|(p, _)| head.contains(*p + egui::vec2(1.0, 1.0)))
        .map(|(_, g)| shown_of(g))
        .collect();
    assert!(!shown.is_empty());
    for s in &shown {
        let kept = s.trim_end_matches('…');
        assert!(
            s == "수량" || "수량".starts_with(kept) && s.ends_with('…'),
            "{s:?}"
        );
    }
    assert!(shown.iter().any(|s| s.ends_with('…')), "{shown:?}");
    // Under the pointer, the cell's words in full (up to 600 characters).
    let at = cell_px(&app, id, 1, 0);
    run_frame(
        &mut app,
        &mut frame,
        &ctx,
        vec![egui::Event::PointerMoved(at)],
    );
    for _ in 0..60 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    let whole: String = long.chars().take(600).collect();
    let texts = painted_texts(&mut app, &mut frame, &ctx);
    assert!(texts.iter().any(|(_, g)| g.text() == whole), "the tooltip");
}

/// 4.1-2: bigger words make the rows higher (the table grows), and the table cannot be
/// made smaller than a line of them.
#[test]
fn bigger_words_make_the_rows_higher() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(
        &mut app,
        &mut frame,
        &ctx,
        &[&["a", "b"], &["c", "d"], &["e", "f"]],
    );
    let before = note(&app, id).size[1];
    let mut style = note(&app, id).style.clone();
    style.size = Some(36.0);
    app.apply_memo_style(&ctx, crate::memofont::MemoTarget::Note(id), style);
    settle(&mut app, &mut frame, &ctx);
    let n = note(&app, id);
    let row_min = crate::node::table_row_min(36.0);
    let data = crate::tables::data_h(n);
    let lowest = n
        .table
        .as_ref()
        .unwrap()
        .row_shares()
        .iter()
        .fold(f32::MAX, |m, s| m.min(s * data));
    assert!(lowest >= row_min - 0.5, "{lowest} < {row_min}");
    assert!(n.size[1] > before + 20.0);
    let least = crate::tables::least_size(n);
    assert!(least[1] >= NOTE_HEAD + 3.0 * row_min, "{least:?}");
    // One undo takes the size and the rows back.
    app.undo();
    assert_eq!(note(&app, id).size[1], before);
}

/// 4.1-3: Shift+Enter goes up a cell (it went down: Shift was let through), Shift with an
/// arrow picks words in the cell instead of leaving it, Alt+Enter is a line break in the
/// cell, and with lines the arrows go through them before leaving.
#[test]
fn shift_enter_goes_up_and_alt_enter_breaks_the_line() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(
        &mut app,
        &mut frame,
        &ctx,
        &[&["", ""], &["", ""], &["", ""]],
    );
    let at = cell_px(&app, id, 1, 0);
    click(&mut app, &mut frame, &ctx, at);
    assert_eq!(app.note_cell, Some((id, 1, 0)));
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::Enter,
        egui::Modifiers::SHIFT,
    );
    assert_eq!(app.note_cell, Some((id, 0, 0)));
    assert!(cell_focused(&ctx, id, 0, 0));
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::Enter,
        egui::Modifiers::NONE,
    );
    assert_eq!(app.note_cell, Some((id, 1, 0)));
    type_in(&mut app, &mut frame, &ctx, "ab");
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::ArrowDown,
        egui::Modifiers::SHIFT,
    );
    assert_eq!(app.note_cell, Some((id, 1, 0)), "Shift+↓ stays in the cell");
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::End,
        egui::Modifiers::NONE,
    );
    let h0 = table(&app, id).row_shares()[1];
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::Enter,
        egui::Modifiers::ALT,
    );
    type_in(&mut app, &mut frame, &ctx, "c");
    assert_eq!(table(&app, id).rows[1][0], "ab\nc");
    assert_eq!(app.note_cell, Some((id, 1, 0)));
    assert!(
        cell_focused(&ctx, id, 1, 0),
        "still typing after the line break"
    );
    assert!(
        table(&app, id).row_shares()[1] > h0 * 1.3,
        "the row grew for two lines"
    );
    // On the second line ↑ goes to the first; there, ↑ leaves the cell.
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::ArrowUp,
        egui::Modifiers::NONE,
    );
    assert_eq!(app.note_cell, Some((id, 1, 0)));
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::ArrowUp,
        egui::Modifiers::NONE,
    );
    assert_eq!(app.note_cell, Some((id, 0, 0)));
}

/// 4.1-4: after the cell's own Ctrl+Z took the words back, the next Ctrl+Z undoes the step
/// before, not a step that changes nothing.
#[test]
fn undo_after_a_cells_own_undo_is_not_empty() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(&mut app, &mut frame, &ctx, &[&["", ""], &["", ""]]);
    let at = cell_px(&app, id, 0, 0);
    click(&mut app, &mut frame, &ctx, at);
    type_in(&mut app, &mut frame, &ctx, "1");
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::Escape,
        egui::Modifiers::NONE,
    );
    let at = cell_px(&app, id, 0, 1);
    click(&mut app, &mut frame, &ctx, at);
    type_in(&mut app, &mut frame, &ctx, "abc");
    assert_eq!(table(&app, id).rows[0][1], "abc");
    tap(&mut app, &mut frame, &ctx, egui::Key::Z, ctrl());
    assert_eq!(table(&app, id).rows[0][1], "", "the cell's own undo");
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::Escape,
        egui::Modifiers::NONE,
    );
    app.undo();
    assert_eq!(
        table(&app, id).rows[0],
        vec!["", ""],
        "the step before was undone"
    );
}

/// 4.1-5: a screen reader is told each cell, by row and column, with its words.
#[test]
fn cells_are_told_to_a_screen_reader() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    new_table(
        &mut app,
        &mut frame,
        &ctx,
        &[&["품목", "수량"], &["사과", "1,234"]],
    );
    ctx.enable_accesskit();
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let out = crate::theme::test_pass(&ctx, frame_input(screen_rect(), vec![]), |ctx| {
        app.update(ctx, &mut frame)
    });
    let update = out.platform_output.accesskit_update.expect("a tree");
    let cells: Vec<(Option<usize>, Option<usize>, String)> = update
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == egui::accesskit::Role::Cell)
        .map(|(_, n)| {
            (
                n.row_index(),
                n.column_index(),
                n.label().unwrap_or_default().to_string(),
            )
        })
        .collect();
    assert!(
        cells.contains(&(Some(1), Some(1), "1,234".to_string())),
        "{cells:?}"
    );
    assert!(
        cells.contains(&(Some(0), Some(0), "품목".to_string())),
        "{cells:?}"
    );
}

/// 4.2-6 and 4.2-7: numbers stand to the right as drawn; the menu sets a column's
/// alignment and turns the header row off.
#[test]
fn numbers_are_drawn_right_and_the_menu_sets_alignment_and_header() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(
        &mut app,
        &mut frame,
        &ctx,
        &[&["품목", "수량"], &["사과", "7"]],
    );
    let cell = cell_rect(&app, id, 1, 1);
    let texts = painted_texts(&mut app, &mut frame, &ctx);
    let (pos, g) = texts
        .iter()
        .find(|(p, g)| g.text() == "7" && cell.contains(*p + egui::vec2(1.0, 1.0)))
        .expect("the number");
    let right = pos.x + g.rect.max.x;
    assert!(
        cell.max.x - right < crate::node::TABLE_CELL_INSET + 2.0,
        "{right} in {cell:?}"
    );
    let at = cell_px(&app, id, 1, 1);
    right_click(&mut app, &mut frame, &ctx, at);
    submenu_click(&mut app, &mut frame, &ctx, "칸", "가운데");
    assert_eq!(table(&app, id).aligns[1], CellAlign::Center);
    let at = cell_px(&app, id, 1, 1);
    right_click(&mut app, &mut frame, &ctx, at);
    submenu_click(&mut app, &mut frame, &ctx, "표 모양", "첫 행은 머리글");
    assert!(!table(&app, id).header);
    app.undo();
    assert!(table(&app, id).header);
}

/// 4.2-8: Shift+click picks cells; Ctrl+C copies them as a spreadsheet range, Delete
/// empties them in one undo step, Ctrl+V pastes one copied cell into all of them.
#[test]
fn picked_cells_copy_empty_and_paste() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(
        &mut app,
        &mut frame,
        &ctx,
        &[&["품목", "수량"], &["사과", "3"], &["배", "5"]],
    );
    let at = cell_px(&app, id, 1, 0);
    click(&mut app, &mut frame, &ctx, at);
    assert_eq!(app.note_cell, Some((id, 1, 0)));
    let at = cell_px(&app, id, 2, 1);
    shift_click(&mut app, &mut frame, &ctx, at);
    assert_eq!(
        app.table_sel,
        Some(TableSel {
            id,
            a: [1, 0],
            b: [2, 1]
        })
    );
    assert_eq!(app.note_cell, None, "picking is not typing");
    let copied = copied_by(&mut app, &mut frame, &ctx, vec![egui::Event::Copy]);
    assert_eq!(copied, vec!["사과\t3\r\n배\t5\r\n".to_string()]);
    let steps = app.undo.len();
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::Delete,
        egui::Modifiers::NONE,
    );
    assert_eq!(table(&app, id).rows[1], vec!["", ""]);
    assert_eq!(table(&app, id).rows[2], vec!["", ""]);
    assert_eq!(app.status, "칸 4개를 비웠습니다.");
    assert_eq!(app.undo.len(), steps + 1);
    assert_eq!(
        table(&app, id).rows[0],
        vec!["품목", "수량"],
        "the rest is kept"
    );
    run_frame(
        &mut app,
        &mut frame,
        &ctx,
        vec![egui::Event::Paste("x".into())],
    );
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(table(&app, id).rows[1], vec!["x", "x"]);
    assert_eq!(table(&app, id).rows[2], vec!["x", "x"]);
    assert!(app.notes.len() == 1, "no note made from the paste");
    // Ctrl+X: copied and emptied.
    let copied = copied_by(&mut app, &mut frame, &ctx, vec![egui::Event::Cut]);
    assert_eq!(copied, vec!["x\tx\r\nx\tx\r\n".to_string()]);
    assert_eq!(table(&app, id).rows[2], vec!["", ""]);
}

/// 4.2-8: the arrows move the pick, Shift grows it, Ctrl+A picks every cell, a letter
/// typed replaces the first cell's words and goes on typing there, Esc in a cell leaves it
/// picked, and a click elsewhere lets it go.
#[test]
fn the_pick_moves_with_the_keys_and_typing_starts_in_it() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(
        &mut app,
        &mut frame,
        &ctx,
        &[&["a", "b", "c"], &["d", "e", "f"], &["g", "h", "i"]],
    );
    let at = cell_px(&app, id, 1, 1);
    click(&mut app, &mut frame, &ctx, at);
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::Escape,
        egui::Modifiers::NONE,
    );
    assert_eq!(app.note_cell, None);
    let one = |at: [usize; 2]| Some(TableSel { id, a: at, b: at });
    assert_eq!(app.table_sel, one([1, 1]), "Esc leaves the cell picked");
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::ArrowUp,
        egui::Modifiers::NONE,
    );
    assert_eq!(app.table_sel, one([0, 1]));
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::ArrowDown,
        egui::Modifiers::SHIFT,
    );
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::ArrowRight,
        egui::Modifiers::SHIFT,
    );
    assert_eq!(
        app.table_sel,
        Some(TableSel {
            id,
            a: [0, 1],
            b: [1, 2]
        })
    );
    tap(&mut app, &mut frame, &ctx, egui::Key::A, ctrl());
    assert_eq!(
        app.table_sel,
        Some(TableSel {
            id,
            a: [0, 0],
            b: [2, 2]
        })
    );
    assert!(
        app.selected.is_empty(),
        "Ctrl+A picked cells, not the cards"
    );
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::ArrowRight,
        egui::Modifiers::NONE,
    );
    assert_eq!(app.table_sel, one([2, 2]));
    type_in(&mut app, &mut frame, &ctx, "z");
    type_in(&mut app, &mut frame, &ctx, "w");
    assert_eq!(table(&app, id).rows[2][2], "zw");
    assert_eq!(app.note_cell, Some((id, 2, 2)));
    assert_eq!(app.table_sel, None);
    app.undo();
    assert_eq!(
        table(&app, id).rows[2][2],
        "i",
        "one step for what was typed"
    );
    // Shift+drag picks too, and a click outside lets the pick go.
    app.note_cell = None;
    settle(&mut app, &mut frame, &ctx);
    let (from, to) = (cell_px(&app, id, 0, 0), cell_px(&app, id, 1, 1));
    let s = egui::Modifiers::SHIFT;
    let button = |at, pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: s,
    };
    run_mods(
        &mut app,
        &mut frame,
        &ctx,
        s,
        vec![egui::Event::PointerMoved(from)],
    );
    run_mods(&mut app, &mut frame, &ctx, s, vec![button(from, true)]);
    for i in 1..=6 {
        let p = from + (to - from) * (i as f32 / 6.0);
        run_mods(
            &mut app,
            &mut frame,
            &ctx,
            s,
            vec![egui::Event::PointerMoved(p)],
        );
    }
    run_mods(&mut app, &mut frame, &ctx, s, vec![button(to, false)]);
    settle(&mut app, &mut frame, &ctx);
    let pos = note(&app, id).pos;
    assert_eq!(
        app.table_sel,
        Some(TableSel {
            id,
            a: [0, 0],
            b: [1, 1]
        })
    );
    assert_eq!(note(&app, id).pos, pos, "Shift+drag did not move the table");
    let away = {
        let c = app.central_rect.unwrap();
        egui::pos2(c[2] - 60.0, c[3] - 60.0)
    };
    click(&mut app, &mut frame, &ctx, away);
    assert_eq!(app.table_sel, None);
}

/// 4.2-9: the search finds words in table cells and notes, by the cell or line they are
/// in; a cell found is typed in.
#[test]
fn the_search_finds_table_cells_and_goes_to_them() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(
        &mut app,
        &mut frame,
        &ctx,
        &[&["품목", "수량"], &["사과", "3"]],
    );
    let memo = app.add_note(Some(spot(&app, 500.0, 300.0)));
    app.notes.last_mut().unwrap().text = "첫 줄\n사과 사기".into();
    app.note_focus = None;
    settle(&mut app, &mut frame, &ctx);
    let _ = memo;
    open_page(&mut app, &mut frame, &ctx, crate::menupage::MenuPage::Node);
    app.search = "사과".into();
    settle(&mut app, &mut frame, &ctx);
    assert!(
        any_widget(&mut app, &mut frame, &ctx, |n| n.label()
            == Some("메모: 사과 사기"))
        .is_some()
    );
    click_named(&mut app, &mut frame, &ctx, "표: 사과");
    assert_eq!(app.note_cell, Some((id, 1, 0)));
    app.search = "없는 말".into();
    settle(&mut app, &mut frame, &ctx);
    let texts = painted_texts(&mut app, &mut frame, &ctx);
    assert!(texts.iter().any(|(_, g)| g.text() == "일치하는 항목 없음"));
}

/// 4.2-10: a table becomes a node's prompt from its menu, as a Markdown table under an
/// instruction; and goes at the end of the prompt of the node picked.
#[test]
fn a_table_becomes_a_nodes_prompt() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(
        &mut app,
        &mut frame,
        &ctx,
        &[&["품목", "수량"], &["사과", "3"]],
    );
    let at = cell_px(&app, id, 1, 0);
    right_click(&mut app, &mut frame, &ctx, at);
    submenu_click(
        &mut app,
        &mut frame,
        &ctx,
        "내보내기·AI로",
        "이 표로 새 노드 만들기",
    );
    assert_eq!(app.nodes.len(), 1, "{}", app.status);
    let node = &app.nodes[0];
    assert_eq!(node.title, "표 — 품목");
    assert!(
        node.prompt
            .contains("| 품목 | 수량 |\n|---|---|\n| 사과 | 3 |"),
        "{}",
        node.prompt
    );
    assert!(app.selected.contains(&node.id));
    let card = node.id;
    app.nodes[0].prompt = "요약해 줘".into();
    app.table_into_prompt(id, card);
    assert!(
        app.nodes[0].prompt.starts_with("요약해 줘\n\n| 품목 |"),
        "{}",
        app.nodes[0].prompt
    );
    app.undo();
    assert_eq!(app.nodes[0].prompt, "요약해 줘");
}

/// 4.2-11: a double click on a column's edge fits the column to its words (the table
/// widens, the other columns keep their size); the menu makes the columns equal.
#[test]
fn a_column_edge_double_clicked_fits_its_words() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(
        &mut app,
        &mut frame,
        &ctx,
        &[
            &["아주 긴 품목 이름입니다 정말로", "b", "c"],
            &["x", "y", "z"],
        ],
    );
    let inner = |app: &App| crate::tables::inner_w(note(app, id).size[0]);
    let widths = |app: &App| -> Vec<f32> {
        table(app, id)
            .shares()
            .iter()
            .map(|s| s * inner(app))
            .collect()
    };
    let before = widths(&app);
    let edge = {
        let r = cell_rect(&app, id, 1, 0);
        egui::pos2(r.max.x, r.center().y)
    };
    for pressed in [true, false, true, false] {
        run_frame(
            &mut app,
            &mut frame,
            &ctx,
            vec![egui::Event::PointerMoved(edge), left_button(edge, pressed)],
        );
    }
    settle(&mut app, &mut frame, &ctx);
    let after = widths(&app);
    assert!(after[0] > before[0], "{before:?} → {after:?}");
    // Its words now show whole.
    let head = cell_rect(&app, id, 0, 0);
    let texts = painted_texts(&mut app, &mut frame, &ctx);
    let (_, g) = texts
        .iter()
        .find(|(p, _)| head.contains(*p + egui::vec2(1.0, 1.0)))
        .expect("the header's words");
    assert!(!g.elided, "{}", shown_of(g));
    assert!((after[1] - before[1]).abs() < 0.5 && (after[2] - before[2]).abs() < 0.5);
    app.table_equal_widths(id);
    let w = widths(&app);
    assert!((w[0] - w[2]).abs() < 0.01, "{w:?}");
}

/// 4.2-11: the table's own outer edges have no grip; double-clicked just inside them, the
/// last column fits its words and the last row its lines.
#[test]
fn the_last_columns_and_rows_outer_edge_fits_too() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(
        &mut app,
        &mut frame,
        &ctx,
        &[
            &["a", "b", "아주 긴 마지막 열의 글입니다 정말로"],
            &["x", "y", "z"],
        ],
    );
    let double = |app: &mut App, frame: &mut eframe::Frame, at: egui::Pos2| {
        // A second away from any click before (or egui counts a third click).
        for _ in 0..60 {
            run_frame(app, frame, &ctx, vec![]);
        }
        for pressed in [true, false, true, false] {
            run_frame(
                app,
                frame,
                &ctx,
                vec![egui::Event::PointerMoved(at), left_button(at, pressed)],
            );
        }
        settle(app, frame, &ctx);
    };
    let last_w =
        |app: &App| table(app, id).shares()[2] * crate::tables::inner_w(note(app, id).size[0]);
    let before = last_w(&app);
    let edge = {
        let r = cell_rect(&app, id, 1, 2);
        egui::pos2(r.max.x - 2.0, r.center().y)
    };
    double(&mut app, &mut frame, edge);
    assert!(last_w(&app) > before + 20.0, "{before} → {}", last_w(&app));
    // As on an inner edge, fitting is all it does: no cell opened to type in.
    assert_eq!(app.note_cell, None);
    let head = cell_rect(&app, id, 0, 2);
    let texts = painted_texts(&mut app, &mut frame, &ctx);
    let (_, g) = texts
        .iter()
        .find(|(p, _)| head.contains(*p + egui::vec2(1.0, 1.0)))
        .expect("the last header's words");
    assert!(!g.elided, "{}", shown_of(g));

    // The last row's lines: three, so it grows to hold them.
    table_mut(&mut app, id).rows[1][0] = "하나\n둘\n셋".into();
    settle(&mut app, &mut frame, &ctx);
    let low = cell_rect(&app, id, 1, 0);
    let edge = egui::pos2(low.center().x, low.max.y - 2.0);
    double(&mut app, &mut frame, edge);
    let high = cell_rect(&app, id, 1, 0);
    assert_eq!(app.note_cell, None);
    assert!(
        high.height() > low.height() * 2.0,
        "{} → {}",
        low.height(),
        high.height()
    );
}

/// 4.3-12: a row's edge dragged makes it higher and the one under it lower; the table
/// keeps its size.
#[test]
fn a_row_edge_drags_to_change_row_heights() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(
        &mut app,
        &mut frame,
        &ctx,
        &[&["a", "b"], &["c", "d"], &["e", "f"]],
    );
    // Rows tall enough to share.
    grow_rows(&mut app, id, 60.0);
    settle(&mut app, &mut frame, &ctx);
    let size = note(&app, id).size;
    let edge = {
        let r = cell_rect(&app, id, 0, 0);
        egui::pos2(r.center().x - 20.0, r.max.y)
    };
    drag(
        &mut app,
        &mut frame,
        &ctx,
        edge,
        edge + egui::vec2(0.0, 20.0),
    );
    settle(&mut app, &mut frame, &ctx);
    let hs = table(&app, id).row_shares();
    assert!(hs[0] > hs[2] + 0.05 && hs[1] < hs[2] - 0.05, "{hs:?}");
    assert_eq!(note(&app, id).size, size);
    app.undo();
    let hs = table(&app, id).row_shares();
    assert!((hs[0] - hs[1]).abs() < 1e-4, "{hs:?}");
}

/// Grows the note by `extra` canvas units a row.
fn grow_rows(app: &mut App, id: usize, extra: f32) {
    let rows = table(app, id).rows.len() as f32;
    let n = app.notes.iter_mut().find(|n| n.id == id).unwrap();
    n.size[1] += extra * rows;
}

/// 4.3-13: a total row adds up the columns of numbers under the rows; the rows keep
/// their height and their cells are where they were.
#[test]
fn a_total_row_adds_up_under_the_rows() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(
        &mut app,
        &mut frame,
        &ctx,
        &[&["품목", "금액"], &["사과", "1,500원"], &["배", "2,000원"]],
    );
    let data = crate::tables::data_h(note(&app, id));
    app.table_total(id, Some(TableTotal::Sum));
    settle(&mut app, &mut frame, &ctx);
    assert!((crate::tables::data_h(note(&app, id)) - data).abs() < 0.5);
    let texts = painted_texts(&mut app, &mut frame, &ctx);
    let shown: Vec<String> = texts.iter().map(|(_, g)| g.text().to_string()).collect();
    assert!(shown.iter().any(|s| s == "3,500원"), "{shown:?}");
    assert!(shown.iter().any(|s| s == "합계"));
    let at = cell_px(&app, id, 2, 1);
    click(&mut app, &mut frame, &ctx, at);
    assert_eq!(
        app.note_cell,
        Some((id, 2, 1)),
        "the cell, not the total under it"
    );
    app.table_total(id, Some(TableTotal::Average));
    assert_eq!(
        table(&app, id).totals().unwrap()[1].as_deref(),
        Some("1,750원")
    );
}

/// 4.3-14: sorted by a column's values, and filtered to the rows of one value: the rows
/// shown are drawn from the top and typed in where they are; Tab past the end of a filtered
/// table adds no row (it would be hidden).
#[test]
fn sorting_and_filtering_rows() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(
        &mut app,
        &mut frame,
        &ctx,
        &[
            &["과일", "수"],
            &["사과", "10"],
            &["배", "9"],
            &["사과", "1,000"],
        ],
    );
    app.table_sort(id, 1, true);
    let col: Vec<String> = table(&app, id).rows.iter().map(|r| r[1].clone()).collect();
    assert_eq!(col, vec!["수", "1,000", "10", "9"]);
    assert_eq!(
        app.status,
        "«수» 열의 큰 값부터 정렬했습니다. Ctrl+Z로 되돌립니다."
    );
    app.table_filter(id, 0, "사과".into());
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(table(&app, id).shown_rows(), vec![0, 1, 2]);
    assert!(app.status.contains("1행 숨김"), "{}", app.status);
    app.table_filter(id, 0, "배".into());
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(table(&app, id).shown_rows(), vec![0, 3]);
    let at = cell_px(&app, id, 3, 1);
    click(&mut app, &mut frame, &ctx, at);
    assert_eq!(app.note_cell, Some((id, 3, 1)));
    let rows = table(&app, id).rows.len();
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::Tab,
        egui::Modifiers::NONE,
    );
    assert_eq!(table(&app, id).rows.len(), rows, "no hidden row added");
    // Narrow, the line under the rows saying what is hidden ends in "…" at the table's edge.
    app.note_cell = None;
    let wide = note(&app, id).size[0];
    grow_rows(&mut app, id, 4.0);
    if let Some(n) = app.notes.iter_mut().find(|n| n.id == id) {
        n.size[0] = 90.0;
    }
    settle(&mut app, &mut frame, &ctx);
    let texts = painted_texts(&mut app, &mut frame, &ctx);
    let (_, g) = texts
        .iter()
        .find(|(_, g)| g.text().contains("에서 해제"))
        .expect("the hidden rows' line");
    assert!(g.elided && shown_of(g).ends_with('…'), "{}", shown_of(g));
    if let Some(n) = app.notes.iter_mut().find(|n| n.id == id) {
        n.size[0] = wide;
    }
    app.table_unfilter(id);
    assert_eq!(table(&app, id).shown_rows().len(), rows);
}

/// 4.3-15: joined cells are typed in as one (a click anywhere in them types in their top
/// left; Tab goes past them), and a colour picked colours the cells.
#[test]
fn joined_cells_are_typed_in_as_one() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(
        &mut app,
        &mut frame,
        &ctx,
        &[&["a", "b", "c"], &["d", "e", "f"], &["g", "h", "i"]],
    );
    app.table_merge(id, [0, 0, 1, 1]);
    assert_eq!(table(&app, id).merges.len(), 1, "{}", app.status);
    assert_eq!(table(&app, id).rows[0][0], "a b d e");
    settle(&mut app, &mut frame, &ctx);
    let at = cell_px(&app, id, 1, 1);
    click(&mut app, &mut frame, &ctx, at);
    assert_eq!(app.note_cell, Some((id, 0, 0)));
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::Tab,
        egui::Modifiers::NONE,
    );
    assert_eq!(app.note_cell, Some((id, 0, 2)));
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::Tab,
        egui::Modifiers::NONE,
    );
    assert_eq!(app.note_cell, Some((id, 1, 2)), "past the covered cells");
    tap(
        &mut app,
        &mut frame,
        &ctx,
        egui::Key::Enter,
        egui::Modifiers::SHIFT,
    );
    assert_eq!(app.note_cell, Some((id, 0, 2)));
    app.table_fill(id, [2, 0, 2, 1], Some([214, 242, 222]));
    assert_eq!(table(&app, id).fill_of(2, 1), Some([214, 242, 222]));
    app.table_unmerge(id, [1, 0, 1, 0]);
    assert!(table(&app, id).merges.is_empty());
}

/// 4.3-16: a table saved as CSV and as Excel comes back the same from the file, as a new
/// table; a file of semicolons is read too.
#[test]
fn tables_go_to_files_and_come_back() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(
        &mut app,
        &mut frame,
        &ctx,
        &[
            &["품목", "메모"],
            &["사과, 국산", "두\n줄"],
            &["=1+1", "007"],
        ],
    );
    let dir = std::env::temp_dir().join(format!("sc-table-files-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let csv = dir.join("t.csv");
    app.save_table_file(id, crate::tables::TableFile::Csv, &csv);
    assert_eq!(app.status, "표를 파일로 저장했습니다: t.csv");
    assert!(
        std::fs::read(&csv)
            .unwrap()
            .starts_with("\u{feff}".as_bytes())
    );
    let made = app
        .import_table_file(&csv, Some([0.0, 600.0]))
        .expect("a table");
    let back = table(&app, made).rows.clone();
    assert_eq!(back[1], vec!["사과, 국산", "두\n줄"]);
    assert_eq!(
        back[2],
        vec!["=1+1", "007"],
        "as it was, without the file's mark"
    );
    let written = std::fs::read_to_string(&csv).unwrap();
    assert!(written.contains("'=1+1"), "a formula is words in the file");
    let xlsx = dir.join("t.xlsx");
    app.save_table_file(id, crate::tables::TableFile::Xlsx, &xlsx);
    let made = app.import_table_file(&xlsx, None).expect("a table");
    assert_eq!(table(&app, made).rows[1][0], "사과, 국산");
    assert_eq!(table(&app, made).rows[2][1], "007");
    let semi = dir.join("s.csv");
    std::fs::write(&semi, "a;b\n1;2\n").unwrap();
    let made = app.import_table_file(&semi, None).expect("a table");
    assert_eq!(table(&app, made).rows, vec![vec!["a", "b"], vec!["1", "2"]]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 4.3-17: the first table of a node's answer goes on the canvas as a table.
#[test]
fn an_answers_table_goes_on_the_canvas() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    app.add_node("분석".into(), "p".into(), true);
    let card = app.nodes[0].id;
    app.nodes[0].output =
        "결과입니다.\n\n| 지역 | 매출 |\n|---|---:|\n| 서울 | 1,200 |\n| 부산 | 800 |\n".into();
    let count = app.notes.len();
    app.table_from_output(card);
    assert_eq!(app.notes.len(), count + 1, "{}", app.status);
    let t = app.notes.last().unwrap().table.as_ref().unwrap();
    assert_eq!(
        t.rows,
        vec![
            vec!["지역", "매출"],
            vec!["서울", "1,200"],
            vec!["부산", "800"]
        ]
    );
    app.nodes[0].output = "표 없음".into();
    app.table_from_output(card);
    assert_eq!(app.status, "이 노드의 출력에 표가 없습니다.");
}

/// Tables as drawn, painted in software to PNG files (to look at; run on demand with
/// SYMPHONY_SNAP_DIR set).
#[test]
#[ignore]
fn snapshot_the_table_editing() {
    let dir = std::path::PathBuf::from(std::env::var("SYMPHONY_SNAP_DIR").unwrap());
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let long = "포장 상자는 재활용 종이로 바꾸고 배송은 화요일과 금요일에만 묶어서 보낸다";
    let a = new_table(
        &mut app,
        &mut frame,
        &ctx,
        &[
            &["품목", "수량", "단가", "메모"],
            &["사과", "1,200", "4,000원", "국산\n부사"],
            &["배", "800", "2,500원", long],
            &["귤", "2", "500원", ""],
        ],
    );
    app.table_total(a, Some(TableTotal::Sum));
    app.fit_table_rows(&ctx, a, None, false, false);
    let b = app.add_table_note(Some(spot(&app, 160.0, 420.0)), 4, 4);
    {
        let t = table_mut(&mut app, b);
        for (r, row) in [
            ["분기", "지역", "매출", "비고"],
            ["1분기", "서울", "1,500", "신규"],
            ["", "부산", "900", ""],
            ["2분기", "서울", "1,800", "목표 초과"],
        ]
        .iter()
        .enumerate()
        {
            for (c, cell) in row.iter().enumerate() {
                t.rows[r][c] = cell.to_string();
            }
        }
    }
    app.table_merge(b, [1, 0, 2, 0]);
    app.table_fill(b, [3, 2, 3, 3], Some([214, 242, 222]));
    app.table_align(b, [0, 0], CellAlign::Center);
    app.note_cell = None;
    let c = app.add_table_note(Some(spot(&app, 560.0, 420.0)), 2, 4);
    {
        let t = table_mut(&mut app, c);
        for (r, row) in [["과일", "수"], ["사과", "3"], ["배", "5"], ["사과", "7"]]
            .iter()
            .enumerate()
        {
            for (col, cell) in row.iter().enumerate() {
                t.rows[r][col] = cell.to_string();
            }
        }
    }
    app.table_filter(c, 0, "사과".into());
    app.note_cell = None;
    grow_rows(&mut app, c, 4.0);
    if let Some(n) = app.notes.iter_mut().find(|n| n.id == c) {
        n.size[0] = 190.0;
    }
    settle(&mut app, &mut frame, &ctx);
    app.table_sel = Some(TableSel {
        id: b,
        a: [1, 1],
        b: [2, 2],
    });
    settle(&mut app, &mut frame, &ctx);
    crate::fonts::install(&ctx);
    let img = snap_shot(&ctx, screen_rect(), 1.25, 12, |ctx| {
        app.update(ctx, &mut frame)
    });
    img.save(dir.join("tables.png")).unwrap();
}

// ── 12-25: picking a range and the right button ──

const LETTERS: &[&[&str]] = &[
    &["a", "b", "c"],
    &["d", "e", "f"],
    &["g", "h", "i"],
    &["j", "k", "l"],
];

/// A drag with `button` from `from` to `to`.
fn drag_with(
    app: &mut App,
    frame: &mut eframe::Frame,
    ctx: &egui::Context,
    button: egui::PointerButton,
    [from, to]: [egui::Pos2; 2],
) {
    let press = |pos, pressed| egui::Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    run_frame(app, frame, ctx, vec![egui::Event::PointerMoved(from)]);
    run_frame(app, frame, ctx, vec![egui::Event::PointerMoved(from)]);
    run_frame(app, frame, ctx, vec![press(from, true)]);
    for i in 1..=6 {
        let p = from + (to - from) * (i as f32 / 6.0);
        run_frame(app, frame, ctx, vec![egui::Event::PointerMoved(p)]);
    }
    run_frame(app, frame, ctx, vec![press(to, false)]);
    settle(app, frame, ctx);
}

fn picked(app: &App, id: usize) -> Option<[usize; 4]> {
    let s = app.table_sel.filter(|s| s.id == id)?;
    Some(table(app, id).span(s.a, s.b))
}

fn has(app: &mut App, frame: &mut eframe::Frame, ctx: &egui::Context, name: &str) -> bool {
    any_widget(app, frame, ctx, |n| n.label() == Some(name)).is_some()
}

/// The right button dragged over cells picks them and opens the menu there: each row joined,
/// then the same cells centred, with no new pick.
#[test]
fn a_right_drag_picks_cells_and_opens_their_menu() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(&mut app, &mut frame, &ctx, LETTERS);
    let pos = note(&app, id).pos;
    let ends = [cell_px(&app, id, 1, 1), cell_px(&app, id, 2, 2)];
    let right = egui::PointerButton::Secondary;
    drag_with(&mut app, &mut frame, &ctx, right, ends);
    assert_eq!(note(&app, id).pos, pos, "the table moved");
    assert_eq!(picked(&app, id), Some([1, 1, 2, 2]));
    click_named(&mut app, &mut frame, &ctx, "줄마다 합치기");
    let ranges: Vec<_> = table(&app, id).merges.iter().map(|m| m.range()).collect();
    assert_eq!(ranges, [[1, 1, 1, 2], [2, 1, 2, 2]]);
    assert_eq!(table(&app, id).rows[1][1], "e f");
    assert_eq!(table(&app, id).rows[2][1], "h i");
    assert_eq!(picked(&app, id), Some([1, 1, 2, 2]), "still picked");
    let at = cell_px(&app, id, 1, 1);
    right_click(&mut app, &mut frame, &ctx, at);
    click_named(&mut app, &mut frame, &ctx, "칸 맞춤: 가운데");
    let t = table(&app, id);
    assert_eq!(t.side_of(1, 1), CellAlign::Center);
    assert_eq!(t.side_of(2, 1), CellAlign::Center);
    assert_eq!(t.side_of(3, 1), CellAlign::Auto, "a row not picked");
    assert_eq!(t.side_of(1, 0), CellAlign::Auto, "a column not picked");
    // Split again: both rows at once.
    right_click(&mut app, &mut frame, &ctx, at);
    click_named(&mut app, &mut frame, &ctx, "칸 나누기");
    assert!(table(&app, id).merges.is_empty());
    for _ in 0..3 {
        app.undo();
    }
    let t = table(&app, id);
    assert!(t.merges.is_empty() && t.sides.is_empty());
    assert_eq!(t.rows[1][2], "f");
}

/// While a cell is typed in: the right button opens the table's menu on that cell, and a
/// drag from its words, or from another cell, picks cells and does not move the table.
#[test]
fn a_range_is_picked_while_typing() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(&mut app, &mut frame, &ctx, LETTERS);
    let pos = note(&app, id).pos;
    let first = cell_px(&app, id, 1, 0);
    click(&mut app, &mut frame, &ctx, first);
    assert_eq!(app.note_cell, Some((id, 1, 0)));
    right_click(&mut app, &mut frame, &ctx, first);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    click_named(&mut app, &mut frame, &ctx, "칸 맞춤: 오른쪽");
    assert_eq!(table(&app, id).side_of(1, 0), CellAlign::Right);
    assert_eq!(table(&app, id).sides.len(), 1);
    for (from, to, button) in [
        ([1, 0], [2, 2], egui::PointerButton::Primary),
        ([3, 1], [2, 2], egui::PointerButton::Primary),
        ([1, 0], [3, 1], egui::PointerButton::Secondary),
    ] {
        app.table_sel = None;
        egui::Popup::close_all(&ctx);
        app.note_cell = None;
        settle(&mut app, &mut frame, &ctx);
        click(&mut app, &mut frame, &ctx, first);
        assert_eq!(app.note_cell, Some((id, 1, 0)), "setup");
        let ends = [from, to].map(|[r, c]| cell_px(&app, id, r, c));
        drag_with(&mut app, &mut frame, &ctx, button, ends);
        let want = table(&app, id).span(from, to);
        assert_eq!(picked(&app, id), Some(want), "{button:?} {from:?}");
        assert_eq!(app.note_cell, None);
        assert_eq!(note(&app, id).pos, pos, "the table moved");
        let menu = has(&mut app, &mut frame, &ctx, "칸 합치기");
        assert_eq!(menu, button == egui::PointerButton::Secondary, "{from:?}");
    }
    click_named(&mut app, &mut frame, &ctx, "칸 합치기");
    assert_eq!(table(&app, id).merges[0].range(), [1, 0, 3, 1]);
}

/// With nothing picked the menu joins the whole row, and picks the row, column or table.
#[test]
fn the_menu_joins_and_picks_a_whole_row() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(&mut app, &mut frame, &ctx, LETTERS);
    let at = cell_px(&app, id, 2, 1);
    for (item, want) in [
        ("이 행 고르기", [2, 0, 2, 2]),
        ("이 열 고르기", [0, 1, 3, 1]),
        ("표 전체 고르기", [0, 0, 3, 2]),
    ] {
        app.table_sel = None;
        right_click(&mut app, &mut frame, &ctx, at);
        submenu_click(&mut app, &mut frame, &ctx, "범위 고르기", item);
        assert_eq!(picked(&app, id), Some(want), "{item}");
    }
    app.table_sel = None;
    right_click(&mut app, &mut frame, &ctx, at);
    click_named(&mut app, &mut frame, &ctx, "이 행 전체 합치기");
    assert_eq!(table(&app, id).merges[0].range(), [2, 0, 2, 2]);
    assert_eq!(table(&app, id).rows[2][0], "g h i");
}

/// A cell's own alignment is drawn, goes with its row and column, and is saved;
/// a whole column's is the column's.
#[test]
fn a_cells_alignment_is_drawn_moved_and_saved() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(&mut app, &mut frame, &ctx, LETTERS);
    let x_of = |app: &mut App, frame: &mut eframe::Frame, word: &str| {
        let texts = painted_texts(app, frame, &ctx);
        let (p, g) = texts.iter().find(|(_, g)| g.text() == word).unwrap();
        p.x + g.rect.center().x
    };
    app.table_side(id, [1, 1, 1, 1], CellAlign::Right);
    app.table_side(id, [2, 1, 2, 1], CellAlign::Center);
    settle(&mut app, &mut frame, &ctx);
    let cell = cell_rect(&app, id, 1, 1);
    let (e, h, k) = (
        x_of(&mut app, &mut frame, "e"),
        x_of(&mut app, &mut frame, "h"),
        x_of(&mut app, &mut frame, "k"),
    );
    assert!(e > cell.max.x - 14.0, "{e} in {cell:?}");
    assert!((h - cell.center().x).abs() < 2.0, "{h} in {cell:?}");
    assert!(k < cell.min.x + 14.0, "{k} in {cell:?}");
    let t = table_mut(&mut app, id);
    t.insert_row(0);
    t.insert_col(0);
    assert_eq!(t.side_of(2, 2), CellAlign::Right);
    t.remove_row(0);
    t.remove_col(0);
    assert!(t.move_row(1, true));
    assert_eq!(
        [t.side_of(1, 1), t.side_of(2, 1)],
        [CellAlign::Center, CellAlign::Right]
    );
    assert!(t.move_col(1, false));
    assert_eq!(t.side_of(2, 0), CellAlign::Right);
    assert!(t.sort(0, true));
    assert_eq!(t.rows[1][0], "k");
    assert_eq!(
        [t.side_of(2, 0), t.side_of(3, 0)],
        [CellAlign::Center, CellAlign::Right],
        "sorted with their rows"
    );
    let kept = t.clone();
    let text = app.snapshot().to_json().unwrap();
    let back = crate::store::StoredDoc::from_json(&text).unwrap();
    assert_eq!(back.notes[0].table.as_deref(), Some(&kept));
    app.table_side(id, [0, 0, 3, 0], CellAlign::Left);
    let t = table(&app, id);
    assert_eq!(t.col_align(0), CellAlign::Left);
    assert!(t.sides.is_empty(), "{:?}", t.sides);
}

/// The menu over cells picked, and cells set to their sides, painted to PNG files (run on
/// demand with SYMPHONY_SNAP_DIR set).
#[test]
#[ignore]
fn snapshot_the_cell_menu_and_small_cards() {
    let dir = std::path::PathBuf::from(std::env::var("SYMPHONY_SNAP_DIR").unwrap());
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(&mut app, &mut frame, &ctx, LETTERS);
    app.table_side(id, [1, 0, 1, 0], CellAlign::Right);
    app.table_merge_rows(id, [1, 1, 2, 2]);
    app.table_side(id, [1, 1, 2, 2], CellAlign::Center);
    settle(&mut app, &mut frame, &ctx);
    let ends = [cell_px(&app, id, 1, 1), cell_px(&app, id, 3, 2)];
    let right = egui::PointerButton::Secondary;
    drag_with(&mut app, &mut frame, &ctx, right, ends);
    let mut shot = |app: &mut App, name: &str| {
        // The whole font texture again for each picture.
        ctx.set_fonts(egui::FontDefinitions::default());
        run_frame(app, &mut frame, &ctx, vec![]);
        crate::fonts::install(&ctx);
        let img = snap_shot(&ctx, screen_rect(), 1.25, 8, |ctx| {
            app.update(ctx, &mut frame)
        });
        img.save(dir.join(name)).unwrap();
    };
    shot(&mut app, "menu.png");
    egui::Popup::close_all(&ctx);
    app.table_sel = None;
    // The bar over the table: about the cell typed in, whose lines are on their side.
    table_mut(&mut app, id).rows[3][0] = "가\n나나나나".into();
    grow_rows(&mut app, id, 12.0);
    app.table_total(id, Some(TableTotal::Sum));
    app.table_side(id, [3, 0, 3, 0], CellAlign::Center);
    app.pick_cell(&ctx, id, [3, 0]);
    shot(&mut app, "bar.png");
    app.note_cell = None;
    app.notes.clear();
    for i in 0..4 {
        app.add_node(format!("카드 {i}"), "프롬프트".into(), true);
        app.nodes[i].pos = [
            300.0 + (i % 2) as f32 * 350.0,
            60.0 + (i / 2) as f32 * 330.0,
        ];
    }
    app.nodes[0].title_only = true;
    app.nodes[0].fold_scale = 3.0;
    app.nodes[1].height_scale = 0.03;
    app.nodes[2].title_only = true;
    app.nodes[2].fold_scale = 0.6;
    app.nodes[3].prompt_only = true;
    app.nodes[3].height_scale = 0.02;
    shot(&mut app, "cards.png");
    app.zoom = 0.02;
    app.canvas = [500.0, 300.0];
    app.selected = [1].into();
    shot(&mut app, "speck.png");
}

/// In the least window the table's menu is higher than the screen: it scrolls to its end.
#[test]
fn the_menu_scrolls_in_a_low_window() {
    SCREEN_H.with(|h| h.set(crate::rightpage::MIN_WINDOW.y));
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(&mut app, &mut frame, &ctx, LETTERS);
    let at = cell_px(&app, id, 1, 1);
    right_click(&mut app, &mut frame, &ctx, at);
    let last = |app: &mut App, frame: &mut eframe::Frame| {
        any_widget(app, frame, &ctx, |n| n.label() == Some("표 삭제"))
    };
    let top = any_widget(&mut app, &mut frame, &ctx, |n| {
        n.label() == Some("칸 합치기")
    })
    .or_else(|| {
        any_widget(&mut app, &mut frame, &ctx, |n| {
            n.label() == Some("이 행 전체 합치기")
        })
    })
    .unwrap();
    assert!(screen_rect().contains(top), "{top:?}");
    let zoom = app.zoom;
    let over = egui::Event::PointerMoved(top);
    run_frame(&mut app, &mut frame, &ctx, vec![over]);
    for _ in 0..6 {
        let wheel = egui::Event::MouseWheel {
            source: egui::MouseWheelSource::Unknown,
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
        };
        run_frame(&mut app, &mut frame, &ctx, vec![wheel]);
        settle(&mut app, &mut frame, &ctx);
    }
    assert_eq!(app.zoom, zoom, "the canvas zoomed under the menu");
    let r = last(&mut app, &mut frame).expect("the last row");
    assert!(screen_rect().contains(r), "{r:?}");
    click(&mut app, &mut frame, &ctx, r);
    assert!(app.notes.is_empty(), "the table is taken out");
}

/// Where a word painted this frame begins and ends.
fn word_span(
    app: &mut App,
    frame: &mut eframe::Frame,
    ctx: &egui::Context,
    word: &str,
) -> [f32; 2] {
    let texts = painted_texts(app, frame, ctx);
    let (p, g) = texts
        .iter()
        .find(|(_, g)| g.text() == word)
        .unwrap_or_else(|| panic!("{word} is not painted"));
    [p.x + g.rect.min.x, p.x + g.rect.max.x]
}

/// The word is on `side` of the cell, up to the cell's margin.
#[track_caller]
fn on_side([from, to]: [f32; 2], cell: egui::Rect, side: CellAlign) {
    let edge = crate::node::TABLE_CELL_INSET + 2.0;
    let ok = match side {
        CellAlign::Right => cell.max.x - to < edge,
        CellAlign::Center => ((from + to) / 2.0 - cell.center().x).abs() < 2.0,
        _ => from - cell.min.x < edge,
    };
    assert!(ok, "{side:?}: {from}..{to} in {cell:?}");
}

const SIDES: [(&str, CellAlign); 3] = [
    ("칸 맞춤: 가운데", CellAlign::Center),
    ("칸 맞춤: 오른쪽", CellAlign::Right),
    ("칸 맞춤: 왼쪽", CellAlign::Left),
];

/// The bar over a table being typed in sets the cell's side (it set the note's own, which a
/// table does not use): seen at once, one undo step, and the typing goes on in the cell.
#[test]
fn the_bar_aligns_the_cell_typed_in() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(&mut app, &mut frame, &ctx, LETTERS);
    let at = cell_px(&app, id, 1, 1);
    click(&mut app, &mut frame, &ctx, at);
    let cell = cell_rect(&app, id, 1, 1);
    for (name, side) in SIDES {
        let steps = app.undo.len();
        click_named(&mut app, &mut frame, &ctx, name);
        assert_eq!(table(&app, id).side_of(1, 1), side, "{name}");
        assert_eq!(table(&app, id).side_of(2, 1), CellAlign::Auto, "one cell");
        assert!(note(&app, id).style.is_default(), "not the note's own");
        assert_eq!(app.undo.len(), steps + 1, "one undo step");
        assert!(cell_focused(&ctx, id, 1, 1), "{name}: the keyboard is back");
        assert_eq!(app.note_bar, Some(id));
        let e = word_span(&mut app, &mut frame, &ctx, "e");
        on_side(e, cell, side);
    }
    let steps = app.undo.len();
    type_in(&mut app, &mut frame, &ctx, "x");
    assert_eq!(table(&app, id).rows[1][1], "ex");
    assert_eq!(
        app.undo.len(),
        steps + 1,
        "the words typed are a step of their own"
    );
    app.undo();
    app.undo();
    assert_eq!(table(&app, id).rows[1][1], "e");
    assert_eq!(table(&app, id).side_of(1, 1), CellAlign::Right);
}

/// Cells picked by a drag: the bar's buttons are about all of them, and they stay picked.
#[test]
fn the_bar_aligns_the_cells_picked() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(&mut app, &mut frame, &ctx, LETTERS);
    let ends = [cell_px(&app, id, 1, 0), cell_px(&app, id, 2, 1)];
    click(&mut app, &mut frame, &ctx, ends[0]);
    drag_with(
        &mut app,
        &mut frame,
        &ctx,
        egui::PointerButton::Primary,
        ends,
    );
    assert_eq!(picked(&app, id), Some([1, 0, 2, 1]), "setup");
    for (name, side) in SIDES {
        click_named(&mut app, &mut frame, &ctx, name);
        let t = table(&app, id);
        for r in 0..4 {
            for c in 0..3 {
                let want = if (1..=2).contains(&r) && c < 2 {
                    side
                } else {
                    CellAlign::Auto
                };
                assert_eq!(t.side_of(r, c), want, "{name} {r},{c}");
            }
        }
        assert_eq!(picked(&app, id), Some([1, 0, 2, 1]), "still picked");
        for (word, r, c) in [("d", 1, 0), ("e", 1, 1), ("g", 2, 0), ("h", 2, 1)] {
            let cell = cell_rect(&app, id, r, c);
            let span = word_span(&mut app, &mut frame, &ctx, word);
            on_side(span, cell, side);
        }
    }
}

/// The font size on the bar goes back to the cell too, and a press on the canvas ends it.
#[test]
fn the_bar_gives_the_keyboard_back_to_the_cell() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(&mut app, &mut frame, &ctx, LETTERS);
    let at = cell_px(&app, id, 1, 1);
    click(&mut app, &mut frame, &ctx, at);
    // A press on the bar that uses nothing: the cell waits, a press elsewhere lets it go.
    let bar = ctx
        .memory(|m| m.area_rect(egui::Id::unique("note-bar")))
        .expect("the bar");
    click(&mut app, &mut frame, &ctx, bar.min + egui::vec2(2.0, 2.0));
    assert_eq!(app.note_cell, Some((id, 1, 1)));
    let away = egui::pos2(body_on_screen(&app, id).max.x + 60.0, at.y + 160.0);
    click(&mut app, &mut frame, &ctx, away);
    assert_eq!((app.note_cell, app.note_bar), (None, None));
    // Esc does too.
    click(&mut app, &mut frame, &ctx, at);
    click(&mut app, &mut frame, &ctx, bar.min + egui::vec2(2.0, 2.0));
    let none = egui::Modifiers::NONE;
    tap(&mut app, &mut frame, &ctx, egui::Key::Escape, none);
    assert_eq!((app.note_cell, app.note_bar), (None, None));
}

/// The menu on the table's header is about the cells picked, or the cell typed in, not the
/// table's last cell.
#[test]
fn the_header_menu_aligns_the_cells_worked_in() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let id = new_table(&mut app, &mut frame, &ctx, LETTERS);
    let ends = [cell_px(&app, id, 1, 0), cell_px(&app, id, 2, 1)];
    let body = body_on_screen(&app, id);
    let head = egui::pos2(body.center().x, body.min.y - NOTE_HEAD * 0.6);
    click(&mut app, &mut frame, &ctx, ends[1]);
    right_click(&mut app, &mut frame, &ctx, head);
    click_named(&mut app, &mut frame, &ctx, "칸 맞춤: 가운데");
    let t = table(&app, id);
    assert_eq!(t.side_of(2, 1), CellAlign::Center, "the cell typed in");
    assert_eq!(t.side_of(3, 2), CellAlign::Auto, "not the last one");
    app.note_cell = None;
    settle(&mut app, &mut frame, &ctx);
    let right = egui::PointerButton::Secondary;
    drag_with(&mut app, &mut frame, &ctx, right, ends);
    egui::Popup::close_all(&ctx);
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(picked(&app, id), Some([1, 0, 2, 1]), "setup");
    right_click(&mut app, &mut frame, &ctx, head);
    click_named(&mut app, &mut frame, &ctx, "칸 맞춤: 오른쪽");
    let t = table(&app, id);
    for (r, c) in [(1, 0), (1, 1), (2, 0), (2, 1)] {
        assert_eq!(t.side_of(r, c), CellAlign::Right, "{r},{c}");
    }
    assert_eq!(t.side_of(3, 2), CellAlign::Auto, "not the last one");
}

/// Every line of a cell of several lines is on its side while it is typed in, as it is drawn
/// after; the total under a column goes with the column's side.
#[test]
fn lines_typed_in_and_totals_are_on_their_side() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let cells: &[&[&str]] = &[&["이름", "값"], &["가\n나나나나나", "7"], &["다", "8"]];
    let id = new_table(&mut app, &mut frame, &ctx, cells);
    grow_rows(&mut app, id, 60.0);
    app.table_total(id, Some(TableTotal::Sum));
    for wrap in [false, true] {
        table_mut(&mut app, id).wrap = wrap;
        for side in [CellAlign::Center, CellAlign::Right] {
            app.table_side(id, [0, 0, 2, 1], side);
            app.note_cell = None;
            settle(&mut app, &mut frame, &ctx);
            let sum = word_span(&mut app, &mut frame, &ctx, "15");
            on_side(sum, cell_rect(&app, id, 2, 1), side);
            let at = cell_px(&app, id, 1, 0);
            click(&mut app, &mut frame, &ctx, at);
            assert!(cell_focused(&ctx, id, 1, 0), "setup");
            let cell = cell_rect(&app, id, 1, 0);
            let texts = painted_texts(&mut app, &mut frame, &ctx);
            let (p, g) = (texts.iter())
                .find(|(_, g)| g.text().starts_with("가\n"))
                .expect("the cell typed in");
            assert_eq!(g.rows.len(), 2);
            for row in &g.rows {
                let r = row.rect().translate(p.to_vec2());
                on_side([r.min.x, r.max.x], cell, side);
            }
        }
    }
}
