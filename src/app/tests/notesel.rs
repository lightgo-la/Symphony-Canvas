//! 12-25: a table, memo, text or picture picked as a whole is taken out by Delete pressed
//! twice, as a card is.
use super::canvas_tables::{table, tap};
use super::*;
use egui::{Key, Modifiers};

struct Board {
    app: App,
    frame: eframe::Frame,
    ctx: egui::Context,
}

impl Board {
    fn new() -> Self {
        let ctx = egui::Context::default();
        let (mut app, frame) = headless_app(&ctx);
        app.add_node("질문".into(), "정리해줘".into(), true);
        app.canvas = [290.0, 0.0];
        app.nodes[0].pos = [460.0, 60.0];
        app.selected.clear();
        let mut b = Self { app, frame, ctx };
        b.idle();
        b
    }

    fn idle(&mut self) {
        settle(&mut self.app, &mut self.frame, &self.ctx);
    }

    fn table(&mut self) -> usize {
        let rows = [["품목", "수량"], ["사과", "3"]];
        let rows = rows.map(|r| r.map(String::from).to_vec()).to_vec();
        let id = self
            .app
            .add_table_from_rows(rows, Some([20.0, 160.0]), "표")
            .unwrap();
        self.app.note_cell = None;
        self.app.note_cell_focus = false;
        self.idle();
        id
    }

    fn words(&mut self, text_box: bool) -> usize {
        let at = Some([20.0, 160.0]);
        let id = if text_box {
            self.app.add_text_box(at)
        } else {
            self.app.add_note(at)
        };
        self.app.notes.last_mut().unwrap().text = "남길 글".into();
        self.app.note_focus = None;
        self.idle();
        id
    }

    fn picture(&mut self, tag: &str) -> usize {
        let dir = crate::attach::tests::TestDir::new(tag);
        let file = dir.0.join("사진.png");
        image::RgbImage::from_pixel(40, 30, image::Rgb([200, 30, 30]))
            .save(&file)
            .unwrap();
        let id = self.app.add_image_note(&file, Some([20.0, 160.0])).unwrap();
        self.idle();
        id
    }

    fn rect(&self, id: usize) -> egui::Rect {
        let n = self.app.notes.iter().find(|n| n.id == id).unwrap();
        self.app.note_on_screen(n).1
    }

    /// On the header strip, away from its "Aa".
    fn head(&self, id: usize) -> egui::Pos2 {
        self.rect(id).min + egui::vec2(20.0, 6.0)
    }

    fn click(&mut self, at: egui::Pos2) {
        left_click(&mut self.app, &mut self.frame, &self.ctx, at);
        self.idle();
    }

    fn key(&mut self, key: Key) {
        tap(
            &mut self.app,
            &mut self.frame,
            &self.ctx,
            key,
            Modifiers::NONE,
        );
    }

    fn there(&self, id: usize) -> bool {
        self.app.notes.iter().any(|n| n.id == id)
    }

    /// Picked at `at`: one Delete only asks, the second takes it out, one undo brings it back.
    fn deleted_by_two(&mut self, id: usize, at: egui::Pos2, said: &str) {
        self.app.selected.insert(1);
        self.click(at);
        assert_eq!(self.app.note_sel, Some(id));
        assert!(self.app.selected.is_empty(), "a card is picked too");
        let before = self.app.notes.clone();
        self.key(Key::Delete);
        assert!(self.there(id), "gone at the first press");
        assert_eq!(self.app.status, "한 번 더 누르면 삭제됩니다.");
        self.key(Key::Delete);
        assert!(!self.there(id), "still there: {}", self.app.status);
        assert_eq!(self.app.status, said);
        assert_eq!(self.app.note_sel, None);
        assert_eq!(self.app.nodes.len(), 1, "a card went");
        self.app.undo();
        assert_eq!(self.app.notes, before);
    }
}

#[test]
fn a_table_goes_by_two_deletes() {
    let mut b = Board::new();
    let id = b.table();
    b.deleted_by_two(id, b.head(id), "표를 삭제했습니다.");
}

#[test]
fn a_memo_goes_by_two_deletes() {
    let mut b = Board::new();
    let id = b.words(false);
    b.deleted_by_two(id, b.head(id), "메모지를 삭제했습니다.");
}

#[test]
fn a_text_box_goes_by_two_deletes() {
    let mut b = Board::new();
    let id = b.words(true);
    b.deleted_by_two(id, b.head(id), "텍스트를 삭제했습니다.");
}

#[test]
fn a_picture_goes_by_two_deletes() {
    let mut b = Board::new();
    let id = b.picture("noteselpic");
    b.deleted_by_two(id, b.rect(id).center(), "이미지를 삭제했습니다.");
}

/// A key held down is one press.
#[test]
fn a_held_delete_only_asks() {
    let mut b = Board::new();
    let id = b.words(false);
    b.click(b.head(id));
    for repeat in [false, true, true, true] {
        let e = egui::Event::Key {
            key: Key::Delete,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers: Modifiers::NONE,
        };
        run_frame(&mut b.app, &mut b.frame, &b.ctx, vec![e]);
    }
    assert!(b.there(id));
}

#[test]
fn a_late_second_delete_asks_again() {
    let mut b = Board::new();
    let id = b.words(false);
    b.click(b.head(id));
    b.key(Key::Delete);
    let old = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_secs(5))
        .unwrap();
    b.app.confirm_note_delete = Some((id, old));
    b.key(Key::Delete);
    assert!(b.there(id));
    b.key(Key::Delete);
    assert!(!b.there(id));
}

/// Typing in the memo, Delete is for its words; Esc steps out to the memo itself.
#[test]
fn delete_while_typing_in_a_memo_spares_it() {
    let mut b = Board::new();
    let id = b.words(false);
    b.click(b.head(id));
    b.click(b.rect(id).center());
    assert_eq!(b.app.note_sel, None);
    b.key(Key::Delete);
    b.key(Key::Delete);
    assert!(b.there(id));
    b.key(Key::Escape);
    assert_eq!(b.app.note_sel, Some(id));
    b.key(Key::Delete);
    b.key(Key::Delete);
    assert!(!b.there(id));
}

/// Picked cells are emptied and the table stays, however often; Esc goes from the cells to
/// the table, and once more lets it go.
#[test]
fn delete_on_picked_cells_empties_them_and_esc_picks_the_table() {
    let mut b = Board::new();
    let id = b.table();
    b.app.table_sel = Some(crate::state::TableSel {
        id,
        a: [1, 0],
        b: [1, 1],
    });
    b.idle();
    b.key(Key::Delete);
    b.key(Key::Delete);
    assert_eq!(table(&b.app, id).rows[1], ["", ""]);
    b.key(Key::Escape);
    assert_eq!((b.app.note_sel, b.app.table_sel), (Some(id), None));
    b.key(Key::Escape);
    assert_eq!(b.app.note_sel, None);
    b.key(Key::Delete);
    b.key(Key::Delete);
    assert!(b.there(id));
}

/// A card picked after the note, or a click on the empty canvas: Delete is not the note's.
#[test]
fn picking_something_else_lets_the_note_go() {
    let mut b = Board::new();
    let id = b.words(false);
    b.click(b.head(id));
    b.key(Key::Delete);
    b.app.selected.insert(1);
    b.idle();
    assert_eq!(b.app.note_sel, None);
    b.key(Key::Delete);
    assert!(b.there(id) && b.app.nodes.len() == 1);
    b.app.selected.clear();
    b.click(b.head(id));
    b.key(Key::Delete);
    b.click(b.rect(id).left_bottom() + egui::vec2(30.0, 60.0));
    assert_eq!(b.app.note_sel, None);
    b.key(Key::Delete);
    assert!(b.there(id));
}

/// Dragged, a note is picked; out of sight it is let go.
#[test]
fn a_dragged_note_is_picked_until_it_leaves_the_view() {
    let mut b = Board::new();
    let id = b.table();
    let from = b.head(id);
    super::canvas_tables::drag(
        &mut b.app,
        &mut b.frame,
        &b.ctx,
        from,
        from + egui::vec2(30.0, 40.0),
    );
    assert_eq!(b.app.note_sel, Some(id));
    b.app.canvas = [-9000.0, 0.0];
    b.idle();
    assert_eq!(b.app.note_sel, None);
}
