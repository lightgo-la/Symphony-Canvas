//! 12-26: a text box, a memo and a card's memo put their lines on the left, in the middle or
//! on the right.
use super::canvas_tables::{click_named, right_click, table, tap, type_in};
use super::*;
use crate::memofont::MemoTarget;
use crate::node::TextAlign::{self, Center, Left, Right};
use egui::{Key, Modifiers, Pos2};

const WORDS: &str = "짧은 줄\n조금 더 긴 줄\n끝";

struct Desk {
    app: App,
    frame: eframe::Frame,
    ctx: egui::Context,
}

/// A text as it was painted: where, and each row's left and right edge on screen.
struct Painted {
    at: Pos2,
    galley: std::sync::Arc<egui::Galley>,
}

impl Painted {
    /// A row's words, without the spaces after them.
    fn rows(&self) -> Vec<[f32; 2]> {
        self.galley
            .rows
            .iter()
            .filter_map(|r| {
                let words = |g: &&egui::epaint::text::Glyph| !g.chr.is_whitespace();
                let first = r.glyphs.iter().find(words)?;
                let last = r.glyphs.iter().rfind(words)?;
                let x = self.at.x + r.pos.x;
                Some([x + first.pos.x, x + last.max_x()])
            })
            .collect()
    }

    /// The middle of the gap before letter `n` of the first row.
    fn before(&self, n: usize) -> Pos2 {
        let r = &self.galley.rows[0];
        let y = self.at.y + r.pos.y + r.height() / 2.0;
        egui::pos2(self.at.x + r.pos.x + r.glyphs[n].pos.x, y)
    }
}

impl Desk {
    fn new() -> Self {
        let ctx = egui::Context::default();
        let (mut app, mut frame) = headless_app(&ctx);
        run_frame(&mut app, &mut frame, &ctx, vec![]);
        Self { app, frame, ctx }
    }

    /// A text box or a memo with `text` in it, not typed in.
    fn note(&mut self, text_box: bool, text: &str, align: TextAlign) -> usize {
        let at = Some([300.0, 200.0]);
        let id = if text_box {
            self.app.add_text_box(at)
        } else {
            self.app.add_note(at)
        };
        let n = self.app.notes.last_mut().unwrap();
        n.text = text.into();
        n.size = [260.0, 160.0];
        n.style.align = align;
        self.app.note_focus = None;
        self.idle();
        id
    }

    fn idle(&mut self) {
        settle(&mut self.app, &mut self.frame, &self.ctx);
    }

    fn painted(&mut self, text: &str) -> Vec<Painted> {
        let input = frame_input(screen_rect(), vec![]);
        let out = crate::theme::test_pass(&self.ctx, input, |ctx| {
            App::update(&mut self.app, ctx, &mut self.frame);
        });
        out.shapes
            .into_iter()
            .filter_map(|c| match c.shape {
                egui::Shape::Text(s) if s.galley.text() == text => Some(Painted {
                    at: s.pos,
                    galley: s.galley,
                }),
                _ => None,
            })
            .collect()
    }

    /// A note's `text` as it was painted: whole, or (shown as Markdown) a line at a time.
    fn painted_lines(&mut self, text: &str) -> Vec<Painted> {
        let whole = self.painted(text);
        if !whole.is_empty() {
            return whole;
        }
        text.lines().flat_map(|line| self.painted(line)).collect()
    }

    /// The memo paper drawn on a card: the smallest filled box around `at`.
    fn paper(&mut self, at: Pos2) -> egui::Rect {
        let input = frame_input(screen_rect(), vec![]);
        let out = crate::theme::test_pass(&self.ctx, input, |ctx| {
            App::update(&mut self.app, ctx, &mut self.frame);
        });
        out.shapes
            .into_iter()
            .filter_map(|c| match c.shape {
                egui::Shape::Rect(r) if r.fill.a() > 0 && r.rect.contains(at) => Some(r.rect),
                _ => None,
            })
            .min_by(|a, b| a.area().total_cmp(&b.area()))
            .expect("the paper")
    }

    fn click(&mut self, at: Pos2) {
        left_click(&mut self.app, &mut self.frame, &self.ctx, at);
    }

    fn type_in(&mut self, text: &str) {
        type_in(&mut self.app, &mut self.frame, &self.ctx, text);
    }

    fn named(&mut self, name: &str) {
        click_named(&mut self.app, &mut self.frame, &self.ctx, name);
    }

    fn head(&self, id: usize) -> Pos2 {
        let n = self.app.notes.iter().find(|n| n.id == id).unwrap();
        self.app.note_on_screen(n).1.min + egui::vec2(20.0, 6.0)
    }

    fn typing_in(&self, id: usize) -> bool {
        let field = egui::Id::unique(("note-text", id));
        self.ctx.memory(|m| m.has_focus(field))
    }
}

/// Every row on `align`'s side of a box from `left` to `right`.
#[track_caller]
fn sits(rows: &[[f32; 2]], align: TextAlign, left: f32, right: f32) {
    assert!(!rows.is_empty());
    for r in rows {
        let off = match align {
            Left => r[0] - left,
            Center => (r[0] + r[1]) / 2.0 - (left + right) / 2.0,
            Right => r[1] - right,
        };
        assert!(
            off.abs() <= 1.5,
            "{align:?} is {off} off: {rows:?} in {left}..{right}"
        );
    }
}

/// The words of a memo and of a text box go to the side picked, line by line, and the second
/// drawing that makes them bold stays on the first.
#[test]
fn lines_sit_on_their_side() {
    for text_box in [false, true] {
        for align in [Left, Center, Right] {
            for bold in [false, true] {
                let mut d = Desk::new();
                d.note(text_box, WORDS, align);
                d.app.notes[0].style.bold = bold;
                d.idle();
                let drawn = d.painted_lines(WORDS);
                let texts = if text_box { 3 } else { 1 };
                let each = if bold { 2 } else { 1 };
                assert_eq!(drawn.len(), texts * each);
                for one in drawn.chunks(each) {
                    // The body's margin of 6 and the box's own 4.
                    sits(&one[0].rows(), align, 310.0, 550.0);
                    if bold {
                        let nudge = one[1].at - one[0].at;
                        assert_eq!(nudge.y, 0.0);
                        assert!((0.4..2.0).contains(&nudge.x), "{align:?}: {nudge:?}");
                    }
                }
            }
        }
    }
}

/// A click between two letters puts the cursor there, wherever the line sits.
#[test]
fn a_click_lands_between_the_letters_under_it() {
    for align in [Left, Center, Right] {
        let mut d = Desk::new();
        d.note(true, "가나다라", align);
        let at = d.painted("가나다라")[0].before(2);
        d.click(at);
        d.type_in("X");
        assert_eq!(d.app.notes[0].text, "가나X다라", "{align:?}");
        tap(&mut d.app, &mut d.frame, &d.ctx, Key::End, Modifiers::NONE);
        d.type_in("Y");
        assert_eq!(d.app.notes[0].text, "가나X다라Y", "{align:?}");
    }
}

/// On the right a space just typed parts the cursor from the word, the cursor in the box;
/// once the box is left, the wrapped lines, each ending in a space, all reach the edge.
#[test]
fn spaces_at_the_end_keep_the_cursor_in_and_the_edge_even() {
    let mut d = Desk::new();
    let id = d.note(true, "", Right);
    d.app.note_focus = Some(id);
    d.idle();
    d.type_in("가 ");
    let p = &d.painted("가 ")[0];
    let cursor = p.at.x + p.galley.pos_from_cursor(p.galley.end()).max.x;
    assert!((cursor - 550.0).abs() <= 1.5, "the cursor is at {cursor}");
    let word = p.rows()[0][1];
    assert!(cursor - word > 2.0, "the word ends at {word}");

    let long = "가나다 라마바 사아자 차카타 파하가 나다라 마바사 아자차 ".repeat(3);
    let long = long.trim_end();
    d.app.notes[0].text = long.into();
    d.click(egui::pos2(900.0, 600.0));
    d.idle();
    assert!(!d.typing_in(id));
    let rows = d.painted(long)[0].rows();
    assert!(rows.len() > 2, "{rows:?}");
    sits(&rows, Right, 310.0, 550.0);
}

/// The bar over the note typed in: a click is one undo step, and typing goes on.
#[test]
fn the_bar_sets_the_side_without_leaving_the_text() {
    let mut d = Desk::new();
    let id = note_in_edit(&mut d.app, &mut d.frame, &d.ctx);
    for (name, align) in [
        ("정렬: 가운데", Center),
        ("정렬: 오른쪽", Right),
        ("정렬: 왼쪽", Left),
    ] {
        let steps = d.app.undo.len();
        d.named(name);
        assert_eq!(d.app.notes[0].style.align, align);
        assert_eq!(d.app.undo.len(), steps + 1, "one undo step");
        assert!(d.typing_in(id), "the keyboard is back");
        assert_eq!(d.app.note_bar, Some(id));
    }
    d.type_in("자");
    assert_eq!(d.app.notes[0].text, "글자");
    // On the side it is on already: nothing to take back.
    let steps = d.app.undo.len();
    d.named("정렬: 왼쪽");
    assert_eq!(d.app.undo.len(), steps);
}

/// The right-click menu of a text box and of a memo, taken back by one undo.
#[test]
fn the_menu_sets_the_side() {
    for text_box in [false, true] {
        let mut d = Desk::new();
        let id = d.note(text_box, WORDS, Left);
        let head = d.head(id);
        d.click(head);
        right_click(&mut d.app, &mut d.frame, &d.ctx, head);
        d.named("정렬: 오른쪽");
        assert_eq!(d.app.notes[0].style.align, Right);
        assert!(!egui::Popup::is_any_open(&d.ctx), "the menu closed");
        let drawn = d.painted_lines(WORDS);
        assert_eq!(drawn.len(), if text_box { 3 } else { 1 });
        for one in &drawn {
            sits(&one.rows(), Right, 310.0, 550.0);
        }
        d.app.undo();
        assert_eq!(d.app.notes[0].style.align, Left);
    }
}

/// The format window has the three for a memo, a text box and a card's memo. A table's cells
/// have sides of their own, set in its menu: there they would do nothing.
#[test]
fn the_format_window_has_them_where_they_work() {
    let mut d = Desk::new();
    #[cfg(target_os = "windows")]
    d.app.memo_fonts.use_catalog_of_malgun();
    let id = d.note(false, WORDS, Left);
    d.app.memo_format = Some(MemoTarget::Note(id));
    d.idle();
    d.named("정렬: 가운데");
    assert_eq!(d.app.notes[0].style.align, Center);
    d.named("기본값으로");
    assert!(d.app.notes[0].style.is_default());

    d.app.add_node("카드".into(), "p".into(), true);
    d.app.nodes[0].memo = "메모".into();
    d.app.memo_format = Some(MemoTarget::Card(d.app.nodes[0].id));
    d.idle();
    d.named("정렬: 오른쪽");
    assert_eq!(d.app.nodes[0].memo_style.align, Right);

    let rows = vec![
        vec!["품목".to_string(), "수량".into()],
        vec!["사과".into(), "3".into()],
    ];
    let t = d
        .app
        .add_table_from_rows(rows, Some([300.0, 420.0]), "표")
        .unwrap();
    assert_eq!(table(&d.app, t).rows.len(), 2);
    d.app.memo_format = Some(MemoTarget::Note(t));
    d.idle();
    let (app, frame, ctx) = (&mut d.app, &mut d.frame, &d.ctx);
    assert!(any_widget(app, frame, ctx, labelled("B")).is_some());
    assert!(any_widget(app, frame, ctx, labelled("정렬: 가운데")).is_none());
}

/// A card's memo: on the card's face and in the box it is edited in, which are one place.
#[test]
fn a_cards_memo_sits_on_its_side() {
    for align in [Left, Center, Right] {
        let mut d = Desk::new();
        card_with_memo(&mut d.app, &mut d.frame, &d.ctx, WORDS);
        let at = d.painted(WORDS)[0].before(0);
        // The paper's own margin all round.
        let paper = d.paper(at).shrink(6.0);
        let (left, right) = (paper.left(), paper.right());
        d.app.nodes[0].memo_style.align = align;
        d.app.nodes[0].memo_style.bold = true;
        d.idle();
        let face = d.painted(WORDS);
        assert_eq!(face.len(), 2);
        sits(&face[0].rows(), align, left, right);
        let nudge = (face[1].at - face[0].at).x;
        assert!((0.4..2.0).contains(&nudge), "{align:?}: {nudge}");
        let at = face[0].before(1);
        d.click(at);
        d.idle();
        let field = egui::Id::unique(("card-memo-face", d.app.nodes[0].id));
        assert!(d.ctx.memory(|m| m.has_focus(field)), "typed in");
        let box_ = d.painted(WORDS);
        assert_eq!(box_.len(), 2);
        sits(&box_[0].rows(), align, left, right);
        let nudge = (box_[1].at - box_[0].at).x;
        assert!((0.4..2.0).contains(&nudge), "{align:?}: {nudge}");
    }
}

/// Zoomed far out the first line stands on its side too; one too long shows its start.
#[test]
fn far_out_the_first_line_is_on_its_side() {
    for align in [Left, Center, Right] {
        let mut d = Desk::new();
        d.note(false, "제목\n본문", align);
        d.app.notes[0].size = [600.0, 300.0];
        d.app.zoom = 0.4;
        d.idle();
        let r = d.app.note_on_screen(&d.app.notes[0]).1;
        let pad = 6.0 * crate::node::LAYOUT_ZOOM_FLOOR;
        sits(
            &d.painted("제목")[0].rows(),
            align,
            r.left() + pad,
            r.right() - pad,
        );
        let long = "아주 긴 첫 줄입니다 ".repeat(12);
        d.app.notes[0].text.clone_from(&long);
        d.idle();
        sits(&d.painted(&long)[0].rows(), Left, r.left() + pad, 0.0);
    }
}

/// A file says nothing of the usual side, and a side this build does not know is the left:
/// neither the file nor the rest of the look is lost.
#[test]
fn the_side_is_saved_and_an_unknown_one_is_the_left() {
    use crate::node::CanvasNote;
    let mut d = Desk::new();
    d.note(true, WORDS, Right);
    let saved = serde_json::to_string(&d.app.notes[0]).unwrap();
    assert!(saved.contains(r#""align":"right""#), "{saved}");
    let back: CanvasNote = serde_json::from_str(&saved).unwrap();
    assert_eq!(back, d.app.notes[0]);
    d.app.notes[0].style.align = Left;
    let plain = serde_json::to_string(&d.app.notes[0]).unwrap();
    assert!(!plain.contains("align"), "{plain}");
    let newer = saved.replace(r#""align":"right""#, r#""align":"justify","bold":true"#);
    let newer = newer.replacen(r#""bold":false,"#, "", 1);
    let back: CanvasNote = serde_json::from_str(&newer).unwrap();
    assert_eq!(back.style.align, Left);
    assert!(back.style.bold);
}
